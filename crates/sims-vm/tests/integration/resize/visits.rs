//! The selected Goth, the object visits and the end of the load.

use super::*;

/// The lot after load step 12, built the way `sims boot` builds it.
pub(super) fn selected(
    root: &std::path::Path,
    then: impl FnOnce(&Interpreter, &mut World, &People),
) {
    let install = Install::detect(root).unwrap();
    let neighborhood = Neighborhood::open(&install.file("UserData").unwrap()).unwrap();
    with_goth_people(root, |house, interpreter, world, _, people| {
        world.clear_family().unwrap();
        interpreter.clear(world).unwrap();
        world.read_arrays(&house.arrays, 62).unwrap();
        world
            .renumber_surfaces(
                house.floor_map.as_deref(),
                house.wall_map.as_deref(),
                &Default::default(),
            )
            .unwrap();
        interpreter.read_types(world, &house.types).unwrap();
        interpreter.clear(world).unwrap();
        interpreter
            .read_objects(world, &house.objects, people)
            .unwrap();
        interpreter.reconcile_controllers(world).unwrap();
        world.repair_grid().unwrap();
        world.finish_object_read();
        world.rebuild_rooms().unwrap();
        interpreter.assign_rooms(world).unwrap();
        interpreter.update_rooms(world, 0).unwrap();
        world.mark_all_rooms();
        interpreter.update_pending_rooms(world).unwrap();
        world.discard_removals();
        let (id, family) = neighborhood.family_in(5).unwrap();
        let magic = family.magic_history().unwrap();
        world
            .select_family(id as i16, 5, family.budget, magic)
            .unwrap();
        then(interpreter, world, people);
    });
}

/// Load steps 13 to 15 on the Goth house, and the first half of step 16:
/// the original visits all 382 objects in registration order, asks for
/// the indicators, finishes the household selection and, when the house
/// is announced, asks for the indicators again. All of it runs here. The
/// test below takes the load from there to its end.
///
/// A trace of the original loading this house, taken by the old
/// prototype's harness, was compared with this run outside the
/// repository; the trace is private. It holds a full state at the step's
/// entry, at the entry and the return of the indicators' creation
/// (0x445e4a) in the middle of visit 140 and again after the last visit,
/// at the step's return, at the return of the lighting update (0x4c4648)
/// that ends the household selection, and at the return of the
/// indicators' creation called when the house is announced. For every
/// visit it holds each call of "run this object's function" (0x422d46).
///
/// Equal to the trace:
///
/// - For each of the 382 visits: the object visited, and the calls of
///   0x422d46 the visit makes, as object and function, in order (1,781
///   calls). The three people (visits 202 to 204) are asked functions 3
///   and 0 and nothing else.
/// - In the middle of visit 140, at the moment the visit creates the
///   indicators, and when that creation returns: see the list below, with
///   the exceptions the decision log gives.
/// - At the step's return, and at each of the three later stops: for all
///   386 objects the GUID, the 72 data words, temps, attributes,
///   scheduler word, last result, every frame's tree, node, stack object,
///   parameters, locals and saved primitive state, the relationships, the
///   number of slots, the position and the removal-without-resets mark;
///   for the three people the 256 person data words, the 16 motives and
///   the 16 previous motives bit for bit, the running and the last action,
///   the queued actions and the number of objects in use; the tick, the 64
///   globals, the three random streams, the funds, the removal queue, the
///   indicator references, the registration order, the instance lists,
///   which rooms wait to be counted, and the lot arrays inside the lot's
///   size (terrain, floors, walls, object grids, tile flags, pool,
///   water). The trace changes none of this between the step's return and
///   the last of those stops, and neither do steps 14 to 16 here.
///
/// What differed: object 19's second frame has tree 0x8118 in the trace
/// and 0x118 here and in the house file at the two stops of visit 140, as
/// in the tests above. Its visit is number 206. It makes the same calls
/// here as in the trace, and at the step's return the object is equal in
/// every field compared: the reset replaced its thread. Six type attribute
/// words belong to the game that was running, and were equal once copied
/// from the trace's start.
///
/// Not compared with the original, because the trace does not hold it:
/// the contents of the objects' slots and frame storage (the link words,
/// the object grids and the frames' locals, which mirror them, are
/// compared); a person's motive changes in progress, of which this house
/// has none; and the state between two visits after visit 140. Of a
/// person's reset the trace shows the restarted thread and what the Reset
/// and Init trees write. The words the reset clears or reloads already
/// hold those values in this house, so the trace shows them unchanged
/// and cannot show them being written. The same goes for the fields a
/// person takes from its neighborhood record, except words 46 to 55,
/// which do change, and to the trace's values.
///
/// The digests are of our own state, as built here. The first is the
/// state after visit 201, pinned when the step stopped there.
/// Load step 15 on the Goth lot (`World::finish_selection`). Its people
/// are all of the family and the lot (house 5) is zoned residential, so
/// which types are
/// the neighborhood's characters does not matter, and the residents noted
/// before the selection are the people on the lot now.
pub(super) fn finish_goth_selection(
    world: &mut World,
    family: &sims_formats::neighborhood::Family,
) {
    let residents = world.residents();
    world
        .finish_selection(&sims_sim::load::Household {
            house: 5,
            flags: family.flags,
            family: i32::from(world.globals[9]),
            controller_defined: true,
            controller_suppressed: false,
            members: &family.members,
            characters: &std::collections::BTreeSet::new(),
            residents: &residents,
            zoning: &std::collections::BTreeMap::from([(5, 1)]),
        })
        .unwrap();
}

