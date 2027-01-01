//! Skinning für die direkten Actor-Netze in Build 36731.
//! Die Gelenkpalette gilt jeweils für einen Teil des Indexpuffers.
//! Positionen und Normalen bleiben in der Ruhepose erhalten.

use crate::{
    bpc_crc::crc32,
    bpc_mesh::{FormatEntry, TYPE_FLOAT, USAGE_POSITION, VertexBuffer, attribute},
    bpc_tracks::{IDENTITY, Transform, compose, tracks},
};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Skin {
    joints: Vec<Joint>,
    vertices: Vec<Vertex>,
    has_normals: bool,
}

#[derive(Clone, Debug)]
struct Joint {
    node: usize,
    inverse: Transform,
}

#[derive(Clone, Debug)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    weights: [f32; 3],
    joints: [u16; 3],
}

fn short(data: &[u8], at: usize) -> usize {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap()) as usize
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn pointer(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(
        data.get(at..)?.get(..8)?.try_into().ok()?,
    ))
    .ok()
}

// Gelenknummern sind nur im jeweiligen Actor gültig. Namensschlüssel und
// Klartext sichern die Zuordnung auch bei abweichender Reihenfolge ab.
struct Node<'a> {
    offset: usize,
    name: &'a [u8],
    key: u32,
}

fn skeleton(actor: &[u8]) -> Option<Vec<Node<'_>>> {
    let header = actor.get(..240)?;
    let count = short(header, 210);
    if header[17] != 1 || word(header, 20) as usize != actor.len() || !(1..=256).contains(&count) {
        return None;
    }
    let mut result = Vec::with_capacity(count);
    let mut pending = vec![pointer(header, 32)?];
    let mut seen = std::collections::HashSet::new();
    while let Some(at) = pending.pop() {
        if at == 0 || !seen.insert(at) {
            continue;
        }
        let node = actor.get(at..)?.get(..320)?;
        if at < 240 || word(node, 40) != 1 || result.len() >= count {
            return None;
        }
        let index = word(node, 308) as usize;
        let key = word(node, 312);
        let text = actor.get(pointer(node, 272)?..)?;
        let name = &text[..text.iter().take(256).position(|&b| b == 0)?];
        if index >= count || name.is_empty() || crc32(&name.to_ascii_lowercase(), 0) != key {
            return None;
        }
        result.push((
            index,
            Node {
                offset: at,
                name,
                key,
            },
        ));
        pending.extend([pointer(node, 224)?, pointer(node, 216)?]);
    }
    result.sort_unstable_by_key(|(index, _)| *index);
    if result.len() != count || result.iter().enumerate().any(|(i, n)| i != n.0) {
        return None;
    }
    Some(result.into_iter().map(|(_, node)| node).collect())
}

fn inverse_bind(actor: &[u8], node: &Node<'_>) -> Option<Transform> {
    let data = actor.get(node.offset..)?.get(136..200)?;
    // Die vier Spalten enthalten jeweils vier f32. Letzte Zeile (0, 0, 0, 1).
    let value = |i| f32::from_bits(word(data, i * 4));
    if [value(3), value(7), value(11), value(15)] != [0., 0., 0., 1.] {
        return None;
    }
    let matrix: Transform = std::array::from_fn(|i| std::array::from_fn(|j| value(j * 4 + i)));
    matrix
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(matrix)
}

/// Gelenknummern und Bytepositionen sind nur im jeweiligen Actor gültig.
pub(crate) fn joint(data: &[u8], name: &str) -> Option<usize> {
    let mut found = skeleton(data)?
        .into_iter()
        .filter(|node| node.name.eq_ignore_ascii_case(name.as_bytes()));
    let node = found.next()?;
    found.next().is_none().then_some(node.offset)
}

pub(crate) fn inverse([a, b, c]: Transform) -> Option<Transform> {
    let cross = |x: [f32; 4], y: [f32; 4]| {
        [
            x[1] * y[2] - x[2] * y[1],
            x[2] * y[0] - x[0] * y[2],
            x[0] * y[1] - x[1] * y[0],
        ]
    };
    let cofactor = [cross(b, c), cross(c, a), cross(a, b)];
    let det = (0..3).map(|i| a[i] * cofactor[0][i]).sum::<f32>();
    if !det.is_finite() || det.abs() < 1e-10 {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let [x, y, z] = cofactor.map(|row| row[i] / det);
        [x, y, z, -(x * a[3] + y * b[3] + z * c[3])]
    }))
}

/// Bindepose des Basismodells. Ein ungewichtetes Gelenk hat häufig nur
/// die Einheitsmatrix. Dann gilt seine lokale Grundhaltung relativ zum Elternteil.
pub(crate) fn rest_world(actor: &[u8]) -> Option<HashMap<usize, Transform>> {
    let nodes = skeleton(actor)?;
    let initial = tracks(actor, 0);
    let mut world = HashMap::with_capacity(nodes.len());
    for node in nodes {
        let parent = pointer(actor, node.offset + 208)?;
        let base = if parent == 0 {
            IDENTITY
        } else {
            *world.get(&parent)?
        };
        let bind = inverse_bind(actor, &node)?;
        let matrix = if bind == IDENTITY
            && let Some(clip) = &initial
        {
            compose(base, clip.sample(node.offset, clip.start as f32)?)
        } else {
            inverse(bind)?
        };
        if !matrix.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        world.insert(node.offset, matrix);
    }
    Some(world)
}

