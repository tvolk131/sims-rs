//! Create-a-Family (`cWinEditFamily` / `cWinCreateFamily`) and Create-a-Sim
//! (`cWinEditPerson`) UI screens from The Sims Complete Collection 1.91.
//!
//! All artwork IDs come from `UIGraphics/Res_Nbhd.h` (`5022..=5040`, `5042`,
//! `5203`) plus the shared dialog chrome (`dialog::BUTTON` 17 and
//! `dialog::BACKGROUND` 3008). All labels, tooltips, confirmation prompts,
//! personality trait names, and zodiac sign names are loaded dynamically from
//! `GameData/UIText.iff` (`STR# 129`, `130`, `142`, `164`).
//!
//! Coordinates at `800×600` are cross-checked against the Complete Collection
//! 1.91 oracle capture (`docs/decisions/20261121-create-a-family-ui.md`).
//! Below `800×600`, [`CafLayout`] scales all control rectangles cleanly into
//! the available viewport; above `800×600`, the `800×600` canvas is centered.

use crate::art::Art;
use crate::dialog::{self, CARET_BLINK_US};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::household::{self, PERSONALITY, ZODIAC};
use crate::hud::{LABEL, rgb565};
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::bitmap::Image;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

mod actions;
mod controller;
mod drawing;
mod layout;
mod text_field;
mod texts;
mod widgets;

use crate::painting::draw_outline;
pub use layout::CafLayout;
pub use text_field::TextFieldState;
use text_field::char_byte_index;
pub use texts::CafTexts;
use widgets::{
    draw_personality_bar, draw_remaining_points_bar, draw_scaled_or_direct, draw_text_box,
    draw_well,
};

/// UIGraphics bitmap resource IDs for Create-a-Family and Create-a-Sim
/// (`UIGraphics/Res_Nbhd.h`).
pub mod id {
    /// Family overview background (`Nbhd/DsgnFamBkg.bmp`, 800×600).
    pub const FAMILY_BKG: i32 = 5022;
    /// Add-a-Sim button (`Nbhd/AddPersonBtn.bmp`, 4 cells of 139×103).
    pub const FAMILY_ADD: i32 = 5023;
    /// Delete-selected-Sim button (`Nbhd/DeletePersonBtn.bmp`, 4 cells of 149×99).
    pub const FAMILY_DELETE: i32 = 5024;
    /// Edit-selected-Sim button (`Nbhd/EditPersonBtn.bmp`, 4 cells of 137×99).
    pub const FAMILY_EDIT: i32 = 5025;
    /// Family Done button (`Nbhd/DesignFamDone.bmp`, 6 cells of 110×52).
    pub const FAMILY_DONE: i32 = 5026;
    /// Family Cancel button (`Nbhd/DesignFamCancel.bmp`, 6 cells of 149×52).
    pub const FAMILY_CANCEL: i32 = 5027;

    /// Create-a-Sim background (`Nbhd/CreateACharBack.bmp`, 800×600).
    pub const CHAR_BKG: i32 = 5042;
    /// Adult toggle button (`Nbhd/DesignCharAdultBtn.bmp`, 4 cells of 57×100).
    pub const CHAR_ADULT: i32 = 5028;
    /// Child toggle button (`Nbhd/DesignCharChildBtn.bmp`, 4 cells of 92×90).
    pub const CHAR_CHILD: i32 = 5029;
    /// Previous head/body arrow (`Nbhd/DesignCharSkinsLeftBtn.bmp`, 4 cells of 18×34).
    pub const CHAR_SKINS_LEFT: i32 = 5030;
    /// Next head/body arrow (`Nbhd/DesignCharSkinsRightBtn.bmp`, 4 cells of 18×34).
    pub const CHAR_SKINS_RIGHT: i32 = 5032;
    /// Sim Done button (`Nbhd/DesignCharDoneBtn.bmp`, 6 cells of 105×40).
    pub const CHAR_DONE: i32 = 5033;
    /// Sim Cancel button (`Nbhd/DesignCharCancelBtn.bmp`, 6 cells of 137×40).
    pub const CHAR_CANCEL: i32 = 5034;
    /// Female toggle button (`Nbhd/DesignCharFemaleBtn.bmp`, 4 cells of 57×121).
    pub const CHAR_FEMALE: i32 = 5035;
    /// Male toggle button (`Nbhd/DesignCharMaleBtn.bmp`, 4 cells of 98×111).
    pub const CHAR_MALE: i32 = 5036;
    /// Dark skin-tone toggle (`Nbhd/DesignCharDarkBtn.bmp`, 4 cells of 57×71).
    pub const CHAR_DARK: i32 = 5037;
    /// Medium skin-tone toggle (`Nbhd/DesignCharMediumBtn.bmp`, 4 cells of 46×71).
    pub const CHAR_MEDIUM: i32 = 5038;
    /// Light skin-tone toggle (`Nbhd/DesignCharLightBtn.bmp`, 4 cells of 55×71).
    pub const CHAR_LIGHT: i32 = 5039;
    /// Personality 10-pip LED bar (`Nbhd/DesignCharPersLED.bmp`, 59×25).
    pub const CHAR_PERS_LED: i32 = 5040;
    /// Remaining 25-point bar (`Nbhd/CACPointRemainingBars.bmp`, 149×25).
    pub const CHAR_POINTS_BAR: i32 = 5203;
}

