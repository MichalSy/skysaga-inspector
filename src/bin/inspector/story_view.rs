use super::design as d;
use eframe::egui;
use skysaga_inspector::quest_content::Content;

pub fn show(ui: &mut egui::Ui, content: &Content, quest: bool) {
    for (heading, text) in [
        ("Beschreibung", &content.description),
        ("Hintergrund", &content.lore),
    ] {
        if let Some(text) = text {
            ui.add_space(10.0);
            ui.strong(heading);
            ui.add(egui::Label::new(text).wrap().selectable(true));
        }
    }
    if content.english_fallback {
        d::small(ui, "Fehlende Übersetzung auf Englisch", d::MUTED);
    }
    if quest {
        ui.add_space(14.0);
        d::small(
            ui,
            "Titel und Beschreibung sind über ihre Text-IDs zugeordnet. Mengen und Belohnungen sind in dieser Tabelle nicht hinterlegt.",
            d::MUTED,
        );
    }
}
