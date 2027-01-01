//! Ein Ausschnitt aus dem bereits geladenen Modellkatalog. Nur die
//! Originalressourcen des Katalogs gehen an den Hintergrundthread.
use super::super::{Library, model_clips, preview};
use serde_json::Value;
use skysaga_inspector::{
    bpc::Archive,
    bpc_crc::crc64,
    bpc_mesh::{self, Model},
};
use std::{
    collections::HashMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

pub struct Source {
    pub root: PathBuf,
    pub report: Value,
    pub templates: HashMap<String, Prefab>,
    pub animations: HashMap<u64, Clips>,
    pub models: HashMap<u64, Value>,
    pub palette: super::palette::Palette,
}

pub struct Clips {
    pub names: HashMap<usize, String>,
    pub sets: Vec<(usize, Value)>,
    pub choices: Vec<model_clips::Choice>,
}

pub struct Prefab {
    pub id: u64,
    pub animation: Option<String>,
    pub materials: [Option<String>; 4],
}

fn materials(info: &Value) -> [Option<String>; 4] {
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

pub fn id(key: &str) -> u64 {
    crc64(key.to_ascii_lowercase().as_bytes(), 0)
}

pub fn hex(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.as_str()?.strip_prefix("0x")?, 16).ok()
}

pub fn location(entry: &Value) -> Option<(u64, usize)> {
    let [target] = entry["rows"].as_array()?.as_slice() else {
        return None;
    };
    Some((target[0].as_u64()?, target[1].as_u64()?.try_into().ok()?))
}

impl Source {
    pub fn from_library(l: &Library) -> Self {
        let mut animations = HashMap::new();
        let mut models = HashMap::new();
        let animated = [
            "o_human",
            "o_scst_flag_a",
            "o_crea_wolf_generic_uni",
            "o_crea_SkeletonHead _generic_uni",
        ]
        .map(id);
        for a in l
            .catalog
            .assets
            .iter()
            .filter(|a| a.kind == skysaga_inspector::AssetKind::Model)
        {
            let Some(data) = a.data.as_ref() else {
                continue;
            };
            let key = if data["point_cloud"] == true && a.key.starts_with("o_tree_") {
                id(&a.key)
            } else if let Some(key) = data["actor"]["resource_id"]
                .as_str()
                .and_then(|v| u64::from_str_radix(v, 16).ok())
            {
                key
            } else {
                continue;
            };
            if animated.contains(&key) && !animations.contains_key(&key) {
                let (sets, choices) = model_clips::sources(l, a);
                if !sets.is_empty() {
                    let names = sets
                        .iter()
                        .map(|(i, _)| (*i, l.catalog.assets[*i].key.clone()))
                        .collect();
                    animations.insert(
                        key,
                        Clips {
                            names,
                            sets,
                            choices,
                        },
                    );
                }
            }
            // Auch mit einem offenen Referenzordner bleibt die BPC-ID maßgeblich.
            // Keine Varianten oder Zusammenstellungen aus dem Referenzprojekt kopieren.
            if let std::collections::hash_map::Entry::Vacant(slot) = models.entry(key) {
                let mut record = serde_json::Map::new();
                for name in ["actor", "parts", "part_count", "sockets", "point_cloud"] {
                    if let Some(v) = data.get(name) {
                        record.insert(name.into(), v.clone());
                    }
                }
                slot.insert(Value::Object(record));
            }
        }
        Self {
            root: PathBuf::from(l.paths.original.trim()),
            models,
            palette: Default::default(),
            animations,
            report: Value::Null,
            templates: HashMap::new(),
        }
    }

    pub fn load(mut self) -> Result<Self, String> {
        self.report = skysaga_inspector::levels::read(&self.root).map_err(|e| e.to_string())?;
        for sector in self.report["sectors"].as_array().into_iter().flatten() {
            for m in sector["direct_meshes"].as_array().into_iter().flatten() {
                let Some(key) = hex(&m["actor"]["id"]) else {
                    continue;
                };
                let Some(data) = self.models.get(&key) else {
                    continue;
                };
                let (Some((bank, row)), Some(name)) = (location(&m["actor"]), m["node"].as_str())
                else {
                    continue;
                };
                let a = &data["actor"];
                if bank >= 16
                    || a["row"] != row
                    || !a["path"].as_str().is_some_and(|p| {
                        Path::new(p).ends_with(format!("Data/ResBank_{bank:04}.bpc"))
                    })
                {
                    continue;
                }
                self.templates.insert(
                    name.into(),
                    Prefab {
                        id: key,
                        animation: m["animation_set"].as_str().map(str::to_owned),
                        materials: materials(&m["material_info"]),
                    },
                );
            }
        }
        self.palette = super::palette::Palette::load(&self);
        Ok(self)
    }

    pub fn archive(&self, bank: u64) -> Option<Archive<BufReader<File>>> {
        if bank >= 16 {
            return None;
        }
        let dir = if self.root.join("Client").is_dir() {
            "Client/Data"
        } else {
            "Data"
        };
        let relative = format!("{dir}/ResBank_{bank:04}.bpc");
        let (path, _) = preview::checked_file(
            &preview::canonical_root(&self.root).ok()?,
            Path::new(&relative),
        )
        .ok()?;
        Archive::open(&path).ok()
    }

    pub fn named_texture(
        &self,
        bank: u64,
        name: &str,
    ) -> Option<skysaga_inspector::bpc_texture::Texture> {
        let mut pack = self.archive(bank)?;
        let key = id(name);
        let mut matches = pack
            .entries
            .iter()
            .filter(|e| e.resource_id == key && e.kind() == 0);
        let e = *matches.next()?;
        if matches.next().is_some() || e.unpacked_size > 4 * 1024 * 1024 {
            return None;
        }
        let bytes = pack.read_payload(e.row).ok()?;
        if bytes.get(..8)? != key.to_le_bytes() {
            return None;
        }
        let meta = skysaga_inspector::bpc_texture::metadata(&bytes).ok()?;
        if meta.width.max(meta.height) > 2048 {
            return None;
        }
        skysaga_inspector::bpc_texture::decode(&bytes).ok()
    }

    pub fn data(&self, key: &str) -> Option<&Value> {
        self.models.get(&id(key))
    }
    pub fn model(&self, key: u64) -> Option<Model> {
        bpc_mesh::load_model(&self.root, self.models.get(&key)?)
    }
}

#[cfg(test)]
pub fn original() -> Source {
    use super::super::Paths;
    let library = Library::open(Paths {
        original: std::env::var("SKYSAGA_TEST_ORIGINAL").unwrap(),
        reference: std::env::var("SKYSAGA_TEST_REFERENCE").unwrap_or_default(),
        ..Default::default()
    })
    .unwrap();
    Source::from_library(&library).load().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn material_slots_keep_original_order_and_default() {
        let info = serde_json::json!({
            "m_material1": {"name": "Material_Test"},
            "m_material3": {"name": "Material_Neutral"},
            "m_material4": {"name": "Material_Last"},
            "m_defaultMaterial": {"name": "Material_Default"}
        });
        assert_eq!(
            materials(&info),
            ["Test", "Default", "Default", "Last"].map(|s| Some(s.to_owned()))
        );
        assert!(materials(&Value::Null).iter().all(Option::is_none));
    }
}
