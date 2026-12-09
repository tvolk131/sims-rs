//! The table of primitive builtins (`PRIM_BUILTINS`, `OP_BUILTINS`) and builtin-name lookups.

use super::*;

/// Built-in v2 call names a standalone `#[bhav] fn` identifier may not shadow.
pub(super) const BUILTIN_CALL_NAMES: &[&str] = &[
    "sleep",
    "idle",
    "play_sound",
    "stop_all_sounds",
    "debit_funds",
    "credit_funds",
    "destroy_self",
    "set_graphic",
    "set_motive_change",
    "clear_motive_changes",
    "random",
    "can_afford",
    "find_best_object",
    "objects_of",
    "Some",
    "None",
];

/// Argless low-level opcodes exposed as `name()`; each lowers to `op 0xNNNN (0, ..., 0)` and
/// leaves `stack_obj` exactly as the primitive does (so `gosub_found_action()` sees
/// `find_best_interaction()`'s pick).
pub(super) const OP_BUILTINS: &[(&str, u16)] = &[
    ("find_best_interaction", 0x0003),
    ("grab", 0x0004),
    ("drop", 0x0005),
    ("gosub_found_action", 0x001E),
    ("notify_out_of_idle", 0x0031),
];

/// Bitflags key of `self.flags`: an untyped bitfield that accepts any `bitflags` value.
pub(super) const ANY_BITFLAGS: &str = "builtin::AnyFlags";

/// The person-data word behind `sim.personality.<trait>` (the same words the character file
/// stores the five personality traits in).
pub(super) fn personality_trait(span: Span, name: &str) -> Result<u8> {
    match name {
        "nice" => Ok(2),
        "active" => Ok(3),
        "playful" => Ok(5),
        "outgoing" => Ok(6),
        "neat" => Ok(7),
        other => Err(Error::at(
            span,
            format!(
                "unknown personality trait '{other}' (expected nice, active, playful, outgoing, or neat)"
            ),
        )),
    }
}

/// Implicit-target mutation effect of a primitive builtin on the frame's `me` object and/or
/// current `stack_obj` cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimSelfEffect {
    None,
    MutatesMe,
    MutatesStackObj,
    MutatesBoth,
}

/// Implicit-target mutation effect of a primitive builtin (used by both lowering's `&self`
/// enforcement and the lifter's `&self` / `&mut self` receiver inference).
pub fn prim_self_effect(name: &str) -> PrimSelfEffect {
    match name {
        "snap" | "grab" | "drop_onto" | "burn" | "gosub_found_action" | "run_tree_by_name" => {
            PrimSelfEffect::MutatesBoth
        }
        "drop" | "find_location" | "change_suit" | "manage_inventory" => PrimSelfEffect::MutatesMe,
        "notify_out_of_idle" => PrimSelfEffect::MutatesStackObj,
        _ => PrimSelfEffect::None,
    }
}

/// Builtins added after user helpers could already use these names: a user `fn`, `#[bhav] fn`, or
/// `extern` with the same name takes precedence.
pub(super) fn is_prim_builtin_name(name: &str) -> bool {
    OP_BUILTINS.iter().any(|(n, _)| *n == name)
        || matches!(
            name,
            "breakpoint"
                | "inc_lt"
                | "dec_gt"
                | "set_dynamic_sprite"
                | "generic_call"
                | "remove_object"
                | "refresh"
                | "action_label"
                | "show_string"
                | "burn"
                | "look_towards"
                | "drop_onto"
                | "make_new_character"
                | "is_using_stack_obj"
                | "take_interface_events"
                | "release_interface_events"
        )
}
