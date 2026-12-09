//! Track 8 clean-slate v2 redesign: Noun Builders, `&mut` out-params, zero named call arguments,
//! and `std::prelude` convenience verbs (`animate`, `route_to`, `snap`) with `LintFix` shorthands.

use crate::common::assert_contains_all;
use crate::common::{
    wrap_main, wrap_object, wrap_object_with, wrap_probe, wrap_probe_with, wrap_sim_main,
    wrap_tree, wrap_tree_with,
};
use crate::equiv_helpers::behavioral;
use crate::v2_helpers::lacks;
use sims_antics::v2::{PackResolverConfig, compile_v2_source, format_v2_source};
use sims_antics_lift::{DecompileV2Options, decompile_iff_to_v2_report};
use sims_antics_lint::lint_v2_source;
use sims_antics_lint::{
    PREFER_ANIMATE_SHORTHAND, PREFER_ROUTE_TO_SHORTHAND, PREFER_SNAP_SHORTHAND, apply_fix_plan_raw,
};
use sims_antics_verify::verify::{EquivResult, LiveContext, check_bhav_live_equivalent};
use sims_formats::iff::Iff;

fn compile_ok(src: &str) -> Vec<u8> {
    compile_v2_source("test.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n{src}"))
        .iff_bytes
}

/// Tree 4096 of `src`.
fn tree_4096(src: &str) -> sims_antics::ir::BhavChunk {
    compile_v2_source("test.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n{src}"))
        .behaviors
        .remove(&4096)
        .expect("tree 4096")
}

fn compile_err(src: &str) -> String {
    match compile_v2_source("test.antics", src, &PackResolverConfig::default()) {
        Ok(_) => panic!("expected compile error, but succeeded:\n{src}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn rejects_named_call_arguments_everywhere() {
    let cases = [
        // User function call with named arg
        wrap_tree_with(
            r#"
fn helper(x: i16, y: i16) {}
"#,
            "#[bhav(id = 4096)] fn main(&mut self)",
            "helper(1, y: 2);",
        ),
        // Primitive call with named arg
        wrap_sim_main("debit_funds(10, category: 5);"),
        // Sound::fwav with named arg
        wrap_object(r#"const chime: Sound = Sound::fwav(1, wav: "bell");"#),
        // Sprite::procedural with named arg
        wrap_probe(
            &[],
            r#"const SPRITE: Sprite = Sprite::procedural("chair", primary: #112233, accent: #445566, trim: #778899);"#,
            "",
        ),
        // Slot::routing with named arg
        wrap_object("const front: Slot = Slot::routing([0.0, -0.7, 0.0], facing: north);"),
        // Builder constructor with named arg
        wrap_main(r#"Dialog::ok(title: "Hi", message: "There").show();"#),
    ];

    for (idx, src) in cases.iter().enumerate() {
        let err = compile_err(src);
        assert!(
            err.contains("named") || err.contains("positional") || err.contains("expected"),
            "case {idx} produced unexpected error: {err}"
        );
    }
}

#[test]
fn all_nineteen_noun_builders_and_typed_flags_compile() {
    let src = wrap_probe_with(
        r#"use std::engine::{AnimTable, BudgetCategory, BurnMode, CreateMode, DialogKind, GenericRoutine, InventoryOp, LookMode, NamedTreeMode, RefreshMode, RelColumn, RelFacing, RelLocation, Species, };
use std::flags::{AnimFlags, BurnFlags, CreateFlags, FindBestFlags, FindLocationFlags, GoToRelFlags, RemoveFlags, RouteFlags, SnapFlags, SpecialEffectFlags, };

"#,
        &[],
        r#"const SPRITE: Sprite = Sprite::procedural("chair", #112233, #445566, #778899);"#,
        r#"
    const DING: Sound = Sound::fwav(1, "ding");

    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]).facing(south).sitting();

    const OTHER = 0x7E00_0411;

    #[bhav(id = 4096)]
    fn exercise(&mut self, sim: &mut Sim, lot: &mut Lot, slot_p: i16) -> bool {
        let mut ev: i16 = 0;
        let mut cur: ObjectId = 0;
        let mut rel_val: i16 = 0;
        let mut dist: i16 = 0;

        // 1. Anim
        Anim::new(1).table(AnimTable::Object).flags(AnimFlags::Interruptible).events(2).play();
        Anim::new(2).play(&mut ev);
        for e in Anim::new(3).event_param() {
            if e == 1 {
                play_sound(DING);
            }
        }
        let _ = Anim::new(4).step(&mut ev);

        // 2. Route
        let _ = Route::to(FRONT).flags(RouteFlags::Exact).run();
        let _ = Route::to_global(1).run();
        let _ = Route::to_param(0).run();

        // 3. Snap
        let _ = Snap::to(FRONT).flags(SnapFlags::AskToMove | SnapFlags::CheckWalls).run();
        let _ = Snap::to_global(1).run();
        let _ = Snap::to_param(0).run();
        let _ = Snap::into_container().run();
        let _ = Snap::in_front().run();

        // 4. GoToRelative
        let _ = GoToRelative::at(RelLocation::InFront).facing(RelFacing::SameDirection).options(GoToRelFlags::Exact).run();
        let _ = GoToRelative::in_front().run();
        let _ = GoToRelative::behind().run();
        let _ = GoToRelative::anywhere_near().run();

        // 5. Rel
        Rel::from_me().column(RelColumn::Daily).get(&mut rel_val);
        let _ = Rel::to_me().column(RelColumn::Lifetime).neighborhood().try_get(&mut rel_val);
        Rel::from_me().column(RelColumn::Daily).set(50);
        let _ = Rel::between(stack_obj, cur).try_set(rel_val);
        let r: i16 = Rel::from_me().column(RelColumn::Daily).get();
        temp[0] = r;

        // 6. Dialog
        Dialog::ok("Title", "Body").inform().icon_mode(1).show();
        let _ = Dialog::yes_no("Ask", "Continue?").buttons(("Yes", "No")).show();
        let _ = Dialog::custom(DialogKind::Ok, "Custom", "Msg").non_modal().show();

        // 7. CreateObject
        let _ = CreateObject::new(OTHER).at(CreateMode::StackAhead).flags(CreateFlags::OnFreeTile).spawn_into_stack();
        let Some(_obj) = CreateObject::new(OTHER).at(CreateMode::Here).spawn() else {
            return false;
        };

        // 8. PlaySound
        PlaySound::new(DING).on(stack_obj).flags(1).pad(3, 0x01).play();

        // 9. SetToNext
        let _ = SetToNext::all().step();
        let _ = SetToNext::person().step(&mut cur);
        let _ = SetToNext::guid(OTHER).step(&mut stack_obj);

        // 10. PushInteraction
        let _ = PushInteraction::new(1, 0).priority(50).icon(ev).run();

        // 11. RunTreeByName
        let _ = RunTreeByName::new(128, 1).mode(NamedTreeMode::SameThread).global().args([1, 2]).run();

        // 12. Inventory
        let _ = Inventory::new(InventoryOp::Find, 1, OTHER).run();

        // 13. Headline
        Headline::new(1, 2).duration(30).on_stack_obj().run();

        // 14. SpecialEffect
        SpecialEffect::new(1).duration(10).size(2).flags(SpecialEffectFlags::Show).run();

        // 15. ChangeSuit
        ChangeSuit::wear(1, 0).run();
        ChangeSuit::remove(1, 0).run();

        // 16. FindLocation
        let _ = FindLocation::new(0).flags(FindLocationFlags::AllowOccupied).run();

        // 17. Reach
        let _ = Reach::new(0).moves().run();
        let _ = Reach::new(1).slot(slot_p).run();

        // 18. Breakpoint
        Breakpoint::new().pad(4, 0x11).run();
        Breakpoint::invalid_scope(0x0100, 1).pad(4, 0x22).run();

        // 19. Distance
        Distance::to(stack_obj).from(sim).temp(1).into(&mut dist);
        let d2: i16 = Distance::to(stack_obj).get();
        temp[1] = d2;

        // Positional builtins + &mut out-params
        random(&mut ev, 10);
        let r2: i16 = random(5);
        distance_to(&mut dist, stack_obj);
        let d3: i16 = distance_to(stack_obj);
        temp[2] = r2 + d3;
        clear_motive_changes();
        clear_motive_changes([0, 0, 0, 1, 0, 0x05, 0, 0]);
        let _ = stack_obj.run_functional(1);
        let _ = stack_obj.run_functional_with_icon(1);
        let _ = find_best_object(prep, FindBestFlags::Indoors);
        let _ = burn(BurnMode::Here, BurnFlags::AnyState);
        let _ = look_towards(LookMode::StackObject);
        let _ = drop_onto(0, 1);
        let _ = make_new_character(ev, rel_val, dist, Species::Person);
        set_dynamic_sprite(0, 1);
        let _ = generic_call(GenericRoutine::AddFire, [1]);
        let _ = sim.debit_funds(10, BudgetCategory::Buy);
        let _ = sim.credit_funds(5, BudgetCategory::Build);
        let _ = can_afford(10, BudgetCategory::Buy);
        stack_obj.refresh(RefreshMode::RecountRoom);
        action_label(300, 1);
        show_string(300, 1);
        if expr(temp[0] > 0, 0xff) {
            stack_obj.remove(RemoveFlags::NoYield | RemoveFlags::SkipResets);
        }
        let _ = inc_lt(&mut ev, 5);
        let _ = dec_gt(&mut ev, 0);
        return true;
    }

    #[bhav(id = 4097)]
    fn do_refresh(&mut self) {
        self.refresh(RefreshMode::RecountRoom);
    }
"#,
    );

    let bytes = compile_ok(src);
    assert!(!bytes.is_empty());
    let formatted = format_v2_source(src).expect("fmt ok");
    assert_eq!(compile_ok(&formatted), bytes, "fmt preserves bytes");
}

#[test]
fn requires_mut_ref_on_all_out_params() {
    let cases = [
        ("random(x, 10);", "&mut"),
        ("distance_to(x, stack_obj);", "&mut"),
        ("Distance::to(stack_obj).into(x);", "&mut"),
        ("Rel::from_me().get(x);", "&mut"),
        ("let _ = Rel::from_me().try_get(x);", "&mut"),
        ("let _ = SetToNext::person().step(c);", "&mut"),
        ("Anim::new(1).play(x);", "&mut"),
        ("let _ = Anim::new(1).step(x);", "&mut"),
    ];
    for (stmt, needle) in cases {
        let src = format!(
            r#"#[derive(Default)]
struct MutOutReject {{}}

impl Object for MutOutReject {{
    const NAME: &str = "Mut Out Reject";
    const GUID: u32 = 0x7E00_0420;
}}

impl MutOutReject {{
    #[bhav(id = 4096)]
    fn main(&mut self, sim: &mut Sim, lot: &Lot) {{
        let mut x: i16 = 0;
        let mut c: ObjectId = 0;
        {stmt}
        temp[0] = x;
        let _ = c;
    }}
}}
"#
        );
        let err = compile_err(&src);
        assert!(
            err.contains(needle),
            "statement `{stmt}` expected `{needle}` error, got: {err}"
        );
    }
}

#[test]
fn prelude_verbs_match_builder_bytes_including_inside_cancel_on_abort() {
    let builder_src = wrap_object(
        r#"
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: &mut Sim) -> bool {
        if !Route::to(FRONT).run() {
            return false;
        }
        if !Snap::to(FRONT).run() {
            return false;
        }
        Anim::new(3).play();
        for _ in 0..2 cancel_on_abort {
            if !Route::to(FRONT).run() {
                break;
            }
            if !Snap::to(FRONT).run() {
                break;
            }
            Anim::new(4).play();
        }
        return true;
    }
"#,
    );
    let prelude_src = wrap_object(
        r#"
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: &mut Sim) -> bool {
        if !route_to(FRONT) {
            return false;
        }
        if !snap(FRONT) {
            return false;
        }
        animate(3);
        for _ in 0..2 cancel_on_abort {
            if !route_to(FRONT) {
                break;
            }
            if !snap(FRONT) {
                break;
            }
            animate(4);
        }
        return true;
    }
"#,
    );
    let b1 = compile_ok(builder_src);
    let b2 = compile_ok(prelude_src);
    assert_eq!(
        b1, b2,
        "std::prelude animate/route_to/snap must compile to identical IFF bytes (even inside cancel_on_abort)"
    );
}

