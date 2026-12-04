//! A dialog's message: how it is presented, its frame, its text entry, its button labels and what reading it needs.

use super::*;

/// How a dialog is shown, beside what it says: the Dialog instruction's
/// flags and who asked, as the original reads them when it makes the
/// dialog (0x43601c, 0x436a52; legacy-final:crates/sims-vm/src/dialog/presentation.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presentation {
    /// Operand 7 bit 7 clear: the dialog holds the game until it is
    /// answered, with its buttons along the bottom. A non-modal one
    /// (bit set) has a [`DISMISS`] box at its top right instead, and
    /// presses elsewhere go on to the game.
    pub modal: bool,
    /// The caller owns interface events (`World::event_owner`, 0x44d906):
    /// the dialog is put by the event owner's icon (mode 1, 0x436d36;
    /// [`super::anchored_origin`]), not centered. One bigger than the
    /// window keeps to its right edge instead ([`super::layout()`]).
    pub anchored: bool,
    /// The caller is the [`TUTORIAL_CONTROLLER`]: no title is shown.
    pub hide_title: bool,
    /// Operand 5 bit 7: the width search aims at 1.2 times as wide as
    /// tall, not 2.
    pub large: bool,
}

impl Default for Presentation {
    /// A plain modal dialog, as the shell's own dialogs are.
    fn default() -> Self {
        Self {
            modal: true,
            anchored: false,
            hide_title: false,
            large: false,
        }
    }
}

impl Presentation {
    /// What the Dialog instruction's `operands` alone say: modal (operand
    /// 7 bit 7 clear) and large (operand 5 bit 7).
    pub fn from_operands(operands: &[u8; 8]) -> Self {
        Self {
            modal: operands[7] & 0x80 == 0,
            large: operands[5] & 0x80 != 0,
            ..Self::default()
        }
    }

    /// Everything about `dialog`'s presentation, with who asked read from
    /// `world` as it is now: anchored when its caller owns interface
    /// events, title hidden when its caller is the tutorial controller.
    pub fn capture(dialog: &Dialog, world: &World) -> Self {
        let caller = dialog.caller;
        Self {
            anchored: caller != 0 && world.event_owner == caller,
            hide_title: caller != 0
                && world
                    .objects
                    .get(&caller)
                    .is_some_and(|o| o.guid == TUTORIAL_CONTROLLER),
            ..Self::from_operands(&dialog.operands)
        }
    }

    /// The aspect ratio the width search aims at.
    pub(super) fn aspect(self) -> f64 {
        if self.large { LARGE_ASPECT } else { ASPECT }
    }
}
/// Half-period of the `cTSWinTextEdit2` caret blink timer in microseconds:
/// 500 ms (`0x1f4` ms at `0x5f203e`).
pub const CARET_BLINK_US: u64 = 500_000;

/// Button text colors from `CtrlMgr::SetTextColors(4)` (`0x4ff509..0x4ff538`):
/// normal `[0x6f2a94]`, selected/pressed `[0x6f2a9c]`, hover `[0x6f2a98]`,
/// disabled `[0x6f2aa0]`.
pub(crate) const BUTTON_SELECTED: [u8; 3] = [0, 255, 255];
pub(crate) const BUTTON_HOVER: [u8; 3] = [255, 255, 255];
pub(super) const BUTTON_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];
/// `cTSWinTextEdit2` background fill color (`[0x6f2aa4]`, initialized from
/// `RGB(0, 0, 0x52)` at `0x4ff3dd..0x4ff3ef` and passed to `SetColors` at
/// `0x5238cd..0x5238d3`).
pub(super) const ENTRY_FILL: [u8; 3] = rgb565(0x000a);

/// The 9-slice tile sheet a modal dialog draws for its border and interior.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameStyle {
    /// `PopupInfoTiles.bmp` (`3008`, 36×36 = 12×12 tiles, `cTSWinMsgBox`,
    /// `0x4efe3b..0x4efe59`, `0x523528`).
    #[default]
    Popup,
    /// `cTSWinGenDlg` confirmation layout (`0x5e542f..0x5e589b`, `0x5e5d46`):
    /// requests frame slot 5 at `0x5e5441`, which `0x4efe3b..0x4efe59` binds
    /// to `PopupInfoTiles.bmp` (`3008`, 36×36 = 12×12 tiles).
    Generic,
}

