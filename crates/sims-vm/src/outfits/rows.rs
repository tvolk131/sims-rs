//! A character's clothing rows: reading them, building the default ones, and how the body check resolved row 1.

use super::*;

pub(crate) fn read_character_row(
    world: &World,
    guid: u32,
    profile: Option<&sims_content::Profile>,
    idx: usize,
) -> Option<String> {
    if let Some(s) = world
        .characters
        .made
        .get(&guid)
        .and_then(|m| m.strings.get(&idx))
    {
        return Some(s.clone());
    }
    if let Some(s) = world.made_outfits.get(&guid).and_then(|m| m.get(&idx)) {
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
}

/// Runs `0x40b7ed` (adult formal 30, swim 31, pajama 32).
pub(super) fn build_adult_fsl(
    gender_ch: &str,
    adult_body_type: &str,
    skin_norm: &str,
    scan: &[String],
    textures: &[String],
) -> (String, String, String) {
    let make_pats = |kind: &str| {
        let mut sp = Pattern::default();
        sp.push_literal(kind);
        sp.push_literal("100");
        sp.push_literal(gender_ch);
        sp.push_literal("a");
        sp.push_literal(adult_body_type);
        let mut tp = sp.clone();
        tp.push_literal(skin_norm);
        (sp, tp)
    };
    let (f_s, f_t) = make_pats("f");
    let (s_s, s_t) = make_pats("s");
    let (l_s, l_t) = make_pats("l");
    (
        match_body_pair(&f_s, &f_t, scan, textures),
        match_body_pair(&s_s, &s_t, scan, textures),
        match_body_pair(&l_s, &l_t, scan, textures),
    )
}

/// Runs `0x40c376` (child swim 31, pajama 32; row 30 becomes `"ADDED"`).
pub(super) fn build_child_sl(
    gender_ch: &str,
    raw_body_type: &str,
    skin_norm: &str,
    scan: &[String],
    textures: &[String],
) -> (String, String) {
    let make_pats = |kind: &str| {
        let mut sp = Pattern::default();
        sp.push_literal(kind);
        sp.push_literal("100");
        sp.push_literal(gender_ch);
        sp.push_literal("c");
        sp.push_literal(raw_body_type);
        let mut tp = sp.clone();
        tp.push_literal(skin_norm);
        (sp, tp)
    };
    let (s_s, s_t) = make_pats("s");
    let (l_s, l_t) = make_pats("l");
    (
        match_body_pair(&s_s, &s_t, scan, textures),
        match_body_pair(&l_s, &l_t, scan, textures),
    )
}

/// Runs `0x40bfeb` (adult high-fashion row 34).
pub(super) fn build_adult_hf(
    gender_ch: &str,
    adult_body_type: &str,
    skin_norm: &str,
    scan: &[String],
    textures: &[String],
) -> String {
    let mut sp = Pattern::default();
    sp.push_literal("h");
    sp.push_literal("5");
    sp.push_skip(2);
    sp.push_literal(gender_ch);
    sp.push_literal("a");
    sp.push_literal(adult_body_type);
    let mut tp = sp.clone();
    tp.push_literal(skin_norm);
    match_body_pair(&sp, &tp, scan, textures)
}

/// Runs `0x40c855` (winter row 33 for adult or child).
pub(super) fn build_winter(
    gender_ch: &str,
    is_child: bool,
    adult_body_type: &str,
    skin_norm: &str,
    scan: &[String],
    textures: &[String],
) -> String {
    let mut sp = Pattern::default();
    sp.push_literal("w");
    sp.push_literal("100");
    sp.push_literal(gender_ch);
    if is_child {
        sp.push_literal("cchd");
    } else {
        sp.push_literal("a");
        sp.push_literal(adult_body_type);
    }
    let mut tp = sp.clone();
    tp.push_literal(skin_norm);
    match_body_pair(&sp, &tp, scan, textures)
}

/// Runs `0x409315` (deterministic clothing-row initialization: `0x40b7ed`,
/// `0x40bfeb`, `0x40c376`, `0x40c855`) before generated-outfit matching and
/// before `Make New Character` edits (`0x44afc0`, `0x44b26e`, `0x44b27b`),
/// populating missing formal (30), swim (31), pajama (32), winter (33), and
/// high-fashion (34) rows into `World::made_outfits` for human profiles with a
/// non-empty body row 1.
pub(crate) fn init_clothing_rows(
    program: &Program,
    world: &mut World,
    guid: u32,
    profile: Option<&sims_content::Profile>,
) {
    let row_empty = |world: &World, idx: usize| -> bool {
        read_character_row(world, guid, profile, idx).is_none_or(|s| s.is_empty())
    };
    let Some(body_row) = read_character_row(world, guid, profile, 1).filter(|s| !s.is_empty())
    else {
        return;
    };
    let gender_code = profile_gender_code(read_character_row(world, guid, profile, 12).as_deref());
    if !(0..=1).contains(&gender_code) {
        return;
    }
    let gender_ch = if gender_code == 1 { "f" } else { "m" };
    // 0x40937b -> 0x40cbdd copies at most 15 Windows-1252 bytes before `atoi`.
    let age_str = read_character_row(world, guid, profile, 13).unwrap_or_default();
    let is_child = atoi_age(truncate_cp1252(&age_str, 15)) <= 17;
    let (body_suit, _) = parse_row_descriptor(&body_row, false);
    let raw_body_type = cp1252_body_type(&body_suit);
    let adult_body_type = if matches!(raw_body_type.as_str(), "skn" | "fit" | "fat") {
        raw_body_type.as_str()
    } else {
        "fit"
    };
    let skin_raw = read_character_row(world, guid, profile, 14).unwrap_or_else(|| "???".to_owned());
    let skin_3: String = skin_raw.chars().take(3).collect();
    let skin_norm = if skin_3.eq_ignore_ascii_case("lgt")
        || skin_3.eq_ignore_ascii_case("med")
        || skin_3.eq_ignore_ascii_case("drk")
    {
        skin_3.as_str()
    } else {
        "lgt"
    };
    let textures = texture_list(program);

    if !is_child {
        // 0x40938b -> 0x40b7ed: adult formal (30), swim (31), pajama (32).
        if row_empty(world, 30) {
            let scan = suit_scan_order(program, world);
            let (formal, swim, pajama) =
                build_adult_fsl(gender_ch, adult_body_type, skin_norm, &scan, &textures);
            let entry = world.made_outfits.entry(guid).or_default();
            entry.insert(30, formal);
            entry.insert(31, swim);
            entry.insert(32, pajama);
        }
        // 0x4093be -> 0x40bfeb: adult high fashion (34).
        if row_empty(world, 34) {
            let scan = suit_scan_order(program, world);
            let hf = build_adult_hf(gender_ch, adult_body_type, skin_norm, &scan, &textures);
            world.made_outfits.entry(guid).or_default().insert(34, hf);
        }
    } else {
        // 0x4093d8 -> 0x40c376: child "ADDED" on row 30, swim (31), pajama (32).
        if row_empty(world, 30) {
            let scan = suit_scan_order(program, world);
            let (swim, pajama) =
                build_child_sl(gender_ch, &raw_body_type, skin_norm, &scan, &textures);
            let entry = world.made_outfits.entry(guid).or_default();
            entry.insert(30, "ADDED".to_owned());
            entry.insert(31, swim);
            entry.insert(32, pajama);
        }
        // 0x40941b: child "ADDED" on row 34.
        if row_empty(world, 34) {
            world
                .made_outfits
                .entry(guid)
                .or_default()
                .insert(34, "ADDED".to_owned());
        }
    }
    // 0x409452 -> 0x40c855: winter (33) for both adult and child.
    if row_empty(world, 33) {
        let scan = suit_scan_order(program, world);
        let winter = build_winter(
            gender_ch,
            is_child,
            adult_body_type,
            skin_norm,
            &scan,
            &textures,
        );
        world
            .made_outfits
            .entry(guid)
            .or_default()
            .insert(33, winter);
    }
}

/// How `0x40a588`'s body check (`0x40a5a1`, `0x40a6a6`, `0x40ab7f..0x40acbc`)
/// resolved row 1 before clothing validation (`0x40acbc`) and `0x40af5b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BodyCommitState {
    /// `body_idx != -1`: run the `0x40a6a6..0x40ab7b` body-type comparisons
    /// against the matched body row.
    Matched,
    /// `body_idx == -1` and both body and head lists were non-empty:
    /// `0x40abf9..0x40ac50` replaced row 1 with index 0 and invalidated all
    /// relevant clothing indices (`f/s/l/w/h` for adults, `s/l/w` for children).
    ReplacedWithFallback,
    /// `body_idx == -1` and an empty body or head list sent execution to
    /// `0x40ac57` (clearing rows `1, 2, 15..=18`): `0x40a6b4` skipped body-type
    /// comparisons and did not invalidate inherited clothing indices.
    ClearedEmptyList,
}
