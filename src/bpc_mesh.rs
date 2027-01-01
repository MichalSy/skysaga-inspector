//! Decoder für die BPC-Mesh-Ressourcen (Actor, VertexBuffer, VertexFormat,
//! IndexBuffer, MaterialAppearance) nach dem Format, das der SkySaga Resource
//! Explorer für Build 36731 ausliest. Alle Offsets sind relativ zum Payload-
//! Anfang; fehlende oder mehrdeutige Felder führen zu `None`, nie zu geratenen
//! Geometriedaten.

/// Attributtypen wie im Explorer (VertexFormat.Type).
pub const TYPE_COLOR: u8 = 1;
pub const TYPE_UBYTE: u8 = 2;
pub const TYPE_SHORT: u8 = 3;
pub const TYPE_DEC: u8 = 5;
pub const TYPE_HALF: u8 = 7;
pub const TYPE_FLOAT: u8 = 8;

/// Attribut-Zweck wie im Explorer (VertexFormat.Usage).
pub const USAGE_POSITION: u32 = 0;
pub const USAGE_NORMAL: u32 = 1;
pub const USAGE_TANGENT: u32 = 3;
pub const USAGE_TEXCOORD0: u32 = 6;

/// Ein Attribut des Vertex-Formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatEntry {
    pub stream: u8,
    pub offset: u8,
    pub dimension: u8,
    pub kind: u8,
    pub usage: u32,
}

/// Ein Mesh-Verweis aus einem Actor-Payload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActorMesh {
    pub node: Option<usize>,
    pub lod: u8,
    pub material: u8,
    pub vertex_buffer: u64,
    pub index_buffer: u64,
    pub material_appearance: u64,
    pub material_seed: u64,
    pub transform: [[f32; 4]; 3],
}

/// Rohdaten eines Vertex-Buffers.
pub struct VertexBuffer {
    pub count: u32,
    pub stride: u32,
    pub data: Vec<u8>,
    pub format_hash: u64,
}

/// Geometrie zum Rendern.
#[derive(Clone, Default)]
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl MeshData {
    fn take_matching_normals(&mut self, pass: Self) {
        // Gleiche Anzahl allein reicht an Nähten nicht aus. Reihenfolge,
        // UVs und Dreiecke müssen exakt zum Hauptpass passen.
        if self.normals.is_empty()
            && pass.normals.len() == self.positions.len()
            && self.positions == pass.positions
            && self.uvs == pass.uvs
            && self.indices == pass.indices
        {
            self.normals = pass.normals;
        }
    }

    /// Prüft, ob mindestens ein Dreieck im Verhältnis zum gesamten Netz eine
    /// sichtbare Fläche besitzt. Einzelne Rig-Markierungen bleiben Metadaten.
    pub fn has_surface(&self) -> bool {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for &i in &self.indices {
            let Some(p) = self.positions.get(i as usize) else {
                return false;
            };
            for j in 0..3 {
                min[j] = min[j].min(p[j]);
                max[j] = max[j].max(p[j]);
            }
        }
        let span = (0..3).map(|j| max[j] - min[j]).fold(0., f32::max);
        if !span.is_finite() || span <= 0. {
            return false;
        }
        self.indices.as_chunks::<3>().0.iter().any(|t| {
            let [a, b, c] = t.map(|i| self.positions[i as usize]);
            let delta = |p: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| (p[i] - a[i]) / span) };
            let (u, v) = (delta(b), delta(c));
            (0..3).any(|j| {
                let k = (j + 1) % 3;
                (u[j] * v[k] - u[k] * v[j]).abs() > 1e-8
            })
        })
    }
}

fn read_i32(payload: &[u8], offset: usize) -> Option<i32> {
    Some(i32::from_le_bytes(
        payload.get(offset..)?.get(..4)?.try_into().ok()?,
    ))
}

fn read_u64(payload: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        payload.get(offset..)?.get(..8)?.try_into().ok()?,
    ))
}

fn read_u16(payload: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        payload.get(offset..)?.get(..2)?.try_into().ok()?,
    ))
}

fn offset_at(payload: &[u8], at: usize) -> Option<usize> {
    let offset = usize::try_from(read_i32(payload, at)?).ok()?;
    (offset < payload.len()).then_some(offset)
}

fn float_at(payload: &[u8], at: usize) -> Option<f32> {
    let value = f32::from_bits(read_i32(payload, at)? as u32);
    value.is_finite().then_some(value)
}

type Transform = [[f32; 4]; 3];
pub(crate) const IDENTITY: Transform = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

