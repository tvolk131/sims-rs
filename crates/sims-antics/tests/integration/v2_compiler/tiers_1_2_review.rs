//! Tiers 1 and 2 review regressions.

use super::*;

#[test]
fn tiers_1_2_sol_r1_regressions() {
    let cfg = PackResolverConfig::default();

    // P1-4: Recursive default parameter triggers cycle detection (not 256-expansion budget),
    // while finite explicit nesting `f(f(1))` succeeds!
    let rec_def_err = compile_v2_source(
        "rec_default.antics",
        r#"fn f(x: i16 = f()) -> i16 {
    return x;
}

#[derive(Default)]
struct RecDef {}

impl Object for RecDef {
    const NAME: &str = "Rec Def";
    const GUID: u32 = 0x7F42_0001;
}

impl RecDef {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let v = f();
    }
}
"#,
        &cfg,
    )
    .expect_err("recursive default expression must hit cycle detector");
    assert!(
        rec_def_err
            .message
            .contains("recursive function call cycle detected"),
        "{rec_def_err}"
    );

    let finite_nest_obj = compile_v2_source(
        "finite_nest.antics",
        r#"fn inc(x: i16 = 0) -> i16 {
    return x + 1;
}

struct FiniteNest {
    out: i16,
}

impl Default for FiniteNest {
    fn default() -> Self {
        Self {
            out: 0,
        }
    }
}

impl Object for FiniteNest {
    const NAME: &str = "Finite Nest";
    const GUID: u32 = 0x7F42_0002;
}

impl FiniteNest {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        self.out = inc(inc(inc(1)));
    }
}
"#,
        &cfg,
    )
    .expect("finite explicit nesting inc(inc(inc(1))) must compile");
    let mut vm_nest = V2VmFixture::from_objects(&[&finite_nest_obj], 100);
    let nid = vm_nest.spawn(0x7F42_0002, 4, 4);
    vm_nest.run_interaction(nid, "Go", None);
    assert_eq!(vm_nest.obj_attr(nid, 0), 4);

    // P1-5: Default expression must NOT capture caller's `run(actor)` Sim binding!
    let sim_leak_err = compile_v2_source(
        "sim_leak_default.antics",
        r#"fn f(x: i16 = actor.priority) -> i16 {
    return x;
}

#[derive(Default)]
struct SimLeak {}

impl Object for SimLeak {
    const NAME: &str = "Sim Leak";
    const GUID: u32 = 0x7F42_0003;
}

impl SimLeak {
    #[interaction("Go")]
    fn go(&mut self, actor: &mut Sim) {
        let v = f();
    }
}
"#,
        &cfg,
    )
    .expect_err("default parameter must not capture caller's run(actor) binding");
    assert!(
        sim_leak_err.message.contains("unknown")
            || sim_leak_err
                .message
                .contains("not a valid assignment target"),
        "{sim_leak_err}"
    );

    // P1-6: Arithmetic and unary negation reject boolean operands (both in returns and defaults)!
    for (name, src, expected) in [
        (
            "bool_add",
            r#"fn bad() -> i16 {
    return true + 1;
}

#[derive(Default)]
struct BoolAdd {}

impl Object for BoolAdd {
    const NAME: &str = "Bool Add";
    const GUID: u32 = 0x7F42_0004;
}

impl BoolAdd {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad();
    }
}
"#,
            "cannot be applied to 'bool' operand",
        ),
        (
            "bool_neg",
            r#"fn bad() -> i16 {
    return -true;
}

#[derive(Default)]
struct BoolNeg {}

impl Object for BoolNeg {
    const NAME: &str = "Bool Neg";
    const GUID: u32 = 0x7F42_0005;
}

impl BoolNeg {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad();
    }
}
"#,
            "cannot apply unary '-' to 'bool'",
        ),
        (
            "bool_arith_default",
            r#"fn bad(x: i16 = true + 1) -> i16 {
    return x;
}

#[derive(Default)]
struct BoolDefault {}

impl Object for BoolDefault {
    const NAME: &str = "Bool Default";
    const GUID: u32 = 0x7F42_0006;
}

impl BoolDefault {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad();
    }
}
"#,
            "cannot be applied to 'bool' operand",
        ),
    ] {
        let err = compile_v2_source(name, src, &cfg).expect_err(&format!("{name} must fail"));
        assert!(err.message.contains(expected), "{name}: {err}");
    }

    // P1-7: Calling a value-returning helper (and helper-local loop break) inside `defer` works,
    // while `return`/`break` directly escaping `defer` is STILL rejected!
    let defer_call_obj = compile_v2_source(
        "defer_call.antics",
        r#"fn compute_cleanup() -> i16 {
    let mut n: i16 = 0;
    for _ in 0..5 {
        n += 1;
        if n == 3 {
            break;
        }
    }
    return n * 10;
}

