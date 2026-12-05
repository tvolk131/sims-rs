//! `.antics` v2.4: the `light_mode` field (object data word 16), `self` refused as a binding,
//! option bindings read in place from their temp, the `semi_global` link (`GLOB`) with
//! library-tagged `extern "Lib" mod` blocks, and `std::globals` frames consulted by every
//! object. All sources and library names are synthetic.

use crate::v2_helpers::{air, compile_object, expect_err, tree_lines};
use sims_antics::CompiledObject;
use sims_antics::ir::IFF_CONVERTED_FLAG;
use sims_antics::v2::{format_v2_source, is_v2_formatted};
use sims_formats::execution::global_link;
use sims_formats::iff::Iff;

/// A synthetic object: `head` (`impl Object` consts), `items` as members, then a Sim tree `t`
/// (id 4200) with `attrs` added to its `#[bhav(..)]` and `body`; `t` declares the lot when
/// `body` reads its objects.
fn obj(head: &str, items: &str, attrs: &str, body: &str) -> String {
    let lot = if body.contains("lot.") {
        ", lot: &Lot"
    } else {
        ""
    };
    let is_bool = body.contains("return ");
    let ret = if is_bool { " -> bool" } else { "" };
    let tail = if is_bool
        && !body.trim_end().ends_with("return true;")
        && !body.trim_end().ends_with("return false;")
    {
        " return true;"
    } else {
        ""
    };
    format!(
        r#"#[derive(Default)]
struct V24Probe {{
    n: i16,
}}

impl Object for V24Probe {{
    const NAME: &str = "V2.4 Probe";
    const GUID: u32 = 0x7F40_02E0;
    {head}
}}

impl V24Probe {{
    {items}
    #[bhav(id = 4200{attrs})] fn t(&mut self, sim: &mut Sim{lot}){ret} {{ {body}{tail} }}
}}
"#
    )
}

/// Asserts that two bodies of `t` compile to the same `.iff` bytes.
fn same_iff(case: &str, uses: &str, attrs: &str, a: &str, b: &str) {
    let sa = format!("{uses}\n{}", obj("", "", attrs, a));
    let sb = format!("{uses}\n{}", obj("", "", attrs, b));
    let (ca, cb) = (compile_object(&sa), compile_object(&sb));
    assert!(
        ca.iff_bytes == cb.iff_bytes,
        "{case}: .iff bytes differ\n--- a\n{:#?}\n--- b\n{:#?}",
        tree_lines(&air(&sa), "t"),
        tree_lines(&air(&sb), "t"),
    );
}

const GLOBALS: &str = "use std::globals::*;";

mod light_mode {
    use super::*;

    #[test]
    fn is_object_data_word_16() {
        same_iff(
            "self",
            "",
            "",
            "self.light_mode = 1; if self.light_mode == 1 { self.n = 2; }",
            "self.data[16] = 1; if self.data[16] == 1 { self.n = 2; }",
        );
        same_iff(
            "handle",
            "",
            "",
            "for o in lot.objects() { if o.light_mode == 1 { self.n += 1; } }",
            "for o in lot.objects() { if o.data[16] == 1 { self.n += 1; } }",
        );
    }
}

mod self_binding {
    use super::*;

