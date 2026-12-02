//! Mode 0's fallthrough into mode 1, `BMP_` 2002 caching, off-lot fallback
//! renders and the shared writeback.

use super::*;

#[test]
fn mode_0_falls_through_to_mode_1_and_builds_neighbors_portrait_once() {
    // Both mode 0 (0x44ad3f -> fallthrough to 0x44ad61) and mode 1 (0x44ad61)
    // run 0x47689c -> 0x4e92a8, regardless of whether flag bit 0 is 0 or 1,
    // and on both non-person (LAMP) and person (SIM) callers. Without BMP_
    // 2002 on the widget's file, 0x4e92a8 falls through to 0x4e938c (0x4e8c5d).
    for (mode, flags, caller, file) in [
        (0u8, 1u8, LAMP, LAMP_FILE),
        (0, 0, SIM, SIM_FILE),
        (1, 1, LAMP, LAMP_FILE),
        (1, 0, SIM, SIM_FILE),
    ] {
        let (mut fx, _, record) = visitors();
        let before_objects = fx.world.objects.clone();
        assert_eq!(
            run_ui_effect(&mut fx, caller, file, mode, scope::LITERAL, record, flags),
            Ok(true),
            "mode {mode} flags {flags} caller {caller}"
        );
        assert_eq!(
            fx.world.portraits,
            [WIDGET].into(),
            "mode {mode} flags {flags}"
        );
        assert!(
            fx.world.skeleton_files.contains("widget.bcf"),
            "mode {mode} flags {flags}: temporary person should have read its skeleton"
        );
        assert_eq!(
            fx.world.objects.keys().collect::<Vec<_>>(),
            before_objects.keys().collect::<Vec<_>>(),
            "mode {mode} flags {flags}: temporary person should be removed"
        );

        // A second call finds the portrait already cached and changes nothing
        // (no CRT RNG draw or rebuild).
        let after_first = hash_without_frames(&fx.world);
        assert_eq!(
            run_ui_effect(&mut fx, caller, file, mode, scope::LITERAL, record, flags),
            Ok(true),
            "second call mode {mode}"
        );
        assert_eq!(hash_without_frames(&fx.world), after_first);
    }
}

#[test]
fn clean_slot_with_bmp_2002_caches_without_creating_a_sim_while_dirty_slot_renders_first() {
    // Clean, empty slot (0x4e88fa) with BMP_ 2002 present (0x4e9338 -> 0x4e9260):
    // caches the portrait with zero Sim creation, zero skeleton read, zero CRT RNG
    // draw, and zero Init execution.
    let (mut fx, file, record) = visitors();
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .has_portrait_bitmap = true;
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.skeleton_files.is_empty());
    assert_eq!(fx.world.crt_rng, crt_before);

    // Dirty slot (0x4e895e, e.g. after Create New Object Instance with person
    // word 84/68/74 set) with BMP_ 2002 present: 0x4e92e5 calls 0x4e8c5d FIRST
    // (0x4e92f2, save flag 0), creating and removing the temporary person and
    // clearing dirty without recording a generated writeback.
    let (mut fx, file, record) = visitors();
    fx.program
        .libraries
        .get_mut(&file)
        .unwrap()
        .has_portrait_bitmap = true;
    fx.world.dirty_portraits.insert(WIDGET);
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
    assert!(fx.world.generated_portrait_2002.is_empty());
    assert!(fx.world.skeleton_files.contains("widget.bcf"));
    assert_ne!(fx.world.crt_rng, crt_before);
}

