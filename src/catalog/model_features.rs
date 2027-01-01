//! Körperteile und direkte Anbauten aus den Entitätsvorlagen in BPC-Typ 39.
use super::*;
use serde_json::json;
use std::collections::BTreeMap;

type Bodies = BTreeMap<String, Option<([[u32; 4]; 2], Provenance)>>;
pub(super) type Links = BTreeMap<(usize, usize), (Provenance, ReferenceEvidence, Vec<Value>)>;

#[derive(Default)]
pub(super) struct Features {
    pub eyes: model_faces::Profiles,
    pub sockets: Value,
    pub animation: Option<(String, Provenance)>,
    components: Vec<model_components::Component>,
    bodies: Bodies,
}

impl Features {
    pub fn read_mounts(&mut self, doc: &meandros::Document, source: &Provenance) {
        self.eyes.read(doc);
        for (tribe, ids) in model_tribes::variants(doc) {
            self.bodies
                .entry(tribe.to_ascii_lowercase())
                .and_modify(|old| {
                    if !matches!(old, Some((previous, _)) if previous == &ids) {
                        *old = None;
                    }
                })
                .or_insert_with(|| Some((ids, source.clone())));
        }
        model_mounts::collect(doc, |child, parent, joint, transform, actor| {
            self.components.push(model_components::Component {
                child: child.into(),
                owner: parent.into(),
                joint: joint.into(),
                actor,
                transform,
                source: source.clone(),
            });
        });
    }

    pub fn link(&self, assets: &mut [Asset], models: &bpc_assets::ModelIndex) {
        let mut links = Links::new();
        let mut animations = BTreeMap::new();
        for (tribe, pair) in &self.bodies {
            let Some((bodies, origin)) = pair else {
                continue;
            };
            // Die Tiere nutzen in beiden Spalten denselben Körper. Die Paare
            // bei den Figuren sind zusätzlich über den zweiten Eintrag belegt.
            let paired = bodies[0] != bodies[1];
            if paired
                && self
                    .bodies
                    .get(&format!("{tribe}_female"))
                    .and_then(Option::as_ref)
                    .is_none_or(|(other, _)| other != bodies)
            {
                continue;
            }
            for (gender, body) in ["Male", "Female"].into_iter().zip(bodies) {
                let Some(parent) = models.entity(body[1]) else {
                    continue;
                };
                for (slot, &crc) in model_tribes::PARTS.into_iter().zip(body) {
                    let Some(child) = models.entity(crc) else {
                        continue;
                    };
                    if child == parent || crc == 0 {
                        continue;
                    }
                    let mut option = json!({"slot":slot, "tribe":tribe, "attachment":assets[child].key, "entity_crc":format!("{crc:08x}")});
                    if paired {
                        option["gender"] = json!(gender);
                        if let Some((set, source)) = &self.animation {
                            animations.insert((parent, set.to_ascii_lowercase()), source);
                        }
                    }
                    links.insert(
                        (parent, child),
                        (
                            origin.clone(),
                            ReferenceEvidence::CreatureBody,
                            vec![option],
                        ),
                    );
                }
                if !paired {
                    break;
                }
            }
        }
        link_body_animations(assets, animations);
        model_components::link(assets, models, &self.components, &mut links);
        store_links(assets, links);
    }
}

fn store_links(assets: &mut [Asset], links: Links) {
    for ((parent, child), (source, kind, options)) in links {
        for (from, to, field) in [(parent, child, "features"), (child, parent, "feature_of")] {
            let target = &assets[to];
            let key = target.key.clone();
            let id = target.id.clone();
            let owner = &mut assets[from];
            let Some(data) = owner.data.as_mut().and_then(Value::as_object_mut) else {
                continue;
            };
            let Some(records) = data
                .entry(field)
                .or_insert_with(|| json!([]))
                .as_array_mut()
            else {
                continue;
            };
            let pointer = format!("/{field}/{}", records.len());
            records.push(json!({"model":key,"options":options}));
            owner.references.push(Reference {
                pointer,
                source: source.clone(),
                target_kind: AssetKind::Model,
                target_key: key,
                status: ReferenceStatus::Resolved,
                evidence: Some(kind),
                target_ids: vec![id],
            });
        }
    }
}

fn link_body_animations(assets: &mut [Asset], pending: BTreeMap<(usize, String), &Provenance>) {
    if pending.is_empty() {
        return;
    }
    let mut ids = HashMap::new();
    for (i, set) in assets
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == AssetKind::Animation && a.source.kind == SourceKind::Original)
    {
        ids.entry(set.key.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
    }
    for ((model, key), source) in pending {
        let Some(&Some(i)) = ids.get(&key) else {
            continue;
        };
        let set = &assets[i];
        if assets[model]
            .references
            .iter()
            .any(|r| r.target_ids.contains(&set.id))
        {
            continue;
        }
        let link = Reference {
            source: source.clone(),
            pointer: source.pointer.clone().unwrap_or_default(),
            target_kind: AssetKind::Animation,
            target_key: set.key.clone(),
            target_ids: vec![set.id.clone()],
            status: ReferenceStatus::Resolved,
            evidence: Some(ReferenceEvidence::CreatureBody),
        };
        assets[model].references.push(link);
    }
}
