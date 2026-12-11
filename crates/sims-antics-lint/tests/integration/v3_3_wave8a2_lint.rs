//! `.antics` v3.3 Wave 8A-2 under the linter: a `Dialog`'s raw `.flags(N)` written with the
//! builder's field methods (`untyped_engine_constant`), spawn guards folded without the
//! `: Object` annotation (and, for the strict lift, alone), and a tree that spawns through
//! `spawn()` keeping its entry object. All sources are synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, fix_rule, lint, none, of, one};
use sims_antics_lint::{
    CURSOR_HANDLE, UNTYPED_ENGINE_CONSTANT, lint_v2_cursor_handles, lint_v2_spawn_handles,
};

/// An object with a `level` field and a tree `t` (4200) running `body` with `params`.
fn obj(params: &str, body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Ledger {{
    level: i16,
}}

impl Object for Ledger {{
    const NAME: &str = "Ledger";
    const GUID: u32 = 0x7F40_0A21;
}}

impl Ledger {{
    #[bhav(id = 4200)]
    fn t(&mut self{params}) -> bool {{
{body}
    }}
}}
"#
    )
}

/// `src` with its `untyped_engine_constant` fixes applied, checked to build the same bytes.
#[track_caller]
fn named(src: &str) -> String {
    let (_, out) = fix_rule(src, UNTYPED_ENGINE_CONSTANT);
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    out
}

#[test]
fn a_dialogs_flags_are_written_as_its_fields() {
    for (raw, typed) in [
        ("flags(6)", "icon_mode(3)"),
        ("flags(2)", "icon_mode(1)"),
        ("flags(8)", "icon_mode(4)"),
        ("flags(1)", "inform()"),
        ("flags(135)", "inform().icon_mode(3).non_modal()"),
        ("flags(72)", "icon_mode(4).temp(4)"),
        ("flags(64)", "temp(4)"),
        ("flags(128)", "non_modal()"),
    ] {
        let src = obj(
            "",
            &format!("        Dialog::ok(\"T\", \"M\").{raw}.show();\n        true"),
        );
        let d = one(&src, UNTYPED_ENGINE_CONSTANT);
        assert!(d.message.contains(typed), "{d:#?}");
        let out = named(&src);
        assert!(
            out.contains(&format!("Dialog::ok(\"T\", \"M\").{typed}.show();")),
            "{out}"
        );
    }
    // The same on a chain that sets other things, before and after the flags.
    let src = obj(
        "",
        "        if Dialog::yes_no(\"T\", \"M\").button1(10).flags(6).button2(13).show() {\n            self.level = 1;\n        }\n        true",
    );
    let out = named(&src);
    assert!(
        out.contains("Dialog::yes_no(\"T\", \"M\").button1(10).icon_mode(3).button2(13).show()"),
        "{out}"
    );
}

#[test]
fn a_dialogs_flags_beside_a_field_method_or_zero_stay() {
    // `.flags(N)` ORs into the fields the field methods set: written beside one of them, or
    // twice, the merge is the reader's to make.
    for chain in [
        "flags(6).inform()",
        "inform().flags(6)",
        "icon_mode(1).flags(8)",
        "flags(8).temp(2)",
        "flags(2).flags(8)",
        "flags(0)",
    ] {
        let src = obj(
            "",
            &format!("        Dialog::ok(\"T\", \"M\").{chain}.show();\n        true"),
        );
        compile_bytes(&src);
        assert!(
            !of(&src, UNTYPED_ENGINE_CONSTANT)
                .iter()
                .any(|d| d.message.contains("dialog")),
            "{chain}"
        );
    }
    // Parenthesized, a later field method still ORs into the same flags.
    let src = obj(
        "",
        "        (Dialog::ok(\"T\", \"M\").flags(8)).icon_mode(3).show();\n        true",
    );
    compile_bytes(&src);
    assert!(
        !of(&src, UNTYPED_ENGINE_CONSTANT)
            .iter()
            .any(|d| d.message.contains("dialog")),
        "{src}"
    );
    // Another builder's `.flags(N)` is not a dialog's.
    let src = obj(
        ", lot: &mut Lot",
        "        CreateObject::new(0x7F40_0A22).flags(2).spawn_into_stack();\n        true",
    );
    assert!(
        !of(&src, UNTYPED_ENGINE_CONSTANT)
            .iter()
            .any(|d| d.message.contains("dialog")),
        "{src}"
    );
}

/// A spawn guard and a search guard, each read through the cursor after it.
const GUARDS: &str = "        if !CreateObject::new(0x7F40_0A22).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        if !find_best_object(prep) {\n            return false;\n        }\n        stack_obj.attr[2] = 3;\n        true";

#[test]
fn a_spawn_guard_folds_into_an_unannotated_handle() {
    let src = obj(", lot: &mut Lot", GUARDS);
    let ds: Vec<_> = lint_v2_cursor_handles(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == CURSOR_HANDLE)
        .collect();
    let edits: Vec<String> = ds
        .iter()
        .filter_map(|d| d.fix.as_ref())
        .flat_map(|f| f.edits.iter().map(|e| e.replacement.clone()))
        .collect();
    // The spawn's handle is its `Option<Object>`'s: no annotation. A search's keeps it.
    assert!(
        edits.iter().any(|e| e.contains("let Some(obj) = ")),
        "{edits:#?}"
    );
    assert!(
        !edits
            .iter()
            .any(|e| e.contains("let Some(obj: Object) = CreateObject")),
        "{edits:#?}"
    );
}

