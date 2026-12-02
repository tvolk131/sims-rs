//! Checking a case's expectations against the world it left.

use super::*;

// ---------------------------------------------------------------------------------------
// Checking
// ---------------------------------------------------------------------------------------

fn words(failures: &mut Vec<String>, what: &str, expected: &BTreeMap<u16, i16>, actual: &[i16]) {
    for (&i, &want) in expected {
        match actual.get(usize::from(i)) {
            Some(&got) if got == want => {}
            Some(&got) => failures.push(format!("{what}.{i}: expected {want}, got {got}")),
            None => failures.push(format!(
                "{what}.{i}: expected {want}, but there are only {} words",
                actual.len()
            )),
        }
    }
}

fn motive_name(i: u8) -> String {
    MOTIVE_NAMES
        .iter()
        .find(|(m, _)| *m == i)
        .map_or_else(|| i.to_string(), |(_, n)| (*n).to_owned())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    lot: &Lot,
    world: &World,
    e: &Expect,
    ids: &Ids,
    obs: &Observed,
    sounds: &[SoundEvent],
    dialog_kinds: &[u8],
    queue_before: &BTreeSet<i32>,
    picked: Option<i32>,
    failures: &mut Vec<String>,
) -> Result<()> {
    let got = match (&obs.fault, &obs.note) {
        (Some(f), _) => format!("{} ({f})", obs.outcome),
        (None, Some(n)) => format!("{} ({n})", obs.outcome),
        (None, None) => obs.outcome.to_string(),
    };
    match e.result {
        Some(Outcome::Ok) => {
            if !matches!(obs.outcome, Outcome::Ok | Outcome::True | Outcome::False) {
                failures.push(format!("result: expected ok (no fault), got {got}"));
            }
        }
        Some(want) => {
            if want != obs.outcome {
                failures.push(format!("result: expected {want}, got {got}"));
            }
        }
        None => {
            if matches!(
                obs.outcome,
                Outcome::Error | Outcome::Yield | Outcome::Unavailable
            ) {
                failures.push(format!("result: the run did not finish: {got}"));
            }
        }
    }
    if let Some(want) = &e.error {
        match &obs.fault {
            Some(f) if f.contains(want.as_str()) => {}
            Some(f) => failures.push(format!(
                "error: expected a fault containing \"{want}\", got \"{f}\""
            )),
            None => failures.push(format!(
                "error: expected a fault containing \"{want}\", got none"
            )),
        }
    }
    if let Some(want) = e.turns
        && want != obs.turns
    {
        failures.push(format!("turns: expected {want}, got {}", obs.turns));
    }

    // The subject.
    if let Some(o) = world.objects.get(&ids.subject) {
        for (key, i, want) in lot.attr_indices(&e.attrs, "expect.attrs")? {
            let label = lot.attr_label(key, i);
            match o.attributes.get(usize::from(i)) {
                Some(&got) if got == want => {}
                Some(&got) => failures.push(format!("{label}: expected {want}, got {got}")),
                None => failures.push(format!(
                    "{label}: expected {want}, but the subject has {} attributes",
                    o.attributes.len()
                )),
            }
        }
        words(failures, "temps", &e.temps, &o.temps);
        words(failures, "data", &e.data, &o.data);
    } else if !(e.attrs.is_empty() && e.temps.is_empty() && e.data.is_empty()) {
        failures.push("the subject is no longer on the lot".to_owned());
    }
    words(failures, "globals", &e.globals, &world.globals);
    if let Some(want) = e.funds
        && world.budget.funds != want
    {
        failures.push(format!(
            "funds: expected {want}, got {}",
            world.budget.funds
        ));
    }

    // The Sim.
    if let Some(want) = &e.sim {
        let sim = ids
            .sim
            .and_then(|s| world.objects.get(&s))
            .ok_or_else(|| Error::new("expect.sim: there is no Sim on the lot"))?;
        let person = sim.person.as_ref().expect("the Sim is a person");
        if obs.motive_changes && !want.motives.is_empty() {
            failures.push(
                "sim.motives: the Sim has motive changes over time pending \
                 (person.motive_deltas), and no lot update ran after the code that set them \
                 (a synchronous call, or an interaction that ended before its first turn); the \
                 game's person tick applies them every tick, so its motives are not observable \
                 on this run"
                    .to_owned(),
            );
        }
        for (&m, &v) in &want.motives {
            let got = person.motives[usize::from(m)];
            if got.to_bits() != v.to_bits() {
                failures.push(format!(
                    "sim.motives.{}: expected {v}, got {got}",
                    motive_name(m)
                ));
            }
        }
        words(failures, "sim.person", &want.person, &person.data);
        words(failures, "sim.attrs", &want.attrs, &sim.attributes);
        words(failures, "sim.temps", &want.temps, &sim.temps);
        words(failures, "sim.data", &want.data, &sim.data);
    }

    if let Some(want) = e.stack_obj {
        let want_id = ids.resolve(want)?;
        match &obs.stack_obj {
            Ok(got) if *got == want_id => {}
            Ok(got) => failures.push(format!(
                "stack_obj: expected {want}, got {}",
                ids.name(*got)
            )),
            Err(why) => failures.push(format!("stack_obj: expected {want}, but {why}")),
        }
    }

    if let Some(want) = &e.sounds {
        let got: Vec<&str> = sounds
            .iter()
            .filter_map(|s| match s {
                SoundEvent::Play { name, .. } => Some(name.as_str()),
                SoundEvent::Stop { .. } => None,
            })
            .collect();
        if got != want.iter().map(String::as_str).collect::<Vec<_>>() {
            failures.push(format!("sounds: expected {want:?}, got {got:?}"));
        }
    }

    if let Some(want) = &e.dialogs {
        let fmt_kind = |k: u8| dialog_kind_name(k).map_or_else(|| k.to_string(), |n| n.to_owned());
        let matches = want.len() == dialog_kinds.len()
            && want
                .iter()
                .zip(dialog_kinds)
                .all(|(w, &g)| w.kind == 0xFF || w.kind == g);
        if !matches {
            let want_s: Vec<String> = want
                .iter()
                .map(|w| {
                    if w.kind == 0xFF {
                        "any".to_owned()
                    } else {
                        fmt_kind(w.kind)
                    }
                })
                .collect();
            let got_s: Vec<String> = dialog_kinds.iter().map(|&k| fmt_kind(k)).collect();
            failures.push(format!("dialogs: expected {want_s:?}, got {got_s:?}"));
        }
    }

    if let Some(want) = &e.queue {
        let queue: Vec<&SavedInteraction> = ids
            .sim
            .and_then(|s| world.objects.get(&s))
            .and_then(|o| o.person.as_ref())
            .map(|p| {
                p.queue
                    .iter()
                    .filter(|a| !queue_before.contains(&a.uid) && Some(a.uid) != picked)
                    .collect()
            })
            .unwrap_or_default();
        let describe = |a: &SavedInteraction| {
            let name = lot
                .menu_name(world, a.target, a.table_index)
                .map_or_else(|| format!("menu {}", a.table_index), |n| format!("\"{n}\""));
            format!("{name} on {} (priority {})", ids.name(a.target), a.priority)
        };
        let mut ok = want.len() == queue.len();
        if ok {
            for (w, a) in want.iter().zip(&queue) {
                if let Some(n) = &w.interaction
                    && lot.menu_name(world, a.target, a.table_index).as_deref() != Some(n.as_str())
                {
                    ok = false;
                }
                if let Some(m) = w.menu
                    && i64::from(a.table_index) != i64::from(m)
                {
                    ok = false;
                }
                if let Some(t) = w.target
                    && ids.resolve(t)? != a.target
                {
                    ok = false;
                }
                if let Some(p) = w.priority
                    && i32::from(p) != a.priority
                {
                    ok = false;
                }
            }
        }
        if !ok {
            let got: Vec<String> = queue.iter().map(|a| describe(a)).collect();
            let want_s: Vec<String> = want
                .iter()
                .map(|w| {
                    let mut parts = Vec::new();
                    if let Some(n) = &w.interaction {
                        parts.push(format!("\"{n}\""));
                    }
                    if let Some(m) = w.menu {
                        parts.push(format!("menu {m}"));
                    }
                    if let Some(t) = w.target {
                        parts.push(format!("on {t}"));
                    }
                    if let Some(p) = w.priority {
                        parts.push(format!("(priority {p})"));
                    }
                    if parts.is_empty() {
                        "any".to_owned()
                    } else {
                        parts.join(" ")
                    }
                })
                .collect();
            failures.push(format!(
                "queue: expected [{}], got [{}]",
                want_s.join(", "),
                got.join(", ")
            ));
        }
    }

    check_objects(lot, world, e, ids, failures)?;
    if let Some(want) = &e.room {
        check_room(world, want, failures);
    }
    Ok(())
}

