//! Recorded orders replayed in the window: snack, sit, cancel, talk and read, the snack with
//! plumb-bob shots and the cancel with the pick watched.

use super::*;

/// Track 2's recording of the original (the goth-snack scenario) ordered
/// Mortimer's snack with the pointer: it reached the fridge before update
/// 124, pressed before 154, reached "Have A Snack" on the pie before 176
/// and chose it before 202. The window, given the same input between the
/// same ticks in strict mode, and drawing the house view's frames when
/// the recording shows the original drew them, matched the recording's
/// full state after every update from 1 to 1000 but for a few things
/// (see docs/decisions/). This pins what the recording showed the input
/// doing: Mortimer's last result after each step, and what the fridge's
/// check trees left in his frames when the snack starts. Then what the
/// frames did: when Bella's Room motive took her room's new score, and
/// when the queue's listing cleared Mortimer's next action's flag 0x80.
#[test]
fn the_recorded_snack_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    // The frames after these ticks, as the recording shows them: one
    // after every 30th update from 171, where the captures without input
    // have one after every 30th from 33. Which frames the original drew
    // before update 171 is not shown; these are the default's.
    let frames = Frames::parse("0,1,2,3,33,63,93,123,153,171+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let fridge = 118;
    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    assert_eq!(mortimer, 21);
    let last = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    let run_to = |game: &mut Game, tick: u32| run_to(game, &schedule, tick);
    run_to(&mut game, 123);
    let at = (0..600)
        .step_by(2)
        .flat_map(|y| (0..800).step_by(2).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(fridge))
        .expect("the fridge is on screen");
    game.hover(at);
    assert_eq!(game.listed(), Some((mortimer, fridge)));
    run_to(&mut game, 124);
    assert!(!last(&game), "the listing's last check failed");
    run_to(&mut game, 153);
    assert!(last(&game));
    // The press lists the menu again, whose last check fails again.
    game.press(at);
    game.release(at);
    game.render();
    run_to(&mut game, 154);
    assert!(!last(&game), "the press listed the menu again");
    run_to(&mut game, 175);
    let entry = {
        let menu = game.menu().expect("the fridge's pie is open");
        let (_, r) = menu
            .labels()
            .into_iter()
            .find(|(text, _)| *text == "Have A Snack")
            .expect("Have A Snack on the pie");
        [r.x + r.width / 2, r.y + r.height / 2]
    };
    // Reaching the entry checks its action again, which passes.
    game.hover(entry);
    run_to(&mut game, 176);
    assert!(last(&game), "reaching the entry checked it");
    run_to(&mut game, 201);
    game.press(entry);
    game.release(entry);
    assert!(game.menu().is_none());
    let queue = &game.lot().world().objects[&mortimer]
        .person
        .as_ref()
        .unwrap()
        .queue;
    assert_eq!(queue.len(), 1);
    let action = &queue[0];
    assert_eq!(
        (
            action.target,
            action.table_index,
            action.action,
            action.priority,
            action.flags
        ),
        (118, 1, 4103, 50, 12)
    );
    run_to(&mut game, 202);
    // The snack's frames hold what the checks left in his stack: the
    // last check tree run there was Have A Snack's (0x1008), when the
    // pointer reached its entry and again when it was chosen, not the
    // listing's last (0x1030).
    let stack = &game.lot().world().objects[&mortimer].stack;
    let locals = |tree: u16| {
        stack
            .iter()
            .find(|f| f.tree == tree)
            .map(|f| f.locals.clone())
            .unwrap_or_else(|| panic!("a frame of tree {tree:#06x}"))
    };
    assert_eq!(locals(4120), [4104, 254]);
    assert_eq!(locals(4142), [363]);
    // Bella's (person 18) Room motive takes her room's score each tick,
    // and the room is counted again only when a frame is drawn: the
    // daylight changed in update 453, the frame after 471 counted it,
    // and her motive took it in update 472, as in the recording.
    let room = |game: &Game| {
        game.lot().world().objects[&18]
            .person
            .as_ref()
            .unwrap()
            .motives[13]
            .to_bits()
    };
    run_to(&mut game, 471);
    assert_eq!(room(&game), 0x4225_ac1d);
    run_to(&mut game, 472);
    assert_eq!(room(&game), 0x4277_073c);
    // Mortimer chooses his next action in update 872; it is named, with
    // flag 0x80, until the frame after 891 lists the queue. The recording
    // shows it cleared after update 892, as it saves an update's state
    // before the frame after it; this step's state is after its frame.
    let running = |game: &Game| {
        let active = &game.lot().world().objects[&mortimer]
            .person
            .as_ref()
            .unwrap()
            .active;
        (active.target, active.action, active.flags)
    };
    run_to(&mut game, 890);
    assert_eq!(running(&game), (263, 4170, 0x9e));
    run_to(&mut game, 891);
    assert_eq!(running(&game), (263, 4170, 0x1e));
    run_to(&mut game, 1000);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's recording of the original ordering Mortimer onto the porch
/// bench (goth-sit-read-order-20261115), replayed in the window: each
/// pointer move and press is given at the recording's point once the lot
/// has run the update before its command ended, as its effect shows in
/// the recording's state of the update the command ended. With frames after every 30th update from 170 (the recording's
/// Room motives show them after 470 and 620), the lot equals the
/// recording's after every update to 260 but for Bella's local from 203
/// to 227, as in the snack order. From 261 on, the original lists pies
/// under the still pointer that ours does not, and its pointer found the
/// bookcase at 590 where ours finds the salesman (see docs/decisions/).
#[test]
fn the_recorded_sit_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,33,63,93,123,153,170+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (mortimer, bench, salesman) = (21, 173, 259);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    for (tick, at) in [(91, [432, 254]), (117, [432, 242])] {
        run_to(&mut game, &schedule, tick);
        game.hover(recorded(at));
        assert_eq!(game.listed(), None, "{tick}");
    }
    run_to(&mut game, &schedule, 123);
    game.hover(recorded([432, 230]));
    assert_eq!(game.listed(), Some((mortimer, bench)));
    run_to(&mut game, &schedule, 153);
    game.press(recorded([432, 230]));
    game.release(recorded([432, 230]));
    game.render();
    let labels: Vec<String> = game
        .menu()
        .expect("the bench's pie")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(labels, ["Sit"]);
    run_to(&mut game, &schedule, 173);
    let sit = pie_entry(&game, "Sit");
    game.hover(sit);
    run_to(&mut game, &schedule, 200);
    game.press(sit);
    game.release(sit);
    assert!(game.menu().is_none());
    // The recording pushed it before update 201 and had it running, with
    // an empty queue, at 203.
    run_to(&mut game, &schedule, 201);
    let person = game.lot().world().objects[&mortimer]
        .person
        .clone()
        .unwrap();
    assert_eq!(action(&person.active), (1, bench as i16, 8213, 0, 50, 12));
    assert!(person.queue.is_empty());
    // Bella's (18) room is counted again in the frame after 470, and the
    // others' after 620.
    run_to(&mut game, &schedule, 470);
    assert_eq!(room(&game, 18), 0x4225_ac1d);
    run_to(&mut game, &schedule, 471);
    assert_eq!(room(&game, 18), 0x4277_073c);
    run_to(&mut game, &schedule, 620);
    for id in [16, mortimer, salesman] {
        assert_eq!(room(&game, id), 0x429a_aaab, "{id}");
    }
    run_to(&mut game, &schedule, 621);
    for id in [16, mortimer, salesman] {
        assert_eq!(room(&game, id), 0x4232_aaab, "{id}");
    }
    run_to(&mut game, &schedule, 800);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's recording of the original ordering two snacks and
/// cancelling both (goth-cancel-order-20261116), replayed in the window
/// as the Sit order is. The second snack waits behind the first; a press
/// on its icon takes it off, and one on the running snack's icon cancels
/// it, which queues his own action 8318 and sets flag 0x100 on the
/// snack. The first cancel shows in update 505's state, the update its
/// release's command ended. The second shows in update 595's state,
/// which was saved before its release was sent, so which of its button
/// events acts is not known. The replay gives each press once the lot
/// has run the update before the one its effect shows in. With the frames
/// its Room motives show (after 316, 474, 648 and 1124), and the house
/// view drawn only after those updates, the lot equals the recording's
/// after every update to 1300 but for one listing ours does not make,
/// under the still pointer at 256 (see docs/decisions/).
#[test]
fn the_recorded_cancel_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,33,63,93,123,153,171,201,231,261,291,316,474,648,1124")
        .expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (mortimer, fridge, bookcase, salesman) = (21, 118, 132, 259);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let person = |game: &Game| {
        game.lot().world().objects[&mortimer]
            .person
            .clone()
            .unwrap()
    };
    let snack = |uid| (uid, fridge as i16, 4103, 1, 50, 12);
    let order = |game: &mut Game, hovers: &[(u32, [i32; 2])], press: u32, entry: (u32, u32)| {
        for &(tick, at) in hovers {
            run_to(game, &schedule, tick);
            game.hover(recorded(at));
        }
        assert_eq!(game.listed(), Some((mortimer, fridge)));
        run_to(game, &schedule, press);
        let on_fridge = recorded(hovers.last().unwrap().1);
        game.press(on_fridge);
        game.release(on_fridge);
        game.render();
        run_to(game, &schedule, entry.0);
        let at = pie_entry(game, "Have A Snack");
        game.hover(at);
        run_to(game, &schedule, entry.1);
        game.press(at);
        game.release(at);
        assert!(game.menu().is_none());
    };
    // The pointer reaches the kitchen counter's spot at 90 with the
    // kitchen wall shown in front of it: nothing is listed until the frame
    // after 93, which cuts the wall away and shows the counter (119).
    run_to(&mut game, &schedule, 90);
    game.hover(recorded([176, 222]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 92);
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 93);
    assert_eq!(game.listed(), Some((mortimer, 119)));
    order(
        &mut game,
        &[(123, [176, 210]), (153, [176, 198])],
        183,
        (201, 256),
    );
    // Queued behind his reading (the bookcase's 4110), as recorded at
    // 257.
    run_to(&mut game, &schedule, 257);
    let p = person(&game);
    assert_eq!(action(&p.active), (1, bookcase as i16, 4110, 6, 2, 0));
    assert_eq!(p.queue.iter().map(action).collect::<Vec<_>>(), [snack(2)]);
    // Choosing the entry checked it again (0x5eb433), which leaves his
    // word 50 at 0 and his last result 1, as recorded.
    let him = &game.lot().world().objects[&mortimer];
    assert_eq!((him.data[50], him.last_result), (0, true));
    // The second order's first two pointer moves; his room is counted
    // again in the frame after 316, the update the second one reached.
    run_to(&mut game, &schedule, 310);
    game.hover(recorded([176, 222]));
    run_to(&mut game, &schedule, 316);
    assert_eq!(room(&game, mortimer), 0x4225_ac1d);
    game.hover(recorded([176, 210]));
    run_to(&mut game, &schedule, 317);
    assert_eq!(room(&game, mortimer), 0x4277_073c);
    order(
        &mut game,
        &[(341, [176, 198]), (346, [176, 186])],
        376,
        (396, 444),
    );
    run_to(&mut game, &schedule, 445);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(2));
    assert_eq!(p.queue.iter().map(action).collect::<Vec<_>>(), [snack(5)]);
    run_to(&mut game, &schedule, 474);
    assert_eq!(room(&game, mortimer), 0x415c_71c8);
    game.hover([104, 54]);
    run_to(&mut game, &schedule, 475);
    assert_eq!(room(&game, mortimer), 0x4253_a203);
    // The queued snack's icon, second in the queue.
    run_to(&mut game, &schedule, 504);
    assert_eq!(
        person(&game).queue.iter().map(action).collect::<Vec<_>>(),
        [snack(5)]
    );
    game.press([104, 54]);
    run_to(&mut game, &schedule, 505);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(2));
    assert!(p.queue.is_empty());
    // The running snack's icon.
    run_to(&mut game, &schedule, 564);
    game.hover([54, 54]);
    run_to(&mut game, &schedule, 594);
    game.press([54, 54]);
    run_to(&mut game, &schedule, 595);
    let p = person(&game);
    assert_eq!(action(&p.active), (2, fridge as i16, 4103, 1, 50, 0x10c));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [(7, mortimer as i16, 8318, 33, 50, 0)]
    );
    assert_eq!(p.data[33], 0);
    // The salesman is taken off the lot in update 597, his door knock
    // still playing, as in the recording.
    run_to(&mut game, &schedule, 596);
    assert!(game.lot().world().objects.contains_key(&salesman));
    run_to(&mut game, &schedule, 597);
    assert!(!game.lot().world().objects.contains_key(&salesman));
    run_to(&mut game, &schedule, 648);
    assert_eq!(room(&game, 16), 0x4277_073c);
    run_to(&mut game, &schedule, 649);
    assert_eq!(room(&game, 16), 0x422c_0000);
    run_to(&mut game, &schedule, 1124);
    assert_eq!(room(&game, mortimer), 0x4253_a203);
    run_to(&mut game, &schedule, 1125);
    assert_eq!(room(&game, mortimer), 0x4225_ac1d);
    run_to(&mut game, &schedule, 1300);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's recording of the original ordering Mortimer to talk to Bella