#[test]
fn prelude_shorthand_lint_and_fix_and_shadowing() {
    let src = wrap_object(
        r#"
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: &mut Sim) -> bool {
        if !Route::to(FRONT).run() {
            return false;
        }
        if !Snap::to(FRONT).run() {
            return false;
        }
        Anim::new(5).play();
        // With modifiers or out-params: must NOT trigger shorthand lint.
        let mut ev: i16 = 0;
        Anim::new(6).play(&mut ev);
        Anim::new(7).table(1).play();
        let _ = Route::to(FRONT).flags(1).run();
        let _ = Snap::to(FRONT).flags(1).run();
        temp[0] = ev;
        return true;
    }
"#,
    );
    let orig_bytes = compile_ok(src);
    let diags = lint_v2_source(src, "test.antics").expect("lint ok");
    let rules: Vec<&str> = diags.iter().map(|d| d.rule).collect();
    assert!(rules.contains(&PREFER_ROUTE_TO_SHORTHAND), "{rules:?}");
    assert!(rules.contains(&PREFER_SNAP_SHORTHAND), "{rules:?}");
    assert!(rules.contains(&PREFER_ANIMATE_SHORTHAND), "{rules:?}");
    assert_eq!(
        diags
            .iter()
            .filter(|d| matches!(
                d.rule,
                PREFER_ANIMATE_SHORTHAND | PREFER_ROUTE_TO_SHORTHAND | PREFER_SNAP_SHORTHAND
            ))
            .count(),
        3,
        "only the 3 zero-option chains should be flagged: {diags:#?}"
    );

    let fixes: Vec<_> = diags
        .iter()
        .filter(|d| {
            matches!(
                d.rule,
                PREFER_ANIMATE_SHORTHAND | PREFER_ROUTE_TO_SHORTHAND | PREFER_SNAP_SHORTHAND
            )
        })
        .filter_map(|d| d.fix.as_ref())
        .collect();
    let applied = apply_fix_plan_raw(src, &fixes).expect("apply fix ok");
    assert_contains_all(
        &applied.source,
        &["route_to(FRONT)", "snap(FRONT)", "animate(5);"],
    );
    assert_eq!(
        compile_ok(&applied.source),
        orig_bytes,
        "applying shorthand fixes must be byte-identical"
    );

    // Shadowed prelude verbs must work as user functions AND suppress the shorthand lints.
    let shadowed = wrap_object_with(
        r#"fn animate(x: i16) {
    temp[0] = x;
}

fn route_to(x: i16) -> bool {
    temp[1] = x;
    true
}

fn snap(x: i16) -> bool {
    temp[2] = x;
    true
}

"#,
        r#"
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: &mut Sim) {
        animate(1);
        let _ = route_to(2);
        let _ = snap(3);
        Anim::new(4).play();
        let _ = Route::to(FRONT).run();
        let _ = Snap::to(FRONT).run();
    }
