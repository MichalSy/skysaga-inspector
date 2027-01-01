use crate::*;
use std::{collections::HashMap, fs, io::Read, path::PathBuf};

mod media;
mod tables;
mod texture_keys;

#[cfg(test)]
mod tests;

const MAX_JSON: u64 = 64 * 1024 * 1024;
const MAX_WALK_ENTRIES: usize = 50_000;
const MAX_WALK_DEPTH: usize = 32;
const MAX_DIAGNOSTICS: usize = 256;
const MAX_TARGETS: usize = 16;

pub(super) fn build(original: &Path, reference: Option<&Path>) -> io::Result<Catalog> {
    let original = root(original)?;
    let mut catalog = Catalog {
        build: None,
        assets: Vec::new(),
        diagnostics: Vec::new(),
    };
    inventory(&mut catalog, &original);
    inventory_bpc_assets(&mut catalog, &original);
    inventory_bpc_ui(&mut catalog, &original);
    let mut meshes = HashMap::new();
    if let Some(path) = reference {
        match root(path) {
            Ok(path) if catalog.build.is_none_or(|build| build == REFERENCE_BUILD) => {
                if catalog.build.is_none() {
                    note(
                        &mut catalog,
                        source(SourceKind::ReferenceBundle, ".", Some(REFERENCE_BUILD)),
                        "Originalbuild unbekannt; Referenzen gehören separat zu Build 36731",
                    );
                }
                meshes = tables::load(&mut catalog, &path);
                media::load(&mut catalog, &path);
            }
            Ok(_) => note(
                &mut catalog,
                source(SourceKind::ReferenceBundle, ".", Some(REFERENCE_BUILD)),
                "Referenzbuild passt nicht zum Originalbuild; Referenzen nicht eingelesen",
            ),
            Err(error) => note(
                &mut catalog,
                source(SourceKind::ReferenceBundle, ".", Some(REFERENCE_BUILD)),
                error.to_string(),
            ),
        }
    }
    inventory_bpc_meshes(&mut catalog, &original);
    catalog
        .assets
        .sort_by(|a, b| (a.kind, &a.key, &a.id).cmp(&(b.kind, &b.key, &b.id)));
    resolve(&mut catalog.assets);
    texture_keys::apply(&mut catalog.assets, &meshes);
    Ok(catalog)
}

