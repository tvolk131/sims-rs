//! Load step 13 and what it needs: the visit of an object, taking an
//! object off its tile and putting it back, the frame storage, and the
//! primitives the visits reach.

use crate::factory::{WIDGET, widgets};
use crate::rooms::build;
use crate::support::*;
use sims_content::People;
use sims_formats::execution::ObjectFunction;
use sims_formats::saved_objects::Multipart;
use sims_sim::animator::LOADED;
use sims_vm::{Asked, INDICATORS, Interpreter, Status};
use std::cell::RefCell;

const BUDGET: usize = 1000;
/// Trees of the widget's file.
const LOAD: u16 = 4200;
const PLACED: u16 = 4201;
const LEAVING: u16 = 4202;
const RESET: u16 = 4203;

/// Makes `tree` the function at `place` of the one type in `file`.
pub fn function(fx: &mut Fixture, file: usize, place: usize, tree: u16) {
    let callbacks = fx
        .program
        .libraries
        .get_mut(&file)
        .unwrap()
        .callbacks
        .get_mut(&128)
        .unwrap();
    if callbacks.len() <= place {
        callbacks.resize(
            place + 1,
            ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
    }
    callbacks[place].action = tree;
}

/// A lot with rooms, the widget type, and the two indicator types the
/// lot creates when something first comes onto it. The lamp stays as a
/// notebook, outside the registration list: the widget's Load tree sets
/// the lamp's attribute 0 to 2, its function 10 tree copies its room to
/// the lamp's attribute 1, and its function 9 tree copies its room to the
/// lamp's attribute 2.
pub fn lot() -> (Fixture, usize) {
    let (mut fx, file) = widgets();
    build(&mut fx);
    for grid in [3, 103] {
        fx.world.arrays.insert(grid, crate::rooms::array(2, 0));
    }
    for guid in INDICATORS {
        let indicator = fx.add_type(guid, 4, 0, 4097);
        fx.add(
            indicator,
            4097,
            tree(vec![ins(256, 0, ERROR, [20, 0, 0, 0, 0, 0, 0, 0])]),
        );
    }
    fx.add(file, LOAD, note(0, scope::LITERAL, 2));
    fx.add(file, LEAVING, note(1, scope::MY_DATA, 29));
    fx.add(file, PLACED, note(2, scope::MY_DATA, 29));
    function(&mut fx, file, 2, LOAD);
    function(&mut fx, file, 9, PLACED);
    function(&mut fx, file, 10, LEAVING);
    // The visits here are the widgets'.
    fx.world.order.clear();
    fx.world.people.clear();
    fx.world.objects.remove(&SIM);
    fx.lamp_mut().attributes = vec![0; 8];
    (fx, file)
}

/// A tree that writes a value into one of the lamp's attributes.
fn note(attribute: i16, from_scope: u8, from: i16) -> sims_formats::behavior::Behavior {
    tree(vec![
        assign(scope::STACK_OBJECT, 0, scope::LITERAL, LAMP as i16, 1),
        assign(
            scope::STACK_ATTRIBUTES,
            attribute,
            from_scope,
            from,
            RETURN_TRUE,
        ),
    ])
}

/// What the widget's trees wrote down: Load, leaving, placed, Reset.
fn notes(fx: &Fixture) -> [i16; 4] {
    let noted = &fx.lamp().attributes;
    [noted[0], noted[1], noted[2], noted[3]]
}

/// The ID of the person some tests add.
pub(crate) const PERSON: u16 = 50;

/// Creates a widget and stands it on a tile of level 1, in front of
/// whatever stands there.
pub fn stand(fx: &mut Fixture, tile: [i32; 2]) -> u16 {
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    let cell = ((tile[0] * 64 + tile[1]) * 2) as usize;
    let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
    let behind = u16::from_le_bytes([grid[cell], grid[cell + 1]]);
    grid[cell..cell + 2].copy_from_slice(&id.to_le_bytes());
    let position = [tile[0] * 16 + 8, tile[1] * 16 + 8, 1];
    let room = fx.world.room_at(position).unwrap();
    let widget = fx.world.objects.get_mut(&id).unwrap();
    widget.position = position;
    widget.data[29] = room;
    widget.slots[0].object = behind as i16;
    if behind != 0 {
        let other = fx.world.objects.get_mut(&behind).unwrap();
        (other.data[14], other.data[26]) = (0, id as i16);
    }
    id
}

fn grid(fx: &Fixture, tile: [usize; 2]) -> u16 {
    let cell = (tile[0] * 64 + tile[1]) * 2;
    let grid = &fx.world.arrays[&3].data;
    u16::from_le_bytes([grid[cell], grid[cell + 1]])
}

fn visit(fx: &mut Fixture, id: u16) -> Vec<(u16, usize)> {
    let asked = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    interpreter
        .visit(&mut fx.world, id, &People::default())
        .unwrap();
    asked
        .into_inner()
        .into_iter()
        .map(|Asked { object, function }| (object, function))
        .collect()
}

#[test]
fn an_object_whose_type_did_not_change_runs_only_its_load_function() {
    let (mut fx, _) = lot();
    let id = stand(&mut fx, [2, 2]);
    let before = fx.world.objects[&id].clone();
    fx.world.objects.get_mut(&id).unwrap().data[60] = 1;
    assert_eq!(visit(&mut fx, id), [(id, 2)]);
    let widget = &fx.world.objects[&id];
    assert_eq!(notes(&fx), [2, 0, 0, 0]);
    // Its thread, attributes and place are as they were.
    assert_eq!(widget.stack.len(), before.stack.len());
    assert_eq!(widget.attributes, before.attributes);
    assert_eq!(widget.position, before.position);
    assert_eq!(widget.countdown(), before.countdown());
    assert_eq!(grid(&fx, [2, 2]), id);
    // The footprint is worked out again: 16 wide around the position.
    assert_eq!(widget.footprint, [32, 32, 48, 48]);
    // Data word 60 shows in the scheduler flags.
    assert_eq!(widget.flags() & 2, 2);
    assert_eq!(fx.world.indicators, [0, 0]);
}

#[test]
fn an_object_on_level_0_goes_to_level_1() {
    let (mut fx, _) = lot();
    let id = stand(&mut fx, [2, 2]);
    fx.world.objects.get_mut(&id).unwrap().position[2] = 0;
    visit(&mut fx, id);
    assert_eq!(fx.world.objects[&id].position, [40, 40, 1]);
}

#[test]
fn a_changed_object_with_no_reset_tree_is_rebuilt_where_it_stands() {
    let (mut fx, _) = lot();
    let id = stand(&mut fx, [2, 2]);
    fx.world.changed_types.insert(WIDGET);
    let widget = fx.world.objects.get_mut(&id).unwrap();
    widget.attributes[5] = 99;
    widget.data[8] = 0x100;
    let room = widget.data[29];
    assert_eq!(room, 1);
    // Load, leaving, Init inside the rebuild, placed, and Init again.
    // Coming back onto the lot from outside makes the lot's two
    // indicators, whose Init is asked too.
    assert_eq!(
        visit(&mut fx, id),
        [
            (id, 2),
            (id, 10),
            (id, 0),
            (id, 9),
            (id + 1, 0),
            (id + 2, 0),
            (id, 0)
        ]
    );
    // It left from its room and was asked function 9 back in it.
    assert_eq!(notes(&fx), [2, room, room, 0]);
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.position, [40, 40, 1]);
    assert_eq!(grid(&fx, [2, 2]), id);
    assert_eq!(
        (
            widget.data[2],
            widget.data[3],
            widget.data[14],
            widget.data[26]
        ),
        (0, -1, -1, 0)
    );
    assert_eq!(widget.data[29], room);
    // Its storage was reset: the attributes are Init's, flag 0x100 is
    // gone, and the thread sleeps in a new Main.
    assert_eq!(widget.attributes[5], 0);
    assert_eq!(widget.attributes[0], 7);
    assert_eq!(widget.data[8] & 0x100, 0);
    assert_eq!(widget.stack.len(), 2);
    // The reset ends by dropping the scheduler's countdown.
    assert_eq!(widget.countdown(), Some(-1));
    // The indicators go to the head of the registration list.
    assert_eq!(fx.world.indicators, [id + 1, id + 2]);
    assert_eq!(fx.world.order.len(), 3);
    assert_eq!(fx.world.order[2], id);
}

