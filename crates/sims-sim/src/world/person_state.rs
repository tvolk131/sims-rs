//! Indicator queues, bound slots, people's outfits and portrait files.

use super::*;

/// The people whose indicators the interface will refresh when it next
/// draws the house view (the interface object's vectors +0xb0 and +0xbc
/// and its flag +0xac).
///
/// Resolving a person's data word with write intent, before the word is
/// written, queues the person (0x4538e3, the resolver's person-data case):
///
/// - word 77, the date: 0x4448a6 queues the person unless its word 77 is
///   0 before the write, or the person is already queued;
/// - word 81, fame: 0x444962 queues the person every time.
///
/// Either sets `dirty`, which only the drain (0x4464db) clears.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndicatorQueues {
    /// People whose date indicator to refresh (+0xb0), each once.
    pub dates: Vec<u16>,
    /// People whose star marker to refresh (+0xbc), repeats kept.
    pub stars: Vec<u16>,
    /// +0xac: a refresh is waiting.
    pub dirty: bool,
    /// The available star pool (+0xdc): pooled Superstar star markers
    /// waiting for a famous Sim, the next one last. 0x446356 appends the
    /// stars it makes in the order made, and letting a star go from a
    /// head (0x4481eb) moves it here from the in-use pool, at the end
    /// (0x4483bd), only if it was in use. A star refresh (0x447012), a
    /// famous Sim's arrival (0x447b63) and a deselection (0x446ed9) take
    /// the last one.
    ///
    /// A refresh and an arrival take the star before they check the Sim's
    /// tile (0x422632) and put it in the in-use pool only on success
    /// (0x4471b0, 0x447d22), so a famous Sim on a border tile loses the
    /// star: it is in neither pool, and is never handed out again. A
    /// deselection checks the tile first and loses none.
    pub available_stars: Vec<u16>,
    /// The in-use star pool (+0xd0): stars put on famous Sims' heads, in
    /// the order put (0x4471b0, 0x447d22, 0x446eba).
    pub stars_in_use: Vec<u16>,
}

impl IndicatorQueues {
    /// 0x4448a6: queues `person` for a date refresh, given its word 77
    /// before the write. A date of 0 or a person already queued (compared
    /// by object ID, object +0xf0) changes nothing.
    pub fn queue_date(&mut self, person: u16, date: i16) {
        if date == 0 || self.dates.contains(&person) {
            return;
        }
        self.dates.push(person);
        self.dirty = true;
    }

    /// 0x444962: queues `person` for a star refresh. Unlike a date, a
    /// person already queued is queued again.
    pub fn queue_star(&mut self, person: u16) {
        self.stars.push(person);
        self.dirty = true;
    }

    /// Drops every entry for `object`, as it is deleted.
    ///
    /// **A departure.** The original erases only the first entry of each
    /// queue, and only for a removal with the interface on (0x447d8b:
    /// 0x447f2b..0x447f46 and 0x448030..0x448059, then 0x448663). A person
    /// queued twice for a star (0x444962 does not check), or queued while
    /// the lot is cleared (0x445f84 empties the star pools at +0xd0 and
    /// +0xdc, not these), stays queued after it is freed, and the next
    /// refresh reads freed memory. The port drops such an entry instead.
    ///
    /// A deleted star leaves both star pools too, as in the original
    /// (0x447e69 -> 0x448097: 0x448164, 0x4481e2).
    pub fn forget(&mut self, object: u16) {
        self.dates.retain(|&other| other != object);
        self.stars.retain(|&other| other != object);
        self.available_stars.retain(|&other| other != object);
        self.stars_in_use.retain(|&other| other != object);
    }
}

