//! Track 8 breaking `.antics` v2 syntax modernization PR B:
//! - `const NAME: Sound = Sound::preset(...)` / `Sound::fwav(...)` (removing `sound`)
//! - `const NAME: Slot = Slot::routing(...)` / `Slot::container(...)` / `Slot { ... }` (removing `slot`)
//! - Overridable template `const NAME: i16|bool [= val];` & `const NAME[: Type] = val;` (removing `param` and bare bindings)
//! - `for _ in 0..N [cancel_on_abort]` & `for i in a..b [cancel_on_abort]` (removing `repeat`)
//! - Crisp diagnostics for unsupported Rust iterator combinators / non-range iterables in `for`.

use sims_antics::compile_v2_source;
use sims_antics::v2::lint::{LintInput, lint_v2_source, lint_v2_sources};
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, decompile_iff_to_v2, expand_v2_source_to_objects,
    format_v2_source,
};
use sims_formats::iff::Iff;

fn cfg() -> PackResolverConfig {
    PackResolverConfig::default()
}

fn compile_ok(name: &str, src: &str) -> Vec<u8> {
    compile_v2_source(name, src, &cfg())
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .iff_bytes
}

fn expect_err(name: &str, src: &str, needle: &str) {
    let err = compile_v2_source(name, src, &cfg()).expect_err(&format!("{name} must fail"));
    assert!(
        err.message.contains(needle),
        "{name}: expected '{needle}' in error: {err}"
    );
}

#[test]
fn sound_and_slot_const_forms_compile_format_lift_and_override() {
    let src = r#"trait Base: Object {
    const STEP: i16 = 5;

    const CLICK: Sound = Sound::preset("ui_click");
    const CHIME: Sound = Sound::fwav(7, "base_chime");

    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]).facing(north);
    const SURFACE: Slot = Slot::container([0.0, 0.0, 0.64]);
}

struct Demo {
    count: i16,
}

impl Default for Demo {
    fn default() -> Self {
        Self {
            count: 0,
        }
    }
}

impl Object for Demo {
    const NAME: &str = "Demo";
    const GUID: u32 = 0x7F90_0001;
    const PRICE: u16 = 50;
}

impl Base for Demo {
    const CLICK: Sound = Sound::preset("chime", "demo_click");

    const SIDE: Slot = Slot {
        kind: routing,
        offset: [0.5, 0.0, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: east,
    };

    #[interaction("Use", autonomy = 10)]
    fn interaction_use(&mut self, sim: &mut Sim) {
        #[slot(0)] let k = STEP;
        self.count += k;
        play_sound(CLICK);
        play_sound(CHIME);
        Route::to_param(FRONT).run();
        Route::to_param(SIDE).run();
        Snap::to_param(FRONT).run();
    }
}
"#;

    let iff_bytes = compile_ok("sound_slot.antics", src);
    let formatted = format_v2_source(src).expect("format sound_slot");
    let formatted_twice = format_v2_source(&formatted).expect("reformat sound_slot");
    assert_eq!(formatted, formatted_twice, "formatter must be idempotent");
    // Blank line separation between `const ...: Sound` and `const ...: Slot` groups is preserved.
    assert!(
        formatted.contains(
            "    const CLICK: Sound = Sound::preset(\"ui_click\");\n    const CHIME: Sound = Sound::fwav(7, \"base_chime\");\n\n    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]).facing(north);\n    const SURFACE: Slot = Slot::container([0.0, 0.0, 0.64]);"),
        "unexpected grouping:\n{formatted}"
    );
    let lints = lint_v2_source(src, "sound_slot.antics").expect("lint sound_slot");
    assert!(
        lints.is_empty(),
        "expected 0 lint warnings, got: {lints:#?}"
    );

    // Decompiler emits `const <ident>: Sound = Sound::fwav(<id>, "<wav>");`.
    let iff = Iff::parse(iff_bytes).expect("parse demo IFF");
    assert!(
        iff.get(b"SLOT", 128).is_some(),
        "SLOT chunk must be emitted"
    );
    let lifted = decompile_iff_to_v2(&iff, &DecompileV2Options::default()).expect("decompile demo");
    assert!(
        lifted.contains("const DEMO_CLICK: Sound = Sound::fwav(1, \"demo_click\");"),
        "expected Sound::fwav const in lifted source:\n{lifted}"
    );
    assert!(
        lifted.contains("const BASE_CHIME: Sound = Sound::fwav(7, \"base_chime\");"),
        "expected Sound::fwav const for chime in lifted source:\n{lifted}"
    );
    assert_eq!(
        format_v2_source(&lifted).expect("format lifted"),
        lifted,
        "lifted source must be fmt-canonical"
    );
}

