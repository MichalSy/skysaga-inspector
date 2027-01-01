#[path = "inspector/assets.rs"]
mod assets;
#[path = "inspector/audio.rs"]
mod audio;
#[path = "inspector/design.rs"]
mod design;
#[path = "inspector/image_library.rs"]
mod image_library;
#[path = "inspector/levels/mod.rs"]
mod levels;
#[path = "inspector/load_job.rs"]
mod load_job;
#[path = "inspector/media_view.rs"]
mod media_view;
#[path = "inspector/model_clips.rs"]
mod model_clips;
#[path = "inspector/model_features.rs"]
mod model_features;
#[path = "inspector/model_names.rs"]
mod model_names;
#[path = "inspector/model_tree.rs"]
mod model_tree;
#[path = "inspector/model_view.rs"]
mod model_view;
#[path = "inspector/original_text.rs"]
mod original_text;
#[path = "inspector/preview.rs"]
mod preview;
#[path = "inspector/story_view.rs"]
mod story_view;
#[path = "inspector/text_comparison.rs"]
mod text_comparison;

use design as d;
#[path = "inspector/flag.rs"]
mod flag;
use eframe::egui::{self, RichText, vec2};
use skysaga_inspector::original_locale::{Locale, OriginalLocales};
use skysaga_inspector::quest_content::{Content, Localizations};
use skysaga_inspector::{
    Asset, AssetKind as K, Reference, SourceKind,
    bpc_assets::{Cancellation, Loader},
};
use std::{collections::HashMap, path::Path};

const ROW: f32 = 54.0;
const MAX_PREVIEW_BYTES: usize = 32 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Group {
    All,
    #[default]
    Quests,
    Texts,
    Entities,
    Loot,
    Images,
    Models,
    Levels,
    Interface,
    Sounds,
}
impl Group {
    const ALL: [Self; 10] = [
        Self::Quests,
        Self::Loot,
        Self::Texts,
        Self::Images,
        Self::Models,
        Self::Levels,
        Self::Interface,
        Self::Sounds,
        Self::Entities,
        Self::All,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::All => "Alles",
            Self::Quests => "Questtexte",
            Self::Texts => "Texte",
            Self::Entities => "Entitäten",
            Self::Loot => "Items",
            Self::Images => "Bilder",
            Self::Models => "Modelle",
            Self::Levels => "Level Explorer",
            Self::Interface => "UI",
            Self::Sounds => "Sounds",
        }
    }
    fn matches(self, asset: &Asset) -> bool {
        let image = asset.kind == K::File && preview::is_image_path(Path::new(&asset.source.path));
        let wav = loose_wav(asset);
        match self {
            Self::All => {
                !matches!(asset.kind, K::File | K::Container | K::TextEntry) || image || wav
            }
            Self::Quests => asset.kind == K::Quest,
            Self::Texts => asset.kind == K::TextEntry,
            Self::Entities => asset.kind == K::Entity,
            Self::Loot => matches!(asset.kind, K::Resource),
            Self::Images => image || asset.kind == K::BpcTexture,
            Self::Models => has_mesh(asset) && !is_points(asset),
            Self::Levels => false,
            Self::Interface => asset.kind == K::UiLayout,
            Self::Sounds => wav,
        }
    }
}

fn is_points(a: &Asset) -> bool {
    a.kind == K::Model && a.data.as_ref().is_some_and(|d| d["point_cloud"] == true)
}

fn has_mesh(a: &Asset) -> bool {
    a.kind == K::Model
        && a.data
            .as_ref()
            .and_then(|d| d["parts"].as_array())
            .is_some_and(|p| !p.is_empty())
}

fn loose_wav(a: &Asset) -> bool {
    a.kind == K::File
        && matches!(a.source.kind, SourceKind::Original | SourceKind::LocalMedia)
        && audio::is_wav_path(Path::new(&a.source.path))
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    Links,
    Source,
}

#[derive(Clone, Default)]
struct Paths {
    original: String,
    images: String,
    translations: String,
}
impl Paths {
    fn images(&self) -> Option<&Path> {
        optional_path(&self.images)
    }
    fn media_root(&self, source: SourceKind) -> Option<&Path> {
        match source {
            SourceKind::Original => optional_path(&self.original),
            SourceKind::LocalMedia => self.images(),
        }
    }
}

fn optional_path(text: &str) -> Option<&Path> {
    (!text.trim().is_empty()).then(|| Path::new(text.trim()))
}

struct Library {
    index: std::sync::Arc<assets::Index>,
    collection: image_library::Collection,
    model_icons: HashMap<usize, usize>,
    model_names: HashMap<usize, Vec<String>>,
    model_index: model_tree::Index,
    search_text: Vec<String>,
    titles: Vec<String>,
    counts: [usize; Group::ALL.len()],
    content: Vec<Option<Box<Content>>>,
    listed: Vec<bool>,
    original_locales: OriginalLocales,
    custom_texts: Option<Localizations>,
    language: LanguageChoice,
    translation_error: Option<String>,
    paths: Paths,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LanguageChoice {
    Original(Locale),
    Custom,
    Technical,
}
impl LanguageChoice {
    fn flag(self) -> Option<Locale> {
        if let Self::Original(locale) = self {
            Some(locale)
        } else {
            None
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Original(locale) => locale.label(),
            Self::Custom => "Eigene Übersetzung",
            Self::Technical => "Keine Sprachdaten",
        }
    }
}

impl Library {
    fn item_icon(&self, asset: &Asset) -> Option<usize> {
        let link = asset
            .references
            .iter()
            .find(|r| r.target_kind == K::BpcTexture && r.pointer == "/image/icon")?;
        let [id] = link.target_ids.as_slice() else {
            return None;
        };
        self.index.by_id.get(id).copied()
    }

