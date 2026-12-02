//! A shown dialog's state: the pressed button, the text entry's caret and selection, and the clipboard.

use super::*;

/// Interactive visual and text-editing state of an open modal dialog
/// (`cTSWinMsgBox` + `cTSWinTextEdit2`, `0x5f2000..0x5f2388`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogState {
    /// Whether the single-line `cTSWinTextEdit2` field currently has keyboard
    /// focus (controls the 1 px border and blinking caret at `0x5f21d5..0x5f2366`).
    pub focused: bool,
    /// Caret position in characters (`0..=text.chars().count()`), or `None`
    /// to place the caret at the end of `message.entry`.
    pub caret: Option<usize>,
    /// Preferred visual wrapped line for the caret in multiline fields when
    /// `caret` sits on a soft-wrap boundary shared by two rows
    /// (`0x5f2475..0x5f2522`, `0x5f29f2..0x5f2c13`).
    pub caret_line: Option<usize>,
    /// Active text selection range `(start, end)` in characters (`start < end`),
    /// matching `cTSWinTextEdit2::SetText` initial all-selection for nonempty
    /// text (`0x523879..0x523887`, `0x5f462f..0x5f4685`, drawn at `0x5f2107..0x5f2125`).
    pub selection: Option<(usize, usize)>,
    /// Selection anchor character index while a mouse-drag selection is
    /// captured in `active_field` (`[esi + 0x157]` at `0x5f27a6..0x5f2887`).
    pub dragging_entry: Option<usize>,
    /// Pointer coordinate where the active `dragging_entry` press landed, so a
    /// same-position `CursorMoved` emitted by macOS/winit before mouse-up does
    /// not re-hit-test against a scroll offset shifted by the click.
    pub(super) drag_origin: Option<[i32; 2]>,
    /// Whether the blinking caret is currently on its visible half-period
    /// (`[esi + 0x15c]`, toggled every [`CARET_BLINK_US`] = 500 ms at `0x5f203e`).
    pub caret_visible: bool,
    /// Timestamp (`clock_us`) when `caret_visible` last toggled.
    pub(super) blink_since: Option<u64>,
    /// Which text field is currently active: `0` for `message.entry` (default,
    /// or Lot Name on a Save Card) and `1` for `message.secondary_entry` (Lot
    /// Description on an edit-mode Save Card, `0x50db31`).
    pub active_field: u8,
    /// Index of the button currently held down (draws `WinBtn.bmp` cell 1
    /// with cyan text `[0, 255, 255]` per `0x4ff509..0x4ff538`).
    pub pressed_button: Option<usize>,
    /// Bitmask of disabled buttons (bit `i` disables button `i`, drawing
    /// `WinBtn.bmp` cell 3 with dim text `[0x40, 0x5d, 0x5f]`).
    pub disabled_buttons: u8,
    /// Per field (`active_field` 0 and 1), whether typing overwrites the
    /// character at the caret instead of inserting before it. Each
    /// `cTSWinTextEdit2` keeps its own flag (`[esi + 0x13c] == 1`, toggled
    /// by Insert at `0x5f29d8`; [`DialogState::toggle_overwrite`]).
    pub(super) overwrite: [bool; 2],
    pub(super) primary_multiline_limit: Option<usize>,
    /// The font size the fields wrap and hit-test in.
    pub(super) entry_font: u8,
    /// A radio dialog's checked row: the first when it opens
    /// (`0x527400..0x527422`), then the last one clicked (`0x52780f`).
    pub choice: usize,
    /// The radio row whose box is held down, checked when the press is
    /// let go over it.
    pub pressed_choice: Option<usize>,
    /// Optional explicit top visual row for multiline text fields equipped with
    /// a vertical scrollbar (`cWinEditBio`, `0x50d2b0` -> `0x5f4afa(1)`). When
    /// `None`, vertical scrolling follows the caret row automatically.
    pub(crate) scroll_row: Option<usize>,
}

/// Save Card multiline Lot Description styling (`0x50db67..0x50dc4a`):
/// font slot 10 (`[0x6f2aec]`), black fill (`0`), white text/caret (`[0x6f2a98]`),
/// and no focus outline (`0x5f44ef(0)`, `0x5f44fc(0)`).
pub(super) const SAVE_CARD_DESC_FONT: u8 = 10;
pub(super) const SAVE_CARD_DESC_FILL: [u8; 3] = [0, 0, 0];
pub(super) const SAVE_CARD_DESC_INK: [u8; 3] = [255, 255, 255];

