use super::design as d;
use eframe::egui::{self, RichText};
use skysaga_inspector::{
    AssetKind,
    quest_content::{ItemContent, QuestContent},
};

pub fn quest(
    ui: &mut egui::Ui,
    q: &QuestContent,
    mut icon: impl FnMut(&str) -> Option<egui::TextureHandle>,
) -> Option<String> {
    let mut next = None;
    if let Some(description) = &q.description {
        ui.add(
            egui::Label::new(RichText::new(description).size(17.0))
                .wrap()
                .selectable(true),
        );
    }
    if let Some(lore) = &q.lore
        && Some(lore) != q.description.as_ref()
    {
        ui.add(
            egui::Label::new(RichText::new(lore).size(15.0).color(d::MUTED))
                .wrap()
                .selectable(true),
        );
    }
    ui.add_space(15.0);
    ui.columns(2, |columns| {
        let [left, right] = columns else { return };
        section(left, "Anforderungen");
        if let Some(item) = &q.required_item {
            let sprite = item.target_id.as_deref().and_then(&mut icon);
            if item_line(
                left,
                &item.name,
                item.count,
                sprite,
                item.target_id.is_some(),
                &item.key,
                item.material.as_deref(),
            ) {
                next = item.target_id.clone();
            }
        } else {
            d::small(left, "Keine Gegenstände hinterlegt", d::MUTED);
        }
        section(right, "Belohnungen");
        let xp = q.experience.filter(|&n| n > 0);
        if let Some(xp) = xp {
            right.label(RichText::new(format!("{xp} EP")).size(17.0).strong());
        }
        let mut seen = std::collections::HashSet::new();
        let mut rewards = q
            .rewards
            .iter()
            .filter(|r| matches!(r.kind, AssetKind::Item | AssetKind::Resource))
            .filter(|r| {
                seen.insert((
                    r.key.as_str(),
                    r.quantity,
                    r.boosted,
                    r.target_id.as_deref(),
                ))
            })
            .peekable();
        let empty = rewards.peek().is_none();
        if empty && xp.is_none() {
            d::small(right, "Keine Belohnungen hinterlegt", d::MUTED);
        }
        if !empty {
            d::small(right, "Mögliche Gegenstände", d::MUTED);
        }
        for reward in rewards {
            let sprite = reward.target_id.as_deref().and_then(&mut icon);
            if item_line(
                right,
                reward.name.as_deref().unwrap_or(&reward.key),
                reward.quantity,
                sprite,
                reward.target_id.is_some(),
                &reward.key,
                reward.boosted.then_some("Boost-Alternative"),
            ) {
                next = reward.target_id.clone();
            }
        }
    });
    next
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(20.0).strong());
    ui.separator();
    ui.add_space(4.0);
}

fn item_line(
    ui: &mut egui::Ui,
    name: &str,
    count: Option<u64>,
    icon: Option<egui::TextureHandle>,
    linked: bool,
    key: &str,
    detail: Option<&str>,
) -> bool {
    let caption = count.map_or_else(|| name.to_owned(), |n| format!("{n} × {name}"));
    let width = ui.available_width();
    let text_start = QUEST_ICON_SIZE + 12.0;
    let text_width = (width - text_start).max(1.0);
    let color = if linked { d::MINT } else { d::TEXT };
    let measure = |text: &str, size| {
        ui.painter()
            .layout(
                text.to_owned(),
                egui::FontId::proportional(size),
                color,
                text_width,
            )
            .size()
            .y
    };
    let text_height = measure(&caption, 16.0) + detail.map_or(0.0, |s| 3.0 + measure(s, 13.0));
    let min_height = if icon.is_some() {
        QUEST_ICON_SIZE
    } else {
        34.0
    };
    let (row, _) = ui.allocate_exact_size(
        egui::vec2(width, min_height.max(text_height)),
        egui::Sense::hover(),
    );
    let center = row.left_center() + egui::vec2(QUEST_ICON_SIZE / 2.0, 0.0);
    item_graphic(&ui.painter_at(row), center, icon);
    let area = egui::Rect::from_min_size(
        egui::pos2(row.left() + text_start, row.center().y - text_height / 2.0),
        egui::vec2(text_width, text_height),
    );
    let mut cell = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(key)
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    cell.set_width(text_width);
    cell.spacing_mut().item_spacing.y = 3.0;
    let label = RichText::new(caption).size(16.0).strong().color(color);
    let label = if linked { label.underline() } else { label };
    let response = cell.add(egui::Label::new(label).wrap().sense(if linked {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    }));
    if let Some(detail) = detail {
        d::small(&mut cell, detail, d::MUTED);
    }
    linked
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(key)
            .clicked()
}

pub fn item(ui: &mut egui::Ui, a: &ItemContent) {
    pane(ui, "Details", |ui| {
        if let Some(object_type) = &a.object_type {
            ui.label(format!("Typ: {object_type}"));
        }
        if let Some(rarity) = &a.rarity {
            ui.label(format!("Seltenheit: {rarity}"));
        }
        if a.is_quest_item == Some(true) {
            ui.label("Questgegenstand");
        }
        if let Some(index) = a.index {
            ui.label(format!("Katalogindex: {index}"));
        }
        text_field(
            ui,
            "Beschreibung",
            a.description.as_deref(),
            a.description_key.as_deref(),
        );
        text_field(ui, "Hintergrund", a.lore.as_deref(), a.lore_key.as_deref());
        if a.description.is_none() && a.description_key.is_none() && a.lore.is_none() {
            d::small(
                ui,
                "In dieser Quelle ist keine Spielbeschreibung belegt.",
                d::MUTED,
            );
        }
    });
}

fn item_graphic(painter: &egui::Painter, center: egui::Pos2, icon: Option<egui::TextureHandle>) {
    if let Some(icon) = icon {
        let [w, h] = icon.size();
        let scale = QUEST_ICON_SIZE / w.max(h) as f32;
        let dst =
            egui::Rect::from_center_size(center, egui::vec2(w as f32 * scale, h as f32 * scale));
        painter.image(
            icon.id(),
            dst,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

const QUEST_ICON_SIZE: f32 = 68.0;

fn pane(ui: &mut egui::Ui, heading: &str, f: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(d::CARD)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(heading).size(18.0).strong());
            f(ui);
        });
}

fn text_field(ui: &mut egui::Ui, label: &str, value: Option<&str>, key: Option<&str>) {
    if let Some(text) = value {
        ui.strong(label);
        ui.add(egui::Label::new(text).selectable(true));
    } else if key.is_some() {
        d::small(ui, format!("{label}: Kein Spieltext gefunden"), d::MUTED);
    }
}
