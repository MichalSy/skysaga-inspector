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
pub struct MeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl MeshData {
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
    // Der erste Zeiger führt beim direkten Actor und beim Knoten zum
    // Hauptpass in LOD 0. Die anderen Pässe wiederholen dieselbe Geometrie.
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

/// Liest einen Vertex-Buffer (BPC-Typ 29).
pub fn parse_vertex_buffer(payload: &[u8]) -> Option<VertexBuffer> {
    if payload.len() <= 136 {
        return None;
    }
    let count = u32::try_from(read_i32(payload, 52)?).ok()?;
    let offset = offset_at(payload, 56)?;
    let stride = u32::try_from(read_i32(payload, 112)?).ok()?;
    let format_hash = read_u64(payload, 128)?;
    if offset < 136 || !(3..=1_000_000).contains(&count) || stride < 6 {
        return None;
    }
    let end = offset.checked_add((count as usize).checked_mul(stride as usize)?)?;
    if end > payload.len() {
        return None;
    }
    Some(VertexBuffer {
        count,
        stride,
        data: payload[offset..end].to_vec(),
        format_hash,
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

use crate::{bpc, bpc_texture};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Component, Path},
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Resource {
    pub path: String,
    pub row: usize,
    pub resource_id: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PartSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<usize>,
    pub vertex: Resource,
    pub index: Option<Resource>,
    pub cutout: bool,
    pub format: Resource,
    pub transform: Transform,
    pub material: Option<Resource>,
    pub texture: Option<Resource>,
    pub slot: Option<String>,
}

#[derive(Clone, Deserialize)]
pub struct Mount {
    pub joint: String,
    pub transform: Transform,
}

pub struct FeatureSource {
    pub model: Value,
    pub mount: Option<Mount>,
    /// Explizite Platzierung der ganzen Entität, auch bei eigenem Skelett.
    pub direct_mount: bool,
}

#[derive(Deserialize)]
struct MaterialSource {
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
            let mask = serde_json::from_value(value["mask"].clone()).ok()?;
            let iris = serde_json::from_value(value["iris"].clone()).ok()?;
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
            let resource = serde_json::from_value(value["environment"].clone()).ok()?;
            texture(&resource)
        }),
        eye,
    })
}

/// Die Bereiche teilen sich Vertices und Gelenke, haben aber eigene Texturen.
pub struct Surface {
    pub face: Option<Face>,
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
        let surface: MaterialSource = serde_json::from_value(raw.clone()).ok()?;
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
}

pub struct Model {
    pub motion: Option<crate::bpc_motion::Motion>,
    pub parts: Vec<ModelPart>,
    pub textures: Vec<bpc_texture::Texture>,
    pub expected_parts: usize,
}

type Pack = bpc::Archive<std::io::BufReader<std::fs::File>>;

