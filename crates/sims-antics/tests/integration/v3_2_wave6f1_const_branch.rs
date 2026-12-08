//! `.antics` v3.2 Wave 6F-1: a `match` / `if` in a call's constant argument
//! (`Anim::new(match n { 0 => 3, _ => 7 }).play();`) puts the call in each arm and builds the
//! bytes of that hand-written form, with no temp of its own; a call that breaks the rule (two
//! branching arguments, an argument or receiver with an effect, a test with an effect, an arm
//! that is no constant) is refused with what it breaks, and a branch in a runtime argument
//! keeps its own bytes. All sources are synthetic.

use crate::v2_helpers::try_compile;
use sims_antics::v2::fmt::format_v2_source;

/// An object with the routing slots `FRONT` and `BACK` and the sounds `LOW` and `HIGH`, whose
/// tree `t` (4200) runs `body` (with the lot when it creates or steps objects), with the items
/// `items` in its `impl`.
fn obj(items: &str, body: &str) -> String {
    let lot = if body.contains("CreateObject") {
        ", lot: &mut Lot"
    } else if body.contains("SetToNext") {
        ", lot: &Lot"
    } else {
        ""
    };
    format!(
        r#"#[derive(Default)]
struct Branch {{
    n: i16,
    m: i16,
}}

impl Object for Branch {{
    const NAME: &str = "Branch";
    const GUID: u32 = 0x7E00_6F10;
}}

impl Branch {{
    const LOW: Sound = Sound::preset("chime");
    const HIGH: Sound = Sound::preset("phone_ring");
    const FRONT: Slot = Slot {{
        kind: routing,
        offset: [0.0, -0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: north,
    }};
    const BACK: Slot = Slot {{
        kind: routing,
        offset: [0.0, 0.75, 0.0],
        standing: true,
        sitting: false,
        ground: true,
        facing: south,
    }};
    {items}
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim, world: &World{lot}) -> bool {{
        {body}
        true
    }}
}}
"#
    )
}

/// Asserts the bodies `a` and `b` of `t` compile to the same IFF bytes.
#[track_caller]
fn same(a: &str, b: &str) {
    same_with("", a, b);
}

/// [`same`] with the items `items` in the object's `impl`.
#[track_caller]
fn same_with(items: &str, a: &str, b: &str) {
    let (sa, sb) = (obj(items, a), obj(items, b));
    let (ia, ib) = (try_compile(&sa), try_compile(&sb));
    assert!(ia.is_ok(), "{ia:?}\n{sa}");
    assert!(ib.is_ok(), "{ib:?}\n{sb}");
    assert!(ia == ib, "different bytes\n--- a ---\n{a}\n--- b ---\n{b}");
}

/// The error the body `body` of `t` fails with; it names `needle`.
#[track_caller]
fn refused(body: &str, needle: &str) -> String {
    refused_with("", body, needle)
}

/// [`refused`] with the items `items` in the object's `impl`.
#[track_caller]
fn refused_with(items: &str, body: &str, needle: &str) -> String {
    let src = obj(items, body);
    match try_compile(&src) {
        Ok(_) => panic!("expected a compile error\n{body}"),
        Err(e) => {
            assert!(e.contains(needle), "{e}\n--- body ---\n{body}");
            e
        }
    }
}

#[test]
fn a_match_in_an_animation_is_the_call_in_each_arm() {
    same(
        "Anim::new(match self.n { 0 => 3, 1 => 7, _ => panic!() }).play();",
        "match self.n { 0 => { Anim::new(3).play(); } 1 => { Anim::new(7).play(); } _ => { panic!(); } }",
    );
}

const HELPERS: &str = "fn set_to(&mut self, const k: i16) {
        self.m = k;
    }

    fn is_at(&self, const k: i16) -> bool {
        self.m == k
    }
";

