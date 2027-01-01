//! Zusatzdaten des ChunkSpawner-Passes. Modelle und Figuren behalten ihr
//! übliches Vertexformat. Nur die Landschaft hat einen zweiten Puffer.
use super::{Draw, Scene, WorldView};
use eframe::glow::{self, HasContext};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum View {
    Camera(WorldView, f32),
    Sun { region: [f32; 3], slope: [f32; 2] },
}

impl View {
    fn sees(self, (p, r): super::Fit) -> bool {
        match self {
            Self::Camera(cam, aspect) => cam.sees((p, r), aspect),
            Self::Sun { region, slope } => (0..2).all(|k| {
                let at = p[2 * k] - slope[k] * p[1] - region[k];
                at.abs() <= 0.5 / region[2] + r * slope[k].hypot(1.)
            }),
        }
    }
}

#[derive(Clone, Copy)]
pub struct BlockMaps {
    pub normal: usize,
    pub specular: usize,
    pub other: [usize; 3],
}

pub struct BlockAtlas {
    pub ambient: usize,
    pub edge: usize,
    pub noise: usize,
    pub range: [f32; 2],
}

// Spaltenweise für mat4. Die erste Drehung legt bei waagerechten
// Baumsegmenten die lokale Y-Achse des Originalmodells nach -Z.
#[derive(Clone, Copy)]
pub struct Transform([[f32; 4]; 4]);

impl Transform {
    pub fn new([x, y, z]: [f32; 3], yaw: f32, horizontal: bool) -> Self {
        let (s, c) = yaw.sin_cos();
        let up = [0., 1., 0., 0.];
        let forward = [s, 0., c, 0.];
        let (j, k) = if horizontal {
            ([-s, 0., -c, 0.], up)
        } else {
            (up, forward)
        };
        Self([[c, 0., -s, 0.], j, k, [x, y, z, 1.]])
    }

    pub fn point(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [a, b, c, t] = &self.0;
        std::array::from_fn(|i| a[i] * x + b[i] * y + c[i] * z + t[i])
    }
}

#[derive(Default)]
pub struct Terrain {
    pub maps: Vec<Option<BlockMaps>>,
    pub atlas: Option<BlockAtlas>,
    pub corners: Vec<[u8; 4]>,
    pub placements: BTreeMap<usize, Vec<Transform>>,
    buffer: Option<glow::Buffer>,
}

impl Scene {
    pub(super) fn set_terrain(&mut self, mut terrain: Terrain) -> Result<(), String> {
        if let Some(atlas) = &terrain.atlas {
            let mut corners = std::mem::take(&mut terrain.corners);
            if corners.len() > self.rest.len()
                || [atlas.ambient, atlas.edge, atlas.noise]
                    .iter()
                    .any(|&i| i >= self.textures.len())
            {
                return Err("Ungültige Blocktexturen oder Eckdaten".into());
            }
            // Im selben VAO stehen nach den Voxeln die normalen Objekte.
            // Alle Indizes müssen auch im Zusatzpuffer gültig sein.
            corners.resize(self.rest.len(), [0; 4]);
            let gl = &self.gl;
            unsafe {
                let buffer = gl.create_buffer()?;
                self.buffers.push(buffer);
                gl.bind_vertex_array(Some(self.vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::cast_slice(&corners),
                    glow::STATIC_DRAW,
                );
                gl.enable_vertex_attrib_array(3);
                gl.vertex_attrib_pointer_f32(3, 4, glow::UNSIGNED_BYTE, false, 4, 0);
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.bind_vertex_array(None);
            }
        }
        if !terrain.placements.is_empty() {
            if terrain.placements.keys().any(|&i| i >= self.parts.len()) {
                return Err("Objekt ohne Modell in der Landschaft".into());
            }
            let gl = &self.gl;
            unsafe {
                let buffer = gl.create_buffer()?;
                self.buffers.push(buffer);
                terrain.buffer = Some(buffer);
                gl.bind_vertex_array(Some(self.vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(buffer));
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::bytes_of(&Transform::new([0.; 3], 0., false).0),
                    glow::STREAM_DRAW,
                );
                for i in 0..4 {
                    gl.enable_vertex_attrib_array(4 + i);
                    gl.vertex_attrib_pointer_f32(4 + i, 4, glow::FLOAT, false, 64, i as i32 * 16);
                    gl.vertex_attrib_divisor(4 + i, 1);
                }
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.bind_vertex_array(None);
            }
        }
        self.terrain = terrain;
        Ok(())
    }

    pub(super) fn bind_terrain(&self) {
        let gl = &self.gl;
        unsafe {
            let uniform = |key| gl.get_uniform_location(self.program, key);
            let atlas = &self.terrain.atlas;
            gl.uniform_1_i32(uniform("useBlockAtlas").as_ref(), atlas.is_some() as i32);
            if let Some(a) = atlas {
                gl.uniform_2_f32_slice(uniform("edgeRange").as_ref(), &a.range);
                for (unit, slot) in [(6, a.noise), (10, a.ambient), (11, a.edge)] {
                    gl.active_texture(glow::TEXTURE0 + unit);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.textures[slot]));
                }
                gl.active_texture(glow::TEXTURE0);
            }
        }
    }
}

impl Scene {
    // Der Schattenpass braucht auch die Objekte außerhalb des Sichtfelds.
    // Im Kamerapass schicken wir pro Netz nur die sichtbaren Matrizen.
    pub(super) fn draw_part(&self, program: glow::Program, i: usize, d: &Draw, view: Option<View>) {
        let gl = &self.gl;
        let placements = self.terrain.placements.get(&i);
        unsafe {
            gl.uniform_1_i32(
                gl.get_uniform_location(program, "instanced").as_ref(),
                placements.is_some() as i32,
            );
            if let Some(poses) = placements {
                let bounds = self.bounds[i];
                let visible = poses
                    .iter()
                    .filter(|pose| {
                        let Some((view, (center, radius))) = view.zip(bounds) else {
                            return true;
                        };
                        view.sees((pose.point(center), radius))
                    })
                    .map(|p| p.0)
                    .collect::<Vec<_>>();
                if visible.is_empty() {
                    return;
                }
                gl.bind_buffer(glow::ARRAY_BUFFER, self.terrain.buffer);
                gl.buffer_data_u8_slice(
                    glow::ARRAY_BUFFER,
                    bytemuck::cast_slice(&visible),
                    glow::STREAM_DRAW,
                );
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.draw_elements_instanced(
                    glow::TRIANGLES,
                    d.count,
                    glow::UNSIGNED_INT,
                    d.first,
                    visible.len() as i32,
                );
            } else if view.is_none_or(|v| {
                self.bounds
                    .get(i)
                    .copied()
                    .flatten()
                    .is_none_or(|fit| v.sees(fit))
            }) {
                gl.draw_elements(glow::TRIANGLES, d.count, glow::UNSIGNED_INT, d.first);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_axes_have_original_length_after_turning() {
        let at = [1., 4., 3.];
        let upright = Transform::new(at, 0., false);
        assert_eq!(upright.point([0., 1., 0.]), [1., 5., 3.]);
        let branch = Transform::new(at, 0., true);
        assert_eq!(branch.point([0., 1., 0.]), [1., 4., 2.]);
        let side = Transform::new(at, std::f32::consts::FRAC_PI_2, true);
        let [x, y, z] = side.point([0., 1., 0.]);
        assert!(x.abs() < 1e-6 && (y - 4.).abs() < 1e-6 && (z - 3.).abs() < 1e-6);
    }
}
