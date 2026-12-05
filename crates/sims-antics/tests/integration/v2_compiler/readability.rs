//! Readability: loops, ranges, consts, fields, zero-`raw` builtins and their diagnostics.

use super::*;

// ---------------------------------------------------------------------------
// PR D: readability, zero-`raw` builtins, and proof-friendly lowering
// ---------------------------------------------------------------------------

const READABILITY_LIVE_V2: &str = r#"const BASE = 3;

#[bitflags]
enum Marks {
    Low = 1,
    High = 14,
}

struct CountingFrame {
    fwd: i16,
    rev: i16,
    incl: i16,
    dyn_sum: i16,
    banded: i16,
    looped: i16,
    uninit: i16,
    tail: i16,
    is_me: i16,
    not_other: i16,
    age: i16,
    persons: i16,
    objs: i16,
    flagged: i16,
    rnd: i16,
    hand_empty: i16,
    limit: i16,
    seen_self: i16,
}

impl Default for CountingFrame {
    fn default() -> Self {
        Self {
            fwd: 0,
            rev: 0,
            incl: 0,
            dyn_sum: 0,
            banded: 0,
            looped: 0,
            uninit: 0,
            tail: 0,
            is_me: 0,
            not_other: 0,
            age: 0,
            persons: 0,
            objs: 0,
            flagged: 0,
            rnd: 0,
            hand_empty: 0,
            limit: 4,
            seen_self: 0,
        }
    }
}

impl Object for CountingFrame {
    const NAME: &str = "Counting Frame";
    const GUID: u32 = 0x7F40_0001;

    fn init(&mut self, lot: &Lot) {
        for i in 0..5 {
            self.fwd += i;
        }
        for i in (0..5).rev() {
            self.rev = self.rev * 2 + i;
        }
        for i in 1..=STEP {
            self.incl += i;
        }
        let n = self.limit;
        for i in BASE..n {
            self.dyn_sum += i;
        }
        let a = band(-3);
        let b = band(0);
        let c = band(15);
        let d = band(20);
        self.banded = a * 1000 + b * 100 + c * 10 + d;
        let k = 0;
        loop {
            k += 1;
            if k == 7 {
                break;
            }
        }
        self.looped = k;
        let u: i16;
        u = 9;
        self.uninit = u;
        if above(self.limit, 3) {
            self.tail = 1;
        }
        if self.is_type(0x7F40_0001) {
            self.is_me = 1;
        }
        if !self.is_type(OTHER_KIND) {
            self.not_other = 1;
        }
        for p in lot.sims() {
            self.persons += 1;
        }
        for o in lot.objects() {
            self.objs += 1;
        }
        self.flags.set(Marks::High);
        if self.flags.contains(Marks::High) {
            self.flagged = 1;
        }
        self.flags.clear(Marks::High);
        if self.flags.contains(Marks::High) {
            self.flagged = 2;
        }
        self.rnd = 5;
        random(&mut self.rnd, 1);
    }
}

impl CountingFrame {
    const STEP = 2;
    const OTHER_KIND = 0x7F40_0999;

    fn band(x: i16) -> i16 {
        let r = 0;
        match x {
            -5..0 => {
                r = 1;
            }
            0..=9 => {
                r = 2;
            }
            10..20 => {
                r = 3;
            }
            _ => {
                r = 4;
            }
        }
        return r;
    }

    fn above(x: i16, lim: i16) -> bool {
        let d = x - lim;
        return d > 0;
    }

    #[bhav(id = 4300, label = "Probe")]
    fn probe(&mut self, sim: &mut Sim) {
        self.age = sim.age;
        if sim.person[58] == 25 {
            self.age += 100;
        }
        if sim.hand == 0 {
            self.hand_empty = 1;
        }
        let s = stack_obj;
        if s.is_type(0x7F40_0001) {
            self.seen_self = 1;
        }
    }
}
"#;