#[test]
fn an_object_that_is_off_the_lot_is_rebuilt_there() {
    let (mut fx, _) = lot();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    fx.world.changed_types.insert(WIDGET);
    // Function 10 is asked, function 9 is not, and no indicator is made.
    assert_eq!(visit(&mut fx, id), [(id, 2), (id, 10), (id, 0), (id, 0)]);
    assert_eq!(fx.world.objects[&id].position, [-16, -16, 1]);
    assert_eq!(fx.world.objects[&id].data[29], -5);
    assert_eq!(fx.world.indicators, [0, 0]);
}

#[test]
fn a_rebuilt_object_goes_back_in_front_of_the_others_on_its_tile() {
    let (mut fx, _) = lot();
    let behind = stand(&mut fx, [2, 3]);
    let front = stand(&mut fx, [2, 3]);
    fx.world.changed_types.insert(WIDGET);
    // The one behind is rebuilt: it leaves the tile, and comes back in
    // front.
    visit(&mut fx, behind);
    assert_eq!(grid(&fx, [2, 3]), behind);
    let (a, b) = (&fx.world.objects[&behind], &fx.world.objects[&front]);
    assert_eq!(a.slots[0].object, front as i16);
    assert_eq!((a.data[14], a.data[26]), (-1, 0));
    assert_eq!(b.slots[0].object, 0);
    assert_eq!((b.data[14], b.data[26]), (0, behind as i16));
    assert_eq!(a.position, b.position);
}

#[test]
fn a_changed_object_with_a_reset_tree_runs_it_and_stays() {
    let (mut fx, file) = lot();
    fx.add(file, RESET, note(3, scope::LITERAL, 6));
    function(&mut fx, file, 3, RESET);
    let id = stand(&mut fx, [2, 2]);
    fx.world.changed_types.insert(WIDGET);
    fx.world.objects.get_mut(&id).unwrap().attributes[5] = 99;
    assert_eq!(visit(&mut fx, id), [(id, 2), (id, 3), (id, 0)]);
    // Not taken off the lot, storage kept, Main restarted.
    assert_eq!(notes(&fx), [2, 0, 0, 6]);
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.attributes[5], 99);
    assert_eq!(widget.stack.len(), 1);
    assert_eq!(widget.countdown(), Some(-1));
    assert_eq!(grid(&fx, [2, 2]), id);
}

#[test]
fn a_multi_tile_object_is_rebuilt_as_a_group() {
    let (mut fx, file) = lot();
    let lead = stand(&mut fx, [2, 2]);
    let tile = stand(&mut fx, [3, 2]);
    // The definition is in a group (word 10), and is the group's master
    // (word 11 -1, 0x43adf7): the door test on taking a tile off reads
    // the master (0x45728d).
    fx.words(file)[10] = 5;
    fx.words(file)[11] = -1;
    for (id, parent, place) in [(lead, 0, 0), (tile, lead as i16, 1)] {
        fx.world.objects.get_mut(&id).unwrap().multipart = Some(Box::new(Multipart {
            offset: [place, 0, 0],
            group: [place, 0, 0],
            parent,
        }));
    }
    fx.world.next_parts.insert(lead, tile);
    fx.world.changed_types.insert(WIDGET);
    // Visiting one tile rebuilds both: every tile is asked function 10,
    // then each runs Init, then every tile is asked function 9. The
    // first tile to stand on the lot again makes the indicators.
    assert_eq!(
        visit(&mut fx, tile),
        [
            (tile, 2),
            (lead, 10),
            (tile, 10),
            (lead, 0),
            (tile, 0),
            (tile + 1, 0),
            (tile + 2, 0),
            (lead, 9),
            (tile, 9),
            (tile, 0)
        ]
    );
    assert_eq!(fx.world.objects[&lead].position, [40, 40, 1]);
    assert_eq!(fx.world.objects[&tile].position, [56, 40, 1]);
    assert_eq!((grid(&fx, [2, 2]), grid(&fx, [3, 2])), (lead, tile));
    // A tile of a group does not run Init when its own storage resets,
    // only as part of the group, so both ran it once here, and the
    // visited one once more.
    assert_eq!(fx.world.objects[&lead].attributes[0], 7);
}

/// A person of [`resident`]'s type using a widget whose type changed, the
/// widget noting each reset (function 3) in the lamp's attribute 7, and
/// the widget's mark not to reset what depends on it set to `skip`.
fn using_a_changed_widget(skip: bool) -> (Fixture, People, u16) {
    using_a_widget(skip, true)
}

/// [`using_a_changed_widget`], the widget's type with a Reset tree or
/// without one.
fn using_a_widget(skip: bool, reset_tree: bool) -> (Fixture, People, u16) {
    let (mut fx, file) = lot();
    let people = resident(&mut fx);
    let widget = stand(&mut fx, [2, 2]);
    if reset_tree {
        fx.add(file, CANCELLED, note(7, scope::LITERAL, 8));
        function(&mut fx, file, 3, CANCELLED);
    }
    fx.world.changed_types.insert(WIDGET);
    fx.world
        .objects
        .get_mut(&widget)
        .unwrap()
        .removal_skips_resets = skip;
    let person = fx
        .world
        .objects
        .get_mut(&PERSON)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    person
        .object_uses
        .push(sims_formats::saved_objects::ObjectUse {
            target: widget as i16,
            stack_depth: 1,
            unknown: 0,
        });
    // The person told to let go resets with the program's people.
    fx.program.people = people.clone();
    (fx, people, widget)
}

#[test]
fn a_person_using_a_changed_object_resets_fully() {
    // 0x45e814: as the widget's visit resets it, the person told to let
    // go of the widget it uses resets as with no object named. Its use
    // ends and every person lets go of the widget again (this one
    // skipped, being in the middle of it), the widget resets, then the
    // person resets (its function 3). Then the widget's own reset and
    // Init follow.
    let (mut fx, people, widget) = using_a_changed_widget(false);
    let visited = visit_with(&mut fx, widget, &people);
    assert_eq!(
        visited,
        [
            (widget, 2),
            (widget, 3),
            (PERSON, 3),
            (widget, 3),
            (widget, 0)
        ]
    );
    assert_eq!(fx.lamp().attributes[7], 8);
    let sim = &fx.world.objects[&PERSON];
    let person = sim.person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
    assert_eq!((sim.stack.len(), sim.stack[0].tree), (1, RESIDENT_MAIN));
    // The reset reloaded the profile.
    assert_eq!(person.data[58], 27);
}

#[test]
fn a_person_reset_for_an_object_it_uses_keeps_its_other_queued_actions() {
    // With an object named, the full reset leaves the queue to the filter
    // (0x45eac7): the action on the widget goes, the one on the other
    // widget stays. With none, the reset cancels the whole queue
    // (0x45ecc2).
    let (mut fx, people, widget) = using_a_changed_widget(false);
    let other = stand(&mut fx, [4, 4]);
    let person = fx
        .world
        .objects
        .get_mut(&PERSON)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    let mut on_widget = person.last.clone();
    on_widget.target = widget as i16;
    let mut on_other = person.last.clone();
    on_other.target = other as i16;
    person.queue = vec![on_widget, on_other];
    visit_with(&mut fx, widget, &people);
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    let queued: Vec<_> = person.queue.iter().map(|a| a.target).collect();
    assert_eq!(queued, [other as i16]);
}

