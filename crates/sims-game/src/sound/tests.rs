//! The sound tests.

use super::*;

#[test]
fn a_motive_is_scaled_on_the_fpu_not_in_single_precision() {
    assert_eq!(tenth(81.57505), 8);
    assert_eq!(tenth(-81.57505), -8);
    assert_eq!(tenth(f32::NAN), 0);
    // 167772176 times 0.1 is 16777217.6 on the FPU; a single
    // precision division would round it to 16777218 first.
    assert_eq!(tenth(f32::from_bits(0x4d20_0001)), 16_777_217);
}

#[test]
fn a_sound_s_point_is_cut_as_the_original_s_view_cuts_it() {
    use sims_render::camera::{Walls, Zoom};
    let mut camera = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [400, 17],
        walls: Walls::Up,
        focus: sims_render::Focus::default(),
    };
    // 0x4a9dc7 gives (402, 178); the drawing's projection 179 down.
    assert_eq!(fine_point(&camera, [163, 161], 1), [402, 178]);
    assert_eq!(camera.project_fine([163, 161], 1, 0), [402, 179]);
    // Along the diagonal, straight down; at the corner, the corner.
    assert_eq!(fine_point(&camera, [165, 165], 1), [400, 182]);
    assert_eq!(fine_point(&camera, [160, 160], 1), [400, 177]);
    // The other side of the diagonal. x: 16 * 3 / -16 = -3, less -3 *
    // 1 / 3 = -1: -2. y: side 8 * 3 / 16 = 1, diagonal 3, (3 - 1) * 1
    // / 3 + 1 = 1, where the drawing's is 2.
    assert_eq!(fine_point(&camera, [161, 163], 1), [398, 178]);
    assert_eq!(camera.project_fine([161, 163], 1, 0), [398, 179]);
    // Near, with nothing to cut, the two agree.
    camera.zoom = Zoom::Near;
    assert_eq!(
        fine_point(&camera, [163, 167], 1),
        camera.project_fine([163, 167], 1, 0)
    );
}

#[test]
fn terrain_heights_raise_and_slant_fine_point() {
    use sims_render::camera::{Walls, Zoom};
    let camera = Camera {
        zoom: Zoom::Far,
        rotation: 0,
        level: 1,
        origin: [400, 100],
        walls: Walls::Up,
        focus: sims_render::Focus::default(),
    };
    // A flat elevated tile raises y by `h << (zoom + 1)` without
    // changing x or the sub-tile step.
    let flat = fine_point(&camera, [163, 161], 1);
    assert_eq!(
        fine_point_with_heights(&camera, [163, 161], 1, [6, 6, 6, 6]),
        [flat[0], flat[1] - (6 << 2)]
    );
    // Sloped tile: top=6, right=2, bottom=0, left=4.
    // Diagonal (fx == fy == 8): corner raised by 6*4=24, step down by
    // ((6 - 0 + 4) << 2) * 8 / 16 = 20 (vs flat 8).
    let diag_flat = fine_point(&camera, [168, 168], 1);
    assert_eq!(
        fine_point_with_heights(&camera, [168, 168], 1, [4, 6, 2, 0]),
        [diag_flat[0], diag_flat[1] - 24 + 12]
    );
    // fx > fy (fx=8, fy=4): side = ((6-2+2)<<2)*8/16 = 12,
    // diagonal = ((6-0+4)<<2)*8/16 = 20 -> dy = (20-12)*4/8 + 12 = 16.
    let right_base = camera.project([10, 10], 1, 6);
    assert_eq!(
        fine_point_with_heights(&camera, [168, 164], 1, [4, 6, 2, 0]),
        [right_base[0] + 4, right_base[1] + 16]
    );
    // fx < fy (fx=4, fy=8): side = ((6-4+2)<<2)*8/16 = 8,
    // diagonal = ((6-0+4)<<2)*8/16 = 20 -> dy = (20-8)*4/8 + 8 = 14.
    assert_eq!(
        fine_point_with_heights(&camera, [164, 168], 1, [4, 6, 2, 0]),
        [right_base[0] - 4, right_base[1] + 14]
    );
}

