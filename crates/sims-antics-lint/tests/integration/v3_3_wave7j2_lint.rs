//! `.antics` v3.3 Wave 7J-2 lint tests: `temp_binding` naming a register whose test-storing
//! `if` opens a branch on a test of it (the lift then joins the tests), declared before an
//! `if` without `else` that holds just that `if`, named again in a sibling branch, and named
//! at a later store when no earlier store of it was named.
//!
//! Every object, identifier and GUID (`0x7E3D_xxxx`) here is synthetic.

use crate::v2_helpers::{SOURCE_NAME, compile_bytes, fix_rule};
use sims_antics_lint::{
    COLLAPSIBLE_IF, TEMP_BINDING, apply_fix_plan, lint_v2_temp_bindings,
    select_non_overlapping_fixes,
};

/// An object with `mood`, `level` and `pace` words, whose tree `act` (4400, `-> bool`)
/// holds `body`, with a helper tree `ready` (4401).
fn act(body: &str) -> String {
    format!(
        "use std::rel::{{try_daily, try_lifetime}};\n\nstruct SynthLoom {{\n    mood: i16,\n    level: i16,\n    pace: i16,\n}}\n\nimpl Default for SynthLoom {{\n    fn default() -> Self {{\n        Self {{\n            mood: 0,\n            level: 0,\n            pace: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLoom {{\n    const NAME: &str = \"Synth Loom\";\n    const GUID: u32 = 0x7E3D_0074;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLoom {{\n    #[bhav(id = 4400)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4401)]\n    fn ready(&mut self) -> bool {{\n        self.level > 2\n    }}\n}}\n"
    )
}

/// The `temp_binding` fixes the lift's mode proposes for `src`.
fn proposals(src: &str) -> Vec<sims_antics_lint::LintFix> {
    lint_v2_temp_bindings(src, SOURCE_NAME)
        .expect("lints")
        .into_iter()
        .filter(|d| d.rule == TEMP_BINDING)
        .filter_map(|d| d.fix)
        .collect()
}

/// `src` with one pass of its `temp_binding` fixes applied (at least one), checked to build
/// the same bytes.
fn bound(src: &str) -> String {
    let fixes = proposals(src);
    assert!(!fixes.is_empty(), "{src}");
    let picked = select_non_overlapping_fixes(&fixes.iter().collect::<Vec<_>>());
    let out = apply_fix_plan(src, &picked).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    out
}

