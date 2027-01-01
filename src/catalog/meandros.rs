//! Gemeinsamer Einstieg für die lesbaren Meandros-Dokumente von Typ 39.
//! Der Zeilenindex gehört nur dem genannten Dokument und wird nach der
//! Auswertung seiner Bausteine freigegeben.
use std::{cell::OnceCell, collections::BTreeMap};

pub(super) const MAX_DOCUMENT: usize = 16 * 1024 * 1024;

pub(super) struct Document {
    text: String,
    offsets: OnceCell<Vec<usize>>,
    detailed: bool,
}

impl Document {
    pub fn parse(data: Vec<u8>) -> Option<Self> {
        if data.len() > MAX_DOCUMENT || !data.starts_with(b"# exported ") {
            return None;
        }
        let text = String::from_utf8(data).ok()?;
        let mut lines = text.lines();
        if !lines
            .by_ref()
            .take(6)
            .any(|line| line.contains("Meandros Editor"))
        {
            return None;
        }
        let detailed = lines.take(8).skip_while(|line| *line != "227").nth(2) == Some("1");
        Some(Self {
            text,
            offsets: OnceCell::new(),
            detailed,
        })
    }

    pub fn is_detailed(&self) -> bool {
        self.detailed
    }

    pub fn detailed(self) -> Option<String> {
        self.detailed.then_some(self.text)
    }

    /// Der erste Teil endet vor der neuen Zeile. Der zweite startet beim
    /// Anführungszeichen und enthält auch die noch zu prüfenden Folgefelder.
    pub fn records(&self) -> impl Iterator<Item = (&str, &str)> {
        let offsets = self.offsets.get_or_init(|| {
            self.text
                .match_indices("\n\"")
                .take(250_000)
                .map(|(i, _)| i)
                .collect()
        });
        offsets
            .iter()
            .map(|&at| (&self.text[..at], &self.text[at + 1..]))
    }

    pub fn named(&self, prefix: &'static str) -> impl Iterator<Item = &str> {
        self.records()
            .filter_map(move |(_, body)| body[1..].starts_with(prefix).then_some(body))
    }
}

pub(super) fn direct_id(field: &str) -> Option<u64> {
    crate::bpc_assets::link_id(field.strip_suffix(" 7 2")?).filter(|&id| id != 0)
}

pub(super) fn hex(field: &str) -> Option<u32> {
    let digits = field.strip_prefix("0x")?;
    if digits.len() != 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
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