/// Knotenbasis in Build 36731. Für variable Kanäle ist dies nur eine
/// statische Näherung. Nicht normierte Rotationsgrenzen sind keine Pose.
fn node_transform(node: &[u8], parent: Transform) -> Option<Transform> {
    let [x, y, z, w] = [
        float_at(node, 48)?,
        float_at(node, 52)?,
        float_at(node, 56)?,
        float_at(node, 60)?,
    ];
    let norm = x * x + y * y + z * z + w * w;
    let rotation = if (norm - 1.).abs() < 0.001 {
        [x, y, z, w].map(|v| v / norm.sqrt())
    } else {
        [0., 0., 0., 1.]
    };
    let vec3 = |at| {
        Some([
            float_at(node, at)?,
            float_at(node, at + 4)?,
            float_at(node, at + 8)?,
        ])
    };
    let local = crate::bpc_tracks::trs(vec3(0)?, rotation, vec3(96)?);
    let composed = crate::bpc_tracks::compose(parent, local);
    composed
        .iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some(composed)
}

/// Bringt ein Teilnetz in das Koordinatensystem des Actors.
pub fn transform_mesh(mesh: &mut MeshData, transform: Transform) -> Option<()> {
    if transform == IDENTITY {
        return Some(());
    }
    for p in &mut mesh.positions {
        *p = transform.map(|row| row[0] * p[0] + row[1] * p[1] + row[2] * p[2] + row[3]);
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
    }
    // Die Kofaktoren ergeben nach Normierung bei positiver Skalierung die
    // gleiche Normalenrichtung wie die invers transponierte Matrix.
    let [a, b, c] = transform;
    let cross = |a: [f32; 4], b: [f32; 4]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let cofactor = [cross(b, c), cross(c, a), cross(a, b)];
    for n in &mut mesh.normals {
        let v = cofactor.map(|row| row[0] * n[0] + row[1] * n[1] + row[2] * n[2]);
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if !len.is_finite() {
            return None;
        }
        *n = if len > 0. {
            v.map(|c| c / len)
        } else {
            [0.; 3]
        };
    }
    Some(())
}

fn mesh_at(payload: &[u8], table: usize, transform: Transform) -> Option<ActorMesh> {
    // Ausgewählter Zeiger auf die Geometrie in LOD 0.
    if table < 140 {
        return None;
    }
    let record = offset_at(payload, table)?;
    if record < 140 {
        return None;
    }
    let vertex_at = offset_at(payload, record + 8)?;
    if vertex_at < 140 {
        return None;
    }
    let vertex_buffer = read_u64(payload, vertex_at)?;
    let index_buffer = read_u64(payload, record + 48)?;
    if vertex_buffer == 0 || index_buffer == 0 {
        return None;
    }
    let material = offset_at(payload, record + 40)?;
    let (material_seed, material_appearance) = match material {
        0 => (0, 0),
        1..140 => return None,
        _ => (
            read_u64(payload, material + 8)?,
            read_u64(payload, material + 16)?,
        ),
    };
    Some(ActorMesh {
        node: None,
        lod: 0,
        material: 0,
        vertex_buffer,
        index_buffer,
        material_appearance,
        material_seed,
        transform,
    })
}

/// Im Vorpass können zusätzliche Vertexattribute stehen. Die Zuordnung zum
/// Hauptpass wird erst beim Laden anhand beider Geometrien bestätigt.
pub(crate) fn lighting_mesh(payload: &[u8], main: ActorMesh) -> Option<ActorMesh> {
    let lods = usize::from(*payload.get(138)?);
    let passes = usize::from(*payload.get(139)?);
    if lods == 0 || passes < 2 || usize::from(read_u16(payload, 136)?) != lods * passes {
        return None;
    }
    let at = main.node.map_or(Some(24), |n| n.checked_add(136))?;
    let table = offset_at(payload, at)?;
    // Direkte Actors haben einen Zeiger je LOD und Pass. Am Knoten
    // gibt es nur einen Zeiger je Pass, dahinter liegen alle LODs.
    let stride = if main.node.is_some() { 8 } else { 8 * lods };
    if table < 140 || table.checked_add(stride * passes)? > payload.len() {
        return None;
    }
    let other = mesh_at(payload, table + stride, main.transform)?;
    (other.vertex_buffer != main.vertex_buffer).then_some(other)
}

fn is_helper(payload: &[u8], table: usize) -> Option<bool> {
    let record = offset_at(payload, table)?;
    let material = offset_at(payload, record + 40)?;
    // Manche Eltern tragen lediglich ein winziges Dreieck oder Viereck
    // am Drehpunkt. Diese Flächen würden die Kamera auf den Ursprung ziehen.
    if material == 0 || read_i32(payload, record + 60)? > 6 {
        return Some(false);
    }
    for i in 0..3 {
        if float_at(payload, material + 72 + i * 4)?.abs() >= 0.001 {
            return Some(false);
        }
    }
    Some(true)
}

