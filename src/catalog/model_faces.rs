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
    pub(super) fn read(&mut self, data: &super::meandros::Document) {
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

pub(super) fn collect(
    data: &super::meandros::Document,
    mut found: impl FnMut(u64, [u64; 3], &str),
) {
    for record in data.named("Eye_").take(20_000) {
        if let Some((profile, [diffuse, _, mask, iris, env])) = eye(record.lines()) {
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
        *slot = super::meandros::direct_id(lines.next()?)?;
    }
    if detailed && lines.next()? != "-1" {
        return None;
    }
    Some((name, ids))
}