struct DeferHelper {
    out: i16,
}

impl Default for DeferHelper {
    fn default() -> Self {
        Self {
            out: 0,
        }
    }
}

impl Object for DeferHelper {
    const NAME: &str = "Defer Helper";
    const GUID: u32 = 0x7F42_0007;
}

impl DeferHelper {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        defer {
            self.out = compute_cleanup();
        }
    }
}
"#,
        &cfg,
    )
    .expect("calling value-returning helper with internal break inside defer must compile");
    let mut vm_def = V2VmFixture::from_objects(&[&defer_call_obj], 100);
    let did = vm_def.spawn(0x7F42_0007, 4, 4);
    vm_def.run_interaction(did, "Go", None);
    assert_eq!(vm_def.obj_attr(did, 0), 30);

    let defer_escape_fn_err = compile_v2_source(
        "defer_escape_fn.antics",
        r#"fn bad() -> i16 {
    defer {
        return 1;
    }
    return 2;
}

#[derive(Default)]
struct DeferEscapeFn {}

impl Object for DeferEscapeFn {
    const NAME: &str = "Defer Escape Fn";
    const GUID: u32 = 0x7F42_0008;
}

impl DeferEscapeFn {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        let x = bad();
    }
}
"#,
        &cfg,
    )
    .expect_err("return inside defer attempting to escape helper must still fail");
    assert!(
        defer_escape_fn_err
            .message
            .contains("'return' cannot exit out of a 'defer' block"),
        "{defer_escape_fn_err}"
    );

    let defer_escape_loop_err = compile_v2_source(
        "defer_escape_loop.antics",
        r#"#[derive(Default)]
struct DeferEscapeLoop {}

impl Object for DeferEscapeLoop {
    const NAME: &str = "Defer Escape Loop";
    const GUID: u32 = 0x7F42_0009;
}

impl DeferEscapeLoop {
    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        for _ in 0..2 {
            defer {
                break;
            }
        }
    }
}
"#,
        &cfg,
    )
    .expect_err("break inside defer targeting outer loop must fail");
    assert!(
        defer_escape_loop_err
            .message
            .contains("'break' cannot exit out of a 'defer' block"),
        "{defer_escape_loop_err}"
    );

    // P2-1: Declaring state conflicting with built-in object property (`room`, `id`, etc.) is rejected!
    let state_room_err = compile_v2_source(
        "state_room.antics",
        r#"struct StateRoom {
    room: bool,
}

impl Default for StateRoom {
    fn default() -> Self {
        Self {
            room: false,
        }
    }
}

impl Object for StateRoom {
    const NAME: &str = "State Room";
    const GUID: u32 = 0x7F42_000A;
}

