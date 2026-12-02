//! Levels, the level fade, and where people and held objects stand.

use super::*;

#[test]
fn a_3d_graphic_shows_on_the_inner_tiles_of_the_levels_shown() {
    assert!(tile_shown(64, [1, 62, 1], 1));
    assert!(tile_shown(64, [62, 1, 1], 2));
    for tile in [[0, 5, 1], [5, 0, 1], [63, 5, 1], [5, 63, 1], [5, 5, 2]] {
        assert!(!tile_shown(64, tile, 1), "{tile:?}");
    }
    let mut person = crate::person::tests::blank_person();
    person.data = vec![0; 80];
    assert!(person_shown(64, [5, 5, 1], 1, &person));
    assert!(!person_shown(64, [5, 5, 2], 1, &person));
    assert!(!person_shown(64, [0, 5, 1], 1, &person));
    person.data[SHOWN_FROM_BELOW] = 1;
    assert!(person_shown(64, [5, 5, 2], 1, &person));
    // Whatever the tile, but only from the level right below.
    assert!(person_shown(64, [0, 5, 2], 1, &person));
    assert!(!person_shown(64, [5, 5, 3], 1, &person));
    assert!(!person_shown(64, [0, 5, 1], 1, &person));
}

#[test]
fn a_level_fades_to_a_new_one_over_a_quarter_second() {
    let mut fade = LevelFade::at_once(0.5);
    assert_eq!(fade.level(7), 0.5);
    assert!(!fade.fading(7));
    // Too near to start a fade.
    fade.follow(0.5009, 1000);
    assert_eq!(fade.level(1000), 0.5);
    fade.follow(1.0, 1000);
    assert_eq!(fade.level(1000), 0.5);
    assert!(fade.fading(1000));
    assert!((fade.level(1125) - 0.75).abs() < 1e-6);
    // The same level again does not start over.
    fade.follow(1.0, 1125);
    assert!((fade.level(1200) - 0.9).abs() < 1e-6);
    // Turned back half way, it starts from where it is.
    let mut back = fade;
    back.follow(0.5, 1125);
    assert!((back.level(1125) - 0.75).abs() < 1e-6);
    assert!((back.level(1250) - 0.625).abs() < 1e-6);
    assert_eq!(back.level(1375), 0.5);
    assert!(fade.fading(1249) && !fade.fading(1250));
    assert_eq!(fade.level(1250), 1.0);
    assert_eq!(fade.level(9000), 1.0);
    // A clock set back ends it; one that wraps does not.
    assert_eq!(fade.level(10), 1.0);
    let mut wrapping = LevelFade::at_once(0.5);
    wrapping.follow(1.0, u32::MAX - 99);
    assert!((wrapping.level(25) - 0.75).abs() < 1e-6);
}
/// A person's root lands on the lot where the lot renderer projects
/// the person's position, at every zoom and rotation and on both
/// levels, raised as the renderer raises a point.
#[test]
fn a_person_stands_where_the_lot_renderer_projects_their_position() {
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            let c = camera(zoom, rotation);
            let view = View::new(&c);
            for [x, y] in [[0, 0], [37, 5], [360, 376], [1000, 17]] {
                let mut animator = Animator::new(0);
                animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                let root = placement(&animator).unwrap();
                let (fine, elevation) = view.place(root.translation);
                let expected = c.rotate_fine([x, y]);
                assert!(
                    (fine[0] - expected[0] as f32).abs() < 1e-3
                        && (fine[1] - expected[1] as f32).abs() < 1e-3,
                    "{zoom:?} {rotation}: {fine:?} != {expected:?}"
                );
                assert_eq!(elevation, 0.0);
                for level in [1, 2] {
                    // Elevations a whole number of this zoom's pixels.
                    for up in [0, 16, 64] {
                        let e = up * zoom.near_scale();
                        let [sx, sy] = view.screen(expected.map(|v| v as f32), e as f32, level);
                        let [px, py] = c.project_fine(expected, level, e);
                        assert_eq!(
                            [sx.floor() as i32, sy.floor() as i32],
                            [px + 1, py],
                            "{zoom:?} {rotation} {level} {up}"
                        );
                    }
                }
            }
        }
    }
}

/// A posed point goes to the lot renderer as the lot's own position,
/// whatever the view: a person's root at fine (x, y) on the terrain is
/// [x, y, altitude] at every zoom and rotation, as an object's pose is
/// (no level offset: `0x4b9716` takes it off before `0x4b9991`).
#[test]
fn a_posed_point_goes_to_the_lot_as_an_objects_pose() {
    let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            let view = View::new(&camera(zoom, rotation));
            for [x, y] in [[0, 0], [37, 5], [360, 376], [1000, 17]] {
                let mut animator = Animator::new(0);
                animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                let mut root = placement(&animator).unwrap().translation;
                root.y = 2.0 * step;
                let [lx, ly, lz] = view.lot_point(root);
                assert!(
                    (lx - x as f32).abs() < 1e-3
                        && (ly - y as f32).abs() < 1e-3
                        && (lz - 2.0).abs() < 1e-3,
                    "{zoom:?} {rotation}: {:?} != {:?}",
                    [lx, ly, lz],
                    [x, y, 2]
                );
            }
        }
    }
}

