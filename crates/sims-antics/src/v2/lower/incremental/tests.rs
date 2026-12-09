//! Incremental compiles checked against full compiles.
//!
//! The incremental base splits a source on its `struct Name`, trait impls and inherent
//! `impl Name { .. }` (`split_single_object`).

use super::*;
use crate::v2::{compile_expanded_v2_object, expand_v2_source_to_objects};

fn compile_v2_object_source(
    name: &str,
    source: &str,
    _pack: Option<&std::path::Path>,
) -> Result<CompiledObject> {
    let mut objs = expand_v2_source_to_objects(name, source, &PackResolverConfig::default())?;
    assert_eq!(objs.len(), 1);
    compile_expanded_v2_object(objs.remove(0))
}

fn base_source() -> String {
    r#"extern mod globals {
    #[id(256)]
    fn ping(#[temp(0)] a: i16);
}

#[bcon]
extern mod lib_consts {
    #[addr(4096)]
    const BASE_VAL: i16;
}

#[derive(Default)]
struct TestLamp {
    level: i16,
}

impl Object for TestLamp {
    const NAME: &str = "TestLamp";
    const GUID: u32 = 0x0010_0001;
}

impl TestLamp {
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const step: i16 = 5;
    }

    #[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn helper(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.helper();
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn unrelated(&mut self) {
        const LOCAL_STEP: i16 = 5;
        raw {
            local[0] := const[4096];
        }
        self.level = LOCAL_STEP;
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_body_edit_matches_full_compile_and_only_dirties_changed_tree() {
    let base_src = base_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    // 1. Identical text -> SameAsBase.
    assert!(matches!(
        base.try_compile(&base_src, true),
        IncrementalOutcome::SameAsBase
    ));

    // 2. Edit body of `helper` (4096) only.
    let edited = base_src.replace("let x: i16 = 1;", "let x: i16 = 2;");
    let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
    assert!(matches!(
        base.try_compile(&edited, true),
        IncrementalOutcome::DifferentBytes
    ));
    match base.try_compile(&edited, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            behaviors,
            dirty_ids,
        } => {
            assert_eq!(dirty_ids, vec![4096]);
            assert_eq!(iff_bytes, full.iff_bytes);
            assert_eq!(behaviors.len(), full.behaviors.len());
            for (id, bhav) in &behaviors {
                assert_eq!(
                    encode_bhav(bhav).expect("encode inc"),
                    encode_bhav(&full.behaviors[id]).expect("encode full")
                );
            }
        }
        _ => panic!("expected IncrementalOutcome::Recompiled"),
    }

    // 3. Edit tree with block `const` and `raw { ... const[4096] ... }` -> must NOT fall back.
    let edited_raw2 = base_src.replace("local[0] := const[4096];", "temp[0] := const[4096];");
    let full_raw2 = compile_v2_object_source("test.antics", &edited_raw2, None).expect("full raw2");
    match base.try_compile(&edited_raw2, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            dirty_ids,
            ..
        } => {
            assert_eq!(dirty_ids, vec![4098]);
            assert_eq!(iff_bytes, full_raw2.iff_bytes);
        }
        _ => panic!("expected incremental compile for tree containing raw `const` operand"),
    }
}

#[test]
fn incremental_preamble_use_addition_caches_and_matches_full_compile() {
    let base_src = base_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    // Adding a `use std::flags::ObjectFlags;` shifts every `extern mod` / `#[bcon]` down
    // by 1 line (changing Span.line); incremental compile must ignore Span differences and
    // memoize the preamble resolution.
    let with_use = format!("use std::flags::ObjectFlags;\n{base_src}");
    assert!(matches!(
        base.try_compile(&with_use, true),
        IncrementalOutcome::SameAsBase
    ));
    assert_eq!(base.preamble_cache.borrow().len(), 1);

    let with_use_and_edit = with_use.replace("let x: i16 = 1;", "let x: i16 = 3;");
    let full =
        compile_v2_object_source("test.antics", &with_use_and_edit, None).expect("full compiles");
    match base.try_compile(&with_use_and_edit, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            dirty_ids,
            ..
        } => {
            assert_eq!(dirty_ids, vec![4096]);
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        _ => panic!("expected incremental compile with cached preamble"),
    }
    assert_eq!(
        base.preamble_cache.borrow().len(),
        1,
        "identical modified preamble must hit preamble_cache"
    );
}

#[test]
fn incremental_signature_change_dirties_callee_and_caller_and_matches_full() {
    // Without a `raw` keep-layout tree, `copy_staging` stays false when `caller` stages
    // `self.helper(k)` in place; changing `#[temp(0)]` -> `#[temp(1)]` dirties both `helper`
    // and `caller` and takes the incremental fast path.
    let base_src = base_source()
            .replace(
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]\n    fn helper(&mut self) {\n        let x: i16 = 1;\n        self.level = x;\n        return;\n    }",
                "#[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]\n    fn helper(&mut self, #[temp(0)] v: i16) {\n        self.level = v;\n        return;\n    }",
            )
            .replace(
                "#[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]\n    fn caller(&mut self) {\n        self.helper();",
                "#[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]\n    fn caller(&mut self) {\n        let k: i16 = 7;\n        self.helper(k);",
            )
            .replace("        raw {\n            local[0] := const[4096];\n        }\n", "");
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(!base.captured.copy_staging);

    let edited = base_src.replace(
        "fn helper(&mut self, #[temp(0)] v: i16)",
        "fn helper(&mut self, #[temp(1)] v: i16)",
    );
    let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
    match base.try_compile(&edited, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            behaviors,
            mut dirty_ids,
        } => {
            dirty_ids.sort_unstable();
            assert_eq!(dirty_ids, vec![4096, 4097]);
            assert_eq!(iff_bytes, full.iff_bytes);
            assert_eq!(behaviors.len(), full.behaviors.len());
            for (id, bhav) in &behaviors {
                assert_eq!(
                    encode_bhav(bhav).expect("encode inc"),
                    encode_bhav(&full.behaviors[id]).expect("encode full")
                );
            }
        }
        IncrementalOutcome::SameAsBase => panic!("got SameAsBase"),
        IncrementalOutcome::DifferentBytes => panic!("got DifferentBytes"),
        IncrementalOutcome::V2Err { line, message } => {
            panic!("got V2Err({line:?}, {message})")
        }
        IncrementalOutcome::AirErr { tree, message } => {
            panic!("got AirErr({tree:?}, {message})")
        }
        IncrementalOutcome::Fallback => panic!("got Fallback"),
    }
}

