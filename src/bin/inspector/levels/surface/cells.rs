use super::{V, cross, dot, sub, unit};
use std::collections::{BTreeMap, HashMap};

struct Cell {
    ids: [usize; 4],
    center: V,
    radius2: f64,
}

impl Cell {
    fn new(points: &[V], mut ids: [usize; 4]) -> Option<Self> {
        let [a, b, c, d] = ids.map(|i| points[i]);
        let [u, v, w] = [b, c, d].map(|p| sub(p, a));
        let [x, y, z] = [cross(v, w), cross(w, u), cross(u, v)];
        let volume = dot(u, x);
        if volume.abs() < 1e-15 {
            return None;
        }
        if volume < 0. {
            ids.swap(1, 2);
        }
        let delta = std::array::from_fn(|i| {
            (x[i] * dot(u, u) + y[i] * dot(v, v) + z[i] * dot(w, w)) / (2. * volume)
        });
        let center = std::array::from_fn(|i| a[i] + delta[i]);
        Some(Self {
            ids,
            center,
            radius2: dot(delta, delta),
        })
    }
    fn contains(&self, p: V) -> bool {
        let d = sub(p, self.center);
        dot(d, d) <= self.radius2 * (1. + 1e-12) + 1e-15
    }
    fn faces(&self) -> [[usize; 3]; 4] {
        let [a, b, c, d] = self.ids;
        [[a, c, b], [a, b, d], [a, d, c], [b, c, d]]
    }
    fn inside(&self, points: &[V], normals: &[V]) -> bool {
        if self.ids.iter().any(|&i| i >= normals.len()) {
            return false;
        }
        let mut sign = 0.;
        for &i in &self.ids {
            let d = sub(self.center, points[i]);
            sign += dot(normals[i], d);
        }
        sign < 0.
    }
}

fn toggle(map: &mut BTreeMap<[usize; 3], [usize; 3]>, face: [usize; 3]) {
    let mut key = face;
    key.sort_unstable();
    if map.remove(&key).is_none() {
        map.insert(key, face);
    }
}

pub(super) fn boundary(
    points: &mut Vec<V>,
    normals: &[V],
    cost: impl Fn([usize; 3], V) -> f64,
) -> Option<Vec<[usize; 3]>> {
    let n = points.len();
    // Diese vier Punkte werden nur während der Suche nach Nachbarn benutzt.
    points.extend([
        [32., 32., 32.],
        [32., -32., -32.],
        [-32., 32., -32.],
        [-32., -32., 32.],
    ]);
    let mut cells = vec![Cell::new(points, [n, n + 1, n + 2, n + 3])?];
    for i in 0..n {
        let mut rim = BTreeMap::new();
        cells.retain(|c| {
            if !c.contains(points[i]) {
                return true;
            }
            for face in c.faces() {
                toggle(&mut rim, face)
            }
            false
        });
        if rim.is_empty() || cells.len() + rim.len() > n * 24 {
            return None;
        }
        for [a, b, c] in rim.into_values() {
            if let Some(cell) = Cell::new(points, [a, b, c, i]) {
                cells.push(cell);
            }
        }
    }
    let mut faces = BTreeMap::new();
    for cell in &cells {
        if cell.inside(points, normals) {
            for face in cell.faces() {
                toggle(&mut faces, face)
            }
        }
    }
    points.truncate(n);
    if faces.is_empty() || faces.len() > n * 5 {
        return None;
    }
    refine(&cells, points, normals, faces, cost)
}

type Face = [usize; 3];

fn sorted(mut f: Face) -> Face {
    f.sort_unstable();
    f
}
fn edges([a, b, c]: Face) -> [(usize, usize); 3] {
    [(a, b), (b, c), (c, a)].map(|(x, y)| (x.min(y), x.max(y)))
}

// Die Lage des Umkugelmittelpunkts allein ist bei schmalen Fasen
// mehrdeutig. Dann kann eine Kante von vier statt zwei Dreiecken
// benutzt werden. Die Nachbarzellen gemeinsam anhand ihrer Grenzflächen
// bewerten, ohne Punkte zu entfernen oder den Rand zu öffnen.
fn refine(
    cells: &[Cell],
    points: &[V],
    normals: &[V],
    mut faces: BTreeMap<Face, Face>,
    cost: impl Fn(Face, V) -> f64,
) -> Option<Vec<Face>> {
    let n = normals.len();
    let mut degree = vec![0i32; n];
    let mut incidence = HashMap::<_, i32>::new();
    for &f in faces.values() {
        for v in f {
            degree[v] += 1;
        }
        for e in edges(f) {
            *incidence.entry(e).or_default() += 1;
        }
    }
    let mut scores = HashMap::new();
    let mut inside: Vec<_> = cells.iter().map(|c| c.inside(points, normals)).collect();
    for _ in 0..14 {
        let mut changed = false;
        for (cell, inner) in cells.iter().zip(&mut inside) {
            if cell.ids.iter().any(|&v| v >= n) {
                continue;
            }
            let sides = cell
                .faces()
                .map(|[a, b, c]| if *inner { [a, c, b] } else { [a, b, c] });
            let current = sides.map(|s| faces.get(&sorted(s)).copied());
            if current.iter().all(Option::is_none) {
                continue;
            }
            let mut delta = 0.;
            let mut uses = [0; 4];
            let mut counts = BTreeMap::new();
            for (tri, old) in sides.into_iter().zip(current) {
                let sign = if old.is_some() { -1 } else { 1 };
                let f = old.unwrap_or(tri);
                let score = *scores.entry(f).or_insert_with(|| {
                    let [p, q, r] = f.map(|v| points[v]);
                    let Some(n) = unit(cross(sub(q, p), sub(r, p))) else {
                        return f64::INFINITY;
                    };
                    cost(f, n)
                });
                delta += sign as f64 * score;
                for (j, id) in cell.ids.iter().enumerate() {
                    if f.contains(id) {
                        uses[j] += sign
                    }
                }
                for e in edges(f) {
                    *counts.entry(e).or_insert(0) += sign;
                }
            }
            if (0..4).any(|j| degree[cell.ids[j]] + uses[j] < 3) {
                continue;
            }
            for (edge, &diff) in &counts {
                let old = incidence.get(edge).copied().unwrap_or(0);
                delta += 20. * ((old + diff - 2).max(0) - (old - 2).max(0)) as f64;
            }
            if delta < -1e-4 {
                for f in sides {
                    toggle(&mut faces, f)
                }
                for (id, d) in cell.ids.into_iter().zip(uses) {
                    degree[id] += d
                }
                for (e, d) in counts {
                    *incidence.entry(e).or_default() += d
                }
                *inner = !*inner;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Some(faces.into_values().collect())
}
