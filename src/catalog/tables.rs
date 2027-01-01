use super::*;
use crate::quest_content::{CHEST_LANDMARK_POINTER, bundle_item_pointer};
use AssetKind::*;

const BUNDLE: SourceKind = SourceKind::ReferenceBundle;
const DERIVED: SourceKind = SourceKind::ReferenceDerived;
const MAX_ROWS: usize = 20_000;
const MAX_REFERENCES: usize = 256;
const MAX_KEY: usize = 1024;

#[derive(Clone, Copy)]
enum Table {
    BundleQuest,
    DerivedQuest,
    Entity,
    Resource,
    Vendor,
    BundleAdventure,
    DerivedAdventure,
    LootTable,
    LootList,
    RewardMail,
    Landmark,
}

impl Table {
    fn kind(self, row: &Value) -> AssetKind {
        match self {
            Self::BundleQuest | Self::DerivedQuest => Quest,
            Self::Entity => Entity,
            Self::Resource if row["IsInventoryItem"].as_bool() == Some(true) => Item,
            Self::Resource => Resource,
            Self::Vendor => QuestVendor,
            Self::BundleAdventure | Self::DerivedAdventure => Adventure,
            Self::LootTable => LootTable,
            Self::LootList => LootList,
            Self::RewardMail => RewardMail,
            Self::Landmark => Landmark,
        }
    }
}

