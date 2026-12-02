//! The album dialog's pointer, scroll and key input.

use super::*;

impl PhotoAlbumDialog {
    /// Updates hover state for pointer movement.
    pub fn handle_pointer_move(
        &mut self,
        pos: [i32; 2],
        screen: [i32; 2],
        snapshot: &AlbumSnapshot,
    ) {
        if !self.open {
            return;
        }
        self.sync_snapshot(snapshot);
        self.pointer = Some(pos);
        let layout = self.layout(screen[0], screen[1]);
        self.hovered = self.hit_test(&layout, pos);
    }

    /// Handles a mouse press inside the modal. Returns `true` if the modal
    /// consumed the click (modal blocks clicks behind it while open).
    pub fn handle_pointer_down(
        &mut self,
        pos: [i32; 2],
        screen: [i32; 2],
        snapshot: &AlbumSnapshot,
    ) -> bool {
        if !self.open {
            return false;
        }
        self.sync_snapshot(snapshot);
        self.pointer = Some(pos);
        let layout = self.layout(screen[0], screen[1]);
        let hit = self.hit_test(&layout, pos);
        self.hovered = hit;
        if let Some(ctrl) = hit
            && self.control_enabled(ctrl, snapshot)
        {
            self.pressed = Some(ctrl);
        } else {
            self.pressed = None;
        }
        true
    }

    /// Handles a mouse release inside the modal, firing press-bound commands.
    pub fn handle_pointer_up(
        &mut self,
        pos: [i32; 2],
        screen: [i32; 2],
        snapshot: &AlbumSnapshot,
    ) -> Vec<AlbumCommand> {
        let mut cmds = Vec::new();
        if !self.open {
            self.pressed = None;
            return cmds;
        }
        self.sync_snapshot(snapshot);
        self.pointer = Some(pos);
        let layout = self.layout(screen[0], screen[1]);
        let hit = self.hit_test(&layout, pos);
        self.hovered = hit;
        let pressed = self.pressed.take();
        let Some(ctrl) = pressed else {
            return cmds;
        };
        if hit != Some(ctrl) || !self.control_enabled(ctrl, snapshot) {
            return cmds;
        }

        let idx = self.selected_index(snapshot);
        match ctrl {
            ControlId::Done => {
                if let Some(save) = self.commit_edits() {
                    cmds.push(save);
                }
                self.close();
                cmds.push(AlbumCommand::Close);
            }
            ControlId::First => {
                cmds.extend(self.switch_to_index(snapshot, 0));
            }
            ControlId::Prev => {
                if let Some(i) = idx
                    && i > 0
                {
                    cmds.extend(self.switch_to_index(snapshot, i - 1));
                }
            }
            ControlId::Next => {
                if let Some(i) = idx
                    && i + 1 < snapshot.entries.len()
                {
                    cmds.extend(self.switch_to_index(snapshot, i + 1));
                }
            }
            ControlId::Last => {
                if !snapshot.entries.is_empty() {
                    cmds.extend(self.switch_to_index(snapshot, snapshot.entries.len() - 1));
                }
            }
            ControlId::MoveEarlier(id) => {
                if let Some(i) = idx
                    && i > 0
                {
                    if let Some(save) = self.commit_edits() {
                        cmds.push(save);
                    }
                    self.pending_delete = None;
                    cmds.push(AlbumCommand::MoveEntry {
                        id,
                        new_index: i - 1,
                    });
                }
            }
            ControlId::MoveLater(id) => {
                if let Some(i) = idx
                    && i + 1 < snapshot.entries.len()
                {
                    if let Some(save) = self.commit_edits() {
                        cmds.push(save);
                    }
                    self.pending_delete = None;
                    cmds.push(AlbumCommand::MoveEntry {
                        id,
                        new_index: i + 1,
                    });
                }
            }
            ControlId::Delete(id) => {
                self.pending_delete = Some(id);
                self.focus = None;
            }
            ControlId::ConfirmDeleteYes(id) => {
                self.pending_delete = None;
                self.dirty = false;
                cmds.push(AlbumCommand::DeleteEntry(id));
            }
            ControlId::ConfirmDeleteNo => {
                self.pending_delete = None;
            }
            ControlId::Save(_) => {
                if let Some(save) = self.commit_edits() {
                    cmds.push(save);
                }
            }
            ControlId::TitleBox => {
                self.focus = Some(EditFocus::Title);
                self.title_cursor = self.draft_title.len();
                self.blink_us = 0;
            }
            ControlId::CaptionBox => {
                self.focus = Some(EditFocus::Caption);
                self.caption_cursor = self.draft_caption.len();
                self.blink_us = 0;
            }
        }

        cmds
    }

