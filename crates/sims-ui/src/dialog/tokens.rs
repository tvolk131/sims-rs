//! The dialog text formatter (`0x44bf1a`): its token passes and their replacements.

use super::*;

/// Parses optional `:N` and `:M` integer suffixes after a `$Local` / `$TimeLocal`
/// / `$NeighborLocal` / `$Job*` token (`0x44caf6`).
pub(super) fn parse_token_numbers(bytes: &[u8], mut end: usize) -> (i32, i32, usize) {
    let mut numbers = [-1i32; 2];
    for slot in &mut numbers {
        if bytes.get(end) != Some(&b':') {
            break;
        }
        end += 1;
        let digits = bytes[end..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits > 0 {
            *slot = bytes[end..end + digits].iter().take(15).fold(0i32, |n, d| {
                n.wrapping_mul(10).wrapping_add(i32::from(d - b'0'))
            });
        }
        end += digits;
    }
    (numbers[0], numbers[1], end)
}

/// Whether `replacement` contains `token` past its first character, which
/// would never terminate under 1.91's `inc` rescanning (`0x4558a0`, `0x44caf6`).
fn never_ends(token: &str, replacement: &str) -> bool {
    replacement
        .char_indices()
        .skip(1)
        .any(|(i, _)| replacement[i..].starts_with(token))
}

/// Next search offset after visiting a match at `place` in `text`: matches
/// 1.91's `inc` rescanning (`place + 1` char boundary), falling back to
/// advancing past `replacement` only when `never_ends(token, replacement)`
/// would otherwise loop forever in the UI.
fn advance_after(text: &str, place: usize, token: &str, replacement: Option<&str>) -> usize {
    if let Some(rep) = replacement
        && never_ends(token, rep)
    {
        return place + rep.len();
    }
    place + text[place..].chars().next().map_or(1, char::len_utf8)
}

/// Replaces each occurrence of `token` in `text` with `replacement` using
/// 1.91's `0x4558a0` + `inc` rescanning while guaranteeing termination on
/// self-referential replacements.
pub(super) fn replace_token_safe(text: &str, token: &str, replacement: &str) -> String {
    if !text.contains(token) {
        return text.to_owned();
    }
    let mut out = text.to_owned();
    let mut from = 0;
    while let Some(place) = out
        .get(from..)
        .and_then(|s| s.find(token))
        .map(|i| i + from)
    {
        out.replace_range(place..place + token.len(), replacement);
        from = advance_after(&out, place, token, Some(replacement));
    }
    out
}

/// Action taken for one match inside [`local_pass`].
enum LocalAction {
    /// Replace `place..end` with the string (empty strings are written as-is).
    Replace(String),
    /// Leave the token intact and continue searching from `place + 1`.
    Keep,
    /// Leave the token intact and terminate this pass (`$NeighborLocal`
    /// `0x44c616: je 0x44c653` when a neighbor type is not listed).
    Stop,
}

/// Runs one `0x44caf6`-parsed token pass over `text` with exact 1.91 `inc`
/// rescanning and non-looping termination guard.
fn local_pass(
    mut text: String,
    token: &str,
    mut with: impl FnMut(i32, i32) -> LocalAction,
) -> String {
    if !text.contains(token) {
        return text;
    }
    let mut from = 0;
    while let Some(place) = text
        .get(from..)
        .and_then(|s| s.find(token))
        .map(|i| i + from)
    {
        let (first, second, end) = parse_token_numbers(text.as_bytes(), place + token.len());
        match with(first, second) {
            LocalAction::Replace(rep) => {
                text.replace_range(place..end, &rep);
                from = advance_after(&text, place, token, Some(&rep));
            }
            LocalAction::Keep => {
                from = advance_after(&text, place, token, None);
            }
            LocalAction::Stop => break,
        }
    }
    text
}

/// Returns `n` as a valid local index in `0..count`, matching 1.91's signed
/// bounds check (`0x44bf1a`).
fn in_locals(n: i32, count: usize) -> Option<usize> {
    usize::try_from(n).ok().filter(|&i| i < count)
}

/// Formats an hour in `[0, 24)` in US English (`0x4a6ab1` -> `0x5fe51e`:
/// `"%2u:00 am/pm"`).
pub(crate) fn format_hour(hour: i16) -> String {
    let suffix = if hour < 12 { "am" } else { "pm" };
    let display = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{display:2}:00 {suffix}")
}

/// Formats one ordinary dialog string through the Complete Collection 1.91
/// `0x44bf1a` pass order without mutating `world` or trapping.
///
/// Updates `portrait_guid` whenever `$Object` (`0x44c1af`) or `$Neighbor`
/// (`0x44c69f`) resolves a valid entity (matching `[ebp+0x14]` in `0x44bf1a`;
/// `$NeighborLocal` at `0x44c590` does not write `[ebp+0x14]`).
#[allow(clippy::too_many_arguments)]
pub(super) fn format_dialog_text(
    input: &str,
    caller: u16,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    faces: Option<&Faces>,
    character_names: Option<&std::collections::BTreeMap<u32, String>>,
    careers: Option<&Careers>,
    fame: Option<&Fame>,
    families: Option<&std::collections::BTreeMap<i32, FamilyInfo>>,
    portrait_guid: &mut Option<u32>,
) -> String {
    if !input.contains('$') {
        return input.to_owned();
    }
    let mut text = input.to_owned();
    let caller_obj = world.objects.get(&caller);
    let top_frame = caller_obj.and_then(|o| o.stack.last());
    let locals: &[i16] = top_frame.map_or(&[], |f| f.locals.as_slice());
    let stack_object = top_frame.map_or(0, |f| f.stack_object);
    let stack_obj = u16::try_from(stack_object)
        .ok()
        .filter(|&id| id > 0)
        .and_then(|id| world.objects.get(&id));
    let neighbor_rec = world.neighbors.get(stack_object);
    let display_name =
        |guid: u32| catalog_display_name(guid, world, index, catalog, faces, character_names);

    // Pass 1: `$FamilyAssets:N` (`0x44bf66`: family ID in local `N`).
    let active_family_id = i32::from(world.globals.get(9).copied().unwrap_or(0));
    text = local_pass(text, "$FamilyAssets", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let fam_id = i32::from(locals[idx]);
        let assets = families
            .and_then(|f| f.get(&fam_id))
            .map(|info| info.assets)
            .or_else(|| (fam_id != 0 && fam_id == active_family_id).then_some(world.budget.funds));
        match assets {
            Some(assets) => LocalAction::Replace(assets.to_string()),
            None => LocalAction::Keep,
        }
    });

    // Pass 2: `$Family` (`0x44c034`: family name of the stack neighbor record;
    // 1.91 searches plainly for `"$Family"` so any unresolved `$FamilyAssets`
    // prefix is also matched).
    if text.contains("$Family")
        && let Some(rec) = neighbor_rec
    {
        let fam_id = i32::from(rec.data.get(61).copied().unwrap_or(0));
        if let Some(info) = families.and_then(|f| f.get(&fam_id)) {
            text = replace_token_safe(&text, "$Family", &info.name);
        }
    }

    // Pass 3: `$Me` (`0x44c0fc`).
    if text.contains("$Me")
        && let Some(obj) = caller_obj
        && let Some(name) = display_name(obj.guid)
    {
        text = replace_token_safe(&text, "$Me", &name);
    }

    // Pass 4: `$Object` (`0x44c155`).
    if text.contains("$Object")
        && let Some(obj) = stack_obj
    {
        *portrait_guid = Some(obj.guid);
        if let Some(name) = display_name(obj.guid) {
            text = replace_token_safe(&text, "$Object", &name);
        }
    }

    // Pass 5: `$Local:N` (`0x44c1f2`; `$$Local:N` naturally preserves the leading `$`).
    text = local_pass(text, "$Local", |n, _| {
        in_locals(n, locals.len()).map_or(LocalAction::Keep, |idx| {
            LocalAction::Replace(locals[idx].to_string())
        })
    });

    // Pass 6: `$Attrib:N` (`0x44c280`).
    if let Some(obj) = stack_obj {
        text = local_pass(text, "$Attrib", |n, _| {
            usize::try_from(n)
                .ok()
                .and_then(|idx| obj.attributes.get(idx))
                .map_or(LocalAction::Keep, |val| {
                    LocalAction::Replace(val.to_string())
                })
        });
    }

    // Pass 7: `$NameAttrib:N` (`0x44c330`).
    if let Some(obj) = stack_obj {
        text = local_pass(text, "$NameAttrib", |n, _| {
            let Some(name) = usize::try_from(n)
                .ok()
                .and_then(|idx| obj.attributes.get(idx))
                .and_then(|&attr_val| u16::try_from(attr_val).ok())
                .filter(|&oid| oid > 0)
                .and_then(|oid| world.objects.get(&oid))
                .and_then(|target| display_name(target.guid))
            else {
                return LocalAction::Keep;
            };
            LocalAction::Replace(name)
        });
    }

    // Pass 8: `$NameLocal:N` (`0x44c3ff`).
    text = local_pass(text, "$NameLocal", |n, _| {
        let Some(name) = in_locals(n, locals.len())
            .and_then(|idx| u16::try_from(locals[idx]).ok())
            .filter(|&oid| oid > 0)
            .and_then(|oid| world.objects.get(&oid))
            .and_then(|target| display_name(target.guid))
        else {
            return LocalAction::Keep;
        };
        LocalAction::Replace(name)
    });

    // Pass 9: `$TokenNameLocal:N` (`0x44c490..0x44c590`): caller person's
    // inventory item at index `locals[N]` resolves its catalog display name.
    text = local_pass(text, "$TokenNameLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let Some(person) = caller_obj.and_then(|o| o.person.as_ref()) else {
            return LocalAction::Keep;
        };
        let neighbor_id = person.data.get(31).copied().unwrap_or(0);
        let Some(inventory) = world
            .neighbors
            .inventories
            .iter()
            .find(|inv| inv.neighbor == neighbor_id)
        else {
            return LocalAction::Keep;
        };
        let guid = usize::try_from(locals[idx])
            .ok()
            .and_then(|slot| inventory.items.get(slot))
            .map_or(0, |item| item.guid);
        if catalog.object(guid).is_none() && !world.characters.made.contains_key(&guid) {
            return LocalAction::Keep;
        }
        match display_name(guid) {
            Some(name) => LocalAction::Replace(name),
            None => LocalAction::Keep,
        }
    });

    // Pass 10: `$NeighborLocal:N` (`0x44c590..0x44c65a` -> `0x4e9c46`). Does
    // NOT write `portrait_guid` (`[ebp+0x14]`), terminates the pass (`0x44c616`)
    // when a resolved neighbor's type is not in the person-type table, and
    // joins the person's catalog name with their family surname (`0x4ea662`
    // word 61 -> `0x425d69` -> `" " + family.name` at `0x4e9cd0..0x4e9d40`).
    text = local_pass(text, "$NeighborLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let Some(rec) = world.neighbors.get(locals[idx]) else {
            return LocalAction::Keep;
        };
        if !is_listed_person(rec.guid, world, catalog) {
            return LocalAction::Stop;
        }
        let Some(mut full_name) = display_name(rec.guid) else {
            return LocalAction::Keep;
        };
        let fam_id = i32::from(
            crate::household::person_data_for_guid(world, rec.guid)
                .and_then(|d| d.get(61).copied())
                .unwrap_or(0),
        );
        if let Some(fam) = families.and_then(|f| f.get(&fam_id)) {
            full_name.push(' ');
            full_name.push_str(&fam.name);
        }
        LocalAction::Replace(full_name)
    });

    // Pass 11: `$Neighbor` (`0x44c65f`). Runs after `$Object` and
    // `$NeighborLocal`, so it overwrites `portrait_guid` and matches any
    // `$NeighborLocal` prefix left unresolved by Pass 10.
    if text.contains("$Neighbor")
        && let Some(rec) = neighbor_rec
    {
        *portrait_guid = Some(rec.guid);
        if let Some(name) = display_name(rec.guid) {
            text = replace_token_safe(&text, "$Neighbor", &name);
        }
    }

    // Pass 12: `$CatalogLocal:N` (`0x44c6ea..0x44c795`): catalog description
    // (`0x4573de`, `CTSS` slot 2 / `CATS` first C-string), writing `""` as-is.
    text = local_pass(text, "$CatalogLocal", |n, _| {
        let Some(target) = in_locals(n, locals.len())
            .and_then(|idx| u16::try_from(locals[idx]).ok())
            .filter(|&oid| oid > 0)
            .and_then(|oid| world.objects.get(&oid))
        else {
            return LocalAction::Keep;
        };
        LocalAction::Replace(catalog_description(target.guid, world, index, catalog))
    });

    // Pass 13: `$FameTitleLocal:N` (`0x44c797..0x44c85c`): `0x405241` maps
    // `0..=10` to `fame.iff STR# 1[1..=11]` and anything else to `""`,
    // unconditionally replacing the token whenever `N` is in locals range.
    text = local_pass(text, "$FameTitleLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let title = fame.map_or("", |f| f.dialog_title(locals[idx]));
        LocalAction::Replace(title.to_owned())
    });

    // Lazily load `work.iff` careers only if a `$Grade` or `$Job*` token is present
    // and the caller did not supply a cached `&Careers`.
    let needs_careers = text.contains("$Grade")
        || text.contains("$JobOffer")
        || text.contains("$JobDesc")
        || text.contains("$Job");
    let loaded_careers = if needs_careers && careers.is_none() {
        Careers::load(index).ok()
    } else {
        None
    };
    let careers_ref = careers.or(loaded_careers.as_ref());

    // Pass 14: `$Grade:N` (`0x44c861..0x44c8c4`): validates `0 <= N < locals.len()`,
    // passes `N` directly to `0x4034ce` (`Careers::grade`), and unconditionally
    // replaces the token (including `""` when past table end or table missing).
    text = local_pass(text, "$Grade", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        let grade = careers_ref.map_or("", |c| c.grade(idx as i16));
        LocalAction::Replace(grade.to_owned())
    });

    // Pass 15: `$TimeLocal:N` (`0x44c8c4..0x44c965`).
    text = local_pass(text, "$TimeLocal", |n, _| {
        let Some(idx) = in_locals(n, locals.len()) else {
            return LocalAction::Keep;
        };
        if (0..24).contains(&locals[idx]) {
            LocalAction::Replace(format_hour(locals[idx]))
        } else {
            LocalAction::Keep
        }
    });

    // Passes 16..18: `$JobOffer`, `$JobDesc`, `$Job` (`0x44c966..0x44cadf`).
    if let Some(c) = careers_ref
        && let Some(person) = caller_obj.and_then(|o| o.person.as_ref())
    {
        let default_career = person.data.get(56).copied().unwrap_or(0);
        let default_level = i32::from(person.data.get(57).copied().unwrap_or(0));
        let female = (person.data.get(65).copied().unwrap_or(0) & 1) != 0;
        let mut stored_level: Option<i32> = None;
        for token in ["$JobOffer", "$JobDesc", "$Job"] {
            text = local_pass(text, token, |n1, n2| {
                // 0x44c9c4..0x44ca23: if both suffixes are present and both are
                // valid local indices, use `(locals[n1], locals[n2])`; if both
                // are present but not both in range, career is `0` and level
                // reuses the last stored level; if either suffix is absent (`-1`),
                // use the caller person's career and level.
                let (career_id, level) = if n1 != -1 && n2 != -1 {
                    if let (Some(i1), Some(i2)) =
                        (in_locals(n1, locals.len()), in_locals(n2, locals.len()))
                    {
                        (locals[i1], Some(i32::from(locals[i2])))
                    } else {
                        (0, stored_level)
                    }
                } else {
                    (default_career, Some(default_level))
                };
                if level.is_some() {
                    stored_level = level;
                }
                let replacement = level.and_then(|lvl| match token {
                    "$JobOffer" => c.dialog_offer(career_id, lvl, female),
                    "$JobDesc" => c.dialog_description(career_id, lvl),
                    _ => c.dialog_title(career_id, lvl, female),
                });
                match replacement {
                    Some(rep) => LocalAction::Replace(rep.to_owned()),
                    None => LocalAction::Keep,
                }
            });
        }
    }

    text
}

/// Formats one ordinary dialog string through the Complete Collection 1.91
/// `0x44bf1a` pass order without mutating `world`.
pub fn format_text(
    input: &str,
    caller: u16,
    world: &World,
    index: &Index,
    catalog: &Catalog,
    ctx: &DialogContext<'_>,
) -> String {
    let mut ignored = None;
    format_dialog_text(
        input,
        caller,
        world,
        index,
        catalog,
        ctx.faces,
        ctx.character_names,
        ctx.careers,
        ctx.fame,
        ctx.families,
        &mut ignored,
    )
}