#[test]
fn a_used_object_reset_while_it_is_deleted_is_not_rebuilt() {
    // The widget, with no Reset tree, has its deletion mark (object flag
    // 0x40, 0x441039) before people let go of it, so the person's reset
    // that ends its use takes it off the lot instead of rebuilding it: it
    // runs no Init.
    let (mut fx, _, widget) = using_a_widget(false, false);
    let asked = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    interpreter.delete(&mut fx.world, widget).unwrap();
    let asked: Vec<_> = asked
        .into_inner()
        .into_iter()
        .map(|Asked { object, function }| (object, function))
        .collect();
    assert_eq!(asked, [(widget, 10), (PERSON, 3), (widget, 10)]);
    assert!(!fx.world.objects.contains_key(&widget));
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
}

#[test]
fn a_full_reset_that_fails_takes_back_the_sounds_it_noted() {
    // The widget resets as the person's use of it ends, which stops its
    // sounds; then the person's own reset fails for want of a profile.
    // The person's reset leaves the lot as it found it, and takes back
    // the sounds it noted.
    let (mut fx, people, widget) = using_a_changed_widget(false);
    fx.program.people = People::default();
    let before = fx.world.clone();
    let sink = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.sounds = Some(&sink);
    let fault = interpreter
        .visit(&mut fx.world, widget, &people)
        .unwrap_err();
    assert!(fault.to_string().contains("no profile"), "{fault}");
    assert_eq!(sink.take(), []);
    // The person still uses the widget, with the frames it had.
    let uses = |world: &sims_sim::World| {
        let sim = &world.objects[&PERSON];
        let person = sim.person.as_ref().unwrap();
        let uses: Vec<_> = person.object_uses.iter().map(|u| u.target).collect();
        (uses, sim.stack.len())
    };
    assert_eq!(uses(&fx.world), uses(&before));
}

#[test]
fn a_person_using_an_object_marked_not_to_reset_others_does_not_reset_it() {
    // The widget's flag 0x1000 decides it (0x45e7c8): its use ends, but
    // the person's reset neither tells anyone to let go of it nor resets
    // it.
    let (mut fx, people, widget) = using_a_changed_widget(true);
    let visited = visit_with(&mut fx, widget, &people);
    assert_eq!(
        visited,
        [(widget, 2), (PERSON, 3), (widget, 3), (widget, 0)]
    );
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
}

#[test]
fn a_person_whose_reset_ends_its_use_of_itself_skips_its_own_reset() {
    // The use of itself ends; the reset of the object it used is its own,
    // which it skips, being in the middle of it (0x45e7b2).
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    fx.world.changed_types.insert(RESIDENT);
    let person = fx
        .world
        .objects
        .get_mut(&PERSON)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    person
        .object_uses
        .push(sims_formats::saved_objects::ObjectUse {
            target: PERSON as i16,
            stack_depth: 1,
            unknown: 0,
        });
    let visited = visit_with(&mut fx, PERSON, &people);
    assert_eq!(visited, [(PERSON, 3), (PERSON, 0)]);
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
}

#[test]
fn a_person_using_a_changed_object_stops_its_visit() {
    let (mut fx, _) = lot();
    let id = stand(&mut fx, [2, 2]);
    fx.world.changed_types.insert(WIDGET);
    let sim = fx.add_sim(PERSON);
    sim.person.as_mut().unwrap().active.icon = id as i16;
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter
        .visit(&mut fx.world, id, &People::default())
        .unwrap_err();
    // The person resets fully as it lets go (0x45e814), and a person
    // whose data word 73 is set is not reset here.
    assert!(fault.to_string().contains("data word 73"), "{fault}");
}

/// The GUID of the person type some tests add, and its trees.
const RESIDENT: u32 = 0x7777;
const RESIDENT_INIT: u16 = 4300;
pub(crate) const RESIDENT_MAIN: u16 = 4301;
const RESIDENT_RESET: u16 = 4302;
const RESIDENT_LOAD: u16 = 4303;
const CANCELLED: u16 = 4204;

/// Adds a person type with Init, Main, Load and Reset trees, a person of
/// it standing on tile (3, 3), and what a visit needs of the neighborhood:
/// record 9 of revision 10, whose person data word n holds 1000 + n, and
/// the type's profile. Init writes 5 to the lamp's attribute 4, Reset
/// writes 6 to its attribute 5, and Load would write 7 to its attribute 6.
pub(crate) fn resident(fx: &mut Fixture) -> People {
    let file = fx.add_type(RESIDENT, 2, RESIDENT_INIT, RESIDENT_MAIN);
    fx.add(file, RESIDENT_INIT, note(4, scope::LITERAL, 5));
    fx.add(
        file,
        RESIDENT_MAIN,
        tree(vec![ins(256, 0, ERROR, [20, 0, 0, 0, 0, 0, 0, 0])]),
    );
    fx.add(file, RESIDENT_RESET, note(5, scope::LITERAL, 6));
    fx.add(file, RESIDENT_LOAD, note(6, scope::LITERAL, 7));
    function(fx, file, 2, RESIDENT_LOAD);
    function(fx, file, 3, RESIDENT_RESET);
    fx.world.types.insert(30, RESIDENT);
    let mut sim = object(PERSON, RESIDENT);
    let mut data = person();
    data.data[73] = 0;
    sim.person = Some(Box::new(data));
    sim.position = [56, 56, 1];
    sim.data[1] = 0;
    (sim.data[2], sim.data[3], sim.data[14], sim.data[26]) = (0, -1, -1, 0);
    sim.slots.iter_mut().for_each(|slot| slot.object = 0);
    sim.registry_word = Some(0xffff);
    fx.world.objects.insert(PERSON, sim);
    fx.world.order.push(PERSON);
    fx.world.people.push(PERSON);
    fx.thread(PERSON, RESIDENT_MAIN, &[0; 4]);
    let cell = (3 * 64 + 3) * 2;
    let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
    grid[cell..cell + 2].copy_from_slice(&PERSON.to_le_bytes());
    fx.world.neighbors.slots = vec![Some(sims_sim::neighbors::Neighbor {
        id: 9,
        guid: RESIDENT,
        revision: 10,
        data: (0..256).map(|n| 1000 + n).collect(),
        relationships: Vec::new(),
        friends: 0,
        stale: true,
    })];
    People {
        suits: Default::default(),
        suit_errors: Default::default(),
        profiles: [(
            RESIDENT,
            sims_content::Profile {
                gender: Some("Female".into()),
                age: Some(" 27 years".into()),
                skin: Some("DRK".into()),
                tones: ["unknown", "lgt", "med", "drk"].map(String::from).to_vec(),
                ..Default::default()
            },
        )]
        .into(),
        ..People::default()
    }
}

fn visit_with(fx: &mut Fixture, id: u16, people: &People) -> Vec<(u16, usize)> {
    let asked = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    interpreter.visit(&mut fx.world, id, people).unwrap();
    asked
        .into_inner()
        .into_iter()
        .map(|Asked { object, function }| (object, function))
        .collect()
}

#[test]
fn a_person_takes_its_lasting_fields_from_its_neighborhood_record() {
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    let before = fx.world.objects[&PERSON].clone();
    // Its type did not change: no function is asked, not even Load.
    assert_eq!(visit_with(&mut fx, PERSON, &people), []);
    let after = &fx.world.objects[&PERSON];
    let (old, new) = (
        &before.person.as_ref().unwrap().data,
        &after.person.as_ref().unwrap().data,
    );
    let kept = sims_vm::persistent_fields(10);
    assert_eq!(kept.len(), 48);
    for (word, (&new, &old)) in new.iter().zip(old).enumerate() {
        let expected = match word {
            31 => 9,
            word if kept.contains(&word) => 1000 + word as i16,
            _ => old,
        };
        assert_eq!(new, expected, "person data word {word}");
    }
    assert_eq!(after.stack.len(), before.stack.len());
    assert_eq!(after.stack[0].node, before.stack[0].node);
    assert_eq!(after.data[29], 1);
    // A person is 6 wide.
    assert_eq!(after.footprint, [53, 53, 59, 59]);
    // It notes the room it is in (0x45e43d). A person of kind above 1
    // (person word 65) does not tell the room.
    assert_eq!(fx.world.person_ticks[&PERSON].room, 1);
    assert!(!fx.world.rooms.rooms[&1].occupied);
}

