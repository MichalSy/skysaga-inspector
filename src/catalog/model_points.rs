//! Manche Modelle haben noch einen benannten Vertexpuffer, aber keinen
//! passenden Actor oder Indexpuffer. Der Puffer belegt nur die einzelnen Punkte.
use crate::{AssetKind, Catalog, bpc, bpc_crc::crc64};
use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::Path;

type Location = (String, usize, u64);

pub(super) fn find(catalog: &Catalog, root: &Path) -> HashMap<String, Location> {
    let mut banks: Vec<_> = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .filter_map(|a| {
            let path = &a.source.path;
            Some((path.as_str(), bpc::Archive::open(&root.join(path)).ok()?))
        })
        .collect();
    collect(&mut banks)
}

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

fn collect<R: Read + Seek>(banks: &mut [(&str, bpc::Archive<R>)]) -> HashMap<String, Location> {
    // Ein Manifest kann auch Namen von Puffern anderer Banken enthalten.
    // Es liefert nur Kandidaten. Entscheidend ist die ID des vollständigen Namens.
    let mut candidates = HashMap::new();
    let mut normals = std::collections::HashSet::new();
    for (_, bank) in banks.iter_mut() {
        for row in 0..bank.entries.len() {
            let e = bank.entries[row];
            let len = if e.compressed() {
                e.unpacked_size
            } else {
                e.size
            };
            if e.kind() != 42 || !e.flags_known() || len > 2 * 1024 * 1024 {
                continue;
            }
            let Ok(names) = bank.read_payload(row) else {
                continue;
            };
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
                let id = crc64(name.to_ascii_lowercase().as_bytes(), 0);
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
        for row in 0..bank.entries.len() {
            let e = bank.entries[row];
            if e.kind() != 29 || !e.flags_known() {
                continue;
            }
            let Some(Some(base)) = candidates.get(&e.resource_id) else {
                continue;
            };
            let mut head = [0; 136];
            if bank.read_prefix(row, &mut head).is_err()
                || head[..8] != e.resource_id.to_le_bytes()
                || head[17] != 29
            {
                continue;
            }
            let word = |at| u32::from_le_bytes(head[at..at + 4].try_into().unwrap());
            let (count, start, stride) = (word(52), word(56), word(112));
            let size = if e.compressed() {
                e.unpacked_size
            } else {
                e.size
            };
            // Miniaturflächen an Drehpunkten sind keine Modellvorschau.
            if !(7..=1_000_000).contains(&count)
                || start < 136
                || stride < 6
                || word(20) != size
                || count
                    .checked_mul(stride)
                    .and_then(|len| start.checked_add(len))
                    != Some(size)
            {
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
                .or_insert_with(|| Some((path.to_string(), row, e.resource_id)));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn bank(rows: &[(u8, u64, Vec<u8>)]) -> bpc::Archive<Cursor<Vec<u8>>> {
        let mut bytes = vec![0u8; 40 + 88 * rows.len()];
        bytes[..8].copy_from_slice(&[0xf5, 0x4e, 0xc5, 0xd4, 6, 0, 64, 0]);
        bytes[24..32].copy_from_slice(&40u64.to_le_bytes());
        bytes[32..36].copy_from_slice(&(88 * rows.len() as u32).to_le_bytes());
        bytes[36..40].copy_from_slice(&(rows.len() as u32).to_le_bytes());
        for (i, (kind, id, payload)) in rows.iter().enumerate() {
            let pos = bytes.len() as u64;
            let at = 40 + 88 * i;
            bytes[at..at + 8].copy_from_slice(&pos.to_le_bytes());
            bytes[at + 24..at + 32].copy_from_slice(&id.to_le_bytes());
            bytes[at + 36..at + 40].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            bytes[at + 68] = *kind;
            bytes.extend_from_slice(payload);
        }
        let len = bytes.len() as u64;
        bytes[16..24].copy_from_slice(&len.to_le_bytes());
        bpc::Archive::read(Cursor::new(bytes)).unwrap()
    }

    fn vertex(id: u64, count: u32) -> Vec<u8> {
        let len = 160 + count * 16;
        let mut p = vec![0; len as usize];
        p[..8].copy_from_slice(&id.to_le_bytes());
        p[17] = 29;
        for (at, value) in [(20, len), (52, count), (56, 160), (112, 16)] {
            p[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        p
    }

    #[test]
    fn tree_keeps_plain_positions_if_the_variant_is_invalid() {
        let names = b"o_tree_Demo_AABB1122.0.0.vtx\0o_tree_Demo_00001111.1.0.vtx\0";
        let a = crc64(b"o_tree_demo_aabb1122.0.0.vtx", 0);
        let b = crc64(b"o_tree_demo_00001111.1.0.vtx", 0);
        for (size, want) in [(12, b), (1, a)] {
            let got = collect(&mut [(
                "a",
                bank(&[
                    (29, a, vertex(a, 12)),
                    (29, b, vertex(b, size)),
                    (42, 1, names.to_vec()),
                ]),
            )]);
            assert_eq!(got["o_tree_Demo"].2, want);
        }
    }

    #[test]
    fn verifies_cross_bank_names_and_rejects_ambiguous_or_damaged_buffers() {
        let names = b"o_Demo_AABB1122.0.0.vtx\0o_Demo_00001111.0.0.vtx\0";
        let a = crc64(b"o_demo_aabb1122.0.0.vtx", 0);
        let b = crc64(b"o_demo_00001111.0.0.vtx", 0);
        let find = |first, second| {
            collect(&mut [
                ("mesh", bank(&[(29, a, first), (29, b, second)])),
                ("names", bank(&[(42, 1, names.to_vec())])),
            ])
        };
        assert_eq!(
            find(vertex(a, 12), vertex(b, 4))["o_Demo"],
            ("mesh".to_owned(), 0, a)
        );
        assert!(find(vertex(a, 12), vertex(b, 12)).is_empty());
        assert!(find(vertex(b, 12), vertex(b, 4)).is_empty());
        let mut malformed = vertex(a, 12);
        malformed[52..56].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(find(malformed, vertex(b, 4)).is_empty());
        assert_eq!(model_name("o_Demo_aaaa1111.0.1.vtx"), None);
        assert_eq!(model_name("o_Demo_notahiD0.0.0.vtx"), None);
    }
}
