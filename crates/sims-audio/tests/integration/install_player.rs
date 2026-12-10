//! Real sound events played end to end into PCM. Needs `SIMS_INSTALL`;
//! skips without it. Pins digests of rendered PCM, no game data.

use sha2::{Digest, Sha256};
use sims_audio::files::SoundFiles;
use sims_audio::player::{NoSources, Player, RATE, Samples, TIMER_FRAMES};
use sims_audio::stations::StationLists;
use sims_audio::{Pcm, SoundEvent};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::common::{constant, empty_score, handle_play};

fn install() -> Option<PathBuf> {
    crate::common::install("the install sound player")
}

fn player(root: &Path, seed: u64) -> Player<SoundFiles> {
    let files = crate::common::sound_files(root);
    let modules = crate::common::modules(root);
    Player::new(modules, files, seed)
}

fn decoded(files: &SoundFiles, path: &str) -> Vec<i16> {
    let pcm = sims_audio::decode::decode(&files.get(path).unwrap().read().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!((pcm.rate, pcm.channels), (RATE, 1), "{path}");
    pcm.samples
}

fn digest(samples: &[i16]) -> String {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The rendered sound is the sample, then silence until the next 40 ms
/// (`2 * TIMER_FRAMES`) `wait_samp` poll (`0x57e468` → `0x57e6bd`) sees it end.
fn assert_plays(out: &[i16], sample: &[i16]) {
    assert!(
        out.len() >= sample.len(),
        "{} < {}",
        out.len(),
        sample.len()
    );
    assert!(
        out[..sample.len()] == *sample,
        "rendered PCM differs from the sample"
    );
    assert!(out[sample.len()..].iter().all(|&s| s == 0));
    assert!(out.len() - sample.len() < 2 * TIMER_FRAMES);
}

#[test]
fn the_registry_grows_to_24593_buckets() {
    // Every patch and track line registers an object (21,809 IDs, three
    // shared by a patch and a track), then every station patch (366
    // more): the unpause walks 24,593 buckets.
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 1);
    let tables = player.registry().len();
    player.add_stations(&StationLists::build(&files));
    let registry = player.registry();
    assert_eq!(
        (tables, registry.len(), registry.buckets()),
        (21_809, 22_175, 24_593)
    );
}

#[test]
fn the_phone_rings() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 1);
    handle_play(&mut player, 7, "Phone_ring", &NoSources);
    let out = player.render_until_idle(10 * RATE as usize, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(player.is_idle());
    assert_plays(&out, &decoded(&files, "sounddata\\phone\\Phone_ring.xa"));
    assert_eq!(
        format!("{} {}", out.len(), digest(&out)),
        "58212 51adedd616813da5986c1e4784386007dc378d9eb0f34a23198d9e0f8d52a4b7"
    );
}

#[test]
fn a_sim_takes_a_soft_footstep() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let footsteps: Vec<(String, Vec<i16>)> = (1..=5)
        .map(|n| format!("sounddata\\footstep\\footstep_soft{n}.xa"))
        .map(|p| {
            let samples = decoded(&files, &p);
            (p, samples)
        })
        .collect();
    let mut chosen = Vec::new();
    for seed in 1..=8 {
        let mut player = player(&root, seed);
        // `SimSpeed` (global 100) at 1: the routine goes on to play.
        player.set_global(100, 1);
        handle_play(&mut player, 3, "footstep_soft", &NoSources);
        let out = player.render_until_idle(5 * RATE as usize, &NoSources);
        assert!(player.faults.is_empty(), "{:?}", player.faults);
        let trimmed = out.len() - out.iter().rev().take_while(|&&s| s == 0).count();
        let Some((path, sample)) = footsteps
            .iter()
            .find(|(_, s)| s.len() >= trimmed && out[..s.len().min(out.len())] == s[..])
        else {
            panic!(
                "seed {seed}: rendered {} frames, not a footstep sample",
                out.len()
            );
        };
        assert_plays(&out, sample);
        chosen.push(format!(
            "{seed}: {} {}",
            path.rsplit('\\').next().unwrap(),
            &digest(&out)[..16]
        ));
    }
    // Each seed picks one of the five samples and plays it unchanged.
    // (The draw indexes the list's not-yet-chosen items, which the sound
    // table's line adds last first, 0x57bab9 -> 0x5803e4; the samples
    // themselves are unchanged.)
    assert_eq!(
        chosen,
        [
            "1: footstep_soft2.xa 14da9114f01d5246",
            "2: footstep_soft5.xa 68cfec99f5a2f3f1",
            "3: footstep_soft5.xa 68cfec99f5a2f3f1",
            "4: footstep_soft5.xa 68cfec99f5a2f3f1",
            "5: footstep_soft3.xa 5752330daf0ac851",
            "6: footstep_soft3.xa 5752330daf0ac851",
            "7: footstep_soft5.xa 68cfec99f5a2f3f1",
            "8: footstep_soft2.xa 14da9114f01d5246",
        ]
    );

    // At `SimSpeed` 2 the routine ends without a note.
    let mut player = player(&root, 1);
    player.set_global(100, 2);
    handle_play(&mut player, 3, "footstep_soft", &NoSources);
    let out = player.render_until_idle(RATE as usize, &NoSources);
    assert!(player.is_idle() && player.faults.is_empty());
    assert!(out.is_empty());
}

