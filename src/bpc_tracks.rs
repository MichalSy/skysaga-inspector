//! Lokale Knotenbewegungen in Actor-Ressourcen von Build 36731.
//! Die Clipgrenzen zählen in 1/30.720 s, Schlüssel in ganzen 30-Hz-Frames.
//! Die Interpolation ist eine Annäherung für die Vorschau.

use std::collections::{HashMap, HashSet};

pub type Transform = [[f32; 4]; 3];
pub const IDENTITY: Transform = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

pub fn compose(parent: Transform, local: Transform) -> Transform {
    parent.map(|row| {
        std::array::from_fn(|col| {
            let t = if col == 3 { row[3] } else { 0. };
            t + row[0] * local[0][col] + row[1] * local[1][col] + row[2] * local[2][col]
        })
    })
}

/// Pose aus Verschiebung, normiertem Archiv-Quaternion (xyzw) und Skalierung.
pub fn trs(t: [f32; 3], [x, y, z, w]: [f32; 4], [a, b, c]: [f32; 3]) -> Transform {
    // Für Spaltenvektoren die konjugierte Drehung verwenden.
    // Mit den inversen Bindematrizen der Gelenke in Build 36731 abgeglichen.
    let (x, y, z) = (-x, -y, -z);
    [
        [
            a * (1. - 2. * (y * y + z * z)),
            b * 2. * (x * y - z * w),
            c * 2. * (x * z + y * w),
            t[0],
        ],
        [
            a * 2. * (x * y + z * w),
            b * (1. - 2. * (x * x + z * z)),
            c * 2. * (y * z - x * w),
            t[1],
        ],
        [
            a * 2. * (x * z - y * w),
            b * 2. * (y * z + x * w),
            c * (1. - 2. * (x * x + y * y)),
            t[2],
        ],
    ]
}

fn short(p: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(p.get(at..)?.get(..2)?.try_into().ok()?))
}

fn word(p: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(p.get(at..)?.get(..4)?.try_into().ok()?))
}

fn offset(p: &[u8], at: usize) -> Option<usize> {
    // In diesem Format sind alle Payload-Offsets auf 64 Bit erweitert.
    let x = u64::from_le_bytes(p.get(at..)?.get(..8)?.try_into().ok()?);
    usize::try_from(x).ok()
}

struct Clip<'a> {
    start: u32,
    end: u32,
    count: usize,
    // Die Kanalzeiger sind relativ zum Beginn des Actors.
    data: &'a [u8],
    first_key: usize,
    records: &'a [u8],
}

impl<'a> Clip<'a> {
    fn read(data: &'a [u8], index: usize) -> Option<Self> {
        let head = data.get(..240)?;
        let count = usize::from(short(head, 210)?);
        let clips = word(head, 176)? as usize;
        if head[17] != 1
            || word(head, 20)? as usize != data.len()
            || !(1..=256).contains(&count)
            || !(1..=4096).contains(&clips)
            || index >= clips
        {
            return None;
        }
        let directory = offset(head, 40)?;
        let names = offset(head, 56)?;
        let records_start = directory.checked_add(clips * 8)?;
        if directory < 240 || records_start > names || names > data.len() {
            return None;
        }
        let rec = offset(data, directory + 8 * index)?;
        let limit = if index + 1 == clips {
            names
        } else {
            offset(data, directory + 8 * (index + 1))?
        };
        if rec < records_start || rec.checked_add(120)? > limit || limit > names {
            return None;
        }
        let start = word(data, rec + 4)?;
        let end = word(data, rec + 8)?;
        // Additive Clips liefern Differenzen einschließlich Nullskalierung.
        // Sie benötigen eine gesonderte Grundpose.
        if data[rec + 82] & 4 != 0
            || start > end
            || !start.is_multiple_of(1024)
            || !end.is_multiple_of(1024)
            || word(data, rec + 36)? as usize != count
        {
            return None;
        }
        let table = offset(data, rec + 48)?;
        let first_key = table.checked_add(count * 8)?;
        if table != rec + 120 || first_key > limit {
            return None;
        }
        let tracks = offset(data, table)?;
        if tracks < first_key || tracks.checked_add(count * 48)? > limit {
            return None;
        }
        // Auch bei überlappenden Verweisen die Gesamtzahl dekodierter Schlüssel begrenzen.
        let mut keys = 0;
        for i in 0..count {
            if offset(data, table + 8 * i)? != tracks + 48 * i {
                return None;
            }
            for channel in 0..3 {
                keys += usize::from(short(data, tracks + 48 * i + 2 * channel)?);
            }
            if keys > 131_072 {
                return None;
            }
        }
        let clip = Self {
            start,
            end,
            count,
            data: &data[..tracks],
            first_key,
            records: &data[tracks..tracks + count * 48],
        };
        // Zwei weitere Spuren mit Flag 1 haben ebenfalls nur eine Differenzpose.
        // Andere Clips mit diesem Flag besitzen eine reguläre Skalierung.
        if data[rec + 82] & 1 != 0 {
            let root = data.get(offset(head, 32)?..)?.get(..320)?;
            let scale = Keys::<3>::read(&clip, 0, 1, root)?;
            if scale.0.iter().all(|(_, v)| *v == [0.; 3]) {
                return None;
            }
        }
        Some(clip)
    }