impl Default for DialogState {
    fn default() -> Self {
        Self {
            focused: true,
            caret: None,
            caret_line: None,
            selection: None,
            dragging_entry: None,
            drag_origin: None,
            caret_visible: true,
            blink_since: None,
            active_field: 0,
            pressed_button: None,
            disabled_buttons: 0,
            overwrite: [false; 2],
            primary_multiline_limit: None,
            entry_font: BODY_FONT,
            choice: 0,
            pressed_choice: None,
            scroll_row: None,
        }
    }
}

impl DialogState {
    /// Creates initial interactive state for `message`: for a nonempty text
    /// entry (`0x523879..0x523887` -> `0x5f462f..0x5f4685`), selects the entire
    /// prefilled text `(0, len)` so the first character typed replaces it.
    pub fn for_message(message: &Message) -> Self {
        let mut state = Self::default();
        if let Some(text) = &message.entry {
            let len = text.chars().count();
            state.caret = Some(len);
            if len > 0 {
                state.selection = Some((0, len));
            }
        }
        state
    }

    /// A standalone multiline field of at most `limit` bytes, laid out in
    /// the `font` size.
    pub(crate) fn for_multiline_entry(message: &Message, limit: usize, font: u8) -> Self {
        Self {
            primary_multiline_limit: Some(limit),
            entry_font: font,
            ..Self::for_message(message)
        }
    }

    /// Returns the normalized active selection `(start, end)` clamped to `len`,
    /// or `None` when empty or unset.
    pub fn selection_in(&self, len: usize) -> Option<(usize, usize)> {
        let (a, b) = self.selection?;
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let start = start.min(len);
        let end = end.min(len);
        (start < end).then_some((start, end))
    }

    /// Whether button `index` is disabled.
    pub fn is_disabled(&self, index: usize) -> bool {
        index < 8 && (self.disabled_buttons & (1 << index)) != 0
    }

    /// Marks button `index` enabled or disabled.
    pub fn set_disabled(&mut self, index: usize, disabled: bool) {
        if index < 8 {
            if disabled {
                self.disabled_buttons |= 1 << index;
            } else {
                self.disabled_buttons &= !(1 << index);
            }
        }
    }

    /// Advances the 500 ms `cTSWinTextEdit2` caret blink timer (`0x5f203e`),
    /// returning whether `caret_visible` flipped.
    pub fn sync_blink(&mut self, clock_us: u64) -> bool {
        if !self.focused {
            let was = self.caret_visible;
            self.caret_visible = false;
            self.blink_since = None;
            return was;
        }
        let Some(since) = self.blink_since else {
            self.blink_since = Some(clock_us);
            return false;
        };
        if clock_us.saturating_sub(since) >= CARET_BLINK_US {
            self.caret_visible = !self.caret_visible;
            self.blink_since = Some(clock_us);
            return true;
        }
        false
    }