"#,
    );
    let _ = compile_ok(shadowed);
    let shadowed_diags = lint_v2_source(shadowed, "test.antics").expect("lint ok");
    for d in &shadowed_diags {
        assert!(
            !matches!(
                d.rule,
                PREFER_ANIMATE_SHORTHAND | PREFER_ROUTE_TO_SHORTHAND | PREFER_SNAP_SHORTHAND
            ),
            "shadowed prelude verb should not trigger shorthand lint: {d:?}"
        );
    }
}

#[test]
fn lifter_emits_builders_mut_out_params_and_prelude_shorthands() {
    let src = wrap_object(
        r#"
    const FRONT: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096, locals = 2)]
    fn act(&mut self, sim: &mut Sim) -> bool {
        if !route_to(FRONT) {
            return false;
        }
        if !snap(FRONT) {
            return false;
        }
        animate(7);
        let mut r: i16 = 0;
        random(&mut r, 10);
        Rel::from_me().get(&mut r);
        temp[0] = r;
        return true;
    }
"#,
    );
    let bytes = compile_ok(src);
    let iff = Iff::parse(bytes).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift ok");
    assert!(
        report.compiled,
        "lifted file must compile:\n{}",
        report.source
    );
    // expected route_to shorthand
    // expected snap shorthand
    // expected animate shorthand
    // expected a random draw value
    // expected Rel::from_me().get() (the value form since v3.3 Wave 7C-2)
    assert_contains_all(
        &report.source,
        &[
            "route_to(0)",
            "snap(0)",
            "animate(7);",
            " = random(",
            " = Rel::from_me().get();",
        ],
    );
    assert!(
        !report.source.contains("random_into(") && !report.source.contains("relationship("),
        "legacy spellings should not appear:\n{}",
        report.source
    );
}

#[test]
fn round1_review_p1_and_p2_regressions() {
    // P1-1a: `distance_to(&mut stack_obj.attr[0], select(other, entry))` snapshots the borrowed
    // stack_obj handle BEFORE `select` moves `stack_obj` to `entry`, so it writes to `other`,
    // never to `entry` (even under `&self`).
    let src_p1_1a = wrap_probe_with(
        r#"fn select(ret: ObjectId, move_to: ObjectId) -> ObjectId {
    stack_obj = move_to;
    ret
}

"#,
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4096)]
    fn check(&self, sim: &mut Sim) {
        let entry: ObjectId = self;
        let other: ObjectId = sim;
        stack_obj = other;
        distance_to(&mut stack_obj.attr[0], select(other, entry));
    }
"#,
    );
    // The destination's object is saved before the target moves the cursor, as here.
    let by_hand = src_p1_1a.replace(
        "fn check(&self, sim: &mut Sim)",
        "fn check(&mut self, sim: &mut Sim)",
    ).replace(
        "        distance_to(&mut stack_obj.attr[0], select(other, entry));",
        "        let out = stack_obj;\n        let t = select(other, entry);\n        distance_to(&mut temp[0], t);\n        let after = stack_obj;\n        stack_obj = out;\n        stack_obj.attr[0] = temp[0];\n        stack_obj = after;",
    );
    let (typed, by_hand) = (tree_4096(src_p1_1a), tree_4096(&by_hand));
    let ctx = LiveContext::default();
    for (x, y) in [(&typed, &by_hand), (&by_hand, &typed)] {
        let r = check_bhav_live_equivalent(x, &ctx, y, &ctx, &behavioral());
        assert!(matches!(r, EquivResult::Equivalent { .. }), "{r:?}");
    }
    // P1-1b: `distance_to(&mut sim.person[temp[0]], stack_obj)` rejects temp-indexed destination
    // because `get_distance_to` overwrites `temp[0]` before the store.
    let err_p1_1b = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn check(&mut self, sim: &mut Sim)",
        "distance_to(&mut sim.person[temp[0]], stack_obj);",
    ));
    assert!(
        err_p1_1b.contains("constant")
            || err_p1_1b.contains("borrow")
            || err_p1_1b.contains("index"),
        "expected temp-indexed destination refusal, got: {err_p1_1b}"
    );

    // P1-2: `Rel::flags(...)` rejects bit 0x04 (write) on modern Rel and bit 0x01
    // (fail-if-missing) on all Rel forms so getters cannot silently write or alter missing-row
    // behavior.
    let err_rel_write = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim)",
        r#"
        let mut score: i16 = 0;
        Rel::from_me().flags(4).get(&mut score);
"#,
    ));
    // expected 0x04 write-bit refusal, got
    assert_contains_all(&err_rel_write, &["0x04"]);
    let err_rel_missing = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim)",
        r#"
        let mut score: i16 = 0;
        Rel::from_me().flags(1).get(&mut score);
"#,
    ));
    // expected 0x01 fail-if-missing refusal, got
    assert_contains_all(&err_rel_missing, &["0x01"]);

    // P1-3: `PlaySound::new(ding).on(self).play()` inside positive and negated conditions saves
    // and restores `stack_obj` around `__self_obj` when the Sim tree moves `stack_obj`.
    let src_p1_3 = wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    const ding: Sound = Sound::preset("ui_click");

    #[bhav(id = 4096)]
    fn probe(&mut self, sim: &mut Sim, lot: &Lot) {
        SetToNext::all().step();
        if PlaySound::new(ding).on(self).play() {
            self.n = 1;
        }
        if !PlaySound::new(ding).on(self).play() {
            self.n = 2;
        }
    }
"#,
    );
    // Both conditions play on the saved self object and put the cursor back, as here.
    let by_hand = src_p1_3.replace(
        "        SetToNext::all().step();\n        if PlaySound::new(ding).on(self).play() {\n            self.n = 1;\n        }\n        if !PlaySound::new(ding).on(self).play() {\n            self.n = 2;\n        }",
        "        let s = stack_obj;\n        SetToNext::all().step();\n        let mut snd: i16 = 0;\n        let pre = stack_obj;\n        stack_obj = s;\n        if PlaySound::new(ding).on(stack_obj).play() {\n            snd = 1;\n        }\n        stack_obj = pre;\n        if snd != 0 {\n            snd = stack_obj;\n            stack_obj = s;\n            stack_obj.attr[0] = 1;\n            stack_obj = snd;\n        }\n        snd = 0;\n        stack_obj = s;\n        if PlaySound::new(ding).on(stack_obj).play() {\n            snd = 1;\n        }\n        if snd == 0 {\n            stack_obj = s;\n            stack_obj.attr[0] = 2;\n        }",
    );
    assert_eq!(
        format!("{:?}", tree_4096(src_p1_3)),
        format!("{:?}", tree_4096(&by_hand))
    );

    // P1-4: `let _ = Anim::...play_events(|event| { SetToNext::all().step(); });` tracks cursor
    // movement inside the closure body so a following `self.graphic = 1;` writes to `__self_obj`.
    let src_p1_4 = wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim, lot: &Lot)",
        r#"
        for event in Anim::new(1).table(1).event_param() {
            SetToNext::all().step();
        }
        self.graphic = 1;
