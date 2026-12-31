//! Laufzeit-Zuordnung der Original-Sprachtabellen. Keine festen Bank-, Zeilen- oder Ressourcen-IDs.
use crate::{
    AssetKind, Catalog,
    bpc::{Archive, TextRow},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Component, Path},
};
use whatlang::Lang;

const MAX_TABLES: usize = 512;
const MAX_FAMILIES: usize = 96;
const MAX_ROWS: usize = 300_000;
const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;
const MAX_VARIANTS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Locale {
    En,
    De,
    Es,
    Fr,
    It,
    Ko,
    Pl,
    Pt,
    Ro,
}

impl Locale {
    fn detected_code(self) -> Lang {
        match self {
            Self::En => Lang::Eng,
            Self::De => Lang::Deu,
            Self::Es => Lang::Spa,
            Self::Fr => Lang::Fra,
            Self::It => Lang::Ita,
            Self::Ko => Lang::Kor,
            Self::Pl => Lang::Pol,
            Self::Pt => Lang::Por,
            Self::Ro => Lang::Ron,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::En => "Englisch",
            Self::De => "Deutsch",
            Self::Es => "Spanisch",
            Self::Fr => "Französisch",
            Self::It => "Italienisch",
            Self::Ko => "Koreanisch",
            Self::Pl => "Polnisch",
            Self::Pt => "Portugiesisch",
            Self::Ro => "Rumänisch",
        }
    }
    fn from_detected(lang: Lang) -> Option<Self> {
        match lang {
            Lang::Eng => Some(Self::En),
            Lang::Deu => Some(Self::De),
            Lang::Spa => Some(Self::Es),
            Lang::Fra => Some(Self::Fr),
            Lang::Ita => Some(Self::It),
            Lang::Kor => Some(Self::Ko),
            Lang::Pol => Some(Self::Pl),
            Lang::Por => Some(Self::Pt),
            Lang::Ron => Some(Self::Ro),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct OriginalLocales {
    tables: BTreeMap<Locale, HashMap<u32, String>>,
    ids: BTreeSet<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Localized<'a> {
    pub text: &'a str,
    pub english_fallback: bool,
}

struct Family {
    ids: Vec<u32>,
    variants: Vec<Vec<String>>,
}

impl OriginalLocales {
    pub fn load(original: &Path, catalog: &Catalog) -> Self {
        let Ok(root) = original.canonicalize() else {
            return Self::default();
        };
        let mut banks: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for asset in catalog
            .assets
            .iter()
            .filter(|a| a.kind == AssetKind::StringTable)
            .take(MAX_TABLES)
        {
            let Some(row) = asset
                .data
                .as_ref()
                .and_then(|v| v.get("row"))
                .and_then(serde_json::Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
            else {
                continue;
            };
            let relative = Path::new(&asset.source.path);
            if relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
            {
                banks.entry(&asset.source.path).or_default().insert(row);
            }
        }
        let mut families: HashMap<Vec<u32>, Vec<Vec<String>>> = HashMap::new();
        let (mut total_rows, mut total_bytes) = (0usize, 0usize);
        for (bank, rows) in banks {
            let Ok(path) = root.join(bank).canonicalize() else {
                continue;
            };
            if !path.starts_with(&root) {
                continue;
            };
            let Ok(mut archive) = Archive::open(&path) else {
                continue;
            };
            for row in rows {
                let Ok(rows) = archive.read_text(row) else {
                    continue;
                };
                total_rows = total_rows.saturating_add(rows.len());
                total_bytes = total_bytes.saturating_add(rows.iter().map(|r| r.text.len()).sum());
                if total_rows > MAX_ROWS || total_bytes > MAX_TEXT_BYTES {
                    break;
                }
                let (ids, mut texts): (Vec<_>, Vec<_>) = rows
                    .into_iter()
                    .map(|TextRow { id, text, .. }| (id, text))
                    .unzip();
                if ids.is_empty()
                    || (!families.contains_key(&ids) && families.len() >= MAX_FAMILIES)
                {
                    continue;
                };
                texts.iter_mut().for_each(|t| {
                    if t.trim().is_empty() {
                        t.clear();
                    }
                });
                let variants = families.entry(ids).or_default();
                if variants.len() < MAX_VARIANTS && !variants.contains(&texts) {
                    variants.push(texts);
                }
            }
        }
        let mut families: Vec<_> = families
            .into_iter()
            .map(|(ids, variants)| Family { ids, variants })
            .collect();
        families.sort_by(|a, b| {
            b.ids
                .len()
                .cmp(&a.ids.len())
                .then_with(|| a.ids.cmp(&b.ids))
        });
        Self::from_families(families)
    }

    fn from_families(families: Vec<Family>) -> Self {
        let mut result = Self::default();
        let mut ambiguous: BTreeMap<Locale, HashSet<u32>> = BTreeMap::new();
        for Family { ids, variants } in families {
            result.ids.extend(ids.iter().copied());
            let known = result.available().map(Locale::detected_code).collect();
            let labels = classify_family(&variants, known);
            for (locale, pos) in labels {
                let table = result.tables.entry(locale).or_default();
                let conflicts = ambiguous.entry(locale).or_default();
                for (&id, text) in ids.iter().zip(&variants[pos]) {
                    add_value(table, conflicts, id, text);
                }
            }
        }
        result
    }

    pub fn available(&self) -> impl Iterator<Item = Locale> + '_ {
        self.tables.keys().copied()
    }
    pub fn ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.ids.iter().copied()
    }
    pub fn contains_id(&self, id: u32) -> bool {
        self.ids.contains(&id)
    }
    pub fn exact(&self, locale: Locale, id: u32) -> Option<&str> {
        self.tables.get(&locale)?.get(&id).map(String::as_str)
    }
    pub fn resolve(&self, locale: Locale, key: &str) -> Option<Localized<'_>> {
        self.resolve_id(locale, text_id(key))
    }
    pub fn resolve_id(&self, locale: Locale, id: u32) -> Option<Localized<'_>> {
        if let Some(text) = self.exact(locale, id) {
            return Some(Localized {
                text,
                english_fallback: false,
            });
        }
        Some(Localized {
            text: self.exact(Locale::En, id)?,
            english_fallback: locale != Locale::En,
        })
    }
}

