//! Check failures, live contexts, unique identifiers, constant entries and tree labels.

use super::*;

pub(super) enum Failure {
    /// The v2 front end rejected the source (line in the generated text).
    V2 {
        line: Option<usize>,
        message: String,
    },
    /// The `.air` compiler rejected the lowered source (the tree it was in).
    Air { tree: Option<u16>, message: String },
    /// A [`try_drop_callee_inherit`] trial exhausted its build budget.
    Budget,
}

/// Whether `b` is `a` plus one trailing node nothing can reach: the `return true;` v2
/// adds after a `raw` body, which it cannot see always returns. Only node 0 is an entry
/// unless the tree is indexed (kind 4), so a node no edge names never runs.
///
/// The node must also be unread and must not change a fault: every edge of `a` stays
/// in range (an out-of-range target faults with the tree's node count), and the last
/// no call's inline arguments could run on into the appended node
/// (`sims-vm/src/interpreter.rs`, the argument copy past the operand bytes).
pub(super) fn same_but_unreachable_tail(a: &BhavChunk, b: &BhavChunk, ctx: &LiveContext) -> bool {
    let n = a.instructions.len();
    let header = |x: &BhavChunk| (x.format, x.kind, x.args, x.locals);
    let Ok(tail) = u8::try_from(n) else {
        return false;
    };
    n > 0
        && a.kind != 4
        && header(a) == header(b)
        && b.instructions.len() == n + 1
        && a.instructions.iter().zip(&b.instructions).all(|(x, y)| {
            (x.opcode, x.on_true, x.on_false, x.operands)
                == (y.opcode, y.on_true, y.on_false, y.operands)
        })
        && a.instructions.iter().all(|i| {
            [i.on_true, i.on_false]
                .iter()
                .all(|&t| t < tail || t >= 0xfd)
        })
        && a.instructions.iter().enumerate().all(|(i, ins)| {
            // Bytes the original holds from this call's operands to its last node.
            let available = 8 + 12 * (n - 1 - i);
            ins.opcode < 0x100
                || ins.operands == [0xff; 8]
                || ctx
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&ins.opcode))
                    .is_some_and(|&argc| argc * 2 <= available)
        })
}

/// The checker context for a file: its private arities plus the library's, its private
/// constant tables, and its argument-free trees: private ones from the file, and
/// `library_argless` (each also given 0 arguments in `library`).
pub(super) fn live_context(
    iff: &Iff,
    library: &BTreeMap<u16, usize>,
    library_argless: &BTreeSet<u16>,
) -> LiveContext {
    let private = bhav_arities_in_range(iff, PRIVATE_TREES);
    let mut arities = library.clone();
    arities.extend(private.iter().map(|(&k, &v)| (k, v)));
    let mut bcons = BTreeMap::new();
    for c in iff.chunks.iter().filter(|c| &c.tag == b"BCON") {
        if PRIVATE_BCONS.contains(&c.id)
            && let Ok(values) = sims_formats::execution::constants(iff.data(c))
        {
            bcons.insert(c.id, values);
        }
    }
    // What an operand can read: entries past 127 have no address, and an empty table
    // reads like a missing one (`sims-vm/src/program.rs`, `Program::constant`).
    let bcons: BTreeMap<u16, Vec<i16>> = bcons
        .into_iter()
        .filter_map(|(id, mut values)| {
            values.truncate(BCON_ADDRESSABLE);
            (!values.is_empty()).then_some((id, values))
        })
        .collect();
    let mut argless: BTreeSet<u16> = library_argless
        .iter()
        .copied()
        .filter(|id| !PRIVATE_TREES.contains(id) && library.get(id) == Some(&0))
        .collect();
    for c in vm_kept_bhavs(iff).chunks {
        if PRIVATE_TREES.contains(&c.id)
            && private.get(&c.id) == Some(&0)
            && let Ok(t) = lift_bhav(c.id, &c.label, iff.data(c))
            && t.kind != 4
        {
            argless.insert(c.id);
        }
    }
    LiveContext {
        callee_arities: Some(arities),
        local_bcons: Some(bcons),
        argless_callees: Some(argless),
        ..LiveContext::default()
    }
}

