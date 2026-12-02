//! The Options panel's coordinates, labels and help strings, loaded from
//! `GameData/UIText.iff` `STR# 145` and `STR# 153`.

use super::*;

/// Index of `help` in [`OptionsTexts::help_entries`] (`0..18`).
const fn help_index(help: OptionsHelp) -> usize {
    match help {
        OptionsHelp::AntiAlias => 0,
        OptionsHelp::Shadows => 1,
        OptionsHelp::Lighting => 2,
        OptionsHelp::InterfaceEffects => 3,
        OptionsHelp::TerrainDetail => 4,
        OptionsHelp::CharacterDetail => 5,
        OptionsHelp::Fx => 6,
        OptionsHelp::Music => 7,
        OptionsHelp::Vox => 8,
        OptionsHelp::AutoCentering => 9,
        OptionsHelp::FreeWill => 10,
        OptionsHelp::EdgeScrolling => 11,
        OptionsHelp::SimInBackground => 12,
        OptionsHelp::ResetTutorial => 13,
        OptionsHelp::QuickTips => 14,
        OptionsHelp::AutoSnapshot => 15,
        OptionsHelp::LivePip => 16,
        OptionsHelp::ExportHtml => 17,
    }
}

/// String table ID for options layout coordinates and labels in
/// `GameData/UIText.iff` (`0x5140db`: `0x91 = 145`).
pub const OPTIONS_STRINGS: u16 = 145;

/// String table ID for Save / Quit / Reset Tutorial confirmation dialogs
/// in `GameData/UIText.iff` (`0x517c03`, `0x5168b0`).
pub const CONFIRM_STRINGS: u16 = 153;

/// Parsed coordinates and labels from `GameData/UIText.iff STR# 145` and
/// confirmation strings from `STR# 153`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionsTexts {
    pub nbhd_pos: [i32; 2],
    pub save_pos: [i32; 2],
    pub quit_pos: [i32; 2],
    pub graphics_pos: [i32; 2],
    pub sound_pos: [i32; 2],
    pub play_pos: [i32; 2],

    pub graphics_label_origin: [i32; 2],
    pub graphics_label_step: [i32; 2],
    pub graphics_checkbox_origin: [i32; 2],
    pub graphics_checkbox_step: [i32; 2],
    pub graphics_labels: [String; 4],

    pub detail_label_origin: [i32; 2],
    pub detail_label_step: [i32; 2],
    pub detail_labels: [String; 2],
    pub detail_radio_size: [i32; 2],
    pub detail_radio_origin: [i32; 2],
    pub detail_radio_step: [i32; 2],
    pub detail_headers: [String; 3],

    pub sound_origin: [i32; 2],
    pub sound_step: [i32; 2],
    pub sound_labels: [String; 3],
    pub slider_width: i32,

    pub play_origin: [i32; 2],
    pub play_step: [i32; 2],
    pub play_left_labels: [String; 4],
    pub play_right_labels: [String; 4],

    /// Action, tab, and Reset Tutorial button tooltips from `STR# 145`
    /// (`[1, 3, 5, 7, 9, 11, 69]`), shown on hover when Quick Tips is enabled
    /// (`0x5164ef..0x5164ff -> 0x517a6f`).
    pub action_tooltips: [String; 7],
    /// Per-setting help balloon `(title, body)` pairs loaded from `STR# 145`
    /// (`0x516719..0x51679a`), indexed by [`help_index`].
    pub help_entries: [(String, String); 18],

    /// Confirmation dialog `(title, body)` pairs loaded from `STR# 153`.
    pub confirm_quit: (String, String),
    pub confirm_save: (String, String),
    pub confirm_save_before_quit: (String, String),
    pub confirm_reset_tutorial: (String, String),
}

impl Default for OptionsTexts {
    fn default() -> Self {
        Self {
            nbhd_pos: [88, 6],
            save_pos: [29, 6],
            quit_pos: [159, 6],
            graphics_pos: [29, 58],
            sound_pos: [89, 58],
            play_pos: [151, 58],

            graphics_label_origin: [275, 9],
            graphics_label_step: [200, 20],
            graphics_checkbox_origin: [245, 7],
            graphics_checkbox_step: [200, 20],
            graphics_labels: [
                "Anti-alias".into(),
                "Shadows".into(),
                "Lighting".into(),
                "Interface Effects".into(),
            ],

            detail_label_origin: [480, 30],
            detail_label_step: [200, 26],
            detail_labels: ["Terrain Detail".into(), "Character Detail".into()],
            detail_radio_size: [80, 20],
            detail_radio_origin: [485, 30],
            detail_radio_step: [200, 26],
            detail_headers: ["Low".into(), "Med".into(), "High".into()],

            sound_origin: [305, 13],
            sound_step: [200, 28],
            sound_labels: ["F/X".into(), "Music".into(), "Vox".into()],
            slider_width: 130,

            play_origin: [275, 9],
            play_step: [200, 20],
            play_left_labels: [
                "Auto-Centering".into(),
                "Free Will".into(),
                "Edge Scrolling".into(),
                "Sim In Background".into(),
            ],
            play_right_labels: [
                "Quick Tips".into(),
                "Auto Snapshot".into(),
                "Live PIP".into(),
                "Export HTML".into(),
            ],

            action_tooltips: [
                "Neighborhood".into(),
                "Save".into(),
                "Quit".into(),
                "Graphics Options".into(),
                "Sound Options".into(),
                "Play Options".into(),
                "Reset Tutorial".into(),
            ],
            help_entries: std::array::from_fn(|_| (String::new(), String::new())),

            confirm_quit: ("Quit".into(), "Quit?".into()),
            confirm_save: ("Save".into(), "Save?".into()),
            confirm_save_before_quit: ("Quit".into(), "Save before quitting?".into()),
            confirm_reset_tutorial: ("Reset Tutorial".into(), "Reset tutorial?".into()),
        }
    }
}