impl FrameStyle {
    /// UIGraphics bitmap resource ID for this frame style.
    pub const fn resource_id(self) -> i32 {
        match self {
            Self::Popup | Self::Generic => BACKGROUND,
        }
    }

    /// Fallback 9-slice tile inset when the bitmap is not loaded.
    pub(super) const fn default_inset(self) -> i32 {
        INSET
    }
}

/// The text the original shows where a dialog string is missing or empty
/// and the caller gave no default (0x6c29bc, used only at 0x436a37 in
/// the string fetch 0x4369de). The message's own text has no default
/// (0x436142..0x436155); a button falls back to its UIText label first
/// (0x435f4e).
pub(super) const MISSING: &str = "Missing string!!!";

/// One dialog, ready to lay out.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The object whose Dialog instruction asked.
    pub caller: u16,
    pub title: String,
    pub text: String,
    /// The buttons' labels in answer order: the first button, then the
    /// second and third.
    pub buttons: Vec<String>,
    pub icon: Option<Image>,
    /// The text typed into a dialog that asks for text (kind 3) or the Lot Name
    /// field of an edit-mode Save Card (`0x50da07`); None for any other dialog.
    pub entry: Option<String>,
    /// Optional second text field: the Lot Description field (`0x50db31`, max
    /// 254 chars) on an edit-mode Save Card (`cWinEditLotInfo`, `0x50d68a`).
    pub secondary_entry: Option<String>,
    /// Which 9-slice frame tile sheet (`PopupInfoTiles.bmp` 3008 or
    /// `GenDlg.bmp` 22) the dialog uses.
    pub frame: FrameStyle,
    /// Whether this dialog uses the edit-mode Save Card layout (`0x50d68a..0x50de10`,
    /// centered around `SAVE_CARD` 4994 with Lot Name and Lot Description fields).
    pub save_card: bool,
    /// The rows of a radio dialog (`cWinRadioDialogBox`, `0x526dda`), one
    /// per option, above its OK and Cancel buttons; empty for any other
    /// dialog. The first row starts checked (`0x527400..0x527422`).
    pub choices: Vec<String>,
    /// Modal or not, anchored, title hidden, large ([`Presentation`]).
    pub presentation: Presentation,
}

/// What a dialog that asks for text holds when it opens: the original
/// passes this string to its entry field (0x436c48, 0x523808).
pub const ENTRY_START: &str = "Hello world";
/// The most characters the entry field holds (0x5238a1, field +0x138,
/// checked by 0x5f334f and 0x5f33be). The original counts bytes of its
/// text encoding, the same as characters in a single-byte one.
pub const ENTRY_MOST: usize = 64;
/// Maximum characters in the Save Card's Lot Name field (`0x50db03`: `push 0x31`).
pub const SAVE_CARD_NAME_MOST: usize = 49;
/// Maximum characters in the Save Card's Lot Description field (`0x50dc50`: `push 0xfe`).
pub const SAVE_CARD_DESC_MOST: usize = 254;
/// The entry field's height (0x524420).
pub(super) const ENTRY_HEIGHT: i32 = 36;

/// Types `typed` at the end of the dialog's entry, if it asks for text,
/// is not full and `typed` is not a control character. Returns whether
/// the text changed.
pub fn type_into(message: &mut Message, typed: char) -> bool {
    match &mut message.entry {
        Some(text) if !typed.is_control() && text.chars().count() < ENTRY_MOST => {
            text.push(typed);
            true
        }
        _ => false,
    }
}

/// Erases the entry's last character. Returns whether the text changed.
pub fn erase(message: &mut Message) -> bool {
    message.entry.as_mut().and_then(String::pop).is_some()
}

/// The default button labels (`STR# 142`) and localized Yes/No confirmation
/// hotkeys (`STR# 161` entries 7 and 8, loaded into `[0x6d7530]` at
/// `0x4f370d..0x4f374e`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Labels {
    labels: Vec<String>,
    yes_key: char,
    no_key: char,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            labels: Vec::new(),
            yes_key: 'y',
            no_key: 'n',
        }
    }
}

