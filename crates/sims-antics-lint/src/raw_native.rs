//! The native forms a raw primitive line has.

use super::*;

impl FileLinter<'_> {
    /// The v2 spelling of one raw `.air` statement `l` (leading word `word`) that PR I-3's
    /// forms spell with the same operands, or `None`:
    /// - `remove_object(me | stack_obj, flags: N)` (target 2 has no v2 spelling);
    /// - `find_best_object(kind, flags: N)` with no `origin:`, as an `if` / `while` test;
    /// - `set_to_next(mode, dest: X)` into `temp[0..7]`, or `param[N]` below the tree's
    ///   compiled argument count (not `beside`, which takes `local:`);
    /// - `temp[K] := scope(21, 9 | 11)` or `scope(33, F)`: the stack object's `object_type` /
    ///   `sub_index`, and `job_field(F)`.
    ///
    /// And PR I-4's (#469), each lowering to the statement's own `.air` text:
    /// - `play_sound(N [, false | true | stack_obj [: bool]]) pad(i: 0xNN, ..)` with a
    ///   literal FWAV id, as `play_sound(N, false | stack_obj, padI: 0xNN)` (an explicit target,
    ///   so the spelling does not depend on the tree's context); not `flags:`, not a pad of
    ///   bytes 0, 1 or 4, which the call spells, and not without a pad (wave 1 leaves that raw,
    ///   since v2 would rather name a declared `sound`);
    /// - `clear_motive_changes() [pad(i: 0xNN, ..)]`, as `clear_motive_changes(padI: 0xNN)`;
    /// - `reach(mode: M, moves: B [, param: P])`: mode 1 as `slot: param[P]` (P below the
    ///   tree's compiled argument count; `.air` defaults P to 0), any other mode only with P 0;
    /// - `temp[K] := scope(S, N)` and `scope(S, N) := X` (X a literal, `temp[J]` or a
    ///   `param[J]` as above) for the cells #469 spells: `advert.delta[N]` (12, N 0..16),
    ///   `stack_obj.sprite_flags[temp[N]]` (27), `me.person[temp[N]]` (30) and
    ///   `stack_obj.person[temp[N]]` (31) with N 0..=7; and the read-only neighbor cells
    ///   `stack_obj.neighbor.<field>` / `.field[N]` (24, N 0..=9) and
    ///   `stack_obj.neighbor.person[N]` (32, N 0..=255).
    ///
    /// `make_new_character` is not spelled: v2 reads skin, age and sex from named `i16` locals,
    /// and a raw block names only frame words, which a v2 local need not land on.
    ///
    /// Raw code cannot name a v2 local, and `has_function[N]` (`scope(35, N)`) is a `bool`
    /// no `temp` takes, so neither is a store here. Nothing is spelled when the body rebinds
    /// the name the spelling uses (`temp`, `param`, `me`, `stack_obj`), or a user function
    /// shadows the builtin.
    ///
    /// With the spelling (for the help), the exact v2 statement the line becomes, where the
    /// form gives one (`None` for a test, or a form the help spells with `..`): the
    /// `keep_layout` trial builds it ([`LayoutTrial`]).
    pub(super) fn raw_native_form(&self, word: &str, l: &str) -> Option<(String, Option<String>)> {
        let rest = l[word.len()..].trim();
        let args = || -> Option<Vec<&str>> {
            let inner = rest.strip_prefix('(')?.strip_suffix(')')?.trim();
            (!inner.is_empty()).then(|| inner.split(',').map(str::trim).collect())
        };
        let in_range =
            |v: &str, lo: i64, hi: i64| air_literal(v).is_some_and(|n| (lo..=hi).contains(&n));
        // A builtin, or a name the body has not rebound.
        let free = |name: &str| {
            !self.bound.contains(name)
                && !self.sim_bindings.contains(name)
                && !self.const_names.contains(name)
                && !self.user_fn(name)
        };
        // A builtin's call name: in a template's member, an extending object's member of
        // that name would take the call.
        let free_call = |name: &str| free(name) && !self.in_template;
        let index = |cell: &str, base: &str| -> Option<i64> {
            let inner = cell
                .strip_prefix(base)?
                .trim_start()
                .strip_prefix('[')?
                .strip_suffix(']')?;
            air_literal(inner.trim())
        };
        let temp =
            |cell: &str| free("temp") && index(cell, "temp").is_some_and(|n| (0..=7).contains(&n));
        let args_count = self
            .tree
            .as_ref()
            .and_then(|t| t.frame.as_ref())
            .and_then(|f| f.args);
        let param = |cell: &str| {
            free("param")
                && index(cell, "param").is_some_and(|n| {
                    args_count.is_some_and(|args| usize::try_from(n).is_ok_and(|n| n < args))
                })
        };
        match word {
            "remove_object" if free_call("remove_object") => {
                let args = args()?;
                let (target, opts) = args.split_first()?;
                // `.air` reads `me` / `self` / `0` as the frame's object, as v2's `me` is.
                let target = match (*target, air_literal(target)) {
                    ("me" | "self", _) | (_, Some(0)) if free("me") && !self.me_bcon => "me",
                    ("stack_obj", _) | (_, Some(1)) if free("stack_obj") => "stack_obj",
                    _ => return None,
                };
                let mut flags = 0i64;
                for o in opts {
                    let (k, v) = o.split_once(':')?;
                    match (k.trim(), v.trim()) {
                        ("flags", v) => {
                            flags |= air_literal(v).filter(|n| (0..=255).contains(n))?
                        }
                        ("no_yield", "true") => flags |= 1,
                        ("skip_resets", "true") => flags |= 2,
                        ("no_yield" | "skip_resets", "false") => {}
                        _ => return None,
                    }
                }
                let v2 = if flags == 0 {
                    format!("remove_object({target})")
                } else {
                    format!("remove_object({target}, {flags})")
                };
                let exact = format!("{v2};");
                Some((v2, Some(exact)))
            }
            "find_best_object" if free_call("find_best_object") => {
                let args = args()?;
                let (kind, opts) = args.split_first()?;
                let searched = |k: &sims_antics::parser::FunctionKind| {
                    k.search != sims_antics::parser::FunctionSearch::None
                };
                let named = match air_literal(kind) {
                    Some(n) => sims_antics::parser::FUNCTION_KINDS
                        .iter()
                        .any(|k| i64::from(k.function) == n && searched(k)),
                    None => sims_antics::parser::function_kind(kind).is_some_and(searched),
                };
                let ok = named
                    && opts.len() <= 1
                    && opts.iter().all(|o| match o.split_once(':') {
                        Some((k, v)) => k.trim() == "flags" && in_range(v.trim(), 0, 255),
                        None => in_range(o, 0, 255),
                    });
                // Only where `self` is the object: in a Sim's body, v2 saves and restores the
                // entry stack object around the search for a later `self`, which the raw
                // block does not.
                (ok && self.object_me).then(|| {
                    (
                        "`find_best_object(..)` as an `if` / `while` test".to_owned(),
                        None,
                    )
                })
            }
            "set_to_next" if free_call("set_to_next") => {
                const MODES: &[&str] = &[
                    "all",
                    "person",
                    "non_person",
                    "part",
                    "tile",
                    "guid",
                    "neighbor",
                    "category",
                    "neighbor_guid",
                    "on_tile",
                    "career",
                    "family",
                ];
                let args = args()?;
                let (mode, opts) = args.split_first()?;
                let mode_ok = MODES.contains(mode)
                    || air_literal(mode).is_some_and(|n| (0..=12).contains(&n) && n != 9);
                let mut dest = false;
                // Into a frame word `local[N]` (since #512): the statement is the line itself,
                // and the finding stands only on a build ([`Self::raw_local_form`]).
                let mut local_dest = false;
                let ok = mode_ok
                    && opts.iter().all(|o| match o.split_once(':') {
                        Some((k, v)) => match k.trim() {
                            "guid" => in_range(v.trim(), 0, 0xFFFF_FFFF),
                            "dest" | "into" if !dest => {
                                dest = true;
                                local_dest = index(v.trim(), "local")
                                    .is_some_and(|n| (0..=255).contains(&n));
                                temp(v.trim()) || param(v.trim()) || local_dest
                            }
                            _ => false,
                        },
                        // A positional GUID.
                        None => in_range(o, 0, 0xFFFF_FFFF),
                    });
                (ok && dest).then(|| {
                    if local_dest {
                        let mut dest_expr = String::new();
                        let mut guid_expr: Option<String> = None;
                        for (i, a) in args.iter().enumerate().skip(1) {
                            match a.split_once(':') {
                                Some((k, v)) if matches!(k.trim(), "dest" | "into") => {
                                    dest_expr = v.trim().to_owned();
                                }
                                Some((k, v)) if k.trim() == "guid" => {
                                    guid_expr = Some(
                                        self.guid_const(v.trim())
                                            .unwrap_or_else(|| v.trim().to_owned()),
                                    );
                                }
                                None if i > 0 => {
                                    guid_expr =
                                        Some(self.guid_const(a).unwrap_or_else(|| (*a).to_owned()));
                                }
                                _ => {}
                            }
                        }
                        let (ctor, used_guid) = match (*mode, guid_expr.as_deref()) {
                            ("guid" | "4", Some(g)) => (format!("SetToNext::guid({g})"), true),
                            ("neighbor_guid" | "7", Some(g)) => {
                                (format!("SetToNext::neighbor_guid({g})"), true)
                            }
                            ("all" | "0", _) => ("SetToNext::all()".to_owned(), false),
                            ("person" | "1", _) => ("SetToNext::person()".to_owned(), false),
                            ("non_person" | "2", _) => {
                                ("SetToNext::non_person()".to_owned(), false)
                            }
                            ("part" | "tile" | "3", _) => ("SetToNext::part()".to_owned(), false),
                            ("neighbor" | "5", _) => ("SetToNext::neighbor()".to_owned(), false),
                            ("category" | "6", _) => ("SetToNext::category()".to_owned(), false),
                            ("on_tile" | "8", _) => ("SetToNext::on_tile()".to_owned(), false),
                            ("career" | "10", _) => ("SetToNext::career()".to_owned(), false),
                            ("family" | "12", _) => ("SetToNext::family()".to_owned(), false),
                            (other, _) => (format!("SetToNext::mode({other})"), false),
                        };
                        let guid_mod = match guid_expr {
                            Some(g) if !used_guid => format!(".guid({g})"),
                            _ => String::new(),
                        };
                        let call = format!("{ctor}{guid_mod}.step(&mut {dest_expr})");
                        (format!("`{call}`"), Some(format!("{call};")))
                    } else {
                        ("SetToNext::...step(&mut ..)".to_owned(), None)
                    }
                })
            }
            "play_sound" | "clear_motive_changes" if free_call(word) => {
                // `name(args)`, then an optional `pad(i: 0xNN, ..)`.
                let close = rest.find(')')?;
                let inner = rest.strip_prefix('(')?[..close - 1].trim();
                let after = rest[close + 1..].trim();
                let mut pads: Vec<(u8, u8)> = Vec::new();
                if !after.is_empty() {
                    let bytes = after
                        .strip_prefix("pad")?
                        .trim_start()
                        .strip_prefix('(')?
                        .strip_suffix(')')?;
                    for b in bytes.split(',') {
                        let (i, v) = b.split_once(':')?;
                        let i = u8::try_from(air_literal(i.trim())?).ok()?;
                        let v = u8::try_from(air_literal(v.trim())?).ok()?;
                        pads.push((i, v));
                    }
                }
                // The call's own operands, as the `.air` encoder lays them out.
                let (opcode, base, spelled, target) = if word == "clear_motive_changes" {
                    if !inner.is_empty() {
                        return None;
                    }
                    (29, [0, 0, 0, 1, 0, 0, 0, 0], &[][..], None)
                } else {
                    // Wave 1 leaves an unpadded sound raw: v2 would rather name a declared
                    // sound.
                    if pads.is_empty() {
                        return None;
                    }
                    let mut args = inner.split(',').map(compact_air);
                    let sound = u16::try_from(air_literal(&args.next()??)?).ok()?;
                    let on_stack = match args.next().map(|a| a.unwrap_or_default()).as_deref() {
                        None | Some("false" | "stack_obj:false") => false,
                        Some("true" | "stack_obj" | "stack_obj:true") => true,
                        Some(_) => return None,
                    };
                    if args.next().is_some() {
                        return None;
                    }
                    let [s0, s1] = sound.to_le_bytes();
                    let flags = if on_stack { 2 } else { 0 };
                    let target = match (on_stack, free("stack_obj")) {
                        (false, _) => "false",
                        (true, true) => "stack_obj",
                        (true, false) => "true",
                    };
                    (
                        23,
                        [s0, s1, 0, 0, flags, 0, 0, 0],
                        &[0u8, 1, 4][..],
                        Some((sound, target)),
                    )
                };
                // v2 refuses a pad of a byte the call spells; the encoder refuses the rest
                // (order, repeats, a byte that already holds the value, a byte the VM reads).
                if pads.iter().any(|(i, _)| spelled.contains(i))
                    || (!pads.is_empty()
                        && sims_antics::analysis::apply_operand_pad(
                            opcode,
                            base,
                            &sims_antics::ast::OperandPad::Bytes(pads.clone()),
                        )
                        .is_err())
                {
                    return None;
                }
                Some(match target {
                    None => {
                        if pads.is_empty() {
                            (
                                "clear_motive_changes()".to_owned(),
                                Some("clear_motive_changes();".to_owned()),
                            )
                        } else {
                            let mut arr = [0u8, 0, 0, 1, 0, 0, 0, 0];
                            for &(i, v) in &pads {
                                if usize::from(i) < 8 {
                                    arr[usize::from(i)] = v;
                                }
                            }
                            let bytes = arr
                                .iter()
                                .map(|b| {
                                    if *b == 0 {
                                        "0".to_owned()
                                    } else {
                                        format!("0x{b:02x}")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            (
                                "clear_motive_changes([...])".to_owned(),
                                Some(format!("clear_motive_changes([{bytes}]);")),
                            )
                        }
                    }
                    Some((sound, target)) => {
                        let pad_chain = pads
                            .iter()
                            .map(|(i, v)| format!(".pad({i}, 0x{v:02x})"))
                            .collect::<String>();
                        (
                            format!("PlaySound::new(..).on({target}).pad(..).play()"),
                            Some(format!(
                                "PlaySound::new({sound}).on({target}){pad_chain}.play();"
                            )),
                        )
                    }
                })
            }
            "reach" if free_call("reach") => {
                let (mut mode, mut moves, mut slot) = (None, None, None);
                for a in args()? {
                    let (k, v) = a.split_once(':')?;
                    let v = v.trim();
                    let cell = match k.trim() {
                        "mode" => &mut mode,
                        "moves" => &mut moves,
                        "param" | "slot_param" => &mut slot,
                        _ => return None,
                    };
                    if cell.replace(v).is_some() {
                        return None;
                    }
                }
                // `.air` defaults the mode to 0.
                let mode = match mode {
                    None => 0,
                    Some(m) => air_literal(m).filter(|m| (-32768..=32767).contains(m))?,
                };
                if !moves.is_none_or(|b| matches!(b, "true" | "false")) {
                    return None;
                }
                // `.air` reads `param: param[P]` or `param: P`.
                let p = match slot {
                    None => 0,
                    Some(v) => match index(v, "param") {
                        Some(p) => p,
                        None => air_literal(v)?,
                    },
                };
                if mode == 1 {
                    param(&format!("param[{p}]"))
                        .then(|| ("Reach::new(1).slot(..).run()".to_owned(), None))
                } else {
                    (p == 0).then(|| ("Reach::new(..).run()".to_owned(), None))
                }
            }
            "remove_object"
            | "find_best_object"
            | "set_to_next"
            | "play_sound"
            | "clear_motive_changes"
            | "reach" => None,
            _ => {
                let (dst, src) = l.split_once(":=")?;
                let (dst, src) = (compact_air(dst)?, compact_air(src)?);
                let scope_cell = |cell: &str| -> Option<(i64, i64)> {
                    let inner = cell.strip_prefix("scope(")?.strip_suffix(')')?;
                    let (scope, n) = inner.split_once(',')?;
                    Some((air_literal(scope)?, air_literal(n)?))
                };
                // A cell #469 spells, readable and writable alike: its help spelling, and its
                // exact text.
                let cell = |scope: i64, n: i64| -> Option<(String, String)> {
                    let temp_n = (0..=7).contains(&n) && free("temp");
                    let indexed =
                        |base: &str| (format!("{base}[temp[..]]"), format!("{base}[temp[{n}]]"));
                    match scope {
                        12 if (0..16).contains(&n) && free("advert") => {
                            let v2 = format!("advert.delta[{n}]");
                            Some((v2.clone(), v2))
                        }
                        27 if temp_n && free("stack_obj") => {
                            Some(indexed("stack_obj.sprite_flags"))
                        }
                        30 if temp_n && free("me") && !self.me_bcon => Some(indexed("me.person")),
                        31 if temp_n && free("stack_obj") => Some(indexed("stack_obj.person")),
                        _ => None,
                    }
                };
                // A `temp[N]` / `param[N]` (checked above) or a literal, as v2 writes it.
                let operand = |text: &str| -> Option<String> {
                    ["temp", "param"]
                        .into_iter()
                        .find_map(|base| index(text, base).map(|n| format!("{base}[{n}]")))
                        .or_else(|| air_literal(text).map(|n| n.to_string()))
                };
                if temp(&dst) {
                    let (scope, n) = scope_cell(&src)?;
                    let read = match (scope, n) {
                        (21, 9) if free("stack_obj") => "stack_obj.object_type".to_owned(),
                        (21, 11) if free("stack_obj") => "stack_obj.sub_index".to_owned(),
                        (33, 0..=32767) if free_call("job_field") => format!("job_field({n})"),
                        (24, 0..=9) if free("stack_obj") => match n {
                            2 => "stack_obj.neighbor.age".to_owned(),
                            5 => "stack_obj.neighbor.friend_count".to_owned(),
                            6 => "stack_obj.neighbor.family_house".to_owned(),
                            9 => "stack_obj.neighbor.family_friend_count".to_owned(),
                            _ => format!("stack_obj.neighbor.field[{n}]"),
                        },
                        (32, 0..=255) if free("stack_obj") => {
                            format!("stack_obj.neighbor.person[{n}]")
                        }
                        _ => {
                            let (v2, exact) = cell(scope, n)?;
                            let exact = operand(&dst).map(|d| format!("{d} = {exact};"));
                            return Some((v2, exact));
                        }
                    };
                    let exact = operand(&dst).map(|d| format!("{d} = {read};"));
                    Some((read, exact))
                } else {
                    let (scope, n) = scope_cell(&dst)?;
                    if !(temp(&src) || param(&src) || in_range(&src, -32768, 32767)) {
                        return None;
                    }
                    let (v2, exact) = cell(scope, n)?;
                    let exact = operand(&src).map(|s| format!("{exact} = {s};"));
                    Some((v2, exact))
                }
            }
        }
    }
}
