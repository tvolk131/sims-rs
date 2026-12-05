//! Interop with original objects: `extern mod`, `extern bcon`, sparse states and standalone trees.

use super::*;

// ---------------------------------------------------------------------------
// PR C: Maxis interop (`extern mod` / `extern bcon`), sparse states, named BCON
// tables, and standalone `tree` declarations. All fixtures are synthetic.
// ---------------------------------------------------------------------------

const INTEROP_LAMP_V2: &str = r#"extern mod light_globals {
    #[id(256)] #[ret(temp = 0)] fn add(a: i16, b: i16) -> i16;
    #[id(257)] fn is_dark(#[temp(4)] level: i16) -> bool;
    #[id(258)] fn try_light(power: i16) -> Result;
}

extern mod lamp_semi {
    #[id(8192)] #[ret(temp = 1)] fn doubled(x: i16) -> Result<i16>;
}

#[bcon]
extern mod light_consts {
    #[addr(16521)] const table_height_flag: i16;
    #[bcon(257, 3)] const BY_CHUNK: i16;
}

struct InteropLamp {
    quality: i16,
    sum_lit: i16,
    sum_tmp: i16,
    dark: bool,
    flag: i16,
    doubled: i16,
    scored: i16,
    fridge_hits: i16,
    _pad_8: i16,
    glow: i16,
}

impl Default for InteropLamp {
    fn default() -> Self {
        Self {
            quality: 3,
            sum_lit: 0,
            sum_tmp: 0,
            dark: false,
            flag: 0,
            doubled: 0,
            scored: 0,
            fridge_hits: 0,
        }
    }
}

impl Object for InteropLamp {
    const NAME: &str = "Interop Lamp";
    const GUID: u32 = 0x7F30_0001;

    fn init(&mut self) {
        self.sum_lit = light_globals::add(2, LampTuning.cheap);
        let q = self.quality;
        self.sum_tmp = light_globals::add(q, lamp_tuning.bright);
        if light_globals::is_dark(4) {
            self.dark = true;
        }
        self.flag = light_consts.table_height_flag;
        self.doubled = lamp_semi::doubled(self.quality)?;
        light_globals::try_light(1)?;
        self.scored = self.score();
        if self.ct_is_fridge() {
            self.glow = 5;
        }
    }
}

impl InteropLamp {
    #[bcon(id = 4097, label = "LampTuning")]
    mod LampTuning {
        const cheap: i16 = 10;
        const bright: i16 = 25;
    }

    #[bhav(id = 4143, label = "CT - Is Fridge")]
    fn ct_is_fridge(&mut self) -> bool {
        return true;
    }

    #[bhav(label = "Quality Score", ret_temp = 0)]
    fn score(&mut self) -> i16 {
        if self.quality > 0 {
            return (self.quality * 24) / 5 + 1;
        } else {
            return 0;
        }
    }

    #[bhav(label = "Bump Hits")]
    fn bump(&mut self, sim: &mut Sim, n: i16) {
        self.fridge_hits += n;
    }

    #[interaction("Bump")]
    fn bump_2(&mut self, sim: &mut Sim) {
        self.bump(sim, 2);
    }
}
"#;

/// Synthetic stand-ins for Maxis global trees/constants (BHAV 256..=258, BCON 257).
const INTEROP_GLOBAL_AIR: &str = r#"
bcon 257 "LightConsts" = [0, 0, 0, 33, 0, 0, 0, 0, 0, 77];

tree 256 "Add" (args: 2) {
    temp[0] := param[0];
    temp[0] += param[1];
    return true;
}

tree 257 "Is Dark" {
    if temp[4] > 3 {
        return true;
    } else {
        return false;
    }
}

tree 258 "Try Light" (args: 1) {
    if param[0] > 0 {
        return true;
    } else {
        return false;
    }
}
"#;

/// Synthetic semi-global library (BHAV 8192).
const INTEROP_SEMI_AIR: &str = r#"
tree 8192 "Doubled" (args: 1) {
    temp[1] := param[0];
    temp[1] *= 2;
    return true;
}
"#;

