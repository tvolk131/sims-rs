//! Running one case: setting up its world and creating its objects.

use super::*;

pub(super) fn run_case(
    lot: &Lot,
    file: &TestFile,
    case: &TestCase,
    assumptions: &mut Vec<String>,
) -> Result<Vec<String>> {
    let sim_state = case.sim_state(file);
    let room = case.in_room(file);
    let mut world = empty_world(sim_state.as_ref(), room)?;
    let sounds = RefCell::new(Vec::new());
    let ahead_sounds = RefCell::new(Vec::new());
    let interpreter = |stream, sink| {
        let mut vm = Interpreter::new(&lot.program, &lot.catalog, stream);
        vm.sounds = Some(sink);
        vm
    };
    let mut game = Game {
        lot: interpreter(Stream::Lot, &sounds),
        between: interpreter(Stream::Global, &sounds),
        ahead: interpreter(Stream::Lot, &ahead_sounds),
        tuning: tuning(),
        player: Answers::choices(
            &case
                .answers
                .iter()
                .map(|a| a.saturating_add(1))
                .collect::<Vec<_>>(),
        ),
        kinds: Vec::new(),
        track_kinds: case.expect.dialogs.is_some(),
        rooms: room,
    };

    let tiles = if room { case.tiles(file)? } else { Vec::new() };
    let subject = create(lot, &game.lot, &mut world, lot.subject_guid, assumptions)
        .map_err(|e| e.with_context("creating the subject"))?;
    if let Some(&tile) = tiles.first() {
        place_on_tile(lot, &mut world, subject, tile)
            .map_err(|e| e.with_context("placing the subject"))?;
    }
    for (i, c) in case.given.create.iter().enumerate() {
        let guid = match &c.object {
            CreateRef::Guid(g) if [SIM_GUID, IDLE_GUID].contains(g) => {
                return Err(Error::new(format!(
                    "given.create: GUID {g:#010x} is reserved for the runner's {}",
                    if *g == SIM_GUID {
                        "test Sim"
                    } else {
                        "idle loop"
                    }
                )));
            }
            CreateRef::Guid(g) => *g,
            CreateRef::Slug(s) => *lot.slugs.get(s).ok_or_else(|| {
                Error::new(format!(
                    "given.create: no object '{s}' is loaded (add it to [lot].also)"
                ))
            })?,
        };
        let id = create(lot, &game.lot, &mut world, guid, assumptions)
            .map_err(|e| e.with_context(format!("creating {:?}", c.object)))?;
        if let Some(&tile) = tiles.get(i + 1) {
            place_on_tile(lot, &mut world, id, tile)
                .map_err(|e| e.with_context(format!("placing {:?}", c.object)))?;
        }
    }
    let ids = Ids {
        subject,
        sim: sim_state.as_ref().map(|_| SIM_ID),
    };

    // The case's inputs.
    for (key, i, v) in lot.attr_indices(&case.given.attrs, "given.attrs")? {
        let o = world.objects.get_mut(&subject).expect("made above");
        let len = o.attributes.len();
        *o.attributes.get_mut(usize::from(i)).ok_or_else(|| {
            Error::new(format!(
                "given.attrs.{key}: attribute {i} is past the subject's {len}"
            ))
        })? = v;
    }
    for (what, values, pick) in [
        ("temps", &case.given.temps, 0),
        ("data", &case.given.data, 1),
    ] {
        let o = world.objects.get_mut(&subject).expect("made above");
        let words: &mut [i16] = if pick == 0 { &mut o.temps } else { &mut o.data };
        for (&i, &v) in values {
            let len = words.len();
            *words.get_mut(usize::from(i)).ok_or_else(|| {
                Error::new(format!(
                    "given.{what}.{i}: the subject has {len} {what} words"
                ))
            })? = v;
        }
    }
    for (&i, &v) in &case.given.globals {
        let len = world.globals.len();
        *world
            .globals
            .get_mut(usize::from(i))
            .ok_or_else(|| Error::new(format!("given.globals.{i}: the lot has {len} globals")))? =
            v;
    }
    if let Some(f) = case.given.funds {
        set_funds(&mut world, f);
    }

    // What the run starts from: the dialogs the factory made are the game's before the case.
    game.settle(&mut world)
        .map_err(|why| Error::new(format!("making the lot's objects: {why}")))?;
    if room {
        // The run starts from counted rooms, as a loaded lot's rooms are: the room and the
        // outdoor room around it.
        world.mark_room(1);
        world.mark_room(2);
        game.lot
            .update_pending_rooms(&mut world)
            .map_err(|f| Error::new(format!("counting the room before the run: {f}")))?;
    }
    game.kinds.clear();
    sounds.borrow_mut().clear();
    let queue_before: BTreeSet<i32> = ids
        .sim
        .and_then(|s| world.objects.get(&s))
        .and_then(|o| o.person.as_ref())
        .map(|p| p.queue.iter().map(|a| a.uid).collect())
        .unwrap_or_default();

    let (observed, picked) = match &case.target {
        Target::Interaction(name) => run_interaction(lot, &mut game, &mut world, case, &ids, name)?,
        _ => (run_tree(lot, &mut game, &mut world, case, &ids)?, None),
    };
    if let Some(why) = observed.stopped {
        return Ok(vec![why]);
    }
    // The frame after the run: the rooms its code marked are counted. A room nothing marked
    // keeps its count from before, as in the game.
    if room && let Err(f) = game.lot.update_pending_rooms(&mut world) {
        return Ok(vec![format!("the room update after the run faulted: {f}")]);
    }

    let mut failures = Vec::new();
    check(
        lot,
        &world,
        &case.expect,
        &ids,
        &observed,
        &sounds.borrow(),
        &game.kinds,
        &queue_before,
        picked,
        &mut failures,
    )?;
    Ok(failures)
}

