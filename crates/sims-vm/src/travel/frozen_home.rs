//! The frozen home lot on return: its deferred joiners, its frozen tails, and reconciling it with the returning household.

use super::*;

/// Maximum addressable instruction index in a Sims 1 BHAV (`0xfa`, i.e. 251
/// addressable instructions; `0xfb..=0xff` are return/error sentinels).
const LAST_BHAV_NODE: u8 = 0xfa;
const MAX_BHAV_NODES: usize = LAST_BHAV_NODE as usize + 1;

/// Whether `world` currently has any person object with `guid` (placed or
/// off-lot).
fn has_person(world: &World, guid: u32) -> bool {
    world.people.iter().any(|id| {
        world
            .objects
            .get(id)
            .is_some_and(|o| o.guid == guid && o.person.is_some())
    })
}

/// Whether `world` currently has a person with `guid` placed on-lot (not off-lot
/// at negative coordinates such as `[-16, -16]`).
pub(super) fn is_placed_on_lot(world: &World, guid: u32) -> bool {
    world.people.iter().any(|id| {
        world.objects.get(id).is_some_and(|o| {
            o.guid == guid
                && o.person.is_some()
                && crate::placement::on_lot([o.position[0], o.position[1]])
        })
    })
}

/// Newly joined household members whose eager home-lot placement was deferred
/// to a resuming post-departure tail (`tail_traveler`, `tail_tree`) expected to
/// run Generic Sims Call routine 32. If that tail exits or resets without
/// placing them on-lot, [`reconcile_deferred_joiners`] places them at the curb
/// (reusing any off-lot instance already created) and clears their kind-2
/// saved-state tokens so no joiner is stranded.
///
/// `pending_reset` tracks members that recovery already placed on-lot whose
/// post-placement `reset_person_after_purge` failed, so a later retry still
/// finishes the reset and kind-2 token cleanup rather than treating on-lot
/// placement alone as complete.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DeferredJoiners {
    pub(crate) tail_traveler: u32,
    pub(crate) tail_tree: u16,
    pub(crate) members: Vec<u32>,
    #[serde(default)]
    pub(crate) pending_reset: Vec<u32>,
}

/// Checks whether a home-lot return's deferred joiners have been placed on-lot
/// by the resuming departure tail; if the tail has exited or reset without
/// placing them on-lot, places each missing or still-off-lot member at the
/// curb (reusing any off-lot instance routine 32 already created) and clears
/// its kind-2 saved-state tokens on `world`.
///
/// Any member whose placement or post-placement reset fails remains in `slot`
/// (with `pending_reset` set when placement already succeeded) so a later retry
/// still completes both reset and kind-2 token cleanup.
pub(crate) fn reconcile_deferred_joiners(
    interpreter: &Interpreter<'_>,
    world: &mut World,
    slot: &mut Option<DeferredJoiners>,
) -> Result<(), crate::fault::Fault> {
    let Some(pending) = slot.as_ref() else {
        return Ok(());
    };
    if pending
        .members
        .iter()
        .all(|&g| is_placed_on_lot(world, g) && !pending.pending_reset.contains(&g))
    {
        *slot = None;
        return Ok(());
    }
    let tail_still_running = world.people.iter().any(|id| {
        world.objects.get(id).is_some_and(|o| {
            o.guid == pending.tail_traveler
                && o.person.is_some()
                && o.stack.iter().any(|f| f.tree_id() == pending.tail_tree)
        })
    });
    if tail_still_running {
        return Ok(());
    }
    let active_family_id = world.globals.get(9).copied().map(i32::from).unwrap_or(0);
    let active_members: Vec<u32> = world
        .families
        .iter()
        .find(|f| f.id == active_family_id)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let anchor = find_arrival_anchor(world, None);
    let mut used_tiles = BTreeSet::new();
    let (members, prev_pending_reset) = {
        let pending = slot.as_ref().expect("checked Some above");
        (pending.members.clone(), pending.pending_reset.clone())
    };
    let mut remaining = Vec::new();
    let mut next_pending_reset = Vec::new();
    let mut first_err: Option<crate::fault::Fault> = None;
    for guid in members {
        let needs_reset = prev_pending_reset.contains(&guid);
        if (is_placed_on_lot(world, guid) && !needs_reset)
            || !active_members.contains(&guid)
            || world.neighbors.first_of(guid).is_none()
        {
            continue;
        }
        let existing_person = world.people.iter().copied().find(|id| {
            world
                .objects
                .get(id)
                .is_some_and(|o| o.guid == guid && o.person.is_some())
        });
        let person_id = if let Some(id) = existing_person {
            id
        } else {
            match interpreter.create_person(world, guid) {
                Ok(id) => {
                    if let Err(trap) = interpreter.attach_neighbor(world, id) {
                        remaining.push(guid);
                        first_err.get_or_insert(crate::fault::Fault {
                            object: id,
                            at: None,
                            trap,
                        });
                        continue;
                    }
                    id
                }
                Err(fault) => {
                    remaining.push(guid);
                    first_err.get_or_insert(fault);
                    continue;
                }
            }
        };
        if !is_placed_on_lot(world, guid) {
            let tile_pos = match find_free_arrival_position(
                interpreter,
                world,
                person_id,
                anchor,
                &used_tiles,
            ) {
                Ok(pos) => pos,
                Err(e) => {
                    remaining.push(guid);
                    first_err.get_or_insert(crate::fault::Fault {
                        object: person_id,
                        at: None,
                        trap: crate::fault::Trap::invalid(e.to_string()),
                    });
                    continue;
                }
            };
            used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
            if let Err(e) = place_person_on_tile(interpreter, world, person_id, tile_pos) {
                remaining.push(guid);
                // `place_person_on_tile` updates coordinates before running the
                // `PLACED` callback; if the callback faults, record `pending_reset`
                // so the next retry still finishes the reset and kind-2 cleanup.
                if is_placed_on_lot(world, guid) {
                    next_pending_reset.push(guid);
                }
                first_err.get_or_insert(crate::fault::Fault {
                    object: person_id,
                    at: None,
                    trap: crate::fault::Trap::invalid(e.to_string()),
                });
                continue;
            }
        }
        if let Err(fault) = interpreter.reset_person_after_purge(world, person_id) {
            remaining.push(guid);
            next_pending_reset.push(guid);
            first_err.get_or_insert(fault);
            continue;
        }
        if let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id) {
            clear_saved_state_tokens(world, neighbor);
        }
    }
    if remaining.is_empty() {
        *slot = None;
    } else if let Some(pending) = slot.as_mut() {
        pending.members = remaining;
        pending.pending_reset = next_pending_reset;
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Resolves the resource ID owning `frame`'s private/semi-global trees.
pub(super) fn frame_owner_resource(
    catalog: &Catalog,
    world: &World,
    frame: &sims_formats::saved_objects::Frame,
) -> Option<usize> {
    let type_id = u16::try_from(frame.code_owner_type).ok()?;
    let &owner_guid = world.types.get(&type_id)?;
    crate::interpreter::object_definition(catalog, world, owner_guid).map(|def| def.resource)
}

/// Whether `frame` is a valid, non-trapping `primitive_state == 0`
/// `Sleep`-and-return-true wrapper (such as global `0x0118`, which the
/// community shuttle's departure tree `0x1004` calls at node 3 immediately
/// after Generic Sims Call 17 at node 13).
fn is_sleep_return_true_frame(
    program: &Program,
    catalog: &Catalog,
    world: &World,
    frame: &sims_formats::saved_objects::Frame,
) -> bool {
    const RETURN_TRUE: u8 = 0xfe;
    if frame.primitive_state != 0 || frame.node > u16::from(LAST_BHAV_NODE) {
        return false;
    }
    let Some(owner) = frame_owner_resource(catalog, world, frame) else {
        return false;
    };
    let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, frame.tree_id()) else {
        return false;
    };
    let Some(ins) = behavior.instructions.get(usize::from(frame.node)) else {
        return false;
    };
    if ins.opcode != 0 || ins.on_true != RETURN_TRUE {
        return false;
    }
    // Match `primitives/sleep.rs`: operand word 0 selects the frame parameter
    // holding the sleep count, and an out-of-range index traps at execution.
    let param_index = i16::from_le_bytes([ins.operands[0], ins.operands[1]]);
    usize::try_from(param_index).is_ok_and(|i| i < frame.parameters.len())
}

