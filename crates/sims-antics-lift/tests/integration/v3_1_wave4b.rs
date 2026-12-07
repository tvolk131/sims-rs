//! Integration tests for `.antics` v3.1 Wave 4B: temp-bound variables.
//!
//! `#[temp(N)] let [mut] name [: i16] = init;` (or `#[temp(N)] let [mut] name: i16;`) names
//! the register `temp[N]` itself: the `let` is the store `temp[N] = init;`, and the name, to
//! its last mention, is `temp[N]`. The form builds exactly the bytes of its raw spelling, and
//! is refused where the register may no longer hold the value the name reads.
//!
//! Every object, identifier and GUID (`0x7E3B_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, compile_err, lift_source};

/// An object holding `items`.
fn object_with(items: &str) -> String {
    format!(
        "struct SynthLever {{\n    level: i16,\n}}\n\nimpl Default for SynthLever {{\n    fn default() -> Self {{\n        Self {{\n            level: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthLever {{\n    const NAME: &str = \"Synth Lever\";\n    const GUID: u32 = 0x7E3B_4B01;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLever {{\n{items}}}\n"
    )
}

/// The trees the calls reach: `tick()` (4502) and `turn(a, b)` (4503).
const CALLEES: &str = "    #[bhav(id = 4502)]\n    fn tick(&mut self) -> bool {\n        self.level += 1;\n        self.level > 3\n    }\n\n    #[bhav(id = 4503)]\n    fn turn(&mut self, a: i16, b: i16) {\n        self.level = a + b;\n    }\n\n";

/// `act` (tree 4500, `-> bool`) holding `body`, beside [`CALLEES`].
fn act(body: &str) -> String {
    object_with(&format!(
        "{CALLEES}    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n{body}    }}\n"
    ))
}

#[track_caller]
fn assert_same_bytes(sugar: &str, raw: &str) {
    assert_eq!(
        compile_bytes(sugar),
        compile_bytes(raw),
        "--- sugar ---\n{sugar}\n--- raw ---\n{raw}"
    );
}

#[test]
fn a_temp_binding_is_its_register() {
    for (sugar, raw) in [
        // A draw read by a `match`.
        (
            "        #[temp(0)]\n        let roll = random(4);\n        match roll {\n            0 => self.level = 1,\n            1 | 2 => self.level = 2,\n            _ => {}\n        }\n        true\n",
            "        temp[0] = random(4);\n        match temp[0] {\n            0 => self.level = 1,\n            1 | 2 => self.level = 2,\n            _ => {}\n        }\n        true\n",
        ),
        // Updated in place, then read by an `if`.
        (
            "        #[temp(1)]\n        let mut roll: i16 = random(10);\n        roll += 5;\n        if self.level < roll {\n            self.level = roll;\n        }\n        true\n",
            "        temp[1] = random(10);\n        temp[1] += 5;\n        if self.level < temp[1] {\n            self.level = temp[1];\n        }\n        true\n",
        ),
        // Declared, then set on each branch.
        (
            "        #[temp(2)]\n        let mut pick: i16;\n        if self.level == 0 {\n            pick = 3;\n        } else {\n            random(&mut pick, 6);\n        }\n        self.level = pick;\n        true\n",
            "        if self.level == 0 {\n            temp[2] = 3;\n        } else {\n            random(&mut temp[2], 6);\n        }\n        self.level = temp[2];\n        true\n",
        ),
        // Stored again after a call.
        (
            "        #[temp(0)]\n        let mut roll = random(3);\n        self.level = roll;\n        self.tick();\n        roll = 4;\n        self.level += roll;\n        true\n",
            "        temp[0] = random(3);\n        self.level = temp[0];\n        self.tick();\n        temp[0] = 4;\n        self.level += temp[0];\n        true\n",
        ),
        // In a loop, stored each pass before it is read.
        (
            "        loop {\n            #[temp(0)]\n            let roll = random(5);\n            if roll == 0 {\n                break;\n            }\n            self.tick();\n        }\n        true\n",
            "        loop {\n            temp[0] = random(5);\n            if temp[0] == 0 {\n                break;\n            }\n            self.tick();\n        }\n        true\n",
        ),
        // The register after the last mention is the register again.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        self.level = roll;\n        self.tick();\n        temp[0] = 7;\n        self.level += temp[0];\n        true\n",
            "        temp[0] = random(2);\n        self.level = temp[0];\n        self.tick();\n        temp[0] = 7;\n        self.level += temp[0];\n        true\n",
        ),
        // Read by a call's own argument, and before the call of a `&&`.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        self.level = if roll == 0 { 16 } else { 20 };\n        if roll == 1 && self.tick() {\n            self.level = 1;\n        }\n        true\n",
            "        temp[0] = random(2);\n        self.level = if temp[0] == 0 { 16 } else { 20 };\n        if temp[0] == 1 && self.tick() {\n            self.level = 1;\n        }\n        true\n",
        ),
        // A later `let` of the name shadows it, and its initializer reads this one.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        #[temp(0)]\n        let roll = roll + 1;\n        self.level = roll;\n        true\n",
            "        temp[0] = random(2);\n        temp[0] = temp[0] + 1;\n        self.level = temp[0];\n        true\n",
        ),
    ] {
        assert_same_bytes(&act(sugar), &act(raw));
    }
}

