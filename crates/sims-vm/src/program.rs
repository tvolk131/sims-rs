use crate::{Error, Result};
use sims_content::{Animations, ArchivePool, Catalog, Index, Object, People};
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::career::Level;
use sims_formats::execution::{self, ObjectFunction, ObjectFunctions, Slots};
use sims_formats::iff::Iff;
use sims_sim::TypeAttributes;
use sims_sim::rooms::Tuning;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

mod careers;
mod link;
mod loading;
mod lookup;
mod resources;
#[cfg(test)]
mod tests;

pub use careers::{
    Career, Careers, FAME_FILE, ICON_FILE, LoadedStrings, character_files, fame_strings,
    icon_frames, loaded_order, sprite_frames, unported_strings,
};
use careers::{career_texts_end_with_pool, careers_with_pool, english_fallback, group_master};
pub use loading::load_library;
use loading::{
    compute_autonomy_constants, compute_room_tuning, load_library_with_pool, parse_score_curves,
};
pub use resources::{LABEL_FILE, labels_hold_no_token};
pub(crate) use resources::{definition_words, type_attribute_record};
use resources::{find, is_native_portrait_bmp, resource_set, string_table, strings_read_as_ported};

/// Precomputed immutable tuning constants and parsed score curves attached to
/// a linked [`Library`] during [`Program::link_with_pool`].
#[derive(Debug, Clone, Default)]
pub struct LibraryTuningCache {
    room_tuning: Option<Tuning>,
    autonomy_constants: Option<crate::autonomy::Constants>,
    score_curves: BTreeMap<u16, Vec<sims_sim::motives::Curve>>,
}

/// Fast-path lookup tables derived once from a linked [`Program`] and
/// [`Catalog`] (stored on [`crate::boot::Lot`] and borrowed into
/// [`crate::Interpreter`]).
#[derive(Debug, Clone)]
pub(crate) struct ProgramFast {
    /// Dense semi-global resource index (`semi_globals[owner] == program.semi_globals[&owner]`).
    pub semi_globals: Vec<Option<usize>>,
    /// GUIDs that appear more than once in `catalog.objects`.
    pub duplicate_guids: BTreeSet<u32>,
}

impl ProgramFast {
    pub(crate) fn build(program: &Program, catalog: &Catalog) -> Self {
        let max_res = program
            .semi_globals
            .keys()
            .next_back()
            .copied()
            .map_or(0, |k| k + 1);
        let mut semi_globals = vec![None; max_res];
        for (&owner, &semi) in &program.semi_globals {
            semi_globals[owner] = semi;
        }
        let mut seen = BTreeSet::new();
        let mut duplicate_guids = BTreeSet::new();
        for object in &catalog.objects {
            if !seen.insert(object.guid) {
                duplicate_guids.insert(object.guid);
            }
        }
        Self {
            semi_globals,
            duplicate_guids,
        }
    }

    #[inline]
    pub(crate) fn semi_global(&self, owner: usize) -> Option<usize> {
        self.semi_globals.get(owner).copied().flatten()
    }
}

/// The SLOT entry kind that makes a routing slot (0x46e3a0).
const ROUTING_SLOT: u16 = 3;
/// The global file's SLOT chunk that holds the lot's global routing slots
/// (0x440630).
const GLOBAL_SLOT_CHUNK: u16 = 100;

