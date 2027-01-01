//! Lesender Katalog für die lokale Originalinstallation.
pub mod bpc;
pub mod bpc_appearance;
pub mod bpc_assets;
pub mod bpc_clips;
pub mod bpc_crc;
mod bpc_material;
pub mod bpc_mesh;
pub mod bpc_motion;
mod bpc_skin;
pub mod bpc_texture;
pub mod bpc_tracks;
pub mod bpc_ui;
mod catalog;
pub use catalog::levels;
pub mod local;
pub mod original_locale;
pub mod quest_content;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io, path::Path};

pub const REFERENCE_BUILD: u32 = 36731;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(default, skip_serializing_if = "bpc_appearance::Appearances::is_empty")]
    pub appearances: bpc_appearance::Appearances,
    /// Laufzeitindex ohne Dateihandles oder dekodierte Nutzdaten.
    #[serde(skip)]
    pub symbols: levels::Symbols,
    #[serde(skip)]
    pub directories: bpc_assets::Directories,
    #[serde(skip)]
    pub models: bpc_assets::ModelIndex,
    pub build: Option<u32>,
    pub assets: Vec<Asset>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub key: String,
    pub name: String,
    pub kind: AssetKind,
    pub status: AssetStatus,
    pub source: Provenance,
    pub references: Vec<Reference>,
    pub data: Option<Value>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    File,
    Container,
    Quest,
    Entity,
    Resource,
    Model,
    Animation,
    StringTable,
    TextEntry,
    BpcTexture,
    UiLayout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    Inventoried,
    Metadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Original,
    LocalMedia,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub kind: SourceKind,
    /// Relativer Pfad mit Schrägstrichen, bezogen auf die ausgewählte Eingabewurzel.
    pub path: String,
    /// JSON Pointer nach RFC 6901; für Dateien ohne Datensatz leer (`None`).
    pub pointer: Option<String>,
    pub build: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reference {
    pub pointer: String,
    pub source: Provenance,
    pub target_kind: AssetKind,
    pub target_key: String,
    pub status: ReferenceStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<ReferenceEvidence>,
    /// Mehrdeutige Treffer sind begrenzt; mindestens zwei bleiben sichtbar.
    pub target_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceStatus {
    Resolved,
    Missing,
    Ambiguous,
}

/// Belegt die Zuordnungsregel des Inspektors, nicht die Auswahl des Originalclients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceEvidence {
    OriginalModel,
    OriginalIcon,
    ModelComponent,
    CreatureAttachment,
    CreatureBody,
    CreatureMount,
    CreatureType,
    ModelIconManifest,
    ModelIconMaskPair,
    ModelIconBase,
    ModelIconResourceId,
    UiTextureIdValueMatch,
    MeshTextureId,
    MeshTextureName,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    pub source: Provenance,
    pub message: String,
}

/// Inventarisiert die Installation oder ihr Client-Verzeichnis.
pub fn build_catalog(original: &Path) -> io::Result<Catalog> {
    Ok(bpc_assets::Loader::new(original)?.catalog_with_locales()?.0)
}