    fn load(paths: Paths, cancel: Cancellation) -> Result<Self, String> {
        let loader = Loader::cancellable(Path::new(paths.original.trim()), cancel)
            .map_err(|e| e.to_string())?;
        let (mut catalog, original_locales) =
            loader.catalog_with_locales().map_err(|e| e.to_string())?;
        let collection = paths
            .images()
            .map(|root| image_library::Collection::scan(&mut catalog, root))
            .unwrap_or_default();
        let (texts, translation_error) =
            match optional_path(&paths.translations).map(Localizations::load) {
                Some(Ok(file)) => (Some(file), None),
                Some(Err(e)) => (None, Some(format!("Übersetzungsdatei nicht geladen: {e}"))),
                None => (None, None),
            };
        loader.cancel.check().map_err(|e| e.to_string())?;
        text_comparison::append(&mut catalog, &original_locales);
        let language = if texts.is_some() {
            LanguageChoice::Custom
        } else if original_locales.available().any(|l| l == Locale::De) {
            LanguageChoice::Original(Locale::De)
        } else if original_locales.available().any(|l| l == Locale::En) {
            LanguageChoice::Original(Locale::En)
        } else {
            LanguageChoice::Technical
        };
        let model_index = model_tree::Index::build(&catalog.assets);
        let mut listed = Vec::new();
        let mut counts = [0; Group::ALL.len()];
        for (i, a) in catalog.assets.iter().enumerate() {
            let show =
                a.kind != K::Model || (Group::Models.matches(a) && model_index.parent(i).is_none());
            listed.push(show);
            for (j, group) in Group::ALL.into_iter().enumerate() {
                counts[j] += usize::from(show && group.matches(a));
            }
        }
        let mut library = Self {
            model_index,
            index: std::sync::Arc::new(assets::Index::new(catalog, loader.root().to_path_buf())),
            collection,
            model_icons: HashMap::new(),
            model_names: HashMap::new(),
            search_text: Vec::new(),
            titles: Vec::new(),
            counts,
            content: Vec::new(),
            listed,
            original_locales,
            custom_texts: texts,
            language,
            translation_error,
            paths,
        };
        library.model_icons = model_names::icons(&library);
        library.update_language(language);
        Ok(library)
    }

    fn languages(&self) -> Vec<LanguageChoice> {
        let mut choices: Vec<_> = self
            .original_locales
            .available()
            .map(LanguageChoice::Original)
            .collect();
        if self.custom_texts.is_some() {
            choices.push(LanguageChoice::Custom);
        }
        choices
    }

    fn update_language(&mut self, language: LanguageChoice) {
        self.language = language;
        let locale = language.flag().unwrap_or(Locale::En);
        let custom = if language == LanguageChoice::Custom {
            self.custom_texts.as_ref()
        } else {
            None
        };
        self.content.clear();
        self.titles.clear();
        self.search_text.clear();
        for a in &self.index.catalog.assets {
            let view = Content::read(a, &self.original_locales, locale, custom).map(Box::new);
            let (caption, body, lore) = match &view {
                Some(v) => (
                    v.title.as_str(),
                    v.description.as_deref().unwrap_or(""),
                    v.lore.as_deref().unwrap_or(""),
                ),
                None => (a.name.as_str(), "", ""),
            };
            let title = if matches!(a.kind, K::TextEntry | K::BpcTexture | K::UiLayout) {
                a.name.clone()
            } else if caption == a.name {
                d::title(caption, a.kind)
            } else {
                caption.to_owned()
            };
            let text_index = if a.kind == K::TextEntry {
                text_comparison::search_body(a, &self.original_locales)
            } else {
                String::new()
            };
            self.search_text
                .push(format!("{title} {} {body} {lore} {text_index}", a.key).to_lowercase());
            self.titles.push(title);
            self.content.push(view);
        }
        self.model_names = model_names::apply(self);
        self.model_index.add_search_terms(&mut self.search_text);
    }
}

struct Picture {
    texture: egui::TextureHandle,
    file: String,
    origin: PictureOrigin,
    alpha: bool,
}
#[derive(Clone, Copy)]
enum PictureOrigin {
    Loose,
    Collection,
    OriginalTexture,
}
type MeshLoad = (
    skysaga_inspector::bpc_mesh::Model,
    Vec<model_clips::Choice>,
    model_features::Features,
);

#[derive(Default)]
struct Inspector {
    paths: Paths,
    library: Option<Library>,
    build_job: Option<load_job::LoadJob<Library>>,
    load_error: Option<String>,
    picture: Option<Picture>,
    mesh_job: Option<load_job::LoadJob<MeshLoad>>,
    requested_feature: Option<usize>,
    mesh: Option<model_view::Viewer>,
    levels: Option<levels::Viewer>,
    picture_filter: image_library::Filter,
    images: image_library::Images,
    audio: Option<audio::AudioViewer>,
    original_text: Option<original_text::Viewer>,
    preview_error: Option<String>,
    query: String,
    tree: model_tree::Tree,
    text_keys_only: bool,
    group: Group,
    tab: Tab,
    visible: Vec<usize>,
    selected: Option<usize>,
    preselect: Option<String>,
    history: Vec<usize>,
    reset_scroll: bool,
    scroll_offset: Option<f32>,
    settings_open: bool,
    notices_open: bool,
    raw_json: Option<String>,
    detail_generation: u64,
}

impl Inspector {
    fn clear_selection(&mut self) {
        self.selected = None;
        self.raw_json = None;
        self.picture = None;
        self.images.dismiss();
        self.audio = None;
        self.original_text = None;
        self.preview_error = None;
        self.mesh = None;
        self.mesh_job = None;
    }

    fn unload_levels(&mut self, ctx: &egui::Context) {
        if let Some(viewer) = self.levels.take() {
            viewer.close(ctx);
        }
    }

    fn load(&mut self, ctx: &egui::Context) {
        let paths = self.paths.clone();
        self.load_error = None;
        self.build_job = Some(load_job::LoadJob::start(ctx, move |cancel| {
            Library::load(paths, cancel)
        }));
    }

