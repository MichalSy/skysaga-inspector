//! Verknüpft Actor, Geometrie und Farbtextur. Die großen Puffer bleiben bis zur
//! Auswahl im Archiv. Alle Namen und Fundstellen werden beim Laden neu ermittelt.
use super::*;
use crate::bpc_mesh::{self as mesh, PartSource, Resource};
use serde_json::json;
use std::collections::HashSet;

type Pack = bpc::Archive<std::io::BufReader<fs::File>>;
type Location = (usize, usize);

struct Appearance {
    hash: u64,
    material: Resource,
    slot: &'static str,
    cutout: bool,
    material_mask: Option<Resource>,
}
struct Banks {
    packs: Vec<(String, Pack)>,
    locations: HashMap<(u8, u64), Option<Location>>,
    textures: HashMap<u64, usize>,
    normal_formats: HashMap<Location, bool>,
}

pub(super) fn id(name: &str) -> u64 {
    bpc_crc::crc64(name.to_ascii_lowercase().as_bytes(), 0)
}

fn actor_key(key: &str) -> &str {
    // GeoData kombiniert Geometrie und AnimSet in einem Schlüssel.
    key.strip_suffix("_anims")
        .and_then(|s| s.split_once("_a_"))
        .map_or(key, |(model, _)| model)
}

