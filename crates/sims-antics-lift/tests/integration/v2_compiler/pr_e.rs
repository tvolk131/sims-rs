//! Expression `match`, coalescing, zero-`raw` gaps, multi-variant IFFs and helper arguments.

use super::*;

// ===========================================================================
// PR E: zero-raw gaps, expression `match`, multi-variant IFF, backend pass
// ===========================================================================

/// The BHAV `tree`'s local count in a compiled object.
pub(super) fn bhav_locals(obj: &CompiledObject, tree: u16) -> u16 {
    let iff = Iff::parse(obj.iff_bytes.clone()).expect("IFF parse");
    let chunk = iff.get(b"BHAV", tree).expect("BHAV present");
    Behavior::parse(iff.data(chunk)).expect("BHAV parse").locals
}

const PR_E_MATCH_V2: &str = r#"enum Mode {
    Off,
    Low,
    High
}

struct MatchProbe {
    mode: Mode,
    r0: i16,
    r1: i16,
    r2: i16,
    r3: i16,
    r4: i16,
    r5: i16,
    r6: i16,
}

impl Default for MatchProbe {
    fn default() -> Self {
        Self {
            mode: Mode::Off,
            r0: 0,
            r1: 0,
            r2: 0,
            r3: 0,
            r4: 0,
            r5: 0,
            r6: 0,
        }
    }
}

impl Object for MatchProbe {
    const NAME: &str = "Match Probe";
    const GUID: u32 = 0x7F40_0110;

    fn init(&mut self) {
        self.mode = Mode::Low;
        self.r0 = pick(Mode::High);
        match DEFAULT {
            1 => {
                self.r1 = 100;
            }
            2 => {
                self.r1 = 200;
            }
            _ => {
                self.r1 = 300;
            }
        }
    }
}

impl MatchProbe {
    const DEFAULT = 2;

    fn pick(mode: Mode) -> i16 {
        return match mode {
            Mode::Off => 0,
            Mode::Low => 10,
            Mode::High => 20
        };
    }

    fn band(x: i16) -> i16 {
        return match x {
            -32768..=-1 => -1,
            0 => 0,
            1..=9 => 1,
            _ => 2
        };
    }

    #[bhav(id = 4300, label = "Probe")]
    fn probe(&mut self, sim: &mut Sim, n: i16) {
        self.r2 = band(n);
        self.r3 = match self.mode {
            Mode::Off => n,
            Mode::Low => n * 2,
            Mode::High => n + 100
        };
        let big = match n {
            0 => self.r3 > 3,
            _ => n > 5
        };
        self.r4 = 0;
        if big {
            self.r4 = 1;
        }
        self.r5 = pick(self.mode);
        self.r6 = 0;
        for i in 0..3 {
            self.r6 += i;
        }
        for i in 0..n {
            self.r6 += 1;
        }
    }
}
"#;

#[test]
fn pr_e_expression_match_and_coalescing_run_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("match.antics", PR_E_MATCH_V2, &cfg).expect("compile match probe");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0110, 4, 4);
    assert_eq!(
        vm.obj_attr(o, 1),
        20,
        "pick(Mode::High) folds to the High arm"
    );
    assert_eq!(
        vm.obj_attr(o, 2),
        200,
        "a const scrutinee selects one statement arm"
    );
    for (n, band, r3, big, r6) in [
        (0, 0, 0, 0, 3),
        (7, 1, 14, 1, 10),
        (-4, -1, -8, 0, 3),
        (12, 2, 24, 1, 15),
    ] {
        assert!(vm.try_run_tree(o, 4300, n).expect("probe runs"), "n = {n}");
        assert_eq!(vm.obj_attr(o, 3), band, "band({n}) by range arms");
        assert_eq!(
            vm.obj_attr(o, 4),
            r3,
            "enum scrutinee, arithmetic arms (n = {n})"
        );
        assert_eq!(vm.obj_attr(o, 5), big, "bool-valued match (n = {n})");
        assert_eq!(vm.obj_attr(o, 6), 10, "pick(self.mode) at runtime");
        assert_eq!(vm.obj_attr(o, 7), r6, "two `for i` loops (n = {n})");
    }

    let air = &sims_antics::v2::expand_v2_source_to_objects("match.antics", PR_E_MATCH_V2, &cfg)
        .expect("expand match probe")[0]
        .air_source();
    // Operand scrutinees are tested in place; constant ones fold.
    assert!(!air.contains("__match"), "{air}");
    assert!(!air.contains("== 2 {"), "the DEFAULT match folds:\n{air}");
    assert!(air.contains("my.attr[1] := 20;"), "{air}");
    assert!(air.contains("my.attr[2] := 200;"), "{air}");
    // The two `i` bindings share a local, and compiler temps share slots with each other.
    assert!(
        !air.contains("let __v_i_") || air.matches("let __v_i_").count() == 1,
        "{air}"
    );
    assert!(bhav_locals(&obj, 4300) <= 4, "{air}");
}