    fn receive(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if let Some(result) = self.build_job.as_ref().and_then(load_job::LoadJob::poll) {
            self.build_job = None;
            match result {
                Ok(mut library) => {
                    if let Some(previous) = self.library.as_ref().map(|l| l.language)
                        && library.language != previous
                        && library.languages().contains(&previous)
                    {
                        library.update_language(previous);
                    }
                    if self.library.is_none()
                        && library.counts[0] == 0
                        && self.group != Group::Levels
                    {
                        self.group = if library
                            .index
                            .catalog
                            .assets
                            .iter()
                            .any(|a| Group::Images.matches(a))
                        {
                            Group::Images
                        } else {
                            Group::All
                        };
                    }
                    let old = self
                        .selected
                        .and_then(|i| self.library.as_ref()?.index.catalog.assets.get(i))
                        .map(|a| a.id.clone());
                    self.tree.reset(&library.model_index);
                    self.unload_levels(ctx);
                    self.library = Some(library);
                    self.clear_selection();
                    self.images = image_library::Images::default();
                    self.requested_feature = None;
                    self.history.clear();
                    self.refresh_list();
                    if self.selected.is_none()
                        && self.preselect.is_some()
                        && self.preselect_index().is_none()
                        && self.group != Group::Models
                        && self.group != Group::Levels
                    {
                        self.group = Group::Models;
                        self.refresh_list();
                    }
                    let choice = old
                        .as_ref()
                        .and_then(|id| {
                            let lib = self.library.as_ref()?;
                            let &index = lib.index.by_id.get(id)?;
                            lib.listed[index].then_some(index)
                        })
                        .or_else(|| self.preselect_index())
                        .or_else(|| self.visible.first().copied());
                    if let Some(i) = choice {
                        self.reveal(i);
                        self.select(i, false, ctx);
                    }
                }
                Err(error) => {
                    self.load_error = Some(error);
                    self.settings_open = true;
                }
            }
        }
        if let Some(result) = self.images.collect(ctx) {
            match result {
                Ok(picture) => self.picture = Some(picture),
                Err(message) => self.preview_error = Some(message),
            }
        }
        if let Some(result) = self.mesh_job.as_ref().and_then(load_job::LoadJob::poll) {
            self.mesh_job = None;
            let load = || {
                let (model, choices, mut features) = result?;
                let gl = frame.gl().ok_or("Kein OpenGL-Kontext verfügbar.")?;
                if let Some(part) = self.requested_feature {
                    features.select(part);
                }
                model_view::Viewer::new(gl, model, choices, features)
            };
            match load() {
                Ok(view) => self.mesh = Some(view),
                Err(message) => self.preview_error = Some(message),
            }
        }
    }

    fn preselect_index(&self) -> Option<usize> {
        let key = self.preselect.as_deref()?;
        let library = self.library.as_ref()?;
        self.visible
            .iter()
            .copied()
            .find(|&i| {
                library.titles.get(i).is_some_and(|t| t == key)
                    || library
                        .index
                        .catalog
                        .assets
                        .get(i)
                        .is_some_and(|a| a.key == key)
            })
            .or_else(|| {
                library
                    .index
                    .catalog
                    .assets
                    .iter()
                    .enumerate()
                    .find_map(|(i, a)| {
                        if a.key != key && library.titles[i] != key {
                            return None;
                        }
                        let parent = library.model_index.parent(i)?;
                        self.visible.contains(&parent).then_some(i)
                    })
            })
    }

    fn refresh_list(&mut self) {
        self.visible.clear();
        let Some(l) = &self.library else { return };
        let q = self.query.to_lowercase();
        let terms: Vec<_> = q.split_whitespace().collect();
        self.visible.extend(
            l.index
                .catalog
                .assets
                .iter()
                .enumerate()
                .filter_map(|(i, a)| {
                    (l.listed[i]
                        && self.group.matches(a)
                        && (self.group != Group::Images || self.picture_filter.matches(a))
                        && (self.group != Group::Models || self.tree.includes(&l.model_index, i))
                        && (!self.text_keys_only
                            || self.group != Group::Texts
                            || a.data
                                .as_ref()
                                .and_then(|v| v.get("keys"))
                                .and_then(serde_json::Value::as_array)
                                .is_some_and(|keys| !keys.is_empty()))
                        && terms.iter().all(|term| l.search_text[i].contains(term)))
                    .then_some(i)
                }),
        );
        if self.group == Group::Models {
            self.visible.sort_by_key(|&i| {
                let a = &l.index.catalog.assets[i];
                (
                    (!self.tree.flat).then(|| l.model_index.order(i)),
                    a.key.starts_with("0x"),
                    l.titles[i].as_str(),
                    a.key.as_str(),
                )
            });
            self.tree
                .rebuild(&l.model_index, &self.visible, !terms.is_empty());
        }
        if self.group == Group::Images {
            let order = |i: usize| {
                let a = &l.index.catalog.assets[i];
                let id_only = a.kind == K::BpcTexture
                    && a.data
                        .as_ref()
                        .and_then(|v| v.get("name"))
                        .and_then(serde_json::Value::as_str)
                        .is_none();
                (id_only, l.titles[i].as_str(), i)
            };
            self.visible.sort_by(|&a, &b| order(a).cmp(&order(b)));
        }
        self.reset_scroll = true;
        self.scroll_offset = None;
    }

    fn reveal(&mut self, i: usize) {
        if self.group == Group::Models && !self.tree.flat {
            if let Some(l) = &self.library {
                self.scroll_offset = self.tree.reveal(
                    &l.model_index,
                    &self.visible,
                    i,
                    !self.query.trim().is_empty(),
                );
            }
        } else {
            self.scroll_offset = self
                .visible
                .iter()
                .position(|&j| i == j)
                .map(|pos| pos as f32 * ROW);
        }
    }

    fn select(&mut self, i: usize, remember: bool, ctx: &egui::Context) {
        let owner = self.library.as_ref().and_then(|l| l.model_index.parent(i));
        if owner.is_some()
            && let Some(view) = &mut self.mesh
            && view.features.select(i)
        {
            self.tab = Tab::Overview;
            return;
        }
        self.requested_feature = owner.map(|_| i);
        if owner.is_some() {
            self.tab = Tab::Overview;
        }
        self.select_direct(owner.unwrap_or(i), remember, ctx);
    }

