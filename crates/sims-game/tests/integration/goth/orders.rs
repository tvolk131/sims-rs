//! Interactions and orders: the menus objects and tiles offer, the pie, the queue's icons, cancels
//! and selecting a Goth.

use super::*;

#[test]
fn the_fridge_and_the_bookshelf_offer_their_interactions() {
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut lot =
        sims_vm::boot::Lot::load(&install, &house, &[3], sims_vm::boot::Frames::default())
            .expect("the Goth house boots");
    let assets = open_house(&install, &house)
        .expect("the house opens")
        .assets;
    let person = lot.world().selected().expect("a Sim is selected");
    // Every object's menu, or why it is not listed. A listing the
    // simulation could not make leaves the lot as it was.
    let ids: Vec<u16> = lot.world().objects.keys().copied().collect();
    let mut menus: Vec<(u16, Result<sims_game::menu::Listing, String>)> = Vec::new();
    for id in ids {
        let before = lot.world().hash();
        let listing = sims_game::menu::entries(&mut lot, &assets, person, id);
        if !listing.as_ref().is_ok_and(|l| l.unchecked.is_none()) {
            assert_eq!(lot.world().hash(), before, "object {id}: {listing:?}");
        }
        menus.push((id, listing));
    }
    let labels = |id: u16| -> Vec<String> {
        menus
            .iter()
            .find(|(i, _)| *i == id)
            .and_then(|(_, m)| m.as_ref().ok())
            .map(|m| m.entries.iter().map(|e| e.label.clone()).collect())
            .unwrap_or_default()
    };
    let find = |label: &str| {
        menus
            .iter()
            .find(|(_, m)| {
                m.as_ref()
                    .is_ok_and(|m| m.entries.iter().any(|e| e.label == label))
            })
            .map(|(id, _)| *id)
            .unwrap_or_else(|| panic!("nothing offers {label}"))
    };
    let fridge = find("Have A Snack");
    let shelf = find("Read a Book");
    // The simulation lists the fridge itself; at the morning the house
    // loads in, its check tree names the meals breakfasts (0x458789).
    let fridge_menu = labels(fridge);
    assert_eq!(
        fridge_menu,
        [
            "Have A Snack",
            "Have Quick Breakfast",
            "Have Breakfast",
            "Serve Breakfast"
        ],
    );
    assert!(
        menus
            .iter()
            .any(|(id, m)| *id == fridge && m.as_ref().is_ok_and(|m| m.unchecked.is_none()))
    );
    // The simulation lists many of them itself, naming an entry with
    // flag 0x80 with a "*" before it.
    let checked: Vec<&sims_game::menu::Listing> = menus
        .iter()
        .filter_map(|(_, m)| m.as_ref().ok())
        .filter(|m| m.unchecked.is_none() && !m.entries.is_empty())
        .collect();
    assert!(checked.len() >= 10, "{}", checked.len());
    assert!(
        checked
            .iter()
            .any(|m| m.entries.iter().any(|e| e.label.starts_with('*')))
    );
    let entry = sims_game::menu::entries(&mut lot, &assets, person, shelf)
        .expect("the menu is listed")
        .entries
        .into_iter()
        .find(|e| e.label == "Read a Book")
        .expect("Read a Book");
    // Queued as choosing it does: the offered action, or by its number.
    let queued = match entry.action.clone() {
        Some(action) => lot.pick(person, action),
        None => lot.queue_interaction(person, shelf, entry.menu),
    };
    assert!(matches!(queued, Ok(Some(_))), "{queued:?}");
    let queue = &lot.world().objects[&person].person.as_ref().unwrap().queue;
    assert!(
        queue
            .iter()
            .any(|a| a.target == shelf as i16 && a.table_index == entry.menu as i32),
        "{queue:?}"
    );
}

