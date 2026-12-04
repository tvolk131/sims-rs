//! The Options and notice dialogs, and typing, editing and pressing in a dialog.

use super::*;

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
        self.dialog_view_size = Some(view_size);
        self.dialog = dialog::layout(view_size, &message, &self.art);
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
        self.dialog_view_size = Some(view_size);
        self.dialog = dialog::layout(view_size, &message, &self.art);
        self.ui_dialog = Some((OptionsDialog::Notice, message));
        self.start_dialog_fade();
        self.menu = None;
        self.close_camera_strip();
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
        self.dialog_view_size = Some(view_size);
        self.dialog = dialog::layout(view_size, &message, &self.art);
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
                .and_then(|size| dialog::layout(size, message, &self.art))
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
        let activated = point.is_some_and(|[x, y]| {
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
        let activated = point.is_some_and(|[x, y]| {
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
        if let (Some([x, _]), Some(rect)) = (point, hud::slider_rect(&self.items, channel)) {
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
            .and_then(|m| dialog::layout(size, m, &self.art));
    }

    /// Releases a held Options action button (`0x514170..0x514176`,
    /// `0x5e45d2..0x5e45f3`), activating it only when `point` is still inside
    /// that button's current layout rectangle.
    pub fn release_options_action(&mut self, point: Option<[i32; 2]>) -> (bool, Option<Command>) {
        self.controls.pressed_options_action = None;
        let Some(action) = self.pressed_options_action.take() else {
            return (false, None);
        };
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
    pub fn confirm_key(&mut self, key: DialogKey) -> Option<Command> {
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
        self.dialog_state.pressed_button = None;
        Some(Command::AnswerDialog {
            caller,
            button: u8::try_from(button).ok()?,
        })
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
