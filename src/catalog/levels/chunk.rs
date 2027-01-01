//! ChunkSpawner speichert für Renderpässe eine Ausgangs-ID. Die vier
//! Qualitätsstufen liegen als eigenständige Typ-16-Einträge vor.
use super::{Index, key};
use crate::{bpc_assets::Loader, bpc_crc::crc64, bpc_material};
use serde_json::{Value, json};

fn seed(value: &Value) -> Option<u64> {
    let [id, kind, mode] = value.as_array()?.as_slice() else {
        return None;
    };
    if kind != "1" || mode != "2" {
        return None;
    }
    crate::bpc_assets::link_id(id.as_str()?).filter(|&v| v != 0)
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

pub(super) fn resolve(index: &Index, loader: &Loader, chunks: &mut [Value]) {
    for chunk in chunks {
        let Some(fields) = chunk.as_object() else {
            continue;
        };
        let mut variants = json!({});
        for (field, value) in fields.iter().filter(|(k, _)| k.contains("Material")) {
            let Some(base) = seed(value) else { continue };
            for quality in ["ultra", "high", "medium", "low"] {
                let id = crc64(format!(".{quality}").as_bytes(), base);
                let Some(mut item) = index.resource(16, &format!("0x{id:016x}")) else {
                    continue;
                };
                let Some(link) = loader.resolve(&item, 16) else {
                    continue;
                };
                let Ok(bytes) = loader.read(&link, 16, 65536) else {
                    continue;
                };
                let Some(slots) = bpc_material::textures(&bytes) else {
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
