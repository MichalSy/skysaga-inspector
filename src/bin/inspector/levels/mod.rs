//! Ein einziger begehbarer Entwurf aus den Originalressourcen des Katalogs.
mod actors;
mod entities;
mod mesh;
mod mouse;
mod palette;
mod scatter;
mod sky;
mod source;
mod surface;
mod trees;
mod voxel;
mod voxel_atlas;
mod world;

use super::{
    Library, design as d,
    model_view::{Lighting, Scene, WorldView},
};
use actors::{Cast, Kind};
use eframe::egui::{self, Key, RichText, Sense, vec2};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use world::GROUND;

const NOTES: &str = concat!(
    "Räumliche Rekonstruktion des Waldpanoramas aus ResBank_0001.bpc, Eintrag 352.\n",
    "Gelände, Bauplan, Materialwahl und Positionen sind angenähert.\n",
    "Blockform aus CrumbleVoxel, Oberflächen aus VoxelDefinition.\n",
    "Die Baumteile verwenden Originalpunkte und rekonstruierte Dreiecke."
);
const CONTROLS: &str = concat!(
    "WASD bewegen   ·   F Flug   ·   Q/E Höhe   ·   Shift schneller",
    "   ·   Maustaste halten zum Umsehen   ·   Rad zoomen   ·   Pos1 Start"
);

fn start() -> WorldView {
    WorldView {
        eye: [0., GROUND as f32 + 1.65, 0.],
        pitch: 0.21,
        fov: 92f32.to_radians(),
        ..Default::default()
    }
}

fn look(eye: [f32; 3], at: [f32; 3], degrees: f32) -> WorldView {
    let [x, y, z] = std::array::from_fn(|i| at[i] - eye[i]);
    WorldView {
        eye,
        yaw: x.atan2(-z),
        pitch: y.atan2(x.hypot(z)),
        fov: degrees.to_radians(),
    }
}

struct Ready {
    scene: Arc<Scene>,
    cast: Cast,
    camera: WorldView,
    sky: Option<sky::Sky>,
    lighting: Arc<Lighting>,
    info: String,
    missing: usize,
    follow: Option<usize>,
    flying: bool,
    world: world::World,
}

