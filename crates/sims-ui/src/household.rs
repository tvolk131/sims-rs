//! What the control panel shows, read from the simulation, and the
//! portraits and first names of the household's people.

use crate::art::Art;
use crate::house::{self, House};
use crate::{Error, Result};
use sims_content::{ArchivePool, Catalog, Expansions, Index, Install};
use sims_formats::bitmap::{self, Image};
use sims_formats::career::{Career, Level};
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;
use sims_sim::World;
use std::collections::{BTreeMap, BTreeSet};

mod acquaintances;
mod careers;
mod faces;
mod fame;
mod signs;
mod snapshot;
#[cfg(test)]
mod tests;

pub use acquaintances::{
    Acquaintances, Relation, first_person_for_guid, first_relation, person_data_for_guid,
};
use acquaintances::{FAME, PERSON_KIND, pick_title, relations};
pub use careers::Careers;
pub use faces::{FACES, Faces, MOODS, TEMPLATE, THUMBNAIL};
pub(crate) use faces::{first_face, portrait_cell};
pub use fame::{Fame, friend_star_power};
pub use signs::{nearest_zodiac_sign, relation_zodiac, zodiac};
pub(crate) use snapshot::loaded_us_english;
pub use snapshot::money;
use snapshot::{decode_bounded_entry, loaded_us_english_entries};

/// Globals the clock reads (`crates/sims-vm/src/tick.rs`).
const HOURS: usize = 0;
const MINUTES: usize = 5;
/// The global that pauses the lot (`crates/sims-vm/src/tick.rs`).
const PAUSED: usize = 17;
/// The budget-mode global (`[sim + 0x50]`, `0x4f24fa`): when equal to 1,
/// the control panel hides both the funds box and the family-friends
/// counter (`0x4cfe0a`, `0x4cfe18`, `0x53b2a4..0x53b2e1`).
const BUDGET_MODE: usize = 32;

/// A person of the household, as the panel shows them.
/// Which pet species panel (`[esi + 0x114]` dog vs `[esi + 0x118]` cat) the
/// live-mode Job/Skills tab shows (`0x51d5ca`..`0x51d5f0`,
/// `0x51cbf8`..`0x51cc5a`), from `person.data[65]` (`sims_sim::neighbors::KIND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetKind {
    /// Bit 1 (`(kind >> 1) & 1 != 0`): House Breaking, Tricks, Obedience.
    Dog,
    /// Bit 2 (`(kind >> 2) & 1 != 0`, when bit 1 is clear): Hunting, Tricks, Obedience.
    Cat,
}

impl PetKind {
    /// Classifies `person.data[65]` (`word [person + 0x60e]`) in the exact bit
    /// order of `0x51d5d3`..`0x51d5e7` and `0x51cc01`..`0x51cc2e`.
    pub fn from_kind(kind: i16) -> Option<Self> {
        let bits = i32::from(kind);
        if (bits >> 1) & 1 != 0 {
            Some(Self::Dog)
        } else if (bits >> 2) & 1 != 0 {
            Some(Self::Cat)
        } else {
            None
        }
    }
}

/// Which subpanel the live-mode Job tab (`Panel::Job`, panel 3) shows for a
/// selected household Sim (`0x51d598..0x51d624`, `0x51cbf8..0x51ccf4`,
/// `0x51d09a..0x51d149`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPanel {
    /// Child Report Card (`[esi + 0x124]`, `age != 0 && age < 18`).
    ReportCard,
    /// Dog (`[esi + 0x114]`) or Cat (`[esi + 0x118]`) Pet Skills.
    PetSkills(PetKind),
    /// Superstar / Fame (`[esi + 0x11c]`, `0x4cfe2c`).
    Fame,
    /// Adult Job (`[esi + 0x110]`).
    Adult,
}

