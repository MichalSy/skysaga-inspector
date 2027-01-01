//! Sichtbare Seiten nach Originalmaterial gruppieren. Ein Bild wird pro Szene nur einmal dekodiert.
use super::{
    super::model_view::{BlockAtlas, BlockMaps, Daylight, Terrain},
    source::{Source, hex, location},
    voxel::{Batch, SurfaceTile, Voxel},
    voxel_atlas::Tiles,
    world::*,
};
use serde_json::Value;
use skysaga_inspector::{
    bpc::Archive,
    bpc_mesh::{MeshData, Model, ModelPart, Surface},
    bpc_texture::{self, Texture},
};
use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::BufReader,
};
pub struct View {
    pub world: World,
    pub spawns: Vec<super::actors::Spawn>,
    pub model: Model,
    pub blocks: usize,
    pub objects: usize,
    pub trees: usize,
    pub missing: usize,
    pub terrain: Terrain,
    pub sky: Option<super::sky::Sky>,
    pub daylight: Option<Daylight>,
}

struct Images<'a> {
    source: &'a Source,
    packs: BTreeMap<u64, Archive<BufReader<File>>>,
    cached: HashMap<(u64, bool), usize>,
    textures: Vec<Texture>,
}
impl Images<'_> {
    fn daylight(&mut self, env: &Value) -> Option<Daylight> {
        let name = env["m_timeOfDayData"]["name"].as_str()?;
        let profile = self.source.report["time_of_day"]
            .as_array()?
            .iter()
            .find(|p| p["node"] == name)?;
        // Für den Startblick den hellsten belegten Tageszeitpunkt nehmen.
        let noon = profile["m_timeOfDayParams"]
            .as_array()?
            .iter()
            .max_by(|a, b| {
                let strength = |p: &Value| p["m_sunIntensity"].as_f64().unwrap_or(-1.);
                strength(a).total_cmp(&strength(b))
            })?;
        let number = |v: &Value, max: f32| {
            let x = v.as_f64()? as f32;
            (0.0..=max).contains(&x).then_some(x)
        };
        let time = number(&noon["m_timeOfDay"], 1.)?;
        let sunlight = number(&noon["m_sunIntensity"], 20.)?;
        let strength =
            number(&noon["m_ambientIntensity"], 10.)? * number(&profile["m_ambientScale"], 10.)?;
        let fog_name = profile["m_fogSettings"]["name"].as_str()?;
        let fog_profile = self.source.report["fog_settings"]
            .as_array()?
            .iter()
            .find(|f| f["node"] == fog_name)?;
        let fog = number(&noon["m_fogDensity"], 10.)?
            * number(&noon["m_fogScale"], 10.)?
            * number(&fog_profile["m_fogDensity"], 100.)?
            * number(&fog_profile["m_fogOnIslandDensityScale"], 10.)?;
        let grade = self.get(&profile["m_colourGradeLUTDay"])?;
        if (self.textures[grade].width, self.textures[grade].height) != (256, 16) {
            return None;
        }
        let ambient_slot = self.get(&profile["m_ambientLUT"])?;
        let lut = &self.textures[ambient_slot];
        if (lut.width, lut.height) != (32, 6) {
            return None;
        }
        // Die Spalten folgen dem Tagesverlauf. Die vier ähnlichen Zeilen
        // beschreiben die Seiten, die beiden anderen Himmel und Boden.
        let mut sun = [0.; 3];
        let mut ambient = [[0.; 3]; 6];
        let x = (time * 31.).round() as usize;
        for i in 0..3 {
            sun[i] = number(&noon["m_sunColour"][i], 255.)? * sunlight / 255.;
            let color = number(&noon["m_ambientColour"][i], 255.)? * strength / 255.;
            for (row, face) in ambient.iter_mut().enumerate() {
                face[i] = color * f32::from(lut.rgba[(row * 32 + x) * 4 + i]) / 255.;
            }
        }
        Some(Daylight {
            ambient,
            sun,
            fog,
            grade,
        })
    }

    fn atlas(&mut self) -> Option<(BlockAtlas, Tiles)> {
        let chunks = self.source.report["chunk_spawners"].as_array()?;
        let spawner = chunks.iter().find(|v| v["node"] == "ChunkSpawner")?;
        let variants = &spawner["material_variants"]["m_solidVoxelMaterial"];
        for level in ["ultra", "high", "medium", "low"] {
            if let Some(result) = self.atlas_pass(&variants[level]) {
                return Some(result);
            }
        }
        None
    }

    fn atlas_pass(&mut self, material: &Value) -> Option<(BlockAtlas, Tiles)> {
        let [near, far]: [f32; 2] =
            serde_json::from_value(material["cEdgeHighlightRange"].clone()).ok()?;
        if near < 0. || near >= far || !far.is_finite() {
            return None;
        }
        let links = &material["textures"];
        let ambient = self.get(&links["ambientOcclusionAtlas"])?;
        let edge = self.get(&links["edgeNormalAtlas"])?;
        let noise = self.get(&links["blendNoisemap"])?;
        let shape = |i: usize| (self.textures[i].width, self.textures[i].height);
        if shape(edge) != (512, 1920) || shape(noise) != (512, 512) {
            return None;
        }
        let tiles = Tiles::read(&self.textures[ambient])?;
        Some((
            BlockAtlas {
                ambient,
                edge,
                noise,
                range: [near, far],
            },
            tiles,
        ))
    }

    fn get(&mut self, entry: &Value) -> Option<usize> {
        self.load(entry, false)
    }

    fn load(&mut self, entry: &Value, tiled: bool) -> Option<usize> {
        let id = hex(&entry["id"])?;
        if let Some(&slot) = self.cached.get(&(id, tiled)) {
            return Some(slot);
        }
        let (bank, row) = location(entry)?;
        if let std::collections::btree_map::Entry::Vacant(slot) = self.packs.entry(bank) {
            slot.insert(self.source.archive(bank)?);
        }
        let pack = self.packs.get_mut(&bank)?;
        let item = pack.entries.get(row)?;
        if item.kind() != 0 || item.resource_id != id || item.unpacked_size > 6 * 1024 * 1024 {
            return None;
        }
        let data = pack.read_payload(row).ok()?;
        if data.get(..8)? != id.to_le_bytes() {
            return None;
        }
        let meta = bpc_texture::metadata(&data).ok()?;
        if (meta.width > 1024 || meta.height > 1024) && (meta.width, meta.height) != (512, 1920) {
            return None;
        }
        let slot = self.textures.len();
        let image = if tiled {
            bpc_texture::decode_voxel_tile(&data)
        } else {
            bpc_texture::decode(&data)
        };
        self.textures.push(image.ok()?);
        self.cached.insert((id, tiled), slot);
        Some(slot)
    }
}