pub(super) fn link(assets: &mut [Asset], meshes: &HashMap<String, Option<(String, Provenance)>>) {
    let mut by_entity = HashMap::new();
    let mut by_model = HashMap::<_, Vec<_>>::new();
    for (name, link) in meshes {
        by_entity
            .entry(name.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(link.as_ref());
        if let Some((model, _)) = link {
            by_model.entry(model).or_default().push(name);
        }
    }
    for a in assets {
        if a.kind == AssetKind::Model {
            if let Some(mut names) = by_model.remove(&a.key)
                && let Some(data) = a.data.as_mut()
            {
                names.sort_unstable();
                data["entities"] = json!(names);
            }
        } else if matches!(
            a.kind,
            AssetKind::Item | AssetKind::Resource | AssetKind::Entity
        ) && let Some((model, src)) = by_entity
            .get(&a.key.to_ascii_lowercase())
            .copied()
            .flatten()
        {
            a.references.push(Reference {
                pointer: src.pointer.clone().unwrap_or_default(),
                source: src.clone(),
                target_kind: AssetKind::Model,
                target_key: model.clone(),
                status: ReferenceStatus::Missing,
                target_ids: Vec::new(),
                evidence: None,
            });
        }
    }
}

impl Banks {
    fn open(catalog: &Catalog, root: &Path) -> Self {
        let mut banks = Self {
            packs: Vec::new(),
            locations: HashMap::new(),
            textures: HashMap::new(),
            normal_formats: HashMap::new(),
        };
        for (i, a) in catalog.assets.iter().enumerate() {
            if a.kind == AssetKind::BpcTexture
                && let Some(s) = a.data.as_ref().and_then(|v| v["resource_id"].as_str())
                && let Ok(id) = u64::from_str_radix(s, 16)
            {
                banks.textures.insert(id, i);
            }
            if a.kind != AssetKind::Container {
                continue;
            }
            let path = &a.source.path;
            let Ok(pack) = bpc::Archive::open(&root.join(path)) else {
                continue;
            };
            for e in &pack.entries {
                if e.flags_known() && matches!(e.kind(), 0 | 1 | 16 | 23 | 29 | 30 | 36) {
                    banks
                        .locations
                        .entry((e.kind(), e.resource_id))
                        .and_modify(|v| *v = None)
                        .or_insert(Some((banks.packs.len(), e.row)));
                }
            }
            banks.packs.push((path.clone(), pack));
        }
        banks
    }

    fn location(&self, kind: u8, hash: u64) -> Option<Location> {
        self.locations.get(&(kind, hash)).copied().flatten()
    }

    fn resource(&self, (bank, row): Location) -> Resource {
        let (path, pack) = &self.packs[bank];
        Resource {
            path: path.clone(),
            row,
            resource_id: format!("{:016X}", pack.entries[row].resource_id),
        }
    }

    fn colour(&mut self, m: mesh::ActorMesh) -> Option<Appearance> {
        let (kind, seed) = if m.material_appearance != 0 {
            (36, m.material_appearance)
        } else {
            (16, m.material_seed)
        };
        if seed == 0 {
            return None;
        }
        for suffix in ["", ".high", ".ultra", ".medium", ".low"] {
            let hash = bpc_crc::crc64(suffix.as_bytes(), seed);
            let Some(loc @ (bank, row)) = self.location(kind, hash) else {
                continue;
            };
            let pack = &mut self.packs[bank].1;
            if pack.entries[row]
                .unpacked_size
                .max(pack.entries[row].stored_size())
                > 64 * 1024
            {
                continue;
            }
            let Ok(data) = pack.read_payload(row) else {
                continue;
            };
            let sets = if kind == 36 {
                mesh::parse_material_appearance(&data).map(|p| p.1)
            } else {
                crate::bpc_material::textures(&data)
            };
            let Some(sets) = sets else { continue };
            for slot in [
                "diffuseMap",
                "diffuseSampler",
                "PatternMap",
                "starTexture",
                "patternTexture",
            ] {
                let key = bpc_crc::crc32(slot.to_ascii_lowercase().as_bytes(), 0);
                if let Some(&(hash, _)) = sets
                    .iter()
                    .find(|(hash, kind)| *kind == key && self.textures.contains_key(hash))
                {
                    // Lokaler Befund für Masken und Gesichtsauflagen. Andere
                    // Alphakanäle enthalten auch reine Materialwerte.
                    let cutout = kind == 36
                        && (data.get(100).is_some_and(|b| b & 0x20 != 0)
                            || matches!(data.get(101), Some(0xbf | 0xdf)));
                    let mask_key = bpc_crc::crc32(b"materialmasksampler", 0);
                    let material_mask = sets
                        .iter()
                        .find(|(_, key)| *key == mask_key)
                        .and_then(|(id, _)| self.location(0, *id))
                        .map(|loc| self.resource(loc));
                    return Some(Appearance {
                        hash,
                        material: self.resource(loc),
                        slot,
                        cutout,
                        material_mask,
                    });
                }
            }
        }
        None
    }

    fn links(&self, catalog: &Catalog, source: &Provenance, parts: &[Value]) -> Vec<Reference> {
        let mut refs = vec![];
        let mut seen = HashSet::new();
        for (i, part) in parts.iter().enumerate() {
            let materials = part["materials"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(index, material)| (Some(index), material));
            for (section, binding) in std::iter::once((None, part)).chain(materials) {
                let path = match section {
                    Some(j) => format!("/parts/{i}/materials/{j}"),
                    None => format!("/parts/{i}"),
                };
                for key in ["texture", "face/mask", "face/iris", "face/environment"] {
                    let Some(hash) = binding
                        .pointer(&format!("/{key}/resource_id"))
                        .and_then(Value::as_str)
                        .and_then(|id| u64::from_str_radix(id, 16).ok())
                    else {
                        continue;
                    };
                    let Some(&j) = self.textures.get(&hash) else {
                        continue;
                    };
                    if !seen.insert(hash) {
                        continue;
                    }
                    let a = &catalog.assets[j];
                    let prefix = source.pointer.as_deref().unwrap_or_default();
                    let pointer = format!("{prefix}{path}/{key}");
                    refs.push(Reference {
                        pointer: pointer.clone(),
                        source: Provenance {
                            pointer: Some(pointer),
                            ..source.clone()
                        },
                        target_kind: AssetKind::BpcTexture,
                        target_key: a.key.clone(),
                        status: ReferenceStatus::Resolved,
                        target_ids: vec![a.id.clone()],
                        evidence: Some(if !binding["material"].is_null() {
                            ReferenceEvidence::MeshTextureId
                        } else {
                            ReferenceEvidence::MeshTextureName
                        }),
                    });
                }
            }
        }
        refs
    }

    fn material_payload(&mut self, kind: u8, hash: u64) -> Option<Vec<u8>> {
        let (bank, row) = self.location(kind, hash)?;
        let pack = &mut self.packs[bank].1;
        let entry = pack.entries[row];
        if entry.unpacked_size.max(entry.stored_size()) > 64 * 1024 {
            return None;
        }
        let bytes = pack.read_payload(row).ok()?;
        // Typ 36 trägt die ID nur im Index. In allen 30.275 Payloads
        // dieses Builds steht an der entsprechenden Stelle eine Null.
        let header_id = if kind == 36 { 0 } else { hash };
        (bytes.starts_with(&header_id.to_le_bytes()) && bytes.get(17) == Some(&kind))
            .then_some(bytes)
    }

    fn prepass(&mut self, item: &mut Value, seed: u64, face: bool) {
        if seed == 0 {
            return;
        }
        let Some((id, slots)) = self
            .material_payload(36, bpc_crc::crc64(b".high", seed))
            .and_then(|a| mesh::parse_material_appearance(&a))
        else {
            return;
        };
        // Mehrere Pässe dürfen dieselbe Belegung wiederholen. Verschiedene
        // IDs an demselben Sampler sind dagegen keine eindeutige Zuordnung.
        let texture = |name| {
            let key = bpc_crc::crc32(name, 0);
            let mut ids = slots.iter().filter(|s| s.1 == key).map(|s| s.0);
            let id = ids.next()?;
            if id == 0 || !ids.all(|v| v == id) {
                return None;
            }
            Some(self.resource(self.location(0, id)?))
        };
        if let (Some(normal), Some(specular)) = (texture(b"normalmap"), texture(b"specularmap")) {
            item["surface_maps"] = json!({"normal":normal,"specular":specular});
        }
        if face
            && let Some(data) = self.material_payload(16, id)
            && let Some(f) = crate::bpc_material::face(&data)
        {
            item["face"] = json!(f);
        }
    }

    fn materials(&mut self, actor: &[u8], mesh: mesh::ActorMesh) -> Option<Vec<Value>> {
        let sections = crate::bpc_material::sections(actor, mesh.node)?;
        let mut materials = Vec::with_capacity(sections.len());
        for section in sections {
            let Appearance {
                hash,
                material,
                slot,
                cutout,
                material_mask,
            } = self.colour(mesh::ActorMesh {
                material_seed: section.seed,
                material_appearance: section.appearance,
                ..mesh
            })?;
            let texture = self.resource(self.location(0, hash)?);
            let mut item = json!({
                "start":section.start, "count":section.count,
                "texture":texture, "material":material, "slot":slot, "cutout":cutout
            });
            if let Some(mask) = material_mask {
                item["material_mask"] = json!(mask);
            }
            if let Some(id) = section.prepass {
                self.prepass(&mut item, id, mesh.node.is_none());
            }
            materials.push(item);
        }
        Some(materials)
    }

    fn actor_part(
        &mut self,
        actor: &[u8],
        mesh: mesh::ActorMesh,
        name: &str,
        single: bool,
    ) -> Option<Value> {
        let mut part = json!(self.part(mesh, name, single, Some(actor))?);
        if let Some(materials) = self.materials(actor, mesh) {
            // Für die einfache Texturvorschau die größte Teilfläche verwenden.
            if let Some(main) = materials.iter().max_by_key(|s| s["count"].as_u64()) {
                for key in ["texture", "material", "slot", "cutout", "material_mask"] {
                    part[key] = main[key].clone();
                }
            }
            part["materials"] = Value::Array(materials);
        } else if let Some(pass) = mesh::lighting_mesh(actor, mesh) {
            self.prepass(&mut part, pass.material_appearance, false);
        }
        Some(part)
    }

    fn has_normals(&mut self, loc: Location) -> Option<bool> {
        if let Some(&v) = self.normal_formats.get(&loc) {
            return Some(v);
        }
        let pack = &mut self.packs[loc.0].1;
        let entry = &pack.entries[loc.1];
        if entry.unpacked_size.max(entry.stored_size()) > 64 * 1024 {
            return None;
        }
        let format = mesh::parse_vertex_format(&pack.read_payload(loc.1).ok()?)?;
        let value = format
            .iter()
            .any(|e| e.stream == 0 && e.usage == mesh::USAGE_NORMAL);
        self.normal_formats.insert(loc, value);
        Some(value)
    }

    fn normal_source(
        &mut self,
        actor: &[u8],
        main: mesh::ActorMesh,
        format: Location,
    ) -> Option<mesh::NormalSource> {
        let pass = mesh::lighting_mesh(actor, main)?;
        if self.has_normals(format)? {
            return None;
        }
        let (vertex, format, _) = self.vertex_layout(pass)?;
        if !self.has_normals(format)? {
            return None;
        }
        Some(mesh::NormalSource {
            vertex: self.resource(vertex),
            format: self.resource(format),
            index: self.resource(self.location(30, pass.index_buffer)?),
        })
    }

    fn vertex_layout(&mut self, m: mesh::ActorMesh) -> Option<(Location, Location, u32)> {
        let vertex = self.location(29, m.vertex_buffer)?;
        let mut head = [0; 136];
        self.packs[vertex.0]
            .1
            .read_prefix(vertex.1, &mut head)
            .ok()?;
        if head[..8] != m.vertex_buffer.to_le_bytes() || head[17] != 29 {
            return None;
        }
        let format = self.location(23, u64::from_le_bytes(head[128..].try_into().ok()?))?;
        Some((
            vertex,
            format,
            u32::from_le_bytes(head[52..56].try_into().ok()?),
        ))
    }

    fn part(
        &mut self,
        m: mesh::ActorMesh,
        name: &str,
        single: bool,
        actor: Option<&[u8]>,
    ) -> Option<PartSource> {
        let (vertex, format, count) = self.vertex_layout(m)?;
        let index = (m.index_buffer != 0)
            .then(|| self.location(30, m.index_buffer))
            .flatten();
        // Bei einzelnen Figuren bestehen die einzigen Dreiecke aus winzigen
        // Markierungen an zwei weit auseinanderliegenden Gelenken.
        if single
            && count <= 6
            && let Some(index) = index
        {
            let buffer =
                mesh::parse_vertex_buffer(&self.packs[vertex.0].1.read_payload(vertex.1).ok()?)?;
            let layout =
                mesh::parse_vertex_format(&self.packs[format.0].1.read_payload(format.1).ok()?)?;
            let indices =
                mesh::parse_index_buffer(&self.packs[index.0].1.read_payload(index.1).ok()?)?;
            let mesh = mesh::build_mesh(&buffer, &layout, &indices)?;
            if !mesh.has_surface() {
                return None;
            }
        }
        let mut source = PartSource {
            node: m.node,
            vertex: self.resource(vertex),
            index: index.map(|loc| self.resource(loc)),
            format: self.resource(format),
            normal_source: index
                .and(actor)
                .and_then(|a| self.normal_source(a, m, format)),
            cutout: false,
            transform: m.transform,
            material: None,
            material_mask: None,
            texture: None,
            slot: None,
        };
        if let Some(Appearance {
            hash,
            material,
            slot,
            cutout,
            material_mask,
        }) = self.colour(m)
        {
            source.material_mask = material_mask;
            source.cutout = cutout;
            source.material = Some(material);
            source.slot = Some(slot.to_owned());
            source.texture = self.location(0, hash).map(|loc| self.resource(loc));
        } else if single && let Some(stem) = name.strip_prefix("o_") {
            for candidate in [format!("t_{stem}_c"), format!("t_{stem}")] {
                let hash = id(&candidate);
                if self.textures.contains_key(&hash)
                    && let Some(loc) = self.location(0, hash)
                {
                    source.texture = Some(self.resource(loc));
                    source.slot = Some("name".to_owned());
                    break;
                }
            }
        }
        Some(source)
    }
}

fn strings(data: &[u8]) -> impl Iterator<Item = &str> {
    let start = data
        .get(64..68)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize)
        .unwrap_or(0);
    data.get(start..)
        .unwrap_or_default()
        .split_inclusive(|&b| b == 0)
        .filter_map(|s| {
            let s = s.strip_suffix(&[0])?;
            (s.len() >= 3 && s.len() <= 256 && s.iter().all(|b| b.is_ascii_graphic() || *b == b' '))
                .then(|| std::str::from_utf8(s).ok())
                .flatten()
        })
}

