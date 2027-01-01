//! Positions-, Normalen- und UV-Puffer aus dem Modellkatalog. Nur die
//! Dreiecksverbindungen und die Verteilung der Teile sind abgeleitet.
use super::{
    super::model_view::{Terrain, Transform},
    entities::rotate,
    mesh::part,
    source::{Source, id},
    surface,
    world::{World, hash},
};
use skysaga_inspector::{
    bpc_mesh::{MeshData, Model},
    bpc_texture::Texture,
};
use std::{
    collections::{BTreeMap, HashMap},
    f32::consts::FRAC_PI_2,
};

#[derive(Default)]
struct Piece {
    mesh: MeshData,
    arms: Vec<i32>,
    placements: BTreeMap<usize, Vec<Transform>>,
}
// Im Originalpuffer liegen sich überschneidende Teilkörper. Ihr
// gemeinsamer Kern entspricht dem um 180° gedrehten geraden Stamm.
// Die anderen Punkte des einfachen Abzweigs kommen bei Mehrfachgabeln
// je einmal pro Richtung vor, auf halbe Gleitkommazahlen gerundet.
struct Junction<'a> {
    stem: &'a Piece,
    simple: Option<&'a Piece>,
}
impl Junction<'_> {
    fn labels(&self, mesh: &MeshData) -> Option<Vec<u8>> {
        let trunk = |&[x, y, z]: &[f32; 3]| self.stem.mesh.positions.contains(&[-x, y, -z]);
        let mut branches = Vec::new();
        if let Some(simple) = self.simple {
            for &p in simple.mesh.positions.iter().filter(|v| !trunk(v)) {
                let [mut x, y, mut z] = p;
                for tag in 1..=4 {
                    branches.push(([x, y, z], tag));
                    (x, z) = (z, -x);
                }
            }
        }
        let mut labels = Vec::new();
        for p in &mesh.positions {
            if trunk(p) {
                labels.push(0);
            } else if self.simple.is_none() {
                labels.push(1);
            } else {
                let (_, tag) = branches
                    .iter()
                    .find(|(q, _)| (0..3).all(|k| (p[k] - q[k]).abs() <= 0.0005))?;
                labels.push(*tag);
            }
        }
        (labels.contains(&0) && labels.contains(&1)).then_some(labels)
    }
}

impl Piece {
    fn load(s: &Source, key: &str, junction: Option<Junction<'_>>) -> Option<Self> {
        let mut m = s.model(id(key))?;
        let mut p = m.parts.pop()?;
        if !m.parts.is_empty()
            || p.mesh.uvs.len() != p.mesh.positions.len()
            || p.mesh.normals.len() != p.mesh.positions.len()
        {
            return None;
        }
        let labels = match junction {
            Some(info) => Some(info.labels(&p.mesh)?),
            None => None,
        };
        if p.points {
            surface::connect(&mut p.mesh, p.point_tangents.as_deref()?, labels.as_deref())?;
        }
        let directions = (1..=4)
            .filter(|tag| labels.as_ref().is_some_and(|classes| classes.contains(tag)))
            .map(|tag| i32::from(tag - 1))
            .collect();
        Some(Self {
            mesh: p.mesh,
            arms: directions,
            ..Default::default()
        })
    }
    // Der Stammfuß trägt fünf getrennte Pflanzen mit denselben UV-Inseln.
    // Die Rinde hat eigene, einmalige UVs. Die Materialwahl trifft nur
    // ganze Dreiecke und ändert keinen einzigen Texturwert der Rinde.
    fn split_base(self) -> Option<(Self, Self)> {
        let mut usage = HashMap::<_, usize>::new();
        for uv in &self.mesh.uvs {
            *usage.entry(uv.map(f32::to_bits)).or_default() += 1;
        }
        let mut meshes = [MeshData::default(), MeshData::default()];
        let mut local = vec![];
        for (i, &uv) in self.mesh.uvs.iter().enumerate() {
            let slot = match usage[&uv.map(f32::to_bits)] {
                1 => 0,
                5 => 1,
                _ => return None,
            };
            let m = &mut meshes[slot];
            local.push((slot, m.positions.len() as u32));
            m.positions.push(self.mesh.positions[i]);
            m.normals.push(self.mesh.normals[i]);
            m.uvs.push(uv);
        }
        for tri in self.mesh.indices.as_chunks::<3>().0 {
            let slot = local[tri[0] as usize].0;
            for &v in tri {
                let (material, i) = local[v as usize];
                if material != slot {
                    return None;
                }
                meshes[slot].indices.push(i);
            }
        }
        let [bark, plants] = meshes;
        (bark.has_surface() && plants.has_surface()).then_some((
            Self {
                mesh: bark,
                ..Default::default()
            },
            Self {
                mesh: plants,
                ..Default::default()
            },
        ))
    }
    fn put(&mut self, slot: usize, at: [f32; 3], quarter: i32, horizontal: bool) {
        let transform = Transform::new(at, quarter as f32 * FRAC_PI_2, horizontal);
        self.placements.entry(slot).or_default().push(transform);
    }
}

