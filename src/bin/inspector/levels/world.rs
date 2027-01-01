//! Freie räumliche Rekonstruktion des Waldpanoramas. Eine Rasterzelle
//! entspricht einer Modelleinheit. Die Kamera blickt anfangs in Richtung -Z.
use std::f32::consts::{FRAC_PI_2, PI};

pub const X: i32 = 106;
pub const Z: i32 = 110;
pub const HEIGHT: i32 = 60;
pub const GROUND: i32 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Block {
    Air,
    Grass,
    Dirt,
    Stone,
    Rock,
    Wood,
}

impl Block {
    pub fn name(self) -> &'static str {
        match self {
            Self::Air => "Air",
            Self::Grass => "Grass_Lime",
            Self::Dirt => "Dirt",
            Self::Stone => "Stone_Blue",
            Self::Rock => "Rock_Blue",
            Self::Wood => "Wood_Brown",
        }
    }
}

pub struct Placement {
    pub name: String,
    pub at: [f32; 3],
    pub yaw: f32,
}

#[derive(Clone, Copy)]
pub struct Tree {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub height: i32,
}

pub struct World {
    pub cells: Vec<Block>,
    pub props: Vec<Placement>,
    pub trees: Vec<Tree>,
    pub flags: Vec<[f32; 3]>,
}

pub fn hash(x: i32, z: i32, seed: u32) -> u32 {
    let mut m = (x as u32).wrapping_mul(0x9e3779b9) ^ (z as u32).wrapping_mul(0x85ebca6b) ^ seed;
    m = (m ^ (m >> 16)).wrapping_mul(0x7feb352d);
    m = (m ^ (m >> 15)).wrapping_mul(0x846ca68b);
    m ^ (m >> 16)
}

fn ground(x: i32, z: i32) -> i32 {
    // Freie Wiese, links flache Stufen, rechts ein steilerer Hang.
    let x = x as f32;
    let z = z as f32;
    let left = (-x - 14. + 3. * (z * 0.13).sin() + 0.20 * z.min(0.)).max(0.);
    let right = (x - 12. + 4. * (z * 0.11).sin() + 0.13 * z.min(0.)).max(0.);
    let ridge = 0.56 + 0.44 * ((z + 49.) * 0.043).cos();
    let east = right * (0.17 + 0.25 * ridge);
    let west = left * (0.12 + 0.10 * ((z + 18.) * 0.11).cos());
    let back =
        (z - 14. + (0.13 * x).sin() * 5.).max(0.) * (0.13 + 0.085 * ((x - 58.) * 0.081).cos());
    let front = (-z - 82.).max(0.) * 0.31;
    let h = east.max(west).max(front).max(back);
    let bump = ((x * 0.28).sin() + (z * 0.33).sin()) * 0.68 * ((h - 1.) * 0.3).clamp(0., 1.);
    let castle = ((-x - 47.).max(x - 10.))
        .max((z + 49.).max(-z - 86.))
        .max(0.);
    let step = if x >= 7. && z >= -1. && z < 14. + 0.08 * x {
        1.
    } else {
        0.
    };
    GROUND
        + (h + bump)
            .clamp(0., 25.)
            .min(castle * 0.45)
            .max(step)
            .floor() as i32
}

impl World {
    fn index(x: i32, y: i32, z: i32) -> Option<usize> {
        if !(-X..X).contains(&x) || !(-Z..Z).contains(&z) || !(0..HEIGHT).contains(&y) {
            return None;
        }
        Some((((z + Z) * 2 * X + x + X) * HEIGHT + y) as usize)
    }
    pub fn get(&self, x: i32, y: i32, z: i32) -> Block {
        Self::index(x, y, z).map_or(Block::Air, |i| self.cells[i])
    }
    fn put(&mut self, x: i32, y: i32, z: i32, b: Block) {
        if let Some(i) = Self::index(x, y, z) {
            self.cells[i] = b
        }
    }
    pub fn top(&self, x: i32, z: i32) -> Option<i32> {
        let start = Self::index(x, 0, z)?;
        self.cells[start..start + HEIGHT as usize]
            .iter()
            .rposition(|b| *b != Block::Air)
            .map(|p| p as i32)
    }
    pub fn place(&mut self, name: &str, at: [f32; 3], yaw: f32) {
        self.props.push(Placement {
            name: name.into(),
            at,
            yaw,
        });
    }
    fn prop(&mut self, name: &str, x: f32, z: f32, yaw: f32) {
        self.place(
            name,
            [x, ground(x.floor() as i32, z.floor() as i32) as f32, z],
            yaw,
        );
    }
    fn flag(&mut self, x: f32, y: i32, z: f32) {
        self.flags.push([x, (GROUND + y) as f32, z])
    }

    fn fill(&mut self, from: [i32; 3], to: [i32; 3], b: Block) {
        for z in from[2]..=to[2] {
            for x in from[0]..=to[0] {
                for y in from[1]..=to[1] {
                    self.put(x, GROUND + y, z, b);
                }
            }
        }
    }