#[test]
fn a_visiting_person_tells_its_indoor_room_it_is_occupied() {
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    let sim = fx.world.objects.get_mut(&PERSON).unwrap();
    sim.person.as_mut().unwrap().data[65] = 0;
    if let Some(record) = fx.world.neighbors.slots[0].as_mut() {
        record.data[65] = 0;
    }
    assert!(!fx.world.person_ticks.contains_key(&PERSON));
    visit_with(&mut fx, PERSON, &people);
    assert_eq!(fx.world.person_ticks[&PERSON].room, 1);
    let room = &fx.world.rooms.rooms[&1];
    assert!(!room.outdoors && room.occupied);
}

#[test]
fn a_record_keeps_more_fields_from_each_revision_on() {
    assert_eq!(sims_vm::persistent_fields(0), []);
    assert_eq!(sims_vm::persistent_fields(1).len(), 29);
    assert_eq!(sims_vm::persistent_fields(1)[..3], [2, 3, 4]);
    assert_eq!(sims_vm::persistent_fields(1)[26..], [58, 60, 61]);
    assert_eq!(sims_vm::persistent_fields(2)[29..], [56, 57, 63]);
    assert_eq!(sims_vm::persistent_fields(7)[37..], [54, 55, 75, 76]);
    assert_eq!(
        sims_vm::persistent_fields(99),
        sims_vm::persistent_fields(10)
    );
}

#[test]
fn a_changed_person_resets_in_its_own_way_and_then_runs_init() {
    let (mut fx, file) = lot();
    let people = resident(&mut fx);
    let widget = stand(&mut fx, [2, 2]);
    // The widget notes who cancelled an action queued on it.
    fx.add(file, CANCELLED, note(7, scope::STACK_OBJECT, 0));
    function(&mut fx, file, 4, CANCELLED);
    fx.world.changed_types.insert(RESIDENT);
    let sim = fx.world.objects.get_mut(&PERSON).unwrap();
    (sim.data[9], sim.data[34]) = (3, 4);
    let person = sim.person.as_mut().unwrap();
    let mut queued = person.last.clone();
    queued.target = widget as i16;
    let mut idle = person.last.clone();
    idle.target = 0;
    person.queue = vec![idle, queued];
    person
        .motive_deltas
        .push(sims_formats::saved_objects::MotiveDelta {
            motive: 5,
            delta: 1.0,
            stop_at: 50.0,
        });
    let motives = person.motives;
    // Reset, the cancelled action's target, then Init. Never Load.
    assert_eq!(
        visit_with(&mut fx, PERSON, &people),
        [(PERSON, 3), (widget, 4), (PERSON, 0)]
    );
    let noted = &fx.lamp().attributes;
    // The note tree leaves the lamp as its stack object, so function 4
    // wrote the lamp's own ID; what matters is that it ran.
    assert_eq!((noted[4], noted[5], noted[6]), (5, 6, 0));
    assert_ne!(noted[7], 0);
    let sim = &fx.world.objects[&PERSON];
    let person = sim.person.as_ref().unwrap();
    for word in [0, 22, 23, 30, 33, 40, 59, 71, 72, 73] {
        assert_eq!(person.data[word], 0, "person data word {word}");
    }
    // The profile: female, 27, the third tone.
    assert_eq!(
        (person.data[65], person.data[58], person.data[60]),
        (1, 27, 3)
    );
    assert_eq!((sim.data[9], sim.data[34]), (0, 0));
    assert!(person.queue.is_empty() && person.motive_deltas.is_empty());
    assert_eq!(person.motives, motives);
    // The thread restarted at Main, with no stack object.
    assert_eq!(sim.stack.len(), 1);
    let frame = &sim.stack[0];
    assert_eq!(
        (frame.tree, frame.node, frame.stack_object),
        (RESIDENT_MAIN, 0, 0)
    );
    assert_eq!(sim.position, [56, 56, 1]);
    assert_eq!(grid(&fx, [3, 3]), PERSON);
}

#[test]
fn a_changed_person_using_an_object_lets_it_go_and_the_object_resets() {
    // 0x45e814: the person's thread pops frames down to the use's frame
    // count less one, the last pop releasing the use; then the object it
    // used resets (its function 3 here), before the person's own reset.
    let (mut fx, file) = lot();
    let people = resident(&mut fx);
    let widget = stand(&mut fx, [2, 2]);
    fx.add(file, CANCELLED, note(7, scope::LITERAL, 8));
    function(&mut fx, file, 3, CANCELLED);
    fx.world.changed_types.insert(RESIDENT);
    let person = fx
        .world
        .objects
        .get_mut(&PERSON)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    person
        .object_uses
        .push(sims_formats::saved_objects::ObjectUse {
            target: widget as i16,
            stack_depth: 1,
            unknown: 0,
        });
    let visited = visit_with(&mut fx, PERSON, &people);
    assert_eq!(visited, [(widget, 3), (PERSON, 3), (PERSON, 0)]);
    assert_eq!(fx.lamp().attributes[7], 8);
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
}

#[test]
fn a_person_with_flag_0x1000_does_not_reset_the_object_it_used() {
    // 0x45e7c8 to 0x45e7db: with no object named, the person's own flag
    // 0x1000 (the removal queue's mark, set by Remove Object Instance's
    // flag bit 1) skips letting go of and resetting what it used. The use
    // is still released.
    let (mut fx, file) = lot();
    let people = resident(&mut fx);
    let widget = stand(&mut fx, [2, 2]);
    fx.add(file, CANCELLED, note(7, scope::LITERAL, 8));
    function(&mut fx, file, 3, CANCELLED);
    fx.world.changed_types.insert(RESIDENT);
    let sim = fx.world.objects.get_mut(&PERSON).unwrap();
    sim.removal_skips_resets = true;
    sim.person
        .as_mut()
        .unwrap()
        .object_uses
        .push(sims_formats::saved_objects::ObjectUse {
            target: widget as i16,
            stack_depth: 1,
            unknown: 0,
        });
    let visited = visit_with(&mut fx, PERSON, &people);
    assert_eq!(visited, [(PERSON, 3), (PERSON, 0)]);
    assert_ne!(fx.lamp().attributes[7], 8, "the widget did not reset");
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
}

#[test]
fn a_person_using_a_changed_object_resets_fully_as_it_lets_go() {
    // 0x45e791 with the object: the person uses it, so it resets fully
    // (0x45e814): the use is released, the object it used is let go of
    // and reset (its flag 0x1000 is clear), and the person's own reset
    // runs. The visit's Load comes first.
    let (mut fx, file) = lot();
    let people = resident(&mut fx);
    fx.program.people = people.clone();
    let widget = stand(&mut fx, [2, 2]);
    fx.add(file, CANCELLED, note(7, scope::LITERAL, 8));
    function(&mut fx, file, 3, CANCELLED);
    fx.world.changed_types.insert(WIDGET);
    let other = stand(&mut fx, [3, 3]);
    let person = fx
        .world
        .objects
        .get_mut(&PERSON)
        .unwrap()
        .person
        .as_mut()
        .unwrap();
    person
        .object_uses
        .push(sims_formats::saved_objects::ObjectUse {
            target: widget as i16,
            stack_depth: 1,
            unknown: 0,
        });
    // An action queued on another object is not the widget's: the full
    // reset leaves the queue to the filter (0x45eac7), which keeps it.
    // Only the reset with no object named empties the queue (0x45ecc2).
    let mut queued = person.last.clone();
    queued.target = other as i16;
    person.queue = vec![queued];
    let visited = visit_with(&mut fx, widget, &people);
    assert_eq!(&visited[..3], [(widget, 2), (widget, 3), (PERSON, 3)]);
    assert!(!visited.contains(&(other, 4)), "{visited:?}");
    let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
    assert!(person.object_uses.is_empty());
    assert_eq!(person.queue.len(), 1);
    assert_eq!(person.queue[0].target, other as i16);
    let frame = &fx.world.objects[&PERSON].stack[0];
    assert_eq!((frame.tree, frame.node), (RESIDENT_MAIN, 0));
}

