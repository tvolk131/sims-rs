//! `.antics` v2 PR G: pilot bugfixes, zero-cost lowering, and missing builtins. All sources are
//! synthetic.

use crate::v2_helpers::{expand, expect_err_named};
use sims_antics::{PackResolverConfig, compile_v2_source};

/// A synthetic object with one routing slot (`FRONT`, routing ordinal 0) around `members`.
fn obj(members: &str) -> String {
    format!(
        r#"struct PrG {{
    n: i16,
}}

impl Default for PrG {{
    fn default() -> Self {{
        Self {{
            n: 0,
        }}
    }}
}}

impl Object for PrG {{
    const NAME: &str = "Pr G";
    const GUID: u32 = 0x7F40_0240;
}}

impl PrG {{
    const FRONT: Slot = Slot {{
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    }};

{members}
}}
"#
    )
}

/// The contexts a tree running `body` declares after its `sim`: the lot for its objects and
/// sims (`&mut` to create one), the world for a `global[N]` cell.
fn contexts(body: &str) -> String {
    let mut out = String::new();
    if body.contains("CreateObject") {
        out.push_str(", lot: &mut Lot");
    } else if body.contains("lot.") || body.contains("find_best_object(") {
        out.push_str(", lot: &Lot");
    }
    if body.contains("global[") {
        out.push_str(", world: &World");
    }
    out
}

fn sim_tree(body: &str) -> String {
    let contexts = contexts(body);
    obj(&format!(
        "    #[bhav] fn t(&mut self, sim: &mut Sim{contexts}) {{ {body} }}"
    ))
}

#[test]
fn v1_slot_primitives_bind_every_operand_by_name() {
    let air = expand(
        "v1.antics",
        &sim_tree(
            "Route::to_param(0).run(); \
             Route::to_global(FRONT).flags(2).run(); \
             Route::to(FRONT).flags(4).run(); \
             route_to(FRONT); \
             Snap::in_front(2).run(); \
             Snap::to(1).flags(1).run();",
        ),
    );
    for needle in [
        // `source: 0` is the routing source, never the flags.
        "route_to(0, source: 0);",
        "route_to(0, flags: 2, source: 2);",
        "route_to(0, flags: 4);",
        "route_to(0);",
        "snap(2, mode: 2);",
        "snap(1, flags: 1);",
    ] {
        assert!(air.contains(needle), "missing '{needle}':\n{air}");
    }
}

#[test]
fn v1_builtin_arguments_are_strict() {
    for (name, body, needle) in [
        (
            "route_unknown.antics",
            "Route::to(FRONT).bogus(1).run();",
            "unknown Route modifier",
        ),
        (
            "route_dup.antics",
            "Route::to(FRONT).flags(2).flags(4).run();",
            "duplicate 'Route::flags()'",
        ),
        (
            "route_too_many.antics",
            "route_to(FRONT, 2, 1);",
            "expects at most 1 argument(s)",
        ),
        (
            "route_named.antics",
            "route_to(slot: FRONT);",
            "named call argument 'slot: ...' is not supported",
        ),
        (
            "snap_unknown.antics",
            "Snap::sideways(0).run();",
            "unknown Snap constructor",
        ),
        (
            "snap_mod.antics",
            "Snap::to(0).source(1).run();",
            "unknown Snap modifier",
        ),
        (
            "motive_named.antics",
            "set_motive_change(motive: 0, delta: 1, stop_at: 2);",
            "named call argument 'motive: ...' is not supported",
        ),
        (
            "budget_zero.antics",
            "debit_funds();",
            "expects 1 or 2 positional arguments",
        ),
        (
            "stop_sounds_extra.antics",
            "stop_all_sounds(sim, 1);",
            "expects at most 1 positional argument",
        ),
        (
            "find_best_extra.antics",
            "let Some(o) = find_best_object(prep, 0, 1) else { return; };",
            "expects 1 or 2 positional arguments",
        ),
        (
            "create_dup.antics",
            "CreateObject::new(0x7F40_0241).flags(2).flags(4).spawn_into_stack();",
            "duplicate 'CreateObject::flags()'",
        ),
    ] {
        expect_err_named(name, &sim_tree(body), needle);
    }
}