    /// Exact microseconds until the focused `cTSWinTextEdit2` caret next flips
    /// visibility, or `None` when no text field is focused.
    pub fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        if !self.focused {
            return None;
        }
        match self.blink_since {
            None => Some(CARET_BLINK_US),
            Some(since) => {
                let elapsed = clock_us.saturating_sub(since);
                Some(CARET_BLINK_US.saturating_sub(elapsed).max(1_000))
            }
        }
    }

    /// Resets the caret to visible on user typing or cursor movement.
    fn reset_blink(&mut self) {
        self.caret_visible = true;
        self.blink_since = None;
    }

    fn font_for_field(&self, field_idx: u8, save_card: bool) -> u8 {
        if field_idx == 1 && save_card {
            SAVE_CARD_DESC_FONT
        } else {
            self.entry_font
        }
    }

    /// Computes wrapped visual `(char_start, char_end)` line ranges for a
    /// multiline entry field using `layout` + `art` when available, or explicit
    /// `'\n'` line boundaries as fallback.
    fn multiline_lines(
        &self,
        text: &str,
        save_card: bool,
        layout: Option<&Layout>,
        art: Option<&Art>,
    ) -> Vec<(usize, usize)> {
        let font_size = self.font_for_field(self.active_field, save_card);
        if let (Some(field), Some(font)) = (
            layout.and_then(|l| {
                if self.active_field == 1 {
                    l.secondary_entry
                } else {
                    l.entry
                }
            }),
            art.and_then(|a| a.font(font_size).or_else(|| a.font(self.entry_font))),
        ) {
            let wrap_w = (field.width - 8).max(16);
            return wrap_multiline_ranges(font, text, wrap_w);
        }
        let chars: Vec<char> = text.chars().collect();
        let mut ranges = Vec::new();
        let mut start = 0;
        while start <= chars.len() {
            let mut nl = start;
            while nl < chars.len() && chars[nl] != '\n' {
                nl += 1;
            }
            ranges.push((start, nl));
            if nl == chars.len() {
                break;
            }
            start = nl + 1;
        }
        if ranges.is_empty() {
            ranges.push((0, 0));
        }
        ranges
    }

    /// Current caret index clamped to `text`'s character count.
    pub fn caret_in(&self, text: &str) -> usize {
        let len = text.chars().count();
        self.caret.map_or(len, |c| c.min(len))
    }

    fn primary_entry_limit(&self, message: &Message) -> usize {
        self.primary_multiline_limit
            .unwrap_or(if message.save_card {
                SAVE_CARD_NAME_MOST
            } else {
                ENTRY_MOST
            })
    }

    /// Returns the active editable text field on `message` and its character limit.
    fn active_text<'a>(&self, message: &'a Message) -> Option<(&'a str, usize)> {
        if self.active_field == 1
            && let Some(desc) = &message.secondary_entry
        {
            return Some((desc.as_str(), SAVE_CARD_DESC_MOST));
        }
        let max = self.primary_entry_limit(message);
        message.entry.as_deref().map(|s| (s, max))
    }

    /// Returns mutable access to the active editable text field and its limit.
    fn active_text_mut<'a>(&self, message: &'a mut Message) -> Option<(&'a mut String, usize)> {
        if self.active_field == 1 && message.secondary_entry.is_some() {
            return message
                .secondary_entry
                .as_mut()
                .map(|s| (s, SAVE_CARD_DESC_MOST));
        }
        let max = self.primary_entry_limit(message);
        message.entry.as_mut().map(|s| (s, max))
    }

    /// Switches keyboard focus between `entry` (Lot Name) and `secondary_entry`
    /// (Lot Description) on a multi-field Save Card (`Tab`).
    pub fn switch_field(&mut self, message: &Message) -> bool {
        if message.entry.is_none() || message.secondary_entry.is_none() {
            return false;
        }
        self.active_field = if self.active_field == 0 { 1 } else { 0 };
        self.focused = true;
        self.caret_line = None;
        self.dragging_entry = None;
        if let Some((text, _)) = self.active_text(message) {
            let len = text.chars().count();
            self.caret = Some(len);
            self.selection = (len > 0).then_some((0, len));
        }
        self.reset_blink();
        true
    }

    /// Whether the currently focused field is the multiline Lot Description
    /// box on an edit-mode Save Card (`0x50db98..0x50dba0`, `0x5f28b6..0x5f28f9`).
    pub fn is_multiline(&self, message: &Message) -> bool {
        (self.active_field == 1 && message.save_card && message.secondary_entry.is_some())
            || (self.active_field == 0 && self.primary_multiline_limit.is_some())
    }

    /// Inserts `ch` at the caret position (replacing any active selection
    /// first, `0x5f462f..0x5f4685`) if an editable entry is present, within
    /// its character limit, and not a disallowed control character (`'\n'` is
    /// accepted in multiline Lot Description fields per `0x5f28b6..0x5f28f9`).
    pub fn insert(&mut self, message: &mut Message, ch: char) -> bool {
        let valid = if self.primary_multiline_limit.is_some() {
            windows_multiline_char(ch)
        } else {
            !ch.is_control() || (ch == '\n' && self.is_multiline(message))
        };
        if !self.focused || !valid {
            return false;
        }
        let Some((text, limit)) = self.active_text_mut(message) else {
            return false;
        };
        self.dragging_entry = None;
        let len = text.chars().count();
        if let Some((start, end)) = self.selection_in(len) {
            let b0 = char_byte_index(text, start);
            let b1 = char_byte_index(text, end);
            text.replace_range(b0..b1, "");
            text.insert(b0, ch);
            self.selection = None;
            self.caret = Some(start + 1);
            self.caret_line = None;
            self.reset_blink();
            return true;
        }
        let pos = self.caret.map_or(len, |c| c.min(len));
        // Overwrite mode (`0x5f347b`) replaces the character at the caret,
        // so it works at the length limit too; at the end of the text it
        // inserts like insert mode.
        if self.overwrite() && pos < len {
            let b0 = char_byte_index(text, pos);
            let b1 = char_byte_index(text, pos + 1);
            text.replace_range(b0..b1, ch.encode_utf8(&mut [0; 4]));
            self.caret = Some(pos + 1);
            self.caret_line = None;
            self.reset_blink();
            return true;
        }
        if len >= limit {
            return false;
        }
        let byte_idx = char_byte_index(text, pos);
        text.insert(byte_idx, ch);
        self.caret = Some(pos + 1);
        self.caret_line = None;
        self.reset_blink();
        true
    }

    /// Deletes the active selection or the character before the caret (Backspace).
    pub fn backspace(&mut self, message: &mut Message) -> bool {
        if !self.focused {
            return false;
        }
        let Some((text, _)) = self.active_text_mut(message) else {
            return false;
        };
        self.dragging_entry = None;
        let len = text.chars().count();
        if let Some((start, end)) = self.selection_in(len) {
            let b0 = char_byte_index(text, start);
            let b1 = char_byte_index(text, end);
            text.replace_range(b0..b1, "");
            self.selection = None;
            self.caret = Some(start);
            self.caret_line = None;
            self.reset_blink();
            return true;
        }
        let pos = self.caret.map_or(len, |c| c.min(len));
        if pos == 0 {
            return false;
        }
        let start = char_byte_index(text, pos - 1);
        let end = char_byte_index(text, pos);
        text.replace_range(start..end, "");
        self.caret = Some(pos - 1);
        self.caret_line = None;
        self.reset_blink();
        true
    }

    /// Deletes the active selection or the character at the caret (Delete).
    pub fn delete(&mut self, message: &mut Message) -> bool {
        if !self.focused {
            return false;
        }
        let Some((text, _)) = self.active_text_mut(message) else {
            return false;
        };
        self.dragging_entry = None;
        let len = text.chars().count();
        if let Some((start, end)) = self.selection_in(len) {
            let b0 = char_byte_index(text, start);
            let b1 = char_byte_index(text, end);
            text.replace_range(b0..b1, "");
            self.selection = None;
            self.caret = Some(start);
            self.caret_line = None;
            self.reset_blink();
            return true;
        }
        let pos = self.caret.map_or(len, |c| c.min(len));
        if pos >= len {
            return false;
        }
        let start = char_byte_index(text, pos);
        let end = char_byte_index(text, pos + 1);
        text.replace_range(start..end, "");
        self.caret = Some(pos);
        self.caret_line = None;
        self.reset_blink();
        true
    }

    /// Puts the caret at `target` (`0..=len`) as `0x5f2ec7` does. Without
    /// `extend` any selection is dropped. With it the selection runs from
    /// its anchor (the end the caret is not on, or the caret when nothing
    /// is selected) to `target`. Returns whether anything changed.
    fn place_caret(
        &mut self,
        len: usize,
        target: usize,
        line: Option<usize>,
        extend: bool,
    ) -> bool {
        self.dragging_entry = None;
        let caret = self.caret.map_or(len, |c| c.min(len));
        let target = target.min(len);
        let selection = if extend {
            let anchor = match self.selection_in(len) {
                Some((start, end)) if caret == start => end,
                Some((start, _)) => start,
                None => caret,
            };
            (anchor != target).then_some((anchor.min(target), anchor.max(target)))
        } else {
            None
        };
        let changed = self.caret != Some(target)
            || self.caret_line != line
            || self.selection_in(len) != selection;
        self.caret = Some(target);
        self.caret_line = line;
        self.selection = selection;
        self.reset_blink();
        changed
    }

    /// Moves the caret one character left (`0x5f2ec7(-1, shift, 1)` from
    /// the key handler `0x5f29d8`): with `extend` (Shift) the selection
    /// grows or shrinks; without, it is dropped and the caret steps from
    /// where it is, not from the selection's edge.
    pub fn move_left(&mut self, message: &Message, extend: bool) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        let pos = self.caret_in(text);
        self.place_caret(len, pos.saturating_sub(1), None, extend)
    }

    /// Moves the caret one character right (`0x5f2ec7(1, shift, 1)`), as
    /// [`DialogState::move_left`] does.
    pub fn move_right(&mut self, message: &Message, extend: bool) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        let pos = self.caret_in(text);
        self.place_caret(len, pos + 1, None, extend)
    }

    /// Moves the caret one word left (`dir < 0`) or right as Ctrl+Left and
    /// Ctrl+Right do (`0x5f3188`). Spaces and line breaks separate words.
    /// Right goes past the word and the separators after it, to the next
    /// word's start; left goes back over separators, then to the start of
    /// the word before.
    pub fn move_word(&mut self, message: &Message, dir: i32, extend: bool) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let chars: Vec<char> = text.chars().collect();
        let target = word_target(&chars, self.caret_in(text), dir);
        self.place_caret(chars.len(), target, None, extend)
    }

    /// Selects the word at the caret and the separators after it, as a
    /// double-click does (`0x5f2c21`: a word left, then a word right
    /// extending). The word left starts one past a caret that sits on a
    /// letter, so a click on a word's first letter selects that word and
    /// not the one before.
    pub fn select_word(&mut self, message: &Message) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let chars: Vec<char> = text.chars().collect();
        let caret = self.caret_in(text).min(chars.len());
        let from = match chars.get(caret) {
            Some(&c) if c != ' ' && c != '\n' => caret + 1,
            _ => caret,
        };
        let start = word_target(&chars, from, -1);
        let end = word_target(&chars, start, 1);
        let before = (self.caret, self.selection);
        self.place_caret(chars.len(), start, None, false);
        self.place_caret(chars.len(), end, None, true);
        (self.caret, self.selection) != before
    }

    /// Moves the caret to the start of the whole text (Ctrl+Home,
    /// `0x5f29d8`), extending the selection with `extend`.
    pub fn text_home(&mut self, message: &Message, extend: bool) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let line = self.is_multiline(message).then_some(0);
        self.place_caret(text.chars().count(), 0, line, extend)
    }

    /// Moves the caret to the end of the whole text (Ctrl+End), extending
    /// the selection with `extend`.
    pub fn text_end(&mut self, message: &Message, extend: bool) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        self.place_caret(len, len, None, extend)
    }

    /// Selects the whole active field, as `cTSWinTextEdit2::SetText` does
    /// when text is set (`0x5f462f..0x5f4685`).
    pub fn select_all(&mut self, message: &Message) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        let before = (self.caret, self.selection);
        self.caret = Some(len);
        self.caret_line = None;
        self.selection = (len > 0).then_some((0, len));
        self.reset_blink();
        (self.caret, self.selection) != before
    }

    /// Whether the active field overwrites (Insert mode off).
    pub fn overwrite(&self) -> bool {
        self.overwrite[usize::from(self.active_field.min(1))]
    }

    /// Toggles the active field's overwrite mode (Insert, `0x5f29d8`:
    /// `[esi + 0x13c]` 0 ↔ 1).
    pub fn toggle_overwrite(&mut self) -> bool {
        if !self.focused {
            return false;
        }
        let field = &mut self.overwrite[usize::from(self.active_field.min(1))];
        *field = !*field;
        self.reset_blink();
        true
    }

    /// The selected text of the active field, as Copy (`0x5f4699`) takes it.
    pub fn selected_text(&self, message: &Message) -> Option<String> {
        let (text, _) = self.active_text(message)?;
        let (start, end) = self.selection_in(text.chars().count())?;
        Some(text.chars().skip(start).take(end - start).collect())
    }

    /// Cuts the selection (`0x5f4724`: Copy, then delete): returns the text
    /// taken out, or `None` when nothing is selected.
    pub fn cut(&mut self, message: &mut Message) -> Option<String> {
        if !self.focused {
            return None;
        }
        let taken = self.selected_text(message)?;
        self.delete(message);
        Some(taken)
    }

    /// Pastes `clipboard` at the caret as `0x5f473f` does: the text is first
    /// cleaned as the original cleans what it reads from the system
    /// clipboard ([`clipboard_text`]), a single-line field then drops the
    /// control characters left ([`single_line_text`]), the selection is
    /// replaced, and what does not fit in the field's limit is cut off
    /// (`0x5f32bc`). Returns whether anything was inserted (the original
    /// plays its error sound when not).
    pub fn paste(&mut self, message: &mut Message, clipboard: &str) -> bool {
        if !self.focused {
            return false;
        }
        let single_line = !self.is_multiline(message);
        let primary_multiline = self.primary_multiline_limit.is_some();
        let Some((text, limit)) = self.active_text_mut(message) else {
            return false;
        };
        self.dragging_entry = None;
        let len = text.chars().count();
        let (start, end) = self.selection_in(len).unwrap_or_else(|| {
            let pos = self.caret.map_or(len, |c| c.min(len));
            (pos, pos)
        });
        let room = limit.saturating_sub(len - (end - start));
        // Cleaned lazily, so only as much of the clipboard as fits is read.
        let cleaned = clipboard_chars(clipboard.chars());
        let inserted: String = if single_line {
            single_line_chars(cleaned).take(room).collect()
        } else if primary_multiline {
            cleaned
                .filter(|&ch| windows_multiline_char(ch))
                .take(room)
                .collect()
        } else {
            cleaned.take(room).collect()
        };
        if inserted.is_empty() {
            return false;
        }
        let b0 = char_byte_index(text, start);
        let b1 = char_byte_index(text, end);
        text.replace_range(b0..b1, &inserted);
        self.selection = None;
        self.caret = Some(start + inserted.chars().count());
        self.caret_line = None;
        self.reset_blink();
        true
    }

    /// Moves the caret one visual row up in a multiline field (`0x5f29f2..0x5f2a90`),
    /// preserving the caret's horizontal offset and clearing any selection.
    pub fn move_up(
        &mut self,
        message: &Message,
        layout: Option<&Layout>,
        art: &Art,
        extend: bool,
    ) -> bool {
        self.move_vertical(message, layout, art, -1, extend)
    }

    /// Moves the caret one visual row down in a multiline field (`0x5f2a90..0x5f2b40`),
    /// preserving the caret's horizontal offset and clearing any selection.
    pub fn move_down(
        &mut self,
        message: &Message,
        layout: Option<&Layout>,
        art: &Art,
        extend: bool,
    ) -> bool {
        self.move_vertical(message, layout, art, 1, extend)
    }

    pub(crate) fn move_vertical(
        &mut self,
        message: &Message,
        layout: Option<&Layout>,
        art: &Art,
        delta: isize,
        extend: bool,
    ) -> bool {
        if !self.is_multiline(message) {
            return false;
        }
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        self.dragging_entry = None;
        let lines = self.multiline_lines(text, message.save_card, layout, Some(art));
        let cur = self.caret_in(text);
        let row = multiline_caret_line(&lines, cur, self.caret_line);
        let target_row = row.saturating_add_signed(delta).min(lines.len() - 1);
        if target_row == row {
            return self.place_caret(text.chars().count(), cur, Some(row), extend);
        }
        // `0x5f37f4..0x5f38cd`: carry the character column from the current
        // visual row to the destination row and clamp to its length.
        let (r0, _) = lines[row];
        let (t0, t1) = lines[target_row];
        let target_pos = (t0 + cur.saturating_sub(r0)).min(t1);
        self.place_caret(text.chars().count(), target_pos, Some(target_row), extend)
    }

    /// Moves the caret to the start of the active line (`0x5f2c13`: start of
    /// current visual row in multiline fields, start of text in single-line
    /// fields), always clearing any active selection.
    pub fn home_in_layout(
        &mut self,
        message: &Message,
        layout: Option<&Layout>,
        art: Option<&Art>,
        extend: bool,
    ) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        if self.is_multiline(message) {
            let lines = self.multiline_lines(text, message.save_card, layout, art);
            let cur = self.caret_in(text);
            let row = multiline_caret_line(&lines, cur, self.caret_line);
            return self.place_caret(len, lines[row].0, Some(row), extend);
        }
        self.place_caret(len, 0, None, extend)
    }

    /// Moves the caret to the start of the active entry field (or current line
    /// when multiline), always clearing any active selection (`0x5f2c13`).
    pub fn home(&mut self, message: &Message) -> bool {
        self.home_in_layout(message, None, None, false)
    }

    /// Moves the caret to the end of the active line (`0x5f2c13`: end of
    /// current visual row in multiline fields, end of text in single-line
    /// fields), always clearing any active selection.
    pub fn end_in_layout(
        &mut self,
        message: &Message,
        layout: Option<&Layout>,
        art: Option<&Art>,
        extend: bool,
    ) -> bool {
        let Some((text, _)) = self.active_text(message) else {
            return false;
        };
        let len = text.chars().count();
        if self.is_multiline(message) {
            let lines = self.multiline_lines(text, message.save_card, layout, art);
            let cur = self.caret_in(text);
            let row = multiline_caret_line(&lines, cur, self.caret_line);
            return self.place_caret(len, lines[row].1, Some(row), extend);
        }
        self.place_caret(len, len, None, extend)
    }

    /// Moves the caret to the end of the active entry field (or current line
    /// when multiline), always clearing any active selection (`0x5f2c13`).
    pub fn end(&mut self, message: &Message) -> bool {
        self.end_in_layout(message, None, None, false)
    }

    /// Hit-tests `point` against `field` (`0` = primary entry, `1` = multiline
    /// Save Card description), returning `(char_index, preferred_line)`.
    #[allow(clippy::too_many_arguments)]
    fn hit_test_entry_pos(
        &self,
        field_idx: u8,
        field: Rect,
        text: &str,
        message: &Message,
        art: &Art,
        point: [i32; 2],
        switched: bool,
    ) -> (usize, Option<usize>) {
        let font_size = self.font_for_field(field_idx, message.save_card);
        let Some(font) = art.font(font_size).or_else(|| art.font(self.entry_font)) else {
            return (self.caret_in(text), None);
        };
        let inside_w = (field.width - 2).max(0);
        if (field_idx == 1 && message.save_card)
            || (field_idx == 0 && self.primary_multiline_limit.is_some())
        {
            let wrap_w = (inside_w - 6).max(16);
            let lines = wrap_multiline_ranges(font, text, wrap_w);
            let line_h = font.line_height.max(1);
            let inside_h = (field.height - 2).max(line_h);
            let old_caret = if switched {
                text.chars().count()
            } else {
                self.caret_in(text)
            };
            let caret_line = multiline_caret_line(
                &lines,
                old_caret,
                if switched { None } else { self.caret_line },
            );
            let scroll_y =
                multiline_scroll_y(lines.len(), caret_line, line_h, inside_h, self.scroll_row);
            let rel_y = point[1] - (field.y + 1 + 2) + scroll_y;
            // `0x5f2825..0x5f2878`: dragging above the first row clamps to
            // index 0; dragging below the last row clamps to the end of text.
            if rel_y < 0 {
                return (0, Some(0));
            }
            let raw_row = (rel_y / line_h) as usize;
            if raw_row >= lines.len() {
                return (text.chars().count(), Some(lines.len().saturating_sub(1)));
            }
            let line_idx = raw_row;
            let (c0, c1) = lines.get(line_idx).copied().unwrap_or((0, 0));
            let rel_x = point[0] - (field.x + 1 + 3);
            let b0 = char_byte_index(text, c0);
            let mut best = c0;
            let mut best_dist = rel_x.abs();
            for c in (c0 + 1)..=c1 {
                let b = char_byte_index(text, c);
                let w = font.width(&text[b0..b]);
                let dist = (rel_x - w).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = c;
                }
            }
            (best, Some(line_idx))
        } else {
            let old_caret = if switched {
                text.chars().count()
            } else {
                self.caret_in(text)
            };
            let slide = entry_slide(font, text, old_caret, inside_w);
            let rel_x = point[0] - (field.x + 1 + 3 - slide);
            let mut best = 0;
            let mut best_dist = rel_x.abs();
            for (idx, _) in text.chars().enumerate() {
                let prefix_end = char_byte_index(text, idx + 1);
                let w = font.width(&text[..prefix_end]);
                let dist = (rel_x - w).abs();
                if dist < best_dist {
                    best_dist = dist;
                    best = idx + 1;
                }
            }
            (best, None)
        }
    }

    /// Handles a left press inside any entry field (`entry` or `secondary_entry`),
    /// focusing it, clearing any selection, placing the caret closest to `point`,
    /// and capturing a drag selection anchored at that caret (`0x5f27ae..0x5f2887`).
    pub fn click_entry(
        &mut self,
        layout: &Layout,
        message: &Message,
        art: &Art,
        point: [i32; 2],
        extend: bool,
    ) -> bool {
        let target = if let (Some(field), Some(text)) = (layout.entry, message.entry.as_deref())
            && field.contains(point[0], point[1])
        {
            Some((0u8, field, text))
        } else if let (Some(field), Some(text)) =
            (layout.secondary_entry, message.secondary_entry.as_deref())
            && field.contains(point[0], point[1])
        {
            Some((1u8, field, text))
        } else {
            None
        };
        let Some((field_idx, field, text)) = target else {
            return false;
        };
        let switched = self.active_field != field_idx;
        let (pos, line_idx) =
            self.hit_test_entry_pos(field_idx, field, text, message, art, point, switched);
        self.focused = true;
        // A Shift press in the field already focused extends the selection
        // to the press (`0x5f2522`: `0x5f2ec7(pos - caret, shift, 0)`), and
        // a drag from it keeps that anchor.
        let anchor = if extend && !switched {
            self.place_caret(text.chars().count(), pos, line_idx, true);
            match self.selection {
                Some((start, end)) if start == pos => end,
                Some((start, _)) => start,
                None => pos,
            }
        } else {
            self.active_field = field_idx;
            self.selection = None;
            self.caret = Some(pos);
            self.caret_line = line_idx;
            self.reset_blink();
            pos
        };
        self.dragging_entry = Some(anchor);
        self.drag_origin = Some(point);
        true
    }

    /// Updates a captured mouse-drag selection inside the active `cTSWinTextEdit2`
    /// field (`0x5f27ae..0x5f2887`), extending `selection` from the mouse-down
    /// anchor to the character closest to `point`.
    pub fn drag_entry(
        &mut self,
        layout: &Layout,
        message: &Message,
        art: &Art,
        point: [i32; 2],
    ) -> bool {
        let Some(anchor) = self.dragging_entry else {
            return false;
        };
        if self.drag_origin == Some(point) {
            return false;
        }
        self.drag_origin = None;
        let target = if self.active_field == 1 {
            layout
                .secondary_entry
                .zip(message.secondary_entry.as_deref())
        } else {
            layout.entry.zip(message.entry.as_deref())
        };
        let Some((field, text)) = target else {
            self.dragging_entry = None;
            return false;
        };
        let len = text.chars().count();
        let anchor = anchor.min(len);
        let (pos, line_idx) =
            self.hit_test_entry_pos(self.active_field, field, text, message, art, point, false);
        let new_sel = (anchor != pos).then_some((anchor.min(pos), anchor.max(pos)));
        let changed =
            self.caret != Some(pos) || self.caret_line != line_idx || self.selection != new_sel;
        self.caret = Some(pos);
        self.caret_line = line_idx;
        self.selection = new_sel;
        if changed {
            self.reset_blink();
        }
        changed
    }

    /// Releases an active `cTSWinTextEdit2` mouse-drag capture (`0x5f27a6`),
    /// preserving any resulting selection.
    pub fn release_entry(&mut self) -> bool {
        self.drag_origin = None;
        self.dragging_entry.take().is_some()
    }
}

