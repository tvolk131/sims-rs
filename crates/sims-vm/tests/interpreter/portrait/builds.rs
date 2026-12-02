//! Building the person a portrait shows and removing it, and the builds the
//! port refuses.

use super::*;

#[test]
fn a_neighbors_portrait_makes_a_person_of_its_type_and_removes_it_once() {
    // Mode 2: the type of the neighbor record the stack object names
    // (0x425afe, record +8). Nobody of it is on the lot, so a person is
    // made and removed at once (0x4e9652, 0x4e8fdb).
    let (mut fx, _, record) = visitors();
    let objects = fx.world.objects.clone();
    let before = as_with_no_portrait(&fx, record);
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert_eq!(
        fx.world.objects.keys().collect::<Vec<_>>(),
        objects.keys().collect::<Vec<_>>()
    );
    assert!(
        fx.world.skeleton_files.contains("widget.bcf"),
        "the person made read its skeleton"
    );
    assert_ne!(rest(&fx), before);
    // The type has its image now: a second dialog builds nothing.
    fx.world.dialogs.records.clear();
    let after = rest(&fx);
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert_eq!(rest(&fx), after);
}

#[test]
fn a_portrait_of_a_type_someone_on_the_lot_has_makes_nobody() {
    // 0x4e8c5d draws the first person of the type on the lot (0x4e9608).
    // Mode 0: the stack object's own type.
    let mut fx = Fixture::new();
    fx.world.people = vec![SIM];
    let before = as_with_no_portrait(&fx, SIM as i16);
    assert_eq!(inform(&mut fx, 0, SIM as i16), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    assert_eq!(rest(&fx), before);
}

#[test]
fn modes_with_no_person_build_no_portrait() {
    // Mode 0 on an object that is not a person, and a stack object that
    // names nothing; mode 2 with no record.
    let (fx, _, record) = visitors();
    for (mode, stack_object) in [(0, LAMP as i16), (0, 999), (2, record + 1)] {
        let mut fx = Fixture {
            program: fx.program.clone(),
            catalog: fx.catalog.clone(),
            world: fx.world.clone(),
            stream: fx.stream,
        };
        let before = as_with_no_portrait(&fx, stack_object);
        assert_eq!(inform(&mut fx, mode, stack_object), Ok(true), "{mode}");
        assert!(fx.world.portraits.is_empty());
        assert_eq!(rest(&fx), before, "{mode} {stack_object}");
    }
}

#[test]
fn a_portrait_the_port_cannot_tell_was_built_fails_loudly() {
    // An eligible off-lot household member proceeds to 0x4e9652 (matching
    // native 0x4363d1 -> 0x4e92a8 -> 0x4e9652) and builds its portrait.
    let (mut fx, _, record) = visitors();
    fx.world.globals[9] = 7;
    fx.world.families.push(sims_sim::neighbors::Family {
        id: 7,
        house: 0,
        members: vec![WIDGET],
        friends: 0,
        stale: false,
    });
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert!(fx.world.portraits.contains(&WIDGET));

    // When the same off-lot household member has a clean slot and BMP_ 2002,
    // 0x4e92e5 → 0x4e9338 loads the bitmap directly with zero builds.
    let (mut fx, widget_file, record) = visitors();
    fx.world.globals[9] = 7;
    fx.world.families.push(sims_sim::neighbors::Family {
        id: 7,
        house: 0,
        members: vec![WIDGET],
        friends: 0,
        stale: false,
    });
    fx.program
        .libraries
        .get_mut(&widget_file)
        .unwrap()
        .has_portrait_bitmap = true;
    let before = as_with_no_portrait(&fx, record);
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    assert!(fx.world.dirty_portraits.is_empty());
    assert_eq!(rest(&fx), before);
}

#[test]
fn a_runtime_made_person_type_is_listed_in_the_portrait_table() {
    // 0x4265fd calls 0x4e8a3a once the table is initialized ([0x6f26a4] = 1 at
    // 0x4e8a32), appending newly created person types at 0x4e8add. Cloning
    // copies every resource from the template (0x472356..0x472519), including
    // BMP_ 2002 when present (as on TemplateCat.iff and TemplateDog.iff), into
    // a new writable User%05d.iff file.
    const MADE_GUID: u32 = 0x5555_0001;
    let attach_made =
        |fx: &mut Fixture, strings: std::collections::BTreeMap<usize, String>| -> i16 {
            fx.world.characters.made.insert(
                MADE_GUID,
                sims_sim::characters::Character {
                    template: WIDGET,
                    file: 3,
                    strings,
                },
            );
            let id = (fx.world.neighbors.slots.len() + 1) as i16;
            fx.world
                .neighbors
                .slots
                .push(Some(sims_sim::neighbors::Neighbor {
                    id,
                    guid: MADE_GUID,
                    revision: 7,
                    data: vec![12; 256],
                    relationships: Vec::new(),
                    friends: 0,
                    stale: false,
                }));
            fx.world.neighbors.slots.len() as i16
        };

    // 1. Template with BMP_ 2002 (e.g. TemplateCat/TemplateDog): the clone
    //    inherits BMP_ 2002, so a clean off-lot dialog loads directly with
    //    zero builds even on a blocked lot (and is not read-only even if the
    //    template file was read-only).
    let (mut fx_bmp, widget_file, _) = visitors();
    fx_bmp.world.size = 2;
    let template = fx_bmp.program.libraries.get_mut(&widget_file).unwrap();
    template.has_portrait_bitmap = true;
    template.writable = false;
    let made_record = attach_made(&mut fx_bmp, Default::default());
    let before = as_with_no_portrait(&fx_bmp, made_record);
    assert_eq!(inform(&mut fx_bmp, 2, made_record), Ok(true));
    assert_eq!(fx_bmp.world.portraits, [MADE_GUID].into());
    assert!(fx_bmp.world.saved_portraits.is_empty());
    assert_eq!(rest(&fx_bmp), before);

    // 2. Template without BMP_ 2002 (e.g. TemplatePerson): the clone's own
    //    User%05d.iff is writable even if the template was read-only, so an
    //    off-lot dialog builds once and saves BMP_ 2002 at 0x4e938c → 0x4e9000.
    let (mut fx, widget_file, _) = visitors();
    fx.program.libraries.get_mut(&widget_file).unwrap().writable = false;
    let made_record = attach_made(&mut fx, Default::default());
    let before = as_with_no_portrait(&fx, made_record);
    assert_eq!(inform(&mut fx, 2, made_record), Ok(true));
    assert_eq!(fx.world.portraits, [MADE_GUID].into());
    assert_eq!(fx.world.saved_portraits, [MADE_GUID].into());
    assert_ne!(rest(&fx), before);

    // 3. On-lot: builds directly with zero temporary persons and records
    //    MADE_GUID (not its template GUID).
    let (mut fx_on, _, _) = visitors();
    fx_on.world.characters.made.insert(
        MADE_GUID,
        sims_sim::characters::Character {
            template: WIDGET,
            file: 3,
            strings: Default::default(),
        },
    );
    let mut person = object(40, MADE_GUID);
    person.person = Some(Box::new(person_data()));
    fx_on.world.objects.insert(40, person);
    fx_on.world.people.push(40);
    let before_on = as_with_no_portrait(&fx_on, 40);
    assert_eq!(inform(&mut fx_on, 0, 40), Ok(true));
    assert_eq!(fx_on.world.portraits, [MADE_GUID].into());
    assert_eq!(fx_on.world.saved_portraits, [MADE_GUID].into());
    assert_eq!(rest(&fx_on), before_on);
}

pub(super) fn person_data() -> sims_formats::saved_objects::Person {
    let interaction = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: 0,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    };
    sims_formats::saved_objects::Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; 256],
        routing_frames: 0,
        active: interaction.clone(),
        last: interaction,
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    }
}

