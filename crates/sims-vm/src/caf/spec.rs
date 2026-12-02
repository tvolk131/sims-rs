//! What a caller asks Create-a-Family for and gets back: the Sim and family specs, the created household, the delete report, the errors and the context a commit runs in.

use super::*;

/// Input specification for one Sim created in Create-a-Sim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimSpec {
    pub first_name: String,
    pub bio: String,
    pub age: Age,
    pub gender: Gender,
    pub skin_tone: SkinTone,
    /// Everyday body appearance stem (e.g. `"b002fafit_01"`).
    pub body_appearance: String,
    /// Everyday body texture stem (e.g. `"b002fafitmed_mom02"`).
    pub body_texture: String,
    /// Head appearance stem (e.g. `"c809fa_beth"`).
    pub head_appearance: String,
    /// Head texture stem (e.g. `"c809famed_beth3"`).
    pub head_texture: String,
    pub personality: Personality,
    /// Optional pre-rendered 3D portraits (`BMP_ 2002..=2007`). When `None`,
    /// [`PortraitBitmaps::placeholder`] is embedded.
    pub portraits: Option<PortraitBitmaps>,
}

/// Input specification for a household created in Create-a-Family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FamilySpec {
    pub family_name: String,
    pub family_bio: String,
    pub members: Vec<SimSpec>,
    /// One-based Complete Collection language code (`1` = US English).
    pub language: u8,
    /// Optional starting funds override; when `None`, uses the install's
    /// `FCNS #4` `"starting money for new family"` (default `$20,000`).
    pub starting_funds: Option<i32>,
}

impl FamilySpec {
    /// Creates a new `FamilySpec` with US English (`language = 1`) and default
    /// starting funds.
    #[must_use]
    pub fn new(
        family_name: impl Into<String>,
        family_bio: impl Into<String>,
        members: Vec<SimSpec>,
    ) -> Self {
        Self {
            family_name: family_name.into(),
            family_bio: family_bio.into(),
            members,
            language: DEFAULT_LANGUAGE,
            starting_funds: None,
        }
    }

    /// Validates household-level and per-Sim constraints matching Complete
    /// Collection 1.91 CAF rules (`1..=8` members, at least one adult human Sim,
    /// non-empty names, valid traits, valid appearance strings, valid language).
    pub fn validate(&self) -> Result<(), CafError> {
        if !(1..=20).contains(&self.language) {
            return Err(CafError::InvalidText(format!(
                "language code {} outside native 1..=20 range",
                self.language
            )));
        }
        let family_name = self.family_name.trim();
        if family_name.is_empty() {
            return Err(CafError::EmptyFamilyName);
        }
        if family_name.chars().count() > MAX_FAMILY_NAME_LEN {
            return Err(CafError::InvalidText(format!(
                "family name exceeds {MAX_FAMILY_NAME_LEN} characters"
            )));
        }
        if self.family_bio.chars().count() > MAX_BIO_LEN {
            return Err(CafError::InvalidText(format!(
                "family bio exceeds {MAX_BIO_LEN} characters"
            )));
        }
        encode_for_language(family_name, self.language, "family name")?;
        encode_for_language(&self.family_bio, self.language, "family bio")?;

        if let Some(funds) = self.starting_funds
            && funds < 0
        {
            return Err(CafError::InvalidText(format!(
                "starting funds must be non-negative, got {funds}"
            )));
        }
        if self.members.is_empty() || self.members.len() > MAX_HOUSEHOLD_MEMBERS {
            return Err(CafError::InvalidMemberCount {
                count: self.members.len(),
            });
        }
        if !self.members.iter().any(|m| m.age == Age::Adult) {
            return Err(CafError::NoAdultMember);
        }
        for (index, member) in self.members.iter().enumerate() {
            let first = member.first_name.trim();
            if first.is_empty() {
                return Err(CafError::EmptyFirstName { member: index });
            }
            if first.chars().count() > MAX_FIRST_NAME_LEN {
                return Err(CafError::InvalidText(format!(
                    "member {index} first name exceeds {MAX_FIRST_NAME_LEN} characters"
                )));
            }
            if member.bio.chars().count() > MAX_BIO_LEN {
                return Err(CafError::InvalidText(format!(
                    "member {index} bio exceeds {MAX_BIO_LEN} characters"
                )));
            }
            encode_for_language(first, self.language, "Sim first name")?;
            encode_for_language(&member.bio, self.language, "Sim bio")?;
            member.personality.validate()?;
            for (field, value) in [
                ("body_appearance", member.body_appearance.trim()),
                ("body_texture", member.body_texture.trim()),
                ("head_appearance", member.head_appearance.trim()),
                ("head_texture", member.head_texture.trim()),
            ] {
                if value.is_empty() {
                    return Err(CafError::InvalidAppearance(format!(
                        "member {index} {field} must not be empty"
                    )));
                }
                encode_w1252(value, field)?;
            }
        }
        Ok(())
    }
}

