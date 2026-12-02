//! Offering to join another person's interaction and picking the offer, each
//! listed action rereading whether I am a visitor, and a visitor's hotel key
//! token.

use super::*;

/// The other person in the join tests.
const OTHER: u16 = 7;

/// A lot where I run the lamp's menu 3, which may be joined (flag 2) and
/// whose joining index is 5. The lamp's menu 5 has the check tree 4302,
/// which writes its four arguments to its person's object data words 38
/// to 41, writes 99 to its temp 0 and passes. People's table (the
/// person file's 1007) has menu 8, without a check tree. Person 7 is
/// another adult resident.
fn join_lot() -> Fixture {
    let joinable = Interaction {
        joining_index: 5,
        ..entry(3, 2)
    };
    let mut fx = menu_lot(vec![joinable, with_test(5, 0, 4302)]);
    fx.add(
        LAMP_FILE,
        4302,
        tree(vec![
            assign(scope::MY_DATA, 38, scope::PARAMETERS, 0, 1),
            assign(scope::MY_DATA, 39, scope::PARAMETERS, 1, 2),
            assign(scope::MY_DATA, 40, scope::PARAMETERS, 2, 3),
            assign(scope::MY_DATA, 41, scope::PARAMETERS, 3, 4),
            assign(scope::TEMPS, 0, scope::LITERAL, 99, RETURN_TRUE),
        ]),
    );
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .interactions
        .insert(
            TABLE,
            Some(InteractionTable {
                version: 7,
                interactions: vec![entry(8, 0)],
            }),
        );
    let other = fx.add_sim(OTHER).person.as_mut().unwrap();
    (
        other.data[32],
        other.data[73],
        other.data[58],
        other.data[65],
    ) = (0, 0, 30, 0);
    let active = &mut fx.sim_mut().person.as_mut().unwrap().active;
    *active = sims_formats::saved_objects::Interaction {
        join: 0,
        uid: 42,
        caller: SIM as i16,
        target: LAMP as i16,
        icon: LAMP as i16,
        table_index: 3,
        args: [9, 9, 9, 9],
        priority: 7,
        action: ACTION,
        attenuation: 0.5,
        flags: 0x7f,
    };
    fx
}

#[test]
fn the_pie_menu_on_another_person_offers_to_join_my_running_interaction() {
    let mut fx = join_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, OTHER)
        .unwrap_or_else(|f| panic!("{f}"));
    let shown: Vec<_> = listed
        .iter()
        .map(|e| &e.action)
        .map(|a| {
            (
                a.join,
                a.uid,
                a.caller,
                a.target,
                a.icon,
                a.table_index,
                a.args,
                a.priority,
                a.action,
                a.attenuation,
                a.flags,
            )
        })
        .collect();
    let (sim, lamp, other) = (SIM as i16, LAMP as i16, OTHER as i16);
    assert_eq!(
        shown,
        [
            // Person 7's own entry, for me.
            (0, 0, sim, other, other, 8, [0; 4], 50, ACTION, 0.25, 0xc),
            // The offer: a copy of my running action with flags 2 and 4
            // cleared, word +0 1, person 7 as caller, priority 50 and my
            // ID as its third argument; the lamp's menu 5 with that
            // entry's tree, attenuation and flag bit 0 (clear); the icon
            // kept. The check clears 0x10 and sets 4 and 8.
            (
                1,
                0,
                other,
                lamp,
                lamp,
                5,
                [0, 0, sim, 0],
                50,
                ACTION,
                0.25,
                0x6c
            ),
        ]
    );
    assert!(listed.iter().all(|e| e.name.is_none()));
    // The check tree ran on person 7 with the arguments 0, 1, my ID and 0,
    // and 7's temps, the first a check tree saved, are put back.
    let other_object = &fx.world.objects[&OTHER];
    assert_eq!(other_object.data[38..42], [0, 1, sim, 0]);
    assert_eq!(other_object.temps[0], 0);
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
}

