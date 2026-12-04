//! The tutorial marker, phone book eligibility, portrait tips and the follow toggle.

use super::*;

#[test]
fn the_tutorial_marker_finds_buttons_portraits_and_the_first_relationship_control() {
    let relation = |guid: u32, id: i16| sims_ui::household::Relation {
        guid,
        id,
        daily: 10,
        lifetime: 5,
        friends: false,
        pink_heart: false,
        red_heart: false,
        star: false,
        family: false,
        ..sims_ui::household::Relation::default()
    };
    let items = vec![
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(2, 2, 10, 10),
            kind: sims_ui::hud::Kind::Button {
                id: sims_ui::hud::id::LIVE,
                cells: 4,
                selected: false,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(16, 2, 10, 10),
            kind: sims_ui::hud::Kind::Portrait {
                guid: 0x1111_2222,
                selected: false,
                badge: sims_ui::household::PortraitBadge::None,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(30, 2, 10, 10),
            kind: sims_ui::hud::Kind::Relation {
                relation: relation(0xAAAA_0001, 1),
                lit: false,
            },
            command: None,
        },
        sims_ui::hud::Item {
            rect: sims_ui::frame::Rect::new(44, 2, 10, 10),
            kind: sims_ui::hud::Kind::Relation {
                relation: relation(0xAAAA_0002, 2),
                lit: false,
            },
            command: None,
        },
    ];

    let rect = sims_ui::frame::Rect::new;
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Button(sims_ui::hud::id::LIVE as i16)),
        Some(rect(2, 2, 10, 10))
    );
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Portrait(0x1111_2222)),
        Some(rect(16, 2, 10, 10))
    );
    // `0x4769ca` takes the first relationship control, whoever it shows.
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Relationship),
        Some(rect(30, 2, 10, 10))
    );
    // A control not laid out shows no marker.
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Portrait(0x3333_4444)),
        None
    );
    assert_eq!(
        marker_target_rect(&items, MarkerTarget::Button(sims_ui::hud::id::PAUSE as i16)),
        None
    );
}

#[test]
fn phone_book_eligibility_is_family_kind_and_caller_only() {
    // `cWinPhoneBook` never asks where a neighbor is (`0x522f17`), so
    // there is no presence input at all.
    use sims_sim::neighbors::{FAMILY, Family, KIND, Neighbor, PERSON_WORDS, Row};
    let record = |id: i16, family: i16, kind: i16| {
        let mut data = vec![0i16; PERSON_WORDS];
        data[FAMILY] = family;
        data[KIND] = kind;
        Neighbor {
            id,
            guid: 0x1000 + id as u32,
            revision: 1,
            data,
            relationships: Vec::new(),
            friends: 0,
            stale: false,
        }
    };
    let family = |id: i32, house: i32, members: &[i16]| Family {
        id,
        house,
        members: members.iter().map(|&m| 0x1000 + m as u32).collect(),
        friends: 0,
        stale: false,
    };
    let families = [
        family(2, 1, &[1]),
        family(3, 4, &[5, 7]),
        family(4, 0, &[6]),
        family(2001, 0, &[8]),
        family(0, 0, &[9]),
    ];
    let met = Row {
        target: 0,
        values: vec![10, 20],
    };
    let eligible = |r: &Neighbor, row: &Row| phonebook_eligible(r, 1, 2, &families, row);
    assert!(eligible(&record(5, 3, 0), &met), "a neighbor");
    assert!(!eligible(&record(5, 2, 0), &met), "the caller's family");
    assert!(!eligible(&record(9, 0, 0), &met), "familyless");
    assert!(!eligible(&record(5, 3, 2), &met), "a pet");
    assert!(!eligible(&record(1, 3, 0), &met), "the caller");
    assert!(
        !eligible(&record(6, 4, 0), &met),
        "a family below 2000 without a house"
    );
    assert!(
        eligible(&record(8, 2001, 0), &met),
        "a family from 2000 needs no house"
    );
    assert!(
        !eligible(&record(10, 3, 0), &met),
        "not a member of the family it names"
    );
    assert!(
        !eligible(
            &record(7, 3, 0),
            &Row {
                target: 0,
                values: Vec::new()
            }
        ),
        "a relationship row without values"
    );
}

