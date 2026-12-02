//! The local, me, object and neighbor-local tokens in a dialog's text.

use super::*;

#[test]
fn local_is_replaced_by_the_locals_value() {
    // `$Local` (0x44c1f2) is replaced, with its `:` and numbers, by the
    // value of the local its first number names, in decimal (0x46f941),
    // before `$NeighborLocal`'s pass reads the text. The number is its
    // first 15 digits (0x44cb52). A number that is not a local leaves the
    // token. Here local 0 is 3, local 1 is -7, local 2 is 0 and local 3
    // names neighbor record 2, of the widget's type, a person's: a
    // `$NeighborLocal` token naming it fails loudly (its name is not
    // ported).
    for (text, shown) in [
        ("$NeighborLocal:$Local:0000000000000003", None),
        ("$NeighborLocal:$Local:000000000000003", Some(WIDGET)),
        ("$NeighborLocal:$Local:1", Some(WIDGET)),
        ("$NeighborLocal:$Local:2:5", Some(WIDGET)),
        ("$NeighborLocal:$Local:0", None),
        ("$Local:9 $Local $Neighbor", Some(WIDGET)),
        ("Hello $Local:3", Some(SIM_GUID)),
    ] {
        let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
        set_message(&mut fx, text);
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, 3, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, -7, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 0, 3),
                assign(scope::LOCALS, 3, scope::LITERAL, SIM as i16, 4),
                ins(DIALOG, RETURN_TRUE, RETURN_FALSE, [0, 0, 1, 0, 0, 0, 0, 1]),
            ]),
        );
        let ran = fx.run_with(LAMP, 4096, SIM as i16, &[], 1000);
        match shown {
            Some(shown) => {
                assert_eq!(ran, Ok(true), "{text}");
                assert_eq!(fx.world.portraits, [shown].into(), "{text}");
            }
            None => {
                let fault = ran.unwrap_err().to_string();
                assert!(fault.contains("0x4e893e"), "{text}: {fault}");
            }
        }
    }
    // A local that starts as half of a pointer fails, as any read does.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "Grim")]));
    set_message(&mut fx, "$Local:1");
    fx.world.frame_storage.insert(
        LAMP,
        sims_sim::FrameStorage {
            unknown: [(0, 1)].into(),
            ..Default::default()
        },
    );
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains("0x44c240") && fault.contains("half of a pointer"),
        "{fault}"
    );
}

#[test]
fn me_is_replaced_by_the_running_objects_name_before_object_is() {
    // `$Me` (0x44c0fc) is replaced by the name of the object running the
    // tree (the formatter's `this`, 0x436200), here the lamp, before
    // `$Object`'s pass: a name holding `$Object` or `$Neighbor` is found
    // by the passes after it. The label (string 2, `$Neighbor`) comes
    // before the message.
    let with_lamp_names = |names: Option<Vec<(u8, &str)>>| {
        let mut fx = text_dialog((2, 0, 1), Some(vec![(1, "Grim")]));
        set_message(&mut fx, "$Me is here");
        fx.words(LAMP_FILE)[41] = LAMP_NAMES as i16;
        if let Some(names) = names {
            name(&mut fx, LAMP_FILE, LAMP_NAMES, names);
        }
        fx
    };
    for (names, shown) in [
        (vec![(1, "Lamp"), (2, "Lampe")], WIDGET),
        (vec![(1, "Lamp"), (2, "$Object")], WIDGET),
        (vec![(1, "Lamp"), (2, "$$Me")], WIDGET),
        (vec![(1, "the $Object")], SIM_GUID),
        (vec![(1, "the $Object $Neighbor")], WIDGET),
    ] {
        let mut fx = with_lamp_names(Some(names.clone()));
        assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
        assert_eq!(fx.world.portraits, [shown].into(), "{names:?}");
    }
    // Each token is replaced from one past the place before (0x44c150):
    // a name `x$` before `Me` makes `$Me` again, and that one's name then
    // makes `$Object`.
    let mut fx = with_lamp_names(Some(vec![(1, "x$")]));
    set_message(&mut fx, "$MeMeObject");
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    // A name that holds `$Me` at its start is replaced once: the search
    // goes on past its first character.
    let mut fx = with_lamp_names(Some(vec![(1, "$Me $Object")]));
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    // A name that holds `$Me` past its first character puts it back past
    // each place the search goes on from, so the pass never ends; names
    // not known may be one. Both fail whatever the portrait.
    for (names, fault_at) in [
        (Some(vec![(1, "my $Me")]), "never ends"),
        (
            Some(vec![(1, "Lamp"), (2, "Other"), (1, "$$Me")]),
            "never ends",
        ),
        (None, "not known"),
    ] {
        let mut fx = with_lamp_names(names.clone());
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(fault.contains(fault_at), "{names:?}: {fault}");
        assert!(fx.world.portraits.is_empty());
    }
    // Whatever the portrait: here `$Neighbor` comes last.
    let mut fx = with_lamp_names(Some(vec![(1, "my $Me")]));
    set_message(&mut fx, "$Me $Neighbor");
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains("never ends") && fault.contains("0x44c13e"),
        "{fault}"
    );
}

