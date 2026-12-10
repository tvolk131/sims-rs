//! The ambient-score player on hand-built scores and samples.

use sims_audio::ambience;
use sims_audio::fsc::Score;
use sims_audio::module::Module;
use sims_audio::player::{BLOCK, NoSources, Player, RATE};
use sims_audio::{Pcm, SoundEvent};
use std::collections::BTreeMap;

use crate::common::{constant, handle_play};

/// A module with no routine to speak of and the events the ambience
/// needs.
fn module() -> Module {
    let mut hit = b"HIT!".to_vec();
    hit.extend(1u32.to_le_bytes());
    hit.extend(8u32.to_le_bytes());
    hit.extend(b"TRAX");
    hit.push(12);
    let hot = "[EventMapping]\n\
               amb0=52,0\namb1=52,1\namb9=52,9\n\
               music0=36,0\nmusic3=36,3\nmusic7=36,7\n\
               killall=20\n";
    Module::parse("test", &hit, b"", hot.as_bytes()).unwrap()
}

/// One cell: `vol rand? LR FB rand? fin fout dly rand? loop loop? quant
/// prob pitchL pitchH fast? groupID stereo?`, then its file and any
/// exclusions.
#[derive(Clone)]
struct Cell {
    fields: [i64; 18],
    file: &'static str,
    exclusions: &'static str,
}

fn cell(prob: i64, file: &'static str) -> Cell {
    Cell {
        fields: [
            1024, 0, 512, 512, 0, 0, 0, 0, 0, 8, 0, 0, prob, 0, 0, 0, 0, 0,
        ],
        file,
        exclusions: "",
    }
}

/// A score's text: `vol pri min max rows cols tempo BPB SelX SelY QuanX
/// QuanY DifX DifY`, then the cells row by row (`None`: empty).
fn score(header: [i64; 14], cells: &[Option<Cell>]) -> Score {
    let mut text = String::from("version 7\n#\tvol\tpri\n");
    for value in header {
        text.push_str(&format!("\t{value}"));
    }
    text.push_str("\n#\tvol\n");
    for cell in cells {
        match cell {
            Some(cell) => {
                for value in cell.fields {
                    text.push_str(&format!("\t{value}"));
                }
                text.push_str(&format!("\t{}\t{}\n", cell.file, cell.exclusions));
            }
            None => {
                text.push_str(&"\t0".repeat(18));
                text.push_str("\tNONE\n");
            }
        }
    }
    Score::parse(text.as_bytes()).unwrap()
}

/// `rows` by `cols`, tempo 60 (a beat a second), 2 beats a bar, `min`
/// and `max`, a window `half` cells either side.
fn header(rows: i64, cols: i64, min: i64, max: i64, half: i64) -> [i64; 14] {
    [1024, 0, min, max, rows, cols, 60, 2, half, half, 1, 1, 0, 0]
}

/// Samples of 1,000 frames at the output rate: `a.xa` holds 1,000s,
/// `b.xa` 100s.
fn samples() -> BTreeMap<String, Pcm> {
    let mut map = BTreeMap::new();
    for (name, value) in [("amb\\a.xa", 1000), ("amb\\b.xa", 100)] {
        map.insert(name.to_owned(), constant(value, 1000));
    }
    map
}

fn player(scores: &[(u32, Score)]) -> Player<BTreeMap<String, Pcm>> {
    let mut player = Player::new(vec![module()], samples(), 7);
    for (mode, score) in scores {
        assert!(player.add_score(*mode, score, "amb"));
    }
    player
}

fn event(player: &mut Player<BTreeMap<String, Pcm>>, name: &str) {
    handle_play(player, 0, name, &NoSources);
}

/// The frames (stereo pairs) from `from` on where either channel is not
/// 0, as runs: first frame and length.
fn runs(stereo: &[i16], from: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (frame, pair) in stereo.chunks(2).enumerate() {
        if pair != [0, 0] {
            match runs.last_mut() {
                Some((start, length)) if *start + *length == frame + from => *length += 1,
                _ => runs.push((frame + from, 1)),
            }
        }
    }
    runs
}

/// The first block start at or after a time in milliseconds.
fn block_at(ms: u64) -> usize {
    let frame = (ms * u64::from(RATE)).div_ceil(1000) as usize;
    frame.div_ceil(BLOCK) * BLOCK
}

#[test]
fn a_cell_plays_on_the_beat_after_it_is_chosen() {
    let center = [
        None,
        None,
        None,
        None,
        Some(cell(20, "a.xa")),
        None,
        None,
        None,
        None,
    ];
    let mut player = player(&[(0, score(header(3, 3, 1, 1, 1), &center))]);
    event(&mut player, "amb0");
    assert!(player.ambience().is_some_and(|a| a.is_started()));
    let out = player.render_stereo(8 * RATE as usize, &NoSources);
    assert!(player.faults.is_empty(), "{:?}", player.faults);
    // Beat 2 at once; beat 1 at 1 s chooses the cell and loads it; it
    // plays on the next beat 1, at 3 s, at full volume and centred; at
    // 4 s it is idle, at 5 s chosen again, at 7 s it plays again.
    assert_eq!(
        runs(&out, 0),
        vec![(block_at(3000), 1000), (block_at(7000), 1000)]
    );
    let first = block_at(3000) * 2;
    assert_eq!(&out[first..first + 4], &[1000, 1000, 1000, 1000]);
}

