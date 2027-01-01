//! Build 36731. Die Spieler-Torsi stammen aus den beiden Spalten von Tribe.
//! GeoData.Tribes schränkt die Auswahl auf spielbare Völker ein. Für Anhänge
//! müssen außerdem Volk, Geschlecht, Stil und ggf. ein Montageplatz feststehen.
use super::model_features::{Links, name, rows, unique};
use super::*;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

struct Attachment {
    name: String,
    slot: String,
    source: Provenance,
}

type Bodies = BTreeMap<String, Option<([[u32; 4]; 2], Provenance)>>;

#[derive(Default)]
pub(super) struct Characters {
    bodies: Bodies,
    players: HashSet<String>,
    styles: HashMap<String, Option<u32>>,
    attachments: BTreeMap<(String, String), BTreeMap<String, Attachment>>,
    pub(super) sockets: Value,
    pub(super) animation: Option<(String, Provenance)>,
}

impl Characters {
    pub(super) fn read(&mut self, geo: &Value, source: &Provenance) {
        let tribes = rows(&geo["Tribes"]);
        if tribes.len() > 2048 {
            return;
        }
        for (tribe, (_, row)) in unique(tribes) {
            if row["TribeType"] == "Player" {
                self.players.insert(tribe);
            }
        }
        let attachments = rows(&geo["CharacterAttachments"]);
        if attachments.len() > 20_000 {
            return;
        }
        for (key, (i, row)) in unique(attachments) {
            let (Some(tribe), Some(gender), Some(slot)) = (
                name(&row["LockedToTribe"]).map(str::to_ascii_lowercase),
                name(&row["Gender"]),
                name(&row["PrimaryLocation"]),
            ) else {
                continue;
            };
            if row["IsUsableByPlayer"] != true
                || !self.players.contains(&tribe)
                || !matches!(gender, "Male" | "Female")
                || !matches!(
                    slot,
                    "HeadTop" | "HeadSides" | "HeadFront" | "Back" | "Tail"
                )
                || !rows(&row["AdditionalLocations"]).is_empty()
            {
                continue;
            }
            self.attachments
                .entry((tribe, gender.into()))
                .or_default()
                .insert(
                    key,
                    Attachment {
                        name: row["Name"].as_str().unwrap_or_default().into(),
                        slot: slot.into(),
                        source: Provenance {
                            pointer: Some(format!("/CharacterAttachments/{i}/LockedToTribe")),
                            ..source.clone()
                        },
                    },
                );
        }
    }

    pub(super) fn read_mounts(&mut self, bytes: &[u8], bank: &Provenance, row: usize) {
        model_tribes::variants(bytes, |tribe, ids| {
            if self.bodies.len() < 2048 {
                self.bodies
                    .entry(tribe.to_ascii_lowercase())
                    .and_modify(|previous| {
                        if !matches!(previous, Some((old, _)) if *old == ids) {
                            *previous = None;
                        }
                    })
                    .or_insert_with(|| {
                        Some((
                            ids,
                            Provenance {
                                pointer: Some(format!("/entries/{row}")),
                                ..bank.clone()
                            },
                        ))
                    });
            }
        });
        model_styles::player(bytes, |key, id| {
            if self.styles.len() < 20_000 {
                self.styles
                    .entry(key.to_ascii_lowercase())
                    .and_modify(|previous| {
                        if *previous != Some(id) {
                            *previous = None;
                        }
                    })
                    .or_insert(Some(id));
            }
        });
    }

    pub(super) fn link(&self, assets: &[Asset], links: &mut Links) {
        if self.players.is_empty() || self.bodies.is_empty() {
            return;
        }
        let models = character_models(assets);
        let find = |crc: u32| models.get(&crc).copied().flatten();
        for (tribe, pair) in &self.bodies {
            let Some((bodies, source)) = pair else {
                continue;
            };
            if !self.players.contains(tribe) {
                continue;
            }
            let parents = bodies.map(|body| find(body[1]));
            // Bei demselben Torso wären geschlechtsspezifische Teile mehrdeutig.
            if parents[0] == parents[1] {
                continue;
            }
            for ((gender, &body), parent) in ["Male", "Female"].into_iter().zip(bodies).zip(parents)
            {
                let Some(parent) = parent else { continue };
                if rigid(&assets[parent]) {
                    continue;
                }
                for (slot, crc) in model_tribes::PARTS.into_iter().zip(body) {
                    let Some(child) = find(crc) else { continue };
                    if child == parent || rigid(&assets[child]) {
                        continue;
                    }
                    links.entry((parent, child)).or_insert_with(|| {
                        (
                            source.clone(),
                            ReferenceEvidence::CreatureBody,
                            vec![json!({
                                "slot":slot, "tribe":tribe, "gender":gender,
                                "attachment":assets[child].key, "entity_crc":format!("{crc:08x}")
                            })],
                        )
                    });
                }
                let Some(options) = self.attachments.get(&(tribe.clone(), gender.into())) else {
                    continue;
                };
                for (key, attachment) in options {
                    let Some(&Some(crc)) = self.styles.get(key) else {
                        continue;
                    };
                    let Some(child) = find(crc) else { continue };
                    if child == parent {
                        continue;
                    }
                    let mut option = json!({
                        "slot":attachment.slot, "tribe":tribe, "gender":gender,
                        "attachment":attachment.name, "entity_crc":format!("{crc:08x}")
                    });
                    // Manche Anhänge haben ein eigenes Skelett (z. B. Haar).
                    // Auch sie hängen als Ganzes am belegten Kopfplatz.
                    let mount = &self.sockets[&attachment.slot];
                    if name(&mount["joint"]).is_some() {
                        option["mount"] = mount.clone();
                    } else if rigid(&assets[child]) {
                        continue;
                    }
                    links.entry((parent, child)).or_insert_with(|| {
                        (
                            attachment.source.clone(),
                            ReferenceEvidence::CreatureType,
                            vec![option],
                        )
                    });
                }
            }
        }
    }
}