#[test]
fn readability_loops_ranges_consts_fields_and_builtins_run_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("counting.antics", READABILITY_LIVE_V2, &cfg)
        .expect("compile counting frame");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0001, 4, 4);
    let attr = |vm: &V2VmFixture, i: usize| vm.obj_attr(o, i);
    assert_eq!(attr(&vm, 0), 10, "for i in 0..5 sums 0..=4");
    assert_eq!(
        attr(&vm, 1),
        98,
        "(0..5).rev() visits 4, 3, 2, 1, 0 in order"
    );
    assert_eq!(attr(&vm, 2), 3, "1..=STEP with an object const bound");
    assert_eq!(
        attr(&vm, 3),
        3,
        "BASE..n with a module const and a runtime bound"
    );
    assert_eq!(
        attr(&vm, 4),
        1234,
        "range match arms (negative, inclusive, exclusive, _)"
    );
    assert_eq!(attr(&vm, 5), 7, "loop {{ }} with break");
    assert_eq!(attr(&vm, 6), 9, "let u: i16; then assign");
    assert_eq!(attr(&vm, 7), 1, "tail-return bool helper as a condition");
    assert_eq!(attr(&vm, 8), 1, "self.is_type(own GUID)");
    assert_eq!(attr(&vm, 9), 1, "!self.is_type(GUID const)");
    assert_eq!(attr(&vm, 11), 1, "lot.sims() visits the one Sim");
    assert_eq!(
        attr(&vm, 12),
        2,
        "lot.objects() visits the Sim and this object"
    );
    assert_eq!(
        attr(&vm, 13),
        1,
        "self.flags set/contains/clear with any bitflags"
    );
    assert_eq!(attr(&vm, 14), 0, "random(&mut x, 1) writes 0");
    assert_eq!(attr(&vm, 16), 4);

    assert!(vm.try_run_tree(o, 4300, 0).expect("probe runs"));
    assert_eq!(attr(&vm, 10), 125, "sim.age and sim.person[58]");
    assert_eq!(attr(&vm, 15), 1, "sim.hand is empty");
    assert_eq!(attr(&vm, 17), 1, "stack_obj read + ObjectId.is_type");

    // Proof-friendly shapes: a literal range that runs counts bottom-tested (its step is the
    // test, last), a non-literal one is one node per iteration, `loop` has no
    // condition node, and tail-return bool helpers inline without a wrapper loop.
    let expanded =
        sims_antics::v2::expand_v2_source_to_objects("counting.antics", READABILITY_LIVE_V2, &cfg)
            .expect("expand counting frame");
    let air = &expanded[0].air_source;
    for needle in [
        // The four `for i` loops share one local (backend coalescing of one source name).
        "let __v_i_0 = 0;\n    while true {\n        my.attr[0] += __v_i_0;\n        if !__v_i_0 inc_lt 5 {",
        "__v_i_0 := 4;\n    while true {",
        "if !__v_i_0 dec_gt -1 {",
        "__v_i_0 := 1;\n    while true {\n        my.attr[2] += __v_i_0;\n        if !__v_i_0 inc_lt 3 {",
        "let __range_4 = my.attr[16];\n    __v_i_0 := 2;\n    while __v_i_0 inc_lt __range_4 {",
        // Single-pass helper wrappers unwrap; dead flags go and copies forward.
        "let __v_a_6 = 1;\n    let __v_b_10 = 2;\n    let __v_c_14 = 3;\n    let __v_d_18 = 4;",
        "while true {\n        __v_k_24 += 1;",
        "my.attr[6] := 9;",
        "__v_d_18 -= 3;\n    if __v_d_18 > 0 {\n        my.attr[7] := 1;",
        "if !test_object_type(0x7f400999, object: my.id) {",
        // Loop bodies that cannot read the stack object step `stack_obj` itself.
        "stack_obj := 0;\n    while set_to_next(person, dest: stack_obj) {",
        "stack_obj := 0;\n    while set_to_next(all, dest: stack_obj) {",
        "my.data[8] flag_set 14;",
        "random(my.attr[14], 1);",
        "stack.attr[10] := my.person[58];",
        "if my.slot[0] == 0 {",
    ] {
        assert!(air.contains(needle), "missing:\n{needle}\n---\n{air}");
    }
    assert!(
        !air.contains("__ret_above"),
        "tail helper must not use a wrapper:\n{air}"
    );
    assert!(
        !air.contains("let __v_i_1") && !air.contains("__fn_ret"),
        "{air}"
    );
}