#[test]
fn tile_corners_rotate_and_zero_the_border() {
    use sims_render::camera::{Walls, Zoom};
    let mut world = World::empty();
    world.size = 52;
    let full = sims_render::lot::FULL * sims_render::lot::FULL;
    for (id, stride) in [(0, 4), (1, 1), (2, 8), (101, 1), (102, 8)] {
        world.arrays.insert(
            id,
            sims_formats::lot::Array {
                width: sims_render::lot::FULL,
                height: sims_render::lot::FULL,
                stride,
                encoding: 0,
                data: vec![0; full * stride],
            },
        );
    }
    // Set inner tile (10, 20) to [1, 2, 3, 4] and border tile (0, 20)
    // to [9, 9, 9, 9].
    let cell = |x: usize, y: usize| (x * sims_render::lot::FULL + y) * 4;
    let arr0 = world.arrays.get_mut(&0).unwrap();
    arr0.data[cell(10, 20)..cell(10, 20) + 4].copy_from_slice(&[1, 2, 3, 4]);
    arr0.data[cell(0, 20)..cell(0, 20) + 4].copy_from_slice(&[9, 9, 9, 9]);
    let lot = sims_render::Lot::from_world(&world).unwrap();

    let expected = [[1, 2, 3, 4], [4, 1, 2, 3], [3, 4, 1, 2], [2, 3, 4, 1]];
    for rotation in 0u8..4 {
        let camera = Camera {
            zoom: Zoom::Far,
            rotation,
            level: 1,
            origin: [0, 0],
            walls: Walls::Up,
            focus: sims_render::Focus::default(),
        };
        let view_inner = camera.rotate_tile([10, 20]);
        assert_eq!(
            tile_corners(&lot, &camera, view_inner),
            expected[usize::from(rotation)],
            "rotation {rotation}"
        );
        // Border tile is zeroed by 0x4a9c50 / 0x4a9dc7.
        let view_border = camera.rotate_tile([0, 20]);
        assert_eq!(tile_corners(&lot, &camera, view_border), [0; 4]);
    }
}

#[test]
fn a_requests_object_is_widened_with_its_sign() {
    let play = event(sims_vm::SoundEvent::Play {
        object: -4,
        name: "door_open".into(),
    });
    assert!(
        matches!(&play, SoundEvent::Play { object: 0xffff_fffc, name } if name == "door_open"),
        "{play:?}"
    );
    let SoundEvent::Play { object, .. } = play else {
        unreachable!()
    };
    assert_eq!(object as i32, -4, "the player reads it back as -4");
    let stop = event(sims_vm::SoundEvent::Stop { object: -32768 });
    assert!(
        matches!(
            stop,
            SoundEvent::StopObject {
                object: 0xffff_8000
            }
        ),
        "{stop:?}"
    );
    let stop = event(sims_vm::SoundEvent::Stop { object: 12 });
    assert!(
        matches!(stop, SoundEvent::StopObject { object: 12 }),
        "{stop:?}"
    );
}

#[test]
fn feed_starts_focused_like_app_constructor() {
    assert!(Feed::default().focused());
}

#[test]
fn voice_stereo_gains_pan_left_center_and_right() {
    assert_eq!(
        voice_stereo_gains(0, Some(SpatialAttenuation::FULL)),
        [0.0, 0.0]
    );

    let [cl, cr] = voice_stereo_gains(
        10,
        Some(SpatialAttenuation {
            volume: 1024,
            pan: 512,
        }),
    );
    assert!(
        cl > 0.9 && (cl - cr).abs() < 1e-4,
        "center pan must be balanced: [{cl}, {cr}]"
    );

    let [ll, lr] = voice_stereo_gains(
        10,
        Some(SpatialAttenuation {
            volume: 1024,
            pan: 0,
        }),
    );
    assert!(
        ll > 0.9 && lr < ll * 0.1,
        "left pan must favor left: [{ll}, {lr}]"
    );

    let [rl, rr] = voice_stereo_gains(
        10,
        Some(SpatialAttenuation {
            volume: 1024,
            pan: 1024,
        }),
    );
    assert!(
        rr > 0.9 && rl < rr * 0.1,
        "right pan must favor right: [{rl}, {rr}]"
    );

    let [ul, ur] = voice_stereo_gains(10, None);
    assert_eq!(
        [ul, ur],
        [cl, cr],
        "UI/CAF preview must be centered at full volume"
    );
}

