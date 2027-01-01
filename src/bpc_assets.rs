//! Geprüfte BPC-Verweise und begrenzte Lesevorgänge für eine Vorschau.
use crate::{
    Asset, AssetKind, SourceKind, bpc_crc,
    bpc_texture::{self, ColourLut, Texture},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{
    cell::{RefCell, RefMut},
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};

/// Ein Auftrag besitzt seinen eigenen Abbruchschalter. Ein Quellenwechsel
/// darf weder die nächste Auswahl abbrechen noch auf das Dateisystem warten.
#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);

impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn check(&self) -> io::Result<()> {
        if self.0.load(Ordering::Relaxed) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Laden abgebrochen",
            ))
        } else {
            Ok(())
        }
    }
}

pub fn key(name: &str) -> u32 {
    bpc_crc::crc32(name.to_lowercase().as_bytes(), 0)
}

pub fn id(name: &str) -> u64 {
    bpc_crc::crc64(name.to_lowercase().as_bytes(), 0)
}

/// Verweise auf die vorhandenen Katalogeinträge. Mehrdeutige Entitätsnamen
/// erhalten kein Modell. Ein Punktpuffer wird nie einem Actor vorgezogen.
#[derive(Clone, Debug, Default)]
pub struct ModelIndex {
    actors: HashMap<u64, usize>,
    entities: HashMap<u32, Option<usize>>,
}

impl ModelIndex {
    pub(crate) fn build(assets: &[Asset]) -> Self {
        let mut index = Self::default();
        for (i, a) in assets
            .iter()
            .enumerate()
            .filter(|(_, a)| a.kind == AssetKind::Model)
        {
            let Some(data) = &a.data else { continue };
            if let Some(actor) = actor_id(data) {
                index.actors.insert(actor, i);
            } else if data["point_cloud"] == true {
                index.actors.entry(id(&a.key)).or_insert(i);
            }
            for alias in data["entities"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                index
                    .entities
                    .entry(key(alias))
                    .and_modify(|v| {
                        if *v != Some(i) {
                            *v = None;
                        }
                    })
                    .or_insert(Some(i));
            }
        }
        index
    }

    pub fn actor(&self, id: u64) -> Option<usize> {
        self.actors.get(&id).copied()
    }

    pub fn entity(&self, id: u32) -> Option<usize> {
        self.entities.get(&id).copied().flatten()
    }
}

pub(crate) type TextureIndex = HashMap<u64, Option<usize>>;

/// Nach dem Sortieren werden die Positionen neu bestimmt. Ein zweiter
/// Treffer sperrt die Zuordnung auch dann, wenn der Name plausibel wirkt.
pub(crate) fn texture_index(assets: &[Asset]) -> TextureIndex {
    let mut ids = TextureIndex::new();
    for (i, asset) in assets.iter().enumerate() {
        if asset.kind == AssetKind::BpcTexture
            && asset.source.kind == SourceKind::Original
            && let Some(data) = &asset.data
            && let Some(id) = resource_id(data)
        {
            ids.entry(id).and_modify(|v| *v = None).or_insert(Some(i));
        }
    }
    ids
}