#[test]
fn template_const_overrides_typed_and_untyped_produce_identical_bcon_4096() {
    let make_src = |overrides: &str| {
        format!(
            r#"trait TuningBase: Object {{
    fn init(&mut self) {{
        if REQ_FLAG {{
            self.total = REQ_STEP + OPT_STEP;
        }}
        if OPT_FLAG {{
            self.total += 100;
        }}
    }}

    const REQ_STEP: i16;
    const REQ_FLAG: bool;
    const OPT_STEP: i16 = 10;
    const OPT_FLAG: bool = false;
}}

struct Tuned {{
    total: i16,
}}

impl Default for Tuned {{
    fn default() -> Self {{
        Self {{
            total: 0,
        }}
    }}
}}

impl Object for Tuned {{
    const NAME: &str = "Tuned";
    const GUID: u32 = 0x7F90_0002;
}}

impl TuningBase for Tuned {{
{overrides}
}}
"#
        )
    };

    let typed = make_src(
        "    const REQ_STEP: i16 = 25;\n    const REQ_FLAG: bool = true;\n    const OPT_STEP: i16 = 15;\n    const OPT_FLAG: bool = true;",
    );
    let untyped = make_src(
        "    const REQ_STEP = 25;\n    const REQ_FLAG = true;\n    const OPT_STEP = 15;\n    const OPT_FLAG = true;",
    );

    let typed_iff = compile_ok("typed.antics", &typed);
    let untyped_iff = compile_ok("untyped.antics", &untyped);
    assert_eq!(
        typed_iff, untyped_iff,
        "typed and untyped template const overrides must produce identical IFF bytes"
    );

    // Check BCON 4096 contains `[25, 15]` in template declaration order (`req_step`, `opt_step`).
    let iff = Iff::parse(typed_iff.clone()).expect("parse IFF");
    let bcon = iff.get(b"BCON", 4096).expect("BCON 4096 tuning table");
    let data = &typed_iff[bcon.payload.clone()];
    let count = data[0] as usize;
    assert_eq!(count, 2, "expected 2 i16 tuning consts in BCON 4096");
    let e0 = i16::from_le_bytes([data[2], data[3]]);
    let e1 = i16::from_le_bytes([data[4], data[5]]);
    assert_eq!((e0, e1), (25, 15));

    // Both typed and untyped overrides lint cleanly with zero warnings (same-file and foreign-file).
    assert!(
        lint_v2_source(&typed, "typed.antics")
            .expect("lint typed")
            .is_empty()
    );
    assert!(
        lint_v2_source(&untyped, "untyped.antics")
            .expect("lint untyped")
            .is_empty()
    );
    let foreign_obj = r#"use crate::tpl::TuningBase;

#[derive(Default)]
struct ForeignTuned {}

impl Object for ForeignTuned {
    const NAME: &str = "ForeignTuned";
    const GUID: u32 = 0x7F90_0003;
}

impl TuningBase for ForeignTuned {
    const REQ_STEP = 25;
    const REQ_FLAG = true;
}
"#;
    let foreign_lints = lint_v2_source(foreign_obj, "foreign.antics").expect("lint foreign");
    assert!(
        foreign_lints.is_empty(),
        "foreign-template untyped const overrides must not trigger unused_decl: {foreign_lints:#?}"
    );

    // Plain untyped compile-time const inside a standalone object does NOT emit BCON 4096.
    let plain_const_src = r#"struct PlainConst {
    n: i16,
}

impl Default for PlainConst {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for PlainConst {
    const NAME: &str = "PlainConst";
    const GUID: u32 = 0x7F90_0004;

    fn init(&mut self) {
        self.n = MAGIC;
    }
}

impl PlainConst {
    const MAGIC = 42;
}
"#;
    let plain_iff = Iff::parse(compile_ok("plain.antics", plain_const_src)).expect("parse plain");
    assert!(
        plain_iff.get(b"BCON", 4096).is_none(),
        "untyped compile-time const must not allocate BCON 4096"
    );
}

#[test]
fn for_range_counted_and_cancel_on_abort_compile_and_snapshot_mutated_bounds() {
    // 1. Counted loop (`for _ in 0..N`) and general range loops with `cancel_on_abort`.
    let src = r#"struct ForLoops {
    a: i16,
    b: i16,
    c: i16,
    d: i16,
}

impl Default for ForLoops {
    fn default() -> Self {
        Self {
            a: 0,
            b: 0,
            c: 0,
            d: 0,
        }
    }
}

impl Object for ForLoops {
    const NAME: &str = "ForLoops";
    const GUID: u32 = 0x7F90_0010;
}

impl ForLoops {
    const CYCLES: i16 = 4;

