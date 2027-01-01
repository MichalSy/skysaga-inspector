//! Lesbare Ansichten für Quest- und Ressourcen-Metadaten aus Build 36731.
use crate::original_locale::{Locale, OriginalLocales};
use crate::{Asset, AssetKind, Catalog, REFERENCE_BUILD, Reference, ReferenceStatus, SourceKind};
use serde_json::Value;
use std::{collections::HashMap, fs, io, io::Read, path::Path};

const MAX_LOCALIZATION_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REWARD_ENTRIES: usize = 256;
const MAX_REWARD_DEPTH: usize = 16;
pub(crate) const CHEST_LANDMARK_POINTER: &str =
    "/PossessParams/DropInChests/ChestCheck/ChestInLandmark/BelongsToLandmark";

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
    pub objective_resource: Option<(String, String)>,
    pub required_item: Option<RequiredItem>,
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
pub struct RequiredItem {
    pub name: String,
    pub key: String,
    pub target_id: Option<String>,
    pub count: Option<u64>,
    pub material: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ItemContent {
    /// Nutzertext oder technische Ressourcen-ID.
    pub name: String,
    pub name_localized: bool,
    /// Nativer Textschlüssel, wenn der Name aus einer Originaltabelle stammt.
    pub name_key: Option<String>,
    pub description: Option<String>,
    pub description_key: Option<String>,
    pub lore: Option<String>,
    pub lore_key: Option<String>,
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
    /// Menge aus einem einzelnen Beutelisteneintrag, keine Auszahlungsgarantie.
    pub quantity: Option<u64>,
    pub boosted: bool,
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
        let mut english_fallback = false;
        let required_item = bundle_item_pointer(data).and_then(|pointer| {
            let quest_pointer = asset.source.pointer.as_deref()?;
            let target_key = field(data, pointer)?;
            let edge = asset.references.iter().find(|r| {
                r.pointer.strip_prefix(quest_pointer) == Some(pointer)
                    && r.target_key == target_key
                    && matches!(r.target_kind, AssetKind::Item | AssetKind::Resource)
            });
            let display = self
                .item_name(&target_key)
                .map(|(_, text, fallback)| {
                    english_fallback |= fallback;
                    text
                })
                .unwrap_or_else(|| target_key.clone());
            let material = pointer
                .split('/')
                .nth(1)
                .filter(|param| {
                    data.pointer(&format!("/{param}/MaterialsMustMatch"))
                        .and_then(Value::as_bool)
                        == Some(true)
                })
                .and_then(|_| pointer.strip_suffix("/Resource"))
                .and_then(|p| data.pointer(&format!("{p}/Materials/Primary/MaterialOrDefault")))
                .and_then(|m| {
                    if m.get("Type").and_then(Value::as_str) != Some("Specific") {
                        return None;
                    }
                    let key = m
                        .get("Material")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())?;
                    let Some((text, fallback)) = self.translate(&format!("MATERIAL_NAME_{key}"))
                    else {
                        return Some(key.to_owned());
                    };
                    english_fallback |= fallback;
                    Some(render_template(&text, None, None, None, |nested| {
                        let (value, fallback) = self.translate(nested)?;
                        english_fallback |= fallback;
                        Some(value)
                    }))
                });
            Some(RequiredItem {
                key: target_key,
                name: display,
                target_id: edge.and_then(|e| self.target(e).1).map(|a| a.id.clone()),
                count: required.filter(|n| *n > 0),
                material,
            })
        });
        let objective_resource = required_item
            .as_ref()
            .map(|item| (item.key.clone(), item.name.clone()));
        let resource = objective_resource
            .as_ref()
            .map(|(_, display)| display.as_str());
        let landmark_key = (asset.source.kind == SourceKind::ReferenceBundle)
            .then(|| self.chest_landmark_key(asset))
            .flatten();
        let mut render = |key: Option<&str>| {
            let (text, fallback) = self.translate(key?)?;
            english_fallback |= fallback;
            Some(render_template(
                &text,
                required,
                resource,
                landmark_key.as_deref(),
                |nested| {
                    if let Some(action) = nested.strip_prefix("control:") {
                        let key = format!("control:{}", action.trim().to_lowercase());
                        return self.localizations?.get(&key).map(str::to_owned);
                    }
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
            objective_resource,
            required_item,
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
        let name = self.item_name(&asset.key);
        let description = self
            .localizations
            .and_then(|l| l.get(&format!("item-description:{}", asset.key)))
            .map(|s| (None, s.to_owned(), false))
            .or_else(|| self.item_field(&asset.key, "DESCRIPTION"));
        let lore = self.item_field(&asset.key, "LORE");
        Some(ItemContent {
            name: name
                .as_ref()
                .map(|(_, text, _)| text.clone())
                .unwrap_or_else(|| asset.key.clone()),
            name_localized: name.is_some(),
            name_key: name.and_then(|(key, _, _)| key),
            description: description.as_ref().map(|(_, text, _)| text.clone()),
            description_key: description.and_then(|(key, _, _)| key),
            lore: lore.as_ref().map(|(_, text, _)| text.clone()),
            lore_key: lore.and_then(|(key, _, _)| key),
            index: data["Index"].as_u64(),
            object_type: field(data, "/ObjectType"),
            rarity: field(data, "/RarityLevel"),
            is_quest_item: data["IsQuestItem"].as_bool(),
        })
    }

    fn item_name(&self, resource: &str) -> Option<(Option<String>, String, bool)> {
        self.localizations
            .and_then(|l| l.get(&format!("item:{resource}")))
            .map(|s| (None, s.to_owned(), false))
            .or_else(|| self.item_field(resource, "NAME"))
    }

    fn item_field(&self, resource: &str, field: &str) -> Option<(Option<String>, String, bool)> {
        let (original, locale) = self.original?;
        let keys = resource_text_keys(resource, field);
        // Erst beide Varianten in der gewählten Sprache; erst danach beide englischen Varianten.
        for candidate in [locale, Locale::En] {
            for key in &keys {
                let Some(raw) = original.exact(candidate, crate::original_locale::text_id(key))
                else {
                    continue;
                };
                let display = if field == "NAME" {
                    material_neutral_name(raw)
                } else {
                    clean_text(raw).trim().to_owned()
                };
                if !display.is_empty() {
                    return Some((Some(key.clone()), display, candidate != locale));
                }
            }
        }
        None
    }

    fn chest_landmark_key(&self, quest: &Asset) -> Option<String> {
        let origin = quest.source.pointer.as_deref()?;
        let mut links = quest.references.iter().filter(|link| {
            link.target_kind == AssetKind::Landmark
                && link.pointer.strip_prefix(origin) == Some(CHEST_LANDMARK_POINTER)
        });
        let link = links.next()?;
        if links.next().is_some() {
            return None;
        }
        let landmark = self.target(link).1?;
        if landmark.source.kind != SourceKind::ReferenceBundle
            || landmark.source.build != quest.source.build
        {
            return None;
        }
        field(landmark.data.as_ref()?, "/NameStringID")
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

/// Expliziter, aktivierter Itemfilter einer Questaktion. Mengen anderer Felder sind keine Questziele.
pub(crate) fn bundle_item_pointer(data: &Value) -> Option<&'static str> {
    let (flag, resource) = match data.get("ActionName")?.as_str()? {
        "Possess" => (
            "/PossessParams/ItemSpec/TestForItem",
            "/PossessParams/ItemSpec/ItemSpec/ItemSpec/Resource",
        ),
        "Craft" => (
            "/CraftParams/ItemSpecFilter/TestForItem",
            "/CraftParams/ItemSpecFilter/ItemSpec/ItemSpec/Resource",
        ),
        "Equip" => (
            "/EquipParams/ItemSpecFilter/TestForItem",
            "/EquipParams/ItemSpecFilter/ItemSpec/ItemSpec/Resource",
        ),
        "Harvest" => (
            "/HarvestParams/ItemSpec/TestForItem",
            "/HarvestParams/ItemSpec/ItemSpec/ItemSpec/Resource",
        ),
        "BuyItem" => (
            "/BuyItemParams/ItemSpec/TestForItem",
            "/BuyItemParams/ItemSpec/ItemSpec/ItemSpec/Resource",
        ),
        "SellItem" => (
            "/SellItemParams/ItemSpec/TestForItem",
            "/SellItemParams/ItemSpec/ItemSpec/ItemSpec/Resource",
        ),
        _ => return None,
    };
    let specific = flag
        .strip_suffix("/TestForItem")
        .map(|p| format!("{p}/SpecificItem"))?;
    (data.pointer(flag).and_then(Value::as_bool) == Some(true)
        && data.pointer(&specific).and_then(Value::as_bool) == Some(true))
    .then_some(resource)
}

pub fn resource_text_keys(resource: &str, field: &str) -> [String; 2] {
    [
        format!("RESOURCE_{field}_{resource}_NO_MATERIALS"),
        format!("RESOURCE_{field}_{resource}"),
    ]
}

fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|&c| c != char::from_u32(0x200b).unwrap() && c != char::from_u32(0xfeff).unwrap())
        .collect()
}

pub fn material_neutral_name(text: &str) -> String {
    let text = clean_text(text)
        .replace("{primaryMaterialName}", "")
        .replace("{secondaryMaterialName}", "");
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '-');
    if text.contains('{') {
        return String::new();
    }
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()))
        .unwrap_or_default()
}

