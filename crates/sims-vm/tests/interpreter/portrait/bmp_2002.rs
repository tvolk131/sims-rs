//! Portraits with BMP 2002: clean and dirty builds, the no-tile fallback, the
//! temporary person's reset, and a removal that faults on every tile.

use super::*;

#[test]
fn a_clean_portrait_with_bmp_2002_loads_without_creating_a_person() {
    // 0x4e92e5 → 0x4e9338: a clean, empty slot with BMP_ 2002 loads the
    // bitmap straight into slot 1 and never calls 0x4e8c5d (0 builds: no
    // temporary person, no Init sounds, no skeleton read, no RNG draws).
    let (mut fx, widget_file, record) = visitors();
    fx.program
        .libraries
        .get_mut(&widget_file)
        .unwrap()
        .sounds
        .insert(5, "init_ping".into());
    fx.add(
        widget_file,
        4096,
        tree(vec![ins(23, RETURN_TRUE, ERROR, [5, 0, 0, 0, 0, 0, 0, 0])]),
    );
    fx.program
        .libraries
        .get_mut(&widget_file)
        .unwrap()
        .has_portrait_bitmap = true;

    let before = as_with_no_portrait(&fx, record);
    let sounds = std::cell::RefCell::new(Vec::new());
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([1, 1]), &sounds),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.dirty_portraits.is_empty());
    assert!(
        !fx.world.skeleton_files.contains("widget.bcf"),
        "clean slot with BMP_ 2002 never creates a temporary person"
    );
    assert!(sounds.borrow().is_empty(), "{:?}", sounds.borrow());
    assert_eq!(rest(&fx), before);

    // Writing person data words 68, 74, or 84 calls 0x45810c(1) on [esi+0x11c]
    // (0x4539c7) — the running object's definition (`me`), even in scope 19
    // (Stack Person Data) when targeting another person.
    for word in [68i16, 74, 84] {
        // 1. SIM writing My Person Data dirties SIM_GUID.
        let mut fx = Fixture::new();
        fx.world.people = vec![SIM];
        fx.world.portraits.insert(SIM_GUID);
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![assign(
                scope::MY_PERSON,
                word,
                scope::LITERAL,
                0,
                RETURN_TRUE,
            )]),
        );
        assert_eq!(fx.run_with(SIM, 4096, 0, &[], 1000), Ok(true));
        assert!(
            !fx.world.portraits.contains(&SIM_GUID),
            "SIM writing My Person Data[{word}] releases cached portrait"
        );
        assert!(
            fx.world.dirty_portraits.contains(&SIM_GUID),
            "SIM writing My Person Data[{word}] marks slot 1 dirty"
        );

        // 2. A non-person (LAMP) writing Stack Person Data targeting SIM does
        //    NOT dirty SIM_GUID because [esi+0x11c] is LAMP's definition.
        let mut fx = Fixture::new();
        fx.world.people = vec![SIM];
        fx.world.portraits.insert(SIM_GUID);
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![assign(
                scope::STACK_PERSON,
                word,
                scope::LITERAL,
                0,
                RETURN_TRUE,
            )]),
        );
        assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
        assert!(
            fx.world.portraits.contains(&SIM_GUID),
            "LAMP writing Stack Person Data[{word}] keeps SIM's cached portrait"
        );
        assert!(
            fx.world.dirty_portraits.is_empty(),
            "LAMP writing Stack Person Data[{word}] does not dirty SIM"
        );

        // 3. SIM writing Stack Person Data targeting another person (WIDGET)
        //    dirties SIM_GUID ([esi+0x11c]), NOT WIDGET.
        let (mut fx, _, _) = visitors();
        let mut other = object(40, WIDGET);
        other.person = Some(Box::new(person_data()));
        fx.world.objects.insert(40, other);
        fx.world.people.push(40);
        fx.world.portraits.insert(SIM_GUID);
        fx.world.portraits.insert(WIDGET);
        fx.add(
            SIM_FILE,
            4096,
            tree(vec![assign(
                scope::STACK_PERSON,
                word,
                scope::LITERAL,
                0,
                RETURN_TRUE,
            )]),
        );
        assert_eq!(fx.run_with(SIM, 4096, 40, &[], 1000), Ok(true));
        assert!(
            !fx.world.portraits.contains(&SIM_GUID) && fx.world.dirty_portraits.contains(&SIM_GUID),
            "SIM writing Stack Person Data[{word}] on WIDGET dirties SIM"
        );
        assert!(
            fx.world.portraits.contains(&WIDGET) && !fx.world.dirty_portraits.contains(&WIDGET),
            "SIM writing Stack Person Data[{word}] on WIDGET leaves WIDGET clean"
        );
    }
}

