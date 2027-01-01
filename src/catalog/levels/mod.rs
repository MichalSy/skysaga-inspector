//! Gezielte Abfrage der Originalbanken von Build 36731. Keine Referenztabellen.
mod bindings;
pub(super) use bindings::Bindings;
mod chunk;
mod format;
mod scatter;
use super::{
    Locations, is_link,
    meandros::Document,
    model_entities::{mesh, quoted},
    record,
};
use crate::{REFERENCE_BUILD, bpc_assets::Loader, bpc_texture};
use format::*;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io, path::Path, sync::Arc};

/// Laufzeitverweise der Sektoren. Ein aus JSON geladener Katalog
/// ermittelt die Fundstellen beim nächsten Zugriff aus den Originalen.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    names: BTreeMap<u32, Option<String>>,
    candidates: BTreeMap<u32, Option<String>>,
    resources: Arc<Locations>,
}

const MAX_LINKS: usize = 100_000;

impl Symbols {
    pub fn texture(&self, loader: &Loader, name: &str) -> Option<crate::bpc_assets::Resource> {
        let id = crate::bpc_assets::id(name);
        let &[(bank, row)] = self.resources.get(&(0, id))?.as_slice() else {
            return None;
        };
        Some(crate::bpc_assets::Resource {
            path: loader.bank_path(bank)?,
            row,
            resource_id: id,
        })
    }
}

fn linked_kind(kind: u8) -> bool {
    matches!(kind, 0 | 1 | 16)
}

#[derive(Default)]
struct Index {
    symbols: Symbols,
    schemas: BTreeMap<u32, Schema>,
}

fn register(map: &mut BTreeMap<u32, Option<String>>, name: &str) {
    map.entry(key(name))
        .and_modify(|old| {
            if old
                .as_deref()
                .is_some_and(|s| !s.eq_ignore_ascii_case(name))
            {
                *old = None
            }
        })
        .or_insert_with(|| Some(name.into()));
}

impl Index {
    fn candidate(&self, id: &str) -> Option<Value> {
        Some(json!({"crc":id,"candidate":self.symbols.candidates.get(&hex(id)?)}))
    }
    fn link(&self, id: &str) -> Option<Value> {
        Some(json!({"crc":id,"name":self.symbols.names.get(&hex(id)?)}))
    }
    fn resource(&self, kind: u8, id: &str) -> Option<Value> {
        let n = crate::bpc_assets::link_id(id)?;
        let rows = self.symbols.resources.get(&(kind, n));
        Some(json!({"id":id,"kind":kind,"rows":rows}))
    }
    fn add_names(&mut self, doc: &str) {
        for line in doc.lines() {
            if self.symbols.names.len() >= 65536 {
                break;
            }
            let Some(name) = quoted(line) else { continue };
            register(&mut self.symbols.names, name);
            if let Some(voxel) = name.strip_prefix("Voxel_") {
                register(&mut self.symbols.candidates, voxel);
                if let Some((family, _)) = voxel.rsplit_once('_') {
                    register(&mut self.symbols.candidates, family)
                }
            }
            if name.ends_with("_Fog_Data")
                && let Some((biome, _)) = name.split_once('_')
            {
                register(&mut self.symbols.candidates, biome)
            }
        }
    }
}

fn definition(index: &Index, name: &str, text: &str) -> Option<Value> {
    let schema = index.schemas.get(&key(name))?;
    let raw = tokens(text, if name == "TimeOfDayData" { 1024 } else { 256 });
    let fields = component(&mut raw.as_slice(), name, schema.version)?;
    decode(index, schema, fields)
}

fn samples(index: &Index, mut input: Tokens) -> Option<Value> {
    let schema = index.schemas.get(&key("TimeOfDayParameters"))?;
    let count = token(&mut input)?.parse::<usize>().ok()?;
    if count > 64 {
        return None;
    }
    let mut rows = Vec::new();
    for _ in 0..count {
        let fields = component(&mut input, &schema.name, schema.version)?;
        rows.push(decode(index, schema, fields)?);
    }
    input.is_empty().then_some(Value::Array(rows))
}