#[test]
fn read_only_off_lot_skips_factory_and_fallback_render_persists_bmp_2002() {
    // 1. Read-only off-lot definition (0x4e8cc6 -> 0x4067b3 -> 0x4174dc, e.g.
    // People\TemplatePerson.iff in Objects.far without BMP_ 2002): skips
    // 0x4e9652 completely (no Init, no CRT RNG draw, portrait stays uncached,
    // returns true).
    let (mut fx, file, record) = visitors();
    fx.program.libraries.get_mut(&file).unwrap().writable = false;
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.is_empty());
    assert!(fx.world.skeleton_files.is_empty());
    assert_eq!(fx.world.crt_rng, crt_before);

    // 2. Read-only on-lot person: 0x4e9608 finds the on-lot Sim and skips the
    // 0x4e8cc6 writability gate, caching the portrait without persisting a
    // generated BMP_ 2002 to the read-only file.
    let (mut fx, _, _) = visitors();
    fx.program.libraries.get_mut(&SIM_FILE).unwrap().writable = false;
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: SIM_GUID,
        id: 2,
        data: vec![0; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 0,
        stale: false,
    }));
    let sim_record = fx.world.neighbors.slots.len() as i16;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    assert!(fx.world.generated_portrait_2002.is_empty());

    // 3. Runtime-made character cloned from a read-only template lives in a
    // loose writable Characters/User%05d.iff file (0x4260e1), so off-lot
    // rendering succeeds and persists BMP_ 2002.
    let (mut fx, file, _) = visitors();
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    fx.program.libraries.get_mut(&file).unwrap().writable = false;
    let made_guid = 0x5555_0002u32;
    fx.world.characters.made.insert(
        made_guid,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 8,
            strings: Default::default(),
        },
    );
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: made_guid,
        id: 52,
        data: vec![12; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 1,
        stale: false,
    }));
    let made_record = fx.world.neighbors.slots.len() as i16;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, made_record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [made_guid].into());
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(8))
    );

    // 4. Fallback render at 0x4e938c (save flag 1) persists BMP_ 2002 via
    // 0x4e8d2e -> 0x4e9000 -> 0x4e8feb: after a subsequent 0x4e895e
    // invalidation (dirty = 1, bitmap cleared), a failed dirty render at
    // 0x4e92f2 loads the persisted BMP_ 2002 at 0x4e9338 instead of running
    // the factory a second time at 0x4e938c!
    let (mut fx, file, record) = visitors();
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file))
    );

    // Simulate 0x4e895e invalidation, and make placement fail on the next
    // attempt while counting Init runs in global 36.
    fx.world.portraits.remove(&WIDGET);
    fx.world.dirty_portraits.insert(WIDGET);
    fx.add(
        file,
        4096,
        tree(vec![
            ins(2, 1, 1, expr(scope::GLOBAL, 36, op::ADD, scope::LITERAL, 1)),
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 2),
            assign(scope::MY_DATA, 42, scope::LITERAL, 0, RETURN_TRUE),
        ]),
    );
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_eq!(
        fx.world.globals[36], 2,
        "persisted BMP_ 2002 satisfies 0x4e9338 after 0x4e92f2 fails (no second render)"
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
}