"#,
    );
    // The cursor is saved before the loop and put back for the write, as here.
    assert_eq!(
        format!("{:?}", tree_4096(src_p1_4)),
        format!(
            "{:?}",
            tree_4096(wrap_tree(
                "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim, lot: &Lot)",
                r#"
        let s = stack_obj;
        for event in Anim::new(1).table(1).event_param() {
            SetToNext::all().step();
        }
        stack_obj = s;
        stack_obj.graphic = 1;
"#,
            ))
        )
    );

    // P2-1: `Rel::legacy().get(&mut score)` rejects immutable named BHAV parameter `score`, while
    // the same call on `mut score` compiles cleanly.
    let err_p2_1 = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim, score: i16)",
        "Rel::from_me().legacy().get(&mut score);",
    ));
    assert!(
        err_p2_1.contains("immutable") && err_p2_1.contains("mut score"),
        "expected immutable named param refusal, got: {err_p2_1}"
    );
    compile_ok(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim, mut score: i16)",
        "Rel::from_me().legacy().get(&mut score);",
    ));

    // P2-2: A user BHAV named `route_to` shadows `std::prelude::route_to` during specialization
    // too, so argument evaluation order is preserved (arg 0 evaluated before arg 1's `if`).
    let src_p2_2 = wrap_object(
        r#"
    #[bhav(id = 4100)]
    fn route_to(me: &mut Actor, a: i16, b: i16) {}

    #[bhav(id = 4096)]
    fn caller(&mut self) {
        route_to(
            me,
            1 / temp[0],
            if stack_obj.attr[2] > 0 {
                1
            } else {
                2
            }
        );
    }
"#,
    );
    // Arg 0 is evaluated before arg 1's condition, as written out here.
    let by_hand = src_p2_2.replace(
        "        route_to(\n            me,\n            1 / temp[0],\n            if stack_obj.attr[2] > 0 {\n                1\n            } else {\n                2\n            }\n        );",
        "        let mut a = 1;\n        a /= temp[0];\n        let b = a;\n        if stack_obj.attr[2] > 0 {\n            a = 1;\n        } else {\n            a = 2;\n        }\n        route_to(me, b, a);",
    );
    assert_eq!(compile_ok(src_p2_2), compile_ok(&by_hand));

    // P2-3: `Rel::get(&mut x)` initializes `x`; `if Rel::try_get(&mut x) {}` does not.
    let rel_get_src = wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim) -> bool",
        r#"
        let x: i16;
        Rel::from_me().get(&mut x);
        x > 0
"#,
    );
    let diags_get = lint_v2_source(rel_get_src, "rel_get.antics").expect("lint ok");
    assert!(
        !diags_get
            .iter()
            .any(|d| d.rule == "uninitialized_local_read"),
        "Rel::get(&mut x) always writes x on normal exit: {diags_get:?}"
    );
    let rel_try_join_src = wrap_tree(
        "#[bhav(id = 4096)] fn probe(&mut self, sim: &mut Sim) -> bool",
        r#"
        let x: i16;
        if Rel::from_me().try_get(&mut x) {}
        x > 0
"#,
    );
    let diags_try = lint_v2_source(rel_try_join_src, "rel_try.antics").expect("lint ok");
    assert!(
        diags_try
            .iter()
            .any(|d| d.rule == "uninitialized_local_read"),
        "expected uninitialized_local_read after empty `if Rel::try_get(&mut x) {{}}`: {diags_try:?}"
    );

    // P2-4: Zero-temp behavioral rewrite of `random(&mut temp[0], 5); dst = temp[0];` with a
    // tracked local destination emits `random(&mut dst, 5)` (not removed `random_into`) and
    // compiles + proves equivalent.
    let src_p2_4 = wrap_tree(
        r#"#[interaction("Roll")] fn roll(&mut self, sim: &mut Sim)"#,
        r#"
        #[slot(0)] let mut dst: i16 = 0;
        random(&mut temp[0], 5);
        dst = temp[0];
        temp[0] = 0;
        if dst > 2 {
            return true;
        }
        return false;
"#,
    );
    let bytes = compile_ok(src_p2_4);
    let iff = Iff::parse(bytes).expect("parse iff");
    let report = decompile_iff_to_v2_report(
        &iff,
        &DecompileV2Options {
            behavioral: true,
            ..DecompileV2Options::default()
        },
    )
    .expect("beh lift ok");
    assert!(report.compiled, "beh lift must compile:\n{}", report.source);
    // must never emit removed random_into
    lacks(&report.source, &["random_into("]);
    assert!(
        !report.source.contains("random(&mut temp[")
            && !report.source.contains("temp[0] = random("),
        "expected dead temp[0] in random to fold directly into local:\n{}",
        report.source
    );
    // expected the draw folded into a local, `x = random(5)`
    assert_contains_all(&report.source, &[" = random(5)"]);

    // P2-5: `Reach::new(0).run()` works both as an `if` condition and as a `bool` binding.
    compile_ok(wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4096)]
    fn probe(&mut self, sim: &mut Sim) {
        if Reach::new(0).run() {
            self.n = 1;
        }
        let ok: bool = Reach::new(0).moves().run();
        if !ok {
            self.n = 2;
        }
    }
"#,
    ));
}

#[test]
fn round2_review_p1_and_p2_regressions() {
    // R2-P1: Animation handler loop joins pre-loop cursor facts (0-event completion) and
    // rechecks widened cursor facts on a second event iteration.
    // Case A: zero-event clip skips handler -> `stack_obj` still aliases `&self` after loop.
    let err_zero_ev = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim)",
        r#"
        for _ev in Anim::new(0).event_param() {
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
"#,
    ));
    assert!(
        err_zero_ev.contains("&self") || err_zero_ev.contains("immutable"),
        "expected &self mutability rejection after 0-event anim handler: {err_zero_ev}"
    );

    // Case B: handler starts with foreign cursor, mutates `stack_obj`, then restores `stack_obj = self`
    // -> second event iteration would mutate `&self`!
    let err_second_ev = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim)",
        r#"
        stack_obj = sim;
        for _ev in Anim::new(1).events(2).event_param() {
            stack_obj.attr[0] = 1;
            stack_obj = self;
        }