#[test]
fn a_temp_binding_is_refused_where_the_register_may_have_changed() {
    for (body, want) in [
        // Read after a call.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        self.tick();\n        self.level = roll;\n        true\n",
            "may no longer hold it",
        ),
        // Read after a call on one branch only.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        if self.level == 1 {\n            self.tick();\n        }\n        self.level = roll;\n        true\n",
            "may no longer hold it",
        ),
        // Read in a loop whose earlier pass made a call.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        while self.level < 3 {\n            self.level += roll;\n            self.tick();\n        }\n        true\n",
            "may no longer hold it",
        ),
        // Read in the statement making the call.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        if self.tick() && roll == 1 {\n            self.level = 1;\n        }\n        true\n",
            "is read after a call of the same statement",
        ),
        // Read as an operand beside a call, which runs first.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        self.level = roll + self.level * i16::from(self.tick());\n        true\n",
            "is read after a call of the same statement",
        ),
        // Declared, never stored.
        (
            "        #[temp(0)]\n        let roll: i16;\n        self.level = roll;\n        true\n",
            "may no longer hold it",
        ),
        // The register spelled out in the range.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        temp[0] = 3;\n        self.level = roll;\n        true\n",
            "'temp[0]' is 'roll' here",
        ),
        // The register bound to another name in the range.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        if self.level == 0 {\n            #[temp(0)]\n            let other = 1;\n            self.level = other;\n        }\n        self.level = roll;\n        true\n",
            "temp[0] is bound again",
        ),
        // A raw block in the range.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        raw {\n            my.attr[0] := 9;\n        }\n        self.level = roll;\n        true\n",
            "may no longer hold it",
        ),
        // Not an i16.
        (
            "        #[temp(0)]\n        let flag: bool = true;\n        true\n",
            "is an i16",
        ),
        // A register word as its name.
        (
            "        #[temp(0)]\n        let temp = 1;\n        true\n",
            "cannot be named 'temp'",
        ),
        // Past the eight temps.
        (
            "        #[temp(8)]\n        let roll = 1;\n        self.level = roll;\n        true\n",
            "is out of range",
        ),
        // Bound again in the range.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        if self.level == 0 {\n            let roll = 4;\n            self.level = roll;\n        }\n        self.level = roll;\n        true\n",
            "is bound again while",
        ),
        // Read in a closure.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        if lot.objects().any(|o| o.attr[0] == roll) {\n            self.level = 1;\n        }\n        true\n",
            "a closure or diverging branch cannot name",
        ),
        // Not a single binding.
        (
            "        #[temp(0)]\n        let _ = random(2);\n        true\n",
            "has nothing to name",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}:\n{body}\n{err}");
    }
}

#[test]
fn a_temp_binding_reads_the_draw_and_its_own_store() {
    // `random(&mut name, n)` and a call's `&mut name` destination store the name.
    assert_same_bytes(
        &act(
            "        #[temp(3)]\n        let mut roll: i16;\n        random(&mut roll, 9);\n        self.tick();\n        roll = 2;\n        self.level = roll;\n        true\n",
        ),
        &act(
            "        random(&mut temp[3], 9);\n        self.tick();\n        temp[3] = 2;\n        self.level = temp[3];\n        true\n",
        ),
    );
}