/// All UIGraphics bitmap resources required by the Create-a-Family screens,
/// for [`Art::load`].
pub const RESOURCES: [i32; 22] = [
    id::FAMILY_BKG,
    id::FAMILY_ADD,
    id::FAMILY_DELETE,
    id::FAMILY_EDIT,
    id::FAMILY_DONE,
    id::FAMILY_CANCEL,
    id::CHAR_BKG,
    id::CHAR_ADULT,
    id::CHAR_CHILD,
    id::CHAR_SKINS_LEFT,
    id::CHAR_SKINS_RIGHT,
    id::CHAR_DONE,
    id::CHAR_CANCEL,
    id::CHAR_FEMALE,
    id::CHAR_MALE,
    id::CHAR_DARK,
    id::CHAR_MEDIUM,
    id::CHAR_LIGHT,
    id::CHAR_PERS_LED,
    id::CHAR_POINTS_BAR,
    dialog::BUTTON,
    dialog::BACKGROUND,
];

/// Native design resolution of the CAF screens.
pub const BASE_WIDTH: i32 = 800;
pub const BASE_HEIGHT: i32 = 600;

/// Maximum household members allowed in Create-a-Family.
pub const MAX_MEMBERS: usize = 8;
/// Total personality point budget in Create-a-Sim.
pub const PERSONALITY_BUDGET: u8 = 25;
/// Maximum points per personality trait.
pub const TRAIT_MAX: u8 = 10;
/// Maximum characters for a family last name (`cWinDesignFamily` `0x5488f4`: `0x18` = 24).
pub const FAMILY_NAME_MAX: usize = 24;
/// Maximum characters for a Sim first name (`cWinDesignCharacter` `0x5465f6`: `0x19` = 25;
/// native also has a `0x10` = 16 branch at `0x5465f2` for language `0x0f`).
pub const FIRST_NAME_MAX: usize = 25;
/// Backwards-compatible alias for [`FAMILY_NAME_MAX`].
pub const NAME_MAX: usize = FAMILY_NAME_MAX;
/// Maximum characters for Sim bio (`cWinDesignCharacter` `0x546773`: `0x800` = 2048);
/// also applied to the optional family bio field for consistency.
pub const BIO_MAX: usize = 2048;

/// Native 1.91 zodiac preset personality profiles (`0x6c5bf8`, `0x48428a`) in
/// `[Neat, Outgoing, Active, Playful, Nice]` order for Aries (1) through Pisces (12).
/// Every preset spends the full 25-point budget.
const ZODIAC_PRESETS: [[u8; 5]; 12] = [
    [5, 8, 6, 3, 3],  // 1: Aries
    [5, 5, 3, 8, 4],  // 2: Taurus
    [4, 7, 8, 3, 3],  // 3: Gemini
    [6, 3, 6, 4, 6],  // 4: Cancer
    [4, 10, 4, 4, 3], // 5: Leo
    [9, 2, 6, 3, 5],  // 6: Virgo
    [2, 8, 2, 6, 7],  // 7: Libra
    [6, 5, 8, 3, 3],  // 8: Scorpio
    [2, 3, 9, 7, 4],  // 9: Sagittarius
    [7, 4, 1, 8, 5],  // 10: Capricorn
    [4, 4, 4, 7, 6],  // 11: Aquarius
    [5, 3, 7, 3, 7],  // 12: Pisces
];

/// `UIText.iff` string table IDs used by CAF.
pub const FAMILY_STRINGS: u16 = 129;
pub const SIM_STRINGS: u16 = 130;
pub const ZODIAC_STRINGS: u16 = 164;