/// `(inline, hand-written)` bodies of `t`: a call with a `match` / `if` in a constant
/// argument, as a statement, with `?`, in `assert!`, in an `if` condition and as a `return`
/// value, and the call written in each arm.
const CASES: &[(&str, &str)] = &[
    (
        "play_sound(if self.n == 0 { LOW } else { HIGH });",
        "if self.n == 0 { play_sound(LOW); } else { play_sound(HIGH); }",
    ),
    (
        "play_sound(if self.n == 0 { LOW } else if self.n == 1 { HIGH } else { return false; });",
        "if self.n == 0 { play_sound(LOW); } else if self.n == 1 { play_sound(HIGH); } else { return false; }",
    ),
    (
        "Anim::new(match self.n { 0 => 3, _ => { return false; } }).play();",
        "match self.n { 0 => { Anim::new(3).play(); } _ => { return false; } }",
    ),
    (
        "Headline::new(match self.n { 0 => 1, _ => 3 }, 2).options(0x0302).run();",
        "match self.n { 0 => { Headline::new(1, 2).options(0x0302).run(); } _ => { Headline::new(3, 2).options(0x0302).run(); } }",
    ),
    (
        "Anim::new(3).flags(if self.n > 0 { 1 } else { 0 }).play();",
        "if self.n > 0 { Anim::new(3).flags(1).play(); } else { Anim::new(3).flags(0).play(); }",
    ),
    (
        "FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(1).run()?;",
        "match self.n { 0 => { FindLocation::new(0).flags(1).run()?; } _ => { FindLocation::new(4).flags(1).run()?; } }",
    ),
    (
        "assert!(FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(1).run());",
        "match self.n { 0 => { assert!(FindLocation::new(0).flags(1).run()); } _ => { assert!(FindLocation::new(4).flags(1).run()); } }",
    ),
    (
        "if !FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(1).run() { return false; }",
        "if !match self.n { 0 => FindLocation::new(0).flags(1).run(), _ => FindLocation::new(4).flags(1).run() } { return false; }",
    ),
    (
        "if self.m > 0 && FindLocation::new(if self.n == 0 { 0 } else { 4 }).flags(1).run() { self.m = 1; }",
        "if self.m > 0 && if self.n == 0 { FindLocation::new(0).flags(1).run() } else { FindLocation::new(4).flags(1).run() } { self.m = 1; }",
    ),
    (
        "return FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(1).run();",
        "return match self.n { 0 => FindLocation::new(0).flags(1).run(), _ => FindLocation::new(4).flags(1).run() };",
    ),
    (
        "stack_obj.play_sound(if self.n == 0 { LOW } else { HIGH });",
        "if self.n == 0 { stack_obj.play_sound(LOW); } else { stack_obj.play_sound(HIGH); }",
    ),
    (
        "let _ = RunTreeByName::new(match self.n { 0 => 128, _ => 129 }, 0).args([self.n, self.m]).run();",
        "match self.n { 0 => { let _ = RunTreeByName::new(128, 0).args([self.n, self.m]).run(); } _ => { let _ = RunTreeByName::new(129, 0).args([self.n, self.m]).run(); } }",
    ),
    (
        "SpecialEffect::new(match self.n { 0 => 1, _ => 2 }).duration(10).size(2).str_index(3).run();",
        "match self.n { 0 => { SpecialEffect::new(1).duration(10).size(2).str_index(3).run(); } _ => { SpecialEffect::new(2).duration(10).size(2).str_index(3).run(); } }",
    ),
    (
        "ChangeSuit::wear(if self.n == 0 { 1 } else { 2 }, 0).run();",
        "if self.n == 0 { ChangeSuit::wear(1, 0).run(); } else { ChangeSuit::wear(2, 0).run(); }",
    ),
    (
        "let _ = FindLocation::new(match self.n { 0 => 0, _ => 4 }).flags(1).run();",
        "match self.n { 0 => { let _ = FindLocation::new(0).flags(1).run(); } _ => { let _ = FindLocation::new(4).flags(1).run(); } }",
    ),
    (
        "self.set_to(match self.n { 0 => 3, 1 => 5, _ => 7 });",
        "match self.n { 0 => { self.set_to(3); } 1 => { self.set_to(5); } _ => { self.set_to(7); } }",
    ),
    (
        "if self.is_at(if self.n == 0 { 3 } else { 5 }) { self.n = 9; }",
        "if if self.n == 0 { self.is_at(3) } else { self.is_at(5) } { self.n = 9; }",
    ),
    (
        "return FindLocation::new(match self.n { 0 => 0, 1 => 4, _ => panic!() }).flags(1).run();",
        "match self.n { 0 => { return FindLocation::new(0).flags(1).run(); } 1 => { return FindLocation::new(4).flags(1).run(); } _ => { panic!(); } }",
    ),
    (
        "assert!(FindLocation::new(match self.n { 0 => 0, _ => { return false; } }).flags(1).run());",
        "match self.n { 0 => { assert!(FindLocation::new(0).flags(1).run()); } _ => { return false; } }",
    ),
    (
        "route_to(if self.n == 0 { FRONT } else { BACK });",
        "if self.n == 0 { route_to(FRONT); } else { route_to(BACK); }",
    ),
    (
        "if !Snap::to(match self.n { 0 => FRONT, _ => BACK }).run() { return false; }",
        "if !match self.n { 0 => Snap::to(FRONT).run(), _ => Snap::to(BACK).run() } { return false; }",
    ),
    (
        "if !SetToNext::guid(match self.n { 0 => 0x7F40_0903, _ => 0x7F40_0904 }).step(&mut stack_obj) { return false; }",
        "if !match self.n { 0 => SetToNext::guid(0x7F40_0903).step(&mut stack_obj), _ => SetToNext::guid(0x7F40_0904).step(&mut stack_obj) } { return false; }",
    ),
    (
        "if !CreateObject::new(if self.n == 0 { 0x7E3A_0002 } else { 0x7E3A_0003 }).spawn_into_stack() { return false; }",
        "if !if self.n == 0 { CreateObject::new(0x7E3A_0002).spawn_into_stack() } else { CreateObject::new(0x7E3A_0003).spawn_into_stack() } { return false; }",
    ),
    (
        "Anim::new(match self.n { 0 => if self.m == 0 { 3 } else { 4 }, _ => 7 }).play();",
        "match self.n { 0 => { if self.m == 0 { Anim::new(3).play(); } else { Anim::new(4).play(); } } _ => { Anim::new(7).play(); } }",
    ),
];