#[test]
fn a_cell_outside_the_window_waits_for_the_cursor() {
    let mut cells = vec![None; 9];
    cells[8] = Some(cell(20, "a.xa"));
    let mut player = player(&[(0, score(header(3, 3, 1, 1, 0), &cells))]);
    event(&mut player, "amb0");
    // Starting puts the cursor at (0, 0): the window is that cell alone.
    assert_eq!(player.ambience().unwrap().cursor(), (0, 0));
    let out = player.render_stereo(5 * RATE as usize, &NoSources);
    assert!(runs(&out, 0).is_empty());
    // A view of 100 takes the last row; 11 pm, column 12 of 13, the last
    // column.
    player.set_ambience_view(100, 23);
    assert_eq!(player.ambience().unwrap().cursor(), (2, 2));
    let from = 5 * RATE as usize;
    let out = player.render_stereo(5 * RATE as usize, &NoSources);
    // The beat at 5 s falls in the next block: chosen then, played at 7 s.
    assert_eq!(runs(&out, from), vec![(block_at(7000), 1000)]);
}

#[test]
fn the_view_and_the_hour_move_the_cursor() {
    let cells = vec![None; 26 * 14];
    let mut player = player(&[(0, score(header(26, 14, 1, 1, 0), &cells))]);
    event(&mut player, "amb0");
    // Below 30 the view counts as 0. Noon is column 6: 6000 / 13 = 461 per
    // mille of 14 columns, 6.
    player.set_ambience_view(29, 12);
    assert_eq!(player.ambience().unwrap().cursor(), (0, 6));
    // 50 is 500 per mille of 26 rows, 13; 5 am is column 1, 76 per mille.
    player.set_ambience_view(50, 5);
    assert_eq!(player.ambience().unwrap().cursor(), (13, 1));
    // An hour past 23 leaves the column.
    player.set_ambience_view(50, 24);
    assert_eq!(player.ambience().unwrap().cursor(), (13, 1));
}

#[test]
fn pitch_is_semitones_of_the_samples_own_rate() {
    for (semitones, length) in [(12, 500), (-12, 2000)] {
        let mut up = cell(20, "a.xa");
        up.fields[13] = semitones;
        up.fields[14] = semitones;
        let mut player = player(&[(0, score(header(1, 1, 1, 1, 0), &[Some(up)]))]);
        event(&mut player, "amb0");
        let out = player.render_stereo(4 * RATE as usize, &NoSources);
        assert_eq!(runs(&out, 0), vec![(block_at(3000), length)], "{semitones}");
    }
}

#[test]
fn lr_pans_the_cell() {
    let mut left = cell(20, "a.xa");
    left.fields[2] = 0;
    let mut player = player(&[(0, score(header(1, 1, 1, 1, 0), &[Some(left)]))]);
    event(&mut player, "amb0");
    let out = player.render_stereo(4 * RATE as usize, &NoSources);
    let first = block_at(3000) * 2;
    assert_eq!(&out[first..first + 2], &[1000, 0]);
}

#[test]
fn the_effects_volume_is_the_ambience_volume() {
    let mut player = player(&[(0, score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]))]);
    player.set_group_volume(1, 512);
    event(&mut player, "amb0");
    let out = player.render_stereo(4 * RATE as usize, &NoSources);
    let first = block_at(3000) * 2;
    // 512 is -20 dB in the sound layer: a gain of a tenth.
    let expected = ((1000i64 * i64::from(sims_audio::levels::gain(-2000))) >> 16) as i16;
    assert_eq!(&out[first..first + 2], &[expected, expected]);
    assert_eq!(expected, 99);
}

#[test]
fn cells_of_a_group_and_cells_excluded_never_play_together() {
    let both = |a: Cell, b: Cell| [Some(a), Some(b)];
    let mut grouped = (cell(20, "a.xa"), cell(20, "a.xa"));
    grouped.0.fields[16] = 1;
    grouped.1.fields[16] = 1;
    let mut excluded = (cell(20, "a.xa"), cell(20, "a.xa"));
    excluded.0.exclusions = "(1,0)";
    excluded.1.exclusions = "(0,0)";
    let free = (cell(20, "a.xa"), cell(20, "a.xa"));
    for (name, (a, b), together) in [
        ("grouped", grouped, false),
        ("excluded", excluded, false),
        ("free", free, true),
    ] {
        let mut player = player(&[(0, score(header(1, 2, 2, 2, 1), &both(a, b)))]);
        event(&mut player, "amb0");
        let out = player.render_stereo(20 * RATE as usize, &NoSources);
        let loudest = out.iter().copied().max().unwrap();
        assert_eq!(loudest == 2000, together, "{name}: {loudest}");
        assert!(loudest >= 1000, "{name}");
    }
}

