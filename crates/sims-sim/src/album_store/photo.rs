//! New photos, stored photos and summaries, and album errors.

use super::*;

/// Input payload for appending a new page/photo to a household's album via
/// [`PhotoAlbumStore::add`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewAlbumPhoto {
    pub title: String,
    pub caption: String,
    /// Optional in-game day number when the photo was captured.
    pub sim_day: Option<u32>,
    /// Optional photo bitmap (`None` for a blank storybook page).
    pub image: Option<AlbumImage>,
}

impl NewAlbumPhoto {
    /// Creates a blank storybook page with no image bitmap.
    #[must_use]
    pub fn blank(title: impl Into<String>, caption: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            caption: caption.into(),
            sim_day: None,
            image: None,
        }
    }

    /// Creates a photo album entry carrying a snapshot bitmap.
    #[must_use]
    pub fn with_image(
        title: impl Into<String>,
        caption: impl Into<String>,
        image: AlbumImage,
    ) -> Self {
        Self {
            title: title.into(),
            caption: caption.into(),
            sim_day: None,
            image: Some(image),
        }
    }

    /// Attaches an in-game day number to this entry.
    #[must_use]
    pub const fn with_sim_day(mut self, sim_day: u32) -> Self {
        self.sim_day = Some(sim_day);
        self
    }
}

/// Persisted photo / storybook page returned by [`PhotoAlbumStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumPhoto {
    pub id: u64,
    pub title: String,
    pub caption: String,
    pub sim_day: Option<u32>,
    pub image: Option<AlbumImage>,
}

/// Lightweight metadata-only view of one photo album entry returned by
/// [`PhotoAlbumStore::list_summaries`] without retaining pixel buffers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumPhotoSummary {
    pub id: u64,
    pub title: String,
    pub caption: String,
    pub sim_day: Option<u32>,
    pub image_dimensions: Option<(u32, u32)>,
}

/// Typed errors returned by [`PhotoAlbumStore`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumError {
    /// Caller supplied invalid input (empty neighborhood ID, zero IDs, oversized
    /// text, invalid bitmap dimensions/length).
    InvalidInput(String),
    /// Household album has reached [`MAX_ALBUM_ENTRIES`].
    AlbumFull {
        neighborhood_id: String,
        family_id: u16,
        max_entries: usize,
    },
    /// Requested photo ID does not exist in `(neighborhood_id, family_id)`.
    PhotoNotFound {
        neighborhood_id: String,
        family_id: u16,
        photo_id: u64,
    },
    /// Requested reorder destination index is out of bounds (`index >= len`).
    InvalidIndex { index: usize, len: usize },
    /// Neighborhood was deleted or replaced by a different instance before the
    /// write transaction committed.
    StaleNeighborhoodInstance {
        neighborhood_id: String,
        expected_instance_id: u128,
        current_instance_id: Option<u128>,
    },
    /// Household was deleted or replaced by a new household reusing `family_id`
    /// before the write transaction committed.
    StaleFamilyToken {
        neighborhood_id: String,
        family_id: u16,
        expected_epoch: u64,
        current_epoch: Option<u64>,
    },
    /// A bulk pixel read exceeded [`MAX_BULK_ALBUM_PIXEL_BYTES`]; callers should
    /// use [`PhotoAlbumStore::list_summaries`] + [`PhotoAlbumStore::list_page`]
    /// or [`PhotoAlbumStore::get`].
    BudgetExceeded {
        record: String,
        limit_bytes: usize,
        required_bytes: usize,
    },
    /// Outer SHA-256 verification failed on an album index or photo record.
    CorruptChecksum {
        record: String,
        expected: [u8; 32],
        actual: [u8; 32],
    },
    /// Record was written by an unsupported or newer format version.
    UnsupportedVersion {
        record: String,
        found: u32,
        min_supported: u32,
        max_supported: u32,
    },
    /// Record framing, key binding, postcard body, or structural invariants failed.
    DecodeFailed { record: String, detail: String },
    /// Underlying REDB storage or transaction error.
    Store(String),
}

impl fmt::Display for AlbumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput(msg) => write!(f, "invalid photo album input: {msg}"),
            Self::AlbumFull {
                neighborhood_id,
                family_id,
                max_entries,
            } => write!(
                f,
                "photo album for neighborhood {neighborhood_id:?} family {family_id} is full \
                 (maximum {max_entries} entries)"
            ),
            Self::PhotoNotFound {
                neighborhood_id,
                family_id,
                photo_id,
            } => write!(
                f,
                "photo {photo_id} not found in neighborhood {neighborhood_id:?} family {family_id}"
            ),
            Self::InvalidIndex { index, len } => {
                write!(
                    f,
                    "album move index {index} out of bounds for {len} entries"
                )
            }
            Self::StaleNeighborhoodInstance {
                neighborhood_id,
                expected_instance_id,
                current_instance_id: Some(current),
            } => write!(
                f,
                "stale neighborhood instance for {neighborhood_id:?}: expected \
                 {expected_instance_id:#034x}, current {current:#034x}"
            ),
            Self::StaleNeighborhoodInstance {
                neighborhood_id,
                expected_instance_id,
                current_instance_id: None,
            } => write!(
                f,
                "stale neighborhood instance for {neighborhood_id:?}: expected \
                 {expected_instance_id:#034x}, neighborhood no longer exists"
            ),
            Self::StaleFamilyToken {
                neighborhood_id,
                family_id,
                expected_epoch,
                current_epoch: Some(current),
            } => write!(
                f,
                "stale household token for neighborhood {neighborhood_id:?} family {family_id}: \
                 expected epoch {expected_epoch}, current epoch {current}"
            ),
            Self::StaleFamilyToken {
                neighborhood_id,
                family_id,
                expected_epoch,
                current_epoch: None,
            } => write!(
                f,
                "stale household token for neighborhood {neighborhood_id:?} family {family_id}: \
                 expected epoch {expected_epoch}, household no longer exists"
            ),
            Self::BudgetExceeded {
                record,
                limit_bytes,
                required_bytes,
            } => write!(
                f,
                "{record}: bulk album read requires at least {required_bytes} pixel bytes, \
                 exceeding limit {limit_bytes}; use list_summaries + list_page/get"
            ),
            Self::CorruptChecksum { record, .. } => {
                write!(f, "{record}: corrupt photo album checksum")
            }
            Self::UnsupportedVersion {
                record,
                found,
                min_supported,
                max_supported,
            } => write!(
                f,
                "{record}: unsupported photo album format {found} \
                 (supported {min_supported}..={max_supported})"
            ),
            Self::DecodeFailed { record, detail } => {
                write!(f, "{record}: failed to decode photo album record: {detail}")
            }
            Self::Store(msg) => write!(f, "photo album store error: {msg}"),
        }
    }
}

impl std::error::Error for AlbumError {}

impl From<AlbumError> for Error {
    fn from(error: AlbumError) -> Self {
        match error {
            AlbumError::Store(msg) | AlbumError::InvalidInput(msg) => Error::Store(msg),
            other => Error::Snapshot(other.to_string()),
        }
    }
}
