//! Eine Auswahl für Grundstellung, Einzelposen und abspielbare Originalclips.
use super::{
    Library, design as d,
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

pub(super) fn playable(choices: &mut Vec<Choice>, model: &mut skysaga_inspector::bpc_mesh::Model) {
    let Some(motion) = model.motion.as_mut() else {
        choices.clear();
        return;
    };
    let mut distinct = false;
    choices.retain_mut(|c| {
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

pub(super) fn sources(library: &Library, asset: &Asset) -> (Vec<(usize, Value)>, Vec<Choice>) {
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
        if target.source.kind != SourceKind::Original || sets.iter().any(|(i, _)| *i == set) {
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

#[cfg(test)]
mod tests {
    use super::super::{Group, Paths, model_features::Features};
    use super::*;
    use skysaga_inspector::bpc_mesh::load_assembly;
    use std::path::Path;

    fn choice(duration: f32, rest: bool) -> Choice {
        Choice {
            set: 0,
            index: 0,
            title: String::new(),
            detail: String::new(),
            duration,
            rest,
            pose_fit: None,
        }
    }

    #[test]
    fn idle_takes_precedence_over_a_cutscene_or_a_pose() {
        let mut idle = choice(1., false);
        idle.title = "fixture_breathe_idle".into();
        let player = Player::new(vec![choice(4., false), idle, choice(0., true)]);
        assert_eq!(player.selected, Some(1));
    }

    #[test]
    fn player_loops_respects_speed_and_can_pause() {
        let mut player = Player::new(vec![
            choice(0.1, false),
            choice(1., false),
            choice(0., true),
        ]);
        assert_eq!(player.selected, Some(1));
        player.time = 0.9;
        player.speed = 2.;
        player.advance(0.);
        player.advance(0.1);
        assert!((player.time - 0.1).abs() < 0.00001);
        player.playing = false;
        let paused = player.time;
        player.advance(1.);
        assert_eq!(player.time, paused);
        player.playing = true;
        player.advance(1.05);
        assert!((player.time - 0.2).abs() < 0.00001);
    }

    #[test]
    fn named_rest_pose_stays_still() {
        let mut player = Player::new(vec![choice(0., false), choice(0., true)]);
        assert_eq!(player.selected, Some(1));
        assert!(!player.playing);
        player.advance(0.);
        player.advance(1.);
        assert_eq!(player.time, 0.);
        assert_eq!(Player::new(vec![choice(0., false)]).selected, None);
    }

    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_viewer_offers_only_visible_models_and_working_clips() {
        let original = std::env::var("SKYSAGA_TEST_ORIGINAL").unwrap();
        let library = Library::open(Paths {
            original: original.clone(),
            reference: std::env::var("SKYSAGA_TEST_REFERENCE").unwrap_or_default(),
            ..Default::default()
        })
        .unwrap();
        let (mut visible, mut moving, mut poses, mut either) = (0, 0, 0, 0);
        for (i, a) in library
            .catalog
            .assets
            .iter()
            .enumerate()
            .filter(|(_, a)| a.kind == AssetKind::Model)
        {
            let data = a.data.as_ref().unwrap();
            let show = data["point_cloud"] != true
                && data["parts"]
                    .as_array()
                    .is_some_and(|parts| !parts.is_empty());
            assert_eq!(Group::Models.matches(a), show);
            let top_level = show && library.model_index.parent(i).is_none();
            assert_eq!(library.listed[i], top_level);
            if !top_level {
                continue;
            }
            visible += 1;
            let (sets, mut choices) = sources(&library, a);
            if choices.is_empty() {
                continue;
            }
            let (_, features) = Features::collect(&library, i);
            let (mut model, _) =
                load_assembly(Path::new(&original), data, &sets, &features).unwrap();
            playable(&mut choices, &mut model);
            if data["features"]
                .as_array()
                .is_some_and(|fs| fs.iter().any(|f| f["options"][0]["gender"].is_string()))
            {
                let clip = choices
                    .iter()
                    .find(|c| c.duration >= 0.5 && c.title.ends_with("_idle"))
                    .unwrap_or_else(|| panic!("{} hat keinen Ruheclip", a.key));
                let motion = model.motion.as_mut().unwrap();
                let start = motion
                    .sample(clip.set, clip.index, 0.)
                    .unwrap()
                    .iter()
                    .map(|m| m.positions.clone())
                    .collect::<Vec<_>>();
                let frame = motion
                    .sample(clip.set, clip.index, clip.duration * 0.5)
                    .unwrap();
                assert_eq!(frame.len(), 1 + features.len());
                let changed = frame
                    .iter()
                    .zip(start)
                    .filter(|(mesh, before)| mesh.positions != *before)
                    .count();
                eprintln!(
                    "{} · {} Auswahlen · {changed}/{} Netze im Ruheclip bewegt",
                    a.key,
                    choices.len(),
                    frame.len()
                );
                assert_eq!(changed, frame.len(), "{}", a.key);
            }
            if choices.is_empty() {
                continue;
            }
            assert!(choices.iter().any(|c| !c.rest));
            either += 1;
            moving += usize::from(choices.iter().any(|c| c.duration > 0.));
            poses += usize::from(choices.iter().any(|c| c.duration == 0.));
        }
        eprintln!(
            "{visible} im Viewer, {moving} mit Bewegung, {poses} mit Posen, {either} mit mindestens einer Auswahl"
        );
        assert!(moving > 0 && poses > 0);
    }
}
