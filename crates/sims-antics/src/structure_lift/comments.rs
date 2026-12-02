//! Comment previews and the symbol notes annotating lifted instructions.

use super::*;

const MAX_COMMENT_PREVIEW_CHARS: usize = 48;

fn sanitize_comment_preview(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut truncated = false;
    for (count, ch) in s.chars().enumerate() {
        if count >= max_chars {
            truncated = true;
            break;
        }
        match ch {
            '\n' | '\r' | '\t' => out.push(' '),
            '"' => out.push_str("\\\""),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    if truncated {
        out.push_str("...");
    }
    out
}

fn canonical_motive_name(index: i16) -> Option<&'static str> {
    match index {
        3 => Some("Mood"),
        5 => Some("Energy"),
        6 => Some("Comfort"),
        7 => Some("Hunger"),
        8 => Some("Hygiene"),
        9 => Some("Bladder"),
        11 => Some("Alertness"),
        13 => Some("Room"),
        14 => Some("Social"),
        15 => Some("Fun"),
        _ => None,
    }
}

fn canonical_person_field_name(index: i16) -> Option<&'static str> {
    match index {
        0 => Some("Posture"),
        2 => Some("Nice"),
        3 => Some("Active"),
        5 => Some("Playful"),
        6 => Some("Outgoing"),
        7 => Some("Neat"),
        8 => Some("BodySuit"),
        10 => Some("Cooking"),
        11 => Some("Charisma"),
        12 => Some("Mechanical"),
        15 => Some("Creativity"),
        17 => Some("Body"),
        18 => Some("Logic"),
        21 => Some("SuitVariant"),
        22 => Some("LeftHand"),
        23 => Some("RightHand"),
        30 => Some("Censor"),
        31 => Some("NeighborId"),
        32 => Some("IsVisitor"),
        33 => Some("Priority"),
        34 => Some("PetsOutside"),
        36 => Some("Autonomy"),
        41 => Some("HeadTarget"),
        56 => Some("JobType"),
        57 => Some("JobLevel"),
        58 => Some("Age"),
        60 => Some("SkinColor"),
        61 => Some("FamilyId"),
        65 => Some("PersonKind"),
        67 => Some("HomeLot"),
        70 => Some("Zodiac"),
        77 => Some("DateFlag"),
        81 => Some("FameLevel"),
        _ => None,
    }
}

fn canonical_object_data_name(index: i16) -> Option<&'static str> {
    match index {
        0 => Some("Graphic"),
        1 => Some("Direction"),
        2 => Some("ContainerId"),
        3 => Some("SlotNumber"),
        8 => Some("Flags"),
        11 => Some("ObjectId"),
        20 => Some("ChosenAction"),
        25 => Some("Lockout"),
        29 => Some("Room"),
        31 => Some("PrepScore"),
        32 => Some("CookScore"),
        40 => Some("Flags2"),
        59 => Some("Category"),
        _ => None,
    }
}

fn push_unique_note(notes: &mut Vec<String>, note: String) {
    if !note.is_empty() && !notes.contains(&note) {
        notes.push(note);
    }
}

fn annotate_operand_note(
    scope: u8,
    index: i16,
    symbols: Option<&LiftSymbols>,
    notes: &mut Vec<String>,
) {
    match scope {
        14 | 15 => {
            if let Some(name) = canonical_motive_name(index) {
                push_unique_note(notes, name.to_owned());
            }
        }
        18 | 19 => {
            if let Some(name) = canonical_person_field_name(index) {
                push_unique_note(notes, name.to_owned());
            }
        }
        3 | 4 => {
            if let Some(name) = canonical_object_data_name(index) {
                push_unique_note(notes, name.to_owned());
            }
        }
        26 => {
            let Some(syms) = symbols else {
                return;
            };
            let raw = index as u16;
            let table = raw >> 7;
            let entry = usize::from(raw & 127);
            if table < 64
                && let Some((label, values)) = syms.bcons.get(&(4096 + table))
                && let Some(&val) = values.get(entry)
            {
                let note = if label.is_empty() {
                    format!("bcon[{table}:{entry}] = {val}")
                } else {
                    format!(
                        "bcon[{table}:{entry}] = {val} (\"{}\")",
                        sanitize_comment_preview(label, 32)
                    )
                };
                push_unique_note(notes, note);
            }
        }
        _ => {}
    }
}

fn lookup_str_preview(symbols: &LiftSymbols, table: u16, one_based: usize) -> Option<String> {
    let idx = one_based.checked_sub(1)?;
    let text = symbols.strings.get(&table)?.get(idx)?;
    if text.is_empty() {
        return None;
    }
    Some(format!(
        "\"{}\"",
        sanitize_comment_preview(text, MAX_COMMENT_PREVIEW_CHARS)
    ))
}