/// The code and constants one IFF file provides, shared between the
/// programs that link it ([`Library`]).
#[derive(Debug, Clone, Default)]
pub struct LibraryData {
    /// BHAV trees by chunk ID.
    pub behaviors: BTreeMap<u16, Behavior>,
    /// BCON constant tables by chunk ID.
    pub constants: BTreeMap<u16, Vec<i16>>,
    /// Each OBJD's callback table, by OBJD chunk ID.
    pub callbacks: BTreeMap<u16, Vec<ObjectFunction>>,
    /// Each OBJD as the original holds it once registered, as 16-bit words,
    /// by OBJD chunk ID. See [`definition_words`].
    pub definitions: BTreeMap<u16, [i16; DEFINITION_WORDS]>,
    /// OBJD chunk IDs in the file's native resource order.
    pub definition_order: Vec<u16>,
    /// Interaction tables (TTAB) by chunk ID. None is a table this reader
    /// cannot decode; using one is an error, having one is not.
    pub interactions: BTreeMap<u16, Option<InteractionTable>>,
    /// How many slots of each SLOT chunk can hold an object (kind 0), by
    /// chunk ID.
    pub containers: BTreeMap<u16, usize>,
    /// Each SLOT chunk's entries, by chunk ID: what an object of a type
    /// whose word 20 names the chunk copies into its slot table (object
    /// +0x13c) and Go To Routing Slot reads.
    pub slots: BTreeMap<u16, Vec<sims_formats::execution::Slot>>,
    /// Each BHAV's name, by chunk ID: what Run Tree By Name looks trees up
    /// by.
    pub names: BTreeMap<u16, String>,
    /// The names in string table 303, the table Run Tree By Name reads
    /// tree names from: its entries in the first language, in order.
    pub tree_names: Vec<String>,
    /// Named tuning tables (FCNS) by chunk ID.
    pub tuning: BTreeMap<u16, sims_formats::tuning::Constants>,
    /// Each string table (STR#) by chunk ID: its entries in the first
    /// language, in order.
    pub strings: BTreeMap<u16, Vec<String>>,
    /// Each catalog string table (CTSS) by chunk ID: every entry, with its
    /// language, from the resource the loader finds (`Iff::get`). A
    /// definition's word 41 names its table, whose US English slot 1
    /// (`0x4061e3`, `0x470ca7(0, 0)`, `0x471411(1, -1)`) the formatter writes
    /// for `$Me`, `$Object`, and `$Neighbor` (`0x457d3b`).
    pub catalog_strings: BTreeMap<u16, Vec<(u8, String)>>,
    /// The catalog string tables (CTSS) whose resource the loader (`0x470ca7`)
    /// reads in a way not ported, by ID, each with why ([`unported_strings`]).
    pub unported_catalog_strings: BTreeMap<u16, &'static str>,
    /// The string tables (STR#) as the original's loader finds them
    /// (0x46feac), by ID, where that differs from [`LibraryData::strings`]
    /// (the chunks in file order, the last of an ID kept, each table's
    /// first-language entries in file order): the resource of the ID
    /// ([`Iff::get`]: deleted chunks skipped, 0x41c542), with its
    /// first-language entries in the loader's order ([`loaded_order`]), or
    /// None when the file has chunks of the ID but no resource. Read
    /// through 0x47028b by Dialogs (0x43601c), Add/Change Action String
    /// (0x44cc07), Run Tree By Name and Change Suit's table 304 (0x45dacb
    /// -> 0x465a33 -> 0x47028b at 0x465a6b), and through 0x4702f9 by a
    /// person definition's own posture-clip table (0x59db55 -> 0x457b84 ->
    /// 0x456840 -> 0x401039 -> 0x4702f9 -> 0x46feac); see [`LibraryData::loader_strings`]. Kept on
    /// [`LibraryData::strings`], not traced: the global posture-clip tables
    /// (preloaded at `[0x6f7698]`), Reach's tables 154 and 155, and the
    /// motive and score curves.
    pub loaded_strings: BTreeMap<u16, Option<Vec<String>>>,
    /// The string tables (STR#) whose resource the loader (0x46feac, the
    /// 0x47028b call with argument 3 zero) reads in a way not ported, by
    /// ID, each with why ([`unported_strings`]). Dialogs and Add/Change
    /// Action String read it.
    pub unported_strings: BTreeMap<u16, &'static str>,
    /// The IDs of the file's legacy string tables (CST resources), which
    /// are not read: the original's string loader falls back to one when
    /// the file has no STR# of the ID (0x4702c7, 0x47018e to 0x4701e6).
    /// The loader compares the type with 0x435354, and the header reader
    /// reads the type's bytes big-endian (0x41a5af, 0x472fbf), so the tag
    /// is `\0CST`.
    pub legacy_strings: BTreeSet<u16>,
    /// The IDs of the file's legacy catalog string tables (CATS), which
    /// are not read: the catalog's name lookup (`0x4061e3`) checks for a
    /// `CATS` resource of the table's ID before reading `CTSS`.
    pub legacy_catalog_strings: BTreeSet<u16>,
    /// The sound event each FWAV chunk names, by chunk ID: what Play
    /// Sound Event plays (0x582c57). The name is the chunk's bytes up to
    /// the first zero, read as Latin-1.
    pub sounds: BTreeMap<u16, String>,
    /// Whether the file holds a decodable neutral-language `BMP_` 2002
    /// (`0x7d2`, high byte of flags 0) portrait image ("faces", `0x4e9260` →
    /// `0x4dece6` → `0x4ded4a` → `0x41cb2f` → `0x41bab1`) that `0x4e92a8` can
    /// load without calling `0x4e8c5d`.
    pub has_portrait_bitmap: bool,
    /// Whether the original opens this file writable (`iResFile::CanWrite`,
    /// `vtable[+0x20]`, checked at `0x4e8cc6` and `0x4e9031`): true only for
    /// loose `.iff` files under the neighborhood's `Characters` mount
    /// (`0x43c6b9`, `0x43c2c1`, `0x43c5bf`, `0x43e48a`, `0x465970`,
    /// `0x413083`). FAR archive members (`ResolveResFile`, `0x5cfb38`) and
    /// files from other mounts (`0x43aa03`) are read-only.
    pub writable: bool,
    /// Precomputed tuning constants and parsed score curves populated by
    /// [`Program::link_with_pool`]. Left `None` by [`LibraryData::default`] so
    /// synthetic test fixtures that mutate `tuning`/`strings` always read live.
    #[doc(hidden)]
    pub cached_tuning: Option<LibraryTuningCache>,
}