#[test]
fn object_is_replaced_again_from_one_past_each_place() {
    // `$Object`'s pass, as `$Me`'s, searches again from one past each place
    // it replaced (0x44c1e3): a name `x$` before `Object` makes `$Object`
    // again, and its name then makes `$Neighbor`.
    let mut fx = text_dialog((0, 0, 1), Some(vec![(1, "x$")]));
    set_message(&mut fx, "$ObjectObjectNeighbor");
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [WIDGET].into());
    // A name that holds `$Object` at its start is replaced once.
    let mut fx = text_dialog((2, 0, 3), Some(vec![(1, "$Objects")]));
    assert_eq!(fx.run_with(LAMP, 4096, SIM as i16, &[], 1000), Ok(true));
    assert_eq!(fx.world.portraits, [SIM_GUID].into());
    // One that holds it past its first character never ends, even where
    // the portrait is certain: the person runs the dialog and the stack
    // object has no neighbor record of a type nobody has.
    for strings in [(2, 0, 3), (0, 0, 3), (3, 0, 2)] {
        let mut fx = text_dialog(strings, Some(vec![(1, "my $Object")]));
        let fault = fx
            .run_with(LAMP, 4096, SIM as i16, &[], 1000)
            .unwrap_err()
            .to_string();
        assert!(
            fault.contains("never ends") && fault.contains("0x44c1ca"),
            "{strings:?}: {fault}"
        );
        assert!(fx.world.portraits.is_empty());
    }
}

