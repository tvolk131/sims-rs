//! Times the player's sample loading and mixing: `sample_bench [seconds]`.
//!
//! Reads the install at `SIMS_INSTALL`, builds the player as the game does
//! (the stations' lists and the ambience scores added), then:
//!
//! 1. sends the events live mode sends on entry and renders `seconds`
//!    (10 by default) in 1,024-frame chunks, printing the total time and
//!    the slowest chunk: a chunk slower than the output ring (about 0.2 s)
//!    is an underrun;
//! 2. plays a footstep event 200 times, a second apart, printing the time;
//! 3. plays every event the sound tables name, a second apart, printing
//!    the time and the bytes the player's caches hold after.
//!
//! It prints a digest of everything rendered, so two builds can be
//! compared for identical output. Build it with `--release`.

// A benchmark times itself; it is no part of the simulation.
#![allow(clippy::disallowed_methods)]

use sims_audio::SoundEvent;
use sims_audio::files::SoundFiles;
use sims_audio::module::Module;
use sims_audio::player::{NoSources, Player, RATE};
use sims_audio::stations::StationLists;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHUNK: usize = 1024;

/// FNV-1a over the samples.
fn digest(hash: &mut u64, samples: &[i16]) {
    for &s in samples {
        for b in s.to_le_bytes() {
            *hash = (*hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
}

fn play(player: &mut Player<Arc<SoundFiles>>, name: &str) {
    player.handle(
        &SoundEvent::Play {
            object: 0,
            name: name.into(),
        },
        &NoSources,
    );
}

/// Every event name the sound tables define, once, in module order.
fn modules_events(files: &SoundFiles) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    Module::load_all(files)
        .expect("load the sound modules")
        .iter()
        .flat_map(|m| m.hot.events.iter().map(|(name, _)| name.clone()))
        .filter(|name| seen.insert(name.to_ascii_lowercase()))
        .collect()
}

fn main() {
    let root = std::env::var_os("SIMS_INSTALL").expect("set SIMS_INSTALL to the install");
    let seconds: usize = std::env::args()
        .nth(1)
        .map_or(10, |s| s.parse().expect("seconds"));
    let files = Arc::new(SoundFiles::scan(std::path::Path::new(&root)).expect("scan the install"));
    let modules = Module::load_all(&files).expect("load the sound modules");
    let lists = StationLists::build(&files);
    let mut player = Player::new(modules, Arc::clone(&files), 1);
    player.add_stations(&lists);
    player.add_scores(&files);
    player.set_global(100, 1);

    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut out = Vec::new();
    let start = Instant::now();
    for name in ["bkground_nhood1", "setambience_backyard", "bkground_live"] {
        play(&mut player, name);
    }
    let mut slowest = Duration::ZERO;
    let mut first = None;
    for _ in 0..seconds * RATE as usize / CHUNK {
        let at = Instant::now();
        player.render_stereo_into(CHUNK, &NoSources, &mut out);
        let took = at.elapsed();
        first.get_or_insert(took);
        slowest = slowest.max(took);
        digest(&mut hash, &out);
    }
    println!(
        "live start + {seconds} s: total {:.1} ms, first chunk {:.1} ms, slowest chunk {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3,
        first.unwrap_or_default().as_secs_f64() * 1e3,
        slowest.as_secs_f64() * 1e3,
    );

    let start = Instant::now();
    for _ in 0..200 {
        play(&mut player, "footstep_soft");
        for _ in 0..RATE as usize / CHUNK {
            player.render_stereo_into(CHUNK, &NoSources, &mut out);
            digest(&mut hash, &out);
        }
    }
    println!(
        "200 footsteps + 200 s: total {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    println!("cached {:.1} MB", player.cached_bytes() as f64 / 1e6);

    let names: Vec<String> = modules_events(&files);
    let start = Instant::now();
    let mut most = 0;
    for name in &names {
        play(&mut player, name);
        for _ in 0..RATE as usize / CHUNK {
            player.render_stereo_into(CHUNK, &NoSources, &mut out);
            digest(&mut hash, &out);
        }
        most = most.max(player.cached_bytes());
    }
    println!(
        "{} events + {} s: total {:.1} ms, cached at most {:.1} MB",
        names.len(),
        names.len(),
        start.elapsed().as_secs_f64() * 1e3,
        most as f64 / 1e6
    );
    println!(
        "faults {}: {:?}",
        player.faults.len(),
        player.faults.first()
    );
    println!("digest {hash:016x}");
}
