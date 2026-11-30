//! The help balloons the live-mode panels open over the lot: a title,
//! a body of text, and up to two picture slots on a bevelled tile
//! background (`0x50f6f2`, `0x50fc30`, `0x510547`).
//!
//! The original keeps one balloon for the control panel (made by
//! `0x50f6f2`, set up by `0x50f7cd`) and gives it its text and pictures
//! when a control asks for help.
//!
//! The texts are the game's own and are read from the install
//! ([`Texts::load`]); none is kept here.

use crate::art::Art;
use crate::frame::{Frame, Rect};
use crate::household::{Relation, Work};
use crate::hud::{LABEL, id};
use crate::thumbnail::Thumbnails;
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

/// The balloon's background (UIGraphics 3008, `kCatalogPopupBackTiles`):
/// 36 by 36, cut in three each way into [`TILE`]-sized corners, edges and
/// a middle (`0x50fe18`).
pub const BACKGROUND: i32 = 3008;
/// How wide the balloon is (`0x50f7cd`).
pub const WIDTH: i32 = 559;
/// A third of the background's side.
const TILE: i32 = 12;
/// The title's font (`0x6f2aec`) and the body's (`0x6f2ae8`).
const TITLE_FONT: u8 = 10;
const BODY_FONT: u8 = 9;
/// The text's left and right edges, inside the balloon, with no picture
/// (`0x50fc30`): the right one is 530 in language 0x13, which is not
/// ported.
const TEXT_LEFT: i32 = 5;
const TEXT_RIGHT: i32 = 535;
/// Picture slot geometry (`0x50fc5d..0x50fc7a`): left slot `(0, 0, 168, 127)`
/// pushes `text_left` to `168`; right slot `(372, 0, 168, 127)` pulls
/// `text_right` to `372`.
const SLOT_WIDTH: i32 = 168;
const SLOT_HEIGHT: i32 = 127;
const RIGHT_SLOT_X: i32 = 372;
/// How far the text is drawn right of its edges, and where the title and
/// the body start (`0x50fea6..`).
const TEXT_INDENT: i32 = 10;
const TITLE_TOP: i32 = 12;
/// What the balloon adds to its text's height, and its least height
/// (`0x50fd24`): text shorter than this less [`PADDING`] takes 103.
const PADDING: i32 = 24;
const MIN_HEIGHT: i32 = 127;

/// Duration of the help balloon's fade-in / fade-out (or vertical slide when
/// Interface Effects is disabled) in milliseconds (`0xfa` = 250 ms at
/// `0x50fb56`, `0x50fb9c`, `[0x66be20] = 250.0f`).
pub const FADE_DURATION_MS: u32 = 250;

/// Pure-state 250 ms fade-in / fade-out temporal animation helper for help
/// balloons (`cWinHelpBalloon`, `0x50f882..0x50fbdc`, using the native
/// `cRZLinearRamp` at `[esi + 0xe4]`, `0x4733b7` / `0x473390`).
///
/// - Calling [`Self::open`] ramps progress from `0.0 -> 1.0` over 250 ms; if
///   called while fading out (`0x50fad3..0x50fb2e`), it reverses seamlessly
///   from the current progress `p -> 1.0` over `round((1.0 - p) * 250.0)` ms.
/// - Calling [`Self::close`] ramps progress from the current progress `p -> 0.0`
///   over `round(p * 250.0)` ms (250 ms when fully open, `0x50fb7f..0x50fbd4`).
/// - [`Self::alpha`] converts progress to `[0..=255]` via `round(p * 255.0)`
///   (`0x50f9ac..0x50f9bd`), matching the 5-bit blend blitter `[0x6f06c4]`.
/// - [`Self::slide_offset_y`] computes the non-alpha vertical reveal offset
///   `round((1.0 - p) * height)` used when Interface Effects is disabled
///   (`0x50f8e6..0x50f909`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BalloonFadeState {
    open: bool,
    start_value: f32,
    target_value: f32,
    start_ms: u32,
    end_ms: u32,
}

impl BalloonFadeState {
    /// Creates a hidden (alpha 0) fade state.
    pub const fn new() -> Self {
        Self {
            open: false,
            start_value: 0.0,
            target_value: 0.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Creates a fully visible (alpha 255) fade state without animation.
    pub const fn visible() -> Self {
        Self {
            open: true,
            start_value: 1.0,
            target_value: 1.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Whether the balloon is logically open (even if still fading in).
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Begins fading the balloon in at `now_ms` (`0x50fa95..0x50fb7a`).
    pub fn open(&mut self, now_ms: u32) {
        if self.open {
            return;
        }
        let cur = self.progress(now_ms);
        self.open = true;
        // `0x50fad3`: any fade-out still in flight reverses from where it
        // is, even one started this very millisecond (progress 1.0).
        if cur > 0.0 {
            let rem_ms = (((1.0 - cur) * FADE_DURATION_MS as f32) + 0.5).clamp(0.0, 250.0) as u32;
            self.start_value = cur;
            self.target_value = 1.0;
            self.start_ms = now_ms;
            self.end_ms = now_ms.saturating_add(rem_ms);
        } else {
            self.start_value = 0.0;
            self.target_value = 1.0;
            self.start_ms = now_ms;
            self.end_ms = now_ms.saturating_add(FADE_DURATION_MS);
        }
    }

    /// Begins fading the balloon out at `now_ms` (`0x50fb7f..0x50fbdc`).
    ///
    /// Native `0x50fb91..0x50fbb1` unconditionally starts a fresh `1.0 -> 0.0`
    /// ramp lasting [`FADE_DURATION_MS`] (250 ms), even if dismissed mid-open.
    pub fn close(&mut self, now_ms: u32) {
        if !self.open {
            return;
        }
        self.open = false;
        self.start_value = 1.0;
        self.target_value = 0.0;
        self.start_ms = now_ms;
        self.end_ms = now_ms.saturating_add(FADE_DURATION_MS);
    }

    /// Evaluates the normalized linear ramp in `0.0..=1.0` at `now_ms` (`0x473390`).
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

    /// Evaluates the 8-bit fade alpha `0..=255` at `now_ms` (`0x50f9ac..0x50f9bd`).
    pub fn alpha(&self, now_ms: u32) -> u8 {
        ((f64::from(self.progress(now_ms)) * 255.0 + 0.5).trunc() as i32).clamp(0, 255) as u8
    }

    /// Evaluates the downward vertical slide offset in pixels for a balloon of
    /// `height` pixels when Interface Effects is disabled (`0x50f8e6..0x50f909`).
    pub fn slide_offset_y(&self, now_ms: u32, height: i32) -> i32 {
        let h = height.max(0);
        ((1.0 - f64::from(self.progress(now_ms))) * f64::from(h) + 0.5).trunc() as i32
    }

    /// Whether the balloon still needs to be drawn at `now_ms`.
    pub fn is_visible(&self, now_ms: u32) -> bool {
        self.open || now_ms < self.end_ms
    }

    /// Whether the 250 ms transition is still in flight at `now_ms`.
    pub fn is_animating(&self, now_ms: u32) -> bool {
        now_ms < self.end_ms && self.end_ms > self.start_ms
    }
}

/// What a balloon picture slot draws (`0x510547`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Picture {
    /// An object definition's isometric picture (`0x51035b`, `0x510547` type 1,
    /// `0x4e5306 -> 0x4384c8`), with optional zoom override `[edi + 0x4c]`
    /// (`Some(2)` for Hunger right slots from `0x6f3994`/`0x6f3914`, `None`
    /// for auto-fit `3 -> 2 -> 1`).
    Object { guid: u32, zoom: Option<u32> },
    /// A whole UIGraphics bitmap (`0x5103fe`, `0x510547` type 2 without subrect).
    Image(i32),
    /// One row of a vertically stacked UIGraphics strip (`0x530a7b` ->
    /// `0x5104a1`, `0x510547` type 2 with subrect): height divided evenly
    /// into `rows`, taking `row` (0-based).
    Row { id: i32, rows: u32, row: u32 },
}

impl Picture {
    /// An auto-fit isometric object picture (`zoom = None`).
    pub const fn object(guid: u32) -> Self {
        Self::Object { guid, zoom: None }
    }

    /// An isometric object picture forced to `zoom` (`1..=3`, `0x51073e`).
    pub const fn object_zoom(guid: u32, zoom: u32) -> Self {
        Self::Object {
            guid,
            zoom: Some(zoom),
        }
    }
}

/// What a balloon explains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Help {
    /// The sign of the zodiac, 1 (Aries) to 12, as the personality panel
    /// read it when it was pressed (`0x51bfb3`).
    Sign(u8),
    /// One of the 8 Needs (`Live.iff STR# 130`, `pet = false`) or Pet Needs
    /// (`Live.iff STR# 180`, `pet = true`) meters, index `0..8` in panel order
    /// (`0x519603`, `0x5197f3`, `0x51be80..0x51bf41`).
    Need { pet: bool, index: u8 },
    /// One of the 3 Dog (`cat = false`) or Cat (`cat = true`) Pet Skills
    /// (`Live.iff STR# 172`, `0x531895`, `0x532300`, `0x531bc6`, `0x5326e0`).
    PetSkill { cat: bool, index: u8 },
    /// The Child Report Card grade button (`Live.iff STR# 139`, `0x532c83`,
    /// `0x532e66`).
    ReportCard,
    /// One of the 6 Superstar skill labels (`Live.iff STR# 137`, `0x52c1de`,
    /// `0x52cdc3`), index `0..6` in `SKILLS` order.
    FameSkill(u8),
    /// The Superstar fame rank title button (`fame.iff STR# 1[13..=34]`,
    /// `0x52d446`, `0x52cdc3` index 6), level `0..=10` (0.0 to 5.0 stars).
    FameLevel(u8),
    /// The Superstar friends total starpower button (`fame.iff STR# 1[37..=38]`,
    /// `0x52d068`, `0x52d134`).
    FameFriends,
    /// One of the 6 skill labels of an adult's job panel (`0x53074c` code 1,
    /// `0x5307a5..0x5309aa`), index `0..6` in `SKILLS` order. Its text is
    /// `Live.iff STR# 137` pair `index` (loaded at `0x52f77e`) and its
    /// pictures `0x6f4290`, the same as the Superstar skill's
    /// ([`Help::FameSkill`], `0x6f3cb8`).
    JobSkill(u8),
    /// A family portrait's balloon (`0x51b8de..0x51ba17`, the live panel's
    /// message `0x13`, which the portrait sends once its tooltip timer runs
    /// out). `object` is the person's, `guid` the type whose character file
    /// gives the body, and `sign` person data 70 as the balloon reads it:
    /// 0 for none, else 1 to 12.
    Portrait { object: u16, guid: u32, sign: u8 },
    /// One of the job panel's four left-column gadgets (`0x53074c` code 1:
    /// the gadget's place in the panel's list `[esi + 0xe8]` is the
    /// argument of `0x530af1`, which fills the balloon). Its text is made
    /// for the person ([`Texts::job`]).
    JobGadget(JobGadget),
    /// One of the 19 Interests panel entries (`0x50f171`, `0x50f440`,
    /// `0x51c20d..0x51c290`), index `0..19` in `cWinInterests` order
    /// (`Live.iff STR# 140[1..=19]` title, `STR# 142[1..=19]` body).
    Interest(u8),
    /// A visible card slot (`0..per_page`) on the Relationships panel
    /// (`0x51c050..0x51c0ef` -> `0x528bdd`). Its text is built from the
    /// slot's neighbor ([`Texts::relation`]) and refreshes in place across
    /// selected-Sim switches (`0x51cb04..0x51cb23`) and score updates
    /// (`0x528e9b`).
    Relation(u16),
}

/// The job panel's left-column gadgets, in the panel's order: the career
/// (its icon and title), the salary, the performance, and the family
/// friends the next level needs (shown only while the family has fewer,
/// `0x531050`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JobGadget {
    Career,
    Salary,
    Performance,
    Friends,
}

impl JobGadget {
    pub const ALL: [Self; 4] = [Self::Career, Self::Salary, Self::Performance, Self::Friends];

