//! v3.3 Wave 8B-1: a handle of this object read once as a call's argument right after it,
//! written `self.id` there ([`self_id_args`]); an `extern` declaration's temps note dropped
//! where its parameters say it ([`settled_temp_arg_notes`]); and strict mode's labelled-block
//! guards ([`label_block_fixes`] with [`unflipped_negated`]), which the ladder keeps where the
//! object builds the same bytes. These pin what the passes propose.

use super::super::branch_polish::{unflipped_guard_negated, unflipped_negated};
use super::super::label_blocks::label_block_fixes;
use super::super::polish::settled_temp_arg_notes;
use super::super::self_id_args::self_id_args;
use super::*;

/// An object whose tree 4300 has `body`, and whose tree
/// 4301 takes the object under the cursor.
fn object(body: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct A {{\n    a: i16,\n    b: i16,\n}}\n\nimpl Object for A {{\n    const NAME: &str = \"A\";\n    const GUID: u32 = 0x7E00_8B10;\n}}\n\nimpl A {{\n    #[bhav(id = 4300)]\n    fn f(&mut self) -> bool {{\n{body}    }}\n\n    #[bhav(id = 4301)]\n    fn g(me: &mut Actor, #[stack_obj] obj: Object) -> bool {{\n        obj.attr[0] == 1\n    }}\n}}\n"
    )
}

/// The tree body of `text` (its lines between the `fn f` line and the tree's `}`).
fn body_of(text: &str) -> String {
    let head = "fn f(&mut self) -> bool {\n";
    let start = text.find(head).expect("tree") + head.len();
    let end = text[start..].find("\n    }\n").expect("end") + start + 1;
    text[start..end].to_owned()
}

fn bytes(text: &str) -> Vec<u8> {
    sims_antics::compile_v2_source("lift.antics", text, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .iff_bytes
}

/// `object(body)` with each proposed `self.id` argument applied.
fn inlined(body: &str) -> String {
    let text = object(body);
    apply_rewrites(&text, &self_id_args(&text))
}

#[test]
fn a_handle_read_once_by_the_next_call_is_self_id() {
    for (body, want) in [
        (
            "        self.a = 1;
        let obj: Object = self.id;
        if !g(me, obj) {
            return false;
        }
        true
",
            "        self.a = 1;
        if !g(me, self.id) {
            return false;
        }
        true
",
        ),
        (
            "        let obj: Object = self.id;
        g(me, obj);
        self.b = 2;
        true
",
            "        g(me, self.id);
        self.b = 2;
        true
",
        ),
    ] {
        let after = inlined(body);
        assert_eq!(body_of(&after), want, "\n{after}");
        assert_eq!(bytes(&object(body)), bytes(&after), "\n{after}");
    }
}

#[test]
fn a_handle_read_again_or_later_stays() {
    for body in [
        // Read twice.
        "        let obj: Object = self.id;
        g(me, obj);
        g(me, obj);
        true
",
        // Read by a later statement, not the next one's head.
        "        let obj: Object = self.id;
        self.a = 3;
        g(me, obj);
        true
",
        // Read in the next statement's block, not its head.
        "        let obj: Object = self.id;
        if self.a == 1 {
            g(me, obj);
        }
        true
",
        // Not a call's argument.
        "        let obj: Object = self.id;
        self.a = obj.attr[0];
        true
",
    ] {
        let text = object(body);
        assert!(self_id_args(&text).is_empty(), "{text}");
        bytes(&text);
    }
}

#[test]
fn a_temps_note_stays_only_where_temps_the_declaration_leaves_out_remain() {
    let text = "extern mod globals {
    #[id(256)] fn none(me: &mut Actor) -> bool; // 0 argument(s), passed in temps
    #[id(257)] fn all(me: &mut Actor, #[temp(0)] arg_0: i16, #[temp(1)] arg_1: i16) -> bool; // 2 argument(s), passed in temps
    #[id(258)] fn some(me: &mut Actor, #[temp(0)] arg_0: i16) -> bool; // 2 argument(s), passed in temps
    #[id(259)] fn hidden(me: &mut Actor) -> bool; // 1 argument(s), passed in temps\r
}
";
    assert_eq!(
        settled_temp_arg_notes(text),
        "extern mod globals {
    #[id(256)] fn none(me: &mut Actor) -> bool;
    #[id(257)] fn all(me: &mut Actor, #[temp(0)] arg_0: i16, #[temp(1)] arg_1: i16) -> bool;
    #[id(258)] fn some(me: &mut Actor, #[temp(0)] arg_0: i16) -> bool; // 2 argument(s), passed in temps
    #[id(259)] fn hidden(me: &mut Actor) -> bool; // 1 argument(s), passed in temps\r
}
"
    );
}

