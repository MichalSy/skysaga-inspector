//! Build 36731, BPC-Typ 39. In den Meandros-Texten stehen Meshname und
//! Actor-ID im selben Baustein. Namen von Entitäten sind ein eigener Bezug.
use super::*;
use std::collections::HashSet;

type Names = HashMap<u64, (String, Vec<String>)>;

pub(super) type Sets = HashMap<u64, Vec<(String, Provenance)>>;

pub(super) fn load(
    catalog: &Catalog,
    root: &Path,
    features: &mut model_features::Features,
    text_keys: &mut model_text_keys::Original,
) -> (Names, Sets, model_sockets::Sockets) {
    let mut sets = Sets::new();
    let mut names = Names::new();
    let mut actors = HashSet::new();
    let mut replicas = Replicators::default();
    let mut budget = 128 * 1024 * 1024;
    for bank in catalog
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Container)
    {
        let Ok(mut pack) = bpc::Archive::open(&root.join(&bank.source.path)) else {
            continue;
        };
        for row in 0..pack.entries.len() {
            let entry = pack.entries[row];
            if entry.kind() == 1 && entry.flags_known() {
                actors.insert(entry.resource_id);
            }
            if entry.kind() != 39 || !entry.flags_known() {
                continue;
            }
            let size = entry.unpacked_size.max(entry.stored_size());
            if size > 16 * 1024 * 1024 || size > budget {
                continue;
            }
            budget -= size;
            if let Ok(data) = pack.read_payload(row) {
                text_keys.read(&data);
                features.read_mounts(&data, &bank.source, row);
                let source = Provenance {
                    pointer: Some(format!("/entries/{row}")),
                    ..bank.source.clone()
                };
                parse(&data, &mut names, &mut replicas, &source, |hash, set| {
                    let entries = sets.entry(hash).or_default();
                    if entries.len() < MAX_TARGETS
                        && !entries.iter().any(|(s, _)| s.eq_ignore_ascii_case(set))
                    {
                        entries.push((set.to_owned(), source.clone()));
                    }
                });
            }
        }
    }
    (features.characters.sockets, features.characters.animation) = replicas.player(&actors);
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
        let key = bpc_crc::crc32(name.to_ascii_lowercase().as_bytes(), 0);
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
        let digits = target.strip_prefix("0x")?.strip_suffix(" 0")?;
        if digits.len() != 8 {
            return None;
        }
        let key = u32::from_str_radix(digits, 16).ok()?;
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
    data: &[u8],
    names: &mut Names,
    replicas: &mut Replicators,
    source: &Provenance,
    mut link: impl FnMut(u64, &str),
) {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if !text.starts_with("# exported ")
        || !text
            .lines()
            .take(6)
            .any(|line| line.contains("Meandros Editor"))
    {
        return;
    }
    for (at, _) in text.match_indices("\n\"").take(250_000) {
        let mut lines = text[at + 1..].lines();
        let Some(kind) = lines.next() else { continue };
        if names.len() >= 20_000 {
            return;
        }
        let prop = kind == "\"CustomPropAnimationManager\" 1";
        let (id, model) = match kind {
            "\"Customisable Prop\" 1" => {
                if replicas.templates.len() < 20_000 {
                    replicas.template(&text[..at], lines, source);
                }
                continue;
            }
            "\"Behaviour Replicator\" 1" => {
                if replicas.users.len() < 20_000 {
                    replicas.user(&text[..at], lines);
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
                    let id = bpc_crc::crc64(name.to_ascii_lowercase().as_bytes(), 0);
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
                    let id = bpc_crc::crc64(name.to_ascii_lowercase().as_bytes(), 0);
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
        let prefix = &text[..at];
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

fn actor_id(line: &str) -> Option<u64> {
    let id = line.strip_prefix("0x")?.strip_suffix(" 7 2")?;
    if id.len() != 16 {
        return None;
    }
    u64::from_str_radix(id, 16).ok().filter(|&id| id != 0)
}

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
    (name.starts_with("o_") && bpc_crc::crc64(name.to_ascii_lowercase().as_bytes(), 0) == id)
        .then_some((id, name, set))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_direct(data: &[u8], names: &mut Names, link: impl FnMut(u64, &str)) {
        parse(
            data,
            names,
            &mut Replicators::default(),
            &source(SourceKind::Original, "sample", None),
            link,
        );
    }

    fn template_document(actor: u64) -> String {
        let mut lines = vec!["0"; 30 + 123];
        lines[..4].copy_from_slice(&["\"Fixture\"", "1", "0", "1"]);
        lines[29..35].copy_from_slice(&[
            "0x0000000a",
            "\"Customisable Prop\" 1",
            "0x117d58de",
            "0x0000000a",
            "0xf00965f2",
            "149     \0",
        ]);
        lines[151..].copy_from_slice(&["19", "0x0000000b"]);
        let mesh = document(actor, "1");
        lines.extend(mesh.lines().skip(31));
        lines[155] = "0x0000000b";
        format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"))
    }

    fn replica_document(key: u32, detailed: bool) -> String {
        let mut lines = vec!["0"; 23];
        lines[..4].copy_from_slice(&["\"Sample\"", "1", "0", "1"]);
        lines.extend([
            "1 64",
            "0x00ffffff",
            "0x00000fff",
            "0x0000000f",
            "1",
            "1",
            "0x00000042",
            "\"Behaviour Replicator\" 1",
            "0xd6261277",
            "0x00000042",
            "0xecb13c6b",
        ]);
        let target = format!("0x{key:08x} 0");
        if detailed {
            lines.extend(["5     \0", "2     \0", "0x634949b3", &target, "-1"]);
        } else {
            lines.extend(["2     \0", &target]);
        }
        format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"))
    }

    #[test]
    fn links_verified_replicas_across_banks_in_either_order() {
        let key = bpc_crc::crc32(b"fixture", 0);
        let actor = bpc_crc::crc64(b"o_utensil_cup", 0);
        let src = source(SourceKind::Original, "example", None);
        let base = template_document(actor);
        for detailed in [false, true] {
            let user = replica_document(key, detailed);
            let mut names = Names::new();
            let mut replicas = Replicators::default();
            for doc in [&user, &base, &user] {
                parse(doc.as_bytes(), &mut names, &mut replicas, &src, |_, _| {});
            }
            replicas.attach(&mut names, &HashSet::from([actor]));
            assert_eq!(names[&actor].1, ["Sample"]);
        }
    }

    #[test]
    fn player_uses_only_sockets_from_the_replicated_template() {
        let id = bpc_crc::crc64(b"o_utensil_cup", 0);
        let key = bpc_crc::crc32(b"fixture", 0);
        let source = source(SourceKind::Original, "example", None);
        let mut lines: Vec<_> = template_document(id).lines().map(str::to_owned).collect();
        lines[36] = "5".into();
        for i in 0..5 {
            let start = 37 + i * 12;
            lines[start] = "\"Attachment Locations DTH\" 1".into();
            lines[start + 5] = "1".into();
            lines[start + 6] = "\"Attachment Location DTH\" 1".into();
            let location = bpc_crc::crc32(format!("loc{i}").as_bytes(), 0);
            lines[start + 11] = format!("0x{location:08x} 0");
        }
        lines.extend(["\"\"".to_owned(), "\"a_fixture_anims\" 2".to_owned()]);
        let mut loc = ["0"; 31];
        loc[0] = "\"Loc0\"";
        loc[3] = "1";
        loc[20..26].copy_from_slice(&["1", "\"Fixture\"", "\"head\"", "1", "1", "1"]);
        lines.extend(loc.map(str::to_owned));
        let mut replicas = Replicators::default();
        let mut names = Names::new();
        for doc in [
            lines.join("\n"),
            replica_document(key, true).replace("Sample", "Player"),
        ] {
            parse(
                doc.as_bytes(),
                &mut names,
                &mut replicas,
                &source,
                |_, _| {},
            );
        }
        assert!(replicas.player(&HashSet::new()).0.is_null());
        let (sockets, animation) = replicas.player(&HashSet::from([id]));
        assert_eq!(animation.unwrap().0, "a_fixture_anims");
        assert_eq!(sockets["HeadTop"]["joint"], "head");
        assert_eq!(sockets["HeadTop"]["entity"], "Fixture");
        assert!(sockets["Tail"].is_null());
    }

    #[test]
    fn rejects_wrong_replica_keys_or_instances_and_ambiguous_aliases() {
        let key = bpc_crc::crc32(b"fixture", 0);
        let actor = bpc_crc::crc64(b"o_utensil_cup", 0);
        let src = source(SourceKind::Original, "example", None);
        let base = template_document(actor);
        let user = replica_document(key, true);
        for (doc, target) in [
            (replica_document(key ^ 1, false), base.clone()),
            (user.replacen("0x00000042", "0x00000043", 1), base.clone()),
            (user.clone(), base.replacen("0x0000000b", "0x0000000c", 1)),
            (user.replace("0x634949b3", "0x12345678"), base.clone()),
        ] {
            let mut names = Names::new();
            let mut replicas = Replicators::default();
            for text in [target, doc] {
                parse(text.as_bytes(), &mut names, &mut replicas, &src, |_, _| {});
            }
            replicas.attach(&mut names, &HashSet::from([actor]));
            assert!(names[&actor].1.is_empty());
        }
        let mut names = Names::from([
            (actor, ("base".into(), vec!["Sample".into()])),
            (1, ("other".into(), vec!["sample".into()])),
        ]);
        unique_aliases(&mut names);
        assert!(names.values().all(|(_, names)| names.is_empty()));
    }

    fn document(id: u64, count: &str) -> String {
        let mut lines = vec!["0"; 30 + 47];
        lines[0] = "\"Test_Cup\"";
        lines[1] = "1";
        lines[3] = "1";
        lines[30] = "\"Entity Mesh\" 1";
        lines[34] = "44      \0";
        let number = format!("0x{id:016x} 7 2");
        lines[43] = &number;
        lines[71] = count;
        lines[76] = "\"o_utensil_cup\"\t0";
        format!("# exported by Meandros Editor\r\n{}", lines.join("\r\n"))
    }

    #[test]
    fn validates_nested_icon_variant_and_parent() {
        let mut lines = ["0"; 39];
        lines[0] = "\"drop_Sample_Icon_B\"";
        lines[1] = "1";
        lines[3] = "1";
        lines[21] = "\"drop_Sample_B\"";
        let prefix = lines.join("\n");
        assert_eq!(
            drop_icon_owner(&prefix, "o_drop_sample_icon_b"),
            Some("drop_Sample_Icon_B")
        );
        assert!(drop_icon_owner(&prefix, "o_drop_Sample_Icon_C").is_none());
        lines[21] = "\"drop_Other_B\"";
        assert!(drop_icon_owner(&lines.join("\n"), "o_drop_Sample_Icon_B").is_none());
    }

    #[test]
    fn confirms_both_name_and_actor_id() {
        let id = bpc_crc::crc64(b"o_utensil_cup", 0);
        let mut names = Names::new();
        parse_direct(document(id, "1").as_bytes(), &mut names, |_, _| {});
        assert_eq!(names[&id].0, "o_utensil_cup");
        assert_eq!(names[&id].1, ["Test_Cup"]);
    }

    #[test]
    fn links_the_set_only_to_the_verified_model() {
        let id = bpc_crc::crc64(b"o_utensil_cup", 0);
        let mut names = Names::new();
        let mut sets = Vec::new();
        for candidate in [id, id ^ 1] {
            let text = format!("{}\n\"\"\n\"a_sample_anims\" 2", document(candidate, "1"));
            parse_direct(text.as_bytes(), &mut names, |hash, set| {
                sets.push((hash, set.to_owned()))
            });
        }
        assert_eq!(sets, [(id, "a_sample_anims".to_owned())]);
    }

    #[test]
    fn rejects_conflicts_truncation_and_invalid_lod_count() {
        let id = bpc_crc::crc64(b"o_utensil_cup", 0);
        let mut names = Names::new();
        parse_direct(document(id ^ 1, "1").as_bytes(), &mut names, |_, _| {});
        parse_direct(document(id, "9999").as_bytes(), &mut names, |_, _| {});
        let text = document(id, "1");
        parse_direct(&text.as_bytes()[..text.len() - 5], &mut names, |_, _| {});
        assert!(names.is_empty());
    }

    #[test]
    fn prop_uses_only_validated_owner_and_actor_reference() {
        let component = "0\n0\n0\n15      \0\n1\n\"PropNode\" 1\n0\n0\n0\n2       \0\n0\n0\n1\n0.1\n0x000000000000003a 7 2";
        assert_eq!(prop_actor(component.lines()), Some(58));
        assert_eq!(
            prop_actor(component.replace("PropNode", "Other").lines()),
            None
        );
        assert_eq!(prop_actor(component.replace("15 ", "23 ").lines()), None);
        assert_eq!(prop_actor(component.replace("7 2", "7 0").lines()), None);
    }

    #[test]
    fn derived_groups_require_an_actor_and_do_not_copy_owners() {
        let mut names = Names::from([
            (1, ("o_kitchen_spoon".into(), vec!["Fixture".into()])),
            (2, ("o_wood_plate".into(), Vec::new())),
        ]);
        let id = bpc_crc::crc64(b"o_wood_spoon", 0);
        complete_actor_keys(&mut names, &HashSet::from([id]));
        assert_eq!(names.len(), 3);
        assert_eq!(names[&id], ("o_wood_spoon".into(), Vec::new()));
    }
}
