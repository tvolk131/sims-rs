//! The album dialog's state: opening, selection, drafts, the caret blink
//! and edits.

use super::*;

impl PhotoAlbumDialog {
    /// Creates a closed Photo Album modal with the given localized strings.
    pub fn new(strings: AlbumStrings) -> Self {
        Self {
            open: false,
            strings,
            selected_id: None,
            draft_title: String::new(),
            draft_caption: String::new(),
            title_cursor: 0,
            caption_cursor: 0,
            caption_scroll_line: 0,
            dirty: false,
            focus: None,
            pending_delete: None,
            pointer: None,
            hovered: None,
            pressed: None,
            blink_us: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn strings(&self) -> &AlbumStrings {
        &self.strings
    }

    pub fn set_strings(&mut self, strings: AlbumStrings) {
        self.strings = strings;
    }

    /// Opens the Photo Album modal and synchronizes selection to `snapshot`.
    pub fn open(&mut self, snapshot: &AlbumSnapshot) {
        self.open = true;
        self.pending_delete = None;
        self.pressed = None;
        self.hovered = None;
        self.pointer = None;
        self.focus = None;
        self.blink_us = 0;
        self.sync_snapshot(snapshot);
    }

    /// Closes the Photo Album modal and clears transient interaction state.
    pub fn close(&mut self) {
        self.open = false;
        self.pending_delete = None;
        self.pressed = None;
        self.hovered = None;
        self.pointer = None;
        self.focus = None;
    }

    /// Forgets the pointer when it leaves the window, keeping any press:
    /// nothing is hovered, and the draw re-hits nothing. Returns whether a
    /// control was hovered.
    pub fn clear_hover(&mut self) -> bool {
        self.pointer = None;
        self.hovered.take().is_some()
    }

    /// Forgets the last opening's dialog state: no selection (the first
    /// photo is chosen on the next sync, unless [`Self::show_index`]
    /// picks one) and no draft. Native builds a
    /// new `cWinScrapbook` for every opening (`0x4d2100`, `0x503e9e` →
    /// `0x52a4c9`, which zeroes the dialog's own state). The photo it
    /// shows is not the dialog's: see [`Self::show_index`].
    pub fn reset_view(&mut self) {
        self.selected_id = None;
        self.draft_title.clear();
        self.draft_caption.clear();
        self.title_cursor = 0;
        self.caption_cursor = 0;
        self.caption_scroll_line = 0;
        self.dirty = false;
        self.pending_delete = None;
    }

    /// Shows the photo at `index`, clamped to the last. Native's current
    /// photo belongs to the household's album object, which outlives the
    /// dialog (`0x4108e4` keeps it on the family at `+0x148`): `0x52b119`
    /// reads its index (`+0x10`) when the dialog opens, and after a delete
    /// `0x4ee087` keeps the index, clamped to the new last photo.
    pub fn show_index(&mut self, snapshot: &AlbumSnapshot, index: usize) {
        let Some(entry) = snapshot
            .entries
            .len()
            .checked_sub(1)
            .and_then(|last| snapshot.entries.get(index.min(last)))
        else {
            return;
        };
        self.select_entry(snapshot, entry.id);
    }

    /// The index of the photo shown, if any.
    pub fn shown_index(&self, snapshot: &AlbumSnapshot) -> Option<usize> {
        self.selected_index(snapshot)
    }

    /// Currently selected photo ID, if any.
    pub fn selected_id(&self) -> Option<PhotoId> {
        self.selected_id
    }

    /// Currently focused text field, if any.
    pub fn focus(&self) -> Option<EditFocus> {
        self.focus
    }

    /// Current draft title in the editor.
    pub fn draft_title(&self) -> &str {
        &self.draft_title
    }

    /// Current draft caption in the editor.
    pub fn draft_caption(&self) -> &str {
        &self.draft_caption
    }

    /// Whether the user has uncommitted edits to the selected entry's title or caption.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Entry currently awaiting inline delete confirmation, if any.
    pub fn pending_delete(&self) -> Option<PhotoId> {
        self.pending_delete
    }

    /// Advances the 500 ms caret blink timer.
    pub fn advance_time(&mut self, dt_us: u64) {
        self.blink_us = self.blink_us.wrapping_add(dt_us);
    }

    /// Advances the 500 ms caret blink timer and returns `true` only when a text
    /// field is focused and the caret visibility phase toggled.
    pub fn sync_blink(&mut self, dt_us: u64) -> bool {
        if !self.open || self.focus.is_none() {
            return false;
        }
        let prev_phase = (self.blink_us / CARET_BLINK_US) & 1;
        self.blink_us = self.blink_us.wrapping_add(dt_us);
        let next_phase = (self.blink_us / CARET_BLINK_US) & 1;
        prev_phase != next_phase
    }

    /// Exact microseconds until the Photo Album text-entry caret next flips
    /// visibility, or `None` when closed or no text field is focused.
    pub fn next_blink_us(&self) -> Option<u64> {
        if !self.open || self.focus.is_none() {
            return None;
        }
        let rem = CARET_BLINK_US - (self.blink_us % CARET_BLINK_US);
        Some(rem.max(1_000))
    }

    /// Synchronizes internal selection and draft state against a new `snapshot`
    /// (e.g., after the host adds, deletes, or reorders entries).
    pub fn sync_snapshot(&mut self, snapshot: &AlbumSnapshot) {
        if snapshot.entries.is_empty() {
            self.selected_id = None;
            self.focus = None;
            self.draft_title.clear();
            self.draft_caption.clear();
            self.title_cursor = 0;
            self.caption_cursor = 0;
            self.caption_scroll_line = 0;
            self.dirty = false;
            self.pending_delete = None;
            return;
        }

        if let Some(pending) = self.pending_delete
            && !snapshot.entries.iter().any(|e| e.id == pending)
        {
            self.pending_delete = None;
        }

        let current_idx = self
            .selected_id
            .and_then(|id| snapshot.entries.iter().position(|e| e.id == id));

        match current_idx {
            Some(idx) => {
                if !self.dirty {
                    let entry = &snapshot.entries[idx];
                    if self.draft_title != entry.title || self.draft_caption != entry.caption {
                        self.load_draft(entry);
                    }
                }
            }
            None => {
                let first = &snapshot.entries[0];
                self.selected_id = Some(first.id);
                self.load_draft(first);
            }
        }
    }

    /// Explicitly selects an entry by `PhotoId` (discarding any uncommitted draft
    /// on the previous entry). Returns `true` if the entry exists in `snapshot`.
    pub fn select_entry(&mut self, snapshot: &AlbumSnapshot, id: PhotoId) -> bool {
        let Some(entry) = snapshot.entries.iter().find(|e| e.id == id) else {
            return false;
        };
        self.selected_id = Some(entry.id);
        self.pending_delete = None;
        self.load_draft(entry);
        true
    }

    /// Commits any unsaved title/caption edits for the currently selected entry.
    pub fn commit_edits(&mut self) -> Option<AlbumCommand> {
        if !self.dirty {
            return None;
        }
        let id = self.selected_id?;
        self.dirty = false;
        Some(AlbumCommand::UpdateEntryText {
            id,
            title: self.draft_title.clone(),
            caption: self.draft_caption.clone(),
        })
    }

    fn load_draft(&mut self, entry: &AlbumEntry) {
        self.draft_title = entry.title.clone();
        self.draft_caption = entry.caption.clone();
        self.title_cursor = self.draft_title.len();
        self.caption_cursor = self.draft_caption.len();
        self.caption_scroll_line = 0;
        self.dirty = false;
        self.blink_us = 0;
    }

    pub(super) fn selected_index(&self, snapshot: &AlbumSnapshot) -> Option<usize> {
        let id = self.selected_id?;
        snapshot.entries.iter().position(|e| e.id == id)
    }

    /// Moves to another photo. The caption being typed is written back
    /// to the shown photo first, as native's navigation handlers do.
    pub(super) fn switch_to_index(
        &mut self,
        snapshot: &AlbumSnapshot,
        target_idx: usize,
    ) -> Vec<AlbumCommand> {
        let mut cmds = Vec::new();
        let Some(entry) = snapshot.entries.get(target_idx) else {
            return cmds;
        };
        if self.selected_id == Some(entry.id) {
            return cmds;
        }
        if let Some(save) = self.commit_edits() {
            cmds.push(save);
        }
        self.selected_id = Some(entry.id);
        self.pending_delete = None;
        self.load_draft(entry);
        cmds.push(AlbumCommand::SelectEntry(entry.id));
        cmds
    }
}