// Typ 1, Build 36731. Die Knotentabelle speichert einen Zeiger in den
// Textbereich und die CRC32 des kleingeschriebenen Namens.
fn part_name(actor: &[u8], at: usize) -> Option<&str> {
    let node = actor.get(at..)?.get(..320)?;
    if actor[17] != 1 || at < 240 || node[40..44] != 2u32.to_le_bytes() {
        return None;
    }
    let pool = usize::try_from(u64::from_le_bytes(actor[64..72].try_into().ok()?)).ok()?;
    let offset = usize::try_from(u64::from_le_bytes(node[272..280].try_into().ok()?)).ok()?;
    if pool < 240 || offset < pool {
        return None;
    }
    let text = actor.get(offset..)?;
    let end = text.iter().take(257).position(|&b| b == 0)?;
    let name = &text[..end];
    if !name.iter().any(u8::is_ascii_graphic)
        || !name.iter().all(|b| b.is_ascii_graphic() || *b == b' ')
        || bpc_crc::crc32(&name.to_ascii_lowercase(), 0).to_le_bytes() != node[312..316]
    {
        return None;
    }
    std::str::from_utf8(name).ok()
}

fn name_parts(actor: &[u8], parts: &mut Value) {
    let Some(parts) = parts.as_array_mut().filter(|v| v.len() > 1) else {
        return;
    };
    for part in parts {
        if let Some(at) = part["node"].as_u64().and_then(|v| usize::try_from(v).ok())
            && let Some(name) = part_name(actor, at)
        {
            part["node_name"] = json!(name);
        }
    }
}