/// One IFF file's code and constants ([`LibraryData`]), held behind an
/// [`Arc`]: cloning a library (a program cloned from an install's base
/// program, or [`Program::link_with_base_cache`] keeping the libraries it does
/// not read again) shares it instead of copying every tree, string and
/// table. Reads see the [`LibraryData`] through `Deref`; a write copies a
/// shared library first (`Arc::make_mut`), so no other holder sees it.
#[derive(Clone, Default)]
pub struct Library(Arc<LibraryData>);

impl Library {
    /// Whether `self` and `other` share one library.
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl LibraryData {
    /// The first-language entries of STR# `table` as the original's string
    /// loader finds them (0x47028b with argument 3 zero, through
    /// 0x46feac): [`LibraryData::loaded_strings`] where that differs from
    /// [`LibraryData::strings`], the latter otherwise. None when the file
    /// has no resource of the ID. Fails, with what is not ported, for a
    /// table the loader reads in a way not ported
    /// ([`LibraryData::unported_strings`]) and for a legacy CST the loader
    /// would read in place of a missing STR# (0x4702c7).
    pub(crate) fn loader_strings(
        &self,
        table: u16,
    ) -> std::result::Result<Option<&[String]>, String> {
        if let Some(why) = self.unported_strings.get(&table) {
            return Err(format!("STR# {table} {why}: not ported"));
        }
        let entries = match self.loaded_strings.get(&table) {
            Some(loaded) => loaded.as_deref(),
            None => self.strings.get(&table).map(Vec::as_slice),
        };
        if entries.is_none() && self.legacy_strings.contains(&table) {
            return Err(format!(
                "no STR# {table} but a legacy CST {table}, which the original's loader reads \
                 instead (0x4702c7, 0x47018e to 0x4701e6): not ported"
            ));
        }
        Ok(entries)
    }
}

impl From<LibraryData> for Library {
    fn from(data: LibraryData) -> Self {
        Self(Arc::new(data))
    }
}

impl std::ops::Deref for Library {
    type Target = LibraryData;

