//! Build 36731, BPC-Typ 39. In den Meandros-Texten stehen Meshname und
//! Actor-ID im selben Baustein. Namen von Entitäten sind ein eigener Bezug.
use super::*;
use std::collections::HashSet;

type Names = HashMap<u64, (String, Vec<String>)>;

pub(super) type Sets = HashMap<u64, Vec<(String, Provenance)>>;

pub(super) fn load(
    catalog: &Catalog,
    packs: &mut [(String, bpc_assets::Pack)],
    features: &mut model_features::Features,
    nodes: &mut resources::Nodes,
    bindings: &mut levels::Bindings,
) -> (Names, Sets, model_sockets::Sockets) {
    let mut sets = Sets::new();
    let mut names = Names::new();
    let mut actors = HashSet::new();
    let mut replicas = Replicators::default();
    let mut budget = 128 * 1024 * 1024;
    for (path, pack) in packs {
        let bank = source(SourceKind::Original, path, catalog.build);
        bindings.schemas(path, pack);
        for row in 0..pack.entries().len() {
            let entry = pack.entries()[row];
            if entry.kind() == 1 && entry.flags_known() {
                actors.insert(entry.resource_id);
            }
            if entry.kind() != 39 || !entry.flags_known() {
                continue;
            }
            let size = entry.unpacked_size.max(entry.stored_size());
            if size as usize > meandros::MAX_DOCUMENT || size > budget {
                continue;
            }
            budget -= size;
            if let Ok(bytes) = pack.read_once(row, 39, meandros::MAX_DOCUMENT)
                && let Some(data) = meandros::Document::parse(bytes)
            {
                let source = Provenance {
                    pointer: Some(format!("/entries/{row}")),
                    ..bank.clone()
                };
                nodes.read(&data, &source);
                features.read_mounts(&data, &source);
                parse(&data, &mut names, &mut replicas, &source, |hash, set| {
                    let entries = sets.entry(hash).or_default();
                    if entries.len() < MAX_TARGETS
                        && !entries.iter().any(|(s, _)| s.eq_ignore_ascii_case(set))
                    {
                        entries.push((set.to_owned(), source.clone()));
                    }
                });
                if entry.flags == 0x10000 + 39 {
                    bindings.collect(path, row, data);
                }
            }
        }
    }
    (features.sockets, features.animation) = replicas.player(&actors);
    let sockets = replicas.attach(&mut names, &actors);
    complete_actor_keys(&mut names, &actors);
    unique_aliases(&mut names);
    (names, sets, sockets)
}

// Eine Entität mit widersprüchlichen Meshzuordnungen ist kein Namensbeleg.
fn unique_aliases(names: &mut Names) {
    let mut unique = HashSet::new();
    let mut ambiguous = HashSet::new();
    for (_, aliases) in names.values_mut() {
        aliases.sort_by_cached_key(|s| s.to_ascii_lowercase());
        aliases.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        for alias in aliases {
            let key = alias.to_ascii_lowercase();
            if !unique.insert(key.clone()) {
                ambiguous.insert(key);
            }
        }
    }
    for (_, aliases) in names.values_mut() {
        aliases.retain(|n| !ambiguous.contains(&n.to_ascii_lowercase()));
    }
}

/// Ein kurzer Objektname kann unter mehreren Gruppen vorkommen. Nur eine
/// tatsächlich vorhandene Actor-ID bestätigt die abgeleitete Schreibweise.
/// Entitäten des anderen Objekts werden dabei nie als Verweis übernommen.
fn complete_actor_keys(names: &mut Names, actors: &HashSet<u64>) {
    let mut groups = std::collections::BTreeSet::new();
    let mut stems = std::collections::BTreeSet::new();
    for (name, _) in names.values() {
        if let Some((group, stem)) = name.strip_prefix("o_").and_then(|s| s.split_once('_'))
            && !group.is_empty()
            && !stem.is_empty()
            && !stem.contains('_')
        {
            groups.insert(group.to_ascii_lowercase());
            stems.insert(stem.to_ascii_lowercase());
        }
    }
    if groups.len().saturating_mul(stems.len()) > 50_000 {
        return;
    }
    for group in groups {
        for stem in &stems {
            let key = format!("o_{group}_{stem}");
            let id = bpc_crc::crc64(key.as_bytes(), 0);
            if actors.contains(&id) {
                names.entry(id).or_insert_with(|| (key, Vec::new()));
            }
        }
    }
}

