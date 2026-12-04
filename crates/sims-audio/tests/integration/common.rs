//! Helpers shared by the `sims-audio` integration tests: the install that
//! `SIMS_INSTALL` names, and its sound files and modules read once per run;
//! constant samples and WAVE files; and playing an event. No game data.

use sims_audio::files::SoundFiles;
use sims_audio::fsc::Score;
use sims_audio::module::Module;
use sims_audio::player::{Player, RATE, Samples, Sources};
use sims_audio::{Pcm, SoundEvent};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The install `SIMS_INSTALL` names, or None (saying which test skips)
/// when it is not set.
pub fn install(skipping: &str) -> Option<PathBuf> {
    match std::env::var_os("SIMS_INSTALL") {
        Some(path) => Some(PathBuf::from(path)),
        None => {
            eprintln!("SIMS_INSTALL is not set; skipping {skipping}");
            None
        }
    }
}

/// `SoundFiles::scan(root)` for the install, scanned once per run and
/// cloned for each caller. No test changes the install.
pub fn sound_files(root: &Path) -> SoundFiles {
    static FILES: OnceLock<SoundFiles> = OnceLock::new();
    let files = FILES.get_or_init(|| SoundFiles::scan(root).unwrap());
    assert_eq!(files.root, root, "sound_files serves one install per run");
    files.clone()
}

/// `Module::load_all` over [`sound_files`], loaded once per run and cloned
/// for each caller.
pub fn modules(root: &Path) -> Vec<Module> {
    static MODULES: OnceLock<(PathBuf, Vec<Module>)> = OnceLock::new();
    let (loaded_from, modules) = MODULES.get_or_init(|| {
        (
            root.to_path_buf(),
            Module::load_all(&sound_files(root)).unwrap(),
        )
    });
    assert_eq!(loaded_from, root, "modules serves one install per run");
    modules.clone()
}

/// A version 7 score whose one cell row is all zeros and names no sample
/// (`NONE`), for tests that want no ambience cell sounding.
pub fn empty_score() -> Score {
    Score::parse(
        b"version 7\n#\tvol\tpri\n\
          \t1024\t0\t0\t0\t1\t1\t60\t2\t1\t1\t0\t0\t0\t0\n\
          #\tvol\n\
          \t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\tNONE\n",
    )
    .unwrap()
}

/// `frames` frames of the one value `value`, mono, at the player's rate.
pub fn constant(value: i16, frames: usize) -> Pcm {
    Pcm {
        rate: RATE,
        channels: 1,
        samples: vec![value; frames],
    }
}

/// Hands `player` the event that plays `name` for `object`, asking
/// `sources` about the lot.
pub fn handle_play<S: Samples>(
    player: &mut Player<S>,
    object: u32,
    name: &str,
    sources: &dyn Sources,
) {
    player.handle(
        &SoundEvent::Play {
            object,
            name: name.into(),
        },
        sources,
    );
}

/// A 16-bit PCM RIFF WAVE file of `frames` frames whose every sample is
/// `sample`, so tests can inspect exact gain scaling, fades and track
/// transitions without external assets.
pub fn make_wav(rate: u32, channels: u16, frames: usize, sample: i16) -> Vec<u8> {
    let data_bytes = (frames * usize::from(channels) * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    let byte_rate = rate * u32::from(channels) * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    let block_align = channels * 2;
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for _ in 0..(frames * usize::from(channels)) {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}