#[test]
fn a_tile_offers_the_menu_of_the_tile_its_orders_go_to() {
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut lot =
        sims_vm::boot::Lot::load(&install, &house, &[3], sims_vm::boot::Frames::default())
            .expect("the Goth house boots");
    let assets = open_house(&install, &house)
        .expect("the house opens")
        .assets;
    let person = lot.world().selected().expect("a Sim is selected");
    let mut redirected = 0;
    // The redirected tiles that offer something, with the first entry.
    let mut offered = Vec::new();
    let ids: Vec<u16> = lot.world().objects.keys().copied().collect();
    // The menu numbers and labels a listing shows, or its error.
    let shown = |listing: &Result<sims_game::menu::Listing, String>| {
        listing.as_ref().map_err(String::clone).map(|l| {
            let entries: Vec<(u32, String)> = l
                .entries
                .iter()
                .map(|e| (e.menu, e.label.clone()))
                .collect();
            (entries, l.unchecked.clone())
        })
    };
    for id in ids {
        let target = sims_game::menu::target(&lot, id).expect("a target");
        let listing = sims_game::menu::entries(&mut lot, &assets, person, id);
        assert_eq!(
            shown(&listing),
            shown(&sims_game::menu::entries(&mut lot, &assets, person, target)),
            "object {id} and its target {target}"
        );
        if target != id {
            redirected += 1;
            if let Ok(listing) = listing
                && let Some(entry) = listing.entries.first()
            {
                offered.push((id, target, entry.clone()));
            }
        }
    }
    // The beds' and the guitar's other tiles send their orders on.
    assert!(redirected >= 8, "{redirected}");
    // An order on such a tile goes where the menu said it would.
    let (tile, target, entry) = offered
        .first()
        .expect("a tile that offers something")
        .clone();
    let queued = match entry.action.clone() {
        Some(action) => lot.pick(person, action),
        None => lot.queue_interaction(person, tile, entry.menu),
    };
    assert!(matches!(queued, Ok(Some(_))), "{queued:?}");
    let queue = &lot.world().objects[&person].person.as_ref().unwrap().queue;
    assert!(
        queue
            .iter()
            .any(|a| a.target == target as i16 && a.table_index == entry.menu as i32),
        "tile {tile}, target {target}: {queue:?}"
    );
}

#[test]
fn a_menu_for_someone_who_is_not_a_person_is_an_error() {
    let Some(install) = install() else {
        return;
    };
    let house = goth_house(&install);
    let mut lot =
        sims_vm::boot::Lot::load(&install, &house, &[3], sims_vm::boot::Frames::default())
            .expect("the Goth house boots");
    let assets = open_house(&install, &house)
        .expect("the house opens")
        .assets;
    let person = lot.world().selected().expect("a Sim is selected");
    let thing = *lot
        .world()
        .objects
        .iter()
        .find(|(_, o)| o.person.is_none())
        .expect("an object that is not a person")
        .0;
    // Not something unported: no fallback menu is shown.
    let before = lot.world().hash();
    let listing = sims_game::menu::entries(&mut lot, &assets, thing, person);
    assert!(listing.is_err(), "{listing:?}");
    assert_eq!(lot.world().hash(), before);
}

#[test]
fn the_pointer_reaching_an_object_lists_its_menu_and_a_click_lists_it_again() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize([800, 600]);
    game.render();
    let person = game.lot().world().selected().expect("a Sim is selected");
    // Points over objects on the lot, not over the panel.
    let points: Vec<([i32; 2], u16)> = (0..600)
        .step_by(6)
        .flat_map(|y| (0..800).step_by(6).map(move |x| [x, y]))
        .filter(|&p| !game.over_panel(p))
        .filter_map(|p| game.under(p).map(|id| (p, id)))
        .collect();
    assert!(!points.is_empty());
    let mut opened = false;
    for (point, id) in points {
        // Off every object, then onto this one: it is listed.
        game.leave();
        assert_eq!(game.listed(), None);
        game.hover(point);
        assert_eq!(game.listed(), Some((person, id)), "{point:?}");
        // Moving on the same object lists nothing again.
        let before = game.lot().world().hash();
        game.hover(point);
        assert_eq!(game.lot().world().hash(), before);
        assert_eq!(game.listed(), Some((person, id)));
        // A click lists the menu again (0x48cbec) and opens that
        // listing, when it offers anything.
        game.press(point);
        assert_eq!(game.listed(), None);
        if game.close_menu() {
            opened = true;
            break;
        }
    }
    assert!(opened, "no object's menu opened");
}

/// The plumb bob is picked as itself, not as the person under it: the
/// original's bob draw makes the bob the graphic under the pointer when
/// it changes the depth there (0x586455), and the pick then lists the
/// bob's pie (0x48ca2c → 0x48c834). With the pointer on a pixel of the
/// bob, the selected Sim's pie is listed on object 383. As in the snack order's
/// recording at update 622, of Mortimer's object words only data word 50
/// changes, to 1 (his running checks' word, set by the bob's check
/// trees); his frames (tree, node, locals) and his last result stay as
/// they were.
#[test]
fn the_pointer_on_the_plumb_bob_lists_the_bobs_menu() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize([800, 600]);
    game.render();
    let world = game.lot().world();
    assert_eq!(world.selected(), Some(21));
    let bob = sims_people::bob::held_by(world, 21).expect("Mortimer holds the bob");
    assert_eq!(bob, 383);
    let point = (0..600)
        .flat_map(|y| (0..800).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(bob))
        .expect("the bob is shown");
    let mortimer = |game: &Game| {
        let o = &game.lot().world().objects[&21];
        let stack: Vec<_> = o
            .stack
            .iter()
            .map(|f| (f.tree, f.node, f.locals.clone()))
            .collect();
        (o.data[50], o.last_result, stack)
    };
    let (word, last, stack) = mortimer(&game);
    assert_eq!(word, 0);
    game.hover(point);
    assert_eq!(game.listed(), Some((21, bob)));
    assert_eq!(mortimer(&game), (1, last, stack));
}