#[test]
fn the_goth_house_objects_are_all_visited() {
    const VISIT_201: &str = "680e6caf3382eff8f069b64920efdc6bd49de3c7458733f9df65076cdf22e02d";
    const VISIT_201_7: &str = "c8dee4827001dd91ab1a41482c0b1b0ce166a4bb005408d06269e5b1f55323d6";
    const VISITED: &str = "2558d1d97d6c006a495e185a86dda47d57891cb433bf40b909b1b6e891327521";
    const VISITED_7: &str = "d923a23687b3904c8427bc847433284509ac0becccf0f33b67cc6297bd99695c";
    const VISITED_16: &str = "4ebbd61a9def06bc235ed33db27fb6c62a2dcd2b549443fb6c0b89fe945403cd";
    const ROOMS: [(u16, i16); 3] = [(16, 0), (18, 0), (21, 0)];
    const OCCUPIED: [i16; 0] = [];
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = std::path::Path::new(&root);
    let install = Install::detect(root).unwrap();
    let neighborhood = Neighborhood::open(&install.file("UserData").unwrap()).unwrap();
    let family = neighborhood.family_in(5).unwrap().1.clone();
    selected(root, |interpreter, world, people| {
        let asked = std::cell::RefCell::new(Vec::new());
        let mut interpreter = *interpreter;
        interpreter.asked = Some(&asked);
        let before = world.clone();
        // The first 201 visits, one at a time: the state pinned earlier.
        let mut early = world.clone();
        for &id in &before.order[..201] {
            interpreter.visit(&mut early, id, people).unwrap();
        }
        pinned(&early, VISIT_201, VISIT_201_7);
        asked.borrow_mut().clear();
        let done = interpreter.visit_objects(world, people);
        assert_eq!(done.stopped, None);
        assert_eq!(done.objects, before.order);
        assert_eq!(done.reset.len(), 184);
        // The calls of each function: Init, Load, Reset, walls changed,
        // placed and leaving.
        let mut calls = std::collections::BTreeMap::new();
        for call in asked.borrow().iter() {
            *calls.entry(call.function).or_insert(0) += 1;
        }
        let calls: Vec<(usize, i32)> = calls.into_iter().collect();
        assert_eq!(
            calls,
            [(0, 578), (2, 379), (3, 26), (6, 4), (9, 404), (10, 397)]
        );
        // The people are visits 202 to 204. Each is asked Reset and Init.
        assert_eq!(before.order[201..204], [21, 18, 16]);
        for id in [21, 18, 16] {
            let mine: Vec<usize> = asked
                .borrow()
                .iter()
                .filter(|call| call.object == id)
                .map(|call| call.function)
                .collect();
            assert_eq!(mine, [3, 0]);
            let person = world.objects[&id].person.as_ref().unwrap();
            let old = before.objects[&id].person.as_ref().unwrap();
            // Interests come from the neighborhood record.
            assert_ne!(person.data[46..54], old.data[46..54]);
            assert_eq!(person.data[..46], old.data[..46]);
            // The age, skin tone and gender read from the type's body
            // strings are the ones the house saved.
            assert_eq!(person.data[56..], old.data[56..]);
            assert!(people.profiles[&world.objects[&id].guid].tones.len() > 1);
            assert_eq!(world.objects[&id].stack.len(), 1);
        }
        // Visit 140 put the first rebuilt object back on the lot, which
        // made the two indicators. A script made two more objects. All
        // four went to the head of the registration list.
        assert_eq!(world.indicators, [383, 384]);
        assert_eq!(world.order[..4], [386, 385, 384, 383]);
        assert_eq!(world.order[4..], before.order[..]);
        assert_eq!(world.instances[&0xfd4f_b8e4], [385, 386]);
        // Seven controllers asked to be removed in their Load trees.
        assert_eq!(world.removals, [355, 352, 350, 313, 312, 305, 292]);
        // The magic controller was looked up for the selected family.
        assert_eq!(world.instances[&0xb6c9_0029], [376]);
        assert_eq!((before.globals[36], world.globals[36]), (0, 1));
        // Eight of the eleven rooms wait to be counted again.
        let waiting: Vec<i16> = world
            .rooms
            .rooms
            .iter()
            .filter(|(_, room)| room.dirty)
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(waiting, [0, 1, 2, 3, 4, 1024, 1025, 1026]);
        // Nothing here advances the clock or touches the lot's stream.
        assert_eq!((world.ticks, world.lot_rng), (before.ticks, before.lot_rng));
        assert_ne!(world.global_rng, before.global_rng);
        // Each person noted the room it stands in.
        let rooms: Vec<(u16, i16)> = world
            .person_ticks
            .iter()
            .map(|(&id, tick)| (id, tick.room))
            .collect();
        assert_eq!(rooms, ROOMS);
        let occupied: Vec<i16> = world
            .rooms
            .rooms
            .iter()
            .filter(|(_, room)| room.occupied)
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(occupied, OCCUPIED);
        let old = without_saved_targets(world, &before);
        assert_eq!(
            digest(&format_16_bytes(&with_declined_zero(&old))),
            VISITED_16
        );
        pinned(&without_room_notes(&old), VISITED, VISITED_7);
        // Steps 14 and 15 change nothing on this lot, and neither does
        // asking for the indicators again in step 16.
        assert_eq!(interpreter.ensure_indicators(world), Ok(None));
        finish_goth_selection(world, &family);
        assert_eq!(interpreter.ensure_indicators(world), Ok(None));
        let old = without_saved_targets(world, &before);
        assert_eq!(
            digest(&format_16_bytes(&with_declined_zero(&old))),
            VISITED_16
        );
        pinned(&without_room_notes(&old), VISITED, VISITED_7);
    });
}