#[test]
fn the_lift_names_a_draw_read_by_a_branch() {
    let src = act(
        "        temp[0] = random(4);\n        if temp[0] == 0 {\n            self.level = 1;\n        }\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains("#[temp(0)]\n        let roll = random(4);")
                && lifted.contains("if !(roll == 0) {")
                && !lifted.contains("temp[0]"),
            "behavioral {behavioral}:\n{lifted}"
        );
        assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    }
}

// ---- the `temp_binding` rule ----

/// The sources `rule`'s proposals on `src` write, one per proposal.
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
fn temp_binding_names_each_store_read_later() {
    for (raw, want) in [
        (
            "        temp[0] = random(4);\n        if !(temp[0] == 0) {\n            return false;\n        }\n        true\n",
            "        #[temp(0)]\n        let roll = random(4);\n        if !(roll == 0) {\n            return false;\n        }\n        true\n",
        ),
        // Updated in place, then read: `mut`.
        (
            "        temp[1] = self.level;\n        temp[1] += 5;\n        self.level = temp[1];\n        true\n",
            "        #[temp(1)]\n        let mut value_1 = self.level;\n        value_1 += 5;\n        self.level = value_1;\n        true\n",
        ),
        // A store whose value only leaves through the register is not named: the name
        // would never be read.
        (
            "        temp[0] = self.level;\n        if self.level == 1 {\n            temp[0] = 4;\n        }\n        true\n",
            "        temp[0] = self.level;\n        if self.level == 1 {\n            temp[0] = 4;\n        }\n        true\n",
        ),
    ] {
        let src = act(raw);
        let diags = sims_antics_lint::lint_v2_temp_bindings(&src, "synth.antics").expect("lints");
        let got = proposals(&src, &diags, sims_antics_lint::TEMP_BINDING);
        let want: Vec<String> = if raw == want {
            Vec::new()
        } else {
            vec![act(want)]
        };
        assert_eq!(got, want, "{diags:?}");
    }
}

// ---- staged words named by their bindings ----

#[test]
fn a_temps_word_bound_at_its_place_stores_nothing() {
    for (sugar, raw) in [
        // Each word stored on each branch, in any order.
        (
            "        #[temp(0)]\n        let word_0: i16;\n        #[temp(1)]\n        let word_1: i16;\n        if self.level == 0 {\n            word_0 = 3;\n            word_1 = 4;\n        } else {\n            word_1 = 6;\n            word_0 = 5;\n        }\n        self.turn(temps(word_0, word_1));\n        true\n",
            "        if self.level == 0 {\n            temp[0] = 3;\n            temp[1] = 4;\n        } else {\n            temp[1] = 6;\n            temp[0] = 5;\n        }\n        self.turn(temps);\n        true\n",
        ),
        // A bound word beside a staged one: only the staged one is stored at the call.
        (
            "        #[temp(1)]\n        let word_1: i16;\n        if self.level == 0 {\n            word_1 = 3;\n        } else {\n            word_1 = 4;\n        }\n        self.turn(temps(7, word_1));\n        true\n",
            "        if self.level == 0 {\n            temp[1] = 3;\n        } else {\n            temp[1] = 4;\n        }\n        temp[0] = 7;\n        self.turn(temps);\n        true\n",
        ),
        // Stored out of order.
        (
            "        #[temp(1)]\n        let word_1 = 2;\n        #[temp(0)]\n        let word_0 = 1;\n        self.turn(temps(word_0, word_1));\n        true\n",
            "        temp[1] = 2;\n        temp[0] = 1;\n        self.turn(temps);\n        true\n",
        ),
    ] {
        assert_same_bytes(&act(sugar), &act(raw));
    }
}

#[test]
fn a_temps_word_is_refused_where_its_register_does_not_hold_it() {
    for (body, want) in [
        // A binding at another word's place.
        (
            "        #[temp(1)]\n        let word = 2;\n        self.tick(temps(word));\n        true\n",
            "cannot read a temp",
        ),
        // Read in the statement whose staged word overwrites it first.
        (
            "        #[temp(0)]\n        let roll = random(2);\n        Headline::new(roll, 0).duration(100).add_index(5).run();\n        true\n",
            "may no longer hold it",
        ),
        // Not stored on every path to the call.
        (
            "        #[temp(0)]\n        let mut word: i16;\n        if self.level == 0 {\n            word = 1;\n        }\n        self.turn(temps(word, 2));\n        true\n",
            "may no longer hold it",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(want), "{want}:\n{body}\n{err}");
    }
}