#[test]
fn a_branch_opening_on_a_test_of_the_register_is_named_and_joins() {
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                if temp[0] > 80 {\n                    self.level = 1;\n                }\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(
        out.contains("        #[temp(0)]\n        let value: i16;\n        unsafe {\n            if try_daily(&mut value) {\n                if value > 80 {\n"),
        "{out}"
    );
    // The lift's later join reads the store on the right of `&&`.
    let (_, joined) = fix_rule(&out, COLLAPSIBLE_IF);
    assert!(
        joined.contains("if try_daily(&mut value) && value > 80 {"),
        "{joined}"
    );
    assert_eq!(compile_bytes(&joined), compile_bytes(&src), "{joined}");
    // The `else` branch of a negated test likewise.
    let src = act(
        "        unsafe {\n            if !try_daily(&mut temp[0]) {\n                self.mood = 2;\n            } else {\n                if temp[0] > 80 {\n                    self.level = 1;\n                }\n                self.mood = 2;\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(out.contains("if !try_daily(&mut value) {"), "{out}");
    assert!(out.contains("if value > 80 {"), "{out}");
}

#[test]
fn the_binding_goes_before_an_if_holding_just_the_test() {
    let src = act(
        "        unsafe {\n            if self.mood != 0 {\n                if try_daily(&mut temp[0]) {\n                    if temp[0] > 80 {\n                        return false;\n                    }\n                }\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(
        out.contains("        #[temp(0)]\n        let value: i16;\n        unsafe {\n            if self.mood != 0 {\n                if try_daily(&mut value) {\n"),
        "{out}"
    );
    // Nothing stands between the tests, so all three join.
    let (_, joined) = fix_rule(&out, COLLAPSIBLE_IF);
    let (_, joined) = fix_rule(&joined, COLLAPSIBLE_IF);
    assert!(
        joined.contains("if self.mood != 0 && try_daily(&mut value) && value > 80 {"),
        "{joined}"
    );
    assert_eq!(compile_bytes(&joined), compile_bytes(&src), "{joined}");
    // An outer `if` with an `else` keeps the declaration inside: no join is coming.
    let src = act(
        "        unsafe {\n            if self.mood != 0 {\n                if try_daily(&mut temp[0]) {\n                    if temp[0] > 80 {\n                        return false;\n                    }\n                }\n            } else {\n                self.pace = 1;\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(
        out.contains("            if self.mood != 0 {\n                #[temp(0)]\n                let value: i16;\n                if try_daily(&mut value) {\n"),
        "{out}"
    );
}

#[test]
fn a_name_bound_in_a_sibling_branch_is_free() {
    // The `then` branch already names `temp[0]` `value`; the `else` branch may too.
    let src = act(
        "        if self.mood == 1 {\n            #[temp(0)]\n            let value: i16;\n            if try_daily(&mut value) {\n                self.level = value;\n            }\n        } else {\n            unsafe {\n                if try_lifetime(&mut temp[0]) {\n                    self.pace = temp[0];\n                }\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(
        out.contains("        } else {\n            #[temp(0)]\n            let value: i16;\n            unsafe {\n                if try_lifetime(&mut value) {\n                    self.pace = value;\n"),
        "{out}"
    );
    // So may a statement after an earlier one's block whose own `let value` ends with it.
    let src = act(
        "        if self.mood == 1 {\n            let value = self.pace;\n            self.level = value;\n        }\n        unsafe {\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(out.contains("if try_lifetime(&mut value) {"), "{out}");
    // A `value` whose scope holds the statement keeps the register unnamed: the new `let`
    // would shadow it.
    for src in [
        // Bound in an enclosing list before it.
        "        let value = self.pace;\n        if self.mood == 1 {\n            unsafe {\n                if try_lifetime(&mut temp[0]) {\n                    self.pace = temp[0];\n                }\n            }\n        }\n        self.level = value;\n        true\n",
        // Bound earlier in its own list.
        "        let value = self.pace;\n        self.level = value;\n        unsafe {\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
        // Bound by the `if let` around it.
        "        if let Some(value) = self.pick() {\n            self.level = value;\n            unsafe {\n                if try_lifetime(&mut temp[0]) {\n                    self.pace = temp[0];\n                }\n            }\n        }\n        true\n",
    ] {
        let src = with_pick(&act(src));
        compile_bytes(&src);
        assert!(proposals(&src).is_empty(), "{src}");
        // The name is all that stops it.
        let other = src.replace("value", "level_now");
        assert!(!proposals(&other).is_empty(), "{other}");
    }
}

#[test]
fn a_store_after_an_unnamed_one_is_named() {
    // The first store's reads come after a call that may have written the register, so it
    // is named over no range; the second is named alone.
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                self.mood = 1;\n            }\n            self.ready();\n            self.level = temp[0];\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert!(
        out.contains("            self.level = temp[0];\n            #[temp(0)]\n            let value: i16;\n            if try_lifetime(&mut value) {\n                self.pace = value;\n"),
        "{out}"
    );
    // A first store named over its own statement keeps the second unnamed: a second
    // `let value` in the list would shadow it.
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                self.mood = temp[0];\n            }\n            self.ready();\n            self.level = temp[0];\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert_eq!(out.matches("let value").count(), 1, "{out}");
    assert!(out.contains("if try_daily(&mut value) {"), "{out}");
    assert!(proposals(&out).is_empty(), "{out}");
}

#[test]
fn consecutive_test_stores_share_one_binding() {
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                self.mood = temp[0];\n            }\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert_eq!(out.matches("let mut value: i16;").count(), 1, "{out}");
    assert!(out.contains("if try_daily(&mut value) {"), "{out}");
    assert!(out.contains("if try_lifetime(&mut value) {"), "{out}");
}

#[test]
fn an_if_opening_on_a_temp_binding_joins_with_the_binding_before_it() {
    // A later pass dropped the outer `else` the binding was placed under; the join writes
    // the declaration before the joined `if`.
    let src = act(
        "        if self.mood != 0 {\n            #[temp(0)]\n            let value: i16;\n            if try_daily(&mut value) && value > 80 {\n                return false;\n            }\n        }\n        true\n",
    );
    let (_, joined) = fix_rule(&src, COLLAPSIBLE_IF);
    assert!(
        joined.contains("        #[temp(0)]\n        let value: i16;\n        if self.mood != 0 && try_daily(&mut value) && value > 80 {\n            return false;\n        }\n        true\n"),
        "{joined}"
    );
    assert_eq!(compile_bytes(&joined), compile_bytes(&src), "{joined}");
    // Not when the block spells the name elsewhere (the moved `let` would meet it), nor
    // across a comment.
    for src in [
        src.replace(
            "        true\n    }\n\n    #[bhav(id = 4401)]",
            "        let value = self.pace;\n        self.level = value;\n        true\n    }\n\n    #[bhav(id = 4401)]",
        ),
        src.replace("            let value: i16;\n", "            let value: i16;\n            // the daily roll\n"),
    ] {
        compile_bytes(&src);
        let (_, out) = fix_rule(&src, COLLAPSIBLE_IF);
        assert_eq!(out, src, "{out}");
    }
}

/// `src` with the tree `pick` (4402, `-> Option<i16>`) beside `act`.
fn with_pick(src: &str) -> String {
    src.replace(
        "    #[bhav(id = 4401)]",
        "    #[bhav(id = 4402)]\n    #[ret(temp = 1)]\n    fn pick(&mut self) -> Option<i16> {\n        None\n    }\n\n    #[bhav(id = 4401)]",
    )
}

#[test]
fn a_temp_binding_moves_before_the_join_only_where_nothing_meets_it() {
    let inner = "            #[temp(0)]\n            let value: i16;\n            if try_daily(&mut value) && value > 80 {\n                return false;\n            }\n";
    // A declaration its own level does not read keeps every case below building the same
    // bytes whichever way the name resolves: what stops the join is the move alone.
    let unread = "            #[temp(0)]\n            let value: i16;\n            if self.pace > 80 {\n                return false;\n            }\n";
    for src in [
        // A lint directive (or any comment) above the outer `if` would cover the moved
        // declaration instead.
        act(&format!(
            "        // antics-lint: allow(direct_temp_access)\n        if self.mood != 0 {{\n{unread}        }}\n        true\n"
        )),
        // The outer test binds the name: the moved declaration would be shadowed by it.
        with_pick(&act(&format!(
            "        if let Some(value) = self.pick() {{\n{unread}        }}\n        true\n"
        ))),
        // A binding of the name around the block: the moved declaration would shadow it
        // over more of its scope.
        act(&format!(
            "        let value = self.pace;\n        self.level = value;\n        if self.level > 0 {{\n            if self.mood != 0 {{\n{}            }}\n        }}\n        true\n",
            unread.replace("            ", "                ")
        )),
        // An unbraced `else` before it: a declaration cannot follow `else`.
        act(&format!(
            "        if self.level > 0 {{\n            self.pace = 1;\n        }} else\n        if self.mood != 0 {{\n{unread}        }}\n        true\n"
        )),
    ] {
        compile_bytes(&src);
        let (_, out) = fix_rule(&src, COLLAPSIBLE_IF);
        assert!(!out.contains("&& self.pace > 80"), "{out}");
        // Nor is it offered unbuilt, as the lift's behavioral mode takes candidates.
        let moved = sims_antics_lint::lint_v2_behavioral_idioms(&src, SOURCE_NAME)
            .expect("lints")
            .into_iter()
            .filter(|d| d.rule == COLLAPSIBLE_IF)
            .filter_map(|d| d.fix)
            .flat_map(|f| f.edits)
            .any(|e| e.replacement.contains("#[temp(0)]"));
        assert!(!moved, "{src}");
    }
    // With nothing in the way, the same shape joins.
    let src = act(&format!(
        "        if self.mood != 0 {{\n{unread}        }}\n        true\n"
    ));
    let (_, out) = fix_rule(&src, COLLAPSIBLE_IF);
    assert!(
        out.contains("if self.mood != 0 && self.pace > 80 {"),
        "{out}"
    );
    // A file with CRLF line endings keeps them in the moved lines.
    let src = act(&format!(
        "        if self.mood != 0 {{\n{inner}        }}\n        true\n"
    ))
    .replace('\n', "\r\n");
    let found = crate::v2_helpers::of(&src, COLLAPSIBLE_IF);
    let edits = &found
        .first()
        .and_then(|d| d.fix.as_ref())
        .expect("a fix")
        .edits;
    let head = &edits.first().expect("an edit").replacement;
    assert_eq!(
        head,
        "#[temp(0)]\r\n        let value: i16;\r\n        if self.mood != 0 && try_daily(&mut value) && value > 80 "
    );
}

#[test]
fn one_pass_declares_a_name_once_in_a_list() {
    // The store between the two `if`s is read after a call, so it is not named; the second
    // `if` still waits for the first's declaration.
    let src = act(
        "        unsafe {\n            if try_daily(&mut temp[0]) {\n                if temp[0] > 80 {\n                    self.level = 1;\n                }\n            }\n            temp[0] = 0;\n            self.ready();\n            self.level = temp[0];\n            if try_lifetime(&mut temp[0]) {\n                self.pace = temp[0];\n            }\n        }\n        true\n",
    );
    let out = bound(&src);
    assert_eq!(out.matches("value: i16;").count(), 1, "{out}");
}

#[test]
fn a_pass_through_word_name_ended_in_a_sibling_block_is_free() {
    let _lift = sims_antics::v2::lift_syntax_scope();
    let src = act(
        "        if self.level > 0 {\n            let word_0 = self.level;\n            self.level = word_0;\n        }\n        temp[0] = self.level;\n        temp[1] = 2;\n        if self.pair(temps) {\n            self.level = 1;\n        }\n        true\n",
    )
    .replace(
        "    #[bhav(id = 4401)]",
        "    #[bhav(id = 4403)]\n    fn pair(&mut self, a: i16, b: i16) -> bool {\n        self.level = a - b;\n        self.level > 0\n    }\n\n    #[bhav(id = 4401)]",
    );
    compile_bytes(&src);
    let fixes = proposals(&src);
    assert_eq!(fixes.len(), 1, "{src}");
}
