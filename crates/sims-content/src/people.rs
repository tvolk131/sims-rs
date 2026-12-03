//! What the original needs, besides a house file and the neighborhood's
//! records, to construct the people a house's saved objects include: their
//! skeletons and the profiles their resets read.

use crate::file_table::SuitTable;
use crate::import_wardrobe::{
    AvatarPaths, MountedDir, listed_names, mount_avatar_paths, resources_with_dir,
};
use crate::pool::{ArchivePool, worker_count};
use crate::{Catalog, Error, Index, Install, Resource, Result};
use sims_formats::avatar::catalog::{Asset, Binary};
use sims_formats::avatar::index::{IndexReader, Kind};
use sims_formats::avatar::{Cmx, read_bmf, read_skn};
use sims_formats::far::encode_name;
use sims_formats::iff::Iff;
use sims_formats::strings::{StringTable, decode};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

mod person_types;
mod registry_load;
mod registry_skeletons;
mod skeleton_files;
#[cfg(test)]
mod tests;

use person_types::body_strings;
pub use person_types::decode_body_strings;
pub(crate) use skeleton_files::read_suits;
use skeleton_files::{
    DecodedSkeletons, parse_cmx_catalog, read_bcf_appearances, read_bcf_appearances_list,
    read_bcf_skeletons, valid_mesh_bones, valid_mesh_bones_uncached,
};
pub use skeleton_files::{skeleton_name, skeleton_scales};

/// The skeleton a type of person is built on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skeleton {
    /// The skeleton's name, from the type's body strings.
    pub name: String,
    /// The file that holds it, as a path relative to the install.
    pub file: String,
    /// Its place among the skeletons of that file.
    pub place: usize,
    /// For every skeleton of the file, in the file's order, the wiggle
    /// scale of each bone (the integer at bone offset 0x78).
    pub scales: Vec<Vec<i32>>,
    /// The skeleton's bones, in the file's order, as far as posing reads
    /// them: what the walk's strides are worked out from (0x58831d).
    pub bones: Vec<Bone>,
}

impl Skeleton {
    /// The place of the bone named exactly `name`, matching 1.91.
    ///
    /// 1.91 gives every bone name it reads one number for the whole run.
    /// The table is a hash map at 0x6f6d80 (0x59875c), and the next number
    /// is taken from 0x6d1be8. The map's key compare 0x431726 checks the
    /// length and then the bytes (`memcmp`), so case counts.
    ///
    /// A skin files each of its bones under that number (0x599028 grows
    /// the vector at +0x70 to the number + 1, and leaves the gaps null).
    /// Every other name is looked up by its number too:
    /// - a motion's bone (motion +0xc, set at 0x5964fa and 0x59687a);
    /// - a mesh binding's bone (0x59485c, 0x594ad8);
    /// - a mesh's bone list (0x599e50);
    /// - a bone found by name (0x5990e0).
    ///
    /// So a name in another case is a different bone.
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }
}

/// One bone of a skeleton, as posing reads it. Floats are kept as the
/// bits of the file's single-precision values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bone {
    /// The bone's name, which a clip's motion names it by.
    pub name: String,
    /// The bone it hangs from, by place; None for the root.
    pub parent: Option<usize>,
    /// Its rest position relative to its parent.
    pub translation: [u32; 3],
    /// Its rest rotation relative to its parent, a quaternion.
    pub rotation: [u32; 4],
    /// Whether a layer below weight 1 blends with what the bone holds
    /// (the third of the bone's flags, native bone +0x74, read by
    /// 0x597fc0); a bone that does not blend takes the layer's sample
    /// whatever its weight.
    pub blends: bool,
}

