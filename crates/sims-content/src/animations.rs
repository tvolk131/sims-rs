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

use crate::index::{all_far_members, sorted_entries};
use crate::install::{is_directory, is_regular_file, resolve};
use crate::people::{Bone, Skeleton};
use crate::pool::{ArchivePool, worker_count};
use crate::{Error, Index, Install, Resource, Result};
use sims_formats::animation::{Samples, read_bcf, read_cfp};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// What the animator reads of one clip.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Where one motion's samples are in its clip's sample file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The bone the motion moves.
    pub bone: String,
    /// The index of the motion's first position, if it has positions.
    pub translation: Option<u32>,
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
    /// (legacy/crates/sims-sim/src/pose/events.rs) do the same.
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
type DecodedSamplesEntry = ([u32; 2], u64, Arc<Samples>);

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
    /// distinct content a file of that name has, mapped to the first source
    /// location that supplied it for diagnostics.
    samples: Arc<BTreeMap<String, BTreeMap<Vec<u8>, String>>>,
    /// Monotonic revision bumped on every mutation so memoized stride entries
    /// stay sound even if tests mutate `Animations` in place.
    revision: u64,
    /// Memoized walk strides (`[first_bits, second_bits]`) per
    /// `(skeleton.file, skeleton.name, skeleton.place, clip.name)`, validated
    /// against `revision` and `skeleton.bones`.
    strides_cache: Arc<Mutex<BTreeMap<StridesKey, StridesEntry>>>,
    /// Memoized decoded `.cfp` sample curves keyed by lowercased skill name
    /// and `(translation_count, rotation_count)`, validated against `revision`.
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

/// The expansion directories of the animation library's search path, in
/// the order 0x583800 adds them after the base game's (path IDs 0x45,
/// 0x46, 0x48, 0x49, 0x52, 0x44, 0x5d, 0x5f, 0x5c, 0x3f, 0x41, 0x3e,
/// 0x39, 0x3b, 0x38, 0x33, 0x35, 0x32, 0x2d, 0x2f, 0x2c, 0x27, 0x29,
/// 0x26, 0x21, 0x23, 0x20, 0x1b and 0x1d, named by 0x415336).
const SEARCH_PATH: [&str; 29] = [
    "ExpansionShared/Skins",
    "ExpansionShared/SkinsBuy",
    "ExpansionShared/Animations",
    "ExpansionShared/Skeletons",
    "TemplateNPCs",
    "ExpansionShared/Accessories",
    "ExpansionPack7/Skins",
    "ExpansionPack7/Animations",
    "ExpansionPack7/Accessories",
    "ExpansionPack6/Skins",
    "ExpansionPack6/Animations",
    "ExpansionPack6/Accessories",
    "ExpansionPack5/Skins",
    "ExpansionPack5/Animations",
    "ExpansionPack5/Accessories",
    "Deluxe/Skins",
    "Deluxe/Animations",
    "Deluxe/Accessories",
    "ExpansionPack4/Skins",
    "ExpansionPack4/Animations",
    "ExpansionPack4/Accessories",
    "ExpansionPack3/Skins",
    "ExpansionPack3/Animations",
    "ExpansionPack3/Accessories",
    "ExpansionPack2/Skins",
    "ExpansionPack2/Animations",
    "ExpansionPack2/Accessories",
    "ExpansionPack",
    "ExpansionPack/ExpansionPackAssets",
];