/// One appearance attachment slot on `cTSPerson` (`0x583559`: suit name at
/// `[slot + 4]`, texture string at `[slot + 0x10]`, and whether the bound
/// appearance defines a valid `"HEAD"` mesh binding).
///
/// `order` and `catalog` are omitted from `BoundSlot`'s legacy postcard layout
/// (`#[serde(skip)]`) so historical `SavedV8..V14` and travel envelopes decode
/// unchanged, and are persisted alongside `PersonOutfit` in `Saved` format 15
/// via [`PersonOutfitMeta`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BoundSlot {
    pub suit: String,
    pub texture: String,
    pub has_head: Option<bool>,
    /// Monotonic attachment sequence (`0x599427` appends new attachments,
    /// `0x583559` removes replaced ones); `0` for migrated or hand-built slots
    /// which fall back to `cTSPerson::Read` order.
    #[serde(skip)]
    pub order: u64,
    /// Winning catalog location (`Resource::location`) from `AvatarRegistry`
    /// (`0x5a044d` / `0x5a38da`), when known.
    ///
    /// **Kept:** the location alone does not say which path the suit was
    /// loaded on. In 1.91 an index entry becomes a placeholder that
    /// records the index path (0x5a2326, from 0x59fc48 in 0x5a0212). It is
    /// added only when the registry has no entry of that name (0x59fd07,
    /// 0x59fe4e). The suit's meshes and samples are then looked up on that
    /// path (0x59e32a, 0x5972a2). So a catalog in a folder under an
    /// indexed one, named by that index, loads on the index path, while
    /// `Assets::path_of` of its own folder gives the registry path.
    /// Which entry won is a fact about the install and the name, so it
    /// could be worked out again where the suit is resolved. Keeping it
    /// here would add a field to [`BoundSlotMeta`], whose postcard layout
    /// is part of `Saved` format 15 on. That needs a format bump. The
    /// code that sets the slot (sims-vm) and the code that reads it
    /// (sims-people) would change too.
    #[serde(skip)]
    pub catalog: Option<String>,
}

/// Persisted attachment metadata for one [`BoundSlot`] (`Saved` format 15).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BoundSlotMeta {
    pub order: u64,
    pub catalog: Option<String>,
}

/// Persisted attachment metadata for one [`PersonOutfit`] (`Saved` format 15).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PersonOutfitMeta {
    pub initialized: bool,
    pub next_attachment_order: u64,
    pub head: Option<BoundSlotMeta>,
    pub body: Option<BoundSlotMeta>,
    pub body_alt: Option<BoundSlotMeta>,
    pub extra_left: Option<BoundSlotMeta>,
    pub extra_right: Option<BoundSlotMeta>,
    pub accessories: Vec<BoundSlotMeta>,
}

/// Cached career workwear descriptor on `cXPerson` (`0x45ee5f`: `[esi + 0xb2c]`
/// job type, `[esi + 0xb2e]` job level, `[esi + 0xb30]` body suit,
/// `[esi + 0xb7c]` body texture, `[esi + 0xbc8]` body_alt suit).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkwearCache {
    pub job_type: i16,
    pub job_level: i16,
    pub body_suit: String,
    pub body_tex: String,
    pub body_alt_suit: String,
}

/// Live outfit attachment slots and cached dressing guard on `cTSPerson`
/// (`0x587dfa`, `0x58a178`, `0x591a30`, `0x45ee5f`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonOutfit {
    /// `[ebx + 0x258]` (head slot).
    pub head: Option<BoundSlot>,
    /// `[ebx + 0x25c][0]` (primary body slot).
    pub body: Option<BoundSlot>,
    /// `[ebx + 0x25c][1]` (secondary body slot, e.g. workwear hat/prop).
    pub body_alt: Option<BoundSlot>,
    /// `[ebx + 0x268][0]` (left hand / extra slot).
    pub extra_left: Option<BoundSlot>,
    /// `[ebx + 0x268][1]` (right hand / extra slot).
    pub extra_right: Option<BoundSlot>,
    /// `[ebx + 0x274]` (actually bound accessory attachments).
    pub accessories: Vec<BoundSlot>,
    /// `[ebx + 0x1b0..0x1bc]` (`data[8], data[21], data[22], data[23]`),
    /// initialized to `[-1, -1, -1, -1]` in `cTSPerson::cTSPerson` (`0x587dfa`).
    pub last_dressed: [i32; 4],
    /// `[esi + 0xb2c..0xbc8]` cached workwear descriptors (`0x45ee5f`).
    pub workwear_cache: Option<WorkwearCache>,
    /// Whether the simulation has initialized live attachment state for this
    /// person (including deliberately empty state after `cTSPerson::Read`,
    /// `GROWN` load skipping serialized attachments, `cTSPerson::Reset`, or
    /// `cTSPerson::Dress`), independent of `last_dressed` and slot occupancy.
    #[serde(skip)]
    pub initialized: bool,
    /// Next monotonic attachment order assigned when binding a live slot.
    #[serde(skip)]
    pub next_attachment_order: u64,
}

