//! Ansicht der technischen Namensräume. Die geladenen Schlüssel bestimmen,
//! welche Kategorien und Familien es gibt. Keine Listen einzelner Objekte.
use super::{Asset, Group, Library, ROW, design as d, line};
use eframe::egui::{self, vec2};
use skysaga_inspector::{AssetKind, ReferenceStatus};
use std::collections::{BTreeMap, HashMap, HashSet};

const HEADER: f32 = 34.;

// UI-Bezeichnungen für die in den Actor-Namen verwendeten Abkürzungen.
fn category(prefix: &str) -> &'static str {
    match prefix {
        "gear" => "Ausrüstung",
        "char" | "human" => "Charaktere",
        "crea" | "enemy" | "enmy" => "Kreaturen",
        "devi" => "Geräte",
        "tool" | "held" => "Handobjekte",
        "scen" | "scga" => "Einrichtung und Dekoration",
        "scst" => "Bauteile",
        "drop" => "Beute und Materialien",
        "sctr" | "tree" => "Natur und Streuobjekte",
        "background" | "cloud" | "env" | "starsprites" => "Himmel und Hintergründe",
        "fx" | "vfx" | "enveffects" | "hubbeam" => "Effekte",
        "edtr" | "test" | "testspheres" => "Editor und Tests",
        _ => "Weitere Modelle",
    }
}

