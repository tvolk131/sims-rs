//! Which rectangles a scrolled lot pass repaints.

use super::super::scroll::{repaint_rects, tidy};
use super::*;
use crate::grass::Column;

fn column(x: i32, y: i32, height: i32) -> Column {
    Column {
        x,
        y,
        height,
        shade: [0; 2],
        color: [0; 2],
    }
}

#[test]
fn a_scroll_is_worth_it_while_it_exposes_at_most_half_the_frame() {
    assert!(!worth_scrolling(100, 80, [0, 0]));
    assert!(worth_scrolling(100, 80, [1, 0]));
    assert!(worth_scrolling(100, 80, [-50, 0]));
    assert!(!worth_scrolling(100, 80, [-51, 0]));
    assert!(worth_scrolling(100, 80, [0, 40]));
    assert!(!worth_scrolling(100, 80, [0, -41]));
    // Both strips together.
    assert!(worth_scrolling(100, 80, [25, 20]));
    assert!(!worth_scrolling(100, 80, [26, 20]));
    assert!(!worth_scrolling(100, 80, [i32::MIN, 0]));
}

#[test]
fn a_canvas_past_the_grids_fixed_point_range_never_scrolls() {
    let most = i16::MAX as usize;
    assert!(worth_scrolling(most, most, [1, 1]));
    assert!(!worth_scrolling(most + 1, 100, [1, 0]));
    assert!(!worth_scrolling(100, most + 1, [0, 1]));
}

#[test]
fn the_clip_rows_of_a_viewport_at_the_end_of_the_range_saturate() {
    let view = ViewDependence::new();
    for dy in [2, -2] {
        let rects = repaint_rects([100, 80], i32::MAX, [0, dy], [0, 0], &view, &view);
        if dy < 0 {
            assert!(
                rects.contains(&[0, i32::MAX - 2, 100, i32::MAX]),
                "{rects:?}"
            );
        }
        // Clamped to the canvas, only the exposed strip is left.
        let strip = if dy > 0 {
            [0, 0, 100, 2]
        } else {
            [0, 78, 100, 80]
        };
        assert_eq!(tidy(rects, 100, 80), vec![strip], "{dy}");
    }
}

#[test]
fn tidying_clamps_drops_empty_rects_and_merges_what_costs_nothing_more() {
    let tidied = tidy(
        vec![
            [-5, -5, 20, 3],
            [0, 3, 20, 6],
            [4, 4, 6, 5],
            [0, 50, 20, 60],
            [30, 0, 40, 10],
            [0, 15, 3, 20],
        ],
        20,
        20,
    );
    assert_eq!(tidied, vec![[0, 0, 20, 6], [0, 15, 3, 20]]);
}

#[test]
fn a_sideways_scroll_repaints_only_the_strip_it_exposes() {
    let mut previous = ViewDependence::new();
    let mut view = ViewDependence::new();
    // Grass cut off at the top changes nothing sideways: its rows stay.
    previous.note_grass_column(&column(8, -3, 10), 60);
    view.note_grass_column(&column(12, -3, 10), 60);
    let rects = repaint_rects([100, 80], 60, [7, 0], [0, 0], &previous, &view);
    assert_eq!(tidy(rects, 100, 80), vec![[0, 0, 7, 80]]);
    let rects = repaint_rects([100, 80], 60, [-9, 0], [0, 0], &previous, &view);
    assert_eq!(tidy(rects, 100, 80), vec![[91, 0, 100, 80]]);
}

#[test]
fn an_upright_scroll_repaints_the_clip_rows_and_cut_grass_of_both_frames() {
    let mut previous = ViewDependence::new();
    let mut view = ViewDependence::new();
    // Cut at the top: rows [0, 7) now, [0, 4) before the move.
    view.note_grass_column(&column(0, -3, 10), 60);
    previous.note_grass_column(&column(30, -6, 10), 60);
    // Cut at the viewport's bottom (60): from row 55 now, 50 before.
    view.note_grass_column(&column(40, 55, 10), 60);
    previous.note_grass_column(&column(44, 50, 30), 60);
    // A column inside the viewport is cut nowhere.
    view.note_grass_column(&column(60, 20, 10), 60);
    let rects = repaint_rects([100, 80], 60, [0, 2], [0, 0], &previous, &view);
    assert_eq!(
        tidy(rects, 100, 80),
        vec![
            // The exposed rows, the cut grass at the top now and before.
            [0, 0, 100, 7],
            // The rows whose side of the clip the move changes, and the
            // cut grass at the bottom now and before (moved down by 2).
            [0, 52, 100, 62],
        ]
    );
}