/// Liefert alle sichtbaren Teilnetze aus dem Hauptpass in LOD 0.
/// Build 36731 kennt direkte Netze und Netze an einzelnen Modellknoten.
/// Ein reines Skelett ohne Geometrie liefert keinen Treffer.
pub fn parse_actor(payload: &[u8]) -> Option<Vec<ActorMesh>> {
    if payload.len() < 140 || payload[17] != 1 {
        return None;
    }
    let lods = payload[138];
    let passes = payload[139];
    if lods == 0 || passes == 0 || read_u16(payload, 136)? != u16::from(lods) * u16::from(passes) {
        return None;
    }
    let table = offset_at(payload, 24)?;
    if table != 0 {
        return Some(vec![mesh_at(payload, table, IDENTITY)?]);
    }
    let count = usize::from(read_u16(payload, 210)?);
    if count == 0 || count > 256 {
        return None;
    }
    // Bei veränderlichen Kanälen sind die Knotenfelder Quantisierungsgrenzen.
    // Die erste vollständige Haltung liefert die tatsächliche Grundstellung.
    let initial =
        crate::bpc_tracks::tracks(payload, 0).and_then(|clip| clip.world(clip.start as f32));
    let mut pending = vec![(offset_at(payload, 32)?, 0, IDENTITY)];
    let mut seen = std::collections::HashSet::new();
    let mut meshes = Vec::new();
    while let Some((at, parent, parent_transform)) = pending.pop() {
        // Geschwister bilden Ringe. Jeder Knoten darf genau einmal beitragen.
        if !seen.insert(at) {
            continue;
        }
        if at < 240 || seen.len() > count {
            return None;
        }
        let node = payload.get(at..)?.get(..320)?;
        if read_i32(node, 40)? != 2
            || offset_at(payload, at + 208)? != parent
            || read_i32(node, 184)? != i32::from(lods)
            || read_i32(node, 188)? != i32::from(passes)
        {
            return None;
        }
        let transform = initial
            .as_ref()
            .and_then(|world| world.get(&at).copied())
            .or_else(|| node_transform(node, parent_transform))?;
        let sibling = offset_at(payload, at + 224)?;
        let child = offset_at(payload, at + 216)?;
        if sibling != 0 && sibling != at {
            pending.push((sibling, parent, parent_transform));
        }
        if child != 0 {
            pending.push((child, at, transform));
        }
        let table = offset_at(payload, at + 136)?;
        if table == 0 {
            return None;
        }
        let mut mesh = mesh_at(payload, table, transform)?;
        mesh.node = Some(at);
        if child == 0 || !is_helper(payload, table)? {
            meshes.push(mesh);
        }
    }
    (seen.len() == count && !meshes.is_empty()).then_some(meshes)
}

/// Dieselben Grenzen für die Inventur, die Punktwolke und die vollständige Geometrie.
#[derive(Clone, Copy)]
pub(crate) struct VertexHeader {
    pub count: u32,
    pub format_hash: u64,
    pub packed: bool,
    stride: u32,
    offset: usize,
    end: usize,
}

impl VertexHeader {
    pub(crate) fn parse(head: &[u8], size: usize) -> Option<Self> {
        let count = u32::try_from(read_i32(head, 52)?).ok()?;
        let offset = usize::try_from(read_i32(head, 56)?).ok()?;
        let stride = u32::try_from(read_i32(head, 112)?).ok()?;
        let format_hash = read_u64(head, 128)?;
        if offset < 136 || !(3..=1_000_000).contains(&count) || stride < 6 {
            return None;
        }
        let end = offset.checked_add((count as usize).checked_mul(stride as usize)?)?;
        let packed = end == size && usize::try_from(read_i32(head, 20)?).ok() == Some(size);
        (end <= size).then_some(Self {
            count,
            format_hash,
            stride,
            offset,
            end,
            packed,
        })
    }
}

/// Liest einen Vertex-Buffer (BPC-Typ 29).
pub fn parse_vertex_buffer(payload: &[u8]) -> Option<VertexBuffer> {
    let v = VertexHeader::parse(payload, payload.len())?;
    Some(VertexBuffer {
        count: v.count,
        stride: v.stride,
        data: payload[v.offset..v.end].to_vec(),
        format_hash: v.format_hash,
    })
}

