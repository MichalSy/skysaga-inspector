//! Lesende Zugriffe auf freigegebene Quellen. Die Pfadprüfung unterbindet
//! Verweise und prüft die Dateidentität vor und nach dem Öffnen. Die portablen
//! Prüfungen können konkurrierende Manipulationen am Dateisystem nicht ausschließen.
use std::{
    fs::{File, Metadata},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

pub fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

fn invalid_path() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Ungültiger Dateipfad oder Link in der Quelle",
    )
}

fn oversized() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Datei überschreitet das Größenlimit",
    )
}

fn source_path(path: &Path) -> io::Result<PathBuf> {
    let path = path.canonicalize()?;
    if path
        .iter()
        .any(|name| name.eq_ignore_ascii_case("ref-projects"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Referenzprojekte sind keine Datenquelle.",
        ));
    }
    Ok(path)
}

pub fn root(path: &Path) -> io::Result<PathBuf> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || is_link(&meta) {
        return Err(invalid_path());
    }
    source_path(path)
}

pub(crate) fn same_file(a: &Metadata, b: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if a.dev() != b.dev()
            || a.ino() != b.ino()
            || a.ctime() != b.ctime()
            || a.ctime_nsec() != b.ctime_nsec()
        {
            return false;
        }
    }
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

fn regular(path: &Path) -> io::Result<Metadata> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || is_link(&meta) {
        return Err(invalid_path());
    }
    Ok(meta)
}

fn within(root: &Path, relative: &Path) -> io::Result<PathBuf> {
    let mut parts = relative.components().peekable();
    if parts.peek().is_none() || !parts.clone().all(|p| {
        matches!(p, Component::Normal(name) if !cfg!(windows) || !name.to_string_lossy().contains(':'))
    }) {
        return Err(invalid_path());
    }
    let mut path = root.to_owned();
    for part in parts {
        let meta = path.symlink_metadata()?;
        if !meta.is_dir() || is_link(&meta) {
            return Err(invalid_path());
        }
        path.push(part);
    }
    Ok(path)
}

fn checked(path: &Path, limit: u64) -> io::Result<File> {
    let before = regular(path)?;
    source_path(path)?;
    if before.len() > limit {
        return Err(oversized());
    }
    let file = File::open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file()
        || is_link(&opened)
        || !same_file(&before, &opened)
        || !same_file(&regular(path)?, &opened)
    {
        return Err(invalid_path());
    }
    Ok(file)
}

/// Nur für eine vom Nutzer direkt ausgewählte Datei.
pub(crate) fn open_file(path: &Path) -> io::Result<File> {
    checked(path, u64::MAX)
}

/// Pfade aus Katalogen und Archiven sind immer relativ zur geprüften Wurzel.
pub(crate) fn open_at(root: &Path, relative: &Path, limit: u64) -> io::Result<File> {
    let path = within(root, relative)?;
    let file = checked(&path, limit)?;
    if within(root, relative)? != path || !path.canonicalize()?.starts_with(root) {
        return Err(invalid_path());
    }
    Ok(file)
}

fn read(
    file: File,
    limit: u64,
    header: usize,
    accepts: impl FnOnce(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    let mut input = file.take(limit.saturating_add(1));
    let mut bytes = Vec::new();
    if header > 0 {
        (&mut input).take(header as u64).read_to_end(&mut bytes)?;
        if !accepts(&bytes) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Unerwarteter Dateikopf",
            ));
        }
    }
    input.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(oversized());
    }
    Ok(bytes)
}

pub(crate) fn read_limited(root: &Path, relative: &str, limit: u64) -> io::Result<Vec<u8>> {
    read(open_at(root, Path::new(relative), limit)?, limit, 0, |_| {
        true
    })
}

pub(crate) fn read_selected(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    read(checked(path, limit)?, limit, 0, |_| true)
}

pub const MAX_MEDIA_BYTES: u64 = 16 * 1024 * 1024;

/// Nur passende Medien werden nach dem kurzen Kopftest ganz gelesen.
pub fn read_media(
    root_dir: &Path,
    relative: &Path,
    accepts: impl FnOnce(&[u8]) -> bool,
) -> io::Result<Vec<u8>> {
    let file = open_at(&root(root_dir)?, relative, MAX_MEDIA_BYTES)?;
    read(file, MAX_MEDIA_BYTES, 16, accepts)
}

pub(crate) fn without_bom(data: &[u8]) -> &[u8] {
    data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data)
}

pub(crate) fn client_prefix(root: &Path) -> &'static str {
    if root.join("Client").symlink_metadata().is_ok() {
        "Client/"
    } else {
        ""
    }
}

pub(crate) fn build_number(root: &Path, version: &str) -> io::Result<Option<u32>> {
    let bytes = read_limited(root, version, 4096)?;
    Ok(std::str::from_utf8(without_bom(&bytes))
        .ok()
        .and_then(|v| v.lines().next())
        .and_then(|v| v.trim().parse().ok()))
}