#[test]
fn a_dirty_portrait_with_bmp_2002_removes_unput_when_no_tile_is_found() {
    // When slot 1 is dirty (0x4e92e5), no tile is found (0x4e9706), and the
    // type has BMP_ 2002 (0x4e9260), the original runs 0x4e92f2 once, removes
    // the person unput (skipping virtual function 0x88 and placed_from_outside),
    // loads BMP_ 2002 into slot 1 (clearing dirty), and skips 0x4e938c.
    let (mut fx, widget_file, record) = visitors();
    fx.world.size = 2;
    fx.world.dirty_portraits.insert(WIDGET);
    // Even without indicators and with function 9 set to trap, the unput path
    // never calls virtual function 0x88, so it succeeds when BMP_ 2002 is present.
    fx.world.indicators = [0, 0];
    crate::visits::function(&mut fx, widget_file, 9, 4098);
    fx.add(
        widget_file,
        4098,
        tree(vec![ins(254, RETURN_TRUE, ERROR, [0; 8])]),
    );
    fx.program
        .libraries
        .get_mut(&widget_file)
        .unwrap()
        .sounds
        .insert(5, "init_ping".into());
    fx.add(
        widget_file,
        4096,
        tree(vec![ins(23, RETURN_TRUE, ERROR, [5, 0, 0, 0, 0, 0, 0, 0])]),
    );
    fx.program
        .libraries
        .get_mut(&widget_file)
        .unwrap()
        .has_portrait_bitmap = true;

    let people_before = fx.world.people.clone();
    let objects_before = fx.world.objects.len();
    let sounds = std::cell::RefCell::new(Vec::new());
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([1, 1]), &sounds),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.dirty_portraits.is_empty());
    assert_eq!(fx.world.people, people_before);
    assert_eq!(fx.world.objects.len(), objects_before);
    let pings = || {
        sounds
            .borrow()
            .iter()
            .filter(|e| matches!(e, sims_vm::SoundEvent::Play { name, .. } if name == "init_ping"))
            .count()
    };
    // One build (create_person + delete's reset each run Init once = 2 pings;
    // a second build at 0x4e938c would have produced 4).
    assert_eq!(pings(), 2);
    // A second dialog hits World::portraits and does not rebuild.
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([1, 1]), &sounds),
        Ok(true)
    );
    assert_eq!(pings(), 2);
}