    #[interaction("Run All", autonomy = 10)]
    fn run_all(&mut self, sim: &mut Sim) {
        for _ in 0..CYCLES cancel_on_abort {
            self.a += 1;
        }
        for i in 0..3 cancel_on_abort {
            self.b += i;
        }
        for i in 1..=3 cancel_on_abort {
            self.c += i;
        }
        for i in (0..3).rev() cancel_on_abort {
            self.d += i;
        }
        #[temp(0)]
        for _ in 0..2 cancel_on_abort {
            self.a += 10;
        }
        'outer: for _ in 0..5 {
            if self.a > 10 {
                break 'outer;
            }
            self.a += 1;
        }
    }
}
"#;
    let _iff = compile_ok("for_loops.antics", src);
    let formatted = format_v2_source(src).expect("format for_loops");
    assert_eq!(formatted, src, "for_loops fixture must be fmt-canonical");
    let lints = lint_v2_source(src, "for_loops.antics").expect("lint for_loops");
    assert!(
        lints.is_empty(),
        "expected 0 lint warnings, got: {lints:#?}"
    );

    // 2. Verify mutated upper bound in `for _ in 0..n` snapshots `n` before the loop!
    let mutated_local = r#"struct MutBound {
    hits: i16,
}

impl Default for MutBound {
    fn default() -> Self {
        Self {
            hits: 0,
        }
    }
}

impl Object for MutBound {
    const NAME: &str = "MutBound";
    const GUID: u32 = 0x7F90_0011;

    fn init(&mut self) {
        let mut n: i16 = 3;
        for _ in 0..n {
            self.hits += 1;
            n += 1;
        }
    }
}
"#;
    let expanded = expand_v2_source_to_objects("mut_bound.antics", mutated_local, &cfg())
        .expect("expand mut_bound");
    assert!(
        expanded[0].air_source.contains("let __range_"),
        "mutated local upper bound must be snapshotted before counted loop:\n{}",
        expanded[0].air_source
    );

    let mutated_state = r#"struct MutStateBound {
    limit: i16,
    hits: i16,
}

impl Default for MutStateBound {
    fn default() -> Self {
        Self {
            limit: 3,
            hits: 0,
        }
    }
}

impl Object for MutStateBound {
    const NAME: &str = "MutStateBound";
    const GUID: u32 = 0x7F90_0012;

    fn init(&mut self) {
        for _ in 0..self.limit {
            self.hits += 1;
            self.limit += 1;
        }
    }
}
"#;
    let expanded_state =
        expand_v2_source_to_objects("mut_state_bound.antics", mutated_state, &cfg())
            .expect("expand mut_state_bound");
    assert!(
        expanded_state[0].air_source.contains("let __range_"),
        "field upper bound must be snapshotted before counted loop:\n{}",
        expanded_state[0].air_source
    );

    let mutated_cast = r#"struct MutCastBound {
    hits: i16,
}

impl Default for MutCastBound {
    fn default() -> Self {
        Self {
            hits: 0,
        }
    }
}

impl Object for MutCastBound {
    const NAME: &str = "MutCastBound";
    const GUID: u32 = 0x7F90_0015;

    fn init(&mut self) {
        let mut n: i16 = 3;
        for _ in 0..(n as i16) {
            self.hits += 1;
            n += 1;
        }
    }
}
"#;
    let expanded_cast = expand_v2_source_to_objects("mut_cast_bound.antics", mutated_cast, &cfg())
        .expect("expand mut_cast_bound");
    assert!(
        expanded_cast[0].air_source.contains("let __range_"),
        "cast upper bound must be snapshotted before counted loop:\n{}",
        expanded_cast[0].air_source
    );

    // Unmutated local upper bound avoids an unnecessary snapshot (stays compact like `repeat`).
    let unmutated = r#"struct StableBound {
    hits: i16,
}

impl Default for StableBound {
    fn default() -> Self {
        Self {
            hits: 0,
        }
    }
}

impl Object for StableBound {
    const NAME: &str = "StableBound";
    const GUID: u32 = 0x7F90_0013;

    fn init(&mut self) {
        let n: i16 = 3;
        for _ in 0..n {
            self.hits += 1;
        }
    }
}
"#;
    let expanded_stable = expand_v2_source_to_objects("stable_bound.antics", unmutated, &cfg())
        .expect("expand stable_bound");
    assert!(
        !expanded_stable[0].air_source.contains("let __range_"),
        "immutable local upper bound should not allocate an extra snapshot:\n{}",
        expanded_stable[0].air_source
    );
}

#[cfg(feature = "vm-replay")]
#[test]
fn for_counted_mutated_bound_and_cancel_on_abort_execute_accurately_in_vm() {
    use std::path::Path;
    use std::process::Command;

    let src = r#"struct LoopProbe {
    hits: i16,
    sum: i16,
    limit: i16,
}

impl Default for LoopProbe {
    fn default() -> Self {
        Self {
            hits: 0,
            sum: 0,
            limit: 3,
        }
    }
}

impl Object for LoopProbe {
    const NAME: &str = "LoopProbe";
    const GUID: u32 = 0x7F90_0014;
}

impl LoopProbe {
    #[bhav(id = 4098, label = "MutLocal")]
    fn mut_local(&mut self) -> bool {
        let mut n: i16 = 3;
        for _ in 0..n {
            self.hits += 1;
            n += 1;
        }
        return true;
    }

