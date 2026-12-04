//! The notice a destination picker's map opens for a lot the trip cannot
//! go to, over the picker.

use super::*;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

/// The notice's title and body: the first two strings of
/// `GameData/UIText.iff` `STR# id` in US English, each empty when the
/// install lacks it.
fn refusal_strings(install: &Install, id: u16) -> (String, String) {
    let table = install
        .file("GameData/UIText.iff")
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| {
            let scanned = Iff::scan_types(&bytes, &[*b"STR#"]).ok()?;
            let chunk = scanned.all(b"STR#").find(|c| c.id == id)?;
            StringTable::parse(&chunk.data).ok()
        });
    let entry = |i: usize| {
        table
            .as_ref()
            .and_then(|t| t.get(i, sims_content::ui_graphics::US_ENGLISH))
            .unwrap_or_default()
            .to_owned()
    };
    (entry(0), entry(1))
}

impl Game {
    /// Whether a notice is up over the open destination picker: the map's
    /// message box for a lot the trip cannot go to
    /// ([`DestinationPickerAction::Refused`]), or any other notice shown
    /// while the picker is open. It is drawn above the picker and takes the
    /// pointer and the keys before it, the picker staying open under it,
    /// as the box's `DoModal` (`0x5dab4b`) runs inside the picker's.
    pub fn picker_notice_open(&self) -> bool {
        self.destination_picker.is_some() && self.hud.has_ui_dialog()
    }

    /// The open notice's title and body, if a notice is up over the
    /// destination picker ([`Game::picker_notice_open`]).
    pub fn picker_notice(&self) -> Option<(&str, &str)> {
        if !self.picker_notice_open() {
            return None;
        }
        self.hud
            .ui_dialog_message()
            .map(|m| (m.title.as_str(), m.text.as_str()))
    }

    /// Opens the notice for `refusal` over the picker. Silent: nothing in
    /// the box's path (`0x4f6956`, `0x5e5271`, its window methods) plays a
    /// sound as it opens. Its buttons are hovered from where the pointer
    /// is now, not where the HUD last saw it: the moves since went to the
    /// picker.
    pub(super) fn open_picker_notice(&mut self, refusal: LotRefusal) {
        let (title, body) = refusal_strings(self.hud.install(), refusal.strings_id());
        self.picker_refusal = Some((title.clone(), body.clone()));
        self.hud.open_notice_dialog(title, body, self.view.size);
        let _ = self.hud.hover_dialog(self.pointer);
    }

    /// Closes the destination picker, and the notice its map opened if it
    /// is still up: the box lives inside the picker's modal loop, so it
    /// never outlasts the picker (a co-op peer's answer, a new panel).
    pub(super) fn close_destination_picker(&mut self) {
        self.destination_picker = None;
        let Some((title, body)) = self.picker_refusal.take() else {
            return;
        };
        let up = self.hud.ui_dialog_kind() == Some(OptionsDialog::Notice)
            && self
                .hud
                .ui_dialog_message()
                .is_some_and(|m| m.title == title && m.text == body);
        if up {
            let _ = self.hud.release_dialog(None);
            let _ = self.hud.take_ui_dialog_answer(0);
        }
    }

    /// Draws a notice up over the destination picker after the picker
    /// ([`Hud::set_dialog_over_overlay`]).
    pub(super) fn draw_picker_notice(&mut self) {
        let _ = self.hud.draw_dialog_over(&mut self.canvas, self.clock_us);
    }

    /// A press at `point` while a notice is up over the picker: the notice
    /// takes it ([`Hud::press`]'s dialog branch), the picker none.
    pub(super) fn picker_notice_press(&mut self, point: [i32; 2]) -> Outcome {
        self.pointer = Some(point);
        let _ = self
            .hud
            .press(point, self.lot.world(), self.lot.residential());
        self.flush_hud_sounds();
        Outcome::redraw()
    }

    /// A release at `point` (`None`: the pointer left) while a notice is up
    /// over the picker: its button answers if the press was on it.
    pub(super) fn picker_notice_release(&mut self, point: Option<[i32; 2]>) -> Outcome {
        if point.is_some() {
            self.pointer = point;
        }
        let (released, command) = self.hud.release_dialog(point);
        if let Some(command) = command {
            let outcome = self.command(command, None);
            let sounds = self.hud.take_sounds();
            self.keep_sounds(sounds);
            return outcome;
        }
        Outcome {
            redraw: released,
            ..Outcome::default()
        }
    }
}
