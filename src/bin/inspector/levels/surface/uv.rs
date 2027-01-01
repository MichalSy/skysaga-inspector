//! Zusammenhang und UV-Nähte eines Punktpuffers. Jedes Vorkommen eines
//! Orts behält seine eigenen Texturkoordinaten, Normalen und Tangenten.
use super::{V, cross, dot, sub, unit};
use skysaga_inspector::bpc_mesh::MeshData;

struct Sample {
    p: V,
    normal: V,
    tangent: V,
    bitangent: V,
    uv: [f64; 2],
    sign: f64,
}

impl Sample {
    fn new(m: &MeshData, i: usize, t: [f32; 4]) -> Option<Self> {
        let [x, y, z, sign] = t.map(f64::from);
        let normal = unit(m.normals[i].map(f64::from))?;
        let tangent = unit([x, y, z])?;
        if sign.abs() != 1. || dot(normal, tangent).abs() > 0.1 {
            return None;
        }
        Some(Self {
            p: m.positions[i].map(f64::from),
            normal,
            tangent,
            bitangent: cross(normal, tangent).map(|x| -sign * x),
            uv: m.uvs[i].map(f64::from),
            sign,
        })
    }

    fn direction(&self, d: V, du: f64, dv: f64) -> f64 {
        du * dot(d, self.tangent) + dv * dot(d, self.bitangent)
    }
}

struct Edge {
    density: f64,
    align: [f64; 2],
    cosine: f64,
}
impl Edge {
    fn new(a: &Sample, b: &Sample) -> Self {
        let d = sub(b.p, a.p);
        let [u, v] = [b.uv[0] - a.uv[0], b.uv[1] - a.uv[1]];
        let size = u.hypot(v);
        let len = dot(d, d).sqrt();
        let k = 1. / (size * len).max(1e-14);
        Self {
            density: size / len.max(1e-12),
            align: [a.direction(d, u, v) * k, b.direction(d, u, v) * k],
            cosine: dot(a.normal, b.normal),
        }
    }
}

pub(super) struct Charts {
    data: Vec<Sample>,
    density: f64,
}

impl Charts {
    pub fn new(m: &MeshData, tangents: &[[f32; 4]]) -> Option<Self> {
        if tangents.len() != m.positions.len() {
            return None;
        }
        let data = tangents
            .iter()
            .enumerate()
            .map(|(i, &t)| Sample::new(m, i, t))
            .collect::<Option<Vec<_>>>()?;
        // Typischen UV-Maßstab pro Puffer aus kurzen, gleichgerichteten
        // Nachbarschaften bestimmen. Eine feste Dichte pro Baumteil wäre falsch.
        let mut scales = Vec::new();
        for (i, a) in data.iter().enumerate() {
            for b in data.iter().skip(i + 1).take(14) {
                let e = Edge::new(a, b);
                if e.align.iter().all(|&x| x > 0.55) && e.cosine > 0.15 {
                    scales.push(e.density)
                }
            }
        }
        let density = if scales.is_empty() {
            1.
        } else {
            let mid = scales.len() / 2;
            *scales.select_nth_unstable_by(mid, f64::total_cmp).1
        };
        Some(Self { data, density })
    }

    // Getrennte Körper können sich im Raum überlappen. Im Puffer folgen
    // zusammenhängende Flächen meist kurz aufeinander. Nur trennen, wenn
    // die Normalen jeder Gruppe in alle sechs Richtungen weisen.
    pub fn groups(&self, vertex: &[usize], normals: &[V]) -> Vec<Vec<usize>> {
        let mut parents: Vec<_> = (0..normals.len()).collect();
        fn root(tree: &mut [usize], mut i: usize) -> usize {
            while tree[i] != i {
                tree[i] = tree[tree[i]];
                i = tree[i]
            }
            i
        }
        for step in 1..=64.min(vertex.len() - 1) {
            for i in 0..vertex.len() - step {
                let j = i + step;
                let x = root(&mut parents, vertex[i]);
                let y = root(&mut parents, vertex[j]);
                if x == y {
                    continue;
                }
                let (a, b) = (&self.data[i], &self.data[j]);
                let e = Edge::new(a, b);
                if a.sign == b.sign
                    && e.cosine > -0.065
                    && e.align[0].min(e.align[1]) > 0.56
                    && e.align[0] + e.align[1] > 1.45
                    && (0.37..2.45).contains(&(e.density / self.density))
                {
                    parents[y] = x;
                }
            }
            if step < 9 || step % 3 != 0 {
                continue;
            }
            let mut pieces = std::collections::BTreeMap::<usize, Vec<usize>>::new();
            for i in 0..normals.len() {
                pieces.entry(root(&mut parents, i)).or_default().push(i)
            }
            if pieces.len() == 1 {
                break;
            }
            if pieces.values().all(|ids| {
                ids.len() >= 4
                    && (0..3).all(|axis| {
                        ids.iter().any(|&i| normals[i][axis] > 0.35)
                            && ids.iter().any(|&i| normals[i][axis] < -0.35)
                    })
            }) {
                return pieces.into_values().collect();
            }
        }
        vec![(0..normals.len()).collect()]
    }

    fn cost(&self, ids: [usize; 3], n: V) -> f64 {
        let [a, b, c] = ids.map(|i| &self.data[i]);
        let mut cost = 0.;
        let det =
            (b.uv[0] - a.uv[0]) * (c.uv[1] - a.uv[1]) - (c.uv[0] - a.uv[0]) * (b.uv[1] - a.uv[1]);
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        for (x, y) in [(a, b), (b, c), (c, a)] {
            let e = Edge::new(x, y);
            let quantized = x.uv == y.uv
                && dot(sub(x.p, y.p), sub(x.p, y.p)).sqrt() * self.density <= 2. / 1024.;
            let d = if quantized {
                0.
            } else {
                (e.density / self.density).clamp(0.02, 50.).ln()
            };
            low = low.min(d);
            high = high.max(d);
            cost += 0.35 * d * d
                + 1.8 * (1. - dot(x.normal, n)).powi(2)
                + 0.6 * ((1. - e.align[0]).powi(2) + (1. - e.align[1]).powi(2));
            if det * x.sign > 0. || (det == 0. && a.uv != b.uv && b.uv != c.uv && c.uv != a.uv) {
                cost += 0.8;
            }
        }
        cost + 1.5 * (high - low).powi(2)
    }

    pub fn choose(&self, corners: &[Vec<usize>], face: [usize; 3], n: V) -> ([u32; 3], f64) {
        let [a, b, c] = face.map(|i| &corners[i]);
        let mut best = ([0; 3], f64::INFINITY);
        for &i in a {
            for &j in b {
                for &k in c {
                    let ids = [i, j, k];
                    let cost = self.cost(ids, n);
                    if cost < best.1 {
                        best = (ids.map(|x| x as u32), cost)
                    }
                }
            }
        }
        best
    }
}
