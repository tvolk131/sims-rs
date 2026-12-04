//! Options, dialogs and their text entry, edge scrolling and the mode buttons' hover.

use super::*;
use crate::text_field_sounds;
use sims_ui::edit_bio::Key as BioKey;

impl Game {
    /// The Options panel's current state (active tab, graphics, sound, and play settings).
    pub fn options(&self) -> &OptionsState {
        &self.hud.controls.options
    }

    /// Whether the lot has unsaved changes (`[app + 0xf7]`, checked by Quit at
    /// `0x516809` and Neighborhood at `0x5170ff`).
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// Whether a UI-owned modal confirmation dialog is currently open.
    pub fn has_ui_dialog(&self) -> bool {
        self.hud.has_ui_dialog()
    }

    /// Whether any modal dialog (UI confirmation, simulation prompt, or special
    /// panel `Dialog` kinds `5..=15`) is open.
    pub fn has_dialog(&self) -> bool {
        self.hud.has_dialog()
            || self.modal_reader_open()
            || self.book_dialog.is_open()
            || self.phonebook_dialog.is_open()
            || self.destination_picker.is_some()
            || self.lot.asking().is_some()
            || self.lot.asking_special_panel().is_some()
            || self.active_special_panel.is_some()
    }

    /// Whether the simulation dialog shown has its 40 s auto-answer timer
    /// running (`0x436c89`; stopped by a press on the dialog until its
    /// release).
    pub fn auto_answer_running(&self) -> bool {
        self.hud.auto_answer_running()
    }

    /// Whether the shown simulation dialog's 40 s timer runs in co-op:
    /// on the host only, so one timer answers for the session. When it
    /// runs out it sends the answer as a press would: a blocking dialog's
    /// as `Command::AnswerBlockingDialog` for the dialog open, a
    /// non-modal one's as `Command::AnswerNonModalPrompt` for its prompt,
    /// and the first answer in the host's tick order wins on every peer.
    /// A non-modal one's waits while the lot takes no such answer (a
    /// modal dialog's tick not yet run again), so it does not run out
    /// into a command every peer ignores. [`Game::auto_answer_held`]
    /// holds either.
    pub(super) fn coop_runs_auto_answer(&self) -> bool {
        self.coop.is_active()
            && self.coop.is_host()
            && (self.lot.asking().is_some()
                || (self.hud.has_non_modal_dialog() && self.lot.takes_non_modal_answer()))
    }

    /// Whether a `Game`-level `cGZWinMgr::DoModal` window (`0x5dab4b`) is
    /// currently open in front of the live panel (Help Topics, special panel,
    /// shop/book/phonebook, destination picker, blocking simulation prompt,
    /// co-op lobby, or shell modal).
    pub(super) fn external_modal_active(&self) -> bool {
        self.modal_reader_open()
            || self.shop_dialog.is_open()
            || self.book_dialog.is_open()
            || self.phonebook_dialog.is_open()
            || self.destination_picker.is_some()
            || self.lot.asking().is_some()
            || self.lot.asking_special_panel().is_some()
            || self.active_special_panel.is_some()
            || self.coop_lobby.is_open()
            || self.shell_modal
    }

    /// Syncs `Game`-level `cGZWinMgr::DoModal` state into [`Hud`] so
    /// `0x4ce390` (needs sampling, re-pointing, sign hook) is skipped while
    /// any modal loop is active (`0x5dab4b`).
    pub(super) fn sync_do_modal(&mut self) {
        self.hud.set_external_modal(self.external_modal_active());
    }

    /// After a dialog key that answered nothing: if it pressed the
    /// simulation dialog's button, its 200 ms start now ([`Hud::arm_key_press`]).
    fn dialog_key_pressed(&mut self) -> Outcome {
        if self.hud.arm_key_press(self.clock_us) {
            Outcome::redraw()
        } else {
            Outcome::default()
        }
    }

    /// A key's press of the simulation dialog whose 200 ms ran out: its
    /// button comes up and answers the dialog, as a key's answer did
    /// before ([`Hud::take_key_answer`]). True if it did.
    pub(super) fn take_key_answer(&mut self) -> bool {
        let Some(command) = self.hud.take_key_answer(self.clock_us) else {
            return false;
        };
        let _ = self.command(command, None);
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        true
    }

    /// Whether something in front of the simulation dialog holds its
    /// 40 s timer until it closes: a shell modal, a special panel, or the
    /// co-op lobby.
    ///
    /// Help Topics (`0x4f6b95` → `0x5dab4b`) does NOT hold the timer:
    /// `cGZWinMgr::DoModal`'s idle branch (`0x5dac77` → `0x5d5e49` →
    /// `0x5ef849`) still runs `cGZWinMgr` wall-clock timers (`0x5da820` →
    /// `0x5248a8`) and posted window messages (`0x5da782`), so a non-modal
    /// simulation dialog behind Help Topics still auto-answers at 40 s.
    pub(super) fn auto_answer_held(&self) -> bool {
        self.special_ui_modal_in_front()
            || self.lot.asking_special_panel().is_some()
            || self.coop_lobby.is_open()
    }