/// Load steps 16 to 22 on the Goth house: the house is announced, the
/// funds are set again, a Sim is selected, the game goes to live mode,
/// the waiting rooms are counted and the interface's wait check runs.
/// The state this ends in is the one the original's first tick starts
/// from.
///
/// The trace of the original loading this house (see the test above) was
/// compared with this run outside the repository; the trace is private.
/// It stops at the entry and the return of the funds setter (0x46d8dc),
/// of the selection (0x445449, twice), of the mode change (0x4cea5d,
/// twice) and of the lot's part in it (0x416534), of the wait check
/// (0x4764fe), and at the entry of the first tick (0x46d345). It holds
/// every call of "run this object's function" (0x422d46) between them.
///
/// Equal to the trace, at the stop after each of our steps (the entry of
/// the funds setter, the return of the first selection, the return of
/// 0x416534, the entry of the second selection, the entry of the wait
/// check, and the entry of the first tick): everything the test above
/// lists for the end of step 13, and also each object's selected mark
/// and, for all 11 rooms, everything the rooms test lists for the room
/// count, with the levels that wait and the lot's outdoor sum and score.
/// Equal: the four callbacks asked while the Sim is selected, in order,
/// and that no other callback is asked between the end of step 13 and
/// the first tick. At the first tick the scheduler cursor is 0 in both.
///
/// What the trace cannot show, because the Goth house has only one case
/// of it: which Sim is selected when the family's first member is not on
/// the lot or may not be selected; a Sim with a date; and a lot whose
/// statistics set other bits of global 37. The parts of the statistics
/// pass that are not ported (global 22, the object and architecture
/// values) hold their saved values in the trace too, so it does not show
/// them being written. Six type attribute words belong to the game that
/// was running, and were equal once copied from the trace's start.
///
/// The digest is of our own state, as built here.
#[test]
fn the_goth_house_load_ends_where_the_first_tick_starts() {
    // Pinned under snapshot format 8, the same state under format 9
    // ([`format_9_bytes`], without the neighborhood's records) and under
    // format 10 ([`format_10_bytes`], without the animators, of which the
    // load leaves none), and under formats 11, 12 and 13, the last three
    // with registry byte 0x12 clear ([`with_read_flag_clear`]), and
    // under format 14. All of those are without the rooms the people's
    // visits noted ([`without_room_notes`]); format 16 pins the state as
    // it is. See [`pinned`] for why the format 8 pin changed.
    const BASELINE: &str = "034d3b636d3529fa91826a5f5b759e4abba31d6c5be3b66732a1f1ef642ad9fb";
    const BASELINE_9: &str = "fe21f960b207ba0ced6a6a5dfe5628fcb101c12eb9571d49578ec65dfde459da";
    const BASELINE_10: &str = "29b4aec3debe353d77363e18cf3cbd263b30fe2fe4e1e03a5f309c08dd132168";
    const BASELINE_11: &str = "90c52a0d5be39db0556c0f8fc9ea41088cdb36b5d024094b8073eaf1d3bb918a";
    const BASELINE_12: &str = "9954409afc678bcf8d6815446a86eadeddb46bf5b2785e5461f7b06af38d1687";
    const BASELINE_13: &str = "f844587de2d116d798645aea70ea5ea5f91c49c398c93fc414c3ab31657be32a";
    const BASELINE_14: &str = "45642fa774010ff05a65fbc1d9b23a0edb1af70884a81215495d6380bd599bb3";
    const BASELINE_16: &str = "efdbb4764476cf9282889e94f52b91a337ddaf474a5b0cf8383bc636b4ec1e9d";
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = std::path::Path::new(&root);
    let install = Install::detect(root).unwrap();
    let neighborhood = Neighborhood::open(&install.file("UserData").unwrap()).unwrap();
    let family = neighborhood.family_in(5).unwrap().1.clone();
    selected(root, |interpreter, world, people| {
        let asked = std::cell::RefCell::new(Vec::new());
        let mut interpreter = *interpreter;
        // The people's animators as the load's read of the objects left
        // them, with their saved head targets.
        let loaded = world.clone();
        assert_eq!(interpreter.visit_objects(world, people).stopped, None);
        interpreter.ensure_indicators(world).unwrap();
        finish_goth_selection(world, &family);
        // Step 16. Nobody is selected, so the saved selection in global 3
        // is cleared. Nothing else changes.
        let mut expected = world.clone();
        assert_eq!(world.globals[3], 21);
        assert_eq!(sims_vm::selected(world), None);
        assert_eq!(interpreter.announce_house(world), Ok(None));
        expected.globals[3] = 0;
        assert_eq!(world.encode(), expected.encode());
        // Steps 17 and 18. The funds are what they were. The family's
        // first member is person 21, who gets the mark and the first
        // indicator.
        interpreter.asked = Some(&asked);
        let sim = interpreter.select_resident(world, family.budget, &family.members);
        assert_eq!(sim, Ok(Some(21)));
        assert_eq!(sims_vm::selected(world), Some(21));
        let calls: Vec<(u16, usize)> = asked
            .borrow()
            .iter()
            .map(|call| (call.object, call.function))
            .collect();
        assert_eq!(calls, [(383, 10), (383, 10), (383, 9), (21, 9)]);
        let before = expected.clone();
        expected.globals[3] = 21;
        expected.objects.get_mut(&21).unwrap().selected = true;
        expected.instances.insert(world.objects[&21].guid, vec![21]);
        // The indicator sits in the Sim's slot 1, at the Sim's place and
        // in its room.
        let indicator = expected.objects.get_mut(&383).unwrap();
        (indicator.data[2], indicator.data[3]) = (21, 1);
        (indicator.data[14], indicator.data[26]) = (2, 21);
        indicator.data[29] = before.objects[&21].data[29];
        indicator.position = before.objects[&21].position;
        indicator.footprint = world.objects[&383].footprint;
        expected.objects.get_mut(&21).unwrap().slots[2].object = 383;
        expected.frame_storage = world.frame_storage.clone();
        assert_eq!(world.encode(), expected.encode());
        asked.borrow_mut().clear();
        // Step 19. Every room waits, global 37 says what the lot has,
        // and the mode is live.
        assert_eq!((world.globals[19], world.globals[37]), (3, 0));
        interpreter.go_live(world).unwrap();
        (expected.globals[19], expected.globals[37]) = (0, 1);
        for room in expected.rooms.rooms.values_mut() {
            room.dirty = true;
        }
        expected.rooms.pending = 3;
        assert_eq!(world.encode(), expected.encode());
        // Steps 21 and 22. All 11 rooms are counted. The six indoor rooms
        // have lost their window light since the count of step 10a (the
        // visits reset the windows), so their light changed and they are
        // marked again; no level waits.
        assert_eq!(world.globals[12], 2009);
        let counted = interpreter.before_frame(world).unwrap();
        assert_eq!(counted.len(), 11);
        let waiting: Vec<i16> = world
            .rooms
            .rooms
            .iter()
            .filter(|(_, room)| room.dirty)
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(waiting, [1, 2, 3, 4, 1025, 1026]);
        assert_eq!(world.rooms.pending, 0);
        for id in waiting {
            let (now, then) = (&world.rooms.rooms[&id], &expected.rooms.rooms[&id]);
            assert_eq!((now.window_light, then.window_light > 0), (0, true));
            assert_ne!(now.light, then.light);
        }
        expected.rooms = world.rooms.clone();
        expected.globals[12] = 0;
        // Step 20. The Goth family's friend count is worked out: 0. In
        // the capture of the original at the first tick (whose friendship
        // threshold, 0x6c4398, is 50) the families are these, and only
        // the Goth family's count is up to date.
        assert_eq!(
            interpreter
                .program
                .autonomy_constants()
                .friendship_threshold,
            50
        );
        let goths = expected.families.iter_mut().find(|f| f.id == 5).unwrap();
        (goths.friends, goths.stale) = (0, false);
        let families: Vec<(i32, i32, usize, i32, bool)> = world
            .families
            .iter()
            .map(|f| (f.id, f.house, f.members.len(), f.friends, f.stale))
            .collect();
        let captured = [
            (4000, 0, 8),
            (6, 56, 5),
            (10, 76, 5),
            (12, 77, 4),
            (13, 69, 2),
            (11, 63, 4),
            (4, 0, 4),
            (3, 0, 2),
            (2, 0, 1),
            (5, 5, 3),
            (1, 7, 2),
            (6000, 0, 30),
            (5500, 0, 18),
            (5000, 0, 12),
            (3009, 0, 4),
            (3008, 0, 2),
            (3007, 0, 4),
            (3006, 0, 4),
            (3005, 0, 2),
            (3004, 0, 3),
            (3003, 0, 4),
            (3002, 0, 4),
            (3001, 0, 3),
            (3000, 0, 4),
            (2000, 0, 30),
            (0, 0, 0),
        ];
        let captured: Vec<(i32, i32, usize, i32, bool)> = captured
            .into_iter()
            .map(|(id, house, members)| (id, house, members, 0, id != 5))
            .collect();
        assert_eq!(families, captured);
        assert_eq!(world.encode(), expected.encode());
        // No tree ran in any of this, the clock stands and no random
        // stream moved.
        assert_eq!(asked.borrow().len(), 0);
        assert_eq!((world.ticks, world.scheduler_cursor), (88444, 0));
        assert_eq!(world.global_rng, before.global_rng);
        assert_eq!(world.lot_rng, before.lot_rng);
        assert_eq!(world.crt_rng, before.crt_rng);
        let untargeted = without_saved_targets(world, &loaded);
        assert_eq!(
            digest(&format_16_bytes(&with_declined_zero(&untargeted))),
            BASELINE_16
        );
        let noted = without_room_notes(&untargeted);
        assert_eq!(digest(&format_8_bytes(&noted)), BASELINE);
        let noted_zero = with_declined_zero(&noted);
        assert_eq!(digest(&format_9_bytes(&noted_zero)), BASELINE_9);
        assert!(untargeted.animators.is_empty());
        let old = with_read_flag_clear(&noted_zero);
        assert_eq!(digest(&format_10_bytes(&old)), BASELINE_10);
        assert_eq!(digest(&format_11_bytes(&old)), BASELINE_11);
        assert_eq!(digest(&format_12_bytes(&old)), BASELINE_12);
        assert_eq!(digest(&format_13_bytes(&old)), BASELINE_13);
        assert_eq!(digest(&format_14_bytes(&noted_zero)), BASELINE_14);
    });
}