fn rigid(model: &Asset) -> bool {
    model
        .data
        .as_ref()
        .is_some_and(|d| !d["parts"][0]["node"].is_null())
}

fn character_models(assets: &[Asset]) -> HashMap<u32, Option<usize>> {
    let mut keys = HashMap::new();
    for (i, asset) in assets.iter().enumerate() {
        let Some(data) = &asset.data else { continue };
        if asset.kind != AssetKind::Model
            || !asset.key.to_ascii_lowercase().starts_with("o_char_")
            || data["point_cloud"] == true
            || rows(&data["parts"]).len() != 1
        {
            continue;
        }
        for alias in rows(&data["entities"]).iter().filter_map(name) {
            let crc = bpc_crc::crc32(alias.to_ascii_lowercase().as_bytes(), 0);
            if crc != 0 {
                keys.entry(crc)
                    .and_modify(|target| {
                        if *target != Some(i) {
                            *target = None;
                        }
                    })
                    .or_insert(Some(i));
            }
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (Characters, Vec<Asset>) {
        let aliases = ["BodyA", "BodyB", "FaceA", "FaceB", "Legs", "Hair", "Tail"];
        let [a, b, x, y, legs, hair, tail] =
            aliases.map(|s| bpc_crc::crc32(s.to_ascii_lowercase().as_bytes(), 0));
        let src = source(SourceKind::Original, "example.bpc", Some(REFERENCE_BUILD));
        let mut chars = Characters::default();
        chars.read(
            &json!({
                "Tribes":[{"Name":"Example", "TribeType":"Player"}],
                "CharacterAttachments":[
                    {"Name":"StyleA", "LockedToTribe":"Example", "IsUsableByPlayer":true,
                     "Gender":"Female", "PrimaryLocation":"HeadTop"},
                    {"Name":"StyleB", "LockedToTribe":"Example", "IsUsableByPlayer":true,
                     "Gender":"Male", "PrimaryLocation":"Tail"},
                    {"Name":"Other", "LockedToTribe":"Example", "IsUsableByPlayer":false,
                     "Gender":"Female", "PrimaryLocation":"Tail"}
                ]
            }),
            &source(
                SourceKind::ReferenceBundle,
                "GeoData.json",
                Some(REFERENCE_BUILD),
            ),
        );
        chars.bodies.insert(
            "example".into(),
            Some(([[x, a, legs, 0], [y, b, legs, 0]], src.clone())),
        );
        chars.styles.extend([
            ("stylea".into(), Some(hair)),
            ("styleb".into(), Some(tail)),
            ("other".into(), Some(tail)),
        ]);
        let assets = aliases
            .into_iter()
            .map(|s| Asset {
                id: s.into(),
                name: s.into(),
                key: format!("o_char_{s}"),
                kind: AssetKind::Model,
                status: AssetStatus::Metadata,
                source: src.clone(),
                references: Vec::new(),
                size_bytes: None,
                data: Some(json!({"entities":[s],"parts":[{"node":(s=="Hair").then_some(123)}]})),
            })
            .collect();
        (chars, assets)
    }

    #[test]
    fn keeps_shared_legs_and_links_only_suitable_attachments() {
        let (mut chars, assets) = setup();
        let mut links = Links::new();
        chars.link(&assets, &mut links);
        assert_eq!(
            links.keys().copied().collect::<Vec<_>>(),
            [(0, 2), (0, 4), (0, 6), (1, 3), (1, 4)]
        );
        assert_eq!(links[&(1, 3)].1, ReferenceEvidence::CreatureBody);
        assert_eq!(links[&(1, 3)].2[0]["gender"], "Female");
        assert_eq!(links[&(0, 6)].1, ReferenceEvidence::CreatureType);
        chars.sockets = json!({"HeadTop":{"joint":"tip","transform":bpc_mesh::IDENTITY}});
        links.get_mut(&(1, 3)).unwrap().2.clear();
        chars.link(&assets, &mut links);
        assert_eq!(links.len(), 6);
        assert_eq!(links[&(1, 5)].2[0]["mount"]["joint"], "tip");
        assert!(links[&(1, 3)].2.is_empty());
    }

    #[test]
    fn rejects_missing_players_conflicting_entities_and_non_surface_models() {
        let (mut chars, mut assets) = setup();
        let mut links = Links::new();
        assets[1].data.as_mut().unwrap()["entities"] = json!(["bodya"]);
        chars.link(&assets, &mut links);
        assert!(links.is_empty());
        assets[1].data.as_mut().unwrap()["entities"] = json!(["bodyb"]);
        assets[2].data.as_mut().unwrap()["point_cloud"] = json!(true);
        chars.link(&assets, &mut links);
        assert!(!links.contains_key(&(0, 2)));
        links.clear();
        chars.players.clear();
        chars.link(&assets, &mut links);
        assert!(links.is_empty());
    }
}