"#,
    ));
    assert!(
        err_second_ev.contains("&self") || err_second_ev.contains("immutable"),
        "expected &self mutability rejection on second event iteration: {err_second_ev}"
    );

    // R2-P2-1: Relationship initialization analysis across short-circuit `&&`/`||` and stored flags.
    let lint_has_uninit = |body: &str| {
        let src = format!(
            "#[derive(Default)]\nstruct RelInitProbe {{}}\n\nimpl Object for RelInitProbe {{\n    const NAME: &str = \"Rel Init Probe\";\n    const GUID: u32 = 0x7E00_0462;\n}}\n\nimpl RelInitProbe {{\n    #[bhav(id = 4096)]\n    fn probe(&mut self, sim: &mut Sim, ready: bool) -> bool {{\n{body}\n    }}\n}}\n"
        );
        lint_v2_source(&src, "rel_init.antics")
            .expect("lint ok")
            .iter()
            .any(|d| d.rule == "uninitialized_local_read")
    };
    // Valid: `ready && try_get(&mut x)` guarantees `x` in `then` branch and later `&&` RHS.
    assert!(
        !lint_has_uninit(
            "        let x: i16;\n        if ready && Rel::from_me().try_get(&mut x) && x > 0 {\n            return true;\n        }\n        false"
        ),
        "ready && try_get(&mut x) && x > 0 must not warn"
    );
    // Valid: `!try_get(&mut x) || x == 0` guarantees `x` on RHS of `||` and after early return.
    assert!(
        !lint_has_uninit(
            "        let x: i16;\n        if !Rel::from_me().try_get(&mut x) || x == 0 {\n            return false;\n        }\n        x > 0"
        ),
        "!try_get(&mut x) || x == 0 must not warn"
    );
    // Valid: `!ready || !try_get(&mut x)` guarantees `x` on false edge after early return.
    assert!(
        !lint_has_uninit(
            "        let x: i16;\n        if !ready || !Rel::from_me().try_get(&mut x) {\n            return true;\n        }\n        x > 0"
        ),
        "!ready || !try_get(&mut x) early return must not warn"
    );
    // Valid: stored flag `let ok = Rel::from_me().try_get(&mut x); if ok { return x > 0; }`.
    assert!(
        !lint_has_uninit(
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        if ok {\n            return x > 0;\n        }\n        false"
        ),
        "stored try_get flag guarded by `if ok` must not warn"
    );
    // Invalid: `let ok = ready && Rel::from_me().get(&mut x); return x > 0;` skips `get` when `!ready`.
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        let ok = ready && Rel::from_me().get(&mut x);\n        let _ = ok;\n        x > 0"
        ),
        "short-circuited RHS Rel::get must warn when read unconditionally"
    );
    // Invalid: `try_get(&mut x) || ready` may enter `then` via `ready` with `x` unwritten.
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        if Rel::from_me().try_get(&mut x) || ready {\n            return x > 0;\n        }\n        false"
        ),
        "try_get || ready must warn in `then` branch"
    );
    // Invalid: mutating `ok` invalidates its tracked write fact.
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        ok = ready;\n        if ok {\n            return x > 0;\n        }\n        false"
        ),
        "reassigned flag must not suppress uninitialized_local_read"
    );

    // R2-P2-2: Animation event writes and closure bodies are conditional.
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        for _ev in Anim::new(0).event_param() {\n            x = 1;\n        }\n        x > 0"
        ),
        "play_events closure write must not suppress uninitialized_local_read"
    );
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        let _ = Anim::new(1).events(2).step(&mut x);\n        x > 0"
        ),
        "Anim::step(&mut x) completion does not guarantee x was written"
    );
    assert!(
        lint_has_uninit(
            "        let x: i16;\n        if Anim::new(1).events(2).step(&mut x) {\n            return x > 0;\n        }\n        false"
        ),
        "Anim::step(&mut x) true branch (completion) leaves x unwritten"
    );
    assert!(
        !lint_has_uninit(
            "        let x: i16;\n        while !Anim::new(1).events(2).step(&mut x) {\n            if x > 0 {\n                return true;\n            }\n        }\n        false"
        ),
        "`while !Anim::step(&mut x)` writes x on every loop iteration"
    );

    // R2-P2-3: Receiver-taking `#[bhav]` methods named `route_to`/`animate`/`snap` leave bare
    // `std::prelude` calls reachable while `self.<method>(...)` still calls the BHAV.
    let src_r2_p2_3 = wrap_object(
        r#"
    #[bhav(id = 4096)]
    fn route_to(&self, sim: &mut Sim) -> bool {
        true
    }

    #[bhav(id = 4097)]
    fn animate(&self, sim: &mut Sim) -> bool {
        true
    }

    #[bhav(id = 4098)]
    fn snap(&self, sim: &mut Sim) -> bool {
        true
    }

    #[interaction("Use Both")]
    fn use_both(&mut self, sim: &mut Sim) {
        route_to(0)?;
        animate(1);
        snap(0)?;
        let _ = self.route_to(sim);
        let _ = self.animate(sim);
        let _ = self.snap(sim);
    }
"#,
    );
    // The bare calls are the prelude verbs: they build as the builders do.
    assert_eq!(
        compile_ok(src_r2_p2_3),
        compile_ok(
            &src_r2_p2_3
                .replace("route_to(0)?;", "Route::to(0).run()?;")
                .replace("animate(1);", "Anim::new(1).play();")
                .replace("snap(0)?;", "Snap::to(0).run()?;")
        )
    );
    let compiled = compile_v2_source("test.antics", src_r2_p2_3, &PackResolverConfig::default())
        .expect("compiles");
    let use_both = compiled
        .behaviors
        .values()
        .find(|b| b.label == "UseBoth")
        .expect("the interaction's tree");
    let calls: Vec<u16> = use_both.instructions.iter().map(|i| i.opcode).collect();
    assert_eq!(&calls[calls.len() - 3..], [4096, 4097, 4098], "{calls:?}");

    // R2-P2-4: Two-argument `random(&mut x, n)` in bool value position is refused: the draw
    // never fails, so it has no result to read (v3.1 Wave 2B).
    let err_r2_p2_4 = compile_err(wrap_probe(
        &["n: i16 = 0"],
        "",
        r#"
    #[bhav(id = 4096)]
    fn probe(&mut self, sim: &mut Sim) {
        let mut x: i16 = 0;
        let ok: bool = random(&mut x, 5);
        if ok {
            self.n = x;
        }
    }
"#,
    ));
    // expected the never-fails refusal
    assert_contains_all(&err_r2_p2_4, &["'random' never fails"]);

    // R2-P2-5: `Rel::legacy()` rejects `.local(...)`, while `Rel::between(stack_obj, who).legacy()`
    // still compiles.
    let err_legacy_local = compile_err(wrap_tree(
        "#[bhav(id = 4096, args = 1)] fn probe(&mut self, sim: &mut Sim, mut out: i16)",
        "Rel::from_me().local(unknown_var).legacy().get(&mut out);",
    ));
    // expected Rel::legacy() to reject .local()
    assert_contains_all(&err_legacy_local, &["does not take '.local()'"]);
    compile_ok(wrap_tree(
        "#[bhav(id = 4096, args = 2)] fn probe(&mut self, sim: &mut Sim, who: i16, mut out: i16)",
        "Rel::between(stack_obj, who).legacy().get(&mut out);",
    ));
}

#[test]
fn round3_review_p1_and_p2_regressions() {
    // R3-P1: Animation handler `break` and `continue` propagate cursor facts past later
    // `stack_obj = sim;` reassignments (both after loop exit and on the next event iteration).
    let err_break = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool)",
        r#"
        stack_obj = sim;
        for _ev in Anim::new(1).events(2).event_param() {
            if cond {
                stack_obj = self;
                break;
            }
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
"#,
    ));
    assert!(
        err_break.contains("&self") || err_break.contains("immutable"),
        "expected &self rejection after handler `break` with `stack_obj = self`: {err_break}"
    );

    let err_continue = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool)",
        r#"
        stack_obj = sim;
        for _ev in Anim::new(1).events(2).event_param() {
            stack_obj.attr[0] = 1;
            if cond {
                stack_obj = self;
                continue;
            }
            stack_obj = sim;
        }
