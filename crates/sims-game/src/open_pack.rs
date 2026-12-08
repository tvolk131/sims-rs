//! Clean-room standalone `open-pack/` discovery, staging, procedural base
//! surfaces, and 2D Sim sprite/portrait presentation for zero-commercial-asset
//! `sims-game` play.
//!
//! All generated IFFs (`GameData/Behavior.iff`, `GameData/Global/Global.iff`,
//! `GameData/Objects/open_indicators.iff`, `GameData/floors.iff`,
//! `GameData/walls.iff`) and portraits are 100% original procedural data; no
//! EA/Maxis files are read or required.

use sims_antics::compile_standalone_pack_dir;
use sims_antics::encode::{
    encode_bhav, encode_iff_with_rsmp, encode_legacy_spr, encode_objd, encode_objf, encode_palt,
    encode_spr2, encode_string_table, encode_ttab,
};
use sims_antics::house::{DOORWAY_WALL_STYLE, StarterSimSpec, WINDOW_WALL_STYLE};
use sims_antics::ir::{
    IFF_CONVERTED_FLAG, LegacySprChunk, LegacySprFrame, ObjdSpec, ObjfChunk, PaltChunk, Spr2Chunk,
    Spr2Frame, Spr2Pixel, StringEntry, StringFormat, StringTableChunk, TtabChunk,
};
use sims_formats::bitmap::Image;
use sims_formats::execution::ObjectFunction;
use sims_formats::iff::ChunkData;
use sims_net::manifest::sha256_bytes;
use sims_render::canvas::Image as CanvasImage;
use sims_render::depth::{Anchor, Depth};
use sims_render::{Camera, Canvas, Lot as RenderLot};
use sims_sim::World;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

mod rig;
mod social;

/// Temporary staging directory holding a compiled standalone `open-pack/`
/// install tree for the lifetime of a standalone [`crate::Game`], cleaned up
/// via [`std::fs::remove_dir_all`] on drop.
pub(crate) struct OpenPackStagingDir(PathBuf);

impl OpenPackStagingDir {
    fn create() -> Result<Self, String> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let pid = std::process::id();
        let base = std::env::temp_dir();
        for _ in 0..1024 {
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = base.join(format!("sims-rs-open-pack-{pid}-{id}"));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(format!(
                        "creating open-pack staging directory {}: {e}",
                        dir.display()
                    ));
                }
            }
        }
        Err("could not allocate a unique open-pack staging directory".into())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for OpenPackStagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A compiled and staged standalone `open-pack/` install ready for [`crate::Game`].
pub(crate) struct StagedOpenPack {
    pub(crate) staging_dir: OpenPackStagingDir,
    pub(crate) house_path: PathBuf,
    pub(crate) save_slot: String,
    pub(crate) sounds_wav: BTreeMap<String, Vec<u8>>,
    pub(crate) starter_sims: Vec<StarterSimSpec>,
}