/// about interests (goth-talk-order-20261118), replayed in the window as
/// the Sit order is: a press on Bella opens her pie, Talk... opens its
/// submenu, and About Interests queues the talk. The original found Bella
/// under the pointer at the recording's (400, 274), three rows below the
/// lowest pixel our frame draws her at; while ours finds nothing there,
/// the replay points at that pixel (`docs/decisions/`). With the frames
/// its Room motives show (after every 30th update from 190), the lot
/// equals the recording's after every update to 1000, in every word our
/// state does not mark as unknown, but for the listings the original most
/// likely made under the still pointer, which ours does not make.
#[test]
fn the_recorded_talk_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,33,63,93,123,153,190+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (alexander, bella, mortimer, social, salesman) = (16, 18, 21, 260, 259);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let labels = |game: &Game| -> Vec<String> {
        game.menu()
            .expect("a pie menu is open")
            .labels()
            .into_iter()
            .map(|(text, _)| text.to_string())
            .collect()
    };
    run_to(&mut game, &schedule, 85);
    game.hover(recorded([400, 286]));
    assert_eq!(game.listed(), None);
    // The original listed Bella's pie with the pointer at the recording's
    // (400, 274): Mortimer's last result goes from 1 to 0 at 94. Ours
    // finds nothing at that point; then the replay points at her lowest
    // drawn pixel.
    run_to(&mut game, &schedule, 93);
    let last_result = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    assert!(last_result(&game));
    let on_bella = match game.under(recorded([400, 274])) {
        Some(id) if id == bella => recorded([400, 274]),
        _ => [499, 317],
    };
    game.hover(on_bella);
    assert_eq!(game.listed(), Some((mortimer, bella)));
    assert!(!last_result(&game));
    run_to(&mut game, &schedule, 94);
    assert!(!last_result(&game));
    run_to(&mut game, &schedule, 123);
    game.press(on_bella);
    game.release(on_bella);
    game.render();
    let pie = labels(&game);
    run_to(&mut game, &schedule, 138);
    let talk = pie_entry(&game, "Talk...");
    game.hover(talk);
    run_to(&mut game, &schedule, 176);
    game.press(talk);
    game.release(talk);
    game.render();
    let submenu = labels(&game);
    // The recording's screenshot at 177 shows the same six entries; the
    // harness chose the submenu's first entry.
    assert_eq!(
        pie,
        [
            "Dance...",
            "Hug...",
            "Kiss...",
            "Invite Downtown",
            "Talk...",
            "Invite to Old Town"
        ]
    );
    assert_eq!(submenu[0], "About Interests");
    run_to(&mut game, &schedule, 206);
    let interests = pie_entry(&game, "About Interests");
    game.hover(interests);
    run_to(&mut game, &schedule, 250);
    game.press(interests);
    game.release(interests);
    assert!(game.menu().is_none());
    game.hover(recorded([400, 273]));
    // Queued behind his reading (the bookcase's 4110) through the social
    // object, with Bella's answer running, as recorded at 251; running at
    // 252.
    run_to(&mut game, &schedule, 251);
    let person = |game: &Game, id: u16| game.lot().world().objects[&id].person.clone().unwrap();
    let talking = |uid, flags| (uid, social as i16, 4235, 21, 50, flags);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (1, 132, 4110, 6, 2, 0));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [talking(2, 0)]
    );
    let p = person(&game, bella);
    assert_eq!(action(&p.active), (3, social as i16, 4236, 50, 50, 12));
    assert!(p.queue.is_empty());
    run_to(&mut game, &schedule, 252);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), talking(2, 12));
    assert!(p.queue.is_empty());
    // Everyone's room is counted again in the frame after 520. There the
    // original's still pointer also lists a pie: the selected Sim's word
    // 50 goes to 1 at 521. Ours lists nothing. Which object's pie it was is
    // not recorded: this capture has no watch on word 50, so no registers
    // at the entry check (0x458319), and its pages hold no globals. It is
    // most likely the salesman's or the plumb bob's. The snack capture's
    // listing under a still pointer was the bob's (below).
    run_to(&mut game, &schedule, 520);
    for id in [alexander, bella, mortimer, salesman] {
        assert_eq!(room(&game, id), 0x429a_aaab, "{id}");
    }
    run_to(&mut game, &schedule, 521);
    for id in [alexander, bella, mortimer, salesman] {
        assert_eq!(room(&game, id), 0x4234_0000, "{id}");
    }
    run_to(&mut game, &schedule, 1000);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's Read A Book recording (`goth-read-order-20261118`) replayed