/// Liest ein Vertex-Format (BPC-Typ 23).
pub fn parse_vertex_format(payload: &[u8]) -> Option<Vec<FormatEntry>> {
    if payload.len() <= 40 {
        return None;
    }
    let entry_count = payload[33];
    if entry_count == 0 {
        return None;
    }
    let mut cursor = 40usize;
    let mut out = Vec::new();
    for _ in 0..entry_count {
        if cursor + 20 > payload.len() {
            return None;
        }
        out.push(FormatEntry {
            stream: payload[cursor],
            offset: payload[cursor + 1],
            dimension: payload[cursor + 2],
            kind: u8::try_from(read_i32(payload, cursor + 8)?).ok()?,
            usage: u32::from_le_bytes(payload[cursor + 12..cursor + 16].try_into().ok()?),
        });
        cursor += 20;
    }
    Some(out)
}

/// Liest einen Index-Buffer (BPC-Typ 30).
pub fn parse_index_buffer(payload: &[u8]) -> Option<Vec<u32>> {
    if payload.len() <= 112 {
        return None;
    }
    let offset = offset_at(payload, 64)?;
    let count = usize::try_from(read_i32(payload, 104)?).ok()?;
    let width = usize::try_from(read_i32(payload, 108)?).ok()?;
    if offset < 112
        || !(3..=3_000_000).contains(&count)
        || !count.is_multiple_of(3)
        || !matches!(width, 2 | 4)
    {
        return None;
    }
    let end = offset.checked_add(count.checked_mul(width)?)?;
    if end > payload.len() {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for chunk in payload[offset..end].chunks_exact(width) {
        match width {
            2 => out.push(u16::from_le_bytes([chunk[0], chunk[1]]) as u32),
            _ => out.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])),
        }
    }
    Some(out)
}

/// Liest eine Material-Appearance (BPC-Typ 36): Quality-Seed und Textur-Sets.
pub fn parse_material_appearance(payload: &[u8]) -> Option<(u64, Vec<(u64, u32)>)> {
    if payload.len() <= 86 {
        return None;
    }
    let textures_offset = usize::try_from(read_i32(payload, 32)?).ok()?;
    let material_seed = read_u64(payload, 72)?;
    let count = read_u16(payload, 84)? as usize;
    if count > 0
        && (textures_offset < 86
            || textures_offset.checked_add((count - 1) * 40 + 12)? > payload.len())
    {
        return None;
    }
    let mut out = Vec::new();
    let mut cursor = textures_offset;
    for _ in 0..count {
        out.push((
            read_u64(payload, cursor)?,
            u32::from_le_bytes(payload[cursor + 8..cursor + 12].try_into().ok()?),
        ));
        cursor += 40;
    }
    Some((material_seed, out))
}

/// Dekodiert einen Half-Float (IEEE 754, 16 Bit).
pub fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = bits & 0x3ff;
    if exponent == 0 {
        return sign * f32::from(mantissa) * 2.0_f32.powi(-24);
    }
    if exponent == 31 {
        if mantissa == 0 {
            return sign * f32::INFINITY;
        }
        return sign * f32::NAN;
    }
    sign * (1.0 + f32::from(mantissa) / 1024.0) * 2.0_f32.powi(exponent as i32 - 15)
}

/// Bytebreite einer Attribut-Komponente.
fn component_bytes(kind: u8) -> Option<usize> {
    match kind {
        TYPE_HALF => Some(2),
        TYPE_FLOAT => Some(4),
        _ => None,
    }
}

/// Liest eine Attribut-Komponente eines Vertex-Rohbytes.
pub fn attribute(entry: &FormatEntry, vertex: &[u8], component: usize) -> Option<f32> {
    if component >= usize::from(entry.dimension) {
        return None;
    }
    let bytes = component_bytes(entry.kind)?;
    let start = entry.offset as usize + component * bytes;
    if start + bytes > vertex.len() {
        return None;
    }
    let chunk = &vertex[start..start + bytes];
    let value = match entry.kind {
        TYPE_HALF => half_to_f32(u16::from_le_bytes(chunk.try_into().ok()?)),
        TYPE_FLOAT => f32::from_le_bytes(chunk.try_into().ok()?),
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// Baut Geometrie aus Vertex-Buffer, Format und Indizes.
pub fn build_mesh(
    buffer: &VertexBuffer,
    format: &[FormatEntry],
    indices: &[u32],
) -> Option<MeshData> {
    if indices.is_empty()
        || !indices.len().is_multiple_of(3)
        || indices.iter().any(|&i| i >= buffer.count)
    {
        return None;
    }
    let mut mesh = decode_vertices(buffer, format)?;
    mesh.indices = indices.to_vec();
    Some(mesh)
}

fn decode_vertices(buffer: &VertexBuffer, format: &[FormatEntry]) -> Option<MeshData> {
    let position = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_POSITION)?;
    let normal = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_NORMAL);
    let uv = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_TEXCOORD0);
    let stride = buffer.stride as usize;
    let count = buffer.count as usize;
    if stride < 6 || count.checked_mul(stride)? != buffer.data.len() {
        return None;
    }
    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for slice in buffer.data.chunks_exact(stride) {
        let xyz = |entry| {
            Some([
                attribute(entry, slice, 0)?,
                attribute(entry, slice, 1)?,
                attribute(entry, slice, 2)?,
            ])
        };
        positions.push(xyz(position)?);
        if let Some(n) = normal {
            normals.push(xyz(n)?);
        }
        if let Some(t) = uv {
            uvs.push([attribute(t, slice, 0)?, attribute(t, slice, 1)?]);
        }
    }
    Some(MeshData {
        positions,
        normals,
        uvs,
        indices: Vec::new(),
    })
}

