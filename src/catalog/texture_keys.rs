//! Eindeutige, lesende Zuordnung von Textur-Namen über nichtkryptografische Spiel-IDs.
use super::*;
use std::collections::{HashMap, HashSet};

/// Reflektiertes CRC-64/ECMA-Polynom, Init/XOR-Out null, kleingeschriebenes UTF-8.
fn texture_id(name: &str) -> u64 {
    let mut value = 0_u64;
    for b in name.to_lowercase().bytes() {
        value ^= u64::from(b);
        for _ in 0..8 {
            value = (value >> 1)
                ^ if value & 1 == 1 {
                    0xc96c_5795_d787_0f42
                } else {
                    0
                };
        }
    }
    value
}

pub(super) fn apply(assets: &mut [Asset], meshes: &HashMap<String, Option<(String, Provenance)>>) {
    let mut ids = HashMap::<u64, Option<usize>>::new();
    let mut candidates = HashSet::<String>::new();
    let mut icons = Vec::new();
    for (i, asset) in assets.iter().enumerate() {
        if asset.kind == AssetKind::BpcTexture {
            if let Some(id) = asset
                .data
                .as_ref()
                .and_then(|v| v.get("resource_id"))
                .and_then(Value::as_str)
                .and_then(|s| u64::from_str_radix(s, 16).ok())
            {
                ids.entry(id).and_modify(|v| *v = None).or_insert(Some(i));
            }
        } else if matches!(asset.kind, AssetKind::Item | AssetKind::Resource)
            && asset.source.kind == SourceKind::ReferenceBundle
            && asset.key.len() <= 256
        {
            let keys = [
                "t_drop_", "t_tool_", "t_devi_", "t_scen_", "t_scst_", "t_scga_", "t_voxel_",
                "t_proj_", "t_",
            ]
            .map(|namespace| format!("{namespace}{}_icon", asset.key));
            candidates.extend(keys.iter().cloned());
            icons.push((i, keys));
        }
        if asset.source.kind != SourceKind::Original
            && let Some(data) = &asset.data
        {
            collect(data, &mut candidates);
        }
    }
    // Ohne Manifest belegt erst das Paar aus Sprite und gleich großer Maske
    // den aus der exportierten Mesh-Referenz gebildeten Namen.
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
    let item_meshes = icons.iter().filter_map(|(i, _)| {
        meshes
            .get(&assets[*i].key)?
            .as_ref()
            .map(|(mesh, _)| mesh.as_str())
    });
    let visible_meshes = models.values().map(|&i| assets[i].key.as_str());
    for mesh in item_meshes.chain(visible_meshes) {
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
    for (i, keys) in icons {
        let mut matches = keys.iter().filter_map(|key| {
            let Some(Some(j)) = ids.get(&texture_id(key)).copied() else {
                return None;
            };
            assets[j].key.eq_ignore_ascii_case(key).then_some(j)
        });
        let direct = matches.next();
        if matches.next().is_some() {
            continue;
        }
        let (j, source, evidence) = if let Some(j) = direct {
            (
                j,
                assets[i].source.clone(),
                ReferenceEvidence::ItemIconResourceName,
            )
        } else {
            let mut candidates = Vec::new();
            if let Some((mesh, source)) = meshes.get(&assets[i].key).and_then(Option::as_ref)
                && let Some(suffix) = mesh.strip_prefix("o_")
            {
                candidates.push((format!("t_{suffix}_icon"), source.clone(), true));
            }
            if assets[i]
                .data
                .as_ref()
                .and_then(|v| v.get("ObjectType"))
                .and_then(Value::as_str)
                == Some("Tool")
                && let Some(weapon) = assets[i].key.strip_prefix("Weapon_")
            {
                candidates.push((
                    format!("t_tool_{weapon}_icon"),
                    assets[i].source.clone(),
                    false,
                ));
            }
            let mut verified = candidates
                .into_iter()
                .filter_map(|(key, source, from_mesh)| {
                    let id = texture_id(&key);
                    let Some(Some(j)) = ids.get(&id).copied() else {
                        return None;
                    };
                    let data = assets[j].data.as_ref()?;
                    if (data.get("name_origin").is_some() && !paired.contains(&id))
                        || !data
                            .get("name")
                            .and_then(Value::as_str)
                            .is_some_and(|name| name.eq_ignore_ascii_case(&key))
                    {
                        return None;
                    }
                    let evidence = if !from_mesh && data.get("name_origin").is_none() {
                        ReferenceEvidence::ItemIconWeaponManifest
                    } else if from_mesh && data.get("name_origin").is_none() {
                        ReferenceEvidence::ItemIconModelManifest
                    } else if from_mesh && paired.contains(&id) {
                        ReferenceEvidence::ItemIconModelMaskPair
                    } else {
                        return None;
                    };
                    Some((j, source, evidence))
                });
            let Some(candidate) = verified.next() else {
                continue;
            };
            if verified.any(|(j, _, _)| j != candidate.0) {
                continue;
            }
            candidate
        };
        let target_key = assets[j].key.clone();
        let target_id = assets[j].id.clone();
        assets[i].references.push(Reference {
            pointer: "/image/icon".into(),
            source,
            target_kind: AssetKind::BpcTexture,
            target_key,
            status: ReferenceStatus::Resolved,
            evidence: Some(evidence),
            target_ids: vec![target_id],
        });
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
    for a in assets
        .iter_mut()
        .filter(|a| matches!(a.kind, AssetKind::UiLayout | AssetKind::Model))
    {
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

fn collect(data: &Value, names: &mut HashSet<String>) {
    if names.len() >= 100_000 {
        return;
    }
    match data {
        Value::String(s)
            if s.len() <= 256
                && (s.starts_with("t_") || s.starts_with("T_"))
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) =>
        {
            names.insert(s.clone());
        }
        Value::Array(values) => values.iter().for_each(|v| collect(v, names)),
        Value::Object(object) => object.values().for_each(|v| collect(v, names)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texture_names_match_independent_manifest_ids() {
        assert_eq!(texture_id("t_drop_Metal_Ore_icon_mask"), 0x4a8ca68a8b5aeee4);
        assert_eq!(
            texture_id("t_drop_Catalyst_Leather_Weapon_icon"),
            0xd7efad1f249ad120
        );
    }

    fn sample(key: &str, kind: AssetKind, data: Value) -> Asset {
        Asset {
            id: key.into(),
            key: key.into(),
            name: key.into(),
            kind,
            status: AssetStatus::Metadata,
            source: source(SourceKind::Original, "demo.bpc", Some(REFERENCE_BUILD)),
            references: Vec::new(),
            data: Some(data),
            size_bytes: None,
        }
    }

    #[test]
    fn original_models_require_a_matching_manifest_or_an_intact_pair() {
        let model = |key| sample(key, AssetKind::Model, serde_json::json!({"parts":[{}]}));
        let texture = |key| {
            sample(
                key,
                AssetKind::BpcTexture,
                serde_json::json!({
                    "name":null,"resource_id":format!("{:016X}",texture_id(key)),"width":32,"height":32
                }),
            )
        };
        let sprite = "t_demo_Cap_icon";
        let mut assets = vec![
            model("o_demo_Cap"),
            model("o_demo_cap_DROP"),
            texture(sprite),
            texture("t_demo_cap_icon_mask"),
        ];
        let check = |mut a: Vec<Asset>| {
            apply(&mut a, &HashMap::new());
            a[0].references.first().and_then(|r| r.evidence)
        };
        assert_eq!(check(assets[..3].to_vec()), None);
        let mut single = assets[..3].to_vec();
        single[2].data.as_mut().unwrap()["format"] = Value::from(4);
        single.push(model("o_demo_Coat"));
        single.push(texture("t_demo_Coat_icon"));
        let data = single[4].data.as_mut().unwrap();
        data["name"] = Value::from("t_demo_Coat_icon");
        data["format"] = Value::from(2);
        assert_eq!(check(single.clone()), None);
        single[4].data.as_mut().unwrap()["format"] = Value::from(4);
        assert_eq!(check(single), Some(ReferenceEvidence::ModelIconResourceId));
        let mut duplicate = assets.clone();
        duplicate.push(assets[2].clone());
        assert_eq!(check(duplicate), None);
        let mut good = assets.clone();
        apply(&mut good, &HashMap::new());
        assert_eq!(
            good[0].references[0].evidence,
            Some(ReferenceEvidence::ModelIconMaskPair)
        );
        assert_eq!(
            good[1].references[0].evidence,
            Some(ReferenceEvidence::ModelIconBase)
        );
        assert_eq!(good[1].references[0].target_ids, [sprite]);
        assets[3].data.as_mut().unwrap()["width"] = Value::from(64);
        assert_eq!(check(assets.clone()), None);
        assets[2].data.as_mut().unwrap()["name"] = Value::from("mismatched");
        assert_eq!(check(assets.clone()), None);
        assets[2].data.as_mut().unwrap()["name"] = Value::from(sprite);
        assert_eq!(check(assets), Some(ReferenceEvidence::ModelIconManifest));
    }
}