    fn select_direct(&mut self, i: usize, remember: bool, ctx: &egui::Context) {
        if self.selected == Some(i) {
            return;
        }
        if let (true, Some(previous)) = (remember, self.selected) {
            if self.history.len() >= 64 {
                self.history.remove(0);
            }
            self.history.push(previous);
        }
        self.clear_selection();
        self.selected = Some(i);
        self.tab = Tab::Overview;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        let Some(l) = &self.library else { return };
        let a = &l.index.catalog.assets[i];
        if a.kind == K::TextEntry {
            return;
        }
        if let Some(source) = skysaga_inspector::bpc_assets::Resource::from_table(a) {
            self.original_text = Some(original_text::Viewer::new(ctx, l.index.clone(), source));
            return;
        }
        if Group::Models.matches(a) {
            let index = l.index.clone();
            self.mesh_job = Some(load_job::LoadJob::start(ctx, move |cancel| {
                index.preview(i, cancel)
            }));
            return;
        }
        if loose_wav(a)
            && let Some(root) = l.paths.media_root(a.source.kind)
        {
            self.audio = Some(audio::AudioViewer::new(
                ctx,
                root,
                Path::new(&a.source.path),
            ));
            return;
        }
        match self.images.select(ctx, l, i) {
            Ok(picture) => self.picture = picture,
            Err(message) => self.preview_error = Some(message),
        }
    }