impl Ready {
    fn upload(frame: &eframe::Frame, v: mesh::View) -> Result<Self, String> {
        let gl = frame.gl().ok_or("Die Vorschau benötigt OpenGL.")?;
        let scene = Scene::landscape(gl, &v.model, v.terrain)?;
        let lighting = Arc::new(Lighting::new(&scene, v.daylight));
        let cast = Cast::upload(gl, v.spawns)?;
        let info = format!(
            "{} Blöcke  ·  {} Bäume  ·  {} Objekte",
            v.blocks, v.trees, v.objects
        );
        Ok(Self {
            scene,
            cast,
            camera: start(),
            sky: v.sky,
            lighting,
            info,
            missing: v.missing,
            follow: None,
            flying: false,
            world: v.world,
        })
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 9.;
            ui.label(RichText::new("Wald mit Burg").size(19.));
            ui.label(RichText::new("Rekonstruktion").color(d::MINT))
                .on_hover_text(NOTES);
            if self.missing > 0 {
                ui.colored_label(d::AMBER, format!("{} Objekte fehlen", self.missing));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(if self.cast.paused { "Weiter" } else { "Pause" })
                    .on_hover_text("Figuren und Flaggen anhalten oder abspielen")
                    .clicked()
                {
                    self.cast.paused = !self.cast.paused;
                }
                if ui
                    .selectable_label(self.flying, "Flug · F")
                    .on_hover_text(
                        "WASD am Boden oder in Blickrichtung. Q und E starten den Flug ebenfalls.",
                    )
                    .clicked()
                {
                    self.switch_mode();
                }
                ui.menu_button("Gehe zu", |ui| {
                    for (title, eye, target) in [
                        ("Burgtor", [-20., 7., -50.], [-22., 8., -63.]),
                        ("Wald", [-2., 7., -12.], [-11., 12., -22.]),
                        ("Lager", [6., 6., -14.], [10., 5.3, -21.]),
                    ] {
                        if ui.button(title).clicked() {
                            self.follow = None;
                            self.camera = look(eye, target, 76.);
                            self.flying = true;
                            ui.close();
                        }
                    }
                    ui.separator();
                    let mut flag = false;
                    for (i, a) in self.cast.actors.iter().enumerate() {
                        if a.kind == Kind::Flag && std::mem::replace(&mut flag, true) {
                            continue;
                        }
                        if ui
                            .selectable_label(self.follow == Some(i), a.kind.title())
                            .on_hover_text(&a.resource)
                            .clicked()
                        {
                            self.follow = Some(i);
                            self.flying = true;
                            ui.close();
                        }
                    }
                });
                if ui.button("Überblick").clicked() {
                    self.follow = None;
                    self.flying = true;
                    self.camera = look([43., 63., 30.], [-11., 11., -36.], 80.);
                }
                if ui.button("Startblick").clicked() {
                    self.camera = start();
                    self.follow = None;
                    self.flying = false;
                }
            });
        });
    }

    fn focus(&mut self) {
        let Some(a) = self.follow.and_then(|i| self.cast.actors.get(i)) else {
            return;
        };
        let [x, y, z] = a.pos;
        let (offset, height) = match a.kind {
            Kind::Trader => ([-1.4, 1.5, 4.], 1.05),
            Kind::Scout => ([2.2, 1.55, 3.5], 1.),
            Kind::Skeleton => ([2., 1.4, 4.], 1.),
            Kind::Wolf => ([1., 2., 6.], 1.1),
            Kind::Flag => ([-1.3, 2.4, 5.], 1.9),
        };
        let eye = std::array::from_fn(|i| a.pos[i] + offset[i]);
        self.camera = look(
            eye,
            [
                if a.kind == Kind::Flag { x - 1.3 } else { x },
                y + height,
                z,
            ],
            65.,
        );
    }

    fn switch_mode(&mut self) {
        self.follow = None;
        self.flying = !self.flying;
        if !self.flying {
            self.world.land(&mut self.camera.eye);
        }
    }

    fn navigate(&mut self, response: &egui::Response, motion: egui::Vec2) {
        let ctx = &response.ctx;
        if ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: Key::F,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        }) {
            self.switch_mode();
        }
        let cam = &mut self.camera;
        let scroll = if response.hovered() {
            ctx.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
        } else {
            0.
        };
        let (forward, side, up, turn, tilt, dt, speed, reset) = ctx.input(|i| {
            let axis = |a, b| i.key_down(a) as i32 as f32 - i.key_down(b) as i32 as f32;
            (
                axis(Key::W, Key::S),
                axis(Key::D, Key::A),
                axis(Key::E, Key::Q),
                axis(Key::ArrowRight, Key::ArrowLeft),
                axis(Key::ArrowUp, Key::ArrowDown),
                i.stable_dt.min(0.1),
                if i.modifiers.shift { 23. } else { 7. },
                i.key_pressed(Key::Home),
            )
        });
        if reset {
            *cam = start();
            self.flying = false;
            self.follow = None;
            return;
        }
        let active = forward != 0. || side != 0. || up != 0. || turn != 0. || tilt != 0.;
        if active || motion != egui::Vec2::ZERO || scroll != 0. {
            self.follow = None
        }
        if active {
            ctx.request_repaint();
        }
        cam.fov =
            (cam.fov * (-scroll * 0.002).exp()).clamp(23f32.to_radians(), 110f32.to_radians());
        turn_camera(cam, motion, vec2(turn * 1.5, tilt * 1.4) * dt);
        if up != 0. {
            self.flying = true;
        }
        if forward != 0. || side != 0. || up != 0. {
            travel(
                cam,
                &self.world,
                self.flying,
                [side, up, forward],
                dt * speed,
            );
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, mouse: &mut mouse::MouseLook, mode: egui::CursorGrab) {
        self.controls(ui);
        self.cast.advance(ui.ctx());
        self.focus();
        let h = (ui.available_height() - 32.).max(60.);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), h),
            Sense::click_and_drag(),
        );
        let enabled = ui.input(|i| i.focused)
            && !ui.ctx().wants_keyboard_input()
            && !egui::Popup::is_any_open(ui.ctx());
        let delta = mouse.update(&response, mode, enabled);
        if enabled {
            self.navigate(&response, delta);
        }
        let mut view = self.camera;
        // Auf sehr breiten Monitoren die Burg nicht abschneiden.
        view.fov = view
            .fov
            .max(2. * ((view.fov * 0.5).tan() * 0.49 * rect.aspect_ratio()).atan());
        if let Some(sky) = &self.sky {
            sky.paint(ui, rect, view)
        }
        self.scene
            .paint_landscape(ui, rect, view, self.cast.instances(), self.lighting.clone());
        ui.horizontal(|ui| {
            ui.label(RichText::new(CONTROLS).size(13.).color(d::MUTED));
            if ui.available_width() > 320. {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(&self.info).size(13.).color(d::MUTED));
                });
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Viewer {
    mouse: mouse::MouseLook,
    ready: Option<Result<Ready, String>>,
    loading: Option<Receiver<Result<mesh::View, String>>>,
}