/// through the window's input layer: a press on the bookcase, then Read a
/// Book. Each input is given at the update before the recording's
/// command ended, except the press on the bookcase (below); frames are
/// drawn after the updates its Room motives show (every 30th from 186).
/// A scratch comparison found the lot equal to the recording's after
/// every update from 1 to 900 except for what
/// `docs/decisions/20261120-read-order-replayed-in-the-window.md` lists;
/// this test checks the states below.
#[test]
fn the_recorded_read_order_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,33,63,93,123,153,186+30").expect("a schedule");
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
    run_to(&mut game, &schedule, 87);
    game.hover(recorded([384, 262]));
    assert_eq!(game.listed(), None);
    // The original listed the bookcase's pie with the pointer at the
    // recording's (384, 250). With the sprite pick unprojecting and
    // widening rectangles against the original's origin column
    // (`camera.origin[0] + 1`), our pick finds the bookcase at that exact
    // point too.
    run_to(&mut game, &schedule, 93);
    let on_bookcase = recorded([384, 250]);
    assert_eq!(game.under(on_bookcase), Some(bookcase));
    // His last result is 1 before and after, as recorded from 84 to 186.
    assert!(last_result(&game));
    game.hover(on_bookcase);
    assert_eq!(game.listed(), Some((mortimer, bookcase)));
    assert!(last_result(&game));
    // The harness's press on the bookcase ended at 122 and its release at
    // 144; it first reported the pie at 124, so the press is given after
    // 123, as for the Talk order's top pie.
    run_to(&mut game, &schedule, 123);
    game.press(on_bookcase);
    game.release(on_bookcase);
    game.render();
    let pie: Vec<String> = game
        .menu()
        .expect("the bookcase's pie is open")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    // The recording's harness saw the same three entries.
    assert_eq!(pie, ["Study Cooking", "Study Mechanical", "Read a Book"]);
    run_to(&mut game, &schedule, 143);
    let read = pie_entry(&game, "Read a Book");
    let hash = |game: &Game| game.lot().world().hash();
    let before = hash(&game);
    game.hover(read);
    assert_ne!(hash(&game), before, "reaching the entry checked it");
    run_to(&mut game, &schedule, 186);
    let person = |game: &Game, id: u16| game.lot().world().objects[&id].person.clone().unwrap();
    assert_eq!(person(&game, mortimer).active.uid, 0);
    // Choosing the entry checks it again (0x5eb433): the release ended
    // at 187.
    game.press(read);
    game.release(read);
    assert!(game.menu().is_none());
    game.hover(recorded([384, 324]));
    // Running at once, as recorded at 187, with his last result 0.
    run_to(&mut game, &schedule, 187);
    let p = person(&game, mortimer);
    assert_eq!(action(&p.active), (1, bookcase as i16, 4110, 6, 50, 12));
    assert!(p.queue.is_empty());
    assert!(!last_result(&game));
    // His new frames start with what that check left in his frame
    // storage, as recorded.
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
    // Everyone's room is counted again in the frame after 606.
    run_to(&mut game, &schedule, 606);
    for (id, before) in [
        (alexander, 0x429a_aaab),
        (bella, 0x4225_ac1d),
        (mortimer, 0x429a_aaab),
        (salesman, 0x429a_aaab),
    ] {
        assert_eq!(room(&game, id), before, "{id}");
    }
    run_to(&mut game, &schedule, 607);
    for (id, after) in [
        (alexander, 0x4235_5555),
        (bella, 0x4277_073c),
        (mortimer, 0x4235_5555),
        (salesman, 0x4235_5555),
    ] {
        assert_eq!(room(&game, id), after, "{id}");
    }
    run_to(&mut game, &schedule, 900);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's snack recording with plumb-bob screenshots
