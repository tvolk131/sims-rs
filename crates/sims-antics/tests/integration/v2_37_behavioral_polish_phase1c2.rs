//! Integration tests for v2.37 (Phase 1C-2 behavioral polish): `for event in Anim::..`
//! with `manual_anim_loop`, the object-iterator combinators `.find` / `.any` / `.take` with
//! `manual_any`, and void `fn`s for always-`true` private trees with `prefer_void_fn`.
//!
//! Every object, identifier and GUID (`0x7E37_xxxx`) here is synthetic.

use crate::v2_helpers::{compile_bytes, compile_err, of};
use sims_antics::v2::decompile::{DecompileV2Options, TreeCheck, decompile_iff_to_v2_report};
use sims_antics::v2::fmt::{format_v2_source, is_v2_formatted};
use sims_antics::v2::lint::{
    ALWAYS_RETURNS_CONST, LintDiagnostic, MANUAL_ANIM_LOOP, MANUAL_ANY, PREFER_VOID_FN,
    apply_fix_plan,
};
use sims_formats::iff::Iff;

/// An object holding `items`.
fn object(items: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct SynthLantern {{\n    lit: i16,\n}}\n\nimpl Object for SynthLantern {{\n    const NAME: &str = \"Synth Lantern\";\n    const GUID: u32 = 0x7E37_0001;\n    const PRICE: u16 = 10;\n}}\n\nimpl SynthLantern {{\n{items}}}\n"
    )
}

/// The lot context a tree running `body` declares: `lot: &Lot` where `body` reads the lot.
fn lot_context(body: &str) -> &'static str {
    if ["lot.", "objects_by_guid(", "SetToNext"]
        .iter()
        .any(|read| body.contains(read))
    {
        ", lot: &Lot"
    } else {
        ""
    }
}

/// `act` (tree 4300, `-> bool`) holding `body`.
fn act(body: &str) -> String {
    let lot = lot_context(body);
    object(&format!(
        "    #[bhav(id = 4300)]\n    fn act(&mut self{lot}) -> bool {{\n{body}    }}\n"
    ))
}

/// `src` with every `rule` fix applied; the fixed text builds the bytes `src` does, and is
/// formatted and lint clean of `rule`.
fn fixed(src: &str, rule: &str) -> (Vec<LintDiagnostic>, String) {
    let found = of(src, rule);
    let fixes: Vec<_> = found.iter().filter_map(|d| d.fix.as_ref()).collect();
    assert_eq!(fixes.len(), found.len(), "{found:#?}");
    let out = apply_fix_plan(src, &fixes).expect("apply").source;
    assert_eq!(compile_bytes(&out), compile_bytes(src), "{out}");
    assert!(is_v2_formatted(&out).expect("fmt"), "{out}");
    assert!(of(&out, rule).is_empty(), "{out}");
    (found, out)
}

/// Lifts `src`'s object (behavioral or strict): every tree proven, the text formatted.
fn lift(src: &str, behavioral: bool) -> String {
    let iff = Iff::parse(compile_bytes(src)).expect("parse IFF");
    let options = DecompileV2Options {
        behavioral,
        ..DecompileV2Options::default()
    };
    let report = decompile_iff_to_v2_report(&iff, &options).expect("lift");
    assert!(report.compiled, "{}", report.source);
    assert!(
        report
            .trees
            .iter()
            .all(|t| matches!(t.check, TreeCheck::Identical | TreeCheck::Equivalent)),
        "{:?}\n{}",
        report.trees,
        report.source
    );
    assert!(
        is_v2_formatted(&report.source).expect("fmt"),
        "{}",
        report.source
    );
    report.source
}

// --- item 1: `for event in Anim::..` --------------------------------------------------------

