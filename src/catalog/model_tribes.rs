//! Build 36731, Typ 39. In w_Players.m und w_Players.d enthält Tribe
//! neun Tabellen für Grundteile. Die Rollen der Tabellen 2 bis 5 folgen
//! aus den über CRC32 aufgelösten Namen der zugehörigen Entitäten.
use super::model_entities::quoted;
use std::str::Lines;

pub(super) const PARTS: [&str; 4] = ["Head", "Torso", "Legs", "Arms"];

use super::meandros::Document;

// Bei Spielern sind die ersten beiden Spalten getrennte Körper. Die
// Reihenfolge ist über die Entitätsnamen der Torsi und Köpfe belegt.
pub(super) fn variants(data: &Document) -> impl Iterator<Item = (&str, [[u32; 4]; 2])> {
    data.named("Tribe_")
        .take(2048)
        .filter_map(|s| record(s.lines()))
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
            let value = lines.nth(usize::from(detailed))?.strip_suffix(" 0")?;
            *field = super::meandros::hex(value)?;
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