#[test]
fn a_reset_ends_a_running_action_and_keeps_it_as_the_last() {
    // 0x45eab3: the running action becomes the empty action (0x45e6cd).
    // One with a target becomes the last action, its flag 0x20 the
    // person's last result (+0x20) as it is then: after the Reset tree
    // (0x45ea80), whose true result it holds whatever it was before.
    for last_result in [false, true] {
        let (mut fx, _) = lot();
        let people = resident(&mut fx);
        let widget = stand(&mut fx, [2, 2]);
        fx.world.changed_types.insert(RESIDENT);
        let sim = fx.world.objects.get_mut(&PERSON).unwrap();
        sim.last_result = last_result;
        let person = sim.person.as_mut().unwrap();
        person.active.target = widget as i16;
        person.active.icon = widget as i16;
        person.active.uid = 9;
        person.active.flags = 0;
        visit_with(&mut fx, PERSON, &people);
        let person = fx.world.objects[&PERSON].person.as_ref().unwrap();
        assert_eq!((person.active.target, person.active.icon), (0, 0));
        assert_eq!((person.last.target, person.last.uid), (widget as i16, 9));
        assert_ne!(person.last.flags & 0x20, 0, "{last_result}");
        assert_eq!(person.data[33], 0);
    }
}

#[test]
fn a_profile_string_that_is_missing_leaves_its_word() {
    let profile =
        |gender: Option<&str>, age: Option<&str>, skin: Option<&str>| sims_content::Profile {
            gender: gender.map(String::from),
            age: age.map(String::from),
            skin: skin.map(String::from),
            tones: ["lgt", "lgt", "med"].map(String::from).to_vec(),
            ..Default::default()
        };
    let reload = |profile: &sims_content::Profile| {
        let mut data: Vec<i16> = (0..256).collect();
        sims_vm::reload_profile(&mut data, profile).unwrap();
        (data[65], data[58], data[60], data[22], data[23])
    };
    assert_eq!(reload(&profile(None, None, None)), (65, 58, 60, 0, 0));
    // An unknown gender keeps the word; an unknown tone gives 0; an
    // empty age is 0.
    assert_eq!(
        reload(&profile(Some("robot"), Some(""), Some("blue"))),
        (65, 0, 0, 0, 0)
    );
    // The first tone name is never matched, so "lgt" is tone 1.
    assert_eq!(
        reload(&profile(Some("CATMALE"), Some("-3x"), Some("lgt"))),
        (4, -3, 1, 0, 0)
    );
    assert_eq!(reload(&profile(None, Some("+70000"), None)).1, 4464);
}

#[test]
fn a_body_strings_age_wraps_as_the_c_runtimes_atoi_does() {
    // 0x635f9e has no overflow check: the 32-bit total wraps, a `-`
    // negates it, and the 16-bit field keeps the low word.
    let reload = |age: &str| {
        let profile = sims_content::Profile {
            age: Some(age.into()),
            ..Default::default()
        };
        let mut data: Vec<i16> = (0..256).collect();
        sims_vm::reload_profile(&mut data, &profile).unwrap();
        data[58]
    };
    assert_eq!(reload("99999"), -31073);
    assert_eq!(reload("4294967297"), 1);
    assert_eq!(reload("-4294967296"), 0);
    assert_eq!(reload("\t -70000"), -4464);
    assert_eq!(reload("2147483648"), 0);
    assert_eq!(reload("-2147483649"), -1);
}

#[test]
fn a_persons_motive_curves_come_from_its_definition_or_its_age() {
    assert_eq!(sims_vm::curve_table(27, 0), (true, 501));
    assert_eq!(sims_vm::curve_table(18, 0), (true, 501));
    assert_eq!(sims_vm::curve_table(0, 0), (true, 501));
    assert_eq!(sims_vm::curve_table(9, 0), (true, 503));
    assert_eq!(sims_vm::curve_table(-1, 0), (true, 503));
    assert_eq!(sims_vm::curve_table(9, 4100), (false, 4100));
}

#[test]
fn a_person_the_reset_would_do_more_for_stops_its_visit() {
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    fx.world.changed_types.insert(RESIDENT);
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let lot_fails = |change: &dyn Fn(&mut sims_sim::World)| {
        let mut world = fx.world.clone();
        change(&mut world);
        interpreter
            .visit(&mut world, PERSON, &people)
            .unwrap_err()
            .to_string()
    };
    let fails = |change: &dyn Fn(&mut sims_sim::Object)| {
        lot_fails(&|w| change(w.objects.get_mut(&PERSON).unwrap()))
    };
    let person = |change: &dyn Fn(&mut sims_formats::saved_objects::Person)| {
        fails(&|object| change(object.person.as_mut().unwrap()))
    };
    let wide = person(&|p| p.data[73] = 1);
    assert!(wide.contains("whose data word 73 is set"), "{wide}");
    // Without a neighborhood record, or with one whose revision is below
    // 0, the visit fails before anything else.
    let nobody = lot_fails(&|world| world.neighbors.slots.clear());
    assert!(nobody.contains("has no neighborhood record"), "{nobody}");
    let bare = lot_fails(&|world| world.neighbors.slots[0].as_mut().unwrap().revision = -1);
    assert!(bare.contains("has revision -1"), "{bare}");
    // The lot was not touched by any of it.
    assert!(fx.world.objects[&PERSON].stack.len() == 1);
}

fn resident_for_placement_reset(fx: &mut Fixture) -> People {
    let people = resident(fx);
    fx.world.changed_types.insert(RESIDENT);
    let cell = (3 * 64 + 3) * 2;
    fx.world.arrays.get_mut(&3).unwrap().data[cell..cell + 2].fill(0);
    let mut animator = LOADED;
    animator.clock = 123;
    fx.world.animators.insert(PERSON, animator);
    people
}

#[test]
fn resetting_a_contained_person_refuses_the_pending_refresh() {
    let (mut fx, file) = lot();
    let people = resident_for_placement_reset(&mut fx);
    fx.words(file)[20] = 5;
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .containers
        .insert(5, 1);
    let seat = stand(&mut fx, [2, 2]);
    let position = fx.world.objects[&seat].position;
    fx.world.objects.get_mut(&seat).unwrap().slots[1].object = PERSON as i16;
    let sim = fx.world.objects.get_mut(&PERSON).unwrap();
    sim.position = position;
    (sim.data[2], sim.data[3], sim.data[14], sim.data[26]) = (seat as i16, 0, 1, seat as i16);
    let animator = fx.world.animators[&PERSON].clone();

    let asked = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    let fault = interpreter
        .visit(&mut fx.world, PERSON, &people)
        .unwrap_err();
    assert!(
        matches!(fault.trap.kind(), sims_vm::TrapKind::Unsupported(message)
        if message.contains("0x45e8dd") && message.contains("0x58da12"))
    );
    assert_eq!(fx.world.objects[&PERSON].position, position);
    assert_eq!(fx.world.objects[&seat].slots[1].object, PERSON as i16);
    assert_eq!(grid(&fx, [2, 2]), seat);
    assert_eq!(fx.world.animators[&PERSON], animator);
    assert!(asked.borrow().is_empty());
}