#[test]
fn writeback_shares_iff_reloads_in_dialog_honors_reset_and_head_binding() {
    // 1. Generated BMP_ 2002 is keyed by IFF file (0x4e9000 writes into the
    // definition's IFF): a second person GUID in the same IFF loads it via
    // 0x4e9338 -> 0x4e9260 without calling 0x4e8c5d or advancing CRT RNG.
    let (mut fx, file, record1) = visitors();
    let second_guid = 0x0000_3334u32;
    let mut second_words = *fx.words(file);
    second_words[14] = second_guid as u16 as i16;
    second_words[15] = (second_guid >> 16) as u16 as i16;
    {
        let lib = fx.program.libraries.get_mut(&file).unwrap();
        lib.definitions.insert(129, second_words);
        lib.definition_order.push(129);
        let cb128 = lib.callbacks[&128].clone();
        lib.callbacks.insert(129, cb128);
    }
    let idx = fx.catalog.objects.len();
    fx.catalog.objects.push(CatalogObject {
        guid: second_guid,
        resource: file,
        chunk: 129,
        kind: 2,
        master: 0,
    });
    fx.catalog.by_guid.insert(second_guid, idx);
    equip(&mut fx, second_guid, "second", 12);
    let record2 = fx.world.neighbors.slots.len() as i16;

    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record1, 1),
        Ok(true)
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file))
    );
    let crt_after_first = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record2, 1),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET, second_guid].into());
    assert_eq!(
        fx.world.crt_rng, crt_after_first,
        "second person in same IFF should load persisted BMP_ 2002 without rendering"
    );
    assert!(!fx.world.skeleton_files.contains("second.bcf"));

    // 2. Dialog (0x4363d1 -> 0x4e92a8 -> 0x4e9338) reloads a BMP_ 2002
    // persisted by UI Effect after a clean cache eviction (0x4e897e), without
    // creating a temporary Sim or advancing CRT RNG.
    fx.world.portraits.remove(&WIDGET);
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
    let crt_before_dialog = fx.world.crt_rng;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            36,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 5], // non-blocking (bit 0), icon mode 2 (neighbor in stack object)
        )]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, record1, &[], 1000), Ok(true));
    assert!(fx.world.portraits.contains(&WIDGET));
    assert_eq!(
        fx.world.crt_rng, crt_before_dialog,
        "Dialog should reload persisted BMP_ 2002 on clean slot"
    );

    // 3. Cache (0x4e8d14) and BMP_ 2002 staging (0x4e8d2e) happen BEFORE
    // temporary-person removal (0x4e8fdb): if the temporary person's Reset
    // callback (callback 3) creates another Sim of the same type with word 84
    // bit 0 set (0x44e712 -> 0x45810c -> 0x4e895e), the invalidation stays!
    let (mut fx, file, record) = visitors();
    // Mark neighbor record's person word 74 = 1 (revision >= 10 so word 74 is
    // copied) so Create mode 6 triggers 0x4e895e.
    {
        let slot = fx
            .world
            .neighbors
            .slots
            .last_mut()
            .unwrap()
            .as_mut()
            .unwrap();
        slot.revision = 10;
        slot.data[68] = 0;
        slot.data[74] = 1;
        slot.data[77] = 0;
        slot.data[81] = 0;
        slot.data[84] = 0;
    }
    // Reset callback (tree 4098): if global 36 == 0, set global 36 = 1 and
    // run Create New Object Instance mode 6 (from neighbor record in stack
    // object `record`, placed off-lot).
    fx.add(
        file,
        4098,
        tree(vec![
            ins(
                2,
                1,
                RETURN_TRUE,
                expr(scope::GLOBAL, 36, op::EQUAL, scope::LITERAL, 0),
            ),
            assign(scope::GLOBAL, 36, scope::LITERAL, 1, 2),
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, record, 3),
            ins(
                42, // Create New Object Instance
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, 6, 0x04, 0, 0], // mode 6 (from neighbor), flag 0x04
            ),
        ]),
    );
    for cb in fx
        .program
        .libraries
        .get_mut(&file)
        .unwrap()
        .callbacks
        .values_mut()
    {
        cb.resize_with(4, || sims_formats::execution::ObjectFunction {
            condition: 0,
            action: 0,
        });
        cb[3].action = 4098;
    }
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_ne!(
        fx.world.globals[36], 0,
        "Reset callback ran during 0x4e8fdb and created the replacement Sim"
    );
    assert!(
        !fx.world.portraits.contains(&WIDGET),
        "Reset's 0x4e895e invalidation must not be overwritten after 0x4e8fdb"
    );
    assert!(
        fx.world.dirty_portraits.contains(&WIDGET),
        "Reset's 0x4e895e dirty flag must survive 0x4e8fdb"
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file)),
        "0x4e8d2e -> 0x4e8feb still flushes the staged BMP_ 2002"
    );

    // 4. Renderer failure (0x4e8d02 -> 0x4e725f -> 0x4e7824 missing HEAD
    // binding): neither on-lot nor off-lot caches the portrait or records
    // generated_portrait_2002, while off-lot creates and removes the temporary
    // Sim, runs 0x588930/0x58d4e1 -> 0x4eb0cc (clearing dirty_portraits even
    // on render failure so a follow-up query runs only 1 factory pass instead
    // of 2), and UI Effect returns true.
    let (mut fx, file, record) = visitors();
    fx.program.people.portrait_head.insert(WIDGET, false);
    fx.world.dirty_portraits.insert(WIDGET);
    let crt_before = fx.world.crt_rng;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert_ne!(fx.world.crt_rng, crt_before);
    assert!(fx.world.portraits.is_empty());
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
    assert!(
        !fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file))
    );

    // Same missing HEAD binding on an on-lot person (SIM): skips caching and
    // writeback, keeps dirty set, returns true.
    let (mut fx, _, _) = visitors();
    fx.program.people.portrait_head.insert(SIM_GUID, false);
    fx.world.dirty_portraits.insert(SIM_GUID);
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: SIM_GUID,
        id: 2,
        data: vec![0; 88],
        relationships: Vec::new(),
        friends: 0,
        revision: 0,
        stale: false,
    }));
    let sim_record = fx.world.neighbors.slots.len() as i16;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, sim_record, 1),
        Ok(true)
    );
    assert!(!fx.world.portraits.contains(&SIM_GUID));
    assert!(fx.world.dirty_portraits.contains(&SIM_GUID));
    assert!(fx.world.generated_portrait_2002.is_empty());

    // 5. Missing portrait_head metadata does NOT default to true, and
    // runtime-made characters check Character::strings rows 1/2 against
    // People::head_suits (or fall back to template's portrait_head).
    let (mut fx, _, record) = visitors();
    fx.program.people.portrait_head.remove(&WIDGET);
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(
        fx.world.portraits.is_empty(),
        "missing portrait_head metadata must not default to render success"
    );
    assert!(fx.world.generated_portrait_2002.is_empty());

    // Runtime-made character with explicit head suit string in Character::strings:
    // - without matching head_suits -> render fails (no cache/writeback);
    // - with matching head_suits -> render succeeds (caches & writes BMP_ 2002),
    //   and after clean eviction Dialog reloads it without trapping or RNG!
    let (mut fx, _, _) = visitors();
    fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
    let made_guid = 0x5555_0003u32;
    fx.world.characters.made.insert(
        made_guid,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 9,
            strings: std::collections::BTreeMap::from([(
                2,
                "c001_custom,HEAD-HEAD=c001".to_owned(),
            )]),
        },
    );
    fx.world.neighbors.slots.push(Some(Neighbor {
        guid: made_guid,
        id: 53,
        data: vec![12; 256],
        relationships: Vec::new(),
        friends: 0,
        revision: 1,
        stale: false,
    }));
    let made_record = fx.world.neighbors.slots.len() as i16;
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, made_record, 1),
        Ok(true)
    );
    assert!(
        fx.world.portraits.is_empty(),
        "override head suit missing from head_suits must not cache or stage writeback"
    );
    assert!(fx.world.generated_portrait_2002.is_empty());

    fx.program.people.head_suits.insert("c001_custom".into());
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, made_record, 1),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&made_guid));
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Made(9))
    );

    // Cleanly evict made_guid and run Dialog (mode 2): Dialog reloads
    // generated_portrait_2002 at 0x4e9338 without trapping on characters.made!
    fx.world.portraits.remove(&made_guid);
    let crt_before_made_dialog = fx.world.crt_rng;
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            36,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 5],
        )]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, made_record, &[], 1000), Ok(true));
    assert!(fx.world.portraits.contains(&made_guid));
    assert_eq!(fx.world.crt_rng, crt_before_made_dialog);

    // 6. Dialog dirty rebuild with no tile (0x4e9706) falls back to the
    // persisted BMP_ 2002 at 0x4e9338 instead of propagating a placement fault.
    let (mut fx, file, record) = visitors();
    assert_eq!(
        run_ui_effect(&mut fx, LAMP, LAMP_FILE, 1, scope::LITERAL, record, 1),
        Ok(true)
    );
    assert!(
        fx.world
            .generated_portrait_2002
            .contains(&PortraitFile::Resource(file))
    );
    fx.world.portraits.remove(&WIDGET);
    fx.world.dirty_portraits.insert(WIDGET);
    fx.add(
        file,
        4096,
        tree(vec![
            ins(2, 1, 1, expr(scope::GLOBAL, 36, op::ADD, scope::LITERAL, 1)),
            assign(scope::MY_DATA, 4, scope::LITERAL, 1, 2),
            assign(scope::MY_DATA, 42, scope::LITERAL, 0, RETURN_TRUE),
        ]),
    );
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            36,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 0, 0, 0, 0, 0, 5],
        )]),
    );
    assert_eq!(fx.run_with(LAMP, 4096, record, &[], 1000), Ok(true));
    assert_eq!(
        fx.world.globals[36], 2,
        "Dialog dirty rebuild attempted once before falling back to 0x4e9338"
    );
    assert!(fx.world.portraits.contains(&WIDGET));
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
}
