//! The entries a check tree names, and the tokens in their strings.

use super::*;

#[test]
fn a_check_tree_adds_named_entries_in_place_of_its_action() {
    // Menu 3's check names two entries and passes; menu 4's names one and
    // refuses; menu 5 has no check tree. Menu 3's check writes temp 0.
    let mut fx = named_menu_lot(
        vec![
            with_test(3, 0x100, 4302),
            with_test(4, 0, 4303),
            entry(5, 0),
        ],
        &["Have Snack", "Serve Dinner", "Grab Juice"],
    );
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            assign(scope::TEMPS, 0, scope::LITERAL, 99, 1),
            ins(50, 2, RETURN_FALSE, action_string(1)),
            ins(50, RETURN_TRUE, RETURN_FALSE, action_string(2)),
        ]),
    );
    fx.add(
        LAMP_FILE,
        4303,
        tree(vec![
            ins(50, 1, RETURN_FALSE, action_string(3)),
            ins(0, RETURN_FALSE, RETURN_FALSE, [0; 8]),
        ]),
    );
    fx.sim_mut().temps[0] = 11;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| {
            let a = &e.action;
            (e.name.as_deref(), a.table_index, a.flags, a.args, a.target)
        })
        .collect();
    // Each named entry is a copy of the action being checked, with flags
    // 4 and 8, the stack object (the lamp) as its first argument; the
    // action itself is left out whether or not its check passed.
    let lamp = LAMP as i16;
    assert_eq!(
        shown,
        [
            (Some("Have Snack"), 3, 0xd, [lamp, 0, 0, 0], lamp),
            (Some("Serve Dinner"), 3, 0xd, [lamp, 0, 0, 0], lamp),
            (Some("Grab Juice"), 4, 0xc, [lamp, 0, 0, 0], lamp),
            (None, 5, 0xc, [0; 4], lamp),
        ]
    );
    assert!(listed.iter().all(|e| e.action.priority == 50));
    assert_eq!(fx.sim().temps[0], 11);
    // Picking a named entry queues its action, arguments and all.
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, listed[1].action.clone()),
        Ok(Some(1))
    );
    let queued = &fx.sim().person.as_ref().unwrap().queue[0];
    assert_eq!((queued.table_index, queued.args), (3, [lamp, 0, 0, 0]));
}

#[test]
fn an_entrys_string_with_a_token_or_missing_fails_loudly() {
    // Index 2 has `$Object` whose catalog name is not known (unported);
    // 0 and 3 are not in the table (`0x4704fa` returns null, passed to
    // `strlen` at `0x5b882d`: a script fault, not unported).
    for (index, address, unported) in [
        (2, "0x44bf1a", true),
        (0, "0x4704fa", false),
        (3, "0x4704fa", false),
    ] {
        let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Eat", "Eat $Object"]);
        fx.add(
            LAMP_FILE,
            4302,
            tree(vec![ins(
                50,
                RETURN_TRUE,
                RETURN_FALSE,
                action_string(index),
            )]),
        );
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
        let matched = match fault.trap.kind() {
            sims_vm::TrapKind::CheckTree { fault: inner, .. } => {
                match (inner.trap.kind(), unported) {
                    (sims_vm::TrapKind::Unsupported(m), true)
                    | (sims_vm::TrapKind::Invalid(m), false) => m.contains(address),
                    _ => false,
                }
            }
            _ => false,
        };
        assert!(matched, "{index}: {fault}");
        assert_eq!(fault.trap.unported(), unported, "{index}: {fault}");
    }
}