    fn header(&mut self, ctx: &egui::Context) {
        let mut new_language = None;
        let mut new_group = None;
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::new()
                    .fill(d::PANEL)
                    .inner_margin(egui::Margin::symmetric(20, 12)),
            )
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    let controls_width = if self.library.is_some() { 380.0 } else { 165.0 };
                    let tabs_width = (ui.available_width() - controls_width).max(260.0);
                    let counts = self.library.as_ref().map(|l| l.counts).unwrap_or_default();
                    ui.allocate_ui_with_layout(
                        vec2(tabs_width, ui.spacing().interact_size.y),
                        egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                        |ui| {
                            ui.set_max_width(tabs_width);
                            ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                            for (i, group) in Group::ALL.into_iter().enumerate() {
                                let label = egui::RichText::new(group.label()).size(15.0);
                                let button = egui::Button::selectable(self.group == group, label)
                                    .min_size(vec2(0.0, 30.0));
                                if ui
                                    .add(button)
                                    .on_hover_text(if group == Group::Levels {
                                        "Wald mit Burg aus dem Panorama erkunden".to_owned()
                                    } else {
                                        format!("{} Einträge", counts[i])
                                    })
                                    .clicked()
                                {
                                    new_group = Some(group);
                                }
                            }
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Quellen verwalten").clicked() {
                            self.settings_open = true;
                        }
                        if let Some(l) = &self.library {
                            let choices = l.languages();
                            if !choices.is_empty() {
                                let mut choice = l.language;
                                let selection = egui::ComboBox::from_id_salt("game-language")
                                    .width(54.0)
                                    .selected_text("")
                                    .show_ui(ui, |ui| {
                                        for item in choices {
                                            let response = ui.add_sized(
                                                [ui.available_width(), 26.0],
                                                egui::Button::selectable(choice == item, ""),
                                            );
                                            flag::paint(
                                                ui.painter(),
                                                egui::Rect::from_center_size(
                                                    response.rect.center(),
                                                    vec2(26.0, 17.0),
                                                ),
                                                item.flag(),
                                            );
                                            response.widget_info(|| {
                                                egui::WidgetInfo::selected(
                                                    egui::WidgetType::SelectableLabel,
                                                    true,
                                                    item == choice,
                                                    item.label(),
                                                )
                                            });
                                            if response.on_hover_text(item.label()).clicked() {
                                                choice = item;
                                            }
                                        }
                                    });
                                let button = selection.response;
                                let center =
                                    egui::pos2(button.rect.left() + 18.0, button.rect.center().y);
                                flag::paint(
                                    ui.painter(),
                                    egui::Rect::from_center_size(center, vec2(26.0, 17.0)),
                                    choice.flag(),
                                );
                                button.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::ComboBox,
                                        true,
                                        choice.label(),
                                    )
                                });
                                button.on_hover_text(format!("Sprache: {}", choice.label()));
                                if choice != l.language {
                                    new_language = Some(choice);
                                }
                            }
                            let build = l.index.catalog.build.map_or_else(
                                || "Build unbekannt".to_owned(),
                                |b| format!("Build {b}"),
                            );
                            d::small(ui, build, d::MUTED);
                            if !l.index.catalog.diagnostics.is_empty()
                                && ui
                                    .button(format!(
                                        "{} Hinweise",
                                        l.index.catalog.diagnostics.len()
                                    ))
                                    .clicked()
                            {
                                self.notices_open = true;
                            }
                        }
                        if self.build_job.is_some() {
                            ui.spinner();
                        }
                    });
                });
            });
        if let Some(group) = new_group
            && group != self.group
        {
            self.group = group;
            self.refresh_list();
            let next = self.visible.first().copied();
            if next.is_none() || next != self.selected {
                self.images.leave();
            }
            if let Some(i) = next {
                if self.group == Group::Models {
                    self.reveal(i);
                }
                self.select(i, true, ctx);
            } else {
                self.clear_selection();
            }
        }
        if let Some(choice) = new_language
            && let Some(l) = &mut self.library
        {
            l.update_language(choice);
            self.refresh_list();
            if let Some(i) = self.selected {
                self.reveal(i);
            }
        }
    }

    fn settings(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_open;
        let mut load = false;
        egui::Window::new("Lokale Quellen")
            .open(&mut open)
            .collapsible(false)
            .default_width(570.0)
            .show(ctx, |ui| {
                d::small(
                    ui,
                    "Alles bleibt auf diesem Rechner. Der Inspektor ändert keine Spieldateien.",
                    d::MUTED,
                );
                for (label, input, hint) in [
                    (
                        "Spielinstallation",
                        &mut self.paths.original,
                        "Ordner mit Client-Unterordner",
                    ),
                    (
                        "Eigener Medienordner (optional)",
                        &mut self.paths.images,
                        "Ordner mit PNG, JPEG, WebP oder WAV",
                    ),
                    (
                        "Eigene Übersetzungsdatei (optional)",
                        &mut self.paths.translations,
                        "Pfad zur JSON-Datei mit Schlüssel und Text",
                    ),
                ] {
                    ui.label(RichText::new(label).strong());
                    ui.add(
                        egui::TextEdit::singleline(input)
                            .desired_width(f32::INFINITY)
                            .hint_text(hint),
                    );
                }
                if let Some(err) = &self.load_error {
                    d::small(
                        ui,
                        format!("Katalog konnte nicht neu geladen werden: {err}"),
                        d::AMBER,
                    );
                }
                if let Some(err) = self
                    .library
                    .as_ref()
                    .and_then(|l| l.translation_error.as_ref())
                {
                    d::small(ui, err, d::AMBER);
                }
                load = ui
                    .add_enabled(
                        self.build_job.is_none() && optional_path(&self.paths.original).is_some(),
                        egui::Button::new("Katalog laden"),
                    )
                    .clicked();
            });
        self.settings_open = open && !load;
        if load {
            self.load(ctx);
        }
    }

    fn list(&mut self, ctx: &egui::Context) {
        let mut next = None;
        let mut category_changed = false;
        egui::SidePanel::left("library")
            .resizable(false)
            .exact_width(350.0)
            .frame(
                egui::Frame::new()
                    .fill(d::PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 12)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("Bibliothek").size(21.0).strong());
                let mut query_changed = false;
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 38.0).max(150.0);
                    let changed = ui
                        .add_sized(
                            [w, 32.0],
                            egui::TextEdit::singleline(&mut self.query)
                                .hint_text("Name, Text oder ID suchen"),
                        )
                        .changed();
                    if ui
                        .add_enabled(!self.query.is_empty(), egui::Button::new("X"))
                        .on_hover_text("Suche leeren")
                        .clicked()
                    {
                        self.query.clear();
                        query_changed = true;
                    } else if changed {
                        query_changed = true;
                    }
                });
                let filter_changed = self.group == Group::Models
                    && self
                        .library
                        .as_ref()
                        .is_some_and(|l| self.tree.menu(ui, &l.model_index));
                if query_changed || filter_changed {
                    self.tree.reset_search();
                    self.refresh_list();
                    if self.group == Group::Models {
                        if !self.selected.is_some_and(|i| self.visible.contains(&i)) {
                            next = self.visible.first().copied();
                            category_changed = true;
                        }
                        if (self.query.trim().is_empty() || filter_changed)
                            && let Some(i) = next.or(self.selected)
                        {
                            self.reveal(i);
                        }
                    }
                }
                if self.group == Group::Texts
                    && ui
                        .checkbox(&mut self.text_keys_only, "Nur bekannte Schlüssel")
                        .changed()
                {
                    self.refresh_list();
                    next = self.visible.first().copied();
                }
                if self.group == Group::Images {
                    ui.horizontal_wrapped(|ui| {
                        for filter in image_library::Filter::ALL {
                            if ui
                                .selectable_label(self.picture_filter == filter, filter.label())
                                .clicked()
                                && self.picture_filter != filter
                            {
                                self.picture_filter = filter;
                                self.refresh_list();
                                category_changed = true;
                                next = self.visible.first().copied();
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    d::small(ui, format!("{} Treffer", self.visible.len()), d::MUTED);
                    if self.group == Group::Models {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let before = self.tree.flat;
                            ui.selectable_value(&mut self.tree.flat, true, "Liste");
                            ui.selectable_value(&mut self.tree.flat, false, "Baum");
                            if self.tree.flat != before {
                                self.refresh_list();
                                if let Some(i) = self.selected {
                                    self.reveal(i);
                                }
                            }
                        });
                    }
                });
                ui.separator();
                let reset = std::mem::take(&mut self.reset_scroll);
                let scroll_offset = self.scroll_offset.take();
                let Some(l) = &self.library else { return };
                let height = ui.available_height().max(1.0);
                if self.visible.is_empty() {
                    d::small(
                        ui,
                        if self.group == Group::Images && self.query.is_empty() {
                            "Keine unterstützten Bilder gefunden."
                        } else {
                            "Keine Treffer. Ändere den Suchtext oder die Kategorie."
                        },
                        d::MUTED,
                    );
                }
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut area = egui::ScrollArea::vertical()
                        .id_salt("fixed-asset-list")
                        .auto_shrink([false, false])
                        .max_height(height)
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysVisible,
                        );
                    if reset || scroll_offset.is_some() {
                        area = area.vertical_scroll_offset(scroll_offset.unwrap_or(0.0));
                    }
                    let mut draw = |ui: &mut egui::Ui, i: usize, indent: f32| {
                        let asset = &l.index.catalog.assets[i];
                        let thumb_index = if Group::Images.matches(asset) {
                            Some(i)
                        } else if asset.kind == K::Model {
                            l.model_icons.get(&i).copied()
                        } else {
                            l.item_icon(asset)
                        };
                        let thumb = thumb_index.and_then(|j| self.images.get(ctx, l, j));
                        if asset_row(
                            ui,
                            asset,
                            &l.titles[i],
                            self.selected == Some(i),
                            thumb,
                            indent,
                        ) {
                            next = Some(i);
                        }
                    };
                    if self.group == Group::Models && !self.tree.flat {
                        self.tree.show(
                            ui,
                            area,
                            l,
                            &self.visible,
                            !self.query.trim().is_empty(),
                            draw,
                        );
                    } else {
                        area.show_rows(ui, ROW, self.visible.len(), |ui, rows| {
                            for row in rows {
                                draw(ui, self.visible[row], 0.);
                            }
                        });
                    }
                });
            });
        if let Some(i) = next {
            self.select(i, true, ctx);
        } else if category_changed {
            self.clear_selection();
        }
    }

    fn detail(&mut self, ctx: &egui::Context) {
        let mut back = false;
        let mut navigate = None;
        let mut single = None;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(d::BASE).inner_margin(egui::Margin::symmetric(20, 14))).show(ctx, |ui| {
            let Some((l, index)) = self.library.as_ref().zip(self.selected) else {
                ui.heading(if self.library.is_some() { "Keine Auswahl" } else { "Spielwelt durchsuchen" });
                let hint = if self.library.is_none() { "Lade eine lokale Installation, um ihre Daten zu durchsuchen." }
                    else if self.group == Group::Images { "Keine unterstützten Bilder gefunden." }
                    else { "Wähle links eine Kategorie oder ändere den Suchtext." };
                d::small(ui, hint, d::MUTED);
                if ui.button("Quellen öffnen").clicked() { self.settings_open = true; }
                return;
            };
            let a = &l.index.catalog.assets[index];
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.history.is_empty(), egui::Button::new("Zurück")).clicked() { back = true; }
                if a.kind == K::Quest {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {
                        ui.selectable_value(&mut self.tab, Tab::Source, "Quelle & JSON");
                        if !a.references.is_empty() { ui.selectable_value(&mut self.tab, Tab::Links, "Verknüpfungen"); }
                        ui.selectable_value(&mut self.tab, Tab::Overview, "Übersicht");
                    });
                    return;
                }
                if !matches!(a.kind,K::Resource) { d::small(ui, d::kind(a.kind).0, d::kind(a.kind).2); }
                d::small(ui, d::source(a.source.kind), d::MUTED);
                if a.kind == K::Model {
                    match l.model_names.get(&index) {
                        Some(names) if names.len() > 1 => {
                            d::dropdown(ui, &format!("Spielnamen ({})", names.len()), 148., 360., |ui, height| {
                                egui::ScrollArea::vertical().max_height(height - 8.).show(ui, |ui| {
                                    for name in names {
                                        ui.add(egui::Label::new(name).wrap().selectable(true));
                                    }
                                });
                            });
                        }
                        None => {
                            ui.label(RichText::new("Technischer Name").color(d::MUTED).size(13.))
                                .on_hover_text("In den geladenen Sprachdateien ist kein eigener Spielname zugeordnet.");
                        }
                        _ => {}
                    }
                }
                if a.kind==K::Model && let Some(data)=&a.data && let Some(base)=data["base_model"].as_str() {
                    let entity=data["entities"].as_array().filter(|v|v.len()==1).and_then(|v|v[0].as_str());
                    let label=entity.map_or_else(||"Variante".to_owned(),|name|format!("Variante · {name}"));
                    ui.add(egui::Label::new(RichText::new(label).color(d::MUTED).size(13.)).truncate())
                        .on_hover_text(format!("Gemeinsames 3D-Modell · {base}"));
                }
            });
            if a.kind == K::Quest {
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(&a.key).monospace().size(13.0).color(d::MUTED)).wrap().selectable(true));
                if l.titles[index]!=a.key { ui.add(egui::Label::new(RichText::new(&l.titles[index]).size(32.0).strong()).wrap().selectable(true)); }
            } else if a.kind == K::TextEntry {
                ui.add(egui::Label::new(RichText::new(&l.titles[index]).monospace().size(21.0).strong()).wrap().selectable(true));
                d::small(ui, format!("0x{}", a.key), d::MUTED);
            } else {
                ui.label(RichText::new(&l.titles[index]).size(28.0).strong());
                if a.kind != K::BpcTexture { d::small(ui, &a.key, d::MUTED); }
            }
            if a.kind != K::Quest { ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Overview, "Übersicht");
                if a.kind != K::TextEntry && !Group::Images.matches(a) {
                    ui.selectable_value(&mut self.tab, Tab::Links, format!("Verknüpfungen ({})", a.references.len()));
                }
                ui.selectable_value(&mut self.tab, Tab::Source, "Quelle & JSON");
            }); ui.separator(); }
            if self.tab==Tab::Overview && a.kind==K::Model {
                if let Some(viewer)=&mut self.mesh {
                    viewer.show(ui, l);
                    single = viewer.features.open.take();
                    return;
                }
                if self.mesh_job.is_some() {
                    ui.horizontal(|ui|{
                        ui.spinner();
                        d::small(ui,"Geometrie und Texturen werden geladen …",d::MUTED);
                    });
                    return;
                }
                d::small(ui, self.preview_error.as_deref().unwrap_or("Keine 3D-Vorschau verfügbar."), d::AMBER);
                return;
            }
            let reset_detail = egui::Id::new("detail-generation");
            let reset = ui.data_mut(|data| {
                let old = data.get_temp::<u64>(reset_detail);
                data.insert_temp(reset_detail, self.detail_generation);
                old != Some(self.detail_generation)
            });
            let mut area = egui::ScrollArea::vertical().id_salt(("detail", self.tab as u8)).auto_shrink([false, false]);
            if reset { area = area.vertical_scroll_offset(0.0); }
            area.show(ui, |ui| {
                match self.tab {
                    Tab::Overview => {
                        if a.kind == K::TextEntry {
                            let selected = match l.language { LanguageChoice::Original(locale)=>Some(locale), _=>None };
                            text_comparison::show(ui,a,&l.original_locales,selected);
                            return;
                        }
                        if let Some(text) = &mut self.original_text { text.show(ui); return; }
                        let item_view = matches!(a.kind,K::Resource);
                        if item_view { show_item_picture(ui,self.picture.as_ref(),self.images.pending(),self.preview_error.as_deref()); }
                        else if let Some(picture) = &self.picture { show_picture(ui, picture); }
                        else if self.images.pending() { ui.spinner(); d::small(ui, "Bild wird gelesen.", d::MUTED); }
                        if let Some(content) = &l.content[index] {
                            story_view::show(ui, content, a.kind == K::Quest);
                        }
                        if let Some(audio) = &mut self.audio { audio.ui(ui); }
                        else if matches!(a.kind, K::Animation | K::UiLayout) {
                            media_view::show(ui, a);
                        }
                        else if !item_view && l.content[index].is_none() && self.picture.is_none() && a.data.is_some() && a.kind!=K::BpcTexture {
                            d::graph(ui, a);
                            d::small(ui, "Kein Originalbild verknüpft. Die Grafik zeigt Beziehungen aus den eingelesenen Daten.", d::MUTED);
                        } else if l.content[index].is_none() && self.picture.is_none() && !self.images.pending() && Group::Images.matches(a) {
                            ui.label(RichText::new("Keine Bildvorschau").size(21.0));
                        }
                        if !item_view && let Some(err) = &self.preview_error { d::small(ui, err, d::AMBER); }
                        if Group::Images.matches(a) { return; }
                        if a.kind==K::Quest { return; }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Direkte Beziehungen").size(19.0).strong());
                        let direct = links(ui, a.references.iter().take(4), l);
                        navigate = direct;
                        if a.references.len() > 4 && ui.button("Alle Verknüpfungen anzeigen").clicked() { self.tab = Tab::Links; }
                        if a.references.is_empty() { d::small(ui, "Keine Beziehungen in dieser Quelle erfasst.", d::MUTED); }
                    }
                    Tab::Links => {
                        if a.references.is_empty() { d::small(ui, "Keine Beziehungen in dieser Quelle erfasst.", d::MUTED); }
                        navigate = links(ui, a.references.iter(), l);
                    }
                    Tab::Source => {
                        source_view(ui, a, &mut self.raw_json);
                    }
                }
            });
        });
        if back && let Some(i) = self.history.pop() {
            if self.group == Group::Models {
                self.reveal(i);
            }
            self.select(i, false, ctx);
        } else if let Some(i) = single {
            self.requested_feature = None;
            self.select_direct(i, true, ctx);
        } else if let Some(i) = navigate {
            self.select(i, true, ctx);
            if self.group == Group::Models
                && let Some(selected) = self.selected
            {
                self.reveal(selected);
            }
        }
    }
}