/// Die Vorlage und ihre Nutzer können in verschiedenen Archiven liegen.
/// Die CRC32 verweist auf eine Entität, die CRC64 auf deren Mesh.
#[derive(Default)]
struct Replicators {
    templates: HashMap<u32, Option<(String, u64)>>,
    users: HashSet<(String, u32)>,
    animations: HashMap<u32, Option<(String, Provenance)>>,
    sockets: model_sockets::Collector,
    by_template: model_sockets::Collector,
}

impl Replicators {
    fn template(
        &mut self,
        prefix: &str,
        mut lines: std::str::Lines<'_>,
        source: &Provenance,
    ) -> Option<()> {
        let fields = lines.clone();
        let name = owner(prefix, 30)?;
        if lines.next()? != "0x117d58de"
            || lines.next()? != prefix.lines().next_back()?.trim_end_matches('\r')
            || lines.next()? != "0xf00965f2"
        {
            return None;
        }
        // Länge der Customisable Prop und Abstand zum zweiten Baustein.
        let distance = match lines.next()?.trim_end_matches([' ', '\0']) {
            "149" => 123,
            "109" => 93,
            "211" => 185,
            "156" => 140,
            _ => return None,
        };
        if lines.nth(distance - 7)? != "19" {
            return None;
        }
        let instance = lines.next()?;
        if lines.next()? != "\"Entity Mesh\" 1" || lines.clone().nth(1)? != instance {
            return None;
        }
        let (actor, _, animation) = mesh(lines)?;
        let key = crate::bpc_assets::key(name);
        if let Some(set) = animation {
            self.animations
                .entry(key)
                .and_modify(|previous| {
                    if previous
                        .as_ref()
                        .is_some_and(|(s, _)| !s.eq_ignore_ascii_case(set))
                    {
                        *previous = None;
                    }
                })
                .or_insert_with(|| Some((set.to_owned(), source.clone())));
        }
        self.by_template
            .read(key.into(), name, fields.clone(), source);
        self.sockets.read(actor, name, fields, source);
        self.templates
            .entry(key)
            .and_modify(|v| {
                if v.as_ref()
                    .is_some_and(|(s, a)| !s.eq_ignore_ascii_case(name) || *a != actor)
                {
                    *v = None;
                }
            })
            .or_insert_with(|| Some((name.to_owned(), actor)));
        Some(())
    }

    fn user(&mut self, prefix: &str, mut lines: std::str::Lines<'_>) -> Option<()> {
        let mut previous = prefix.lines().rev();
        if lines.next()? != "0xd6261277"
            || lines.next()? != previous.next()?.trim_end_matches('\r')
            || previous.next()? != "1"
            || lines.next()? != "0xecb13c6b"
        {
            return None;
        }
        let target = match lines.next()?.trim_end_matches([' ', '\0']) {
            "2" => lines.next()?,
            "5" if lines.next()?.trim_end_matches([' ', '\0']) == "2"
                && lines.next()? == "0x634949b3" =>
            {
                let value = lines.next()?;
                (lines.next()? == "-1").then_some(value)?
            }
            _ => return None,
        };
        let key = meandros::hex(target.strip_suffix(" 0")?)?;
        // Der Replikator kann hinter anderen Komponenten stehen. Die vier
        // Maskenfelder beginnen 23 Zeilen nach dem Namen des Entitätskopfs.
        let mut previous = previous.take(510).enumerate();
        while let Some((i, line)) = previous.next() {
            if line.starts_with('#') || line.starts_with("sector ") {
                return None;
            }
            if line != "0x0000000f" {
                continue;
            }
            if previous.next()?.1 != "0x00000fff"
                || previous.next()?.1 != "0x00ffffff"
                || previous.next()?.1 != "1 64"
            {
                return None;
            }
            let name = owner(prefix, i + 29)?;
            self.users.insert((name.to_owned(), key));
            return Some(());
        }
        None
    }

