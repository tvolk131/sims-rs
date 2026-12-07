//! The Options and notice dialogs, and typing, editing and pressing in a dialog.

use super::*;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

/// How long a key's press holds a simulation dialog's button down before
/// it comes up and answers (`0x5248a8`: `0x5daf06(dialog, 0xc8, 0)`).
pub(crate) const KEY_PRESS_US: u64 = 200_000;

/// A key's press of a simulation dialog's button (`0x524968` → `0x524928`
/// → `0x5248a8`): the button stays down until a 200 ms timer, pumped by
/// the idle pass that also draws, brings it up, and its coming up answers
/// (`+0xf4`). `due_us` is set by the host's clock when the key is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyPress {
    caller: u16,
    button: u8,
    due_us: Option<u64>,
}

/// When 1.91 was built (`__DATE__`, `__TIME__`), the last line of the `v`
/// key's notice (0x4d104b).
const BUILD_DATE: &str = "Oct 12 2005, 14:31:23";

/// The `v` notice's title and product line: `GameData/UIText.iff` `STR# 154`
/// entries 11 and 10. The title falls back to "Build Version"; the product
/// line is None without the table.
pub(super) fn build_version_strings(install: &Install) -> (String, Option<String>) {
    let table = install
        .file("GameData/UIText.iff")
        .ok()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| {
            let scanned = Iff::scan_types(&bytes, &[*b"STR#"]).ok()?;
            let chunk = scanned
                .all(b"STR#")
                .find(|c| c.id == sims_ui::album::MISC_STRINGS)?;
            StringTable::parse(&chunk.data).ok()
        });
    let entry = |i: usize| {
        table
            .as_ref()
            .and_then(|t| t.get(i, US_ENGLISH))
            .map(str::to_owned)
    };
    let title = entry(11)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Build Version".to_owned());
    (title, entry(10))
}

impl Hud {
    /// Opens a UI-owned Options confirmation dialog using the install's
    /// `UIText.iff STR# 153` strings and `STR# 142` OK/Yes/No/Cancel labels
    /// (`cWinOptions::OnCommand`, `0x516809..0x516883`, `0x5170f0..0x517136`,
    /// `0x517c03 -> 0x50d68a`, `0x4f290d`, `0x4f1a11`, `0x4f25b4`).
    ///
    /// - Edit-mode save cards (`0x517c21`: `[lot + 0x50] == 1`) build the
    ///   dedicated `cWinEditLotInfo` layout (`PopupInfoTiles.bmp` `3008` +
    ///   `SAVE_CARD` `4994` + editable Lot Name & Lot Description fields).
    /// - Ordinary confirmations (`0x4f290d`, `0x4f1a11`, `0x4f25b4`) use
    ///   `cTSWinGenDlg` (`FrameStyle::Generic`, slot 5 → `PopupInfoTiles.bmp`
    ///   `3008` at `0x5e5441`, `396×135` for 3-button Neighborhood Save prompts).
    ///
    /// Immediately lays out the dialog against `view_size` so pointer hit
    /// testing and modal blocking apply before the next frame draws.
    pub fn open_options_dialog(
        &mut self,
        kind: OptionsDialog,
        view_size: [i32; 2],
        lot_name: &str,
        lot_description: &str,
    ) {
        let ok = self.labels.get(1).to_owned();
        let yes = self.labels.get(3).to_owned();
        let no = self.labels.get(4).to_owned();
        let cancel = self.labels.get(2).to_owned();
        let save_card = self.art.image(options::id::SAVE_CARD).cloned();
        let message = match kind {
            OptionsDialog::SaveCardSave => {
                Message::save_card(lot_name, lot_description, None, vec![ok], save_card)
            }
            OptionsDialog::SaveCardQuit
            | OptionsDialog::SaveCardNeighborhood
            | OptionsDialog::SaveCardResetTutorial => {
                // `0x50dcc8..0x50dcec`: 3-button Save Card loads `STR# 153`
                // 1-based entry 5 (`confirm_save.1`) and draws it centered
                // above the buttons (`0x50dfb2..0x50e056`).
                Message::save_card(
                    lot_name,
                    lot_description,
                    Some(self.options_texts.confirm_save.1.clone()),
                    vec![yes, no, cancel],
                    save_card,
                )
            }
            OptionsDialog::ConfirmQuit => Message::confirm(
                self.options_texts.confirm_quit.0.clone(),
                self.options_texts.confirm_quit.1.clone(),
                vec![yes, no],
            )
            .with_frame(dialog::FrameStyle::Generic),
            OptionsDialog::ConfirmSaveBeforeQuit => Message::confirm(
                self.options_texts.confirm_save_before_quit.0.clone(),
                self.options_texts.confirm_save_before_quit.1.clone(),
                vec![yes, no, cancel],
            )
            .with_frame(dialog::FrameStyle::Generic),
            OptionsDialog::ConfirmSaveBeforeNeighborhood
            | OptionsDialog::ConfirmSaveBeforeResetTutorial => Message::confirm(
                self.options_texts.confirm_save.0.clone(),
                self.options_texts.confirm_save.1.clone(),
                vec![yes, no, cancel],
            )
            .with_frame(dialog::FrameStyle::Generic),
            OptionsDialog::ConfirmResetTutorial => Message::confirm(
                self.options_texts.confirm_reset_tutorial.0.clone(),
                self.options_texts.confirm_reset_tutorial.1.clone(),
                vec![yes, no],
            )
            .with_frame(dialog::FrameStyle::Generic),
            OptionsDialog::Notice | OptionsDialog::SpecialBook => {
                Message::notice("", "", ok).with_frame(dialog::FrameStyle::Generic)
            }
        };
        self.dialog_state = DialogState::for_message(&message);
        self.cover_anchored_dialog();
        self.dialog_view_size = Some(view_size);
        self.dialog = self.lay_out_dialog(view_size, &message);
        self.ui_dialog = Some((kind, message));
        self.start_dialog_fade();
        self.menu = None;
        self.close_camera_strip();
    }