/// The sprite pick works on a turned view as on the first: in each of
/// the four rotations, most pixels that show an object pick it. A turn
/// takes effect on the pick with the frame drawn through it, not before:
/// until then the pointer picks from the frame on screen.
#[test]
fn the_pointer_picks_what_each_turned_view_shows() {
    use sims_game::view::Move;
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize([800, 600]);
    let points: Vec<[i32; 2]> = (0..600)
        .step_by(3)
        .flat_map(|y| (0..800).step_by(3).map(move |x| [x, y]))
        .collect();
    for turn in 0..4 {
        game.render();
        let picks: Vec<Option<u16>> = points.iter().map(|&p| game.under(p)).collect();
        let world = game.lot().world();
        let (mut shown, mut agree) = (0, 0);
        for (&[x, y], &picked) in points.iter().zip(&picks) {
            let Some(id) = game.canvas().id_at(x, y) else {
                continue;
            };
            if game.over_panel([x, y]) || world.objects[&id].person.is_some() {
                continue;
            }
            shown += 1;
            agree += usize::from(picked == Some(id));
        }
        assert!(
            shown > 1000 && agree * 4 > shown * 3,
            "turn {turn}: the pick finds the shown object at {agree} of {shown} pixels"
        );
        // Turned but not drawn yet: the picks are the frame's on screen.
        game.apply(Move::Rotate(true));
        let after: Vec<Option<u16>> = points.iter().map(|&p| game.under(p)).collect();
        assert!(
            after == picks,
            "turn {turn}: the pick moved before the frame"
        );
    }
}

#[test]
fn a_snack_is_chosen_from_the_fridges_pie() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let person = game.lot().world().selected().expect("a Sim is selected");
    let (fridge, snack, number) = snack_pie(&mut game);
    let queued = |game: &Game| {
        let queue = &game.lot().world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .queue;
        queue
            .iter()
            .filter(|a| a.target == fridge as i16 && a.table_index == number as i32)
            .count()
    };
    let before = queued(&game);
    game.press(snack);
    assert!(
        game.menu().is_some(),
        "pressing on an entry does not close the pie"
    );
    game.release(snack);
    assert!(
        game.menu().is_none(),
        "releasing on an entry closes the pie"
    );
    // Have A Snack, not another of the fridge's entries, is queued.
    assert_eq!(queued(&game), before + 1);
    // The panel follows the lot as it runs: Mortimer pays 5 for the snack
    // (at tick 820) and eats it, and the clock moves on.
    game.render();
    let start = panel(&game, person);
    assert_eq!(start.money, "$2,542");
    assert_eq!(game.run(850), 850);
    game.render();
    let fed = panel(&game, person);
    assert_eq!(fed.money, "$2,537");
    // He eats: the fridge gave him the action, whose icon is the snack
    // (object 263), yellow now that it is under way (person data word 39,
    // set at tick 837).
    let snack_guid = game.lot().world().objects[&263].guid;
    let running = &game.queue().icons[0];
    assert_eq!(
        running.uid,
        game.lot().world().objects[&person]
            .person
            .as_ref()
            .unwrap()
            .active
            .uid
    );
    assert_eq!(running.picture, Picture::Object(snack_guid));
    assert!(running.yellow);
    assert_ne!(fed.clock, start.clock);
    assert_ne!(fed.hunger, start.hunger);
    // The pointer on the selected person's portrait shows nothing over
    // it: the portrait's tip needs a press (tooltip flag 2, 0x51f0cf).
    let (portrait, guid) = game
        .panel()
        .iter()
        .find_map(|i| match i.kind {
            Kind::Portrait {
                guid,
                selected: true,
                ..
            } => Some((i.rect, guid)),
            _ => None,
        })
        .expect("the selected Sim's portrait");
    assert_eq!(guid, game.lot().world().objects[&person].guid);
    let balloon = |game: &Game| {
        game.panel()
            .iter()
            .any(|i| matches!(i.kind, Kind::Balloon(_)))
    };
    let at = [portrait.x + 20, portrait.y + 20];
    game.hover(at);
    game.render();
    assert!(!balloon(&game), "a balloon from hovering alone");
    // A press arms the tip; it opens once the delay after it is over,
    // over the strip, with the person's biography.
    let _ = game.press(at);
    let _ = game.release(at);
    game.render();
    assert!(!balloon(&game), "a balloon before the tip's delay");
    game.advance_while(1, 0, |_| false);
    game.advance_while(400_000, 0, |_| false);
    game.render();
    assert!(balloon(&game), "no balloon after a press on the portrait");
    // The pointer leaving the window takes it away.
    assert!(game.leave(), "leaving does not redraw");
    game.render();
    assert!(!balloon(&game), "the balloon stays after the pointer left");
}

