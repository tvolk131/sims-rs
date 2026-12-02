//! Play mode's forced removals: cleanup faults, and multipart and dynamic
//! groups.

use super::*;

#[test]
fn play_mode_catches_missing_object_in_removal_cleanup_while_strict_mode_fails() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::{Interaction, ObjectUse, Relationship};

    // Give the lamp a Reset (function 3) tree that runs Set To Next mode 9
    // (opcode 31, byte 3 = 9) with local 0 pointing to missing object 383,
    // raising `Trap::native(10, "Set To Next reference object is missing")` (0x0a)
    // during `end_of_update` -> `remove_now` -> `delete_one` -> `reset`.
    let make_fx = || {
        let mut fx = lot(sleeper());
        fx.add(
            LAMP_FILE,
            4097,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 383, 1),
                ins(31, RETURN_TRUE, RETURN_FALSE, [0, 0, 0, 0, 9, 0, 0, 0]),
            ]),
        );
        let callbacks = [0, 4096, 0, 4097].map(|action| ObjectFunction {
            condition: 0,
            action,
        });
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .callbacks
            .insert(128, callbacks.to_vec());
        // Prepare the lamp off-lot and queued for removal.
        let lamp = fx.lamp_mut();
        lamp.set_countdown(5);
        lamp.data[2] = 0;
        lamp.slots.truncate(1);
        lamp.position = [-16, -16, 1];
        // Attach a relationship, a queued action, an object use, and a route
        // targeting the lamp on SIM so we can verify zero dangling references
        // after Play Mode force-removes it.
        fx.sim_mut().relationships.push(Relationship {
            present: 1,
            target: i32::from(LAMP),
            values: vec![10],
        });
        let sim_person = fx.sim_mut().person.as_mut().unwrap();
        let mut action = sim_person.last.clone();
        action.target = LAMP as i16;
        action.icon = LAMP as i16;
        action.uid = 77;
        sim_person.queue.push(action.clone());
        sim_person.last = Interaction {
            target: LAMP as i16,
            icon: LAMP as i16,
            ..action
        };
        sim_person.object_uses.push(ObjectUse {
            target: LAMP as i16,
            stack_depth: 1,
            unknown: 0,
        });
        fx.world.routing.routes.insert(
            SIM,
            sims_sim::route::Route {
                contexts: vec![sims_sim::route::Context {
                    candidates: Vec::new(),
                    slot: sims_sim::route::RouteSlot {
                        offset: [0; 3],
                        number: 1,
                        standing: 0,
                        sitting: 0,
                        ground: 0,
                        flags: 0,
                        snap_target: 0,
                        proximity: [0; 3],
                        gradient: 0,
                        facing: 0,
                        resolution: 0,
                    },
                    target: LAMP,
                    person: SIM,
                    chosen: -1,
                    best: -1,
                    word_58: 0,
                    time: 0,
                    saved: [0; 2],
                    word_68: 0,
                    start: [0; 3],
                    byte_78: false,
                    objects: [0; 2],
                    byte_84: false,
                    result: 0,
                    word_8c: 0,
                    byte_8e: false,
                    word_94: 0,
                    limit: 0x30,
                    action: 0,
                }],
                ..Default::default()
            },
        );
        fx.world.removals = vec![LAMP];
        fx
    };

    // Strict Mode still fails loudly with native error 0x0a.
    let mut strict = make_fx();
    // Clear object_uses on strict fixture so drop_references doesn't fail on
    // person reset before reaching the lamp's Reset tree.
    strict
        .sim_mut()
        .person
        .as_mut()
        .unwrap()
        .object_uses
        .clear();
    let strict_err = update(&mut strict, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(
            strict_err,
            TickError::Fault(ref f) if f.trap.code() == Some(10)
        ),
        "strict mode must fail with native error 0x0a: {strict_err:?}"
    );

    // Play Mode catches the 0x0a fault in `update.errors`, force-removes the
    // queued object cleanly, leaves zero dangling references, and keeps ticking.
    let mut played = make_fx();
    played
        .sim_mut()
        .person
        .as_mut()
        .unwrap()
        .object_uses
        .clear();
    let mut play = Play::default();
    let u1 = play_update(&mut played, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1, "{:?}", u1.errors);
    assert_eq!(u1.errors[0].object, LAMP);
    assert!(!u1.errors[0].in_thread);
    assert_eq!(u1.errors[0].fault.trap.code(), Some(10));
    assert!(!played.world.objects.contains_key(&LAMP));
    assert!(!played.world.order.contains(&LAMP));
    assert!(played.world.removals.is_empty());
    let sim = &played.world.objects[&SIM];
    assert!(sim.relationships.is_empty());
    let person = sim.person.as_ref().unwrap();
    assert!(person.queue.is_empty());
    assert!(person.object_uses.is_empty());
    assert_eq!(person.last.target, 0);
    assert_eq!(
        played.world.routing.routes[&SIM].contexts[0].target,
        u16::MAX
    );

    // Subsequent ticks continue cleanly with zero errors.
    let u2 = play_update(&mut played, &mut play);
    assert!(u2.full && u2.errors.is_empty());
    assert_eq!(played.world.ticks, 3);
}