/// Branches a single instruction can take inside a departure tree's local CFG:
/// - `Sleep` (0) and `Idle For Input` (17) only exit via `on_true`.
/// - `Expression` (2) stops on literal traps (`operator > 20`, non-writable
///   literal LHS, literal div/mod by 0, literal flag outside `0..=16`, negative
///   literal `isqrt`), evaluates constant literal-vs-literal comparisons
///   identically to `primitives/expression.rs`, and omits impossible `on_false`
///   edges on pure-mutating operators.
fn local_instruction_branches(ins: &sims_formats::behavior::Instruction) -> (bool, bool) {
    match ins.opcode {
        0 | 17 => (true, false),
        2 => {
            let operator = ins.operands[5];
            if operator > 20 {
                return (false, false);
            }
            let left_scope = ins.operands[6];
            let right_scope = ins.operands[7];
            let lhs = i32::from(i16::from_le_bytes([ins.operands[0], ins.operands[1]]));
            let rhs = i32::from(i16::from_le_bytes([ins.operands[2], ins.operands[3]]));
            let pure_mut = matches!(operator, 3..=7 | 9 | 10 | 12 | 13 | 18..=20);
            if left_scope == 7 && (pure_mut || matches!(operator, 11 | 17)) {
                return (false, false);
            }
            if right_scope == 7 {
                if matches!(operator, 7 | 12) && rhs == 0 {
                    return (false, false);
                }
                if matches!(operator, 8..=10) && !(0..=16).contains(&rhs) {
                    return (false, false);
                }
                if operator == 20 && rhs < 0 {
                    return (false, false);
                }
                if left_scope == 7 {
                    let constant = match operator {
                        0 => Some(lhs > rhs),
                        1 => Some(lhs < rhs),
                        2 => Some(lhs == rhs),
                        8 => Some(lhs & 1i32.wrapping_shl((rhs - 1) as u32) != 0),
                        14 => Some(lhs >= rhs),
                        15 => Some(lhs <= rhs),
                        16 => Some(lhs != rhs),
                        _ => None,
                    };
                    if let Some(res) = constant {
                        return (res, !res);
                    }
                }
            }
            (true, !pure_mut)
        }
        _ => (true, true),
    }
}

