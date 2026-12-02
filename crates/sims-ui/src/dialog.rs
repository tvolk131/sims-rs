//! Message dialogs: what the Dialog primitive asks the player, drawn the
//! way the original draws it.
//!
//! The simulation keeps only a dialog's record: its caller, the
//! instruction's operands and its status (`sims_sim::Dialog`). What the
//! dialog says is presentation, so it is read here: the strings are
//! entries of the caller's code owner's `STR#` 301, picked by the
//! operands, and the icon is one of its `BMP_` chunks.
//!
//! The layout is the original's (0x523fe3, 0x524257, 0x535266), read
//! from the exe and checked against a screenshot of the original at 800
//! by 600 (the Magic Town notice on the Goth house);
//! `docs/decisions/20261115-message-dialog-layout.md` says what is read
//! and what is inferred.

use crate::art::{Art, KEY};
use crate::command::Command;
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::household::{Acquaintances, Careers, Faces, Fame, loaded_us_english};
use crate::hud::{LABEL, rgb565};
use crate::thumbnail::Thumbnails;
use crate::{Error, Result};
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Catalog, CatalogText, Index, Install};
use sims_formats::bitmap::{self, Image};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_sim::{Dialog, World};
use std::cell::Cell;

/// The string table a private dialog's text comes from.
pub const STRINGS: u16 = 301;
/// The table of default button labels in `GameData/UIText.iff`: 1 OK,
/// 2 Cancel, 3 Yes, 4 No.
pub const LABELS: u16 = 142;
/// The table of localized keyboard hotkeys in `GameData/UIText.iff`
/// (`0x4f370d..0x4f374e`: 7 Yes, 8 No -> stored in `[0x6d7530]`).
pub const HOTKEYS: u16 = 161;
/// A dialog's icon is `BMP_` 5000 plus operand 1 in the caller's file
/// (icon mode 3; legacy/crates/sims-vm/src/dialog.rs `private_bitmap_id`).
pub const ICONS: u16 = 5000;
/// The shared `WinBtn.bmp` (registered at 0x4efe20, 0x4efe33 and
/// 0x5e7d90): four cells of 65 by 33 (normal, selected, hover, disabled).
pub const BUTTON: i32 = 17;
/// The dialog frame 9-slice tile sheet (`kCatalogPopupBackTiles`,
/// `PopupInfoTiles.bmp`, 36×36 = 3×3 grid of 12×12 tiles, registered at
/// CtrlMgr slot 5 at `0x4efe3b..0x4efe59` and loaded in `cTSWinMsgBox::Init`
/// at `0x523528..0x523536`).
pub const BACKGROUND: i32 = 3008;
/// The generic dialog frame 9-slice tile sheet (`kSMSystemGenDlgEdge`,
/// `GenDlg.bmp`, 30×30 = 3×3 grid of 10×10 tiles, CtrlMgr slot 9 at
/// `0x4efec9..0x4efede`, used by `cTSWinGenDlg::Init` at `0x5e8f3d`).
pub const GENERIC_FRAME: i32 = 22;
/// The portrait backing bitmap (`kPictureDialogStub`, `SimStub.BMP`,
/// 133×103, loaded at `0x523572`) drawn behind 45×45 (`0x2d × 0x2d`)
/// dialog icons (`0x524660..0x524782`, `0x524a6c..0x524ae7`).
pub const ICON_STUB: i32 = 4992;
/// The dismiss box a non-modal dialog shows in place of its buttons
/// (`MinimizeBox.bmp`, 48×11: four 12×11 cells, normal, selected, hover,
/// disabled, as [`BUTTON`]'s; legacy/crates/sims-app/src/tutorial_dialog.rs).
pub const DISMISS: i32 = 31;
/// The dismiss box's size and how far in from the dialog's top right
/// corner it sits (the old prototype's `Card::layout`).
pub const DISMISS_SIZE: [i32; 2] = [12, 11];
const DISMISS_MARGIN: i32 = 5;
/// A radio dialog's unchecked row (`kNewOptionRadio`, `NewRadio.bmp`,
/// 80×20: four 20×20 cells, normal, selected, hover, disabled, as
/// [`BUTTON`]'s), which every row starts with (`cWinRadioDialogBox`,
/// `0x527257..0x527305`).
pub const RADIO: i32 = 4820;
/// The checked row's art (`kNewOptionRadioSelected`, `NewRadioSelected.bmp`,
/// 80×20), swapped in for the first row at `0x527400` and for a clicked
/// row at `0x527874`.
pub const RADIO_SELECTED: i32 = 4821;
/// The art a dialog needs besides the fonts.
pub const RESOURCES: [i32; 7] = [
    BUTTON,
    BACKGROUND,
    GENERIC_FRAME,
    ICON_STUB,
    DISMISS,
    RADIO,
    RADIO_SELECTED,
];
/// The tutorial controller's GUID: the original compares a dialog's
/// caller with it and shows that caller's dialogs without a title (the
/// old prototype's `Presentation::capture`; the same controller
/// `sims_sim::load` names).
pub const TUTORIAL_CONTROLLER: u32 = 0xC324_9A1D;

/// How a dialog is shown, beside what it says: the Dialog instruction's
/// flags and who asked, as the original reads them when it makes the
/// dialog (0x43601c, 0x436a52; legacy/crates/sims-vm/src/dialog/presentation.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Presentation {
    /// Operand 7 bit 7 clear: the dialog holds the game until it is
    /// answered, with its buttons along the bottom. A non-modal one
    /// (bit set) has a [`DISMISS`] box at its top right instead, and
    /// presses elsewhere go on to the game.
    pub modal: bool,
    /// The caller owns interface events (`World::event_owner`, 0x44d906):
    /// the dialog is put at the window's top right, not centered.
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
    fn aspect(self) -> f64 {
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
const BUTTON_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];
/// `cTSWinTextEdit2` background fill color (`[0x6f2aa4]`, initialized from
/// `RGB(0, 0, 0x52)` at `0x4ff3dd..0x4ff3ef` and passed to `SetColors` at
/// `0x5238cd..0x5238d3`).
const ENTRY_FILL: [u8; 3] = rgb565(0x000a);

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
    const fn default_inset(self) -> i32 {
        INSET
    }
}

/// The text the original shows for a missing string (the old
/// prototype's `select_text`). **Unverified.**
const MISSING: &str = "Missing string!!!";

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
const ENTRY_HEIGHT: i32 = 36;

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

/// OBJD byte offsets used when resolving object display names and portraits.
const OBJD_MASTER_OFFSET: usize = 0x14;
const OBJD_SUB_INDEX_OFFSET: usize = 0x16;
const OBJD_CTSS_OFFSET: usize = 0x52;
const PERSON_KIND: u16 = 2;
/// `BMP_` 2002 is the character portrait embedded in `Characters/*.iff` (`0x4e9338`).
const PORTRAIT_BMP_ID: u16 = 2002;
const FACE_SIZE: u32 = 45;

/// Reads the definition's localized catalog name and description via 1.91's
/// `0x457d3b` / `0x4061e3` rules (`CATS` `description\0name\0`, `CTSS` in
/// loader order, person multi-language fallback, `*<OBJD label>` fallback).
fn catalog_text(guid: u32, world: &World, index: &Index, catalog: &Catalog) -> Option<CatalogText> {
    let resolved_guid = world.characters.definition(guid);
    let obj = catalog.object(resolved_guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff.get(b"OBJD", obj.chunk)?;
    let data = iff.data(chunk);
    let ctss_id = if data.len() >= OBJD_CTSS_OFFSET + 2 {
        u16::from_le_bytes([data[OBJD_CTSS_OFFSET], data[OBJD_CTSS_OFFSET + 1]])
    } else {
        0
    };
    let cats = iff.get(b"CATS", ctss_id).map(|c| iff.data(c));
    let ctss = iff
        .get(b"CTSS", ctss_id)
        .map(|c| (iff.data(c), iff.resource_flags(c)));
    CatalogText::read(
        cats,
        ctss,
        iff.label_bytes(chunk),
        US_ENGLISH,
        obj.kind == PERSON_KIND,
    )
    .ok()
}

/// Reads a localized catalog display name (`0x4573d9` / `0x457d3b` / `0x4061e3`)
/// for `guid`, honoring runtime Make New Character names and cached `Faces`.
fn catalog_display_name(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    character_names: Option<&std::collections::BTreeMap<u32, String>>,
) -> Option<String> {
    if let Some(name) = character_names
        .and_then(|m| m.get(&guid))
        .filter(|s| !s.is_empty())
    {
        return Some(name.clone());
    }
    if let Some(name) = faces.and_then(|f| f.name(guid)).filter(|s| !s.is_empty()) {
        return Some(name.to_owned());
    }
    let text = catalog_text(guid, world, index, catalog)?;
    let name = sims_formats::strings::decode(&text.name, US_ENGLISH);
    (!name.is_empty()).then_some(name)
}

/// Reads the localized catalog description (`0x4573de` / `0x457d3b` +0xc /
/// `0x4061e3`, `CTSS` slot 2 or `CATS` first C-string) for `guid`. Returns
/// `""` when the definition has no description.
fn catalog_description(guid: u32, world: &World, index: &Index, catalog: &Catalog) -> String {
    catalog_text(guid, world, index, catalog)
        .map(|text| sims_formats::strings::decode(&text.description, US_ENGLISH))
        .unwrap_or_default()
}

/// Whether `guid` is in the interface's table of person types (`0x4e9753`,
/// `OBJD` type 2 at startup or created by Make New Character), matching
/// `sims_vm`'s `listed_person_type` used by `$NeighborLocal` (`0x44c616`).
fn is_listed_person(guid: u32, world: &World, catalog: &Catalog) -> bool {
    world.characters.made.contains_key(&guid)
        || catalog.object(guid).is_some_and(|o| o.kind == PERSON_KIND)
}

/// Resolves the master GUID for a multi-tile object (`0x45728d..0x43ae0a`).
/// Returns `None` for a multi-tile sub-object whose group has no master
/// (`0x436345..0x43634d`), matching native mode-0 icon handling.
fn master_guid_opt(guid: u32, world: &World, index: &Index, catalog: &Catalog) -> Option<u32> {
    if world.characters.made.contains_key(&guid) {
        return Some(guid);
    }
    let obj = catalog.object(guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff.get(b"OBJD", obj.chunk)?;
    let data = iff.data(chunk);
    if data.len() < OBJD_SUB_INDEX_OFFSET + 2 {
        return Some(guid);
    }
    let master = i16::from_le_bytes([data[OBJD_MASTER_OFFSET], data[OBJD_MASTER_OFFSET + 1]]);
    let sub_index =
        i16::from_le_bytes([data[OBJD_SUB_INDEX_OFFSET], data[OBJD_SUB_INDEX_OFFSET + 1]]);
    if master == 0 || sub_index == -1 {
        return Some(guid);
    }
    for (&cand_guid, &idx) in &catalog.by_guid {
        let cand = &catalog.objects[idx];
        if cand.resource != obj.resource {
            continue;
        }
        let Some(c) = iff.get(b"OBJD", cand.chunk) else {
            continue;
        };
        let d = iff.data(c);
        if d.len() >= OBJD_SUB_INDEX_OFFSET + 2 {
            let cm = i16::from_le_bytes([d[OBJD_MASTER_OFFSET], d[OBJD_MASTER_OFFSET + 1]]);
            let cs = i16::from_le_bytes([d[OBJD_SUB_INDEX_OFFSET], d[OBJD_SUB_INDEX_OFFSET + 1]]);
            if cm == master && cs == -1 {
                return Some(cand_guid);
            }
        }
    }
    None
}

/// Resolves the master GUID for a multi-tile object, falling back to `guid`
/// when reading an object thumbnail directly.
fn master_guid_for(guid: u32, index: &Index, catalog: &Catalog) -> u32 {
    let Some(obj) = catalog.object(guid) else {
        return guid;
    };
    let Some(res) = index.resources.get(obj.resource) else {
        return guid;
    };
    let Ok(bytes) = res.read() else {
        return guid;
    };
    let Ok(iff) = Iff::parse(bytes) else {
        return guid;
    };
    let Some(chunk) = iff.get(b"OBJD", obj.chunk) else {
        return guid;
    };
    let data = iff.data(chunk);
    if data.len() < OBJD_SUB_INDEX_OFFSET + 2 {
        return guid;
    }
    let master = i16::from_le_bytes([data[OBJD_MASTER_OFFSET], data[OBJD_MASTER_OFFSET + 1]]);
    let sub_index =
        i16::from_le_bytes([data[OBJD_SUB_INDEX_OFFSET], data[OBJD_SUB_INDEX_OFFSET + 1]]);
    if master == 0 || sub_index == -1 {
        return guid;
    }
    for (&cand_guid, &idx) in &catalog.by_guid {
        let cand = &catalog.objects[idx];
        if cand.resource != obj.resource {
            continue;
        }
        let Some(c) = iff.get(b"OBJD", cand.chunk) else {
            continue;
        };
        let d = iff.data(c);
        if d.len() >= OBJD_SUB_INDEX_OFFSET + 2 {
            let cm = i16::from_le_bytes([d[OBJD_MASTER_OFFSET], d[OBJD_MASTER_OFFSET + 1]]);
            let cs = i16::from_le_bytes([d[OBJD_SUB_INDEX_OFFSET], d[OBJD_SUB_INDEX_OFFSET + 1]]);
            if cm == master && cs == -1 {
                return cand_guid;
            }
        }
    }
    guid
}

/// Returns whether `guid` is a person object definition (`OBJD +0x12 == 2`).
fn is_person_guid(guid: u32, world: &World, catalog: &Catalog) -> bool {
    if world.characters.made.contains_key(&guid) {
        return true;
    }
    if world
        .objects
        .values()
        .any(|o| o.guid == guid && o.person.is_some())
    {
        return true;
    }
    if world
        .neighbors
        .slots
        .iter()
        .flatten()
        .any(|n| n.guid == guid)
    {
        return true;
    }
    catalog.object(guid).is_some_and(|o| o.kind == PERSON_KIND)
}

/// Normalizes a character portrait bitmap into a 45×45 face image so
/// `dialog::layout` backs it with `SimStub.BMP` (`4992`, `0x524a6c..0x524ae7`).
fn normalize_face_45(src: &Image) -> Image {
    if src.width == FACE_SIZE && src.height == FACE_SIZE {
        return src.clone();
    }
    // Many character `BMP_ 2002` strips pack multiple square cells side by side.
    let src_w =
        if src.height > 0 && src.width >= src.height * 2 && src.width.is_multiple_of(src.height) {
            src.height
        } else {
            src.width.max(1)
        };
    let src_h = src.height.max(1);
    let mut rgba = vec![0u8; (FACE_SIZE * FACE_SIZE * 4) as usize];
    for y in 0..FACE_SIZE {
        let sy = ((u64::from(y) * u64::from(src_h)) / u64::from(FACE_SIZE))
            .min(u64::from(src_h - 1)) as u32;
        for x in 0..FACE_SIZE {
            let sx = ((u64::from(x) * u64::from(src_w)) / u64::from(FACE_SIZE))
                .min(u64::from(src_w - 1)) as u32;
            if let Some(px) = src.pixel(sx, sy) {
                let off = ((y * FACE_SIZE + x) * 4) as usize;
                rgba[off..off + 4].copy_from_slice(&px);
            }
        }
    }
    Image {
        width: FACE_SIZE,
        height: FACE_SIZE,
        rgba,
    }
}

/// Resolves a 45×45 person portrait for `guid` (backed by `SimStub.BMP` `4992`).
fn resolve_person_portrait(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
) -> Option<Image> {
    if let Some(face) = faces.and_then(|f| f.face(guid)) {
        return Some(normalize_face_45(face));
    }
    let lookup_guid = world
        .characters
        .made
        .get(&guid)
        .map_or(guid, |made| made.template);
    if let Some(face) = faces.and_then(|f| f.face(lookup_guid)) {
        return Some(normalize_face_45(face));
    }
    let obj = catalog.object(lookup_guid)?;
    let res = index.resources.get(obj.resource)?;
    let bytes = res.read().ok()?;
    let iff = Iff::parse(bytes).ok()?;
    let chunk = iff
        .get(b"BMP_", PORTRAIT_BMP_ID)
        .or_else(|| iff.get(b"BMP_", 2001))
        .or_else(|| iff.get(b"BMP_", 2000))?;
    let mut img = bitmap::bmp(iff.data(chunk)).ok()?;
    img.key(KEY);
    Some(normalize_face_45(&img))
}

/// Resolves a catalog icon / thumbnail for non-person object `guid`.
fn resolve_object_icon(
    guid: u32,
    index: &Index,
    catalog: &Catalog,
    thumbnails: Option<&mut Thumbnails>,
    art: Option<&Art>,
) -> Option<Image> {
    let master = master_guid_for(guid, index, catalog);
    let extract = |thumbs: &mut Thumbnails| -> Option<Image> {
        let _ = thumbs.read(index, catalog, master);
        if let Some(art) = art
            && let Some(icon) = thumbs.icon(art, master)
        {
            return Some(icon);
        }
        let thumb = thumbs.item(master).and_then(|i| i.thumbnail.as_ref())?;
        let w = if thumb.width > crate::thumbnail::SIZE {
            thumb.width / 2
        } else {
            thumb.width
        };
        let h = thumb.height;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                if let Some(px) = thumb.pixel(x, y) {
                    let off = ((y * w + x) * 4) as usize;
                    rgba[off..off + 4].copy_from_slice(&px);
                }
            }
        }
        Some(Image {
            width: w,
            height: h,
            rgba,
        })
    };
    if let Some(thumbs) = thumbnails {
        extract(thumbs)
    } else {
        let mut temp = Thumbnails::default();
        extract(&mut temp)
    }
}

/// Resolves either a 45×45 person portrait or a catalog object icon for `guid`.
fn resolve_guid_icon(
    guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    thumbnails: Option<&mut Thumbnails>,
    art: Option<&Art>,
) -> Option<Image> {
    if is_person_guid(guid, world, catalog)
        && let Some(portrait) = resolve_person_portrait(guid, world, index, catalog, faces)
    {
        return Some(portrait);
    }
    resolve_object_icon(guid, index, catalog, thumbnails, art)
}

/// What a named dialog icon asks for: icon mode 4's formatted string
/// operand 1, read at 0x436536..0x436933 when nothing set the icon yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamedIcon {
    /// `gz N` and `gzi N`: UI bitmap N (0x4368b6, loaded by 0x5a578d).
    /// A category of two letters keeps only the first quarter of the
    /// width, a button strip's first cell (0x4368ff); `gzi` keeps it all.
    Global { id: i32, button_cell: bool },
    /// `my N`: `BMP_` N in the caller's own file (0x43665a..0x43669e,
    /// 0x5a5752), whole.
    Mine(i32),
    /// `guid N`: the catalog picture of type N (0x4366d8..0x436728:
    /// 0x43ac10, its picture at +0x84, 45 by 45).
    Type(u32),
    /// `rel`: the third of the five faces of the person the selected Sim's
    /// relationship list starts with (0x436762..0x436816: 0x4e986d,
    /// 0x4e9deb listing everyone, 0x4e94a4). The number is not read.
    Relation,
    /// `job N`: row N of the 22 job pictures; -1 is the school's row 11
    /// (0x436850..0x4368b4, 0x530a7b).
    Job(i32),
}

/// Reads a named icon the way 0x436552..0x436850 does:
///
/// - The text is split at its first space into a category and a number.
///   Every later space is dropped, so `gz 4 5 0 0` reads 4500, and the
///   string ends at a NUL.
/// - The category is compared without ASCII case (0x46f891).
/// - The number is the CRT's `atol` (0x636029 → 0x635f9e): leading
///   white space, a sign, then digits, wrapping on overflow.
/// - An unknown category, or a `gz`, `gzi` or `my` number of 0, shows
///   nothing.
pub fn named_icon(text: &str) -> Option<NamedIcon> {
    let mut category = Vec::new();
    let mut number = Vec::new();
    let mut second = false;
    for &byte in text.as_bytes().iter().take_while(|&&b| b != 0) {
        if byte == b' ' {
            second = true;
        } else if second {
            number.push(byte);
        } else {
            category.push(byte);
        }
    }
    let atol = || {
        let digits = number
            .iter()
            .position(|b| !matches!(b, b'\t' | b'\n' | 0x0b | 0x0c | b'\r'))
            .map_or(&[][..], |at| &number[at..]);
        let (negative, digits) = match digits.first() {
            Some(b'-') => (true, &digits[1..]),
            Some(b'+') => (false, &digits[1..]),
            _ => (false, digits),
        };
        let value = digits
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .fold(0u32, |n, d| {
                n.wrapping_mul(10).wrapping_add(u32::from(d - b'0'))
            });
        (if negative {
            value.wrapping_neg()
        } else {
            value
        }) as i32
    };
    let is = |name: &str| category.eq_ignore_ascii_case(name.as_bytes());
    if is("gz") || is("gzi") {
        let id = atol();
        (id != 0).then_some(NamedIcon::Global {
            id,
            button_cell: category.len() == 2,
        })
    } else if is("my") {
        let id = atol();
        (id != 0).then_some(NamedIcon::Mine(id))
    } else if is("guid") {
        Some(NamedIcon::Type(atol() as u32))
    } else if is("rel") {
        Some(NamedIcon::Relation)
    } else if is("job") {
        Some(NamedIcon::Job(atol()))
    } else {
        None
    }
}

/// The job pictures' row for `job` (0x530a7b): -1, the school, is row
/// 11, and only 0 to 21 name a row.
pub fn job_row(job: i32) -> Option<u32> {
    let row = if job == -1 { 11 } else { job };
    u32::try_from(row).ok().filter(|&row| row < 22)
}

/// The picture a named icon shows, or None where the original shows none.
fn resolve_named_icon(
    named: NamedIcon,
    caller_guid: u32,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    ctx: &mut DialogContext<'_>,
) -> Option<Image> {
    match named {
        NamedIcon::Global { id, button_cell } => {
            let image = match ctx.art.and_then(|art| art.image(id)) {
                Some(image) => image.clone(),
                None => ctx.ui?.bitmap(id, US_ENGLISH).ok()??,
            };
            global_picture(image, button_cell)
        }
        NamedIcon::Mine(id) => {
            let id = u16::try_from(id).ok()?;
            let object = catalog.object(world.characters.definition(caller_guid))?;
            let iff = Iff::parse(index.resources.get(object.resource)?.read().ok()?).ok()?;
            let mut image = bitmap::bmp(iff.data(iff.get(b"BMP_", id)?)).ok()?;
            image.key(KEY);
            Some(image)
        }
        NamedIcon::Type(guid) => {
            catalog.object(guid)?;
            resolve_object_icon(guid, index, catalog, ctx.thumbnails.as_deref_mut(), ctx.art)
        }
        NamedIcon::Relation => {
            let known = ctx.known?;
            let selected = world.objects.get(&world.selected()?)?;
            let first = crate::household::first_relation(world, selected.guid, ctx.members, known)?;
            let moods = match ctx.faces.and_then(|f| f.moods(first)) {
                Some(moods) => moods.clone(),
                None => {
                    let object = catalog.object(first)?;
                    let iff =
                        Iff::parse(index.resources.get(object.resource)?.read().ok()?).ok()?;
                    let mut image =
                        bitmap::bmp(iff.data(iff.get(b"BMP_", crate::household::MOODS)?)).ok()?;
                    image.key(KEY);
                    image
                }
            };
            let width = moods.width / 5;
            moods.crop(2 * width, 0, width, moods.height)
        }
        NamedIcon::Job(job) => job_picture(ctx.art?, job),
    }
}

/// A `gz`/`gzi` bitmap keyed (0x436928) and, for `gz`, cut to its first
/// quarter (0x4368ff..0x43690f).
fn global_picture(mut image: Image, button_cell: bool) -> Option<Image> {
    image.key(KEY);
    if button_cell {
        image = image.crop(0, 0, image.width / 4, image.height)?;
    }
    Some(image)
}

/// Row [`job_row`] of the job pictures (`kJobPopupComposite`), the
/// height split evenly in 22 (0x530a95..0x530ad4).
fn job_picture(art: &Art, job: i32) -> Option<Image> {
    let row = job_row(job)?;
    let image = art.image(crate::hud::id::JOB_POPUP)?;
    let height = image.height / 22;
    image.crop(0, height * row, image.width, height)
}

