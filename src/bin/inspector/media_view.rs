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

/// Rastert Geometrie und Textur mit fester Kamera in eine RGBA-Bitmap.
pub fn rasterize(
    mesh: &skysaga_inspector::bpc_mesh::MeshData,
    texture: Option<&skysaga_inspector::bpc_texture::Texture>,
) -> (u32, u32, Vec<u8>) {
    const W: usize = 512;
    const H: usize = 512;
    let mut rgba = Vec::with_capacity(W * H * 4);
    for _ in 0..W * H {
        rgba.extend_from_slice(&[24u8, 28u8, 32u8, 255u8]);
    }
    if mesh.positions.len() < 3 || mesh.indices.len() < 3 {
        return (W as u32, H as u32, rgba);
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in &mesh.positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let mut radius = 0.0f32;
    for p in &mesh.positions {
        radius = radius.max(
            ((p[0] - center[0]).powi(2) + (p[1] - center[1]).powi(2) + (p[2] - center[2]).powi(2))
                .sqrt(),
        );
    }
    if !radius.is_finite() || radius <= 0.0 {
        radius = 1.0;
    }
    let yaw = 0.9f32;
    let pitch = 0.45f32;
    let (sy, cy) = (yaw.sin(), yaw.cos());
    let (sp, cp) = (pitch.sin(), pitch.cos());
    let distance = radius * 2.6;
    let tan = 0.45f32;
    let has_uv = mesh.uvs.len() == mesh.positions.len();
    let mut proj: Vec<(f32, f32, f32)> = Vec::with_capacity(mesh.positions.len());
    let mut normals_view: Vec<[f32; 3]> = Vec::with_capacity(mesh.positions.len());
    for (i, p) in mesh.positions.iter().enumerate() {
        let x = p[0] - center[0];
        let y = p[1] - center[1];
        let z = p[2] - center[2];
        let x1 = cy * x + sy * z;
        let z1 = -sy * x + cy * z;
        let y2 = cp * y - sp * z1;
        let vz_raw = sp * y + cp * z1;
        let vz = if (vz_raw + distance).abs() < 0.01 {
            0.01 * (vz_raw + distance).signum()
        } else {
            vz_raw + distance
        };
        proj.push((
            W as f32 * 0.5 * (1.0 + (x1 / vz) / tan),
            H as f32 * 0.5 * (1.0 - (y2 / vz) / tan),
            1.0 / vz,
        ));
        let n = mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
        let nx1 = cy * n[0] + sy * n[2];
        let nz1 = -sy * n[0] + cy * n[2];
        let ny2 = cp * n[1] - sp * nz1;
        let nz2 = sp * n[1] + cp * nz1;
        let nn = (nx1 * nx1 + ny2 * ny2 + nz2 * nz2).sqrt();
        if nn > 0.0 {
            normals_view.push([nx1 / nn, ny2 / nn, nz2 / nn]);
        } else {
            normals_view.push([0.0, 1.0, 0.0]);
        }
    }
    let mut zbuf = vec![0.0f32; W * H];
    let light_raw = [0.4f32, 0.5, -0.75];
    let ln =
        (light_raw[0] * light_raw[0] + light_raw[1] * light_raw[1] + light_raw[2] * light_raw[2])
            .sqrt();
    let light = [light_raw[0] / ln, light_raw[1] / ln, light_raw[2] / ln];
    for tri in mesh.indices.chunks(3) {
        if tri.len() < 3 {
            continue;
        }
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let a = proj[i0];
        let b = proj[i1];
        let c = proj[i2];
        let denom = (b.1 - c.1) * (a.0 - c.0) - (b.0 - c.0) * (a.1 - c.1);
        if denom.abs() < 1e-6 {
            continue;
        }
        let n = normals_view[i0];
        let shade = 0.35 + 0.65 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).abs();
        let minx = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
        let maxx = a.0.max(b.0).max(c.0).ceil().min((W - 1) as f32) as usize;
        let miny = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
        let maxy = a.1.max(b.1).max(c.1).ceil().min((H - 1) as f32) as usize;
        if minx >= W || miny >= H || minx > maxx || miny > maxy {
            continue;
        }
        for y in miny..=maxy {
            for x in minx..=maxx {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let lambda_a = ((b.1 - c.1) * (px - c.0) - (b.0 - c.0) * (py - c.1)) / denom;
                let lambda_b = ((c.1 - a.1) * (px - c.0) - (c.0 - a.0) * (py - c.1)) / denom;
                let lambda_c = 1.0 - lambda_a - lambda_b;
                if lambda_a < 0.0 || lambda_b < 0.0 || lambda_c < 0.0 {
                    continue;
                }
                let depth = lambda_a * a.2 + lambda_b * b.2 + lambda_c * c.2;
                let idx = y * W + x;
                if depth <= zbuf[idx] {
                    continue;
                }
                zbuf[idx] = depth;
                let uv0 = if has_uv { mesh.uvs[i0] } else { [0.0, 0.0] };
                let uv1 = if has_uv { mesh.uvs[i1] } else { [0.0, 0.0] };
                let uv2 = if has_uv { mesh.uvs[i2] } else { [0.0, 0.0] };
                let u = lambda_a * uv0[0] + lambda_b * uv1[0] + lambda_c * uv2[0];
                let v = lambda_a * uv0[1] + lambda_b * uv1[1] + lambda_c * uv2[1];
                let mut r = (180.0 * shade).min(255.0) as u8;
                let mut g = (190.0 * shade).min(255.0) as u8;
                let mut bl = (200.0 * shade).min(255.0) as u8;
                if let Some(tex) = texture {
                    let tu = u.clamp(0.0, 1.0) * (tex.width - 1).max(1) as f32;
                    let tv = v.clamp(0.0, 1.0) * (tex.height - 1).max(1) as f32;
                    let tx = tu as usize;
                    let ty = tv as usize;
                    let o = (ty * tex.width as usize + tx) * 4;
                    if o + 3 < tex.rgba.len() {
                        r = (tex.rgba[o] as f32 * shade).min(255.0) as u8;
                        g = (tex.rgba[o + 1] as f32 * shade).min(255.0) as u8;
                        bl = (tex.rgba[o + 2] as f32 * shade).min(255.0) as u8;
                    }
                }
                let o = idx * 4;
                rgba[o] = r;
                rgba[o + 1] = g;
                rgba[o + 2] = bl;
                rgba[o + 3] = 255;
            }
        }
    }
    (W as u32, H as u32, rgba)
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
