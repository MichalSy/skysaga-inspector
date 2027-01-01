//! Eine Auswahl für Grundstellung, Einzelposen und abspielbare Originalclips.
use super::{
    design as d,
    model_view::{Fit, fit_vertices},
};
use eframe::egui;
use serde_json::Value;
use skysaga_inspector::{Asset, AssetKind, ReferenceStatus, SourceKind};

pub(super) struct Choice {
    pub set: usize,
    pub index: usize,
    pub duration: f32,
    pub pose_fit: Option<Fit>,
    rest: bool,
    pub(super) title: String,
    detail: String,
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub(super) fn playable(
    choices: &mut Vec<Choice>,
    model: &mut skysaga_inspector::bpc_mesh::Model,
    cancel: &skysaga_inspector::bpc_assets::Cancellation,
) {
    let Some(motion) = model.motion.as_mut() else {
        choices.clear();
        return;
    };
    let mut distinct = false;
    choices.retain_mut(|c| {
        if cancel.check().is_err() {
            return false;
        }
        if c.duration > 0. {
            let moving = motion.affects(c.set, c.index);
            distinct |= moving;
            return moving;
        }
        let Some(pose) = motion.sample(c.set, c.index, 0.) else {
            return false;
        };
        c.pose_fit = fit_vertices(pose.iter().zip(&model.parts).flat_map(|(frame, part)| {
            part.mesh
                .indices
                .iter()
                .map(|&i| frame.positions[i as usize])
        }));
        if c.pose_fit.is_none() {
            return false;
        }
        c.rest = !pose.iter().zip(&model.parts).any(|(a, b)| {
            b.mesh.indices.iter().any(|&i| {
                let i = i as usize;
                (0..3).any(|j| (a.positions[i][j] - b.mesh.positions[i][j]).abs() > 0.0001)
            })
        });
        distinct |= !c.rest;
        true
    });
    if !distinct {
        choices.clear();
    }
}

pub(super) fn sources(
    library: &super::assets::Index,
    asset: &Asset,
    specific: Option<&str>,
) -> (Vec<(usize, Value)>, Vec<Choice>) {
    let mut sets = Vec::new();
    let mut choices = Vec::new();
    for link in &asset.references {
        if link.target_kind != AssetKind::Animation || link.status != ReferenceStatus::Resolved {
            continue;
        }
        let [id] = link.target_ids.as_slice() else {
            continue;
        };
        let Some(&set) = library.by_id.get(id) else {
            continue;
        };
        let target = &library.catalog.assets[set];
        if target.source.kind != SourceKind::Original
            || specific.is_some_and(|s| !target.key.eq_ignore_ascii_case(s))
            || sets.iter().any(|(i, _)| *i == set)
        {
            continue;
        }
        let Some(data) = &target.data else { continue };
        let Some(actor) = data.get("actor") else {
            continue;
        };
        sets.push((set, actor.clone()));
        for group in rows(data, "Anims") {
            let detail = match group["Name"].as_str() {
                Some(name) if name != target.key => format!("{} · {name}", target.key),
                _ => target.key.clone(),
            };
            for clip in rows(group, "Clips") {
                let Some(index) = clip["Index"].as_u64().and_then(|i| usize::try_from(i).ok())
                else {
                    continue;
                };
                let Some(name) = clip["Name"].as_str() else {
                    continue;
                };
                let duration = if clip["Moving"] == true {
                    clip["Length"].as_f64().unwrap_or_default() as f32
                } else if clip["Pose"] == true {
                    0.
                } else {
                    continue;
                };
                choices.push(Choice {
                    set,
                    index,
                    duration,
                    pose_fit: None,
                    rest: false,
                    title: if name == "[Entire Anim]" {
                        "Gesamte Bewegung".to_owned()
                    } else {
                        name.to_owned()
                    },
                    detail: detail.clone(),
                });
            }
        }
    }
    choices.sort_by_cached_key(|c| (c.duration == 0., c.title.to_lowercase()));
    (sets, choices)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Sample {
    pub set: usize,
    pub index: usize,
    pub time: f32,
    pub duration: f32,
}

pub(super) struct Player {
    choices: Vec<Choice>,
    selected: Option<usize>,
    query: String,
    time: f32,
    playing: bool,
    speed: f32,
    last: Option<f64>,
    pub failed: bool,
}

fn seconds(value: f32) -> String {
    format!("{value:.2}").replace('.', ",")
}

impl Player {
    pub fn new(choices: Vec<Choice>) -> Self {
        // Kurze Übergänge und Einzelbilder sind schlechte Startvorschauen.
        let selected = choices
            .iter()
            .position(|c| {
                c.duration >= 0.5
                    && c.title
                        .rsplit('_')
                        .next()
                        .is_some_and(|s| s.eq_ignore_ascii_case("idle"))
            })
            .or_else(|| choices.iter().position(|c| c.duration >= 0.5))
            .or_else(|| choices.iter().position(|c| c.duration > 0.))
            .or_else(|| choices.iter().position(|c| c.rest));
        let playing = selected.is_some_and(|i| choices[i].duration > 0.);
        Self {
            choices,
            selected,
            query: String::new(),
            time: 0.,
            playing,
            speed: 1.,
            last: None,
            failed: false,
        }
    }

    fn advance(&mut self, now: f64) {
        if let Some(last) = self.last.replace(now)
            && self.playing
            && !self.failed
            && let Some(i) = self.selected
            && self.choices[i].duration > 0.
        {
            let dt = (now - last).clamp(0., 0.15) as f32;
            self.time = (self.time + dt * self.speed).rem_euclid(self.choices[i].duration);
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> Option<Sample> {
        if self.choices.is_empty() {
            return None;
        }
        self.advance(ui.input(|i| i.time));
        ui.horizontal_wrapped(|ui| {
            let before = self.selected;
            let name = self
                .selected
                .map_or("Grundstellung", |i| self.choices[i].title.as_str());
            ui.label("Bewegung");
            let width = (ui.available_width() * 0.38).clamp(165., 323.);
            let (button, open) = d::dropdown(ui, name, width, 510., |ui, height| {
                let searchable = self.choices.len() > 10;
                let mut scroll = egui::ScrollArea::vertical().id_salt("clip-list");
                if searchable {
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text("Clip oder Gruppe suchen"),
                    );
                    if search.changed() {
                        scroll = scroll.vertical_scroll_offset(0.);
                    }
                }
                let height = height - if searchable { 38. } else { 0. };
                scroll.max_height(height).show(ui, |ui| {
                    let query = self.query.trim().to_lowercase();
                    if query.is_empty()
                        && !self.choices.iter().any(|c| c.rest)
                        && ui
                            .selectable_value(&mut self.selected, None, "Grundstellung")
                            .clicked()
                    {
                        ui.close();
                    }
                    let mut heading = None;
                    for (i, c) in self.choices.iter().enumerate() {
                        if !query.is_empty()
                            && !c.title.to_lowercase().contains(&query)
                            && !c.detail.to_lowercase().contains(&query)
                        {
                            continue;
                        }
                        let moving = c.duration > 0.;
                        if heading != Some(moving) {
                            ui.separator();
                            d::small(ui, if moving { "Animationen" } else { "Posen" }, d::MINT);
                            heading = Some(moving);
                        }
                        let title = if moving {
                            format!("{}  ·  {} s", c.title, seconds(c.duration))
                        } else {
                            c.title.clone()
                        };
                        if ui
                            .selectable_value(&mut self.selected, Some(i), title)
                            .on_hover_text(&c.detail)
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                    if heading.is_none() && !query.is_empty() {
                        d::small(ui, "Keine passende Bewegung gefunden.", d::MUTED);
                    }
                });
            });
            if !open {
                self.query.clear();
            }
            if before != self.selected {
                self.failed = false;
                self.time = 0.;
                self.playing = self.selected.is_some_and(|i| self.choices[i].duration > 0.);
            }
            if self.failed {
                d::small(
                    ui,
                    "Clip nicht lesbar. Grundstellung wird angezeigt.",
                    d::AMBER,
                );
                return;
            }
            let Some(i) = self.selected else {
                return;
            };
            let choice = &self.choices[i];
            button.on_hover_text(&choice.detail);
            if choice.duration == 0. {
                d::small(ui, "Pose", d::MINT);
                return;
            }
            if ui
                .button(if self.playing { "Pause" } else { "Start" })
                .clicked()
            {
                self.playing = !self.playing;
            }
            let slider = ui.add(
                egui::Slider::new(&mut self.time, 0.0..=choice.duration)
                    .show_value(false)
                    .smart_aim(false),
            );
            if slider.changed() || slider.dragged() {
                self.playing = false;
            }
            ui.colored_label(
                d::MINT,
                format!("{} / {} s", seconds(self.time), seconds(choice.duration)),
            );
            egui::ComboBox::from_id_salt("motion-speed")
                .width(59.)
                .selected_text(format!("{}×", self.speed).replace('.', ","))
                .show_ui(ui, |ui| {
                    for speed in [0.25f32, 0.5, 1., 2.] {
                        ui.selectable_value(
                            &mut self.speed,
                            speed,
                            format!("{speed}×").replace('.', ","),
                        );
                    }
                });
            if self.playing {
                ui.ctx().request_repaint();
            }
        });
        if self.failed {
            return None;
        }
        let c = &self.choices[self.selected?];
        Some(Sample {
            set: c.set,
            index: c.index,
            time: self.time,
            duration: c.duration,
        })
    }
}