fn decode(index: &Index, schema: &Schema, mut fields: Fields) -> Option<Value> {
    let mut result = json!({});
    for (field, kind) in &schema.fields {
        let Some(values) = fields.remove(&key(field)) else {
            continue;
        };
        result[field] = match (kind, values) {
            (18, [id, "0"]) => index.link(id)?,
            (26, [n, ids @ ..])
                if schema.name == "SkydomeData" && field == "m_skydomeTexturePalette" =>
            {
                if ids.len() > 32 || n.parse::<usize>().ok()? != ids.len() {
                    return None;
                }
                let resources = ids
                    .iter()
                    .map(|id| index.resource(0, &id.to_ascii_lowercase()))
                    .collect::<Option<Vec<_>>>()?;
                Value::Array(resources)
            }
            (28, _) if schema.name == "TimeOfDayData" && field == "m_timeOfDayParams" => {
                samples(index, values)?
            }
            (28, [n, ..]) => json!({"declared_count":n.parse::<u32>().ok()?}),
            (0, [v]) => {
                let x = v.parse::<f64>().ok()?;
                if !x.is_finite() {
                    return None;
                }
                json!(x)
            }
            (23, [id, "7", mode]) => {
                let kind = if field.ends_with("Material") { 16 } else { 0 };
                let mut value = index.resource(kind, id)?;
                value["mode"] = json!(mode);
                value
            }
            (13, [r, g, b, a]) => json!([
                r.parse::<u8>().ok()?,
                g.parse::<u8>().ok()?,
                b.parse::<u8>().ok()?,
                a.parse::<u8>().ok()?
            ]),
            (1, ["0"]) => json!(false),
            (1, ["1"]) => json!(true),
            (0 | 1 | 13 | 28, _) => return None,
            (_, [single]) => json!(single),
            _ => json!(values),
        };
    }
    (fields.is_empty() && !result.as_object()?.is_empty()).then_some(result)
}

fn sector<'a>(doc: &'a str, name: &str) -> Option<&'a str> {
    let (_, tail) = doc.split_once(&format!("\nsector \"{name}\"\r\n"))?;
    tail.split("\nsector \"").next()
}

// Das erste Objekt des Komponentenkopfs muss auf dieselbe Instanz zeigen.
// Bei Voxeln entfällt der Transformationsblock aus drei Zeilen.
fn node(doc: &str, pos: usize, voxel: bool) -> Option<&str> {
    let mut prev = doc[..=pos].lines().rev();
    let id = prev.next()?;
    if id != doc[pos + 1..].lines().nth(2)? {
        return None;
    }
    let (skip, flag) = if voxel { (22, "0") } else { (25, "1") };
    if prev.nth(skip)? != flag || prev.next()? != "0" || prev.next()? != "1" {
        return None;
    }
    quoted(prev.next()?)
}

// SkydomeData folgt der ersten Komponente. Die zweite Variante hat
// dazwischen noch die Konfiguration. Beide Instanz-IDs prüfen.
fn sky_owner(doc: &str, pos: usize) -> Option<&str> {
    if doc[..=pos].lines().next_back()? != doc[pos + 1..].lines().nth(2)? {
        return None;
    }
    let first = doc[..pos].rfind("\n\"ec_stock_prop_behaviour\" 1\r\n")?;
    let gap = &doc[first + 1..pos];
    if !matches!(gap.lines().count(), 64 | 81) || gap.contains("\nsector ") {
        return None;
    }
    node(doc, first, false).filter(|s| s.to_ascii_lowercase().starts_with("skydome_"))
}

fn definitions(index: &Index, doc: &str, kind: &str, issues: &mut Vec<String>) -> Vec<Value> {
    let mut rows = Vec::new();
    for (pos, _) in doc.match_indices(&format!("\n\"{kind}\" 1\r\n")).take(1024) {
        let Some(mut item) = definition(index, kind, &doc[pos + 1..]) else {
            issues.push(format!(
                "{kind} bei Byte {} ungültig oder Schema fehlt",
                pos + 1
            ));
            continue;
        };
        if kind != "BiomeDefinition" {
            let parent = if kind == "SkydomeData" {
                sky_owner(doc, pos)
            } else {
                node(
                    doc,
                    pos,
                    matches!(kind, "VoxelDefinition" | "MaterialBehaviour"),
                )
            };
            let Some(owner) = parent.filter(|n| match kind {
                "VoxelDefinition" => n.starts_with("Voxel_"),
                "MaterialBehaviour" => n.starts_with("Material_"),
                _ => true,
            }) else {
                issues.push(format!(
                    "{kind} ohne eindeutigen Besitzer bei Byte {}",
                    pos + 1
                ));
                continue;
            };
            item["node"] = json!(owner);
        }
        item["offset"] = json!(pos + 1);
        rows.push(item);
    }
    rows
}

