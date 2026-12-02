//! Generic calls 6, 4, 32 and 33: leaving a family, joining one, and restoring
//! and placing the active family's missing members.

use super::*;

/// Runs Generic Sims Call routine 6 as the Sim, with `stack` the stack
/// object (which names a record by its place plus one).
fn leave_family(fx: &mut Fixture, stack: i16) -> Result<bool, sims_vm::Fault> {
    sim_runs(fx, 1, [6, 0, 0, 0, 0, 0, 0, 0], stack)
}

/// The Sim's record (place 2) and Anne's (place 1), both of family 5,
/// which global 9 selects, on a residential lot; family 7 also lists the
/// Sim's type. Neither family's count is out of date.
fn leaving() -> Fixture {
    let mut fx = Fixture::new();
    fx.world.neighbors.slots = vec![Some(member(30, ANNE, 5)), Some(member(31, SIM_GUID, 5))];
    fx.world.families = vec![
        family(7, 0, &[SIM_GUID]),
        family(5, 12, &[SIM_GUID, ANNE, SIM_GUID]),
    ]
    .into();
    for family in &mut fx.world.families {
        family.stale = false;
    }
    (fx.world.globals[9], fx.world.globals[10]) = (5, 0);
    let sim = fx.sim_mut().person.as_mut().unwrap();
    (sim.data[FAMILY], sim.data[32]) = (5, 0);
    fx
}

#[test]
fn generic_call_6_takes_the_stack_objects_neighbor_out_of_its_family() {
    let mut fx = leaving();
    assert_eq!(leave_family(&mut fx, 2), Ok(true));
    // The record and the live person of its type leave the family; the
    // first member of the type goes, and the family's count is out of
    // date. Family 7 is not touched.
    assert_eq!(fx.world.neighbors.get(2).unwrap().data[FAMILY], 0);
    assert_eq!(fx.world.neighbors.get(1).unwrap().data[FAMILY], 5);
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
    assert!(fx.world.families[1].stale);
    assert_eq!(fx.world.families[0].members, [SIM_GUID]);
    assert!(!fx.world.families[0].stale);
    let sim = fx.sim().person.as_ref().unwrap();
    assert_eq!(sim.data[FAMILY], 0);
    // The visitor pass: the Sim's type is still a member of family 5.
    assert_eq!(sim.data[32], 0);
    // Once its type is no member, the pass makes it a visitor.
    let mut fx = leaving();
    fx.world.families[1].members = vec![SIM_GUID, ANNE];
    assert_eq!(leave_family(&mut fx, 2), Ok(true));
    assert_eq!(fx.world.families[1].members, [ANNE]);
    assert_eq!(fx.sim().person.as_ref().unwrap().data[32], 1);
}

#[test]
fn generic_call_6_is_false_unless_the_record_is_a_member_of_its_family() {
    // Family word 0, a family ID no family has, and a family that does
    // not list the record's type: false, and nothing changes.
    for change in 0..3 {
        let mut fx = leaving();
        match change {
            0 => fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0,
            1 => fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 6,
            _ => fx.world.families[1].members = vec![ANNE],
        }
        let mut expected = fx.world.clone();
        assert_eq!(leave_family(&mut fx, 2), Ok(false), "case {change}");
        expected.objects.get_mut(&SIM).unwrap().last_result = false;
        assert_eq!(fx.world.neighbors, expected.neighbors, "case {change}");
        assert_eq!(fx.world.families, expected.families, "case {change}");
        assert_eq!(
            fx.sim().person.as_ref().unwrap().data,
            expected.objects[&SIM].person.as_ref().unwrap().data,
            "case {change}"
        );
    }
}

#[test]
fn generic_call_6_needs_a_record_at_the_stack_objects_place() {
    let mut fx = leaving();
    for stack in [0, 3, -1] {
        assert_eq!(code(leave_family(&mut fx, stack)), Some(0x37), "{stack}");
    }
}

/// Runs Generic Sims Call routine 4 as the Sim, with `stack` naming a record
/// by its place plus one.
fn join_family(fx: &mut Fixture, stack: i16) -> Result<bool, sims_vm::Fault> {
    sim_runs(fx, 1, [4, 0, 0, 0, 0, 0, 0, 0], stack)
}