pub(super) fn char_byte_index(text: &str, char_pos: usize) -> usize {
    text.char_indices()
        .nth(char_pos)
        .map_or(text.len(), |(idx, _)| idx)
}

/// Where a word move from `caret` ends in `chars` (`0x5f3188`): `dir < 0`
/// for left, `dir > 0` for right. The original walks bytes of its
/// NUL-ended buffer; here a position at `chars.len()` reads as that NUL.
pub(super) fn word_target(chars: &[char], caret: usize, dir: i32) -> usize {
    let len = chars.len() as isize;
    let at = |i: isize| -> char {
        if (0..len).contains(&i) {
            chars[i as usize]
        } else {
            '\0'
        }
    };
    let separator = |c: char| c == ' ' || c == '\n';
    let mut pos = caret.min(chars.len()) as isize;
    if dir == 0 {
        return pos as usize;
    }
    if dir < 0 {
        // `0x5f31a5..0x5f31df`: step back over separators just before the
        // caret, then off one under it.
        while pos > 1 && separator(at(pos - 1)) {
            pos -= 1;
        }
        let c = at(pos);
        if (pos > 0 && c == ' ') || c == '\n' {
            pos -= 1;
        }
    }
    // `0x5f31f8..0x5f327b`: walk in `dir` over a word; a separator turns
    // the walk forward, and the first letter after one ends it.
    let step = if dir > 0 { 1 } else { -1 };
    let mut words = 0;
    let mut after_separator = false;
    while words < dir.unsigned_abs() as usize {
        if pos < 0 || pos > len {
            break;
        }
        if separator(at(pos)) {
            after_separator = true;
            pos += 1;
        } else if after_separator {
            words += 1;
        } else {
            pos += step;
        }
    }
    pos.clamp(0, len) as usize
}