#[test]
fn a_new_mode_stops_the_old_score_and_starts_its_own() {
    let one = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]);
    let two = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "b.xa"))]);
    let mut player = player(&[(0, one), (1, two)]);
    event(&mut player, "amb0");
    let out = player.render_stereo(block_at(3000) + 100, &NoSources);
    assert_eq!(out[out.len() - 2..], [1000, 1000]);
    event(&mut player, "amb1");
    // The backyard's cell stopped at once; the beach starts its beat.
    let from = out.len() / 2;
    let out = player.render_stereo(4 * RATE as usize, &NoSources);
    let runs = runs(&out, from);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(out[(runs[0].0 - from) * 2], 100);
    assert!(player.ambience().is_some_and(|a| a.mode() == 1));
    // The same mode again changes nothing; a mode with no score stops the
    // current one and leaves none.
    event(&mut player, "amb1");
    assert!(player.ambience().is_some_and(|a| a.is_started()));
    event(&mut player, "amb9");
    assert!(player.ambience().is_none());
    assert!(player.faults.is_empty(), "{:?}", player.faults);
}

#[test]
fn killing_all_stops_the_ambience_and_the_music_mode_starts_it() {
    let one = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]);
    let mut player = player(&[(0, one)]);
    // Before the first neighbourhood mode, modes are not recorded: the
    // first mode stays 4, which stops the (absent) ambience.
    event(&mut player, "music0");
    assert!(player.ambience().is_none());
    // The neighbourhood makes the backyard score current and starts it.
    event(&mut player, "music3");
    assert!(player.ambience().is_some_and(|a| a.is_started()));
    player.render_stereo(block_at(3000) + 100, &NoSources);
    assert!(!player.is_idle());
    event(&mut player, "killall");
    assert!(player.ambience().is_some_and(|a| !a.is_started()));
    assert!(player.is_idle());
    // Live mode starts the current ambience again; another mode stops it.
    event(&mut player, "music0");
    assert!(player.ambience().is_some_and(|a| a.is_started()));
    event(&mut player, "music7");
    assert!(player.ambience().is_some_and(|a| !a.is_started()));
    // The music half asks for music tracks this module does not have:
    // the neighbourhood's music and river, then live's slow fade. Mode 7
    // starts none.
    assert_eq!(
        player.faults,
        ["no track 517", "no track 2957", "no track 519"]
    );
}

#[test]
fn a_seed_replays_the_same_ambience() {
    let mut random = cell(9, "a.xa");
    random.fields[1] = 1;
    random.fields[4] = 1;
    random.fields[13] = -3;
    random.fields[14] = 2;
    let cells: Vec<_> = (0..12)
        .map(|i| (i % 3 != 0).then(|| random.clone()))
        .collect();
    let render = |seed| {
        let mut player = Player::new(vec![module()], samples(), seed);
        player.add_score(0, &score(header(3, 4, 2, 3, 1), &cells), "amb");
        event(&mut player, "amb0");
        player.render_stereo(30 * RATE as usize, &NoSources)
    };
    let one = render(1);
    assert_eq!(one, render(1));
    assert_ne!(one, render(2));
    assert!(one.iter().any(|&s| s != 0));
}

#[test]
fn odd_scores_neither_panic_nor_hang() {
    const MIN: i64 = i32::MIN as i64;
    const MAX: i64 = i32::MAX as i64;
    let mut odd = cell(99, "a.xa");
    odd.fields[0] = i64::from(i32::MAX);
    odd.fields[2] = i64::from(i32::MIN);
    odd.fields[13] = -40;
    odd.fields[14] = 40;
    odd.fields[10] = 1;
    odd.fields[9] = -1;
    odd.fields[15] = 1;
    odd.fields[16] = 31;
    odd.exclusions = "(-1,-1)(7,700)";
    let headers = [
        [1024, 0, 1, 1, 2, 2, 0, 2, 1, 1, 1, 1, 0, 0],
        [1024, 1, 5, 9, 2, 2, 60, 0, -1, -3, 1, 1, 7, -7],
        [
            i64::from(i32::MIN),
            1,
            -1,
            99,
            2,
            2,
            -60,
            1,
            9,
            9,
            0,
            0,
            0,
            0,
        ],
        [1024, 1, 2, 2, 2, 2, 100_000, 3, 0, 0, 1, 1, 9, 9],
        [
            1024,
            1,
            2,
            2,
            2,
            2,
            60,
            i64::from(i32::MAX),
            MIN,
            MIN,
            1,
            1,
            MIN,
            MIN,
        ],
        [1024, 1, 2, 2, 2, 2, 60, MIN, MAX, MAX, 1, 1, MAX, MAX],
    ];
    for header in headers {
        let cells = vec![Some(odd.clone()), None, Some(cell(20, "missing.xa")), None];
        let mut player = player(&[(0, score(header, &cells))]);
        event(&mut player, "amb0");
        player.set_ambience_view(i32::MAX, 3);
        player.render_stereo(3 * RATE as usize, &NoSources);
        player.set_ambience_view(i32::MIN, 0);
        player.render_stereo(3 * RATE as usize, &NoSources);
    }
    let empty = score([1024, 0, 1, 1, 0, 0, 60, 2, 1, 1, 1, 1, 0, 0], &[]);
    let mut player = player(&[(0, empty)]);
    event(&mut player, "amb0");
    player.render_stereo(3 * RATE as usize, &NoSources);
}