#[test]
fn generic_call_4_adds_a_neighbor_to_the_active_family() {
    let mut fx = leaving();
    // Start with the Sim unattached (family 0, word 67 set, visitor 1),
    // and family 5 with flag bit 3 set.
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0;
    fx.world.neighbors.get_mut(2).unwrap().data[67] = 9;
    fx.world.families[1].members = vec![ANNE];
    fx.world.families[1].stale = false;
    fx.world.family_flags.insert(5, 0x0f);
    {
        let sim = fx.sim_mut().person.as_mut().unwrap();
        sim.data[FAMILY] = 0;
        sim.data[32] = 1;
        sim.data[67] = 9;
    }
    assert_eq!(join_family(&mut fx, 2), Ok(true));
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
    assert!(fx.world.families[1].stale);
    assert_eq!(fx.world.family_flags[&5], 0x07);
    let rec = fx.world.neighbors.get(2).unwrap();
    assert_eq!(rec.data[FAMILY], 5);
    assert_eq!(rec.data[67], 0);
    let sim = fx.sim().person.as_ref().unwrap();
    assert_eq!(sim.data[FAMILY], 5);
    assert_eq!(sim.data[32], 0);
    assert_eq!(sim.data[67], 0);

    // Leaving an existing family first (family 7 -> family 5).
    let mut fx = leaving();
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 7;
    fx.world.families[0].members = vec![SIM_GUID];
    fx.world.families[1].members = vec![ANNE];
    assert_eq!(join_family(&mut fx, 2), Ok(true));
    assert!(fx.world.families[0].members.is_empty());
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
    assert_eq!(fx.world.neighbors.get(2).unwrap().data[FAMILY], 5);

    // Already listed when record family word is 0 -> false, no duplicate.
    let mut fx = leaving();
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0;
    fx.world.families[1].members = vec![ANNE, SIM_GUID];
    assert_eq!(join_family(&mut fx, 2), Ok(false));
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
}

#[test]
fn generic_call_4_checks_record_and_active_family() {
    let mut fx = leaving();
    for stack in [0, 3, -1] {
        assert_eq!(code(join_family(&mut fx, stack)), Some(0x37), "{stack}");
    }
    fx.world.globals[9] = 0;
    assert!(matches!(
        join_family(&mut fx, 2).unwrap_err().trap.kind(),
        sims_vm::TrapKind::Unsupported(_)
    ));
}

#[test]
fn generic_call_32_skips_present_members_and_rejects_global_9_zero() {
    let mut fx = leaving();
    fx.world.families[1].members = vec![SIM_GUID];
    assert_eq!(sim_runs(&mut fx, 1, [32, 0, 0, 0, 0, 0, 0, 0], 0), Ok(true));
    assert_eq!(fx.world.people, [SIM]);

    fx.world.globals[9] = 0;
    assert!(matches!(
        sim_runs(&mut fx, 1, [32, 0, 0, 0, 0, 0, 0, 0], 0)
            .unwrap_err()
            .trap
            .kind(),
        sims_vm::TrapKind::Unsupported(_)
    ));
}

#[test]
fn generic_call_32_creates_restores_and_places_missing_family_member() {
    let (mut fx, _, _) = crate::create_person::visitors();
    let widget = crate::factory::WIDGET;
    // Active family 5 lists the already-present Sim and the missing WIDGET.
    fx.world.globals[9] = 5;
    fx.world.families = vec![family(5, 1, &[SIM_GUID, widget])].into();
    // Give WIDGET's existing neighbor record family 5 and two kind-2 saved-state
    // tokens: GUID 0 (energy motive 9 = 42) and GUID 9 (person word 8 = 77).
    let nid = {
        let rec = fx
            .world
            .neighbors
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.guid == widget)
            .unwrap();
        rec.data[FAMILY] = 5;
        rec.id
    };
    fx.world.neighbors.inventories = vec![Inventory {
        neighbor: nid,
        items: vec![token(2, 0, 42), token(2, 9, 77)],
    }];
    // Place the caller (SIM) on a valid interior tile of the placeable lot so
    // the spiral search finds an adjacent tile to place WIDGET on.
    fx.sim_mut().position = [40, 40, 1];
    assert_eq!(sim_runs(&mut fx, 1, [32, 0, 0, 0, 0, 0, 0, 0], 0), Ok(true));
    let made = fx
        .world
        .people
        .iter()
        .copied()
        .find(|id| fx.world.objects[id].guid == widget)
        .expect("routine 32 created missing family member");
    let obj = &fx.world.objects[&made];
    let person = obj.person.as_ref().unwrap();
    // Saved-state tokens were restored and consumed.
    assert_eq!(person.motives[9], 42.0);
    assert_eq!(person.data[8], 77);
    assert!(fx.world.neighbors.inventories[0].items.is_empty());
    // Placed on the lot (not left at [-16, -16]).
    assert!(obj.position[0] >= 0 && obj.position[1] >= 0);
    assert_eq!(obj.position[2], 1);
}

