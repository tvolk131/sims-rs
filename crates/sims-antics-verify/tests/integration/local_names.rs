//! Slot-agnostic primitive events under the behavioral relation (Wave 10C-1): a
//! built-in primitive's event records the locals its renamable operands name by value
//! and by which operands share a written slot, not by slot number, so two trees that
//! keep a primitive's local in different slots can be proved equal even where the whole
//! tree may not be renamed. Each rule has cases it proves and adversarial cases it must
//! not. Every tree here is synthetic.

use crate::equiv_helpers::{
    assert_equivalent, assert_not_equivalent, behavioral, budget_from, expr, live_with, prim, tree,
};
use sims_antics::ir::BhavChunk;
use sims_antics_verify::{EquivOptions, LiveOptions, check_bhav_equivalent};
use sims_formats::behavior::Instruction;

const T: u8 = 0xFE;
const F: u8 = 0xFF;

// Expression scopes and operators.
const LIT: u8 = 7;
const PARAM: u8 = 9;
const LOCAL: u8 = 25;
const TEMP: u8 = 8;
const EQ: u8 = 2;
const ADD: u8 = 3;
const SET: u8 = 5;

/// A Dialog (36) with no string table the checker knows: its text may name any local
/// (`$Local:N`), so the whole tree may not be renamed, and the event observes every
/// local by number.
fn dialog(next: u8) -> Instruction {
    prim(36, [0, 0, 1, 0, 0, 0, 0, 0], next, next)
}

/// Animate Sim (44) of clip 1 that stores its event in `local[slot]` (flag 0x20) on its
/// false branch.
fn animate(slot: u8, on_true: u8, on_false: u8) -> Instruction {
    prim(44, [1, 0, slot, 0, 3, 0x20, 0, 0], on_true, on_false)
}

/// Random Number (8) of the range `range` into `local[dst]`.
fn random_into(dst: i16, range: i16, next: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&dst.to_le_bytes());
    ops[2..4].copy_from_slice(&u16::from(LOCAL).to_le_bytes());
    ops[4..6].copy_from_slice(&range.to_le_bytes());
    ops[6..8].copy_from_slice(&u16::from(LIT).to_le_bytes());
    prim(8, ops, next, F)
}

/// Get Direction To (12) into `local[dst]`, from the object in `local[from]`.
fn direction(dst: i16, from: i16, next: u8) -> Instruction {
    let mut ops = [0u8; 8];
    ops[0..2].copy_from_slice(&dst.to_le_bytes());
    ops[2..4].copy_from_slice(&u16::from(LOCAL).to_le_bytes());
    ops[4] = 1;
    ops[5] = LOCAL;
    ops[6..8].copy_from_slice(&from.to_le_bytes());
    prim(12, ops, next, F)
}

/// Shows a dialog, clears `local[event]`, then animates, storing the event there, and on
/// the false branch alters the budget by `local[read]`; the true branch returns.
fn dialog_then_event(locals: u16, event: u8, read: i16) -> BhavChunk {
    tree(
        4096,
        1,
        locals,
        vec![
            dialog(1),
            expr((LOCAL, i16::from(event)), SET, (LIT, 0), 2, 2),
            animate(event, T, 3),
            prim(25, budget_from(read), T, F),
        ],
    )
}

/// The dialog keeps the tree from being renamed as a whole, so before this wave the
/// event local's slot number decided the comparison. Now it is proved in any slot, and
/// strict mode, which observes frame storage, still tells the slots apart.
#[test]
fn an_event_local_in_another_slot_is_proved_where_the_tree_may_not_be_renamed() {
    let a = dialog_then_event(3, 0, 0);
    for slot in [1u8, 2] {
        let b = dialog_then_event(3, slot, i16::from(slot));
        assert_equivalent(&live_with(&a, &b, &behavioral()));
        assert_not_equivalent(&live_with(&a, &b, &LiveOptions::default()));
    }
}

/// Adversarial: B reads a local other than the one its event went to: a slot it never
/// wrote, which holds whatever an earlier frame left there.
#[test]
fn reading_a_slot_the_event_did_not_go_to_is_not_proved() {
    let a = dialog_then_event(3, 0, 0);
    for (event, read) in [(1, 0), (1, 2), (0, 1)] {
        let b = dialog_then_event(3, event, read);
        assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    }
}

