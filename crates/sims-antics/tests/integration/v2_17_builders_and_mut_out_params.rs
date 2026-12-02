//! Track 8 clean-slate v2 redesign: Noun Builders, `&mut` out-params, zero named call arguments,
//! and `std::prelude` convenience verbs (`animate`, `route_to`, `snap`) with `LintFix` shorthands.

use sims_antics::v2::lint::{
    PREFER_ANIMATE_SHORTHAND, PREFER_ROUTE_TO_SHORTHAND, PREFER_SNAP_SHORTHAND, apply_fix_plan_raw,
};
use sims_antics::v2::{
    DecompileV2Options, PackResolverConfig, compile_v2_source, decompile_iff_to_v2_report,
    format_v2_source, lint_v2_source,
};
use sims_formats::iff::Iff;

fn compile_ok(src: &str) -> Vec<u8> {
    compile_v2_source("test.antics", src, &PackResolverConfig::default())
        .unwrap_or_else(|e| panic!("expected compile ok, got: {e}\n{src}"))
        .iff_bytes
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
        r#"
fn helper(x: i16, y: i16) {}
object "Named Call Reject 1" {
    guid: 0x7E00_0401;
    #[bhav(id = 4096)]
    fn main(&mut self) {
        helper(1, y: 2);
    }
}
"#,
        // Primitive call with named arg
        r#"
object "Named Call Reject 2" {
    guid: 0x7E00_0402;
    #[bhav(id = 4096)]
    fn main(&mut self, sim: Sim) {
        debit_funds(10, category: 5);
    }
}
"#,
        // Sound::fwav with named arg
        r#"
object "Named Call Reject 3" {
    guid: 0x7E00_0403;
    const chime: Sound = Sound::fwav(1, wav: "bell");
}
"#,
        // Sprite::procedural with named arg
        r#"
object "Named Call Reject 4" {
    guid: 0x7E00_0404;
    sprite: Sprite::procedural("chair", primary: #112233, accent: #445566, trim: #778899);
}
"#,
        // Slot::routing with named arg
        r#"
object "Named Call Reject 5" {
    guid: 0x7E00_0405;
    const front: Slot = Slot::routing([0.0, -0.7, 0.0], facing: north);
}
"#,
        // Builder constructor with named arg
        r#"
object "Named Call Reject 6" {
    guid: 0x7E00_0406;
    #[bhav(id = 4096)]
    fn main(&mut self) {
        Dialog::ok(title: "Hi", message: "There").show();
    }
}
"#,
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
    let src = r#"
use std::engine::{
    AnimTable, BudgetCategory, BurnMode, CreateMode, DialogKind, GenericRoutine, InventoryOp,
    LookMode, NamedTreeMode, RefreshMode, RelColumn, RelFacing, RelLocation, Species,
};
use std::flags::{
    AnimFlags, BurnFlags, CreateFlags, FindBestFlags, FindLocationFlags, GoToRelFlags,
    RemoveFlags, RouteFlags, SnapFlags, SpecialEffectFlags,
};

object "All Builders Showcase" {
    guid: 0x7E00_0410;
    sprite: Sprite::procedural("chair", #112233, #445566, #778899);

    const ding: Sound = Sound::fwav(1, "ding");
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]).facing(south).sitting();
    const OTHER = 0x7E00_0411;

    #[bhav(id = 4096)]
    fn exercise(&mut self, sim: Sim, slot_p: i16) {
        let mut ev: i16 = 0;
        let mut cur: ObjectId = 0;
        let mut rel_val: i16 = 0;
        let mut dist: i16 = 0;

        // 1. Anim
        Anim::new(1).table(AnimTable::Object).flags(AnimFlags::Interruptible).events(2).play();
        Anim::new(2).play(&mut ev);
        Anim::new(3).play_events(|e| {
            if e == 1 {
                play_sound(ding);
            }
        });
        let _ = Anim::new(4).step(&mut ev);

        // 2. Route
        let _ = Route::to(front).flags(RouteFlags::Exact).run();
        let _ = Route::to_global(1).run();
        let _ = Route::to_param(0).run();

        // 3. Snap
        let _ = Snap::to(front).flags(SnapFlags::AskToMove | SnapFlags::CheckWalls).run();
        let _ = Snap::to_global(1).run();
        let _ = Snap::to_param(0).run();
        let _ = Snap::into_container().run();
        let _ = Snap::in_front().run();

        // 4. GoToRelative
        let _ = GoToRelative::at(RelLocation::InFront)
            .facing(RelFacing::SameDirection)
            .options(GoToRelFlags::Exact)
            .run();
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
        PlaySound::new(ding).on(stack_obj).flags(1).pad(3, 0x01).play();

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
    }

    #[bhav(id = 4097)]
    fn do_refresh(&mut self) {
        self.refresh(RefreshMode::RecountRoom);
    }
}
"#;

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
            r#"
object "Mut Out Reject" {{
    guid: 0x7E00_0420;
    #[bhav(id = 4096)]
    fn main(&mut self, sim: Sim) {{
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
    let builder_src = r#"
object "Prelude Parity" {
    guid: 0x7E00_0430;
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: Sim) {
        if !Route::to(front).run() {
            return false;
        }
        if !Snap::to(front).run() {
            return false;
        }
        Anim::new(3).play();
        for _ in 0..2 cancel_on_abort {
            if !Route::to(front).run() {
                break;
            }
            if !Snap::to(front).run() {
                break;
            }
            Anim::new(4).play();
        }
    }
}
"#;
    let prelude_src = r#"
object "Prelude Parity" {
    guid: 0x7E00_0430;
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: Sim) {
        if !route_to(front) {
            return false;
        }
        if !snap(front) {
            return false;
        }
        animate(3);
        for _ in 0..2 cancel_on_abort {
            if !route_to(front) {
                break;
            }
            if !snap(front) {
                break;
            }
            animate(4);
        }
    }
}
"#;
    let b1 = compile_ok(builder_src);
    let b2 = compile_ok(prelude_src);
    assert_eq!(
        b1, b2,
        "std::prelude animate/route_to/snap must compile to identical IFF bytes (even inside cancel_on_abort)"
    );
}

#[test]
fn prelude_shorthand_lint_and_fix_and_shadowing() {
    let src = r#"object "Shorthand Lint" {
    guid: 0x7E00_0431;
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: Sim) {
        if !Route::to(front).run() {
            return false;
        }
        if !Snap::to(front).run() {
            return false;
        }
        Anim::new(5).play();
        // With modifiers or out-params: must NOT trigger shorthand lint.
        let mut ev: i16 = 0;
        Anim::new(6).play(&mut ev);
        Anim::new(7).table(1).play();
        let _ = Route::to(front).flags(1).run();
        let _ = Snap::to(front).flags(1).run();
        temp[0] = ev;
    }
}
"#;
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
    assert!(
        applied.source.contains("route_to(front)"),
        "{}",
        applied.source
    );
    assert!(applied.source.contains("snap(front)"), "{}", applied.source);
    assert!(applied.source.contains("animate(5);"), "{}", applied.source);
    assert_eq!(
        compile_ok(&applied.source),
        orig_bytes,
        "applying shorthand fixes must be byte-identical"
    );

    // Shadowed prelude verbs must work as user functions AND suppress the shorthand lints.
    let shadowed = r#"fn animate(x: i16) {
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

object "Shadowed Prelude" {
    guid: 0x7E00_0432;
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096)]
    fn act(&mut self, sim: Sim) {
        animate(1);
        let _ = route_to(2);
        let _ = snap(3);
        Anim::new(4).play();
        let _ = Route::to(front).run();
        let _ = Snap::to(front).run();
    }
}
"#;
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
    let src = r#"