"#,
    ));
    assert!(
        err_continue.contains("&self") || err_continue.contains("immutable"),
        "expected &self rejection on next event after handler `continue` with `stack_obj = self`: {err_continue}"
    );

    // R3-P2-1, R3-P2-2, R3-P2-3: Lint definite-init regressions.
    let lint_has_uninit = |extra: &str, body: &str| {
        let src = format!(
            "{extra}\n#[derive(Default)]\nstruct R3LintProbe {{}}\n\nimpl Object for R3LintProbe {{\n    const NAME: &str = \"R3 Lint Probe\";\n    const GUID: u32 = 0x7E00_0472;\n}}\n\nimpl R3LintProbe {{\n    #[bhav(id = 4096)]\n    fn probe(&mut self, sim: &mut Sim, ready: bool) -> bool {{\n{body}\n    }}\n}}\n"
        );
        lint_v2_source(&src, "r3_lint.antics")
            .expect("lint ok")
            .iter()
            .any(|d| d.rule == "uninitialized_local_read")
    };

    // R3-P2-1a: `reset(&mut ok) && ok` invalidates `ok` before RHS `ok` is checked.
    assert!(
        lint_has_uninit(
            "fn reset(v: &mut bool) -> bool { *v = true; true }",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        if reset(&mut ok) && ok {\n            return x > 0;\n        }\n        false"
        ),
        "mutating ok on LHS of && must invalidate ok on RHS"
    );

    // R3-P2-1b: Handler setting `ok = true` on one event must invalidate `ok` on the next event.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        for _ev in Anim::new(1).events(2).event_param() {\n            if ok {\n                sim.person[1] = x;\n            }\n            ok = true;\n        }\n        false"
        ),
        "mutating ok inside an event loop must invalidate ok across iterations"
    );

    // R3-P2-2a: `try_get(&mut x) || get(&mut x)` writes `x` on both boolean exits.
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        let _ = Rel::from_me().try_get(&mut x) || Rel::from_me().get(&mut x);\n        x > 0"
        ),
        "try_get || get writes x on every path and must not warn"
    );

    // R3-P2-2b: `let ok = if ready { try_get(&mut x) } else { false }; if ok { return x > 0; }`.
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        let ok = if ready { Rel::from_me().try_get(&mut x) } else { false };\n        if ok {\n            return x > 0;\n        }\n        false"
        ),
        "if-expr joining try_get with false guarantees x when ok is true"
    );

    // R3-P2-3: Positive `.events(1)` on `Anim::play(&mut x)` does
    // not guarantee a write after resuming an already-playing clip.
    assert!(
        lint_has_uninit(
            "",
            "        let prior: i16;\n        let _ = Anim::new(1).events(1).step(&mut prior);\n        let x: i16;\n        Anim::new(1).events(1).play(&mut x);\n        x > 0"
        ),
        "reading x after Anim::play(&mut x) must warn"
    );
}

#[test]
fn round4_review_p1_p2_and_p3_regressions() {
    // R4-P1-1: Discarded jumps (`if false { stack_obj = self; break/continue; }`) do not leak
    // cursor facts into enclosing anim handlers, labelled blocks, or `while` loops.
    compile_ok(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool)",
        r#"
        stack_obj = sim;
        for _ev in Anim::new(1).events(2).event_param() {
            if false {
                stack_obj = self;
                break;
            }
        }
        stack_obj.attr[0] = 1;
        'b: {
            if false {
                stack_obj = self;
                break 'b;
            }
        }
        stack_obj.attr[0] = 2;
        while cond {
            stack_obj.attr[0] = 3;
            if false {
                stack_obj = self;
                continue;
            }
            break;
        }
        stack_obj.attr[0] = 4;
"#,
    ));

    // R4-P1-2: Range loops propagate live `break` and `continue` cursor facts.
    let err_range_break = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool)",
        r#"
        stack_obj = sim;
        for _i in 0..3 {
            if cond {
                stack_obj = self;
                break;
            }
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
"#,
    ));
    assert!(
        err_range_break.contains("&self") || err_range_break.contains("immutable"),
        "expected &self rejection after range loop `break` with `stack_obj = self`: {err_range_break}"
    );

    let err_range_continue = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool)",
        r#"
        stack_obj = sim;
        for _i in 0..3 {
            stack_obj.attr[0] = 1;
            if cond {
                stack_obj = self;
                continue;
            }
            stack_obj = sim;
        }
"#,
    ));
    assert!(
        err_range_continue.contains("&self") || err_range_continue.contains("immutable"),
        "expected &self rejection on next iteration after range loop `continue`: {err_range_continue}"
    );

    let lint_has_uninit = |extra: &str, body: &str| {
        let src = format!(
            "{extra}\n#[derive(Default)]\nstruct R4LintProbe {{}}\n\nimpl Object for R4LintProbe {{\n    const NAME: &str = \"R4 Lint Probe\";\n    const GUID: u32 = 0x7E00_0478;\n}}\n\nimpl R4LintProbe {{\n    #[bhav(id = 4096)]\n    fn probe(&mut self, sim: &mut Sim, ready: bool, n: i16) -> bool {{\n{body}\n    }}\n}}\n"
        );
        lint_v2_source(&src, "r4_lint.antics")
            .expect("lint ok")
            .iter()
            .any(|d| d.rule == "uninitialized_local_read")
    };

    // R4-P2-1: Scrutinee / `for` bound / `if` initializer mutations invalidate stored flags.
    assert!(
        lint_has_uninit(
            "fn bump(v: &mut bool) -> i16 { *v = true; 0 }",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        match bump(&mut ok) {\n            0 => {\n                if ok {\n                    return x > 0;\n                }\n            }\n            _ => {}\n        }\n        false"
        ),
        "match stmt scrutinee mutating ok must invalidate ok in arms"
    );
    assert!(
        lint_has_uninit(
            "fn bump(v: &mut bool) -> i16 { *v = true; 0 }",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        let _v = match bump(&mut ok) {\n            0 => if ok { x } else { 0 },\n            _ => 0,\n        };\n        false"
        ),
        "match expr scrutinee mutating ok must invalidate ok in arms"
    );
    assert!(
        lint_has_uninit(
            "fn bump(v: &mut bool) -> i16 { *v = true; 2 }",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        for _i in 0..bump(&mut ok) {\n            if ok {\n                return x > 0;\n            }\n        }\n        false"
        ),
        "for bound mutating ok must invalidate ok in loop body"
    );
    assert!(
        lint_has_uninit(
            "fn flip(v: &mut bool) -> bool { *v = true; true }",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        let _v = if flip(&mut ok) {\n            if ok {\n                return x > 0;\n            }\n            return false;\n        } else {\n            0\n        };\n        false"
        ),
        "if-expr cond mutating ok must invalidate ok in diverging arm"
    );

    // R4-P2-2: Conditional short-circuit writes inside one match arm or a 0-iteration `for` body
    // must not escape to suppress a later uninitialized read.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        match n {\n            0 => {\n                let _ = true && Rel::from_me().get(&mut x);\n            }\n            _ => {}\n        }\n        x > 0"
        ),
        "write in one match stmt arm must not suppress post-match uninitialized read"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        let _v = match n {\n            0 => true && Rel::from_me().get(&mut x),\n            _ => false,\n        };\n        x > 0"
        ),
        "write in one match expr arm must not suppress post-match uninitialized read"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        for _i in 0..n {\n            let _ = true && Rel::from_me().get(&mut x);\n        }\n        x > 0"
        ),
        "write in potentially 0-iteration for loop must not suppress post-loop uninitialized read"
    );

    // R4-P2-3 / R5-P3: Deeply nested alternating `&&`/`||` with an uninitialized local AND a live
    // stored flag stays strictly O(N) linear time (60 levels would blow up exponentially or
    // quadratically without single-pass in-place flag propagation).
    let mut chain = String::from("ready");
    for i in 0..60 {
        let op = if i % 2 == 0 { "&&" } else { "||" };
        chain = format!("({chain} {op} ready)");
    }
    assert!(
        lint_has_uninit(
            "",
            &format!(
                "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        if {chain} {{ let _ = ok; return x > 0; }}\n        false"
            )
        ),
        "deep alternating boolean chain with uninit x and live flag should warn in linear time"
    );

    // R4-P3: Dead short-circuit operands (`false && x > 0`, `true || x > 0`) do not warn.
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        while false && x > 0 {}\n        false"
        ),
        "dead RHS of `false && x > 0` must not trigger uninitialized_local_read"
    );
}

#[test]
fn round5_review_p1_and_p2_regressions() {
    // R5-P1-1: Loop recheck preserves live jumps to nested labelled blocks created inside the
    // recheck while still isolating enclosing scopes during `if false`.
    let err_nested_break = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, cond: bool, flag: bool)",
        r#"
        stack_obj = sim;
        while cond {
            'inner: {
                if flag {
                    break 'inner;
                }
                stack_obj = sim;
            }
            stack_obj.attr[0] = 1;
            if flag {
                stack_obj = self;
                continue;
            }
            stack_obj = sim;
        }