#[test]
fn n2_entry_save_only_when_the_entry_stack_object_is_read_after_a_move() {
    let tree = |body: &str| {
        let contexts = contexts(body);
        obj(&format!(
            "    extern mod g {{\n        #[id(300)] fn probe() -> bool;\n    }}\n\n    #[bhav] fn t(&mut self, sim: &mut Sim{contexts}) -> bool {{\n{body}\n    }}"
        ))
    };
    // A call comes first and the loop moves `stack_obj`, but nothing reads the entry stack
    // object afterwards: no save, so the call sees the frame's entry state.
    let air = expand(
        "n2_unread.antics",
        &tree(
            "if g::probe() { return false; } \
             let mut count = 0; \
             for p in lot.sims() { if p.kind < 2 { count += 1; } } \
             if count > 2 { return true; } \
             return false;",
        ),
    );
    assert!(!air.contains("__self_obj"), "{air}");
    assert!(air.contains("\"t\" {\n    if call 300(temps) {"), "{air}");

    // Reading `self` after the loop needs the save and the restore.
    let air = expand(
        "n2_read.antics",
        &tree(
            "if g::probe() { return false; } \
             for p in lot.sims() { } \
             self.n = 1; \
             return true;",
        ),
    );
    assert!(air.contains("let __self_obj = stack_obj;"), "{air}");
    assert!(air.contains("stack_obj := __self_obj;"), "{air}");

    // A raw primitive that cannot write the stack object (Change Suit) needs no save before a
    // later read of `self`; an Expression storing into scope 10 does.
    let raw_then_self = |op: &str| {
        tree(&format!(
            "raw {{ {op} }} let o = self; if o == sim {{ return true; }} return false;"
        ))
    };
    let air = expand(
        "n2_raw_keeps.antics",
        &raw_then_self("op 0x0006 (1, 0, 1, 0, 0, 0, 0, 0);"),
    );
    assert!(!air.contains("__self_obj"), "{air}");
    let air = expand(
        "n2_raw_writes.antics",
        &raw_then_self("op 0x0002 (0, 0, 0, 0, 0, 5, 10, 7);"),
    );
    assert!(air.contains("let __self_obj = stack_obj;"), "{air}");
}

#[test]
fn empty_frame_tree_has_zero_nodes_and_plain_braces_still_return_true() {
    let cfg = PackResolverConfig::default();
    let src = obj(
        "    #[bhav(id = 4200, label = \"Unused\", empty)]\n    fn unused(&mut self, sim: &mut Sim, a: i16) {}\n    #[bhav(id = 4201, label = \"Plain\")]\n    fn plain(&mut self) {}\n    #[bhav(id = 4202, label = \"Pinned\", args = 2, empty, locals = 1)]\n    fn pinned(&mut self) {}",
    );
    let air = expand("empty.antics", &src);
    assert!(air.contains("tree 4200 \"Unused\" (args: 1) {\n}"), "{air}");
    assert!(
        air.contains("tree 4201 \"Plain\" {\n    return true;\n}"),
        "{air}"
    );
    assert!(
        air.contains("tree 4202 \"Pinned\" (args: 2, locals: 1) {\n}"),
        "{air}"
    );
    let compiled = compile_v2_source("empty.antics", &src, &cfg).expect("compile");
    let nodes = |id: u16| {
        compiled
            .behaviors
            .get(&id)
            .unwrap_or_else(|| panic!("no BHAV {id}"))
            .instructions
            .len()
    };
    assert_eq!(nodes(4200), 0);
    assert_eq!(nodes(4201), 1);
    assert_eq!(nodes(4202), 0);

    expect_err_named(
        "empty_body.antics",
        &obj("    #[bhav(empty)] fn t(&mut self) { self.n = 1; }"),
        "'empty' fn 't' has no nodes, so its body must be '{}'",
    );
    expect_err_named(
        "empty_dup.antics",
        &obj("    #[bhav(empty, empty)] fn t(&mut self) {}"),
        "duplicate header field 'empty'",
    );
    // A return value is not required of a tree that has no nodes.
    expand(
        "empty_ret.antics",
        &obj("    #[bhav(empty)] fn t(&mut self) -> bool {}"),
    );
}