#[test]
fn resetting_an_off_lot_person_refuses_the_pending_refresh_except_for_deletion() {
    let (mut fx, _) = lot();
    let people = resident_for_placement_reset(&mut fx);
    fx.program.people = people.clone();
    let animator = fx.world.animators[&PERSON].clone();
    let asked = RefCell::new(Vec::new());
    let mut interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    interpreter.asked = Some(&asked);
    // Tile (5, 3) is also off this six-tile lot (0x432595).
    for position in [[88, 56, 1], [-16, -16, 1]] {
        fx.world.objects.get_mut(&PERSON).unwrap().position = position;
        let fault = interpreter
            .visit(&mut fx.world, PERSON, &people)
            .unwrap_err();
        assert!(
            matches!(fault.trap.kind(), sims_vm::TrapKind::Unsupported(message)
            if message.contains("0x45e977") && message.contains("0x58da12"))
        );
        assert_eq!(fx.world.objects[&PERSON].position, position);
        assert_eq!(grid(&fx, [3, 3]), 0);
        assert_eq!(fx.world.animators[&PERSON], animator);
        assert!(asked.borrow().is_empty());
    }

    // The deletion mark skips 0x45e977. The last Reset tree still runs.
    interpreter.delete(&mut fx.world, PERSON).unwrap();
    assert_eq!(
        *asked.borrow(),
        [Asked {
            object: PERSON,
            function: 3
        }]
    );
    assert_eq!(fx.lamp().attributes[5], 6);
    assert_eq!(grid(&fx, [3, 3]), 0);
    assert!(!fx.world.objects.contains_key(&PERSON));
    assert!(!fx.world.animators.contains_key(&PERSON));
}

/// Tiles 1 and 4 (the six-tile lot's size less 2) are on the lot, so the
/// reset does not take the off-lot branch (0x45e977) there.
#[test]
fn resetting_a_person_on_the_lots_inner_edge_is_not_an_off_lot_reset() {
    for position in [[72, 56, 1], [24, 24, 1], [56, 72, 1]] {
        let (mut fx, _) = lot();
        let people = resident_for_placement_reset(&mut fx);
        fx.program.people = people.clone();
        let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        fx.world.objects.get_mut(&PERSON).unwrap().position = position;
        if let Err(fault) = interpreter.visit(&mut fx.world, PERSON, &people) {
            assert!(
                !matches!(fault.trap.kind(), sims_vm::TrapKind::Unsupported(message) if message.contains("0x45e977")),
                "{position:?}: {:?}",
                fault.trap
            );
        }
    }
}

#[test]
fn the_step_visits_people_in_their_turn_and_stops_at_a_visit_it_cannot_make() {
    let (mut fx, _) = lot();
    let first = stand(&mut fx, [2, 2]);
    let people = resident(&mut fx);
    let last = stand(&mut fx, [2, 3]);
    fx.world.order.retain(|&id| id != last);
    fx.world.order.push(last);
    fx.world.changed_types.insert(WIDGET);
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    // With the person's record, all three are visited.
    let mut whole = fx.world.clone();
    let done = interpreter.visit_objects(&mut whole, &people);
    assert_eq!(done.stopped, None);
    assert_eq!(done.objects, [first, PERSON, last]);
    assert_eq!(done.reset, [first, last]);
    // Without it the step stops at the person, with the lot as the first
    // visit left it. The indicators that visit made are not visited:
    // they went to the head of the list.
    fx.world.neighbors.slots.clear();
    let mut expected = fx.world.clone();
    interpreter.visit(&mut expected, first, &people).unwrap();
    let done = interpreter.visit_objects(&mut fx.world, &people);
    assert_eq!((done.objects, done.reset), (vec![first], vec![first]));
    let fault = done.stopped.unwrap();
    assert_eq!(fault.object, PERSON);
    assert!(
        fault.to_string().contains("has no neighborhood record"),
        "{fault}"
    );
    assert_eq!(fx.world.encode(), expected.encode());
    assert_eq!(fx.world.order.len(), 5);
}

#[test]
fn the_indicators_are_made_once() {
    let (mut fx, _) = lot();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let made = interpreter.ensure_indicators(&mut fx.world).unwrap();
    assert_eq!(made, Some(fx.world.indicators));
    assert_ne!(fx.world.indicators[0], 0);
    let before = fx.world.encode();
    assert_eq!(interpreter.ensure_indicators(&mut fx.world), Ok(None));
    assert_eq!(fx.world.encode(), before);
}

#[test]
fn a_new_frames_locals_hold_what_an_earlier_frame_left() {
    let mut fx = Fixture::new();
    // The first tree leaves 55 in its local 1. The second, run the same
    // way, finds it there.
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![assign(
            scope::LOCALS,
            1,
            scope::LITERAL,
            55,
            RETURN_TRUE,
        )]),
    );
    fx.add(
        LAMP_FILE,
        4301,
        tree(vec![assign(
            scope::MY_ATTRIBUTES,
            0,
            scope::LOCALS,
            1,
            RETURN_TRUE,
        )]),
    );
    fx.lamp_mut().attributes = vec![0; 4];
    assert_eq!(fx.run_with(LAMP, 4301, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.lamp().attributes[0], 0);
    assert_eq!(fx.run_with(LAMP, 4300, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.run_with(LAMP, 4301, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.lamp().attributes[0], 55);
    // The storage holds the mark of a synchronous run, then the frame.
    let storage = &fx.world.frame_storage[&LAMP];
    assert_eq!(
        storage.words[..9],
        [-1, 0, 0, 0, 1, 0, 0, 0, 4301].map(Some)
    );
    assert_eq!(storage.words[8 + 8 + 4 + 1], Some(55));
    assert_eq!(storage.offsets, []);
}

#[test]
fn a_local_that_starts_on_a_pointer_cannot_be_read_until_it_is_written() {
    let mut fx = Fixture::new();
    // A tree with no words of its own calls another, whose header then
    // lies where the locals of a later, wider tree start.
    let narrow = |instructions| shaped(0x8002, 0, 0, 0, instructions);
    fx.add(
        LAMP_FILE,
        4300,
        narrow(vec![ins(4301, RETURN_TRUE, RETURN_TRUE, [0; 8])]),
    );
    fx.add(
        LAMP_FILE,
        4301,
        narrow(vec![ins(2, RETURN_TRUE, RETURN_TRUE, expr(7, 0, 2, 7, 0))]),
    );
    let read = |local| {
        shaped(
            0x8002,
            0,
            0,
            8,
            vec![assign(
                scope::MY_ATTRIBUTES,
                0,
                scope::LOCALS,
                local,
                RETURN_TRUE,
            )],
        )
    };
    fx.lamp_mut().attributes = vec![0; 4];
    assert_eq!(fx.run_with(LAMP, 4300, 0, &[], BUDGET), Ok(true));
    // Local 0 is the inner frame's tree ID; locals 6 and 7 are the two
    // halves of its code pointer.
    fx.add(LAMP_FILE, 4302, read(0));
    assert_eq!(fx.run_with(LAMP, 4302, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.lamp().attributes[0], 4301);
    fx.add(LAMP_FILE, 4302, read(6));
    let text = trap(fx.run_with(LAMP, 4302, 0, &[], BUDGET)).to_string();
    assert!(text.contains("half of a pointer"), "{text}");
    // Assigning to it first makes it an ordinary local.
    fx.lamp_mut().stack.clear();
    fx.world.frame_storage.remove(&LAMP);
    assert_eq!(fx.run_with(LAMP, 4300, 0, &[], BUDGET), Ok(true));
    let mut both = read(6);
    both.instructions
        .insert(0, assign(scope::LOCALS, 6, scope::LITERAL, 12, 1));
    fx.add(LAMP_FILE, 4302, both);
    assert_eq!(fx.run_with(LAMP, 4302, 0, &[], BUDGET), Ok(true));
    assert_eq!(fx.lamp().attributes[0], 12);
}

#[test]
fn notify_ends_the_stack_objects_sleep() {
    let (mut fx, _) = widgets();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    assert_eq!(fx.world.objects[&id].countdown(), Some(19));
    let object = fx.world.objects.get_mut(&id).unwrap();
    object.stack[1].tree |= 0x8000;
    let flagged = object.stack[1].tree;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(49, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, id as i16, &[], BUDGET), Ok(true));
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.countdown(), Some(0));
    assert_eq!(widget.stack[1].parameters, [0]);
    assert_eq!(widget.stack[1].tree, flagged);
    // Its next turn finishes the Sleep and starts the next one.
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(
        interpreter.turn(&mut fx.world, id, BUDGET),
        Ok(Status::Yielded)
    );
    assert_eq!(fx.world.objects[&id].countdown(), Some(19));
    // A missing stack object is the original's error 0x15.
    assert_eq!(code(fx.run_with(LAMP, 4096, 77, &[], BUDGET)), Some(0x15));
}

#[test]
fn an_object_notifies_itself_out_of_the_sleep_below_its_callback() {
    let (mut fx, file) = widgets();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    fx.add(
        file,
        4300,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::MY_DATA, 11, 1),
            ins(49, RETURN_TRUE, RETURN_FALSE, [0; 8]),
        ]),
    );
    assert_eq!(fx.run_with(id, 4300, 0, &[], BUDGET), Ok(true));
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.countdown(), Some(0));
    assert_eq!(widget.stack[1].parameters, [0]);
}