/// Hands every patch the same short silent sample, so every event can
/// run without decoding the install.
struct Stub;

impl Samples for Stub {
    fn load(&mut self, _: &str) -> Option<Pcm> {
        Some(constant(0, 200))
    }
}

#[test]
fn every_event_definition_runs_without_a_bad_instruction() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let modules = crate::common::modules(&root);
    // Every definition, module by module: a name several modules define
    // is run once per module, not only as the module that wins.
    let definitions: Vec<(usize, String)> = modules
        .iter()
        .enumerate()
        .flat_map(|(index, m)| m.hot.events.iter().map(move |(n, _)| (index, n.clone())))
        .collect();
    let mut player = Player::new(modules, Stub, 1);
    player.add_stations(&StationLists::build(&files));
    let mut faults: BTreeMap<String, usize> = BTreeMap::new();
    let mut unported: BTreeMap<String, usize> = BTreeMap::new();
    let mut kinds: BTreeMap<i64, usize> = BTreeMap::new();
    let mut still_running = 0;
    for (module, name) in &definitions {
        player.handle(&SoundEvent::StopAll, &NoSources);
        player.faults.clear();
        player.play_from(*module, 1, name, &NoSources);
        player.render(20 * TIMER_FRAMES, &NoSources);
        if !player.is_idle() {
            still_running += 1;
        }
        for fault in &player.faults {
            if let Some(at) = fault.find(" is not one this player plays") {
                let kind = fault[..at].rsplit(' ').next().unwrap();
                *kinds.entry(kind.parse().unwrap()).or_default() += 1;
            }
            if let Some(at) = fault.find(" is not supported") {
                let instruction = fault[..at].rsplit(' ').next().unwrap();
                *unported.entry(instruction.to_owned()).or_default() += 1;
            }
            let kind = [
                ("is not one this player plays", "event of a kind not ported"),
                ("is not supported", "instruction not ported"),
                ("entry point not found", "track entry point not found"),
                ("no track", "event names no track"),
                ("no hit list", "hit list not found"),
                ("the list is empty", "smart list empty"),
                ("no patch", "patch not found"),
            ]
            .iter()
            .find(|(text, _)| fault.contains(text))
            .map_or(fault.as_str(), |(_, kind)| kind);
            *faults.entry(kind.to_owned()).or_default() += 1;
        }
    }
    // No instruction is decoded wrong and none reached is unported. What
    // remains are the files' loose ends (see `install_tables.rs`), 12
    // events with an empty track field (the original's lookup of track 0
    // finds nothing, as here) and the 2 events of kinds not ported:
    // pausing (103) and reloading (104). The 5 ambience modes (52) start
    // and stop scores, none of which this test loads. The 10 tracks whose
    // entry symbol their own HSM file lacks run the routine an earlier
    // module's HSM file names (one symbol map, global track data). Of the
    // 184 events
    // still running after 20 HIT timer ticks (400 ms), 4 change the music
    // mode (36) and start music or a river loop that runs on (`bkground_fade`
    // targets stopped `MainMusicLoop`, where 0x57e059 forces `fade_on` back
    // to 0 so its `waiteq` finishes immediately, as does `Grimreaper_loop_kill`
    // targeting stopped `Grimreaper_loop`); the piano (43) plays notes
    // for ever; the 60 that turn on a television or radio play their
    // station for ever; and 118 more loop (fires, appliances, voices
    // that loop).
    // `trainset_play_large_toot` (track 3027) runs the generic hit list
    // routine (`smart_setlist v1; smart_choose v1; ...`) with v1 0, which
    // points it at its own list (0x57eecb); that is empty, and
    // `smart_choose` stops the track (0x57f198).
    // (`shoo_tub_inside_vox` waits a random time, which the station
    // scripts' draws finish within 20 ticks here; one hot tub voice waits
    // 15 to 95 ticks, which the draws before it leave unfinished. `ltub_running` starts
    // nothing: a later `[Patch]` line registers its track 68262 again as
    // a patch. `playtag_laugh_vox` (track 3928) has only a child hit list
    // (`v1=0, v2=0, v3=0x46b; call 0x103; loop`), so under `NoSources`
    // (gender 0 = adult male) `0x103` returns without waiting and `loop`
    // (`0x57ee33`) legitimately hits our host step limit (`STEPS`).)
    assert_eq!(definitions.len(), 4494);
    assert_eq!((still_running, format!("{unported:?}")), (184, "{}".into()));
    assert_eq!(format!("{kinds:?}"), "{103: 1, 104: 1}");
    assert_eq!(
        format!("{faults:?}"),
        "{\"event names no track\": 14, \"event of a kind not ported\": 2, \
         \"patch not found\": 3, \"smart list empty\": 1, \
         \"track 3928 (sounddata\\\\simsgeneratedhitsource) at 0x29: ran too long without waiting\": 1}"
    );
}