#[test]
fn play_mode_force_removes_faulting_multipart_group_and_preserves_indicators() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::{Multipart, Slot};

    let mut fx = lot(sleeper());
    // Reset tree triggers explicit error branch (253) during deletion.
    fx.add(LAMP_FILE, 4097, tree(vec![ins(2, ERROR, ERROR, [0; 8])]));
    let callbacks = [0, 4096, 0, 4097].map(|action| ObjectFunction {
        condition: 0,
        action,
    });
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .insert(128, callbacks.to_vec());

    // Build a 2-tile object (LAMP lead + partner 90) plus a held child (91)
    // and a protected indicator (383) sitting in a slot.
    let mut partner = fx.lamp().clone();
    partner.id = 90;
    partner.position = [-16, -16, 1];
    partner.data[2] = 0;
    partner.slots.truncate(1);
    partner.multipart = Some(Box::new(Multipart {
        parent: LAMP as i16,
        group: [1, 0, 0],
        offset: [1, 0, 0],
    }));
    let mut child = fx.lamp().clone();
    child.id = 91;
    child.position = [-16, -16, 1];
    child.data[2] = LAMP as i16;
    child.slots.truncate(1);
    let mut indicator = fx.lamp().clone();
    indicator.id = 383;
    indicator.guid = sims_vm::INDICATORS[0];
    indicator.position = [-16, -16, 1];
    indicator.data[2] = LAMP as i16;
    indicator.slots.truncate(1);

    fx.world.objects.insert(90, partner);
    fx.world.objects.insert(91, child);
    fx.world.objects.insert(383, indicator);
    fx.world.order.extend([90, 91, 383]);
    fx.world.next_parts.insert(LAMP, 90);
    fx.world.indicators = [383, 0];

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.position = [-16, -16, 1];
    lamp.data[2] = 0;
    lamp.multipart = Some(Box::new(Multipart {
        parent: 0,
        group: [0, 0, 0],
        offset: [0, 0, 0],
    }));
    lamp.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: 91,
        },
        Slot {
            unknown: 0,
            object: 383,
        },
    ];
    fx.world.removals = vec![LAMP];

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1);
    // Lead, partner tile, and regular held child are all gone; indicator 383 survives!
    assert!(!fx.world.objects.contains_key(&LAMP));
    assert!(!fx.world.objects.contains_key(&90));
    assert!(!fx.world.objects.contains_key(&91));
    assert!(!fx.world.next_parts.contains_key(&LAMP));
    assert!(fx.world.objects.contains_key(&383));
    assert_eq!(fx.world.indicators[0], 383);
    assert_eq!(fx.world.objects[&383].data[2], 0);
    // Each object the recovery deleted is a deletion the interface hears
    // of (0x87), once, and the indicator it kept is not.
    assert_eq!(
        u1.ui_effects,
        [LAMP, 90, 91].map(|object| UiEffectEvent::Removed { object })
    );
    // Next tick runs cleanly.
    let u2 = play_update(&mut fx, &mut play);
    assert!(u2.full && u2.errors.is_empty());
}