#[test]
fn ambience_zone_and_mode_match_191_lot_assignments() {
    // 0x4f2419..0x4f2468: waterfront downtown (28..=29) & beach resort (46..=48) -> mode 1
    for lot in [28, 29, 46, 47, 48] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::VacationBeach);
        assert_eq!(ambience_mode_for_lot(lot), 1);
    }
    // Inland downtown (21..=27, 30) & forest resort (43..=45) -> mode 2
    for lot in [21, 25, 27, 30] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::Downtown);
        assert_eq!(ambience_mode_for_lot(lot), 2);
    }
    for lot in [43, 44, 45] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::VacationForest);
        assert_eq!(ambience_mode_for_lot(lot), 2);
    }
    // Snow resort (40..=42) -> snow zone, backyard FSC mode 0
    for lot in [40, 41, 42] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::VacationSnow);
        assert_eq!(ambience_mode_for_lot(lot), 0);
    }
    // Studio district (81..=89) -> mode 0
    assert_eq!(ambience_zone_for_lot(85), AmbienceZone::StudioTown);
    assert_eq!(ambience_mode_for_lot(85), 0);
    // Magic residential (90..=92) -> mode 3; community (93..=98) -> mode 0 (`0x4f244b`)
    for lot in [90, 91, 92] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::MagicTown);
        assert_eq!(ambience_mode_for_lot(lot), 3);
    }
    for lot in [93, 95, 98] {
        assert_eq!(ambience_zone_for_lot(lot), AmbienceZone::MagicTown);
        assert_eq!(ambience_mode_for_lot(lot), 0);
    }
    assert_eq!(ambience_zone_for_lot(5), AmbienceZone::Residential);
    assert_eq!(ambience_mode_for_lot(5), 0);
}

#[test]
fn lot_music_mode_matches_191_residential_and_community_rules() {
    // Residential lots (including magic residential 90..=92, 0x4ce805)
    assert_eq!(
        lot_music_mode_for_lot(Mode::Live, 5, Some(1)),
        Some(MusicMode::Live)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 5, Some(1)),
        Some(MusicMode::Buy)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Build, 5, Some(1)),
        Some(MusicMode::Build)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Options, 5, Some(1)),
        Some(MusicMode::Options)
    );
    // Unzoned non-destination lots follow residential Buy/Build (not Unleashed).
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 69, None),
        Some(MusicMode::Buy)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Build, 69, None),
        Some(MusicMode::Build)
    );
    for lot in 90..=92 {
        assert_eq!(
            lot_music_mode_for_lot(Mode::Buy, lot, Some(1)),
            Some(MusicMode::MagicTownBuy)
        );
        assert_eq!(
            lot_music_mode_for_lot(Mode::Build, lot, Some(1)),
            Some(MusicMode::MagicTownBuild)
        );
    }

    // Community / destination Buy (`0x4ce6ed..0x4ce758`):
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 25, None),
        Some(MusicMode::Downtown)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 42, None),
        Some(MusicMode::Vacation)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 69, Some(2)),
        Some(MusicMode::Unleashed)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 85, None),
        Some(MusicMode::Superstar)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 95, Some(2)),
        Some(MusicMode::MagicTown)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 95, None),
        Some(MusicMode::MagicTown)
    );

    // Community / destination Build (`0x4ce77d..0x4ce781`): exits without changing music.
    for (lot, zoning) in [
        (25, None),
        (42, None),
        (69, Some(2)),
        (85, None),
        (95, Some(2)),
    ] {
        assert_eq!(
            lot_music_mode_for_lot(Mode::Build, lot, zoning),
            None,
            "community Build on lot {lot} must leave music untouched"
        );
    }

    // Rezoned residential lot 69 uses residential Buy/Build music.
    assert_eq!(
        lot_music_mode_for_lot(Mode::Buy, 69, Some(1)),
        Some(MusicMode::Buy)
    );
    assert_eq!(
        lot_music_mode_for_lot(Mode::Build, 69, Some(1)),
        Some(MusicMode::Build)
    );
    // Lot-ID helper infers fixed destination zoning accurately.
    assert_eq!(lot_music_mode(Mode::Buy, 25), MusicMode::Downtown);
    assert_eq!(lot_music_mode(Mode::Buy, 46), MusicMode::Vacation);
    assert_eq!(lot_music_mode(Mode::Buy, 82), MusicMode::Superstar);
    assert_eq!(lot_music_mode(Mode::Buy, 95), MusicMode::MagicTown);
    assert_eq!(lot_music_mode(Mode::Buy, 91), MusicMode::MagicTownBuy);
}