#[test]
fn a_branch_in_a_constant_argument_builds_the_call_in_each_arm() {
    for (inline, hand) in CASES {
        same_with(HELPERS, inline, hand);
    }
}

#[test]
fn a_branch_the_call_takes_at_run_time_keeps_its_own_bytes() {
    let items = "#[bhav(id = 4201)]
    fn keep(&mut self, sim: &mut Sim, by: i16) {
        self.m = by;
    }
";
    let inline = obj(items, "self.keep(sim, match self.n { 0 => 3, _ => 7 });");
    let hand = obj(
        items,
        "match self.n { 0 => { self.keep(sim, 3); } _ => { self.keep(sim, 7); } }",
    );
    let (a, b) = (try_compile(&inline), try_compile(&hand));
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    assert!(a != b, "a runtime argument must not be distributed");
}

#[test]
fn two_branching_constant_arguments_are_refused() {
    let e = refused(
        "Headline::new(match self.n { 0 => 1, _ => 3 }, if self.m == 0 { 2 } else { 4 }).run();",
        "the call has 2 branching arguments, and puts itself in the arms of one: write the 'match' around the call (at 34:56)",
    );
    // The error the call as written has comes first.
    assert!(
        e.starts_with("34:23: Headline kind must be a compile-time constant; "),
        "{e}"
    );
    refused(
        "Anim::new(match self.n { 0 => 3, _ => 7 }).flags(if self.m == 0 { 1 } else { 0 }).play();",
        "the call has 2 branching arguments",
    );
}

#[test]
fn an_argument_receiver_test_or_arm_with_an_effect_is_refused() {
    refused(
        "Anim::new(match self.n { 0 => 3, _ => 7 }).flags(self.pick()).play();",
        "each arm evaluates the call's other arguments again, after the test, and this one has an effect",
    );
    refused(
        "Headline::new(match self.n { 0 => 1, _ => 3 }, self.pick()).run();",
        "and this one has an effect (a call, '?', a closure or a block): bind it to a local first",
    );
    refused(
        "self.arr[self.pick()].play_sound(if self.n == 0 { LOW } else { HIGH });",
        "each arm evaluates the call's receiver again, after the test, and it has an effect",
    );
    refused(
        "Anim::new(match self.pick() { 0 => 3, _ => 7 }).play();",
        "the test runs before the call's other arguments, and this one has an effect",
    );
    refused(
        "play_sound(if self.n == self.pick() { LOW } else { HIGH });",
        "the test runs before the call's other arguments",
    );
    refused(
        "Anim::new(match self.n { 0 => self.pick(), _ => 7 }).play();",
        "an arm is a constant or leaves ('panic!()', 'return'), and this one has an effect",
    );
}

#[test]
fn an_arm_naming_a_local_the_call_writes_is_refused() {
    refused(
        "let mut ev: i16 = 0; Anim::new(match self.n { 0 => ev, _ => 7 }).step(&mut ev);",
        "an arm names a local the call writes: bind its value to a local first",
    );
}

#[test]
fn the_inline_form_formats_in_one_pass() {
    for (inline, _) in CASES {
        let src = obj(HELPERS, inline);
        let once = format_v2_source(&src).expect("fmt");
        assert_eq!(format_v2_source(&once).expect("fmt"), once, "{inline}");
        assert_eq!(try_compile(&once), try_compile(&src), "{inline}");
    }
}

