//! `.antics` v2.7 Step 1B: labelled loops and blocks (`'l: while`, `'b: { .. }`,
//! `break 'l;`, `continue 'l;`) in v2 and `.air`, the nesting limit of 300 on a stack deep
//! enough for it, and the native spellings added for lifted code. All sources and library names
//! are synthetic.

use crate::common::wrap_probe;
use crate::equiv_helpers::behavioral;
use crate::v2_helpers::{compile_object, expect_err};
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_antics::{CompiledObject, compile_air};
use sims_antics_verify::verify::{EquivResult, LiveContext, check_bhav_live_equivalent};
use sims_formats::behavior::Instruction;
use std::path::{Path, PathBuf};
use std::process::Command;

type Node = (u16, u8, u8, [u8; 8]);

fn as_nodes(instructions: &[Instruction]) -> Vec<Node> {
    instructions
        .iter()
        .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
        .collect()
}

/// Tree 4200 of `src`.
fn tree(src: &str) -> sims_antics::ir::BhavChunk {
    compile_object(src)
        .behaviors
        .remove(&4200)
        .expect("tree 4200")
}

/// Tree 4200's nodes.
fn nodes(c: &CompiledObject) -> Vec<Node> {
    as_nodes(&c.behaviors[&4200].instructions)
}

/// A synthetic object with `items` as members and one tree `t` (id 4200).
fn obj(items: &str, body: &str) -> String {
    obj_in("", items, body)
}

/// [`obj`] whose tree `t` declares the contexts `ctx` after its receiver (`", lot: &Lot"`).
fn obj_in(ctx: &str, items: &str, body: &str) -> String {
    let fields = [
        "n: i16 = 0",
        "m: i16 = 0",
        "k: i16 = 0",
        "busy: bool = false",
    ];
    let items =
        format!("\n    {items}\n    #[bhav(id = 4200)] fn t(&mut self{ctx}) {{ {body} }}\n");
    wrap_probe(&fields, "", &items).to_owned()
}

/// A scratch directory for this process (left in place: tests never delete).
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v2-7-compiler-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// Runs `sims-antics test` on `object` (an `.antics` source) with the spec `cases` (the
/// `[[test]]` tables), on a fresh `sims-vm` lot per case; returns the runner's output.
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

mod labels {
    use super::*;
    use crate::common::wrap_probe;

    /// The VM runs each labelled jump where Rust would: out of a range loop to the next
    /// iteration of the loop around it, through a `repeat`'s counter step, through an inclusive
    /// range's edge test (the last value leaves the range loop, not just the inner one), and
    /// out of a block through a lock's release.
    #[test]
    fn labelled_jumps_run_as_in_rust() {
        let object = wrap_probe(
            &[
                "n: i16 = 0",
                "m: i16 = 0",
                "k: i16 = 0",
                "busy: bool = false",
            ],
            "",
            r#"
    #[bhav(id = 4200)] fn nested(&mut self) {
        'outer: while self.n < 10 {
            self.n += 1;
            for i in 0..5 {
                if i == 2 && self.n < 4 {
                    continue 'outer;
                }
                if self.n == 8 {
                    break 'outer;
                }
                self.m += i;
            }
        }
    }

    #[bhav(id = 4201)] fn counted(&mut self) {
        'r: for _ in 0..4 {
            self.n += 1;
            loop {
                self.m += 1;
                if self.m < 3 {
                    continue 'r;
                }
                break;
            }
        }
    }

    #[bhav(id = 4202)] fn edge(&mut self) {
        'a: for i in 0..=self.k {
            self.n += 1;
            loop {
                if i != 2 {
                    continue 'a;
                }
                break;
            }
            self.m += i;
        }
    }

    #[bhav(id = 4203)] fn locked(&mut self) {
        'b: {
            with lock(self.busy) {
                if self.n == 0 {
                    break 'b;
                }
                self.m = 5;
            }
            self.m += 1;
        }
        if self.busy {
            self.k = 9;
        }
    }

    #[bhav(id = 4204)] fn locked_return(&mut self) {
        with lock(self.busy) {
            'b: {
                if self.n == 0 {
                    break 'b;
                }
                return;
            }
        }
        self.k = 2;
    }
