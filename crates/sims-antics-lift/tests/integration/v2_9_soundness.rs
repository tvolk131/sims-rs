//! `.antics` soundness fixes after v2.8: `&mut` borrows of a stack object's cells, handles named
//! like a BCON table, `f(temps)` to a tree another declaration types, and the lint's build
//! budget for `untyped_engine_field`. All sources and names are synthetic. See
//! `docs/decisions/20261130-antics-soundness-and-cleanup.md`.

use crate::v2_helpers::{compile_object, expect_err};
use sims_antics_lint::lint_v2_source;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Asserts that tree `id` of `object(sugar)` builds as that of `object(by_hand)`, the same
/// tree with what the lowering adds written out.
#[track_caller]
fn same_tree(sugar: &str, by_hand: &str, id: u16) {
    let tree = |items: &str| format!("{:?}", compile_object(&object(items)).behaviors[&id]);
    assert_eq!(tree(sugar), tree(by_hand), "{sugar}\nvs\n{by_hand}");
}

/// Tree 4200 taking `other`.
const T: &str = "    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId)";

/// A Sim tree 4200 taking `other`.
const SIM: &str = "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId)";

/// A synthetic object with `items` as members.
fn object(items: &str) -> String {
    format!(
        "struct V29Probe {{\n    n: i16,\n}}\n\nimpl Default for V29Probe {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29Probe {{\n    const NAME: &str = \"V2.9 Probe\";\n    const GUID: u32 = 0x7F40_0901;\n}}\n\nimpl V29Probe {{\n{items}\n}}\n"
    )
}

