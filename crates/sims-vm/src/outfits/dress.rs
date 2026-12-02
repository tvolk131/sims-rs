//! Binding a person's slots and dressing them.

use super::*;

/// Binds `(suit, texture)` onto `slot` following `0x583559`:
/// - empty `suit` returns immediately without modifying `slot` (`0x583569`);
/// - non-empty `suit` (including literal `"none"`) is passed byte-for-byte to
///   `0x5a044d` (`resolve_suit`, `0x58356f`);
/// - `Found(has_head)` replaces `slot`;
/// - `Missing` returns before `0x58359c` detaches the previous attachment;
/// - `Unknown` (decode error prevented knowing whether `suit` exists/binds
///   `"HEAD"`) preserves the slot's uncertainty (`has_head: None`).
fn bind_slot(
    people: &People,
    world: &mut World,
    slot: &mut Option<BoundSlot>,
    next_order: &mut u64,
    suit: &str,
    texture: &str,
) {
    if suit.is_empty() {
        return;
    }
    let alloc_order = |next_order: &mut u64| {
        let seq = (*next_order).max(1);
        *next_order = seq.saturating_add(1);
        seq
    };
    match resolve_suit(people, world, suit) {
        ResolvedSuit::Found(has_head, catalog) => {
            *slot = Some(BoundSlot {
                suit: suit.to_owned(),
                texture: texture.to_owned(),
                has_head: Some(has_head),
                order: alloc_order(next_order),
                catalog,
            });
        }
        ResolvedSuit::Missing => {
            // 0x583576: lookup miss returns without detaching the previous slot.
        }
        ResolvedSuit::Unknown => {
            *slot = Some(BoundSlot {
                suit: suit.to_owned(),
                texture: texture.to_owned(),
                has_head: None,
                order: alloc_order(next_order),
                catalog: None,
            });
        }
    }
}

/// Whether `existing` differs from `(suit, texture)` per `0x58a12f`:
/// returns `true` when `existing` is empty or either `suit` or `texture`
/// differs (byte-exact per `0x59384d`).
fn slot_differs(existing: &Option<BoundSlot>, suit: &str, texture: &str) -> bool {
    match existing {
        None => true,
        Some(bound) => bound.suit != suit || bound.texture != texture,
    }
}