"#,
        );
        let text = run_specs(
            "labels",
            object,
            r#"[[test]]
name = "continue and break an outer loop from a range loop"
tree = "nested"
expect = { attrs = { n = 8, m = 43 } }

[[test]]
name = "continue a repeat from an inner loop steps its counter"
tree = "counted"
expect = { attrs = { n = 4, m = 4 } }

[[test]]
name = "continue an inclusive range from an inner loop stops at its last value"
tree = "edge"
given = { attrs = { k = 3 } }
expect = { attrs = { n = 4, m = 2 } }

[[test]]
name = "break a block from inside a lock releases it"
tree = "locked"
expect = { attrs = { m = 0, k = 0, busy = 0 } }

[[test]]
name = "a block that runs to its end"
tree = "locked"
given = { attrs = { n = 1 } }
expect = { attrs = { m = 6, k = 0, busy = 0 } }

[[test]]
name = "a block that breaks out goes on after it, so a lock around it is released"
tree = "locked_return"
expect = { attrs = { k = 2, busy = 0 } }
"#,
        );
        assert!(
            text.ends_with("test result: ok. 6 passed; 0 failed; 0 filtered out\n"),
            "{text}"
        );
    }

    /// A label costs no node: a labelled `break` of the innermost loop is the bytes of a bare
    /// one, and a block left by `break 'b` the node count of the `if` it stands for.
    #[test]
    fn labels_cost_no_nodes() {
        let labelled = compile_object(&obj(
            "",
            "'a: while self.n < 5 { self.n += 1; if self.m == 1 { break 'a; } self.k += 2; }",
        ));
        let bare = compile_object(&obj(
            "",
            "while self.n < 5 { self.n += 1; if self.m == 1 { break; } self.k += 2; }",
        ));
        assert_eq!(nodes(&labelled), nodes(&bare));

        let block = compile_object(&obj(
            "",
            "'b: { if self.m == 1 { break 'b; } self.n = 2; } self.k = 3;",
        ));
        let branch = compile_object(&obj("", "if self.m != 1 { self.n = 2; } self.k = 3;"));
        assert_eq!(nodes(&block).len(), nodes(&branch).len());

        // A label nothing names builds as without it (the single-pass loop still unwraps).
        assert_eq!(
            nodes(&compile_object(&obj(
                "",
                "'u: loop { self.n = 1; break; } self.k = 3;"
            ))),
            nodes(&compile_object(&obj(
                "",
                "loop { self.n = 1; break; } self.k = 3;"
            )))
        );
    }

    /// A labelled jump that leaves an object `for` puts the entry stack object back first, as
    /// the loop's own exit would, and runs the cleanups of every scope it leaves, innermost
    /// first.
    #[test]
    fn crossing_jumps_restore_and_clean_up() {
        let src = obj_in(
            ", lot: &Lot",
            "",
            "'r: for _ in 0..4 { self.n += 1; for p in objects_of::<Self>() { if p.n == 1 { continue 'r; } p.m = 2; } }",
        );
        // The jump builds what a plain `break` of the inner loop builds here (it puts the
        // cursor back and steps the counter).
        let by_break = obj_in(
            ", lot: &Lot",
            "",
            "'r: for _ in 0..4 { self.n += 1; for p in objects_of::<Self>() { if p.n == 1 { break; } p.m = 2; } }",
        );
        let (a, b) = (tree(&src), tree(&by_break));
        let ctx = LiveContext::default();
        for (x, y) in [(&a, &b), (&b, &a)] {
            let r = check_bhav_live_equivalent(x, &ctx, y, &ctx, &behavioral());
            assert!(matches!(r, EquivResult::Equivalent { .. }), "{r:?}");
        }

        let src = obj(
            "",
            "'a: while self.n < 3 { defer { self.m = 7; } 'b: { defer { self.m = 8; } if self.n == 1 { break 'a; } self.n += 1; } }",
        );
        // The cleanups run innermost first before the jump, as written out here.
        assert_eq!(
            nodes(&compile_object(&src)),
            nodes(&compile_object(&obj(
                "",
                "'a: while self.n < 3 { if self.n == 1 { self.m = 8; self.m = 7; break 'a; } self.n += 1; self.m = 8; self.m = 7; }",
            )))
        );
    }

    #[test]
    fn bad_jumps_are_refused() {
        expect_err(
            &obj("", "'a: while self.n < 3 { break 'z; }"),
            "use of undeclared label 'z",
        );
        expect_err(
            &obj("", "'b: { continue 'b; }"),
            "names a block: 'continue' needs a loop label",
        );
        expect_err(
            &obj(
                "",
                "while self.n < 3 { 'b: { if self.m > 0 { break; } self.m += 1; } }",
            ),
            "an unlabelled 'break' inside a labelled block",
        );
        expect_err(
            &obj("", "'a: while self.n < 3 { 'a: loop { break 'a; } }"),
            "the label 'a shadows a label already in scope",
        );
        expect_err(
            &obj(
                "",
                "'a: while self.n < 3 { defer { break 'a; } self.n += 1; }",
            ),
            "'break' cannot exit out of a 'defer' block",
        );
        expect_err(
            &obj("fn helper() { break 'a; }", "'a: loop { helper(); }"),
            "cannot leave a helper function",
        );
        expect_err(
            &obj(
                "",
                "'a: while self.n < 4 { for event in Anim::new(3).table(1).event_param() { if event == 2 { break 'a; } } }",
            ),
            "cannot leave an 'animate' event handler",
        );
        expect_err(
            &obj("", "'a: loop { raw { break 'a; } }"),
            "cannot 'break'/'continue' to a label outside it",
        );
        expect_err(
            &obj("", "'a: if self.n == 1 { self.m = 1; }"),
            "goes on a loop",
        );
    }

    /// A label scoped to a handler or a `defer` body works inside it.
    /// Code Rust accepts: a label on a loop that never runs, and a `continue` of a loop's own
    /// label, which stays in the loop (so a `loop` left only by `return` still always returns).
    #[test]
    fn jumps_rust_accepts_build() {
        let c = compile_object(&obj(
            "",
            "'l: while false { if self.n == 1 { break 'l; } self.n += 1; } self.m = 1;",
        ));
        assert!(!nodes(&c).is_empty());
        compile_object(&obj(
            "fn h(&mut self) -> bool { 'o: loop { if self.n == 1 { self.n = 2; continue 'o; } return true; } }",
            "if self.h() { self.m = 1; }",
        ));
        compile_object(&obj(
            "",
            "'o: loop { loop { if self.n == 1 { self.n = 2; continue 'o; } return; } }",
        ));
        // A `break` of the loop's own label still leaves it.
        expect_err(
            &obj(
                "fn h(&self) -> bool { 'o: loop { if self.n == 1 { break 'o; } return true; } }",
                "if self.h() { self.m = 1; }",
            ),
            "does not return on all control-flow paths",
        );
    }

    #[test]
    fn labels_inside_handlers_and_defers() {
        let handler = "for event in Anim::new(3).table(1).event_param() { 'h: loop { if event == 2 { break 'h; } self.n += 1; } }";
        assert_eq!(
            nodes(&compile_object(&obj("", handler))),
            nodes(&compile_object(&obj(
                "",
                &handler
                    .replace("'h: loop", "loop")
                    .replace("break 'h", "break")
            )))
        );
        compile_object(&obj(
            "",
            "'a: while self.n < 4 { defer { 'a: loop { if self.m == 1 { break 'a; } self.m -= 1; } } self.n += 1; }",
        ));
    }

    #[test]
    fn fmt_keeps_labels_tight_and_is_idempotent() {
        let src = obj(
            "",
            "'outer:while self.n<10{ 'b :{ if self.m>3{break 'b;} } continue  'outer; }",
        );
        let once = format_v2_source(&src).expect("formats");
        assert!(once.contains("'outer: while self.n < 10 {"), "{once}");
        assert!(once.contains("'b: {"), "{once}");
        assert!(once.contains("break 'b;"), "{once}");
        assert!(once.contains("continue 'outer;"), "{once}");
        assert!(is_v2_formatted(&once).unwrap(), "{once}");
    }

    /// `.air` takes the same labels: `'l: while`, `'l: { }`, `break 'l;`, `continue 'l;`; a
    /// bare jump goes to the innermost loop, past labelled blocks.
    #[test]
    fn air_labels() {
        let labelled = compile_air(
            r#"tree 4200 "t" {
    'o: while my.attr[0] < 3 {
        my.attr[0] += 1;
        'b: {
            if my.attr[1] == 1 {
                break 'b;
            }
            if my.attr[1] == 2 {
                continue 'o;
            }
            if my.attr[1] == 3 {
                break;
            }
            my.attr[2] += 1;
        }
    }
    return true;
}
"#,
        )
        .expect("labelled .air compiles");
        let plain = compile_air(
            r#"tree 4200 "t" {
    while my.attr[0] < 3 {
        my.attr[0] += 1;
        if my.attr[1] != 1 {
            if my.attr[1] == 2 {
                continue;
            }
            if my.attr[1] == 3 {
                break;
            }
            my.attr[2] += 1;
        }
    }
    return true;
}
"#,
        )
        .expect("plain .air compiles");
        assert_eq!(
            labelled.behaviors[&4200].instructions.len(),
            plain.behaviors[&4200].instructions.len()
        );
        for (src, needle) in [
            (
                "tree 4200 \"t\" { 'o: while true { break 'x; } }",
                "names no enclosing loop or block",
            ),
            (
                "tree 4200 \"t\" { 'b: { continue 'b; } return true; }",
                "names a labelled block, not a loop",
            ),
            (
                "tree 4200 \"t\" { 'b: return true; }",
                "goes only on a 'while' loop",
            ),
        ] {
            let err = compile_air(src).expect_err(src);
            assert!(err.message.contains(needle), "{needle}: {err}");
        }
    }
}