const PR_E_GAPS_V2: &str = r#"struct GapProbe {
    ages: i16,
    visitors: i16,
    kinds: i16,
    slot0: i16,
    flag2: i16,
    counter: i16,
    twice: i16,
    seen: i16,
}

impl Default for GapProbe {
    fn default() -> Self {
        Self {
            ages: 0,
            visitors: 0,
            kinds: 0,
            slot0: 0,
            flag2: 0,
            counter: 0,
            twice: 0,
            seen: 0,
        }
    }
}

impl Object for GapProbe {
    const NAME: &str = "Gap Probe";
    const GUID: u32 = 0x7F40_0120;
}

impl GapProbe {
    #[interaction("Poke")]
    fn poke(&mut self, sim: &mut Sim) {
        return true;
    }

    #[bhav(id = 4300, label = "People")]
    fn people(&mut self, sim: &mut Sim, lot: &Lot) {
        self.ages = 0;
        self.visitors = 0;
        self.kinds = 0;
        for p in lot.sims() {
            self.ages += p.age;
            if p.is_visitor {
                self.visitors += 1;
            }
            self.kinds += p.kind + p.person[12];
            p.person[40] = 7;
        }
    }

    #[bhav(id = 4301, label = "Sprites")]
    fn sprites(&mut self, sim: &mut Sim) {
        set_dynamic_sprite(2, 1);
        self.sprite_flags[3] = 1;
        self.flag2 = self.sprite_flags[2] + self.sprite_flags[3] * 10;
        self.sprite_flags[3] = 0;
    }

    #[bhav(id = 4304, label = "Slots")]
    fn slots(&mut self, sim: &mut Sim) {
        if self.slot[0] == 0 {
            self.slot0 = 1;
        }
    }

    #[bhav(id = 4302, label = "Pusher")]
    fn pusher(&mut self, sim: &mut Sim) {
        let target = stack_obj;
        stack_obj = sim;
        PushInteraction::new(0, target).priority(2).run();
    }

    #[bhav(id = 4303, label = "Counters")]
    fn counters(&mut self, sim: &mut Sim, mut n: i16) {
        self.counter = 0;
        while inc_lt(&mut self.counter, 4) {}
        n += 5;
        self.twice = n;
        if dec_gt(&mut self.counter, 3) {
            self.seen = 1;
        }
    }
}
"#;

