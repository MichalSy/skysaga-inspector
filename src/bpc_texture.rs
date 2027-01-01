//! Lesende Vorschau für BPC-v6-Texturen aus Build 36731.
//! Der Aufrufer prüft den BPC-Eintrag (Typ 0) und liest dessen Nutzdaten.

use std::io;

const PIXEL_OFFSET: usize = 124;
const MAX_DIMENSION: u32 = 8192;
const MAX_RGBA_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureMetadata {
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub flags: u16,
    /// Roher BPC-v6-Formatcode.
    pub format: u8,
    pub levels: u8,
}

impl TextureMetadata {
    /// Prüft Format und Grenzen anhand des Kopfs, aber nicht die Nutzdatenlänge.
    pub fn supports_preview(self) -> bool {
        self.preview_format().is_ok()
    }

    fn preview_format(self) -> io::Result<Format> {
        if self.flags != 0 || self.depth != 1 {
            return Err(unsupported("BPC-Textur ist keine unterstützte 2D-Textur"));
        }
        let format = match self.format {
            1 => Format::Bgra,
            19 => Format::Bc1,
            21 => Format::Bc2,
            23 => Format::Bc3,
            _ => return Err(unsupported("Unbekanntes BPC-Texturformat")),
        };
        if self.width == 0 || self.height == 0 {
            return Err(invalid("Ungültige BPC-Texturabmessungen"));
        }
        if self.width > MAX_DIMENSION || self.height > MAX_DIMENSION {
            return Err(invalid(
                "BPC-Texturabmessungen überschreiten das Vorschau-Limit",
            ));
        }
        if self.width as usize * self.height as usize * 4 > MAX_RGBA_BYTES {
            return Err(invalid("BPC-Textur überschreitet das RGBA-Speicherlimit"));
        }
        if self.levels == 0
            || u32::from(self.levels) > u32::BITS - self.width.max(self.height).leading_zeros()
        {
            return Err(invalid("Ungültige BPC-Mip-Anzahl"));
        }
        Ok(format)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    /// Zeilenweise RGBA8-Pixel in gespeicherter Orientierung, ohne Farbraumumrechnung.
    pub rgba: Vec<u8>,
}

/// Liest den Kopf auch für nicht dekodierbare Formate. Prüft nicht die Pixeldaten.
pub fn metadata(payload: &[u8]) -> io::Result<TextureMetadata> {
    let header = payload
        .get(..PIXEL_OFFSET)
        .ok_or_else(|| invalid("BPC-Texturkopf ist unvollständig"))?;
    let word = |n| u16::from_le_bytes([header[n], header[n + 1]]);
    let meta = TextureMetadata {
        width: u32::from(word(84)),
        height: u32::from(word(86)),
        depth: u32::from(word(88)),
        flags: word(90),
        format: header[92],
        levels: header[94],
    };
    if meta.width == 0 || meta.height == 0 || meta.depth == 0 || meta.levels == 0 {
        return Err(invalid("Ungültige BPC-Texturabmessungen oder Mip-Anzahl"));
    }
    Ok(meta)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Bgra,
    Bc1,
    Bc2,
    Bc3,
}

impl Format {
    fn block_bytes(self) -> usize {
        if self == Self::Bc1 { 8 } else { 16 }
    }