/// With two synchronous runs nested on one object, Notify looks below the
/// outermost one (0x474f4d stops at the first mark from the bottom): the
/// widget's own Sleep ends, not the frame the inner run was started from.
#[test]
fn notify_from_a_nested_callback_ends_the_sleep_below_the_outermost_one() {
    let (mut fx, file) = widgets();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    assert_eq!(fx.world.objects[&id].countdown(), Some(19));
    // The inner run: tree "Inner" notifies its stack object, the widget.
    fx.add(
        file,
        4301,
        tree(vec![ins(49, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    let library = fx.program.libraries.get_mut(&file).unwrap();
    library.names.insert(4301, "Inner".to_owned());
    library.tree_names = vec!["Inner".to_owned()];
    // The outer run: the widget makes itself the stack object and runs
    // "Inner" at once on its own thread (Run Tree By Name mode 0, string
    // table 303 of the running code's file, name 1), above its frames.
    fx.add(
        file,
        4300,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::MY_DATA, 11, 1),
            ins(28, RETURN_TRUE, RETURN_FALSE, [47, 1, 0, 0, 1, 0, 0, 0]),
        ]),
    );
    assert_eq!(fx.run_with(id, 4300, 0, &[], BUDGET), Ok(true));
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.countdown(), Some(0));
    assert_eq!(widget.stack[1].parameters, [0]);
}

/// A mark the original saved comes in as a frame of its own, tree 0xffff,
/// and 0x474f4d stops at it too (0x474f70..0x474f77): Notify looks at the
/// Sleep below it, not at the callback frame above.
#[test]
fn notify_stops_at_a_mark_imported_as_a_frame() {
    let (mut fx, file) = widgets();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let id = interpreter.create(&mut fx.world, WIDGET).unwrap();
    assert_eq!(fx.world.objects[&id].countdown(), Some(19));
    fx.add(
        file,
        4301,
        tree(vec![ins(2, RETURN_TRUE, RETURN_TRUE, expr(7, 0, 2, 7, 0))]),
    );
    let frame = |tree| sims_formats::saved_objects::Frame {
        stack_object: 0,
        tree,
        node: 0,
        parameters: Vec::new().into(),
        locals: Vec::new().into(),
        primitive_state: 0,
        code_owner_type: 1,
    };
    let widget = fx.world.objects.get_mut(&id).unwrap();
    widget.stack.push(frame(u16::MAX));
    widget.stack.push(frame(4301));
    fx.world.frame_storage.remove(&id);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(49, RETURN_TRUE, RETURN_FALSE, [0; 8])]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, id as i16, &[], BUDGET), Ok(true));
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.countdown(), Some(0));
    assert_eq!(widget.stack[1].parameters, [0]);
}

fn relationship(fx: &mut Fixture, opcode: u16, operands: [u8; 8]) -> Result<bool, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(opcode, RETURN_TRUE, RETURN_FALSE, operands)]),
    );
    fx.run_with(LAMP, 4096, 3, &[3, 0, 0, 0], BUDGET)
}

#[test]
fn relationship_reads_and_writes_rows_kept_on_the_object() {
    let (mut fx, _) = widgets();
    let interpreter = Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    assert_eq!(interpreter.create(&mut fx.world, WIDGET), Ok(3));
    fx.lamp_mut().temps = vec![0; 8].into();
    // Reading a number that is not there, with flag 1: the false branch,
    // and no row is made.
    assert_eq!(
        relationship(&mut fx, 26, [1, 0, 1, 0, 8, 0, 0, 0]),
        Ok(false)
    );
    assert!(fx.lamp().relationships.is_empty());
    // Writing column 1 from me to the stack object makes the row.
    assert_eq!(
        relationship(&mut fx, 26, [1, 0, 4, 0, 7, 0, 5, 0]),
        Ok(true)
    );
    let row = &fx.lamp().relationships[0];
    assert_eq!((row.target, row.values.as_slice()), (3, &[0, 5][..]));
    // Reading it back into temp 2.
    assert_eq!(
        relationship(&mut fx, 26, [1, 0, 0, 0, 8, 0, 2, 0]),
        Ok(true)
    );
    assert_eq!(fx.lamp().temps[2], 5);
    // The other direction is a row on the stack object.
    assert_eq!(
        relationship(&mut fx, 26, [0, 1, 4, 0, 7, 0, 9, 0]),
        Ok(true)
    );
    let row = &fx.world.objects[&3].relationships[0];
    assert_eq!((row.target, row.values.as_slice()), (1, &[9][..]));
    // The old form: write (byte 0) column 0 (byte 1) from parameter 1
    // (byte 2), from the stack object to the object parameter 0 names.
    fx.world.objects.get_mut(&3).unwrap().relationships.clear();
    assert_eq!(
        relationship(&mut fx, 24, [1, 0, 1, 2, 0, 0, 0, 0]),
        Ok(true)
    );
    let row = &fx.world.objects[&3].relationships[0];
    assert_eq!((row.target, row.values.as_slice()), (3, &[0][..]));
    // Between neighbors' records (flags byte 2), the caller must be a
    // person: the lamp is not, which is native error 0x1c.
    assert_eq!(
        code(relationship(&mut fx, 26, [0, 0, 2, 0, 7, 0, 0, 0])),
        Some(0x1c)
    );
    assert_eq!(
        code(relationship(&mut fx, 26, [0, 4, 0, 0, 7, 0, 0, 0])),
        Some(0x15)
    );
}

fn next(fx: &mut Fixture, mode: u8, local: u8) -> Result<bool, sims_vm::Fault> {
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![
            assign(scope::LOCALS, 0, scope::PARAMETERS, 0, 1),
            ins(
                31,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, mode | 0x80, scope::TEMPS, local, 0],
            ),
        ]),
    );
    let reference = fx.lamp().temps[1];
    fx.run_with(LAMP, 4096, 0, &[reference, 0, 0, 0], BUDGET)
}

#[test]
fn set_to_next_walks_the_objects_on_a_tile_and_beside_one() {
    let (mut fx, _) = lot();
    let middle = stand(&mut fx, [2, 2]);
    let east = stand(&mut fx, [3, 2]);
    let behind = stand(&mut fx, [2, 3]);
    let south = stand(&mut fx, [2, 3]);
    let outside = stand(&mut fx, [1, 2]);
    fx.lamp_mut().temps = vec![0, middle as i16, 0, 0, 0, 0, 0, 0].into();
    // Mode 9: the first object on each tile beside the one local 0 names,
    // if it is in the same room. East, then south; the tile to the west
    // is outside the walls, and nothing stands to the north.
    let mut found = Vec::new();
    while next(&mut fx, 9, 0) == Ok(true) {
        found.push(fx.lamp().temps[0] as u16);
    }
    assert_eq!(found, [east, south]);
    assert_ne!(
        fx.world.objects[&outside].data[29],
        fx.world.objects[&middle].data[29]
    );
    // Mode 8: round the objects on the cursor's tile.
    fx.lamp_mut().temps[0] = south as i16;
    assert_eq!(next(&mut fx, 8, 0), Ok(true));
    assert_eq!(fx.lamp().temps[0], behind as i16);
    assert_eq!(next(&mut fx, 8, 0), Ok(true));
    assert_eq!(fx.lamp().temps[0], south as i16);
    // An object that stands nowhere is the false branch.
    fx.lamp_mut().temps[0] = LAMP as i16;
    assert_eq!(next(&mut fx, 8, 0), Ok(false));
}