fn vector<const N: usize>(line: &str) -> Option<[f64; N]> {
    let mut parts = line.split_ascii_whitespace();
    let mut values = [0.0; N];
    for x in &mut values {
        *x = parts
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())?;
    }
    parts.next().is_none().then_some(values)
}

// MaterialInfo ist ein Geschwisterbaustein des Meshs. Nur innerhalb
// desselben Knotens suchen und die Instanz-ID des Bausteins prüfen.
fn material_info(index: &Index, body: &str) -> Option<Value> {
    let tail = &body[..body.floor_char_boundary(body.len().min(64 * 1024))];
    let section = tail.split("\n# ---").next()?;
    let mut headers = section.match_indices("\n\"MaterialInfo\" 1\r\n");
    let (pos, _) = headers.next()?;
    let info = &section[pos + 1..];
    if headers.next().is_some() || section[..=pos].lines().next_back()? != info.lines().nth(2)? {
        return None;
    }
    definition(index, "MaterialInfo", info)
}

fn scene_meshes(index: &Index, doc: &str) -> Vec<Value> {
    let mut rows = Vec::new();
    for (pos, _) in doc.match_indices("\n\"Entity Mesh\" 1\r\n").take(2048) {
        let Some(name) = node(doc, pos, false) else {
            continue;
        };
        let body = &doc[pos + 1..];
        let mut header = doc[..=pos].lines().rev().skip(20);
        let Some(max) = header.next().and_then(vector::<3>) else {
            continue;
        };
        let Some(min) = header.next().and_then(vector::<3>) else {
            continue;
        };
        let Some(rotation) = header.nth(1).and_then(vector::<4>) else {
            continue;
        };
        let Some(scale) = header.next().and_then(vector::<3>) else {
            continue;
        };
        let Some(position) = header.next().and_then(vector::<3>) else {
            continue;
        };
        let mut fields = body.lines();
        fields.next();
        if let Some((id, model, animation)) = mesh(fields) {
            rows.push(json!({
                "node":name,"model":model,"animation_set":animation,"actor":index.resource(1,&format!("0x{id:016x}")),
                "material_info":material_info(index,body),
                "editor_transform":{"position":position,"scale":scale,"rotation":rotation},
                "bounds_raw":[min,max],
            }));
        }
    }
    rows
}

fn template_flag(body: &str) -> Option<bool> {
    let raw = tokens(body, 64);
    let fields = component(&mut raw.as_slice(), "ResourceSector", 0x246dbfbe)?;
    match *fields.get(&key("m_allNodesAreTemplates"))? {
        ["0"] => Some(false),
        ["1"] => Some(true),
        _ => None,
    }
}

// Nur bestätigte Zeilen der ausführlichen Variante. Zeilennummern allein
// genügen nicht, auch Typ, Klassenschlüssel und Struktur werden geprüft.
const MATERIALS: (usize, usize) = (10, 7865);

fn document(
    pack: &mut crate::bpc_assets::Pack,
    row: usize,
    kind: u8,
    limit: u32,
) -> Option<Vec<u8>> {
    let entry = pack.entries().get(row)?;
    if entry.flags != 0x10000 + u32::from(kind) || entry.unpacked_size > limit {
        return None;
    }
    pack.read_once(row, kind, limit as usize).ok()
}

fn sectors(doc: &str) -> impl Iterator<Item = (&str, &str, Option<bool>)> {
    doc.split("\nsector ").skip(1).take(512).filter_map(|part| {
        let (label, body) = part.split_once("\r\n")?;
        Some((quoted(label)?, body, template_flag(body)))
    })
}