#[test]
fn a_dirty_portrait_with_mixed_starts_and_bmp_2002_checks_placement_on_found_tiles() {
    // Make tile (1, 1) its own unreachable room (room 9) full of a solid
    // object so starting at (1, 1) finds no tile while all other starts
    // land in room 1. With slot 1 dirty and BMP_ 2002, view_centre = None
    // succeeds whenever `portrait_place(&World)` passes on the found tiles
    // (statically proving placing and removing unput leave identical state)
    // and fails loudly if placement would have side effects.
    let setup = |indicators: [u16; 2]| {
        let (mut fx, widget_file, record) = visitors();
        fx.world.indicators = indicators;
        fx.world.dirty_portraits.insert(WIDGET);
        fx.program
            .libraries
            .get_mut(&widget_file)
            .unwrap()
            .has_portrait_bitmap = true;
        // Put room 9 on tile (1, 1) and occupy tile (1, 1) in the object grid.
        fx.world.rooms.map[0][64 + 1] = 9;
        let grid = &mut fx.world.arrays.get_mut(&3).unwrap().data;
        grid[(64 + 1) * 2..((64 + 1) * 2 + 2)].copy_from_slice(&(LAMP as i16).to_le_bytes());
        (fx, record)
    };
    let (mut fx_ok, record) = setup([99, 0]);
    assert_eq!(inform_from(&mut fx_ok, 2, record, None), Ok(true));
    assert_eq!(fx_ok.world.portraits, [WIDGET].into());
    assert!(fx_ok.world.dirty_portraits.is_empty());

    // Without indicators, the placed branch differs from the unput branch
    // (creating indicators vs not), so view_centre = None fails loudly.
    let (mut fx_no_ind, record) = setup([0, 0]);
    let fault = inform_from(&mut fx_no_ind, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4e96dd"), "{fault}");

    // When a room's occupant mark would change on the found tiles, placement
    // differs from the unput branch and fails loudly rather than silently
    // taking the unput branch.
    let (mut fx_room, record) = setup([99, 0]);
    fx_room.world.neighbors.slots[record as usize - 1]
        .as_mut()
        .unwrap()
        .data[65] = 0;
    fx_room
        .world
        .rooms
        .rooms
        .insert(1, sims_sim::rooms::Room::default());
    let fault = inform_from(&mut fx_room, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(fault.contains("0x4e96dd"), "{fault}");

    // Without BMP_ 2002, mixed starts fail loudly on 0x4e96dd / 0x4e9706.
    let (mut fx_no_bmp, _widget_file, record) = visitors();
    fx_no_bmp.world.rooms.map[0][64 + 1] = 9;
    let grid = &mut fx_no_bmp.world.arrays.get_mut(&3).unwrap().data;
    grid[(64 + 1) * 2..((64 + 1) * 2 + 2)].copy_from_slice(&(LAMP as i16).to_le_bytes());
    let fault = inform_from(&mut fx_no_bmp, 2, record, None)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains("0x4e96dd") && fault.contains("0x4e9706"),
        "{fault}"
    );
}

#[test]
fn a_read_only_off_lot_portrait_never_creates_a_temporary_person() {
    // 0x4e8cc6 checks resource writability before calling 0x4e9652: a dirty
    // off-lot read-only resource with BMP_ 2002 skips 0x4e9652 and loads BMP_
    // 2002 at 0x4e9338 (zero builds, zero RNG draws, clearing dirty).
    let (mut fx, widget_file, record) = visitors();
    fx.world.size = 2; // would hit no-tile if it tried to build
    fx.world.dirty_portraits.insert(WIDGET);
    let lib = fx.program.libraries.get_mut(&widget_file).unwrap();
    lib.writable = false;
    lib.has_portrait_bitmap = true;
    lib.sounds.insert(5, "init_ping".into());
    fx.add(
        widget_file,
        4096,
        tree(vec![ins(23, RETURN_TRUE, ERROR, [5, 0, 0, 0, 0, 0, 0, 0])]),
    );
    let before = as_with_no_portrait(&fx, record);
    let sounds = std::cell::RefCell::new(Vec::new());
    assert_eq!(
        inform_hearing(&mut fx, 2, record, Some([1, 1]), &sounds),
        Ok(true)
    );
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.dirty_portraits.is_empty());
    assert!(fx.world.saved_portraits.is_empty());
    assert!(sounds.borrow().is_empty(), "{:?}", sounds.borrow());
    assert_eq!(rest(&fx), before);

    // Without BMP_ 2002, a read-only off-lot resource skips 0x4e9652 on both
    // 0x4e92f2 and 0x4e938c, leaving slot 1 empty and dirty unchanged.
    let (mut fx, widget_file, record) = visitors();
    fx.world.size = 2;
    fx.world.dirty_portraits.insert(WIDGET);
    fx.program.libraries.get_mut(&widget_file).unwrap().writable = false;
    let before = as_with_no_portrait(&fx, record);
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert!(fx.world.portraits.is_empty());
    assert_eq!(fx.world.dirty_portraits, [WIDGET].into());
    assert!(fx.world.saved_portraits.is_empty());
    assert_eq!(rest(&fx), before);
}

