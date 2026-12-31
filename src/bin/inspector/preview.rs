//! Read-only previews for loose images and validated BPC textures.
//! Path checks are for user-selected local directories, not a sandbox for directories
//! a hostile process can mutate concurrently. Portable std path checks and open are not atomic.

use eframe::egui;
use image::{ImageFormat, ImageReader, Limits};
use std::{
    error::Error,
    fmt,
    fs::{self, File, Metadata},
    io::{self, Cursor, Read},
    path::{Component, Path, PathBuf},
};

const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DIMENSION: u32 = 2048;
const MAX_DECODE_ALLOC: u64 = 64 * 1024 * 1024;
const MAX_COLLECTION_ENTRIES: usize = 4096;
const MAGIC_BYTES: usize = 16;

pub struct Preview {
    pub relative_path: PathBuf,
    pub image: egui::ColorImage,
}

#[derive(Debug)]
pub enum PreviewError {
    UnsupportedFormat,
    InvalidPath,
    TooLarge,
    InvalidImage,
    NoMatch,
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
            Self::NoMatch => f.write_str("Kein exakter Treffer in der Bildsammlung."),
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

/// Tests only the filename extension, not the filesystem or the data.
pub fn is_image_path(path: &Path) -> bool {
    format_from_extension(path).is_some()
}

impl Preview {
    pub fn load_original_texture(
        root: &Path,
        relative: &Path,
        row: usize,
        resource_id: u64,
    ) -> Result<Self, PreviewError> {
        let (path, _) = checked_file(&canonical_root(root)?, relative)?;
        let mut archive = skysaga_inspector::bpc::Archive::open(&path)?;
        if archive
            .entries
            .get(row)
            .is_none_or(|entry| entry.kind() != 0 || entry.resource_id != resource_id)
        {
            return Err(PreviewError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                "Texturindex geändert; Katalog neu laden",
            )));
        }
        let texture = skysaga_inspector::bpc_texture::decode(&archive.read_payload(row)?)?;
        Ok(Self {
            relative_path: relative.to_owned(),
            image: egui::ColorImage::from_rgba_unmultiplied(
                [texture.width as usize, texture.height as usize],
                &texture.rgba,
            ),
        })
    }

    /// Loads a loose local image from a path relative to the selected directory.
    pub fn load_local(root: &Path, relative: &Path) -> Result<Self, PreviewError> {
        if !is_image_path(relative) {
            return Err(PreviewError::UnsupportedFormat);
        }
        Self::load_in(&canonical_root(root)?, relative)
    }

    /// A flat, explicitly allowed collection. Matches the filename or stem exactly
    /// (case-sensitive); ambiguous matches are not loaded.
    pub fn load_collection(root: &Path, key: &str, name: &str) -> Result<Self, PreviewError> {
        let root = canonical_root(root)?;
        let mut matched = None;
        for (index, entry) in fs::read_dir(&root)?.enumerate() {
            if index >= MAX_COLLECTION_ENTRIES {
                return Err(PreviewError::CollectionLimit);
            }
            let entry = entry?;
            let filename = entry.file_name();
            let relative = Path::new(&filename);
            if !is_image_path(relative)
                || ![key, name].into_iter().any(|candidate| {
                    !candidate.is_empty()
                        && (relative.file_name().and_then(|s| s.to_str()) == Some(candidate)
                            || relative.file_stem().and_then(|s| s.to_str()) == Some(candidate))
                })
            {
                continue;
            }
            let meta = fs::symlink_metadata(entry.path())?;
            if !meta.is_file() || is_link_or_reparse(&meta) {
                continue;
            }
            if matched.replace(PathBuf::from(filename)).is_some() {
                return Err(PreviewError::AmbiguousMatch);
            }
        }
        Self::load_in(&root, &matched.ok_or(PreviewError::NoMatch)?)
    }

    pub fn load_texture(self, ctx: &egui::Context) -> egui::TextureHandle {
        ctx.load_texture(
            format!("Bildvorschau: {}", self.relative_path.display()),
            self.image,
            egui::TextureOptions::LINEAR,
        )
    }

    fn load_in(root: &Path, relative: &Path) -> Result<Self, PreviewError> {
        let format = format_from_extension(relative).ok_or(PreviewError::UnsupportedFormat)?;
        let (path, before) = checked_file(root, relative)?;
        if before.len() > MAX_FILE_BYTES {
            return Err(PreviewError::TooLarge);
        }
        let file = File::open(&path)?;
        let open_meta = file.metadata()?;
        let (after_path, after) = checked_file(root, relative)?;
        if !open_meta.is_file()
            || is_link_or_reparse(&open_meta)
            || after_path != path
            || !same_file(&before, &open_meta)
            || !same_file(&after, &open_meta)
        {
            return Err(PreviewError::InvalidPath);
        }
        if open_meta.len() > MAX_FILE_BYTES {
            return Err(PreviewError::TooLarge);
        }

        // Reject mismatched content before reading the remaining bytes.
        let mut reader = file.take(MAX_FILE_BYTES + 1);
        let mut bytes = Vec::new();
        (&mut reader)
            .take(MAGIC_BYTES as u64)
            .read_to_end(&mut bytes)?;
        if image::guess_format(&bytes).ok() != Some(format) {
            return Err(PreviewError::InvalidImage);
        }
        reader.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(PreviewError::TooLarge);
        }

        Ok(Self {
            relative_path: relative.to_owned(),
            image: decode(&bytes, format)?,
        })
    }
}

