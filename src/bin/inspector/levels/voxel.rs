//! Sechs Seiten des BPC-Actors CrumbleVoxel. Die Dreiecke stammen aus dem
//! Indexpuffer. Benachbarte Zellen teilen sich die gemittelten Eckpositionen,
//! damit die leicht unregelmäßige Silhouette des Einzelmodells keine Spalten reißt.
use super::{
    voxel_atlas::Tiles,
    world::{Block, World},
};
use skysaga_inspector::bpc_mesh::MeshData;

type Point = [i32; 3];

#[derive(Clone, Copy, Default)]
pub(super) struct SurfaceTile {
    pub slot: usize,
    pub span: f32,
}

struct Face {
    axis: usize,
    sign: i32,
    vertices: [Point; 4],
    indices: [u32; 6],
}

#[derive(Default)]
pub(super) struct Batch {
    pub mesh: MeshData,
    pub tiles: Vec<[u8; 4]>,
}

// Tangente und zweite Texturrichtung pro Blockseite. Auch einander
// gegenüberliegende Wände müssen von außen gleich orientiert sein.
fn axes(axis: usize, sign: i32) -> [Point; 2] {
    match axis {
        0 => [[0, 0, sign], [0, -1, 0]],
        1 => [[0, 0, 1], [sign, 0, 0]],
        _ => [[-sign, 0, 0], [0, -1, 0]],
    }
}
fn project(p: Point, axis: Point) -> i32 {
    p[0] * axis[0] + p[1] * axis[1] + p[2] * axis[2]
}
fn neighbours(w: &World, at: Point, outer: Point, [u, v]: [Point; 2], tiles: &Tiles) -> [u8; 2] {
    let left = u.map(|x| -x);
    let above = v.map(|x| -x);
    let offsets = [
        above,
        u,
        v,
        left,
        add(left, above),
        add(u, above),
        add(u, v),
        add(left, v),
    ];
    let mut occlusion = 0;
    let mut rim = 0;
    for (i, d) in offsets.into_iter().enumerate() {
        if solid(w, add(outer, d)) {
            occlusion |= 1 << i
        }
        if !solid(w, add(at, d)) {
            rim |= 1 << i
        }
    }
    [tiles.get(occlusion), tiles.get(rim)]
}

pub struct Voxel {
    faces: Vec<Face>,
    offsets: [[f32; 3]; 8],
}

fn address([x, y, z]: Point) -> usize {
    (x + 2 * y + 4 * z) as usize
}
fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn solid(w: &World, [x, y, z]: Point) -> bool {
    w.get(x, y, z) != Block::Air
}

