//! More recorded orders replayed in the window: switching, reading with the pick watched, sitting
//! and reading with shots, and buying a chair.

use super::*;

/// Track 2's switch-and-order recording (`goth-switch-cancel-order-20261115`)
/// opens the live-mode panel, clicks Bella's portrait to select her (taking
/// effect between updates 423 and 424), clicks her portrait again to centre
/// the view on her (after update 543), orders `Have A Snack` from the fridge
/// using the pointer, then opens the fridge's pie and hovers `Have A Snack`
/// a second time before update 900.
///
/// Replayed offline in strict mode on the recording's frame schedule with
/// the raw, unshifted recording coordinates, an unmasked comparison of
/// globals, all three RNGs, scheduler cursor, and every object's selected
/// flag, data, temps, attributes, `last_result`, frames, person data,
/// motives, active, previous, and queue (377 objects at update 1 down to
/// 347 at update 900) matched updates 1..=900 except for:
/// - UI global 12 (updates 214..=900);
/// - routing `person.data[37]` marked unknown in `routing.unknown_words`
///   for objects 16, 18, 21, and 259;
/// - frame locals marked unknown in `frame_storage` for object 21
///   (frame 8, tree 8301, local 0 at updates 675..=715) and object 259
///   (frame 2, tree 4099, local 7 at updates 14..=596);
/// - unmarked uninitialized frame locals for object 18 (frame 6, tree
///   8292, local 0 at updates 203..=227; frame 9, tree 8229, locals 2–3
///   at updates 368..=408).
///
/// This test pins selected checkpoints through update 900.
#[test]
fn the_recorded_switch_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse(
        "0,1,2,3,33,63,93,123,153,183,213,243,273,303,333,363,393,423,453,483,513,543,573,603,633,663,693,715,738,768,798,828,858,883",
    )
    .expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    game.render();

    let mortimer = 21u16;
    let bella = 18u16;
    let fridge = 118u16;
    let counter = 119u16;
    let bob = 383u16;
    let portrait = [296, 527];
    let last = |game: &Game| game.lot().world().objects[&bella].last_result;
    let person = |game: &Game| {
        game.lot().world().objects[&bella]
            .person
            .as_ref()
            .expect("Bella is a person")
            .clone()
    };

    // First press on Bella's portrait switches selection from Mortimer to
    // Bella, refreshes Mortimer's animator, and moves the plumb bob at 424.
    run_to(&mut game, &schedule, 423);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    game.press(portrait);
    game.release(portrait);
    let world = game.lot().world();
    assert_eq!(world.selected(), Some(bella));
    assert_eq!(world.globals[3], bella as i16);
    assert!(!world.objects[&mortimer].selected);
    let anim = &world.animators[&mortimer];
    assert_eq!(anim.clock, anim.clock_at(world.ticks as i32));
    run_to(&mut game, &schedule, 424);
    assert_eq!(game.lot().world().objects[&bob].data[2], bella as i16);

    // Second press on Bella's portrait centres the 800x500 house view on
    // Bella (standing on House 05's height-6 plateau at [374, 446, 1]),
    // landing on the original's origin [472, -117] (`camera.origin`
    // [471, -117] in our tile-art convention) so the raw recording
    // coordinates match to the pixel.
    run_to(&mut game, &schedule, 543);
    game.press(portrait);
    game.release(portrait);
    assert_eq!(game.view.camera.origin, [471, -117]);
    game.render();

    // First approach to the fridge: raw recording hover coordinates match
    // the original's exact picks (None, None, fridge 118).
    run_to(&mut game, &schedule, 603);
    game.hover([280, 235]);
    assert_eq!(game.under([280, 235]), None);
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 633);
    game.hover([280, 223]);
    assert_eq!(game.under([280, 223]), None);
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 663);
    game.hover([280, 211]);
    assert_eq!(game.under([280, 211]), Some(fridge));
    assert_eq!(game.listed(), Some((bella, fridge)));

    // Pressing the fridge opens the pie with the recording's exact label
    // rectangles; hovering and choosing Have A Snack at [280, 136] checks
    // it (last_result true at 716), queues uid 6 at 739, and starts it at 742.
    run_to(&mut game, &schedule, 693);
    game.press([280, 211]);
    game.release([280, 211]);
    game.render();
    let rects: Vec<(&str, [i32; 4])> = game
        .menu()
        .expect("the fridge's pie is open")
        .labels()
        .into_iter()
        .map(|(text, r)| (text, [r.x, r.y, r.width, r.height]))
        .collect();
    assert_eq!(
        rects,
        [
            ("Have A Snack", [224, 122, 113, 29]),
            ("Have Quick Breakfast", [340, 197, 180, 29]),
            ("Have Breakfast", [215, 271, 130, 29]),
            ("Serve Breakfast", [84, 197, 136, 29]),
        ]
    );
    run_to(&mut game, &schedule, 715);
    assert!(!last(&game));
    game.hover([280, 136]);
    run_to(&mut game, &schedule, 716);
    assert!(last(&game));

    run_to(&mut game, &schedule, 738);
    game.press([280, 136]);
    game.release([280, 136]);
    assert!(game.menu().is_none());
    run_to(&mut game, &schedule, 739);
    let queued = person(&game).queue;
    assert_eq!(queued.len(), 1);
    assert_eq!(
        (
            queued[0].uid,
            queued[0].target,
            queued[0].table_index,
            queued[0].action,
            queued[0].priority,
            queued[0].flags,
        ),
        (6, fridge as i16, 1, 4103, 50, 12)
    );
    run_to(&mut game, &schedule, 742);
    assert_eq!(
        (person(&game).active.uid, person(&game).active.target),
        (6, fridge as i16)
    );

    // Second approach to the fridge: with Bella in the kitchen cutting away
    // the front wall, [280, 235] picks counter 119 (last_result false at
    // 769), [280, 223] picks None, and [280, 211] re-lists fridge 118
    // (last_result false at 829).
    run_to(&mut game, &schedule, 768);
    game.hover([280, 235]);
    assert_eq!(game.under([280, 235]), Some(counter));
    assert_eq!(game.listed(), Some((bella, counter)));
    run_to(&mut game, &schedule, 769);
    assert!(!last(&game));

    run_to(&mut game, &schedule, 798);
    game.hover([280, 223]);
    assert_eq!(game.under([280, 223]), None);
    run_to(&mut game, &schedule, 828);
    assert!(last(&game));
    game.hover([280, 211]);
    assert_eq!(game.under([280, 211]), Some(fridge));
    assert_eq!(game.listed(), Some((bella, fridge)));
    run_to(&mut game, &schedule, 829);
    assert!(!last(&game));

    run_to(&mut game, &schedule, 858);
    game.press([280, 211]);
    game.release([280, 211]);
    game.render();
    assert!(game.menu().is_some());
    run_to(&mut game, &schedule, 883);
    game.hover([280, 136]);
    run_to(&mut game, &schedule, 884);
    assert!(last(&game));

    run_to(&mut game, &schedule, 900);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's Read A Book pick-and-memory diagnostic recording