#[test]
fn open_pack_mixer_uses_directsound_db_curve_spatial_pan_and_focus_gating() {
    let make_mono_wav = |sample: i16, frames: usize| -> Vec<u8> {
        let data_bytes = (frames * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&RATE.to_le_bytes());
        out.extend_from_slice(&(RATE * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for _ in 0..frames {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    };

    let mut wavs = BTreeMap::new();
    wavs.insert("beep".to_owned(), make_mono_wav(10_000, 128));
    let mut mixer = Mixer::open_pack(&wavs);

    // Place object 7 on the far left of the screen at Near zoom on floor 0.
    let mut snap = Snapshot::default();
    snap.positions.insert(7, [10, 10, 0]);
    snap.screen.insert(
        7,
        Projection {
            at: [0, 300],
            screen: [800, 600],
            zoom: 3,
            shown_level: 0,
        },
    );
    mixer.input(Input::Sources(Arc::new(snap)));
    mixer.input(Input::FxVolume(5));
    mixer.input(Input::Events(vec![SoundEvent::Play {
        object: 7,
        name: "beep".into(),
    }]));
    let pcm = mixer.render(16);
    let [gl, gr] = slider_stereo_gains(
        5,
        Some(
            SpatialAttenuation::from_projection(
                SPL_NORMAL,
                0,
                &Projection {
                    at: [0, 300],
                    screen: [800, 600],
                    zoom: 3,
                    shown_level: 0,
                },
            )
            .unwrap(),
        ),
    );
    assert_eq!(pcm[0], (10_000.0 * gl).round() as i16);
    assert_eq!(pcm[1], (10_000.0 * gr).round() as i16);
    assert!(
        pcm[0] > 0 && pcm[0] > pcm[1],
        "left-of-center emitter must favor left channel: [{}, {}]",
        pcm[0],
        pcm[1]
    );

    // Moving to another floor (shown_level = 1 vs object level = 0) attenuates by 3/5.
    let mut other_floor = Snapshot::default();
    other_floor.positions.insert(7, [10, 10, 0]);
    other_floor.screen.insert(
        7,
        Projection {
            at: [400, 300],
            screen: [800, 600],
            zoom: 3,
            shown_level: 0,
        },
    );
    mixer.input(Input::Events(vec![SoundEvent::StopAll]));
    mixer.input(Input::FxVolume(10));
    mixer.input(Input::Sources(Arc::new(other_floor.clone())));
    mixer.input(Input::Events(vec![SoundEvent::Play {
        object: 7,
        name: "beep".into(),
    }]));
    let same_floor_pcm = mixer.render(16);
    other_floor.screen.get_mut(&7).unwrap().shown_level = 1;
    mixer.input(Input::Sources(Arc::new(other_floor)));
    let diff_floor_pcm = mixer.render(16);
    assert!(
        diff_floor_pcm[0] > 0 && diff_floor_pcm[0] < same_floor_pcm[0],
        "other-floor attenuation must reduce amplitude: same={}, diff={}",
        same_floor_pcm[0],
        diff_floor_pcm[0]
    );

    // Unfocused (`Active(false)`) must drop new one-shot clips rather than
    // queueing them to blast on refocus.
    mixer.input(Input::Events(vec![SoundEvent::StopAll]));
    mixer.input(Input::Active(false));
    mixer.input(Input::Events(vec![SoundEvent::Play {
        object: 7,
        name: "beep".into(),
    }]));
    assert_eq!(mixer.active_open_pack_clips(), 0);
    mixer.input(Input::Active(true));
    assert!(mixer.render(16).iter().all(|&s| s == 0));
}

#[test]
fn feed_observe_shell_input_tracks_volumes_music_mode_and_stop_all() {
    let mut feed = Feed::default();
    feed.observe_shell_input(&Input::FxVolume(4));
    feed.observe_shell_input(&Input::MusicVolume(6));
    feed.observe_shell_input(&Input::VoxVolume(8));
    feed.observe_shell_input(&Input::MusicMode(MusicMode::Neighborhood));
    assert_eq!(feed.volumes, [4, 6, 8]);
    assert_eq!(feed.music_mode, Some(MusicMode::Neighborhood));

    let mut sent = Vec::new();
    feed.sync_volume_steps([4, 6, 8], |input| sent.push(input));
    assert!(
        sent.is_empty(),
        "already-synced shell volumes must not re-send"
    );

    feed.observe_shell_input(&Input::Events(vec![SoundEvent::StopAll]));
    assert_eq!(feed.music_mode, None);
}

#[test]
fn speed_register_buckets_the_speed_as_0x573686_does() {
    use sims_sim::speed::{FAST, IDLE, NORMAL, ULTRA};
    for (level, value) in [
        (0, 0),
        (NORMAL, 0),
        (800, 0),
        (801, 1),
        (FAST, 1),
        (960, 1),
        (961, 2),
        (ULTRA, 2),
        (IDLE, 2),
    ] {
        assert_eq!(speed_register(level), value, "level {level}");
    }
}

#[test]
fn the_speed_register_is_set_before_the_next_event_not_at_once() {
    let mut mixer = Mixer::open_pack(&BTreeMap::new());
    // Globals start at 0 and nothing sets the register until an event.
    assert_eq!(mixer.speed_global(), 0);
    mixer.input(Input::Speed(sims_sim::speed::ULTRA));
    assert_eq!(mixer.speed_global(), 0, "a speed alone sets nothing");
    mixer.input(Input::Events(Vec::new()));
    assert_eq!(mixer.speed_global(), 0, "no events, no handler call");
    mixer.input(Input::Events(vec![SoundEvent::Pause]));
    assert_eq!(mixer.speed_global(), 2);
    mixer.input(Input::Speed(sims_sim::speed::FAST));
    assert_eq!(mixer.speed_global(), 2);
    // The first hour is not an event; a changed one is (kind 33).
    mixer.input(Input::Hour(5));
    assert_eq!(mixer.speed_global(), 2);
    mixer.input(Input::Hour(6));
    assert_eq!(mixer.speed_global(), 1);
    mixer.input(Input::Speed(sims_sim::speed::NORMAL));
    mixer.input(Input::Camera);
    assert_eq!(mixer.speed_global(), 0);
}

#[test]
fn midnight_runs_no_kind_33() {
    let mut mixer = Mixer::open_pack(&BTreeMap::new());
    mixer.input(Input::Hour(23));
    mixer.input(Input::Speed(sims_sim::speed::ULTRA));
    // 0x46d3fe: the day's signal (0xdc) replaces the minute's, and its
    // case sends nothing; so no event, and the register stays unset.
    mixer.input(Input::Hour(0));
    assert_eq!(mixer.speed_global(), 0);
    mixer.input(Input::Hour(1));
    assert_eq!(mixer.speed_global(), 2);
}

#[test]
fn setting_the_clock_runs_kind_33_even_to_midnight_or_the_same_hour() {
    // 0x46d86f raises the minute's signal (0x46d87a) whatever the hour
    // was, and the hour cheat (0x4f91ba) sets minute 0: kind 33 each time.
    let mut mixer = Mixer::open_pack(&BTreeMap::new());
    mixer.input(Input::Hour(23));
    mixer.input(Input::Speed(sims_sim::speed::ULTRA));
    mixer.input(Input::ClockSet(0));
    assert_eq!(mixer.speed_global(), 2);
    let mut mixer = Mixer::open_pack(&BTreeMap::new());
    mixer.input(Input::Hour(9));
    mixer.input(Input::Speed(sims_sim::speed::ULTRA));
    mixer.input(Input::ClockSet(9));
    assert_eq!(mixer.speed_global(), 2);
}

#[test]
fn a_floor_change_or_a_resize_is_no_camera_move() {
    let shot = Shot {
        origin: [10, 20],
        zoom: 1,
        rotation: 0,
        level: 1,
        size: [800, 600],
    };
    // 0x4cee08 -> 0x4a80c7 sends no kind 33, nor does a size: a resize
    // recentres the origin on the lot point in the middle.
    assert!(!shot.moved(&Shot { level: 2, ..shot }));
    let mut view = crate::view::View::new([800, 600], [512, 512], 0);
    let before = Shot::of(&view.camera, view.size);
    view.resize([1024, 768]);
    let after = Shot::of(&view.camera, view.size);
    assert_ne!(before.origin, after.origin);
    assert!(!before.moved(&after));
    // A scroll in the same frame as the resize still counts.
    let scrolled = Shot {
        origin: [after.origin[0] + 8, after.origin[1]],
        ..after
    };
    assert!(before.moved(&scrolled));
    // A scroll (0x4a8d38), a zoom (0x4ced58) and a turn (0x4a80bb) do.
    assert!(shot.moved(&Shot {
        origin: [11, 20],
        ..shot
    }));
    assert!(shot.moved(&Shot { zoom: 2, ..shot }));
    assert!(shot.moved(&Shot {
        rotation: 1,
        ..shot
    }));
}