fn render_template(
    text: &str,
    required: Option<u64>,
    resource: Option<&str>,
    landmark_key: Option<&str>,
    resolve: impl FnMut(&str) -> Option<String>,
) -> String {
    let mut display = String::new();
    Template {
        required,
        resource,
        landmark_key,
        resolve,
        remaining: 128,
    }
    .expand(text, 0, &mut display);
    display.trim().to_owned()
}

struct Template<'a, F> {
    required: Option<u64>,
    resource: Option<&'a str>,
    landmark_key: Option<&'a str>,
    resolve: F,
    remaining: usize,
}

const MAX_TEMPLATE_DEPTH: usize = 8;
const MAX_RENDERED_BYTES: usize = 32 * 1024;

impl<F: FnMut(&str) -> Option<String>> Template<'_, F> {
    fn expand(&mut self, text: &str, depth: usize, out: &mut String) {
        let clean = clean_text(text);
        let mut rest = clean.as_str();
        while out.len() < MAX_RENDERED_BYTES {
            let Some((prefix, tail)) = rest.split_once('{') else {
                break;
            };
            let Some((token, after)) = tail.split_once('}') else {
                break;
            };
            append_bounded(out, prefix);
            let mut replaced = false;
            match token {
                "required" => {
                    if let Some(n) = self.required {
                        append_bounded(out, &n.to_string());
                        replaced = true;
                    }
                }
                "resource" => {
                    if let Some(resource) = self.resource {
                        append_bounded(out, resource);
                        replaced = true;
                    }
                }
                control if control.starts_with("control:") && self.remaining > 0 => {
                    self.remaining -= 1;
                    if let Some(binding) = (self.resolve)(control) {
                        append_bounded(out, &clean_text(&binding));
                        replaced = true;
                    }
                }
                nested if depth < MAX_TEMPLATE_DEPTH && self.remaining > 0 => {
                    let key = if nested == "landmark" {
                        self.landmark_key
                    } else {
                        nested.strip_prefix("string:")
                    };
                    if let Some(key) = key {
                        self.remaining -= 1;
                        if let Some(value) = (self.resolve)(key) {
                            self.expand(&value, depth + 1, out);
                            replaced = true;
                        }
                    }
                }
                _ => {}
            }
            if !replaced {
                append_bounded(out, &rest[prefix.len()..rest.len() - after.len()]);
            }
            rest = after;
        }
        append_bounded(out, rest);
    }
}