struct Forest {
    bark: Piece,
    plants: Piece,
    lower: Piece,
    stem: Piece,
    forks: [Piece; 4],
    cross: Piece,
    branch: Piece,
    tip: Piece,
    top: Piece,
    leaves: Piece,
    side: Piece,
    end: Piece,
    crown: Piece,
}
impl Forest {
    fn pieces(&mut self) -> [&mut Piece; 16] {
        let [a, b, c, d] = &mut self.forks;
        [
            &mut self.bark,
            &mut self.plants,
            &mut self.lower,
            &mut self.stem,
            a,
            b,
            c,
            d,
            &mut self.cross,
            &mut self.branch,
            &mut self.tip,
            &mut self.top,
            &mut self.leaves,
            &mut self.side,
            &mut self.end,
            &mut self.crown,
        ]
    }
    fn load(s: &Source) -> Option<Self> {
        let read = |name| Piece::load(s, name, None);
        let (bark, plants) = read("o_tree_base_A")?.split_base()?;
        let stem = read("o_tree_mid_Str")?;
        let fork = Piece::load(
            s,
            "o_tree_mid_jct_B_ver_1x",
            Some(Junction {
                stem: &stem,
                simple: None,
            }),
        )?;
        let junction = |name| {
            Piece::load(
                s,
                name,
                Some(Junction {
                    stem: &stem,
                    simple: Some(&fork),
                }),
            )
        };
        let line = junction("o_tree_mid_jct_B_ver_2x_A")?;
        let corner = junction("o_tree_mid_jct_B_ver_2x_B")?;
        let three = junction("o_tree_mid_jct_B_ver_3x")?;
        let cross = junction("o_tree_mid_jct_B_ver_4x")?;
        Some(Self {
            bark,
            plants,
            lower: read("o_tree_base_B")?,
            stem,
            forks: [fork, line, corner, three],
            cross,
            branch: read("o_tree_mid_bch_B_str")?,
            tip: read("o_tree_mid_bch_B_top")?,
            top: read("o_tree_top")?,
            leaves: read("o_tree_leaves_mid_A_A")?,
            side: read("o_tree_leaves_mid_A_B")?,
            end: read("o_tree_leaves_mid_bch_B_A")?,
            crown: read("o_tree_leaves_top_A")?,
        })
    }
}

fn atlas(s: &Source) -> Option<[Texture; 3]> {
    let source = s.named_texture(11, "t_tree_Forest_c")?;
    let leaves = |name| {
        let lut = s.palette.get(name)?;
        let mut tex = Texture {
            width: source.width,
            height: source.height,
            rgba: source.rgba.clone(),
        };
        for pixel in tex.rgba.as_chunks_mut::<4>().0 {
            lut.apply(pixel);
        }
        Some(tex)
    };
    let lime = leaves("Plant_Lime")?;
    let green = leaves("Plant_Green")?;
    Some([source, lime, green])
}