/// `expect.objects`: each slug's objects on the lot, in ID order.
fn check_objects(
    lot: &Lot,
    world: &World,
    e: &Expect,
    ids: &Ids,
    failures: &mut Vec<String>,
) -> Result<()> {
    for (slug, want) in &e.objects {
        let what = format!("objects.{slug}");
        let guid = *lot.slugs.get(slug).ok_or_else(|| {
            Error::new(format!(
                "expect.{what}: no object '{slug}' is loaded (the subject, or add it to \
                 [lot].also)"
            ))
        })?;
        // A multi-tile object is made of tiles with GUIDs of their own: counting the slug's
        // GUID would count one tile, or none, of each instance.
        let group = lot
            .catalog
            .object(guid)
            .and_then(|def| lot.program.definition(def.resource, def.chunk))
            .map_or(0, |words| words[10]);
        if group != 0 {
            return Err(Error::new(format!(
                "expect.{what}: '{slug}' is a multi-tile object (group {group}); \
                 expect.objects counts one-tile objects only"
            )));
        }
        let names = &lot.attr_names[slug];
        let mut attrs = Vec::new();
        let mut seen: BTreeMap<u16, &AttrKey> = BTreeMap::new();
        for (key, &v) in &want.attrs {
            let i = match key {
                AttrKey::Index(i) => *i,
                AttrKey::Name(n) => *names.get(n).ok_or_else(|| {
                    Error::new(format!(
                        "expect.{what}.attrs: '{slug}' has no state '{n}'{}",
                        if names.is_empty() {
                            " (it has no named states; name attributes by index)".to_owned()
                        } else {
                            format!(
                                " (it has: {})",
                                names.keys().cloned().collect::<Vec<_>>().join(", ")
                            )
                        }
                    ))
                })?,
            };
            if let Some(prev) = seen.insert(i, key) {
                return Err(Error::new(format!(
                    "expect.{what}.attrs: '{prev}' and '{key}' both set attribute {i}; give it \
                     once"
                )));
            }
            attrs.push((key, i, v));
        }
        let found: Vec<(u16, &Object)> = world
            .objects
            .iter()
            .filter(|(_, o)| o.guid == guid)
            .map(|(&id, o)| (id, o))
            .collect();
        match want.count {
            Some(n) if usize::from(n) != found.len() => {
                failures.push(format!(
                    "{what}: expected {n}, got {}{}",
                    found.len(),
                    listed(&found, ids)
                ));
                continue;
            }
            None if found.is_empty() => {
                failures.push(format!("{what}: expected at least one, got none"));
                continue;
            }
            _ => {}
        }
        for (id, o) in &found {
            let who = format!("{what} ({})", ids.who(*id));
            for &(key, i, want) in &attrs {
                let label = match key {
                    AttrKey::Index(_) => format!("{who}.attrs.{i}"),
                    AttrKey::Name(n) => format!("{who}.attrs.{n} (attr[{i}])"),
                };
                match o.attributes.get(usize::from(i)) {
                    Some(&got) if got == want => {}
                    Some(&got) => failures.push(format!("{label}: expected {want}, got {got}")),
                    None => failures.push(format!(
                        "{label}: expected {want}, but it has {} attributes",
                        o.attributes.len()
                    )),
                }
            }
            words(failures, &format!("{who}.temps"), &want.temps, &o.temps);
            words(failures, &format!("{who}.data"), &want.data, &o.data);
        }
    }
    Ok(())
}

