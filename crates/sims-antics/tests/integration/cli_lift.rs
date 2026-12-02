//! Integration tests for the stdout-only `sims-antics lift` CLI inspector.
//!
//! Uses only clean-room `open-pack/` and synthetic in-memory `.iff` / `.far`
//! fixtures (zero commercial assets; runs in CI without `SIMS_INSTALL`).

use sims_antics::encode::{encode_bhav, encode_objd};
use sims_antics::ir::{BhavChunk, ObjdChunk};
use sims_antics::{
    EquivOptions, EquivResult, check_bhav_equivalent, compile_antics, compile_pack_dir, package_far,
};
use sims_formats::behavior::Instruction;
use sims_formats::iff::{ChunkData, write as write_iff};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

mod entries;
mod errors;
mod install;
mod install_dispatch;
mod install_roles;
mod raw_and_flags;

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct CleanupDir(PathBuf);

impl CleanupDir {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "sims-antics-cli-lift-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("failed to create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for CleanupDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_pack_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("workspace root")
        .join("open-pack")
}

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_sims-antics")
}

// Collected immediately into a sorted `BTreeSet` for deterministic comparison.
#[allow(clippy::disallowed_methods)]
fn list_dir_entries(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .expect("read_dir")
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn synthetic_bhav_iff(trees: &[BhavChunk]) -> Vec<u8> {
    let chunks: Vec<ChunkData> = trees
        .iter()
        .map(|bhav| ChunkData {
            tag: *b"BHAV",
            id: bhav.id,
            flags: 0,
            label: bhav.label.clone(),
            data: encode_bhav(bhav).expect("encode_bhav"),
        })
        .collect();
    write_iff(&chunks).expect("write_iff")
}

fn one_node_bhav(id: u16, args: u8) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("Callee{id}"),
        format: 0x8002,
        kind: 0,
        args,
        locals: 0,
        revision: 0,
        instructions: vec![Instruction {
            opcode: 2,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0, 0, 0, 0, 0, 5, 0, 7],
        }],
        trailing: Vec::new(),
    }
}

/// A private tree making an inline call to `first` and then to `second`.
fn two_call_bhav(id: u16, first: u16, second: u16) -> BhavChunk {
    BhavChunk {
        id,
        label: format!("Caller{id}"),
        format: 0x8002,
        kind: 0,
        args: 0,
        locals: 0,
        revision: 0,
        instructions: vec![
            Instruction {
                opcode: first,
                on_true: 1,
                on_false: 0xFF,
                operands: [1, 0, 2, 0, 3, 0, 4, 0],
            },
            Instruction {
                opcode: second,
                on_true: 0xFE,
                on_false: 0xFF,
                operands: [5, 0, 0, 0, 0, 0, 0, 0],
            },
        ],
        trailing: Vec::new(),
    }
}

/// A synthetic install: `Global.iff` (300: 4 args, 301: 6 args), a `TestGlobals.iff`
/// semi-global (8192: 1 arg), and `Objects/Test.far!Thing.iff` linking to it with
/// callers 4096 (300 then 8192), 4097 (301), and 4098 (302, absent from `Global.iff`).
struct SyntheticInstall {
    _dir: CleanupDir,
    root: PathBuf,
}

impl SyntheticInstall {
    fn new() -> Self {
        let dir = CleanupDir::new("synthetic-install");
        let root = dir.path().join("install");
        let game_data = root.join("GameData");
        std::fs::create_dir_all(game_data.join("Global")).expect("mkdir Global");
        std::fs::create_dir_all(game_data.join("Objects")).expect("mkdir Objects");
        std::fs::write(
            game_data.join("Behavior.iff"),
            write_iff(&[]).expect("empty iff"),
        )
        .expect("write Behavior.iff");
        std::fs::write(
            game_data.join("Global").join("Global.iff"),
            synthetic_bhav_iff(&[one_node_bhav(300, 4), one_node_bhav(301, 6)]),
        )
        .expect("write Global.iff");
        std::fs::write(
            game_data.join("Global").join("TestGlobals.iff"),
            synthetic_bhav_iff(&[one_node_bhav(8192, 1)]),
        )
        .expect("write TestGlobals.iff");

        let thing = synthetic_object_iff(Some(b"TestGlobals"));
        let far = package_far(&[("Thing.iff", &thing)]).expect("package far");
        std::fs::write(game_data.join("Objects").join("Test.far"), far).expect("write far");
        // The same trees as a loose object file without a GLOB link.
        std::fs::write(
            game_data.join("Objects").join("Loose.iff"),
            synthetic_object_iff(None),
        )
        .expect("write Loose.iff");
        Self { _dir: dir, root }
    }

    fn far(&self) -> PathBuf {
        self.root.join("GameData").join("Objects").join("Test.far")
    }

    fn global_dir(&self) -> PathBuf {
        self.root.join("GameData").join("Global")
    }
}

static NEXT_GUID: AtomicU32 = AtomicU32::new(0x5EED_0001);

/// An `OBJD` chunk registering an object with a GUID no other fixture uses.
fn objd_chunk() -> ChunkData {
    objd_chunk_with_guid(NEXT_GUID.fetch_add(1, Ordering::Relaxed))
}

fn objd_chunk_with_guid(guid: u32) -> ChunkData {
    let mut words = vec![0u16; 64];
    words[14] = guid as u16;
    words[15] = (guid >> 16) as u16;
    ChunkData {
        tag: *b"OBJD",
        id: 128,
        flags: 0,
        label: "Object".to_owned(),
        data: encode_objd(&ObjdChunk {
            id: 128,
            label: "Object".to_owned(),
            version: 138,
            words,
            trailing_byte: None,
        })
        .expect("encode_objd"),
    }
}

fn bhav_chunk(bhav: &BhavChunk) -> ChunkData {
    ChunkData {
        tag: *b"BHAV",
        id: bhav.id,
        flags: 0,
        label: bhav.label.clone(),
        data: encode_bhav(bhav).expect("encode_bhav"),
    }
}

fn glob_chunk(link: &[u8]) -> ChunkData {
    let mut glob = vec![link.len() as u8];
    glob.extend_from_slice(link);
    ChunkData {
        tag: *b"GLOB",
        id: 128,
        flags: 0,
        label: String::new(),
        data: glob,
    }
}

/// An IFF of `trees`, registered as an object (`OBJD`) when `registered`, with a
/// `GLOB` chunk naming `link` if given.
fn object_iff(trees: &[BhavChunk], registered: bool, link: Option<&[u8]>) -> Vec<u8> {
    let mut chunks: Vec<ChunkData> = trees.iter().map(bhav_chunk).collect();
    if registered {
        chunks.push(objd_chunk());
    }
    if let Some(link) = link {
        chunks.push(glob_chunk(link));
    }
    write_iff(&chunks).expect("write object iff")
}

/// The synthetic registered object's trees (4096..=4098), with a `GLOB` chunk naming
/// `link` if given.
fn synthetic_object_iff(link: Option<&[u8]>) -> Vec<u8> {
    object_iff(
        &[
            two_call_bhav(4096, 300, 8192),
            two_call_bhav(4097, 301, 300),
            two_call_bhav(4098, 302, 300),
        ],
        true,
        link,
    )
}

fn run_lift(args: &[&OsStr]) -> (bool, String, String) {
    let out = Command::new(cli_bin())
        .arg("lift")
        .args(args)
        .output()
        .expect("run lift");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}
