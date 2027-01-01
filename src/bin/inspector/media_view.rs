use super::design as d;
use eframe::egui::{self, Color32, RichText, Vec2};
use serde_json::Value;
use skysaga_inspector::{Asset, AssetKind};

pub fn show(ui: &mut egui::Ui, asset: &Asset) {
    let Some(data) = &asset.data else { return };
    match asset.kind {
        AssetKind::Animation => animation(ui, data),
        AssetKind::UiStyle => style(ui, data),
        AssetKind::UiLayout => {
            ui.label(format!("{} zugeordnete Bilder", asset.references.len()));
            d::small(ui, "Layoutdaten, keine Bildschirmvorschau", d::MUTED);
        }
        AssetKind::AudioBank | AssetKind::AudioEvent => sound(ui, asset.kind, data),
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

fn colors(text: &str) -> Vec<([u8; 3], String)> {
    let mut found = Vec::new();
    for token in text.split('#').skip(1) {
        let hex: String = token
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .take(9)
            .collect();
        let color = match hex.len() {
            3 => {
                let b = hex.as_bytes();
                [b[0], b[1], b[2]].map(|n| (n as char).to_digit(16).unwrap() as u8 * 17)
            }
            6 | 8 => [0, 2, 4].map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()),
            _ => continue,
        };
        if !found.iter().any(|(_, n)| n == &hex) {
            found.push((color, hex));
        }
        if found.len() >= 24 {
            break;
        }
    }
    found
}

fn style(ui: &mut egui::Ui, data: &Value) {
    let Some(text) = data.as_str() else { return };
    ui.label(RichText::new("Oberflächenstil").size(21.0).strong());
    d::small(
        ui,
        "Farben aus dem Stiltext. Kein Originalbildschirm, kein HTML oder Skript wird ausgeführt.",
        d::MUTED,
    );
    let text = &text[..text.floor_char_boundary(text.len().min(24 * 1024))];
    ui.horizontal_wrapped(|ui| {
        for ([r, g, b], s) in colors(text) {
            ui.vertical(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(68.0, 42.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 6.0, Color32::from_rgb(r, g, b));
                ui.monospace(format!("#{s}"));
            });
        }
    });
    ui.label(RichText::new("Stildefinition").strong());
    ui.add(egui::Label::new(RichText::new(text).monospace()).selectable(true));
}

fn sound(ui: &mut egui::Ui, kind: AssetKind, data: &Value) {
    ui.label(
        RichText::new(if kind == AssetKind::AudioBank {
            "Soundbank"
        } else {
            "Soundereignis"
        })
        .size(21.0)
        .strong(),
    );
    d::small(
        ui,
        "Wwise-Katalogeintrag; keine Audiodatei in dieser Quelle.",
        d::MUTED,
    );
    if let Some(id) = data.get("id").and_then(Value::as_str) {
        ui.label(format!("Sound-ID: {id}"));
    }
    if let Some(path) = data.get("path").and_then(Value::as_str) {
        ui.label(format!("Bankpfad: {path}"));
    }
    if let Some(bank) = data
        .get("bank")
        .or_else(|| data.get("index"))
        .and_then(Value::as_u64)
    {
        ui.label(format!("Bankindex: {bank}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn style_samples() {
        assert_eq!(
            colors("color:#a0f; background:#00ff99; color:#a0f")[0].0,
            [170, 0, 255]
        );
        assert_eq!(
            colors("color:#a0f; background:#00ff99; color:#a0f").len(),
            2
        );
    }
}