/// Zusätzliches Attribut für freie Punktpuffer. Die vierte Komponente
/// unterscheidet die beiden Orientierungen einer UV-Insel.
fn point_tangents(buffer: &VertexBuffer, format: &[FormatEntry]) -> Option<Vec<[f32; 4]>> {
    let mut entries = format
        .iter()
        .filter(|e| e.stream == 0 && e.usage == USAGE_TANGENT);
    let entry = entries.next()?;
    let stride = buffer.stride as usize;
    if entries.next().is_some()
        || entry.dimension != 4
        || stride == 0
        || (buffer.count as usize).checked_mul(stride)? != buffer.data.len()
    {
        return None;
    }
    buffer
        .data
        .chunks_exact(stride)
        .map(|p| {
            let w = attribute(entry, p, 3)?;
            (w.abs() == 1.).then_some([
                attribute(entry, p, 0)?,
                attribute(entry, p, 1)?,
                attribute(entry, p, 2)?,
                w,
            ])
        })
        .collect()
}

use crate::bpc_appearance::{Slots, Textures, Use};
use crate::{
    bpc_assets::{Loader, Resource},
    bpc_texture,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Serialize, Deserialize)]
pub(crate) struct NormalSource {
    pub vertex: Resource,
    pub format: Resource,
    pub index: Resource,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PartSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<usize>,
    pub vertex: Resource,
    pub index: Option<Resource>,
    pub cutout: bool,
    pub format: Resource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_source: Option<NormalSource>,
    pub transform: Transform,
    pub material: Option<Resource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_mask: Option<Resource>,
    pub texture: Option<Resource>,
    pub slot: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Mount {
    pub joint: String,
    pub transform: Transform,
}

impl Mount {
    pub fn joint(name: &str) -> Self {
        Self {
            joint: name.into(),
            transform: crate::bpc_tracks::IDENTITY,
        }
    }

    pub fn socket(model: &Value, slot: &str) -> Option<Self> {
        Self::deserialize(model.get("sockets")?.get(slot)?).ok()
    }
}

pub struct FeatureSource<'a> {
    pub model: &'a Value,
    pub mount: Option<Mount>,
    /// Explizite Platzierung der ganzen Entität, auch bei eigenem Skelett.
    pub direct_mount: bool,
}

#[derive(Deserialize)]
struct MaterialSource {
    material_mask: Option<Resource>,
    start: usize,
    count: usize,
    texture: Option<Resource>,
    cutout: bool,
    #[serde(default)]
    face: Value,
}

#[derive(Clone, Copy)]
pub struct Face {
    /// Offset und Kantenlänge einer Zelle im normierten UV-Raum.
    pub cell: [f32; 3],
    pub threshold: f32,
    pub eye: Option<[usize; 2]>,
    pub environment: Option<usize>,
}

fn face(value: &Value, mut texture: impl FnMut(&Resource) -> Option<usize>) -> Option<Face> {
    let grid = value["grid"].as_u64()?;
    let index = value["index"].as_u64()?;
    let threshold = value["threshold"].as_f64()?;
    if !(1..=32).contains(&grid) || index >= grid * grid || !(0.0..=1.0).contains(&threshold) {
        return None;
    }
    let eye = match value["kind"].as_str()? {
        "mouth" => None,
        "eye" => (|| {
            let mask = Resource::deserialize(&value["mask"]).ok()?;
            let iris = Resource::deserialize(&value["iris"]).ok()?;
            Some([texture(&mask)?, texture(&iris)?])
        })(),
        _ => return None,
    };
    let side = 1. / grid as f32;
    Some(Face {
        cell: [
            (index % grid) as f32 * side,
            (index / grid) as f32 * side,
            side,
        ],
        threshold: threshold as f32,
        environment: eye.and_then(|_| {
            let resource = Resource::deserialize(&value["environment"]).ok()?;
            texture(&resource)
        }),
        eye,
    })
}