#[test]
fn pr_e_zero_raw_gaps_run_live() {
    let cfg = PackResolverConfig::default();
    let mut obj = compile_v2_source("gaps.antics", PR_E_GAPS_V2, &cfg).expect("compile gaps");
    assert!(
        !PR_E_GAPS_V2.contains("raw"),
        "the probe needs no raw blocks"
    );
    // v2 declares no dynamic sprites; give the definition four so scope 27 has flags to set.
    {
        let iff = Iff::parse(obj.iff_bytes.clone()).expect("IFF parse");
        let objd = iff.get(b"OBJD", 128).expect("OBJD");
        let at = objd.payload.start + 65 * 2;
        obj.iff_bytes[at..at + 2].copy_from_slice(&4i16.to_le_bytes());
    }
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0120, 4, 4);
    let sim = vm.sim_id;
    {
        let person = vm
            .world
            .objects
            .get_mut(&sim)
            .unwrap()
            .person
            .as_mut()
            .unwrap();
        person.data[32] = 1;
        person.data[65] = 3;
        person.data[12] = 4;
    }

    // Other Sims' person data from a `lot.sims()` loop, read and written.
    assert!(vm.try_run_tree(o, 4300, 0).expect("people runs"));
    assert_eq!(vm.obj_attr(o, 0), 25, "p.age");
    assert_eq!(vm.obj_attr(o, 1), 1, "p.is_visitor");
    assert_eq!(vm.obj_attr(o, 2), 7, "p.kind + p.person[12]");
    assert_eq!(vm.sim_skill(40), 7, "p.person[40] = 7");

    // Dynamic sprite flags (scope 27) and the object's own slot.
    assert!(vm.try_run_tree(o, 4301, 0).expect("sprites runs"));
    assert_eq!(vm.obj_attr(o, 4), 11, "sprite flags 2 and 3 read back");
    assert_eq!(vm.world.objects[&o].dynamic_sprites, vec![0, 0, 1, 0]);

    // `push_interaction` from a local: the object is pinned into an explicit local.
    assert!(vm.try_run_tree(o, 4302, 0).expect("pusher runs"));
    let queue = &vm.world.objects[&sim].person.as_ref().unwrap().queue;
    assert_eq!(queue.len(), 1, "one action queued");
    assert_eq!(
        queue[0].target, o as i16,
        "the local's object is the target"
    );

    // inc_lt / dec_gt and an assignable param.
    assert!(vm.try_run_tree(o, 4303, 2).expect("counters runs"));
    assert_eq!(
        vm.obj_attr(o, 5),
        3,
        "inc_lt to 4, then dec_gt 3 decrements once"
    );
    assert_eq!(
        vm.obj_attr(o, 6),
        7,
        "n += 5 writes the argument word the next read sees"
    );
    assert_eq!(vm.obj_attr(o, 7), 0, "dec_gt(4 -> 3, 3) is false");

    let air = &sims_antics::v2::expand_v2_source_to_objects("gaps.antics", PR_E_GAPS_V2, &cfg)
        .expect("expand gaps")[0]
        .air_source();
    for needle in [
        "stack_obj := __v_p_0;\n        let __fdata_1 = stack.person[58];\n        stack_obj := __self_obj;",
        ":= stack.person[32];",
        ":= stack.person[65];",
        "stack_obj := __v_p_0;\n        stack.person[40] := 7;",
        "temp[0] := 2;\n    let __fdata_1 = scope(27, 0);\n    temp[0] := 3;\n    let __arith_2 = scope(27, 0);",
        "temp[0] := 2;\n    scope(27, 0) := 1;",
        // The pinned handle lives in `local[0]` itself.
        "local[0] := stack_obj;\n    stack_obj := my.id;",
        "push_interaction(menu: 0, object: 0, priority: 2, flags: 2);",
        "while stack.attr[5] inc_lt 4 {",
        "param[0] += 5;",
        "if stack.attr[5] dec_gt 3 {",
        "if stack.slot[0] == 0 {",
    ] {
        assert!(air.contains(needle), "missing:\n{needle}\n---\n{air}");
    }
}

const PR_E_VARIANTS_V2: &str = r#"struct LampLine {
    level: i16,
    kind: i16,
}

impl Default for LampLine {
    fn default() -> Self {
        Self {
            level: 0,
            kind: 0,
        }
    }
}

impl Object for LampLine {
    const NAME: &str = "Lamp Line";
    const GUID: u32 = 0x7F40_0130;
    const PRICE: u16 = 300;
    const VARIANTS: &[Variant] = &[
        Variant {
            name: "Budget Lamp",
            guid: 0x7F40_0131,
            price: 120,
            description: "A cheaper lamp.",
            init: init_budget
        },
        Variant {
            name: "Same Lamp",
            guid: 0x7F40_0132
        },
    ];

    fn init(&mut self) {
        self.level = 5;
        self.kind = 1;
    }
}

impl LampLine {
    #[bhav(label = "Init Budget")]
    fn init_budget(&mut self) {
        self.level = 2;
        self.kind = 2;
    }
}
"#;

