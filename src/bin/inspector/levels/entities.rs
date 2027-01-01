//! Mehrere Platzierungen verwenden dieselben BPC-Oberflächen. Die Ausdehnung
//! des Modells bleibt unverändert. Nur der Fußpunkt und die Drehung ändern sich.
use super::{
    super::model_view::{Terrain, Transform},
    source::Source,
    world::World,
};
use skysaga_inspector::{bpc_appearance::Textures, bpc_mesh::ModelPart};
use std::collections::BTreeMap;

fn foot(parts: &[ModelPart]) -> Option<[f32; 3]> {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for part in parts.iter().filter(|p| !p.points) {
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

pub(super) struct Prop {
    pub parts: Vec<ModelPart>,
    poses: Vec<Transform>,
}

pub(super) fn load<'a>(
    world: &'a World,
    source: &Source,
    textures: &mut Textures,
) -> BTreeMap<&'a str, Prop> {
    let mut groups = BTreeMap::<&str, Vec<Transform>>::new();
    groups.entry("CrumbleVoxel").or_default();
    for p in &world.props {
        groups
            .entry(&p.name)
            .or_default()
            .push(Transform::new(p.at, p.yaw, false));
    }
    groups
        .into_iter()
        .filter_map(|(name, poses)| {
            let (model, _) = source.index.template(name)?;
            let data = model.data.as_ref()?;
            let parts = source
                .loader
                .static_parts(data, &source.slots(name), textures)?;
            Some((name, Prop { parts, poses }))
        })
        .collect()
}

pub(super) fn place(
    target: &mut Vec<ModelPart>,
    terrain: &mut Terrain,
    props: BTreeMap<&str, Prop>,
) -> usize {
    let mut used = 0;
    for Prop { parts, poses } in props.into_values() {
        let Some(foot) = foot(&parts) else { continue };
        if poses.is_empty() {
            continue;
        }
        let before = target.len();
        for mut piece in parts {
            if piece.points {
                continue;
            }
            for p in &mut piece.mesh.positions {
                *p = std::array::from_fn(|i| p[i] - foot[i]);
            }
            terrain.placements.insert(target.len(), poses.clone());
            target.push(piece);
        }
        if target.len() > before {
            used += poses.len();
        }
    }
    used
}
