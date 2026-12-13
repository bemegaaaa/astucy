//! The emote wheel (`key.emote`, B by default; bindable on a controller): the player's emotes
//! around the middle of the screen. Hover one and release the key, click it, or press its
//! number; Escape or the key again closes it. The game doesn't pause and nothing is sent to the
//! game server.

use crate::game::{Game, Screen};
use horizon_client::hud::HudBatch;
use horizon_client::menu_style::hud_colour as hex;
use horizon_client::ui_theme::{Face, Ui};
use std::time::{Duration, Instant};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Emotes on the wheel.
pub(in crate::game) const SLOTS: usize = 8;
/// The ring, in GUI pixels from the middle; inside `INNER` nothing is hovered.
const INNER: f32 = 30.0;
const OUTER: f32 = 92.0;
/// Held at least this long, releasing the key plays what is hovered (or closes); a tap leaves the
/// wheel open.
const HOLD: Duration = Duration::from_millis(250);

#[derive(Default)]
pub(in crate::game) struct Wheel {
    opened: Option<Instant>,
    hovered: Option<usize>,
}

/// The slice under a point `(dx, dy)` from the middle (GUI pixels, y down) of a wheel of `n`:
/// slice 0 is straight up, then clockwise. None in the dead middle or past the ring.
pub(in crate::game) fn slice_at(dx: f32, dy: f32, n: usize) -> Option<usize> {
    let r = dx.hypot(dy);
    if n == 0 || r < INNER || r > OUTER * 1.6 {
        return None;
    }
    let turn = std::f32::consts::TAU / n as f32;
    // Clockwise from up, centred on each slice.
    let angle = (dx.atan2(-dy) + turn / 2.0).rem_euclid(std::f32::consts::TAU);
    Some(((angle / turn) as usize).min(n - 1))
}

/// A point at `radius` and `angle` (radians clockwise from up) around `(cx, cy)`.
fn at(cx: f32, cy: f32, radius: f32, angle: f32) -> [f32; 2] {
    [cx + radius * angle.sin(), cy - radius * angle.cos()]
}

