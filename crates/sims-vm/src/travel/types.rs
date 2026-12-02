//! The travel vocabulary: destinations, transports, arrival families, parties, requests, errors and the results of a departure or a return.

use super::*;

/// Complete Collection 1.91 away-from-home travel destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TravelDestination {
    /// Hot Date Downtown lots (`21..=30`).
    Downtown,
    /// Vacation Island lots (`40..=48`).
    VacationIsland,
    /// Unleashed Old Town community lots (`50..=79` with `LotZoning == 2`).
    OldTown,
    /// Superstar Studio Town lots (`81..=89`).
    StudioTown,
    /// Makin' Magic Town lots (`90..=98`; `90..=92` residential, `93..=98` community).
    MagicTown,
}

impl TravelDestination {
    /// Classifies `house` using Complete Collection's lot-number ranges and
    /// `LotZoning.iff` table (`1` = residential, `2` = community).
    ///
    /// Returns `None` for standard residential home lots (`1..=10`, residential
    /// `50..=80`, lot `0`, etc.).
    #[must_use]
    pub fn classify(house: u32, zoning: &BTreeMap<i16, i32>) -> Option<Self> {
        match house {
            21..=30 => Some(Self::Downtown),
            40..=48 => Some(Self::VacationIsland),
            50..=79 => {
                let lot = i16::try_from(house).ok()?;
                (zoning.get(&lot).copied() == Some(2)).then_some(Self::OldTown)
            }
            81..=89 => Some(Self::StudioTown),
            90..=98 => Some(Self::MagicTown),
            _ => None,
        }
    }

    /// Expansion pack bit in `Program::expansions` (`[0x6e48bc]+0x66`) required
    /// to travel to this destination.
    #[must_use]
    pub const fn expansion_bit(self) -> u16 {
        match self {
            Self::Downtown => EXPANSION_HOT_DATE,
            Self::VacationIsland => EXPANSION_VACATION,
            Self::OldTown => EXPANSION_UNLEASHED,
            Self::StudioTown => EXPANSION_SUPERSTAR,
            Self::MagicTown => EXPANSION_MAKIN_MAGIC,
        }
    }

    /// Default transport mode for this destination.
    #[must_use]
    pub const fn default_transport(self) -> TravelTransport {
        match self {
            Self::Downtown => TravelTransport::DowntownCab,
            Self::VacationIsland => TravelTransport::VacationWagon,
            Self::OldTown => TravelTransport::OldTownTrolley,
            Self::StudioTown => TravelTransport::StudioShuttle,
            Self::MagicTown => TravelTransport::MagicBlimp,
        }
    }

    /// Whether `house` is one of the three Magic Town residential lots
    /// (`90..=92`, zoned `1` in `LotZoning.iff`).
    #[must_use]
    pub fn is_magic_residential(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
        (90..=92).contains(&house)
            && i16::try_from(house)
                .ok()
                .and_then(|lot| zoning.get(&lot).copied())
                .unwrap_or(1)
                == 1
    }

    /// Whether `house` is a non-residential community/destination lot according
    /// to `0x40745f` / `0x42b9e3` (`zoning != Some(1)`).
    #[must_use]
    pub fn is_community_mode(house: u32, zoning: &BTreeMap<i16, i32>) -> bool {
        i16::try_from(house)
            .ok()
            .and_then(|lot| zoning.get(&lot).copied())
            != Some(1)
    }

    /// `*Desc.iff` filename holding lot names & descriptions (`0x50e14b`).
    #[must_use]
    pub const fn desc_file(house: u32) -> &'static str {
        match house {
            21..=30 => "DTDesc.iff",
            40..=48 => "VIDesc.iff",
            81..=89 => "STDesc.iff",
            90..=99 => "MTDesc.iff",
            _ => "NeighborhoodDesc.iff",
        }
    }
}

/// Classifies a Complete Collection lot number & `LotZoning` table into its
/// [`TravelDestination`], if eligible for away-from-home travel.
#[must_use]
pub fn classify_destination(house: u32, zoning: &BTreeMap<i16, i32>) -> Option<TravelDestination> {
    TravelDestination::classify(house, zoning)
}

