//! Lesbare Ansichten für Quest- und Ressourcen-Metadaten aus Build 36731.
use crate::original_locale::{Locale, OriginalLocales};
use crate::{Asset, AssetKind, Catalog, REFERENCE_BUILD, Reference, ReferenceStatus, SourceKind};
use serde_json::Value;
use std::{collections::HashMap, fs, io, io::Read, path::Path};

const MAX_LOCALIZATION_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REWARD_ENTRIES: usize = 256;
const MAX_REWARD_DEPTH: usize = 16;

/// Optionale Nutzerdatei: flaches JSON-Objekt mit exakten Schlüsseln und Textwerten.
/// Kein Originalformat. Item-Texte können mit `item:<Ressourcen-ID>` und
/// `item-description:<Ressourcen-ID>` ausdrücklich hinterlegt werden.
#[derive(Debug, Default)]
pub struct Localizations(HashMap<String, String>);

impl Localizations {
    pub fn load(path: &Path) -> io::Result<Self> {
        if !fs::metadata(path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Erwartet wird eine reguläre Übersetzungsdatei",
            ));
        }
        let file = fs::File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_LOCALIZATION_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Übersetzungsdatei ist nicht regulär oder größer als 8 MiB",
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_LOCALIZATION_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_LOCALIZATION_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Übersetzungsdatei ist größer als 8 MiB",
            ));
        }
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        serde_json::from_slice(bytes)
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone)]
pub struct QuestContent {
    /// Übersetzung, sofern bereitgestellt, sonst die technische Quest-ID.
    pub title: String,
    pub title_localized: bool,
    pub title_key: Option<String>,
    pub description: Option<String>,
    pub description_key: Option<String>,
    pub lore: Option<String>,
    pub lore_key: Option<String>,
    pub english_fallback: bool,
    /// Index im Referenzdatensatz, keine Protokoll-ID.
    pub index: Option<u64>,
    pub job: Option<String>,
    pub action: Option<String>,
    pub required: Option<u64>,
    /// Eigene Kurzform aus der Aktion und Anzahl, kein Originaltext.
    pub objective: Option<String>,
    pub experience: Option<u64>,
    /// Statisch referenzierte Einträge, keine Aussage zu garantierten Drops.
    pub rewards: Vec<RewardContent>,
    /// Die Traversierung hat eine Grenze oder einen Zyklus erreicht.
    pub rewards_truncated: bool,
}

#[derive(Debug, Clone)]
pub struct ItemContent {
    /// Nutzertext oder technische Ressourcen-ID.
    pub name: String,
    pub name_localized: bool,
    /// Nativer Textschlüssel, derzeit für Ressourcen nicht belegt.
    pub name_key: Option<String>,
    pub description: Option<String>,
    pub description_key: Option<String>,
    /// Index in GeoData.Resources, keine Protokoll-ID.
    pub index: Option<u64>,
    pub object_type: Option<String>,
    pub rarity: Option<String>,
    pub is_quest_item: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct RewardContent {
    pub key: String,
    pub kind: AssetKind,
    pub status: ReferenceStatus,
    pub target_id: Option<String>,
    /// Anzeigename für aufgelöste Ressourcen, ggf. deren technische ID.
    pub name: Option<String>,
    /// Kette der technischen Ziel-IDs ab der Quest, inklusive dieses Eintrags.
    pub path: Vec<String>,
}

pub struct QuestContentIndex<'a> {
    by_id: HashMap<&'a str, Option<&'a Asset>>,
    localizations: Option<&'a Localizations>,
    original: Option<(&'a OriginalLocales, Locale)>,
}

impl<'a> QuestContentIndex<'a> {
    pub fn new(catalog: &'a Catalog) -> Self {
        let mut by_id = HashMap::new();
        for asset in &catalog.assets {
            by_id
                .entry(asset.id.as_str())
                .and_modify(|asset| *asset = None)
                .or_insert(Some(asset));
        }
        Self {
            by_id,
            localizations: None,
            original: None,
        }
    }