/// Computes a stable, unambiguous, pack- and lot-scoped save slot key derived
/// from the canonical source `open-pack/` path bytes (preserving non-UTF-8 OS
/// path bytes losslessly), pack name, and lot number (never from the temporary
/// staging directory) so multiple standalone packs sharing one `--saves` file
/// can never collide or overwrite one another.
///
/// The key's version is v8 since the pack's locked interactions take their
/// locks with `try_lock` and its cleanups run from `on_drop` (a saved thread
/// resumes at a node of its tree, and those trees have new node numbers): a
/// lot saved from an earlier pack would resume in different code, so it is not
/// carried over (it keeps its own slot, which the upgraded pack never reads or
/// overwrites). v7 began when the stereo's main loop played its music, v6 began when the starter house got windows
/// on its outside walls (in a window's wall style) and a houseplant in its
/// living room, v5 when the starter house's doorways kept their walls
/// and held archways (its four rooms rooms of their own, indoors, and the
/// front door on the porch), v4 when the pack's
/// objects set their Buy Mode words (placement, rotation, buy flags; the
/// starter phone hangs facing west), v3 when the pack's Sims walked to what
/// they use.
pub fn open_pack_save_slot(pack_dir: &Path, pack_name: &str, lot_number: i32) -> String {
    let canonical = std::fs::canonicalize(pack_dir).unwrap_or_else(|_| pack_dir.to_path_buf());
    let path_bytes = canonical.as_os_str().as_encoded_bytes();
    let name_bytes = pack_name.trim().as_bytes();
    let mut payload = Vec::with_capacity(
        b"sims-rs:open-pack-slot:v8\0".len() + 8 + path_bytes.len() + 8 + name_bytes.len() + 4,
    );
    payload.extend_from_slice(b"sims-rs:open-pack-slot:v8\0");
    payload.extend_from_slice(&(path_bytes.len() as u64).to_le_bytes());
    payload.extend_from_slice(path_bytes);
    payload.extend_from_slice(&(name_bytes.len() as u64).to_le_bytes());
    payload.extend_from_slice(name_bytes);
    payload.extend_from_slice(&lot_number.to_le_bytes());
    let digest = sha256_bytes(&payload);
    let mut hex = String::with_capacity("open-pack:v8:".len() + 64);
    hex.push_str("open-pack:v8:");
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Returns `true` when `dir` looks like a valid `open-pack/` source directory.
pub fn is_open_pack_dir(dir: &Path) -> bool {
    dir.is_dir() && dir.join("pack.toml").is_file() && dir.join("starter-house.toml").is_file()
}

/// Discovers the default `open-pack/` directory from the current working
/// directory, the running executable's ancestors, or the workspace manifest
/// directory (for `cargo run` / `cargo test`).
pub fn discover_open_pack_dir() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(4) {
            candidates.push(ancestor.join("open-pack"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().take(6) {
            candidates.push(ancestor.join("open-pack"));
        }
    }
    let manifest_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("open-pack");
    candidates.push(manifest_root);

    candidates.into_iter().find(|p| is_open_pack_dir(p))
}

/// Compiles `pack_dir` via `sims_antics::compile_standalone_pack_dir` and
/// stages a self-contained clean-room directory tree with zero commercial
/// files into a fresh [`OpenPackStagingDir`] of its own.
///
/// The compiled tree is kept in memory ([`OpenPackImageCache`]), keyed by a
/// digest of everything the compiler can read under `pack_dir`
/// ([`open_pack_snapshot`]), so opening
/// an unchanged pack again in the same process (every test that boots the
/// open pack, or a reload) writes the earlier result instead of compiling
/// again. Each call still gets its own staging directory.
pub(crate) fn stage_open_pack(pack_dir: &Path) -> Result<StagedOpenPack, String> {
    static CACHE: OpenPackImageCache =
        OpenPackImageCache::new(OPEN_PACK_IMAGE_CACHE_CAPACITY, OPEN_PACK_IMAGE_CACHE_BYTES);
    let image = CACHE.get_or_build(pack_dir, build_open_pack_image)?;
    stage_open_pack_image(pack_dir, &image)
}

/// The directories, relative to the staging root, that every staged install
/// tree has, even when nothing is written into them.
const STAGED_DIRS: [&[&str]; 7] = [
    &["GameData", "Global"],
    &["GameData", "Objects"],
    &["GameData", "Floors"],
    &["GameData", "Walls"],
    &["GameData", "Skins"],
    &["UserData", "Houses"],
    &["UserData", "Characters"],
];

/// A compiled standalone pack as [`stage_open_pack`] writes it: every file of
/// the install tree, with paths relative to the staging root and in write
/// order, and the in-memory parts a [`StagedOpenPack`] carries.
struct OpenPackImage {
    files: Vec<(PathBuf, Vec<u8>)>,
    /// The starter house, relative to the staging root.
    house_path: PathBuf,
    pack_name: String,
    lot_number: i32,
    sounds_wav: BTreeMap<String, Vec<u8>>,
    starter_sims: Vec<StarterSimSpec>,
}

/// Compiles `pack_dir` and builds the clean-room files around it.
fn build_open_pack_image(pack_dir: &Path) -> Result<OpenPackImage, String> {
    let compiled = compile_standalone_pack_dir(pack_dir)
        .map_err(|e| format!("compiling open-pack at {}: {e}", pack_dir.display()))?;

    let game_data = Path::new("GameData");
    let global_dir = game_data.join("Global");
    let objects_dir = game_data.join("Objects");
    let floors_dir = game_data.join("Floors");
    let walls_dir = game_data.join("Walls");
    let user_data = Path::new("UserData");
    let houses_dir = user_data.join("Houses");
    let chars_dir = user_data.join("Characters");

    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();

    // Minimal clean-room Behavior.iff, Global.iff, and UIText.iff (satisfy
    // Install::detect, Catalog, VM motive tuning/mood curves, and default
    // dialog button labels with zero commercial tables).
    let minimal_iff = encode_iff_with_rsmp(&[]).map_err(|e| format!("empty IFF: {e}"))?;
    files.push((game_data.join("Behavior.iff"), minimal_iff));
    files.push((
        global_dir.join("Global.iff"),
        build_clean_room_global_iff()?,
    ));
    files.push((game_data.join("UIText.iff"), build_clean_room_uitext_iff()?));

    // Clean-room objects FAR (fixed `.far` name distinct from `open_indicators.iff`
    // so arbitrary manifest `archive_name` values always mount cleanly) + hidden
    // lot indicator & Buy/Build cursor definitions.
    files.push((
        objects_dir.join("open_pack_objects.far"),
        compiled.pack.far_bytes,
    ));
    files.push((
        objects_dir.join("open_indicators.iff"),
        build_clean_room_indicators_iff()?,
    ));

    // Compiled clean-room `.flr` floors & `.wll` walls.
    for (name, bytes) in compiled.floors {
        files.push((floors_dir.join(name), bytes));
    }
    for (name, bytes) in compiled.walls {
        files.push((walls_dir.join(name), bytes));
    }

    // Procedural base `floors.iff` and `walls.iff` (wall shape masks + fallback patterns).
    files.push((
        game_data.join("floors.iff"),
        build_clean_room_base_floors_iff()?,
    ));
    files.push((
        game_data.join("walls.iff"),
        build_clean_room_base_walls_iff()?,
    ));

    // Compiled clean-room Neighborhood, LotZoning, starter House, and starter Sim characters.
    let lot_number = compiled.house_manifest.lot_number;
    files.push((
        user_data.join("Neighborhood.iff"),
        compiled.neighborhood_iff,
    ));
    files.push((
        user_data.join("LotZoning.iff"),
        build_clean_room_lot_zoning_iff(lot_number)?,
    ));
    let house_path = houses_dir.join(&compiled.house_iff_name);
    files.push((house_path.clone(), compiled.house_iff));
    for (name, bytes) in compiled.characters {
        files.push((chars_dir.join(name), walking_character_iff(&bytes)?));
    }

    // Clean-room procedural rig (skeleton, clips, samples) so Sims can walk.
    let skins_dir = game_data.join("Skins");
    for (name, bytes) in rig::rig_files() {
        files.push((skins_dir.join(name), bytes));
    }

    Ok(OpenPackImage {
        files,
        house_path,
        pack_name: compiled.pack.name,
        lot_number,
        sounds_wav: compiled.pack.sounds_wav,
        starter_sims: compiled.starter_sims,
    })
}

/// Writes `image` into a fresh staging directory. The save slot comes from
/// `pack_dir` itself, never from the staging directory.
fn stage_open_pack_image(pack_dir: &Path, image: &OpenPackImage) -> Result<StagedOpenPack, String> {
    let staging_dir = OpenPackStagingDir::create()?;
    let root = staging_dir.path();
    for parts in STAGED_DIRS {
        let dir: PathBuf = parts
            .iter()
            .fold(root.to_path_buf(), |dir, part| dir.join(part));
        std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    for (rel, bytes) in &image.files {
        let path = root.join(rel);
        std::fs::write(&path, bytes).map_err(|e| format!("writing {}: {e}", path.display()))?;
    }
    let save_slot = open_pack_save_slot(pack_dir, &image.pack_name, image.lot_number);
    Ok(StagedOpenPack {
        house_path: root.join(&image.house_path),
        staging_dir,
        save_slot,
        sounds_wav: image.sounds_wav.clone(),
        starter_sims: image.starter_sims.clone(),
    })
}

/// How many compiled packs [`stage_open_pack`] keeps, and how many bytes
/// of them. The default pack is the one opened again and again; a few more
/// covers the test suite's edited copies without holding every one of them.
/// An image larger than the byte budget is never kept. The shipped pack's
/// image is about 3 MB, which the app keeps beside its running game.
const OPEN_PACK_IMAGE_CACHE_CAPACITY: usize = 4;
const OPEN_PACK_IMAGE_CACHE_BYTES: usize = 32 << 20;

/// The most entries, and the most file bytes, [`open_pack_snapshot`] reads
/// before it gives up and leaves the pack uncached. The shipped pack is
/// about 50 files and 200 KB.
const FINGERPRINT_MAX_ENTRIES: usize = 4096;
const FINGERPRINT_MAX_BYTES: u64 = 64 << 20;

impl OpenPackImage {
    /// The bytes the image holds, for [`OPEN_PACK_IMAGE_CACHE_BYTES`].
    fn byte_len(&self) -> usize {
        let files: usize = self
            .files
            .iter()
            .map(|(path, bytes)| path.as_os_str().len() + bytes.len())
            .sum();
        let sounds: usize = self
            .sounds_wav
            .iter()
            .map(|(name, bytes)| name.len() + bytes.len())
            .sum();
        files + sounds
    }
}

/// One cached compile: empty until its build succeeds. Its lock is held
/// while the pack compiles, so threads that open the same unchanged pack at
/// once compile it once.
type OpenPackImageSlot = Arc<Mutex<Option<Arc<OpenPackImage>>>>;

/// Compiled packs by fingerprint, least recently used first, within
/// `capacity` entries and `max_bytes` bytes of images.
struct OpenPackImageCache {
    capacity: usize,
    max_bytes: usize,
    slots: Mutex<Vec<([u8; 32], OpenPackImageSlot)>>,
}

impl OpenPackImageCache {
    const fn new(capacity: usize, max_bytes: usize) -> Self {
        Self {
            capacity,
            max_bytes,
            slots: Mutex::new(Vec::new()),
        }
    }

    /// The image `build` makes from `pack_dir`, reused from an earlier call
    /// when the pack's contents and location match.
    ///
    /// On a miss, `build` compiles a private snapshot written from exactly
    /// the bytes the fingerprint hashed, never `pack_dir` itself, so an edit
    /// to the pack during the compile (even one reverted before it ends)
    /// cannot put another tree's output under this key. When the snapshot
    /// fails to build, `build` runs on `pack_dir` instead, so errors name the
    /// real pack, and nothing is kept. A pack with no snapshot (see
    /// [`open_pack_snapshot`]) is built from `pack_dir` every time.
    fn get_or_build(
        &self,
        pack_dir: &Path,
        build: impl Fn(&Path) -> Result<OpenPackImage, String>,
    ) -> Result<Arc<OpenPackImage>, String> {
        let Some(snapshot) = open_pack_snapshot(pack_dir) else {
            return build(pack_dir).map(Arc::new);
        };
        let slot = self.slot(snapshot.key);
        let result = Self::fill(&slot, pack_dir, &snapshot, &build);
        // Let go of the slot first, so this open's own entry can be counted
        // and evicted.
        drop(slot);
        self.trim();
        result
    }

    /// The image in `slot`, built from `snapshot` (and kept in the slot)
    /// when the slot is empty.
    fn fill(
        slot: &OpenPackImageSlot,
        pack_dir: &Path,
        snapshot: &OpenPackSnapshot,
        build: &impl Fn(&Path) -> Result<OpenPackImage, String>,
    ) -> Result<Arc<OpenPackImage>, String> {
        // A build that panicked leaves the slot empty; build again.
        let mut cached = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(image) = cached.as_ref() {
            return Ok(Arc::clone(image));
        }
        let built = snapshot
            .write()
            .ok()
            .and_then(|(_copy, root)| build(&root).ok());
        let Some(image) = built else {
            drop(cached);
            return build(pack_dir).map(Arc::new);
        };
        let image = Arc::new(image);
        cached.replace(Arc::clone(&image));
        Ok(image)
    }

    /// The slot for `key`, made most recently used (created if missing).
    /// The caller's clone marks it in use until dropped (see [`Self::trim`]).
    fn slot(&self, key: [u8; 32]) -> OpenPackImageSlot {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = match slots.iter().position(|(k, _)| *k == key) {
            Some(i) => slots.remove(i).1,
            None => OpenPackImageSlot::default(),
        };
        slots.push((key, Arc::clone(&slot)));
        slot
    }

    /// Evicts least recently used slots until the cache is within its
    /// capacity and byte budget, and drops any image larger than the whole
    /// budget. A slot in use (some open holds a clone of it: its pack is
    /// compiling, or a hit is being read) is never evicted or counted, so a
    /// second open of a compiling pack waits for that compile instead of
    /// starting its own. Slots are only handed out under the list lock held
    /// here, so a slot not in use stays so until this returns, and its own
    /// lock is free.
    fn trim(&self) {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let in_use = |slot: &OpenPackImageSlot| Arc::strong_count(slot) > 1;
        slots.retain(|(_, slot)| {
            in_use(slot) || {
                let cached = slot.lock().unwrap_or_else(PoisonError::into_inner);
                cached
                    .as_ref()
                    .is_some_and(|image| image.byte_len() <= self.max_bytes)
            }
        });
        // `None` for a slot in use, else the bytes it holds.
        let sizes: Vec<Option<usize>> = slots
            .iter()
            .map(|(_, slot)| {
                (!in_use(slot)).then(|| {
                    let cached = slot.lock().unwrap_or_else(PoisonError::into_inner);
                    cached.as_ref().map_or(0, |image| image.byte_len())
                })
            })
            .collect();
        let mut keep = vec![true; slots.len()];
        let mut count = slots.len();
        let mut bytes: usize = sizes.iter().flatten().sum();
        for (i, size) in sizes.iter().enumerate() {
            if count <= self.capacity && bytes <= self.max_bytes {
                break;
            }
            if let Some(size) = size {
                keep[i] = false;
                count -= 1;
                bytes -= size;
            }
        }
        let mut keep = keep.into_iter();
        slots.retain(|_| keep.next().unwrap_or(true));
    }
}

/// The bytes of a pack as [`open_pack_snapshot`] read them, and their key.
struct OpenPackSnapshot {
    key: [u8; 32],
    /// The pack directory's own name, which the compiler reads: it is an
    /// import alias for the pack (see `PackResolverConfig::from_pack_dir`).
    name: std::ffi::OsString,
    /// Relative path -> `None` for a directory, `Some(contents)` for a file.
    entries: BTreeMap<PathBuf, Option<Vec<u8>>>,
}

impl OpenPackSnapshot {
    /// Writes the snapshot into a directory with the pack's own name inside
    /// a fresh self-cleaning directory, and returns both.
    fn write(&self) -> Result<(OpenPackStagingDir, PathBuf), String> {
        let dir = OpenPackStagingDir::create()?;
        let root = dir.path().join(&self.name);
        std::fs::create_dir(&root).map_err(|e| format!("creating {}: {e}", root.display()))?;
        // Sorted, so every directory comes before what it holds.
        for (rel, contents) in &self.entries {
            let path = root.join(rel);
            match contents {
                None => std::fs::create_dir(&path),
                Some(bytes) => std::fs::write(&path, bytes),
            }
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
        }
        Ok((dir, root))
    }
}

/// Reads everything `compile_standalone_pack_dir` can observe about
/// `pack_dir` and keys it by a SHA-256 digest of: its absolute and
/// canonical paths, its own name, and, for every entry below it in sorted order, its
/// relative path, whether it is a directory or a file, and each file's full
/// contents. Contents are hashed rather than trusting sizes and
/// modification times, which can miss a same-length edit made within the
/// file system's timestamp granularity. The compiler reads nothing else:
/// its standard library is built in, it refuses symlinks, and it keeps
/// every read inside the pack root unless `pack.toml` declares
/// `[dependencies]`, which are other directories this does not read.
///
/// `None` (do not cache) when `pack_dir` is not a real directory or has no
/// name of its own (such as `..`), when its
/// `pack.toml` declares dependencies or cannot be read for them, when the
/// tree holds a symlink or anything but plain files and directories, when
/// it is larger than [`FINGERPRINT_MAX_ENTRIES`] or
/// [`FINGERPRINT_MAX_BYTES`] (checked before each file is read), or when any
/// part of it cannot be read or changes while it is read.
fn open_pack_snapshot(pack_dir: &Path) -> Option<OpenPackSnapshot> {
    if !std::fs::symlink_metadata(pack_dir)
        .ok()?
        .file_type()
        .is_dir()
    {
        return None;
    }
    let resolver = sims_antics::v2::PackResolverConfig::from_pack_dir(pack_dir).ok()?;
    if !resolver.dependencies.is_empty() {
        return None;
    }
    let name = pack_dir.file_name()?.to_owned();
    let absolute = std::path::absolute(pack_dir).ok()?;
    let canonical = std::fs::canonicalize(pack_dir).ok()?;

    let mut entries: BTreeMap<PathBuf, Option<Vec<u8>>> = BTreeMap::new();
    let mut total_bytes = 0u64;
    let mut pending = vec![PathBuf::new()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(pack_dir.join(&dir)).ok()? {
            let entry = entry.ok()?;
            let rel = dir.join(entry.file_name());
            // `DirEntry::metadata` does not follow symlinks.
            let meta = entry.metadata().ok()?;
            let contents = if meta.is_dir() {
                pending.push(rel.clone());
                None
            } else if meta.is_file() {
                total_bytes = total_bytes.checked_add(meta.len())?;
                if total_bytes > FINGERPRINT_MAX_BYTES {
                    return None;
                }
                Some(read_listed_file(&pack_dir.join(&rel), &meta)?)
            } else {
                return None;
            };
            entries.insert(rel, contents);
            if entries.len() > FINGERPRINT_MAX_ENTRIES {
                return None;
            }
        }
    }

    fn push_bytes(payload: &mut Vec<u8>, bytes: &[u8]) {
        payload.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        payload.extend_from_slice(bytes);
    }
    let capacity = usize::try_from(total_bytes).ok()? + 64 * entries.len() + 256;
    let mut payload = Vec::with_capacity(capacity);
    payload.extend_from_slice(b"sims-rs:open-pack-image:v1\0");
    push_bytes(&mut payload, absolute.as_os_str().as_encoded_bytes());
    push_bytes(&mut payload, canonical.as_os_str().as_encoded_bytes());
    push_bytes(&mut payload, name.as_encoded_bytes());
    // `BTreeMap<PathBuf, _>` iterates in path-component order, which is the
    // same on every run for the same tree.
    for (rel, contents) in &entries {
        push_bytes(&mut payload, rel.as_os_str().as_encoded_bytes());
        match contents {
            None => payload.push(0),
            Some(bytes) => {
                payload.push(1);
                push_bytes(&mut payload, bytes);
            }
        }
    }
    Some(OpenPackSnapshot {
        key: sha256_bytes(&payload),
        name,
        entries,
    })
}

/// Reads the regular file at `path` that a directory listing reported as
/// `listed`, or `None` when what opens is not that file (on Unix, a
/// different device and inode) or its length is not the listed one. The
/// read stops one byte past the listed length, so a file that grows after
/// the size check cannot make it read more.
fn read_listed_file(path: &Path, listed: &std::fs::Metadata) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file() || opened.len() != listed.len() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != listed.dev() || opened.ino() != listed.ino() {
            return None;
        }
    }
    let mut bytes = Vec::with_capacity(usize::try_from(listed.len()).ok()?);
    file.take(listed.len() + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == listed.len()).then_some(bytes)
}

/// The body-strings table a walking starter Sim's definition names.
const BODY_STRINGS_TABLE: u16 = 200;
/// The definition's body-strings word (OBJD word 19), as a byte offset.
const OBJD_BODY_STRINGS: usize = 19 * 2;
/// The definition's interaction-table word (OBJD word 7), as a byte offset.
const OBJD_TREE_TABLE: usize = 7 * 2;
/// The starter Sim's `Init` and `Main` trees.
const SIM_INIT_TREE: u16 = 4096;
const SIM_MAIN_TREE: u16 = 4097;

/// Rewrites a compiled starter-Sim character file so the VM can route it:
/// its definition names body strings whose skeleton is the clean-room rig
/// ([`rig::RIG_SKELETON`]), and its `Init` tree sets the data words a route
/// and a placement test read (levels: floor; flags: may route; placement:
/// floor and terrain).
///
/// Its definition also names the Sim's own interaction table
/// ([`social::sim_table_chunks`]): the socials other Sims choose on it, and
/// the menu-33 entry a player's cancel queues to stop a walk at once.
fn walking_character_iff(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let iff = sims_formats::iff::Iff::parse(bytes.to_vec())
        .map_err(|e| format!("reading a starter Sim: {e}"))?;
    let init = sims_antics::compile_antics(
        r#"
tree 4096 "Init" {
    my.data[4] := 1;
    my.data[8] := 8;
    my.data[42] := 3;
    my.person[36] := 100;
    return true;
}
tree 4097 "Main" (args: 1) {
    while true {
        param[0] := 20;
        idle_for_input(param[0], 1);
        if find_best_interaction() {
            gosub_found_action();
        }
        idle(1);
    }
}
"#,
    )
    .map_err(|e| format!("compiling the starter Sim's Init: {e}"))?;
    let tree = |id: u16| {
        init.behaviors
            .get(&id)
            .ok_or("the starter Sim's trees did not compile")
    };
    let (init, main) = (tree(SIM_INIT_TREE)?, tree(SIM_MAIN_TREE)?);
    let mut chunks = Vec::new();
    for chunk in &iff.chunks {
        if &chunk.tag == b"rsmp" {
            continue;
        }
        let mut data = iff.data(chunk).to_vec();
        if &chunk.tag == b"OBJD" {
            data.get_mut(OBJD_BODY_STRINGS..OBJD_BODY_STRINGS + 2)
                .ok_or("a starter Sim's definition is too short")?
                .copy_from_slice(&BODY_STRINGS_TABLE.to_le_bytes());
            data.get_mut(OBJD_TREE_TABLE..OBJD_TREE_TABLE + 2)
                .ok_or("a starter Sim's definition is too short")?
                .copy_from_slice(&social::SIM_TABLE.to_le_bytes());
        }
        if &chunk.tag == b"BHAV" && chunk.id == SIM_INIT_TREE {
            data = encode_bhav(init).map_err(|e| e.to_string())?;
        }
        if &chunk.tag == b"BHAV" && chunk.id == SIM_MAIN_TREE {
            data = encode_bhav(main).map_err(|e| e.to_string())?;
        }
        chunks.push(ChunkData {
            tag: chunk.tag,
            id: chunk.id,
            flags: chunk.flags,
            label: chunk.label.clone(),
            data,
        });
    }
    let body = StringTableChunk::new(
        *b"STR#",
        BODY_STRINGS_TABLE,
        "Open Body Strings",
        StringFormat::Localized,
        vec![StringEntry::english(rig::RIG_SKELETON)],
    );
    chunks.push(ChunkData {
        tag: *b"STR#",
        id: BODY_STRINGS_TABLE,
        flags: IFF_CONVERTED_FLAG,
        label: body.label.clone(),
        data: encode_string_table(&body).map_err(|e| e.to_string())?,
    });
    chunks.extend(social::sim_table_chunks()?);
    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// Builds a minimal clean-room `GameData/Global/Global.iff` containing empty
/// `FCNS` tuning tables (`1`, `2`, `4`, `5`, `6`) and linear clean-room mood
/// curves (`STR# 502`, `504`, `505`) so `sims-vm`'s tick loop runs cleanly
/// without any commercial global tables.
fn build_clean_room_global_iff() -> Result<Vec<u8>, String> {
    let mut chunks = Vec::new();
    // Valid FCNS v1 header with 0 entries (`Rates::from_lookup` and
    // `autonomy_constants` use clean defaults for each entry).
    let mut empty_fcns = Vec::with_capacity(16);
    empty_fcns.extend_from_slice(&0u32.to_le_bytes()); // reserved
    empty_fcns.extend_from_slice(&1u32.to_le_bytes()); // version 1
    empty_fcns.extend_from_slice(b"SNCF");
    empty_fcns.extend_from_slice(&0u32.to_le_bytes()); // count = 0
    for &(id, label) in &[
        (1u16, "Open Motive Rates (Adult)"),
        (2u16, "Open Autonomy Constants"),
        (4u16, "Open House Constants"),
        (5u16, "Open Motive Rates (Cat)"),
        (6u16, "Open Motive Rates (Dog)"),
    ] {
        chunks.push(ChunkData {
            tag: *b"FCNS",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: label.to_owned(),
            data: empty_fcns.clone(),
        });
    }

    // Clean-room autonomy score curves for adult (`501`) & child (`503`), one
    // per scored motive in the engine's order (energy, comfort, hunger,
    // hygiene, bladder, mood, room, social, fun). Each is steepest near the
    // bottom, so the neediest motive wins, and flattens toward the top, so a
    // full motive draws a Sim to nothing; mood is left flat. An entry's
    // advertisement moves a motive by thousandths of a point, so the curves
    // rise by thousands.
    let score_entries: Vec<StringEntry> = [
        "(-100;-40000)(-30;-12000)(70;-900)(100;0)",
        "(-100;-14000)(-30;-5000)(70;-500)(100;0)",
        "(-100;-45000)(-30;-14000)(70;-1000)(100;0)",
        "(-100;-24000)(-30;-8000)(70;-700)(100;0)",
        "(-100;-50000)(-40;-18000)(70;-1100)(100;0)",
        "(-100;0)(100;0)",
        "(-100;-9000)(0;-2500)(70;-300)(100;0)",
        "(-100;-24000)(-30;-8000)(70;-800)(100;0)",
        "(-100;-24000)(-30;-8000)(70;-800)(100;0)",
    ]
    .into_iter()
    .map(StringEntry::english)
    .collect();
    for &(id, label) in &[
        (501u16, "Open Adult Score Curves"),
        (503u16, "Open Child Score Curves"),
    ] {
        let table = StringTableChunk::new(
            *b"STR#",
            id,
            label,
            StringFormat::Localized,
            score_entries.clone(),
        );
        chunks.push(ChunkData {
            tag: *b"STR#",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: table.label.clone(),
            data: encode_string_table(&table).map_err(|e| e.to_string())?,
        });
    }

    // 7 linear clean-room mood weight curves for adult (`502`) & child (`504`).
    let mood_entries: Vec<StringEntry> = (0..7)
        .map(|_| StringEntry::english("(-100;-100)(0;0)(100;100)"))
        .collect();
    for &(id, label) in &[
        (502u16, "Open Adult Mood Curves"),
        (504u16, "Open Child Mood Curves"),
    ] {
        let table = StringTableChunk::new(
            *b"STR#",
            id,
            label,
            StringFormat::Localized,
            mood_entries.clone(),
        );
        chunks.push(ChunkData {
            tag: *b"STR#",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: table.label.clone(),
            data: encode_string_table(&table).map_err(|e| e.to_string())?,
        });
    }

    // Clean-room posture clip names (`STR# 150`), naming the procedural
    // rig's clips for every posture slot the walk and route code reads.
    let posture_names = StringTableChunk::new(
        *b"STR#",
        150,
        "Open Posture Clips",
        StringFormat::Localized,
        rig::posture_clip_names()
            .into_iter()
            .map(StringEntry::english)
            .collect(),
    );
    chunks.push(ChunkData {
        tag: *b"STR#",
        id: 150,
        flags: IFF_CONVERTED_FLAG,
        label: posture_names.label.clone(),
        data: encode_string_table(&posture_names).map_err(|e| e.to_string())?,
    });

    // Clean-room House rating curves (`STR# 505`: Size & Furnishings).
    let house_curves = StringTableChunk::new(
        *b"STR#",
        505,
        "Open House Curves",
        StringFormat::Localized,
        vec![
            StringEntry::english("(0;0)(100;50)(300;100)"),
            StringEntry::english("(0;0)(1;50)(3;100)"),
        ],
    );
    chunks.push(ChunkData {
        tag: *b"STR#",
        id: 505,
        flags: IFF_CONVERTED_FLAG,
        label: house_curves.label.clone(),
        data: encode_string_table(&house_curves).map_err(|e| e.to_string())?,
    });

    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// Builds a minimal clean-room `GameData/UIText.iff` carrying `STR# 142`
/// default dialog button labels (`OK`, `Yes`, `No`, `Cancel`) with zero `$`
/// tokens so `dialog(...)` primitives work cleanly in standalone `open-pack/`
/// packs.
fn build_clean_room_uitext_iff() -> Result<Vec<u8>, String> {
    let str_chunk = StringTableChunk::new(
        *b"STR#",
        142,
        "Open Default Dialog Labels",
        StringFormat::Localized,
        ["OK", "Yes", "No", "Cancel"]
            .into_iter()
            .map(StringEntry::english)
            .collect(),
    );
    let chunks = vec![ChunkData {
        tag: *b"STR#",
        id: 142,
        flags: IFF_CONVERTED_FLAG,
        label: str_chunk.label.clone(),
        data: encode_string_table(&str_chunk).map_err(|e| e.to_string())?,
    }];
    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// Builds a minimal clean-room `UserData/LotZoning.iff` marking `lot_number`
/// as residential (`1`) so household selection recognizes starter Sims as
/// residents of the lot.
fn build_clean_room_lot_zoning_iff(lot_number: i32) -> Result<Vec<u8>, String> {
    let table = StringTableChunk::new(
        *b"STR#",
        1,
        "Lot Zoning",
        StringFormat::Localized,
        vec![StringEntry::english(format!("{lot_number},residential"))],
    );
    let data = encode_string_table(&table).map_err(|e| e.to_string())?;
    encode_iff_with_rsmp(&[ChunkData {
        tag: *b"STR#",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: table.label,
        data,
    }])
    .map_err(|e| e.to_string())
}

/// The floor marker's trees ([`FLOOR_MARKER_GUID`]), beside the indicators'
/// `Init` (4096) and `Main` (4097).
const MARKER_INIT_TREE: u16 = 4098;
const MARKER_MAIN_TREE: u16 = 4099;
const MARKER_GO_HERE_TREE: u16 = 4100;
/// The Buy Mode tile cursor's own `Init` ([`INDICATOR_TREES`]).
const TILE_CURSOR_INIT_TREE: u16 = 4101;
/// The floor marker's interaction table (and its pie strings).
const MARKER_TABLE: u16 = 140;
/// The type a press on the floor makes (`sims_vm::FLOOR_MARKER`): the
/// engine looks it up by this GUID.
const FLOOR_MARKER_GUID: u32 = 0x0000_07c4;

/// The indicators' and the floor marker's trees.
///
/// The marker stands on the floor (data word 4, levels: floor) and may be
/// put on a floor tile or terrain (word 42). It is not solid and stands in
/// no one's way (word 8: flag 4 set, flag 2 clear, and no route cost in
/// word 10), so a Sim may stand on it and routes pass over it. Its one
/// entry, "Go Here", is run by the Sim with the marker as the stack
/// object: the Sim walks onto the marker's own place (Go To Relative
/// Position with no direction), or, when no route reaches that place
/// (the planner's search is bounded in a large room), to any free place
/// next to it; and whatever the walk's outcome (it arrives, no route
/// reaches the marker, or the action is cancelled) the marker is removed.
/// A marker nobody walks to removes itself after 200 idles of 30 ticks.
///
/// The Buy Mode tile cursor wraps the object the player holds, one cursor
/// tile per tile of it, and the engine tests whether the cursor fits on a
/// tile before it tests the held object there: a cursor that fits nowhere
/// turns down every tile. So the cursor's `Init` lets it stand anywhere an
/// object might (data word 4: the floor level; word 42: a floor, bare
/// ground, water, a slope, an upper level with no floor, across walls and
/// a pool tile) and makes it not solid (word 8 flag 4, flag 2 clear), so
/// it collides with nothing: whether a tile takes the held object is the
/// held object's own placement test alone.
const INDICATOR_TREES: &str = r#"
tree 4096 "Init" {
    return true;
}
tree 4097 "Main" (args: 1) {
    while 0 == 0 {
        idle(300);
    }
}
tree 4098 "Marker Init" {
    my.data[4] := 1;
    my.data[42] := 3;
    my.data[8] |= 4;
    my.data[8] &= -3;
    return true;
}
tree 4099 "Marker Main" (args: 1) {
    param[0] := 0;
    while param[0] < 200 {
        idle(30);
        param[0] += 1;
    }
    remove_object(me);
    return true;
}
tree 4100 "Go Here" {
    if !go_to_relative(location: -2, facing: 254, options: 0) {
        go_to_relative(location: -1, facing: 254, options: 0);
    }
    remove_object(stack_obj);
    return true;
}
tree 4101 "Tile Cursor Init" {
    my.data[4] := 1;
    my.data[42] := 3847;
    my.data[8] |= 4;
    my.data[8] &= -3;
    return true;
}
"#;

/// Builds a minimal clean-room IFF defining the hidden lot indicators
/// (`0x2f72_6fff`, `0x0baa_71c5` and the cursors) with a trivial
/// `return true` `Init` (the tile cursor's own sets its placement words,
/// see [`INDICATOR_TREES`]) and a quiet `while 0 == 0 { idle(300); }`
/// `Main` loop, so standard VM lot load creates them cleanly and ticks
/// indefinitely with 0 traps, and the floor marker a press on the floor
/// puts down ([`FLOOR_MARKER_GUID`], see [`INDICATOR_TREES`]).
fn build_clean_room_indicators_iff() -> Result<Vec<u8>, String> {
    let compiled = sims_antics::compile_antics(INDICATOR_TREES)
        .map_err(|e| format!("compiling clean-room indicators: {e}"))?;

    let mut chunks = Vec::new();
    for (&id, bhav) in &compiled.behaviors {
        chunks.push(ChunkData {
            tag: *b"BHAV",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: bhav.label.clone(),
            data: encode_bhav(bhav).map_err(|e| e.to_string())?,
        });
    }

    for &(chunk_id, guid, object_type, name) in &[
        (128u16, 0x2f72_6fffu32, 4u16, "Open Selected Indicator"),
        (129u16, 0x0baa_71c5u32, 4u16, "Open Date Indicator"),
        (130u16, sims_vm::TILE_CURSOR_GUID, 9u16, "Open Tile Cursor"),
        (131u16, 0x0000_0439u32, 9u16, "Open Wall Cursor"),
        (132u16, 0xf3aa_a62fu32, 4u16, "Open ComeAndSee Marker"),
    ] {
        let mut spec = ObjdSpec::new(chunk_id, name, guid);
        let init = if guid == sims_vm::TILE_CURSOR_GUID {
            TILE_CURSOR_INIT_TREE
        } else {
            4096
        };
        spec.object_type = object_type;
        spec.init_id = init;
        spec.main_id = 4097;
        spec.base_graphic_id = 0;
        spec.num_graphics = 0;
        spec.tree_table_id = 0;
        spec.slots_id = 0;
        spec.catalog_strings_id = 0;
        chunks.push(ChunkData {
            tag: *b"OBJD",
            id: chunk_id,
            flags: IFF_CONVERTED_FLAG,
            label: name.to_owned(),
            data: encode_objd(&spec.to_chunk()).map_err(|e| e.to_string())?,
        });
        let objf = ObjfChunk::new(
            chunk_id,
            format!("{name} Functions"),
            vec![
                ObjectFunction {
                    condition: 0,
                    action: init,
                },
                ObjectFunction {
                    condition: 0,
                    action: 4097,
                },
            ],
        );
        chunks.push(ChunkData {
            tag: *b"OBJf",
            id: chunk_id,
            flags: IFF_CONVERTED_FLAG,
            label: objf.label.clone(),
            data: encode_objf(&objf).map_err(|e| e.to_string())?,
        });
    }
    floor_marker_chunks(&mut chunks)?;

    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// The floor marker's definition, functions, interaction table and pie
/// strings ([`INDICATOR_TREES`] holds its trees).
fn floor_marker_chunks(chunks: &mut Vec<ChunkData>) -> Result<(), String> {
    const CHUNK: u16 = 133;
    const NAME: &str = "Open Floor Marker";
    let mut spec = ObjdSpec::new(CHUNK, NAME, FLOOR_MARKER_GUID);
    spec.object_type = 4;
    spec.init_id = MARKER_INIT_TREE;
    spec.main_id = MARKER_MAIN_TREE;
    spec.base_graphic_id = 0;
    spec.num_graphics = 0;
    spec.tree_table_id = MARKER_TABLE;
    spec.slots_id = 0;
    spec.catalog_strings_id = 0;
    spec.price = 0;
    chunks.push(ChunkData {
        tag: *b"OBJD",
        id: CHUNK,
        flags: IFF_CONVERTED_FLAG,
        label: NAME.to_owned(),
        data: encode_objd(&spec.to_chunk()).map_err(|e| e.to_string())?,
    });
    let objf = ObjfChunk::new(
        CHUNK,
        format!("{NAME} Functions"),
        vec![
            ObjectFunction {
                condition: 0,
                action: MARKER_INIT_TREE,
            },
            ObjectFunction {
                condition: 0,
                action: MARKER_MAIN_TREE,
            },
        ],
    );
    chunks.push(ChunkData {
        tag: *b"OBJf",
        id: CHUNK,
        flags: IFF_CONVERTED_FLAG,
        label: objf.label.clone(),
        data: encode_objf(&objf).map_err(|e| e.to_string())?,
    });
    // One entry, never autonomous (threshold 0), with no advertisements.
    let go_here = sims_formats::behavior::Interaction {
        action: MARKER_GO_HERE_TREE,
        test: 0,
        string_index: 0,
        flags: 0,
        autonomy: 0,
        attenuation_code: 0,
        attenuation: 0.0,
        joining_index: -1,
        motives: Vec::new(),
        flags2: 0,
    };
    let table = TtabChunk::new(MARKER_TABLE, format!("{NAME} Interactions"), vec![go_here]);
    chunks.push(ChunkData {
        tag: *b"TTAB",
        id: MARKER_TABLE,
        flags: IFF_CONVERTED_FLAG,
        label: table.label.clone(),
        data: encode_ttab(&table).map_err(|e| e.to_string())?,
    });
    let strings = StringTableChunk::new(
        *b"TTAs",
        MARKER_TABLE,
        format!("{NAME} Pie Strings"),
        StringFormat::Localized,
        vec![StringEntry::english("Go Here")],
    );
    chunks.push(ChunkData {
        tag: *b"TTAs",
        id: MARKER_TABLE,
        flags: IFF_CONVERTED_FLAG,
        label: strings.label.clone(),
        data: encode_string_table(&strings).map_err(|e| e.to_string())?,
    });
    Ok(())
}

/// Builds a clean-room procedural `GameData/floors.iff` providing isometric
/// diamond tile sprites for built-in floor IDs `0` (grass fallback) and `1`
/// (neutral stone tile) across all 3 zooms (`id`, `id + 256`, `id + 512`).
fn build_clean_room_base_floors_iff() -> Result<Vec<u8>, String> {
    let palt = PaltChunk {
        id: 1,
        label: "Open Base Floors Palette".to_owned(),
        colors: vec![
            [0, 0, 0],
            [78, 128, 62],
            [92, 146, 74],
            [178, 174, 166],
            [156, 152, 144],
        ],
    };
    let mut chunks = vec![ChunkData {
        tag: *b"PALT",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: palt.label.clone(),
        data: encode_palt(&palt).map_err(|e| e.to_string())?,
    }];

    for (floor_id, primary, accent) in [(0u16, 1u8, 2u8), (1u16, 3u8, 4u8)] {
        for (zoom_idx, (w, h)) in [(32u16, 16u16), (64, 32), (128, 64)]
            .into_iter()
            .enumerate()
        {
            let width = usize::from(w);
            let height = usize::from(h);
            let half_w = width as i32 / 2;
            let half_h = height as i32 / 2;
            let mut pixels = vec![
                Spr2Pixel {
                    color: 0,
                    depth: 255,
                    alpha: 0,
                };
                width * height
            ];
            for y in 0..height {
                for x in 0..width {
                    let dx = (x as i32 * 2 + 1 - width as i32).abs();
                    let dy = (y as i32 * 2 + 1 - height as i32).abs();
                    if dx * half_h + dy * half_w <= 2 * half_w * half_h {
                        let color = if ((x + y) % 4) == 0 { accent } else { primary };
                        pixels[y * width + x] = Spr2Pixel {
                            color,
                            depth: 128,
                            alpha: 31,
                        };
                    }
                }
            }
            let spr_id = floor_id + (zoom_idx as u16) * 256;
            let spr2 = Spr2Chunk {
                id: spr_id,
                label: format!("Open Base Floor {floor_id} Z{zoom_idx}"),
                version: 1000,
                default_palette: 1,
                frames: vec![Spr2Frame {
                    width: w,
                    height: h,
                    flags: 7,
                    palette_id: 1,
                    transparent_index: 0,
                    x: 0,
                    y: 0,
                    pixels,
                }],
            };
            chunks.push(ChunkData {
                tag: *b"SPR2",
                id: spr_id,
                flags: IFF_CONVERTED_FLAG,
                label: spr2.label.clone(),
                data: encode_spr2(&spr2).map_err(|e| e.to_string())?,
            });
        }
    }

    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// Builds a clean-room procedural `GameData/walls.iff` supplying isometric wall
/// shape masks (`SPR# style*2 + cut + [0, 512, 1024]`) for standing and cutaway
/// walls across all 3 zooms plus fallback wall patterns (`SPR# id + [1536, 1792, 2048]`).
fn build_clean_room_base_walls_iff() -> Result<Vec<u8>, String> {
    let palt = PaltChunk {
        id: 1,
        label: "Open Base Walls Palette".to_owned(),
        colors: vec![
            [0, 0, 0],
            [255, 255, 255],
            [212, 204, 192],
            [184, 174, 160],
            [138, 128, 114],
        ],
    };
    let mut chunks = vec![ChunkData {
        tag: *b"PALT",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: palt.label.clone(),
        data: encode_palt(&palt).map_err(|e| e.to_string())?,
    }];

    // Shape masks: style 1 (standard wall), style 2 (fence/half), style 3 (a door's wall: the
    // starter house's doorways, a standard wall with a round-topped archway through its middle),
    // style 9 (diagonal cap) and style 22 (a window's wall: the starter house's windows, drawn as
    // a standard wall with the window object drawn over it, so a window sold in Buy Mode leaves
    // its wall whole), both standing (`cut = false`) and cutaway (`cut = true`), across
    // all 3 zooms.
    for style in [1u16, 2, 3, 9, WINDOW_WALL_STYLE] {
        for cut in [false, true] {
            for (zoom_idx, (w, h)) in [(16u16, 48u16), (32, 96), (64, 192)]
                .into_iter()
                .enumerate()
            {
                let width = usize::from(w);
                let height = usize::from(h);
                let slope_h = 8usize << zoom_idx; // half-tile isometric vertical span
                let wall_h = if cut {
                    6usize << zoom_idx
                } else {
                    height.saturating_sub(slope_h)
                };
                let mut frames = Vec::with_capacity(4);
                for frame_idx in 0..4usize {
                    let mut pixels = vec![None; width * height];
                    for x in 0..width {
                        let (y_bottom, y_top) = match frame_idx {
                            // Frame 0: west edge (slopes up-right -> down-left).
                            0 => {
                                let bot = height.saturating_sub(1 + (x / 2));
                                (bot, bot.saturating_sub(wall_h))
                            }
                            // Frame 1: north edge (slopes up-left -> down-right).
                            1 => {
                                let bot = height.saturating_sub(slope_h) + (x / 2);
                                (bot.min(height - 1), bot.saturating_sub(wall_h))
                            }
                            // Frames 2 & 3: diagonal edges.
                            _ => {
                                let bot = height.saturating_sub(1);
                                (bot, bot.saturating_sub(wall_h))
                            }
                        };
                        let opening = if style == DOORWAY_WALL_STYLE && frame_idx < 2 {
                            archway_opening(x, width, height.saturating_sub(slope_h))
                        } else {
                            0
                        };
                        let y_bottom = y_bottom.min(height - 1);
                        for y in y_top..=y_bottom {
                            if y_bottom - y >= opening {
                                pixels[y * width + x] = Some(1);
                            }
                        }
                    }
                    frames.push(LegacySprFrame {
                        x: 0,
                        y: 0,
                        width: w,
                        height: h,
                        flags: 0,
                        pixels,
                    });
                }
                let spr_id = style * 2 + u16::from(cut) + [0u16, 512, 1024][zoom_idx];
                let spr = LegacySprChunk {
                    id: spr_id,
                    label: format!("Open Wall Shape S{style} C{} Z{zoom_idx}", u8::from(cut)),
                    version: 503,
                    default_palette: 1,
                    big_endian: false,
                    frames,
                };
                chunks.push(ChunkData {
                    tag: *b"SPR#",
                    id: spr_id,
                    flags: IFF_CONVERTED_FLAG,
                    label: spr.label.clone(),
                    data: encode_legacy_spr(&spr).map_err(|e| e.to_string())?,
                });
            }
        }
    }

    // Default fallback wall patterns (IDs 0 and 1, plus 252 cap strip) across all 3 zooms.
    for pat_id in [0u16, 1, 252] {
        for (zoom_idx, (w, h)) in [(16u16, 48u16), (32, 96), (64, 192)]
            .into_iter()
            .enumerate()
        {
            let width = usize::from(w);
            let height = usize::from(h);
            let mut frames = Vec::with_capacity(4);
            for side in 0..4usize {
                let base_color = if side % 2 == 0 { 2u8 } else { 3u8 };
                let mut pixels = vec![None; width * height];
                for y in 0..height {
                    let color = if y >= height.saturating_sub(3 << zoom_idx) {
                        4u8
                    } else {
                        base_color
                    };
                    for x in 0..width {
                        pixels[y * width + x] = Some(color);
                    }
                }
                frames.push(LegacySprFrame {
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                    flags: 0,
                    pixels,
                });
            }
            let spr_id = pat_id + [1536u16, 1792, 2048][zoom_idx];
            let spr = LegacySprChunk {
                id: spr_id,
                label: format!("Open Base Wall Pattern {pat_id} Z{zoom_idx}"),
                version: 503,
                default_palette: 1,
                big_endian: false,
                frames,
            };
            chunks.push(ChunkData {
                tag: *b"SPR#",
                id: spr_id,
                flags: IFF_CONVERTED_FLAG,
                label: spr.label.clone(),
                data: encode_legacy_spr(&spr).map_err(|e| e.to_string())?,
            });
        }
    }

    encode_iff_with_rsmp(&chunks).map_err(|e| e.to_string())
}

/// How many pixels up from a wall column's foot the archway of a doorway's wall (style 3) leaves
/// open, for column `x` of a `width`-wide edge whose standing wall is `wall_h` pixels tall: the
/// middle half of the edge, three quarters of the wall high, its top rounded into a half circle.
fn archway_opening(x: usize, width: usize, wall_h: usize) -> usize {
    let (left, right) = (width / 4, width - width / 4);
    if x < left || x >= right {
        return 0;
    }
    let half = (right - left) as f32 / 2.0;
    let from_middle = (x as f32 + 0.5 - (left as f32 + half)) / half;
    let rise = (1.0 - from_middle * from_middle).max(0.0).sqrt();
    let jambs = wall_h as f32 * 0.75 - half;
    (jambs + rise * half).round().max(0.0) as usize
}

/// Generates a clean-room procedural 35×41 portrait bitmap for a starter Sim
/// so the live HUD household strip renders distinct, recognizable Sim portraits
/// without any commercial BMP assets.
pub(crate) fn procedural_sim_portrait(sim_index: usize) -> Image {
    let w = 35usize;
    let h = 41usize;
    let (bg, shirt, hair, skin) = match sim_index % 4 {
        0 => (
            [38u8, 66, 108],
            [62u8, 134, 196],
            [78u8, 52, 34],
            [232u8, 192, 162],
        ),
        1 => (
            [42u8, 78, 86],
            [186u8, 88, 112],
            [44u8, 36, 48],
            [218u8, 174, 144],
        ),
        2 => (
            [54u8, 66, 98],
            [72u8, 158, 102],
            [148u8, 96, 48],
            [238u8, 202, 174],
        ),
        _ => (
            [64u8, 56, 94],
            [176u8, 136, 58],
            [62u8, 44, 32],
            [192u8, 146, 114],
        ),
    };
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let dx = x as i32 - 17;
            let dy_head = y as i32 - 15;
            let in_head = dx * dx * 10 + dy_head * dy_head * 8 <= 680;
            let in_hair = in_head && (y < 12 || (y < 17 && dx.abs() > 5));
            let in_shoulders = y >= 25 && dx.abs() <= (11 + (y as i32 - 25) / 2).min(15);
            let is_eye = y == 15 && (dx == -3 || dx == 3);
            let is_smile = y == 20 && (-2..=2).contains(&dx);
            let rgb = if is_eye {
                [26, 30, 38]
            } else if is_smile {
                [168, 86, 86]
            } else if in_hair {
                hair
            } else if in_head {
                skin
            } else if in_shoulders {
                shirt
            } else {
                bg
            };
            let p = (y * w + x) * 4;
            rgba[p] = rgb[0];
            rgba[p + 1] = rgb[1];
            rgba[p + 2] = rgb[2];
            rgba[p + 3] = 255;
        }
    }
    Image {
        width: w as u32,
        height: h as u32,
        rgba,
    }
}

/// Screen-space facing direction for a clean-room procedural `open-pack/` Sim,
/// derived directly from projecting the VM's movement step vector through the
/// active [`Camera`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenSimFacing {
    /// Facing straight toward the viewer (`screen_dx == 0, screen_dy > 0`).
    Front,
    /// Facing toward the viewer and screen-left (`screen_dx < 0, screen_dy >= 0`).
    FrontLeft,
    /// Facing toward the viewer and screen-right (`screen_dx > 0, screen_dy >= 0`).
    FrontRight,
    /// Facing away from the viewer and screen-left (`screen_dx < 0, screen_dy < 0`).
    BackLeft,
    /// Facing away from the viewer and screen-right (`screen_dx > 0, screen_dy < 0`).
    BackRight,
    /// Facing straight away from the viewer (`screen_dx == 0, screen_dy < 0`).
    Back,
}

impl OpenSimFacing {
    /// Horizontal screen-space facing bias: `-1` (left), `0` (centered), `+1` (right).
    pub const fn screen_x_sign(self) -> i32 {
        match self {
            Self::FrontLeft | Self::BackLeft => -1,
            Self::FrontRight | Self::BackRight => 1,
            Self::Front | Self::Back => 0,
        }
    }

    /// Whether the Sim is facing away from the viewer (`screen_dy < 0`).
    pub const fn is_away(self) -> bool {
        matches!(self, Self::Back | Self::BackLeft | Self::BackRight)
    }
}

/// Computes the exact screen-space [`OpenSimFacing`] for VM facing `facing`
/// (`0..8`, matching `sims-vm/src/routing/slot.rs::step`) under `camera`.
pub fn open_pack_sim_facing(camera: &Camera, facing: i16) -> OpenSimFacing {
    // VM step table (`0x4222bc`, `sims-vm/src/routing/slot.rs:475`):
    let [dx, dy] = match facing.rem_euclid(8) {
        0 => [-1, 0],
        1 => [-1, 1],
        2 => [0, 1],
        3 => [1, 1],
        4 => [1, 0],
        5 => [1, -1],
        6 => [0, -1],
        _ => [-1, -1],
    };
    let origin = [32 * 16, 32 * 16];
    let p0 = camera.project_fine(camera.rotate_fine(origin), 1, 0);
    let p1 = camera.project_fine(
        camera.rotate_fine([origin[0] + dx * 16, origin[1] + dy * 16]),
        1,
        0,
    );
    let sdx = p1[0] - p0[0];
    let sdy = p1[1] - p0[1];
    match (sdx.signum(), sdy.signum()) {
        (0, 1) | (0, 0) => OpenSimFacing::Front,
        (-1, 1) | (-1, 0) => OpenSimFacing::FrontLeft,
        (1, 1) | (1, 0) => OpenSimFacing::FrontRight,
        (-1, -1) => OpenSimFacing::BackLeft,
        (1, -1) => OpenSimFacing::BackRight,
        _ => OpenSimFacing::Back,
    }
}

/// Projects an `open-pack/` Sim's fine world position `[x, y, level]` to screen
/// pixels and its matching [`Depth`] anchor using a caller-owned [`Depth`]
/// table so per-frame Sim rendering computes depth tables once per draw.
fn project_open_pack_sim_with_depth(
    camera: &Camera,
    lot_shape: &RenderLot,
    depth_table: &Depth,
    pos: [i32; 3],
) -> ([i32; 2], Anchor) {
    let [x, y, level] = pos;
    let altitude = lot_shape.altitude_at([x, y]);
    let elevation_near_px = (altitude * 16.0).round() as i32;
    let rotated = camera.rotate_fine([x, y]);
    let screen = camera.project_fine(rotated, level, elevation_near_px);
    let anchor = depth_table.anchor(screen[1], altitude, level);
    (screen, anchor)
}

/// Projects an `open-pack/` Sim's fine world position `[x, y, level]` to screen
/// pixels and its matching [`Depth`] anchor using terrain steps (`altitude_at`)
/// converted to near-zoom pixels (`steps * 16`) for [`Camera::project_fine`]
/// and passed directly in terrain steps to [`Depth::anchor`].
pub fn project_open_pack_sim(
    camera: &Camera,
    lot_shape: &RenderLot,
    pos: [i32; 3],
) -> ([i32; 2], Anchor) {
    let depth_table = Depth::new(camera);
    project_open_pack_sim_with_depth(camera, lot_shape, &depth_table, pos)
}

/// Draws clean-room directional 2D procedural Sims (and a crisp green diamond
/// plumb bob above the selected Sim) into `canvas` for standalone `open-pack/`
/// lots where no commercial 3D `.skn`/`.cmx` character meshes exist.
///
/// Writes `canvas.color`, `canvas.depth`, and object picking IDs so Sims are
/// visibly rendered at all rotations and zooms, depth-occluded by nearer
/// walls/furniture, and clickable/selectable via `Game::click`.
pub(crate) fn draw_open_pack_sims(
    world: &World,
    lot_shape: &RenderLot,
    camera: &Camera,
    viewport: (u32, u32),
    canvas: &mut Canvas,
    written_rects: &mut Vec<sims_render::canvas::Rect>,
) {
    let vp_w = i32::try_from(viewport.0)
        .unwrap_or(i32::MAX)
        .min(canvas.width as i32);
    let vp_h = i32::try_from(viewport.1)
        .unwrap_or(i32::MAX)
        .min(canvas.height as i32);
    if vp_w <= 0 || vp_h <= 0 {
        return;
    }

    let zoom_idx = camera.zoom.index();
    let active_level = camera.level;
    let selected_id = world.selected();
    let depth_table = Depth::new(camera);

    struct VisibleOpenSim {
        id: u16,
        guid: u32,
        facing: OpenSimFacing,
        screen: [i32; 2],
        anchor: Anchor,
    }

    // Collect visible Sims sorted back-to-front by screen Y so nearer Sims draw cleanly over farther ones.
    let mut sims: Vec<VisibleOpenSim> = Vec::new();
    for (&id, obj) in &world.objects {
        if obj.person.is_none() {
            continue;
        }
        let [x, y, level] = obj.position;
        if level != active_level || x < 0 || y < 0 {
            continue;
        }
        let (screen, anchor) =
            project_open_pack_sim_with_depth(camera, lot_shape, &depth_table, [x, y, level]);
        let raw_facing = obj.data.get(1).copied().unwrap_or(0);
        let facing = open_pack_sim_facing(camera, raw_facing);
        sims.push(VisibleOpenSim {
            id,
            guid: obj.guid,
            facing,
            screen,
            anchor,
        });
    }
    sims.sort_by_key(|s| s.screen[1]);

    for VisibleOpenSim {
        id,
        guid,
        facing,
        screen,
        anchor,
    } in sims
    {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;

        canvas.set_id(Some(id));
        draw_procedural_sim_figure(
            guid,
            facing,
            screen,
            zoom_idx,
            vp_w,
            vp_h,
            anchor.depth,
            canvas,
            &mut min_x,
            &mut min_y,
            &mut max_x,
            &mut max_y,
        );
        canvas.set_id(None);

        // Draw green diamond plumb bob above the selected Sim.
        if selected_id == Some(id) {
            let bob_y = (if min_y < i32::MAX {
                min_y - (8 << zoom_idx).min(24)
            } else {
                screen[1] - (42 << zoom_idx).min(96)
            })
            .max(12);
            draw_clean_room_plumb_bob(
                screen[0], bob_y, zoom_idx, vp_w, vp_h, canvas, &mut min_x, &mut min_y, &mut max_x,
                &mut max_y,
            );
        }

        if let Some(drawn_rect) = canvas.drawn(id) {
            min_x = min_x.min(drawn_rect[0]);
            min_y = min_y.min(drawn_rect[1]);
            max_x = max_x.max(drawn_rect[2]);
            max_y = max_y.max(drawn_rect[3]);
        }
        if min_x < max_x && min_y < max_y {
            written_rects.push([min_x.max(0), min_y.max(0), max_x.min(vp_w), max_y.min(vp_h)]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_procedural_sim_figure(
    guid: u32,
    facing: OpenSimFacing,
    screen: [i32; 2],
    zoom_idx: usize,
    vp_w: i32,
    vp_h: i32,
    depth: i32,
    canvas: &mut Canvas,
    min_x: &mut i32,
    min_y: &mut i32,
    max_x: &mut i32,
    max_y: &mut i32,
) {
    let scale = 1i32 << zoom_idx;
    let half_w = 6 * scale;
    let total_w = (half_w * 2 + 1) as usize;
    let total_h = (28 * scale) as usize;
    let (shirt, shirt_hi, shirt_lo, hair, skin, pants) = if guid & 1 == 1 {
        (
            [62u8, 134, 204, 255],
            [92u8, 166, 232, 255],
            [40u8, 92, 150, 255],
            [86u8, 56, 36, 255],
            [236u8, 198, 168, 255],
            [48u8, 66, 98, 255],
        )
    } else {
        (
            [196u8, 86, 114, 255],
            [224u8, 120, 144, 255],
            [142u8, 54, 76, 255],
            [42u8, 34, 48, 255],
            [218u8, 174, 142, 255],
            [56u8, 58, 76, 255],
        )
    };
    let shoe = [38u8, 34, 34, 255];
    let eye = [30u8, 32, 42, 255];
    let shadow = [24u8, 28, 34, 140];

    let mut rgba = vec![0u8; total_w * total_h * 4];
    let cx = half_w;
    let head_r = 3 * scale;
    let head_cy = 4 * scale;
    let torso_top = head_cy + head_r + scale;
    let torso_bot = torso_top + 9 * scale;
    let legs_bot = torso_bot + 8 * scale;
    let feet_bot = (total_h as i32) - scale;

    for y in 0..total_h as i32 {
        for x in 0..total_w as i32 {
            let dx = x - cx;
            let dy_h = y - head_cy;
            let mut px: Option<[u8; 4]> = None;

            // Ground shadow oval under feet.
            let dy_s = y - feet_bot;
            if dy_s.abs() <= scale && dx.abs() <= 5 * scale {
                px = Some(shadow);
            }

            // Two legs + shoes.
            if y >= torso_bot && y <= feet_bot {
                let leg_gap = (scale / 2).max(1);
                let in_left = dx >= -3 * scale && dx <= -leg_gap;
                let in_right = dx >= leg_gap && dx <= 3 * scale;
                if in_left || in_right {
                    px = Some(if y >= legs_bot { shoe } else { pants });
                }
            }

            // Shaded torso + arms.
            if y >= torso_top && y < torso_bot {
                let torso_half = 4 * scale;
                let arm_half = 5 * scale;
                if dx.abs() <= torso_half {
                    px = Some(if dx < -scale {
                        shirt_hi
                    } else if dx > scale {
                        shirt_lo
                    } else {
                        shirt
                    });
                } else if dx.abs() <= arm_half && y >= torso_top + scale && y < torso_bot - scale {
                    px = Some(if y >= torso_bot - 3 * scale {
                        skin
                    } else if dx < 0 {
                        shirt_hi
                    } else {
                        shirt_lo
                    });
                }
            }

            // Neck.
            if y >= head_cy + head_r && y < torso_top && dx.abs() <= scale {
                px = Some(skin);
            }

            // Head, hair crown, and camera-relative directional face/eyes
            // aligned with the Sim's projected screen-space movement vector.
            if dx * dx + dy_h * dy_h <= head_r * head_r {
                let sx = facing.screen_x_sign();
                let mut c = match facing {
                    OpenSimFacing::Back => hair,
                    OpenSimFacing::BackLeft => {
                        if dy_h > 0 && dx <= -scale {
                            skin
                        } else {
                            hair
                        }
                    }
                    OpenSimFacing::BackRight => {
                        if dy_h > 0 && dx >= scale {
                            skin
                        } else {
                            hair
                        }
                    }
                    OpenSimFacing::Front | OpenSimFacing::FrontLeft | OpenSimFacing::FrontRight => {
                        if dy_h <= -scale {
                            hair
                        } else {
                            skin
                        }
                    }
                };
                if !facing.is_away() && dy_h == 0 {
                    let eye_shift = sx * scale;
                    let ex = dx - eye_shift;
                    if ex == -scale || ex == scale {
                        c = eye;
                    }
                }
                px = Some(c);
            }

            if let Some(c) = px {
                let p = (y as usize * total_w + x as usize) * 4;
                rgba[p..p + 4].copy_from_slice(&c);
            }
        }
    }

    let ox = screen[0] - half_w;
    let oy = screen[1] - (total_h as i32) + scale;
    if ox >= vp_w || oy >= vp_h || ox + total_w as i32 <= 0 || oy + total_h as i32 <= 0 {
        return;
    }
    let clipped_h = (vp_h - oy).min(total_h as i32);
    if clipped_h <= 0 {
        return;
    }
    let draw_h = clipped_h as usize;
    let img = CanvasImage {
        width: total_w,
        height: draw_h,
        rgba: if draw_h < total_h {
            rgba[..total_w * draw_h * 4].to_vec()
        } else {
            rgba
        },
        depth: None,
    };
    canvas.draw(&img, [ox, oy], false, |_, _, _| depth);
    *min_x = (*min_x).min(ox);
    *min_y = (*min_y).min(oy);
    *max_x = (*max_x).max(ox + total_w as i32);
    *max_y = (*max_y).max(oy + clipped_h);
}

#[allow(clippy::too_many_arguments)]
fn draw_clean_room_plumb_bob(
    cx: i32,
    cy: i32,
    zoom_idx: usize,
    vp_w: i32,
    vp_h: i32,
    canvas: &mut Canvas,
    min_x: &mut i32,
    min_y: &mut i32,
    max_x: &mut i32,
    max_y: &mut i32,
) {
    let rx = (3 << zoom_idx).min(10);
    let ry = (6 << zoom_idx).min(18);
    for dy in -ry..=ry {
        let y = cy + dy;
        if y < 0 || y >= vp_h {
            continue;
        }
        let span = rx * (ry - dy.abs()) / ry.max(1);
        for dx in -span..=span {
            let x = cx + dx;
            if x < 0 || x >= vp_w {
                continue;
            }
            let rgb = if dx < 0 {
                [96, 244, 126]
            } else {
                [42, 186, 74]
            };
            canvas.plot_color(x, y, rgb);
            *min_x = (*min_x).min(x);
            *min_y = (*min_y).min(y);
            *max_x = (*max_x).max(x + 1);
            *max_y = (*max_y).max(y + 1);
        }
    }
}

#[cfg(test)]
mod image_cache_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    const UNBOUNDED: usize = usize::MAX;

    fn open_pack_fingerprint(dir: &Path) -> Option<[u8; 32]> {
        open_pack_snapshot(dir).map(|snapshot| snapshot.key)
    }

    fn shipped_pack() -> PathBuf {
        discover_open_pack_dir().expect("the repository's open-pack/ is found")
    }

    fn copy_tree(from: &Path, to: &Path) {
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                std::fs::create_dir(&target).unwrap();
                copy_tree(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
    }

    /// A self-cleaning copy of the shipped pack.
    fn copy_of_shipped_pack() -> OpenPackStagingDir {
        let dir = OpenPackStagingDir::create().unwrap();
        copy_tree(&shipped_pack(), dir.path());
        dir
    }

    /// A self-cleaning directory holding one small file (enough for a
    /// fingerprint; not a pack that compiles).
    fn tiny_tree(contents: &[u8]) -> OpenPackStagingDir {
        let dir = OpenPackStagingDir::create().unwrap();
        std::fs::write(dir.path().join("data.txt"), contents).unwrap();
        dir
    }

    /// Every file under `root`, by relative path.
    fn tree_files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let rel = path.strip_prefix(root).unwrap().to_path_buf();
                    out.insert(rel, std::fs::read(&path).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    /// Every directory under `root`, by relative path.
    fn tree_dirs(root: &Path) -> Vec<PathBuf> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    out.push(path.strip_prefix(root).unwrap().to_path_buf());
                    walk(root, &path, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }

    fn fake_image(lot_number: i32) -> OpenPackImage {
        OpenPackImage {
            files: Vec::new(),
            house_path: PathBuf::from("House01.iff"),
            pack_name: "fake".into(),
            lot_number,
            sounds_wav: BTreeMap::new(),
            starter_sims: Vec::new(),
        }
    }

    fn counted<'a>(
        count: &'a AtomicUsize,
        build: impl Fn(&Path) -> Result<OpenPackImage, String> + 'a,
    ) -> impl Fn(&Path) -> Result<OpenPackImage, String> + 'a {
        move |dir| {
            count.fetch_add(1, Ordering::SeqCst);
            build(dir)
        }
    }

    fn set_mtime(path: &Path, mtime: std::time::SystemTime) {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    #[test]
    fn the_fingerprint_follows_contents_not_sizes_or_timestamps() {
        let pack = copy_of_shipped_pack();
        let root = pack.path();
        let original = open_pack_fingerprint(root).expect("the shipped pack is fingerprinted");
        assert_eq!(open_pack_fingerprint(root), Some(original), "stable");

        // A same-length edit with the modification time put back.
        let file = root.join("starter-house.toml");
        let bytes = std::fs::read(&file).unwrap();
        let mtime = std::fs::metadata(&file).unwrap().modified().unwrap();
        let mut edited = bytes.clone();
        let last = edited.len() - 1;
        edited[last] ^= 0x01;
        std::fs::write(&file, &edited).unwrap();
        set_mtime(&file, mtime);
        assert_eq!(std::fs::metadata(&file).unwrap().len(), bytes.len() as u64);
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), mtime);
        assert_ne!(open_pack_fingerprint(root), Some(original));

        // Put back, the tree fingerprints as before.
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(open_pack_fingerprint(root), Some(original));

        // A new file, a new empty directory, a rename and a nested edit each change it.
        let extra = root.join("objects").join("extra.antics");
        std::fs::write(&extra, b"").unwrap();
        assert_ne!(open_pack_fingerprint(root), Some(original));
        std::fs::remove_file(&extra).unwrap();
        assert_eq!(open_pack_fingerprint(root), Some(original));

        let empty = root.join("objects").join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_ne!(open_pack_fingerprint(root), Some(original));
        std::fs::remove_dir(&empty).unwrap();
        assert_eq!(open_pack_fingerprint(root), Some(original));

        let helpers = root.join("common").join("helpers.antics");
        let moved = root.join("common").join("helpers2.antics");
        std::fs::rename(&helpers, &moved).unwrap();
        assert_ne!(open_pack_fingerprint(root), Some(original));
        std::fs::rename(&moved, &helpers).unwrap();
        assert_eq!(open_pack_fingerprint(root), Some(original));

        let nested = root.join("objects").join("open-tv.antics");
        let nested_bytes = std::fs::read(&nested).unwrap();
        let mut nested_edit = nested_bytes.clone();
        nested_edit.push(b'\n');
        std::fs::write(&nested, &nested_edit).unwrap();
        assert_ne!(open_pack_fingerprint(root), Some(original));
        std::fs::write(&nested, &nested_bytes).unwrap();
        assert_eq!(open_pack_fingerprint(root), Some(original));
    }

    #[test]
    fn identical_trees_in_different_places_fingerprint_apart() {
        let a = tiny_tree(b"same");
        let b = tiny_tree(b"same");
        let fa = open_pack_fingerprint(a.path()).unwrap();
        let fb = open_pack_fingerprint(b.path()).unwrap();
        assert_ne!(fa, fb, "the pack's path is part of the key");
    }

    #[test]
    fn a_missing_or_non_directory_pack_has_no_fingerprint() {
        let dir = tiny_tree(b"x");
        assert_eq!(open_pack_fingerprint(&dir.path().join("missing")), None);
        assert_eq!(open_pack_fingerprint(&dir.path().join("data.txt")), None);
        assert_eq!(open_pack_fingerprint(Path::new("/")), None, "no name");
    }

    #[cfg(unix)]
    #[test]
    fn a_tree_with_a_symlink_has_no_fingerprint() {
        let dir = tiny_tree(b"x");
        assert!(open_pack_fingerprint(dir.path()).is_some());

        // A symlinked file inside the tree.
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(dir.path().join("data.txt"), &link).unwrap();
        assert_eq!(open_pack_fingerprint(dir.path()), None);
        std::fs::remove_file(&link).unwrap();

        // A symlinked directory inside the tree, even one pointing back inside it.
        std::fs::create_dir(dir.path().join("real")).unwrap();
        let dir_link = dir.path().join("objects");
        std::os::unix::fs::symlink(dir.path().join("real"), &dir_link).unwrap();
        assert_eq!(open_pack_fingerprint(dir.path()), None);
        std::fs::remove_file(&dir_link).unwrap();
        assert!(open_pack_fingerprint(dir.path()).is_some());

        // The pack directory itself reached through a symlink.
        let outer = OpenPackStagingDir::create().unwrap();
        let pack_link = outer.path().join("pack");
        std::os::unix::fs::symlink(dir.path(), &pack_link).unwrap();
        assert_eq!(open_pack_fingerprint(&pack_link), None);
    }

    #[test]
    fn an_unchanged_pack_compiles_once_and_stages_identical_independent_trees() {
        let pack = copy_of_shipped_pack();
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let first = cache
            .get_or_build(pack.path(), counted(&builds, build_open_pack_image))
            .unwrap();
        let second = cache
            .get_or_build(pack.path(), counted(&builds, build_open_pack_image))
            .unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 1, "the second open hits");
        assert!(Arc::ptr_eq(&first, &second));

        let a = stage_open_pack_image(pack.path(), &first).unwrap();
        let b = stage_open_pack_image(pack.path(), &second).unwrap();
        assert_ne!(a.staging_dir.path(), b.staging_dir.path());

        // Byte-identical to a fresh, uncached compile and stage.
        let fresh_image = build_open_pack_image(pack.path()).unwrap();
        let fresh = stage_open_pack_image(pack.path(), &fresh_image).unwrap();
        let fresh_files = tree_files(fresh.staging_dir.path());
        assert!(fresh_files.len() > 10, "{fresh_files:?}");
        for staged in [&a, &b] {
            assert_eq!(tree_files(staged.staging_dir.path()), fresh_files);
            assert_eq!(
                tree_dirs(staged.staging_dir.path()),
                tree_dirs(fresh.staging_dir.path())
            );
            assert_eq!(
                staged.house_path.strip_prefix(staged.staging_dir.path()),
                fresh.house_path.strip_prefix(fresh.staging_dir.path())
            );
            assert!(staged.house_path.is_file());
            assert_eq!(staged.save_slot, fresh.save_slot);
            assert_eq!(staged.sounds_wav, fresh.sounds_wav);
            assert_eq!(staged.starter_sims, fresh.starter_sims);
        }

        // Each staging directory is its own: dropping one leaves the other whole.
        let b_root = b.staging_dir.path().to_path_buf();
        let a_root = a.staging_dir.path().to_path_buf();
        drop(a);
        assert!(!a_root.exists());
        assert_eq!(tree_files(&b_root), fresh_files);
    }

    #[test]
    fn an_edited_pack_compiles_fresh_and_its_old_contents_still_hit() {
        let pack = copy_of_shipped_pack();
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let house = pack.path().join("starter-house.toml");
        let original = std::fs::read_to_string(&house).unwrap();
        assert!(original.contains("lot_number = 1"));

        let before = cache
            .get_or_build(pack.path(), counted(&builds, build_open_pack_image))
            .unwrap();
        assert_eq!(before.lot_number, 1);

        std::fs::write(&house, original.replace("lot_number = 1", "lot_number = 2")).unwrap();
        let after = cache
            .get_or_build(pack.path(), counted(&builds, build_open_pack_image))
            .unwrap();
        assert_eq!(builds.load(Ordering::SeqCst), 2, "the edit misses");
        assert_eq!(after.lot_number, 2);
        let staged = stage_open_pack_image(pack.path(), &after).unwrap();
        assert!(staged.house_path.ends_with("House02.iff"));

        std::fs::write(&house, &original).unwrap();
        let reverted = cache
            .get_or_build(pack.path(), counted(&builds, build_open_pack_image))
            .unwrap();
        assert_eq!(
            builds.load(Ordering::SeqCst),
            2,
            "the original contents hit"
        );
        assert!(Arc::ptr_eq(&before, &reverted));
    }

    #[test]
    fn concurrent_opens_of_one_pack_build_it_once() {
        let dir = tiny_tree(b"x");
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let images: Vec<Arc<OpenPackImage>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        cache
                            .get_or_build(
                                dir.path(),
                                counted(&builds, |_| {
                                    std::thread::sleep(std::time::Duration::from_millis(50));
                                    Ok(fake_image(1))
                                }),
                            )
                            .unwrap()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        assert!(images.iter().all(|i| Arc::ptr_eq(i, &images[0])));
    }

    #[test]
    fn failed_and_panicked_builds_are_not_kept() {
        let dir = tiny_tree(b"x");
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let err = cache
            .get_or_build(dir.path(), counted(&builds, |_| Err("boom".into())))
            .err();
        assert_eq!(err.as_deref(), Some("boom"));

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = cache.get_or_build(dir.path(), counted(&builds, |_| panic!("build panicked")));
        }));
        assert!(panicked.is_err());

        let ok = cache
            .get_or_build(dir.path(), counted(&builds, |_| Ok(fake_image(7))))
            .unwrap();
        assert_eq!(ok.lot_number, 7);
        let again = cache
            .get_or_build(dir.path(), counted(&builds, |_| Ok(fake_image(8))))
            .unwrap();
        assert_eq!(again.lot_number, 7, "the first successful build is kept");
        // The failed open built twice: its snapshot, then the pack itself
        // for an error that names it.
        assert_eq!(builds.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn a_build_compiles_the_fingerprinted_bytes_even_if_the_pack_changes_meanwhile() {
        let dir = tiny_tree(b"1");
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let file = dir.path().join("data.txt");
        // The build sees a private copy under the pack's own name, holding
        // the bytes that were fingerprinted, while the pack is edited and
        // reverted under it (the edit-and-revert a before/after check misses).
        let lot_of = |root: &Path| -> i32 {
            std::str::from_utf8(&std::fs::read(root.join("data.txt")).unwrap())
                .unwrap()
                .parse()
                .unwrap()
        };
        let first = cache
            .get_or_build(
                dir.path(),
                counted(&builds, |root| {
                    assert_ne!(root, dir.path());
                    assert_eq!(root.file_name(), dir.path().file_name());
                    std::fs::write(&file, b"2").unwrap();
                    let lot = lot_of(root);
                    std::fs::write(&file, b"1").unwrap();
                    Ok(fake_image(lot))
                }),
            )
            .unwrap();
        assert_eq!(first.lot_number, 1, "built from the fingerprinted bytes");

        let hit = cache
            .get_or_build(
                dir.path(),
                counted(&builds, |root| Ok(fake_image(lot_of(root)))),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&first, &hit));
        std::fs::write(&file, b"2").unwrap();
        let edited = cache
            .get_or_build(
                dir.path(),
                counted(&builds, |root| Ok(fake_image(lot_of(root)))),
            )
            .unwrap();
        assert_eq!(edited.lot_number, 2);
        assert_eq!(builds.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_pack_with_dependencies_is_never_cached() {
        let outer = OpenPackStagingDir::create().unwrap();
        let pack = outer.path().join("pack");
        let shared = outer.path().join("shared");
        std::fs::create_dir(&pack).unwrap();
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(
            pack.join("pack.toml"),
            "[pack]\nname = \"pack\"\n\n[dependencies]\nshared = \"../shared\"\n",
        )
        .unwrap();
        assert_eq!(open_pack_fingerprint(&pack), None);
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        for _ in 0..2 {
            cache
                .get_or_build(
                    &pack,
                    counted(&builds, |root| {
                        assert_eq!(root, pack.as_path(), "built in place");
                        Ok(fake_image(0))
                    }),
                )
                .unwrap();
        }
        assert_eq!(builds.load(Ordering::SeqCst), 2);

        // A dependency that cannot be resolved also leaves it uncached.
        std::fs::write(
            pack.join("pack.toml"),
            "[pack]\nname = \"pack\"\n\n[dependencies]\nshared = \"../missing\"\n",
        )
        .unwrap();
        assert_eq!(open_pack_fingerprint(&pack), None);

        // Without dependencies the same tree is cached.
        std::fs::write(pack.join("pack.toml"), "[pack]\nname = \"pack\"\n").unwrap();
        assert!(open_pack_fingerprint(&pack).is_some());
    }

    #[test]
    fn an_oversized_tree_has_no_fingerprint() {
        let dir = tiny_tree(b"x");
        let big = std::fs::File::create(dir.path().join("big.bin")).unwrap();
        // Sparse on the file systems CI uses; never read, since the size is
        // checked from the listing first.
        big.set_len(FINGERPRINT_MAX_BYTES + 1).unwrap();
        drop(big);
        assert_eq!(open_pack_fingerprint(dir.path()), None);
        std::fs::remove_file(dir.path().join("big.bin")).unwrap();
        assert!(open_pack_fingerprint(dir.path()).is_some());
    }

    #[test]
    fn the_byte_budget_bounds_what_is_kept() {
        let image_of = |bytes: usize| OpenPackImage {
            files: vec![(PathBuf::new(), vec![0; bytes])],
            ..fake_image(0)
        };
        let a = tiny_tree(b"a");
        let b = tiny_tree(b"b");
        let c = tiny_tree(b"c");
        let cache = OpenPackImageCache::new(8, 100);
        let builds = AtomicUsize::new(0);
        let open = |dir: &OpenPackStagingDir, bytes: usize| {
            cache
                .get_or_build(dir.path(), counted(&builds, |_| Ok(image_of(bytes))))
                .unwrap();
        };
        // Larger than the whole budget: returned, never kept.
        open(&a, 101);
        open(&a, 101);
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        // 60 + 60 is over the budget, so the older image goes.
        open(&b, 60);
        open(&c, 60);
        assert_eq!(builds.load(Ordering::SeqCst), 4);
        open(&c, 60);
        assert_eq!(builds.load(Ordering::SeqCst), 4, "the newer one is kept");
        open(&b, 60);
        assert_eq!(
            builds.load(Ordering::SeqCst),
            5,
            "the older one was evicted"
        );
    }

    #[test]
    fn a_compiling_pack_is_never_evicted() {
        let a = tiny_tree(b"a");
        let others: Vec<OpenPackStagingDir> = (0..4).map(|i| tiny_tree(&[i])).collect();
        let cache = OpenPackImageCache::new(1, UNBOUNDED);
        let builds_a = AtomicUsize::new(0);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                cache
                    .get_or_build(
                        a.path(),
                        counted(&builds_a, |_| {
                            started_tx.send(()).unwrap();
                            release_rx.lock().unwrap().recv().unwrap();
                            Ok(fake_image(1))
                        }),
                    )
                    .unwrap()
            });
            started_rx.recv().unwrap();
            // Four other packs pass through a one-slot cache while `a` compiles.
            for other in &others {
                cache
                    .get_or_build(other.path(), |_| Ok(fake_image(0)))
                    .unwrap();
            }
            let second = scope.spawn(|| {
                cache
                    .get_or_build(a.path(), counted(&builds_a, |_| Ok(fake_image(2))))
                    .unwrap()
            });
            release_tx.send(()).unwrap();
            let first = first.join().unwrap();
            let second = second.join().unwrap();
            assert!(Arc::ptr_eq(&first, &second), "the second open waited");
        });
        assert_eq!(builds_a.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_cache_evicts_the_least_recently_used_pack() {
        let a = tiny_tree(b"a");
        let b = tiny_tree(b"b");
        let c = tiny_tree(b"c");
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        let open = |dir: &OpenPackStagingDir| {
            cache
                .get_or_build(dir.path(), counted(&builds, |_| Ok(fake_image(0))))
                .unwrap();
        };
        open(&a);
        open(&b);
        open(&a); // hit; `b` is now least recently used
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        open(&c); // evicts `b`
        assert_eq!(builds.load(Ordering::SeqCst), 3);
        open(&a); // still cached
        assert_eq!(builds.load(Ordering::SeqCst), 3);
        open(&b); // rebuilt
        assert_eq!(builds.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn an_unfingerprintable_pack_is_built_every_time() {
        let dir = tiny_tree(b"x");
        let missing = dir.path().join("missing");
        let cache = OpenPackImageCache::new(2, UNBOUNDED);
        let builds = AtomicUsize::new(0);
        for _ in 0..2 {
            cache
                .get_or_build(&missing, counted(&builds, |_| Ok(fake_image(0))))
                .unwrap();
        }
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        assert!(cache.slots.lock().unwrap().is_empty());
    }
}