/// Checks whether the surviving frozen stack of `guid` on `world` holds a
/// verified post-routine-17 departure continuation whose pre-routine-32 local
/// CFG leads directly to Generic Sims Call routine 32
/// (`bring_missing_family_members`, `0x450cf2`), returning the departure
/// frame's `tree_id` when deferral is safe.
///
/// Bounded to the `<= 251` addressable instructions (`0..=0xfa`) of that single
/// BHAV (optionally unwinding one validated `Sleep`-and-return-true wrapper
/// such as `0x0118` atop `0x1004` node 3). Rejects any live early-return bypass
/// (`0xfe`, or `0xff` outside `Set To Next` / `Find Location For`), literal
/// traps, invalid sentinel nodes, and dead-end loops that cannot reach routine
/// 32; runtime lookup failures (`Set To Next` / `Find Location For` `0xff`) or
/// resets are additionally caught by [`DeferredJoiners`].
pub(super) fn frozen_tail_calls_routine_32(
    program: &Program,
    catalog: &Catalog,
    world: &World,
    guid: u32,
) -> Option<u16> {
    const RETURN_TRUE: u8 = 0xfe;
    const RETURN_FALSE: u8 = 0xff;
    const SET_TO_NEXT: u16 = 0x001f;
    const FIND_LOCATION_FOR: u16 = 0x0010;

    let object = world.people.iter().find_map(|id| {
        world
            .objects
            .get(id)
            .filter(|o| o.guid == guid && o.person.is_some())
    })?;
    let top = object.stack.last()?;

    // Unwind a single valid `Sleep`-and-return-true wrapper (e.g. global
    // `0x0118` called by `0x1004` node 3 immediately after routine 17 at node
    // 13) when present.
    let (dep_frame, start_node) =
        if object.stack.len() >= 2 && is_sleep_return_true_frame(program, catalog, world, top) {
            let caller = &object.stack[object.stack.len() - 2];
            if caller.primitive_state != 0 || caller.node > u16::from(LAST_BHAV_NODE) {
                return None;
            }
            let owner = frame_owner_resource(catalog, world, caller)?;
            let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, caller.tree_id())
            else {
                return None;
            };
            let limit = behavior.instructions.len().min(MAX_BHAV_NODES);
            let call_ins = behavior.instructions[..limit].get(usize::from(caller.node))?;
            if call_ins.opcode != top.tree_id()
                || (top.tree_id() >= 0x1000 && top.code_owner_type != caller.code_owner_type)
                || call_ins.on_true > LAST_BHAV_NODE
                || usize::from(call_ins.on_true) >= limit
            {
                return None;
            }
            (caller, usize::from(call_ins.on_true))
        } else {
            if top.node > u16::from(LAST_BHAV_NODE) {
                return None;
            }
            (top, usize::from(top.node))
        };

    if dep_frame.primitive_state != 0 || dep_frame.node > u16::from(LAST_BHAV_NODE) {
        return None;
    }
    let owner = frame_owner_resource(catalog, world, dep_frame)?;
    let crate::program::Tree::Behavior(_, behavior) = program.tree(owner, dep_frame.tree_id())
    else {
        return None;
    };
    let limit = behavior.instructions.len().min(MAX_BHAV_NODES);
    if usize::from(dep_frame.node) >= limit || start_node >= limit {
        return None;
    }
    let instructions = &behavior.instructions[..limit];

    // Require that `dep_frame` sits directly at the `on_true` continuation of a
    // Generic Sims Call 17 (departure) instruction in this same BHAV (matching
    // `0x1004` node 13 -> `on_true = 3`).
    let at_departure_resume = instructions.iter().any(|ins| {
        ins.opcode == 1
            && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 17
            && u16::from(ins.on_true) == dep_frame.node
    });
    if !at_departure_resume {
        return None;
    }

    // Forward walk over the pre-routine-32 subgraph (at most 251 addressable
    // nodes), marking `visited` on push so the fixed stack worklist never
    // overflows.
    let mut visited = [false; MAX_BHAV_NODES];
    let mut is_r32 = [false; MAX_BHAV_NODES];
    let mut edges: [(Option<u8>, Option<u8>); MAX_BHAV_NODES] = [(None, None); MAX_BHAV_NODES];
    let mut worklist = [0u8; MAX_BHAV_NODES];
    let mut top_idx = 1usize;
    visited[start_node] = true;
    worklist[0] = start_node as u8;
    let mut saw_routine_32 = false;

    while top_idx > 0 {
        top_idx -= 1;
        let node = usize::from(worklist[top_idx]);
        let ins = &instructions[node];
        if ins.opcode == 1 && u16::from_le_bytes([ins.operands[0], ins.operands[1]]) == 32 {
            is_r32[node] = true;
            saw_routine_32 = true;
            continue;
        }
        let (take_true, take_false) = local_instruction_branches(ins);
        if !take_true && !take_false {
            return None;
        }
        let mut next_true = None;
        if take_true {
            if ins.on_true <= LAST_BHAV_NODE && usize::from(ins.on_true) < limit {
                next_true = Some(ins.on_true);
                let idx = usize::from(ins.on_true);
                if !visited[idx] {
                    visited[idx] = true;
                    worklist[top_idx] = ins.on_true;
                    top_idx += 1;
                }
            } else {
                return None;
            }
        }
        let mut next_false = None;
        if take_false {
            if ins.on_false <= LAST_BHAV_NODE && usize::from(ins.on_false) < limit {
                next_false = Some(ins.on_false);
                let idx = usize::from(ins.on_false);
                if !visited[idx] {
                    visited[idx] = true;
                    worklist[top_idx] = ins.on_false;
                    top_idx += 1;
                }
            } else if ins.on_false == RETURN_TRUE {
                return None;
            } else if ins.on_false == RETURN_FALSE {
                if !matches!(ins.opcode, SET_TO_NEXT | FIND_LOCATION_FOR) {
                    return None;
                }
            } else if !take_true {
                // `on_false` is the sole live branch and traps (`0xfd` / OOB).
                return None;
            }
        }
        edges[node] = (next_true, next_false);
    }

    if !saw_routine_32 {
        return None;
    }

    // Reverse reachability over the <= 251 visited pre-routine-32 nodes:
    // reject any visited node that cannot reach routine 32 (e.g. a dead-end
    // loop branch).
    let mut can_reach_r32 = is_r32;
    loop {
        let mut changed = false;
        for node in 0..limit {
            if !visited[node] || can_reach_r32[node] {
                continue;
            }
            let (t, f) = edges[node];
            if t.is_some_and(|n| can_reach_r32[usize::from(n)])
                || f.is_some_and(|n| can_reach_r32[usize::from(n)])
            {
                can_reach_r32[node] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for node in 0..limit {
        if visited[node] && !can_reach_r32[node] {
            return None;
        }
    }

    Some(dep_frame.tree_id())
}

type ReconciledHome = (Lot, Vec<(u32, u16)>, Vec<i16>);

/// Restores the frozen home lot snapshot from REDB, reconciles neighborhood
/// records (`NBRS`, `FAMI`, `NGBH`, `TATT`, `made_characters`, inventories,
/// MagiCoins, funds), updates returning household travelers where the
/// departure froze them (placing a member the lot lacks at the home
/// curb/portal) with zero duplicate or orphaned objects, preserves the frozen
/// home clock and non-traveling Sims/pets for an occupied home, and selects
/// as the house load does.
///
/// `tail_traveler` is the GUID of the traveler whose frozen stack runs the
/// departure's tail on this lot ([`PersistedTravelRecord::departure_tail`]):
/// it keeps the motives it left with, as the house file holds them, until
/// the tail's routine 21 reads back the ones the trip home saved. Every
/// other traveler gets the trip's live motives here, as the tail's work
/// for them is done.
#[allow(clippy::too_many_arguments)]
pub(super) fn reconcile_frozen_home_lot(
    runtime: StoreRuntime,
    store_id: u128,
    session: &TravelSession,
    frozen_home_bytes: &[u8],
    final_funds: i32,
    returning_states: &[LiveTravelerSnapshot],
    game: Option<GameThread<'_>>,
    instance_types: Option<&BTreeSet<u32>>,
    answers: &[u8],
    frames: Frames,
    tail_traveler: Option<u32>,
) -> Result<ReconciledHome, TravelError> {
    let saved = Saved::decode(frozen_home_bytes).map_err(|e| {
        TravelError::Lot(format!(
            "decoding frozen home lot {}: {e}",
            session.home_house
        ))
    })?;
    if saved.house != session.home_house {
        return Err(TravelError::SessionMismatch(format!(
            "frozen home lot is house {}, session expects {}",
            saved.house, session.home_house
        )));
    }
    let StoreRuntime {
        install,
        index,
        catalog,
        program,
        surfaces,
        stored,
        ..
    } = runtime;
    let origin_instance_id = stored.instance_id;
    let origin_revision = stored.revision;
    let family_members = stored
        .families
        .get(&session.home_family)
        .map(|f| f.members.clone())
        .unwrap_or_default();
    let family_magic = stored
        .families
        .get(&session.home_family)
        .map(|f| f.magic_history())
        .transpose()
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .flatten();
    // A household every member left on the trip is gone (0x428071 →
    // 0x425efb), so nobody lives in the house (0x425d95) and the house
    // load selects family 0, with no funds (0x428328..0x42833b).
    let home_family = if stored.families.contains_key(&session.home_family) {
        session.home_family
    } else {
        0
    };

    let needs_legacy_offsets = saved.needs_legacy_animator_offsets();
    let mut world = saved.world;
    // A trip that left reads the home's file back, whose clear erases the
    // registry's table (`Interpreter::clear`); one that never left goes on
    // with the frozen lot's.
    if game.is_some() {
        world.empty_table();
    }
    // The household as the home lot froze it, before the neighborhood's
    // families replace the lot's.
    let frozen_members: BTreeSet<u32> = world
        .families
        .iter()
        .find(|family| family.id == i32::from(session.home_family))
        .map(|family| family.members.iter().copied().collect())
        .unwrap_or_default();
    // Capture authoritative frozen clock and tick counters directly from the
    // decoded `Saved` home snapshot (never trusting caller-supplied session
    // fields).
    let frozen_ticks = saved.ticks;
    let frozen_world_ticks = world.ticks;
    let frozen_clock = (
        world.globals.get(GLOBAL_HOURS).copied().unwrap_or(0),
        world.globals.get(GLOBAL_MINUTES).copied().unwrap_or(0),
        world.globals.get(GLOBAL_SECONDS).copied().unwrap_or(0),
    );
    let content_nh = stored.to_content_neighborhood();
    let reg = neighborhood_registry(
        &index,
        &catalog,
        &stored.made_characters,
        &stored.deleted_characters,
    );
    world
        .read_neighbors(&content_nh, &reg)
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    world.delete_empty_families();
    world.type_attributes = program
        .type_attributes(&catalog)
        .map_err(|e| TravelError::Lot(e.to_string()))?
        .into();
    if let Some(saved_tatt) = &stored.type_attributes {
        world.read_type_attributes(saved_tatt);
    }
    world.characters = stored.made_characters.clone();

    if let Some(slot) = world.globals.get_mut(GLOBAL_BUDGET_MODE) {
        *slot = 0;
    }
    // 0x42821a notes the residents before the family is selected.
    let residents_before = world.residents();
    world
        .select_family(
            i16::try_from(home_family).map_err(|e| TravelError::Lot(e.to_string()))?,
            i16::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?,
            final_funds,
            family_magic,
        )
        .map_err(|e| TravelError::Lot(e.to_string()))?;
    ensure_today_budget_slot(&mut world);

    // The frozen clock is the house load's starting clock. A vacant zoned
    // home can then take the 10:00 branch (0x4f1ba3).
    if let Some(h) = world.globals.get_mut(GLOBAL_HOURS) {
        *h = frozen_clock.0;
    }
    if let Some(m) = world.globals.get_mut(GLOBAL_MINUTES) {
        *m = frozen_clock.1;
    }
    if let Some(s) = world.globals.get_mut(GLOBAL_SECONDS) {
        *s = frozen_clock.2;
    }
    world.ticks = frozen_world_ticks;

    let (returning_travelers, selected_sim, cleared_token_neighbors, deferred_joiners) = {
        let interpreter = Interpreter {
            view_rotation: saved.view_rotation,
            view_centre: saved.view_centre,
            active_family: Some(&family_members),
            ..Interpreter::new(&program, &catalog, Stream::Global)
        };
        if needs_legacy_offsets {
            interpreter.backfill_legacy_animator_offsets(&mut world);
        }
        // A member of the household who left the family on the trip
        // (routine 6), whether it came home with the trip or stayed on an
        // earlier lot, is no member the home lot makes any more: its frozen
        // person goes with the purge, and its record stays in the
        // neighborhood.
        let left_household: BTreeSet<u32> = frozen_members
            .iter()
            .copied()
            .filter(|guid| !family_members.contains(guid))
            .collect();
        let lot_epoch = saved.deletion_epoch;
        let orphaned_home: Vec<u16> = world
            .people
            .iter()
            .copied()
            .filter(|&pid| {
                world.objects.get(&pid).is_some_and(|o| {
                    o.person.is_some()
                        && (left_household.contains(&o.guid)
                            || stored.deleted_characters.contains(&o.guid)
                            || world.neighbors.first_of(o.guid).is_none()
                            || stored
                                .deleted_at_epoch
                                .get(&o.guid)
                                .is_some_and(|&del| lot_epoch < del))
                })
            })
            .collect();
        // The game's instance lists, before the indicators are made again
        // (a replacement is appended to its type's list after the lot's
        // own, as the factory appends it). The frozen home's own lists are
        // the same game's, made before the trip: kept, for a trip from
        // before envelope version 9 that did not carry them.
        if let Some(types) = instance_types {
            world.reread_instance_lists(types.iter().copied(), &orphaned_home);
        }
        let _ = interpreter
            .ensure_indicators(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;

        // Purge any orphaned/deleted non-traveling visitors (e.g. a neighbor
        // whose home lot was bulldozed while this household was away) BEFORE
        // re-attaching surviving persons, matching `lifecycle::boot_from_saved_lot`.
        let returning_household_guids: BTreeSet<u32> = returning_states
            .iter()
            .filter(|s| s.is_household_member)
            .map(|s| s.guid)
            .collect();
        // The outfit rows of a deleted visitor, and of any character
        // deleted since the home lot froze, go too; one who only left the
        // household keeps its rows, as its character does.
        let purged: BTreeSet<u32> = orphaned_home
            .iter()
            .filter_map(|id| world.objects.get(id).map(|o| o.guid))
            .filter(|guid| !left_household.contains(guid))
            .collect();
        crate::lifecycle::outfit_rows::drop_deleted_rows(
            &mut world.made_outfits,
            &purged,
            &stored.deleted_characters,
            &stored.deleted_at_epoch,
            lot_epoch,
        );
        // The C runtime's stream and the files read are the game's: the
        // original reads the saved home back from where the visited lot
        // left the stream, and the read draws from it
        // (`crate::objects::reread_people`), with the records and
        // made characters as the trip left them. A character deleted since
        // draws nothing, as a load strips it before the read; what its
        // strip below draws, and a member who joined while away, come
        // after. A trip that never left (`game` None) keeps the frozen
        // lot's stream.
        if let Some(game) = &game {
            game.carry_into(&mut world, &orphaned_home);
            crate::objects::reread_people(&program.people, &mut world, game.crt, &orphaned_home)
                .map_err(|trap| {
                    TravelError::Lot(format!("rereading the home lot's people: {trap}"))
                })?;
        }
        let mut home_people_to_reset = BTreeSet::new();
        let mut home_objects_to_reset = BTreeSet::new();
        for pid in orphaned_home {
            let (p_reset, o_reset) =
                strip_person_for_travel_deferred(&interpreter, &mut world, pid)?;
            home_people_to_reset.extend(p_reset);
            home_objects_to_reset.extend(o_reset);
        }

        // Re-attach all surviving non-traveling Sims on the home lot from latest NBRS.
        for pid in world.people.clone() {
            if let Some(obj) = world.objects.get(&pid)
                && obj.person.is_some()
                && !returning_household_guids.contains(&obj.guid)
            {
                interpreter
                    .attach_neighbor(&mut world, pid)
                    .map_err(|e| TravelError::Lot(format!("attaching home person {pid}: {e}")))?;
            }
        }
        // The tail runs only where the purge leaves its traveler's frozen
        // stack: a thread the purge resets (its tree used a person deleted
        // while the household was away) lost the tree. The return then
        // does what it still can of the tail's work here: the traveler
        // gets the trip's live motives (below), and its saved-state tokens
        // go, as the tail would leave them. The kind-3 token and the
        // companion stay, as for a caller with no tail on the home lot.
        let mut cleared_token_neighbors = Vec::new();
        let tail_kept = tail_traveler.filter(|&guid| {
            world.people.iter().any(|id| {
                !home_people_to_reset.contains(id)
                    && world
                        .objects
                        .get(id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
            })
        });
        if let Some(guid) = tail_traveler.filter(|_| tail_kept.is_none())
            && let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id)
        {
            clear_saved_state_tokens(&mut world, neighbor);
            cleared_token_neighbors.push(neighbor);
        }
        let tail_traveler = tail_kept;
        apply_post_purge_resets(
            &interpreter,
            &mut world,
            home_people_to_reset,
            home_objects_to_reset,
        )?;

        // The original reloads the home house as the departure saved it
        // (0x4f1ae9): a traveler the frozen lot holds comes back where it
        // left, still in the tree that sent it, whose tail finishes the
        // return (the Magic Town hole's tree 0x1001 from node 52 calls
        // Generic Sims Call 42 to select it). Its selection is the house
        // load's ([`Interpreter::select_resident`], below). Only a member
        // the frozen lot lacks is made and placed at the curb.
        let anchor = find_arrival_anchor(&world, None);
        let mut used_tiles = BTreeSet::new();
        let mut reconciled_pairs = Vec::new();
        let home_i16 =
            i16::try_from(session.home_house).map_err(|e| TravelError::Lot(e.to_string()))?;

        for snap in returning_states.iter().filter(|s| s.is_household_member) {
            // Find all instances of this returning member on the home lot,
            // stripping any duplicate so zero duplicate/orphaned objects exist.
            let mut matching: Vec<u16> = world
                .people
                .iter()
                .copied()
                .filter(|&id| {
                    world
                        .objects
                        .get(&id)
                        .is_some_and(|o| o.guid == snap.guid && o.person.is_some())
                })
                .collect();
            let frozen = matching.first().copied();
            let person_id = if let Some(primary) = frozen {
                for extra in matching.drain(1..) {
                    strip_person_for_travel(&interpreter, &mut world, extra)?;
                }
                primary
            } else {
                interpreter
                    .create_person(&mut world, snap.guid)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "recreating returning traveler 0x{:08X} on home lot: {e}",
                            snap.guid
                        ))
                    })?
            };
            // The fame the frozen person left with, before its record's
            // is read back.
            let frozen_fame = world
                .objects
                .get(&person_id)
                .and_then(|o| o.person.as_ref())
                .and_then(|p| p.data.get(PERSON_FAME_LEVEL).copied());

            interpreter
                .attach_neighbor(&mut world, person_id)
                .map_err(|e| {
                    TravelError::Lot(format!(
                        "attaching returning traveler {person_id} on home lot: {e}"
                    ))
                })?;

            let saved_fame = snap
                .person_data
                .get(PERSON_FAME_LEVEL)
                .copied()
                .unwrap_or(0);
            if let Some(f) = world
                .objects
                .get_mut(&person_id)
                .and_then(|o| o.person.as_mut())
                .and_then(|p| p.data.get_mut(PERSON_FAME_LEVEL))
            {
                *f = saved_fame;
            }
            // If a pre-fix travel envelope departed with a household member
            // whose frozen home instance was off-lot at school/work
            // (`person.data[87] > 0`, no resuming departure tail), recover
            // them onto the home curb and clear their away badge/state so they
            // return with the household instead of snapping back off-lot. If
            // the traveler was already standing on-lot with a stale badge,
            // only clear word 87 without relocating or resetting them.
            let has_stale_away_badge = frozen.is_some()
                && tail_traveler != Some(snap.guid)
                && world
                    .objects
                    .get(&person_id)
                    .and_then(|o| o.person.as_ref())
                    .and_then(|p| p.data.get(PERSON_AWAY_BADGE).copied())
                    .unwrap_or(0)
                    > 0;
            let frozen_away_badge = has_stale_away_badge
                && (!crate::placement::stands_on_lot(&mut world, person_id).unwrap_or(true)
                    || world
                        .objects
                        .get(&person_id)
                        .and_then(|o| o.data.get(OBJECT_ROOM).copied())
                        .unwrap_or(0)
                        < 0);
            if frozen.is_none() || frozen_away_badge {
                if frozen_away_badge {
                    let _ = crate::placement::unlink_off_lot(&mut world, person_id);
                    if frozen_fame != Some(saved_fame) {
                        world.indicator_queues.queue_star(person_id);
                    }
                }
                let tile_pos = match find_free_arrival_position(
                    &interpreter,
                    &mut world,
                    person_id,
                    anchor,
                    &used_tiles,
                ) {
                    Ok(pos) => pos,
                    Err(_) if frozen_away_badge => {
                        let half = i32::from(world.size) / 2;
                        [(half << 4) | 8, (half << 4) | 8]
                    }
                    Err(err) => return Err(err),
                };
                used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)?;
                interpreter
                    .reset_person_after_purge(&mut world, person_id)
                    .map_err(|e| {
                        TravelError::Lot(format!(
                            "resetting returning traveler {person_id} at home curb: {e}"
                        ))
                    })?;
            } else {
                if has_stale_away_badge
                    && let Some(slot) = world
                        .objects
                        .get_mut(&person_id)
                        .and_then(|o| o.person.as_mut())
                        .and_then(|p| p.data.get_mut(PERSON_AWAY_BADGE))
                {
                    *slot = 0;
                }
                if frozen_fame != Some(saved_fame) {
                    // Fame the trip changed is written over the frozen
                    // person's, which queues it for the indicator refresh as
                    // a script's write of word 81 does (0x45391a -> 0x444962),
                    // so a famous Sim that is not selected gets its star.
                    world.indicator_queues.queue_star(person_id);
                }
            }

            // Re-apply returning live motives, skills, fame, outfits, and home flags.
            let home_rows = world.made_outfits.get(&snap.guid).cloned();
            let frozen_date = frozen.and_then(|id| {
                world.objects[&id]
                    .person
                    .as_ref()
                    .and_then(|p| p.data.get(PERSON_DATE).copied())
            });
            apply_traveler_live_state(
                &mut world,
                person_id,
                snap,
                true,
                saved_fame,
                frozen.is_none().then_some(home_i16),
                frozen.is_some() && tail_traveler == Some(snap.guid),
                true,
            );
            // A frozen traveler keeps its date: word 77 is not a field its
            // record gives back (0x423827).
            if let Some(date) = frozen_date
                && let Some(d) = world
                    .objects
                    .get_mut(&person_id)
                    .and_then(|o| o.person.as_mut())
                    .and_then(|p| p.data.get_mut(PERSON_DATE))
            {
                *d = date;
            }
            // Its outfit rows go over the home lot's row by row: a row the
            // traveler brings none of stays the home lot's.
            if let (Some(mut rows), Some(brought)) = (home_rows, &snap.made_outfits) {
                rows.extend(brought.clone());
                world.made_outfits.insert(snap.guid, rows);
            }
            reconciled_pairs.push((snap.guid, person_id));
        }

        // Unless the surviving resuming departure tail (evaluated after
        // post-purge resets and duplicate-person cleanup) holds a verified
        // post-routine-17 continuation leading to Generic Sims Call routine 32
        // (the community shuttle's departure tree `0x1004`), eagerly create any
        // family member absent from the home lot from its record (0x4f2253),
        // place it with the travelers, and clear its kind-2 tokens (persisted
        // back into the neighborhood store in the same commit) so no joiner is
        // stranded and no stale tokens survive reload. When deferred, record
        // `DeferredJoiners` so an early runtime exit (e.g. `Set To Next` /
        // `Find Location For` returning false or a thread reset) still places
        // the joiner and clears its kind-2 tokens.
        let tail_r32_tree = tail_traveler.and_then(|guid| {
            frozen_tail_calls_routine_32(&program, &catalog, &world, guid).map(|tree| (guid, tree))
        });
        let saved_deferred: BTreeSet<u32> = saved
            .deferred_joiners
            .as_ref()
            .map(|d| d.members.iter().copied().collect())
            .unwrap_or_default();
        let saved_pending_reset: BTreeSet<u32> = saved
            .deferred_joiners
            .as_ref()
            .map(|d| d.pending_reset.iter().copied().collect())
            .unwrap_or_default();
        let missing_members: Vec<u32> = family_members
            .iter()
            .copied()
            .filter(|&guid| {
                if world.neighbors.first_of(guid).is_none() {
                    return false;
                }
                !has_person(&world, guid)
                    || (saved_deferred.contains(&guid)
                        && (!is_placed_on_lot(&world, guid) || saved_pending_reset.contains(&guid)))
            })
            .collect();
        let deferred_joiners = if let Some((tail_guid, tail_tree)) = tail_r32_tree {
            let pending_reset: Vec<u32> = missing_members
                .iter()
                .copied()
                .filter(|g| is_placed_on_lot(&world, *g) && saved_pending_reset.contains(g))
                .collect();
            (!missing_members.is_empty()).then_some(DeferredJoiners {
                tail_traveler: tail_guid,
                tail_tree,
                members: missing_members,
                pending_reset,
            })
        } else {
            let mut carried_members = Vec::new();
            let mut carried_pending_reset = Vec::new();
            for guid in missing_members {
                let is_saved_deferred = saved_deferred.contains(&guid);
                let existing = world.people.iter().copied().find(|id| {
                    world
                        .objects
                        .get(id)
                        .is_some_and(|o| o.guid == guid && o.person.is_some())
                });
                let person_id = if let Some(id) = existing {
                    id
                } else {
                    let id = interpreter.create_person(&mut world, guid).map_err(|e| {
                        TravelError::Lot(format!("making member 0x{guid:08X} on home lot: {e}"))
                    })?;
                    interpreter
                        .attach_neighbor(&mut world, id)
                        .map_err(|e| TravelError::Lot(format!("attaching member {id}: {e}")))?;
                    id
                };
                if !is_placed_on_lot(&world, guid) {
                    let tile_pos = match find_free_arrival_position(
                        &interpreter,
                        &mut world,
                        person_id,
                        anchor,
                        &used_tiles,
                    ) {
                        Ok(pos) => pos,
                        Err(_) if is_saved_deferred => {
                            carried_members.push(guid);
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    used_tiles.insert([tile_pos[0].div_euclid(16), tile_pos[1].div_euclid(16)]);
                    if let Err(e) =
                        place_person_on_tile(&interpreter, &mut world, person_id, tile_pos)
                    {
                        if is_saved_deferred {
                            carried_members.push(guid);
                            if is_placed_on_lot(&world, guid) {
                                carried_pending_reset.push(guid);
                            }
                            continue;
                        }
                        return Err(e);
                    }
                }
                if let Err(e) = interpreter.reset_person_after_purge(&mut world, person_id) {
                    if is_saved_deferred {
                        carried_members.push(guid);
                        if is_placed_on_lot(&world, guid) {
                            carried_pending_reset.push(guid);
                        }
                        continue;
                    }
                    return Err(TravelError::Lot(format!(
                        "resetting member {person_id}: {e}"
                    )));
                }
                if let Some(neighbor) = world.neighbors.first_of(guid).map(|n| n.id) {
                    clear_saved_state_tokens(&mut world, neighbor);
                    cleared_token_neighbors.push(neighbor);
                }
            }
            (!carried_members.is_empty()).then_some(DeferredJoiners {
                tail_traveler: 0,
                tail_tree: 0,
                members: carried_members,
                pending_reset: carried_pending_reset,
            })
        };

        // With no member coming home, a member of the household is
        // selected, never a visitor. A vacant lot selects nobody; its load
        // ends as any vacant lot's does (0x4283cf..0x4285f9).
        if home_family == 0 {
            crate::lifecycle::finish_vacant_selection(
                &interpreter,
                &mut world,
                session.home_house,
                &residents_before,
            )
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        // 0x4fc5f2..0x4fc6c4 sets arrival flags from the target house and
        // zoning. Ordinary residential homes get none. Special ranges and
        // zoning 2 can set a flag even on a homebound request (0x45a826).
        // An aborted departure never loaded a different lot.
        let edit = home_family == 0
            && game.is_some()
            && !matches!(session.home_house, 21..=30 | 40..=49 | 81..=99)
            && crate::boot::lot_zoning(&program, world.globals[10]) != Some(2)
            && crate::lifecycle::apply_vacant_zoned_load(&interpreter, &mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        // The end of the house load (0x4f1ae9). A house keeps global 3 but
        // not the selected mark (see [`Interpreter::announce_house`]), so
        // nobody is selected as it loads: the announce asks for the
        // indicators, clears global 3 and refreshes the indicators (a star
        // for fame the trip brought). Then the family's first member is
        // selected; a vacant lot selects nobody.
        for object in world.objects.values_mut() {
            object.selected = false;
        }
        let _ = interpreter
            .announce_house(&mut world)
            .map_err(|e| TravelError::Lot(e.to_string()))?;
        let target_sim = if home_family != 0 {
            let funds = world.budget.funds;
            interpreter
                .select_resident(&mut world, funds, &family_members)
                .map_err(|e| TravelError::Lot(e.to_string()))?
        } else {
            None
        };
        if edit {
            interpreter
                .set_mode(&mut world, crate::PanelMode::Buy)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        } else if home_family != 0 {
            interpreter
                .go_live(&mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        if edit || home_family != 0 {
            let _ = interpreter
                .before_frame(&mut world)
                .map_err(|e| TravelError::Lot(e.to_string()))?;
        }
        (
            reconciled_pairs,
            target_sim,
            cleared_token_neighbors,
            deferred_joiners,
        )
    };

    let mut load = LoadReport {
        family: home_family,
        house: session.home_house,
        finished: Some(Finished {
            indicators_made: false,
            sim: selected_sim,
            counted: 0,
        }),
        ..LoadReport::default()
    };
    load.libraries = program.libraries.len();

    let stage_choices_after =
        !answers.is_empty() && (saved.answered || saved.replay_view.is_some());
    let player = if answers.is_empty() || saved.answered || saved.replay_view.is_some() {
        saved.answers
    } else {
        Answers::choices(answers)
    };

    let fast = crate::program::ProgramFast::build(&program, &catalog);
    let mut lot = Lot {
        program,
        removed: Vec::new(),
        auto_save_requested: false,
        fast,
        catalog: Arc::new(catalog),
        architecture_prices: LotPrices::load(&install, &surfaces),
        surfaces,
        world,
        tuning: None,
        player,
        frames,
        ticks: frozen_ticks,
        start: saved.start,
        load,
        halted: false,
        play: Play { fresh: saved.fresh },
        asks: false,
        asking: None,
        asking_special_panel: None,
        special_panels: saved.special_panels,
        special_panel_responses: saved.special_panel_responses,
        answered: saved.answered,
        answered_emergency: false,
        view_rotation: saved.view_rotation,
        floor_rotation: saved.floor_rotation,
        view_centre: saved.view_centre,
        replay_view: saved.replay_view,
        last_dialog_text: saved.last_dialog_text,
        character_names: saved.character_names,
        default_character_name: crate::boot::read_default_character_name(&install),
        lot_name: saved.lot_name,
        lot_description: saved.lot_description,
        loaded: saved.loaded,
        buy_undo: Vec::new(),
        buy_redo: Vec::new(),
        buy_orphans: Vec::new(),
        active_buy_cursor: None,
        declined_trip: None,
        build_undo: Vec::new(),
        build_redo: Vec::new(),
        undo_order: Vec::new(),
        redo_order: Vec::new(),
        active_wall_cursor: None,
        host_clock: None,
        neighborhood_origin: Some(NeighborhoodOrigin {
            store_id,
            neighborhood_id: session.neighborhood_id.clone(),
            instance_id: origin_instance_id,
            revision: origin_revision,
        }),
        committed_outfits: std::collections::BTreeMap::new(),
        coop: None,
        deferred_offline_sync: None,
        move_objects: false,
        live_pip: true,
        nonzero_low_pointer_checks: BTreeSet::new(),
        deferred_joiners,
    };
    if (lot.answered || lot.replay_view.is_some()) && lot.world.fires.is_empty() {
        lot.probe_answered_emergency(true);
    }
    if stage_choices_after {
        lot.player.extend_choices_after(answers);
    }

    Ok((lot, returning_travelers, cleared_token_neighbors))
}