    pub fn with_localizations(catalog: &'a Catalog, localizations: &'a Localizations) -> Self {
        Self {
            localizations: Some(localizations),
            ..Self::new(catalog)
        }
    }

    pub fn with_language(
        catalog: &'a Catalog,
        original: &'a OriginalLocales,
        locale: Locale,
        localizations: Option<&'a Localizations>,
    ) -> Self {
        Self {
            original: Some((original, locale)),
            localizations,
            ..Self::new(catalog)
        }
    }

    pub fn quest(&self, asset: &Asset) -> Option<QuestContent> {
        if asset.kind != AssetKind::Quest || asset.source.build != Some(REFERENCE_BUILD) {
            return None;
        }
        let data = asset.data.as_ref().filter(|data| data.is_object())?;
        let (action, required, experience, title_key, description_key, lore_key) =
            match asset.source.kind {
                SourceKind::ReferenceBundle => (
                    field(data, "/ActionName"),
                    data["NumberRequired"].as_u64(),
                    data.pointer("/Awards/Experience").and_then(Value::as_u64),
                    field(data, "/MeandrosInfo/Name"),
                    field(data, "/MeandrosInfo/Description"),
                    field(data, "/MeandrosInfo/Lore"),
                ),
                SourceKind::ReferenceDerived => (
                    field(data, "/Action"),
                    data["Number"].as_u64(),
                    data["Xp"].as_u64(),
                    None,
                    None,
                    None,
                ),
                SourceKind::Original | SourceKind::LocalMedia => return None,
            };
        let resource = asset
            .references
            .iter()
            .find(|r| {
                matches!(r.target_kind, AssetKind::Item | AssetKind::Resource)
                    && ["/CraftParams/", "/PossessParams/", "/EquipParams/"]
                        .iter()
                        .any(|prefix| r.pointer.contains(prefix))
            })
            .map(|r| r.target_key.replace('_', " "));
        let mut english_fallback = false;
        let mut render = |key: Option<&str>| {
            let (text, fallback) = self.translate(key?)?;
            english_fallback |= fallback;
            Some(render_template(
                &text,
                required,
                resource.as_deref(),
                |nested| {
                    let (text, fallback) = self.translate(nested)?;
                    english_fallback |= fallback;
                    Some(text)
                },
            ))
        };
        let title = render(title_key.as_deref()).filter(|s| !s.trim().is_empty());
        let description = render(description_key.as_deref());
        let lore = render(lore_key.as_deref());
        let mut walk = RewardWalk {
            index: self,
            rewards: Vec::new(),
            truncated: false,
        };
        walk.visit(asset, &mut vec![asset.id.as_str()], &mut Vec::new());
        Some(QuestContent {
            title_localized: title.is_some(),
            title: title.unwrap_or_else(|| asset.key.clone()),
            title_key,
            description,
            description_key,
            lore,
            lore_key,
            english_fallback,
            index: data["Index"].as_u64(),
            job: field(data, "/Job"),
            objective: objective(action.as_deref(), required),
            action,
            required,
            experience,
            rewards: walk.rewards,
            rewards_truncated: walk.truncated,
        })
    }

    pub fn item(&self, asset: &Asset) -> Option<ItemContent> {
        if !matches!(asset.kind, AssetKind::Item | AssetKind::Resource)
            || asset.source.build != Some(REFERENCE_BUILD)
            || asset.source.kind != SourceKind::ReferenceBundle
        {
            return None;
        }
        let data = asset.data.as_ref().filter(|data| data.is_object())?;
        let name = self
            .localizations
            .and_then(|loc| loc.get(&format!("item:{}", asset.key)));
        let description = self
            .localizations
            .and_then(|loc| loc.get(&format!("item-description:{}", asset.key)));
        Some(ItemContent {
            name: name.unwrap_or(&asset.key).to_owned(),
            name_localized: name.is_some(),
            name_key: None,
            description: description.map(str::to_owned),
            description_key: None,
            index: data["Index"].as_u64(),
            object_type: field(data, "/ObjectType"),
            rarity: field(data, "/RarityLevel"),
            is_quest_item: data["IsQuestItem"].as_bool(),
        })
    }

