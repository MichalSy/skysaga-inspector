//! Die Auswahl gilt nur für die Vorschau. Die Teile teilen sich die Pose,
//! behalten aber die eigenen Texturen, Gewichte und Materialeinstellungen.
use super::{Library, design as d, model_names};
use eframe::egui::{self, RichText};
use skysaga_inspector::{
    ReferenceEvidence as Evidence, ReferenceStatus,
    bpc_mesh::{FeatureSource, MeshRange, Mount},
    bpc_tracks::IDENTITY,
};
use std::collections::{BTreeMap, HashSet};

struct Feature {
    asset: usize,
    slot: String,
    additional: Vec<String>,
    title: String,
    detail: String,
    parent: Option<usize>,
    mesh: Option<MeshRange>,
    component: bool,
    body: bool,
    enabled: bool,
    initial: bool,
}

impl Feature {
    fn conflicts(&self, other: &Self) -> bool {
        let occupied = |f: &Self, slot: &str| {
            !slot.is_empty() && (slot == f.slot || f.additional.iter().any(|a| a == slot))
        };
        occupied(other, &self.slot) || self.additional.iter().any(|s| occupied(other, s))
    }
}

struct Node {
    name: String,
    title: String,
    enabled: bool,
}

#[derive(Default)]
pub(super) struct Features {
    root: usize,
    nodes: Vec<Node>,
    pub(super) open: Option<usize>,
    items: Vec<Feature>,
    initial_profile: Option<String>,
}