    #[bhav(id = 4099, label = "MutField")]
    fn mut_field(&mut self) -> bool {
        for _ in 0..self.limit {
            self.hits += 1;
            self.limit += 1;
        }
        return true;
    }

    #[bhav(id = 4100, label = "MutSlotLocal")]
    fn mut_slot_local(&mut self) -> bool {
        #[slot(0)]
        let n: i16 = 3;
        for _ in 0..n {
            self.hits += 1;
            local[0] -= 1;
        }
        return true;
    }

    fn dec_local_raw() {
        raw {
            local[0] -= 1;
        }
    }

    #[bhav(id = 4101, label = "MutHelperRaw")]
    fn mut_helper_raw(&mut self) -> bool {
        let n: i16 = 3;
        for _ in 0..n {
            self.hits += 1;
            dec_local_raw();
        }
        return true;
    }

    #[interaction("Counted", autonomy = 10)]
    fn counted(&mut self, sim: &mut Sim) {
        for i in 1..=4 cancel_on_abort {
            sleep(1);
            self.sum += i;
        }
    }
}
"#;
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-12-loop-probe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::write(dir.join("probe.antics"), src).expect("write probe.antics");
    let spec = r#"[subject]
antics = "probe.antics"

[sim]

[[test]]
name = "mutated local bound runs exact initial count"
tree = "MutLocal"
expect = { result = true, attrs = { hits = 3 } }

[[test]]
name = "mutated field bound runs exact initial count"
tree = "MutField"
expect = { result = true, attrs = { hits = 3, limit = 6 } }

[[test]]
name = "mutated #[slot(0)] bound via local[0] runs exact initial count"
tree = "MutSlotLocal"
expect = { result = true, attrs = { hits = 3 } }

[[test]]
name = "mutated bound via helper raw local[0] runs exact initial count"
tree = "MutHelperRaw"
expect = { result = true, attrs = { hits = 3 } }

[[test]]
name = "range for cancel_on_abort sums 1..=4 when uninterrupted"
interaction = "Counted"
expect = { attrs = { sum = 10 } }

[[test]]
name = "range for cancel_on_abort stops early when cancelled"
action = "Counted"
me = "sim"
turns = 4
given = { sim = { priority = 0 } }
expect = { result = true, attrs = { sum = 0 } }
"#;
    let spec_path = dir.join("probe.test.toml");
    std::fs::write(&spec_path, spec).expect("write probe.test.toml");
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&spec_path)
        .output()
        .expect("run sims-antics test");
    assert!(
        out.status.success(),
        "loop probe suite failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn removed_keywords_and_malformed_const_forms_produce_crisp_diagnostics() {
    let obj = |members: &str| {
        format!(
            "#[derive(Default)]\nstruct Neg {{}}\n\nimpl Object for Neg {{\n    const NAME: &str = \"Neg\";\n    const GUID: u32 = 0x7F90_0020;\n}}\n\nimpl Neg {{\n{members}\n}}\n"
        )
    };
    // The object with `body` as its `init` hook.
    let init = |body: &str| {
        format!(
            "#[derive(Default)]\nstruct Neg {{}}\n\nimpl Object for Neg {{\n    const NAME: &str = \"Neg\";\n    const GUID: u32 = 0x7F90_0020;\n\n    fn init(&mut self) {{ {body} }}\n}}\n"
        )
    };

    // Removed `sound`, `slot`, `param`, bare binding, `repeat`.
    expect_err(
        "removed_sound_obj.antics",
        &obj("    sound click = preset(\"ui_click\");"),
        "the 'sound' keyword was removed",
    );
    expect_err(
        "removed_sound_top.antics",
        "sound click = preset(\"ui_click\");",
        "the 'sound' keyword was removed",
    );
    expect_err(
        "removed_slot_obj.antics",
        &obj("    slot front = routing([0.0, -0.75, 0.0]);"),
        "the 'slot' keyword was removed",
    );
    expect_err(
        "removed_slot_block.antics",
        &obj("    slot front { kind: routing, offset: [0.0, 0.0, 0.0] }"),
        "the 'slot' keyword was removed",
    );
    expect_err(
        "removed_slot_top.antics",
        "slot front = routing([0.0, 0.0, 0.0]);",
        "the 'slot' keyword was removed",
    );
    expect_err(
        "removed_param_obj.antics",
        &obj("    param step: i16 = 5;"),
        "the 'param' keyword was removed",
    );
    expect_err(
        "removed_param_assign.antics",
        &obj("    param step = 5;"),
        "the 'param' keyword was removed",
    );
    expect_err(
        "removed_param_top.antics",
        "param step: i16 = 5;",
        "the 'param' keyword was removed",
    );
    expect_err(
        "removed_bare_colon.antics",
        &obj("    energy_step: 20;"),
        "bare template parameter binding 'energy_step: ...' was removed",
    );
    expect_err(
        "removed_bare_eq.antics",
        &obj("    energy_step = 20;"),
        "bare template parameter binding 'energy_step: ...' was removed",
    );
    expect_err(
        "removed_repeat.antics",
        &init("repeat 3 { sleep(1); }"),
        "the 'repeat' keyword was removed",
    );
    expect_err(
        "removed_labelled_repeat.antics",
        &init("'r: repeat 3 { sleep(1); }"),
        "the 'repeat' keyword was removed",
    );

    // Malformed `const ...: Sound` / `const ...: Slot` / template `const` forms.
    expect_err(
        "sound_missing_ty.antics",
        &obj("    const click = Sound::preset(\"ui_click\");"),
        "requires type annotation ': Sound'",
    );
    expect_err(
        "sound_missing_init.antics",
        &obj("    const click: Sound;"),
        "sound constant 'click' requires an initializer",
    );
    expect_err(
        "sound_unqualified.antics",
        &obj("    const click: Sound = preset(\"ui_click\");"),
        "expected 'Sound::preset(...)' or 'Sound::fwav(...)'",
    );
    expect_err(
        "sound_unknown_ctor.antics",
        &obj("    const click: Sound = Sound::beep(\"ui_click\");"),
        "unknown Sound constructor 'Sound::beep'",
    );
    expect_err(
        "slot_missing_ty.antics",
        &obj("    const front = Slot::routing([0.0, -0.75, 0.0]);"),
        "requires type annotation ': Slot'",
    );
    expect_err(
        "slot_struct_missing_ty.antics",
        &obj("    const front = Slot { kind: routing };"),
        "requires type annotation ': Slot'",
    );
    expect_err(
        "slot_missing_init.antics",
        &obj("    const front: Slot;"),
        "slot constant 'front' requires an initializer",
    );
    expect_err(
        "slot_unqualified.antics",
        &obj("    const front: Slot = routing([0.0, -0.75, 0.0]);"),
        "expected 'Slot::routing(...)', 'Slot::container(...)', or 'Slot { ... }'",
    );
    expect_err(
        "abstract_in_object.antics",
        &obj("    const step: i16;"),
        "abstract 'const step: i16;' without a value is only allowed in a 'template'",
    );
    expect_err(
        "override_without_value.antics",
        r#"trait T: Object {
    const STEP: i16 = 5;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0021;
}

impl T for O {
    const STEP: i16;
}
"#,
        "const override 'STEP' in object 'O' must provide a value",
    );
    expect_err(
        "override_type_mismatch_typed.antics",
        r#"trait T: Object {
    const STEP: i16 = 5;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0022;
}