#[test]
fn incremental_copy_staging_witness_handles_untouched_and_dirty_witnesses() {
    // `witness` stages `self.sink(7)` in place alongside a `raw` keep-layout block,
    // triggering `copy_staging = true` on pass 1. Editing an unrelated tree (`other`) keeps
    // `witness` untouched and stays on the incremental fast path; editing `witness` itself
    // dirties the sole witness and must fall back conservatively.
    let src = r#"#[derive(Default)]
struct CopyStageObj {
    level: i16,
}

impl Object for CopyStageObj {
    const NAME: &str = "CopyStageObj";
    const GUID: u32 = 0x0011_2244;
}

impl CopyStageObj {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn sink(&mut self, #[temp(0)] v: i16) {
        self.level = v;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn witness(&mut self) {
        self.sink(7);
        raw {
            local[0] := 1;
        }
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn other(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }
}
"#;
    let built = IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(base.captured.copy_staging);
    assert!(base.captured.pass1_staging.is_some());

    // Editing `other` leaves `witness` untouched -> incremental fast path matches full compile.
    let edit_other = src.replace("let x: i16 = 1;", "let x: i16 = 2;");
    let full = compile_v2_object_source("test.antics", &edit_other, None).expect("full compiles");
    match base.try_compile(&edit_other, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            dirty_ids,
            ..
        } => {
            assert_eq!(dirty_ids, vec![4098]);
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        _ => panic!("expected incremental recompile when copy_staging witness is untouched"),
    }

    // Editing `witness` dirties the sole copy_staging witness -> must fall back conservatively.
    let edit_witness = src.replace("self.sink(7);", "self.sink(8);");
    assert!(matches!(
        base.try_compile(&edit_witness, false),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_reports_exact_v2_error_line_and_falls_back_on_object_flag_flip() {
    let base_src = base_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    // Error in dirty tree reports exact line matching full compile.
    let bad = base_src.replace("self.level = x;", "self.no_such_state = x;");
    let full_err =
        compile_v2_object_source("test.antics", &bad, None).expect_err("full compile must fail");
    match base.try_compile(&bad, false) {
        IncrementalOutcome::V2Err { line, .. } => {
            assert_eq!(line, full_err.span.map(|s| s.line));
        }
        _ => panic!("expected V2Err"),
    }

    // Introducing a `global[34]` read flips `reads_global_34` object-wide -> must fall back.
    let flip = base_src.replace("let x: i16 = 1;", "let x: i16 = global[34];");
    assert!(matches!(
        base.try_compile(&flip, false),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_dialog_intern_order_falls_back_when_early_tree_interns_later_string() {
    // Early tree uses slot 2 by index; later tree interns "alpha" (1) then "beta" (2).
    // Editing the early tree to intern "beta" must fall back instead of falsely hitting
    // slot 2 from the final dialog table.
    let src = r#"#[derive(Default)]
struct DialogOrderObj {
}

impl Object for DialogOrderObj {
    const NAME: &str = "DialogOrderObj";
    const GUID: u32 = 0x0011_2255;
}

impl DialogOrderObj {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn early(&mut self) {
        Dialog::new().message(2).show();
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn late(&mut self) {
        Dialog::new().message("alpha").show();
        Dialog::new().message("beta").show();
        return;
    }
}
"#;
    let built = IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    let edited = src.replace(".message(2)", ".message(\"beta\")");
    let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
    assert_ne!(
        full.iff_bytes, built.compiled.iff_bytes,
        "full compile changes string order and BHAV bytes"
    );
    assert!(matches!(
        base.try_compile(&edited, true),
        IncrementalOutcome::Fallback
    ));
    assert!(matches!(
        base.try_compile(&edited, false),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_extern_mod_rename_and_object_name_collision_fall_back() {
    // 1. Renaming the second empty object-scoped extern mod to the first's name must fall back
    //    so full compilation catches the duplicate binding.
    let src = r#"#[derive(Default)]
struct ExtCollisionObj {
}

impl Object for ExtCollisionObj {
    const NAME: &str = "ExtCollisionObj";
    const GUID: u32 = 0x0011_2266;
}

impl ExtCollisionObj {
    extern mod first_ext {}
    extern mod second_ext {}

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn noop(&mut self) {
        return;
    }
}
"#;
    let built = IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    let dup_local = src.replace("extern mod second_ext {}", "extern mod first_ext {}");
    assert!(compile_v2_object_source("test.antics", &dup_local, None).is_err());
    assert!(matches!(
        base.try_compile(&dup_local, true),
        IncrementalOutcome::Fallback
    ));

    // 2. Adding a top-level extern mod named after the object's derived type must fall back
    //    so full compilation catches the duplicate top-level item.
    let top_collision = format!("extern mod ExtCollisionObj {{}}\n{src}");
    assert!(compile_v2_object_source("test.antics", &top_collision, None).is_err());
    assert!(matches!(
        base.try_compile(&top_collision, true),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_sibling_frame_check_drops_calls_from_dirty_caller() {
    // Start with a `share_tails` caller passing 4 inline args to a 4-arg callee.
    // In one trial, widen the callee to 5 args and switch the caller to pass temps.
    // Both versions compile cleanly; incremental must not reject using the stale cached call.
    let src = r#"#[derive(Default)]
struct SiblingFrameObj {
    level: i16,
}

impl Object for SiblingFrameObj {
    const NAME: &str = "SiblingFrameObj";
    const GUID: u32 = 0x0011_2277;
}

impl SiblingFrameObj {
    #[bhav(id = 4096, args = 4, locals = 0, format = 0x8002, revision = 0)]
    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16) {
        self.level = a;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0, share_tails)]
    fn caller(&mut self) {
        raw {
            call 4096(1, 2, 3, 4);
        }
        return;
    }
}
"#;
    let built = IncrementalV2Base::build_with_compile("test.antics", src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    let edited = src
            .replace(
                "#[bhav(id = 4096, args = 4, locals = 0, format = 0x8002, revision = 0)]\n    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16)",
                "#[bhav(id = 4096, args = 5, locals = 0, format = 0x8002, revision = 0)]\n    fn callee(&mut self, a: i16, b: i16, c: i16, d: i16, e: i16)",
            )
            .replace("call 4096(1, 2, 3, 4);", "call 4096(temps);");
    let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
    match base.try_compile(&edited, false) {
        IncrementalOutcome::Recompiled { iff_bytes, .. } => {
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        other => panic!(
            "expected Recompiled, got unexpected outcome ({})",
            match other {
                IncrementalOutcome::SameAsBase => "SameAsBase".to_owned(),
                IncrementalOutcome::DifferentBytes => "DifferentBytes".to_owned(),
                IncrementalOutcome::Fallback => "Fallback".to_owned(),
                IncrementalOutcome::V2Err { message, .. } => message,
                IncrementalOutcome::AirErr { message, .. } => message,
                IncrementalOutcome::Recompiled { .. } => unreachable!(),
            }
        ),
    }
}

#[test]
fn incremental_rejects_form_feed_trailing_whitespace() {
    let base_src = base_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    let with_ff = format!("{base_src}\x0c");
    assert!(compile_v2_object_source("test.antics", &with_ff, None).is_err());
    assert!(!matches!(
        base.try_compile(&with_ff, true),
        IncrementalOutcome::SameAsBase | IncrementalOutcome::Recompiled { .. }
    ));
}

/// A preamble edit that rebinds a prelude name: compare it with a full compile.
fn assert_preamble_rebind_matches_full(base_src: &str, edited: &str) {
    let built =
        IncrementalV2Base::build_with_compile("test.antics", base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let base_bytes = compile_v2_object_source("test.antics", base_src, None)
        .expect("base full")
        .iff_bytes;
    let full = compile_v2_object_source("test.antics", edited, None).expect("edited full");
    assert_ne!(
        full.iff_bytes, base_bytes,
        "the rebind must change the bytes"
    );
    assert!(!matches!(
        base.try_compile(edited, true),
        IncrementalOutcome::SameAsBase
    ));
    match base.try_compile(edited, false) {
        IncrementalOutcome::Recompiled { iff_bytes, .. } => assert_eq!(iff_bytes, full.iff_bytes),
        IncrementalOutcome::Fallback => {}
        _ => panic!("expected a recompile or a fallback"),
    }
}

#[test]
fn incremental_preamble_alias_of_a_prelude_type_is_not_the_base() {
    // `BudgetCategory` is a prelude type in `std::engine`; the alias binds another type
    // from the same module, so the owner alone does not tell them apart.
    let src = r#"#[derive(Default)]
struct PreludeAliasObj {
    level: i16,
}

impl Object for PreludeAliasObj {
    const NAME: &str = "PreludeAliasObj";
    const GUID: u32 = 0x7E35_0101;
}

impl PreludeAliasObj {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn mode(&mut self) {
        self.level = BudgetCategory::Buy as i16;
        return;
    }
}
"#;
    let edited = format!("use std::engine::InterfaceMode as BudgetCategory;\n{src}");
    assert_preamble_rebind_matches_full(src, &edited);
}

#[test]
fn incremental_preamble_import_over_a_bcon_table_is_not_the_base() {
    // A BCON table shadows a prelude type of its name, but not an explicit import.
    let src = r#"#[derive(Default)]
struct PreludeBconObj {
    level: i16,
}

impl Object for PreludeBconObj {
    const NAME: &str = "PreludeBconObj";
    const GUID: u32 = 0x7E35_0102;
}

impl PreludeBconObj {
    #[bcon(id = 4096, label = "Tuning")]
    mod BudgetCategory {
        const Buy: i16 = 9;
    }

    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn mode(&mut self) {
        self.level = BudgetCategory::Buy as i16;
        return;
    }
}
"#;
    let edited = format!("use std::engine::BudgetCategory;\n{src}");
    assert_preamble_rebind_matches_full(src, &edited);
}

#[test]
fn incremental_preamble_alias_to_another_const_of_the_module_is_not_the_base() {
    // Both aliases come from `std::time`: only the declared name tells them apart.
    let src = r#"#[derive(Default)]
struct PreludeConstAliasObj {
    level: i16,
}

impl Object for PreludeConstAliasObj {
    const NAME: &str = "PreludeConstAliasObj";
    const GUID: u32 = 0x7E35_0103;
}

impl PreludeConstAliasObj {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn mode(&mut self) {
        self.level = Span;
        return;
    }
}
"#;
    let base = format!("use std::time::TICKS_PER_MINUTE as Span;\n{src}");
    let edited = format!("use std::time::TICKS_PER_HOUR as Span;\n{src}");
    assert_preamble_rebind_matches_full(&base, &edited);
}

/// An object whose trees declare their contexts (v3 Stage 1).
fn contexts_source() -> String {
    r#"#[derive(Default)]
struct TestDial {
    level: i16,
}

impl Object for TestDial {
    const NAME: &str = "TestDial";
    const GUID: u32 = 0x0010_0002;
}

impl TestDial {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn reader(&mut self, world: &World) {
        self.level = world.hour;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn helper(&mut self) {
        self.level = 1;
        return;
    }

    #[bhav(id = 4098, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self, world: &World) {
        self.helper();
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_trials_of_a_file_with_contexts_run_the_capability_check() {
    let base_src = contexts_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");

    // A body edit within the declared contexts builds incrementally, as a full build does.
    let edited = base_src.replace("self.level = world.hour;", "self.level = world.hour + 1;");
    let full = compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
    match base.try_compile(&edited, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            dirty_ids,
            ..
        } => {
            assert_eq!(dirty_ids, vec![4096]);
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        _ => panic!("expected an incremental compile"),
    }

    // A write through a read-only context is refused: the trial falls back to the full build,
    // which reports it (a clean unit's base span may have moved).
    let write = base_src.replace("self.level = world.hour;", "world.hour = 1;");
    compile_v2_object_source("test.antics", &write, None).expect_err("full fails");
    assert!(matches!(
        base.try_compile(&write, true),
        IncrementalOutcome::Fallback
    ));

    // A clean caller is checked too: its callee, which declares no contexts, now reaches the
    // lot, which the caller (declaring only `world: &World`) does not declare.
    let reach = base_src.replace(
        "self.level = 1;",
        "for _ in lot.sims() {\n            self.level = 1;\n        }",
    );
    let err = compile_v2_object_source("test.antics", &reach, None).expect_err("full fails");
    assert!(err.message.contains("lot"), "{err:?}");
    assert!(matches!(
        base.try_compile(&reach, true),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_trials_fall_back_when_a_tree_is_renamed() {
    // Renamed to a built-in `self.f()` method, the tree collides with it: the full build
    // refuses that, so the trial must not accept it.
    let src = base_source();
    let built = IncrementalV2Base::build_with_compile("test.antics", &src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let renamed = src.replace("fn unrelated(&mut self)", "fn refresh(&mut self)");
    let err = compile_v2_object_source("test.antics", &renamed, None).expect_err("full fails");
    assert!(err.message.contains("built-in"), "{err:?}");
    assert!(matches!(
        base.try_compile(&renamed, true),
        IncrementalOutcome::Fallback
    ));
    // A harmless rename falls back too, and the full build takes it.
    let harmless = src.replace("fn unrelated(&mut self)", "fn other(&mut self)");
    compile_v2_object_source("test.antics", &harmless, None).expect("full compiles");
    assert!(matches!(
        base.try_compile(&harmless, true),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_trials_fall_back_when_a_table_entry_changes() {
    // A tree's `#[interaction]` entry builds the table, not the tree: a trial that sees only
    // the tree must not call the edit the base.
    let original = r#"
#[derive(Default)]
struct SynthProbe {
}

impl Object for SynthProbe {
    const NAME: &str = "Synth Probe";
    const GUID: u32 = 0x7E38_0320;
}

impl SynthProbe {
    #[bhav(id = 4500)]
    #[interaction("First")]
    fn act(&mut self, sim: &mut Sim) -> bool { true }
}
"#;
    // Spaced inside its brackets, the attribute is the same token.
    for original in [
        original.to_owned(),
        original.replace("#[interaction", "#[ interaction"),
    ] {
        let edited = original.replace("First", "Second");
        let built = IncrementalV2Base::build_with_compile("probe.antics", &original)
            .expect("base compiles");
        let base = built.base.expect("incremental base");
        let full = compile_v2_object_source("probe.antics", &edited, None).expect("full compiles");
        assert_ne!(base.base_iff_bytes(), full.iff_bytes.as_slice());
        assert!(matches!(
            base.try_compile(&edited, true),
            IncrementalOutcome::Fallback
        ));
    }
}

/// A trial's build of `edited` against the base built from `base_src`: the same bytes and
/// trees as the full build, with `dirty` the trees it rebuilt.
fn assert_trial_matches_full(base_src: &str, edited: &str, dirty: &[u16]) {
    let built =
        IncrementalV2Base::build_with_compile("test.antics", base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", edited, None).expect("full compiles");
    match base.try_compile(edited, false) {
        IncrementalOutcome::Recompiled {
            iff_bytes,
            behaviors,
            mut dirty_ids,
        } => {
            dirty_ids.sort_unstable();
            assert_eq!(dirty_ids, dirty);
            assert_eq!(iff_bytes, full.iff_bytes);
            for (id, bhav) in &behaviors {
                assert_eq!(
                    encode_bhav(bhav).expect("encode inc"),
                    encode_bhav(&full.behaviors[id]).expect("encode full")
                );
            }
        }
        IncrementalOutcome::SameAsBase => panic!("got SameAsBase"),
        IncrementalOutcome::DifferentBytes => panic!("got DifferentBytes"),
        IncrementalOutcome::V2Err { line, message } => {
            panic!("got V2Err({line:?}, {message})")
        }
        IncrementalOutcome::AirErr { tree, message } => {
            panic!("got AirErr({tree:?}, {message})")
        }
        IncrementalOutcome::Fallback => panic!("got Fallback"),
    }
    // The bytes-only trial agrees.
    assert!(matches!(
        base.try_compile(edited, true),
        IncrementalOutcome::DifferentBytes | IncrementalOutcome::SameAsBase
    ));
}

fn cursor_source() -> String {
    r#"#[derive(Default)]
struct SynthCursor {
    level: i16,
}

impl Object for SynthCursor {
    const NAME: &str = "Synth Cursor";
    const GUID: u32 = 0x7E38_0330;
}

impl SynthCursor {
    #[bhav(id = 4096)]
    fn mark(&mut self) {
        stack_obj.attr[1] = 2;
        return;
    }

    #[bhav(id = 4097)]
    fn caller(&mut self) {
        stack_obj = self.id;
        self.mark();
        return;
    }

    #[bhav(id = 4098)]
    fn unrelated(&mut self) {
        self.level = 3;
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_trial_adds_and_drops_a_stack_obj_parameter_as_the_full_build_does() {
    // The lift's cursor handles: a tree gains a `#[stack_obj]` parameter and its caller passes
    // the cursor; the caller is rebuilt with the new arguments, the unrelated tree is not.
    let base_src = cursor_source();
    let edited = base_src
        .replace(
            "fn mark(&mut self) {\n        stack_obj.attr[1] = 2;",
            "fn mark(&mut self, #[stack_obj] obj: Object) {\n        obj.attr[1] = 5;",
        )
        .replace("self.mark();", "self.mark(stack_obj);");
    assert_ne!(edited, base_src);
    assert_trial_matches_full(&base_src, &edited, &[4096, 4097]);
    // And back: the parameter goes.
    assert_trial_matches_full(&edited, &base_src, &[4096, 4097]);
    // Only the signature changes: the caller is rebuilt against it (and fails as the full
    // build does when it no longer passes the cursor).
    let sig_only = base_src.replace(
        "fn mark(&mut self) {\n        stack_obj.attr[1] = 2;",
        "fn mark(&mut self, #[stack_obj] obj: Object) {\n        stack_obj.attr[1] = 2;",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", &sig_only, None);
    match (base.try_compile(&sig_only, false), full) {
        (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
        (IncrementalOutcome::Fallback, _) => {}
        (other, full) => panic!(
            "trial and full build disagree: {} vs {:?}",
            match other {
                IncrementalOutcome::SameAsBase => "SameAsBase".to_owned(),
                IncrementalOutcome::DifferentBytes => "DifferentBytes".to_owned(),
                IncrementalOutcome::Recompiled { .. } => "Recompiled".to_owned(),
                IncrementalOutcome::V2Err { message, .. }
                | IncrementalOutcome::AirErr { message, .. } => message,
                IncrementalOutcome::Fallback => "Fallback".to_owned(),
            },
            full.map(|_| ()).map_err(|e| e.message)
        ),
    }
}

#[test]
fn incremental_trial_imports_and_drops_a_std_helper_as_the_full_build_does() {
    // The lift's idioms import a `std` helper where a tree starts calling it (and drop the
    // import with the last call): the trees that name it are rebuilt, the others are not.
    let base_src = cursor_source();
    let edited = format!("use std::rng::one_in;\n\n{base_src}").replace(
        "        self.level = 3;\n",
        "        if one_in(4) {\n            self.level = 3;\n        }\n",
    );
    assert_trial_matches_full(&base_src, &edited, &[4098]);
    assert_trial_matches_full(&edited, &base_src, &[4098]);
    // An import alone changes no tree.
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(matches!(
        base.try_compile(&format!("use std::rng::one_in;\n\n{base_src}"), false),
        IncrementalOutcome::SameAsBase
    ));
    // A helper of the file itself (not `std`) still builds in full.
    let own = base_src.replace(
        "#[derive(Default)]",
        "fn one_in(n: i16) -> bool {\n    n > 2\n}\n\n#[derive(Default)]",
    );
    assert!(matches!(
        base.try_compile(&own, false),
        IncrementalOutcome::Fallback
    ));
}

/// A trial of `edited` against the base built from `base_src` never claims what the full
/// build does not give: `SameAsBase` only for the base's bytes, `Recompiled` only with the
/// full build's bytes, and never a success where the full build refuses the file.
fn assert_trial_agrees_with_full(case: &str, base_src: &str, edited: &str) {
    let built =
        IncrementalV2Base::build_with_compile("test.antics", base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let full = compile_v2_object_source("test.antics", edited, None);
    for bytes_only in [false, true] {
        match (base.try_compile(edited, bytes_only), &full) {
            (IncrementalOutcome::Fallback, _) => {}
            (IncrementalOutcome::SameAsBase, Ok(full)) => {
                assert_eq!(base.base_iff_bytes(), full.iff_bytes.as_slice(), "{case}");
            }
            (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
                assert_eq!(iff_bytes, full.iff_bytes, "{case}");
            }
            (IncrementalOutcome::DifferentBytes, Ok(full)) => {
                assert_ne!(base.base_iff_bytes(), full.iff_bytes.as_slice(), "{case}");
            }
            (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
            (IncrementalOutcome::SameAsBase, Err(e)) => {
                panic!(
                    "{case}: trial SameAsBase, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::Recompiled { .. }, Err(e)) => {
                panic!(
                    "{case}: trial Recompiled, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::DifferentBytes, Err(e)) => {
                panic!(
                    "{case}: trial DifferentBytes, full build refuses: {}",
                    e.message
                )
            }
            (IncrementalOutcome::V2Err { message, .. }, Ok(_))
            | (IncrementalOutcome::AirErr { message, .. }, Ok(_)) => {
                panic!("{case}: trial refuses ({message}), full build succeeds")
            }
        }
    }
}

#[test]
fn incremental_trials_agree_with_the_full_build_on_attributes_imports_cursor_and_tails() {
    let base_src = cursor_source();
    // A callback-table registration added to an unchanged tree changes the object's tables.
    let callback = base_src.replace(
        "    #[bhav(id = 4098)]\n",
        "    #[bhav(id = 4098)]\n    #[callback(17)]\n",
    );
    assert_ne!(callback, base_src);
    assert_trial_agrees_with_full("callback", &base_src, &callback);
    assert_trial_agrees_with_full("callback dropped", &callback, &base_src);
    // A `std` import whose local name a tree takes collides with it.
    let collide = format!("use std::rng::one_in as mark;\n\n{base_src}");
    assert!(compile_v2_object_source("test.antics", &collide, None).is_err());
    assert_trial_agrees_with_full("import collides", &base_src, &collide);
    // A leftover tail expression in a void tree.
    let tail = base_src.replace(
        "        self.mark();\n        return;\n",
        "        self.mark()\n",
    );
    assert_ne!(tail, base_src);
    assert!(compile_v2_object_source("test.antics", &tail, None).is_err());
    assert_trial_agrees_with_full("tail", &base_src, &tail);
    // A top-level `extern mod` fn that gains a `#[stack_obj]` parameter, spaced.
    let with_ext = format!(
        "extern mod globals {{\n    #[id(256)]\n    fn ping();\n}}\n\n{}",
        base_src.replace(
            "        self.level = 3;\n",
            "        globals::ping();\n        self.level = 3;\n"
        )
    );
    let ext_obj = with_ext.replace("fn ping();", "fn ping(#[stack_obj ] obj: Object);");
    assert_trial_agrees_with_full("extern stack_obj", &with_ext, &ext_obj);
}

fn hooks_source() -> String {
    r#"#[derive(Default)]
struct HookLamp {
    level: i16,
    mode: i16,
}

impl Object for HookLamp {
    const NAME: &str = "HookLamp";
    const GUID: u32 = 0x0011_3301;

    #[bhav(id = 4100, label = "init lamp")]
    fn init(&mut self) {
        self.level = 1;
    }

    fn run(&mut self) {
        loop {
            self.level = 2;
            idle(5);
        }
    }

    #[bhav(id = 4102, label = "load lamp")]
    fn load(&mut self, world: &World) {
        if world.expansions.has_bit(5) {
            self.level = 4;
        }
    }

    fn cleanup(&mut self) {
        self.level = 0;
    }
}

impl HookLamp {
    #[bhav(id = 4096, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn sink(&mut self, #[temp(0)] v: i16) {
        self.level = v;
        return;
    }

    #[bhav(id = 4097, args = 0, locals = 1, format = 0x8002, revision = 0)]
    fn other(&mut self) {
        let x: i16 = 1;
        self.level = x;
        return;
    }
}
"#
    .to_owned()
}

/// The ids of `source`'s lifecycle hook trees, by tree label.
fn hook_ids(source: &str) -> BTreeMap<&'static str, u16> {
    let built = IncrementalV2Base::build_with_compile("test.antics", source).expect("compiles");
    let base = built.base.expect("incremental base built");
    base.captured
        .hooks
        .iter()
        .map(|h| (h.tree.tree_label, h.tree.id))
        .collect()
}

#[test]
fn incremental_hook_body_edits_match_the_full_build() {
    let base_src = hooks_source();
    let ids = hook_ids(&base_src);
    assert_eq!(ids["Init"], 4100);
    assert_eq!(ids["Load"], 4102);
    // Each hook's body alone.
    let init = base_src.replace("self.level = 1;", "self.level = 7;");
    assert_trial_matches_full(&base_src, &init, &[4100]);
    let run = base_src.replace(
        "self.level = 2;",
        "self.level = 9;\n            self.sink(1);",
    );
    assert_trial_matches_full(&base_src, &run, &[ids["Main"]]);
    let load = base_src.replace("has_bit(5)", "has_bit(6)");
    assert_trial_matches_full(&base_src, &load, &[4102]);
    let cleanup = base_src.replace("self.level = 0;", "self.level = -1;");
    assert_trial_matches_full(&base_src, &cleanup, &[ids["Cleanup"]]);
    // A hook that grows by lines, with a tree after it edited too.
    let both = base_src
        .replace(
            "self.level = 1;\n",
            "self.level = 1;\n        self.mode = 4;\n        self.mode = 5;\n",
        )
        .replace("let x: i16 = 1;", "let x: i16 = 2;");
    assert_trial_matches_full(&base_src, &both, &[4097, 4100]);
    // Every hook at once.
    let all = init
        .replace("self.level = 2;", "self.level = 8;")
        .replace("has_bit(5)", "has_bit(2)")
        .replace("self.level = 0;", "self.level = 6;");
    let mut every = vec![4100, 4102, ids["Main"], ids["Cleanup"]];
    every.sort_unstable();
    assert_trial_matches_full(&base_src, &all, &every);
    // An edit back to the base's text from an edited base.
    assert_trial_matches_full(&init, &base_src, &[4100]);
}

#[test]
fn incremental_hook_trials_fall_back_or_refuse_as_the_full_build_does() {
    let base_src = hooks_source();
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    let falls_back = |case: &str, edited: &str| {
        assert_ne!(edited, base_src, "{case}");
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    // A hook's signature, attributes or presence, a field, a catalog const, the trait header.
    falls_back(
        "signature",
        &base_src.replace("fn cleanup(&mut self) {", "fn cleanup(&self) {"),
    );
    falls_back(
        "context parameter",
        &base_src.replace("fn load(&mut self, world: &World)", "fn load(&mut self)"),
    );
    falls_back(
        "attribute",
        &base_src.replace("label = \"init lamp\"", "label = \"init lamp 2\""),
    );
    falls_back(
        "hook added",
        &base_src.replace(
            "    fn cleanup(&mut self) {",
            "    fn reset(&mut self) {\n        self.level = 5;\n    }\n\n    fn cleanup(&mut self) {",
        ),
    );
    falls_back(
        "field",
        &base_src.replace("    mode: i16,\n", "    mode: i16,\n    extra: i16,\n"),
    );
    falls_back(
        "catalog const",
        &base_src.replace(
            "const NAME: &str = \"HookLamp\";",
            "const NAME: &str = \"Lamp\";",
        ),
    );
    falls_back(
        "const between hooks",
        &base_src.replace(
            "    fn run(&mut self) {",
            "    const PRICE: u16 = 5;\n\n    fn run(&mut self) {",
        ),
    );
    falls_back(
        "trait header",
        &base_src.replace("impl Object for HookLamp {", "impl Object for  HookLamp {"),
    );
    // A hook body that flips an object-wide fact: a call staged in place beside a `raw` block
    // makes every tree stage by copying.
    falls_back(
        "object flag",
        &base_src.replace(
            "        self.level = 0;\n",
            "        self.sink(7);\n        raw {\n            local[0] := 1;\n        }\n",
        ),
    );
    // A hook body that interns a dialog string.
    falls_back(
        "dialog string",
        &base_src.replace("self.level = 0;", "Dialog::new().message(\"bye\").show();"),
    );
    // A hook body that mentions a tree whose signature changed.
    let calls_sink = base_src.replace("self.level = 0;", "self.sink(3);");
    let sig = calls_sink.replace(
        "fn sink(&mut self, #[temp(0)] v: i16)",
        "fn sink(&mut self, #[temp(1)] v: i16)",
    );
    let built_calls =
        IncrementalV2Base::build_with_compile("test.antics", &calls_sink).expect("compiles");
    assert!(matches!(
        built_calls.base.expect("base").try_compile(&sig, false),
        IncrementalOutcome::Fallback
    ));
    assert_trial_agrees_with_full("callee signature", &calls_sink, &sig);

    // Hook bodies the full build refuses go through the full build, which reports the
    // file's first error.
    let refuses = |case: &str, edited: &str| {
        assert!(
            compile_v2_object_source("test.antics", edited, None).is_err(),
            "{case}: the full build refuses"
        );
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    refuses(
        "unknown name",
        &base_src.replace("self.level = 1;", "self.level = nowhere;"),
    );
    refuses(
        "syntax",
        &base_src.replace("self.level = 0;", "self.level = ;"),
    );
    refuses(
        "missing semicolon",
        &base_src.replace("self.level = 0;", "self.level = 0"),
    );
}

#[test]
fn incremental_hook_trials_of_a_copy_staging_object_keep_the_pass_one_witness() {
    // `copy_staging` turns on when a call stages in place in an object with a `raw`
    // keep-layout block (`self.sink(7);` beside `raw { .. }`). A hook edit stays on the
    // incremental path while the clean units alone still witness that on pass 1.
    let tree_witness = hooks_source().replace(
        "        let x: i16 = 1;\n        self.level = x;",
        "        self.sink(7);\n        raw {\n            local[0] := 1;\n        }",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &tree_witness).expect("compiles");
    let base = built.base.expect("incremental base built");
    assert!(base.captured.copy_staging);
    let p1 = base.captured.pass1_staging.as_ref().expect("pass-1 facts");
    assert_eq!(p1.per_hook.len(), base.captured.hooks.len());
    let ids = hook_ids(&tree_witness);
    // The witness is a tree: every hook edit is relowered alone.
    for (old, new, hook) in [
        ("self.level = 1;", "self.level = 7;", "Init"),
        ("self.level = 2;", "self.level = 9;", "Main"),
        ("self.level = 4;", "self.level = 3;", "Load"),
        ("self.level = 0;", "self.level = 5;", "Cleanup"),
    ] {
        assert_trial_matches_full(&tree_witness, &tree_witness.replace(old, new), &[ids[hook]]);
    }
    // Editing the witness tree itself falls back (as before).
    let edit_witness = tree_witness.replace("self.sink(7);", "self.sink(8);");
    assert!(matches!(
        base.try_compile(&edit_witness, false),
        IncrementalOutcome::Fallback
    ));
    assert_trial_agrees_with_full("witness tree", &tree_witness, &edit_witness);

    // The witness is the `cleanup` hook: other hooks and trees stay incremental, and an edit
    // of the hook falls back, alone or with another hook.
    let hook_witness = hooks_source().replace(
        "    fn cleanup(&mut self) {\n        self.level = 0;\n    }",
        "    fn cleanup(&mut self) {\n        self.sink(7);\n        raw {\n            local[0] := 1;\n        }\n    }",
    );
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &hook_witness).expect("compiles");
    let base = built.base.expect("incremental base built");
    assert!(base.captured.copy_staging);
    let ids = hook_ids(&hook_witness);
    let init = hook_witness.replace("self.level = 1;", "self.level = 7;");
    assert_trial_matches_full(&hook_witness, &init, &[ids["Init"]]);
    let tree = hook_witness.replace("let x: i16 = 1;", "let x: i16 = 2;");
    assert_trial_matches_full(&hook_witness, &tree, &[4097]);
    for (case, edited) in [
        (
            "witness hook",
            hook_witness.replace("self.sink(7);", "self.sink(8);"),
        ),
        (
            "witness hook and another",
            init.replace("self.sink(7);", "self.sink(8);"),
        ),
    ] {
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(&edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &hook_witness, &edited);
    }
}

/// [`hooks_source`] without its `load` hook: no unit declares a context.
fn hooks_source_without_contexts() -> String {
    let src = hooks_source().replace(
        "    #[bhav(id = 4102, label = \"load lamp\")]\n    fn load(&mut self, world: &World) {\n        if world.expansions.has_bit(5) {\n            self.level = 4;\n        }\n    }\n\n",
        "",
    );
    assert!(!src.contains("World"), "{src}");
    src
}

#[test]
fn incremental_trials_check_every_unit_s_contexts_outside_the_lift_syntax() {
    let base_src = hooks_source_without_contexts();
    let refused = |case: &str, edited: &str| {
        assert!(
            compile_v2_object_source("test.antics", edited, None).is_err(),
            "{case}: the full build refuses"
        );
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    // A `World` read in a unit that declares no context, dead or reachable, in a hook or a
    // tree: v3.0 checks every unit.
    refused(
        "dead world read in a hook",
        &base_src.replace(
            "self.level = 1;",
            "self.level = 1;\n        if false {\n            self.level = world.expansions;\n        }",
        ),
    );
    refused(
        "world read in a hook",
        &base_src.replace(
            "self.level = 1;",
            "if world.expansions.has_bit(5) {\n            self.level = 4;\n        }",
        ),
    );
    refused(
        "world read in a tree",
        &base_src.replace("let x: i16 = 1;", "let x: i16 = world.expansions;"),
    );
    // The full build checks contexts before it lowers: a trial with a context error in one
    // unit and a lowering error in another reports what the full build reports.
    refused(
        "context error in a hook, unknown name in another",
        &base_src
            .replace(
                "self.level = 1;",
                "if world.expansions.has_bit(5) {\n            self.level = 4;\n        }",
            )
            .replace("self.level = 0;", "self.level = nowhere;"),
    );
    let two_trees = base_src
        .replace("self.level = v;", "self.level = nowhere;")
        .replace("let x: i16 = 1;", "let x: i16 = world.expansions;");
    let full_err = compile_v2_object_source("test.antics", &two_trees, None)
        .expect_err("the full build refuses");
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    for bytes_only in [false, true] {
        match base.try_compile(&two_trees, bytes_only) {
            IncrementalOutcome::Fallback => {}
            IncrementalOutcome::V2Err { message, .. } => assert_eq!(message, full_err.message),
            _ => panic!("two trees: the trial must not accept"),
        }
    }
    // The lift's syntax skips units without contexts, in the full build and the trial alike.
    let _lift = crate::v2::LiftSyntaxGuard::set(true);
    let lift_base =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let lift_base = lift_base.base.expect("incremental base built");
    let dead = base_src.replace(
        "self.level = 1;",
        "self.level = 1;\n        if false {\n            self.level = world.expansions;\n        }",
    );
    let full = compile_v2_object_source("test.antics", &dead, None);
    match (lift_base.try_compile(&dead, false), full) {
        (IncrementalOutcome::Fallback, _) => {}
        (IncrementalOutcome::Recompiled { iff_bytes, .. }, Ok(full)) => {
            assert_eq!(iff_bytes, full.iff_bytes);
        }
        (IncrementalOutcome::SameAsBase, Ok(full)) => {
            assert_eq!(lift_base.base_iff_bytes(), full.iff_bytes.as_slice());
        }
        (IncrementalOutcome::V2Err { .. } | IncrementalOutcome::AirErr { .. }, Err(_)) => {}
        _ => panic!("lift syntax: the trial disagrees with the full build"),
    }
    // A base built under one thread mode is not trialed under another.
    drop(_lift);
    assert!(matches!(
        lift_base.try_compile(
            &base_src.replace("self.level = 1;", "self.level = 7;"),
            false
        ),
        IncrementalOutcome::Fallback
    ));
}

#[test]
fn incremental_trials_fall_back_where_a_block_const_reads_a_const_item() {
    let base_src = format!("const STEP = 7;\n\n{}", hooks_source());
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    // A block `const` typed by a `const` item: only the whole-file parse knows its type.
    for (case, edited) in [
        (
            "bool const of an i16 item in a hook",
            base_src.replace(
                "self.level = 1;",
                "const UNUSED: bool = STEP;\n        self.level = 1;",
            ),
        ),
        (
            "bool const of an i16 item in a tree",
            base_src.replace(
                "let x: i16 = 1;",
                "const UNUSED: bool = STEP;\n        let x: i16 = 1;",
            ),
        ),
        (
            "i16 const of an i16 item in a hook",
            base_src.replace(
                "self.level = 1;",
                "const K: i16 = STEP;\n        self.level = K;",
            ),
        ),
    ] {
        assert_eq!(
            compile_v2_object_source("test.antics", &edited, None).is_err(),
            case.starts_with("bool"),
            "{case}"
        );
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(&edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, &edited);
    }
    // A block `const` of a literal stays incremental.
    let literal = base_src.replace(
        "self.level = 1;",
        "const K: i16 = 3;\n        self.level = K;",
    );
    let ids = hook_ids(&base_src);
    assert_trial_matches_full(&base_src, &literal, &[ids["Init"]]);
}

/// An object with a `pub` tree, an interaction tree, an interaction table of a library tree
/// on its inherent impl, and trees that read a const item, a catalog const and an extern.
fn tables_source() -> String {
    r#"extern mod globals {
    #[id(256)]
    fn ping(#[temp(0)] a: i16);
}

const STEP: i16 = 2;

#[derive(Default)]
struct SynthTable {
    level: i16,
    mode: i16,
}

impl Object for SynthTable {
    const NAME: &str = "SynthTable";
    const GUID: u32 = 0x0011_3401;
}

#[interaction("Wave", action = 300)]
impl SynthTable {
    #[bcon(id = 4096, label = "Tuning")]
    mod Tuning {
        const gain: i16 = 5;
    }

    #[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]
    pub fn shared(&mut self) {
        let x: i16 = 1;
        self.level = x + STEP;
        return;
    }

    #[bhav(id = 4097)]
    #[interaction("Poke")]
    fn poke(&mut self, sim: &mut Sim) -> bool {
        self.mode = 1;
        true
    }

    #[bhav(id = 4098, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn tuned(&mut self) {
        self.level = Tuning::gain;
        globals::ping(3);
        return;
    }

    #[bhav(id = 4099, args = 0, locals = 0, format = 0x8002, revision = 0)]
    fn caller(&mut self) {
        self.shared();
        return;
    }
}
"#
    .to_owned()
}

#[test]
fn incremental_trials_take_pub_trees_interaction_trees_and_impl_attributes() {
    let base_src = tables_source();
    // The impl's attributes and the `pub` tree leave the file a base.
    let built =
        IncrementalV2Base::build_with_compile("test.antics", &base_src).expect("base compiles");
    let base = built.base.expect("incremental base built");
    assert!(matches!(
        base.try_compile(&base_src, true),
        IncrementalOutcome::SameAsBase
    ));

    // A body edit of the `pub` tree, and of the interaction tree, rebuilds that tree alone.
    let pub_body = base_src.replace("let x: i16 = 1;", "let x: i16 = 4;");
    assert_trial_matches_full(&base_src, &pub_body, &[4096]);
    let poke_body = base_src.replace("self.mode = 1;", "self.mode = 7;");
    assert_trial_matches_full(&base_src, &poke_body, &[4097]);
    // Both, with the `pub` tree's caller untouched.
    let both = pub_body.replace("self.mode = 1;", "self.mode = 7;");
    assert_trial_matches_full(&base_src, &both, &[4096, 4097]);

    // `pub` itself changes no byte, and a trial takes it.
    let private = base_src.replace("pub fn shared", "fn shared");
    assert!(matches!(
        base.try_compile(&private, true),
        IncrementalOutcome::SameAsBase
    ));
    assert_trial_agrees_with_full("pub dropped", &base_src, &private);
    assert_trial_agrees_with_full("pub added", &private, &base_src);

    let falls_back = |case: &str, edited: &str| {
        assert_ne!(edited, base_src, "{case}");
        for bytes_only in [false, true] {
            assert!(
                matches!(
                    base.try_compile(edited, bytes_only),
                    IncrementalOutcome::Fallback
                ),
                "{case}: expected Fallback"
            );
        }
        assert_trial_agrees_with_full(case, &base_src, edited);
    };
    // The impl's interaction table, a tree's interaction entry, a field: tables and layout
    // a trial does not rebuild.
    falls_back(
        "impl attribute",
        &base_src.replace(
            "#[interaction(\"Wave\", action = 300)]",
            "#[interaction(\"Wave\", action = 301)]",
        ),
    );
    falls_back(
        "impl attribute dropped",
        &base_src.replace("#[interaction(\"Wave\", action = 300)]\n", ""),
    );
    falls_back(
        "tree interaction entry",
        &base_src.replace("#[interaction(\"Poke\")]", "#[interaction(\"Prod\")]"),
    );
    falls_back(
        "field",
        &base_src.replace("    mode: i16,\n", "    mode: i16,\n    extra: i16,\n"),
    );

    // Edits other trees read: whatever the trial does, it agrees with the full build.
    for (case, edited) in [
        ("const item", base_src.replace("const STEP: i16 = 2;", "const STEP: i16 = 3;")),
        ("catalog const", base_src.replace("const gain: i16 = 5;", "const gain: i16 = 6;")),
        (
            "keep_layout on the pub tree",
            base_src.replace(
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0)]",
                "#[bhav(id = 4096, args = 0, locals = 1, format = 0x8002, revision = 0, keep_layout)]",
            ),
        ),
        (
            "pub tree signature",
            base_src.replace("pub fn shared(&mut self)", "pub fn shared(&self)"),
        ),
        (
            "pub tree refuses",
            base_src.replace("self.level = x + STEP;", "self.level = nowhere;"),
        ),
        (
            "interaction tree refuses",
            base_src.replace("self.mode = 1;", "self.mode = ;"),
        ),
    ] {
        assert_ne!(edited, base_src, "{case}");
        assert_trial_agrees_with_full(case, &base_src, &edited);
    }

    // An extern's edits, with no const item in the preamble to make the trial fall back:
    // the trial rebuilds the extern's callers.
    let no_const = base_src
        .replace("const STEP: i16 = 2;\n\n", "")
        .replace("x + STEP", "x");
    for (case, edited) in [
        ("extern id", no_const.replace("#[id(256)]", "#[id(257)]")),
        (
            "extern temp",
            no_const.replace("fn ping(#[temp(0)] a: i16);", "fn ping(#[temp(1)] a: i16);"),
        ),
    ] {
        assert_ne!(edited, no_const, "{case}");
        let built =
            IncrementalV2Base::build_with_compile("test.antics", &no_const).expect("compiles");
        assert!(
            !matches!(
                built.base.expect("base").try_compile(&edited, true),
                IncrementalOutcome::Fallback
            ),
            "{case}: taken incrementally"
        );
        assert_trial_agrees_with_full(case, &no_const, &edited);
    }
}

/// An object with one lifecycle hook (`hook`, inside `impl Object for`), the trees
/// `members` of its inherent impl, and `impl_attr` on that impl.
fn review_source(hook: &str, members: &str, impl_attr: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthReview {{\n    level: i16,\n}}\n\nimpl Object for SynthReview {{\n    const NAME: &str = \"SynthReview\";\n    const GUID: u32 = 0x0011_3501;\n{hook}\n}}\n\n{impl_attr}\nimpl SynthReview {{\n{members}\n}}\n"
    )
}

/// Every trial of `edited` agrees with its full build, and where the full build takes it, the
/// trial does not refuse it.
fn assert_trial_never_misjudges(case: &str, base_src: &str, edited: &str) {
    assert_ne!(edited, base_src, "{case}");
    let built = IncrementalV2Base::build_with_compile("test.antics", base_src)
        .unwrap_or_else(|e| panic!("{case}: base compiles: {e:?}"));
    assert!(built.base.is_some(), "{case}: incremental base built");
    assert_trial_agrees_with_full(case, base_src, edited);
}

#[test]
fn incremental_trials_repeat_the_object_level_checks_their_edits_reach() {
    // A tree that takes `self` may not be named like a built-in `self.f()` method: a trial
    // that gives one a receiver goes to the full build, which refuses it.
    for (case, attrs, vis, impl_attr) in [
        ("private", "", "", ""),
        ("pub", "", "pub ", ""),
        ("interaction", "#[interaction(\"Run\")]", "", ""),
        (
            "impl attribute",
            "",
            "",
            "#[interaction(\"Lib\", action = 300)]",
        ),
    ] {
        let base_src = review_source(
            "",
            &format!(
                "    #[bhav(id = 4100)]\n    {attrs}\n    {vis}fn refresh(me: &mut Actor) -> bool {{\n        true\n    }}"
            ),
            impl_attr,
        );
        let edited = base_src.replace("refresh(me: &mut Actor)", "refresh(&self)");
        assert!(compile_v2_object_source("test.antics", &edited, None).is_err());
        assert_trial_never_misjudges(case, &base_src, &edited);
    }

    // A raw call of a sibling by its label, with the sibling's label changed: the caller is
    // assembled against the base's labels, so the sibling's label change decides.
    for (case, attrs, vis, impl_attr) in [
        ("private", "", "", ""),
        ("pub", "", "pub ", ""),
        ("interaction", "#[interaction(\"Run\")]", "", ""),
        (
            "impl attribute",
            "",
            "",
            "#[interaction(\"Lib\", action = 300)]",
        ),
    ] {
        let base_src = review_source(
            "",
            &format!(
                "    #[bhav(id = 4100)]\n    fn caller(&mut self) {{\n        raw {{\n            call \"OldLabel\"(temps);\n        }}\n    }}\n\n    #[bhav(id = 4101, label = \"OldLabel\")]\n    {attrs}\n    {vis}fn serve(&mut self) {{\n        self.level = 1;\n    }}"
            ),
            impl_attr,
        );
        let edited = base_src.replace("OldLabel", "NewLabel");
        compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert_trial_never_misjudges(case, &base_src, &edited);
    }
    let hook_call = review_source(
        "    fn init(&mut self) {\n        raw {\n            call \"OldLabel\"(temps);\n        }\n    }",
        "    #[bhav(id = 4101, label = \"OldLabel\")]\n    fn target(&mut self) {\n        self.level = 1;\n    }",
        "",
    );
    assert_trial_never_misjudges(
        "hook raw call",
        &hook_call,
        &hook_call.replace("OldLabel", "NewLabel"),
    );

    // A raw block naming a dialog string that a later unit's edit interns: the earlier unit
    // is assembled against the base's strings, so the later unit's new string decides.
    let speaks = |s: &str| {
        s.replace(
            "self.level = 1;",
            "raw {\n            dialog(message: str.__dlg_str_0);\n        }",
        )
        .replace("self.level = 2;", "Dialog::new().message(\"New\").show();")
    };
    for (case, base_src) in [
        (
            "two trees",
            review_source(
                "",
                "    #[bhav(id = 4100)]\n    fn early(&mut self) {\n        self.level = 1;\n    }\n\n    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
        (
            "interaction tree",
            review_source(
                "",
                "    #[bhav(id = 4100)]\n    #[interaction(\"Speak\")]\n    fn early(&mut self) {\n        self.level = 1;\n    }\n\n    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
        (
            "two hooks",
            review_source(
                "    fn init(&mut self) {\n        self.level = 1;\n    }\n\n    fn cleanup(&mut self) {\n        self.level = 2;\n    }",
                "",
                "",
            ),
        ),
        (
            "hook and tree",
            review_source(
                "    fn init(&mut self) {\n        self.level = 1;\n    }",
                "    #[bhav(id = 4101)]\n    fn speak(&mut self) {\n        self.level = 2;\n    }",
                "",
            ),
        ),
    ] {
        let edited = speaks(&base_src);
        compile_v2_object_source("test.antics", &edited, None).expect("full compiles");
        assert_trial_never_misjudges(case, &base_src, &edited);
    }
}
