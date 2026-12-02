//! Which neighborhood a map shows, its community filters, and a lot's zoning
//! and status.

use super::*;

/// Which neighborhood or expansion sub-neighborhood map screen to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NeighborhoodKind {
    /// Complete Collection / Unleashed main map (`cWinNeighborhood`, lots `1..=10, 50..=80`).
    Unleashed,
    /// Original 1.0 main map (`cWinNeighborhoodVC`, lots `1..=10`).
    Classic,
    /// Hot Date Downtown (`cWinDowntown`, lots `21..=30`).
    Downtown,
    /// Vacation Island (`cWinVacation`, lots `40..=48`).
    Vacation,
    /// Superstar Studio Town (`cWinStudiotown`, lots `81..=89`).
    StudioTown,
    /// Makin' Magic Magic Town (`cWinMagicland`, lots `90..=98`).
    MagicTown,
}

impl NeighborhoodKind {
    /// Whether this map uses half-scale `THMB 1024` / `BMP_ 1024..=1025`
    /// thumbnails (falling back to 0.5× downsampling of `512..=513`).
    pub fn uses_half_scale(self) -> bool {
        matches!(self, Self::Unleashed)
    }

    /// `STR#` chunk ID in `LotLocations.iff` for this map.
    pub fn locations_str_id(self) -> u16 {
        match self {
            Self::Classic => 1,
            Self::Downtown => 2,
            Self::Vacation => 3,
            Self::Unleashed => 4,
            Self::StudioTown => 5,
            Self::MagicTown => 7,
        }
    }

    /// Backdrop `UIGraphics` resource ID for US or non-US locales.
    pub fn backdrop_id(self, non_us: bool) -> i32 {
        match (self, non_us) {
            (Self::Unleashed, false) => res::NBHD_BCK_UNLEASHED,
            (Self::Unleashed, true) => res::NBHD_BCK_UNLEASHED_NON_US,
            (Self::Classic, false) => res::NBHD_BCK_CLASSIC,
            (Self::Classic, true) => res::NBHD_BCK_CLASSIC_NON_US,
            (Self::Downtown, _) => res::DOWNTOWN_BCK,
            (Self::Vacation, _) => res::VACATION_BCK,
            (Self::StudioTown, _) => res::STUDIOTOWN_BCK,
            (Self::MagicTown, _) => res::MAGICLAND_BCK,
        }
    }

    /// Water wave animation `UIGraphics` resource IDs for this map.
    pub fn wave_ids(self, non_us: bool) -> &'static [i32] {
        match (self, non_us) {
            (Self::Unleashed, false) => &res::NBHD_WAVES_UNLEASHED,
            (Self::Unleashed, true) => &res::NBHD_WAVES_UNLEASHED_NON_US,
            (Self::Classic, false) => &res::NBHD_WAVES_CLASSIC,
            (Self::Classic, true) => &res::NBHD_WAVES_CLASSIC_NON_US,
            (Self::Downtown, _) => &res::DOWNTOWN_WAVES,
            (Self::Vacation, _) => &res::VACATION_WAVES,
            (Self::StudioTown, _) => &[],
            (Self::MagicTown, _) => &res::MAGICLAND_WAVES,
        }
    }

    /// Whether water waves draw in the post-child pass (after lots), as in
    /// Downtown (`0x54cb21`), Vacation (`0x56bb7a`), and Magic Town (`0x554ff6`),
    /// rather than beneath the lots as in Unleashed (`0x5570c1`) and Classic.
    pub fn waves_draw_after_lots(self) -> bool {
        matches!(self, Self::Downtown | Self::Vacation | Self::MagicTown)
    }

    /// Offset within the `800×600` map at which water waves are blitted
    /// (`(0, 62)` for Magic Town at `0x542560`, `(0, 0)` elsewhere).
    pub fn wave_offset(self) -> [i32; 2] {
        match self {
            Self::MagicTown => [0, MAGICLAND_WAVE_OFFSET_Y],
            _ => [0, 0],
        }
    }

    /// `1024×768` outer border frame `UIGraphics` resource ID (`0x556da0`,
    /// `0x564b30`, `0x5518e0`).
    pub fn large_frame_id(self) -> i32 {
        match self {
            Self::StudioTown | Self::MagicTown => res::LARGE_MASK_SS,
            _ => res::LARGE_MASK,
        }
    }

    /// Fixed back-to-front lot Z-order for sub-neighborhood maps (from native
    /// loops and jump tables `0x54aca8`, `0x569680`, `0x564d1f`, `0x551ac9`,
    /// `0x55ecb5`). Returns `None` for [`NeighborhoodKind::Unleashed`], which
    /// enumerates `LotZoning.iff` in file order until the first entry with
    /// `lot_id > 80` (`0x557125..0x557128`).
    pub fn fixed_lot_order(self) -> Option<&'static [u16]> {
        match self {
            Self::Unleashed => None,
            Self::Classic => Some(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
            Self::Downtown => Some(&[23, 22, 21, 27, 26, 25, 24, 30, 29, 28]),
            Self::Vacation => Some(&[42, 41, 40, 46, 45, 44, 43, 48, 47]),
            Self::StudioTown => Some(&[81, 82, 83, 84, 85, 86, 87, 88, 89]),
            Self::MagicTown => Some(&[90, 91, 92, 93, 94, 95, 96, 97, 98]),
        }
    }

    /// Whether `filter` is supported by this map's native filter switch
    /// (`0x55d737`, `0x56bf1b`, `0x5670f4`, `0x555243`).
    pub fn supports_filter(self, filter: CommunityFilter) -> bool {
        let bit = filter.bit();
        match self {
            Self::Classic => false,
            Self::Unleashed | Self::Downtown | Self::Vacation => bit <= 0x0040,
            Self::StudioTown => bit <= 0x0400,
            Self::MagicTown => bit <= 0x1000,
        }
    }

    /// Whether `lot` is eligible to show an active filter badge on this map.
    pub fn lot_accepts_filter_badge(self, lot: &MapLot) -> bool {
        match self {
            Self::Classic => false,
            // 0x55d5d5..0x55d5e7: Unleashed tests LotZoning == community (2).
            Self::Unleashed => lot.zoning == LotZoning::Community,
            // 0x54cd4c, 0x56bdad, 0x566f93: all map lots are destination lots.
            Self::Downtown | Self::Vacation | Self::StudioTown => true,
            // 0x5550da..0x5550ea: Magic Town explicitly skips residential lots 90..=92.
            Self::MagicTown => !(90..=92).contains(&lot.id),
        }
    }

    /// Native map-space badge offset `(dx, dy)` relative to `lot.anchor`
    /// (`0x55d61f`, `0x54cd60..0x54cd74`, `0x56bdc7..0x56bde2`,
    /// `0x566fa7..0x566fbb`, `0x55510a`).
    pub fn filter_badge_offset(self, lot_id: u16) -> [i32; 2] {
        let dy = match (self, lot_id) {
            (Self::Downtown, 23) | (Self::Vacation, 40 | 42) | (Self::StudioTown, 83) => -0x0a,
            _ => -0x46,
        };
        [-0x18, dy]
    }
}

