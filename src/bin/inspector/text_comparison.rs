use super::{design as d, flag};
use eframe::egui;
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
    let mut languages: Vec<_> = locales.available().collect();
    languages.sort_by_key(|&locale| (Some(locale) != selected, locale != Locale::En, locale));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        let text_width = (width - TEXT_START - INSET).max(1.0);
        let (header, _) = ui.allocate_exact_size(egui::vec2(width, 38.0), egui::Sense::hover());
        ui.painter().rect_filled(
            header,
            egui::CornerRadius {
                nw: 7,
                ne: 7,
                sw: 0,
                se: 0,
            },
            d::PANEL,
        );
        for (x, heading) in [(INSET, "Sprache"), (TEXT_START, "Übersetzung")] {
            ui.painter().text(
                egui::pos2(header.left() + x, header.center().y),
                egui::Align2::LEFT_CENTER,
                heading,
                egui::FontId::proportional(13.0),
                d::MUTED,
            );
        }
        divider(ui.painter(), header);
        for locale in languages {
            let value = locales.resolve_id(locale, id);
            let text: String = value
                .map_or("-", |v| v.text)
                .chars()
                .filter(|c| !matches!(*c, '\u{200b}' | '\u{feff}'))
                .collect();
            let fallback = value.is_some_and(|v| v.english_fallback);
            let text_height = ui
                .painter()
                .layout(
                    text.clone(),
                    egui::FontId::proportional(15.0),
                    d::TEXT,
                    text_width,
                )
                .size()
                .y;
            let block_height = text_height + if fallback { 18.0 } else { 0.0 };
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(width, (block_height + 22.0).max(44.0)),
                egui::Sense::hover(),
            );
            divider(ui.painter(), row);
            let flag_rect = egui::Rect::from_min_size(
                row.left_center() + egui::vec2(INSET, -8.5),
                egui::vec2(26.0, 17.0),
            );
            flag::paint(ui.painter(), flag_rect, Some(locale));
            ui.interact(
                flag_rect,
                ui.id().with(locale.label()),
                egui::Sense::hover(),
            )
            .on_hover_text(locale.label());
            let content = egui::Rect::from_min_size(
                egui::pos2(row.left() + TEXT_START, row.center().y - block_height / 2.0),
                egui::vec2(text_width, block_height),
            );
            let mut cell = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(locale.label())
                    .max_rect(content)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            cell.set_width(text_width);
            cell.spacing_mut().item_spacing.y = 3.0;
            let response = cell.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .size(15.0)
                        .color(if value.is_some() { d::TEXT } else { d::MUTED }),
                )
                .wrap()
                .selectable(true),
            );
            if value.is_none() {
                response.on_hover_text("Keine Fassung verfügbar");
            }
            if fallback {
                d::small(&mut cell, "Englischer Ersatz", d::AMBER);
            }
        }
    });
}

const INSET: f32 = 16.0;
const TEXT_START: f32 = 108.0;

fn divider(painter: &egui::Painter, row: egui::Rect) {
    painter.hline(
        (row.left() + INSET)..=(row.right() - INSET).max(row.left() + INSET),
        row.bottom(),
        egui::Stroke::new(1.0_f32, d::LINE.gamma_multiply(0.60)),
    );
}
