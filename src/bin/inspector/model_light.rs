//! Gerichtetes Licht für die Landschaft. Die unbewegliche Geometrie wird
//! einmal aus Sonnenrichtung gezeichnet, die beweglichen Modelle pro Pose.
use super::{Instance, Scene, compile, terrain::View};
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Mutex};

pub struct Daylight {
    pub sun: [f32; 3],
    pub ambient: [[f32; 3]; 6],
    pub fog: f32,
    pub grade: usize,
}

pub struct Lighting {
    daylight: Option<Daylight>,
    grade: Option<glow::Texture>,
    depth: Option<Shadows>,
}

// Projektion entlang der Sonne auf die Ebene y=0. Die Richtung und die
// Abdeckung der beiden Karten sind an der Rekonstruktion ausgerichtet.
const SUN: [f32; 2] = [0.99, 1.05];
const MAPS: [[f32; 3]; 2] = [[-20., -16., 1. / 288.], [-24., -48., 1. / 128.]];

// 32 Blöcke in der Nähe statt 288 für die ganze Welt. Den Ausschnitt
// an einem festen Raster in der Lichtprojektion ausrichten, damit der
// Schatten beim Drehen und Gehen nicht über das Laub wandert.
fn near_region([x, y, z]: [f32; 3]) -> [f32; 3] {
    let snap = |v: f32| (v / 4.).round() * 4.;
    [snap(x - SUN[0] * y), snap(z - SUN[1] * y), 1. / 32.]
}

impl Lighting {
    pub fn new(world: &Scene, daylight: Option<Daylight>) -> Self {
        let grade = daylight
            .as_ref()
            .and_then(|d| world.gpu.textures.get(d.grade).copied());
        let depth = Shadows::new(&world.gl)
            .inspect(|shadows| {
                shadows.render(0, MAPS[0], |program| {
                    world.cast_shadow(program, [0.; 3], 0., None)
                });
            })
            .map_err(|e| eprintln!("Schatten der Levelvorschau deaktiviert. {e}"))
            .ok();
        Self {
            daylight,
            grade,
            depth,
        }
    }

    pub fn update(&self, world: &Scene, models: &[Instance], eye: [f32; 3]) {
        if let Some(depth) = &self.depth {
            let region = near_region(eye);
            let mut last = depth.last.lock().unwrap_or_else(|e| e.into_inner());
            if *last != Some(region) {
                let area = Some(View::Sun { region, slope: SUN });
                depth.render(2, region, |program| {
                    world.cast_shadow(program, [0.; 3], 0., area)
                });
                *last = Some(region);
            }
            depth.render(1, MAPS[1], |program| {
                for m in models {
                    m.scene.cast_shadow(program, m.at, m.yaw, None)
                }
            });
        }
    }

    pub fn apply(&self, gl: &glow::Context, program: glow::Program, eye: [f32; 3]) {
        unsafe {
            let uniform = |k| gl.get_uniform_location(program, k);
            gl.uniform_2_f32_slice(uniform("sunSlope").as_ref(), &SUN);
            gl.uniform_1_i32(uniform("hasDepth").as_ref(), self.depth.is_some() as i32);
            if let Some(maps) = &self.depth {
                gl.uniform_3_f32_slice(uniform("regions[0]").as_ref(), MAPS.as_flattened());
                gl.uniform_3_f32_slice(uniform("nearRegion").as_ref(), &near_region(eye));
                for (unit, map) in [7, 8, 12].into_iter().zip(&maps.layers) {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(glow::TEXTURE_2D, Some(map.texture));
                }
            }
            gl.uniform_1_i32(uniform("hasDaylight").as_ref(), self.grade.is_some() as i32);
            if let Some(day) = &self.daylight {
                gl.uniform_3_f32_slice(uniform("sunlight").as_ref(), &day.sun);
                gl.uniform_3_f32_slice(
                    uniform("ambientLight[0]").as_ref(),
                    day.ambient.as_flattened(),
                );
                gl.uniform_1_f32(uniform("fogDensity").as_ref(), day.fog);
                gl.active_texture(glow::TEXTURE9);
                gl.bind_texture(glow::TEXTURE_2D, self.grade);
            }
            gl.active_texture(glow::TEXTURE0);
        }
    }
}

struct Depth {
    gl: Arc<glow::Context>,
    frame: glow::Framebuffer,
    texture: glow::Texture,
    width: i32,
}

impl Drop for Depth {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_framebuffer(self.frame);
            self.gl.delete_texture(self.texture);
        }
    }
}

