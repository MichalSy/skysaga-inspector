//! Rollen, Aufstellung und Patrouille sind frei gewählt. Figuren, Gewichte,
//! Gelenke und Bewegungen liest der Inspektor aus den Originalarchiven.
use super::{
    super::model_view::{Instance, Scene},
    source::Source,
    world::{GROUND, World},
};
use eframe::{egui, glow};
use skysaga_inspector::{
    bpc_assets::id,
    bpc_mesh::{FeatureSource, Model, Mount},
    bpc_motion::Motion,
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
            Flag => "Flag_A",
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
    origins: Vec<[f32; 3]>,
    yaw: f32,
    model: Model,
    clip: Clip,
    resource: String,
}

fn load(s: &Source, kind: Kind, origins: Vec<[f32; 3]>, yaw: f32) -> Option<Spawn> {
    let template = match kind {
        Trader => Some("HUB_NPC_FabricShop"),
        Scout => Some("HUB_NPC_Explorer"),
        Flag => Some(kind.key()),
        _ => None,
    };
    let original = match template {
        Some(name) => Some(s.index.template(name)?),
        None => None,
    };
    let base = match kind {
        Flag => original?.0,
        _ => s.index.model(id(kind.key()))?,
    };
    let data = base.data.as_ref()?;
    let mut request = super::super::assets::Request::new(base);
    request.animation = Some(original.map_or(base, |(actor, _)| actor));
    request.set = original.and_then(|(_, t)| t.animation.as_deref());
    request.slots.push(s.slots(kind.key()));
    // In beiden menschlichen Köpfen und im gemeinsamen Animationssatz
    // ist dieses Gelenk vorhanden. Die Frisur hat selbst keine Hautgewichte.
    for &key in kind.gear() {
        let mount = if key.contains("Hair") {
            Some(Mount::joint("jnt_c_torso_head"))
        } else if key.contains("tailfeature") {
            Some(Mount::socket(data, "Tail")?)
        } else {
            None
        };
        request.slots.push(s.slots(key));
        request.parts.push(FeatureSource {
            model: s.index.model(id(key))?.data.as_ref()?,
            direct_mount: mount.is_some(),
            mount,
        });
    }
    let preferred: &[&str] = match kind {
        Trader => &["social_breathe_2", "social_breathe_1"],
        Scout => &["social_breathe_3", "social_breathe_1"],
        Skeleton => &["combat_idle_1", "a_human_breathe_none"],
        Wolf => &["a_npc_walk_fwd", "a_npc_walk_combat_fwd"],
        Flag => &["flag_active"],
    };
    request.clips = preferred;
    let super::super::assets::Assembly {
        model,
        ranges,
        choices,
    } = s.index.assemble(&s.loader, request)?;
    if ranges.iter().any(Option::is_none) {
        return None;
    }
    let choice = preferred.iter().find_map(|name| {
        choices.iter().find(|c| {
            c.title.eq_ignore_ascii_case(name) && c.duration.is_finite() && c.duration > 0.1
        })
    })?;
    let clip = Clip {
        set: choice.set,
        index: choice.index,
        duration: choice.duration,
        name: format!(
            "{} · {}",
            s.index.catalog.assets.get(choice.set)?.key,
            choice.title
        ),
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
        origins,
        yaw,
        clip,
        resource,
    })
}

impl Spawn {
    pub fn count(&self) -> usize {
        self.origins.len()
    }
}

pub fn roster(s: &Source, world: &World) -> Vec<Spawn> {
    let mut list = Vec::new();
    for (kind, x, z, yaw) in [
        (Trader, 10.5, -20.4, PI - 0.45),
        (Scout, 7.8, -19., PI + 0.45),
        (Wolf, -5.5, -27., -FRAC_PI_2),
        (Skeleton, -8.5, -33., PI + 0.25),
    ] {
        if let Some(spawn) = load(s, kind, vec![[x, GROUND as f32, z]], yaw) {
            list.push(spawn);
        }
    }
    if !world.flags.is_empty()
        && let Some(spawn) = load(s, Flag, world.flags.clone(), 0.)
    {
        list.push(spawn);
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
    animation: usize,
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
    fn pose(&mut self, seconds: f32, (motion, clip): &mut (Motion, Clip)) {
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
        .rem_euclid(clip.duration);
        if let Some(frame) = motion.sample(clip.set, clip.index, t) {
            self.scene.update(frame, LOCAL, &mut self.frame);
        }
    }
}

#[derive(Default)]
pub struct Cast {
    pub actors: Vec<Actor>,
    animations: Vec<(Motion, Clip)>,
    pub paused: bool,
    elapsed: f32,
    previous: Option<f64>,
}

impl Cast {
    pub fn upload(gl: &Arc<glow::Context>, spawns: Vec<Spawn>) -> Result<Self, String> {
        let mut cast = Self::default();
        for spawn in spawns {
            let scenes = Scene::animated(gl, &spawn.model, spawn.count())?;
            let animation = cast.animations.len();
            cast.animations
                .push((spawn.model.motion.ok_or("Skelett fehlt")?, spawn.clip));
            for (scene, origin) in scenes.into_iter().zip(spawn.origins) {
                cast.actors.push(Actor {
                    kind: spawn.kind,
                    resource: spawn.resource.clone(),
                    pos: origin,
                    origin,
                    yaw: spawn.yaw,
                    scene,
                    animation,
                    last: None,
                    frame: Vec::new(),
                });
            }
        }
        Ok(cast)
    }

    pub fn advance(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dt = (now - self.previous.replace(now).unwrap_or(now)).clamp(0., 0.1);
        if !self.paused && !self.actors.is_empty() {
            self.elapsed += dt as f32;
            ctx.request_repaint_after(std::time::Duration::from_millis(32));
        }
        for a in &mut self.actors {
            a.pose(self.elapsed, &mut self.animations[a.animation])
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