/// What a Sim holds is drawn on the Sim's hand. The person's draw
/// projects the hand's vertex ([`View::place_on`], [`View::screen`]).
/// The held object goes to the lot renderer as an attach point
/// ([`View::lot_point`]), which places it as a moved object
/// (`place_moved`, the original's `0x4b9991`): its fine position
/// rounded, turned by the camera, projected on its level, and raised
/// `2 << zoom` pixels per height unit, one column right. Both land on
/// the same pixel, give or take the whole fine position the sprite is
/// placed at, at every zoom, rotation and level. Upstairs the hand carries the original's level offset
/// (`0x5922d2`) and the sprite the floor's height, which differ by a
/// third of a near-zoom pixel.
#[test]
fn a_held_object_is_placed_on_the_hand_that_holds_it() {
    let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            let c = camera(zoom, rotation);
            let view = View::new(&c);
            for [x, y] in [[37, 5], [360, 376], [1000, 17]] {
                let mut animator = Animator::new(0);
                animator.position = [x as f32, y as f32, 3.0].map(F32::from_f32);
                let root = placement(&animator).unwrap().translation;
                // A palm in front of the chest, off to one side, on
                // ground two terrain steps up.
                for offset in [
                    Vec3::new(0.0, 0.0, 0.0),
                    Vec3::new(0.3, 3.4, -0.6),
                    Vec3::new(-1.1, 2.2, 0.9),
                ] {
                    let hand = root + Vec3::new(0.0, 2.0 * step, 0.0) + offset;
                    let [lx, ly, lz] = view.lot_point(hand);
                    for level in [1, 2] {
                        let (fine, elevation) = view.place_on(hand, level);
                        let vertex = view.screen(fine, elevation, level);
                        let rounded = [(lx + 0.5).trunc() as i32, (ly + 0.5).trunc() as i32];
                        let rise = (lz * (2u32 << zoom.level()) as f32 + 0.5).trunc() as i32;
                        let [sx, sy] = c.project_fine(c.rotate_fine(rounded), level, 0);
                        let sprite = [sx + 1, sy - rise];
                        let miss = [
                            (vertex[0].floor() as i32 - sprite[0]).abs(),
                            (vertex[1].floor() as i32 - sprite[1]).abs(),
                        ];
                        // The sprite stands at a whole fine position,
                        // which moves it up to one fine unit on screen.
                        let shift = zoom.level();
                        let slack = [(8 << shift) / 16 + 1, (4 << shift) / 16 + 1];
                        assert!(
                            miss[0] <= slack[0] && miss[1] <= slack[1],
                            "{zoom:?} {rotation} level {level} at {offset:?}: hand {vertex:?}, \
                             sprite {sprite:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A person upstairs stands where the original's level offset puts
/// them: 232.33 near-zoom pixels above where they would stand on the
/// ground floor, straight up, and a sixth of a tile nearer along both
/// of the view's axes, at every zoom and rotation.
#[test]
fn a_person_upstairs_takes_the_originals_level_offset() {
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            let view = View::new(&camera(zoom, rotation));
            let p = Vec3::new(-7.0, 0.25, -11.0);
            let (low, low_up) = view.place_on(p, 1);
            assert_eq!((low, low_up), view.place(p));
            let (high, high_up) = view.place_on(p, 2);
            for axis in 0..2 {
                assert!(
                    (high[axis] - low[axis] - 8.0 / 3.0).abs() < 1e-3,
                    "{zoom:?} {rotation}"
                );
            }
            let a = view.screen(low, low_up, 1);
            let b = view.screen(high, high_up, 2);
            let scale = zoom.near_scale() as f32;
            assert!(
                (b[0] - a[0]).abs() < 1e-3,
                "{zoom:?} {rotation}: {a:?} {b:?}"
            );
            assert!(
                (a[1] - b[1] - 232.33 / scale).abs() < 0.01,
                "{zoom:?} {rotation}: {} px up",
                a[1] - b[1]
            );
        }
    }
}

/// A person upstairs is as deep as the original's projection of the
/// model its level's offset moved (0x5922d2..0x592394, 0x49b8c4): the
/// floor's height goes through the same height term as any other, not
/// the lot's per-level depth. On level 1 it is the lot's own depth.
#[test]
fn a_person_upstairs_is_as_deep_as_their_moved_model() {
    for zoom in Zoom::ALL {
        for rotation in 0..4 {
            let camera = camera(zoom, rotation);
            let (view, depth) = (View::new(&camera), Depth::new(&camera));
            let p = Vec3::new(-7.0, 0.25, -11.0);
            let (fine, up) = view.place_on(p, 1);
            assert_eq!(person_depth(&depth, fine, up, 1), depth.point(fine, up, 1));
            for level in 2..=5 {
                let (fine, up) = view.place_on(p, level);
                let (moved, moved_up) = view.place(p + view.level_lift(level));
                let want = depth.point(moved, moved_up, 1);
                let got = person_depth(&depth, fine, up, level);
                assert!(
                    (got - want).abs() < 0.05,
                    "{zoom:?} {rotation} {level}: {got} {want}"
                );
                // Farther than the lot's own per-level depth places it.
                assert!(got > depth.point(fine, up, level));
            }
        }
    }
}

/// A step of the lot's altitude lifts a person as far on screen as it
/// lifts the lot renderer's ground: 16 near-zoom pixels.
#[test]
fn an_altitude_step_lifts_a_person_as_it_lifts_the_ground() {
    let view = View::new(&camera(Zoom::Near, 0));
    let step = sims_sim::head::terrain_height(F32::from_f32(1.0)).to_f32();
    let (_, elevation) = view.place(Vec3::new(0.0, step, 0.0));
    assert!((elevation - 16.0).abs() < 1e-3, "{elevation}");
}
