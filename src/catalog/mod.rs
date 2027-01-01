use crate::local::is_link;
use crate::*;
use std::{collections::HashMap, fs};

pub mod levels;
mod meandros;
mod model_animations;
mod model_components;
mod model_entities;
mod model_faces;
mod model_features;
mod model_mounts;
mod model_points;
mod model_sockets;
mod model_styles;
mod model_tribes;
mod models;
mod resources;
mod texture_keys;

use crate::bpc_assets::Banks;
type Location = (usize, usize);
type Locations = HashMap<(u8, u64), Vec<Location>>;

fn record(locations: &mut Locations, kind: u8, id: u64, row: Location) -> bool {
    let hits = locations
        .entry((kind, id))
        .or_insert_with(|| Vec::with_capacity(1));
    if hits.len() == MAX_TARGETS {
        return false;
    }
    hits.push(row);
    true
}

const MAX_WALK_ENTRIES: usize = 50_000;
const MAX_WALK_DEPTH: usize = 32;
const MAX_DIAGNOSTICS: usize = 256;
const MAX_TARGETS: usize = 16;

pub(crate) fn build(
    loader: &bpc_assets::Loader,
) -> io::Result<(Catalog, original_locale::OriginalLocales)> {
    let original = loader.root();
    let mut catalog = Catalog::default();
    inventory(&mut catalog, original, &loader.cancel)?;
    loader.cancel.check()?;
    // Ein Satz offener Indizes pro Inventur. Ihre Reihenfolge bleibt für
    // alle Auswertungen gleich. Rohdaten werden nach dem Lesen verworfen.
    let mut banks = Banks::new();
    for i in 0..catalog.assets.len() {
        let asset = &catalog.assets[i];
        if asset.kind != AssetKind::Container {
            continue;
        }
        if let Err(error) = loader.open_bank(&mut banks, &asset.source.path) {
            loader.cancel.check()?;
            let source = asset.source.clone();
            note(&mut catalog, source, error.to_string());
        }
    }
    catalog.directories = std::sync::Arc::new(
        banks
            .iter()
            .filter_map(|(path, bank)| Some((path.clone(), bank.directory().ok()?)))
            .collect(),
    );
    inventory_bpc_assets(&mut catalog, &mut banks);
    loader.cancel.check()?;
    let textures = bpc_assets::texture_index(&catalog.assets);
    inventory_bpc_ui(&mut catalog, &mut banks, &textures);
    loader.cancel.check()?;
    let mut quests = Vec::new();
    let texts = original_locale::OriginalLocales::from_catalog(&catalog, |r| {
        let (_, bank) = banks.iter_mut().find(|(path, _)| path == &r.path)?;
        let rows = bank.text(r).ok()?;
        quest_content::collect(&mut quests, r, &rows, catalog.build);
        Some(rows)
    });
    catalog.assets.extend(quests);
    loader.cancel.check()?;
    let mut features = model_features::Features::default();
    models::inventory(&mut catalog, banks, textures, &mut features);
    loader.cancel.check()?;
    catalog
        .assets
        .sort_by(|a, b| (a.kind, &a.key, &a.id).cmp(&(b.kind, &b.key, &b.id)));
    catalog.models = bpc_assets::ModelIndex::build(&catalog.assets);
    features.link(&mut catalog.assets, &catalog.models);
    let textures = bpc_assets::texture_index(&catalog.assets);
    resources::link(&mut catalog.assets, &catalog.models, &textures);
    texture_keys::apply(&mut catalog.assets, &textures);
    loader.cancel.check()?;
    Ok((catalog, texts))
}

