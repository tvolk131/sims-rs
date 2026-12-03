//! Head slot redraws and which primitives read no animator.

use super::*;

/// What a person's animator refresh does with its head slot (0x58dae5 to
/// 0x58dc55): at its taking itself off the lot when the house view drew
/// the person ([`Interpreter::take_self_off`]), and always at its
/// deselection (`Interpreter::deselect`), where the marker has just left
/// the slot. The refresh reads the
/// person's container entry at begin + 0x48 when there are more than two
/// (our slot 2, the head's attachment; it holds the marker over the
/// selected Sim, GUID 0x2F726FFF). Unless the entry names no bone (+0x20)
/// or its object (+0x10) is not found, it takes the object's graphic
/// (virtual function 0x2c; 0x4215c3 for an ordinary object, +0x120), sets
/// the graphic's transform to the bone's place in the person's frame
/// (0x5990e0, 0x462aab; the graphic's virtual functions 0xac, 0x64 with
/// 1 and 0xb8), sets the graphic's +0x100 to the person's motive 3
/// truncated (0x45d117 with 3, +0x798; 0x636128 is the C runtime's float
/// to integer), and calls the object's virtual function 0x78 with (0, 0),
/// which for an ordinary object (vtable 0x666d34) is 0x51d372, a bare
/// `ret 4`.
///
/// So for an ordinary object it writes only the graphic (the object's
/// animator, vtable 0x671d6c), which nothing the simulation keeps holds:
/// +0x108 (0x5867bf), read only by the graphic's own place (0x5867e6),
/// its transform and render node (0x585515), and +0x100, which only its
/// draw reads (0x58605d); 0xac (0x416a08) writes nothing. Verified by a
/// static sweep of the direct calls; besides the heap it touches only
/// the bone-name table (0x59875c), which the tick's tail fills with the
/// same name in the same tick. The animator's tick, which follows in the
/// same tick, makes the same calls on the same graphic in its tail
/// (0x58f908 to 0x58fa7f), but ends with the graphic's virtual function
/// 0x50 (0x585a46), the held object's own animator tick, whose skin
/// update can fire timed events (`crate::animator`). A person or a tile of a group
/// in the slot has another class (0x667378, 0x666c20), whose functions
/// there are not read, so it fails.
pub(crate) fn head_slot_redraw(world: &World, id: u16) -> Result<(), Trap> {
    let person = world.objects.get(&id).ok_or_else(missing)?;
    let Some(slot) = person.slots.get(2).filter(|slot| slot.object > 0) else {
        return Ok(());
    };
    let Some(held) = world.objects.get(&(slot.object as u16)) else {
        return Ok(());
    };
    if held.person.is_some() || held.multipart.is_some() {
        return Err(Trap::unsupported(format!(
            "person {id}'s animator refresh (0x58da12, at its taking itself off the lot or its \
             deselection) redraws {} {} in its head slot through that class's functions \
             (0x58dc08 to 0x58dc52), which are not read",
            if held.person.is_some() {
                "the person"
            } else {
                "the group tile"
            },
            slot.object
        )));
    }
    Ok(())
}

/// Whether a primitive reads nothing of any animator, so it may run while
/// an animator refresh is pending ([`Interpreter::take_self_off`]): Sleep,
/// Expression, Change Suit/Accessory on a suit (operand 1 = 1, which
/// writes person words 8 and 21 only), Set Motive Change, Set To Next,
/// Random Number, Idle For Input, Run Tree By Name, Play Sound Event and
/// Stop All Sounds.
///
/// Random Number reads and writes its operands through the same memory
/// reader as Expression (`Machine::resolve`) and draws from the lot's
/// stream; the refresh writes neither (it fails if it writes anything but
/// the animator and base layer, [`Interpreter::refresh_at_take_off`]).
///
/// Run Tree By Name's handler (0x44ba26) looks the name up (0x4021f2) and
/// either runs the tree at once (0x4749b5) or pushes it, wakes the running
/// object (0x452b98, 0x44574b) and, for a person, counts the use (virtual
/// function 0x34, 0x45e59b: the action's icon +0xa54, the use list +0xb00
/// and the target's +0xc6). None of that reads an animator. The tree it
/// runs is checked one primitive at a time like any other, since a run at
/// once keeps the pending refresh (`Machine::interpreter`, `Interpreter::machine`).
///
/// Idle For Input reads the person's words, motives and queue, the
/// frame's parameter and the lot's zoning (0x45d7c0; the parameter
/// through 0x47518b; 0x40745f, 0x41ed43, 0x45f77b). The check and cancellation
/// trees it runs (0x45dc74, 0x45dcc8) are checked one primitive at a
/// time, as is the tree it pushes. Making the action the running one
/// (0x45e6cd) works the person's footprint out again when person word 73
/// is set (0x45e756, 0x433d16); that goes through 0x43519f, which calls
/// only the RTTI cast (0x635abe) and 0x4351ef, and that reads person
/// words (+0x614, +0x634). The
/// virtual call at 0x4353c9 belongs to the separate routine 0x4352e8.
///
/// Play Sound Event (0x452822) looks the sound's name up in the running
/// code's files and hands the name and an object's ID to the sound manager
/// (0x57a54c); Stop All Sounds (0x45253a) hands it an ID. The sound
/// manager is presentation: where it places a sound is worked out from
/// the screen when it mixes ([`crate::sounds`]). As it is handed the
/// sound it reads only the object's position (0x570dc9) and person words
/// 2 to 18, 58, 65 and 74, motive 3, the room's score and the lot's clock
/// (0x570e61), none of which the refresh writes (0x57a54c, 0x573338,
/// 0x573617; Stop All Sounds 0x57a6fb reads no object). Verified by a
/// static sweep of the direct calls.
pub(crate) fn reads_no_animator(opcode: u16, operands: &[u8; 8]) -> bool {
    match opcode {
        0 | 2 | 8 | 17 | 23 | 28 | 29 | 31 | 48 => true,
        6 => operands[1] == 1,
        _ => false,
    }
}
