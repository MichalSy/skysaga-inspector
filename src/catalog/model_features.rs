//! Belegte Tierbestandteile. Aktive Varianten, direkte Elternbeziehungen und
//! die allgemeine Freigabe für eine Tierart sind getrennte Nachweise.
use super::*;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

type Meshes = HashMap<String, Option<(String, Provenance)>>;
type Bodies = BTreeMap<String, BTreeMap<String, Option<(u32, Provenance)>>>;
pub(super) type Links = BTreeMap<(usize, usize), (Provenance, ReferenceEvidence, Vec<Value>)>;
type Targets = HashMap<String, Option<usize>>;

#[derive(Default)]
pub(super) struct Features {
    lists: HashMap<String, Vec<Part>>,
    types: Vec<(String, Part)>,
    mounts: Vec<(String, Part)>,
    pub(super) eyes: model_faces::Profiles,
    pub(super) characters: model_characters::Characters,
    components: Vec<model_components::Component>,
    bodies: Bodies,
    tribes: HashMap<String, Option<String>>,
    animations: HashMap<String, (String, Provenance)>,
    styles: HashMap<String, Option<u32>>,
    additional: HashMap<String, Vec<String>>,
}

struct Part {
    entry: usize,
    entity: String,
    slot: String,
    source: Provenance,
}

pub(super) fn name(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        !s.is_empty() && s.len() <= 256 && s.is_ascii() && !s.chars().any(char::is_control)
    })
}

pub(super) fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn unique(rows: &[Value]) -> HashMap<String, (usize, &Value)> {
    let mut result = HashMap::new();
    let mut collisions = HashSet::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(key) = name(&row["Name"]).map(str::to_ascii_lowercase) else {
            continue;
        };
        if result.insert(key.clone(), (i, row)).is_some() {
            collisions.insert(key);
        }
    }
    result.retain(|k, _| !collisions.contains(k));
    result
}

impl Features {
    pub fn read(&mut self, geo: &Value, source: &Provenance) {
        self.characters.read(geo, source);
        let attachments = rows(&geo["CharacterAttachments"]);
        let profiles = rows(&geo["CharacterCustomisationLists"]);
        if attachments.len() > 20_000 || profiles.len() > 20_000 {
            return;
        }
        let attachments = unique(attachments);
        let at = |pointer| Provenance {
            pointer: Some(pointer),
            ..source.clone()
        };
        // Für zusammengesetzte Kreaturen verweist der Export nur auf das
        // gemeinsame Skelett. Den AnimSet-Namen pro Entität merken.
        if rows(&geo["ExportedEntityInfos"]).len() <= 20_000 {
            for (entity, (i, row)) in unique(rows(&geo["ExportedEntityInfos"])) {
                if let Some(set) = name(&row["AnimSet"]) {
                    self.animations.insert(
                        entity,
                        (
                            set.to_owned(),
                            at(format!("/ExportedEntityInfos/{i}/AnimSet")),
                        ),
                    );
                }
            }
        }
        for (entity, (i, row)) in &attachments {
            let extra: Vec<_> = rows(&row["AdditionalLocations"])
                .iter()
                .filter_map(name)
                .take(8)
                .map(str::to_owned)
                .collect();
            if !extra.is_empty() {
                self.additional.insert(entity.clone(), extra);
            }
            if let (Some(tribe), Some(slot)) =
                (name(&row["LockedToTribe"]), name(&row["PrimaryLocation"]))
            {
                self.types.push((
                    format!("Customisable{tribe}"),
                    Part {
                        entry: 0,
                        entity: entity.clone(),
                        slot: slot.to_owned(),
                        source: at(format!("/CharacterAttachments/{i}/LockedToTribe")),
                    },
                ));
            }
        }
        let mut budget = 65_536;
        for (_, (i, profile)) in unique(profiles) {
            let Some(list) = name(&profile["Name"]) else {
                continue;
            };
            for (j, entry) in rows(&profile["Entries"]).iter().enumerate() {
                if entry["Frequency"].as_f64().is_some_and(|v| v <= 0.) {
                    continue;
                }
                let Some(tribe) = name(&entry["Tribe"]) else {
                    continue;
                };
                let tribe_key = tribe.to_ascii_lowercase();
                self.tribes
                    .entry(list.to_ascii_lowercase())
                    .and_modify(|v| {
                        if v.as_ref() != Some(&tribe_key) {
                            *v = None
                        }
                    })
                    .or_insert(Some(tribe_key));
                let Some(slots) = entry["AttachmentEntries"].as_object() else {
                    continue;
                };
                for (slot, values) in slots {
                    if slot.is_empty() || slot.len() > 128 {
                        continue;
                    }
                    for (k, v) in rows(&values["ValidAttachments"]["Values"])
                        .iter()
                        .enumerate()
                    {
                        if budget == 0 {
                            self.lists.clear();
                            return;
                        }
                        budget -= 1;
                        let Some(entity) = name(&v["CharacterAttachment"]) else {
                            continue;
                        };
                        let Some((_, a)) = attachments.get(&entity.to_ascii_lowercase()) else {
                            continue;
                        };
                        if name(&a["LockedToTribe"]) != Some(tribe)
                            || name(&a["PrimaryLocation"]) != Some(slot.as_str())
                        {
                            continue;
                        }
                        let path = format!(
                            "/CharacterCustomisationLists/{i}/Entries/{j}/AttachmentEntries/{}/ValidAttachments/Values/{k}/CharacterAttachment",
                            slot.replace('~', "~0").replace('/', "~1")
                        );
                        self.lists.entry(list.to_owned()).or_default().push(Part {
                            entry: j,
                            entity: entity.to_owned(),
                            slot: slot.clone(),
                            source: at(path),
                        });
                    }
                }
            }
        }
    }

