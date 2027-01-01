//! Rollen, Aufstellung und Patrouille sind frei gewählt. Figuren, Gewichte,
//! Gelenke und Bewegungen liest der Inspektor aus den Originalarchiven.
use super::{
    super::model_view::{Instance, Scene},
    source::{Source, id},
    world::{GROUND, World},
};
use eframe::{egui, glow};
use skysaga_inspector::{
    bpc_mesh::{self, FeatureSource, Model, Mount},
    bpc_motion::Motion,
    bpc_tracks::IDENTITY,
};
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Trader,
    Scout,
    Skeleton,
    Wolf,
    Flag,
}
use Kind::*;

impl Kind {
    pub fn title(self) -> &'static str {
        match self {
            Trader => "Händler",
            Scout => "Entdeckerin",
            Skeleton => "Skelett",
            Wolf => "Wolf",
            Flag => "Flagge",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Trader => "o_char_HumanHead_generic_mal",
            Scout => "o_char_HumanHead_generic_fem",
            Skeleton => "o_crea_SkeletonHead _generic_uni",
            Wolf => "o_crea_wolf_generic_uni",
            Flag => "o_scst_flag_a",
        }
    }
    fn gear(self) -> &'static [&'static str] {
        match self {
            Trader => &[
                "o_char_HumanArms_generic_uni",
                "o_char_HumanLegs_generic_uni",
                "o_gear_settler_trader_torso",
                "o_gear_settler_trader_arms",
                "o_gear_settler_trader_legs",
                "o_char_HumanHair_explorer_mal",
            ],
            Scout => &[
                "o_char_HumanArms_generic_uni",
                "o_char_HumanLegs_generic_uni",
                "o_gear_explorer_generic_medium_1_torso",
                "o_gear_explorer_generic_medium_1_arms",
                "o_gear_explorer_generic_medium_1_legs",
                "o_char_HumanHair_explorer_fem",
            ],
            Skeleton => &[
                "o_crea_SkeletonTorso_generic_uni",
                "o_crea_SkeletonArms_generic_uni",
                "o_crea_SkeletonLegs_generic_uni",
            ],
            Wolf => &["o_crea_wolftailfeature_generic_uni"],
            Flag => &[],
        }
    }
}

struct Clip {
    set: usize,
    index: usize,
    duration: f32,
    name: String,
}

pub struct Spawn {
    kind: Kind,
    origin: [f32; 3],
    yaw: f32,
    model: Model,
    clip: Clip,
    resource: String,
}