pub(super) fn part(mesh: MeshData, texture: usize, cutout: bool) -> ModelPart {
    ModelPart {
        surfaces: vec![Surface {
            face: None,
            maps: None,
            start: 0,
            count: mesh.indices.len(),
            texture: Some(texture),
            cutout,
        }],
        mesh,
        texture: Some(texture),
        cutout,
        points: false,
        point_tangents: None,
    }
}

fn surfaces(
    images: &mut Images<'_>,
    v: &Value,
    detail: &mut Vec<Option<BlockMaps>>,
) -> Option<[SurfaceTile; 3]> {
    let mut result = [SurfaceTile::default(); 3];
    let tiled = v["m_addTexturesToAtlas"].as_bool()?;
    for (i, prefix) in ["m_top", "m_side", "m_bottom"].iter().enumerate() {
        if i != 0 && v["m_useTopTexturesForAllSides"] == true {
            result[i] = result[0];
            continue;
        }
        let mut slot =
            |kind: &str, var: &str| images.load(&v[format!("{prefix}{kind}Map{var}")], tiled);
        let color = slot("Colour", "")?;
        if let (Some(n), Some(s)) = (slot("Normal", ""), slot("Specular", "")) {
            let b = [
                slot("Colour", "B").unwrap_or(color),
                slot("Normal", "B").unwrap_or(n),
                slot("Specular", "B").unwrap_or(s),
            ];
            if detail.len() <= color {
                detail.resize(color + 1, None);
            }
            detail[color] = Some(BlockMaps {
                normal: n,
                specular: s,
                other: b,
            });
        }
        let stored_width = images.textures[color].width + if tiled { 16 } else { 0 };
        result[i] = SurfaceTile {
            slot: color,
            span: stored_width as f32 / 64.,
        };
    }
    Some(result)
}