"#,
    ));
    assert!(
        err_nested_break.contains("&self") || err_nested_break.contains("immutable"),
        "expected &self rejection when recheck enters nested `break 'inner;` carrying `self`: {err_nested_break}"
    );

    // R5-P1-2: `for ... else` separates exhaustion (`else`) cursor state from `break` cursor state.
    // Case A: `break` carrying `stack_obj = self` does NOT poison `else` (which only runs on exhaustion).
    compile_ok(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, lot: &Lot, cond: bool)",
        r#"
        stack_obj = sim;
        for _o in lot.objects() {
            if cond {
                stack_obj = self;
                break;
            }
        } else {
            stack_obj.attr[0] = 1;
        }
"#,
    ));
    // Case B: `stack_obj = sim;` in `else` does NOT erase a `break` carrying `stack_obj = self`.
    let err_forelse_after = compile_err(wrap_tree(
        "#[bhav(id = 4096)] fn probe(&self, sim: &mut Sim, lot: &Lot, cond: bool)",
        r#"
        stack_obj = sim;
        for _o in lot.objects() {
            if cond {
                stack_obj = self;
                break;
            }
        } else {
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
"#,
    ));
    assert!(
        err_forelse_after.contains("&self") || err_forelse_after.contains("immutable"),
        "expected &self rejection after `for ... else` whose `break` leaves `stack_obj = self`: {err_forelse_after}"
    );

    let lint_has_uninit = |extra: &str, body: &str| {
        let src = format!(
            "{extra}\n#[derive(Default)]\nstruct R5LintProbe {{}}\n\nimpl Object for R5LintProbe {{\n    const NAME: &str = \"R5 Lint Probe\";\n    const GUID: u32 = 0x7E00_0483;\n}}\n\nimpl R5LintProbe {{\n    #[bhav(id = 4096)]\n    fn probe(&mut self, sim: &mut Sim, lot: &Lot, ready: bool, n: i16) -> bool {{\n{body}\n    }}\n}}\n"
        );
        lint_v2_source(&src, "r5_lint.antics")
            .expect("lint ok")
            .iter()
            .any(|d| d.rule == "uninitialized_local_read")
    };

    // R5-P2-1: `for ... else` invalidates flags mutated in the loop body before scanning `else`.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        let ok = Rel::from_me().try_get(&mut x);\n        for _o in lot.objects() {\n            ok = true;\n        } else {\n            if ok {\n                return x > 0;\n            }\n        }\n        false"
        ),
        "for-body mutation of ok must invalidate ok in else exhaustion block"
    );

    // R5-P2-2: Outward `break 'done;` inside `if`-expr, `match`-expr, and `match`-stmt does not
    // suppress uninitialized read after `'done`.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        'done: {\n            let _ = if ready {\n                break 'done;\n            } else {\n                Rel::from_me().get(&mut x)\n            };\n        }\n        x > 0"
        ),
        "if-expr `break 'done` arm must not count as writing x after 'done"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        'done: {\n            let _ = match n {\n                0 => {\n                    break 'done;\n                }\n                _ => Rel::from_me().get(&mut x),\n            };\n        }\n        x > 0"
        ),
        "match-expr `break 'done` arm must not count as writing x after 'done"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        'done: {\n            match n {\n                0 => {\n                    break 'done;\n                }\n                _ => {\n                    x = 1;\n                }\n            }\n        }\n        x > 0"
        ),
        "match-stmt `break 'done` arm must not count as writing x after 'done"
    );

    // R5-P2-3: Conditional write (`if ready { x = 1; }`) inside a match arm is MayWrite, not
    // definite Write, so post-match read still warns.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        match n {\n            0 => {\n                if ready {\n                    x = 1;\n                }\n            }\n            _ => {\n                x = 2;\n            }\n        }\n        x > 0"
        ),
        "conditional write in one match arm must not count as definite initialization"
    );

    // R5-P2-4a: Exhaustive closed enum match where every arm assigns `x` does not warn.
    assert!(
        !lint_has_uninit(
            "enum Mode { Off = 0, On = 1 }",
            "        let x: i16;\n        let m = if ready { Mode::On } else { Mode::Off };\n        match m {\n            Mode::Off => {\n                x = 1;\n            }\n            Mode::On => {\n                x = 2;\n            }\n        }\n        x > 0"
        ),
        "exhaustive enum match initializing x in all arms must not warn"
    );

    // R5-P2-4b: `for ... else` with no `break` whose `else` assigns `x` does not warn.
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        for _o in lot.objects() {\n        } else {\n            x = 1;\n        }\n        x > 0"
        ),
        "no-break for...else that definitely writes x in else must not warn"
    );

    // Labelled `break` out of a loop guard initializes `x` inside the loop after the guard,
    // while still flagging an unassigned read after the target label.
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        'b1: {\n            while ready {\n                if Anim::new(1).step(&mut x) {\n                    break 'b1;\n                }\n                if x == 103 {\n                    return true;\n                }\n            }\n        }\n        false"
        ),
        "post-guard read inside loop after `if Anim::step(&mut x) {{ break 'b1; }}` is initialized"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        'b1: {\n            while ready {\n                if Anim::new(1).step(&mut x) {\n                    break 'b1;\n                }\n            }\n        }\n        x > 0"
        ),
        "read after 'b1 after `break 'b1` on unwritten edge must still warn"
    );
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        loop {\n            if !Rel::from_me().try_get(&mut x) {\n                break;\n            }\n            if x == 1 {\n                return true;\n            }\n        }\n        x > 0"
        ),
        "read after loop after `break` on unwritten edge must warn"
    );

    // Strict definite-init: a flag-guarded loop-carried `if first == 0 { best = ...; } else if n < best`
    // is NOT definitely initialized without an initializer on `best` (matching Rust E0381).
    assert!(
        lint_has_uninit(
            "",
            "        let mut first = 0;\n        let best: i16;\n        while ready {\n            if first == 0 {\n                best = n;\n                first = 1;\n            } else if n < best {\n                best = n;\n            }\n        }\n        false"
        ),
        "flag-guarded loop-carried accumulator without initializer must report uninitialized_local_read"
    );
}

#[test]
fn round6_review_p1_and_p2_regressions() {
    // R6-P1a: `for ... else` second-iteration `break` carrying `stack_obj = self` must still be
    // rejected after a diverging `else` on `&self`.
    let for_second_iter_break = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        let again = false;
        for _o in lot.objects() {
            if again {
                break;
            }
            again = true;
            stack_obj = self;
        } else {
            return;
        }
        stack_obj.attr[0] = 1;
    }
"#,
    );
    let err = compile_err(for_second_iter_break);
    assert!(
        err.contains("&self") || err.contains("immutable"),
        "expected &self error, got: {err}"
    );

    // R6-P1b: Second-iteration `break 'outer` inside a loop recheck must propagate its widened
    // `stack_obj = self` cursor fact to `'outer`.
    let outer_second_iter_break = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        let again = false;
        'outer: {
            for _o in lot.objects() {
                if again {
                    break 'outer;
                }
                again = true;
                stack_obj = self;
            }
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
    }
"#,
    );
    let err = compile_err(outer_second_iter_break);
    assert!(
        err.contains("&self") || err.contains("immutable"),
        "expected &self error, got: {err}"
    );

    // R6-P1c: Exhaustive `match` whose arms all `break` leaves the `for` body, so its dead
    // post-match state does not leak into `else`.
    let match_all_break_else_safe = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot, tag: i16) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        for _o in lot.objects() {
            match tag {
                0 => {
                    stack_obj = self;
                    break;
                }
                _ => {
                    stack_obj = self;
                    break;
                }
            }
        } else {
            stack_obj.attr[0] = 1;
        }
    }