/// The snack queued from the fridge's pie shows as an icon in the top
/// left; a press on it cancels it, and so does a press on the icon of the
/// snack Mortimer is doing (`Lot::cancel`, 0x4cb126).
#[test]
fn a_press_on_an_actions_icon_cancels_it() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let person = game.lot().world().selected().expect("a Sim is selected");
    let mortimer = |game: &Game| game.lot().world().objects[&person].person.clone().unwrap();
    // He is doing nothing, so nothing shows.
    assert!(game.queue().icons.is_empty());
    let (_, snack, _) = snack_pie(&mut game);
    game.press(snack);
    game.release(snack);
    game.render();
    let [queued] = &mortimer(&game).queue[..] else {
        panic!("{:?}", mortimer(&game).queue);
    };
    // The icon is the fridge's (object 118), grey, at (32, 32).
    let fridge = game.lot().world().objects[&118].guid;
    let [icon] = game
        .queue()
        .icons
        .clone()
        .try_into()
        .unwrap_or_else(|icons| {
            panic!("{icons:?}");
        });
    assert_eq!(icon.uid, queued.uid);
    assert_eq!(icon.picture, Picture::Object(fridge));
    assert!(!icon.yellow && !icon.cancelled);
    assert_eq!(icon.rect, Rect::new(32, 32, 45, 45));
    let centre = [icon.rect.x + 22, icon.rect.y + 22];
    // In a narrow window with `--debug` enabled, the note the order left across
    // the top wraps down over the icon; a press there is the band's, and cancels
    // nothing. The press clears the note.
    game.set_debug(true);
    game.resize([80, 600]);
    game.render();
    game.take_sounds();
    let under_band = [icon.rect.x + 22, icon.rect.y + 8];
    assert_eq!(game.queue().at(under_band).map(|i| i.uid), Some(icon.uid));
    game.press(under_band);
    assert_eq!(mortimer(&game).queue.len(), 1);
    assert!(game.take_sounds().is_empty());
    game.set_debug(false);
    game.resize([800, 600]);
    game.render();
    // A press on it takes it off the queue, with the interface's sound.
    assert!(game.over_panel(centre));
    game.press(centre);
    assert!(mortimer(&game).queue.is_empty());
    assert_eq!(game.take_sounds(), [delete()]);
    game.render();
    assert!(game.queue().icons.is_empty());
    // Queued again, he takes it 100 ticks later.
    let (_, snack, _) = snack_pie(&mut game);
    game.press(snack);
    game.release(snack);
    let uid = mortimer(&game).queue[0].uid;
    for _ in 0..100 {
        assert_eq!(game.run(1), 1);
    }
    assert_eq!(mortimer(&game).active.uid, uid);
    game.render();
    let icon = game.queue().icons[0].clone();
    assert_eq!((icon.uid, icon.yellow, icon.cancelled), (uid, false, false));
    // A press on the running snack cancels it: the cross shows, and a
    // second press does nothing.
    game.take_sounds();
    game.press([icon.rect.x + 22, icon.rect.y + 22]);
    assert_ne!(mortimer(&game).active.flags & 0x100, 0);
    assert_eq!(game.take_sounds(), [delete()]);
    game.render();
    assert!(game.queue().icons[0].cancelled);
    let before = mortimer(&game);
    game.press([icon.rect.x + 22, icon.rect.y + 22]);
    assert!(game.take_sounds().is_empty());
    assert_eq!(mortimer(&game).queue.len(), before.queue.len());
}

/// The fridge's icon, queued, and the snack's, running, show their
/// types' catalog pictures: the left cell of each one's own 74 by 37
/// thumbnail (`BMP_` of its catalog strings ID), centred in the icon
/// (0x4cbdc3, 0x4ccaa0).
#[test]
fn the_queues_icons_show_their_objects_catalog_pictures() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install.clone())).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let (_, snack, _) = snack_pie(&mut game);
    game.press(snack);
    game.release(snack);
    game.render();
    let thumbnails = Thumbnails::new(&install);
    let fridge = game.lot().world().objects[&118].guid;
    assert_eq!(game.queue().icons[0].picture, Picture::Object(fridge));
    thumbnails.check(&game, fridge);
    // He eats the snack (object 263), its icon now the running one.
    assert_eq!(game.run(850), 850);
    game.render();
    let snack = game.lot().world().objects[&263].guid;
    assert_eq!(game.queue().icons[0].picture, Picture::Object(snack));
    assert_ne!(snack, fridge);
    thumbnails.check(&game, snack);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