#[derive(Default)]
pub(super) struct Index {
    labels: HashMap<usize, (&'static str, String)>,
    counts: BTreeMap<&'static str, usize>,
    parents: BTreeMap<usize, usize>,
    other_parents: Vec<(usize, usize)>,
    nodes: Vec<(usize, String)>,
}

/// Nur aufgelöste Modellverweise dürfen eine eigenständige Zeile ersetzen.
fn feature_parents(assets: &[Asset]) -> BTreeMap<usize, usize> {
    let models = assets
        .iter()
        .enumerate()
        .filter(|(_, a)| Group::Models.matches(a));
    let mut ids = HashMap::new();
    for (i, model) in models.clone() {
        ids.entry(model.id.as_str())
            .and_modify(|id| *id = None)
            .or_insert(Some(i));
    }
    let actor = |i: usize| {
        assets[i]
            .data
            .as_ref()?
            .pointer("/actor/resource_id")?
            .as_str()
            .filter(|s| !s.is_empty())
    };
    // Ein Bauteil kann explizit für mehrere Hauptmodelle bestätigt sein.
    // Andere Mehrdeutigkeiten behalten ihre eigene Zeile.
    let explicit_part = |a: &Asset, id: &str| {
        a.references.iter().any(|r| {
            r.target_ids.first().is_some_and(|s| s == id)
                && matches!(
                    r.evidence,
                    Some(
                        skysaga_inspector::ReferenceEvidence::CreatureType
                            | skysaga_inspector::ReferenceEvidence::CreatureAttachment
                            | skysaga_inspector::ReferenceEvidence::CreatureBody
                            | skysaga_inspector::ReferenceEvidence::ModelComponent
                    )
                )
        })
    };
    let rank = |i: usize| (assets[i].key.len(), &assets[i].key, &assets[i].id);
    let mut direct = HashMap::<usize, Option<usize>>::new();
    for (i, model) in models {
        for r in &model.references {
            if r.target_kind != AssetKind::Model
                || r.status != ReferenceStatus::Resolved
                || !r
                    .pointer
                    .strip_prefix("/features/")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            {
                continue;
            }
            let [id] = r.target_ids.as_slice() else {
                continue;
            };
            let Some(&Some(child)) = ids.get(id.as_str()) else {
                continue;
            };
            if child == i {
                continue;
            }
            let owner = direct.entry(child).or_insert(Some(i));
            let Some(j) = *owner else { continue };
            if i == j {
                continue;
            }
            // Der kurze Actor-Schlüssel geht vor Varianten mit Animationssuffix.
            // Bei verschiedenen Actors bleibt das Teil eigenständig erreichbar.
            let same = actor(i)
                .zip(actor(j))
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
            if !same && !(explicit_part(model, id) && explicit_part(&assets[j], id)) {
                *owner = None;
            } else if rank(i) < rank(j) {
                *owner = Some(i);
            }
        }
    }
    // Jede Kette endet direkt beim sichtbaren Modell. Zyklen bleiben sichtbar.
    let mut parents = BTreeMap::new();
    let mut visited = HashSet::new();
    for &child in direct.keys() {
        let mut node = child;
        let mut path = Vec::new();
        let root = loop {
            let Some(&Some(next)) = direct.get(&node) else {
                break Some(node);
            };
            if !visited.insert(node) {
                break parents.get(&node).copied();
            }
            path.push(node);
            node = next;
        };
        if let Some(root) = root {
            parents.extend(path.into_iter().map(|child| (child, root)));
        }
    }
    parents
}

fn parts(key: &str) -> (&'static str, String) {
    let Some(stem) = key.strip_prefix("o_") else {
        return ("Weitere Modelle", String::new());
    };
    let (prefix, rest) = stem.split_once('_').unwrap_or((stem, ""));
    let prefix = prefix.to_ascii_lowercase();
    let category = category(&prefix);
    let first = rest.split('_').next().unwrap_or_default();
    let family = match prefix.as_str() {
        // Körperteile tragen den Namen der Spezies direkt vor dem Bauteil.
        "crea" | "char" => {
            let lower = first.to_ascii_lowercase();
            let at = [
                "head",
                "torso",
                "legs",
                "tail",
                "arms",
                "body",
                "beard",
                "hair",
                "attachment",
            ]
            .into_iter()
            .filter_map(|part| lower.find(part))
            .filter(|&i| i > 0)
            .min()
            .unwrap_or(first.len());
            &first[..at]
        }
        // Bei Ausrüstung beginnt nach bis zu drei Wörtern die Stufe oder das Körperteil.
        "gear" => {
            return (
                category,
                rest.split('_')
                    .take(
                        if rest
                            .split('_')
                            .nth(3)
                            .is_some_and(|v| v.parse::<i32>().is_ok())
                        {
                            3
                        } else {
                            2
                        },
                    )
                    .take_while(|s| s.chars().all(char::is_alphabetic))
                    .map(capitalize)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        }
        _ => first,
    };
    (category, capitalize(family))
}

fn capitalize(word: &str) -> String {
    let mut chars = word.trim().chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase())
}

impl Index {
    pub fn build(assets: &[Asset]) -> Self {
        let mut index = Self {
            parents: feature_parents(assets),
            ..Self::default()
        };
        let mut families = HashMap::new();
        for (i, model) in assets
            .iter()
            .enumerate()
            .filter(|(_, a)| Group::Models.matches(a))
        {
            if let Some(data) = &model.data {
                for part in data["parts"].as_array().into_iter().flatten() {
                    if let Some(name) = part["node_name"].as_str() {
                        index.nodes.push((i, name.to_lowercase()));
                    }
                }
            }
            if index.parent(i).is_some() {
                continue;
            }
            let path = parts(&model.key);
            *index.counts.entry(path.0).or_default() += 1;
            *families.entry(path.clone()).or_insert(0) += 1;
            index.labels.insert(i, path);
        }
        let children: HashMap<_, _> = index
            .parents
            .keys()
            .map(|&i| (assets[i].id.as_str(), i))
            .collect();
        for &parent in index.labels.keys() {
            for r in &assets[parent].references {
                if r.pointer.starts_with("/features/")
                    && let [id] = r.target_ids.as_slice()
                    && let Some(&child) = children.get(id.as_str())
                    && index.parent(child) != Some(parent)
                {
                    index.other_parents.push((child, parent));
                }
            }
        }
        // Keine zusätzlichen Klicks für Zweige mit nur einem oder zwei Einträgen.
        for path in index.labels.values_mut() {
            if families[path] < 3 || families[path] == index.counts[path.0] {
                path.1.clear();
            }
        }
        index
    }