    /// Whether a press at `point` belongs to a dialog: any press while a
    /// modal one is open ([`Game::has_dialog`]), or one on a non-modal
    /// dialog, which takes it before a pie menu, a held object or a tool
    /// under it.
    pub fn dialog_takes(&self, point: [i32; 2]) -> bool {
        self.has_dialog() || self.hud.over_non_modal_dialog(point)
    }

    /// Loads persisted Options preferences from an `Options.iff` (`Optn` 128)
    /// file (`0x4e6505..0x4e685e`), applying Free Will to the lot's global 30.
    pub fn load_options(&mut self, path: &Path) -> Result<(), String> {
        let mut loaded = OptionsState::load_iff(path).map_err(|e| e.to_string())?;
        loaded.tab = self.hud.controls.options.tab;
        loaded.help = self.hud.controls.options.help;
        let free_will = loaded.play.free_will;
        self.hud.controls.options = loaded;
        self.hud.snap_interface_effects();
        // The preference reader runs the setter whatever the level was
        // (0x4e6633 -> 0x4e6085).
        self.apply_character_detail();
        if self.lot.world().globals.get(30).copied().unwrap_or(1) != i16::from(free_will) {
            let _ = self.lot.set_free_will(free_will);
        }
        Ok(())
    }

    /// Saves the current Options preferences to `path` as an `Options.iff`
    /// (`Optn` 128) file (`0x4e6505..0x4e685e`), making its folder if it
    /// has none yet.
    pub fn save_options(&self, path: &Path) -> Result<(), String> {
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        self.hud
            .controls
            .options
            .save_iff(path)
            .map_err(|e| e.to_string())
    }

    /// The lot's editable name shown in the edit-mode Save Card (`cWinEditLotInfo`,
    /// `0x50e1f8..0x50e42c`, persisted in [`Saved`]).
    pub fn lot_name(&self) -> &str {
        self.lot.lot_name()
    }

    /// The lot's editable description shown in the edit-mode Save Card
    /// (`cWinEditLotInfo`, `0x50e1f8..0x50e42c`, persisted in [`Saved`]).
    pub fn lot_description(&self) -> &str {
        self.lot.lot_description()
    }

    /// The text currently in the active modal dialog's secondary
    /// `cTSWinTextEdit2` field (Lot Description on the edit-mode Save Card).
    pub fn dialog_secondary_entry(&self) -> Option<&str> {
        self.hud.active_dialog_secondary_entry()
    }

    /// Switches keyboard focus between Lot Name and Lot Description on an open
    /// edit-mode Save Card (`Tab`).
    pub fn dialog_switch_field(&mut self) -> bool {
        !self.ui_modal_in_front() && self.hud.switch_dialog_field()
    }

    /// Whether pressing Return/Enter in the active dialog inserts a newline
    /// into a multiline field (Lot Description on the edit-mode Save Card,
    /// `0x50db98..0x50dba0`, `0x5f28b6..0x5f28f9`) instead of submitting.
    pub fn dialog_enter_is_newline(&self) -> bool {
        self.edit_bio_dialog.is_some()
            || (!self.ui_modal_in_front() && self.hud.is_multiline_entry())
    }

    /// Handles a native modal confirmation key (`Enter`, `Escape`, or localized
    /// Yes/No from `STR# 161`, `0x5e5b3b..0x5e5bfd`, `0x6d7530`).
    pub fn dialog_confirm_key(&mut self, key: DialogKey) -> Outcome {
        if self.edit_bio_dialog.is_some() {
            return match key {
                DialogKey::Escape => self.close_edit_bio(),
                DialogKey::Enter if self.type_dialog_char('\n') => Outcome::redraw(),
                _ => Outcome::default(),
            };
        }
        if self.help_dialog().is_some() {
            return match key {
                DialogKey::Enter | DialogKey::Escape => self.close_help(),
                _ => Outcome::default(),
            };
        }
        // 0x502cc6: Escape and Enter press the Budget dialog's OK button.
        if self.budget_dialog.is_some() {
            return match key {
                DialogKey::Enter | DialogKey::Escape => self.close_budget(),
                _ => Outcome::default(),
            };
        }
        if self.phonebook_dialog.is_open() {
            return match key {
                DialogKey::Enter => self.phonebook_submit(),
                DialogKey::Escape => self.phonebook_escape(),
                _ => Outcome::default(),
            };
        }
        if self.book_dialog.is_open() {
            return match key {
                DialogKey::Enter | DialogKey::Escape => self.book_close(),
                _ => Outcome::default(),
            };
        }
        // Special-panel pickers sit in front of any VM prompt: their keys
        // never reach it.
        if self.shop_dialog.is_open() {
            return match key {
                DialogKey::Enter => self.shop_submit(),
                DialogKey::Escape => self.shop_escape(),
                _ => Outcome::default(),
            };
        }
        if (self.active_special_panel.is_some() || self.destination_picker.is_some())
            && !self.picker_notice_open()
        {
            return Outcome::default();
        }
        if key == DialogKey::Tab {
            return Outcome {
                redraw: self.hud.switch_dialog_field(),
                ..Outcome::default()
            };
        }
        // Return types a newline into a multiline field, which errs when
        // the field is full like any other character (`0x5f28b6..0x5f28f9`
        // falls through to `0x5f29c3`).
        if key == DialogKey::Enter && self.hud.is_multiline_entry() {
            return Outcome {
                redraw: self.type_dialog_char('\n'),
                ..Outcome::default()
            };
        }
        let Some(command) = self.hud.confirm_key(key) else {
            return self.dialog_key_pressed();
        };
        let outcome = self.command(command, None);
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        outcome
    }

