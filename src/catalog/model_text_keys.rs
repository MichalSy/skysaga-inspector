//! Sprachschlüssel aus expliziten Referenzfeldern. Übersetzungen werden
//! erst in der gewählten Sprache aus den lokalen Typ-4-Tabellen gelesen.
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

type Meshes = HashMap<String, Option<(String, Provenance)>>;

#[derive(Default)]
pub(super) struct Keys {
    models: HashMap<String, Names>,
    tags: HashMap<String, Option<String>>,
}

#[derive(Default)]
struct Names {
    creatures: BTreeSet<String>,
    resources: BTreeSet<String>,
    groups: Option<BTreeSet<String>>,
}

fn key(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256 && s.is_ascii())
}

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten().take(20_000)
}

fn fields(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .take(256)
}

fn mesh<'a>(meshes: &'a Meshes, entity: &str) -> Option<&'a str> {
    Some(meshes.get(entity)?.as_ref()?.0.as_str())
}

impl Keys {
    pub(super) fn read(&mut self, geo: &Value, meshes: &Meshes) {
        for row in rows(&geo["LogicNetworkCageSpawner"]) {
            if let Some(model) = key(&row["CreatureBlueprint"]).and_then(|n| mesh(meshes, n))
                && let Some(name) = key(&row["CreatureName"])
            {
                self.models
                    .entry(model.into())
                    .or_default()
                    .creatures
                    .insert(name.into());
            }
        }

        // Platzierungsregeln nennen für eine Ressource unterschiedliche
        // Entitäten, z.B. für eine Ecke oder das Ende eines Abschnitts.
        let resources: BTreeSet<_> = rows(&geo["Resources"])
            .filter_map(|row| key(&row["Name"]))
            .collect();
        for row in rows(&geo["DynamicPlaceAgainstSameEntityDatas"])
            .chain(rows(&geo["LogicNetworkAlphaNumericalNodes"]))
        {
            let Some(name) = key(&row["Name"]).filter(|n| resources.contains(n)) else {
                continue;
            };
            let mut add = |value: &Value| {
                if let Some(model) = key(value).and_then(|n| mesh(meshes, n)) {
                    self.models
                        .entry(model.into())
                        .or_default()
                        .resources
                        .insert(name.into());
                }
            };
            for entry in rows(&row["AvailableNodes"]) {
                add(&entry["NodeOverride"]);
            }
            for rule in fields(&row["PlacementRules"]) {
                add(&rule["NodeOverride"]);
                if rule["AddAboveAndBelowOverrides"] == true {
                    for extra in fields(&rule["AboveAndBelowOverrides"]) {
                        add(&extra["NodeOverride"]);
                    }
                }
            }
            if row["AddNodeVariationOverrides"] == true {
                for variant in rows(&row["NodeVariationOverrides"]) {
                    add(&variant["OriginalNode"]);
                    add(&variant["OverrideNode"]);
                }
            }
            if row["AddSlopeOverride"] == true {
                add(&row["SlopeOverride"]);
            }
        }

        for row in rows(&geo["Tags"]) {
            if let Some(name) = key(&row["Name"]) {
                self.tags
                    .entry(name.to_ascii_lowercase())
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| key(&row["QuestString"]).map(str::to_owned));
            }
        }
    }

    pub(super) fn link(mut self, assets: &mut [Asset], meshes: &Meshes) {
        for a in assets
            .iter()
            .filter(|a| a.kind == AssetKind::Entity && a.source.kind == SourceKind::ReferenceBundle)
        {
            let Some(model) = mesh(meshes, &a.key) else {
                continue;
            };
            let Some(tags) = a
                .data
                .as_ref()
                .and_then(|d| d.pointer("/parameters/taglist/value"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            // Nur gemeinsame Artbezeichnungen aller tatsächlich getaggten
            // Varianten. Allgemeine KI-/Biome-Tags ergeben keine Modellnamen.
            let names: BTreeSet<_> = tags
                .iter()
                .filter_map(key)
                .filter_map(|tag| {
                    let name = self.tags.get(&tag.to_ascii_lowercase())?.as_ref()?;
                    (name.starts_with("CREATURE_NAME_")
                        || (name.starts_with("CREATURETAG_")
                            && model.split('_').any(|w| w.eq_ignore_ascii_case(tag))))
                    .then(|| name.clone())
                })
                .collect();
            let groups = &mut self.models.entry(model.into()).or_default().groups;
            if let Some(common) = groups {
                common.retain(|name| names.contains(name));
            } else {
                *groups = Some(names);
            }
        }
        for a in assets.iter_mut().filter(|a| a.kind == AssetKind::Model) {
            let Some(names) = self.models.get(&a.key) else {
                continue;
            };
            let Some(data) = a.data.as_mut().filter(|v| v.is_object()) else {
                continue;
            };
            if !names.creatures.is_empty()
                || !names.resources.is_empty()
                || names.groups.as_ref().is_some_and(|s| !s.is_empty())
            {
                data["name_keys"] = json!({
                    "creatures": names.creatures,
                    "resources": names.resources,
                    "groups": names.groups
                });
            }
        }
    }
}

// BPC-Typ 39. In GeoDataResource und Character Part stehen zuerst die
// Sprachreferenzen für den Namen, danach die Verweise auf die Entitäten.
// Wertepaare ohne Material werden vor der normalen Fassung gespeichert.
#[derive(PartialEq)]
struct Resource {
    ids: [u32; 2],
    entities: [u32; 5],
}

#[derive(Default)]
pub(super) struct Original {
    resources: HashMap<String, Option<Resource>>,
    equipped: HashMap<u32, Option<[u32; 2]>>,
}

fn unique<K: std::hash::Hash + Eq, T: PartialEq>(
    map: &mut HashMap<K, Option<T>>,
    key: K,
    value: T,
) {
    map.entry(key)
        .and_modify(|v| {
            if v.as_ref().is_some_and(|prior| prior != &value) {
                *v = None;
            }
        })
        .or_insert(Some(value));
}

fn hex(field: &str) -> Option<u32> {
    let digits = field.strip_prefix("0x")?;
    (digits.len() == 8 && digits.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

fn entity_id(field: &str) -> Option<u32> {
    let (id, kind) = field.split_once(' ')?;
    kind.parse::<u32>().ok()?;
    hex(id)
}

fn name_id(field: &str) -> Option<u32> {
    let (table, id) = field.split_once(' ')?;
    let table = table.strip_prefix("0x")?;
    if table.len() != 16 || !table.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let table = u64::from_str_radix(table, 16).ok()?;
    let id = hex(id)?;
    (id == 0 || table != 0).then_some(id)
}

fn resource(fields: &[&str]) -> Option<Resource> {
    let head = fields.get(..7)?;
    let part = match (head[0], head[3]) {
        ("\"GeoDataResource\" 1", "0xea3a5b94") => false,
        ("\"Character Part\" 1", "0x98db4c34") => true,
        _ => return None,
    };
    if head[1] != "0x5489ba3d" {
        return None;
    }
    let (name, neutral, held, drop, node, first, second) = match (head[4], part) {
        ("31", false) | ("39", true) => (5, 6, 11, 12, 13, 19, 20),
        ("60", false) | ("78", true) => {
            let f = fields.get(..32)?;
            if f[6] != "0xa0f48b17"
                || f[9] != "0x556a2a7a"
                || f[24] != "0xca771dbd"
                || f[27] != "0x78430101"
                || f[30] != "0x9e1fa1ec"
            {
                return None;
            }
            if part
                && (fields.get(48) != Some(&"0x0dcf0d65") || fields.get(51) != Some(&"0x6fffcc0e"))
            {
                return None;
            }
            (7, 10, 25, 28, 31, 49, 52)
        }
        _ => return None,
    };
    let entity = |i: usize| entity_id(fields.get(i)?);
    let mut entities = [entity(held)?, entity(drop)?, entity(node)?, 0, 0];
    if part {
        entities[3] = entity(first)?;
        entities[4] = entity(second)?;
    }
    Some(Resource {
        ids: [name_id(fields.get(neutral)?)?, name_id(fields.get(name)?)?],
        entities,
    })
}

fn crc(name: &str) -> u32 {
    bpc_crc::crc32(name.to_ascii_lowercase().as_bytes(), 0)
}

impl Original {
    pub(super) fn read(&mut self, data: &[u8]) {
        let Ok(text) = std::str::from_utf8(data) else {
            return;
        };
        if !text.starts_with("# exported ")
            || !text.lines().take(6).any(|s| s.contains("Meandros Editor"))
        {
            return;
        }
        for (at, _) in text.match_indices("\n\"").take(250_000) {
            if self.resources.len() + self.equipped.len() >= 20_000 {
                break;
            }
            let mut lines = text[at + 1..].lines();
            let Some(alias) = lines.next().and_then(model_entities::quoted) else {
                continue;
            };
            let Some((kind, name)) = alias.split_once('_') else {
                continue;
            };
            if name.trim().is_empty() || (kind != "Resource" && !kind.eq_ignore_ascii_case("held"))
            {
                continue;
            }
            let mut fields = vec![alias];
            fields.extend(
                lines
                    .take(82)
                    .take_while(|s| !s.starts_with('#') && !s.starts_with("sector "))
                    .map(|s| s.trim_end_matches([' ', '\0'])),
            );
            let Some(header) = fields.get(..4) else {
                continue;
            };
            let at = match header[1..4] {
                ["1", "0", "0"] => 27,
                ["1", "0", "1"] => 30,
                _ => continue,
            };
            let Some(component) = fields.get(at..) else {
                continue;
            };
            if component.len() < 5
                || fields[at - 7] != "1 64"
                || fields[at - 2] != "1"
                || fields[at - 1] != component[2]
                || hex(component[2]).is_none_or(|id| id == 0)
            {
                continue;
            }
            if kind == "Resource" {
                if let Some(record) = resource(component) {
                    unique(&mut self.resources, name.to_ascii_lowercase(), record);
                }
            } else if let ["\"Equippable\" 1", "0x00000000", _, "0xec158721", "10", ..] = component
                && let Some(a) = component.get(11).and_then(|s| entity_id(s))
                && let Some(b) = component.get(12).and_then(|s| entity_id(s))
            {
                unique(&mut self.equipped, crc(alias), [a, b]);
            }
        }
    }

    pub(super) fn link(self, assets: &mut [Asset]) {
        let mut by_entity = HashMap::new();
        let mut by_name = HashMap::new();
        for (key, row) in &self.resources {
            let Some(record) = row else {
                continue;
            };
            for id in record.ids {
                if id != 0 {
                    unique(&mut by_name, id, key);
                }
            }
            let equipped = self
                .equipped
                .get(&record.entities[0])
                .into_iter()
                .flatten()
                .flatten()
                .copied();
            for id in record.entities.into_iter().chain(equipped) {
                if id != 0 {
                    unique(&mut by_entity, id, key);
                }
            }
        }
        for a in assets.iter_mut().filter(|a| a.kind == AssetKind::Model) {
            let Some(data) = a.data.as_mut().filter(|v| v.is_object()) else {
                continue;
            };
            let mut records = std::collections::BTreeMap::new();
            for alias in rows(&data["entities"])
                .chain(rows(&data["name_keys"]["resources"]))
                .filter_map(key)
            {
                let name = alias.to_ascii_lowercase();
                for resource in [Some(&name), by_entity.get(&crc(alias)).copied().flatten()]
                    .into_iter()
                    .flatten()
                {
                    let Some(Some(row)) = self.resources.get(resource) else {
                        continue;
                    };
                    // Mehrfach von unterschiedlichen Ressourcen belegte IDs
                    // enthalten auch fremde Platzhaltertexte.
                    let ids: Vec<_> = row
                        .ids
                        .into_iter()
                        .filter(|id| by_name.get(id) == Some(&Some(resource)))
                        .collect();
                    if !ids.is_empty() {
                        records.insert(resource.clone(), ids);
                    }
                }
            }
            if !records.is_empty() {
                data["name_ids"] = json!(records);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(kind: AssetKind, name: &str, data: Value) -> Asset {
        Asset {
            key: name.into(),
            id: name.into(),
            name: name.into(),
            kind,
            source: source(
                SourceKind::ReferenceBundle,
                "fixture.json",
                Some(REFERENCE_BUILD),
            ),
            status: AssetStatus::Metadata,
            references: vec![],
            data: Some(data),
            size_bytes: None,
        }
    }

    #[test]
    fn placement_uses_only_declared_resources_and_enabled_nodes() {
        let geo = json!({
            "Resources":[{"Name":"Fence"}],
            "DynamicPlaceAgainstSameEntityDatas":[
                {"Name":"Fence","PlacementRules":{"Corner":{
                    "NodeOverride":"Main",
                    "AddAboveAndBelowOverrides":true,
                    "AboveAndBelowOverrides":{"Above":{"NodeOverride":"End"}}
                }},"SlopeOverride":"Off","AddSlopeOverride":false,
                "AddNodeVariationOverrides":true,"NodeVariationOverrides":[{"OverrideNode":"Other"}]},
                {"Name":"Unknown","PlacementRules":{"Wrong":{"NodeOverride":"Main"}}}
            ],
            "LogicNetworkCageSpawner":[{"CreatureBlueprint":"Ambiguous","CreatureName":"Bad"}]
        });
        let mut keys = Keys::default();
        let meshes = Meshes::from_iter(["Main", "End", "Off", "Other", "Ambiguous"].map(|n| {
            let item = asset(AssetKind::Entity, n, Value::Null);
            (
                n.into(),
                (n != "Ambiguous").then_some((n.into(), item.source)),
            )
        }));
        keys.read(&geo, &meshes);
        assert_eq!(keys.models.len(), 3);
        for id in ["Main", "End", "Other"] {
            assert_eq!(keys.models[id].resources, BTreeSet::from(["Fence".into()]));
        }
    }

    #[test]
    fn only_common_creature_tags_and_explicit_names_survive() {
        let geo = json!({
            "LogicNetworkCageSpawner":[{"CreatureBlueprint":"A","CreatureName":"LABEL_A"}],
            "Tags":[
                {"Name":"Owl","QuestString":"CREATURETAG_OWL"},
                {"Name":"Wild","QuestString":"CREATURETAG_WILD"},
                {"Name":"Violet","QuestString":"CREATURE_NAME_VIOLET"},
                {"Name":"Double","QuestString":"CREATURE_NAME_ONE"},
                {"Name":"double","QuestString":"CREATURE_NAME_TWO"}
            ]
        });
        let mut assets = [
            asset(AssetKind::Model, "o_crea_Owl_small", json!({})),
            asset(
                AssetKind::Entity,
                "A",
                json!({"parameters":{"taglist":{"value":["owl","wild","violet","double"]}}}),
            ),
            asset(
                AssetKind::Entity,
                "B",
                json!({"parameters":{"taglist":{"value":["owl","wild","double"]}}}),
            ),
        ];
        let meshes = Meshes::from_iter(assets[1..].iter().map(|a| {
            (
                a.key.clone(),
                Some((assets[0].key.clone(), a.source.clone())),
            )
        }));
        let mut keys = Keys::default();
        keys.read(&geo, &meshes);
        keys.link(&mut assets, &meshes);
        let keys = &assets[0].data.as_ref().unwrap()["name_keys"];
        assert_eq!(keys["creatures"], json!(["LABEL_A"]));
        assert_eq!(keys["groups"], json!(["CREATURETAG_OWL"]));
    }
    fn meandros(alias: &str, component: &[&str]) -> String {
        let mut fields = vec!["0"; 27];
        fields[1] = "1";
        fields[20] = "1 64";
        fields[25] = "1";
        fields[26] = "0x00000077";
        fields.extend_from_slice(component);
        format!(
            "# exported by Meandros Editor\n\"{alias}\"\n{}\n# end\n",
            fields[1..].join("\n")
        )
    }

    #[test]
    fn original_equipped_entity_links_resource_name_and_neutral_variant() {
        let held = format!("0x{:08x} 3", crc("held_Example"));
        let first = format!("0x{:08x} 0", crc("Target"));
        let mut fields = ["0x00000000 0"; 14];
        fields[..7].copy_from_slice(&[
            "\"GeoDataResource\" 1",
            "0x5489ba3d",
            "0x00000077",
            "0xea3a5b94",
            "31",
            "0x0000000000000001 0x00000002",
            "0x0000000000000001 0x00000003",
        ]);
        fields[11] = &held;
        let mut equipped = ["0"; 13];
        equipped[..5].copy_from_slice(&[
            "\"Equippable\" 1",
            "0x00000000",
            "0x00000077",
            "0xec158721",
            "10",
        ]);
        equipped[11] = &first;
        equipped[12] = "0x00000000 0";
        let mut original = Original::default();
        original.read(meandros("held_Example", &equipped).as_bytes());
        original.read(meandros("Resource_Example", &fields).as_bytes());
        let mut models = [asset(
            AssetKind::Model,
            "Model",
            json!({"entities":["Target"]}),
        )];
        original.link(&mut models);
        assert_eq!(
            models[0].data.as_ref().unwrap()["name_ids"]["example"],
            json!([3, 2])
        );
    }

    #[test]
    fn original_character_part_checks_both_slots_and_schema() {
        let mut fields = ["0"; 53];
        fields[..5].copy_from_slice(&[
            "\"Character Part\" 1",
            "0x5489ba3d",
            "0x00000077",
            "0x98db4c34",
            "78",
        ]);
        for (i, key) in [
            (6, "0xa0f48b17"),
            (9, "0x556a2a7a"),
            (24, "0xca771dbd"),
            (27, "0x78430101"),
            (30, "0x9e1fa1ec"),
            (48, "0x0dcf0d65"),
            (51, "0x6fffcc0e"),
        ] {
            fields[i] = key;
        }
        fields[7] = "0x0000000000000001 0x00000055";
        fields[10] = "0x0000000000000000 0x00000000";
        for i in [25, 28, 31] {
            fields[i] = "0x00000000 0";
        }
        fields[49] = "0x00000007 0";
        fields[52] = "0x00000008 0";
        let value = resource(&fields).unwrap();
        assert_eq!(value.entities, [0, 0, 0, 7, 8]);
        assert_eq!(value.ids, [0, 85]);
        assert!(resource(&fields[..52]).is_none());
        fields[51] = "0x00000000";
        assert!(resource(&fields).is_none());
        assert_eq!(name_id("0x0000000000000000 0x00000001"), None);
    }

    #[test]
    fn shared_entities_and_reused_text_ids_are_not_promoted() {
        let mut original = Original::default();
        for (resource, id) in [("a", 2), ("b", 3)] {
            original.resources.insert(
                resource.into(),
                Some(Resource {
                    ids: [4, id],
                    entities: [crc("Shared"), 0, 0, 0, 0],
                }),
            );
        }
        let mut models = [
            asset(AssetKind::Model, "Unknown", json!({"entities":["Shared"]})),
            asset(AssetKind::Model, "Known", json!({"entities":["A"]})),
        ];
        original.link(&mut models);
        assert!(models[0].data.as_ref().unwrap()["name_ids"].is_null());
        assert_eq!(
            models[1].data.as_ref().unwrap()["name_ids"]["a"],
            json!([2])
        );
    }
}
