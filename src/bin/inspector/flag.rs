use eframe::egui::{self, Color32 as C, Painter, Rect, Shape, Stroke, pos2, vec2};
use skysaga_inspector::original_locale::Locale;

pub fn show(ui: &mut egui::Ui, locale: Locale) {
    let (r, response) = ui.allocate_exact_size(vec2(26.0, 17.0), egui::Sense::hover());
    paint(ui.painter(), r, Some(locale));
    response.on_hover_text(locale.label());
}

pub fn paint(p: &Painter, r: Rect, locale: Option<Locale>) {
    let p = p.with_clip_rect(r);
    let rgb = C::from_rgb;
    let red = rgb(211, 32, 47);
    let white = rgb(250, 250, 250);
    let blue = rgb(30, 68, 153);
    let at = |x: f32, y: f32| r.min + vec2(r.width() * x, r.height() * y);
    let block =
        |x, y, xx, yy, color| p.rect_filled(Rect::from_min_max(at(x, y), at(xx, yy)), 0.0, color);
    let h = |colors: &[C]| {
        let n = colors.len() as f32;
        for (i, &c) in colors.iter().enumerate() {
            block(0.0, i as f32 / n, 1.0, (i + 1) as f32 / n, c);
        }
    };
    let v = |colors: &[C]| {
        let n = colors.len() as f32;
        for (i, &c) in colors.iter().enumerate() {
            block(i as f32 / n, 0.0, (i + 1) as f32 / n, 1.0, c);
        }
    };
    match locale {
        Some(Locale::De) => h(&[C::BLACK, red, rgb(255, 205, 38)]),
        Some(Locale::Fr) => v(&[blue, white, red]),
        Some(Locale::It) => v(&[rgb(0, 144, 85), white, red]),
        Some(Locale::Ro) => v(&[blue, rgb(255, 208, 0), red]),
        Some(Locale::Pl) => h(&[white, rgb(214, 31, 69)]),
        Some(Locale::Es) => {
            block(0.0, 0.0, 1.0, 1.0, rgb(185, 24, 39));
            block(0.0, 0.25, 1.0, 0.75, rgb(255, 198, 30));
            block(0.24, 0.39, 0.33, 0.62, rgb(169, 35, 55));
        }
        Some(Locale::Pt) => {
            block(0.0, 0.0, 1.0, 1.0, rgb(208, 21, 31));
            block(0.0, 0.0, 0.4, 1.0, rgb(0, 112, 64));
            p.circle_filled(at(0.4, 0.5), r.height() * 0.25, rgb(253, 219, 44));
            block(0.355, 0.37, 0.445, 0.60, red);
            block(0.377, 0.41, 0.424, 0.55, white);
        }
        Some(Locale::En) => {
            block(0.0, 0.0, 1.0, 1.0, rgb(15, 38, 92));
            for line in [[at(0.0, 0.0), at(1.0, 1.0)], [at(1.0, 0.0), at(0.0, 1.0)]] {
                p.line_segment(line, Stroke::new(r.height() * 0.20, white));
                p.line_segment(line, Stroke::new(r.height() * 0.075, red));
            }
            block(0.0, 0.33, 1.0, 0.67, white);
            block(0.38, 0.0, 0.62, 1.0, white);
            block(0.0, 0.40, 1.0, 0.60, red);
            block(0.43, 0.0, 0.57, 1.0, red);
        }
        Some(Locale::Ko) => {
            block(0.0, 0.0, 1.0, 1.0, white);
            let c = r.center();
            let radius = r.height() * 0.24;
            let half = |start: f32| {
                (0..=16)
                    .map(|i| {
                        let a = start + std::f32::consts::PI * i as f32 / 16.0;
                        c + radius * vec2(a.cos(), a.sin())
                    })
                    .collect()
            };
            p.add(Shape::convex_polygon(half(0.0), blue, Stroke::NONE));
            p.add(Shape::convex_polygon(
                half(std::f32::consts::PI),
                red,
                Stroke::NONE,
            ));
            p.circle_filled(c - vec2(radius * 0.5, 0.0), radius * 0.5, red);
            p.circle_filled(c + vec2(radius * 0.5, 0.0), radius * 0.5, blue);
            for (x, y, slope, pattern) in [
                (0.23, 0.24, -1.0, 0b000),
                (0.77, 0.24, 1.0, 0b101),
                (0.23, 0.76, 1.0, 0b010),
                (0.77, 0.76, -1.0, 0b111),
            ] {
                let direction = vec2(r.width() * 0.057, r.height() * 0.105 * slope);
                for j in 0..3 {
                    let center =
                        at(x, y) + vec2(-direction.y, direction.x) * (j as f32 - 1.0) * 0.55;
                    let width = r.height() * 0.05;
                    if pattern & (1 << j) == 0 {
                        p.line_segment(
                            [center - direction, center + direction],
                            Stroke::new(width, C::BLACK),
                        );
                    } else {
                        for s in [-1.0, 1.0] {
                            p.line_segment(
                                [center + direction * s * 0.25, center + direction * s],
                                Stroke::new(width, C::BLACK),
                            );
                        }
                    }
                }
            }
        }
        None => {
            let color = super::design::MUTED;
            let y = r.center().y;
            p.line_segment(
                [pos2(r.left() + 5.0, y), pos2(r.right() - 5.0, y)],
                Stroke::new(1.5_f32, color),
            );
        }
    }
}