    fn level_bytes(self, width: usize, height: usize) -> usize {
        match self {
            Self::Bgra => width * height * 4,
            _ => width.div_ceil(4) * height.div_ceil(4) * self.block_bytes(),
        }
    }
}

/// Dekodiert nur die größte Mip-Ebene einer linearen 2D-Textur ohne Sonderflags.
/// Die Länge der vollständigen Mip-Kette wird geprüft, weitere Ebenen bleiben ungenutzt.
pub fn decode(payload: &[u8]) -> io::Result<Texture> {
    let meta = metadata(payload)?;
    let format = meta.preview_format()?;
    decode_chain(meta, format, &payload[PIXEL_OFFSET..])
}

/// Eine Kachel aus einer VoxelDefinition mit m_addTexturesToAtlas.
/// Ihre 256 oder 512 Texel umfassen vier bzw. acht Rastereinheiten.
/// Der Acht-Pixel-Rand auf jeder Seite gehört zur Atlasfilterung. Eine
/// einzeln wiederholte Textur muss stattdessen an der Nutzfläche umbrechen.
pub fn decode_voxel_tile(payload: &[u8]) -> io::Result<Texture> {
    let m = metadata(payload)?;
    if m.width != m.height || !matches!(m.width, 256 | 512) || payload[96..98] != 1u16.to_le_bytes()
    {
        return Err(unsupported("Keine unterstützte Voxel-Kachel"));
    }
    let mut t = decode(payload)?;
    let stride = t.width as usize * 4;
    let width = stride - 16 * 4;
    let height = t.height as usize - 16;
    if t.rgba[..16 * stride] != t.rgba[height * stride..]
        || t.rgba
            .chunks_exact(stride)
            .any(|line| line[..16 * 4] != line[width..])
    {
        return Err(invalid("Der Rand der Voxel-Kachel ist nicht periodisch"));
    }
    for y in 0..height {
        let start = (y + 8) * stride + 8 * 4;
        t.rgba.copy_within(start..start + width, y * width);
    }
    t.rgba.truncate(height * width);
    t.width -= 16;
    t.height -= 16;
    Ok(t)
}

// Der Kopf enthält ab 112 je Fläche zwölf weitere Bytes. Bei einer
// Cubemap folgen sechs vollständige BC3-Ketten hintereinander.
const CUBE_OFFSET: usize = 112 + 6 * 12;

fn cube_layout(header: &[u8]) -> io::Result<(TextureMetadata, usize)> {
    let m = metadata(header)?;
    if m.flags != 2
        || m.depth != 1
        || m.format != 23
        || m.width != m.height
        || m.width > 1024
        || header[96..98] != 6u16.to_le_bytes()
        || u32::from(m.levels) > u32::BITS - m.width.leading_zeros()
    {
        return Err(unsupported("Keine unterstützte BC3-Cubemap"));
    }
    let stride = chain_bytes(m, Format::Bc3);
    Ok((m, stride))
}

/// Prüft nur den Kopf und die erwartete Größe, ohne die Pixel zu laden.
pub(crate) fn is_cubemap(header: &[u8], size: u32) -> bool {
    cube_layout(header).is_ok_and(|(_, stride)| CUBE_OFFSET + 6 * stride == size as usize)
}

/// Dekodiert die sechs Flächen in Archivfolge (+X, -X, +Y, -Y, +Z, -Z).
pub fn decode_cubemap(payload: &[u8]) -> io::Result<[Texture; 6]> {
    let (meta, stride) = cube_layout(payload)?;
    if payload.len() != CUBE_OFFSET + 6 * stride {
        return Err(invalid("Ungültige Länge der sechs Cubemap-Flächen"));
    }
    payload[CUBE_OFFSET..]
        .chunks_exact(stride)
        .map(|data| decode_chain(meta, Format::Bc3, data))
        .collect::<io::Result<Vec<_>>>()?
        .try_into()
        .map_err(|_| invalid("Unvollständige Cubemap"))
}

/// Speziell für Verweise aus SkydomeData. Code 150 enthält in dieser
/// Variante vier 16-Bit-Kanäle mit leerem niederwertigem Byte. Die
/// RGB-Reihenfolge ist aus den sichtbaren Tageshimmeln abgeleitet.
pub fn decode_skydome(payload: &[u8]) -> io::Result<Texture> {
    let m = metadata(payload)?;
    if m.format != 150
        || m.flags != 0
        || m.depth != 1
        || m.width != m.height
        || m.width > 512
        || u32::from(m.levels) > u32::BITS - m.width.leading_zeros()
        || payload[96..98] != 1u16.to_le_bytes()
    {
        return Err(unsupported("Keine unterstützte Himmelstextur"));
    }
    let data = &payload[PIXEL_OFFSET..];
    if data.len() != 2 * chain_bytes(m, Format::Bgra) || data.iter().step_by(2).any(|&v| v != 0) {
        return Err(invalid("Ungültige Kanäle oder Mip-Länge der Himmelstextur"));
    }
    let n = m.width as usize * m.height as usize * 4;
    let rgba = data[1..].iter().step_by(2).take(n).copied().collect();
    Ok(Texture {
        width: m.width,
        height: m.height,
        rgba,
    })
}

fn chain_bytes(meta: TextureMetadata, format: Format) -> usize {
    let (width, height) = (meta.width as usize, meta.height as usize);
    (0..meta.levels)
        .map(|level| format.level_bytes((width >> level).max(1), (height >> level).max(1)))
        .sum()
}

fn decode_chain(meta: TextureMetadata, format: Format, data: &[u8]) -> io::Result<Texture> {
    let (width, height) = (meta.width as usize, meta.height as usize);
    let rgba_bytes = width * height * 4;
    if data.len() != chain_bytes(meta, format) {
        return Err(invalid(
            "BPC-Texturgröße stimmt nicht mit der Mip-Kette überein",
        ));
    }
    let base = &data[..format.level_bytes(width, height)];
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(rgba_bytes)
        .map_err(|_| io::Error::other("Nicht genug Speicher für die BPC-Texturvorschau"))?;
    if format == Format::Bgra {
        for p in base.as_chunks::<4>().0 {
            rgba.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
        }
    } else {
        rgba.resize(rgba_bytes, 0);
        let blocks_wide = width.div_ceil(4);
        for (i, block) in base.chunks_exact(format.block_bytes()).enumerate() {
            let (x, y) = ((i % blocks_wide) * 4, (i / blocks_wide) * 4);
            let pixels = decode_block(format, block);
            for dy in 0..(height - y).min(4) {
                for dx in 0..(width - x).min(4) {
                    let dst = ((y + dy) * width + x + dx) * 4;
                    rgba[dst..dst + 4].copy_from_slice(&pixels[dy * 4 + dx]);
                }
            }
        }
    }
    Ok(Texture {
        width: meta.width,
        height: meta.height,
        rgba,
    })
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn unsupported(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

fn rgb565(packed: u16) -> [u8; 4] {
    let r = ((packed >> 11) & 31) as u8;
    let g = ((packed >> 5) & 63) as u8;
    let b = (packed & 31) as u8;
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
        255,
    ]
}

fn mix(a: u8, b: u8, weight_a: u16, weight_b: u16) -> u8 {
    ((u16::from(a) * weight_a + u16::from(b) * weight_b) / (weight_a + weight_b)) as u8
}

fn mix_color(a: [u8; 4], b: [u8; 4], weight_a: u16, weight_b: u16) -> [u8; 4] {
    std::array::from_fn(|i| mix(a[i], b[i], weight_a, weight_b))
}

fn decode_block(format: Format, block: &[u8]) -> [[u8; 4]; 16] {
    let color = if format == Format::Bc1 {
        block
    } else {
        &block[8..]
    };
    let c0 = u16::from_le_bytes([color[0], color[1]]);
    let c1 = u16::from_le_bytes([color[2], color[3]]);
    let a = rgb565(c0);
    let b = rgb565(c1);
    let palette = if format == Format::Bc1 && c0 <= c1 {
        [a, b, mix_color(a, b, 1, 1), [0; 4]]
    } else {
        [a, b, mix_color(a, b, 2, 1), mix_color(a, b, 1, 2)]
    };
    let color_bits = u32::from_le_bytes([color[4], color[5], color[6], color[7]]);
    let mut pixels = std::array::from_fn(|i| palette[((color_bits >> (2 * i)) & 3) as usize]);
    if format == Format::Bc2 {
        for (i, pixel) in pixels.iter_mut().enumerate() {
            pixel[3] = ((block[i / 2] >> (4 * (i % 2))) & 15) * 17;
        }
    } else if format == Format::Bc3 {
        let alpha = bc3_alphas(block[0], block[1]);
        let mut bits = [0; 8];
        bits[..6].copy_from_slice(&block[2..8]);
        let alpha_bits = u64::from_le_bytes(bits);
        for (i, pixel) in pixels.iter_mut().enumerate() {
            pixel[3] = alpha[((alpha_bits >> (3 * i)) & 7) as usize];
        }
    }
    pixels
}

fn bc3_alphas(a: u8, b: u8) -> [u8; 8] {
    let mut alpha = [a, b, 0, 0, 0, 0, 0, 255];
    let span = if a > b { 7 } else { 5 };
    for j in 1..span {
        alpha[usize::from(j) + 1] = mix(a, b, span - j, j);
    }
    alpha
}

/// Eine 16³-Farbtabelle aus MaterialBehaviour.m_colourLUTTexture, Build 36731.
/// Der 256 × 16-Streifen enthält sechzehn 16 × 16-Ebenen. Die Reihenfolge
/// Rot, Blau, Grün ist aus dem Vergleich mit den Materialfarben abgeleitet.
pub struct ColourLut(Texture);

impl ColourLut {
    pub fn decode(payload: &[u8]) -> io::Result<Self> {
        let meta = metadata(payload)?;
        if (
            meta.width,
            meta.height,
            meta.depth,
            meta.flags,
            meta.format,
            meta.levels,
        ) != (256, 16, 1, 0, 1, 1)
            || payload[96..98] != 1u16.to_le_bytes()
            || payload.len() != PIXEL_OFFSET + 4096 * 4
        {
            return Err(invalid("Ungültige Materialfarbtabelle"));
        }
        Ok(Self(decode(payload)?))
    }

    /// Trilineare Abtastung. Der Alpha-Kanal der Vorlage bleibt erhalten.
    pub fn apply(&self, rgba: &mut [u8; 4]) {
        let [r, g, b, _] = *rgba;
        let base = |x: u8| usize::from(x) / 17;
        let phase = |x: u8| f32::from(x % 17) / 17.;
        let [u, v, w] = [r, g, b].map(phase);
        let sample = |i: usize, j: usize, k: usize| {
            let at =
                ((base(g) + j).min(15) * 256 + (base(b) + k).min(15) * 16 + (base(r) + i).min(15))
                    * 4;
            &self.0.rgba[at..at + 3]
        };
        let colors = [
            sample(0, 0, 0),
            sample(1, 0, 0),
            sample(0, 1, 0),
            sample(1, 1, 0),
            sample(0, 0, 1),
            sample(1, 0, 1),
            sample(0, 1, 1),
            sample(1, 1, 1),
        ];
        let mix = |x: f32, y: f32, t: f32| x + t * (y - x);
        for (c, target) in rgba[..3].iter_mut().enumerate() {
            let row = |i: usize| mix(f32::from(colors[i][c]), f32::from(colors[i + 1][c]), u);
            *target = mix(mix(row(0), row(2), v), mix(row(4), row(6), v), w).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(width: u16, height: u16, format: u8, levels: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; PIXEL_OFFSET];
        bytes[84..86].copy_from_slice(&width.to_le_bytes());
        bytes[86..88].copy_from_slice(&height.to_le_bytes());
        bytes[88] = 1;
        bytes[92] = format;
        bytes[94] = levels;
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn voxel_tile_checks_both_periodic_borders_and_keeps_raw_preview() {
        for size in [256usize, 512] {
            let period = size - 16;
            let mut data = fixture(size as u16, size as u16, 1, 1, &[]);
            data[96] = 1;
            for y in 0..size {
                for x in 0..size {
                    data.extend([0, (y % period) as u8, (x % period) as u8, 255]);
                }
            }
            let tile = decode_voxel_tile(&data).unwrap();
            assert_eq!(tile.width, period as u32);
            assert_eq!(tile.rgba.len(), period * period * 4);
            assert_eq!(tile.rgba[..4], [8, 8, 0, 255]);
            assert_eq!(tile.rgba[tile.rgba.len() - 4..], [7, 7, 0, 255]);
            assert_eq!(decode(&data).unwrap().width, size as u32);
            for i in [31 * size, 31, period * size + 50, 70 * size + period] {
                data[PIXEL_OFFSET + i * 4] ^= 1;
                assert!(decode_voxel_tile(&data).is_err());
                data[PIXEL_OFFSET + i * 4] ^= 1;
            }
        }
        assert!(decode_voxel_tile(&fixture(8, 8, 1, 1, &[0; 256])).is_err());
    }

    #[test]
    fn material_lut_checks_layout_and_interpolates_rgb_only() {
        let mut data = Vec::new();
        for green in 0..16u8 {
            for blue in 0..16u8 {
                for red in 0..16u8 {
                    data.extend([blue * 17, green * 17, red * 17, 255]);
                }
            }
        }
        let mut bytes = fixture(256, 16, 1, 1, &data);
        bytes[96] = 1;
        let lut = ColourLut::decode(&bytes).unwrap();
        for pixel in [
            [0, 0, 0, 1],
            [255, 255, 255, 7],
            [32, 191, 84, 255],
            [142, 0, 255, 0],
        ] {
            let mut out = pixel;
            lut.apply(&mut out);
            assert_eq!(out, pixel);
        }
        assert!(ColourLut::decode(&bytes[..bytes.len() - 1]).is_err());
        bytes[96] = 6;
        assert!(ColourLut::decode(&bytes).is_err());
        bytes[96] = 1;
        bytes[92] = 23;
        assert!(ColourLut::decode(&bytes).is_err());
    }

    #[test]
    fn sky_channels_and_mips_are_checked() {
        let mut bytes = fixture(2, 2, 150, 2, &[0, 2, 0, 56, 0, 94, 0, 255].repeat(5));
        bytes[96] = 1;
        assert_eq!(
            decode_skydome(&bytes).unwrap().rgba,
            [2, 56, 94, 255].repeat(4)
        );
        assert!(decode_skydome(&bytes[..bytes.len() - 1]).is_err());
        for (i, v) in [(84, 3), (90, 2), (92, 1), (94, 4), (96, 6), (124, 1)] {
            let mut bad = bytes.clone();
            bad[i] = v;
            assert!(decode_skydome(&bad).is_err());
        }
    }

    #[test]
    fn cubemap_faces_have_independent_mip_chains() {
        let mut bytes = fixture(4, 4, 23, 2, &[]);
        bytes[90] = 2;
        bytes[96] = 6;
        bytes.resize(CUBE_OFFSET, 0);
        for i in 1..=6 {
            let mut face = [0; 32];
            face[0] = 10 * i;
            face[16] = 99;
            bytes.extend_from_slice(&face);
        }
        assert!(is_cubemap(&bytes[..124], bytes.len() as u32));
        assert!(decode(&bytes).is_err());
        let faces = decode_cubemap(&bytes).unwrap();
        assert_eq!(faces.map(|t| t.rgba[3]), [10, 20, 30, 40, 50, 60]);
        for (i, v) in [(84, 0), (86, 8), (90, 0), (92, 19), (94, 8), (96, 5)] {
            let mut bad = bytes.clone();
            bad[i] = v;
            assert!(decode_cubemap(&bad).is_err());
        }
        assert!(decode_cubemap(&bytes[..bytes.len() - 1]).is_err());
        bytes.push(0);
        assert!(decode_cubemap(&bytes).is_err());
    }

    #[test]
    fn bgra_swaps_color_channels_and_ignores_later_mips() {
        let payload = fixture(2, 1, 1, 2, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(metadata(&payload).unwrap().levels, 2);
        assert!(
            metadata(&payload[..PIXEL_OFFSET])
                .unwrap()
                .supports_preview()
        );
        let image = decode(&payload).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.rgba, [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn bc1_uses_both_palette_modes_and_clips_partial_blocks() {
        let blocks = [
            0x00, 0xf8, 0x1f, 0, 0xe4, 0, 0, 0, 0, 0, 0xe0, 7, 0x0e, 0, 0, 0,
        ];
        let image = decode(&fixture(6, 1, 19, 1, &blocks)).unwrap();
        assert_eq!(
            image.rgba,
            [
                255, 0, 0, 255, 0, 0, 255, 255, 170, 0, 85, 255, 85, 0, 170, 255, 0, 127, 0, 255,
                0, 0, 0, 0
            ]
        );
    }

    #[test]
    fn bc2_decodes_explicit_alpha_and_always_uses_four_colors() {
        let block = [0xf1, 0, 0, 0, 0, 0, 0, 0, 0x1f, 0, 0, 0xf8, 0x0e, 0, 0, 0];
        let image = decode(&fixture(2, 1, 21, 1, &block)).unwrap();
        assert_eq!(image.rgba, [85, 0, 170, 17, 170, 0, 85, 255]);
    }

    #[test]
    fn bc3_decodes_alpha_in_both_modes() {
        for (a, b, expected) in [(70, 0, [60, 10, 30]), (0, 50, [10, 255, 40])] {
            // Alphaindizes 2, 7, 5, mit dem dritten Index über einer Bytegrenze.
            let block = [a, b, 0x7a, 1, 0, 0, 0, 0, 0xe0, 7, 0, 0, 0, 0, 0, 0];
            let image = decode(&fixture(3, 1, 23, 1, &block)).unwrap();
            assert_eq!(
                image.rgba,
                [
                    0,
                    255,
                    0,
                    expected[0],
                    0,
                    255,
                    0,
                    expected[1],
                    0,
                    255,
                    0,
                    expected[2]
                ]
            );
        }
    }

    #[test]
    fn validates_header_and_exact_chain_length() {
        assert!(metadata(&[0; 123]).is_err());
        for (w, h, m) in [(8193, 1, 1), (4096, 4096, 1), (1, 1, 2)] {
            assert!(
                !metadata(&fixture(w, h, 1, m, &[]))
                    .unwrap()
                    .supports_preview()
            );
        }
        for (width, height, levels, bytes) in [
            (0, 1, 1, 0),
            (1, 1, 0, 4),
            (1, 1, 2, 8),
            (1, 1, 1, 3),
            (1, 1, 1, 5),
            (2, 1, 2, 8),
            (8193, 1, 1, 0),
            (4096, 4096, 1, 0),
        ] {
            let payload = fixture(width, height, 1, levels, &vec![0; bytes]);
            assert_eq!(
                decode(&payload).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn unsupported_variants_still_have_readable_metadata() {
        for (format, flags, depth) in [(83, 0, 1), (23, 2, 1), (19, 0, 2), (1, 4, 1)] {
            let mut payload = fixture(1, 1, format, 1, &[]);
            payload[88] = depth;
            payload[90] = flags;
            let meta = metadata(&payload).unwrap();
            assert!(!meta.supports_preview());
            assert_eq!(
                (meta.format, meta.flags, meta.depth),
                (format, u16::from(flags), u32::from(depth))
            );
            assert_eq!(
                decode(&payload).unwrap_err().kind(),
                io::ErrorKind::Unsupported
            );
        }
    }
}