fn add_value(table: &mut HashMap<u32, String>, ambiguous: &mut HashSet<u32>, id: u32, text: &str) {
    let text = text.trim();
    if text.is_empty() || ambiguous.contains(&id) {
        return;
    };
    if let Some(previous) = table.get(&id) {
        if previous != text {
            table.remove(&id);
            ambiguous.insert(id);
        }
    } else {
        table.insert(id, text.to_owned());
    }
}

fn sample(texts: &[String], baseline: Option<&[String]>) -> String {
    let mut sample = String::new();
    // Beim Vergleich keine Zeile überspringen: schwach übersetzte Tabellen können
    // nur an wenigen Stellen von der englischen Vorlage abweichen.
    let stride = if baseline.is_some() {
        1
    } else {
        (texts.len() / 1000).max(1)
    };
    for (i, text) in texts.iter().enumerate().step_by(stride) {
        if baseline.is_some_and(|b| b[i] == *text) {
            continue;
        };
        let mut hidden = 0u32;
        for c in text.chars().take(180) {
            match c {
                '{' | '<' => hidden += 1,
                '}' | '>' => hidden = hidden.saturating_sub(1),
                c if hidden == 0 && (c.is_alphabetic() || c.is_whitespace()) => sample.push(c),
                _ => {}
            }
        }
        sample.push(' ');
        if sample.len() > 22_000 {
            break;
        };
    }
    sample
}

fn detect(text: &str) -> Option<(Locale, f64)> {
    // Hangul bleibt selbst in sehr kurzen Teilübersetzungen eindeutig.
    let hangul = text
        .chars()
        .filter(|&c| ('\u{ac00}'..='\u{d7af}').contains(&c))
        .count();
    if hangul >= 8 {
        return Some((Locale::Ko, 1.0));
    }
    if text.chars().filter(|c| c.is_alphabetic()).count() < 28 {
        return None;
    };
    let candidate = whatlang::detect(text)?;
    let language = Locale::from_detected(candidate.lang())?;
    (candidate.confidence() >= 0.25).then_some((language, candidate.confidence()))
}