const INTEROP_PROBE_V2: &str = r#"struct InteropProbe {
    quality: i16,
    flag: i16,
    got: i16,
}

impl Default for InteropProbe {
    fn default() -> Self {
        Self {
            quality: 4,
            flag: 0,
            got: 0,
        }
    }
}

impl Object for InteropProbe {
    const NAME: &str = "Interop Probe";
    const GUID: u32 = 0x7F30_0002;
}

impl InteropProbe {
    extern mod g {
        #[id(258)] fn try_light(power: i16) -> Result;
    }

    extern mod s {
        #[id(8192)] #[ret(temp = 1)] fn doubled(x: i16) -> Result<i16>;
    }

    #[bhav(id = 4200, label = "Probe")]
    fn probe(&mut self, sim: &mut Sim, p: i16) -> Result {
        g::try_light(p)?;
        self.flag = 1;
        let d = s::doubled(self.quality)?;
        self.got = d + p;
    }
}
"#;

fn find_call(
    bhav: &sims_antics::ir::BhavChunk,
    opcode: u16,
) -> &sims_formats::behavior::Instruction {
    bhav.instructions
        .iter()
        .find(|i| i.opcode == opcode)
        .unwrap_or_else(|| panic!("no call to {opcode} in '{}'", bhav.label))
}

