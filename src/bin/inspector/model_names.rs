//! Die technischen Schlüssel bleiben unverändert. Anzeigenamen und Suchindex
//! entstehen nach jedem Quellen- oder Sprachwechsel aus den geladenen Daten.
use super::{Asset, K, LanguageChoice, Library};
use skysaga_inspector::{
    ReferenceStatus,
    original_locale::{Locale, text_id},
    quest_content::{material_neutral_name, resource_text_keys},
};
use std::collections::{BTreeSet, HashMap};

/// Geteilte Modelle behalten alle belegten Namen. Eine gleichnamige
/// Ressource oder ein gemeinsamer Artname kann die Auswahl präzisieren.
#[derive(Clone, Default)]
struct Titles {
    direct: BTreeSet<String>,
    canonical: BTreeSet<String>,
    groups: BTreeSet<String>,
}

fn single(names: &BTreeSet<String>) -> Option<&str> {
    names
        .first()
        .filter(|_| names.len() == 1)
        .map(String::as_str)
}

impl Titles {
    fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.groups.is_empty()
    }

    fn chosen(&self) -> Option<&str> {
        single(&self.direct)
            .or_else(|| single(&self.canonical))
            .or_else(|| single(&self.groups))
    }
}

#[derive(Default)]
struct Label {
    primary: Titles,
    english: Titles,
    search: String,
}

struct Name {
    text: String,
    fallback: bool,
}

impl Label {
    fn add(&mut self, alias: &str, title: Option<Name>, canonical: bool) {
        self.search.push(' ');
        self.search.push_str(alias);
        if let Some(name) = title {
            let titles = self.language(name.fallback);
            if canonical {
                titles.canonical.insert(name.text.clone());
            }
            titles.direct.insert(name.text);
        }
    }

    fn language(&mut self, fallback: bool) -> &mut Titles {
        if fallback {
            &mut self.english
        } else {
            &mut self.primary
        }
    }

    fn current(&self) -> &Titles {
        if self.primary.is_empty() {
            &self.english
        } else {
            &self.primary
        }
    }

    fn aliases(&self) -> BTreeSet<&str> {
        let mut names: BTreeSet<_> = self
            .primary
            .direct
            .union(&self.english.direct)
            .map(String::as_str)
            .collect();
        if let Some(name) = self.current().chosen() {
            names.insert(name);
        }
        names
    }
}

pub(super) fn fallback(asset: &Asset) -> String {
    if let Some(data) = &asset.data {
        if let Some(node) = data["node_name"].as_str() {
            return format!("Knoten · {}", readable(node));
        }
        if asset.key.starts_with("0x")
            && let Some(aliases) = data["entities"].as_array()
            && let Some(name) = aliases.first().and_then(|v| v.as_str())
        {
            let extra = if aliases.len() > 1 {
                format!(" (+{})", aliases.len() - 1)
            } else {
                String::new()
            };
            return format!("Entität · {}{extra}", readable(name));
        }
    }
    readable(&asset.key)
}

pub(super) fn readable(key: &str) -> String {
    let Some(stem) = key.strip_prefix("o_") else {
        return key.replace('_', " ");
    };
    let mut result = String::new();
    for word in stem.split('_').filter(|w| !w.is_empty()) {
        if !result.is_empty() {
            result.push(' ');
        }
        let mut chars = word.chars();
        if let Some(c) = chars.next() {
            result.extend(c.to_uppercase());
        }
        let mut lower = false;
        for ch in chars {
            if lower && ch.is_ascii_uppercase() {
                result.push(' ');
            }
            result.push(ch);
            lower = ch.is_ascii_lowercase();
        }
    }
    if result.is_empty() {
        key.to_owned()
    } else {
        result
    }
}

fn resource_alias(entity: &str) -> &str {
    match entity.split_once('_') {
        Some((prefix, name))
            if prefix.eq_ignore_ascii_case("held") || prefix.eq_ignore_ascii_case("drop") =>
        {
            name.trim()
        }
        _ => entity,
    }
}