/// A household member on the lot, in the family's portrait order.
#[derive(Debug, Clone, PartialEq)]
pub struct Resident {
    /// The person's object ID.
    pub object: u16,
    pub guid: u32,
    pub motives: [f32; 16],
    /// The personality in the panel's order ([`PERSONALITY`]), in
    /// hundredths of a point (0 to 1000).
    pub personality: [i16; 5],
    /// The person's sign of the zodiac, 1 (Aries) to 12 (Pisces), as
    /// the personality panel shows it ([`zodiac`]); none for a person
    /// the panel shows no sign for.
    pub zodiac: Option<u8>,
    /// The skills in the job panel's order ([`SKILLS`]), in hundredths
    /// of a point (0 to 1000). For pets (`0x66e360`), the first three
    /// words (`[10, 12, 11]`) are House Breaking/Hunting, Tricks, and
    /// Obedience.
    pub skills: [i16; 6],
    /// The career (a `CARR` resource's ID; 0 for none) and the level in
    /// it, person data 56 and 57.
    pub job: [i16; 2],
    /// Whether `person.data[56]` resolves to a career in `work.iff`
    /// (`0x4ea701`), used by `0x4cfe2c` so Sims with a regular career stay
    /// on the Adult Job panel even if they have a nonzero fame score.
    pub has_career: bool,
    /// What the next level of the career needs of each skill, where the
    /// person has less: 0 elsewhere, and everywhere until
    /// [`Snapshot::with_careers`] fills it in.
    pub needs: [i32; 6],
    /// Whether the person is a child: person data 58, the age, under 18
    /// (0x4ea908). The job panel shows a child at school, level 0
    /// (0x4ea722).
    pub child: bool,
    /// Whether `0x51d5af`..`0x51d5bf` routes the Job tab to the child
    /// Report Card panel before checking pet bits (`age != 0 && age < 18`).
    pub school_age: bool,
    /// Whether the low bit of person data 65 is set, as the job panel
    /// tells a woman (0x4eaa75).
    pub female: bool,
    /// Whether the person is a pet: person data 65 above 1 (`0x51c61f`,
    /// `0x51ce13`, `0x51cd11`). Pets have no zodiac sign, use pet trait
    /// labels (`Live.iff STR# 170`), disable the Interests and Gifts
    /// gadget buttons, and return from those panels to Needs when selected.
    pub pet: bool,
    /// Whether the person's `person.data[65]` selects the Dog (`[esi + 0x114]`)
    /// or Cat (`[esi + 0x118]`) Pet Skills panel (`0x51d5ca`..`0x51d5f0`).
    pub pet_kind: Option<PetKind>,
    /// The job panel's performance: person data 63, or a child's data 57
    /// (0x4ea88c).
    pub performance: i16,
    /// Child Report Card grade text (`0x532dc0..0x532e0e`, `0x4034ce` reading
    /// `work.iff STR# 4097` index `performance + 1`, or `"No cJob Object!"`
    /// when `work.iff` lacks school career `-1`). Filled in by
    /// [`Snapshot::with_careers`].
    pub school_grade: String,
    /// Whether the Superstar Fame panel applies: person data 80 (`+0xa0`,
    /// fame score, `0x4cfe5c`) and person data 81 (`+0xa2`, fame level
    /// `0..=10` half-stars, `0x4051ec`).
    pub fame_score: i16,
    pub fame_level: i16,
    /// Superstar fame title (`fame.iff STR# 1[1 + fame_level]`, `0x52d3e6`),
    /// skill point targets (`0..=10`, `0x405190`), and formatted friend star
    /// power text (`0x52d1af`), filled in by [`Snapshot::with_fame`].
    pub fame_title: String,
    pub fame_needs: [i32; 6],
    pub fame_friends_text: String,
    /// What the job panel's left column shows: the default until
    /// [`Snapshot::with_careers`] fills it in.
    pub work: Work,
    /// The 19 interest scores (`0..=1000`, 100 per bar segment) in native
    /// `cWinInterests` order (`0x50f595..0x50f6a6`, [`INTEREST_WORDS`]).
    pub interests: [i16; 19],
    /// Person data 86 and 87, which choose the portrait's badge
    /// ([`Resident::portrait_badge`]).
    pub portrait_words: [i16; 2],
    /// Person data 70 as saved ([`ZODIAC`]), which the portrait's balloon
    /// reads as it is, with no sign worked out ([`Resident::balloon_sign`]).
    pub sign_word: i16,
}

impl Resident {
    /// Whether `0x4cfe2c` routes this resident to the Superstar / Fame
    /// subpanel (`[esi + 0x11c]`): Superstar pack installed (`0x40`),
    /// `person.data[80] > 0` (`fame_score > 0`), and no active regular
    /// career (`0x4ea701 == 0`).
    pub fn is_superstar(&self, superstar_pack: bool) -> bool {
        superstar_pack && self.fame_score > 0 && !self.has_career
    }