impl StateRoom {
    #[interaction("Go", lock = self.room)]
    fn go(&mut self, sim: &mut Sim) {
        sleep(1);
    }
}
"#,
        &cfg,
    )
    .expect_err("state name conflicting with built-in self.room must be rejected");
    assert!(
        state_room_err
            .message
            .contains("conflicts with built-in object property 'self.room'"),
        "{state_room_err}"
    );

    // P2-2: Object `param` shadowing bare skill/motive name fails cleanly, while `Skill::...`/`Motive::...` works!
    let param_skill_err = compile_v2_source(
        "param_skill_shadow.antics",
        r#"#[derive(Default)]
struct ParamSkillShadow {}

impl Object for ParamSkillShadow {
    const NAME: &str = "Param Skill Shadow";
    const GUID: u32 = 0x7F42_000B;
}

impl ParamSkillShadow {
    const cooking: i16 = 5;

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        sim.skill[cooking] += 10;
    }
}
"#,
        &cfg,
    )
    .expect_err("bare param cooking in sim.skill[cooking] must fail");
    assert!(
        param_skill_err
            .message
            .contains("parameter 'cooking' is not a Skill"),
        "{param_skill_err}"
    );

    let param_motive_err = compile_v2_source(
        "param_motive_shadow.antics",
        r#"#[derive(Default)]
struct ParamMotiveShadow {}

impl Object for ParamMotiveShadow {
    const NAME: &str = "Param Motive Shadow";
    const GUID: u32 = 0x7F42_000C;
}

impl ParamMotiveShadow {
    const energy: i16 = 5;

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        sim.motive[energy] += 10;
    }
}
"#,
        &cfg,
    )
    .expect_err("bare param energy in sim.motive[energy] must fail");
    assert!(
        param_motive_err
            .message
            .contains("parameter 'energy' is not a Motive"),
        "{param_motive_err}"
    );

    let explicit_enum_ok = compile_v2_source(
        "explicit_enum_shadow.antics",
        r#"#[derive(Default)]
struct ExplicitEnumShadow {}

impl Object for ExplicitEnumShadow {
    const NAME: &str = "Explicit Enum Shadow";
    const GUID: u32 = 0x7F42_000D;
}

impl ExplicitEnumShadow {
    const cooking: i16 = 5;
    const energy: i16 = 7;

    #[interaction("Go")]
    fn go(&mut self, sim: &mut Sim) {
        sim.skill[Skill::Cooking] += cooking;
        sim.motive[Motive::Energy] += energy;
    }
}
"#,
        &cfg,
    )
    .expect("Skill::Cooking and Motive::Energy must work even when params share those names");
    let mut vm_enum = V2VmFixture::from_objects(&[&explicit_enum_ok], 100);
    let eid = vm_enum.spawn(0x7F42_000D, 4, 4);
    let e0 = vm_enum.sim_motive(5);
    vm_enum.run_interaction(eid, "Go", None);
    assert_eq!(vm_enum.sim_skill(10), 5);
    assert!((vm_enum.sim_motive(5) - (e0 + 7.0)).abs() < 1e-4);

    // P2-3a: Side-effecting named-argument call-site evaluation order AND omitted default
    // that iterates foreign objects (restoring `stack_obj` back to `self`).
    let peer_obj = compile_v2_source(
        "peer.antics",
        r#"struct PeerMarker {
    value: i16,
}

impl Default for PeerMarker {
    fn default() -> Self {
        Self {
            value: 13,
        }
    }
}

impl Object for PeerMarker {
    const NAME: &str = "Peer Marker";
    const GUID: u32 = 0x7F42_000E;
}
"#,
        &cfg,
    )
    .expect("compile peer");
    let order_and_foreign_obj = compile_v2_source(
        "order_and_foreign.antics",
        r#"fn push_digit(log: &mut i16, d: i16) -> i16 {
    *log = *log * 10 + d;
    return d;
}

fn sum_peers() -> i16 {
    let mut total: i16 = 0;
    for p in objects_by_guid(0x7F42_000E) {
        total += p.attr[0];
    }
    return total;
}

fn combine(a: i16, b: i16, bonus: i16 = sum_peers()) -> i16 {
    return a * 100 + b * 10 + bonus;
}

struct OrderAndForeignDefault {
    log: i16,
    result: i16,
    after_self_write: i16,
}

impl Default for OrderAndForeignDefault {
    fn default() -> Self {
        Self {
            log: 0,
            result: 0,
            after_self_write: 0,
        }
    }
}

impl Object for OrderAndForeignDefault {
    const NAME: &str = "Order And Foreign Default";
    const GUID: u32 = 0x7F42_000F;
}

impl OrderAndForeignDefault {
    #[interaction("Run")]
    fn run(&mut self, sim: &mut Sim, lot: &Lot) {
        // Left-to-right positional evaluation: `log` records `1` then `2` (= 12)!
        // Omitted `bonus` calls `sum_peers()` which clobbers `stack_obj`, then restores `__self_obj`!
        self.result = combine(push_digit(&mut self.log, 1), push_digit(&mut self.log, 2));
        self.after_self_write = 77;
    }
}
"#,
        &cfg,
    )
    .expect("compile order_and_foreign");
    let mut vm_ord = V2VmFixture::from_objects(&[&peer_obj, &order_and_foreign_obj], 100);
    let _peer1 = vm_ord.spawn(0x7F42_000E, 2, 2);
    let _peer2 = vm_ord.spawn(0x7F42_000E, 2, 3);
    let ord_id = vm_ord.spawn(0x7F42_000F, 4, 4);
    vm_ord.run_interaction(ord_id, "Run", None);
    assert_eq!(
        vm_ord.obj_attr(ord_id, 0),
        12,
        "positional args must evaluate left-to-right (a then b => 12)"
    );
    assert_eq!(
        vm_ord.obj_attr(ord_id, 1),
        100 + 20 + 26,
        "combine(a=1, b=2, bonus=2*13=26) == 146"
    );
    assert_eq!(
        vm_ord.obj_attr(ord_id, 2),
        77,
        "stack_obj must be restored to self after foreign-object default evaluation"
    );

    // P2-3b: `lock:` + nested `with lock(self.inner)` + `defer` + `continue` & `break`!
    let nested_lock_obj = compile_v2_source(
        "nested_lock_loop.antics",
        r#"struct NestedLockLoop {
    outer_lock: bool,
    inner_lock: bool,
    defer_runs: i16,
    outer_held_after_inner: i16,
    inner_free_after_iter: i16,
}