/// Nur Originalgrafiken. Für ein geteiltes Mesh darf es ohne direkten
/// Bildbeleg genau ein passendes Inventarsymbol geben.
pub(super) fn icons(l: &Library) -> HashMap<usize, usize> {
    let mut by_resource = HashMap::<_, BTreeSet<_>>::new();
    let mut linked = HashMap::<_, BTreeSet<_>>::new();
    for a in &l.catalog.assets {
        if !matches!(a.kind, K::Item | K::Resource) {
            continue;
        }
        let Some(icon) = l.item_icon(a) else {
            continue;
        };
        by_resource
            .entry(a.key.to_ascii_lowercase())
            .or_default()
            .insert(icon);
        for link in &a.references {
            if link.target_kind == K::Model
                && link.status == ReferenceStatus::Resolved
                && let [id] = link.target_ids.as_slice()
                && let Some(&j) = l.by_id.get(id)
            {
                linked.entry(j).or_default().insert(icon);
            }
        }
    }
    let mut result = HashMap::new();
    for (i, a) in l
        .catalog
        .assets
        .iter()
        .enumerate()
        .filter(|(_, a)| super::Group::Models.matches(a))
    {
        let direct = a
            .references
            .iter()
            .filter_map(|r| {
                if r.target_kind != K::BpcTexture
                    || r.status != ReferenceStatus::Resolved
                    || !matches!(
                        r.pointer.as_str(),
                        "/image/model_icon" | "/image/creature_set_icon" | "/image/npc_portrait"
                    )
                {
                    return None;
                }
                let [id] = r.target_ids.as_slice() else {
                    return None;
                };
                l.by_id.get(id).copied()
            })
            .collect::<BTreeSet<_>>();
        let mut options = if direct.is_empty() {
            linked.remove(&i).unwrap_or_default()
        } else {
            direct
        };
        if options.is_empty()
            && let Some(entities) = a.data.as_ref().and_then(|d| d["entities"].as_array())
        {
            for entity in entities.iter().filter_map(|v| v.as_str()) {
                let key = resource_alias(entity).to_ascii_lowercase();
                if let Some(found) = by_resource.get(&key) {
                    options.extend(found);
                } else if entity.starts_with("drop_")
                    && key.contains("_icon_")
                    && a.key
                        .strip_prefix("o_")
                        .is_some_and(|stem| stem.eq_ignore_ascii_case(entity))
                    && let Some(found) = by_resource.get(&key.replacen("_icon_", "_", 1))
                {
                    options.extend(found);
                }
            }
        }
        if options.len() == 1 {
            result.insert(i, *options.first().unwrap());
        }
    }
    result
}

fn text_keys(entity: &str) -> Vec<String> {
    let mut keys = resource_text_keys(resource_alias(entity), "NAME").to_vec();
    keys.push(format!("CHARATTACH_NAME_{entity}"));
    keys.push(format!("CREATURE_NAME_{entity}"));
    if let Some((base, level)) = entity.rsplit_once('_')
        && !level.is_empty()
        && level.bytes().all(|c| c.is_ascii_digit())
    {
        keys.push(format!("CREATURE_NAME_{base}"));
    }
    let lower = entity.to_ascii_lowercase();
    if lower.starts_with("npc_") {
        keys.push(entity.to_owned());
    } else if let Some(vendor) = lower.strip_prefix("hub_npc_") {
        keys.push(format!("NPCVENDORNAME_{vendor}"));
    }
    keys
}

// Ausschließlich die Rangfolge bereits verknüpfter Namen bestimmen.
// Der vollständige Ressourcenschlüssel muss in seinem Namensraum passen.
fn canonical(model: &str, alias: &str) -> bool {
    let model = model.to_ascii_lowercase();
    let Some(stem) = model.strip_prefix("o_") else {
        return false;
    };
    if stem.eq_ignore_ascii_case(alias) {
        return true;
    }
    let Some((kind, key)) = stem.split_once('_') else {
        return false;
    };
    let resource = resource_alias(alias).to_ascii_lowercase();
    let matches = |name: &str| {
        key == name || (matches!(kind, "gear" | "tool") && key.strip_suffix("_drop") == Some(name))
    };
    matches(&resource)
        || match kind {
            "gear" => resource.strip_prefix("armour_").is_some_and(matches),
            "tool" => resource.strip_prefix("weapon_").is_some_and(matches),
            _ => false,
        }
}

fn display_name(raw: &str) -> Option<String> {
    let name = material_neutral_name(raw);
    (name.chars().any(char::is_alphanumeric)
        && !name
            .trim_matches(['[', ']'])
            .split_whitespace()
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case("placeholder")))
    .then_some(name)
}

fn localized(l: &Library, resource: Option<&str>, keys: &[String]) -> Option<Name> {
    let ids: Vec<_> = keys.iter().map(|key| text_id(key)).collect();
    localized_ids(l, resource, &ids)
}