fn parse_hex(digits: &str) -> Option<u64> {
    if digits.is_empty() || digits.len() > 16 || !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

pub(crate) fn hex_id(digits: &str) -> Option<u64> {
    if digits.len() != 16 {
        return None;
    }
    parse_hex(digits)
}

pub(crate) fn resource_id(data: &Value) -> Option<u64> {
    hex_id(data.get("resource_id")?.as_str()?)
}

pub(crate) fn actor_id(data: &Value) -> Option<u64> {
    resource_id(data.get("actor")?)
}

pub(crate) fn link_id(text: &str) -> Option<u64> {
    hex_id(text.strip_prefix("0x")?)
}

// Der Katalog behält auch außerhalb des Zahlenbereichs von JavaScript
// seine 16-stellige hexadezimale Schreibweise.
mod hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};
    pub fn serialize<S: Serializer>(id: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{id:016X}"))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        super::parse_hex(&String::deserialize(d)?)
            .ok_or_else(|| D::Error::custom("Ungültige hexadezimale Ressourcen-ID"))
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Resource {
    pub path: String,
    pub row: usize,
    #[serde(with = "hex")]
    pub resource_id: u64,
}

impl Resource {
    pub fn from_texture(asset: &Asset) -> Option<Self> {
        Self::from_asset(asset, AssetKind::BpcTexture)
    }

    pub fn from_table(asset: &Asset) -> Option<Self> {
        Self::from_asset(asset, AssetKind::StringTable)
    }

    fn from_asset(asset: &Asset, kind: AssetKind) -> Option<Self> {
        if asset.kind != kind || asset.source.kind != SourceKind::Original {
            return None;
        }
        let data = asset.data.as_ref()?;
        Some(Self {
            path: asset.source.path.clone(),
            row: data["row"].as_u64()?.try_into().ok()?,
            resource_id: resource_id(data)?,
        })
    }
}

mod pack;
pub(crate) use pack::Pack;
pub(crate) type Banks = Vec<(String, Pack)>;
pub type Directories = Arc<HashMap<String, crate::bpc::Directory>>;

/// Ein Leser pro Ladeauftrag. Alle Bauteile verwenden dieselben offenen
/// Indizes. Nach Abschluss bleiben weder Dateihandles noch Rohdaten im Tab.
pub struct Loader {
    root: PathBuf,
    prefix: &'static str,
    budget: pack::Budget,
    packs: RefCell<Banks>,
    directories: Directories,
    tables: RefCell<HashMap<Resource, Arc<ColourLut>>>,
    pub cancel: Cancellation,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Loader {
    pub fn new(root: &Path) -> io::Result<Self> {
        Self::cancellable(root, Cancellation::default())
    }

    pub fn cancellable(root: &Path, cancel: Cancellation) -> io::Result<Self> {
        cancel.check()?;
        let root = crate::local::root(root)?;
        let prefix = crate::local::client_prefix(&root);
        Ok(Self {
            root,
            prefix,
            budget: Default::default(),
            packs: RefCell::default(),
            directories: Directories::default(),
            tables: RefCell::default(),
            cancel,
        })
    }

    pub fn from_catalog(
        root: &Path,
        catalog: &crate::Catalog,
        cancel: Cancellation,
    ) -> io::Result<Self> {
        let mut loader = Self::cancellable(root, cancel)?;
        loader.directories = catalog.directories.clone();
        Ok(loader)
    }

    /// Auch die Sprachzuordnung nutzt die offenen Banken der laufenden Inventur.
    pub fn catalog_with_locales(
        &self,
    ) -> io::Result<(crate::Catalog, crate::original_locale::OriginalLocales)> {
        crate::catalog::build(self)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn prefix(&self) -> &'static str {
        self.prefix
    }

    pub(crate) fn bank_path(&self, bank: usize) -> Option<String> {
        (bank < 16).then(|| format!("{}Data/ResBank_{bank:04}.bpc", self.prefix))
    }

    /// Nur ein einzelner Treffer in der richtigen Ressourcenklasse ist eindeutig.
    pub fn resolve(&self, link: &Value, kind: u8) -> Option<Resource> {
        if link["kind"] != kind {
            return None;
        }
        let [target] = link["rows"].as_array()?.as_slice() else {
            return None;
        };
        let [bank, row] = target.as_array()?.as_slice() else {
            return None;
        };
        Some(Resource {
            path: self.bank_path(bank.as_u64()?.try_into().ok()?)?,
            row: row.as_u64()?.try_into().ok()?,
            resource_id: link_id(link["id"].as_str()?)?,
        })
    }

    /// Die Inventur und die gezielte Vorschau öffnen jede Bank pro Auftrag
    /// höchstens einmal. Die Position bleibt bis zum Ende des Auftrags stabil.
    pub(crate) fn open_bank(&self, banks: &mut Banks, relative: &str) -> io::Result<usize> {
        self.cancel.check()?;
        if let Some(i) = banks.iter().position(|(path, _)| path == relative) {
            return Ok(i);
        }
        let pack = Pack::open(
            &self.root,
            relative,
            self.directories.get(relative),
            self.budget.clone(),
            self.cancel.clone(),
        )?;
        let i = banks.len();
        banks.push((relative.to_owned(), pack));
        Ok(i)
    }

    pub(crate) fn archive(&self, relative: &str) -> io::Result<RefMut<'_, Pack>> {
        let mut banks = self
            .packs
            .try_borrow_mut()
            .map_err(|_| invalid("Archiv ist bereits in Benutzung."))?;
        let index = self.open_bank(&mut banks, relative)?;
        Ok(RefMut::map(banks, |banks| &mut banks[index].1))
    }

    pub fn read(&self, resource: &Resource, kind: u8, limit: usize) -> io::Result<Arc<[u8]>> {
        self.archive(&resource.path)?.read(resource, kind, limit)
    }

    pub fn colour_table(&self, source: &Resource) -> Option<Arc<ColourLut>> {
        self.cancel.check().ok()?;
        let mut tables = self.tables.borrow_mut();
        if let Some(table) = tables.get(source) {
            return Some(table.clone());
        }
        let lut = Arc::new(ColourLut::decode(&self.read(source, 0, 16508).ok()?).ok()?);
        if tables.len() < 512 {
            tables.insert(source.clone(), lut.clone());
        }
        Some(lut)
    }

    pub fn cubemap(&self, source: &Resource) -> io::Result<[Texture; 6]> {
        bpc_texture::decode_cubemap(&self.read(source, 0, 16 * 1024 * 1024)?)
    }

    pub fn text(&self, source: &Resource) -> io::Result<Vec<crate::bpc::TextRow>> {
        self.archive(&source.path)?.text(source)
    }

    pub fn image(&self, resource: &Resource) -> io::Result<Texture> {
        bpc_texture::preview(&self.read(resource, 0, 32 * 1024 * 1024)?)
    }
}