    /// Opens a native Sims 1 modal notice dialog (`cTSWinMsgBox`, OK button)
    /// for genuine user-facing errors or confirmations (e.g., save error,
    /// travel unavailable, co-op error, or strict lot halt).
    pub fn open_notice_dialog(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        view_size: [i32; 2],
    ) {
        let ok = self.labels.get(1).to_owned();
        let message = Message::notice(title, body, ok).with_frame(dialog::FrameStyle::Generic);
        self.dialog_state = DialogState::for_message(&message);
        self.cover_anchored_dialog();
        self.dialog_view_size = Some(view_size);
        self.dialog = self.lay_out_dialog(view_size, &message);
        self.ui_dialog = Some((OptionsDialog::Notice, message));
        self.start_dialog_fade();
        self.menu = None;
        self.close_camera_strip();
    }

    /// Opens the `v` key's build version notice (0x4d104b): a modal with
    /// one OK button and no timer (0x4f6956 → 0x5e5271), the simulation
    /// held while it is up. Its title is `STR# 154` (`MiscStrings`) entry
    /// 11 ("Build Version", that literal without it), and its text entry
    /// 10, a line break and the date the game was built; without the table
    /// the text is the date alone.
    pub fn open_build_version_notice(&mut self, view_size: [i32; 2]) {
        let (title, product) = build_version_strings(&self.install);
        let body = match product {
            Some(product) => format!("{product}\n{BUILD_DATE}"),
            None => BUILD_DATE.to_owned(),
        };
        self.open_notice_dialog(title, body, view_size);
    }

    /// Opens a native inline reference book modal (`Dialog` kind 12 Spellbook or
    /// kind 15 Cookbook) displaying real caller spell/recipe data until the
    /// player dismisses it with OK / Enter / Escape.
    pub fn open_special_book_dialog(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
        view_size: [i32; 2],
    ) {
        let ok = self.labels.get(1).to_owned();
        let message = Message::notice(title, body, ok).with_frame(dialog::FrameStyle::Popup);
        self.dialog_state = DialogState::for_message(&message);
        self.cover_anchored_dialog();
        self.dialog_view_size = Some(view_size);
        self.dialog = self.lay_out_dialog(view_size, &message);
        self.ui_dialog = Some((OptionsDialog::SpecialBook, message));
        self.start_dialog_fade();
        self.menu = None;
        self.close_camera_strip();
    }

    /// Closes an open `OptionsDialog::SpecialBook` modal without emitting a button command
    /// (used when a co-op peer dismisses the book first or on snapshot restore).
    pub fn close_special_book_dialog(&mut self) {
        if matches!(self.ui_dialog, Some((OptionsDialog::SpecialBook, _))) {
            self.ui_dialog = None;
            self.reshow_covered_message();
        }
    }

    /// After a UI modal closes, shows again the simulation's dialog it
    /// covered, if any, with fresh input state. A non-modal one is laid
    /// out at once, at the view size the modal was laid out for, as
    /// [`Hud::show_message`] lays out a non-modal dialog that replaces one
    /// on screen, so a press before the next draw hits its rect and
    /// dismiss box rather than falling through to the lot. A modal one is
    /// laid out when drawn, so no press reaches it before it is seen.
    fn reshow_covered_message(&mut self) {
        let Some((message, _)) = &self.message else {
            self.dialog = None;
            self.dialog_state = DialogState::default();
            self.dialog_fade = DialogFadeState::hidden();
            return;
        };
        self.dialog_state = DialogState::for_message(message);
        self.dialog = if message.presentation.modal {
            None
        } else {
            self.dialog_view_size
                .and_then(|size| self.lay_out_dialog(size, message))
        };
        self.start_dialog_fade();
    }

    /// The current text inside the active modal dialog's primary text entry
    /// field, if any.
    pub fn active_dialog_entry(&self) -> Option<&str> {
        self.active_message().and_then(|m| m.entry.as_deref())
    }

    /// The current text inside the active modal dialog's secondary text entry
    /// field (Lot Description on the edit-mode Save Card), if any.
    pub fn active_dialog_secondary_entry(&self) -> Option<&str> {
        self.active_message()
            .and_then(|m| m.secondary_entry.as_deref())
    }

    /// Switches keyboard focus between Lot Name and Lot Description on an open
    /// edit-mode Save Card (`Tab`).
    pub fn switch_dialog_field(&mut self) -> bool {
        self.active_message()
            .cloned()
            .is_some_and(|m| self.dialog_state.switch_field(&m))
    }