impl Labels {
    /// Reads labels (`STR# 142`) and confirmation hotkeys (`STR# 161[7..8]`)
    /// from the install's `GameData/UIText.iff`.
    pub fn load(install: &Install) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let mut labels = Vec::new();
        if let Some(chunk) = iff.get(b"STR#", LABELS) {
            let table = StringTable::parse(iff.data(chunk)).map_err(Error::Format)?;
            labels = (0..table.entries.len())
                .filter_map(|i| table.get(i, 1).map(str::to_owned))
                .collect();
        }
        let mut yes_key = 'y';
        let mut no_key = 'n';
        if let Some(chunk) = iff.get(b"STR#", HOTKEYS)
            && let Ok(table) = StringTable::parse(iff.data(chunk))
        {
            if let Some(ch) = table.get(6, 1).and_then(|s| s.chars().next()) {
                yes_key = ch;
            }
            if let Some(ch) = table.get(7, 1).and_then(|s| s.chars().next()) {
                no_key = ch;
            }
        }
        Ok(Self {
            labels,
            yes_key,
            no_key,
        })
    }

    pub fn new(labels: Vec<String>) -> Self {
        Self {
            labels,
            yes_key: 'y',
            no_key: 'n',
        }
    }

    /// Overrides the confirmation Yes/No hotkeys (for localized tests).
    pub fn with_hotkeys(mut self, yes_key: char, no_key: char) -> Self {
        self.yes_key = yes_key;
        self.no_key = no_key;
        self
    }

    /// Localized Yes shortcut key from `UIText.iff STR# 161[7]` (`[0x6d7530]`).
    pub fn yes_key(&self) -> char {
        self.yes_key
    }

    /// Localized No shortcut key from `UIText.iff STR# 161[8]` (`[0x6d7531]`).
    pub fn no_key(&self) -> char {
        self.no_key
    }

    /// Label `n` as [`Labels::get`] numbers them, if the table has it.
    pub fn label(&self, n: usize) -> Option<&str> {
        n.checked_sub(1)
            .and_then(|i| self.labels.get(i))
            .map(String::as_str)
    }

    /// Label `n`, counting from 1 as the table's users do (1 OK, 2 Cancel,
    /// 3 Yes, 4 No in `GameData/UIText.iff STR# 142`).
    pub fn get(&self, n: usize) -> &str {
        n.checked_sub(1)
            .and_then(|i| self.labels.get(i))
            .map_or(MISSING, String::as_str)
    }
}

/// The dialog record that waits for the player: made and not yet
/// answered. A modal one comes first, since the lot waits on it, even
/// behind a non-modal one still shown (operand 7 bit 7 set) that the game
/// goes on around; otherwise the first waiting record.
pub fn pending(world: &World) -> Option<&Dialog> {
    let waiting = || world.dialogs.records.iter().filter(|r| r.status <= 1);
    waiting()
        .find(|r| r.operands[7] & 0x80 == 0)
        .or_else(|| waiting().next())
}

/// Cached neighborhood family metadata (`FAMI` / `FAMs`) used by `$Family`
/// (`0x44c034`) and `$FamilyAssets:N` (`0x44bf66`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilyInfo {
    pub name: String,
    pub assets: i32,
}

/// Optional cached UI context passed into [`Message::read_with_context`] so
/// ordinary VM dialogs (`0..=4`) resolve `$Me`/`$Object`/`$Neighbor`/`$Job`/
/// `$FameTitleLocal`/`$Family`/`$FamilyAssets`/`$TokenNameLocal`/`$CatalogLocal`
/// tokens and icon modes `0, 2` and 4 without re-reading character or career
/// archives from disk.
#[derive(Default)]
pub struct DialogContext<'a> {
    pub faces: Option<&'a Faces>,
    /// Runtime character names assigned by Make New Character (`0x44b0a8`),
    /// checked before `faces` so same-tick creations format immediately.
    pub character_names: Option<&'a std::collections::BTreeMap<u32, String>>,
    pub thumbnails: Option<&'a mut Thumbnails>,
    pub art: Option<&'a Art>,
    pub careers: Option<&'a Careers>,
    pub fame: Option<&'a Fame>,
    pub families: Option<&'a std::collections::BTreeMap<i32, FamilyInfo>>,
    /// The UI bitmaps a `gz`/`gzi` named icon asks for when `art` lacks
    /// them.
    pub ui: Option<&'a UiGraphics>,
    /// Who the selected Sim knows, for a `rel` named icon.
    pub known: Option<&'a Acquaintances>,
    /// The household's members, as [`crate::household::Snapshot::read`]
    /// takes them, for a `rel` named icon.
    pub members: &'a [u32],
}
