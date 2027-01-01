//! Meandros, Typ 39, Build 36731. Der Name eines CharAttach-Eintrags
//! kann vom Namen der Entität abweichen. Die Stile verweisen per CRC32 auf sie.
use super::model_entities::quoted;

pub(super) fn collect(data: &[u8], mut found: impl FnMut(&str, u32)) {
    records(data, |alias, choices| {
        if let Some(id) = unique(choices) {
            found(alias, id);
        }
    });
}

// Bei Spielerfiguren verweist der dritte Stil oft direkt auf die gleichnamige
// Entität, der zweite auf eine andere, gemeinsam genutzte Haarbasis.
pub(super) fn player(data: &[u8], mut found: impl FnMut(&str, u32)) {
    records(data, |alias, choices| {
        let id = choices[2];
        if id != 0
            && (unique(choices) == Some(id)
                || super::bpc_crc::crc32(alias.to_ascii_lowercase().as_bytes(), 0) == id)
        {
            found(alias, id);
        }
    });
}

fn unique(choices: [u32; 3]) -> Option<u32> {
    let mut ids = choices.into_iter().filter(|&id| id != 0);
    let first = ids.next()?;
    ids.all(|id| id == first).then_some(first)
}

fn records(data: &[u8], mut found: impl FnMut(&str, [u32; 3])) {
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
    for (at, _) in text.match_indices("\n\"CharAttach_").take(20_000) {
        let fields: Vec<_> = text[at + 1..]
            .lines()
            .take(112)
            .take_while(|line| !line.starts_with('#') && !line.starts_with("sector "))
            .collect();
        if let Some((alias, crc)) = style(&fields) {
            found(alias, crc);
        }
    }
}

fn hex(field: &str) -> Option<u32> {
    let digits = field.strip_prefix("0x")?;
    if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

fn style<'a>(fields: &[&'a str]) -> Option<(&'a str, [u32; 3])> {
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
    Some((alias, choices))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(detailed: bool, resource_first: bool) -> String {
        let mut lines = vec!["0"; 27];
        lines[0] = "\"CharAttach_Example\"";
        lines[1] = "1";
        lines[20] = "1 64";
        lines[24] = "2";
        lines[25] = "1";
        lines[26] = "0x0000000a";
        if resource_first {
            lines.extend([
                "\"GeoDataResource\" 1",
                "0x5489ba3d",
                "0x0000000a",
                "0xea3a5b94",
                if detailed { "60" } else { "31" },
            ]);
            lines.resize(if detailed { 75 } else { 46 }, "0");
            lines.extend(["1", "0x0000000a"]);
        }
        lines.extend([
            "\"Character Attachment\" 1",
            "0x00000000",
            "0x0000000a",
            "0x13669d96",
        ]);
        if detailed {
            lines.extend(["37  \0", "34  \0", "0xbfb569e7", "3"]);
        } else {
            lines.extend(["25  \0", "3"]);
        }
        for reference in ["0x00000000 0", "0x1234abcd 0", "0x1234abcd 0"] {
            lines.extend([
                "\"Character Attachment Style DTH\" 1",
                "0x00000000",
                "0x00000001",
                "0x8e9ca6ba",
            ]);
            if detailed {
                lines.extend(["5  \0", "2  \0", "0x8a20498f", reference, "-1"]);
            } else {
                lines.extend(["2  \0", reference]);
            }
        }
        format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"))
    }

    #[test]
    fn player_style_requires_a_named_target_or_an_unambiguous_table() {
        let crc = crate::bpc_crc::crc32(b"example", 0);
        let doc = document(false, false)
            .replace("0x1234abcd", &format!("0x{crc:08x}"))
            .replacen(&format!("0x{crc:08x}"), "0x00000022", 1);
        let mut ids = Vec::new();
        player(doc.as_bytes(), |_, id| ids.push(id));
        assert_eq!(ids, [crc]);
        collect(doc.as_bytes(), |_, _| panic!("unexpected common style"));
        player(
            doc.replace("Example", "Another").as_bytes(),
            |_, _| panic!(),
        );
        player(
            document(true, true)
                .replace("0x1234abcd", "0x00000000")
                .as_bytes(),
            |_, _| panic!(),
        );
    }

    #[test]
    fn resolves_both_encodings_and_component_orders() {
        for detailed in [false, true] {
            for first in [false, true] {
                let mut out = vec![];
                collect(document(detailed, first).as_bytes(), |alias, id| {
                    out.push((alias.to_owned(), id))
                });
                assert_eq!(out, [("Example".to_owned(), 0x1234abcd)]);
            }
        }
    }

    #[test]
    fn rejects_conflicts_empty_styles_and_malformed_records() {
        let doc = document(true, true);
        for bad in [
            doc.replacen("0x1234abcd 0", "0x00000001 0", 1),
            doc.replace("0x1234abcd 0", "0x00000000 0"),
            doc.replace("0x1234abcd 0", "0x1234abcd 1"),
            doc.replace("0x8a20498f", "0x00000000"),
            doc.replace("Meandros Editor", "other"),
            doc[..doc.len() - 5].to_owned(),
        ] {
            collect(bad.as_bytes(), |_, _| panic!());
        }
    }
}
