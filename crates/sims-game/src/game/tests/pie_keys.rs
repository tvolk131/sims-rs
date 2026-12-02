//! Keys and Shift on an open pie menu: Tab pages (-3), Escape backs out or
//! closes (-1), Space cycles the Sim and presses again (-2), all through
//! `cWinLive`'s key handler `0x51ba1c`; Shift held at a pick keeps the pie
//! open (`0x48dd67`).

use super::*;
use crate::game::PieKey;
use sims_ui::pie::SHOWN;

/// Where the test pies open: the middle of the house view above the panel.
const AT: [i32; 2] = [400, 250];

fn open_pack_game() -> Game {
    let pack = crate::open_pack::discover_open_pack_dir().expect("the workspace's open-pack/");
    let mut game = Game::open_open_pack(&pack, &[], true, Frames::default()).expect("open pack");
    game.resize([800, 600]);
    assert_eq!(game.run(1), 1);
    let _ = game.render();
    let _ = game.take_sounds();
    game
}

/// Opens a pie of fallback entries named `names` (numbered by their place)
/// on the other starter Sim, as from a press at [`AT`], and settles it with
/// the opening release in its dead zone. Returns the menu's person.
fn open_pie(game: &mut Game, names: &[&str]) -> u16 {
    let person = game.lot.world().selected().expect("selected starter Sim");
    let target = game
        .lot
        .world()
        .people
        .iter()
        .copied()
        .find(|&id| id != person)
        .expect("other starter Sim");
    let entries = names
        .iter()
        .enumerate()
        .map(|(n, label)| menu::Entry {
            menu: u32::try_from(n).unwrap(),
            label: (*label).into(),
            action: None,
        })
        .collect();
    game.hud.menu = Some(Menu::new(
        person,
        target,
        entries,
        AT,
        &game.hud.art,
        game.view.size,
    ));
    let _ = game.release(AT);
    let menu = game.menu().expect("the opening release settles the pie");
    assert!(!menu.labels().is_empty(), "the open pack lays the pie out");
    person
}

fn shown(game: &Game) -> Vec<String> {
    game.menu()
        .expect("an open pie")
        .labels()
        .into_iter()
        .map(|(text, _)| text.to_owned())
        .collect()
}

fn label_point(game: &Game, text: &str) -> [i32; 2] {
    let (_, r) = game
        .menu()
        .expect("an open pie")
        .labels()
        .into_iter()
        .find(|(t, _)| *t == text)
        .unwrap_or_else(|| panic!("{text:?} is shown"));
    [r.x + r.width / 2, r.y + r.height / 2]
}

fn choose(game: &mut Game, point: [i32; 2]) {
    let _ = game.press(point);
    let _ = game.release(point);
}

fn choose_label(game: &mut Game, text: &str) {
    let point = label_point(game, text);
    choose(game, point);
}

fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("Entry {n}")).collect()
}

#[test]
fn tab_pages_an_open_pie_whose_new_page_hover_and_press_hit_and_never_steps_the_floor() {
    let mut game = open_pack_game();
    // No pie: Tab is the lot's floor key, not the pie's.
    assert_eq!(game.pie_key(PieKey::Tab), None);

    let names = numbered(20);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    open_pie(&mut game, &names);
    assert_eq!(shown(&game), names[..SHOWN]);
    let camera = game.view.camera;
    let _ = game.take_sounds();

    // 0x51ba1c answers -3; 0x48dac2 pages the open menu by SHOWN entries.
    assert_eq!(game.pie_key(PieKey::Tab), Some(Outcome::redraw()));
    let menu = game.menu().expect("Tab keeps the pie open");
    assert_eq!(menu.page(), SHOWN);
    assert_eq!(shown(&game), names[SHOWN..]);
    assert_eq!(
        game.view.camera, camera,
        "Tab with a pie open steps no floor"
    );
    assert!(
        !played(&mut game, crate::hud::ERROR),
        "Tab with a pie open does not try the floor-up button"
    );

    // The layout was rebuilt at once: hover and press hit page-2 entries.
    let point = label_point(&game, "Entry 13");
    let _ = game.hover(point);
    assert_eq!(game.menu().unwrap().highlighted(point), Some(13));
    choose(&mut game, point);
    assert!(game.menu().is_none(), "a plain pick closes the pie");
    assert!(
        game.note.as_deref().is_some_and(|n| n.contains("Entry 13")),
        "the page-2 entry was the one ordered: {:?}",
        game.note
    );

    // 20 entries: a second Tab finds fewer than SHOWN past page 12 and goes
    // back to the first page.
    open_pie(&mut game, &names);
    let _ = game.pie_key(PieKey::Tab);
    let _ = game.pie_key(PieKey::Tab);
    assert_eq!(game.menu().unwrap().page(), 0);
    assert_eq!(shown(&game), names[..SHOWN]);
}