#[test]
fn a_successful_clean_build_saves_bmp_2002_for_a_later_no_tile_fallback() {
    // Start with a writable character file lacking BMP_ 2002.
    // 1. Clean-slot dialog succeeds -> 0x4e938c passes save = 1 -> 0x4e8d2e →
    //    0x4e9000 saves BMP_ 2002 (`saved_portraits`).
    let (mut fx, _, record) = visitors();
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert_eq!(fx.world.saved_portraits, [WIDGET].into());

    // 2. Invalidate portrait (as 0x4539cf → 0x4eb0eb does) and shrink the lot
    //    so no free tile exists. The next dialog runs one build at 0x4e92f2,
    //    removes unput at 0x4e9706, and falls back to the saved BMP_ 2002 at
    //    0x4e9338 without failing.
    fx.world.portraits.remove(&WIDGET);
    fx.world.dirty_portraits.insert(WIDGET);
    fx.world.dialogs.records.clear();
    fx.world.size = 2;
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.dirty_portraits.is_empty());
    assert_eq!(fx.world.saved_portraits, [WIDGET].into());

    // Contrast: a dirty-slot build (0x4e92f2) passes save = 0 and does NOT
    // write BMP_ 2002, so on a later blocked lot both 0x4e92f2 and 0x4e938c
    // find no tile, remove unput at 0x4e9706, and leave slot 1 empty and dirty.
    let (mut fx, _, record) = visitors();
    fx.world.dirty_portraits.insert(WIDGET);
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert!(fx.world.saved_portraits.is_empty());
    fx.world.portraits.remove(&WIDGET);
    fx.world.dirty_portraits.insert(WIDGET);
    fx.world.dialogs.records.clear();
    fx.world.size = 2;
    assert_eq!(inform_from(&mut fx, 2, record, Some([1, 1])), Ok(true));
    assert!(fx.world.portraits.is_empty());
    // Construction's `0x588930 -> 0x58d4e1 -> 0x4eb0cc -> 0x4e897e` clears the
    // dirty flag on an unbound head slot even when placement finds no tile.
    assert!(fx.world.dirty_portraits.is_empty());
    assert!(fx.world.saved_portraits.is_empty());
}

#[test]
fn a_saved_bmp_2002_applies_to_every_definition_in_the_same_file() {
    // 0x4e904e..0x4e90ab writes BMP_ 2002 into the type's resource file, and
    // 0x4e926a..0x4e9287 reads BMP_ 2002 back from that file. A clean build
    // for one person definition in a shared writable file therefore makes
    // BMP_ 2002 available to another person definition in that same file.
    const SIBLING: u32 = 0x5555_0002;
    let (mut fx, widget_file, widget_record) = visitors();
    let index = fx.catalog.objects.len();
    fx.catalog.objects.push(sims_content::Object {
        guid: SIBLING,
        resource: widget_file,
        chunk: 129,
        kind: 2,
        master: 0,
    });
    fx.catalog.by_guid.insert(SIBLING, index);
    let lib = fx.program.libraries.get_mut(&widget_file).unwrap();
    let words = *lib.definitions.get(&128).unwrap();
    lib.definitions.insert(129, words);
    let callbacks = lib.callbacks.get(&128).unwrap().clone();
    lib.callbacks.insert(129, callbacks);
    crate::person_factory::equip(&mut fx, SIBLING, "sibling", 12);
    let sibling_record = fx.world.neighbors.slots.len() as i16;

    // 1. Clean off-lot build for WIDGET writes BMP_ 2002 into `widget_file`.
    assert_eq!(
        inform_from(&mut fx, 2, widget_record, Some([1, 1])),
        Ok(true)
    );
    assert_eq!(fx.world.saved_portraits, [WIDGET].into());

    // 2. Clean off-lot dialog for SIBLING (in `widget_file`) now loads that
    //    BMP_ 2002 directly with zero builds even on a blocked lot.
    fx.world.dialogs.records.clear();
    fx.world.size = 2;
    let before = as_with_no_portrait(&fx, sibling_record);
    assert_eq!(
        inform_from(&mut fx, 2, sibling_record, Some([1, 1])),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&SIBLING));
    assert_eq!(rest(&fx), before);

    // 3. Dirty off-lot dialog for SIBLING on the blocked lot falls back to
    //    the shared file's saved BMP_ 2002 cleanly at 0x4e9338.
    fx.world.portraits.remove(&SIBLING);
    fx.world.dirty_portraits.insert(SIBLING);
    fx.world.dialogs.records.clear();
    assert_eq!(
        inform_from(&mut fx, 2, sibling_record, Some([1, 1])),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&SIBLING));
    assert!(!fx.world.dirty_portraits.contains(&SIBLING));
}

