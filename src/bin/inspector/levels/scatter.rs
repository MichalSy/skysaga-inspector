//! Begrenzte Vorschau zweier belegter Regelarten aus SectorScatter.
//! Versuchsdichte, Reihenfolge und Rasterung sind Entscheidungen des Inspektors.
use super::world::{Block, World, X, Z, hash};
use serde_json::Value;

struct Rule<'a> {
    primary: &'a str,
    secondary: Option<&'a str>,
    probability: f32,
    alternate: f32,
    min: u32,
    max: u32,
    radius: [f32; 2],
    spacing: f32,
    rotation: [f32; 2],
}

fn number(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn rule(action: &Value) -> Option<Rule<'_>> {
    let p = &action["parameters"];
    let probability = number(&p["m_spawnProbability"])?;
    if !(0.0..=1.).contains(&probability) {
        return None;
    }
    let mut r = Rule {
        primary: p["m_meshCRC"]["name"].as_str()?,
        secondary: p["m_altMeshCRC"]["name"].as_str(),
        probability,
        alternate: number(&p["m_alternateMeshProbability"])
            .unwrap_or(0.)
            .clamp(0., 1.),
        min: 1,
        max: 1,
        radius: [0.; 2],
        spacing: 0.,
        rotation: [
            number(&p["m_rotation.m_y.m_minAngle"]).unwrap_or(0.),
            number(&p["m_rotation.m_y.m_maxAngle"]).unwrap_or(0.),
        ],
    };
    match action["class"].as_str()? {
        "faGame_ScatterAsset_PlaceClumpsFreely" => {
            r.min = p["m_minObjectsPerClump"].as_u64()?.try_into().ok()?;
            r.max = p["m_maxObjectsPerClump"].as_u64()?.try_into().ok()?;
            r.radius = [
                number(&p["m_minClumpRadius"])?,
                number(&p["m_maxClumpRadius"])?,
            ];
            if r.min == 0
                || r.min > r.max
                || r.max > 32
                || !(0.0..=12.).contains(&r.radius[1])
                || !(0.0..=r.radius[1]).contains(&r.radius[0])
            {
                return None;
            }
        }
        "faGame_ScatterAsset_PlaceFreely" => {
            r.spacing = number(&p["m_clearingRadius"]).unwrap_or(0.).clamp(0., 12.)
        }
        _ => return None,
    }
    if r.rotation.iter().any(|a| a.abs() > 16.) {
        return None;
    }
    Some(r)
}

fn free(x: i32, z: i32) -> bool {
    let distance = x * x + z * z;
    (21 * 21..78 * 78).contains(&distance)
        && !(x.abs() < 19 && z < 0)
        && !((-47..13).contains(&x) && z < -48)
}

pub fn populate(w: &mut World, report: &Value) {
    let (voxel, biome) = ("Grass", "Forest");
    let Some(group) = report["scatter"]["m_initialPlacement"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["voxel"]["candidate"] == voxel)
    else {
        return;
    };
    let actions = group["biomes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|b| b["biome"]["candidate"] == biome)
        .map_or(&group["default"], |b| &b["actions"]);
    let valid = |block| block == Block::Grass;
    let samples = actions
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(rule)
        .take(16);
    for (i, r) in samples.enumerate() {
        let mut placed = Vec::<(i32, i32)>::new();
        // Gleichverteilte Kandidaten im Raster, ohne die Nordkante zu bevorzugen.
        for j in 0..(X * Z / 3) {
            if w.props.len() >= 768 {
                return;
            }
            let seed = 36731 ^ (i as u32 + 1).wrapping_mul(0x915da71b);
            let v = hash(j, 617, seed);
            let x = (v % (2 * X) as u32) as i32 - X;
            let z = ((v >> 16) % (2 * Z) as u32) as i32 - Z;
            let random = |k| hash(j, k, seed) as f32 / u32::MAX as f32;
            if random(0) >= r.probability || !free(x, z) {
                continue;
            }
            let Some(y) = w.top(x, z) else { continue };
            if !valid(w.get(x, y, z))
                || placed.iter().any(|&(a, b)| {
                    ((a - x).pow(2) + (b - z).pow(2)) as f32 <= r.spacing * r.spacing
                })
            {
                continue;
            }
            let count = r.min + hash(j, 3, seed) % (r.max - r.min + 1);
            let radius = r.radius[0] + random(1) * (r.radius[1] - r.radius[0]);
            for k in 0..count as i32 {
                if w.props.len() >= 768 {
                    return;
                }
                let angle = random(4 * k + 10) * std::f32::consts::TAU;
                let distance = radius * random(4 * k + 11).sqrt();
                let a = x as f32 + 0.5 + angle.cos() * distance;
                let b = z as f32 + 0.5 + angle.sin() * distance;
                let u = a.floor() as i32;
                let v = b.floor() as i32;
                let Some(h) = w.top(u, v) else { continue };
                if !free(u, v) || !valid(w.get(u, h, v)) || (h - y).abs() > 1 {
                    continue;
                }
                let name = if random(4 * k + 12) < r.alternate {
                    r.secondary.unwrap_or(r.primary)
                } else {
                    r.primary
                };
                let yaw = r.rotation[0] + random(4 * k + 13) * (r.rotation[1] - r.rotation[0]);
                w.place(name, [a, h as f32 + 0.98, b], yaw);
            }
            placed.push((x, z));
        }
    }
}
