//! Read-only previews for loose images and validated BPC textures.
//! Path checks are for user-selected local directories, not a sandbox for directories
//! a hostile process can mutate concurrently. Portable std path checks and open are not atomic.

use eframe::egui;
use image::{ImageFormat, ImageReader, Limits};
use skysaga_inspector::local;
use std::{
    error::Error,
    fmt,
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_DIMENSION: u32 = 2048;
const MAX_DECODE_ALLOC: u64 = 64 * 1024 * 1024;

pub struct Preview {
    pub relative_path: PathBuf,
    pub image: Arc<egui::ColorImage>,
}

#[derive(Debug)]
pub enum PreviewError {
    UnsupportedFormat,
    InvalidPath,
    TooLarge,
    InvalidImage,
    AmbiguousMatch,
    CollectionLimit,
    Io(io::Error),
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedFormat => f.write_str("Nur PNG, JPEG und WebP werden unterstützt."),
            Self::InvalidPath => {
                f.write_str("Keine reguläre Datei innerhalb der gewählten Quelle.")
            }
            Self::TooLarge => write!(
                f,
                "Bild überschreitet das Vorschau-Limit (16 MiB, {MAX_DIMENSION} Pixel je Kante)."
            ),
            Self::InvalidImage => {
                f.write_str("Bild ist ungültig oder passt nicht zur Dateiendung.")
            }
            Self::AmbiguousMatch => f.write_str("Mehrere exakte Treffer in der Bildsammlung."),
            Self::CollectionLimit => f.write_str("Die Bildsammlung überschreitet 4096 Einträge."),
            Self::Io(error) => write!(f, "Bildquelle konnte nicht gelesen werden: {error}"),
        }
    }
}

impl Error for PreviewError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for PreviewError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Prüft ausschließlich die Endung des Dateinamens.
pub fn is_image_path(path: &Path) -> bool {
    format_from_extension(path).is_some()
}

impl Preview {
    pub fn load_original_texture(
        loader: &skysaga_inspector::bpc_assets::Loader,
        source: &skysaga_inspector::bpc_assets::Resource,
    ) -> Result<Self, PreviewError> {
        let texture = loader.image(source)?;
        Ok(Self {
            relative_path: PathBuf::from(&source.path),
            image: egui::ColorImage::from_rgba_unmultiplied(
                [texture.width as usize, texture.height as usize],
                &texture.rgba,
            )
            .into(),
        })
    }

    /// Loads a loose local image from a path relative to the selected directory.
    pub fn load_local(root: &Path, relative: &Path) -> Result<Self, PreviewError> {
        let format = format_from_extension(relative).ok_or(PreviewError::UnsupportedFormat)?;
        let bytes = local::read_media(root, relative, |header| {
            image::guess_format(header).ok() == Some(format)
        })
        .map_err(|e| match e.kind() {
            io::ErrorKind::InvalidInput => PreviewError::InvalidPath,
            io::ErrorKind::InvalidData => PreviewError::TooLarge,
            io::ErrorKind::Unsupported => PreviewError::InvalidImage,
            _ => PreviewError::Io(e),
        })?;
        Ok(Self {
            relative_path: relative.to_owned(),
            image: decode(&bytes, format)?.into(),
        })
    }

    pub fn load_texture(&self, ctx: &egui::Context) -> egui::TextureHandle {
        ctx.load_texture(
            format!("Bildvorschau · {}", self.relative_path.display()),
            egui::ImageData::Color(self.image.clone()),
            egui::TextureOptions::LINEAR,
        )
    }
}

fn format_from_extension(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::WebP),
        _ => None,
    }
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<egui::ColorImage, PreviewError> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| match error {
        image::ImageError::Limits(_) => PreviewError::TooLarge,
        _ => PreviewError::InvalidImage,
    })?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(PreviewError::TooLarge);
    }
    let rgba = image.into_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        rgba.as_raw(),
    ))
}
