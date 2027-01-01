//! Belegte MaterialInfo-Slots haben Vorrang. Für unbestimmte Slots der
//! Rekonstruktion wählen wir Materialien aus demselben Originalarchiv.
use super::source::{Source, hex, location};
use serde_json::Value;
use skysaga_inspector::{
    bpc_mesh::{self, Model},
    bpc_texture::{ColourLut, Texture},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[derive(Default)]
pub struct Palette(HashMap<String, Material>);

struct Material {
    lut: Arc<ColourLut>,
    surface: [f32; 3],
}

fn surface(row: &Value) -> Option<[f32; 3]> {
    let value = |key: &str| {
        let n = row[key].as_f64()? as f32;
        (n.is_finite() && n >= 0.).then_some(n.min(1.))
    };
    Some([
        value("m_emissive")?,
        value("m_glossiness")?,
        value("m_metalness")?,
    ])
}

const GREEN: &str = "Plant_Green";
const LIME: &str = "Plant_Lime";
const BARK: &str = "Wood_Brown";
const RED: &str = "Fabric_Red";
const WHITE: &str = "Fabric_White";
const BLUE: &str = "Fabric_Blue";
const SKIN: &str = "Human_Skin_Light";
const HAIR: &str = "Human_Hair_Brown";
const BONE: &str = "Bone_White";
const WOLF: &str = "Wolf_Skin_Brown";

fn selected(name: &str) -> Option<[&'static str; 4]> {
    match name {
        "Light_Lantern_A" => Some(["", "Wax_Yellow", "", ""]),
        "Flag_A" => Some([RED, "", "", ""]),
        "Tent" => Some([WHITE, BLUE, BLUE, "Fabric_Brown"]),
        "Shrub_CottonPlant_A" => Some(["Plant_Brown", "Plant_Brown", WHITE, ""]),
        "Shrub_A" | "Shrub_B" => Some([GREEN, "Plant_Red", "", ""]),
        "Mushroom_Field_A" | "Mushroom_Field_B" => Some(["Plant_White", "Plant_Brown", "", ""]),
        n if n.starts_with("Scatter_Grass") => Some([LIME; 4]),
        n if n.starts_with("Scatter_Flower") => {
            Some([GREEN, "Plant_Red", "Plant_White", "Plant_Yellow"])
        }
        n if n.starts_with("Scatter_Leaves") => Some([GREEN; 4]),
        n if n.starts_with("o_char_HumanHair") => Some([HAIR; 4]),
        n if n.starts_with("o_char_Human") => Some([SKIN, HAIR, "", SKIN]),
        n if n.starts_with("o_crea_Skeleton") => Some([BONE, BONE, "Skeleton_Eyes_Green", BONE]),
        n if n.contains("wolf") => Some([WOLF, WOLF, "Wolf_Eyes_Brown", WOLF]),
        n if n.starts_with("o_gear_explorer") => {
            Some([BLUE, "Fabric_Brown", "metal_Yellow", WHITE])
        }
        n if n.starts_with("o_gear_settler") => Some([RED, BARK, WHITE, RED]),
        _ => None,
    }
}

impl Palette {
    pub fn load(s: &Source) -> Self {
        let mut archive = BTreeMap::new();
        let mut colors = HashMap::new();
        let mut tables = HashMap::<u64, Arc<ColourLut>>::new();
        for row in s.report["materials"].as_array().into_iter().flatten() {
            let Some(name) = row["node"]
                .as_str()
                .and_then(|n| n.strip_prefix("Material_"))
            else {
                continue;
            };
            let link = &row["m_colourLUTTexture"];
            let Some((bank, index)) = location(link) else {
                continue;
            };
            let Some(pack) = archive
                .entry(bank)
                .or_insert_with(|| s.archive(bank))
                .as_mut()
            else {
                continue;
            };
            let Some(e) = pack.entries.get(index) else {
                continue;
            };
            let key = e.resource_id;
            if e.kind() != 0 || e.unpacked_size != 16508 || hex(&link["id"]) != Some(key) {
                continue;
            }
            let lut = match tables.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let Ok(bytes) = pack.read_payload(index) else {
                        continue;
                    };
                    if !bytes.starts_with(&key.to_le_bytes()) {
                        continue;
                    }
                    let Ok(lut) = ColourLut::decode(&bytes) else {
                        continue;
                    };
                    e.insert(Arc::new(lut)).clone()
                }
            };
            if let Some(surface) = surface(row) {
                colors.insert(name.into(), Material { lut, surface });
            }
        }
        Self(colors)
    }

    pub fn get(&self, material: &str) -> Option<&ColourLut> {
        self.0.get(material).map(|p| p.lut.as_ref())
    }

    pub fn apply<'a>(
        &self,
        source: &Source,
        model: &mut Model,
        assignments: impl IntoIterator<Item = (&'a str, &'a Value, std::ops::Range<usize>)>,
    ) {
        // Zusammengehörende Kleidungsstücke können eine einzige Textur
        // benutzen. Jeden Bildpuffer nur einmal pro Modell umrechnen.
        let mut seen = HashSet::new();
        for (name, data, range) in assignments {
            let prefab = source.templates.get(name);
            let fallback = selected(name).unwrap_or_default();
            let maps: [_; 4] = std::array::from_fn(|i| {
                let slot = prefab
                    .and_then(|m| m.materials[i].as_deref())
                    .unwrap_or(fallback[i]);
                self.0.get(slot)
            });
            if maps.iter().all(Option::is_none) {
                continue;
            }
            let Some(parts) = data["parts"].as_array() else {
                continue;
            };
            if parts.len() != range.len() {
                continue;
            }
            for (src, i) in parts.iter().zip(range) {
                let piece = &model.parts[i];
                let sub = src["materials"].as_array();
                for (j, surface) in piece.surfaces.iter().enumerate() {
                    let Some(slot) = surface.texture else {
                        continue;
                    };
                    let item = sub.and_then(|m| m.get(j)).unwrap_or(src);
                    let specular = surface.maps.map(|m| m[1]);
                    if seen.contains(&slot) && specular.is_none_or(|i| seen.contains(&i)) {
                        continue;
                    }
                    let Some(mask) = bpc_mesh::load_material_mask(&source.root, item) else {
                        continue;
                    };
                    if seen.insert(slot) {
                        map_texture(&mut model.textures[slot], &mask, |i, pixel| {
                            if let Some(m) = maps[i] {
                                m.lut.apply(pixel);
                            }
                        });
                    }
                    if let Some(slot) = specular
                        && seen.insert(slot)
                    {
                        map_texture(&mut model.textures[slot], &mask, |i, pixel| {
                            if let Some(m) = maps[i] {
                                apply_surface(pixel, m.surface);
                            }
                        });
                    }
                }
            }
        }
    }
}