fn inventory_bpc_assets(catalog: &mut Catalog, original: &Path) {
    let banks: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .map(|a| a.source.path.clone())
        .collect();
    for path in banks {
        let Ok(mut pack) = bpc::Archive::open(&original.join(&path)) else {
            continue;
        };
        let manifest_rows: Vec<_> = pack
            .entries
            .iter()
            .filter(|e| e.kind() == 42 && e.flags_known() && e.unpacked_size <= 2 * 1024 * 1024)
            .map(|e| e.row)
            .collect();
        let names = match manifest_rows.as_slice() {
            [row] => pack.read_payload(*row).ok(),
            _ => None,
        };
        let bank = Path::new(&path)
            .file_stem()
            .and_then(|p| p.to_str())
            .unwrap_or("BPC");
        for row in 0..pack.entries.len() {
            let entry = pack.entries[row];
            if !entry.flags_known() || !matches!(entry.kind(), 0 | 4) {
                continue;
            }
            let mut origin = source(SourceKind::Original, &path, catalog.build);
            origin.pointer = Some(format!("/entries/{}", entry.row));
            let (name, key, kind, data) = if entry.kind() == 0 {
                let mut head = [0; 124];
                if pack.read_prefix(row, &mut head).is_err() {
                    continue;
                }
                let Ok(meta) = bpc_texture::metadata(&head) else {
                    continue;
                };
                if !meta.supports_preview() {
                    continue;
                }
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
                    serde_json::json!({"row":entry.row,"resource_id":format!("{:016X}",entry.resource_id),"name":name,"width":meta.width,"height":meta.height,"format":meta.format,"levels":meta.levels}),
                )
            } else {
                (
                    format!("Sprachtabelle {bank} · {}", entry.row),
                    format!("{bank}:{}", entry.row),
                    AssetKind::StringTable,
                    serde_json::json!({"row":entry.row,"payload_size":entry.unpacked_size}),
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

fn inventory_bpc_ui(catalog: &mut Catalog, original: &Path) {
    let mut index = HashMap::<u64, Option<usize>>::new();
    for (i, asset) in catalog
        .assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == AssetKind::BpcTexture)
    {
        if let Some(id) = asset
            .data
            .as_ref()
            .and_then(|d| d.get("resource_id"))
            .and_then(Value::as_str)
            .and_then(|id| u64::from_str_radix(id, 16).ok())
        {
            index
                .entry(id)
                .and_modify(|old| *old = None)
                .or_insert(Some(i));
        }
    }
    let banks: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .map(|a| a.source.path.clone())
        .collect();
    for path in banks {
        let Ok(mut pack) = bpc::Archive::open(&original.join(&path)) else {
            continue;
        };
        for row in 0..pack.entries.len() {
            let entry = pack.entries[row];
            if entry.kind() != 38 || !entry.flags_known() || entry.unpacked_size > 8 * 1024 * 1024 {
                continue;
            }
            let Ok(payload) = pack.read_payload(row) else {
                continue;
            };
            let Some(layout) = bpc_ui::parse_prefix(&payload, payload.len(), entry.resource_id)
            else {
                continue;
            };
            let mut provenance = source(SourceKind::Original, &path, catalog.build);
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
                    if let Some(data) = a.data.as_mut().and_then(Value::as_object_mut) {
                        if let Some(usage) = data
                            .entry("ui_layouts")
                            .or_insert_with(|| Value::Array(Vec::new()))
                            .as_array_mut()
                        {
                            usage.push(Value::String(layout.name.clone()));
                        }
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

fn inventory_bpc_meshes(catalog: &mut Catalog, original: &Path) {
    const DIFFUSE_MAP: u32 = 2853631434;
    let mut textures = HashMap::<u64, Option<usize>>::new();
    for (i, asset) in catalog
        .assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == AssetKind::BpcTexture)
    {
        if let Some(id) = asset
            .data
            .as_ref()
            .and_then(|d| d.get("resource_id"))
            .and_then(Value::as_str)
            .and_then(|id| u64::from_str_radix(id, 16).ok())
        {
            textures
                .entry(id)
                .and_modify(|old| *old = None)
                .or_insert(Some(i));
        }
    }
    let mut crc_names = HashMap::<u64, String>::new();
    for asset in catalog.assets.iter().filter(|a| a.kind == AssetKind::Model) {
        let key = asset.key.to_lowercase();
        crc_names.insert(
            crate::bpc_crc::crc32(key.as_bytes(), 0) as u64,
            asset.key.clone(),
        );
        crc_names.insert(crate::bpc_crc::crc64(key.as_bytes(), 0), asset.key.clone());
    }
    let banks: Vec<String> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .map(|a| a.source.path.clone())
        .collect();
    type Pack = bpc::Archive<std::io::BufReader<std::fs::File>>;
    let mut cache: Vec<Option<Pack>> = Vec::new();
    let mut bank_index: HashMap<String, usize> = HashMap::new();
    for (i, path) in banks.iter().enumerate() {
        bank_index.insert(path.clone(), i);
        cache.push(bpc::Archive::open(&original.join(path)).ok());
    }
    fn read_from(
        cache: &mut [Option<Pack>],
        bank_index: &HashMap<String, usize>,
        path: &String,
        row: usize,
    ) -> Option<Vec<u8>> {
        let idx = *bank_index.get(path.as_str())?;
        let pack = cache[idx].as_mut()?;
        pack.read_payload(row).ok()
    }
    let mut locations = HashMap::<u64, (String, usize, u8)>::new();
    for (i, path) in banks.iter().enumerate() {
        let Some(pack) = cache[i].as_ref() else {
            continue;
        };
        for row in 0..pack.entries.len() {
            let entry = pack.entries[row];
            if !entry.flags_known() {
                continue;
            }
            locations
                .entry(entry.resource_id)
                .or_insert((path.clone(), row, entry.kind()));
        }
    }
    let mut parsed = Vec::new();
    for (i, path) in banks.iter().enumerate() {
        let Some(pack) = cache[i].as_ref() else {
            continue;
        };
        let manifest_rows: Vec<_> = pack
            .entries
            .iter()
            .filter(|e| e.kind() == 42 && e.flags_known() && e.unpacked_size <= 2 * 1024 * 1024)
            .map(|e| e.row)
            .collect();
        let rows: Vec<usize> = (0..pack.entries.len())
            .filter(|row| {
                let e = pack.entries[*row];
                e.kind() == 1 && e.flags_known() && e.unpacked_size <= 32 * 1024 * 1024
            })
            .collect();
        let row_info: Vec<(usize, u64, i32)> = rows
            .iter()
            .map(|&r| (r, pack.entries[r].resource_id, pack.entries[r].name_offset))
            .collect();
        let names = match manifest_rows.as_slice() {
            [row] => read_from(&mut cache, &bank_index, path, *row),
            _ => None,
        };
        for (ri, &row) in rows.iter().enumerate() {
            let Some(payload) = read_from(&mut cache, &bank_index, path, row) else {
                continue;
            };
            let Some(meshes) = bpc_mesh::parse_actor(&payload) else {
                continue;
            };
            let Some(mesh) = meshes
                .iter()
                .find(|m| m.lod == 0 && m.material == 0)
                .or_else(|| meshes.first())
                .copied()
            else {
                continue;
            };
            let (_, resource_id, name_offset) = row_info[ri];
            let name = names
                .as_deref()
                .and_then(|names| manifest_name(names, name_offset))
                .map(str::to_owned)
                .or_else(|| crc_names.get(&resource_id).cloned())
                .or_else(|| bpc_mesh::actor_name(&payload));
            let Some(name) = name else {
                continue;
            };
            let Some((vpath, vrow, _)) = locations.get(&mesh.vertex_buffer).cloned() else {
                continue;
            };
            let Some((ipath, irow, _)) = locations.get(&mesh.index_buffer).cloned() else {
                continue;
            };
            let Some(vpayload) = read_from(&mut cache, &bank_index, &vpath, vrow) else {
                continue;
            };
            let Some(buffer) = bpc_mesh::parse_vertex_buffer(&vpayload) else {
                continue;
            };
            let Some((fpath, frow, _)) = locations.get(&buffer.format_hash).cloned() else {
                continue;
            };
            let Some(fpayload) = read_from(&mut cache, &bank_index, &fpath, frow) else {
                continue;
            };
            let Some(format) = bpc_mesh::parse_vertex_format(&fpayload) else {
                continue;
            };
            let Some(ipayload) = read_from(&mut cache, &bank_index, &ipath, irow) else {
                continue;
            };
            let Some(indices) = bpc_mesh::parse_index_buffer(&ipayload) else {
                continue;
            };
            let Some(data) = bpc_mesh::build_mesh(&buffer, &format, &indices) else {
                continue;
            };
            let mut texture_files = Vec::new();
            let mut seen = std::collections::HashSet::new();
            'outer: for w in (0..payload.len().saturating_sub(8)).step_by(4) {
                let Ok(bytes) = payload[w..w + 8].try_into() else {
                    break;
                };
                let id = u64::from_le_bytes(bytes);
                if !seen.insert(id) {
                    continue;
                }
                let Some((_mpath0, _mrow0, kind)) = locations.get(&id).cloned() else {
                    continue;
                };
                if kind != 36 {
                    continue;
                }
                let Some((mpath, mrow, _)) = locations.get(&id).cloned() else {
                    continue;
                };
                let Some(apayload) = read_from(&mut cache, &bank_index, &mpath, mrow) else {
                    continue;
                };
                let Some((_, sets)) = bpc_mesh::parse_material_appearance(&apayload) else {
                    continue;
                };
                for (hash, set_kind) in sets {
                    if set_kind != DIFFUSE_MAP {
                        continue;
                    }
                    let Some((tpath, trow, _)) = locations.get(&hash).cloned() else {
                        continue;
                    };
                    let Some(Some(asset_i)) = textures.get(&hash).copied() else {
                        continue;
                    };
                    texture_files.push((tpath, trow, hash, asset_i));
                    if texture_files.len() >= 4 {
                        break 'outer;
                    }
                }
            }
            if texture_files.is_empty() {
                let rest = name.strip_prefix("o_").unwrap_or(name.as_str());
                for cand in [format!("t_{rest}_c"), format!("t_{rest}")] {
                    let key = cand.to_lowercase();
                    let c32 = crate::bpc_crc::crc32(key.as_bytes(), 0) as u64;
                    let c64 = crate::bpc_crc::crc64(key.as_bytes(), 0);
                    for id in [c32, c64] {
                        let Some((tpath, trow, _)) = locations.get(&id).cloned() else {
                            continue;
                        };
                        let Some(Some(asset_i)) = textures.get(&id).copied() else {
                            continue;
                        };
                        texture_files.push((tpath, trow, id, asset_i));
                        break;
                    }
                    if !texture_files.is_empty() {
                        break;
                    }
                }
            }
            parsed.push((
                name,
                path.clone(),
                row,
                data,
                texture_files,
                vpath,
                vrow,
                fpath,
                frow,
                ipath,
                irow,
            ));
        }
    }
    let mut counts = HashMap::<String, usize>::new();
    for entry in &parsed {
        *counts.entry(entry.0.clone()).or_insert(0) += 1;
    }
    for (name, path, row, data, texture_files, vpath, vrow, fpath, frow, ipath, irow) in parsed {
        if counts[&name] != 1 {
            continue;
        }
        let target = catalog
            .assets
            .iter()
            .position(|a| a.kind == AssetKind::Model && a.key == name);
        let mut refs = Vec::new();
        let mut texture_json = Vec::new();
        for (n, (tpath, trow, hash, asset_i)) in texture_files.into_iter().enumerate() {
            let pointer = format!("/entries/{row}/mesh/textures/{n}");
            refs.push(Reference {
                pointer: pointer.clone(),
                source: Provenance {
                    pointer: Some(pointer.clone()),
                    ..source(SourceKind::Original, &path, catalog.build)
                },
                target_kind: AssetKind::BpcTexture,
                target_key: catalog.assets[asset_i].key.clone(),
                status: ReferenceStatus::Resolved,
                target_ids: vec![catalog.assets[asset_i].id.clone()],
                evidence: Some(ReferenceEvidence::MeshTextureId),
            });
            texture_json.push(serde_json::json!({
                "path": tpath,
                "row": trow,
                "resource_id": format!("{hash:016X}"),
            }));
        }
        let model_data = serde_json::json!({
            "mesh": {"path": path, "row": row},
            "vertex": {"path": vpath, "row": vrow},
            "index": {"path": ipath, "row": irow},
            "format": {"path": fpath, "row": frow},
            "vertices": data.positions.len(),
            "triangles": data.indices.len() / 3,
            "textures": texture_json,
        });
        match target {
            Some(i) => {
                if let Some(data) = catalog.assets[i]
                    .data
                    .as_mut()
                    .and_then(Value::as_object_mut)
                {
                    if let Some(obj) = model_data.as_object() {
                        for (key, value) in obj {
                            data.insert(key.clone(), value.clone());
                        }
                    }
                }
                catalog.assets[i].references.extend(refs);
            }
            None => catalog.assets.push(Asset {
                id: format!("bpc-mesh:{path}:{row}"),
                key: name.clone(),
                name: name.clone(),
                kind: AssetKind::Model,
                status: AssetStatus::Metadata,
                source: source(SourceKind::Original, &path, catalog.build),
                data: Some(model_data),
                references: refs,
                size_bytes: None,
            }),
        }
    }
}
fn root(path: &Path) -> io::Result<PathBuf> {
    let absolute = path.canonicalize()?;
    if !absolute.metadata()?.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Quellenwurzel ist kein Verzeichnis",
        ));
    }
    Ok(absolute)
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

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        } // Reparse point, etwa Junction
    }
    meta.file_type().is_symlink()
}