#[test]
fn a_type_without_graphics_or_interactions_has_no_catalog_item() {
    let Some(install) = install() else {
        return;
    };
    let own = Thumbnails::new(&install);
    let mut thumbnails = sims_ui::thumbnail::Thumbnails::default();
    // ReserveTile: no graphics, and no interaction table (0x4575a1).
    let reserve = 0x3929_AADC;
    thumbnails.read(&own.index, &own.catalog, reserve).unwrap();
    assert!(own.catalog.object(reserve).is_some());
    assert_eq!(thumbnails.item(reserve), None);
    // The fridge has graphics and its thumbnail.
    let fridge = 0x675C_18AF;
    thumbnails.read(&own.index, &own.catalog, fridge).unwrap();
    let item = thumbnails.item(fridge).expect("the fridge's item");
    assert_eq!(item.thumbnail.as_ref(), Some(&own.thumbnail(fridge)));
}

/// Object types' own thumbnails, read from the install apart from the
/// game's reading.
struct Thumbnails {
    index: sims_content::Index,
    catalog: sims_content::Catalog,
}

impl Thumbnails {
    fn new(install: &std::path::Path) -> Self {
        let install = sims_content::Install::detect(install).unwrap();
        let index = sims_content::Index::build(&install).unwrap();
        let catalog = sims_content::Catalog::build(&index).unwrap();
        Self { index, catalog }
    }

    /// The `BMP_` of `guid`'s catalog strings ID, for a single-tile type.
    fn thumbnail(&self, guid: u32) -> sims_formats::bitmap::Image {
        use sims_formats::behavior::ObjectDefinition;
        use sims_formats::iff::Iff;
        let object = self.catalog.object(guid).expect("a known type");
        let iff = Iff::parse(self.index.resources[object.resource].read().unwrap()).unwrap();
        let definition =
            ObjectDefinition::parse(iff.data(iff.get(b"OBJD", object.chunk).unwrap())).unwrap();
        assert_eq!(definition.master_id, 0);
        let chunk = iff.get(b"BMP_", definition.catalog).expect("a thumbnail");
        let image = sims_formats::bitmap::bmp(iff.data(chunk)).unwrap();
        assert_eq!([image.width, image.height], [74, 37]);
        image
    }

    /// The first icon shows `guid`'s thumbnail's left cell, 4 pixels in.
    fn check(&self, game: &Game, guid: u32) {
        let thumbnail = self.thumbnail(guid);
        let icon = &game.queue().icons[0];
        let canvas = game.canvas();
        for [dx, dy] in [[12, 12], [22, 22], [30, 18], [18, 33], [33, 33], [8, 25]] {
            let x = usize::try_from(icon.rect.x + dx).unwrap();
            let y = usize::try_from(icon.rect.y + dy).unwrap();
            let [r, g, b, _] = thumbnail
                .pixel(
                    u32::try_from(dx - 4).unwrap(),
                    u32::try_from(dy - 4).unwrap(),
                )
                .unwrap();
            assert_eq!(
                canvas.pixel_rgb(x, y),
                [r, g, b],
                "type 0x{guid:08X} at ({dx}, {dy})"
            );
        }
    }
}

