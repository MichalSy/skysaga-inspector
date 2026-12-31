use crate::*;
use std::{collections::HashMap, fs, io::Read, path::PathBuf};

mod media;
mod tables;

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
    inventory_original_strings(&mut catalog, &original);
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
                tables::load(&mut catalog, &path);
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
    catalog
        .assets
        .sort_by(|a, b| (a.kind, &a.key, &a.id).cmp(&(b.kind, &b.key, &b.id)));
    resolve(&mut catalog.assets);
    Ok(catalog)
}

fn inventory_original_strings(catalog: &mut Catalog, original: &Path) {
    if catalog.build != Some(REFERENCE_BUILD) {
        return;
    }
    let banks: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .map(|a| a.source.path.clone())
        .collect();
    for path in banks {
        let Ok(pack) = bpc::Archive::open(&original.join(&path)) else {
            continue;
        };
        for entry in pack
            .entries
            .into_iter()
            .filter(|e| e.kind() == 4 && e.flags_known())
        {
            let mut origin = source(SourceKind::Original, &path, catalog.build);
            origin.pointer = Some(format!("/entries/{}", entry.row));
            let bank = Path::new(&path)
                .file_stem()
                .and_then(|p| p.to_str())
                .unwrap_or("BPC");
            catalog.assets.push(Asset {
                id: format!("bpc-text:{path}:{}", entry.row),
                key: format!("{bank}:{}", entry.row),
                name: format!("Sprachtabelle {bank} · {}", entry.row),
                kind: AssetKind::StringTable,
                status: AssetStatus::Metadata,
                source: origin,
                references: Vec::new(),
                data: Some(serde_json::json!({"row":entry.row,"payload_size":entry.unpacked_size})),
                size_bytes: Some(u64::from(entry.stored_size())),
            });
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
