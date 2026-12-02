//! Headlines, person ticks, frame storage, type attributes, magic
//! history, the budget, objects and whereabouts.

use super::*;

/// What the simulation reads of an object's first headline (object
/// +0x148, a record of 0x3c bytes) while it shows: Set Balloon/Headline
/// sets it (0x44b724), the tail of the object's tick counts it down
/// (0x4521f7, 0x46e004), Sleep keeps a showing object out of the
/// scheduler's hands (0x44aa57), and a person's reset clears it
/// (0x45e8af). No save holds it.
///
/// The record's other fields are presentation: the sprite, its frame
/// count and the frame shown, with the step and the tick count that move
/// it (+0x14 to +0x28, which only decide when the object is redrawn,
/// 0x434101), the backdrop and the overlay (+0x2c, +0x30) and the flag
/// (+0x38, which the person's drawn bounds read, 0x45a092). So does the
/// priority while the duration is 0: every call that reads it while a
/// headline shows, and every call that shows one writes it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Headline {
    /// The priority (+0x34): 2 for an icon of kind 4, 1 for any other. A
    /// headline of a higher priority than a new one keeps showing.
    pub priority: i32,
    /// The duration (+0x10), never 0: the ticks left, or a negative
    /// number for a headline that shows until it is cleared (the tick
    /// counts down only a positive duration).
    pub duration: i32,
}

/// What a person's tick keeps that no save holds (person fields 0x810 and
/// 0xafc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonTick {
    /// The tick at which the motives last decayed.
    pub last_decay: i32,
    /// The room the person was last seen in, or -5 for none yet.
    pub room: i16,
}

impl PersonTick {
    /// The values the person constructor gives (0x459327 writes 0 to
    /// 0x810 at 0x45942a and -5 to 0xafc at 0x45948b). Nothing else
    /// writes either field but the person's tick (0x45cd32) and the room
    /// step (0x45e492, in 0x45e43d), which the person's tick runs, and so
    /// do the person's visit in a load (0x459c22) and the placement of a
    /// walking person (0x45e4e9).
    pub const CONSTRUCTED: Self = Self {
        last_decay: 0,
        room: -5,
    };
}

/// The memory an object's script frames live in.
///
/// The original keeps a thread's frames in one block, each frame after
/// the one that called it, and never clears the block. A frame is eight
/// header words (tree, node, stack object, the local and parameter
/// counts, two words of saved primitive state, and a pointer to the
/// frame's code), then its parameters and its locals, padded to a
/// multiple of four words. A new frame's locals are not zeroed: they hold
/// whatever an earlier frame left at that place. So what popped frames
/// left behind is state.
///
/// [`Object::stack`] holds the live frames. This holds the block as it
/// was when a frame was last pushed or popped, and where each live frame
/// starts in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameStorage {
    /// The block, in words. None is a word that holds half of a pointer,
    /// whose value belongs to the running game's memory. A block that was
    /// never written this far reads as zero.
    pub words: Vec<Option<i16>>,
    /// Where each live frame starts, in words, outermost first.
    pub offsets: Vec<u32>,
    /// The locals of live frames that started on half of a pointer and
    /// have not been written since, as the frame's place in the stack and
    /// the local's number. Reading one fails.
    pub unknown: BTreeSet<(u32, u32)>,
    /// How many times the object's thread has been restarted (every frame
    /// dropped) since the lot was loaded. It is not part of the game's
    /// state and is not encoded: the interpreter compares it across one
    /// instruction, to see that a primitive restarted the thread running
    /// it.
    #[serde(skip)]
    pub restarts: u32,
}

/// One type's shared words. See [`World::type_attributes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeAttributes {
    pub guid: u32,
    pub values: Vec<i16>,
}

/// See [`World::magic_history`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicHistory {
    pub family: i32,
    pub values: [i16; 6],
}

/// The household's money and the lot's value.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Budget {
    pub funds: i32,
    pub pending_funds: i32,
    pub lot_value: i32,
    pub objects_value: i32,
    pub architecture_value: i32,
    /// The daily budget entries, eight categories each, in the save's
    /// order, which the load keeps (0x46d1e4): today's first (simulator
    /// +0x184, which spending adds to, 0x46d91c), then yesterday and the
    /// four days before it (+0xe4 on). None is a day the save marked with
    /// flag 0; the original then reads seven words for it (0x46d270),
    /// which the parser does not. Empty until a save is read.
    pub days: Vec<Option<[i32; 8]>>,
}