/// A star marker held by an object that Play Mode force-removes is parked
/// off the lot and goes back to the available star pool, as a star taken
/// off a head does (0x4481eb), not left in the in-use pool: a stale in-use
/// entry would also make the next refill two stars instead of four
/// (0x446356).
#[test]
fn play_mode_force_removal_returns_a_held_star_to_the_pool() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::Slot;

    const STAR_MARKER: u32 = 0xE933_7020;
    const STAR: u16 = 383;
    let mut fx = lot(sleeper());
    // Reset tree triggers explicit error branch (253) during deletion.
    fx.add(LAMP_FILE, 4097, tree(vec![ins(2, ERROR, ERROR, [0; 8])]));
    let callbacks = [0, 4096, 0, 4097].map(|action| ObjectFunction {
        condition: 0,
        action,
    });
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .insert(128, callbacks.to_vec());

    let mut star = fx.lamp().clone();
    star.id = STAR;
    star.guid = STAR_MARKER;
    star.position = [-16, -16, 1];
    star.data[2] = LAMP as i16;
    star.slots.truncate(1);
    fx.world.objects.insert(STAR, star);
    fx.world.order.push(STAR);
    fx.world.indicator_queues.stars_in_use = vec![STAR];
    fx.world.indicator_queues.available_stars = vec![7];

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.slots = vec![
        Slot {
            unknown: 0,
            object: 0,
        },
        Slot {
            unknown: 0,
            object: STAR as i16,
        },
    ];
    fx.world.removals = vec![LAMP];

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1, "the lamp is force-removed");
    assert!(!fx.world.objects.contains_key(&LAMP));
    assert!(fx.world.objects.contains_key(&STAR));
    assert_eq!(fx.world.objects[&STAR].data[2], 0);
    assert!(fx.world.indicator_queues.stars_in_use.is_empty());
    assert_eq!(fx.world.indicator_queues.available_stars, vec![7, STAR]);
}

