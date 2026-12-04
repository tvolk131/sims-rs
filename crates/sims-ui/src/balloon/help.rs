//! What a balloon shows: the pictures, the help a control asks for, and
//! the job panel's gadgets.

#[cfg(doc)]
use super::Texts;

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
    /// A person's face, by the GUID of their type: the first 45 by 45 of
    /// their faces (`0x4e92a8` hands the neighbor's face bitmap, and
    /// `0x521707..0x52172a` attaches its `(0, 0, 45, 45)` through
    /// `0x5104a1`). The HUD crops it into the balloon as it lays the
    /// balloon out, since a balloon's draw has no faces.
    Face(u32),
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
    /// One of the personality panel's five rows, `0..5` in panel order
    /// (vtable `0x66c7c4`): a press on the row's label opens the row's
    /// balloon (`0x51bf4b..0x51bfb3`). Its text is the row's for the
    /// selected person's band and kind ([`Texts::personality`],
    /// `0x5215c2`), with their face.
    Trait(u8),
    /// One of the house panel's nine labels, `0..9`: the five ratings,
    /// then the square feet, bedrooms, bathrooms and lot (`0x52df06..`,
    /// list `[esi + 0xdc]`). A press opens its balloon (`0x52e857..`),
    /// whose text is `Live.iff STR# 135` pair `index` (`0x52e138..`).
    House(u8),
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
    /// - Personality rows (`0x51bf4b..0x51bfb3`): the row's own balloon
    ///   descriptor (`[row + 0x19c]`).
    /// - House labels (`0x52e8fd..0x52e908`): the clicked label.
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
            // Past every relation slot.
            Self::Trait(index) => 0x2_0000 + u32::from(index.min(4)),
            Self::House(index) => 0x2_0010 + u32::from(index.min(8)),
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
            (Self::Trait(a), Self::Trait(b)) | (Self::House(a), Self::House(b)) => a == b,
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
            Self::Trait(index) => index < 5,
            Self::House(index) => index < 9,
        }
    }
}
