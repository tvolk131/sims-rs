//! Lot-side routing for the help reader.

use super::*;
use sims_ui::frame::Frame;
use sims_ui::help::{HelpDialog, Key, Topic};

impl Game {
    pub fn help_dialog(&self) -> Option<&HelpDialog> {
        self.help_dialog.as_ref().filter(|dialog| dialog.is_open())
    }

    pub(super) fn open_help(&mut self) -> Outcome {
        if self.has_dialog()
            || self.coop_lobby.is_open()
            || self.buy_dragging.is_some()
            || self.build_drag.is_some()
        {
            return Outcome::default();
        }
        let dialog = self.help_dialog.get_or_insert_with(|| {
            let topics = if self.open_pack_mode {
                Vec::new()
            } else {
                Topic::load(self.hud.install(), US_ENGLISH).unwrap_or_default()
            };
            HelpDialog::new(topics, self.hud.ok_label(), &self.hud.art)
        });
        dialog.open();
        let _ = self.release_background_captures();
        self.close_menu();
        self.hud.close_camera_strip();
        self.hud.dismiss_help();
        self.camera_pan = None;
        self.edge_scroll_rem = None;
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    pub(super) fn close_help(&mut self) -> Outcome {
        if let Some(dialog) = &mut self.help_dialog {
            dialog.close();
        }
        self.pace.restart();
        self.sync_do_modal();
        Outcome::redraw()
    }

    pub fn help_key(&mut self, key: Key) -> bool {
        self.help_dialog
            .as_mut()
            .is_some_and(|dialog| dialog.is_open() && dialog.key(key))
    }

    pub fn help_wheel(&mut self, delta: f64) -> bool {
        let lines = match delta {
            y if y > 0.0 => -3,
            y if y < 0.0 => 3,
            _ => return false,
        };
        self.help_dialog.as_mut().is_some_and(|dialog| {
            dialog.is_open() && dialog.wheel(lines, self.pointer, self.view.size, &self.hud.art)
        })
    }

    pub(super) fn draw_help_dialog(&mut self) {
        let Some(dialog) = self.help_dialog.as_mut().filter(|dialog| dialog.is_open()) else {
            return;
        };
        let width = self.canvas.width as u32;
        let height = self.canvas.height as u32;
        self.canvas.color =
            match Frame::from_packed(width, height, std::mem::take(&mut self.canvas.color)) {
                Ok(mut frame) => {
                    dialog.draw(&mut frame, &self.hud.art);
                    frame.into_packed()
                }
                Err(pixels) => pixels,
            };
    }
}