pub(super) fn canonical_root(root: &Path) -> Result<PathBuf, PreviewError> {
    let root = root.canonicalize()?;
    let meta = fs::symlink_metadata(&root)?;
    if !meta.is_dir() || is_link_or_reparse(&meta) {
        return Err(PreviewError::InvalidPath);
    }
    Ok(root)
}

pub(super) fn checked_file(
    root: &Path,
    relative: &Path,
) -> Result<(PathBuf, Metadata), PreviewError> {
    let mut parts = relative.components().peekable();
    if parts.peek().is_none() {
        return Err(PreviewError::InvalidPath);
    }
    // Reject invalid components before consulting any candidate metadata.
    if !parts.clone().all(|part| match part {
        Component::Normal(name) => !cfg!(windows) || !name.to_string_lossy().contains(':'),
        _ => false,
    }) {
        return Err(PreviewError::InvalidPath);
    }
    let root_meta = fs::symlink_metadata(root)?;
    if !root_meta.is_dir() || is_link_or_reparse(&root_meta) {
        return Err(PreviewError::InvalidPath);
    }
    let mut path = root.to_owned();
    while let Some(part) = parts.next() {
        path.push(part.as_os_str());
        let meta = fs::symlink_metadata(&path)?;
        if is_link_or_reparse(&meta) {
            return Err(PreviewError::InvalidPath);
        }
        if parts.peek().is_none() {
            if !meta.is_file() {
                return Err(PreviewError::InvalidPath);
            }
            let canonical = path.canonicalize()?;
            if !canonical.starts_with(root) || canonical == root {
                return Err(PreviewError::InvalidPath);
            }
            return Ok((canonical, meta));
        }
        if !meta.is_dir() {
            return Err(PreviewError::InvalidPath);
        }
    }
    Err(PreviewError::InvalidPath)
}

