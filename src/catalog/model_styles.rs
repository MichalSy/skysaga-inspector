//! Meandros, Typ 39, Build 36731. Der Name eines CharAttach-Eintrags
//! kann vom Namen der Entität abweichen. Die Stile verweisen per CRC32 auf sie.
use super::model_entities::quoted;

use super::meandros::hex;

pub(super) fn choices(record: &str) -> Option<[u32; 3]> {
    let fields: Vec<_> = record
        .lines()
        .take(112)
        .take_while(|line| !line.starts_with('#') && !line.starts_with("sector "))
        .collect();
    let header = fields.get(..32)?;
    let alias = quoted(header[0])?.strip_prefix("CharAttach_")?;
    if alias.trim().is_empty()
        || header[1..4] != ["1", "0", "0"]
        || header[20] != "1 64"
        || header[25] != "1"
    {
        return None;
    }
    // GeoDataResource und Character Attachment können in beiden Reihenfolgen stehen.
    let at = match header[27] {
        "\"Character Attachment\" 1" => 27,
        "\"GeoDataResource\" 1"
            if header[26] == header[29]
                && header[28] == "0x5489ba3d"
                && header[30] == "0xea3a5b94" =>
        {
            match header[31].trim_end_matches([' ', '\0']) {
                "31" => 48,
                "60" => 77,
                _ => return None,
            }
        }
        _ => return None,
    };
    let component = fields.get(at..)?;
    let head = component.get(..8)?;
    if fields[at - 2] != "1"
        || fields[at - 1] != head[2]
        || hex(head[2])? == 0
        || head[0] != "\"Character Attachment\" 1"
        || head[1] != "0x00000000"
        || head[3] != "0x13669d96"
    {
        return None;
    }
    let (start, width) = match head[4].trim_end_matches([' ', '\0']) {
        "25" if head[5] == "3" => (6, 6),
        "37" if head[5].trim_end_matches([' ', '\0']) == "34"
            && head[6..8] == ["0xbfb569e7", "3"] =>
        {
            (8, 9)
        }
        _ => return None,
    };
    let mut choices = [0; 3];
    for (id, row) in choices
        .iter_mut()
        .zip(component.get(start..start + 3 * width)?.chunks_exact(width))
    {
        if row[0] != "\"Character Attachment Style DTH\" 1"
            || row[1] != "0x00000000"
            || hex(row[2])? == 0
            || row[3] != "0x8e9ca6ba"
        {
            return None;
        }
        let field = match (width, row[4].trim_end_matches([' ', '\0'])) {
            (6, "2") => row[5],
            (9, "5")
                if row[5].trim_end_matches([' ', '\0']) == "2"
                    && row[6] == "0x8a20498f"
                    && row[8] == "-1" =>
            {
                row[7]
            }
            _ => return None,
        };
        *id = hex(field.strip_suffix(" 0")?)?;
    }
    Some(choices)
}