    #[test]
    fn self_cannot_be_bound() {
        const NEEDLE: &str = "'self' always names the running object";
        for body in [
            "let self = sim.id; self.n = 1;",
            "let self: i16 = 1;",
            "for self in lot.objects() { temp[0] = 1; }",
            "if let Some(self) = globals::find_companion() { temp[0] = 1; }",
            "let Some(self) = globals::find_companion() else { return true; };",
            "const self = 7; temp[2] = self;",
        ] {
            expect_err(&format!("{GLOBALS}\n{}", obj("", "", "", body)), NEEDLE);
        }
        // A constant of the object or the file.
        expect_err(&obj("", "const self = 3;", "", ""), NEEDLE);
        expect_err(&format!("const self = 3;\n{}", obj("", "", "", "")), NEEDLE);
        // A tuning parameter, which a const binding may yield.
        expect_err(&obj("", "const self: i16 = 3;", "", ""), NEEDLE);
        // Parameters: a Sim parameter, a helper's, a tree's.
        let src = r#"#[derive(Default)]
struct V24Probe {}

impl Object for V24Probe {
    const NAME: &str = "V2.4 Probe";
    const GUID: u32 = 0x7F40_02E0;
}

impl V24Probe {
    #[bhav] fn t(&mut self, self: &mut Sim) { }
}
"#;
        expect_err(src, NEEDLE);
        let src = r#"fn helper(self: i16) -> i16 { self }
#[derive(Default)]
struct V24Probe {}

impl Object for V24Probe {
    const NAME: &str = "V2.4 Probe";
    const GUID: u32 = 0x7F40_02E0;
}

impl V24Probe {
    #[bhav] fn t(&mut self) { temp[0] = helper(1); }
}
"#;
        expect_err(src, NEEDLE);
        let src = r#"#[derive(Default)]
struct V24Probe {}

impl Object for V24Probe {
    const NAME: &str = "V2.4 Probe";
    const GUID: u32 = 0x7F40_02E0;
}

impl V24Probe {
    #[bhav] fn t(&mut self, self: i16) { }
}
"#;
        expect_err(src, NEEDLE);
    }
}

mod option_alias {
    use super::*;

    #[test]
    fn a_binding_reads_its_temp_in_place() {
        // `let .. else`: reads after other statements and in a condition, no frame word.
        same_iff(
            "let else",
            GLOBALS,
            "",
            "let Some(k) = globals::take_elapsed_periods(20) else { return true; };
             sim.person[28] -= k;
             self.n = 3;
             if k > 2 { self.n = k; }",
            "if !globals::take_elapsed_periods(20) { return true; }
             sim.person[28] -= temp[0];
             self.n = 3;
             if temp[0] > 2 { self.n = temp[0]; }",
        );
        // `if let`, with a write to another temp between the reads.
        same_iff(
            "if let",
            GLOBALS,
            "",
            "if let Some(k) = globals::take_elapsed_periods(20) {
                 sim.person[28] -= k;
                 temp[1] = 4;
                 self.n = k;
             }",
            "if globals::take_elapsed_periods(20) {
                 sim.person[28] -= temp[0];
                 temp[1] = 4;
                 self.n = temp[0];
             }",
        );
        // A loop that writes no temp may read it.
        same_iff(
            "loop",
            GLOBALS,
            "",
            "let Some(k) = globals::take_elapsed_periods(20) else { return true; };
             while self.n < k { self.n += 1; }",
            "if !globals::take_elapsed_periods(20) { return true; }
             while self.n < temp[0] { self.n += 1; }",
        );
        // A fixed frame with no locals holds it.
        let src = format!(
            "{GLOBALS}\n{}",
            obj(
                "",
                "",
                ", args = 0, locals = 0, format = 0x8002",
                "let Some(k) = globals::take_elapsed_periods(20) else { return true; };
                 sim.person[28] -= k;",
            )
        );
        assert_eq!(compile_object(&src).behaviors[&4200].locals, 0);
    }

    #[test]
    fn a_discarded_branch_leaves_no_alias() {
        // A folded-away branch is lowered only to check it, and its fresh names come again: its
        // option binding must not make a later hand-written copy of the same name go.
        same_iff(
            "discarded",
            GLOBALS,
            "",
            "if false {
                 if let Some(k) = globals::take_elapsed_periods(20) { self.n = k; }
             }
             let k = temp[0];
             self.n = k;
             self.n += k;",
            "let k = temp[0];
             self.n = k;
             self.n += k;",
        );
    }

    #[test]
    fn a_binding_the_temp_may_change_under_keeps_its_local() {
        // Each `after` may write temp[0] between two reads, or writes the binding: the binding
        // keeps its local, exactly as if it were copied to a named local by hand.
        for (case, after) in [
            ("call", "globals::idle_ticks(1)?;"),
            ("temp write", "temp[0] = 5;"),
            ("binding write", "k += 1;"),
            (
                "loop with a call",
                "while self.n < 3 { globals::idle_ticks(1)?; self.n += 1; }",
            ),
            ("raw temp write", "raw { temp[0] := 1; }"),
        ] {
            let aliased = format!(
                "let Some(k) = globals::take_elapsed_periods(20) else {{ return true; }};
                 self.n = k; {after} sim.person[28] -= k;"
            );
            let local = format!(
                "if !globals::take_elapsed_periods(20) {{ return true; }}
                 let mut k = temp[0]; self.n = k; {after} sim.person[28] -= k;"
            );
            same_iff(case, GLOBALS, "", &aliased, &local);
            let src = format!("{GLOBALS}\n{}", obj("", "", "", &aliased));
            let tree = tree_lines(&air(&src), "t");
            assert!(
                tree.iter()
                    .any(|l| l.contains("= temp[0];") && l.starts_with("let ")),
                "{case}: {tree:#?}"
            );
        }
        // A read inside a loop that calls: a later turn would see the call's write.
        let src = format!(
            "{GLOBALS}\n{}",
            obj(
                "",
                "",
                "",
                "let Some(k) = globals::take_elapsed_periods(20) else { return true; };
                 while self.n < k { globals::idle_ticks(1)?; self.n += 1; }",
            )
        );
        let tree = tree_lines(&air(&src), "t");
        assert!(
            tree.iter()
                .any(|l| l.starts_with("let ") && l.ends_with("= temp[0];")),
            "{tree:#?}"
        );
    }
}

