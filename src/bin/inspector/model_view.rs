//! Texturen und Indizes bleiben auf der GPU. Nur neue Posen ändern die Vertices.
use super::{
    design as d,
    model_clips::{Choice, Player, Sample},
    model_features::Features,
};
use eframe::{
    egui::{self, RichText, Vec2, vec2},
    egui_glow,
    glow::{self, HasContext},
};
use skysaga_inspector::{
    bpc_mesh::{Face, MeshData, Model},
    bpc_motion::Motion,
};
use std::sync::Arc;
#[path = "model_light.rs"]
mod light;
pub(super) use light::{Daylight, Lighting};
#[path = "model_terrain.rs"]
mod terrain;
pub(super) use terrain::{BlockAtlas, BlockMaps, Terrain, Transform};

#[derive(Clone, Copy)]
struct Camera {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    shift: Vec2,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: std::f32::consts::PI - 0.55,
            pitch: 0.31,
            zoom: 1.,
            shift: Vec2::ZERO,
        }
    }
}

pub struct Viewer {
    scene: Arc<Scene>,
    camera: Camera,
    textured: bool,
    light: bool,
    expected: usize,
    pub(super) features: Features,
    player: Player,
    motion: Option<Motion>,
    frame: Vec<[f32; 8]>,
    last: Option<Sample>,
    fit: ([f32; 3], f32),
}

impl Viewer {
    pub fn new(
        gl: &Arc<glow::Context>,
        model: Model,
        choices: Vec<Choice>,
        features: Features,
    ) -> Result<Self, String> {
        let fit = bounds(&model).ok_or("Das Modell hat keine räumliche Ausdehnung.")?;
        // Dieselbe Kamera für alle Einzelposen, damit auch reine Verschiebungen sichtbar bleiben.
        let fit = choices
            .iter()
            .filter_map(|c| c.pose_fit)
            .fold(fit, merge_bounds);
        let scene = Arc::new(Scene::upload(gl, &model, fit)?);
        let player = Player::new(choices);
        Ok(Self {
            scene,
            camera: Camera::default(),
            textured: true,
            light: true,
            expected: model.expected_parts,
            player,
            motion: model.motion,
            frame: Vec::new(),
            last: None,
            fit,
            features,
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, library: &super::Library) {
        let sample = self.player.show(ui);
        if sample != self.last {
            match sample {
                Some(sample) => {
                    let changed = self
                        .last
                        .is_none_or(|old| old.set != sample.set || old.index != sample.index);
                    if changed && let Some(motion) = self.motion.as_mut() {
                        self.fit = if sample.duration > 0. {
                            clip_bounds(motion, sample).unwrap_or(self.scene.fit)
                        } else {
                            self.scene.fit
                        };
                    }
                    let frame = self
                        .motion
                        .as_mut()
                        .and_then(|motion| motion.sample(sample.set, sample.index, sample.time));
                    if let Some(meshes) = frame {
                        self.scene.update(meshes, self.fit, &mut self.frame);
                    } else {
                        self.player.failed = true;
                        ui.ctx().request_repaint();
                        self.scene.write(&self.scene.rest);
                    }
                }
                None => self.scene.write(&self.scene.rest),
            }
            self.last = sample;
        }
        let camera = &mut self.camera;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Einpassen").clicked() {
                *camera = Camera::default();
            }
            if ui.button("Vorne").clicked() {
                *camera = Camera {
                    yaw: std::f32::consts::PI,
                    pitch: 0.,
                    ..Camera::default()
                };
            }
            if ui.button("Seite").clicked() {
                *camera = Camera {
                    yaw: std::f32::consts::FRAC_PI_2,
                    pitch: 0.,
                    ..Camera::default()
                };
            }
            if ui.button("Oben").clicked() {
                *camera = Camera {
                    yaw: std::f32::consts::PI,
                    pitch: std::f32::consts::FRAC_PI_2,
                    ..Camera::default()
                };
            }
            ui.separator();
            if !self.scene.gpu.textures.is_empty() {
                ui.toggle_value(&mut self.textured, "Texturen");
            }
            ui.toggle_value(&mut self.light, "Licht");
        });
        let size = vec2(
            ui.available_width(),
            (ui.available_height() - 32.).max(100.),
        );
        let (_, area) = ui.allocate_space(size);
        let rect = self.features.show(ui, area, library);
        let size = rect.size();
        let response = ui.interact(
            rect,
            ui.id().with("model_view"),
            egui::Sense::click_and_drag(),
        );
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Primary) {
            camera.yaw += delta.x * 0.012;
            camera.pitch = (camera.pitch + delta.y * 0.012).clamp(-1.571, 1.571);
        } else if response.dragged() {
            camera.shift += delta;
        }
        if response.double_clicked() {
            *camera = Camera::default();
        }
        if response.hovered() {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            camera.zoom = (camera.zoom * (scroll * 0.004).exp()).clamp(0.1, 20.);
        }
        response.on_hover_cursor(egui::CursorIcon::Grab);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8., d::CARD);
        let (scene, cam, textured, light) =
            (self.scene.clone(), *camera, self.textured, self.light);
        let visible = self.features.visibility(scene.parts.len());
        let shown = scene
            .parts
            .iter()
            .zip(&visible)
            .filter(|(_, v)| **v)
            .flat_map(|(p, _)| p);
        let triangles = shown.clone().map(|p| p.count as usize / 3).sum::<usize>();
        let textures = shown
            .flat_map(|p| {
                p.texture
                    .into_iter()
                    .chain(p.maps.into_iter().flatten())
                    .chain(p.face.and_then(|f| f.eye).into_iter().flatten())
                    .chain(p.face.and_then(|f| f.environment))
            })
            .collect::<std::collections::HashSet<_>>()
            .len();
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| {
                scene.paint(size, cam, textured, light, &visible, Layer::default())
            })),
        });
        let font = egui::FontId::proportional(13.);
        let count = self.scene.parts.len();
        let geometry = format!("{triangles} Dreiecke");
        let info = format!(
            "{}   ·   {}   ·   {} %",
            geometry,
            match textures {
                0 => "Ohne Farbtextur".to_owned(),
                1 => "1 Textur".to_owned(),
                n => format!("{n} Texturen"),
            },
            (camera.zoom * 100.).round()
        );
        painter.text(
            rect.left_top() + vec2(14., 12.),
            egui::Align2::LEFT_TOP,
            info,
            font.clone(),
            d::TEXT,
        );
        if count < self.expected {
            painter.text(
                rect.left_top() + vec2(14., 32.),
                egui::Align2::LEFT_TOP,
                format!("{count} von {} Teilen geladen", self.expected),
                font,
                d::AMBER,
            );
        }
        ui.label(
            RichText::new(
                "Ziehen zum Drehen   ·   Mausrad zum Zoomen   ·   Rechts ziehen zum Verschieben",
            )
            .size(13.)
            .color(d::MUTED),
        );
    }
}