/// Result for one synthesized Sim in a newly created household.
#[derive(Debug, Clone)]
pub struct CreatedSim {
    pub guid: u32,
    pub neighbor_id: i16,
    pub file_number: i32,
    pub file_name: String,
    pub first_name: String,
    pub bio: String,
    /// Computed native zodiac sign (`1` = Aries .. `12` = Pisces).
    pub zodiac: u8,
    pub neighbor: Neighbor,
    pub iff_bytes: Vec<u8>,
}

/// Summary returned by [`commit_family`], [`commit_family_with_context`], and
/// [`import_family_fam`].
#[derive(Debug, Clone)]
pub struct CreatedHousehold {
    pub family_id: u16,
    pub family_name: String,
    pub family_bio: String,
    pub family: Family,
    /// Encoded `FAMs` chunk payload (`STR#` `-3` localized table).
    pub fams_chunk: Vec<u8>,
    pub members: Vec<CreatedSim>,
    pub revision: u64,
}

/// Summary returned by [`delete_bin_family`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedFamilyReport {
    pub family_id: u16,
    pub deleted_guids: Vec<u32>,
    pub vacated_neighbor_ids: Vec<i16>,
    pub deletion_epoch: u64,
    pub revision: u64,
}

/// Errors returned by Create-a-Family backend operations.
#[derive(Debug)]
pub enum CafError {
    EmptyFamilyName,
    InvalidMemberCount {
        count: usize,
    },
    NoAdultMember,
    EmptyFirstName {
        member: usize,
    },
    InvalidPersonality(String),
    InvalidAppearance(String),
    InvalidText(String),
    InvalidPortrait(String),
    NoFreeFamilyId,
    NoFreeCharacterFile,
    NoFreeGuid,
    NoFreeNeighborSlot,
    TemplateNotFound(u32),
    TemplateInvalid(String),
    NeighborhoodNotFound(String),
    FamilyNotFound {
        neighborhood: String,
        family: u16,
    },
    FamilyNotInBin {
        family: u16,
        house: i32,
    },
    ReservedFamily {
        family: u16,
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
    Store(sims_sim::Error),
    Format(sims_formats::Error),
    Content(sims_content::Error),
    Io(std::io::Error),
}

impl fmt::Display for CafError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyFamilyName => write!(f, "family name must not be empty"),
            Self::InvalidMemberCount { count } => write!(
                f,
                "household must have 1..={MAX_HOUSEHOLD_MEMBERS} members, got {count}"
            ),
            Self::NoAdultMember => {
                write!(f, "household must contain at least one adult human Sim")
            }
            Self::EmptyFirstName { member } => {
                write!(
                    f,
                    "household member {member} must have a non-empty first name"
                )
            }
            Self::InvalidPersonality(msg) => write!(f, "invalid personality: {msg}"),
            Self::InvalidAppearance(msg) => write!(f, "invalid appearance: {msg}"),
            Self::InvalidText(msg) => write!(f, "invalid text: {msg}"),
            Self::InvalidPortrait(msg) => write!(f, "invalid portrait: {msg}"),
            Self::NoFreeFamilyId => write!(f, "no free positive family ID available"),
            Self::NoFreeCharacterFile => {
                write!(f, "no free User%05d.iff character file number in 0..32000")
            }
            Self::NoFreeGuid => write!(f, "failed to allocate a unique character GUID"),
            Self::NoFreeNeighborSlot => write!(f, "no free positive NBRS neighbor slot available"),
            Self::TemplateNotFound(guid) => {
                write!(
                    f,
                    "person template {guid:#010x} not found in install catalog"
                )
            }
            Self::TemplateInvalid(msg) => write!(f, "invalid TemplatePerson IFF: {msg}"),
            Self::NeighborhoodNotFound(id) => {
                write!(f, "neighborhood {id:?} not found in store")
            }
            Self::FamilyNotFound {
                neighborhood,
                family,
            } => write!(
                f,
                "family {family} not found in neighborhood {neighborhood:?}"
            ),
            Self::FamilyNotInBin { family, house } => write!(
                f,
                "family {family} lives in house {house} and must be evicted before deleting"
            ),
            Self::ReservedFamily { family } => {
                write!(
                    f,
                    "family {family} is a reserved NPC/pool family and cannot be deleted"
                )
            }
            Self::NeighborhoodMismatch { expected, actual } => write!(
                f,
                "neighborhood instance changed concurrently (expected {expected}, got {actual})"
            ),
            Self::StaleNeighborhood {
                neighborhood,
                expected_revision,
                current_revision,
            } => write!(
                f,
                "neighborhood {neighborhood:?} changed concurrently (expected revision \
                 {expected_revision}, current revision {current_revision})"
            ),
            Self::Store(error) => write!(f, "{error}"),
            Self::Format(error) => write!(f, "{error}"),
            Self::Content(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CafError {}

impl From<sims_sim::Error> for CafError {
    fn from(error: sims_sim::Error) -> Self {
        Self::Store(error)
    }
}

impl From<sims_formats::Error> for CafError {
    fn from(error: sims_formats::Error) -> Self {
        Self::Format(error)
    }
}

impl From<sims_content::Error> for CafError {
    fn from(error: sims_content::Error) -> Self {
        Self::Content(error)
    }
}

impl From<std::io::Error> for CafError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// Reusable install-backed resources for Create-a-Family synthesis:
/// `TemplatePerson.iff`, all registered catalog GUIDs, optional startup
/// [`ImportWardrobe`] for Complete Collection outfit synthesis, and the
/// install's starting-funds constant (`FCNS #4`).
#[derive(Debug, Clone)]
pub struct CafContext {
    pub template_iff: Iff,
    pub catalog_guids: BTreeSet<u32>,
    pub wardrobe: Option<ImportWardrobe>,
    pub starting_funds: i32,
}

impl CafContext {
    /// Loads `TemplatePerson.iff`, catalog GUIDs, `ImportWardrobe`, and
    /// `Global.far` `FCNS #4` `"starting money for new family"` read-only from
    /// `install_root`.
    pub fn from_install(install_root: &Path) -> Result<Self, CafError> {
        let install = Install::detect(install_root)?;
        let index = Index::build(&install)?;
        let catalog = Catalog::build(&index)?;
        let definition = catalog
            .object(TEMPLATE_PERSON_GUID)
            .ok_or(CafError::TemplateNotFound(TEMPLATE_PERSON_GUID))?;
        let template_bytes = index.resources[definition.resource].read()?;
        let template_iff = Iff::parse(template_bytes)?;
        let catalog_guids: BTreeSet<u32> = catalog.objects.iter().map(|o| o.guid).collect();
        let wardrobe = Some(ImportWardrobe::load(&install)?);
        let starting_funds = read_starting_funds(&index).unwrap_or(DEFAULT_STARTING_FUNDS);
        Ok(Self {
            template_iff,
            catalog_guids,
            wardrobe,
            starting_funds,
        })
    }

    /// Builds a self-contained context for headless unit tests without an
    /// install directory on disk.
    #[must_use]
    pub fn synthetic(template_iff: Iff, catalog_guids: BTreeSet<u32>, starting_funds: i32) -> Self {
        Self {
            template_iff,
            catalog_guids,
            wardrobe: None,
            starting_funds,
        }
    }
}
