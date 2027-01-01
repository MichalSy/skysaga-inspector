//! Eindeutige, lesende Zuordnung von Textur-Namen über nichtkryptografische Spiel-IDs.
use super::*;
use std::collections::{HashMap, HashSet};

use crate::bpc_assets::id as texture_id;

pub(super) fn apply(assets: &mut [Asset], ids: &bpc_assets::TextureIndex) {
    let mut candidates = HashSet::<String>::new();
    for asset in assets.iter().filter(|a| a.kind == AssetKind::Resource) {
        for prefix in [
            "t_drop_", "t_tool_", "t_devi_", "t_scen_", "t_scst_", "t_scga_", "t_voxel_",
            "t_proj_", "t_",
        ] {
            candidates.insert(format!("{prefix}{}_icon", asset.key));
        }
    }
    // Ein Sprite mit gleich großer Maske belegt den vom Actor abgeleiteten Namen.
    let mut paired = HashSet::new();
    let mut paired_masks = HashSet::new();
    let models: HashMap<_, _> = assets
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.kind == AssetKind::Model
                && a.key.len() <= 256
                && a.key.starts_with("o_")
                && a.data.as_ref().is_some_and(|d| {
                    d["point_cloud"] != true && d["parts"].as_array().is_some_and(|p| !p.is_empty())
                })
        })
        .map(|(i, a)| (a.key.to_ascii_lowercase(), i))
        .collect();
    for mesh in models.values().map(|&i| assets[i].key.as_str()) {
        let Some(suffix) = mesh.strip_prefix("o_") else {
            continue;
        };
        let key = format!("t_{suffix}_icon");
        let mask = format!("{key}_mask");
        let id = texture_id(&key);
        let mask_id = texture_id(&mask);
        let (Some(Some(sprite)), Some(Some(mask_index))) =
            (ids.get(&id).copied(), ids.get(&mask_id).copied())
        else {
            continue;
        };
        if icon_pair(&assets[sprite], &key, &assets[mask_index], &mask) {
            paired.insert(id);
            paired_masks.insert(mask_id);
            candidates.insert(key);
            candidates.insert(mask);
        }
    }
    // Eigenständige Icons ohne Maske. Neben der exakten Ressourcen-ID
    // müssen auch Namensraum, Maße und Pixelformat zu belegten Originalen
    // passen. Die Vergleichsgruppe entsteht nur aus Manifesten und Paaren.
    let mut formats = HashSet::new();
    let mut unmasked = Vec::new();
    for &i in models.values() {
        let suffix = &assets[i].key[2..];
        let Some((namespace, _)) = suffix.split_once('_') else {
            continue;
        };
        let key = format!("t_{suffix}_icon");
        let id = texture_id(&key);
        let Some(Some(j)) = ids.get(&id) else {
            continue;
        };
        let Some(data) = &assets[*j].data else {
            continue;
        };
        let (Some(w), Some(h), Some(format)) = (
            data["width"].as_u64(),
            data["height"].as_u64(),
            data["format"].as_u64(),
        ) else {
            continue;
        };
        if w == 0 || w != h {
            continue;
        }
        let signature = (namespace.to_ascii_lowercase(), w, format);
        if let Some(name) = data["name"].as_str() {
            if name.eq_ignore_ascii_case(&key) && data.get("name_origin").is_none() {
                formats.insert(signature);
            }
        } else if paired.contains(&id) {
            formats.insert(signature);
        } else if !ids.contains_key(&texture_id(&format!("{key}_mask"))) {
            unmasked.push((signature, key, id));
        }
    }
    let mut standalone = HashSet::new();
    for (signature, key, id) in unmasked {
        if formats.contains(&signature) {
            candidates.insert(key);
            standalone.insert(id);
        }
    }
    let mut names = HashMap::<usize, Option<String>>::new();
    for key in candidates {
        let Some(Some(i)) = ids.get(&texture_id(&key)).copied() else {
            continue;
        };
        names
            .entry(i)
            .and_modify(|known| match known {
                Some(value) if value.eq_ignore_ascii_case(&key) => {
                    if key < *value {
                        *value = key.clone();
                    }
                }
                _ => *known = None,
            })
            .or_insert(Some(key));
    }
    for (i, key) in names {
        let (Some(key), Some(data)) = (key, assets[i].data.as_mut().and_then(Value::as_object_mut))
        else {
            continue;
        };
        if data.get("name").and_then(Value::as_str).is_some() {
            continue;
        }
        data.insert("name".into(), Value::String(key.clone()));
        let id = texture_id(&key);
        let origin = if paired.contains(&id) || paired_masks.contains(&id) {
            "model_icon_pair"
        } else {
            "resource_id"
        };
        data.insert("name_origin".into(), Value::String(origin.into()));
        assets[i].name = key.clone();
        assets[i].key = key;
    }
    // Die Fallvariante eines vorhandenen Modells darf dessen belegtes
    // Symbol verwenden, sofern kein eigenes Symbol im Archiv vorliegt.
    let lookup = |key: &str| {
        let name = format!("t_{}_icon", key.strip_prefix("o_")?);
        let id = texture_id(&name);
        let index = ids.get(&id).copied().flatten()?;
        let image = &assets[index];
        let data = image.data.as_ref()?;
        if !data["name"].as_str()?.eq_ignore_ascii_case(&name) {
            return None;
        }
        let evidence = if data.get("name_origin").is_none() {
            ReferenceEvidence::ModelIconManifest
        } else if paired.contains(&id) {
            ReferenceEvidence::ModelIconMaskPair
        } else if standalone.contains(&id) {
            ReferenceEvidence::ModelIconResourceId
        } else {
            return None;
        };
        Some((index, evidence))
    };
    let links: Vec<_> = models
        .iter()
        .filter_map(|(key, &i)| {
            let (j, evidence) = lookup(key).or_else(|| {
                let base = key.strip_suffix("_drop")?;
                models.get(base)?;
                Some((lookup(base)?.0, ReferenceEvidence::ModelIconBase))
            })?;
            Some((i, j, evidence))
        })
        .collect();
    for (i, j, evidence) in links {
        let reference = Reference {
            pointer: "/image/model_icon".into(),
            source: assets[i].source.clone(),
            target_kind: AssetKind::BpcTexture,
            target_key: assets[j].key.clone(),
            status: ReferenceStatus::Resolved,
            evidence: Some(evidence),
            target_ids: vec![assets[j].id.clone()],
        };
        assets[i].references.push(reference);
    }
    let keys: HashMap<_, _> = ids
        .values()
        .flatten()
        .map(|&i| (assets[i].id.clone(), assets[i].key.clone()))
        .collect();
    for a in assets.iter_mut().filter(|a| {
        matches!(
            a.kind,
            AssetKind::UiLayout | AssetKind::Model | AssetKind::Resource
        )
    }) {
        for r in &mut a.references {
            if let [id] = r.target_ids.as_slice()
                && let Some(key) = keys.get(id)
            {
                r.target_key = key.clone();
            }
        }
    }
}

fn icon_pair(sprite: &Asset, key: &str, mask: &Asset, mask_key: &str) -> bool {
    let (Some(s), Some(m)) = (&sprite.data, &mask.data) else {
        return false;
    };
    let agrees = |v: &Value, name: &str| {
        v.get("name")
            .and_then(Value::as_str)
            .is_none_or(|n| n.eq_ignore_ascii_case(name))
    };
    sprite.source.build == mask.source.build
        && agrees(s, key)
        && agrees(m, mask_key)
        && ["width", "height"].into_iter().all(|field| {
            let size = s.get(field).and_then(Value::as_u64);
            size.is_some_and(|n| n > 0) && size == m.get(field).and_then(Value::as_u64)
        })
}