impl Game<'_> {
    /// Opens the wheel from play.
    pub(in crate::game) fn open_emote_wheel(&mut self) {
        self.refresh_owned_emotes();
        self.cosmetics.wheel = Wheel {
            opened: Some(Instant::now()),
            hovered: None,
        };
        self.screen = Screen::EmoteWheel;
        self.keys.clear();
        self.left = false;
        self.right = false;
        self.mining = None;
        self.capture(false);
    }

    /// Closes the wheel; `play`: the slice to play first.
    pub(in crate::game) fn close_emote_wheel(&mut self, play: Option<usize>) {
        self.cosmetics.wheel = Wheel::default();
        self.screen = Screen::Playing;
        self.capture(true);
        let id = play.and_then(|i| self.owned_emotes().get(i).map(|e| e.id.clone()));
        if let Some(id) = id {
            self.play_emote(&id);
        }
    }

    /// The emote key let go: a held press plays what is hovered, a tap keeps the wheel open.
    pub(in crate::game) fn emote_wheel_released(&mut self) {
        let held = self
            .cosmetics
            .wheel
            .opened
            .is_some_and(|at| at.elapsed() >= HOLD);
        if held || self.cosmetics.wheel.hovered.is_some() {
            self.close_emote_wheel(self.cosmetics.wheel.hovered);
        }
    }

    /// A window event while the wheel is open: the emote key let go, or a left click. True when
    /// the wheel took it.
    pub(in crate::game) fn emote_wheel_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Released
                    && matches!(event.physical_key, PhysicalKey::Code(key)
                        if self.settings.keys.translate(key) == Some(Ok(KeyCode::KeyB))) =>
            {
                self.emote_wheel_released();
                true
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.emote_wheel_click();
                true
            }
            _ => false,
        }
    }

    /// A click on the wheel: plays the hovered emote, or closes.
    pub(in crate::game) fn emote_wheel_click(&mut self) {
        self.close_emote_wheel(self.cosmetics.wheel.hovered);
    }

    pub(in crate::game) fn draw_emote_wheel(&mut self, batch: &mut HudBatch) {
        horizon_client::widgets::begin_screen(|| {
            horizon_client::widgets::ScreenInfo::new("emote_wheel", "horizon.emote_wheel.title")
        });

        let items: Vec<(String, String, bool)> = self
            .owned_emotes()
            .iter()
            .take(SLOTS)
            .map(|e| {
                let id = e.id.clone();
                let looping = e.emote.as_ref().is_some_and(|em| em.looping);
                (id, String::new(), looping)
            })
            .collect();
        let items: Vec<(String, String, bool)> = items
            .into_iter()
            .map(|(id, _, looping)| {
                let name = self.emote_name(&id);
                (id, name, looping)
            })
            .collect();

        let (w, h) = (batch.width, batch.height);
        let (cx, cy) = (w / 2.0, h / 2.0);
        let n = items.len();

        let (mx, my) = self.cursor;
        self.cosmetics.wheel.hovered = slice_at(mx - cx, my - cy, n);
        let hovered = self.cosmetics.wheel.hovered;

        let t = self
            .cosmetics
            .wheel
            .opened
            .map_or(1.0, |at| (at.elapsed().as_secs_f32() / 0.14).clamp(0.0, 1.0));
        let ease = 1.0 - (1.0 - t).powi(3);
        let scale = 0.86 + 0.14 * ease;
        let a_scale = ease;

        let r_in = 36.0 * scale;
        let r_out = 104.0 * scale;
        let r_rim = 107.0 * scale;

        let atlas = &self.gui.atlas;

        // Subtle dark vignette backdrop
        batch.fill_quad(
            atlas,
            [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]],
            hex(0x05080F, (88.0 * a_scale) as u8),
        );

        // Radial slices + glowing emerald outer rim on hovered slice
        let slices = n.max(1);
        let turn = std::f32::consts::TAU / slices as f32;
        let gap = 0.022;
        for i in 0..slices {
            let is_hov = n > 0 && hovered == Some(i);
            let slice_col = match (n, is_hov) {
                (0, _) => hex(0x0C111A, (190.0 * a_scale) as u8),
                (_, true) => hex(0x132E22, (236.0 * a_scale) as u8),
                _ => hex(0x0C111A, (210.0 * a_scale) as u8),
            };
            let from = i as f32 * turn - turn / 2.0 + gap;
            let span = turn - 2.0 * gap;
            for k in 0..16 {
                let (a0, a1) = (
                    from + span * k as f32 / 16.0,
                    from + span * (k + 1) as f32 / 16.0,
                );
                batch.fill_quad(
                    atlas,
                    [
                        at(cx, cy, r_in, a0),
                        at(cx, cy, r_out, a0),
                        at(cx, cy, r_out, a1),
                        at(cx, cy, r_in, a1),
                    ],
                    slice_col,
                );
                if is_hov {
                    batch.fill_quad(
                        atlas,
                        [
                            at(cx, cy, r_out, a0),
                            at(cx, cy, r_rim, a0),
                            at(cx, cy, r_rim, a1),
                            at(cx, cy, r_out, a1),
                        ],
                        hex(0x22C55E, (255.0 * a_scale) as u8),
                    );
                    batch.fill_quad(
                        atlas,
                        [
                            at(cx, cy, r_in - 1.5, a0),
                            at(cx, cy, r_in, a0),
                            at(cx, cy, r_in, a1),
                            at(cx, cy, r_in - 1.5, a1),
                        ],
                        hex(0x4ADE80, (200.0 * a_scale) as u8),
                    );
                }
            }
        }

        // Smooth circular center hub
        let hub_r = r_in - 3.0;
        let hub_ring = r_in - 1.5;
        let ring_col = if hovered.is_some() {
            hex(0x22C55E, (175.0 * a_scale) as u8)
        } else {
            hex(0xFFFFFF, (56.0 * a_scale) as u8)
        };
        for k in 0..32 {
            let a0 = std::f32::consts::TAU * k as f32 / 32.0;
            let a1 = std::f32::consts::TAU * (k + 1) as f32 / 32.0;
            batch.fill_quad(
                atlas,
                [
                    [cx, cy],
                    at(cx, cy, hub_r, a0),
                    at(cx, cy, hub_r, a1),
                    [cx, cy],
                ],
                hex(0x090D14, (238.0 * a_scale) as u8),
            );
            batch.fill_quad(
                atlas,
                [
                    at(cx, cy, hub_r, a0),
                    at(cx, cy, hub_ring, a0),
                    at(cx, cy, hub_ring, a1),
                    at(cx, cy, hub_r, a1),
                ],
                ring_col,
            );
        }

        // Vector UI layer: crisp keycaps, short slice labels, center hub text & bottom hint pill
        let mut ui = Ui::new(atlas, batch, self.cursor);
        let k = ui.batch.scale / ui.density;
        let ucx = cx * k;
        let ucy = cy * k;
        let r_lbl = (r_in + r_out) * 0.52 * k;

        for (i, (_, name, _)) in items.iter().enumerate() {
            let is_hov = hovered == Some(i);
            let [lx, ly] = at(ucx, ucy, r_lbl, i as f32 * turn);

            // Keycap [1..8]
            let kw = 14.0_f32;
            let kx = lx - kw * 0.5;
            let ky = ly - 14.0;
            ui.rounded(
                kx,
                ky,
                kw,
                14.0,
                4.0,
                if is_hov {
                    hex(0x22C55E, (255.0 * a_scale) as u8)
                } else {
                    hex(0x161D2A, (220.0 * a_scale) as u8)
                },
            );
            if !is_hov {
                ui.border(kx, ky, kw, 14.0, 4.0, hex(0xFFFFFF, (32.0 * a_scale) as u8));
            }
            ui.text_centered(
                Face::SemiBold,
                8.5,
                lx,
                ky + 1.5,
                if is_hov {
                    hex(0x04140A, (255.0 * a_scale) as u8)
                } else {
                    hex(0x94A3B8, (240.0 * a_scale) as u8)
                },
                &format!("{}", i + 1),
            );

            // Crisp short emote name
            let short: String = name.chars().take(12).collect();
            ui.text_centered(
                Face::SemiBold,
                9.5,
                lx,
                ly + 2.5,
                if is_hov {
                    hex(0xFFFFFF, (255.0 * a_scale) as u8)
                } else {
                    hex(0xCBD5E1, (240.0 * a_scale) as u8)
                },
                &short,
            );
        }

        // Center hub title & badge
        if let Some(i) = hovered
            && let Some((_, name, looping)) = items.get(i)
        {
            let short_hub: String = name.chars().take(14).collect();
            ui.text_centered(
                Face::SemiBold,
                11.0,
                ucx,
                ucy - 12.0,
                hex(0xFFFFFF, (255.0 * a_scale) as u8),
                &short_hub,
            );
            let tag = if *looping { "DANCE" } else { "EMOTE" };
            let tw = ui.measure(Face::Medium, 7.5, tag) + 10.0;
            ui.rounded(
                ucx - tw * 0.5,
                ucy + 4.0,
                tw,
                13.0,
                4.0,
                hex(0x22C55E, (55.0 * a_scale) as u8),
            );
            ui.text_centered(
                Face::SemiBold,
                7.5,
                ucx,
                ucy + 5.0,
                hex(0x4ADE80, (255.0 * a_scale) as u8),
                tag,
            );
        } else if n == 0 {
            ui.text_centered(
                Face::Medium,
                10.0,
                ucx,
                ucy - 6.0,
                hex(0x94A3B8, (230.0 * a_scale) as u8),
                "EMPTY",
            );
        } else {
            ui.text_centered(
                Face::SemiBold,
                11.0,
                ucx,
                ucy - 11.0,
                hex(0xE2E8F0, (245.0 * a_scale) as u8),
                "DANCES",
            );
            ui.text_centered(
                Face::Medium,
                9.0,
                ucx,
                ucy + 3.0,
                hex(0x64748B, (230.0 * a_scale) as u8),
                "1 – 8",
            );
        }

        // Bottom floating glass hint pill
        let hint = "Click or Release [B]  ·  1–8  ·  Esc";
        let hw = ui.measure(Face::Medium, 9.5, hint) + 22.0;
        let hy = ucy + r_out * k + 14.0;
        ui.rounded(
            ucx - hw * 0.5,
            hy,
            hw,
            21.0,
            7.0,
            hex(0x0B1018, (215.0 * a_scale) as u8),
        );
        ui.border(
            ucx - hw * 0.5,
            hy,
            hw,
            21.0,
            7.0,
            hex(0xFFFFFF, (28.0 * a_scale) as u8),
        );
        ui.text_centered(
            Face::Medium,
            9.5,
            ucx,
            hy + 4.0,
            hex(0x94A3B8, (240.0 * a_scale) as u8),
            hint,
        );

        ui.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_go_clockwise_from_the_top_with_a_dead_middle() {
        // Eight slices: up, up-right, right... each centred on its direction.
        assert_eq!(slice_at(0.0, -60.0, 8), Some(0));
        assert_eq!(slice_at(42.0, -42.0, 8), Some(1));
        assert_eq!(slice_at(60.0, 0.0, 8), Some(2));
        assert_eq!(slice_at(0.0, 60.0, 8), Some(4));
        assert_eq!(slice_at(-60.0, 0.0, 8), Some(6));
        // Just left of up is still the top slice; a bit more is the last.
        assert_eq!(slice_at(-10.0, -60.0, 8), Some(0));
        assert_eq!(slice_at(-35.0, -60.0, 8), Some(7));
        // The middle and far away: nothing. No emotes: nothing.
        assert_eq!(slice_at(5.0, 5.0, 8), None);
        assert_eq!(slice_at(0.0, -400.0, 8), None);
        assert_eq!(slice_at(0.0, -60.0, 0), None);
        // Two: top and bottom halves.
        assert_eq!(slice_at(50.0, -10.0, 2), Some(0));
        assert_eq!(slice_at(50.0, 10.0, 2), Some(1));
    }
}