/// Builds an optional single-line trailing comment (without leading `// `) for `ins`.
pub(crate) fn instruction_comment(
    ins: &Instruction,
    symbols: Option<&LiftSymbols>,
) -> Option<String> {
    let ops = &ins.operands;
    let mut notes = Vec::new();
    match ins.opcode {
        2 => {
            annotate_operand_note(ops[6], word_i16(ops, 0), symbols, &mut notes);
            annotate_operand_note(ops[7], word_i16(ops, 2), symbols, &mut notes);
        }
        8 => {
            let dst_scope = word_u16(ops, 2);
            if dst_scope <= 255 {
                annotate_operand_note(dst_scope as u8, word_i16(ops, 0), symbols, &mut notes);
            }
            let rng_scope = word_u16(ops, 6);
            if rng_scope <= 255 {
                annotate_operand_note(rng_scope as u8, word_i16(ops, 4), symbols, &mut notes);
            }
        }
        11 => {
            if ops[2] & 1 != 0 {
                annotate_operand_note(ops[3], word_i16(ops, 4), symbols, &mut notes);
            }
        }
        12 => {
            let dst_scope = word_u16(ops, 2);
            if dst_scope <= 255 {
                annotate_operand_note(dst_scope as u8, word_i16(ops, 0), symbols, &mut notes);
            }
            if ops[4] & 1 != 0 {
                annotate_operand_note(ops[5], word_i16(ops, 6), symbols, &mut notes);
            }
        }
        14 => {
            if ops[6] & 8 != 0 {
                let scope = word_u16(ops, 4);
                if scope <= 255 {
                    annotate_operand_note(scope as u8, word_i16(ops, 2), symbols, &mut notes);
                }
            }
        }
        15 => {
            let scope = word_i16(ops, 2);
            if (0..=255).contains(&scope) {
                annotate_operand_note(scope as u8, word_i16(ops, 0), symbols, &mut notes);
            }
        }
        21 => {
            if let Some(syms) = symbols
                && let Some(preview) =
                    lookup_str_preview(syms, word_u16(ops, 0), usize::from(word_u16(ops, 2)))
            {
                push_unique_note(&mut notes, preview);
            }
        }
        25 => {
            let scope = match ops[0] {
                0 => 7,
                1 => 9,
                2 => 25,
                _ => ops[1],
            };
            annotate_operand_note(scope, word_i16(ops, 2), symbols, &mut notes);
        }
        26 => {
            annotate_operand_note(ops[4], word_i16(ops, 6), symbols, &mut notes);
        }
        28 => {
            if ops[2] & 1 == 0
                && let Some(syms) = symbols
                && let Some(preview) =
                    lookup_str_preview(syms, word_u16(ops, 0), usize::from(ops[4]))
            {
                push_unique_note(&mut notes, preview);
            }
        }
        29 => {
            if ops[3] & 1 == 0 {
                if let Some(name) = canonical_motive_name(i16::from(ops[2])) {
                    push_unique_note(&mut notes, name.to_owned());
                }
                annotate_operand_note(ops[0], word_i16(ops, 4), symbols, &mut notes);
                annotate_operand_note(ops[1], word_i16(ops, 6), symbols, &mut notes);
            }
        }
        31 => {
            if ops[4] & 0x80 != 0 {
                annotate_operand_note(ops[5], i16::from(ops[7]), symbols, &mut notes);
            }
        }
        32 => {
            annotate_operand_note(ops[6], word_i16(ops, 4), symbols, &mut notes);
        }
        34 => {
            if ops[0] <= 2 {
                annotate_operand_note(ops[1], word_i16(ops, 2), symbols, &mut notes);
            }
        }
        36 => {
            if let Some(syms) = symbols {
                if let Some(preview) = lookup_str_preview(syms, 301, usize::from(ops[2])) {
                    push_unique_note(&mut notes, preview);
                } else if let Some(preview) = lookup_str_preview(syms, 301, usize::from(ops[6])) {
                    push_unique_note(&mut notes, preview);
                }
            }
        }
        37 => {
            if ops[0] == 1 {
                annotate_operand_note(ops[1], word_i16(ops, 2), symbols, &mut notes);
            }
        }
        50 => {
            if let Some(syms) = symbols
                && let Some(preview) =
                    lookup_str_preview(syms, word_u16(ops, 0), usize::from(ops[4]))
            {
                push_unique_note(&mut notes, preview);
            }
        }
        id if (4096..=8191).contains(&id) => {
            if let Some(syms) = symbols
                && let Some(label) = syms.bhav_labels.get(&id)
                && !label.is_empty()
            {
                push_unique_note(
                    &mut notes,
                    format!("\"{}\"", sanitize_comment_preview(label, 48)),
                );
            }
        }
        _ => {}
    }
    if notes.is_empty() {
        None
    } else {
        Some(notes.join(", "))
    }
}
