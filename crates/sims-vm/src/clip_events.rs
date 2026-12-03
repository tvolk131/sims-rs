//! A clip's timed events: the layer's update hands each due event to the
//! animator (the callback at 0x6f7690, 0x587c56, which finds the animator
//! through the bone's skeleton), and the animator acts on its properties
//! (0x5912fd).
//!
//! 0x5912fd goes through the event's properties in order. Each value is
//! read as a number (atoi, 0x636029); each key is compared exactly
//! (0x634d50) with:
//!
//! - "xevt": the number goes to the end of the animator's event queue
//!   (virtual function 0x7c, 0x5917eb; +0x2c), where Animate Sim takes it.
//! - "interruptable" or "interruptible": the layer's +0x68
//!   ([`Layer::interruptible`]).
//! - "lefthand", "righthand", "censor": person words 22, 23 and 30
//!   (person +0x5b8, +0x5ba, +0x5c8), as 16 bits.
//! - "discontinuity": a blend layer (+0x10) is removed and the next
//!   foreground layer's priority raised (+0x1a0). No blend layer is made
//!   here (`animator.rs`), so this does nothing.
//! - "sound", "selectedsound", "deselectedsound" and "footstep": a sound
//!   is picked (from where the person stands, its selection, or the floor
//!   under it, 0x432595, 0x45e50e, 0x58900f; [`crate::footsteps`]) and
//!   played through the sound events (0x57a54c, [`crate::sounds`]).
//!   Neither the pick nor the play writes the world or calls the C
//!   runtime's random function (0x636c74): none of 0x57a54c, 0x58900f,
//!   0x5890a8, 0x432595 and 0x45e50e calls it directly or through direct
//!   calls five deep. In a person's animator refresh at its taking itself
//!   off the lot such an event plays nothing (`timed_event`). "sound" also writes
//!   a line to the game's log when its byte 0x5b is set, which is not
//!   modeled.
//! - "anchor" (0x5913a6): the event's bone becomes, or stops being, the
//!   anchor of the layer (+0x6c, +0x70 cleared) and, for the foreground
//!   layer, of the animator (+0x28, with +0x24 cleared when it changes).
//!   The animator's tick reads its anchor only behind byte 0x6f6d70
//!   (0x58f6eb, through a local copied from it at 0x58dc9b and
//!   0x58e826), which no code writes and which holds 0 in a memory
//!   capture of the running game; the code there (0x58f739), which moves
//!   the position with the anchor bone, never runs. So the anchor is not
//!   kept. The layer's fields have no reader in a static sweep of the
//!   animation code (0x585000 to 0x5a0000): the layer's constructor
//!   (0x5978ef) zeroes them (0x597957, 0x59795a) and this event writes
//!   them (0x5913a9, 0x5913c2, 0x5913dd); every other +0x6c or +0x70
//!   operand there belongs to another class (the skeleton's bone vector
//!   at 0x595679, 0x597b56 and 0x5990ef; the 0x16c-byte object that
//!   0x59894b builds and 0x595a94 and 0x595b92 save; a pointer vector at
//!   0x597964). The sweep is linear, not a proof over every indirect
//!   access.
//! - "dress" and "undress": the value is put on as an accessory through
//!   the person animator's virtual function 0xd8 (0x58d88f) with an empty
//!   binding (0x6de5b0), or taken off through 0xdc (0x58d919): what
//!   Change Suit does ([`crate::primitives::change_suit`]). The value was
//!   lowered when the clip was read (0x59431a; `Track::build`), and the
//!   suit lookup compares bytes exactly (0x5a25dc).
//!
//! Any other key does nothing.

use crate::fault::Trap;
use crate::footsteps;
use crate::interpreter::Interpreter;
use crate::primitives::change_suit::{put_on, undress_person};
use sims_content::People;
use sims_sim::World;
use sims_sim::animator::{Advance, Animator, Layer};

/// Person data words a timed event writes.
const LEFT_HAND: usize = 22;
const RIGHT_HAND: usize = 23;
const CENSOR: usize = 30;

