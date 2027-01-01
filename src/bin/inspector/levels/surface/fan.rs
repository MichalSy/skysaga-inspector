//! Zusammenhang an UV-Nähten. Ein einzelner Diagonalentausch reicht bei
//! mehreren schmalen Fasen nicht aus. Deshalb wählen wir die Verbindungen
//! eines ganzen Nachbarrings unter Beibehaltung seiner Randkanten.
use super::Triangle;
use std::collections::{BTreeMap, BTreeSet};

type Index = [usize; 3];
type Edge = [usize; 2];
fn edge(a: usize, b: usize) -> Edge {
    [a.min(b), a.max(b)]
}

#[derive(Default, Clone)]
struct Patch {
    cost: f64,
    faces: Vec<Triangle>,
}

impl Patch {
    fn join(&mut self, l: &Patch, r: &Patch, t: Option<Triangle>) {
        let cost = l.cost + r.cost + t.map_or(0., |t| t.cost);
        if cost < self.cost {
            self.cost = cost;
            self.faces.clear();
            self.faces.extend(&l.faces);
            self.faces.extend(&r.faces);
            self.faces.extend(t);
        }
    }
}

fn best(
    center: Option<usize>,
    ring: &[usize],
    used: &BTreeSet<Edge>,
    limit: f64,
    triangle: &impl Fn(Index) -> Option<Triangle>,
) -> Option<Vec<Triangle>> {
    let n = ring.len();
    let mut rim = vec![Patch::default(); n * n];
    let mut fan = vec![Patch::default(); n * n];
    // rim(i,j) enthält den Abschnitt zwischen dem Rand und der Sehne i-j.
    // fan(i,j) schließt zusätzlich den Mittelpunkt ein. Nur neue Diagonalen
    // sind erlaubt, damit keine Kante eines Nachbarstücks doppelt entsteht.
    for d in 1..n {
        for a in 0..n {
            let b = (a + d) % n;
            let [u, v] = [ring[a], ring[b]];
            let mut section = Patch {
                cost: limit,
                faces: Vec::new(),
            };
            let mut sector = section.clone();
            if d == 1 {
                section.cost = 0.;
            } else if d == n - 1 || !used.contains(&edge(u, v)) {
                for step in 1..d {
                    let k = (a + step) % n;
                    let (l, r) = (&rim[a * n + k], &rim[k * n + b]);
                    if l.cost + r.cost < section.cost
                        && let Some(t) = triangle([u, ring[k], v])
                    {
                        section.join(l, r, Some(t))
                    }
                }
            }
            if d == n - 1 {
                if center.is_none() {
                    return (section.cost < limit).then_some(section.faces);
                }
                break;
            }
            if let Some(p) = center {
                if section.cost < limit
                    && let Some(t) = triangle([p, u, v])
                {
                    sector.join(&section, &Patch::default(), Some(t))
                }
                for step in 1..d {
                    let k = (a + step) % n;
                    sector.join(&fan[a * n + k], &fan[k * n + b], None)
                }
            }
            rim[a * n + b] = section;
            fan[a * n + b] = sector;
        }
    }
    let mut score = limit;
    let mut result = None;
    // Mindestens drei Speichen, sonst hätte der Mittelpunkt keine Umgebung.
    for a in 0..n - 2 {
        for b in a + 1..n - 1 {
            for c in b + 1..n {
                let arcs = [&fan[a * n + b], &fan[b * n + c], &fan[c * n + a]];
                let cost = arcs.iter().map(|p| p.cost).sum::<f64>();
                if cost < score {
                    score = cost;
                    result = Some(
                        arcs.into_iter()
                            .flat_map(|p| p.faces.iter().copied())
                            .collect(),
                    )
                }
            }
        }
    }
    result
}

pub(super) fn revise(tris: &mut Vec<Triangle>, triangle: impl Fn(Index) -> Option<Triangle>) {
    for _ in 0..16 {
        let mut around = BTreeMap::<usize, Vec<(usize, usize, usize)>>::new();
        let mut used = BTreeSet::new();
        let mut priority = BTreeMap::new();
        for (i, t) in tris.iter().enumerate() {
            let [a, b, c] = t.sites;
            for (p, q, r) in [(a, b, c), (b, c, a), (c, a, b)] {
                used.insert(edge(p, q));
                around.entry(p).or_default().push((q, r, i));
                if t.cost > 2. {
                    *priority.entry(p).or_insert(0.) += t.cost;
                }
            }
        }
        let mut order = priority.into_iter().collect::<Vec<_>>();
        order.sort_by(|x, y| y.1.total_cmp(&x.1));
        let mut changed = vec![false; tris.len()];
        let mut removed = BTreeSet::<usize>::new();
        for (center, _) in order {
            let links = &around[&center];
            if !(4..=16).contains(&links.len()) || links.iter().any(|e| changed[e.2]) {
                continue;
            }
            // Bei zu dicht beieinanderliegenden Schalen kann eine Spitze
            // in einer zweiten Schale enden. Zwei getrennte Ringe am
            // selben Punkt dürfen dort keine gemeinsame Spitze behalten.
            let mut choice = None;
            let mut benefit = 0.;
            for &(start, _, _) in links {
                let mut ring = Vec::new();
                let mut positions = Vec::new();
                let mut current = start;
                while !ring.contains(&current) {
                    let Some(&(_, next, i)) = links.iter().find(|e| e.0 == current) else {
                        break;
                    };
                    ring.push(current);
                    positions.push(i);
                    current = next;
                }
                if current != start || ring.len() < 3 {
                    break;
                }
                let full = ring.len() == links.len();
                if !full && ring.iter().any(|&v| v < start) {
                    continue;
                }
                let limit = positions.iter().map(|&i| tris[i].cost).sum::<f64>() - 0.01;
                let Some(replacement) =
                    best(full.then_some(center), &ring, &used, limit, &triangle)
                else {
                    if full {
                        break;
                    }
                    continue;
                };
                let gain = limit - replacement.iter().map(|t| t.cost).sum::<f64>();
                if gain > benefit {
                    choice = Some((positions, replacement));
                    benefit = gain;
                }
                if full {
                    break;
                }
            }
            if let Some((positions, replacement)) = choice {
                for &i in &positions {
                    changed[i] = true;
                }
                removed.extend(&positions[replacement.len()..]);
                for (i, t) in positions.into_iter().zip(replacement) {
                    let [a, b, c] = t.sites;
                    used.extend([edge(a, b), edge(b, c), edge(c, a)]);
                    tris[i] = t
                }
            }
        }
        if !changed.contains(&true) {
            break;
        }
        for i in removed.into_iter().rev() {
            tris.swap_remove(i);
        }
    }
}
