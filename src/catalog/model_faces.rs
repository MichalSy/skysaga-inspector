//! Texturverweise der Eye-Komponenten in Meandros-Dokumenten (Typ 39, Build 36731).
//! Mehrere Profile teilen sich die Grundtextur, aber nicht unbedingt die Iris.
use super::model_entities::quoted;
use std::collections::BTreeMap;

type Variants = BTreeMap<String, Option<[u64; 3]>>;

#[derive(Default)]
pub(super) struct Profiles {
    by_diffuse: BTreeMap<u64, Variants>,
}

impl Profiles {
    pub(super) fn read(&mut self, data: &[u8]) {
        collect(data, |diffuse, layers, name| {
            if self.by_diffuse.len() >= 4096 || name.len() > 256 {
                return;
            }
            let profiles = self.by_diffuse.entry(diffuse).or_default();
            if profiles.len() >= 128 {
                return;
            }
            profiles
                .entry(name.to_owned())
                .and_modify(|previous| {
                    if *previous != Some(layers) {
                        *previous = None;
                    }
                })
                .or_insert(Some(layers));
        });
    }

    /// Varianten einer Augenform können verschiedene Iristexturen haben.
    /// Bei Mehrfachbelegung den Stamm aus dem Entitätsnamen abgleichen.
    pub(super) fn find(&self, diffuse: u64, entities: &[String]) -> Option<(&str, [u64; 3])> {
        let profiles = self.by_diffuse.get(&diffuse)?;
        let mut best = None;
        let mut score = 0;
        for (profile, pair) in profiles {
            let Some(layers) = pair else { continue };
            let mut fields = profile.split('_').skip(1);
            let tribe = fields.next()?;
            let gender = fields
                .next()
                .unwrap_or("")
                .trim_end_matches(|c: char| c.is_ascii_digit());
            let rank = entities
                .iter()
                .filter_map(|entity| {
                    let mut words = entity.split_whitespace().rev();
                    if !words.next()?.eq_ignore_ascii_case(tribe) {
                        return None;
                    }
                    Some(1 + usize::from(words.next()?.eq_ignore_ascii_case(gender)))
                })
                .max()
                .unwrap_or(0);
            if rank > score || profiles.len() == 1 {
                best = Some((profile.as_str(), *layers));
                score = rank;
            } else if rank == score {
                best = None;
            }
        }
        best
    }
}

pub(super) fn collect(data: &[u8], mut found: impl FnMut(u64, [u64; 3], &str)) {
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
    for (at, _) in text.match_indices("\n\"Eye_").take(20_000) {
        if let Some((profile, [diffuse, _, mask, iris, env])) = eye(text[at + 1..].lines()) {
            found(diffuse, [mask, iris, env], profile);
        }
    }
}

// Grundfarbe, Normalen, Formmaske, Iris und Umgebung in beiden Formaten.
const FIELDS: [&str; 5] = [
    "0x147749c1",
    "0x766fc74b",
    "0x23851ad2",
    "0xb026ffee",
    "0x88247ee8",
];

fn eye(mut lines: std::str::Lines<'_>) -> Option<(&str, [u64; 5])> {
    let name = quoted(lines.next()?)?;
    if name.strip_prefix("Eye_")?.trim().is_empty()
        || !lines.by_ref().take(3).eq(["1", "0", "1"])
        || lines.nth(19)? != "1 64"
        || lines.nth(4)? != "1"
    {
        return None;
    }
    let owner = lines.next()?;
    let key = owner.strip_prefix("0x")?;
    if key.len() != 8
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
        || key == "00000000"
        || !lines
            .by_ref()
            .take(4)
            .eq(["\"Eye\" 1", "0x782edcf4", owner, "0x95a369c9"])
    {
        return None;
    }
    let detailed = match lines.next()?.trim_end_matches([' ', '\0']) {
        "15" => false,
        "26" => true,
        _ => return None,
    };
    let mut ids = [0; 5];
    for (slot, field) in ids.iter_mut().zip(FIELDS) {
        if detailed
            && (lines.next()?.trim_end_matches([' ', '\0']) != "3" || lines.next()? != field)
        {
            return None;
        }
        let hex = lines.next()?.strip_prefix("0x")?.strip_suffix(" 7 2")?;
        if hex.len() != 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *slot = u64::from_str_radix(hex, 16).ok().filter(|&v| v != 0)?;
    }
    if detailed && lines.next()? != "-1" {
        return None;
    }
    Some((name, ids))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(detailed: bool) -> String {
        let mut lines = vec!["0"; 29];
        lines[..4].copy_from_slice(&["\"Eye_Sample\"", "1", "0", "1"]);
        lines[23] = "1 64";
        lines[28] = "1";
        lines.extend([
            "0x0000beef",
            "\"Eye\" 1",
            "0x782edcf4",
            "0x0000beef",
            "0x95a369c9",
        ]);
        lines.push(if detailed { "26   \0" } else { "15   \0" });
        let mut data = format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"));
        for (i, field) in FIELDS.iter().enumerate() {
            if detailed {
                data.push_str(&format!("\r\n3    \0\r\n{field}"));
            }
            data.push_str(&format!("\r\n0x{:016x} 7 2", i + 1));
        }
        if detailed {
            data.push_str("\r\n-1");
        }
        data
    }

    #[test]
    fn shared_eyes_need_a_matching_entity() {
        let mut eyes = Profiles::default();
        eyes.by_diffuse.insert(
            4,
            BTreeMap::from([
                ("Eye_North_Female01".into(), Some([1, 2, 3])),
                ("Eye_South_Fem".into(), Some([1, 4, 3])),
            ]),
        );
        assert!(eyes.find(4, &[]).is_none());
        let entities = ["Part Female South".into()];
        assert_eq!(eyes.find(4, &entities).unwrap().1, [1, 4, 3]);
        let entities = ["Part Female North".into(), "Part Female South".into()];
        assert_eq!(eyes.find(4, &entities).unwrap().1, [1, 2, 3]);
    }

    #[test]
    fn both_forms_preserve_profile_and_texture_roles() {
        for detailed in [false, true] {
            let mut ids = Vec::new();
            collect(document(detailed).as_bytes(), |d, layers, name| {
                assert_eq!(name, "Eye_Sample");
                ids.push((d, layers));
            });
            assert_eq!(ids, [(1, [3, 4, 5])]);
        }
    }

    #[test]
    fn rejects_wrong_owner_swapped_fields_and_incomplete_textures() {
        let data = document(true);
        for (from, to) in [
            ("Meandros Editor", "Other"),
            ("0x0000beef", "0x0000dead"),
            ("0x23851ad2", "0xb026ffee"),
            ("0004 7 2", "0000 7 2"),
            ("0005 7 2", "0005 7 0"),
            ("26   ", "15   "),
        ] {
            collect(data.replacen(from, to, 1).as_bytes(), |_, _, _| panic!());
        }
        let compact = document(false);
        collect(&compact.as_bytes()[..compact.len() - 3], |_, _, _| panic!());
    }
}