    /// The gadget's place in the panel's list.
    pub fn index(self) -> u8 {
        self as u8
    }
}

impl Help {
    /// The balloon / trigger identity the original compares to decide
    /// whether pressing a control closes the open balloon (`0x50fb7f`) or
    /// replaces its text in place (`0x50fbdf`):
    /// - Sign (`0x51c025`): single balloon `+0x1c8`, whatever the sign.
    /// - Needs / Pet Needs (`0x51bec2`, `0x51bf1c`): one balloon per meter.
    /// - Pet Skills (`0x531cbe`, `0x5327d8`): compares clicked button pointer.
    /// - Report Card (`0x532ec0`): single grade button `[esi + 0xf8]`.
    /// - Superstar (`0x52ce92`, `0x52d0c5`): compares clicked button pointer
    ///   (6 skill buttons, 1 fame-level button regardless of level, 1 friends
    ///   starpower button).
    /// - Job panel skills (`0x530825..0x5309aa`): compares the clicked label.
    /// - Portraits (`0x51ba11`, `0x51f447`): the portrait it was opened for.
    /// - Job panel gadgets (`0x530a0c..0x530a45`): the clicked gadget.
    pub fn balloon(self) -> u32 {
        match self {
            Self::Sign(_) => 0,
            Self::Need { pet: false, index } => 1 + u32::from(index.min(7)),
            Self::Need { pet: true, index } => 9 + u32::from(index.min(7)),
            Self::PetSkill { cat: false, index } => 17 + u32::from(index.min(2)),
            Self::PetSkill { cat: true, index } => 20 + u32::from(index.min(2)),
            Self::ReportCard => 23,
            Self::FameSkill(index) => 24 + u32::from(index.min(5)),
            Self::FameLevel(_) => 30,
            Self::FameFriends => 31,
            Self::JobSkill(index) => 32 + u32::from(index.min(5)),
            Self::Portrait { .. } => 38,
            Self::JobGadget(gadget) => 39 + u32::from(gadget.index()),
            Self::Interest(index) => 43 + u32::from(index.min(18)),
            Self::Relation(slot) => 62 + u32::from(slot),
        }
    }

    /// Whether `self` and `other` belong to the same toggle button (`0x50fa95`
    /// / `0x50fb7f`): pressing the same button toggles the balloon closed,
    /// while pressing any distinct button replaces it in place.
    pub fn same_balloon(self, other: Self) -> bool {
        match (self, other) {
            (Self::Sign(_), Self::Sign(_))
            | (Self::ReportCard, Self::ReportCard)
            | (Self::FameLevel(_), Self::FameLevel(_))
            | (Self::FameFriends, Self::FameFriends)
            | (Self::Portrait { .. }, Self::Portrait { .. }) => true,
            (Self::Need { pet: a, index: i }, Self::Need { pet: b, index: j }) => a == b && i == j,
            (Self::PetSkill { cat: a, index: i }, Self::PetSkill { cat: b, index: j }) => {
                a == b && i == j
            }
            (Self::FameSkill(a), Self::FameSkill(b))
            | (Self::JobSkill(a), Self::JobSkill(b))
            | (Self::Interest(a), Self::Interest(b)) => a == b,
            (Self::JobGadget(a), Self::JobGadget(b)) => a == b,
            (Self::Relation(a), Self::Relation(b)) => a == b,
            _ => false,
        }
    }

    /// Whether `self` names a valid index for its variant.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Sign(sign) => (1..=12).contains(&sign),
            Self::Need { index, .. } => index < 8,
            Self::PetSkill { index, .. } => index < 3,
            Self::ReportCard | Self::FameFriends | Self::JobGadget(_) | Self::Relation(_) => true,
            Self::FameSkill(index) | Self::JobSkill(index) => index < 6,
            Self::FameLevel(level) => level <= 10,
            Self::Portrait { sign, .. } => sign <= 12,
            Self::Interest(index) => index < 19,
        }
    }
}

/// Relationship card balloon string table loaded from `Live.iff STR# 132`
/// (`0x51d756` -> `0x527ef7`): five `(title, body)` score-band pairs at
/// indices `1..=10`, followed by the friends pair (`11..=12`) and the
/// pink-heart/love pair (`13..=14`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct RelationTexts {
    bands: [[String; 2]; 5],
    friends: [String; 2],
    crush: [String; 2],
}

/// A balloon's text and optional left/right picture slots.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub title: String,
    pub body: String,
    pub pictures: [Option<Picture>; 2],
}

/// The balloons' texts, read from the install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts {
    /// The signs', Aries first (`UIText.iff STR# 165/164/154`).
    signs: Vec<Text>,
    /// Human Needs (`Live.iff STR# 130`, 8 entries).
    needs: Vec<Text>,
    /// Pet Needs (`Live.iff STR# 180`, 8 entries).
    pet_needs: Vec<Text>,
    /// Dog Pet Skills (`Live.iff STR# 172` pairs 0..3).
    dog_skills: Vec<Text>,
    /// Cat Pet Skills (`Live.iff STR# 172` pair 3 then pairs 1..3).
    cat_skills: Vec<Text>,
    /// Child Report Card (`Live.iff STR# 139` strings 1 and 2).
    report_card: Option<Text>,
    /// Superstar skill popups (`Live.iff STR# 137` pairs 0..6).
    fame_skills: Vec<Text>,
    /// Superstar fame level popups (`fame.iff STR# 1` strings 13..35, 11 levels).
    fame_levels: Vec<Text>,
    /// Superstar friends starpower popup (`fame.iff STR# 1` strings 37 and 38).
    fame_friends: Option<Text>,
    /// The signs' names in table order (`UIText.iff STR# 164`), for the
    /// portraits' balloons.
    sign_names: Vec<String>,
    /// The job panel's strings (`Live.iff STR# 137`, all of it, read in
    /// order at `0x52f77e..0x52fb3a`), for its gadgets' balloons
    /// ([`Texts::job`]).
    job: Vec<String>,
    /// Relationships card balloon strings (`Live.iff STR# 132`, `0x527ef7`),
    /// for [`Texts::relation`].
    relations: Option<RelationTexts>,
    /// Interests panel balloon texts (`Live.iff STR# 140` titles and
    /// `STR# 142` bodies, 19 entries at indices `1..=19`, `0x50f171`).
    interests: Vec<Text>,
}

/// The job gadgets' strings in `Live.iff STR# 137` (`0x530af1`): each
/// gadget's title and body, the body without a job, the career body's
/// template, and the performance's five bodies by band, with a next level
/// and at the top of the career.
const JOB_UNEMPLOYED: [usize; 2] = [12, 13];
const JOB_SALARY: [usize; 2] = [14, 15];
const JOB_SALARY_UNEMPLOYED: usize = 24;
const JOB_PERFORMANCE: usize = 16;
const JOB_PERFORMANCE_UNEMPLOYED: usize = 22;
const JOB_PERFORMANCE_BANDS: [usize; 5] = [17, 20, 21, 25, 26];
const JOB_PERFORMANCE_TOP_BANDS: [usize; 5] = [27, 28, 29, 30, 31];
const JOB_FRIENDS: [usize; 2] = [18, 19];
const JOB_HOURS: usize = 23;

/// The career body's tokens (`0x530d2a..0x530e92`), each replaced once.
const START_TOKEN: &str = "$Start";
const END_TOKEN: &str = "$End";
const CAR_TOKEN: &str = "$CarTime";

/// The performance bands' upper bounds (`0x530b8e..0x530c53`), as the
/// panel names them.
const PERFORMANCE_BOUNDS: [i16; 4] = [-60, -30, 30, 60];

/// The portrait and relationship balloons' punctuation around the sign's name
/// (`0x6ccb0c`, `0x6c3ce4`), between name/sign and bio (`0x6cc6c8`), and
/// between the relationship description and bio block (`0x6c2b6c`).
const SIGN_OPEN: &str = " (";
const SIGN_CLOSE: &str = ")";
const RELATION_NAME_SEP: &str = " -- ";
const RELATION_BODY_SEP: &str = "\n\n";