impl Voxel {
    pub fn from_mesh(mesh: &MeshData) -> Option<Self> {
        if mesh.positions.len() != 24 || mesh.indices.len() != 36 {
            return None;
        }
        let mut offsets = [None; 8];
        let mut corners = Vec::new();
        for p in mesh.positions.iter() {
            let at = [p[0] + 0.5, p[1], p[2] + 0.5];
            let corner = at.map(|q| q.round() as i32);
            let d: [f32; 3] = std::array::from_fn(|i| at[i] - corner[i] as f32);
            if corner.iter().any(|q| !(0..=1).contains(q))
                || d.iter().any(|v| !v.is_finite() || v.abs() > 0.03)
            {
                return None;
            }
            if offsets[address(corner)]
                .replace(d)
                .is_some_and(|old| old != d)
            {
                return None;
            }
            corners.push(corner);
        }
        let mut faces = Vec::<Face>::new();
        for group in mesh.indices.as_chunks::<6>().0 {
            let mut ids = Vec::new();
            let mut indices = [0u32; 6];
            for (i, &id) in group.iter().enumerate() {
                let v = *corners.get(id as usize)?;
                let k = ids.iter().position(|p| *p == v).unwrap_or_else(|| {
                    ids.push(v);
                    ids.len() - 1
                });
                indices[i] = k as u32;
            }
            let vertices: [Point; 4] = ids.try_into().ok()?;
            let axis = (0..3).find(|&k| vertices.iter().all(|v| v[k] == vertices[0][k]))?;
            let sign = 2 * vertices[0][axis] - 1;
            if faces.iter().any(|f| f.axis == axis && f.sign == sign) {
                return None;
            }
            for t in indices.as_chunks::<3>().0 {
                if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                    return None;
                }
            }
            let common: Vec<_> = indices[..3]
                .iter()
                .filter(|i| indices[3..].contains(i))
                .map(|&i| vertices[i as usize])
                .collect();
            let [a, b] = common.as_slice() else {
                return None;
            };
            if (0..3).filter(|&j| a[j] != b[j]).count() != 2 {
                return None;
            }
            faces.push(Face {
                axis,
                sign,
                vertices,
                indices,
            });
        }
        Some(Self {
            faces,
            offsets: offsets.map(Option::unwrap),
        })
    }
    fn weld(&self, w: &World, at: Point) -> [f32; 3] {
        let mut sum = [0.; 3];
        let mut count = 0.;
        for (i, d) in self.offsets.iter().enumerate() {
            let cell = std::array::from_fn(|k| at[k] - ((i >> k) & 1) as i32);
            if solid(w, cell) {
                for k in 0..3 {
                    sum[k] += d[k]
                }
                count += 1.;
            }
        }
        std::array::from_fn(|i| at[i] as f32 + sum[i] / count)
    }
    pub fn append(
        &self,
        w: &World,
        at: Point,
        slots: [SurfaceTile; 3],
        out: &mut [Batch],
        tiles: Option<&Tiles>,
    ) {
        for f in &self.faces {
            let mut neighbor = at;
            neighbor[f.axis] += f.sign;
            if solid(w, neighbor) || neighbor[1] < 0 {
                continue;
            }
            let side = match (f.axis, f.sign) {
                (1, 1) => 0,
                (1, _) => 2,
                _ => 1,
            };
            let basis = axes(f.axis, f.sign);
            let SurfaceTile { slot, span } = slots[side];
            let batch = &mut out[slot];
            let mesh = &mut batch.mesh;
            let base = mesh.positions.len() as u32;
            let tile = tiles.map(|t| neighbours(w, at, neighbor, basis, t));
            for local in f.vertices {
                let p = add(at, local);
                let mut normal = [0.; 3];
                normal[f.axis] = f.sign as f32;
                mesh.positions.push(self.weld(w, p));
                mesh.normals.push(normal);
                mesh.uvs
                    .push(basis.map(|axis| project(p, axis) as f32 / span));
                if let Some([ambient, edge]) = tile {
                    let [u, v] =
                        basis.map(|axis| u8::from(project(local.map(|v| 2 * v - 1), axis) > 0));
                    batch.tiles.push([ambient, edge, u, v]);
                }
            }
            mesh.indices.extend(f.indices.map(|i| base + i));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn texture_vectors_match_the_tangent_frame_on_all_six_sides() {
        for axis in 0..3 {
            for sign in [-1, 1] {
                let [u, v] = axes(axis, sign);
                let mut n = [0; 3];
                n[axis] = sign;
                assert_eq!([project(u, u), project(v, v), project(u, v)], [1, 1, 0]);
                let cross = std::array::from_fn(|i| {
                    u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3]
                });
                assert_eq!(cross, n);
                if axis != 1 {
                    assert_eq!(v, [0, -1, 0]);
                }
            }
        }
    }

    #[test]
    fn only_a_complete_closed_voxel_can_be_tiled() {
        let mut m = MeshData::default();
        for i in 0..3 {
            for d in [0., 1.] {
                let base = m.positions.len() as u32;
                for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
                    let mut p = [0.; 3];
                    p[i] = d;
                    p[(i + 1) % 3] = u;
                    p[(i + 2) % 3] = v;
                    m.positions.push([p[0] - 0.5, p[1], p[2] - 0.5]);
                }
                m.indices.extend([0, 2, 1, 1, 2, 3].map(|j| j + base));
            }
        }
        assert!(Voxel::from_mesh(&m).is_some());
        m.indices[3] = 0;
        assert!(Voxel::from_mesh(&m).is_none());
        m.indices[3] = 1;
        m.positions[0][0] = f32::NAN;
        assert!(Voxel::from_mesh(&m).is_none());
        m.indices.clear();
        assert!(Voxel::from_mesh(&m).is_none());
    }
}