fn windows_multiline_char(ch: char) -> bool {
    (ch >= ' ' || ch == '\n')
        && sims_formats::strings::encode_western(ch.encode_utf8(&mut [0; 4])).is_some()
}

/// Cleans text read from the system clipboard as `0x5d7cf1` does on
/// activation: carriage returns go, a tab becomes four spaces, and other
/// control characters but the line feed go. After it removes a character
/// the original does not look at the one that moved into its place, so of
/// two control characters in a row the second stays (and a tab's spaces
/// are stepped over).
pub fn clipboard_text(text: &str) -> String {
    clipboard_chars(text.chars()).collect()
}

/// [`clipboard_text`] over a character stream, in one pass.
fn clipboard_chars(mut chars: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    let mut spaces = 0;
    std::iter::from_fn(move || {
        if spaces > 0 {
            spaces -= 1;
            return Some(' ');
        }
        let c = chars.next()?;
        if c == '\t' {
            // The tab's four spaces are stepped over as spaces.
            spaces = 3;
            Some(' ')
        } else if c == '\r' || ((c as u32) < 0x20 && c != '\n') {
            // Removed; the character that moves into its place is kept
            // unchecked.
            chars.next()
        } else {
            Some(c)
        }
    })
}

/// Drops the control characters a single-line field's Paste drops
/// (`0x5f477b..0x5f47ad`), with the same step past each removal as
/// [`clipboard_text`].
pub fn single_line_text(text: &str) -> String {
    single_line_chars(text.chars()).collect()
}

/// [`single_line_text`] over a character stream, in one pass.
fn single_line_chars(mut chars: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    std::iter::from_fn(move || {
        let c = chars.next()?;
        if (c as u32) < 0x20 {
            chars.next()
        } else {
            Some(c)
        }
    })
}