fn append_bounded(out: &mut String, text: &str) {
    let len = text.len().min(MAX_RENDERED_BYTES.saturating_sub(out.len()));
    out.push_str(&text[..text.floor_char_boundary(len)]);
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
            let (quantity, boosted) = loot_stack(asset, edge);
            self.rewards.push(RewardContent {
                key: edge.target_key.clone(),
                kind: edge.target_kind,
                status,
                target_id: target.map(|asset| asset.id.clone()),
                name: target
                    .and_then(|asset| self.index.item(asset))
                    .map(|item| item.name),
                quantity,
                boosted,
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

fn loot_stack(asset: &Asset, edge: &Reference) -> (Option<u64>, bool) {
    if asset.kind != AssetKind::LootList
        || !matches!(edge.target_kind, AssetKind::Item | AssetKind::Resource)
    {
        return (None, false);
    }
    let field = edge
        .pointer
        .strip_prefix(asset.source.pointer.as_deref().unwrap_or_default())
        .unwrap_or_default();
    let Some((row, suffix)) = field
        .strip_prefix("/Entries/")
        .and_then(|s| s.split_once('/'))
    else {
        return (None, false);
    };
    let Ok(index) = row.parse::<usize>() else {
        return (None, false);
    };
    let (key, boosted) = match suffix {
        "ItemSpec/Resource" => ("Quantity", false),
        "BoostedItemSpec/ItemSpec/Resource" => ("BoostedQuantity", true),
        _ => return (None, false),
    };
    let quantity = asset
        .data
        .as_ref()
        .and_then(|data| data.get("Entries"))
        .and_then(Value::as_array)
        .and_then(|rows| rows.get(index))
        .and_then(|row| row.get(key))
        .and_then(Value::as_u64)
        .filter(|n| *n > 0);
    (quantity, boosted)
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

    #[test]
    fn specific_quest_filters_and_boosted_loot_preserve_each_source_quantity() {
        let filters = |specific| json!({"ActionName":"Possess","PossessParams":{"ItemSpec":{"TestForItem":true,"SpecificItem":specific}}});
        assert!(bundle_item_pointer(&filters(false)).is_none());
        assert!(bundle_item_pointer(&filters(true)).is_some());
        let mut list = asset(
            "sample",
            AssetKind::LootList,
            json!({"Entries":[{"Quantity":5,"BoostedQuantity":10}]}),
        );
        edge(
            &mut list,
            "/Entries/0/ItemSpec/Resource",
            "fixture",
            AssetKind::Item,
            ReferenceStatus::Missing,
        );
        edge(
            &mut list,
            "/Entries/0/BoostedItemSpec/ItemSpec/Resource",
            "fixture",
            AssetKind::Item,
            ReferenceStatus::Missing,
        );
        assert_eq!(loot_stack(&list, &list.references[0]), (Some(5), false));
        assert_eq!(loot_stack(&list, &list.references[1]), (Some(10), true));
        list.data = Some(json!({"Entries":[{"Quantity":5}]}));
        assert_eq!(loot_stack(&list, &list.references[1]), (None, true));
    }

    #[test]
    fn resolves_nested_text_keys_and_stops_cycles() {
        let rendered = render_template(
            "Berge {string:TEST_MATERIAL} Erz.",
            None,
            None,
            None,
            |key| match key {
                "TEST_MATERIAL" => Some("{string:TEST_COLOR}".into()),
                "TEST_COLOR" => Some("Schwarz".into()),
                _ => None,
            },
        );
        assert_eq!(rendered, "Berge Schwarz Erz.");
        let mut calls = 0;
        let value = render_template("{string:CYCLE}", None, None, None, |_| {
            calls += 1;
            Some("{string:CYCLE}".into())
        });
        assert_eq!(value, "{string:CYCLE}");
        assert_eq!(calls, MAX_TEMPLATE_DEPTH);
    }

    #[test]
    fn preserves_unresolved_placeholders_and_resolves_user_bindings() {
        let marked = "Öffne die Übersicht mit ({control: Test Action}).";
        assert_eq!(render_template(marked, None, None, None, |_| None), marked);
        assert_eq!(
            render_template(marked, None, None, None, |key| (key
                == "control: Test Action")
                .then(|| "F8".into())),
            "Öffne die Übersicht mit (F8)."
        );
        assert_eq!(
            render_template("{control: Test Action} drücken", None, None, None, |_| {
                None
            }),
            "{control: Test Action} drücken"
        );
        let unresolved = "{future: etwas} {required} {string:TEST_UNKNOWN}";
        assert_eq!(
            render_template(unresolved, None, None, None, |_| None),
            unresolved
        );
    }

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
            evidence: None,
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
    fn renders_only_a_resolved_localized_chest_landmark() {
        use AssetKind::{Landmark, Quest};
        use ReferenceStatus::{Missing, Resolved};
        let loc = Localizations::parse(
            br#"{"TEST_QUEST":"Ort: {landmark}.","TEST_LOCATION":"{string:TEST_NAME}","TEST_NAME":"Turm"}"#,
        )
        .unwrap();
        let mut quest = asset(
            "quest",
            Quest,
            json!({"ActionName": "Possess", "MeandrosInfo": {"Name": "TEST_QUEST"}}),
        );
        let landmark = asset("place", Landmark, json!({"NameStringID": "TEST_LOCATION"}));
        edge(
            &mut quest,
            CHEST_LANDMARK_POINTER,
            "place",
            Landmark,
            Resolved,
        );
        let mut catalog = catalog(vec![quest, landmark]);
        let render = |catalog: &Catalog| {
            QuestContentIndex::with_localizations(catalog, &loc)
                .quest(&catalog.assets[0])
                .unwrap()
                .title
        };
        assert_eq!(render(&catalog), "Ort: Turm.");
        catalog.assets[1].data = Some(json!({"NameStringID": "UNKNOWN_LOCATION"}));
        assert_eq!(render(&catalog), "Ort: {landmark}.");
        catalog.assets[1].data = Some(json!({"NameStringID": "TEST_LOCATION"}));
        catalog.assets[0].references[0].status = Missing;
        assert_eq!(render(&catalog), "Ort: {landmark}.");
        catalog.assets[0].references[0].status = Resolved;
        catalog.assets[0].references[0].pointer = "/unrelated/BelongsToLandmark".into();
        assert_eq!(render(&catalog), "Ort: {landmark}.");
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