#[test]
fn generic_call_4_and_32_resolve_known_family_0_and_clear_source_family_bit_3() {
    // 1. Routine 4 with known family 0 detaches from source family 7 (clearing
    //    bit 3 on both source family 7 and target family 0) and appends to
    //    family 0.
    let (mut fx, _, _) = crate::create_person::visitors();
    let widget = crate::factory::WIDGET;
    let slot_id = {
        let (idx, rec) = fx
            .world
            .neighbors
            .slots
            .iter_mut()
            .enumerate()
            .find_map(|(i, s)| s.as_mut().filter(|r| r.guid == widget).map(|r| (i, r)))
            .unwrap();
        rec.data[FAMILY] = 7;
        (idx + 1) as i16
    };
    fx.world.globals[9] = 0;
    fx.world.families = vec![family(0, 0, &[SIM_GUID]), family(7, 2, &[widget])].into();
    fx.world.family_flags.insert(0, 0x0b);
    fx.world.family_flags.insert(7, 0x0d);
    assert_eq!(
        sim_runs(&mut fx, 1, [4, 0, 0, 0, 0, 0, 0, 0], slot_id),
        Ok(true)
    );
    assert_eq!(fx.world.families[0].members, vec![SIM_GUID, widget]);
    assert!(fx.world.families[1].members.is_empty());
    assert_eq!(fx.world.family_flags[&0], 0x03, "target bit 3 cleared");
    assert_eq!(fx.world.family_flags[&7], 0x05, "source bit 3 cleared");

    // 2. Routine 32 with known family 0 creates and places the missing member.
    fx.sim_mut().position = [40, 40, 1];
    assert_eq!(sim_runs(&mut fx, 1, [32, 0, 0, 0, 0, 0, 0, 0], 0), Ok(true));
    assert!(
        fx.world
            .people
            .iter()
            .any(|id| fx.world.objects[id].guid == widget),
        "routine 32 should resolve known family 0 and create missing member"
    );

    // 3. Routine 4 also succeeds across multiple consecutive joins in the same
    //    BHAV when `active_family` starts as an explicit family 0 snapshot,
    //    keeping family 0 live for subsequent joins, visitor_pass, and
    //    routine 32 without going stale after the first join.
    let (mut fx_held, _, _) = crate::create_person::visitors();
    let held_slot_id = {
        let (idx, rec) = fx_held
            .world
            .neighbors
            .slots
            .iter_mut()
            .enumerate()
            .find_map(|(i, s)| s.as_mut().filter(|r| r.guid == widget).map(|r| (i, r)))
            .unwrap();
        rec.data[FAMILY] = 7;
        (idx + 1) as i16
    };
    let second_guid = 0x5555_u32;
    let mut second_rec = record(99, second_guid);
    second_rec.data[FAMILY] = 7;
    fx_held.world.neighbors.slots.push(Some(second_rec));
    let second_slot_id = fx_held.world.neighbors.slots.len() as i16;
    fx_held.world.globals[9] = 0;
    fx_held.world.globals[10] = 0;
    fx_held.world.families = vec![
        family(0, 0, &[SIM_GUID]),
        family(7, 2, &[widget, second_guid]),
    ]
    .into();
    let live_widget = Interpreter::new(&fx_held.program, &fx_held.catalog, fx_held.stream)
        .create_person(&mut fx_held.world, widget)
        .unwrap();
    fx_held
        .world
        .objects
        .get_mut(&live_widget)
        .unwrap()
        .person
        .as_mut()
        .unwrap()
        .data[32] = 1;
    fx_held.add(
        SIM_FILE,
        4096,
        tree(vec![
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, held_slot_id, 1),
            ins(1, 2, RETURN_FALSE, [4, 0, 0, 0, 0, 0, 0, 0]),
            assign(scope::STACK_OBJECT, 0, scope::LITERAL, second_slot_id, 3),
            ins(1, RETURN_TRUE, RETURN_FALSE, [4, 0, 0, 0, 0, 0, 0, 0]),
        ]),
    );
    fx_held.thread(SIM, 4096, &[]);
    let held_members = [SIM_GUID];
    let mut interp_held = Interpreter::new(&fx_held.program, &fx_held.catalog, fx_held.stream);
    interp_held.active_family = Some(&held_members);
    assert_eq!(
        interp_held.turn(&mut fx_held.world, SIM, 20),
        Ok(Status::Returned(true))
    );
    assert_eq!(
        fx_held.world.families[0].members,
        vec![SIM_GUID, widget, second_guid]
    );
    assert_eq!(
        fx_held.world.objects[&live_widget]
            .person
            .as_ref()
            .unwrap()
            .data[32],
        0,
        "visitor_pass must see the newly joined family 0 member"
    );

    // 4. When `active_family` names a different roster than family 0 (e.g. an
    //    empty family during load or a non-family-0 group), routine 4 traps.
    fx_held.thread(SIM, 4096, &[]);
    let mut interp_mismatch = Interpreter::new(&fx_held.program, &fx_held.catalog, fx_held.stream);
    interp_mismatch.active_family = Some(&[]);
    let mismatch_err = interp_mismatch
        .turn(&mut fx_held.world, SIM, 20)
        .unwrap_err();
    assert!(
        matches!(mismatch_err.trap.kind(), sims_vm::TrapKind::Unsupported(_)),
        "{mismatch_err}"
    );

    // 5. When family 0 is genuinely missing from `world.families`, both
    //    routines 4 and 32 trap loudly with TrapKind::Unsupported.
    fx.world.families.retain(|f| f.id != 0);
    let err4 = sim_runs(&mut fx, 1, [4, 0, 0, 0, 0, 0, 0, 0], slot_id).unwrap_err();
    assert!(
        matches!(err4.trap.kind(), sims_vm::TrapKind::Unsupported(_)),
        "{err4}"
    );
    let err32 = sim_runs(&mut fx, 1, [32, 0, 0, 0, 0, 0, 0, 0], 0).unwrap_err();
    assert!(
        matches!(err32.trap.kind(), sims_vm::TrapKind::Unsupported(_)),
        "{err32}"
    );
}