#[test]
fn a_portrait_whose_person_runs_code_when_put_down_fails_loudly() {
    // The person made is put on a tile (0x45e4e9, 0x433340), which asks
    // it its function 9 (0x433580) on placement and function 10 (0x433148)
    // before removal. When a tile-independent PLACED callback runs, its
    // side effects are kept; when a callback fails (missing tree 4200) or
    // depends on which tile an unknown view centre picks, the build fails
    // loudly and leaves no temporary person behind.
    let (mut fx, file, record) = visitors();
    fx.add(
        file,
        4200,
        tree(vec![assign(
            scope::GLOBAL,
            36,
            scope::LITERAL,
            55,
            RETURN_TRUE,
        )]),
    );
    let library = fx.program.libraries.get_mut(&file).unwrap();
    for table in library.callbacks.values_mut() {
        table.resize(
            27,
            sims_formats::execution::ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
        table[9].action = 4200;
    }
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert_eq!(fx.world.globals[36], 55);
    assert_eq!(fx.world.portraits, [WIDGET].into());

    // A PLACED callback whose effect depends on the room (writing `my room`
    // into global 36) fails loudly when no view centre is given across two
    // rooms, and leaves no temporary person behind.
    let (mut fx, file, record) = visitors();
    indoors_and_out(&mut fx);
    let objects: Vec<u16> = fx.world.objects.keys().copied().collect();
    fx.add(
        file,
        4200,
        tree(vec![assign(
            scope::GLOBAL,
            36,
            scope::MY_DATA,
            29,
            RETURN_TRUE,
        )]),
    );
    let library = fx.program.libraries.get_mut(&file).unwrap();
    for table in library.callbacks.values_mut() {
        table.resize(
            27,
            sims_formats::execution::ObjectFunction {
                condition: 0,
                action: 0,
            },
        );
        table[9].action = 4200;
    }
    let fault = inform(&mut fx, 2, record).unwrap_err().to_string();
    assert!(fault.contains("0x4e96dd"), "{fault}");
    assert!(fx.world.portraits.is_empty());
    assert_eq!(
        fx.world.objects.keys().copied().collect::<Vec<_>>(),
        objects
    );
}

#[test]
fn a_portrait_whose_put_depends_on_its_tile_fails_loudly() {
    // Across two rooms with no view centre given, data word 40 bit 0x400
    // (`0x433340`) and data word 7 (`0x433ed8`) mark whichever room the
    // unknown camera centre selects, so the build fails loudly.
    for (word, value) in [(40, 0x400), (7, 1)] {
        let (mut fx, file, record) = visitors();
        indoors_and_out(&mut fx);
        fx.world.rooms.rooms.get_mut(&1).unwrap().occupied = true;
        fx.add(
            file,
            4096,
            tree(vec![
                assign(scope::MY_DATA, 4, scope::LITERAL, 1, 1),
                assign(scope::MY_DATA, 42, scope::LITERAL, 2, 2),
                assign(scope::MY_DATA, word, scope::LITERAL, value, RETURN_TRUE),
            ]),
        );
        let fault = inform(&mut fx, 2, record).unwrap_err().to_string();
        assert!(fault.contains("0x4e96dd"), "{word}: {fault}");
        assert!(fx.world.portraits.is_empty());
    }
    // A person of kind 0 or 1 marks the indoor room it lands in as
    // occupied (0x45e43d), which its removal leaves: on `visitors()`, which
    // has both room 0 (outside) and room 1 (inside), leaving `view_centre`
    // unset fails loudly when landing in room 1 would flip `occupied` while
    // landing in room 0 would not; passing `view_centre = Some([2, 2])`
    // (inside room 1) succeeds natively and sets `occupied = true`.
    for (kind, outdoors, pool, occupied, fails) in [
        (0, false, false, false, true),
        (1, false, false, false, true),
        (2, false, false, false, false),
        (0, false, false, true, false),
        (0, true, false, false, false),
        (0, false, true, false, false),
    ] {
        let (mut fx, _, record) = visitors();
        fx.world.rooms.rooms.clear();
        fx.world.neighbors.slots[record as usize - 1]
            .as_mut()
            .unwrap()
            .data[65] = kind;
        fx.world.rooms.rooms.insert(
            1,
            sims_sim::rooms::Room {
                outdoors,
                pool,
                occupied,
                ..Default::default()
            },
        );
        let ran = inform(&mut fx, 2, record);
        if fails {
            let fault = ran.unwrap_err().to_string();
            assert!(fault.contains("0x4e96dd"), "{kind}: {fault}");
            assert_eq!(inform_from(&mut fx, 2, record, Some([2, 2])), Ok(true));
            assert!(fx.world.rooms.rooms[&1].occupied);
        } else {
            assert_eq!(ran, Ok(true), "{kind} {outdoors} {pool} {occupied}");
        }
    }
    // The rooms upstairs are not the search's: it is on the ground level.
    let (mut fx, _, record) = visitors();
    fx.world
        .rooms
        .rooms
        .insert(9, sims_sim::rooms::Room::default());
    fx.world.rooms.map[1].fill(9);
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    // No tile takes it from ANY start: the original removes the temporary
    // person unput (0x4e9706), keeps its Init/RNG side effects, leaves the
    // portrait uncached, and completes the dialog nonfatally.
    let (mut fx, _, record) = visitors();
    fx.world.size = 2;
    let before_rng = fx.world.crt_rng.state();
    assert_eq!(inform(&mut fx, 2, record), Ok(true));
    assert!(fx.world.portraits.is_empty());
    assert_ne!(fx.world.crt_rng.state(), before_rng);
    // When no view centre is given and SOME starts find a tile while others
    // do not, placement still fails loudly because the outcome depends on the
    // unknown camera start: put LAMP on (1,1) in its own isolated room 99.
    let (mut fx, _, record) = visitors();
    fx.world.rooms.map[0][64 + 1] = 99;
    fx.world.objects.get_mut(&LAMP).unwrap().position = [1, 1, 1];
    fx.world.objects.get_mut(&LAMP).unwrap().data[29] = 99;
    fx.world.arrays.get_mut(&3).unwrap().data[(64 + 1) * 2..(64 + 1) * 2 + 2]
        .copy_from_slice(&(LAMP as i16).to_le_bytes());
    let fault = inform(&mut fx, 2, record).unwrap_err().to_string();
    assert!(
        fault.contains("0x4e9706") && fault.contains("from 1 of the starts (1,1)"),
        "{fault}"
    );
}