const READABILITY_SHAPE_V2: &str = r#"enum Mode {
    Quiet = 0,
    Loud = 1,
}

struct ShapeProbe {
    n: i16,
    got: i16,
}

impl Default for ShapeProbe {
    fn default() -> Self {
        Self {
            n: 0,
            got: 0,
        }
    }
}

impl Object for ShapeProbe {
    const NAME: &str = "Shape Probe";
    const GUID: u32 = 0x7F40_0010;

    fn init(&mut self) {
        self.helper();
        if !self.helper() {
            self.n = 9;
        }
        self.framed(4);
    }
}

impl ShapeProbe {
    const KIND = 0x7F40_0011;
    const TABLE = 301;

    fn pick(&mut self, mode: Mode) {
        if mode == Mode::Loud {
            self.n = 1;
        } else {
            self.n = 2;
        }
    }

    #[bhav(id = 4096, label = "Pinned")]
    fn pinned(&mut self) -> bool {
        return true;
    }

    #[bhav(label = "Helper")]
    fn helper(&mut self) -> bool {
        return true;
    }

    #[bhav(label = "Framed", args = 3, locals = 2, format = 0x8002, revision = 5)]
    fn framed(&mut self, a: i16) {
        self.n = a;
    }

    #[bhav(id = 4200, label = "Builtins")]
    fn builtins(&mut self, sim: &mut Sim, lot: &mut Lot, world: &World, advert: &mut Advert) -> bool {
        let icon: i16 = 0;
        PushInteraction::new(2, 1).priority(50).flags(4).icon(icon).run();
        RunTreeByName::new(TABLE, 3).mode(1).global().run();
        GoToRelative::at(-1).facing(2).options(1).run();
        Inventory::new(1, 2, KIND).flags(3).run();
        refresh(stack_obj, 2);
        action_label(TABLE, 4);
        show_string(TABLE, 5);
        Headline::new(1, 2).duration(-1).on_stack_obj().local(icon).run();
        SpecialEffect::new(1).duration(10).size(2).str_index(3).run();
        breakpoint();
        breakpoint(self.n);
        if !GoToRelative::at(0).facing(1).run() {
            return false;
        }
        Anim::new(7).flags(0x10).events(1).play();
        for event in Anim::new(8).events(2).event_param() {
            self.got = event;
        }
        for ev in Anim::new(9).events(1) {
            if ev == 3 {
                break;
            }
        }
        if Anim::new(10).step() {
            self.n = 4;
        }
        grab();
        drop();
        notify_out_of_idle();
        if find_best_interaction() {
            gosub_found_action();
        }
        let Some(_o) = CreateObject::new(KIND).at(0).spawn() else {
            return false;
        };
        self.n = 5;
        self.pick(Mode::Loud);
        advert.delta[2] = 10;
        advert.personality[3] = -5;
        advert.minimum[Motive::Energy] = 1;
        sim.person[40] = 3;
        refresh(sim, 0);
        random(&mut self.n, global[3]);
        return true;
    }

    #[bhav(id = 4204, label = "Spawn Stack")]
    fn spawn_stack(&mut self, sim: &mut Sim, lot: &mut Lot) {
        if CreateObject::new(KIND).at(0).spawn_into_stack() {
            self.n = 5;
        }
        CreateObject::new(KIND).at(0).spawn_into_stack();
    }