pub fn build(source: &Source) -> Result<View, String> {
    let v = source
        .templates
        .get("CrumbleVoxel")
        .and_then(|t| source.model(t.id))
        .and_then(|m| Voxel::from_mesh(&m.parts.first()?.mesh))
        .ok_or("Das Blockmodell CrumbleVoxel konnte nicht aus der Installation geladen werden.")?;
    let mut world = World::build();
    super::scatter::populate(&mut world, &source.report);
    let mut images = Images {
        source,
        packs: BTreeMap::new(),
        cached: HashMap::new(),
        textures: vec![],
    };
    let mut terrain = Terrain::default();
    let tiles = images.atlas().map(|(atlas, tiles)| {
        terrain.atlas = Some(atlas);
        tiles
    });
    let mut slots = BTreeMap::new();
    let voxels = source.report["voxels"]
        .as_array()
        .ok_or("Voxeldefinitionen fehlen")?;
    for b in [
        Block::Grass,
        Block::Dirt,
        Block::Stone,
        Block::Rock,
        Block::Wood,
    ] {
        let name = format!("Voxel_{}", b.name());
        let slot = voxels
            .iter()
            .find(|v| v["node"] == name)
            .and_then(|v| surfaces(&mut images, v, &mut terrain.maps))
            .ok_or_else(|| format!("{name} oder seine Farbtextur fehlt."))?;
        slots.insert(b, slot);
    }
    let mut parts = Vec::new();
    let mut blocks = 0;
    // Kleinere räumliche Gruppen lassen sich außerhalb des Blickfelds auslassen.
    for z0 in (-Z..Z).step_by(32) {
        for x0 in (-X..X).step_by(32) {
            let mut batches: Vec<_> = (0..images.textures.len())
                .map(|_| Batch::default())
                .collect();
            for z in z0..Z.min(z0 + 32) {
                for x in x0..X.min(x0 + 32) {
                    let Some(top) = world.top(x, z) else { continue };
                    for y in 0..=top {
                        let b = world.get(x, y, z);
                        if b == Block::Air {
                            continue;
                        }
                        blocks += 1;
                        v.append(&world, [x, y, z], slots[&b], &mut batches, tiles.as_ref());
                    }
                }
            }
            for (slot, batch) in batches.into_iter().enumerate() {
                if !batch.mesh.indices.is_empty() {
                    terrain.corners.extend(batch.tiles);
                    parts.push(part(batch.mesh, slot, false));
                }
            }
        }
    }
    let environment = super::sky::environment(source);
    let daylight = environment.and_then(|env| images.daylight(env));
    let mut model = Model {
        parts,
        textures: images.textures,
        motion: None,
        expected_parts: 0,
    };
    let objects = super::entities::place(&mut model, &mut terrain, &world, source);
    let trees = super::trees::populate(&mut model, &mut terrain, &world, source);
    let spawns = super::actors::roster(source, &world);
    let missing = world.props.len() - objects + world.trees.len() - trees + 4 + world.flags.len()
        - spawns.len();
    model.expected_parts = model.parts.len();
    let sky = environment.and_then(|env| super::sky::Sky::load(source, env).ok());
    Ok(View {
        world,
        spawns,
        model,
        blocks,
        objects,
        trees,
        missing,
        terrain,
        sky,
        daylight,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "braucht die lokale Installation von Build 36731"]
    fn original_level_world() {
        let source = super::super::source::original();
        let view = build(&source).unwrap();
        assert_eq!(view.missing, 0);
        assert!(view.sky.is_some());
        let light = view.daylight.as_ref().unwrap();
        assert_eq!(light.sun[0], 5.);
        assert!((light.fog - 2.8).abs() < 0.001);
        assert!(light.ambient[4][2] > light.ambient[5][2]);
        assert!(view.blocks > 100_000 && view.trees > 50 && view.objects > 150);
        assert_eq!(view.spawns.len(), 4 + view.world.flags.len());
        let m = &view.model;
        let vertices: usize = m.parts.iter().map(|p| p.mesh.positions.len()).sum();
        let triangles: usize = m.parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
        eprintln!(
            "{} Blöcke, {} Objekte, {} Bäume, {} Punkte, {} Dreiecke, {} Texturen",
            view.blocks,
            view.objects,
            view.trees,
            vertices,
            triangles,
            m.textures.len()
        );
        let mut maps = 0;
        for p in &m.parts {
            for ids in p.surfaces.iter().filter_map(|s| s.maps) {
                assert!(ids.into_iter().all(|i| i < m.textures.len()));
                maps += 1;
            }
            assert!(!p.points);
            assert_eq!(p.mesh.uvs.len(), p.mesh.positions.len());
            assert_eq!(p.mesh.normals.len(), p.mesh.positions.len());
            assert!(
                p.mesh
                    .indices
                    .iter()
                    .all(|&i| (i as usize) < p.mesh.positions.len())
            );
            assert!(
                p.surfaces
                    .iter()
                    .all(|s| s.texture.is_some_and(|id| id < m.textures.len()))
            );
        }
        assert!(maps >= 20);
        let actual: usize = m
            .parts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let count = view.terrain.placements.get(&i).map_or(1, Vec::len);
                count * p.surfaces.iter().map(|s| s.count / 3).sum::<usize>()
            })
            .sum();
        eprintln!(
            "{actual} Dreiecke mit Instanzen, {} Gruppen",
            view.terrain.placements.len()
        );
        assert!(vertices < 1_000_000);
        assert!(actual > 4_000_000 && actual > triangles * 4);
        let map = view.terrain.atlas.as_ref().unwrap();
        assert_eq!(map.range, [25., 30.]);
        assert_eq!(m.textures[map.noise].width, 512);
        let count = m
            .parts
            .iter()
            .filter(|p| {
                p.texture
                    .and_then(|id| view.terrain.maps.get(id))
                    .is_some_and(Option::is_some)
            })
            .map(|p| p.mesh.positions.len())
            .sum::<usize>();
        assert_eq!(count, view.terrain.corners.len());
        assert!(count > 100_000);
        for detail in view.terrain.maps.iter().flatten() {
            assert!(detail.normal < m.textures.len() && detail.specular < m.textures.len());
            assert!(detail.other.iter().all(|&i| i < m.textures.len()));
        }
    }
}
