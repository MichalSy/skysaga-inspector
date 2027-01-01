//! Build 36731, Typ 39. In w_Players.m und w_Players.d enthält Tribe
//! neun Tabellen für Grundteile. Die Rollen der Tabellen 2 bis 5 folgen
//! aus den über CRC32 aufgelösten Namen der zugehörigen Entitäten.
use super::model_entities::quoted;
use std::str::Lines;

pub(super) const PARTS: [&str; 4] = ["Head", "Torso", "Legs", "Arms"];

pub(super) fn collect(data: &[u8], mut found: impl FnMut(&str, &str, u32)) {
    variants(data, |tribe, [male, female]| {
        if male == female {
            for (part, id) in PARTS.into_iter().zip(male) {
                if id != 0 {
                    found(tribe, part, id);
                }
            }
        }
    });
}

// Bei Spielern sind die ersten beiden Spalten getrennte Körper. Die
// Reihenfolge ist über die Entitätsnamen der Torsi und Köpfe belegt.
pub(super) fn variants(data: &[u8], mut found: impl FnMut(&str, [[u32; 4]; 2])) {
    if data.len() > 16 * 1024 * 1024 || !data.starts_with(b"# exported ") {
        return;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if !text.lines().take(6).any(|s| s.contains("Meandros Editor")) {
        return;
    }
    for (at, _) in text.match_indices("\n\"Tribe_").take(2048) {
        if let Some((tribe, ids)) = record(text[at + 1..].lines()) {
            found(tribe, ids);
        }
    }
}

fn record(mut lines: Lines<'_>) -> Option<(&str, [[u32; 4]; 2])> {
    let tribe = quoted(lines.next()?)?.strip_prefix("Tribe_")?;
    if tribe.is_empty()
        || [lines.next()?, lines.next()?, lines.next()?] != ["1", "0", "0"]
        || lines.nth(16)? != "1 64"
    {
        return None;
    }
    let instance = lines.nth(5)?;
    if lines.next()? != "\"Tribe\" 1" || lines.nth(1)? != instance || lines.next()? != "0x10e1b67a"
    {
        return None;
    }
    // Ab Entitätskopf steht die Anzahl an +46 beziehungsweise +76.
    let detailed = match lines.next()?.trim_end_matches([' ', '\0']) {
        "177" => false,
        "309" => true,
        _ => return None,
    };
    if lines.nth(if detailed { 44 } else { 14 })? != "9" {
        return None;
    }
    let mut ids = [[0; 4]; 2];
    for i in 0..9 {
        if lines.next()? != "\"Prop Part Data Table Header\" 1"
            || lines.nth(2)? != "0x6ff3495a"
            || lines.next()?.trim_end_matches([' ', '\0']) != if detailed { "21" } else { "10" }
        {
            return None;
        }
        let mut fields = [0; 5];
        for field in &mut fields {
            if detailed && lines.next()?.trim_end_matches([' ', '\0']) != "2" {
                return None;
            }
            let digits = lines
                .nth(usize::from(detailed))?
                .strip_prefix("0x")?
                .strip_suffix(" 0")?;
            if digits.len() != 8 {
                return None;
            }
            *field = u32::from_str_radix(digits, 16).ok()?;
        }
        if detailed && lines.next()? != "-1" {
            return None;
        }
        if (2..=5).contains(&i) {
            ids[0][i - 2] = fields[0];
            ids[1][i - 2] = fields[1];
        }
    }
    Some((tribe, ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(detailed: bool) -> String {
        let mut rows = vec!["0"; if detailed { 77 } else { 47 }];
        rows[0] = "\"Tribe_Sample\"";
        rows[1] = "1";
        rows[20] = "1 64";
        rows[26] = "0x00112233";
        rows[27] = "\"Tribe\" 1";
        rows[29] = rows[26];
        rows[30] = "0x10e1b67a";
        rows[31] = if detailed { "309   \0" } else { "177   \0" };
        *rows.last_mut().unwrap() = "9";
        for i in 0..9 {
            rows.extend([
                "\"Prop Part Data Table Header\" 1",
                "0",
                "0",
                "0x6ff3495a",
                if detailed { "21   \0" } else { "10   \0" },
            ]);
            for j in 0..5 {
                if detailed {
                    rows.extend(["2   \0", "0x00000000"]);
                }
                rows.push(match (i, j) {
                    (2, 0 | 1) => "0x000000ab 0",
                    (3, 0 | 1) => "0x000000cd 0",
                    (5, 0 | 1) => "0x000000ef 0",
                    _ => "0x00000000 0",
                });
            }
            if detailed {
                rows.push("-1");
            }
        }
        format!("# exported by Meandros Editor\r\n{}", rows.join("\r\n"))
    }

    #[test]
    fn keeps_separate_columns_without_losing_shared_parts() {
        for detailed in [false, true] {
            let doc = document(detailed).replacen("0x000000ab 0", "0x000000ff 0", 1);
            let mut rows = vec![];
            variants(doc.as_bytes(), |tribe, bodies| {
                assert_eq!(tribe, "Sample");
                rows.push(bodies)
            });
            assert_eq!(rows, [[[0xff, 0xcd, 0, 0xef], [0xab, 0xcd, 0, 0xef]]]);
            collect(doc.as_bytes(), |_, _, _| panic!("ambiguous shared body"));
        }
    }

    #[test]
    fn emits_only_present_unambiguous_parts_in_both_formats() {
        for detailed in [false, true] {
            let mut ids = Vec::new();
            collect(document(detailed).as_bytes(), |tribe, part, id| {
                assert_eq!(tribe, "Sample");
                ids.push((part.to_owned(), id));
            });
            assert_eq!(
                ids,
                [
                    ("Head".into(), 0xab),
                    ("Torso".into(), 0xcd),
                    ("Arms".into(), 0xef)
                ]
            );
        }
    }

    #[test]
    fn malformed_or_variant_tables_never_emit_a_partial_body() {
        let doc = document(false);
        for bad in [
            doc.replacen("0x00112233", "0x00112234", 1),
            doc.replacen("0x000000ab 0", "0x000000ff 0", 1),
            doc.replace("0x6ff3495a", "invalid"),
            doc.replace("Meandros Editor", "other"),
            doc[..doc.len() - 4].to_owned(),
            document(true).replace("-1", "1"),
        ] {
            collect(bad.as_bytes(), |_, _, _| panic!("unexpected body part"));
        }
    }
}