/// Lifetime relationship score upper bounds for the 5 bands in `0x528bdd`
/// (`0x528c03..0x528c25`: `ftol((i + 1) * 40.0f - 100.0f + 0.5)`).
const RELATION_BOUNDS: [i32; 5] = [-59, -19, 20, 60, 100];
/// Band-to-table permutation in `0x528bdd` (`0x528d2f..0x528d4e`).
const RELATION_BAND_INDEX: [usize; 5] = [0, 3, 1, 4, 2];

/// UIText.iff's tables the sign balloons read (`0x519e68..0x51a00f`): the
/// signs' titles and bodies, two entries a sign; the signs' names; and
/// the panel's labels, of which the compatibility lines' are entries 6
/// and 7.
const SIGN_TEXTS: u16 = 165;
const SIGN_NAMES: u16 = 164;
const PANEL_LABELS: u16 = 154;
const MOST_LABEL: usize = 6;
const LEAST_LABEL: usize = 7;

/// `Live.iff` string tables for Needs, Relationships, Skill popups, Report
/// Card, Interests, Pet Skills, and Pet Needs (`0x519621`, `0x51d756`,
/// `0x52c1de`, `0x532aae`, `0x50f171`, `0x5318a5`, `0x532310`, `0x51980d`).
const LIVE_NEEDS: u16 = 130;
const LIVE_RELATIONS: u16 = 132;
const LIVE_SKILL_POPUPS: u16 = 137;
const LIVE_REPORT_CARD: u16 = 139;
const LIVE_INTEREST_TITLES: u16 = 140;
const LIVE_INTEREST_BODIES: u16 = 142;
const LIVE_PET_SKILLS: u16 = 172;
const LIVE_PET_NEEDS: u16 = 180;

/// `fame.iff` panel & popup text table (`0x52bd10`).
const FAME_PANEL_TEXT: u16 = 1;

/// Human Needs picture slots (`0x6f39d0`/`0x6f39d4`, view zoom overrides
/// `0x6f3990`/`0x6f3994` setting zoom 2 on Hunger right slot `0xff9f_18e0`,
/// plus `0xea6` Social bitmap attached at `0x51974c`).
const NEED_PICTURES: [[Option<Picture>; 2]; 8] = [
    [
        Some(Picture::object(0xb947_55df)),
        Some(Picture::object_zoom(0xff9f_18e0, 2)),
    ],
    [
        Some(Picture::object(0x82e0_4c5b)),
        Some(Picture::object(0xbf13_7195)),
    ],
    [
        Some(Picture::object(0xd976_81db)),
        Some(Picture::object(0x7cb1_1019)),
    ],
    [
        Some(Picture::object(0x5cdc_712f)),
        Some(Picture::object(0x481a_74ec)),
    ],
    [
        Some(Picture::object(0x85e0_0942)),
        Some(Picture::object(0x85e0_2a40)),
    ],
    [Some(Picture::Image(id::SOCIAL_POPUP)), None],
    [Some(Picture::object(0x84e0_774c)), None],
    [
        Some(Picture::object(0x7f90_7075)),
        Some(Picture::object(0xbc3b_a088)),
    ],
];

/// Pet Needs picture slots (`0x6f3950`/`0x6f3954`, view zoom overrides
/// `0x6f3910`/`0x6f3914` setting zoom 2 on Pet Hunger right slot `0xffc0_ea58`,
/// plus `0xea6` Social bitmap attached at `0x51995d`).
const PET_NEED_PICTURES: [[Option<Picture>; 2]; 8] = [
    [
        Some(Picture::object(0x8eec_19f7)),
        Some(Picture::object_zoom(0xffc0_ea58, 2)),
    ],
    [
        Some(Picture::object(0xbc53_7c52)),
        Some(Picture::object(0x96cb_67ae)),
    ],
    [
        Some(Picture::object(0xe23f_9020)),
        Some(Picture::object(0x2b45_02a2)),
    ],
    [
        Some(Picture::object(0x914e_5a74)),
        Some(Picture::object(0xb26a_b256)),
    ],
    [Some(Picture::object(0x2ecd_b068)), None],
    [Some(Picture::Image(id::SOCIAL_POPUP)), None],
    [
        Some(Picture::object(0x39cc_f441)),
        Some(Picture::object(0xbedd_7b26)),
    ],
    [
        Some(Picture::object(0x7f90_7075)),
        Some(Picture::object(0xbc3b_a088)),
    ],
];

/// Child Report Card picture slot (`0x532caf -> 0x530a7b(0xb)`): row 11 of
/// `kJobPopupComposite` (4905, 22 rows of 84x63).
const REPORT_CARD_PICTURES: [Option<Picture>; 2] = [
    Some(Picture::Row {
        id: id::JOB_POPUP,
        rows: 22,
        row: 11,
    }),
    None,
];

/// Superstar skill popup picture slots (`0x6f3cb8[0..6]`).
const FAME_SKILL_PICTURES: [[Option<Picture>; 2]; 6] = [
    [Some(Picture::object(0x5cdc_712f)), None],
    [Some(Picture::object(0x5cdc_712f)), None],
    [Some(Picture::object(0xc041_ed5b)), None],
    [Some(Picture::object(0xddec_d497)), None],
    [Some(Picture::object(0x94aa_32f4)), None],
    [
        Some(Picture::object(0x9fb2_23ce)),
        Some(Picture::object(0x1120_39a0)),
    ],
];

/// Superstar fame-level popup picture slots (`0x6f3c60[0..11]`, with sentinels
/// `0x11 -> kFameRunway (278)`, `0x12 -> kFameMusicVideo (280)`,
/// `0x13 -> kFameMovieSet (279)` dispatched at `0x52cf01..0x52cf40`).
const FAME_LEVEL_PICTURES: [[Option<Picture>; 2]; 11] = [
    [
        Some(Picture::object(0x6a85_94ad)),
        Some(Picture::object(0x5a91_cee0)),
    ],
    [Some(Picture::object(0x4450_e4e0)), None],
    [Some(Picture::object(0x1d77_2052)), None],
    [Some(Picture::object(0xf412_6cc4)), None],
    [Some(Picture::object(0x4450_e4e0)), None],
    [Some(Picture::object(0xf412_6cc4)), None],
    [Some(Picture::object(0x1d77_2052)), None],
    [Some(Picture::Image(id::FAME_RUNWAY)), None],
    [Some(Picture::Image(id::FAME_MUSIC_VIDEO)), None],
    [Some(Picture::Image(id::FAME_MOVIE_SET)), None],
    [Some(Picture::object(0x4b61_d53e)), None],
];

/// The signs each sign gets on best and worst with, 1 to 12 (the tables
/// at `0x6c5ce0` and `0x6c5d40`, two a sign).
const MOST: [[u8; 2]; 12] = [
    [3, 2],
    [1, 7],
    [12, 6],
    [2, 8],
    [9, 4],
    [11, 9],
    [6, 4],
    [12, 5],
    [12, 10],
    [11, 2],
    [10, 9],
    [8, 3],
];
const LEAST: [[u8; 2]; 12] = [
    [4, 7],
    [6, 4],
    [10, 1],
    [3, 1],
    [10, 3],
    [5, 2],
    [12, 8],
    [7, 11],
    [7, 8],
    [5, 3],
    [8, 6],
    [5, 1],
];

fn read_table(iff: &Iff, id: u16) -> Vec<String> {
    let Some(chunk) = iff.get(b"STR#", id) else {
        return Vec::new();
    };
    let Ok(table) = StringTable::parse(iff.data(chunk)) else {
        return Vec::new();
    };
    (0..table.entries.len())
        .map_while(|i| table.get(i, 1).map(str::to_owned))
        .collect()
}

fn read_optional_iff(install: &Install, relative: &str) -> Option<Iff> {
    let path = install.file(relative).ok()?;
    let bytes = std::fs::read(&path).ok()?;
    Iff::parse(bytes).ok()
}

impl Texts {
    /// Reads balloon texts from `GameData/UIText.iff`, `GameData/Live.iff`,
    /// and (when present) `GameData/fame.iff`, in English (language 1).
    pub fn load(install: &Install) -> Result<Self> {
        let path = install
            .file("GameData/UIText.iff")
            .map_err(Error::Content)?;
        let bytes = std::fs::read(&path).map_err(Error::Io)?;
        let ui_iff = Iff::parse(bytes).map_err(Error::Format)?;
        // A table missing, or one that does not parse, leaves its strings
        // empty: the balloons lose that text rather than the HUD failing
        // to open (UIText.iff itself the dialogs' labels need anyway).
        let mut out = Self::signs(
            &read_table(&ui_iff, SIGN_TEXTS),
            &read_table(&ui_iff, SIGN_NAMES),
            &read_table(&ui_iff, PANEL_LABELS),
        );
        if let Some(live) = read_optional_iff(install, "GameData/Live.iff") {
            out.set_live(
                &read_table(&live, LIVE_NEEDS),
                &read_table(&live, LIVE_PET_NEEDS),
                &read_table(&live, LIVE_PET_SKILLS),
                &read_table(&live, LIVE_REPORT_CARD),
                &read_table(&live, LIVE_SKILL_POPUPS),
            );
            out.set_relations(&read_table(&live, LIVE_RELATIONS));
            out.set_interests(
                &read_table(&live, LIVE_INTEREST_TITLES),
                &read_table(&live, LIVE_INTEREST_BODIES),
            );
        }
        if let Some(fame) = read_optional_iff(install, "GameData/fame.iff") {
            out.set_fame(&read_table(&fame, FAME_PANEL_TEXT));
        }
        Ok(out)
    }

