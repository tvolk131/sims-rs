//! Which file a running tree's strings come from. A semi-global or global
//! tree runs for the object whose code it is running (the frame's code
//! owner type), so a string read "from the running code's file" is read
//! from that object's own file, wherever the tree itself is. Synthetic; no
//! game data.
//!
//! - Add/Change Action String (0x44cc07) always reads the code owner's
//!   private file (`[frame + 0xc]`, 0x416920), from a private, semi-global
//!   or global tree alike.
//! - Run Tree By Name (0x44ba26) reads the global file when its byte 2
//!   bit 0 is set (0x44ba57..0x44ba65). Otherwise it reads the code owner's
//!   private file only from a private tree (0x47536b, 0x4021ab == 2;
//!   0x44ba6a..0x44ba86). From a semi-global or a global tree it reads the
//!   code owner's semi-global file (`vtable[0](0x2000)`, `[module + 0xc]`;
//!   0x44ba88..0x44baa3), and an owner with no semi-global file has no
//!   strings there, which is the false branch.

use crate::push::{action_string, named_menu_lot, with_test};
use crate::support::*;

/// A second object type whose file shares the lamp's semi-global file.
const TWIN_GUID: u32 = 0x3333;
const TWIN_TYPE: u16 = 9;
const TWIN: u16 = 5;
/// The check trees: one in the shared semi-global file, one global.
const SEMI_CHECK: u16 = 8200;
const GLOBAL_CHECK: u16 = 300;
/// The string table both primitives read here.
const TABLE: u16 = 300;

fn strings(fx: &mut Fixture, resource: usize, table: u16, strings: &[&str]) {
    fx.program
        .libraries
        .get_mut(&resource)
        .unwrap()
        .strings
        .insert(table, strings.iter().map(|s| s.to_string()).collect());
}

/// A menu lot whose lamp's one menu entry is checked by `check`, which
/// names it with string 1 of table 300. A twin of the lamp, in a file of
/// its own that shares the lamp's semi-global file, has the same entry.
/// Each file's table 300 holds a string of its own.
fn menu_lot(check: u16) -> Fixture {
    let mut fx = named_menu_lot(vec![with_test(3, 0, check)], &["Lamp's own"]);
    let resource = fx.program.libraries.keys().max().unwrap() + 1;
    let mut twin = fx.program.libraries[&LAMP_FILE].clone();
    let words = twin.definitions.get_mut(&128).unwrap();
    words[14] = TWIN_GUID as u16 as i16;
    words[15] = (TWIN_GUID >> 16) as u16 as i16;
    fx.program.libraries.insert(resource, twin);
    fx.program.semi_globals.insert(resource, Some(SEMI_FILE));
    fx.catalog.semi_globals.insert(resource, Some(SEMI_FILE));
    fx.catalog
        .by_guid
        .insert(TWIN_GUID, fx.catalog.objects.len());
    fx.catalog.objects.push(sims_content::Object {
        guid: TWIN_GUID,
        resource,
        chunk: 128,
        kind: 4,
        master: 0,
    });
    fx.world.types.insert(TWIN_TYPE, TWIN_GUID);
    fx.add_object(TWIN).guid = TWIN_GUID;
    strings(&mut fx, resource, TABLE, &["Twin's own"]);
    strings(&mut fx, SEMI_FILE, TABLE, &["Semi-global"]);
    strings(&mut fx, GLOBAL, TABLE, &["Global"]);
    fx
}

/// The twin's own file.
fn twin_file(fx: &Fixture) -> usize {
    fx.catalog.objects[fx.catalog.by_guid[&TWIN_GUID]].resource
}

/// The names of the entries the Sim's pie menu lists for `target`.
fn names(fx: &mut Fixture, target: u16) -> Vec<Option<String>> {
    let interpreter = sims_vm::Interpreter::new(&fx.program, &fx.catalog, fx.stream);
    let listed = interpreter
        .pie_menu(&mut fx.world, SIM, target)
        .unwrap_or_else(|f| panic!("{f}"));
    listed.into_iter().map(|e| e.name).collect()
}

/// One check tree, shared by the lamp and its twin, names each object's
/// entry with the string of that object's own file, whether the tree is
/// semi-global or global. The tree first makes the Sim its stack object,
/// so the string is not the stack object's either (0x44cc3d reads
/// `[frame + 0xc]`, the code owner).
#[test]
fn action_strings_in_shared_code_come_from_the_code_owners_own_file() {
    for (resource, check) in [(SEMI_FILE, SEMI_CHECK), (GLOBAL, GLOBAL_CHECK)] {
        let mut fx = menu_lot(check);
        strings(&mut fx, SIM_FILE, TABLE, &["Sim's own"]);
        fx.add(
            resource,
            check,
            tree(vec![
                assign(scope::STACK_OBJECT, 0, scope::LITERAL, SIM as i16, 1),
                ins(50, RETURN_TRUE, RETURN_FALSE, action_string(1)),
            ]),
        );
        for (target, name) in [(LAMP, "Lamp's own"), (TWIN, "Twin's own")] {
            assert_eq!(
                names(&mut fx, target),
                [Some(name.to_owned())],
                "check {check}, object {target}"
            );
        }
    }
}