/// Transport vehicle or portal used for the away-from-home trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TravelTransport {
    /// Hot Date Yellow Cab (`Car - Taxi`, `$50`).
    DowntownCab,
    /// Vacation Island Station Wagon / Shuttle (`Car - Vacation Wagon`, `$500`).
    VacationWagon,
    /// Unleashed Old Town Trolley (`Car - Public Transit`, `$0`).
    OldTownTrolley,
    /// Superstar Studio Town Shuttle (`Car - Studio`, `$50`).
    StudioShuttle,
    /// Superstar Celebrity Limousine (`Car - Limo`, `$0`, requires fame >= 10).
    StudioLimo,
    /// Makin' Magic Hole in the Ground (`$0`).
    MagicHole,
    /// Makin' Magic Blimp / Magic Wagon (`Car - Magic Wagon`, `$50`).
    MagicBlimp,
}

impl TravelTransport {
    /// Destination associated with this transport mode.
    #[must_use]
    pub const fn destination(self) -> TravelDestination {
        match self {
            Self::DowntownCab => TravelDestination::Downtown,
            Self::VacationWagon => TravelDestination::VacationIsland,
            Self::OldTownTrolley => TravelDestination::OldTown,
            Self::StudioShuttle | Self::StudioLimo => TravelDestination::StudioTown,
            Self::MagicHole | Self::MagicBlimp => TravelDestination::MagicTown,
        }
    }

    /// Default fare in Simoleons deducted on departure.
    #[must_use]
    pub const fn default_fare(self) -> i32 {
        match self {
            Self::DowntownCab => DOWNTOWN_FARE,
            Self::VacationWagon => VACATION_FARE,
            Self::OldTownTrolley => OLD_TOWN_FARE,
            Self::StudioShuttle => STUDIO_TOWN_FARE,
            Self::StudioLimo => STUDIO_LIMO_FARE,
            Self::MagicHole => MAGIC_HOLE_FARE,
            Self::MagicBlimp => MAGIC_BLIMP_FARE,
        }
    }
}

/// The family the destination's game holds (`game +0x10`), and so who the
/// middle ped marker brings onto the lot.
///
/// Generic Sims Call 17 (0x450660 → 0x45a22d) asks for a trip one of two
/// ways (temp 3): mode 0 names the traveler (0x4fc713 with the person's
/// GUID and family 0), mode 1 the traveler's family (0x4fc713 with GUID 0
/// and the family's number). 0x4fc59b turns that into the flags 0x4f1ae9
/// reads once the destination is loaded (0x428041):
///
/// - [`Self::Solo`] (flag +0x140, or +0x142 on Studio Town): the family
///   numbered 0 is emptied and given the traveler (0x410a41 → 0x4d3fe6,
///   0x410849), so the traveler is its member 0. Global 9 stays 0, the
///   family the load picked (0x42827c..0x428317); the funds become the
///   traveler's own family's (0x4f1cc0..0x4f1ce7). Downtown always takes
///   this path (0x4fc5f2..0x4fc606).
/// - [`Self::Family`] (flag +0x141): the game holds the traveler's family
///   and global 9 becomes its number (0x4f2211..0x4f222b).
///
/// 0x4f1ae9 dispatches on the house once the load is done: Downtown 21–30
/// runs the solo path at 0x4f1c87 when +0x140 is set; Studio Town 81–89
/// runs it at 0x4f1e12 when +0x142 is set; Vacation 40–49, zoning 2 and
/// Magic Town 93–99 (0x4f1f82..0x4f1fac) run the solo path at 0x4f2060 for
/// +0x140 or the family path at 0x4f21bd for +0x141. Any other house,
/// Magic Town's residential 90–92 among them, gets no arrival
/// (0x4f1fa2 → 0x4f23e3), so a trip there is [`Self::Group`].
///
/// Either way each traveler is made by the person factory (0x4e9719 →
/// 0x440b2d), which leaves it off the lot: nothing places it until the
/// middle ped marker's Find Location does. A date's companion is not made
/// by 0x4f1ae9 at all; the marker's Generic Sims Call 19 makes it from the
/// leader's token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrivalFamily {
    /// Mode 0: the traveler alone, in family 0.
    Solo,
    /// Mode 1: the traveler's whole family.
    Family,
    /// A trip with no native arrival: [`TravelParty::HouseholdGroup`],
    /// which no native mode asks for, or a destination 0x4f1ae9 makes no
    /// arrival on (Magic Town's residential 90–92). The game holds the
    /// traveler's family, as in [`Self::Family`], and no departure tokens
    /// are written. Where the lot has a native arrival and holds Magic
    /// Town's middle ped marker (a household group on Magic Town 93–99),
    /// the travelers are left off the lot and the marker places every
    /// person of the held family, as for [`Self::Family`]. Elsewhere (90–92,
    /// or a lot whose marker was sold), nothing would place them, so they
    /// are put beside the arrival portal.
    Group,
}