    pub fn parent(&self, child: usize) -> Option<usize> {
        self.parents.get(&child).copied()
    }

    pub fn order(&self, i: usize) -> (&str, bool, &str) {
        let (group, family) = &self.labels[&self.parent(i).unwrap_or(i)];
        (group, family.is_empty(), family)
    }

    pub fn add_search_terms(&self, search: &mut [String]) {
        for (i, node) in &self.nodes {
            search[*i].push(' ');
            search[*i].push_str(node);
        }
        for (&i, (category, family)) in &self.labels {
            search[i].push_str(&format!(" {category} {family}").to_lowercase());
        }
        // Zu diesem Zeitpunkt sind auch die aktuell gewählten Übersetzungen,
        // Entitätsnamen und Originalschlüssel der Anbauteile indiziert.
        for (child, parent) in self
            .parents
            .iter()
            .map(|(&i, &p)| (i, p))
            .chain(self.other_parents.iter().copied())
        {
            if let Ok([terms, target]) = search.get_disjoint_mut([child, parent]) {
                target.push(' ');
                target.push_str(terms);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Tree {
    filter: Option<&'static str>,
    pub flat: bool,
    expanded: HashSet<Branch>,
    search_closed: HashSet<Branch>,
    rows: Vec<Row>,
    height: f32,
}

type Branch = (&'static str, String);
enum Entry {
    Folder(Branch, usize, bool),
    Asset(usize),
}
struct Row {
    y: f32,
    depth: usize,
    entry: Entry,
}

impl Tree {
    pub fn includes(&self, index: &Index, i: usize) -> bool {
        index
            .labels
            .get(&i)
            .is_some_and(|path| self.filter.is_none_or(|name| path.0 == name))
    }

    pub fn reset(&mut self, index: &Index) {
        self.filter = self.filter.filter(|key| index.counts.contains_key(key));
        self.search_closed.clear();
        self.rows.clear();
        self.height = 0.;
    }

    pub fn menu(&mut self, ui: &mut egui::Ui, index: &Index) -> bool {
        let before = self.filter;
        let width = ui.available_width();
        d::dropdown(
            ui,
            before.unwrap_or("Alle Kategorien"),
            width,
            width,
            |ui, h| {
                egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.filter, None, "Alle Kategorien")
                        .clicked()
                    {
                        ui.close();
                    }
                    ui.separator();
                    for (&category, n) in &index.counts {
                        let button =
                            egui::Button::selectable(self.filter == Some(category), category)
                                .right_text(n.to_string());
                        if ui.add(button).clicked() {
                            self.filter = Some(category);
                            ui.close();
                        }
                    }
                });
            },
        );
        self.filter != before
    }

    fn push(&mut self, entry: Entry, depth: usize) {
        let y = self.height;
        self.height += if matches!(entry, Entry::Folder(..)) {
            HEADER
        } else {
            ROW
        };
        self.rows.push(Row { y, depth, entry });
    }

    fn folder(&mut self, key: Branch, depth: usize, n: usize, searching: bool) -> bool {
        let open = if searching {
            !self.search_closed.contains(&key)
        } else {
            self.expanded.contains(&key)
        };
        self.push(Entry::Folder(key, n, open), depth);
        open
    }

    pub fn rebuild(&mut self, index: &Index, visible: &[usize], searching: bool) {
        self.rows.clear();
        self.height = 0.;
        if self.flat {
            return;
        }
        let mut grouped = BTreeMap::<_, BTreeMap<_, Vec<_>>>::new();
        for &i in visible {
            let Some((category, family)) = index.labels.get(&i) else {
                continue;
            };
            grouped
                .entry(*category)
                .or_default()
                .entry(family.as_str())
                .or_default()
                .push(i);
        }
        for (category, mut groups) in grouped {
            let depth = usize::from(self.filter.is_none());
            let n = groups.values().map(Vec::len).sum();
            if depth == 1 && !self.folder((category, String::new()), 0, n, searching) {
                continue;
            }
            let loose = groups.remove("").unwrap_or_default();
            for (name, items) in groups {
                if self.folder((category, name.to_owned()), depth, items.len(), searching) {
                    for i in items {
                        self.push(Entry::Asset(i), depth + 1);
                    }
                }
            }
            for i in loose {
                self.push(Entry::Asset(i), depth);
            }
        }
    }

    pub fn reveal(
        &mut self,
        index: &Index,
        visible: &[usize],
        i: usize,
        searching: bool,
    ) -> Option<f32> {
        let i = index.parent(i).unwrap_or(i);
        if self.flat || !visible.contains(&i) {
            return None;
        }
        let path = &index.labels[&i];
        let root = (path.0, String::new());
        if searching {
            self.search_closed.remove(&root);
            self.search_closed.remove(path);
        } else {
            self.expanded.insert(root);
            self.expanded.insert(path.clone());
        }
        self.rebuild(index, visible, searching);
        self.rows
            .iter()
            .find(|r| matches!(r.entry,Entry::Asset(j) if j==i))
            .map(|r| (r.y - HEADER * r.depth as f32).max(0.))
    }

    pub fn reset_search(&mut self) {
        self.search_closed.clear();
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: egui::ScrollArea,
        library: &Library,
        visible: &[usize],
        searching: bool,
        mut draw: impl FnMut(&mut egui::Ui, usize, f32),
    ) {
        let mut toggle = None;
        area.show_viewport(ui, |ui, viewport| {
            ui.set_height(self.height);
            let start = self.rows.partition_point(|r| r.y + ROW <= viewport.top());
            let Some(first) = self.rows.get(start) else {
                return;
            };
            ui.add_space(first.y);
            ui.skip_ahead_auto_ids(start);
            for row in &self.rows[start..] {
                if row.y >= viewport.bottom() {
                    break;
                }
                let indent = 14. * row.depth as f32;
                match &row.entry {
                    Entry::Asset(i) => draw(ui, *i, indent),
                    Entry::Folder(branch, count, open) => {
                        let name = if branch.1.is_empty() {
                            branch.0
                        } else {
                            &branch.1
                        };
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), HEADER),
                            egui::Sense::click(),
                        );
                        let label = if *open { "⏷" } else { "▶" };
                        let p = ui.painter_at(rect);
                        if response.hovered() || row.depth == 0 {
                            p.rect_filled(
                                rect.shrink2(vec2(1., 1.5)),
                                5.,
                                if response.hovered() { d::LINE } else { d::CARD },
                            );
                        }
                        let x = rect.left() + indent;
                        p.text(
                            egui::pos2(x + 15., rect.center().y),
                            egui::Align2::CENTER_CENTER,
                            label,
                            egui::FontId::proportional(11.),
                            if *open { d::MINT } else { d::MUTED },
                        );
                        line(
                            &p,
                            rect.min + vec2(indent + 29., 8.),
                            name,
                            (rect.width() - indent - 76.).max(1.),
                            15.,
                            if *open { d::MINT } else { d::TEXT },
                        );
                        p.text(
                            rect.right_center() - vec2(11., 0.),
                            egui::Align2::RIGHT_CENTER,
                            count.to_string(),
                            egui::FontId::proportional(13.),
                            d::MUTED,
                        );
                        if response.clicked() {
                            toggle = Some(branch.clone());
                        }
                    }
                }
            }
        });
        if let Some(key) = toggle {
            let set = if searching {
                &mut self.search_closed
            } else {
                &mut self.expanded
            };
            if !set.remove(&key) {
                set.insert(key);
            }
            self.rebuild(&library.model_index, visible, searching);
        }
    }
}