/// `0x5de13f`, `0x5e9a83`, `0x5dab61` and `0x4d14b2`: one marker, moved by
/// each highlight with its animation going on, hidden by any clear, by a
/// modal dialog (shown again after, from its first cell) and by Escape.
#[test]
fn the_tutorial_marker_follows_highlights_and_hides_for_clears_modals_and_escape() {
    use sims_ui::tutorial::{FRAME_US, cell_at};
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    let zoom_in = MarkerTarget::Button(sims_ui::hud::id::ZOOM_IN as i16);
    let button = |id: MarkerTarget, highlight: bool| match id {
        MarkerTarget::Button(id) => UiEffectEvent::Button { id, highlight },
        MarkerTarget::Portrait(guid) => UiEffectEvent::Portrait { guid, highlight },
        MarkerTarget::Relationship => UiEffectEvent::Relationship { guid: 1, highlight },
    };
    let shown_us = |game: &Game| game.tutorial_marker.map(|m| m.shown_us);

    // Without its bitmap nothing shows, so nothing waits on its animation
    // and Escape is not taken.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.render();
    assert_eq!(game.marker_cell_drawn, None);
    assert_eq!(game.marker_elapsed_us(), None);
    assert!(!game.hide_tutorial_marker());
    let mut cells = Vec::new();
    for cell in 0..3u8 {
        for _ in 0..50 * 50 {
            cells.extend_from_slice(&[cell, 1, 2, 255]);
        }
    }
    let mut rgba = Vec::new();
    for y in 0..50 {
        for cell in 0..3 {
            let row = (cell * 50 * 50 + y * 50) * 4;
            rgba.extend_from_slice(&cells[row..row + 50 * 4]);
        }
    }
    game.hud.art_mut().insert(
        sims_ui::tutorial::MARKER,
        sims_formats::bitmap::Image {
            width: 150,
            height: 50,
            rgba,
        },
    );

    game.keep_ui_effects(vec![button(zoom_in, true)]);
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    let start = game.clock_us;
    assert_eq!(shown_us(&game), Some(start));
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(0));
    let zoom_rect = marker_target_rect(game.hud.items(), zoom_in).expect("Zoom In laid out");
    let [mx, my] = sims_ui::tutorial::origin(zoom_rect, [50, 50]);
    assert_eq!(
        game.canvas.pixel_rgb(mx as usize, my as usize),
        [0, 1, 2],
        "cell 0 over Zoom In"
    );
    // It wakes the window for its next cell, and that cell asks for a frame.
    assert!(
        game.next_wake_us(false, u64::MAX)
            .is_some_and(|us| us <= FRAME_US)
    );
    game.advance_while(FRAME_US, 0, |_| true);
    assert!(game.blink_due());
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(cell_at(FRAME_US)));

    // The same highlight again goes on animating, and so does one that
    // moves the visible marker to another control: `0x5e9a83` resets the
    // cell and the timer only while the marker is hidden.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    assert_eq!(shown_us(&game), Some(start));
    let pause = MarkerTarget::Button(sims_ui::hud::id::PAUSE as i16);
    let pause_rect = marker_target_rect(game.hud.items(), pause).expect("Pause laid out");
    game.keep_ui_effects(vec![button(pause, true)]);
    assert_eq!(game.tutorial_marker(), Some(pause));
    assert_eq!(shown_us(&game), Some(start), "the phase is kept");
    assert!(game.blink_due(), "the move asks for a frame");
    game.advance_while(FRAME_US, 0, |_| true);
    game.render();
    let elapsed = game.clock_us - start;
    assert_eq!(game.marker_cell_drawn, Some(cell_at(elapsed)));
    assert_ne!(cell_at(elapsed), 0, "not started over");
    let [px, py] = sims_ui::tutorial::origin(pause_rect, [50, 50]);
    assert_eq!(
        game.canvas.pixel_rgb(px as usize, py as usize),
        [cell_at(elapsed) as u8, 1, 2],
        "the kept cell over Pause"
    );
    let portrait = MarkerTarget::Portrait(0x1234_5678);
    game.keep_ui_effects(vec![button(portrait, true)]);
    assert_eq!(game.tutorial_marker(), Some(portrait));
    assert_eq!(shown_us(&game), Some(start));
    // A clear hides it whatever it was over (`0x5de1d1`).
    game.keep_ui_effects(vec![button(zoom_in, false)]);
    assert_eq!(game.tutorial_marker(), None);

    // A modal dialog hides it while it is up; after, it starts over.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.show_notice("Notice", "Over the marker");
    game.render();
    assert_eq!(game.tutorial_marker(), None, "hidden by the modal dialog");
    assert_eq!(game.marker_cell_drawn, None);
    game.advance_while(2 * FRAME_US, 0, |_| true);
    game.dialog_confirm_key(crate::hud::DialogKey::Enter);
    game.render();
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    assert_eq!(shown_us(&game), Some(game.clock_us));
    assert_eq!(game.marker_cell_drawn, Some(0));

    // Escape hides it.
    assert!(game.hide_tutorial_marker());
    assert!(!game.hide_tutorial_marker());
    assert_eq!(game.tutorial_marker(), None);
    game.render();
    assert_eq!(game.marker_cell_drawn, None);

    // Moved to a control not drawn yet, the old one is still on screen until
    // the next frame, so Escape takes it rather than going on to quit.
    game.keep_ui_effects(vec![button(zoom_in, true)]);
    game.render();
    assert_eq!(game.marker_cell_drawn, Some(0));
    game.keep_ui_effects(vec![button(portrait, true)]);
    assert!(game.hide_tutorial_marker());
    game.render();
    assert_eq!(game.marker_cell_drawn, None);
}