mod nesting {
    use super::*;

    fn deep_blocks(depth: usize) -> String {
        let mut body = "if self.m == 3 { break 'b0; } self.n += 1;".to_owned();
        for i in 0..depth {
            body = format!("'b{i}: {{ {body} }}");
        }
        obj("", &body)
    }

    /// 298 nested blocks (300 levels with the tree's and the `if`'s) compile on a test thread's
    /// small stack, unoptimized too: the recursive passes run on a deep stack of their own.
    #[test]
    fn three_hundred_levels_compile() {
        compile_object(&deep_blocks(298));
        let parens = format!("self.m = {}self.n{};", "(".repeat(295), ")".repeat(295));
        compile_object(&obj("", &parens));
        expect_err(&deep_blocks(301), "nesting depth exceeds maximum of 300");
        let parens = format!("self.m = {}self.n{};", "(".repeat(310), ")".repeat(310));
        expect_err(&obj("", &parens), "nesting depth");
    }

    /// `.air` counts one level per block (an `if` or `while` and its block are one), and one
    /// per `else if`.
    #[test]
    fn air_counts_blocks() {
        let deep = |depth: usize| {
            format!(
                "tree 4200 \"t\" {{ {}my.attr[0] := 1;{} return true; }}",
                "'b: { ".repeat(depth),
                " }".repeat(depth)
            )
        };
        compile_air(&deep(299)).expect("299 blocks inside the tree's");
        let err = compile_air(&deep(300)).expect_err("301 levels");
        assert!(err.message.contains("maximum depth of 300"), "{err}");
        let ifs = format!(
            "tree 4200 \"t\" {{ {}my.attr[0] := 1;{} return true; }}",
            "if my.attr[1] == 1 { ".repeat(120),
            " }".repeat(120)
        );
        compile_air(&ifs).expect("120 nested ifs");
        let chain = format!(
            "tree 4200 \"t\" {{ if my.attr[1] == 0 {{ my.attr[0] := 1; }}{} return true; }}",
            (1..120)
                .map(|i| format!(" else if my.attr[1] == {i} {{ my.attr[0] := 1; }}"))
                .collect::<String>()
        );
        compile_air(&chain).expect("a 120-arm else-if chain");
    }
}