impl Features {
    pub fn collect(l: &Library, root: usize) -> (Self, Vec<FeatureSource>) {
        let base = &l.catalog.assets[root];
        let mut result = Self {
            root,
            ..Default::default()
        };
        if let Some(parts) = base
            .data
            .as_ref()
            .and_then(|d| d["parts"].as_array())
            .filter(|p| (2..=256).contains(&p.len()))
        {
            for (i, part) in parts.iter().enumerate() {
                let name = part["node_name"].as_str().unwrap_or_default();
                let title = if name.is_empty() {
                    format!("Teil {}", i + 1)
                } else if name.eq_ignore_ascii_case(&base.key) {
                    "Grundkörper".to_owned()
                } else {
                    component_name(&base.key, name)
                };
                result.nodes.push(Node {
                    name: name.to_owned(),
                    title,
                    enabled: true,
                });
            }
        }
        let mut sources = Vec::new();
        let mut profiles = BTreeMap::<(&str, u64), BTreeMap<&str, usize>>::new();
        let mut direct = HashSet::new();
        let mut visited = HashSet::from([root]);
        // Auch ein Anbauteil kann einen eigenen, direkt untergeordneten Actor haben.
        let mut pending = vec![(root, None::<usize>)];
        while let Some((owner, parent)) = pending.pop() {
            let model = &l.catalog.assets[owner];
            let Some(data) = model.data.as_ref() else {
                continue;
            };
            for link in &model.references {
                if link.status != ReferenceStatus::Resolved
                    || !link.pointer.starts_with("/features/")
                    || sources.len() >= 256
                {
                    continue;
                }
                let [id] = link.target_ids.as_slice() else {
                    continue;
                };
                let Some(&asset) = l.by_id.get(id) else {
                    continue;
                };
                let child = &l.catalog.assets[asset];
                let Some(geometry) = child.data.as_ref() else {
                    continue;
                };
                let Some(options) = data
                    .pointer(&link.pointer)
                    .and_then(|v| v["options"].as_array())
                else {
                    continue;
                };
                let Some(first) = options.first() else {
                    continue;
                };
                if !visited.insert(asset) {
                    continue;
                }
                let slot = first["slot"].as_str().unwrap_or_default();
                let body = link.evidence == Some(Evidence::CreatureBody);
                let additional: Vec<String> = first["additional"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect();
                let component = link.evidence == Some(Evidence::ModelComponent);
                let mount = if first.get("mount").is_some() {
                    serde_json::from_value(first["mount"].clone()).ok()
                } else if link.evidence == Some(Evidence::CreatureMount) {
                    if slot.is_empty() {
                        parent
                            .and_then(|i| sources.get(i))
                            .and_then(|s: &FeatureSource| s.mount.clone())
                    } else {
                        Some(Mount {
                            joint: slot.to_owned(),
                            transform: IDENTITY,
                        })
                    }
                } else {
                    serde_json::from_value(data["sockets"][slot].clone()).ok()
                };
                let i = result.items.len();
                let mut lists = Vec::new();
                for option in options {
                    if let Some(list) = option["list"].as_str().filter(|s| !s.is_empty()) {
                        let entry = option["entry"].as_u64().unwrap_or(0);
                        if option.get("shared_actor").is_none() {
                            direct.insert((list, entry));
                        }
                        profiles
                            .entry((list, entry))
                            .or_default()
                            .entry(option["slot"].as_str().unwrap_or(slot))
                            .or_insert(i);
                        if !lists.contains(&list) {
                            lists.push(list);
                        }
                    }
                }
                let description = match link.evidence {
                    Some(Evidence::ModelComponent) => format!(
                        "Direkter Anbau an {}",
                        first["parent_entity"].as_str().unwrap_or_default()
                    ),
                    Some(Evidence::CreatureBody) => {
                        "Körperteil aus der Stammesdefinition".to_owned()
                    }
                    Some(Evidence::CreatureType) => "Für diesen Körper freigegeben".to_owned(),
                    Some(Evidence::CreatureMount) => "Direkt am Elternmodell befestigt".to_owned(),
                    _ => lists.join(", "),
                };
                let mut detail = format!(
                    "{}\n{}\n{}",
                    child.key,
                    first["attachment"].as_str().unwrap_or_default(),
                    description
                );
                if !slot.is_empty() {
                    detail.push_str(&format!("\nPlatz · {slot}"));
                }
                for place in &additional {
                    detail.push_str(&format!(" + {place}"));
                }
                if let Some(m) = &mount
                    && !m.joint.is_empty()
                    && m.joint != slot
                {
                    detail.push_str(&format!(" · {}", m.joint));
                }
                if let Some(origin) = first["shared_actor"].as_str() {
                    detail.push_str(&format!("\nGleicher Actor wie {origin}"));
                }
                let title = if body {
                    match slot {
                        "Head" => "Kopf",
                        "Arms" => "Arme",
                        "Legs" => "Beine",
                        other => other,
                    }
                    .to_owned()
                } else if component {
                    component_name(&model.key, &child.key)
                } else {
                    short_name(&child.key, first["attachment"].as_str().unwrap_or_default())
                };
                result.items.push(Feature {
                    asset,
                    slot: slot.to_owned(),
                    additional,
                    title,
                    detail,
                    parent,
                    mesh: None,
                    enabled: false,
                    component,
                    body,
                    initial: body || component,
                });
                sources.push(FeatureSource {
                    direct_mount: component || first.get("mount").is_some(),
                    model: geometry.clone(),
                    mount,
                });
                pending.push((asset, Some(i)));
            }
        }
        // Zum Einstieg eine tatsächlich zusammengehörige Gruppe, je Platz
        // höchstens eine Option. Reine Kompatibilitätsangaben bleiben aus.
        if let Some(((list, _), profile)) = profiles
            .iter()
            .max_by_key(|(name, slots)| (direct.contains(*name), slots.len()))
        {
            result.initial_profile = Some((*list).to_owned());
            for &i in profile.values() {
                result.items[i].initial = true;
            }
        }
        (result, sources)
    }

    pub fn loaded(&mut self, parts: Vec<Option<MeshRange>>, count: usize) {
        // Bei unvollständiger Geometrie keine fremden Knotennamen zuordnen.
        if self.nodes.len() != parts.iter().flatten().next().map_or(count, |r| r.start) {
            self.nodes.clear();
        }
        for (f, mesh) in self.items.iter_mut().zip(parts) {
            f.mesh = mesh;
        }
        self.reset(true);
    }

    fn reset(&mut self, initial: bool) {
        for (i, node) in self.nodes.iter_mut().enumerate() {
            node.enabled = initial || i == 0;
        }
        for f in &mut self.items {
            f.enabled = false;
        }
        if initial {
            for i in 0..self.items.len() {
                if self.items[i].initial {
                    self.toggle(i, true);
                }
            }
        }
    }

    pub fn select(&mut self, asset: usize) -> bool {
        if let Some(i) = self.items.iter().position(|f| f.asset == asset) {
            self.toggle(i, true);
            return true;
        }
        false
    }

    fn toggle(&mut self, i: usize, enabled: bool) {
        if self.items[i].mesh.is_none() {
            return;
        }
        if enabled {
            if let Some(parent) = self.items[i].parent {
                self.toggle(parent, true);
                if !self.items[parent].enabled {
                    return;
                }
            }
            // Alternative Teile desselben Platzes ersetzen einander.
            for j in 0..self.items.len() {
                if i != j
                    && self.items[i].parent == self.items[j].parent
                    && self.items[i].conflicts(&self.items[j])
                {
                    self.items[j].enabled = false;
                }
            }
        }
        self.items[i].enabled = enabled;
        for j in 0..self.items.len() {
            if self.items[j].parent.is_some_and(|p| !self.items[p].enabled) {
                self.items[j].enabled = false;
            }
        }
    }

    pub fn visibility(&self, n: usize) -> Vec<bool> {
        let mut shown = vec![true; n];
        for (v, node) in shown.iter_mut().zip(&self.nodes) {
            *v = node.enabled;
        }
        for f in &self.items {
            if let Some(p) = f.mesh.clone().and_then(|range| shown.get_mut(range)) {
                p.fill(f.enabled);
            }
        }
        shown
    }

    /// Die Leiste belegt nur bei Modellen mit zugeordneten Teilen Platz.
    pub fn show(&mut self, ui: &mut egui::Ui, mut rect: egui::Rect, l: &Library) -> egui::Rect {
        if self.items.is_empty() && self.nodes.is_empty() {
            return rect;
        }
        let width = (rect.width() * 0.27)
            .clamp(162., 236.)
            .min(rect.width() * 0.48);
        let mut sidebar = rect;
        sidebar.min.x = rect.right() - width;
        rect.max.x = sidebar.left() - 10.;
        ui.painter().rect_filled(sidebar, 8., d::PANEL);
        let inner = sidebar.shrink(12.);
        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let ui = &mut panel;
        {
            ui.set_clip_rect(inner.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = egui::vec2(7., 8.);
            let header = |ui: &mut egui::Ui, this: &mut Self| {
                let count = this.items.iter().filter(|i| i.enabled).count()
                    + this.nodes.iter().filter(|n| n.enabled).count();
                let title = if this.items.iter().any(|i| !i.component && !i.body) {
                    "Features"
                } else {
                    "Bauteile"
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong().size(18.));
                    d::small(
                        ui,
                        format!("{count} / {}", this.items.len() + this.nodes.len()),
                        d::MINT,
                    );
                });
                if this.items.len() + this.nodes.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(if this.nodes.is_empty() {
                                "Alle aus"
                            } else {
                                "Nur Teil 1"
                            })
                            .on_hover_text(
                                "Alle Ergänzungen ausblenden und das erste Netz behalten",
                            )
                            .clicked()
                        {
                            this.reset(false);
                        }
                        if !this.nodes.is_empty() || this.items.iter().any(|f| f.initial) {
                            let hint = this.initial_profile.as_ref().map_or_else(
                                || "Grundteile anzeigen".to_owned(),
                                |name| format!("Ausgangsprofil · {name}"),
                            );
                            if ui.button("Zurücksetzen").on_hover_text(hint).clicked() {
                                this.reset(true);
                            }
                        }
                    });
                }
                ui.separator();
            };
            let fixed = inner.height() > 200.;
            if fixed {
                header(ui, self);
            }
            egui::ScrollArea::vertical()
                .id_salt(("features", self.root))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if !fixed {
                        header(ui, self);
                    }
                    ui.spacing_mut().item_spacing.y = 4.;
                    if !self.nodes.is_empty() {
                        let mut active = self.nodes.iter().filter(|n| n.enabled).count();
                        for node in &mut self.nodes {
                            let text = if node.enabled {
                                RichText::new(&node.title).color(d::MINT)
                            } else {
                                RichText::new(&node.title)
                            };
                            let response = ui.add_enabled(
                                !node.enabled || active > 1,
                                egui::Checkbox::new(&mut node.enabled, text),
                            );
                            if response.changed() {
                                if node.enabled {
                                    active += 1;
                                } else {
                                    active -= 1;
                                }
                            }
                            response.on_hover_text(&node.name).on_disabled_hover_text(
                                "Mindestens ein Netz des Modells bleibt sichtbar.",
                            );
                        }
                        if !self.items.is_empty() {
                            ui.separator();
                            d::small(ui, "Anbauteile", d::MUTED);
                        }
                    }
                    let mut groups = Vec::new();
                    for f in &self.items {
                        if !groups.contains(&f.slot) {
                            groups.push(f.slot.clone());
                        }
                    }
                    groups.sort_by_key(|s| match s.as_str() {
                        "Head" => 0,
                        "Arms" => 1,
                        "Legs" => 2,
                        "HeadTop" => 3,
                        "HeadFront" => 4,
                        "HeadSides" => 5,
                        "Back" => 6,
                        "Tail" => 7,
                        _ => 8,
                    });
                    let mut pending = None;
                    let mut has_body_label = false;
                    for slot in groups {
                        let idx: Vec<_> = self
                            .items
                            .iter()
                            .enumerate()
                            .filter(|(_, f)| f.slot == slot)
                            .map(|(i, _)| i)
                            .collect();
                        if idx.iter().all(|&i| self.items[i].body) {
                            if !has_body_label && self.items.iter().any(|f| !f.body) {
                                d::small(ui, "Körper", d::MUTED);
                                has_body_label = true;
                            }
                        } else if !slot.is_empty() && (idx.len() > 1 || self.items.len() > 5) {
                            let label = match slot.as_str() {
                                "Head" => "Kopf",
                                "Arms" => "Arme",
                                "Legs" => "Beine",
                                "HeadTop" => "Kopf oben",
                                "HeadFront" => "Kopf vorne",
                                "HeadSides" => "Kopf seitlich",
                                "Back" => "Rücken",
                                "Tail" => "Schwanz",
                                _ => "Weitere Teile",
                            };
                            d::small(ui, label, d::MUTED);
                        }
                        for i in idx {
                            let f = &self.items[i];
                            let mut checked = f.enabled;
                            let title = &l.titles[f.asset];
                            let localized = !f.body
                                && l.model_names.contains_key(&f.asset)
                                && title != &l.titles[self.root]
                                && *title != model_names::fallback(&l.catalog.assets[f.asset]);
                            let mut text = RichText::new(if localized { title } else { &f.title });
                            if checked {
                                text = text.color(d::MINT);
                            }
                            let checkbox = egui::Checkbox::new(&mut checked, text);
                            let response = if f.component {
                                ui.horizontal(|ui| {
                                    let width = (ui.available_width() - 64.).max(28.);
                                    let response = ui
                                        .allocate_ui_with_layout(
                                            egui::vec2(width, 0.),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.set_width(width);
                                                ui.add_enabled(f.mesh.is_some(), checkbox)
                                            },
                                        )
                                        .inner;
                                    if ui
                                        .small_button("Einzeln")
                                        .on_hover_text("Anbauteil separat im Viewer öffnen")
                                        .clicked()
                                    {
                                        self.open = Some(f.asset);
                                    }
                                    response
                                })
                                .inner
                            } else {
                                ui.add_enabled(f.mesh.is_some(), checkbox)
                            };
                            if f.mesh.is_none() {
                                response.on_disabled_hover_text(
                                    "Keine vollständige Bindung zum Hauptmodell.",
                                );
                            } else if response.on_hover_text(&f.detail).changed() {
                                pending = Some((i, checked));
                            }
                        }
                    }
                    if let Some((i, on)) = pending {
                        self.toggle(i, on);
                    }
                });
        }
        rect
    }
}