#[test]
fn a_score_larger_than_the_grid_is_refused() {
    let mut player = Player::new(vec![module()], samples(), 1);
    let cells = vec![None; 65];
    let large = score([1024, 0, 1, 1, 65, 1, 60, 2, 1, 1, 1, 1, 0, 0], &cells);
    assert!(!player.add_score(0, &large, "amb"));
    assert_eq!(player.faults.len(), 1);
}

#[test]
fn a_score_added_later_takes_the_effects_volume() {
    let mut player = Player::new(vec![module()], samples(), 7);
    player.set_group_volume(1, 512);
    let one = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]);
    assert!(player.add_score(0, &one, "amb"));
    event(&mut player, "amb0");
    let out = player.render_stereo(4 * RATE as usize, &NoSources);
    let first = block_at(3000) * 2;
    assert_eq!(&out[first..first + 2], &[99, 99]);
}

#[test]
fn a_score_replacing_the_current_one_plays_on() {
    let one = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]);
    let mut player = player(&[(0, one.clone())]);
    event(&mut player, "amb0");
    player.render_stereo(RATE as usize, &NoSources);
    assert!(player.add_score(0, &one, "amb"));
    assert!(player.ambience().is_some_and(|a| a.is_started()));
    let out = player.render_stereo(8 * RATE as usize, &NoSources);
    assert!(!runs(&out, 0).is_empty());
}

#[test]
fn a_looping_cell_whose_sound_is_dropped_frees_its_slot() {
    let mut samples = samples();
    samples.insert(
        "amb\\empty.xa".to_owned(),
        Pcm {
            rate: RATE,
            channels: 1,
            samples: Vec::new(),
        },
    );
    let mut looping = cell(20, "empty.xa");
    looping.fields[10] = 1;
    let one = score(header(1, 1, 1, 1, 0), &[Some(looping)]);
    let mut player = Player::new(vec![module()], samples, 7);
    assert!(player.add_score(0, &one, "amb"));
    event(&mut player, "amb0");
    let mut active = Vec::new();
    for _ in 0..16 {
        player.render_stereo(RATE as usize / 2, &NoSources);
        active.push(player.ambience().unwrap().active());
    }
    // Chosen, loaded, played, then let go when its voice is gone.
    let first = active.iter().position(|&a| a == 1).unwrap();
    assert!(active[first..].contains(&0), "{active:?}");
}

#[test]
fn an_update_far_in_the_future_does_not_overflow() {
    use sims_audio::ambience::{Fresh, Host, Key, Voice};
    struct Silent;
    impl Host for Silent {
        fn rand(&mut self) -> i32 {
            0
        }
        fn load(&mut self, _: &str) -> Option<u32> {
            None
        }
        fn play(&mut self, _: Voice) {}
        fn set_volume(&mut self, _: Key, _: i32) {}
        fn stop(&mut self, _: Key) {}
        fn playing(&self, _: Key) -> bool {
            false
        }
    }
    let one = score(header(1, 1, 1, 1, 0), &[Some(cell(20, "a.xa"))]);
    let mut fresh = Fresh::new(0, &one, "amb", RATE).unwrap();
    fresh.start(0);
    fresh.update(u64::MAX, &mut Silent);
    fresh.update(u64::MAX, &mut Silent);
    assert!(fresh.is_started());
}

/// A 64-tile lot's view bounds, the same in every rotation.
const FULL: [std::ops::RangeInclusive<i32>; 2] = [1..=62, 1..=62];

#[test]
fn view_bounds_turn_the_lot_corners() {
    // 0x4791a6: the corners of a 64-tile lot fill the turn table's
    // 0..=63 in every rotation, so the inner tiles are 1 to 62.
    for rotation in 0..8 {
        assert_eq!(ambience::view_bounds(64, rotation), FULL);
    }
    // A 32-tile lot sits in the table's corner that the rotation turns
    // it to (0x407704: r1 (63 - y, x), r2 (63 - x, 63 - y), r3 (y, 63 - x)).
    assert_eq!(ambience::view_bounds(32, 0), [1..=30, 1..=30]);
    assert_eq!(ambience::view_bounds(32, 1), [33..=62, 1..=30]);
    assert_eq!(ambience::view_bounds(32, 2), [33..=62, 33..=62]);
    assert_eq!(ambience::view_bounds(32, 3), [1..=30, 33..=62]);
    // Only the low two bits are the rotation (+0x84 is stored & 3).
    assert_eq!(ambience::view_bounds(32, 5), ambience::view_bounds(32, 1));
}