const DOCUMENTS: &[(usize, usize, &str)] = &[
    (1, 3915, "SectorWorldDef"),
    (2, 2869, "SectorEffects"),
    (10, 3594, "SectorDevices"),
    (11, 2805, "SectorMine"),
    (15, 6944, "SectorScatter"),
];
const SCHEMAS: &[(usize, usize, &str)] = &[
    (9, 304, "SkydomeData"),
    (1, 1263, "BiomeDefinition"),
    (1, 8746, "UIMiniMapManager"),
    (2, 231, "TimeOfDayParameters"),
    (2, 249, "FogSettings"),
    (7, 1149, "TimeOfDayData"),
    (1, 8769, "VoxelDefinition"),
    (1, 10462, "MaterialBehaviour"),
    (1, 38, "MaterialInfo"),
    (1, 8742, "ChunkSpawner"),
];

/// Liefert Originalverweise als [Bank, Zeile]. Fehlende Banken bleiben sichtbar.
pub fn read(original: &Path) -> io::Result<Value> {
    read_with(&Loader::new(original)?, None)
}

/// Nur die beim Betreten benötigten Weltdefinitionen. Vorlagen, Materialien
/// und Bildmetadaten stehen bereits im Katalog des Inspektors.
pub fn landscape(loader: &Loader, catalog: &crate::Catalog) -> io::Result<Value> {
    read_with(loader, Some(&catalog.symbols))
}