/// Whether 0x4f1ae9 makes an arrival on `house` of `destination`, given the
/// neighborhood's lot zoning: every destination but a Magic Town lot below
/// 93 that is not zoned community. 0x4f1f9d takes zoning 2 to the arrival
/// before the lot-number check at 0x4f1fa2 (93–99 only), and anything else
/// falls through to 0x4f23e3.
pub(super) fn has_native_arrival(
    destination: TravelDestination,
    house: u32,
    zoning: &BTreeMap<i16, i32>,
) -> bool {
    let community = i16::try_from(house)
        .ok()
        .and_then(|lot| zoning.get(&lot))
        .is_some_and(|&zone| zone == 2);
    !(destination == TravelDestination::MagicTown && house < 93 && !community)
}

impl ArrivalFamily {
    /// The arrival family of a departure of `party` to `house` of
    /// `destination`, with the neighborhood's lot `zoning`.
    #[must_use]
    pub fn of(
        party: &TravelParty,
        destination: TravelDestination,
        house: u32,
        zoning: &BTreeMap<i16, i32>,
    ) -> Self {
        if !has_native_arrival(destination, house, zoning) {
            return Self::Group;
        }
        match party {
            TravelParty::Single { .. } | TravelParty::Date { .. } => Self::Solo,
            TravelParty::WholeFamily { .. } => Self::Family,
            TravelParty::HouseholdGroup { .. } => Self::Group,
        }
    }

    /// The arrival family of a trip written before envelope version 4,
    /// which did not record it. The destination decides where the travel
    /// plan allowed one party only: Downtown and Studio Town take a single
    /// traveler or a date ([`Self::Solo`]), Vacation Island and Old Town a
    /// whole family ([`Self::Family`]), and Magic Town's residential lots
    /// have no native arrival ([`Self::Group`]). On Magic Town's community
    /// lots it is worked out from who traveled: [`Self::Solo`] for a date or
    /// a lone traveler from a household of more than one, [`Self::Family`]
    /// when every member of the household traveled, and [`Self::Group`]
    /// otherwise. There a household of one that traveled alone could have
    /// been either a single traveler or a whole family; it is taken as the
    /// family, and the two differ only in whether global 9 names it.
    pub(super) fn derived(
        destination: TravelDestination,
        house: u32,
        zoning: &BTreeMap<i16, i32>,
        is_date: bool,
        travelers: &[u32],
        household: &[u32],
    ) -> Self {
        if !has_native_arrival(destination, house, zoning) {
            return Self::Group;
        }
        match destination {
            TravelDestination::Downtown | TravelDestination::StudioTown => return Self::Solo,
            TravelDestination::VacationIsland | TravelDestination::OldTown => return Self::Family,
            TravelDestination::MagicTown => {}
        }
        let traveled = |guid: &u32| travelers.contains(guid);
        if is_date || (travelers.len() == 1 && household.len() > 1) {
            Self::Solo
        } else if !household.is_empty() && household.iter().all(traveled) {
            Self::Family
        } else {
            Self::Group
        }
    }
}

/// Vacation Island lodging mode (`40..=48`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VacationAccommodation {
    /// Standard day visit (or non-Vacation destination).
    #[default]
    None,
    /// Vacation hotel check-in; when `grant_hotel_key` is true, issues
    /// `Token - Hotel Key` (`0x3ac022d6`, `kind = 0`) to traveling party
    /// members so category 4/7 hotel doors and beds unlock natively (`0x458319`),
    /// and revokes the temporary key on check-out/return.
    HotelCheckIn { grant_hotel_key: bool },
    /// Vacation campground (tent/igloo) stay.
    Campground,
}