#[test]
fn maxis_interop_extern_calls_bcon_tables_sparse_states_and_trees_lower_exactly() {
    let cfg = PackResolverConfig::default();
    let expanded =
        sims_antics::v2::expand_v2_source_to_objects("lamp.antics", INTEROP_LAMP_V2, &cfg)
            .expect("expand interop lamp");
    let air = &expanded[0].air_source;

    // Sparse state: `glow @ 9` keeps its exact slot, auto states fill 0..=7, attributes = 10,
    // and the uninitialized explicit slot is NOT zeroed by init.
    assert!(
        air.contains("attr[7] = fridge_hits, attr[9] = glow"),
        "attribute map:\n{air}"
    );
    assert_eq!(expanded[0].manifest.attributes, 10);
    assert!(!air.contains("my.attr[9] := 0;"), "{air}");
    assert!(
        air.contains("my.attr[7] := 0;"),
        "auto states still zero:\n{air}"
    );
    assert!(air.contains("my.attr[9] := 5;"), "{air}");

    // Named private BCON table (list form, numeric operands) + extern bcon (no chunk).
    assert!(
        air.contains("bcon 4097 \"LampTuning\" = [10, 25];"),
        "{air}"
    );
    assert!(
        air.contains("temp[1] := bcon[129];"),
        "lamp_tuning.bright:\n{air}"
    );
    assert!(air.contains("my.attr[4] := bcon[16521];"), "{air}");
    assert!(
        !air.contains("bcon 257"),
        "extern bcon must not emit a chunk:\n{air}"
    );

    // extern mod: literal call (const args incl. a private BCON value), temps call, temp
    // binding, `?` on Result / Result<T> (#[ret(temp = 1)]), and direct return capture.
    for needle in [
        "if call 256(2, 10) {\n    }\n    my.attr[1] := temp[0];",
        "temp[0] := my.attr[0];\n    temp[1] := bcon[129];\n    if call 256(temps) {\n    }\n    my.attr[2] := temp[0];",
        "temp[4] := 4;\n    if call 257(temps) {\n        my.attr[3] := 1;\n    }",
        "temp[0] := my.attr[0];\n    if !call 8192(temps) {\n        return error;\n    }\n    my.attr[5] := temp[1];",
        "if !call 258(1) {\n        return error;\n    }",
        "if call 4098(temps) {\n    }\n    my.attr[6] := temp[0];",
        "if call 4143(temps) {\n        my.attr[9] := 5;\n    }",
    ] {
        assert!(air.contains(needle), "missing:\n{needle}\n---\n{air}");
    }

    // Standalone trees: pinned id, derived ident, real (non-inlined) calls, Sim tree params.
    assert!(
        air.contains("tree 4143 \"CT - Is Fridge\" {\n    return true;\n}"),
        "{air}"
    );
    assert!(
        air.contains(
            "tree 4098 \"Quality Score\" {\n    if my.attr[0] > 0 {\n        temp[0] := my.attr[0];\n        temp[0] *= 24;\n        temp[0] /= 5;\n        temp[0] += 1;\n    } else {\n        temp[0] := 0;\n    }\n    return true;\n}"
        ),
        "{air}"
    );
    assert!(
        air.contains("tree 4099 \"Bump Hits\" (args: 1) {\n    stack.attr[7] += param[0];"),
        "{air}"
    );
    assert!(air.contains("if call 4099(2) {\n    }"), "{air}");

    // Bytecode shapes.
    let obj = compile_v2_source("lamp.antics", INTEROP_LAMP_V2, &cfg).expect("compile lamp");
    let init = &obj.behaviors[&4096];
    let lit = find_call(init, 256);
    assert_eq!(
        lit.operands,
        [2, 0, 10, 0, 0, 0, 0, 0],
        "literal call operands"
    );
    assert_eq!(
        lit.on_true, lit.on_false,
        "ignored result: both exits continue"
    );
    let semi = find_call(init, 8192);
    assert_eq!(semi.operands, [0xFF; 8], "call(temps) operands");
    assert_eq!(
        semi.on_false, 0xFD,
        "'?' failure exits through the error branch"
    );
    let res = find_call(init, 258);
    assert_eq!(res.operands, [1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(res.on_false, 0xFD);
    let ct = find_call(init, 4143);
    assert_ne!(ct.on_true, ct.on_false, "condition call branches");
    // `(self.quality * 24) / 5 + 1` in place into temp[0]: compare + 4 arith + else = 6 nodes.
    assert_eq!(obj.behaviors[&4098].instructions.len(), 6);
    assert_eq!(obj.behaviors[&4143].instructions.len(), 1);
    assert_eq!(obj.behaviors[&4099].args, 1);

    let iff = Iff::parse(obj.iff_bytes.clone()).expect("IFF parse");
    let bcon = iff.get(b"BCON", 4097).expect("BCON 4097 emitted");
    assert_eq!(constants(iff.data(bcon)).unwrap(), vec![10, 25]);
    assert!(iff.get(b"BCON", 257).is_none());

    // Live VM: synthetic global + semi-global libraries.
    let probe = compile_v2_source("probe.antics", INTEROP_PROBE_V2, &cfg).expect("compile probe");
    let mut vm = V2VmFixture::from_objects_with_libs(
        &[&obj, &probe],
        5000,
        Some(INTEROP_GLOBAL_AIR),
        Some(INTEROP_SEMI_AIR),
    );
    let lamp = vm.spawn(0x7F30_0001, 4, 4);
    assert_eq!(vm.obj_attr(lamp, 0), 3, "quality");
    assert_eq!(vm.obj_attr(lamp, 1), 12, "add(2, LampTuning.cheap)");
    assert_eq!(
        vm.obj_attr(lamp, 2),
        28,
        "add(q, lamp_tuning.bright) via call(temps)"
    );
    assert_eq!(vm.obj_attr(lamp, 3), 1, "is_dark(level: 4) via temp[4]");
    assert_eq!(
        vm.obj_attr(lamp, 4),
        77,
        "bcon[16521] = global BCON 257 entry 9"
    );
    assert_eq!(vm.obj_attr(lamp, 5), 6, "semi-global doubled(3)?");
    assert_eq!(vm.obj_attr(lamp, 6), 15, "score() = (3 * 24) / 5 + 1");
    assert_eq!(vm.obj_attr(lamp, 9), 5, "CT marker tree as condition");
    vm.run_interaction(lamp, "Bump", None);
    assert_eq!(
        vm.obj_attr(lamp, 7),
        2,
        "Sim-context tree called from interaction"
    );

    // `?` propagation: failure exits through the error branch before touching state.
    let p = vm.spawn(0x7F30_0002, 6, 4);
    let err = vm
        .try_run_tree(p, 4200, 0)
        .expect_err("try_light(0)? must exit via error");
    assert!(format!("{err:?}").contains("ErrorBranch"), "{err:?}");
    assert_eq!(vm.obj_attr(p, 1), 0);
    assert!(vm.try_run_tree(p, 4200, 5).expect("success path"));
    assert_eq!(vm.obj_attr(p, 1), 1);
    assert_eq!(vm.obj_attr(p, 2), 13, "doubled(4)? + p");
}

#[test]
fn maxis_interop_states_trees_and_destroy_flags_lower_compactly() {
    let cfg = PackResolverConfig::default();
    let src = r#"struct SparseHoles {
    b: i16,
    a: i16,
    d: bool,
    c: i16,
}

impl Default for SparseHoles {
    fn default() -> Self {
        Self {
            a: 0,
            d: true,
            c: 0,
        }
    }
}

impl Object for SparseHoles {
    const NAME: &str = "Sparse Holes";
    const GUID: u32 = 0x7F30_0010;

    fn run(&mut self, lot: &mut Lot) {
        self.a = self.sum(self.c, 3);
        self.c = self.sum(7, self.a);
        destroy_self(3);
    }
}

impl SparseHoles {
    #[bhav(label = "Sum", ret_temp = 0)]
    fn sum(&mut self, x: i16, #[temp(5)] y: i16) -> i16 {
        return x + y;
    }
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("holes.antics", src, &cfg)
        .expect("expand holes");
    let air = &expanded[0].air_source;
    // Fields take slots in declaration order; `b` has no `Default` value, so init leaves it
    // untouched.
    assert!(
        air.contains("// Attributes: attr[0] = b, attr[1] = a, attr[2] = d, attr[3] = c"),
        "{air}"
    );
    assert_eq!(expanded[0].manifest.attributes, 8);
    assert!(
        air.contains("my.attr[1] := 0;"),
        "auto state zeroed:\n{air}"
    );
    assert!(
        air.contains("my.attr[2] := 1;"),
        "explicit slot with initializer:\n{air}"
    );
    assert!(
        !air.contains("my.attr[0] := 0;"),
        "explicit uninitialized slot untouched:\n{air}"
    );
    // Read-only temp-bound params alias their temp in place (0 locals); positional params read
    // `param[i]`.
    assert!(
        air.contains(
            "tree 4098 \"Sum\" (args: 1) {\n    temp[0] := param[0];\n    temp[0] += temp[5];"
        ),
        "{air}"
    );
    // Mixed signature with a non-constant positional arg: positional -> temp[0], bound -> temp[5].
    assert!(
        air.contains("temp[0] := my.attr[3];\n    temp[5] := 3;\n    if call 4098(temps) {"),
        "{air}"
    );
    // Constant positional arg stays a literal call operand; the bound arg is still written.
    assert!(
        air.contains("temp[5] := my.attr[1];\n    if call 4098(7) {"),
        "{air}"
    );
    assert!(air.contains("remove_object(me, flags: 3);"), "{air}");
}

const INTEROP_REVIEW_V2: &str = r#"struct InteropReview {
    n: i16,
    seen: i16,
    r: i16,
    h: i16,
    cleaned: i16,
    got: i16,
    nv: i16,
    cleaned2: i16,
}

impl Default for InteropReview {
    fn default() -> Self {
        Self {
            n: 1,
            seen: 0,
            r: 0,
            h: 0,
            cleaned: 0,
            got: 0,
            nv: 0,
            cleaned2: 0,
        }
    }
}

impl Object for InteropReview {
    const NAME: &str = "Interop Review";
    const GUID: u32 = 0x7F30_0030;

    fn init(&mut self) {
        let v = self.none_val()?;
        self.nv = v;
        // Positional arguments evaluate left to right in source order.
        self.seen = self.take(self.change(), self.n);
        if self.chk() {
            self.r = 1;
        } else {
            self.r = 2;
        }
        if h(false) {
            self.h = 1;
        } else {
            self.h = 2;
        }
    }
}

impl InteropReview {
    #[bhav(label = "Take", ret_temp = 4)]
    fn take(&mut self, a: i16, b: i16) -> i16 {
        return b;
    }

    #[bhav(label = "Change", ret_temp = 4)]
    fn change(&mut self) -> i16 {
        self.n = 5;
        return 0;
    }

    #[bhav(label = "Check")]
    fn chk(&mut self) -> bool {
        let error = false;
        return error;
    }

    fn h(error: bool) -> bool {
        return error;
    }

    #[bhav(id = 4210, label = "Read", ret_temp = 0)]
    fn read(&mut self, sim: &mut Sim, x: i16) -> Result<i16> {
        if x > 0 {
            return x;
        }
        return None;
    }

    #[bhav(id = 4211, label = "Use Read")]
    fn use_read(&mut self, sim: &mut Sim, x: i16) -> Result {
        defer {
            self.cleaned += 1;
        }
        let v = self.read(sim, x)?;
        self.got = v;
    }

    // `cond?;` always takes the error exit, even with a local named `error` in scope.
    #[bhav(id = 4212, label = "Try Err")]
    fn try_err(&mut self, sim: &mut Sim) -> bool {
        let error = true;
        defer {
            self.cleaned2 += 1;
        }
        (self.n > 100)?;
        return false;
    }

    #[bhav(label = "None Val", ret_temp = 0)]
    fn none_val(&mut self) -> Result<i16> {
        let None = 7;
        return None;
    }
}
"#;

#[test]
fn maxis_interop_review_regressions_run_live() {
    let cfg = PackResolverConfig::default();
    let obj = compile_v2_source("review.antics", INTEROP_REVIEW_V2, &cfg).expect("compile review");
    let mut vm = V2VmFixture::from_objects(&[&obj], 5000);
    let o = vm.spawn(0x7F30_0030, 4, 4);
    assert_eq!(vm.obj_attr(o, 0), 5, "change() ran");
    assert_eq!(vm.obj_attr(o, 1), 5, "a: change() ran before b: self.n");
    assert_eq!(
        vm.obj_attr(o, 2),
        2,
        "'return error;' with a local 'error' returns it"
    );
    assert_eq!(
        vm.obj_attr(o, 3),
        2,
        "'return error;' with an 'error' param returns it"
    );

    // `return None;` in a `Result<T>` tree takes the false exit, so the caller's `?` runs the
    // caller's own `defer` before exiting through the error branch.
    let err = vm
        .try_run_tree(o, 4211, 0)
        .expect_err("read(0)? must exit via error");
    assert!(format!("{err:?}").contains("ErrorBranch"), "{err:?}");
    assert_eq!(vm.obj_attr(o, 4), 1, "caller defer ran on '?' failure");
    assert_eq!(vm.obj_attr(o, 5), 0);
    assert!(vm.try_run_tree(o, 4211, 7).expect("success path"));
    assert_eq!(vm.obj_attr(o, 4), 2);
    assert_eq!(vm.obj_attr(o, 5), 7);
    assert_eq!(
        vm.obj_attr(o, 6),
        7,
        "a local named 'None' is returned as a value"
    );
    let err = vm
        .try_run_tree(o, 4212, 0)
        .expect_err("'cond?' with a local 'error' must still exit via error");
    assert!(format!("{err:?}").contains("ErrorBranch"), "{err:?}");
    assert_eq!(vm.obj_attr(o, 7), 1, "defer ran before the error exit");

    // Rebinding the Sim name turns `actor.count` into a foreign read that swaps stack_obj, so the
    // tree must save its own object first and write through the saved handle.
    let src = r#"struct Rebind {
    count: i16,
}

impl Default for Rebind {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for Rebind {
    const NAME: &str = "Rebind";
    const GUID: u32 = 0x7F30_0031;

    fn run(&mut self) {
        self.take(ext.second, 11);
    }
}

impl Rebind {
    #[bhav(label = "Copy")]
    fn copy(&mut self, actor: &mut Sim, other: Self) {
        let actor = other;
        let n = actor.count;
        self.count = n + 1;
    }

    #[bcon]
    extern mod ext {
        #[bcon(257, 0)] const FIRST: i16;
        #[bcon(257, 1)] const second: i16;
    }

    #[bhav(label = "Take")]
    fn take(&mut self, #[temp(1)] b: i16, #[temp(0)] a: i16) {}
}
"#;
    let expanded = sims_antics::v2::expand_v2_source_to_objects("rebind.antics", src, &cfg)
        .expect("expand rebind");
    let air = &expanded[0].air_source;
    assert!(air.contains("let __self_obj = stack_obj;"), "{air}");
    // Runtime BCON arguments are read (and may fault) before any temp is staged.
    let first_read = air.find("= bcon[").expect("runtime bcon snapshot");
    let first_stage = air.find("temp[0] := 11;").expect("staged literal");
    assert!(first_read < first_stage, "{air}");
}

#[test]
fn maxis_interop_negative_diagnostics() {
    let cfg = PackResolverConfig::default();
    let expect_err = |name: &str, src: &str, needle: &str| {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(err.span.is_some(), "{name}: expected a span: {err}");
        assert!(
            err.message.contains(needle),
            "{name}: expected '{needle}' in: {err}"
        );
    };
    // `fields` go in `struct Neg`, `hooks` in `impl Object for Neg`, `members` in `impl Neg`.
    let obj_full = |fields: &str, hooks: &str, members: &str| {
        format!(
            "#[derive(Default)]\nstruct Neg {{{fields}}}\n\nimpl Object for Neg {{\n    const NAME: &str = \"Neg\";\n    const GUID: u32 = 0x7F30_0020;\n{hooks}}}\n\nimpl Neg {{\n{members}\n}}\n"
        )
    };
    let obj = |members: &str| obj_full("", "", members);
    let obj_hooks = |hooks: &str, members: &str| obj_full("", hooks, members);

    expect_err(
        "dup_temp.antics",
        &obj("    extern mod m { #[id(256)] fn f(#[temp(2)] a: i16, #[temp(2)] b: i16); }"),
        "duplicate '#[temp(2)]' binding",
    );
    expect_err(
        "temp_range.antics",
        &obj("    extern mod m { #[id(256)] fn f(#[temp(8)] a: i16); }"),
        "temp slot 8 is out of range",
    );
    // Explicit `#[slot(N)]` states are the retired `object` spelling (a v3.0 struct places its
    // fields in order), so the overlap diagnostic is checked on that spelling.
    let legacy = sims_antics::v2::legacy_syntax_scope();
    expect_err(
        "slot_collide.antics",
        "object \"Neg\" {\n    guid: 0x7F30_0020;\n    #[slot(3)] state a: i16;\n    #[slot(3)] state b: i16;\n}\n",
        "overlaps state 'a'",
    );
    drop(legacy);
    expect_err(
        "bcon_id.antics",
        &obj("    #[bcon(id = 300, label = \"Bad\")] mod Bad { const a: i16 = 1; }"),
        "must be a private BCON chunk id in 4096..=4159",
    );
    expect_err(
        "bhav_id.antics",
        &obj("    extern mod m { #[id(4100)] fn f(); }"),
        "must be a global (256..=4095) or semi-global (8192..) tree",
    );
    expect_err(
        "pos_temp.antics",
        &obj_hooks(
            "    fn init(&mut self) { m::f(1, 2); }\n",
            "    extern mod m { #[id(256)] fn f(a: i16, #[temp(0)] b: i16); }",
        ),
        "collides with positional parameter #0",
    );
    expect_err(
        "unused_result.antics",
        &obj_hooks(
            "    fn init(&mut self) { m::f(); }\n",
            "    extern mod m { #[id(256)] fn f() -> Result; }",
        ),
        "unused Result",
    );
    expect_err(
        "try_value.antics",
        &obj_hooks(
            "    fn init(&mut self) { m::f()?; }\n",
            "    extern mod m { #[id(256)] #[ret(temp = 0)] fn f() -> i16; }",
        ),
        "'?' needs a call returning 'bool' or 'Result'",
    );
    expect_err(
        "bcon_write.antics",
        &obj_hooks(
            "    fn init(&mut self) { T.a = 2; }\n",
            "    #[bcon(id = 4097, label = \"T\")] mod T { const a: i16 = 1; }",
        ),
        "read-only",
    );
    expect_err(
        "sim_tree_ctx.antics",
        &obj_hooks(
            "    fn init(&mut self) { self.t(); }\n",
            "    #[bhav] fn t(&mut self, sim: &mut Sim) -> bool { return true; }",
        ),
        "Sim-on-object context",
    );
    expect_err(
        "tree_paths.antics",
        &obj_full(
            "\n    q: i16,\n",
            "",
            "    #[bhav(ret_temp = 0)] fn t(&mut self) -> i16 { if self.q > 0 { return 1; } }",
        ),
        "must return on all control-flow paths",
    );
    expect_err(
        "try_defer.antics",
        &obj_hooks(
            "    fn init(&mut self) { defer { m::f()?; } }\n",
            "    extern mod m { #[id(256)] fn f() -> Result; }",
        ),
        "cannot exit out of a 'defer' block",
    );
    expect_err(
        "bcon_addr.antics",
        &obj("    #[bcon] extern mod c { #[addr(30000)] const x: i16; }"),
        "out of range",
    );
    expect_err(
        "tree_builtin.antics",
        &obj("    #[bhav] fn sleep(&mut self) -> bool { return true; }"),
        "shadows the built-in",
    );
    expect_err(
        "bcon_4096.antics",
        &obj(
            "    const power: i16 = 3;\n    #[bcon(id = 4096, label = \"Mine\")] mod Mine { const a: i16 = 1; }",
        ),
        "reserved for this object's i16 params",
    );
    expect_err(
        "sparse_enum.antics",
        &format!(
            "enum Mode {{ Off = 1, On = 2 }}\n{}",
            obj_full("\n    _pad_0: [i16; 9],\n    mode: Mode,\n", "", "")
        ),
        "requires an explicit initializer",
    );
    expect_err(
        "const_try_defer.antics",
        &obj_hooks("    fn init(&mut self) { defer { true?; } }\n", ""),
        "cannot exit out of a 'defer' block",
    );
    expect_err(
        "many_params.antics",
        &obj(&format!(
            "    #[bhav] fn t(&mut self, {}) {{ }}",
            (0..256)
                .map(|i| format!("p{i}: i16"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
        "positional parameters",
    );

    // An inherited tree may not shadow a helper fn of the deriving object's module.
    let mut cfg = PackResolverConfig::default();
    cfg.virtual_modules.insert(
        "test_pack::base".to_owned(),
        "pub trait Base: Object {\n    #[bhav] fn check(&mut self) -> bool { return false; }\n}\n"
            .to_owned(),
    );
    let src = "use test_pack::base::Base;\nfn check() -> bool { return true; }\n\n#[derive(Default)]\nstruct Derived {\n    x: i16,\n}\n\nimpl Object for Derived {\n    const NAME: &str = \"Derived\";\n    const GUID: u32 = 0x7F30_0021;\n    fn init(&mut self) { if check() { self.x = 1; } }\n}\n\nimpl Base for Derived {}\n";
    let err = compile_v2_source("derived.antics", src, &cfg).expect_err("shadowed helper");
    assert!(
        err.message
            .contains("collides with helper function 'check'"),
        "{err}"
    );
}