"#,
    );
    let _ = compile_ok(match_all_break_else_safe);

    let lint_has_uninit = |extra: &str, body: &str| -> bool {
        let src = format!(
            "struct SynthR6Lint {{\n    v: i16,\n}}\n\nimpl Default for SynthR6Lint {{\n    fn default() -> Self {{\n        Self {{\n            v: 0,\n        }}\n    }}\n}}\n\nimpl Object for SynthR6Lint {{\n    const NAME: &str = \"Synth R6 Lint\";\n    const GUID: u32 = 0x7E17_0063;\n    const PRICE: u16 = 1;\n}}\n\nimpl SynthR6Lint {{\n{extra}\n\n    #[bhav]\n    fn probe(&mut self, sim: &mut Sim, ready: bool, n: i16) -> bool {{\n{body}\n    }}\n}}\n"
        );
        lint_v2_source(&src, "r6_lint.antics")
            .expect("lint ok")
            .iter()
            .any(|d| d.rule == "uninitialized_local_read")
    };

    // R6-P2-1: `if first { return x > 0; } else { x = 1; }` inside a loop must warn on first iter.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        let first = true;\n        for _o in lot.objects() {\n            if first {\n                return x > 0;\n            } else {\n                x = 1;\n            }\n        }\n        false"
        ),
        "first-iteration read in then-branch of loop must trigger uninitialized_local_read"
    );

    // R6-P2-2a: `if let Some(_) = ... { x = 1; }` followed by `break` must NOT count as definite
    // write covering the `break` in `for ... else`.
    assert!(
        lint_has_uninit(
            "    #[bhav]\n    #[ret(temp = 0)]\n    fn maybe_one(&self) -> Option<i16> {\n        if self.v > 0 { return Some(1); }\n        None\n    }",
            "        let x: i16;\n        for _o in lot.objects() {\n            if let Some(_) = self.maybe_one() {\n                x = 1;\n            }\n            break;\n        } else {\n            x = 2;\n        }\n        x > 0"
        ),
        "one-branch if-let-some write before break must not suppress uninitialized_local_read"
    );

    // R6-P2-2b: conditional write inside `on_drop` before `break` must NOT mark `break` covered.
    assert!(
        lint_has_uninit(
            "",
            "        let x: i16;\n        for _o in lot.objects() {\n            let _c = on_drop(|| {\n                if ready {\n                    x = 1;\n                }\n            });\n            break;\n        } else {\n            x = 2;\n        }\n        x > 0"
        ),
        "conditional write inside on_drop before break must not suppress uninitialized_local_read"
    );

    // R6-P2-3: conditional write followed by unconditional write in a match arm still counts as
    // definite initialization (`[MayWrite, Write]` summarizes to `Write`).
    assert!(
        !lint_has_uninit(
            "",
            "        let x: i16;\n        match n {\n            0 => {\n                if ready {\n                    x = 1;\n                }\n                x = 2;\n            }\n            _ => {\n                x = 3;\n            }\n        }\n        x > 0"
        ),
        "conditional write followed by definite write in a match arm must not falsely warn"
    );
}

#[test]
fn round7_review_p1_and_p2_regressions() {
    // R7-P1-1: `while` condition evaluating `SetToNext::all().step(&mut stack_obj)` carries its
    // cursor state onto the false-exit path even when the loop body always returns.
    let while_cond_exit = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot, ready: bool) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        while ready && !SetToNext::all().step(&mut stack_obj) {
            return;
        }
        stack_obj.attr[0] = 1;
    }
"#,
    );
    let err = compile_err(while_cond_exit);
    assert!(
        err.contains("&self") || err.contains("immutable"),
        "expected &self rejection when while condition can select self on false exit: {err}"
    );

    // R7-P1-2a: Nested loop recheck inside a live outer loop recheck must run and propagate
    // `break 'outer` cursor state out of `'outer`.
    let nested_loop_recheck = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        'outer: {
            for _i in 0..2 {
                let saved = stack_obj;
                stack_obj = sim;
                let again = false;
                for _j in 0..2 {
                    if again {
                        break 'outer;
                    }
                    again = true;
                    stack_obj = saved;
                }
                stack_obj = self;
            }
            stack_obj = sim;
        }
        stack_obj.attr[0] = 1;
    }
"#,
    );
    let err = compile_err(nested_loop_recheck);
    assert!(
        err.contains("&self") || err.contains("immutable"),
        "expected &self rejection from nested loop recheck break 'outer: {err}"
    );

    // R7-P1-2b: Pre-existing local widened to self-alias during a live loop recheck must retain
    // its self-alias fact after the loop.
    let outer_local_alias_recheck = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        let saved = sim;
        for _i in 0..2 {
            saved = stack_obj;
            stack_obj = self;
        }
        stack_obj = saved;
        stack_obj.attr[0] = 1;
    }
"#,
    );
    let err = compile_err(outer_local_alias_recheck);
    assert!(
        err.contains("&self") || err.contains("immutable"),
        "expected &self rejection when outer local aliases self on second iteration: {err}"
    );

    // R7-P2-2: Exhaustive full `i16` range match (`-32768..=32767`) whose arms all `break`
    // leaves the `for` body and does not poison `else`.
    let full_i16_range_match_else_safe = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&self, sim: &mut Sim, lot: &Lot, tag: i16) {
        let _ = SetToNext::all().step(&mut stack_obj);
        stack_obj = sim;
        for _o in lot.objects() {
            match tag {
                -32768..=32767 => {
                    stack_obj = self;
                    break;
                }
            }
        } else {
            stack_obj.attr[0] = 1;
        }
    }
"#,
    );
    let _ = compile_ok(full_i16_range_match_else_safe);

    // R7-P2-1: Unconditional on_drop write covers `break` in `for ... else` (so reading `x`
    // after the loop is initialized), while an uninitialized read in an `on_drop` before its
    // write is NOT masked by the later write (hard definite-init soundness).
    let on_drop_write_covers_break = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&mut self, sim: &mut Sim, lot: &Lot, ready: bool) -> bool {
        let x: i16;
        for _o in lot.objects() {
            let _c = on_drop(|| {
                x = 1;
                if ready {
                    self.v = x;
                }
            });
            if ready {
                x = 2;
            }
            break;
        } else {
            x = 3;
        }
        x > 0
    }
"#,
    );
    let _ = compile_ok(on_drop_write_covers_break);
    let diags = lint_v2_source(on_drop_write_covers_break, "r7_on_drop.antics").expect("lint ok");
    assert!(
        !diags.iter().any(|d| d.rule == "uninitialized_local_read"),
        "on_drop unconditional write must cover break: {diags:?}"
    );

    let on_drop_read_before_write = wrap_probe(
        &["v: i16 = 0"],
        "const PRICE: u16 = 1;",
        r#"
    #[bhav]
    fn probe(&mut self, sim: &mut Sim, lot: &Lot, ready: bool) -> bool {
        let x: i16;
        for _o in lot.objects() {
            let _c = on_drop(|| {
                if ready {
                    self.v = x;
                }
                x = 1;
            });
            if ready {
                x = 2;
            }
            break;
        } else {
            x = 3;
        }
        x > 0
    }
"#,
    );
    let err = compile_err(on_drop_read_before_write);
    // uninitialized on_drop read before on_drop write must be rejected
    assert_contains_all(&err, &["may be read before it is initialized"]);
}
