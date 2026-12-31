//! Metadaten aus BLTZ-Layouts. Layouts werden weder ausgeführt noch gerendert.
use serde::Serialize;

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Section {
    pub tag: String,
    pub offset: usize,
    pub size: usize,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Layout {
    pub name: String,
    pub sections: Vec<Section>,
}

pub fn parse_prefix(prefix: &[u8], decoded_size: usize, resource_id: u64) -> Option<Layout> {
    let word = |at: usize| {
        Some(u32::from_le_bytes(prefix.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
    };
    let long = |at: usize| {
        Some(u64::from_le_bytes(
            prefix.get(at..at.checked_add(8)?)?.try_into().ok()?,
        ))
    };
    let base = word(24)?;
    if base != 40 || long(0)? != resource_id || prefix.get(base..base + 4)? != b"BLTZ" {
        return None;
    }
    let length = word(base + 4)?;
    if word(32)? != length || base.checked_add(length)? != decoded_size {
        return None;
    }
    let count = word(base + 8)?;
    if count == 0 || count > 64 {
        return None;
    }
    let table_end = base + 12 + count * 12;
    if table_end > prefix.len() {
        return None;
    }
    let mut next = table_end;
    let mut sections = Vec::with_capacity(count);
    let mut name = None;
    for i in 0..count {
        let at = base + 12 + i * 12;
        let raw_tag = prefix.get(at..at + 4)?;
        let tag = std::str::from_utf8(raw_tag)
            .ok()
            .filter(|s| s.bytes().all(|b| b.is_ascii_alphanumeric()))
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!("0x{:08X}", u32::from_le_bytes(raw_tag.try_into().unwrap()))
            });
        let size = word(at + 4)?;
        let offset = base.checked_add(word(at + 8)?)?;
        let end = offset.checked_add(size)?;
        if offset != next || end > decoded_size {
            return None;
        }
        next = end;
        if tag == "iHDR" {
            if name.is_some() || size < 13 || long(offset)? != resource_id {
                return None;
            }
            let label = prefix.get(offset + 12..end.min(prefix.len()))?;
            let text = std::str::from_utf8(&label[..label.iter().position(|b| *b == 0)?]).ok()?;
            if text.is_empty()
                || !text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return None;
            }
            name = Some(text.to_owned());
        }
        sections.push(Section { tag, offset, size });
    }
    (next == decoded_size).then_some(Layout {
        name: name?,
        sections,
    })
}
