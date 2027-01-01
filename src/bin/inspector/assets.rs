//! Unveränderliche Verweise der Bibliothek. Ein Ladeauftrag teilt sich den
//! Katalog mit der Oberfläche und hält ausschließlich seine geöffneten Banken.
use super::{
    MeshLoad,
    model_clips::{self, Choice},
    model_features::Features,
};
use serde::Deserialize;
use skysaga_inspector::{
    Asset, Catalog,
    bpc_appearance::{Slots, Template},
    bpc_assets::{Cancellation, Loader, Resource},
    bpc_mesh::{FeatureSource, MeshRange, Model},
};
use std::{collections::HashMap, path::PathBuf};

pub(super) struct Index {
    pub catalog: Catalog,
    pub by_id: HashMap<String, usize>,
    root: PathBuf,
}

pub(super) struct Request<'a> {
    pub base: &'a Asset,
    pub animation: Option<&'a Asset>,
    pub set: Option<&'a str>,
    pub clips: &'a [&'a str],
    pub parts: Vec<FeatureSource<'a>>,
    pub slots: Vec<Slots>,
}

pub(super) struct Assembly {
    pub model: Model,
    pub ranges: Vec<Option<MeshRange>>,
    pub choices: Vec<Choice>,
}

impl<'a> Request<'a> {
    pub fn new(base: &'a Asset) -> Self {
        Self {
            base,
            animation: None,
            set: None,
            clips: &[],
            parts: Vec::new(),
            slots: Vec::new(),
        }
    }
}

impl Index {
    pub fn new(catalog: Catalog, root: PathBuf) -> Self {
        let by_id = catalog
            .assets
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id.clone(), i))
            .collect();
        Self {
            catalog,
            by_id,
            root,
        }
    }

    pub fn loader(&self, cancel: Cancellation) -> Result<Loader, String> {
        Loader::from_catalog(&self.root, &self.catalog, cancel).map_err(|e| e.to_string())
    }

    pub fn model(&self, key: u64) -> Option<&Asset> {
        self.catalog.assets.get(self.catalog.models.actor(key)?)
    }

    pub fn template(&self, name: &str) -> Option<(&Asset, &Template)> {
        let t = self.catalog.appearances.templates.get(name)?;
        let a = self.model(t.actor.resource_id)?;
        let actor = Resource::deserialize(a.data.as_ref()?.get("actor")?).ok()?;
        (actor == t.actor).then_some((a, t))
    }

    pub fn assemble(&self, loader: &Loader, request: Request<'_>) -> Option<Assembly> {
        loader.cancel.check().ok()?;
        let data = request.base.data.as_ref()?;
        let (sets, mut choices) = request
            .animation
            .map(|actor| model_clips::sources(self, actor, request.set))
            .unwrap_or_default();
        if !request.clips.is_empty() {
            choices.retain(|c| {
                request
                    .clips
                    .iter()
                    .any(|name| c.title.eq_ignore_ascii_case(name))
            });
        }
        let (mut model, ranges) =
            loader.assembly_with_slots(data, &sets, &request.parts, &request.slots)?;
        model_clips::playable(&mut choices, &mut model, &loader.cancel);
        loader.cancel.check().ok()?;
        Some(Assembly {
            model,
            ranges,
            choices,
        })
    }

    pub fn preview(&self, i: usize, cancel: Cancellation) -> Result<MeshLoad, String> {
        let loader = self.loader(cancel)?;
        let asset = &self.catalog.assets[i];
        let (mut features, parts) = Features::collect(self, i);
        let mut request = Request::new(asset);
        request.animation = Some(asset);
        request.parts = parts;
        let Assembly {
            model,
            ranges,
            choices,
        } = self
            .assemble(&loader, request)
            .ok_or("Geometrie nicht lesbar. Bitte die Quellen neu laden.")?;
        features.loaded(ranges, model.parts.len());
        Ok((model, choices, features))
    }
}
