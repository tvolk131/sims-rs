//! Integration tests for `.antics` v3.1 Wave 3A: `Some(o: Object)` cursor-handle patterns.
//!
//! `let Some(o: Object) = P else { .. };` and `if let Some(o: Object) = P { .. }` bind `o` as
//! a cursor handle to the object `P` (`find_best_object(..)` or `CreateObject::..spawn()`)
//! leaves in the cursor. Each builds exactly the bytes of its condition-and-handle spelling,
//! and the behavioral lift writes them where it would otherwise test the builtin and then
//! name the cursor.
//!
//! Every object, identifier and GUID (`0x7E3A_xxxx`) here is synthetic.

use crate::common::assert_contains_all;
use crate::v2_helpers::{compile_bytes, compile_err, lift_source};
use sims_antics::v2::fmt::is_v2_formatted;
use sims_antics_lint::{LintInput, fix_v2_cursor_handles};

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "struct SynthKettle {{\n    heat: i16,\n}}\n\nimpl Default for SynthKettle {{\n    fn default() -> Self {{\n        Self {{\n            heat: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthKettle {{\n    const NAME: &str = \"Synth Kettle\";\n    const GUID: u32 = 0x7E3A_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthKettle {{\n{items}}}\n"
    )
}

/// `act` (tree 4300, `-> bool`, with a mutable lot) holding `body`.
fn act(body: &str) -> String {
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self, lot: &mut Lot) -> bool {{\n{body}    }}\n"
    ))
}

#[track_caller]
fn assert_same_bytes(option: &str, cursor: &str) {
    assert_eq!(
        compile_bytes(option),
        compile_bytes(cursor),
        "--- option ---\n{option}\n--- cursor ---\n{cursor}"
    );
}

#[test]
fn let_some_object_from_create_object_builds_the_guard_and_handle() {
    let option = act(
        "        let Some(o: Object) = CreateObject::new(0x7E3A_0002).at(off_lot).spawn() else {\n            return false;\n        };\n        o.attr[1] = 2;\n        o.hidden = 1;\n        true\n",
    );
    let cursor = act(
        "        if !CreateObject::new(0x7E3A_0002).at(off_lot).spawn_into_stack() {\n            return false;\n        }\n        let o: Object = stack_obj;\n        o.attr[1] = 2;\n        o.hidden = 1;\n        true\n",
    );
    let bare = act(
        "        if !CreateObject::new(0x7E3A_0002).at(off_lot).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        stack_obj.hidden = 1;\n        true\n",
    );
    assert_same_bytes(&option, &cursor);
    assert_same_bytes(&option, &bare);
}

#[test]
fn let_some_object_from_find_best_object_builds_the_guard_and_handle() {
    let option = act(
        "        let Some(o: Object) = find_best_object(prep) else {\n            return false;\n        };\n        o.attr[3] = 4;\n        true\n",
    );
    let cursor = act(
        "        if !find_best_object(prep) {\n            return false;\n        }\n        stack_obj.attr[3] = 4;\n        true\n",
    );
    assert_same_bytes(&option, &cursor);
}

#[test]
fn if_let_some_object_builds_the_condition_and_handle() {
    let option = act(
        "        if let Some(o: Object) = find_best_object(prep) {\n            o.attr[1] = 1;\n        } else {\n            self.heat = 2;\n        }\n        if let Some(p: Object) = CreateObject::new(0x7E3A_0003).spawn() {\n            p.attr[2] = 2;\n        }\n        true\n",
    );
    let cursor = act(
        "        if find_best_object(prep) {\n            stack_obj.attr[1] = 1;\n        } else {\n            self.heat = 2;\n        }\n        if CreateObject::new(0x7E3A_0003).spawn_into_stack() {\n            stack_obj.attr[2] = 2;\n        }\n        true\n",
    );
    assert_same_bytes(&option, &cursor);
}

#[test]
fn a_move_before_the_last_use_is_saved_and_restored() {
    // The handle owns the cursor like any other: a move between two uses is bracketed.
    let option = act(
        "        let Some(o: Object) = find_best_object(prep) else {\n            return false;\n        };\n        o.attr[1] = 1;\n        stack_obj = 7;\n        stack_obj.attr[2] = 2;\n        o.attr[3] = 3;\n        true\n",
    );
    let cursor = act(
        "        if !find_best_object(prep) {\n            return false;\n        }\n        stack_obj.attr[1] = 1;\n        let saved = stack_obj;\n        stack_obj = 7;\n        stack_obj.attr[2] = 2;\n        stack_obj = saved;\n        stack_obj.attr[3] = 3;\n        true\n",
    );
    assert_same_bytes(&option, &cursor);
}

#[test]
fn the_value_binding_still_restores_the_cursor() {
    // Without `: Object` the binding is a value (`ObjectId`) and the cursor is put back, as
    // before Wave 3A: the two spellings build different trees.
    let value = act(
        "        stack_obj = self.id;\n        let Some(o) = find_best_object(prep) else {\n            return false;\n        };\n        self.heat = o;\n        stack_obj.attr[1] = 1;\n        true\n",
    );
    let handle = act(
        "        stack_obj = self.id;\n        let Some(o: Object) = find_best_object(prep) else {\n            return false;\n        };\n        self.heat = o;\n        stack_obj.attr[1] = 1;\n        true\n",
    );
    assert_ne!(compile_bytes(&value), compile_bytes(&handle));
}