/// The objects found, for a count message: ` (objects 3, 4)`.
fn listed(found: &[(u16, &Object)], ids: &Ids) -> String {
    if found.is_empty() {
        return String::new();
    }
    let names: Vec<String> = found.iter().map(|(id, _)| ids.who(*id)).collect();
    format!(" ({})", names.join(", "))
}

/// `expect.room`: room 1 as the last room update counted it.
fn check_room(world: &World, want: &RoomExpect, failures: &mut Vec<String>) {
    let Some(room) = world.rooms.rooms.get(&1) else {
        failures.push("room: the lot has no room 1".to_owned());
        return;
    };
    for (key, want, got) in [
        ("score", want.score, room.score.to_f32()),
        ("light", want.light, room.light.to_f32()),
    ] {
        if let Some(want) = want
            && want.to_bits() != got.to_bits()
        {
            failures.push(format!("room.{key}: expected {want}, got {got}"));
        }
    }
    for (key, want, got) in [
        ("lamp_light", want.lamp_light, room.lamp_light),
        ("light_sources", want.light_sources, room.lights),
        ("impact", want.impact, room.impact),
        ("objects", want.objects, room.objects),
    ] {
        if let Some(want) = want
            && want != got
        {
            failures.push(format!("room.{key}: expected {want}, got {got}"));
        }
    }
}