#[test]
fn the_first_module_defining_an_event_name_wins() {
    let Some(root) = install() else { return };
    let modules = crate::common::modules(&root);
    // Names (ignoring case) defined by more than one module, and how many
    // of the shadowed definitions differ from the one that wins.
    let mut first: BTreeMap<String, (usize, &sims_audio::hot::Event)> = BTreeMap::new();
    let mut shadowed = Vec::new();
    let mut differ = 0;
    for (index, module) in modules.iter().enumerate() {
        for (name, event) in &module.hot.events {
            let key = name.to_ascii_lowercase();
            match first.get(&key) {
                Some(&(winner, wins)) => {
                    shadowed.push(format!(
                        "{key}: {} over {}",
                        modules[winner].name, module.name
                    ));
                    if wins != event {
                        differ += 1;
                    }
                }
                None => {
                    first.insert(key, (index, event));
                }
            }
        }
    }
    assert_eq!((shadowed.len(), differ), (13, 5), "{shadowed:#?}");
}

#[test]
fn the_stations_are_built_from_their_directories() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let lists = StationLists::build(&files);
    // Each station's sub lists and patches.
    let counts: Vec<String> = sims_audio::stations::STATIONS
        .iter()
        .map(|&(number, _)| {
            let subs = &lists.hit_lists[&number];
            let patches: usize = subs.iter().map(|s| lists.hit_lists[s].len()).sum();
            format!("{number}:{}/{patches}", subs.len())
        })
        .collect();
    let listing: String = lists
        .hit_lists
        .iter()
        .map(|(id, list)| format!("{id}={list:?}\n"))
        .chain(
            lists
                .patches
                .iter()
                .map(|(id, path)| format!("{id}={path}\n")),
        )
        .collect();
    let digest: String = Sha256::digest(listing.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // Music stations and modes are one directory each; the television
    // stations have a subdirectory per programme.
    assert_eq!(
        counts.join(" "),
        "232:1/7 233:1/5 234:1/5 235:1/5 221:1/4 222:1/6 223:1/5 103100:1/7 103101:1/1 \
         103102:1/7 103104:1/5 103000:9/33 103001:7/22 103002:6/26 103003:7/23 100100:1/5 \
         100102:1/6 100101:1/5 20900:1/8 20901:1/6 20902:1/6 14093:1/8 6100:1/8 65536:1/9 \
         65537:1/5 529:5/20 530:11/60 528:5/18 531:5/16 1586:1/5 1587:1/5 1588:1/5 1589:1/5 \
         1590:1/5"
    );
    assert_eq!(
        digest,
        "75cec23ec070f8669924b6d6a0c8750f38025ee86dc211b0f1c719abb6e73ad2"
    );
}