/// Makes an object with the VM's factory (`Interpreter::create`, which runs its Init and its
/// Main's first turn), then applies `idle_main` to what it made of a definition given it,
/// noting each definition replaced in `assumptions`.
fn create(
    lot: &Lot,
    vm: &Interpreter<'_>,
    world: &mut World,
    guid: u32,
    assumptions: &mut Vec<String>,
) -> Result<u16> {
    let before: BTreeSet<u16> = world.objects.keys().copied().collect();
    let id = vm
        .create(world, guid)
        .map_err(|f| Error::new(format!("faulted: {f}")))?;
    // What the creation made of a definition given `idle_main`: the object, or a multi-tile
    // object's tiles (and anything of such a definition its Init or Main made).
    let made: Vec<(u16, (usize, u16))> = world
        .objects
        .iter()
        .filter(|(id, _)| !before.contains(id))
        .filter_map(|(&id, o)| {
            let def = lot.catalog.object(o.guid)?;
            let key = (def.resource, def.chunk);
            lot.idle_defs.contains_key(&key).then_some((id, key))
        })
        .collect();
    if !made.is_empty() {
        replace_returned_mains(lot, world, &made, assumptions)?;
    }
    Ok(id)
}

/// `idle_main`: gives each of `made` (one creation's objects of definitions given the key)
/// whose Main returned on its first turn, in the factory, the idle loop as its thread, as a
/// threaded run gives a thread its tree. A creation whose such objects all still run is a
/// setup error: the key is only for a Main that returns, so it cannot hide another one.
pub(super) fn replace_returned_mains(
    lot: &Lot,
    world: &mut World,
    made: &[(u16, (usize, u16))],
    assumptions: &mut Vec<String>,
) -> Result<()> {
    let returned: Vec<(u16, (usize, u16))> = made
        .iter()
        .copied()
        .filter(|(id, _)| world.objects.get(id).is_some_and(|o| o.stack.is_empty()))
        .collect();
    if returned.is_empty() {
        let names: BTreeSet<String> = made
            .iter()
            .map(|(_, key)| {
                let def = &lot.idle_defs[key];
                format!("{} (OBJD #{}, GUID {:#010x})", def.owner, key.1, def.guid)
            })
            .collect();
        return Err(Error::new(format!(
            "idle_main is only for a Main that returns: {}'s Main is still running after its \
             first turn; drop idle_main",
            names.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    world.insert_type(IDLE_TYPE, IDLE_GUID);
    let (args, locals) = lot.idle_frame;
    for (id, key) in returned {
        world.frame_storage.remove(&id);
        let o = world.objects.get_mut(&id).expect("listed above");
        // As the factory installs a Main (0x47480c): four zero arguments, no stack object.
        o.stack = vec![Frame {
            stack_object: 0,
            tree: IDLE_MAIN,
            node: 0,
            parameters: vec![0; args.max(4)].into(),
            locals: sims_formats::inline_words::InlineWords::from_elem(0, locals),
            primitive_state: 0,
            code_owner_type: IDLE_TYPE as i16,
        }];
        o.set_countdown(-1);
        let def = &lot.idle_defs[&key];
        let line = idle_main_assumption(&def.owner, key.1, def.guid);
        if !assumptions.contains(&line) {
            assumptions.push(line);
        }
    }
    Ok(())
}