#[test]
fn play_mode_survives_partial_pass_person_removal_and_dialog_owner_removal() {
    // 1. Partial-pass `+0x109` person removal deferral.
    let make_partial_person_fx = || {
        let mut fx = lot(sleeper());
        // Global 17 (PAUSED) = 1 forces a partial pass.
        fx.world.globals[17] = 1;
        fx.world.removals = vec![SIM];
        fx
    };
    let mut strict = make_partial_person_fx();
    let strict_err = update(&mut strict, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(strict_err, TickError::Unsupported(ref msg) if msg.contains("+0x109")),
        "strict mode must reject queued person after partial pass: {strict_err:?}"
    );

    let mut played = make_partial_person_fx();
    let mut play = Play::default();
    // Tick 1 (partial pass): Play Mode defers SIM's removal without halting.
    let u1 = play_update(&mut played, &mut play);
    assert!(!u1.full);
    assert!(u1.errors.is_empty());
    assert_eq!(played.world.removals, vec![SIM]);
    assert!(played.world.objects.contains_key(&SIM));

    // Tick 2 (unpaused full pass): SIM ticks without tripping the strict +0x109
    // check on `taken_off`, and is then removed at `end_of_update` (force-removed
    // if rooms aren't built on this minimal synthetic lot) without halting!
    played.world.globals[17] = 0;
    let u2 = play_update(&mut played, &mut play);
    assert!(u2.full);
    assert_eq!(u2.removed, vec![SIM]);
    assert!(!played.world.objects.contains_key(&SIM));
    assert!(played.world.removals.is_empty());

    // Tick 3 continues cleanly.
    let u3 = play_update(&mut played, &mut play);
    assert!(u3.full && u3.errors.is_empty());

    // 2. Dialog-owning object removal.
    let make_dialog_owner_fx = || {
        let mut fx = lot(sleeper());
        let lamp = fx.lamp_mut();
        lamp.set_countdown(5);
        lamp.data[2] = 0;
        lamp.slots.truncate(1);
        lamp.position = [-16, -16, 1];
        fx.world.dialogs.records.push(Dialog {
            caller: LAMP,
            operands: dialog(0, 0),
            status: 1, // SHOWN
        });
        fx.world.removals = vec![LAMP];
        fx
    };
    let mut strict_dlg = make_dialog_owner_fx();
    let strict_dlg_err = update(&mut strict_dlg, &mut answers(&[])).unwrap_err();
    assert!(
        matches!(strict_dlg_err, TickError::Unsupported(ref msg) if msg.contains("owns a dialog")),
        "strict mode must reject dialog-owning removal: {strict_dlg_err:?}"
    );

    let mut played_dlg = make_dialog_owner_fx();
    let mut play_dlg = Play::default();
    let u_dlg = play_update(&mut played_dlg, &mut play_dlg);
    assert!(u_dlg.full);
    assert!(u_dlg.errors.is_empty());
    assert_eq!(u_dlg.removed, vec![LAMP]);
    assert!(!played_dlg.world.objects.contains_key(&LAMP));
    assert!(played_dlg.world.dialogs.records.is_empty());
    let u_next = play_update(&mut played_dlg, &mut play_dlg);
    assert!(u_next.full && u_next.errors.is_empty());
}

#[test]
fn play_mode_catches_dynamic_group_leave_group_fault_and_removes_tile() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::Multipart;

    let make_dyn_fx = || {
        let mut fx = lot(sleeper());
        fx.world.size = 64;
        let empty_grid = || sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 2,
            encoding: 0,
            data: vec![0; 64 * 64 * 2],
        };
        fx.world.arrays.insert(3, empty_grid());
        fx.world.arrays.insert(103, empty_grid());
        fx.world.rooms.map = [vec![0; 64 * 64], vec![0; 64 * 64]];
        fx.world.rooms.rooms.insert(
            0,
            sims_sim::rooms::Room {
                outdoors: true,
                ..Default::default()
            },
        );
        // Give LAMP a definition with word[10] != 0 (multi-tile group), a
        // catalog master OBJD (word[11] == -1), and a faulting callback
        // function 8 (DYNAMIC_GROUP).
        let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
        lib.definitions.get_mut(&128).unwrap()[10] = 1;
        let mut master_def = lib.definitions[&128];
        master_def[11] = -1;
        lib.definitions.insert(129, master_def);
        lib.definition_order.push(129);
        fx.add(LAMP_FILE, 4098, tree(vec![ins(2, ERROR, ERROR, [0; 8])]));
        let mut callbacks = vec![
            ObjectFunction {
                condition: 0,
                action: 0,
            };
            9
        ];
        callbacks[1].action = 4096;
        callbacks[8].action = 4098;
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .callbacks
            .insert(128, callbacks);

        let mut partner = fx.lamp().clone();
        partner.id = 90;
        partner.position = [32, 32, 1];
        partner.data[2] = 0;
        partner.slots.truncate(1);
        partner.multipart = Some(Box::new(Multipart {
            parent: LAMP as i16,
            group: [1, 0, 0],
            offset: [1, 0, 0],
        }));
        fx.world.objects.insert(90, partner);
        fx.world.order.push(90);
        fx.world.next_parts.insert(LAMP, 90);

        let lamp = fx.lamp_mut();
        lamp.set_countdown(5);
        lamp.position = [-16, -16, 1];
        lamp.data[2] = 0;
        lamp.slots.truncate(1);
        lamp.multipart = Some(Box::new(Multipart {
            parent: 0,
            group: [0, 0, 0],
            offset: [0, 0, 0],
        }));
        fx.world.removals = vec![LAMP];
        fx
    };

    // Strict Mode fails when `leave_group` -> `find_neighbours(90)` runs the
    // faulting DYNAMIC_GROUP callback on partner 90.
    let mut strict = make_dyn_fx();
    assert!(update(&mut strict, &mut answers(&[])).is_err());

    // Play Mode catches the `leave_group` fault (recorded as Recovery::Reset
    // because LAMP is unlinked and then removed normally), does not delete
    // surviving partner tile 90, removes LAMP, and keeps ticking!
    let mut played = make_dyn_fx();
    let mut play = Play::default();
    let u1 = play_update(&mut played, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1);
    assert_eq!(u1.errors[0].recovery, Recovery::Reset);
    assert!(!played.world.objects.contains_key(&LAMP));
    assert!(played.world.objects.contains_key(&90));
    assert_eq!(
        played.world.objects[&90].multipart.as_ref().unwrap().parent,
        0
    );
    let u2 = play_update(&mut played, &mut play);
    assert!(u2.full && u2.errors.is_empty());
}