fn classify_family(variants: &[Vec<String>], known: Vec<Lang>) -> BTreeMap<Locale, usize> {
    let mut output = BTreeMap::new();
    if variants.is_empty() {
        return output;
    };
    let mut support = vec![0usize; variants.len()];
    let korean: Vec<_> = variants
        .iter()
        .map(|rows| {
            rows.iter()
                .flat_map(|text| text.chars())
                .filter(|&c| ('\u{ac00}'..='\u{d7af}').contains(&c))
                .take(8)
                .count()
                == 8
        })
        .collect();
    for r in 0..variants[0].len() {
        let mut counts = HashMap::new();
        for v in variants {
            if !v[r].is_empty() {
                *counts.entry(v[r].as_str()).or_insert(0usize) += 1;
            }
        }
        for (pos, v) in variants.iter().enumerate() {
            support[pos] += counts.get(v[r].as_str()).copied().unwrap_or(0);
        }
    }
    let english = variants
        .iter()
        .enumerate()
        .filter_map(|(idx, v)| {
            if korean[idx] {
                return None;
            }
            let (lang, confidence) = detect(&sample(v, None))?;
            (lang == Locale::En).then_some((idx, confidence))
        })
        .max_by(|(a, ac), (b, bc)| support[*a].cmp(&support[*b]).then_with(|| ac.total_cmp(bc)))
        .map(|(i, _)| i);
    if let Some(idx) = english {
        output.insert(Locale::En, idx);
    }
    let mut best: BTreeMap<Locale, (usize, f64)> = BTreeMap::new();
    let short_probe_detector =
        (known.len() >= 3).then(|| whatlang::Detector::with_allowlist(known));
    for (idx, v) in variants.iter().enumerate() {
        if Some(idx) == english {
            continue;
        };
        let probe = sample(v, english.map(|i| variants[i].as_slice()));
        let guess = if korean[idx] {
            Some((Locale::Ko, 1.0))
        } else {
            detect(&probe).or_else(|| {
                // Short word lists may be ambiguous in isolation. Only retry an
                // inconclusive result against languages found in other families.
                if whatlang::detect(&probe)?.confidence() >= 0.25 {
                    return None;
                }
                let candidate = short_probe_detector.as_ref()?.detect(&probe)?;
                (candidate.confidence() >= 0.55).then_some((
                    Locale::from_detected(candidate.lang())?,
                    candidate.confidence(),
                ))
            })
        };
        let Some((locale, confidence)) = guess else {
            continue;
        };
        if locale == Locale::En && english.is_some() {
            continue;
        };
        if best
            .get(&locale)
            .is_none_or(|(_, score)| confidence > *score)
        {
            best.insert(locale, (idx, confidence));
        }
    }
    output.extend(best.into_iter().map(|(l, (i, _))| (l, i)));
    output
}

/// Nichtkryptografische Spiel-ID: CRC-32, nicht reflektiert, Init und XOR-Out null.
pub fn text_id(key: &str) -> u32 {
    let mut crc = 0u32;
    for b in key.to_lowercase().bytes() {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = (crc << 1)
                ^ if crc & 0x8000_0000 != 0 {
                    0x04c1_1db7
                } else {
                    0
                };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn observed_quest_ids() {
        assert_eq!(
            text_id("CHALLENGE_NAME_BLACKSMITH_CRAFT_RESOURCE"),
            0xa8d9_7582
        );
        assert_eq!(
            text_id("challenge_desc_blacksmith_craft_resource"),
            0x4eb6_9835
        );
    }
    #[test]
    fn falls_back_to_english_per_missing_key() {
        let id = text_id("fixture");
        let tables = BTreeMap::from([
            (Locale::En, HashMap::from([(id, "English".into())])),
            (Locale::De, HashMap::new()),
            (Locale::Fr, HashMap::from([(id, "Français".into())])),
        ]);
        let texts = OriginalLocales {
            tables,
            ..Default::default()
        };
        assert_eq!(
            texts.resolve(Locale::De, "fixture"),
            Some(Localized {
                text: "English",
                english_fallback: true
            })
        );
        assert_eq!(
            texts.resolve(Locale::Fr, "fixture"),
            Some(Localized {
                text: "Français",
                english_fallback: false
            })
        );
        assert!(texts.resolve(Locale::En, "missing").is_none());
    }
}