impl Animations {
    /// Reads every animation file (`.bcf` members whose skeleton and
    /// appearance counts are 0) of the archives in `GameData/Animation`
    /// and of the indexed object directories, and notes every sample file
    /// (`.cfp`) there. A file that does not decode as an animation file is
    /// skipped, as [`crate::People`] skips skeleton files.
    ///
    /// That these are the files the original's library holds, and that it
    /// holds every clip in them, is **unverified**; the library's loader is
    /// not ported.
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
        resources.extend(index.resources.iter().cloned());
        let mut items = Vec::new();
        for resource in resources {
            let name = resource.name().to_ascii_lowercase();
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
                    let parsed = match read_bcf(&bytes) {
                        Ok(parsed) => parsed,
                        Err(error) => return Decoded::Skip(Some(format!("{location}: {error}"))),
                    };
                    let clips = parsed
                        .into_iter()
                        .map(|animation| Clip {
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
                                .map(|m| Channel {
                                    bone: m.bone.clone(),
                                    translation: m.translation,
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
        let mut animations = Self::default();
        for item in decoded {
            match item {
                Decoded::Cfp {
                    skill,
                    location,
                    bytes,
                } => {
                    Arc::make_mut(&mut animations.samples)
                        .entry(skill)
                        .or_default()
                        .entry(bytes)
                        .or_insert(location);
                }
                Decoded::Bcf { location, clips } => {
                    for clip in clips {
                        animations.index_clip_name(&clip.name);
                        Arc::make_mut(&mut animations.clips)
                            .entry(clip.name.clone())
                            .or_default()
                            .insert(location.clone(), Arc::new(clip));
                    }
                }
                Decoded::Skip(Some(reason)) => {
                    Arc::make_mut(&mut animations.diagnostics).push(reason);
                }
                Decoded::Skip(None) => {}
            }
        }
        animations.rebuild_resolved();
        animations.revision = animations.revision.wrapping_add(1);
        Ok(animations)
    }

    /// Non-fatal diagnostics recorded while loading animation/sample files.
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    fn resolve_definitions(&self, definitions: &BTreeMap<String, Arc<Clip>>) -> ResolvedClip {
        match Self::first_on_search_path(definitions) {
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

    /// Adds a clip, defined by `file`. For tests.
    pub fn insert(&mut self, file: &str, clip: Clip) {
        let name = clip.name.clone();
        self.index_clip_name(&name);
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
    /// Fails when no sample file has the clip's skill as its name, when
    /// two valid such files differ (which one the original would read is not
    /// known), and when no candidate file decodes cleanly. A corrupt custom
    /// `.cfp` sharing a skill name with a valid sample file is ignored rather
    /// than poisoning the valid clip.
    pub fn samples(&self, clip: &Clip) -> std::result::Result<Arc<Samples>, Error> {
        let rev = self.revision;
        let cached = with_ascii_lowercase(&clip.skill, |lower| {
            self.samples_cache.lock().ok().and_then(|cache| {
                cache.get(lower).and_then(|entries| {
                    entries
                        .iter()
                        .find(|(counts, entry_rev, _)| *counts == clip.samples && *entry_rev == rev)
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
        let mut valid: Option<(Samples, &str)> = None;
        let mut first_error: Option<(&str, sims_formats::Error)> = None;
        for (bytes, location) in candidates {
            match read_cfp(bytes, clip.samples[0], clip.samples[1]) {
                Ok(decoded) => {
                    if let Some((_, first_loc)) = &valid {
                        let detail = if first_loc.is_empty() && location.is_empty() {
                            String::new()
                        } else {
                            format!(" ({first_loc} vs {location})")
                        };
                        return unsupported(format!(
                            "there is not exactly one sample file for the skill {:?}{detail}",
                            clip.skill
                        ));
                    }
                    valid = Some((decoded, location.as_str()));
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some((location.as_str(), error));
                    }
                }
            }
        }
        let Some((decoded, _)) = valid else {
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
                .find(|(counts, _, _)| *counts == clip.samples)
            {
                slot.1 = rev;
                slot.2 = Arc::clone(&arc);
            } else {
                entries.push((clip.samples, rev, Arc::clone(&arc)));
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
    /// a name it already holds is destroyed (0x59e8c0..0x59e8da), unless
    /// the entry there is a placeholder with no clip yet (entry byte
    /// +0x2c clear, 0x5a2207), and every entry a file's clip makes has it
    /// set (0x5a2171). It reads the directories in the order of the
    /// search path 0x583800 builds ([`SEARCH_PATH`]), so of two
    /// directories that define a clip differently, the one earlier on
    /// that path wins. A recording agrees: lot 96 of Magic Town plays
    /// "a2o-golf-putt-place", which ExpansionPack4 and ExpansionPack7
    /// define, and object 76 there holds 302 in a local, an event only
    /// ExpansionPack7's definition has.
    ///
    /// Definitions that differ where one is outside the checked part of
    /// the path (the base game's directories, which come first, and any
    /// directory not on it), or two that differ in one directory, are
    /// still refused.
    fn first_on_search_path(
        definitions: &BTreeMap<String, Arc<Clip>>,
    ) -> std::result::Result<Option<&Arc<Clip>>, (&String, &String)> {
        let Some(first) = definitions.iter().next() else {
            return Ok(None);
        };
        let Some(other) = definitions.iter().find(|(_, clip)| *clip != first.1) else {
            return Ok(Some(first.1));
        };
        let ranked: Option<Vec<_>> = definitions
            .iter()
            .map(|entry| Self::search_path_rank(entry.0).map(|rank| (rank, entry)))
            .collect();
        let Some(ranked) = ranked else {
            return Err((first.0, other.0));
        };
        let best = ranked.iter().map(|(rank, _)| *rank).min().unwrap_or(0);
        let mut chosen = ranked
            .iter()
            .filter(|(rank, _)| *rank == best)
            .map(|(_, e)| *e);
        let Some(winner) = chosen.next() else {
            return Err((first.0, other.0));
        };
        if let Some(rival) = chosen.find(|(_, clip)| *clip != winner.1) {
            return Err((winner.0, rival.0));
        }
        Ok(Some(winner.1))
    }

    /// Where a file's directory stands on the library's search path
    /// ([`SEARCH_PATH`]), or None for a directory not on the checked part
    /// of it. An archive is read as part of the directory it is in, so a
    /// member's directory is the archive's directory followed by the
    /// directory in the member's name: "ExpansionPack7.far" in
    /// "ExpansionPack7" holds "Animations\…", which is
    /// "ExpansionPack7/Animations".
    fn search_path_rank(file: &str) -> Option<usize> {
        let mut parts: Vec<&str> = file.split(['/', '\\']).collect();
        parts.pop();
        let directory: Vec<&str> = parts
            .into_iter()
            .filter(|part| {
                !part.is_empty()
                    && !part
                        .rsplit_once('.')
                        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("far"))
            })
            .collect();
        SEARCH_PATH.iter().position(|entry| {
            let entry: Vec<&str> = entry.split('/').collect();
            entry.len() == directory.len()
                && entry
                    .iter()
                    .zip(&directory)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
        })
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
    /// library's own table compares names byte for byte (0x5a27f2). So
    /// this rule is taken from what the original did, and a name that
    /// matches two names that differ only in case is refused.
    ///
    /// Of two files that define the name differently, the one the
    /// library reads first is kept ([`Self::first_on_search_path`]).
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
    use super::{Animations, Clip, Error};
    use std::sync::Arc;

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
    fn differing_definitions_off_the_checked_path_are_refused() {
        let pack7 = "ExpansionPack7/ExpansionPack7.far/Animations\\a2o-clip.cmx.bcf";
        let base = "GameData/Animation/animation.far/a2o-clip.cmx.bcf";
        let refused = duration(&library(&[(base, 1), (pack7, 7)])).unwrap_err();
        assert!(refused.contains("defined differently"), "{refused}");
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
        // Two files of one directory that differ cannot be ordered either.
        let twin = "ExpansionPack7/Animations/a2o-clip.cmx.bcf";
        let refused = duration(&library(&[(twin, 1), (pack7, 7)])).unwrap_err();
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
    fn equality_ignores_sample_source_locations() {
        let mut a = library(&[("a.bcf", 10)]);
        let mut b = library(&[("a.bcf", 10)]);
        Arc::make_mut(&mut a.samples)
            .entry("xskill-a2o-clip".into())
            .or_default()
            .insert(vec![1, 2, 3], "Downloads/one.cfp".into());
        Arc::make_mut(&mut b.samples)
            .entry("xskill-a2o-clip".into())
            .or_default()
            .insert(vec![1, 2, 3], "GameData/Animation/two.cfp".into());
        assert_eq!(a, b);
    }
}
