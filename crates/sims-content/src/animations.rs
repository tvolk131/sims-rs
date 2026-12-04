//! The animation clips a person's animator can play, and what of each one
//! the simulation reads.
//!
//! The original looks a clip up by name in its animation library
//! (0x59dc32, through 0x5a03e4) and builds a layer from it (0x597a88). Of
//! the clip the layer keeps its duration (clip +0x2c), the frame count of
//! its first motion (layer +0x38), and one binding per motion (layer +8),
//! each with a cursor over the motion's timed events ([`Track`]). The samples (the
//! `.cfp` file named after the clip's skill) pose the skeleton. The
//! simulation reads a pose only where the person's constructor measures
//! the walk's strides (0x58831d); the rest is presentation. A clip whose
//! samples are missing is still refused, since how the original copes
//! with that is not ported.

use crate::assets::{
    self, SKIN_FOLDERS, SOURCES, holds_semicolon, is_download, library_folder_rank, names_index,
    path_pieces,
};
use crate::import_wardrobe::{
    AvatarPaths, listed_as, listed_files, mount_avatar_paths, numbered_stems,
};
use crate::index::{all_far_members, sorted_entries};
use crate::install::{is_directory, is_regular_file, resolve};
use crate::people::{Bone, Skeleton};
use crate::pool::{ArchivePool, worker_count};
use crate::{Error, Index, Install, Resource, Result, Search};
use sims_formats::animation::{Samples, read_bcf_with_stored_indices, read_cfp};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// The last place on [`Search::Skins`] the library reads clips from
/// ([`Search::rank_indexed`]): the registry's folders, the `Downloads`
/// folders without an index, `GameData/Animation`, then the `Downloads`
/// folders with one. A folder ranked after it is read by neither pass.
const LAST_READ: usize = SKIN_FOLDERS.len() + 2;

/// The last place on [`Search::Skins`] of the registry's own path: a
/// folder ranked after it is on the index's path or on neither.
const LAST_REGISTRY: usize = SKIN_FOLDERS.len();

/// The registry's `.bcf` files in the order 0x59f844 reads them: its
/// path's folders in order, each folder's files in the order its file map
/// lists them (0x5c1a7d), as `sims-people`'s library reads them. Each
/// file's location gives its place. `paths` keeps the avatar paths, mounted
/// here when not yet.
fn registry_read_order(
    install: &Install,
    paths: &mut Option<AvatarPaths>,
    pool: &ArchivePool,
) -> Result<BTreeMap<String, usize>> {
    let avatar = match paths {
        Some(avatar) => avatar,
        None => paths.insert(mount_avatar_paths(install, false, pool)?),
    };
    let mut order = BTreeMap::new();
    let listed = listed_files(&avatar.files, &avatar.appearance, b".bcf")?;
    for (at, source) in listed.into_iter().enumerate() {
        order.entry(source.location(&install.root)).or_insert(at);
    }
    Ok(order)
}

/// Places each file a numbered entry opens instead of itself (`twins`, by
/// location, with the entry's location) where 0x5c1f62 reads it: at the
/// entry's place in the registry's listing, when that comes before the
/// file's own place or the file has none (its own listing is another
/// folder's). A clip read twice keeps its first reading (0x59ed2c), so the
/// earlier place is the one that counts. An entry's place is where the
/// listing lists it, not where the file it names is read through another
/// entry, so every place is taken from `order` before any is moved. A file
/// whose own entry opens another file instead is not read at its own place,
/// so only the places of the entries opening it count.
fn place_twins(order: &mut BTreeMap<String, usize>, twins: &[(String, String)]) {
    let opening_another: BTreeSet<&String> = twins.iter().map(|(_, numbered)| numbered).collect();
    let mut placed: BTreeMap<&String, usize> = BTreeMap::new();
    for (twin, numbered) in twins {
        if let Some(&at) = order.get(numbered) {
            let place = placed.entry(twin).or_insert(at);
            *place = (*place).min(at);
        }
    }
    for (twin, at) in placed {
        let own = if opening_another.contains(twin) {
            None
        } else {
            order.get(twin).copied()
        };
        order.insert(twin.clone(), own.map_or(at, |own| own.min(at)));
    }
}

/// What the animator reads of one clip.
///
/// Two clips are equal when they hold the same data. Of a motion's own
/// frame count ([`Channel::frames`]), that takes only the root motion's
/// ([`Clip::root`]), since nothing else reads one. Two definitions of a clip
/// that differ only in another motion's count play alike, so the library's
/// choice between definitions ([`Animations::clip`]) treats them as one,
/// as it did before the count was kept.
#[derive(Debug, Clone, Eq)]
pub struct Clip {
    /// The clip's name, as the file spells it.
    pub name: String,
    /// The skill: the name of the file that holds the clip's samples.
    pub skill: String,
    /// The clip's duration in milliseconds, as the bits of the file's
    /// single-precision float (clip +0x2c).
    pub duration: u32,
    /// How far the clip moves the person, in tiles, as the bits of the
    /// file's single-precision float (clip +0x30, read by the animator's
    /// virtual function 0x120, 0x588ed7).
    pub distance: u32,
    /// The file's flag after the distance (clip +0x34, read at 0x59703b):
    /// the clip moves the person. A walk that starts its clip keeps the
    /// phase of the clip playing before only when this is set (0x58edb6).
    pub moving: bool,
    /// The frame count of the clip's first motion, or 0 for a clip
    /// without motions (layer +0x38, 0x597b01).
    pub frames: u32,
    /// How many motions the clip has.
    pub motions: usize,
    /// The timed events of each motion that has any, in the order of the
    /// motions. Each becomes a cursor of the layer's binding for that
    /// motion (0x594778), and the layer update dispatches them (0x597c4c).
    pub tracks: Vec<Track>,
    /// Each motion's samples, in the order of the motions.
    pub channels: Vec<Channel>,
    /// How many positions and rotations the sample file holds for the
    /// clip, which reading it needs.
    pub samples: [u32; 2],
}

impl PartialEq for Clip {
    fn eq(&self, other: &Self) -> bool {
        let Clip {
            name,
            skill,
            duration,
            distance,
            moving,
            frames,
            motions,
            tracks,
            channels,
            samples,
        } = self;
        let alike = |a: &Channel, b: &Channel| {
            a.bone == b.bone && a.translation == b.translation && a.rotation == b.rotation
        };
        *name == other.name
            && *skill == other.skill
            && *duration == other.duration
            && *distance == other.distance
            && *moving == other.moving
            && *frames == other.frames
            && *motions == other.motions
            && *tracks == other.tracks
            && *samples == other.samples
            && channels.len() == other.channels.len()
            && channels
                .iter()
                .zip(&other.channels)
                .all(|(a, b)| alike(a, b))
            && self.root().map(|c| (c.frames, c.first_translation))
                == other.root().map(|c| (c.frames, c.first_translation))
    }
}

impl Clip {
    /// The motion the root displacement reads: the first whose bone is
    /// named exactly `ROOT` (0x597832 compares each name with the string at
    /// 0x6c45b4 by 0x431726).
    pub fn root(&self) -> Option<&Channel> {
        self.channels.iter().find(|channel| channel.bone == "ROOT")
    }

    /// Whether a layer playing this clip on `skeleton` binds a motion
    /// (layer +8, 1.91 0x597b41..0x597bb4).
    ///
    /// The layer's start walks the clip's motions. A motion binds when its
    /// bone number (motion +0xc) is below the length of the skin's bone
    /// vector (skin +0x70..+0x74), and the entry there is not null. The
    /// bone number comes from the name table [`Skeleton::bone`] describes,
    /// so that test holds exactly when the skeleton has a bone with the
    /// motion's name, spelled the same way. A clip with no motions binds
    /// nothing.
    ///
    /// Every clip of the Complete Collection binds a motion on each of its
    /// skeletons. So this agrees with "the clip has a motion" there, but not
    /// for a download whose motions all name bones the skeleton lacks.
    pub fn binds(&self, skeleton: &Skeleton) -> bool {
        self.channels
            .iter()
            .any(|channel| skeleton.bone(&channel.bone).is_some())
    }
}

/// Where one motion's samples are in its clip's sample file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The bone the motion moves.
    pub bone: String,
    /// The motion's own frame count (motion +0x14). The root displacement
    /// reads the position at this less 1 (0x588efb, 0x596b60); the clip's
    /// [`Clip::frames`] is only its first motion's.
    pub frames: u32,
    /// The index of the motion's first position, if it has positions.
    pub translation: Option<u32>,
    /// The index of the motion's first position as the file stores it
    /// (motion +0x24, 0x5968d4), whether or not the motion has positions:
    /// the root displacement adds it without checking (0x596b60).
    pub first_translation: i32,
    /// The index of the motion's first rotation, if it has rotations.
    pub rotation: Option<u32>,
}