    pub fn read_mounts(&mut self, bytes: &[u8], bank: &Provenance, row: usize) {
        self.characters.read_mounts(bytes, bank, row);
        self.eyes.read(bytes);
        model_tribes::collect(bytes, |tribe, part, crc| {
            if self.bodies.len() < 2048 {
                self.bodies
                    .entry(tribe.to_ascii_lowercase())
                    .or_default()
                    .entry(part.to_owned())
                    .and_modify(|v| {
                        if !matches!(v,Some((value,_)) if *value==crc) {
                            *v = None;
                        }
                    })
                    .or_insert_with(|| {
                        Some((
                            crc,
                            Provenance {
                                pointer: Some(format!("/entries/{row}")),
                                ..bank.clone()
                            },
                        ))
                    });
            }
        });
        model_styles::collect(bytes, |alias, crc| {
            if self.styles.len() < 20_000 {
                self.styles
                    .entry(alias.to_ascii_lowercase())
                    .and_modify(|v| {
                        if *v != Some(crc) {
                            *v = None
                        }
                    })
                    .or_insert(Some(crc));
            }
        });
        model_mounts::collect(bytes, |child, parent, joint, transform, actor| {
            if self.mounts.len() < 20_000 {
                self.components.push(model_components::Component {
                    child: child.to_owned(),
                    owner: parent.to_owned(),
                    joint: joint.to_owned(),
                    actor,
                    transform,
                    source: Provenance {
                        pointer: Some(format!("/entries/{row}")),
                        ..bank.clone()
                    },
                });
                self.mounts.push((
                    parent.to_owned(),
                    Part {
                        entry: 0,
                        entity: child.to_owned(),
                        slot: joint.to_owned(),
                        source: Provenance {
                            pointer: Some(format!("/entries/{row}")),
                            ..bank.clone()
                        },
                    },
                ));
            }
        });
    }