/// Executes `cTSPerson::Dress(force)` (`0x58a178`) on `person_id` in `world`.
///
/// Called from:
/// - `person_factory::construction_reset` (`0x588930`, `force = false`)
/// - `people::read_appearance_if_stale` (`0x5888d3` → `0x588930`, `force = false`)
/// - `frame::draw_person` (`0x590cb8`, `force = false`)
/// - portrait rendering in `ui_effect` / `dialog` (`0x4e7801`, `force = true`)
pub(crate) fn dress_person(
    catalog: &Catalog,
    program: &Program,
    world: &mut World,
    person_id: u16,
    force: bool,
) -> Result<(), Trap> {
    let Some(object) = world.objects.get(&person_id) else {
        return Ok(());
    };
    let guid = object.guid;
    let Some(person) = object.person.as_ref() else {
        return Ok(());
    };
    let word = |idx: usize| person.data.get(idx).copied().unwrap_or(0);
    let raw_suit = word(BODY_SUIT);
    let variant = word(VARIANT);
    let hand_left_word = word(HAND_LEFT);
    let hand_right_word = word(HAND_RIGHT);
    let job_type = word(JOB_TYPE);
    let job_level = word(JOB_LEVEL);
    let age_word = word(AGE);
    let gender_word = word(GENDER);

    let def_flags = crate::interpreter::object_definition(catalog, world, guid)
        .and_then(|def| program.definition(def.resource, def.chunk))
        .map(|w| w[102])
        .unwrap_or(0);

    let template = world.characters.definition(guid);
    let profile = program.people.profiles.get(&template);
    let made_strings = world.characters.made.get(&guid).map(|m| m.strings.clone());
    let made_outfit = world.made_outfits.get(&guid).cloned();

    let raw_row = |idx: usize| -> Option<String> {
        if let Some(s) = made_strings.as_ref().and_then(|m| m.get(&idx)) {
            return Some(s.clone());
        }
        if let Some(s) = made_outfit.as_ref().and_then(|rows| rows.get(&idx)) {
            return Some(s.clone());
        }
        match idx {
            1 => profile.and_then(|p| p.body.clone()),
            2 => profile.and_then(|p| p.head.clone()),
            12 => profile.and_then(|p| p.gender.clone()),
            13 => profile.and_then(|p| p.age.clone()),
            14 => profile.and_then(|p| p.skin.clone()),
            n => profile.and_then(|p| p.suit_rows.get(&n).cloned()),
        }
    };
    let row_desc = |idx: usize| -> (String, String) {
        raw_row(idx)
            .map(|r| parse_row_descriptor(&r, false))
            .unwrap_or_default()
    };

    // 0x58a1e4: definitions with flag `0x08` bypass the normal dressing path.
    if (def_flags & 8) != 0 {
        // 0x58a1f8: `raw_suit <= 0` jumps directly to `0x58d78a`, leaving all
        // attachment slots, `data[8]`, `.ndx` registries, and portraits alone.
        if raw_suit <= 0 {
            return Ok(());
        }
        // 0x58a224..0x58a2c2: `raw_suit > 0` skips rebinding whenever
        // `last_dressed[0] == raw_suit` (even when `force == true`!), and
        // otherwise updates `last_dressed[0]` and binds `STR# 200` row
        // `raw_suit` onto the primary body slot (`0x583559`) without touching
        // the head slot or calling `0x4eb0cc`.
        let mut outfit = world.person_outfits.remove(&person_id).unwrap_or_default();
        outfit.initialized = true;
        if outfit.last_dressed[0] == i32::from(raw_suit) {
            world.person_outfits.set(person_id, outfit);
            return Ok(());
        }
        outfit.last_dressed[0] = i32::from(raw_suit);
        let (suit, tex) = row_desc(raw_suit as usize);
        bind_slot(
            &program.people,
            world,
            &mut outfit.body,
            &mut outfit.next_attachment_order,
            &suit,
            &tex,
        );
        world.person_outfits.set(person_id, outfit);
        return Ok(());
    }

    // 0x58a2c7..0x58a2e5: pets reset live `person.data[8] = 0`.
    let suit = if (gender_word & 6) != 0 && raw_suit != 0 {
        if let Some(slot) = world
            .objects
            .get_mut(&person_id)
            .and_then(|o| o.person.as_mut())
            .and_then(|p| p.data.get_mut(BODY_SUIT))
        {
            *slot = 0;
        }
        world.forget_unknown_word(person_id, BODY_SUIT);
        0
    } else {
        raw_suit
    };

    let dress_key = [
        i32::from(suit),
        i32::from(variant),
        i32::from(hand_left_word),
        i32::from(hand_right_word),
    ];

    // A dressed person whose words have not changed exits below untouched;
    // finding that out without taking the outfit leaves an outfit a
    // rollback snapshot shares where it is rather than copying it.
    if !force
        && world
            .person_outfits
            .get(&person_id)
            .is_some_and(|o| o.initialized && o.last_dressed == dress_key)
    {
        return Ok(());
    }
    let mut outfit = world.person_outfits.remove(&person_id).unwrap_or_default();
    outfit.initialized = true;

    // 0x58a2ed..0x58a333: when `force == false` and `[ebx + 0x1b0..0x1bc]`
    // match `(data[8], data[21], data[22], data[23])`, exit immediately.
    if !force && outfit.last_dressed == dress_key {
        world.person_outfits.set(person_id, outfit);
        return Ok(());
    }
    outfit.last_dressed = dress_key;

    // 0x40ccac: gender code from `STR# 200` row 12.
    let gender_code = profile_gender_code(raw_row(12).as_deref());
    let (body_row_suit, body_row_tex) = row_desc(1);
    let (_, head_row_tex) = row_desc(2);
    let body_type = cp1252_body_type(&body_row_suit);
    let skin_3: String = raw_row(14)
        .unwrap_or_else(|| "???".to_owned())
        .chars()
        .take(3)
        .collect();
    let is_formal_child = atoi_age(raw_row(13).as_deref().unwrap_or("")) <= 17;
    let is_word_child = age_word != 0 && age_word < 18;

    // Default head (row 2) and hand extras (words 22 & 23, `0x58a453..0x58a675`).
    let (mut head_suit, mut head_tex) = row_desc(2);
    let (mut extra_left_suit, mut extra_left_tex) = match hand_left_word {
        1 => row_desc(19),
        2 => row_desc(21),
        3 => ("nohandl".to_owned(), "nohand".to_owned()),
        4 => row_desc(25),
        _ => row_desc(17),
    };
    let (mut extra_right_suit, mut extra_right_tex) = match hand_right_word {
        1 => row_desc(20),
        2 => row_desc(22),
        3 => ("nohandr".to_owned(), "nohand".to_owned()),
        4 => row_desc(26),
        _ => row_desc(18),
    };
    let mut body_suit = String::new();
    let mut body_tex = String::new();
    let mut body_alt_suit = String::new();

    match suit {
        0 | ..=-1 | 61.. => {
            (body_suit, body_tex) = row_desc(1);
        }
        1 => {
            (body_suit, body_tex) = row_desc(15);
        }
        2 => {
            // 0x58a6d6: checks raw row 31 presence BEFORE parsing.
            if raw_row(31).is_some_and(|r| !r.is_empty()) {
                (body_suit, body_tex) = row_desc(31);
            } else {
                (body_suit, body_tex) = row_desc(16);
            }
        }
        3 => {
            // 0x45ee5f: career workwear cached by `(job_type, job_level)` on
            // `cXPerson` (`[esi + 0xb2c..0xbc8]`), choosing the CARR string
            // using live `person.data[65] & 1`.
            if let Some(cached) = outfit
                .workwear_cache
                .as_ref()
                .filter(|c| c.job_type == job_type && c.job_level == job_level)
            {
                body_suit = cached.body_suit.clone();
                body_tex = cached.body_tex.clone();
                body_alt_suit = cached.body_alt_suit.clone();
            } else {
                let level_idx = if is_word_child { 0 } else { job_level };
                if let Some(careers) = program.careers.as_ref()
                    && let Some(career) = careers.iter().find(|c| c.id == i32::from(job_type))
                    && let Ok(lvl) = usize::try_from(level_idx)
                    && let Some(level) = career.levels.get(lvl)
                {
                    let live_female = (gender_word & 1) != 0;
                    // 0x45ef51, 0x45ef63, 0x45ef75: CARR workwear templates and
                    // secondary suit are copied into 64-byte (`63`-byte) buffers
                    // initialized at `0x4593c8`–`0x45940e`.
                    let tmpl_raw = if live_female && !level.strings[2].is_empty() {
                        &level.strings[2]
                    } else {
                        &level.strings[1]
                    };
                    let tmpl = truncate_cp1252(tmpl_raw, 63);
                    let tex_tmpl = truncate_cp1252(&level.strings[3], 63);
                    init_clothing_rows(program, world, guid, profile);
                    body_suit = match_registered_suit(
                        program,
                        world,
                        tmpl,
                        gender_code,
                        &body_type,
                        &skin_3,
                    );
                    body_tex = match_registered_texture(
                        program,
                        tex_tmpl,
                        gender_code,
                        &body_type,
                        &skin_3,
                        &body_row_tex,
                        "BODY=",
                        63,
                    );
                    body_alt_suit = truncate_cp1252(&level.strings[4], 63).to_owned();
                }
                outfit.workwear_cache = Some(WorkwearCache {
                    job_type,
                    job_level,
                    body_suit: body_suit.clone(),
                    body_tex: body_tex.clone(),
                    body_alt_suit: body_alt_suit.clone(),
                });
            }
        }
        4 => {
            // 0x58a6ff..0x58a7b0: formalwear checks `atoi(STR# 200 row 13) <= 17`,
            // then checks raw row 30 presence BEFORE parsing (`0x58a733`).
            if is_formal_child {
                (body_suit, body_tex) = row_desc(27);
            } else if raw_row(30).is_some_and(|r| !r.is_empty()) {
                (body_suit, body_tex) = row_desc(30);
            } else {
                (body_suit, body_tex) = row_desc(27);
                (extra_left_suit, extra_left_tex) = row_desc(28);
                (extra_right_suit, extra_right_tex) = row_desc(29);
            }
        }
        5 => {
            // 0x58a7f0: checks raw row 32 presence BEFORE parsing; otherwise
            // matched pajamas (`0x45f034`).
            if raw_row(32).is_some_and(|r| !r.is_empty()) {
                (body_suit, body_tex) = row_desc(32);
            } else {
                let tmpl = if is_word_child {
                    "pjs$gchd"
                } else {
                    "pajama$g$b"
                };
                init_clothing_rows(program, world, guid, profile);
                body_suit =
                    match_registered_suit(program, world, tmpl, gender_code, &body_type, &skin_3);
                body_tex = match_registered_texture(
                    program,
                    "pajama$g$c",
                    gender_code,
                    &body_type,
                    &skin_3,
                    &body_row_tex,
                    "BODY=",
                    63,
                );
            }
        }
        6 | 7 => {
            // 0x45f15a: skeleton (suit 6) and electric-shock skeleton (suit 7).
            let shock = suit == 7;
            if is_word_child {
                body_suit = "skeletonchd_01".to_owned();
                head_suit = "c_kidskull".to_owned();
            } else {
                body_suit = "skeleton_01".to_owned();
                head_suit = "c_skeleton".to_owned();
            }
            if shock {
                body_tex = "BODY=skeleneg_01".to_owned();
                head_tex = "HEAD-HEAD=c_skeleneg".to_owned();
                extra_left_tex = "HAND=_GUAO_sneg".to_owned();
                extra_right_tex = "HAND=_GUAO_sneg".to_owned();
            } else {
                body_tex = "BODY=skeleton_01".to_owned();
                head_tex = "HEAD-HEAD=c_skeleton".to_owned();
                extra_left_tex = "HAND=_GUAO_skel".to_owned();
                extra_right_tex = "HAND=_GUAO_skel".to_owned();
            }
        }
        8..=16 => {
            // 0x45f452: themed party costumes (`ct-{prefix}-$gC-{v:02}` /
            // `ct-{prefix}-$gAFit-{v:02}` with `v = data[21] + 1`; texture
            // inserts `$c` before `-{v:02}`).
            const PREFIXES: [&str; 9] = [
                "toga", "cow", "luau", "rave", "cost", "nice", "swim", "pj", "disco",
            ];
            let prefix = PREFIXES[(suit - 8) as usize];
            let v = i32::from(variant) + 1;
            let (suit_tmpl, tex_tmpl) = if is_word_child {
                (
                    format!("ct-{prefix}-$gC-{v:02}"),
                    format!("ct-{prefix}-$gC$c-{v:02}"),
                )
            } else {
                (
                    format!("ct-{prefix}-$gAFit-{v:02}"),
                    format!("ct-{prefix}-$gAFit$c-{v:02}"),
                )
            };
            init_clothing_rows(program, world, guid, profile);
            body_suit =
                match_registered_suit(program, world, &suit_tmpl, gender_code, &body_type, &skin_3);
            body_tex = match_registered_texture(
                program,
                &tex_tmpl,
                gender_code,
                &body_type,
                &skin_3,
                &body_row_tex,
                "BODY=",
                63,
            );
        }
        17 => {
            (body_suit, body_tex) = row_desc(33);
        }
        18 => {
            (body_suit, body_tex) = row_desc(34);
        }
        19..=60 => {
            let mut skip_hand_templates = false;
            if matches!(suit, 55 | 56) {
                // 0x58c3cf, 0x58c3dc: mummy suits clear live words 22 and 23.
                if let Some(person) = world
                    .objects
                    .get_mut(&person_id)
                    .and_then(|o| o.person.as_mut())
                {
                    if let Some(w) = person.data.get_mut(HAND_LEFT) {
                        *w = 0;
                    }
                    if let Some(w) = person.data.get_mut(HAND_RIGHT) {
                        *w = 0;
                    }
                }
                world.forget_unknown_word(person_id, HAND_LEFT);
                world.forget_unknown_word(person_id, HAND_RIGHT);
                // 0x58c5d9, 0x58c5f0: variant 3 binds `nohandl` and `nohandr`
                // BEFORE `0x409315` / `0x40e5ce` / `0x40e9b2` at `0x58c76f`.
                if variant == 3 {
                    extra_left_suit = "nohandl".to_owned();
                    extra_left_tex = "nohand".to_owned();
                    extra_right_suit = "nohandr".to_owned();
                    extra_right_tex = "nohand".to_owned();
                    if slot_differs(&outfit.extra_left, &extra_left_suit, &extra_left_tex) {
                        bind_slot(
                            &program.people,
                            world,
                            &mut outfit.extra_left,
                            &mut outfit.next_attachment_order,
                            &extra_left_suit,
                            &extra_left_tex,
                        );
                    }
                    if slot_differs(&outfit.extra_right, &extra_right_suit, &extra_right_tex) {
                        bind_slot(
                            &program.people,
                            world,
                            &mut outfit.extra_right,
                            &mut outfit.next_attachment_order,
                            &extra_right_suit,
                            &extra_right_tex,
                        );
                    }
                    skip_hand_templates = true;
                }
            }
            if let Some(spec) = costume_spec(suit, variant) {
                init_clothing_rows(program, world, guid, profile);
                if let Some(b) = spec.body {
                    body_suit =
                        match_registered_suit(program, world, b, gender_code, &body_type, &skin_3);
                }
                if let Some(bt) = spec.body_tex {
                    body_tex = match_registered_texture(
                        program,
                        bt,
                        gender_code,
                        &body_type,
                        &skin_3,
                        &body_row_tex,
                        "BODY=",
                        63,
                    );
                }
                if let Some(h) = spec.head {
                    head_suit =
                        match_registered_suit(program, world, h, gender_code, &body_type, &skin_3);
                }
                if let Some(ht) = spec.head_tex {
                    // 0x58c7c9 passes the 256-byte (`255`-byte) destination
                    // initialized at `0x58a3d5`–`0x58a3eb`.
                    head_tex = match_registered_texture(
                        program,
                        ht,
                        gender_code,
                        &body_type,
                        &skin_3,
                        &head_row_tex,
                        "HEAD-HEAD=",
                        255,
                    );
                }
                if !skip_hand_templates {
                    if let Some(hl) = spec.hand_left {
                        extra_left_tex = expand_hand_template(hl, hand_left_word, gender_code);
                    }
                    if let Some(hr) = spec.hand_right {
                        extra_right_tex = expand_hand_template(hr, hand_right_word, gender_code);
                    }
                }
            }
        }
    }

    // 0x58d494..0x58d4bc: when `body_suit` is empty and `suit != 0`, fall back
    // to everyday body row 1.
    if body_suit.is_empty() && suit != 0 {
        (body_suit, body_tex) = row_desc(1);
    }

    // 0x58d4c1..0x58d51d: inspect the EXISTING head slot (`[ebx + 0x258]`)
    // BEFORE rebinding:
    // - empty head slot -> `0x58d4e1 -> 0x4eb0cc -> 0x4e897e` clears cached
    //   portraits AND clears dirty flags, and schedules head rebind;
    // - bound head slot whose `(suit, texture)` differs (`0x58a12f`) ->
    //   `0x58d518 -> 0x4eb0eb -> 0x4e895e` clears cached portraits AND marks
    //   dirty, and schedules head rebind;
    // - unchanged bound head slot -> skips `0x58d606` and leaves portrait state alone.
    let rebind_head = if outfit.head.is_none() {
        world.portraits.remove(&guid);
        world.dirty_portraits.remove(&guid);
        true
    } else if slot_differs(&outfit.head, &head_suit, &head_tex) {
        world.portraits.remove(&guid);
        world.dirty_portraits.insert(guid);
        true
    } else {
        false
    };

    // 0x58d51e..0x58d5a3: check whether body (`[esi][0]`) and body_alt
    // (`[esi][1]`) need rebinding.
    let rebind_body = slot_differs(&outfit.body, &body_suit, &body_tex);
    let rebind_body_alt = if outfit.body_alt.is_some() {
        slot_differs(&outfit.body_alt, &body_alt_suit, "")
    } else {
        !body_alt_suit.is_empty()
    };

    // 0x58d5b4..0x58d70f: bind head, body, and body_alt in exact native order.
    if rebind_head {
        bind_slot(
            &program.people,
            world,
            &mut outfit.head,
            &mut outfit.next_attachment_order,
            &head_suit,
            &head_tex,
        );
    }
    if rebind_body {
        bind_slot(
            &program.people,
            world,
            &mut outfit.body,
            &mut outfit.next_attachment_order,
            &body_suit,
            &body_tex,
        );
    }
    if rebind_body_alt {
        bind_slot(
            &program.people,
            world,
            &mut outfit.body_alt,
            &mut outfit.next_attachment_order,
            &body_alt_suit,
            "",
        );
    }

    // 0x58d712..0x58d75e: bind extra_left (`0x58d742`) and extra_right
    // (`0x58d759`) via `0x58a070` (which checks `0x58a12f`) whenever BOTH have
    // non-empty suit names.
    if !extra_left_suit.is_empty() && !extra_right_suit.is_empty() {
        if slot_differs(&outfit.extra_left, &extra_left_suit, &extra_left_tex) {
            bind_slot(
                &program.people,
                world,
                &mut outfit.extra_left,
                &mut outfit.next_attachment_order,
                &extra_left_suit,
                &extra_left_tex,
            );
        }
        if slot_differs(&outfit.extra_right, &extra_right_suit, &extra_right_tex) {
            bind_slot(
                &program.people,
                world,
                &mut outfit.extra_right,
                &mut outfit.next_attachment_order,
                &extra_right_suit,
                &extra_right_tex,
            );
        }
    }

    world.person_outfits.set(person_id, outfit);
    Ok(())
}
