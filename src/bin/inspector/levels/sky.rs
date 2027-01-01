//! Nur freie Himmelsbereiche des originalen Waldpanoramas. Kein Gebäude
//! und kein Baum der Cubemap wird auf die bewegliche Kamera projiziert.
use super::{
    super::model_view::WorldView,
    source::{Source, hex, location},
};
use eframe::egui::{self, Color32, Rect, pos2};
use skysaga_inspector::bpc_texture::{Texture, decode_cubemap};

pub struct Sky([Texture; 6]);

pub fn environment(s: &Source) -> Option<&serde_json::Value> {
    s.report["environments"].as_array()?.iter().find(|e| {
        e["m_skydome"]["name"] == "skydome_Forest_Default_Island_Day"
            && e["m_teleporterCubemap"]["rows"].is_array()
    })
}

impl Sky {
    pub fn load(s: &Source, entry: &serde_json::Value) -> Result<Self, String> {
        let link = &entry["m_teleporterCubemap"];
        let (bank, row) = location(link).ok_or("Der Verweis auf das Waldpanorama fehlt.")?;
        let mut archive = s.archive(bank).ok_or("Die Bank des Waldpanoramas fehlt.")?;
        let item = archive.entries.get(row).ok_or("Das Waldpanorama fehlt.")?;
        if item.kind() != 0
            || item.unpacked_size != 2_097_304
            || Some(item.resource_id) != hex(&link["id"])
        {
            return Err("Unbekanntes Panoramaformat.".into());
        }
        let data = archive.read_payload(row).map_err(|e| e.to_string())?;
        if data.get(..8)
            != hex(&link["id"])
                .map(u64::to_le_bytes)
                .as_ref()
                .map(|b| b.as_slice())
        {
            return Err("Falsche Panorama-ID.".into());
        }
        decode_cubemap(&data).map(Self).map_err(|e| e.to_string())
    }

    fn sample(&self, index: usize, u: f32, v: f32) -> [f32; 3] {
        let t = &self.0[index];
        let x = (u.clamp(0., 1.) * (t.width - 1) as f32) as usize;
        let y = (v.clamp(0., 1.) * (t.height - 1) as f32) as usize;
        let offset = (y * t.width as usize + x) * 4;
        std::array::from_fn(|i| t.rgba[offset + i] as f32)
    }

    fn sky(&self, x: f32, y: f32, z: f32) -> Color32 {
        let w = x.abs().max(z.abs()).max(0.001);
        let h = y / w;
        let (i, u) = if x.abs() > z.abs() {
            if x > 0. { (4, z / w) } else { (5, -z / w) }
        } else if z < 0. {
            (1, x / w)
        } else {
            (0, -x / w)
        };
        let base = self.sample(1, 0.71, (0.5 - 0.5 * h).clamp(0., 0.405));
        let high = if h >= 1. {
            self.sample(2, 0.5 - 0.5 * x / y, 0.5 - 0.5 * z / y)
        } else {
            self.sample(i, 0.5 + 0.5 * u, 0.5 - 0.5 * h)
        };
        let mix = ((h - 0.81) / 0.19).clamp(0., 1.);
        let fog = ((0.23 - h) * 2.8).clamp(0., 1.);
        let [r, g, b] = std::array::from_fn(|i| {
            ((base[i] * (1. - mix) + high[i] * mix) * (1. - fog) + [191., 226., 244.][i] * fog)
                as u8
        });
        Color32::from_rgb(r, g, b)
    }

    pub fn paint(&self, ui: &egui::Ui, rect: Rect, view: WorldView) {
        let mut mesh = egui::Mesh::default();
        let tan = (0.5 * view.fov).tan();
        let (sy, cy) = view.yaw.sin_cos();
        let (sp, cp) = view.pitch.sin_cos();
        const NX: u32 = 96;
        const NY: u32 = 54;
        for row in 0..=NY {
            let v = row as f32 / NY as f32;
            let y = (1. - 2. * v) * tan * rect.height() / rect.width();
            let forward = cp - sp * y;
            for c in 0..=NX {
                let u = c as f32 / NX as f32;
                let x = (2. * u - 1.) * tan;
                let color = self.sky(x * cy + forward * sy, sp + cp * y, x * sy - forward * cy);
                mesh.colored_vertex(
                    pos2(
                        rect.left() + rect.width() * u,
                        rect.top() + rect.height() * v,
                    ),
                    color,
                );
                if row != 0 && c != 0 {
                    let p = row * (NX + 1) + c;
                    mesh.add_triangle(p - NX - 2, p - NX - 1, p);
                    mesh.add_triangle(p - NX - 2, p, p - 1);
                }
            }
        }
        ui.painter_at(rect).add(mesh);
    }
}
