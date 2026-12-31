use eframe::egui;
use skysaga_inspector::{AssetKind, Catalog, build_catalog};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const MAX_PREVIEW_BYTES: usize = 32 * 1024;

#[derive(Default)]
struct Inspector {
    original: String,
    reference: String,
    search: String,
    kind: Option<AssetKind>,
    catalog: Option<Catalog>,
    selected: Option<String>,
    pending: Option<Receiver<Result<Catalog, String>>>,
    error: Option<String>,
}

impl Inspector {
    fn load(&mut self, ctx: &egui::Context) {
        let original = PathBuf::from(self.original.trim());
        let reference =
            (!self.reference.trim().is_empty()).then(|| PathBuf::from(self.reference.trim()));
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.error = None;
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ =
                tx.send(build_catalog(&original, reference.as_deref()).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
    }

    fn receive(&mut self) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Katalog konnte nicht geladen werden.".into()),
        };
        self.pending = None;
        match result {
            Ok(catalog) => {
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|id| !catalog.assets.iter().any(|a| &a.id == id))
                {
                    self.selected = None;
                }
                if self.selected.is_none() {
                    self.selected = catalog
                        .assets
                        .iter()
                        .find(|asset| asset.kind == AssetKind::Quest)
                        .or_else(|| catalog.assets.first())
                        .map(|asset| asset.id.clone());
                }
                self.catalog = Some(catalog);
            }
            Err(error) => self.error = Some(error),
        }
    }
}