pub(super) fn inventory(
    catalog: &mut Catalog,
    root: &Path,
    features: &mut model_features::Features,
) {
    if catalog.build.is_some_and(|b| b != REFERENCE_BUILD) {
        return;
    }
    let mut text_keys = model_text_keys::Original::default();
    let (names, sets, sockets) = model_entities::load(catalog, root, features, &mut text_keys);
    let mut clips = HashMap::new();
    let mut banks = Banks::open(catalog, root);
    let points = model_points::find(catalog, root);
    let mut targets = HashMap::<u64, Vec<usize>>::new();
    let mut candidates = HashMap::new();
    for (i, a) in catalog.assets.iter().enumerate() {
        if a.kind == AssetKind::Animation {
            candidates.insert(id(&a.key), a.key.clone());
        }
        if a.kind == AssetKind::Model {
            let name = actor_key(&a.key);
            targets.entry(id(name)).or_default().push(i);
            candidates.insert(id(name), name.to_owned());
            let drop = format!("{name}_drop");
            candidates.insert(id(&drop), drop);
        }
    }

    for (name, _) in sets.values().flatten() {
        candidates.insert(id(name), name.clone());
    }
    let mut used_vertices = HashSet::new();
    for bank in 0..banks.packs.len() {
        let (path, pack) = &mut banks.packs[bank];
        let path = path.clone();
        let mut manifests = pack.entries.iter().filter(|e| {
            e.kind() == 42
                && e.flags_known()
                && e.unpacked_size.max(e.stored_size()) <= 2 * 1024 * 1024
        });
        let manifest = match (manifests.next(), manifests.next()) {
            (Some(e), None) => pack.read_payload(e.row).ok(),
            _ => None,
        };
        let actors: Vec<_> = pack
            .entries
            .iter()
            .copied()
            .filter(|e| e.kind() == 1 && e.flags_known())
            .collect();
        for entry in actors {
            let hash = entry.resource_id;
            let row = entry.row;
            if banks.location(1, hash) != Some((bank, row)) {
                continue;
            }
            let Ok(payload) = banks.packs[bank].1.read_payload(row) else {
                continue;
            };
            if !payload.starts_with(&hash.to_le_bytes()) {
                continue;
            }
            let key = manifest
                .as_deref()
                .and_then(|names| manifest_name(names, entry.name_offset))
                .filter(|s| id(s) == hash)
                .or_else(|| {
                    names
                        .get(&hash)
                        .map(|p| p.0.as_str())
                        .filter(|n| !n.is_empty())
                })
                .or_else(|| candidates.get(&hash).map(String::as_str))
                .map(str::to_owned)
                .or_else(|| {
                    strings(&payload).find_map(|s| {
                        if id(s) == hash {
                            return Some(s.to_owned());
                        }
                        if s.starts_with("o_") {
                            let drop = format!("{s}_drop");
                            if id(&drop) == hash {
                                return Some(drop);
                            }
                        }
                        None
                    })
                });
            let node = if key.is_none() {
                let mut names = strings(&payload).filter(|s| s.starts_with("o_"));
                names.next().filter(|s| names.all(|other| other == *s))
            } else {
                None
            };
            let name = key.unwrap_or_else(|| format!("0x{hash:016X}"));
            let mut source = source(SourceKind::Original, &path, catalog.build);
            source.pointer = Some(format!("/entries/{row}"));
            if let Some(set) = model_animations::read(&payload, &name, &source, row) {
                clips.insert(hash, set);
            }
            let Some(meshes) = mesh::parse_actor(&payload) else {
                continue;
            };
            used_vertices.extend(meshes.iter().map(|m| m.vertex_buffer));
            let mut parts: Vec<_> = meshes
                .iter()
                .filter_map(|&m| banks.actor_part(&payload, m, &name, meshes.len() == 1))
                .collect();
            for part in &mut parts {
                let Some(materials) = part.get_mut("materials").and_then(Value::as_array_mut)
                else {
                    continue;
                };
                for binding in materials {
                    if binding["face"]["kind"] != "eye" {
                        continue;
                    }
                    let aliases = names.get(&hash).map(|p| p.1.as_slice()).unwrap_or_default();
                    if let Some(id) = binding["texture"]["resource_id"]
                        .as_str()
                        .and_then(|id| u64::from_str_radix(id, 16).ok())
                        && let Some((profile, [mask, iris, env])) = features.eyes.find(id, aliases)
                        && let Some(mask) = banks.location(0, mask)
                        && let Some(iris) = banks.location(0, iris)
                    {
                        let face = &mut binding["face"];
                        face["profile"] = json!(profile);
                        face["mask"] = json!(banks.resource(mask));
                        face["iris"] = json!(banks.resource(iris));
                        if let Some(environment) = banks.location(0, env) {
                            face["environment"] = json!(banks.resource(environment));
                        }
                    }
                }
            }
            let refs = banks.links(catalog, &source, &parts);
            let mut model = json!({
                "actor": banks.resource((bank,row)), "parts": parts, "part_count":meshes.len()
            });
            name_parts(&payload, &mut model["parts"]);
            if let Some(slots) = sockets.get(&hash) {
                model["sockets"] = json!(slots);
            }
            if parts.iter().any(|p| p["index"].is_null()) {
                model["point_cloud"] = json!(true);
            }
            if let Some(node) = node {
                model["node_name"] = json!(node);
            }
            let asset = Asset {
                id: format!("bpc-mesh:{path}:{row}"),
                key: name.clone(),
                name,
                kind: AssetKind::Model,
                status: AssetStatus::Metadata,
                source,
                references: refs,
                data: Some(model),
                size_bytes: Some(entry.stored_size().into()),
            };
            attach(catalog, asset, targets.get(&hash), names.get(&hash));
        }
    }
    // Manche Puffernamen im Manifest sind gekürzt. Ist der Puffer einem
    // Actor zugeordnet, ist der Kurzname kein weiteres Modell.
    for (name, (_, _, vertex_buffer)) in points {
        let hash = id(&name);
        if banks.locations.contains_key(&(1, hash)) || used_vertices.contains(&vertex_buffer) {
            continue;
        }
        let point = mesh::ActorMesh {
            node: None,
            vertex_buffer,
            index_buffer: 0,
            material_appearance: 0,
            material_seed: 0,
            transform: mesh::IDENTITY,
            lod: 0,
            material: 0,
        };
        let Some(part) = banks.part(point, &name, true, None) else {
            continue;
        };
        let origin = Provenance {
            pointer: Some(format!("/entries/{}", part.vertex.row)),
            ..source(SourceKind::Original, &part.vertex.path, catalog.build)
        };
        let data = json!({"parts":[part],"part_count":1,"point_cloud":true});
        let refs = banks.links(catalog, &origin, std::slice::from_ref(&data["parts"][0]));
        let asset = Asset {
            id: format!("bpc-points:{}:{}", part.vertex.path, part.vertex.row),
            key: name.clone(),
            name,
            kind: AssetKind::Model,
            status: AssetStatus::Metadata,
            source: origin,
            references: refs,
            data: Some(data),
            size_bytes: None,
        };
        attach(catalog, asset, targets.get(&hash), names.get(&hash));
    }

    text_keys.link(&mut catalog.assets);
    model_animations::link(catalog, &sets, clips);
}