/// (`goth-read-pick-20261121`, 900 updates) replayed through the window's
/// input layer. Its `frame1`/`frame2`/`frame3` watches (updates 1–84,
/// 101–719, 731–900) together with its diagnostic pick/tool watches in
/// updates 85–100 and 720–730 pin the drawn-frame schedule
/// (`0,1,2,3,33,63,93,123,145,165,183+30`) and confirm that at update 93
/// the original picked bookcase 132 purely through the 2D sprite pick
/// (`pick85 = 0 -> 0`, `tool85 = 0 -> 132`) at the exact recorded point
/// `(384, 250)`. With `pick::sprite` unprojecting and widening rectangles
/// against the original's origin column (`camera.origin[0] + 1`), our pick
/// finds bookcase 132 at `recorded([384, 250])` directly.
///
/// An unmasked offline comparison across updates 1–900 (all three RNGs,
/// tick, action serial, scheduler cursor, paused, mode, budget, globals,
/// and every object's selected flag, position, registry word, data, temps,
/// attributes, last_result, frames, person data, motives, room, last_decay,
/// active, previous, and queue) found exactly eight raw differences: four
/// `person.data[37]` routing words marked unknown in
/// `routing.unknown_words` (objects 16, 18, 21, 259), two stale frame
/// locals marked unknown in `frame_storage` (object 21 tree 8301 local 0
/// at 668–678; object 259 tree 4099 local 7 at 14–596), and Mortimer's
/// `data[50]` (724–900) and `last_result` (724–868) from the recording's
/// Wine 8.0 `GetClipStatus` stub listing salesman 259 under the still
/// pointer at 723 (`pick720 = 0 -> 0`, `tool720 = 0 -> 259`). See
/// `docs/decisions/20261121-sprite-pick-origin-column-and-sit-read-pick-replays.md`.
#[test]
fn the_recorded_read_order_with_the_pick_watched_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,33,63,93,123,145,165,183+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (alexander, bella, mortimer, bookcase, salesman) = (16, 18, 21, 132, 259);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let last_result = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    let person = |game: &Game, id: u16| game.lot().world().objects[&id].person.clone().unwrap();

    run_to(&mut game, &schedule, 89);
    game.hover(recorded([384, 262]));
    assert_eq!(game.under(recorded([384, 262])), None);
    assert_eq!(game.listed(), None);

    // At update 93 the original's `tool85` wrote 0 -> 132 with `pick85`
    // staying 0 at (384, 250). Ours picks bookcase 132 at the exact point.
    run_to(&mut game, &schedule, 93);
    assert_eq!(game.under(recorded([384, 250])), Some(bookcase));
    assert!(last_result(&game));
    game.hover(recorded([384, 250]));
    assert_eq!(game.listed(), Some((mortimer, bookcase)));
    assert!(last_result(&game));

    // Press at 123 opens the held pie; release at 124 settles it.
    run_to(&mut game, &schedule, 123);
    game.press(recorded([384, 250]));
    game.render();
    assert!(game.menu().is_some_and(|m| m.held()));
    let pie: Vec<String> = game
        .menu()
        .expect("the bookcase's pie is open")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(pie, ["Study Cooking", "Study Mechanical", "Read a Book"]);
    run_to(&mut game, &schedule, 124);
    game.release(recorded([384, 250]));
    assert!(game.menu().is_some_and(|m| !m.held()));

    // Hover Read a Book at 145 checks it; press at 165 holds without
    // ordering; release at 183 re-checks and orders it (active at 184).
    run_to(&mut game, &schedule, 145);
    let read = pie_entry(&game, "Read a Book");
    let before = game.lot().world().hash();
    game.hover(read);
    assert_ne!(game.lot().world().hash(), before);
    run_to(&mut game, &schedule, 165);
    game.press(read);
    assert!(game.menu().is_some_and(|m| m.held()));
    assert_eq!(person(&game, mortimer).active.uid, 0);
    assert!(person(&game, mortimer).queue.is_empty());
    run_to(&mut game, &schedule, 183);
    game.release(read);
    assert!(game.menu().is_none());
    game.hover(recorded([384, 324]));
    run_to(&mut game, &schedule, 184);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (1, bookcase as i16, 4110, 6, 50, 12));
    assert!(p.queue.is_empty());
    assert!(!last_result(&game));
    let stack = &game.lot().world().objects[&mortimer].stack;
    let locals = |tree: u16| {
        stack
            .iter()
            .find(|f| f.tree == tree)
            .map(|f| f.locals.clone())
            .unwrap_or_else(|| panic!("a frame of tree {tree}"))
    };
    assert_eq!(locals(4116)[1], 254);
    assert_eq!(locals(4114)[0], 285);

    // Everyone's room is counted again in the frame after 603.
    run_to(&mut game, &schedule, 603);
    for (id, before) in [
        (alexander, 0x429a_aaab),
        (bella, 0x4225_ac1d),
        (mortimer, 0x429a_aaab),
        (salesman, 0x429a_aaab),
    ] {
        assert_eq!(room(&game, id), before, "{id}");
    }
    run_to(&mut game, &schedule, 604);
    for (id, after) in [
        (alexander, 0x4235_5555),
        (bella, 0x4277_073c),
        (mortimer, 0x4235_5555),
        (salesman, 0x4235_5555),
    ] {
        assert_eq!(room(&game, id), after, "{id}");
    }

    // At 723 the still pointer rests on empty lawn: ours picks nothing,
    // whereas the Wine capture's stubbed GetClipStatus gave salesman 259
    // a full-screen +0x170 rectangle so `tool720` wrote 0 -> 259.
    run_to(&mut game, &schedule, 723);
    assert_eq!(game.under(recorded([384, 324])), None);
    run_to(&mut game, &schedule, 900);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's Sit + Read screenshot-and-pick recording