#[test]
fn tab_in_a_submenu_pages_the_submenu() {
    let mut game = open_pack_game();
    let studies = numbered(14)
        .into_iter()
        .map(|n| format!("Study/{n}"))
        .collect::<Vec<_>>();
    let mut names = vec!["Read"];
    names.extend(studies.iter().map(String::as_str));
    open_pie(&mut game, &names);
    let study = label_point(&game, "Study");
    choose(&mut game, study);
    assert!(game.menu().unwrap().in_submenu());
    assert_eq!(shown(&game).len(), SHOWN);
    assert_eq!(game.pie_key(PieKey::Tab), Some(Outcome::redraw()));
    assert!(
        game.menu().unwrap().in_submenu(),
        "paging stays in the submenu"
    );
    assert_eq!(game.menu().unwrap().page(), SHOWN);
    assert_eq!(shown(&game), ["Entry 12", "Entry 13"]);
}

#[test]
fn escape_backs_out_of_a_submenu_in_its_dead_zone_closes_otherwise_and_goes_no_further() {
    let mut game = open_pack_game();
    // A tutorial marker the lot's own Escape (0x4d14a5) would hide.
    let id = sims_ui::hud::id::ZOOM_IN as i16;
    let zoom_in = MarkerTarget::Button(id);
    game.keep_ui_effects(vec![UiEffectEvent::Button {
        id,
        highlight: true,
    }]);
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    let paused = game.paused();
    let mode = game.mode();

    open_pie(&mut game, &["Read", "Study/Cooking", "Study/Mechanical"]);
    let study = label_point(&game, "Study");
    choose(&mut game, study);
    let menu = game.menu().expect("the submenu opened");
    assert!(menu.in_submenu());
    // The pointer was moved to the submenu's middle (0x48d9c0), inside its
    // dead zone: Escape goes back to the first menu (0x48dafb..0x48db38).
    assert_eq!(game.pointer, menu.active_center());
    assert!(game.escape_lot());
    let menu = game.menu().expect("Escape in the dead zone keeps the pie");
    assert!(!menu.in_submenu());
    assert_eq!(shown(&game), ["Read", "Study"]);
    // On the first menu Escape closes the pie (0x48dc2a → 0x48dce2(0)).
    assert!(game.escape_lot());
    assert!(game.menu().is_none());
    // Neither Escape reached the lot's handler or anything after it.
    assert_eq!(game.tutorial_marker(), Some(zoom_in));
    assert_eq!(game.paused(), paused);
    assert_eq!(game.mode(), mode);

    // With the pointer past the submenu's dead zone, Escape closes it all.
    open_pie(&mut game, &["Read", "Study/Cooking", "Study/Mechanical"]);
    let study = label_point(&game, "Study");
    choose(&mut game, study);
    assert!(game.menu().unwrap().in_submenu());
    let _ = game.hover([60, 60]);
    assert!(game.escape_lot());
    assert!(game.menu().is_none(), "Escape past the dead zone closes");
    assert_eq!(game.tutorial_marker(), Some(zoom_in));

    // Without a pie the lot's Escape runs again and hides the marker.
    assert_eq!(game.pie_key(PieKey::Escape), None);
    let _ = game.escape_lot();
    assert_eq!(game.tutorial_marker(), None);
}