/// Runs Generic Sims Call routine 33 as the Sim, with `stack` naming a
/// record and temp 0 naming the family it joins.
fn join_family_in_temp(fx: &mut Fixture, stack: i16, family: i16) -> Result<bool, sims_vm::Fault> {
    fx.sim_mut().temps[0] = family;
    sim_runs(fx, 1, [33, 0, 0, 0, 0, 0, 0, 0], stack)
}

#[test]
fn generic_call_33_adds_a_neighbor_to_the_family_temp_0_names() {
    // 0x450f8a: routine 4 with the family 0x425d69 finds by temp 0, not
    // the active one (global 9 is 5 here).
    let mut fx = leaving();
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0;
    fx.world.neighbors.get_mut(2).unwrap().data[67] = 9;
    fx.world.families[0].members = vec![ANNE];
    fx.world.families[1].members = vec![ANNE];
    fx.world.family_flags.insert(7, 0x0f);
    {
        let sim = fx.sim_mut().person.as_mut().unwrap();
        sim.data[FAMILY] = 0;
        sim.data[67] = 9;
    }
    assert_eq!(join_family_in_temp(&mut fx, 2, 7), Ok(true));
    assert_eq!(fx.world.families[0].members, [ANNE, SIM_GUID]);
    assert!(fx.world.families[0].stale);
    assert_eq!(fx.world.families[1].members, [ANNE]);
    assert!(!fx.world.families[1].stale);
    assert_eq!(fx.world.family_flags[&7], 0x07);
    let rec = fx.world.neighbors.get(2).unwrap();
    assert_eq!((rec.data[FAMILY], rec.data[67]), (7, 0));
    let sim = fx.sim().person.as_ref().unwrap();
    assert_eq!((sim.data[FAMILY], sim.data[67]), (7, 0));

    // Leaving the current family first (family 5 → family 7).
    let mut fx = leaving();
    fx.world.families[0].members = vec![ANNE];
    assert_eq!(join_family_in_temp(&mut fx, 2, 7), Ok(true));
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
    assert_eq!(fx.world.families[0].members, [ANNE, SIM_GUID]);
    assert_eq!(fx.world.neighbors.get(2).unwrap().data[FAMILY], 7);

    // Already a member: the false branch (0x451008 is skipped).
    let mut fx = leaving();
    fx.world.neighbors.get_mut(2).unwrap().data[FAMILY] = 0;
    assert_eq!(join_family_in_temp(&mut fx, 2, 7), Ok(false));
    assert_eq!(fx.world.families[0].members, [SIM_GUID]);
}