    /// Called by the window host when a save requested after edit-mode
    /// `SaveCardQuit` failed: if `ConfirmQuit` was queued while `dirty` is
    /// still set, upgrades it to `ConfirmSaveBeforeQuit` (`0x516821 ->
    /// 0x516866 -> 0x4f290d` with `dirty == true`).
    pub fn after_save_failed(&mut self) {
        if self.dirty && self.hud.ui_dialog_kind() == Some(OptionsDialog::ConfirmQuit) {
            let name = self.lot.lot_name().to_owned();
            let desc = self.lot.lot_description().to_owned();
            self.hud.open_options_dialog(
                OptionsDialog::ConfirmSaveBeforeQuit,
                self.view.size,
                &name,
                &desc,
            );
        }
    }

    /// Called by the window host when a save failed and a user-facing notice
    /// should explain the write failure first. When `ConfirmQuit` was queued
    /// after edit-mode `SaveCardQuit` while `dirty` is still set, chains
    /// `OptionsDialog::Notice` -> `OptionsDialog::ConfirmSaveBeforeQuit` on
    /// dismissal so the player sees the exact error before retrying or quitting
    /// without saving.
    pub fn after_save_failed_with_notice(
        &mut self,
        title: impl Into<String>,
        body: impl Into<String>,
    ) {
        if self.dirty && self.hud.ui_dialog_kind() == Some(OptionsDialog::ConfirmQuit) {
            self.show_notice(title, body);
            self.pending_after_notice = Some(OptionsDialog::ConfirmSaveBeforeQuit);
        } else if !self.hud.has_ui_dialog() {
            self.show_notice(title, body);
        }
    }

    /// Whether a Sound volume slider drag is currently captured (`0x5f6245`).
    pub fn dragging_slider(&self) -> bool {
        self.hud.dragging_slider()
    }

    /// Updates an active Sound volume slider drag with a canvas x-coordinate
    /// (including out-of-window coordinates while captured, `0x5f6245..0x5f6336`).
    pub fn drag_slider(&mut self, x: i32) -> bool {
        self.hud.drag_slider(x)
    }

    /// Whether a `cTSWinTextEdit2` mouse-drag text selection is currently captured
    /// (`[esi + 0x157]` at `0x5f27a6..0x5f2887`).
    pub fn dragging_dialog_entry(&self) -> bool {
        if let Some((_, editor)) = &self.edit_bio_dialog {
            return editor.dragging_entry();
        }
        self.hud.dragging_dialog_entry()
    }

