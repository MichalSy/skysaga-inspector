//! Clip-Verzeichnisse sind eigene Originalressourcen im Katalog. Auch
//! Actors ohne sichtbare Geometrie können ein gemeinsam genutztes Set sein.
use super::*;
use serde_json::json;

pub(super) fn read(payload: &[u8], name: &str, origin: &Provenance, row: usize) -> Option<Asset> {
    let clips = bpc_clips::clips(payload)?;
    let actor = bpc_mesh::Resource {
        path: origin.path.clone(),
        row,
        resource_id: format!(
            "{:016X}",
            u64::from_le_bytes(payload.get(..8)?.try_into().ok()?)
        ),
    };
    if clips.is_empty() {
        return None;
    }
    Some(Asset {
        id: format!("bpc-clips:{}:{row}", origin.path),
        key: name.to_owned(),
        name: name.to_owned(),
        kind: AssetKind::Animation,
        status: AssetStatus::Metadata,
        source: origin.clone(),
        references: Vec::new(),
        data: Some(json!({"actor":actor,"Anims":[{"Name":name, "Clips":clips}]})),
        size_bytes: None,
    })
}

pub(super) fn link(catalog: &mut Catalog, sets: &model_entities::Sets, clips: HashMap<u64, Asset>) {
    for model in catalog
        .assets
        .iter_mut()
        .filter(|a| a.kind == AssetKind::Model)
    {
        let Some(actor) = model
            .data
            .as_ref()
            .and_then(|d| d["actor"]["resource_id"].as_str())
            .and_then(|s| u64::from_str_radix(s, 16).ok())
        else {
            continue;
        };
        // Ein Referenzschlüssel hilft auch dann, wenn der kompakte
        // Entitätsbaustein in der Originalinstallation fehlt.
        let extra: Vec<_> = model
            .references
            .iter()
            .filter(|r| {
                r.source.kind == SourceKind::ReferenceBundle
                    && r.target_kind == AssetKind::Animation
            })
            .filter_map(|r| clips.get(&models::id(&r.target_key)))
            .collect();
        let mut add = |set: &Asset, source: &Provenance| {
            if !model
                .references
                .iter()
                .any(|r| r.target_ids.contains(&set.id))
            {
                model.references.push(Reference {
                    pointer: source.pointer.clone().unwrap_or_default(),
                    source: source.clone(),
                    target_kind: AssetKind::Animation,
                    target_key: set.key.clone(),
                    target_ids: vec![set.id.clone()],
                    status: ReferenceStatus::Resolved,
                    evidence: None,
                });
            }
        };
        if let Some(set) = clips.get(&actor) {
            add(set, &set.source);
        }
        // Die zusätzliche Variante aus GeoData kann bei gleichem Actor
        // ihren eigenen AnimSet-Schlüssel haben. Nur diesen übernehmen.
        let variant = model
            .key
            .strip_suffix("_anims")
            .and_then(|_| model.key.split_once("_a_"))
            .map(|(_, tail)| format!("a_{tail}"));
        for (name, origin) in sets.get(&actor).into_iter().flatten() {
            if variant
                .as_ref()
                .is_none_or(|v| v.eq_ignore_ascii_case(name))
                && let Some(set) = clips.get(&models::id(name))
            {
                add(set, origin);
            }
        }
        for set in extra {
            add(set, &set.source);
        }
    }
    // GeoData gruppiert einige große Cliplisten. Die einzelnen Clips und
    // Zeitwerte stammen weiterhin aus dem Actor. Alle übrigen bleiben
    // auch dann verfügbar, wenn im Export eine Gruppe fehlt.
    let mut groups = HashMap::new();
    for a in &catalog.assets {
        if a.kind == AssetKind::Animation
            && a.source.kind == SourceKind::ReferenceBundle
            && let Some(data) = &a.data
            && data["Anims"].is_array()
        {
            groups
                .entry(models::id(&a.key))
                .and_modify(|v| *v = None)
                .or_insert(Some(a));
        }
    }
    let mut original = Vec::new();
    for (hash, mut set) in clips {
        if let Some(Some(group)) = groups.get(&hash)
            && let Some(data) = &mut set.data
            && let Some(anims) = group.data.as_ref().and_then(|d| d["Anims"].as_array())
            && let Some(result) = group_clips(&data["Anims"][0]["Clips"], anims)
        {
            data["Anims"] = Value::Array(result);
            data["group_source"] = json!(group.source);
        }
        original.push(set);
    }
    catalog.assets.extend(original);
}

fn group_clips(clips: &Value, groups: &[Value]) -> Option<Vec<Value>> {
    if groups.len() <= 1 {
        return None;
    }
    let mut names = HashMap::new();
    for group in groups {
        let name = group["Name"].as_str()?;
        for clip in group["Clips"].as_array()? {
            names
                .entry(clip["Name"].as_str()?.to_ascii_lowercase())
                .and_modify(|old| *old = None)
                .or_insert(Some(name));
        }
    }
    let mut result = std::collections::BTreeMap::<_, Vec<_>>::new();
    let mut other = Vec::new();
    for clip in clips.as_array()? {
        if let Some(Some(name)) = names.get(&clip["Name"].as_str()?.to_ascii_lowercase()) {
            result.entry(name).or_default().push(clip);
        } else {
            other.push(clip);
        }
    }
    if result.is_empty() {
        return None;
    }
    let mut rows: Vec<_> = result
        .into_iter()
        .map(|(name, clips)| json!({"Name":name,"Clips":clips}))
        .collect();
    if !other.is_empty() {
        rows.push(json!({"Clips":other}));
    }
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_keep_original_time_and_unmatched_clips() {
        let data = json!([{"Name":"open","Length":1.5},{"Name":"idle","Length":0.0}]);
        let groups = [
            json!({"Name":"start","Clips":[{"Name":"OPEN","Length":5.0}]}),
            json!({"Name":"end","Clips":[{"Name":"close"}]}),
        ];
        let result = group_clips(&data, &groups).unwrap();
        assert_eq!(result[0]["Name"], "start");
        assert_eq!(result[0]["Clips"][0], data[0]);
        assert_eq!(result[1]["Clips"][0], data[1]);
        assert!(group_clips(&data, &[groups[0].clone(), groups[0].clone()]).is_none());
    }
}
