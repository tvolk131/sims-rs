//! What drawing a frame of the house view does to the simulation's state.
//!
//! Between two lot updates the game may draw the lot. `DDDSimsView::Draw()`
//! (0x4d1b37) first brings the action queue on the control panel up to
//! date (0x4d28df, at 0x4d1b8e), then draws the house view.
//!
//! The queue (0x4d28df), while the panel's mode (word +8 of the object at
//! +0x11c; [`PanelMode`]) is live mode, lists the selected Sim's actions again (0x4ea31c on
//! 0x4e986d's Sim): the running action, then each queued one in order,
//! each only if its icon object is set (0x4ea203; for an icon that is not
//! a person 0x45728d must also find the type's lead definition, which
//! 0x43ae0a always does for an object on the lot). Each action listed is
//! copied into the list (0x4eb1a2, 0x4e87b7), and the copy works out its
//! name (0x41f167), which clears the action's flag 0x80 ([`NAMED`], set
//! when Add/Change Action String or a put-at-the-front names it). The
//! name itself and the queue's pictures are presentation. In the other
//! modes it skips all of this. The modes' numbers are read from the code
//! that switches between them (0x4cea5d, which logs "Entering Build Mode"
//! for 0, "Buy" for 1, "Live" for 2, "Camera" for 4 and "Options" for the
//! rest). The window has only live mode, so [`Interpreter::draw_frame`] is
//! a live-mode frame.
//! In the recording of a snack order, Mortimer's running action from the
//! fridge keeps flag 0x80 from update 872, when he took it, to the frame
//! after update 891.
//!
//! The house view's draw (vtable function 0x3c, 0x4a8935) then counts the
//! rooms that wait (0x4a8895 at 0x4a8b03,
//! which calls 0x467094; [`Interpreter::update_pending_rooms`]). Every
//! path through the draw reaches that call. The rest of 0x4a8895 updates
//! the view's levels and its graphics, which is presentation. The draw
//! then rebuilds its list of objects to draw (0x4aacb9: every object
//! in registration order whose word +0x8e is 0, which is not kept here;
//! the capture holds 0 there for every person) and then draws each
//! (0x4a9262, 0x4ab56d). An object is drawn if its tile is inside the lot
//! but for the border, that is, both tile coordinates from 1 to the lot's
//! size minus 2, and its level is at most the level the view shows. A
//! person one level above the shown one is drawn too if its person word
//! 40 is not 0. A person's draw (virtual function 0x20, 0x45e33e) draws
//! its animator (virtual function 0x78, 0x590c05). Drawing is
//! presentation, but the animator's draw writes state the simulation
//! reads, so it is modeled here, in order:
//!
//! 1. Byte +0xd8 ([`Animator::profile_stale`](sims_sim::animator::Animator::profile_stale)): if set, it is cleared and
//!    the person's appearance read again (virtual function 0x14,
//!    0x5888d3), as looking up a clip does.
//! 2. The body (0x58a178 with 0), ported as dressing
//!    (`crate::outfits::dress_person`). If the type's definition word 102
//!    has bit 3 set, the body follows person word 8. Otherwise, if person
//!    word 65 has bit 1 or 2 set, a word 8 that is not 0 becomes 0
//!    (0x58a2e5). The rest rebinds the body when person words 8, 21, 22
//!    or 23 changed since the last draw, words 22 and 23 for suits 55 and
//!    56 (0x58c3cf, 0x58c3dc), and draws from the C runtime's stream when
//!    it loads a catalog lazily (0x583559). A static sweep of 0x58a178
//!    finds no other write the simulation keeps, and no draw from the
//!    game's stream (0x409315 passes 0 to 0x457f60). Kept: with bit 3 and
//!    word 8 above 0, every call sets byte +0xd9, byte +0x109 and the
//!    skin's +0x94 (0x58a201, 0x58a20a, 0x58a21a) before it compares the
//!    last suit (0x58a224), so step 4 updates the skin again at the same
//!    clock. The port keeps neither byte, as below, and its dressing does
//!    not set the skin's update flag ([`Animator::skin_dirty`](sims_sim::animator::Animator::skin_dirty), skin
//!    +0x94), which a later draw would take for an update it cannot place;
//!    an update at the clock the skin already has poses it from the same
//!    layers again.
//! 3. Byte +0xdb ([`Animator::undrawn`](sims_sim::animator::Animator::undrawn)), the first draw since the
//!    animator was made: it is cleared, and the position unset (virtual
//!    function 0x24, 0x5893a9, calling 0x589361, which also sets +0xd9).
//! 4. Byte +0xd9: if set, it is cleared, the skin updated at the
//!    animator's clock (0x5992b3), and byte +0xda set.
//! 5. Byte +0xda: if set, it is cleared and the animator placed on its
//!    person's tile (virtual function 0x60, 0x592132): each part of the
//!    position that is unset takes the person's, and so does the
//!    destination's.
//! 6. Each draw then runs the head's step, measurement and restoration
//!    (0x590768, 0x5904d2, 0x590b27) as the animator's tick does
//!    (`crate::head`). After the tick the head's clock is the animator's,
//!    so the step is skipped; a person whose head follows something
//!    measures both headings again, against the target as it is now.
//!
//! Bytes +0xd9 and +0xda are not kept: besides the first draw, many
//! places set +0xd9 (the appearance read among them), and none of them is
//! ported as such. On the first draw (`Animator::undrawn` / byte +0xdb),
//! step 3 (`0x5893a9` → `0x589361` at `0x58939e`) unconditionally sets
//! +0xd9 = 1, so step 4 (`0x590d26`) always calls `0x5992b3`
//! ([`Interpreter::update_skin`]) and sets +0xda = 1. On later draws their
//! effects are checked instead: the skin update of step 4 changes nothing
//! when the skin is up to date at the animator's clock, and placing changes
//! nothing when no part of the position is unset. A later frame that would
//! find either otherwise fails, since whether the original's bytes are set
//! then is not known.
//!
//! When the game draws a frame is up to the game's main loop and the
//! window system, not the simulation. A capture of the original stops
//! between lot updates, so the frames it draws come at a time the
//! simulation does not decide; the caller says when ([`Interpreter::draw_frame`]).
//!
//! Not modeled, as presentation: the pose (0x5994c3), the draw bounds
//! (virtual function 0x6c, 0x590b8b), what a person's out-of-view draw
//! writes (virtual function 0x24 of the person, 0x45e414), and the skin's
//! censor update (0x5a1092, with 0x5a15bc). A static sweep of their direct
//! calls finds that the censor update and 0x5a15bc write only vertex
//! buffers, bounds and the rasterizer's globals (0x6f7700..0x6f775c,
//! 0x6d2038..0x6d2040), and the out-of-view draw (0x5929cb) only the
//! animator's screen rectangle +0x230..+0x248, which only the house view
//! reads (0x4ac707). Kept: the draw bounds write byte +0x109, which the
//! refresh and the walk read (0x58da2c, 0x58f878), and clear the matrix
//! flag +0x78; the pose writes the bones the head's step and measurement
//! read (0x590a3f, 0x590b6e via 0x59615b; 0x59638f via 0x595f32). The
//! port keeps neither: a read of +0x109 that matters fails loudly, and
//! the head poses again from the layers (`crate::head`).

