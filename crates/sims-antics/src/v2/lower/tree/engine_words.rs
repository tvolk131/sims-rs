//! The engine's named words: object data, person data, definition fields, neighborhood words and frame locals.

use super::*;

/// The type of a named engine word.
#[derive(Clone, Copy)]
pub enum EngineWordTy {
    I16,
    ObjectId,
    /// A bitflags type by key (`std::flags`, or the untyped engine flags word).
    Flags(&'static str),
    /// An engine enum by key (`std::engine`). The word takes its enum's variants; unless the
    /// enum is one of [`STRICT_WORD_ENUM_KEYS`], it also keeps every raw `i16` use of the
    /// cell (see [`keeps_i16_uses`]).
    Enum(&'static str),
}

/// The engine word enums that keep v3.2 Wave 6B-2's strict rules (`facing`'s `Direction`,
/// `gender_kind`'s `PersonKind`): no arithmetic, compound stores or number patterns. Every
/// other engine word enum (Wave 6C-Types-1's `Posture`, `RouteResult`, `TimeOfDay`, ..) is
/// lenient and keeps the uses of the `i16` it was.
pub const STRICT_WORD_ENUM_KEYS: &[&str] = &[DIRECTION_KEY, PERSON_KIND_KEY];

/// Whether an engine word of type `ty` keeps every raw `i16` use of its cell (operands,
/// arithmetic, compound stores, number patterns): an `i16`, an engine `bitflags` word, or an
/// engine enum word outside [`STRICT_WORD_ENUM_KEYS`].
pub fn keeps_i16_uses(ty: EngineWordTy) -> bool {
    match ty {
        EngineWordTy::I16 | EngineWordTy::Flags(_) => true,
        EngineWordTy::ObjectId => false,
        EngineWordTy::Enum(key) => !STRICT_WORD_ENUM_KEYS.contains(&key),
    }
}

/// A named object-data or person-data word.
#[derive(Clone, Copy)]
pub struct EngineWord {
    pub index: u8,
    pub ty: EngineWordTy,
    /// Whether a script may store into it. The engine traps a store of a different value
    /// into object data words 2, 3 and 11, so those are read-only by name.
    pub writable: bool,
}

impl EngineWord {
    pub(in crate::v2::lower) fn value_type(self) -> ValueType {
        match self.ty {
            EngineWordTy::I16 => ValueType::I16,
            EngineWordTy::ObjectId => ValueType::ObjectId,
            EngineWordTy::Flags(key) => ValueType::Bitflags(key.to_owned()),
            EngineWordTy::Enum(key) => ValueType::Enum(key.to_owned()),
        }
    }
}

const fn word(index: u8, ty: EngineWordTy) -> EngineWord {
    EngineWord {
        index,
        ty,
        writable: true,
    }
}

const DIRECTION_KEY: &str = "enum::std::engine::Direction";
const PERSON_KIND_KEY: &str = "enum::std::engine::PersonKind";

/// Object-data words every object (Sims included) exposes by name: `self.broken` is
/// `self.data[15]`, read and written exactly like it. The indices and meanings are the
/// engine's (sims-vm `placement.rs`, `placement/find.rs`, `buy.rs`, `daily.rs`, `animator.rs`,
/// `tick.rs`, `primitives/find_best_object.rs`).
pub const OBJECT_DATA_WORDS: &[(&str, EngineWord)] = &[
    // The offset into the object's draw group (`self.graphic` named it first).
    ("graphic", word(0, EngineWordTy::I16)),
    // Facing, 0..7 in eighths of a turn clockwise from north.
    ("facing", word(1, EngineWordTy::Enum(DIRECTION_KEY))),
    // The object whose slot holds this one (read-only).
    (
        "container",
        EngineWord {
            index: 2,
            ty: EngineWordTy::ObjectId,
            writable: false,
        },
    ),
    // The levels the object may stand at.
    ("allowed_heights", word(4, EngineWordTy::Flags(HEIGHT_KEY))),
    // Which sides have a wall, relative to the facing (written by the engine).
    (
        "wall_adjacency",
        word(
            5,
            EngineWordTy::Flags("bitflags::std::flags::WallAdjacency"),
        ),
    ),
    // How much the object adds to (or, negative, takes from) the score of the room it stands
    // in; outdoors only a negative value counts (sims-sim `rooms.rs` `count_object`).
    ("room_impact", word(7, EngineWordTy::I16)),
    // Movement and intersection flags; any bitflags type converts (`std::flags::ObjectFlags`).
    ("flags", word(8, EngineWordTy::Flags(ANY_BITFLAGS))),
    // The wall-placement rules: a lenient engine `bitflags` word, like `wall_adjacency`. It
    // takes flag methods (`self.wall_placement.set(WallPlacement::NoCorner)`) and still every
    // numeric use (`self.wall_placement flag_set 5`, `self.wall_placement == 0`).
    (
        "wall_placement",
        word(
            13,
            EngineWordTy::Flags("bitflags::std::flags::WallPlacement"),
        ),
    ),
    // Nonzero makes the object an obstacle the route planner may cross at cost 10; at 0 it is
    // a hard obstacle (or left out, when people may pass it by `flags`). Only zero and nonzero
    // differ (sims-vm `routing/planner.rs` `COST`, 0x4817e9, 0x482599..0x4827b9).
    ("route_cost", word(10, EngineWordTy::I16)),
    // Broken (a broken object sells for half).
    ("broken", word(15, EngineWordTy::I16)),
    // A walk's pace: 0 walks, 1 runs (sims-vm `animator.rs` `PACE`: the walk's state and speed
    // run only at 1, its look-ahead at any nonzero value).
    (
        "pace",
        word(17, EngineWordTy::Enum("enum::std::engine::Pace")),
    ),
    // The lockout countdown (sims-vm `memory.rs` `LOCKOUT`, `autonomy.rs` `IN_USE`).
    ("in_use", word(25, EngineWordTy::I16)),
    // How a light source lights the lot: 1 casts a local light, which the room count marks on
    // the tiles around the object (its floor pools) and turns into a light that falls on the
    // people in its room; picking the object up clears those marks. The original's light
    // sources set it to 1 in their init and never change it (switching a lamp off sets `light`
    // to 0). The engine compares it with 1 and hands it to its light-map services as their
    // mode (sims-render `lot.rs` `gives_light`; legacy `lot_environment/objects.rs`,
    // `lot_placement.rs`).
    ("light_mode", word(16, EngineWordTy::I16)),
    // Weight, and the weight a container may hold.
    ("weight", word(27, EngineWordTy::I16)),
    ("support_strength", word(28, EngineWordTy::I16)),
    // The scores Find Best Object gives the object for each function (sims-vm
    // `primitives/find_best_object.rs`, the table at 0x44f641), by `.air`'s function names.
    ("prep_score", word(31, EngineWordTy::I16)),
    ("cook_score", word(32, EngineWordTy::I16)),
    ("surface_score", word(33, EngineWordTy::I16)),
    // Nonzero hides the object: a hidden person's motives do not decay (sims-vm `tick.rs`
    // `HIDDEN`).
    ("hidden", word(34, EngineWordTy::I16)),
    // Where the object may be placed: 0 anywhere, 1 only on tiles outside every enclosure,
    // 2 only inside one (sims-vm `placement/find.rs` `TILE_FLAG_RULE`, 0x433311; sims-sim
    // `rooms.rs` tile flag 4, 0x489260).
    (
        "outdoor_rule",
        word(30, EngineWordTy::Enum("enum::std::engine::OutdoorRule")),
    ),
    ("dispose_score", word(36, EngineWordTy::I16)),
    ("wash_dish_score", word(37, EngineWordTy::I16)),
    ("eating_surface_score", word(38, EngineWordTy::I16)),
    ("clean_score", word(39, EngineWordTy::I16)),
    // The second flags word.
    (
        "flags2",
        word(
            40,
            EngineWordTy::Flags("bitflags::std::flags::ObjectFlags2"),
        ),
    ),
    // The current (depreciated) value.
    ("value", word(41, EngineWordTy::I16)),
    // What the object may stand on.
    ("placement", word(42, EngineWordTy::Flags(PLACEMENT_KEY))),
    // Buy-mode flags.
    (
        "buy_flags",
        word(43, EngineWordTy::Flags("bitflags::std::flags::BuyFlags")),
    ),
    // The light the object gives. When `flags2` holds `LightSource` and the object stands on
    // the lot, the room count adds it to its room's lamp light (a window's to its window
    // light), and a lamp that gives light is drawn lit (sims-sim `rooms.rs` `count_object`,
    // sims-render `lot.rs` `gives_light`).
    ("light", word(51, EngineWordTy::I16)),
    // The object a Snap that did not fit collided with, or 0 (sims-vm `primitives/snap.rs`
    // `WORD_54`, 0x454e09..0x454e9b).
    ("snap_blocker", word(54, EngineWordTy::I16)),
    ("category", word(59, EngineWordTy::I16)),
    ("serving_surface_score", word(61, EngineWordTy::I16)),
    // How many people are using the object; buy mode sells only an unused one (sims-vm
    // `buy.rs` `DATA_USE_COUNT`, `lifecycle.rs`).
    ("use_count", word(62, EngineWordTy::I16)),
    ("gardening_score", word(64, EngineWordTy::I16)),
    ("wash_hands_score", word(65, EngineWordTy::I16)),
    // v2.36: the slot of its container the object is in, -1 in none (sims-vm
    // `placement/links.rs` `CONTAINER_SLOT`).
    ("container_slot", word(3, EngineWordTy::I16)),
    // Nonzero: the end of a route leaves the facing the walk had (it does not turn to the
    // path's last step, and the walk does not slow to a timed stop); the route's end clears
    // it (sims-vm `primitives/go_to_slot.rs` `WORD_9`, `animator.rs`).
    ("route_keeps_facing", word(9, EngineWordTy::I16)),
    // The date stamp the factory writes at creation, from the clock globals: year, month,
    // day, hour and minute (sims-vm `factory.rs`, kept on reset).
    ("year_made", word(45, EngineWordTy::I16)),
    ("month_made", word(46, EngineWordTy::I16)),
    ("day_made", word(47, EngineWordTy::I16)),
    ("hour_made", word(24, EngineWordTy::I16)),
    ("minute_made", word(21, EngineWordTy::I16)),
    // The rotation step, in eighths of a turn (sims-vm `buy.rs`, `buy/held.rs`).
    ("rotation_step", word(23, EngineWordTy::I16)),
    // The object's age in months, which the engine writes on reset and every day (sims-vm
    // `daily.rs` `MONTHS`).
    ("age_months", word(48, EngineWordTy::I16)),
    // How the last Snap that did not fit ended: 0 fit, 1 asked a person to make way, 2 off
    // the lot (sims-vm `primitives/snap.rs`).
    (
        "snap_result",
        word(52, EngineWordTy::Enum("enum::std::engine::SnapResult")),
    ),
    // The directions the object closes off, eight bits for directions 0 to 7 relative to
    // its facing (sims-vm `placement/find.rs` `CLOSED`, `routing/planner.rs`).
    (
        "closed_directions",
        word(
            53,
            EngineWordTy::Flags("bitflags::std::flags::ClosedDirections"),
        ),
    ),
    // Bit 0 set on two objects: they cannot share a tile (sims-vm `placement/find.rs`
    // `EXCLUSIVE`).
    ("tile_exclusive", word(63, EngineWordTy::I16)),
    // The number of slots the object holds, less one (sims-vm `factory.rs`, kept on reset).
    ("last_slot", word(67, EngineWordTy::I16)),
    // v3.3 Wave 7A-1: the object version its definition gives (OBJD word 49, byte 0x62),
    // which every reset copies in again (sims-vm `factory.rs` `word::DATA_58`, `reset`
    // 0x431be1). The engine reads it nowhere else; a script's write lasts until the next
    // reset.
    ("object_version", word(58, EngineWordTy::I16)),
    // v3.3 Wave 7I-1: nonzero, the scheduler also runs the object in a partial pass, one made
    // while the game is paused (global 17) or while globals 19 and 10 are both set. The engine
    // copies `data[60] != 0` into scheduler flag 2 when it refreshes the object's flags (when
    // it makes the object, on a visit, and when buy mode places it: sims-vm `factory.rs`
    // `refresh_flags`, 0x4457ef), and a partial pass skips an object without that flag
    // (`tick/scheduler.rs` `IN_PARTIAL`, 0x46d553). Only zero and nonzero differ.
    ("runs_while_paused", word(60, EngineWordTy::I16)),
];

/// Person-data words a Sim exposes by name: `sim.job_level` is `sim.person[57]`, read and
/// written exactly like it. The indices are the engine's (sims-vm `outfits.rs`, `caf.rs`,
/// `autonomy.rs`, `animate.rs`, `head.rs`, `people.rs`, `travel.rs`, `tick.rs`,
/// `routing/slot.rs`, `routing/planner.rs`, `primitives/go_to_slot.rs`, `primitives/idle.rs`).
pub const SIM_PERSON_WORDS: &[(&str, EngineWord)] = &[
    (
        "posture",
        word(0, EngineWordTy::Enum("enum::std::engine::Posture")),
    ),
    // Something for the interface to show over the Sim; the Sim's tick hands it over and
    // clears it (sims-vm `tick.rs` `REQUEST`).
    ("show_request", word(1, EngineWordTy::I16)),
    // The body suit (sims-vm `outfits.rs` `BODY_SUIT`).
    ("suit", word(8, EngineWordTy::I16)),
    // Outfit variant and left/right hand pieces (sims-vm `outfits.rs`).
    ("outfit_variant", word(21, EngineWordTy::I16)),
    ("hand_left", word(22, EngineWordTy::I16)),
    ("hand_right", word(23, EngineWordTy::I16)),
    // Nonzero draws the censor mosaic over the Sim; an animation's "censor" event writes it
    // (sims-vm `clip_events.rs`, 0x5912fd; sims-render `censor.rs`, 0x4ac707).
    ("censor", word(30, EngineWordTy::I16)),
    // Counted up every tick (sims-vm `tick.rs` `TICKS`).
    ("tick_count", word(27, EngineWordTy::I16)),
    // Nonzero stops the motives decaying (sims-vm `tick.rs` `NO_DECAY`).
    ("no_motive_decay", word(29, EngineWordTy::I16)),
    // The Sim's neighborhood record ID (sims-vm `autonomy.rs` `NEIGHBOR`, `travel.rs`).
    ("neighbor_id", word(31, EngineWordTy::I16)),
    // 0 for a member of the household that lives on the lot (sims-vm `tick.rs` `VISITOR`).
    ("visitor_kind", word(32, EngineWordTy::I16)),
    ("pets_outside", word(34, EngineWordTy::I16)),
    // Highest autonomy threshold of an interaction entry the Sim takes (sims-vm `autonomy.rs`).
    ("autonomy_level", word(36, EngineWordTy::I16)),
    // The side of an object or seat a route chose (sims-vm `routing/slot.rs`,
    // `primitives/go_to_slot.rs`; `std::flags::RouteSide`).
    (
        "route_side",
        word(37, EngineWordTy::Flags("bitflags::std::flags::RouteSide")),
    ),
    // Head-look target object, mode flags, limit flag, and countdown (sims-vm `head.rs`).
    ("head_target", word(41, EngineWordTy::I16)),
    ("head_mode", word(42, EngineWordTy::I16)),
    ("head_at_limit", word(44, EngineWordTy::I16)),
    ("head_countdown", word(45, EngineWordTy::I16)),
    ("job_type", word(56, EngineWordTy::I16)),
    // A child's school grade.
    ("job_level", word(57, EngineWordTy::I16)),
    // Skin tone index: 1 light, 2 dark, 3 medium (sims-vm `people.rs` `SKIN`, `caf.rs`).
    (
        "skin_tone",
        word(60, EngineWordTy::Enum("enum::std::engine::SkinTone")),
    ),
    ("family", word(61, EngineWordTy::I16)),
    // Result code written when a route finishes (sims-vm `primitives/go_to_slot.rs` `ROUTE_RESULT`).
    (
        "route_result",
        word(62, EngineWordTy::Enum("enum::std::engine::RouteResult")),
    ),
    // Sex and species.
    ("gender_kind", word(65, EngineWordTy::Enum(PERSON_KIND_KEY))),
    // Home lot/house number (sims-vm `travel.rs` `PERSON_HOME`).
    ("home_house", word(67, EngineWordTy::I16)),
    // Bit 0: bypasses room and collision checks (sims-vm `primitives/go_to_slot.rs` `NO_ROOM`).
    ("no_room", word(68, EngineWordTy::I16)),
    // Nonzero: nothing interrupts the Sim's idle (sims-vm `primitives/idle.rs`, the interrupt
    // test gives false at once).
    ("no_idle_interrupt", word(71, EngineWordTy::I16)),
    // Placement footprint extension mask set at route end (sims-vm `primitives/go_to_slot.rs`
    // `EXTENSION`, `routing/slot.rs` `WORD_73`).
    ("footprint_extension", word(73, EngineWordTy::I16)),
    // A date's link: the companion's word names the leader, the leader's names the companion
    // negated, 0 none. A store queues the date indicator.
    ("date_partner", word(77, EngineWordTy::I16)),
    // Fame, in half-stars.
    ("fame", word(81, EngineWordTy::I16)),
    // Bit 0: person is currently carried (sims-vm `routing/planner.rs` `CARRIED`,
    // `placement/find.rs` `PERSON_CARRIED`).
    ("carried", word(84, EngineWordTy::I16)),
    // v2.36: 0x7ae when the Sim's Init runs: the factory does not attach it to a neighborhood
    // record, and clears the word (sims-vm `person_factory.rs` `NO_ATTACH`).
    ("no_attach", word(25, EngineWordTy::I16)),
    // Nonzero: drawn when standing one floor above the floor in view (sims-vm `frame.rs`
    // `UPPER_LEVEL`).
    ("upper_level", word(40, EngineWordTy::I16)),
    // Job performance (the job panel's, sims-ui `household.rs` `PERFORMANCE`).
    ("job_performance", word(63, EngineWordTy::I16)),
    // 1 when the Sim stands on a pool tile of the lot, which a refresh writes; the clip
    // lookup and the walk's stop read it (sims-vm `animator/walk.rs`, `animator.rs`
    // `SPECIAL`).
    ("on_pool_tile", word(64, EngineWordTy::I16)),
    // Nonzero: a seated animator keeps its foreground clip (sims-vm `animator.rs`
    // `SEATED_HOLD`).
    ("seated_hold", word(78, EngineWordTy::I16)),
    // The fame score (sims-vm `tick/panels.rs`, `travel/trip.rs`; sims-ui `household.rs`
    // `FAME_SCORE`); `fame` is the half-stars.
    ("fame_score", word(80, EngineWordTy::I16)),
    // v3.2 Wave 6B-2: the interest scores, 0..=1000 (sims-ui `household.rs` `INTEREST_WORDS`,
    // the interests panel's order). A child's toys, aliens, pets and school interests are kept
    // in the words of travel, money, politics and sixties (46..=49).
    ("interest_exercise", word(13, EngineWordTy::I16)),
    ("interest_food", word(14, EngineWordTy::I16)),
    ("interest_parties", word(16, EngineWordTy::I16)),
    ("interest_style", word(20, EngineWordTy::I16)),
    ("interest_film", word(26, EngineWordTy::I16)),
    ("interest_travel", word(46, EngineWordTy::I16)),
    ("interest_money", word(47, EngineWordTy::I16)),
    ("interest_politics", word(48, EngineWordTy::I16)),
    ("interest_sixties", word(49, EngineWordTy::I16)),
    ("interest_weather", word(50, EngineWordTy::I16)),
    ("interest_sports", word(51, EngineWordTy::I16)),
    ("interest_music", word(52, EngineWordTy::I16)),
    ("interest_outdoors", word(53, EngineWordTy::I16)),
    ("interest_technology", word(54, EngineWordTy::I16)),
    ("interest_romance", word(55, EngineWordTy::I16)),
    // The sign of the zodiac, 1..=12, or 0 until the personality panel works it out
    // (sims-ui `household.rs` `ZODIAC`).
    ("zodiac", word(70, EngineWordTy::I16)),
    // The footprint extension the end of the next route gives `footprint_extension` (word 73);
    // Generic Sims Call 15 writes it from temp 0 (sims-vm `primitives/generic.rs` `COPIED`,
    // `primitives/go_to_slot.rs` `WORD_72`).
    ("next_footprint_extension", word(72, EngineWordTy::I16)),
    // v3.3 Wave 7I-1: the away badge. The work and school vehicles' away trees set it to 1
    // while the person is off the lot and clear it on return; a positive value marks the person
    // away, so a frozen home and an aborted away tree bring them back (sims-vm
    // `travel/eligibility.rs` `PERSON_AWAY_BADGE`, read by 0x4ea78c; `people.rs`,
    // `travel/frozen_home.rs`).
    ("away_badge", word(87, EngineWordTy::I16)),
];

/// v3.4 Wave 10E-1: person words lowering names that the lift does not write yet. The lift
/// (`sims-antics-lift` `engine_names.rs`) and the lint (`sims-antics-lint` `fields.rs`) read
/// [`SIM_PERSON_WORDS`] to spell and propose names, so a name there changes what they write;
/// these are kept apart until a lift wave writes them and the corpus is relifted, and then
/// move into [`SIM_PERSON_WORDS`]. Lowering reads both alike (`sim_person_word`).
pub const SIM_PERSON_WORDS_UNLIFTED: &[(&str, EngineWord)] = &[
    // How the person is drawn and heard (`std::flags::PersonEffects`: the tints, the hidden
    // markers over the head, the voice, the footsteps). A write releases the running
    // object's cached portraits (`sims-vm` `memory.rs`, 0x4538fd).
    (
        "effect_flags",
        word(
            74,
            EngineWordTy::Flags("bitflags::std::flags::PersonEffects"),
        ),
    ),
];

/// Read-only words of an object's definition, read through the stack object (`sims-vm`
/// `memory.rs` scope 21, the stack object's definition as words; the word meanings are the
/// engine's, `factory.rs` `word`): `object_type` is word 9 (2 for a person) and `sub_index`
/// word 11, a tile's place in its group (high byte, signed, its first offset; low byte its
/// second; -1 the group's catalog master).
///
/// v2.36 names more (sims-vm `factory.rs` `word`; word `i` is the definition's byte `2 * i`):
/// `base_graphic` (3) and `graphic_count` (4), the draw group's first graphic and how many
/// (sims-formats `behavior.rs`); `interaction_group` (8), a tile's group pairing number;
/// `group_id` (10), the multi-tile group, 0 for a single tile; `guid_low` and `guid_high`
/// (14, 15); `catalog_price` (18), which the factory copies to the object's `value`;
/// `dynamic_sprite_count` (65); `build_kind` (69), which room routing, placement and the
/// architecture value read; and `original_guid_low` (70), the low word of the GUID a made
/// Sim's definition was copied from (sims-sim `characters.rs` `ORIGINAL_GUID_WORDS`).
pub(in crate::v2::lower) fn definition_field(name: &str) -> Option<u8> {
    DEFINITION_FIELDS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, i)| i)
}