    fn tower(&mut self, x: i32, z: i32, n: i32, h: i32) {
        // Zinnen, Lichtschlitze und eine begehbare obere Plattform.
        use Block::*;
        let end = x + n - 1;
        for i in 0..n {
            for y in 0..h {
                let merlon = y == h - 1 && i % 2 != 0 && i != n - 1;
                let slit = (i == 2 || i == n - 3) && ((h - 10..h - 8).contains(&y) || y == h - 4);
                if merlon || slit {
                    continue;
                }
                for (u, v) in [(x + i, z), (x + i, z - n + 1), (x, z - i), (end, z - i)] {
                    self.put(u, GROUND + y, v, if y < 2 { Rock } else { Stone });
                }
            }
        }
        for y in [h - 12, h - 5, h - 3] {
            self.fill([x + 1, y, z - n + 2], [end - 1, y, z - 1], Stone);
        }
        for y in (5..h - 13).step_by(6) {
            self.fill([x + 1, y, z - n + 2], [end - 2, y, z - 1], Wood);
        }
        for u in [x, end] {
            self.fill([u, 0, z + 1], [u, h - 14, z + 1], Stone);
            self.fill([u, h - 4, z + 1], [u, h - 3, z + 1], Stone);
        }
        for u in [x + 2, end - 2] {
            self.put(u, GROUND + h - 3, z + 1, Stone);
        }
        self.fill([x + n / 2 - 1, 0, z - 1], [x + n / 2, 2, z], Air);
    }

    fn castle(&mut self) {
        use Block::*;
        // Die Front liegt rund 56 Rastereinheiten vom Beobachter entfernt.
        // Die Rückseite, der Hof und die Innenräume sind frei ergänzt.
        for x in -38..0 {
            self.fill(
                [x, 0, -66],
                [x, if x % 2 == 0 { 27 } else { 26 }, -64],
                Stone,
            );
            self.fill(
                [x, 0, -84],
                [x, if x % 2 == 0 { 19 } else { 18 }, -82],
                Stone,
            );
        }
        for x in [-40, -2] {
            self.fill([x, 0, -84], [x + 2, 18, -65], Stone);
        }
        self.fill([-25, 0, -67], [-19, 6, -63], Air);
        self.fill([-24, 7, -67], [-20, 8, -63], Air);
        self.fill([-23, 9, -67], [-21, 9, -63], Air);
        for x in [-31, -13] {
            self.fill([x, 23, -64], [x + 4, 23, -63], Stone);
            self.fill([x + 2, 20, -64], [x + 2, 22, -64], Air);
        }
        self.tower(-43, -61, 11, 28);
        self.tower(-20, -68, 9, 43);
        self.tower(-6, -56, 11, 42);
        self.tower(1, -73, 9, 30);
        // Rechts auskragender Wehrgang.
        self.fill([4, 13, -70], [11, 14, -58], Stone);
        self.fill([5, 12, -69], [10, 12, -59], Rock);
        self.fill([5, 11, -68], [9, 11, -60], Rock);
        for x in [-6, -3, 0, 4] {
            self.fill([x, 0, -56], [x, 30, -55], Stone);
            self.put(x, GROUND + 31, -56, Stone);
        }
        self.fill([-2, 0, -56], [0, 2, -55], Air);
        for x in -37..-2 {
            for z in -81..-64 {
                self.put(
                    x,
                    GROUND - 1,
                    z,
                    if (x + z) % 4 == 0 { Rock } else { Stone },
                );
            }
        }
        // Je ein Mast auf den vorderen Eckzinnen. Wie die Standarte
        // am Tor sitzt er in Originalgröße auf der Blockoberfläche.
        self.flag(4.5, 42, -55.5);
        self.flag(-19.5, 43, -67.5);
        self.flag(-25.5, 0, -61.5);
        self.prop("Door_Metal_Gate_Double", -22., -66.5, PI);
        self.prop("Cart_A", -15., -60.5, 0.65);
        self.prop("Barrel_A", -14., -58.5, 0.);
        self.prop("Chest_Big", -21., -76., PI);
        self.prop("Crate_A", -23.5, -76., 0.17);
        self.prop("Crate_A", -24.8, -75.5, 0.43);
        self.prop("CrumbleVoxel", -26.5, -75.5, 0.);
        self.prop("Damaged_Stone_Voxel", -27.5, -75.5, 0.);
    }