    /// Whether the active modal dialog's focused text field is multiline
    /// (Lot Description on an edit-mode Save Card, `0x50db98..0x50dba0`), where
    /// Return inserts `'\n'` instead of submitting (`0x5f28b6..0x5f28f9`).
    pub fn is_multiline_entry(&self) -> bool {
        self.active_message()
            .is_some_and(|m| self.dialog_state.is_multiline(m))
    }

    /// The currently active modal dialog (UI confirmation or simulation
    /// prompt), if any.
    pub fn active_message(&self) -> Option<&Message> {
        self.ui_dialog
            .as_ref()
            .map(|(_, m)| m)
            .or_else(|| self.message.as_ref().map(|(m, _)| m))
    }

    /// Mutable access to the currently active modal dialog.
    fn active_message_mut(&mut self) -> Option<&mut Message> {
        if let Some((_, m)) = &mut self.ui_dialog {
            Some(m)
        } else {
            self.message.as_mut().map(|(m, _)| m)
        }
    }

    /// Advances the active dialog's `cTSWinTextEdit2` 500 ms caret blink timer
    /// (and the open cheat console's caret blink timer).
    pub fn sync_dialog_blink(&mut self, clock_us: u64) -> bool {
        let dialog_changed = if self.active_message().is_some_and(|m| m.entry.is_some()) {
            self.dialog_state.sync_blink(clock_us)
        } else {
            false
        };
        let cheat_changed = self.cheat_console.sync_blink(clock_us);
        dialog_changed || cheat_changed
    }

    /// Screen rectangle of the Options-strip "Saves" button (present only while
    /// Options mode is expanded).
    pub fn options_saves_button_rect(&self) -> Option<Rect> {
        self.saves_button_rect
    }

    /// Releases a held Options-strip "Saves" button, returning `(changed, activated)`.
    pub fn release_saves_button(&mut self, point: Option<[i32; 2]>) -> (bool, bool) {
        if !self.pressed_saves_button {
            return (false, false);
        }
        self.pressed_saves_button = false;
        let activated = self.options_strip_shown()
            && point.is_some_and(|[x, y]| {
                self.saves_button_rect
                    .is_some_and(|rect| rect.contains(x, y))
            });
        if activated {
            self.play(CLICK);
        }
        (true, activated)
    }

    /// Screen rectangle of the Options-strip "Co-op" button (present only while
    /// Options mode is expanded).
    pub fn options_coop_button_rect(&self) -> Option<Rect> {
        self.coop_button_rect
    }

    /// Releases a held Options-strip "Co-op" button, returning `(changed, activated)`.
    pub fn release_coop_button(&mut self, point: Option<[i32; 2]>) -> (bool, bool) {
        if !self.pressed_coop_button {
            return (false, false);
        }
        self.pressed_coop_button = false;
        let activated = self.options_strip_shown()
            && point.is_some_and(|[x, y]| {
                self.coop_button_rect
                    .is_some_and(|rect| rect.contains(x, y))
            });
        if activated {
            self.play(CLICK);
        }
        (true, activated)
    }

    /// Types `ch` into the active dialog's text entry field.
    pub fn type_dialog_char(&mut self, ch: char) -> bool {
        let mut state = self.dialog_state.clone();
        let changed = self
            .active_message_mut()
            .is_some_and(|m| state.insert(m, ch));
        self.dialog_state = state;
        changed
    }

    /// Deletes the character before the caret in the active dialog's text entry.
    pub fn dialog_backspace(&mut self) -> bool {
        let mut state = self.dialog_state.clone();
        let changed = self
            .active_message_mut()
            .is_some_and(|m| state.backspace(m));
        self.dialog_state = state;
        changed
    }

    /// Deletes the character at the caret in the active dialog's text entry.
    pub fn dialog_delete(&mut self) -> bool {
        let mut state = self.dialog_state.clone();
        let changed = self.active_message_mut().is_some_and(|m| state.delete(m));
        self.dialog_state = state;
        changed
    }

    /// Sets whether Shift is held, for a press in a dialog's text field.
    pub fn set_shift(&mut self, held: bool) {
        self.shift_held = held;
    }