#[test]
fn a_new_object_can_be_created_off_the_lot_and_run_a_tree_by_name() {
    let (mut fx, file) = widgets();
    let guid = WIDGET.to_le_bytes();
    // The widget's tree "Poke" adds the first temp to the widget's
    // attribute 2 and returns false.
    fx.add(
        file,
        4300,
        tree(vec![ins(
            2,
            RETURN_FALSE,
            RETURN_FALSE,
            expr(scope::STACK_ATTRIBUTES, 2, op::ADD, scope::PARAMETERS, 0),
        )]),
    );
    let names = &mut fx.program.libraries.get_mut(&file).unwrap().names;
    names.insert(4300, "Poke".to_owned());
    fx.program.libraries.get_mut(&GLOBAL).unwrap().tree_names =
        vec![String::new(), "poke".to_owned(), "absent".to_owned()];
    let by_name = |index: u8, on_true: u8, on_false: u8| {
        ins(28, on_true, on_false, [47, 1, 1, 0, index, 2, 0, 0])
    };
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![
            ins(
                42,
                1,
                ERROR,
                [guid[0], guid[1], guid[2], guid[3], 6, 0, 0, 0],
            ),
            // The tree returns false, so the false branch goes on.
            by_name(2, ERROR, 2),
            // An empty name and a name no tree has are the false branch.
            by_name(1, ERROR, 3),
            by_name(3, ERROR, RETURN_TRUE),
        ]),
    );
    fx.lamp_mut().temps = vec![4, 0, 0, 0, 0, 0, 0, 0].into();
    assert_eq!(fx.run(), Ok(true));
    // The new object is registered at the head of the list, off the lot,
    // with its Init and first turn run.
    let id = fx.world.order[0];
    let widget = &fx.world.objects[&id];
    assert_eq!(widget.guid, WIDGET);
    assert_eq!(widget.position, [-16, -16, 1]);
    assert_eq!(widget.attributes[0], 7);
    assert_eq!(widget.stack.len(), 2);
    // The named tree ran on the lamp's thread with the widget as its
    // stack object and the lamp's temps as its arguments.
    assert_eq!(widget.attributes[2], 4);
    assert!(fx.lamp().stack.is_empty());
    // Mode 1 targets my container slot 0; build the lot and place the lamp
    // on tile (2, 2) so it passes the off-lot test (0x44e557) and reaches
    // fits_in (0x44e784), where the lamp's missing container slot refuses
    // and removes the new object, taking the false branch.
    build(&mut fx);
    fx.world.arrays.insert(9, crate::rooms::array(1, 0xff));
    fx.world.arrays.insert(10, crate::rooms::array(1, 0xff));
    fx.lamp_mut().position = [40, 40, 1];
    fx.lamp_mut().slots.truncate(1);
    let count_before = fx.world.objects.len();
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            42,
            RETURN_TRUE,
            RETURN_FALSE,
            [guid[0], guid[1], guid[2], guid[3], 1, 0, 0, 0],
        )]),
    );
    assert_eq!(fx.run(), Ok(false));
    assert_eq!(fx.world.objects.len(), count_before);
}

/// A route context of `person` to slot 0 of the lamp.
pub(crate) fn context(person: u16) -> sims_sim::route::Context {
    sims_sim::route::Context {
        candidates: Vec::new(),
        slot: sims_sim::route::RouteSlot {
            offset: [0; 3],
            number: 1,
            standing: 10,
            sitting: 0,
            ground: 0,
            flags: 0x800,
            snap_target: -1,
            proximity: [16; 3],
            gradient: 0x3e40_0000,
            facing: -2,
            resolution: 16,
        },
        target: LAMP,
        person,
        chosen: 0,
        best: 100,
        word_58: 0,
        time: 0,
        saved: [0; 2],
        word_68: 0,
        start: [56, 56, 1],
        byte_78: false,
        objects: [0; 2],
        byte_84: false,
        result: 0,
        word_8c: 0,
        byte_8e: false,
        word_94: 0,
        limit: 8,
        action: 4,
    }
}

#[test]
fn a_persons_reset_erases_its_route_contexts_and_keeps_its_path() {
    // 0x45e8aa: the contexts go (0x45fad7); the path (+0xae0) stays.
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    fx.world.changed_types.insert(RESIDENT);
    fx.world.routing.routes.insert(
        PERSON,
        sims_sim::route::Route {
            contexts: vec![context(PERSON), context(PERSON)],
            path: vec![[56, 56], [40, 40]],
        },
    );
    visit_with(&mut fx, PERSON, &people);
    let route = &fx.world.routing.routes[&PERSON];
    assert!(route.contexts.is_empty());
    assert_eq!(route.path, [[56, 56], [40, 40]]);
}

/// Removes `id` at once (0x44123f), with `people` as the program's.
fn remove_now(fx: &mut Fixture, id: u16, people: &People) -> Result<(), sims_vm::Fault> {
    fx.program.people = people.clone();
    Interpreter::new(&fx.program, &fx.catalog, fx.stream).remove_now(&mut fx.world, id)
}

#[test]
fn a_person_removed_at_once_leaves_the_lot_and_every_list_of_it() {
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    visit_with(&mut fx, PERSON, &people);
    fx.world.routing.routes.insert(
        PERSON,
        sims_sim::route::Route {
            contexts: vec![context(PERSON)],
            path: vec![[56, 56]],
        },
    );
    fx.world.routing.unknown_words.insert((PERSON, 37));
    fx.world
        .animators
        .insert(PERSON, sims_sim::animator::LOADED);
    assert!(fx.world.person_ticks.contains_key(&PERSON));
    assert_eq!(grid(&fx, [3, 3]), PERSON);
    assert_eq!(remove_now(&mut fx, PERSON, &people), Ok(()));
    let world = &fx.world;
    assert!(!world.objects.contains_key(&PERSON));
    assert!(!world.people.contains(&PERSON));
    assert!(!world.order.contains(&PERSON));
    assert!(!world.animators.contains_key(&PERSON));
    assert!(!world.routing.routes.contains_key(&PERSON));
    assert!(!world.person_ticks.contains_key(&PERSON));
    assert!(world.routing.unknown_words.is_empty());
    // Off its tile.
    assert_eq!(grid(&fx, [3, 3]), 0);
}

#[test]
fn what_removing_a_person_does_not_port_fails_loudly() {
    let (mut fx, _) = lot();
    let people = resident(&mut fx);
    visit_with(&mut fx, PERSON, &people);
    let visited = fx.world.clone();
    let mut fails = |change: &dyn Fn(&mut sims_sim::World)| {
        fx.world = visited.clone();
        change(&mut fx.world);
        let fault = remove_now(&mut fx, PERSON, &people).unwrap_err();
        assert!(fx.world.objects.contains_key(&PERSON));
        fault.to_string()
    };
    // Before the load has worked the lot's rooms out.
    let early = fails(&|w| w.rooms = Default::default());
    assert!(early.contains("rooms out"), "{early}");
    // A person standing on several tiles.
    let wide = fails(&|w| {
        w.objects.get_mut(&PERSON).unwrap().multipart = Some(Box::new(Multipart {
            offset: [0; 3],
            group: [0; 3],
            parent: 0,
        }))
    });
    assert!(
        wide.contains("several tiles") || wide.contains("multi"),
        "{wide}"
    );
}