fn inventory_bpc_assets(catalog: &mut Catalog, banks: &mut [(String, bpc_assets::Pack)]) {
    for (path, pack) in banks {
        let names = pack.manifest();
        let bank = Path::new(path.as_str())
            .file_stem()
            .and_then(|p| p.to_str())
            .unwrap_or("BPC");
        for row in 0..pack.entries().len() {
            let entry = pack.entries()[row];
            if !entry.flags_known() || !matches!(entry.kind(), 0 | 4) {
                continue;
            }
            let mut origin = source(SourceKind::Original, path, catalog.build);
            origin.pointer = Some(format!("/entries/{}", entry.row));
            let (name, key, kind, data) = if entry.kind() == 0 {
                let Some((meta, layout)) = pack.texture_header(row) else {
                    continue;
                };
                let layout = match layout {
                    bpc_texture::Layout::Image => "image",
                    bpc_texture::Layout::Cubemap => "cubemap",
                    bpc_texture::Layout::Skydome => "skydome",
                };
                let name = names
                    .as_deref()
                    .and_then(|names| manifest_name(names, entry.name_offset));
                let key = name
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("0x{:016X}", entry.resource_id));
                (
                    key.clone(),
                    key,
                    AssetKind::BpcTexture,
                    serde_json::json!({"row":entry.row,"resource_id":format!("{:016X}",entry.resource_id),"name":name,"width":meta.width,"height":meta.height,"format":meta.format,"levels":meta.levels,"layout":layout}),
                )
            } else {
                (
                    format!("Sprachtabelle {bank} · {}", entry.row),
                    format!("{bank}:{}", entry.row),
                    AssetKind::StringTable,
                    serde_json::json!({"row":entry.row,"resource_id":format!("{:016X}",entry.resource_id),"payload_size":entry.decoded_size()}),
                )
            };
            let prefix = if kind == AssetKind::BpcTexture {
                "bpc-texture"
            } else {
                "bpc-text"
            };
            catalog.assets.push(Asset {
                id: format!("{prefix}:{path}:{}", entry.row),
                key,
                name,
                kind,
                status: AssetStatus::Metadata,
                source: origin,
                references: Vec::new(),
                data: Some(data),
                size_bytes: Some(u64::from(entry.stored_size())),
            });
        }
    }
}

fn inventory_bpc_ui(
    catalog: &mut Catalog,
    banks: &mut [(String, bpc_assets::Pack)],
    index: &bpc_assets::TextureIndex,
) {
    for (path, pack) in banks {
        for row in 0..pack.entries().len() {
            let entry = pack.entries()[row];
            if entry.kind() != 38 || !entry.flags_known() || entry.unpacked_size > 8 * 1024 * 1024 {
                continue;
            }
            let Ok(payload) = pack.read_once(row, 38, 8 * 1024 * 1024) else {
                continue;
            };
            let Some(layout) = bpc_ui::parse_prefix(&payload, payload.len(), entry.resource_id)
            else {
                continue;
            };
            let mut provenance = source(SourceKind::Original, path, catalog.build);
            provenance.pointer = Some(format!("/entries/{row}"));
            let mut refs = Vec::new();
            let mut seen = std::collections::HashSet::new();
            if let Some(section) = layout.sections.iter().find(|section| section.tag == "iVAL") {
                for (offset, value) in payload[section.offset..section.offset + section.size]
                    .windows(8)
                    .step_by(4)
                    .enumerate()
                {
                    let id = u64::from_le_bytes(value.try_into().unwrap());
                    let Some(Some(i)) = index.get(&id).copied() else {
                        continue;
                    };
                    if !seen.insert(i) {
                        continue;
                    }
                    let a = &mut catalog.assets[i];
                    if let Some(data) = a.data.as_mut().and_then(Value::as_object_mut)
                        && let Some(usage) = data
                            .entry("ui_layouts")
                            .or_insert_with(|| Value::Array(Vec::new()))
                            .as_array_mut()
                    {
                        usage.push(Value::String(layout.name.clone()));
                    }
                    let pointer = format!("/entries/{row}/iVAL/{}", offset * 4);
                    refs.push(Reference {
                        pointer: pointer.clone(),
                        source: Provenance {
                            pointer: Some(pointer),
                            ..provenance.clone()
                        },
                        target_kind: AssetKind::BpcTexture,
                        target_key: a.key.clone(),
                        status: ReferenceStatus::Resolved,
                        target_ids: vec![a.id.clone()],
                        evidence: Some(ReferenceEvidence::UiTextureIdValueMatch),
                    });
                }
            }
            catalog.assets.push(Asset { id:format!("bpc-ui:{path}:{row}"), key:layout.name.clone(), name:layout.name, kind:AssetKind::UiLayout, status:AssetStatus::Metadata, source:provenance, references:refs, data:Some(serde_json::json!({"row":row,"resource_id":format!("{:016X}",entry.resource_id),"sections":layout.sections})), size_bytes:Some(u64::from(entry.stored_size())) });
        }
    }
}