#[test]
fn an_entrys_string_formats_locals_and_catalog_names() {
    let mut fx = named_menu_lot(
        vec![with_test(4, 0, 4302)],
        &[
            "Call Cab.../Go to Magic Town - $$Local:1",
            "$Local:0/$Local:1:99 ($Local:99 $Local)",
            "$Me uses $Object",
            "$TimeLocal:99 $TimeLocal:2 $TimeLocal:3",
            "$TimeLocal:4 / $TimeLocal:5 / $TimeLocal:6 / $TimeLocal:7 / $TimeLocal:8 / $TimeLocal:9",
            "",
        ],
    );
    // Give SIM and LAMP ordinary multi-row, multi-language CTSS tables
    // (slot 1 = name, slot 2 = description, plus another language): `0x4061e3`
    // picks slot 1 in US English.
    for (file, guid, entries) in [
        (
            SIM_FILE,
            SIM_GUID,
            vec![
                (1, "Mortimer".to_owned()),
                (1, "Mortimer Goth".to_owned()),
                (2, "Morten".to_owned()),
            ],
        ),
        (
            LAMP_FILE,
            LAMP_GUID,
            vec![
                (1, "Lamp".to_owned()),
                (1, "A nice lamp".to_owned()),
                (2, "Lampe".to_owned()),
            ],
        ),
    ] {
        let def = fx.catalog.object(guid).unwrap();
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .definitions
            .get_mut(&def.chunk)
            .unwrap()[41] = 100;
        fx.program
            .libraries
            .get_mut(&file)
            .unwrap()
            .catalog_strings
            .insert(100, entries);
    }
    fx.add(
        LAMP_FILE,
        4302,
        shaped(
            0x8002,
            0,
            4,
            10,
            vec![
                assign(scope::LOCALS, 0, scope::LITERAL, -5, 1),
                assign(scope::LOCALS, 1, scope::LITERAL, 50, 2),
                assign(scope::LOCALS, 2, scope::LITERAL, 24, 3),
                assign(scope::LOCALS, 3, scope::LITERAL, -1, 4),
                assign(scope::LOCALS, 4, scope::LITERAL, 0, 5),
                assign(scope::LOCALS, 5, scope::LITERAL, 5, 6),
                assign(scope::LOCALS, 6, scope::LITERAL, 10, 7),
                assign(scope::LOCALS, 7, scope::LITERAL, 12, 8),
                assign(scope::LOCALS, 8, scope::LITERAL, 13, 9),
                assign(scope::LOCALS, 9, scope::LITERAL, 23, 10),
                ins(50, 11, RETURN_FALSE, action_string(1)),
                ins(50, 12, RETURN_FALSE, action_string(2)),
                ins(50, 13, RETURN_FALSE, action_string(3)),
                ins(50, 14, RETURN_FALSE, action_string(4)),
                ins(50, 15, RETURN_FALSE, action_string(5)),
                ins(50, RETURN_TRUE, RETURN_FALSE, action_string(6)),
            ],
        ),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, LAMP)
        .unwrap_or_else(|f| panic!("{f}"));
    let names: Vec<_> = listed.iter().map(|e| e.name.as_deref()).collect();
    assert_eq!(
        names,
        [
            Some("Call Cab.../Go to Magic Town - $50"),
            Some("-5/50 ($Local:99 $Local)"),
            Some("Mortimer uses Lamp"),
            Some("$TimeLocal:99 $TimeLocal:2 $TimeLocal:3"),
            Some("12:00 am /  5:00 am / 10:00 am / 12:00 pm /  1:00 pm / 11:00 pm"),
            Some(""),
        ]
    );
    assert!(
        listed
            .iter()
            .all(|e| e.action.args == [LAMP as i16, 0, 0, 0])
    );
}

#[test]
fn an_entrys_string_fails_loudly_on_unported_tokens_and_tables() {
    // Exact-text pie labels reject a career token on a person with no
    // career table, and the fame and grade passes with their tables not
    // known (dialog_tokens has the passes that write).
    for (text, needle) in [
        ("$Job", "0x44c966"),
        ("$FameTitleLocal:0", "0x405241"),
        ("$Grade:0", "0x4034ce"),
    ] {
        let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &[text]);
        fx.add(
            LAMP_FILE,
            4302,
            tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
        );
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
        assert!(
            fault.to_string().contains("0x44bf1a") && fault.to_string().contains(needle),
            "{text}: {fault}"
        );
        assert!(fault.trap.unported(), "{text}: {fault}");
    }

    // `loaded_strings` order is used when present (0x47028b); `unported_strings`,
    // `legacy_strings`, and `unported_catalog_strings` fail loudly.
    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Raw"]);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .loaded_strings
        .insert(300, Some(vec!["Loaded".to_owned()]));
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    assert_eq!(listed[0].name.as_deref(), Some("Loaded"));

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Raw"]);
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .unported_strings
        .insert(300, "has an unported header");
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(fault.to_string().contains("unported header"), "{fault}");
    assert!(fault.trap.unported());

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &[]);
    let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    lib.strings.remove(&300);
    lib.legacy_strings.insert(300);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(fault.to_string().contains("0x4702c7"), "{fault}");
    assert!(fault.trap.unported());

    let mut fx = named_menu_lot(vec![with_test(4, 0, 4302)], &["Use $Object"]);
    let def = fx.catalog.object(LAMP_GUID).unwrap();
    let lib = fx.program.libraries.get_mut(&LAMP_FILE).unwrap();
    lib.definitions.get_mut(&def.chunk).unwrap()[41] = 100;
    lib.unported_catalog_strings
        .insert(100, "has an unported CTSS header");
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1))]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let fault = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap_err();
    assert!(
        fault.to_string().contains("unported CTSS header")
            && fault.to_string().contains("0x4061e3"),
        "{fault}"
    );
    assert!(fault.trap.unported());
}