impl Default for NestedLockLoop {
    fn default() -> Self {
        Self {
            outer_lock: false,
            inner_lock: false,
            defer_runs: 0,
            outer_held_after_inner: 0,
            inner_free_after_iter: 0,
        }
    }
}

impl Object for NestedLockLoop {
    const NAME: &str = "Nested Lock Loop";
    const GUID: u32 = 0x7F42_0010;
}

impl NestedLockLoop {
    #[interaction("Loop Exits", lock = self.outer_lock)]
    fn loop_exits(&mut self, sim: &mut Sim) {
        let mut i: i16 = 0;
        while i < 4 {
            i += 1;
            with lock(self.inner_lock) {
                defer {
                    self.defer_runs += 1;
                }
                if i == 1 {
                    continue;
                }
                if i == 2 {
                    break;
                }
            }
        }
        // After loop exits via continue (iter 1) and break (iter 2):
        // - inner_lock must be 0, outer_lock must STILL be 1, defer_runs must be exactly 2!
        if self.outer_lock {
            self.outer_held_after_inner = 1;
        }
        if !self.inner_lock {
            self.inner_free_after_iter = 1;
        }
    }
}
"#,
        &cfg,
    )
    .expect("compile nested_lock_loop");
    let nested_report = verify_object_safety(&nested_lock_obj).expect("verify nested_lock_loop");
    assert!(nested_report.is_ok(), "{:?}", nested_report.violations);
    let mut vm_nl = V2VmFixture::from_objects(&[&nested_lock_obj], 100);
    let nl_id = vm_nl.spawn(0x7F42_0010, 4, 4);
    vm_nl.run_interaction(nl_id, "Loop Exits", None);
    assert_eq!(vm_nl.obj_attr(nl_id, 0), 0, "outer lock released on exit");
    assert_eq!(vm_nl.obj_attr(nl_id, 1), 0, "inner lock released");
    assert_eq!(
        vm_nl.obj_attr(nl_id, 2),
        2,
        "defer ran exactly once on continue + once on break"
    );
    assert_eq!(
        vm_nl.obj_attr(nl_id, 3),
        1,
        "outer lock remained held across loop continue/break"
    );
    assert_eq!(
        vm_nl.obj_attr(nl_id, 4),
        1,
        "inner lock was released before post-loop code"
    );

    // P1-1, P1-2, P1-3: Verify on-disk `open-pack/` metadata & per-cycle counter parity!
    let pack_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("open-pack");
    let pack = compile_v2_pack_dir(&pack_dir).expect("compile open-pack");
    for slug in ["open-basin", "open-bench", "open-cot"] {
        let obj = &pack.objects.iter().find(|o| o.slug == slug).unwrap().object;
        let iff = Iff::parse(obj.iff_bytes.clone()).expect("parse iff");
        let objd_data = iff.data(iff.get(b"OBJD", 128).expect("OBJD #128"));
        let num_attrs = i16::from_le_bytes([objd_data[58 * 2], objd_data[58 * 2 + 1]]);
        assert_eq!(
            num_attrs, 1,
            "{slug} OBJD num_attributes must remain 1 (no metadata drift)"
        );
    }

    // P1-1: Verify `open-floor-lamp` preserves Turn On Light (autonomy 40, room +40) and Turn Off Light (the player's call, autonomy 0, available even while occupied).
    let lamp = &pack
        .objects
        .iter()
        .find(|o| o.slug == "open-floor-lamp")
        .unwrap()
        .object;
    let lamp_iff = Iff::parse(lamp.iff_bytes.clone()).expect("parse lamp iff");
    let ttab =
        InteractionTable::parse(lamp_iff.data(lamp_iff.get(b"TTAB", 128).expect("TTAB #128")))
            .expect("parse lamp TTAB");
    assert_eq!(ttab.interactions[0].autonomy, 40, "Turn On Light autonomy");
    assert_eq!(
        ttab.interactions[0].motives[13].delta, 40,
        "Turn On Light advertises room +40"
    );
    assert_eq!(ttab.interactions[1].autonomy, 0, "Turn Off Light autonomy");
    let mut vm_lamp = V2VmFixture::from_objects(&[lamp], 100);
    let lamp_id = vm_lamp.spawn(0x7F00_0070, 4, 4);
    vm_lamp.world.objects.get_mut(&lamp_id).unwrap().attributes[0] = 1; // occupied = true
    assert!(
        vm_lamp
            .pie_menu_labels(lamp_id)
            .contains(&"Turn Off Light".to_owned()),
        "Turn Off Light must remain available even while another Sim is enjoying the light"
    );

    // P1-2: Verify `open-tv` increments `watch_cycles` (attr[2]) live on EACH cycle (not only at loop end)!
    let tv = &pack
        .objects
        .iter()
        .find(|o| o.slug == "open-tv")
        .unwrap()
        .object;
    let mut vm_tv = V2VmFixture::from_objects(&[tv], 100);
    let tv_id = vm_tv.spawn(0x7F00_0052, 4, 4);
    let sim_id = vm_tv.sim_id;
    let interp = Interpreter::new(&vm_tv.program, &vm_tv.catalog, Stream::Lot);
    let mut watch_entry = interp
        .pie_menu(&mut vm_tv.world, sim_id, tv_id)
        .unwrap()
        .into_iter()
        .find(|e| e.action.table_index == 2)
        .expect("Watch TV offered");
    // The fixture's lot has no routes: the Sim is taken to be at the set, running the
    // entry's routed body (tree 4210) as the picked interaction.
    watch_entry.action.action = 4210;
    let _ = interp
        .pick(&mut vm_tv.world, sim_id, watch_entry.action)
        .unwrap();
    // Each cycle sleeps 4 ticks; step 5 yields -> cycle 1 finished, cycle 2 mid-sleep!
    for _ in 0..5 {
        vm_tv.world.objects.get_mut(&sim_id).unwrap().data[25] = 1;
        let st = interp.turn(&mut vm_tv.world, sim_id, 4_000).unwrap();
        assert!(matches!(st, Status::Yielded));
    }
    assert_eq!(
        vm_tv.obj_attr(tv_id, 2),
        1,
        "open-tv watch_cycles must increment per cycle (visible during cycle 2)"
    );

    // Sol R2 P1: Omitted default calling a helper whose `Object` parameter is named `sim`
    // (`sim.attr[0]`) must still trigger `__self_obj` save/restore so subsequent `self` writes
    // target `self` rather than the foreign peer object!
    let r2_peer = compile_v2_source(
        "r2_peer.antics",
        r#"struct R2Peer {
    val: i16,
    sentinel: i16,
}