    fn deref(&self) -> &LibraryData {
        &self.0
    }
}

impl std::ops::DerefMut for Library {
    fn deref_mut(&mut self) -> &mut LibraryData {
        Arc::make_mut(&mut self.0)
    }
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// The `BMP_` chunk ID of a person file's portrait faces (`0x4e9260`).
const PORTRAIT_BITMAP: u16 = 2002;

/// The string table Run Tree By Name instructions name their trees in.
pub const TREE_NAMES: u16 = 303;

/// The global file's tuning table that holds the room score constants.
const ROOM_TUNING: u16 = 3;

/// The global file's tuning table with Find Best Interaction's constants.
pub(crate) const AUTONOMY_TUNING: u16 = 2;

/// The global file's tuning tables with the motive decay rates of the
/// three kinds of person, in kind order.
const MOTIVE_TUNING: [u16; 3] = [1, 5, 6];

/// The global file's string tables with the curves that weigh an adult's
/// and a child's motives in the mood.
const ADULT_MOOD: u16 = 502;
const CHILD_MOOD: u16 = 504;

/// The words in a registered object definition: the original keeps every
/// OBJD as a 216-byte record.
pub const DEFINITION_WORDS: usize = 108;

/// What a tree ID names, seen from an object's file.
#[derive(Debug, Clone, Copy)]
pub enum Tree<'a> {
    /// IDs below 256 are primitives, built into the interpreter.
    Primitive(u16),
    /// A BHAV, with the resource that holds it.
    Behavior(usize, &'a Behavior),
    /// No tree with this ID where the ID points.
    Missing,
}

/// The callbacks an object definition names, in table order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Callback {
    Init = 0,
    Main = 1,
    /// Function 7: asked of an object when the lot's rooms have been
    /// worked out again (0x442659).
    RoomsChanged = 7,
}

/// When an OBJD has no OBJf table, the original reads its callbacks from
/// these OBJD byte offsets, in callback order (init, main, load, ...).
const DEFINITION_CALLBACKS: [usize; 30] = [
    0x56, 0x0a, 0x5e, 0x68, 0x78, 0x2a, 0x7c, 0x64, 0x9c, 0x58, 0x94, 0x60, 0x5a, 0x6a, 0x6e, 0x22,
    0x0c, 0x18, 0x30, 0x32, 0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42, 0x76, 0xa0,
];

/// The code a set of objects can run.
#[derive(Debug, Clone)]
pub struct Program {
    /// The resource holding `Global.iff`.
    pub global: usize,
    /// Libraries by resource number in the index.
    pub libraries: BTreeMap<usize, Library>,
    /// Each object file's semi-global file, from the catalog.
    pub semi_globals: BTreeMap<usize, Option<usize>>,
    /// The careers in the original's order: one for each CARR chunk of
    /// `work.iff`, in resource order (0x403e3f to 0x403f1f), with the
    /// string tables the career loader (0x403d64) and the fame table
    /// (0x404e74) read. None when the install has no `work.iff`, or has a
    /// `Careers.txt`, which overrides the table through a loader that is
    /// not ported (0x4036e8).
    pub careers: Option<Careers>,
    /// Whether the texts a dialog's career tokens may write are known to
    /// hold no career token past their first character, so the career
    /// passes end ([`crate::primitives::dialog::may_hold_career_token`]):
    /// true only when `work.iff` was read for [`Program::careers`] and no
    /// string of it (every STR# entry in every language, and every
    /// career's name and level strings) holds one. The token switch
    /// (0x44ca7b) reads kind 0 through 0x4035d0 (the career's +0x5c, or
    /// +0x68 for a woman when it is not empty), kind 1 the level's +0x3b4
    /// (0x455750) and kind 2 through 0x4033d2 (the level's +0x58, or +0xe4
    /// for a woman when +0xe0 is not empty); the level's strings are filled
    /// (0x404220, 0x404269, 0x4042c0, 0x404310, 0x40432e) from the career's
    /// STR# tables `id` (0x403fe5) and `id + 1000` (0x40404a) of `work.iff`
    /// through 0x47028b, and the career's own names (+0x5c, +0x68) from
    /// entries 2 and 3 of its STR# `id` (0x4040b0..0x4040fb, through
    /// 0x4704fa). Verified against the disassembly; no sweep of the whole
    /// image for other writers of these strings was made.
    pub career_texts_end: bool,
    /// Whether the default button labels a dialog shows for a string it
    /// does not name (STR# 142 of `GameData/UIText.iff`, 0x435fee,
    /// 0x43600a) are known to hold no `$`, so no token
    /// ([`labels_hold_no_token`]). When they are not, a dialog with a
    /// default string fails loudly.
    pub labels_hold_no_token: bool,
    /// Each lot's zoning, by lot number: 1 residential, 2 community. It
    /// comes from the neighborhood ([`sims_content::Neighborhood::zoning`]),
    /// so [`Program::link`] leaves it empty for the caller to fill.
    pub zoning: BTreeMap<i16, i32>,
    /// The animation clips persons play, by name. They come from the
    /// install's animation files ([`sims_content::Animations::load`]), so
    /// [`Program::link`] leaves this empty for the caller to fill.
    pub animations: Animations,
    /// The skeletons and profiles of the person types the lot may make or
    /// reset: what a new person's constructor builds and what reading a
    /// person's appearance again reads (0x5888d3). They come from the
    /// install ([`sims_content::People::load`]), so [`Program::link`]
    /// leaves this empty for the caller to fill.
    pub people: People,
    /// What the sprite cache the headlines draw from (\[0x6f0c08\],
    /// made at 0x4144c4 from `GameData/Sprites.iff`) gives as each
    /// sprite's frame count (0x4c8deb), by sprite ID: see
    /// [`icon_frames`]. A sprite the file does not have has 0 frames.
    /// None when it was not read: showing an icon then fails.
    /// [`Program::link`] leaves it None for the caller to fill.
    pub icon_frames: Option<BTreeMap<u16, i32>>,
    /// The suit and texture names Make New Character picks a new
    /// person's body and head from ([`sims_content::Wardrobe`]). None when
    /// they were not read: making a character then fails.
    /// [`Program::link`] leaves it None for the caller to fill.
    pub wardrobe: Option<sims_content::Wardrobe>,
    /// Native-ordered suit and texture lists (`0x409255`, `0x40895a`) for
    /// exact index selection in Make New Character (`0x44b151`, `0x44b167`,
    /// `0x44b07e`), or the error that blocked loading them on a real install
    /// (failing Make New Character loudly rather than falling back to sorted
    /// `wardrobe`). [`Program::link`] leaves it None for synthetic fixtures.
    pub ordered_wardrobe: Option<std::result::Result<sims_content::ImportWardrobe, String>>,
    /// The numbers of the `User%05d.iff` files in the neighborhood's
    /// `Characters` folder: the file numbers Make New Character's copy
    /// finds taken (0x4722b8), besides those of the types it makes.
    /// [`Program::link`] leaves it empty for the caller to fill.
    pub character_files: BTreeSet<i32>,
    /// The installed-expansions mask: the application's word at +0x66
    /// (\[0x6e48bc\]+0x66), which the original sets from the registry at
    /// startup (0x43ae81). The person factory's pet guard reads it
    /// (0x440d8b). [`Program::link`] leaves it 0, no pack installed, for
    /// the caller to fill.
    pub expansions: u16,
    /// The GUIDs of the types registered from the neighborhood's
    /// `Characters` folder, which the original registers with kind 1
    /// (bits 2 and 3 of the type record's +0xb4, 0x424a8b, 0x43c228,
    /// 0x43bd19). [`Program::link`] leaves it empty for the caller to
    /// fill.
    pub characters: BTreeSet<u32>,
}