fn load(s: &Source, kind: Kind, origin: [f32; 3], yaw: f32) -> Option<Spawn> {
    let data = s.data(kind.key())?;
    let template = match kind {
        Trader => Some("HUB_NPC_FabricShop"),
        Scout => Some("HUB_NPC_Explorer"),
        Flag => Some("Flag_A"),
        _ => None,
    };
    let npc = template.and_then(|name| s.templates.get(name));
    let animation = npc.map_or_else(|| id(kind.key()), |m| m.id);
    let specific = npc.and_then(|m| m.animation.as_deref());
    let clips = s.animations.get(&animation)?;
    // In beiden menschlichen Köpfen und im gemeinsamen Animationssatz
    // ist dieses Gelenk vorhanden. Die Frisur hat selbst keine Hautgewichte.
    let mut features = Vec::new();
    for &key in kind.gear() {
        let mount = if key.contains("Hair") {
            Some(Mount {
                joint: "jnt_c_torso_head".into(),
                transform: IDENTITY,
            })
        } else if key.contains("tailfeature") {
            Some(serde_json::from_value(data["sockets"]["Tail"].clone()).ok()?)
        } else {
            None
        };
        features.push(FeatureSource {
            model: s.data(key)?.clone(),
            direct_mount: mount.is_some(),
            mount,
        });
    }
    let sets;
    let selected = if let Some(name) = specific {
        sets = clips
            .sets
            .iter()
            .filter(|(i, _)| {
                clips
                    .names
                    .get(i)
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })
            .cloned()
            .collect::<Vec<_>>();
        sets.as_slice()
    } else {
        clips.sets.as_slice()
    };
    let (mut model, attached) = bpc_mesh::load_assembly(&s.root, data, selected, &features)?;
    if attached.iter().any(Option::is_none) {
        return None;
    }
    let end = attached
        .iter()
        .flatten()
        .next()
        .map_or(model.parts.len(), |r| r.start);
    let base = template.filter(|_| kind == Flag).unwrap_or(kind.key());
    let items = kind
        .gear()
        .iter()
        .zip(&features)
        .zip(attached.iter().flatten())
        .map(|((&key, f), range)| (key, &f.model, range.clone()));
    s.palette.apply(
        s,
        &mut model,
        std::iter::once((base, data, 0..end)).chain(items),
    );
    let motion = model.motion.as_mut()?;
    let preferred: &[&str] = match kind {
        Trader => &["social_breathe_2", "social_breathe_1"],
        Scout => &["social_breathe_3", "social_breathe_1"],
        Skeleton => &["combat_idle_1", "a_human_breathe_none"],
        Wolf => &["a_npc_walk_fwd", "a_npc_walk_combat_fwd"],
        Flag => &["flag_active"],
    };
    let choice = preferred.iter().find_map(|name| {
        clips.choices.iter().find(|c| {
            c.title.eq_ignore_ascii_case(name)
                && c.duration.is_finite()
                && c.duration > 0.1
                && motion.affects(c.set, c.index)
        })
    })?;
    let clip = Clip {
        set: choice.set,
        index: choice.index,
        duration: choice.duration,
        name: format!("{} · {}", clips.names.get(&choice.set)?, choice.title),
    };
    let resource = format!(
        "{} · {} / {}\n{}\n{}",
        template.unwrap_or(kind.key()),
        data["actor"]["path"].as_str()?,
        data["actor"]["row"],
        clip.name,
        kind.gear().join("\n")
    );
    Some(Spawn {
        kind,
        model,
        origin,
        yaw,
        clip,
        resource,
    })
}

pub fn roster(s: &Source, world: &World) -> Vec<Spawn> {
    let mut list = Vec::new();
    for (kind, x, z, yaw) in [
        (Trader, 10.5, -20.4, PI - 0.45),
        (Scout, 7.8, -19., PI + 0.45),
        (Wolf, -5.5, -27., -FRAC_PI_2),
        (Skeleton, -8.5, -33., PI + 0.25),
    ] {
        if let Some(spawn) = load(s, kind, [x, GROUND as f32, z], yaw) {
            list.push(spawn);
        }
    }
    for &pos in &world.flags {
        if let Some(spawn) = load(s, Flag, pos, 0.) {
            list.push(spawn)
        }
    }
    list
}

pub struct Actor {
    pub kind: Kind,
    pub resource: String,
    pub pos: [f32; 3],
    origin: [f32; 3],
    yaw: f32,
    scene: Arc<Scene>,
    motion: Motion,
    clip: Clip,
    last: Option<f32>,
    frame: Vec<[f32; 8]>,
}

const LOCAL: ([f32; 3], f32) = ([0.; 3], 1.);

// Gerade Wege mit zwei Halbkreisen. Die Blickrichtung ist überall die
// Tangente der Bahn, auch an den Übergängen zur Kurve.
fn patrol(seconds: f32) -> ([f32; 2], f32) {
    const RADIUS: f32 = 1.4;
    const STRAIGHT: f32 = 7.2;
    const HALF: f32 = STRAIGHT + PI * RADIUS;
    let distance = (seconds * 2.2).rem_euclid(HALF * 2.);
    let s = distance.rem_euclid(HALF);
    let angle = (s - STRAIGHT).max(0.) / RADIUS;
    let x = s.min(STRAIGHT) - STRAIGHT / 2. + RADIUS * angle.sin();
    let z = RADIUS * angle.cos();
    if distance < HALF {
        ([x, z], angle - FRAC_PI_2)
    } else {
        ([-x, -z], angle + FRAC_PI_2)
    }
}

impl Actor {
    fn new(gl: &Arc<glow::Context>, s: Spawn) -> Result<Self, String> {
        let scene = Scene::landscape(gl, &s.model, Default::default())?;
        Ok(Self {
            kind: s.kind,
            resource: s.resource,
            origin: s.origin,
            pos: s.origin,
            yaw: s.yaw,
            scene,
            clip: s.clip,
            motion: s.model.motion.ok_or("Skelett fehlt")?,
            last: None,
            frame: Vec::new(),
        })
    }