    /// The signs' balloons from the three tables' strings, as the
    /// personality panel puts them together (`0x519e68..0x51a00f`): each
    /// sign's title, and its body followed by a line of the signs it gets
    /// on best with and one of those it gets on worst with. A missing
    /// string is left empty.
    pub fn signs(texts: &[String], names: &[String], labels: &[String]) -> Self {
        let get = |list: &[String], n: usize| list.get(n).cloned().unwrap_or_default();
        let name = |sign: u8| get(names, usize::from(sign) - 1);
        let signs = (0..12)
            .map(|n| {
                let [a, b] = MOST[n];
                let [c, d] = LEAST[n];
                Text {
                    title: get(texts, 2 * n),
                    body: format!(
                        "{}\n{}{}, {}\n{}{}, {}",
                        get(texts, 2 * n + 1),
                        get(labels, MOST_LABEL),
                        name(a),
                        name(b),
                        get(labels, LEAST_LABEL),
                        name(c),
                        name(d),
                    ),
                    pictures: [None, None],
                }
            })
            .collect();
        Self {
            signs,
            sign_names: names.iter().take(12).cloned().collect(),
            ..Self::default()
        }
    }

    /// A family portrait's balloon (`0x51b8de..0x51b9d8`), for a person whose
    /// person data 70 is `sign` and whose character file's catalog strings
    /// give `bio` (`0x4e9a81` → `0x457d3b`: the second string).
    ///
    /// The original first copies the person's name into the title, then
    /// replaces it with an empty string (`0x51b963`), so the title is only
    /// the sign: `" (Sign)"`, the sign held to 12 (`0x4842de`), when it is
    /// above 0 (`0x51b96f`), and empty otherwise. Ours leaves the sign out
    /// when the install's table has no name for it.
    pub fn portrait(&self, sign: u8, bio: &str) -> Text {
        let name = (sign > 0)
            .then(|| self.sign_names.get(usize::from(sign.min(12)) - 1))
            .flatten()
            .filter(|name| !name.is_empty());
        Text {
            title: name.map_or_else(String::new, |name| format!("{SIGN_OPEN}{name}{SIGN_CLOSE}")),
            body: bio.to_owned(),
            pictures: [None, None],
        }
    }

    /// The balloon of `gadget` on an adult's job panel, for a person whose
    /// work is `work` and performance (person data 63) `performance`, as
    /// `0x530af1` fills it when the gadget is pressed:
    ///
    /// - **Career:** the level's title, and the hours template with
    ///   `$Start`, `$End` and `$CarTime` (the start hour plus 23, mod 24)
    ///   each replaced once by the hour as the clock writes it, then a
    ///   line break and the level's description. Without a job, its own
    ///   pair. The left picture is the career's row of the job popup
    ///   strip (row 0 without a job; none for a row the strip lacks).
    /// - **Salary:** its pair, with its own body without a job.
    /// - **Performance:** its title, and the body of the person's band:
    ///   one set with a level after theirs, another at the top of the
    ///   career, and its own body without a job.
    /// - **Friends:** its pair.
    ///
    /// A string the install lacks is left empty; without the table at all
    /// (an install with no `Live.iff`, or the open pack) there is no
    /// balloon, as for the other subpanels' help.
    pub fn job(&self, gadget: JobGadget, work: &Work, performance: i16) -> Option<Text> {
        if self.job.is_empty() {
            return None;
        }
        let get = |n: usize| self.job.get(n).cloned().unwrap_or_default();
        let level = work.level.as_ref();
        let (title, body, pictures) = match gadget {
            JobGadget::Career => {
                // Without a job the career is row 0, whatever icon the
                // words still name (a level past the career's).
                let icon = if level.is_some() { work.icon } else { 0 };
                let picture = crate::dialog::job_row(i32::from(icon)).map(|row| Picture::Row {
                    id: id::JOB_POPUP,
                    rows: 22,
                    row,
                });
                match level {
                    Some(level) => {
                        let [start, end] = level.hours;
                        let hour =
                            |hour: i32| crate::dialog::format_hour(hour.rem_euclid(24) as i16);
                        let body = get(JOB_HOURS)
                            .replacen(START_TOKEN, &hour(start), 1)
                            .replacen(END_TOKEN, &hour(end), 1)
                            .replacen(CAR_TOKEN, &hour(start.rem_euclid(24) + 23), 1);
                        (
                            level.title.clone(),
                            format!("{body}\n{}", level.description),
                            [picture, None],
                        )
                    }
                    None => (
                        get(JOB_UNEMPLOYED[0]),
                        get(JOB_UNEMPLOYED[1]),
                        [picture, None],
                    ),
                }
            }
            JobGadget::Salary => (
                get(JOB_SALARY[0]),
                get(if level.is_some() {
                    JOB_SALARY[1]
                } else {
                    JOB_SALARY_UNEMPLOYED
                }),
                [None, None],
            ),
            JobGadget::Performance => {
                let band = PERFORMANCE_BOUNDS
                    .iter()
                    .position(|&bound| performance < bound)
                    .unwrap_or(4);
                let body = match (level, work.promotes) {
                    (None, _) => JOB_PERFORMANCE_UNEMPLOYED,
                    (Some(_), true) => JOB_PERFORMANCE_BANDS[band],
                    (Some(_), false) => JOB_PERFORMANCE_TOP_BANDS[band],
                };
                (get(JOB_PERFORMANCE), get(body), [None, None])
            }
            JobGadget::Friends => (get(JOB_FRIENDS[0]), get(JOB_FRIENDS[1]), [None, None]),
        };
        Some(Text {
            title,
            body,
            pictures,
        })
    }

    /// Populates the `Live.iff` balloon tables (Needs `STR# 130`, Pet Needs
    /// `STR# 180`, Pet Skills `STR# 172`, Report Card `STR# 139`, and
    /// Skill popups `STR# 137`).
    pub fn set_live(
        &mut self,
        needs: &[String],
        pet_needs: &[String],
        pet_skills: &[String],
        report_card: &[String],
        skill_popups: &[String],
    ) {
        let get = |list: &[String], n: usize| list.get(n).cloned().unwrap_or_default();
        if !needs.is_empty() {
            // STR# 130[0] is the panel header "Needs"; meters read pairs
            // starting at index 1 (0x519654..0x519723, 0x5130a7..0x51311e).
            self.needs = (0..8)
                .map(|i| Text {
                    title: get(needs, 1 + 2 * i),
                    body: get(needs, 2 + 2 * i),
                    pictures: NEED_PICTURES[i],
                })
                .collect();
        }
        if !pet_needs.is_empty() {
            // STR# 180[0] is "Needs"; pet meters read pairs from index 1
            // (0x519823..0x51995d).
            self.pet_needs = (0..8)
                .map(|i| Text {
                    title: get(pet_needs, 1 + 2 * i),
                    body: get(pet_needs, 2 + 2 * i),
                    pictures: PET_NEED_PICTURES[i],
                })
                .collect();
        }
        if !pet_skills.is_empty() {
            // Dog reads pairs 0, 1, 2 (0x531895..0x5319a0). Cat reads 0, 1, 2
            // then overwrites slot 0 with pair 3 (Hunting, 0x532300..0x532435).
            // Both panels' GUID table at 0x6f4458..0x6f446c is all zero.
            self.dog_skills = (0..3)
                .map(|i| Text {
                    title: get(pet_skills, 2 * i),
                    body: get(pet_skills, 2 * i + 1),
                    pictures: [None, None],
                })
                .collect();
            self.cat_skills = [3, 1, 2]
                .into_iter()
                .map(|pair| Text {
                    title: get(pet_skills, 2 * pair),
                    body: get(pet_skills, 2 * pair + 1),
                    pictures: [None, None],
                })
                .collect();
        }
        if !report_card.is_empty() {
            // STR# 139[0] is "Report Card"; [1] title, [2] body (0x532aae..0x532c83).
            self.report_card = Some(Text {
                title: get(report_card, 1),
                body: get(report_card, 2),
                pictures: REPORT_CARD_PICTURES,
            });
        }
        if !skill_popups.is_empty() {
            self.job = skill_popups.to_vec();
            // STR# 137 first 6 pairs for Superstar skill buttons (0x52c1de..0x52c2b5).
            self.fame_skills = (0..6)
                .map(|i| Text {
                    title: get(skill_popups, 2 * i),
                    body: get(skill_popups, 2 * i + 1),
                    pictures: FAME_SKILL_PICTURES[i],
                })
                .collect();
        }
    }

    /// Populates the Superstar `fame.iff STR# 1` balloon texts
    /// (`0x52bd10..0x52bf72`): 11 fame-level pairs at indices `13..35` and
    /// the friends total starpower pair at indices `37..=38`.
    pub fn set_fame(&mut self, fame_panel: &[String]) {
        if fame_panel.is_empty() {
            return;
        }
        let get = |n: usize| fame_panel.get(n).cloned().unwrap_or_default();
        self.fame_levels = (0..11)
            .map(|level| Text {
                title: get(13 + 2 * level),
                body: get(14 + 2 * level),
                pictures: FAME_LEVEL_PICTURES[level],
            })
            .collect();
        self.fame_friends = Some(Text {
            title: get(37),
            body: get(38),
            pictures: [None, None],
        });
    }

    /// Populates the Relationships card balloon strings from `Live.iff STR# 132`
    /// (`0x51d756` -> `0x527ef7`): entry 0 is the panel title, pairs `1..=10`
    /// are the 5 score-band `(title, body)` entries, `11..=12` are friends, and
    /// `13..=14` are pink-heart/love.
    pub fn set_relations(&mut self, table: &[String]) {
        if table.is_empty() {
            return;
        }
        let get = |n: usize| table.get(n).cloned().unwrap_or_default();
        self.relations = Some(RelationTexts {
            bands: std::array::from_fn(|i| [get(1 + 2 * i), get(2 + 2 * i)]),
            friends: [get(11), get(12)],
            crush: [get(13), get(14)],
        });
    }

    /// Populates the 19 Interests panel balloon entries from `Live.iff STR# 140`
    /// (titles) and `STR# 142` (bodies) at indices `1..=19` (`0x50f171`).
    pub fn set_interests(&mut self, titles: &[String], bodies: &[String]) {
        if titles.is_empty() || bodies.is_empty() {
            return;
        }
        let get = |list: &[String], n: usize| list.get(n).cloned().unwrap_or_default();
        self.interests = (0..19)
            .map(|i| Text {
                title: get(titles, 1 + i),
                body: get(bodies, 1 + i),
                pictures: [None, None],
            })
            .collect();
    }