#[test]
fn tier2_primitives_lower_to_their_opcodes() {
    let cfg = PackResolverConfig::default();
    let src = obj(r#"    const LIBRARY_SOUND = 0x0123;

    const chime: Sound = Sound::preset("chime");

    #[bhav(id = 4210, label = "Prims", args = 1)]
    fn prims(&mut self, sim: &mut Sim, value: i16) -> bool {
        let other = 0;
        let mut score = 0;
        ChangeSuit::remove(2, 1).run();
        burn(1, 1);
        look_towards(2);
        drop_onto(0, 1);
        if !FindLocation::new(3).flags(1).local(other).run() {
            return false;
        }
        Rel::between(stack_obj, other).get(&mut score);
        Rel::from_me().column(1).legacy().set(value);
        generic_call(17);
        PlaySound::new(chime).on(stack_obj).flags(1).play();
        play_sound(LIBRARY_SOUND, self);
        play_sound(0x0042, false);
        stop_all_sounds(stack_obj);
        self.n = score;
        return true;
    }

    #[bhav(id = 4211, label = "Object Side")]
    fn object_side(&mut self) {
        play_sound(chime, stack_obj);
        play_sound(chime);
    }"#);
    let air = expand("tier2.antics", &src);
    for needle in [
        "change_suit(index: 2, scope: 1, remove: true);",
        "burn(mode: 1, flags: 1);",
        "look_towards(mode: 2);",
        "drop_onto(src: 0, dst: 1);",
        "find_location(mode: 3, flags: 1, local: __v_other_0)",
        "relationship(column: 0, dir: 2, flags: 0, local: __v_other_0, value: __v_score_1);",
        "old_relationship(write: true, column: 1, param: 0, dir: 0, flags: 0);",
        "generic_call(17);",
        "flags: 3);",
        "play_sound(291, stack_obj);",
        "play_sound(66, false);",
        "stop_all_sounds(true);",
    ] {
        assert!(air.contains(needle), "missing '{needle}':\n{air}");
    }
    // An object tree can play on its stack object; by default it plays on itself.
    let object_side = &air[air.find("\"Object Side\"").expect("object tree")..];
    assert!(
        object_side.contains("stack_obj);\n    play_sound("),
        "{object_side}"
    );
    assert!(object_side.contains(", false);"), "{object_side}");

    let compiled = compile_v2_source("tier2.antics", &src, &cfg).expect("compile");
    let opcodes: Vec<u16> = compiled.behaviors[&4210]
        .instructions
        .iter()
        .map(|i| i.opcode)
        .collect();
    for opcode in [6, 9, 22, 43, 16, 26, 24, 1, 23, 48] {
        assert!(opcodes.contains(&opcode), "opcode {opcode} in {opcodes:?}");
    }
    // The relationship read lands in `score`, which the tree then stores: the optimizer may
    // not forward `score`'s initial 0 past the primitive.
    assert!(air.contains("stack.attr[0] := __v_score_1;\n"), "{air}");

    for (name, body, needle) in [
        (
            "rel_value.antics",
            "let o = 0; Rel::between(stack_obj, o).column(0).try_get();",
            "expects 1 argument(s)",
        ),
        (
            "rel_value_const.antics",
            "Rel::from_me().get(&mut 3);",
            "so a constant is not allowed",
        ),
        (
            "suit_unknown.antics",
            "ChangeSuit::wear(1, 0).off(true).run();",
            "unknown ChangeSuit modifier",
        ),
        (
            "generic_named.antics",
            "generic_call(id: 4);",
            "named call argument 'id: ...' is not supported",
        ),
        (
            "sound_flag_two.antics",
            "PlaySound::new(0x0042).flags(2).play();",
            "PlaySound flags 0x02 selects the stack object",
        ),
        (
            "sound_target.antics",
            "play_sound(0x0042, 3);",
            "play_sound target must be 'self', 'sim', 'stack_obj', or a literal bool",
        ),
    ] {
        expect_err_named(name, &sim_tree(body), needle);
    }
}

#[test]
fn tier2_sim_and_handle_fields() {
    let air = expand(
        "fields.antics",
        &format!(
            "#[bitflags]\nenum Marks {{\n    High = 3\n}}\n\n{}",
            obj("    #[bhav] fn t(&mut self, sim: &mut Sim) { \
             sim.attr[1] = 4; \
             sim.data[3] = sim.attr[1]; \
             sim.priority = 50; \
             sim.personality.neat = sim.personality.nice + 1; \
             let c = sim.container; \
             if c == stack_obj { sim.data[4] = 1; } \
             if stack_obj.flags.contains(Marks::High) { self.n = 2; } \
             stack_obj.flags.set(Marks::High); }",),
        ),
    );
    for needle in [
        "my.attr[1] := 4;",
        "my.data[3] := my.attr[1];",
        "my.person.priority := 50;",
        "= my.person[2];",
        "my.person[7] := __arith_0;",
        "my.data[2]",
        "stack.data[8]",
    ] {
        assert!(air.contains(needle), "missing '{needle}':\n{air}");
    }
    for (name, body, needle) in [
        (
            "container_write.antics",
            "sim.container = 0;",
            "cannot assign to 'sim.container'",
        ),
        (
            "trait_unknown.antics",
            "self.n = sim.personality.grumpy;",
            "unknown personality trait 'grumpy'",
        ),
    ] {
        expect_err_named(name, &sim_tree(body), needle);
    }
}

#[test]
fn tier2_job_data_reads_scope_33_through_the_temps() {
    let src = obj(
        "    extern mod g {\n        #[id(300)] fn rate(a: i16, b: i16) -> bool;\n    }\n\n    #[bhav]\n    fn t(&mut self, sim: &mut Sim) {\n        let career = 3;\n        self.n = job_data(career, 2, 5);\n        temp[0] = 7;\n        self.n = job_data(1, temp[0], 0);\n        if g::rate(self.n, job_data(4, 1, 2)) {\n            self.n = 1;\n        }\n    }",
    );
    let air = expand("job.antics", &src);
    assert!(
        air.contains("temp[1] := 2;") && air.contains("scope(33, 5)"),
        "{air}"
    );
    // A level read from `temp[0]` survives the career store.
    let at = air.find("scope(33, 0)").expect("second read");
    let before = &air[..at];
    let copy = before.rfind("= temp[0];").expect("level copied first");
    assert!(before[copy..].contains("temp[0] := 1;"), "{air}");
    expect_err_named(
        "job_named.antics",
        &sim_tree("self.n = job_data(career: 1, level: 0, row: 1);"),
        "named call argument 'career: ...' is not supported",
    );
}

#[test]
fn tier2_distance_to_measures_to_the_stack_object() {
    let air = expand(
        "distance.antics",
        &sim_tree(
            "let Some(o) = find_best_object(prep) else { return; }; \
             let d = distance_to(o); \
             self.n = d; \
             self.n = Distance::to(stack_obj).from(o).temp(3).get(); \
             self.n = Distance::to(o).from(stack_obj).get();",
        ),
    );
    for needle in [
        "get_distance_to(temp[0]);",
        "get_distance_to(temp[3], from: ",
        "= temp[3];",
    ] {
        assert!(air.contains(needle), "missing '{needle}':\n{air}");
    }
    // Moving to the target restores the entry stack object afterwards, and a `from` of the
    // stack object is read before the move.
    let body = &air[air.find("\"t\" {").expect("tree")..];
    let gets = body.matches("get_distance_to(").count();
    assert_eq!(gets, 3, "{body}");
    assert!(body.contains("__self_obj"), "{body}");
    let last = body.rfind("get_distance_to(").expect("third");
    let copy = body[..last].rfind("= stack_obj;").expect("from copied");
    let mv = body[..last].rfind("stack_obj := ").expect("moved");
    assert!(copy < mv, "{body}");
    for (name, body, needle) in [
        (
            "dist_type.antics",
            "self.n = distance_to(3);",
            "distance_to target must be an object",
        ),
        (
            "dist_temp.antics",
            "self.n = Distance::to(stack_obj).temp(8).get();",
            "distance_to temp",
        ),
    ] {
        expect_err_named(name, &sim_tree(body), needle);
    }
}

#[test]
fn tier3_call_conditions_and_staged_temps_cost_no_extra_nodes() {
    let air = expand(
        "loops.antics",
        &obj(
            "    extern mod g {\n        #[id(300)] fn probe() -> bool;\n        #[id(301)] fn rate(a: i16, b: i16) -> bool;\n    }\n\n    #[bhav]\n    fn t(&mut self, sim: &mut Sim) {\n        while !g::probe() {\n            self.n += 1;\n        }\n        while g::probe() {\n            self.n -= 1;\n        }\n        if g::rate(temp[0], self.n) {\n            self.n = 0;\n        }\n    }",
        ),
    );
    assert!(!air.contains("wcond"), "{air}");
    assert!(
        air.contains("if call 300(temps) {\n            break;"),
        "{air}"
    );
    assert!(
        air.contains("if !call 300(temps) {\n            break;"),
        "{air}"
    );
    // `temp[0]` passed in argument slot 0 is already where the call reads it.
    assert!(!air.contains("temp[0] := temp[0];"), "{air}");
    assert!(air.contains("temp[1] := stack.attr[0];"), "{air}");
}

#[test]
fn tier3_local_slot_reads_pin_the_layout() {
    let air = expand(
        "local_read.antics",
        &sim_tree(
            "raw { op 0x0002 (2, 0, 7, 0, 5, 25, 7, 0); } \
             let x = 4; \
             if local[2] > 0 { self.n = local[2]; } \
             self.n += x;",
        ),
    );
    assert!(air.contains("if local[2] > 0 {"), "{air}");
    assert!(air.contains("stack.attr[0] := local[2];"), "{air}");
    // Layout is kept: `x` stays a named local.
    assert!(air.contains("let __v_x_0 = 4;"), "{air}");
    // Since v2.6 `local[N]` is writable in place, and a write keeps the layout as a read does.
    let air = expand(
        "local_write.antics",
        &sim_tree("local[2] = 1; let x = 4; self.n += x;"),
    );
    assert!(air.contains("local[2] := 1;"), "{air}");
    assert!(air.contains("let __v_x_0 = 4;"), "{air}");
    for (name, body, needle) in [
        ("local_range.antics", "self.n = local[300];", "local slot"),
        (
            "local_pin.antics",
            "self.n = local[1]; PushInteraction::new(0, sim).run();",
            "cannot share a tree",
        ),
    ] {
        expect_err_named(name, &sim_tree(body), needle);
    }
}

#[test]
fn tier3_const_patterns_match_their_value() {
    let air = expand(
        "const_match.antics",
        &obj(
            "    const LOW = 2;\n    const HIGH = 0x40;\n\n    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        match self.n {\n            LOW => {\n                self.n = 1;\n            }\n            HIGH | 7 => {\n                self.n = 3;\n            }\n            _ => {}\n        }\n    }",
        ),
    );
    assert!(air.contains("== 2"), "{air}");
    assert!(air.contains("== 64"), "{air}");
    for (name, members, needle) in [
        (
            "const_dup.antics",
            "    const LOW = 2;\n    #[bhav] fn t(&mut self) { match self.n { 2 => {} LOW => {} _ => {} } }",
            "duplicate match arm for value 2 ('LOW')",
        ),
        (
            "const_wide.antics",
            "    const BIG = 70000;\n    #[bhav] fn t(&mut self) { match self.n { BIG => {} _ => {} } }",
            "outside the i16 range",
        ),
        (
            "not_const.antics",
            "    #[bhav] fn t(&mut self) { match self.n { nothing => {} _ => {} } }",
            "unexpected identifier pattern 'nothing'",
        ),
    ] {
        expect_err_named(name, &obj(members), needle);
    }
}

#[test]
fn tier3_match_arms_without_braces() {
    let air = expand(
        "short_arms.antics",
        &obj(
            "    extern mod g {\n        #[id(300)] fn probe() -> bool;\n    }\n\n    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        match self.n {\n            0 => g::probe(),\n            1 => self.n = 5,\n            2 => self.n += 1\n        }\n        match self.n {\n            3 => return;\n            _ => self.n = 0\n        }\n    }",
        ),
    );
    assert!(air.contains("call 300(temps)"), "{air}");
    assert!(air.contains("stack.attr[0] := 5;"), "{air}");
    assert!(air.contains("stack.attr[0] += 1;"), "{air}");
    assert!(air.contains("stack.attr[0] := 0;"), "{air}");
    expect_err_named(
        "short_arm_missing_comma.antics",
        &obj(
            "    #[bhav] fn t(&mut self) { match self.n { 0 => self.n = 1 1 => self.n = 2, _ => {} } }",
        ),
        "expected ';'",
    );
}

#[test]
fn review_operands_are_read_where_the_source_reads_them() {
    // `from:` names the stack object (`self` in a Sim tree): it is copied before the move.
    let air = expand(
        "dist_from_self.antics",
        &sim_tree("self.n = Distance::to(sim).from(self.id).get();"),
    );
    let body = &air[air.find("\"t\" {").expect("tree")..];
    let mv = body.find("stack_obj := my.id;").expect("move to the Sim");
    let get = body.find("get_distance_to(").expect("primitive");
    let from = &body[get..body[get..].find(';').map(|e| get + e).expect("end")];
    assert!(!from.contains("stack"), "{body}");
    assert!(body[..mv].contains("= stack."), "{body}");

    // A nested `job_data` writes the temps the outer career reads: the career is copied first.
    let air = expand(
        "job_nested.antics",
        &sim_tree("temp[0] = 6; self.n = job_data(temp[0], job_data(1, 0, 0), 0);"),
    );
    let body = &air[air.find("\"t\" {").expect("tree")..];
    let copy = body.find("= temp[0];").expect("career copied");
    let inner = body.find("temp[0] := 1;").expect("inner career");
    assert!(copy < inner, "{body}");

    // An out-of-range temp faults on the read, so its identity store stays.
    let air = expand("temp8.antics", &sim_tree("temp[8] = temp[8]; self.n = 1;"));
    assert!(air.contains("temp[8] := temp[8];"), "{air}");

    // A `while` test keeps its own polarity: the exit swaps the branches.
    let air = expand(
        "while_cmp.antics",
        &sim_tree("while distance_to(stack_obj) > 0 { self.n += 1; }"),
    );
    assert!(air.contains("if !") && air.contains(" > 0 {"), "{air}");
    assert!(!air.contains("<= 0"), "{air}");

    expect_err_named(
        "sound_ff.antics",
        &sim_tree("PlaySound::new(66).on(stack_obj).flags(0xfd).play();"),
        "encode as 0xFF",
    );
}

#[test]
fn review_raw_declarations_keep_the_entry_save() {
    // A raw line with two statements defeats the structured pass; its `let dangling;` would
    // move to the save's word if the save went.
    let air = expand(
        "raw_dangling.antics",
        &sim_tree(
            "raw { let dangling; temp[0] := dangling; stack_obj := my.id; } self.n = sim.data[0];",
        ),
    );
    assert!(air.contains("let dangling; temp[0] := dangling;"), "{air}");
    assert!(air.contains("let __self_obj = stack_obj;"), "{air}");
}

#[test]
fn review_round2_source_order_scratch_pointer_and_raw_locals() {
    // An identity store is an Expression node, which sets the object's scratch pointer that a
    // later global 34 read depends on: before a global read it stays.
    let air = expand(
        "identity_g34.antics",
        &sim_tree("temp[0] = temp[0]; temp[1] = global[34];"),
    );
    assert!(air.contains("temp[0] := temp[0];"), "{air}");

    // Named `job_data` arguments are evaluated in source order: the level's nested lookup runs
    // first, and the career reads the `temp[0]` it staged, with no copy taken before it.
    let air = expand(
        "job_named_order.antics",
        &sim_tree("temp[0] = 6; self.n = job_data(temp[0], job_data(1, 0, 0), 0);"),
    );
    let body = &air[air.find("\"t\" {").expect("tree")..];
    let inner = body.find("temp[0] := 1;").expect("inner career");
    let lookup = body.find("scope(33, 0)").expect("inner lookup");
    let outer = body.rfind("temp[1] := ").expect("outer level");
    assert!(inner < lookup && lookup < outer, "{body}");
    assert!(body.contains("= temp[0];"), "{body}");

    // A `from:` that moves and restores the stack object (a nested `distance_to`) leaves
    // `stack_obj` elsewhere: a `stack_obj` target is copied before it runs.
    let air = expand(
        "dist_target_stack.antics",
        &sim_tree(
            "raw { stack_obj := my.id; } temp[7] = Distance::to(stack_obj).from(if distance_to(sim) == 0 { sim } else { self.id }).get();",
        ),
    );
    let body = &air[air.find("\"t\" {").expect("tree")..];
    let copy = body.find("= stack_obj;").expect("target copied");
    let inner = body.find("get_distance_to(").expect("inner primitive");
    assert!(copy < inner, "{body}");

    // `local x;` declares a local in `.air` too: a raw one keeps the entry save.
    let air = expand(
        "raw_local_decl.antics",
        &sim_tree(
            "raw { local dangling; temp[0] := dangling; stack_obj := my.id; } self.n = sim.data[0];",
        ),
    );
    assert!(air.contains("let __self_obj = stack_obj;"), "{air}");
}