/// One object on the lot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Object {
    pub id: u16,
    pub guid: u32,
    /// Native rectangle order: minimum Y, minimum X, maximum Y, maximum X.
    pub footprint: [i32; 4],
    pub position: [i32; 3],
    pub unknown_short: i16,
    pub attributes: Vec<i16>,
    pub temps: sims_formats::inline_words::InlineWords,
    pub data: Vec<i16>,
    pub obsolete_word: i16,
    /// Size of the native frame arena, in bytes.
    pub stack_capacity_bytes: i32,
    /// Script stack, outermost frame first.
    pub stack: Vec<Frame>,
    pub relationship_flag: i32,
    pub relationships: Vec<Relationship>,
    pub slots: Vec<Slot>,
    pub dynamic_sprites: Vec<i16>,
    pub multipart: Option<Box<Multipart>>,
    pub portal: Option<Vec<f32>>,
    pub person: Option<Box<Person>>,
    /// Scheduler countdown (low half) and flags (high half); None when the
    /// save carries none.
    pub registry_word: Option<i32>,
    /// The branch the object's last primitive took. No save holds it.
    pub last_result: bool,
    /// Set when the object is queued for removal with the request not to
    /// reset the objects that depend on it (the original's object flag
    /// 0x1000). No save holds it.
    pub removal_skips_resets: bool,
    /// Set on the Sim the player has selected (the original's object flag
    /// 2, which 0x4456e4 looks for among the people). No save holds it:
    /// after a load nobody is selected until the game selects a Sim
    /// (0x445449).
    pub selected: bool,
}

/// Object data word 29: the room the object was last put in.
pub(super) const ROOM: usize = 29;

/// Where a Sim is: what [`World::selected_whereabouts`] reads. Only read
/// from the state; nothing here is worked out anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Whereabouts {
    /// The Sim's object ID.
    pub id: u16,
    /// Its position: the two coordinates in sixteenths of a tile, and the
    /// level (1 the ground floor, 2 upstairs).
    pub position: [i32; 3],
    /// The tile and level the position is on, as [`World::tile`] gives
    /// them: each coordinate divided by 16, rounding down, and cut to a
    /// signed byte. Nothing is clamped: an object taken off the lot is at
    /// -1, -1 (position -16, -16), but a position outside the lot any other
    /// way gives whatever tile the division does.
    pub tile: [i8; 3],
    /// The level, `position[2]`.
    pub level: i32,
    /// Its room word (object data word 29) as the state holds it: the
    /// room map's number for its tile ([`World::room_at`]), which the
    /// placement writes when the Sim is put somewhere and the room
    /// assignment rewrites when the rooms are worked out again. -5 means no
    /// room: a new object, or one taken off the lot. None only if the object
    /// has no word 29.
    pub room: Option<i16>,
}

/// The side of a lot's arrays, and of a lot nothing has resized.
pub const FULL_SIZE: i16 = 64;

impl Object {
    /// The scheduler countdown, the low half of the registry word: while it
    /// is above zero the scheduler counts it down instead of running the
    /// object. None when the object has no registry word.
    pub fn countdown(&self) -> Option<i16> {
        self.registry_word.map(|word| word as i16)
    }

    /// Replaces the countdown and keeps the flags. Does nothing without a
    /// registry word.
    pub fn set_countdown(&mut self, countdown: i16) {
        if let Some(word) = &mut self.registry_word {
            *word = (*word & !0xffff) | i32::from(countdown as u16);
        }
    }

    /// The scheduler flags, the high half of the registry word.
    pub fn flags(&self) -> u16 {
        self.registry_word.map_or(0, |word| (word >> 16) as u16)
    }

    /// Sets or clears the flags in `mask` and keeps the rest (0x4457ef).
    /// Does nothing without a registry word.
    pub fn set_flags(&mut self, mask: u16, on: bool) {
        if let Some(word) = &mut self.registry_word {
            let flags = ((*word >> 16) as u16 & !mask) | if on { mask } else { 0 };
            *word = ((u32::from(flags) << 16) | (*word as u32 & 0xffff)) as i32;
        }
    }

    pub(super) fn from_instance(instance: &Instance) -> Self {
        Self {
            id: instance.id,
            guid: instance.guid,
            footprint: instance.footprint,
            position: instance.position,
            unknown_short: instance.unknown_short,
            attributes: instance.attributes.clone(),
            temps: instance.temps.clone().into(),
            data: instance.data.clone(),
            obsolete_word: instance.obsolete_word,
            stack_capacity_bytes: instance.stack_capacity_bytes,
            stack: instance.stack.clone(),
            relationship_flag: instance.relationship_flag,
            relationships: instance.relationships.clone(),
            slots: instance.slots.clone(),
            dynamic_sprites: instance.dynamic_sprites.clone(),
            multipart: instance.multipart.clone().map(Box::new),
            portal: instance.portal.clone(),
            person: instance.person.clone().map(Box::new),
            registry_word: instance.registry_word,
            last_result: false,
            removal_skips_resets: false,
            selected: false,
        }
    }
}