/// Who is traveling away from home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TravelParty {
    /// A single household Sim (Downtown solo, Studio Town adult, Magic Town).
    Single { sim_guid: u32 },
    /// A Downtown date: a household adult leader + an adult companion
    /// (another household member or neighborhood townie/friend).
    Date {
        leader_guid: u32,
        companion_guid: u32,
    },
    /// The entire living household on the home lot (required for Vacation
    /// Island and Old Town; optional for Magic Town).
    WholeFamily { leader_guid: u32 },
    /// An explicit subset of household members (Magic Town family/group).
    HouseholdGroup {
        leader_guid: u32,
        member_guids: Vec<u32>,
    },
}

impl TravelParty {
    /// The GUID of the party leader (selected on arrival at the destination).
    #[must_use]
    pub const fn leader_guid(&self) -> u32 {
        match *self {
            Self::Single { sim_guid } => sim_guid,
            Self::Date { leader_guid, .. }
            | Self::WholeFamily { leader_guid }
            | Self::HouseholdGroup { leader_guid, .. } => leader_guid,
        }
    }
}

/// Parameters for [`depart_to_destination`].
#[derive(Debug, Clone)]
pub struct TravelRequest {
    /// Target destination house number (e.g. `21`, `40`, `58`, `81`, `90`, `93`).
    pub destination_house: u32,
    /// Traveling Sim or party composition.
    pub party: TravelParty,
    /// Transport mode; `None` selects [`TravelDestination::default_transport`].
    pub transport: Option<TravelTransport>,
    /// Vacation Island accommodation mode (must be [`VacationAccommodation::None`]
    /// for non-Vacation destinations).
    pub accommodation: VacationAccommodation,
    /// Optional non-negative fare override in Simoleons; `None` uses
    /// [`TravelTransport::default_fare`].
    pub fare_override: Option<i32>,
    /// Scripted dialog choice answers for the destination lot.
    pub answers: Vec<u8>,
    /// Frame draw schedule for the destination lot.
    pub frames: Frames,
    /// Optional initial camera tile centre on the destination lot.
    pub view_centre: Option<[i8; 2]>,
}