/// Native colors matching `dialog.rs` and `hud.rs`.
const ENTRY_FILL: [u8; 3] = rgb565(0x000a);
const WELL_BORDER: [u8; 3] = [0x46, 0x5c, 0x9c];
const FOCUS_BORDER: [u8; 3] = LABEL;
const LED_LIT: [u8; 3] = [0x24, 0xf2, 0xff];
const LED_DIM: [u8; 3] = [0x26, 0x2f, 0x5a];
const BUTTON_HOVER: [u8; 3] = [255, 255, 255];
const BUTTON_PRESSED: [u8; 3] = [0, 255, 255];
const BUTTON_DISABLED: [u8; 3] = [0x40, 0x5d, 0x5f];
const TOOLTIP_BG: [u8; 3] = [0x04, 0x10, 0x42];
const TOOLTIP_BORDER: [u8; 3] = [0x88, 0xb2, 0xe8];
const PORTRAIT_BG: [u8; 3] = [0x14, 0x1e, 0x52];
const PORTRAIT_SELECTED: [u8; 3] = [0x24, 0xf2, 0xff];
const FALLBACK_BG: [u8; 3] = [0x00, 0x0f, 0x5a];
const FALLBACK_BTN_BG: [u8; 3] = [0x08, 0x5c, 0x9c];
const FALLBACK_BTN_DISABLED: [u8; 3] = [0x18, 0x34, 0x5a];

/// Active screen within the Create-a-Family flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CafScreen {
    /// Household overview (`cWinEditFamily`).
    Family,
    /// Individual Sim editor (`cWinEditPerson`).
    EditSim,
}

/// Sim age toggle in Create-a-Sim.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Age {
    #[default]
    Adult,
    Child,
}

/// Sim gender toggle in Create-a-Sim.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gender {
    #[default]
    Male,
    Female,
}

/// Sim skin-tone toggle in Create-a-Sim.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SkinTone {
    #[default]
    Light,
    Medium,
    Dark,
}

/// Household member species (Unleashed households may contain pets alongside
/// human Sims; Create-a-Family's `+` button creates human Sims).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MemberKind {
    #[default]
    Sim,
    Dog,
    Cat,
}

/// The five personality traits in native Create-a-Sim order (`STR# 130[17..22]`,
/// matching [`household::PERSONALITY`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trait {
    Neat = 0,
    Outgoing = 1,
    Active = 2,
    Playful = 3,
    Nice = 4,
}

impl Trait {
    /// All five traits in top-to-bottom display order.
    pub const ALL: [Self; 5] = [
        Self::Neat,
        Self::Outgoing,
        Self::Active,
        Self::Playful,
        Self::Nice,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }
}

/// Five personality trait values (`0..=10` each, sum `<= 25`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Personality {
    values: [u8; 5],
}

impl Personality {
    /// Creates a personality from raw `[neat, outgoing, active, playful, nice]`
    /// values, clamping each trait to `0..=10` and trimming excess points in
    /// order so the total never exceeds [`PERSONALITY_BUDGET`].
    pub fn from_raw(raw: [u8; 5]) -> Self {
        let mut p = Self::default();
        for (i, &v) in raw.iter().enumerate() {
            let allow = p.remaining().min(TRAIT_MAX);
            p.values[i] = v.min(allow);
        }
        p
    }

    /// Current value (`0..=10`) of `trait_`.
    pub const fn get(&self, trait_: Trait) -> u8 {
        self.values[trait_.index()]
    }

    /// Raw array `[neat, outgoing, active, playful, nice]`.
    pub const fn values(&self) -> [u8; 5] {
        self.values
    }

    /// Points currently spent (`0..=25`).
    pub fn spent(&self) -> u8 {
        self.values.iter().copied().sum()
    }

    /// Points remaining in the 25-point budget (`0..=25`).
    pub fn remaining(&self) -> u8 {
        PERSONALITY_BUDGET.saturating_sub(self.spent())
    }

    /// Sets `trait_` to `target`, clamped to `0..=10` and bounded by the
    /// remaining budget. Returns the actual resulting value.
    pub fn set(&mut self, trait_: Trait, target: u8) -> u8 {
        let idx = trait_.index();
        let current = self.values[idx];
        let clamped = target.min(TRAIT_MAX);
        let next = if clamped > current {
            let max_allowed = current.saturating_add(self.remaining()).min(TRAIT_MAX);
            clamped.min(max_allowed)
        } else {
            clamped
        };
        self.values[idx] = next;
        next
    }

