//! The Create-a-Family and Create-a-Sim text, loaded from `UIText.iff`.

use super::*;

/// Dynamically loaded UI strings from `GameData/UIText.iff` (`STR# 129`,
/// `130`, `142`, `164`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CafTexts {
    // STR# 129 (Create-a-Family)
    pub tip_add_sim: String,
    pub tip_delete_sim: String,
    pub tip_edit_sim: String,
    pub tip_family_done: String,
    pub tip_family_cancel: String,
    pub confirm_delete_title: String,
    pub confirm_delete_body: String,
    pub confirm_cancel_title: String,
    pub confirm_cancel_body: String,
    pub family_title: String,
    pub family_done: String,
    pub family_cancel: String,
    pub enter_last_name: String,
    pub confirm_finish_title: String,
    pub confirm_finish_body: String,

    // STR# 130 (Create-a-Sim)
    pub tip_adult: String,
    pub tip_child: String,
    pub tip_female: String,
    pub tip_male: String,
    pub tip_dark: String,
    pub tip_medium: String,
    pub tip_light: String,
    pub tip_prev_body: String,
    pub tip_next_body: String,
    pub tip_prev_head: String,
    pub tip_next_head: String,
    pub tip_sim_done: String,
    pub tip_sim_cancel: String,
    pub confirm_personality_title: String,
    pub confirm_personality_body: String,
    pub sim_title: String,
    pub personality_heading: String,
    pub trait_names: [String; 5],
    pub sim_done: String,
    pub sim_cancel: String,
    pub bio_label: String,
    pub bio_for_fmt: String,
    pub enter_first_name: String,
    pub zodiac_tooltip: String,

    // STR# 142 (Standard dialog buttons)
    pub btn_ok: String,
    pub btn_cancel: String,
    pub btn_yes: String,
    pub btn_no: String,

    // STR# 164 (Zodiac signs, Aries..Pisces)
    pub zodiac_names: [String; 12],
}

impl Default for CafTexts {
    fn default() -> Self {
        Self {
            tip_add_sim: "Add".into(),
            tip_delete_sim: "Delete".into(),
            tip_edit_sim: "Edit".into(),
            tip_family_done: "Done".into(),
            tip_family_cancel: "Cancel".into(),
            confirm_delete_title: "Delete".into(),
            confirm_delete_body: "Confirm delete?".into(),
            confirm_cancel_title: "Cancel".into(),
            confirm_cancel_body: "Discard draft?".into(),
            family_title: "Family".into(),
            family_done: "Done".into(),
            family_cancel: "Cancel".into(),
            enter_last_name: "Last Name:".into(),
            confirm_finish_title: "Finish".into(),
            confirm_finish_body: "Commit family?".into(),

            tip_adult: "Adult".into(),
            tip_child: "Child".into(),
            tip_female: "Female".into(),
            tip_male: "Male".into(),
            tip_dark: "Dark".into(),
            tip_medium: "Medium".into(),
            tip_light: "Light".into(),
            tip_prev_body: "Prev Body".into(),
            tip_next_body: "Next Body".into(),
            tip_prev_head: "Prev Head".into(),
            tip_next_head: "Next Head".into(),
            tip_sim_done: "Done".into(),
            tip_sim_cancel: "Cancel".into(),
            confirm_personality_title: "Personality".into(),
            confirm_personality_body: "Points remain. Continue?".into(),
            sim_title: "Sim".into(),
            personality_heading: "Personality".into(),
            trait_names: [
                "Neat".into(),
                "Outgoing".into(),
                "Active".into(),
                "Playful".into(),
                "Nice".into(),
            ],
            sim_done: "Done".into(),
            sim_cancel: "Cancel".into(),
            bio_label: "Bio".into(),
            bio_for_fmt: "Bio: %s".into(),
            enter_first_name: "First Name:".into(),
            zodiac_tooltip: "Zodiac".into(),

            btn_ok: "OK".into(),
            btn_cancel: "Cancel".into(),
            btn_yes: "Yes".into(),
            btn_no: "No".into(),

            zodiac_names: [
                "Aries".into(),
                "Taurus".into(),
                "Gemini".into(),
                "Cancer".into(),
                "Leo".into(),
                "Virgo".into(),
                "Libra".into(),
                "Scorpio".into(),
                "Sagittarius".into(),
                "Capricorn".into(),
                "Aquarius".into(),
                "Pisces".into(),
            ],
        }
    }
}

impl CafTexts {
    /// Loads all CAF strings from `GameData/UIText.iff` in `language`.
    pub fn load(install: &Install, language: u8) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let mut texts = Self::default();