#[test]
fn play_mode_forced_removal_preserves_promoted_tile_neighbor_after_move_tree_fault() {
    use sims_formats::saved_objects::Slot;

    let mut fx = lot(sleeper());
    // Give LAMP's definition a non-zero inset (word 24 = 4) so `move_tree`
    // rejects diagonal facing 1 (`sims_vm::TrapKind::Unsupported`) AFTER `take_off_one` has
    // already promoted slot-0 neighbor `B` to the grid head of tile (2, 3, 1)!
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .definitions
        .get_mut(&128)
        .unwrap()[24] = 4;

    // Make sure the lot has an object grid (array 3, 64*64*2 bytes) and rooms.
    fx.world.size = 64;
    let empty_grid = || sims_formats::lot::Array {
        width: 64,
        height: 64,
        stride: 2,
        encoding: 0,
        data: vec![0; 64 * 64 * 2],
    };
    fx.world.arrays.insert(3, empty_grid());
    fx.world.arrays.insert(103, empty_grid());
    // Ensure room_at(OFF_LOT) succeeds so `move_tree` reaches `footprint` and
    // faults on diagonal facing with insets (after `relink` promoted `B`).
    fx.world.rooms.map = [vec![0; 64 * 64], vec![0; 64 * 64]];
    fx.world.rooms.rooms.insert(
        0,
        sims_sim::rooms::Room {
            outdoors: true,
            ..Default::default()
        },
    );

    let tile_pos = [2 * 16 + 8, 3 * 16 + 8, 1];
    let cell = ((2 * 64 + 3) * 2) as usize;
    let b_id = 90u16;
    let mut b = fx.lamp().clone();
    b.id = b_id;
    b.position = tile_pos;
    b.data[1] = 0; // valid cardinal facing
    b.data[2] = 0;
    b.data[3] = -1;
    b.data[14] = 0; // slot 0 behind LAMP
    b.data[26] = LAMP as i16;
    b.slots = vec![Slot {
        unknown: 0,
        object: 0,
    }];
    b.set_countdown(5);
    fx.world.objects.insert(b_id, b);
    fx.world.order.push(b_id);

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.position = tile_pos;
    lamp.data[1] = 10; // facing > 9 -> `footprint` faults with insets after B is promoted!
    lamp.data[2] = 0;
    lamp.data[3] = -1;
    lamp.data[14] = -1;
    lamp.data[26] = 0;
    lamp.slots = vec![Slot {
        unknown: 0,
        object: b_id as i16,
    }];
    // Grid cell (2, 3, 1) holds LAMP as head, with B behind it in slot 0.
    fx.world.arrays.get_mut(&3).unwrap().data[cell..cell + 2].copy_from_slice(&LAMP.to_le_bytes());
    fx.world.removals = vec![LAMP];

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1);
    assert_eq!(u1.errors[0].recovery, Recovery::Parked(None));
    assert!(!fx.world.objects.contains_key(&LAMP));
    assert!(fx.world.objects.contains_key(&b_id));
    // Crucial: B was promoted to the grid cell by `take_off_one`'s `relink`
    // before `move_tree` faulted, and `force_remove_object` MUST NOT erase B!
    let head_bytes: [u8; 2] = fx.world.arrays[&3].data[cell..cell + 2].try_into().unwrap();
    assert_eq!(
        u16::from_le_bytes(head_bytes),
        b_id,
        "surviving neighbor {b_id} must remain grid head after forced removal of {LAMP}"
    );
    assert_eq!(fx.world.objects[&b_id].data[26], 0);
    assert_eq!(fx.world.objects[&b_id].data[14], -1);
}