/// Play mode, through the window: the player orders a snack from the
/// fridge's pie and then the plant's Water from its pie. The water waits
/// behind the snack, its icon second. A press on the queued water's icon
/// takes it off; a press on the snack's icon while Mortimer eats it
/// cancels it, he puts the snack down (Drop, 0x454430) and goes to water
/// the plant. No error is caught on the way.
#[test]
fn a_second_order_waits_behind_the_first_and_a_press_cancels_either() {
    let Some(install) = install() else {
        return;
    };
    let open = || {
        let mut game = Game::open(&Options {
            play: true,
            ..options(install.clone())
        })
        .expect("the Goth house opens");
        assert_eq!(game.run(50), 50);
        game.resize([800, 600]);
        game.render();
        game
    };
    let (fridge, plant) = (118, 162);
    let mut game = open();
    let sim = game.lot().world().selected().expect("a Sim is selected");
    order(&mut game, fridge, "Have A Snack");
    order(&mut game, plant, "Water");
    let mortimer = |game: &Game| game.lot().world().objects[&sim].person.clone().unwrap();
    let orders: Vec<(i32, i16)> = mortimer(&game)
        .queue
        .iter()
        .map(|a| (a.uid, a.target))
        .collect();
    assert_eq!(orders, [(1, fridge as i16), (2, plant as i16)]);
    let guid = |game: &Game, id: u16| game.lot().world().objects[&id].guid;
    let icons = |game: &Game| -> Vec<(i32, Picture, i32)> {
        game.queue()
            .icons
            .iter()
            .map(|i| (i.uid, i.picture, i.rect.x))
            .collect()
    };
    assert_eq!(
        icons(&game),
        [
            (1, Picture::Object(guid(&game, fridge)), 32),
            (2, Picture::Object(guid(&game, plant)), 82)
        ]
    );

    // The queued water, taken off: the snack goes on to its end at step
    // 1136, and nothing follows it.
    let mut taken_off = open();
    order(&mut taken_off, fridge, "Have A Snack");
    order(&mut taken_off, plant, "Water");
    taken_off.take_sounds();
    taken_off.press([82 + 22, 32 + 22]);
    assert_eq!(taken_off.take_sounds(), [delete()]);
    assert_eq!(mortimer(&taken_off).queue.len(), 1);
    assert_eq!(taken_off.run(1085), 1085);
    assert_ne!(mortimer(&taken_off).active.uid, 0);
    assert_eq!(taken_off.run(1), 1);
    assert_eq!(mortimer(&taken_off).active.uid, 0);
    assert!(mortimer(&taken_off).queue.is_empty());
    assert_eq!(taken_off.caught(), 0, "{:?}", taken_off.errors());

    // Step 899: he eats the snack (object 263), his sixth action, as the
    // water took the second number; the water waits.
    assert_eq!(game.run(849), 849);
    game.render();
    let snack = 263;
    let eating = mortimer(&game).active.uid;
    assert_eq!(eating, 6);
    assert_eq!(
        icons(&game),
        [
            (6, Picture::Object(guid(&game, snack)), 32),
            (2, Picture::Object(guid(&game, plant)), 82)
        ]
    );
    assert!(game.queue().icons[0].yellow);
    game.take_sounds();
    game.press([32 + 22, 32 + 22]);
    assert_eq!(game.take_sounds(), [delete()]);
    assert_ne!(mortimer(&game).active.flags & 0x100, 0);
    // With the water queued, the cancel queues nothing of its own
    // (0x45d7c0).
    assert_eq!(mortimer(&game).queue.len(), 1);
    // He puts the snack down in front of him at step 1009, and at step
    // 1028 the water starts.
    assert_eq!(game.run(128), 128);
    assert_eq!(mortimer(&game).active.uid, eating);
    assert_eq!(game.lot().world().objects[&snack].position, [280, 456, 1]);
    assert_eq!(game.run(1), 1);
    let watering = mortimer(&game).active;
    assert_eq!((watering.uid, watering.target), (2, plant as i16));
    game.render();
    assert_eq!(icons(&game)[0].0, 2);
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

fn delete() -> SoundEvent {
    SoundEvent::Play {
        object: -4,
        name: "UI_queue_delete".into(),
    }
}

struct Shown {
    clock: String,
    money: String,
    hunger: f32,
}

fn panel(game: &Game, person: u16) -> Shown {
    let world = game.lot().world();
    let texts: Vec<&str> = game
        .panel()
        .iter()
        .filter_map(|i| match &i.kind {
            Kind::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let snapshot = Snapshot::read(world, &[]);
    let (clock, money) = (snapshot.clock(), snapshot.money());
    assert!(texts.contains(&clock.as_str()), "{texts:?}");
    assert!(texts.contains(&money.as_str()), "{texts:?}");
    let hunger = world.objects[&person].person.as_ref().unwrap().motives[7];
    // Hunger is the needs panel's first meter.
    let meters: Vec<f32> = game
        .panel()
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Meter(value) => Some(value),
            _ => None,
        })
        .collect();
    assert_eq!(meters.first(), Some(&hunger), "{meters:?}");
    Shown {
        clock,
        money,
        hunger,
    }
}

/// Play mode, as the window runs with `--play`: the snack ordered through
/// the game's input layer is the scripted snack order (sims-vm's
/// `the_snack_order_pays_for_the_snack`, `Lot::queue_interaction` after 50
/// steps). The pointer moves onto the fridge, which lists its pie; a
/// press opens it, and a press on Have A Snack queues the action the
/// listing offered (`Lot::pick`). The action queued is the scripted one.
/// The lots differ until step 205: the listing's check trees and the
/// entry's check when it is chosen ran as him, and left his last result
/// and words in his frame storage, which the snack's frames start with
/// from step 150. From then on they are the same lot, step for step,
/// through the snack's end at step 1136, and play mode catches no error
/// on the way.
#[test]
fn the_snack_ordered_in_the_window_is_the_scripted_order() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&Options {
        play: true,
        ..options(install.clone())
    })
    .expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let sim = game.lot().world().selected().expect("a Sim is selected");
    let fridge = 118;
    // Where the frame shows the fridge, found without moving the pointer,
    // whose every new object lists a menu that changes the lot.
    let at = (0..600)
        .step_by(4)
        .flat_map(|y| (0..800).step_by(4).map(move |x| [x, y]))
        .find(|&p| !game.over_panel(p) && game.under(p) == Some(fridge))
        .expect("the fridge is on screen");
    game.hover(at);
    assert_eq!(game.listed(), Some((sim, fridge)));
    game.press(at);
    game.release(at);
    game.render();
    let snack = {
        let menu = game.menu().expect("the fridge's pie opens");
        // The entry is one the fridge's check trees listed, not the
        // fallback's, so choosing it goes through `Lot::pick`.
        let entry = menu
            .entries
            .iter()
            .find(|e| e.label == "Have A Snack")
            .expect("Have A Snack listed");
        assert!(entry.action.is_some(), "{entry:?}");
        let (_, r) = menu
            .labels()
            .into_iter()
            .find(|(text, _)| *text == "Have A Snack")
            .expect("Have A Snack on the pie");
        [r.x + r.width / 2, r.y + r.height / 2]
    };
    game.press(snack);
    game.release(snack);
    assert!(game.menu().is_none());

    let mut scripted = Lot::load(&install, &goth_house(&install), &[3], Frames::default()).unwrap();
    for _ in 0..50 {
        assert!(scripted.step_play().unwrap().errors.is_empty());
    }
    let uid = scripted.queue_interaction(sim, fridge, 1).unwrap();
    assert_eq!(uid, Some(1));
    let queue = |lot: &Lot| {
        format!(
            "{:?}",
            lot.world().objects[&sim].person.as_ref().unwrap().queue
        )
    };
    assert_eq!(queue(game.lot()), queue(&scripted));
    // The listing and the entry's check ran the check trees on the
    // window's lot, which left Mortimer's last result and frame storage
    // changed until step 205.
    assert_ne!(game.lot().world().hash(), scripted.world().hash());
    let doing = |lot: &Lot| {
        lot.world().objects[&sim]
            .person
            .as_ref()
            .unwrap()
            .active
            .uid
    };
    for step in 51..=1136 {
        assert_eq!(game.run(1), 1, "step {step}");
        let update = scripted.step_play().unwrap();
        assert!(update.errors.is_empty(), "step {step}: {:?}", update.errors);
        let same = game.lot().world().hash() == scripted.world().hash();
        assert_eq!(same, step >= 205, "step {step}");
        match step {
            150 => assert_eq!(doing(game.lot()), 1),
            // He pays for the snack, whose action is his fifth.
            820 => {
                assert_eq!(game.lot().world().budget.funds, 2537);
                assert_eq!(doing(game.lot()), 5);
            }
            1135 => assert_eq!(doing(game.lot()), 5),
            1136 => assert_ne!(doing(game.lot()), 5),
            _ => {}
        }
    }
    assert_eq!(game.caught(), 0, "{:?}", game.errors());
}

