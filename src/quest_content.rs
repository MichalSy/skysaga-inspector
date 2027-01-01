//! Titel und Beschreibungen aus den Typ-4-Tabellen und den Typ-39-Verweisen.
use crate::{
    Asset, AssetKind, AssetStatus, Provenance, SourceKind,
    bpc::TextRow,
    bpc_assets::Resource,
    original_locale::{Locale, OriginalLocales, text_id},
};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::Path,
};

const MAX_LOCALIZATION_BYTES: u64 = 8 * 1024 * 1024;

/// Optionale Nutzerdatei: flaches JSON-Objekt mit exakten Schlüsseln und Textwerten.
/// Kein Originalformat. Item-Texte können mit `item:<Ressourcen-ID>` und
/// `item-description:<Ressourcen-ID>` ausdrücklich hinterlegt werden.
#[derive(Debug, Default)]
pub struct Localizations(HashMap<String, String>);

impl Localizations {
    pub fn load(path: &Path) -> io::Result<Self> {
        Self::parse(&crate::local::read_selected(path, MAX_LOCALIZATION_BYTES)?)
    }

    fn parse(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_LOCALIZATION_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Übersetzungsdatei ist größer als 8 MiB",
            ));
        }
        let bytes = crate::local::without_bom(bytes);
        serde_json::from_slice(bytes)
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
    }
}

// Bei gleichem Suffix und gleicher Länge hängt die Differenz der zwei
// Spiel-IDs nur von den Präfixen ab. Die Titel- und Beschreibungszeile
// müssen außerdem in der identifizierten Tabelle aufeinanderfolgen.
pub(crate) fn collect(
    quests: &mut Vec<Asset>,
    table: &Resource,
    rows: &[TextRow],
    build: Option<u32>,
) {
    if !quests.is_empty()
        || build != Some(crate::REFERENCE_BUILD)
        || !rows
            .iter()
            .any(|r| r.id == text_id("CHALLENGE_NAME_BLACKSMITH_CRAFT_RESOURCE"))
    {
        return;
    }
    let mut delta = text_id("CHALLENGE_NAME_") ^ text_id("CHALLENGE_DESC_");
    let deltas: HashSet<_> = (1..=256)
        .map(|_| {
            delta = crate::bpc_crc::crc32(&[0], delta);
            delta
        })
        .collect();
    let mut seen = HashSet::new();
    for pair in rows.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if !deltas.contains(&(a.id ^ b.id)) || !seen.insert((a.id, b.id)) {
            continue;
        }
        let title = format!("0x{:08X}", a.id);
        quests.push(Asset {
            id:format!("bpc-quest-text:{:08X}:{:08X}",a.id,b.id),
            key:title.clone(), name:title, kind:AssetKind::Quest,
            status:AssetStatus::Metadata, references: vec![], size_bytes:None,
            source:Provenance {
                kind:SourceKind::Original, path:table.path.clone(), build,
                pointer:Some(format!("/entries/{}/rows/{}",table.row,a.row)),
            },
            data:Some(json!({"title_id":a.id, "description_id":b.id, "description_row":b.row, "pairing":"adjacent_challenge_ids"})),
        });
    }
}

pub struct Content {
    pub title: String,
    pub description: Option<String>,
    pub lore: Option<String>,
    pub english_fallback: bool,
}

impl Content {
    pub fn read(
        a: &Asset,
        texts: &OriginalLocales,
        language: Locale,
        custom: Option<&Localizations>,
    ) -> Option<Self> {
        let quest = a.kind == AssetKind::Quest;
        if !quest && a.kind != AssetKind::Resource {
            return None;
        }
        let data = a.data.as_ref()?;
        let mut fallback = false;
        let mut field = |names: &[&str], custom_key: &str, title: bool| {
            if let Some(value) = custom.and_then(|m| m.get(&format!("{custom_key}:{}", a.key))) {
                return Some(value.to_owned());
            }
            for locale in [language, Locale::En] {
                for &name in names {
                    let Some(id) = data[name].as_u64().and_then(|v| u32::try_from(v).ok()) else {
                        continue;
                    };
                    let Some(raw) = texts.exact(locale, id) else {
                        continue;
                    };
                    let text = if title && !quest {
                        material_neutral_name(raw)
                    } else {
                        expand(raw, texts, locale, custom)
                    };
                    if !text.is_empty() {
                        fallback |= locale != language;
                        return Some(text);
                    }
                }
            }
            None
        };
        let (title, description, lore) = if quest {
            (
                field(&["title_id"], "quest", true),
                field(&["description_id"], "quest-description", false),
                None,
            )
        } else {
            (
                field(&["m_nameWithNoMaterials", "m_name"], "item", true),
                field(
                    &["m_descriptionWithNoMaterials", "m_description"],
                    "item-description",
                    false,
                ),
                field(&["m_loreWithNoMaterials", "m_lore"], "item-lore", false),
            )
        };
        Some(Self {
            title: title.unwrap_or_else(|| a.key.clone()),
            description,
            lore,
            english_fallback: fallback,
        })
    }
}

// Nur explizite Verweise ersetzen. Mengen und andere Laufzeitwerte
// bleiben sichtbar, wenn sie in den Sprachtabellen fehlen.
fn expand(
    raw: &str,
    texts: &OriginalLocales,
    locale: Locale,
    custom: Option<&Localizations>,
) -> String {
    let mut out = clean_text(raw);
    for _ in 0..8 {
        let mut updated = String::new();
        let mut rest = out.as_str();
        while let Some((before, token)) = rest.split_once('{') {
            let Some((token, after)) = token.split_once('}') else {
                break;
            };
            updated.push_str(before);
            let name = token.strip_prefix("string:").unwrap_or(token);
            let value = custom.and_then(|c| c.get(name)).or_else(|| {
                token
                    .strip_prefix("string:")
                    .and_then(|key| texts.resolve(locale, key))
                    .map(|v| v.text)
            });
            if let Some(text) = value {
                updated.push_str(&clean_text(text));
            } else {
                updated.push('{');
                updated.push_str(token);
                updated.push('}');
            }
            if updated.len() > 32768 {
                return out;
            }
            rest = after;
        }
        updated.push_str(rest);
        if out == updated || updated.len() > 32768 {
            break;
        }
        out = updated;
    }
    out
}

pub fn resource_text_keys(resource: &str, field: &str) -> [String; 2] {
    [
        format!("RESOURCE_{field}_{resource}_NO_MATERIALS"),
        format!("RESOURCE_{field}_{resource}"),
    ]
}

fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|&c| c != char::from_u32(0x200b).unwrap() && c != char::from_u32(0xfeff).unwrap())
        .collect()
}

pub fn material_neutral_name(text: &str) -> String {
    let text = clean_text(text)
        .replace("{primaryMaterialName}", "")
        .replace("{secondaryMaterialName}", "");
    let text = text.trim_matches(|c: char| c.is_whitespace() || c == '-');
    if text.contains('{') {
        return String::new();
    }
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| format!("{}{}", first.to_uppercase(), chars.as_str()))
        .unwrap_or_default()
}
