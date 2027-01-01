//! Materialvorgaben aus dem Originalkatalog. Im Katalog stehen nur Verweise.
//! Die Farbtabellen werden mit der Oberfläche geladen, die sie tatsächlich benutzt.
use crate::{
    bpc_assets::{Loader, Resource},
    bpc_texture::{self, ColourLut, Texture},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Appearances {
    pub materials: BTreeMap<String, Material>,
    pub templates: BTreeMap<String, Template>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Template {
    pub actor: Resource,
    pub animation: Option<String>,
    pub materials: [Option<String>; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub table: Resource,
    pub surface: [f32; 3],
}

pub type Slots = [Option<Material>; 4];

impl Appearances {
    pub fn is_empty(&self) -> bool {
        self.materials.is_empty() && self.templates.is_empty()
    }

    /// Die Vorschau darf die unbestimmten Kanäle einer Instanz belegen.
    /// Eine vorhandene, aber unlesbare Bindung wird dabei nie überschrieben.
    pub fn slots(&self, template: Option<&Template>, defaults: [&str; 4]) -> Slots {
        std::array::from_fn(|i| {
            let name = template
                .and_then(|m| m.materials[i].as_deref())
                .unwrap_or(defaults[i]);
            self.materials.get(name).cloned()
        })
    }

    /// Ein einzelner Actor benennt keine seiner Varianten. Nur die in allen
    /// Vorlagen übereinstimmenden Slots sind auch ohne Instanz verwendbar.
    pub(crate) fn common_slots(&self) -> HashMap<u64, Slots> {
        let mut common = HashMap::<u64, Slots>::new();
        for t in self.templates.values() {
            let slots = self.slots(Some(t), [""; 4]);
            common
                .entry(t.actor.resource_id)
                .and_modify(|previous| {
                    for (a, b) in previous.iter_mut().zip(&slots) {
                        if a != b {
                            *a = None;
                        }
                    }
                })
                .or_insert(slots);
        }
        common.retain(|_, slots| slots.iter().any(Option::is_some));
        common
    }
}

pub(crate) fn surface(row: &Value) -> Option<[f32; 3]> {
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

pub(crate) fn material_names(info: &Value) -> [Option<String>; 4] {
    let material = |key: &str| {
        info[key]["name"]
            .as_str()?
            .strip_prefix("Material_")
            .filter(|s| !s.is_empty() && *s != "Neutral")
    };
    let default = material("m_defaultMaterial");
    ["m_material1", "m_material2", "m_material3", "m_material4"]
        .map(|field| material(field).or(default).map(str::to_owned))
}

struct Paint {
    resource: Resource,
    slots: Slots,
    mask: Texture,
    colours: [Option<Arc<ColourLut>>; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Use {
    #[default]
    Original,
    Tile,
    Colour(usize),
    Specular(usize),
}

/// Die Identität eines fertigen Bilds umfasst auch den gewählten Ausschnitt,
/// die Maske und die Materialbelegung. Rohtexturen werden nie umgefärbt.
pub struct Textures {
    pub images: Vec<Texture>,
    loaded: HashMap<(Resource, Use), (usize, u8)>,
    paints: Vec<Paint>,
    remaining: usize,
}

impl Default for Textures {
    fn default() -> Self {
        Self {
            images: Vec::new(),
            loaded: HashMap::new(),
            paints: Vec::new(),
            // Gemeinsamer Platz für alle dekodierten Karten und Masken der Szene.
            remaining: 256 * 1024 * 1024,
        }
    }
}

impl Textures {
    pub fn load(&mut self, loader: &Loader, r: &Resource, tiled: bool) -> Option<usize> {
        self.get(
            loader,
            r,
            if tiled { Use::Tile } else { Use::Original },
            false,
        )
    }

    pub(crate) fn paint(
        &mut self,
        loader: &Loader,
        mask: Option<&Resource>,
        slots: &Slots,
    ) -> Option<usize> {
        let resource = mask?;
        if slots.iter().all(Option::is_none) {
            return None;
        }
        if let Some(i) = self
            .paints
            .iter()
            .position(|p| &p.resource == resource && &p.slots == slots)
        {
            return Some(i);
        }
        let bytes = loader.read(resource, 0, 8 * 1024 * 1024).ok()?;
        let meta = bpc_texture::metadata(&bytes).ok()?;
        if !meta.supports_preview() {
            return None;
        }
        let remaining = self
            .remaining
            .checked_sub(meta.width as usize * meta.height as usize * 4)?;
        let mask = bpc_texture::decode(&bytes).ok()?;
        let colours: [_; 4] =
            std::array::from_fn(|i| loader.colour_table(&slots[i].as_ref()?.table));
        if colours.iter().all(Option::is_none) {
            return None;
        }
        self.remaining = remaining;
        let id = self.paints.len();
        self.paints.push(Paint {
            resource: resource.clone(),
            slots: slots.clone(),
            mask,
            colours,
        });
        Some(id)
    }

    pub(crate) fn get(
        &mut self,
        loader: &Loader,
        r: &Resource,
        usage: Use,
        normal: bool,
    ) -> Option<usize> {
        loader.cancel.check().ok()?;
        let key = (r.clone(), usage);
        if let Some(&(i, format)) = self.loaded.get(&key) {
            return (!normal || format == 23).then_some(i);
        }
        let payload = loader.read(r, 0, 32 * 1024 * 1024).ok()?;
        let meta = bpc_texture::metadata(&payload).ok()?;
        if !meta.supports_preview() || (normal && meta.format != 23) {
            return None;
        }
        let remaining = self
            .remaining
            .checked_sub(meta.width as usize * meta.height as usize * 4)?;
        let mut texture = match usage {
            Use::Tile => bpc_texture::decode_voxel_tile(&payload),
            _ => bpc_texture::decode(&payload),
        }
        .ok()?;
        if let Use::Colour(index) | Use::Specular(index) = usage {
            let paint = self.paints.get(index)?;
            map_texture(&mut texture, &paint.mask, |slot, pixel| {
                let Some(lut) = &paint.colours[slot] else {
                    return;
                };
                if matches!(usage, Use::Colour(_)) {
                    lut.apply(pixel);
                } else if let Some(material) = &paint.slots[slot] {
                    apply_surface(pixel, material.surface);
                }
            });
        }
        self.remaining = remaining;
        let index = self.images.len();
        self.images.push(texture);
        self.loaded.insert(key, (index, meta.format));
        Some(index)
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
