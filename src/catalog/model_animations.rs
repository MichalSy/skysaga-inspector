//! Clip-Verzeichnisse sind eigene Originalressourcen im Katalog. Auch
//! Actors ohne sichtbare Geometrie können ein gemeinsam genutztes Set sein.
use super::*;
use serde_json::json;

pub(super) fn read(payload: &[u8], name: &str, origin: &Provenance, row: usize) -> Option<Asset> {
    let clips = bpc_clips::clips(payload)?;
    let actor = crate::bpc_assets::Resource {
        path: origin.path.clone(),
        row,
        resource_id: u64::from_le_bytes(payload.get(..8)?.try_into().ok()?),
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
        let Some(actor) = model.data.as_ref().and_then(bpc_assets::actor_id) else {
            continue;
        };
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

        for (name, origin) in sets.get(&actor).into_iter().flatten() {
            if let Some(set) = clips.get(&models::id(name)) {
                add(set, origin);
            }
        }
    }
    catalog.assets.extend(clips.into_values());
}
