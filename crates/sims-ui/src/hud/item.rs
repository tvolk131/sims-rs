//! What the layout makes: an item's cell, kind and alignment, the shared colors, and which modes and speeds the lot allows.

use super::*;

/// A button's cells: the original keeps four states side by side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cell {
    Normal = 0,
    Selected = 1,
    Hover = 2,
    Disabled = 3,
}

/// One thing the panel draws or the player can press.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub rect: Rect,
    pub kind: Kind,
    /// What pressing it asks for.
    pub command: Option<Command>,
}

/// What an [`Item`] is.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A whole bitmap.
    Image(i32),
    /// The strip's background, its last column stretched.
    Stretched(i32),
    /// A cell of a button strip of `cells` cells. A disabled button has
    /// no command.
    Button { id: i32, cells: u32, selected: bool },
    /// A 6-cell checkbox or radio toggle (`optcheckbox.bmp` 4953 or
    /// `optradio.bmp` 4954, `0x5e3be6..0x5e3c3e`).
    Toggle { id: i32, checked: bool },
    /// A horizontal 11-step (`0..=10`) Sound volume slider (`cTSWinSlider`,
    /// `0x5f6091..0x5f6232`).
    Slider { channel: VolumeChannel, value: u8 },
    /// A fixed cell of a button strip of `cells` cells.
    Cell { id: i32, cells: u32, cell: u32 },
    /// The cluster's family-friends count (`[esi + 0x1d0]`, `0x539219`,
    /// `0x4cfcdb`), right-aligned immediately to the left of the
    /// `$9,999,999`-wide funds box ending at `rect.x + rect.width`.
    Friends(i32),
    /// The pause button (`id::PAUSE`, 4 columns by 2 rows, `0x538cd8`,
    /// `0x5e4b0f`): column 0 normal, 1 selected (`paused`), 2 hover,
    /// 3 disabled (`0x5e3b40`); row 1 when `lit` (toggled every 500 ms
    /// while paused at `0x53b500..0x53b528`, or steady row 1 while
    /// unpaused outside Live mode at `0x53b55c..0x53b690 -> 0x53b736`).
    Pause { paused: bool, lit: bool },
    /// A resident's portrait, and the badge drawn over its corner
    /// (0x51eafd).
    Portrait {
        guid: u32,
        selected: bool,
        badge: PortraitBadge,
    },
    /// Part of a mood bar bitmap.
    Bars { id: i32, source: Rect },
    /// Text in font `size`, aligned in `rect`.
    Text {
        text: String,
        size: u8,
        rgb: [u8; 3],
        align: Align,
    },
    /// A motive meter.
    Meter(f32),
    /// A need bar's trend arrows, in `rect`, the need control (0x50c2fa).
    Trend(needs_history::Arrows),
    /// Marker for the open Needs (`[esi + 0x100]`) or Pet Needs (`[esi + 0x104]`)
    /// subpanel rect, used as the balloon owner (`0x519603`, `0x5197f3`).
    /// Draws nothing and takes no presses.
    Needs { pet: bool },
    /// The personality panel's bars, in `rect`, the subpanel: the
    /// selected Sim's traits in the panel's order
    /// ([`crate::household::PERSONALITY`]). Laid out when drawn, from the
    /// labels' font. When `pet` is true (`person.data[65] > 1`,
    /// `0x52157e..0x5215c0`), draws the pet labels from `Live.iff STR# 170`
    /// and hides the zodiac sign (`0x51d650..0x51d663`).
    Personality {
        traits: [i16; 5],
        zodiac: Option<u8>,
        pet: bool,
    },
    /// The job panel's skills, in `rect`, the subpanel: the selected
    /// Sim's skills and what the next level of their career needs of
    /// each, in the panel's order ([`crate::household::SKILLS`]).
    Skills { skills: [i16; 6], needs: [i32; 6] },
    /// The pet skills panel (`[esi + 0x114]` dog at `0x531469`, `[esi + 0x118]`
    /// cat at `0x531e43`), shown in `rect` on the Job tab when a pet is
    /// selected (`0x51d5ca..0x51d5f0`): three skill bars reading
    /// `person.data` words `[10, 12, 11]` (`0x66e360`).
    PetSkills { kind: PetKind, skills: [i16; 3] },
    /// The Child Report Card subpanel (`[esi + 0x124]`, `0x532967`), shown
    /// on the Job tab for school-age children (`age != 0 && age < 18`,
    /// `0x51d5af..0x51d5bf`).
    ReportCard { grade: String },
    /// Clickable grade button inside [`Kind::ReportCard`] (`[esi + 0xf8]`,
    /// `0x532c20..0x532c4a`); [`fit`] sizes its rect to font 18's line height
    /// centered vertically in `panel`. Draws nothing.
    ReportCardButton { panel: Rect },
    /// The Superstar / Fame subpanel (`[esi + 0x11c]`, `0x52b8cc`), shown
    /// on the Job tab when `0x4cfe2c` holds (Superstar installed, fame score
    /// > 0, no regular career).
    Fame {
        fame_level: i16,
        fame_title: String,
        skills: [i16; 6],
        needs: [i32; 6],
        friends_text: String,
    },
    /// The job panel's left column, in `rect`, the subpanel: the selected
    /// Sim's career icon and title, salary, performance, and the family
    /// friends the next level needs where the family has fewer than
    /// `family_friends`.
    Work {
        work: Work,
        performance: i16,
        family_friends: i32,
    },
    /// A transparent clickable hit region for a subpanel control (Need
    /// meter, Pet Skills label, or Superstar button). Draws nothing.
    Area,
    /// One of the job panel's left-column gadgets in `panel`, which opens
    /// its help balloon when pressed. [`fit`] sizes `rect` from the
    /// fonts and the career icons, as the panel stacks them
    /// ([`job_gadget_rect`]); until then it is empty. Draws nothing: the
    /// column is drawn with [`Kind::Work`].
    JobGadget {
        gadget: JobGadget,
        panel: Rect,
        language: u8,
    },
    /// A person in the relationship panel, `rect` the entry: their face
    /// for the lifetime relationship, the two relationships as numbers
    /// and bars, and the icons. `lit` while the pointer is on it.
    Relation { relation: Relation, lit: bool },
    /// One interest row (`Interest*.bmp` + 10-point bar from `1619`/`1620`,
    /// `0x50f475..0x50f580`).
    Interest {
        icon_id: i32,
        points: u8,
        label: &'static str,
    },
    /// One inventory token cell in `Panel::Gifts` (`45×45` catalog template
    /// frame + object thumbnail + count badge + label).
    InventoryItem {
        entry: InventoryEntry,
        selected: bool,
    },
    /// The house panel's ratings and facts, in `rect`, the subpanel.
    House { house: House },
    /// The personality panel's sign of the zodiac, which opens its help
    /// balloon when pressed. [`fit`] sizes `rect` to the name; until
    /// then it is empty. The name itself is drawn with
    /// [`Kind::Personality`].
    Sign { sign: u8, panel: Rect },
    /// Personality row `index`'s label in the subpanel `panel`, which
    /// opens the row's balloon when pressed ([`Help::Trait`]). [`fit`]
    /// sizes `rect` to the row's hit test for `language`
    /// ([`Controls::language`]); until then it is empty. Drawn with
    /// [`Kind::Personality`].
    TraitLabel {
        index: u8,
        panel: Rect,
        language: u8,
    },
    /// House label `index` in the subpanel `panel`, which opens its
    /// balloon when pressed ([`Help::House`]). [`fit`] sizes `rect` to
    /// the label's box; until then it is empty. Drawn with
    /// [`Kind::House`].
    HouseLabel { index: u8, panel: Rect },
    /// The help balloon open over `owner`, the subpanel that opened it,
    /// before [`fit`] lays it out ([`Kind::Balloon`]). Draws nothing.
    Help { help: Help, owner: Rect },
    /// A job gadget's balloon open over `owner`, the job subpanel, with
    /// what its text is made from ([`Texts::job`]), before [`fit`] lays
    /// it out. Draws nothing.
    JobHelp {
        gadget: JobGadget,
        owner: Rect,
        work: Work,
        performance: i16,
    },
    /// A Relationships card's balloon open over `owner`, the live strip, with
    /// the neighbor relation (`0x528bdd`), before [`fit`] lays it out. Draws
    /// nothing.
    RelationHelp { relation: Relation, owner: Rect },
    /// A personality row's balloon open over `owner`, the subpanel, with
    /// what its text is made from ([`Texts::personality`]): the row's
    /// value, whether the person is a pet, and the GUID of their type for
    /// the face. [`fit`] lays it out. Draws nothing.
    TraitHelp {
        index: u8,
        value: i16,
        pet: bool,
        guid: u32,
        owner: Rect,
    },
    /// A help balloon, laid out.
    Balloon(Balloon),
    /// An Options-panel setting help balloon (`cWinOptions`, `0x516719..0x51679a`).
    OptionsBalloon(options::OptionsBalloon),
    /// A Quick Tips hover tooltip over an Options button (`0x5164ef..0x5164ff`).
    OptionsTooltip(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    /// Centered with signed truncation toward zero (`(width - w) / 2`), as
    /// the cluster clock draws (`0x539f3e..0x539f43`).
    CenterTrunc,
    Right,
}

