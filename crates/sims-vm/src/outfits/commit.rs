//! Committing a character's clothing.

use super::*;

/// Runs `0x40a588` (post-edit clothing commit for rows 30..=34) followed by
/// `0x40af5b` (rebuilding naked row 15, swim row 16, formal row 27, and hand
/// rows 17..=22, 28..=29) at the end of `Make New Character` human creation
/// (`0x44b185`) and negative-age copying (`0x44b308`).
pub(crate) fn commit_character_clothing(
    program: &Program,
    world: &mut World,
    guid: u32,
    profile: Option<&sims_content::Profile>,
    body_state: BodyCommitState,
    pre_clear_body_row: Option<&str>,
) {
    let gender_code = profile_gender_code(read_character_row(world, guid, profile, 12).as_deref());
    if !(0..=1).contains(&gender_code) {
        return;
    }
    let gender_ch = if gender_code == 1 { "f" } else { "m" };
    let gender_byte = gender_ch.as_bytes()[0];
    let age_str = read_character_row(world, guid, profile, 13).unwrap_or_default();
    let is_child = atoi_age(truncate_cp1252(&age_str, 15)) <= 17;
    let age_byte = if is_child { b'c' } else { b'a' };
    let body_row = read_character_row(world, guid, profile, 1).unwrap_or_default();
    let (body_suit, body_tex) = parse_row_descriptor(&body_row, false);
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
    let skin_bytes = encode_cp1252(&skin_3.to_ascii_lowercase());
    let scan = suit_scan_order(program, world);
    let textures = texture_list(program);

    // Build exact `0x408bf5` wardrobe list for clothing kind (`f`/`s`/`l`/`w`/`h`).
    // `0x472e7e–0x472eb7` store separate 63-byte suit and `BODY=<tex>` fields
    // joined at `0x472f41` as `"{suit_63},{desc_63}"` (up to 127 bytes).
    let build_list = |kind: u8| -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for suit in &scan {
            let sb = encode_cp1252(suit);
            if sb.len() < 9
                || !sb[0].eq_ignore_ascii_case(&kind)
                || !(sb[4].eq_ignore_ascii_case(&gender_byte) || sb[4].eq_ignore_ascii_case(&b'u'))
                || !sb[5].eq_ignore_ascii_case(&age_byte)
            {
                continue;
            }
            let suit_63 = truncate_cp1252(suit, 63).to_owned();
            let mut prefix = sb[..9].to_ascii_lowercase();
            prefix.extend_from_slice(&skin_bytes);
            for tex in &textures {
                let tb = encode_cp1252(tex);
                if tb.len() >= prefix.len() && tb[..prefix.len()].eq_ignore_ascii_case(&prefix) {
                    let desc_full = format!("BODY={tex}");
                    let desc_63 = truncate_cp1252(&desc_full, 63).to_owned();
                    let row = format!("{suit_63},{desc_63}");
                    out.push((suit_63.clone(), desc_63, row));
                }
            }
        }
        out
    };
    // `0x472ec4 -> 0x5874ca -> 0x472f92`: cap raw row at 255 CP1252 bytes,
    // strip `;...`, split on `,`, and compare 63-byte suit and texture
    // descriptor fields case-insensitively.
    let find_in_list = |list: &[(String, String, String)], raw: Option<&str>| -> Option<usize> {
        let raw = raw?;
        if raw.is_empty() {
            return None;
        }
        let row_255 = truncate_cp1252(raw, 255);
        let before_semi = row_255.split(';').next().unwrap_or(row_255);
        let (want_suit, want_tex) = before_semi.split_once(',')?;
        let want_suit_63 = truncate_cp1252(want_suit, 63);
        let want_tex_63 = truncate_cp1252(want_tex, 63);
        list.iter().position(|(s, t, _)| {
            s.eq_ignore_ascii_case(want_suit_63) && t.eq_ignore_ascii_case(want_tex_63)
        })
    };

    // Snapshot inherited clothing rows before writing `"ADDED"` / fallbacks.
    let row_30 = read_character_row(world, guid, profile, 30);
    let row_31 = read_character_row(world, guid, profile, 31);
    let row_32 = read_character_row(world, guid, profile, 32);
    let row_33 = read_character_row(world, guid, profile, 33);
    let row_34 = read_character_row(world, guid, profile, 34);

    let formal_list = build_list(b'f');
    let swim_list = build_list(b's');
    let pajama_list = build_list(b'l');
    let winter_list = build_list(b'w');
    let hf_list = if !is_child {
        build_list(b'h')
    } else {
        Vec::new()
    };

    let (mut f_idx, mut s_idx, mut l_idx, mut w_idx, mut h_idx) = if !is_child {
        (
            find_in_list(&formal_list, row_30.as_deref()),
            find_in_list(&swim_list, row_31.as_deref()),
            find_in_list(&pajama_list, row_32.as_deref()),
            find_in_list(&winter_list, row_33.as_deref()),
            find_in_list(&hf_list, row_34.as_deref()),
        )
    } else {
        // 0x40a667..0x40a6a3: child commits write "ADDED" to rows 30 and 34
        // and leave f_idx = 0, h_idx = 0.
        let entry = world.made_outfits.entry(guid).or_default();
        entry.insert(30, "ADDED".to_owned());
        entry.insert(34, "ADDED".to_owned());
        (
            Some(0),
            find_in_list(&swim_list, row_31.as_deref()),
            find_in_list(&pajama_list, row_32.as_deref()),
            find_in_list(&winter_list, row_33.as_deref()),
            Some(0),
        )
    };

    // 0x40a6a6..0x40ab7b: when `body_idx != -1`, compare each matched clothing
    // row's raw body type (offset 6, up to 3 bytes) against row 1's raw body
    // type using bytewise `strcmp` (`0x634d50`, case-sensitive). When
    // `body_idx == -1` and replaced with index 0 (`0x40abf9..0x40ac34`),
    // invalidate all relevant clothing indices instead.
    match body_state {
        BodyCommitState::Matched => {
            let validation_body_row = pre_clear_body_row.unwrap_or(&body_row);
            let body_bt = cp1252_body_type_raw(validation_body_row);
            if !is_child {
                if matches!(body_bt.as_slice(), b"skn" | b"fit" | b"fat") {
                    if f_idx.is_some()
                        && cp1252_body_type_raw(row_30.as_deref().unwrap_or("")) != body_bt
                    {
                        f_idx = None;
                    }
                    if s_idx.is_some()
                        && cp1252_body_type_raw(row_31.as_deref().unwrap_or("")) != body_bt
                    {
                        s_idx = None;
                    }
                    if l_idx.is_some()
                        && cp1252_body_type_raw(row_32.as_deref().unwrap_or("")) != body_bt
                    {
                        l_idx = None;
                    }
                    if h_idx.is_some()
                        && cp1252_body_type_raw(row_34.as_deref().unwrap_or("")) != body_bt
                    {
                        h_idx = None;
                    }
                }
            } else if body_bt.as_slice() == b"chd" {
                if s_idx.is_some()
                    && cp1252_body_type_raw(row_31.as_deref().unwrap_or("")) != body_bt
                {
                    s_idx = None;
                }
                if l_idx.is_some()
                    && cp1252_body_type_raw(row_32.as_deref().unwrap_or("")) != body_bt
                {
                    l_idx = None;
                }
            }
            if matches!(body_bt.as_slice(), b"skn" | b"fit" | b"fat" | b"chd")
                && w_idx.is_some()
                && cp1252_body_type_raw(row_33.as_deref().unwrap_or("")) != body_bt
            {
                w_idx = None;
            }
        }
        BodyCommitState::ReplacedWithFallback => {
            if !is_child {
                f_idx = None;
                s_idx = None;
                l_idx = None;
                w_idx = None;
                h_idx = None;
            } else {
                s_idx = None;
                l_idx = None;
                w_idx = None;
            }
        }
        BodyCommitState::ClearedEmptyList => {}
    }

    // 1. 0x40acbc..0x40aeb4: rows 30, 31, 32 (formal / swim / pajama).
    // Note `0x40acd4..0x40acf9` checks ALL THREE list counts (`formal`, `swim`,
    // `pajama`) before branching on `is_child` (`0x40acff`), clearing rows
    // 30..=32 to `""` if any of the three lists is empty.
    if f_idx.is_none() || s_idx.is_none() || l_idx.is_none() {
        let entry = world.made_outfits.entry(guid).or_default();
        if formal_list.is_empty() || swim_list.is_empty() || pajama_list.is_empty() {
            entry.insert(30, String::new());
            entry.insert(31, String::new());
            entry.insert(32, String::new());
        } else if !is_child {
            if f_idx.is_none() && s_idx.is_none() && l_idx.is_none() {
                let (formal, swim, pajama) =
                    build_adult_fsl(gender_ch, adult_body_type, skin_norm, &scan, &textures);
                entry.insert(30, formal);
                entry.insert(31, swim);
                entry.insert(32, pajama);
            } else {
                entry.insert(30, formal_list[f_idx.unwrap_or(0)].2.clone());
                entry.insert(31, swim_list[s_idx.unwrap_or(0)].2.clone());
                entry.insert(32, pajama_list[l_idx.unwrap_or(0)].2.clone());
            }
        } else if s_idx.is_none() && l_idx.is_none() {
            let (swim, pajama) =
                build_child_sl(gender_ch, &raw_body_type, skin_norm, &scan, &textures);
            entry.insert(30, "ADDED".to_owned());
            entry.insert(31, swim);
            entry.insert(32, pajama);
        } else {
            entry.insert(31, swim_list[s_idx.unwrap_or(0)].2.clone());
            entry.insert(32, pajama_list[l_idx.unwrap_or(0)].2.clone());
        }
    }

    // 2. 0x40aec4..0x40aee8: row 33 (winter).
    if w_idx.is_none() {
        let val = if winter_list.is_empty() {
            String::new()
        } else {
            build_winter(
                gender_ch,
                is_child,
                adult_body_type,
                skin_norm,
                &scan,
                &textures,
            )
        };
        world.made_outfits.entry(guid).or_default().insert(33, val);
    }

    // 3. 0x40aef8..0x40af1c: row 34 (adult high fashion).
    if h_idx.is_none() {
        let val = if hf_list.is_empty() {
            String::new()
        } else {
            build_adult_hf(gender_ch, adult_body_type, skin_norm, &scan, &textures)
        };
        world.made_outfits.entry(guid).or_default().insert(34, val);
    }

    // 4. 0x40af51 -> 0x40af5b: rebuild naked (15), swim (16), formal (27), and
    //    hand rows (28, 29, 17, 18, 21, 22, 19, 20) from the clone's new body,
    //    gender, age, and skin tone.
    let base_bytes = encode_cp1252(&body_tex);
    let base_63 = &base_bytes[..base_bytes.len().min(63)];
    let suffix = if base_63.len() > 17 {
        sims_formats::strings::decode(&base_63[17..], 1)
    } else {
        String::new()
    };
    let make_other_suit_pat = |first: &str| {
        let mut p = Pattern::default();
        p.push_literal(first);
        p.push_choice("U", gender_ch);
        p.push_literal(&raw_body_type);
        p
    };
    let make_other_tex_pat = |first: &str| {
        let mut p = make_other_suit_pat(first);
        p.push_literal(&skin_3);
        p.push_choice(&suffix, "");
        p
    };
    let find_best = |pat: &Pattern, items: &[String]| -> String {
        let mut best = BestMatch::default();
        for item in items {
            let b = encode_cp1252(item);
            best.consider(item, b.len(), pat.match_len(&b));
        }
        best.name.to_owned()
    };
    // 0x40b2cc..0x40b319: single walk over `scan` testing `naked_suit_pat`
    // first and breaking out of the inner loop (`0x40b2fa..0x40b304`) for the
    // rest of the scan once `naked_suit_best` holds any match, skipping
    // `formal_suit_pat` on subsequent entries.
    let naked_suit_pat = make_other_suit_pat("N");
    let formal_suit_pat = make_other_suit_pat("F");
    let mut naked_suit_best = BestMatch::default();
    let mut formal_suit_best = BestMatch::default();
    for item in &scan {
        let b = encode_cp1252(item);
        naked_suit_best.consider(item, b.len(), naked_suit_pat.match_len(&b));
        if !naked_suit_best.name.is_empty() {
            continue;
        }
        formal_suit_best.consider(item, b.len(), formal_suit_pat.match_len(&b));
    }
    let naked_suit = naked_suit_best.name.to_owned();
    let formal_suit = formal_suit_best.name.to_owned();
    let naked_tex = find_best(&make_other_tex_pat("N"), &textures);
    let swim_tex_raw = find_best(&make_other_tex_pat("U"), &textures);
    let swim_tex = if swim_tex_raw.is_empty() && is_child {
        naked_tex.as_str()
    } else {
        swim_tex_raw.as_str()
    };
    let formal_tex = find_best(&make_other_tex_pat("F"), &textures);

    let entry = world.made_outfits.entry(guid).or_default();
    entry.insert(15, format_generated_body_row(&naked_suit, &naked_tex));
    entry.insert(16, format_generated_body_row(&naked_suit, swim_tex));
    entry.insert(27, format_generated_body_row(&formal_suit, &formal_tex));

    let hand_gender = if is_child {
        "u"
    } else if gender_code == 1 {
        "f"
    } else {
        "m"
    };
    const HAND_SPECS: [(usize, &str, &str); 8] = [
        (28, "L", "G"),
        (29, "R", "G"),
        (17, "L", "O"),
        (18, "R", "O"),
        (21, "L", "C"),
        (22, "R", "C"),
        (19, "L", "P"),
        (20, "R", "P"),
    ];
    for (row_idx, side, pose) in HAND_SPECS {
        let mut hp = Pattern::default();
        hp.push_literal("H");
        hp.push_choice(gender_ch, "U");
        hp.push_choice(side, "A");
        hp.push_literal(pose);
        hp.push_choice(&skin_3, "");
        hp.push_choice(&suffix, "");
        let best_hand = find_best(&hp, &textures);
        // 0x40b5e3..0x40b657: clears the buffer and unconditionally writes it
        // to `row_idx`, clearing stale inherited hand rows on a miss.
        let value = if best_hand.is_empty() {
            String::new()
        } else {
            let formatted = format!("H{hand_gender}{side}{pose},HAND={best_hand}");
            truncate_cp1252(&formatted, 63).to_owned()
        };
        entry.insert(row_idx, value);
    }
}