    /// Scrolls the caption by mouse wheel while the pointer is over it.
    pub fn handle_scroll(
        &mut self,
        delta_lines: i32,
        screen: [i32; 2],
        snapshot: &AlbumSnapshot,
        art: &Art,
    ) {
        if !self.open || delta_lines == 0 {
            return;
        }
        self.sync_snapshot(snapshot);
        let layout = self.layout(screen[0], screen[1]);
        if let Some(pos) = self.pointer
            && layout.caption_box.contains(pos[0], pos[1])
        {
            let font = art.font(10);
            let max_w = (layout.caption_box.width - 12).max(24);
            let wrapped = wrap_text_ranges(&self.draft_caption, font, max_w);
            let visible_lines = caption_visible_lines(&layout.caption_box, font);
            let max_scroll = wrapped.len().saturating_sub(visible_lines);
            if delta_lines > 0 {
                self.caption_scroll_line =
                    (self.caption_scroll_line + delta_lines as usize).min(max_scroll);
            } else {
                self.caption_scroll_line = self
                    .caption_scroll_line
                    .saturating_sub(delta_lines.unsigned_abs() as usize);
            }
        }
    }

    /// Handles keyboard input for navigation, editing, and shortcuts.
    pub fn handle_key(
        &mut self,
        key: AlbumKey,
        screen: [i32; 2],
        snapshot: &AlbumSnapshot,
        art: &Art,
    ) -> Vec<AlbumCommand> {
        let mut cmds = Vec::new();
        if !self.open {
            return cmds;
        }
        self.sync_snapshot(snapshot);
        let layout = self.layout(screen[0], screen[1]);

        if key == AlbumKey::SaveShortcut {
            if let Some(save) = self.commit_edits() {
                cmds.push(save);
            }
            return cmds;
        }

        if let Some(focus) = self.focus {
            self.handle_edit_key(focus, key, &layout, art);
            return cmds;
        }

        // Unfocused modal navigation
        let idx = self.selected_index(snapshot);
        match key {
            AlbumKey::Escape => {
                if self.pending_delete.is_some() {
                    self.pending_delete = None;
                } else {
                    if let Some(save) = self.commit_edits() {
                        cmds.push(save);
                    }
                    self.close();
                    cmds.push(AlbumCommand::Close);
                }
            }
            AlbumKey::Tab => {
                if idx.is_some() {
                    self.focus = Some(EditFocus::Title);
                    self.blink_us = 0;
                }
            }
            AlbumKey::Left | AlbumKey::PageUp => {
                if let Some(i) = idx
                    && i > 0
                {
                    cmds.extend(self.switch_to_index(snapshot, i - 1));
                }
            }
            AlbumKey::Right | AlbumKey::PageDown => {
                if let Some(i) = idx
                    && i + 1 < snapshot.entries.len()
                {
                    cmds.extend(self.switch_to_index(snapshot, i + 1));
                }
            }
            AlbumKey::Home => {
                if !snapshot.entries.is_empty() {
                    cmds.extend(self.switch_to_index(snapshot, 0));
                }
            }
            AlbumKey::End => {
                if !snapshot.entries.is_empty() {
                    cmds.extend(self.switch_to_index(snapshot, snapshot.entries.len() - 1));
                }
            }
            AlbumKey::Delete => {
                if let Some(id) = self.selected_id {
                    self.pending_delete = Some(id);
                }
            }
            AlbumKey::Enter => {
                if let Some(pending) = self.pending_delete.take() {
                    self.dirty = false;
                    cmds.push(AlbumCommand::DeleteEntry(pending));
                }
            }
            _ => {}
        }

        cmds
    }

