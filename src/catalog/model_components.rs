//! Explizite Anbauten aus den Entitätsköpfen. Die Namen der Eltern und
//! die Actor-IDs der Kinder sind die Schlüssel, nicht gemeinsame Suffixe.
use super::*;
use crate::bpc_tracks::Transform;
use serde_json::json;
use std::collections::BTreeMap;

pub(super) struct Component {
    pub actor: u64,
    pub child: String,
    pub owner: String,
    pub joint: String,
    pub transform: Transform,
    pub source: Provenance,
}

pub(super) fn link(
    assets: &[Asset],
    models: &bpc_assets::ModelIndex,
    components: &[Component],
    links: &mut model_features::Links,
) {
    let mut candidates = BTreeMap::<_, Option<&Component>>::new();
    for c in components {
        let Some(parent) = models.entity(bpc_assets::key(&c.owner)) else {
            continue;
        };
        let Some(child) = models.actor(c.actor) else {
            continue;
        };
        if parent == child
            || links.contains_key(&(parent, child))
            || [parent, child].iter().any(|&i| {
                assets[i]
                    .data
                    .as_ref()
                    .is_none_or(|d| rows(&d["parts"]).is_empty())
            })
        {
            continue;
        }
        candidates
            .entry((parent, child))
            .and_modify(|prior| {
                if prior.is_some_and(|p| {
                    p.transform != c.transform || !p.joint.eq_ignore_ascii_case(&c.joint)
                }) {
                    *prior = None;
                }
            })
            .or_insert(Some(c));
    }
    for (pair, component) in candidates {
        let Some(c) = component else { continue };
        let options = vec![json!({
            "parent_entity":c.owner,
            "attachment":c.child,
            "mount":{"joint":c.joint,"transform":c.transform},
            "source":c.source.pointer,
        })];
        links.insert(
            pair,
            (c.source.clone(), ReferenceEvidence::ModelComponent, options),
        );
    }
}
