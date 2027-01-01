//! Verknüpft Actor, Geometrie und Farbtextur. Die großen Puffer bleiben bis zur
//! Auswahl im Archiv. Alle Namen und Fundstellen werden beim Laden neu ermittelt.
use super::*;
use crate::bpc_assets::Resource;
use crate::bpc_mesh::{self as mesh, PartSource};
use serde_json::json;
use std::collections::HashSet;

struct Appearance {
    hash: u64,
    material: Resource,
    slot: &'static str,
    cutout: bool,
    material_mask: Option<Resource>,
}
struct Banks {
    packs: super::Banks,
    locations: Locations,
    textures: bpc_assets::TextureIndex,
    normal_formats: HashMap<Location, bool>,
}

pub(super) use crate::bpc_assets::id;

impl Banks {
    fn index(packs: super::Banks, textures: bpc_assets::TextureIndex) -> Self {
        let mut banks = Self {
            packs,
            locations: HashMap::new(),
            textures,
            normal_formats: HashMap::new(),
        };
        for (bank, (_, pack)) in banks.packs.iter().enumerate() {
            for e in pack.entries() {
                if e.flags_known() && matches!(e.kind(), 0 | 1 | 16 | 23 | 29 | 30 | 36) {
                    record(&mut banks.locations, e.kind(), e.resource_id, (bank, e.row));
                }
            }
        }
        banks
    }

    fn location(&self, kind: u8, hash: u64) -> Option<Location> {
        let [hit] = self.locations.get(&(kind, hash))?.as_slice() else {
            return None;
        };
        Some(*hit)
    }

    fn resource(&self, (bank, row): Location) -> Resource {
        let (path, pack) = &self.packs[bank];
        Resource {
            path: path.clone(),
            row,
            resource_id: pack.entries()[row].resource_id,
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
            let Some((loc, data)) = self.material_payload(kind, hash) else {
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
                let key = crate::bpc_assets::key(slot);
                if let Some(&(hash, _)) = sets.iter().find(|(hash, kind)| {
                    *kind == key && self.textures.get(hash).is_some_and(Option::is_some)
                }) {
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
                        .pointer(&format!("/{key}"))
                        .and_then(bpc_assets::resource_id)
                    else {
                        continue;
                    };
                    let Some(&Some(j)) = self.textures.get(&hash) else {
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

    fn material_payload(
        &mut self,
        kind: u8,
        hash: u64,
    ) -> Option<(Location, std::sync::Arc<[u8]>)> {
        let loc @ (bank, row) = self.location(kind, hash)?;
        let bytes = self.packs[bank].1.shared(row, kind, 64 * 1024).ok()?;
        Some((loc, bytes))
    }

    fn prepass(&mut self, item: &mut Value, seed: u64, face: bool) {
        if seed == 0 {
            return;
        }
        let Some((id, slots)) = self
            .material_payload(36, bpc_crc::crc64(b".high", seed))
            .and_then(|(_, a)| mesh::parse_material_appearance(&a))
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
            && let Some((_, data)) = self.material_payload(16, id)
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
        let format = mesh::parse_vertex_format(&pack.shared(loc.1, 23, 64 * 1024).ok()?)?;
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
        let header = self.packs[vertex.0].1.vertex_header(vertex.1)?;
        let format = self.location(23, header.format_hash)?;
        Some((vertex, format, header.count))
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
            let buffer = mesh::parse_vertex_buffer(
                &self.packs[vertex.0]
                    .1
                    .shared(vertex.1, 29, 32 * 1024 * 1024)
                    .ok()?,
            )?;
            let layout = mesh::parse_vertex_format(
                &self.packs[format.0]
                    .1
                    .shared(format.1, 23, 64 * 1024)
                    .ok()?,
            )?;
            let indices = mesh::parse_index_buffer(
                &self.packs[index.0]
                    .1
                    .shared(index.1, 30, 32 * 1024 * 1024)
                    .ok()?,
            )?;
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
                if self.textures.get(&hash).is_some_and(Option::is_some)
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
    mut packs: super::Banks,
    textures: bpc_assets::TextureIndex,
    features: &mut model_features::Features,
) {
    if catalog.build.is_some_and(|b| b != REFERENCE_BUILD) {
        return;
    }
    let mut nodes = resources::Nodes::default();
    let mut bindings = levels::Bindings::default();
    let (names, sets, sockets) =
        model_entities::load(catalog, &mut packs, features, &mut nodes, &mut bindings);
    let mut clips = HashMap::new();
    let points = model_points::collect(&mut packs);
    let mut banks = Banks::index(packs, textures);
    (catalog.appearances, catalog.symbols) =
        bindings.resolve(&banks.packs, &banks.locations, |kind, id| {
            Some(banks.resource(banks.location(kind, id)?))
        });
    let common = catalog.appearances.common_slots();
    let mut candidates = HashMap::new();
    for (name, _) in sets.values().flatten() {
        candidates.insert(id(name), name.clone());
    }
    let mut used_vertices = HashSet::new();
    for bank in 0..banks.packs.len() {
        let (path, pack) = &mut banks.packs[bank];
        let path = path.clone();
        let manifest = pack.manifest();
        let actors: Vec<_> = pack
            .entries()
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
            let Ok(payload) = banks.packs[bank].1.read_once(row, 1, 32 * 1024 * 1024) else {
                continue;
            };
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
                    if let Some(id) = bpc_assets::resource_id(&binding["texture"])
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
            if let Some(slots) = common.get(&hash) {
                model["material_slots"] = json!(slots);
            }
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
            attach(catalog, asset, names.get(&hash));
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
        attach(catalog, asset, names.get(&hash));
    }

    catalog.assets.extend(nodes.assets);
    model_animations::link(catalog, &sets, clips);
}

fn attach(catalog: &mut Catalog, mut asset: Asset, names: Option<&(String, Vec<String>)>) {
    if let Some((_, aliases)) = names
        && !aliases.is_empty()
        && let Some(data) = asset.data.as_mut()
    {
        data["entities"] = json!(aliases);
    }
    catalog.assets.push(asset);
}