fn bounds(model: &Model) -> Option<Fit> {
    fit_vertices(
        model
            .parts
            .iter()
            .flat_map(|p| p.mesh.indices.iter().map(|&i| p.mesh.positions[i as usize])),
    )
}

/// Eine gemeinsame Kameraposition für den gesamten Clip. So bleibt
/// beispielsweise der Deckel einer Truhe auch beim Öffnen im Bild.
fn clip_bounds(motion: &mut Motion, sample: Sample) -> Option<([f32; 3], f32)> {
    let mut bounds: Option<([f32; 3], f32)> = None;
    for t in [0., 1., 0.5, 0.25, 0.75] {
        let meshes = motion.sample(sample.set, sample.index, t * sample.duration)?;
        let Some((c, r)) = fit_vertices(
            meshes
                .iter()
                .flat_map(|mesh| mesh.positions.iter().copied()),
        ) else {
            continue;
        };
        bounds = Some(bounds.map_or((c, r), |prev| merge_bounds(prev, (c, r))));
    }
    bounds
}

pub(super) type Fit = ([f32; 3], f32);

fn merge_bounds((a, s): Fit, (c, r): Fit) -> Fit {
    let d = (0..3).map(|j| (a[j] - c[j]).powi(2)).sum::<f32>().sqrt();
    if d + r <= s {
        (a, s)
    } else if d + s <= r {
        (c, r)
    } else {
        let radius = (s + r + d) / 2.;
        (
            std::array::from_fn(|j| a[j] + (c[j] - a[j]) * (radius - s) / d),
            radius,
        )
    }
}

pub(super) fn fit_vertices(vertices: impl Iterator<Item = [f32; 3]> + Clone) -> Option<Fit> {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in vertices.clone() {
        for j in 0..3 {
            min[j] = min[j].min(p[j]);
            max[j] = max[j].max(p[j]);
        }
    }
    let center = std::array::from_fn(|j| (min[j] + max[j]) * 0.5);
    let radius = vertices
        .map(|p| (0..3).map(|j| (p[j] - center[j]).powi(2)).sum::<f32>())
        .fold(0., f32::max)
        .sqrt();
    (radius.is_finite() && radius > 0.).then_some((center, radius))
}

struct Draw {
    face: Option<Face>,
    maps: Option<[usize; 2]>,
    first: i32,
    count: i32,
    texture: Option<usize>,
    cutout: bool,
}

