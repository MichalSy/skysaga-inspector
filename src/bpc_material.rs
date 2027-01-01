//! Materialbereiche im Actor (Typ 1) und Standardbelegungen der
//! Material-Pässe (Typ 16, Build 36731).
//! Ein belegter Slot aus MaterialAppearance (Typ 36) hat Vorrang.

const HEADER: usize = 64;
const ENTRY: usize = 16;
const PASS: usize = 192;
const SLOT: usize = 72;

fn offset(bytes: &[u8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(bytes.get(..8)?.try_into().ok()?)).ok()
}

pub(crate) struct Section {
    pub start: u32,
    pub count: u32,
    pub seed: u64,
    pub appearance: u64,
    pub prepass: Option<u64>,
}

// Erste Detailstufe des zweiten Passes. Nur mit übereinstimmenden
// Indexbereichen lassen sich Parameter aus dem Vorpass zuordnen.
fn prepass(actor: &[u8], table: usize, n: usize, i: usize, range: &[u8]) -> Option<u64> {
    let lods = usize::from(*actor.get(138)?);
    if lods == 0 || *actor.get(139)? < 2 {
        return None;
    }
    // Starre Knoten haben einen Zeiger pro Pass. Direkte Netze haben
    // einen pro Pass und LOD. Beide speichern den Bereich am Ende.
    let stride = range.len();
    let step = if stride == 16 { 8 } else { lods * 8 };
    let record = offset(actor.get(table..)?.get(step..)?)?;
    let mesh = actor.get(record..)?.get(..76)?;
    if record < 140 || mesh[72..76] != (n as u32).to_le_bytes() {
        return None;
    }
    let mat = offset(&mesh[40..])?;
    let draw = offset(&mesh[32..])?;
    if mat < 140
        || draw.checked_sub(mat)? != n * 88
        || actor
            .get(draw..)?
            .get((i + 1) * stride - 8..(i + 1) * stride)?
            != &range[stride - 8..]
    {
        return None;
    }
    let entry = actor.get(mat..draw)?.get(i * 88..)?;
    if entry[4..8] != (i as u32).to_le_bytes() {
        return None;
    }
    Some(u64::from_le_bytes(entry[16..24].try_into().ok()?))
}

#[derive(serde::Serialize)]
pub(crate) struct Face {
    kind: &'static str,
    grid: u8,
    index: u8,
    threshold: f32,
}

// Typ 16. Die Parametertabelle nennt pro CRC32 das Register im Block
// der Standardwerte. Das Raster 5×5 ist für diese beiden Parametergruppen
// im zugehörigen Bildshader (Typ 18, Build 36731) belegt.
struct Parameters<'a> {
    slots: &'a [[u8; 16]],
    values: &'a [[u8; 16]],
}

impl<'a> Parameters<'a> {
    fn first(data: &'a [u8], passes: u32) -> Option<Self> {
        let header = data.get(..80)?;
        let first = HEADER + passes as usize * ENTRY;
        if header[17] != 16
            || header[20..24] != (data.len() as u32).to_le_bytes()
            || offset(&header[24..])? != HEADER
            || header[32..36] != passes.to_le_bytes()
            || offset(&header[64..])? != first
        {
            return None;
        }
        let pass = data.get(first..)?.get(..PASS)?;
        let table = |pointer: usize, length: usize| {
            let count = u32::from_le_bytes(pass[length..length + 4].try_into().ok()?) as usize;
            let at = offset(&pass[pointer..])?;
            if !(1..=256).contains(&count) || at < first + passes as usize * PASS {
                return None;
            }
            Some(data.get(at..)?.get(..count * 16)?.as_chunks::<16>().0)
        };
        Some(Self {
            slots: table(72, 168)?,
            values: table(112, 120)?,
        })
    }

    fn register(&self, key: &[u8]) -> Option<[f32; 4]> {
        let crc = crate::bpc_crc::crc32(key, 0).to_le_bytes();
        let mut matches = self.slots.iter().filter(|p| p[..4] == crc);
        let reg = u32::from_le_bytes(matches.next()?[8..12].try_into().ok()?) as usize;
        let bytes = self.values.get(reg)?.as_chunks::<4>().0;
        matches
            .next()
            .is_none()
            .then(|| std::array::from_fn(|i| f32::from_le_bytes(bytes[i])))
    }
}

pub(crate) fn edge_highlight_range(data: &[u8]) -> Option<[f32; 2]> {
    let [near, far, ..] = Parameters::first(data, 2)?.register(b"cedgehighlightrange")?;
    (near >= 0. && near < far && far.is_finite()).then_some([near, far])
}