#[test]
fn strict_negation_swaps_exits_and_flips_no_comparison() {
    for (cond, want) in [
        ("self.a == 0", "!(self.a == 0)"),
        ("!(self.a == 0)", "self.a == 0"),
        ("!g(me, obj)", "g(me, obj)"),
        ("ready", "!ready"),
        (
            "!(self.a == 0) && !(self.b == 256)",
            "self.a == 0 || self.b == 256",
        ),
        (
            "self.a == 0 && self.b == 1",
            "!(self.a == 0 && self.b == 1)",
        ),
        ("!(self.a == 0) || !ready", "self.a == 0 && ready"),
    ] {
        assert_eq!(unflipped_negated(cond).as_deref(), Some(want), "{cond}");
    }
}

#[test]
fn a_labelled_block_of_guards_builds_the_same_bytes_as_its_unflipped_if() {
    let body = "        'b1: {
            if !(self.a == 0) && !(self.b == 256) {
                break 'b1;
            }
            self.b = 1;
        }
        true
";
    let text = object(body);
    let fixes = label_block_fixes(&text, false, unflipped_guard_negated);
    assert_eq!(fixes.len(), 1);
    let refs: Vec<&sims_antics_lint::LintFix> = fixes.iter().collect();
    let after = sims_antics_lint::apply_fix_plan_raw(&text, &refs)
        .expect("fixes apply")
        .source;
    assert_eq!(
        body_of(&after),
        "        if self.a == 0 || self.b == 256 {
            self.b = 1;
        }
        true
"
    );
    assert!(bytes(&text) == bytes(&after), "other bytes:\n{after}");
    // A guard whose negation would spell a `!` of its own keeps its block in strict mode.
    let kept = object(
        "        'b1: {
            if self.a == 0 {
                break 'b1;
            }
            self.b = 1;
        }
        true
",
    );
    assert!(label_block_fixes(&kept, false, unflipped_guard_negated).is_empty());
}

#[test]
fn an_else_dropped_at_the_end_of_a_void_tree_takes_its_return_with_it() {
    // `if c { ..; panic!(); } else { ..; g(..)?; return; }`: once the `else` goes, its
    // `return;` ends the tree, which ends there anyway (`needless_return`, as `lint --fix`).
    let src = object("        true\n").replace(
        "    #[bhav(id = 4301)]",
        "    #[bhav(id = 4302)]
    pub fn h(&mut self) {
        if self.a == 1 {
            self.b = 1;
            panic!();
        } else {
            self.b = 2;
            g(me, self.id)?;
            return;
        }
    }

    #[bhav(id = 4301)]",
    );
    for behavioral in [false, true] {
        let options = DecompileV2Options {
            behavioral,
            ..Default::default()
        };
        let out = lift_source_with(&src, &options);
        let at = out
            .find("fn h_4302(")
            .or_else(|| out.find("fn h("))
            .expect("tree h");
        let tree = &out[at..at + out[at..].find("\n    }\n").expect("end")];
        assert!(!tree.contains("else"), "{tree}");
        assert!(!tree.contains("return;"), "{tree}");
    }
}