/// Eine Welt und die beweglichen Modelle teilen sich Kamera und Tiefenpuffer.
#[derive(Clone, Copy, Default)]
pub(super) struct WorldView {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

impl WorldView {
    fn sees(&self, (center, radius): Fit, aspect: f32) -> bool {
        let [x, y, z] = std::array::from_fn(|i| center[i] - self.eye[i]);
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let ahead = sy * x - cy * z;
        let depth = cp * ahead + sp * y;
        let half = (self.fov * 0.5).tan();
        let in_plane =
            |coord: f32, slope: f32| coord.abs() <= depth * slope + radius * slope.hypot(1.);
        depth + radius >= 0.05
            && depth - radius <= 340.
            && in_plane(cy * x + sy * z, half)
            && in_plane(cp * y - sp * ahead, half / aspect)
    }
}

pub(super) struct Instance {
    pub scene: Arc<Scene>,
    pub at: [f32; 3],
    pub yaw: f32,
}

#[derive(Clone, Copy, Default)]
struct Layer<'a> {
    lighting: Option<&'a Lighting>,
    view: Option<WorldView>,
    placement: Option<([f32; 3], f32)>,
}

// Alle Instanzen desselben Modells verwenden dieselben Texturen,
// Dreiecksindizes und dasselbe Programm. Nur die Pose ändert Vertices.
struct Geometry {
    gl: Arc<glow::Context>,
    program: glow::Program,
    index: glow::Buffer,
    textures: Vec<glow::Texture>,
}

impl Drop for Geometry {
    fn drop(&mut self) {
        unsafe {
            for &t in &self.textures {
                self.gl.delete_texture(t);
            }
            self.gl.delete_buffer(self.index);
            self.gl.delete_program(self.program);
        }
    }
}

pub(super) struct Scene {
    rest: Arc<Vec<[f32; 8]>>,
    fit: ([f32; 3], f32),
    gl: Arc<glow::Context>,
    gpu: Arc<Geometry>,
    vao: glow::VertexArray,
    buffers: Vec<glow::Buffer>,
    parts: Arc<Vec<Vec<Draw>>>,
    terrain: Terrain,
    bounds: Vec<Option<Fit>>,
}

// Alle Glow-Aufrufe erfolgen auf dem UI-Thread im aktiven Kontext.
impl Drop for Scene {
    fn drop(&mut self) {
        unsafe {
            for &b in &self.buffers {
                self.gl.delete_buffer(b);
            }
            self.gl.delete_vertex_array(self.vao);
        }
    }
}

impl Scene {
    pub(super) fn landscape(
        gl: &Arc<glow::Context>,
        model: &Model,
        terrain: Terrain,
    ) -> Result<Arc<Self>, String> {
        let mut scene = Self::upload(gl, model, ([0.; 3], 1.))?;
        scene.set_terrain(terrain)?;
        if model.motion.is_none() {
            scene.rest = Arc::default();
            scene.bounds = model
                .parts
                .iter()
                .map(|p| fit_vertices(p.mesh.positions.iter().copied()))
                .collect();
        }

        Ok(Arc::new(scene))
    }