impl TravelRequest {
    /// Solo Downtown trip (`$50` cab).
    #[must_use]
    pub fn downtown(destination_house: u32, sim_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Single { sim_guid },
            transport: Some(TravelTransport::DowntownCab),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Downtown date trip (`$50` cab) with a household adult and an adult companion.
    #[must_use]
    pub fn downtown_date(destination_house: u32, leader_guid: u32, companion_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Date {
                leader_guid,
                companion_guid,
            },
            transport: Some(TravelTransport::DowntownCab),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Vacation Island whole-family trip (`$500` wagon).
    #[must_use]
    pub fn vacation(
        destination_house: u32,
        leader_guid: u32,
        accommodation: VacationAccommodation,
    ) -> Self {
        Self {
            destination_house,
            party: TravelParty::WholeFamily { leader_guid },
            transport: Some(TravelTransport::VacationWagon),
            accommodation,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Unleashed Old Town community lot whole-family trip (`$0` trolley).
    #[must_use]
    pub fn old_town(destination_house: u32, leader_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::WholeFamily { leader_guid },
            transport: Some(TravelTransport::OldTownTrolley),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Superstar Studio Town adult trip (`$50` shuttle).
    #[must_use]
    pub fn studio_town(destination_house: u32, sim_guid: u32) -> Self {
        Self {
            destination_house,
            party: TravelParty::Single { sim_guid },
            transport: Some(TravelTransport::StudioShuttle),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }

    /// Makin' Magic Town trip via Magic Hole (`$0`) or Magic Blimp (`$50`).
    #[must_use]
    pub fn magic_town(
        destination_house: u32,
        party: TravelParty,
        transport: TravelTransport,
    ) -> Self {
        Self {
            destination_house,
            party,
            transport: Some(transport),
            accommodation: VacationAccommodation::None,
            fare_override: None,
            answers: vec![3],
            frames: Frames::default(),
            view_centre: None,
        }
    }
}

/// Errors returned by away-from-home travel operations.
#[derive(Debug)]
pub enum TravelError {
    Store(sims_sim::Error),
    NeighborhoodNotFound(String),
    HouseNotFound {
        neighborhood: String,
        house: u32,
    },
    FamilyNotFound {
        neighborhood: String,
        family: u16,
    },
    NotTravelDestination {
        house: u32,
        zoning: Option<i32>,
    },
    SameHouse {
        house: u32,
    },
    DestinationOccupied {
        house: u32,
        family: u16,
    },
    ExpansionNotInstalled {
        destination: TravelDestination,
        required_bit: u16,
        installed: u16,
    },
    IncompatibleTransport {
        destination: TravelDestination,
        transport: TravelTransport,
    },
    IncompatibleAccommodation {
        destination: TravelDestination,
        accommodation: VacationAccommodation,
    },
    InvalidParty(String),
    InvalidFare(i32),
    InsufficientFunds {
        family: u16,
        available: i32,
        required: i32,
    },
    NeighborhoodMismatch {
        expected: String,
        actual: String,
    },
    StaleNeighborhood {
        neighborhood: String,
        expected_revision: u64,
        current_revision: u64,
    },
    SessionMismatch(String),
    Lot(String),
}

impl fmt::Display for TravelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(f, "{error}"),
            Self::NeighborhoodNotFound(id) => write!(f, "neighborhood {id:?} not found in store"),
            Self::HouseNotFound {
                neighborhood,
                house,
            } => write!(
                f,
                "house {house} not found in neighborhood {neighborhood:?}"
            ),
            Self::FamilyNotFound {
                neighborhood,
                family,
            } => write!(
                f,
                "family {family} not found in neighborhood {neighborhood:?}"
            ),
            Self::NotTravelDestination { house, zoning } => write!(
                f,
                "house {house} is not a travel destination (zoning: {zoning:?})"
            ),
            Self::SameHouse { house } => {
                write!(f, "cannot travel from house {house} to itself")
            }
            Self::DestinationOccupied { house, family } => write!(
                f,
                "destination house {house} is occupied by residential family {family}"
            ),
            Self::ExpansionNotInstalled {
                destination,
                required_bit,
                installed,
            } => write!(
                f,
                "destination {destination:?} requires expansion bit 0x{required_bit:02x}, \
                 installed mask is 0x{installed:04x}"
            ),
            Self::IncompatibleTransport {
                destination,
                transport,
            } => write!(
                f,
                "transport {transport:?} cannot serve destination {destination:?}"
            ),
            Self::IncompatibleAccommodation {
                destination,
                accommodation,
            } => write!(
                f,
                "accommodation {accommodation:?} is only valid on Vacation Island, not \
                 {destination:?}"
            ),
            Self::InvalidParty(reason) => write!(f, "invalid travel party: {reason}"),
            Self::InvalidFare(fare) => write!(f, "invalid negative travel fare: ${fare}"),
            Self::InsufficientFunds {
                family,
                available,
                required,
            } => write!(
                f,
                "family {family} has ${available} but travel fare requires ${required}"
            ),
            Self::NeighborhoodMismatch { expected, actual } => write!(
                f,
                "neighborhood mismatch: expected {expected:?}, got {actual:?}"
            ),
            Self::StaleNeighborhood {
                neighborhood,
                expected_revision,
                current_revision,
            } => write!(
                f,
                "neighborhood {neighborhood:?} changed (expected revision {expected_revision}, \
                 store is at revision {current_revision})"
            ),
            Self::SessionMismatch(reason) => write!(f, "travel session mismatch: {reason}"),
            Self::Lot(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for TravelError {}

impl From<sims_sim::Error> for TravelError {
    fn from(error: sims_sim::Error) -> Self {
        Self::Store(error)
    }
}

/// Persistent identity and book-keeping for one Sim traveling away from home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelerRecord {
    pub guid: u32,
    pub neighbor_id: i16,
    pub is_household_member: bool,
    pub home_object_id: Option<u16>,
    pub destination_object_id: u16,
    /// Whether this Sim already held a `Token - Hotel Key` prior to departure
    /// (so temporary check-in keys granted on arrival are cleanly revoked on
    /// return without erasing a pre-existing token).
    pub had_hotel_key_before_trip: bool,
}

/// Active away-from-home travel session returned by [`depart_to_destination`]
/// (or recovered via [`resume_active_trip`] / [`inspect_active_trip`]) and
/// consumed by [`return_from_destination`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelSession {
    pub store_id: u128,
    pub neighborhood_id: String,
    /// Neighborhood instance lifetime ID at departure (fences against
    /// delete/re-import of the same neighborhood name).
    pub instance_id: u128,
    /// Unique non-zero departure identifier binding this session, the live
    /// destination handle, and the persisted REDB `TRVL` envelope together.
    pub trip_id: u128,
    pub home_house: u32,
    pub home_family: u16,
    pub destination_house: u32,
    pub destination: TravelDestination,
    pub transport: TravelTransport,
    pub accommodation: VacationAccommodation,
    pub fare_paid: i32,
    /// Home lot's `Lot::ticks()` frozen at departure.
    pub departure_ticks: u32,
    /// Home lot's `World::ticks` frozen at departure.
    pub departure_world_ticks: u32,
    /// Home lot's `(hours, minutes, seconds)` clock frozen at departure.
    pub departure_clock: (i16, i16, i16),
    /// Household funds prior to deducting `fare_paid`.
    pub funds_before_fare: i32,
    /// Household funds upon arriving at the destination lot (after fare deduction).
    pub funds_at_arrival: i32,
    /// Household MagiCoins (`kind = 7`, `0x99e81bec`) upon arriving at the destination.
    pub magic_coins_at_arrival: i32,
    /// Leader GUID selected on arrival at the destination.
    pub leader_guid: u32,
    /// Every Sim injected onto the destination lot for this trip, in party order.
    pub travelers: Vec<TravelerRecord>,
}

/// Output of [`depart_to_destination`].
pub struct DepartureResult {
    /// Live destination [`Lot`] ready to tick with the traveling party injected.
    pub destination_lot: Lot,
    /// Session metadata needed by [`return_from_destination`].
    pub session: TravelSession,
    /// Committed neighborhood revision after freezing the home lot.
    pub home_revision: u64,
    /// Whether this trip leg departed from a residential lot (`true`) or an
    /// onward non-residential destination (`false`), matching `0x441f49` vs
    /// `0x441f58`.
    pub origin_is_residential: bool,
}

impl fmt::Debug for DepartureResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DepartureResult")
            .field("destination_house", &self.destination_lot.load.house)
            .field("session", &self.session)
            .field("home_revision", &self.home_revision)
            .finish()
    }
}

/// Summary of state reconciled by [`return_from_destination`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnReport {
    pub neighborhood: String,
    pub home_house: u32,
    pub destination_house: u32,
    pub home_family: u16,
    pub destination: TravelDestination,
    pub restored_home_ticks: u32,
    pub restored_home_world_ticks: u32,
    /// Clock after the home lot reopened, including the vacant zoned load.
    pub restored_home_clock: (i16, i16, i16),
    pub funds_at_arrival: i32,
    pub funds_at_return: i32,
    pub funds_delta: i32,
    pub magic_coins_at_arrival: i32,
    pub magic_coins_at_return: i32,
    pub magic_coins_delta: i32,
    /// Returning household members reconciled onto the home lot: `(guid, home_object_id)`.
    pub returning_travelers: Vec<(u32, u16)>,
    /// Committed neighborhood revision after the atomic home + neighborhood save.
    pub home_revision: u64,
}

/// Output of [`return_from_destination`].
pub struct ReturnResult {
    /// Resumed home [`Lot`] at its frozen departure tick with updated travelers,
    /// funds, relationships, outfits, MagiCoins, and inventory tokens.
    pub home_lot: Lot,
    /// Detailed reconciliation summary.
    pub report: ReturnReport,
}

impl fmt::Debug for ReturnResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReturnResult")
            .field("home_house", &self.home_lot.load.house)
            .field("report", &self.report)
            .finish()
    }
}

/// Validated party member metadata computed before any mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedMember {
    pub guid: u32,
    pub neighbor_id: i16,
    pub is_household_member: bool,
    pub home_object_id: Option<u16>,
    pub age: i16,
    pub kind: i16,
    pub fame: i16,
}

/// Validated departure plan produced by [`validate_travel_plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedTravelPlan {
    pub destination: TravelDestination,
    pub transport: TravelTransport,
    pub accommodation: VacationAccommodation,
    pub fare: i32,
    pub leader_guid: u32,
    pub members: Vec<ValidatedMember>,
}