    // Mehrere Vorlagen können dasselbe Skelett verwenden. Der Replikator
    // von Player nennt die konkrete Vorlage für die Spieler-Körper.
    fn player(&mut self, actors: &HashSet<u64>) -> (Value, Option<(String, Provenance)>) {
        let keys: HashSet<u64> = self
            .users
            .iter()
            .filter_map(|(name, key)| {
                let (_, actor) = self.templates.get(key)?.as_ref()?;
                (name.eq_ignore_ascii_case("Player") && actors.contains(actor))
                    .then_some(u64::from(*key))
            })
            .collect();
        if keys.len() != 1 {
            return (Value::Null, None);
        }
        let animation = keys
            .iter()
            .next()
            .and_then(|&id| self.animations.remove(&(id as u32)))
            .flatten();
        let sockets = std::mem::take(&mut self.by_template).finish(&keys);
        (serde_json::json!(sockets.values().next()), animation)
    }

    fn attach(self, names: &mut Names, actors: &HashSet<u64>) -> model_sockets::Sockets {
        for (name, key) in self.users {
            if let Some(Some((_, id))) = self.templates.get(&key)
                && actors.contains(id)
                && let Some((model, aliases)) = names.get_mut(id)
                && !model.is_empty()
            {
                aliases.push(name);
            }
        }
        self.sockets.finish(actors)
    }
}

fn parse(
    data: &meandros::Document,
    names: &mut Names,
    replicas: &mut Replicators,
    source: &Provenance,
    mut link: impl FnMut(u64, &str),
) {
    for (prefix, record) in data.records() {
        let mut lines = record.lines();
        let Some(kind) = lines.next() else { continue };
        if names.len() >= 20_000 {
            return;
        }
        let prop = kind == "\"CustomPropAnimationManager\" 1";
        let (id, model) = match kind {
            "\"Customisable Prop\" 1" => {
                if replicas.templates.len() < 20_000 {
                    replicas.template(prefix, lines, source);
                }
                continue;
            }
            "\"Behaviour Replicator\" 1" => {
                if replicas.users.len() < 20_000 {
                    replicas.user(prefix, lines);
                }
                continue;
            }
            "\"Entity Mesh\" 1"
            | "\"Behaviour Prop Part\" 1"
            | "\"ec_stock_prop_behaviour\" 1"
            | "\"TorchFlameProp\" 1" => {
                let Some((hash, name, set)) = mesh(lines) else {
                    continue;
                };
                if let Some(set) = set {
                    link(hash, set);
                }
                (hash, name)
            }
            _ if prop => {
                let Some(id) = prop_actor(lines) else {
                    continue;
                };
                (id, "")
            }
            // Ein zweites Feld enthält teils einen eigenen Actor. Erst der
            // Abgleich mit der ID aus dem BPC-Index bestätigt diesen Namen.
            _ if kind.starts_with("\"o_") => {
                if let Some(name) = kind.strip_suffix(" 2").and_then(quoted) {
                    let id = crate::bpc_assets::id(name);
                    names
                        .entry(id)
                        .or_insert_with(|| (name.to_owned(), Vec::new()));
                }
                continue;
            }
            _ if kind.starts_with("\"a_") => {
                if let Some(set) = kind.strip_suffix(" 2").and_then(quoted)
                    && let Some(s) = set
                        .strip_prefix("a_")
                        .and_then(|s| s.strip_suffix("_anims"))
                {
                    let name = format!("o_{s}");
                    let id = crate::bpc_assets::id(&name);
                    names.entry(id).or_insert_with(|| (name, Vec::new()));
                }
                continue;
            }
            _ => continue,
        };
        let (key, aliases) = names
            .entry(id)
            .or_insert_with(|| (model.to_owned(), Vec::new()));
        if !prop && !key.eq_ignore_ascii_case(model) {
            key.clear();
            aliases.clear();
            continue;
        }
        // Nur den direkten Entitätskopf übernehmen. Bei verschachtelten
        // Komponenten könnte eine andere Zeichenkette vor dem Baustein stehen.
        let alias = match owner(prefix, 30) {
            None if prop => owner(prefix, 39),
            None => drop_icon_owner(prefix, model),
            other => other,
        };
        if let Some(alias) = alias
            && aliases.len() < 256
        {
            aliases.push(alias.to_owned());
        }
    }
}