/// A scratch directory for this process under the build's temp folder.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-9-soundness-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Runs `sims-antics test` on `object` with the spec `cases`, on a fresh `sims-vm` lot per case.
fn run_specs(name: &str, object: &str, cases: &str) -> String {
    let dir = scratch(name);
    std::fs::write(dir.join("subject.antics"), object).unwrap();
    let spec = dir.join("subject.test.toml");
    std::fs::write(
        &spec,
        format!("[subject]\nantics = \"subject.antics\"\n\n{cases}"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sims-antics"))
        .arg("test")
        .arg(&spec)
        .output()
        .expect("run sims-antics");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}\n{out:?}");
    assert!(!text.contains("FAIL"), "{text}");
    text
}

mod stack_cell_borrows {
    use super::*;

    const SET_AFTER_MOVE: &str =
        "    fn set(p: &mut i16, other: ObjectId) { stack_obj = other; *p = 99; }\n";

    /// A helper that moves the cursor and then writes through `&mut stack_obj.person[i]` writes
    /// the object the borrow named, not the one the cursor moved to.
    #[test]
    fn a_borrowed_stack_cell_keeps_its_object() {
        same_tree(
            &format!("{SET_AFTER_MOVE}{T} {{ set(&mut stack_obj.person[3], other); }}"),
            &format!(
                "{T} {{ let r = stack_obj; stack_obj = other; let pre = stack_obj; stack_obj = r; stack_obj.person[3] = 99; stack_obj = pre; }}"
            ),
            4200,
        );
    }

    /// A Sim tree's `self.n` is a stack cell too.
    #[test]
    fn a_sim_trees_self_cell_keeps_its_object() {
        same_tree(
            &format!("{SET_AFTER_MOVE}{SIM} {{ set(&mut self.n, other); }}"),
            &format!(
                "{SIM} {{ let r = stack_obj; stack_obj = other; let pre = stack_obj; stack_obj = r; stack_obj.attr[0] = 99; stack_obj = pre; }}"
            ),
            4200,
        );
    }

    /// A later argument that moves the cursor is evaluated after the borrow: it is snapshot
    /// before.
    #[test]
    fn a_later_argument_that_moves_the_cursor() {
        same_tree(
            &format!(
                "    fn change(other: ObjectId) -> i16 {{ stack_obj = other; return 99; }}\n    fn set(p: &mut i16, val: i16) {{ *p = val; }}\n{SIM} {{ set(&mut stack_obj.person[3], change(other)); }}"
            ),
            &format!(
                "{SIM} {{ let r = stack_obj; let mut a: i16; stack_obj = other; a = 99; let pre = stack_obj; stack_obj = r; stack_obj.person[3] = a; stack_obj = pre; }}"
            ),
            4200,
        );
    }

    /// A helper that cannot move the cursor writes the cell in place, as before.
    #[test]
    fn no_move_no_snapshot() {
        same_tree(
            &format!(
                "    fn set(p: &mut i16) {{ *p = 99; }}\n{T} {{ stack_obj = other; set(&mut stack_obj.person[3]); }}"
            ),
            &format!("{T} {{ stack_obj = other; stack_obj.person[3] = 99; }}"),
            4200,
        );
    }

    /// A `&mut ObjectId` parameter bound to `stack_obj` itself, passed on to the helper that
    /// writes the borrowed cell, moves the cursor through `*q = ..`: still snapshot.
    #[test]
    fn a_cursor_alias_passed_on_is_a_move() {
        same_tree(
            &format!(
                "    fn inner(p: &mut i16, q: &mut ObjectId, other: ObjectId) {{ *q = other; *p = 99; }}\n    fn outer(q: &mut ObjectId, other: ObjectId) {{ inner(&mut stack_obj.person[3], q, other); }}\n{T} {{ outer(&mut stack_obj, other); }}"
            ),
            &format!(
                "{T} {{ let mut o = other; let r = stack_obj; stack_obj = o; o = stack_obj; stack_obj = r; stack_obj.person[3] = 99; stack_obj = o; }}"
            ),
            4200,
        );
    }

    /// A move only a parameter default makes, or only a foreign read in the helper makes, is
    /// still seen.
    #[test]
    fn a_default_or_a_foreign_read_is_a_move() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self)";
        same_tree(
            &format!(
                "    fn change() -> ObjectId {{ stack_obj = 0; return 1; }}\n    fn set(p: &mut i16, o: ObjectId = change()) {{ *p = 99; }}\n{tree} {{ set(&mut stack_obj.person[3]); }}"
            ),
            &format!(
                "{tree} {{ let r = stack_obj; let mut c: ObjectId; stack_obj = 0; c = stack_obj; stack_obj = r; stack_obj.person[3] = 99; stack_obj = c; }}"
            ),
            4200,
        );
        same_tree(
            &format!(
                "    fn add(p: &mut i16, o: ObjectId) {{ *p += o.attr[1]; }}\n{SIM} {{ add(&mut self.n, other); }}"
            ),
            &format!(
                "{SIM} {{ let r = stack_obj; stack_obj = other; let f = stack_obj.attr[1]; stack_obj = r; stack_obj.attr[0] += f; }}"
            ),
            4200,
        );
    }

    /// The snapshot does not change hazard-free calls: a Sim tree's own Sim words in an
    /// argument, and the default of a parameter the call supplies, move nothing.
    #[test]
    fn hazard_free_calls_keep_their_bytes() {
        let tree = "    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim)";
        same_tree(
            &format!(
                "    fn set(p: &mut i16, v: i16) {{ while *p < v {{ *p += 1; }} }}\n{tree} {{ set(&mut self.n, actor.attr[1]); }}"
            ),
            &format!(
                "{tree} {{ let v = actor.attr[1]; while stack_obj.attr[0] < v {{ stack_obj.attr[0] += 1; }} }}"
            ),
            4200,
        );
        same_tree(
            &format!(
                "    fn change() -> ObjectId {{ stack_obj = 0; return 1; }}\n    fn set(p: &mut i16, o: ObjectId = change()) {{ while *p < o {{ *p += 1; }} }}\n{T} {{ set(&mut stack_obj.person[3], other); }}"
            ),
            &format!(
                "{T} {{ let o = other; while stack_obj.person[3] < o {{ stack_obj.person[3] += 1; }} }}"
            ),
            4200,
        );
    }

    /// A snapshot borrow of a locked stack cell is still that cell: locking it again in the
    /// helper is re-entrant.
    #[test]
    fn a_snapshot_borrow_of_a_locked_cell_is_re_entrant() {
        // The object's `busy` is a field of its struct.
        let src = object(
            "    fn work(b: &mut bool, other: ObjectId) { stack_obj = other; with lock(*b) { temp[0] = 1; } }\n    #[bhav(id = 4200)] fn t(&mut self, actor: &mut Sim, other: ObjectId) { with lock(self.busy) { work(&mut self.busy, other); temp[1] = 2; } }",
        )
        .replacen("    n: i16,\n}", "    n: i16,\n    busy: bool,\n}", 1)
        .replacen(
            "            n: 0,\n",
            "            n: 0,\n            busy: false,\n",
            1,
        );
        expect_err(&src, "re-entrant 'with lock(...)'");
    }

    /// A step in place of a snapshot borrow, inside the helper that moves the cursor, is
    /// refused with the reason.
    #[test]
    fn stepping_a_snapshot_borrow_says_why() {
        expect_err(
            &object(
                "    fn f(p: &mut i16, o: ObjectId) { stack_obj = o; if inc_lt(&mut *p, 5) { temp[0] = 1; } }\n    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { f(&mut stack_obj.attr[0], other); }",
            ),
            "it is a borrowed cell of the stack object, and this helper may move 'stack_obj'",
        );
    }

    /// On `sims-vm`: the helper moves the cursor to nothing, and the write still lands on the
    /// object the borrow named.
    #[test]
    fn runs_on_the_named_object() {
        let src = object(
            "    fn set(p: &mut i16) { stack_obj = 0; *p = 99; }\n    #[bhav(id = 4200)] fn go(&mut self) { stack_obj = self.id; set(&mut stack_obj.attr[0]); }",
        );
        run_specs(
            "borrow",
            &src,
            r#"[[test]]
name = "borrow keeps the object"
tree = "go"
expect = { attrs = { n = 99 } }
"#,
        );
    }

    /// `inc_lt(&mut stack_obj.attr[i], n)` evaluates `n` before the compare: a bound that moves
    /// the cursor is refused, one that only reads another object is not.
    #[test]
    fn inc_lt_bound_that_moves_the_cursor() {
        expect_err(
            &object(
                "    fn change(other: ObjectId) -> i16 { stack_obj = other; return 9; }\n    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { if inc_lt(&mut stack_obj.attr[0], change(other)) { self.n = 1; } }",
            ),
            "inc_lt(&mut x, n): 'n' may move 'stack_obj'",
        );
        // `dec_gt` likewise, and a bound that hands a `&mut` alias of the cursor to a helper.
        expect_err(
            &object(
                "    fn change(other: ObjectId) -> i16 { stack_obj = other; return 9; }\n    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { if dec_gt(&mut stack_obj.attr[0], change(other)) { self.n = 1; } }",
            ),
            "dec_gt(&mut x, n): 'n' may move 'stack_obj'",
        );
        expect_err(
            &object(
                "    fn mv(q: &mut ObjectId, o: ObjectId) -> i16 { *q = o; return 9; }\n    fn outer(q: &mut ObjectId, o: ObjectId) { if inc_lt(&mut stack_obj.attr[0], mv(q, o)) { temp[1] = 1; } }\n    #[bhav(id = 4200)] fn t(&mut self, other: ObjectId) { outer(&mut stack_obj, other); }",
            ),
            "inc_lt(&mut x, n): 'n' may move 'stack_obj'",
        );
        // A bound that only reads another object is put back before the step.
        same_tree(
            &format!(
                "    fn peek(other: ObjectId) -> i16 {{ let h = other; return h.attr[1]; }}\n{T} {{ if inc_lt(&mut stack_obj.attr[0], peek(other)) {{ self.n = 1; }} }}"
            ),
            &format!(
                "{T} {{ let saved = stack_obj; let mut a: i16; stack_obj = other; let f = stack_obj.attr[1]; stack_obj = saved; a = f; if inc_lt(&mut stack_obj.attr[0], a) {{ self.n = 1; }} }}"
            ),
            4200,
        );
    }
}

