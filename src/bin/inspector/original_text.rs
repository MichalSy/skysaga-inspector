use super::assets::Index;
use super::{design as d, load_job::LoadJob};
use eframe::egui::{self, RichText};
use skysaga_inspector::{bpc::TextRow, bpc_assets::Resource};
use std::sync::Arc;

const PAGE: usize = 50;

pub struct Viewer {
    request: Option<LoadJob<Vec<TextRow>>>,
    rows: Vec<TextRow>,
    matches: Vec<usize>,
    error: Option<String>,
    query: String,
    page: usize,
}

impl Viewer {
    pub fn new(ctx: &egui::Context, index: Arc<Index>, source: Resource) -> Self {
        let job = LoadJob::start(ctx, move |cancel| {
            index
                .loader(cancel)?
                .text(&source)
                .map_err(|e| e.to_string())
        });
        Self {
            request: Some(job),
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
        ui.label(RichText::new("Originaltexte").size(20.0).strong());
        if let Some(job) = &self.request {
            let Some(result) = job.poll() else {
                ui.spinner();
                return;
            };
            self.request = None;
            match result {
                Ok(rows) => {
                    self.rows = rows;
                    self.filter();
                }
                Err(error) => self.error = Some(error),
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