    /// Builds a Relationships card balloon (`0x528bdd`) for `relation` using
    /// `full_name` (`0x4e9af8`), resolved zodiac `sign` (`0` for none, else
    /// `1..=12` from `0x528c6d..0x528cac`), and character `bio` (`0x4e9a81`).
    ///
    /// Returns `None` when `Live.iff STR# 132` was not loaded.
    pub fn relation(
        &self,
        relation: &Relation,
        full_name: &str,
        sign: u8,
        bio: &str,
    ) -> Option<Text> {
        let rel = self.relations.as_ref()?;
        let band = RELATION_BOUNDS
            .iter()
            .position(|&limit| relation.lifetime <= limit)?;
        let table_idx = RELATION_BAND_INDEX[band];
        let [title, desc] = if table_idx == 2 {
            if relation.pink_heart {
                &rel.crush
            } else if relation.friends {
                &rel.friends
            } else {
                &rel.bands[2]
            }
        } else {
            &rel.bands[table_idx]
        };
        let mut bio_block = full_name.to_owned();
        if !bio_block.is_empty() {
            if sign > 0
                && let Some(sign_name) = self
                    .sign_names
                    .get(usize::from(sign.min(12)) - 1)
                    .filter(|name| !name.is_empty())
            {
                bio_block.push_str(SIGN_OPEN);
                bio_block.push_str(sign_name);
                bio_block.push_str(SIGN_CLOSE);
            }
            bio_block.push_str(RELATION_NAME_SEP);
        }
        bio_block.push_str(bio);
        let mut body = desc.clone();
        if !body.is_empty() {
            body.push_str(RELATION_BODY_SEP);
        }
        body.push_str(&bio_block);
        Some(Text {
            title: title.clone(),
            body,
            pictures: [None, None],
        })
    }

    /// What `help` shows; `None` if out of range or its table was not loaded.
    pub fn get(&self, help: Help) -> Option<&Text> {
        match help {
            Help::Sign(sign) => self.signs.get(usize::from(sign).checked_sub(1)?),
            Help::Need { pet: false, index } => self.needs.get(usize::from(index)),
            Help::Need { pet: true, index } => self.pet_needs.get(usize::from(index)),
            Help::PetSkill { cat: false, index } => self.dog_skills.get(usize::from(index)),
            Help::PetSkill { cat: true, index } => self.cat_skills.get(usize::from(index)),
            Help::ReportCard => self.report_card.as_ref(),
            Help::FameSkill(index) | Help::JobSkill(index) => {
                self.fame_skills.get(usize::from(index))
            }
            Help::FameLevel(level) => self.fame_levels.get(usize::from(level)),
            Help::FameFriends => self.fame_friends.as_ref(),
            Help::Interest(index) => self.interests.get(usize::from(index)),
            // Made dynamically from the person/neighbor: [`Texts::portrait`],
            // [`Texts::job`], and [`Texts::relation`].
            Help::Portrait { .. } | Help::JobGadget(_) | Help::Relation(_) => None,
        }
    }
}

/// Formats a neighbor's full name for a Relationships card balloon (`0x4e9af8`):
/// first name, optionally followed by `" "` and the family surname (`0x4e9b8b`)
/// whenever an eligible non-empty surname is present (preserving the leading
/// space even when the first name is empty, as `0x4e9b8b` does).
pub fn format_relation_full_name(first: &str, surname: &str) -> String {
    if surname.is_empty() {
        first.to_owned()
    } else {
        format!("{first} {surname}")
    }
}

/// A balloon laid out: where it goes, its text broken into lines, and its
/// left/right picture slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balloon {
    pub rect: Rect,
    pub title: String,
    pub lines: Vec<String>,
    /// Left text edge inside `rect` before [`TEXT_INDENT`] (`5` without a left
    /// picture, `168` with one, `0x50fc83..0x50fc9c`).
    pub text_left: i32,
    pub pictures: [Option<Picture>; 2],
}

impl Balloon {
    /// Object GUIDs referenced by this balloon's picture slots, for
    /// pre-loading via [`Thumbnails::read_balloon`].
    pub fn objects(&self) -> impl Iterator<Item = u32> + '_ {
        self.pictures.iter().filter_map(|slot| match slot {
            Some(Picture::Object { guid, .. }) => Some(*guid),
            _ => None,
        })
    }
}

/// Lays `text` out in a balloon over `owner`, the subpanel that asked
/// for it (`0x50fc30`). The body is broken to the text's width (narrowed
/// by any left or right picture slot); the balloon is as tall as the
/// title's line and the body's lines, plus [`PADDING`], and at least
/// [`MIN_HEIGHT`]. Its right edge is the owner's and its bottom the
/// owner's top.
///
/// The owner is taken 50 lower when it is 150 tall: only the live panel,
/// the portraits' owner, is, and that caller passes the rect already
/// moved (the strip), so this does not move it again.
///
/// **Not ported:** the 50 pixels more an East Asian language takes.
pub fn lay_out(art: &Art, text: &Text, owner: Rect) -> Balloon {
    let text_left = if text.pictures[0].is_some() {
        SLOT_WIDTH
    } else {
        TEXT_LEFT
    };
    let text_right = if text.pictures[1].is_some() {
        RIGHT_SLOT_X
    } else {
        TEXT_RIGHT
    };
    let title_line = art.font(TITLE_FONT).map_or(0, |f| f.line_height);
    let (body_line, lines) = art.font(BODY_FONT).map_or((0, Vec::new()), |f| {
        (
            f.line_height,
            f.break_lines(&text.body, text_right - text_left),
        )
    });
    let count = i32::try_from(lines.len()).unwrap_or(i32::MAX);
    let mut inner = title_line.saturating_add(body_line.saturating_mul(count));
    if inner.saturating_add(PADDING) < MIN_HEIGHT {
        inner = MIN_HEIGHT - PADDING;
    }
    let height = inner.saturating_add(PADDING);
    let right = owner.x.saturating_add(owner.width);
    // The original runs at 800 by 600 or more, where the balloon always
    // fits. In a smaller window it goes where the same sum puts it, partly
    // off the screen, and never over the panel whose control closes it.
    Balloon {
        rect: Rect::new(
            right.saturating_sub(WIDTH),
            owner.y.saturating_sub(height),
            WIDTH,
            height,
        ),
        title: text.title.clone(),
        lines,
        text_left,
        pictures: text.pictures,
    }
}

/// Computes the vertical span `(top, height)` of picture slot `slot_index`
/// inside a balloon of `balloon_height` on a screen of `frame_width`
/// (`0x50fef5..0x50ff91`): at widescreen widths `>= 1024`, slot 0 subtracts
/// `50` from the effective layout height while still clamping `bottom` to
/// `balloon_height` (preserving exact 800×600 and 1024×768 parity while
/// preventing a 50 px discontinuity at `1024 → 1025`).
pub fn slot_vertical(slot_index: usize, balloon_height: i32, frame_width: u32) -> (i32, i32) {
    let effective = if slot_index == 0 && frame_width >= 1024 {
        balloon_height.saturating_sub(50)
    } else {
        balloon_height
    };
    let mut top = 0;
    let mut bottom = SLOT_HEIGHT;
    if effective > bottom - top {
        let dy = (effective - (bottom - top)) / 2 - top;
        top += dy;
        bottom += dy;
        if bottom > balloon_height {
            let shift = balloon_height - bottom;
            top += shift;
            bottom += shift;
        }
        let expand = (effective - (bottom - top)) / 2 - 5;
        top -= expand;
        bottom += expand;
    }
    (top, (bottom - top).max(0))
}

/// Draws `balloon` without isometric object pictures.
pub fn draw(frame: &mut Frame, art: &Art, balloon: &Balloon) {
    draw_with_thumbnails(frame, art, None, balloon);
}

/// Draws `balloon`: the background's corners, its edges and middle
/// repeated from their top left to fill the rest (`0x5df45d`), the left
/// and right picture slots (`0x50fef5..0x50fff9`, `0x510547`), and then
/// the title and as many of the body's lines as start above the body's
/// bottom, in the labels' colour, left aligned.
pub fn draw_with_thumbnails(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
) {
    let screen_width = frame.width();
    draw_with_thumbnails_inner(frame, art, thumbnails, balloon, screen_width);
}

/// Draws `balloon` composited at `alpha` (`0` = fully transparent, `255` =
/// opaque), matching `cWinBalloon`'s 250 ms fade-in / fade-out animation
/// (`0x50f882..0x50fbdc`, `0x5e8c93..0x5e8e10`).
///
/// Pair with [`BalloonFadeState::alpha`] when Interface Effects are enabled,
/// or offset `balloon.rect.y` by [`BalloonFadeState::slide_offset_y`] and pass
/// `255` when Interface Effects are disabled.
pub fn draw_with_alpha(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        draw_with_thumbnails(frame, art, thumbnails, balloon);
        return;
    }
    let screen_width = frame.width();
    composite(frame, balloon.rect, alpha, |scratch, [x0, y0]| {
        let mut shifted = balloon.clone();
        shifted.rect.x -= x0;
        shifted.rect.y -= y0;
        draw_with_thumbnails_inner(scratch, art, thumbnails, &shifted, screen_width);
    });
}