#[test]
fn play_mode_failed_dynamic_unlink_repairs_surviving_tiles_when_intermediate_missing() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::Multipart;

    let mut fx = lot(sleeper());
    fx.world.size = 64;
    let empty_grid = || sims_formats::lot::Array {
        width: 64,
        height: 64,
        stride: 2,
        encoding: 0,
        data: vec![0; 64 * 64 * 2],
    };
    fx.world.arrays.insert(3, empty_grid());
    fx.world.arrays.insert(103, empty_grid());
    fx.world.rooms.map = [vec![0; 64 * 64], vec![0; 64 * 64]];
    fx.world.rooms.rooms.insert(
        0,
        sims_sim::rooms::Room {
            outdoors: true,
            ..Default::default()
        },
    );
    let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    lib.definitions.get_mut(&128).unwrap()[10] = 1;
    let mut master_def = lib.definitions[&128];
    master_def[11] = -1;
    lib.definitions.insert(129, master_def);
    lib.definition_order.push(129);
    let mut callbacks = vec![
        ObjectFunction {
            condition: 0,
            action: 0,
        };
        9
    ];
    callbacks[1].action = 4096;
    callbacks[8].action = 4096; // valid DYNAMIC_GROUP callback
    lib.callbacks.insert(128, callbacks);

    // Damaged chain: LAMP (A) -> 91 (B, MISSING!) -> 92 (C, live with C.parent = LAMP).
    let mut c = fx.lamp().clone();
    c.id = 92;
    c.position = [-16, -16, 1];
    c.data[2] = 0;
    c.slots.truncate(1);
    c.set_countdown(5);
    c.multipart = Some(Box::new(Multipart {
        parent: LAMP as i16,
        group: [2, 0, 0],
        offset: [2, 0, 0],
    }));
    fx.world.objects.insert(92, c);
    fx.world.order.push(92);
    fx.world.next_parts.insert(LAMP, 91);
    fx.world.next_parts.insert(91, 92);

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.position = [-16, -16, 1];
    lamp.data[2] = 0;
    lamp.slots.truncate(1);
    lamp.multipart = Some(Box::new(Multipart {
        parent: 0,
        group: [0, 0, 0],
        offset: [0, 0, 0],
    }));
    fx.world.removals = vec![LAMP];

    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert_eq!(u1.errors.len(), 1);
    assert_eq!(u1.errors[0].recovery, Recovery::Reset);
    assert!(!fx.world.objects.contains_key(&LAMP));
    assert!(fx.world.objects.contains_key(&92));
    // B -> C must be cleaned out and C promoted to standalone lead (`parent == 0`).
    assert!(!fx.world.next_parts.contains_key(&91));
    assert!(!fx.world.next_parts.contains_key(&LAMP));
    assert_eq!(fx.world.objects[&92].multipart.as_ref().unwrap().parent, 0);
    let u2 = play_update(&mut fx, &mut play);
    assert!(u2.full && u2.errors.is_empty());
}