#[test]
fn temp_binding_names_branch_stores() {
    for (raw, want) in [
        // Words staged on each branch for a pass-through call.
        (
            "        if self.level == 0 {\n            temp[0] = 3;\n            temp[1] = 4;\n        } else {\n            temp[1] = 6;\n            temp[0] = 5;\n        }\n        self.turn(temps);\n        true\n",
            "        #[temp(0)]\n        let word_0: i16;\n        #[temp(1)]\n        let word_1: i16;\n        if self.level == 0 {\n            word_0 = 3;\n            word_1 = 4;\n        } else {\n            word_1 = 6;\n            word_0 = 5;\n        }\n        self.turn(temps(word_0, word_1));\n        true\n",
        ),
        // Stored out of order right before the call.
        (
            "        temp[1] = 2;\n        temp[0] = 1;\n        self.turn(temps);\n        true\n",
            "        #[temp(1)]\n        let word_1 = 2;\n        #[temp(0)]\n        let word_0 = 1;\n        self.turn(temps(word_0, word_1));\n        true\n",
        ),
        // A value stored on each branch, read after them.
        (
            "        if self.level == 0 {\n            temp[0] = random(4);\n        } else {\n            temp[0] = 2;\n        }\n        self.level = temp[0];\n        true\n",
            "        #[temp(0)]\n        let value: i16;\n        if self.level == 0 {\n            value = random(4);\n        } else {\n            value = 2;\n        }\n        self.level = value;\n        true\n",
        ),
    ] {
        let src = act(raw);
        let diags = sims_antics_lint::lint_v2_temp_bindings(&src, "synth.antics").expect("lints");
        let got = proposals(&src, &diags, sims_antics_lint::TEMP_BINDING);
        assert_eq!(got, vec![act(want)], "{diags:?}");
        assert_eq!(compile_bytes(&got[0]), compile_bytes(&src));
    }
}

#[test]
fn the_lift_names_words_staged_on_branches() {
    let src = act(
        "        if self.level == 0 {\n            temp[0] = 3;\n            temp[1] = 4;\n        } else {\n            temp[1] = 6;\n            temp[0] = 5;\n        }\n        self.turn(temps);\n        true\n",
    );
    for behavioral in [false, true] {
        let lifted = lift_source(&src, behavioral);
        assert!(
            lifted.contains("temps(word_0, word_1)") && !lifted.contains("temp[0]"),
            "behavioral {behavioral}:\n{lifted}"
        );
        assert_eq!(compile_bytes(&lifted), compile_bytes(&src));
    }
}

/// A `#[temp(k)]` binding is its register to the other lints: `negated_comparison` reports
/// `!(a == b)` whose branches start with a store to one, as it did the raw `temp[k] = ..;`
/// (so the lift's `allow` of it is not left stale).
#[test]
fn a_temp_binding_store_is_a_quiet_node() {
    let count = |src: &str, rule: &str| {
        sims_antics_lint::lint_v2_source(src, "synth.antics")
            .expect("lints")
            .iter()
            .filter(|d| d.rule == rule)
            .count()
    };
    let raw = act(
        "        if !(self.level == 0) {\n            temp[0] = 0;\n        } else {\n            temp[0] = 1;\n        }\n        self.tick(temps);\n        true\n",
    );
    let named = act(
        "        #[temp(0)]\n        let word_0: i16;\n        if !(self.level == 0) {\n            word_0 = 0;\n        } else {\n            word_0 = 1;\n        }\n        self.tick(temps(word_0));\n        true\n",
    );
    assert_eq!(compile_bytes(&raw), compile_bytes(&named));
    assert_eq!(count(&raw, "negated_comparison"), 1);
    assert_eq!(count(&named, "negated_comparison"), 1);
    // Outside a binding's range the name is not its register.
    let plain = act(
        "        let mut word_0: i16 = 0;\n        if !(self.level == 0) {\n            word_0 = 0;\n        } else {\n            word_0 = 1;\n        }\n        self.level = word_0;\n        true\n",
    );
    assert_eq!(count(&plain, "negated_comparison"), 0);
}