    pub fn link(&self, assets: &mut [Asset], meshes: &Meshes) {
        let mut models = creature_models(assets, meshes);
        let mut keys = HashMap::new();
        for (key, &model) in &models {
            keys.entry(bpc_crc::crc32(key.as_bytes(), 0))
                .and_modify(|v| {
                    if *v != model {
                        *v = None
                    }
                })
                .or_insert(model);
        }
        for (alias, crc) in &self.styles {
            let target = crc.and_then(|crc| keys.get(&crc).copied().flatten());
            if let Some(index) = target {
                models
                    .entry(alias.clone())
                    .and_modify(|v| {
                        if *v != Some(index) {
                            *v = None
                        }
                    })
                    .or_insert(Some(index));
            }
        }
        let mut animations = BTreeMap::new();
        let body = |list: &str| {
            let tribe = self.tribes.get(&list.to_ascii_lowercase())?.as_ref()?;
            let (crc, _) = self.bodies.get(tribe)?.get("Torso")?.as_ref()?;
            keys.get(crc).copied().flatten()
        };
        let find = |name: &str| models.get(&name.to_ascii_lowercase()).copied().flatten();
        let mut pairs = BTreeMap::<(usize, usize), BTreeMap<_, _>>::new();
        let mut active = HashMap::<_, BTreeMap<_, _>>::new();
        for a in assets
            .iter()
            .filter(|a| a.kind == AssetKind::Entity && a.source.kind == SourceKind::ReferenceBundle)
        {
            if let Some(list) = a
                .data
                .as_ref()
                .and_then(|d| d.pointer("/parameters/customisationlistcrc/value"))
                .and_then(name)
            {
                let Some(parent) = find(&a.key).or_else(|| body(list)) else {
                    continue;
                };
                if body(list) == Some(parent)
                    && let Some((set, src)) = self.animations.get(&a.key.to_ascii_lowercase())
                {
                    animations
                        .entry((parent, set.to_ascii_lowercase()))
                        .or_insert(src);
                }
                active
                    .entry(list.to_ascii_lowercase())
                    .or_default()
                    .entry(parent)
                    .or_insert(&a.key);
            }
        }
        // Eine Liste kann mehrere alternative Ausstattungssätze enthalten.
        // Ein Mesh wird pro Elternmodell einmal aufgeführt.
        let mut linked = HashSet::new();
        let mut remaining = 65_536;
        for (list, parts) in &self.lists {
            let Some(owners) = active.get(&list.to_ascii_lowercase()) else {
                continue;
            };
            for (&parent, &entity) in owners {
                for part in parts {
                    if remaining == 0 {
                        return;
                    }
                    remaining -= 1;
                    let Some(child) = find(&part.entity) else {
                        continue;
                    };
                    if parent == child {
                        continue;
                    }
                    linked.insert(child);
                    pairs
                        .entry((parent, child))
                        .or_default()
                        .entry((list.as_str(), part.slot.as_str(), part.entry))
                        .or_insert((entity.as_str(), part, ReferenceEvidence::CreatureAttachment));
                }
            }
        }
        let mut links = self.body_parts(assets, &keys, find);
        linked.extend(links.keys().map(|&(_, child)| child));
        // Nur fehlende Verbindungen ergänzen. Ein Typ allein darf keine
        // explizite Zuordnung auf weitere Größen oder Varianten ausweiten.
        for (entries, kind) in [
            (&self.mounts, ReferenceEvidence::CreatureMount),
            (&self.types, ReferenceEvidence::CreatureType),
        ] {
            let mut candidates = HashMap::<_, Option<_>>::new();
            for (entity, part) in entries {
                let (Some(child), Some(parent)) = (find(&part.entity), find(entity)) else {
                    continue;
                };
                if parent == child || linked.contains(&child) {
                    continue;
                }
                candidates
                    .entry(child)
                    .and_modify(|old| {
                        if !matches!(old, Some((p,_,_)) if *p==parent) {
                            *old = None;
                        }
                    })
                    .or_insert(Some((parent, entity, part)));
            }
            for (child, candidate) in candidates {
                let Some((parent, entity, part)) = candidate else {
                    continue;
                };
                linked.insert(child);
                pairs.entry((parent, child)).or_default().insert(
                    ("", part.slot.as_str(), part.entry),
                    (entity.as_str(), part, kind),
                );
            }
        }

        for ((parent, child), parts) in pairs {
            let Some(&(_, first, kind)) = parts.values().next() else {
                continue;
            };
            let options = parts
                .into_iter()
                .map(|((list, slot, entry), (entity, part, _))| {
                    json!({
                        "list": list,
                        "entry": entry,
                        "slot": slot,
                        "parent_entity": entity,
                        "attachment": part.entity,
                        "source": part.source.pointer,
                        "additional": self.additional.get(&part.entity.to_ascii_lowercase()),
                    })
                })
                .collect();
            links.insert((parent, child), (first.source.clone(), kind, options));
        }
        share_between_variants(assets, &mut links);
        self.characters.link(assets, &mut links);
        if let Some((set, source)) = &self.characters.animation {
            for (&(parent, _), (_, kind, options)) in &links {
                if *kind == ReferenceEvidence::CreatureBody
                    && options.iter().any(|o| o["gender"].is_string())
                {
                    animations
                        .entry((parent, set.to_ascii_lowercase()))
                        .or_insert(source);
                }
            }
        }
        link_body_animations(assets, animations);
        model_components::link(assets, &self.components, &mut links);
        store_links(assets, links);
    }