#[test]
fn space_selects_the_next_sim_and_presses_again_where_the_pie_opened() {
    let mut game = open_pack_game();
    let ((object, point), _) = find_two_pickable_objects(&mut game);
    let first = game.local_selected_sim().expect("a selected Sim");
    let _ = game.press(point);
    let menu = game.menu().expect("the press opens the object's pie");
    assert_eq!(
        (menu.person, menu.object, menu.opened_at()),
        (first, object, point)
    );
    let _ = game.release(point);
    assert!(game.menu().is_some());
    // The player has the pointer over an entry of the pie.
    let (_, entry) = game.menu().unwrap().labels()[0];
    let hovered = [entry.x + entry.width / 2, entry.y + entry.height / 2];
    let _ = game.hover(hovered);

    // 0x445501 cycles the selection first, then -2 closes the pie and the
    // picker runs the same press again (0x48d0c4..0x48d103 → 0x48cc2e).
    assert_eq!(game.pie_key(PieKey::Space), Some(Outcome::redraw()));
    let second = game.local_selected_sim().expect("a selected Sim");
    assert_ne!(second, first, "Space selects the next Sim");
    let menu = game.menu().expect("the press reopens the pie");
    assert_eq!(
        (menu.person, menu.object, menu.opened_at()),
        (second, object, point),
        "the same object's pie, for the newly selected Sim, where it opened"
    );
    // The click that opened it is over (the button is up when the picker
    // runs the pie again, 0x48d992 → 0x5ebadd): it is settled, so the next
    // click chooses wherever it lands, even in the dead zone.
    assert!(!menu.held());
    assert!(menu.will_choose(point));
    // The pointer stays where the player has it (the menu did not have to
    // move), and the hit is taken from there.
    assert_eq!(game.pointer, Some(hovered));
    assert_eq!(game.highlighted, menu.highlighted(hovered));

    // Space with the button still down from the opening press: the new pie
    // is on that press, and the button's release in the dead zone settles
    // it rather than choosing.
    assert!(game.close_menu());
    let _ = game.press(point);
    assert!(game.menu().unwrap().held());
    let _ = game.pie_key(PieKey::Space);
    let third = game.local_selected_sim().unwrap();
    let menu = game.menu().expect("reopened");
    assert_eq!(menu.person, third);
    assert!(menu.held());
    assert!(!menu.will_choose(point));
    let _ = game.release(point);
    assert!(game.menu().is_some(), "the release settles it");

    // The open camera strip guards the lot's own Space, not the pie's
    // (0x51ba53 calls 0x445501 unconditionally).
    let size = game.view.size;
    assert!(game.hud.toggle_camera_strip(size));
    let _ = game.pie_key(PieKey::Space);
    assert_ne!(game.local_selected_sim(), Some(third));
    assert_eq!(
        game.menu().unwrap().person,
        game.local_selected_sim().unwrap()
    );
    let _ = game.hud.toggle_camera_strip(size);

    // No pie: Space is the lot's own next-Sim key.
    assert!(game.close_menu());
    assert_eq!(game.pie_key(PieKey::Space), None);
}