impl PersonOutfit {
    /// Freshly constructed `cTSPerson` attachment state (`0x587dfa`): all slots
    /// unbound and cached suit/variant/hand words at `-1`.
    pub const fn new() -> Self {
        Self {
            head: None,
            body: None,
            body_alt: None,
            extra_left: None,
            extra_right: None,
            accessories: Vec::new(),
            last_dressed: [-1; 4],
            workwear_cache: None,
            initialized: false,
            next_attachment_order: 1,
        }
    }

    /// Allocates the next strictly increasing live attachment sequence number
    /// (starting at `1`, so newly bound slots always sort after migrated or
    /// hand-constructed `order == 0` slots).
    pub fn next_order(&mut self) -> u64 {
        let seq = self.next_attachment_order.max(1);
        self.next_attachment_order = seq.saturating_add(1);
        seq
    }

    /// Snapshots attachment order and catalog metadata for `Saved` format 15.
    pub fn meta(&self) -> PersonOutfitMeta {
        let slot_meta = |slot: &Option<BoundSlot>| {
            slot.as_ref().map(|s| BoundSlotMeta {
                order: s.order,
                catalog: s.catalog.clone(),
            })
        };
        PersonOutfitMeta {
            initialized: self.initialized,
            next_attachment_order: self.next_attachment_order,
            head: slot_meta(&self.head),
            body: slot_meta(&self.body),
            body_alt: slot_meta(&self.body_alt),
            extra_left: slot_meta(&self.extra_left),
            extra_right: slot_meta(&self.extra_right),
            accessories: self
                .accessories
                .iter()
                .map(|s| BoundSlotMeta {
                    order: s.order,
                    catalog: s.catalog.clone(),
                })
                .collect(),
        }
    }

    /// Restores attachment order and catalog metadata from `Saved` format 15.
    pub fn apply_meta(&mut self, meta: &PersonOutfitMeta) {
        self.initialized = meta.initialized;
        self.next_attachment_order = meta.next_attachment_order.max(1);
        let apply_one = |slot: &mut Option<BoundSlot>, m: &Option<BoundSlotMeta>| {
            if let (Some(slot), Some(m)) = (slot.as_mut(), m.as_ref()) {
                slot.order = m.order;
                slot.catalog = m.catalog.clone();
            }
        };
        apply_one(&mut self.head, &meta.head);
        apply_one(&mut self.body, &meta.body);
        apply_one(&mut self.body_alt, &meta.body_alt);
        apply_one(&mut self.extra_left, &meta.extra_left);
        apply_one(&mut self.extra_right, &meta.extra_right);
        for (slot, m) in self.accessories.iter_mut().zip(&meta.accessories) {
            slot.order = m.order;
            slot.catalog = m.catalog.clone();
        }
    }
}

impl Default for PersonOutfit {
    fn default() -> Self {
        Self::new()
    }
}

/// Which IFF file holds a portrait bitmap persisted by `0x4e9000`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PortraitFile {
    /// A catalog resource file (index into `sims_content::Index::resources`).
    Resource(usize),
    /// A runtime-made character file (`Characters/User%05d.iff`,
    /// [`crate::characters::Character::file`]).
    Made(i32),
}