    /// Updates a captured `cTSWinTextEdit2` mouse-drag text selection with canvas
    /// coordinates (including out-of-window coordinates while captured,
    /// `0x5f27ae..0x5f2887`).
    pub fn drag_dialog_entry(&mut self, point: [i32; 2]) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_hover(Some(point));
        }
        self.hud.drag_dialog_entry(point)
    }

    /// Displays a status note across the top of the frame, clearing any
    /// pending post-save follow-up note so a failed host store open never
    /// leaks a stale Neighborhood or Reset Tutorial note onto a later save.
    pub fn set_note(&mut self, note: impl Into<String>) {
        self.pending_after_save_note = None;
        self.note = Some(note.into());
        self.log_debug_note_if_new();
    }

    /// The status note currently displayed across the top of the frame, if any.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// Whether the dialog shown is a non-modal simulation dialog asking
    /// for text (kind 3), with no modal dialog and no pie menu in front of
    /// it: its field takes the keys typed ([`Game::type_dialog_char`],
    /// [`Game::dialog_backspace`], [`Game::dialog_submit`]). An open pie
    /// menu keeps them (Escape closes it).
    pub fn has_non_modal_dialog_entry(&self) -> bool {
        !self.has_dialog()
            && !self.ui_modal_in_front()
            && self.hud.menu.is_none()
            && self.hud.has_non_modal_dialog_entry()
    }

    /// Whether the active modal dialog has an editable `cTSWinTextEdit2` field.
    pub fn has_dialog_entry(&self) -> bool {
        self.edit_bio_dialog.is_some()
            || (!self.ui_modal_in_front() && self.hud.active_dialog_entry().is_some())
    }

    /// Whether a Game-drawn modal (phone book, book, shop picker, special
    /// panel or destination picker) sits in front of any HUD or VM dialog.
    /// Keys then go to it, never to a text field behind it.
    pub(super) fn ui_modal_in_front(&self) -> bool {
        self.modal_reader_open() || self.special_ui_modal_in_front()
    }

    fn special_ui_modal_in_front(&self) -> bool {
        self.phonebook_dialog.is_open()
            || self.book_dialog.is_open()
            || self.shop_dialog.is_open()
            || self.active_special_panel.is_some()
            || self.destination_picker.is_some()
    }

    /// The text currently in the active modal dialog's `cTSWinTextEdit2` field,
    /// if any.
    pub fn dialog_entry(&self) -> Option<&str> {
        if let Some((_, editor)) = &self.edit_bio_dialog {
            return Some(editor.text());
        }
        self.hud.active_dialog_entry()
    }

    /// The text entered in the last answered VM kind 3 text-entry dialog
    /// (`0x451a6b..0x451a85` -> global `[0x6e4ac0]`).
    pub fn last_dialog_text(&self) -> &str {
        self.lot.last_dialog_text()
    }

    /// Whether the lot is open in edit mode (`[lot + 0x50] == 1`, `0x4f24b5`,
    /// `0x4f24d9`, `0x517c21`).
    pub fn edit_mode(&self) -> bool {
        self.edit_mode
    }

    /// Sets whether the lot is open in neighborhood edit mode (`[lot + 0x50] == 1`).
    pub fn set_edit_mode(&mut self, edit: bool) {
        self.edit_mode = edit;
        self.lot.set_edit_budget(edit);
    }

    /// Per-lot Options visibility (`0x4f2490..0x4f24e7`, `0x5177aa..0x517833`).
    pub fn lot_visibility(&self) -> LotVisibility {
        let world = self.lot.world();
        let has_family = world.globals.get(9).copied().unwrap_or(0) != 0;
        LotVisibility::for_lot(
            self.lot.lot_id(),
            self.lot.lot_zoning(),
            has_family,
            self.edit_mode,
        )
    }

    /// Current `[fx, music, vox]` Sound slider steps (`0..=10`), wired to
    /// `sims_audio::player::Player` via [`crate::sound::Feed`].
    pub fn volumes(&self) -> [u8; 3] {
        self.hud.controls.options.sound.steps()
    }

    /// Sets one Sound volume slider step (`0..=10`, clamped).
    pub fn set_volume(&mut self, channel: VolumeChannel, step: u8) -> bool {
        self.hud.controls.options.sound.set(channel, step)
    }

    /// Types `ch` into the active modal dialog's `cTSWinTextEdit2` input field.
    /// A character the field takes but has no room for plays the field's
    /// `UI_Error` (`+0x19c`, `0x5f29c3`); control characters stay silent.
    pub fn type_dialog_char(&mut self, ch: char) -> bool {
        if let Some((_, editor)) = &mut self.edit_bio_dialog {
            let typed = editor.insert(ch);
            if !typed && text_field_sounds::bio_accepts(ch) {
                self.play_text_field_error();
            }
            return typed;
        }
        if self.ui_modal_in_front() {
            return false;
        }
        let typed = self.hud.type_dialog_char(ch);
        let takes = !ch.is_control() || (ch == '\n' && self.hud.is_multiline_entry());
        if !typed && takes && self.dialog_entry_len().is_some() {
            self.play_text_field_error();
        }
        typed
    }

    /// Plays a text field's `UI_Error` (`+0x19c`) at once.
    pub(super) fn play_text_field_error(&mut self) {
        self.hud.play(text_field_sounds::TEXT_FIELD_ERROR);
        self.flush_hud_sounds();
    }

    /// The characters in the active VM or UI dialog's text fields, if it
    /// has one.
    fn dialog_entry_len(&self) -> Option<usize> {
        let primary = self.hud.active_dialog_entry();
        let secondary = self.hud.active_dialog_secondary_entry();
        if primary.is_none() && secondary.is_none() {
            return None;
        }
        Some(primary.map_or(0, |t| t.chars().count()) + secondary.map_or(0, |t| t.chars().count()))
    }

    /// Deletes the character before the caret in the active dialog's input field.
    pub fn dialog_backspace(&mut self) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Backspace, false);
        }
        !self.ui_modal_in_front() && self.hud.dialog_backspace()
    }

    /// Deletes the character at the caret in the active dialog's input field.
    pub fn dialog_delete(&mut self) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Delete, false);
        }
        !self.ui_modal_in_front() && self.hud.dialog_delete()
    }

    /// Moves the active dialog's text-entry caret one character left, or a
    /// word with `word` (Ctrl, `0x5f3188`), extending the selection with
    /// `extend` (Shift, `0x5f2ec7`).
    pub fn dialog_move_left(&mut self, word: bool, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Horizontal { right: false, word }, extend);
        }
        !self.ui_modal_in_front() && self.hud.dialog_move_left(word, extend)
    }

    /// Moves the active dialog's text-entry caret one character (or word)
    /// right.
    pub fn dialog_move_right(&mut self, word: bool, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Horizontal { right: true, word }, extend);
        }
        !self.ui_modal_in_front() && self.hud.dialog_move_right(word, extend)
    }

    /// Moves the active dialog's text-entry caret one visual row up (multiline
    /// fields, `0x5f29f2..0x5f2a90`).
    pub fn dialog_move_up(&mut self, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(
                BioKey::Vertical {
                    down: false,
                    page: false,
                },
                extend,
            );
        }
        !self.ui_modal_in_front() && self.hud.dialog_move_up(extend)
    }

    /// Moves the active dialog's text-entry caret one visual row down (multiline
    /// fields, `0x5f2a90..0x5f2b40`).
    pub fn dialog_move_down(&mut self, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(
                BioKey::Vertical {
                    down: true,
                    page: false,
                },
                extend,
            );
        }
        !self.ui_modal_in_front() && self.hud.dialog_move_down(extend)
    }

    /// Moves the active dialog's text-entry caret to the start of the current
    /// line (or field, `0x5f2c13`), or of the whole text with `whole` (Ctrl).
    pub fn dialog_home(&mut self, whole: bool, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Edge { end: false, whole }, extend);
        }
        !self.ui_modal_in_front() && self.hud.dialog_home(whole, extend)
    }

    /// Moves the active dialog's text-entry caret to the end of the line, or
    /// of the whole text with `whole` (Ctrl).
    pub fn dialog_end(&mut self, whole: bool, extend: bool) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Edge { end: true, whole }, extend);
        }
        !self.ui_modal_in_front() && self.hud.dialog_end(whole, extend)
    }

    /// Toggles the active dialog's text field between inserting and
    /// overwriting (Insert, `0x5f29d8`).
    pub fn dialog_toggle_overwrite(&mut self) -> bool {
        if self.edit_bio_dialog.is_some() {
            return self.edit_bio_key(BioKey::Overwrite, false);
        }
        !self.ui_modal_in_front() && self.hud.dialog_toggle_overwrite()
    }

    /// Pastes into the active dialog's text field (`0x5f473f`): `text`, or
    /// the system clipboard when `None`.
    pub fn dialog_paste(&mut self, text: Option<&str>) -> bool {
        if !self.has_dialog_entry() {
            return false;
        }
        let owned;
        let text = match text {
            Some(text) => text,
            None => {
                owned = self.clipboard_text();
                let Some(text) = owned.as_deref() else {
                    return false;
                };
                text
            }
        };
        // A paste cut short by the field's limit plays the field's
        // `UI_Error` (`+0x19c`, `0x5f47be`), even when part of it went in.
        if let Some((_, editor)) = &mut self.edit_bio_dialog {
            let before = editor.text().chars().count();
            let selected = editor.selected_text().map_or(0, |s| s.chars().count());
            let changed = editor.paste(text);
            let after = editor.text().chars().count();
            if text_field_sounds::pasted(before, selected, after)
                < text_field_sounds::bio_paste_len(text)
            {
                self.play_text_field_error();
            }
            return changed;
        }
        let before = self.dialog_entry_len().unwrap_or(0);
        let selected = self
            .hud
            .dialog_selected_text()
            .map_or(0, |s| s.chars().count());
        let single_line = !self.hud.is_multiline_entry();
        let changed = self.hud.dialog_paste(text);
        let after = self.dialog_entry_len().unwrap_or(0);
        if text_field_sounds::pasted(before, selected, after)
            < text_field_sounds::dialog_paste_len(text, single_line)
        {
            self.play_text_field_error();
        }
        changed
    }

    /// Keeps the dialog clipboard inside this game, leaving the system's
    /// alone, as headless hosts and tests want.
    pub fn use_local_clipboard(&mut self) {
        self.local_clipboard.get_or_insert_with(String::new);
    }

    /// The text on the dialog clipboard: the local one, or the system's. On
    /// macOS that is `pbpaste`'s text, and nothing when it has none (an
    /// image, say), never older text. Elsewhere it is the process's own
    /// buffer, so text copied in other programs is not seen.
    pub(super) fn clipboard_text(&self) -> Option<String> {
        if let Some(local) = &self.local_clipboard {
            return Some(local.clone()).filter(|t| !t.is_empty());
        }
        #[cfg(target_os = "macos")]
        {
            // `pbpaste` falls back to RTF or EPS when the clipboard has no
            // plain text; the original pastes only `CF_TEXT`. Ask what the
            // clipboard holds first, and go on if that cannot be asked.
            if let Ok(info) = std::process::Command::new("osascript")
                .args(["-e", "clipboard info"])
                .output()
                && info.status.success()
            {
                let info = String::from_utf8_lossy(&info.stdout);
                if !["utf8", "string", "Unicode text", "ut16"]
                    .iter()
                    .any(|kind| info.contains(kind))
                {
                    return None;
                }
            }
            let output = std::process::Command::new("pbpaste").output().ok()?;
            if !output.status.success() {
                return None;
            }
            String::from_utf8(output.stdout)
                .ok()
                .filter(|t| !t.is_empty())
        }
        #[cfg(not(target_os = "macos"))]
        {
            crate::coop::clipboard_paste()
        }
    }

    /// Puts `text` on the dialog clipboard, noting a failure. Returns
    /// whether it is there.
    fn copy_to_clipboard(&mut self, text: &str) -> bool {
        if let Some(local) = &mut self.local_clipboard {
            text.clone_into(local);
            true
        } else if let Err(e) = crate::coop::clipboard_copy(text) {
            self.note = Some(format!("Could not copy: {e}"));
            false
        } else {
            true
        }
    }

    /// Copies the active dialog's selected text to the system clipboard
    /// (`0x5f4699`), returning it.
    pub fn dialog_copy(&mut self) -> Option<String> {
        let text = self.active_dialog_selection()?;
        self.copy_to_clipboard(&text).then_some(text)
    }

    /// Cuts the active dialog's selected text to the system clipboard
    /// (`0x5f4724`), returning it.
    pub fn dialog_cut(&mut self) -> Option<String> {
        // Only text that reached the clipboard leaves the field.
        let text = self.active_dialog_selection()?;
        if !self.copy_to_clipboard(&text) {
            return None;
        }
        if let Some((_, editor)) = &mut self.edit_bio_dialog {
            return editor.cut();
        }
        self.hud.dialog_cut()
    }

    fn active_dialog_selection(&self) -> Option<String> {
        if let Some((_, editor)) = &self.edit_bio_dialog {
            return editor.selected_text();
        }
        if self.ui_modal_in_front() {
            return None;
        }
        self.hud.dialog_selected_text()
    }

    /// Selects the word under a double-click at `point` in the active
    /// dialog's text field (`0x5f2c21`).
    pub fn dialog_double_click(&mut self, point: [i32; 2]) -> bool {
        if let Some((_, editor)) = &mut self.edit_bio_dialog {
            return editor.double_click(point, self.view.size);
        }
        !self.ui_modal_in_front() && self.hud.dialog_double_click(point)
    }

    /// A double-click at `point`: selects the word under it in the active
    /// dialog's text field ([`Game::dialog_double_click`]). Anywhere else
    /// a double-click is a second left press, which the host has already
    /// sent ([`Game::press`]): a button's double-click runs its left press
    /// again (`0x5e4b9a`). A family portrait's follow is its right press
    /// ([`Game::right_press`]), not a double-click. True if the frame
    /// changes.
    pub fn double_click(&mut self, point: [i32; 2]) -> bool {
        if self.travel_splash.is_some() {
            return false;
        }
        self.dialog_double_click(point)
    }

    /// A right press at `point` that the panel takes ([`Hud::right_press`]):
    ///
    /// - A Relationships card centres the view on the first person on the
    ///   lot of the card's type (`0x528bbf`, [`Command::CentreOnRelation`]).
    /// - A family portrait toggles the camera's follow of its Sim (`0x1b`
    ///   from `0x5e4bd6`, `0x51b83d` → `0x51c4c3`, [`Command::ToggleFollow`]).
    /// - An action icon cancels its action as a left press does
    ///   (`0x4cb406`).
    /// - Anything else on the panel takes the press and does nothing
    ///   (`0x525be1`), and so does a non-modal dialog's dismiss box
    ///   (`0x5e4bd6`).
    ///
    /// A press taken starts no camera drag. `None` when it is the host's:
    /// the lot, a help balloon or the rest of a non-modal dialog (which
    /// hand the press to the lot view), or a modal, pie menu, co-op window,
    /// cheat console or travel splash up.
    pub fn right_press(&mut self, point: [i32; 2]) -> Option<Outcome> {
        if self.travel_splash.is_some()
            || self.ui_modal_in_front()
            || self.coop_lobby.is_open()
            || self.coop_overlay_buttons.contains(point)
            || self.shell_modal
            || self.cheat_console_open()
            || self.hud.has_pointer_capture()
            // A simulation dialog not yet drawn takes every press.
            || (self.has_dialog() && !self.hud.has_dialog())
        {
            return None;
        }
        let help_open =
            |hud: &Hud| hud.controls.help.is_some() || hud.controls.options.help.is_some();
        let had_help = help_open(&self.hud);
        let command = self
            .hud
            .right_press(point, self.lot.world(), self.lot.residential())?;
        let outcome = match command {
            // A taken press changes nothing, unless it shut a balloon (an
            // action icon's press does, as its left press does).
            Command::Refused { .. } => Outcome {
                redraw: had_help && !help_open(&self.hud),
                ..Outcome::default()
            },
            command => self.command(command, None),
        };
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        Some(outcome)
    }

    /// Drops an armed portrait tip while a modal in front of the panel
    /// (the help reader, a special window, a blocking dialog, a special
    /// panel the lot asks for) or the co-op lobby takes the pointer. True
    /// if one is in front.
    pub(super) fn drop_blocked_portrait_tip(&mut self) -> bool {
        let blocked = self.ui_modal_in_front()
            || self.coop_lobby.is_open()
            || self.hud.has_dialog()
            || self.lot.asking_special_panel().is_some();
        if blocked {
            self.hud.cancel_portrait_tip();
        }
        blocked
    }

    /// Makes a portrait tip armed by a press due at the next draw, as if
    /// its timer had run out: a still frame runs no clock (for the
    /// ratchet's replays).
    #[doc(hidden)]
    pub fn portrait_tip_now(&mut self) {
        self.hud.portrait_tip_now();
    }

    /// Submits the active modal dialog via Enter (activates button 0 if enabled).
    pub fn dialog_submit(&mut self) -> Outcome {
        // The foreground modal takes Enter first, so it never reaches a VM
        // prompt waiting behind it.
        if self.modal_reader_open()
            || self.phonebook_dialog.is_open()
            || self.book_dialog.is_open()
            || self.shop_dialog.is_open()
        {
            return self.dialog_confirm_key(DialogKey::Enter);
        }
        if self.active_special_panel.is_some() || self.destination_picker.is_some() {
            return Outcome::default();
        }
        let Some(command) = self.hud.submit_dialog() else {
            return self.dialog_key_pressed();
        };
        let outcome = self.command(command, None);
        if self.hud.sync_clock_blink(self.lot.world(), self.clock_us) {
            self.blink_dirty = true;
        }
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        outcome
    }

    /// Scrolls the camera when `Edge Scrolling` is enabled (`0x4e6246..0x4e6286`,
    /// `0x4d25b6..0x4d25c7` -> `0x4d45f3` -> `0x4d4709..0x4d4ade`) and the
    /// pointer rests within the 32-pixel windowed edge band of the house
    /// viewport in any mode with no modal dialog or pie menu open. Returns
    /// whether the camera moved or the follow ended.
    pub fn edge_scroll(&mut self, elapsed_us: u64) -> bool {
        if self.camera_dragging || self.edge_scroll_blocked() {
            self.edge_scroll_rem = None;
            return false;
        }
        let Some([px, py]) = self.pointer else {
            self.edge_scroll_rem = None;
            return false;
        };
        // `0x4d45c8` -> `0x4d4843`: subtract the expanded HUD strip height so
        // bottom-edge scrolling triggers at the house viewport bottom and does
        // not pan when hovering over the control panel strip.
        let (vw, vh) = self.house_viewport_size();
        let (w, h) = (vw as i32, vh as i32);
        // `0x4d4586..0x4d45b1`, `0x4d4843`: windowed mode uses a 32-pixel
        // (`0x20`) edge scroll band inside the house viewport.
        const EDGE: i32 = 32;
        if w <= EDGE * 2 || h <= EDGE * 2 || px < 0 || py < 0 || px >= w || py >= h {
            self.edge_scroll_rem = None;
            return false;
        }
        let dir_x: i128 = if px < EDGE {
            1
        } else if px >= w - EDGE {
            -1
        } else {
            0
        };
        let dir_y: i128 = if py < EDGE {
            1
        } else if py >= h - EDGE {
            -1
        } else {
            0
        };
        if dir_x == 0 && dir_y == 0 {
            self.edge_scroll_rem = None;
            return false;
        }
        // `0x4d4b06` -> `0x4d53f7`: entering the scroll mode ends the follow,
        // once, before any whole pixel has moved; the steps after it leave
        // the follow alone.
        let started = self.edge_scroll_rem.is_none();
        let unfollowed = started && self.followed.is_some();
        if started {
            self.set_followed(None);
        }
        let mut rem = self.edge_scroll_rem.unwrap_or_default();
        if dir_x == 0 || dir_x * rem[0] < 0 {
            rem[0] = 0;
        }
        if dir_y == 0 || dir_y * rem[1] < 0 {
            rem[1] = 0;
        }
        self.edge_scroll_rem = Some(rem);
        // `0x4d4440`: `[esi + 0x60] = -562.5` px/s and `[esi + 0x64] = 562.5` px/s.
        // Straight edges (`0x4d4839`, `0x4d4946`, `0x4d499d`, `0x4d4a06`) scroll
        // at 562.5 px/s = 9 / 16_000 px/us exactly. Corners (`0x4d4893`,
        // `0x4d48f9`) start at raw `(±1125.0, ±562.5)` and are normalized by
        // `0x4d4ab0..0x4d4ad8` (`0x4d4ab5`) to magnitude 562.5 px/s
        // (`(1125 / sqrt(5), 562.5 / sqrt(5))` px/s). `0x4d50ef..0x4d5160` caps
        // each step at 100 ms and skips movement when `dt == 0`.
        if elapsed_us == 0 {
            return unfollowed;
        }
        const SCALE: i128 = 16_000_000_000;
        const STRAIGHT_PER_US: i128 = 9_000_000; // 562.5 px/s exactly
        const CORNER_X_PER_US: i128 = 8_049_845; // 1125 / sqrt(5) px/s
        const CORNER_Y_PER_US: i128 = 4_024_922; // 562.5 / sqrt(5) px/s
        let (rate_x, rate_y) = if dir_x != 0 && dir_y != 0 {
            (CORNER_X_PER_US, CORNER_Y_PER_US)
        } else {
            (STRAIGHT_PER_US, STRAIGHT_PER_US)
        };
        let dt_us = i128::from(elapsed_us.min(100_000));
        let acc_x = rem[0] + dir_x * dt_us * rate_x;
        let acc_y = rem[1] + dir_y * dt_us * rate_y;
        let dx = (acc_x / SCALE) as i32;
        let dy = (acc_y / SCALE) as i32;
        self.edge_scroll_rem = Some([acc_x % SCALE, acc_y % SCALE]);
        if dx == 0 && dy == 0 {
            return unfollowed;
        }
        // `0x4d5160` -> `0x4a81cc`: an edge-scroll step moves the view
        // directly without clearing `[view + 0x1a4]` (the 250 ms smooth
        // glide) and without ending follow. On each rendered frame,
        // `0x4a8b3e..0x4a8b6c` steps an active glide at `now` until it
        // finishes, after which `0x4a8a18..0x4a8a32` holds the camera on the
        // followed person. Leaving the camera untouched while a smooth pan or
        // live follow is active avoids displacing the glide or jittering by
        // one frame when `Enter` is pressed during an ongoing edge scroll.
        if self.camera_pan.is_some() || self.follow_holds_camera() {
            return unfollowed;
        }
        let moved = self.move_camera(Move::Scroll([dx, dy]));
        if moved && let Some(point) = self.pointer {
            let _ = self.refresh_mode_hover(point);
        }
        moved || unfollowed
    }

    /// Whether camera follow currently targets a live person on the lot.
    pub(super) fn follow_holds_camera(&self) -> bool {
        self.followed.is_some_and(|person| {
            self.lot
                .world()
                .objects
                .get(&person)
                .is_some_and(|o| o.person.is_some())
        })
    }

    /// Whether edge scrolling is off or something in front of the lot holds
    /// it: a dialog, the help reader, the pie menu, the cheat console, the
    /// co-op lobby or the destination picker.
    pub(super) fn edge_scroll_blocked(&self) -> bool {
        !self.hud.controls.options.play.edge_scrolling
            || self.hud.has_ui_dialog()
            || self.modal_reader_open()
            || self.lot.asking().is_some()
            || self.lot.asking_special_panel().is_some()
            || self.shop_dialog.is_open()
            || self.book_dialog.is_open()
            || self.phonebook_dialog.is_open()
            || self.hud.menu.is_some()
            || self.cheat_console_open()
            || self.coop_lobby.is_open()
            || self.destination_picker.is_some()
            || self.travel_splash.is_some()
    }

    /// Ends the scroll mode while the edge scroll is not run (a drag, or a
    /// shell window in front), so the next one starts afresh and ends the
    /// follow again (`0x4d53f7`).
    pub fn end_edge_scroll(&mut self) {
        self.edge_scroll_rem = None;
    }

    /// Refreshes Buy/Build hover previews (including held furniture in Build
    /// mode) or Live pointer following after pointer movement or edge scrolling.
    pub(super) fn refresh_mode_hover(&mut self, point: [i32; 2]) -> bool {
        if self.hud.controls.mode == Mode::Buy {
            if !self.over_panel(point) || self.buy_dragging.is_some() {
                self.hover_buy(point)
            } else {
                self.hide_buy_cursor()
            }
        } else if self.hud.controls.mode == Mode::Build {
            if self.buy_selected.is_some()
                || self.buy_cursor.is_some()
                || self.coop_buy_preview.is_some()
            {
                if !self.over_panel(point) || self.buy_dragging.is_some() {
                    self.hover_buy(point)
                } else {
                    self.hide_buy_cursor()
                }
            } else if !self.over_panel(point) {
                self.hover_build(point)
            } else if self.build_drag.is_none() {
                self.hide_build_cursor()
            } else {
                false
            }
        } else {
            self.follow()
        }
    }
}
