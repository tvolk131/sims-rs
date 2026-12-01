//! Lot-side routing for the Budget dialog (`cWinBudgetDlg`): opened by a
//! press on the control panel's funds box, modal while it is open.

use super::*;
use sims_ui::budget::{BudgetDialog, Figures, Strings};
use sims_ui::frame::Frame;

impl Game {
    /// The Budget dialog, while it is open.
    pub fn budget_dialog(&self) -> Option<&BudgetDialog> {
        self.budget_dialog.as_ref()
    }

    /// Whether the Budget dialog is open.
    pub fn budget_open(&self) -> bool {
        self.budget_dialog.is_some()
    }

    /// Whether the original's panel would open the dialog now
    /// (`0x53a757..0x53a77e`): global 32 (the edit budget) is 0 and the lot
    /// is residential (`0x40745f`).
    ///
    /// Never in co-op: the original's dialog holds the lot (`0x4d3d98(1)`),
    /// and a shared lot runs on for every player, so the dialog would show
    /// a held pause button over a running lot and stale figures.
    pub(super) fn budget_enabled(&self) -> bool {
        !self.coop.is_active_or_starting()
            && self.lot.residential()
            && self.lot.world().globals.get(32).copied().unwrap_or(0) == 0
    }

    /// Closes the dialog once co-op is starting or running
    /// ([`Game::budget_enabled`]).
    pub(super) fn close_budget_for_coop(&mut self) {
        if self.budget_dialog.is_some() && self.coop.is_active_or_starting() {
            let _ = self.close_budget();
        }
    }

    /// `0x53a757..0x53a897`: sounds `UI_whoosh`, builds the dialog from the
    /// world as it is, and runs it modally with the pause button held
    /// (`0x4d3d98(1)`, [`Game::modal_reader_open`]). Nothing happens while
    /// the original would not open it ([`Game::budget_enabled`]), or while
    /// another modal is open.
    pub(super) fn open_budget(&mut self) -> Outcome {
        // A Buy or Build drag that still holds the pointer (its release
        // missed) is left alone: ending it here would change the lot.
        if self.has_dialog()
            || self.coop_lobby.is_open()
            || !self.budget_enabled()
            || self.buy_dragging.is_some()
            || self.build_drag.is_some()
        {
            return Outcome::default();
        }
        self.ensure_budget_assets();
        let architecture = self.hud.house_tuning().architecture.to_f32();
        // The values as the original's statistics would have stored them,
        // on going to live mode or here (0x416558), without storing them.
        let values = self.hud.lot_values(self.lot.world(), &self.assets);
        let figures = Figures::read(self.lot.world(), values, architecture);
        let strings = self.budget_strings.clone().unwrap_or_default();
        let art = self.budget_art.as_ref().unwrap_or(&self.hud.art);
        self.budget_dialog = Some(BudgetDialog::new(&strings, figures, art));
        let _ = self.release_background_captures();
        self.hud.play(crate::hud::WHOOSH);
        self.flush_hud_sounds();
        self.hud.dismiss_help();
        self.camera_pan = None;
        self.edge_scroll_rem = None;
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    /// Closes the dialog (`0x5da5ce` after the modal loop), releasing the
    /// pause button.
    pub(super) fn close_budget(&mut self) -> Outcome {
        if self.budget_dialog.take().is_none() {
            return Outcome::default();
        }
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    /// Reads the dialog's strings and art once: from the install, or the
    /// clean-room art without one.
    fn ensure_budget_assets(&mut self) {
        if self.budget_strings.is_none() {
            let strings = if self.open_pack_mode {
                Strings::default()
            } else {
                Strings::load(self.hud.install(), US_ENGLISH).unwrap_or_default()
            };
            self.budget_strings = Some(strings);
        }
        if self.budget_art.is_none() {
            let art = if self.open_pack_mode {
                Some(sims_ui::budget::clean_room_art())
            } else {
                UiGraphics::open(self.hud.install())
                    .ok()
                    .and_then(|ui| sims_ui::budget::load_art(&ui, US_ENGLISH).ok())
            };
            self.budget_art = art;
        }
    }

    pub(super) fn draw_budget_dialog(&mut self) {
        let Some(dialog) = self.budget_dialog.as_ref() else {
            return;
        };
        let art = self.budget_art.as_ref().unwrap_or(&self.hud.art);
        let width = self.canvas.width as u32;
        let height = self.canvas.height as u32;
        self.canvas.color =
            match Frame::from_packed(width, height, std::mem::take(&mut self.canvas.color)) {
                Ok(mut frame) => {
                    dialog.draw(&mut frame, art);
                    frame.into_packed()
                }
                Err(pixels) => pixels,
            };
    }

    /// A press while the dialog is open: the OK button holds and clicks;
    /// anything else, on the dialog or off it, does nothing.
    pub(super) fn budget_press(&mut self, point: [i32; 2]) -> Outcome {
        let size = self.view.size;
        let Some(dialog) = self.budget_dialog.as_mut() else {
            return Outcome::default();
        };
        self.pointer = Some(point);
        let redraw = dialog.press(point, size);
        if dialog.take_click() {
            self.hud.play(crate::hud::CLICK);
            self.flush_hud_sounds();
        }
        Outcome {
            redraw,
            ..Outcome::default()
        }
    }

    /// A release while the dialog is open: closes it for a click of OK
    /// (`0x502c8f`, close 0x10).
    pub(super) fn budget_release(&mut self, point: Option<[i32; 2]>) -> Outcome {
        let size = self.view.size;
        let Some(dialog) = self.budget_dialog.as_mut() else {
            return Outcome::default();
        };
        if point.is_some() {
            self.pointer = point;
        }
        if dialog.release(point, size) {
            self.close_budget()
        } else {
            Outcome::redraw()
        }
    }

    /// Whether a Game-drawn reader that holds the simulation the way
    /// `cGZWinMgr::DoModal` does is open: Help Topics or the Budget dialog.
    pub(super) fn modal_reader_open(&self) -> bool {
        self.help_dialog().is_some()
            || self.budget_dialog.is_some()
            || self.edit_bio_dialog.is_some()
    }
}