#[test]
fn the_view_counts_only_tiles_inside_the_bounds() {
    // A 32-tile lot turned once: columns 33 to 62, rows 1 to 30.
    let bounds = ambience::view_bounds(32, 1);
    let mut seen = Vec::new();
    let share = ambience::view([2 * 128, 2 * 32], 3, [32, 10], &bounds, |tile| {
        seen.push(tile);
        true
    });
    assert_eq!(seen, [[33, 9], [33, 10]]);
    assert_eq!(share, 100);
    // Unturned, the same lot ends at column 30.
    let bounds = ambience::view_bounds(32, 0);
    assert_eq!(
        ambience::view([2 * 128, 2 * 32], 3, [32, 10], &bounds, |_| true),
        0
    );
}

/// The view tiles [`ambience::view`] visits, in order, for a screen of
/// `columns` tiles across and `rows` half tiles down at the near zoom.
fn walk(corner: [i32; 2], columns: i32, rows: i32) -> Vec<[i8; 2]> {
    let mut seen = Vec::new();
    ambience::view([columns * 128, rows * 32], 3, corner, &FULL, |tile| {
        seen.push(tile);
        false
    });
    seen
}

#[test]
fn the_view_walks_the_screen_in_half_tile_rows() {
    // Along a row the column goes up and the row down; each row starts
    // a step down, by the row first and then the column.
    assert_eq!(
        walk([10, 10], 2, 4),
        [
            [10, 10],
            [11, 9],
            [10, 11],
            [11, 10],
            [11, 11],
            [12, 10],
            [11, 12],
            [12, 11],
        ]
    );
    // Tiles beyond 1 to 62 are not asked about (nor counted).
    assert_eq!(walk([0, 2], 3, 1), [[1, 1]]);
    assert_eq!(walk([62, 5], 3, 1), [[62, 5]]);
    // Coordinates wrap as signed bytes.
    assert!(walk([127, 10], 2, 1).is_empty());
    assert_eq!(walk([56 - 256, 10], 1, 1), [[56, 10]]);
}

#[test]
fn the_view_is_the_outdoor_share_in_percent() {
    // Every other tile outside.
    let view = |screen, zoom| ambience::view(screen, zoom, [20, 20], &FULL, |[x, _]| x % 2 == 0);
    assert_eq!(view([800, 600], 3), 50);
    // All outside, none outside.
    assert_eq!(
        ambience::view([800, 600], 1, [20, 20], &FULL, |_| true),
        100
    );
    assert_eq!(ambience::view([800, 600], 2, [20, 20], &FULL, |_| false), 0);
    // One of three: 33.33... cut to 33.
    let mut n = 0;
    let third = ambience::view([3 * 128, 32], 3, [20, 20], &FULL, |_| {
        n += 1;
        n == 1
    });
    assert_eq!(third, 33);
    // Nothing on the lot, or no screen: 0, as the original's NaN gives.
    assert_eq!(
        ambience::view([800, 600], 3, [-100, -100], &FULL, |_| true),
        0
    );
    assert_eq!(ambience::view([0, 0], 3, [20, 20], &FULL, |_| true), 0);
    assert_eq!(ambience::view([800, 600], 40, [20, 20], &FULL, |_| true), 0);
    assert_eq!(
        ambience::view([i32::MIN, i32::MAX], 1, [20, 20], &FULL, |_| true),
        0
    );
}

#[test]
fn a_pause_holds_the_score_in_live_music_mode_only() {
    let cells = vec![Some(cell(20, "a.xa")); 9];
    let mut player = player(&[(0, score(header(3, 3, 1, 1, 1), &cells))]);
    event(&mut player, "amb0");
    // The first music mode is 4: a pause leaves the score alone, though
    // an unpause would unpause it.
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(player.is_paused());
    assert!(!player.ambience().unwrap().is_paused());
    player.handle(&SoundEvent::Unpause, &NoSources);
    // Live music (mode 0, once mode 3 has been set): the score pauses,
    // and no beat falls due while it is.
    event(&mut player, "music3");
    event(&mut player, "music0");
    player.handle(&SoundEvent::Pause, &NoSources);
    assert!(
        player
            .ambience()
            .is_some_and(|a| a.is_paused() && a.is_started())
    );
    let out = player.render_stereo(8 * RATE as usize, &NoSources);
    assert!(runs(&out, 0).is_empty(), "{:?}", runs(&out, 0));
    player.handle(&SoundEvent::Unpause, &NoSources);
    assert!(!player.ambience().unwrap().is_paused());
    let out = player.render_stereo(8 * RATE as usize, &NoSources);
    assert!(!runs(&out, 0).is_empty());
    // Only the music tracks this module does not have.
    assert_eq!(
        player.faults,
        ["no track 517", "no track 2957", "no track 519"]
    );
}