/// The open pack's first family portrait: its person and a point on it.
fn first_portrait(game: &Game) -> (u16, [i32; 2]) {
    let item = game
        .hud
        .items()
        .iter()
        .find(|i| matches!(i.kind, sims_ui::hud::Kind::Portrait { .. }))
        .expect("a family portrait");
    let at = [item.rect.x + 10, item.rect.y + 10];
    let (person, _) = sims_ui::hud::portrait_at(game.hud.items(), at).expect("its person");
    (person, at)
}

fn portrait_help(game: &Game) -> Option<u16> {
    match game.hud.controls.help {
        Some(sims_ui::balloon::Help::Portrait { object, .. }) => Some(object),
        _ => None,
    }
}

#[test]
fn a_portraits_tip_opens_once_the_delay_after_a_press_is_over() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    let (person, at) = first_portrait(&game);
    // Hovering never arms it.
    game.hover(at);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    for (quick, delay_ms) in [(false, 333), (true, 250)] {
        game.hud.controls.options.play.quick_tips = quick;
        let _ = game.press(at);
        let _ = game.release(at);
        // The press asks for a wakeup to start its timer: the clock before
        // it can be an idle one's.
        assert_eq!(game.hud.portrait_tip_due_us(), Some(0));
        game.advance_while(1, 0, |_| true);
        let delay = delay_ms * 1_000;
        assert_eq!(game.hud.portrait_tip_due_us(), Some(delay + 1));
        assert!(
            game.next_wake_us(false, 1_000_000)
                .is_some_and(|us| us <= delay + 1),
            "the event loop wakes for the tip"
        );
        game.advance_while(delay, 0, |_| true);
        game.render();
        assert_eq!(portrait_help(&game), None, "open at {delay_ms} ms");
        assert!(!game.blink_due());
        game.advance_while(1, 0, |_| true);
        assert!(game.blink_due(), "the tip's frame is not drawn");
        game.render();
        assert_eq!(
            portrait_help(&game),
            Some(person),
            "shut after {delay_ms} ms"
        );
        assert!(
            game.hud
                .items()
                .iter()
                .any(|i| matches!(i.kind, sims_ui::hud::Kind::Balloon(_))),
            "no balloon drawn"
        );
        // The pointer leaving the portraits' block closes it.
        game.hover([400, 100]);
        assert_eq!(portrait_help(&game), None);
        game.hover(at);
    }
    // Leaving the portrait before the delay disarms the tip.
    let _ = game.press(at);
    let _ = game.release(at);
    game.hover([400, 100]);
    game.hover(at);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    // So does a dialog in front of the panel, before the timer runs out.
    let _ = game.press(at);
    let _ = game.release(at);
    game.advance_while(1, 0, |_| true);
    let _ = game.open_help();
    game.advance_while(1_000_000, 0, |_| true);
    assert_eq!(game.hud.portrait_tip_due_us(), None);
    let _ = game.close_help();
    game.render();
    assert_eq!(portrait_help(&game), None);
}