fn localized_ids(l: &Library, resource: Option<&str>, ids: &[u32]) -> Option<Name> {
    let locale = match l.language {
        LanguageChoice::Original(locale) => locale,
        LanguageChoice::Custom => {
            if let Some(custom) =
                resource.and_then(|alias| l.custom_texts.as_ref()?.get(&format!("item:{alias}")))
            {
                return Some(Name {
                    text: custom.to_owned(),
                    fallback: false,
                });
            }
            Locale::En
        }
        LanguageChoice::Technical => return None,
    };
    for lang in [Some(locale), (locale != Locale::En).then_some(Locale::En)]
        .into_iter()
        .flatten()
    {
        for &id in ids {
            if let Some(text) = l.original_locales.exact(lang, id).and_then(display_name) {
                return Some(Name {
                    text,
                    fallback: lang != locale || l.language == LanguageChoice::Custom,
                });
            }
        }
    }
    None
}

fn resource_title(l: &Library, resource: &str) -> Option<Name> {
    localized(l, Some(resource), &resource_text_keys(resource, "NAME"))
}

fn values(v: &serde_json::Value) -> impl Iterator<Item = &str> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
}

// model_characters stellt diese beiden Felder nur für die per Tribe
// aufgelösten Spieler-Torsi bereit. Teile verweisen über feature_of zurück.
fn player(data: &serde_json::Value) -> Option<(&str, &str)> {
    let mut pairs = data["features"].as_array()?.iter().flat_map(|f| {
        f["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Some((v["tribe"].as_str()?, v["gender"].as_str()?)))
    });
    let first = pairs.next()?;
    pairs.all(|pair| pair == first).then_some(first)
}

fn gender_name(l: &Library, gender: &str) -> Option<Name> {
    // Die Gender-Werte entsprechen den englischen UI-Texten. Exakter
    // Abgleich einschließlich Großschreibung, keine festen String-IDs.
    let mut ids = l
        .original_locales
        .ids()
        .filter(|&id| l.original_locales.exact(Locale::En, id) == Some(gender));
    let id = ids.next()?;
    if ids.next().is_some() {
        return None;
    }
    localized_ids(l, None, &[id])
}

fn labels(l: &Library) -> HashMap<usize, Label> {
    let mut labels = HashMap::<usize, Label>::new();
    let mut models = HashMap::new();
    let mut genders = HashMap::new();
    for (i, a) in l.catalog.assets.iter().enumerate() {
        if a.kind == K::Model {
            let label = labels.entry(i).or_default();
            models
                .entry(a.key.to_ascii_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(Some(i));
            if let Some(data) = &a.data {
                if let Some((tribe, gender)) = player(data) {
                    let key = format!("TRIBE_NAME_{tribe}");
                    if let Some(mut name) = localized(l, None, std::slice::from_ref(&key)) {
                        if let Some(extra) = genders
                            .entry(gender)
                            .or_insert_with(|| gender_name(l, gender))
                            .as_ref()
                            && extra.fallback == name.fallback
                        {
                            name.text = format!("{} · {}", name.text, extra.text);
                        }
                        label.add(&key, Some(name), true);
                    }
                }
                for alias in values(&data["entities"]) {
                    let title = localized(l, Some(resource_alias(alias)), &text_keys(alias));
                    label.add(alias, title, canonical(&a.key, alias));
                }
                let keys = &data["name_keys"];
                for alias in values(&keys["resources"]) {
                    label.add(alias, resource_title(l, alias), false);
                }
                for (resource, ids) in data["name_ids"].as_object().into_iter().flatten() {
                    let ids: Vec<_> = ids
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| u32::try_from(v.as_u64()?).ok())
                        .collect();
                    let name = localized_ids(l, Some(resource), &ids);
                    label.add(resource, name, canonical(&a.key, resource));
                }
                for key in values(&keys["creatures"]) {
                    label.add(key, localized(l, None, &[key.to_owned()]), false);
                }
                for key in values(&keys["groups"]) {
                    if let Some(name) = localized(l, None, &[key.to_owned()]) {
                        label.language(name.fallback).groups.insert(name.text);
                    }
                }
                if let Some(id) = data["actor"]["resource_id"].as_str() {
                    label.add(id, None, false);
                }
            }
        }
        if !matches!(a.kind, K::Item | K::Resource | K::Entity) {
            continue;
        }
        for link in &a.references {
            if link.target_kind != K::Model || link.status != ReferenceStatus::Resolved {
                continue;
            }
            let [id] = link.target_ids.as_slice() else {
                continue;
            };
            let Some(&j) = l.by_id.get(id) else { continue };
            let title = match a.kind {
                K::Item | K::Resource => resource_title(l, &a.key),
                _ => None,
            };
            labels.entry(j).or_default().add(
                &a.key,
                title,
                canonical(&l.catalog.assets[j].key, &a.key),
            );
        }
    }
    let mut variants = Vec::new();
    for (key, index) in &models {
        if let Some(i) = index
            && labels[i].current().is_empty()
            && let Some(base) = key.strip_suffix("_drop")
            && let Some(Some(j)) = models.get(base)
            && !labels[j].current().is_empty()
        {
            variants.push((*i, base, *j));
        }
    }
    for (i, base, j) in variants {
        let primary = labels[&j].primary.clone();
        let english = labels[&j].english.clone();
        let label = labels.entry(i).or_default();
        label.add(base, None, false);
        label.primary = primary;
        label.english = english;
    }
    labels
}

pub(super) fn apply(l: &mut Library) -> HashMap<usize, Vec<String>> {
    let mut names = HashMap::new();
    for (i, label) in labels(l) {
        let a = &l.catalog.assets[i];
        let title = match label.current().chosen() {
            Some(title) if a.key.to_ascii_lowercase().ends_with("_drop") => {
                format!("{title} · Drop")
            }
            Some(title) => title.to_owned(),
            None => fallback(a),
        };
        let mut search = format!(" {title} {} {}", a.name, label.search);
        let aliases = label.aliases();
        for name in &aliases {
            search.push(' ');
            search.push_str(name);
        }
        l.search_text[i].push_str(&search.to_lowercase());
        l.titles[i] = title;
        if !aliases.is_empty() {
            names.insert(i, aliases.into_iter().map(str::to_owned).collect());
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_include_the_original_key_and_level_independent_creature_name() {
        assert!(text_keys("Held_Test_Pot").contains(&"RESOURCE_NAME_Test_Pot".to_owned()));
        assert!(
            text_keys("drop_Test_Pot").contains(&"RESOURCE_NAME_Test_Pot_NO_MATERIALS".to_owned())
        );
        assert!(text_keys("Example_4").contains(&"CREATURE_NAME_Example".to_owned()));
        assert!(!text_keys("Example_A").contains(&"CREATURE_NAME_Example".to_owned()));
        assert!(text_keys("NPC_Sample").contains(&"NPC_Sample".to_owned()));
    }

    fn name(text: &str) -> Option<Name> {
        Some(Name {
            text: text.into(),
            fallback: false,
        })
    }

    #[test]
    fn different_names_do_not_replace_the_model_key() {
        let mut label = Label::default();
        label.add("Sample_L", name("Topf"), false);
        label.add("Sample_R", name("Topf"), false);
        assert_eq!(label.current().chosen(), Some("Topf"));
        label.add("Sample_A", name("Schale"), false);
        assert_eq!(label.current().chosen(), None);
        assert!(label.search.contains("Sample_R"));
        assert_eq!(readable("o_demo_FoodBowl_A"), "Demo Food Bowl A");
        assert_eq!(readable("0x0123"), "0x0123");
    }

    #[test]
    fn preferred_language_precedes_english_but_preserves_search_terms() {
        let mut label = Label::default();
        label.add(
            "Sample",
            Some(Name {
                text: "Dish".into(),
                fallback: true,
            }),
            true,
        );
        assert_eq!(label.current().chosen(), Some("Dish"));
        label.add("Sample_B", name("Schale"), false);
        assert_eq!(label.current().chosen(), Some("Schale"));
        assert_eq!(label.aliases(), BTreeSet::from(["Dish", "Schale"]));
        assert_eq!(display_name("[Placeholder]"), None);
        assert_eq!(display_name(" {unknown} "), None);
    }

    #[test]
    fn common_tag_and_canonical_keys_only_disambiguate_known_names() {
        assert!(canonical("o_drop_Trail_Lamp", "drop_Trail_Lamp"));
        assert!(canonical("o_tool_Trail_Lamp", "held_Weapon_Trail_Lamp"));
        assert!(canonical(
            "o_gear_Generic_Belt_drop",
            "drop_Armour_Generic_Belt"
        ));
        assert!(!canonical("o_tool_Trail_Lamp", "Weapon_Trail_Lamp_Rare"));
        assert!(!canonical("o_tool_Trail_Lamp", "Weapon_Lamp"));
        let mut label = Label::default();
        label.add("Variant_A", name("Eule"), false);
        label.add("Variant_B", name("Kauz"), false);
        label.primary.groups.insert("Vogel".into());
        assert_eq!(label.current().chosen(), Some("Vogel"));
        label.add("Variant_C", name("Eule"), true);
        assert_eq!(label.current().chosen(), Some("Eule"));
        assert_eq!(label.aliases(), BTreeSet::from(["Eule", "Kauz"]));
    }

    #[test]
    fn player_body_requires_consistent_tribe_and_gender() {
        let value = serde_json::json!({"tribe":"Example","gender":"Female"});
        let mut data = serde_json::json!({"feature_of":[{"options":[value]}]});
        assert_eq!(player(&data), None);
        data["features"] = serde_json::json!([{"options":[value,value]}]);
        assert_eq!(player(&data), Some(("Example", "Female")));
        data["features"][0]["options"][1]["gender"] = serde_json::json!("Male");
        assert_eq!(player(&data), None);
    }

    #[test]
    #[ignore = "benötigt die lokale Originalinstallation"]
    fn original_model_names_follow_language() {
        let Ok(original) = std::env::var("SKYSAGA_TEST_ORIGINAL") else {
            return;
        };
        let mut library = Library::open(super::super::Paths {
            original,
            reference: std::env::var("SKYSAGA_TEST_REFERENCE").unwrap_or_default(),
            ..Default::default()
        })
        .unwrap();
        library.update_language(LanguageChoice::Original(Locale::De));
        let german = labels(&library);
        let players: Vec<_> = german
            .keys()
            .filter(|&&i| {
                library.catalog.assets[i]
                    .data
                    .as_ref()
                    .and_then(player)
                    .is_some()
            })
            .map(|&i| library.titles[i].as_str())
            .collect();
        eprintln!(
            "{} Spielerprofile, {} mit Geschlechtsangabe",
            players.len(),
            players.iter().filter(|s| s.contains(" · ")).count()
        );
        for (group, visible) in [("Katalog", false), ("Modellliste", true)] {
            let rows: Vec<_> = german
                .iter()
                .filter(|(i, _)| !visible || library.listed[**i])
                .collect();
            let de = rows
                .iter()
                .filter(|(_, l)| l.primary.chosen().is_some())
                .count();
            let en = rows
                .iter()
                .filter(|(_, l)| l.primary.is_empty() && l.english.chosen().is_some())
                .count();
            let ambiguous = rows
                .iter()
                .filter(|(_, l)| l.current().chosen().is_none() && !l.aliases().is_empty())
                .count();
            let multiple = rows.iter().filter(|(_, l)| l.aliases().len() > 1).count();
            eprintln!(
                "{group}: {} Modelle, {de} Titel aus deutscher Tabelle, {en} englische Ersatztitel, {ambiguous} mehrdeutig ohne Haupttitel, {multiple} mit mehreren Namen, {} ohne Textbeleg",
                rows.len(),
                rows.len() - de - en - ambiguous
            );
        }
        for (&i, label) in &german {
            for name in label.aliases() {
                assert!(library.search_text[i].contains(&name.to_lowercase()));
            }
        }
        let localized = german
            .values()
            .filter(|label| label.current().chosen().is_some())
            .count();
        let meshes = german
            .iter()
            .filter(|(i, label)| {
                let a = &library.catalog.assets[**i];
                label.current().chosen().is_some()
                    && super::super::has_mesh(a)
                    && !super::super::is_points(a)
            })
            .count();
        let points = german
            .iter()
            .filter(|(i, label)| {
                label.current().chosen().is_some()
                    && super::super::is_points(&library.catalog.assets[**i])
            })
            .count();
        let titles: Vec<_> = german
            .keys()
            .map(|&i| (i, library.titles[i].clone()))
            .collect();
        let only_id = titles
            .iter()
            .filter(|(_, name)| name.starts_with("0x"))
            .count();
        library.update_language(LanguageChoice::Original(Locale::En));
        let changed = titles
            .iter()
            .filter(|(i, name)| library.titles[*i] != *name)
            .count();
        eprintln!(
            "{} Modelle, {localized} eindeutige Spielnamen (Deutsch mit englischem Ersatz), davon {meshes} mit Mesh und {points} als Punktwolke, {changed} Titelwechsel Deutsch/Englisch, {only_id} reine IDs",
            titles.len()
        );
        assert!(localized > 0 && changed > 0);
    }
}