/// Die Bereiche teilen sich Vertices und Gelenke, haben aber eigene Texturen.
pub struct Surface {
    pub face: Option<Face>,
    /// Indizes von normalMap (BC3 mit A/G/R und AO in B) und specularMap.
    pub maps: Option<[usize; 2]>,
    pub start: usize,
    pub count: usize,
    pub texture: Option<usize>,
    pub cutout: bool,
}

fn materials(value: &Value, indices: usize) -> Option<Vec<MaterialSource>> {
    let list = value.get("materials")?.as_array()?;
    if !(2..=256).contains(&list.len()) {
        return None;
    }
    let mut result = Vec::with_capacity(list.len());
    let mut next = 0;
    for raw in list {
        let surface: MaterialSource = MaterialSource::deserialize(raw).ok()?;
        if surface.start != next || surface.count == 0 || !surface.count.is_multiple_of(3) {
            return None;
        }
        next = next.checked_add(surface.count)?;
        if next > indices {
            return None;
        }
        result.push(surface);
    }
    (next == indices).then_some(result)
}

pub struct ModelPart {
    pub surfaces: Vec<Surface>,
    pub mesh: MeshData,
    pub texture: Option<usize>,
    pub cutout: bool,
    pub points: bool,
    /// Für untransformierte Punktwolken mit Tangenten im Originalformat.
    pub point_tangents: Option<Vec<[f32; 4]>>,
}

pub struct Model {
    pub motion: Option<crate::bpc_motion::Motion>,
    pub parts: Vec<ModelPart>,
    pub textures: Vec<bpc_texture::Texture>,
    pub expected_parts: usize,
}

struct Reader<'a> {
    loader: &'a Loader,
    remaining: usize,
}

#[derive(Deserialize)]
struct MapSource {
    normal: Resource,
    specular: Resource,
}

impl Reader<'_> {
    fn read(&mut self, r: &Resource, kind: u8) -> Option<std::sync::Arc<[u8]>> {
        let bytes = self.loader.read(r, kind, self.remaining).ok()?;
        self.remaining -= bytes.len();
        Some(bytes)
    }

    fn vertices(
        &mut self,
        vertex: &Resource,
        format: &Resource,
    ) -> Option<(VertexBuffer, Vec<FormatEntry>)> {
        let buffer = parse_vertex_buffer(&self.read(vertex, 29)?)?;
        if buffer.format_hash != format.resource_id {
            return None;
        }
        Some((buffer, parse_vertex_format(&self.read(format, 23)?)?))
    }

    fn lighting(&mut self, source: &NormalSource) -> Option<MeshData> {
        let (buffer, format) = self.vertices(&source.vertex, &source.format)?;
        let indices = parse_index_buffer(&self.read(&source.index, 30)?)?;
        build_mesh(&buffer, &format, &indices)
    }

    fn geometry(
        &mut self,
        part: &PartSource,
    ) -> Option<(MeshData, VertexBuffer, Vec<FormatEntry>)> {
        let (buffer, format) = self.vertices(&part.vertex, &part.format)?;
        let mesh = if let Some(index) = &part.index {
            let indices = parse_index_buffer(&self.read(index, 30)?)?;
            let mut mesh = build_mesh(&buffer, &format, &indices)?;
            if mesh.normals.is_empty()
                && let Some(lighting) = part.normal_source.as_ref().and_then(|s| self.lighting(s))
            {
                mesh.take_matching_normals(lighting);
            }
            mesh
        } else {
            // Der reine Vertexpuffer belegt keine Verbindung zwischen diesen Punkten.
            let mut mesh = decode_vertices(&buffer, &format)?;
            mesh.indices = (0..buffer.count).collect();
            mesh
        };
        Some((mesh, buffer, format))
    }
}

/// Liest die höchste Detailstufe bei Auswahl. Eine fehlende Farbtextur
/// verhindert weder das Laden der Geometrie noch das der anderen Teile.
pub fn load_model(original: &Path, data: &Value) -> Option<Model> {
    load_with_motion(original, data, &[])
}

/// Set-Schlüssel und geprüfte BPC-Verweise der ausgewählten Animationen.
/// Ungültige Bewegungsdaten beeinträchtigen die Geometrie nicht.
pub fn load_with_motion(original: &Path, data: &Value, sets: &[(usize, Value)]) -> Option<Model> {
    load_assembly(original, data, sets, &[]).map(|(model, _)| model)
}

pub type MeshRange = std::ops::Range<usize>;