#[test]
fn an_anim_for_loop_builds_the_step_loop() {
    let step = act(
        "        let mut ev: i16;\n        while !Anim::new(9).events(1).step(&mut ev) {\n            match ev {\n                0 => temp[1] = 1,\n                1 => continue,\n                _ => {}\n            }\n        }\n        true\n",
    );
    let for_loop = act(
        "        for event in Anim::new(9).events(1) {\n            match event {\n                0 => temp[1] = 1,\n                1 => continue,\n                _ => {}\n            }\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&for_loop), compile_bytes(&step));
    // `.play_events` still takes its closure. The subject is the retired spelling, which builds
    // in the legacy scope.
    let _legacy = sims_antics::v2::legacy_syntax_scope();
    compile_bytes(&act(
        "        Anim::new(3).play_events(|e| {\n            temp[0] = e;\n        });\n        true\n",
    ));
}

#[test]
fn an_anim_for_loop_without_events_names_where_they_go() {
    assert_eq!(
        compile_bytes(&act(
            "        for _ in Anim::new(4).ignore_events() {\n            temp[0] += 1;\n        }\n        true\n"
        )),
        compile_bytes(&act(
            "        while !Anim::new(4).ignore_events().step() {\n            temp[0] += 1;\n        }\n        true\n"
        )),
    );
    let err = compile_err(&act(
        "        for _ in Anim::new(4) {\n            temp[0] += 1;\n        }\n        true\n",
    ));
    assert!(err.contains("'.ignore_events()'"), "{err}");
    let err = compile_err(&act(
        "        for event in Anim::new(4).events(event) {\n            temp[0] = event;\n        }\n        true\n",
    ));
    assert!(
        err.contains("name its own event 'event', which is no local"),
        "{err}"
    );
}

#[test]
fn manual_anim_loop_writes_the_for_loop_and_drops_the_let() {
    let src = act(
        "        let mut ev: i16;\n        while !Anim::new(9).step(&mut ev) {\n            temp[2] = ev;\n        }\n        true\n",
    );
    let (found, out) = fixed(&src, MANUAL_ANIM_LOOP);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        out.contains("for event in Anim::new(9) {\n            temp[2] = event;"),
        "{out}"
    );
    assert!(!out.contains("let mut ev"), "{out}");
    // `ignore_events`: the loop binds nothing.
    let src = act(
        "        while !Anim::new(4).ignore_events().step() {\n            temp[0] += 1;\n        }\n        true\n",
    );
    let (_, out) = fixed(&src, MANUAL_ANIM_LOOP);
    assert!(
        out.contains("for _ in Anim::new(4).ignore_events() {"),
        "{out}"
    );
}

#[test]
fn manual_anim_loop_leaves_a_local_the_loop_writes_or_shares() {
    for body in [
        // The body writes the local.
        "        let mut ev: i16;\n        while !Anim::new(9).step(&mut ev) {\n            ev = 4;\n            temp[1] = ev;\n        }\n        true\n",
        // Read after the loop.
        "        let mut ev: i16;\n        while !Anim::new(9).step(&mut ev) {\n            temp[1] = ev;\n        }\n        temp[2] = ev;\n        true\n",
        // Two loops share it.
        "        let mut ev: i16;\n        while !Anim::new(9).step(&mut ev) {\n            temp[1] = ev;\n        }\n        while !Anim::new(3).step(&mut ev) {\n            temp[2] = ev;\n        }\n        true\n",
    ] {
        let src = act(body);
        assert!(of(&src, MANUAL_ANIM_LOOP).is_empty(), "{src}");
    }
}

// --- item 2: `.find` / `.any` / `.take` -----------------------------------------------------

#[test]
fn take_bounds_a_for_loop_with_a_counter() {
    // A literal count is its own limit; the loop counts each pass after its body and leaves
    // at the limit, before the iterator steps again.
    assert_eq!(
        compile_bytes(&act(
            "        for part in self.parts().take(3) {\n            part.attr[2] = 1;\n        }\n        true\n"
        )),
        compile_bytes(&act(
            "        let mut k: i16 = 0;\n        for part in self.parts() {\n            part.attr[2] = 1;\n            k += 1;\n            if k >= 3 {\n                break;\n            }\n        }\n        true\n"
        )),
    );
    let err = compile_err(&act(
        "        for part in self.parts().take(3) {\n            part.attr[2] = 1;\n        } else {\n            temp[0] = 1;\n        }\n        true\n",
    ));
    assert!(err.contains("'.take(n)'"), "{err}");
}