/// A compare lowering found quiet (a `break` past which a test overwrites the result) keys
/// its text as lowered, where a binding's name is its register: `negated_comparison` reports
/// `!(name > n)` as it did `!(temp[k] > n)`, so the lift's `allow` of it is not left stale.
#[test]
fn a_temp_binding_read_by_a_quiet_compare_is_its_register() {
    let count = |src: &str| {
        sims_antics_lint::lint_v2_source(src, "synth.antics")
            .expect("lints")
            .iter()
            .filter(|d| d.rule == "negated_comparison")
            .count()
    };
    let raw = act(
        "        loop {\n            temp[0] = random(4);\n            if !(temp[0] > 1) {\n                break;\n            }\n            temp[0] = 2;\n        }\n        if temp[0] > 3 {\n            self.level = 1;\n        }\n        true\n",
    );
    let named = act(
        "        loop {\n            #[temp(0)]\n            let roll = random(4);\n            if !(roll > 1) {\n                break;\n            }\n            temp[0] = 2;\n        }\n        if temp[0] > 3 {\n            self.level = 1;\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&raw), compile_bytes(&named));
    assert_eq!(count(&raw), 1);
    assert_eq!(count(&named), 1);
}

// ---- writes the source does not spell, and entries past the store (review round 1) ----

/// `probe` (tree 4504, entered with a Sim, `-> bool`) holding `body`, beside [`CALLEES`].
fn probe(body: &str) -> String {
    object_with(&format!(
        "{CALLEES}    #[bhav(id = 4504)]\n    fn probe(&mut self, sim: &mut Sim) -> bool {{\n{body}    }}\n"
    ))
}

#[test]
fn a_temp_binding_is_refused_where_a_write_it_does_not_spell_may_change_it() {
    for (src, want) in [
        // A dynamic-sprite read by a constant stages its index in `temp[0]` first.
        (
            act(
                "        #[temp(0)]\n        let word = 7;\n        self.turn(temps(word, self.sprite_flags[3]));\n        true\n",
            ),
            "is read after a call of the same statement",
        ),
        (
            act(
                "        #[temp(0)]\n        let roll = random(2);\n        self.level = self.sprite_flags[3];\n        self.level += roll;\n        true\n",
            ),
            "may no longer hold it",
        ),
        // `try_get` writes its destination only when it returns true.
        (
            probe(
                "        #[temp(0)]\n        let mut x: i16;\n        if Rel::from_me().try_get(&mut x) {}\n        x > 0\n",
            ),
            "may no longer hold it",
        ),
        (
            probe(
                "        #[temp(0)]\n        let mut x: i16;\n        Rel::from_me().try_get(&mut x);\n        x > 0\n",
            ),
            "may no longer hold it",
        ),
        // `inc_lt` reads its destination before it writes it.
        (
            act(
                "        #[temp(0)]\n        let mut x: i16;\n        if !inc_lt(&mut x, 5) {\n            x = 2;\n        }\n        self.level = x;\n        true\n",
            ),
            "may no longer hold it",
        ),
        // A call after the store, on the right of `&&`.
        (
            probe(
                "        #[temp(0)]\n        let mut x: i16;\n        if Rel::from_me().try_get(&mut x) && self.tick() {\n            self.level = x;\n        }\n        true\n",
            ),
            "may no longer hold it",
        ),
        // A `random` of the file's own is a call like any other.
        (
            object_with(&format!(
                "{CALLEES}    fn random(n: i16) -> i16 {{\n        temp[1] = 99;\n        n\n    }}\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n        #[temp(1)]\n        let word = 7;\n        self.turn(temps(random(3), word));\n        true\n    }}\n"
            )),
            "is read after a call of the same statement",
        ),
        // A deferred block runs at its scope's end, after the store it follows.
        (
            act(
                "        #[temp(0)]\n        let mut x = 7;\n        'done: {\n            defer {\n                temp[0 + 0] = 99;\n            }\n            x = 8;\n            break 'done;\n        }\n        self.level = x;\n        true\n",
            ),
            "a 'defer' block cannot sit in the range",
        ),
        // A helper's `&mut` parameter may be the caller's temp.
        (
            object_with(&format!(
                "{CALLEES}    fn update(p: &mut i16) -> i16 {{\n        #[temp(0)]\n        let x = 7;\n        *p = 99;\n        x\n    }}\n\n    #[bhav(id = 4500)]\n    fn act(&mut self) -> bool {{\n        self.level = update(&mut temp[0]);\n        true\n    }}\n"
            )),
            "may no longer hold it",
        ),
        // A raw branch by node number may jump past the store.
        (
            act(
                "        raw {\n            expr(temp[0] := 99) -> true: 2, false: error;\n        }\n        #[temp(0)]\n        let x = 7;\n        self.level = x;\n        true\n",
            ),
            "branches to a node by number",
        ),
        // Every node of an indexed tree is an entry.
        (
            object_with(&format!(
                "{CALLEES}    #[bhav(id = 4500, kind = 4)]\n    fn pick(&mut self) {{\n        #[temp(0)]\n        let x = random(2);\n        self.level = x;\n    }}\n"
            )),
            "indexed tree",
        ),
    ] {
        let err = compile_err(&src);
        assert!(err.contains(want), "{want}:\n{src}\n{err}");
    }
}

#[test]
fn a_destination_written_on_one_edge_holds_on_that_edge() {
    for (sugar, raw) in [
        // Read where `try_get` returned true.
        (
            probe(
                "        #[temp(0)]\n        let mut x: i16;\n        if !Rel::from_me().try_get(&mut x) {\n            return false;\n        }\n        self.level = x;\n        true\n",
            ),
            probe(
                "        if !Rel::from_me().try_get(&mut temp[0]) {\n            return false;\n        }\n        self.level = temp[0];\n        true\n",
            ),
        ),
        (
            probe(
                "        #[temp(0)]\n        let mut x: i16;\n        if self.level > 0 && Rel::from_me().try_get(&mut x) {\n            self.level = x;\n        }\n        true\n",
            ),
            probe(
                "        if self.level > 0 && Rel::from_me().try_get(&mut temp[0]) {\n            self.level = temp[0];\n        }\n        true\n",
            ),
        ),
        // A `&mut` helper's destination read after it was stored.
        (
            act(
                "        #[temp(0)]\n        let mut x = 2;\n        if !inc_lt(&mut x, 5) {\n            x = 2;\n        }\n        self.level = x;\n        true\n",
            ),
            act(
                "        temp[0] = 2;\n        if !inc_lt(&mut temp[0], 5) {\n            temp[0] = 2;\n        }\n        self.level = temp[0];\n        true\n",
            ),
        ),
    ] {
        assert_same_bytes(&sugar, &raw);
    }
}

#[test]
fn a_declaration_goes_above_its_statements_lint_directive() {
    let raw = "        if self.level == 0 {\n            temp[0] = 1;\n        } else {\n            temp[0] = 3;\n        }\n        self.level = temp[0];\n        true\n";
    let with = raw.replacen(
        "        if self.level == 0 {",
        "        // antics-lint: allow(negated_comparison): kept as it is\n        if self.level == 0 {",
        1,
    );
    let src = act(&with);
    let diags = sims_antics_lint::lint_v2_temp_bindings(&src, "synth.antics").expect("lints");
    let got = proposals(&src, &diags, sims_antics_lint::TEMP_BINDING);
    assert_eq!(got.len(), 1, "{diags:?}");
    assert!(
        got[0].contains("        #[temp(0)]\n        let value: i16;\n        // antics-lint: allow(negated_comparison): kept as it is\n        if self.level == 0 {"),
        "{}",
        got[0]
    );
    assert_same_bytes(&got[0], &src);
}

#[test]
fn a_renamed_register_keeps_its_token_boundary() {
    let src = act("        temp[0] = 7;\n        self.level = temp[0]as i16;\n        true\n");
    let diags = sims_antics_lint::lint_v2_temp_bindings(&src, "synth.antics").expect("lints");
    let got = proposals(&src, &diags, sims_antics_lint::TEMP_BINDING);
    assert_eq!(got.len(), 1, "{diags:?}");
    assert!(got[0].contains("self.level = value as i16;"), "{}", got[0]);
    assert_same_bytes(&got[0], &src);
}