impl eframe::App for Inspector {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        egui::TopBottomPanel::top("sources").show(ctx, |ui| {
            ui.heading("SkySaga Inspektor");
            for (label, input, hint) in [
                (
                    "Originalordner",
                    &mut self.original,
                    "Ordner, der Client enthält",
                ),
                (
                    "C#-Referenz (optional)",
                    &mut self.reference,
                    "Ordner, der Bundled und Servers enthält",
                ),
            ] {
                ui.horizontal(|ui| {
                    let height = ui.spacing().interact_size.y;
                    ui.add_sized([140.0, height], egui::Label::new(label));
                    let width = ui.available_width().min(680.0);
                    ui.add_sized(
                        [width, height],
                        egui::TextEdit::singleline(input).hint_text(hint),
                    );
                });
            }
            ui.horizontal(|ui| {
                let ready = !self.original.trim().is_empty() && self.pending.is_none();
                if ui
                    .add_enabled(ready, egui::Button::new("Katalog laden / neu laden"))
                    .clicked()
                {
                    self.load(ctx);
                }
                if self.pending.is_some() {
                    ui.spinner();
                }
                if let Some(catalog) = &self.catalog {
                    let build = catalog
                        .build
                        .map_or_else(|| "unbekannt".into(), |b| b.to_string());
                    ui.label(format!("Build {build} | {} Einträge", catalog.assets.len()));
                }
            });
            if let Some(error) = &self.error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("Laden fehlgeschlagen: {error}"),
                );
                if self.catalog.is_some() {
                    ui.label("Der zuletzt geladene Katalog bleibt sichtbar.");
                }
            }
        });

        let Some(catalog) = &self.catalog else {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("Gib einen lokalen Originalordner ein. Die Quellen werden nur gelesen.");
            });
            return;
        };

        egui::SidePanel::left("assets")
            .resizable(true)
            .default_width(310.0)
            .show(ctx, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Name, Schlüssel oder Pfad"),
                );
                egui::ComboBox::from_id_salt("kind")
                    .selected_text(
                        self.kind
                            .map_or_else(|| "Alle Typen".into(), |k| format!("{k:?}")),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.kind, None, "Alle Typen");
                        let mut kinds = Vec::new();
                        for asset in &catalog.assets {
                            if !kinds.contains(&asset.kind) {
                                kinds.push(asset.kind);
                            }
                        }
                        for kind in kinds {
                            ui.selectable_value(&mut self.kind, Some(kind), format!("{kind:?}"));
                        }
                    });
                let query = self.search.trim().to_lowercase();
                let visible: Vec<_> = catalog
                    .assets
                    .iter()
                    .filter(|asset| {
                        self.kind.is_none_or(|kind| asset.kind == kind)
                            && (query.is_empty()
                                || [&asset.name, &asset.key, &asset.source.path]
                                    .iter()
                                    .any(|text| text.to_lowercase().contains(&query)))
                    })
                    .collect();
                ui.label(format!("{} Treffer", visible.len()));
                let height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                egui::ScrollArea::vertical().show_rows(ui, height, visible.len(), |ui, rows| {
                    for row in rows {
                        let asset = visible[row];
                        let selected = self.selected.as_deref() == Some(asset.id.as_str());
                        if ui
                            .selectable_label(selected, format!("{:?}: {}", asset.kind, asset.name))
                            .clicked()
                        {
                            self.selected = Some(asset.id.clone());
                        }
                    }
                });
            });

        let mut navigate = None;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().id_salt(("detail", self.selected.as_deref())).show(ui, |ui| {
                if !catalog.diagnostics.is_empty() {
                    ui.collapsing(format!("Hinweise ({})", catalog.diagnostics.len()), |ui| {
                        for item in &catalog.diagnostics {
                            ui.label(format!("{}: {}", item.source.path, item.message));
                        }
                    });
                }
                let Some(asset) = self
                    .selected
                    .as_ref()
                    .and_then(|id| catalog.assets.iter().find(|a| &a.id == id))
                else {
                    ui.label("Wähle links einen Eintrag aus.");
                    return;
                };
                ui.heading(&asset.name);
                ui.label(format!(
                    "{:?} | {:?} | {}",
                    asset.kind, asset.status, asset.key
                ));
                ui.label(format!(
                    "Quelle: {:?} / {}",
                    asset.source.kind, asset.source.path
                ));
                if let Some(build) = asset.source.build {
                    ui.label(format!("Quellbuild: {build}"));
                }
                if let Some(pointer) = &asset.source.pointer {
                    ui.monospace(pointer);
                }
                if let Some(size) = asset.size_bytes {
                    ui.label(format!("{size} Byte"));
                }
                if asset.kind == AssetKind::Container {
                    ui.label("Containerinhalt nicht gelesen.");
                }
                if !asset.references.is_empty() {
                    ui.heading("Verweise");
                    for reference in &asset.references {
                        ui.label(format!(
                            "{} -> {:?} {} ({:?})",
                            reference.pointer,
                            reference.target_kind,
                            reference.target_key,
                            reference.status
                        ));
                        for id in &reference.target_ids {
                            if let Some(target) = catalog.assets.iter().find(|a| a.id == *id) {
                                if ui.link(format!("Anzeigen: {}", target.name)).clicked() {
                                    navigate = Some(target.id.clone());
                                }
                            }
                        }
                    }
                }
                if let Some(data) = &asset.data {
                    ui.collapsing("Rohdaten (JSON)", |ui| {
                        if let Ok(text) = serde_json::to_string_pretty(data) {
                            let end = text.floor_char_boundary(MAX_PREVIEW_BYTES.min(text.len()));
                            ui.monospace(&text[..end]);
                            if end < text.len() { ui.label("Vorschau gekürzt. Die CLI kann den vollständigen Katalog als JSON ausgeben."); }
                        }
                    });
                }
            });
        });
        if navigate.is_some() {
            self.selected = navigate;
            ctx.request_repaint();
        }
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let original = args.next();
    let reference = args.next();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1160.0, 760.0])
            .with_min_inner_size([620.0, 380.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SkySaga Inspektor",
        options,
        Box::new(move |cc| {
            let mut app = Inspector {
                original: original
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                reference: reference
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                ..Default::default()
            };
            if !app.original.trim().is_empty() {
                app.load(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
}
