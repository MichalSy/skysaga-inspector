use eframe::egui::{self, Color32 as C, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2};
use skysaga_inspector::{Asset, AssetKind as K, Reference, ReferenceStatus, SourceKind};

pub const BASE: C = C::from_rgb(15, 23, 35);
pub const PANEL: C = C::from_rgb(20, 31, 46);
pub const CARD: C = C::from_rgb(26, 40, 57);
pub const LINE: C = C::from_rgb(52, 70, 86);
pub const TEXT: C = C::from_rgb(234, 241, 248);
pub const MUTED: C = C::from_rgb(159, 180, 199);
pub const MINT: C = C::from_rgb(102, 225, 189);
pub const AMBER: C = C::from_rgb(249, 197, 119);

pub fn theme(ctx: &egui::Context) {
    let mut style = egui::Style::default();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BASE;
    style.visuals.window_fill = PANEL;
    style.visuals.extreme_bg_color = C::from_rgb(10, 18, 27);
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = CARD;
    style.visuals.hyperlink_color = MINT;
    style.visuals.widgets.inactive.bg_fill = CARD;
    style.visuals.widgets.hovered.bg_fill = LINE;
    style.visuals.widgets.active.bg_fill = LINE;
    style.spacing.item_spacing = egui::vec2(10.0, 9.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.scroll = egui::style::ScrollStyle::solid();
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
    ctx.set_style(style);
}

pub fn kind(k: K) -> (&'static str, &'static str, C) {
    match k {
        K::Quest => ("Quest", "Q", MINT),
        K::Entity => ("Entität", "E", C::from_rgb(139, 187, 255)),
        K::Item => ("Gegenstand", "G", AMBER),
        K::Resource => ("Ressource", "R", AMBER),
        K::QuestVendor => ("Questgeber", "N", MINT),
        K::Adventure => ("Abenteuer", "A", MINT),
        K::LootTable => ("Beutetabelle", "B", AMBER),
        K::LootList => ("Beuteliste", "B", AMBER),
        K::RewardMail => ("Belohnungspost", "B", AMBER),
        K::Model => ("Modell", "M", C::from_rgb(142, 194, 255)),
        K::Animation => ("Animation", "A", C::from_rgb(169, 171, 250)),
        K::UiStyle => ("UI-Stil", "U", C::from_rgb(234, 166, 228)),
        K::UiLayout => ("UI-Layout", "U", C::from_rgb(234, 166, 228)),
        K::AudioBank => ("Soundbank", "B", C::from_rgb(117, 218, 179)),
        K::AudioEvent => ("Soundereignis", "S", C::from_rgb(117, 218, 179)),
        K::StringTable => ("Original-Sprachtabelle", "T", MINT),
        K::TextEntry => ("Textschlüssel", "T", MINT),
        K::BpcTexture => ("Bild", "B", MINT),
        K::Landmark => ("Schauplatz", "O", C::from_rgb(142, 194, 255)),
        K::File => ("Datei", "D", MUTED),
        K::Container => ("Container", "C", MUTED),
    }
}

pub fn source(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Original => "Originalinstallation",
        SourceKind::ReferenceBundle => "Build-Referenz",
        SourceKind::ReferenceDerived => "Serverableitung",
        SourceKind::LocalMedia => "Eigener Medienordner",
    }
}

pub fn reference_label(r: &Reference) -> &'static str {
    if r.pointer.starts_with("/features/") {
        return "Feature";
    }
    if r.pointer.starts_with("/feature_of/") {
        return "Hauptmodell";
    }
    match r.pointer.rsplit('/').next().unwrap_or("") {
        "Next" | "NextChallengeInChain" => "Nächster Questschritt",
        "ChallengeToDisplayAwardsFrom" => "Belohnungen übernehmen von",
        "ChallengeToResetTo" => "Rücksetzpunkt",
        "LootTable" | "LootList" | "MailReward" => "Belohnung / Beute",
        "HandInToNpc" | "NPC" => "Quest-NPC",
        "BelongsToLandmark" | "Landmark" => "Schauplatz",
        "EntityBlueprint" => "Entitätsvorlage",
        "Resource" => "Gegenstand / Ressource",
        "icon" => "Icon",
        "model_icon" => "Modell-Icon",
        "creature_set_icon" => "Symbol der Kreaturengruppe",
        "npc_portrait" => "NPC-Porträt",
        "Entity" => "Entität",
        _ => kind(r.target_kind).0,
    }
}