impl Skin {
    /// Bindet den Hauptpass in LOD 0 an die Gelenke des gewählten Animationssets.
    /// Bei Zubehör liefert dessen eigener Actor die Palette und inversen Bindematrizen.
    pub fn with_indices(
        actor: &[u8],
        animation: &[u8],
        vertices: &VertexBuffer,
        format: &[FormatEntry],
        indices: &[u32],
        // Die Ruhepose enthält auch die geprüften Normalen des Vorpasses.
        normals: &[[f32; 3]],
    ) -> Option<Self> {
        let count = vertices.count as usize;
        let stride = vertices.stride as usize;
        if !(3..=65535).contains(&count)
            || (!normals.is_empty() && normals.len() != count)
            || stride < 24
            || count.checked_mul(stride)? != vertices.data.len()
        {
            return None;
        }
        let attr = |usage| format.iter().find(|e| e.stream == 0 && e.usage == usage);
        let position = attr(USAGE_POSITION)?;
        let weights = attr(10)?;
        let palette_ids = attr(11)?;
        if [weights, palette_ids]
            .iter()
            .any(|e| e.kind != TYPE_FLOAT || e.dimension != 3)
        {
            return None;
        }

        let model = skeleton(actor)?;
        let mut targets = HashMap::new();
        for joint in skeleton(animation)? {
            if targets.insert(joint.key, joint).is_some() {
                return None;
            }
        }
        let table = pointer(actor, 24)?;
        let record = pointer(actor, table)?;
        let mesh = actor.get(record..)?.get(..152)?;
        let palettes = word(mesh, 72) as usize;
        if table < 240
            || record < 240
            || !(1..=256).contains(&palettes)
            || word(mesh, 60) as usize != indices.len()
        {
            return None;
        }
        let start = pointer(mesh, 32)?;
        if start < 240 {
            return None;
        }
        let data = actor.get(start..)?.get(..palettes * 76)?;
        let mut owners = vec![(0, 0); count];
        let mut joints = Vec::new();
        let mut cursor = 0;
        for palette in data.as_chunks::<76>().0 {
            let len = short(palette, 4);
            let start = word(palette, 68) as usize;
            let size = short(palette, 74);
            if !(1..=60).contains(&len)
                || start != cursor
                || size == 0
                || size != short(palette, 6) * 3
            {
                return None;
            }
            cursor = start.checked_add(size)?;
            for &index in indices.get(start..cursor)? {
                let owner = owners.get_mut(index as usize)?;
                if owner.1 != 0 && owner.0 != joints.len() {
                    return None;
                }
                *owner = (joints.len(), len);
            }
            for &index in &palette[8..8 + len] {
                let bone = model.get(index as usize)?;
                let target = targets.get(&bone.key)?;
                if !bone.name.eq_ignore_ascii_case(target.name) {
                    return None;
                }
                joints.push(Joint {
                    node: target.offset,
                    inverse: inverse_bind(actor, bone)?,
                });
            }
        }
        if cursor != indices.len() {
            return None;
        }

        let mut rest = Vec::with_capacity(count);
        for (raw, (base, len)) in vertices.data.chunks_exact(stride).zip(owners) {
            let xyz = |entry| {
                Some([
                    attribute(entry, raw, 0)?,
                    attribute(entry, raw, 1)?,
                    attribute(entry, raw, 2)?,
                ])
            };
            let w = xyz(weights)?;
            let sum = w.iter().sum::<f32>();
            if w.iter().any(|v| !(0.0..=1.0).contains(v)) || (sum - 1.).abs() > 0.001 {
                return None;
            }
            let mut ids = [0; 3];
            for (dst, row) in ids.iter_mut().zip(xyz(palette_ids)?) {
                // Die Shader lesen drei Matrixzeilen je Gelenk.
                if row < 0. || row % 3. != 0. || row >= (len * 3) as f32 {
                    return None;
                }
                *dst = (base + row as usize / 3) as u16;
            }
            rest.push(Vertex {
                position: xyz(position)?,
                normal: normals.get(rest.len()).copied().unwrap_or_default(),
                weights: w.map(|v| v / sum),
                joints: ids,
            });
        }
        Some(Self {
            joints,
            vertices: rest,
            has_normals: !normals.is_empty(),
        })
    }

    pub(crate) fn nodes(&self) -> impl Iterator<Item = usize> + '_ {
        self.joints.iter().map(|j| j.node)
    }

    /// Eine gemeinsame Weltpose kann mehrere separat gewichtete Netze bewegen.
    pub(crate) fn deform(
        &self,
        world: &HashMap<usize, Transform>,
        positions: &mut [[f32; 3]],
        normals: &mut [[f32; 3]],
    ) -> Option<()> {
        if positions.len() != self.vertices.len()
            || (!normals.is_empty() && (!self.has_normals || normals.len() != positions.len()))
        {
            return None;
        }
        let mut matrices = Vec::with_capacity(self.joints.len());
        for bone in &self.joints {
            let m = compose(*world.get(&bone.node)?, bone.inverse);
            if !m.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            matrices.push(m);
        }
        for (i, vertex) in self.vertices.iter().enumerate() {
            let mut p = [0.; 3];
            let mut n = [0.; 3];
            for (id, w) in vertex.joints.into_iter().zip(vertex.weights) {
                if w == 0. {
                    continue;
                }
                for (j, row) in matrices[id as usize].iter().enumerate() {
                    let dot = |v: [f32; 3]| row[0] * v[0] + row[1] * v[1] + row[2] * v[2];
                    p[j] += w * (dot(vertex.position) + row[3]);
                    n[j] += w * dot(vertex.normal);
                }
            }
            if !p.iter().chain(&n).all(|c| c.is_finite()) {
                return None;
            }
            positions[i] = p;
            if let Some(dst) = normals.get_mut(i) {
                let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                *dst = if length > 0. {
                    n.map(|v| v / length)
                } else {
                    [0.; 3]
                };
            }
        }
        Some(())
    }
}
