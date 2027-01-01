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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActorMesh {
    pub lod: u8,
    pub material: u8,
    pub vertex_buffer: u64,
    pub index_buffer: u64,
    pub material_appearance: u64,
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

fn read_i32(payload: &[u8], offset: usize) -> Option<i32> {
    if offset + 4 > payload.len() {
        return None;
    }
    Some(i32::from_le_bytes(
        payload[offset..offset + 4].try_into().ok()?,
    ))
}

fn read_u64(payload: &[u8], offset: usize) -> Option<u64> {
    if offset + 8 > payload.len() {
        return None;
    }
    Some(u64::from_le_bytes(
        payload[offset..offset + 8].try_into().ok()?,
    ))
}

fn read_u16(payload: &[u8], offset: usize) -> Option<u16> {
    if offset + 2 > payload.len() {
        return None;
    }
    Some(u16::from_le_bytes(
        payload[offset..offset + 2].try_into().ok()?,
    ))
}

/// Liest den Actor-Kopf (BPC-Typ 1) und liefert die Mesh-Verweise.
/// Build 36731: Zaehler bei 136..140, Mesh-Tabelle bei `mesh_offset`, jede
/// 152-Byte-Kennung traegt den Index-Buffer-Hash bei +48 und einen Zeiger auf
/// den Vertex-Buffer-Hash bei +8.
pub fn parse_actor(payload: &[u8]) -> Option<Vec<ActorMesh>> {
    if payload.len() <= 140 || payload[17] != 1 {
        return None;
    }
    let mesh_offset = read_i32(payload, 24)?;
    if mesh_offset <= 0 {
        return None;
    }
    let mesh_count = read_u16(payload, 136)? as usize;
    let material_count = payload[139];
    if mesh_count == 0 || material_count == 0 {
        return None;
    }
    let base = mesh_offset as usize;
    let mut out = Vec::new();
    for slot in 0..mesh_count {
        let offset = read_i32(payload, base + slot * 8)?;
        let record = offset as usize;
        let vertex_at = read_i32(payload, record + 8)? as usize;
        let index_hash = read_u64(payload, record + 48)?;
        let vertex_hash = read_u64(payload, vertex_at)?;
        out.push(ActorMesh {
            lod: (slot / material_count as usize) as u8,
            material: (slot % material_count as usize) as u8,
            vertex_buffer: vertex_hash,
            index_buffer: index_hash,
            material_appearance: 0,
        });
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Liest einen Vertex-Buffer (BPC-Typ 29).
pub fn parse_vertex_buffer(payload: &[u8]) -> Option<VertexBuffer> {
    if payload.len() <= 132 {
        return None;
    }
    let count = read_i32(payload, 52)? as u32;
    let offset = read_i32(payload, 56)? as usize;
    let stride = read_i32(payload, 112)? as u32;
    let format_hash = read_u64(payload, 124)?;
    if count == 0 || stride == 0 {
        return None;
    }
    let end = offset.checked_add(count as usize * stride as usize)?;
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
            kind: u32::from_le_bytes(payload[cursor + 8..cursor + 12].try_into().ok()?) as u8,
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
    let offset = read_i32(payload, 64)? as usize;
    let count = read_i32(payload, 104)? as u32;
    let width = read_i32(payload, 108)?;
    if count == 0 || (width != 2 && width != 4) {
        return None;
    }
    let end = offset.checked_add(count as usize * width as usize)?;
    if end > payload.len() {
        return None;
    }
    let mut out = Vec::new();
    for chunk in payload[offset..end].chunks_exact(width as usize) {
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
    let textures_offset = read_i32(payload, 32)? as usize;
    let material_seed = read_u64(payload, 72)?;
    let count = read_u16(payload, 84)? as u32;
    let mut out = Vec::new();
    let mut cursor = textures_offset;
    for _ in 0..count {
        if cursor + 12 > payload.len() {
            return None;
        }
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
    let bytes = component_bytes(entry.kind)?;
    let start = entry.offset as usize + component * bytes;
    if start + bytes > vertex.len() {
        return None;
    }
    let chunk = &vertex[start..start + bytes];
    match entry.kind {
        TYPE_HALF => Some(half_to_f32(u16::from_le_bytes(chunk.try_into().ok()?))),
        TYPE_FLOAT => Some(f32::from_le_bytes(chunk.try_into().ok()?)),
        _ => None,
    }
}

/// Baut Geometrie aus Vertex-Buffer, Format und Indizes.
pub fn build_mesh(
    buffer: &VertexBuffer,
    format: &[FormatEntry],
    indices: &[u32],
) -> Option<MeshData> {
    let position = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_POSITION)?;
    let normal = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_NORMAL);
    let uv = format
        .iter()
        .find(|e| e.stream == 0 && e.usage == USAGE_TEXCOORD0);
    let mut positions = Vec::with_capacity(buffer.count as usize);
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for vertex in 0..buffer.count {
        let start = vertex as usize * buffer.stride as usize;
        let slice = buffer.data.get(start..start + buffer.stride as usize)?;
        let mut p = [0.0f32; 3];
        for axis in 0..3 {
            p[axis] = attribute(position, slice, axis)?;
        }
        positions.push(p);
        if let Some(n) = normal {
            let mut q = [0.0f32; 3];
            for axis in 0..3 {
                q[axis] = attribute(n, slice, axis)?;
            }
            normals.push(q);
        }
        if let Some(t) = uv {
            if t.dimension < 2 {
                return None;
            }
            uvs.push([attribute(t, slice, 0)?, attribute(t, slice, 1)?]);
        }
    }
    let clean: Vec<u32> = indices
        .iter()
        .copied()
        .filter(|i| (*i as usize) < positions.len())
        .collect();
    if clean.is_empty() || clean.len() % 3 != 0 {
        return None;
    }
    Some(MeshData {
        positions,
        normals,
        uvs,
        indices: clean,
    })
}

use crate::{bpc, bpc_texture};
use serde_json::Value;
use std::{collections::HashMap, path::Path};

/// Lädt Vertex-, Index- und Texturdaten eines Modell-Assets aus den
/// Originaldaten und liefert Geometrie plus Diffuse-Textur.
pub fn load_model(
    original: &Path,
    data: &Value,
) -> Option<(MeshData, Option<bpc_texture::Texture>)> {
    let loc = |data: &Value, key: &str| -> Option<(String, usize)> {
        let entry = data.get(key)?;
        Some((
            entry.get("path")?.as_str()?.to_owned(),
            entry.get("row")?.as_u64()? as usize,
        ))
    };
    type Pack = bpc::Archive<std::io::BufReader<std::fs::File>>;
    let mut packs: HashMap<String, Pack> = HashMap::new();
    let mut read = |path: &str, row: usize| -> Option<Vec<u8>> {
        if !packs.contains_key(path) {
            let Ok(pack) = bpc::Archive::open(&original.join(path)) else {
                return None;
            };
            packs.insert(path.to_owned(), pack);
        }
        packs.get_mut(path)?.read_payload(row).ok()
    };
    let vertex = loc(data, "vertex")?;
    let index = loc(data, "index")?;
    let format = loc(data, "format")?;
    let vpayload = read(&vertex.0, vertex.1)?;
    let ipayload = read(&index.0, index.1)?;
    let fpayload = read(&format.0, format.1)?;
    let buffer = parse_vertex_buffer(&vpayload)?;
    let format = parse_vertex_format(&fpayload)?;
    let indices = parse_index_buffer(&ipayload)?;
    let mesh = build_mesh(&buffer, &format, &indices)?;
    let texture = data
        .get("textures")
        .and_then(Value::as_array)
        .and_then(|list| list.first())
        .and_then(|first| loc(first, "path").and_then(|(path, row)| read(&path, row)))
        .and_then(|payload| bpc_texture::decode(&payload).ok());
    Some((mesh, texture))
}

/// Sucht den letzten `o_`-Mesh-Namen in der Payload-Stringtable.
pub fn actor_name(payload: &[u8]) -> Option<String> {
    let mut name = None;
    let mut i = 0;
    while i + 2 <= payload.len() {
        if payload[i] == b'o' && payload[i + 1] == b'_' {
            if let Some(end) = payload[i..].iter().position(|&b| b == 0) {
                let s = &payload[i..i + end];
                if s.len() >= 3
                    && s.len() <= 256
                    && s.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    name = Some(String::from_utf8_lossy(s).into_owned());
                }
                i += end + 1;
                continue;
            }
        }
        i += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn parse_actor_returns_buffer_hashes() {
        let mut p = vec![0u8; 224];
        p[17] = 1;
        p[136..138].copy_from_slice(&1u16.to_le_bytes());
        p[138] = 1;
        p[139] = 1;
        p[24..28].copy_from_slice(&144i32.to_le_bytes());
        p[144..148].copy_from_slice(&152i32.to_le_bytes());
        p[160..164].copy_from_slice(&192i32.to_le_bytes());
        p[200..208].copy_from_slice(&0x3333u64.to_le_bytes());
        p[192..200].copy_from_slice(&0x1111u64.to_le_bytes());
        let meshes = parse_actor(&p).unwrap();
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].vertex_buffer, 0x1111);
        assert_eq!(meshes[0].index_buffer, 0x3333);
        assert_eq!(meshes[0].material_appearance, 0);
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
    }
}
