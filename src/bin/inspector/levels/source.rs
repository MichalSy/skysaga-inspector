//! Die Welt teilt den Originalkatalog mit den Einzelansichten. Nur der
//! Umgebungsbericht und der geöffnete Leser leben für die Dauer des Aufbaus.
use super::super::assets::{Index, Request};
use serde_json::Value;
use skysaga_inspector::{
    bpc_appearance::Slots,
    bpc_assets::{Cancellation, Loader},
    bpc_mesh::Model,
};
use std::sync::Arc;

pub(super) struct Source {
    pub index: Arc<Index>,
    pub loader: Loader,
    pub report: Value,
}

impl Source {
    pub fn open(index: Arc<Index>, cancel: Cancellation) -> Result<Self, String> {
        let loader = index.loader(cancel)?;
        let report = skysaga_inspector::levels::landscape(&loader, &index.catalog)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            index,
            loader,
            report,
        })
    }

    pub fn slots(&self, name: &str) -> Slots {
        let bindings = &self.index.catalog.appearances;
        bindings.slots(
            bindings.templates.get(name),
            super::palette::selected(name).unwrap_or_default(),
        )
    }

    pub fn model(&self, key: u64) -> Option<Model> {
        let request = Request::new(self.index.model(key)?);
        Some(self.index.assemble(&self.loader, request)?.model)
    }
}