/// Ein Anbauteil kann aus mehreren Netzen bestehen. Diese bleiben gemeinsam schaltbar.
/// Ein defektes Teil darf das Hauptmodell und andere Teile nicht blockieren.
pub fn load_assembly(
    original: &Path,
    data: &Value,
    sets: &[(usize, Value)],
    features: &[FeatureSource],
) -> Option<(Model, Vec<Option<MeshRange>>)> {
    Loader::new(original).ok()?.assembly(data, sets, features)
}

impl Loader {
    pub fn assembly(
        &self,
        data: &Value,
        sets: &[(usize, Value)],
        features: &[FeatureSource],
    ) -> Option<(Model, Vec<Option<MeshRange>>)> {
        self.assembly_with_slots(data, sets, features, &[])
    }

    /// Die optionale Auswahl folgt dem Hauptmodell und danach den angeforderten
    /// Bauteilen. Die Zuordnung bleibt auch beim Ausfall eines Teils stabil.
    pub fn assembly_with_slots(
        &self,
        data: &Value,
        sets: &[(usize, Value)],
        features: &[FeatureSource],
        selections: &[Slots],
    ) -> Option<(Model, Vec<Option<MeshRange>>)> {
        let mut textures = Textures::default();
        let (mut model, ranges) = self.assemble(data, sets, features, selections, &mut textures)?;
        model.textures = textures.images;
        Some((model, ranges))
    }

    /// Statische Modelle der gleichen Szene schreiben ihre Oberflächen
    /// direkt mit den Texturindizes der Szene.
    pub fn static_parts(
        &self,
        data: &Value,
        slots: &Slots,
        textures: &mut Textures,
    ) -> Option<Vec<ModelPart>> {
        let (model, _) = self.assemble(data, &[], &[], std::slice::from_ref(slots), textures)?;
        Some(model.parts)
    }