impl T for O {
    const STEP: bool = true;
}
"#,
        "const 'STEP' expects i16, found bool",
    );
    expect_err(
        "override_type_mismatch_untyped_int.antics",
        r#"trait T: Object {
    const FLAG: bool = false;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0023;
}

impl T for O {
    const FLAG = 1;
}
"#,
        "const 'FLAG' expects bool, found integer",
    );
    expect_err(
        "override_type_mismatch_untyped_bool.antics",
        r#"trait T: Object {
    const STEP: i16 = 5;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0024;
}

impl T for O {
    const STEP = true;
}
"#,
        "const 'STEP' expects i16, found bool",
    );
    expect_err(
        "override_i16_overflow.antics",
        r#"trait T: Object {
    const STEP: i16 = 5;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0025;
}

impl T for O {
    const STEP = 70000;
}
"#,
        "const 'STEP' expects i16, value 70000 is out of range",
    );
    expect_err(
        "template_untyped_bool.antics",
        r#"trait T: Object {
    const FLAG = true;
}

#[derive(Default)]
struct O {}

impl Object for O {
    const NAME: &str = "O";
    const GUID: u32 = 0x7F90_0026;
}

impl T for O {}
"#,
        "requires type annotation ': bool'",
    );
}

#[test]
fn unsupported_for_iterators_and_combinators_produce_crisp_diagnostics() {
    let init = |body: &str| {
        format!(
            "struct ForNeg {{\n    n: i16,\n}}\n\nimpl Default for ForNeg {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for ForNeg {{\n    const NAME: &str = \"ForNeg\";\n    const GUID: u32 = 0x7F90_0030;\n\n    fn init(&mut self) {{\n            {body}\n    }}\n}}\n"
        )
    };
    let inter = |body: &str| {
        format!(
            "struct ForNeg {{\n    n: i16,\n}}\n\nimpl Default for ForNeg {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for ForNeg {{\n    const NAME: &str = \"ForNeg\";\n    const GUID: u32 = 0x7F90_0031;\n}}\n\nimpl ForNeg {{\n    #[interaction(\"Go\")]\n    fn go(&mut self, sim: &mut Sim) {{\n            {body}\n    }}\n}}\n"
        )
    };

    let cases: &[(&str, String, &str)] = &[
        (
            "step_by_paren",
            init("for i in (0..10).step_by(2) { self.n += i; }"),
            "range adapter '.step_by(...)' is not supported",
        ),
        (
            "step_by_bare",
            init("for i in 0..10.step_by(2) { self.n += i; }"),
            "range adapter '.step_by(...)' is not supported",
        ),
        (
            "enumerate_range",
            init("for i in (0..5).enumerate() { self.n += i; }"),
            "iterator adapter '.enumerate()' is not supported",
        ),
        (
            "tuple_destructure",
            init("for (i, x) in 0..5 { self.n += i; }"),
            "destructuring patterns like 'for (i, x) in ...' are not supported",
        ),
        (
            "chained_after_rev",
            init("for i in (0..5).rev().take(2) { self.n += i; }"),
            "chained range adapter '.take(...)' after '.rev()' is not supported",
        ),
        (
            "take_adapter",
            init("for i in (0..5).take(2) { self.n += i; }"),
            "iterator adapter '.take(...)' is not supported",
        ),
        (
            "skip_adapter",
            init("for i in (0..5).skip(1) { self.n += i; }"),
            "iterator adapter '.skip(...)' is not supported",
        ),
        (
            "filter_adapter",
            init("for i in (0..5).filter(1) { self.n += i; }"),
            "iterator adapter '.filter(...)' is not supported",
        ),
        (
            "map_adapter",
            init("for i in (0..5).map(1) { self.n += i; }"),
            "iterator adapter '.map(...)' is not supported",
        ),
        (
            "paren_range_no_rev",
            init("for i in (0..5) { self.n += i; }"),
            "parenthesized range '(a..b)' is only used with '.rev()'",
        ),
        (
            "rev_without_parens",
            init("for i in 0..5.rev() { self.n += i; }"),
            "range adapter '.rev()' requires parentheses around the range",
        ),
        (
            "iter_method",
            init("for x in items.iter() { self.n += x; }"),
            "iterator method '.iter(...)' is not supported",
        ),
        (
            "into_iter_method",
            init("for x in items.into_iter() { self.n += x; }"),
            "iterator method '.into_iter(...)' is not supported",
        ),
        (
            "bare_collection",
            init("for x in items { self.n += x; }"),
            "unsupported 'for' iterator 'items'",
        ),
        (
            "array_literal",
            init("for x in [1, 2, 3] { self.n += x; }"),
            "iterating over array/slice literals",
        ),
        (
            "slice_literal",
            init("for x in &[1, 2, 3] { self.n += x; }"),
            "iterating over array/slice literals",
        ),
        (
            "ref_collection",
            init("for x in &items { self.n += x; }"),
            "iterating over references ('&...') is not supported",
        ),
        (
            "open_start",
            init("for i in ..5 { self.n += i; }"),
            "open-start ranges ('..n' / '..=n') are not supported",
        ),
        (
            "open_start_inclusive",
            init("for i in ..=5 { self.n += i; }"),
            "open-start ranges ('..n' / '..=n') are not supported",
        ),
        (
            "open_start_rev",
            init("for i in (..5).rev() { self.n += i; }"),
            "open-start ranges ('..n' / '..=n') are not supported",
        ),
        (
            "open_end",
            init("for i in 0.. { self.n += i; }"),
            "open-ended range 'a..' is not supported",
        ),
        (
            "object_iter_adapter",
            inter("for s in lot.sims().enumerate() { self.n += 1; }"),
            "iterator adapter '.enumerate(...)' is not supported on object iterators",
        ),
        (
            "cancel_on_abort_object_iter",
            inter("for s in lot.sims() cancel_on_abort { self.n += 1; }"),
            "'cancel_on_abort' is only supported on 'while' and range 'for' loops",
        ),
        (
            "cancel_on_abort_in_init",
            init("for _ in 0..3 cancel_on_abort { self.n += 1; }"),
            "'cancel_on_abort' requires a Sim interaction context",
        ),
        (
            "cancel_on_abort_in_defer",
            inter("defer { for _ in 0..2 cancel_on_abort { self.n += 1; } }"),
            "'cancel_on_abort' is not allowed inside a 'defer' block",
        ),
        (
            "non_i16_bound",
            init("for _ in 0..true { self.n += 1; }"),
            "range bounds must be i16",
        ),
    ];

    for (name, src, needle) in cases {
        expect_err(name, src, needle);
    }
}