#[test]
fn a_picked_offer_to_join_is_queued_on_the_other_person() {
    let mut fx = join_lot();
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, OTHER).unwrap();
    let offer = listed[1].action.clone();
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, offer.clone()),
        Ok(Some(1))
    );
    assert!(fx.sim().person.as_ref().unwrap().queue.is_empty());
    let queue = &fx.world.objects[&OTHER].person.as_ref().unwrap().queue;
    let [queued] = queue.as_slice() else {
        panic!("{queue:?}");
    };
    let mut expected = offer.clone();
    expected.uid = 1;
    assert_eq!(format!("{queued:?}"), format!("{expected:?}"));
    // The pointer's check of the offer runs on person 7 too, with the
    // byte 1 first. (Its check, unlike the listing's, refuses a target
    // whose data word 25 is above 0.)
    fx.world.objects.get_mut(&OTHER).unwrap().data[38..42].fill(-1);
    fx.world.objects.get_mut(&LAMP).unwrap().data[25] = 0;
    let checked = interpreter
        .highlight(&mut fx.world, SIM, offer)
        .unwrap_or_else(|f| panic!("{f}"));
    assert_eq!(checked.flags & 0x18, 8);
    assert_eq!(fx.world.objects[&OTHER].data[38..42], [1, 1, SIM as i16, 0]);
}

#[test]
fn the_offer_to_join_needs_a_joinable_interaction_another_person_and_an_entry() {
    let list = |fx: &mut Fixture, object: u16| {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        let listed = interpreter
            .pie_menu(&mut fx.world, SIM, object)
            .unwrap_or_else(|f| panic!("{f}"));
        listed
            .iter()
            .map(|e| (e.action.join, e.action.table_index))
            .collect::<Vec<_>>()
    };
    let lamp_table = |fx: &mut Fixture| {
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .interactions
            .get_mut(&TABLE)
            .unwrap()
            .as_mut()
            .unwrap()
            .interactions
            .clone()
    };
    let set_lamp_table = |fx: &mut Fixture, entries| {
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .interactions
            .get_mut(&TABLE)
            .unwrap()
            .as_mut()
            .unwrap()
            .interactions = entries;
    };
    // My running interaction may not be joined.
    let mut fx = join_lot();
    let mut entries = lamp_table(&mut fx);
    entries[0].flags = 0;
    set_lamp_table(&mut fx, entries);
    assert_eq!(list(&mut fx, OTHER), [(0, 8)]);
    // My own menu.
    let mut fx = join_lot();
    assert_eq!(list(&mut fx, SIM), [(0, 8)]);
    // No entry has the joining index, or it is -1: the offer has no
    // target, and its check ends before its tree.
    for index in [6, -1] {
        let mut fx = join_lot();
        let mut entries = lamp_table(&mut fx);
        entries[0].joining_index = index;
        set_lamp_table(&mut fx, entries);
        assert_eq!(list(&mut fx, OTHER), [(0, 8)]);
        assert_eq!(fx.world.objects[&OTHER].data[38..42], [76, 78, 80, 82]);
    }
    // A person without a table offers nothing, the offer included.
    let mut fx = join_lot();
    fx.program
        .libraries
        .get_mut(&SIM_FILE)
        .unwrap()
        .interactions
        .clear();
    assert_eq!(list(&mut fx, OTHER), []);
}

#[test]
fn each_listed_action_reads_whether_i_am_a_visitor_after_the_checks_before_it() {
    // Low attenuation (code 2) differs for visitors. Menu 3's check makes
    // me a visitor (person data word 32); menu 4, allowed to visitors
    // (flag 1), is then made with the visitors' attenuation.
    let low = |name: &str, value| sims_formats::tuning::Constant {
        name: name.into(),
        value,
        comment: String::new(),
    };
    let coded = |menu, flags, test| Interaction {
        attenuation_code: 2,
        ..with_test(menu, flags, test)
    };
    let mut fx = menu_lot(vec![coded(3, 0, 4300), coded(4, 1, 0)]);
    let global = fx.program.global;
    fx.program
        .libraries
        .get_mut(&global)
        .unwrap()
        .tuning
        .insert(
            2,
            sims_formats::tuning::Constants {
                version: 0,
                entries: vec![
                    low("low attenuation", 0.25),
                    low("visitor low attenuation", 0.75),
                ],
            },
        );
    fx.add(
        LAMP_FILE,
        4300,
        tree(vec![assign(18, 32, scope::LITERAL, 1, RETURN_TRUE)]),
    );
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, LAMP).unwrap();
    let made: Vec<_> = listed
        .iter()
        .map(|e| (e.action.table_index, e.action.attenuation))
        .collect();
    assert_eq!(made, [(3, 0.25), (4, 0.75)]);
}

