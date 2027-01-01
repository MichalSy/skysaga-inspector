//! Meandros 227, ausführliche Variante. Die Längen zählen Tokens, keine Bytes.
pub(super) use crate::bpc_assets::key;

pub(super) use crate::catalog::meandros::{
    Fields, Tokens, block, component, expect, hex, token, tokens,
};

pub(super) struct Schema {
    pub name: String,
    pub version: u32,
    pub fields: Vec<(String, u8)>,
}

impl Schema {
    pub fn scatter(data: &[u8]) -> Option<Self> {
        let offset =
            usize::try_from(u64::from_le_bytes(data.get(104..112)?.try_into().ok()?)).ok()?;
        let tail = data.get(offset..)?;
        let end = tail.iter().take(129).position(|b| *b == 0)?;
        let name = std::str::from_utf8(&tail[..end]).ok()?;
        if !name.starts_with("faGame_Scatter")
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return None;
        }
        Self::parse(data, name)
    }

    // Typ 10. Die erste Zeichenkette kann der Name einer Basisklasse sein.
    pub fn parse(data: &[u8], name: &str) -> Option<Self> {
        let word = |offset: usize| {
            Some(u32::from_le_bytes(
                data.get(offset..offset + 4)?.try_into().ok()?,
            ))
        };
        let offset = |at: usize| {
            usize::try_from(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?)).ok()
        };
        if word(20)? as usize != data.len()
            || offset(24)? != 80
            || word(52)? != key(name)
            || word(56)? != 0x5bfe4fe0
        {
            return None;
        }
        let count = u16::from_le_bytes(data.get(64..66)?.try_into().ok()?) as usize;
        let strings = offset(40)?;
        if count > 128 || strings < 80 + 48 * count || strings >= data.len() {
            return None;
        }
        let mut fields = Vec::new();
        for i in 0..count {
            let at = 80 + i * 48;
            let start = offset(at + 32)?;
            if start < strings {
                return None;
            }
            let tail = data.get(start..)?;
            let end = tail.iter().take(129).position(|b| *b == 0)?;
            let field = std::str::from_utf8(&tail[..end]).ok()?;
            if !field.starts_with("m_") || key(field) != word(at + 8)? {
                return None;
            }
            fields.push((field.to_owned(), data[at + 20]));
        }
        Some(Self {
            name: name.into(),
            version: word(60)?,
            fields,
        })
    }
}