#[test]
fn review_round1_regressions() {
    // Medium 1: `cancel_on_abort` remains a valid identifier as a range upper bound, including
    // when followed by a second `cancel_on_abort` modifier.
    let bound_named_cancel = r#"struct CancelIdent {
    total: i16,
}

impl Default for CancelIdent {
    fn default() -> Self {
        Self {
            total: 0,
        }
    }
}

impl Object for CancelIdent {
    const NAME: &str = "CancelIdent";
    const GUID: u32 = 0x7F90_0040;
}

impl CancelIdent {
    #[interaction("Go", autonomy = 10)]
    fn go(&mut self, sim: &mut Sim) {
        let cancel_on_abort: i16 = 3;
        for i in 0..cancel_on_abort {
            self.total += i;
        }
        for i in 0..cancel_on_abort cancel_on_abort {
            sleep(1);
            self.total += i;
        }
    }
}
"#;
    compile_ok("cancel_ident.antics", bound_named_cancel);

    // Medium 2: cross-kind `const` collisions (same object and inherited template) are rejected.
    expect_err(
        "cross_kind_sound_i16.antics",
        r#"#[derive(Default)]
struct Clash {}

impl Object for Clash {
    const NAME: &str = "Clash";
    const GUID: u32 = 0x7F90_0041;
}

impl Clash {
    const X: Sound = Sound::fwav(7);

    const X: i16 = 3;
}
"#,
        "duplicate const 'X'",
    );
    expect_err(
        "cross_kind_sound_slot.antics",
        r#"#[derive(Default)]
struct Clash {}

impl Object for Clash {
    const NAME: &str = "Clash";
    const GUID: u32 = 0x7F90_0042;
}

impl Clash {
    const X: Sound = Sound::fwav(7);

    const X: Slot = Slot::routing([0.0, 0.0, 0.0]);
}
"#,
        "duplicate const 'X'",
    );
    expect_err(
        "cross_kind_inherited_param_sound.antics",
        r#"trait Base: Object {
    const X: i16 = 3;
}