/// (`goth-snack-bob-20261120`) replayed through the window's input layer:
/// a press on the fridge, then Have A Snack. Its frame watch gives the
/// frames the original drew, and its write watch on Mortimer's word 50
/// shows when the original listed a pie and checked an entry, so each
/// input is given at an update the watches bound (the second pointer
/// move's, 91, is a choice within its command's 90–93). A scratch
/// comparison found the lot equal to the recording's after every update
/// from 1 to 800 except for what
/// `docs/decisions/20261120-choosing-a-pie-entry-checks-it-again.md`
/// lists; this test checks the states below.
#[test]
fn the_recorded_snack_order_with_bob_shots_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse("0,1,2,3,32,62,92,122,152,172,201,223,253+30").expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (mortimer, fridge) = (21, 118);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let last_result = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    // The first two pointer moves list nothing. The second move's command
    // ran from 90 to 93, and the original listed nothing at the frame
    // after 92. The replay moves the pointer at 91, before that frame;
    // the recording does not say at which of those updates it moved.
    run_to(&mut game, &schedule, 85);
    game.hover(recorded([176, 222]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 91);
    game.hover(recorded([176, 210]));
    run_to(&mut game, &schedule, 93);
    assert_eq!(game.listed(), None);
    assert!(last_result(&game));
    // The third move ended at 120; the original listed the fridge's pie
    // after 122, and Mortimer's last result goes to 0 at 123.
    run_to(&mut game, &schedule, 122);
    game.hover(recorded([176, 198]));
    assert_eq!(game.listed(), Some((mortimer, fridge)));
    run_to(&mut game, &schedule, 123);
    assert!(!last_result(&game));
    // The press listed the pie again after 152; the harness saw the same
    // four entries, and the opening release ran from update 154.
    run_to(&mut game, &schedule, 152);
    assert!(last_result(&game));
    game.press(recorded([176, 198]));
    game.render();
    assert!(game.menu().is_some_and(|m| m.held()));
    let pie: Vec<String> = game
        .menu()
        .expect("the fridge's pie is open")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_string())
        .collect();
    assert_eq!(
        pie,
        [
            "Have A Snack",
            "Have Quick Breakfast",
            "Have Breakfast",
            "Serve Breakfast"
        ]
    );
    run_to(&mut game, &schedule, 153);
    assert!(!last_result(&game));
    run_to(&mut game, &schedule, 154);
    game.release(recorded([176, 198]));
    assert!(game.menu().is_some_and(|m| !m.held()));
    // The original checked Have A Snack when the pointer reached it,
    // after 172, did nothing at the mousedown (ended 202), and checked
    // and chose it at the release, after 223.
    run_to(&mut game, &schedule, 172);
    let snack = pie_entry(&game, "Have A Snack");
    game.hover(snack);
    run_to(&mut game, &schedule, 173);
    assert!(last_result(&game));
    run_to(&mut game, &schedule, 201);
    game.press(snack);
    assert!(game.menu().is_some_and(|m| m.held()));
    assert!(
        game.lot().world().objects[&mortimer]
            .person
            .as_ref()
            .unwrap()
            .queue
            .is_empty(),
        "pressing an entry does not order it before release"
    );
    run_to(&mut game, &schedule, 223);
    // The check's effects here are not told apart from the order's; the
    // Read and cancel tests pin them.
    game.release(snack);
    assert!(game.menu().is_none());
    game.hover(recorded([200, 123]));
    // Taken at once, as recorded at 224.
    run_to(&mut game, &schedule, 224);
    let p = game.lot().world().objects[&mortimer]
        .person
        .clone()
        .unwrap();
    assert_eq!(action(&p.active), (1, fridge as i16, 4103, 1, 50, 12));
    assert!(p.queue.is_empty());
    // His room is counted again in the frame after 523.
    run_to(&mut game, &schedule, 523);
    assert_eq!(room(&game, mortimer), 0x429a_aaab);
    run_to(&mut game, &schedule, 524);
    assert_eq!(room(&game, mortimer), 0x4234_0000);
    // After 643 the original listed the plumb bob's pie (object 383)
    // under the still pointer, and the selected Sim's word 50 goes to 1
    // at 644. The recording's word-50 watch catches each entry check at
    // 643 (0x458319, the write at 0x458387): its ebx, the check's target
    // (`[args+8]`, 0x45832b), is object 383's address in that update's
    // full state. Ours lists nothing.
    run_to(&mut game, &schedule, 800);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Track 2's second recording of the two-snack cancel order