/// Community / destination amenity filter bit (`SIMI` `globals[37]`,
/// `0x427f46` -> `cWinLot + 0x1b4`, mapped to badge sprites at `0x555216`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
pub enum CommunityFilter {
    Lodging = 0x0001,
    Food = 0x0002,
    Gardening = 0x0004,
    Shopping = 0x0008,
    Pets = 0x0010,
    SmallAnimals = 0x0020,
    Park = 0x0040,
    Spa = 0x0080,
    Movie = 0x0100,
    Model = 0x0200,
    Music = 0x0400,
    Magic = 0x0800,
    Rides = 0x1000,
}

impl CommunityFilter {
    pub const ALL: [Self; 13] = [
        Self::Lodging,
        Self::Food,
        Self::Gardening,
        Self::Shopping,
        Self::Pets,
        Self::SmallAnimals,
        Self::Park,
        Self::Spa,
        Self::Movie,
        Self::Model,
        Self::Music,
        Self::Magic,
        Self::Rides,
    ];

    /// Bitmask bit in `SIMI` `globals[37]`.
    pub fn bit(self) -> u16 {
        self as u16
    }

    /// 3-frame animated map badge `UIGraphics` resource ID (`0x555216..0x555320`).
    pub fn badge_id(self) -> i32 {
        match self {
            Self::Lodging => res::FILTER_LODGING,
            Self::Food => res::FILTER_FOOD,
            Self::Gardening => res::FILTER_GARDENING,
            Self::Shopping => res::FILTER_SHOPPING,
            Self::Pets => res::FILTER_PET,
            Self::SmallAnimals => res::FILTER_SMALL_ANIMAL,
            Self::Park => res::FILTER_PARK,
            Self::Spa => res::FILTER_SPA,
            Self::Movie => res::FILTER_MOVIE,
            Self::Model => res::FILTER_MODEL,
            Self::Music => res::FILTER_MUSIC,
            Self::Magic => res::FILTER_MAGIC,
            Self::Rides => res::FILTER_RIDES,
        }
    }
}

/// Zoning classification from `LotZoning.iff` (`STR# 1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LotZoning {
    Residential,
    Community,
    Unknown,
}

/// Occupancy / destination status of a lot on the neighborhood map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LotStatus {
    /// Occupied by a family in `Neighborhood.iff` (`FAMI.house == lot_id`).
    Occupied {
        /// `FAMI` IFF chunk ID (`0x410673`, read at `0x4e1e73`).
        family_id: i32,
        /// Non-zero when the family is currently checked into a Vacation lot
        /// (`FAMI` version `>= 8` secondary-house field `[edx + 0x13c]`,
        /// `0x410602..0x410613`, `0x54f237`).
        vacation_lot: Option<u16>,
    },
    /// Unoccupied residential lot.
    Vacant,
    /// Community / Downtown / Vacation / Studio / Magic destination lot.
    Community {
        /// Family occupying this Vacation Island lot (`0x54f270..0x54f27e`:
        /// matches either primary or secondary house).
        occupied_by_family: Option<i32>,
    },
}