#[test]
fn a_television_plays_its_station() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 1);
    player.add_stations(&StationLists::build(&files));
    handle_play(&mut player, 5, "tv_action_cheap", &NoSources);
    let out = player.render(2 * RATE as usize, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(out.iter().any(|&s| s != 0));
    assert_eq!(
        digest(&out),
        "a2f75c946299d452918f4fa5688a5bba5d7dfdea21bf476f6b396ebfe5d0e344"
    );
    // The set going off ends it.
    player.handle(&SoundEvent::StopObject { object: 5 }, &NoSources);
    player.render(RATE as usize, &NoSources);
    assert!(player.is_idle());
}

#[test]
fn the_backyard_ambience_plays() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 3);
    player.add_scores(&files);
    player.add_stations(&sims_audio::stations::StationLists::build(&files));
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // As on entering a lot from the neighbourhood at noon: the music
    // modes are recorded only once the neighbourhood's has been set.
    let mut noon = sims_audio::sources::Snapshot::default();
    noon.absent[4] = 12;
    for name in ["bkground_nhood1", "setambience_backyard", "bkground_live"] {
        handle_play(&mut player, 0, name, &noon);
    }
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // Noon, with the camera's value at 50: row 500 per mille.
    player.set_ambience_view(50, 12);
    let ambience = player.ambience().unwrap();
    assert_eq!((ambience.mode(), ambience.is_started()), (0, true));
    let out = player.render_stereo(60 * RATE as usize, &noon);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    let ambience = player.ambience().unwrap();
    // The neighbourhood's music starts and live's slow fade-out
    // (`fade_speed = 3` per 20 ms tick ≈ 6.84 s) fades it out; its scripts
    // draw on the random numbers the ambience's cells are picked with.
    let loud = out.iter().filter(|s| s.unsigned_abs() > 64).count();
    assert!(loud > out.len() / 20, "{loud} of {}", out.len());
    assert_eq!(
        format!(
            "{:?} {} {} {}",
            ambience.cursor(),
            ambience.active(),
            out.len(),
            digest(&out)
        ),
        "(13, 6) 3 2646000 a5c30221caaeb8fa436108bb1a4d6bf4e0f408fb82799a972538049fffdda73b"
    );
}

#[test]
fn the_night_and_beach_loops_play_in_live_mode() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 1);
    // Use empty scores so every sample heard comes from `nite_loop`
    // (2985) and `BeachLoop` (68259) in the install's tables, not FSC
    // ambience cells.
    let empty_score = empty_score();
    assert!(player.add_score(0, &empty_score, "a"));
    assert!(player.add_score(1, &empty_score, "b"));
    player.add_stations(&sims_audio::stations::StationLists::build(&files));
    let snap = |hour: i32, lot: i16| {
        let mut s = sims_audio::sources::Snapshot::default();
        s.absent[4] = hour;
        s.lot = lot;
        s
    };
    let day = snap(12, 1);
    for name in ["bkground_nhood1", "bkground_live"] {
        handle_play(&mut player, 0, name, &day);
    }
    // Let the neighbourhood music finish its slow fade-out (`fade_speed = 3` per
    // 20 ms tick ≈ 6.84 s); daytime live mode is then silent.
    let _ = player.render_stereo(8 * RATE as usize, &day);
    assert!(
        player
            .render_stereo(RATE as usize, &day)
            .iter()
            .all(|&s| s == 0)
    );

    // Night on a residential lot (lot 1, hour 22): `nite_loop` (2985) starts.
    let night = snap(22, 1);
    player.camera_moved(0, 22, &night);
    let night_out = player.render_stereo(RATE as usize, &night);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(
        night_out.iter().any(|&s| s != 0),
        "nite_loop should play at hour 22 on lot 1"
    );

    // Night on a Downtown lot (lot 25): `nite_loop` fades out to silence.
    let downtown_night = snap(22, 25);
    player.camera_moved(0, 22, &downtown_night);
    let _ = player.render_stereo(RATE as usize, &downtown_night);
    assert!(
        player
            .render_stereo(RATE as usize, &downtown_night)
            .iter()
            .all(|&s| s == 0),
        "nite_loop should stop on Downtown lot 25"
    );

    // Switching to Beach ambience (mode 1) and moving the camera starts
    // `BeachLoop` (68259), even at noon on Downtown lot 25.
    let downtown_noon = snap(12, 25);
    handle_play(&mut player, 0, "setambience_beach", &downtown_noon);
    player.camera_moved(0, 12, &downtown_noon);
    let beach_out = player.render_stereo(RATE as usize, &downtown_noon);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(
        beach_out.iter().any(|&s| s != 0),
        "BeachLoop should play in Beach ambience"
    );

    // Pausing stops and holds the loop immediately.
    player.handle(&SoundEvent::Pause, &downtown_noon);
    let paused = player.render_stereo(RATE as usize, &downtown_noon);
    assert!(paused.iter().all(|&s| s == 0));
}

