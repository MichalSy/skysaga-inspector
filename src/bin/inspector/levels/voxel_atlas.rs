//! Anordnung aus dem roten Kanal von ambientOcclusionAtlas lesen. Jede
//! der 15 Reihen enthält vier gedrehte Fassungen derselben Nachbarschaft.
use skysaga_inspector::bpc_texture::Texture;

pub(super) struct Tiles([u8; 256]);

// Die unteren vier Bits sind die Seiten oben, rechts, unten, links.
// Danach folgen die Ecken ab links oben im Uhrzeigersinn. Eine ganze
// Seite verdeckt auch ihre beiden Ecken. So bleiben 47 Kombinationen.
fn pattern(mask: u8) -> u8 {
    let sides = mask & 15;
    mask | ((sides | (sides << 1) | (sides >> 3)) << 4)
}

impl Tiles {
    pub fn read(texture: &Texture) -> Option<Self> {
        if (texture.width, texture.height) != (512, 1920) || texture.rgba.len() != 512 * 1920 * 4 {
            return None;
        }
        let mut tiles = [u8::MAX; 256];
        for i in 0..60 {
            // Im Inneren der Randstreifen prüfen. BC3 rundet nahe der Kanten.
            let mut mask = 0u8;
            for (bit, (x, y)) in [
                (64, 10),
                (117, 64),
                (64, 117),
                (10, 64),
                (10, 10),
                (117, 10),
                (117, 117),
                (10, 117),
            ]
            .into_iter()
            .enumerate()
            {
                let p = (i / 4 * 128 + y) * 512 + i % 4 * 128 + x;
                match texture.rgba[4 * p] {
                    0..=96 => mask |= 1 << bit,
                    192..=255 => {}
                    _ => return None,
                }
            }
            if mask != pattern(mask) {
                return None;
            }
            tiles[mask as usize] = tiles[mask as usize].min(i as u8);
        }
        for m in 0..=255u8 {
            let slot = tiles[pattern(m) as usize];
            if slot == u8::MAX {
                return None;
            }
            tiles[m as usize] = slot;
        }
        Some(Self(tiles))
    }

    pub fn get(&self, mask: u8) -> u8 {
        self.0[mask as usize]
    }
}