/// Review round 1: the alias drops a node and a frame word, so it runs only where neither is
/// observable, as a call's in-place staging does (`copy_staging`).
mod option_alias_observability {
    use super::*;

    const BODY: &str = "let Some(k) = globals::take_elapsed_periods(20) else { return true; };
             self.n = k; self.m = k;";
    const MANUAL: &str = "if !globals::take_elapsed_periods(20) { return true; }
             let k = temp[0]; self.n = k; self.m = k;";

    type Node = (u16, u8, u8, [u8; 8]);

    fn nodes(c: &CompiledObject, id: u16) -> (Vec<Node>, u16) {
        let t = &c.behaviors[&id];
        let n = t
            .instructions
            .iter()
            .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
            .collect();
        (n, t.locals)
    }

    fn object(members: &str) -> String {
        object_with("", members)
    }

    /// [`object`] with the lifecycle hooks `hooks` in its `impl Object for` block.
    fn object_with(hooks: &str, members: &str) -> String {
        format!(
            "{GLOBALS}\n#[derive(Default)]\nstruct V24Probe {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Object for V24Probe {{\n    const NAME: &str = \"V2.4 Probe\";\n    const GUID: u32 = 0x7F40_02E0;\n{hooks}\n}}\n\nimpl V24Probe {{\n{members}\n}}\n"
        )
    }

    #[test]
    fn an_indexed_tree_keeps_its_copy() {
        // A kind-4 tree is entered at a numbered node: dropping the copy would move them.
        let c = compile_object(&object(&format!(
            "    #[bhav(id = 4200, kind = 4)] fn a(&mut self, entry: i16) -> bool {{ {BODY} return true; }}\n    #[bhav(id = 4201, kind = 4)] fn b(&mut self, entry: i16) -> bool {{ {MANUAL} return true; }}"
        )));
        assert_eq!(nodes(&c, 4200), nodes(&c, 4201));
    }

    #[test]
    fn a_bottom_frame_keeps_its_only_word() {
        // Create Object writes word 0 of a new object's bottom frame.
        let c = compile_object(&object_with(
            &format!("    fn run(&mut self) -> bool {{ {BODY} return true; }}"),
            "",
        ));
        let main = c
            .behaviors
            .values()
            .find(|t| t.label == "Main")
            .expect("main");
        assert_eq!(main.locals, 1);
    }

