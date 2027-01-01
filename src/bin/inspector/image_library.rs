use super::preview::{self, Preview};
use super::{Library, Picture, PictureOrigin, audio};
use eframe::egui;
use skysaga_inspector::{
    Asset, AssetKind, AssetStatus, Catalog, Diagnostic, Provenance, SourceKind,
};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Icons,
    Graphics,
    Other,
}
impl Filter {
    pub const ALL: [Self; 4] = [Self::All, Self::Icons, Self::Graphics, Self::Other];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Alle",
            Self::Icons => "Icons",
            Self::Graphics => "2D & UI",
            Self::Other => "Weitere",
        }
    }
    pub fn matches(self, asset: &Asset) -> bool {
        match self {
            Self::All => true,
            Self::Icons => class(asset) == Class::Icon,
            Self::Graphics => {
                class(asset) == Class::Graphic
                    || asset
                        .data
                        .as_ref()
                        .and_then(|data| {
                            data.get("ui_layouts").and_then(serde_json::Value::as_array)
                        })
                        .is_some_and(|list| !list.is_empty())
            }
            Self::Other => class(asset) == Class::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Icon,
    Graphic,
    Other,
}
fn class(asset: &Asset) -> Class {
    if asset.kind == AssetKind::File {
        return Class::Graphic;
    }
    let Some(name) = asset
        .data
        .as_ref()
        .and_then(|v| v.get("name"))
        .and_then(serde_json::Value::as_str)
    else {
        return Class::Other;
    };
    let lower = name.to_ascii_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if words
        .last()
        .is_some_and(|w| matches!(*w, "mask" | "em" | "normal" | "spec" | "bump"))
    {
        return Class::Other;
    }
    if words
        .iter()
        .any(|w| matches!(*w, "icon" | "icons" | "perkicon"))
    {
        return Class::Icon;
    }
    if words.iter().any(|w| {
        matches!(
            *w,
            "ui" | "hud" | "atlas" | "sprite" | "splash" | "loading" | "loadingconcept" | "logo"
        )
    }) {
        return Class::Graphic;
    }
    Class::Other
}

#[derive(Default)]
pub(super) struct Collection {
    names: HashMap<String, Option<usize>>,
    limited: bool,
}

impl Collection {
    pub fn scan(catalog: &mut Catalog, root: &Path) -> Self {
        let mut result = Self::default();
        let source = |path: String| Provenance {
            kind: SourceKind::LocalMedia,
            path,
            pointer: None,
            build: None,
        };
        let add_error = |catalog: &mut Catalog, message: String| {
            catalog.diagnostics.push(Diagnostic {
                source: source(".".into()),
                message,
            })
        };
        let entries = match skysaga_inspector::local::root(root).and_then(std::fs::read_dir) {
            Ok(entries) => entries,
            Err(err) => {
                add_error(catalog, err.to_string());
                return result;
            }
        };
        let mut assets = Vec::new();
        for (i, entry) in entries.take(4097).enumerate() {
            if i == 4096 {
                result.limited = true;
                add_error(
                    catalog,
                    "Eigener Medienordner: nur die ersten 4096 Einträge wurden geprüft.".into(),
                );
                break;
            }
            let Ok(entry) = entry else { continue };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let relative = Path::new(&name);
            if !preview::is_image_path(relative) && !audio::is_wav_path(relative) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if !meta.is_file() || skysaga_inspector::local::is_link(&meta) {
                continue;
            }
            assets.push(Asset {
                id: format!("local-media:{name}"),
                name: name.clone(),
                key: name.clone(),
                kind: AssetKind::File,
                status: AssetStatus::Inventoried,
                source: source(name),
                references: Vec::new(),
                data: None,
                size_bytes: Some(meta.len()),
            });
        }
        assets.sort_by(|a, b| a.name.cmp(&b.name));
        for asset in assets {
            if preview::is_image_path(Path::new(&asset.name)) {
                let i = catalog.assets.len();
                result.record(&asset.name, i);
                if let Some(stem) = Path::new(&asset.name).file_stem().and_then(|s| s.to_str()) {
                    result.record(stem, i);
                }
            }
            catalog.assets.push(asset);
        }
        result
    }

    fn record(&mut self, name: &str, index: usize) {
        self.names
            .entry(name.to_owned())
            .and_modify(|v| {
                if *v != Some(index) {
                    *v = None;
                }
            })
            .or_insert(Some(index));
    }

    /// Ein Bild mit passendem Dateinamen oder Stamm. Bei einer abgeschnittenen
    /// Sammlung oder widersprüchlichen Treffern ist keine Zuordnung belegt.
    pub fn find(&self, key: &str, name: &str) -> Result<Option<usize>, preview::PreviewError> {
        use preview::PreviewError;
        if self.limited {
            return Err(PreviewError::CollectionLimit);
        }
        let mut found = None;
        for key in [key, name] {
            let Some(&v) = self.names.get(key) else {
                continue;
            };
            let idx = v.ok_or(PreviewError::AmbiguousMatch)?;
            if found.is_some_and(|other| other != idx) {
                return Err(PreviewError::AmbiguousMatch);
            }
            found = Some(idx);
        }
        Ok(found)
    }
}

const THUMB_WORKERS: usize = super::load_job::WORKERS - 1;
const CACHE: usize = 96;
const FULL_BYTES: usize = 16 * 1024 * 1024;
const THUMB_SIZE: usize = 72;
type Job = super::load_job::LoadJob<Preview>;

struct Cached {
    index: usize,
    thumb: Option<egui::TextureHandle>,
    full: Option<Preview>,
}

#[derive(Default)]
pub(super) struct Images {
    ready: VecDeque<Cached>,
    jobs: Vec<(usize, Job)>,
    wanted: Option<(usize, PictureOrigin)>,
}

impl Images {
    pub fn pending(&self) -> bool {
        self.wanted.is_some()
    }

    pub fn dismiss(&mut self) {
        self.wanted = None;
    }

    pub fn leave(&mut self) {
        self.wanted = None;
        self.jobs.clear();
        for entry in &mut self.ready {
            entry.full = None;
        }
    }

    fn start(&mut self, ctx: &egui::Context, library: &Library, idx: usize) -> Result<(), String> {
        if self.jobs.iter().any(|(i, _)| *i == idx) {
            return Ok(());
        }
        let asset = &library.index.catalog.assets[idx];
        let root = library
            .paths
            .media_root(asset.source.kind)
            .ok_or("Bildquelle fehlt.")?
            .to_owned();
        let path = asset.source.path.clone();
        let source = skysaga_inspector::bpc_assets::Resource::from_texture(asset);
        if source.is_none()
            && !(asset.kind == AssetKind::File && preview::is_image_path(Path::new(&path)))
        {
            return Err("Bildverweis ist ungültig.".into());
        }
        // Die aktuelle Auswahl darf eine ältere Miniatur verdrängen.
        if self.jobs.len() >= super::load_job::WORKERS {
            self.jobs.remove(0);
        }
        let index = library.index.clone();
        let job = Job::start(ctx, move |cancel| {
            match source {
                Some(source) => Preview::load_original_texture(&index.loader(cancel)?, &source),
                None => Preview::load_local(&root, Path::new(&path)),
            }
            .map_err(|e| e.to_string())
        });
        self.jobs.push((idx, job));
        Ok(())
    }

    fn picture(ctx: &egui::Context, image: &Preview, origin: PictureOrigin) -> Picture {
        Picture {
            file: image.relative_path.to_string_lossy().into_owned(),
            alpha: image.image.pixels.iter().any(|p| p.a() < 255),
            texture: image.load_texture(ctx),
            origin,
        }
    }

    pub fn select(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        index: usize,
    ) -> Result<Option<Picture>, String> {
        self.dismiss();
        let a = &library.index.catalog.assets[index];
        let (idx, origin) = if let Some(icon) = library.item_icon(a) {
            (icon, PictureOrigin::OriginalTexture)
        } else if a.kind == AssetKind::BpcTexture {
            (index, PictureOrigin::OriginalTexture)
        } else if a.kind == AssetKind::File && preview::is_image_path(Path::new(&a.source.path)) {
            (index, PictureOrigin::Loose)
        } else if a.data.is_some()
            && let Some(i) = library
                .collection
                .find(&a.key, &a.name)
                .map_err(|e| e.to_string())?
        {
            (i, PictureOrigin::Collection)
        } else {
            return Ok(None);
        };
        if let Some(image) = self
            .ready
            .iter()
            .find(|e| e.index == idx)
            .and_then(|e| e.full.as_ref())
        {
            return Ok(Some(Self::picture(ctx, image, origin)));
        }
        self.start(ctx, library, idx)?;
        self.wanted = Some((idx, origin));
        Ok(None)
    }

    pub fn collect(&mut self, ctx: &egui::Context) -> Option<Result<Picture, String>> {
        let mut picture = None;
        let mut i = 0;
        while i < self.jobs.len() {
            let Some(result) = self.jobs[i].1.poll() else {
                i += 1;
                continue;
            };
            let (idx, _) = self.jobs.remove(i);
            if let Some((_, origin)) = self.wanted.filter(|(j, _)| *j == idx) {
                self.dismiss();
                picture = Some(
                    result
                        .as_ref()
                        .map(|p| Self::picture(ctx, p, origin))
                        .map_err(Clone::clone),
                );
            }
            let full = result.ok();
            let thumb = full.as_ref().map(|p| {
                ctx.load_texture(
                    format!("thumb-{idx}"),
                    reduce(&p.image),
                    egui::TextureOptions::LINEAR,
                )
            });
            self.ready.retain(|e| e.index != idx);
            self.ready.push_front(Cached {
                index: idx,
                thumb,
                full,
            });
            self.ready.truncate(CACHE);
            // Große Bilder verlassen den CPU-Speicher zuerst. Die kleinen
            // GPU-Miniaturen bleiben bis zur nächsten Inventur verwendbar.
            let mut left = FULL_BYTES;
            for entry in &mut self.ready {
                if let Some(full) = &entry.full {
                    let bytes = full.image.pixels.len() * 4;
                    if bytes > left {
                        entry.full = None
                    } else {
                        left -= bytes;
                    }
                }
            }
        }
        picture
    }

    pub fn get(
        &mut self,
        ctx: &egui::Context,
        library: &Library,
        idx: usize,
    ) -> Option<&egui::TextureHandle> {
        if let Some(i) = self.ready.iter().position(|e| e.index == idx) {
            return self.ready[i].thumb.as_ref();
        }
        if self.jobs.len() < THUMB_WORKERS {
            let _ = self.start(ctx, library, idx);
        }
        None
    }
}

fn reduce(source: &egui::ColorImage) -> egui::ColorImage {
    let [w, h] = source.size;
    let max = w.max(h).max(1);
    let (tw, th) = ((w * THUMB_SIZE / max).max(1), (h * THUMB_SIZE / max).max(1));
    let mut out = egui::ColorImage::filled([tw, th], egui::Color32::TRANSPARENT);
    for y in 0..th {
        for x in 0..tw {
            out.pixels[y * tw + x] = source.pixels[(y * h / th) * w + x * w / tw];
        }
    }
    out
}