    fn forest(&mut self) {
        let mut tree = |x: i32, z: i32, h: i32| {
            if self
                .trees
                .iter()
                .all(|t| (t.x - x).pow(2) + (t.z - z).pow(2) >= 16)
            {
                self.trees.push(Tree {
                    x,
                    y: ground(x, z),
                    z,
                    height: h,
                })
            }
        };
        // Markante Bäume auf allen vier Seiten der Lichtung.
        for (x, z, h) in [
            (-11, -22, 17),
            (12, -10, 10),
            (8, 27, 19),
            (-14, -7, 14),
            (-20, -1, 18),
            (-21, 6, 21),
            (-24, 14, 18),
            (-18, 20, 16),
            (-20, 25, 15),
            (-26, -13, 15),
            (-28, -20, 17),
            (-34, -35, 10),
            (-31, -40, 8),
            (-37, -42, 9),
            (-43, -45, 11),
            (-46, -41, 10),
            (-35, -47, 10),
            (41, -55, 10),
            (46, -57, 12),
            (50, -54, 11),
            (53, -60, 10),
            (49, 8, 13),
            (56, -2, 10),
            (22, -66, 12),
            (23, -58, 7),
        ] {
            tree(x, z, h)
        }
        for (cx, cz, num, spread) in [
            (-60, -63, 15, 23),
            (-43, 25, 20, 19),
            (-35, 58, 8, 15),
            (57, -61, 20, 24),
            (69, 53, 22, 22),
            (35, 73, 9, 16),
            (79, -12, 7, 9),
            (-76, 1, 8, 17),
            (27, -92, 16, 14),
            (-68, 68, 6, 16),
        ] {
            for i in 0..num {
                let h = hash(cx + i, cz, 3812);
                let x = cx + (h % spread) as i32 - spread as i32 / 2;
                let z = cz + ((h >> 16) % spread) as i32 - spread as i32 / 2;
                tree(x, z, 10 + (h >> 24) as i32 % 9);
            }
        }
    }
    fn glade(&mut self) {
        for (name, x, z, yaw) in [
            ("Shrub_CottonPlant_A", 5.5, -6.5, 0.2),
            ("Shrub_A", -3.3, -16.5, 1.),
            ("Shrub_A", 10.9, -21.5, 2.),
            ("Shrub_B", 13.5, -26.5, 0.5),
            ("Shrub_CottonPlant_A", 8.5, -36.5, 1.),
            ("Mushroom_Field_A", 9.5, 5.5, 0.3),
            ("Mushroom_Field_B", 13., -11., 1.),
            ("Rock_A", -18.5, 11.5, 0.2),
            ("Tree_Stump_A", -16.5, 6.5, 0.3),
            ("Tree_Log_A", -15.5, 7.5, 0.6),
            ("Tent", 12.5, -24., PI),
            ("Barrel_A", 10.1, -23.5, 0.),
            ("Crate_A", 9.5, -22.4, 0.18),
            ("Light_Lantern_A", 8.6, -22., 0.),
            ("Camp_Fire", 6.5, -21.5, 0.5),
            ("Cart_A", 15.5, -20.5, FRAC_PI_2),
        ] {
            self.prop(name, x, z, yaw)
        }
        self.flag(15.5, 0, -22.5);
    }
    pub fn build() -> Self {
        let mut w = Self {
            cells: vec![Block::Air; (4 * X * Z * HEIGHT) as usize],
            props: vec![],
            trees: vec![],
            flags: vec![],
        };
        for z in -Z..Z {
            for x in -X..X {
                let y = ground(x, z);
                for h in 0..y {
                    w.put(
                        x,
                        h,
                        z,
                        if h == y - 1 {
                            Block::Grass
                        } else {
                            Block::Dirt
                        },
                    )
                }
            }
        }
        w.castle();
        w.forest();
        w.glade();
        w
    }
}

pub fn floor(x: f32, z: f32) -> f32 {
    ground(x.floor() as i32, z.floor() as i32) as f32
}

impl World {
    fn landing(&self, x: f32, z: f32, start: i32) -> Option<f32> {
        let (i, k) = (x.floor() as i32, z.floor() as i32);
        (1..=start.min(HEIGHT))
            .rev()
            .find(|&y| {
                self.get(i, y - 1, k) != Block::Air
                    && self.get(i, y, k) == Block::Air
                    && self.get(i, y + 1, k) == Block::Air
            })
            .map(|y| y as f32 + 1.65)
    }
    pub fn land(&self, eye: &mut [f32; 3]) {
        let [x, y, z] = *eye;
        eye[1] = self
            .landing(x, z, y as i32)
            .or_else(|| self.landing(x, z, HEIGHT))
            .unwrap_or(GROUND as f32 + 1.65);
    }
    pub fn walk(&self, eye: &mut [f32; 3], dx: f32, dz: f32) {
        // X und Z getrennt auflösen. So kann man an einer Wand entlanggehen.
        for (axis, d, max) in [(0, dx, 99.), (2, dz, 102.)] {
            let mut next = *eye;
            next[axis] = (next[axis] + d).clamp(-max, max);
            let Some(y) = self.landing(next[0], next[2], eye[1] as i32) else {
                continue;
            };
            if y - eye[1] > 1.01
                || self.trees.iter().any(|t| {
                    let sx = t.x as f32 + 0.5 - next[0];
                    let sz = t.z as f32 + 0.5 - next[2];
                    sx * sx + sz * sz < 0.44 && y < (t.y + t.height) as f32
                })
            {
                continue;
            }
            next[1] = y;
            *eye = next;
        }
    }
}