pub(super) fn is_link_or_reparse(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

pub(super) fn same_file(left: &Metadata, right: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        left.dev() == right.dev() && left.ino() == right.ino()
    }
    #[cfg(not(unix))]
    {
        // Compare portable metadata conservatively where file identity is unavailable.
        left.len() == right.len() && left.modified().ok() == right.modified().ok()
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgb, RgbImage};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let dir = std::env::temp_dir().join(format!(
                "skysaga-image-preview-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn png(&self, name: &str, width: u32, height: u32) {
            fs::write(self.0.join(name), encoded(ImageFormat::Png, width, height)).unwrap();
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn encoded(format: ImageFormat, width: u32, height: u32) -> Vec<u8> {
        let mut data = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([220, 30, 10])))
            .write_to(&mut data, format)
            .unwrap();
        data.into_inner()
    }

    #[test]
    fn reads_pixels_from_supported_standalone_files() {
        let root = TestDir::new();
        fs::create_dir(root.0.join("nested")).unwrap();
        for (name, format) in [
            ("nested/tile.PnG", ImageFormat::Png),
            ("nested/tile.JPEG", ImageFormat::Jpeg),
            ("nested/tile.webp", ImageFormat::WebP),
        ] {
            fs::write(root.0.join(name), encoded(format, 2, 3)).unwrap();
            let preview = Preview::load_local(&root.0, Path::new(name)).unwrap();
            assert_eq!(preview.relative_path, Path::new(name));
            assert_eq!(preview.image.size, [2, 3]);
            assert!((217..=223).contains(&preview.image.pixels[0].r()));
        }
    }

    #[test]
    fn rejects_bad_paths_and_contents() {
        let root = TestDir::new();
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("../outside.png")),
            Err(PreviewError::InvalidPath)
        ));
        assert!(matches!(
            Preview::load_local(&root.0, &root.0.join("absolute.png")),
            Err(PreviewError::InvalidPath)
        ));
        fs::create_dir(root.0.join("directory.png")).unwrap();
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("directory.png")),
            Err(PreviewError::InvalidPath)
        ));
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("archive.bpc")),
            Err(PreviewError::UnsupportedFormat)
        ));
        fs::write(root.0.join("bad.png"), b"Not an image").unwrap();
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("bad.png")),
            Err(PreviewError::InvalidImage)
        ));
        root.png("mislabeled.jpg", 1, 1);
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("mislabeled.jpg")),
            Err(PreviewError::InvalidImage)
        ));
    }

    #[test]
    fn bounds_file_size_and_decoded_dimensions() {
        let root = TestDir::new();
        File::create(root.0.join("large.png"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(matches!(
            Preview::load_local(&root.0, Path::new("large.png")),
            Err(PreviewError::TooLarge)
        ));
        for (name, format) in [
            ("wide.png", ImageFormat::Png),
            ("wide.jpg", ImageFormat::Jpeg),
            ("wide.webp", ImageFormat::WebP),
        ] {
            fs::write(root.0.join(name), encoded(format, MAX_DIMENSION + 1, 1)).unwrap();
            assert!(
                matches!(
                    Preview::load_local(&root.0, Path::new(name)),
                    Err(PreviewError::TooLarge)
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn collection_requires_one_exact_match() {
        let root = TestDir::new();
        root.png("tile.png", 2, 3);
        let image = Preview::load_collection(&root.0, "tile", "Other").unwrap();
        assert_eq!(image.relative_path, Path::new("tile.png"));
        for key in ["Tile", "tilex", "../tile", "part/tile.png"] {
            assert!(matches!(
                Preview::load_collection(&root.0, key, ""),
                Err(PreviewError::NoMatch)
            ));
        }
        assert!(Preview::load_collection(&root.0, "", "tile.png").is_ok());
        fs::write(root.0.join("tile.jpg"), encoded(ImageFormat::Jpeg, 2, 3)).unwrap();
        assert!(matches!(
            Preview::load_collection(&root.0, "tile", ""),
            Err(PreviewError::AmbiguousMatch)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_including_parent_directories() {
        use std::os::unix::fs::symlink;
        let root = TestDir::new();
        let outside = TestDir::new();
        outside.png("valid.png", 2, 3);
        symlink(outside.0.join("valid.png"), root.0.join("alias.png")).unwrap();
        symlink(&outside.0, root.0.join("alias-dir")).unwrap();
        for name in ["alias.png", "alias-dir/valid.png"] {
            assert!(matches!(
                Preview::load_local(&root.0, Path::new(name)),
                Err(PreviewError::InvalidPath)
            ));
        }
        assert!(matches!(
            Preview::load_collection(&root.0, "alias", ""),
            Err(PreviewError::NoMatch)
        ));
    }
}