// ============================================================================
// Environmental Lot & Expansion Ambience Mixer Tests
// ============================================================================

fn synth_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[test]
fn mixer_loops_seamlessly_and_crossfades_day_to_night_and_zones() {
    use sims_audio::ambience::{
        AmbienceCatalog, AmbienceMixer, AmbienceZone, TimeOfDay, ZoomLevel,
    };

    let mut catalog = AmbienceCatalog::empty();
    catalog.insert(
        AmbienceZone::Residential,
        TimeOfDay::Day,
        vec!["day.wav".to_owned()],
    );
    catalog.insert(
        AmbienceZone::Residential,
        TimeOfDay::Night,
        vec!["night.wav".to_owned()],
    );
    catalog.insert(
        AmbienceZone::MagicTown,
        TimeOfDay::Night,
        vec!["magic.wav".to_owned()],
    );

    let mut sources = BTreeMap::new();
    sources.insert("day.wav".to_owned(), synth_wav(1000, &[4000; 32]));
    sources.insert("night.wav".to_owned(), synth_wav(1000, &[-4000; 32]));
    sources.insert("magic.wav".to_owned(), synth_wav(1000, &[2000; 32]));

    let mut mixer = AmbienceMixer::with_rate(catalog, sources, 1000);
    mixer.set_crossfade_ms(20);
    mixer.set_zoom(ZoomLevel::Near);
    mixer.set_outdoor_percent(100);
    // Snap ramp to Near/100%
    let _ = mixer.render_stereo(200);

    mixer.set_environment(AmbienceZone::Residential, TimeOfDay::Day);
    assert_eq!(mixer.current_track(), Some("day.wav"));

    // Render 100 frames (> 3x the 32-frame clip): zero silent gaps across loops.
    let day_pcm = mixer.render_stereo(100);
    assert!(
        day_pcm
            .as_chunks::<2>()
            .0
            .iter()
            .all(|lr| lr[0] > 0 && lr[1] > 0),
        "seamless looping should never drop to zero between loops"
    );

    // Transition Day -> Night via hour 21
    mixer.set_hour(21);
    assert_eq!(mixer.time_of_day(), TimeOfDay::Night);
    assert!(mixer.is_crossfading());
    assert_eq!(mixer.current_track(), Some("night.wav"));

    // Render through 20ms crossfade (20 frames) + steady night tail
    let xfade_pcm = mixer.render_stereo(40);
    assert!(!mixer.is_crossfading());
    let first_l = xfade_pcm[0];
    let last_l = xfade_pcm[xfade_pcm.len() - 2];
    assert!(first_l > 0, "crossfade starts near outgoing day level");
    assert!(last_l < 0, "crossfade settles to incoming night level");

    // Transition zone Residential -> MagicTown
    mixer.set_zone(AmbienceZone::MagicTown);
    assert!(mixer.is_crossfading());
    let magic_pcm = mixer.render_stereo(40);
    assert!(!mixer.is_crossfading());
    assert!(magic_pcm[magic_pcm.len() - 2] > 0);
}