fn apply_surface(pixel: &mut [u8; 4], [emissive, gloss, metal]: [f32; 3]) {
    pixel[0] = pixel[0].max((emissive * 255.).round() as u8);
    pixel[1] = (pixel[1] as f32 * gloss).round() as u8;
    pixel[2] = (metal * 255.).round() as u8;
}

fn map_texture(tex: &mut Texture, mask: &Texture, mut apply: impl FnMut(usize, &mut [u8; 4])) {
    let width = tex.width as usize;
    for (i, pixel) in tex.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (i % width) * mask.width as usize / width;
        let y = (i / width) * mask.height as usize / tex.height as usize;
        let value = mask.rgba[4 * (y * mask.width as usize + x)];
        // Der Vorpass liest R und trennt die Klassen bei 1/4, 1/2 und 3/4.
        if value == 0 || value == 255 {
            continue;
        }
        apply((value >> 6) as usize, pixel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mask_uses_red_and_leaves_unassigned_pixels_unchanged() {
        let mask = Texture {
            width: 6,
            height: 1,
            rgba: [0, 33, 99, 156, 222, 255]
                .into_iter()
                .flat_map(|x| [x, 0, 0, 255])
                .collect(),
        };
        let mut tex = Texture {
            width: 12,
            height: 2,
            rgba: [77, 42, 19, 162].repeat(24),
        };
        map_texture(&mut tex, &mask, |slot, p| p[0] = slot as u8);
        for row in tex.rgba.as_chunks::<48>().0 {
            let pixels = row.as_chunks::<4>().0;
            let values = pixels.iter().map(|p| p[0]).collect::<Vec<_>>();
            assert_eq!(values, [77, 77, 0, 0, 1, 1, 2, 2, 3, 3, 77, 77]);
            assert!(pixels.iter().all(|p| p[1..] == [42, 19, 162]));
        }
    }

    #[test]
    fn physical_properties_follow_material_behaviour() {
        let mut data = serde_json::json!({"m_glossiness":0.16,"m_metalness":0.5,"m_emissive":0.25});
        let mut pixel = [0, 200, 0, 100];
        apply_surface(&mut pixel, surface(&data).unwrap());
        assert_eq!(pixel, [64, 32, 128, 100]);
        data["m_metalness"] = (-0.2).into();
        assert!(surface(&data).is_none());
    }
}