/// Composites what `draw` draws inside `rect` onto `frame` at `alpha`, as
/// `cTSWinFade` fades a window (`0x5e8c93..0x5e8e10`). `draw` gets a
/// scratch frame holding the part of `frame` under `rect` (clipped to it)
/// and that part's top left, to subtract from what it places; the pixels
/// it changes are blended back at `alpha`, the others left bit-exact.
pub fn composite(
    frame: &mut Frame,
    rect: Rect,
    alpha: u8,
    draw: impl FnOnce(&mut Frame, [i32; 2]),
) {
    if alpha == 0 {
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let x0 = rect.x.clamp(0, fw);
    let y0 = rect.y.clamp(0, fh);
    let x1 = rect.x.saturating_add(rect.width).clamp(x0, fw);
    let y1 = rect.y.saturating_add(rect.height).clamp(y0, fh);
    let w = (x1 - x0) as u32;
    let h = (y1 - y0) as u32;
    if w == 0 || h == 0 {
        return;
    }
    // Render into a clipped scratch frame seeded with the existing background
    // so untouched pixels outside rounded corners stay bit-exact, then alpha
    // blend changed pixels back onto `frame`.
    let mut scratch = Frame::new(w, h, [0, 0, 0]);
    for sy in 0..h as i32 {
        for sx in 0..w as i32 {
            if let Some(bg) = frame.pixel(x0 + sx, y0 + sy) {
                scratch.blend(sx, sy, bg, 255);
            }
        }
    }
    draw(&mut scratch, [x0, y0]);
    for sy in 0..h as i32 {
        for sx in 0..w as i32 {
            if let (Some(src), Some(bg)) = (scratch.pixel(sx, sy), frame.pixel(x0 + sx, y0 + sy))
                && src != bg
            {
                frame.blend(x0 + sx, y0 + sy, src, alpha);
            }
        }
    }
}

fn draw_with_thumbnails_inner(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
    screen_width: u32,
) {
    let r = balloon.rect;
    if let Some(back) = art.image(BACKGROUND) {
        let (right, bottom) = (r.x.saturating_add(r.width), r.y.saturating_add(r.height));
        let columns = [
            (r.x, TILE, 0),
            (r.x + TILE, r.width - 2 * TILE, TILE),
            (right - TILE, TILE, 2 * TILE),
        ];
        let rows = [
            (r.y, TILE, 0),
            (r.y + TILE, r.height - 2 * TILE, TILE),
            (bottom - TILE, TILE, 2 * TILE),
        ];
        for &(y, height, sy) in &rows {
            for &(x, width, sx) in &columns {
                tile(
                    frame,
                    back,
                    Rect::new(sx, sy, TILE, TILE),
                    Rect::new(x, y, width, height),
                );
            }
        }
    }
    for (slot_index, picture) in balloon.pictures.iter().enumerate() {
        let Some(picture) = picture else { continue };
        let (slot_y, slot_h) = slot_vertical(slot_index, r.height, screen_width);
        let slot_x = if slot_index == 0 { 0 } else { RIGHT_SLOT_X };
        let slot = Rect::new(
            r.x.saturating_add(slot_x),
            r.y.saturating_add(slot_y),
            SLOT_WIDTH,
            slot_h,
        );
        draw_picture(frame, art, thumbnails, *picture, slot);
    }
    let left = r.x.saturating_add(balloon.text_left + TEXT_INDENT);
    if let Some(font) = art.font(TITLE_FONT) {
        font.draw(
            frame,
            &balloon.title,
            [left, r.y.saturating_add(TITLE_TOP)],
            LABEL,
        );
    }
    if let (Some(title), Some(font)) = (art.font(TITLE_FONT), art.font(BODY_FONT)) {
        let top = r.y.saturating_add(TITLE_TOP + title.line_height);
        // The body's box ends 12 above the balloon's bottom.
        let bottom = r.y.saturating_add(r.height - PADDING + TITLE_TOP);
        let mut y = top;
        for line in &balloon.lines {
            if y >= bottom {
                break;
            }
            font.draw(frame, line, [left, y], LABEL);
            y = y.saturating_add(font.line_height.max(1));
        }
    }
}

/// Draws one picture slot centered inside `slot` (`0x510547`):
/// - `Picture::Image` and `Picture::Row` follow `0x5105cb..0x51065d` (center
///   using truncation toward zero whenever the slot is larger than the image).
/// - `Picture::Object` draws the object's rendered isometric sprite
///   (`0x4e5306 -> 0x4384c8`) via [`Thumbnails::balloon_picture`], centered
///   and clipped to `slot` (`0x4e5544`).
fn draw_picture(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    picture: Picture,
    slot: Rect,
) {
    let center = |w: i32, h: i32| {
        let x = if slot.width > w {
            slot.x.saturating_add((slot.width - w) / 2)
        } else {
            slot.x
        };
        let y = if slot.height > h {
            slot.y.saturating_add((slot.height - h) / 2)
        } else {
            slot.y
        };
        [x, y]
    };
    match picture {
        Picture::Image(id) => {
            let Some(image) = art.image(id) else { return };
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height).unwrap_or(0);
            frame.draw(image, Rect::new(0, 0, w, h), center(w, h));
        }
        Picture::Row { id, rows, row } => {
            let Some(image) = art.image(id) else { return };
            let rows = rows.max(1);
            if row >= rows {
                return;
            }
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height / rows).unwrap_or(0);
            let Some(sy) = h.checked_mul(i32::try_from(row).unwrap_or(i32::MAX)) else {
                return;
            };
            frame.draw(image, Rect::new(0, sy, w, h), center(w, h));
        }
        Picture::Object { guid, zoom } => {
            let Some(image) =
                thumbnails.and_then(|t| t.balloon_picture(guid, zoom, slot.width, slot.height))
            else {
                return;
            };
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height).unwrap_or(0);
            let dx = (slot.width - w) / 2;
            let dy = (slot.height - h) / 2;
            let src_x = (-dx).max(0);
            let src_y = (-dy).max(0);
            let dst_x = slot.x.saturating_add(dx.max(0));
            let dst_y = slot.y.saturating_add(dy.max(0));
            let draw_w = (w - src_x).min(slot.width - dx.max(0));
            let draw_h = (h - src_y).min(slot.height - dy.max(0));
            if draw_w > 0 && draw_h > 0 {
                frame.draw(
                    image,
                    Rect::new(src_x, src_y, draw_w, draw_h),
                    [dst_x, dst_y],
                );
            }
        }
    }
}