#[derive(Default)]
struct Clash {}

impl Object for Clash {
    const NAME: &str = "Clash";
    const GUID: u32 = 0x7F90_0043;
}

impl Base for Clash {
    const X: Sound = Sound::fwav(7);
}
"#,
        "duplicate const 'X'",
    );
    expect_err(
        "cross_kind_inherited_sound_param.antics",
        r#"trait Base: Object {
    const X: Sound = Sound::fwav(7);
}

#[derive(Default)]
struct Clash {}

impl Object for Clash {
    const NAME: &str = "Clash";
    const GUID: u32 = 0x7F90_0044;
}

impl Base for Clash {
    const X: i16 = 3;
}
"#,
        "duplicate const 'X'",
    );
    expect_err(
        "cross_kind_inherited_slot_const.antics",
        r#"trait Base: Object {
    const X: Slot = Slot::routing([0.0, 0.0, 0.0]);
}

#[derive(Default)]
struct Clash {}

impl Object for Clash {
    const NAME: &str = "Clash";
    const GUID: u32 = 0x7F90_0045;
}

impl Base for Clash {
    const X = 1;
}
"#,
        "duplicate const 'X'",
    );

    // Low 1: `repeat` is usable as a local variable or function name in statements, while
    // `repeat (expr) { ... }` still produces the removed-keyword migration error.
    let repeat_as_ident = r#"struct RepeatIdent {
    total: i16,
}

impl Default for RepeatIdent {
    fn default() -> Self {
        Self {
            total: 0,
        }
    }
}

impl Object for RepeatIdent {
    const NAME: &str = "RepeatIdent";
    const GUID: u32 = 0x7F90_0046;

    fn init(&mut self) {
        let mut repeat: i16 = 3;
        repeat += 1;
        repeat = repeat + 2;
        self.total = repeat;
    }
}

impl RepeatIdent {
    fn repeat(&mut self, x: i16) {
        self.total += x;
    }

    #[bhav(id = 4098, label = "CallRepeat")]
    fn call_repeat(&mut self) {
        self.repeat(4);
    }
}
"#;
    compile_ok("repeat_ident.antics", repeat_as_ident);
    expect_err(
        "removed_repeat_paren.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7F90_0047;

    fn init(&mut self) {
        repeat (1 + 2) {
            sleep(1);
        }
    }
}"#,
        "the 'repeat' keyword was removed",
    );

    // Low 2: `shadowed_const` catches block `const` bindings shadowing inherited template consts,
    // while legitimate child overrides of template consts do not warn.
    let inherited_shadow = r#"trait Base: Object {
    const X: i16 = 3;
}

struct Child {
    n: i16,
}

impl Default for Child {
    fn default() -> Self {
        Self {
            n: 0,
        }
    }
}

impl Object for Child {
    const NAME: &str = "Child";
    const GUID: u32 = 0x7F90_0048;

    fn init(&mut self) {
        const X: i16 = 2;
        self.n = X;
    }
}

impl Base for Child {}
"#;
    compile_ok("inherited_shadow.antics", inherited_shadow);
    let diags = lint_v2_source(inherited_shadow, "inherited_shadow.antics").expect("lint");
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "shadowed_const" && d.message.contains("`X`")),
        "expected shadowed_const for block const shadowing inherited template const: {diags:#?}"
    );
}