use crate::animator::place;
use crate::fault::{Fault, Trap};
use crate::interpreter::Interpreter;
use crate::people::read_appearance_if_stale;
use crate::primitives::action_string::NAMED;
use sims_core::F32;
use sims_sim::World;
use sims_sim::animator::{EPSILON, LOADED, UNSET};

/// Person data words the draw reads.
const UPPER_LEVEL: usize = 40;
/// Object data word 1: the direction.
const DIRECTION: usize = 1;
/// The definition word whose bit 1 puts the type in the view's other list
/// (definition +0xca, 0x4aad5a).
const DEFINITION_LISTS: usize = 101;

/// The control panel's mode (word +8 of the panel object, set by
/// 0x4cea5d), as far as a frame depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PanelMode {
    Build = 0,
    Buy = 1,
    Live = 2,
    Options = 3,
    Camera = 4,
}

impl Interpreter<'_> {
    /// One frame of the house view in live mode ([`Self::draw_frame_in`]).
    pub fn draw_frame(&self, world: &mut World, level: i8) -> Result<(), Fault> {
        self.draw_frame_in(world, level, PanelMode::Live)
    }

    /// One frame of the house view, as far as it writes the simulation's
    /// state (the module documentation): in live mode the selected Sim's
    /// queue is listed, then the rooms that wait are counted, then each
    /// person the view draws, in registration order, has its animator
    /// drawn. `level` is the level the view shows (1 for the ground).
    pub fn draw_frame_in(
        &self,
        world: &mut World,
        level: i8,
        mode: PanelMode,
    ) -> Result<(), Fault> {
        if mode == PanelMode::Live {
            if let Some(coop) = self.coop {
                let mut sims: std::collections::BTreeSet<u16> =
                    coop.borrow().selected_sims().into_iter().collect();
                if let Some(sim) = world.selected() {
                    sims.insert(sim);
                }
                for sim in sims {
                    list_queue_for(world, sim);
                }
            } else {
                list_queue(world);
            }
        }
        self.update_pending_rooms(world)?;
        // 0x4a8b12: the interface's indicator refresh, before the list of
        // objects to draw is rebuilt.
        self.refresh_indicators(world)?;
        let people: Vec<u16> = world
            .order
            .iter()
            .copied()
            .filter(|id| world.objects.get(id).is_some_and(|o| o.person.is_some()))
            .collect();
        for id in people {
            self.draw_person(world, id, level).map_err(|trap| Fault {
                object: id,
                at: None,
                trap,
            })?;
        }
        Ok(())
    }

    /// Person `id`'s draw, if the view draws it (the module
    /// documentation).
    fn draw_person(&self, world: &mut World, id: u16, level: i8) -> Result<(), Trap> {
        let object = world
            .objects
            .get(&id)
            .ok_or_else(|| Trap::native(10, "missing object"))?;
        let person = object
            .person
            .as_ref()
            .ok_or_else(|| Trap::native(0x1c, "object is not a person"))?;
        let word = |data: &[i16], index: usize| data.get(index).copied().unwrap_or(0);
        let [x, y, z] = World::tile(object.position);
        let size = i32::from(world.size);
        let inside = |t: i8| (1..size - 1).contains(&i32::from(t));
        let drawn = inside(x)
            && inside(y)
            && (z <= level || (z == level + 1 && word(&person.data, UPPER_LEVEL) != 0));
        if !drawn {
            return Ok(());
        }
        let position = object.position;
        let direction = word(&object.data, DIRECTION);
        let guid = object.guid;
        let definition = self.machine(world, id, 0, false).definition_words(guid)?;
        if definition[DEFINITION_LISTS] & 2 != 0 {
            return Err(Trap::unsupported(
                "a person whose type puts it in the house view's second list (definition word \
                 101 bit 1, 0x4aad5a): how that list is drawn is not ported"
                    .into(),
            ));
        }
        let mut a = world.animators.get(&id).cloned().unwrap_or(LOADED);

        // 1. Byte +0xd8.
        read_appearance_if_stale(self.catalog, world, self.program, id, &mut a.profile_stale)?;

        // 2. The body (`0x590cb8` → `0x58a178(0)`): runs full dressing side
        // effects (pet `data[8] = 0`, cached-guard early exit `0x58a333`,
        // head invalidation `0x4eb0cc`/`0x4eb0eb`, lazy `.ndx` catalog loads &
        // CRT RNG draws, and live slot updates).
        crate::outfits::dress_person(self.catalog, self.program, world, id, false)?;

        // 3. Byte +0xdb: the first draw.
        let first = a.undrawn;
        if first {
            a.undrawn = false;
            a.position = [UNSET; 3];
        }

        // 4. Byte +0xd9: the skin's update (`0x590d06..0x590d2b`).
        // On the first draw (`first`, byte +0xdb), step 3 (`0x5893a9` →
        // `0x589361` at `0x58939e`) unconditionally sets byte +0xd9 = 1, so
        // `0x590d26` always runs `cVitaboySkin::Update(clock, 1, 0)`
        // (`0x5992b3`, `Interpreter::update_skin`) and sets byte +0xda = 1.
        // On later draws, whether byte +0xd9 is set is not tracked; the step
        // changes nothing only when the skin is already up to date.
        if first {
            let clock = a.clock;
            self.update_skin(world, id, &mut a, clock, false)?;
        } else if a.skin_dirty || a.skin_clock != a.clock {
            return Err(Trap::unsupported(format!(
                "a frame is drawn while person {id}'s skin waits for its update (0x590d26), \
                 which is not ported"
            )));
        }

        // 5. Byte +0xda: the placement (0x592132).
        let unset = |v: F32| (v.ext() - UNSET.ext()).single().abs() <= EPSILON.ext();
        if !first && a.position.iter().any(|&v| unset(v)) {
            return Err(Trap::unsupported(format!(
                "a frame is drawn while person {id}'s animator is not placed and was drawn \
                 before: whether the draw places it (byte +0xda) is not known"
            )));
        }
        place(&mut a, position, direction);

        // 6. The head (0x590768, 0x5904d2, 0x590b27).
        self.look(world, id, &mut a)?;
        world.animators.set(id, a);
        Ok(())
    }
}

/// The control panel's action queue listing the selected Sim's actions
/// again (0x4d28df, the module documentation): each action it lists, the
/// running one and the queued ones whose icon object is set, has its flag
/// [`NAMED`] cleared.
fn list_queue(world: &mut World) {
    let Some(sim) = world.selected() else {
        return;
    };
    list_queue_for(world, sim);
}

fn list_queue_for(world: &mut World, sim: u16) {
    let Some(person) = world.objects.get_mut(&sim).and_then(|o| o.person.as_mut()) else {
        return;
    };
    for action in std::iter::once(&mut person.active).chain(person.queue.iter_mut()) {
        if action.icon != 0 {
            action.flags &= !NAMED;
        }
    }
}