mod bcon_named_handles {
    use super::*;

    const TABLE: &str =
        "    #[bcon(id = 4097, label = \"Tuning\")]\n    mod Tuning { const x: i16 = 1; }\n";

    /// A Sim tree's `tuning.person[3]`, where `tuning` is a parameter or a local named like the
    /// table, reads the handle's object: the scan saves and restores the cursor around it.
    #[test]
    fn a_handle_named_like_a_table_is_a_cursor_move() {
        let sugar = format!(
            "{TABLE}    #[bhav(id = 4200)] fn by_param(&mut self, actor: &mut Sim, tuning: ObjectId) {{ self.n = tuning.person[3]; self.n = 2; }}\n    #[bhav(id = 4201)] fn by_let(&mut self, actor: &mut Sim, other: ObjectId) {{ let tuning = other; self.n = tuning.person[3]; self.n = 2; }}\n    #[bhav(id = 4202)] fn type_attr(&mut self, actor: &mut Sim, tuning: ObjectId) {{ self.n = tuning.type_attr[0]; self.n = 2; }}"
        );
        let read = |cell: &str| {
            format!(
                "{{ let s = stack_obj; stack_obj = o; let f = stack_obj.{cell}; stack_obj = s; stack_obj.attr[0] = f; stack_obj.attr[0] = 2; }}"
            )
        };
        let by_hand = format!(
            "{TABLE}    #[bhav(id = 4200)] fn by_param(&mut self, actor: &mut Sim, o: ObjectId) {}\n    #[bhav(id = 4201)] fn by_let(&mut self, actor: &mut Sim, o: ObjectId) {}\n    #[bhav(id = 4202)] fn type_attr(&mut self, actor: &mut Sim, o: ObjectId) {}",
            read("person[3]"),
            read("person[3]"),
            read("type_attr[0]"),
        );
        for id in [4200, 4201, 4202] {
            same_tree(&sugar, &by_hand, id);
        }
    }