/// Gemeinsame Namensbestandteile nur zur Anzeige entfernen. Die Zuordnung
/// selbst stammt ausschließlich aus der Entität oder der Knotentabelle.
fn component_name(parent: &str, key: &str) -> String {
    let words = |s: &str| model_names::readable(&format!("o_{}", s.trim_start_matches("o_")));
    let parent = words(parent);
    let name = words(key);
    let rest = name
        .split_whitespace()
        .filter(|w| {
            !parent
                .split_whitespace()
                .any(|other| other.eq_ignore_ascii_case(w))
        })
        .collect::<Vec<_>>()
        .join(" ");
    if rest.is_empty() { name } else { rest }
}

fn short_name(key: &str, alias: &str) -> String {
    let stem = key
        .strip_prefix("o_crea_")
        .or_else(|| key.strip_prefix("o_char_"))
        .unwrap_or(key);
    let stem = stem
        .rsplit_once('_')
        .filter(|(_, s)| matches!(*s, "uni" | "mal" | "fem"))
        .map_or(stem, |(s, _)| s);
    let suffix = stem
        .split_once('_')
        .map(|(_, s)| s)
        .or_else(|| alias.rsplit_once('_').map(|(_, s)| s))
        .unwrap_or(stem);
    model_names::readable(&format!("o_{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::super::{Paths, model_clips};
    use super::*;
    use skysaga_inspector::bpc_mesh::load_assembly;
    use std::path::Path;

    fn item(i: usize, slot: &str, parent: Option<usize>) -> Feature {
        Feature {
            asset: i,
            slot: slot.into(),
            additional: vec![],
            title: String::new(),
            detail: String::new(),
            parent,
            mesh: Some(i + 1..i + 2),
            component: false,
            body: false,
            enabled: false,
            initial: i == 0,
        }
    }

    #[test]
    fn combinations_follow_slots_and_dependencies() {
        let mut f = Features {
            items: vec![
                item(0, "A", None),
                item(1, "B", None),
                item(2, "A", None),
                item(3, "", Some(0)),
            ],
            ..Default::default()
        };
        f.reset(true);
        assert_eq!(f.visibility(5), [true, true, false, false, false]);
        assert!(f.select(3));
        f.toggle(1, true);
        assert_eq!(f.visibility(5), [true, true, true, false, true]);
        f.toggle(2, true);
        assert_eq!(f.visibility(5), [true, false, true, true, false]);
        f.toggle(3, true);
        f.toggle(0, false);
        assert_eq!(f.visibility(5), [true, false, true, false, false]);
        f.loaded(vec![None, Some(1..2), Some(2..3), Some(3..4)], 4);
        f.toggle(3, true);
        assert_eq!(f.visibility(4), [true, false, false, false]);
    }

    #[test]
    fn extra_locations_work_in_both_directions() {
        let mut parts = Features {
            items: vec![item(0, "A", None), item(1, "B", None), item(2, "C", None)],
            ..Default::default()
        };
        parts.items[0].additional.push("B".into());
        parts.toggle(2, true);
        parts.toggle(1, true);
        parts.toggle(0, true);
        assert_eq!(parts.visibility(4), [true, true, false, true]);
        parts.toggle(1, true);
        assert_eq!(parts.visibility(4), [true, false, true, true]);
    }

    #[test]
    fn several_meshes_share_one_switch_and_node_names_stay_in_order() {
        let mut f = Features {
            nodes: ["base", "cover"]
                .map(|s| Node {
                    name: s.into(),
                    title: s.into(),
                    enabled: true,
                })
                .into(),
            items: vec![item(1, "", None)],
            ..Default::default()
        };
        f.loaded(vec![Some(2..5)], 5);
        assert_eq!(f.visibility(5), [true, true, false, false, false]);
        f.nodes[0].enabled = false;
        f.toggle(0, true);
        assert_eq!(f.visibility(5), [false, true, true, true, true]);
        f.reset(true);
        assert_eq!(f.visibility(5), [true, true, false, false, false]);
        f.loaded(vec![Some(1..4)], 4);
        assert!(f.nodes.is_empty());
        assert_eq!(
            component_name("o_house_arch_b", "o_House_Arch_B_Hinge"),
            "Hinge"
        );
        assert_eq!(
            component_name("o_door_Wood_A", "Wood_A_Handle_R"),
            "Handle R"
        );
    }

    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_model_parts() {
        let original = std::env::var("SKYSAGA_TEST_ORIGINAL").unwrap();
        let l = Library::open(Paths {
            original: original.clone(),
            reference: std::env::var("SKYSAGA_TEST_REFERENCE").unwrap_or_default(),
            ..Default::default()
        })
        .unwrap();
        let mut errors = Vec::new();
        let mut reachable = HashSet::new();
        let mut totals = [0usize; 9];
        let (mut multi_material, mut surfaces) = (0, 0);
        let (mut eyes, mut mouths) = (0, 0);
        let mut parts = HashSet::new();
        let mut characters = HashSet::new();
        for (i, a) in l
            .catalog
            .assets
            .iter()
            .enumerate()
            .filter(|(_, a)| super::super::Group::Models.matches(a))
        {
            let data = a.data.as_ref().unwrap();
            // Abhängige Tieranhänge erhalten ihre Bindung nur im Körper.
            // Das einzelne Netz wird trotzdem auf vollständige Ladbarkeit geprüft.
            let (mut f, sources) =
                if l.listed[i] || !a.key.to_ascii_lowercase().starts_with("o_crea_") {
                    Features::collect(&l, i)
                } else {
                    (Features::default(), Vec::new())
                };
            let (sets, _) = model_clips::sources(&l, a);
            let (model, ranges) = load_assembly(Path::new(&original), data, &sets, &sources)
                .unwrap_or_else(|| panic!("{}", a.key));
            totals[0] += 1;
            let n = model.parts.len();
            assert_eq!(
                ranges.iter().flatten().next().map_or(n, |r| r.start),
                data["parts"].as_array().unwrap().len(),
                "{}",
                a.key
            );
            f.loaded(ranges, n);
            for (p, source) in model.parts.iter().zip(data["parts"].as_array().unwrap()) {
                let Some(sections) = source["materials"].as_array() else {
                    continue;
                };
                assert_eq!(p.surfaces.len(), sections.len(), "{}", a.key);
                assert_eq!(
                    p.surfaces.iter().map(|s| s.count).sum::<usize>(),
                    p.mesh.indices.len()
                );
                for (surface, source) in p.surfaces.iter().zip(sections) {
                    if let Some(kind) = source["face"]["kind"].as_str() {
                        let face = surface
                            .face
                            .unwrap_or_else(|| panic!("{} / {}", a.key, kind));
                        assert!((0.0..1.0).contains(&face.cell[2]));
                        if kind == "eye" {
                            let [mask, iris] =
                                face.eye.unwrap_or_else(|| panic!("{} / Iris", a.key));
                            let env = face
                                .environment
                                .unwrap_or_else(|| panic!("{} / Reflexion", a.key));
                            assert!([mask, iris, env].iter().all(|&t| t < model.textures.len()));
                            eyes += 1;
                        } else {
                            assert_eq!(kind, "mouth");
                            assert!(face.eye.is_none());
                            mouths += 1;
                        }
                    }
                    assert!(
                        surface.texture.is_some_and(|t| t < model.textures.len()),
                        "{}",
                        a.key
                    );
                }
                multi_material += 1;
                surfaces += sections.len();
            }
            if l.listed[i] {
                reachable.insert(i);
                totals[1] += 1;
                totals[2] += usize::from(!f.nodes.is_empty() || !f.items.is_empty());
                totals[3] += usize::from(f.items.iter().any(|f| f.component));
                totals[4] += usize::from(!f.nodes.is_empty());
                totals[5] += f.nodes.len();
                totals[8] += usize::from(
                    f.items
                        .iter()
                        .any(|f| f.body && a.key.to_ascii_lowercase().starts_with("o_char_")),
                );
            }
            if !f.nodes.is_empty() {
                totals[6] += 1;
                totals[7] += f.nodes.len();
                assert!(
                    f.nodes.iter().all(|node| !node.name.is_empty()),
                    "{}",
                    a.key
                );
            }
            for (j, source) in sources.iter().enumerate() {
                let item = &f.items[j];
                let key = &l.catalog.assets[item.asset].key;
                if l.listed[i] {
                    reachable.insert(item.asset);
                }
                if item.component {
                    parts.insert(item.asset);
                }
                if a.key.to_ascii_lowercase().starts_with("o_char_") {
                    characters.insert(item.asset);
                }
                let expected = source.model["parts"].as_array().unwrap().len();
                let Some(range) = item.mesh.clone().filter(|r| r.len() == expected) else {
                    errors.push(format!(
                        "{} / {key} {:?} {:?}",
                        a.key,
                        item.mesh,
                        source.mount.as_ref().map(|m| &m.joint)
                    ));
                    continue;
                };
                for part in &model.parts[range.clone()] {
                    assert!(
                        !part.mesh.indices.is_empty()
                            && part.mesh.positions.iter().flatten().all(|v| v.is_finite()),
                        "{key}"
                    );
                }
                for on in [true, false] {
                    f.toggle(j, on);
                    assert!(
                        f.visibility(n)[range.clone()].iter().all(|v| *v == on),
                        "{key}"
                    );
                }
            }
        }
        let [
            total,
            rows,
            panels,
            joined,
            multiple,
            nodes,
            all_multi,
            all_nodes,
            bodies,
        ] = totals;
        eprintln!(
            "{total} Modelle, {rows} Listeneinträge, {panels} Seitenleisten, {joined} mit {} verschiedenen Anbauteilen, {multiple} mit {nodes} eigenen Netzen ({all_multi} mit {all_nodes} gesamt), {bodies} Charaktere mit {} Teilen, {} erreichbar",
            parts.len(),
            characters.len(),
            reachable.len()
        );
        assert!(errors.is_empty(), "{errors:?}");
        eprintln!(
            "{multi_material} Netze mit {surfaces} Materialbereichen, {eyes} Augen- und {mouths} Mundbereiche"
        );
        assert!(eyes > 0 && eyes == mouths);
        assert_eq!(reachable.len(), total);
        assert!(multiple > 0 && joined > 0);
    }

    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_creature_assemblies() {
        let original = std::env::var("SKYSAGA_TEST_ORIGINAL").unwrap();
        let l = Library::open(Paths {
            original: original.clone(),
            reference: std::env::var("SKYSAGA_TEST_REFERENCE").unwrap_or_default(),
            ..Default::default()
        })
        .unwrap();
        let mut errors = Vec::new();
        let mut all = HashSet::new();
        let mut animated = HashSet::new();
        let mut bases = 0;
        for (i, a) in l.catalog.assets.iter().enumerate().filter(|(i, a)| {
            l.listed[*i]
                && a.key.to_ascii_lowercase().starts_with("o_crea_")
                && a.data.as_ref().is_some_and(|d| d.get("features").is_some())
        }) {
            let (mut f, sources) = Features::collect(&l, i);
            let (sets, mut clips) = model_clips::sources(&l, a);
            let (mut model, indices) = load_assembly(
                Path::new(&original),
                a.data.as_ref().unwrap(),
                &sets,
                &sources,
            )
            .unwrap();
            f.loaded(indices, model.parts.len());
            bases += 1;
            let mut messages = vec![];
            for part in &f.items {
                if part.mesh.is_none() {
                    errors.push(format!("{} / {}", a.key, l.catalog.assets[part.asset].key));
                    continue;
                }
                all.insert(part.asset);
                let loaded = &model.parts[part.mesh.as_ref().unwrap().start];
                assert!(
                    loaded.texture.is_some(),
                    "{}",
                    l.catalog.assets[part.asset].key
                );
                f32_check(&loaded.mesh.positions);
            }
            model_clips::playable(&mut clips, &mut model);
            let mut changed = HashSet::new();
            for clip in clips.iter().filter(|clip| clip.duration > 0.) {
                let motion = model.motion.as_mut().unwrap();
                let start = motion
                    .sample(clip.set, clip.index, 0.)
                    .unwrap()
                    .iter()
                    .map(|m| m.positions.clone())
                    .collect::<Vec<_>>();
                for t in [0.25, 0.5, 0.75, 1.] {
                    let pose = motion
                        .sample(clip.set, clip.index, t * clip.duration)
                        .unwrap();
                    assert_eq!(pose.len(), model.parts.len());
                    for item in &f.items {
                        let Some(p) = item.mesh.as_ref().map(|r| r.start) else {
                            continue;
                        };
                        f32_check(&pose[p].positions);
                        if pose[p].positions != start[p] {
                            changed.insert(p);
                            animated.insert(item.asset);
                        }
                    }
                }
                if changed.len() == sources.len() {
                    break;
                }
            }
            for item in &f.items {
                if let Some(p) = item.mesh.as_ref().map(|r| r.start)
                    && !changed.contains(&p)
                {
                    messages.push(item.title.as_str());
                }
            }
            eprintln!(
                "{} · {} Teile · {} Bewegungen/Posen · {} bewegt · {:?}",
                a.key,
                sources.len(),
                clips.len(),
                changed.len(),
                messages
            );
        }
        eprintln!(
            "{bases} Hauptmodelle mit {} unterschiedlichen Teilen, {} davon bewegt",
            all.len(),
            animated.len()
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert!(!all.is_empty());
        if std::env::var_os("SKYSAGA_TEST_REFERENCE").is_some() {
            assert_eq!(all, animated);
            for (i, asset) in l
                .catalog
                .assets
                .iter()
                .enumerate()
                .filter(|(_, a)| super::super::Group::Models.matches(a))
            {
                let key = asset.key.to_ascii_lowercase();
                if key.starts_with("o_crea_") && key.contains("feature") {
                    assert!(all.contains(&i), "{}", asset.key);
                }
            }
        }
    }
    fn f32_check(vertices: &[[f32; 3]]) {
        assert!(
            !vertices.is_empty()
                && vertices
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && v.abs() < 100.)
        );
    }
}
