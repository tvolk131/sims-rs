//! Integration tests for `.antics` v3.1 Wave 3B: `SetToNext` walks and `.on(o)` targets.
//!
//! - `for o in SetToNext::X(..) { .. }` walks the cursor over the objects the step finds: it
//!   is `stack_obj = 0; while SetToNext::X(..).step() { let o: Object = stack_obj; .. }`
//!   (`#[stack_obj] for` steps with `.step(&mut stack_obj)`), in every mode and with any exit.
//! - `P.on(o)` on a primitive acting on the cursor's object is `stack_obj = o;` right before
//!   the statement holding `P`.
//!
//! Each builds exactly the bytes of its cursor spelling, and the lift writes both where it
//! would otherwise move the cursor by hand.
//!
//! Every object, identifier and GUID (`0x7E3B_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, compile_err, lift_source};
use sims_antics::prim_schema::{Target, op, prim};

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthLamp {{\n    glow: i16,\n}}\n\nimpl Default for SynthLamp {{\n    fn default() -> Self {{\n        Self {{\n            glow: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLamp {{\n    const NAME: &str = \"Synth Lamp\";\n    const GUID: u32 = 0x7E3B_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLamp {{\n{items}}}\n"
    )
}

/// `act` (tree 4400, `-> bool`, with a mutable lot) holding `body`.
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4400)]\n    fn act(&mut self, lot: &mut Lot) -> bool {{\n{body}    }}\n"
    ))
}

#[track_caller]
fn assert_same_bytes(sugar: &str, cursor: &str) {
    assert_eq!(
        compile_bytes(sugar),
        compile_bytes(cursor),
        "--- sugar ---\n{sugar}\n--- cursor ---\n{cursor}"
    );
}

// ---- SetToNext walks ----

#[test]
fn a_walk_is_the_step_loop_with_a_handle() {
    let walk = act(
        "        for o in SetToNext::guid(0x7E3B_0002) {\n            o.attr[1] = 1;\n            self.glow += 1;\n        }\n        true\n",
    );
    let cursor = act(
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E3B_0002).step() {\n            stack_obj.attr[1] = 1;\n            self.glow += 1;\n        }\n        true\n",
    );
    assert_same_bytes(&walk, &cursor);
}

#[test]
fn a_stack_obj_walk_names_its_destination() {
    let walk = act(
        "        #[stack_obj] for o in SetToNext::non_person() {\n            o.attr[2] = 2;\n        }\n        true\n",
    );
    let cursor = act(
        "        stack_obj = 0;\n        while SetToNext::non_person().step(&mut stack_obj) {\n            stack_obj.attr[2] = 2;\n        }\n        true\n",
    );
    let plain = act(
        "        stack_obj = 0;\n        while SetToNext::non_person().step() {\n            stack_obj.attr[2] = 2;\n        }\n        true\n",
    );
    assert_same_bytes(&walk, &cursor);
    assert_ne!(compile_bytes(&walk), compile_bytes(&plain));
}

#[test]
fn a_walk_may_return_break_and_use_a_label() {
    let walk = act(
        "        'w: for _ in SetToNext::person() {\n            if self.glow == 3 {\n                return false;\n            }\n            if self.glow == 4 {\n                break 'w;\n            }\n            self.glow += 1;\n        }\n        true\n",
    );
    let cursor = act(
        "        stack_obj = 0;\n        'w: while SetToNext::person().step() {\n            if self.glow == 3 {\n                return false;\n            }\n            if self.glow == 4 {\n                break 'w;\n            }\n            self.glow += 1;\n        }\n        true\n",
    );
    assert_same_bytes(&walk, &cursor);
}

#[test]
fn a_walk_whose_body_moves_the_cursor_is_refused() {
    let err = compile_err(&act(
        "        for o in SetToNext::person() {\n            stack_obj = self.id;\n            o.attr[1] = 1;\n        }\n        true\n",
    ));
    assert!(
        err.contains("moves the cursor inside a 'SetToNext' walk"),
        "{err}"
    );
}

