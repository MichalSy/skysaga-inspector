use super::preview::{self, Preview};
use eframe::egui;
use skysaga_inspector::{Asset, AssetKind};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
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

const WORKERS: usize = 3;
const CACHE: usize = 96;
const THUMB_SIZE: usize = 36;
type Job = Receiver<Option<egui::ColorImage>>;

#[derive(Default)]
pub struct Thumbnails {
    ready: HashMap<usize, Option<egui::TextureHandle>>,
    fifo: VecDeque<usize>,
    jobs: Vec<(usize, Job)>,
}

impl Thumbnails {
    pub fn collect(&mut self, ctx: &egui::Context) {
        let mut i = 0;
        while i < self.jobs.len() {
            let value = match self.jobs[i].1.try_recv() {
                Ok(v) => v,
                Err(TryRecvError::Disconnected) => None,
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
            };
            let (idx, _) = self.jobs.swap_remove(i);
            if self.fifo.len() >= CACHE
                && let Some(old) = self.fifo.pop_front()
            {
                self.ready.remove(&old);
            }
            self.fifo.push_back(idx);
            self.ready.insert(
                idx,
                value.map(|v| {
                    ctx.load_texture(format!("thumb-{idx}"), v, egui::TextureOptions::LINEAR)
                }),
            );
        }
    }

    pub fn get(
        &mut self,
        ctx: &egui::Context,
        idx: usize,
        asset: &Asset,
        root: &Path,
    ) -> Option<&egui::TextureHandle> {
        if self.ready.contains_key(&idx) {
            return self.ready.get(&idx)?.as_ref();
        }
        if self.jobs.len() >= WORKERS || self.jobs.iter().any(|(pending, _)| *pending == idx) {
            return None;
        }
        let row = if asset.kind == AssetKind::BpcTexture {
            let meta = asset.data.as_ref()?;
            Some((
                usize::try_from(meta.get("row")?.as_u64()?).ok()?,
                u64::from_str_radix(meta.get("resource_id")?.as_str()?, 16).ok()?,
            ))
        } else if asset.kind == AssetKind::File
            && preview::is_image_path(Path::new(&asset.source.path))
        {
            None
        } else {
            return None;
        };
        let (tx, rx) = mpsc::channel();
        self.jobs.push((idx, rx));
        let path = asset.source.path.clone();
        let root = root.to_owned();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match row {
                Some((row, id)) => Preview::load_original_texture(&root, Path::new(&path), row, id),
                None => Preview::load_local(&root, Path::new(&path)),
            };
            let _ = tx.send(result.ok().map(|p| reduce(&p.image)));
            ctx.request_repaint();
        });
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
