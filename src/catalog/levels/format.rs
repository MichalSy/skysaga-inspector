//! Meandros 227, ausführliche Variante. Die Längen zählen Tokens, keine Bytes.
use crate::bpc_crc::crc32;
use std::collections::BTreeMap;

pub(super) fn key(name: &str) -> u32 {
    crc32(name.to_ascii_lowercase().as_bytes(), 0)
}

pub(super) fn hex(s: &str) -> Option<u32> {
    (s.len() == 10).then_some(())?;
    u32::from_str_radix(s.strip_prefix("0x")?, 16).ok()
}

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

pub(super) type Tokens<'a> = &'a [&'a str];

pub(super) fn token<'a>(input: &mut Tokens<'a>) -> Option<&'a str> {
    let (head, tail) = input.split_first()?;
    *input = tail;
    Some(head)
}

pub(super) fn expect(input: &mut Tokens, value: &str) -> Option<()> {
    (token(input)? == value).then_some(())
}

pub(super) fn block<'a>(input: &mut Tokens<'a>, header: usize) -> Option<Tokens<'a>> {
    let n = token(input)?.parse::<usize>().ok()?.checked_add(header)?;
    let (part, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(part)
}

pub(super) type Fields<'a> = BTreeMap<u32, Tokens<'a>>;

pub(super) fn component<'a>(
    input: &mut Tokens<'a>,
    name: &str,
    version: u32,
) -> Option<Fields<'a>> {
    expect(input, &format!("\"{name}\""))?;
    expect(input, "1")?;
    hex(token(input)?)?;
    hex(token(input)?)?;
    if hex(token(input)?)? != version {
        return None;
    }
    let mut body = block(input, 0)?;
    let mut result = BTreeMap::new();
    while body.len() > 1 {
        let mut field = block(&mut body, 1)?;
        let hash = hex(token(&mut field)?)?;
        if result.len() >= 128 || result.insert(hash, field).is_some() {
            return None;
        }
    }
    expect(&mut body, "-1")?;
    Some(result)
}

pub(super) fn tokens(text: &str, limit: usize) -> Vec<&str> {
    // Ein Komponentenname in Anführungszeichen darf Leerzeichen enthalten.
    let separator = |c: char| c == '\0' || c.is_ascii_whitespace();
    let mut rest = text;
    let mut result = Vec::new();
    for _ in 0..limit {
        rest = rest.trim_start_matches(separator);
        if rest.is_empty() {
            break;
        }
        let n = if let Some(inner) = rest.strip_prefix('"') {
            let Some(end) = inner.find('"') else { break };
            end + 2
        } else {
            rest.find(separator).unwrap_or(rest.len())
        };
        if n > 512 {
            break;
        }
        let (part, next) = rest.split_at(n);
        result.push(part);
        rest = next;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_component() {
        let text = "\"Test\" 1 0x00000000 0x00000001 0x00000002 4 1 0x00000003 42 -1";
        let parse = |s: &str| {
            component(&mut tokens(s, 40).as_slice(), "Test", 2).map(|a| a[&3][0].to_owned())
        };
        assert_eq!(parse(text).as_deref(), Some("42"));
        for broken in [
            text.replace(" 4 ", " 5 "),
            text.replace(" 1 0x00000003", " 100 0x00000003"),
            text.replace("-1", "1"),
            text.replace(" 4 ", " 18446744073709551615 "),
        ] {
            assert!(parse(&broken).is_none())
        }
    }
}