/// `definition_field`'s names and words, the one table lowering and the
/// `untyped_engine_field` lint share.
pub const DEFINITION_FIELDS: &[(&str, u8)] = &[
    ("base_graphic", 3),
    ("graphic_count", 4),
    ("interaction_group", 8),
    ("object_type", 9),
    ("group_id", 10),
    ("sub_index", 11),
    ("guid_low", 14),
    ("guid_high", 15),
    ("catalog_price", 18),
    ("dynamic_sprite_count", 65),
    ("build_kind", 69),
    ("original_guid_low", 70),
];

/// v3.4 Wave 10E-1: the neighborhood's data words `neighborhood.<name>` names, each the same
/// read-only cell as `neighborhood.data[N]` (scope 34, `sims-vm` `memory.rs`, 0x4531bf).
///
/// - `tutorial_house` (word 2): the tutorial house's number. While the tutorial flag
///   (`world.tutorial`, global 26) is set, the neighborhood's save writes the house played
///   there (sims-sim `neighborhood_store/record.rs` `write_back_world`, 0x4252cc); a family
///   that moves into that house clears it (sims-content `family_import.rs`).
pub(in crate::v2::lower) const NEIGHBORHOOD_WORDS: &[(&str, u8)] = &[("tutorial_house", 2)];