#[test]
fn take_reads_its_count_once_before_the_loop() {
    // `take(n)` reads `n` once: neither the binding (which may share its name) nor a body
    // write changes the bound, and a count of 0 or less never steps the iterator.
    let read_once = act(
        "        let n: i16 = temp[5];\n        for n in lot.objects().take(n) {\n            n.attr[1] = 2;\n        }\n        true\n",
    );
    let manual = act(
        "        let n: i16 = temp[5];\n        let mut k: i16 = 0;\n        let limit: i16 = n;\n        if limit > 0 {\n            for n in lot.objects() {\n                n.attr[1] = 2;\n                k += 1;\n                if k >= limit {\n                    break;\n                }\n            }\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&read_once), compile_bytes(&manual));
    let written = act(
        "        let mut n: i16 = 2;\n        for o in lot.objects().take(n) {\n            n += 1;\n            o.attr[1] = n;\n        }\n        true\n",
    );
    let manual = act(
        "        let mut n: i16 = 2;\n        let mut k: i16 = 0;\n        let limit: i16 = n;\n        if limit > 0 {\n            for o in lot.objects() {\n                n += 1;\n                o.attr[1] = n;\n                k += 1;\n                if k >= limit {\n                    break;\n                }\n            }\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&written), compile_bytes(&manual));
    let err = compile_err(&act(
        "        for o in lot.objects().take(0) {\n            o.attr[1] = 2;\n        }\n        true\n",
    ));
    assert!(err.contains("never runs the loop"), "{err}");
}

#[test]
fn a_take_loop_counts_a_continued_pass() {
    // `continue` ends the pass, which still counts: the loop never takes a fourth object.
    assert_eq!(
        compile_bytes(&act(
            "        for o in lot.objects().take(3) {\n            if o.attr[0] == 1 {\n                continue;\n            }\n            o.attr[1] = 2;\n        }\n        true\n"
        )),
        compile_bytes(&act(
            "        let mut k: i16 = 0;\n        for o in lot.objects() {\n            'pass: {\n                if o.attr[0] == 1 {\n                    break 'pass;\n                }\n                o.attr[1] = 2;\n            }\n            k += 1;\n            if k >= 3 {\n                break;\n            }\n        }\n        true\n"
        )),
    );
}

#[test]
fn a_take_loop_breaks_out_of_its_pass_block() {
    // With a `continue`, the body's `break` leaves the loop through its (hidden) label.
    assert_eq!(
        compile_bytes(&act(
            "        for o in lot.objects().take(3) {\n            if o.attr[0] == 1 {\n                continue;\n            }\n            if o.attr[0] == 2 {\n                break;\n            }\n            o.attr[1] = 2;\n        }\n        true\n"
        )),
        compile_bytes(&act(
            "        let mut k: i16 = 0;\n        'all: for o in lot.objects() {\n            'pass: {\n                if o.attr[0] == 1 {\n                    break 'pass;\n                }\n                if o.attr[0] == 2 {\n                    break 'all;\n                }\n                o.attr[1] = 2;\n            }\n            k += 1;\n            if k >= 3 {\n                break;\n            }\n        }\n        true\n"
        )),
    );
}

#[test]
fn a_take_loop_refuses_jumps_that_skip_its_count() {
    // A raw block, or a `continue` in a value block, could reach the iterator's step past
    // the count.
    for (body, says) in [
        (
            "        for o in lot.objects().take(1) {\n            o.attr[1] = 2;\n            raw {\n                continue;\n            }\n        }\n        true\n",
            "'raw { }'",
        ),
        (
            "        for o in lot.objects().take(2) {\n            let x = if o.attr[0] == 0 {\n                continue;\n            } else {\n                7\n            };\n            o.attr[1] = x;\n        }\n        true\n",
            "not inside a value block",
        ),
        (
            "        for o in lot.objects().take(-1) {\n            o.attr[1] = 2;\n        }\n        true\n",
            "never runs the loop",
        ),
    ] {
        let err = compile_err(&act(body));
        assert!(err.contains(says), "{err}");
    }
}

#[test]
fn a_take_loop_retargets_only_its_own_jumps() {
    // An animation handler's `continue` is its own loop's; the loop's own `continue` after it
    // still ends the pass.
    compile_bytes(&act(
        "        for o in lot.objects().take(2) {\n            for ev in Anim::new(9).event_param() {\n                if ev == 1 {\n                    continue;\n                }\n                temp[0] = ev;\n            }\n            if o.attr[0] == 1 {\n                continue;\n            }\n            o.attr[1] = 2;\n        }\n        true\n",
    ));
    // An unlabelled `continue` cannot leave a labelled block, with or without `.take`.
    let in_block = |iter: &str| {
        act(&format!(
            "        for o in {iter} {{\n            'inner: {{\n                if o.attr[0] == 1 {{\n                    continue;\n                }}\n                break 'inner;\n            }}\n            o.attr[1] = 2;\n        }}\n        true\n"
        ))
    };
    compile_err(&in_block("lot.objects()"));
    compile_err(&in_block("lot.objects().take(2)"));
}

#[test]
fn combinator_locals_never_capture_a_source_name() {
    // A user local spelled like an old generated name stays the user's own.
    for name in ["__iter_hit_4_9", "__iter_take_4_9", "iter_hit"] {
        let any = act(&format!(
            "        let {name}: i16 = 7;\n        if lot.objects().any(|o| o.attr[0] == {name}) {{\n            temp[1] = {name};\n        }}\n        true\n"
        ));
        let manual = act(&format!(
            "        let {name}: i16 = 7;\n        let mut hit = false;\n        for o in lot.objects() {{\n            if o.attr[0] == {name} {{\n                hit = true;\n                break;\n            }}\n        }}\n        if hit {{\n            temp[1] = {name};\n        }}\n        true\n"
        ));
        assert_eq!(compile_bytes(&any), compile_bytes(&manual), "{name}");
    }
}

#[test]
fn a_search_in_a_sim_tree_keeps_self() {
    // The search moves the object cursor, so the tree saves `self` as its `for` loop does.
    let sim_tree = |body: &str| {
        object(&format!(
            "    #[bhav(id = 4300)]\n    fn act(&mut self, sim: &mut Sim, lot: &Lot) -> bool {{\n{body}    }}\n"
        ))
    };
    let any = sim_tree(
        "        if lot.objects().any(|o| o.attr[0] == 1) {\n            self.lit = 1;\n        }\n        true\n",
    );
    let manual = sim_tree(
        "        let mut hit = false;\n        for o in lot.objects() {\n            if o.attr[0] == 1 {\n                hit = true;\n                break;\n            }\n        }\n        if hit {\n            self.lit = 1;\n        }\n        true\n",
    );
    assert_eq!(compile_bytes(&any), compile_bytes(&manual));
    let find = sim_tree(
        "        if let Some(o) = lot.objects().find(|o| o.attr[0] == 1) {\n            o.attr[2] = 3;\n            self.lit = 1;\n        }\n        true\n",
    );
    compile_bytes(&find);
}

#[test]
fn an_anim_range_and_a_closure_parameter_stay_their_own() {
    // `Anim::..` that is a range's start is no animation; a closure's parameter is no local
    // after the closure.
    compile_bytes(&format!(
        "enum Anim {{ Start = 2, Stop = 4 }}\n{}",
        act(
            "        for v in Anim::Start as i16..10 {\n            temp[0] += v;\n        }\n        true\n"
        )
    ));
    compile_bytes(&format!(
        "const LIMIT = 3;\n{}",
        act(
            "        if lot.sims().any(|LIMIT| LIMIT.attr[0] == 1) {\n            temp[1] = 1;\n        }\n        const CHECK = LIMIT;\n        temp[2] = CHECK;\n        true\n"
        )
    ));
}

#[test]
fn an_anim_loop_reads_an_outer_event_and_may_shadow_its_own() {
    // The chain reads the `event` around the loop; the body may declare its own.
    let helper = object(
        "    fn ring(event: i16) {\n        for event in Anim::new(9).events(event) {\n            temp[0] = event;\n        }\n    }\n    #[bhav(id = 4300)]\n    fn act(&mut self) -> bool {\n        ring(5);\n        true\n    }\n",
    );
    let direct = act(
        "        for event in Anim::new(9).events(5) {\n            temp[0] = event;\n        }\n        true\n",
    );
    compile_bytes(&direct);
    // The outer `event` is a helper's parameter: no compile-time count, but no capture either.
    let err = compile_err(&helper);
    assert!(err.contains("must be a compile-time constant"), "{err}");
    compile_bytes(&act(
        "        for event in Anim::new(9) {\n            temp[0] = event;\n            let event = 5;\n            temp[1] = event;\n        }\n        true\n",
    ));
    let err = compile_err(&act(
        "        for event in Anim::new(9) {\n            event = 5;\n            temp[1] = event;\n        }\n        true\n",
    ));
    assert!(err.contains("read-only"), "{err}");
    // A `const` item of the event's name reads its value; the constructor's own name is no
    // argument; a closure parameter of the event's name is the closure's.
    assert_eq!(
        compile_bytes(&format!(
            "const EVENT = 1;\n{}",
            act(
                "        for EVENT in Anim::new(9).events(EVENT) {\n            temp[0] = EVENT;\n        }\n        true\n"
            )
        )),
        compile_bytes(&format!(
            "const EVENT = 1;\n{}",
            act(
                "        for event in Anim::new(9).events(1) {\n            temp[0] = event;\n        }\n        true\n"
            )
        )),
    );
    compile_bytes(&act(
        "        for new in Anim::new(9) {\n            temp[0] = new;\n        }\n        true\n",
    ));
    compile_bytes(&act(
        "        for ev in Anim::new(9) {\n            if lot.objects().any(|ev| ev.attr[0] == 1) {\n                temp[0] = ev;\n            }\n        }\n        true\n",
    ));
}

#[test]
fn find_binds_the_first_object_passing_its_test() {
    let let_else = act(
        "        let Some(part) = self.parts().find(|p| p.attr[3] == 1) else {\n            return false;\n        };\n        part.attr[4] = 2;\n        true\n",
    );
    compile_bytes(&let_else);
    let if_let = act(
        "        if let Some(o) = objects_by_guid(0x7E37_0001).find(|o| o.attr[0] > 2) {\n            o.attr[1] = 0;\n        } else {\n            temp[3] = 1;\n        }\n        true\n",
    );
    compile_bytes(&if_let);
    // Anywhere else, a `.find` names the forms it has.
    let err = compile_err(&act(
        "        temp[0] = self.parts().find(|p| p.attr[3] == 1);\n        true\n",
    ));
    assert!(err.contains("'let Some(x) = ...find(..) else"), "{err}");
}

#[test]
fn any_is_a_test_a_value_or_a_result() {
    compile_bytes(&act(
        "        if lot.sims().any(|s| s.attr[0] == 5) {\n            temp[1] = 1;\n        }\n        let busy = lot.objects().take(4).any(|o| o.attr[2] != 0);\n        if !busy {\n            temp[2] = 3;\n        }\n        true\n",
    ));
    let err = compile_err(&act(
        "        while lot.sims().any(|s| s.attr[0] == 5) {\n            idle(1);\n        }\n        true\n",
    ));
    assert!(err.contains("'.any(|p| ..)' is an 'if' test"), "{err}");
}

#[test]
fn any_as_a_result_builds_the_returning_loop() {
    let manual = act(
        "        for p in lot.sims() {\n            if p.age < 18 && p.room == self.room {\n                return true;\n            }\n        }\n        false\n",
    );
    assert_eq!(
        compile_bytes(&act(
            "        lot.sims().any(|p| p.age < 18 && p.room == self.room)\n"
        )),
        compile_bytes(&manual)
    );
    let negated = act(
        "        for o in lot.objects() {\n            if o.attr[0] == 3 {\n                return false;\n            }\n        }\n        return true;\n",
    );
    assert_eq!(
        compile_bytes(&act(
            "        return !lot.objects().any(|o| o.attr[0] == 3);\n"
        )),
        compile_bytes(&negated)
    );
}

#[test]
fn manual_any_writes_the_search_as_the_result() {
    let src = act(
        "        temp[0] = 1;\n        for p in lot.sims() {\n            if p.age < 18 {\n                return true;\n            }\n        }\n        false\n",
    );
    let (found, out) = fixed(&src, MANUAL_ANY);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        out.contains("        lot.sims().any(|p| p.age < 18)\n    }"),
        "{out}"
    );
    let src = act(
        "        for o in self.parts() {\n            if o.attr[0] == 3 {\n                return false;\n            }\n        }\n        return true;\n",
    );
    let (_, out) = fixed(&src, MANUAL_ANY);
    assert!(
        out.contains("return !self.parts().any(|o| o.attr[0] == 3);"),
        "{out}"
    );
}

#[test]
fn manual_any_reads_the_cursor_loop() {
    let src = act(
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E37_0002).step(&mut stack_obj) {\n            if stack_obj.attr[1] == 4 {\n                return true;\n            }\n        }\n        false\n",
    );
    let (found, out) = fixed(&src, MANUAL_ANY);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        out.contains("        objects_by_guid(0x7E37_0002).any(|p| p.attr[1] == 4)\n    }"),
        "{out}"
    );
    // A test that never names the cursor is left alone.
    let src = act(
        "        stack_obj = 0;\n        while SetToNext::guid(0x7E37_0002).step(&mut stack_obj) {\n            if temp[0] == 4 {\n                return true;\n            }\n        }\n        false\n",
    );
    assert!(of(&src, MANUAL_ANY).is_empty(), "{src}");
}