    pub(super) fn paint_landscape(
        self: &Arc<Self>,
        ui: &egui::Ui,
        rect: egui::Rect,
        view: WorldView,
        actors: Vec<Instance>,
        lighting: Arc<Lighting>,
    ) {
        let scene = self.clone();
        let visible: Vec<_> = self
            .bounds
            .iter()
            .enumerate()
            .map(|(i, b)| {
                self.terrain.placements.contains_key(&i)
                    || b.is_none_or(|fit| view.sees(fit, rect.aspect_ratio()))
            })
            .collect();
        ui.painter_at(rect).add(egui::PaintCallback {
            rect,
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| {
                lighting.update(&scene, &actors, view.eye);
                let mut layer = Layer {
                    view: Some(view),
                    placement: None,
                    lighting: Some(&lighting),
                };
                scene.paint(rect.size(), Camera::default(), true, true, &visible, layer);
                for a in &actors {
                    layer.placement = Some((a.at, a.yaw));
                    a.scene
                        .paint(rect.size(), Camera::default(), true, true, &[], layer);
                }
            })),
        });
    }
    fn upload(
        gl: &Arc<glow::Context>,
        model: &Model,
        fit: ([f32; 3], f32),
    ) -> Result<Self, String> {
        let (center, radius) = fit;
        let mut vertices = Vec::<[f32; 8]>::new();
        let mut indices = Vec::<u32>::new();
        let mut parts = Vec::new();
        for p in &model.parts {
            let base = vertices.len() as u32;
            for (i, pos) in p.mesh.positions.iter().enumerate() {
                let [x, y, z] = std::array::from_fn(|j| (pos[j] - center[j]) / radius);
                let [a, b, c] = p.mesh.normals.get(i).copied().unwrap_or_default();
                let [u, v] = p.mesh.uvs.get(i).copied().unwrap_or_default();
                vertices.push([x, y, z, a, b, c, u, v]);
            }
            let mut draws = Vec::with_capacity(p.surfaces.len());
            for surface in &p.surfaces {
                let first = (indices.len() + surface.start) * std::mem::size_of::<u32>();
                draws.push(Draw {
                    face: surface.face,
                    maps: surface.maps,
                    first: i32::try_from(first).map_err(|_| "Indexpuffer zu groß")?,
                    count: i32::try_from(surface.count).map_err(|_| "Zu viele Dreiecke")?,
                    texture: surface.texture,
                    cutout: surface.cutout,
                });
            }
            parts.push(draws);
            indices.extend(p.mesh.indices.iter().map(|&i| i + base));
        }
        // Die Eingaben wurden auf endliche Werte, Dimensionen und Indizes geprüft.
        unsafe {
            let program = compile(gl, VERTEX, FRAGMENT)?;
            let index = gl
                .create_buffer()
                .inspect_err(|_| gl.delete_program(program))?;
            let mut gpu = Geometry {
                gl: gl.clone(),
                program,
                index,
                textures: Vec::new(),
            };
            gl.active_texture(glow::TEXTURE0);
            for t in &model.textures {
                let texture = gl.create_texture()?;
                gpu.textures.push(texture);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    t.width as i32,
                    t.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&t.rgba)),
                );
                for (key, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::REPEAT),
                    (glow::TEXTURE_WRAP_T, glow::REPEAT),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
                }
                gl.generate_mipmap(glow::TEXTURE_2D);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            Self::bind(
                Arc::new(gpu),
                fit,
                Arc::new(vertices),
                Arc::new(parts),
                model.motion.is_some(),
                Some(&indices),
            )
        }
    }

    pub(super) fn animated(
        gl: &Arc<glow::Context>,
        model: &Model,
        count: usize,
    ) -> Result<Vec<Arc<Self>>, String> {
        if count == 0 {
            return Ok(Vec::new());
        }
        let first = Arc::new(Self::upload(gl, model, ([0.; 3], 1.))?);
        let mut instances = vec![first.clone()];
        for _ in 1..count {
            let copy = Self::bind(
                first.gpu.clone(),
                first.fit,
                first.rest.clone(),
                first.parts.clone(),
                true,
                None,
            )?;
            instances.push(Arc::new(copy));
        }
        Ok(instances)
    }

    fn bind(
        gpu: Arc<Geometry>,
        fit: Fit,
        rest: Arc<Vec<[f32; 8]>>,
        parts: Arc<Vec<Vec<Draw>>>,
        dynamic: bool,
        indices: Option<&[u32]>,
    ) -> Result<Self, String> {
        let gl = gpu.gl.clone();
        unsafe {
            let vao = gl.create_vertex_array()?;
            let mut scene = Self {
                rest,
                fit,
                gl: gl.clone(),
                gpu,
                vao,
                buffers: Vec::new(),
                parts,
                terrain: Terrain::default(),
                bounds: Vec::new(),
            };
            let buffer = gl.create_buffer()?;
            scene.buffers.push(buffer);
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&scene.rest),
                if dynamic {
                    glow::DYNAMIC_DRAW
                } else {
                    glow::STATIC_DRAW
                },
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(scene.gpu.index));
            if let Some(indices) = indices {
                gl.buffer_data_u8_slice(
                    glow::ELEMENT_ARRAY_BUFFER,
                    bytemuck::cast_slice(indices),
                    glow::STATIC_DRAW,
                );
            }
            for (i, n, offset) in [(0, 3, 0), (1, 3, 12), (2, 2, 24)] {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, n, glow::FLOAT, false, 32, offset);
            }
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            Ok(scene)
        }
    }

    fn write(&self, vertices: &[[f32; 8]]) {
        // Der erste Puffer ist der Vertexpuffer. Der Indexpuffer bleibt gleich.
        unsafe {
            self.gl
                .bind_buffer(glow::ARRAY_BUFFER, Some(self.buffers[0]));
            self.gl
                .buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, bytemuck::cast_slice(vertices));
            self.gl.bind_buffer(glow::ARRAY_BUFFER, None);
        }
    }
    pub(super) fn update(
        &self,
        meshes: &[MeshData],
        (center, radius): ([f32; 3], f32),
        frame: &mut Vec<[f32; 8]>,
    ) {
        if frame.is_empty() {
            frame.extend_from_slice(&self.rest);
        }
        let mut it = frame.iter_mut();
        for mesh in meshes {
            for (i, position) in mesh.positions.iter().enumerate() {
                let Some(vertex) = it.next() else { return };
                for j in 0..3 {
                    vertex[j] = (position[j] - center[j]) / radius;
                }
                if let Some(normal) = mesh.normals.get(i) {
                    vertex[3..6].copy_from_slice(normal);
                }
            }
        }
        self.write(frame);
    }
    fn paint(
        &self,
        size: Vec2,
        cam: Camera,
        textured: bool,
        light: bool,
        visible: &[bool],
        layer: Layer<'_>,
    ) {
        // egui_glow setzt Viewport und Scissor vor dem Callback und stellt
        // seine Zeichenparameter danach wieder her.
        let gl = &self.gl;
        unsafe {
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            if layer.placement.is_none() {
                gl.clear(glow::DEPTH_BUFFER_BIT);
            }
            gl.disable(glow::BLEND);
            gl.use_program(Some(self.gpu.program));
            gl.bind_vertex_array(Some(self.vao));
            let uniform = |name| gl.get_uniform_location(self.gpu.program, name);
            if let Some(view) = layer.view {
                let inv = 1. / (view.fov * 0.5).tan();
                gl.uniform_4_f32(
                    uniform("camera").as_ref(),
                    view.yaw,
                    view.pitch,
                    inv,
                    inv * size.x / size.y,
                );
                gl.uniform_3_f32_slice(uniform("observer").as_ref(), &view.eye);
                if let Some(lighting) = layer.lighting {
                    lighting.apply(gl, self.gpu.program, view.eye);
                }
                let (offset, yaw) = layer.placement.unwrap_or_default();
                gl.uniform_3_f32_slice(uniform("placement").as_ref(), &offset);
                gl.uniform_2_f32(uniform("facing").as_ref(), yaw.cos(), yaw.sin());
            } else {
                let scale = cam.zoom * size.min_elem() * 0.88;
                gl.uniform_4_f32(
                    uniform("camera").as_ref(),
                    cam.yaw,
                    cam.pitch,
                    scale / size.x,
                    scale / size.y,
                );
                gl.uniform_2_f32(
                    uniform("pan").as_ref(),
                    2. * cam.shift.x / size.x,
                    -2. * cam.shift.y / size.y,
                );
            }
            gl.uniform_1_i32(uniform("lit").as_ref(), light as i32);
            gl.uniform_1_i32(uniform("landscape").as_ref(), layer.view.is_some() as i32);
            gl.active_texture(glow::TEXTURE0);
            gl.uniform_1_i32(uniform("albedo").as_ref(), 0);
            gl.uniform_1_i32(uniform("shapeMask").as_ref(), 1);
            gl.uniform_1_i32(uniform("iris").as_ref(), 2);
            gl.uniform_1_i32(uniform("eyeEnv").as_ref(), 3);
            for (unit, key) in [
                (3, "colorB"),
                (4, "normalB"),
                (5, "specularB"),
                (6, "mixing"),
                (7, "fixedDepth"),
                (8, "movingDepth"),
                (9, "dayGrade"),
                (10, "blockOcclusion"),
                (11, "blockEdges"),
                (12, "nearDepth"),
            ] {
                gl.uniform_1_i32(uniform(key).as_ref(), unit);
            }
            if layer.view.is_some() {
                self.bind_terrain();
            }
            let atlas = uniform("atlas");
            let eye = uniform("useEye");
            let detail = uniform("useSurfaceMaps");
            for (part, p) in self
                .parts
                .iter()
                .enumerate()
                .filter(|(i, _)| visible.get(*i).copied().unwrap_or(true))
                .flat_map(|(i, draws)| draws.iter().map(move |d| (i, d)))
            {
                let texture = p.texture.map(|i| self.gpu.textures[i]);
                gl.bind_texture(glow::TEXTURE_2D, texture);
                gl.uniform_1_i32(
                    uniform("useTexture").as_ref(),
                    (textured && texture.is_some()) as i32,
                );
                if layer.view.is_some() {
                    let maps = p
                        .texture
                        .and_then(|i| self.terrain.maps.get(i))
                        .copied()
                        .flatten();
                    gl.uniform_1_i32(uniform("voxel").as_ref(), maps.is_some() as i32);
                    if let Some(m) = maps {
                        for (unit, slot) in [
                            (glow::TEXTURE1, m.normal),
                            (glow::TEXTURE2, m.specular),
                            (glow::TEXTURE3, m.other[0]),
                            (glow::TEXTURE4, m.other[1]),
                            (glow::TEXTURE5, m.other[2]),
                        ] {
                            gl.active_texture(unit);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.gpu.textures[slot]));
                        }
                        gl.active_texture(glow::TEXTURE0);
                    }
                }
                let face = p.face.filter(|_| textured && texture.is_some());
                let [x, y, cell_size] = face.map_or([0., 0., 0.], |f| f.cell);
                gl.uniform_4_f32(
                    atlas.as_ref(),
                    x,
                    y,
                    cell_size,
                    face.map_or(0.5, |f| f.threshold),
                );
                let layers = face.and_then(|f| f.eye);
                let maps = p
                    .maps
                    .filter(|_| light && textured && texture.is_some() && face.is_none());
                gl.uniform_1_i32(detail.as_ref(), maps.is_some() as i32);
                gl.uniform_1_i32(eye.as_ref(), layers.is_some() as i32);
                let reflection = face.and_then(|f| f.environment);
                gl.uniform_1_i32(
                    uniform("useReflection").as_ref(),
                    reflection.is_some() as i32,
                );
                if let Some([first, second]) = layers.or(maps) {
                    if let Some(env) = reflection {
                        gl.active_texture(glow::TEXTURE3);
                        gl.bind_texture(glow::TEXTURE_2D, Some(self.gpu.textures[env]));
                    }
                    for (unit, id) in [(glow::TEXTURE1, first), (glow::TEXTURE2, second)] {
                        gl.active_texture(unit);
                        gl.bind_texture(glow::TEXTURE_2D, Some(self.gpu.textures[id]));
                    }
                    gl.active_texture(glow::TEXTURE0);
                }
                gl.uniform_1_i32(uniform("cutout").as_ref(), p.cutout as i32);
                self.draw_part(
                    self.gpu.program,
                    part,
                    p,
                    layer
                        .view
                        .map(|v| terrain::View::Camera(v, size.x / size.y)),
                );
            }
            for unit in (0..=12).rev() {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            gl.bind_vertex_array(None);
            gl.disable(glow::DEPTH_TEST);
        }
    }
}