    fn translate(&self, key: &str) -> Option<(String, bool)> {
        if let Some(text) = self.localizations.and_then(|l| l.get(key)) {
            return Some((text.to_owned(), false));
        }
        let (original, locale) = self.original?;
        let localized = original.resolve(locale, key)?;
        Some((
            localized.text.to_owned(),
            localized.english_fallback || (self.localizations.is_some() && locale == Locale::En),
        ))
    }

    fn target(&self, reference: &Reference) -> (ReferenceStatus, Option<&'a Asset>) {
        use ReferenceStatus::*;
        if reference.status != Resolved {
            return (reference.status, None);
        }
        let [id] = reference.target_ids.as_slice() else {
            return (
                if reference.target_ids.is_empty() {
                    Missing
                } else {
                    Ambiguous
                },
                None,
            );
        };
        match self.by_id.get(id.as_str()) {
            Some(Some(asset))
                if asset.source.build == reference.source.build
                    && asset.kind == reference.target_kind
                    && asset.key == reference.target_key =>
            {
                (Resolved, Some(asset))
            }
            Some(None) => (Ambiguous, None),
            _ => (Missing, None),
        }
    }
}

fn render_template(
    text: &str,
    required: Option<u64>,
    resource: Option<&str>,
    mut resolve: impl FnMut(&str) -> Option<String>,
) -> String {
    let clean: String = text
        .chars()
        .filter(|&c| c != char::from_u32(0x200b).unwrap() && c != char::from_u32(0xfeff).unwrap())
        .collect();
    let mut display = String::new();
    let mut rest = clean.as_str();
    while let Some((prefix, tail)) = rest.split_once('{') {
        let Some((token, after)) = tail.split_once('}') else {
            break;
        };
        display.push_str(prefix);
        let replacement = match token {
            "required" => required.map(|n| n.to_string()),
            "resource" => resource.map(str::to_owned),
            key => key.strip_prefix("string:").and_then(&mut resolve),
        };
        if let Some(value) = replacement {
            display.push_str(&value);
        } else {
            display.push_str("[…]");
        }
        rest = after;
    }
    display.push_str(rest);
    display.trim().to_owned()
}

fn field(data: &Value, pointer: &str) -> Option<String> {
    data.pointer(pointer)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn objective(action: Option<&str>, required: Option<u64>) -> Option<String> {
    let label = match action? {
        "DiscoverLandmark" => "Ort entdecken",
        "Kill" => "Gegner besiegen",
        "PvPKill" => "Gegner im PvP besiegen",
        "Craft" => "Gegenstand herstellen",
        "Possess" => "Gegenstand besitzen",
        "Equip" => "Gegenstand ausrüsten",
        "SellItem" => "Gegenstand verkaufen",
        "BuyItem" => "Gegenstand kaufen",
        "TakePhoto" => "Foto aufnehmen",
        "FindChest" => "Truhe finden",
        "CompleteQuest" => "Quest abschließen",
        "CompleteAdventure" => "Abenteuer abschließen",
        "CompleteNarrative" => "Erzählabschnitt abschließen",
        "LearnRecipe" | "KnowRecipe" => "Rezepte kennen",
        "Harvest" => "Ressourcen sammeln",
        _ => return None,
    };
    Some(match required {
        Some(n) => format!("{label} (Zielmenge: {n})"),
        None => label.to_owned(),
    })
}

struct RewardWalk<'i, 'a> {
    index: &'i QuestContentIndex<'a>,
    rewards: Vec<RewardContent>,
    truncated: bool,
}

impl<'a> RewardWalk<'_, 'a> {
    fn visit<'b>(&mut self, asset: &'b Asset, visited: &mut Vec<&'b str>, path: &mut Vec<&'b str>)
    where
        'a: 'b,
    {
        for edge in asset
            .references
            .iter()
            .filter(|edge| reward_edge(asset, edge))
        {
            if self.rewards.len() >= MAX_REWARD_ENTRIES || path.len() >= MAX_REWARD_DEPTH {
                self.truncated = true;
                return;
            }
            path.push(&edge.target_key);
            let (status, target) = self.index.target(edge);
            self.rewards.push(RewardContent {
                key: edge.target_key.clone(),
                kind: edge.target_kind,
                status,
                target_id: target.map(|asset| asset.id.clone()),
                name: target
                    .and_then(|asset| self.index.item(asset))
                    .map(|item| item.name),
                path: path.iter().map(|key| (*key).to_owned()).collect(),
            });
            if let Some(target) = target {
                if visited.contains(&target.id.as_str()) {
                    self.truncated = true;
                } else {
                    visited.push(&target.id);
                    self.visit(target, visited, path);
                    visited.pop();
                }
            }
            path.pop();
        }
    }
}