/// `h.neighbor.<name>`: a read-only cell of the neighborhood record the stack object names, as
/// `set_to_next(neighbor)` leaves it (`sims-vm` `memory.rs`).
///
/// - Scope 24, the record's fields, each 0 when the stack object names no record:
///   `person_on_lot` (0, the ID of the record's person on this lot, or 0), `in_selected_family`
///   (1), `age` (2, the record's person word 58), `friend_count` (5), `family_house` (6, the
///   house of the family that holds the record) and `family_friend_count` (9, the friend count
///   of the family the record's word 61 names). Fields 3 and 4 read 0, and 7 and 8 read
///   bits 0 and 1 of the family's flags; `neighbor.field[i]` reads any field.
/// - Scope 32, the record's person data, by the names a Sim's person words have
///   (`neighbor.family` is word 61) and as `neighbor.person[i]`. Naming no record is native
///   error 0x37.
pub(in crate::v2::lower) fn neighbor_cell(name: &str) -> Option<(String, ValueType)> {
    let field = |i: u8, ty| Some((format!("scope(24, {i})"), ty));
    match name {
        "person_on_lot" => field(0, ValueType::ObjectId),
        "in_selected_family" => field(1, ValueType::Bool),
        "age" => field(2, ValueType::I16),
        "friend_count" => field(5, ValueType::I16),
        "family_house" => field(6, ValueType::I16),
        "family_friend_count" => field(9, ValueType::I16),
        other => {
            sim_person_word(other).map(|w| (format!("scope(32, {})", w.index), w.value_type()))
        }
    }
}