/// What a person's reset reads from the person type's files when it
/// reloads the person's appearance (0x5888d3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    /// Strings 1 and 2 of the type's body strings, counting from 0: the
    /// initial body and head outfit strings (`"suit,BODY=..."` /
    /// `"suit,HEAD-HEAD=..."`). None is a string the table does not have.
    pub body: Option<String>,
    pub head: Option<String>,
    /// Strings 12, 13 and 14 of the type's body strings, counting from 0:
    /// the gender, the age and the skin tone. None is a string the table
    /// does not have; an empty string is still a string.
    pub gender: Option<String>,
    pub age: Option<String>,
    pub skin: Option<String>,
    /// The skin tone names: string table 8192 of the type's semi-global
    /// file, in order. Empty when the file or the table is missing.
    pub tones: Vec<String>,
    /// Strings 3 to 6 of the type's body strings, counting from 0, which
    /// the animator binds its anchors to (0x5924a4): the bone that holds
    /// the head's point ("HEAD"), that point's name ("Top"), the bone that
    /// holds the hand's ("R_HAND") and that point's name ("Palm"). None
    /// is a string the table does not have.
    pub rig: [Option<String>; 4],
    /// Non-empty body string rows beyond the default body/head rows (row index
    /// -> raw string), for outfit changes (`0x58a178`: naked row 15, swim
    /// rows 16/31, formal rows 27/30, pajamas row 32, winter row 33, high
    /// fashion row 34, and special NPC suit rows).
    pub suit_rows: BTreeMap<usize, String>,
}

/// Decoded contents of one `.ndx`-referenced `.bcf` skeleton catalog: its
/// skeletons in file order plus any decode error encountered partway through.
pub type IndexedCatalog = (Vec<Skeleton>, Option<String>);

/// Decoded appearances of one `.ndx`-referenced `.bcf` catalog (`0x5a38da` →
/// `0x59f35f`): each lowercased appearance name in file order mapped to whether
/// its first definition in that catalog has a valid `"HEAD"` mesh binding, plus
/// any decode error encountered partway through.
pub type IndexedSuitCatalog = (Vec<(String, bool)>, Option<String>);