// Ausschließlich intern vorgegebene relative Pfade; keine Links unter der Eingabewurzel.
fn read_limited(root: &Path, relative: &str, limit: u64) -> io::Result<Vec<u8>> {
    let mut path = root.to_path_buf();
    let mut segments = relative.split('/').peekable();
    while let Some(segment) = segments.next() {
        path.push(segment);
        let meta = path.symlink_metadata()?;
        if is_link(&meta)
            || if segments.peek().is_some() {
                !meta.is_dir()
            } else {
                !meta.is_file()
            }
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Kein regulärer Dateipfad (Links werden übersprungen)",
            ));
        }
        if segments.peek().is_none() && meta.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Datei überschreitet das Größenlimit",
            ));
        }
    }
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Datei überschreitet das Größenlimit",
        ));
    }
    Ok(data)
}

fn without_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data)
}

fn inventory(catalog: &mut Catalog, root: &Path) {
    let version = if root.join("Client").symlink_metadata().is_ok() {
        "Client/version.txt"
    } else {
        "version.txt"
    };
    match read_limited(root, version, 4096) {
        Ok(data) => {
            catalog.build = std::str::from_utf8(without_bom(&data))
                .ok()
                .and_then(|text| text.lines().next())
                .and_then(|text| text.trim().parse().ok());
            if catalog.build.is_none() {
                note(
                    catalog,
                    source(SourceKind::Original, version, None),
                    "Keine Buildnummer in der ersten Zeile",
                );
            }
        }
        Err(error) => note(
            catalog,
            source(SourceKind::Original, version, None),
            error.to_string(),
        ),
    }
    let build = catalog.build;
    let mut stack = vec![(root.to_path_buf(), String::new(), 0)];
    let mut seen = 0;
    let mut ids = HashMap::new();
    while let Some((dir, prefix, depth)) = stack.pop() {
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

fn resolve(assets: &mut [Asset]) {
    // Referenz-Build und Herkunft sind Teil der Auflösung. Gleichnamige Datensätze
    // derselben Herkunft bleiben mehrdeutig; andere Herkunft ist nur ein Fallback.
    let mut index = HashMap::<_, Vec<_>>::new();
    for asset in assets
        .iter()
        .filter(|asset| asset.status == AssetStatus::Metadata)
    {
        let matches = index
            .entry((
                asset.source.build,
                asset.kind,
                asset.key.clone(),
                asset.source.kind,
            ))
            .or_default();
        if matches.len() < MAX_TARGETS {
            matches.push(asset.id.clone());
        }
    }
    for asset in assets {
        for reference in &mut asset.references {
            let fallback = match reference.source.kind {
                SourceKind::ReferenceBundle => SourceKind::ReferenceDerived,
                SourceKind::ReferenceDerived => SourceKind::ReferenceBundle,
                SourceKind::Original | SourceKind::LocalMedia => continue,
            };
            let lookup = |kind| {
                [reference.source.kind, fallback]
                    .into_iter()
                    .find_map(|source| {
                        index.get(&(
                            reference.source.build,
                            kind,
                            reference.target_key.clone(),
                            source,
                        ))
                    })
            };
            let mut found = lookup(reference.target_kind);
            if found.is_none() && reference.target_kind == AssetKind::Item {
                found = lookup(AssetKind::Resource);
                if found.is_some() {
                    reference.target_kind = AssetKind::Resource;
                }
            }
            if let Some(ids) = found {
                reference.target_ids.clone_from(ids);
                reference.status = if ids.len() == 1 {
                    ReferenceStatus::Resolved
                } else {
                    ReferenceStatus::Ambiguous
                };
            }
        }
    }
}
