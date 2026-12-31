use super::design as d;
use eframe::egui::{self, RichText};
use skysaga_inspector::{
    AssetKind,
    quest_content::{ItemContent, QuestContent},
};

pub fn quest(
    ui: &mut egui::Ui,
    q: &QuestContent,
    mut icon: impl FnMut(&str) -> Option<egui::TextureHandle>,
) -> Option<String> {
    let mut next = None;
    pane(ui, "Aufgabe", |ui| {
        if let Some(objective) = &q.objective {
            ui.label(RichText::new(objective).size(22.0).strong());
            d::small(ui, "Aus Questaktion und Zielwert abgeleitet", d::MUTED);
        } else {
            d::small(ui, "Kein lesbares Ziel in diesem Datensatz.", d::MUTED);
        }
        if let Some(job) = &q.job {
            ui.label(format!("Beruf / Kategorie: {job}"));
        }
    });
    if let Some(item) = &q.required_item {
        let title = match q.action.as_deref() {
            Some("Craft") => "Herzustellende Gegenstände",
            Some("Harvest") => "Zu sammelnde Gegenstände",
            Some("Equip") => "Ausrüstung",
            Some("BuyItem") => "Zu kaufende Gegenstände",
            Some("SellItem") => "Zu verkaufende Gegenstände",
            _ => "Benötigte Gegenstände",
        };
        pane(ui, title, |ui| {
            egui::Grid::new("quest-required-items")
                .num_columns(3)
                .spacing(egui::vec2(16.0, 8.0))
                .min_col_width(46.0)
                .show(ui, |ui| {
                    let count = item
                        .count
                        .map(|n| format!("{n} ×"))
                        .unwrap_or_else(|| "-".to_owned());
                    ui.strong(count);
                    item_graphic(ui, item.target_id.as_deref().and_then(&mut icon));
                    if let Some(id) = &item.target_id {
                        if ui.link(&item.name).on_hover_text(&item.key).clicked() {
                            next = Some(id.clone());
                        }
                    } else {
                        ui.label(&item.name);
                    }
                    ui.end_row();
                    if let Some(material) = &item.material {
                        ui.label("");
                        ui.label("");
                        d::small(ui, format!("Material: {material}"), d::MUTED);
                        ui.end_row();
                    }
                });
        });
    }
    pane(ui, "Belohnungen", |ui| {
        if let Some(xp) = q.experience {
            ui.label(format!("{xp} Erfahrungspunkte"));
        }
        let mut seen = std::collections::HashSet::new();
        let items: Vec<_> = q
            .rewards
            .iter()
            .filter(|r| matches!(r.kind, AssetKind::Item | AssetKind::Resource))
            .filter(|r| {
                seen.insert((
                    r.key.as_str(),
                    r.quantity,
                    r.boosted,
                    r.target_id.as_deref(),
                ))
            })
            .collect();
        if items.is_empty() {
            d::small(ui, "Keine Gegenstandsbelohnung belegt", d::MUTED);
        } else {
            ui.strong("Mögliche Gegenstände");
            egui::Grid::new("quest-reward-items")
                .num_columns(3)
                .spacing(egui::vec2(16.0, 8.0))
                .min_col_width(46.0)
                .show(ui, |ui| {
                    for reward in items {
                        ui.strong(
                            reward
                                .quantity
                                .map(|n| format!("{n} ×"))
                                .unwrap_or_else(|| "-".to_owned()),
                        );
                        item_graphic(ui, reward.target_id.as_deref().and_then(&mut icon));
                        let name = reward.name.as_deref().unwrap_or(&reward.key);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(id) = &reward.target_id {
                                if ui
                                    .link(name)
                                    .on_hover_text(reward.path.join(" → "))
                                    .clicked()
                                {
                                    next = Some(id.clone());
                                }
                            } else {
                                ui.label(name);
                            }
                            if reward.boosted {
                                d::small(ui, "Boost-Alternative", d::MUTED);
                            }
                        });
                        ui.end_row();
                    }
                });
        }
        if q.rewards_truncated {
            d::small(
                ui,
                "Weitere Verweise sind nicht vollständig aufgelöst.",
                d::AMBER,
            );
        }
    });
    pane(ui, "Spieltexte", |ui| {
        text_field(
            ui,
            "Titel",
            q.title_localized.then_some(q.title.as_str()),
            q.title_key.as_deref(),
        );
        text_field(
            ui,
            "Beschreibung",
            q.description.as_deref(),
            q.description_key.as_deref(),
        );
        text_field(ui, "Hintergrund", q.lore.as_deref(), q.lore_key.as_deref());
        if q.english_fallback {
            d::small(ui, "Englischer Ersatztext vorhanden", d::MUTED);
        }
        if q.title_key.is_none()
            && q.description_key.is_none()
            && q.lore_key.is_none()
            && q.description.is_none()
            && q.lore.is_none()
        {
            d::small(
                ui,
                "Für diese Quest sind keine Originaltexte hinterlegt.",
                d::MUTED,
            );
        } else if (q.title_key.is_some() && !q.title_localized)
            || (q.description_key.is_some() && q.description.is_none())
            || (q.lore_key.is_some() && q.lore.is_none())
        {
            d::small(
                ui,
                "Für einzelne Felder ist kein Text hinterlegt, auch nicht auf Englisch.",
                d::MUTED,
            );
        }
    });
    next
}

pub fn item(ui: &mut egui::Ui, a: &ItemContent) {
    pane(ui, "Details", |ui| {
        if let Some(object_type) = &a.object_type {
            ui.label(format!("Typ: {object_type}"));
        }
        if let Some(rarity) = &a.rarity {
            ui.label(format!("Seltenheit: {rarity}"));
        }
        if a.is_quest_item == Some(true) {
            ui.label("Questgegenstand");
        }
        if let Some(index) = a.index {
            ui.label(format!("Katalogindex: {index}"));
        }
        text_field(
            ui,
            "Beschreibung",
            a.description.as_deref(),
            a.description_key.as_deref(),
        );
        text_field(ui, "Hintergrund", a.lore.as_deref(), a.lore_key.as_deref());
        if a.description.is_none() && a.description_key.is_none() && a.lore.is_none() {
            d::small(
                ui,
                "In dieser Quelle ist keine Spielbeschreibung belegt.",
                d::MUTED,
            );
        }
    });
}

fn item_graphic(ui: &mut egui::Ui, icon: Option<egui::TextureHandle>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::hover());
    if let Some(icon) = icon {
        let [w, h] = icon.size();
        let scale = 32.0 / w.max(h) as f32;
        let dst = egui::Rect::from_center_size(
            rect.center(),
            egui::vec2(w as f32 * scale, h as f32 * scale),
        );
        ui.painter().image(
            icon.id(),
            dst,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

fn pane(ui: &mut egui::Ui, heading: &str, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(d::CARD)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(heading).size(18.0).strong());
            f(ui);
        });
}

fn text_field(ui: &mut egui::Ui, label: &str, value: Option<&str>, key: Option<&str>) {
    if let Some(text) = value {
        ui.strong(label);
        ui.add(egui::Label::new(text).selectable(true));
    } else if key.is_some() {
        d::small(ui, format!("{label}: Kein Spieltext gefunden"), d::MUTED);
    }
}