#[test]
fn manual_any_leaves_other_loops() {
    for body in [
        // The same value after the loop.
        "        for p in lot.sims() {\n            if p.age < 18 {\n                return true;\n            }\n        }\n        true\n",
        // More in the body.
        "        for p in lot.sims() {\n            temp[0] += 1;\n            if p.age < 18 {\n                return true;\n            }\n        }\n        false\n",
        // A range loop.
        "        for i in 0..4 {\n            if temp[i] == 1 {\n                return true;\n            }\n        }\n        false\n",
        // Something after the loop before the return.
        "        for p in lot.sims() {\n            if p.age < 18 {\n                return true;\n            }\n        }\n        temp[0] = 1;\n        false\n",
    ] {
        let src = act(body);
        assert!(of(&src, MANUAL_ANY).is_empty(), "{src}");
    }
}

#[test]
fn a_local_a_search_reads_is_read() {
    // The search's closure reads the local, in a test and in a result.
    for body in [
        "        let mark: i16 = temp[3];\n        if lot.objects().any(|o| o.attr[0] == mark) {\n            temp[1] = 1;\n        }\n        true\n",
        "        let mark: i16 = temp[3];\n        lot.objects().any(|o| o.attr[0] == mark)\n",
    ] {
        let src = act(body);
        assert!(of(&src, "unused_decl").is_empty(), "{src}");
    }
    // A search's test is its closure's value, no dropped result.
    let src = act("        lot.objects().any(|o| o.is_type(0x7E37_0002))\n");
    assert!(of(&src, "dropped_bool_call").is_empty(), "{src}");
}