#[test]
fn effects_volume_slider_starts_and_stops_installed_night_loop() {
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let mut player = player(&root, 1);
    player.add_stations(&StationLists::build(&files));

    let snap = |hour: i32| {
        let mut s = sims_audio::sources::Snapshot::default();
        s.absent[4] = hour;
        s.lot = 1;
        s
    };
    let night = snap(22);
    let day = snap(12);

    // Enter live mode at night with effects muted (step 0): `nite_loop`
    // cannot start while group 1 volume is 0.
    player.set_fx_volume_step(0, &night);
    for name in ["bkground_nhood1", "bkground_live"] {
        handle_play(&mut player, 0, name, &night);
    }
    let _ = player.render_stereo(8 * RATE as usize, &night);
    assert!(
        player
            .render_stereo(RATE as usize, &night)
            .iter()
            .all(|&s| s == 0),
        "nite_loop should stay silent while effects slider is at 0"
    );

    // Raising the effects slider (kind 37, step 6 -> 790) re-runs 0x574978
    // and starts `nite_loop` without a camera move.
    player.set_fx_volume_step(6, &night);
    let out = player.render_stereo(RATE as usize, &night);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    assert!(
        out.iter().any(|&s| s != 0),
        "raising effects slider at night should start nite_loop"
    );

    // Moving the effects slider during daytime stops `nite_loop` via 0x574978.
    player.set_fx_volume_step(10, &day);
    let _ = player.render_stereo(RATE as usize, &day);
    assert!(
        player
            .render_stereo(RATE as usize, &day)
            .iter()
            .all(|&s| s == 0),
        "kind 37 during daytime should fade out nite_loop"
    );
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

/// The install's files, each decoded whole when loaded: what the player
/// plays from a store that only has `Samples::load`.
struct Whole(SoundFiles);

impl Samples for Whole {
    fn load(&mut self, path: &str) -> Option<Pcm> {
        self.0.load(path)
    }
}

#[test]
fn live_mode_music_streams_as_it_plays_decoded_whole() {
    // Entering live mode starts a station's song (an MP3): decoded as it
    // plays, it is heard as decoded whole, over 20 s of ambience and music.
    let Some(root) = install() else { return };
    let files = crate::common::sound_files(&root);
    let lists = StationLists::build(&files);
    let mut streamed = Player::new(crate::common::modules(&root), files.clone(), 1);
    let mut whole = Player::new(crate::common::modules(&root), Whole(files.clone()), 1);
    streamed.add_stations(&lists);
    whole.add_stations(&lists);
    streamed.add_scores(&files);
    whole.add_scores(&files);
    for name in ["bkground_nhood1", "setambience_backyard", "bkground_live"] {
        handle_play(&mut streamed, 0, name, &NoSources);
        handle_play(&mut whole, 0, name, &NoSources);
    }
    for _ in 0..20 {
        let a = streamed.render_stereo(RATE as usize, &NoSources);
        let b = whole.render_stereo(RATE as usize, &NoSources);
        assert!(a == b);
    }
    assert_eq!(streamed.faults, whole.faults);
    // The song is kept as its file, a fraction of its decoded samples.
    assert!(
        streamed.cached_bytes() + (4 << 20) < whole.cached_bytes(),
        "{} {}",
        streamed.cached_bytes(),
        whole.cached_bytes()
    );
}