pub(super) fn compile(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    let version = if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\n"
    } else {
        "#version 330 core\n"
    };
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl
                .create_shader(kind)
                .inspect_err(|_| gl.delete_program(program))?;
            gl.shader_source(shader, &format!("{version}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let error = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                gl.delete_program(program);
                return Err(error);
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            let error = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(error);
        }
        Ok(program)
    }
}

const VERTEX: &str = r#"
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv0;
layout(location=3) in vec4 corner;
layout(location=4) in mat4 instanceMatrix;
uniform bool instanced;
uniform vec4 camera;
uniform vec2 pan;
uniform bool landscape;
uniform vec3 placement;
uniform vec3 observer;
uniform vec2 facing;
out vec3 pos;
out vec3 norm;
out vec2 uv;
out vec4 tileUV;
vec3 rotate(vec3 v) {
    vec2 s=sin(camera.xy), c=cos(camera.xy);
    float z=c.x*v.z-s.x*v.x;
    return vec3(c.x*v.x+s.x*v.z, c.y*v.y-s.y*z, s.y*v.y+c.y*z);
}
vec3 orient(vec3 v) {
    return vec3(facing.x*v.x+facing.y*v.z,v.y,facing.x*v.z-facing.y*v.x);
}
void main() {
    uv=uv0;
    vec2 samplePoint=(0.5+127.0*corner.zw)/128.0;
    vec2 column=mod(corner.xy,4.0);
    vec2 row=floor(corner.xy/4.0);
    tileUV=(vec4(column.x,row.x,column.y,row.y)+samplePoint.xyxy)/vec4(4.,15.,4.,15.);
    if(landscape) {
        pos=instanced ? (instanceMatrix*vec4(position,1.)).xyz : orient(position)+placement;
        norm=instanced ? mat3(instanceMatrix)*normal : orient(normal);
        vec3 v=pos-observer;
        vec2 s=sin(camera.xy), c=cos(camera.xy);
        float forward=s.x*v.x-c.x*v.z;
        float depth=c.y*forward+s.y*v.y;
        vec2 screen=vec2(c.x*v.x+s.x*v.z,c.y*v.y-s.y*forward);
        const float nearZ=0.05, farZ=340.0;
        gl_Position=vec4(screen*camera.zw,((farZ+nearZ)*depth-2.0*nearZ*farZ)/(farZ-nearZ),depth);
        return;
    }
    pos=rotate(position);
    norm=rotate(normal);
    float w=1.0-pos.z*0.25;
    gl_Position=vec4(pos.xy*camera.zw+pan*w,-pos.z*0.6,w);
}
"#;