impl Interpreter<'_> {
    /// Updates `layer`, a layer of person `id`'s animator `a`, at clock
    /// `now` (0x597c4c), and handles the timed events it reaches
    /// ([`Layer::due`]): for each motion of the clip with events, in
    /// order, each due event in turn. Then the event time is committed
    /// ([`Layer::commit`]).
    ///
    /// The clip is looked up again by the layer's name, as it was when the
    /// layer started.
    pub(crate) fn update_layer(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        layer: &mut Layer,
        now: i32,
    ) -> Result<(), Trap> {
        match layer.update(now).map_err(Trap::unsupported)? {
            Advance::Unbound => return Ok(()),
            Advance::Silent => {}
            Advance::Events if layer.cursors.is_empty() => {}
            Advance::Events => {
                let clip = self
                    .program
                    .animations
                    .clip(&layer.clip)
                    .map_err(|e| Trap::unsupported(format!("a layer's clip: {e}")))?;
                if clip.tracks.len() != layer.cursors.len() {
                    return Err(Trap::invalid(format!(
                        "the layer of {:?} has {} cursors for {} motions with events",
                        layer.clip,
                        layer.cursors.len(),
                        clip.tracks.len()
                    )));
                }
                // A motion whose bone the skin lacks has no binding, so no
                // cursor (0x597b7a): its events are not reached.
                let bound: Vec<bool> = {
                    let skeleton = world.objects.get(&id).and_then(|o| {
                        crate::people::binding_skeleton(&self.program.people, world, o.guid)
                    });
                    clip.tracks
                        .iter()
                        .map(|motion| crate::people::track_binds(skeleton, motion))
                        .collect()
                };
                for (track, motion) in clip.tracks.iter().enumerate() {
                    if !bound[track] {
                        continue;
                    }
                    let times: Vec<(i32, bool)> = motion
                        .events
                        .iter()
                        .map(|e| (e.time, !e.properties.is_empty()))
                        .collect();
                    for due in layer.due(track, &times).map_err(Trap::unsupported)? {
                        self.timed_event(world, id, a, layer, &motion.events[due].properties)?;
                    }
                }
            }
        }
        layer.commit();
        Ok(())
    }

    /// One timed event's properties (0x5912fd; the module documentation).
    ///
    /// In a person's animator refresh at its taking itself off the lot
    /// (`refresh`; `Interpreter::refresh_at_take_off`), a sound key plays
    /// nothing: the refresh is made only if the house view drew the person,
    /// which is not kept, and a sound (for a selected person
    /// "selectedsound" reaches 0x57a54c through 0x59158c and 0x59175e)
    /// writes nothing the lot reads, so leaving it out keeps both branches
    /// of the refresh alike. Kept as a deliberate substitute: the sound
    /// branches of 0x5912fd (0x591505 to 0x59175e) have no gate for a
    /// refresh. A plain "sound" asks whether the person is on the lot
    /// (0x59155a, 0x432595) and, when it is not, plays nothing for a
    /// person of kind 1 or less (+0x60e, 0x591569..0x591571) before it
    /// reaches 0x57a54c; "footstep" goes through 0x58900f and the person
    /// flags at +0x634, +0x614 and +0x620 bit 3. So the original can play
    /// the sound whenever it makes the refresh and the pick succeeds.
    ///
    /// Otherwise a sound key's pick ([`footsteps::pick`]) goes to the sound
    /// events, if they are noted ([`Interpreter::sounds`]). A pick that
    /// fails plays nothing; it never fails the event.
    fn timed_event(
        &self,
        world: &mut World,
        id: u16,
        a: &mut Animator,
        layer: &mut Layer,
        properties: &[(String, String)],
    ) -> Result<(), Trap> {
        let people: &People = &self.program.people;
        let refresh = self.take_off_refresh;
        for (key, value) in properties {
            let number = atoi(value);
            let word = match key.as_str() {
                "xevt" => {
                    a.events.push(number);
                    continue;
                }
                "interruptable" | "interruptible" => {
                    layer.interruptible = number;
                    continue;
                }
                "lefthand" => LEFT_HAND,
                "righthand" => RIGHT_HAND,
                "censor" => CENSOR,
                // The refresh is made only if the house view drew the
                // person, which is not kept; what it would play changes
                // nothing the lot does, so it plays nothing.
                "sound" | "selectedsound" | "deselectedsound" | "footstep" if refresh => continue,
                "sound" | "selectedsound" | "deselectedsound" | "footstep" => {
                    // A pick that cannot be made (a tile off the lot's
                    // arrays, where the original reads whatever memory
                    // lies there) plays nothing and never stops the tick:
                    // a sound must not change what the lot does.
                    let floors = self.floor_categories();
                    if let Ok(Some(event)) =
                        footsteps::pick(world, id, a, layer, key, value, floors)
                        && let Some(sink) = self.sounds
                    {
                        sink.borrow_mut().push(event);
                    }
                    continue;
                }
                "dress" | "undress" => {
                    if key == "dress" {
                        put_on(people, world, id, value.clone())?;
                    } else {
                        undress_person(world, id, value)?;
                    }
                    continue;
                }
                // "discontinuity" finds no blend layer; the anchor is not
                // kept; other keys do nothing.
                _ => continue,
            };
            let data = &mut world
                .objects
                .get_mut(&id)
                .and_then(|o| o.person.as_mut())
                .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?
                .data;
            *data
                .get_mut(word)
                .ok_or_else(|| Trap::invalid(format!("person data has no word {word}")))? =
                number as i16;
            world.forget_unknown_word(id, word);
        }
        Ok(())
    }
}

/// The C runtime's atoi (0x636029, through atol): spaces and tabs and the
/// other C-locale white space are skipped, then an optional sign, then
/// decimal digits up to the first other character. Overflow wraps, as the
/// runtime's 32-bit arithmetic does.
pub(crate) fn atoi(text: &str) -> i32 {
    let bytes = text.as_bytes();
    let mut i = 0;
    while bytes
        .get(i)
        .is_some_and(|&b| b == b' ' || (9..=13).contains(&b))
    {
        i += 1;
    }
    let negative = bytes.get(i) == Some(&b'-');
    if matches!(bytes.get(i), Some(b'-' | b'+')) {
        i += 1;
    }
    let mut total: i32 = 0;
    while let Some(&b) = bytes.get(i).filter(|b| b.is_ascii_digit()) {
        total = total.wrapping_mul(10).wrapping_add(i32::from(b - b'0'));
        i += 1;
    }
    if negative {
        total.wrapping_neg()
    } else {
        total
    }
}