#[test]
fn a_portraits_tip_times_from_the_first_clock_after_the_press_with_or_without_a_hover() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.advance_while(1_000_000, 0, |_| true);
    game.hud.controls.options.play.quick_tips = false;
    game.render();
    let (person, at) = first_portrait(&game);
    // A press with no move before it (a touch, or a click as the window
    // gains focus) still opens its tip.
    assert_eq!(game.hud.controls.pointer, None);
    let _ = game.press(at);
    let _ = game.release(at);
    // A redraw at the press's clock starts nothing; the first clock that
    // moves on does, so a long first step is not time after the press.
    game.render();
    assert_eq!(game.hud.portrait_tip_due_us(), Some(0));
    game.advance_while(10_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), None);
    game.advance_while(333_001, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), Some(person));
}

#[test]
fn a_swap_queued_between_portraits_is_dropped_back_on_the_shown_one() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    let portraits: Vec<(u16, [i32; 2])> = game
        .hud
        .items()
        .iter()
        .filter(|i| matches!(i.kind, sims_ui::hud::Kind::Portrait { .. }))
        .map(|i| [i.rect.x + 10, i.rect.y + 10])
        .filter_map(|at| sims_ui::hud::portrait_at(game.hud.items(), at).map(|(p, _)| (p, at)))
        .collect();
    let [(first, a), (second, b), ..] = portraits[..] else {
        panic!("the open pack's family has fewer than two portraits");
    };
    game.hover(a);
    let _ = game.press(a);
    let _ = game.release(a);
    game.advance_while(1, 0, |_| true);
    game.advance_while(1_000_000, 0, |_| true);
    game.render();
    assert_eq!(portrait_help(&game), Some(first));
    // A to B to A before a frame: B's swap is dropped.
    game.hover(b);
    game.hover(a);
    game.render();
    assert_eq!(portrait_help(&game), Some(first));
    // A to B: it swaps at once.
    game.hover(b);
    game.render();
    assert_eq!(portrait_help(&game), Some(second));
}