#[test]
fn pr_e_multi_variant_iff_runs_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("variants.antics", PR_E_VARIANTS_V2, &cfg).expect("compile");
    let iff = Iff::parse(obj.iff_bytes.clone()).expect("IFF parse");
    assert!(iff.map_error().is_none(), "rsmp is rebuilt");
    let word = |id: u16, w: usize| {
        let data = iff.data(iff.get(b"OBJD", id).expect("OBJD"));
        u16::from_le_bytes([data[w * 2], data[w * 2 + 1]])
    };
    let guid = |id: u16| u32::from(word(id, 14)) | (u32::from(word(id, 15)) << 16);
    assert_eq!(guid(128), 0x7F40_0130);
    assert_eq!(guid(129), 0x7F40_0131);
    assert_eq!(guid(130), 0x7F40_0132);
    assert_eq!(
        (word(128, 18), word(129, 18), word(130, 18)),
        (300, 120, 300)
    );
    assert_eq!(
        word(129, 43),
        4098,
        "variant init names the standalone tree"
    );
    assert_eq!(word(130, 43), word(128, 43), "no override shares the init");
    assert_eq!(word(129, 41), word(128, 41) + 1, "own catalog strings");
    let ctss = StringTable::parse(iff.data(iff.get(b"CTSS", word(129, 41)).expect("CTSS")))
        .expect("CTSS parse");
    assert_eq!(ctss.entries[0].text, "Budget Lamp");
    assert_eq!(ctss.entries[1].text, "A cheaper lamp.");
    // One BHAV pool.
    assert_eq!(iff.chunks.iter().filter(|c| &c.tag == b"BHAV").count(), 3);

    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let base = vm.spawn(0x7F40_0130, 4, 4);
    let budget = vm.spawn(0x7F40_0131, 6, 4);
    let same = vm.spawn(0x7F40_0132, 8, 4);
    assert_eq!((vm.obj_attr(base, 0), vm.obj_attr(base, 1)), (5, 1));
    assert_eq!((vm.obj_attr(budget, 0), vm.obj_attr(budget, 1)), (2, 2));
    assert_eq!((vm.obj_attr(same, 0), vm.obj_attr(same, 1)), (5, 1));

    // A source without variants is unchanged.
    let start = PR_E_VARIANTS_V2.find("    const VARIANTS").unwrap();
    let end = start + PR_E_VARIANTS_V2[start..].find("    ];\n").unwrap() + "    ];\n".len();
    let plain = format!("{}{}", &PR_E_VARIANTS_V2[..start], &PR_E_VARIANTS_V2[end..]);
    let plain = compile_v2_source("plain.antics", &plain, &cfg).expect("compile plain");
    let plain_iff = Iff::parse(plain.iff_bytes.clone()).expect("IFF parse");
    assert_eq!(
        plain_iff
            .chunks
            .iter()
            .filter(|c| &c.tag == b"OBJD")
            .count(),
        1
    );
}

#[test]
fn pr_e_helper_arguments_skip_copies_for_plain_locals() {
    let cfg = PackResolverConfig::default();
    let src = r#"struct ArgProbe {
    a: i16,
    b: i16,
}

impl Default for ArgProbe {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
        }
    }
}

impl Object for ArgProbe {
    const NAME: &str = "Arg Probe";
    const GUID: u32 = 0x7F40_0140;

    fn init(&mut self) {
        let v = 3;
        let w = 4;
        self.a = add(v, w);
        let k = 5;
        bump(k, &mut k);
        self.b = k;
    }
}

impl ArgProbe {
    fn add(x: i16, y: i16) -> i16 {
        return x + y;
    }

    fn bump(x: i16, r: &mut i16) {
        *r += x;
    }
}
"#;
    let obj = compile_v2_source("args.antics", src, &cfg).expect("compile args");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F40_0140, 4, 4);
    assert_eq!(vm.obj_attr(o, 0), 7);
    assert_eq!(
        vm.obj_attr(o, 1),
        10,
        "the borrowed local is copied before the call"
    );
    let air = &sims_antics::v2::expand_v2_source_to_objects("args.antics", src, &cfg)
        .expect("expand args")[0]
        .air_source();
    assert!(
        !air.contains("__arg_x") || air.matches("__arg_x").count() <= 2,
        "{air}"
    );
    assert!(
        !air.contains("__arg_y"),
        "plain locals are passed in place:\n{air}"
    );
}