    /// The sign the portrait's balloon names (`0x51b951..0x51b98e`): 0 when
    /// person data 70 is not above 0, else the sign held to 12.
    pub fn balloon_sign(&self) -> u8 {
        self.sign_word.clamp(0, 12) as u8
    }

    /// The badge over the portrait (`0x51ec75..0x51eea6`, for each
    /// portrait in turn):
    /// - person data 87 above 0 (`0x4ea78c`): a career icon. A child's
    ///   (`0x4ea908`) is row 11. Otherwise the row is the person's career
    ///   (`0x4ea701`: person data 56, when the career is one `work.iff`
    ///   has), if under [`BADGE_ROWS`]. Otherwise the original leaves the
    ///   portrait's last badge (`0x51ed28`, `0x51ed85`); here it shows none;
    /// - otherwise person data 86 above 0 (`0x4ea7ac`): the picture that
    ///   replaces the face;
    /// - otherwise none, or the follow marker ([`PortraitBadge::Followed`])
    ///   on the portrait of the person the camera follows, which the HUD
    ///   adds from [`crate::hud::Controls::followed`] (`0x51eecc..0x51ef0f`).
    ///
    /// The career row needs [`Snapshot::with_careers`] to know the career.
    pub fn portrait_badge(&self) -> PortraitBadge {
        let [transformed, career_badge] = self.portrait_words;
        if career_badge > 0 {
            let row = if self.child {
                CHILD_BADGE_ROW
            } else if self.has_career {
                self.job[0]
            } else {
                -1
            };
            if (0..BADGE_ROWS).contains(&row) {
                PortraitBadge::Career(row)
            } else {
                PortraitBadge::None
            }
        } else if transformed > 0 {
            PortraitBadge::Transformed
        } else {
            PortraitBadge::None
        }
    }

    /// Which Job-tab subpanel (`Panel::Job`) shows for this resident in the
    /// exact priority order of `0x51d598..0x51d624`.
    pub fn job_panel(&self, superstar_pack: bool) -> JobPanel {
        if self.school_age {
            JobPanel::ReportCard
        } else if let Some(kind) = self.pet_kind {
            JobPanel::PetSkills(kind)
        } else if self.is_superstar(superstar_pack) {
            JobPanel::Fame
        } else {
            JobPanel::Adult
        }
    }
}

/// What the job panel's left column shows of a person (0x530501).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// The row of the career icons ([`crate::hud`]'s art 4902) the panel
    /// shows: the ID of the career the person has (person data 56), 0
    /// with none or one `work.iff` lacks (0x4ea701). A row the icons do
    /// not have shows none: a child's -1, school.
    pub icon: i16,
    /// The level the person is at ([`Snapshot::with_careers`]): none for a
    /// person without a career, or past its levels.
    pub level: Option<WorkLevel>,
    /// The family friends the next level of the person's career needs:
    /// its value 0, or 0 with no next level (0x4ea7cc). The panel shows
    /// it where the family has fewer ([`Snapshot::family_friends`],
    /// 0x4ea8d3).
    pub friends: i32,
    /// Whether the person's career has a level after theirs (0x4ea7cc):
    /// the performance balloon's bands differ at the top of a career
    /// (`0x530b8e..0x530c53`).
    pub promotes: bool,
}

/// A career level as the job panel shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkLevel {
    /// The level's title: a woman's where the career has one (0x4033a4).
    pub title: String,
    /// The daily pay: the level's value 17 (0x4b4513).
    pub salary: i32,
    /// The hours the level's shift starts and ends: its values 18 and 19
    /// (the level's `+0x48` and `+0x4c`, read by the career balloon at
    /// `0x530d2a..0x530e92`).
    pub hours: [i32; 2],
    /// The level's description ([`Careers::description`], the level's
    /// `+0x3b4`), empty where the career has none.
    pub description: String,
}

/// The person data words of the personality, in the panel's order: Neat,
/// Outgoing, Active, Playful and Nice (0x66c600).
pub const PERSONALITY: [usize; 5] = [7, 6, 3, 5, 2];

/// Person data word 70: the person's sign of the zodiac, 1 to 12, or
/// 0 until the personality panel works it out.
pub const ZODIAC: usize = 70;