        if let Some(table) = load_table(&iff, FAMILY_STRINGS)? {
            let s = |i: usize, fallback: &str| table_str(&table, i, language, fallback);
            texts.tip_add_sim = s(0, &texts.tip_add_sim);
            texts.tip_delete_sim = s(1, &texts.tip_delete_sim);
            texts.tip_edit_sim = s(2, &texts.tip_edit_sim);
            texts.tip_family_done = s(3, &texts.tip_family_done);
            texts.tip_family_cancel = s(4, &texts.tip_family_cancel);
            texts.confirm_delete_title = s(5, &texts.confirm_delete_title);
            texts.confirm_delete_body = s(6, &texts.confirm_delete_body);
            texts.confirm_cancel_title = s(7, &texts.confirm_cancel_title);
            texts.confirm_cancel_body = s(8, &texts.confirm_cancel_body);
            texts.family_title = s(9, &texts.family_title);
            texts.family_done = s(10, &texts.family_done);
            texts.family_cancel = s(11, &texts.family_cancel);
            texts.enter_last_name = s(12, &texts.enter_last_name);
            texts.confirm_finish_title = s(13, &texts.confirm_finish_title);
            texts.confirm_finish_body = s(14, &texts.confirm_finish_body);
        }

        if let Some(table) = load_table(&iff, SIM_STRINGS)? {
            let s = |i: usize, fallback: &str| table_str(&table, i, language, fallback);
            texts.tip_adult = s(0, &texts.tip_adult);
            texts.tip_child = s(1, &texts.tip_child);
            texts.tip_female = s(2, &texts.tip_female);
            texts.tip_male = s(3, &texts.tip_male);
            texts.tip_dark = s(4, &texts.tip_dark);
            texts.tip_medium = s(5, &texts.tip_medium);
            texts.tip_light = s(6, &texts.tip_light);
            texts.tip_prev_body = s(7, &texts.tip_prev_body);
            texts.tip_next_body = s(8, &texts.tip_next_body);
            texts.tip_prev_head = s(9, &texts.tip_prev_head);
            texts.tip_next_head = s(10, &texts.tip_next_head);
            texts.tip_sim_done = s(11, &texts.tip_sim_done);
            texts.tip_sim_cancel = s(12, &texts.tip_sim_cancel);
            texts.confirm_personality_title = s(13, &texts.confirm_personality_title);
            texts.confirm_personality_body = s(14, &texts.confirm_personality_body);
            texts.sim_title = s(15, &texts.sim_title);
            texts.personality_heading = s(16, &texts.personality_heading);
            for (i, slot) in texts.trait_names.iter_mut().enumerate() {
                *slot = s(17 + i, slot);
            }
            texts.sim_done = s(22, &texts.sim_done);
            texts.sim_cancel = s(23, &texts.sim_cancel);
            texts.bio_label = s(24, &texts.bio_label);
            texts.bio_for_fmt = s(25, &texts.bio_for_fmt);
            texts.enter_first_name = s(26, &texts.enter_first_name);
            texts.zodiac_tooltip = s(27, &texts.zodiac_tooltip);
        }

        if let Some(table) = load_table(&iff, dialog::LABELS)? {
            let s = |i: usize, fallback: &str| table_str(&table, i, language, fallback);
            texts.btn_ok = s(0, &texts.btn_ok);
            texts.btn_cancel = s(1, &texts.btn_cancel);
            texts.btn_yes = s(2, &texts.btn_yes);
            texts.btn_no = s(3, &texts.btn_no);
        }

        if let Some(table) = load_table(&iff, ZODIAC_STRINGS)? {
            for (i, slot) in texts.zodiac_names.iter_mut().enumerate() {
                *slot = table_str(&table, i, language, slot);
            }
        }

        Ok(texts)
    }

    /// Formats the bio heading above the Sim bio field using `bio_label` when
    /// unnamed, or substituting the Sim's name into `bio_for_fmt`.
    pub fn format_bio_heading(&self, first_name: &str, last_name: &str) -> String {
        let first = first_name.trim();
        if first.is_empty() {
            return self.bio_label.clone();
        }
        let last = last_name.trim();
        let full = if last.is_empty() {
            first.to_owned()
        } else {
            format!("{first} {last}")
        };
        if self.bio_for_fmt.contains("%s") {
            self.bio_for_fmt.replacen("%s", &full, 1)
        } else {
            format!("{} {full}", self.bio_for_fmt)
        }
    }

    /// Localized name for zodiac sign `1..=12`.
    pub fn zodiac_name(&self, sign: u8) -> &str {
        &self.zodiac_names[usize::from(sign.clamp(1, 12) - 1)]
    }
}

fn load_table(iff: &Iff, id: u16) -> Result<Option<StringTable>> {
    let Some(chunk) = iff.get(b"STR#", id) else {
        return Ok(None);
    };
    StringTable::parse(iff.data(chunk))
        .map(Some)
        .map_err(Error::Format)
}

fn table_str(table: &StringTable, index: usize, language: u8, fallback: &str) -> String {
    table
        .get(index, language)
        .or_else(|| table.get(index, sims_content::ui_graphics::US_ENGLISH))
        .filter(|s| !s.is_empty())
        .map_or_else(|| fallback.to_owned(), str::to_owned)
}