    fn handle_edit_key(
        &mut self,
        focus: EditFocus,
        key: AlbumKey,
        layout: &AlbumLayout,
        art: &Art,
    ) {
        self.blink_us = 0;
        match focus {
            EditFocus::Title => match key {
                AlbumKey::Escape => {
                    self.focus = None;
                }
                AlbumKey::Tab | AlbumKey::Enter => {
                    self.focus = Some(EditFocus::Caption);
                }
                AlbumKey::Left => {
                    self.title_cursor = prev_char_boundary(&self.draft_title, self.title_cursor);
                }
                AlbumKey::Right => {
                    self.title_cursor = next_char_boundary(&self.draft_title, self.title_cursor);
                }
                AlbumKey::Home => {
                    self.title_cursor = 0;
                }
                AlbumKey::End => {
                    self.title_cursor = self.draft_title.len();
                }
                AlbumKey::Backspace => {
                    if self.title_cursor > 0 {
                        let prev = prev_char_boundary(&self.draft_title, self.title_cursor);
                        self.draft_title.drain(prev..self.title_cursor);
                        self.title_cursor = prev;
                        self.dirty = true;
                    }
                }
                AlbumKey::Delete => {
                    if self.title_cursor < self.draft_title.len() {
                        let next = next_char_boundary(&self.draft_title, self.title_cursor);
                        self.draft_title.drain(self.title_cursor..next);
                        self.dirty = true;
                    }
                }
                AlbumKey::Char(ch)
                    if !ch.is_control() && self.draft_title.chars().count() < MAX_TITLE_LEN =>
                {
                    self.draft_title.insert(self.title_cursor, ch);
                    self.title_cursor += ch.len_utf8();
                    self.dirty = true;
                }
                _ => {}
            },
            EditFocus::Caption => {
                let font = art.font(10);
                let max_w = (layout.caption_box.width - 12).max(24);
                match key {
                    AlbumKey::Escape => {
                        self.focus = None;
                    }
                    AlbumKey::Tab => {
                        self.focus = None;
                    }
                    AlbumKey::Left => {
                        self.caption_cursor =
                            prev_char_boundary(&self.draft_caption, self.caption_cursor);
                    }
                    AlbumKey::Right => {
                        self.caption_cursor =
                            next_char_boundary(&self.draft_caption, self.caption_cursor);
                    }
                    AlbumKey::Home => {
                        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
                        let (line_idx, _) = locate_cursor(&lines, self.caption_cursor);
                        if let Some(line) = lines.get(line_idx) {
                            self.caption_cursor = line.start;
                        }
                    }
                    AlbumKey::End => {
                        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
                        let (line_idx, _) = locate_cursor(&lines, self.caption_cursor);
                        if let Some(line) = lines.get(line_idx) {
                            self.caption_cursor = line.end;
                        }
                    }
                    AlbumKey::Up => {
                        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
                        let (line_idx, col_chars) = locate_cursor(&lines, self.caption_cursor);
                        if line_idx > 0
                            && let Some(target) = lines.get(line_idx - 1)
                        {
                            self.caption_cursor = advance_chars(
                                &self.draft_caption,
                                target.start,
                                target.end,
                                col_chars,
                            );
                        }
                    }
                    AlbumKey::Down => {
                        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
                        let (line_idx, col_chars) = locate_cursor(&lines, self.caption_cursor);
                        if let Some(target) = lines.get(line_idx + 1) {
                            self.caption_cursor = advance_chars(
                                &self.draft_caption,
                                target.start,
                                target.end,
                                col_chars,
                            );
                        }
                    }
                    AlbumKey::Enter => {
                        if self.draft_caption.chars().count() < MAX_CAPTION_LEN {
                            self.draft_caption.insert(self.caption_cursor, '\n');
                            self.caption_cursor += 1;
                            self.dirty = true;
                        }
                    }
                    AlbumKey::Backspace => {
                        if self.caption_cursor > 0 {
                            let prev = prev_char_boundary(&self.draft_caption, self.caption_cursor);
                            self.draft_caption.drain(prev..self.caption_cursor);
                            self.caption_cursor = prev;
                            self.dirty = true;
                        }
                    }
                    AlbumKey::Delete => {
                        if self.caption_cursor < self.draft_caption.len() {
                            let next = next_char_boundary(&self.draft_caption, self.caption_cursor);
                            self.draft_caption.drain(self.caption_cursor..next);
                            self.dirty = true;
                        }
                    }
                    AlbumKey::Char(ch)
                        if !ch.is_control()
                            && self.draft_caption.chars().count() < MAX_CAPTION_LEN =>
                    {
                        self.draft_caption.insert(self.caption_cursor, ch);
                        self.caption_cursor += ch.len_utf8();
                        self.dirty = true;
                    }
                    _ => {}
                }
                self.ensure_caption_caret_visible(&layout.caption_box, font);
            }
        }
    }

    fn ensure_caption_caret_visible(&mut self, box_rect: &Rect, font: Option<&Font>) {
        let max_w = (box_rect.width - 12).max(24);
        let lines = wrap_text_ranges(&self.draft_caption, font, max_w);
        let (line_idx, _) = locate_cursor(&lines, self.caption_cursor);
        let visible = caption_visible_lines(box_rect, font);
        if line_idx < self.caption_scroll_line {
            self.caption_scroll_line = line_idx;
        } else if line_idx >= self.caption_scroll_line + visible {
            self.caption_scroll_line = line_idx + 1 - visible;
        }
        let max_scroll = lines.len().saturating_sub(visible);
        self.caption_scroll_line = self.caption_scroll_line.min(max_scroll);
    }
}