    #[test]
    fn a_frame_word_another_tree_reads_stays() {
        // `observe` reads the frame word `seed` left, which `produce`'s copy overwrites.
        let members = |produce: &str| {
            format!(
                "    #[bhav(id = 4200)] fn produce(&mut self, x: i16) -> bool {{ {produce} return true; }}\n    #[bhav(id = 4201, locals = 1)] fn observe(&mut self, x: i16) {{ temp[7] = local[0]; }}\n    #[bhav(id = 4202, locals = 1)] fn seed(&mut self, x: i16) {{ raw {{ local[0] := param[0]; }} }}"
            )
        };
        let run = "    fn run(&mut self) { self.seed(7); self.produce(1); self.observe(1); }";
        let a = compile_object(&object_with(run, &members(BODY)));
        let b = compile_object(&object_with(run, &members(MANUAL)));
        assert_eq!(nodes(&a, 4200), nodes(&b, 4200));
        assert_eq!(nodes(&a, 4200).1, 1);
    }

    #[test]
    fn text_that_names_frame_words_keeps_the_copy() {
        // A sibling tree's dialog may show a word this tree's frame left behind.
        let members = |produce: &str| {
            format!(
                "    #[bhav(id = 4200)] fn produce(&mut self, x: i16) -> bool {{ {produce} return true; }}\n    #[bhav(id = 4201)] fn show(&mut self, x: i16) {{ Dialog::ok(\"T\", \"Value: $Local:0\").show(); }}"
            )
        };
        let a = compile_object(&object(&members(BODY)));
        let b = compile_object(&object(&members(MANUAL)));
        assert_eq!(nodes(&a, 4200), nodes(&b, 4200));
        assert_eq!(nodes(&a, 4200).1, 1);
    }

