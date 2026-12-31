use super::design as d;
use eframe::egui::{self, RichText};
use skysaga_inspector::{
    AssetKind, Reference,
    quest_content::{ItemContent, QuestContent},
};

pub fn quest(ui: &mut egui::Ui, q: &QuestContent, references: &[Reference]) -> Option<String> {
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
        for r in references
            .iter()
            .filter(|r| {
                [
                    "/CraftParams/",
                    "/PossessParams/",
                    "/EquipParams/",
                    "/CompleteAllQuestsParams/",
                ]
                .iter()
                .any(|p| r.pointer.contains(p))
            })
            .take(12)
        {
            let name = q
                .objective_resource
                .as_ref()
                .filter(|(key, _)| key == &r.target_key)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| d::title(&r.target_key, r.target_kind));
            ui.horizontal_wrapped(|ui| {
                d::small(ui, "Benötigt", d::MUTED);
                if let [id] = r.target_ids.as_slice() {
                    if ui.link(name).clicked() {
                        next = Some(id.clone());
                    }
                } else {
                    ui.label(name);
                }
            });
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
    pane(ui, "Belohnungen", |ui| {
        if let Some(xp) = q.experience {
            ui.label(format!("{xp} Erfahrungspunkte"));
        }
        if q.rewards.is_empty() && q.experience.is_none() {
            d::small(ui, "Keine Belohnung in dieser Quelle belegt.", d::MUTED);
        }
        if !q.rewards.is_empty() {
            d::small(
                ui,
                "Mögliche Inhalte der hinterlegten Beutetabellen. Keine Drop-Garantie.",
                d::MUTED,
            );
        }
        for reward in &q.rewards {
            let name = reward.name.as_deref().unwrap_or(&reward.key);
            let caption = d::title(name, reward.kind);
            ui.horizontal_wrapped(|ui| {
                d::small(ui, d::kind(reward.kind).0, d::kind(reward.kind).2);
                if let Some(id) = &reward.target_id {
                    if ui
                        .link(caption)
                        .on_hover_text(reward.path.join(" → "))
                        .clicked()
                    {
                        next = Some(id.clone());
                    }
                } else {
                    ui.label(caption);
                    let (label, color) = d::resolution(reward.status);
                    d::small(ui, label, color);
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
    next
}

pub fn item(ui: &mut egui::Ui, a: &ItemContent, kind: AssetKind) {
    pane(
        ui,
        if kind == AssetKind::Item {
            "Gegenstand"
        } else {
            "Ressource"
        },
        |ui| {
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
        },
    );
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
