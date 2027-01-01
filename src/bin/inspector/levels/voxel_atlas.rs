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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_complete_atlas_resolves_all_neighbourhoods() {
        let masks: Vec<_> = (0..=255u8).filter(|&v| pattern(v) == v).collect();
        assert_eq!(masks.len(), 47);
        assert_eq!(pattern(1), 0b0011_0001);
        assert_eq!(pattern(8), 0b1001_1000);
        let mut image = Texture {
            width: 512,
            height: 1920,
            rgba: vec![255; 512 * 1920 * 4],
        };
        assert!(Tiles::read(&image).is_none());
        for (i, &mask) in masks.iter().enumerate() {
            for y in 0..128 {
                for x in 0..128 {
                    let above = y < 16;
                    let below = y > 111;
                    let left = x < 16;
                    let right = x > 111;
                    let covered = [
                        above,
                        right,
                        below,
                        left,
                        left && above,
                        right && above,
                        right && below,
                        left && below,
                    ];
                    if covered
                        .iter()
                        .enumerate()
                        .any(|(b, &on)| on && mask & (1 << b) != 0)
                    {
                        let j = (128 * (i / 4) + y) * 512 + 128 * (i % 4) + x;
                        image.rgba[j * 4] = 0;
                    }
                }
            }
        }
        let layout = Tiles::read(&image).unwrap();
        for m in 0..=255u8 {
            assert_eq!(masks[layout.get(m) as usize], pattern(m));
        }
        image.rgba.pop();
        assert!(Tiles::read(&image).is_none());
    }
}