fn read_with(loader: &Loader, bindings: Option<&Symbols>) -> io::Result<Value> {
    let full_report = bindings.is_none();
    let symbols = bindings.filter(|b| !b.names.is_empty() && !b.resources.is_empty());
    let cancel = &loader.cancel;
    cancel.check()?;
    let original = loader.root();
    let prefix = loader.prefix();
    let build = crate::local::build_number(original, &format!("{prefix}version.txt"))?;
    if build != Some(REFERENCE_BUILD) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bpc-levels benötigt Build 36731",
        ));
    }
    let dir = original.join(format!("{prefix}Data"));
    let meta = dir.symlink_metadata()?;
    if is_link(&meta) || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Ungültiges Data-Verzeichnis",
        ));
    }
    let mut index = Index {
        symbols: symbols.cloned().unwrap_or_default(),
        ..Default::default()
    };
    let mut docs = BTreeMap::new();
    let mut issues = Vec::new();
    let mut sources = json!({});
    let mut cubemaps = Vec::new();
    let mut material_doc = None;
    for bank in 0..16 {
        cancel.check()?;
        let mut schemas = SCHEMAS
            .iter()
            .filter(|&&(b, _, name)| {
                b == bank
                    && (full_report
                        || !matches!(
                            name,
                            "MaterialInfo"
                                | "MaterialBehaviour"
                                | "UIMiniMapManager"
                                | "SkydomeData"
                        ))
            })
            .peekable();
        let mut documents = DOCUMENTS
            .iter()
            .filter(|&&(b, _, marker)| {
                b == bank
                    && (symbols.is_none() || !matches!(marker, "SectorDevices" | "SectorMine"))
            })
            .peekable();
        if symbols.is_some() && schemas.peek().is_none() && documents.peek().is_none() {
            continue;
        }
        let path = loader.bank_path(bank).unwrap();
        let mut pack = match loader.archive(&path) {
            Ok(p) => p,
            Err(e) => {
                issues.push(format!("Bank {bank}: {e}"));
                continue;
            }
        };
        if symbols.is_none() {
            let resources = Arc::make_mut(&mut index.symbols.resources);
            for row in 0..pack.entries().len() {
                if row % 1024 == 0 {
                    cancel.check()?;
                }
                let entry = pack.entries()[row];
                if full_report
                    && entry.kind() == 0
                    && cubemaps.len() < 64
                    && let Some((_, bpc_texture::Layout::Cubemap)) = pack.texture_header(row)
                {
                    cubemaps.push(json!({
                        "bank": bank, "row": row, "id": format!("0x{:016x}", entry.resource_id)
                    }));
                }
                if linked_kind(entry.kind()) && entry.flags_known() {
                    if resources.len() >= MAX_LINKS {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Zu viele Ressourcen",
                        ));
                    }
                    if !record(
                        resources,
                        entry.kind(),
                        entry.resource_id,
                        (bank, entry.row),
                    ) && issues.len() < 256
                    {
                        issues.push(format!(
                            "Weitere Treffer für {:016x} ausgelassen",
                            entry.resource_id
                        ));
                    }
                }
            }
        }
        let mut payload = |row, kind, limit| document(&mut pack, row, kind, limit);
        // Typ 10 enthält hier den ausgeschriebenen Klassennamen. Auch
        // vollständige und kompakte Schemata liegen direkt nebeneinander.
        if bank == 15 {
            for row in 8176..=8196 {
                if let Some(schema) = payload(row, 10, 65536).and_then(|d| Schema::scatter(&d)) {
                    sources[&schema.name] = json!([bank, row]);
                    index.schemas.insert(key(&schema.name), schema);
                }
            }
        }
        for &(b, r, name) in schemas {
            if let Some(schema) = payload(r, 10, 65536).and_then(|y| Schema::parse(&y, name)) {
                index.schemas.insert(key(name), schema);
                sources[name] = json!([b, r]);
            } else {
                issues.push(format!("Schema {name} in {b}/{r} ungültig"))
            }
        }
        if symbols.is_none() && bank == MATERIALS.0 {
            material_doc = payload(MATERIALS.1, 39, 8 * 1024 * 1024)
                .and_then(Document::parse)
                .and_then(Document::detailed)
                .filter(|s| sector(s, "SectorMaterials").is_some());
            if let Some(materials) = &material_doc {
                index.add_names(materials);
                sources["SectorMaterials"] = json!(MATERIALS);
            } else {
                issues.push("Materialdefinitionen in 10/7865 fehlen".into());
            }
        }
        for &(b, r, marker) in documents {
            if let Some(doc) = payload(r, 39, 16 * 1024 * 1024)
                .and_then(Document::parse)
                .and_then(Document::detailed)
                .filter(|s| sector(s, marker).is_some())
            {
                index.add_names(&doc);
                docs.insert(bank, doc);
                sources[marker] = json!([b, r]);
            } else {
                issues.push(format!("Meandros-Dokument {b}/{r} ungültig"))
            }
        }
    }
    cancel.check()?;
    let world = docs.get(&1).map_or("", String::as_str);
    let scatter = docs
        .get(&15)
        .and_then(|s| sector(s, "SectorScatter"))
        .filter(|s| template_flag(s) == Some(true))
        .and_then(|s| {
            s.find("\"ScatterAssetRuleList\" 1")
                .and_then(|at| scatter::read(&index, &s[at..], &mut issues))
        });
    if scatter.is_none() {
        issues.push("Scatter-Regeln fehlen oder sind ungültig".into())
    }
    let voxels = definitions(&index, world, "VoxelDefinition", &mut issues);
    let environments = definitions(&index, world, "BiomeDefinition", &mut issues);
    let fog = definitions(&index, world, "FogSettings", &mut issues);
    let time = definitions(&index, world, "TimeOfDayData", &mut issues);
    let mut chunks = definitions(&index, world, "ChunkSpawner", &mut issues);
    chunk::resolve(&index, loader, &mut chunks);
    cancel.check()?;
    let mut report = json!({
        "build":REFERENCE_BUILD,"voxels":voxels,"environments":environments,
        "time_of_day":time, "fog_settings":fog, "chunk_spawners":chunks,"scatter":scatter,
    });
    if full_report {
        let mut sectors = Vec::new();
        for (&bank, doc) in &docs {
            cancel.check()?;
            for (name, body, flag) in self::sectors(doc) {
                let (meshes, scenery) = if flag == Some(true) {
                    (scene_meshes(&index, body), Vec::new())
                } else if name.starts_with("SectorSky") || name == "SectorEffects" {
                    (Vec::new(), scene_meshes(&index, body))
                } else {
                    (Vec::new(), Vec::new())
                };
                sectors.push(json!({
                    "bank":bank,"sector":name,"all_nodes_are_templates":flag,
                    "direct_meshes":meshes, "scenery":scenery
                }));
            }
        }
        let materials = definitions(
            &index,
            material_doc.as_deref().unwrap_or_default(),
            "MaterialBehaviour",
            &mut issues,
        );
        let skies = definitions(&index, world, "SkydomeData", &mut issues);
        let minimaps = definitions(&index, world, "UIMiniMapManager", &mut issues);
        report["sources"] = sources;
        report["sectors"] = Value::Array(sectors);
        report["materials"] = Value::Array(materials);
        report["minimaps"] = Value::Array(minimaps);
        report["skydomes"] = Value::Array(skies);
        report["cubemaps"] = Value::Array(cubemaps);
    }
    report["diagnostics"] = json!(issues);
    Ok(report)
}