    /// Moves the active dialog's text-entry caret a character left, or a
    /// word with `word` (Ctrl), extending the selection with `extend`
    /// (Shift; `0x5f29d8`).
    pub fn dialog_move_left(&mut self, word: bool, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            if word {
                self.dialog_state.move_word(&m, -1, extend)
            } else {
                self.dialog_state.move_left(&m, extend)
            }
        })
    }

    /// Moves the active dialog's text-entry caret a character (or word)
    /// right, as [`Hud::dialog_move_left`] does.
    pub fn dialog_move_right(&mut self, word: bool, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            if word {
                self.dialog_state.move_word(&m, 1, extend)
            } else {
                self.dialog_state.move_right(&m, extend)
            }
        })
    }

    /// Moves the active dialog's text-entry caret one visual row up (multiline
    /// fields, `0x5f29f2..0x5f2a90`).
    pub fn dialog_move_up(&mut self, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            self.dialog_state
                .move_up(&m, self.dialog.as_ref(), &self.art, extend)
        })
    }

    /// Moves the active dialog's text-entry caret one visual row down (multiline
    /// fields, `0x5f2a90..0x5f2b40`).
    pub fn dialog_move_down(&mut self, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            self.dialog_state
                .move_down(&m, self.dialog.as_ref(), &self.art, extend)
        })
    }

    /// Moves the active dialog's text-entry caret to the start of the current
    /// line (or field, `0x5f2c13`), or of the whole text with `whole` (Ctrl).
    pub fn dialog_home(&mut self, whole: bool, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            if whole {
                self.dialog_state.text_home(&m, extend)
            } else {
                self.dialog_state
                    .home_in_layout(&m, self.dialog.as_ref(), Some(&self.art), extend)
            }
        })
    }

    /// Moves the active dialog's text-entry caret to the end of the current
    /// line (or field, `0x5f2c13`), or of the whole text with `whole` (Ctrl).
    pub fn dialog_end(&mut self, whole: bool, extend: bool) -> bool {
        self.active_message().cloned().is_some_and(|m| {
            if whole {
                self.dialog_state.text_end(&m, extend)
            } else {
                self.dialog_state
                    .end_in_layout(&m, self.dialog.as_ref(), Some(&self.art), extend)
            }
        })
    }

    /// Toggles the active dialog's text field between inserting and
    /// overwriting (Insert, `0x5f29d8`).
    pub fn dialog_toggle_overwrite(&mut self) -> bool {
        self.active_message().is_some_and(|m| m.entry.is_some())
            && self.dialog_state.toggle_overwrite()
    }

    /// Pastes `text` into the active dialog's text field (`0x5f473f`).
    pub fn dialog_paste(&mut self, text: &str) -> bool {
        let mut state = self.dialog_state.clone();
        let changed = self
            .active_message_mut()
            .is_some_and(|m| state.paste(m, text));
        self.dialog_state = state;
        changed
    }

    /// The selected text of the active dialog's field (Copy, `0x5f4699`).
    pub fn dialog_selected_text(&self) -> Option<String> {
        self.dialog_state.selected_text(self.active_message()?)
    }

    /// Cuts the active dialog's selected text (`0x5f4724`), returning it.
    pub fn dialog_cut(&mut self) -> Option<String> {
        let mut state = self.dialog_state.clone();
        let taken = self.active_message_mut().and_then(|m| state.cut(m));
        self.dialog_state = state;
        taken
    }

    /// Selects the word under a double-click at `point` in the active
    /// dialog's text field (`0x5f2c21`), after the first press of it put
    /// the caret there.
    pub fn dialog_double_click(&mut self, point: [i32; 2]) -> bool {
        let Some(layout) = self.dialog.as_ref() else {
            return false;
        };
        let field = if self.dialog_state.active_field == 1 {
            layout.secondary_entry
        } else {
            layout.entry
        };
        // Only when the press that made this a double click went to the
        // field: a press another window took leaves no drag captured.
        if self.dialog_state.dragging_entry.is_none()
            || !field.is_some_and(|r| r.contains(point[0], point[1]))
        {
            return false;
        }
        self.active_message()
            .cloned()
            .is_some_and(|m| self.dialog_state.select_word(&m))
    }

    /// Whether a Sound volume slider drag is currently captured (`0x5f6245`).
    pub fn dragging_slider(&self) -> bool {
        self.dragging_slider.is_some()
    }

    /// Updates an active Sound slider drag using canvas x-coordinate `x`
    /// (including out-of-window coordinates while captured, `0x5f6245..0x5f6336`).
    pub fn drag_slider(&mut self, x: i32) -> bool {
        let Some(channel) = self.dragging_slider else {
            return false;
        };
        if self.stale_options_press(&Command::SetVolume { channel, step: 0 }) {
            return false;
        }
        let Some(rect) = hud::slider_rect(&self.items, channel) else {
            return false;
        };
        let step = options::slider_value_at(rect, x);
        self.controls.options.sound.set(channel, step)
    }

    /// Ends any active Sound slider drag (`0x5f62ba..0x5f62de`), evaluating
    /// the release x-coordinate through `slider_value_at` before releasing
    /// pointer capture.
    pub fn release_slider(&mut self, point: Option<[i32; 2]>) -> bool {
        let Some(channel) = self.dragging_slider.take() else {
            return false;
        };
        // A slider gone since its press (`F10`, a mode or tab change)
        // sets nothing at the release.
        let stale = self.stale_options_press(&Command::SetVolume { channel, step: 0 });
        if !stale
            && let (Some([x, _]), Some(rect)) = (point, hud::slider_rect(&self.items, channel))
        {
            let step = options::slider_value_at(rect, x);
            self.controls.options.sound.set(channel, step);
        }
        true
    }

    /// The standard button labels (`UIText.iff STR# 142`).
    pub(crate) fn labels(&self) -> &Labels {
        &self.labels
    }

    #[cfg(test)]
    pub(crate) fn portrait_name(&self, guid: u32) -> Option<&str> {
        self.faces.name(guid)
    }

    pub(crate) fn portrait_bio(&self, guid: u32) -> Option<&str> {
        self.faces.bio(guid)
    }

    pub(crate) fn set_portrait_bio(&mut self, guid: u32, text: &str) {
        self.faces.insert_bio(guid, text);
        self.boot_faces.insert_bio(guid, text);
    }

    /// Syncs runtime character names assigned by Make New Character
    /// (`0x44b0a8..0x44b0fc`, `0x44b18a..0x44b1cc`) into the HUD's `Faces`
    /// cache so newly created children and pets display their submitted names.
    /// When a world replacement (e.g. co-op snapshot restore) drops previously
    /// synced GUIDs, resets `faces` back to `boot_faces` before re-applying.
    pub fn sync_character_names(&mut self, names: &std::collections::BTreeMap<u32, String>) {
        if names == &self.synced_character_names {
            return;
        }
        if self
            .synced_character_names
            .keys()
            .any(|guid| !names.contains_key(guid))
        {
            self.faces = self.boot_faces.clone();
        }
        for (&guid, name) in names {
            self.faces.insert_name(guid, name);
        }
        self.synced_character_names = names.clone();
        self.dialog_context_rev = self.dialog_context_rev.wrapping_add(1);
    }

    /// Resets the HUD `Faces` cache back to its boot-time character names and
    /// applies only `names` from the restored snapshot, dropping runtime names
    /// created after that snapshot.
    pub fn reset_character_names(&mut self, names: &std::collections::BTreeMap<u32, String>) {
        self.faces = self.boot_faces.clone();
        self.synced_character_names.clear();
        for (&guid, name) in names {
            self.faces.insert_name(guid, name);
        }
        self.synced_character_names = names.clone();
        self.dialog_context_rev = self.dialog_context_rev.wrapping_add(1);
    }

    /// Recomputes the active modal dialog's layout for a resized canvas
    /// (`0x5e45d2..0x5e45f3`) so mid-press resizing hit-tests live button bounds.
    pub fn relayout_dialog(&mut self, size: [i32; 2]) {
        self.dialog_view_size = Some(size);
        self.dialog = self
            .active_message()
            .and_then(|m| self.lay_out_dialog(size, m));
    }

    /// Releases a held Options action button (`0x514170..0x514176`,
    /// `0x5e45d2..0x5e45f3`), activating it only when `point` is still inside
    /// that button's current layout rectangle.
    pub fn release_options_action(&mut self, point: Option<[i32; 2]>) -> (bool, Option<Command>) {
        self.controls.pressed_options_action = None;
        let Some(action) = self.pressed_options_action.take() else {
            return (false, None);
        };
        // A button gone since its press (`F10`, a mode change, or another
        // tab for Reset Tutorial) is let go without acting.
        if self.stale_options_press(&Command::OptionsAction(action)) {
            return (true, None);
        }
        let Some([x, y]) = point else {
            return (true, None);
        };
        let Some(rect) = self
            .items
            .iter()
            .find(|i| i.command == Some(Command::OptionsAction(action)))
            .map(|i| i.rect)
        else {
            return (true, None);
        };
        if !rect.contains(x, y) {
            return (true, None);
        }
        let command = Command::OptionsAction(action);
        // The button clicked at its press (`0x5e44a8`). None of the
        // button's other sound calls (`0x5e45fc` event 2, `0x5e46d5`
        // event 4) gets through mask 9, so the release is silent.
        let open = self.controls.help.is_some() || self.controls.options.help.is_some();
        self.controls.apply(&command);
        self.balloon_whoosh(open);
        (true, Some(command))
    }

    /// Whether a `cTSWinTextEdit2` mouse-drag selection is currently captured
    /// (`[esi + 0x157]` at `0x5f27a6..0x5f2887`).
    pub fn dragging_dialog_entry(&self) -> bool {
        self.dialog_state.dragging_entry.is_some()
    }

    /// Whether any HUD control currently holds left-button press or drag capture.
    pub fn has_pointer_capture(&self) -> bool {
        self.dragging_slider.is_some()
            || self.dialog_state.dragging_entry.is_some()
            || self.dialog_state.pressed_button.is_some()
            || self.pressed_options_action.is_some()
            || self.pressed_saves_button
            || self.pressed_coop_button
            || self.camera_panel.pressed().is_some()
            || self.non_modal_press
    }

    /// Updates a captured `cTSWinTextEdit2` mouse-drag selection (`0x5f27ae..0x5f2887`).
    pub fn drag_dialog_entry(&mut self, point: [i32; 2]) -> bool {
        let Some(layout) = self.dialog.as_ref() else {
            return false;
        };
        let Some(message) = self
            .ui_dialog
            .as_ref()
            .map(|(_, m)| m)
            .or_else(|| self.message.as_ref().map(|(m, _)| m))
        else {
            return false;
        };
        self.dialog_state
            .drag_entry(layout, message, &self.art, point)
    }

    /// Releases a held modal dialog button (`cTSWinBtn`, `0x5e4599..0x5e45fc`)
    /// or captured text-entry drag (`cTSWinTextEdit2`, `0x5f27a6`), activating
    /// a button only if `point` is still inside that same enabled button.
    pub fn release_dialog(&mut self, point: Option<[i32; 2]>) -> (bool, Option<Command>) {
        // `0x5f27a6`: mouse-up only clears capture (`[ecx + 0x157] = 0`);
        // drag movement updates the selection at `0x5f27ae..0x5f2887`.
        // Re-hit-testing on mouse-up would misread a stationary click after
        // mouse-down shifted the field's scroll offset.
        let released_entry = self.dialog_state.release_entry();
        // 0x524a13: the button coming up starts the timer a press on the
        // dialog stopped again, with the whole 40 s.
        self.auto_answer.release(self.last_clock_us);
        let Some(pressed) = self.dialog_state.pressed_button.take() else {
            return (released_entry, None);
        };
        let command = point.and_then(|[x, y]| {
            let layout = self.dialog.as_ref()?;
            let rect = layout.buttons.get(pressed)?;
            if rect.contains(x, y) && !self.dialog_state.is_disabled(pressed) {
                Some(Command::AnswerDialog {
                    caller: layout.caller,
                    button: u8::try_from(pressed).ok()?,
                })
            } else {
                None
            }
        });
        (true, command)
    }

    /// Submits the active modal dialog via Enter (activates button 0 if enabled).
    pub fn submit_dialog(&mut self) -> Option<Command> {
        self.confirm_key(DialogKey::Enter)
    }

    /// Handles a native modal confirmation key (`0x5e5b3b..0x5e5bfd`, `0x6d7530`):
    /// - `Enter` activates button 0 (OK / Yes) when enabled.
    /// - `Escape` activates the cancel button (last button on non-entry
    ///   confirmations, or Cancel on multi-button entry dialogs such as Save Card).
    /// - `Char(ch)` activates localized Yes (button 0) or No (button 1) on
    ///   non-entry confirmations whose buttons match `STR# 142[3]` / `STR# 142[4]`.
    /// - `Char(' ')` (Space) presses the only button of a simulation dialog
    ///   that has one and asks for no text (`Hud::space_presses_button`).
    pub fn confirm_key(&mut self, key: DialogKey) -> Option<Command> {
        // A key's press in flight on the simulation dialog refuses another
        // (`0x524928` tests `+0x124`).
        if self.ui_dialog.is_none() && self.key_press_pending() {
            return None;
        }
        // A non-modal dialog is answered only through its dismiss box,
        // unless it asks for text (kind 3): its field has the keys, and
        // Enter answers it as on a modal one. Other keys go on to whatever
        // else has them.
        if !self.has_dialog() && !self.has_non_modal_dialog_entry() {
            return None;
        }
        let message = self.active_message()?;
        let count = message.buttons.len();
        if count == 0 {
            return None;
        }
        let caller = message.caller;
        let button = match key {
            DialogKey::Enter => Some(0usize),
            DialogKey::Escape => {
                if message.entry.is_some() && count <= 1 {
                    None
                } else {
                    Some(count - 1)
                }
            }
            DialogKey::Tab => None,
            DialogKey::Char(' ') if self.space_presses_button() => Some(0),
            DialogKey::Char(ch) if message.entry.is_none() && count >= 2 => {
                // `0x4f370d..0x4f374e` -> `[0x6d7530]`: Yes/No confirmation
                // hotkeys come from `UIText.iff STR# 161` entries 7 and 8,
                // checked at `0x5e5b80..0x5e5bfd` on Yes/No and Yes/No/Cancel
                // dialogs.
                let yes_label = self.labels.get(3);
                let no_label = self.labels.get(4);
                let yes_key = self.labels.yes_key();
                let no_key = self.labels.no_key();
                if message.buttons.first().is_some_and(|b| b == yes_label)
                    && yes_key.to_lowercase().eq(ch.to_lowercase())
                {
                    Some(0)
                } else if message.buttons.get(1).is_some_and(|b| b == no_label)
                    && no_key.to_lowercase().eq(ch.to_lowercase())
                {
                    Some(1)
                } else {
                    None
                }
            }
            DialogKey::Char(_) => None,
        }?;
        if button >= count || self.dialog_state.is_disabled(button) {
            return None;
        }
        let button = u8::try_from(button).ok()?;
        // A modal simulation dialog's key presses its button; the answer
        // comes when the button comes up, 200 ms on
        // ([`Hud::take_key_answer`]). The simulation holds meanwhile. A
        // non-modal one's field answers at once (the port's residual: in
        // 1.91 its button too comes up 200 ms on, while ticks run).
        if self.ui_dialog.is_none()
            && self
                .message
                .as_ref()
                .is_some_and(|(message, _)| message.presentation.modal)
        {
            self.key_press = Some(KeyPress {
                caller,
                button,
                due_us: None,
            });
            return None;
        }
        self.dialog_state.pressed_button = None;
        Some(Command::AnswerDialog { caller, button })
    }

    /// Starts the 200 ms timer of a key's press just taken by
    /// [`Hud::confirm_key`] at `clock_us`; true if one was. The widget has
    /// one timer (`0x5daf06` sets it anew), so the press's replaces the
    /// 40 s auto-answer: a key in its last 200 ms answers with its own
    /// button, never the timer's. The button the timer would press is
    /// kept, so an answer that is not sent (the co-op host's queue full)
    /// starts the 40 s again ([`Hud::restart_auto_answer`]).
    pub fn arm_key_press(&mut self, clock_us: u64) -> bool {
        match &mut self.key_press {
            Some(press) if press.due_us.is_none() => {
                press.due_us = Some(clock_us.saturating_add(KEY_PRESS_US));
                self.auto_answer.disarm();
                true
            }
            _ => false,
        }
    }

    /// Whether a key's press of the simulation dialog shown waits to come
    /// up. One whose dialog went (answered, replaced by another caller's)
    /// is no longer.
    pub fn key_press_pending(&self) -> bool {
        self.key_press.is_some_and(|press| {
            self.message
                .as_ref()
                .is_some_and(|(message, _)| message.caller == press.caller)
        })
    }

    /// How long until a key's press comes up at `clock_us`, or None
    /// without one (or under a UI dialog, which holds it).
    pub fn key_press_remaining_us(&self, clock_us: u64) -> Option<u64> {
        if self.ui_dialog.is_some() || !self.key_press_pending() {
            return None;
        }
        let due = self.key_press?.due_us?;
        Some(due.saturating_sub(clock_us))
    }

    /// The answer of a key's press whose 200 ms ran out by `clock_us`: its
    /// button comes up and answers the dialog. Taken once; a press whose
    /// dialog went is forgotten. A UI dialog in front holds it.
    pub fn take_key_answer(&mut self, clock_us: u64) -> Option<Command> {
        if self.ui_dialog.is_some() {
            return None;
        }
        if !self.key_press_pending() {
            self.key_press = None;
            return None;
        }
        let press = self.key_press?;
        if press.due_us.is_none_or(|due| clock_us < due) {
            return None;
        }
        self.key_press = None;
        Some(Command::AnswerDialog {
            caller: press.caller,
            button: press.button,
        })
    }

    /// Whether Space presses the shown dialog's button. The simulation
    /// dialog's builder binds Space to its first button (`0x436caf..0x436cbd`,
    /// `0x5239cd(0x20, 2)`) unless it gave the dialog a second one: the
    /// flag set at `0x436b1e` is cleared at `0x436bc7` for kinds 1 and 2.
    /// So it is bound for kinds 0, 3 and 4, which have one button. The
    /// dialog's key map (`0x524968`) is read only while the dialog itself
    /// has the focus, or for Enter and Escape: the field of a dialog that
    /// asks for text (kind 3) has it and takes the Space as a character.
    /// A UI dialog in front (`cTSWinMsgBox`, `0x5e5b3b`, `0x5e5b80`)
    /// binds Enter, Escape and the Yes and No letters, not Space.
    fn space_presses_button(&self) -> bool {
        self.ui_dialog.is_none()
            && self
                .message
                .as_ref()
                .is_some_and(|(message, _)| message.buttons.len() == 1 && message.entry.is_none())
    }

    /// Answers and closes the open UI confirmation dialog with `button`,
    /// returning `(kind, button, primary_entry, secondary_entry)` if one was open.
    pub fn take_ui_dialog_answer(
        &mut self,
        button: u8,
    ) -> Option<(OptionsDialog, u8, Option<String>, Option<String>)> {
        let (kind, message) = self.ui_dialog.take()?;
        self.reshow_covered_message();
        Some((kind, button, message.entry, message.secondary_entry))
    }

    /// Whether a UI confirmation dialog (outside the simulation) is currently open.
    pub fn has_ui_dialog(&self) -> bool {
        self.ui_dialog.is_some()
    }

    /// The UI-owned dialog's message, if one is open.
    pub(crate) fn ui_dialog_message(&self) -> Option<&Message> {
        self.ui_dialog.as_ref().map(|(_, message)| message)
    }

    /// Which UI-owned dialog (`OptionsDialog`) is currently open, if any.
    pub fn ui_dialog_kind(&self) -> Option<OptionsDialog> {
        self.ui_dialog.as_ref().map(|(kind, _)| *kind)
    }

    /// Whether any modal dialog (UI confirmation, loaded VM dialog, or drawn
    /// layout) is currently active, even before the next [`Hud::draw`]. A
    /// non-modal simulation dialog ([`dialog::Presentation::modal`] clear)
    /// is not one: it takes only the presses on it
    /// ([`Hud::has_non_modal_dialog`]).
    pub fn has_dialog(&self) -> bool {
        self.ui_dialog.is_some()
            || match &self.message {
                Some((message, _)) => message.presentation.modal,
                None => self.dialog.is_some(),
            }
    }

    /// Whether the simulation dialog shown is anchored: its caller owns
    /// interface events ([`dialog::Presentation::anchored`]), and the
    /// event owner's icon gives way to it (0x436d71).
    pub fn shows_anchored_dialog(&self) -> bool {
        self.message
            .as_ref()
            .is_some_and(|(message, _)| message.presentation.anchored)
    }

    /// Lays out `message` in a view of `size`. An anchored one is put by
    /// the event owner's icon's remembered rect while that is not empty,
    /// and by the icon's home otherwise (`0x436cea..0x436d5e`: `0x4ff7fa`,
    /// else the icon's own rect, which the port never moves off its home).
    pub(super) fn lay_out_dialog(
        &self,
        size: [i32; 2],
        message: &dialog::Message,
    ) -> Option<dialog::Layout> {
        dialog::layout_with_anchor(size, message, &self.art, self.dialog_anchor)
    }

    /// Keeps where the anchored simulation dialog shown stands as the
    /// icon's remembered rect, as it goes: closed (`0x437058` →
    /// `0x4ff7d7`) or answered (`0x4370be` → `0x4ffa53`, which also starts
    /// the icon's zoom home, not drawn by the port). A dialog not laid out
    /// yet was never on screen, and leaves the rect as it was.
    ///
    /// While a UI dialog covers it, `dialog` is the UI dialog's layout, so
    /// the rect kept is the one it had when the cover opened
    /// ([`Hud::cover_anchored_dialog`]). A dialog of an owner given up was
    /// closed before the owner's reset (`0x444bc8`), so it keeps nothing.
    pub(super) fn remember_anchored_dialog(&mut self) {
        let Some((_, key)) = self
            .message
            .as_ref()
            .filter(|(m, _)| m.presentation.anchored)
        else {
            return;
        };
        if self.closed_by_owner_change.contains(key) {
            return;
        }
        let rect = if self.ui_dialog.is_none() {
            self.dialog.as_ref().map(|layout| layout.rect)
        } else {
            self.covered_dialog_rect
        };
        if let Some(rect) = rect {
            self.dialog_anchor = Some(rect);
        }
    }

    /// Before a UI dialog opens: where the simulation dialog it covers
    /// stands, if one is laid out and not already covered.
    fn cover_anchored_dialog(&mut self) {
        if self.ui_dialog.is_none() {
            self.covered_dialog_rect = self
                .message
                .as_ref()
                .and(self.dialog.as_ref())
                .map(|layout| layout.rect);
        }
    }

    /// Before a dialog read of `world`: a change of event owner empties the
    /// icon's remembered rect. `0x444bc8` closes the old owner's dialogs
    /// (`0x437058`, which keeps their rect) before it sets the new owner
    /// and signals 0x107, whose `0x4ffd1d` empties the rect. So the rect
    /// ends empty, and the old owner's dialogs, which the VM leaves, keep
    /// no rect when they go ([`Hud::closed_by_owner_change`]). The owner is
    /// read from the world the dialogs are read from, before they are, so
    /// a dialog shown by a new owner is put by the icon's home.
    pub(super) fn sync_anchor_owner(&mut self, world: &World) {
        let shown: Vec<(u16, [u8; 8])> = self
            .message
            .iter()
            .map(|(_, key)| *key)
            .chain(self.non_modal_read.iter().map(|entry| entry.key))
            .collect();
        // One neither in the VM nor shown is gone: a new record of the
        // same key is a new dialog.
        self.closed_by_owner_change.retain(|key| {
            shown.contains(key)
                || world
                    .dialogs
                    .records
                    .iter()
                    .any(|r| (r.caller, r.operands) == *key)
        });
        if world.event_owner == self.anchor_owner {
            return;
        }
        let old = std::mem::replace(&mut self.anchor_owner, world.event_owner);
        self.dialog_anchor = None;
        for key in shown.into_iter().filter(|key| key.0 == old) {
            if !self.closed_by_owner_change.contains(&key) {
                self.closed_by_owner_change.push(key);
            }
        }
    }

    /// Empties the icon's remembered rect, as `0x4ffd1d` does on a house
    /// load (signal 0xf6).
    pub(crate) fn forget_dialog_anchor(&mut self) {
        self.dialog_anchor = None;
        self.closed_by_owner_change.clear();
        self.covered_dialog_rect = None;
    }

    /// The icon's remembered rect, while it is not empty.
    pub fn dialog_anchor(&self) -> Option<sims_ui::frame::Rect> {
        self.dialog_anchor
    }

    /// Whether a modal simulation dialog is currently cached in [`Hud::message`].
    pub(crate) fn has_modal_vm_dialog(&self) -> bool {
        self.message
            .as_ref()
            .is_some_and(|(message, _)| message.presentation.modal)
    }

    /// Whether the dialog shown is a non-modal simulation dialog: drawn
    /// with a dismiss box, taking presses on it only, so the game goes on
    /// being played around it.
    pub fn has_non_modal_dialog(&self) -> bool {
        self.ui_dialog.is_none()
            && self
                .message
                .as_ref()
                .is_some_and(|(message, _)| !message.presentation.modal)
    }

    /// Whether the dialog shown is a non-modal simulation dialog that asks
    /// for text (kind 3): its field takes the keys typed, as a modal
    /// one's does. A modal dialog the lot waits on is shown before it
    /// ([`Hud::read_dialog`]), so it has the keys first.
    pub fn has_non_modal_dialog_entry(&self) -> bool {
        self.has_non_modal_dialog() && self.active_dialog_entry().is_some()
    }

    /// The rect of the non-modal dialog drawn last, if one is shown.
    pub(super) fn non_modal_rect(&self) -> Option<Rect> {
        self.has_non_modal_dialog()
            .then(|| self.dialog.as_ref().map(|l| l.rect))
            .flatten()
    }

    /// Whether `point` is on a non-modal dialog: a press there is the
    /// dialog's, before any pie menu, held object or tool under it.
    pub fn over_non_modal_dialog(&self, point: [i32; 2]) -> bool {
        self.non_modal_rect()
            .is_some_and(|r| r.contains(point[0], point[1]))
    }

    /// Whether the press being released landed on a non-modal dialog
    /// (so its release must not reach what is under the dialog), clearing
    /// it. Call once per release, after [`Hud::release_dialog`].
    pub fn take_non_modal_press(&mut self) -> bool {
        std::mem::take(&mut self.non_modal_press)
    }

    /// Drops a non-modal dialog's capture left by a press whose release
    /// never came, and the button it held. A modal dialog's held button is
    /// left as it is.
    pub fn cancel_non_modal_press(&mut self) {
        if std::mem::take(&mut self.non_modal_press) {
            self.dialog_state.pressed_button = None;
            self.dialog_state.dragging_entry = None;
        }
    }
}