    fn channel(&self, index: usize, channel: usize) -> Option<(&[u8], &[u8])> {
        let row = self.records.get(index * 48..)?.get(..48)?;
        let n = usize::from(short(row, channel * 2)?);
        let start = offset(row, 8 + 8 * channel)?;
        if n == 0 || start < self.first_key {
            return None;
        }
        let width = if channel == 2 { 8 } else { 6 };
        // Zuerst n Zeitwerte, anschließend n quantisierte XYZ- oder XYZW-Tupel.
        let (times, values) = self
            .data
            .get(start..)?
            .get(..n * (2 + width))?
            .split_at(n * 2);
        if u32::from(short(times, 0)?) * 1024 != self.start
            || u32::from(short(times, 2 * n - 2)?) * 1024 != self.end
            || times
                .as_chunks::<2>()
                .0
                .windows(2)
                .any(|w| u16::from_le_bytes(w[0]) >= u16::from_le_bytes(w[1]))
        {
            return None;
        }
        Some((times, values))
    }
}

/// Beim Katalogaufbau genügen die quantisierten Werte. Die Pose wird
/// erst beim Öffnen des ausgewählten Clips dekodiert.
pub(crate) fn motion_hint(data: &[u8], clip_index: usize) -> Option<bool> {
    let clip = Clip::read(data, clip_index)?;
    let mut moving = false;
    for i in 0..clip.count {
        for channel in 0..3 {
            let (_, values) = clip.channel(i, channel)?;
            let width = if channel == 2 { 8 } else { 6 };
            moving |= values
                .chunks_exact(width)
                .skip(1)
                .any(|v| v != &values[..width]);
        }
    }
    Some(moving && clip.end > clip.start)
}

struct Keys<const N: usize>(Vec<(u16, [f32; N])>);

impl<const N: usize> Keys<N> {
    fn read(clip: &Clip<'_>, index: usize, channel: usize, node: &[u8]) -> Option<Self> {
        let (times, values) = clip.channel(index, channel)?;
        let at = [0, 96, 48][channel];
        let mut base = [0.; N];
        let mut factor = [0.; N];
        for i in 0..N {
            base[i] = f32::from_bits(word(node, at + 4 * i)?);
            factor[i] = f32::from_bits(word(node, at + 16 + 4 * i)?);
        }
        let mut keys = Vec::with_capacity(times.len() / 2);
        for (i, data) in values.chunks_exact(2 * N).enumerate() {
            let frame = short(times, 2 * i)?;
            let mut v = [0.; N];
            for j in 0..N {
                v[j] = base[j] + factor[j] * f32::from(short(data, 2 * j)?);
                if !v[j].is_finite() {
                    return None;
                }
            }
            if N == 4 {
                let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                if (norm - 1.).abs() > 0.001 {
                    return None;
                }
                v = v.map(|x| x / norm);
            }
            keys.push((frame, v));
        }
        Some(Self(keys))
    }

    fn varies(&self) -> bool {
        let start = self.0[0].1;
        self.0.iter().skip(1).any(|(_, v)| {
            (0..N).any(|j| (v[j] - start[j]).abs() > 1e-6)
                && (N != 4 || (0..N).any(|j| (v[j] + start[j]).abs() > 1e-6))
        })
    }