pub fn resolution(status: ReferenceStatus) -> (&'static str, C) {
    match status {
        ReferenceStatus::Resolved => ("Verknüpft", MINT),
        ReferenceStatus::Missing => ("Nicht in den Quellen", AMBER),
        ReferenceStatus::Ambiguous => ("Mehrere Treffer", AMBER),
    }
}

pub fn title(name: &str, k: K) -> String {
    if matches!(k, K::File | K::Container) {
        return name.to_owned();
    }
    let name = ["AQ_", "JQ_"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    name.replace('_', " ")
}

pub fn small(ui: &mut egui::Ui, text: impl Into<String>, color: C) {
    ui.label(egui::RichText::new(text.into()).color(color).size(13.0));
}

pub fn tile(p: &Painter, rect: Rect, token: &str, accent: C) {
    p.rect_filled(rect, 9.0, accent.gamma_multiply(0.16));
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        token,
        egui::FontId::proportional(15.0),
        accent,
    );
}

// Eigenes Schema. Stellt nur katalogisierte Verweise dar, keine Spielgrafik.
pub fn graph(ui: &mut egui::Ui, asset: &Asset) {
    let size = Vec2::new(ui.available_width(), 196.0);
    let (r, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 12.0, C::from_rgb(15, 29, 45));
    let pt = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y);
    let accent = kind(asset.kind).2;
    for y in (18..188).step_by(19) {
        for x in (18..r.width() as i32).step_by(19) {
            p.circle_filled(
                r.min + egui::vec2(x as f32, y as f32),
                1.0,
                C::from_rgb(37, 57, 76),
            );
        }
    }
    let refs: Vec<_> = asset.references.iter().take(3).collect();
    let main = pt(if refs.is_empty() { 0.5 } else { 0.26 }, 102.0);
    for (i, item) in refs.iter().enumerate() {
        let y = 102.0 + (i as f32 - (refs.len() - 1) as f32 / 2.0) * 47.0;
        let to = pt(0.68, y);
        let branch = pt(0.49, y);
        let line = Stroke::new(1.4_f32, resolution(item.status).1.gamma_multiply(0.55));
        p.add(Shape::line(
            vec![main, Pos2::new(branch.x, main.y), branch, to],
            line,
        ));
        p.circle_filled(to, 6.0, resolution(item.status).1);
        p.text(
            to + egui::vec2(13.0, 0.0),
            egui::Align2::LEFT_CENTER,
            reference_label(item),
            egui::FontId::proportional(13.0),
            TEXT,
        );
    }
    p.circle_filled(main, 34.0, accent.gamma_multiply(0.20));
    p.circle_stroke(main, 34.0, Stroke::new(1.5_f32, accent));
    p.text(
        main,
        egui::Align2::CENTER_CENTER,
        kind(asset.kind).1,
        egui::FontId::proportional(23.0),
        accent,
    );
    p.text(
        main + egui::vec2(0.0, 51.0),
        egui::Align2::CENTER_CENTER,
        kind(asset.kind).0,
        egui::FontId::proportional(14.0),
        TEXT,
    );
    p.text(
        r.min + egui::vec2(14.0, 12.0),
        egui::Align2::LEFT_TOP,
        "DATENSCHEMA  /  KEINE SPIELGRAFIK",
        egui::FontId::proportional(11.0),
        MUTED,
    );
}

/// Die Höhe eines Menüs richtet sich nach dem Platz im Fenster, unabhängig
/// von der Höhe der Zeile, in der die Schaltfläche steht.
pub(super) fn dropdown(
    ui: &mut egui::Ui,
    name: &str,
    button_width: f32,
    popup_width: f32,
    content: impl FnOnce(&mut egui::Ui, f32),
) -> (egui::Response, bool) {
    let button = ui.add_sized(
        [button_width, 32.],
        egui::Button::new(name).right_text("⏷").truncate(),
    );
    let screen = ui.ctx().screen_rect();
    let width = popup_width.min(screen.width() - 24.).max(80.);
    let height = ((screen.bottom() - button.rect.bottom()).max(button.rect.top() - screen.top())
        - 26.)
        .clamp(90., 640.);
    let open = egui::Popup::from_toggle_button_response(&button)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(width)
        .show(|ui| {
            ui.set_width(width - 16.);
            ui.set_max_height(height);
            ui.spacing_mut().item_spacing.y = 3.;
            content(ui, height);
        })
        .is_some();
    (button, open)
}