/// Parses a `"(x;y)"` coordinate pair as `0x5001cc` (`sscanf(s, "(%d;%d)")`)
/// does in `cWinOptions::Init`.
pub fn parse_pair(text: &str) -> Option<[i32; 2]> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    let (a, b) = inner.split_once(';')?;
    Some([a.trim().parse().ok()?, b.trim().parse().ok()?])
}

impl OptionsTexts {
    /// Reads `STR# 145` and `STR# 153` from `GameData/UIText.iff`. Any missing
    /// or malformed entry keeps its default value.
    pub fn load(install: &Install) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let mut texts = Self::default();
        if let Some(chunk) = iff.get(b"STR#", OPTIONS_STRINGS) {
            let table = StringTable::parse(iff.data(chunk)).map_err(Error::Format)?;
            let get = |i: usize| table.get(i, 1);
            let pair = |i: usize| get(i).and_then(parse_pair);
            if let Some(p) = pair(0) {
                texts.nbhd_pos = p;
            }
            if let Some(p) = pair(2) {
                texts.save_pos = p;
            }
            if let Some(p) = pair(4) {
                texts.quit_pos = p;
            }
            if let Some(p) = pair(6) {
                texts.graphics_pos = p;
            }
            if let Some(p) = pair(8) {
                texts.sound_pos = p;
            }
            if let Some(p) = pair(10) {
                texts.play_pos = p;
            }
            if let Some(p) = pair(12) {
                texts.graphics_label_origin = p;
            }
            if let Some(p) = pair(13) {
                texts.graphics_label_step = p;
            }
            for (slot, idx) in texts.graphics_labels.iter_mut().zip([14, 17, 20, 23]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            if let Some(p) = pair(26) {
                texts.detail_label_origin = p;
            }
            if let Some(p) = pair(27) {
                texts.detail_label_step = p;
            }
            for (slot, idx) in texts.detail_labels.iter_mut().zip([28, 31]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            if let Some(p) = pair(34) {
                texts.graphics_checkbox_origin = p;
            }
            if let Some(p) = pair(35) {
                texts.graphics_checkbox_step = p;
            }
            if let Some(p) = pair(36) {
                texts.detail_radio_size = p;
            }
            if let Some(p) = pair(37) {
                texts.detail_radio_origin = p;
            }
            if let Some(p) = pair(38) {
                texts.detail_radio_step = p;
            }
            for (slot, idx) in texts.detail_headers.iter_mut().zip([39, 40, 41]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            if let Some(p) = pair(42) {
                texts.sound_origin = p;
            }
            if let Some(p) = pair(43) {
                texts.sound_step = p;
            }
            for (slot, idx) in texts.sound_labels.iter_mut().zip([44, 47, 50]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            if let Some(p) = pair(53)
                && p[0] > 0
            {
                texts.slider_width = p[0];
            }
            if let Some(p) = pair(54) {
                texts.play_origin = p;
            }
            if let Some(p) = pair(55) {
                texts.play_step = p;
            }
            for (slot, idx) in texts.play_left_labels.iter_mut().zip([56, 59, 62, 65]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            for (slot, idx) in texts.play_right_labels.iter_mut().zip([72, 75, 78, 81]) {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            for (slot, idx) in texts
                .action_tooltips
                .iter_mut()
                .zip([1, 3, 5, 7, 9, 11, 69])
            {
                if let Some(s) = get(idx) {
                    *slot = s.to_owned();
                }
            }
            const HELP_STR_INDICES: [(usize, usize); 18] = [
                (15, 16), // Anti-alias
                (18, 19), // Shadows
                (21, 22), // Lighting
                (24, 25), // Interface Effects
                (29, 30), // Terrain Detail
                (32, 33), // Character Detail
                (45, 46), // F/X
                (48, 49), // Music
                (51, 52), // Vox
                (57, 58), // Auto-Centering
                (60, 61), // Free Will
                (63, 64), // Edge Scrolling
                (66, 67), // Sim In Background
                (70, 71), // Reset Tutorial
                (73, 74), // Quick Tips
                (76, 77), // Auto Snapshot
                (79, 80), // Live PIP
                (82, 83), // Export HTML
            ];
            for (slot, (title_i, body_i)) in texts.help_entries.iter_mut().zip(HELP_STR_INDICES) {
                if let Some(t) = get(title_i) {
                    slot.0 = t.trim().to_owned();
                }
                if let Some(b) = get(body_i) {
                    slot.1 = b.to_owned();
                }
            }
        }
        if let Some(chunk) = iff.get(b"STR#", CONFIRM_STRINGS) {
            let table = StringTable::parse(iff.data(chunk)).map_err(Error::Format)?;
            let get = |i: usize| table.get(i, 1);
            if let (Some(title), Some(body)) = (get(1), get(2)) {
                texts.confirm_quit = (title.to_owned(), body.to_owned());
            }
            if let (Some(title), Some(body)) = (get(3), get(4)) {
                texts.confirm_save = (title.to_owned(), body.to_owned());
            }
            if let (Some(title), Some(body)) = (get(5), get(6)) {
                texts.confirm_save_before_quit = (title.to_owned(), body.to_owned());
            }
            if let (Some(title), Some(body)) = (get(7), get(8)) {
                texts.confirm_reset_tutorial = (title.to_owned(), body.to_owned());
            }
        }
        Ok(texts)
    }

    /// Returns the `(title, body)` help strings for `help` (from `STR# 145`).
    pub fn help_text(&self, help: OptionsHelp) -> (&str, &str) {
        let (title, body) = &self.help_entries[help_index(help)];
        (title.as_str(), body.as_str())
    }
}
