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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Image,
    Cubemap,
    Skydome,
}

/// Bestimmt die Anordnung anhand von Kopf und Länge aller Mip-Ebenen.
/// Die Inventur liest dafür nur den Kopf, keine Bildflächen.
pub fn layout(header: &[u8], size: u32) -> io::Result<Layout> {
    let m = metadata(header)?;
    if is_cubemap(header, size) {
        return Ok(Layout::Cubemap);
    }
    if m.format == 150 {
        sky_layout(header, size as usize)?;
        return Ok(Layout::Skydome);
    }
    if PIXEL_OFFSET + chain_bytes(m, m.preview_format()?) != size as usize {
        return Err(invalid("Ungültige Länge der BPC-Textur"));
    }
    Ok(Layout::Image)
}

/// Die Bilderliste und das Einzelbild zeigen alle sechs Würfelseiten
/// in Archivfolge. Modelle erhalten weiterhin einzelne Oberflächen.
pub fn preview(payload: &[u8]) -> io::Result<Texture> {
    let size = u32::try_from(payload.len()).map_err(|_| invalid("Bild ist zu groß"))?;
    match layout(payload, size)? {
        Layout::Image => decode(payload),
        Layout::Skydome => decode_skydome(payload),
        Layout::Cubemap => {
            let faces = decode_cubemap(payload)?;
            let side = faces[0].width;
            let mut rgba = Vec::with_capacity(faces[0].rgba.len() * 6);
            let stride = side as usize * 4;
            for row in faces.as_chunks::<3>().0 {
                for y in 0..side as usize {
                    for face in row {
                        rgba.extend_from_slice(&face.rgba[y * stride..(y + 1) * stride]);
                    }
                }
            }
            Ok(Texture {
                width: side * 3,
                height: side * 2,
                rgba,
            })
        }
    }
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
fn is_cubemap(header: &[u8], size: u32) -> bool {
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

fn sky_layout(payload: &[u8], size: usize) -> io::Result<TextureMetadata> {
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
    if size != PIXEL_OFFSET + 2 * chain_bytes(m, Format::Bgra) {
        return Err(invalid("Ungültige Mip-Länge der Himmelstextur"));
    }
    Ok(m)
}

/// Code 150 enthält hier vier 16-Bit-Kanäle mit leerem niederwertigem Byte.
/// Die RGB-Reihenfolge ist aus den sichtbaren Tageshimmeln abgeleitet.
pub fn decode_skydome(payload: &[u8]) -> io::Result<Texture> {
    let m = sky_layout(payload, payload.len())?;
    let data = &payload[PIXEL_OFFSET..];
    if data.iter().step_by(2).any(|&v| v != 0) {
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
