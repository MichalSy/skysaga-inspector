//! Explizite Eltern im Entitätskopf der Meandros-Dokumente (BPC 39, Build 36731).
//! Ein registriertes Anbauteil allein belegt keine Verbindung zum Grundmodell.
use super::model_entities::{mesh, prop_actor, quoted};
use crate::bpc_tracks::{IDENTITY, Transform, trs};
use std::collections::HashMap;

pub(super) fn collect(data: &[u8], mut found: impl FnMut(&str, &str, &str, Transform, u64)) {
    if data.len() > 16 * 1024 * 1024 || !data.starts_with(b"# exported ") {
        return;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if !text
        .lines()
        .take(6)
        .any(|line| line.contains("Meandros Editor"))
    {
        return;
    }
    let records = || {
        text.match_indices("\n\"")
            .take(250_000)
            .map(|(at, _)| text[at + 1..].lines())
    };
    let mut translated = Vec::new();
    let mut bounds = HashMap::new();
    for (child, parent, joint, transform, actor) in records().filter_map(mount) {
        if transform.iter().all(|row| row[3] == 0.) {
            found(child, parent, joint, transform, actor);
        } else {
            bounds.insert(parent, None);
            translated.push((child, parent, joint, transform, actor));
        }
    }
    if translated.is_empty() {
        return;
    }
    for mut lines in records() {
        let Some(slot) = lines
            .next()
            .and_then(quoted)
            .and_then(|name| bounds.get_mut(name))
        else {
            continue;
        };
        if !lines.by_ref().take(3).eq(["1", "0", "1"]) {
            continue;
        }
        *slot = lines
            .nth(4)
            .and_then(vector::<3>)
            .zip(lines.next().and_then(vector::<3>));
    }
    for (child, parent, joint, transform, actor) in translated {
        let Some((min, max)) = bounds[parent] else {
            continue;
        };
        // Räumlich getrennte Entitäten nicht als gemeinsame Vorschau einpassen.
        // Drei Diagonalen Abstand zur Elternbox (+8/+9) sind eine Heuristik.
        let mut diagonal = 0.;
        let mut distance = 0.;
        for i in 0..3 {
            let (lo, hi, t) = (min[i] as f64, max[i] as f64, transform[i][3] as f64);
            diagonal += (hi - lo).powi(2);
            distance += (lo - t).max(t - hi).max(0.).powi(2);
        }
        if (0..3).all(|i| min[i] <= max[i]) && diagonal > 0. && distance <= 9. * diagonal {
            found(child, parent, joint, transform, actor);
        }
    }
}

// Ausführliche Variante mit Feldschlüsseln an der Knotenliste und am Actor.
fn detailed_prop(mut lines: std::str::Lines<'_>) -> Option<u64> {
    let number = |s: &str| s.trim_end_matches([' ', '\0']).parse::<usize>().ok();
    let fields = number(lines.nth(3)?)?;
    let nodes = number(lines.next()?)?;
    if lines.next()? != "0x0bfaff28" {
        return None;
    }
    let count = number(lines.next()?)?;
    if !(1..=64).contains(&count) || nodes != 1 + 11 * count || fields != nodes + 17 {
        return None;
    }
    for _ in 0..count {
        if lines.next()? != "\"PropNode\" 1" || lines.nth(5)? != "0x4bf9c07f" {
            return None;
        }
        lines.nth(1)?;
    }
    if lines.nth(10)? != "0x068b9ae3" {
        return None;
    }
    let id = lines.next()?.strip_prefix("0x")?.strip_suffix(" 7 2")?;
    u64::from_str_radix(id, 16)
        .ok()
        .filter(|&v| id.len() == 16 && v != 0)
}

fn vector<const N: usize>(line: &str) -> Option<[f32; N]> {
    let mut values = line.split_ascii_whitespace();
    let mut out = [0f32; N];
    for v in &mut out {
        *v = values.next()?.parse().ok()?;
        if !v.is_finite() {
            return None;
        }
    }
    values.next().is_none().then_some(out)
}

fn mount(mut lines: std::str::Lines<'_>) -> Option<(&str, &str, &str, Transform, u64)> {
    let child = quoted(lines.next()?)?;
    // +4..6 sind Editor-Koordinaten. +20 zeigt den Elternblock an.
    if child.trim().is_empty()
        || [lines.next()?, lines.next()?, lines.next()?] != ["1", "0", "1"]
        || lines.nth(16)? != "1"
    {
        return None;
    }
    let parent = quoted(lines.next()?)?;
    let joint = match lines.next()? {
        "\"\"" => "",
        s => quoted(s)?,
    };
    if child.eq_ignore_ascii_case(parent)
        || parent.trim().is_empty()
        || !joint.is_empty() && joint.trim().is_empty()
    {
        return None;
    }
    let flags = [lines.next()?, lines.next()?, lines.next()?];
    // +26 markiert die lokale Transformation relativ zu Elternteil oder Gelenk.
    let transform = match lines.next()? {
        "0" => IDENTITY,
        "1" => {
            let position = vector(lines.next()?)?;
            let scale = vector(lines.next()?)?;
            let rotation = vector::<4>(lines.next()?)?;
            let norm = rotation.iter().map(|x| x * x).sum::<f32>().sqrt();
            if (norm - 1.).abs() > 0.001 {
                return None;
            }
            let m = trs(position, rotation.map(|x| x / norm), scale);
            if !m.iter().flatten().all(|v| v.is_finite()) {
                return None;
            }
            m
        }
        _ => return None,
    };
    let layer = lines.nth(2)?;
    let class = lines.nth(4)?;
    let id = lines.next()?;
    let kind = lines.next()?;
    if !id
        .strip_prefix("0x")
        .is_some_and(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        || lines.clone().nth(1)? != id
    {
        return None;
    }
    // Der Mesh-Leser prüft die Actor-ID gegen die CRC64 des Namens.
    let actor = match (kind, class, layer, flags) {
        (
            "\"Entity Mesh\" 1" | "\"Behaviour Prop Part\" 1" | "\"TorchFlameProp\" 1",
            "19",
            "1 64" | "1 20",
            ["1", "1", "1"],
        )
        | (
            "\"ec_stock_prop_behaviour\" 1",
            "19",
            "1 10" | "1 55" | "1 106",
            ["1", "0", "0"] | ["1", "1", "0"] | ["1", "1", "1"],
        ) => mesh(lines)?.0,
        ("\"CustomPropAnimationManager\" 1", "1", "1 64", ["1", "1", "0"]) => {
            prop_actor(lines.clone()).or_else(|| detailed_prop(lines))?
        }
        _ => return None,
    };
    Some((child, parent, joint, transform, actor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bpc_crc::crc64;

    fn document(extra: bool) -> Vec<String> {
        let mut lines = vec!["0"; 27];
        lines[0..4].copy_from_slice(&["\"child\"", "1", "0", "1"]);
        lines[20..26].copy_from_slice(&["1", "\"parent\"", "\"pivot\"", "1", "1", "1"]);
        if extra {
            lines[22] = "\"\"";
            lines[26] = "1";
            lines.extend(["1 2 3", "2 3 4", "0 0 1 0"]);
        }
        lines.extend(["0", "0", "1 64", "0", "0", "0", "2", "19", "0x0000cafe"]);
        let start = lines.len();
        lines.resize(start + 47, "0");
        lines[start] = "\"Entity Mesh\" 1";
        lines[start + 2] = "0x0000cafe";
        lines[start + 4] = "44     \0";
        lines[start + 41] = "1";
        lines[start + 46] = "\"o_Example\"\t0";
        lines.extend([
            "\"parent\"",
            "1",
            "0",
            "1",
            "0",
            "0",
            "0",
            "0",
            "-1 -1 -1",
            "1 1 1",
        ]);
        let mut lines: Vec<_> = lines.into_iter().map(str::to_owned).collect();
        lines[start + 13] = format!("0x{:016x} 7 2", crc64(b"o_example", 0));
        lines
    }

    fn matches(lines: &[String]) -> Vec<(Transform, u64)> {
        let text = format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"));
        let mut result = Vec::new();
        collect(text.as_bytes(), |child, parent, joint, transform, actor| {
            assert_eq!((child, parent), ("child", "parent"));
            assert_eq!(joint, if lines[26] == "0" { "pivot" } else { "" });
            result.push((transform, actor))
        });
        result
    }

    #[test]
    fn reads_only_a_complete_detailed_prop() {
        let data = "0\n0\n0\n29    \0\n12    \0\n0x0bfaff28\n1\n\"PropNode\" 1\n0\n0\n0\n5\n2\n0x4bf9c07f\n0\n-1\n1\n0\n0\n1\n0\n0\n1\n0\n0\n3\n0x068b9ae3\n0x00000000000000ce 7 2";
        assert_eq!(detailed_prop(data.lines()), Some(206));
        for token in ["29", "12", "PropNode", "0x068b9ae3", "7 2"] {
            assert_eq!(detailed_prop(data.replace(token, "0").lines()), None);
        }
    }

    #[test]
    fn reads_parent_joint_and_local_transform() {
        let id = crc64(b"o_example", 0);
        assert_eq!(matches(&document(false)), [(IDENTITY, id)]);
        assert_eq!(
            matches(&document(true)),
            [([[-2., 0., 0., 1.], [0., -3., 0., 2.], [0., 0., 4., 3.]], id)]
        );
    }

    #[test]
    fn rejects_incomplete_inconsistent_or_unrelated_records() {
        for (i, value) in [
            (20, "0"),
            (21, "\"\""),
            (21, "\"CHILD\""),
            (22, "invalid"),
            (26, "1"),
            (36, "\"Character Attachment\" 1"),
            (38, "0x0000ffff"),
            (49, "0x0000000000000001 7 2"),
        ] {
            let mut lines = document(false);
            lines[i] = value.to_owned();
            assert!(matches(&lines).is_empty(), "Zeile {i}");
        }
        for (i, value) in [
            (27, "1 2"),
            (27, "-30 0 -28"),
            (28, "1 2 NaN"),
            (29, "0 0 0 0"),
            (29, "1 0 0 0 1"),
        ] {
            let mut lines = document(true);
            lines[i] = value.to_owned();
            assert!(matches(&lines).is_empty());
        }
        assert!(matches(&document(true)[..39]).is_empty());
        collect(
            document(false).join("\n").as_bytes(),
            |_, _, _, _, _| panic!(),
        );
    }
}