/// The dedented body lines of the one `tree ... { ... }` in lifted `.air` text.
pub(super) fn tree_body(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(head) = lines
        .iter()
        .position(|l| l.starts_with("tree ") && l.trim_end().ends_with('{'))
    else {
        return Vec::new();
    };
    let close = lines
        .iter()
        .rposition(|l| l.trim_end() == "}")
        .filter(|&i| i > head)
        .unwrap_or(lines.len());
    dedent(&lines[head + 1..close])
}

/// The tree whose `tree N "..."` header most recently precedes 1-based `line` of `air`.
pub(super) fn air_tree_at_line(air: &str, line: usize) -> Option<u16> {
    air.lines()
        .take(line)
        .filter_map(|l| l.strip_prefix("tree "))
        .filter_map(|rest| rest.split_whitespace().next()?.parse().ok())
        .last()
}

/// A tree identifier: the label in `snake_case` plus the ID, so it never collides with
/// a builtin, a helper, or another tree.
pub(super) fn unique_ident(label: &str, id: u16, used: &mut BTreeSet<String>) -> String {
    let base = snake_case_ident(label);
    let base = if base.starts_with("tree_") || base.len() > 40 {
        "tree".to_owned()
    } else {
        base
    };
    let mut ident = format!("{base}_{id}");
    while !used.insert(ident.clone()) {
        ident.push('_');
    }
    ident
}

fn metadata_ident(label: &str) -> Option<String> {
    let ident = snake_case_ident(label.trim_end_matches('\0'));
    if ident == "tree_" {
        return None;
    }
    let ident = match ident.as_str() {
        "true" | "false" | "if" | "match" | "self" | "sim" | "temp" | "stack_obj" => {
            format!("{ident}_")
        }
        _ => ident,
    };
    Some(ident)
}

/// [`metadata_ident`] as a const's SCREAMING_SNAKE name.
fn metadata_const(label: &str) -> Option<String> {
    metadata_ident(label).map(|i| screaming(&i))
}

/// The SCREAMING_SNAKE spelling of a snake_case or camelCase name (a const's name).
pub(super) fn screaming(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_uppercase());
    }
    out
}

/// A unique SCREAMING_SNAKE const name for metadata `label` (a sound's event name): the
/// name, or the name and `id` when another const has it.
pub(super) fn unique_metadata_const(
    label: &str,
    id: u16,
    used: &mut BTreeSet<String>,
) -> Option<String> {
    let mut ident = metadata_const(label)?;
    if !used.insert(ident.clone()) {
        ident.push_str(&format!("_{id}"));
        while !used.insert(ident.clone()) {
            ident.push('_');
        }
    }
    Some(ident)
}

pub(super) fn unique_metadata_ident(
    label: &str,
    id: u16,
    used: &mut BTreeSet<String>,
) -> Option<String> {
    let mut ident = metadata_ident(label)?;
    if !used.insert(ident.clone()) {
        ident.push_str(&format!("_{id}"));
        while !used.insert(ident.clone()) {
            ident.push('_');
        }
    }
    Some(ident)
}

pub(super) fn bcon_entries(iff: &Iff, id: u16, values: Vec<i16>) -> Vec<(String, i16)> {
    let str_labels = iff
        .get(b"STR#", id)
        .and_then(|c| StringTable::parse_chunk(iff.data(c), c.flags).ok());
    let trcn_labels = iff
        .get(b"TRCN", id)
        .and_then(|c| trcn_labels(iff.data(c), values.len()))
        .unwrap_or_default();
    let mut used: BTreeSet<String> = (0..values.len()).map(|i| format!("E{i}")).collect();
    values
        .into_iter()
        .enumerate()
        .map(|(i, value)| {
            let trcn = trcn_labels.get(i).and_then(|s| metadata_const(s));
            let name = trcn
                .or_else(|| metadata_const(str_labels.as_ref()?.get(i, 1)?))
                .filter(|ident| used.insert(ident.clone()))
                .unwrap_or_else(|| format!("E{i}"));
            (name, value)
        })
        .collect()
}