    #[bhav(id = 4201, label = "Raw Safe")]
    fn raw_safe(&mut self, sim: &mut Sim) {
        raw { my.attr[0] := 1; call 256(temps); }
        self.n = 1;
    }

    #[bhav(id = 4202, label = "Raw Clobber")]
    fn raw_clobber(&mut self, sim: &mut Sim, lot: &Lot) {
        raw { set_to_next(all); }
        self.n = 1;
    }

    #[bhav(id = 4203, label = "Manual Stack")]
    fn manual_stack(&mut self, sim: &mut Sim) {
        let keep = stack_obj;
        stack_obj = sim;
        stack_obj = keep;
        self.n = 2;
    }
}
"#;

#[test]
fn readability_builtins_animate_frame_and_raw_lower_exactly() {
    let cfg = PackResolverConfig::default();
    // Everything must also encode: the `.air` text below is accepted by the `.air` compiler.
    compile_v2_source("shape.antics", READABILITY_SHAPE_V2, &cfg).expect("compile shape probe");
    let expanded =
        sims_antics::v2::expand_v2_source_to_objects("shape.antics", READABILITY_SHAPE_V2, &cfg)
            .expect("expand shape probe");
    let air = &expanded[0].air_source;
    for needle in [
        // Pinned private IDs are reserved before init/main take the lowest free ones.
        "tree 4097 \"Init\" {",
        "tree 4098 \"Main\" {",
        "tree 4096 \"Pinned\" {",
        // Argless calls pass the caller's temps ([0xFF; 8]).
        "if call 4099(temps) {\n    }\n    if !call 4099(temps) {",
        "tree 4100 \"Framed\" (args: 3, locals: 2, format: 0x8002, revision: 5) {",
        // `icon:` sets flag 0x01 (the icon is read from the named local).
        "push_interaction(menu: 2, object: 1, priority: 50, flags: 5, icon: __v_icon_0);",
        "run_tree_by_name(table: 301, index: 3, mode: 1, global: true);",
        "go_to_relative(location: -1, facing: 2, options: 1);",
        "manage_inventory(op: 1, kind: 2, flags: 3, guid: 0x7f400011);",
        // In a Sim-on-object tree `me` is the Sim; the object is the stack object.
        "refresh(target: stack_obj, mode: 2);",
        "refresh(target: me, mode: 0);",
        // A global range would receive the draw, so it is copied first.
        "= global[3];\n    random(stack.attr[0], __",
        "action_string(table: 301, index: 4);",
        "show_string(table: 301, index: 5);",
        "set_headline(kind: 1, index: 2, duration: -1, options: 0, stack_obj: true, local: __v_icon_0);",
        "special_effect(duration: 10, kind: 1, size: 2, flags: 0, str_index: 3);",
        "breakpoint();\n    breakpoint(stack.attr[0]);",
        "if !go_to_relative(location: 0, facing: 1, options: 0) {\n        return false;",
        "while !animate(clip: 7, table: 0, flags: 0x10, events: 1) {\n    }",
        "while !animate(clip: 8, table: 0, flags: 0x00, events: 2) {\n        stack.attr[1] := param[0];",
        "while !animate(clip: 9, table: 0, flags: 0x20, events: 1, local: __v_ev_1) {\n        if __v_ev_1 == 3 {\n            break;",
        "if animate(clip: 10, table: 0, flags: 0x00, events: 0) {",
        // `notify_out_of_idle()` pads its operand with 0xFF like the original.
        "op 0x0004 (0, 0, 0, 0, 0, 0, 0, 0);\n    op 0x0005 (0, 0, 0, 0, 0, 0, 0, 0);\n    notify_idle() pad 0xff;",
        // `find_best_interaction()` leaves its pick in stack_obj for `gosub_found_action()`.
        "if op 0x0003 (0, 0, 0, 0, 0, 0, 0, 0) {\n        op 0x001e (0, 0, 0, 0, 0, 0, 0, 0);\n    }",
        // `create_object` via `spawn_into_stack` leaves the new object in stack_obj.
        "if create_object(0x7f400011, mode: 0, flags: 0x00) {",
        "create_object(0x7f400011, mode: 0, flags: 0x00);",
        // `pick(Mode::Loud)`: the literal enum compare folds away.
        ";\n    stack.attr[0] := 1;\n    scope(12, 2) := 10;",
        "scope(28, 3) := -5;\n    scope(29, 5) := 1;",
        "my.person[40] := 3;",
        // A raw block that only writes attributes and calls a BHAV keeps no dead self save.
        "tree 4201 \"Raw Safe\" {\n    my.attr[0] := 1;\n    call 256(temps);\n    stack.attr[0] := 1;",
        // A raw block leaves `stack_obj` where it put it (no restore), so nothing reads the
        // entry save and it is never emitted.
        "tree 4202 \"Raw Clobber\" {\n    set_to_next(all);\n    stack.attr[0] := 1;",
        // Switching away and straight back is dropped by the backend pass, with the saves.
        "tree 4203 \"Manual Stack\" {\n    stack.attr[0] := 2;\n    return true;",
    ] {
        assert!(air.contains(needle), "missing:\n{needle}\n---\n{air}");
    }
    assert!(
        !air.contains("1 == 1"),
        "no always-true condition nodes:\n{air}"
    );
    assert!(
        !air.contains("Mode"),
        "folded compare leaves no enum test:\n{air}"
    );

    // Existing helpers and trees keep their names: a user `fn drop` / `tree grab` wins over
    // the new builtins of the same name.
    let src = r#"struct Shadow {
    n: i16,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for Shadow {
    const NAME: &str = "Shadow";
    const GUID: u32 = 0x7F40_0012;

    fn init(&mut self) {
        self.drop(3);
        self.grab();
    }
}

impl Shadow {
    fn drop(&mut self, x: i16) {
        self.n = x;
    }

    #[bhav(label = "Grab")]
    fn grab(&mut self) -> bool {
        return true;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("shadow.antics", src, &cfg)
        .expect("expand shadow");
    let air = &expanded[0].air_source;
    assert!(air.contains("my.attr[0] := 3;"), "{air}");
    assert!(air.contains("(temps)"), "{air}");
    assert!(!air.contains("op 0x"), "{air}");
}

#[test]
fn readability_negative_diagnostics() {
    let cfg = PackResolverConfig::default();
    let expect_err = |name: &str, src: &str, needle: &str| {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(err.span.is_some(), "{name}: expected a span: {err}");
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    };
    // `hooks` go in `impl Object for Neg`, `members` in `impl Neg`.
    let obj_with = |hooks: &str, members: &str| {
        format!(
            "struct Neg {{\n    n: i16,\n}}\n\nimpl Default for Neg {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for Neg {{\n    const NAME: &str = \"Neg\";\n    const GUID: u32 = 0x7F40_0020;\n{hooks}\n}}\n\nimpl Neg {{\n{members}\n}}\n"
        )
    };
    let obj = |members: &str| obj_with("", members);
    let init = |body: &str| {
        obj_with(
            &format!("    fn init(&mut self) {{\n    {body}\n    }}"),
            "",
        )
    };
    let sim_tree = |body: &str| {
        obj(&format!(
            "    #[bhav] fn t(&mut self, sim: &mut Sim) {{\n{body}\n    }}"
        ))
    };

    // Loops and ranges.
    expect_err(
        "range_mut.antics",
        &init("for i in 0..3 { i = 2; }"),
        "range loop variable 'i' is read-only",
    );
    expect_err(
        "range_empty.antics",
        &init("match self.n { 3..3 => { } _ => { } }"),
        "empty range pattern",
    );
    expect_err(
        "range_overlap.antics",
        &init("match self.n { 0..=4 => { } 3..9 => { } _ => { } }"),
        "overlaps an earlier match arm",
    );
    expect_err(
        "range_value_overlap.antics",
        &init("match self.n { 2 => { } 0..5 => { } _ => { } }"),
        "overlaps an earlier match arm",
    );
    expect_err(
        "let_uninit_untyped.antics",
        &init("let x;"),
        "needs a type ('let x: i16;')",
    );

    // Consts.
    expect_err(
        "dup_const.antics",
        &obj("    const A = 1;\n    const A = 2;"),
        "duplicate const",
    );
    expect_err(
        "guid_const_value.antics",
        &obj_with(
            "    fn init(&mut self) { self.n = KIND; }",
            "    const KIND = 0x7F40_0021;",
        ),
        "does not fit in i16; use it where a GUID is expected",
    );

    // #[frame].
    expect_err(
        "frame_args.antics",
        &obj("    #[frame(args = 1)]\n    #[bhav] fn t(&mut self, a: i16, b: i16) { }"),
        "is below its 2 positional parameter(s)",
    );
    expect_err(
        "frame_format.antics",
        &obj("    #[frame(format = 0x8009)]\n    #[bhav] fn t(&mut self) { }"),
        "not a supported BHAV format",
    );
    {
        // The hint is the retired `object` block's own: v3.0's `impl` parser reports a
        // `#[frame]` on an inline fn without it.
        let _legacy = sims_antics::v2::legacy_syntax_scope();
        expect_err(
            "frame_on_fn.antics",
            "object \"Neg\" {\n    guid: 0x7F40_0020;\n    state n: i16;\n    #[frame(args = 1)]\n    fn f() { }\n}\n",
            "mark the fn '#[bhav]'",
        );
    }

    // Builtins.
    expect_err(
        "builtin_named.antics",
        &sim_tree("show_string(table: 301, line: 2);"),
        "named call argument 'table: ...' is not supported",
    );
    expect_err(
        "builtin_arity.antics",
        &sim_tree("show_string(301);"),
        "expects 2 positional arguments",
    );
    expect_err(
        "builtin_range.antics",
        &sim_tree("action_label(301, 300);"),
        "action_label index 300 out of range 0..=255",
    );
    expect_err(
        "builtin_runtime.antics",
        &sim_tree("action_label(self.n, 1);"),
        "action_label table must be a compile-time constant",
    );
    expect_err(
        "builtin_local.antics",
        &sim_tree("PushInteraction::new(1, 0).icon(self.n).run();"),
        "PushInteraction::icon() must name an i16 local",
    );
    expect_err(
        "animate_local.antics",
        &sim_tree("Anim::new(1).play(&mut 4);"),
        "must name an i16 local variable",
    );
    expect_err(
        "op_args.antics",
        &sim_tree("grab(1);"),
        "grab() takes no arguments",
    );
    expect_err(
        "random_into_target.antics",
        &sim_tree("random(&mut 3, 4);"),
        "not a valid assignment target",
    );
    expect_err(
        "is_type_on_i16.antics",
        &sim_tree("if self.n.is_type(0x7F40_0020) { }"),
        "'.is_type(...)' needs an object handle",
    );
    expect_err(
        "is_type_runtime_guid.antics",
        &sim_tree("if self.is_type(self.n) { }"),
        "expected a GUID literal (0x...) or a const",
    );
    expect_err(
        "event_readonly.antics",
        &sim_tree("for e in Anim::new(1).events(1).event_param() { e = 2; }"),
        "the animation event 'e' is read-only",
    );
    expect_err(
        "event_local_readonly.antics",
        &sim_tree("for e in Anim::new(1) { e = 2; }"),
        "the animation event 'e' is read-only",
    );
    expect_err(
        "animate_flag_local.antics",
        &sim_tree("Anim::new(1).flags(0x20).play();"),
        "store events in a local",
    );
    expect_err(
        "push_object_local.antics",
        &sim_tree("PushInteraction::new(1, 0).flags(2).run();"),
        "reads the object from a local slot",
    );
    expect_err(
        "push_icon_flag.antics",
        &sim_tree("PushInteraction::new(1, 0).flags(1).run();"),
        "icon",
    );
    expect_err(
        "effect_local.antics",
        &sim_tree("SpecialEffect::new(0).duration(1).flags(0x20).run();"),
        "reads the duration from a local slot",
    );
    expect_err(
        "builtin_guid_const.antics",
        &obj(
            "    const KIND = 0x7F40_0021;\n\n    #[bhav] fn t(&mut self, sim: &mut Sim) {\n        action_label(KIND, 1);\n    }",
        ),
        "const 'KIND' (0x7f400021) does not fit in i16",
    );
    expect_err(
        "range_random_into.antics",
        &init("for i in 0..3 { random(&mut i, 2); }"),
        "range loop variable 'i' is read-only",
    );
    expect_err(
        "range_animate_local.antics",
        &sim_tree("for i in 0..3 { Anim::new(1).play(&mut i); }"),
        "range loop variable 'i' is read-only",
    );
    expect_err(
        "range_nested_bound_borrow.antics",
        &obj_with(
            "    fn init(&mut self) { for i in 0..3 { for j in bump(&mut i)..4 { } } }",
            "    fn bump(x: &mut i16) -> i16 { *x += 1; return 2; }",
        ),
        "range loop variable 'i' is read-only",
    );
    expect_err(
        "frame_format_args.antics",
        &obj(
            "    #[frame(format = 0x8000)]\n    #[bhav] fn t(&mut self, a: i16, b: i16, c: i16, d: i16, e: i16) { }",
        ),
        "allows at most 4 arguments, not 5",
    );
    expect_err(
        "frame_format_pinned_args.antics",
        &obj("    #[frame(args = 6, format = 0x8001)]\n    #[bhav] fn t(&mut self) { }"),
        "allows at most 4 arguments, not 6",
    );

    // Folded conditions still check what they fold away.
    expect_err(
        "fold_if_dead.antics",
        &init("if true { } else { missing(); }"),
        "unknown function 'missing'",
    );
    expect_err(
        "fold_while_dead.antics",
        &init("while 1 == 2 { missing(); }"),
        "unknown function 'missing'",
    );
    expect_err(
        "fold_enum_order.antics",
        &format!(
            "enum E {{ A = 0, B = 1 }}\n{}",
            obj_with(
                "    fn init(&mut self) { if E::A < E::B { self.n = 1; } }",
                ""
            )
        ),
        "ordering comparison is not supported",
    );

    // Fields.
    expect_err(
        "advert_range.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, advert: &mut Advert) {\nadvert.minimum[16] = 1;\n    }",
        ),
        "motive index 16 out of 0..16 range",
    );
    expect_err(
        "sim_field.antics",
        &sim_tree("sim.shoes = 1;"),
        "cannot assign to 'sim.shoes'",
    );
    expect_err(
        "sim_hand_write.antics",
        &sim_tree("sim.hand = 0;"),
        "'sim.hand' is read-only",
    );
    expect_err(
        "sim_slot_write.antics",
        &sim_tree("sim.slot[2] = 0;"),
        "'sim.slot[i]' is read-only",
    );
    expect_err(
        "flags_typed.antics",
        "#[bitflags]\nenum M {\n    A = 1,\n}\n\n#[bitflags]\nenum K {\n    B = 1,\n}\n\n#[derive(Default)]\nstruct Neg {\n    n: i16,\n    m: M,\n}\n\nimpl Object for Neg {\n    const NAME: &str = \"Neg\";\n    const GUID: u32 = 0x7F40_0020;\n\n    fn init(&mut self) {\n        self.m.set(K::B);\n    }\n}\n",
        "type mismatch",
    );
}