    fn assemble(
        &self,
        data: &Value,
        sets: &[(usize, Value)],
        features: &[FeatureSource],
        selections: &[Slots],
        textures: &mut Textures,
    ) -> Option<(Model, Vec<Option<MeshRange>>)> {
        let select = |at: usize, model: &Value| {
            selections
                .get(at)
                .cloned()
                .or_else(|| Slots::deserialize(model.get("material_slots")?).ok())
                .unwrap_or_default()
        };
        self.cancel.check().ok()?;
        let parts = data.get("parts")?.as_array()?;
        if parts.is_empty() || parts.len() > 256 {
            return None;
        }
        let mut reader = Reader {
            loader: self,
            remaining: 96 * 1024 * 1024,
        };
        let motion = (!sets.is_empty() || !features.is_empty())
            .then(|| {
                let actor = Resource::deserialize(data.get("actor")?).ok()?;
                let mut motion = crate::bpc_motion::Motion::new(reader.read(&actor, 1)?);
                for (index, value) in sets.iter().take(16) {
                    let Ok(source) = Resource::deserialize(value) else {
                        continue;
                    };
                    if source == actor {
                        motion.add_self(*index);
                    } else if let Some(payload) = reader.read(&source, 1) {
                        motion.add_external(*index, payload);
                    }
                }
                Some(motion)
            })
            .flatten();
        // Eigenes Budget für die Geometrie.
        reader.remaining = 96 * 1024 * 1024;
        let mut model = Model {
            motion,
            parts: Vec::new(),
            textures: Vec::new(),
            expected_parts: data
                .get("part_count")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(parts.len()),
        };
        let mut details = Vec::new();
        let parent = (parts.len() == 1)
            .then(|| PartSource::deserialize(&parts[0]).ok())
            .flatten();
        let mut add_part = |value: &Value,
                            feature: Option<&FeatureSource>,
                            slots: &Slots|
         -> Option<usize> {
            if model.parts.len() >= 256 || self.cancel.check().is_err() {
                return None;
            }
            let part = PartSource::deserialize(value).ok()?;
            let (mut mesh, buffer, format) = reader.geometry(&part)?;
            if let Some(feature) = feature {
                if part.index.is_none() || buffer.count > 65_535 || mesh.indices.len() > 1_000_000 {
                    return None;
                }
                let actor: Resource = Resource::deserialize(feature.model.get("actor")?).ok()?;
                let payload = reader.read(&actor, 1)?;
                let motion = model.motion.as_mut()?;
                if part.node.is_some() {
                    transform_mesh(&mut mesh, part.transform)?;
                }
                if feature.direct_mount {
                    let mount = feature.mount.as_ref()?;
                    let named_root = parent.as_ref().is_some_and(|p| p.node.is_some())
                        && crate::bpc_assets::actor_id(data)
                            == Some(crate::bpc_assets::id(&mount.joint));
                    if !mount.joint.is_empty() && !named_root {
                        // Auch eigenständig gewichtete Rucksäcke hängen als Ganzes am Gelenk.
                        motion.add_feature(&payload, Some(mount), &mut mesh, &buffer, &format)?;
                    } else if part.node.is_none()
                        && parent.as_ref().is_some_and(|p| p.node.is_none())
                        && mount.transform == crate::bpc_tracks::IDENTITY
                    {
                        motion.add_feature(&payload, None, &mut mesh, &buffer, &format)?;
                    } else {
                        motion.add_component(
                            &mut mesh,
                            mount.transform,
                            parent.as_ref().map(|p| p.transform),
                        )?;
                    }
                } else {
                    let mount = if part.node.is_some() {
                        Some(feature.mount.as_ref()?)
                    } else {
                        None
                    };
                    motion.add_feature(&payload, mount, &mut mesh, &buffer, &format)?;
                }
            } else {
                let rest = model
                    .motion
                    .as_ref()
                    .map(|_| crate::bpc_motion::pose_mesh(&mesh));
                transform_mesh(&mut mesh, part.transform)?;
                if let (Some(motion), Some(rest)) = (model.motion.as_mut(), rest) {
                    motion.add_part(part.node, rest, &buffer, &format, &mesh.indices);
                }
            }
            let split = materials(value, mesh.indices.len());
            let multiple = split.is_some();
            let list = split.unwrap_or_else(|| {
                vec![MaterialSource {
                    material_mask: part.material_mask,
                    texture: part.texture,
                    start: 0,
                    count: mesh.indices.len(),
                    cutout: part.cutout,
                    face: Value::Null,
                }]
            });
            let mut surfaces = Vec::with_capacity(list.len());
            for (i, m) in list.into_iter().enumerate() {
                let paint = if !mesh.uvs.is_empty() && m.texture.is_some() {
                    textures.paint(self, m.material_mask.as_ref(), slots)
                } else {
                    None
                };
                let texture = m
                    .texture
                    .as_ref()
                    .filter(|_| !mesh.uvs.is_empty())
                    .and_then(|r| {
                        textures.get(self, r, paint.map_or(Use::Original, Use::Colour), false)
                    });
                let face = face(&m.face, |r| textures.get(self, r, Use::Original, false));
                if !mesh.normals.is_empty()
                    && part.index.is_some()
                    && texture.is_some()
                    && face.is_none()
                {
                    let material = if multiple {
                        &value["materials"][i]
                    } else {
                        value
                    };
                    if let Some(data) = material.get("surface_maps")
                        && let Ok(source) = MapSource::deserialize(data)
                    {
                        details.push((model.parts.len(), i, source, paint));
                    }
                }
                surfaces.push(Surface {
                    face,
                    maps: None,
                    start: m.start,
                    count: m.count,
                    texture,
                    cutout: m.cutout,
                });
            }
            let texture = surfaces.iter().find_map(|s| s.texture);
            model.parts.push(ModelPart {
                mesh,
                surfaces,
                texture,
                points: part.index.is_none(),
                point_tangents: if part.index.is_none()
                    && part.transform == IDENTITY
                    && feature.is_none()
                {
                    point_tangents(&buffer, &format)
                } else {
                    None
                },
                cutout: part.cutout,
            });
            Some(model.parts.len() - 1)
        };
        let mut loaded = 0;
        let slots = select(0, data);
        for value in parts {
            if add_part(value, None, &slots).is_some() {
                loaded += 1;
            }
        }
        if loaded == 0 {
            return None;
        }
        let indices = features
            .iter()
            .take(256)
            .enumerate()
            .map(|(i, feature)| {
                let slots = select(i + 1, feature.model);
                let parts = feature.model.get("parts")?.as_array()?;
                if parts.len() > 256 {
                    return None;
                }
                let mut meshes = parts
                    .iter()
                    .filter_map(|part| add_part(part, Some(feature), &slots));
                let first = meshes.next()?;
                Some(first..meshes.last().unwrap_or(first) + 1)
            })
            .collect();
        // Das gemeinsame Budget zuerst für alle Teile und ihre Farbtexturen nutzen.
        for (part, surface, source, paint) in details {
            if let Some(normal) = textures.get(self, &source.normal, Use::Original, true)
                && let Some(specular) = textures.get(
                    self,
                    &source.specular,
                    paint.map_or(Use::Original, Use::Specular),
                    false,
                )
            {
                model.parts[part].surfaces[surface].maps = Some([normal, specular]);
            }
        }
        self.cancel.check().ok()?;
        Some((model, indices))
    }
}
