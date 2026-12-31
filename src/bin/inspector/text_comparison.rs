use super::design as d;
use eframe::egui::{self, RichText};
use skysaga_inspector::{
    Asset, AssetKind, AssetStatus, Catalog, Provenance, SourceKind,
    original_locale::{Locale, OriginalLocales, text_id},
    quest_content::resource_text_keys,
};
use std::collections::{BTreeMap, BTreeSet};

fn known_keys(catalog: &Catalog, locales: &OriginalLocales) -> BTreeMap<u32, BTreeSet<String>> {
    let mut keys: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    let add = |keys: &mut BTreeMap<u32, BTreeSet<String>>, key: &str| {
        let id = text_id(key);
        if !key.is_empty() && locales.contains_id(id) {
            keys.entry(id).or_default().insert(key.to_owned());
        }
    };
    for asset in &catalog.assets {
        if asset.kind == AssetKind::Quest {
            if let Some(data) = &asset.data {
                for field in ["Name", "Description", "Lore"] {
                    if let Some(key) = data
                        .get("MeandrosInfo")
                        .and_then(|v| v.get(field))
                        .and_then(serde_json::Value::as_str)
                    {
                        add(&mut keys, key);
                    }
                }
            }
        } else if matches!(asset.kind, AssetKind::Item | AssetKind::Resource) {
            for field in ["NAME", "DESCRIPTION", "LORE"] {
                for key in resource_text_keys(&asset.key, field) {
                    add(&mut keys, &key);
                }
            }
        }
    }
    for id in locales.ids() {
        for locale in locales.available() {
            if let Some(raw) = locales.exact(locale, id) {
                for tail in raw.split("{string:").skip(1) {
                    if let Some((key, _)) = tail.split_once('}')
                        && key.len() <= 200
                        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    {
                        add(&mut keys, key);
                    }
                }
            }
        }
    }
    keys
}

pub fn append(catalog: &mut Catalog, locales: &OriginalLocales) {
    let named = known_keys(catalog, locales);
    let Some(source) = catalog
        .assets
        .iter()
        .find(|a| a.kind == AssetKind::StringTable)
        .map(|a| a.source.path.clone())
    else {
        return;
    };
    let directory = source.rsplit_once('/').map_or(".", |(dir, _)| dir);
    let mut rows: Vec<_> = locales
        .ids()
        .map(|id| {
            let names: Vec<_> = named.get(&id).into_iter().flatten().cloned().collect();
            let label = if names.is_empty() {
                format!("ID 0x{id:08X}")
            } else {
                names.join(" / ")
            };
            (id, label, names)
        })
        .collect();
    rows.sort_by(|a, b| (a.2.is_empty(), a.1.as_str()).cmp(&(b.2.is_empty(), b.1.as_str())));
    catalog
        .assets
        .extend(rows.into_iter().map(|(id, label, keys)| Asset {
            id: format!("localized-text:{id}"),
            key: format!("{id:08X}"),
            name: label,
            kind: AssetKind::TextEntry,
            status: AssetStatus::Metadata,
            source: Provenance {
                kind: SourceKind::Original,
                path: directory.to_string(),
                pointer: None,
                build: catalog.build,
            },
            data: Some(serde_json::json!({"text_id":id,"keys":keys})),
            references: Vec::new(),
            size_bytes: None,
        }));
}

pub fn id(asset: &Asset) -> Option<u32> {
    asset
        .data
        .as_ref()?
        .get("text_id")?
        .as_u64()?
        .try_into()
        .ok()
}

pub fn search_body(asset: &Asset, locales: &OriginalLocales) -> String {
    let Some(id) = id(asset) else {
        return String::new();
    };
    let mut items = vec![id.to_string()];
    for locale in locales.available() {
        if let Some(text) = locales.exact(locale, id) {
            items.push(text.chars().take(2048).collect());
        }
    }
    items.join(" ")
}

pub fn show(ui: &mut egui::Ui, asset: &Asset, locales: &OriginalLocales, selected: Option<Locale>) {
    let Some(id) = id(asset) else { return };
    let keys = asset
        .data
        .as_ref()
        .and_then(|v| v.get("keys"))
        .and_then(serde_json::Value::as_array);
    if keys.is_none_or(Vec::is_empty) {
        d::small(
            ui,
            "Für diese ID ist kein symbolischer Schlüssel belegt.",
            d::MUTED,
        );
    }
    d::small(ui, format!("Text-ID 0x{id:08X} · {id}"), d::MUTED);
    d::small(
        ui,
        "Alle zugeordneten Sprachfassungen aus der Installation. Spielvorlagen bleiben mit ihren Platzhaltern sichtbar.",
        d::MUTED,
    );
    let mut languages: Vec<_> = locales.available().collect();
    languages.sort_by_key(|&locale| (Some(locale) != selected, locale != Locale::En, locale));
    let columns = if ui.available_width() >= 600.0 { 2 } else { 1 };
    for row in languages.chunks(columns) {
        ui.columns(columns, |cells| {
            for (cell, &locale) in cells.iter_mut().zip(row) {
                language_card(cell, locales, id, locale, selected);
            }
        });
    }
}

fn language_card(
    ui: &mut egui::Ui,
    locales: &OriginalLocales,
    id: u32,
    locale: Locale,
    selected: Option<Locale>,
) {
    egui::Frame::new()
        .fill(d::CARD)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(locale.label()).strong().color(
                    if Some(locale) == selected {
                        d::MINT
                    } else {
                        d::TEXT
                    },
                ));
                if locales.exact(locale, id).is_none() && locales.resolve_id(locale, id).is_some() {
                    d::small(ui, "Englischer Ersatz", d::AMBER);
                }
            });
            if let Some(value) = locales.resolve_id(locale, id) {
                let text: String = value
                    .text
                    .chars()
                    .filter(|c| !matches!(*c, '\u{200b}' | '\u{feff}'))
                    .collect();
                ui.add(egui::Label::new(text).selectable(true));
            } else {
                d::small(ui, "Keine Fassung verfügbar", d::MUTED);
            }
        });
}