/// (`goth-cancel-pick-20261120`), replayed through the window's input
/// layer. Its watches give the frames the original drew and the object
/// its pointer listed, each write at a frame's update. The first two
/// pointer moves are given within their commands; each later move is
/// given at the update of the listing it made. Mortimer's state bounds
/// the rest: the entry is reached before his last result goes to 1, the
/// choice and the cancels are given at the update before their effect. A
/// scratch comparison found the lot equal to the recording's after every
/// update from 1 to 845, in every word it compares, except for Bella's
/// local from 203 to 227, as in the other replays
/// (`docs/decisions/20261120-cancel-order-replayed-with-the-pick-watched.md`);
/// this test checks the states below.
#[test]
fn the_recorded_cancel_order_with_the_pick_watched_replayed_in_the_window_matches_the_recording() {
    let Some(install) = install() else {
        return;
    };
    let frames = Frames::parse(
        "0,1,2,3,33,63,93,123,153,166,188,210,240,270,300,330,360,390,411,431,446,476+30",
    )
    .expect("a schedule");
    let schedule = frames.clone();
    let mut game = Game::open(&Options {
        frames,
        ..options(install)
    })
    .expect("the Goth house opens");
    game.resize([800, 600]);
    let (mortimer, bella, fridge, counter) = (21, 18, 118, 119);
    assert_eq!(game.lot().world().selected(), Some(mortimer));
    let last_result = |game: &Game| game.lot().world().objects[&mortimer].last_result;
    let person = |game: &Game| {
        game.lot().world().objects[&mortimer]
            .person
            .clone()
            .unwrap()
    };
    let snack = |uid| (uid, fridge as i16, 4103, 1, 50, 12);
    let choose = |game: &mut Game, reach: u32, choice: u32| {
        run_to(game, &schedule, reach);
        let at = pie_entry(game, "Have A Snack");
        game.hover(at);
        run_to(game, &schedule, reach + 1);
        assert!(last_result(game));
        run_to(game, &schedule, choice);
        game.press(at);
        game.release(at);
        assert!(game.menu().is_none());
        game.hover(recorded([200, 123]));
    };
    // The second move's command ran from 88 to 94, and the original wrote
    // no listing at 93, where our frame shows the kitchen counter at the
    // first move's point. Where its pointer was at that frame is not
    // known; the replay moves it at 91, before the frame.
    run_to(&mut game, &schedule, 84);
    game.hover(recorded([176, 222]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 91);
    game.hover(recorded([176, 210]));
    run_to(&mut game, &schedule, 94);
    assert_eq!(game.listed(), None);
    assert!(last_result(&game));
    // The move onto the fridge ended at 122; it is given at 123, the
    // update of the original's listing, and his last result goes to 0 at
    // 124. The press lists the fridge again at 153.
    run_to(&mut game, &schedule, 123);
    game.hover(recorded([176, 198]));
    assert_eq!(game.listed(), Some((mortimer, fridge)));
    run_to(&mut game, &schedule, 124);
    assert!(!last_result(&game));
    run_to(&mut game, &schedule, 153);
    assert!(last_result(&game));
    game.press(recorded([176, 198]));
    game.release(recorded([176, 198]));
    game.render();
    assert!(game.menu().is_some());
    run_to(&mut game, &schedule, 154);
    assert!(!last_result(&game));
    // Have A Snack is reached after 166 and chosen after 210; taken at
    // once, as recorded at 211.
    choose(&mut game, 166, 210);
    run_to(&mut game, &schedule, 211);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(1));
    assert!(p.queue.is_empty());
    // Under the still pointer the original listed nothing (240).
    run_to(&mut game, &schedule, 240);
    assert_eq!(game.listed(), None);
    // The second order's moves, each given at the update of the
    // original's listing: the counter at 300, nothing at 330, the fridge
    // at 360; the press lists it again at 390.
    run_to(&mut game, &schedule, 300);
    game.hover(recorded([176, 222]));
    assert_eq!(game.listed(), Some((mortimer, counter)));
    run_to(&mut game, &schedule, 330);
    game.hover(recorded([176, 210]));
    assert_eq!(game.listed(), None);
    run_to(&mut game, &schedule, 360);
    game.hover(recorded([176, 198]));
    assert_eq!(game.listed(), Some((mortimer, fridge)));
    run_to(&mut game, &schedule, 390);
    game.press(recorded([176, 198]));
    game.release(recorded([176, 198]));
    game.render();
    assert!(game.menu().is_some());
    choose(&mut game, 411, 446);
    run_to(&mut game, &schedule, 447);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(1));
    assert_eq!(p.queue.iter().map(action).collect::<Vec<_>>(), [snack(5)]);
    run_to(&mut game, &schedule, 476);
    assert_eq!(game.listed(), None);
    assert_eq!(room(&game, bella), 0x4225_ac1d);
    run_to(&mut game, &schedule, 477);
    assert_eq!(room(&game, bella), 0x4277_073c);
    // Both presses on the icons act at their release's end: the queued
    // snack is taken off at 537, the running one cancelled at 627, and
    // neither earlier.
    run_to(&mut game, &schedule, 506);
    game.hover([104, 54]);
    run_to(&mut game, &schedule, 536);
    assert_eq!(
        person(&game).queue.iter().map(action).collect::<Vec<_>>(),
        [snack(5)]
    );
    game.press([104, 54]);
    run_to(&mut game, &schedule, 537);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(1));
    assert!(p.queue.is_empty());
    run_to(&mut game, &schedule, 596);
    game.hover([54, 54]);
    run_to(&mut game, &schedule, 626);
    let p = person(&game);
    assert_eq!(action(&p.active), snack(1));
    assert!(p.queue.is_empty());
    assert_eq!(p.data[33], 50);
    game.press([54, 54]);
    run_to(&mut game, &schedule, 627);
    let p = person(&game);
    assert_eq!(action(&p.active), (1, fridge as i16, 4103, 1, 50, 0x10c));
    assert_eq!(
        p.queue.iter().map(action).collect::<Vec<_>>(),
        [(6, mortimer as i16, 8318, 33, 50, 0)]
    );
    assert_eq!(p.data[33], 0);
    run_to(&mut game, &schedule, 776);
    assert_eq!(room(&game, mortimer), 0x415c_71c8);
    run_to(&mut game, &schedule, 777);
    assert_eq!(room(&game, mortimer), 0x4253_a203);
    run_to(&mut game, &schedule, 845);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}