    #[test]
    fn an_unproven_inline_call_keeps_the_copy() {
        // The tagged declaration is narrow, but another of the ID is wide: the call may read
        // the nodes after it.
        let src = |body: &str| {
            format!(
                r#"extern "ProbeGlobals" mod probe {{ #[id(8201)] #[ret(temp = 0)] fn pick(a: i16) -> Option<i16>; }}
#[derive(Default)]
struct V24Probe {{
    n: i16,
    m: i16,
}}

impl Object for V24Probe {{
    const NAME: &str = "V2.4 Probe";
    const GUID: u32 = 0x7F40_02E0;
    const SEMI_GLOBAL: &str = "ProbeGlobals";
}}

impl V24Probe {{
    extern mod loose {{ #[id(8201)] fn w(a: i16, b: i16, c: i16, d: i16, e: i16, f: i16, g: i16) -> Result; }}
    #[bhav(id = 4200)] fn t(&mut self, sim: &mut Sim) -> bool {{ {body} return true; }}
}}
"#
            )
        };
        let a = compile_object(&src(
            "let Some(k) = probe::pick(1) else { return true; }; self.m = k; self.n = k;",
        ));
        let b = compile_object(&src(
            "if !probe::pick(1) { return true; } let k = temp[0]; self.m = k; self.n = k;",
        ));
        assert_eq!(nodes(&a, 4200), nodes(&b, 4200));
    }
}

mod semi_global {
    use super::*;

    /// The object's `GLOB` chunk: (id, flags, payload).
    fn glob(c: &CompiledObject) -> Option<(u16, u16, Vec<u8>)> {
        let iff = Iff::parse(c.iff_bytes.clone()).expect("iff");
        iff.chunks
            .iter()
            .find(|ch| &ch.tag == b"GLOB")
            .map(|ch| (ch.id, ch.flags, iff.bytes[ch.payload.clone()].to_vec()))
    }

    #[test]
    fn the_link_is_a_glob_chunk() {
        let src = obj("const SEMI_GLOBAL: &str = \"Probe Globals_2\";", "", "", "");
        let (id, flags, data) = glob(&compile_object(&src)).expect("GLOB chunk");
        assert_eq!((id, flags), (128, IFF_CONVERTED_FLAG));
        assert_eq!(data, b"Probe Globals_2\0");
        assert_eq!(
            global_link(&data).expect("reads"),
            Some("Probe Globals_2".to_owned())
        );
        assert_eq!(glob(&compile_object(&obj("", "", "", ""))), None);
        // A name of 47 characters is the longest; a first character below '0' would read as a
        // length prefix.
        let long = "A".repeat(47);
        let (_, _, data) = glob(&compile_object(&obj(
            &format!("const SEMI_GLOBAL: &str = \"{long}\";"),
            "",
            "",
            "",
        )))
        .expect("GLOB chunk");
        assert_eq!(global_link(&data).expect("reads"), Some(long.clone()));
        for bad in [
            String::new(),
            " Lead".to_owned(),
            "-Lead".to_owned(),
            "Dotted.iff".to_owned(),
            format!("{long}A"),
        ] {
            expect_err(
                &obj(&format!("const SEMI_GLOBAL: &str = \"{bad}\";"), "", "", ""),
                "semi-global library name",
            );
        }
    }

    #[test]
    fn link_and_library_blocks_format_idempotently() {
        let src = "extern \"ProbeGlobals\" mod probe {\n    #[id(8201)] fn narrow(a: i16) -> Result;\n}\n\n#[derive(Default)]\nstruct V24Probe {}\n\nimpl Object for V24Probe {\n    const NAME: &str = \"V2.4 Probe\";\n    const GUID: u32 = 0x7F40_02E0;\n    const SEMI_GLOBAL: &str = \"ProbeGlobals\";\n}\n";
        let once = format_v2_source(src).expect("formats");
        assert!(is_v2_formatted(&once).expect("formats"), "{once}");
        assert!(
            once.contains("extern \"ProbeGlobals\" mod probe {"),
            "{once}"
        );
        assert!(
            once.contains("    const SEMI_GLOBAL: &str = \"ProbeGlobals\";"),
            "{once}"
        );
    }

    const PROBE_LIB: &str = r#"extern "ProbeGlobals" mod probe {
    #[id(8201)] fn narrow(a: i16) -> Result;
}"#;

    /// Tree `t` sharing tails around `call` (a statement).
    fn shared(head: &str, items: &str, call: &str) -> String {
        format!(
            "{PROBE_LIB}\n{}",
            obj(
                head,
                items,
                ", share_tails",
                &format!(
                    "{call} if self.n > 0 {{ self.n = 1; return true; }} self.n = 1; return true;"
                ),
            )
        )
    }

    #[test]
    fn a_library_declaration_proves_its_tree_narrow_for_linked_objects() {
        let linked = shared(
            "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
            "",
            "probe::narrow(1)?;",
        );
        let header = tree_lines(&air(&linked), "t").remove(0);
        assert!(header.contains("narrow_callees: [8201]"), "{header}");
        compile_object(&linked);
        // The engine matches the link ignoring case.
        compile_object(&shared(
            "const SEMI_GLOBAL: &str = \"PROBEGLOBALS\";",
            "",
            "probe::narrow(1)?;",
        ));
        // A raw inline call too.
        compile_object(&shared(
            "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
            "",
            "raw { call 8201(1, 0, 0, 0); }",
        ));
        // A narrow declaration another declaration of the same ID contradicts (of the library,
        // or with no library) stays refused.
        expect_err(
            &shared(
                "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                "extern \"ProbeGlobals\" mod again { #[id(8201)] fn w(a: i16, b: i16, c: i16, d: i16, e: i16) -> Result; }",
                "probe::narrow(1)?;",
            ),
            "has 'share_tails'",
        );
        expect_err(
            &shared(
                "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                "extern mod loose { #[id(8201)] fn w(a: i16, b: i16, c: i16, d: i16, e: i16) -> Result; }",
                "probe::narrow(1)?;",
            ),
            "whose tree id another declaration gives a wider frame",
        );
        // Another library's declaration of the ID is another tree, so it neither proves nor
        // contradicts; a declaration with no library proves nothing on its own.
        let other = r#"extern "OtherGlobals" mod other { #[id(8203)] fn w(a: i16, b: i16, c: i16, d: i16, e: i16) -> Result; }
extern mod loose { #[id(8203)] fn n(a: i16) -> Result; }"#;
        let src = format!(
            "{other}\n{}",
            obj(
                "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                "",
                ", share_tails",
                "loose::n(1)?; if self.n > 0 { self.n = 1; return true; } self.n = 1; return true;",
            )
        );
        expect_err(&src, "no 'extern \"Name\" mod' of that library declares it");
        // ... and does not veto a narrow declaration of the linked library.
        let src = format!(
            "{other}\n{PROBE_LIB}\n{}",
            obj(
                "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                "",
                ", share_tails",
                "probe::narrow(1)?; if self.n > 0 { self.n = 1; return true; } self.n = 1; return true;",
            )
        )
        .replace("8203", "8201");
        compile_object(&src);
    }

    #[test]
    fn a_library_block_is_only_for_its_linked_objects() {
        expect_err(
            &shared("", "", "probe::narrow(1)?;"),
            "extern mod 'probe' declares trees of semi-global library \"ProbeGlobals\", but this object links no library",
        );
        expect_err(
            &shared(
                "const SEMI_GLOBAL: &str = \"OtherGlobals\";",
                "",
                "probe::narrow(1)?;",
            ),
            "but this object links \"OtherGlobals\"",
        );
        // Global IDs are the same for every object, so a library block declares none.
        expect_err(
            &format!(
                "extern \"ProbeGlobals\" mod probe {{ #[id(280)] fn idle(t: i16) -> Result; }}\n{}",
                obj("", "", "", "")
            ),
            "is a global tree, the same for every object",
        );
        expect_err(
            &format!(
                "#[bcon]\nextern \"ProbeGlobals\" mod probe {{ }}\n{}",
                obj("", "", "", "")
            ),
            "only 'extern mod' takes a semi-global library",
        );
        // An object's block merges with the file's only when both name the same library.
        expect_err(
            &shared(
                "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
                "extern mod probe { #[id(8201)] fn narrow(a: i16) -> Result; }",
                "probe::narrow(1)?;",
            ),
            "is declared for",
        );
        compile_object(&shared(
            "const SEMI_GLOBAL: &str = \"ProbeGlobals\";",
            "extern \"probeglobals\" mod probe { #[id(8201)] fn narrow(a: i16) -> Result; }",
            "probe::narrow(1)?;",
        ));
    }
}

mod std_frames {
    use super::*;

    #[test]
    fn std_globals_frames_hold_without_the_import() {
        // A raw inline call to a global tree `std::globals` declares is narrow whether or not
        // the file imports it.
        let src = obj(
            "",
            "",
            ", share_tails",
            "raw { call 425(3, 0, 0, 0); } if self.n > 0 { self.n = 1; return true; } self.n = 1; return true;",
        );
        let header = tree_lines(&air(&src), "t").remove(0);
        assert!(header.contains("narrow_callees: [425]"), "{header}");
        compile_object(&src);
        // An ID it does not declare is still refused.
        let src = obj(
            "",
            "",
            ", share_tails",
            "raw { call 4000(3, 0, 0, 0); } if self.n > 0 { self.n = 1; return true; } self.n = 1; return true;",
        );
        expect_err(&src, "List 4000 in 'narrow_callees'");
    }

    #[test]
    fn the_new_std_globals_compile_as_declared() {
        // 334 answers (`-> bool`); 425 propagates its failure (`-> Result`).
        let uses = format!(
            "{GLOBALS}\nextern mod legacy {{ #[id(334)] fn c(a: i16, b: i16) -> bool; #[id(425)] fn r(a: i16) -> Result; }}"
        );
        same_iff(
            "334 and 425",
            &uses,
            "",
            "if !globals::charge_off_home_lot(20, 1) { return false; } globals::run_named_trees_until(3)?;",
            "if !legacy::c(20, 1) { return false; } legacy::r(3)?;",
        );
    }
}