mod spellings {
    use super::*;
    use crate::common::wrap_object;

    /// Asserts that each native spelling builds the same BHAV (header and every node: opcode,
    /// edges, all eight operand bytes) as the `raw { .. }` `.air` it stands for. Each pair is
    /// `(header attributes, native body, raw .air body)`.
    fn same_as_raw(pairs: &[(&str, &str, &str)]) {
        same_as_raw_in("", "", pairs);
    }

    /// [`same_as_raw`] whose native tree declares `native_params` after its receiver, and its
    /// raw tree `raw_params` (contexts, positional parameters).
    fn same_as_raw_in(native_params: &str, raw_params: &str, pairs: &[(&str, &str, &str)]) {
        for (attrs, native, raw) in pairs {
            let is_bool = native.contains("return ");
            let ret = if is_bool { " -> bool" } else { "" };
            let tail = if is_bool
                && !native.trim_end().ends_with("return true;")
                && !native.trim_end().ends_with("return false;")
            {
                " return true;"
            } else {
                ""
            };
            let src = format!(
                r#"struct V27Spellings {{
    n: i16,
    m: i16,
}}

impl Default for V27Spellings {{
    fn default() -> Self {{
        Self {{
            n: 0,
            m: 0,
        }}
    }}
}}

impl Object for V27Spellings {{
    const NAME: &str = "V2.7 Spellings";
    const GUID: u32 = 0x7F40_0701;
}}

impl V27Spellings {{
    #[bhav(id = 4200{attrs})] fn native(&mut self{native_params}){ret} {{ {native}{tail} }}
    #[bhav(id = 4201{attrs})] fn raw_form(&mut self{raw_params}) {{ raw {{ {raw} }} }}
}}
"#
            );
            let c = compile_object(&src);
            let (a, b) = (&c.behaviors[&4200], &c.behaviors[&4201]);
            assert_eq!(
                (a.kind, a.args, a.locals, as_nodes(&a.instructions)),
                (b.kind, b.args, b.locals, as_nodes(&b.instructions)),
                "{native}\nvs raw {raw}"
            );
        }
    }

    #[test]
    fn breakpoint_operands_and_padding() {
        same_as_raw(&[
            (
                "",
                "Breakpoint::invalid_scope(0xffff, -1).pad(4, 0xff).pad(5, 0xff).pad(6, 0xff).pad(7, 0xff).run();",
                "breakpoint(invalid_scope: 0xffff, index: -1) pad 0xff;",
            ),
            (
                "",
                "Breakpoint::invalid_scope(0x0100, 7).run();",
                "breakpoint(invalid_scope: 0x0100, index: 7);",
            ),
            (
                "",
                "Breakpoint::new().pad(4, 2).run();",
                "breakpoint() pad(4: 0x02);",
            ),
            ("", "breakpoint();", "breakpoint();"),
        ]);
        // The fixed operand bytes: scope word 0xffff, index -1, then the pads.
        let c = compile_object(&obj(
            "",
            "Breakpoint::invalid_scope(0xffff, -1).pad(4, 0xff).pad(5, 0xff).pad(6, 0xff).pad(7, 0xff).run();",
        ));
        assert_eq!(nodes(&c)[0].3, [0xff; 8]);
        expect_err(
            &obj("", "Breakpoint::invalid_scope(255, 0).run();"),
            "invalid_scope",
        );
        expect_err(&obj("", "Breakpoint::new().pad(1, 2).run();"), "pad");
    }

    #[test]
    fn push_interaction_with_object_and_icon_locals() {
        same_as_raw(&[
            (
                ", locals = 4",
                "PushInteraction::new(7, local[3]).priority(2).run();",
                "push_interaction(menu: 7, object: 3, priority: 2, flags: 2);",
            ),
            (
                ", locals = 4",
                "if !PushInteraction::new(7, local[3]).priority(2).flags(8).icon(local[2]).run() { return false; }",
                "if !push_interaction(menu: 7, object: 3, priority: 2, flags: 11, icon: local[2]) { return false; }",
            ),
            (
                ", locals = 1",
                "PushInteraction::new(7, local[0]).priority(2).icon(local[0]).run();",
                "push_interaction(menu: 7, object: 0, priority: 2, flags: 3);",
            ),
            // An icon byte the read flag leaves unread is a pad.
            (
                ", locals = 4",
                "PushInteraction::new(7, local[3]).priority(2).pad(4, 2).run();",
                "push_interaction(menu: 7, object: 3, priority: 2, flags: 2) pad(4: 0x02);",
            ),
        ]);
        let c = compile_object(&obj(
            "",
            "PushInteraction::new(7, local[3]).priority(2).flags(8).icon(local[2]).run();",
        ));
        assert_eq!(nodes(&c)[0].3[..5], [7, 3, 2, 11, 2]);
        // An explicit local cannot also be set by number, and a pad cannot overwrite the icon.
        expect_err(
            &obj(
                "",
                "PushInteraction::new(7, local[3]).priority(2).icon(local[1]).pad(4, 2).run();",
            ),
            "pad",
        );
    }

    #[test]
    fn numbered_bcon_reads() {
        same_as_raw(&[
            ("", "temp[2] = bcon[129];", "temp[2] := bcon[129];"),
            ("", "self.n = bcon[16385];", "my.attr[0] := bcon[16385];"),
            (
                "",
                "if bcon[260] > 3 { self.m = 1; }",
                "if bcon[260] > 3 { my.attr[1] := 1; }",
            ),
            (
                "",
                "while self.n < bcon[129] { self.n += 1; }",
                "while my.attr[0] < bcon[129] { my.attr[0] += 1; }",
            ),
            ("", "self.m += bcon[0];", "my.attr[1] += bcon[0];"),
            ("", "temp[0] = bcon[24575];", "temp[0] := bcon[191:127];"),
        ]);
        expect_err(&obj("", "bcon[129] = 1;"), "read-only");
        expect_err(&obj("", "temp[0] = bcon[24576];"), "out of range");
        expect_err(&obj("", "temp[0] = bcon[self.n];"), "compile-time constant");
        // A binding named `bcon` is an ordinary value, not the numbered form.
        expect_err(&obj("", "let bcon = 3; temp[0] = bcon[1];"), "indexed");
        // A runtime read: a call argument is copied out first, in source order (it may fault).
        let g = "#[bhav(id = 4300)] fn g(&mut self, a: i16, b: i16) {}";
        assert_eq!(
            nodes(&compile_object(&obj(g, "self.g(self.n, bcon[129]);"))),
            nodes(&compile_object(&obj(
                g,
                "let b = bcon[129]; self.g(self.n, b);"
            )))
        );
    }

    #[test]
    fn scope_21_22_34_36_cells() {
        same_as_raw(&[
            (
                "",
                "temp[1] = stack_obj.definition[65];",
                "temp[1] := scope(21, 65);",
            ),
            (
                "",
                "while me.type_attr[15] < 5 { me.type_attr[15] += 1; }",
                "while scope(36, 15) < 5 { scope(36, 15) += 1; }",
            ),
        ]);
        // Neighborhood reads declare the neighborhood (a raw tree's scope 34 read counts as a
        // change).
        same_as_raw_in(
            ", neighborhood: &Neighborhood",
            ", neighborhood: &mut Neighborhood",
            &[
                (
                    "",
                    "if temp[2] > stack_obj.definition[107] { temp[0] = neighborhood.data[15]; }",
                    "if temp[2] > scope(21, 107) { temp[0] := scope(34, 15); }",
                ),
                (
                    "",
                    "temp[3] = neighborhood.data[1];",
                    "temp[3] := scope(34, 1);",
                ),
            ],
        );
        // Argument words named as positional parameters.
        same_as_raw_in(
            ", p0: i16, p1: i16",
            "",
            &[(
                ", args = 2",
                "stack_obj.attr[p1] = temp[2]; temp[1] = stack_obj.attr[p0];",
                "scope(22, 1) := temp[2]; temp[1] := scope(22, 0);",
            )],
        );
        same_as_raw_in(
            ", p0: i16",
            "",
            &[(
                ", args = 1",
                "while stack_obj.attr[p0] < 5 { stack_obj.attr[p0] += 1; }",
                "while scope(22, 0) < 5 { scope(22, 0) += 1; }",
            )],
        );
        // `self` reads its definition through the stack object, as a named field does.
        assert_eq!(
            nodes(&compile_object(&obj("", "temp[1] = self.definition[3];"))),
            nodes(&compile_object(&obj(
                "",
                "stack_obj = self; temp[1] = stack_obj.definition[3];"
            )))
        );
        expect_err(&obj("", "stack_obj.definition[3] = 1;"), "read-only");
        expect_err(
            &obj_in(
                ", neighborhood: &mut Neighborhood",
                "",
                "neighborhood.data[3] = 1;",
            ),
            "read-only",
        );
        expect_err(
            &obj_in(
                ", neighborhood: &Neighborhood",
                "",
                "temp[0] = neighborhood.data[0];",
            ),
            "out of range",
        );
        expect_err(
            &obj("", "temp[0] = stack_obj.definition[108];"),
            "out of range",
        );
        expect_err(
            &obj("", "temp[0] = stack_obj.attr[unsafe { param[0] }];"),
            "outside this tree's 0 argument(s)",
        );
        // A held place would read the argument word after code that may rewrite it.
        expect_err(
            wrap_object(
                r#"
    fn bump(x: &mut i16) {
        *x += 1;
    }

    #[bhav(id = 4200, args = 1)] fn t(&mut self, p0: i16) {
        bump(&mut stack_obj.attr[p0]);
    }
"#,
            ),
            "cannot be held",
        );
    }
}