pub(super) fn load(
    catalog: &mut Catalog,
    root: &Path,
    features: &mut model_features::Features,
) -> HashMap<String, Option<(String, Provenance)>> {
    const GEO_TABLES: &[(&str, Table)] = &[
        ("JobChallenges", Table::BundleQuest),
        ("Resources", Table::Resource),
        ("Adventures", Table::BundleAdventure),
        ("LootTables", Table::LootTable),
        ("LootLists", Table::LootList),
        ("RewardMail", Table::RewardMail),
        ("SharedLandmarkDatas", Table::Landmark),
    ];
    const SOURCES: &[(SourceKind, &str, &[(&str, Table)])] = &[
        (BUNDLE, "Bundled/36731/GeoData.json", GEO_TABLES),
        (
            BUNDLE,
            "Bundled/36731/Entities.json",
            &[("Entities", Table::Entity)],
        ),
        (
            DERIVED,
            "Servers/Alpha10/SkySaga.Game/Data/Entities.json",
            &[("Entities", Table::Entity)],
        ),
        (
            DERIVED,
            "Servers/Alpha10/SkySaga.Game/Data/JobChallenges.json",
            &[("", Table::DerivedQuest)],
        ),
        (
            DERIVED,
            "Servers/Alpha10/SkySaga.Game/Data/QuestVendors.json",
            &[("Vendors", Table::Vendor)],
        ),
        (
            DERIVED,
            "Servers/Alpha10/SkySaga.Game/Data/AdventureQuests.json",
            &[("Adventures", Table::DerivedAdventure)],
        ),
    ];
    let mut meshes = HashMap::new();
    let mut model_keys = model_text_keys::Keys::default();
    for &(kind, path, tables) in SOURCES {
        let origin = source(kind, path, Some(REFERENCE_BUILD));
        let mut json = match read_json(root, path) {
            Ok(json) => json,
            Err(error) => {
                note(catalog, origin, error);
                continue;
            }
        };
        if path == "Bundled/36731/GeoData.json" {
            let mut known_meshes = HashMap::<&str, usize>::new();
            for row in json["ExportedMeshInfos"].as_array().into_iter().flatten() {
                if let Some(key) = row.get("Name").and_then(Value::as_str) {
                    *known_meshes.entry(key).or_default() += 1;
                }
            }
            for (i, row) in json["ExportedEntityInfos"]
                .as_array()
                .into_iter()
                .flatten()
                .take(MAX_ROWS)
                .enumerate()
            {
                let (Some(name), Some(mesh)) = (
                    row.get("Name").and_then(Value::as_str),
                    row.get("Mesh").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let link = (known_meshes.get(mesh) == Some(&1)).then(|| {
                    (
                        mesh.to_owned(),
                        at(&origin, format!("/ExportedEntityInfos/{i}/Mesh")),
                    )
                });
                meshes
                    .entry(name.to_owned())
                    .and_modify(|v| *v = None)
                    .or_insert(link);
            }
            media::load_geo(catalog, &origin, &mut json);
            model_keys.read(&json, &meshes);
            features.read(&json, &origin);
            creature_icons::link(&mut catalog.assets, &origin, &json, &meshes);
        }
        for &(name, table) in tables {
            let prefix = if name.is_empty() {
                String::new()
            } else {
                format!("/{}", escape(name))
            };
            let rows = if name.is_empty() {
                json.take()
            } else {
                json.as_object_mut()
                    .and_then(|obj| obj.remove(name))
                    .unwrap_or(Value::Null)
            };
            let origin = at(&origin, prefix.clone());
            let mut ids = HashMap::new();
            match rows {
                Value::Object(rows) if matches!(table, Table::DerivedAdventure) => {
                    if rows.len() > MAX_ROWS {
                        note(catalog, origin.clone(), "Tabellenlimit erreicht");
                    }
                    for (key, row) in rows.into_iter().take(MAX_ROWS) {
                        let row_src = at(&origin, format!("{prefix}/{}", escape(&key)));
                        add(catalog, &mut ids, table, &prefix, row_src, row, Some(key));
                    }
                }
                Value::Array(rows) if !matches!(table, Table::DerivedAdventure) => {
                    if rows.len() > MAX_ROWS {
                        note(catalog, origin.clone(), "Tabellenlimit erreicht");
                    }
                    for (i, row) in rows.into_iter().take(MAX_ROWS).enumerate() {
                        let row_src = at(&origin, format!("{prefix}/{i}"));
                        add(catalog, &mut ids, table, &prefix, row_src, row, None);
                    }
                }
                _ => note(
                    catalog,
                    origin,
                    "Erwartete Tabelle fehlt oder hat eine andere Form",
                ),
            }
        }
    }
    model_keys.link(&mut catalog.assets, &meshes);
    meshes
}

fn read_json(root: &Path, path: &str) -> Result<Value, String> {
    let bytes = read_limited(root, path, MAX_JSON).map_err(|error| error.to_string())?;
    serde_json::from_slice(without_bom(&bytes)).map_err(|error| format!("Ungültiges JSON: {error}"))
}

fn at(origin: &Provenance, pointer: String) -> Provenance {
    Provenance {
        pointer: Some(pointer),
        ..origin.clone()
    }
}

fn add(
    catalog: &mut Catalog,
    ids: &mut HashMap<String, usize>,
    table: Table,
    prefix: &str,
    origin: Provenance,
    row: Value,
    key: Option<String>,
) {
    let key = key.or_else(|| row.get("Name").and_then(Value::as_str).map(str::to_owned));
    let Some(key) =
        key.filter(|key| !key.trim().is_empty() && key.len() <= MAX_KEY && row.is_object())
    else {
        note(
            catalog,
            origin,
            "Ungültiger Datensatz oder fehlender/zu langer Name",
        );
        return;
    };
    let kind = table.kind(&row);
    let id = unique_id(
        ids,
        &format!("reference:{}{}#{}", origin.path, prefix, escape(&key)),
    );
    let mut refs = References {
        origin: &origin,
        refs: Vec::new(),
        limited: false,
        invalid: false,
    };
    match table {
        Table::BundleQuest => {
            refs.fields(
                &row,
                &[
                    ("/Awards/LootTable", LootTable),
                    ("/Awards/MailReward", RewardMail),
                    ("/Chain/NextChallengeInChain", Quest),
                    ("/Chain/ChallengeToDisplayAwardsFrom", Quest),
                    ("/Chain/ChallengeToResetTo", Quest),
                    (CHEST_LANDMARK_POINTER, Landmark),
                ],
            );
            if let Some(pointer) = bundle_item_pointer(&row) {
                refs.fields(&row, &[(pointer, Item)]);
            }
            refs.array(&row, "/CompleteAllQuestsParams/NPCs", &[("/NPC", Entity)]);
        }
        Table::DerivedQuest => refs.fields(
            &row,
            &[
                ("/Next", Quest),
                ("/HandInToNpc", Entity),
                ("/LootTable", LootTable),
                ("/MailReward", RewardMail),
            ],
        ),
        Table::Resource => refs.fields(&row, &[("/EntityBlueprint", Entity)]),
        Table::BundleAdventure => refs.fields(&row, &[("/PrimaryAdventureQuest", Quest)]),
        Table::DerivedAdventure => {
            refs.fields(&row, &[("/Quest", Quest)]);
            refs.array(&row, "/Steps", &[("", Quest)]);
            if let Some(landmarks) = row.get("Landmarks").and_then(Value::as_array) {
                if landmarks.len() > MAX_REFERENCES {
                    refs.limited = true;
                }
                for i in 0..landmarks.len().min(MAX_REFERENCES) {
                    for field in ["Npcs", "Creatures", "Bosses"] {
                        refs.array(&row, &format!("/Landmarks/{i}/{field}"), &[("", Entity)]);
                    }
                }
            }
        }
        Table::Vendor => {
            refs.fields(&row, &[("/Entity", Entity), ("/Adventure", Adventure)]);
            refs.array(&row, "/Quests", &[("", Quest)]);
        }
        Table::LootTable => refs.array(
            &row,
            "/Entries",
            &[
                ("/LootTableOrList/LootTable", LootTable),
                ("/LootTableOrList/LootList", LootList),
            ],
        ),
        Table::LootList => refs.array(
            &row,
            "/Entries",
            &[
                ("/ItemSpec/Resource", Item),
                ("/BoostedItemSpec/ItemSpec/Resource", Item),
            ],
        ),
        Table::RewardMail => refs.fields(&row, &[("/LootTable", LootTable)]),
        Table::Entity | Table::Landmark => {}
    }
    if refs.limited {
        note(
            catalog,
            origin.clone(),
            "Referenzlimit erreicht; Datensatz bleibt vollständig im Rohdatenfeld",
        );
    }
    if refs.invalid {
        note(
            catalog,
            origin.clone(),
            "Ungültiger Referenzwert (erwartet: Zeichenkette bis 1024 Byte)",
        );
    }
    catalog.assets.push(Asset {
        id,
        name: key.clone(),
        key,
        kind,
        status: AssetStatus::Metadata,
        references: refs.refs,
        source: origin,
        data: Some(row),
        size_bytes: None,
    });
}

struct References<'a> {
    origin: &'a Provenance,
    refs: Vec<Reference>,
    limited: bool,
    invalid: bool,
}

