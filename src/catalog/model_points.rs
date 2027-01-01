//! Manche Modelle haben noch einen benannten Vertexpuffer, aber keinen
//! passenden Actor oder Indexpuffer. Der Puffer belegt nur die einzelnen Punkte.
use crate::bpc_assets::{Pack, id};
use std::collections::HashMap;
use std::io::{Read, Seek};

type Location = (String, usize, u64);

fn model_name(name: &str) -> Option<&str> {
    // Die zweite Variante der Baumteile hat dieselben Positionen und UVs,
    // zusätzlich die für eine Oberflächenvorschau benötigten Normalen.
    let stem = name.strip_suffix(".0.0.vtx").or_else(|| {
        name.strip_suffix(".1.0.vtx")
            .filter(|s| s.starts_with("o_tree_"))
    })?;
    let (base, suffix) = stem.rsplit_once('_')?;
    (base.starts_with("o_")
        && base.len() > 2
        && base.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && suffix.len() == 8
        && suffix.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(base)
}

pub(super) fn collect<R: Read + Seek>(
    banks: &mut [(impl AsRef<str>, Pack<R>)],
) -> HashMap<String, Location> {
    // Ein Manifest kann auch Namen von Puffern anderer Banken enthalten.
    // Es liefert nur Kandidaten. Entscheidend ist die ID des vollständigen Namens.
    let mut candidates = HashMap::new();
    let mut normals = std::collections::HashSet::new();
    for (_, bank) in banks.iter_mut() {
        if let Some(names) = bank.manifest() {
            for bytes in names.split_inclusive(|&b| b == 0) {
                if bytes.len() > 513 {
                    continue;
                }
                let Some(name) = bytes
                    .strip_suffix(&[0])
                    .and_then(|b| std::str::from_utf8(b).ok())
                else {
                    continue;
                };
                let Some(base) = model_name(name) else {
                    continue;
                };
                let id = id(name);
                if name.ends_with(".1.0.vtx") {
                    normals.insert(id);
                }
                candidates
                    .entry(id)
                    .and_modify(|old: &mut Option<String>| {
                        if old.as_deref() != Some(base) {
                            *old = None;
                        }
                    })
                    .or_insert_with(|| Some(base.to_owned()));
            }
        }
    }

    let mut matches = HashMap::new();
    let mut lit = HashMap::new();
    for (path, bank) in banks {
        for row in 0..bank.entries().len() {
            let e = bank.entries()[row];
            if e.kind() != 29 || !e.flags_known() {
                continue;
            }
            let Some(Some(base)) = candidates.get(&e.resource_id) else {
                continue;
            };
            let Some(header) = bank.vertex_header(row) else {
                continue;
            };
            // Miniaturflächen an Drehpunkten sind keine Modellvorschau.
            if header.count < 7 || !header.packed {
                continue;
            }
            let entries = if normals.contains(&e.resource_id) {
                &mut lit
            } else {
                &mut matches
            };
            entries
                .entry(base.clone())
                .and_modify(|old| *old = None)
                .or_insert_with(|| Some((path.as_ref().to_string(), row, e.resource_id)));
        }
    }
    for (key, value) in lit {
        if value.is_some() {
            matches.insert(key, value);
        }
    }
    matches
        .into_iter()
        .filter_map(|(name, point)| Some((name, point?)))
        .collect()
}
