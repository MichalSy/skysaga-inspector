//! Alle Leser eines Auftrags teilen sich geprüfte Fundstellen und ein
//! Speicherbudget. Kein globaler Cache und keine offenen Banken im Katalog.
use super::{Cancellation, Resource, invalid};
use crate::{
    bpc::{Archive, Entry, TextRow},
    bpc_mesh::VertexHeader,
    bpc_texture::{self, Layout, TextureMetadata},
};
use std::{
    cell::Cell,
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek},
    path::Path,
    rc::Rc,
    sync::Arc,
};

const MANIFEST_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Budget(Rc<Cell<usize>>);

impl Default for Budget {
    fn default() -> Self {
        Self(Rc::new(Cell::new(32 * 1024 * 1024)))
    }
}

impl Budget {
    fn reserve(&self, len: usize) -> bool {
        // Auch sehr kleine Zeilen kosten einen Schlüssel und einen Verweis.
        let Some(left) = self.0.get().checked_sub(len + 96) else {
            return false;
        };
        self.0.set(left);
        true
    }
}

pub(crate) struct Pack<R = BufReader<File>> {
    archive: Archive<R>,
    cancel: Cancellation,
    budget: Budget,
    data: HashMap<usize, Arc<[u8]>>,
    vertices: HashMap<usize, Option<VertexHeader>>,
}

impl Pack {
    pub(crate) fn directory(&self) -> io::Result<crate::bpc::Directory> {
        self.archive.directory()
    }

    pub(super) fn open(
        root: &Path,
        path: &str,
        directory: Option<&crate::bpc::Directory>,
        budget: Budget,
        cancel: Cancellation,
    ) -> io::Result<Self> {
        cancel.check()?;
        let file = crate::local::open_at(root, Path::new(path), u64::MAX)?;
        Ok(Self::new(Archive::reopen(file, directory)?, budget, cancel))
    }
}

impl<R: Read + Seek> Pack<R> {
    pub(super) fn new(archive: Archive<R>, budget: Budget, cancel: Cancellation) -> Self {
        Self {
            archive,
            budget,
            cancel,
            data: HashMap::new(),
            vertices: HashMap::new(),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.archive.entries
    }

    fn entry(&self, row: usize, kind: u8, limit: usize) -> io::Result<Entry> {
        self.cancel.check()?;
        let e = self
            .entries()
            .get(row)
            .copied()
            .filter(|e| e.flags_known() && e.kind() == kind)
            .ok_or_else(|| invalid("Ungültige BPC-Zeile oder falscher Typ."))?;
        if e.decoded_size() as usize > limit {
            return Err(invalid("BPC-Eintrag überschreitet das Leselimit."));
        }
        Ok(e)
    }

    fn verify(&self, row: usize, bytes: &[u8]) -> io::Result<()> {
        self.cancel.check()?;
        let e = self.entries()[row];
        // Bei Typ 36 sind ID und Größe nur im Index belegt. Beide
        // Kopfwerte sind in allen 30.275 Varianten von Build 36731 null.
        let (id, size) = match e.kind() {
            0 | 1 | 16 | 23 | 29 | 30 => (e.resource_id, e.decoded_size()),
            36 => (0, 0),
            _ => return Ok(()),
        };
        if !bytes.starts_with(&id.to_le_bytes())
            || bytes.get(17) != Some(&e.kind())
            || bytes.get(20..24) != Some(&size.to_le_bytes()[..])
        {
            return Err(invalid(
                "BPC-Kopf passt nicht zu Typ, ID oder Größe des Eintrags.",
            ));
        }
        Ok(())
    }

    /// Sektoren, UI-Dokumente und Actors der Inventur werden einmal verarbeitet.
    pub fn read_once(&mut self, row: usize, kind: u8, limit: usize) -> io::Result<Vec<u8>> {
        self.entry(row, kind, limit)?;
        let bytes = self.archive.read_payload(row)?;
        self.verify(row, &bytes)?;
        Ok(bytes)
    }

    /// Bei einer geteilten Ressource gelten auch beim zweiten Zugriff die
    /// Obergrenze des Aufrufers und die Prüfung von Typ und Ressourcen-ID.
    pub fn shared(&mut self, row: usize, kind: u8, limit: usize) -> io::Result<Arc<[u8]>> {
        if let Some(bytes) = self.data.get(&row) {
            self.entry(row, kind, limit)?;
            return Ok(bytes.clone());
        }
        let bytes: Arc<[u8]> = self.read_once(row, kind, limit)?.into();
        if (kind == 42 || bytes.len() <= 512 * 1024) && self.budget.reserve(bytes.len()) {
            self.data.insert(row, bytes.clone());
        }
        Ok(bytes)
    }

    fn check_id(&self, source: &Resource) -> io::Result<()> {
        if self.entries().get(source.row).map(|e| e.resource_id) != Some(source.resource_id) {
            return Err(invalid("BPC-Eintrag passt nicht zum Katalog."));
        }
        Ok(())
    }

    pub fn read(&mut self, source: &Resource, kind: u8, limit: usize) -> io::Result<Arc<[u8]>> {
        self.check_id(source)?;
        self.shared(source.row, kind, limit)
    }

    pub fn text(&mut self, source: &Resource) -> io::Result<Vec<TextRow>> {
        self.check_id(source)?;
        self.entry(source.row, 4, 32 * 1024 * 1024)?;
        self.archive.read_text(source.row)
    }

    pub fn manifest(&mut self) -> Option<Arc<[u8]>> {
        let mut rows = self
            .entries()
            .iter()
            .filter(|e| e.kind() == 42 && e.flags_known());
        let row = rows.next()?.row;
        if rows.next().is_some() {
            return None;
        }
        self.shared(row, 42, MANIFEST_LIMIT).ok()
    }

    fn header<const N: usize>(&mut self, row: usize, kind: u8) -> Option<([u8; N], u32)> {
        let e = self.entry(row, kind, usize::MAX).ok()?;
        let mut header = [0; N];
        self.archive.read_prefix(row, &mut header).ok()?;
        self.verify(row, &header).ok()?;
        Some((header, e.decoded_size()))
    }

    pub fn texture_header(&mut self, row: usize) -> Option<(TextureMetadata, Layout)> {
        let (header, size) = self.header::<124>(row, 0)?;
        let layout = bpc_texture::layout(&header, size).ok()?;
        Some((bpc_texture::metadata(&header).ok()?, layout))
    }

    pub fn vertex_header(&mut self, row: usize) -> Option<VertexHeader> {
        self.cancel.check().ok()?;
        if let Some(data) = self.vertices.get(&row) {
            return *data;
        }
        let result = self
            .header::<136>(row, 29)
            .and_then(|(head, size)| VertexHeader::parse(&head, size as usize));
        if self.budget.reserve(std::mem::size_of::<VertexHeader>()) {
            self.vertices.insert(row, result);
        }
        result
    }
}