/// The clock's and the funds' color, and the needs panel's: 16-bit colors
/// measured on the original's screen (the second is also the color the
/// old prototype captured for tutorial text).
pub(super) const GREEN: [u8; 3] = rgb565(0x2f2b);
pub(crate) const LABEL: [u8; 3] = rgb565(0xc679);

/// A 16-bit color widened to 8 bits a channel by repeating the high bits.
pub(crate) const fn rgb565(c: u16) -> [u8; 3] {
    let (r, g, b) = ((c >> 11) as u8, ((c >> 5) & 63) as u8, (c & 31) as u8);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// Which speed button the control panel highlights for `world`
/// (`0x53b0d8..0x53b16b`): reads the idle loop's saved return speed
/// (`0x46d7cc` / `0x46d7d6`, global 18) when non-negative, otherwise the
/// active speed (`0x46d78b`, global 16), and matches against Normal
/// (`0x2f8`), Fast (`0x39c`), or Ultra (`0x3e2`). Does not inspect the
/// pause flag (`0x46d866`, global 17), so a paused lot keeps its speed
/// button highlighted; an unrecognized speed highlights none.
pub fn speed_for(world: &sims_sim::World) -> Option<Speed> {
    let raw = if world.return_speed() >= 0 {
        world.return_speed()
    } else {
        world.speed()
    };
    match raw {
        sims_sim::speed::NORMAL => Some(Speed::Normal),
        sims_sim::speed::FAST => Some(Speed::Fast),
        sims_sim::speed::ULTRA => Some(Speed::Ultra),
        _ => None,
    }
}

/// Whether Buy and Build modes can be entered. Both modes are locked:
/// - during a community visit (`!residential && show_money`; a community lot
///   opened for editing sets global 32 = 1 so `show_money` is false and keeps
///   both enabled);
/// - while an emergency is active on the lot (`emergency_active`, i.e.
///   `!world.fires.is_empty()`). The original stores the emergency lock in
///   the controller's byte `+0x64` (`0x4ce81c..0x4ce845` from
///   `[registry + 0x38]` on signal `0x108` / dirty bit `0x1000000`, read by
///   `0x4cea1d`). While set, the control panel disables only the Buy
///   (`[esi + 0xf8]`) and Build (`[esi + 0xfc]`) buttons
///   (`0x53b1b8..0x53b221`), and the F3 and F2 handlers return early with no
///   sound (`0x4d1756`, `0x4d178d`). Save, Neighborhood, and Quit are not
///   gated by `+0x64`.
pub fn edit_modes_enabled(residential: bool, show_money: bool, emergency_active: bool) -> bool {
    (residential || !show_money) && !emergency_active
}

/// Whether `mode` can be entered, by the panel's button or by its key, on
/// a lot that is `residential` or not, opened for editing (`edit_mode`,
/// global 32 = 1) or not, and with an active emergency (`emergency_active`,
/// `!world.fires.is_empty()`) or not:
/// - Live: not while editing (the controller's byte `+0x65`, set at
///   `0x4f2482..0x4f248b`). The panel disables the Live button
///   (`0x53b233..0x53b254`) and F1 does nothing (`0x4d1826..0x4d1833`).
/// - Buy and Build: [`edit_modes_enabled`].
/// - Options: always.
///
/// Neither refusal plays a sound.
pub fn mode_enabled(
    mode: Mode,
    residential: bool,
    edit_mode: bool,
    emergency_active: bool,
) -> bool {
    match mode {
        Mode::Live => !edit_mode,
        Mode::Buy | Mode::Build => edit_modes_enabled(residential, !edit_mode, emergency_active),
        Mode::Options => true,
    }
}

pub(super) trait WithSize {
    fn with_size(self, width: i32, height: i32) -> Self;
}

impl WithSize for Rect {
    fn with_size(self, width: i32, height: i32) -> Self {
        Rect::new(self.x, self.y, width, height)
    }
}