const FRAGMENT: &str = r#"
in vec3 pos;
in vec3 norm;
in vec2 uv;
in vec4 tileUV;
uniform sampler2D albedo;
uniform sampler2D shapeMask;
uniform sampler2D iris;
uniform sampler2D eyeEnv;
uniform bool useReflection;
uniform vec4 atlas;
uniform bool useEye;
uniform bool useTexture;
uniform bool useSurfaceMaps;
uniform bool lit;
uniform bool landscape;
uniform bool voxel;
uniform bool useBlockAtlas;
uniform vec2 edgeRange;
uniform sampler2D blockOcclusion;
uniform sampler2D blockEdges;
uniform sampler2D colorB;
uniform sampler2D normalB;
uniform sampler2D specularB;
uniform sampler2D mixing;
uniform vec3 observer;
uniform bool hasDepth;
uniform bool hasDaylight;
uniform vec3 sunlight;
uniform vec3 ambientLight[6];
uniform float fogDensity;
uniform vec2 sunSlope;
uniform vec3 regions[2];
#ifdef GL_ES
precision highp sampler2DShadow;
#endif
uniform sampler2DShadow fixedDepth;
uniform sampler2DShadow movingDepth;
uniform sampler2DShadow nearDepth;
uniform vec3 nearRegion;
uniform sampler2D dayGrade;