#[test]
fn enter_and_a_portrait_right_press_toggle_the_follow_and_scrolling_ends_it() {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    game.render();
    let selected = game.local_selected_sim().expect("a selected Sim");
    assert_eq!(game.followed(), None);
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), Some(selected));
    game.render();
    let followed_badge = game.hud.items().iter().any(|i| {
        matches!(
            i.kind,
            sims_ui::hud::Kind::Portrait {
                badge: sims_ui::household::PortraitBadge::Followed,
                ..
            }
        ) && i.command == Some(sims_ui::command::Command::Select { sim: selected })
    });
    assert!(followed_badge, "no follow marker on the followed portrait");
    assert!(game.toggle_follow_selected());
    assert_eq!(game.followed(), None, "Enter again stops following");
    // Someone without a portrait is never followed.
    assert!(!game.toggle_follow(u16::MAX));
    assert_eq!(game.followed(), None);
    // A right press on a portrait follows that person (`0x5e4bd6` ->
    // `0x1b` -> `0x51c4c3`); a second one stops it. A double-click is two
    // left presses, which select and follow no one.
    let (person, at) = first_portrait(&game);
    let _ = game.press(at);
    let _ = game.release(at);
    assert!(!game.double_click(at), "a double-click follows no one");
    assert_eq!(game.followed(), None);
    let outcome = game
        .right_press(at)
        .expect("the portrait takes the right press");
    assert!(outcome.redraw);
    assert_eq!(game.followed(), Some(person));
    let outcome = game
        .right_press(at)
        .expect("the portrait takes the right press");
    assert!(outcome.redraw);
    assert_eq!(game.followed(), None);
    // A strip collapsed (F10) since the portrait was laid out shows no
    // portrait: the press is taken and follows no one.
    game.hud.controls.expanded = false;
    assert!(game.right_press(at).is_some_and(|o| !o.redraw));
    assert_eq!(game.followed(), None);
    game.hud.controls.expanded = true;
    assert!(game.right_press(at).is_some());
    assert_eq!(game.followed(), Some(person));
    let _ = game.apply(Move::Scroll([8, 0]));
    assert_eq!(game.followed(), None);
    // So does edge scrolling: its start ends it (`0x4d4b06` ->
    // `0x4d53f7`), before the view has moved a whole pixel and whether or
    // not it can move that way.
    game.set_followed(Some(person));
    game.hud.controls.options.play.edge_scrolling = true;
    game.hover([400, 2]);
    assert_eq!(game.followed(), Some(person));
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // The scroll under way leaves a follow taken up again alone; it is
    // only the start that ends it.
    game.set_followed(Some(person));
    let _ = game.edge_scroll(16_000);
    let _ = game.edge_scroll(16_000);
    assert_eq!(game.followed(), Some(person));
    // Out of the band the scroll ends, and the next one starts again.
    game.hover([400, 300]);
    assert!(!game.edge_scroll(16_000));
    game.hover([400, 2]);
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // So does a pause in the ticks (a drag, a shell window in front).
    game.set_followed(Some(person));
    game.end_edge_scroll();
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    // The co-op lobby holds the scroll, and with it the follow's end.
    game.set_followed(Some(person));
    game.end_edge_scroll();
    game.open_coop_lobby(None);
    assert!(!game.is_edge_scrolling(false));
    assert!(!game.edge_scroll(16_000));
    assert_eq!(game.followed(), Some(person));
    game.close_coop_lobby();
    assert!(game.is_edge_scrolling(false));
    assert!(game.edge_scroll(1));
    assert_eq!(game.followed(), None);
    game.hover([400, 300]);
    game.hud.controls.options.play.edge_scrolling = false;
    // A followed person who is gone is no longer followed.
    game.set_followed(Some(u16::MAX));
    game.follow_camera();
    assert_eq!(game.followed(), None);
    assert_eq!(game.hud.controls.followed, None);
    // A right press something in front takes follows no one: a modal
    // in front leaves it to the host.
    let _ = game.open_help();
    assert!(game.right_press(at).is_none());
    let _ = game.close_help();
    assert_eq!(game.followed(), None);
    // Going back to a save ends the follow: its people are new objects.
    let saved = game.save().expect("a save");
    assert!(game.toggle_follow_selected());
    assert!(game.followed().is_some());
    game.restore(saved).expect("restored");
    assert_eq!(game.followed(), None);
    assert_eq!(game.hud.controls.followed, None);
}