fn asset_row(
    ui: &mut egui::Ui,
    a: &Asset,
    title: &str,
    selected: bool,
    thumb: Option<&egui::TextureHandle>,
    indent: f32,
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW), egui::Sense::click());
    let rect = egui::Rect::from_min_max(rect.min + vec2(indent, 0.), rect.max);
    let p = ui.painter_at(rect);
    let (name, token, accent) = if Group::Images.matches(a) {
        ("Bild", "P", d::MINT)
    } else if has_mesh(a) {
        ("Modell", "", d::MINT)
    } else if loose_wav(a) {
        ("WAV-Ton", "S", d::MINT)
    } else {
        d::kind(a.kind)
    };
    if selected || response.hovered() {
        p.rect_filled(
            rect.shrink2(vec2(1.0, 2.0)),
            8.0,
            if selected { d::LINE } else { d::CARD },
        );
    }
    if selected {
        p.rect_filled(
            egui::Rect::from_min_size(rect.min + vec2(1.0, 9.0), vec2(3.0, ROW - 18.0)),
            2.0,
            accent,
        );
    }
    let plain_item = matches!(a.kind, K::Resource);
    let tile = egui::Rect::from_min_size(rect.min + vec2(11.0, 10.0), vec2(34.0, 34.0));
    if let Some(thumb) = thumb {
        let [w, h] = thumb.size();
        let scale = 34.0 / w.max(h) as f32;
        let image =
            egui::Rect::from_center_size(tile.center(), vec2(w as f32 * scale, h as f32 * scale));
        p.rect_filled(tile, 4.0, d::BASE);
        p.image(
            thumb.id(),
            image,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else if !plain_item && !token.is_empty() {
        d::tile(&p, tile, token, accent);
    }
    let available = (rect.width() - 63.0).max(1.0);
    line(
        &p,
        rect.min + vec2(55.0, if plain_item { 17.0 } else { 9.0 }),
        title,
        available,
        15.0,
        d::TEXT,
    );
    let sub = if plain_item {
        String::new()
    } else if a.kind == K::Model {
        a.key.clone()
    } else if a.kind == K::BpcTexture {
        match a
            .data
            .as_ref()
            .and_then(|v| Some((v.get("width")?.as_u64()?, v.get("height")?.as_u64()?)))
        {
            Some((w, h)) => format!("{w} × {h}"),
            None => String::new(),
        }
    } else if a.kind == K::TextEntry {
        format!("Text-ID 0x{}", a.key)
    } else {
        format!("{}  /  {}", name, d::source(a.source.kind))
    };
    line(
        &p,
        rect.min + vec2(55.0, 29.0),
        &sub,
        available,
        12.0,
        d::MUTED,
    );
    response.on_hover_text(title).clicked()
}

fn line(
    p: &egui::Painter,
    pos: egui::Pos2,
    text: &str,
    width: f32,
    size: f32,
    color: egui::Color32,
) {
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        egui::FontId::proportional(size),
        color,
        width,
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    p.galley(pos, p.layout_job(job), color);
}

fn show_picture(ui: &mut egui::Ui, picture: &Picture) {
    let [w, h] = picture.texture.size();
    let bounds = vec2((ui.available_width() - 26.0).max(1.0), 460.0);
    let scale = (bounds.x / w as f32).min(bounds.y / h as f32).min(4.0);
    egui::Frame::new()
        .fill(d::CARD)
        .corner_radius(12)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_min_width(bounds.x);
            ui.vertical_centered(|ui| {
                let size = vec2(w as f32 * scale, h as f32 * scale);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                paint_picture(&ui.painter_at(rect), rect, picture);
            });
        });
    let caption = match picture.origin {
        PictureOrigin::Collection => format!("Lokale Bildzuordnung · {} · {w} × {h}", picture.file),
        PictureOrigin::Loose => format!("{} · {w} × {h}", picture.file),
        PictureOrigin::OriginalTexture => format!("{w} × {h}"),
    };
    d::small(ui, caption, d::MUTED);
}