// Ein Actor kann als Basis mehrerer GeoData-Varianten dienen. Die
// Entitätsnamen einer Variante werden nicht auf andere Varianten übertragen.
fn attach(
    catalog: &mut Catalog,
    mut original: Asset,
    targets: Option<&Vec<usize>>,
    names: Option<&(String, Vec<String>)>,
) {
    let aliases = names
        .map(|(_, aliases)| aliases.as_slice())
        .unwrap_or_default();
    if let Some(indices) = targets {
        for &i in indices {
            let asset = &mut catalog.assets[i];
            if let Some(data) = asset.data.as_mut().and_then(Value::as_object_mut) {
                if let Some(obj) = original.data.as_ref().and_then(Value::as_object) {
                    data.extend(obj.clone());
                }
                if !aliases.is_empty() && actor_key(&asset.key) == asset.key {
                    let mut all: Vec<_> = data
                        .get("entities")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .chain(aliases.iter().map(String::as_str))
                        .collect();
                    all.sort_unstable();
                    all.dedup();
                    let entities = json!(all);
                    data.insert("entities".into(), entities);
                }
            }
            asset.references.extend_from_slice(&original.references);
        }
    } else {
        if let Some(data) = original.data.as_mut()
            && !aliases.is_empty()
        {
            data["entities"] = json!(aliases);
        }
        catalog.assets.push(original);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actor() -> Vec<u8> {
        let mut data = vec![0; 880];
        data[17] = 1;
        data[64..72].copy_from_slice(&880u64.to_le_bytes());
        for (at, name) in [(240, "Wheel Left"), (560, "Wheel_Right")] {
            let offset = data.len() as u64;
            data[at + 40] = 2;
            data[at + 272..at + 280].copy_from_slice(&offset.to_le_bytes());
            let crc = bpc_crc::crc32(name.to_ascii_lowercase().as_bytes(), 0);
            data[at + 312..at + 316].copy_from_slice(&crc.to_le_bytes());
            data.extend(name.as_bytes());
            data.push(0);
        }
        data
    }

    #[test]
    fn names_only_integrated_parts_by_their_own_offsets() {
        let mut parts = json!([{"node":560},{"node":240},{}]);
        name_parts(&actor(), &mut parts);
        assert_eq!(parts[0]["node_name"], "Wheel_Right");
        assert_eq!(parts[1]["node_name"], "Wheel Left");
        assert_eq!(parts[2], json!({}));
        let mut single = json!([{"node":240}]);
        name_parts(&actor(), &mut single);
        assert_eq!(single, json!([{"node":240}]));
    }

    #[test]
    fn unsafe_or_unverified_strings_do_not_hide_other_parts() {
        let mut data = actor();
        data.pop();
        assert!(part_name(&data, 560).is_none());
        assert!(part_name(&data, usize::MAX).is_none());
        data.push(0);
        data[560 + 312] ^= 1;
        let mut parts = json!([{"node":560},{"node":240}]);
        name_parts(&data, &mut parts);
        assert!(parts[0].get("node_name").is_none());
        assert_eq!(parts[1]["node_name"], "Wheel Left");
        data[240 + 272..240 + 280].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(part_name(&data, 240).is_none());
    }
}
