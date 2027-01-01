use super::design as d;
use eframe::egui::{self, Color32, Pos2, RichText, Shape, Stroke, Vec2, vec2};
use serde_json::Value;
use skysaga_inspector::{Asset, AssetKind};

type Point = [f64; 3];
const MAX_VOXELS: usize = 4096;

pub struct MeshView {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub triangles: usize,
}

pub fn show(ui: &mut egui::Ui, asset: &Asset, mesh: Option<&MeshView>) {
    let Some(data) = &asset.data else { return };
    match asset.kind {
        AssetKind::Model => model(ui, data, mesh),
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

fn draw_mesh(ui: &mut egui::Ui, mesh: &MeshView) {
    let img = egui::ColorImage::from_rgba_unmultiplied(
        [mesh.width.max(1) as usize, mesh.height.max(1) as usize],
        &mesh.rgba,
    );
    let handle = ui
        .ctx()
        .load_texture("model_view", img, egui::TextureOptions::LINEAR);
    ui.add(
        egui::Image::from_texture(&handle)
            .max_size(vec2(ui.available_width().min(520.0), 320.0))
            .corner_radius(10.0),
    );
    d::small(
        ui,
        format!("Original-Mesh: {} - {} Dreiecke", mesh.name, mesh.triangles),
        d::MUTED,
    );
}

fn xyz(data: &Value) -> Option<Point> {
    let p = [
        data.get("X")?.as_f64()?,
        data.get("Y")?.as_f64()?,
        data.get("Z")?.as_f64()?,
    ];
    p.iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
        .then_some(p)
}

fn project([x, y, z]: Point) -> [f64; 2] {
    [(x - z) * 0.866, (x + z) * 0.5 - y]
}

fn corners(min: Point, max: Point) -> [Point; 8] {
    std::array::from_fn(|i| {
        std::array::from_fn(|axis| {
            if i & (1 << axis) == 0 {
                min[axis]
            } else {
                max[axis]
            }
        })
    })
}

fn model(ui: &mut egui::Ui, data: &Value, mesh: Option<&MeshView>) {
    if let Some(mesh) = mesh.filter(|m| !m.rgba.is_empty()) {
        draw_mesh(ui, mesh);
        return;
    }
    let bounds = data
        .get("Bounds")
        .and_then(|b| Some((xyz(b.get("Min")?)?, xyz(b.get("Max")?)?)))
        .filter(|(min, max)| (0..3).all(|i| min[i] <= max[i]));
    let raw = data.get("VoxelOccupancy").and_then(Value::as_array);
    let mut voxels: Vec<_> = raw
        .into_iter()
        .flatten()
        .take(MAX_VOXELS)
        .filter_map(xyz)
        .collect();
    voxels.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 290.0), egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 10.0, d::CARD);
    p.text(
        r.min + vec2(16.0, 12.0),
        egui::Align2::LEFT_TOP,
        "MODELLMETADATEN  /  KEIN ORIGINALMESH",
        egui::FontId::proportional(12.0),
        d::MINT,
    );
    let mut points = Vec::new();
    // Die Mesh-Bounds können in anderen Einheiten angegeben sein als Voxelfelder.
    // Daher beide nie gemeinsam skalieren oder als Originalgeometrie ausgeben.
    if !voxels.is_empty() {
        for &v in &voxels {
            points.extend(corners(v, v.map(|a| a + 1.0)).map(project));
        }
    } else if let Some((min, max)) = bounds {
        points.extend(corners(min, max).map(project));
    }
    if points.is_empty() {
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            "Keine verwertbare Geometrie in dieser Quelle",
            egui::FontId::proportional(16.0),
            d::MUTED,
        );
    } else {
        let (min, max) = points.into_iter().fold(
            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
            |(min, max), v| {
                (
                    [min[0].min(v[0]), min[1].min(v[1])],
                    [max[0].max(v[0]), max[1].max(v[1])],
                )
            },
        );
        let scale = (f64::from((r.width() - 60.0).max(1.0)) / (max[0] - min[0]).max(0.0001))
            .min(215.0 / (max[1] - min[1]).max(0.0001));
        let point = |v| -> Pos2 {
            let [x, y] = project(v);
            r.center()
                + vec2(
                    ((x - (max[0] + min[0]) * 0.5) * scale) as f32,
                    ((y - (max[1] + min[1]) * 0.5) * scale) as f32 + 10.0,
                )
        };
        if !voxels.is_empty() {
            let colors = [
                Color32::from_rgb(64, 133, 141),
                Color32::from_rgb(35, 83, 106),
                Color32::from_rgb(111, 208, 188),
            ];
            for v in &voxels {
                let c = corners(*v, v.map(|a| a + 1.0)).map(point);
                for (face, color) in [[1, 3, 7, 5], [4, 5, 7, 6], [2, 6, 7, 3]]
                    .into_iter()
                    .zip(colors)
                {
                    p.add(Shape::convex_polygon(
                        face.map(|i| c[i]).into(),
                        color,
                        Stroke::new(0.75_f32, d::BASE),
                    ));
                }
            }
        } else if let Some((min, max)) = bounds {
            let pts = corners(min, max).map(point);
            for i in 0..8 {
                for bit in [1, 2, 4] {
                    if i & bit == 0 {
                        p.line_segment([pts[i], pts[i | bit]], Stroke::new(2.0_f32, d::MINT));
                    }
                }
            }
        }
    }
    if let Some([x, y, z]) = data.get("Size").and_then(xyz) {
        d::small(
            ui,
            format!("Modellgröße: {x:.2} × {y:.2} × {z:.2} (Quelldaten)"),
            d::MUTED,
        );
    }
    if !voxels.is_empty() {
        d::small(
            ui,
            format!(
                "Voxelbelegung: {} von {} Feldern",
                voxels.len(),
                raw.map_or(0, Vec::len)
            ),
            d::MUTED,
        );
    } else {
        d::small(
            ui,
            "Gezeigt werden nur die äußeren Modellgrenzen, wenn sie vorliegen.",
            d::MUTED,
        );
    }
}

fn animation(ui: &mut egui::Ui, data: &Value) {
    ui.label(RichText::new("Animationsclips").size(21.0).strong());
    d::small(
        ui,
        "Referenzdaten; Gelenke und Originalanimation werden nicht abgespielt.",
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
    fn projection_and_style_samples() {
        assert_eq!(project([1.0, 1.0, 1.0]), [0.0, 0.0]);
        assert_eq!(corners([0.0; 3], [1.0; 3])[7], [1.0; 3]);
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