const ITEM_PREVIEW_SIZE: f32 = 256.0;

fn show_item_picture(
    ui: &mut egui::Ui,
    picture: Option<&Picture>,
    loading: bool,
    error: Option<&str>,
) {
    let (panel, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), ITEM_PREVIEW_SIZE + 24.0),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(panel);
    painter.rect_filled(panel, 12.0, d::CARD);
    if let Some(picture) = picture {
        let [w, h] = picture.texture.size();
        let space = (panel.width() - 24.0).clamp(1.0, ITEM_PREVIEW_SIZE);
        let scale = (space / w as f32)
            .min(ITEM_PREVIEW_SIZE / h as f32)
            .min(4.0);
        let rect =
            egui::Rect::from_center_size(panel.center(), vec2(w as f32 * scale, h as f32 * scale));
        paint_picture(&painter, rect, picture);
    } else if loading {
        let spinner = egui::Rect::from_center_size(panel.center(), vec2(22.0, 22.0));
        let mut overlay = ui.new_child(egui::UiBuilder::new().max_rect(spinner));
        overlay.add(egui::Spinner::new().size(22.0));
    } else if let Some(error) = error {
        let message = painter.layout(
            error.to_owned(),
            egui::FontId::proportional(13.0),
            d::AMBER,
            (panel.width() - 32.0).max(1.0),
        );
        let top_left = panel.center() - message.size() / 2.0;
        painter.galley(top_left, message, d::AMBER);
    }
}