pub(crate) fn face(data: &[u8]) -> Option<Face> {
    let params = Parameters::first(data, 3)?;
    let parameter = |key: &[u8]| {
        let value = params.register(key)?[0];
        value.is_finite().then_some(value)
    };
    let (kind, index) = match (
        parameter(b"mouthindex"),
        parameter(b"shapeindexleft"),
        parameter(b"shapeindexright"),
    ) {
        (Some(index), None, None) if parameter(b"mouthsize") == Some(1.) => ("mouth", index),
        (None, Some(left), Some(right)) if left == right && parameter(b"eyescale") == Some(1.) => {
            ("eye", left)
        }
        _ => return None,
    };
    let threshold = parameter(b"thresh")?;
    if !(0.0..25.0).contains(&index) || index.fract() != 0.0 || !(0.0..=1.0).contains(&threshold) {
        return None;
    }
    Some(Face {
        kind,
        grid: 5,
        index: index as u8,
        threshold,
    })
}

/// Hauptpass, LOD 0. Das gleiche Netz kann z. B. Mund, Kopf und Augen
/// enthalten. Seine Bereiche müssen den Indexpuffer lückenlos aufteilen.
pub(crate) fn sections(actor: &[u8], node: Option<usize>) -> Option<Vec<Section>> {
    if actor.get(17)? != &1 {
        return None;
    }
    let table = match node {
        Some(at) if at >= 240 => offset(actor.get(at..)?.get(136..)?)?,
        Some(_) => return None,
        None => offset(actor.get(24..)?)?,
    };
    let record = offset(actor.get(table..)?)?;
    if table < 140 || record < 140 {
        return None;
    }
    let mesh = actor.get(record..)?.get(..84)?;
    let n = u32::from_le_bytes(mesh[72..76].try_into().ok()?) as usize;
    if !(2..=64).contains(&n) || mesh[80..84] != mesh[72..76] {
        return None;
    }
    let material = offset(&mesh[40..])?;
    let draw = offset(&mesh[32..])?;
    if material < 140 || draw.checked_sub(material)? != n * 88 {
        return None;
    }
    // Bei direkten Netzen enthält jeder Bereich zusätzlich die Gelenkpalette.
    let (stride, triangles) = if node.is_some() { (16, 4) } else { (76, 6) };
    let materials = actor.get(material..draw)?.as_chunks::<88>().0.iter();
    let ranges = actor.get(draw..)?.get(..n * stride)?.chunks_exact(stride);
    let mut result = Vec::with_capacity(n);
    let mut cursor = 0;
    for (i, (mat, range)) in materials.zip(ranges).enumerate() {
        let tail = &range[stride - 8..];
        let start = u32::from_le_bytes(tail[..4].try_into().ok()?);
        let count = u32::from(u16::from_le_bytes(tail[6..8].try_into().ok()?));
        let faces = u16::from_le_bytes(range[triangles..triangles + 2].try_into().ok()?);
        if mat[4..8] != (i as u32).to_le_bytes()
            || start != cursor
            || count == 0
            || count != u32::from(faces) * 3
        {
            return None;
        }
        cursor = start.checked_add(count)?;
        result.push(Section {
            start,
            count,
            seed: u64::from_le_bytes(mat[8..16].try_into().ok()?),
            appearance: u64::from_le_bytes(mat[16..24].try_into().ok()?),
            prepass: prepass(actor, table, n, i, range),
        });
    }
    (mesh[60..64] == cursor.to_le_bytes()).then_some(result)
}

/// Liefert die nicht leeren (Textur-ID, Parameter-ID)-Paare in Passreihenfolge.
pub fn textures(data: &[u8]) -> Option<Vec<(u64, u32)>> {
    let header = data.get(..HEADER)?;
    let size = u32::from_le_bytes(header[20..24].try_into().ok()?) as usize;
    let count = u32::from_le_bytes(header[32..36].try_into().ok()?) as usize;
    if header[17] != 16
        || size != data.len()
        || offset(&header[24..])? != HEADER
        || !(1..=64).contains(&count)
    {
        return None;
    }

    let passes = HEADER + count * ENTRY;
    let slots = passes + count * PASS;
    let entries = data.get(HEADER..passes)?;
    let mut result = Vec::new();
    for (i, entry) in entries.as_chunks::<ENTRY>().0.iter().enumerate() {
        let start = passes + i * PASS;
        if offset(entry)? != start || entry[12..] != 1u32.to_le_bytes() {
            return None;
        }
        let pass = data.get(start..start + PASS)?;
        let base = offset(&pass[48..])?;
        let n = u16::from_le_bytes(pass[160..162].try_into().ok()?) as usize;
        if n == 0 && base == 0 {
            continue;
        }
        if base < slots || !(1..=128).contains(&n) {
            return None;
        }
        let records = data.get(base..base.checked_add(n * SLOT)?)?;
        for record in records.as_chunks::<SLOT>().0 {
            let id = u64::from_le_bytes(record[..8].try_into().ok()?);
            let parameter = u32::from_le_bytes(record[56..60].try_into().ok()?);
            if id != 0 {
                result.push((id, parameter));
            }
        }
    }
    Some(result)
}
