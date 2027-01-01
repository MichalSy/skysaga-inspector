//! Relative Kamerasteuerung nur für die Dauer eines Tastendrucks in der 3D-Fläche.
use eframe::egui::{
    Context, CursorGrab, CursorIcon, Key, PointerButton, Pos2, Response, Vec2,
    ViewportCommand as Cmd,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn mode(frame: &eframe::Frame) -> CursorGrab {
    // winit unterstützt unter X11 und Windows nur Confined. Wayland braucht
    // Locked, damit der Compositor relative Bewegung auch am Rand liefert.
    match frame.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Wayland(_) | RawWindowHandle::AppKit(_)) => CursorGrab::Locked,
        _ => CursorGrab::Confined,
    }
}

struct Capture {
    button: PointerButton,
    origin: Pos2,
}

#[derive(Default)]
pub(super) struct MouseLook(Option<Capture>);

impl MouseLook {
    pub fn release(&mut self, ctx: &Context) {
        if let Some(press) = self.0.take() {
            // Wayland liest die Zielposition beim Aufheben von Locked.
            // Bei einem Fokuswechsel den Zeiger der anderen App in Ruhe lassen.
            if ctx.input(|i| i.focused) {
                ctx.send_viewport_cmd(Cmd::CursorPosition(press.origin));
            }
            ctx.send_viewport_cmd(Cmd::CursorGrab(CursorGrab::None));
            ctx.send_viewport_cmd(Cmd::CursorVisible(true));
            ctx.set_cursor_icon(CursorIcon::Default);
        }
    }

    pub fn update(&mut self, area: &Response, mode: CursorGrab, enabled: bool) -> Vec2 {
        let ctx = &area.ctx;
        if !enabled || ctx.input(|i| !i.focused || i.key_pressed(Key::Escape)) {
            self.release(ctx);
            return Vec2::ZERO;
        }
        let center = area.rect.center();
        let delta = if let Some(press) = &self.0 {
            if !ctx.input(|i| i.pointer.button_down(press.button)) {
                self.release(ctx);
                return Vec2::ZERO;
            }
            let (motion, cursor) = ctx.input(|i| (i.pointer.motion(), i.pointer.latest_pos()));
            if mode == CursorGrab::Confined
                && cursor.is_some_and(|p| p.distance(center) * ctx.pixels_per_point() > 0.8)
            {
                ctx.send_viewport_cmd(Cmd::CursorPosition(center));
            }
            // Relative Geräteereignisse enthalten keine künstliche Bewegung
            // durch das Zentrieren. Der erste Frame gehört noch dem Anklicken.
            motion.unwrap_or_default()
        } else {
            if area.hovered() {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
            let press = ctx.input(|i| {
                let origin = i.pointer.press_origin()?;
                [PointerButton::Primary, PointerButton::Secondary]
                    .into_iter()
                    .find(|&b| i.pointer.button_pressed(b) && i.pointer.button_down(b))
                    .map(|button| Capture { button, origin })
            });
            let Some(press) =
                press.filter(|p| area.contains_pointer() && area.rect.contains(p.origin))
            else {
                return Vec2::ZERO;
            };
            self.0 = Some(press);
            ctx.send_viewport_cmd(Cmd::CursorGrab(mode));
            ctx.send_viewport_cmd(Cmd::CursorPosition(center));
            ctx.send_viewport_cmd(Cmd::CursorVisible(false));
            Vec2::ZERO
        };
        ctx.set_cursor_icon(CursorIcon::None);
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{self, Event, RawInput, Rect, Sense, pos2, vec2};

    #[test]
    fn only_relative_motion_turns_and_capture_ends_on_release_or_focus_loss() {
        let ctx = Context::default();
        let mut mouse = MouseLook::default();
        let mut frame = |events: Vec<Event>, focused| {
            let input = RawInput {
                focused,
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
                ..Default::default()
            };
            let mut delta = Vec2::ZERO;
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response =
                        ui.allocate_response(ui.available_size(), Sense::click_and_drag());
                    delta = mouse.update(&response, CursorGrab::Confined, true);
                });
            });
            let commands = out.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone();
            (delta, out.platform_output.cursor_icon, commands)
        };
        let start = pos2(100., 120.);
        let center = pos2(300., 200.);
        let button = |pressed| Event::PointerButton {
            pos: if pressed { start } else { center },
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![Event::PointerMoved(start)], true);
        let (delta, icon, commands) = frame(vec![button(true)], true);
        assert_eq!(delta, Vec2::ZERO);
        assert_eq!(icon, CursorIcon::None);
        assert!(commands.contains(&Cmd::CursorGrab(CursorGrab::Confined)));
        assert!(commands.contains(&Cmd::CursorPosition(center)));
        assert!(commands.contains(&Cmd::CursorVisible(false)));
        let (delta, _, _) = frame(vec![Event::PointerMoved(center)], true);
        assert_eq!(delta, Vec2::ZERO);
        let raw = vec2(16., -2.);
        let (delta, _, commands) = frame(
            vec![
                Event::PointerMoved(center + vec2(65., 3.)),
                Event::MouseMoved(raw),
            ],
            true,
        );
        assert_eq!(delta, raw);
        assert!(commands.contains(&Cmd::CursorPosition(center)));
        let (_, _, commands) = frame(vec![button(false)], true);
        assert!(commands.contains(&Cmd::CursorPosition(start)));
        assert!(commands.contains(&Cmd::CursorGrab(CursorGrab::None)));
        assert!(commands.contains(&Cmd::CursorVisible(true)));
        let mut secondary = button(true);
        if let Event::PointerButton { button, .. } = &mut secondary {
            *button = PointerButton::Secondary;
        }
        let (_, _, commands) = frame(vec![Event::PointerMoved(start), secondary], true);
        assert!(commands.contains(&Cmd::CursorVisible(false)));
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        let (delta, _, commands) = frame(vec![escape, Event::MouseMoved(raw)], true);
        assert_eq!(delta, Vec2::ZERO);
        assert!(commands.contains(&Cmd::CursorGrab(CursorGrab::None)));
        assert!(commands.contains(&Cmd::CursorVisible(true)));
        let (delta, _, commands) = frame(vec![Event::MouseMoved(raw)], true);
        assert_eq!(delta, Vec2::ZERO);
        assert!(!commands.contains(&Cmd::CursorVisible(false)));
        frame(
            vec![Event::PointerButton {
                pos: start,
                button: PointerButton::Secondary,
                pressed: false,
                modifiers: Default::default(),
            }],
            true,
        );
        frame(vec![Event::PointerMoved(start), button(true)], true);
        let (_, _, commands) = frame(vec![], false);
        assert!(commands.contains(&Cmd::CursorGrab(CursorGrab::None)));
        assert!(!commands.contains(&Cmd::CursorPosition(start)));
    }
}