#[test]
fn play_mode_cyclic_adjacent_tile_does_not_hang_dynamic_group_removal() {
    use sims_formats::execution::ObjectFunction;
    use sims_formats::saved_objects::{Multipart, Slot};

    let mut fx = lot(sleeper());
    fx.world.size = 64;
    fx.world.arrays.insert(
        3,
        sims_formats::lot::Array {
            width: 64,
            height: 64,
            stride: 2,
            encoding: 0,
            data: vec![0; 64 * 64 * 2],
        },
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .definitions
        .get_mut(&128)
        .unwrap()[10] = 1;
    let mut callbacks = vec![
        ObjectFunction {
            condition: 0,
            action: 0,
        };
        9
    ];
    callbacks[1].action = 4096;
    callbacks[8].action = 4096;
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .callbacks
        .insert(128, callbacks);

    // Put surviving dynamic-group partner 90 on tile (4, 4, 1) and two
    // cyclically-linked objects (95 <-> 96 in slot 0) on adjacent tile (4, 3, 1).
    let mut partner = fx.lamp().clone();
    partner.id = 90;
    partner.position = [4 * 16 + 8, 4 * 16 + 8, 1];
    partner.data[1] = 0;
    partner.data[2] = 0;
    partner.data[14] = -1;
    partner.data[26] = 0;
    partner.slots = vec![Slot {
        unknown: 0,
        object: 0,
    }];
    partner.set_countdown(5);
    partner.multipart = Some(Box::new(Multipart {
        parent: LAMP as i16,
        group: [1, 0, 0],
        offset: [1, 0, 0],
    }));
    let mut x = fx.lamp().clone();
    x.id = 95;
    x.position = [4 * 16 + 8, 3 * 16 + 8, 1];
    x.data[14] = -1;
    x.data[26] = 0;
    x.slots = vec![Slot {
        unknown: 0,
        object: 96,
    }];
    x.set_countdown(5);
    let mut y = fx.lamp().clone();
    y.id = 96;
    y.position = [4 * 16 + 8, 3 * 16 + 8, 1];
    y.data[14] = 0;
    y.data[26] = 95;
    y.slots = vec![Slot {
        unknown: 0,
        object: 95,
    }];
    y.set_countdown(5);

    fx.world.objects.insert(90, partner);
    fx.world.objects.insert(95, x);
    fx.world.objects.insert(96, y);
    fx.world.order.extend([90, 95, 96]);
    fx.world.next_parts.insert(LAMP, 90);
    let adj_cell = ((4 * 64 + 3) * 2) as usize;
    fx.world.arrays.get_mut(&3).unwrap().data[adj_cell..adj_cell + 2]
        .copy_from_slice(&95u16.to_le_bytes());

    let lamp = fx.lamp_mut();
    lamp.set_countdown(5);
    lamp.position = [-16, -16, 1];
    lamp.data[2] = 0;
    lamp.slots.truncate(1);
    lamp.multipart = Some(Box::new(Multipart {
        parent: 0,
        group: [0, 0, 0],
        offset: [0, 0, 0],
    }));
    fx.world.removals = vec![LAMP];

    // Must terminate immediately (no infinite loop!) and catch the cycle fault.
    let mut play = Play::default();
    let u1 = play_update(&mut fx, &mut play);
    assert!(u1.full);
    assert_eq!(u1.removed, vec![LAMP]);
    assert!(
        u1.errors.iter().any(|e| matches!(e.fault.trap.kind(), sims_vm::TrapKind::Invalid(msg) if msg.contains("loop")
        ) && e.recovery == Recovery::Reset),
        "expected cycle sims_vm::TrapKind::Invalid with Recovery::Reset, got {:?}",
        u1.errors
    );
    assert!(!fx.world.objects.contains_key(&LAMP));
}