#[test]
fn space_in_coop_reopens_the_pie_once_the_selection_applies() {
    let mut host = open_pack_game();
    let ((object, point), _) = find_two_pickable_objects(&mut host);
    let mesh = sims_net::MemoryMesh::new(4303);
    let transport = mesh.add_node("mem://pie-keys-space-host");
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(transport),
        sims_net::ManifestDigest([0x46; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    let _ = host.coop_pump(true, true).expect("pump");
    let first = host.local_selected_sim().expect("a selected Sim");
    let _ = host.press(point);
    let _ = host.release(point);
    assert_eq!(host.menu().expect("the co-op pie").person, first);

    // The selection goes out as a lockstep command: no pie for the old Sim
    // meanwhile.
    assert_eq!(host.pie_key(PieKey::Space), Some(Outcome::redraw()));
    assert_eq!(host.local_selected_sim(), Some(first));
    assert!(host.menu().is_none(), "nothing reopens for the old Sim");

    // Once its batch runs, the press runs again for the Sim selected.
    let _ = host.coop_pump(true, true).expect("pump");
    let second = host.local_selected_sim().expect("a selected Sim");
    assert_ne!(second, first);
    let menu = host.menu().expect("the pie reopens for the next Sim");
    assert_eq!(
        (menu.person, menu.object, menu.opened_at()),
        (second, object, point)
    );
    assert!(!menu.held());

    // Held through Space and released before the batch: the pie opens
    // with the button up, settled.
    let _ = host.close_menu();
    let _ = host.press(point);
    let _ = host.pie_key(PieKey::Space);
    assert!(host.menu().is_none());
    let _ = host.release_outside();
    let _ = host.coop_pump(true, true).expect("pump");
    let menu = host.menu().expect("reopened after the release");
    assert!(!menu.held());
    assert!(menu.will_choose(point));

    // Leaving Live Mode before the batch forgets it, even back in Live.
    let before = host.local_selected_sim();
    let _ = host.pie_key(PieKey::Space);
    host.set_mode(Mode::Buy);
    host.set_mode(Mode::Live);
    for _ in 0..4 {
        let _ = host.coop_pump(true, true).expect("pump");
    }
    assert_ne!(host.local_selected_sim(), before);
    assert!(host.menu().is_none(), "no pie after leaving Live Mode");

    // A press before the batch forgets the press again.
    let _ = host.press(point);
    let _ = host.release(point);
    assert!(host.menu().is_some());
    let before = host.local_selected_sim();
    let _ = host.pie_key(PieKey::Space);
    assert!(host.menu().is_none());
    let _ = host.press([5, 5]);
    let _ = host.release([5, 5]);
    let _ = host.coop_pump(true, true).expect("pump");
    assert_ne!(host.local_selected_sim(), before);
    assert!(host.menu().is_none(), "the forgotten press opens nothing");
}

#[test]
fn a_pick_with_shift_held_keeps_the_pie_open_on_success_and_failure_and_a_plain_pick_closes_it() {
    let mut game = open_pack_game();
    let ((object, point), _) = find_two_pickable_objects(&mut game);
    let person = game.local_selected_sim().expect("a selected Sim");
    let queued = |game: &Game| {
        game.lot.world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .queue
            .len()
    };
    let _ = game.press(point);
    let _ = game.release(point);
    let menu = game.menu().expect("the object's pie");
    let entries = menu.entries.len();
    // The entries the first menu shows that are actions, not submenus.
    let actions: Vec<String> = menu.entries[..entries.min(SHOWN)]
        .iter()
        .filter(|e| !e.label.contains('/'))
        .map(|e| e.label.clone())
        .collect();
    assert!(!actions.is_empty(), "the object offers an action");

    // Shift held (`GetKeyState(VK_SHIFT) < 0`): every pick, queued or
    // refused, leaves the pie open on the same page with the same entries,
    // settled, so the next click picks at once.
    game.set_shift(true);
    let before = queued(&game);
    for label in &actions {
        choose_label(&mut game, label);
        let menu = game.menu().expect("a Shift pick keeps the pie open");
        assert_eq!((menu.object, menu.page()), (object, 0));
        assert_eq!(menu.entries.len(), entries);
        assert!(!menu.held());
        assert!(!menu.in_submenu());
    }
    assert!(
        queued(&game) > before,
        "Shift picks still queue: {:?}",
        game.note
    );

    // Shift released: the next pick closes the pie.
    game.set_shift(false);
    choose_label(&mut game, &actions[0]);
    assert!(game.menu().is_none(), "a plain pick closes the pie");

    // A refused pick with Shift held leaves the pie open too (0x48de33 only
    // closes when Shift is up); without Shift it closes.
    open_pie(&mut game, &["Nothing"]);
    game.hud.menu.as_mut().unwrap().entries[0].menu = 0xffff;
    game.set_shift(true);
    choose_label(&mut game, "Nothing");
    assert!(
        game.note
            .as_deref()
            .is_some_and(|n| n.contains("not queued")),
        "{:?}",
        game.note
    );
    assert!(game.menu().is_some(), "a refused Shift pick keeps the pie");
    game.set_shift(false);
    choose_label(&mut game, "Nothing");
    assert!(game.menu().is_none(), "a refused plain pick closes the pie");
}

#[test]
fn a_shift_pick_in_a_submenu_stays_in_the_submenu() {
    let mut game = open_pack_game();
    open_pie(&mut game, &["Read", "Study/Cooking", "Study/Mechanical"]);
    choose_label(&mut game, "Study");
    assert!(game.menu().unwrap().in_submenu());
    game.set_shift(true);
    choose_label(&mut game, "Mechanical");
    let menu = game.menu().expect("the Shift pick keeps the pie");
    assert!(menu.in_submenu(), "no submenu reset: the level stays");
    assert_eq!(shown(&game), ["Cooking", "Mechanical"]);
    // Escape from the submenu's middle still backs out afterwards.
    let middle = game.menu().unwrap().active_center().unwrap();
    let _ = game.hover(middle);
    assert!(game.escape_lot());
    assert!(!game.menu().unwrap().in_submenu());
}

#[test]
fn a_shift_pick_in_coop_only_sends_the_pick_and_keeps_the_local_pie() {
    let mut host = open_pack_game();
    let ((object, point), _) = find_two_pickable_objects(&mut host);
    let mesh = sims_net::MemoryMesh::new(4302);
    let transport = mesh.add_node("mem://pie-keys-host");
    host.coop_start_host_with_transport(
        crate::coop::CoopTransport::memory(transport),
        sims_net::ManifestDigest([0x45; 32]),
        crate::coop::CoopStartOptions {
            player_name: "Host".into(),
            prime_tick_on_start: true,
            ..crate::coop::CoopStartOptions::default()
        },
    )
    .expect("start host");
    assert!(host.coop.is_active());
    let _ = host.press(point);
    let _ = host.release(point);
    let menu = host.menu().expect("the co-op pie");
    assert_eq!(menu.object, object);
    let action = menu.entries[..menu.entries.len().min(SHOWN)]
        .iter()
        .find(|e| !e.label.contains('/'))
        .expect("an action")
        .label
        .clone();
    let hash = host.lot.world().hash();
    host.set_shift(true);
    choose_label(&mut host, &action);
    assert!(
        host.note.as_deref().is_some_and(|n| n.starts_with("Sent")),
        "{:?}",
        host.note
    );
    assert!(host.menu().is_some(), "Shift keeps the local pie open");
    assert_eq!(
        host.lot.world().hash(),
        hash,
        "the pick only goes out as a lockstep command"
    );
    host.set_shift(false);
    choose_label(&mut host, &action);
    assert!(host.menu().is_none());
}