/// (`goth-sit-shots-20261121`, 900 updates) replayed through the window's
/// input layer: Sit on the porch bench (173, active at 216), then Read a
/// Book on the bookcase (132, queued behind Mortimer's active action at
/// 789 and active by 900). Its `frame` watch gives all 35 drawn frames,
/// `pick` stays 0 throughout, and `tool` pins every hover/press listing
/// (`173` at 123 and 153, `132` at 695 and 725) plus the Wine 8.0
/// `GetClipStatus` stub listings under the still pointer (`16` Alexander
/// at 275 and `383` plumb bob at 305).
///
/// An unmasked offline comparison across updates 1–900 (the same full
/// field set as the Read pick replay above) found exactly eight raw
/// differences: four `person.data[37]` routing words marked unknown in
/// `routing.unknown_words` (objects 16, 18, 21, 259), two stale frame
/// locals marked unknown in `frame_storage` (object 21 tree 8228 local 2
/// at 478–498; object 259 tree 4099 local 7 at 14–596), and Mortimer's
/// `last_result` (276–305) and `data[50]` (306–695) from those two Wine
/// `GetClipStatus` still-pointer listings. See
/// `docs/decisions/20261121-sprite-pick-origin-column-and-sit-read-pick-replays.md`.
#[test]
fn the_recorded_sit_and_read_orders_with_shots_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse(
        "0,1,2,3,33,63,93,123,153,171,192,215,245,275,305,335,365,395,425,455,485,515,545,575,605,635,665,695,725,754,773,788+30",
    )
    .expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (alexander, mortimer, bookcase, bench) = (16, 21, 132, 173);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let last_result = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    let person = |game: &Game, id: u16| game.lot().world().objects[&id].person.clone().unwrap();

    // Order 1: Sit on porch bench 173.
    run_to(&mut game, &schedule, 85);
    game.hover(recorded([432, 254]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 92);
    game.hover(recorded([432, 242]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 123);
    assert_eq!(game.under(recorded([432, 230])), Some(bench));
    game.hover(recorded([432, 230]));
    assert_eq!(game.listed(), Some((mortimer, bench)));
    run_to(&mut game, &schedule, 124);
    assert!(!last_result(&game));

    run_to(&mut game, &schedule, 153);
    assert!(last_result(&game));
    game.press(recorded([432, 230]));
    game.render();
    assert!(game.menu().is_some_and(|m| m.held()));
    let sit_pie: Vec<String> = game
        .menu()
        .expect("the bench's pie is open")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(sit_pie, ["Sit"]);
    run_to(&mut game, &schedule, 154);
    assert!(!last_result(&game));
    run_to(&mut game, &schedule, 155);
    game.release(recorded([432, 230]));
    assert!(game.menu().is_some_and(|m| !m.held()));

    run_to(&mut game, &schedule, 171);
    let sit = pie_entry(&game, "Sit");
    game.hover(sit);
    run_to(&mut game, &schedule, 172);
    assert!(last_result(&game));
    run_to(&mut game, &schedule, 192);
    game.press(sit);
    assert!(game.menu().is_some_and(|m| m.held()));
    assert_eq!(person(&game, mortimer).active.uid, 0);
    run_to(&mut game, &schedule, 215);
    game.release(sit);
    assert!(game.menu().is_none());
    game.hover(recorded([432, 155]));
    run_to(&mut game, &schedule, 216);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (1, bench as i16, 8213, 0, 50, 12));
    assert!(p.queue.is_empty());
    assert!(!last_result(&game));

    // Under the still pointer at (432, 155) (lawn behind the bedroom),
    // ours picks nothing at 275 and 305; the Wine capture's stubbed
    // GetClipStatus listed Alexander (16) at 275 and the plumb bob (383)
    // at 305 via their full-screen +0x170 rectangles.
    run_to(&mut game, &schedule, 275);
    assert_eq!(game.under(recorded([432, 155])), None);
    run_to(&mut game, &schedule, 305);
    assert_eq!(game.under(recorded([432, 155])), None);

    // Room update after frame 605.
    run_to(&mut game, &schedule, 605);
    assert_eq!(room(&game, alexander), 0x429a_aaab);
    assert_eq!(room(&game, mortimer), 0x429a_aaab);
    run_to(&mut game, &schedule, 606);
    assert_eq!(room(&game, alexander), 0x4231_5555);
    assert_eq!(room(&game, mortimer), 0x4231_5555);

    // Order 2: Read a Book on bookcase 132 at the exact recorded point
    // (384, 250).
    run_to(&mut game, &schedule, 665);
    game.hover(recorded([384, 262]));
    assert_eq!(game.under(recorded([384, 262])), None);
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 695);
    assert_eq!(game.under(recorded([384, 250])), Some(bookcase));
    game.hover(recorded([384, 250]));
    assert_eq!(game.listed(), Some((mortimer, bookcase)));
    run_to(&mut game, &schedule, 696);
    assert!(last_result(&game));

    run_to(&mut game, &schedule, 725);
    game.press(recorded([384, 250]));
    game.render();
    assert!(game.menu().is_some_and(|m| m.held()));
    let read_pie: Vec<String> = game
        .menu()
        .expect("the bookcase's pie is open")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(
        read_pie,
        ["Study Cooking", "Study Mechanical", "Read a Book"]
    );
    run_to(&mut game, &schedule, 728);
    game.release(recorded([384, 250]));
    assert!(game.menu().is_some_and(|m| !m.held()));

    run_to(&mut game, &schedule, 754);
    let read = pie_entry(&game, "Read a Book");
    game.hover(read);
    run_to(&mut game, &schedule, 773);
    game.press(read);
    assert!(game.menu().is_some_and(|m| m.held()));
    run_to(&mut game, &schedule, 788);
    game.release(read);
    assert!(game.menu().is_none());
    game.hover(recorded([384, 324]));

    // Queued behind Mortimer's active autonomous action (uid 7 on object
    // 217) at 789, followed by uid 9 at 818, and active by 900.
    run_to(&mut game, &schedule, 789);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (7, 217, 4102, 1, 2, 0));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [(8, bookcase as i16, 4110, 6, 50, 12)]
    );
    run_to(&mut game, &schedule, 818);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (7, 217, 4102, 1, 2, 0));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [
            (8, bookcase as i16, 4110, 6, 50, 12),
            (9, 259, 4107, 3, 2, 0),
        ]
    );
    run_to(&mut game, &schedule, 900);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (8, bookcase as i16, 4110, 6, 50, 12));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [(9, 259, 4107, 3, 2, 0)]
    );
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's Buy Mode recording (`goth-buy-chair-order-20261116`) runs in Live
/// mode through update 183, clicks the Buy Mode button `(93, 458)` so update
/// 184 enters mode 2 (partial pass), clicks Seating `(258, 524)`, clicks slot
/// 0 `(437, 523)` (Werkbunnst All Purpose Chair, `0x26bfbb29`, `$80`), and
/// moves the pointer onto the house view at `recorded([480, 380])` before
/// update 1110, creating the chair (object 260) and its `"Tile Cursor"`
/// (object 261, `0x00000437`) at `[584, 472, 1]` without yet committing the
/// placement before update 1200.
///
/// Replayed offline in strict mode on the recording's frame schedule, an
/// unmasked comparison of tick, scheduler cursor, lot/global RNGs, all 64
/// globals, and every object's position, `last_result`, `data`, `temps`,
/// `attributes`, frames, person `data`, `motives_bits`, `active`, and `queue`
/// (377 objects at update 1, 345 at 6..=1109, 347 at 1110..=1200) matched
/// updates 1..=1200 with only three known differences:
/// - UI global 12 (updates 184..=1200: `2008` Buy -> `150` Seating -> `1500`
///   Dining Chairs -> `4300` thumbnail template);
/// - routing `person.data[37]` marked unknown in `routing.unknown_words` for
///   object 259 (updates 14..=1200: `0` vs `3287`);
/// - uninitialized frame local marked unknown in `frame_storage` for object
///   259 (frame 2, tree 4099, local 7 at updates 14..=1200: `0` vs `2623`).
///
/// This test pins selected checkpoints through update 1200.
#[test]
fn the_recorded_buy_chair_order_replayed_in_the_window_matches_the_recording() {
    use sims_ui::command::Mode;
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse(
        "0,1,2,3,33,63,93,123,153,183,213,243,273,303,330,347,367,397,419,446,467,491,518,539,569,599,627,657,687,713,731,757,787,812,842,872,893,923,953,983,1013,1042,1069,1087,1109,1137,1160,1179",
    )
    .expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    game.render();

    // Run in Live mode through update 183, then click Buy Mode at (93, 458).
    run_to(&mut game, &schedule, 183);
    assert_eq!(game.mode(), Mode::Live);
    assert_eq!(game.lot().world().globals[19], 0);
    assert_eq!(game.lot().world().ticks, 88_627);
    assert_eq!(game.lot().world().budget.funds, 2542);
    assert_eq!(game.lot().world().objects.len(), 345);

    game.press([93, 458]);
    game.release([93, 458]);
    assert_eq!(game.mode(), Mode::Buy);
    assert_eq!(game.lot().world().globals[19], 2);
    game.render();

    // Update 184 is a partial pass: world.ticks stays at 88627.
    run_to(&mut game, &schedule, 184);
    assert_eq!(game.lot().world().ticks, 88_627);
    assert_eq!(game.lot().world().globals[19], 2);

    // Click Seating at (258, 524), then slot 0 (Werkbunnst Chair, $80) at (437, 523).
    run_to(&mut game, &schedule, 518);
    game.press([258, 524]);
    game.release([258, 524]);
    game.render();

    run_to(&mut game, &schedule, 872);
    game.press([437, 523]);
    game.release([437, 523]);
    assert_eq!(game.buy_selected(), Some(0x26bf_bb29));
    // No objects are created while the pointer remains over the HUD.
    assert!(game.buy_cursor().is_none());
    assert_eq!(game.lot().world().objects.len(), 345);
    game.render();

    // Moving into the house view at recorded([480, 380]) before update 1110
    // creates the chair (260) and its Tile Cursor (261) at [584, 472, 1].
    run_to(&mut game, &schedule, 1109);
    assert_eq!(game.lot().world().objects.len(), 345);
    let lot_point = recorded([480, 380]);
    assert!(!game.over_panel(lot_point));
    game.hover(lot_point);
    let cursor = game.buy_cursor().expect("Buy cursor active on house view");
    assert_eq!(cursor.held, 260);
    assert_eq!(cursor.cursor, 261);
    assert_eq!(cursor.guid, 0x26bf_bb29);
    assert_eq!(cursor.price, 80);
    assert!(cursor.valid);
    assert_eq!(cursor.position, [584, 472, 1]);
    game.render();

    // Run through update 1200 in strict mode (partial passes only).
    run_to(&mut game, &schedule, 1200);
    let world = game.lot().world();
    assert_eq!(world.ticks, 88_627);
    assert_eq!(world.globals[19], 2);
    assert_eq!(world.budget.funds, 2542);
    assert_eq!(world.lot_rng.state(), 890_318_272);
    assert_eq!(world.global_rng.state(), 270_289_136);
    assert_eq!(world.objects.len(), 347);

    let chair = &world.objects[&260];
    assert_eq!(chair.guid, 0x26bf_bb29);
    assert_eq!(chair.position, [584, 472, 1]);
    assert_eq!(chair.flags(), 9);
    assert_eq!(chair.countdown(), Some(19_999));
    assert!(chair.last_result);
    assert_eq!(chair.data[1], 2);
    assert_eq!(chair.data[26], 261);
    assert_eq!(chair.data[41], 80);
    assert_eq!(chair.data[45], 1997);
    assert_eq!(chair.data[46], 6);
    assert_eq!(chair.data[47], 16);
    assert_eq!(
        chair
            .stack
            .iter()
            .map(|f| (f.tree, f.node, f.parameters.to_vec()))
            .collect::<Vec<_>>(),
        vec![(4096, 0, vec![0, 0, 0, 0]), (280, 0, vec![20000])]
    );

    let tile_cursor = &world.objects[&261];
    assert_eq!(tile_cursor.guid, sims_vm::TILE_CURSOR_GUID);
    assert_eq!(tile_cursor.position, [584, 472, 1]);
    assert_eq!(tile_cursor.flags(), 0);
    assert_eq!(tile_cursor.countdown(), Some(-1));
    assert!(tile_cursor.last_result);
    assert_eq!(tile_cursor.data[1], 0);
    assert_eq!(tile_cursor.data[18], 1997);
    assert_eq!(tile_cursor.data[23], 2);
    assert_eq!(tile_cursor.data[48], 23970);
    assert_eq!(
        tile_cursor
            .stack
            .iter()
            .map(|f| (f.tree, f.node, f.parameters.to_vec()))
            .collect::<Vec<_>>(),
        vec![(4096, 0, vec![0, 0, 0, 0])]
    );

    assert!(game.problems().is_empty(), "{:?}", game.problems());
    assert!(game.stopped().is_none(), "{:?}", game.stopped());
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}