impl References<'_> {
    fn fields(&mut self, row: &Value, fields: &[(&str, AssetKind)]) {
        for &(path, kind) in fields {
            self.field(row, path, kind);
        }
    }

    fn array(&mut self, row: &Value, path: &str, fields: &[(&str, AssetKind)]) {
        let Some(rows) = row.pointer(path).and_then(Value::as_array) else {
            return;
        };
        if rows.len() > MAX_REFERENCES {
            self.limited = true;
        }
        for i in 0..rows.len().min(MAX_REFERENCES) {
            for &(field, kind) in fields {
                self.field(row, &format!("{path}/{i}{field}"), kind);
                if self.refs.len() == MAX_REFERENCES && i + 1 < rows.len() {
                    self.limited = true;
                    return;
                }
            }
        }
    }

    fn field(&mut self, row: &Value, path: &str, target_kind: AssetKind) {
        let Some(value) = row.pointer(path).filter(|value| !value.is_null()) else {
            return;
        };
        let Some(key) = value.as_str().filter(|key| key.len() <= MAX_KEY) else {
            self.invalid = true;
            return;
        };
        if key.is_empty() {
            return;
        }
        if self.refs.len() >= MAX_REFERENCES {
            self.limited = true;
            return;
        }
        let pointer = format!(
            "{}{path}",
            self.origin.pointer.as_deref().unwrap_or_default()
        );
        self.refs.push(Reference {
            source: at(self.origin, pointer.clone()),
            pointer,
            target_kind,
            target_key: key.into(),
            status: ReferenceStatus::Missing,
            target_ids: Vec::new(),
            evidence: None,
        });
    }
}