/// Bei einer verschachtelten Icon-Variante müssen Modell, Besitzer
/// und die übergeordnete Drop-Entität im selben Baustein übereinstimmen.
fn drop_icon_owner<'a>(prefix: &'a str, model: &str) -> Option<&'a str> {
    let name = model.strip_prefix("o_drop_")?.to_ascii_lowercase();
    let (stem, variant) = name.split_once("_icon_")?;
    let child = owner(prefix, 39)?;
    let parent = quoted(prefix.lines().rev().nth(17)?)?;
    (child.eq_ignore_ascii_case(&model[2..])
        && !stem.is_empty()
        && !variant.is_empty()
        && parent.eq_ignore_ascii_case(&format!("drop_{stem}_{variant}")))
    .then_some(child)
}

fn owner(prefix: &str, distance: usize) -> Option<&str> {
    let mut previous = prefix.lines().rev().skip(distance - 4);
    if previous.next() != Some("1") || previous.next() != Some("0") || previous.next() != Some("1")
    {
        return None;
    }
    quoted(previous.next()?)
}

use meandros::direct_id as actor_id;

/// Bei Effektobjekten ist nur der Besitzer belegt, kein eigener Meshname.
pub(super) fn prop_actor(mut lines: std::str::Lines<'_>) -> Option<u64> {
    let fields: usize = lines.nth(3)?.trim_end_matches([' ', '\0']).parse().ok()?;
    let count: usize = lines.next()?.parse().ok()?;
    if !(1..=64).contains(&count) || fields != 7 + count * 8 {
        return None;
    }
    for _ in 0..count {
        if lines.next()? != "\"PropNode\" 1" {
            return None;
        }
        lines.nth(4)?;
    }
    actor_id(lines.nth(3)?)
}

pub(super) fn quoted(line: &str) -> Option<&str> {
    let name = line.strip_prefix('"')?.strip_suffix('"')?;
    (!name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_ -".contains(&c)))
    .then_some(name)
}

pub(super) fn mesh(mut lines: std::str::Lines<'_>) -> Option<(u64, &str, Option<&str>)> {
    // Kompakte und ausführliche Variante. Zeilennummern ab Komponentenname.
    let (actor, lod) = match lines.nth(3)?.trim_end_matches([' ', '\0']) {
        "44" => (13, 41),
        "71" => (13, 62),
        "149" => (31, 140),
        "107" if lines.clone().next()?.trim_end() == "0x00000029" => (13, 90),
        "107" => (31, 104),
        "205" => (31, 188),
        "53" => (13, 48),
        "121" => (31, 116),
        "13" => (13, 21),
        "36" => (31, 44),
        _ => return None,
    };
    let id = actor_id(lines.nth(actor - 5)?)?;
    let levels: usize = lines.nth(lod - actor - 1)?.parse().ok()?;
    if !(1..=16).contains(&levels) {
        return None;
    }
    let name = quoted(lines.nth(levels + 3)?.strip_suffix("\t0")?)?;
    // Hinter dem Modellnamen und einem optionalen Textfeld folgt der
    // Schlüssel des Animationssatzes. Ein gültiger Actor mit Clips ist
    // zusätzlich nötig, bevor der Katalog die Verknüpfung übernimmt.
    let set = lines
        .nth(1)
        .and_then(|line| line.strip_suffix(" 2"))
        .and_then(quoted)
        .filter(|s| s.starts_with("a_"));
    (name.starts_with("o_") && crate::bpc_assets::id(name) == id).then_some((id, name, set))
}
