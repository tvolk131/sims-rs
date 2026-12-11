//! Panning: the lot cache's scrolled frames against uncached ones, as
//! [`Game::render`] draws them and as [`Game::under`] picks from them, and
//! how often a pan's frame is drawn twice.

use super::*;
use sims_render::{CacheHit, Walls};

/// Opens House05 in Live Mode at 1024×768, paused.
fn open_house05() -> Option<Game> {
    let root = std::env::var_os("SIMS_INSTALL").map(PathBuf::from)?;
    let house = root.join("UserData/Houses/House05.iff");
    let mut game = Game::open(&Options {
        install: root,
        house,
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .expect("open House05");
    game.resize([1024, 768]);
    game.set_mode(Mode::Live);
    Some(game)
}

/// [`Game::render`], reporting how the lot cache drew the frame first and
/// whether it drew the frame twice.
fn render_counting(game: &mut Game) -> (CacheHit, bool) {
    game.deliver_lot_removals();
    let pointed_before = game.pointed();
    game.draw();
    let first = game.lot_cache.last_hit();
    let again = game.follow() || game.pointed() != pointed_before;
    if again {
        game.prev_steady_key = None;
        game.present_damage = None;
        game.hud.reuse_needs_trend_for_redraw();
        game.draw();
    }
    game.buy_popup_up =
        game.hud.controls.mode == Mode::Buy && game.hud.buy_layout().popup.is_some();
    (first, again)
}

/// Points over the lot, inside the house viewport.
const PROBES: [[i32; 2]; 6] = [
    [512, 300],
    [300, 250],
    [700, 420],
    [420, 520],
    [600, 180],
    [256, 400],
];

#[test]
fn scrolled_frames_and_picks_match_uncached_frames() {
    let (Some(mut game), Some(mut fresh)) = (open_house05(), open_house05()) else {
        return;
    };
    let deltas: [[i32; 2]; 12] = [
        [10, 6],
        [-14, 4],
        [16, 0],
        [0, -12],
        [9, -9],
        [-7, 7],
        [1, 1],
        [0, -2],
        [-3, 5],
        [64, 0],
        [0, 64],
        [-64, -64],
    ];
    let (mut frames, mut scrolls, mut twice) = (0, 0, 0);
    for walls in [Walls::Up, Walls::Cutaway, Walls::Down] {
        for g in [&mut game, &mut fresh] {
            let _ = g.apply(Move::Walls(walls));
            let _ = g.hover(PROBES[0]);
            let _ = g.render();
        }
        for (i, &delta) in deltas.iter().cycle().take(24).enumerate() {
            for g in [&mut game, &mut fresh] {
                let _ = g.apply(Move::Scroll(delta));
            }
            let (first, again) = render_counting(&mut game);
            twice += usize::from(again);
            fresh.invalidate_lot_cache_surface();
            let _ = fresh.render();
            if walls != Walls::Cutaway {
                // The cutaway follows the view, so a pan may change it.
                frames += 1;
                scrolls += usize::from(first == CacheHit::Scroll);
            }
            assert_eq!(game.view.camera, fresh.view.camera);
            assert!(
                game.canvas.color == fresh.canvas.color
                    && game.canvas.depth == fresh.canvas.depth
                    && game.canvas.ids() == fresh.canvas.ids(),
                "{walls:?} frame {i}: the scrolled frame differs from the uncached one"
            );
            assert_eq!(
                game.lot_depth_slice(),
                fresh.lot_depth_slice(),
                "{walls:?} frame {i}: lot depth"
            );
            assert_eq!(
                PROBES.map(|point| game.under(point)),
                PROBES.map(|point| fresh.under(point)),
                "{walls:?} frame {i}: picks"
            );
        }
    }
    eprintln!("walls up/down pan frames {frames}, scrolled {scrolls}; drawn twice {twice} of 72");
    assert!(
        scrolls * 2 > frames,
        "most pan frames scroll ({scrolls} of {frames})"
    );
}

/// [`Game::render`] with the lot cache dropped before each of its draws,
/// so that every lot pass is painted whole.
fn render_uncached(game: &mut Game) {
    game.deliver_lot_removals();
    let pointed_before = game.pointed();
    game.invalidate_lot_cache_surface();
    game.draw();
    if game.follow() || game.pointed() != pointed_before {
        game.prev_steady_key = None;
        game.present_damage = None;
        game.hud.reuse_needs_trend_for_redraw();
        game.invalidate_lot_cache_surface();
        game.draw();
    }
    game.buy_popup_up =
        game.hud.controls.mode == Mode::Buy && game.hud.buy_layout().popup.is_some();
}

/// A pan under a pointer that stands still, with the clock running so the
/// objects the pointer leaves and reaches move for a while: the frames
/// drawn again with the new marks patch the cached surface, and every
/// frame and pick matches a frame
/// whose lot passes are painted whole, at each zoom and with the view
/// turned.
#[test]
fn a_pan_under_a_still_pointer_patches_frames_and_picks_as_uncached() {
    let (Some(mut game), Some(mut fresh)) = (open_house05(), open_house05()) else {
        return;
    };
    let deltas: [[i32; 2]; 6] = [[6, 4], [-5, 3], [8, 0], [0, -6], [4, -4], [-3, 5]];
    let pointer = [512 + 37, 768 * 2 / 5];
    let (mut frames, mut patches, mut misses) = (0, 0, 0);
    for (setup, moves) in [
        ("far", &[Move::Walls(Walls::Up)][..]),
        (
            "medium turned",
            &[Move::ZoomIn, Move::Rotate(true), Move::Walls(Walls::Down)][..],
        ),
        (
            "near cutaway",
            &[Move::ZoomIn, Move::Walls(Walls::Cutaway)][..],
        ),
    ] {
        for g in [&mut game, &mut fresh] {
            for &m in moves {
                let _ = g.apply(m);
            }
        }
        for (i, &delta) in deltas.iter().cycle().take(30).enumerate() {
            for g in [&mut game, &mut fresh] {
                let _ = g.apply(Move::Scroll(delta));
                let _ = g.hover(pointer);
                let _ = g.advance(16_667);
            }
            let (_, again) = render_counting(&mut game);
            if again {
                patches += usize::from(game.lot_cache.last_hit() == CacheHit::Patch);
                misses += usize::from(game.lot_cache.last_hit() == CacheHit::Miss);
            }
            frames += 1;
            render_uncached(&mut fresh);
            assert_eq!(game.view.camera, fresh.view.camera);
            assert_eq!(
                game.pointed(),
                fresh.pointed(),
                "{setup} frame {i}: pointed"
            );
            assert!(
                game.canvas.color == fresh.canvas.color
                    && game.canvas.depth == fresh.canvas.depth
                    && game.canvas.ids() == fresh.canvas.ids(),
                "{setup} frame {i}: the patched frame differs from the uncached one"
            );
            assert_eq!(
                game.lot_depth_slice(),
                fresh.lot_depth_slice(),
                "{setup} frame {i}: lot depth"
            );
            assert_eq!(
                PROBES.map(|point| game.under(point)),
                PROBES.map(|point| fresh.under(point)),
                "{setup} frame {i}: picks"
            );
            assert_eq!(
                game.under(pointer),
                fresh.under(pointer),
                "{setup} frame {i}"
            );
        }
    }
    eprintln!("hover pan frames {frames}: drawn again {patches} patched, {misses} repainted");
    assert!(
        patches >= 3 && patches > misses,
        "the pointer's moves patch ({patches} of {frames}, {misses} repainted)"
    );
}

/// Unpaused Live Mode panned by a pointer resting on the view's right
/// edge, at 120 frames a second, alone and with a held arrow key jumping
/// the view 64 pixels back every tenth frame, in Walls Up and Cutaway:
/// every frame, its lot depth and its picks match a frame whose lot
/// passes are painted whole, and most frames scroll or patch the cached
/// surface, the objects the clock moves and the cutaway the pan moves
/// notwithstanding.
#[test]
fn an_unpaused_live_edge_pan_scrolls_frames_and_picks_as_uncached() {
    let (Some(mut game), Some(mut fresh)) = (open_house05(), open_house05()) else {
        return;
    };
    let pointer = [1024 - 10, 768 / 3];
    for g in [&mut game, &mut fresh] {
        let _ = g.set_paused(false);
        assert!(!g.paused());
        let _ = g.apply(Move::ZoomIn);
    }
    for walls in [Walls::Up, Walls::Cutaway] {
        for oscillate in [false, true] {
            let label = format!("{walls:?}{}", if oscillate { " oscillating" } else { "" });
            for g in [&mut game, &mut fresh] {
                let _ = g.apply(Move::Walls(walls));
            }
            let start = game.view.camera.origin;
            let (mut frames, mut kept, mut misses) = (0, 0, 0);
            for i in 0..40 {
                for g in [&mut game, &mut fresh] {
                    let _ = g.hover(pointer);
                    let _ = g.advance(8_333);
                    let _ = g.edge_scroll(8_333);
                    if oscillate && i % 10 == 0 {
                        let _ = g.apply(Move::Scroll([64, 0]));
                    }
                }
                let (first, again) = render_counting(&mut game);
                let last = game.lot_cache.last_hit();
                frames += 1;
                kept += usize::from(
                    [CacheHit::Scroll, CacheHit::Patch].contains(&first)
                        && (!again || last != CacheHit::Miss),
                );
                misses += usize::from(first == CacheHit::Miss);
                render_uncached(&mut fresh);
                assert_eq!(game.view.camera, fresh.view.camera, "{label} frame {i}");
                assert_eq!(
                    game.pointed(),
                    fresh.pointed(),
                    "{label} frame {i}: pointed"
                );
                assert!(
                    game.canvas.color == fresh.canvas.color
                        && game.canvas.depth == fresh.canvas.depth
                        && game.canvas.ids() == fresh.canvas.ids(),
                    "{label} frame {i}: the panned frame differs from the uncached one"
                );
                assert_eq!(
                    game.lot_depth_slice(),
                    fresh.lot_depth_slice(),
                    "{label} frame {i}: lot depth"
                );
                assert_eq!(
                    PROBES.map(|point| game.under(point)),
                    PROBES.map(|point| fresh.under(point)),
                    "{label} frame {i}: picks"
                );
                assert_eq!(
                    game.under(pointer),
                    fresh.under(pointer),
                    "{label} frame {i}"
                );
            }
            assert_ne!(game.view.camera.origin, start, "{label}: the edge pans");
            eprintln!("{label}: {frames} frames, {kept} scrolled or patched, {misses} missed");
            assert!(
                kept * 2 > frames,
                "{label}: only {kept} of {frames} frames scrolled or patched ({misses} missed)"
            );
        }
    }
}