/// `h.neighbor.field[i]` (scope 24, fields 0..=9) or `h.neighbor.person[i]` (scope 32, words
/// 0..=255).
pub(in crate::v2::lower) fn neighbor_indexed_scope(field: &str) -> Option<(u8, i64)> {
    match field {
        "field" => Some((24, 9)),
        "person" => Some((32, 255)),
        _ => None,
    }
}

/// The object-data word of a named object field (`broken` → 15).
pub(in crate::v2::lower) fn object_data_word(name: &str) -> Option<EngineWord> {
    OBJECT_DATA_WORDS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|&(_, w)| w)
}

/// The person-data word of a named Sim field (`job_level` → 57).
pub(in crate::v2::lower) fn sim_person_word(name: &str) -> Option<EngineWord> {
    SIM_PERSON_WORDS
        .iter()
        .chain(SIM_PERSON_WORDS_UNLIFTED)
        .find(|(n, _)| *n == name)
        .map(|&(_, w)| w)
}

/// The frame word `N` an `.air` operand names, written `local[N]`, `scope(25, N)` or as the
/// `#[slot(N)]` local `__slotN_<name>`; `None` for any other operand.
pub(super) fn frame_local_word(air_name: &str) -> Option<u16> {
    let digits = air_name
        .strip_prefix("local[")
        .and_then(|r| r.strip_suffix(']'))
        .or_else(|| {
            air_name
                .strip_prefix("scope(25,")
                .and_then(|r| r.strip_suffix(')'))
                .map(str::trim)
        })
        .or_else(|| air_name.strip_prefix("__slot")?.split('_').next())?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}