/// The menu's window works out each entry's name as it is built
/// (0x48d5ce, 0x41f167), which clears the action's flag 0x80 (0x41f1a4):
/// picking or pointing at a listed action takes it with that flag clear.
/// An action without a caller is neither queued (0x48ddc6) nor checked
/// (0x48dfa5), and the lot is left as it was.
#[test]
fn the_menu_clears_flag_0x80_and_skips_an_action_without_a_caller() {
    let mut fx = join_lot();
    fx.sim_mut().person.as_mut().unwrap().active.flags = 0xff;
    fx.world.objects.get_mut(&LAMP).unwrap().data[25] = 0;
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter.pie_menu(&mut fx.world, SIM, OTHER).unwrap();
    // The offer copies the running action's flag 0x80, and the listing
    // keeps it.
    let offer = listed[1].action.clone();
    assert_eq!((offer.join, offer.flags), (1, 0xec));

    // Without a caller: nothing is queued or checked.
    let callerless = sims_formats::saved_objects::Interaction {
        caller: 0,
        ..offer.clone()
    };
    let before = format!("{:?}", fx.world.objects);
    assert_eq!(
        interpreter.pick(&mut fx.world, SIM, callerless.clone()),
        Ok(None)
    );
    let pointed = interpreter
        .highlight(&mut fx.world, SIM, callerless.clone())
        .unwrap_or_else(|f| panic!("{f}"));
    let mut expected = callerless;
    expected.flags = 0x6c;
    assert_eq!(format!("{pointed:?}"), format!("{expected:?}"));
    assert_eq!(format!("{:?}", fx.world.objects), before);

    // Pointed at and picked, the offer has flag 0x80 clear.
    let pointed = interpreter
        .highlight(&mut fx.world, SIM, offer.clone())
        .unwrap_or_else(|f| panic!("{f}"));
    assert_eq!(pointed.flags, 0x6c);
    assert_eq!(interpreter.pick(&mut fx.world, SIM, offer), Ok(Some(1)));
    let queue = &fx.world.objects[&OTHER].person.as_ref().unwrap().queue;
    assert_eq!(
        queue.iter().map(|a| (a.join, a.flags)).collect::<Vec<_>>(),
        [(1, 0x6c)]
    );
}

