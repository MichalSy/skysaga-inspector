//! ChunkSpawner speichert für Renderpässe eine Ausgangs-ID. Die vier
//! Qualitätsstufen liegen als eigenständige Typ-16-Einträge vor.
use super::{Index, key};
use crate::{bpc::Archive, bpc_crc::crc64, bpc_material};
use serde_json::{Value, json};
use std::path::Path;

fn seed(value: &Value) -> Option<u64> {
    let [id, kind, mode] = value.as_array()?.as_slice() else {
        return None;
    };
    let id = id.as_str()?.strip_prefix("0x")?;
    if kind != "1" || mode != "2" || id.len() != 16 {
        return None;
    }
    u64::from_str_radix(id, 16).ok().filter(|&v| v != 0)
}

fn texture_links(index: &Index, slots: &[(u64, u32)]) -> Value {
    let mut links = json!({});
    for name in ["ambientOcclusionAtlas", "edgeNormalAtlas", "blendNoisemap"] {
        let mut found = slots.iter().filter(|v| v.1 == key(name));
        if let Some((id, _)) = found.next()
            && found.next().is_none()
            && let Some(link) = index.resource(0, &format!("0x{id:016x}"))
        {
            links[name] = link;
        }
    }
    links
}

pub(super) fn resolve(index: &Index, dir: &Path, chunks: &mut [Value]) {
    // Die geprüften Blockmaterialien liegen im selben Archiv wie SectorWorldDef.
    let Ok(mut bank) = Archive::open(&dir.join("ResBank_0001.bpc")) else {
        return;
    };
    for chunk in chunks {
        let Some(fields) = chunk.as_object() else {
            continue;
        };
        let mut variants = json!({});
        for (field, value) in fields.iter().filter(|(k, _)| k.contains("Material")) {
            let Some(base) = seed(value) else { continue };
            for quality in ["ultra", "high", "medium", "low"] {
                let id = crc64(format!(".{quality}").as_bytes(), base);
                let Some(&[(1, row)]) = index.resources.get(&(16, id)).map(Vec::as_slice) else {
                    continue;
                };
                let Some(e) = bank.entries.get(row) else {
                    continue;
                };
                if e.kind() != 16
                    || e.resource_id != id
                    || !e.flags_known()
                    || e.unpacked_size.max(e.stored_size()) > 65536
                {
                    continue;
                }
                let Ok(bytes) = bank.read_payload(row) else {
                    continue;
                };
                if bytes.get(..8) != Some(id.to_le_bytes().as_slice()) {
                    continue;
                }
                let Some(slots) = bpc_material::textures(&bytes) else {
                    continue;
                };
                let Some(mut item) = index.resource(16, &format!("0x{id:016x}")) else {
                    continue;
                };
                if field == "m_solidVoxelMaterial" {
                    item["textures"] = texture_links(index, &slots);
                    item["cEdgeHighlightRange"] = json!(bpc_material::edge_highlight_range(&bytes));
                }
                variants[field][quality] = item;
            }
        }
        chunk["material_variants"] = variants;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_seeds_and_unambiguous_slots_are_resolved() {
        let valid = json!(["0x0000000000001234", "1", "2"]);
        assert_eq!(seed(&valid), Some(0x1234));
        for v in [
            json!(["0x1234", "1", "2"]),
            json!(["0x0000000000001234", "7", "2"]),
            Value::Null,
        ] {
            assert_eq!(seed(&v), None);
        }
        let mut idx = Index::default();
        idx.resources.insert((0, 47), vec![(0, 12)]);
        let slot = (47, key("edgeNormalAtlas"));
        let links = texture_links(&idx, &[slot, (20, 0)]);
        assert_eq!(links["edgeNormalAtlas"]["rows"], json!([[0, 12]]));
        assert!(texture_links(&idx, &[slot, slot])["edgeNormalAtlas"].is_null());
    }
}