object "Lift Roundtrip Builders" {
    guid: 0x7E00_0440;
    const front: Slot = Slot::routing([0.0, -0.75, 0.0]);

    #[bhav(id = 4096, locals = 2)]
    fn act(&mut self, sim: Sim) {
        if !route_to(front) {
            return false;
        }
        if !snap(front) {
            return false;
        }
        animate(7);
        let mut r: i16 = 0;
        random(&mut r, 10);
        Rel::from_me().get(&mut r);
        temp[0] = r;
    }
}
"#;
    let bytes = compile_ok(src);
    let iff = Iff::parse(bytes).expect("parse iff");
    let report = decompile_iff_to_v2_report(&iff, &DecompileV2Options::default()).expect("lift ok");
    assert!(
        report.compiled,
        "lifted file must compile:\n{}",
        report.source
    );
    assert!(
        report.source.contains("route_to(0)"),
        "expected route_to shorthand:\n{}",
        report.source
    );
    assert!(
        report.source.contains("snap(0)"),
        "expected snap shorthand:\n{}",
        report.source
    );
    assert!(
        report.source.contains("animate(7);"),
        "expected animate shorthand:\n{}",
        report.source
    );
    assert!(
        report.source.contains("random(&mut "),
        "expected random(&mut ...):\n{}",
        report.source
    );
    assert!(
        report.source.contains("Rel::from_me().get(&mut "),
        "expected Rel::from_me().get(&mut ...):\n{}",
        report.source
    );
    assert!(
        !report.source.contains("random_into(") && !report.source.contains("relationship("),
        "legacy spellings should not appear:\n{}",
        report.source
    );
}