float visibility(sampler2DShadow depthMap,vec3 p,vec3 region) {
    vec2 at=(p.xz-sunSlope*p.y-region.xy)*region.z+0.5;
    if(any(lessThan(at,vec2(0.0))) || any(greaterThan(at,vec2(1.0)))) return 1.0;
    return texture(depthMap,vec3(at,1.0-(p.y+0.012)/80.0));
}
float staticVisibility(vec3 p,vec3 n) {
    vec2 at=(p.xz-sunSlope*p.y-nearRegion.xy)*nearRegion.z;
    float edge=max(abs(at.x),abs(at.y));
    float farWeight=smoothstep(0.38,0.49,edge);
    float farLight=1.0;
    if(farWeight>0.0) farLight=visibility(fixedDepth,p+n*0.062,regions[0]);
    if(farWeight>=1.0) return farLight;
    float texel=1.0/float(textureSize(nearDepth,0).x);
    float stepSize=texel/nearRegion.z;
    vec3 surface=p+n*stepSize*1.6;
    vec2 q=(surface.xz-sunSlope*surface.y-nearRegion.xy)*nearRegion.z+0.5;
    float z=1.0-(surface.y+0.35*stepSize)/80.0;
    vec2 d=vec2(0.68,-0.68)*texel;
    float local=texture(nearDepth,vec3(q+d.xx,z))+texture(nearDepth,vec3(q+d.xy,z))
              + texture(nearDepth,vec3(q+d.yx,z))+texture(nearDepth,vec3(q+d.yy,z));
    return mix(local*0.25,farLight,farWeight);
}
vec3 skyLight(vec3 n) {
    vec3 sides=n.x>0.0?ambientLight[0]:ambientLight[1];
    vec3 ends=n.z>0.0?ambientLight[2]:ambientLight[3];
    vec3 vertical=n.y>0.0?ambientLight[4]:ambientLight[5];
    return n.x*n.x*sides+n.z*n.z*ends+n.y*n.y*vertical;
}
vec3 grade(vec3 rgb) {
    vec3 at=clamp(rgb,0.0,1.0)*15.0;
    vec2 coord=vec2(16.0*floor(at.b)+at.r+0.5,at.g+0.5)/vec2(256.0,16.0);
    vec2 next=coord+vec2(at.b>=15.0 ? 0.0 : 0.0625,0.0);
    return mix(textureLod(dayGrade,coord,0.0).rgb,textureLod(dayGrade,next,0.0).rgb,fract(at.b));
}

uniform bool cutout;
out vec4 color;

// Aus den tatsächlich gezeichneten Dreiecken, auch in der aktuellen
// Gelenkpose. Im Vorpass von Build 36731 zeigt +Y der Normalkarte nach -V.
vec3 mappedNormal(vec3 n,vec3 detail) {
    vec3 px=dFdx(pos), py=dFdy(pos);
    vec2 ux=dFdx(uv), uy=dFdy(uv);
    float det=ux.x*uy.y-ux.y*uy.x;
    vec3 tangent=(px*uy.y-py*ux.y)*sign(det);
    tangent-=n*dot(n,tangent);
    if(dot(tangent,tangent)<1e-30) return n;
    tangent=normalize(tangent);
    vec3 bitangent=cross(n,tangent);
    vec3 v=(py*ux.x-px*uy.x)*sign(det);
    if(dot(bitangent,v)>0.0) bitangent=-bitangent;
    vec3 perturbed=mat3(tangent,bitangent,n)*detail;
    return dot(perturbed,perturbed)>1e-12 ? normalize(perturbed) : n;
}