#[test]
fn a_temporary_persons_reset_invalidating_pd_68_leaves_slot_1_empty_and_dirty() {
    // 0x4e8d2e (save BMP_ 2002) and 0x4e8d6d (populate slot 1, clearing dirty)
    // run BEFORE 0x4e8fdb removes the temporary person. If Reset writes person
    // data word 68, 74, or 84, it invalidates the freshly populated slot.
    let setup = |has_bmp: bool, dirty: bool| {
        let (mut fx, widget_file, record) = visitors();
        // Register a Reset callback (OBJf entry 3, tree 4100) that writes
        // My Person Data 68 := 1. remove_now runs Reset at 0x4e8fdb AFTER
        // 0x4e8d2e (save BMP_ 2002) and 0x4e8d6d (populate slot 1).
        crate::visits::function(&mut fx, widget_file, 3, 4100);
        fx.add(
            widget_file,
            4100,
            tree(vec![assign(
                scope::MY_PERSON,
                68,
                scope::LITERAL,
                1,
                RETURN_TRUE,
            )]),
        );
        fx.program
            .libraries
            .get_mut(&widget_file)
            .unwrap()
            .has_portrait_bitmap = has_bmp;
        if dirty {
            fx.world.dirty_portraits.insert(WIDGET);
        }
        (fx, record)
    };

    // 1. Clean slot without BMP_ 2002 (0x4e938c -> 0x4e8c5d(index, 1, 1)):
    //    BMP_ 2002 is saved before remove_now, then Reset invalidates slot 1,
    //    leaving slot 1 empty and dirty.
    let (mut fx_clean, record) = setup(false, false);
    assert_eq!(
        inform_from(&mut fx_clean, 2, record, Some([1, 1])),
        Ok(true)
    );
    assert_eq!(fx_clean.world.saved_portraits, [WIDGET].into());
    assert!(!fx_clean.world.portraits.contains(&WIDGET));
    assert!(fx_clean.world.dirty_portraits.contains(&WIDGET));

    // 2. Dirty slot WITH BMP_ 2002 (0x4e92f2 -> Reset invalidates slot 1 ->
    //    0x4e9315 sees empty slot 1 -> 0x4e9338 reloads BMP_ 2002, clearing
    //    dirty).
    let (mut fx_dirty_bmp, record) = setup(true, true);
    assert_eq!(
        inform_from(&mut fx_dirty_bmp, 2, record, Some([1, 1])),
        Ok(true)
    );
    assert!(fx_dirty_bmp.world.portraits.contains(&WIDGET));
    assert!(!fx_dirty_bmp.world.dirty_portraits.contains(&WIDGET));

    // 3. Dirty slot WITHOUT BMP_ 2002 (0x4e92f2 -> Reset invalidates slot 1 ->
    //    0x4e9315 sees empty slot 1 -> 0x4e938c runs a second build with
    //    save = 1, saving BMP_ 2002 before Reset invalidates slot 1 again).
    let (mut fx_dirty_nobmp, record) = setup(false, true);
    assert_eq!(
        inform_from(&mut fx_dirty_nobmp, 2, record, Some([1, 1])),
        Ok(true)
    );
    assert_eq!(fx_dirty_nobmp.world.saved_portraits, [WIDGET].into());
    assert!(!fx_dirty_nobmp.world.portraits.contains(&WIDGET));
    assert!(fx_dirty_nobmp.world.dirty_portraits.contains(&WIDGET));
}