#[test]
fn a_neighbor_local_named_in_a_dialogs_text_fails_loudly() {
    // The formatter's `$NeighborLocal` pass (0x44c590 to 0x44c65a) comes
    // before the `$Neighbor` pass, which finds `$Neighbor` anywhere in the
    // text as it is left. A token whose local names a record of a person
    // type is replaced by that type's name from the interface's table,
    // which is not ported, and fails loudly. One whose local names no
    // record, or is past the tree's locals, stays, and `$Neighbor` is found
    // in it. A record of a type not in the person types' table ends the
    // pass (0x44c616), leaving the tokens after it too. The number is its
    // first 15 digits (0x44cb52, 0x46f78d), wrapping (0x636029).
    let strings = [
        "Hi $NeighborLocal:0",
        "$NeighborLocal:9",
        "$NeighborLocal:1 $NeighborLocal:0",
        "$NeighborLocal:0 and $Neighbor",
        "$NeighborLocal:4294967297",
        "$NeighborLocal:4294967296",
        "$NeighborLocal:0000000000000001",
        "$NeighborLocal:000000000000001",
    ];
    for (message, locals, shown) in [
        (1, [0, 0], Some(WIDGET)),
        (2, [-1, -1], Some(WIDGET)),
        (3, [-1, -2], Some(WIDGET)),
        (4, [0, 0], Some(WIDGET)),
        (4, [-1, 0], None),
        (5, [-1, 0], Some(WIDGET)),
        (8, [-1, 0], Some(WIDGET)),
        (1, [-1, 0], None),
        (3, [-1, -1], None),
        (6, [-1, 0], None),
        (7, [-1, 0], None),
        (8, [0, -1], None),
    ] {
        // The person (2) is the stack object, and neighbor record 2 is of
        // the widget's type, with nobody of it on the lot. Local `n` holds
        // `locals[n]`, where -1 is the widget's record and -2 a record of
        // the lamp's type, which is not a person.
        let (mut fx, _, record) = visitors();
        let neighbor = fx.world.neighbors.slots[record as usize - 1].clone();
        let mut lamp = neighbor.clone().unwrap();
        lamp.guid = LAMP_GUID;
        let slots = &mut fx.world.neighbors.slots;
        slots.resize(slots.len().max(2), None);
        slots[usize::from(SIM) - 1] = neighbor;
        slots.push(Some(lamp));
        let lamp_record = slots.len() as i16;
        fx.world.people = vec![SIM];
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .strings
            .insert(301, strings.map(str::to_owned).to_vec());
        name_widget(&mut fx, Some(vec![(1, "Widget")]));
        let widget_file = *fx
            .program
            .libraries
            .iter()
            .find(|(_, library)| library.catalog_strings.contains_key(&WIDGET_NAMES))
            .unwrap()
            .0;
        fx.words(widget_file)[41] = WIDGET_NAMES as i16;
        let local = |value: i16| match value {
            -1 => record,
            -2 => lamp_record,
            v => v,
        };
        fx.add(
            LAMP_FILE,
            4096,
            tree(vec![
                assign(scope::LOCALS, 0, scope::LITERAL, local(locals[0]), 1),
                assign(scope::LOCALS, 1, scope::LITERAL, local(locals[1]), 2),
                ins(
                    DIALOG,
                    RETURN_TRUE,
                    RETURN_FALSE,
                    [0, 0, message, 0, 0, 0, 0, 1],
                ),
            ]),
        );
        let ran = fx.run_with(LAMP, 4096, SIM as i16, &[], 1000);
        match shown {
            Some(shown) => {
                assert_eq!(ran, Ok(true), "{message} {locals:?}");
                assert_eq!(fx.world.portraits, [shown].into(), "{message} {locals:?}");
            }
            None => {
                let fault = ran.unwrap_err().to_string();
                assert!(fault.contains("0x4e893e"), "{message} {locals:?}: {fault}");
                assert!(fx.world.portraits.is_empty());
            }
        }
    }
}

#[test]
fn a_neighbor_local_the_original_left_unknown_fails_loudly() {
    // The pass reads the local (0x44c5f4) as any read of a local does: one
    // that starts as half of a pointer left in the frame storage fails.
    let (mut fx, _, record) = visitors();
    let neighbor = fx.world.neighbors.slots[record as usize - 1].clone();
    let slots = &mut fx.world.neighbors.slots;
    slots.resize(slots.len().max(2), None);
    slots[usize::from(SIM) - 1] = neighbor;
    fx.world.people = vec![SIM];
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .strings
        .insert(301, vec!["$NeighborLocal:1".to_owned()]);
    fx.add(
        LAMP_FILE,
        4096,
        tree(vec![ins(
            DIALOG,
            RETURN_TRUE,
            RETURN_FALSE,
            [0, 0, 1, 0, 0, 0, 0, 1],
        )]),
    );
    fx.world.frame_storage.insert(
        LAMP,
        sims_sim::FrameStorage {
            unknown: [(0, 1)].into(),
            ..Default::default()
        },
    );
    let fault = fx
        .run_with(LAMP, 4096, SIM as i16, &[], 1000)
        .unwrap_err()
        .to_string();
    assert!(
        fault.contains("0x44c5f4") && fault.contains("half of a pointer"),
        "{fault}"
    );
}