#[test]
fn combinators_format_as_written() {
    let src = act(
        "        let Some(part) = self.parts().find(|p| p.attr[3] == 1) else {\n            return false;\n        };\n        part.attr[4] = 2;\n        lot.sims().any(|s| s.attr[0] == 5)\n",
    );
    assert_eq!(format_v2_source(&src).expect("fmt"), src);
}

#[test]
fn the_lift_writes_the_search_as_any() {
    let src = act(
        "        for p in lot.sims() {\n            if p.age < 18 {\n                return true;\n            }\n        }\n        false\n",
    );
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        assert!(lifted.contains(".any(|p| "), "{lifted}");
    }
}

// --- item 3: void `fn` ----------------------------------------------------------------------

const HELPER: &str = "    #[bhav(id = 4301)]\n    fn tick(&mut self) -> bool {\n        if self.lit > 3 {\n            temp[0] = 1;\n            return true;\n        }\n        self.lit += 1;\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn work(&mut self) {\n        let _ = self.tick();\n        self.tick();\n        temp[1] = 2;\n    }\n";

#[test]
fn prefer_void_fn_makes_an_always_true_helper_void() {
    let src = object(HELPER);
    let (found, out) = fixed(&src, PREFER_VOID_FN);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(out.contains("fn tick(&mut self) {"), "{out}");
    assert!(out.contains("            return;\n"), "{out}");
    assert!(!out.contains("let _ ="), "{out}");
    assert_eq!(out.matches("self.tick();").count(), 2, "{out}");
    // One report: `always_returns_const` says nothing more where the fix stands.
    assert!(of(&src, ALWAYS_RETURNS_CONST).is_empty(), "{src}");
}