    fn sample(&self, frame: f32) -> [f32; N] {
        let keys = &self.0;
        let hi = keys.partition_point(|&(f, _)| f32::from(f) < frame);
        if hi == 0 {
            return keys[0].1;
        }
        if hi == keys.len() {
            return keys[hi - 1].1;
        }
        let (start, a) = keys[hi - 1];
        let (end, mut b) = keys[hi];
        if a == b || frame == f32::from(end) {
            return b;
        }
        let t = (frame - f32::from(start)) / f32::from(end - start);
        let (mut u, mut v) = (1. - t, t);
        if N == 4 {
            // q und -q beschreiben dieselbe Drehung. Auf dem kürzeren Bogen interpolieren.
            let mut dot = a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
            if dot < 0. {
                b = b.map(|x| -x);
                dot = -dot;
            }
            if dot < 0.9995 {
                let angle = dot.acos();
                u = (u * angle).sin() / angle.sin();
                v = (v * angle).sin() / angle.sin();
            }
        }
        let value = std::array::from_fn(|i| a[i] * u + b[i] * v);
        if N != 4 {
            return value;
        }
        let length = value.iter().map(|x| x * x).sum::<f32>().sqrt();
        value.map(|x| x / length)
    }
}

struct Node {
    at: usize,
    parent: usize,
    translation: Keys<3>,
    scale: Keys<3>,
    rotation: Keys<4>,
}

pub struct Tracks {
    pub start: u32,
    pub end: u32,
    nodes: Vec<Node>,
}

impl Tracks {
    /// Ein Skelett kann auch ungenutzte Knoten bewegen, z. B. für Zubehör.
    pub(crate) fn affects(&self, offsets: impl Iterator<Item = usize>) -> bool {
        let mut used: HashSet<_> = offsets.collect();
        for n in self.nodes.iter().rev() {
            if used.contains(&n.at) {
                if n.translation.varies() || n.rotation.varies() || n.scale.varies() {
                    return true;
                }
                used.insert(n.parent);
            }
        }
        false
    }

    pub fn nodes(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.nodes.iter().map(|node| (node.at, node.parent))
    }

    pub fn sample(&self, node_offset: usize, ticks: f32) -> Option<Transform> {
        if !ticks.is_finite() {
            return None;
        }
        let i = self
            .nodes
            .binary_search_by_key(&node_offset, |node| node.at)
            .ok()?;
        let n = &self.nodes[i];
        let frame = ticks / 1024.;
        Some(trs(
            n.translation.sample(frame),
            n.rotation.sample(frame),
            n.scale.sample(frame),
        ))
    }

    pub fn world(&self, ticks: f32) -> Option<HashMap<usize, Transform>> {
        let mut world = HashMap::with_capacity(self.nodes.len());
        for (at, parent) in self.nodes() {
            let base = if parent == 0 {
                IDENTITY
            } else {
                *world.get(&parent)?
            };
            let pose = compose(base, self.sample(at, ticks)?);
            if !pose.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            world.insert(at, pose);
        }
        Some(world)
    }
}

/// Der Clipindex bezieht sich auf das unveränderte Verzeichnis des Actors.
pub fn tracks(data: &[u8], clip_index: usize) -> Option<Tracks> {
    let clip = Clip::read(data, clip_index)?;
    let mut pending = vec![(offset(data, 32)?, 0)];
    let mut nodes = Vec::with_capacity(clip.count);
    let mut visited = vec![0; clip.count];
    while let Some((at, parent)) = pending.pop() {
        // Eltern liegen im Archiv vor den Kindern. Geschwister bilden Ringe.
        let node = data.get(at..)?.get(..320)?;
        if at < 240
            || parent >= at
            || offset(node, 208)? != parent
            || !matches!(word(node, 40)?, 1 | 2)
        {
            return None;
        }
        let index = word(node, 308)? as usize;
        let seen = visited.get_mut(index)?;
        if *seen == at {
            continue;
        }
        if *seen != 0 {
            return None;
        }
        *seen = at;
        for (ptr, base) in [(216, at), (224, parent)] {
            let child = offset(node, ptr)?;
            if child != 0 && (ptr == 216 || child != at) {
                pending.push((child, base));
            }
        }
        nodes.push(Node {
            at,
            parent,
            translation: Keys::read(&clip, index, 0, node)?,
            scale: Keys::read(&clip, index, 1, node)?,
            rotation: Keys::read(&clip, index, 2, node)?,
        });
    }
    if nodes.len() != clip.count || !visited.is_sorted() {
        return None;
    }
    nodes.sort_unstable_by_key(|n| n.at);
    Some(Tracks {
        start: clip.start,
        end: clip.end,
        nodes,
    })
}