#[test]
fn pr_e_negative_diagnostics() {
    let cfg = PackResolverConfig::default();
    // `hooks` go in `impl Object for PrE`, `members` in `impl PrE`.
    let obj_with = |hooks: &str, members: &str| {
        format!(
            "enum Mode {{\n    Off,\n    Low,\n    High\n}}\n\nstruct PrE {{\n    n: i16,\n    m: Mode,\n}}\n\nimpl Default for PrE {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: Mode::Off,\n        }}\n    }}\n}}\n\nimpl Object for PrE {{\n    const NAME: &str = \"Pr E\";\n    const GUID: u32 = 0x7F40_0150;\n{hooks}\n}}\n\nimpl PrE {{\n{members}\n}}\n"
        )
    };
    let obj = |members: &str| obj_with("", members);
    let variants =
        |list: &str| obj_with(&format!("    const VARIANTS: &[Variant] = &[{list}];"), "");
    let expect_err = |name: &str, src: &str, needle: &str| {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    };
    let init = |body: &str| obj_with(&format!("    fn init(&mut self) {{ {body} }}"), "");
    let sim_tree = |body: &str| {
        obj(&format!(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, lot: &Lot) {{ {body} }}"
        ))
    };

    // Expression match.
    expect_err(
        "match_i16_open.antics",
        &init("self.n = match self.n { 0 => 1, 1 => 2 };"),
        "exhaustive",
    );
    expect_err(
        "match_enum_open.antics",
        &init("self.n = match self.m { Mode::Off => 1, Mode::Low => 2 };"),
        "exhaustive",
    );
    expect_err(
        "match_types.antics",
        &init("self.n = match self.n { 0 => 1, _ => true };"),
        "different types",
    );
    expect_err(
        "match_block.antics",
        &init("let v = match self.n { 0 => { self.n = 1; } _ => 2 }; self.n = v;"),
        "must leave on every path",
    );
    expect_err(
        "match_block_not_let.antics",
        &init("self.n = match self.n { 0 => return, _ => 2 };"),
        "only be a branch of 'let x = if ..'",
    );
    expect_err(
        "match_empty.antics",
        &init("self.n = match self.n { };"),
        "at least one arm",
    );

    // Read-only slots and rooms; typed handles have no person data.
    expect_err(
        "slot_write.antics",
        &sim_tree("self.slot[0] = 1;"),
        "read-only",
    );
    expect_err(
        "room_write.antics",
        &sim_tree("for p in lot.sims() { p.room = 1; }"),
        "read-only",
    );
    expect_err(
        "bad_handle_field.antics",
        &sim_tree("for p in lot.sims() { self.n = p.nonsense; }"),
        "unknown field 'p.nonsense'",
    );

    // push_interaction from a handle sets the local flag itself.
    expect_err(
        "push_flag.antics",
        &sim_tree("let o = stack_obj; PushInteraction::new(0, o).flags(2).run();"),
        "implied by an object handle",
    );
    // param[n] needs a frame that has it.
    expect_err(
        "param_init.antics",
        &init("unsafe { param[0] = 1; }"),
        "param",
    );
    expect_err(
        "param_range.antics",
        &obj(
            "    #[bhav] fn t(&mut self, sim: &mut Sim, a: i16) {\n        unsafe { param[1] = 1; }\n    }",
        ),
        "param",
    );
    // inc_lt takes a mutable i16 place.
    expect_err(
        "inc_lt_value.antics",
        &init("if inc_lt(3, 4) { }"),
        "'&mut var'",
    );

    // Variants.
    expect_err(
        "variant_no_guid.antics",
        &variants("Variant { name: \"V\", price: 10 }"),
        "guid",
    );
    expect_err(
        "variant_dup_guid.antics",
        &variants("Variant { name: \"V\", guid: 0x7F40_0150 }"),
        "reuses GUID",
    );
    expect_err(
        "variant_dup_name.antics",
        &variants(
            "Variant { name: \"V\", guid: 0x7F40_0151 }, Variant { name: \"V\", guid: 0x7F40_0152 }",
        ),
        "duplicate variant 'V'",
    );
    expect_err(
        "variant_unknown_tree.antics",
        &variants("Variant { name: \"V\", guid: 0x7F40_0151, init: nowhere }"),
        "nowhere",
    );
    let multi_tile = r#"#[derive(Default)]
struct TwoTiles {}

impl Object for TwoTiles {
    const NAME: &str = "Two Tiles";
    const GUID: u32 = 0x7F40_0160;
    const MASTER_ID: u16 = 1;
    const TILES: &[Tile] = &[
        Tile {
            name: "A",
            guid: 0x7F40_0161,
            objd_id: 129,
            offset: [0, 0],
            lead: true,
            interaction_group: -1,
            shape: "cot"
        },
        Tile {
            name: "B",
            guid: 0x7F40_0162,
            objd_id: 130,
            offset: [1, 0],
            lead: false,
            interaction_group: 1,
            shape: "cot"
        },
    ];
    const VARIANTS: &[Variant] = &[
        Variant {
            name: "V",
            guid: 0x7F40_0163
        },
    ];
}
"#;
    expect_err("variant_tiles.antics", multi_tile, "multi-tile");
    expect_err(
        "variant_dup_field.antics",
        &variants("Variant { name: \"V\", guid: 0x7F40_0151, guid: 0x7F40_0152 }"),
        "duplicate variant field 'guid'",
    );
}