    /// Returns the native 25-point preset personality for zodiac sign `1..=12`
    /// (`0x48428a`, `0x6c5bf8`), or `None` if `sign` is outside `1..=12`.
    pub const fn from_zodiac(sign: u8) -> Option<Self> {
        if sign >= 1 && sign <= 12 {
            Some(Self {
                values: ZODIAC_PRESETS[(sign - 1) as usize],
            })
        } else {
            None
        }
    }

    /// Advances to the next zodiac sign (`1..=12`, wrapping Pisces -> Aries)
    /// and applies its native 25-point preset (`cWinDesignCharacter`
    /// `0x547357..0x5474dc`, `0x48428a`). Does nothing and returns `None` when
    /// no sign is currently displayed (`spent() == 0`, `0x54737e`).
    pub fn cycle_zodiac(&mut self) -> Option<u8> {
        let current = self.zodiac()?;
        let next = (current % 12) + 1;
        if let Some(preset) = Self::from_zodiac(next) {
            *self = preset;
            Some(next)
        } else {
            None
        }
    }

    /// Computes the live zodiac sign (`1` = Aries .. `12` = Pisces) using
    /// [`household::zodiac`] (`0x4841fc`), returning `None` when no points have
    /// been spent yet (matching the initial Create-a-Sim screen).
    pub fn zodiac(&self) -> Option<u8> {
        if self.spent() == 0 {
            return None;
        }
        let vals = self.values;
        household::zodiac(|word| {
            if word == sims_sim::neighbors::KIND || word == ZODIAC {
                return 0;
            }
            for (i, &pword) in PERSONALITY.iter().enumerate() {
                if word == pword {
                    return i16::from(vals[i]) * 100;
                }
            }
            0
        })
    }
}

/// Visual appearance selection for a Sim being edited in Create-a-Sim.
#[derive(Debug, Clone, PartialEq)]
pub struct SimAppearance {
    pub age: Age,
    pub gender: Gender,
    pub skin_tone: SkinTone,
    pub head_index: usize,
    pub body_index: usize,
    /// Available heads for the current age/gender/skin filter (`0` means no
    /// catalog entries are available and cycling is disabled).
    pub head_count: usize,
    /// Available bodies for the current age/gender/skin filter (`0` means no
    /// catalog entries are available and cycling is disabled).
    pub body_count: usize,
    /// Turntable preview yaw in degrees (`0.0..360.0`).
    pub preview_yaw_deg: f32,
}

impl Default for SimAppearance {
    fn default() -> Self {
        Self {
            age: Age::Adult,
            gender: Gender::Male,
            skin_tone: SkinTone::Light,
            head_index: 0,
            body_index: 0,
            head_count: 1,
            body_count: 1,
            preview_yaw_deg: 0.0,
        }
    }
}

impl SimAppearance {
    pub fn prev_head(&mut self) {
        if self.head_count > 0 {
            self.head_index = (self.head_index + self.head_count - 1) % self.head_count;
        }
    }

    pub fn next_head(&mut self) {
        if self.head_count > 0 {
            self.head_index = (self.head_index + 1) % self.head_count;
        }
    }

    pub fn prev_body(&mut self) {
        if self.body_count > 0 {
            self.body_index = (self.body_index + self.body_count - 1) % self.body_count;
        }
    }

    pub fn next_body(&mut self) {
        if self.body_count > 0 {
            self.body_index = (self.body_index + 1) % self.body_count;
        }
    }

    pub fn rotate_preview(&mut self, delta_deg: f32) {
        if delta_deg.is_finite() {
            self.preview_yaw_deg = (self.preview_yaw_deg + delta_deg).rem_euclid(360.0);
        }
    }

    /// Updates catalog counts (e.g. after switching age/gender/skin) and
    /// clamps `head_index` / `body_index` into `0..count` (`0x547ba5..0x547c35`).
    pub fn set_catalog_counts(&mut self, head_count: usize, body_count: usize) {
        self.head_count = head_count;
        self.body_count = body_count;
        if head_count > 0 {
            self.head_index = self.head_index.min(head_count - 1);
        } else {
            self.head_index = 0;
        }
        if body_count > 0 {
            self.body_index = self.body_index.min(body_count - 1);
        } else {
            self.body_index = 0;
        }
    }
}

/// Draft state for one household member.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SimDraft {
    pub first_name: String,
    pub bio: String,
    pub kind: MemberKind,
    pub appearance: SimAppearance,
    pub personality: Personality,
    /// Optional 45×45 portrait bitmap rendered by the host / `sims-people`.
    pub portrait: Option<Image>,
}

impl SimDraft {
    pub fn is_adult_human(&self) -> bool {
        self.kind == MemberKind::Sim && self.appearance.age == Age::Adult
    }
}

