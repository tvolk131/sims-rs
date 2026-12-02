//! The album's labels, loaded from `UIText.iff`.

use super::*;

/// Localized chrome strings for [`PhotoAlbumDialog`].
///
/// Use [`AlbumStrings::load_from_install`] to populate from `GameData/UIText.iff`
/// at runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumStrings {
    pub title: String,
    pub done: String,
    pub done_tooltip: String,
    pub delete: String,
    pub delete_tooltip: String,
    /// `STR# 144[20]` (`0x52abf4..0x52ac0e`): delete confirmation title.
    pub delete_confirm_title: String,
    /// `STR# 144[21]` (`0x52ac24..0x52ac3e`): delete confirmation body.
    pub delete_confirm_body: String,
    pub confirm_yes: String,
    pub confirm_no: String,
    pub first_tooltip: String,
    pub prev_tooltip: String,
    pub next_tooltip: String,
    pub last_tooltip: String,
    /// `STR# 144[22]` (`0x52ac54..0x52ac6e`): empty photo album message.
    pub empty_album: String,
    pub empty_caption: String,
    pub move_earlier: String,
    pub move_later: String,
    pub save: String,
    pub title_label: String,
    pub caption_label: String,
}

impl Default for AlbumStrings {
    fn default() -> Self {
        Self {
            title: "Album".to_owned(),
            done: "Done".to_owned(),
            done_tooltip: "Close".to_owned(),
            delete: "Delete".to_owned(),
            delete_tooltip: "Delete".to_owned(),
            delete_confirm_title: "Delete?".to_owned(),
            delete_confirm_body: "Delete this photo?".to_owned(),
            confirm_yes: "Yes".to_owned(),
            confirm_no: "No".to_owned(),
            first_tooltip: "First".to_owned(),
            prev_tooltip: "Previous".to_owned(),
            next_tooltip: "Next".to_owned(),
            last_tooltip: "Last".to_owned(),
            empty_album: "Empty Album".to_owned(),
            empty_caption: "(empty)".to_owned(),
            move_earlier: "Move <".to_owned(),
            move_later: "Move >".to_owned(),
            save: "Save".to_owned(),
            title_label: "Title".to_owned(),
            caption_label: "Caption".to_owned(),
        }
    }
}

impl AlbumStrings {
    /// Loads localized Photo Album strings from `GameData/UIText.iff`
    /// (`STR# 140`, `144`, `142`, and `154`). Missing entries keep their
    /// concise default fallback labels.
    pub fn load_from_install(install: &Install, language: u8) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let mut strings = Self::default();

        let read_table = |id: u16| -> Option<StringTable> {
            let chunk = iff.get(b"STR#", id)?;
            StringTable::parse(iff.data(chunk)).ok()
        };

        if let Some(table) = read_table(CAM_MODE_STRINGS)
            && let Some(s) = lookup_clean(&table, 9, language)
        {
            strings.title = s;
        }
        // `STR# 144` (`0x52a689..0x52ac7a`): each button's position, label and
        // tooltip in turn (Done 0-2, Delete 3-5, Previous 6-7, Next 8-9, First
        // 10-11, Last 12-13), followed by delete confirmation title/body
        // (20-21) and empty-album text (22).
        if let Some(table) = read_table(SCRAPBOOK_STRINGS) {
            if let Some(s) = lookup_clean(&table, 1, language) {
                strings.done = s;
            }
            if let Some(s) = lookup_clean(&table, 2, language) {
                strings.done_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 4, language) {
                strings.delete = s;
            }
            if let Some(s) = lookup_clean(&table, 5, language) {
                strings.delete_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 7, language) {
                strings.prev_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 9, language) {
                strings.next_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 11, language) {
                strings.first_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 13, language) {
                strings.last_tooltip = s;
            }
            if let Some(s) = lookup_clean(&table, 20, language) {
                strings.delete_confirm_title = s;
            }
            if let Some(s) = lookup_clean(&table, 21, language) {
                strings.delete_confirm_body = s;
            }
            if let Some(s) = lookup_clean(&table, 22, language) {
                strings.empty_album = s;
            }
        }
        if let Some(table) = read_table(DIALOG_BUTTON_STRINGS) {
            if let Some(s) = lookup_clean(&table, 2, language) {
                strings.confirm_yes = s;
            }
            if let Some(s) = lookup_clean(&table, 3, language) {
                strings.confirm_no = s;
            }
        }
        if let Some(table) = read_table(MISC_STRINGS)
            && let Some(s) = lookup_clean(&table, 3, language)
        {
            strings.empty_caption = s;
        }

        Ok(strings)
    }
}

/// Strips Complete Collection hotkey/flag prefixes (`&`, `*`) from a `STR#` entry.
fn clean_ui_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('*')
        .or_else(|| trimmed.strip_prefix('&'))
        .unwrap_or(trimmed);
    stripped.replace('&', "").trim().to_owned()
}

fn lookup_clean(table: &StringTable, index: usize, language: u8) -> Option<String> {
    let raw = table.get(index, language).or_else(|| table.get(index, 1))?;
    let cleaned = clean_ui_label(raw);
    (!cleaned.is_empty()).then_some(cleaned)
}
