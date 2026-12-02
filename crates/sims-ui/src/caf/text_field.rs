//! Text entry fields: the text, the caret and its blink.

use super::*;

/// Caret and blink state for the currently focused `cTSWinTextEdit2` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextFieldState {
    pub caret: usize,
    pub caret_visible: bool,
    pub blink_since_us: u64,
}

impl Default for TextFieldState {
    fn default() -> Self {
        Self {
            caret: 0,
            caret_visible: true,
            blink_since_us: 0,
        }
    }
}

impl TextFieldState {
    pub(super) fn reset_to_end(&mut self, text: &str, clock_us: u64) {
        self.caret = text.chars().count();
        self.caret_visible = true;
        self.blink_since_us = clock_us;
    }

    pub(super) fn sync_blink(&mut self, clock_us: u64) -> bool {
        if clock_us.saturating_sub(self.blink_since_us) >= CARET_BLINK_US {
            self.caret_visible = !self.caret_visible;
            self.blink_since_us = clock_us;
            true
        } else {
            false
        }
    }

    pub(super) fn insert_char(
        &mut self,
        text: &mut String,
        ch: char,
        max_chars: usize,
        multiline: bool,
    ) -> bool {
        if ch.is_control() && !(multiline && ch == '\n') {
            return false;
        }
        let len = text.chars().count();
        if len >= max_chars {
            return false;
        }
        let pos = self.caret.min(len);
        let byte = char_byte_index(text, pos);
        text.insert(byte, ch);
        self.caret = pos + 1;
        self.caret_visible = true;
        true
    }

    pub(super) fn backspace(&mut self, text: &mut String) -> bool {
        let len = text.chars().count();
        let pos = self.caret.min(len);
        if pos == 0 {
            return false;
        }
        let start = char_byte_index(text, pos - 1);
        let end = char_byte_index(text, pos);
        text.replace_range(start..end, "");
        self.caret = pos - 1;
        self.caret_visible = true;
        true
    }

    pub(super) fn delete(&mut self, text: &mut String) -> bool {
        let len = text.chars().count();
        let pos = self.caret.min(len);
        if pos >= len {
            return false;
        }
        let start = char_byte_index(text, pos);
        let end = char_byte_index(text, pos + 1);
        text.replace_range(start..end, "");
        self.caret_visible = true;
        true
    }

    pub(super) fn move_left(&mut self) {
        self.caret = self.caret.saturating_sub(1);
        self.caret_visible = true;
    }

    pub(super) fn move_home(&mut self) {
        self.caret = 0;
        self.caret_visible = true;
    }
}

pub(super) fn char_byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte, _)| byte)
}