#[test]
fn an_arm_that_leaves_stands_only_for_a_statement_or_a_returned_call() {
    for body in [
        "if !FindLocation::new(match self.n { 0 => 0, _ => panic!() }).flags(1).run() { return false; }",
        "return !FindLocation::new(match self.n { 0 => 0, _ => { return false; } }).flags(1).run();",
    ] {
        refused(
            body,
            "an arm that leaves ('panic!()', 'return') stands only where the call is a statement or the whole 'return' value",
        );
    }
}

#[test]
fn an_error_the_branch_does_not_cause_still_stands() {
    // `Anim::new(..).flags(..)` takes constant flags: each arm's call fails as the one written
    // would.
    let e = refused(
        "Anim::new(match self.n { 0 => 3, _ => 7 }).flags(self.m).play();",
        "Anim flags must be a compile-time constant",
    );
    assert!(!e.contains("'match' / 'if'"), "{e}");
}

#[test]
fn a_branch_that_misses_a_value_or_never_makes_the_call_is_refused() {
    // In each arm the call stands for one that runs on every path.
    refused_with(
        HELPERS,
        "self.set_to(match self.n { 0 => 3 });",
        "the call runs on every path, and this 'match' does not cover every value: end it with a '_' arm",
    );
    // No arm makes the call, which would go unchecked.
    let e = refused(
        "not_a_function(match self.n { _ => panic!() });",
        "every arm leaves, so no arm makes the call: write the 'match' as a statement",
    );
    assert!(e.contains("unknown function 'not_a_function'"), "{e}");
}

const EARLY: &str = "fn early(&mut self, v: i16, const k: i16) {
        self.m = k + v;
    }
";

#[test]
fn an_arm_that_leaves_skips_no_argument_that_may_fault() {
    // As written, `1 / self.m` runs (and may fault) before the test.
    for arg in ["1 / self.m", "self.n % self.m"] {
        refused_with(
            EARLY,
            &format!("self.early({arg}, match self.n {{ 0 => 7, _ => {{ return false; }} }});"),
            "an arm that leaves skips the call's other arguments, and this one may fault",
        );
    }
    // A read that cannot fault may be skipped; with no arm that leaves, every arm runs it.
    same_with(
        EARLY,
        "self.early(self.m + 1, match self.n { 0 => 7, _ => { return false; } });",
        "match self.n { 0 => { self.early(self.m + 1, 7); } _ => { return false; } }",
    );
    same_with(
        EARLY,
        "self.early(1 / self.m, match self.n { 0 => 7, _ => 9 });",
        "match self.n { 0 => { self.early(1 / self.m, 7); } _ => { self.early(1 / self.m, 9); } }",
    );
}

#[test]
fn a_condition_distributes_the_call_that_fails_as_written() {
    // The first call takes its branch at run time; the second needs a constant.
    let items =
        format!("{HELPERS}\n    fn identity(&self, b: bool) -> bool {{\n        b\n    }}\n");
    same_with(
        &items,
        "if self.identity(if self.n == 0 { true } else { false }) && self.is_at(match self.n { 0 => 3, _ => 7 }) { self.m = 1; }",
        "if self.identity(if self.n == 0 { true } else { false }) && (match self.n { 0 => self.is_at(3), _ => self.is_at(7) }) { self.m = 1; }",
    );
}

#[test]
fn a_chain_of_runtime_branches_lowers_each_call_once() {
    // Each helper passes a runtime branch on: the call builds as written at every level, and
    // is lowered once (a trial build per level would double at each).
    let chain = |depth: usize| {
        let mut items = String::new();
        for k in 0..depth {
            items += &format!(
                "fn h{k}(&mut self, a: i16) {{\n        self.h{}(if self.n == a {{ 1 }} else {{ 2 }});\n    }}\n    ",
                k + 1
            );
        }
        items += &format!("fn h{depth}(&mut self, a: i16) {{\n        self.m = a;\n    }}\n");
        obj(&items, "self.h0(if self.n == 0 { 1 } else { 2 });")
    };
    let built = try_compile(&chain(14));
    assert!(built.is_ok(), "{built:?}");
    // A build that fails at every level spends the budget once instead of
    // retrying 2^16 combinations: one note says so.
    let deep = try_compile(&chain(16)).expect_err("too deep");
    assert!(
        deep.contains("helper function nesting exceeds maximum depth 16"),
        "{deep}"
    );
    assert_eq!(
        deep.matches("calls in the arms of their constant arguments")
            .count(),
        1,
        "{deep}"
    );
}