fn manifest_name(names: &[u8], offset: i32) -> Option<&str> {
    let start = usize::try_from(offset).ok()?;
    if start > 0 && names.get(start - 1).copied() != Some(0) {
        return None;
    }
    let bytes = names.get(start..)?;
    let end = bytes.iter().take(513).position(|&b| b == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    (!text.trim().is_empty() && !text.chars().any(char::is_control)).then_some(text)
}

fn source(kind: SourceKind, path: &str, build: Option<u32>) -> Provenance {
    Provenance {
        kind,
        path: path.into(),
        pointer: None,
        build,
    }
}

fn note(catalog: &mut Catalog, source: Provenance, message: impl Into<String>) {
    let message = match catalog.diagnostics.len() {
        n if n < MAX_DIAGNOSTICS - 1 => message.into(),
        n if n == MAX_DIAGNOSTICS - 1 => {
            "Diagnoselimit erreicht; weitere Meldungen ausgelassen".into()
        }
        _ => return,
    };
    catalog.diagnostics.push(Diagnostic { source, message });
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn inventory(
    catalog: &mut Catalog,
    root: &Path,
    cancel: &bpc_assets::Cancellation,
) -> io::Result<()> {
    let version = format!("{}version.txt", local::client_prefix(root));
    match local::build_number(root, &version) {
        Ok(build) => {
            catalog.build = build;
            if catalog.build.is_none() {
                note(
                    catalog,
                    source(SourceKind::Original, &version, None),
                    "Keine Buildnummer in der ersten Zeile",
                );
            }
        }
        Err(error) => note(
            catalog,
            source(SourceKind::Original, &version, None),
            error.to_string(),
        ),
    }
    let build = catalog.build;
    let mut stack = vec![(root.to_path_buf(), String::new(), 0)];
    let mut seen = 0;
    let mut ids = HashMap::new();
    while let Some((dir, prefix, depth)) = stack.pop() {
        cancel.check()?;
        let entries = match dir.read_dir() {
            Ok(entries) => entries,
            Err(error) => {
                note(
                    catalog,
                    source(SourceKind::Original, &prefix, build),
                    error.to_string(),
                );
                continue;
            }
        };
        let mut entries = entries
            .take(MAX_WALK_ENTRIES - seen + 1)
            .collect::<Vec<_>>();
        let limit = seen + entries.len() > MAX_WALK_ENTRIES;
        if limit {
            entries.pop();
        }
        seen += entries.len();
        entries.sort_by_key(|entry| entry.as_ref().ok().map(fs::DirEntry::file_name));
        for entry in entries {
            cancel.check()?;
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    note(
                        catalog,
                        source(SourceKind::Original, &prefix, build),
                        error.to_string(),
                    );
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.eq_ignore_ascii_case("ref-projects") {
                continue;
            }
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let meta = match entry.path().symlink_metadata() {
                Ok(meta) => meta,
                Err(error) => {
                    note(
                        catalog,
                        source(SourceKind::Original, &path, build),
                        error.to_string(),
                    );
                    continue;
                }
            };
            if is_link(&meta) {
                note(
                    catalog,
                    source(SourceKind::Original, &path, build),
                    "Link oder Reparse Point übersprungen",
                );
            } else if meta.is_dir() {
                if depth < MAX_WALK_DEPTH {
                    stack.push((entry.path(), path, depth + 1));
                } else {
                    note(
                        catalog,
                        source(SourceKind::Original, &path, build),
                        "Verzeichnistiefe überschreitet das Limit",
                    );
                }
            } else if meta.is_file() {
                let kind = if Path::new(&name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case("bpc"))
                {
                    AssetKind::Container
                } else {
                    AssetKind::File
                };
                let id = unique_id(&mut ids, &("original:".to_owned() + &escape(&path)));
                catalog.assets.push(Asset {
                    id,
                    key: path.clone(),
                    name,
                    kind,
                    status: AssetStatus::Inventoried,
                    source: source(SourceKind::Original, &path, build),
                    references: Vec::new(),
                    data: None,
                    size_bytes: Some(meta.len()),
                });
            }
        }
        if limit {
            note(
                catalog,
                source(SourceKind::Original, ".", build),
                "Inventurlimit erreicht",
            );
            break;
        }
    }
    Ok(())
}

fn escape(part: &str) -> String {
    part.replace('~', "~0").replace('/', "~1")
}

fn unique_id(ids: &mut HashMap<String, usize>, base: &str) -> String {
    let count = ids.entry(base.to_owned()).or_default();
    *count += 1;
    if *count == 1 {
        base.into()
    } else {
        format!("{base}/{count}")
    }
}