/// Parses optional `:N` and `:M` integer suffixes after a `$Local` / `$TimeLocal`
/// / `$NeighborLocal` / `$Job*` token (`0x44caf6`).
fn parse_token_numbers(bytes: &[u8], mut end: usize) -> (i32, i32, usize) {
    let mut numbers = [-1i32; 2];
    for slot in &mut numbers {
        if bytes.get(end) != Some(&b':') {
            break;
        }
        end += 1;
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits > 0 {
            *slot = bytes[end..end + digits].iter().take(15).fold(0i32, |n, d| {
                n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
            });
        }
        end += digits;
    }
    (numbers[0], numbers[1], end)
}

/// Whether `replacement` contains `token` past its first character, which
/// would never terminate under 1.91's `inc` rescanning (`0x4558a0`, `0x44caf6`).
fn never_ends(token: &str, replacement: &str) -> bool {
    replacement
        .char_indices()
        .skip(1)
        .any(|(i, _)| replacement[i..].starts_with(token))
}

/// Next search offset after visiting a match at `place` in `text`: matches
/// 1.91's `inc` rescanning (`place + 1` char boundary), falling back to
/// advancing past `replacement` only when `never_ends(token, replacement)`
/// would otherwise loop forever in the UI.
fn advance_after(text: &str, place: usize, token: &str, replacement: Option<&str>) -> usize {
    if let Some(rep) = replacement
        && never_ends(token, rep)
    {
        return place + rep.len();
    }
    place + text[place..].chars().next().map_or(1, char::len_utf8)
}

/// Replaces each occurrence of `token` in `text` with `replacement` using
/// 1.91's `0x4558a0` + `inc` rescanning while guaranteeing termination on
/// self-referential replacements.
fn replace_token_safe(text: &str, token: &str, replacement: &str) -> String {
    if !text.contains(token) {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    let mut from = 0;
    while let Some(place) = out
        .get(from..)
        .and_then(|s| s.find(token))
        .map(|i| i + from)
    {
        out.replace_range(place..place + token.len(), replacement);
        from = advance_after(&out, place, token, Some(replacement));
    }
    out
}

/// Action taken for one match inside [`local_pass`].
enum LocalAction {
    /// Replace `place..end` with the string (empty strings are written as-is).
    Replace(String),
    /// Leave the token intact and continue searching from `place + 1`.
    Keep,
    /// Leave the token intact and terminate this pass (`$NeighborLocal`
    /// `0x44c616: je 0x44c653` when a neighbor type is not listed).
    Stop,
}

/// Runs one `0x44caf6`-parsed token pass over `text` with exact 1.91 `inc`
/// rescanning and non-looping termination guard.
fn local_pass(
    mut text: String,
    token: &str,
    mut with: impl FnMut(i32, i32) -> LocalAction,
) -> String {
    if !text.contains(token) {
        return text;
    }
    let mut from = 0;
    while let Some(place) = text
        .get(from..)
        .and_then(|s| s.find(token))
        .map(|i| i + from)
    {
        let (first, second, end) = parse_token_numbers(text.as_bytes(), place + token.len());
        match with(first, second) {
            LocalAction::Replace(rep) => {
                text.replace_range(place..end, &rep);
                from = advance_after(&text, place, token, Some(&rep));
            }
            LocalAction::Keep => {
                from = advance_after(&text, place, token, None);
            }
            LocalAction::Stop => break,
        }
    }
    text
}

/// Returns `n` as a valid local index in `0..count`, matching 1.91's signed
/// bounds check (`0x44bf1a`).
fn in_locals(n: i32, count: usize) -> Option<usize> {
    usize::try_from(n).ok().filter(|&i| i < count)
}

/// Formats an hour in `[0, 24)` in US English (`0x4a6ab1` -> `0x5fe51e`:
/// `"%2u:00 am/pm"`).
pub(crate) fn format_hour(hour: i16) -> String {
    let suffix = if hour < 12 { "am" } else { "pm" };
    let display = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{display:2}:00 {suffix}")
}

/// Formats one ordinary dialog string through the Complete Collection 1.91
/// `0x44bf1a` pass order without mutating `world` or trapping.
///
/// Updates `portrait_guid` whenever `$Object` (`0x44c1af`) or `$Neighbor`
/// (`0x44c69f`) resolves a valid entity (matching `[ebp+0x14]` in `0x44bf1a`;
/// `$NeighborLocal` at `0x44c590` does not write `[ebp+0x14]`).
#[allow(clippy::too_many_arguments)]
fn format_dialog_text(
    input: &str,
    caller: u16,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    character_names: Option<&std::collections::BTreeMap<u32, String>>,
    careers: Option<&Careers>,
    fame: Option<&Fame>,
    families: Option<&std::collections::BTreeMap<i32, FamilyInfo>>,
    portrait_guid: &mut Option<u32>,
) -> String {
    if !input.contains('$') {
        return input.to_owned();
    }
    let mut text = input.to_owned();
    let caller_obj = world.objects.get(&caller);
    let top_frame = caller_obj.and_then(|o| o.stack.last());
    let locals: &[i16] = top_frame.map_or(&[], |f| f.locals.as_slice());
    let stack_object = top_frame.map_or(0, |f| f.stack_object);
    let stack_obj = u16::try_from(stack_object)
        .ok()
        .filter(|&id| id > 0)
        .and_then(|id| world.objects.get(&id));
    let neighbor_rec = world.neighbors.get(stack_object);
    let display_name =
        |guid: u32| catalog_display_name(guid, world, index, catalog, faces, character_names);

    // Pass 1: `$FamilyAssets:N` (`0x44bf66`: family ID in local `N`).
    let active_family_id = i32::from(world.globals.get(9).copied().unwrap_or(0));
    text = local_pass(text, "$FamilyAssets", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let fam_id = i32::from(locals[idx]);
        let assets = families
            .and_then(|f| f.get(&fam_id))
            .map(|info| info.assets)
            .or_else(|| (fam_id != 0 && fam_id == active_family_id).then_some(world.budget.funds));
        match assets {
            Some(assets) => LocalAction::Replace(assets.to_string()),
            None => LocalAction::Keep,
        }
    });

    // Pass 2: `$Family` (`0x44c034`: family name of the stack neighbor record;
    // 1.91 searches plainly for `"$Family"` so any unresolved `$FamilyAssets`
    // prefix is also matched).
    if text.contains("$Family")
        && let Some(rec) = neighbor_rec
    {
        let fam_id = i32::from(rec.data.get(61).copied().unwrap_or(0));
        if let Some(info) = families.and_then(|f| f.get(&fam_id)) {
            text = replace_token_safe(&text, "$Family", &info.name);
        }
    }

    // Pass 3: `$Me` (`0x44c0fc`).
    if text.contains("$Me")
        && let Some(obj) = caller_obj
        && let Some(name) = display_name(obj.guid)
    {
        text = replace_token_safe(&text, "$Me", &name);
    }

    // Pass 4: `$Object` (`0x44c155`).
    if text.contains("$Object")
        && let Some(obj) = stack_obj
    {
        *portrait_guid = Some(obj.guid);
        if let Some(name) = display_name(obj.guid) {
            text = replace_token_safe(&text, "$Object", &name);
        }
    }

    // Pass 5: `$Local:N` (`0x44c1f2`; `$$Local:N` naturally preserves the leading `$`).
    text = local_pass(text, "$Local", |n, _| {
        in_locals(n, locals.len()).map_or(LocalAction::Keep, |idx| {
            LocalAction::Replace(locals[idx].to_string())
        })
    });

    // Pass 6: `$Attrib:N` (`0x44c280`).
    if let Some(obj) = stack_obj {
        text = local_pass(text, "$Attrib", |n, _| {
            usize::try_from(n)
                .ok()
                .and_then(|idx| obj.attributes.get(idx))
                .map_or(LocalAction::Keep, |val| {
                    LocalAction::Replace(val.to_string())
                })
        });
    }

    // Pass 7: `$NameAttrib:N` (`0x44c330`).
    if let Some(obj) = stack_obj {
        text = local_pass(text, "$NameAttrib", |n, _| {
            let Some(name) = usize::try_from(n)
                .ok()
                .and_then(|idx| obj.attributes.get(idx))
                .and_then(|&attr_val| u16::try_from(attr_val).ok())
                .filter(|&oid| oid > 0)
                .and_then(|oid| world.objects.get(&oid))
                .and_then(|target| display_name(target.guid))
            else {
                return LocalAction::Keep;
            };
            LocalAction::Replace(name)
        });
    }

    // Pass 8: `$NameLocal:N` (`0x44c3ff`).
    text = local_pass(text, "$NameLocal", |n, _| {
        let Some(name) = in_locals(n, locals.len())
            .and_then(|idx| u16::try_from(locals[idx]).ok())
            .filter(|&oid| oid > 0)
            .and_then(|oid| world.objects.get(&oid))
            .and_then(|target| display_name(target.guid))
        else {
            return LocalAction::Keep;
        };
        LocalAction::Replace(name)
    });

    // Pass 9: `$TokenNameLocal:N` (`0x44c490..0x44c590`): caller person's
    // inventory item at index `locals[N]` resolves its catalog display name.
    text = local_pass(text, "$TokenNameLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let Some(person) = caller_obj.and_then(|o| o.person.as_ref()) else {
            return LocalAction::Keep;
        };
        let neighbor_id = person.data.get(31).copied().unwrap_or(0);
        let Some(inventory) = world
            .neighbors
            .inventories
            .iter()
            .find(|inv| inv.neighbor == neighbor_id)
        else {
            return LocalAction::Keep;
        };
        let guid = usize::try_from(locals[idx])
            .ok()
            .and_then(|slot| inventory.items.get(slot))
            .map_or(0, |item| item.guid);
        if catalog.object(guid).is_none() && !world.characters.made.contains_key(&guid) {
            return LocalAction::Keep;
        }
        match display_name(guid) {
            Some(name) => LocalAction::Replace(name),
            None => LocalAction::Keep,
        }
    });

    // Pass 10: `$NeighborLocal:N` (`0x44c590..0x44c65a` -> `0x4e9c46`). Does
    // NOT write `portrait_guid` (`[ebp+0x14]`), terminates the pass (`0x44c616`)
    // when a resolved neighbor's type is not in the person-type table, and
    // joins the person's catalog name with their family surname (`0x4ea662`
    // word 61 -> `0x425d69` -> `" " + family.name` at `0x4e9cd0..0x4e9d40`).
    text = local_pass(text, "$NeighborLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let Some(rec) = world.neighbors.get(locals[idx]) else {
            return LocalAction::Keep;
        };
        if !is_listed_person(rec.guid, world, catalog) {
            return LocalAction::Stop;
        }
        let Some(mut full_name) = display_name(rec.guid) else {
            return LocalAction::Keep;
        };
        let fam_id = i32::from(
            crate::household::person_data_for_guid(world, rec.guid)
                .and_then(|d| d.get(61).copied())
                .unwrap_or(0),
        );
        if let Some(fam) = families.and_then(|f| f.get(&fam_id)) {
            full_name.push(' ');
            full_name.push_str(&fam.name);
        }
        LocalAction::Replace(full_name)
    });

    // Pass 11: `$Neighbor` (`0x44c65f`). Runs after `$Object` and
    // `$NeighborLocal`, so it overwrites `portrait_guid` and matches any
    // `$NeighborLocal` prefix left unresolved by Pass 10.
    if text.contains("$Neighbor")
        && let Some(rec) = neighbor_rec
    {
        *portrait_guid = Some(rec.guid);
        if let Some(name) = display_name(rec.guid) {
            text = replace_token_safe(&text, "$Neighbor", &name);
        }
    }

    // Pass 12: `$CatalogLocal:N` (`0x44c6ea..0x44c795`): catalog description
    // (`0x4573de`, `CTSS` slot 2 / `CATS` first C-string), writing `""` as-is.
    text = local_pass(text, "$CatalogLocal", |n, _| {
        let Some(target) = in_locals(n, locals.len())
            .and_then(|idx| u16::try_from(locals[idx]).ok())
            .filter(|&oid| oid > 0)
            .and_then(|oid| world.objects.get(&oid))
        else {
            return LocalAction::Keep;
        };
        LocalAction::Replace(catalog_description(target.guid, world, index, catalog))
    });

    // Pass 13: `$FameTitleLocal:N` (`0x44c797..0x44c85c`): `0x405241` maps
    // `0..=10` to `fame.iff STR# 1[1..=11]` and anything else to `""`,
    // unconditionally replacing the token whenever `N` is in locals range.
    text = local_pass(text, "$FameTitleLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let title = fame.map_or("", |f| f.dialog_title(locals[idx]));
        LocalAction::Replace(title.to_owned())
    });

    // Lazily load `work.iff` careers only if a `$Grade` or `$Job*` token is present
    // and the caller did not supply a cached `&Careers`.
    let needs_careers = text.contains("$Grade")
        || text.contains("$JobOffer")
        || text.contains("$JobDesc")
        || text.contains("$Job");
    let loaded_careers = if needs_careers && careers.is_none() {
        Careers::load(index).ok()
    } else {
        None
    };
    let careers_ref = careers.or(loaded_careers.as_ref());

    // Pass 14: `$Grade:N` (`0x44c861..0x44c8c4`): validates `0 <= N < locals.len()`,
    // passes `N` directly to `0x4034ce` (`Careers::grade`), and unconditionally
    // replaces the token (including `""` when past table end or table missing).
    text = local_pass(text, "$Grade", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let grade = careers_ref.map_or("", |c| c.grade(idx as i16));
        LocalAction::Replace(grade.to_owned())
    });

    // Pass 15: `$TimeLocal:N` (`0x44c8c4..0x44c965`).
    text = local_pass(text, "$TimeLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        if (0..24).contains(&locals[idx]) {
            LocalAction::Replace(format_hour(locals[idx]))
        } else {
            LocalAction::Keep
        }
    });

    // Passes 16..18: `$JobOffer`, `$JobDesc`, `$Job` (`0x44c966..0x44cadf`).
    if let Some(c) = careers_ref
        && let Some(person) = caller_obj.and_then(|o| o.person.as_ref())
    {
        let default_career = person.data.get(56).copied().unwrap_or(0);
        let default_level = i32::from(person.data.get(57).copied().unwrap_or(0));
        let female = (person.data.get(65).copied().unwrap_or(0) & 1) != 0;
        let mut stored_level: Option<i32> = None;
        for token in ["$JobOffer", "$JobDesc", "$Job"] {
            text = local_pass(text, token, |n1, n2| {
                // 0x44c9c4..0x44ca23: if both suffixes are present and both are
                // valid local indices, use `(locals[n1], locals[n2])`; if both
                // are present but not both in range, career is `0` and level
                // reuses the last stored level; if either suffix is absent (`-1`),
                // use the caller person's career and level.
                let (career_id, level) = if n1 != -1 && n2 != -1 {
                    if let (Some(i1), Some(i2)) =
                        (in_locals(n1, locals.len()), in_locals(n2, locals.len()))
                    {
                        (locals[i1], Some(i32::from(locals[i2])))
                    } else {
                        (0, stored_level)
                    }
                } else {
                    (default_career, Some(default_level))
                };
                if level.is_some() {
                    stored_level = level;
                }
                let replacement = level.and_then(|lvl| match token {
                    "$JobOffer" => c.dialog_offer(career_id, lvl, female),
                    "$JobDesc" => c.dialog_description(career_id, lvl),
                    _ => c.dialog_title(career_id, lvl, female),
                });
                match replacement {
                    Some(rep) => LocalAction::Replace(rep.to_owned()),
                    None => LocalAction::Keep,
                }
            });
        }
    }

    text
}

/// Formats one ordinary dialog string through the Complete Collection 1.91
/// `0x44bf1a` pass order without mutating `world`.
pub fn format_text(
    input: &str,
    caller: u16,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    ctx: &DialogContext<'_>,
) -> String {
    let mut ignored = None;
    format_dialog_text(
        input,
        caller,
        world,
        index,
        catalog,
        ctx.faces,
        ctx.character_names,
        ctx.careers,
        ctx.fame,
        ctx.families,
        &mut ignored,
    )
}

/// Loads `STR# 301` in 1.91 US English loader order (`0x47028b`, `0x46ffcc`),
/// falling back to legacy `\0CST 301` (`^...^`-delimited strings at
/// `0x4702c7`, `0x470178..0x470209`) when `STR# 301` is absent.
fn load_dialog_strings(iff: &Iff) -> Result<Option<Vec<String>>> {
    if let Some(chunk) = iff.get(b"STR#", STRINGS) {
        let table = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk))
            .map_err(Error::Format)?;
        return Ok(Some(loaded_us_english(&table.entries)));
    }
    if let Some(chunk) = iff.get(b"\0CST", STRINGS) {
        let data = iff.data(chunk);
        let mut entries = Vec::new();
        let mut start: Option<usize> = None;
        for (i, &b) in data.iter().enumerate() {
            if b == b'^' {
                if let Some(s) = start.take() {
                    let raw = &data[s..i];
                    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                    entries.push(sims_formats::strings::decode(&raw[..end], US_ENGLISH));
                } else {
                    start = Some(i + 1);
                }
            }
        }
        return Ok(Some(entries));
    }
    Ok(None)
}