    fn body_parts(
        &self,
        assets: &[Asset],
        keys: &HashMap<u32, Option<usize>>,
        find: impl Fn(&str) -> Option<usize>,
    ) -> Links {
        let mut links = BTreeMap::new();
        // Zusammengesetzte Körper werden vom Torso aus aufgebaut. Die CRCs
        // müssen ohne Namensraten auf echte, sichtbare Kreaturenmodelle zeigen.
        for (tribe, parts) in &self.bodies {
            let Some((torso, _)) = parts.get("Torso").and_then(Option::as_ref) else {
                continue;
            };
            let Some(&Some(parent)) = keys.get(torso) else {
                continue;
            };
            for (slot, record) in parts {
                let Some((crc, source)) = record else {
                    continue;
                };
                let Some(&Some(child)) = keys.get(crc) else {
                    continue;
                };
                if child == parent {
                    continue;
                }
                let options = vec![
                    json!({"slot":slot,"tribe":tribe,"attachment":assets[child].key,"entity_crc":format!("{crc:08x}")}),
                ];
                links.insert(
                    (parent, child),
                    (source.clone(), ReferenceEvidence::CreatureBody, options),
                );
            }
            for (entity, part) in &self.types {
                if !entity
                    .strip_prefix("Customisable")
                    .is_some_and(|s| s.eq_ignore_ascii_case(tribe))
                {
                    continue;
                }
                let Some(child) = find(&part.entity) else {
                    continue;
                };
                if child == parent {
                    continue;
                }
                let options = vec![
                    json!({"slot":part.slot,"tribe":tribe,"attachment":part.entity,"additional":self.additional.get(&part.entity)}),
                ];
                links.insert(
                    (parent, child),
                    (
                        part.source.clone(),
                        ReferenceEvidence::CreatureType,
                        options,
                    ),
                );
            }
        }
        links
    }
}

fn share_between_variants(assets: &mut [Asset], links: &mut Links) {
    // Der Export trennt Animationen in verschiedene Modellschlüssel.
    // Bei identischem Actor gehören die Teile zum selben Körper.
    let mut variants = HashMap::<_, Vec<_>>::new();
    for (i, a) in assets.iter().enumerate().filter(|(_, a)| {
        a.kind == AssetKind::Model && a.key.to_ascii_lowercase().starts_with("o_crea_")
    }) {
        if let Some(data) = &a.data
            && data["point_cloud"] != true
            && !rows(&data["parts"]).is_empty()
            && let Some(actor) = name(&data["actor"]["resource_id"])
        {
            variants.entry(actor.to_owned()).or_default().push(i);
        }
    }
    let mut extra = BTreeMap::new();
    for (&(parent, child), (source, kind, options)) in links.iter() {
        let Some(actor) = assets[parent]
            .data
            .as_ref()
            .and_then(|d| name(&d["actor"]["resource_id"]))
        else {
            continue;
        };
        for &other in variants.get(actor).into_iter().flatten().take(32) {
            if other == child || links.contains_key(&(other, child)) || extra.len() >= 65536 {
                continue;
            }
            let mut options = options.clone();
            for opt in &mut options {
                opt["shared_actor"] = json!(assets[parent].key);
            }
            extra
                .entry((other, child))
                .or_insert((source.clone(), *kind, options));
        }
    }
    links.extend(extra);
    for (actor, group) in variants.iter().filter(|(_, v)| v.len() > 1) {
        creature_icons::share(assets, group);
        let Ok(hash) = u64::from_str_radix(actor, 16) else {
            continue;
        };
        let Some(&base) = group.iter().find(|&&i| models::id(&assets[i].key) == hash) else {
            continue;
        };
        let key = assets[base].key.clone();
        for &i in group {
            if i != base
                && let Some(data) = &mut assets[i].data
            {
                data["base_model"] = json!(key);
            }
        }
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
    let mut ids = Targets::new();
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

fn creature_models(assets: &[Asset], meshes: &Meshes) -> Targets {
    let mut by_key = Targets::new();
    let mut by_entity = Targets::new();
    for (i, model) in assets.iter().enumerate().filter(|(_, a)| {
        a.kind == AssetKind::Model && a.key.to_ascii_lowercase().starts_with("o_crea_")
    }) {
        let Some(data) = &model.data else { continue };
        if data["point_cloud"] == true || rows(&data["parts"]).is_empty() {
            continue;
        }
        by_key
            .entry(model.key.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(Some(i));
        for alias in rows(&data["entities"]).iter().filter_map(name) {
            by_entity
                .entry(alias.to_ascii_lowercase())
                .and_modify(|v| {
                    if *v != Some(i) {
                        *v = None
                    }
                })
                .or_insert(Some(i));
        }
    }
    // Der Export unterscheidet Animationsvarianten desselben Actors.
    let mut exported = Targets::new();
    for (entity, link) in meshes {
        let index = link
            .as_ref()
            .and_then(|(key, _)| by_key.get(&key.to_ascii_lowercase()).copied().flatten());
        exported
            .entry(entity.to_ascii_lowercase())
            .and_modify(|v| *v = None)
            .or_insert(index);
    }
    by_entity.extend(exported);
    by_entity
}

#[cfg(test)]
mod tests;