/// Draft state for the household being created.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FamilyDraft {
    pub last_name: String,
    pub bio: String,
    pub members: Vec<SimDraft>,
}

impl FamilyDraft {
    /// Whether the household can be committed (`Done` enabled): requires a
    /// non-empty family last name, at most [`MAX_MEMBERS`] members, and at
    /// least one adult human Sim.
    pub fn can_finish(&self) -> bool {
        !self.last_name.trim().is_empty()
            && self.members.len() <= MAX_MEMBERS
            && self.members.iter().any(SimDraft::is_adult_human)
    }

    /// Whether another member can be added (`members.len() < MAX_MEMBERS`).
    pub fn can_add_member(&self) -> bool {
        self.members.len() < MAX_MEMBERS
    }

    /// Whether the draft has any user-entered content (used to decide whether
    /// Cancel requires confirmation).
    pub fn has_changes(&self) -> bool {
        !self.last_name.trim().is_empty() || !self.bio.trim().is_empty() || !self.members.is_empty()
    }
}

/// Active modal confirmation dialog inside CAF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    DeleteSim(usize),
    CancelFamily,
    FinishFamily,
    MorePersonality,
}

/// Which text field currently holds keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusField {
    FamilyLastName,
    FamilyBio,
    SimFirstName,
    SimBio,
}

/// Interactive controls for hover/press tracking and tooltips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlId {
    FamilyAdd,
    FamilyDelete,
    FamilyEdit,
    FamilyDone,
    FamilyCancel,
    MemberSlot(usize),
    SimAdult,
    SimChild,
    SimLight,
    SimMedium,
    SimDark,
    SimMale,
    SimFemale,
    HeadPrev,
    HeadNext,
    BodyPrev,
    BodyNext,
    RotateLeft,
    RotateRight,
    TraitSlider(Trait),
    ZodiacBadge,
    SimDone,
    SimCancel,
    DialogPrimary,
    DialogSecondary,
}

/// Commands emitted by [`CafController`] to the host / game loop.
#[derive(Debug, Clone, PartialEq)]
pub enum CafCommand {
    /// Player confirmed completion on the Family screen with a valid household.
    CommitFamily(FamilyDraft),
    /// Player cancelled Create-a-Family and returned to the Family Bin.
    CancelFamily,
    /// Player opened the Create-a-Sim editor (`index: None` for new Sim,
    /// `Some(i)` to edit member `i`).
    OpenSimEditor { index: Option<usize> },
    /// Player saved a Sim from Create-a-Sim back into the household roster.
    SimSaved { index: usize, is_new: bool },
    /// Player confirmed deletion of household member `index`.
    SimDeleted(usize),
    /// Player cancelled Create-a-Sim without saving changes.
    CancelSim,
    /// Age, gender, skin tone, or head/body selection changed in Create-a-Sim.
    AppearanceChanged(SimAppearance),
    /// Player rotated the 3D turntable preview (new yaw in degrees).
    RotatePreview(f32),
}

/// Interactive controller for Create-a-Family and Create-a-Sim.
#[derive(Debug, Clone)]
pub struct CafController {
    screen: CafScreen,
    family: FamilyDraft,
    selected_member: Option<usize>,
    /// Active Create-a-Sim draft (`None` when on `CafScreen::Family`).
    /// First tuple field is `Some(member_index)` when editing an existing Sim,
    /// or `None` when adding a new Sim.
    editing_sim: Option<(Option<usize>, SimDraft)>,
    /// Per-`(Gender, Age)` remembered `(head_index, body_index)` pairs while
    /// editing a Sim (`cWinDesignCharacter` `0x547513`/`0x54754c`, indexed by
    /// `age + 2 * gender`).
    saved_look_indices: [(usize, usize); 4],
    confirm: Option<ConfirmKind>,
    focus: FocusField,
    text_state: TextFieldState,
    hovered: Option<ControlId>,
    pressed: Option<ControlId>,
    active_slider: Option<Trait>,
    dragging_preview_x: Option<i32>,
    clock_us: u64,
    texts: CafTexts,
}

/// Slot index `age + 2 * gender` (`0x547513`/`0x54754c`) into the 4-slot
/// remembered `(head_index, body_index)` array.
const fn look_slot(age: Age, gender: Gender) -> usize {
    let age_bit = match age {
        Age::Adult => 0,
        Age::Child => 1,
    };
    let gender_bit = match gender {
        Gender::Male => 0,
        Gender::Female => 1,
    };
    age_bit + 2 * gender_bit
}