#[test]
fn mixer_attenuates_by_zoom_indoor_outdoor_and_volume_steps() {
    use sims_audio::ambience::{
        AmbienceCatalog, AmbienceMixer, AmbienceZone, TimeOfDay, ZoomLevel,
    };
    use sims_audio::player::VOLUME_STEPS;

    let mut catalog = AmbienceCatalog::empty();
    catalog.insert(
        AmbienceZone::Residential,
        TimeOfDay::Day,
        vec!["bed.wav".to_owned()],
    );
    let mut sources = BTreeMap::new();
    sources.insert("bed.wav".to_owned(), synth_wav(1000, &[10_000; 64]));

    let mut mixer = AmbienceMixer::with_rate(catalog, sources, 1000);
    mixer.set_environment(AmbienceZone::Residential, TimeOfDay::Day);

    // Near + 100% outdoors
    mixer.set_zoom(ZoomLevel::Near);
    mixer.set_outdoor_percent(100);
    let _ = mixer.render_stereo(200);
    let near_out = mixer.render_stereo(16)[0];

    // Far + 100% outdoors should be quieter than Near
    mixer.set_zoom(ZoomLevel::Far);
    let _ = mixer.render_stereo(200);
    let far_out = mixer.render_stereo(16)[0];
    assert!(far_out > 0 && far_out < near_out);

    // Near + 0% outdoors (indoors) should be muffled to indoor floor
    mixer.set_zoom(ZoomLevel::Near);
    mixer.set_outdoor_percent(0);
    let _ = mixer.render_stereo(200);
    let near_in = mixer.render_stereo(16)[0];
    assert!(near_in > 0 && near_in < far_out);

    // VOLUME_STEPS 0 silences output; step 5 matches 1.91's DirectSound dB curve.
    mixer.set_outdoor_percent(100);
    let _ = mixer.render_stereo(200);
    mixer.set_volume_step(5);
    assert_eq!(mixer.volume(), VOLUME_STEPS[5]);
    let mid_vol = mixer.render_stereo(16)[0];
    let expected_mid = {
        let att = sims_audio::levels::attenuation(i64::from(VOLUME_STEPS[5]), 1024);
        let gain = i64::from(sims_audio::levels::gain(att));
        ((10_000i64 * gain) >> 16) as i16
    };
    assert_eq!(mid_vol, expected_mid);
    assert!(mid_vol > 0 && mid_vol < near_out);

    mixer.set_volume_step(0);
    assert_eq!(mixer.volume(), 0);
    let muted = mixer.render_stereo(16);
    assert!(muted.iter().all(|&s| s == 0));

    // Overlapping crossfade decks summing above i16::MAX must cancel against a
    // negative destination sample before clamping (no premature i16 clip).
    let mut hi_cat = AmbienceCatalog::empty();
    hi_cat.insert(
        AmbienceZone::Residential,
        TimeOfDay::Day,
        vec!["a.wav".to_owned()],
    );
    hi_cat.insert(
        AmbienceZone::Downtown,
        TimeOfDay::Day,
        vec!["b.wav".to_owned()],
    );
    hi_cat.insert(
        AmbienceZone::MagicTown,
        TimeOfDay::Day,
        vec!["c.wav".to_owned()],
    );
    let mut hi_src = BTreeMap::new();
    for name in ["a.wav", "b.wav", "c.wav"] {
        hi_src.insert(name.to_owned(), synth_wav(1000, &[20_000; 64]));
    }
    let mut hi_mix = AmbienceMixer::with_rate(hi_cat, hi_src, 1000);
    hi_mix.set_zoom(ZoomLevel::Near);
    hi_mix.set_outdoor_percent(100);
    let _ = hi_mix.render_stereo(200);
    // Start A at full gain, fade A out slowly (1000 ms), then switch to C with
    // a fast 10 ms fade-in so after 10 frames A (~19_800) + C (20_000) ≈ 39_800 > i16::MAX.
    hi_mix.set_crossfade_ms(0);
    hi_mix.set_environment(AmbienceZone::Residential, TimeOfDay::Day);
    hi_mix.set_crossfade_ms(1000);
    hi_mix.set_zone(AmbienceZone::Downtown);
    hi_mix.set_crossfade_ms(10);
    hi_mix.set_zone(AmbienceZone::MagicTown);
    let _ = hi_mix.render_stereo(10);
    let mut neg = vec![-10_000i16; 2];
    hi_mix.mix_into_stereo(&mut neg);
    // Premature i16 clamping of the ~39_800 deck sum would yield 32_767 - 10_000 = 22_767;
    // accumulating in i64 before clamping yields ~29_800.
    assert!(
        neg[0] > 28_000,
        "deck sum > i16::MAX must cancel against -10_000 without premature clamp: got {}",
        neg[0]
    );
}

#[test]
fn catalog_indexes_complete_collection_zones_and_streams_real_xa() {
    use sims_audio::ambience::{AmbienceCatalog, AmbienceMixer, AmbienceZone, TimeOfDay};

    let Some(root) = crate::common::install("the install's ambience") else {
        return;
    };

    let files = crate::common::sound_files(&root);
    let catalog = AmbienceCatalog::from_sound_files(&files);
    assert!(catalog.total_tracks() > 0);

    for zone in AmbienceZone::ALL {
        assert!(
            catalog.has_tracks(zone, TimeOfDay::Day),
            "expected Day ambience tracks for {zone:?}"
        );
        assert!(
            catalog.has_tracks(zone, TimeOfDay::Night),
            "expected Night ambience tracks for {zone:?}"
        );
    }

    // Verify Beach prefers wave_loop.XA and Magic Town / Residential stream real PCM
    assert!(
        catalog.tracks(AmbienceZone::VacationBeach, TimeOfDay::Day)[0]
            .to_ascii_lowercase()
            .contains("wave_loop")
    );

    let mut mixer = AmbienceMixer::new(catalog, files);
    mixer.set_environment(AmbienceZone::Residential, TimeOfDay::Night);
    let pcm = mixer.render_stereo(256);
    assert_eq!(pcm.len(), 512);
    assert!(
        pcm.iter().any(|&s| s != 0),
        "real Complete Collection night loop should decode non-zero PCM"
    );
}