void main() {
    vec3 n=dot(norm,norm)>0.001 ? norm : cross(dFdx(pos),dFdy(pos));
    n=dot(n,n)>1e-18 ? normalize(n) : vec3(0.,0.,1.);
    if(!landscape && n.z<0.0) n=-n;
    vec2 sampleUV=atlas.z>0.0 ? atlas.xy+clamp(uv,0.0,1.0)*atlas.z : uv;
    vec4 texel=useTexture ? texture(albedo,sampleUV) : vec4(0.72,0.79,0.85,1.0);
    vec3 base=texel.rgb;
    vec3 surfaceNormal=n;
    float occlusion=1.0;
    vec3 material=vec3(0.0);
    if(useSurfaceMaps) {
        vec4 bump=texture(shapeMask,uv);
        n=mappedNormal(n,bump.agr*2.0-1.0);
        occlusion=bump.b;
        material=texture(iris,uv).rgb;
    }
    if(useEye) {
        float mask=texture(shapeMask,sampleUV).r;
        vec4 pupil=texture(iris,clamp(uv,0.0,1.0));
        vec3 reflection=useReflection ? texture(eyeEnv,uv).rgb : vec3(0.0);
        if(mask<atlas.w) discard;
        base=mix(base,pupil.rgb,pupil.a*texel.a)+reflection*texel.a;
    } else if(cutout && texel.a<atlas.w) discard;
    if(landscape) {
        vec3 sun=normalize(vec3(sunSlope.x,1.0,sunSlope.y));
        vec3 view=observer-pos;
        float distanceToEye=length(view);
        float glint=0.0;
        if(voxel) {
            // Der Atlas hat zwei unabhängige Kachelindizes pro Fläche.
            // Rot liefert die Abschattung, Grün das Gewicht der Außenkante.
            float rim=0.0;
            float t=0.0;
            vec3 rounded=vec3(0.,0.,1.);
            if(useBlockAtlas) {
                occlusion=texture(blockOcclusion,tileUV.xy).r;
                float fade=1.0-smoothstep(edgeRange.x,edgeRange.y,distanceToEye);
                rim=texture(blockOcclusion,tileUV.zw).g*fade;
                rounded=texture(blockEdges,tileUV.zw).rgb*2.0-1.0;
                vec2 plane=abs(n.x)>0.5 ? pos.zy : (abs(n.y)>0.5 ? pos.xz : pos.xy);
                t=clamp(texture(mixing,plane/32.).r-rim,0.0,1.0);
            }
            base=mix(base,texture(colorB,uv).rgb,t)*(1.0+0.15*rim);
            // BC3 speichert die Normale in A/G/R und die lokale
            // Abschattung in B. V nimmt im Texturbild nach unten zu.
            vec4 texNormal=mix(texture(shapeMask,uv),texture(normalB,uv),t);
            occlusion*=texNormal.b;
            vec3 bump=normalize(mix(texNormal.agr*2.0-1.0,rounded,rim));
            vec3 tangent=abs(n.y)>0.5 ? vec3(0,0,1) : vec3(-n.z,0,n.x);
            n=normalize(mat3(tangent,cross(tangent,n),n)*bump);
            material=mix(texture(iris,uv).rgb,texture(specularB,uv).rgb,t);
        }
        if(voxel || useSurfaceMaps) {
            vec3 halfVector=normalize(view/max(distanceToEye,0.001)+sun);
            glint=material.g*pow(max(0.0,dot(n,halfVector)),mix(16.0,128.0,material.g));
        }
        float key=max(0.0,dot(n,sun));
        float sunlit=1.0;
        if(hasDepth && key>0.0) {
            vec3 p=pos+surfaceNormal*0.062;
            sunlit=min(staticVisibility(pos,surfaceNormal),visibility(movingDepth,p,regions[1]));
        }
        vec3 ambient=hasDaylight ? skyLight(n) : vec3(0.6);
        vec3 direct=hasDaylight ? sunlight : vec3(3.0);
        vec3 light=ambient*occlusion+key*direct*sunlit;
        // Die Tageslichtwerte können über 1 liegen. Vor der begrenzten
        // Farbtabelle die Lichter stetig komprimieren, damit helle Rüstung,
        // Baumwolle und Knochen auch in der Sonne Zeichnung behalten.
        vec3 diffuse=pow(base,vec3(2.2));
        vec3 shine=mix(vec3(0.16),diffuse,material.b);
        vec3 linear=diffuse*(light+material.r)+glint*sunlit*shine;
        vec3 bright=max(vec3(0.0),linear-0.45);
        linear=min(linear,vec3(0.45))+0.55*(1.0-exp(-bright/0.55));
        vec3 rgb=pow(max(vec3(0.0),linear),vec3(1.0/2.2));
        if (hasDaylight) rgb=grade(rgb);
        float density=hasDaylight ? fogDensity : 2.0;
        float fog=1.0-exp(-0.000023*density*distanceToEye*distanceToEye);
        color=vec4(mix(rgb,vec3(0.73,0.88,0.96),fog),1.0);
        return;
    }
    float key=max(0.0,dot(n,normalize(vec3(-0.4,0.7,0.6))));
    float shade=useTexture ? 0.78+0.29*key : 0.54+0.55*key;
    color=vec4(base*(lit ? shade*mix(0.5,1.0,occlusion) : 1.0),1.0);
}
"#;