impl Message {
    /// Builds a modal notice dialog with one button (for UI/host dialogs
    /// outside the simulation, with `caller == 0`).
    pub fn notice(
        title: impl Into<String>,
        text: impl Into<String>,
        ok: impl Into<String>,
    ) -> Self {
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons: vec![ok.into()],
            icon: None,
            entry: None,
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal confirmation dialog with two or three buttons (e.g.
    /// Yes/No or Yes/No/Cancel, as `cTSWinGenDlg` creates at `0x4f290d`,
    /// `0x4f1a11`, and `0x4f25b4`).
    pub fn confirm(
        title: impl Into<String>,
        text: impl Into<String>,
        buttons: Vec<String>,
    ) -> Self {
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons,
            icon: None,
            entry: None,
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal text-input dialog (`cTSWinTextEdit2` at `0x523820..0x5238f3`).
    pub fn prompt(
        title: impl Into<String>,
        text: impl Into<String>,
        initial: impl Into<String>,
        buttons: Vec<String>,
    ) -> Self {
        let mut initial = initial.into();
        if initial.chars().count() > ENTRY_MOST {
            initial = initial.chars().take(ENTRY_MOST).collect();
        }
        Self {
            caller: 0,
            title: title.into(),
            text: text.into(),
            buttons,
            icon: None,
            entry: Some(initial),
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds the edit-mode Save Card dialog (`cWinEditLotInfo`,
    /// `0x50d68a..0x50de10`, `PopupInfoTiles.bmp` 3008 + `SAVE_CARD` 4994)
    /// with editable Lot Name (max 49 chars), multiline Lot Description (max
    /// 254 chars), and optional confirmation prompt (`STR# 153[5]` at
    /// `0x50dcc8..0x50dcec` on 3-button cards).
    pub fn save_card(
        lot_name: impl Into<String>,
        lot_description: impl Into<String>,
        prompt: Option<String>,
        buttons: Vec<String>,
        card_art: Option<Image>,
    ) -> Self {
        let mut name = lot_name.into();
        if name.chars().count() > SAVE_CARD_NAME_MOST {
            name = name.chars().take(SAVE_CARD_NAME_MOST).collect();
        }
        let mut desc = lot_description.into();
        if desc.chars().count() > SAVE_CARD_DESC_MOST {
            desc = desc.chars().take(SAVE_CARD_DESC_MOST).collect();
        }
        Self {
            caller: 0,
            title: String::new(),
            text: prompt.unwrap_or_default(),
            buttons,
            icon: card_art,
            entry: Some(name),
            secondary_entry: Some(desc),
            frame: FrameStyle::Popup,
            save_card: true,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    /// Builds a modal radio dialog (`cWinRadioDialogBox`, made by
    /// `cSimsApp` slot `0x3c` at `0x4f6a71`): `text` over one radio row per
    /// entry of `choices`, then `ok` and `cancel`. Answering with the first
    /// button gives the checked row; the second gives none (`0x5278b0`).
    /// It lays out as the generic confirmation does (the same text calls
    /// as `0x5e542f`), framed by slot 5 ([`BACKGROUND`], `0x52700e`).
    pub fn radio(
        title: impl Into<String>,
        text: impl Into<String>,
        choices: Vec<String>,
        ok: impl Into<String>,
        cancel: impl Into<String>,
    ) -> Self {
        Self {
            choices,
            ..Self::confirm(title, text, vec![ok.into(), cancel.into()])
                .with_frame(FrameStyle::Generic)
        }
    }

    /// Attaches an icon or 45×45 portrait to this dialog.
    pub fn with_icon(mut self, icon: Option<Image>) -> Self {
        self.icon = icon;
        self
    }

    /// Selects the 9-slice frame style (`PopupInfoTiles.bmp` 3008 or
    /// `GenDlg.bmp` 22) for this dialog.
    pub fn with_frame(mut self, frame: FrameStyle) -> Self {
        self.frame = frame;
        self
    }

    /// Reads what `dialog` shows, running `0x44bf1a` string formatting,
    /// caller display-name title fallback (`0x457d3b`), and icon modes
    /// `0, 1, 2, 3, 4` (`0x436279..0x4363b5`). Returns `None` when the caller,
    /// its code owner, or its file is gone, or the dialog is a special panel.
    pub fn read(
        world: &World,
        index: &Index,
        catalog: &Catalog,
        labels: &Labels,
        dialog: &Dialog,
    ) -> Result<Option<Self>> {
        Self::read_with_context(
            world,
            index,
            catalog,
            labels,
            dialog,
            &mut DialogContext::default(),
        )
    }

    /// Like [`Message::read`], using cached HUD faces, thumbnails, art,
    /// careers, and fame tables when available.
    pub fn read_with_context(
        world: &World,
        index: &Index,
        catalog: &Catalog,
        labels: &Labels,
        dialog: &Dialog,
        ctx: &mut DialogContext<'_>,
    ) -> Result<Option<Self>> {
        let Some(caller_obj) = world.objects.get(&dialog.caller) else {
            return Ok(None);
        };
        let Some(owner) = caller_obj
            .stack
            .last()
            .and_then(|f| u16::try_from(f.code_owner_type).ok())
            .and_then(|t| world.types.get(&t))
            .map(|&guid| world.characters.definition(guid))
            .and_then(|guid| catalog.object(guid))
            .and_then(|o| index.resources.get(o.resource))
        else {
            return Ok(None);
        };
        let iff = Iff::parse(owner.read().map_err(Error::Content)?).map_err(Error::Format)?;
        let Some(mut msg) = Self::from_file(&iff, labels, dialog.caller, &dialog.operands)? else {
            return Ok(None);
        };
        msg.presentation = Presentation::capture(dialog, world);

        // 0x457d3b: when operand 6 is 0 (or yields an empty title), fall back
        // to the caller object's localized catalog display name (`CTSS[0]`).
        if msg.title.is_empty()
            && let Some(caller_name) = catalog_display_name(
                caller_obj.guid,
                world,
                index,
                catalog,
                ctx.faces,
                ctx.character_names,
            )
        {
            msg.title = caller_name;
        }

        // 0x436219..0x436265: format buttons, title, and body through `0x44bf1a`,
        // tracking `[ebp+0x14]` portrait GUID written by `$Object` / `$Neighbor`.
        let mut portrait_guid = None;
        for btn in &mut msg.buttons {
            *btn = format_dialog_text(
                btn,
                dialog.caller,
                world,
                index,
                catalog,
                ctx.faces,
                ctx.character_names,
                ctx.careers,
                ctx.fame,
                ctx.families,
                &mut portrait_guid,
            );
        }
        msg.title = format_dialog_text(
            &msg.title,
            dialog.caller,
            world,
            index,
            catalog,
            ctx.faces,
            ctx.character_names,
            ctx.careers,
            ctx.fame,
            ctx.families,
            &mut portrait_guid,
        );
        msg.text = format_dialog_text(
            &msg.text,
            dialog.caller,
            world,
            index,
            catalog,
            ctx.faces,
            ctx.character_names,
            ctx.careers,
            ctx.fame,
            ctx.families,
            &mut portrait_guid,
        );

        // 0x436279..0x4363b5: exact native icon-mode dispatch alongside mode 3:
        // - mode 0: portrait GUID written by `$Object`/`$Neighbor`, else the
        //   stack object's master definition GUID (`0x436308..0x43634d`), else None.
        // - mode 1: None (`0x436279`).
        // - mode 2: `world.neighbors.get(stack_object)` directly (`0x4362f4`),
        //   never checking `world.objects` first, else None.
        // - mode 3: custom `BMP_` (`1000 + operands[1]`, loaded in `from_file`).
        // - mode 4: formats `operands[1]` text (`0x436297..0x4362c0`, discarding
        //   portrait out-param) and reads it as a named icon
        //   (`0x436536..0x436933`, [`named_icon`]).
        let icon_mode = (dialog.operands[7] >> 1) & 7;
        let stack_object = caller_obj.stack.last().map_or(0, |f| f.stack_object);
        let stack_obj_guid = u16::try_from(stack_object)
            .ok()
            .and_then(|id| world.objects.get(&id))
            .map(|o| o.guid);
        let stack_neighbor_guid = world.neighbors.get(stack_object).map(|n| n.guid);
        if msg.icon.is_none() {
            match icon_mode {
                0 => {
                    let target = portrait_guid.or_else(|| {
                        stack_obj_guid.and_then(|g| master_guid_opt(g, world, index, catalog))
                    });
                    msg.icon = target.and_then(|g| {
                        resolve_guid_icon(
                            g,
                            world,
                            index,
                            catalog,
                            ctx.faces,
                            ctx.thumbnails.as_deref_mut(),
                            ctx.art,
                        )
                    });
                }
                2 => {
                    msg.icon = stack_neighbor_guid
                        .and_then(|g| resolve_person_portrait(g, world, index, catalog, ctx.faces));
                }
                4 => {
                    if let Ok(Some(entries)) = load_dialog_strings(&iff)
                        && let Some(op1_str) = usize::from(dialog.operands[1])
                            .checked_sub(1)
                            .and_then(|i| entries.get(i))
                            .filter(|s| !s.is_empty())
                    {
                        let mut ignored = None;
                        let named = format_dialog_text(
                            op1_str,
                            dialog.caller,
                            world,
                            index,
                            catalog,
                            ctx.faces,
                            ctx.character_names,
                            ctx.careers,
                            ctx.fame,
                            ctx.families,
                            &mut ignored,
                        );
                        msg.icon = named_icon(&named).and_then(|named| {
                            resolve_named_icon(
                                named,
                                caller_obj.guid,
                                world,
                                index,
                                catalog,
                                &mut *ctx,
                            )
                        });
                    }
                }
                _ => {}
            }
        }

        Ok(Some(msg))
    }

    /// Reads what a Dialog instruction with `operands` shows, from the
    /// code owner's file `iff`.
    ///
    /// The operands, as the old prototype read them
    /// (legacy/crates/sims-vm/src/dialog.rs, `describe_using`): 0 the
    /// third button's string, 1 the icon, 2 the message, 3 the first
    /// button's, 4 the second's, 5 the kind, 6 the title, 7 flags (bits 1
    /// to 3 the icon mode). String numbers count from 1; 0 or an empty
    /// string takes the default.
    pub fn from_file(
        iff: &Iff,
        labels: &Labels,
        caller: u16,
        operands: &[u8; 8],
    ) -> Result<Option<Self>> {
        let entries = load_dialog_strings(iff)?;
        let entry = |n: u8| {
            usize::from(n)
                .checked_sub(1)
                .and_then(|i| entries.as_ref()?.get(i).map(String::as_str))
                .filter(|s| !s.is_empty())
        };
        let text = |n: u8, default: &str| entry(n).unwrap_or(default).to_owned();
        // From the original's button setup (0x43601c), as the old
        // prototype read it (legacy/crates/sims-vm/src/dialog/presentation.rs).
        let kind = operands[5] & 0x7f;
        let buttons = match kind {
            // Kind 3 asks for text: the first button and an entry field
            // under the text (0x436a52).
            0 | 3 | 4 => vec![text(operands[3], labels.get(1))],
            1 => vec![
                text(operands[3], labels.get(3)),
                text(operands[4], labels.get(4)),
            ],
            2 => vec![
                text(operands[3], labels.get(3)),
                text(operands[4], labels.get(4)),
                text(operands[0], labels.get(2)),
            ],
            _ => return Ok(None),
        };
        let icon = if (operands[7] >> 1) & 7 == 3 {
            match iff.get(b"BMP_", ICONS + u16::from(operands[1])) {
                Some(chunk) => {
                    let mut image = bitmap::bmp(iff.data(chunk)).map_err(Error::Format)?;
                    image.key(KEY);
                    Some(image)
                }
                None => None,
            }
        } else {
            None
        };
        Ok(Some(Self {
            caller,
            // The original falls back to the caller's catalog name
            // (the old prototype's `display_name`); not done here.
            title: text(operands[6], ""),
            text: text(operands[2], MISSING),
            buttons,
            icon,
            entry: (kind == 3).then(|| ENTRY_START.to_owned()),
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::from_operands(operands),
        }))
    }
}

/// The fonts: the title in `variablesans_14`, the rest in `_12`.
const TITLE_FONT: u8 = 14;
const BODY_FONT: u8 = 12;
/// How far in from the frame's edge the parts are laid out: a third of
/// the frame's art (0x524a31) and 9 more (0x524257). The frame's art is
/// not identified; 12 gives the 21 pixels measured.
const INSET: i32 = 12;
const PAD: i32 = 9;
/// Space between the title, the text and the buttons, and beside the
/// icon (0x524257).
const GAP: i32 = 18;
/// A button is at least 100 wide (0x52373c); its height is the art's.
pub(crate) const BUTTON_SIZE: [i32; 2] = [100, 33];
/// The text is at least 30 wider than each button, together (0x524257).
const BUTTON_ROOM: i32 = 30;
/// The text's least width with neither title nor icon (0x524257).
const PLAIN_WIDTH: i32 = 100;
/// The title's box is its text and 4 more across: inferred from where
/// the measured title sits, since the title is centered by its box.
const TITLE_BOX: i32 = 4;
/// The width search (0x523fe3) aims at a dialog twice as wide as tall
/// (0x523409), is done within 0.05 of it, and halves the gap until it
/// is 20 or less, for at most 10 tries.
const ASPECT: f64 = 2.0;
/// A large dialog's (operand 5 bit 7) aim: 1.2 times as wide as tall
/// (the old prototype's `choose_width`).
const LARGE_ASPECT: f64 = 1.2;
const CLOSE: f64 = 0.05f32 as f64;
const STEP: i32 = 20;
const TRIES: i32 = 10;
/// The dialog's width before it is first laid out (0x524001).
const FIRST_WIDTH: i32 = 300;
/// The widest text tried. The original doubles without end until the
/// dialog is wide enough; a text of many short lines never gets there.
const WIDEST: i32 = 1 << 20;

/// A laid-out dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub caller: u16,
    pub rect: Rect,
    pub icon: Option<[i32; 2]>,
    pub title: [i32; 2],
    /// Each line of the message and where it starts.
    pub lines: Vec<(String, [i32; 2])>,
    /// The buttons, in answer order. A non-modal dialog has one: its
    /// [`DISMISS`] box, which answers with the first button.
    pub buttons: Vec<Rect>,
    /// The entry field of a dialog that asks for text (or Lot Name on a Save Card).
    pub entry: Option<Rect>,
    /// The Lot Description field of an edit-mode Save Card (`0x50dbb2..0x50dc50`).
    pub secondary_entry: Option<Rect>,
    /// A radio dialog's rows: each row's [`RADIO`] box (the only part a
    /// press checks) and where its label starts.
    pub choices: Vec<(Rect, [i32; 2])>,
}

/// The message box at `width` (0x535266): the lines beside the icon,
/// those under it, and its height. `band` is the room the icon takes,
/// across and down, in whole lines; the lines that fit down it go beside
/// the icon, the rest under the band.
struct TextBox {
    beside: Vec<String>,
    below: Vec<String>,
    height: i32,
}

/// Splits `text` into the lines a box `width` wide gives, at most
/// `most` of them, and how many characters they take.
fn split(font: &Font, text: &[char], width: i32, most: usize) -> (Vec<String>, usize) {
    let (mut lines, mut at) = (Vec::new(), 0);
    while at < text.len() && lines.len() < most {
        let n = font.fit(&text[at..], width).clamp(1, text.len() - at);
        lines.push(text[at..at + n].iter().filter(|&&c| c != '\n').collect());
        at += n;
    }
    (lines, at)
}

fn text_box(font: &Font, text: &[char], width: i32, band: [i32; 2]) -> TextBox {
    let line = font.line_height.max(1);
    let fits = usize::try_from(band[1] / line).unwrap_or(0);
    let narrow = width.saturating_sub(band[0]);
    let (all, _) = split(font, text, narrow, fits.saturating_add(1));
    if all.len() <= fits {
        return TextBox {
            beside: all,
            below: Vec::new(),
            height: band[1],
        };
    }
    let (mut beside, used) = split(font, text, narrow, fits);
    let (mut below, _) = split(font, &text[used..], width, usize::MAX);
    let rows = i32::try_from(below.len()).unwrap_or(i32::MAX);
    // One line left over that fits beside the icon is drawn there, on
    // down from the others (0x534fe5).
    if below.len() == 1 && font.width(&text[used..].iter().collect::<String>()) <= narrow {
        beside.append(&mut below);
    }
    TextBox {
        beside,
        below,
        height: band[1].saturating_add(rows.saturating_mul(line)),
    }
}

/// The dialog with its text `width` wide (or the least it may be).
struct Arranged {
    text_width: i32,
    text: TextBox,
    /// The buttons' top, from the dialog's.
    buttons: i32,
    size: [i32; 2],
}

impl Arranged {
    fn ratio(&self) -> f64 {
        f64::from(self.size[0]) / f64::from(self.size[1].max(1))
    }
}

/// Lays `message` out centered in a window of `size`, as the original's
/// message dialog lays itself out (0x523fe3, 0x524257). None without
/// the fonts.
///
/// - The text is at least as wide as the title, the icon and 18
///   between them, or the icon, or 100, and as the buttons with 30 more
///   each. Its width is then searched for a dialog twice as wide as
///   tall: doubled until it is at least that, halved until it is at
///   most that, then the two halved toward each other; the closer of the
///   last two is kept.
/// - The icon is at the top left; the text's lines that fit down the
///   icon's band go beside it, the rest under the band.
/// - The buttons are spread evenly across the text's width, an equal
///   gap before, between and after them, 18 under the text.
///
/// A dialog bigger than the window is narrowed to it, loses lines from
/// its end and keeps to the window's bottom, so its buttons are on
/// screen in any window 100 a button wide and 54 high; how the original
/// handles one is **unverified**.
pub fn layout(size: [i32; 2], message: &Message, art: &Art) -> Option<Layout> {
    let (title_font, body) = (art.font(TITLE_FONT)?, art.font(BODY_FONT)?);
    let size = size.map(|n| n.clamp(0, 32768));
    if message.save_card {
        return Some(layout_save_card(size, message, body));
    }
    if message.frame == FrameStyle::Generic {
        // A radio row's box is one cell of [`RADIO`] (20×20).
        let radio = art.cell(RADIO, 4, 0).map_or([20, 20], |cell| {
            [
                i32::try_from(cell.width).unwrap_or(20),
                i32::try_from(cell.height).unwrap_or(20),
            ]
        });
        return Some(layout_generic(size, message, body, radio));
    }
    // 0x524a31 / 0x5e8f6a: frame inset is (frame_bmp.width / 3, frame_bmp.height / 3):
    // (12, 12) for `PopupInfoTiles.bmp` (3008, 36×36), (10, 10) for `GenDlg.bmp` (22, 30×30).
    let fallback_inset = message.frame.default_inset();
    let (inset_x, inset_y) = art
        .image(message.frame.resource_id())
        .filter(|bmp| bmp.width >= 3 && bmp.height >= 3)
        .map_or((fallback_inset, fallback_inset), |bmp| {
            (
                i32::try_from(bmp.width / 3).unwrap_or(fallback_inset),
                i32::try_from(bmp.height / 3).unwrap_or(fallback_inset),
            )
        });
    // 0x524a6c..0x524ae7: a 45×45 (`0x2d × 0x2d`) portrait icon reserves
    // `SimStub.BMP` (`ICON_STUB` = 4992, 133×103) dimensions.
    let icon = message.icon.as_ref().map(|i| {
        if i.width == 45
            && i.height == 45
            && let Some(stub) = art.image(ICON_STUB)
        {
            return [
                i32::try_from(stub.width).unwrap_or(0).min(1024),
                i32::try_from(stub.height).unwrap_or(0).min(1024),
            ];
        }
        [
            i32::try_from(i.width).unwrap_or(0).min(1024),
            i32::try_from(i.height).unwrap_or(0).min(1024),
        ]
    });
    // Line heights come from the font files: keep them sane so nothing
    // below can overflow.
    let title_line = title_font.line_height.clamp(0, 1024);
    let line = body.line_height.clamp(1, 1024);
    let presentation = message.presentation;
    let aspect = presentation.aspect();
    let title = (!message.title.is_empty() && !presentation.hide_title)
        .then(|| title_font.width(&message.title).clamp(0, 1 << 16) + TITLE_BOX);
    let text: Vec<char> = message.text.chars().collect();
    // A non-modal dialog has no buttons along its bottom: its dismiss box
    // sits in the top right corner.
    let count = if presentation.modal {
        message.buttons.len().min(3)
    } else {
        0
    };
    let buttons = i32::try_from(count).unwrap_or(0);
    let icon_width = icon.map_or(0, |[w, _]| w);
    let least = match title {
        Some(title) => title + icon_width + GAP,
        None if icon_width != 0 => icon_width,
        None => PLAIN_WIDTH,
    }
    .max(buttons * (BUTTON_SIZE[0] + BUTTON_ROOM));
    let top = inset_x + PAD;
    let top_y = inset_y + PAD;
    let text_top = match title {
        Some(_) => top_y + title_line + GAP,
        None => top_y,
    };
    // The icon's band reaches 18 under it, from where the text is first
    // put (0x523fe3), rounded to the nearest whole line, down on a tie
    // (0x5351cc). The text is first put under the title's box as it was
    // made, which is **unverified**; here it is the title's line, and
    // anything from 6 less to 16 more gives the measured dialog.
    let band = icon.map_or([0, 0], |[w, h]| {
        let reach = top + h + GAP - text_top;
        let lines = reach / line;
        let over = reach - lines * line;
        let lines = if over > (lines + 1) * line - reach {
            lines + 1
        } else {
            lines
        };
        [w + GAP, lines * line]
    });
    // The dialog's width as the last pass left it: the title is
    // centered on it (0x5243b5). It is 300 before the first (0x524001).
    let last_width = Cell::new(FIRST_WIDTH);
    let arrange_within = |width: i32, least: i32| {
        let text_width = width.clamp(least, WIDEST);
        let text = text_box(body, &text, text_width, band);
        // An entry field goes 9 under the text, as wide as it and 36 high,
        // and the buttons 18 under where they would have been and its
        // height lower (0x52440d).
        let entry_room = if message.entry.is_some() {
            ENTRY_HEIGHT + GAP
        } else {
            0
        };
        let buttons_top = text_top
            .saturating_add(text.height)
            .saturating_add(GAP + entry_room);
        let bottom = if count > 0 {
            buttons_top.saturating_add(BUTTON_SIZE[1] + PAD)
        } else {
            buttons_top
        };
        let size = [text_width + 2 * top, bottom.saturating_add(inset_y)];
        last_width.set(size[0]);
        Arranged {
            text_width,
            text,
            buttons: buttons_top,
            size,
        }
    };
    let arrange = |width: i32| arrange_within(width, least);

    // The width search (0x523fe3). The text starts with no width.
    let first = arrange(0);
    let start = first.text_width;
    let (mut wide, mut narrow) = (start, start);
    let (mut wide_ratio, mut narrow_ratio) = (first.ratio() as f32, first.ratio() as f32);
    if (first.ratio() - aspect).abs() > CLOSE {
        loop {
            let a = arrange(wide);
            wide_ratio = a.ratio() as f32;
            if a.ratio() >= aspect || a.text_width >= WIDEST {
                break;
            }
            wide = a.text_width.saturating_mul(2).min(WIDEST);
        }
        for tries in 1.. {
            let a = arrange(narrow);
            narrow_ratio = a.ratio() as f32;
            if a.ratio() <= aspect {
                break;
            }
            narrow = a.text_width / 2;
            if tries + 1 >= TRIES {
                break;
            }
        }
        for tries in 1.. {
            if (wide - narrow).abs() <= STEP {
                break;
            }
            let a = arrange((wide + narrow) / 2);
            if a.ratio() >= aspect {
                (wide, wide_ratio) = (a.text_width, a.ratio() as f32);
            } else {
                (narrow, narrow_ratio) = (a.text_width, a.ratio() as f32);
            }
            if tries + 1 >= TRIES {
                break;
            }
        }
    }
    let off = |ratio: f32| (f64::from(ratio) - aspect).abs();
    let mut before = last_width.get();
    let mut a = arrange(if off(wide_ratio) <= off(narrow_ratio) {
        wide
    } else {
        narrow
    });

    // A dialog bigger than the window is narrowed to it, no narrower
    // than its buttons side by side, loses lines from its end, and is
    // then kept to the window's bottom, so that its buttons are on
    // screen in any window 100 a button wide and 54 high. None of it is
    // the original's: how it handles one is **unverified**.
    let room = size[0] - 2 * top;
    if a.size[0] > size[0] || a.size[1] > size[1] {
        a = arrange_within(a.text_width.min(room), buttons * BUTTON_SIZE[0]);
        before = a.size[0];
    }
    let mut height = a.size[1];
    while height > size[1] && a.text.below.len() + a.text.beside.len() > 1 {
        if a.text.below.pop().is_none() {
            break;
        }
        height -= line;
        a.buttons -= line;
    }
    let width = a.size[0];
    // An anchored dialog is flush with the window's top right corner (the
    // old prototype's placement); any other is centered. One taller than
    // the window keeps to its bottom, where a modal dialog's buttons are,
    // or, non-modal, to its top, where its dismiss box is.
    let x = if presentation.anchored {
        size[0] - width
    } else {
        (size[0] - width) / 2
    };
    let y = if presentation.anchored {
        0
    } else {
        (size[1] - height) / 2
    };
    let y = if presentation.modal {
        y.min(size[1] - height)
    } else {
        y.max(0)
    };
    let rect = Rect::new(x, y, width, height);
    let title_x = match (title, icon) {
        (Some(title), Some(_)) => {
            top - PAD + icon_width + GAP + (a.text_width - band[0] - title) / 2
        }
        (title, _) => (before - title.unwrap_or(0)) / 2,
    };
    let beside = a.text.beside.into_iter().enumerate().map(|(n, text)| {
        let y = text_top + line * n as i32;
        (text, [rect.x + top + band[0], rect.y + y])
    });
    let below = a.text.below.into_iter().enumerate().map(|(n, text)| {
        let y = text_top + band[1] + line * n as i32;
        (text, [rect.x + top, rect.y + y])
    });
    let lines = beside.chain(below).collect();
    let gap = (a.text_width - buttons * BUTTON_SIZE[0]) / (buttons + 1);
    let buttons = if presentation.modal {
        (0..buttons)
            .map(|n| {
                Rect::new(
                    rect.x + top + gap * (n + 1) + BUTTON_SIZE[0] * n,
                    rect.y + a.buttons,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                )
            })
            .collect()
    } else if message.buttons.is_empty() {
        Vec::new()
    } else {
        vec![dismiss_rect(rect)]
    };
    Some(Layout {
        caller: message.caller,
        rect,
        icon: icon.map(|_| [rect.x + top, rect.y + top_y]),
        entry: message.entry.as_ref().map(|_| {
            Rect::new(
                rect.x + top,
                rect.y + a.buttons - GAP - ENTRY_HEIGHT - GAP + PAD,
                a.text_width,
                ENTRY_HEIGHT,
            )
        }),
        secondary_entry: None,
        title: [rect.x + title_x, rect.y + top_y],
        lines,
        buttons,
        choices: Vec::new(),
    })
}

/// Where a non-modal dialog at `rect` has its [`DISMISS`] box: 5 in
/// from its top right corner.
pub fn dismiss_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.x + rect.width - DISMISS_SIZE[0] - DISMISS_MARGIN,
        rect.y + DISMISS_MARGIN,
        DISMISS_SIZE[0],
        DISMISS_SIZE[1],
    )
}

/// Lays out the edit-mode Save Card (`cWinEditLotInfo`, `0x50d8c5..0x50de10`,
/// `PopupInfoTiles.bmp` 3008 + `SAVE_CARD` 4994 + Lot Name & multiline Lot
/// Description `cTSWinTextEdit2` fields + centered 3-button confirmation prompt
/// at `0x50dfb2..0x50e056`).
fn layout_save_card(size: [i32; 2], message: &Message, font: &Font) -> Layout {
    let [card_w, card_h] = message.icon.as_ref().map_or([280, 180], |img| {
        [
            i32::try_from(img.width).unwrap_or(280).clamp(120, 1024),
            i32::try_from(img.height).unwrap_or(180).clamp(100, 1024),
        ]
    });
    let line_h = font.line_height.clamp(1, 1024);
    let has_prompt = !message.text.is_empty();
    let prompt_w = if has_prompt {
        font.width(&message.text).clamp(0, 1 << 16)
    } else {
        0
    };
    // `0x50d8d9..0x50d9e5`: expand card rect by 16 px on each side, then add
    // button height + 16 px below (3-button prompt paints above the buttons
    // within this frame at `0x50dfef..0x50e056`).
    let width = (card_w + 32)
        .max(3 * BUTTON_SIZE[0] + 20)
        .max(prompt_w + 32);
    let height = card_h + 32 + BUTTON_SIZE[1] + 16;
    let rect = Rect::new(
        ((size[0] - width) / 2).max(0),
        ((size[1] - height) / 2).max(0),
        width,
        height,
    );
    let card_x = rect.x + (width - card_w) / 2;
    let card_y = rect.y + 16;
    // `0x50da8f..0x50dac3`: Lot Name edit box (`left = card_x + 8`,
    // `right = card_x + card_w`, width `card_w - 8`, `y = 25..45`).
    let field_x = card_x + 8;
    let field_w = (card_w - 8).max(40);
    let name_rect = Rect::new(field_x, rect.y + 25, field_w, 20);
    // `0x50dbb2..0x50dc16`: multiline Lot Description edit box below Lot Name
    // (`top = card_y + 38`, `bottom = card_y + card_h - 30`, height `card_h - 68`).
    let desc_top = card_y + 38;
    let desc_h = (card_h - 68).max(36);
    let desc_rect = Rect::new(field_x, desc_top, field_w, desc_h);
    let count = message.buttons.len().min(3);
    let buttons = match count {
        0 => Vec::new(),
        1 => vec![Rect::new(
            rect.x + (width - BUTTON_SIZE[0]) / 2,
            rect.y + height - 16 - BUTTON_SIZE[1],
            BUTTON_SIZE[0],
            BUTTON_SIZE[1],
        )],
        2 => {
            let y = rect.y + height - 5 - BUTTON_SIZE[1];
            vec![
                Rect::new(rect.x + 5, y, BUTTON_SIZE[0], BUTTON_SIZE[1]),
                Rect::new(
                    rect.x + width - 5 - BUTTON_SIZE[0],
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
            ]
        }
        _ => {
            // `0x50dd5d..0x50de0b`: Yes at left (x=5), No centered, Cancel at right.
            let y = rect.y + height - 5 - BUTTON_SIZE[1];
            vec![
                Rect::new(rect.x + 5, y, BUTTON_SIZE[0], BUTTON_SIZE[1]),
                Rect::new(
                    rect.x + (width - BUTTON_SIZE[0]) / 2,
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
                Rect::new(
                    rect.x + width - 5 - BUTTON_SIZE[0],
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
            ]
        }
    };
    // `0x50dfb2..0x50e056`: centered confirmation prompt 9 px above the buttons.
    let lines = if has_prompt {
        let btn_top = buttons
            .first()
            .map_or(rect.y + height - 16 - BUTTON_SIZE[1], |b| b.y);
        let px = rect.x + (width - prompt_w) / 2;
        let py = btn_top - line_h - 9;
        vec![(message.text.clone(), [px, py])]
    } else {
        Vec::new()
    };
    Layout {
        caller: message.caller,
        rect,
        icon: message.icon.as_ref().map(|_| [card_x, card_y]),
        title: [rect.x + 16, rect.y + 16],
        lines,
        buttons,
        entry: message.entry.as_ref().map(|_| name_rect),
        secondary_entry: message.secondary_entry.as_ref().map(|_| desc_rect),
        choices: Vec::new(),
    }
}

/// Lays out a native `cTSWinGenDlg` confirmation dialog (`0x5e542f..0x5e589b`,
/// `0x5e5d46..0x5e5eac`, `GenDlg.bmp` 22):
/// - upper-left title at `(16, 16)` in `BODY_FONT` (`variablesans_12`),
/// - horizontally centered body starting at `16 + title_h + 8`,
/// - width `>= 200`, `>= (16 + btn_w) * count + 48` (`396` for 3×100 buttons),
/// - height `btn_h + title_h + body_h + 56` (`135` for 1-line title + 1-line body).
fn layout_generic(size: [i32; 2], message: &Message, font: &Font, radio: [i32; 2]) -> Layout {
    let line = font.line_height.clamp(1, 1024);
    let title_w = if message.title.is_empty() {
        0
    } else {
        font.width(&message.title).clamp(0, 1 << 16)
    };
    let title_h = if message.title.is_empty() { 0 } else { line };
    let mut wrap_w = (200 - 32).max(title_w);
    let chars: Vec<char> = message.text.chars().collect();
    let (mut body_lines, _) = split(font, &chars, wrap_w, usize::MAX);
    // `0x5e5586..0x5e55bb`: if body wrapped past 1 line, grow width by 3/2.
    if body_lines.len() > 1 {
        wrap_w = (wrap_w * 3) / 2;
        body_lines = split(font, &chars, wrap_w, usize::MAX).0;
    }
    // `0x5e55dd..0x5e560c`: if still > 1 line, grow width by 4/3.
    if body_lines.len() > 1 {
        wrap_w = (wrap_w * 4) / 3;
        body_lines = split(font, &chars, wrap_w, usize::MAX).0;
    }
    let body_w = body_lines.iter().map(|l| font.width(l)).max().unwrap_or(0);
    let count = message.buttons.len().min(3);
    let count_i = i32::try_from(count).unwrap_or(0);
    let btn_w = message
        .buttons
        .iter()
        .take(count)
        .map(|label| font.width(label) + 24)
        .fold(BUTTON_SIZE[0], i32::max);
    let btn_row_w = if count_i > 0 {
        (16 + btn_w) * count_i + 32 + 16
    } else {
        200
    };
    let mut width = 200.max(btn_row_w).max(title_w + 32).max(body_w + 32);
    if size[0] > 0 && width > size[0] {
        width = size[0].max(count_i * BUTTON_SIZE[0]);
        let inner = (width - 32).max(40);
        body_lines = split(font, &chars, inner, usize::MAX).0;
    }
    let body_h = line * i32::try_from(body_lines.len()).unwrap_or(0);
    // `0x5e579d`: height = btn_h + title_h + body_h + 0x38 (56). A radio
    // dialog adds a row as tall as its box or its label, and 8, for each
    // choice, and 8 more (`0x52747a..0x527505`: 0x40 in place of 0x38).
    let rows = i32::try_from(message.choices.len()).unwrap_or(0);
    let row_h = radio[1].max(line);
    let height = if rows > 0 {
        BUTTON_SIZE[1] + title_h + body_h + 64 + rows * (row_h + 8)
    } else {
        BUTTON_SIZE[1] + title_h + body_h + 56
    };
    let rect = Rect::new(
        (size[0] - width) / 2,
        ((size[1] - height) / 2).min(size[1] - height),
        width,
        height,
    );
    let body_y0 = rect.y + if title_h > 0 { 16 + title_h + 8 } else { 16 };
    let inner_w = (width - 32).max(0);
    let lines = body_lines
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let lw = font.width(&text);
            let lx = rect.x + 16 + (inner_w - lw) / 2;
            let ly = body_y0 + line * i32::try_from(i).unwrap_or(0);
            (text, [lx, ly])
        })
        .collect();
    let gap = if count_i > 0 {
        ((width - 32 - count_i * btn_w) / (count_i + 1)).max(16)
    } else {
        16
    };
    // `0x5279dc`: the rows sit right above the buttons, 32 up from the
    // bottom, one row height apart (without the 8 the height allows), and
    // each box and its label, 8 apart, are centered together across the
    // dialog by the widest label. The labels do not widen the dialog.
    let label_w = message
        .choices
        .iter()
        .map(|label| font.width(label))
        .max()
        .unwrap_or(0);
    let row_x = rect.x + (width - radio[0] - label_w - 8) / 2;
    let choices = (0..rows)
        .map(|i| {
            let y = rect.y + height - 32 - BUTTON_SIZE[1] - (rows - i) * row_h;
            (
                Rect::new(row_x, y, radio[0], radio[1]),
                [row_x + radio[0] + 8, y],
            )
        })
        .collect();
    let btn_y = rect.y + height - 16 - BUTTON_SIZE[1];
    let buttons = (0..count_i)
        .map(|i| {
            Rect::new(
                rect.x + 16 + gap * (i + 1) + btn_w * i,
                btn_y,
                btn_w,
                BUTTON_SIZE[1],
            )
        })
        .collect();
    Layout {
        caller: message.caller,
        rect,
        icon: None,
        title: [rect.x + 16, rect.y + 16],
        lines,
        buttons,
        entry: None,
        secondary_entry: None,
        choices,
    }
}

/// Fallback frame colors used only when [`BACKGROUND`] (`PopupInfoTiles.bmp`,
/// 3008) is absent from `Art` (such as synthetic unit tests).
const FILL: [u8; 3] = rgb565(0x000a);
const TOP: [u16; 7] = [0x6b75, 0x7395, 0x7bf6, 0x73b5, 0x39d0, 0x108c, 0x002a];
const LEFT: [u16; 7] = [0x086a, 0x084a, 0x086a, 0x108b, 0x18cc, 0x108b, 0x002a];
const RIGHT: [u16; 7] = [0x0005, 0x0005, 0x0005, 0x0006, 0x0006, 0x0008, 0x0009];
const BOTTOM: [u16; 7] = [0x0004, 0x0004, 0x0004, 0x0005, 0x0005, 0x0008, 0x0009];

/// Fallback frame color at `x`, `y` inside a `width` by `height` frame.
fn frame_color(x: i32, y: i32, width: i32, height: i32) -> [u8; 3] {
    let edges = [
        (y, &TOP),
        (x, &LEFT),
        (width - 1 - x, &RIGHT),
        (height - 1 - y, &BOTTOM),
    ];
    edges
        .iter()
        .filter(|(d, _)| *d < 7)
        .min_by_key(|(d, _)| *d)
        .map_or(FILL, |(d, edge)| rgb565(edge[*d as usize]))
}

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
    drag_origin: Option<[i32; 2]>,
    /// Whether the blinking caret is currently on its visible half-period
    /// (`[esi + 0x15c]`, toggled every [`CARET_BLINK_US`] = 500 ms at `0x5f203e`).
    pub caret_visible: bool,
    /// Timestamp (`clock_us`) when `caret_visible` last toggled.
    blink_since: Option<u64>,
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
    overwrite: [bool; 2],
    primary_multiline_limit: Option<usize>,
    /// The font size the fields wrap and hit-test in.
    entry_font: u8,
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
const SAVE_CARD_DESC_FONT: u8 = 10;
const SAVE_CARD_DESC_FILL: [u8; 3] = [0, 0, 0];
const SAVE_CARD_DESC_INK: [u8; 3] = [255, 255, 255];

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

fn char_byte_index(text: &str, char_pos: usize) -> usize {
    text.char_indices()
        .nth(char_pos)
        .map_or(text.len(), |(idx, _)| idx)
}

/// Where a word move from `caret` ends in `chars` (`0x5f3188`): `dir < 0`
/// for left, `dir > 0` for right. The original walks bytes of its
/// NUL-ended buffer; here a position at `chars.len()` reads as that NUL.
fn word_target(chars: &[char], caret: usize, dir: i32) -> usize {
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

/// Draws a 3×3 tiled 9-slice bitmap (`PopupInfoTiles.bmp` 3008, `GenDlg.bmp`
/// 22, or `HotspotPopupTiler.TGA` 5107) across `rect`, matching
/// `cTSWinMsgBox::OnDraw` (`0x524603..0x524645`) and `cTSWinGenDlg::OnDraw`
/// (`0x5e5a33..0x5e5a77`).
pub fn draw_nine_slice(frame: &mut Frame, sheet: &Image, rect: Rect) {
    draw_nine_slice_alpha(frame, sheet, rect, 255);
}

/// Like [`draw_nine_slice`], modulating every pixel's alpha (including all four
/// corners, edges, and tiled interior) by `alpha` (`0..=255`) through
/// [`Frame::blend`]'s native 5-bit blend table (`0x6e5eac`, matching
/// `cTSWinFade` at `0x5e8c93..0x5e8e10`).
pub fn draw_nine_slice_alpha(frame: &mut Frame, sheet: &Image, rect: Rect, alpha: u8) {
    if alpha <= 7 {
        return;
    }
    let tw = i32::try_from(sheet.width / 3).unwrap_or(0);
    let th = i32::try_from(sheet.height / 3).unwrap_or(0);
    if tw <= 0 || th <= 0 || rect.width <= 0 || rect.height <= 0 {
        return;
    }
    let draw_part = |frame: &mut Frame, src: Rect, at: [i32; 2]| {
        if alpha >= 248 {
            frame.draw(sheet, src, at);
            return;
        }
        let range = |start: i32, length: i32, size: u32, target: i32, limit: u32| {
            let (start, target) = (i64::from(start), i64::from(target));
            let low = 0.max(-start).max(-target);
            let high = i64::from(length)
                .min(i64::from(size) - start)
                .min(i64::from(limit) - target);
            low..high.max(low)
        };
        let xs = range(src.x, src.width, sheet.width, at[0], frame.width());
        for sy in range(src.y, src.height, sheet.height, at[1], frame.height()) {
            for sx in xs.clone() {
                let (ix, iy) = (i64::from(src.x) + sx, i64::from(src.y) + sy);
                if let Some([r, g, b, pa]) = sheet.pixel(ix as u32, iy as u32) {
                    let eff = ((u16::from(pa) * u16::from(alpha) + 127) / 255) as u8;
                    if eff > 7 {
                        let (dx, dy) = (i64::from(at[0]) + sx, i64::from(at[1]) + sy);
                        frame.blend(dx as i32, dy as i32, [r, g, b], eff);
                    }
                }
            }
        }
    };
    let frame_w = i64::from(frame.width());
    let frame_h = i64::from(frame.height());
    let left_w = tw.min(rect.width);
    let right_w = tw.min(rect.width - left_w);
    let top_h = th.min(rect.height);
    let bottom_h = th.min(rect.height - top_h);

    let x_mid_start = i64::from(rect.x) + i64::from(left_w);
    let x_mid_end = i64::from(rect.x) + i64::from(rect.width) - i64::from(right_w);
    let y_mid_start = i64::from(rect.y) + i64::from(top_h);
    let y_mid_end = i64::from(rect.y) + i64::from(rect.height) - i64::from(bottom_h);

    // 4 corners (preserving per-pixel corner alpha & global alpha modulation).
    draw_part(frame, Rect::new(0, 0, left_w, top_h), [rect.x, rect.y]);
    if right_w > 0 {
        draw_part(
            frame,
            Rect::new(tw * 2 + (tw - right_w), 0, right_w, top_h),
            [rect.x.saturating_add(rect.width - right_w), rect.y],
        );
    }
    if bottom_h > 0 {
        draw_part(
            frame,
            Rect::new(0, th * 2 + (th - bottom_h), left_w, bottom_h),
            [rect.x, rect.y.saturating_add(rect.height - bottom_h)],
        );
        if right_w > 0 {
            draw_part(
                frame,
                Rect::new(
                    tw * 2 + (tw - right_w),
                    th * 2 + (th - bottom_h),
                    right_w,
                    bottom_h,
                ),
                [
                    rect.x.saturating_add(rect.width - right_w),
                    rect.y.saturating_add(rect.height - bottom_h),
                ],
            );
        }
    }

    // Clamp tiled spans to the visible frame so huge/offscreen rects stay bounded.
    let vis_x0 = x_mid_start.max(0);
    let vis_x1 = x_mid_end.min(frame_w);
    let vis_y0 = y_mid_start.max(0);
    let vis_y1 = y_mid_end.min(frame_h);
    let tw64 = i64::from(tw);
    let th64 = i64::from(th);

    // Top and bottom edges.
    if vis_x0 < vis_x1 {
        let mut x = vis_x0;
        while x < vis_x1 {
            let phase = ((x - x_mid_start).rem_euclid(tw64)) as i32;
            let step = (tw - phase).min((vis_x1 - x) as i32);
            draw_part(
                frame,
                Rect::new(tw + phase, 0, step, top_h),
                [x as i32, rect.y],
            );
            if bottom_h > 0 {
                draw_part(
                    frame,
                    Rect::new(tw + phase, th * 2 + (th - bottom_h), step, bottom_h),
                    [x as i32, rect.y.saturating_add(rect.height - bottom_h)],
                );
            }
            x += i64::from(step);
        }
    }

    // Left and right edges.
    if vis_y0 < vis_y1 {
        let mut y = vis_y0;
        while y < vis_y1 {
            let phase = ((y - y_mid_start).rem_euclid(th64)) as i32;
            let step = (th - phase).min((vis_y1 - y) as i32);
            draw_part(
                frame,
                Rect::new(0, th + phase, left_w, step),
                [rect.x, y as i32],
            );
            if right_w > 0 {
                draw_part(
                    frame,
                    Rect::new(tw * 2 + (tw - right_w), th + phase, right_w, step),
                    [rect.x.saturating_add(rect.width - right_w), y as i32],
                );
            }
            y += i64::from(step);
        }
    }

    // Center interior tiles.
    if vis_x0 < vis_x1 && vis_y0 < vis_y1 {
        let mut y = vis_y0;
        while y < vis_y1 {
            let py = ((y - y_mid_start).rem_euclid(th64)) as i32;
            let sy = (th - py).min((vis_y1 - y) as i32);
            let mut x = vis_x0;
            while x < vis_x1 {
                let px = ((x - x_mid_start).rem_euclid(tw64)) as i32;
                let sx = (tw - px).min((vis_x1 - x) as i32);
                draw_part(
                    frame,
                    Rect::new(tw + px, th + py, sx, sy),
                    [x as i32, y as i32],
                );
                x += i64::from(sx);
            }
            y += i64::from(sy);
        }
    }
}

/// Pure-state translucent dialog / overlay fade helper matching `cTSWinFade`
/// (`0x5e8c93..0x5e8e10`, converting normalized opacity `0.0..=1.0` to `0..=255`
/// via `round(t * 255.0)` at `0x5e8ddb..0x5e8e0d`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DialogFadeState {
    start_value: f32,
    target_value: f32,
    start_ms: u32,
    end_ms: u32,
}

impl DialogFadeState {
    pub const fn hidden() -> Self {
        Self {
            start_value: 0.0,
            target_value: 0.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    pub const fn opaque() -> Self {
        Self {
            start_value: 1.0,
            target_value: 1.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Starts a linear opacity ramp to `target` (`0.0..=1.0`) over `duration_ms`.
    pub fn fade_to(&mut self, target: f32, now_ms: u32, duration_ms: u32) {
        let cur = self.progress(now_ms);
        self.start_value = cur;
        self.target_value = if target.is_finite() {
            target.clamp(0.0, 1.0)
        } else if target.is_sign_positive() && target.is_infinite() {
            1.0
        } else {
            0.0
        };
        self.start_ms = now_ms;
        self.end_ms = now_ms.saturating_add(duration_ms);
    }

    pub fn progress(&self, now_ms: u32) -> f32 {
        if now_ms >= self.end_ms || self.end_ms <= self.start_ms {
            return self.target_value.clamp(0.0, 1.0);
        }
        if now_ms <= self.start_ms {
            return self.start_value.clamp(0.0, 1.0);
        }
        let dur = (self.end_ms - self.start_ms) as f64;
        let rem = (self.end_ms - now_ms) as f64;
        let rate = f64::from(self.target_value - self.start_value) / dur;
        (f64::from(self.target_value) - rem * rate).clamp(0.0, 1.0) as f32
    }

    /// Quantized 8-bit alpha `0..=255` matching `0x5e8ddb..0x5e8e0d`.
    pub fn alpha(&self, now_ms: u32) -> u8 {
        ((f64::from(self.progress(now_ms)) * 255.0 + 0.5).trunc() as i32).clamp(0, 255) as u8
    }

    pub fn is_animating(&self, now_ms: u32) -> bool {
        now_ms < self.end_ms && self.end_ms > self.start_ms
    }
}

/// Like [`draw_with_state`], compositing the entire dialog (including its
/// 9-slice corners, border, text, and buttons) at global opacity `alpha`
/// (`0..=255`) via the native 5-bit blend table (`0x6e5eac`).
pub fn draw_with_state_alpha(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
    state: &DialogState,
    alpha: u8,
) {
    if alpha <= 7 || layout.rect.width <= 0 || layout.rect.height <= 0 {
        return;
    }
    if alpha >= 248 {
        draw_with_state(frame, art, message, layout, pointer, state);
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let r = layout.rect;
    let x0 = r.x.clamp(0, fw);
    let y0 = r.y.clamp(0, fh);
    let x1 = r.x.saturating_add(r.width).clamp(x0, fw);
    let y1 = r.y.saturating_add(r.height).clamp(y0, fh);
    let w = (x1 - x0) as u32;
    let h = (y1 - y0) as u32;
    if w == 0 || h == 0 {
        return;
    }
    let mut scratch = Frame::new(w, h, [0, 0, 0]);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if let Some(bg) = frame.pixel(x0 + x, y0 + y) {
                scratch.blend(x, y, bg, 255);
            }
        }
    }
    let dx = -x0;
    let dy = -y0;
    let shifted = Layout {
        caller: layout.caller,
        rect: r.offset(dx, dy),
        icon: layout
            .icon
            .map(|[x, y]| [x.saturating_add(dx), y.saturating_add(dy)]),
        title: [
            layout.title[0].saturating_add(dx),
            layout.title[1].saturating_add(dy),
        ],
        lines: layout
            .lines
            .iter()
            .map(|(s, [x, y])| (s.clone(), [x.saturating_add(dx), y.saturating_add(dy)]))
            .collect(),
        entry: layout.entry.map(|e| e.offset(dx, dy)),
        secondary_entry: layout.secondary_entry.map(|e| e.offset(dx, dy)),
        choices: layout
            .choices
            .iter()
            .map(|(r, [x, y])| {
                (
                    r.offset(dx, dy),
                    [x.saturating_add(dx), y.saturating_add(dy)],
                )
            })
            .collect(),
        buttons: layout.buttons.iter().map(|b| b.offset(dx, dy)).collect(),
    };
    let shifted_ptr = pointer.map(|[x, y]| [x.saturating_add(dx), y.saturating_add(dy)]);
    draw_with_state(&mut scratch, art, message, &shifted, shifted_ptr, state);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let fx = x0 + x;
            let fy = y0 + y;
            if let (Some(rgb), Some(bg)) = (scratch.pixel(x, y), frame.pixel(fx, fy))
                && rgb != bg
            {
                frame.blend(fx, fy, rgb, alpha);
            }
        }
    }
}

/// Draws the dialog. `pointer` is where the pointer is, for the buttons'
/// hover look.
pub fn draw(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
) {
    draw_with_state(
        frame,
        art,
        message,
        layout,
        pointer,
        &DialogState::default(),
    );
}

/// Draws the dialog with full interactive chrome state (9-slice
/// [`BACKGROUND`] frame, `45×45` [`ICON_STUB`] portrait backing, 4-state
/// `WinBtn.bmp` buttons, and focused/blinking `cTSWinTextEdit2` input box).
pub fn draw_with_state(
    frame: &mut Frame,
    art: &Art,
    message: &Message,
    layout: &Layout,
    pointer: Option<[i32; 2]>,
    state: &DialogState,
) {
    let r = layout.rect;
    if let Some(sheet) = art.image(message.frame.resource_id()) {
        draw_nine_slice(frame, sheet, r);
    } else {
        // Fallback when `PopupInfoTiles.bmp` (3008) is not loaded.
        let visible = |start: i32, length: i32, size: u32| {
            let start64 = i64::from(start);
            let low = (-start64).max(0);
            let high = i64::from(length).min(i64::from(size) - start64);
            (low..high.max(low)).map(move |n| n as i32)
        };
        for y in visible(r.y, r.height, frame.height()) {
            for x in visible(r.x, r.width, frame.width()) {
                frame.blend(r.x + x, r.y + y, frame_color(x, y, r.width, r.height), 255);
            }
        }
    }
    if let (Some(icon), Some(at)) = (&message.icon, layout.icon) {
        // 0x524660..0x524782: a 45×45 portrait is centered over `SimStub.BMP` (4992).
        if icon.width == 45
            && icon.height == 45
            && let Some(stub) = art.image(ICON_STUB)
        {
            frame.draw_all(stub, at);
            let dx = (i32::try_from(stub.width).unwrap_or(45) - 45) / 2;
            let dy = (i32::try_from(stub.height).unwrap_or(45) - 45) / 2;
            frame.draw_all(icon, [at[0].saturating_add(dx), at[1].saturating_add(dy)]);
        } else {
            frame.draw_all(icon, at);
        }
    }
    let title_font_size = match message.frame {
        FrameStyle::Generic => BODY_FONT,
        FrameStyle::Popup => TITLE_FONT,
    };
    if !message.title.is_empty()
        && !message.presentation.hide_title
        && let Some(font) = art.font(title_font_size)
    {
        font.draw(frame, &message.title, layout.title, LABEL);
    }
    if let Some(font) = art.font(BODY_FONT) {
        for (text, at) in &layout.lines {
            font.draw(frame, text, *at, LABEL);
        }
    }
    for (idx, ((rect, at), label)) in layout.choices.iter().zip(&message.choices).enumerate() {
        draw_choice(frame, art, *rect, idx == state.choice, pointer);
        if let Some(font) = art.font(BODY_FONT) {
            font.draw(frame, label, *at, LABEL);
        }
    }
    if let Some(font) = art.font(BODY_FONT) {
        let unfocused = DialogState {
            focused: false,
            caret_visible: false,
            selection: None,
            ..DialogState::default()
        };
        if let (Some(field), Some(text)) = (layout.entry, &message.entry) {
            let field_state = if state.active_field == 0 {
                state
            } else {
                &unfocused
            };
            draw_entry(frame, font, field, text, field_state);
        }
        if let (Some(field), Some(text)) = (layout.secondary_entry, &message.secondary_entry) {
            let field_state = if state.active_field == 1 {
                state
            } else {
                &unfocused
            };
            if message.save_card {
                // `0x50db67..0x50dc4a`: font 10, black fill (`0`), white text
                // (`[0x6f2a98]`), and no focus outline (`0x5f44ef(0)` / `0x5f44fc(0)`).
                let desc_font = art.font(SAVE_CARD_DESC_FONT).unwrap_or(font);
                draw_multiline_entry(
                    frame,
                    desc_font,
                    field,
                    text,
                    field_state,
                    [SAVE_CARD_DESC_FILL, SAVE_CARD_DESC_INK],
                    false,
                );
            } else {
                draw_entry(frame, font, field, text, field_state);
            }
        }
    }
    for (idx, (rect, label)) in layout.buttons.iter().zip(&message.buttons).enumerate() {
        let disabled = state.is_disabled(idx);
        let hover = !disabled && pointer.is_some_and(|[x, y]| rect.contains(x, y));
        // 0x5e44b4..0x5e45fc: a held button stays visually pressed only while
        // the pointer remains inside it (clearing when the pointer leaves the
        // window or drags outside the button).
        let pressed = !disabled
            && state.pressed_button == Some(idx)
            && pointer.is_some_and(|[x, y]| rect.contains(x, y));
        // 0x5e3b40..0x5e3c3e & 0x4ff509..0x4ff538:
        // cell 0 normal (LABEL), 1 pressed/selected (cyan), 2 hover (white), 3 disabled (dim).
        let (cell_idx, rgb) = if disabled {
            (3, BUTTON_DISABLED)
        } else if pressed {
            (1, BUTTON_SELECTED)
        } else if hover {
            (2, BUTTON_HOVER)
        } else {
            (0, LABEL)
        };
        if !message.presentation.modal {
            draw_dismiss(frame, art, *rect, cell_idx, rgb);
            continue;
        }
        draw_button(frame, art, *rect, label, cell_idx, rgb);
    }
}

/// Draws a `WinBtn` button (`BUTTON`) at `rect` in state `cell` (0 normal,
/// 1 pressed or selected, 2 hover, 3 disabled) with `label` centred on it in
/// `rgb` (0x5e3b40..0x5e3c3e).
pub(crate) fn draw_button(
    frame: &mut Frame,
    art: &Art,
    rect: Rect,
    label: &str,
    cell: u32,
    rgb: [u8; 3],
) {
    if let Some(cell) = art.cell(BUTTON, 4, cell) {
        let w = i32::try_from(cell.width).unwrap_or(0);
        let h = i32::try_from(cell.height).unwrap_or(0);
        // Measured: each half of the cell goes to its end of the
        // button as it is, and the column in the middle fills the gap.
        let end = (w / 2).min(rect.width / 2);
        let right = rect.x.saturating_add(rect.width - end);
        frame.draw(&cell, Rect::new(0, 0, end, h), [rect.x, rect.y]);
        // Only the middle columns inside the frame are visited.
        let first = rect.x.saturating_add(end).max(0);
        let last = right.min(i32::try_from(frame.width()).unwrap_or(i32::MAX));
        for x in first..last {
            frame.draw(&cell, Rect::new(w / 2, 0, 1, h), [x, rect.y]);
        }
        frame.draw(&cell, Rect::new(w - end, 0, end, h), [right, rect.y]);
    }
    if let Some(font) = art.font(BODY_FONT) {
        // Measured: "OK" starts 37 pixels into the 100-pixel button.
        let offset = (i64::from(rect.width) - 1 - i64::from(font.width(label))).div_euclid(2);
        let x = (i64::from(rect.x) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        font.draw(frame, label, [x as i32, rect.y.saturating_add(5)], rgb);
    }
}

/// Draws a radio row's box at `rect`: [`RADIO_SELECTED`] when `checked`,
/// [`RADIO`] otherwise, in the hover cell while the pointer is over it;
/// without the art, a square outline, filled when checked.
fn draw_choice(frame: &mut Frame, art: &Art, rect: Rect, checked: bool, pointer: Option<[i32; 2]>) {
    let hover = pointer.is_some_and(|[x, y]| rect.contains(x, y));
    let id = if checked { RADIO_SELECTED } else { RADIO };
    if let Some(image) = art.cell(id, 4, if hover { 2 } else { 0 }) {
        frame.draw_all(&image, [rect.x, rect.y]);
        return;
    }
    for y in rect.y..rect.y.saturating_add(rect.height) {
        for x in rect.x..rect.x.saturating_add(rect.width) {
            let edge = x == rect.x
                || y == rect.y
                || x == rect.x + rect.width - 1
                || y == rect.y + rect.height - 1;
            if edge
                || (checked
                    && (x - rect.x - 4).min(y - rect.y - 4) >= 0
                    && x < rect.x + rect.width - 4
                    && y < rect.y + rect.height - 4)
            {
                frame.blend(x, y, LABEL, 255);
            }
        }
    }
}

/// The radio row whose box is under `point`, if any: only the box takes
/// a press (`0x52780f`), not its label.
pub fn choice_at(layout: &Layout, point: [i32; 2]) -> Option<usize> {
    layout
        .choices
        .iter()
        .position(|(r, _)| r.contains(point[0], point[1]))
}

/// Draws a non-modal dialog's dismiss box at `rect`: the [`DISMISS`] cell
/// for its state, or, without the art, an outline in the state's color.
fn draw_dismiss(frame: &mut Frame, art: &Art, rect: Rect, cell: u32, rgb: [u8; 3]) {
    if let Some(image) = art.cell(DISMISS, 4, cell) {
        frame.draw_all(&image, [rect.x, rect.y]);
        return;
    }
    for x in rect.x..rect.x.saturating_add(rect.width) {
        frame.blend(x, rect.y, rgb, 255);
        frame.blend(x, rect.y + rect.height - 1, rgb, 255);
    }
    for y in rect.y..rect.y.saturating_add(rect.height) {
        frame.blend(rect.x, y, rgb, 255);
        frame.blend(rect.x + rect.width - 1, y, rgb, 255);
    }
}

/// Horizontal scroll offset keeping the caret visible inside `inside_w`.
fn entry_slide(font: &Font, text: &str, caret_chars: usize, inside_w: i32) -> i32 {
    let prefix_end = char_byte_index(text, caret_chars);
    let caret = 3i32
        .saturating_add(font.width(&text[..prefix_end]))
        .saturating_add(1);
    caret.saturating_sub(inside_w - 3).max(0)
}

/// Draws the `cTSWinTextEdit2` single-line entry field (`0x523820..0x5238f3`,
/// `0x5f2000..0x5f2388`):
/// - fills the field with `[0x6f2aa4]` (`ENTRY_FILL` = `rgb565(0x000a)`,
///   `0x5f20b6..0x5f20c6`);
/// - draws the text in `LABEL` (`0x5f20df..0x5f21a0`), clipped to the field
///   and scrolled to keep the caret in view;
/// - draws the 1 px vertical caret in `LABEL` (`0x5f22e2..0x5f22f5`) while
///   focused and `state.caret_visible`;
/// - draws the 1 px focus border in `LABEL` (`0x5f2352..0x5f2363`) while
///   focused.
fn draw_entry(frame: &mut Frame, font: &Font, field: Rect, text: &str, state: &DialogState) {
    // 0x5f20b6..0x5f20c6: solid background fill (`[esi + 0x148] = [0x6f2aa4]`).
    frame.fill(field, ENTRY_FILL);

    let wide = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let high = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    if state.focused {
        // 0x5f2352..0x5f2363: 1 px focus border (`[esi + 0x150] = font->GetColor()`).
        let [right, bottom] = [
            field.x.saturating_add(field.width - 1),
            field.y.saturating_add(field.height - 1),
        ];
        let mut dot = |x: i32, y: i32| frame.blend(x, y, LABEL, 255);
        for x in field.x.max(0)..=right.min(wide) {
            dot(x, field.y);
            dot(x, bottom);
        }
        for y in field.y.max(0)..=bottom.min(high) {
            dot(field.x, y);
            dot(right, y);
        }
    }

    let inside = Rect::new(
        field.x.saturating_add(1),
        field.y.saturating_add(1),
        (field.width - 2).max(0),
        (field.height - 2).max(0),
    );
    let left = inside.x.max(0);
    let top = inside.y.max(0);
    let end_x = inside.x.saturating_add(inside.width).min(wide);
    let end_y = inside.y.saturating_add(inside.height).min(high);
    let (Ok(w), Ok(h)) = (u32::try_from(end_x - left), u32::try_from(end_y - top)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let mut under = Frame::new(w, h, ENTRY_FILL);
    let line = font.line_height.clamp(0, inside.height);
    let caret_chars = state.caret_in(text);
    let prefix_end = char_byte_index(text, caret_chars);
    let caret = 3i32
        .saturating_add(font.width(&text[..prefix_end]))
        .saturating_add(1);
    let slide = entry_slide(font, text, caret_chars, inside.width);
    let [ox, oy] = [inside.x.saturating_sub(left), inside.y.saturating_sub(top)];
    let at = [
        ox.saturating_add(3 - slide),
        oy.saturating_add((inside.height - line) / 2),
    ];
    let len = text.chars().count();
    if let Some((sel_start, sel_end)) = state.selection_in(len) {
        // 0x5f2107..0x5f21a0: draw prefix, then highlighted selection range
        // with LABEL background and ENTRY_FILL text, then suffix.
        let b0 = char_byte_index(text, sel_start);
        let b1 = char_byte_index(text, sel_end);
        let pre_w = font.width(&text[..b0]);
        let sel_w = font.width(&text[b0..b1]);
        font.draw(&mut under, &text[..b0], at, LABEL);
        under.fill(
            Rect::new(at[0].saturating_add(pre_w), at[1], sel_w.max(1), line),
            LABEL,
        );
        font.draw(
            &mut under,
            &text[b0..b1],
            [at[0].saturating_add(pre_w), at[1]],
            ENTRY_FILL,
        );
        font.draw(
            &mut under,
            &text[b1..],
            [at[0].saturating_add(pre_w).saturating_add(sel_w), at[1]],
            LABEL,
        );
    } else {
        font.draw(&mut under, text, at, LABEL);
    }
    if state.focused && state.caret_visible {
        let caret_x = ox.saturating_add(caret - slide);
        for y in at[1]..at[1].saturating_add(line) {
            under.blend(caret_x, y, LABEL, 255);
        }
    }
    for y in 0..end_y - top {
        for x in 0..end_x - left {
            if let Some(rgb) = under.pixel(x, y) {
                frame.blend(left + x, top + y, rgb, 255);
            }
        }
    }
}

/// Splits multiline `text` into wrapped `(char_start, char_end)` line ranges
/// (excluding explicit `'\n'` delimiters) that fit within `wrap_w` pixels.
fn wrap_multiline_ranges(font: &Font, text: &str, wrap_w: i32) -> Vec<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let mut ranges = Vec::new();
    let mut start = 0;
    let max_w = wrap_w.max(1);
    while start <= chars.len() {
        let mut nl = start;
        while nl < chars.len() && chars[nl] != '\n' {
            nl += 1;
        }
        if start == nl {
            ranges.push((start, start));
        } else {
            let mut line_start = start;
            while line_start < nl {
                let mut line_end = line_start;
                let mut last_space = None;
                let mut width = 0i32;
                while line_end < nl {
                    let ch = chars[line_end];
                    let cw = font.width(&ch.to_string());
                    if line_end > line_start && width.saturating_add(cw) > max_w {
                        break;
                    }
                    width = width.saturating_add(cw);
                    line_end += 1;
                    if ch == ' ' {
                        last_space = Some(line_end);
                    }
                }
                if line_end < nl
                    && let Some(sp) = last_space
                    && sp > line_start
                {
                    line_end = sp;
                }
                ranges.push((line_start, line_end));
                line_start = line_end;
            }
        }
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

/// Finds the wrapped visual line index owning character offset `caret`,
/// honoring `preferred` at soft-wrap boundaries shared by two adjacent rows
/// (`0x5f2475..0x5f2522`, `0x5f29f2..0x5f2c13`).
fn multiline_caret_line(lines: &[(usize, usize)], caret: usize, preferred: Option<usize>) -> usize {
    if let Some(pref) = preferred
        && let Some(&(c0, c1)) = lines.get(pref)
        && caret >= c0
        && caret <= c1
    {
        return pref;
    }
    for (idx, &(c0, c1)) in lines.iter().enumerate() {
        if caret >= c0 && caret <= c1 {
            if caret == c1 && lines.get(idx + 1).is_some_and(|&(nc0, _)| nc0 == c1) {
                return idx + 1;
            }
            return idx;
        }
    }
    lines.len().saturating_sub(1)
}

/// Computes the vertical pixel scroll offset for a multiline field given total
/// wrapped lines, caret row, line height, interior height, and optional
/// explicit top visual row (`scroll_row`).
fn multiline_scroll_y(
    total_lines: usize,
    caret_line: usize,
    line_h: i32,
    inside_h: i32,
    scroll_row: Option<usize>,
) -> i32 {
    if let Some(row) = scroll_row {
        let visible_rows = ((inside_h - 2) / line_h.max(1)).max(1) as usize;
        let max_row = total_lines.saturating_sub(visible_rows);
        (row.min(max_row) as i32).saturating_mul(line_h.max(1))
    } else {
        ((caret_line as i32 + 1) * line_h + 2 - inside_h).max(0)
    }
}

/// Returns `(caret_line, total_lines, visible_rows)` for a multiline field,
/// using the exact same interior wrap geometry as [`draw_multiline_entry`].
pub(crate) fn multiline_caret_metrics(
    font: &Font,
    text: &str,
    field: Rect,
    state: &DialogState,
) -> (usize, usize, usize) {
    let inside_w = (field.width - 2).max(0);
    let inside_h = (field.height - 2).max(0);
    let line_h = font.line_height.max(1);
    let wrap_w = (inside_w - 6).max(16);
    let lines = wrap_multiline_ranges(font, text, wrap_w);
    let caret_chars = state.caret_in(text);
    let caret_line = multiline_caret_line(&lines, caret_chars, state.caret_line);
    let visible_rows = ((inside_h - 2) / line_h).max(1) as usize;
    (caret_line, lines.len(), visible_rows)
}

/// Draws a multiline `cTSWinTextEdit2` field (Lot Description on the edit-mode
/// Save Card, `0x50db98..0x50dc50`, `0x5f28b6..0x5f28f9`), wrapping lines
/// vertically inside `field` with vertical scrolling, selection highlighting,
/// and a blinking 1 px caret.
pub(crate) fn draw_multiline_entry(
    frame: &mut Frame,
    font: &Font,
    field: Rect,
    text: &str,
    state: &DialogState,
    [background, ink]: [[u8; 3]; 2],
    outline: bool,
) {
    frame.fill(field, background);
    let wide = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let high = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    if outline && state.focused {
        let [right, bottom] = [
            field.x.saturating_add(field.width - 1),
            field.y.saturating_add(field.height - 1),
        ];
        let mut dot = |x: i32, y: i32| frame.blend(x, y, ink, 255);
        for x in field.x.max(0)..=right.min(wide) {
            dot(x, field.y);
            dot(x, bottom);
        }
        for y in field.y.max(0)..=bottom.min(high) {
            dot(field.x, y);
            dot(right, y);
        }
    }
    let inside = Rect::new(
        field.x.saturating_add(1),
        field.y.saturating_add(1),
        (field.width - 2).max(0),
        (field.height - 2).max(0),
    );
    let left = inside.x.max(0);
    let top = inside.y.max(0);
    let end_x = inside.x.saturating_add(inside.width).min(wide);
    let end_y = inside.y.saturating_add(inside.height).min(high);
    let (Ok(w), Ok(h)) = (u32::try_from(end_x - left), u32::try_from(end_y - top)) else {
        return;
    };
    if w == 0 || h == 0 {
        return;
    }
    let mut under = Frame::new(w, h, background);
    let line_h = font.line_height.max(1);
    let wrap_w = (inside.width - 6).max(16);
    let lines = wrap_multiline_ranges(font, text, wrap_w);
    let len = text.chars().count();
    let caret_chars = state.caret_in(text);
    let caret_line = multiline_caret_line(&lines, caret_chars, state.caret_line);
    let scroll_y = multiline_scroll_y(
        lines.len(),
        caret_line,
        line_h,
        inside.height,
        state.scroll_row,
    );
    let [ox, oy] = [inside.x.saturating_sub(left), inside.y.saturating_sub(top)];
    let selection = state.selection_in(len);
    for (idx, &(c0, c1)) in lines.iter().enumerate() {
        let y = oy
            .saturating_add(2)
            .saturating_add((idx as i32) * line_h)
            .saturating_sub(scroll_y);
        let b0 = char_byte_index(text, c0);
        let b1 = char_byte_index(text, c1);
        let slice = &text[b0..b1];
        let x0 = ox.saturating_add(3);
        if let Some((sel_s, sel_e)) = selection
            && sel_e > c0
            && sel_s < c1
        {
            let ls = sel_s.max(c0);
            let le = sel_e.min(c1);
            let bs = char_byte_index(text, ls);
            let be = char_byte_index(text, le);
            let pre_w = font.width(&text[b0..bs]);
            let sel_w = font.width(&text[bs..be]);
            font.draw(&mut under, &text[b0..bs], [x0, y], ink);
            under.fill(
                Rect::new(x0.saturating_add(pre_w), y, sel_w.max(1), line_h),
                ink,
            );
            font.draw(
                &mut under,
                &text[bs..be],
                [x0.saturating_add(pre_w), y],
                background,
            );
            font.draw(
                &mut under,
                &text[be..b1],
                [x0.saturating_add(pre_w).saturating_add(sel_w), y],
                ink,
            );
        } else {
            font.draw(&mut under, slice, [x0, y], ink);
        }
        if state.focused && state.caret_visible && idx == caret_line {
            let bc = char_byte_index(text, caret_chars.clamp(c0, c1));
            let caret_x = x0
                .saturating_add(font.width(&text[b0..bc]))
                .saturating_add(1);
            for cy in y..y.saturating_add(line_h) {
                under.blend(caret_x, cy, ink, 255);
            }
        }
    }
    for y in 0..end_y - top {
        for x in 0..end_x - left {
            if let Some(rgb) = under.pixel(x, y) {
                frame.blend(left + x, top + y, rgb, 255);
            }
        }
    }
}

/// What a press at `point` asks for: the answer of the button there (a
/// non-modal dialog's dismiss box answers with the first button). A
/// modal dialog stops presses everywhere else while it is shown; whether
/// a press elsewhere goes on to the game is the host's to decide
/// ([`Presentation::modal`]).
pub fn press(layout: &Layout, point: [i32; 2]) -> Option<Command> {
    press_with_state(layout, point, &DialogState::default())
}

/// Like [`press`], ignoring disabled buttons in `state`.
pub fn press_with_state(layout: &Layout, point: [i32; 2], state: &DialogState) -> Option<Command> {
    let button = layout
        .buttons
        .iter()
        .position(|r| r.contains(point[0], point[1]))?;
    if state.is_disabled(button) {
        return None;
    }
    Some(Command::AnswerDialog {
        caller: layout.caller,
        button: u8::try_from(button).ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0x436552..0x436850: the split, the case, `atol` and the six
    /// categories, from the instructions.
    #[test]
    fn a_named_icon_reads_its_category_and_number() {
        for (text, id, button_cell) in [
            ("gz 4500", 4500, true),
            ("GZ 4 5 0 0", 4500, true),
            ("gzi 4500", 4500, false),
            ("GzI \t+4500tail", 4500, false),
            ("gz -1", -1, true),
            ("gz 4294967297", 1, true),
            ("gz  4500", 4500, true),
        ] {
            assert_eq!(
                named_icon(text),
                Some(NamedIcon::Global { id, button_cell }),
                "{text}"
            );
        }
        // No category the original knows, or a number of 0: no icon. A tab
        // is no separator, and a NUL ends the string.
        for text in [
            "",
            "gz",
            "gzi zero",
            "gz 0",
            "gz 4294967296",
            "gz\t4500",
            "pic 5",
            "my 0",
            "gz\0 4500",
        ] {
            assert_eq!(named_icon(text), None, "{text}");
        }
        assert_eq!(named_icon("My 5001"), Some(NamedIcon::Mine(5001)));
        assert_eq!(
            named_icon("guid 0x10"),
            Some(NamedIcon::Type(0)),
            "atol stops at the x"
        );
        assert_eq!(named_icon("GUID -1"), Some(NamedIcon::Type(u32::MAX)));
        assert_eq!(named_icon("rel"), Some(NamedIcon::Relation));
        assert_eq!(named_icon("REL 7"), Some(NamedIcon::Relation));
        for (text, job) in [("JOB -1", -1), ("job", 0), ("Job 2 1", 21), ("job 22", 22)] {
            assert_eq!(named_icon(text), Some(NamedIcon::Job(job)), "{text}");
        }
    }

    #[test]
    fn a_job_icon_is_one_of_22_rows_and_school_is_row_11() {
        assert_eq!(job_row(-1), Some(11));
        assert_eq!(job_row(0), Some(0));
        assert_eq!(job_row(21), Some(21));
        assert_eq!(job_row(22), None);
        assert_eq!(job_row(-2), None);
        let mut art = Art::default();
        let mut strip = Image {
            width: 84,
            height: 22 * 63,
            rgba: vec![0; 84 * 22 * 63 * 4],
        };
        // Mark row 11's first pixel.
        let at = (11 * 63 * 84 * 4) as usize;
        strip.rgba[at..at + 4].copy_from_slice(&[1, 2, 3, 255]);
        art.insert(crate::hud::id::JOB_POPUP, strip);
        let school = job_picture(&art, -1).unwrap();
        assert_eq!((school.width, school.height), (84, 63));
        assert_eq!(&school.rgba[..4], &[1, 2, 3, 255]);
        assert!(job_picture(&art, 22).is_none());
    }

    #[test]
    fn a_gz_icon_keeps_the_first_quarter_and_gzi_all_of_it() {
        let strip = Image {
            width: 260,
            height: 33,
            rgba: vec![255; 260 * 33 * 4],
        };
        let cell = global_picture(strip.clone(), true).unwrap();
        assert_eq!((cell.width, cell.height), (65, 33));
        let whole = global_picture(strip, false).unwrap();
        assert_eq!((whole.width, whole.height), (260, 33));
    }

    #[test]
    fn the_frame_is_mitred_and_filled() {
        assert_eq!(frame_color(0, 50, 100, 100), rgb565(LEFT[0]));
        assert_eq!(frame_color(50, 0, 100, 100), rgb565(TOP[0]));
        assert_eq!(frame_color(99, 50, 100, 100), rgb565(RIGHT[0]));
        assert_eq!(frame_color(50, 99, 100, 100), rgb565(BOTTOM[0]));
        assert_eq!(frame_color(50, 50, 100, 100), FILL);
        assert_eq!(frame_color(1, 3, 100, 100), rgb565(LEFT[1]));
    }

    fn art() -> Art {
        let mut art = Art::default();
        art.insert_font(TITLE_FONT, crate::font::tests::font());
        art.insert_font(BODY_FONT, crate::font::tests::font());
        art.insert(
            BUTTON,
            Image {
                width: 260,
                height: 33,
                rgba: vec![255; 260 * 33 * 4],
            },
        );
        art
    }

    /// An 80 by 20 strip of four 20 by 20 cells, cell `k` filled with
    /// `[base, 40 * k, 0]`.
    fn radio_strip(base: u8) -> Image {
        let mut rgba = Vec::with_capacity(80 * 20 * 4);
        for _ in 0..20 {
            for x in 0..80u8 {
                rgba.extend_from_slice(&[base, 40 * (x / 20), 0, 255]);
            }
        }
        Image {
            width: 80,
            height: 20,
            rgba,
        }
    }

    /// `0x52747a..0x527505` and `0x5279dc`: a radio dialog is the generic
    /// confirmation plus one row per choice above its OK and Cancel, the
    /// first row checked; only a box takes a press, and the checked row
    /// draws from the selected strip, a hovered one from cell 2.
    #[test]
    fn a_radio_dialog_stacks_its_rows_above_ok_and_cancel() {
        let mut art = art();
        art.insert(RADIO, radio_strip(100));
        art.insert(RADIO_SELECTED, radio_strip(200));
        let choices = vec!["Aa".to_string(), "Bbbbbb".to_string()];
        let m = Message::radio("T", "B", choices, "OK", "Cancel");
        assert_eq!(m.buttons, ["OK", "Cancel"]);
        assert_eq!(m.frame, FrameStyle::Generic);
        let plain = Message::confirm("T", "B", vec!["OK".into(), "Cancel".into()])
            .with_frame(FrameStyle::Generic);
        let laid = layout([800, 600], &m, &art).unwrap();
        let base = layout([800, 600], &plain, &art).unwrap();
        assert!(base.choices.is_empty());
        let font = art.font(BODY_FONT).unwrap();
        let row_h = 20.max(font.line_height);
        // 0x40 in place of 0x38, and a row plus 8 per choice.
        assert_eq!(laid.rect.height, base.rect.height + 8 + 2 * (row_h + 8));
        assert_eq!(laid.rect.width, base.rect.width, "labels do not widen it");
        assert_eq!(laid.choices.len(), 2);
        let btn_y = laid.buttons[0].y;
        let (first, first_label) = laid.choices[0];
        let (second, second_label) = laid.choices[1];
        assert_eq!(second.y + row_h + 16, btn_y, "32 up from the bottom");
        assert_eq!(second.y - first.y, row_h, "one row apart");
        assert_eq!((first.width, first.height), (20, 20));
        assert_eq!(first.x, second.x);
        assert_eq!(first_label, [first.x + 28, first.y]);
        assert_eq!(second_label[0], first_label[0]);
        // The box and the widest label are centered together.
        let label_w = font.width("Aa").max(font.width("Bbbbbb"));
        assert_eq!(
            first.x - laid.rect.x,
            (laid.rect.width - 20 - label_w - 8) / 2
        );
        assert_eq!(choice_at(&laid, [first.x + 3, first.y + 3]), Some(0));
        assert_eq!(choice_at(&laid, [second.x + 19, second.y + 19]), Some(1));
        assert_eq!(choice_at(&laid, [first_label[0] + 2, first.y + 3]), None);
        assert_eq!(choice_at(&laid, [first.x - 1, first.y + 3]), None);
        assert_eq!(choice_at(&base, [first.x + 3, first.y + 3]), None);

        let state = DialogState::default();
        assert_eq!(state.choice, 0);
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        let hover = [second.x + 10, second.y + 10];
        draw_with_state(&mut frame, &art, &m, &laid, Some(hover), &state);
        assert_eq!(frame.pixel(first.x + 10, first.y + 10), Some([200, 0, 0]));
        assert_eq!(frame.pixel(hover[0], hover[1]), Some([100, 80, 0]));
        let state = DialogState {
            choice: 1,
            ..DialogState::default()
        };
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_with_state(&mut frame, &art, &m, &laid, None, &state);
        assert_eq!(frame.pixel(first.x + 10, first.y + 10), Some([100, 0, 0]));
        assert_eq!(frame.pixel(second.x + 10, second.y + 10), Some([200, 0, 0]));
    }

    fn message(text: &str, buttons: usize) -> Message {
        Message {
            caller: 7,
            title: "AB".into(),
            text: text.into(),
            buttons: vec!["AB".into(); buttons],
            icon: None,
            entry: None,
            secondary_entry: None,
            frame: FrameStyle::Popup,
            save_card: false,
            choices: Vec::new(),
            presentation: Presentation::default(),
        }
    }

    #[test]
    fn a_long_message_leaves_the_buttons_on_screen() {
        let art = art();
        for text in ["A\n".repeat(60), "A\n".repeat(10_000)] {
            for buttons in 1..=3 {
                for size in [[800, 600], [100, 50], [0, 0]] {
                    let layout = layout(size, &message(&text, buttons), &art).unwrap();
                    assert!(!layout.lines.is_empty());
                    if size[1] >= 200 {
                        assert!(layout.rect.width <= size[0], "{:?}", layout.rect);
                    }
                }
            }
        }
    }

    #[test]
    fn the_buttons_are_on_screen_in_any_window_wide_enough_for_them() {
        let art = art();
        let icon = |w: u32, h: u32| Image {
            width: w,
            height: h,
            rgba: vec![255; (w * h * 4) as usize],
        };
        let texts = ["B".to_owned(), "A\n".repeat(60), vec!["B"; 3000].join(" ")];
        let icons = [
            None,
            Some(icon(10, 7)),
            Some(icon(124, 256)),
            Some(icon(700, 900)),
        ];
        for text in &texts {
            for picture in &icons {
                for buttons in 1..=3 {
                    let wide = 100 * buttons as i32;
                    for size in [
                        [800, 600],
                        [800, 200],
                        [wide, 54],
                        [wide + 7, 600],
                        [640, 54],
                    ] {
                        if size[0] < wide {
                            continue;
                        }
                        let mut m = message(text, buttons);
                        m.icon = picture.clone();
                        let laid = layout(size, &m, &art).unwrap();
                        assert_eq!(laid.buttons.len(), buttons);
                        for b in &laid.buttons {
                            let on = b.x >= 0
                                && b.x + b.width <= size[0]
                                && b.y >= 0
                                && b.y + b.height <= size[1];
                            assert!(
                                on,
                                "{size:?} {buttons} {:?} {b:?}",
                                picture.as_ref().map(|i| i.height)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_dialog_that_asks_for_text_has_an_entry_under_it() {
        let art = art();
        let mut m = message("B", 1);
        let plain = layout([800, 600], &m, &art).unwrap();
        assert_eq!(plain.entry, None);
        m.entry = Some(ENTRY_START.to_owned());
        let laid = layout([800, 600], &m, &art).unwrap();
        // 9 under the text (21 + 2 + 18 + 2 high), as wide as it, 36
        // high; the button 18 + 36 + 18 under the text.
        let field = laid.entry.unwrap();
        let text_bottom = laid.rect.y + 21 + 2 + 18 + 2;
        assert_eq!(field.y, text_bottom + 9);
        assert_eq!(
            (field.x, field.width),
            (laid.rect.x + 21, laid.rect.width - 42)
        );
        assert_eq!(field.height, 36);
        assert_eq!(laid.buttons[0].y, text_bottom + 18 + 36 + 18);
        assert_eq!(laid.rect.height, plain.rect.height + 54);
        // Drawn: its outline, at any place, without a panic.
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut frame, &art, &m, &laid, None);
        assert_eq!(frame.pixel(field.x, field.y), Some(LABEL));
        let mut far = laid.clone();
        far.entry = Some(Rect::new(i32::MAX - 3, i32::MIN, i32::MAX, i32::MAX));
        draw(&mut frame, &art, &m, &far, None);
    }

    #[test]
    fn the_entry_takes_64_characters_and_no_control_characters() {
        let mut m = message("B", 1);
        assert!(!type_into(&mut m, 'a'));
        assert!(!erase(&mut m));
        m.entry = Some(String::new());
        for _ in 0..70 {
            type_into(&mut m, 'é');
        }
        assert_eq!(m.entry.as_ref().unwrap().chars().count(), ENTRY_MOST);
        assert!(!type_into(&mut m, 'x'));
        assert!(erase(&mut m));
        assert!(!type_into(&mut m, '\n'));
        assert!(type_into(&mut m, 'x'));
        assert!(m.entry.as_ref().unwrap().ends_with('x'));
        m.entry = Some(String::new());
        assert!(!erase(&mut m));
    }

    #[test]
    fn a_long_entry_stays_inside_its_field_with_the_caret_in_view() {
        let font = crate::font::tests::font();
        let field = Rect::new(10, 10, 30, 36);
        let state = DialogState::default();
        let mut frame = Frame::new(100, 60, [0, 0, 0]);
        draw_entry(&mut frame, &font, field, &"A".repeat(ENTRY_MOST), &state);
        for y in 0..60 {
            for x in 0..100 {
                if !field.contains(x, y) {
                    assert_eq!(frame.pixel(x, y), Some([0, 0, 0]), "{x}, {y}");
                }
            }
        }
        // The caret 3 short of the inside's right edge: x 11 + 28 - 3.
        assert!((11..45).any(|y| frame.pixel(36, y) == Some(LABEL)));
        assert!((11..45).all(|y| frame.pixel(37, y) == Some(ENTRY_FILL)));
        // A short entry starts 4 in, its caret right after it.
        let mut frame = Frame::new(100, 60, [0, 0, 0]);
        draw_entry(&mut frame, &font, field, "", &state);
        assert!((11..45).any(|y| frame.pixel(15, y) == Some(LABEL)));
    }

    #[test]
    fn nine_slice_draws_corners_edges_and_center() {
        // 9x9 tile sheet (3x3 tiles of 3x3), each tile filled with its index 1..=9.
        let mut rgba = vec![0u8; 9 * 9 * 4];
        for y in 0..9 {
            for x in 0..9 {
                let tile = ((y / 3) * 3 + (x / 3) + 1) as u8;
                let idx = (y * 9 + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&[tile * 20, tile * 10, tile, 255]);
            }
        }
        let sheet = Image {
            width: 9,
            height: 9,
            rgba,
        };
        let mut frame = Frame::new(30, 24, [0, 0, 0]);
        draw_nine_slice(&mut frame, &sheet, Rect::new(2, 3, 20, 14));
        // Corners (tiles 1, 3, 7, 9).
        assert_eq!(frame.pixel(2, 3).unwrap()[2], 1);
        assert_eq!(frame.pixel(21, 3).unwrap()[2], 3);
        assert_eq!(frame.pixel(2, 16).unwrap()[2], 7);
        assert_eq!(frame.pixel(21, 16).unwrap()[2], 9);
        // Edges (tiles 2, 4, 6, 8) and center (tile 5).
        assert_eq!(frame.pixel(10, 3).unwrap()[2], 2);
        assert_eq!(frame.pixel(2, 9).unwrap()[2], 4);
        assert_eq!(frame.pixel(21, 9).unwrap()[2], 6);
        assert_eq!(frame.pixel(10, 16).unwrap()[2], 8);
        assert_eq!(frame.pixel(10, 9).unwrap()[2], 5);
    }

    #[test]
    fn forty_five_square_icon_uses_sim_stub_size_and_centers_portrait() {
        let mut art = art();
        art.insert(
            ICON_STUB,
            Image {
                width: 133,
                height: 103,
                rgba: [10, 20, 30, 255].repeat(133 * 103),
            },
        );
        let portrait = Image {
            width: 45,
            height: 45,
            rgba: [200, 100, 50, 255].repeat(45 * 45),
        };
        let m = Message::notice("Sim", "Hello", "OK").with_icon(Some(portrait));
        let laid = layout([800, 600], &m, &art).unwrap();
        let at = laid.icon.unwrap();
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut frame, &art, &m, &laid, None);
        // Outer corner of 133x103 stub shows stub color; center (dx=44, dy=29) shows portrait.
        assert_eq!(frame.pixel(at[0], at[1]), Some([10, 20, 30]));
        assert_eq!(frame.pixel(at[0] + 44, at[1] + 29), Some([200, 100, 50]));
    }

    fn field(text: &str) -> (Message, DialogState) {
        let m = Message::prompt("Name", "Enter name:", text, vec!["OK".into()]);
        let mut state = DialogState::for_message(&m);
        state.selection = None;
        (m, state)
    }

    #[test]
    fn shift_moves_grow_and_shrink_the_selection_from_its_anchor() {
        // `0x5f2ec7`: the end of the selection at the caret moves; the
        // other end stays, and the selection flips when the caret crosses it.
        let (m, mut state) = field("abcdef");
        state.caret = Some(2);
        assert!(state.move_right(&m, true));
        assert!(state.move_right(&m, true));
        assert_eq!((state.caret, state.selection), (Some(4), Some((2, 4))));
        assert!(state.move_left(&m, true));
        assert_eq!(state.selection, Some((2, 3)));
        for _ in 0..3 {
            state.move_left(&m, true);
        }
        assert_eq!((state.caret, state.selection), (Some(0), Some((0, 2))));
        // Shift+End from there runs to the end from the same anchor.
        assert!(state.end_in_layout(&m, None, None, true));
        assert_eq!((state.caret, state.selection), (Some(6), Some((2, 6))));
        // Without Shift the selection goes and the caret steps from where
        // it is, not from the selection's edge.
        assert!(state.move_left(&m, false));
        assert_eq!((state.caret, state.selection), (Some(5), None));
        // Back onto the anchor selects nothing.
        state.caret = Some(3);
        state.move_right(&m, true);
        state.move_left(&m, true);
        assert_eq!((state.caret, state.selection), (Some(3), None));
    }

    #[test]
    fn word_moves_stop_where_the_original_stops() {
        // `0x5f3188`: right ends at the next word's start, left at the
        // start of the word before (spaces and line feeds separate).
        let chars: Vec<char> = "ab  cd".chars().collect();
        assert_eq!(word_target(&chars, 0, 1), 4);
        assert_eq!(word_target(&chars, 4, 1), 6);
        assert_eq!(word_target(&chars, 6, 1), 6);
        assert_eq!(word_target(&chars, 6, -1), 4);
        assert_eq!(word_target(&chars, 4, -1), 0);
        assert_eq!(word_target(&chars, 3, -1), 0);
        assert_eq!(word_target(&chars, 0, -1), 0);
        let lines: Vec<char> = "ab\ncd ef".chars().collect();
        assert_eq!(word_target(&lines, 0, 1), 3);
        assert_eq!(word_target(&lines, 5, -1), 3);

        // A double-click (`0x5f2c21`) takes the word and the spaces after it.
        let (m, mut state) = field("ab cd  ef");
        state.caret = Some(4);
        assert!(state.select_word(&m));
        assert_eq!((state.caret, state.selection), (Some(7), Some((3, 7))));
        assert_eq!(state.selected_text(&m).as_deref(), Some("cd  "));
        // On a word's first letter it takes that word, not the one before;
        // on its last, the same word; at the very end, the last word.
        for (caret, word) in [(3, "cd  "), (0, "ab "), (4, "cd  "), (9, "ef")] {
            let (m, mut state) = field("ab cd  ef");
            state.caret = Some(caret);
            state.select_word(&m);
            assert_eq!(state.selected_text(&m).as_deref(), Some(word), "{caret}");
        }
    }

    #[test]
    fn a_huge_paste_reads_only_what_fits() {
        let clipboard = "\t".repeat(2_000_000);
        let (mut m, mut state) = field("");
        assert!(state.paste(&mut m, &clipboard));
        assert_eq!(m.entry.as_deref(), Some(" ".repeat(ENTRY_MOST).as_str()));
        // The one-pass cleaners give what the original's in-place loops give.
        assert_eq!(clipboard_text("\r\t\t\u{1}"), "\t    ");
        assert_eq!(single_line_text("\u{1}\u{2}\u{3}x\n"), "\u{2}x");
    }

    #[test]
    fn each_save_card_field_keeps_its_own_overwrite_mode() {
        let mut m = Message::save_card("Name", "Desc", None, vec!["OK".into()], None);
        let mut state = DialogState::for_message(&m);
        assert!(state.switch_field(&m));
        assert!(state.toggle_overwrite());
        assert!(state.overwrite());
        assert!(state.switch_field(&m));
        assert!(!state.overwrite(), "Lot Name inserts still");
        state.selection = None;
        state.caret = Some(0);
        assert!(state.insert(&mut m, 'X'));
        assert_eq!(m.entry.as_deref(), Some("XName"));
    }

    #[test]
    fn a_paste_is_cleaned_and_cut_to_the_fields_limit() {
        // `0x5d7cf1`: CR goes, a tab is four spaces, other control
        // characters go but the line feed, and the character after a
        // removed one is not looked at.
        assert_eq!(clipboard_text("a\tb\r\nc"), "a    b\nc");
        assert_eq!(clipboard_text("a\u{1}\u{2}b"), "a\u{2}b");
        // `0x5f477b`: a single-line field drops the control characters left.
        assert_eq!(single_line_text("a\nb"), "ab");

        let (mut m, mut state) = field("Abc");
        state.caret = Some(1);
        assert!(state.paste(&mut m, "x\ty\r\nz"));
        assert_eq!(m.entry.as_deref(), Some("Ax    yzbc"));
        assert_eq!(state.caret, Some(8));

        // It replaces the selection, and what passes the 64 characters
        // (`0x5f32bc`) is cut off.
        let (mut m, mut state) = field("Abc");
        assert!(state.select_all(&m));
        assert!(state.paste(&mut m, &"z".repeat(70)));
        assert_eq!(m.entry.as_deref().map(str::len), Some(ENTRY_MOST));
        assert_eq!(state.caret, Some(ENTRY_MOST));
        assert!(!state.paste(&mut m, "more"), "a full field takes nothing");
        assert!(!state.paste(&mut m, "\u{1}"));

        // Cut takes the selection out.
        let (mut m, mut state) = field("Hello world");
        state.caret = Some(5);
        state.move_word(&m, -1, true);
        assert_eq!(state.cut(&mut m).as_deref(), Some("Hello"));
        assert_eq!(m.entry.as_deref(), Some(" world"));
        assert_eq!(state.cut(&mut m), None);
    }

    #[test]
    fn overwrite_replaces_the_character_at_the_caret_even_at_the_limit() {
        let (mut m, mut state) = field("abc");
        assert!(state.toggle_overwrite());
        state.caret = Some(1);
        assert!(state.insert(&mut m, 'X'));
        assert_eq!((m.entry.as_deref(), state.caret), (Some("aXc"), Some(2)));
        // At the end it inserts.
        state.caret = Some(3);
        assert!(state.insert(&mut m, 'd'));
        assert_eq!(m.entry.as_deref(), Some("aXcd"));
        // A full field still takes an overwrite.
        let full = "q".repeat(ENTRY_MOST);
        let (mut m, mut state) = field(&full);
        state.toggle_overwrite();
        state.caret = Some(0);
        assert!(state.insert(&mut m, 'Z'));
        assert!(m.entry.as_deref().unwrap().starts_with('Z'));
        state.toggle_overwrite();
        assert!(
            !state.insert(&mut m, 'Z'),
            "inserting into a full field fails"
        );
    }

    #[test]
    fn dialog_state_edits_caret_blinks_and_handles_disabled_buttons() {
        let mut m = Message::prompt("Name", "Enter name:", "Abc", vec!["OK".into(), "No".into()]);
        let mut state = DialogState::default();
        assert_eq!(state.caret_in(m.entry.as_deref().unwrap()), 3);
        assert!(state.move_left(&m, false));
        assert!(state.insert(&mut m, 'X'));
        assert_eq!(m.entry.as_deref(), Some("AbXc"));
        assert!(state.backspace(&mut m));
        assert_eq!(m.entry.as_deref(), Some("Abc"));
        assert!(state.home(&m));
        assert!(state.delete(&mut m));
        assert_eq!(m.entry.as_deref(), Some("bc"));
        assert!(state.end(&m));
        assert_eq!(state.caret, Some(2));

        // 500 ms caret blink timer (`0x5f203e`).
        assert!(!state.sync_blink(0));
        assert!(state.caret_visible);
        assert!(!state.sync_blink(CARET_BLINK_US - 1));
        assert!(state.sync_blink(CARET_BLINK_US));
        assert!(!state.caret_visible);

        // Disabled button refuses press (`0x5e3b40`).
        let laid = layout([800, 600], &m, &art()).unwrap();
        state.set_disabled(0, true);
        let b0 = laid.buttons[0];
        let b1 = laid.buttons[1];
        assert_eq!(press_with_state(&laid, [b0.x + 5, b0.y + 5], &state), None);
        assert_eq!(
            press_with_state(&laid, [b1.x + 5, b1.y + 5], &state),
            Some(Command::AnswerDialog {
                caller: 0,
                button: 1,
            })
        );
    }

    fn presented(text: &str, buttons: usize, presentation: Presentation) -> Message {
        Message {
            presentation,
            ..message(text, buttons)
        }
    }

    const NON_MODAL: Presentation = Presentation {
        modal: false,
        anchored: false,
        hide_title: false,
        large: false,
    };

    #[test]
    fn presentation_reads_the_operands_and_who_asked() {
        // Operand 7 bit 7 set: non-modal; operand 5 bit 7: large.
        let mut operands = [0u8; 8];
        assert_eq!(
            Presentation::from_operands(&operands),
            Presentation::default()
        );
        assert!(Presentation::default().modal);
        operands[7] = 0x80 | (3 << 1);
        operands[5] = 0x80;
        let p = Presentation::from_operands(&operands);
        assert!(!p.modal && p.large && !p.anchored && !p.hide_title);

        let mut world = World::empty();
        world
            .objects
            .insert(9, crate::house::tests::object(9, TUTORIAL_CONTROLLER, 0, 0));
        world
            .objects
            .insert(4, crate::house::tests::object(4, 77, 0, 0));
        let asked = |caller| Dialog {
            caller,
            operands,
            status: 0,
        };
        // Neither owning events nor the tutorial controller.
        let p = Presentation::capture(&asked(4), &world);
        assert!(!p.anchored && !p.hide_title && !p.modal && p.large);
        // The event owner's dialog is anchored.
        world.event_owner = 4;
        assert!(Presentation::capture(&asked(4), &world).anchored);
        // The tutorial controller's has no title.
        let p = Presentation::capture(&asked(9), &world);
        assert!(p.hide_title && !p.anchored);
        // No caller: neither, even when no object owns events.
        world.event_owner = 0;
        let p = Presentation::capture(&asked(0), &world);
        assert!(!p.anchored && !p.hide_title);
    }

    #[test]
    fn the_pending_dialog_is_the_modal_one_the_lot_waits_on() {
        let record = |caller, flags, status| sims_sim::Dialog {
            caller,
            operands: [0, 0, 0, 0, 0, 0, 0, flags],
            status,
        };
        let mut world = World::empty();
        world.dialogs.records = vec![record(10, 0x81, 1), record(11, 0x00, 1)];
        assert_eq!(pending(&world).map(|r| r.caller), Some(11));
        world.dialogs.records = vec![record(10, 0x81, 1), record(11, 0x00, 5)];
        assert_eq!(pending(&world).map(|r| r.caller), Some(10));
        world.dialogs.records = vec![record(12, 0x80, 2)];
        assert_eq!(pending(&world), None);
    }

    #[test]
    fn a_non_modal_dialog_has_a_dismiss_box_and_no_buttons_below() {
        let art = art();
        let modal = layout([800, 600], &message("B", 1), &art).unwrap();
        let laid = layout([800, 600], &presented("B", 1, NON_MODAL), &art).unwrap();
        // One button: the 12 by 11 box 5 in from the top right corner.
        assert_eq!(laid.buttons.len(), 1);
        let r = laid.rect;
        let dismiss = laid.buttons[0];
        assert_eq!(dismiss, dismiss_rect(r));
        assert_eq!(dismiss, Rect::new(r.x + r.width - 12 - 5, r.y + 5, 12, 11));
        // No button row: the dialog is the button's height and 9 shorter
        // (INSET + text + 18 + 12, not + 33 + 9 more).
        assert_eq!(modal.rect.height - r.height, BUTTON_SIZE[1] + PAD);
        // The box answers with the first button; presses elsewhere on it,
        // or just outside the box, answer nothing.
        assert_eq!(
            press(&laid, [dismiss.x, dismiss.y]),
            Some(Command::AnswerDialog {
                caller: 7,
                button: 0
            })
        );
        assert_eq!(
            press(&laid, [dismiss.x + 11, dismiss.y + 10]),
            Some(Command::AnswerDialog {
                caller: 7,
                button: 0
            })
        );
        assert_eq!(press(&laid, [dismiss.x + 12, dismiss.y]), None);
        assert_eq!(press(&laid, [dismiss.x, dismiss.y + 11]), None);
        assert_eq!(press(&laid, [r.x + 2, r.y + r.height - 2]), None);
        // A modal dialog's buttons are along its bottom as before.
        assert_eq!(modal.buttons.len(), 1);
        assert_eq!(
            modal.buttons[0].y + modal.buttons[0].height,
            modal.rect.y + modal.rect.height - 21
        );
        // A non-modal dialog with no buttons has no box.
        let none = layout([800, 600], &presented("B", 0, NON_MODAL), &art).unwrap();
        assert!(none.buttons.is_empty());
    }

    #[test]
    fn a_non_modal_dialog_draws_its_dismiss_box_not_a_button() {
        let mut art = art();
        // Cells 0..3 of the dismiss art in distinct colours.
        let mut sheet = Image {
            width: 48,
            height: 11,
            rgba: vec![0; 48 * 11 * 4],
        };
        for (n, px) in sheet.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let cell = (n % 48) / 12;
            px.copy_from_slice(&[10 + cell as u8, 20, 30, 255]);
        }
        art.insert(DISMISS, sheet);
        let m = presented("B", 1, NON_MODAL);
        let laid = layout([800, 600], &m, &art).unwrap();
        let d = laid.buttons[0];
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut frame, &art, &m, &laid, None);
        assert_eq!(frame.pixel(d.x, d.y), Some([10, 20, 30]), "normal cell");
        assert_eq!(frame.pixel(d.x + 11, d.y + 10), Some([10, 20, 30]));
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut frame, &art, &m, &laid, Some([d.x + 1, d.y + 1]));
        assert_eq!(frame.pixel(d.x, d.y), Some([12, 20, 30]), "hover cell");
        // Without the art an outline still marks it.
        let bare = super::tests::art();
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut frame, &bare, &m, &laid, None);
        assert_eq!(frame.pixel(d.x, d.y), Some(LABEL));
    }

    #[test]
    fn an_anchored_dialog_sits_in_the_top_right_corner() {
        let art = art();
        let anchored = Presentation {
            anchored: true,
            ..NON_MODAL
        };
        for size in [[800, 600], [1024, 768]] {
            let laid = layout(size, &presented("B B B", 1, anchored), &art).unwrap();
            assert_eq!(laid.rect.x + laid.rect.width, size[0]);
            assert_eq!(laid.rect.y, 0);
            // The lines move with it.
            assert!(
                laid.lines
                    .iter()
                    .all(|(_, [x, y])| *x >= laid.rect.x && *y >= 0)
            );
        }
        // Taller than the window: kept to its bottom, so its buttons are
        // reachable.
        let modal_anchored = Presentation {
            anchored: true,
            ..Presentation::default()
        };
        let tall = layout(
            [800, 60],
            &presented("B B B B B B B B B B", 1, modal_anchored),
            &art,
        )
        .unwrap();
        assert!(tall.rect.height > 60, "{:?}", tall.rect);
        assert_eq!(tall.rect.y + tall.rect.height, 60);
        let b = tall.buttons[0];
        assert!(b.y >= 0 && b.y + b.height <= 60, "{b:?}");
        // Non-modal and taller than the window: kept to its top, so its
        // dismiss box is reachable, anchored or not.
        for anchored in [true, false] {
            let p = Presentation {
                anchored,
                ..NON_MODAL
            };
            let tall = layout([800, 20], &presented("B B B B B B B B B B", 1, p), &art).unwrap();
            assert!(tall.rect.height > 20, "{:?}", tall.rect);
            assert_eq!(tall.rect.y, 0);
            let d = tall.buttons[0];
            assert!(d.y >= 0 && d.y + d.height <= 20, "{d:?}");
        }
        // Not anchored: centered, modal or not.
        let centered = layout([800, 600], &presented("B", 1, NON_MODAL), &art).unwrap();
        assert_eq!(
            centered.rect.x,
            (800 - centered.rect.width) / 2,
            "a non-anchored non-modal dialog is centered"
        );
    }

    #[test]
    fn a_large_dialog_aims_at_1_2_not_2() {
        let art = art();
        // A long text gives the search room to reach either aim.
        let text = "B ".repeat(400);
        let plain = layout(
            [4000, 4000],
            &presented(&text, 1, Presentation::default()),
            &art,
        )
        .unwrap();
        let large = layout(
            [4000, 4000],
            &presented(
                &text,
                1,
                Presentation {
                    large: true,
                    ..Presentation::default()
                },
            ),
            &art,
        )
        .unwrap();
        let ratio = |r: Rect| f64::from(r.width) / f64::from(r.height);
        assert!(
            (ratio(plain.rect) - ASPECT).abs() < (ratio(plain.rect) - LARGE_ASPECT).abs(),
            "plain {:?}",
            plain.rect
        );
        assert!(
            (ratio(large.rect) - LARGE_ASPECT).abs() < (ratio(large.rect) - ASPECT).abs(),
            "large {:?}",
            large.rect
        );
        assert!(large.rect.width < plain.rect.width);
    }

    #[test]
    fn a_hidden_title_takes_no_room_and_is_not_drawn() {
        let art = art();
        let hidden = Presentation {
            hide_title: true,
            ..Presentation::default()
        };
        let mut untitled = message("B", 1);
        untitled.title.clear();
        let shown = layout([800, 600], &message("B", 1), &art).unwrap();
        let laid = layout([800, 600], &presented("B", 1, hidden), &art).unwrap();
        let none = layout([800, 600], &untitled, &art).unwrap();
        // Laid out as if it had no title.
        assert_eq!(laid.rect, none.rect);
        assert_eq!(laid.lines, none.lines);
        assert!(laid.rect.height < shown.rect.height);
        // Nothing drawn where the title would go: the frame is the same
        // as the untitled dialog's.
        let m = presented("B", 1, hidden);
        let mut a = Frame::new(800, 600, [0, 0, 0]);
        let mut b = Frame::new(800, 600, [0, 0, 0]);
        draw(&mut a, &art, &m, &laid, None);
        draw(&mut b, &art, &untitled, &none, None);
        assert!(a == b, "a hidden title draws nothing");
    }

    #[test]
    fn a_picture_icon_is_bmp_5000_plus_operand_1() {
        // Icon mode 3 (operand 7 bits 1 to 3) loads `BMP_` 5000 + operand 1
        // from the caller's file; the 5000 to 5024 pictures a tutorial
        // dialog shows are that range.
        let picture = |id: u16, w: u16, h: u16| {
            let mut bmp = Vec::new();
            let row = (usize::from(w) * 3).div_ceil(4) * 4;
            let size = 54 + row * usize::from(h);
            bmp.extend_from_slice(b"BM");
            bmp.extend_from_slice(&(size as u32).to_le_bytes());
            bmp.extend_from_slice(&[0; 4]);
            bmp.extend_from_slice(&54u32.to_le_bytes());
            bmp.extend_from_slice(&40u32.to_le_bytes());
            bmp.extend_from_slice(&i32::from(w).to_le_bytes());
            bmp.extend_from_slice(&i32::from(h).to_le_bytes());
            bmp.extend_from_slice(&1u16.to_le_bytes());
            bmp.extend_from_slice(&24u16.to_le_bytes());
            bmp.extend_from_slice(&[0; 24]);
            bmp.resize(size, 0x40);
            sims_formats::iff::ChunkData {
                tag: *b"BMP_",
                id,
                flags: 0x10,
                label: String::new(),
                data: bmp,
            }
        };
        let bytes = sims_formats::iff::write(&[picture(5000, 3, 2), picture(5024, 5, 4)]).unwrap();
        let iff = Iff::parse(bytes).unwrap();
        let labels = Labels::default();
        let mut operands = [0u8; 8];
        operands[7] = 0x80 | (3 << 1);
        for (n, size) in [(0u8, (3, 2)), (24, (5, 4))] {
            operands[1] = n;
            let m = Message::from_file(&iff, &labels, 3, &operands)
                .unwrap()
                .unwrap();
            let icon = m.icon.expect("picture");
            assert_eq!((icon.width, icon.height), size);
            assert!(!m.presentation.modal);
        }
        // Another icon mode loads no picture.
        operands[7] = 0x80 | (2 << 1);
        operands[1] = 0;
        let m = Message::from_file(&iff, &labels, 3, &operands)
            .unwrap()
            .unwrap();
        assert!(m.icon.is_none());
        // A picture that is not there: none.
        operands[7] = 3 << 1;
        operands[1] = 7;
        let m = Message::from_file(&iff, &labels, 3, &operands)
            .unwrap()
            .unwrap();
        assert!(m.icon.is_none() && m.presentation.modal);
    }

    #[test]
    fn the_title_is_centered_on_the_last_passs_width() {
        // With no icon the title is centered on the dialog's width as the
        // search's last pass left it, not the width it ends at (0x5243b5).
        let laid = layout([800, 600], &message("B", 1), &art()).unwrap();
        assert_eq!(laid.title[0] - laid.rect.x, 106);
        assert_eq!(laid.title[1] - laid.rect.y, 21);
    }

    #[test]
    fn buttons_spread_evenly_across_the_text() {
        // The text is at least 130 a button wide: 390 for three, so the
        // dialog is 432, with gaps of (390 - 300) / 4 = 22 around them.
        let laid = layout([800, 600], &message("B", 3), &art()).unwrap();
        let r = laid.rect;
        assert_eq!(r.width, 432);
        let starts: Vec<i32> = laid.buttons.iter().map(|b| b.x - r.x).collect();
        assert_eq!(starts, [21 + 22, 21 + 22 + 100 + 22, 21 + 22 + 200 + 44]);
        // Two: (260 - 200) / 3 = 20.
        let laid = layout([800, 600], &message("B", 2), &art()).unwrap();
        let starts: Vec<i32> = laid.buttons.iter().map(|b| b.x - laid.rect.x).collect();
        assert_eq!(laid.rect.width, 302);
        assert_eq!(starts, [41, 161]);
        // 18 under the text, and 21 from the bottom.
        for b in &laid.buttons {
            assert_eq!(b.y + b.height, laid.rect.y + laid.rect.height - 21);
        }
    }

    #[test]
    fn lines_go_beside_the_icon_then_under_it() {
        let font = crate::font::tests::font();
        let chars = |t: &str| t.chars().collect::<Vec<char>>();
        // A 2-high line, a band of one line and 1 across: "B " beside
        // (2 wide), then "B B" under it at the full 3.
        let b = text_box(&font, &chars("B B B"), 3, [1, 2]);
        assert_eq!(
            (b.beside, b.below, b.height),
            (vec!["B ".to_owned()], vec!["B B".to_owned()], 4)
        );
        // One line left over that fits beside the icon stays there.
        let b = text_box(&font, &chars("B B"), 3, [1, 2]);
        assert_eq!(b.beside, ["B ", "B"]);
        assert!(b.below.is_empty());
        assert_eq!(b.height, 4);
        // All of it beside: the band's height.
        let b = text_box(&font, &chars("B"), 3, [1, 6]);
        assert_eq!((b.beside.len(), b.height), (1, 6));
        // No text, no icon: nothing.
        assert_eq!(text_box(&font, &[], 3, [0, 0]).height, 0);
    }

    #[test]
    fn the_icons_band_rounds_to_whole_lines() {
        // An icon 10 by 7: it reaches 7 + 18 past the text's top, which is
        // 21 + 2 + 18 down, so 5, which rounds down to 2 lines (4).
        let mut m = message(&vec!["B"; 2000].join(" "), 1);
        m.icon = Some(Image {
            width: 10,
            height: 7,
            rgba: vec![255; 10 * 7 * 4],
        });
        let laid = layout([800, 600], &m, &art()).unwrap();
        let at: Vec<[i32; 2]> = laid
            .lines
            .iter()
            .map(|(_, [x, y])| [x - laid.rect.x, y - laid.rect.y])
            .collect();
        assert_eq!(&at[..3], [[49, 41], [49, 43], [21, 45]]);
        assert_eq!(laid.icon, Some([laid.rect.x + 21, laid.rect.y + 21]));
    }

    #[test]
    fn the_width_is_searched_for_twice_the_height() {
        // A dialog of a 2-high line per `B` 1 wide: the search ends within
        // 20 of where the dialog is twice as wide as tall.
        let text = vec!["B"; 400].join(" ");
        let laid = layout([4000, 3000], &message(&text, 1), &art()).unwrap();
        let r = laid.rect;
        let ratio = f64::from(r.width) / f64::from(r.height);
        assert!((1.8..2.4).contains(&ratio), "{r:?}");
        // A short one grows to it: 21 + 2 + 18 + 2 + 18 + 33 + 21 = 115
        // high, from 172 wide (the 130 one button needs and 42).
        let laid = layout([800, 600], &message("B", 1), &art()).unwrap();
        assert_eq!(laid.rect.height, 115);
        assert!((210..=250).contains(&laid.rect.width), "{:?}", laid.rect);
    }

    #[test]
    fn buttons_at_the_edges_of_i32_do_not_overflow() {
        let art = art();
        let mut frame = Frame::new(40, 40, [0, 0, 0]);
        let layout = Layout {
            caller: 1,
            rect: Rect::new(i32::MAX - 5, i32::MIN, i32::MAX, 10),
            icon: None,
            title: [0, 0],
            lines: Vec::new(),
            entry: None,
            secondary_entry: None,
            choices: Vec::new(),
            buttons: vec![
                Rect::new(i32::MAX - 5, i32::MAX - 2, i32::MAX, 33),
                Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX),
                Rect::new(-50, 0, 100, 33),
            ],
        };
        draw(
            &mut frame,
            &art,
            &message("", 3),
            &layout,
            Some([i32::MAX, i32::MAX]),
        );
        assert_eq!(frame.pixel(10, 10), Some([255, 255, 255]));
    }

    #[test]
    fn labels_count_from_one() {
        let labels = Labels::new(vec!["OK".into(), "Cancel".into()]);
        assert_eq!(labels.get(1), "OK");
        assert_eq!(labels.get(0), MISSING);
        assert_eq!(labels.get(9), MISSING);
    }

    #[test]
    fn a_press_answers_with_the_button_under_it() {
        let layout = Layout {
            caller: 15,
            rect: Rect::new(0, 0, 300, 200),
            icon: None,
            title: [0, 0],
            lines: Vec::new(),
            entry: None,
            secondary_entry: None,
            choices: Vec::new(),
            buttons: vec![Rect::new(10, 150, 100, 33), Rect::new(128, 150, 100, 33)],
        };
        assert_eq!(
            press(&layout, [130, 160]),
            Some(Command::AnswerDialog {
                caller: 15,
                button: 1
            })
        );
        assert_eq!(press(&layout, [5, 5]), None);
    }

    #[test]
    fn initial_text_selection_replaces_on_first_key_and_draws_generic_frame() {
        let mut msg = Message::prompt("Name", "Enter name:", ENTRY_START, vec!["OK".into()])
            .with_frame(FrameStyle::Generic);
        let mut state = DialogState::for_message(&msg);
        assert_eq!(state.selection, Some((0, ENTRY_START.len())));

        let mut art = art();
        // `FrameStyle::Generic` (`cTSWinGenDlg`) requests slot 5 (`0x5e5441`),
        // which binds to `PopupInfoTiles.bmp` (`3008`, `0x4efe3b..0x4efe59`).
        art.insert(
            BACKGROUND,
            Image {
                width: 36,
                height: 36,
                rgba: [0x20, 0x40, 0x60, 255].repeat(36 * 36),
            },
        );
        let laid = layout([800, 600], &msg, &art).unwrap();
        let mut frame = Frame::new(800, 600, [0, 0, 0]);
        draw_with_state(&mut frame, &art, &msg, &laid, None, &state);
        assert_eq!(
            frame.pixel(laid.rect.x, laid.rect.y),
            Some([0x20, 0x40, 0x60])
        );

        // `Home` and `End` MUST clear the initial selection even when the caret
        // moves (`0x5f2c13`), so typing after `Home` prepends instead of replacing.
        let mut home_msg = msg.clone();
        let mut home_state = DialogState::for_message(&home_msg);
        assert!(home_state.home(&home_msg));
        assert_eq!(home_state.selection, None);
        assert_eq!(home_state.caret, Some(0));
        assert!(home_state.insert(&mut home_msg, 'X'));
        assert_eq!(home_msg.entry.as_deref(), Some("XHello world"));

        let mut end_msg = msg.clone();
        let mut end_state = DialogState::for_message(&end_msg);
        assert!(end_state.end(&end_msg));
        assert_eq!(end_state.selection, None);
        assert!(end_state.insert(&mut end_msg, '!'));
        assert_eq!(end_msg.entry.as_deref(), Some("Hello world!"));

        // First typed character replaces the entire initial selection (`0x5f462f`).
        assert!(state.insert(&mut msg, 'B'));
        assert_eq!(msg.entry.as_deref(), Some("B"));
        assert_eq!(state.selection, None);
        assert_eq!(state.caret, Some(1));

        // Backspace on an active selection clears the selected span.
        state.selection = Some((0, 1));
        assert!(state.backspace(&mut msg));
        assert_eq!(msg.entry.as_deref(), Some(""));
        assert_eq!(state.selection, None);
        assert_eq!(state.caret, Some(0));
    }

    #[test]
    fn held_dialog_button_only_draws_pressed_while_pointer_is_inside() {
        let msg = Message::notice("Title", "Body", "OK");
        let mut art = art();
        // 4 distinct 20x33 button cells (cells 0..4 colored [10, 20, 30, 40]).
        let mut rgba = Vec::with_capacity(80 * 33 * 4);
        for _y in 0..33 {
            for cell in 0..4u8 {
                let v = (cell + 1) * 10;
                for _x in 0..20 {
                    rgba.extend_from_slice(&[v, 0, 0, 255]);
                }
            }
        }
        art.insert(
            BUTTON,
            Image {
                width: 80,
                height: 33,
                rgba,
            },
        );
        let laid = layout([800, 600], &msg, &art).unwrap();
        let btn = laid.buttons[0];
        let state = DialogState {
            pressed_button: Some(0),
            ..DialogState::default()
        };

        // Pointer inside button -> cell 1 (pressed, r=20).
        let mut inside = Frame::new(800, 600, [0, 0, 0]);
        draw_with_state(
            &mut inside,
            &art,
            &msg,
            &laid,
            Some([btn.x + 2, btn.y + 2]),
            &state,
        );
        assert_eq!(inside.pixel(btn.x + 1, btn.y + 1), Some([20, 0, 0]));

        // Pointer outside button -> cell 0 (normal, r=10).
        let mut outside = Frame::new(800, 600, [0, 0, 0]);
        draw_with_state(&mut outside, &art, &msg, &laid, Some([0, 0]), &state);
        assert_eq!(outside.pixel(btn.x + 1, btn.y + 1), Some([10, 0, 0]));

        // Pointer left window (`None`) -> cell 0 (normal, r=10).
        let mut left = Frame::new(800, 600, [0, 0, 0]);
        draw_with_state(&mut left, &art, &msg, &laid, None, &state);
        assert_eq!(left.pixel(btn.x + 1, btn.y + 1), Some([10, 0, 0]));
    }

    /// `0x524603` -> `0x5df45d`: an opaque sheet's corners land unblended,
    /// pixel for pixel, at the rect's four corners.
    #[test]
    fn the_nine_slice_copies_its_corners_exactly() {
        let mut rgba = Vec::new();
        for y in 0..9u8 {
            for x in 0..9u8 {
                rgba.extend_from_slice(&[x * 20, y * 20, 7, 255]);
            }
        }
        let sheet = Image {
            width: 9,
            height: 9,
            rgba,
        };
        let rect = Rect::new(5, 4, 20, 14);
        let mut frame = Frame::new(32, 24, [255, 255, 255]);
        draw_nine_slice(&mut frame, &sheet, rect);
        for (sx, sy, x, y) in [
            (0, 0, 5, 4),
            (2, 2, 7, 6),
            (8, 0, 24, 4),
            (6, 2, 22, 6),
            (0, 8, 5, 17),
            (8, 8, 24, 17),
            (6, 6, 22, 15),
        ] {
            let p = sheet.pixel(sx, sy).unwrap();
            assert_eq!(frame.pixel(x, y), Some([p[0], p[1], p[2]]), "({sx},{sy})");
        }
        // Nothing outside the rect.
        assert_eq!(frame.pixel(4, 4), Some([255, 255, 255]));
        assert_eq!(frame.pixel(25, 17), Some([255, 255, 255]));
    }

    #[test]
    fn draw_nine_slice_alpha_and_dialog_fade_state_blend_corners_cleanly() {
        let mut fade = DialogFadeState::hidden();
        assert_eq!(fade.alpha(0), 0);
        assert!(!fade.is_animating(0));
        fade.fade_to(1.0, 100, 200);
        assert!(fade.is_animating(100));
        assert_eq!(fade.alpha(100), 0);
        assert_eq!(fade.alpha(200), 128);
        assert_eq!(fade.alpha(300), 255);
        assert!(!fade.is_animating(300));
        fade.fade_to(0.0, 400, 200);
        assert_eq!(fade.alpha(500), 128);
        assert_eq!(fade.alpha(600), 0);
        assert!(!fade.is_animating(600));

        // 36x36 nine-slice with corner pixel [200, 100, 50, 128] and opaque fill [200, 100, 50, 255].
        let mut rgba = [200, 100, 50, 255].repeat(36 * 36);
        rgba[3] = 128; // top-left corner half-alpha
        let sheet = Image {
            width: 36,
            height: 36,
            rgba,
        };
        let mut frame = Frame::new(60, 60, [0, 0, 0]);
        draw_nine_slice_alpha(&mut frame, &sheet, Rect::new(10, 10, 40, 40), 128);
        let corner = frame.pixel(10, 10).unwrap();
        let center = frame.pixel(25, 25).unwrap();
        // Corner combines sheet alpha (128) with global alpha (128) -> ~64/255.
        assert!(corner[0] > 0 && corner[0] < center[0]);
        assert!(center[0] > 80 && center[0] < 120);

        // `draw_with_state_alpha` at 0 is a no-op and at 255 matches `draw_with_state`.
        let msg = Message::notice("Title", "Body", "OK");
        let art = art();
        let laid = layout([800, 600], &msg, &art).unwrap();
        let state = DialogState::default();
        let mut f0 = Frame::new(800, 600, [10, 20, 30]);
        draw_with_state_alpha(&mut f0, &art, &msg, &laid, None, &state, 0);
        assert_eq!(
            f0.pixel(laid.rect.x + 15, laid.rect.y + 15),
            Some([10, 20, 30])
        );
        let mut f255 = Frame::new(800, 600, [10, 20, 30]);
        let mut direct = Frame::new(800, 600, [10, 20, 30]);
        draw_with_state_alpha(&mut f255, &art, &msg, &laid, None, &state, 255);
        draw_with_state(&mut direct, &art, &msg, &laid, None, &state);
        assert_eq!(f255.rgb(), direct.rgb());
    }

    #[test]
    fn token_parsers_and_formatters_handle_edge_cases() {
        assert_eq!(parse_token_numbers(b"$Local:3:12x", 6), (3, 12, 11));
        assert_eq!(parse_token_numbers(b"$Local:0!", 6), (0, -1, 8));
        assert_eq!(parse_token_numbers(b"$Local ", 6), (-1, -1, 6));
        assert_eq!(format_hour(0), "12:00 am");
        assert_eq!(format_hour(9), " 9:00 am");
        assert_eq!(format_hour(12), "12:00 pm");
        assert_eq!(format_hour(13), " 1:00 pm");
        assert_eq!(format_hour(23), "11:00 pm");
        // Replacement containing the token itself must not loop.
        assert_eq!(
            replace_token_safe("Hi $Me and $Me!", "$Me", "$Me$"),
            "Hi $Me$ and $Me$!"
        );
    }

    #[test]
    fn save_card_description_uses_black_fill_white_text_and_no_focus_outline() {
        let msg = Message::save_card(
            "Maple House",
            "A bright cottage",
            None,
            vec!["OK".into()],
            None,
        );
        let art = Art::clean_room_procedural();
        let laid = layout([800, 600], &msg, &art).expect("save card layout");
        let desc_rect = laid.secondary_entry.expect("description field");
        let mut state = DialogState::for_message(&msg);
        assert!(state.switch_field(&msg));
        assert_eq!(state.active_field, 1);
        state.selection = None;
        state.focused = true;
        state.caret_visible = true;

        let mut frame = Frame::new(800, 600, [10, 20, 30]);
        draw_with_state(&mut frame, &art, &msg, &laid, None, &state);

        // Native `0x50db85` + `0x50dc29` + `0x50dc45`: black fill `[0, 0, 0]`
        // and no focus outline (`outline = false`), so border pixels stay black.
        assert_eq!(frame.pixel(desc_rect.x, desc_rect.y), Some([0, 0, 0]));
        assert_eq!(
            frame.pixel(
                desc_rect.x + desc_rect.width - 1,
                desc_rect.y + desc_rect.height - 1
            ),
            Some([0, 0, 0])
        );
        // White text/caret pixels `[255, 255, 255]` (`[0x6f2a98]`) drawn inside.
        let white_pixels = (desc_rect.y..desc_rect.y + desc_rect.height)
            .flat_map(|y| (desc_rect.x..desc_rect.x + desc_rect.width).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) == Some([255, 255, 255]))
            .count();
        assert!(
            white_pixels > 10,
            "Save Card description should draw white ink on black fill"
        );
    }

    /// Builds a clean-room synthetic `STR#` / `CTSS` version -3 chunk from `(language, text)` pairs.
    fn synthetic_str_table(entries: &[(u8, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(-3i16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for &(lang, text) in entries {
            out.push(lang);
            out.extend_from_slice(text.as_bytes());
            out.push(0);
            out.push(0); // empty comment
        }
        out
    }

    /// Builds a minimal synthetic `OBJD` payload with `guid`, `kind`, and `ctss_id`.
    fn synthetic_objd(guid: u32, kind: u16, ctss_id: u16) -> Vec<u8> {
        let mut data = vec![0u8; 0x60];
        data[0x12..0x14].copy_from_slice(&kind.to_le_bytes());
        data[0x1e..0x22].copy_from_slice(&guid.to_le_bytes());
        data[0x52..0x54].copy_from_slice(&ctss_id.to_le_bytes());
        data
    }

    /// Builds an in-memory `Index` + `Catalog` from `(filename, iff_bytes)` pairs
    /// without touching the filesystem.
    fn synthetic_catalog(files: &[(&str, Vec<u8>)]) -> (Index, Catalog) {
        let mut map = std::collections::BTreeMap::new();
        for (name, bytes) in files {
            map.insert((*name).to_owned(), bytes.clone());
        }
        let mut index = Index {
            root: std::path::PathBuf::new(),
            mounts: Vec::new(),
            resources: Vec::new(),
            diagnostics: Vec::new(),
        };
        index.add_character_files(&map).expect("inline index");
        let mut objects = Vec::new();
        let mut by_guid = std::collections::BTreeMap::new();
        for (res_idx, res) in index.resources.iter().enumerate() {
            let iff = Iff::parse(res.read().expect("read inline")).expect("parse inline iff");
            for chunk in &iff.chunks {
                if &chunk.tag == b"OBJD" {
                    let data = iff.data(chunk);
                    let kind = u16::from_le_bytes([data[0x12], data[0x13]]);
                    let guid = u32::from_le_bytes([data[0x1e], data[0x1f], data[0x20], data[0x21]]);
                    let slot = objects.len();
                    objects.push(sims_content::Object {
                        guid,
                        resource: res_idx,
                        chunk: chunk.id,
                        kind,
                        master: 0,
                    });
                    by_guid.insert(guid, slot);
                }
            }
        }
        let catalog = Catalog {
            global: 0,
            objects,
            by_guid,
            semi_globals: std::collections::BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        (index, catalog)
    }

    #[allow(clippy::too_many_arguments)]
    fn synthetic_person_obj(
        id: u16,
        guid: u32,
        neighbor_id: i16,
        career: i16,
        level: i16,
        female: bool,
        stack_object: i16,
        locals: Vec<i16>,
        code_owner_type: i16,
    ) -> sims_sim::Object {
        let mut obj = crate::house::tests::object(id, guid, 0, 0);
        let mut data = vec![0i16; 88];
        data[31] = neighbor_id;
        data[56] = career;
        data[57] = level;
        data[65] = i16::from(female);
        let idle = sims_formats::saved_objects::Interaction {
            join: 0,
            uid: 0,
            caller: 0,
            target: 0,
            icon: 0,
            table_index: -1,
            args: [0; 4],
            priority: 0,
            action: 0,
            attenuation: 0.0,
            flags: 0,
        };
        obj.person = Some(Box::new(sims_formats::saved_objects::Person {
            animation_events: 0,
            engaged: 0,
            appearance: Default::default(),
            accessories: Vec::new(),
            animations: Default::default(),
            routing_state: 0,
            floats: [0.0; 9],
            previous_motives: [0.0; 16],
            motives: [0.0; 16],
            data,
            routing_frames: 0,
            active: idle.clone(),
            last: idle,
            queue: Vec::new(),
            object_uses: Vec::new(),
            motive_deltas: Vec::new(),
        }));
        obj.stack.push(sims_formats::saved_objects::Frame {
            stack_object,
            tree: 4096,
            node: 0,
            parameters: Default::default(),
            locals: locals.into(),
            primitive_state: 0,
            code_owner_type,
        });
        obj
    }

    #[test]
    fn format_dialog_text_matches_191_all_passes_order_empty_strings_and_portraits() {
        const GUID_CALLER: u32 = 0x1100_0001;
        const GUID_PROP: u32 = 0x1100_0002;
        const GUID_TOKEN: u32 = 0x1100_0003;
        const GUID_LEGACY_CATS: u32 = 0x1100_0004;
        const GUID_EMPTY_DESC: u32 = 0x1100_0005;
        const GUID_NEIGHBOR_A: u32 = 0x1100_0006;
        const GUID_NEIGHBOR_B: u32 = 0x1100_0007;
        const GUID_UNLISTED: u32 = 0x1100_0008;
        const GUID_MADE: u32 = 0x1100_0099;

        let make_iff = |chunks: &[sims_formats::iff::ChunkData]| {
            sims_formats::iff::write(chunks).expect("write iff")
        };
        let chunk =
            |tag: [u8; 4], id: u16, label: &str, data: Vec<u8>| sims_formats::iff::ChunkData {
                tag,
                id,
                flags: 0x10,
                label: label.to_owned(),
                data,
            };

        // Caller person file also serves as code owner with a multi-run STR# 301
        // (testing 1.91 loader order: second US English run inserts at the front!).
        let caller_iff = make_iff(&[
            chunk(
                *b"OBJD",
                100,
                "caller_obj",
                synthetic_objd(GUID_CALLER, 2, 200),
            ),
            chunk(
                *b"CTSS",
                200,
                "",
                synthetic_str_table(&[(1, "River"), (1, "Traveler bio")]),
            ),
            chunk(
                *b"STR#",
                STRINGS,
                "",
                synthetic_str_table(&[
                    (1, "OLD_1"),
                    (2, "NON_US"),
                    (1, "Btn:$TokenNameLocal:0"),
                    (1, "Title:$CatalogLocal:1|$FameTitleLocal:2|$Grade:3"),
                    (1, "Body:$Object/$NeighborLocal:4/$JobOffer/$JobDesc/$Job"),
                    (1, "gz 17"),
                ]),
            ),
        ]);
        // Prop object with CTSS name + description.
        let prop_iff = make_iff(&[
            chunk(*b"OBJD", 101, "prop_obj", synthetic_objd(GUID_PROP, 4, 201)),
            chunk(
                *b"CTSS",
                201,
                "",
                synthetic_str_table(&[(1, "Stone Lantern"), (1, "Warm glow on dusk paths.")]),
            ),
        ]);
        // Inventory token object.
        let token_iff = make_iff(&[
            chunk(
                *b"OBJD",
                102,
                "token_obj",
                synthetic_objd(GUID_TOKEN, 4, 202),
            ),
            chunk(
                *b"CTSS",
                202,
                "",
                synthetic_str_table(&[(1, "Pocket Compass"), (1, "Points north.")]),
            ),
        ]);
        // Legacy CATS object: first C-string is description, second is name (`0x40631f..0x406352`).
        let legacy_iff = make_iff(&[
            chunk(
                *b"OBJD",
                103,
                "legacy_obj",
                synthetic_objd(GUID_LEGACY_CATS, 4, 203),
            ),
            chunk(
                *b"CATS",
                203,
                "",
                b"Legacy description.\0Legacy Name\0".to_vec(),
            ),
        ]);
        // Object with name and empty description (writes `""` for `$CatalogLocal`).
        let empty_desc_iff = make_iff(&[
            chunk(
                *b"OBJD",
                104,
                "empty_desc_obj",
                synthetic_objd(GUID_EMPTY_DESC, 4, 204),
            ),
            chunk(
                *b"CTSS",
                204,
                "",
                synthetic_str_table(&[(1, "Plain Crate"), (1, "")]),
            ),
        ]);
        // Two listed neighbors (OBJD kind 2) and one non-person object (kind 4).
        let neighbor_a_iff = make_iff(&[
            chunk(
                *b"OBJD",
                105,
                "nb_a",
                synthetic_objd(GUID_NEIGHBOR_A, 2, 205),
            ),
            chunk(*b"CTSS", 205, "", synthetic_str_table(&[(1, "Sage")])),
        ]);
        let neighbor_b_iff = make_iff(&[
            chunk(
                *b"OBJD",
                106,
                "nb_b",
                synthetic_objd(GUID_NEIGHBOR_B, 2, 206),
            ),
            chunk(*b"CTSS", 206, "", synthetic_str_table(&[(1, "Pine")])),
        ]);
        let unlisted_iff = make_iff(&[
            chunk(
                *b"OBJD",
                107,
                "unlisted",
                synthetic_objd(GUID_UNLISTED, 4, 207),
            ),
            chunk(*b"CTSS", 207, "", synthetic_str_table(&[(1, "Statue")])),
        ]);

        let (index, catalog) = synthetic_catalog(&[
            ("caller.iff", caller_iff),
            ("prop.iff", prop_iff),
            ("token.iff", token_iff),
            ("legacy.iff", legacy_iff),
            ("empty_desc.iff", empty_desc_iff),
            ("nb_a.iff", neighbor_a_iff),
            ("nb_b.iff", neighbor_b_iff),
            ("unlisted.iff", unlisted_iff),
        ]);

        let mut world = World::empty();
        world.types.insert(1, GUID_CALLER);
        // Objects: 10 = caller (female, career 1 level 0), 20 = prop (attrs=[30, 77]),
        // 30 = legacy CATS, 40 = empty desc, 50 = runtime-made character.
        let mut prop = crate::house::tests::object(20, GUID_PROP, 0, 0);
        prop.attributes = vec![30, 77];
        world.objects.insert(20, prop);
        world
            .objects
            .insert(30, crate::house::tests::object(30, GUID_LEGACY_CATS, 0, 0));
        world
            .objects
            .insert(40, crate::house::tests::object(40, GUID_EMPTY_DESC, 0, 0));
        world
            .objects
            .insert(50, crate::house::tests::object(50, GUID_MADE, 0, 0));
        world.characters.made.insert(
            GUID_MADE,
            sims_sim::characters::Character {
                template: GUID_CALLER,
                file: 1,
                strings: Default::default(),
            },
        );

        // Neighbors: slot 1 = caller (id 1), slot 2 = Sage (id 2, fam 7),
        // slot 3 = Pine (id 3, fam 8), slot 4 = unlisted non-person (id 4).
        let make_nb = |id: i16, guid: u32, fam: i16| {
            let mut data = vec![0i16; 88];
            data[61] = fam;
            sims_sim::neighbors::Neighbor {
                id,
                guid,
                revision: 0,
                friends: 0,
                stale: false,
                data,
                relationships: Vec::new(),
            }
        };
        world.neighbors.slots = vec![
            Some(make_nb(1, GUID_CALLER, 7)),
            Some(make_nb(2, GUID_NEIGHBOR_A, 7)),
            Some(make_nb(3, GUID_NEIGHBOR_B, 8)),
            Some(make_nb(4, GUID_UNLISTED, 7)),
        ];
        // Caller's inventory (neighbor 1): item 0 = Pocket Compass.
        world
            .neighbors
            .inventories
            .push(sims_sim::neighbors::Inventory {
                neighbor: 1,
                items: vec![sims_sim::neighbors::Item {
                    kind: 0,
                    guid: GUID_TOKEN,
                    count: 1,
                }],
            });

        // Locals:
        // [0] = 0 (inventory slot 0 -> Pocket Compass)
        // [1] = 20 (prop -> "Warm glow on dusk paths.")
        // [2] = 1 (fame rank 1 -> "Tier 1")
        // [3] = 7 (family id 7 -> assets 4200; also grade index 3 -> out of table -> "")
        // [4] = 2 (neighbor 2 -> Sage)
        // [5] = 4 (unlisted neighbor 4 -> breaks $NeighborLocal!)
        // [6] = 3 (neighbor 3 -> Pine)
        // [7] = 30 (legacy CATS object)
        // [8] = 40 (empty desc object)
        // [9] = 99 (out-of-range fame rank -> "")
        // [10] = 50 (made character object)
        // [11] = 2 (career 2)
        // [12] = 0 (level 0)
        // [13] = 0 (career 0 for stored-level test)
        let locals = vec![0, 20, 1, 7, 2, 4, 3, 30, 40, 99, 50, 2, 0, 0];
        let caller = synthetic_person_obj(10, GUID_CALLER, 1, 1, 0, true, 20, locals, 1);
        world.objects.insert(10, caller);

        let mut careers = Careers::default();
        let make_level = |carr_title: &str| sims_formats::career::Level {
            values: [0; 21],
            strings: [
                carr_title.to_owned(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ],
        };
        careers.insert(0, vec![make_level("Zero L0"), make_level("Zero L1")]);
        careers.insert(1, vec![make_level("C1 L0"), make_level("C1 L1")]);
        careers.insert_offers(1, ["Offer M".into(), "Offer F".into()]);
        careers.insert_titles(
            1,
            vec![
                ["Lead M".into(), "Lead F".into()],
                ["Chief M".into(), "Chief F".into()],
            ],
        );
        careers.insert_descriptions(1, vec!["Sort forms.".into(), String::new()]);
        // Career 2: male-only offer, no STR# title table (falls back to CARR strings[0]).
        careers.insert(2, vec![make_level("Carr Fallback")]);
        careers.insert_offers(2, ["Male Only Offer".into(), String::new()]);
        careers.insert_grades(vec!["A+".into(), "A".into(), "B".into()]);

        let fame_panel: Vec<String> = std::iter::once("Fame".to_owned())
            .chain((0..=10).map(|i| format!("Tier {i}")))
            .collect();
        let fame = Fame::from_tables(&fame_panel, &[], &[], &[]);

        let mut families = std::collections::BTreeMap::new();
        families.insert(
            7,
            FamilyInfo {
                name: "Cedar".into(),
                assets: 4200,
            },
        );
        families.insert(
            8,
            FamilyInfo {
                name: String::new(),
                assets: 100,
            },
        );
        let mut char_names = std::collections::BTreeMap::new();
        char_names.insert(GUID_MADE, "Acorn".into());

        let ctx = DialogContext {
            character_names: Some(&char_names),
            careers: Some(&careers),
            fame: Some(&fame),
            families: Some(&families),
            ..Default::default()
        };

        // 1. `$TokenNameLocal`, `$CatalogLocal` (CTSS, CATS, empty desc), `$NameAttrib`, `$Attrib`, `$NameLocal` (including made character).
        assert_eq!(
            format_text(
                "tok=$TokenNameLocal:0 miss=$TokenNameLocal:9 cat=$CatalogLocal:1 cats=$CatalogLocal:7 empty=$CatalogLocal:8 na=$NameAttrib:0 a=$Attrib:1 nl=$NameLocal:7 made=$NameLocal:10",
                10,
                &world,
                &index,
                &catalog,
                &ctx,
            ),
            "tok=Pocket Compass miss=$TokenNameLocal:9 cat=Warm glow on dusk paths. cats=Legacy description. empty= na=Legacy Name a=77 nl=Legacy Name made=Acorn"
        );

        // 2. `$FameTitleLocal` & `$Grade`: out-of-range values write `""` (not raw token or level 1);
        //    adjacent empty `$Grade:3$Grade:0` follows 1.91 `inc` rescanning (`0x44c8b6`).
        assert_eq!(
            format_text(
                "f1=$FameTitleLocal:2 fbad=$FameTitleLocal:9 fout=$FameTitleLocal:99 g0=$Grade:0 gpast=$Grade:3 gout=$Grade:99 adj=$Grade:3$Grade:0",
                10,
                &world,
                &index,
                &catalog,
                &ctx,
            ),
            "f1=Tier 1 fbad= fout=$FameTitleLocal:99 g0=A+ gpast= gout=$Grade:99 adj=$Grade:0"
        );
        // Even with `fame: None` and `careers: None`, in-range `$FameTitleLocal` and `$Grade` replace with `""`.
        let empty_ctx = DialogContext::default();
        assert_eq!(
            format_text(
                "[$FameTitleLocal:2][$Grade:0]",
                10,
                &world,
                &index,
                &catalog,
                &empty_ctx,
            ),
            "[][]"
        );

        // 3. `$JobOffer` (female vs male fallback, never falls back to title), `$JobDesc` (empty writes `""`),
        //    `$Job` (female title, CARR strings[0] fallback, and out-of-range dual suffixes reusing `stored_level` on career 0).
        assert_eq!(
            format_text(
                "off=$JobOffer off2=$JobOffer:11:12 desc=$JobDesc job=$Job job2=$Job:11:12 reuse=$Job:99:99",
                10,
                &world,
                &index,
                &catalog,
                &ctx,
            ),
            "off=Offer F off2=Male Only Offer desc=Sort forms. job=Lead F job2=Carr Fallback reuse=Zero L0"
        );
        // Career with empty offer replaces `$JobOffer` with `""` on a valid
        // career/level (`0x4035d0`, `0x44cab9`), never leaking into `$Job`;
        // an invalid career/level leaves `$JobOffer` / `$JobDesc` intact for
        // Pass 18 (`$Job`) to match when the caller has a valid career.
        let mut no_offer_careers = careers.clone();
        no_offer_careers.insert_offers(1, [String::new(), String::new()]);
        let no_offer_ctx = DialogContext {
            careers: Some(&no_offer_careers),
            ..Default::default()
        };
        assert_eq!(
            format_text(
                "[$JobOffer]|$JobOffer:1:1|$JobDesc:1:1",
                10,
                &world,
                &index,
                &catalog,
                &no_offer_ctx
            ),
            "[]|Lead FOffer:1:1|Lead FDesc:1:1"
        );
        let mut unemployed_world = world.clone();
        unemployed_world
            .objects
            .get_mut(&10)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[56] = 0;
        assert_eq!(
            format_text(
                "$JobOffer:11:12|$JobDesc:1:1",
                10,
                &unemployed_world,
                &index,
                &catalog,
                &no_offer_ctx,
            ),
            "Male Only Offer|Zero L0Desc:1:1"
        );
        // With no career 0 and unemployed caller, invalid `$JobOffer` and `$JobDesc` stay literal.
        let mut no_zero_careers = no_offer_careers.clone();
        no_zero_careers.insert(0, Vec::new());
        let no_zero_ctx = DialogContext {
            careers: Some(&no_zero_careers),
            ..Default::default()
        };
        assert_eq!(
            format_text(
                "$JobOffer|$JobDesc:1:1",
                10,
                &unemployed_world,
                &index,
                &catalog,
                &no_zero_ctx,
            ),
            "$JobOffer|$JobDesc:1:1"
        );
        // Level 1 of career 1 has empty description: `$JobDesc` replaces it with `""`.
        let mut level1_world = world.clone();
        level1_world
            .objects
            .get_mut(&10)
            .unwrap()
            .person
            .as_mut()
            .unwrap()
            .data[57] = 1;
        assert_eq!(
            format_text(
                "[$JobDesc][$Job]",
                10,
                &level1_world,
                &index,
                &catalog,
                &ctx
            ),
            "[][Chief F]"
        );

        // 4. `$NeighborLocal` joins catalog name + `" " + family.name` (`0x4e9c46`),
        //    does NOT write `portrait_guid`, breaks on unlisted person (`0x44c616`),
        //    and leaves later `$NeighborLocal` tokens intact (where `$Neighbor` can
        //    match if stack_object is a neighbor).
        let mut portrait = None;
        let out = format_dialog_text(
            "$NeighborLocal:4|$NeighborLocal:5|$NeighborLocal:6",
            10,
            &world,
            &index,
            &catalog,
            None,
            Some(&char_names),
            Some(&careers),
            Some(&fame),
            Some(&families),
            &mut portrait,
        );
        assert_eq!(out, "Sage Cedar|$NeighborLocal:5|$NeighborLocal:6");
        assert_eq!(
            portrait, None,
            "$NeighborLocal must NOT write portrait_guid (0x44c590)"
        );
        // Without a matching family in `families`, `$NeighborLocal` omits the surname;
        // with an empty surname in `families` (`fam 8`), `0x4e9d26` still appends `' '`.
        let no_fam_ctx = DialogContext {
            character_names: Some(&char_names),
            ..Default::default()
        };
        assert_eq!(
            format_text(
                "$NeighborLocal:4",
                10,
                &world,
                &index,
                &catalog,
                &no_fam_ctx
            ),
            "Sage"
        );
        assert_eq!(
            format_text("[$NeighborLocal:6]", 10, &world, &index, &catalog, &ctx),
            "[Pine ]"
        );

        // `$Object` writes portrait_guid, and `$Neighbor` overwrites it when stack_object is a neighbor.
        let mut nb_stack_world = world.clone();
        nb_stack_world.objects.get_mut(&10).unwrap().stack[0].stack_object = 2;
        // Also insert an object with ID 2 so BOTH `$Object` and `$Neighbor` match!
        nb_stack_world
            .objects
            .insert(2, crate::house::tests::object(2, GUID_PROP, 0, 0));
        let mut portrait = None;
        let out = format_dialog_text(
            "fam=$Family assets=$FamilyAssets:3 left=$FamilyAssets:99 obj=$Object nb=$Neighbor",
            10,
            &nb_stack_world,
            &index,
            &catalog,
            None,
            Some(&char_names),
            Some(&careers),
            Some(&fame),
            Some(&families),
            &mut portrait,
        );
        assert_eq!(
            out,
            "fam=Cedar assets=4200 left=CedarAssets:99 obj=Stone Lantern nb=Sage"
        );
        assert_eq!(
            portrait,
            Some(GUID_NEIGHBOR_A),
            "$Neighbor runs after $Object and wins portrait_guid"
        );

        // Empty family name still replaces `$Family` with `""`.
        nb_stack_world.objects.get_mut(&10).unwrap().stack[0].stack_object = 3;
        assert_eq!(
            format_text("[$Family]", 10, &nb_stack_world, &index, &catalog, &ctx),
            "[]"
        );

        // 5. Pass-order chaining (`$Me` expanding to `$Local:0` is expanded by Pass 5) + `never_ends` loop guard.
        let mut chain_names = std::collections::BTreeMap::new();
        chain_names.insert(GUID_CALLER, "Val=$Local:1".into());
        let chain_ctx = DialogContext {
            character_names: Some(&chain_names),
            ..Default::default()
        };
        assert_eq!(
            format_text("$Me", 10, &world, &index, &catalog, &chain_ctx),
            "Val=20"
        );
        let mut self_ref_names = std::collections::BTreeMap::new();
        self_ref_names.insert(GUID_CALLER, "loop_$Me".into());
        let self_ref_ctx = DialogContext {
            character_names: Some(&self_ref_names),
            ..Default::default()
        };
        assert_eq!(
            format_text("$Me!", 10, &world, &index, &catalog, &self_ref_ctx),
            "loop_$Me!"
        );

        // 6. Full `Message::read_with_context`: multi-run STR# 301 loader order,
        //    button -> title -> body formatting, and icon mode 4 (`gz 17`).
        let mut art = art();
        art.insert(
            17,
            Image {
                width: 16,
                height: 4,
                rgba: vec![200; 16 * 4 * 4],
            },
        );
        let mut msg_ctx = DialogContext {
            character_names: Some(&char_names),
            art: Some(&art),
            careers: Some(&careers),
            fame: Some(&fame),
            families: Some(&families),
            ..Default::default()
        };
        // STR# 301 loaded_order puts the second US English run first:
        // [0] = "Btn:$TokenNameLocal:0" (op3 = 1)
        // [1] = "Title:$CatalogLocal:1|$FameTitleLocal:2|$Grade:3" (op6 = 2)
        // [2] = "Body:$Object/$NeighborLocal:4/$JobOffer/$JobDesc/$Job" (op2 = 3)
        // [3] = "gz 17" (op1 = 4, icon mode 4)
        let record = Dialog {
            caller: 10,
            operands: [0, 4, 3, 1, 0, 0, 2, 4 << 1],
            status: 0,
        };
        let labels = Labels::new(vec!["OK".into()]);
        let msg =
            Message::read_with_context(&world, &index, &catalog, &labels, &record, &mut msg_ctx)
                .expect("read_with_context")
                .expect("dialog message");
        assert_eq!(msg.buttons, vec!["Btn:Pocket Compass"]);
        assert_eq!(msg.title, "Title:Warm glow on dusk paths.|Tier 1|");
        assert_eq!(
            msg.text,
            "Body:Stone Lantern/Sage Cedar/Offer F/Sort forms./Lead F"
        );
        assert_eq!(
            msg.icon.as_ref().map(|i| (i.width, i.height)),
            Some((4, 4)),
            "mode 4 `gz 17` crops first quarter of 16x4 strip"
        );

        // 7. Runtime-made character as frame `code_owner_type` resolves through
        //    `world.characters.definition(guid)` (`Message::read_with_context` does
        //    not drop the dialog while the VM waits on it).
        let mut made_owner_world = world.clone();
        made_owner_world.types.insert(2, GUID_MADE);
        made_owner_world.objects.get_mut(&10).unwrap().stack[0].code_owner_type = 2;
        let made_msg = Message::read_with_context(
            &made_owner_world,
            &index,
            &catalog,
            &labels,
            &record,
            &mut msg_ctx,
        )
        .expect("read_with_context for made code owner")
        .expect("modal owned by runtime-made character must still render");
        assert_eq!(made_msg.buttons, vec!["Btn:Pocket Compass"]);
        assert_eq!(
            made_msg.text,
            "Body:Stone Lantern/Sage Cedar/Offer F/Sort forms./Lead F"
        );

        // 8. Legacy `\0CST 301` fallback (`0x4702c7`, `0x470178..0x470209`) works
        //    for buttons, title, body, AND icon mode 4.
        let cst_iff = make_iff(&[
            chunk(*b"OBJD", 108, "cst_obj", synthetic_objd(0x1100_0009, 4, 0)),
            chunk(
                *b"\0CST",
                STRINGS,
                "",
                b"^OK $Local:0\0tail^^Title $Me^^Body $Object^^gz 17\0padding^".to_vec(),
            ),
        ]);
        let (cst_index, cst_catalog) = synthetic_catalog(&[
            ("cst.iff", cst_iff),
            (
                "prop.iff",
                make_iff(&[
                    chunk(*b"OBJD", 101, "prop_obj", synthetic_objd(GUID_PROP, 4, 201)),
                    chunk(
                        *b"CTSS",
                        201,
                        "",
                        synthetic_str_table(&[(1, "Stone Lantern"), (1, "Warm glow.")]),
                    ),
                ]),
            ),
        ]);
        let mut cst_world = World::empty();
        cst_world.types.insert(1, 0x1100_0009);
        cst_world
            .objects
            .insert(20, crate::house::tests::object(20, GUID_PROP, 0, 0));
        let mut cst_caller = crate::house::tests::object(10, GUID_PROP, 0, 0);
        cst_caller.stack.push(sims_formats::saved_objects::Frame {
            stack_object: 20,
            tree: 4096,
            node: 0,
            parameters: Default::default(),
            locals: vec![42].into(),
            primitive_state: 0,
            code_owner_type: 1,
        });
        cst_world.objects.insert(10, cst_caller);
        let cst_rec = Dialog {
            caller: 10,
            operands: [0, 4, 3, 1, 0, 0, 2, 4 << 1],
            status: 0,
        };
        let mut cst_ctx = DialogContext {
            art: Some(&art),
            ..Default::default()
        };
        let cst_msg = Message::read_with_context(
            &cst_world,
            &cst_index,
            &cst_catalog,
            &labels,
            &cst_rec,
            &mut cst_ctx,
        )
        .expect("read_with_context on legacy CST")
        .expect("legacy CST dialog");
        assert_eq!(cst_msg.buttons, vec!["OK 42"]);
        assert_eq!(cst_msg.title, "Title Stone Lantern");
        assert_eq!(cst_msg.text, "Body Stone Lantern");
        assert_eq!(
            cst_msg.icon.as_ref().map(|i| (i.width, i.height)),
            Some((4, 4))
        );
    }
}
