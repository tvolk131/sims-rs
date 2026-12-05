//! `#[bhav(kind = 4, no_trailing_return)]`: an indexed tree whose nodes are its body's alone,
//! without the `return true;` node v2 adds after a body that may fall off its end. All sources
//! and names are synthetic. See `docs/decisions/20261130-antics-indexed-tail-and-label-lint.md`.

use crate::v2_helpers::expect_err;
use sims_antics::compile_v2_source;
use sims_antics::v2::PackResolverConfig;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A synthetic object with `items` as members (`n` is attribute 0, `m` attribute 1).
fn object(items: &str) -> String {
    format!(
        "struct V29Indexed {{\n    n: i16,\n    m: i16,\n}}\n\nimpl Default for V29Indexed {{\n    fn default() -> Self {{\n        Self {{\n            n: 0,\n            m: 0,\n        }}\n    }}\n}}\n\nimpl Object for V29Indexed {{\n    const NAME: &str = \"V2.9 Indexed\";\n    const GUID: u32 = 0x7F40_0912;\n}}\n\nimpl V29Indexed {{\n{items}\n}}\n"
    )
}

/// Tree `id`'s nodes as `(opcode, operands, true exit, false exit)`.
type Node = (u16, [u8; 8], u8, u8);

fn nodes(src: &str, id: u16) -> Vec<Node> {
    compile_v2_source("v29k.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("must compile: {e}\n{src}"))
        .behaviors
        .remove(&id)
        .unwrap_or_else(|| panic!("no tree {id}"))
        .instructions
        .into_iter()
        .map(|n| (n.opcode, n.operands, n.on_true, n.on_false))
        .collect()
}

/// The `.air` of tree `id` (its lines up to the closing brace).
fn tree_air(src: &str, id: u16) -> String {
    let all = sims_antics::v2::expand_v2_source_to_objects(
        "v29k.antics",
        src,
        &PackResolverConfig::default(),
    )
    .unwrap_or_else(|e| panic!("must expand: {e}\n{src}"))
    .remove(0)
    .air_source;
    let start = all
        .find(&format!("tree {id} "))
        .unwrap_or_else(|| panic!("no tree {id} in\n{all}"));
    let body = &all[start..];
    body[..body.find("\n}").map_or(body.len(), |e| e + 2)].to_owned()
}

/// A three-node indexed tree, each node storing its own number plus one into `n`, with
/// `extra` added to its `#[bhav(..)]`.
fn three_nodes(extra: &str) -> String {
    format!(
        "    #[bhav(id = 4200, kind = 4{extra})]\n    fn pick(&mut self) {{\n        raw {{\n            @n0:\n            expr(my.attr[0] := 1) -> true: true, false: error;\n            @n1:\n            expr(my.attr[0] := 2) -> true: true, false: error;\n            @n2:\n            expr(my.attr[0] := 3) -> true: true, false: error;\n        }}\n    }}"
    )
}

mod air {
    use super::*;

    /// The flag leaves out the node after a `raw` body; the body's own nodes are unchanged.
    #[test]
    fn the_flag_leaves_the_raw_body_as_the_trees_nodes() {
        let plain = nodes(&object(&three_nodes("")), 4200);
        let bare = nodes(&object(&three_nodes(", no_trailing_return")), 4200);
        assert_eq!(plain.len(), 4, "{plain:?}");
        assert_eq!(bare.len(), 3, "{bare:?}");
        assert_eq!(&plain[..3], &bare[..]);
        // v2 writes the same `.air` body, and the header asks the backend to leave the
        // final `return true;` out.
        let air = tree_air(&object(&three_nodes(", no_trailing_return")), 4200);
        assert!(air.contains("kind: 4, no_trailing_return: true"), "{air}");
        assert!(air.trim_end().ends_with("return true;\n}"), "{air}");
        assert_eq!(
            air.replace(", no_trailing_return: true", ""),
            tree_air(&object(&three_nodes("")), 4200)
        );
    }

    /// Whatever else the body holds (labels, a Sim, foreign cells, calls), the flagged tree is
    /// the plain tree less its last node: every entry before it runs the same nodes.
    #[test]
    fn the_flagged_tree_is_the_plain_tree_less_its_last_node() {
        let bodies = [
            "fn f(&mut self) { raw { @top: expr(my.attr[1] := 1) -> true: @next, false: error; @next: expr(my.attr[0] := 2) -> true: true, false: @top; } }",
            "    fn f(&mut self, sim: &mut Sim, other: ObjectId) {\n        other.attr[0] = 4;\n        raw { @a: expr(my.attr[0] := 1) -> true: true, false: error; }\n    }",
            "fn f(&mut self) { self.n = 4; if self.m == 1 { self.n = 5; } raw { @a: expr(my.attr[1] := 3) -> true: false, false: error; } }",
            "fn f(&mut self, k: i16) { self.n = k; raw { @a: expr(my.attr[0] := 1) -> true: @b, false: @b; @b: expr(my.attr[1] := 2) -> true: true, false: true; } }",
        ];
        for body in bodies {
            let plain = nodes(
                &object(&format!("    #[bhav(id = 4200, kind = 4)] {body}")),
                4200,
            );
            let bare = nodes(
                &object(&format!(
                    "    #[bhav(id = 4200, kind = 4, no_trailing_return)] {body}"
                )),
                4200,
            );
            assert_eq!(bare.len() + 1, plain.len(), "{body}\n{plain:?}\n{bare:?}");
            assert_eq!(&plain[..bare.len()], &bare[..], "{body}");
            assert!(
                bare.iter()
                    .all(|n| usize::from(n.2) != bare.len() && usize::from(n.3) != bare.len()),
                "{body}: {bare:?}"
            );
        }
    }

    /// A body that always returns has no trailing node to leave out: the flag changes nothing.
    #[test]
    fn a_body_that_always_returns_is_unchanged() {
        for body in [
            "fn f(&mut self) -> bool { if self.m == 1 { self.n = 1; return false; } self.n = 2; return true; }",
            "fn f(&mut self) -> bool { defer { self.m = 1; } self.n = 2; return true; }",
            // The passes fold these to a body that always returns and drop the `return true;`
            // v2 adds (or leave it with no node of its own): the flag goes nowhere.
            "fn f(&mut self) -> bool { if true { self.n = 3; return false; } return true; }",
            "fn f(&mut self) -> bool { while 1 == 1 { self.n = 3; return false; } return true; }",
        ] {
            assert_eq!(
                nodes(
                    &object(&format!(
                        "    #[bhav(id = 4200, kind = 4, no_trailing_return)] {body}"
                    )),
                    4200
                ),
                nodes(
                    &object(&format!("    #[bhav(id = 4200, kind = 4)] {body}")),
                    4200
                ),
                "{body}"
            );
        }
    }

    /// The `.air` header field: only on an indexed tree whose body ends in `return true;`.
    #[test]
    fn the_air_field_checks_its_tree() {
        let air = |header: &str, body: &str| {
            sims_antics::compile_air(&format!("tree 4200 \"T\" ({header}) {{\n{body}\n}}\n"))
        };
        let ok = air(
            "kind: 4, no_trailing_return: true",
            "@a:\nshow_string(table: 300, index: 1) -> true: true, false: error;\nreturn true;",
        )
        .unwrap_or_else(|e| panic!("must compile: {e}"));
        assert_eq!(ok.behaviors[&4200].instructions.len(), 1);
        for (header, body, needle) in [
            (
                "no_trailing_return: true",
                "@a:\nshow_string(table: 300, index: 1) -> true: true, false: error;\nreturn true;",
                "only an indexed tree (kind 4) takes",
            ),
            (
                "kind: 4, no_trailing_return: true",
                "@a:\nshow_string(table: 300, index: 1) -> true: true, false: error;\nreturn false;",
                "does not end in 'return true;'",
            ),
            (
                "kind: 4, no_trailing_return: true",
                "@a:\nshow_string(table: 300, index: 1);\nreturn true;",
                "can run on into the final 'return true;'",
            ),
        ] {
            let err = air(header, body).expect_err(body);
            assert!(err.message.contains(needle), "{needle}: {err}");
        }
    }
}

mod refusals {
    use super::*;

    #[test]
    fn only_an_indexed_tree_takes_the_flag() {
        for header in ["id = 4200", "id = 4200, kind = 2"] {
            expect_err(
                &object(&format!(
                    "    #[bhav({header}, no_trailing_return)] fn f(&mut self) {{ self.n = 1; }}"
                )),
                "only an indexed tree ('kind = 4') takes it",
            );
        }
        // An inline helper has no header to take it. v3.0's parser refuses the attribute on an
        // inline method with its generic "takes only '#[inline]'" message; this hint is the
        // retired object form's, so it is checked in that form, in the legacy scope.
        let _legacy = sims_antics::v2::legacy_syntax_scope();
        expect_err(
            "object \"V2.9 Indexed\" {\n    guid: 0x7F40_0912;\n    state n: i16;\n    state m: i16;\n    #[frame(kind = 4, no_trailing_return)] fn f(&mut self) { self.n = 1; }\n    #[bhav(id = 4201)] fn g(&mut self) { self.f(); }\n}\n",
            "'#[frame]' describes a BHAV chunk",
        );
    }

    #[test]
    fn an_empty_tree_or_body_is_refused() {
        expect_err(
            &object(
                "    #[bhav(id = 4200, kind = 4, empty, no_trailing_return)] fn f(&mut self) {}",
            ),
            "an 'empty' tree has no nodes to end",
        );
        expect_err(
            &object("    #[bhav(id = 4200, kind = 4, no_trailing_return)] fn f(&mut self) {}"),
            "its body has no nodes",
        );
    }

    /// Anything that could reach the left-out node is refused: a body that may fall off its
    /// end (including a body that builds no node, and a `defer` the end runs), and a raw
    /// branch byte naming its number.
    #[test]
    fn anything_that_reaches_the_left_out_node_is_refused() {
        const RUNS_ON: &str = "can run on into the final 'return true;'";
        for body in [
            "fn f(&mut self) { self.n = 4; }",
            "fn f(&mut self) -> bool { self.n = 4; if self.m == 1 { return false; } }",
            "fn f(&mut self) { defer { self.m = 1; } self.n = 2; }",
            "fn f(&mut self) { raw { @a: expr(my.attr[0] := 1); } }",
        ] {
            expect_err(
                &object(&format!(
                    "    #[bhav(id = 4200, kind = 4, no_trailing_return)] {body}"
                )),
                RUNS_ON,
            );
        }
        // A body with no node of its own.
        for body in [
            "fn f(&mut self) { if false { self.n = 1; } }",
            "fn f(&mut self) { let x: i16; }",
        ] {
            expect_err(
                &object(&format!(
                    "    #[bhav(id = 4200, kind = 4, no_trailing_return)] {body}"
                )),
                "its body builds no node but the final 'return true;'",
            );
        }
        // A branch naming the left-out node, however it is spelled.
        for target in ["raw(0x01)", "@end"] {
            expect_err(
                &object(&format!(
                    "    #[bhav(id = 4200, kind = 4, no_trailing_return)] fn f(&mut self) {{ raw {{ @a: expr(my.attr[0] := 1) -> true: {target}, false: error; @end: }} }}"
                )),
                "node 0 branches to node 1, the final 'return true;' it leaves out",
            );
        }
    }

    /// A callee whose frame holds more than four arguments reads the rest from the nodes after
    /// the call, so it could read the left-out node's bytes.
    #[test]
    fn an_inline_call_to_a_wide_callee_is_refused() {
        expect_err(
            &object(
                "    #[bhav(id = 4201, args = 5)] fn wide(&mut self) { raw { my.attr[0] := param[4]; } }\n    #[bhav(id = 4200, kind = 4, no_trailing_return)] fn f(&mut self) { raw { call 4201(0) -> true: true, false: false; } }",
            ),
            "'no_trailing_return' leaves out",
        );
        // A narrow callee reads nothing past the call.
        let narrow = "    #[bhav(id = 4201, args = 1)] fn narrow(&mut self) { raw { my.attr[0] := param[0]; } }";
        let plain = nodes(
            &object(&format!(
                "{narrow}\n    #[bhav(id = 4200, kind = 4)] fn f(&mut self) {{ raw {{ call 4201(0) -> true: true, false: false; }} }}"
            )),
            4200,
        );
        let bare = nodes(
            &object(&format!(
                "{narrow}\n    #[bhav(id = 4200, kind = 4, no_trailing_return)] fn f(&mut self) {{ raw {{ call 4201(0) -> true: true, false: false; }} }}"
            )),
            4200,
        );
        assert_eq!(&plain[..plain.len() - 1], &bare[..]);
    }

    #[test]
    fn a_lifecycle_tree_is_refused() {
        // The lifecycle hook is a member of the object's `impl Object for` block.
        let src = object("").replace(
            "    const GUID: u32 = 0x7F40_0912;\n",
            "    const GUID: u32 = 0x7F40_0912;\n    #[frame(kind = 4, no_trailing_return)]\n    fn run(&mut self) { self.n = 1; }\n",
        );
        expect_err(
            &src,
            "'no_trailing_return' is only allowed on a standalone '#[bhav] fn'",
        );
    }

    #[test]
    fn a_duplicate_or_a_value_is_refused() {
        expect_err(
            &object(
                "    #[bhav(id = 4200, kind = 4, no_trailing_return, no_trailing_return)] fn f(&mut self) { self.n = 1; }",
            ),
            "duplicate header field 'no_trailing_return'",
        );
        expect_err(
            &object(
                "    #[bhav(id = 4200, kind = 4, no_trailing_return = 1)] fn f(&mut self) { self.n = 1; }",
            ),
            "'no_trailing_return' takes no value",
        );
    }
}

/// `sims-vm` runs: each entry runs the node it names, and one past the last node is clamped
/// onto the body's last node, not onto an appended `return true;`.
mod vm {
    use super::*;

    /// A scratch directory for this process under the build's temp folder.
    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("v2-9-indexed-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    /// Runs `sims-antics test` on `object` with the spec `cases`, on a fresh lot per case.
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

    /// One synchronous run of `tree` entered with `entry`, expecting `n` afterwards.
    fn case(tree: &str, entry: i16, n: i16) -> String {
        format!(
            "[[test]]\nname = \"{tree} at {entry}\"\ntree = \"{tree}\"\nme = \"object\"\nparams = [{entry}]\ngiven = {{ attrs = {{ n = 0, m = 0 }} }}\nexpect = {{ result = true, attrs = {{ n = {n} }} }}\n\n"
        )
    }

    #[test]
    fn each_entry_runs_its_node_and_past_the_end_runs_the_last() {
        let cases: String = [(0, 1), (1, 2), (2, 3), (3, 3), (40, 3)]
            .iter()
            .map(|&(entry, n)| case("pick", entry, n))
            .collect();
        run_specs(
            "bare",
            &object(&three_nodes(", no_trailing_return")),
            &cases,
        );
    }

    /// Without the flag, an entry past the body lands on the appended `return true;`, which
    /// stores nothing: the node the flag leaves out.
    #[test]
    fn without_the_flag_past_the_end_runs_the_appended_return() {
        let cases: String = [(2, 3), (3, 0), (40, 0)]
            .iter()
            .map(|&(entry, n)| case("pick", entry, n))
            .collect();
        run_specs("plain", &object(&three_nodes("")), &cases);
    }

    /// A caller passes the entry in `temp[0]` (`pick(temps)`), as the original's callers do.
    #[test]
    fn a_call_through_temps_enters_at_temp_0() {
        let src = object(&format!(
            "{}\n    #[bhav(id = 4201)] fn caller(&mut self, k: i16) {{ temp[0] = k; self.pick(temps); self.m = 9; }}",
            three_nodes(", no_trailing_return")
        ));
        let cases: String = [(0, 1), (1, 2), (2, 3), (7, 3)]
            .iter()
            .map(|&(entry, n)| {
                format!(
                    "[[test]]\nname = \"caller at {entry}\"\ntree = \"caller\"\nme = \"object\"\nparams = [{entry}]\ngiven = {{ attrs = {{ n = 0, m = 0 }} }}\nexpect = {{ result = true, attrs = {{ n = {n}, m = 9 }} }}\n\n"
                )
            })
            .collect();
        run_specs("caller", &src, &cases);
    }
}

/// The lifter writes the flag on an indexed tree whose raw body lets it build, and leaves it
/// off where the build would refuse it.
mod lift {
    use super::*;
    use sims_antics::v2::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
    use sims_formats::iff::{ChunkData, Iff, write as write_iff};

    /// `source` built, with tree 4200's chunk replaced by `edit` of it.
    fn built(source: &str, edit: impl Fn(&mut sims_antics::ir::BhavChunk)) -> Iff {
        let object = compile_v2_source("v29k.antics", source, &PackResolverConfig::default())
            .unwrap_or_else(|e| panic!("{e}\n{source}"));
        let mut chunk = object.behaviors[&4200].clone();
        edit(&mut chunk);
        let iff = Iff::parse(object.iff_bytes).expect("parse IFF");
        let chunks: Vec<ChunkData> = iff
            .chunks
            .iter()
            .map(|c| ChunkData {
                tag: c.tag,
                id: c.id,
                flags: c.flags,
                label: c.label.clone(),
                data: if &c.tag == b"BHAV" && c.id == 4200 {
                    sims_antics::encode::encode_bhav(&chunk).expect("encode")
                } else {
                    iff.data(c).to_vec()
                },
            })
            .collect();
        Iff::parse(write_iff(&chunks).expect("write IFF")).expect("parse IFF")
    }

    fn lift(iff: &Iff) -> sims_antics::v2::DecompileV2Report {
        let report = decompile_iff_to_v2_report(iff, &DecompileV2Options::default()).expect("lift");
        assert!(report.compiled, "{}", report.source);
        report
    }

    fn check(report: &sims_antics::v2::DecompileV2Report) -> &TreeCheck {
        &report
            .trees
            .iter()
            .find(|t| t.id == 4200)
            .unwrap_or_else(|| panic!("no tree 4200: {}", report.source))
            .check
    }

    /// An indexed tree with no node after its body lifts with the flag, to the same bytes.
    #[test]
    fn an_indexed_tree_lifts_identical_with_the_flag() {
        let report = lift(&built(
            &object(&three_nodes(", no_trailing_return")),
            |_| {},
        ));
        assert!(
            report.source.contains("kind = 4, no_trailing_return"),
            "{}",
            report.source
        );
        assert!(
            matches!(check(&report), TreeCheck::Identical),
            "{:?}\n{}",
            check(&report),
            report.source
        );
    }

    /// A branch byte naming the node after the last would name the left-out node: the
    /// lifter writes the tree without the flag rather than lose it.
    #[test]
    fn an_edge_past_the_last_node_keeps_the_flag_off() {
        let iff = built(&object(&three_nodes(", no_trailing_return")), |c| {
            c.instructions[0].on_false = 3;
        });
        let report = lift(&iff);
        assert!(
            !report.source.contains("no_trailing_return"),
            "{}",
            report.source
        );
        assert!(report.source.contains("fn pick"), "{}", report.source);
    }
}