#[test]
fn the_strict_lift_folds_spawn_guards_alone() {
    let src = obj(", lot: &mut Lot", GUARDS);
    let ds: Vec<_> = lint_v2_spawn_handles(&src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == CURSOR_HANDLE)
        .collect();
    assert_eq!(ds.len(), 1, "{ds:#?}");
    let edits: Vec<&str> = ds[0]
        .fix
        .as_ref()
        .expect("a fix")
        .edits
        .iter()
        .map(|e| e.replacement.as_str())
        .collect();
    assert!(
        edits.iter().any(|e| e.contains("let Some(obj) = ")),
        "{edits:#?}"
    );
    // Only the spawn guard's fold: no other rule's diagnostics, though the source has some.
    let src = obj(
        ", lot: &mut Lot",
        &format!(
            "        if !(self.level > 0) {{\n            self.level = 1;\n        }}\n{GUARDS}"
        ),
    );
    assert!(lint(&src).iter().any(|d| d.rule != CURSOR_HANDLE), "{src}");
    let ds = lint_v2_spawn_handles(&src, SOURCE_NAME).expect("lints");
    assert!(
        !ds.is_empty() && ds.iter().all(|d| d.rule == CURSOR_HANDLE),
        "{ds:#?}"
    );
    // A search guard alone: nothing.
    let src = obj(
        ", lot: &mut Lot",
        "        if !find_best_object(prep) {\n            return false;\n        }\n        stack_obj.attr[2] = 3;\n        true",
    );
    assert!(
        lint_v2_spawn_handles(&src, SOURCE_NAME)
            .expect("lints")
            .iter()
            .all(|d| d.rule != CURSOR_HANDLE),
        "{src}"
    );
}

#[test]
fn a_tree_spawning_through_spawn_keeps_its_entry_object() {
    // A Sim tree that moves the cursor on purpose (here by a spawn) keeps `self` in a saved
    // entry object, so `self` after the swap is not the clobbered cursor.
    for spawn in [
        "CreateObject::new(0x7F40_0A22).spawn_into_stack()",
        "CreateObject::new(0x7F40_0A22).spawn().is_some()",
    ] {
        let src = obj(
            ", sim: &mut Sim, lot: &mut Lot",
            &format!(
                "        unsafe {{\n            stack_obj = sim;\n        }}\n        if {spawn} {{\n            self.level = 1;\n        }}\n        true"
            ),
        );
        compile_bytes(&src);
        none(&src, "stack_obj_clobber_after_self");
    }
    // A spawn bound to its id leaves the cursor where it was: `self` reads the other object.
    let src = obj(
        ", sim: &mut Sim, lot: &mut Lot",
        "        unsafe {\n            stack_obj = sim;\n        }\n        let Some(_id: ObjectId) = CreateObject::new(0x7F40_0A22).spawn() else {\n            return false;\n        };\n        self.level = 1;\n        true",
    );
    compile_bytes(&src);
    one(&src, "stack_obj_clobber_after_self");
    // Without the spawn, `self` after the swap reads the other object.
    let src = obj(
        ", sim: &mut Sim",
        "        unsafe {\n            stack_obj = sim;\n        }\n        if self.level > 0 {\n            self.level = 1;\n        }\n        true",
    );
    compile_bytes(&src);
    one(&src, "stack_obj_clobber_after_self");
}

#[test]
fn the_strict_lift_leaves_a_labelled_exit_or_a_padded_read() {
    let folds = |body: &str| -> usize {
        let src = obj(", lot: &mut Lot", body);
        compile_bytes(&src);
        lint_v2_spawn_handles(&src, SOURCE_NAME)
            .expect("lints")
            .len()
    };
    // The same guard leaving the tree folds; leaving a labelled block, the block passes
    // write it `if S { .. }`.
    assert_eq!(
        folds(
            "        if self.level > 0 {\n            if !CreateObject::new(0x7F40_0A22).spawn_into_stack() {\n                return false;\n            }\n            stack_obj.attr[1] = 2;\n        }\n        true"
        ),
        1
    );
    assert_eq!(
        folds(
            "        'b: {\n            if self.level > 0 {\n                if !CreateObject::new(0x7F40_0A22).spawn_into_stack() {\n                    break 'b;\n                }\n                stack_obj.attr[1] = 2;\n            }\n        }\n        true"
        ),
        0
    );
    // A read under `#[pad4]` stays the register's statement.
    assert_eq!(
        folds(
            "        if CreateObject::new(0x7F40_0A22).spawn_into_stack() {\n            unsafe {\n                #[pad4(0xff)] stack_obj.flags.set_bit(ObjectFlags::InUse);\n            }\n            self.level = 1;\n        }\n        true"
        ),
        0
    );
}
