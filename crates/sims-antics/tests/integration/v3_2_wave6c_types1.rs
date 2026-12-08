//! `.antics` v3.2 Wave 6C-Types-1: the engine enums and bitflags of `std::engine` /
//! `std::flags` on their words, and the person-runner check on a lifecycle hook that reaches
//! a `me: &Actor` tree naming a person cell. Each typed spelling compiles to the bytes of the
//! numbered one it stands for. All sources are synthetic.

use crate::v2_helpers::{expect_err, try_compile};

/// An object whose tree `t` (4400) has signature `sig` and body `body`, with `extra` more
/// members in its `impl`.
fn obj(sig: &str, body: &str, extra: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C71;
}}

impl Board {{
    #[bhav(id = 4400)]
    fn t({sig}) {{
        {body}
    }}
{extra}
}}
"#
    )
}

/// [`obj`] with the Sim tree signature.
fn sim_tree(body: &str) -> String {
    obj("&mut self, sim: &mut Sim, world: &World", body, "")
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(a: &str, b: &str) {
    let (ia, ib) = (try_compile(a), try_compile(b));
    assert!(ia.is_ok(), "{ia:?}\n{a}");
    assert_eq!(ia, ib, "\n--- a ---\n{a}\n--- b ---\n{b}");
}

mod engine_types {
    use super::*;

    /// Every new enum's variants, by value, and the word typed by it.
    const ENUMS: &[(&str, &[(&str, i16)])] = &[
        ("Posture", &[("Standing", 0), ("Sitting", 1)]),
        ("SkinTone", &[("Light", 1), ("Dark", 2), ("Medium", 3)]),
        (
            "RouteResult",
            &[
                ("Arrived", 0),
                ("Failed", 1),
                ("NoDoor", 2),
                ("NoPath", 3),
                ("Interrupted", 4),
                ("SitFailed", 5),
                ("StandFailed", 6),
                ("NoPlace", 7),
                ("ObjectInWay", 8),
                ("SeatTaken", 9),
                ("NoFreeSeat", 10),
                ("WallInWay", 11),
                ("Sloped", 12),
                ("PersonInWay", 13),
            ],
        ),
        ("Pace", &[("Walk", 0), ("Run", 1)]),
        (
            "OutdoorRule",
            &[("Anywhere", 0), ("OutdoorsOnly", 1), ("IndoorsOnly", 2)],
        ),
        (
            "SnapResult",
            &[("Other", 0), ("AskedToMove", 1), ("OffLot", 2)],
        ),
        (
            "TimeOfDay",
            &[("Day", 0), ("Dusk", 1), ("Night", 2), ("Dawn", 3)],
        ),
    ];

    /// Each typed word, its enum, and the numbered spelling of the same cell.
    const WORDS: &[(&str, &str, &str)] = &[
        ("sim.posture", "Posture", "sim.person[0]"),
        ("sim.skin_tone", "SkinTone", "sim.person[60]"),
        ("sim.route_result", "RouteResult", "sim.person[62]"),
        ("self.pace", "Pace", "self.data[17]"),
        ("self.outdoor_rule", "OutdoorRule", "self.data[30]"),
        ("self.snap_result", "SnapResult", "self.data[52]"),
        ("world.time_of_day", "TimeOfDay", "global[4]"),
        ("world.interface_mode", "InterfaceMode", "global[19]"),
    ];

    #[test]
    fn each_variant_is_its_engine_value() {
        for (ty, variants) in ENUMS {
            for (v, n) in *variants {
                same(
                    &sim_tree(&format!("self.n = {ty}::{v} as i16;")),
                    &sim_tree(&format!("self.n = {n};")),
                );
            }
        }
    }

    #[test]
    fn a_typed_word_compares_and_takes_its_variants() {
        for &(word, ty, raw) in WORDS {
            let v = if ty == "InterfaceMode" {
                ("Buy", 2)
            } else {
                ENUMS.iter().find(|(t, _)| *t == ty).unwrap().1[1]
            };
            let (name, n) = v;
            let writes = !word.starts_with("world.");
            let store = |rhs: &str| {
                if writes {
                    format!("{word} = {rhs};")
                } else {
                    String::new()
                }
            };
            let raw_store = if writes {
                format!("{raw} = {n};")
            } else {
                String::new()
            };
            same(
                &sim_tree(&format!(
                    "if {word} == {ty}::{name} {{ self.n = 1; }} \
                     if {word} != {ty}::{name} {{ self.n = 2; }} {}",
                    store(&format!("{ty}::{name}"))
                )),
                &sim_tree(&format!(
                    "unsafe {{ if {raw} == {n} {{ self.n = 1; }} \
                     if {raw} != {n} {{ self.n = 2; }} {raw_store} }}"
                )),
            );
        }
    }

    #[test]
    fn a_typed_word_keeps_every_raw_i16_use() {
        // Lenient, as `facing` and `gender_kind`: every spelling the corpus has stays valid
        // and builds the same bytes.
        same(
            &sim_tree(
                "sim.posture = -1; if sim.posture == 1 { self.n = 1; } \
                 self.outdoor_rule = 2; self.pace = self.n; \
                 if world.time_of_day > 1 { self.n = 2; } \
                 if self.snap_result != 1 { self.n = self.snap_result as i16 + 1; } \
                 if world.interface_mode == InterfaceMode::Buy as i16 { self.n = 3; }",
            ),
            &sim_tree(
                "unsafe { sim.person[0] = -1; if sim.person[0] == 1 { self.n = 1; } \
                 self.data[30] = 2; self.data[17] = self.n; \
                 if global[4] > 1 { self.n = 2; } \
                 if self.data[52] != 1 { self.n = self.data[52] + 1; } \
                 if global[19] == 2 { self.n = 3; } }",
            ),
        );
    }

    #[test]
    fn arithmetic_and_compound_stores_keep_the_raw_bytes() {
        // A word that was an `i16` keeps its arithmetic and compound stores (a lift test pins
        // `world.interface_mode` arithmetic), as an engine bitflags word does.
        for (typed, raw) in [
            (
                "self.n = self.snap_result + 1;",
                "self.n = self.data[52] + 1;",
            ),
            (
                "self.n = 2 * world.interface_mode;",
                "self.n = 2 * global[19];",
            ),
            ("self.pace += 1;", "self.data[17] += 1;"),
            ("sim.route_result -= self.n;", "sim.person[62] -= self.n;"),
        ] {
            same(&sim_tree(typed), &sim_tree(&format!("unsafe {{ {raw} }}")));
        }
        // Another enum's value is still refused.
        expect_err(
            &sim_tree("self.pace += Posture::Sitting;"),
            "compound assignment is not allowed on 'Pace' target",
        );
    }

    #[test]
    fn from_raw_and_match_build_the_numbered_bytes() {
        same(
            &sim_tree(
                "sim.route_result = RouteResult::from_raw(self.n); \
                 match sim.route_result { \
                     RouteResult::Arrived => { self.n = 1; } \
                     RouteResult::SeatTaken => { self.n = 2; } \
                     _ => { self.n = 3; } \
                 }",
            ),
            &sim_tree(
                "unsafe { sim.person[62] = self.n; \
                 match sim.person[62] { 0 => { self.n = 1; } 9 => { self.n = 2; } _ => { self.n = 3; } } }",
            ),
        );
        same(
            &sim_tree(
                "let t: TimeOfDay = TimeOfDay::from_raw(self.n); \
                 if world.time_of_day == t { self.n = 1; }",
            ),
            &sim_tree("let t: i16 = self.n; unsafe { if global[4] == t { self.n = 1; } }"),
        );
    }

    #[test]
    fn a_typed_word_keeps_number_patterns() {
        // A lift test matches `global[19]` with `0 =>` as a plain word.
        same(
            &sim_tree("match sim.posture { 0 => { self.n = 1; } 1 => { self.n = 2; } _ => {} }"),
            &sim_tree(
                "match sim.posture { Posture::Standing => { self.n = 1; } \
                 Posture::Sitting => { self.n = 2; } _ => {} }",
            ),
        );
        // Sol review: number patterns covering every `i16` need no `_`, as on an `i16`.
        same(
            &sim_tree("match self.pace { -32768..=32767 => { self.n = 1; } }"),
            &sim_tree("unsafe { match self.data[17] { -32768..=32767 => { self.n = 1; } } }"),
        );
        let range = sim_tree("match world.interface_mode { 1..=2 => { self.n = 3; } _ => {} }");
        assert!(try_compile(&range).is_ok(), "{:?}", try_compile(&range));
    }

    #[test]
    fn facing_and_gender_kind_keep_the_wave_6b2_rules() {
        // The lint's fix trials on `facing` and `gender_kind` must not change on the corpus,
        // so only this wave's words take number patterns, arithmetic and compound stores.
        for (body, err) in [
            (
                "match self.facing { 0 => { self.n = 1; } _ => {} }",
                "integer pattern 0 cannot match 'Direction'",
            ),
            (
                "self.n = self.facing + 1;",
                "arithmetic/bitwise operator cannot be applied to 'Direction' operand",
            ),
            (
                "self.facing += 1;",
                "compound assignment is not allowed on 'Direction' target",
            ),
        ] {
            expect_err(&sim_tree(body), err);
        }
    }

    #[test]
    fn std_time_reads_the_typed_time_of_day() {
        for (f, n) in [
            ("is_day", 0),
            ("is_dusk", 1),
            ("is_night", 2),
            ("is_dawn", 3),
        ] {
            same(
                &format!(
                    "use std::time::{f};\n{}",
                    sim_tree(&format!("if {f}() {{ self.n = 1; }}"))
                ),
                &sim_tree(&format!(
                    "unsafe {{ if global[4] == {n} {{ self.n = 1; }} }}"
                )),
            );
        }
    }

    #[test]
    fn a_match_on_a_typed_word_needs_a_catch_all() {
        // The engine writes values no variant names (`sim.posture` 2 and -1).
        expect_err(
            &sim_tree(
                "match sim.posture { Posture::Standing => { self.n = 1; } Posture::Sitting => { self.n = 2; } }",
            ),
            "a match on engine enum 'Posture' needs a '_' arm",
        );
    }

    #[test]
    fn another_enum_is_refused() {
        expect_err(
            &sim_tree("if sim.posture == Direction::North { self.n = 1; }"),
            "cannot compare 'Posture' with 'Direction'",
        );
        expect_err(
            &sim_tree("self.outdoor_rule = SnapResult::OffLot;"),
            "cannot assign 'SnapResult' expression to 'OutdoorRule' target",
        );
        expect_err(
            &sim_tree("if world.time_of_day == InterfaceMode::Buy { self.n = 1; }"),
            "cannot compare 'TimeOfDay' with 'InterfaceMode'",
        );
    }

    /// `ClosedDirections`' bits, one-based, clockwise from the object's front.
    const CLOSED: &[(&str, i16)] = &[
        ("Front", 1),
        ("FrontRight", 2),
        ("Right", 3),
        ("BackRight", 4),
        ("Back", 5),
        ("BackLeft", 6),
        ("Left", 7),
        ("FrontLeft", 8),
    ];

    #[test]
    fn closed_directions_bits_are_their_numbers() {
        for &(v, bit) in CLOSED {
            same(
                &sim_tree(&format!(
                    "if self.closed_directions.contains(ClosedDirections::{v}) {{ self.n = 1; }} \
                     self.closed_directions.set(ClosedDirections::{v}); \
                     self.closed_directions.clear(ClosedDirections::{v});"
                )),
                &sim_tree(&format!(
                    "if self.closed_directions.has_bit({bit}) {{ self.n = 1; }} \
                     self.closed_directions.set_bit({bit}); \
                     self.closed_directions.clear_bit({bit});"
                )),
            );
        }
    }

    #[test]
    fn closed_directions_keeps_raw_masks() {
        // 96 is bits 0x20 and 0x40: back-left and left.
        same(
            &sim_tree(
                "self.closed_directions = ClosedDirections::BackLeft | ClosedDirections::Left;",
            ),
            &sim_tree("self.closed_directions = 96;"),
        );
        same(
            &sim_tree("self.closed_directions = 96;"),
            &sim_tree("unsafe { self.data[53] = 96; }"),
        );
    }
}

mod person_runner {
    use super::*;

    /// An object with lifecycle hooks `hooks` (in `impl Object`), `const OBJECT_TYPE` set
    /// when `object_type` is given, and `members` in its `impl`.
    fn hooked(object_type: Option<u16>, hooks: &str, members: &str) -> String {
        let ty = object_type.map_or(String::new(), |t| format!("const OBJECT_TYPE: u16 = {t};"));
        format!(
            r#"#[derive(Default)]
struct Board {{
    n: i16,
}}

impl Object for Board {{
    const NAME: &str = "Board";
    const GUID: u32 = 0x7E00_6C72;
    {ty}

    {hooks}
}}

impl Board {{
    {members}
}}
"#
        )
    }

    /// A `me: &Actor` tree that reads a named person word.
    const TRAVELS: &str = r#"
    #[bhav(id = 4401)]
    fn travels(me: &Actor) -> bool {
        me.interest_travel > 3
    }
"#;

    const NEEDLE: &str = "runs on the object, which is no person";

    #[test]
    fn a_hook_reaching_a_person_cell_is_refused() {
        expect_err(
            &hooked(
                None,
                "fn init(&mut self) { if travels(me) { self.n = 1; } }",
                TRAVELS,
            ),
            NEEDLE,
        );
    }

    #[test]
    fn the_need_passes_through_object_and_inherit_trees() {
        // hook -> object tree -> `me: &Actor` tree.
        let members = format!(
            "{TRAVELS}
    #[bhav(id = 4402)]
    fn t(&mut self) {{ if travels(me) {{ self.n = 1; }} }}"
        );
        expect_err(
            &hooked(None, "fn init(&mut self) { self.t(); }", &members),
            NEEDLE,
        );
        // hook -> inherit tree -> inherit tree with the person cell.
        let members = format!(
            "{TRAVELS}
    #[bhav(id = 4402)]
    fn outer(me: &Actor) -> bool {{ travels(me) }}"
        );
        expect_err(
            &hooked(
                None,
                "fn init(&mut self) { if outer(me) { self.n = 1; } }",
                &members,
            ),
            NEEDLE,
        );
    }

    #[test]
    fn numbered_person_words_and_sim_properties_count() {
        for cell in ["unsafe { me.person[46] > 3 }", "me.age > 3"] {
            let members = format!(
                "#[bhav(id = 4401)]
    fn reads(me: &Actor) -> bool {{ {cell} }}"
            );
            expect_err(
                &hooked(
                    None,
                    "fn init(&mut self) { if reads(me) { self.n = 1; } }",
                    &members,
                ),
                NEEDLE,
            );
        }
    }

    #[test]
    fn motives_are_not_counted_yet() {
        // A residual (ADR §2.3): a `sims-antics-lift` test builds this shape.
        let members = "#[bhav(id = 4401)]
    fn hungry(me: &mut Actor) { temp[2] = 1 + me.motive.hunger; }";
        let src = hooked(None, "fn run(&mut self) { hungry(me); }", members);
        assert!(try_compile(&src).is_ok(), "{:?}", try_compile(&src));
    }

    #[test]
    fn object_words_and_sim_callers_pass() {
        // An object word is every object's.
        let members = "#[bhav(id = 4401)]
    fn faces(me: &Actor) -> bool { me.facing == Direction::North }";
        assert!(
            try_compile(&hooked(
                None,
                "fn init(&mut self) { if faces(me) { self.n = 1; } }",
                members
            ))
            .is_ok()
        );
        // A Sim's tree runs on its Sim; an object tree no hook reaches may run on one (a
        // door's portal tree).
        let members = format!(
            "{TRAVELS}
    #[bhav(id = 4402)]
    fn by_sim(&mut self, sim: &mut Sim) {{ if travels(sim) {{ self.n = 1; }} }}
    #[bhav(id = 4403)]
    fn portal(&mut self) {{ if travels(me) {{ self.n = 2; }} }}"
        );
        let src = hooked(None, "fn init(&mut self) { self.n = 0; }", &members);
        assert!(try_compile(&src).is_ok(), "{:?}", try_compile(&src));
    }

    #[test]
    fn an_object_tree_a_hook_calls_reading_a_person_cell_is_refused() {
        // A hook's own `me.person[N]` traps on the object too, but is not counted yet: a
        // lift test writes one in an `init` hook (the ADR's residual).
        let own = hooked(
            None,
            "fn init(&mut self) { unsafe { self.n = me.person[0]; } }",
            "",
        );
        assert!(try_compile(&own).is_ok(), "{:?}", try_compile(&own));
        // Sol review: an object tree a hook calls runs on the object.
        expect_err(
            &hooked(
                None,
                "fn init(&mut self) { self.t(); }",
                "#[bhav(id = 4402)]
    fn t(&mut self) { unsafe { self.n = me.person[0]; } }",
            ),
            NEEDLE,
        );
    }

    /// A Sim tree `prepare` registered as functional `prep`, whose body reads a person cell
    /// through `travels`.
    const PREP: &str = r#"
    #[bhav(id = 4401)]
    fn travels(me: &Actor) -> bool {
        me.interest_travel > 3
    }

    #[functional(prep)]
    fn prepare(&mut self, sim: &mut Sim) {
        if travels(sim) { self.n = 1; }
    }
"#;

    #[test]
    fn a_hook_dispatching_a_functional_reaches_it() {
        // Sol review: `run_functional` runs the action on the caller's runner.
        expect_err(
            &hooked(
                None,
                "fn init(&mut self) { self.run_functional(prep); }",
                PREP,
            ),
            NEEDLE,
        );
        // A function index may be any entry, a `#[callback(N)]` one too.
        let callback = "#[bhav(id = 4401)]
    fn travels(me: &Actor) -> bool { me.interest_travel > 3 }

    #[bhav(id = 4402)]
    #[callback(22)]
    fn by_number(&mut self, sim: &mut Sim) { if travels(sim) { self.n = 1; } }";
        expect_err(
            &hooked(
                None,
                "fn init(&mut self) { self.run_functional(4); }",
                callback,
            ),
            NEEDLE,
        );
        // A Sim's tree dispatching it runs it on the Sim.
        let members = format!(
            "{PREP}
    #[bhav(id = 4403)]
    fn by_sim(&mut self, sim: &mut Sim) {{ self.run_functional(prep); }}"
        );
        let src = hooked(None, "fn init(&mut self) { self.n = 0; }", &members);
        assert!(try_compile(&src).is_ok(), "{:?}", try_compile(&src));
        // Another kind's action is not reached.
        let src = hooked(
            None,
            "fn init(&mut self) { self.run_functional(cook); }",
            PREP,
        );
        assert!(try_compile(&src).is_ok(), "{:?}", try_compile(&src));
    }

    #[test]
    fn a_hook_searching_reaches_the_kind_s_guards() {
        // Sol review: `find_best_object` tests the guards on the caller's runner.
        let members = "#[bhav(id = 4401)]
    fn travels(me: &Actor) -> bool { me.interest_travel > 3 }

    #[functional(prep, guard = Self::can_prep)]
    fn prepare(&mut self, sim: &mut Sim) { self.n = 1; }

    fn can_prep(&self, sim: &mut Sim) -> bool { travels(sim) }";
        expect_err(
            &hooked(
                None,
                "fn init(&mut self, lot: &Lot) { if let Some(c) = find_best_object(prep) { self.n = 2; } }",
                members,
            ),
            NEEDLE,
        );
    }

    #[test]
    fn an_incremental_trial_runs_the_check() {
        // Sol review: the trial's shortcut for a file with no explicit contexts skipped it.
        use sims_antics::v2::lower::{IncrementalOutcome, IncrementalV2Base};
        let _lift = sims_antics::v2::lift_syntax_scope();
        let members = "#[bhav(id = 4401, context = inherit)]
    fn reads() -> bool { me.posture == 0 }";
        let base_src = hooked(None, "fn init(&mut self) { self.n = 0; }", members);
        let built = IncrementalV2Base::build_with_compile("probe.antics", &base_src).expect("base");
        let base = built.base.expect("an incremental base");
        let trial = base_src.replace("self.n = 0;", "if reads() { self.n = 0; }");
        for bytes_only in [true, false] {
            let refused = matches!(
                base.try_compile(&trial, bytes_only),
                IncrementalOutcome::V2Err { .. } | IncrementalOutcome::Fallback
            );
            assert!(
                refused,
                "the trial must not accept what a full build refuses"
            );
        }
    }

    #[test]
    fn a_person_object_s_hooks_run_on_a_person() {
        let src = hooked(
            Some(2),
            "fn init(&mut self) { if travels(me) { self.n = 1; } }",
            TRAVELS,
        );
        assert!(try_compile(&src).is_ok(), "{:?}", try_compile(&src));
        expect_err(
            &hooked(
                Some(4),
                "fn init(&mut self) { if travels(me) { self.n = 1; } }",
                TRAVELS,
            ),
            NEEDLE,
        );
    }
}