/// The person data words of the skills, in the job panel's order:
/// Cooking, Mechanical, Charisma, Body, Logic and Creativity (0x66dfec).
pub const SKILLS: [usize; 6] = [10, 12, 11, 17, 18, 15];

/// The person data words of the 19 interests in native `cWinInterests` order
/// (`0x50f595..0x50f6a6`, UIGraphics IDs `1600..=1618`, `Live.iff STR# 140[1..=19]`):
/// - `0..=7`: Travel, Money, Politics, The 60's, Weather, Sports, Music, Outdoors (`46..=53`)
/// - `8..=11`: Child-only Toys, Aliens, Pets, School (share `46..=49`)
/// - `12..=18`: Exercise (`13`), Food (`14`), Parties (`16`), Style (`20`),
///   Hollywood (`26`), Technology (`54`), Romance (`55`).
pub const INTEREST_WORDS: [usize; 19] = [
    46, 47, 48, 49, 50, 51, 52, 53, 46, 47, 48, 49, 13, 14, 16, 20, 26, 54, 55,
];

/// One inventory token displayed in the Live HUD Gifts/Inventory subpanel
/// (`Panel::Gifts`, `4507`, `0x51e343..0x51e440`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryEntry {
    /// Native inventory token kind (`0, 4, 5` Gifts; `7` Magic; `8` Other).
    pub kind: i32,
    /// Catalog object GUID of the token.
    pub guid: u32,
    /// Quantity carried by the selected Sim.
    pub count: u16,
    /// Localized display name from the object's `CTSS` / `OBJD`.
    pub name: String,
}

/// The person data words of the career and the level in it.
const JOB: [usize; 2] = [56, 57];

/// Person data words the job panel reads: the age, the performance, and
/// the low bit of the kind for a woman (0x4ea908, 0x4ea88c, 0x4eaa75).
const AGE: usize = 58;
const PERFORMANCE: usize = 63;
/// Person data word 80 (`+0xa0`): Superstar fame score (`0x4cfe5c`).
const FAME_SCORE: usize = 80;
/// The age a person is a child under.
const GROWN: i16 = 18;
/// Person data words 86 (`+0x638`, read by `0x4ea7ac`) and 87 (`+0x63a`,
/// read by `0x4ea78c`): above 0, the portrait shows a badge
/// ([`Resident::portrait_badge`]).
const PORTRAIT_WORDS: [usize; 2] = [REPLACEMENT_WORD, 87];
/// Person data word 86 (`+0x638`): above 0, the ID of the object that
/// stands in for the person; the portrait shows the replacement picture,
/// and following them centres on that object instead (`0x51c525`).
pub const REPLACEMENT_WORD: usize = 86;
/// The rows of the career icons ([`crate::hud`]'s art 4902) the
/// portraits' badges are cut from (`0x51eb32`: 22).
pub const BADGE_ROWS: i16 = 22;
/// The row a child's career badge shows (`0x51ecd5`: the 12th icon).
const CHILD_BADGE_ROW: i16 = 11;

/// What a resident's portrait shows over the face. The live panel works
/// it out for each portrait each time it draws (`0x51b384` ->
/// `0x51eafd`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PortraitBadge {
    /// Nothing.
    #[default]
    None,
    /// A career icon: the row of the career icons, in their third state,
    /// shrunk to three quarters, in the portrait's bottom-right corner.
    Career(i16),
    /// The picture that replaces the face ([`crate::hud`]'s art 4908).
    Transformed,
    /// The follow marker (art 4601) at the portrait's top left
    /// (`0x51eeec..0x51ef0a`): the person the camera follows
    /// (`[0x6f6bac]`), when neither of the others applies.
    Followed,
}

/// Fallback text when `0x4ea722` finds no school career object (`0x532dce`, `0x6ccde8`).
pub const NO_JOB_OBJECT: &str = "No cJob Object!";
/// `work.iff` string table holding school grades (`0x403f43 -> 0x6de7d8`).
const GRADE_STRINGS: u16 = 4097;

/// The career a child is in, and the level (0x4ea722): school, `CARR`
/// 0xffff.
const SCHOOL: i16 = -1;