/// BPC-Indizes nur für die gewählte Vorschau offen halten. Auch nach einem
/// Dateiaustausch muss die Zeile zur erwarteten Klasse und Original-ID passen.
struct Reader {
    root: std::path::PathBuf,
    packs: HashMap<String, Pack>,
    remaining: usize,
}
impl Reader {
    fn read(&mut self, r: &Resource, kind: u8) -> Option<Vec<u8>> {
        let hash = u64::from_str_radix(&r.resource_id, 16).ok()?;
        if !self.packs.contains_key(&r.path) {
            let path = Path::new(&r.path);
            if self.packs.len() >= 64
                || path
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                return None;
            }
            let file = self.root.join(path);
            if !file.canonicalize().ok()?.starts_with(&self.root) {
                return None;
            }
            self.packs
                .insert(r.path.clone(), bpc::Archive::open(&file).ok()?);
        }
        let pack = self.packs.get_mut(&r.path)?;
        let entry = pack.entries.get(r.row)?;
        if entry.kind() != kind || entry.resource_id != hash {
            return None;
        }
        let size = if entry.compressed() {
            entry.unpacked_size
        } else {
            entry.size
        };
        self.remaining = self.remaining.checked_sub(size as usize)?;
        pack.read_payload(r.row).ok()
    }

    fn geometry(
        &mut self,
        part: &PartSource,
    ) -> Option<(MeshData, VertexBuffer, Vec<FormatEntry>)> {
        let buffer = parse_vertex_buffer(&self.read(&part.vertex, 29)?)?;
        if buffer.format_hash != u64::from_str_radix(&part.format.resource_id, 16).ok()? {
            return None;
        }
        let format = parse_vertex_format(&self.read(&part.format, 23)?)?;
        let mesh = if let Some(index) = &part.index {
            let indices = parse_index_buffer(&self.read(index, 30)?)?;
            build_mesh(&buffer, &format, &indices)?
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
    let parts = data.get("parts")?.as_array()?;
    if parts.is_empty() || parts.len() > 256 {
        return None;
    }
    let mut reader = Reader {
        root: original.canonicalize().ok()?,
        packs: HashMap::new(),
        remaining: 96 * 1024 * 1024,
    };
    let motion = (!sets.is_empty() || !features.is_empty())
        .then(|| {
            let actor: Resource = serde_json::from_value(data.get("actor")?.clone()).ok()?;
            let mut motion = crate::bpc_motion::Motion::new(reader.read(&actor, 1)?);
            for (index, value) in sets.iter().take(16) {
                let Ok(source) = serde_json::from_value::<Resource>(value.clone()) else {
                    continue;
                };
                if source.path == actor.path
                    && source.row == actor.row
                    && source.resource_id == actor.resource_id
                {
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
    let mut textures = HashMap::new();
    let mut rgba_budget = 96usize * 1024 * 1024;
    let parent = (parts.len() == 1)
        .then(|| serde_json::from_value::<PartSource>(parts[0].clone()).ok())
        .flatten();
    let mut add_part = |value: &Value, feature: Option<&FeatureSource>| -> Option<usize> {
        if model.parts.len() >= 256 {
            return None;
        }
        let part = serde_json::from_value::<PartSource>(value.clone()).ok()?;
        let (mut mesh, buffer, format) = reader.geometry(&part)?;
        if let Some(feature) = feature {
            if part.index.is_none() || buffer.count > 65_535 || mesh.indices.len() > 1_000_000 {
                return None;
            }
            let actor: Resource =
                serde_json::from_value(feature.model.get("actor")?.clone()).ok()?;
            let payload = reader.read(&actor, 1)?;
            let motion = model.motion.as_mut()?;
            if part.node.is_some() {
                transform_mesh(&mut mesh, part.transform)?;
            }
            if feature.direct_mount {
                let mount = feature.mount.as_ref()?;
                let named_root = parent.as_ref().is_some_and(|p| p.node.is_some())
                    && data["actor"]["resource_id"]
                        .as_str()
                        .and_then(|id| u64::from_str_radix(id, 16).ok())
                        == Some(crate::bpc_crc::crc64(
                            mount.joint.to_ascii_lowercase().as_bytes(),
                            0,
                        ));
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
        let mut load_texture = |r: &Resource| {
            if mesh.uvs.is_empty() {
                return None;
            }
            if let Some(&i) = textures.get(&r.resource_id) {
                return Some(i);
            }
            let payload = reader.read(r, 0)?;
            let meta = bpc_texture::metadata(&payload).ok()?;
            if !meta.supports_preview() {
                return None;
            }
            let remaining =
                rgba_budget.checked_sub(meta.width as usize * meta.height as usize * 4)?;
            let texture = bpc_texture::decode(&payload).ok()?;
            rgba_budget = remaining;
            let i = model.textures.len();
            model.textures.push(texture);
            textures.insert(r.resource_id.clone(), i);
            Some(i)
        };
        let texture = part.texture.as_ref().and_then(&mut load_texture);
        let surfaces = if let Some(list) = materials(value, mesh.indices.len()) {
            list.into_iter()
                .map(|m| Surface {
                    face: face(&m.face, &mut load_texture),
                    start: m.start,
                    count: m.count,
                    texture: m.texture.as_ref().and_then(&mut load_texture),
                    cutout: m.cutout,
                })
                .collect()
        } else {
            vec![Surface {
                face: None,
                start: 0,
                count: mesh.indices.len(),
                texture,
                cutout: part.cutout,
            }]
        };
        model.parts.push(ModelPart {
            mesh,
            surfaces,
            texture,
            points: part.index.is_none(),
            cutout: part.cutout,
        });
        Some(model.parts.len() - 1)
    };
    let mut loaded = 0;
    for value in parts {
        if add_part(value, None).is_some() {
            loaded += 1;
        }
    }
    if loaded == 0 {
        return None;
    }
    let indices = features
        .iter()
        .take(256)
        .map(|feature| {
            let parts = feature.model.get("parts")?.as_array()?;
            if parts.len() > 256 {
                return None;
            }
            let mut meshes = parts
                .iter()
                .filter_map(|part| add_part(part, Some(feature)));
            let first = meshes.next()?;
            Some(first..meshes.last().unwrap_or(first) + 1)
        })
        .collect();
    Some((model, indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_uv_tracks_the_material_cell_and_eye_textures() {
        let mut data = serde_json::json!({"kind":"eye","grid":4,"index":6,"threshold":0.3,
            "mask":{"row":2,"resource_id":"ba","path":"test.bpc"},
            "iris":{"row":7,"resource_id":"ff","path":"test.bpc"}});
        let read = |r: &Resource| Some(r.row);
        let f = face(&data, read).unwrap();
        assert_eq!(f.cell, [0.5, 0.25, 0.25]);
        assert_eq!(f.eye, Some([2, 7]));
        data["kind"] = serde_json::json!("mouth");
        assert_eq!(face(&data, read).unwrap().eye, None);
        data["index"] = serde_json::json!(16);
        assert!(face(&data, read).is_none());
        data["grid"] = serde_json::json!(0);
        assert!(face(&data, read).is_none());
    }

    #[test]
    fn material_ranges_partition_whole_triangles() {
        let mut source = serde_json::json!({"materials":[
            {"start":0, "count":6, "cutout":true, "texture":{"resource_id":"ab","row":1,"path":"test.bpc"}},
            {"start":6, "count":3, "cutout":false}
        ]});
        let sections = materials(&source, 9).unwrap();
        assert_eq!(sections[0].texture.as_ref().unwrap().row, 1);
        assert!(sections[0].cutout && !sections[1].cutout);
        assert!(materials(&source, 12).is_none());
        for (start, count) in [
            (0, 3),
            (3, 6),
            (9, 3),
            (6, 2),
            (6, 0),
            (6, 6),
            (6, usize::MAX),
        ] {
            source["materials"][1] =
                serde_json::json!({"start":start,"count":count,"cutout":false});
            assert!(materials(&source, 9).is_none());
        }
    }

    #[test]
    fn distinguishes_independent_rig_markers_from_a_surface() {
        let mut mesh = MeshData {
            positions: vec![[0., 0., 0.], [1e-6, 0., 0.], [0., 1e-6, 0.], [0., 0., 2.]],
            indices: vec![0, 1, 2, 3, 3, 3],
            normals: vec![],
            uvs: vec![],
        };
        assert!(!mesh.has_surface());
        mesh.indices.truncate(3);
        assert!(mesh.has_surface());
        mesh.indices[2] = 9;
        assert!(!mesh.has_surface());
    }

    fn format_payload() -> Vec<u8> {
        let mut p = vec![0u8; 100];
        p[33] = 3;
        let entries = [
            (0u8, TYPE_FLOAT, USAGE_POSITION, 3u8),
            (12, TYPE_FLOAT, USAGE_NORMAL, 3),
            (24, TYPE_FLOAT, USAGE_TEXCOORD0, 2),
        ];
        for (i, (offset, kind, usage, dimension)) in entries.into_iter().enumerate() {
            let base = 40 + i * 20;
            p[base] = 0;
            p[base + 1] = offset;
            p[base + 2] = dimension;
            p[base + 8..base + 12].copy_from_slice(&(kind as u32).to_le_bytes());
            p[base + 12..base + 16].copy_from_slice(&usage.to_le_bytes());
        }
        p
    }

    #[test]
    fn parse_vertex_format_reads_entries() {
        let entries = parse_vertex_format(&format_payload()).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].usage, USAGE_POSITION);
        assert_eq!(entries[2].dimension, 2);
    }

    #[test]
    fn half_float_decodes() {
        assert_eq!(half_to_f32(0x3c00), 1.0);
        assert_eq!(half_to_f32(0xc000), -2.0);
        assert_eq!(half_to_f32(0x0000), 0.0);
    }

    fn put(p: &mut [u8], at: usize, value: u32) {
        p[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn actor() -> Vec<u8> {
        let mut p = vec![0u8; 1728];
        p[17] = 1;
        p[136..140].copy_from_slice(&[4, 0, 2, 2]);
        put(&mut p, 24, 240);
        put(&mut p, 240, 280);
        put(&mut p, 288, 400);
        put(&mut p, 320, 416);
        put(&mut p, 328, 0x3333);
        put(&mut p, 340, 12);
        put(&mut p, 400, 0x1111);
        put(&mut p, 424, 0x2222);
        put(&mut p, 432, 0x4444);
        p
    }

    #[test]
    fn only_loads_the_main_pass_at_lod_zero() {
        let mut p = actor();
        let meshes = parse_actor(&p).unwrap();
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].vertex_buffer, 0x1111);
        assert_eq!(meshes[0].index_buffer, 0x3333);
        assert_eq!(meshes[0].material_seed, 0x2222);
        assert_eq!(meshes[0].material_appearance, 0x4444);
        for at in [24, 240, 288, 320] {
            let mut broken = p.clone();
            put(&mut broken, at, u32::MAX);
            assert!(parse_actor(&broken).is_none());
        }
        p[138] = 0;
        assert!(parse_actor(&p).is_none());
    }

    #[test]
    fn follows_child_and_sibling_links_once_and_composes_transforms() {
        let mut p = actor();
        put(&mut p, 24, 0);
        put(&mut p, 32, 512);
        p[210] = 3;
        for at in [512, 832, 1152] {
            put(&mut p, at + 40, 2);
            put(&mut p, at + 60, 1f32.to_bits());
            for i in [96, 100, 104] {
                put(&mut p, at + i, 1f32.to_bits());
            }
            put(&mut p, at + 136, 240);
            put(&mut p, at + 184, 2);
            put(&mut p, at + 188, 2);
            if at != 512 {
                put(&mut p, at + 208, 512);
            }
        }
        put(&mut p, 512, 3f32.to_bits());
        put(&mut p, 512 + 216, 832);
        put(&mut p, 832 + 4, 2f32.to_bits());
        put(&mut p, 832 + 224, 1152);
        put(&mut p, 1152 + 224, 832);
        let parts = parse_actor(&p).unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].transform[0][3], 3.);
        assert_eq!(parts[1].transform[1][3], 2.);
        assert_eq!(parts[2].transform[1][3], 0.);
        // Die kleine Fläche am Drehpunkt wird nur am Elternknoten ausgelassen.
        put(&mut p, 340, 6);
        assert_eq!(parse_actor(&p).unwrap().len(), 2);
        p[210] = 2;
        assert!(parse_actor(&p).is_none());
        p[210] = 3;
        put(&mut p, 832 + 224, u32::MAX);
        assert!(parse_actor(&p).is_none());
    }

    #[test]
    fn rejects_bad_buffer_bounds_and_truncated_texture_sets() {
        let mut index = vec![0; 118];
        put(&mut index, 64, 112);
        put(&mut index, 104, 3);
        put(&mut index, 108, 2);
        index[114] = 1;
        index[116] = 2;
        assert_eq!(parse_index_buffer(&index).unwrap(), [0, 1, 2]);
        assert!(parse_index_buffer(&index[..117]).is_none());
        put(&mut index, 64, u32::MAX);
        assert!(parse_index_buffer(&index).is_none());
        let mut material = vec![0; 148];
        put(&mut material, 32, 96);
        put(&mut material, 84, 2);
        put(&mut material, 96, 7);
        put(&mut material, 104, 4);
        put(&mut material, 136, 9);
        assert_eq!(
            parse_material_appearance(&material).unwrap().1,
            [(7, 4), (9, 0)]
        );
        assert!(parse_material_appearance(&material[..147]).is_none());
        put(&mut material, 32, u32::MAX);
        assert!(parse_material_appearance(&material).is_none());
    }

    #[test]
    fn build_mesh_reads_positions_and_triangles() {
        let format = parse_vertex_format(&format_payload()).unwrap();
        let mut vb = vec![0u8; 136 + 3 * 32];
        vb[52..56].copy_from_slice(&3i32.to_le_bytes());
        vb[56..60].copy_from_slice(&136i32.to_le_bytes());
        vb[112..116].copy_from_slice(&32i32.to_le_bytes());
        for v in 0..3 {
            let base = 136 + v * 32;
            for axis in 0..3 {
                let value: f32 = if axis == v { 1.0 } else { 0.0 };
                vb[base + axis * 4..base + axis * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let buffer = parse_vertex_buffer(&vb).unwrap();
        assert_eq!(buffer.count, 3);
        let mesh = build_mesh(&buffer, &format, &[0, 1, 2]).unwrap();
        assert_eq!(mesh.positions[1], [0.0, 1.0, 0.0]);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert!(build_mesh(&buffer, &format, &[0, 3, 1, 3, 2, 3]).is_none());
        let mut rotated = mesh;
        let transform = [[0., -1., 0., 2.], [1., 0., 0., 3.], [0., 0., 1., 4.]];
        transform_mesh(&mut rotated, transform).unwrap();
        assert_eq!(rotated.positions[0], [2., 4., 4.]);
        put(&mut vb, 136, f32::NAN.to_bits());
        assert!(build_mesh(&parse_vertex_buffer(&vb).unwrap(), &format, &[0, 1, 2]).is_none());
        put(&mut vb, 52, u32::MAX);
        assert!(parse_vertex_buffer(&vb).is_none());
    }
}