/// One motion's timed events, as the original builds its list when it
/// reads the clip (0x5946fc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// The bone the motion moves. Its binding exists only if the person's
    /// skeleton has the bone.
    pub bone: String,
    /// The events, ordered by time, at most one per time.
    pub events: Vec<Event>,
}

/// One timed event: at a time into the clip, a list of properties.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Milliseconds into the clip. The file may hold any value; the layer
    /// update skips one below 0 or more than 40 past the clip's end.
    pub time: i32,
    /// The properties, as key and value, in order.
    pub properties: Vec<(String, String)>,
}

impl Track {
    /// Builds a motion's list from the file's events, in file order:
    ///
    /// - Each event's properties are read into a new list (0x59431a,
    ///   0x594390). A key is looked up as the file spells it; if the list
    ///   holds it, its value is replaced, else the pair is added. Both are
    ///   stored in lowercase (0x63822a, the C locale's), so two keys that
    ///   differ only in case are both kept, in lowercase.
    /// - The list is inserted by time (0x5946fc). An event at a time the
    ///   list already holds replaces that event's whole list.
    ///
    /// The old prototype's `properties` and `ordered`
    /// (legacy-final:crates/sims-sim/src/pose/events.rs) do the same.
    pub fn build(bone: &str, events: &[sims_formats::animation::TimedProperty]) -> Self {
        let mut by_time = BTreeMap::new();
        for event in events {
            let mut properties: Vec<(String, String)> = Vec::new();
            for (key, value) in &event.pairs {
                match properties.iter_mut().find(|(k, _)| k == key) {
                    Some((_, old)) => *old = value.to_ascii_lowercase(),
                    None => properties.push((key.to_ascii_lowercase(), value.to_ascii_lowercase())),
                }
            }
            by_time.insert(event.time_ms, properties);
        }
        Self {
            bone: bone.to_owned(),
            events: by_time
                .into_iter()
                .map(|(time, properties)| Event { time, properties })
                .collect(),
        }
    }
}

type StridesKey = (String, String, usize, String);
type StridesEntry = (u64, Vec<Bone>, [u32; 2]);
type DecodedSamplesEntry = (([u32; 2], Search), u64, Arc<Samples>);

/// Each distinct content of one sample file name, with every location that
/// holds it, in the order read.
type SampleContents = BTreeMap<Vec<u8>, Vec<String>>;

/// A file's place in the walk `Assets` lists files in: each path component
/// as its `sorted_entries` key.
type WalkKey = Vec<(Vec<u8>, Vec<u8>)>;

#[derive(Debug, Clone)]
enum ResolvedClip {
    /// Winning clip on the search path whose `.cfp` sample file is present.
    Ready(Arc<Clip>),
    /// Winning clip on the search path, but its `.cfp` sample file is missing.
    MissingSamples { skill: String },
    /// Two files define the clip differently and search-path order cannot decide.
    Conflict { file: String, other: String },
    /// Key exists with an empty definition map.
    Empty,
}

/// Every clip of the animation files, by name.
#[derive(Debug, Default)]
pub struct Animations {
    /// Each name's definitions, one per file that defines it, by the file's
    /// location relative to the install.
    clips: Arc<BTreeMap<String, BTreeMap<String, Arc<Clip>>>>,
    /// Pre-resolved clip lookup per exact clip name, built once at load time
    /// so [`Animations::clip`] avoids per-tick search-path resolution, deep
    /// `Clip`/`Channel` equality checks, and sample presence lookups.
    resolved: Arc<BTreeMap<String, ResolvedClip>>,
    /// ASCII-lowercase index over `clips` keys (kept sorted in `BTreeMap` key
    /// order) so case-insensitive fallback in [`Animations::clip`] is `O(log n)`
    /// instead of scanning every clip linearly.
    by_lower: Arc<BTreeMap<String, Vec<String>>>,
    /// The sample files (`.cfp`), by name in lowercase, without the
    /// extension or any directory an archive member's name holds: each
    /// distinct content a file of that name has, with every location that
    /// holds it, in the order read.
    samples: Arc<BTreeMap<String, SampleContents>>,
    /// The folder ([`crate::Assets::folder`]) of each location
    /// [`Animations::load`] read a clip or sample file from.
    folders: Arc<BTreeMap<String, String>>,
    /// The download folders that hold an index named after themselves
    /// (`names_index`), which puts them on the index's
    /// path.
    indexed: Arc<BTreeSet<String>>,
    /// The folders outside `Downloads` that a download folder's name splits
    /// into on the library's paths ([`library_folder_rank`]), each with
    /// whether it is on the index's path.
    pieces: Arc<BTreeMap<String, bool>>,
    /// Where in the registry pass's reading (0x59f844) each `.bcf`
    /// location it reads comes, filled by [`Animations::load`] only when two
    /// definitions of a clip tie on rank ([`Self::first_on_search_path`]),
    /// and the place of each location [`Animations::insert`] adds, in the
    /// order added.
    read_order: Arc<BTreeMap<String, usize>>,
    /// Monotonic revision bumped on every mutation so memoized stride entries
    /// stay sound even if tests mutate `Animations` in place.
    revision: u64,
    /// Memoized walk strides (`[first_bits, second_bits]`) per
    /// `(skeleton.file, skeleton.name, skeleton.place, clip.name)`, validated
    /// against `revision` and `skeleton.bones`.
    strides_cache: Arc<Mutex<BTreeMap<StridesKey, StridesEntry>>>,
    /// Memoized decoded `.cfp` sample curves keyed by lowercased skill name,
    /// `(translation_count, rotation_count)` and the search path the
    /// samples were looked up on, validated against `revision`.
    samples_cache: Arc<Mutex<BTreeMap<String, Vec<DecodedSamplesEntry>>>>,
    /// Non-fatal diagnostics recorded when skipping unreadable animation or
    /// sample files during [`Animations::load_with_pool`].
    diagnostics: Arc<Vec<String>>,
}

/// A clone shares the clips, the resolved lookups and the sample files
/// with the original (each behind an [`Arc`], copied by the first mutation of
/// either side) and starts with empty memo caches of its own.
impl Clone for Animations {
    fn clone(&self) -> Self {
        Self {
            clips: Arc::clone(&self.clips),
            resolved: Arc::clone(&self.resolved),
            by_lower: Arc::clone(&self.by_lower),
            samples: Arc::clone(&self.samples),
            folders: Arc::clone(&self.folders),
            indexed: Arc::clone(&self.indexed),
            pieces: Arc::clone(&self.pieces),
            read_order: Arc::clone(&self.read_order),
            revision: self.revision,
            strides_cache: Arc::new(Mutex::new(BTreeMap::new())),
            samples_cache: Arc::new(Mutex::new(BTreeMap::new())),
            diagnostics: Arc::clone(&self.diagnostics),
        }
    }
}

impl PartialEq for Animations {
    fn eq(&self, other: &Self) -> bool {
        self.clips == other.clips
            && self.samples.len() == other.samples.len()
            && self
                .samples
                .iter()
                .zip(other.samples.iter())
                .all(|((k1, m1), (k2, m2))| {
                    k1 == k2 && m1.len() == m2.len() && m1.keys().eq(m2.keys())
                })
    }
}

impl Eq for Animations {}