/// On an object of category 4 or 7, a visitor checking an entry without
/// flag 1 (and not a non-residential community entry) asks for a kind-0
/// token of the last registered type-0xd definition's GUID in the
/// caller's neighbor-ID inventory (0x42a8a1, 0x43e21a, 0x41f660,
/// 0x41f721). Missing inventories are created empty, and only a first
/// matching token with a positive signed count allows the entry.
#[test]
fn a_visitor_on_category_4_or_7_checks_the_hotel_key_inventory_token() {
    use sims_sim::neighbors::{Inventory, Item};

    const OLD_KEY: u32 = 0x1111_2222;
    const KEY: u32 = 0x3ac0_22d6;
    const NEIGHBOR: i16 = 42;

    let setup = |category: i16, flags: u32, register_keys: &[u32]| {
        let mut fx = menu_lot(vec![entry(3, flags)]);
        fx.lamp_mut().data[59] = category;
        let person = fx.sim_mut().person.as_mut().unwrap();
        person.data[31] = NEIGHBOR;
        person.data[32] = 1; // visitor
        for &guid in register_keys {
            fx.catalog.objects.push(sims_content::Object {
                guid,
                resource: 0,
                chunk: 0,
                kind: 0xd,
                master: 0,
            });
        }
        fx
    };
    let listed_menus = |fx: &mut Fixture| -> Vec<u32> {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .pie_menu(&mut fx.world, SIM, LAMP)
            .unwrap_or_else(|f| panic!("{f}"))
            .into_iter()
            .map(|e| e.action.table_index as u32)
            .collect()
    };

    // Categories 4 and 7 without an inventory: refused, and an empty
    // inventory is appended for person data word 31 (0x42a8a1).
    for category in [4, 7] {
        let mut fx = setup(category, 0, &[KEY]);
        assert!(fx.world.neighbors.inventories.is_empty());
        assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
        assert_eq!(
            fx.world.neighbors.inventories,
            vec![Inventory {
                neighbor: NEIGHBOR,
                items: Vec::new(),
            }]
        );
    }

    // With the token (kind 0, count > 0), both category 4 and 7 allow it.
    for category in [4, 7] {
        let mut fx = setup(category, 0, &[KEY]);
        fx.world.neighbors.inventories.push(Inventory {
            neighbor: NEIGHBOR,
            items: vec![Item {
                kind: 0,
                guid: KEY,
                count: 1,
            }],
        });
        assert_eq!(listed_menus(&mut fx), vec![3]);
    }

    // Other categories never consult or create the inventory.
    let mut fx = setup(5, 0, &[KEY]);
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert!(fx.world.neighbors.inventories.is_empty());

    // Wrong kind, signed count <= 0 (0 or 0x8000), or a first matching
    // item with count 0 ahead of a positive duplicate all refuse.
    for items in [
        vec![Item {
            kind: 1,
            guid: KEY,
            count: 1,
        }],
        vec![Item {
            kind: 0,
            guid: KEY,
            count: 0,
        }],
        vec![Item {
            kind: 0,
            guid: KEY,
            count: 0x8000,
        }],
        vec![
            Item {
                kind: 0,
                guid: KEY,
                count: 0,
            },
            Item {
                kind: 0,
                guid: KEY,
                count: 2,
            },
        ],
    ] {
        let mut fx = setup(4, 0, &[KEY]);
        fx.world.neighbors.inventories.push(Inventory {
            neighbor: NEIGHBOR,
            items,
        });
        assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    }

    // Multiple type-0xd definitions: 0x43e21a keeps the last registered,
    // with `Characters` definitions reregistered after the rest (0x43c228).
    let mut fx = setup(4, 0, &[OLD_KEY, KEY]);
    fx.world.neighbors.inventories.push(Inventory {
        neighbor: NEIGHBOR,
        items: vec![Item {
            kind: 0,
            guid: OLD_KEY,
            count: 1,
        }],
    });
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    // When OLD_KEY comes from `Characters`, reload places it after KEY.
    fx.program.characters.insert(OLD_KEY);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    fx.program.characters.clear();
    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    assert_eq!(listed_menus(&mut fx), vec![3]);

    // With no type-0xd definition in the catalog, 0x43e21a returns 0, so
    // a kind-0 token of GUID 0 matches.
    let mut fx = setup(4, 0, &[]);
    fx.world.neighbors.inventories.push(Inventory {
        neighbor: NEIGHBOR,
        items: vec![Item {
            kind: 0,
            guid: 0,
            count: 1,
        }],
    });
    assert_eq!(listed_menus(&mut fx), vec![3]);

    // The inventory lookup runs before the age/kind check (0x458443):
    // a child on a NOT_CHILD entry still creates the empty inventory, and
    // holding the key still fails age/kind.
    let mut fx = setup(4, 0x10, &[KEY]);
    fx.sim_mut().person.as_mut().unwrap().data[58] = 9;
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert_eq!(fx.world.neighbors.inventories.len(), 1);
    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());

    // Flags that short-circuit before the visitor category check (word 8
    // bit 9, entry::VISITORS, or non-residential entry::COMMUNITY) do not
    // create an inventory.
    let mut fx = setup(4, 0, &[KEY]);
    fx.lamp_mut().data[8] |= 0x200;
    assert_eq!(listed_menus(&mut fx), Vec::<u32>::new());
    assert!(fx.world.neighbors.inventories.is_empty());

    let mut fx = setup(4, 1, &[KEY]);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    assert!(fx.world.neighbors.inventories.is_empty());

    let mut fx = setup(4, 0x20, &[KEY]);
    fx.world.globals[10] = 21;
    fx.program.zoning.insert(21, 2);
    assert_eq!(listed_menus(&mut fx), vec![3]);
    assert!(fx.world.neighbors.inventories.is_empty());

    // Highlight (`autonomy_allows`) uses the same rule, and skips it when
    // the target is in use (data word 25 > 0).
    let mut fx = setup(7, 0, &[KEY]);
    let (action, _) = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .menu_action(&mut fx.world, SIM, LAMP, 3)
            .unwrap()
    };
    fx.lamp_mut().data[25] = 1;
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .highlight(&mut fx.world, SIM, action.clone())
            .unwrap()
    };
    assert_eq!(out.flags & 8, 0);
    assert!(fx.world.neighbors.inventories.is_empty());

    fx.lamp_mut().data[25] = 0;
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter
            .highlight(&mut fx.world, SIM, action.clone())
            .unwrap()
    };
    assert_eq!(out.flags & 8, 0);
    assert_eq!(fx.world.neighbors.inventories.len(), 1);

    fx.world.neighbors.inventories[0].items.push(Item {
        kind: 0,
        guid: KEY,
        count: 1,
    });
    let out = {
        let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
        interpreter.highlight(&mut fx.world, SIM, action).unwrap()
    };
    assert_eq!(out.flags & 8, 8);
}