/// The skeletons and profiles of a set of person types.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct People {
    /// Each person type's skeleton, by the type's GUID.
    pub skeletons: BTreeMap<u32, Skeleton>,
    /// Skeletons already loaded at startup (eager `.bcf` catalogs only —
    /// `.ndx` catalogs stay unloaded in [`People::indexed_skeletons`] until
    /// runtime lookup order resolves them), keyed byte-for-byte by skeleton
    /// name (`0x5a0384`, `0x5a280f`).
    pub skeletons_by_name: BTreeMap<String, Skeleton>,
    /// Still-unloaded `.ndx`-indexed skeletons (`0x584562` → `0x59fc48`),
    /// keyed byte-for-byte by skeleton name: `Ok(catalog_location)` pointing
    /// into [`People::indexed_catalogs`], or `Err(reason)` if blocked by an
    /// earlier decode error or missing catalog.
    pub indexed_skeletons: BTreeMap<String, std::result::Result<String, String>>,
    /// Decoded skeletons for each catalog referenced by
    /// [`People::indexed_skeletons`], keyed by catalog location, so runtime
    /// lookups (`0x5a0384` → `0x59f18c`–`0x59f19f`) can populate unloaded
    /// sibling entries in exact runtime call order.
    pub indexed_catalogs: BTreeMap<String, IndexedCatalog>,
    /// Each person type's body string 0 (skeleton name, `STR#` word 19 row 0),
    /// kept even when the `.bcf` skeleton itself is unavailable (for the early
    /// pet guard at `0x440d63`).
    pub skeleton_names: BTreeMap<u32, String>,
    /// Each person type's profile, by the type's GUID.
    pub profiles: BTreeMap<u32, Profile>,
    /// The names of the suits (appearances) the avatar registry holds
    /// (eager `.cmx` and `.bcf` catalogs in the `0x5835ed` appearance
    /// paths, lowercased by `0x594d73`/`0x595140`, plus indexed `.ndx`
    /// appearance entries from `0x584562` → `0x5a0212` → `0x59fc48` whose
    /// first-registered `.bcf` catalog defines the appearance).
    pub suits: BTreeSet<String>,
    /// Appearance names registered eagerly from `.cmx` and `.bcf` catalogs at
    /// startup (`0x59f844`, already loaded so later `.ndx` loads cannot
    /// override them at `0x59f34c`).
    pub eager_suits: BTreeSet<String>,
    /// Winning startup catalog location (`Resource::location`) for each eager
    /// appearance in [`People::eager_suits`], matching first-registration
    /// precedence (`0x59f844` / `0x59f34c`).
    pub eager_suit_catalogs: BTreeMap<String, String>,
    /// Still-unloaded `.ndx`-indexed appearances (`0x584562` → `0x59fc48`),
    /// keyed by lowercased appearance name: `Ok(catalog_location)` pointing
    /// into [`People::indexed_suit_catalogs`], or `Err(reason)` if its catalog
    /// is missing or unreadable.
    pub indexed_suits: BTreeMap<String, std::result::Result<String, String>>,
    /// Decoded appearances for each `.bcf` catalog referenced by
    /// [`People::indexed_suits`], keyed by catalog location, so runtime
    /// lookups (`0x5a044d` → `0x5a38da` → `0x59f35f`) can populate unloaded
    /// sibling appearance entries in exact runtime call order.
    pub indexed_suit_catalogs: BTreeMap<String, IndexedSuitCatalog>,
    /// Per-catalog required `"HEAD"` mesh bone lists for each `.bcf` catalog
    /// in [`People::indexed_suit_catalogs`] (`catalog_location -> suit_name ->
    /// Vec<Vec<String>>`), so runtime loads (`0x59f34c..0x59f35f`) preserve the
    /// first-loaded catalog's mesh requirements (`0x599f8a..0x59a01c`).
    pub indexed_suit_head_bones: BTreeMap<String, BTreeMap<String, Vec<Vec<String>>>>,
    /// Each avatar catalog or index in the original's search paths whose
    /// skeletons or suits stopped decoding, by location, with the error:
    /// its suits after that point are missing from `suits`.
    pub suit_errors: BTreeMap<String, String>,
    /// Every winning suit name (`.cmx` / `.bcf` appearance, first registration
    /// wins per `0x59ea68`/`0x59f34c`) that has at least one exact byte-for-byte
    /// `"HEAD"` bone binding (`0x4e810d` → `0x4e81a4` → `0x431726`) whose
    /// `.bmf` or `.skn` mesh exists and decodes (`0x595629` → `0x59e1b6` →
    /// `0x59e32a`).
    pub head_suits: BTreeSet<String>,
    /// For each suit in [`People::head_suits`] (and lazy `.ndx` suits with
    /// decodable `"HEAD"` meshes), the list of required skeleton bone names for
    /// each decodable `"HEAD"` mesh (`0x599f8a..0x59a01c` rejects a mesh if any
    /// bone it names is missing from the Sim's skeleton).
    pub head_mesh_bones: BTreeMap<String, Vec<Vec<String>>>,
    /// Whether each loaded person type's initial body/head suits (body
    /// strings 1 and 2) bind `"HEAD"` byte-for-byte with a valid mesh
    /// (`0x4e725f` → `0x4e7817` → `0x4e810d` → `0x4e81a4` → `0x431726` →
    /// `0x4e7824`). Absent when a suit catalog failed to decode before
    /// confirming a binding or in synthetic fixtures that do not populate it.
    pub portrait_head: BTreeMap<u32, bool>,
    /// The startup avatar registry's appearance hash table (`[AvatarRegistry + 0x28]`,
    /// `0x59f844` + `0x59fc48`), in exact native bucket/chain layout for
    /// `0x409255` (`0x6e48a0`).
    pub suit_table: SuitTable,
    /// Texture stems (`BMP` then `TGA`, truncated to 63 bytes) from the
    /// startup texture search paths (`0x414633` → `0x40895a` → `0x6e48b0`),
    /// in exact native scan order.
    pub textures: Vec<String>,
}

/// The body strings that name a person's initial body and head suits.
const BODY_SUIT: usize = 1;
const HEAD_SUIT: usize = 2;

/// The string table an object definition of type 2 names its body in: the
/// definition's word 19 (0x457f60). Its first string is the skeleton's
/// name.
const BODY_STRINGS: usize = 19 * 2;

/// The body strings a reset reads (0x5888d3), counting from 0.
const GENDER: usize = 12;
const AGE: usize = 13;
const SKIN: usize = 14;
/// The first of the four body strings the animator's anchors read
/// (0x5924a4), counting from 0.
const RIG: usize = 3;

/// The string table of a semi-global file that names the skin tones.
const SKIN_TONES: u16 = 8192;

