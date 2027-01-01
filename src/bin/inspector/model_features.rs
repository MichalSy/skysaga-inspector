//! Die Auswahl gilt nur für die Vorschau. Die Teile teilen sich die Pose,
//! behalten aber die eigenen Texturen, Gewichte und Materialeinstellungen.
use super::{Library, design as d, model_names};
use eframe::egui::{self, RichText};
use serde::Deserialize;
use skysaga_inspector::{
    ReferenceEvidence as Evidence, ReferenceStatus,
    bpc_mesh::{FeatureSource, MeshRange, Mount},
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
    pub fn collect(l: &super::assets::Index, root: usize) -> (Self, Vec<FeatureSource<'_>>) {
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
                    Mount::deserialize(&first["mount"]).ok()
                } else if link.evidence == Some(Evidence::CreatureMount) {
                    if slot.is_empty() {
                        parent
                            .and_then(|i| sources.get(i))
                            .and_then(|s: &FeatureSource| s.mount.clone())
                    } else {
                        Some(Mount::joint(slot))
                    }
                } else {
                    Mount::socket(data, slot)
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
                    model: geometry,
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
                                && *title
                                    != model_names::fallback(&l.index.catalog.assets[f.asset]);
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
