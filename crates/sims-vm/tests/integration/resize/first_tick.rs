//! The Goth house's first tick against the original.

use super::*;

/// The first 261 ticks on the Goth house, and tick 262 up to where it
/// stops: the lot update (0x46d345) run from the state the load ends in,
/// with the house view's frames between updates as far as they write the
/// simulation's state (`frame.rs`). The frames come before tick 1, after
/// each of ticks 1 to 3, after tick 33 and after every 30th tick from
/// there (63, 93, ...). That schedule is an input, not something the
/// simulation decides (`sims boot --frames`, `docs/decisions/`).
///
/// Four private captures of the original on the same install and house,
/// outside the repository (`docs/decisions/`), each read the install's
/// own neighborhood file. Each holds one line per lot update in
/// `updates.jsonl` (the tick count, the lot's and the game's random
/// streams, the C runtime's random stream and the scheduler cursor) and
/// the full state after some updates:
///
/// - the first: after updates 1 to 100 and every tenth to 1000;
/// - the second: after updates 1 to 5, 30 to 35 and 225 to 240;
/// - the third: after updates 1 to 100 and every tenth to 300;
/// - the fourth: after every update from 1.
///
/// The last three also recorded when the house view drew (a hardware
/// watchpoint on its draw guard, 0x6f0f48). All three drew before update
/// 1, after updates 1, 2 and 3 (many times while a dialog waited; how many
/// times differs from run to run), after update 33 and after every 30th
/// update from there, which is the schedule used here.
///
/// Our state was compared with each capture's after every tick where the
/// capture holds one, field by field, floats bit for bit: the
/// `updates.jsonl` line and that the update advanced the tick count by
/// one; the tick count, the three random streams, the scheduler cursor,
/// the funds, all 64 globals, the action counter, the removal queue, the
/// registration order and the set of objects; the neighborhood's 463
/// records (ID, GUID, revision, data, relationships, friends, stale
/// mark), the inventories and registry byte 0x12; for each object its
/// GUID, 72 data words, temps, attributes, scheduler word, last result,
/// frames (tree, node, stack object, arguments, locals, saved primitive
/// state), relationships, slot count, position and its removal and
/// selected marks, and that no object of the capture holds a tree error;
/// for each person also the 256 person data words, the motives and
/// previous motives, the running and last actions, the queued actions and
/// the objects in use (object, stack depth, flag); the people's
/// animators, every field kept here that the capture's memory pages hold;
/// and the people's route contexts and paths where the capture saved
/// those pages. Results:
///
/// - The fourth capture: equal after every one of ticks 1 to 261.
/// - The second: equal after every tick it holds (1 to 5, 30 to 35, 225
///   to 240).
/// - The third: equal but for two fields, which also differ between the
///   original's own runs: global 12 after ticks 1 and 2 (17 there, 0 here
///   and in the second and fourth captures; the interface's wait check)
///   and one local of object 18's seventh frame after ticks 210 and 220
///   (16104 there, 0 here and in the fourth).
/// - The first: equal after every tick it holds to 230, and in the
///   `updates.jsonl` line to 232, but for global 12 after tick 1 (17
///   there). It does not choose in tick 233 and differs from there on;
///   see below.
///
/// Not compared: a frame local that we hold as unknown, because the
/// original left half of a pointer in the frame storage there; person
/// 259's word 37 from tick 14 on, which the original copies from memory
/// it never wrote (`sims_sim::route::Routing::unknown_words`); a route
/// context's word +0x74, which the original leaves as the heap held it
/// (0 here); and the context's door, which the original holds as a
/// pointer and we hold as the object's ID (they were compared by mapping
/// the pointer to its object). Also not compared, because no capture holds
/// them in a form read there: the rooms, the lot arrays, the dialog
/// records, the persons' tick state other than the animators, and the
/// house's usage counts.
///
/// In tick 6 object 382 makes a new person, 259 (Create New Object
/// Instance mode 8), who runs from tick 7 on. In tick 14 it goes to slot
/// 0 of object 51 (Go To Routing Slot) and turns on the spot (animator
/// state 4). The frame after tick 33 draws it for the first time, which
/// places its animator again, facing its object's direction word
/// (0x584895, in the house view's draw). In tick 47 it starts to walk
/// (state 9). In tick 24 person 18's clip ends (0x589c25) and it starts
/// the next; from tick 46 on, clips' timed events run (0x5912fd). In
/// tick 36 the tick count is a multiple of 40 and the update clears
/// registry byte 0x12 (0x442521). Every frame counts the rooms that wait
/// to be counted (0x4a8895, `draw_frame`): the frame after tick 2 counts
/// rooms 1 to 4, which a script marked in that tick.
///
/// In tick 233 person 21 runs Find Best Interaction (primitive 3), which
/// chooses menu 6 of object 132 and draws once from the lot's random
/// stream, and Gosub Found Action (primitive 30), which starts it. The
/// interaction's tree goes to the object (Go To Relative Position), which
/// is in another room: the routing between rooms (0x45c7c2, 0x46390f)
/// chooses door 51 and numbers the person and the doors (object data
/// word 6), and the person runs the door's trees, which walk it to the
/// door and through it. In tick 246 it stands at the door (state 3, arrival
/// 2; standing clears the walking flag, 0x58f117). In tick 255 it enters
/// room 4, which is dark and has no lamp: the room is marked as knowing
/// someone is in it (0x468802) and waits to be counted again. In tick 261
/// it stands at the end of that walk.
///
/// In tick 262 person 21's animator comes to the last point of its next
/// path with object data word 9 clear (0x58e8be): its foreground clip may
/// not be interrupted and has not finished, so it only marks the motion as
/// near its end and walks on. The walk's strides (animator +0x17c and
/// +0x178), which that code reads, are worked out by posing the person's
/// skeleton with the walk clip at the clip's two footfalls, as the
/// person's constructor does (0x58831d); they equal the stored values in
/// the fourth capture's updates 1, 300 and 600. In tick 263 it turns on the
/// spot. In tick 296, at the end of its next path and within a stride of
/// it, it sets a timer to stop (motion timer, 0x58e8be) and fades the walk
/// clip's weight; in tick 297 the timer stops it and it turns, and in
/// tick 321 it stands. In tick 322 it plays a clip from its own table
/// (Animate Sim, source 0).
///
/// In tick 334 person 16 looks towards person 259 (Look Towards, mode 0),
/// and its head follows the target (0x5907c5): the headings are measured
/// from the bones' places in the current poses (0x5904d2). In tick 335
/// person 18 starts a walk with clip 0x13, which carries it one clip's
/// distance straight ahead (animator state 6, 0x58e125). From tick 336 on
/// Find Best Interaction also scores the entry that joins person 18's
/// running interaction (0x41ee99). In tick 353 object 282 runs a tree on
/// person 259's own thread to its end (Run Tree By Name, mode 1). From
/// tick 356 on person 259 stands on sloped tiles, whose height comes from
/// the tile's corners (0x478dfe).
///
/// In tick 367 person 18's route to a slot finds no way, because person
/// 21 is in it. Step 6 of the route tries again, finds person 21 in the
/// way (0x45ba28) and asks it to move (0x45bf2e, 0x45d20b), and step 14
/// plays the asking tree. In tick 368 person 21 puts on a book
/// (Change Suit/Accessory, opcode 6). In tick 409 person 18's route
/// plays its waiting tree, which looks round the people in the person
/// vector, where person 259 comes last. Our state after each of ticks 1
/// to 416 equals the fourth capture (full state after every update), as
/// compared outside this test, but for one field: person 16's head target
/// height (+0x220) is one unit in the last place lower on some ticks from
/// 335 on (and its head turn a few units with it), for a reason that is
/// **unknown** (the bones' pages are not captured). Tick 417 stops
/// loudly: person 21 runs Find Best Object for Function (opcode 14),
/// which is not ported.
///
/// The first capture does not choose in tick 233: its one draw from the
/// lot's stream in ticks 233 and 234 comes in tick 234, and after tick
/// 240 person 21 runs tree 0x208a and has no running action. Why is
/// **unknown**; `docs/decisions/` says what was ruled out. The other
/// three captures, and the original's code run in an emulator on the
/// first capture's state from update 47, choose in tick 233.
///
/// Object 15's two-button dialog in tick 2 is answered with 3, the answer
/// the captures' events show. People 18 and 21's clip in tick 3 is named
/// "-Rstand" in the script and found only by ignoring case; the original
/// plays the library's "-rstand" (`docs/decisions/`). That the five
/// controllers' dialogs in tick 1 were answered with their only button is
/// what the captures show.
///
/// The digests suffixed with an older snapshot format were pinned under
/// it ([`format_11_bytes`] to [`format_14_bytes`]), before frames were
/// drawn and before the end of the object read set registry byte 0x12
/// ([`with_read_flag_clear`], for the state after tick 1); all still
/// hold. The states after ticks 5, 13, 33 and 232 were pinned before
/// under format 14 and are pinned again: since then the frames count the
/// rooms that wait, so from the frame after tick 2 on the rooms hold
/// other values (before, rooms 1 to 4 waited for ever). The rooms are in
/// no capture; everything the captures hold is equal before and after
/// that change. The states after ticks 1, 5, 13, 33, 232 and 261 were
/// pinned under format 16 ([`format_16_bytes`]), before the motion's timer
/// and the layer's fade were kept, and still hold; the state after tick
/// 261 is pinned again under format 17 (`TICK_261_17`). The states after
/// ticks 261 and 333 were pinned under format 17, before the head's fields
/// were kept, and still hold ([`format_17_bytes`]); the state after tick
/// 333 is pinned again under format 18 (`TICK_333_18`), and so are the
/// states after ticks 334 and 366; they still hold under format 19
/// ([`format_18_bytes`]), which pinned the states after ticks 367 and
/// 408. Those still hold under format 20 ([`format_19_bytes`]), which
/// pinned the state after tick 416; that still holds under format 21
/// ([`format_20_bytes`]), which pins the state after tick 417. The
/// digests are of our own state, as built here.
#[test]
fn the_goth_house_first_tick_matches_the_original() {
    const TICK_1_9: &str = "62fc28f5e7689d166791a620dbed066fb8a7d707ea79017fbadf0eed3da5c937";
    const TICK_1_10: &str = "bb55f7d5f656551708867b24779c2e0f019825459427858a27ad8c8874e7957b";
    const TICK_1_11: &str = "c2fa1ed11813b8ab67214f7177e1bb27a2e25ae2ecef94c3c1172071d5682400";
    const TICK_1_12: &str = "bc16bff8543bbd815f609600eb087157307e07b9ee0b592d3b55a64d2bc740f9";
    const TICK_1_13: &str = "f8fecfe693e419a642094715d879184b1d85268cbca22806ee31475b1aeb4dae";
    const TICK_1_14: &str = "0e022d8a9e16c9ea2dcea3654c0e85259f623678e68db62ccc807e17d99ebac7";
    const TICK_1: &str = "70a2c8fce9972dac5134eaf1f14295f6c4905318ed071224834684556354f338";
    const TICK_5: &str = "b1ba88aeef2c392bdb499dc61d64e9294d2f70cb3075e358c39cce054699fc3f";
    const TICK_13: &str = "ca6641d6917a3d13627fb3950989bc0bc9102782c973e0fd4447dfbf35b93eb5";
    const TICK_33: &str = "993d4a392c989284ac46b24598bea898621ce2361c106b38d2e5d39d398f67f3";
    const TICK_232: &str = "3e093fa4389e6ff31c8e9c976dfd03d7c1796b495d21b0e11bcb17d5d03111d7";
    const TICK_261: &str = "1b931d4492d3e02a8c72bcb658c55110e6b0f535cd20d99a937d09b6d62a420b";
    const TICK_261_17: &str = "2cc7b436d7f3e46f09b4801883c5d258d7d1e1e7411ba32e54eb1c8e52c419d4";
    const TICK_333_17: &str = "d82f96a31cf3dfd69c64b0b7ea14c0f943feb566ed2ecf7abdc8bcf845200916";
    const TICK_333_18: &str = "8c1e86596e70a9d320c14794e7483c4a8a9304c36236c0b1d4f3257f4d69af95";
    const TICK_334_18: &str = "85a315a4b435176ffe2e09ce08fb75880c792a0313743c94c21548f65653ef8b";
    const TICK_366_18: &str = "d9bcf685db4e2c1186715bf7a674c640bd8c4cbd6cbed374644c370b242667f0";
    const TICK_367_19: &str = "0a9a7c29774c3b5cee673ab0bc94f319a95b72fb9787e282ec9cbedc9975e82a";
    const TICK_408_19: &str = "7a9c943eba9536e011feafaf60b611e9d9accad6a0a50f8c13856dc72d4cb4d1";
    const TICK_417: &str = "e5b71ee022f181d8de6c5e72b9877002cfc7ba466e898e0105220e6287df6938";
    const TICK_436: &str = "5a60a15adc651b9d00329105701dd6c7841ab0fcbfb45b579a4e6cf46d8ecb6b";
    const TICK_466: &str = "7dd965a56f279614b46c16223faf1abad52290db1940fa293a082e559449b9cd";
    const TICK_583: &str = "95602638fb97031232502163ecded9078771357166b92166150eebfba73adb2d";
    const TICK_608: &str = "baef8063918e1a4bf5ba86408a3121db72ac29b0dfc9052afa5a63da07a9fddc";
    const TICK_871: &str = "9f87c3362a000543a2e3283da523261e51253e3a9c63184832bb10c62120a1f6";
    const TICK_877: &str = "a1a7d5d98711415cfe740d946f4ca561104f070ef18da034e5d4bbd16c9692fa";
    const TICK_900: &str = "cd9a69d332addf02fb32dcb811114d0dbc83392ba9ffb82b10aff4897fce6b5b";
    const TICK_991: &str = "5db7014c62c2a37753f8101f2be368e30f151429a4b1404e5e3a4b73c7e11fd1";
    const TICK_1000: &str = "43c2f13eee21f408a2f07965b6354a841751eb23ec4f92ba1c3b27947a375416";
    const TICK_416_20: &str = "37ff5756ac5cf26769da735eadb955be4f78f64381ea8b847963298b51f8320b";
    const USES_233: [(i16, i32); 2] = [(132, 5), (51, 8)];
    const TREES_233: [u16; 9] = [
        0x1000, 0x2001, 0x205b, 0x2029, 0x100e, 0x1014, 0x1012, 0x1009, 0x1010,
    ];
    const TREES_261: [u16; 9] = [
        0x1000, 0x2001, 0x205b, 0x2029, 0x100e, 0x1014, 0x1012, 0x1009, 0x1011,
    ];
    const POSITION_261: [i32; 3] = [409, 408, 1];
    let trees = |world: &World, id: u16| -> Vec<u16> {
        world.objects[&id]
            .stack
            .iter()
            .map(|frame| frame.tree)
            .collect()
    };
    let Some(root) = std::env::var_os("SIMS_INSTALL") else {
        eprintln!("SIMS_INSTALL not set; skipping");
        return;
    };
    let root = std::path::Path::new(&root);
    let install = Install::detect(root).unwrap();
    let neighborhood = Neighborhood::open(&install.file("UserData").unwrap()).unwrap();
    let family = neighborhood.family_in(5).unwrap().1.clone();
    selected(root, |interpreter, world, people| {
        assert_eq!(interpreter.visit_objects(world, people).stopped, None);
        interpreter.ensure_indicators(world).unwrap();
        finish_goth_selection(world, &family);
        interpreter.announce_house(world).unwrap();
        interpreter
            .select_resident(world, family.budget, &family.members)
            .unwrap();
        interpreter.go_live(world).unwrap();
        interpreter.before_frame(world).unwrap();
        let before = world.clone();
        // The house view draws a frame before the first lot update, which
        // draws the three people for the first time: each gets its
        // animator, placed on its tile (`frame.rs`).
        interpreter.draw_frame(world, 1).unwrap();
        let drawn: Vec<(u16, bool)> = world
            .animators
            .iter()
            .map(|(&id, a)| (id, a.undrawn))
            .collect();
        assert_eq!(drawn, [(16, false), (18, false), (21, false)]);
        let tuning = interpreter.program.motive_tuning().unwrap();
        let mut player = sims_vm::Answers::default();
        let update = interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert!(update.full);
        assert_eq!((update.counted.len(), update.ticked.len()), (267, 119));
        // The five controllers ask a one-button dialog and yield; the
        // registry shows each and it is answered.
        assert_eq!(
            update.answered,
            [(360, 2), (362, 2), (363, 2), (364, 2), (365, 2)]
        );
        // The seven IDs the load left queued, then two that the tick
        // queued.
        assert_eq!(
            update.removed,
            [355, 352, 350, 313, 312, 305, 292, 262, 351]
        );
        assert_eq!(world.ticks, before.ticks + 1);
        assert_eq!(world.globals[6], before.globals[6] + 2);
        assert_eq!(world.crt_rng, before.crt_rng);
        // Each person's motives decayed once.
        assert_eq!(world.person_ticks.len(), 3);
        assert!(
            world
                .person_ticks
                .values()
                .all(|t| t.last_decay == before.ticks as i32)
        );
        let tick1_zero = with_declined_zero(world);
        assert_eq!(digest(&format_9_bytes(&tick1_zero)), TICK_1_9);
        let old = with_read_flag_clear(&tick1_zero);
        assert_eq!(digest(&format_10_bytes(&old)), TICK_1_10);
        assert_eq!(digest(&format_11_bytes(&old)), TICK_1_11);
        assert_eq!(digest(&format_12_bytes(&old)), TICK_1_12);
        assert_eq!(digest(&format_13_bytes(&old)), TICK_1_13);
        assert_eq!(digest(&format_14_bytes(&tick1_zero)), TICK_1_14);
        assert_eq!(digest(&format_16_bytes(&tick1_zero)), TICK_1);
        // Ticks 2 to 5. Person 16 starts a clip with Animate Sim in tick 2
        // and yields; the capture shows that person at the same
        // instruction after ticks 2 to 5, with the same frames (the 254 in
        // its last local is a return's target left in the frame storage).
        // Controller 364 makes object 262 again and puts it down with Find
        // Location For. Object 15 asks a two-button dialog, answered with
        // 3 as the capture's events show. In tick 3 people 18 and 21 start
        // a clip and 35 objects are queued for removal.
        let mut player = sims_vm::Answers::choices(&[3]);
        let mut shape = vec![];
        for tick in 2..=5 {
            let update = interpreter.lot_update(world, &tuning, &mut player).unwrap();
            assert!(update.full);
            if tick <= 3 {
                // Frames after ticks 1 to 3. Each counts the rooms that
                // wait to be counted, and changes nothing else.
                let mut drawn = world.clone();
                interpreter.draw_frame(world, 1).unwrap();
                let counted: Vec<i16> = drawn
                    .rooms
                    .rooms
                    .iter()
                    .filter(|&(id, room)| world.rooms.rooms[id] != *room)
                    .map(|(&id, _)| id)
                    .collect();
                let expected: &[i16] = if tick == 2 { &[1, 2, 3, 4] } else { &[] };
                assert_eq!(counted, expected);
                assert_eq!(world.rooms.pending, 0);
                drawn.rooms = world.rooms.clone();
                assert_eq!(world.encode(), drawn.encode());
            }
            shape.push((
                update.counted.len(),
                update.ticked.len(),
                update.answered.clone(),
                update.removed.len(),
            ));
        }
        assert_eq!(
            shape,
            [
                (357, 20, vec![(15, 3)], 0),
                (276, 103, vec![], 35),
                (340, 4, vec![], 0),
                (340, 4, vec![], 0),
            ]
        );
        assert_eq!(world.ticks, before.ticks + 5);
        assert_eq!(world.crt_rng, before.crt_rng);
        let frames: Vec<_> = world.objects[&16]
            .stack
            .iter()
            .map(|f| (f.tree, f.node))
            .collect();
        assert_eq!(
            frames,
            [
                (0x1000, 1),
                (0x2001, 4),
                (0x205b, 13),
                (0x206f, 0),
                (0x2025, 18)
            ]
        );
        assert_eq!(world.objects[&16].stack[4].locals, [0, 3, 8222, 254]);
        assert_eq!(digest(&format_16_bytes(world)), TICK_5);
        // Ticks 6 to 13. In tick 6 object 382 makes a person of type
        // 0x44A86A6C (Create New Object Instance mode 8), who gets the
        // lowest unused ID, 259, and is put down where the pedestrian
        // portal stands. (The load left an object with that ID; it was
        // removed in tick 3.)
        // From tick 7 on that person runs its own scripts.
        assert!(!world.objects.contains_key(&259));
        let mut shape = vec![];
        for tick in 6..=13 {
            let update = interpreter.lot_update(world, &tuning, &mut player).unwrap();
            assert!(update.full);
            if tick == 6 {
                assert_eq!(world.objects[&259].guid, 0x44A8_6A6C);
            }
            shape.push((
                update.counted.len(),
                update.ticked.len(),
                update.answered.clone(),
                update.removed.len(),
            ));
        }
        assert_eq!(
            shape,
            [
                (338, 6, vec![], 0),
                (341, 4, vec![], 0),
                (341, 4, vec![], 0),
                (341, 4, vec![], 0),
                (337, 8, vec![], 0),
                (340, 5, vec![], 0),
                (340, 5, vec![], 0),
                (339, 6, vec![], 0),
            ]
        );
        assert_eq!(world.ticks, before.ticks + 13);
        let people: Vec<u16> = world
            .objects
            .iter()
            .filter(|(_, o)| o.person.is_some())
            .map(|(&id, _)| id)
            .collect();
        assert_eq!(people, [16, 18, 21, 259]);
        let frames: Vec<_> = world.objects[&259]
            .stack
            .iter()
            .map(|f| (f.tree, f.node))
            .collect();
        assert_eq!(frames, [(0x1000, 9), (0x118, 0)]);
        assert_eq!(digest(&format_16_bytes(world)), TICK_13);
        // Ticks 14 to 33. In tick 14 person 259 runs a tree of object 51
        // (Run Tree By Name), which starts using it, and in that tree goes
        // to the object's routing slot 0 (Go To Routing Slot): it plans a
        // path of 11 points and its animator starts the route, then turns
        // on the spot (state 4) through ticks 15 to 33 while the thread
        // yields. In tick 24 person 18's clip ends and it starts another.
        let mut shape = vec![];
        for _ in 14..=33 {
            let update = interpreter.lot_update(world, &tuning, &mut player).unwrap();
            assert!(update.full);
            shape.push((update.counted.len(), update.ticked.len()));
        }
        // Ticks 14 to 33, in order.
        let mut expected = vec![(341, 4); 20];
        expected[8] = (340, 5);
        expected[9] = (339, 6);
        expected[16] = (339, 6);
        expected[17] = (332, 13);
        expected[18] = (339, 6);
        expected[19] = (338, 7);
        assert_eq!(shape, expected);
        assert_eq!(world.ticks, before.ticks + 33);
        let uses = &world.objects[&259].person.as_ref().unwrap().object_uses;
        let uses: Vec<_> = uses.iter().map(|u| (u.target, u.stack_depth)).collect();
        assert_eq!(uses, [(51, 4)]);
        assert_eq!(world.objects[&51].data[62], 1);
        let route = &world.routing.routes[&259];
        assert_eq!(route.path.len(), 11);
        assert_eq!(route.path[..3], [[24, 664], [76, 656], [204, 606]]);
        assert_eq!(route.path[10], [408, 413]);
        assert_eq!(route.contexts.len(), 1);
        assert_eq!(
            (route.contexts[0].target, route.contexts[0].chosen),
            (51, 0)
        );
        assert!(world.routing.unknown_words.contains(&(259, 37)));
        let animator = &world.animators[&259];
        assert_eq!((animator.state, animator.arrival), (4, 1));
        assert_eq!(animator.motion.segment, 1);
        assert_eq!(animator.motion.progress.to_bits(), 0x3de9_8f51);
        assert_eq!(animator.destination[2].to_bits(), 0x3e57_5200);
        assert!(animator.undrawn);
        assert_eq!(digest(&format_16_bytes(world)), TICK_33);
        // The frame after tick 33 draws person 259 for the first time,
        // which unsets its animator's position and places it again on its
        // tile, facing its direction word: 0, where the turn had it at
        // 0.127 (the destination's direction too).
        interpreter.draw_frame(world, 1).unwrap();
        let animator = &world.animators[&259];
        assert!(!animator.undrawn);
        assert_eq!(animator.position[2].to_bits(), 0);
        assert_eq!(animator.destination[2].to_bits(), 0);
        // Ticks 34 to 261, with a frame after every 30th tick from 33 (63,
        // 93, ...), as the captures recorded.
        for tick in 34..=261 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
            if (tick - 33) % 30 == 0 {
                interpreter.draw_frame(world, 1).unwrap();
            }
            if tick == 36 {
                // The tick count is a multiple of 40: the end of the update
                // clears registry byte 0x12 (0x442521).
                assert_eq!(world.ticks % 40, 0);
                assert!(!world.neighbors.relationships_changed);
            }
            if tick == 232 {
                assert_eq!(digest(&format_16_bytes(world)), TICK_232);
                assert_eq!(world.action_serial, 0);
            }
            if tick == 233 {
                // Person 21 runs Find Best Interaction, which chooses menu 6
                // of object 132 and draws once from the lot's stream, and
                // Gosub Found Action, which starts it. The interaction's
                // tree goes to the object, in another room: the routing
                // between rooms chooses door 51, and the person starts the
                // door's tree (0x1009, 0x1010), which walks to it.
                assert_eq!(world.lot_rng.state(), 2_459_469_755);
                assert_eq!(world.action_serial, 1);
                let person = world.objects[&21].person.as_ref().unwrap();
                let action = &person.active;
                assert_eq!(
                    (action.uid, action.caller, action.target, action.icon),
                    (1, 21, 132, 132)
                );
                assert_eq!(
                    (action.table_index, action.priority, action.action),
                    (6, 2, 0x100e)
                );
                assert_eq!(
                    (action.attenuation.to_bits(), action.flags),
                    (0x3f19_999a, 0)
                );
                let uses: Vec<_> = person
                    .object_uses
                    .iter()
                    .map(|u| (u.target, u.stack_depth))
                    .collect();
                assert_eq!(uses, USES_233);
                assert_eq!(world.objects[&132].data[62], 1);
                assert_eq!(trees(world, 21), TREES_233);
            }
            if tick == 246 {
                // Person 21 stands at the door: its animator is in state 3
                // with arrival 2, and no longer walks.
                let animator = &world.animators[&21];
                assert_eq!((animator.state, animator.arrival), (3, 2));
                assert!(!animator.walking);
            }
            if tick == 255 {
                // It has gone through the door into room 4, which is dark
                // and has no lamp: the room is marked as knowing someone is
                // in it and waits to be counted again.
                assert_eq!(world.person_ticks[&21].room, 4);
                assert!(world.rooms.rooms[&4].occupied);
                assert_eq!(world.rooms.pending, 1);
            }
        }
        assert_eq!(world.ticks, before.ticks + 261);
        assert_eq!(trees(world, 21), TREES_261);
        let animator = &world.animators[&21];
        assert_eq!((animator.state, animator.arrival), (3, 2));
        assert_eq!(world.objects[&21].position, POSITION_261);
        assert_eq!(digest(&format_16_bytes(world)), TICK_261);
        assert_eq!(digest(&format_17_bytes(world)), TICK_261_17);
        // The walk's strides, worked out by posing each person's skeleton
        // with its walk clip, equal what the original's constructor stored
        // (animator +0x17c and +0x178, the same in the capture's updates
        // 1, 300 and 600).
        let strides = |id| interpreter.strides(world, id).unwrap().map(|f| f.to_bits());
        assert_eq!(strides(16), [0x40d8_93f8, 0x40bc_ad30]);
        assert_eq!(strides(18), [0x412c_5b86, 0x412a_0544]);
        assert_eq!(strides(21), [0x412c_5b86, 0x412a_0544]);
        // Ticks 262 to 333, with frames after ticks 273, 303 and 333.
        for tick in 262..=333 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
            if (tick - 33) % 30 == 0 {
                interpreter.draw_frame(world, 1).unwrap();
            }
            let animator = &world.animators[&21];
            let motion = &animator.motion;
            let fields = (
                animator.state,
                animator.arrival,
                animator.selection,
                animator.walking,
                motion.near_end,
                motion.finishing,
                motion.timer,
            );
            match tick {
                // Person 21 walks the last point of its path with data word
                // 9 clear: the foreground clip may not be interrupted and
                // has not finished, so it walks on without a timer.
                262 => assert_eq!(fields, (9, 1, 20, true, 1, 1, 0)),
                // It stops at the end of the path and turns on the spot.
                263 => assert_eq!(fields, (4, 1, 5, false, 1, 1, 0)),
                // At the end of its next path, within a stride of it with
                // no foreground clip, it sets the timer to stop.
                296 => assert_eq!(fields, (9, 1, 20, true, 1, 1, 4_437_050)),
                // The timer stops it there, and it turns: three eighths or
                // less, the clip of a quarter turn.
                297 => assert_eq!(fields, (4, -1, 7, true, 1, 0, 0)),
                // Turning clears the walking flag.
                298 => assert_eq!(fields, (4, -1, 7, false, 1, 0, 0)),
                // It stands, then plays a clip from its own table (Animate
                // Sim, source 0).
                321 => assert_eq!(fields, (3, 2, -1, false, 1, 0, 0)),
                322 => assert_eq!(fields, (0, 0, -1, false, 1, 0, 0)),
                _ => {}
            }
        }
        assert_eq!(world.ticks, before.ticks + 333);
        let old = without_saved_targets(world, &before);
        assert_eq!(digest(&format_17_bytes(&old)), TICK_333_17);
        assert_eq!(digest(&format_18_bytes(&old)), TICK_333_18);
        // Tick 334: person 16 looks towards person 259 (Look Towards, mode
        // 0, sets its person data words 41 to 45), and its head then
        // follows it (0x590768, 0x5904d2): it measures the heading from
        // the top of its head to the point in front of it, and to the top
        // of person 259's head, from the bones of both in their current
        // poses. The head fields equal the capture's update 334.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.ticks, before.ticks + 334);
        let head = world.animators[&16].head;
        let bits = |f: sims_core::F32| f.to_bits();
        assert_eq!(
            (
                bits(head.heading),
                bits(head.target_heading),
                bits(head.turn)
            ),
            (0x3cfd_e622, 0x3fa8_e863, 0)
        );
        assert_eq!(
            head.target.map(|t| t.map(bits)),
            Some([0x425a_088a, 0x40f0_d678, 0x42d0_f97e])
        );
        // The others' heads are as the load left them: angles 0, and the
        // target the save held (the leftover words 0x00fdf000), which no
        // measurement has written since.
        for id in [18, 21, 259] {
            let head = world.animators[&id].head;
            let saved = before.animators.get(&id).and_then(|a| a.head.target);
            assert_eq!(head.target, saved, "person {id}");
            assert_eq!(
                sims_sim::head::Head {
                    target: None,
                    ..head
                },
                sims_sim::head::Head::LOADED
            );
        }
        assert_eq!(
            digest(&format_18_bytes(&without_saved_targets(world, &before))),
            TICK_334_18
        );
        // Ticks 335 to 366, with a frame after tick 363.
        for tick in 335..=366 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
            if (tick - 33) % 30 == 0 {
                interpreter.draw_frame(world, 1).unwrap();
            }
            let bits = |f: sims_core::F32| f.to_bits();
            match tick {
                // Person 18 starts its walk with clip 0x13 (state 6,
                // 0x58e125): its destination is one clip's distance ahead,
                // and at phase 0 it has not moved yet.
                335 => {
                    let a = &world.animators[&18];
                    assert_eq!((a.state, a.selection, a.walking), (6, 0x13, false));
                    assert_eq!(
                        a.position[..2].iter().map(|&f| bits(f)).collect::<Vec<_>>(),
                        [0x43dc_0000, 0x43cc_0000]
                    );
                    assert_eq!(bits(a.destination[0]), 0x43d7_ad0d);
                }
                // Person 16 looks at person 259 standing on a sloped
                // tile: the target's height comes from the tile's corners
                // (0x478dfe), as in the capture's update 357.
                357 => assert_eq!(
                    world.animators[&16].head.target.map(|t| t.map(bits)),
                    Some([0x4266_6ec9, 0x40f7_8106, 0x42cb_1aba])
                ),
                _ => {}
            }
        }
        assert_eq!(world.ticks, before.ticks + 366);
        assert_eq!(
            digest(&format_18_bytes(&without_saved_targets(world, &before))),
            TICK_366_18
        );
        // Tick 367: person 18's route to a slot finds no way, because
        // person 21 stands in it. Step 6 tries again, then finds person 21
        // in the way (0x45ba28) and asks it to move (0x45bf2e): a marker
        // (260) is made where person 21 stands and person 21 is given
        // action 4, to go to the marker's move slot. The slot search draws
        // 72 times from the lot's stream (0x483b02). Step 14 then plays
        // "route ask to move animation" with person 21 as the stack
        // object.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.ticks, before.ticks + 367);
        assert_eq!(world.lot_rng.state(), 689_947_733);
        assert_eq!(world.action_serial, 4);
        assert_eq!(world.objects[&260].guid, 0x7c4);
        let asked = &world.objects[&21].person.as_ref().unwrap().queue;
        assert_eq!(
            asked
                .iter()
                .map(|a| (a.uid, a.caller, a.target, a.table_index, a.priority))
                .collect::<Vec<_>>(),
            [(4, 21, 260, 3, 2)]
        );
        let context = world.routing.routes[&18].contexts.last().unwrap();
        assert_eq!((context.objects[1], context.action), (21, 4));
        assert!(world.routing.slots.contains_key(&(260, 0)));
        assert_eq!(
            digest(&format_19_bytes(&without_saved_targets(world, &before))),
            TICK_367_19
        );
        // Tick 368: person 21 takes a book from the bookcase (object 132),
        // whose tree puts on the accessory "suit-book101" (Change
        // Suit/Accessory, opcode 6). The capture shows one accessory on
        // person 21 from update 368 on.
        for tick in 368..=408 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
            if tick == 368 {
                let worn = &world.objects[&21].person.as_ref().unwrap().accessories;
                assert_eq!(
                    worn.iter()
                        .map(|a| (a.name.as_str(), a.binding.as_str()))
                        .collect::<Vec<_>>(),
                    [("suit-book101", "")]
                );
            }
        }
        assert_eq!(world.ticks, before.ticks + 408);
        assert_eq!(
            digest(&format_19_bytes(&without_saved_targets(world, &before))),
            TICK_408_19
        );
        // Person 259, made at run time, heads the registration list but
        // ends the person vector.
        assert_eq!(world.people, [21, 18, 16, 259]);
        assert_eq!(world.order[1], 259);
        // Tick 409: person 18's waiting tree looks round the people in the
        // vector (Set To Next mode 1), and looks at person 259.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.objects[&18].person.as_ref().unwrap().data[41], 259);
        for _ in 410..=416 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(
            digest(&format_20_bytes(&without_saved_targets(world, &before))),
            TICK_416_20
        );
        // Tick 417: person 21's tree 0x1014 of the bookcase finds the best
        // object for function 8 (Find Best Object for Function, opcode
        // 14): object 174, the stack object the capture shows. The tree
        // then plays a clip on the carry slot (Animate Sim, flag 0x10),
        // which repeats there, and takes the true branch to node 7: Run
        // Functional Tree (opcode 20) runs object 174's action (tree 8215),
        // which runs trees 4105 and 4112 of object 52. The
        // capture shows the same frames and object uses after the tick.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.ticks, before.ticks + 417);
        let a = &world.animators[&21];
        let carry = a.carry.as_ref().unwrap();
        assert_eq!((carry.mode, carry.priority), (1, 10));
        assert_eq!((a.carry_mode, a.carry_selection), (6, -1));
        let person = &world.objects[&21];
        assert_eq!(
            person.stack[6..]
                .iter()
                .map(|f| (f.tree, f.node, f.stack_object))
                .collect::<Vec<_>>(),
            [(8215, 2, 174), (4105, 1, 52), (4112, 5, 52)]
        );
        assert_eq!(
            person
                .person
                .as_ref()
                .unwrap()
                .object_uses
                .iter()
                .map(|u| (u.target, u.stack_depth))
                .collect::<Vec<_>>(),
            [(132, 5), (174, 7), (52, 8)]
        );
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_417
        );
        // Tick 418: person 21's tree 4113 of object 52 routes to the
        // door's slot with two people in the way, walked in the order of
        // the person vector (0x45bb04). The route goes through, and the
        // walk goes on to door 92, whose trees 4105 and 4112 run as in the
        // capture.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(
            world.objects[&21].stack[6..]
                .iter()
                .map(|f| (f.tree, f.node, f.stack_object))
                .collect::<Vec<_>>(),
            [(8215, 2, 174), (4105, 1, 92), (4112, 6, 92)]
        );
        for _ in 419..=436 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 436);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_436
        );
        // Tick 437: person 16's animator finds its next step blocked, and
        // its route ends blocked (+0x188 = 3, 0x58f682), as the capture
        // shows.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.animators[&16].arrival, 3);
        // Tick 438: the route stops short (step 10) and tries again (step
        // 6), finds no way and gives up (step 16) with the result the
        // planning left in the context, 13 (its refusals); the walk goes
        // on to door 87, as in the capture.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        let person = &world.objects[&16];
        assert_eq!(person.person.as_ref().unwrap().data[62], 13);
        assert_eq!(
            person.stack[person.stack.len() - 2..]
                .iter()
                .map(|f| (f.tree, f.node, f.stack_object))
                .collect::<Vec<_>>(),
            [(4105, 1, 87), (4112, 5, 87)]
        );
        for _ in 439..=466 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 466);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_466
        );
        // Tick 467: person 21's tree 0x1017 looks for a door beside door
        // 93 with Get Direction To (opcode 12). The direction from 93 to
        // object 126, in the native order (+0xf4 first), is 0, not the 6
        // it looks for, so the scan runs out and tree 0x100a draws a
        // Random Number of 2 (0x451ed8): one draw from the lot's stream,
        // as the capture's stream shows.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.lot_rng.state(), 3_991_923_174);
        for _ in 468..=583 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 583);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_583
        );
        // Tick 584: person 18's tree 0x1011 runs Snap (opcode 46) to the
        // routing slot of object 207, one level up, and stands where 207
        // stands, as in the capture.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert_eq!(world.objects[&18].position, [360, 376, 2]);
        assert_eq!(world.objects[&18].data[29], 1025);
        for _ in 585..=608 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 608);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_608
        );
        // Tick 609: object 260, on a tile of the lot, removes itself
        // (Remove Object Instance): it leaves the lot through the
        // placement and is queued.
        assert_eq!(world.objects[&260].position, [408, 408, 1]);
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        assert!(
            world
                .objects
                .get(&260)
                .is_none_or(|o| o.position == [-16, -16, 1]),
            "object 260 is still on the lot"
        );
        // Tick 672: person 21's first, unbounded search finds no path, and
        // In the Way asks person 16 to move, whose slot search keeps a
        // random choice of its places.
        for _ in 610..=690 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        // Tick 691: person 18 routes in a room upstairs (room 1025).
        for _ in 691..=752 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        // Tick 753: person 21 carries something, and its carry layer moves
        // no bone its head reads. Tick 798: Set Motive Change.
        for _ in 753..=871 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 871);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_871
        );
        // Tick 872: object 121, a trash can, clears its headline.
        for _ in 872..=877 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 877);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_877
        );
        // Tick 878: the hour turns to 7:00. The save already holds day as
        // the time of day (global 4 is 0 at 6:30), so nothing more happens:
        // no room is marked and the lawn, though global 36 lets it, does not
        // grow. The capture holds the same two globals.
        assert_eq!((world.globals[4], world.globals[36]), (0, 1));
        for _ in 878..=900 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 900);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_900
        );
        // Tick 901: object 8 reads job data. The capture drew a frame
        // after it, which counts the rooms waiting since earlier changes
        // (rooms 0, 1, 3 and 4 here); in tick 902 person 16's room motive
        // follows.
        interpreter.lot_update(world, &tuning, &mut player).unwrap();
        interpreter.draw_frame(world, 1).unwrap();
        for _ in 902..=991 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 991);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_991
        );
        // Tick 992: object 21 snaps into a slot of object 174: its
        // routing slot 0, the second entry of its SLOT chunk, which puts
        // it into the object's container slot. The fifth capture ends
        // after tick 1000.
        for _ in 992..=1000 {
            interpreter.lot_update(world, &tuning, &mut player).unwrap();
        }
        assert_eq!(world.ticks, before.ticks + 1000);
        assert_eq!(
            digest(&format_21_bytes(&without_saved_targets(world, &before))),
            TICK_1000
        );
    });
}