/// One skeleton registration in [`AvatarRegistry`].
#[derive(Debug, Clone)]
enum SkeletonEntry {
    /// Registered eagerly by `0x59f844` → `0x59f087` → `0x59f132`.
    Loaded {
        file: String,
        place: usize,
        scales: Vec<Vec<i32>>,
        bones: Vec<Bone>,
    },
    /// Registered lazily by `0x584562` → `0x5a0212` → `0x59fc48` from an
    /// `.ndx` file, and loaded on demand at `0x5a0384` → `0x5a3810` →
    /// `0x59e60e`.
    Indexed {
        ndx_location: String,
        directory: MountedDir,
        catalog_bcf: Vec<u8>,
    },
    /// Attempted lazy lookup that did not populate the entry (`0x5a389b`):
    /// subsequent catalog loads discard matching records (`0x59f18c`).
    Failed(String),
}

/// The original's startup avatar registry (`0x5835ed`, `0x59f844`,
/// `0x584562` → `0x5a0212` → `0x59fc48`), for skeleton (`0x5a0384`) and
/// suit (`0x5a044d`) lookup.
///
/// - **Search paths and order (`0x5835ed`).** Replays the startup mounts
///   (`0x43ae81`) and splits avatar paths into eager `appearance` folders
///   (`GameData/Skins` first, `ExpansionShared/Skeletons`, expansions in
///   reverse, loose download providers) and `indexed` folders
///   (`GameData/Animation` and download providers with `<stem>.ndx`).
///   Files outside these paths (for example `GameData/Objects`) are not
///   scanned.
/// - **Eager pass (`0x59f844`).** Reads all `.cmx` catalogs before `.bcf`
///   catalogs in `appearance` order (`0x5c1a7d`). Skeleton names keep
///   their exact byte case (`0x59f163`) and the first registration wins
///   (`0x59f132`, `0x59f18c`). Text `.cmx` skeleton sections are not
///   implemented and record a blocking skeleton error so a replacement
///   `.cmx` rig cannot be silently missed.
/// - **Indexed pass (`0x584562` → `0x5a0212` → `0x59fc48`).** Reads `.ndx`
///   streams in `indexed` order. A skeleton already registered by the
///   eager pass or an earlier `.ndx` is skipped (`0x59fd07`). Otherwise
///   `".bcf"` is appended to its catalog name (`0x59fd18`) and resolved
///   against the `.ndx` file's mounted directory on demand (`0x5a3810` →
///   `0x59e60e`).
/// - **Lookup (`0x5a0384`, `0x5a280f`).** Compares skeleton names byte for
///   byte. Fails loudly if an earlier catalog or index in registration
///   order stopped decoding its skeletons before the name was registered
///   (since it could define the name), on a miss (`0x5a03c0`), or when an
///   indexed catalog is missing or undecodable (`0x5a3810`).
pub struct AvatarRegistry {
    root: PathBuf,
    paths: AvatarPaths,
    skeletons: BTreeMap<String, (usize, SkeletonEntry)>,
    first_skeleton_error: Option<(usize, String)>,
    used_indexed_skeleton: bool,
    suits: BTreeSet<String>,
    eager_suits: BTreeSet<String>,
    eager_suit_catalogs: BTreeMap<String, String>,
    indexed_suits: BTreeMap<String, std::result::Result<String, String>>,
    indexed_catalogs: BTreeMap<String, IndexedCatalog>,
    indexed_suit_catalogs: BTreeMap<String, IndexedSuitCatalog>,
    indexed_suit_head_bones: BTreeMap<String, BTreeMap<String, Vec<Vec<String>>>>,
    head_suits: BTreeSet<String>,
    head_mesh_bones: BTreeMap<String, Vec<Vec<String>>>,
    suit_errors: BTreeMap<String, String>,
    diagnostics: BTreeMap<String, String>,
    suit_table: SuitTable,
    textures: Vec<String>,
}

/// Exported startup skeleton state from [`AvatarRegistry::export_skeletons`].
struct ExportedSkeletons {
    loaded: BTreeMap<String, Skeleton>,
    indexed: BTreeMap<String, std::result::Result<String, String>>,
    catalogs: BTreeMap<String, IndexedCatalog>,
}