impl Viewer {
    pub(super) fn release(&mut self, ctx: &egui::Context) {
        self.mouse.release(ctx);
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, frame: &eframe::Frame, library: &Library) {
        if let Some(rx) = &self.loading {
            let result = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("Die Leveldaten konnten nicht gelesen werden.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                self.loading = None;
                self.ready = Some(result.and_then(|v| Ready::upload(frame, v)));
            }
        }
        if self.ready.is_none() && self.loading.is_none() {
            let snapshot = source::Source::from_library(library);
            let (tx, rx) = mpsc::channel();
            self.loading = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(snapshot.load().and_then(|s| mesh::build(&s)));
                ctx.request_repaint();
            });
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(Ok(ready)) = &mut self.ready {
                ready.show(ui, &mut self.mouse, mouse::mode(frame));
                return;
            }
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.36);
                if let Some(Err(e)) = &self.ready {
                    ui.colored_label(d::AMBER, e);
                    if ui.button("Erneut versuchen").clicked() {
                        self.ready = None;
                        ctx.request_repaint()
                    }
                } else {
                    ui.spinner();
                    ui.label("Wald und Burg aus den Originalarchiven aufbauen …");
                }
            });
        });
    }
}

fn turn_camera(camera: &mut WorldView, motion: egui::Vec2, arrows: egui::Vec2) {
    // Gleiche Drehrichtung für Maus und Pfeile. Beim Zoomen sinkt die
    // Empfindlichkeit, die Fenstergröße hat auf Rohdaten keinen Einfluss.
    let scale = (camera.fov * 0.5).tan() * 0.002;
    camera.yaw += arrows.x + motion.x * scale;
    camera.pitch = (camera.pitch + arrows.y - motion.y * scale).clamp(-1.55, 1.55);
}

fn travel(
    camera: &mut WorldView,
    world: &world::World,
    flying: bool,
    [side, up, forward]: [f32; 3],
    distance: f32,
) {
    let (sin, cos) = camera.yaw.sin_cos();
    let (rise, flat) = if flying {
        camera.pitch.sin_cos()
    } else {
        (0., 1.)
    };
    let dx = sin * forward * flat + cos * side;
    let dz = -cos * forward * flat + sin * side;
    let dy = up + rise * forward;
    let length = dx.hypot(dz).hypot(dy);
    if length < 1e-5 {
        return;
    }
    let speed = distance / length;
    let eye = &mut camera.eye;
    if flying {
        eye[0] = (eye[0] + dx * speed).clamp(-99., 99.);
        eye[2] = (eye[2] + dz * speed).clamp(-102., 102.);
        eye[1] = (eye[1] + dy * speed).clamp(world::floor(eye[0], eye[2]) + 0.35, 108.);
    } else {
        let steps = (distance / 0.18).ceil().max(1.) as i32;
        for _ in 0..steps {
            world.walk(eye, dx * speed / steps as f32, dz * speed / steps as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mouse_arrows_and_strafing_follow_the_same_axes() {
        let w = world::World::build();
        let mut cam = start();
        let initial_pitch = cam.pitch;
        turn_camera(&mut cam, vec2(100., -50.), egui::Vec2::ZERO);
        let (yaw, pitch) = (cam.yaw, cam.pitch);
        assert!(yaw > 0. && pitch > initial_pitch);
        turn_camera(
            &mut cam,
            egui::Vec2::ZERO,
            vec2(-yaw, initial_pitch - pitch),
        );
        assert!(cam.yaw.abs() < 1e-6 && (cam.pitch - initial_pitch).abs() < 1e-6);
        for yaw in [0., 0.45, std::f32::consts::FRAC_PI_2, -2.97] {
            cam.yaw = yaw;
            let (s, c) = yaw.sin_cos();
            let start = cam.eye;
            travel(&mut cam, &w, true, [1., 0., 0.], 1.);
            assert!((cam.eye[0] - start[0] - c).abs() < 1e-6);
            assert!((cam.eye[2] - start[2] - s).abs() < 1e-6);
            travel(&mut cam, &w, true, [-1., 0., 0.], 1.);
            assert_eq!(cam.eye, start);
        }
    }

    #[test]
    fn wasd_walks_or_follows_the_view_and_lands() {
        let w = world::World::build();
        let mut cam = start();
        let y = cam.eye[1];
        travel(&mut cam, &w, false, [0., 0., 1.], 3.);
        assert!((cam.eye[2] + 3.).abs() < 0.001);
        assert_eq!(cam.eye[1], y);
        cam.pitch = std::f32::consts::FRAC_PI_4;
        travel(&mut cam, &w, true, [0., 0., 1.], 2f32.sqrt());
        assert!((cam.eye[1] - y - 1.).abs() < 0.001);
        assert!((cam.eye[2] + 4.).abs() < 0.001);
        travel(&mut cam, &w, true, [1., 0., 0.], 3.);
        assert_eq!(cam.eye[0], 3.);
        w.land(&mut cam.eye);
        assert_eq!(cam.eye[1], y);
        travel(&mut cam, &w, false, [0., 0., 1.], 65.);
        assert!(cam.eye[2] > -55.);
    }
}