/// Fills `target` with copies of `source`, the first at its top left.
fn tile(frame: &mut Frame, image: &sims_formats::bitmap::Image, source: Rect, target: Rect) {
    if source.width <= 0 || source.height <= 0 {
        return;
    }
    let mut y = 0;
    while y < target.height {
        let mut x = 0;
        while x < target.width {
            let part = Rect::new(
                source.x,
                source.y,
                source.width.min(target.width - x),
                source.height.min(target.height - y),
            );
            frame.draw(image, part, [target.x + x, target.y + y]);
            x += source.width;
        }
        y += source.height;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_balloon_names_the_signs_it_gets_on_with() {
        let texts: Vec<String> = (0..24).map(|n| format!("t{n}")).collect();
        let names: Vec<String> = (1..=12).map(|n| format!("s{n}")).collect();
        let labels: Vec<String> = (0..8).map(|n| format!("l{n}: ")).collect();
        let t = Texts::signs(&texts, &names, &labels);
        // Taurus: Aries and Libra, then Virgo and Cancer.
        let taurus = t.get(Help::Sign(2)).unwrap();
        assert_eq!(taurus.title, "t2");
        assert_eq!(taurus.body, "t3\nl6: s1, s7\nl7: s6, s4");
        assert!(t.get(Help::Sign(0)).is_none());
        assert!(t.get(Help::Sign(13)).is_none());
        assert_eq!(t.get(Help::Sign(12)).unwrap().title, "t22");
    }

    #[test]
    fn missing_strings_leave_the_balloon_empty_where_they_go() {
        let t = Texts::signs(&[], &[], &[]);
        assert_eq!(t.get(Help::Sign(1)).unwrap().body, "\n, \n, ");
    }

    #[test]
    fn live_and_fame_texts_map_all_variants_and_pictures() {
        let mut t = Texts::default();
        let needs: Vec<String> = (0..17).map(|n| format!("n{n}")).collect();
        let pet_needs: Vec<String> = (0..17).map(|n| format!("pn{n}")).collect();
        let pet_skills: Vec<String> = (0..8).map(|n| format!("ps{n}")).collect();
        let report: Vec<String> = vec!["Report Card".into(), "Grades".into(), "Study hard".into()];
        let skill_popups: Vec<String> = (0..12).map(|n| format!("sk{n}")).collect();
        let fame: Vec<String> = (0..39).map(|n| format!("f{n}")).collect();
        t.set_live(&needs, &pet_needs, &pet_skills, &report, &skill_popups);
        t.set_fame(&fame);

        // Hunger (index 0) skips header n0 -> n1 / n2 with two object GUIDs.
        let hunger = t
            .get(Help::Need {
                pet: false,
                index: 0,
            })
            .unwrap();
        assert_eq!((hunger.title.as_str(), hunger.body.as_str()), ("n1", "n2"));
        assert_eq!(
            hunger.pictures,
            [
                Some(Picture::object(0xb947_55df)),
                Some(Picture::object_zoom(0xff9f_18e0, 2))
            ]
        );
        // Social (index 5) uses UIGraphics bitmap 3750 in slot 0 and none in slot 1.
        let social = t
            .get(Help::Need {
                pet: true,
                index: 5,
            })
            .unwrap();
        assert_eq!(
            (social.title.as_str(), social.body.as_str()),
            ("pn11", "pn12")
        );
        assert_eq!(social.pictures, [Some(Picture::Image(3750)), None]);
        // Dog skill 0 is pair 0 (ps0/ps1); Cat skill 0 is pair 3 (ps6/ps7, Hunting).
        let dog0 = t
            .get(Help::PetSkill {
                cat: false,
                index: 0,
            })
            .unwrap();
        let cat0 = t
            .get(Help::PetSkill {
                cat: true,
                index: 0,
            })
            .unwrap();
        let cat1 = t
            .get(Help::PetSkill {
                cat: true,
                index: 1,
            })
            .unwrap();
        assert_eq!((dog0.title.as_str(), dog0.body.as_str()), ("ps0", "ps1"));
        assert_eq!((cat0.title.as_str(), cat0.body.as_str()), ("ps6", "ps7"));
        assert_eq!((cat1.title.as_str(), cat1.body.as_str()), ("ps2", "ps3"));
        assert_eq!(cat0.pictures, [None, None]);
        // Report Card uses row 11 of JOB_POPUP (4905).
        let rc = t.get(Help::ReportCard).unwrap();
        assert_eq!(
            (rc.title.as_str(), rc.body.as_str()),
            ("Grades", "Study hard")
        );
        assert_eq!(rc.pictures, REPORT_CARD_PICTURES);
        // Superstar fame levels 7/8/9 map to bitmaps 278/280/279.
        assert_eq!(
            t.get(Help::FameLevel(7)).unwrap().pictures,
            [Some(Picture::Image(278)), None]
        );
        assert_eq!(
            t.get(Help::FameLevel(8)).unwrap().pictures,
            [Some(Picture::Image(280)), None]
        );
        assert_eq!(
            t.get(Help::FameLevel(9)).unwrap().pictures,
            [Some(Picture::Image(279)), None]
        );
        assert_eq!(t.get(Help::FameFriends).unwrap().title, "f37");
        assert_eq!(t.get(Help::FameFriends).unwrap().body, "f38");
        assert_eq!(t.get(Help::FameSkill(5)).unwrap().title, "sk10");
        assert_eq!(
            t.get(Help::FameSkill(5)).unwrap().pictures,
            [
                Some(Picture::object(0x9fb2_23ce)),
                Some(Picture::object(0x1120_39a0))
            ]
        );
        // Pet Hunger right slot also carries zoom 2 override (`0x6f3914`).
        assert_eq!(
            t.get(Help::Need {
                pet: true,
                index: 0,
            })
            .unwrap()
            .pictures,
            [
                Some(Picture::object(0x8eec_19f7)),
                Some(Picture::object_zoom(0xffc0_ea58, 2)),
            ]
        );
        // 0x50ff18..0x50ff36: at width 1024, slot 0 subtracts 50 from effective height.
        assert_eq!(slot_vertical(0, 200, 800), (5, 189));
        assert_eq!(slot_vertical(0, 200, 1024), (5, 139));
        assert_eq!(slot_vertical(1, 200, 1024), (5, 189));
    }

    #[test]
    fn a_balloon_sits_on_its_owner_flush_right() {
        let art = Art::default();
        let b = lay_out(&art, &Text::default(), Rect::new(413, 500, 387, 100));
        assert_eq!(b.rect, Rect::new(241, 373, WIDTH, MIN_HEIGHT));
        assert_eq!(b.text_left, TEXT_LEFT);
        // In a window smaller than the original's least, it goes where
        // the same sum puts it, off the top left, clear of the panel.
        let b = lay_out(&art, &Text::default(), Rect::new(113, 100, 387, 100));
        assert_eq!(b.rect, Rect::new(-59, -27, WIDTH, MIN_HEIGHT));
    }

    #[test]
    fn picture_slots_narrow_body_wrapping_as_the_original_does() {
        let mut art = Art::default();
        let font = crate::font::tests::font();
        art.insert_font(TITLE_FONT, font.clone());
        art.insert_font(BODY_FONT, font);
        let body = "AAAA ".repeat(40);
        let owner = Rect::new(413, 500, 387, 100);
        let plain = lay_out(
            &art,
            &Text {
                title: "T".into(),
                body: body.clone(),
                pictures: [None, None],
            },
            owner,
        );
        let one_pic = lay_out(
            &art,
            &Text {
                title: "T".into(),
                body: body.clone(),
                pictures: [Some(Picture::Image(id::SOCIAL_POPUP)), None],
            },
            owner,
        );
        let two_pics = lay_out(
            &art,
            &Text {
                title: "T".into(),
                body,
                pictures: [
                    Some(Picture::object(0xb947_55df)),
                    Some(Picture::object_zoom(0xff9f_18e0, 2)),
                ],
            },
            owner,
        );
        assert_eq!(plain.text_left, 5);
        assert_eq!(one_pic.text_left, 168);
        assert_eq!(two_pics.text_left, 168);
        // Narrower text column wraps into more lines and grows taller.
        assert!(plain.lines.len() < one_pic.lines.len());
        assert!(one_pic.lines.len() < two_pics.lines.len());
        assert!(two_pics.rect.height >= one_pic.rect.height);
    }

    #[test]
    fn a_balloon_grows_with_its_body() {
        let mut art = Art::default();
        let font = crate::font::tests::font();
        let line = font.line_height;
        art.insert_font(TITLE_FONT, font.clone());
        art.insert_font(BODY_FONT, font);
        let text = |lines: usize| Text {
            title: "A".into(),
            body: vec!["A"; lines].join("\n"),
            pictures: [None, None],
        };
        let owner = Rect::new(413, 500, 387, 100);
        // Short text takes the least height.
        assert_eq!(lay_out(&art, &text(1), owner).rect.height, MIN_HEIGHT);
        // Enough lines to pass it: the title's, the body's and 24.
        let n = usize::try_from((MIN_HEIGHT / line) + 1).unwrap();
        let b = lay_out(&art, &text(n), owner);
        assert_eq!(b.lines.len(), n);
        let height = line * (1 + i32::try_from(n).unwrap()) + PADDING;
        assert_eq!(b.rect, Rect::new(241, 500 - height, WIDTH, height));
    }

    #[test]
    fn balloon_fade_state_ramps_over_250ms_and_reverses_smoothly() {
        let mut fade = BalloonFadeState::default();
        assert!(!fade.is_visible(0));
        assert_eq!(fade.alpha(0), 0);

        fade.open(1000);
        assert!(fade.is_visible(1000));
        assert_eq!(fade.alpha(1000), 0);
        assert_eq!(fade.alpha(1125), 128);
        assert_eq!(fade.alpha(1250), 255);
        assert_eq!(fade.alpha(2000), 255);
        assert_eq!(fade.slide_offset_y(1000, 128), 128);
        assert_eq!(fade.slide_offset_y(1125, 128), 64);
        assert_eq!(fade.slide_offset_y(1250, 128), 0);

        // Close from fully open: 250 ms ramp back to 0.
        fade.close(2000);
        assert!(fade.is_visible(2125));
        assert_eq!(fade.alpha(2125), 128);
        assert_eq!(fade.alpha(2250), 0);
        assert!(!fade.is_visible(2250));

        // Reopen mid-close (at 2125 ms -> progress 0.5): resumes smoothly from
        // 0.5 -> 1.0 over (1 - 0.5) * 250 = 125 ms.
        fade.open(2125);
        assert_eq!(fade.alpha(2125), 128);
        assert_eq!(fade.alpha(2250), 255);

        // Dismissing mid-open (`0x50fb91..0x50fbb1`) starts a full 250 ms
        // `1.0 -> 0.0` ramp.
        let mut mid = BalloonFadeState::default();
        mid.open(1000);
        mid.close(1125);
        assert_eq!(mid.alpha(1125), 255);
        assert_eq!(mid.alpha(1250), 128);
        assert_eq!(mid.alpha(1375), 0);
        assert!(!mid.is_visible(1375));

        // A close and reopen on the same clock (`0x50fad3`: the fade-out is
        // still in flight) stays fully lit instead of flashing to 0.
        let mut same = BalloonFadeState::default();
        same.open(1000);
        same.close(2000);
        same.open(2000);
        assert!(same.is_open());
        assert_eq!(same.alpha(2000), 255);
        assert_eq!(same.alpha(2001), 255);
    }

    #[test]
    fn draw_with_alpha_blends_balloon_over_backdrop() {
        let mut art = Art::default();
        let font = crate::font::tests::font();
        art.insert_font(TITLE_FONT, font.clone());
        art.insert_font(BODY_FONT, font);
        art.insert(
            BACKGROUND,
            sims_formats::bitmap::Image {
                width: 36,
                height: 36,
                rgba: [200, 100, 50, 255].repeat(36 * 36),
            },
        );
        let balloon = lay_out(
            &art,
            &Text {
                title: "T".into(),
                body: "Body".into(),
                pictures: [None, None],
            },
            Rect::new(413, 500, 387, 100),
        );
        let bg = [20, 40, 60];
        let mut zero = Frame::new(800, 600, bg);
        draw_with_alpha(&mut zero, &art, None, &balloon, 0);
        assert_eq!(
            zero.pixel(balloon.rect.x + 20, balloon.rect.y + 20),
            Some(bg)
        );

        let mut half = Frame::new(800, 600, bg);
        draw_with_alpha(&mut half, &art, None, &balloon, 128);
        let px = half
            .pixel(balloon.rect.x + 20, balloon.rect.y + 20)
            .unwrap();
        assert!(px[0] > bg[0] && px[0] < 200);
        assert_eq!(half.pixel(0, 0), Some(bg));

        let mut full = Frame::new(800, 600, bg);
        let mut direct = Frame::new(800, 600, bg);
        draw_with_alpha(&mut full, &art, None, &balloon, 255);
        draw_with_thumbnails(&mut direct, &art, None, &balloon);
        assert_eq!(full.rgb(), direct.rgb());
    }

    /// Texts whose job table entry `n` is `J{n}`, but for the hours
    /// template, with a line break and a second `$Start`.
    fn job_texts() -> Texts {
        let mut table: Vec<String> = (0..32).map(|n| format!("J{n}")).collect();
        table[23] = "H $Start-$End/$CarTime\r\n$Start".into();
        let mut texts = Texts::default();
        texts.set_live(&[], &[], &[], &[], &table);
        texts
    }

    fn employed(promotes: bool) -> Work {
        Work {
            icon: 9,
            level: Some(crate::household::WorkLevel {
                title: "T".into(),
                salary: 155,
                hours: [9, 17],
                description: "D".into(),
            }),
            friends: 3,
            promotes,
        }
    }

    #[test]
    fn job_gadget_balloons_are_made_for_the_person() {
        let texts = job_texts();
        let text = |gadget, work: &Work, performance| texts.job(gadget, work, performance).unwrap();
        let row = |row| {
            Some(Picture::Row {
                id: id::JOB_POPUP,
                rows: 22,
                row,
            })
        };
        let work = employed(true);
        // The level's title; each token once, the car one hour before the
        // shift; then a line break and the description.
        assert_eq!(
            text(JobGadget::Career, &work, 0),
            Text {
                title: "T".into(),
                body: "H  9:00 am- 5:00 pm/ 8:00 am\r\n$Start\nD".into(),
                pictures: [row(9), None],
            }
        );
        let midnight = Work {
            level: work.level.clone().map(|level| crate::household::WorkLevel {
                hours: [0, 24],
                ..level
            }),
            ..work.clone()
        };
        assert!(
            text(JobGadget::Career, &midnight, 0)
                .body
                .starts_with("H 12:00 am-12:00 am/11:00 pm")
        );
        let salary = text(JobGadget::Salary, &work, 0);
        assert_eq!(
            (salary.title.as_str(), salary.body.as_str()),
            ("J14", "J15")
        );
        assert_eq!(salary.pictures, [None, None]);
        let friends = text(JobGadget::Friends, &work, 0);
        assert_eq!(
            (friends.title.as_str(), friends.body.as_str()),
            ("J18", "J19")
        );

        // The performance's band, at each edge, with a next level and at
        // the top of the career.
        let band = |work: &Work, performance| text(JobGadget::Performance, work, performance).body;
        let top = employed(false);
        for (performance, next, last) in [
            (-100, "J17", "J27"),
            (-61, "J17", "J27"),
            (-60, "J20", "J28"),
            (-31, "J20", "J28"),
            (-30, "J21", "J29"),
            (29, "J21", "J29"),
            (30, "J25", "J30"),
            (59, "J25", "J30"),
            (60, "J26", "J31"),
            (100, "J26", "J31"),
        ] {
            assert_eq!(band(&work, performance), next, "{performance}");
            assert_eq!(band(&top, performance), last, "{performance}");
        }
        assert_eq!(text(JobGadget::Performance, &work, 0).title, "J16");

        // Without a job: the unemployed pairs, and the first row's picture.
        let none = Work::default();
        assert_eq!(
            text(JobGadget::Career, &none, 0),
            Text {
                title: "J12".into(),
                body: "J13".into(),
                pictures: [row(0), None],
            }
        );
        assert_eq!(text(JobGadget::Salary, &none, 0).body, "J24");
        assert_eq!(text(JobGadget::Performance, &none, 99).body, "J22");
        // Past the career's levels the icon is still there: row 0 anyway.
        let past = Work {
            icon: 9,
            ..none.clone()
        };
        assert_eq!(text(JobGadget::Career, &past, 0).pictures, [row(0), None]);
        // A career the strip has no row for gets no picture.
        let odd = Work {
            icon: 22,
            level: work.level.clone(),
            ..none
        };
        assert_eq!(text(JobGadget::Career, &odd, 0).pictures, [None, None]);
        // An hour far out of range is still an hour of the day: i32::MAX
        // is 7 mod 24, i32::MIN 16, and the car leaves at 6.
        let huge = Work {
            level: work.level.clone().map(|level| crate::household::WorkLevel {
                hours: [i32::MAX, i32::MIN],
                ..level
            }),
            ..work.clone()
        };
        assert!(
            text(JobGadget::Career, &huge, 0)
                .body
                .starts_with("H  7:00 am- 4:00 pm/ 6:00 am")
        );

        // A distinct balloon for each gadget, apart from every other help.
        let ids: Vec<u32> = JobGadget::ALL
            .map(|gadget| Help::JobGadget(gadget).balloon())
            .to_vec();
        assert_eq!(ids, [39, 40, 41, 42]);
        assert!(
            JobGadget::ALL
                .iter()
                .all(|&g| Help::JobGadget(g).is_valid())
        );
        assert_eq!(texts.get(Help::JobGadget(JobGadget::Career)), None);
        // Without the install's table there is no balloon; a table too
        // short leaves the missing strings empty.
        assert_eq!(Texts::default().job(JobGadget::Career, &work, 0), None);
        let mut short = Texts::default();
        short.set_live(&[], &[], &[], &[], &["S0".to_owned()]);
        let bare = short.job(JobGadget::Salary, &work, 0).unwrap();
        assert_eq!((bare.title.as_str(), bare.body.as_str()), ("", ""));
    }

    #[test]
    fn relation_balloon_formats_all_five_bands_friends_crush_sign_and_empty_guards() {
        let sign_names: Vec<String> = (1..=12).map(|n| format!("Sign{n}")).collect();
        let mut texts = Texts::signs(&[], &sign_names, &[]);
        // Without STR# 132 loaded there is no balloon.
        assert_eq!(
            texts.relation(&Relation::default(), "Alex Doe", 2, "Bio"),
            None
        );

        let mut table = vec!["PanelTitle".to_owned()];
        for i in 0..5 {
            table.push(format!("T{i}"));
            table.push(format!("B{i}"));
        }
        table.push("TFriends".to_owned());
        table.push("BFriends".to_owned());
        table.push("TCrush".to_owned());
        table.push("BCrush".to_owned());
        texts.set_relations(&table);

        // Exact `0x528bdd` thresholds: [-59, -19, 20, 60, 100] -> [0, 3, 1, 4, 2].
        for (lifetime, expected_title, expected_desc) in [
            (-100, "T0", "B0"),
            (-59, "T0", "B0"),
            (-58, "T3", "B3"),
            (-19, "T3", "B3"),
            (-18, "T1", "B1"),
            (20, "T1", "B1"),
            (21, "T4", "B4"),
            (60, "T4", "B4"),
            (61, "T2", "B2"),
            (100, "T2", "B2"),
        ] {
            let rel = Relation {
                lifetime,
                ..Relation::default()
            };
            let got = texts
                .relation(&rel, "Alex Doe", 2, "Bio text.")
                .expect("relation balloon");
            assert_eq!(got.title, expected_title, "lifetime={lifetime}");
            assert_eq!(
                got.body,
                format!("{expected_desc}\n\nAlex Doe (Sign2) -- Bio text."),
                "lifetime={lifetime}"
            );
            assert_eq!(got.pictures, [None, None]);
        }

        // At lifetime >= 61 (band 4 / table_idx 2), pink_heart beats friends,
        // and friends beats plain band 2; at lifetime == 60 neither overrides.
        let both_high = Relation {
            lifetime: 61,
            friends: true,
            pink_heart: true,
            ..Relation::default()
        };
        assert_eq!(
            texts.relation(&both_high, "Alex", 1, "Bio").unwrap().title,
            "TCrush"
        );
        let friends_high = Relation {
            lifetime: 61,
            friends: true,
            pink_heart: false,
            ..Relation::default()
        };
        assert_eq!(
            texts
                .relation(&friends_high, "Alex", 1, "Bio")
                .unwrap()
                .title,
            "TFriends"
        );
        let both_mid = Relation {
            lifetime: 60,
            friends: true,
            pink_heart: true,
            ..Relation::default()
        };
        assert_eq!(
            texts.relation(&both_mid, "Alex", 1, "Bio").unwrap().title,
            "T4"
        );

        // sign == 0 omits " (Sign)"; sign > 12 clamps to 12; empty full_name omits " -- ".
        let rel = Relation {
            lifetime: 0,
            ..Relation::default()
        };
        assert_eq!(
            texts.relation(&rel, "Alex", 0, "Bio").unwrap().body,
            "B1\n\nAlex -- Bio"
        );
        assert_eq!(
            texts.relation(&rel, "Alex", 99, "Bio").unwrap().body,
            "B1\n\nAlex (Sign12) -- Bio"
        );
        assert_eq!(
            texts.relation(&rel, "", 3, "Only bio").unwrap().body,
            "B1\n\nOnly bio"
        );

        // Empty description omits leading "\n\n" (`0x528e19..0x528e46`).
        let mut empty_desc_table = table.clone();
        empty_desc_table[4] = String::new(); // B1
        texts.set_relations(&empty_desc_table);
        assert_eq!(
            texts.relation(&rel, "Alex", 3, "Bio").unwrap().body,
            "Alex (Sign3) -- Bio"
        );

        // Interests STR# 140 / STR# 142 (19 entries at 1..=19) and balloon IDs.
        let titles: Vec<String> = (0..20).map(|i| format!("IT{i}")).collect();
        let bodies: Vec<String> = (0..20).map(|i| format!("IB{i}")).collect();
        texts.set_interests(&titles, &bodies);
        assert_eq!(texts.get(Help::Interest(0)).unwrap().title, "IT1");
        assert_eq!(texts.get(Help::Interest(0)).unwrap().body, "IB1");
        assert_eq!(texts.get(Help::Interest(18)).unwrap().title, "IT19");
        assert_eq!(texts.get(Help::Interest(18)).unwrap().body, "IB19");
        assert_eq!(texts.get(Help::Interest(19)), None);
        assert!(!Help::Interest(19).is_valid());
        assert_eq!(Help::Interest(0).balloon(), 43);
        assert_eq!(Help::Interest(18).balloon(), 61);
        assert_eq!(Help::Relation(0).balloon(), 62);
        assert_eq!(Help::Relation(4).balloon(), 66);
        assert_eq!(Help::Relation(190).balloon(), 252);
        assert_eq!(Help::Relation(191).balloon(), 253);
        assert_eq!(Help::Relation(256).balloon(), 318);
        assert!(!Help::Relation(190).same_balloon(Help::Relation(191)));
        assert!(!Help::Relation(0).same_balloon(Help::Relation(256)));
        assert!(Help::Relation(256).same_balloon(Help::Relation(256)));
        assert_eq!(format_relation_full_name("Alex", "Doe"), "Alex Doe");
        assert_eq!(format_relation_full_name("Rex", ""), "Rex");
        assert_eq!(format_relation_full_name("", "Doe"), " Doe");
        assert_eq!(format_relation_full_name("", ""), "");
        assert_eq!(
            texts
                .relation(&rel, &format_relation_full_name("", "Doe"), 3, "Bio")
                .unwrap()
                .body,
            " Doe (Sign3) -- Bio"
        );
    }
}
