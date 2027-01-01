//! Lesender BPC-v6-Parser. Layout gegen lokale Banken aus Build 36731 geprüft.
//! Nur dokumentierte Rohdaten und normale zlib-Streams; unbekannte Modi bleiben unlesbar.
use flate2::bufread::ZlibDecoder;
use serde::Serialize;
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    sync::Arc,
};

const MAGIC: u32 = 0xd4c54ef5;
const HEADER: u64 = 40;
const ROW: usize = 88;
const MAX_INDEX_ROWS: usize = 200_000;
const MAX_PAYLOAD: u32 = 32 * 1024 * 1024;
const MAX_TEXT_ROWS: usize = 100_000;
const MAX_UTF16_PER_TEXT: usize = 64 * 1024;
const MAX_TOTAL_UTF16: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Header {
    pub version: u16,
    pub group: u32,
    pub len: u64,
    pub index_offset: u64,
    pub index_size: u32,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Entry {
    pub row: usize,
    pub offset: u64,
    pub resource_id: u64,
    pub name_offset: i32,
    pub flags: u32,
    pub size: u32,
    pub compressed_size: u32,
    pub unpacked_size: u32,
}

impl Entry {
    pub fn kind(self) -> u8 {
        self.flags as u8
    }
    pub fn flags_known(self) -> bool {
        self.flags & !0x100ff == 0 || self.flags == 0x90000
    }
    pub fn compressed(self) -> bool {
        self.flags & 0x10000 != 0
    }
    pub fn stored_size(self) -> u32 {
        if self.compressed() {
            self.compressed_size
        } else {
            self.size
        }
    }

    pub fn decoded_size(self) -> u32 {
        if self.compressed() {
            self.unpacked_size
        } else {
            self.size
        }
    }
}

/// Nur das geprüfte Inhaltsverzeichnis bleibt zwischen zwei Vorschauen erhalten.
#[derive(Clone, Debug)]
pub struct Directory {
    file: std::fs::Metadata,
    header: Header,
    entries: Arc<[Entry]>,
}

pub struct Archive<R> {
    input: R,
    pub header: Header,
    pub entries: Arc<[Entry]>,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn unsupported(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

impl Archive<BufReader<File>> {
    pub(crate) fn directory(&self) -> io::Result<Directory> {
        Ok(Directory {
            file: self.input.get_ref().metadata()?,
            header: self.header,
            entries: self.entries.clone(),
        })
    }

    pub(crate) fn reopen(file: File, directory: Option<&Directory>) -> io::Result<Self> {
        if let Some(d) = directory
            && crate::local::same_file(&d.file, &file.metadata()?)
        {
            return Ok(Self {
                input: BufReader::new(file),
                header: d.header,
                entries: d.entries.clone(),
            });
        }
        Self::read(BufReader::new(file))
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        Self::read(BufReader::new(crate::local::open_file(path)?))
    }
}

impl<R: Read + Seek> Archive<R> {
    pub fn read(mut input: R) -> io::Result<Self> {
        let len = input.seek(SeekFrom::End(0))?;
        input.seek(SeekFrom::Start(0))?;
        let mut h = [0; HEADER as usize];
        input.read_exact(&mut h)?;
        if u32_at(&h, 0) != MAGIC
            || u16::from_le_bytes([h[4], h[5]]) != 6
            || u16::from_le_bytes([h[6], h[7]]) != 64
        {
            return Err(unsupported(
                "Kein unterstützter SkySaga-BPC-Kopf der Version 6",
            ));
        }
        let header = Header {
            version: 6,
            group: u32_at(&h, 12),
            len,
            index_offset: u64_at(&h, 24),
            index_size: u32_at(&h, 32),
        };
        let count = u32_at(&h, 36) as usize;
        if len != u64_at(&h, 16)
            || header.index_offset < HEADER
            || count > MAX_INDEX_ROWS
            || (count * ROW) as u64 > u64::from(header.index_size)
            || header
                .index_offset
                .checked_add(u64::from(header.index_size))
                .is_none_or(|end| end > len)
        {
            return Err(invalid("BPC-Index liegt außerhalb der bestätigten Grenzen"));
        }
        input.seek(SeekFrom::Start(header.index_offset))?;
        let mut entries = Vec::with_capacity(count);
        let mut row = [0; ROW];
        for i in 0..count {
            input.read_exact(&mut row)?;
            entries.push(Entry {
                row: i,
                offset: u64_at(&row, 0),
                resource_id: u64_at(&row, 24),
                name_offset: u32_at(&row, 32) as i32,
                size: u32_at(&row, 36),
                compressed_size: u32_at(&row, 40),
                unpacked_size: u32_at(&row, 44),
                flags: u32_at(&row, 68),
            });
        }
        Ok(Self {
            input,
            header,
            entries: entries.into(),
        })
    }

    fn checked_payload(&self, row: usize) -> io::Result<(Entry, u32, u32)> {
        let e = self
            .entries
            .get(row)
            .copied()
            .ok_or_else(|| invalid("BPC-Eintragsnummer fehlt"))?;
        if !e.flags_known() {
            return Err(unsupported(
                "Unbekannte BPC-Flags; Nutzdaten werden nicht gelesen",
            ));
        }
        let stored = e.stored_size();
        let decoded = e.decoded_size();
        if stored > MAX_PAYLOAD
            || decoded > MAX_PAYLOAD
            || e.offset < HEADER
            || e.offset.checked_add(u64::from(stored)).is_none_or(|end| {
                end > self.header.len
                    || (e.offset < self.header.index_offset + u64::from(self.header.index_size)
                        && end > self.header.index_offset)
            })
        {
            return Err(invalid("BPC-Nutzdaten außerhalb der erlaubten Grenzen"));
        }
        Ok((e, stored, decoded))
    }

    /// Begrenzte Kopfprobe für die Inventur. Kein Ersatz für die vollständige zlib-Prüfung.
    pub fn read_prefix(&mut self, row: usize, prefix: &mut [u8]) -> io::Result<()> {
        let (e, stored, decoded) = self.checked_payload(row)?;
        if prefix.len() > 512 || prefix.len() > decoded as usize {
            return Err(invalid("BPC-Kopf liegt außerhalb der erlaubten Grenzen"));
        }
        self.input.seek(SeekFrom::Start(e.offset))?;
        let mut input = (&mut self.input).take(u64::from(stored.min(4096)));
        if e.compressed() {
            let mut z = ZlibDecoder::new(BufReader::with_capacity(512, input));
            z.read_exact(prefix)?;
        } else {
            input.read_exact(prefix)?;
        }
        if e.flags == 0x90000 && prefix.len() >= 8 && prefix[..8] != e.resource_id.to_le_bytes() {
            return Err(invalid(
                "BPC-Texturkopf stimmt nicht mit der Ressourcen-ID überein",
            ));
        }
        Ok(())
    }

    pub fn read_payload(&mut self, row: usize) -> io::Result<Vec<u8>> {
        let (e, stored, decoded) = self.checked_payload(row)?;
        self.input.seek(SeekFrom::Start(e.offset))?;
        let mut payload = Vec::new();
        let mut input = (&mut self.input).take(u64::from(stored));
        if e.compressed() {
            let mut z = ZlibDecoder::new(BufReader::new(input));
            z.by_ref()
                .take(u64::from(decoded) + 1)
                .read_to_end(&mut payload)?;
            if z.total_in() != u64::from(stored) {
                return Err(invalid("zlib-Größe stimmt nicht mit dem Index überein"));
            }
        } else {
            input.read_to_end(&mut payload)?;
        }
        if payload.len() != decoded as usize {
            return Err(invalid("BPC-Nutzdaten haben nicht die erwartete Größe"));
        }
        if e.flags == 0x90000 && payload.get(..8) != Some(e.resource_id.to_le_bytes().as_slice()) {
            return Err(invalid(
                "BPC-Texturkopf stimmt nicht mit der Ressourcen-ID überein",
            ));
        }
        Ok(payload)
    }

    pub fn read_text(&mut self, row: usize) -> io::Result<Vec<TextRow>> {
        if self.entries.get(row).is_none_or(|e| e.kind() != 4) {
            return Err(invalid("Eintrag ist keine Sprachtabelle"));
        }
        parse_text(&self.read_payload(row)?)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TextRow {
    pub row: usize,
    pub id: u32,
    pub text: String,
}

pub fn parse_text(blob: &[u8]) -> io::Result<Vec<TextRow>> {
    if blob.len() < 53 {
        return Err(invalid("Sprachtabellenkopf ist unvollständig"));
    }
    if blob[52] != 0 {
        return Err(unsupported("Unbekannte StringTable-Flags"));
    }
    let index = u32_at(blob, 24) as usize;
    let count = u32_at(blob, 48) as usize;
    if index < 53
        || count > MAX_TEXT_ROWS
        || index
            .checked_add(count * 40)
            .is_none_or(|end| end > blob.len())
    {
        return Err(invalid(
            "Sprachtabellenindex außerhalb der erlaubten Grenzen",
        ));
    }
    let mut rows = Vec::with_capacity(count);
    let mut total: usize = 0;
    for row in 0..count {
        let at = index + row * 40;
        let start = u32_at(blob, at + 8) as usize;
        let len = u32_at(blob, at + 32) as usize;
        total = total.saturating_add(len);
        if len > MAX_UTF16_PER_TEXT
            || total > MAX_TOTAL_UTF16
            || start
                .checked_add(len * 2)
                .is_none_or(|end| end > blob.len())
        {
            return Err(invalid("UTF-16-Text außerhalb der erlaubten Grenzen"));
        }
        let units = blob[start..start + len * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect::<Vec<_>>();
        let text = String::from_utf16(&units)
            .map_err(|_| invalid("Ungültiger UTF-16-Text in Sprachtabelle"))?;
        rows.push(TextRow {
            row,
            id: u32_at(blob, at + 36),
            text: text.trim_end_matches(char::from(0)).to_owned(),
        });
    }
    Ok(rows)
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}
fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(data[at..at + 8].try_into().unwrap())
}