/// TRCN stores an ordered label and comment per BCON entry. Version 2 uses
/// length-prefixed strings. Earlier versions use padded C strings.
fn trcn_labels(data: &[u8], limit: usize) -> Option<Vec<String>> {
    fn string<'a>(data: &mut &'a [u8], version: u32, pad_even: bool) -> Option<&'a [u8]> {
        if version < 2 {
            let len = data.iter().position(|&b| b == 0)?;
            let padded = (len % 2 == 0) == pad_even;
            let (field, rest) = data.split_at_checked(len + 1 + usize::from(padded))?;
            *data = rest;
            return field.get(..len);
        }
        let mut len = 0u32;
        for shift in (0..=28).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            if shift == 28 && byte > 7 {
                return None;
            }
            len |= u32::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                let (field, rest) = data.split_at_checked(len as usize)?;
                *data = rest;
                return Some(field);
            }
        }
        None
    }

    let (header, mut data) = data.split_at_checked(16)?;
    let version = u32::from_le_bytes(header[4..8].try_into().ok()?);
    if header[..4] != [0; 4] || version > 2 {
        return None;
    }
    let count = u32::from_le_bytes(header[12..16].try_into().ok()?) as usize;
    let mut labels = Vec::new();
    for i in 0..count.min(limit) {
        data = data.get(8..)?; // flags, unknown
        let label = string(&mut data, version, i == 0 || version == 0)?;
        string(&mut data, version, true)?;
        if version > 0 {
            data = data.get(5..)?; // range flag and bounds
        }
        labels.push(sims_formats::strings::decode(label, 1));
    }
    Some(labels)
}

/// A tree's label as written (escaped by [`v2_string_literal`]): the whole label, since
/// Run Tree By Name compares all of it. One the compiler cannot store (a control
/// character, a character outside Windows-1252, more than 63 bytes) is cleaned and cut to
/// fit, and the tree is left unproven by its label.
pub(super) fn tree_label(label: &str) -> String {
    let fits = !label.chars().any(char::is_control)
        && sims_formats::far::encode_name(label).is_some_and(|b| b.len() <= 63);
    if fits {
        return label.to_owned();
    }
    let mut cleaned = clean_label(label);
    cleaned.truncate(63);
    cleaned
}

/// A chunk label as a v2 string body: printable ASCII only, quotes and backslashes dropped.
pub(super) fn clean_label(label: &str) -> String {
    let cleaned: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                ' '
            }
        })
        .filter(|&c| c != '"' && c != '\\')
        .collect();
    cleaned.trim().to_owned()
}

/// The `extern bcon library_consts` entry name for a non-private constant address.
pub(super) fn library_bcon_name(addr: u16) -> Option<String> {
    let (table, entry) = (addr >> 7, addr & 0x7F);
    match table {
        0..=63 => None,
        64..=127 => Some(format!("S{}_{entry}", 8192 + (table - 64))),
        128..=191 => Some(format!("G{}_{entry}", 256 + (table - 128))),
        // No table: the VM reads nothing there (`Program::constant`).
        _ => None,
    }
}

/// Whether a body reads mostly the Sim (`my.motive`, `my.person`, `my.person[temp]`) and
/// the object as the stack object (`stack.attr`), as interaction trees do. Only a Sim tree
/// names `my.person[temp[k]]` (`sim.person[temp[k]]`).
pub(super) fn prefers_sim_context(body: &[Stmt]) -> bool {
    let (mut sim, mut obj) = (0usize, 0usize);
    walk_stmts(body, &mut |s| {
        for op in stmt_operands(s) {
            if let OperandRef::Direct(o) = op {
                match (o.scope, o.index) {
                    // `my.id` is `sim` in one context and `self` in the other.
                    (3, 11) => {}
                    (1 | 14 | 16 | 18 | 30, _) => sim += 1,
                    (0 | 3, _) => obj += 1,
                    _ => {}
                }
            }
        }
    });
    sim > obj
}

// ---------------------------------------------------------------------------------------
// AST walking
// ---------------------------------------------------------------------------------------

/// The local `s` saves `stack_obj` into (`local[a] := stack_obj`).
pub(super) fn self_save_local(s: &Stmt) -> Option<i16> {
    match s {
        Stmt::Assign {
            lhs: OperandRef::Direct(Operand { scope: 25, index }),
            op: AssignOp::Set,
            rhs:
                OperandRef::Direct(Operand {
                    scope: 10,
                    index: 0,
                }),
            ..
        } => Some(*index),
        _ => None,
    }
}