fn reward_edge(asset: &Asset, edge: &Reference) -> bool {
    use AssetKind::*;
    let prefix = asset.source.pointer.as_deref().unwrap_or_default();
    let field = edge.pointer.strip_prefix(prefix).unwrap_or_default();
    match (asset.kind, edge.target_kind) {
        (Quest, LootTable) => matches!(field, "/Awards/LootTable" | "/LootTable"),
        (Quest, RewardMail) => matches!(field, "/Awards/MailReward" | "/MailReward"),
        (Quest, Quest) => field == "/Chain/ChallengeToDisplayAwardsFrom",
        (RewardMail, LootTable) => field == "/LootTable",
        (LootTable, LootTable | LootList) | (LootList, Item | Resource) => {
            field.starts_with("/Entries/")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetStatus, Provenance};
    use serde_json::json;

    fn asset(key: &str, kind: AssetKind, data: Value) -> Asset {
        Asset {
            id: format!("fixture:{key}"),
            key: key.into(),
            name: key.into(),
            kind,
            status: AssetStatus::Metadata,
            data: Some(data),
            references: Vec::new(),
            size_bytes: None,
            source: Provenance {
                kind: SourceKind::ReferenceBundle,
                path: "fixture.json".into(),
                pointer: Some(format!("/{key}")),
                build: Some(REFERENCE_BUILD),
            },
        }
    }

    fn edge(from: &mut Asset, field: &str, key: &str, kind: AssetKind, status: ReferenceStatus) {
        let pointer = format!("{}{field}", from.source.pointer.as_deref().unwrap());
        from.references.push(Reference {
            source: Provenance {
                pointer: Some(pointer.clone()),
                ..from.source.clone()
            },
            pointer,
            target_kind: kind,
            target_key: key.into(),
            status,
            target_ids: if status == ReferenceStatus::Resolved {
                vec![format!("fixture:{key}")]
            } else {
                Vec::new()
            },
        });
    }

    fn catalog(assets: Vec<Asset>) -> Catalog {
        Catalog {
            build: Some(REFERENCE_BUILD),
            assets,
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn fallback_and_explicit_localizations() {
        let catalog = catalog(vec![
            asset(
                "DemoQuest",
                AssetKind::Quest,
                json!({
                    "Index": 42, "ActionName": "Craft", "NumberRequired": 3, "Awards": {"Experience": 2},
                    "MeandrosInfo": {"Name": "DEMO_NAME", "Description": "DEMO_DESC", "Lore": "DEMO_LORE"}
                }),
            ),
            asset(
                "DemoTool",
                AssetKind::Item,
                json!({"Index": 1, "ObjectType": "Tool"}),
            ),
        ]);
        let view = QuestContentIndex::new(&catalog)
            .quest(&catalog.assets[0])
            .unwrap();
        assert_eq!(view.title, "DemoQuest");
        assert!(!view.title_localized);
        assert_eq!(view.description_key.as_deref(), Some("DEMO_DESC"));
        assert_eq!(view.description, None);
        assert_eq!(view.index, Some(42));
        assert_eq!(view.experience, Some(2));
        assert_eq!(
            view.objective.as_deref(),
            Some("Gegenstand herstellen (Zielmenge: 3)")
        );
        let loc = Localizations::parse(br#"{"DEMO_NAME":"Testauftrag","DEMO_DESC":"Probe","DEMO_LORE":" ","item:DemoTool":"Testwerkzeug"}"#).unwrap();
        let index = QuestContentIndex::with_localizations(&catalog, &loc);
        let view = index.quest(&catalog.assets[0]).unwrap();
        assert!(view.title_localized);
        assert_eq!(view.title, "Testauftrag");
        assert_eq!(view.description.as_deref(), Some("Probe"));
        assert_eq!(view.lore, None);
        let item = index.item(&catalog.assets[1]).unwrap();
        assert_eq!(item.name, "Testwerkzeug");
        assert_eq!(item.object_type.as_deref(), Some("Tool"));
        assert_eq!(item.name_key, None);
        assert!(Localizations::parse(br#"{"bad":["not text"]}"#).is_err());
        assert!(Localizations::parse(b"[]").is_err());
        assert!(Localizations::parse(&vec![b' '; MAX_LOCALIZATION_BYTES as usize + 1]).is_err());
    }

    #[test]
    fn mail_chain_shows_resource_keys_and_unresolved_links_without_following_next() {
        use AssetKind::*;
        use ReferenceStatus::*;
        let mut q = asset(
            "q",
            Quest,
            json!({"Action":"FutureAction","Number":1,"Xp":0}),
        );
        q.source.kind = SourceKind::ReferenceDerived;
        edge(&mut q, "/Next", "next", Quest, Missing);
        edge(&mut q, "/MailReward", "mail", RewardMail, Resolved);
        let mut mail = asset("mail", RewardMail, json!({}));
        edge(&mut mail, "/LootTable", "table", LootTable, Resolved);
        let mut table = asset("table", LootTable, json!({}));
        edge(
            &mut table,
            "/Entries/0/LootTableOrList/LootList",
            "list",
            LootList,
            Resolved,
        );
        edge(
            &mut table,
            "/Entries/1/LootTableOrList/LootTable",
            "table",
            LootTable,
            Resolved,
        );
        let mut list = asset("list", LootList, json!({}));
        edge(
            &mut list,
            "/Entries/0/ItemSpec/Resource",
            "item",
            Resource,
            Resolved,
        );
        edge(
            &mut list,
            "/Entries/1/ItemSpec/Resource",
            "absent",
            Item,
            Missing,
        );
        edge(
            &mut list,
            "/Entries/2/ItemSpec/Resource",
            "double",
            Item,
            Ambiguous,
        );
        let catalog = catalog(vec![
            q,
            mail,
            table,
            list,
            asset("item", Resource, json!({})),
        ]);
        let view = QuestContentIndex::new(&catalog)
            .quest(&catalog.assets[0])
            .unwrap();
        assert_eq!(view.action.as_deref(), Some("FutureAction"));
        assert_eq!(view.objective, None);
        assert_eq!(view.experience, Some(0));
        assert!(view.rewards_truncated);
        assert_eq!(view.rewards.len(), 7);
        assert_eq!(view.rewards[3].path, ["mail", "table", "list", "item"]);
        assert_eq!(view.rewards[3].name.as_deref(), Some("item"));
        assert_eq!(view.rewards[4].status, Missing);
        assert_eq!(view.rewards[5].status, Ambiguous);
        assert!(view.rewards[5].target_id.is_none());
    }
}