fn paint_picture(p: &egui::Painter, rect: egui::Rect, picture: &Picture) {
    if picture.alpha {
        let cell = 14.0;
        for row in 0..(rect.height() / cell).ceil() as usize {
            for col in 0..(rect.width() / cell).ceil() as usize {
                let pos = rect.min + vec2(col as f32 * cell, row as f32 * cell);
                let tile = egui::Rect::from_min_size(pos, vec2(cell, cell)).intersect(rect);
                let gray = if (row + col) % 2 == 0 { 61 } else { 88 };
                p.rect_filled(tile, 0.0, egui::Color32::from_gray(gray));
            }
        }
    }
    p.image(
        picture.texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

fn links<'a>(
    ui: &mut egui::Ui,
    refs: impl Iterator<Item = &'a Reference>,
    lib: &Library,
) -> Option<usize> {
    let mut selected = None;
    for r in refs {
        egui::Frame::new()
            .fill(d::CARD)
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let (status, color) = d::resolution(r.status);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(d::reference_label(r)).strong());
                    d::small(ui, status, color);
                });
                if r.target_ids.is_empty() {
                    ui.label(d::title(&r.target_key, r.target_kind));
                }
                for id in &r.target_ids {
                    if let Some(&i) = lib.index.by_id.get(id)
                        && (lib.index.catalog.assets[i].kind != K::Model
                            || lib.listed[i]
                            || lib.model_index.parent(i).is_some())
                        && ui
                            .link(format!("Öffnen: {}", lib.titles[i]))
                            .on_hover_text(&r.pointer)
                            .clicked()
                    {
                        selected = Some(i);
                    }
                }
            });
    }
    selected
}

fn source_view(ui: &mut egui::Ui, a: &Asset, cache: &mut Option<String>) {
    d::small(ui, d::source(a.source.kind), d::MINT);
    ui.label(&a.source.path);
    if let Some(build) = a.source.build {
        d::small(ui, format!("Quellbuild: {build}"), d::MUTED);
    }
    if let Some(pointer) = &a.source.pointer {
        ui.monospace(pointer);
    }
    if let Some(size) = a.size_bytes {
        d::small(ui, format!("{size} Byte"), d::MUTED);
    }
    if let Some(icon) = a
        .references
        .iter()
        .find(|r| r.pointer.starts_with("/image/") && r.evidence.is_some())
    {
        use skysaga_inspector::ReferenceEvidence as E;
        let basis = match icon.evidence {
            Some(E::ModelIconManifest) => "Modellname und Originalmanifest",
            Some(E::ModelIconMaskPair) => "Modellname und passende Icon-Maske",
            Some(E::ModelIconResourceId) => "Modellname, Original-ID und Format der Symbolreihe",
            Some(E::ModelIconBase) => "Symbol des zugehörigen Grundmodells",
            Some(E::OriginalIcon) => "Texturverweis aus m_icon",
            _ => "Original-ID-Abgleich",
        };
        ui.separator();
        d::small(
            ui,
            format!("Icon-Zuordnung im Inspektor: {basis}"),
            d::MUTED,
        );
        ui.monospace(&icon.target_key);
    }
    if let Some(data) = &a.data {
        ui.separator();
        let raw = cache.get_or_insert_with(|| {
            let mut text = serde_json::to_string_pretty(data).unwrap_or_default();
            if text.len() > MAX_PREVIEW_BYTES {
                text.truncate(text.floor_char_boundary(MAX_PREVIEW_BYTES));
                text.push_str(
                    "

[Vorschau gekürzt; vollständiger Katalog über die CLI]",
                );
            }
            text
        });
        ui.add(egui::Label::new(RichText::new(raw.as_str()).monospace()).selectable(true));
    }
}

impl eframe::App for Inspector {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.receive(ctx, frame);
        self.header(ctx);
        if self.group == Group::Levels
            && let Some(library) = &self.library
        {
            self.levels
                .get_or_insert_default()
                .show(ctx, frame, library);
        } else {
            self.unload_levels(ctx);
            if self.library.is_some() {
                self.list(ctx);
            }
            self.detail(ctx);
        }
        if self.settings_open {
            self.settings(ctx);
        }
        if self.notices_open
            && let Some(l) = &self.library
        {
            egui::Window::new("Hinweise zu den Quellen")
                .open(&mut self.notices_open)
                .default_width(500.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(400.0)
                        .show(ui, |ui| {
                            for note in &l.index.catalog.diagnostics {
                                ui.label(&note.message);
                                d::small(ui, &note.source.path, d::MUTED);
                            }
                        });
                });
        }
    }
}

fn main() -> eframe::Result {
    let paths = Paths {
        original: std::env::args_os()
            .nth(1)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ..Default::default()
    };
    let opts = eframe::NativeOptions {
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1260.0, 820.0])
            .with_min_inner_size([880.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SkySaga Inspektor",
        opts,
        Box::new(move |cc| {
            d::theme(&cc.egui_ctx);
            let mut app = Inspector {
                preselect: std::env::var("SKYSAGA_SELECT")
                    .ok()
                    .filter(|s| !s.is_empty()),
                paths,
                ..Default::default()
            };
            if app.preselect.as_deref() == Some("levels") {
                app.group = Group::Levels;
                app.preselect = None;
            }
            if optional_path(&app.paths.original).is_some() {
                app.load(&cc.egui_ctx);
            }
            Ok(Box::new(app))
        }),
    )
}