/// The lamp's named trees each write their own number to my data word 20.
const NAMED: [(u16, &str, i16); 4] = [
    (4300, "Private", 1),
    (4301, "Semi-global", 2),
    (4302, "Global", 3),
    (4303, "Lamp's own", 4),
];
/// The tree that runs one by name, in each kind of file.
const PRIVATE_RUNNER: u16 = 4310;
const SEMI_RUNNER: u16 = 8210;
const GLOBAL_RUNNER: u16 = 310;
/// Run Tree By Name's table, here 301.
const NAMES: u16 = 301;

/// A lot whose lamp has the named trees, with the runner tree in
/// `resource` running name 1 of table 301 in mode 0, from the global file
/// when `global` is set. Every file's table 301 has one name: the twin's
/// own file "Private", the shared semi-global file "Semi-global", the
/// global file "Global" and the lamp's own file "Lamp's own".
fn named_lot(resource: usize, runner: u16, global: bool) -> Fixture {
    let mut fx = menu_lot(SEMI_CHECK);
    let twin_file = twin_file(&fx);
    // The lamp, the stack object, gets a semi-global file of its own,
    // whose name runs the lamp's fifth tree: reading the stack object's
    // semi-global file would show.
    let lamp_semi = fx.program.libraries.keys().max().unwrap() + 1;
    let library = fx.program.libraries[&SEMI_FILE].clone();
    fx.program.libraries.insert(lamp_semi, library);
    fx.program.semi_globals.insert(LAMP_FILE, Some(lamp_semi));
    fx.catalog.semi_globals.insert(LAMP_FILE, Some(lamp_semi));
    strings(&mut fx, lamp_semi, NAMES, &["Lamp's semi-global"]);
    fx.add(
        LAMP_FILE,
        4304,
        tree(vec![assign(
            scope::MY_DATA,
            20,
            scope::LITERAL,
            5,
            RETURN_TRUE,
        )]),
    );
    fx.program
        .libraries
        .get_mut(&LAMP_FILE)
        .unwrap()
        .names
        .insert(4304, "Lamp's semi-global".to_owned());
    for (tree_id, name, value) in NAMED {
        fx.add(
            LAMP_FILE,
            tree_id,
            tree(vec![assign(
                scope::MY_DATA,
                20,
                scope::LITERAL,
                value,
                RETURN_TRUE,
            )]),
        );
        fx.program
            .libraries
            .get_mut(&LAMP_FILE)
            .unwrap()
            .names
            .insert(tree_id, name.to_owned());
    }
    strings(&mut fx, twin_file, NAMES, &["Private"]);
    strings(&mut fx, SEMI_FILE, NAMES, &["Semi-global"]);
    strings(&mut fx, GLOBAL, NAMES, &["Global"]);
    strings(&mut fx, LAMP_FILE, NAMES, &["Lamp's own"]);
    let [low, high] = NAMES.to_le_bytes();
    fx.add(
        resource,
        runner,
        tree(vec![ins(
            28,
            RETURN_TRUE,
            RETURN_FALSE,
            [low, high, u8::from(global), 0, 1, 0, 0, 0],
        )]),
    );
    fx
}

/// Runs `runner` on `object` with the lamp as stack object; the branch
/// and the number the named tree wrote, if any.
fn run_by_name(fx: &mut Fixture, object: u16, runner: u16) -> (bool, i16) {
    fx.world.objects.get_mut(&object).unwrap().data[20] = 0;
    let branch = fx
        .run_with(object, runner, LAMP as i16, &[], 1000)
        .unwrap_or_else(|f| panic!("{f}"));
    (branch, fx.world.objects[&object].data[20])
}

/// Run Tree By Name in the twin's code finds its name in the twin's own
/// file from a private tree, in the shared semi-global file from a
/// semi-global or global tree, and in the global file when its operand
/// says so. Never in the stack object's file.
#[test]
fn run_tree_by_name_reads_the_code_owners_semi_global_file_from_shared_code() {
    let private = twin_file(&named_lot(GLOBAL, GLOBAL_RUNNER, false));
    for (resource, runner, global, ran) in [
        (private, PRIVATE_RUNNER, false, 1),
        (SEMI_FILE, SEMI_RUNNER, false, 2),
        (GLOBAL, GLOBAL_RUNNER, false, 2),
        (private, PRIVATE_RUNNER, true, 3),
        (SEMI_FILE, SEMI_RUNNER, true, 3),
        (GLOBAL, GLOBAL_RUNNER, true, 3),
    ] {
        let mut fx = named_lot(resource, runner, global);
        assert_eq!(
            run_by_name(&mut fx, TWIN, runner),
            (true, ran),
            "tree {runner}, global {global}"
        );
    }
}

/// A global tree run for an object with no semi-global file reads no
/// strings without the global operand, so takes the false branch; with it,
/// the global file's name runs.
#[test]
fn run_tree_by_name_in_global_code_of_an_owner_with_no_semi_global_file_is_false() {
    let mut fx = named_lot(GLOBAL, GLOBAL_RUNNER, false);
    assert_eq!(run_by_name(&mut fx, SIM, GLOBAL_RUNNER), (false, 0));
    let mut fx = named_lot(GLOBAL, GLOBAL_RUNNER, true);
    assert_eq!(run_by_name(&mut fx, SIM, GLOBAL_RUNNER), (true, 3));
}
