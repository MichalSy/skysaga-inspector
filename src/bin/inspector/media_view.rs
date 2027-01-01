use super::design as d;
use eframe::egui::{self, RichText};
use serde_json::Value;
use skysaga_inspector::{Asset, AssetKind};

pub fn show(ui: &mut egui::Ui, asset: &Asset) {
    let Some(data) = &asset.data else { return };
    match asset.kind {
        AssetKind::Animation => animation(ui, data),
        AssetKind::UiLayout => {
            ui.label(format!("{} zugeordnete Bilder", asset.references.len()));
            d::small(ui, "Layoutdaten, keine Bildschirmvorschau", d::MUTED);
        }
        _ => {}
    }
}

fn animation(ui: &mut egui::Ui, data: &Value) {
    ui.label(RichText::new("Animationsclips").size(21.0).strong());
    d::small(
        ui,
        "Passende Animationen und Posen lassen sich am verknüpften 3D-Modell ansehen.",
        d::MUTED,
    );
    if let Some(anims) = data.get("Anims").and_then(Value::as_array) {
        for anim in anims.iter().take(32) {
            if let Some(name) = anim.get("Name").and_then(Value::as_str) {
                ui.strong(name);
            }
            if let Some(clips) = anim.get("Clips").and_then(Value::as_array) {
                for clip in clips.iter().take(32) {
                    let name = clip
                        .get("Name")
                        .and_then(Value::as_str)
                        .unwrap_or("Unbenannter Clip");
                    if let Some(length) = clip.get("Length").and_then(Value::as_f64) {
                        ui.label(format!("{name}  /  Länge: {length:.2}"));
                    } else {
                        ui.label(name);
                    }
                }
                if clips.len() > 32 {
                    d::small(ui, "Weitere Clips stehen unter Quelle & JSON.", d::MUTED);
                }
            }
        }
        if anims.len() > 32 {
            d::small(
                ui,
                "Weitere Animationen stehen unter Quelle & JSON.",
                d::MUTED,
            );
        }
    } else {
        d::small(
            ui,
            "Sequenzdefinition: Details stehen unter Quelle & JSON.",
            d::MUTED,
        );
    }
}