/// Strict mode, through the window: a press on another Goth's portrait
/// selects her (0x4cf9c4, 0x445449), refreshing Mortimer's animator as he
/// is deselected (0x58da12 with 0), and plays `UI_click` twice (the
/// button's 0x5e44a8, the select's 0x4cfa51). A second press
/// on her portrait centres the view on her (0x434ced). An order from the
/// fridge's pie then goes to her, not to him, and she takes it.
#[test]
fn a_press_on_a_portrait_selects_that_goth_who_then_takes_the_order() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(50), 50);
    game.resize([800, 600]);
    game.render();
    let mortimer = game.lot().world().selected().expect("a Sim is selected");
    let portrait = |game: &Game, sim: u16| {
        let r = game
            .panel()
            .iter()
            .find(|item| item.command == Some(sims_ui::command::Command::Select { sim }))
            .unwrap_or_else(|| panic!("person {sim}'s portrait"))
            .rect;
        [r.x + r.width / 2, r.y + r.height / 2]
    };
    let other = game
        .panel()
        .iter()
        .find_map(|item| match item.command {
            Some(sims_ui::command::Command::Select { sim }) if sim != mortimer => Some(sim),
            _ => None,
        })
        .expect("another Goth's portrait");
    let click = SoundEvent::Play {
        object: -4,
        name: "UI_click".into(),
    };
    game.take_sounds();
    let camera = game.view.camera;
    game.press(portrait(&game, other));
    let world = game.lot().world();
    assert_eq!(world.selected(), Some(other));
    assert_eq!(world.globals[3], other as i16);
    assert!(!world.objects[&mortimer].selected);
    // His animator's clock was read again at the tick count.
    let animator = &world.animators[&mortimer];
    assert_eq!(animator.clock, animator.clock_at(world.ticks as i32));
    assert_eq!(game.take_sounds().last(), Some(&click));
    assert_eq!(
        game.view.camera, camera,
        "a first press does not move the view"
    );
    // The panel and the queue follow her.
    game.render();
    assert_eq!(game.queue().person, Some(other));
    // A second press centres the view on her, a little above her feet,
    // and changes nothing on the lot.
    let hash = game.lot().world().hash();
    game.press(portrait(&game, other));
    assert_eq!(game.lot().world().hash(), hash);
    // The portrait clicks as a button (`0x5e44a8`), then as a select
    // (`0x4cfa51`).
    assert_eq!(game.take_sounds(), [click.clone(), click]);
    let camera = game.view.camera;
    let position = game.lot().world().objects[&other].position;
    let lot_shape = sims_render::Lot::from_world(game.lot().world()).expect("lot shape");
    assert_eq!(position[2], camera.level);
    let at = sims_game::sound::object_point_on_lot(&camera, &lot_shape, position);
    let rise = [19, 39, 78][camera.zoom.level() as usize - 1];
    // The house view sits above the 100-pixel live-mode strip (0x49ae5e,
    // middle [400, 250]), and 0x4a81cc aligns origin.x via `(x + 1) & !3`.
    assert!(
        (at[0] - 400).abs() <= 2 && at[1] - rise == 250,
        "centred at {at:?} (rise {rise})"
    );
    // An order from the fridge's pie goes to her.
    let fridge = 118;
    let before = game.lot().world().objects[&mortimer]
        .person
        .as_ref()
        .unwrap()
        .queue
        .len();
    order(&mut game, fridge, "Have A Snack");
    let queued = |game: &Game, sim: u16| {
        let me = game.lot().world().objects[&sim].person.as_ref().unwrap();
        std::iter::once(&me.active)
            .chain(&me.queue)
            .any(|action| action.target == fridge as i16 && action.caller == sim as i16)
    };
    assert!(queued(&game, other));
    assert_eq!(
        game.lot().world().objects[&mortimer]
            .person
            .as_ref()
            .unwrap()
            .queue
            .len(),
        before
    );
    // She takes it: it becomes her running action, in strict mode.
    let mut taken = None;
    for step in 0..400 {
        assert_eq!(game.run(1), 1, "{:?}", game.stopped());
        let me = game.lot().world().objects[&other].person.as_ref().unwrap();
        if me.active.target == fridge as i16 {
            taken = Some(step);
            break;
        }
    }
    assert!(taken.is_some(), "she never took the order");
    // At tick 455 Mortimer (object 21), now left to himself, routes to
    // a door one of his routes goes through, and the route fails
    // (0x45b176). The salesman (object 259) leaves at tick 510 while his
    // animator still plays a walk; the reset removes that layer at once
    // (0x586b63). The lot runs on past it (checked here to tick 540; it
    // was run to 3540 without a stop). Not compared with a recording.
    while game.lot().ticks() < 509 {
        assert_eq!(game.run(1), 1, "{:?}", game.stopped());
    }
    assert_eq!(mortimer, 21);
    assert!(game.lot().world().animators[&259].foreground.is_some());
    assert_eq!(game.run(1), 1, "{:?}", game.stopped());
    assert!(!game.lot().world().objects.contains_key(&259));
    assert_eq!(game.run(30), 30, "{:?}", game.stopped());
    assert_eq!(game.lot().ticks(), 540);
}

