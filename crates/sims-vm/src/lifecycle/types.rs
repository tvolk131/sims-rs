//! Lifecycle errors and reports, and the neighborhood tuning.

use super::*;

/// Errors returned by neighborhood lifecycle operations.
#[derive(Debug)]
pub enum LifecycleError {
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
    FamilyNotInBin {
        family: u16,
        house: i32,
    },
    FamilyEmpty {
        family: u16,
    },
    LotNotResidential {
        house: u32,
        zoning: Option<i32>,
    },
    /// Active tutorial house (`SIMI` global 26 != 0); families may not move in
    /// (`0x558614`, `0x556128`).
    LotIsTutorial {
        house: u32,
    },
    LotOccupied {
        house: u32,
        family: u16,
    },
    LotUnoccupied {
        house: u32,
    },
    InsufficientFunds {
        family: u16,
        house: u32,
        available: i32,
        required: i32,
    },
    InsufficientMagicCoins {
        family: u16,
        house: u32,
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
    Lot(String),
}

impl fmt::Display for LifecycleError {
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
            Self::FamilyNotInBin { family, house } => write!(
                f,
                "family {family} is already living in house {house}, not in the Family Bin"
            ),
            Self::FamilyEmpty { family } => {
                write!(f, "family {family} has no members and cannot move in")
            }
            Self::LotNotResidential { house, zoning } => write!(
                f,
                "house {house} is not zoned residential (zoning: {zoning:?})"
            ),
            Self::LotIsTutorial { house } => write!(
                f,
                "house {house} is a tutorial lot; families may not move into it"
            ),
            Self::LotOccupied { house, family } => {
                write!(f, "house {house} is already occupied by family {family}")
            }
            Self::LotUnoccupied { house } => write!(f, "house {house} has no occupying family"),
            Self::InsufficientFunds {
                family,
                house,
                available,
                required,
            } => write!(
                f,
                "family {family} has ${available} but house {house} costs ${required}"
            ),
            Self::InsufficientMagicCoins {
                family,
                house,
                available,
                required,
            } => write!(
                f,
                "family {family} has {available} MagiCoins but house {house} requires {required} MagiCoins"
            ),
            Self::NeighborhoodMismatch { expected, actual } => write!(
                f,
                "lot was opened from neighborhood {expected:?}, cannot save into {actual:?}"
            ),
            Self::StaleNeighborhood {
                neighborhood,
                expected_revision,
                current_revision,
            } => write!(
                f,
                "neighborhood {neighborhood:?} changed since lot was opened (expected revision \
                 {expected_revision}, store is at revision {current_revision})"
            ),
            Self::Lot(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for LifecycleError {}

impl From<sims_sim::Error> for LifecycleError {
    fn from(error: sims_sim::Error) -> Self {
        Self::Store(error)
    }
}

/// Summary of [`move_in`](fn@crate::lifecycle::move_in) / [`move_in_with_multiplier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveInReport {
    pub family: u16,
    pub house: u32,
    pub lot_price: i32,
    pub budget_before: i32,
    pub budget_after: i32,
    pub architecture_value: i32,
    pub committed_instance_id: u128,
    pub committed_revision: u64,
}

/// Summary of [`evict`](fn@crate::lifecycle::evict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictReport {
    pub house: u32,
    pub family: u16,
    pub refund: i32,
    pub budget_after: i32,
    pub removed_objects: usize,
    pub remaining_objects_value: i32,
    pub remaining_architecture_value: i32,
}

/// Summary of [`bulldoze`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BulldozeReport {
    pub house: u32,
    pub evicted_family: Option<u16>,
    pub refund: i32,
    pub removed_objects: usize,
    pub cleared_tiles: usize,
    pub deleted_tombstones: usize,
    pub remaining_objects_value: i32,
    pub remaining_architecture_value: i32,
}

/// Summary of [`save_and_leave_lot`] / [`save_and_leave_lot_without_buy_cursor`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    pub neighborhood: String,
    pub house: u32,
    pub family: u16,
    pub saved_people: usize,
    pub budget: i32,
    pub lot_total_value: i32,
    pub objects_value: i32,
    pub architecture_value: i32,
    pub revision: u64,
}

/// Neighborhood tuning constants read from `Global.far` `FCNS #4` (`0x424216`)
/// and `FCNS #2`.
#[derive(Debug, Clone, Copy)]
pub(super) struct NeighborhoodTuning {
    pub(super) arch_value_multiplier: f32,
    pub(super) new_family_start_hour: i16,
    pub(super) layout_history_fill: i32,
    pub(super) friendship_threshold: i32,
}

impl Default for NeighborhoodTuning {
    fn default() -> Self {
        Self {
            arch_value_multiplier: DEFAULT_ARCH_VALUE_MULTIPLIER,
            new_family_start_hour: DEFAULT_NEW_FAMILY_START_HOUR,
            layout_history_fill: DEFAULT_LAYOUT_HISTORY_FILL,
            friendship_threshold: DEFAULT_FRIENDSHIP_THRESHOLD,
        }
    }
}

impl NeighborhoodTuning {
    pub(super) fn from_program(program: &Program) -> Self {
        let mut tuning = Self::default();
        if let Some(global) = program.libraries.get(&program.global) {
            if let Some(fcns) = global.tuning.get(&NEIGHBORHOOD_TUNING) {
                if let Some(v) = find_tuning(fcns, "architecture value multiplier") {
                    tuning.arch_value_multiplier = v;
                }
                if let Some(v) = find_tuning(fcns, "new family start hour") {
                    tuning.new_family_start_hour = (v as i32) as i16;
                }
                if let Some(v) = find_tuning(fcns, "fill value for layout history") {
                    tuning.layout_history_fill = v as i32;
                }
            }
            if let Some(fcns) = global.tuning.get(&AUTONOMY_TUNING)
                && let Some(v) = find_tuning(fcns, "friendship threshold")
            {
                tuning.friendship_threshold = v as i32;
            }
        }
        tuning
    }

    pub(super) fn from_install(install_root: &Path) -> Self {
        let Ok(install) = Install::detect(install_root) else {
            return Self::default();
        };
        let Ok(index) = Index::build(&install) else {
            return Self::default();
        };
        let Some((_, resource)) = index.named("Global.iff").next() else {
            return Self::default();
        };
        let Ok(bytes) = resource.read() else {
            return Self::default();
        };
        let Ok(iff) = Iff::parse(bytes) else {
            return Self::default();
        };
        let mut tuning = Self::default();
        if let Some(chunk) = iff.get(b"FCNS", NEIGHBORHOOD_TUNING)
            && let Ok(fcns) = sims_formats::tuning::Constants::parse(iff.data(chunk))
        {
            if let Some(v) = find_tuning(&fcns, "architecture value multiplier") {
                tuning.arch_value_multiplier = v;
            }
            if let Some(v) = find_tuning(&fcns, "new family start hour") {
                tuning.new_family_start_hour = (v as i32) as i16;
            }
            if let Some(v) = find_tuning(&fcns, "fill value for layout history") {
                tuning.layout_history_fill = v as i32;
            }
        }
        if let Some(chunk) = iff.get(b"FCNS", AUTONOMY_TUNING)
            && let Ok(fcns) = sims_formats::tuning::Constants::parse(iff.data(chunk))
            && let Some(v) = find_tuning(&fcns, "friendship threshold")
        {
            tuning.friendship_threshold = v as i32;
        }
        tuning
    }
}

fn find_tuning(fcns: &sims_formats::tuning::Constants, name: &str) -> Option<f32> {
    fcns.entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(name))
        .map(|entry| entry.value)
}
