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

pub(super) fn link(assets: &[Asset], components: &[Component], links: &mut model_features::Links) {
    if components.is_empty() {
        return;
    }
    let mut entities = HashMap::<_, Option<usize>>::new();
    let mut actors = HashMap::<_, Option<usize>>::new();
    for (i, a) in assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == AssetKind::Model)
    {
        let Some(data) = &a.data else { continue };
        if data["point_cloud"] == true || data["parts"].as_array().is_none_or(Vec::is_empty) {
            continue;
        }
        let Some(actor) = data["actor"]["resource_id"]
            .as_str()
            .and_then(|k| u64::from_str_radix(k, 16).ok())
        else {
            continue;
        };
        actors
            .entry(actor)
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
        for entity in data["entities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            entities
                .entry(entity.to_ascii_lowercase())
                .and_modify(|v| {
                    if *v != Some(i) {
                        *v = None
                    }
                })
                .or_insert(Some(i));
        }
    }
    let mut candidates = BTreeMap::<_, Option<&Component>>::new();
    for c in components {
        let Some(&Some(parent)) = entities.get(&c.owner.to_ascii_lowercase()) else {
            continue;
        };
        let Some(&Some(child)) = actors.get(&c.actor) else {
            continue;
        };
        // Tierprofile können mehrere Plätze oder Varianten desselben Teils
        // beschreiben. Ihre Zuordnung ist bereits separat geprüft.
        if child == parent
            || assets[child]
                .key
                .to_ascii_lowercase()
                .starts_with("o_crea_")
            || links.contains_key(&(parent, child))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bpc_tracks::IDENTITY;

    fn model(key: &str, entity: &str, actor: u64) -> Asset {
        Asset {
            id: key.into(),
            key: key.into(),
            name: key.into(),
            kind: AssetKind::Model,
            status: AssetStatus::Metadata,
            source: source(SourceKind::Original, "example.bpc", Some(REFERENCE_BUILD)),
            references: Vec::new(),
            data: Some(json!({
                "parts":[{}], "entities":[entity,entity.to_uppercase()],
                "actor":{"resource_id":format!("{actor:016X}")}
            })),
            size_bytes: None,
        }
    }

    fn component() -> Component {
        let mut origin = source(SourceKind::Original, "example.bpc", Some(REFERENCE_BUILD));
        origin.pointer = Some("/entries/7".into());
        let mut transform = IDENTITY;
        transform[1][3] = 0.125;
        Component {
            actor: 0xbb,
            child: "Latch".into(),
            owner: "cabinet".into(),
            joint: "Door".into(),
            transform,
            source: origin,
        }
    }

    fn models() -> [Asset; 2] {
        [
            model("o_cupboard", "Cabinet", 0xaa),
            model("o_part", "Fastener", 0xbb),
        ]
    }

    #[test]
    fn joins_by_parent_entity_and_child_actor_once() {
        let mut links = model_features::Links::new();
        let mut duplicate = component();
        duplicate.joint.make_ascii_uppercase();
        link(&models(), &[component(), duplicate], &mut links);
        assert_eq!(links.len(), 1);
        let (origin, evidence, options) = &links[&(0, 1)];
        assert_eq!(*origin, component().source);
        assert_eq!(*evidence, ReferenceEvidence::ModelComponent);
        assert_eq!(options.len(), 1);
        assert_eq!(options[0]["attachment"], "Latch");
        assert_eq!(options[0]["parent_entity"], "cabinet");
        assert_eq!(options[0]["source"], "/entries/7");
        assert_eq!(
            options[0]["mount"]["transform"],
            json!(component().transform)
        );
        assert_eq!(options[0]["mount"]["joint"], "Door");
    }

    #[test]
    fn skips_ambiguous_or_ineligible_models() {
        let mut links = model_features::Links::new();
        let [parent, child] = models();
        for other in [
            model("o_second", "CABINET", 0xcc),
            model("o_duplicate", "Other", 0xbb),
        ] {
            link(
                &[parent.clone(), child.clone(), other],
                &[component()],
                &mut links,
            );
        }
        let mut points = child.clone();
        points.data.as_mut().unwrap()["point_cloud"] = json!(true);
        let mut empty = child;
        empty.data.as_mut().unwrap()["parts"] = json!([]);
        for other in [points, empty, model("o_crea_antler", "Fastener", 0xbb)] {
            link(&[parent.clone(), other], &[component()], &mut links);
        }
        link(
            &[model("o_loop", "Cabinet", 0xbb)],
            &[component()],
            &mut links,
        );
        assert!(links.is_empty());
    }

    #[test]
    fn rejects_conflicting_mounts_and_preserves_existing_links() {
        let mut links = model_features::Links::new();
        let mut moved = component();
        moved.transform = IDENTITY;
        let mut shifted = component();
        shifted.joint = "Hinge".into();
        for conflict in [moved, shifted] {
            link(&models(), &[component(), conflict, component()], &mut links);
            assert!(links.is_empty());
        }
        let prior = (
            component().source,
            ReferenceEvidence::CreatureMount,
            vec![json!({"slot":"head"})],
        );
        links.insert((0, 1), prior.clone());
        link(&models(), &[component()], &mut links);
        assert_eq!(links[&(0, 1)], prior);
    }
}