#[test]
fn the_pie_shows_the_selected_goths_head() {
    let Some(install) = install() else {
        return;
    };
    let mut game = Game::open(&options(install)).expect("the Goth house opens");
    assert_eq!(game.run(100), 100);
    game.resize([800, 600]);
    game.render();
    let selected = game.lot().world().selected().expect("a Sim is selected");
    let points: Vec<[i32; 2]> = (0..600)
        .step_by(6)
        .flat_map(|y| (0..800).step_by(6).map(move |x| [x, y]))
        .filter(|&p| !game.over_panel(p))
        .collect();
    for point in points {
        game.leave();
        game.hover(point);
        game.press(point);
        if game.menu().is_some() {
            break;
        }
    }
    game.render();
    let menu = game.menu().expect("the menu stays open");
    assert_eq!(menu.person, selected);
    let head_idle = menu.head.as_ref().expect("the head is drawn").clone();
    assert!(
        head_idle.width > 0
            && head_idle.height > 0
            && head_idle.width <= 800
            && head_idle.height <= 500,
        "head bounds {}x{}",
        head_idle.width,
        head_idle.height
    );
    // Native pie head size (~1,750–2,000 opaque pixels in the house viewport),
    // clear around the bounding-box corners.
    let opaque = head_idle.rgba.chunks(4).filter(|p| p[3] == 255).count();
    assert!((1000..=4000).contains(&opaque), "opaque={opaque}");
    assert_eq!(head_idle.rgba[3], 0);
    // Moving the pointer onto a pie label turns and brightens the head.
    let labels = menu.labels();
    let first = labels[0].1;
    let on_label = [first.x + first.width / 2, first.y + first.height / 2];
    assert!(game.hover(on_label));
    game.render();
    let head_lit = game
        .menu()
        .expect("menu still open")
        .head
        .as_ref()
        .expect("head re-rendered")
        .clone();
    assert_ne!(head_lit.rgba, head_idle.rgba);
    assert!(game.problems().is_empty(), "{:?}", game.problems());
}