/// The level value of the family friends a career level needs, and of its
/// daily pay (0x403429, 0x4b4513).
const FRIENDS_NEEDED: usize = 0;
const SALARY: usize = 17;
/// The level values of its shift's start and end hours.
const SHIFT_HOURS: [usize; 2] = [18, 19];

/// Which of a career level's values is the need of each of [`SKILLS`]
/// (0x4ea823).
const SKILL_NEEDS: [usize; 6] = [1, 2, 3, 4, 5, 6];

/// The simulation state the control panel shows, copied out of a
/// [`World`] so drawing never holds the world.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub hour: i16,
    pub minute: i16,
    pub funds: i32,
    /// Whether the cluster shows the funds and family-friends counters:
    /// false when global 32 (budget mode, `[sim + 0x50]`) is 1
    /// (`0x4f24fa` → `0x4cfe0a` / `0x4cfe18` → `0x53b2a4..0x53b2e1`).
    pub show_money: bool,
    pub paused: bool,
    /// Whether the idle loop is currently holding the lot at
    /// [`sims_sim::speed::IDLE`] (`[control_panel + 0x1ec]` set by `0x46d7b5`
    /// → `0x4f688e`, cleared on `0x46d803` or speed click at
    /// `0x53a5e3`..`0x53a6e1`): `world.return_speed() >= 0 && world.speed() ==
    /// sims_sim::speed::IDLE`.
    pub idle_speed: bool,
    /// Whether the lot is residential (`0x40745f`), used to pick which
    /// family supplies [`Snapshot::family_friends`] (`0x4cfcdb`).
    /// Defaults to `true` until [`Snapshot::with_zoning`] sets it.
    pub residential: bool,
    /// Whether an emergency (fire, burglar, repo, etc.) is active on the lot:
    /// `!world.fires.is_empty()` (`[registry + 0x38]`, registered/unregistered
    /// by Generic Sims Call 10/11 at `0x44fd29 -> 0x443b6d` and
    /// `0x44fd3a -> 0x443bf7`, cleared by `clear_for_arrival` at
    /// `0x445cd7 -> 0x445e2e`). Signal `0x108` (`0x4f68a4` -> dirty bit
    /// `0x1000000` -> `0x4ce81c..0x4ce845`) stores this in `iface+0x64` to lock
    /// Buy and Build.
    pub emergency_active: bool,
    /// The household's people on the lot, in the family's member order.
    pub residents: Vec<Resident>,
    /// The selected Sim's object ID.
    pub selected: Option<u16>,
    /// The selected Sim's type GUID (`0x4e986d` → `0x4e9753`), used by
    /// [`Snapshot::selected_resident`] to match the household roster by
    /// neighbor/GUID (`0x51c5ef` → `0x4e97dc`) even if a second live
    /// instance of a household Sim is selected.
    pub selected_guid: Option<u32>,
    /// How many friends the lot's family (global 9) has, as the job panel
    /// compares it (`0x4ea8ed..0x4ea8f7`, `0x531095..0x5310a4`, `0x410260`):
    /// [`sims_sim::neighbors::Family::friends`], or 0 with no such family.
    /// [`Snapshot::with_zoning`] and [`Snapshot::with_relations`] work it
    /// out if it is out of date.
    pub family_friends: i32,
    /// How many friends the control-panel cluster displays (`[esi + 0x1d0]`,
    /// `0x4cfcdb`): the lot's family (global 9) on residential lots, or the
    /// selected Sim's family (`person.data[61]`, `0x425d69`) on
    /// non-residential lots, or 0 with no such family.
    pub cluster_friends: i32,
    /// The people the selected Sim has a relationship with, in the
    /// relationship panel's order ([`Relation`]): none until
    /// [`Snapshot::with_relations`] reads them.
    pub relations: Vec<Relation>,
    /// Whether the relationship panel's Superstar button can be pressed:
    /// the Superstar pack is installed ([`Acquaintances::superstar`]).
    /// False until [`Snapshot::with_relations`] reads it.
    pub superstar: bool,
    /// What the house panel shows: nothing until [`Snapshot::with_house`]
    /// works it out.
    pub house: House,
    /// The selected Sim's inventory tokens (`Neighbor.inventory`, `0x51e343`):
    /// empty until [`Snapshot::with_inventory`] reads them.
    pub inventory: Vec<InventoryEntry>,
}