#[test]
fn prefer_void_fn_leaves_entry_try_and_read_trees() {
    for members in [
        // Nothing in the file calls it: what runs it reads its result.
        "    #[bhav(id = 4301)]\n    fn entry(&mut self) -> bool {\n        self.lit += 1;\n        true\n    }\n",
        // A caller runs it as `f()?;`.
        "    #[bhav(id = 4301)]\n    fn tick(&mut self) -> bool {\n        self.lit += 1;\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn work(&mut self) {\n        self.tick()?;\n    }\n",
        // It can return false.
        "    #[bhav(id = 4301)]\n    fn tick(&mut self) -> bool {\n        if self.lit > 3 {\n            return false;\n        }\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn work(&mut self) {\n        let _ = self.tick();\n    }\n",
        // A caller reads the result.
        "    #[bhav(id = 4301)]\n    fn tick(&mut self) -> bool {\n        self.lit += 1;\n        true\n    }\n\n    #[bhav(id = 4302)]\n    fn work(&mut self) {\n        if self.tick() {\n            temp[0] = 1;\n        }\n    }\n",
    ] {
        let src = object(members);
        assert!(of(&src, PREFER_VOID_FN).is_empty(), "{src}");
    }
}

#[test]
fn the_lift_writes_the_helper_void_in_both_modes() {
    let src = object(HELPER);
    for behavioral in [false, true] {
        let lifted = lift(&src, behavioral);
        assert!(!lifted.contains("-> bool"), "{lifted}");
        assert!(!lifted.contains("let _ ="), "{lifted}");
    }
}