#[test]
fn an_object_pattern_needs_a_cursor_builtin() {
    let err = compile_err(&act(
        "        let Some(o: Object) = random(3) else {\n            return false;\n        };\n        o.attr[1] = 1;\n        true\n",
    ));
    assert_contains_all(&err, &["leave the object they find or make in the cursor"]);
}

#[test]
fn a_typed_search_is_not_a_handle() {
    let src = object(
        "    #[bhav(id = 4300)]\n    fn act(&mut self, lot: &mut Lot) -> bool {\n        let Some(o: Object) = find_best_object::<SynthKettle>(prep) else {\n            return false;\n        };\n        o.attr[1] = 1;\n        true\n    }\n",
    );
    let err = compile_err(&src);
    assert!(err.contains("checks its pick against T"), "{err}");
}

#[test]
fn the_else_block_must_diverge() {
    let err = compile_err(&act(
        "        let Some(o: Object) = find_best_object(prep) else {\n            self.heat = 1;\n        };\n        o.attr[1] = 1;\n        true\n",
    ));
    assert!(err.contains("else-block must diverge"), "{err}");
}

#[test]
fn the_handle_is_immutable() {
    let err = compile_err(&act(
        "        let Some(o: Object) = find_best_object(prep) else {\n            return false;\n        };\n        o = 3;\n        true\n",
    ));
    assert!(err.contains("is immutable"), "{err}");
}

#[test]
fn the_behavioral_lift_writes_option_handles() {
    let src = act(
        "        if !CreateObject::new(0x7E3A_0002).at(off_lot).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        stack_obj.hidden = 1;\n        if find_best_object(prep) {\n            stack_obj.attr[2] = 3;\n            stack_obj.attr[3] = 4;\n        }\n        true\n",
    );
    let lifted = lift_source(&src, true);
    assert!(
        lifted.contains("let Some(obj: Object) = CreateObject::new(")
            && lifted.contains(".spawn() else {"),
        "{lifted}"
    );
    assert_contains_all(
        &lifted,
        &["if let Some(obj: Object) = find_best_object(prep) {"],
    );
    assert!(!lifted.contains("stack_obj"), "{lifted}");
}

/// `lint --fix`'s cursor-handle fix of `src`, checked to build the same bytes and to be
/// formatted.
fn fixed(src: &str) -> String {
    let input = LintInput {
        name: "synth.antics".to_owned(),
        source: src.to_owned(),
        path: None,
        pack_dir: None,
    };
    let (outcomes, _) = fix_v2_cursor_handles(std::slice::from_ref(&input)).expect("fixes");
    let fixed = outcomes[0].fixed_source.clone();
    assert!(is_v2_formatted(&fixed).expect("parses"), "{fixed}");
    assert_same_bytes(&fixed, src);
    fixed
}

#[test]
fn lint_fix_folds_a_spawn_guard_into_let_some() {
    let fixed = fixed(&act(
        "        if !CreateObject::new(0x7E3A_0002).at(off_lot).spawn_into_stack() {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        stack_obj.hidden = 1;\n        true\n",
    ));
    assert!(
        fixed.contains(
            "        let Some(obj: Object) = CreateObject::new(0x7E3A_0002).at(off_lot).spawn() else {\n            return false;\n        };\n        obj.attr[1] = 2;\n        obj.hidden = 1;\n"
        ),
        "{fixed}"
    );
}

#[test]
fn lint_fix_leaves_guards_it_cannot_fold() {
    // An else-block that falls through, a guard with an `else` of its own, and a guard whose
    // object nothing reads keep their cursor spelling.
    for body in [
        "        if !find_best_object(prep) {\n            self.heat = 1;\n        }\n        stack_obj.attr[1] = 1;\n        true\n",
        "        if !find_best_object(prep) {\n            return false;\n        } else {\n            self.heat = 2;\n        }\n        stack_obj.attr[1] = 1;\n        true\n",
        "        if !find_best_object(prep) {\n            return false;\n        }\n        true\n",
    ] {
        let fixed = fixed(&act(body));
        assert!(!fixed.contains("Some("), "{fixed}");
    }
}

#[test]
fn a_shadowed_search_is_not_a_handle() {
    // A tree or helper named `find_best_object` takes the call, which leaves nothing in the
    // cursor: the pattern refuses it rather than name whatever the cursor held.
    let tree = object(
        "    #[bhav(id = 4301)]\n    fn find_best_object(&mut self, n: i16) -> bool {\n        return n == 1;\n    }\n\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        if let Some(o: Object) = find_best_object(1) {\n            o.attr[1] = 2;\n        }\n        true\n    }\n",
    );
    let helper = format!(
        "fn find_best_object() -> bool {{\n    true\n}}\n\n{}",
        act(
            "        if let Some(o: Object) = find_best_object() {\n            o.attr[1] = 2;\n        }\n        true\n"
        )
    );
    for src in [tree, helper] {
        let err = compile_err(&src);
        assert!(err.contains("not the builtin"), "{err}\n{src}");
    }
}

#[test]
fn lint_fix_names_a_parenthesized_guard_with_a_handle() {
    // The fold does not rewrite a chain inside parentheses; the stretch still gets a handle.
    let fixed = fixed(&act(
        "        if !(CreateObject::new(0x7E3A_0002).spawn_into_stack()) {\n            return false;\n        }\n        stack_obj.attr[1] = 2;\n        stack_obj.attr[2] = 3;\n        true\n",
    ));
    assert!(!fixed.contains("Some("), "{fixed}");
    assert!(fixed.contains("let obj: Object = stack_obj;"), "{fixed}");
}