#[test]
fn a_dirty_build_whose_reset_saves_a_siblings_bmp_2002_loads_it_at_0x4e9338() {
    // 0x4e9338 looks up BMP_ 2002 in the resource file AFTER 0x4e92f2 returns:
    // if WIDGET's Reset invalidates slot 1 AND triggers a clean dialog for a
    // sibling person definition in the same writable IFF (saving BMP_ 2002 into
    // that file), 0x4e9338 loads that newly saved bitmap cleanly.
    const SIBLING: u32 = 0x5555_0003;
    let (mut fx, widget_file, widget_record) = visitors();
    let index = fx.catalog.objects.len();
    fx.catalog.objects.push(sims_content::Object {
        guid: SIBLING,
        resource: widget_file,
        chunk: 129,
        kind: 2,
        master: 0,
    });
    fx.catalog.by_guid.insert(SIBLING, index);
    let lib = fx.program.libraries.get_mut(&widget_file).unwrap();
    let words = *lib.definitions.get(&128).unwrap();
    lib.definitions.insert(129, words);
    let callbacks = lib.callbacks.get(&128).unwrap().clone();
    lib.callbacks.insert(129, callbacks);
    crate::person_factory::equip(&mut fx, SIBLING, "sibling", 12);
    let sibling_record = fx.world.neighbors.slots.len() as i16;

    // Give WIDGET a Reset callback (OBJf entry 3, tree 4100) that writes
    // pd[68] := 1 (invalidating WIDGET's freshly built slot 1) and runs an
    // informing dialog for SIBLING (saving BMP_ 2002 into `widget_file`).
    crate::visits::function(&mut fx, widget_file, 3, 4100);
    fx.add(
        widget_file,
        4100,
        tree(vec![
            assign(scope::MY_PERSON, 68, scope::LITERAL, 1, 1),
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, sibling_record, 2),
            ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
            ),
        ]),
    );
    fx.world.dirty_portraits.insert(WIDGET);
    assert_eq!(
        inform_from(&mut fx, 2, widget_record, Some([1, 1])),
        Ok(true)
    );
    assert!(fx.world.saved_portraits.contains(&SIBLING));
    assert!(fx.world.portraits.contains(&WIDGET));
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
}

#[test]
fn a_dirty_no_tile_build_succeeds_when_reset_populates_slot_1() {
    // 0x4e9706 removes the temporary person unput, running Reset while the
    // person is still registered. If Reset requests a portrait of that same
    // person (populating slot 1 from the on-lot temporary person), 0x4e9315
    // sees slot 1 non-null and succeeds with no BMP_ 2002 on disk.
    let (mut fx, widget_file, widget_record) = visitors();
    fx.world.size = 2; // no free tile -> NotFound -> 0x4e9706
    fx.world.dirty_portraits.insert(WIDGET);
    // Reset callback (OBJf entry 3, tree 4100): show a mode-2 informing dialog
    // naming WIDGET's own neighbor record while the temporary person is still
    // registered in `world.people`, populating slot 1 via the on-lot path.
    crate::visits::function(&mut fx, widget_file, 3, 4100);
    fx.add(
        widget_file,
        4100,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, widget_record, 1),
            ins(
                DIALOG,
                RETURN_TRUE,
                RETURN_FALSE,
                [0, 0, 0, 0, 0, 0, 0, 1 | (2 << 1)],
            ),
        ]),
    );
    assert_eq!(
        inform_from(&mut fx, 2, widget_record, Some([1, 1])),
        Ok(true)
    );
    assert!(fx.world.portraits.contains(&WIDGET));
    assert!(!fx.world.dirty_portraits.contains(&WIDGET));
    // Construction's `0x588930 -> 0x58d4e1 -> 0x4eb0cc -> 0x4e897e` clears the
    // dirty flag before Reset runs, so Reset's nested dialog takes the clean
    // `0x4e938c` (`save = 1`) path and saves `BMP_` 2002.
    assert_eq!(fx.world.saved_portraits, [WIDGET].into());
}

/// With no view centre, which tile the temporary person is put on depends
/// on the camera (0x4e96dd), so every candidate tile is tried. A fault that
/// every tile gives (here a Reset tree, run by the removal at 0x4e8fdb,
/// that always errors) does not depend on the camera and is passed on as
/// the temporary person's fault (0x4e9652), with or without a centre.
#[test]
fn a_portrait_whose_removal_faults_on_every_tile_passes_the_fault_on() {
    for centre in [None, Some([4, 2]), Some([1, 1])] {
        let (mut fx, file, record) = visitors();
        indoors_and_out(&mut fx);
        // A person of kind 2 does not mark the room it lands in occupied,
        // so the tiles end the same but for the fault.
        fx.world.neighbors.slots[record as usize - 1]
            .as_mut()
            .unwrap()
            .data[65] = 2;
        crate::visits::function(&mut fx, file, 3, 4100);
        fx.add(file, 4100, tree(vec![ins(2, ERROR, ERROR, [0; 8])]));
        let fault = inform_from(&mut fx, 2, record, centre)
            .expect_err(&format!("{centre:?}"))
            .to_string();
        assert!(fault.contains("0x4e9652"), "{centre:?}: {fault}");
        assert!(!fault.contains("0x4e96dd"), "{centre:?}: {fault}");
        assert!(fx.world.portraits.is_empty());
    }
}
