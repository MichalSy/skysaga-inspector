//! Lokalisierung für den verifizierten BPC-Bestand des Builds 36731.
use crate::{AssetKind, Catalog, REFERENCE_BUILD, bpc::Archive};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
};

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

// Die Positionen bezeichnen verifizierte Tabellen in diesem Build, keine globalen Locale-Codes.
// (Sprache, Questzeile in Bank 0000, UI-Bank, UI-Zeile).
type Table = (usize, u64);
const PROFILE: [(Locale, Table, (u8, Table)); 9] = [
    (
        Locale::En,
        (3251, 0x781b8d807ac9013f),
        (0, (3231, 0x721a8b7cd3127c0c)),
    ),
    (
        Locale::De,
        (3345, 0x204ab7544ad70843),
        (0, (3223, 0xfceb8e0e55e2b57f)),
    ),
    (
        Locale::Es,
        (3347, 0x9364fbea4970572c),
        (0, (3262, 0x4fc5c2b05645ea10)),
    ),
    (
        Locale::Fr,
        (3344, 0xd4ce8103e297a818),
        (0, (3265, 0x086fb859fda21524)),
    ),
    (
        Locale::It,
        (3252, 0x3f401d8c647f5c8f),
        (0, (3228, 0x35411b70cda421bc)),
    ),
    (
        Locale::Ko,
        (3263, 0x19c61b7b8a1140fd),
        (0, (3233, 0x13c71d8723ca3dce)),
    ),
    (
        Locale::Pl,
        (3255, 0x965f7ef405db74b0),
        (1, (4646, 0x9c5e7808ac000983)),
    ),
    (
        Locale::Pt,
        (3207, 0x61fef9fdfac5c8d6),
        (0, (3196, 0x6bffff01531eb5e5)),
    ),
    (
        Locale::Ro,
        (3273, 0x3f8d8dd0bc7a96aa),
        (0, (3346, 0x358c8b2c15a1eb99)),
    ),
];

impl Locale {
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
}

#[derive(Default)]
pub struct OriginalLocales {
    tables: BTreeMap<Locale, HashMap<u32, String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Localized<'a> {
    pub text: &'a str,
    pub english_fallback: bool,
}

impl OriginalLocales {
    pub fn load(original: &Path, catalog: &Catalog) -> Self {
        if catalog.build != Some(REFERENCE_BUILD) {
            return Self::default();
        }
        let Some(path) = bank(catalog, 0) else {
            return Self::default();
        };
        let Ok(mut primary) = Archive::open(&original.join(path)) else {
            return Self::default();
        };
        let mut secondary = bank(catalog, 1).and_then(|p| Archive::open(&original.join(p)).ok());
        let Some(english) = profile_text(&mut primary, PROFILE[0].1) else {
            return Self::default();
        };
        let ids: Vec<_> = english.iter().map(|r| r.id).collect();
        if ids.len() != 2887
            || ids.get(2242) != Some(&0xa8d9_7582)
            || ids.get(2243) != Some(&0x4eb6_9835)
            || ids.get(2484) != Some(&0xf547_86cd)
        {
            return Self::default();
        }
        let ui_ids: Option<Vec<_>> = profile_text(&mut primary, PROFILE[0].2.1)
            .filter(|rows| rows.len() == 3045)
            .map(|rows| rows.into_iter().map(|r| r.id).collect());
        let mut tables = BTreeMap::new();
        for (locale, quest_table, (ui_bank, ui_table)) in PROFILE {
            let rows = if locale == Locale::En {
                english.clone()
            } else {
                let Some(rows) = profile_text(&mut primary, quest_table) else {
                    continue;
                };
                rows
            };
            if !rows.iter().map(|r| r.id).eq(ids.iter().copied()) {
                continue;
            }
            let mut table = HashMap::new();
            let mut ambiguous = HashSet::new();
            for row in rows {
                add_value(&mut table, &mut ambiguous, row.id, row.text);
            }
            if let Some(ui_ids) = &ui_ids {
                let ui_rows = if ui_bank == 0 {
                    profile_text(&mut primary, ui_table)
                } else {
                    secondary.as_mut().and_then(|b| profile_text(b, ui_table))
                };
                if let Some(rows) =
                    ui_rows.filter(|rows| rows.iter().map(|r| r.id).eq(ui_ids.iter().copied()))
                {
                    for row in rows {
                        add_value(&mut table, &mut ambiguous, row.id, row.text);
                    }
                }
            }
            tables.insert(locale, table);
        }
        Self { tables }
    }

    pub fn available(&self) -> impl Iterator<Item = Locale> + '_ {
        self.tables.keys().copied()
    }

    pub fn resolve(&self, locale: Locale, key: &str) -> Option<Localized<'_>> {
        let id = text_id(key);
        let get = |language| self.tables.get(&language)?.get(&id).map(String::as_str);
        if let Some(text) = get(locale) {
            return Some(Localized {
                text,
                english_fallback: false,
            });
        }
        Some(Localized {
            text: get(Locale::En)?,
            english_fallback: locale != Locale::En,
        })
    }
}

fn profile_text<R: std::io::Read + std::io::Seek>(
    archive: &mut Archive<R>,
    (row, id): Table,
) -> Option<Vec<crate::bpc::TextRow>> {
    (archive.entries.get(row)?.resource_id == id).then_some(())?;
    archive.read_text(row).ok()
}

fn bank(catalog: &Catalog, bank: u8) -> Option<PathBuf> {
    let filename = format!("ResBank_{bank:04}.bpc");
    let candidates = [
        Path::new("Client/Data").join(&filename),
        Path::new("Data").join(&filename),
    ];
    let mut matches = catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
        .map(|a| Path::new(&a.source.path))
        .filter(|p| candidates.iter().any(|q| p == q));
    let path = matches.next()?;
    matches.next().is_none().then(|| path.to_owned())
}

fn add_value(
    table: &mut HashMap<u32, String>,
    ambiguous: &mut HashSet<u32>,
    id: u32,
    text: String,
) {
    let text = text.trim();
    if text.is_empty() || ambiguous.contains(&id) {
        return;
    }
    if let Some(previous) = table.get(&id) {
        if previous != text {
            table.remove(&id);
            ambiguous.insert(id);
        }
    } else {
        table.insert(id, text.to_owned());
    }
}

/// Nichtkryptografische Spiel-ID: CRC-32, nicht reflektiert, Init und XOR-Out null.
/// Der Eingabetext wird kleingeschrieben und in UTF-8 verarbeitet.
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
    fn falls_back_per_missing_key_to_english() {
        let id = text_id("fixture");
        let tables = BTreeMap::from([
            (Locale::En, HashMap::from([(id, "English".into())])),
            (Locale::De, HashMap::new()),
            (Locale::Fr, HashMap::from([(id, "Français".into())])),
        ]);
        let texts = OriginalLocales { tables };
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