impl Depth {
    fn new(gl: &Arc<glow::Context>, width: i32) -> Result<Self, String> {
        unsafe {
            let width = width.min(gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE));
            let texture = gl.create_texture()?;
            let frame = gl
                .create_framebuffer()
                .inspect_err(|_| gl.delete_texture(texture))?;
            let map = Self {
                gl: gl.clone(),
                frame,
                texture,
                width,
            };
            let draw = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let read = gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as _,
                width,
                width,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                glow::PixelUnpackData::Slice(None),
            );
            for (p, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
                (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.draw_buffers(&[glow::NONE]);
            gl.read_buffer(glow::NONE);
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, draw);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, read);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(format!("Unvollständiger Tiefenpuffer ({status:x})"));
            }
            Ok(map)
        }
    }
}

struct Shadows {
    gl: Arc<glow::Context>,
    program: glow::Program,
    layers: [Depth; 3],
    last: Mutex<Option<[f32; 3]>>,
}

impl Drop for Shadows {
    fn drop(&mut self) {
        unsafe { self.gl.delete_program(self.program) }
    }
}

impl Shadows {
    fn new(gl: &Arc<glow::Context>) -> Result<Self, String> {
        let layers = [
            Depth::new(gl, 4096)?,
            Depth::new(gl, 2048)?,
            Depth::new(gl, 3072)?,
        ];
        let program = compile(gl, VERTEX, FRAGMENT)?;
        Ok(Self {
            gl: gl.clone(),
            layers,
            program,
            last: Mutex::new(None),
        })
    }

    fn render(&self, which: usize, region: [f32; 3], draw: impl FnOnce(glow::Program)) {
        let gl = &self.gl;
        let map = &self.layers[which];
        unsafe {
            let previous = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(map.frame));
            gl.viewport(0, 0, map.width, map.width);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.use_program(Some(self.program));
            gl.active_texture(glow::TEXTURE0);
            let uniform = |k| gl.get_uniform_location(self.program, k);
            gl.uniform_2_f32_slice(uniform("sunSlope").as_ref(), &SUN);
            gl.uniform_3_f32_slice(uniform("region").as_ref(), &region);
            gl.uniform_1_i32(uniform("albedo").as_ref(), 0);
            draw(self.program);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
            gl.disable(glow::DEPTH_TEST);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, previous);
            let [x, y, w, h] = viewport;
            gl.viewport(x, y, w, h);
            if scissor {
                gl.enable(glow::SCISSOR_TEST)
            }
        }
    }
}

impl Scene {
    fn cast_shadow(&self, program: glow::Program, at: [f32; 3], yaw: f32, area: Option<View>) {
        let gl = &self.gl;
        unsafe {
            gl.bind_vertex_array(Some(self.vao));
            let uniform = |k| gl.get_uniform_location(program, k);
            gl.uniform_3_f32_slice(uniform("placement").as_ref(), &at);
            gl.uniform_2_f32(uniform("facing").as_ref(), yaw.cos(), yaw.sin());
            let cutout = uniform("cutout");
            for (i, d) in self
                .parts
                .iter()
                .enumerate()
                .flat_map(|(i, draws)| draws.iter().map(move |d| (i, d)))
            {
                gl.uniform_1_i32(cutout.as_ref(), (d.cutout && d.texture.is_some()) as i32);
                if d.cutout {
                    gl.bind_texture(glow::TEXTURE_2D, d.texture.map(|i| self.gpu.textures[i]));
                }
                self.draw_part(program, i, d, area);
            }
        }
    }
}

const VERTEX: &str = r#"
layout(location=0) in vec3 position;
layout(location=2) in vec2 uv0;
layout(location=4) in mat4 instanceMatrix;
uniform bool instanced;
uniform vec3 placement;
uniform vec2 facing;
uniform vec2 sunSlope;
uniform vec3 region;
out vec2 uv;
void main(){
    vec3 p=instanced ? (instanceMatrix*vec4(position,1.)).xyz : vec3(facing.x*position.x+facing.y*position.z,position.y,facing.x*position.z-facing.y*position.x)+placement;
    vec2 at=(p.xz-sunSlope*p.y-region.xy)*region.z;
    gl_Position=vec4(2.0*at,1.0-p.y/40.0,1.0);
    uv=uv0;
}
"#;

const FRAGMENT: &str = r#"
in vec2 uv;
uniform bool cutout;
uniform sampler2D albedo;
void main(){
    if(cutout && texture(albedo,uv).a<0.5) discard;
}
"#;