#[test]
fn review_round2_regressions() {
    // Medium 1: `repeat` works as a normal identifier at the start of tail/binary expressions
    // (`repeat + 1`, `repeat - 1`, `repeat as i16`, etc.), while `repeat 3 { ... }` still errors.
    let repeat_in_expr = r#"fn next(repeat: i16) -> i16 {
    repeat + 1
}

fn prev(repeat: i16) -> i16 {
    repeat - 1
}

struct RepeatExpr {
    total: i16,
}

impl Default for RepeatExpr {
    fn default() -> Self {
        Self {
            total: 0,
        }
    }
}

impl Object for RepeatExpr {
    const NAME: &str = "RepeatExpr";
    const GUID: u32 = 0x7F90_0050;

    fn init(&mut self) {
        let a: i16 = next(2);
        let b: i16 = prev(5);
        self.total = a + b;
    }
}
"#;
    compile_ok("repeat_in_expr.antics", repeat_in_expr);
    expect_err(
        "removed_repeat_expr_count.antics",
        r#"#[derive(Default)]
struct Bad {}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7F90_0051;

    fn init(&mut self) {
        let n: i16 = 2;
        repeat n + 1 {
            sleep(1);
        }
    }
}"#,
        "the 'repeat' keyword was removed",
    );

    // Medium 2: untyped template override `const X = 2;` for a template tuning `const X: i16;`
    // must NOT trigger `unused_decl`, while an unrelated unused `const Y = 3;` still does.
    let same_file_override = r#"trait Base: Object {
    const X: i16;
}

#[derive(Default)]
struct Probe {}

impl Object for Probe {
    const NAME: &str = "Probe";
    const GUID: u32 = 0x7F90_0052;
}

impl Base for Probe {
    const X = 2;
    const UNUSED = 9;
}
"#;
    compile_ok("same_file_override.antics", same_file_override);
    let diags = lint_v2_source(same_file_override, "same_file_override.antics").expect("lint");
    assert!(
        !diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("`X`")),
        "required template override `X` must not warn unused_decl: {diags:#?}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("`UNUSED`")),
        "unrelated unused constant `UNUSED` must still warn unused_decl: {diags:#?}"
    );

    // Low 1: cross-file template inheritance reports both `unused_decl` on non-override consts
    // and `shadowed_const` on block consts shadowing inherited template constants when both
    // files are linted together (while still avoiding false positives on legitimate overrides).
    let base_src = r#"pub trait Base: Object {
    const Z: i16 = 3;
}
"#;
    let child_src = r#"use crate::base::Base;

#[derive(Default)]
struct Probe {}

impl Object for Probe {
    const NAME: &str = "Probe";
    const GUID: u32 = 0x7F90_0053;

    fn init(&mut self) {
        const Z: i16 = 1;
        self.graphic = Z;
    }
}

impl Base for Probe {}

impl Probe {
    const UNUSED = 1;
}
"#;
    let cross_diags = lint_v2_sources(&[
        LintInput {
            name: "base.antics".to_owned(),
            source: base_src.to_owned(),
            path: None,
            pack_dir: None,
        },
        LintInput {
            name: "child.antics".to_owned(),
            source: child_src.to_owned(),
            path: None,
            pack_dir: None,
        },
    ])
    .expect("cross-file lint");
    assert!(
        cross_diags
            .iter()
            .any(|d| d.rule == "unused_decl" && d.message.contains("`UNUSED`")),
        "expected unused_decl for `UNUSED` in cross-file lint: {cross_diags:#?}"
    );
    assert!(
        cross_diags
            .iter()
            .any(|d| d.rule == "shadowed_const" && d.message.contains("`Z`")),
        "expected shadowed_const for block `Z` shadowing cross-file template `Base`: {cross_diags:#?}"
    );

    // Low 2: closure adapters in `for` loops report crisp iterator diagnostics rather than
    // failing with `expected expression, found Pipe`.
    expect_err(
        "for_iter_map_closure.antics",
        r#"#[derive(Default)]
struct Bad {
    n: i16,
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7F90_0054;

    fn init(&mut self) {
        for i in values.iter().map(|x| x) {
            self.n += i;
        }
    }
}"#,
        "iterator method '.iter(...)' is not supported",
    );
    expect_err(
        "for_filter_closure.antics",
        r#"#[derive(Default)]
struct Bad {
    n: i16,
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7F90_0055;

    fn init(&mut self) {
        for i in values.filter(|x| x > 0) {
            self.n += i;
        }
    }
}"#,
        "iterator method '.filter(...)' is not supported",
    );
    expect_err(
        "for_range_filter_closure.antics",
        r#"#[derive(Default)]
struct Bad {
    n: i16,
}

impl Object for Bad {
    const NAME: &str = "Bad";
    const GUID: u32 = 0x7F90_0056;

    fn init(&mut self) {
        for i in 0..5.filter(|x| x > 0) {
            self.n += i;
        }
    }
}"#,
        "iterator adapter '.filter(...)' is not supported",
    );
}