#[test]
fn generic_call_33_checks_the_record_then_the_family() {
    // No record: native error 0x37 (0x450fbd), before the family.
    let mut fx = leaving();
    for stack in [0, 3, -1] {
        assert_eq!(
            code(join_family_in_temp(&mut fx, stack, 9)),
            Some(0x37),
            "{stack}"
        );
    }
    // No family with that ID: the false branch, nothing changes
    // (0x450fd3).
    let families = fx.world.families.clone();
    let record = fx.world.neighbors.get(2).unwrap().data.clone();
    let person = fx.sim().person.as_ref().unwrap().data.clone();
    for family in [9, -1, 0x7fff] {
        assert_eq!(join_family_in_temp(&mut fx, 2, family), Ok(false));
    }
    assert_eq!(fx.world.families, families);
    assert_eq!(fx.world.neighbors.get(2).unwrap().data, record);
    assert_eq!(fx.sim().person.as_ref().unwrap().data, person);
    // Nor with ID 0, while the list holds no family 0.
    assert_eq!(join_family_in_temp(&mut fx, 2, 0), Ok(false));
    assert_eq!(fx.world.families, families);
}

#[test]
fn generic_call_33_joins_family_0_of_the_neighborhood() {
    // Temp 0 of 0 names the list's family 0 (0x425d69), which the loader
    // always keeps: the record leaves family 5 and joins it.
    let mut fx = leaving();
    fx.world.families.push(family(0, 0, &[ANNE]));
    for family in &mut fx.world.families {
        family.stale = false;
    }
    assert_eq!(join_family_in_temp(&mut fx, 2, 0), Ok(true));
    assert_eq!(fx.world.families[2].members, [ANNE, SIM_GUID]);
    assert!(fx.world.families[2].stale);
    assert_eq!(fx.world.families[1].members, [ANNE, SIM_GUID]);
    assert_eq!(fx.world.neighbors.get(2).unwrap().data[FAMILY], 0);
    // While global 9 is 0 family 0 is also the held family, as for
    // routine 4. The family is looked up first (0x450fc2 → 0x425d69,
    // 0x450fd3), so with no family 0 the routine takes the false branch
    // before the held family matters, and nothing changes.
    let mut fx = leaving();
    fx.world.globals[9] = 0;
    let families = fx.world.families.clone();
    let record = fx.world.neighbors.get(2).unwrap().data.clone();
    assert_eq!(join_family_in_temp(&mut fx, 2, 0), Ok(false));
    assert_eq!(fx.world.families, families);
    assert_eq!(fx.world.neighbors.get(2).unwrap().data, record);
}

#[test]
fn a_join_the_visitor_pass_would_fail_changes_nothing() {
    // Global 9 names a family that is gone: the visitor pass (0x42a2b4)
    // that follows the leave and the join would fail, so neither starts.
    for routine in [33, 6] {
        let mut fx = leaving();
        fx.world.globals[9] = 3;
        let families = fx.world.families.clone();
        let record = fx.world.neighbors.get(2).unwrap().data.clone();
        let person = fx.sim().person.as_ref().unwrap().data.clone();
        fx.sim_mut().temps[0] = 7;
        assert!(
            matches!(
                trap(sim_runs(&mut fx, 1, [routine, 0, 0, 0, 0, 0, 0, 0], 2)),
                sims_vm::TrapKind::Invalid(_)
            ),
            "routine {routine}"
        );
        assert_eq!(fx.world.families, families, "routine {routine}");
        assert_eq!(fx.world.neighbors.get(2).unwrap().data, record);
        assert_eq!(fx.sim().person.as_ref().unwrap().data, person);
    }
}