/// Adversarial: the event's true branch leaves the slot as it was, so reading it there
/// reads what an earlier frame left in that slot, which depends on the slot.
#[test]
fn a_slot_the_event_may_leave_unwritten_keeps_its_number() {
    let side = |slot: u8| {
        tree(
            4096,
            1,
            3,
            vec![
                dialog(1),
                animate(slot, 2, 2),
                prim(25, budget_from(i16::from(slot)), T, F),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(0), &side(1), &behavioral()));
}

/// Adversarial: text formatting after the event may read the slot by number, so the
/// dialog that follows the write observes which slot the event went to.
#[test]
fn a_dialog_after_the_write_observes_the_slot() {
    let side = |slot: u8| {
        tree(
            4096,
            1,
            3,
            vec![
                expr((LOCAL, 0), SET, (LIT, 1), 1, 1),
                expr((LOCAL, 1), SET, (LIT, 2), 2, 2),
                animate(slot, T, 3),
                dialog(T),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(0), &side(1), &behavioral()));
}

/// Adversarial: an event local outside the frame. The VM reaches past the frame by an
/// amount the slot decides, so the number is kept, whether the other side's slot is
/// outside the frame too or inside its own.
#[test]
fn an_event_local_outside_the_frame_keeps_its_number() {
    let side = |locals: u16, slot: u8| {
        tree(
            4096,
            1,
            locals,
            vec![
                dialog(1),
                animate(slot, T, 2),
                // Alter Budget by `param[0]`.
                prim(25, [1, 0, 0, 0, 0, 0, 0, 0], T, F),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(1, 1), &side(1, 2), &behavioral()));
    assert_not_equivalent(&live_with(&side(2, 1), &side(1, 1), &behavioral()));
    // Inside the frame, any slot will do.
    assert_equivalent(&live_with(&side(2, 0), &side(2, 1), &behavioral()));
}

/// Two draws into two slots, then the budget alters by one of them: B swaps the slots
/// and reads the swapped one, so it alters by the same draw. Reading the other slot
/// alters by the other draw.
#[test]
fn swapped_draws_are_proved_only_when_the_same_draw_is_read() {
    let side = |first: i16, second: i16, read: i16| {
        tree(
            4096,
            1,
            2,
            vec![
                dialog(1),
                random_into(first, 10, 2),
                random_into(second, 20, 3),
                prim(25, budget_from(read), T, F),
            ],
        )
    };
    let a = side(0, 1, 0);
    assert_equivalent(&live_with(&a, &side(1, 0, 1), &behavioral()));
    assert_not_equivalent(&live_with(&a, &side(1, 0, 0), &behavioral()));
    assert_not_equivalent(&live_with(&a, &side(0, 1, 1), &behavioral()));
}

/// Adversarial: within one node, A's destination is the slot it reads the object from
/// and B's is another slot holding the same object. The event records which operands
/// share a written slot, so the two are not equated.
#[test]
fn a_destination_that_aliases_a_read_operand_is_not_equated_with_one_that_does_not() {
    let side = |dst: i16| {
        tree(
            4096,
            1,
            2,
            vec![
                dialog(1),
                expr((LOCAL, 0), SET, (PARAM, 0), 2, 2),
                expr((LOCAL, 1), SET, (PARAM, 0), 3, 3),
                direction(dst, 0, 4),
                prim(25, budget_from(dst), T, F),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(0), &side(1), &behavioral()));
    // The same aliasing on both sides, in other slots, is the same event.
    let moved = tree(
        4096,
        1,
        2,
        vec![
            dialog(1),
            expr((LOCAL, 1), SET, (PARAM, 0), 2, 2),
            expr((LOCAL, 0), SET, (PARAM, 0), 3, 3),
            direction(1, 1, 4),
            prim(25, budget_from(1), T, F),
        ],
    );
    assert_equivalent(&live_with(&side(0), &moved, &behavioral()));
}

/// A loop with no bound the checker can see: clear `local[event]`, then animate until
/// the event is `param[0]`, counting in `local[counter]` and storing each event in
/// `local[event]`. Path
/// enumeration cannot finish it, so it is proved (or not) by the cut-point bisimulation,
/// whose classes now follow the event's value into whichever slot holds it.
fn event_loop(counter: i16, event: u8, test: i16) -> BhavChunk {
    tree(
        4096,
        1,
        3,
        vec![
            dialog(1),
            expr((LOCAL, counter), SET, (LIT, 0), 2, 2),
            expr((LOCAL, i16::from(event)), SET, (LIT, 0), 3, 3),
            animate(event, 3, 4),
            expr((LOCAL, test), EQ, (PARAM, 0), T, 5),
            expr((LOCAL, counter), ADD, (LIT, 1), 3, 3),
        ],
    )
}

#[test]
fn a_loop_carried_event_local_in_another_slot_is_proved() {
    let a = event_loop(0, 1, 1);
    assert_equivalent(&live_with(&a, &event_loop(0, 2, 2), &behavioral()));
    assert_equivalent(&live_with(&a, &event_loop(2, 0, 0), &behavioral()));
}

/// Adversarial: B tests a slot other than the one its loop stores events in (the
/// counter, or a slot it never writes), so the loops exit at different times.
#[test]
fn a_loop_testing_a_slot_other_than_the_event_is_not_proved() {
    let a = event_loop(0, 1, 1);
    for (counter, event, test) in [(0, 2, 0), (0, 2, 1), (2, 0, 1)] {
        let b = event_loop(counter, event, test);
        assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    }
}

/// Set To Next (31) in mode 6, with flag 0x80 and a cursor in `local[cursor]` when
/// `cursor` is given.
fn set_to_next_mode6(cursor: Option<u8>, next: u8) -> Instruction {
    let ops = match cursor {
        Some(slot) => [0, 0, 0, 0, 0x86, LOCAL, 0, slot],
        None => [0, 0, 0, 0, 6, 0, 0, 0],
    };
    prim(31, ops, next, F)
}

/// Adversarial: Set To Next mode 6 compares against word 0 of frame storage, which in a
/// frame with no parameters is `local[0]` (`set_to_next.rs`). The frame-use table lists
/// only `param[0]`, so the event must record `local[0]` itself: trees that differ in it
/// are not equal, in either relation.
#[test]
fn set_to_next_mode_6_reads_local_0_in_a_frame_with_no_parameters() {
    let side = |value: i16| {
        tree(
            4096,
            0,
            1,
            vec![
                expr((LOCAL, 0), SET, (LIT, value), 1, 1),
                set_to_next_mode6(None, T),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(1), &side(2), &behavioral()));
    assert_not_equivalent(&live_with(&side(1), &side(2), &LiveOptions::default()));
    assert_equivalent(&live_with(&side(1), &side(1), &behavioral()));
}

/// Adversarial: there, a cursor in `local[0]` is also the word mode 6 compares against,
/// so it keeps its number against a cursor in another slot that holds the same value.
#[test]
fn a_set_to_next_cursor_in_word_0_keeps_its_number() {
    let side = |cursor: u8| {
        tree(
            4096,
            0,
            2,
            vec![
                expr((LOCAL, 0), SET, (LIT, 5), 1, 1),
                expr((LOCAL, 1), SET, (LIT, 5), 2, 2),
                set_to_next_mode6(Some(cursor), 3),
                prim(25, budget_from(i16::from(cursor)), T, F),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(0), &side(1), &behavioral()));
}

/// Special Effect (35) on the stack object with flags `0x09` (shown, forced) and caption
/// `caption` (1-based in the tree's caption table; 0 is none).
fn special_effect(caption: u8, next: u8) -> Instruction {
    prim(35, [1, 0, 0, 0, 0x09, caption, 0, 0], next, next)
}

/// Adversarial: a caption is formatted text, whose `$Local` tokens may read any local by
/// number (`special_effect.rs`, `caption`), though the frame-use table lists only the
/// duration. So an event local in another slot is observed there, and renaming the whole
/// tree may not move the locals the caption reads. Without a caption, both are proved.
#[test]
fn a_special_effect_caption_reads_every_local_by_number() {
    let event_into = |slot: u8, caption: u8| {
        tree(
            4096,
            1,
            2,
            vec![
                expr((LOCAL, 0), SET, (LIT, 1), 1, 1),
                expr((LOCAL, 1), SET, (LIT, 2), 2, 2),
                animate(slot, 3, 3),
                special_effect(caption, T),
            ],
        )
    };
    let (a, b) = (event_into(0, 1), event_into(1, 1));
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    let (a, b) = (event_into(0, 0), event_into(1, 0));
    assert_equivalent(&live_with(&a, &b, &behavioral()));
    // The whole tree renamed: `local[0]` and `local[1]` swap.
    let set_then_effect = |slot: i16, caption: u8| {
        tree(
            4096,
            1,
            2,
            vec![
                expr((LOCAL, slot), SET, (LIT, 7), 1, 1),
                expr((LOCAL, 1 - slot), SET, (LIT, 3), 2, 2),
                special_effect(caption, T),
            ],
        )
    };
    let (a, b) = (set_then_effect(0, 1), set_then_effect(1, 1));
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    let (a, b) = (set_then_effect(0, 0), set_then_effect(1, 0));
    assert_equivalent(&live_with(&a, &b, &behavioral()));
}

/// Adversarial: renaming the whole tree's locals follows the operands that name them,
/// and in a frame with no parameters Set To Next mode 6 reads `local[0]` with no operand
/// naming it. So swapping `local[0]` and `local[1]` changes what it compares against.
#[test]
fn whole_tree_renaming_keeps_word_0_for_set_to_next_mode_6() {
    let side = |slot: i16| {
        tree(
            4096,
            0,
            2,
            vec![
                expr((LOCAL, slot), SET, (LIT, 1), 1, 1),
                expr((LOCAL, 1 - slot), SET, (LIT, 2), 2, 2),
                set_to_next_mode6(None, T),
            ],
        )
    };
    assert_not_equivalent(&live_with(&side(0), &side(1), &behavioral()));
    assert_equivalent(&live_with(&side(0), &side(0), &behavioral()));
}

/// Sleep (0) for the ticks in `param[param]`.
fn sleep(param: u8, next: u8) -> Instruction {
    prim(0, [param, 0, 0, 0, 0, 0, 0, 0], next, next)
}

/// Set To Next (31) object of any type, from the cursor in `local[slot]` (flag 0x80),
/// returning true when it finds one. It sets the scratch-pointer state first, so both
/// sides leave the same one.
fn next_from(slot: u8) -> Instruction {
    prim(31, [0, 0, 0, 0, 0x80, LOCAL, 0, slot], T, F)
}

/// Copies `param[0]` into `local[slot]` before Sleep (and again after it, with
/// `again`), then scans from that cursor.
fn copy_around_sleep(slot: i16, again: bool) -> BhavChunk {
    let copy = |next: u8| expr((LOCAL, slot), SET, (PARAM, 0), next, next);
    let mut nodes = vec![dialog(1), copy(2), sleep(1, 3)];
    if again {
        nodes.push(copy(4));
    }
    nodes.push(next_from(slot as u8));
    tree(4096, 2, 2, nodes)
}

/// Adversarial: while a frame waits at Sleep, Notify Stack Object out of Idle clears its
/// `param[0]` and a wake stores the time left there (`notify.rs`, `memory.rs`), whichever
/// parameter the Sleep names. So `param[0]` copied before the Sleep is not `param[0]`
/// copied after it, in the same slot or another. The same copy in another slot is proved.
#[test]
fn a_sleep_may_change_param_0_whichever_parameter_it_names() {
    let a = copy_around_sleep(0, false);
    for slot in [0, 1] {
        let b = copy_around_sleep(slot, true);
        for opts in [behavioral(), LiveOptions::default()] {
            assert_not_equivalent(&live_with(&a, &b, &opts));
        }
        assert_not_equivalent(&check_bhav_equivalent(&a, &b, &EquivOptions::default()));
    }
    assert_equivalent(&live_with(&a, &copy_around_sleep(1, false), &behavioral()));
}

/// Special Effect (35) with no caption, its duration in `local[slot]` (flag 0x20).
fn effect_for_local(slot: u8, next: u8) -> Instruction {
    prim(35, [slot, 0, 0, 0, 0x29, 0, 0, 0], next, next)
}

/// Behavioral options for a tree known not to be an object's `Main`.
fn not_main() -> LiveOptions {
    LiveOptions {
        allow_locals_from_zero: true,
        ..behavioral()
    }
}

/// Adversarial: an object's `Main` with no parameters may have `local[0]` written by
/// the Create New Object Instance that made the object (flags 0x02 or 0x10), after its
/// first turn, so while it waits at its first yield (`factory.rs`, `create.rs`). Special
/// Effect reads its duration after it yields, so a duration in `local[0]` is not one in
/// `local[1]` that held the same value. In a tree known not to be `Main`, it is.
#[test]
fn a_main_tree_s_local_0_may_change_at_a_yield() {
    let duration_in = |slot: u8| {
        tree(
            4096,
            0,
            2,
            vec![
                expr((LOCAL, 0), SET, (LIT, 0), 1, 1),
                expr((LOCAL, 1), SET, (LIT, 0), 2, 2),
                effect_for_local(slot, T),
            ],
        )
    };
    let (a, b) = (duration_in(0), duration_in(1));
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    assert_equivalent(&live_with(&a, &b, &not_main()));
}

/// Adversarial: likewise, a copy of a `Main` tree's `local[0]` made before a yield is
/// not one made after it, in either relation. In a tree known not to be `Main`, it is.
#[test]
fn a_copy_of_a_main_tree_s_local_0_depends_on_the_yield() {
    let side = |again: bool| {
        let copy = |next: u8| expr((LOCAL, 1), SET, (LOCAL, 0), next, next);
        let mut nodes = vec![
            expr((LOCAL, 0), SET, (LIT, 3), 1, 1),
            copy(2),
            special_effect(0, 3),
        ];
        if again {
            nodes.push(copy(4));
        }
        nodes.push(next_from(1));
        tree(4096, 0, 2, nodes)
    };
    let (a, b) = (side(false), side(true));
    // Strict mode ignores `allow_locals_from_zero`.
    let strict_not_main = LiveOptions {
        allow_locals_from_zero: true,
        ..LiveOptions::default()
    };
    for opts in [behavioral(), LiveOptions::default(), strict_not_main] {
        assert_not_equivalent(&live_with(&a, &b, &opts));
    }
    // The lockstep checker cannot tell `Main` apart, so it never proves it.
    assert_not_equivalent(&check_bhav_equivalent(&a, &b, &EquivOptions::default()));
    assert_equivalent(&live_with(&a, &b, &not_main()));
}

/// Adversarial: before an object's `Main` first runs, while its Init and other objects
/// run, Notify Stack Object out of Idle may look at its node 0 (`notify.rs`). At a Sleep
/// it writes `param[0]`, or faults with no parameter; at anything else it does nothing.
/// So a tree that may be `Main` and starts at a Sleep is not one that starts with a
/// comparison and then sleeps.
#[test]
fn a_main_tree_starting_at_a_sleep_is_not_one_that_starts_elsewhere() {
    let side = |compare_first: bool| {
        let mut nodes = Vec::new();
        if compare_first {
            nodes.push(expr((LIT, 1), EQ, (LIT, 1), 1, 1));
        }
        let next = nodes.len() as u8 + 1;
        nodes.extend([sleep(0, next), dialog(T)]);
        tree(4096, 0, 1, nodes)
    };
    let (a, b) = (side(false), side(true));
    let quiet = |opts: LiveOptions| LiveOptions {
        observe_scratch_pointer: false,
        observe_fault_scratch_pointer: false,
        ..opts
    };
    for opts in [behavioral(), LiveOptions::default()] {
        assert_not_equivalent(&live_with(&a, &b, &quiet(opts)));
    }
    assert_not_equivalent(&check_bhav_equivalent(&a, &b, &EquivOptions::default()));
}

/// Adversarial: in a tree that may be an object's `Main`, a value kept in `local[0]`
/// across a yield may be replaced by Create New Object Instance (`factory.rs`,
/// `create.rs`), so it is not one kept in another local. Two cases: an event local in
/// slot 0 against one in slot 3, which this checker cannot prove (`local[0]` may hold
/// Create's word if the event does not come), and a constant set in `local[0]` before
/// the Animate and read after it, which is a counterexample: Create's word replaces the
/// constant. Known not to be `Main`, both are proved.
#[test]
fn a_main_tree_s_event_local_0_is_not_another_slot() {
    let event_into = |slot: u8| {
        tree(
            4096,
            0,
            4,
            vec![
                animate(slot, T, 1),
                expr((TEMP, 0), SET, (LOCAL, i16::from(slot)), T, T),
            ],
        )
    };
    let (a, b) = (event_into(0), event_into(3));
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    assert_equivalent(&live_with(&a, &b, &not_main()));

    // local[x] := 7; animate(local: y); on the event temp[0] := local[y] + local[x].
    let body = |x: i16, y: u8| {
        tree(
            4096,
            0,
            3,
            vec![
                expr((LOCAL, x), SET, (LIT, 7), 1, 1),
                animate(y, T, 2),
                expr((TEMP, 0), SET, (LOCAL, i16::from(y)), 3, 3),
                expr((TEMP, 0), ADD, (LOCAL, x), T, T),
            ],
        )
    };
    let (a, b) = (body(0, 1), body(2, 0));
    assert_not_equivalent(&live_with(&a, &b, &behavioral()));
    assert_equivalent(&live_with(&a, &b, &not_main()));
}
