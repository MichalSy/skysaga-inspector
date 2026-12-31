use super::{design as d, preview};
use eframe::egui::{self, RichText};
use skysaga_inspector::bpc::{Archive, TextRow};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const PAGE: usize = 50;

pub struct Viewer {
    request: Option<Receiver<Result<Vec<TextRow>, String>>>,
    rows: Vec<TextRow>,
    matches: Vec<usize>,
    error: Option<String>,
    query: String,
    page: usize,
}

impl Viewer {
    pub fn new(ctx: &egui::Context, root: &Path, relative: &Path, row: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        let (root, relative, ctx) = (root.to_owned(), relative.to_owned(), ctx.clone());
        std::thread::spawn(move || {
            let result = (|| {
                let root = preview::canonical_root(&root).map_err(|e| e.to_string())?;
                let (path, _) =
                    preview::checked_file(&root, &relative).map_err(|e| e.to_string())?;
                let mut archive = Archive::open(&path).map_err(|e| e.to_string())?;
                archive.read_text(row).map_err(|e| e.to_string())
            })();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        Self {
            request: Some(rx),
            rows: Vec::new(),
            matches: Vec::new(),
            error: None,
            query: String::new(),
            page: 0,
        }
    }

    fn filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.matches = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                (query.is_empty()
                    || row.text.to_lowercase().contains(&query)
                    || row.id.to_string() == query)
                    .then_some(i)
            })
            .collect();
        self.page = 0;
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Originaltexte aus der Spielinstallation")
                .size(20.0)
                .strong(),
        );
        d::small(
            ui,
            "Direkt aus BPC gelesen. Sprache und Zuordnung zu Questschlüsseln können noch unbekannt sein.",
            d::MUTED,
        );
        if let Some(rx) = &self.request {
            match rx.try_recv() {
                Ok(Ok(rows)) => {
                    self.rows = rows;
                    self.request = None;
                    self.filter();
                }
                Ok(Err(error)) => {
                    self.error = Some(error);
                    self.request = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.request = None;
                    self.error = Some("Lesevorgang abgebrochen".into());
                }
                Err(TryRecvError::Empty) => {
                    ui.spinner();
                    return;
                }
            }
        }
        if let Some(err) = &self.error {
            d::small(ui, err, d::AMBER);
            return;
        }
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("In dieser Sprachtabelle suchen")
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            self.filter();
        }
        let pages = self.matches.len().div_ceil(PAGE).max(1);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Vorherige Seite"))
                .clicked()
            {
                self.page -= 1;
            }
            d::small(
                ui,
                format!(
                    "Seite {} von {} · {} Treffer",
                    self.page + 1,
                    pages,
                    self.matches.len()
                ),
                d::MUTED,
            );
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Nächste Seite"))
                .clicked()
            {
                self.page += 1;
            }
        });
        for &i in self.matches.iter().skip(self.page * PAGE).take(PAGE) {
            let row = &self.rows[i];
            egui::Frame::new()
                .fill(d::CARD)
                .corner_radius(6)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    d::small(ui, format!("Zeile {} · ID {}", row.row, row.id), d::MUTED);
                    let text = if row.text.is_empty() {
                        "(leer)"
                    } else {
                        &row.text[..row.text.floor_char_boundary(row.text.len().min(8192))]
                    };
                    ui.add(egui::Label::new(text).selectable(true));
                    if text.len() < row.text.len() && !row.text.is_empty() {
                        d::small(ui, "Anzeige gekürzt", d::MUTED);
                    }
                });
        }
    }
}
