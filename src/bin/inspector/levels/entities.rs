//! Mehrere Platzierungen verwenden dieselben BPC-Oberflächen. Die Ausdehnung
//! des Modells bleibt unverändert. Nur der Fußpunkt und die Drehung ändern sich.
use super::{
    super::model_view::{Terrain, Transform},
    source::Source,
    world::{Placement, World},
};
use skysaga_inspector::bpc_mesh::Model;
use std::collections::BTreeMap;

fn foot(m: &Model) -> Option<[f32; 3]> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for part in m.parts.iter().filter(|p| !p.points) {
        for &idx in &part.mesh.indices {
            let v = part.mesh.positions.get(idx as usize)?;
            for i in 0..3 {
                if !v[i].is_finite() || v[i].abs() > 8192. {
                    return None;
                }
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
    }

    let foot = [(lo[0] + hi[0]) * 0.5, lo[1], (lo[2] + hi[2]) * 0.5];
    foot.iter().all(|v| v.is_finite()).then_some(foot)
}

pub(super) fn rotate([x, y, z]: [f32; 3], (sin, cos): (f32, f32)) -> [f32; 3] {
    [cos * x + sin * z, y, cos * z - sin * x]
}

pub fn place(target: &mut Model, terrain: &mut Terrain, w: &World, source: &Source) -> usize {
    let mut requests = BTreeMap::<&str, Vec<&Placement>>::new();
    for p in &w.props {
        requests.entry(&p.name).or_default().push(p)
    }
    let mut used = 0;
    let mut remaining = 1_500_000;
    let mut bytes = 128 * 1024 * 1024;
    for (name, instances) in requests {
        let Some(m) = source.templates.get(name) else {
            continue;
        };
        let Some(mut prop) = source.model(m.id) else {
            continue;
        };
        let n = prop.parts.len();
        source
            .palette
            .apply(source, &mut prop, [(name, &source.models[&m.id], 0..n)]);
        let Some(foot) = foot(&prop) else {
            continue;
        };
        let textures = prop.textures.iter().map(|t| t.rgba.len()).sum::<usize>();
        if textures == 0 || textures > bytes {
            continue;
        }
        let offset = target.textures.len();
        let before = target.parts.len();
        let poses: Vec<_> = instances
            .iter()
            .map(|p| Transform::new(p.at, p.yaw, false))
            .collect();
        for mut piece in prop.parts {
            let mesh = &mut piece.mesh;
            let total = mesh.positions.len().saturating_mul(poses.len());
            if piece.points
                || total > remaining
                || mesh.indices.len().saturating_mul(poses.len()) > 1_500_000
            {
                continue;
            }
            piece.surfaces.retain_mut(|surface| {
                let Some(slot) = surface.texture.filter(|i| *i < prop.textures.len()) else {
                    return false;
                };
                if surface.count == 0
                    || surface.start.saturating_add(surface.count) > mesh.indices.len()
                {
                    return false;
                }
                surface.texture = Some(slot + offset);
                surface.maps = surface.maps.map(|maps| maps.map(|v| v + offset));
                if let Some(face) = &mut surface.face {
                    face.eye = face.eye.map(|channels| channels.map(|v| v + offset));
                    face.environment = face.environment.map(|v| v + offset);
                }
                true
            });
            if piece.surfaces.is_empty() {
                continue;
            }
            for p in &mut mesh.positions {
                *p = std::array::from_fn(|i| p[i] - foot[i]);
            }
            piece.texture = piece.surfaces[0].texture;
            remaining -= total;
            terrain.placements.insert(target.parts.len(), poses.clone());
            target.parts.push(piece);
        }
        if target.parts.len() == before {
            continue;
        }
        target.textures.extend(prop.textures);
        bytes -= textures;
        used += instances.len();
    }
    used
}