/// Calls `f` with the ASCII-lowercased form of `s`, using a stack buffer when
/// `s` fits in 256 bytes to avoid heap allocation on hot lookups.
#[inline]
fn with_ascii_lowercase<R>(s: &str, f: impl FnOnce(&str) -> R) -> R {
    if !s.bytes().any(|b| b.is_ascii_uppercase()) {
        return f(s);
    }
    if s.len() <= 256 {
        let mut buf = [0u8; 256];
        for (dst, &src) in buf[..s.len()].iter_mut().zip(s.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        // Replacing ASCII uppercase bytes with ASCII lowercase preserves UTF-8.
        let lower =
            std::str::from_utf8(&buf[..s.len()]).expect("ASCII lowercasing preserves UTF-8");
        f(lower)
    } else {
        let lower = s.to_ascii_lowercase();
        f(&lower)
    }
}

impl Animations {
    /// Reads every animation file (`.bcf` files and members whose skeleton
    /// and appearance counts are 0) of the archives in `GameData/Animation`,
    /// of the base game's person folders on the registry's path
    /// ([`SKIN_FOLDERS`]' `GameData` ones, which no object mount holds) and
    /// of the indexed object directories, and notes every sample file
    /// (`.cfp`) there. A file that does not decode as an animation file is
    /// skipped, as [`crate::People`] skips skeleton files.
    ///
    /// The original's library reads the `.cmx` and `.bcf` files of the
    /// registry's path (0x5835ed, 0x59f844), a file name two of its
    /// folders hold from the first only (0x5c11d6); so a `.bcf` name is
    /// read here only from the first registry folder holding it. Then the
    /// index pass (0x5a0212) reads each `.ndx` file of the index's path
    /// (`GameData/Animation`, then the download folders that hold an
    /// index named after themselves): its skeleton, suit and clip entries
    /// name the `.bcf` file that holds each (0x59fc48), and only names the
    /// registry does not hold yet are added (0x59fd07, 0x59fe4e). Here the
    /// index's `.bcf` files are read whole; the Complete Collection's one
    /// index (`Animation.ndx`) names every `.bcf` file of its archive and
    /// nothing else. The first clip of each name is kept
    /// (`Self::first_on_search_path`); a name is settled when it is
    /// asked for. A directory on neither path still contributes clips the
    /// original would not hold; one whose definition differs from
    /// another's is refused.
    ///
    /// Both paths are lists joined with `;` and split again (0x5842f1,
    /// 0x5844a2 → 0x5c2f41): a download folder whose name holds a `;` is
    /// on neither, and the folders its name splits into are, in its place
    /// (`library_folder_rank`). For an install with such a folder the
    /// avatar paths `sims-people`'s library reads are replayed
    /// (`mount_avatar_paths`), and the files of each piece outside
    /// `Downloads` are read too. A piece that is a folder the paths hold
    /// already adds nothing: its files are read at that folder's rank.
    pub fn load(install: &Install, index: &Index) -> Result<Self> {
        Self::load_with_pool(install, index, &ArchivePool::new())
    }

    /// Like [`Animations::load`], reusing open FAR handles from `pool` and
    /// reading/parsing animation and sample members in parallel while merging
    /// into deterministic `BTreeMap`/`BTreeSet` order.
    pub fn load_with_pool(install: &Install, index: &Index, pool: &ArchivePool) -> Result<Self> {
        enum Item {
            Cfp { skill: String, resource: Resource },
            Bcf { resource: Resource },
        }
        enum Decoded {
            Cfp {
                skill: String,
                location: String,
                bytes: Vec<u8>,
            },
            Bcf {
                location: String,
                clips: Vec<Clip>,
            },
            Skip(Option<String>),
        }
        let mut resources = Vec::new();
        if let Some(directory) = resolve(&install.root, "GameData/Animation")?
            && is_directory(&directory)?
        {
            for path in sorted_entries(&directory)? {
                let is_archive = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("far"));
                if is_archive && is_regular_file(&path)? {
                    for member in all_far_members(&path)? {
                        resources.push(Resource {
                            mount: 0,
                            path: path.clone(),
                            member: Some(member),
                            inline: None,
                        });
                    }
                }
            }
        }
        let mut diagnostics = Vec::new();
        // The base game's person folders: on the registry's path, but not
        // object mounts, so the index does not hold them.
        for (mount, source) in SOURCES.iter().enumerate() {
            let lower = source.to_ascii_lowercase();
            if lower.starts_with("gamedata/") && SKIN_FOLDERS.contains(&lower.as_str()) {
                // The registry reads the folder itself (0x5c1ab3), not the
                // folders under it, which `Assets` ranks off both paths.
                match assets::scan_source(&install.root, mount, source, false) {
                    Ok((found, skipped)) => {
                        resources.extend(
                            found
                                .into_iter()
                                .filter(|r| assets::folder(&install.root, r) == lower),
                        );
                        diagnostics.extend(skipped);
                    }
                    Err(error) => diagnostics.push(error),
                }
            }
        }
        // Only animation, sample and index files matter here.
        let wanted = |resource: &Resource| {
            let name = resource.file_name_cow();
            [".bcf", ".cfp", ".ndx"].iter().any(|kind| {
                name.len() >= kind.len()
                    && name.as_bytes()[name.len() - kind.len()..]
                        .eq_ignore_ascii_case(kind.as_bytes())
            })
        };
        resources.retain(|resource| wanted(resource));
        resources.extend(index.resources.iter().filter(|r| wanted(r)).cloned());
        // A download folder whose name holds a `;` puts the folders it
        // splits into on the paths instead ([`library_folder_rank`]).
        let split = index
            .resources
            .iter()
            .filter(|r| holds_semicolon(r))
            .any(|r| {
                let folder = assets::folder(&install.root, r);
                is_download(&folder) && folder.contains(';')
            });
        let mut paths = None;
        let mut pieces: BTreeMap<String, bool> = BTreeMap::new();
        if split {
            match mount_avatar_paths(install, false, pool) {
                Ok(avatar) => {
                    let mut known: BTreeSet<String> = resources
                        .iter()
                        .map(|r| r.location(&install.root))
                        .collect();
                    let found;
                    (pieces, found) = path_pieces(&install.root, &avatar);
                    for resource in found {
                        if wanted(&resource) && known.insert(resource.location(&install.root)) {
                            resources.push(resource);
                        }
                    }
                    paths = Some(avatar);
                }
                Err(error) => diagnostics.push(format!(
                    "the library's paths split at a `;` cannot be replayed: {error}"
                )),
            }
        }
        let folders: Vec<String> = resources
            .iter()
            .map(|resource| assets::folder(&install.root, resource))
            .collect();
        let indexed: BTreeSet<String> = resources
            .iter()
            .zip(&folders)
            .filter(|(resource, folder)| names_index(folder, &resource.name()))
            .map(|(_, folder)| folder.clone())
            .collect();
        let rank = |folder: &str| library_folder_rank(Search::Skins, folder, &indexed, &pieces);
        // 0x5c11d6: of the files several registry folders list alike, only
        // the first folder's is read.
        // Download folders share a rank here. Of two files that share a
        // name and a rank, the one the registry reads first is read
        // (`registry_read_order`). Of files the registry does not list,
        // the first in the walk `Assets` lists them in (each directory's
        // entries in `sorted_entries` order, depth first) is read, as
        // `Assets` finds it.
        let walk = |resource: &Resource| -> WalkKey {
            let path = resource
                .path
                .strip_prefix(&install.root)
                .unwrap_or(&resource.path);
            path.components()
                .map(|c| {
                    let name = c.as_os_str().as_encoded_bytes();
                    (name.to_ascii_uppercase(), name.to_vec())
                })
                .collect()
        };
        // Each registry `.bcf` with the name and ID 0x5c11d6 lists it under
        // (its listing): a numbered file (`_<id>_name.bcf`) under its name
        // and ID, any other under its own name.
        type Listing = (Vec<u8>, u32);
        let registry: Vec<(usize, Listing, bool)> = resources
            .iter()
            .zip(&folders)
            .enumerate()
            .filter_map(|(at, (resource, folder))| {
                let file = resource.file_name().to_ascii_lowercase();
                let stem = file.strip_suffix(".bcf")?;
                let (name, identity, numbered) = listed_as(stem.as_bytes());
                (rank(folder) <= LAST_REGISTRY).then(|| (at, (name.to_vec(), identity), numbered))
            })
            .collect();
        // The registry's reading order need not agree with the walk, so it
        // is replayed when two files listed alike share a rank.
        let mut ranked = BTreeSet::new();
        let shared_rank = registry
            .iter()
            .any(|(at, listed, _)| !ranked.insert((listed, rank(&folders[*at]))));
        let mut read_order = BTreeMap::new();
        if shared_rank {
            match registry_read_order(install, &mut paths, pool) {
                Ok(order) => read_order = order,
                Err(error) => diagnostics.push(format!(
                    "the registry's reading order cannot be replayed: {error}"
                )),
            }
        }
        // Each file's place (rank, registry order, walk), index and listing.
        type Place = (usize, usize, WalkKey);
        let mut order: Vec<(Place, usize, &Listing, bool)> = registry
            .iter()
            .map(|(at, listed, numbered)| {
                let resource = &resources[*at];
                let read = read_order
                    .get(&resource.location(&install.root))
                    .copied()
                    .unwrap_or(usize::MAX);
                (
                    (rank(&folders[*at]), read, walk(resource)),
                    *at,
                    listed,
                    *numbered,
                )
            })
            .collect();
        order.sort();
        // A folder's `.bcf` files by name, the first read of a name first.
        let mut in_folder: BTreeMap<(&str, String), usize> = BTreeMap::new();
        for &(_, at, _, _) in &order {
            let file = resources[at].file_name().to_ascii_lowercase();
            in_folder.entry((&folders[at], file)).or_insert(at);
        }
        // Only the first of the files listed alike is read (0x5c11d6). A
        // numbered one is opened through 0x5c1f62, from its own folder:
        // its plain twin when that reads, else `_<decimal id>_name.bcf`,
        // else nothing.
        let mut listed = BTreeSet::new();
        let mut read_first = BTreeSet::new();
        // Each plain twin a numbered entry opens, and that entry: the
        // twin is read at the entry's place in the listing too.
        let mut twins = Vec::new();
        for &(_, at, entry, numbered) in &order {
            if !listed.insert(entry) {
                continue;
            }
            let (name, identity) = entry;
            if !numbered {
                read_first.insert(at);
                continue;
            }
            let opened = numbered_stems(name, *identity)
                .into_iter()
                .find_map(|stem| {
                    let file = format!("{}.bcf", String::from_utf8_lossy(&stem));
                    let &candidate = in_folder.get(&(folders[at].as_str(), file))?;
                    (candidate == at || resources[candidate].read().is_ok()).then_some(candidate)
                });
            if let Some(twin) = opened
                && twin != at
            {
                twins.push((
                    resources[twin].location(&install.root),
                    resources[at].location(&install.root),
                ));
            }
            read_first.extend(opened);
        }
        place_twins(&mut read_order, &twins);
        let mut items = Vec::new();
        let mut located = BTreeMap::new();
        for (at, (resource, folder)) in resources.into_iter().zip(folders).enumerate() {
            let rank = rank(&folder);
            let file = resource.file_name().to_ascii_lowercase();
            if rank <= LAST_REGISTRY && file.ends_with(".bcf") && !read_first.contains(&at) {
                continue;
            }
            let name = resource.name().to_ascii_lowercase();
            if name.ends_with(".cfp") || name.ends_with(".bcf") {
                located.insert(resource.location(&install.root), folder);
            }
            if let Some(stem) = name.strip_suffix(".cfp") {
                // An archive member's name can hold a directory, as
                // ExpansionShared.far's "Animations\xskill-....cfp" does;
                // the sample file is known by its own name.
                let file = stem.rsplit(['\\', '/']).next().unwrap_or(stem);
                items.push(Item::Cfp {
                    skill: file.to_owned(),
                    resource,
                });
            } else if name.ends_with(".bcf") {
                items.push(Item::Bcf { resource });
            }
        }
        let decode_item = |item: &Item| -> Decoded {
            match item {
                Item::Cfp { skill, resource } => {
                    let location = resource.location(&install.root);
                    match resource.read_with(pool) {
                        Ok(bytes) => Decoded::Cfp {
                            skill: skill.clone(),
                            location,
                            bytes,
                        },
                        Err(error) => Decoded::Skip(Some(error.to_string())),
                    }
                }
                Item::Bcf { resource } => {
                    let location = resource.location(&install.root);
                    let head = match resource.read_head_with(pool, 8) {
                        Ok(head) => head,
                        Err(error) => return Decoded::Skip(Some(error.to_string())),
                    };
                    if head.len() < 8 {
                        return Decoded::Skip(Some(format!(
                            "{location}: truncated BCF header ({} bytes)",
                            head.len()
                        )));
                    }
                    if head != [0; 8] {
                        return Decoded::Skip(None);
                    }
                    let bytes = match resource.read_with(pool) {
                        Ok(bytes) => bytes,
                        Err(error) => return Decoded::Skip(Some(error.to_string())),
                    };
                    let parsed = match read_bcf_with_stored_indices(&bytes) {
                        Ok(parsed) => parsed,
                        Err(error) => return Decoded::Skip(Some(format!("{location}: {error}"))),
                    };
                    let clips = parsed
                        .into_iter()
                        .map(|(animation, stored)| Clip {
                            skill: animation.skill,
                            duration: animation.duration_ms.to_bits(),
                            distance: animation.distance.to_bits(),
                            moving: animation.moving,
                            frames: animation.motions.first().map_or(0, |m| m.frames),
                            motions: animation.motions.len(),
                            tracks: animation
                                .motions
                                .iter()
                                .flat_map(|m| m.event_lists.iter().map(|list| (&m.bone, list)))
                                .filter(|(_, list)| !list.is_empty())
                                .map(|(bone, list)| Track::build(bone, list))
                                .collect(),
                            channels: animation
                                .motions
                                .iter()
                                .zip(&stored)
                                .map(|(m, stored)| Channel {
                                    bone: m.bone.clone(),
                                    frames: m.frames,
                                    translation: m.translation,
                                    first_translation: stored.translation,
                                    rotation: m.rotation,
                                })
                                .collect(),
                            samples: [animation.translation_count, animation.rotation_count],
                            name: animation.name,
                        })
                        .collect();
                    Decoded::Bcf { location, clips }
                }
            }
        };
        let workers = worker_count(items.len());
        let decoded: Vec<Decoded> = if workers <= 1 {
            items.iter().map(decode_item).collect()
        } else {
            let chunk_size = items.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = items
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().map(decode_item).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(items.len());
                for handle in handles {
                    out.extend(handle.join().expect("animations worker panicked"));
                }
                out
            })
        };
        let mut animations = Self {
            folders: Arc::new(located),
            indexed: Arc::new(indexed),
            pieces: Arc::new(pieces),
            read_order: Arc::new(read_order),
            diagnostics: Arc::new(diagnostics),
            ..Self::default()
        };
        for item in decoded {
            match item {
                Decoded::Cfp {
                    skill,
                    location,
                    bytes,
                } => animations.add_sample_copy(skill, bytes, location),
                Decoded::Bcf { location, clips } => {
                    for clip in clips {
                        animations.index_clip_name(&clip.name);
                        // Of a name one file defines twice, the first
                        // definition read is kept (0x59ed2c).
                        Arc::make_mut(&mut animations.clips)
                            .entry(clip.name.clone())
                            .or_default()
                            .entry(location.clone())
                            .or_insert_with(|| Arc::new(clip));
                    }
                }
                Decoded::Skip(Some(reason)) => {
                    Arc::make_mut(&mut animations.diagnostics).push(reason);
                }
                Decoded::Skip(None) => {}
            }
        }
        animations.rebuild_resolved();
        if animations.read_order.is_empty() && animations.has_registry_tie() {
            match registry_read_order(install, &mut paths, pool) {
                Ok(mut order) => {
                    place_twins(&mut order, &twins);
                    animations.read_order = Arc::new(order);
                    animations.rebuild_resolved();
                }
                Err(error) => Arc::make_mut(&mut animations.diagnostics).push(format!(
                    "the registry's reading order cannot be replayed: {error}"
                )),
            }
        }
        animations.revision = animations.revision.wrapping_add(1);
        Ok(animations)
    }

    /// Whether two definitions of a clip that differ tie on a rank of the
    /// registry's path, so which the library keeps depends on the order it
    /// reads them in.
    fn has_registry_tie(&self) -> bool {
        self.resolved.values().any(|resolved| match resolved {
            ResolvedClip::Conflict { file, other } => {
                let rank = self.library_rank(file);
                rank.is_some_and(|rank| rank <= LAST_REGISTRY) && rank == self.library_rank(other)
            }
            _ => false,
        })
    }

    /// Non-fatal diagnostics recorded while loading animation/sample files.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    fn resolve_definitions(&self, definitions: &BTreeMap<String, Arc<Clip>>) -> ResolvedClip {
        match self.first_on_search_path(definitions) {
            Ok(Some(clip)) => {
                if with_ascii_lowercase(&clip.skill, |lower| self.samples.contains_key(lower)) {
                    ResolvedClip::Ready(Arc::clone(clip))
                } else {
                    ResolvedClip::MissingSamples {
                        skill: clip.skill.clone(),
                    }
                }
            }
            Ok(None) => ResolvedClip::Empty,
            Err((file, other)) => ResolvedClip::Conflict {
                file: file.clone(),
                other: other.clone(),
            },
        }
    }

    fn rebuild_resolved(&mut self) {
        self.resolved = Arc::new(
            self.clips
                .iter()
                .map(|(name, definitions)| (name.clone(), self.resolve_definitions(definitions)))
                .collect(),
        );
    }

    fn refresh_resolved_clip(&mut self, name: &str) {
        if let Some(definitions) = self.clips.get(name) {
            let entry = self.resolve_definitions(definitions);
            Arc::make_mut(&mut self.resolved).insert(name.to_owned(), entry);
        }
    }

    fn index_clip_name(&mut self, name: &str) {
        let lower = name.to_ascii_lowercase();
        let entry = Arc::make_mut(&mut self.by_lower).entry(lower).or_default();
        if let Err(pos) = entry.binary_search_by(|existing| existing.as_str().cmp(name)) {
            entry.insert(pos, name.to_owned());
        }
    }

    /// Monotonic revision bumped whenever clips or samples change.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns memoized walk-stride bit patterns `[first, second]` for
    /// `(skeleton, clip_name)`, resolving the canonical clip from `self` so
    /// arbitrary caller-supplied `Clip` values can never collide in the cache.
    /// Validated against `self.revision` and `skeleton.bones` so mutations
    /// never observe stale entries. Errors are never cached.
    pub fn cached_strides<E>(
        &self,
        skeleton: &Skeleton,
        clip_name: &str,
        on_lookup_err: impl FnOnce(Error) -> E,
        compute: impl FnOnce(&Clip) -> std::result::Result<[u32; 2], E>,
    ) -> std::result::Result<[u32; 2], E> {
        let clip = self.clip(clip_name).map_err(on_lookup_err)?;
        let key = (
            skeleton.file.clone(),
            skeleton.name.clone(),
            skeleton.place,
            clip.name.clone(),
        );
        if let Ok(cache) = self.strides_cache.lock()
            && let Some((rev, bones, bits)) = cache.get(&key)
            && *rev == self.revision
            && *bones == skeleton.bones
        {
            return Ok(*bits);
        }
        let bits = compute(clip)?;
        if let Ok(mut cache) = self.strides_cache.lock() {
            cache.insert(key, (self.revision, skeleton.bones.clone(), bits));
        }
        Ok(bits)
    }

    fn invalidate_caches(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.strides_cache = Arc::new(Mutex::new(BTreeMap::new()));
        self.samples_cache = Arc::new(Mutex::new(BTreeMap::new()));
    }

    /// Adds a clip, defined by `file`, which the library reads after every
    /// file added before it (of two definitions at one rank, the one read
    /// first is kept). For tests.
    pub fn insert(&mut self, file: &str, clip: Clip) {
        let name = clip.name.clone();
        self.index_clip_name(&name);
        let next = self.read_order.values().max().map_or(0, |last| last + 1);
        Arc::make_mut(&mut self.read_order)
            .entry(file.to_owned())
            .or_insert(next);
        Arc::make_mut(&mut self.clips)
            .entry(name.clone())
            .or_default()
            .insert(file.to_owned(), Arc::new(clip));
        self.refresh_resolved_clip(&name);
        self.invalidate_caches();
    }

    /// Notes a sample file, by its name without the extension. For tests.
    pub fn insert_samples(&mut self, skill: &str) {
        Arc::make_mut(&mut self.samples)
            .entry(skill.to_ascii_lowercase())
            .or_default();
        self.rebuild_resolved();
        self.invalidate_caches();
    }

    /// Adds a sample file of `skill` (lowercase) read at `location`. Copies
    /// with the same bytes are one file, held at every location;
    /// [`Animations::samples`] ranks it by the best of them on the clip's
    /// path.
    fn add_sample_copy(&mut self, skill: String, bytes: Vec<u8>, location: String) {
        Arc::make_mut(&mut self.samples)
            .entry(skill)
            .or_default()
            .entry(bytes)
            .or_default()
            .push(location);
    }

    /// Adds a sample file's content, by its name without the extension.
    /// For tests.
    pub fn insert_sample_file(&mut self, skill: &str, bytes: Vec<u8>) {
        Arc::make_mut(&mut self.samples)
            .entry(skill.to_ascii_lowercase())
            .or_default()
            .entry(bytes)
            .or_default();
        self.rebuild_resolved();
        self.invalidate_caches();
    }

    /// The positions and rotations of `clip`, from its sample file.
    ///
    /// Memoizes decoded `Arc<Samples>` per `(skill_lower, clip.samples)`
    /// validated against `self.revision` so repeated clip starts avoid
    /// re-decoding immutable `.cfp` RLE streams. Errors are never cached.
    ///
    /// Of several valid sample files that differ, the one first on the
    /// clip's search path wins (`Self::sample_rank`): 0x5972a2 looks the
    /// skill up on the path the clip was read from (clip +0x58: the
    /// registry's, or the index's for a clip the index pass read, 0x5a24c7)
    /// and takes the first hit (0x5c1c65), as a `cfp` file and then as a
    /// `bin` one. The original looks nowhere else; here a file only the
    /// other path holds is taken after the clip's own path. The sample
    /// files the Complete Collection holds twice with different bytes are
    /// all in registry folders.
    ///
    /// Fails when no sample file has the clip's skill as its name, when
    /// two valid such files differ at the same rank or where one is in a
    /// directory the library does not read, and when no candidate file
    /// decodes cleanly. A corrupt custom
    /// `.cfp` sharing a skill name with a valid sample file is ignored rather
    /// than poisoning the valid clip. Decoded samples are cached by skill,
    /// sample counts and search path (`Animations::clip_path`), so a
    /// registry clip and an index clip of one skill keep their own.
    pub fn samples(&self, clip: &Clip) -> std::result::Result<Arc<Samples>, Error> {
        let rev = self.revision;
        // A registry clip and an index clip of one skill can take different
        // sample files, so the path is part of the key.
        let path = self.clip_path(clip);
        let key = (clip.samples, path);
        let cached = with_ascii_lowercase(&clip.skill, |lower| {
            self.samples_cache.lock().ok().and_then(|cache| {
                cache.get(lower).and_then(|entries| {
                    entries
                        .iter()
                        .find(|(entry_key, entry_rev, _)| *entry_key == key && *entry_rev == rev)
                        .map(|(_, _, samples)| Arc::clone(samples))
                })
            })
        });
        if let Some(samples) = cached {
            return Ok(samples);
        }
        let unsupported = |message: String| Err(Error::Unsupported(message));
        let Some(candidates) = with_ascii_lowercase(&clip.skill, |lower| self.samples.get(lower))
            .filter(|map| !map.is_empty())
        else {
            return unsupported(format!(
                "there is not exactly one sample file for the skill {:?}",
                clip.skill
            ));
        };
        // 0x5972a2 reads the first sample file on the clip's path: of
        // several that differ, the one in the directory read first
        // ([`Self::sample_rank`]). Only the best decoded file so far is
        // kept, as one can be large.
        let mut best: Option<(Samples, &str, Option<usize>)> = None;
        let mut valid_locations: Vec<&str> = Vec::new();
        // Two at the best rank so far, or any file off the checked path.
        let (mut tied, mut off_path) = (false, false);
        let mut first_error: Option<(&str, sims_formats::Error)> = None;
        for (bytes, locations) in candidates {
            let ranked = locations
                .iter()
                .filter_map(|location| Some((self.sample_rank(location, path)?, location)))
                .min();
            let location = ranked
                .map(|(_, location)| location)
                .or(locations.first())
                .map_or("", String::as_str);
            let rank = ranked.map(|(rank, _)| rank);
            let decoded = match read_cfp(bytes, clip.samples[0], clip.samples[1]) {
                Ok(decoded) => decoded,
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some((location, error));
                    }
                    continue;
                }
            };
            if valid_locations.len() < 2 {
                valid_locations.push(location);
            }
            off_path |= rank.is_none();
            match &best {
                None => best = Some((decoded, location, rank)),
                Some((_, _, held)) => match (rank, *held) {
                    (Some(rank), Some(held)) if rank < held => {
                        best = Some((decoded, location, Some(rank)));
                        tied = false;
                    }
                    (Some(rank), Some(held)) if rank == held => tied = true,
                    _ => {}
                },
            }
        }
        if tied || (off_path && valid_locations.len() > 1) {
            let detail = match valid_locations[..] {
                [first, second] if !(first.is_empty() && second.is_empty()) => {
                    format!(" ({first} vs {second})")
                }
                _ => String::new(),
            };
            return unsupported(format!(
                "there is not exactly one sample file for the skill {:?}{detail}",
                clip.skill
            ));
        }
        let Some((decoded, _, _)) = best else {
            let (location, error) = first_error.expect("candidates is non-empty");
            let loc = if location.is_empty() {
                String::new()
            } else {
                format!(" ({location})")
            };
            return unsupported(format!(
                "the sample file of the skill {:?}{loc} does not decode: {error}",
                clip.skill
            ));
        };
        let arc = Arc::new(decoded);
        if let Ok(mut cache) = self.samples_cache.lock() {
            let entries = cache.entry(clip.skill.to_ascii_lowercase()).or_default();
            if let Some(slot) = entries
                .iter_mut()
                .find(|(entry_key, _, _)| *entry_key == key)
            {
                slot.1 = rev;
                slot.2 = Arc::clone(&arc);
            } else {
                entries.push((key, rev, Arc::clone(&arc)));
            }
        }
        Ok(arc)
    }

    /// Whether no clip is known.
    pub fn is_empty(&self) -> bool {
        self.clips.is_empty()
    }

    /// Names of all loaded clips, in sorted order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.clips.keys().map(String::as_str)
    }

    /// The definition the original's library keeps of a clip several
    /// files define (None for no definition), or two files it cannot
    /// choose between.
    ///
    /// The library keeps the first definition it reads: a clip read under
    /// a name it already holds is destroyed (0x59ed2c), unless the entry
    /// there is a placeholder with no clip yet (entry byte +0x2c clear,
    /// tested at 0x59ed15, and from 0x59f511 on the second reader's path):
    /// the clip then fills it (0x5a2549), which sets that byte (0x5a2574). (The
    /// skeleton table does the same at 0x59e8c0..0x59e8da, through
    /// 0x5a2207.) It reads the directories in the order
    /// [`Self::library_rank`] gives, so of two directories that define
    /// a clip differently, the one read first wins. A recording agrees:
    /// a community lot of Scenario 1 plays a clip that packs 4 and 7 both
    /// define, and an object there holds, in a local, an event only pack
    /// 7's definition has.
    ///
    /// Of two that differ at one rank (in one directory, or in two
    /// `Downloads` folders), the one read first is kept too, by the
    /// registry pass's order (`read_order`): its path's folders in order,
    /// then each folder's file map. A tied file that order does not list
    /// (in a download folder with no object, which is on neither path) is
    /// not read. Definitions that differ where one is in a directory the
    /// library does not read, or that tie where that order lists none of
    /// them (on the index's path, whose `.ndx` entries are not replayed
    /// here), are still refused.
    fn first_on_search_path<'a>(
        &self,
        definitions: &'a BTreeMap<String, Arc<Clip>>,
    ) -> std::result::Result<Option<&'a Arc<Clip>>, (&'a String, &'a String)> {
        let Some(first) = definitions.iter().next() else {
            return Ok(None);
        };
        let Some(other) = definitions.iter().find(|(_, clip)| *clip != first.1) else {
            return Ok(Some(first.1));
        };
        let ranked: Option<Vec<_>> = definitions
            .iter()
            .map(|entry| self.library_rank(entry.0).map(|rank| (rank, entry)))
            .collect();
        let Some(ranked) = ranked else {
            return Err((first.0, other.0));
        };
        let best = ranked.iter().map(|(rank, _)| *rank).min().unwrap_or(0);
        let tied: Vec<_> = ranked
            .iter()
            .filter(|(rank, _)| *rank == best)
            .map(|(_, e)| *e)
            .collect();
        let Some(&winner) = tied.first() else {
            return Err((first.0, other.0));
        };
        let Some(rival) = tied.iter().find(|(_, clip)| *clip != winner.1) else {
            return Ok(Some(winner.1));
        };
        // 0x59ed2c destroys a clip read under a name the library holds.
        // A file the registry pass does not list is not read by it.
        let read = tied
            .iter()
            .filter_map(|entry| self.read_order.get(entry.0).map(|&at| (at, entry)))
            .min_by_key(|(at, _)| *at);
        match read {
            Some((_, entry)) => Ok(Some(entry.1)),
            None => Err((winner.0, rival.0)),
        }
    }

    /// The folder a location is in, as [`crate::Assets::folder`] names it.
    /// A location [`Animations::load`] read has the folder its file was
    /// found in, so a real directory named like an archive (`x.far/`) is a
    /// directory. Any other location (one [`Animations::insert`] adds) is
    /// taken apart by its spelling: a part ending `.far` is an archive,
    /// read as part of the directory it is in, so a member's directory is
    /// the archive's directory followed by the directory in the member's
    /// name: "ExpansionPack7.far" in "ExpansionPack7" holds
    /// "Animations\…", which is "ExpansionPack7/Animations".
    fn folder_of<'a>(&'a self, location: &str) -> Cow<'a, str> {
        if let Some(folder) = self.folders.get(location) {
            return Cow::Borrowed(folder);
        }
        let mut parts: Vec<&str> = location.split(['/', '\\']).collect();
        parts.pop();
        Cow::Owned(
            parts
                .into_iter()
                .filter(|part| {
                    !part.is_empty()
                        && !part
                            .rsplit_once('.')
                            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("far"))
                })
                .collect::<Vec<_>>()
                .join("/")
                .to_ascii_lowercase(),
        )
    }

    /// Where a file's directory stands in the order the library reads
    /// clips ([`Search::Skins`]'s rank of the directory, knowing which
    /// download folders hold an index), or None for a directory the
    /// library does not read.
    ///
    /// The registry reads the files of its path first (0x5835ed: the base
    /// game's skin folders, the expansions in the order 0x583800 adds
    /// them, then the `Downloads` folders without an index), and the
    /// index pass after it (0x5a0212: `GameData/Animation`, then the
    /// `Downloads` folders with an index, 0x5843cb..0x584468) only adds
    /// clips not yet held (0x59fd07, 0x59fe4e). So `Downloads` without an
    /// index comes after every expansion, then `GameData/Animation`, then
    /// `Downloads` with an index.
    fn library_rank(&self, location: &str) -> Option<usize> {
        let folder = self.folder_of(location);
        let rank = library_folder_rank(Search::Skins, &folder, &self.indexed, &self.pieces);
        (rank <= LAST_READ).then_some(rank)
    }

    /// Where a sample file at `location` stands on `path`, the search path
    /// of the clip it is looked up for ([`Self::clip_path`]), or None for
    /// a directory the library does not read. The folders of the other
    /// path come after the clip's own.
    fn sample_rank(&self, location: &str, path: Search) -> Option<usize> {
        let folder = self.folder_of(location);
        let rank = |path| library_folder_rank(path, &folder, &self.indexed, &self.pieces);
        (rank(Search::Skins) <= LAST_READ).then(|| rank(path))
    }

    /// The search path `clip` was read from, on which its samples are
    /// looked up: the index's when the first location that defines it so
    /// ([`Self::library_rank`]) is on the index's path, the registry's
    /// otherwise (and for a clip no file defines).
    fn clip_path(&self, clip: &Clip) -> Search {
        let first = self.clips.get(&clip.name).and_then(|definitions| {
            definitions
                .iter()
                .filter(|(_, defined)| ***defined == *clip)
                .filter_map(|(location, _)| self.library_rank(location))
                .min()
        });
        match first {
            Some(rank) if rank > LAST_REGISTRY => Search::Index,
            _ => Search::Skins,
        }
    }

    /// The clip named `name`, or why it cannot be told.
    ///
    /// A name no file spells exactly is looked up without regard to ASCII
    /// case. In the trace of the original's ticks, a script asks in tick
    /// 3 for "a2o-idle-neutral-trans-stand-Rstand" (as the global file's
    /// table spells it), the only file defines
    /// "a2o-idle-neutral-trans-stand-rstand", and the original loads that
    /// clip's samples during the tick and plays a clip of its duration
    /// and frame count. Where its code ignores the case is not found: the
    /// library's own table compares names byte for byte (0x5a27f2), its
    /// lookup asks that table as it is (0x5a03e4), and of its readers only
    /// the text catalog's lowercases a clip name (`_strlwr` at 0x596c4e and
    /// 0x596e12; the binary reader at 0x596f4d keeps the case). So
    /// this rule is taken from what the original did, and a name that
    /// matches two names that differ only in case is refused.
    ///
    /// Of two files that define the name differently, the one the
    /// library reads first is kept (`Self::first_on_search_path`).
    ///
    /// Also fails when no file defines the name; when two files define it
    /// differently and the reading order between them is not known; and
    /// when the clip's sample file is missing.
    pub fn clip(&self, name: &str) -> std::result::Result<&Clip, Error> {
        let unsupported = |message: String| Err(Error::Unsupported(message));
        let resolved = match self.resolved.get(name) {
            Some(entry) => entry,
            None => match with_ascii_lowercase(name, |lower| self.by_lower.get(lower)) {
                Some(keys) => match keys.as_slice() {
                    [only] => match self.resolved.get(only) {
                        Some(entry) => entry,
                        None => {
                            return unsupported(format!(
                                "no animation file defines the clip {name:?}"
                            ));
                        }
                    },
                    [first, second, ..] => {
                        return unsupported(format!(
                            "no animation file defines the clip {name:?}, but files define \
                             {first:?} and {second:?}, which differ from it only in case; \
                             which one the original would play is not known"
                        ));
                    }
                    [] => {
                        return unsupported(format!("no animation file defines the clip {name:?}"));
                    }
                },
                None => {
                    return unsupported(format!("no animation file defines the clip {name:?}"));
                }
            },
        };
        match resolved {
            ResolvedClip::Ready(clip) => Ok(clip),
            ResolvedClip::Empty => {
                unsupported(format!("no animation file defines the clip {name:?}"))
            }
            ResolvedClip::Conflict { file, other } => unsupported(format!(
                "the clip {name:?} is defined differently by {file} and by {other}; choosing \
                 between them needs the original's animation library, which is not ported"
            )),
            ResolvedClip::MissingSamples { skill } => unsupported(format!(
                "the samples of the clip {name:?} ({skill}.cfp) are missing"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Animations, Channel, Clip, Error};

    #[test]
    fn a_twin_takes_the_listing_place_of_the_entry_opening_it() {
        // `_1__2_step` (listed first) opens `_2_step`; `_2_step` (listed
        // third) opens `step`. `step` is read at the third place, after
        // `winner`, not at the first place `_2_step` was read at.
        let mut order: std::collections::BTreeMap<String, usize> = [
            ("_1__2_step", 0),
            ("winner", 1),
            ("_2_step", 2),
            ("step", 3),
        ]
        .into_iter()
        .map(|(file, at)| (file.to_owned(), at))
        .collect();
        let twins = [
            ("_2_step".to_owned(), "_1__2_step".to_owned()),
            ("step".to_owned(), "_2_step".to_owned()),
        ];
        super::place_twins(&mut order, &twins);
        assert_eq!(order["_2_step"], 0);
        assert_eq!(order["step"], 2);
        assert!(order["winner"] < order["step"]);
    }

    #[test]
    fn a_file_whose_own_entry_opens_another_is_read_only_where_it_is_opened() {
        // `_1_step` (listed first) opens `step`; `_5__1_step` (listed
        // fourth) opens `_1_step`. `step` is read first, and `_1_step` only
        // at the fourth place, after `rival`: its own entry never read it.
        let mut order: std::collections::BTreeMap<String, usize> =
            [("_1_step", 0), ("step", 1), ("rival", 2), ("_5__1_step", 3)]
                .into_iter()
                .map(|(file, at)| (file.to_owned(), at))
                .collect();
        let twins = [
            ("step".to_owned(), "_1_step".to_owned()),
            ("_1_step".to_owned(), "_5__1_step".to_owned()),
        ];
        super::place_twins(&mut order, &twins);
        assert_eq!(order["step"], 0);
        assert_eq!(order["_1_step"], 3);
        assert!(order["rival"] < order["_1_step"]);
    }
    use crate::people::{Bone, Skeleton};
    use std::sync::Arc;

    #[test]
    fn a_clip_binds_where_a_motion_names_a_bone_exactly() {
        let bone = |name: &str| Bone {
            name: name.into(),
            parent: None,
            translation: [0; 3],
            rotation: [0; 4],
            blends: false,
        };
        let skeleton = Skeleton {
            name: "test".into(),
            file: "test.cmx.bcf".into(),
            place: 0,
            scales: Vec::new(),
            bones: vec![bone("ROOT"), bone("HEAD")],
        };
        assert_eq!(skeleton.bone("HEAD"), Some(1));
        // Bone names are compared byte for byte (0x431726).
        assert_eq!(skeleton.bone("head"), None);
        let channel = |bone: &str| Channel {
            bone: bone.into(),
            frames: 1,
            translation: None,
            first_translation: 0,
            rotation: Some(0),
        };
        let with = |bones: &[&str]| Clip {
            motions: bones.len(),
            channels: bones.iter().map(|bone| channel(bone)).collect(),
            ..clip(1)
        };
        // No motions, nothing to bind.
        assert!(!clip(1).binds(&skeleton));
        // Every motion names a bone the skeleton lacks, in another case or
        // not at all, so no layer binds (0x597b41..0x597bb4).
        assert!(!with(&["head", "TAIL"]).binds(&skeleton));
        // One motion with a bone of the skeleton is enough.
        assert!(with(&["TAIL", "HEAD"]).binds(&skeleton));
    }

    #[test]
    fn a_clone_shares_the_clips_and_samples_until_one_side_changes_them() {
        let original = library(&[("a.bcf", 10)]);
        let mut clone = original.clone();
        assert!(Arc::ptr_eq(&clone.clips, &original.clips));
        assert!(Arc::ptr_eq(&clone.resolved, &original.resolved));
        assert!(Arc::ptr_eq(&clone.by_lower, &original.by_lower));
        assert!(Arc::ptr_eq(&clone.samples, &original.samples));
        assert_eq!(clone, original);
        // Changing the clone copies what it changes and leaves the original.
        clone.insert("b.bcf", clip(20));
        clone.insert_sample_file("xskill-other", vec![1, 2, 3]);
        assert!(!Arc::ptr_eq(&clone.clips, &original.clips));
        assert!(!Arc::ptr_eq(&clone.samples, &original.samples));
        assert_ne!(clone, original);
        assert_eq!(original.clips["a2o-clip"].len(), 1);
        assert_eq!(clone.clips["a2o-clip"].len(), 2);
        assert!(!original.samples.contains_key("xskill-other"));
        assert_eq!(original.clip("a2o-clip").unwrap().duration, 10);
    }

    fn clip(duration: u32) -> Clip {
        Clip {
            name: "a2o-clip".into(),
            skill: "xskill-a2o-clip".into(),
            duration,
            distance: 0,
            moving: false,
            frames: 4,
            motions: 0,
            tracks: Vec::new(),
            channels: Vec::new(),
            samples: [0, 0],
        }
    }

    fn library(files: &[(&str, u32)]) -> Animations {
        let mut animations = Animations::default();
        animations.insert_samples("xskill-a2o-clip");
        for &(file, duration) in files {
            animations.insert(file, clip(duration));
        }
        animations
    }

    fn duration(animations: &Animations) -> Result<u32, String> {
        match animations.clip("a2o-clip") {
            Ok(clip) => Ok(clip.duration),
            Err(Error::Unsupported(message)) => Err(message),
            Err(other) => Err(other.to_string()),
        }
    }

    #[test]
    fn the_pack_earlier_on_the_search_path_wins() {
        let pack4 = "ExpansionPack4/ExpansionPack4.far/Animations\\a2o-clip.cmx.bcf";
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(pack4, 1), (pack7, 7)])), Ok(7));
        assert_eq!(duration(&library(&[(pack7, 7), (pack4, 1)])), Ok(7));
        let shared = "ExpansionShared/ExpansionShared.far/Animations\\a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(pack7, 7), (shared, 9)])), Ok(9));
        let deluxe = "Deluxe/Deluxe.far/Animations\\a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(deluxe, 3), (pack4, 1)])), Ok(3));
        let first = "expansionpack/ExpansionPack.far/ExpansionPackAssets\\a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(first, 2), (pack4, 1)])), Ok(1));
        // A pack's directories in its own order: Skins, Animations,
        // Accessories.
        let skins7 = "ExpansionPack7/ExpansionPack7.far/Skins\\a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(pack7, 7), (skins7, 5)])), Ok(5));
    }

    #[test]
    fn the_registry_path_wins_over_downloads_and_the_animation_index() {
        // 0x5835ed reads the registry's path, downloads without an index
        // last; 0x5a0212's index pass then adds only clips not held.
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        let base = "GameData/Animation/animation.far/a2o-clip.cmx.bcf";
        let download = "Downloads/Mine/a2o-clip.cmx.bcf";
        let skins = "GameData/Skins/a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(base, 1), (pack7, 7)])), Ok(7));
        assert_eq!(duration(&library(&[(download, 2), (pack7, 7)])), Ok(7));
        assert_eq!(duration(&library(&[(base, 1), (download, 2)])), Ok(2));
        assert_eq!(duration(&library(&[(pack7, 7), (skins, 4)])), Ok(4));
        // Two download folders share a rank: the one read first wins
        // (0x59ed2c), here the one added first.
        let other = "Downloads/Other/a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(download, 2), (other, 3)])), Ok(2));
        assert_eq!(duration(&library(&[(other, 3), (download, 2)])), Ok(3));
    }

    #[test]
    fn differing_definitions_off_the_checked_path_are_refused() {
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        let base = "GameData/Animation/animation.far/a2o-clip.cmx.bcf";
        // The same definition in both is no choice to make.
        assert_eq!(duration(&library(&[(base, 7), (pack7, 7)])), Ok(7));
        // A directory of the pack that is not on the path is not ranked
        // with the pack: an archive at the pack's top, an object folder.
        for off_path in [
            "ExpansionPack7/Other.far/a2o-clip.cmx.bcf",
            "ExpansionPack7/Objects/a2o-clip.cmx.bcf",
            "ExpansionPack7/ExpansionPack7.far/Objects\\a2o-clip.cmx.bcf",
        ] {
            let pack4 = "ExpansionPack4/ExpansionPack4.far/Animations\\a2o-clip.cmx.bcf";
            let refused = duration(&library(&[(off_path, 1), (pack4, 4)])).unwrap_err();
            assert!(
                refused.contains("defined differently"),
                "{off_path}: {refused}"
            );
        }
        // Of two files of one directory that differ, the one read first
        // wins; with no reading order known, they are refused.
        let twin = "ExpansionPack7/Animations/a2o-clip.cmx.bcf";
        assert_eq!(duration(&library(&[(twin, 1), (pack7, 7)])), Ok(1));
        let mut unordered = library(&[(twin, 1), (pack7, 7)]);
        unordered.read_order = Arc::default();
        unordered.rebuild_resolved();
        let refused = duration(&unordered).unwrap_err();
        assert!(refused.contains("defined differently"), "{refused}");
    }

    #[test]
    fn pre_resolved_clip_preserves_missing_samples_and_case_collision_errors() {
        let mut animations = Animations::default();
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        animations.insert(pack7, clip(7));

        // Missing samples error keeps requested clip name and skill filename.
        let err = animations.clip("A2O-CLIP").unwrap_err().to_string();
        assert!(
            err.contains("the samples of the clip \"A2O-CLIP\" (xskill-a2o-clip.cfp) are missing"),
            "{err}"
        );

        // Adding samples promotes the pre-resolved entry to Ready.
        animations.insert_samples("XSKILL-A2O-CLIP");
        assert_eq!(animations.clip("A2O-CLIP").unwrap().duration, 7);

        // Case collision between two distinct clip spellings is still refused for a third casing.
        let mut upper = clip(9);
        upper.name = "A2o-Clip".into();
        animations.insert(pack7, upper);
        assert_eq!(animations.clip("a2o-clip").unwrap().duration, 7);
        assert_eq!(animations.clip("A2o-Clip").unwrap().duration, 9);
        let err = animations.clip("A2O-CLIP").unwrap_err().to_string();
        assert!(err.contains("differ from it only in case"), "{err}");
    }

    #[test]
    fn decoded_cfp_samples_are_memoized_and_invalidated_on_mutation() {
        // 1 translation sample (3 channels of 1 literal float: 0xFF + 4-byte LE f32),
        // 0 rotation samples.
        let mut cfp = Vec::new();
        for val in [1.25f32, -2.5f32, 3.75f32] {
            cfp.push(255u8);
            cfp.extend_from_slice(&val.to_le_bytes());
        }
        let mut c = clip(10);
        c.samples = [1, 0];

        let mut animations = Animations::default();
        animations.insert_sample_file("xskill-a2o-clip", cfp);

        let first = animations.samples(&c).unwrap();
        let second = animations.samples(&c).unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&first, &second),
            "repeated samples() calls must reuse memoized Arc<Samples>"
        );
        assert_eq!(first.translations, vec![[1.25, -2.5, 3.75]]);
        assert!(first.rotations.is_empty());

        // A corrupt same-name custom CFP must not disable the valid candidate.
        animations.insert_sample_file("xskill-a2o-clip", vec![0u8]);
        let recovered = animations.samples(&c).unwrap();
        assert_eq!(recovered.translations, vec![[1.25, -2.5, 3.75]]);

        // Adding a second *valid* conflicting sample blob bumps revision and
        // must invalidate the cached entry rather than returning stale samples.
        animations.insert_sample_file("xskill-a2o-clip", vec![0u8, 0, 0]);
        assert!(animations.samples(&c).is_err());
    }

    #[test]
    fn differing_sample_files_are_read_from_the_first_on_the_path() {
        let literal = |values: [f32; 3]| {
            let mut cfp = Vec::new();
            for value in values {
                cfp.push(255u8);
                cfp.extend_from_slice(&value.to_le_bytes());
            }
            cfp
        };
        let mut c = clip(10);
        c.samples = [1, 0];
        let with = |files: &[(&str, [f32; 3])]| {
            let mut animations = Animations::default();
            let skill = Arc::make_mut(&mut animations.samples)
                .entry("xskill-a2o-clip".into())
                .or_default();
            for &(location, values) in files {
                skill.insert(literal(values), vec![location.into()]);
            }
            animations.samples(&c).map(|s| s.translations[0])
        };
        let shared = "ExpansionShared/ExpansionShared.far/Skins\\xskill-a2o-clip.cfp";
        let pack3 = "ExpansionPack3/ExpansionPack3.far/Skins\\xskill-a2o-clip.cfp";
        let base = "GameData/Animation/animation.far/xskill-a2o-clip.cfp";
        // 0x5972a2 -> 0x5c1c65: the first hit on the clip's path.
        assert_eq!(
            with(&[(pack3, [3.0; 3]), (shared, [1.0; 3])]).unwrap(),
            [1.0; 3]
        );
        assert_eq!(
            with(&[(base, [5.0; 3]), (pack3, [3.0; 3])]).unwrap(),
            [3.0; 3]
        );
        // Off the path, or tied, they are still refused.
        assert!(with(&[("Other/x.cfp", [5.0; 3]), (pack3, [3.0; 3])]).is_err());
        let twin = "ExpansionPack3/Skins/xskill-a2o-clip.cfp";
        assert!(with(&[(twin, [5.0; 3]), (pack3, [3.0; 3])]).is_err());
    }

    #[test]
    fn identical_sample_files_keep_the_location_read_first() {
        let literal = |value: f32| {
            let mut cfp = Vec::new();
            for _ in 0..3 {
                cfp.push(255u8);
                cfp.extend_from_slice(&value.to_le_bytes());
            }
            cfp
        };
        let mut c = clip(10);
        c.samples = [1, 0];
        let shared = "ExpansionShared/ExpansionShared.far/Skins\\xskill-a2o-clip.cfp";
        let pack3 = "ExpansionPack3/ExpansionPack3.far/Skins\\xskill-a2o-clip.cfp";
        let base = "GameData/Animation/animation.far/xskill-a2o-clip.cfp";
        let mut animations = Animations::default();
        // The same bytes last and first on the path, other bytes between:
        // the copy read first wins over the one between.
        for (location, value) in [(base, 1.0), (pack3, 3.0), (shared, 1.0)] {
            animations.add_sample_copy("xskill-a2o-clip".into(), literal(value), location.into());
        }
        assert_eq!(animations.samples(&c).unwrap().translations[0], [1.0; 3]);
        // Read the other way round, the same.
        let mut animations = Animations::default();
        for (location, value) in [(shared, 1.0), (pack3, 3.0), (base, 1.0)] {
            animations.add_sample_copy("xskill-a2o-clip".into(), literal(value), location.into());
        }
        assert_eq!(animations.samples(&c).unwrap().translations[0], [1.0; 3]);
        // An off-path copy among several is refused even after a better one.
        let mut animations = Animations::default();
        for (location, value) in [("Other/x.cfp", 5.0), (pack3, 3.0), (shared, 1.0)] {
            animations.add_sample_copy("xskill-a2o-clip".into(), literal(value), location.into());
        }
        assert!(animations.samples(&c).is_err());
    }

    #[test]
    fn equality_ignores_sample_source_locations() {
        let mut a = library(&[("a.bcf", 10)]);
        let mut b = library(&[("a.bcf", 10)]);
        Arc::make_mut(&mut a.samples)
            .entry("xskill-a2o-clip".into())
            .or_default()
            .insert(vec![1, 2, 3], vec!["Downloads/one.cfp".into()]);
        Arc::make_mut(&mut b.samples)
            .entry("xskill-a2o-clip".into())
            .or_default()
            .insert(vec![1, 2, 3], vec!["GameData/Animation/two.cfp".into()]);
        assert_eq!(a, b);
    }

    #[test]
    fn only_the_first_root_motions_frame_count_tells_two_clips_apart() {
        let channel = |bone: &str, frames| Channel {
            bone: bone.into(),
            frames,
            translation: Some(0),
            first_translation: 0,
            rotation: Some(0),
        };
        let with = |channels: Vec<Channel>| Clip {
            motions: channels.len(),
            channels,
            ..clip(1)
        };
        let roots = |first, second| {
            with(vec![
                channel("PELVIS", 9),
                channel("ROOT", first),
                channel("root", 9),
                channel("ROOT", second),
            ])
        };
        assert_eq!(roots(4, 6), roots(4, 6));
        assert_ne!(roots(4, 6), roots(5, 6));
        // Another motion's count is not read: not the pelvis's, not a
        // lower-case root's, not a second root's.
        let mut other = roots(4, 7);
        other.channels[0].frames = 3;
        other.channels[2].frames = 3;
        assert_eq!(roots(4, 6), other);
        // The rest of a motion still counts.
        let mut moved = roots(4, 6);
        moved.channels[0].translation = None;
        assert_ne!(roots(4, 6), moved);
        // The first root's stored first index is read even where it has no
        // positions (0x596b60); another motion's is not.
        let mut stored = roots(4, 6);
        stored.channels[1].translation = None;
        let mut elsewhere = stored.clone();
        stored.channels[1].first_translation = 5;
        assert_ne!(elsewhere, stored);
        elsewhere.channels[3].first_translation = 5;
        elsewhere.channels[0].first_translation = 5;
        let mut same = roots(4, 6);
        same.channels[1].translation = None;
        assert_eq!(same, elsewhere);
        // So two definitions with no reading order are one clip when only
        // the second root's count differs, and are refused when the first's
        // does.
        let twin = "ExpansionPack7/Animations/a2o-clip.cmx.bcf";
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        let unordered = |a: Clip, b: Clip| {
            let mut animations = Animations::default();
            animations.insert_samples("xskill-a2o-clip");
            animations.insert(twin, a);
            animations.insert(pack7, b);
            animations.read_order = Arc::default();
            animations.rebuild_resolved();
            duration(&animations)
        };
        assert_eq!(unordered(roots(4, 6), roots(4, 7)), Ok(1));
        let refused = unordered(roots(4, 6), roots(5, 6)).unwrap_err();
        assert!(refused.contains("defined differently"), "{refused}");
    }
}