pub fn populate(model: &mut Model, terrain: &mut Terrain, w: &World, s: &Source) -> usize {
    let Some(mut forest) = Forest::load(s) else {
        return 0;
    };
    let slot = model.textures.len();
    let Some(textures) = atlas(s) else { return 0 };
    model.textures.extend(textures);
    for t in &w.trees {
        let center = |y: i32| [t.x as f32 + 0.5, (t.y + y) as f32 + 0.5, t.z as f32 + 0.5];
        let h = t.height;
        let seed = hash(t.x, t.z, 57);
        let turn = (seed % 4) as i32;
        let canopy = slot + 1 + usize::from((seed >> 8).is_multiple_of(4));
        // Die Anschlussflächen verjüngen sich von 15/16 auf 12/16 einer Zelle.
        // Beide Teile gehören übereinander an denselben Stamm.
        forest.bark.put(slot, center(0), turn, false);
        forest.plants.put(canopy, center(0), turn, false);
        forest.lower.put(slot, center(1), turn, false);
        for y in 2..h - 1 {
            let at = center(y);
            let roll = hash(t.x, y, seed);
            let angle = ((roll >> 16) % 4) as i32;
            // Die Krone sitzt über einem dichten Blattkranz. Weiter unten
            // wechseln Kränze und Gabelungen. Anzahl und Richtung der Äste
            // ergeben sich jeweils aus den Anschlüssen im Originalpuffer.
            if y < 3 || (y + 3 < h && (h - y) % 2 == 0 && roll.is_multiple_of(7)) {
                forest.stem.put(slot, at, turn, false);
                continue;
            }
            let ring = y == h - 2 || (h - y) % 2 == 1 || roll.is_multiple_of(5);
            let junction = if ring {
                forest.leaves.put(canopy, at, angle, false);
                &mut forest.cross
            } else {
                &mut forest.forks[((roll >> 8) % 4) as usize]
            };
            junction.put(slot, at, angle, false);
            for &j in &junction.arms {
                let dir = angle + j;
                if !ring {
                    forest.side.put(canopy, at, dir + 1, false);
                }
                let [dx, _, dz] = rotate([0., 0., -1.], (dir as f32 * FRAC_PI_2).sin_cos());
                let mut next = [at[0] + dx, at[1], at[2] + dz];
                let long = y < h * 2 / 3 && (!ring || (j + angle) % 2 == 0);
                if long {
                    forest.branch.put(slot, next, dir, true);
                    next[0] += dx;
                    next[2] += dz;
                }
                forest.tip.put(slot, next, dir, true);
                if long {
                    forest.end.put(canopy, next, dir + 1, false);
                }
            }
        }
        forest.top.put(slot, center(h - 1), turn, false);
        forest.crown.put(canopy, center(h - 1), turn, false);
    }
    for piece in forest.pieces() {
        for (texture, poses) in std::mem::take(&mut piece.placements) {
            terrain.placements.insert(model.parts.len(), poses);
            model.parts.push(part(piece.mesh.clone(), texture, false));
        }
    }
    w.trees.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(p: [f32; 3]) -> [u32; 3] {
        p.map(|x| if x == 0. { 0 } else { x.to_bits() })
    }
    fn check(piece: &Piece) {
        let m = &piece.mesh;
        assert!(m.has_surface());
        let mut edges = BTreeMap::new();
        let mut seen = std::collections::BTreeSet::new();
        for t in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| point(m.positions[i as usize]));
            for (p, q) in [(a, b), (b, c), (c, a)] {
                assert_ne!(p, q);
                seen.insert(p);
                *edges.entry((p, q)).or_insert(0_u32) += 1;
            }
        }
        // Auch an UV-Nähten braucht jede gerichtete Kante genau eine Gegenkante.
        for (&(a, b), &count) in &edges {
            assert_eq!(count, 1);
            assert_eq!(edges.get(&(b, a)), Some(&1));
        }
        assert!(m.positions.iter().all(|&p| seen.contains(&point(p))));
    }
    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_level_tree_surfaces_and_joints() {
        let source = super::super::source::original();
        let mut f = Forest::load(&source).unwrap();
        for piece in f.pieces() {
            eprintln!(
                "{} Punkte, {} Dreiecke",
                piece.mesh.positions.len(),
                piece.mesh.indices.len() / 3
            );
            check(piece)
        }
        let edge = |piece: &Piece, y: f32| {
            piece
                .mesh
                .positions
                .iter()
                .filter(|p| p[1] == y)
                .map(|p| p[0].abs().max(p[2].abs()))
                .fold(0., f32::max)
        };
        assert_eq!(edge(&f.bark, 0.5), edge(&f.lower, -0.5));
        assert_eq!(edge(&f.lower, 0.5), edge(&f.stem, -0.5));
        assert_eq!(edge(&f.stem, 0.5), edge(&f.top, -0.5));
        assert_eq!(f.plants.mesh.positions.len(), 5 * 152);
        assert_eq!(f.cross.mesh.positions.len(), 338 + 4 * 89);
        assert_eq!(f.forks[0].arms, [0]);
        assert_eq!(f.forks[1].arms, [0, 2]);
        assert_eq!(f.forks[2].arms, [0, 3]);
        assert_eq!(f.forks[3].arms, [0, 1, 2]);
        assert_eq!(f.cross.arms, [0, 1, 2, 3]);
    }
}