impl Default for R2Peer {
    fn default() -> Self {
        Self {
            val: 37,
            sentinel: 0,
        }
    }
}

impl Object for R2Peer {
    const NAME: &str = "R2 Peer";
    const GUID: u32 = 0x7F42_0011;
}
"#,
        &cfg,
    )
    .expect("compile r2_peer");
    let r2_reader = compile_v2_source(
        "r2_reader.antics",
        r#"fn read_peer(sim: Object) -> i16 {
    return sim.attr[0];
}

struct R2DefaultReader {
    peer: ObjectId,
    result: i16,
}

impl Default for R2DefaultReader {
    fn default() -> Self {
        Self {
            peer: 0,
            result: 0,
        }
    }
}

impl Object for R2DefaultReader {
    const NAME: &str = "R2 Default Reader";
    const GUID: u32 = 0x7F42_0012;
}

impl R2DefaultReader {
    fn sample(&self, value: i16 = read_peer(self.peer)) -> i16 {
        return value;
    }

    #[interaction("Sample")]
    fn sample_2(&mut self, actor: &mut Sim) {
        self.result = self.sample();
    }
}
"#,
        &cfg,
    )
    .expect("compile r2_reader");
    let mut vm_r2 = V2VmFixture::from_objects(&[&r2_peer, &r2_reader], 100);
    let peer_id = vm_r2.spawn(0x7F42_0011, 2, 2);
    let reader_id = vm_r2.spawn(0x7F42_0012, 4, 4);
    vm_r2.world.objects.get_mut(&reader_id).unwrap().attributes[0] = peer_id as i16;
    vm_r2.run_interaction(reader_id, "Sample", None);
    assert_eq!(
        vm_r2.obj_attr(reader_id, 1),
        37,
        "self.result on reader must receive 37 after foreign read_peer(sim: Object) default"
    );
    assert_eq!(
        vm_r2.obj_attr(peer_id, 1),
        0,
        "peer.sentinel must remain untouched (stack_obj restored before writing self.result)"
    );
}