    /// A whole `table.entry` is still the BCON constant, with no cursor save.
    #[test]
    fn a_table_entry_is_still_a_constant() {
        let tree = "    #[bhav(id = 4200)] fn plain(&mut self, actor: &mut Sim)";
        same_tree(
            &format!("{TABLE}{tree} {{ self.n = tuning.x; self.n = 2; }}"),
            &format!("{TABLE}{tree} {{ self.n = Tuning::x; self.n = 2; }}"),
            4200,
        );
    }
}

mod temps_aliases {
    use super::*;

    fn aliased(prelude: &str, typed: &str) -> String {
        format!(
            "{prelude}#[derive(Default)]\nstruct V29Alias {{}}\n\nimpl Object for V29Alias {{\n    const NAME: &str = \"V2.9 Alias\";\n    const GUID: u32 = 0x7F40_0902;\n}}\n\nimpl V29Alias {{\n    extern mod e {{\n        #[id(300)] fn typed(x: {typed}) -> bool;\n        #[id(300)] fn alias(x: i16) -> bool;\n    }}\n\n    #[bhav(id = 4200)] fn go(&mut self) {{\n        temp[0] = 2;\n        e::alias(temps)?;\n    }}\n}}\n"
        )
    }

    /// `e::alias(temps)` passes the caller's temps to tree 300; another declaration of tree
    /// 300 types the parameter so that not every word is a value of it: refused.
    #[test]
    fn another_declaration_that_types_the_parameter() {
        for (prelude, ty) in [("", "bool"), ("enum Mode { Home = 0, Away = 1 }\n", "Mode")] {
            expect_err(
                &aliased(prelude, ty),
                &format!(
                    "'e::typed' declares the same tree 300 with parameter 'x' a '{ty}', which not every word is"
                ),
            );
        }
    }

    /// Declarations that all take any word pass the temps as before.
    #[test]
    fn declarations_that_take_any_word() {
        for ty in ["i16", "ObjectId"] {
            compile_object(&aliased("", ty));
        }
    }
}

mod lint_budget {
    use super::*;

    /// A tree with `n` `if halve(..)` blocks whose `if let` rewrite takes a frame word (so each
    /// `prefer_if_let` finding builds other bytes), then one `self.data[51]` read.
    fn crowded(n: usize) -> String {
        let block = "        if self.halve(self.level) {\n            self.level += temp[2];\n            self.level += temp[2];\n        }\n";
        format!(
            "#[derive(Default)]\nstruct V29Lint {{\n    _pad_0: [i16; 2],\n    level: i16,\n}}\n\nimpl Object for V29Lint {{\n    const NAME: &str = \"V2.9 Lint\";\n    const GUID: u32 = 0x7E00_0901;\n    const PRICE: u16 = 1;\n}}\n\nimpl V29Lint {{\n    #[bhav] #[ret(temp = 2)] fn halve(&mut self, x: i16) -> Option<i16> {{\n        if x < 2 {{\n            return None;\n        }}\n        Some(x / 2)\n    }}\n\n    #[bhav(label = \"Probe\")] fn probe(&mut self) {{\n{}        temp[0] = self.data[51];\n    }}\n}}\n",
            block.repeat(n)
        )
    }

    /// Other rules' refused findings, each halved down to a build of its own, cannot use up
    /// the builds an `untyped_engine_field` finding (which the lift applies) needs.
    #[test]
    fn refused_findings_do_not_starve_an_engine_field() {
        let source = crowded(40);
        compile_object(&source);
        let found = lint_v2_source(&source, "probe.antics").expect("lints");
        let fields: Vec<_> = found
            .iter()
            .filter(|d| d.rule == "untyped_engine_field")
            .collect();
        assert_eq!(fields.len(), 1, "{found:#?}");
        assert_eq!(fields[0].suggestion.as_deref(), Some("self.light"));
        assert!(
            found.iter().all(|d| d.rule != "prefer_if_let"),
            "{found:#?}"
        );
    }
}