#[test]
fn mixer_preserves_crossfade_across_eof_and_avoids_retrying_unplayable_bucket() {
    use sims_audio::ambience::{
        AmbienceCatalog, AmbienceMixer, AmbienceZone, TimeOfDay, ZoomLevel,
    };
    use sims_audio::music::TrackSource;

    // 1. Outgoing & incoming clips hit EOF mid-crossfade: energy stays constant (no dip).
    let mut catalog = AmbienceCatalog::empty();
    catalog.insert(
        AmbienceZone::Residential,
        TimeOfDay::Day,
        vec!["a.wav".to_owned()],
    );
    catalog.insert(
        AmbienceZone::Residential,
        TimeOfDay::Night,
        vec!["b.wav".to_owned()],
    );
    let mut sources = BTreeMap::new();
    sources.insert("a.wav".to_owned(), synth_wav(1000, &[4000; 32]));
    sources.insert("b.wav".to_owned(), synth_wav(1000, &[4000; 8]));

    let mut mixer = AmbienceMixer::with_rate(catalog, sources, 1000);
    mixer.set_crossfade_ms(20);
    mixer.set_zoom(ZoomLevel::Near);
    mixer.set_outdoor_percent(100);
    let _ = mixer.render_stereo(200);

    mixer.set_environment(AmbienceZone::Residential, TimeOfDay::Day);
    let _ = mixer.render_stereo(31); // 1 frame left before EOF on outgoing clip
    mixer.set_time_of_day(TimeOfDay::Night); // 8-frame incoming clip also loops mid-20ms fade
    let xfade = mixer.render_stereo(25);
    assert!(
        xfade
            .as_chunks::<2>()
            .0
            .iter()
            .all(|lr| lr[0] >= 3500 && lr[1] >= 3500),
        "crossfade across EOF must not dip when both clips are equal amplitude"
    );

    // 2. Unplayable bucket should be attempted once, not on every output frame.
    let attempts = std::rc::Rc::new(std::cell::Cell::new(0usize));
    struct CountingMissingSource(std::rc::Rc<std::cell::Cell<usize>>);
    impl TrackSource for CountingMissingSource {
        fn read_bytes(&mut self, _path: &str) -> Option<Vec<u8>> {
            self.0.set(self.0.get() + 1);
            None
        }
    }

    let mut bad_cat = AmbienceCatalog::empty();
    bad_cat.insert(
        AmbienceZone::MagicTown,
        TimeOfDay::Day,
        vec!["missing.wav".to_owned()],
    );
    let mut bad_mixer =
        AmbienceMixer::with_rate(bad_cat, CountingMissingSource(attempts.clone()), 1000);
    bad_mixer.set_environment(AmbienceZone::MagicTown, TimeOfDay::Day);
    let silence = bad_mixer.render_stereo(100);
    assert!(silence.iter().all(|&s| s == 0));
    assert_eq!(
        attempts.get(),
        1,
        "unplayable bucket must not retry on every output frame"
    );
    // Verify TimeOfDay::from_hour matches HOUR_COLUMNS at hour 5.
    assert_eq!(TimeOfDay::from_hour(4), TimeOfDay::Night);
    assert_eq!(TimeOfDay::from_hour(5), TimeOfDay::Day);
}

#[test]
fn a_looping_mp3_cell_streams_as_it_plays_decoded_whole() {
    use sims_audio::mp3;
    use sims_audio::player::{Loaded, Samples};
    struct Streamed(Vec<u8>);
    impl Samples for Streamed {
        fn load(&mut self, _: &str) -> Option<Pcm> {
            unreachable!("the player asks for samples with load_sample")
        }
        fn load_sample(&mut self, path: &str) -> Option<Loaded> {
            match path {
                "amb\\loop.mp3" => Some(Loaded::Mp3(self.0.clone().into())),
                _ => samples().remove(path).map(Loaded::Pcm),
            }
        }
    }
    // Three MPEG frames: 1,728 frames at the output rate, looped.
    let bytes = crate::common::noisy_mp3(3, false, 5);
    let mut looping = cell(20, "loop.mp3");
    looping.fields[10] = 1;
    let one = score(header(1, 1, 1, 1, 0), &[Some(looping)]);
    let mut decoded = samples();
    decoded.insert("amb\\loop.mp3".to_owned(), mp3::decode(&bytes).unwrap());
    let mut streamed = Player::new(vec![module()], Streamed(bytes), 7);
    let mut whole = Player::new(vec![module()], decoded, 7);
    assert!(streamed.add_score(0, &one, "amb"));
    assert!(whole.add_score(0, &one, "amb"));
    handle_play(&mut streamed, 0, "amb0", &NoSources);
    handle_play(&mut whole, 0, "amb0", &NoSources);
    let a = streamed.render_stereo(8 * RATE as usize, &NoSources);
    let b = whole.render_stereo(8 * RATE as usize, &NoSources);
    assert!(a == b);
    assert!(streamed.faults.is_empty(), "{:?}", streamed.faults);
    // It loops for seconds on end, many times its length.
    let loud = a.chunks(2).filter(|f| f[0].unsigned_abs() > 100).count();
    assert!(loud > 4 * 1728, "{loud}");
}