    fn pose(&mut self, seconds: f32) {
        if self.last == Some(seconds) {
            return;
        }
        self.last = Some(seconds);
        if self.kind == Wolf {
            let ([x, z], angle) = patrol(seconds);
            self.pos[0] = self.origin[0] + x;
            self.pos[2] = self.origin[2] + z;
            self.yaw = angle;
        }
        let t = (seconds
            + if self.kind == Flag {
                self.origin[0] * 0.1
            } else {
                0.
            })
        .rem_euclid(self.clip.duration);
        if let Some(frame) = self.motion.sample(self.clip.set, self.clip.index, t) {
            self.scene.update(frame, LOCAL, &mut self.frame);
        }
    }
}

#[derive(Default)]
pub struct Cast {
    pub actors: Vec<Actor>,
    pub paused: bool,
    elapsed: f32,
    previous: Option<f64>,
}

impl Cast {
    pub fn upload(gl: &Arc<glow::Context>, spawns: Vec<Spawn>) -> Result<Self, String> {
        let actors = spawns
            .into_iter()
            .map(|s| Actor::new(gl, s))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            actors,
            ..Self::default()
        })
    }

    pub fn advance(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = (now - self.previous.replace(now).unwrap_or(now)).clamp(0., 0.1);
        if !self.paused && !self.actors.is_empty() {
            self.elapsed += dt as f32;
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
        for a in &mut self.actors {
            a.pose(self.elapsed)
        }
    }

    pub fn instances(&self) -> Vec<Instance> {
        self.actors
            .iter()
            .map(|a| Instance {
                scene: a.scene.clone(),
                at: a.pos,
                yaw: a.yaw,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patrol_has_no_jumps_and_faces_the_direction_of_travel() {
        for i in 0..1200 {
            let time = i as f32 * 0.01;
            let ([x, z], yaw) = patrol(time);
            let ([u, v], _) = patrol(time + 0.01);
            let dx = u - x;
            let dz = v - z;
            let speed = dx.hypot(dz);
            assert!((speed - 0.022).abs() < 0.0001);
            assert!((-yaw.sin() * dx - yaw.cos() * dz) / speed > 0.999);
        }
    }

    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_level_actors() {
        let s = super::super::source::original();
        let mut valid = 0;
        for kind in [Trader, Scout, Skeleton, Wolf, Flag] {
            let Some(mut spawn) = load(&s, kind, [0.; 3], 0.) else {
                eprintln!("{kind:?} fehlt");
                continue;
            };
            let clip = &spawn.clip;
            eprintln!("{kind:?}  {}  {:.2}s", clip.name, clip.duration);
            let motion = spawn.model.motion.as_mut().unwrap();
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            let mut moved = false;
            let mut initial = vec![];
            for frame in 0..=24 {
                let sample = motion
                    .sample(clip.set, clip.index, clip.duration * frame as f32 / 24.)
                    .unwrap();
                assert_eq!(sample.len(), spawn.model.parts.len());
                let mut index = 0;
                for mesh in sample {
                    for &p in &mesh.positions {
                        if frame == 0 {
                            initial.push(p);
                        }
                        for i in 0..3 {
                            assert!(p[i].is_finite());
                            min[i] = min[i].min(p[i]);
                            max[i] = max[i].max(p[i]);
                            moved |= (initial[index][i] - p[i]).abs() > 0.002;
                        }
                        index += 1;
                    }
                }
            }
            eprintln!("  {min:.2?} .. {max:.2?}");
            assert!(moved);
            assert!(min[1] < 0.2 && max[1] > 1.25, "Höhe von {kind:?}");
            if matches!(kind, Scout | Trader) {
                assert!(clip.name.starts_with("a_npc_social_"));
                assert!((1.7..2.2).contains(&max[1]));
            }
            if kind == Flag {
                assert!(clip.name.contains("flag_active"));
                assert!((2.9..3.2).contains(&max[1]));
                assert!(spawn.model.parts[0].surfaces[0].maps.is_some());
            }
            valid += 1;
        }
        assert_eq!(valid, 5);
    }
}