#[test]
fn a_walk_is_refused_in_its_bad_shapes() {
    for (body, want) in [
        (
            "        for o in SetToNext::person().step() {\n            self.glow = 1;\n        }\n        true\n",
            "steps by itself",
        ),
        (
            "        for o in SetToNext::person().take(2) {\n            self.glow = 1;\n        }\n        true\n",
            "'.take(n)' is not supported",
        ),
        (
            "        #[stack_obj] for i in 0..3 {\n            self.glow = i;\n        }\n        true\n",
            "SetToNext",
        ),
        (
            "        for stack_obj in SetToNext::person() {\n            self.glow = 1;\n        }\n        true\n",
            "stack_obj",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn the_lift_writes_walks_in_each_mode() {
    let src = act(
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E3B_0002).step() {\n            stack_obj.attr[1] = 1;\n            if self.glow == 2 {\n                return false;\n            }\n        }\n        stack_obj = 0;\n        while SetToNext::non_person().step(&mut stack_obj) {\n            self.glow += 1;\n        }\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains("for obj in SetToNext::guid(")
                && lifted.contains("obj.attr[1] = 1;")
                && lifted.contains("#[stack_obj] for _ in SetToNext::non_person() {"),
            "behavioral {behavioral}:\n{lifted}"
        );
    }
}

// ---- `.on(o)` targets ----

#[test]
fn on_is_the_move_before_its_statement() {
    for (sugar, cursor) in [
        (
            "        PushInteraction::new(1, self.id).on(self.container).run();\n        true\n",
            "        stack_obj = self.container;\n        PushInteraction::new(1, self.id).run();\n        true\n",
        ),
        (
            "        if !Route::to_global(4).on(self.id).run() {\n            return false;\n        }\n        true\n",
            "        stack_obj = self.id;\n        if !Route::to_global(4).run() {\n            return false;\n        }\n        true\n",
        ),
        (
            "        GoToRelative::at(RelLocation::Behind).on(self.id).run()\n",
            "        stack_obj = self.id;\n        GoToRelative::at(RelLocation::Behind).run()\n",
        ),
        (
            "        look_towards(2).on(self.id);\n        notify_out_of_idle().on(self.container);\n        true\n",
            "        stack_obj = self.id;\n        look_towards(2);\n        stack_obj = self.container;\n        notify_out_of_idle();\n        true\n",
        ),
        (
            "        Rel::to_me().on(self.id).set(1);\n        Rel::from_me().on(self.container).set(2);\n        true\n",
            "        stack_obj = self.id;\n        Rel::to_me().set(1);\n        stack_obj = self.container;\n        Rel::from_me().set(2);\n        true\n",
        ),
    ] {
        assert_same_bytes(&act(sugar), &act(cursor));
    }
}

#[test]
fn on_moves_the_cursor_for_a_handle() {
    // `.on` is a move: a handle read after it is saved and put back around it.
    let sugar = act(
        "        let o: Object = stack_obj;\n        o.attr[1] = 1;\n        PushInteraction::new(1, self.id).on(self.container).run();\n        o.attr[2] = 2;\n        true\n",
    );
    let cursor = act(
        "        let o: Object = stack_obj;\n        o.attr[1] = 1;\n        stack_obj = self.container;\n        PushInteraction::new(1, self.id).run();\n        o.attr[2] = 2;\n        true\n",
    );
    assert_same_bytes(&sugar, &cursor);
}

#[test]
fn on_is_refused_where_it_names_nothing() {
    for (body, want) in [
        (
            "        look_towards(1).on(self.id);\n        true\n",
            "acts on the cursor's object",
        ),
        (
            "        Rel::between(stack_obj, self.container).on(self.id).legacy().set(1);\n        true\n",
            "acts on the cursor's object",
        ),
        (
            "        PushInteraction::new(1, self.id).on(stack_obj.container).run();\n        true\n",
            "reads or moves the cursor",
        ),
        (
            "        PushInteraction::new(1, stack_obj.container).on(self.container).run();\n        true\n",
            "cannot read or move the cursor",
        ),
        (
            "        PushInteraction::new(1, self.id).on(self.container).on(self.id).run();\n        true\n",
            "another '.on'",
        ),
        (
            "        PushInteraction::new(1, self.id).on(self.container, self.id).run();\n        true\n",
            "takes one object",
        ),
        (
            "        if self.glow == 1 && PushInteraction::new(1, self.id).on(self.container).run() {\n            return false;\n        }\n        true\n",
            "moves the cursor before its whole statement",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn the_lift_writes_targets_in_each_mode() {
    let src = act(
        "        stack_obj = self.container;\n        PushInteraction::new(1, self.id).priority(PushPriority::High).run();\n        stack_obj = self.id;\n        if !Route::to_global(4).run() {\n            return false;\n        }\n        stack_obj = self.id;\n        look_towards(1);\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains("PushInteraction::new(1, self).on(self.container).priority(")
                && lifted.contains("if !Route::to_global(4).on(self.id).run() {")
                && !lifted.contains("look_towards(1).on("),
            "behavioral {behavioral}:\n{lifted}"
        );
    }
}

#[test]
fn the_schema_names_the_primitives_that_act_on_the_cursor() {
    let ops = [0u8; 8];
    for opcode in [
        op::PUSH_INTERACTION,
        op::GO_TO_RELATIVE,
        op::GO_TO_ROUTING_SLOT,
        op::NOTIFY_IDLE,
    ] {
        let p = prim(opcode).expect("row");
        assert_eq!(p.target, Target::Cursor, "{opcode}");
        assert!(p.targets_cursor(&ops), "{opcode}");
    }
    let look = prim(op::LOOK_TOWARDS).expect("row");
    assert_eq!(look.target, Target::Operands);
    for (mode, acts) in [(0u8, true), (1, false), (2, true), (3, true), (4, false)] {
        let mut ops = [0u8; 8];
        ops[0] = mode;
        assert_eq!(look.targets_cursor(&ops), acts, "mode {mode}");
    }
    // Flag 2 (the neighborhood's records) reads the cursor as a neighbor ID.
    for (opcode, flags_at) in [(op::RELATIONSHIP, 2), (op::OLD_RELATIONSHIP, 4)] {
        let rel = prim(opcode).expect("row");
        assert_eq!(rel.target, Target::Operands);
        let mut ops = [0u8; 8];
        assert!(rel.targets_cursor(&ops), "{opcode}");
        ops[flags_at] = 2;
        assert!(!rel.targets_cursor(&ops), "{opcode}");
    }
    assert!(!prim(op::ANIMATE).expect("row").targets_cursor(&ops));
}

// ---- review regressions ----

/// Each `rule` proposal of `diags` applied alone to `src`.
fn proposals(src: &str, diags: &[sims_antics_lint::LintDiagnostic], rule: &str) -> Vec<String> {
    diags
        .iter()
        .filter(|d| d.rule == rule)
        .filter_map(|d| d.fix.as_ref())
        .map(|fix| {
            let mut edits = fix.edits.clone();
            edits.sort_by_key(|e| std::cmp::Reverse(e.start));
            let mut out = src.to_owned();
            for e in edits {
                out.replace_range(e.start..e.end, &e.replacement);
            }
            out
        })
        .collect()
}

#[test]
fn on_refuses_a_handle_among_its_operands() {
    // The handle's read would put the old object back in the cursor before the primitive.
    let err = compile_err(&act(
        "        let old: Object = stack_obj;\n        Rel::from_me().on(self.container).set(old.attr[1]);\n        true\n",
    ));
    assert!(err.contains("cannot name the cursor handle 'old'"), "{err}");
    // And the lift does not write it.
    let src = act(
        "        let old: Object = stack_obj;\n        old.attr[2] = 1;\n        stack_obj = self.container;\n        Rel::from_me().set(old.attr[1]);\n        true\n",
    );
    let diags = sims_antics_lint::lint_v2_cursor_targets(&src, "synth.antics").expect("lints");
    assert!(
        proposals(&src, &diags, sims_antics_lint::CURSOR_TARGET).is_empty(),
        "{diags:?}"
    );
}

#[test]
fn on_refuses_a_helper_named_like_a_target_builtin() {
    for (helper, call) in [
        ("fn look_towards(mode: i16) {}\n\n", "look_towards(2)"),
        ("fn notify_out_of_idle() {}\n\n", "notify_out_of_idle()"),
    ] {
        let src = format!(
            "{helper}{}",
            act(&format!(
                "        {call}.on(self.container);\n        true\n"
            ))
        );
        let err = compile_err(&src);
        assert!(err.contains("not the builtin"), "{err}");
        let moved = format!(
            "{helper}{}",
            act(&format!(
                "        stack_obj = self.container;\n        {call};\n        true\n"
            ))
        );
        let diags =
            sims_antics_lint::lint_v2_cursor_targets(&moved, "synth.antics").expect("lints");
        assert!(
            proposals(&moved, &diags, sims_antics_lint::CURSOR_TARGET).is_empty(),
            "{diags:?}"
        );
    }
}

#[test]
fn on_takes_only_the_modes_and_flags_that_name_an_object() {
    for (body, want) in [
        (
            "        look_towards(4).on(self.id);\n        true\n",
            "acts on the cursor's object",
        ),
        (
            "        Rel::from_me().neighborhood().on(self.id).set(1);\n        true\n",
            "neighbor ID",
        ),
        (
            "        Rel::to_me().flags(2).on(self.id).set(1);\n        true\n",
            "neighbor ID",
        ),
        (
            "        look_towards(2).on::<i16>(self.id);\n        true\n",
            "takes no type arguments",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}: {err}");
    }
    let err = compile_err(&object(
        "    const MODE: i16 = 2;\n\n    #[bhav(id = 4400)]\n    fn act(&mut self, lot: &mut Lot) -> bool {\n        look_towards(MODE).on(self.id);\n        true\n    }\n",
    ));
    assert!(err.contains("takes a literal mode"), "{err}");
}

#[test]
fn on_names_the_object_of_an_old_relationship() {
    let sugar = object(
        "    #[bhav(id = 4400, args = 1)]\n    fn act(&mut self, mut n: i16) -> bool {\n        Rel::from_me().legacy().on(self.container).set(n);\n        true\n    }\n",
    );
    let cursor = object(
        "    #[bhav(id = 4400, args = 1)]\n    fn act(&mut self, mut n: i16) -> bool {\n        stack_obj = self.container;\n        Rel::from_me().legacy().set(n);\n        true\n    }\n",
    );
    assert_same_bytes(&sugar, &cursor);
}

#[test]
fn the_walk_rule_renames_no_path_segment() {
    let src = format!(
        "enum Mode {{\n    stack_obj = 1,\n    p = 2,\n}}\n\n{}",
        act(
            "        stack_obj = 0;\n        while SetToNext::person().step() {\n            let p: Object = stack_obj;\n            if self.glow == 9 {\n                self.glow = Mode::stack_obj as i16;\n            }\n            p.attr[1] = 2;\n        }\n        true\n",
        )
    );
    let diags = sims_antics_lint::lint_v2_cursor_walks(&src, "synth.antics").expect("lints");
    let fixed = proposals(&src, &diags, sims_antics_lint::CURSOR_WALK);
    assert_eq!(fixed.len(), 1, "{diags:?}");
    assert!(
        fixed[0].contains("for p in SetToNext::person() {")
            && fixed[0].contains("Mode::stack_obj as i16"),
        "{}",
        fixed[0]
    );
}

#[test]
fn more_walk_and_target_shapes_build_their_cursor_bytes() {
    for (sugar, cursor) in [
        (
            "        #[stack_obj] 'w: for o in SetToNext::all() {\n            if o.attr[1] == 0 {\n                continue 'w;\n            }\n            self.glow += 1;\n        }\n        true\n",
            "        stack_obj = 0;\n        'w: while SetToNext::all().step(&mut stack_obj) {\n            if stack_obj.attr[1] == 0 {\n                continue 'w;\n            }\n            self.glow += 1;\n        }\n        true\n",
        ),
        (
            "        let _ = Route::to_global(4).on(self.id).run();\n        true\n",
            "        stack_obj = self.id;\n        let _ = Route::to_global(4).run();\n        true\n",
        ),
        (
            "        GoToRelative::at(RelLocation::Behind).on(self.id).run()?;\n        true\n",
            "        stack_obj = self.id;\n        GoToRelative::at(RelLocation::Behind).run()?;\n        true\n",
        ),
    ] {
        assert_same_bytes(&act(sugar), &act(cursor));
    }
}

#[test]
fn walks_refuse_moves_from_nested_walks_targets_and_helpers() {
    for body in [
        "        for o in SetToNext::person() {\n            for p in SetToNext::all() {\n                p.attr[1] = 1;\n            }\n        }\n        true\n",
        "        for o in SetToNext::person() {\n            notify_out_of_idle().on(self.id);\n        }\n        true\n",
    ] {
        let err = compile_err(&act(body));
        assert!(
            err.contains("moves the cursor inside a 'SetToNext' walk"),
            "{err}"
        );
    }
    let helper = format!(
        "fn hop() {{\n    stack_obj = 0;\n}}\n\n{}",
        act(
            "        for o in SetToNext::person() {\n            hop();\n        }\n        true\n"
        )
    );
    let err = compile_err(&helper);
    assert!(
        err.contains("moves the cursor inside a 'SetToNext' walk"),
        "{err}"
    );
}
