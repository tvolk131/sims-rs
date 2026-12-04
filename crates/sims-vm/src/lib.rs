//! The SimAntics interpreter.
//!
//! [`Program::link`] gathers the code a lot's objects run: the global
//! behaviors, each object's own file and its semi-global file. Tree IDs
//! resolve the way the original's do, and [`Program::signature`] reproduces
//! the per-type signatures saves store, which checks the linking against the
//! original's own data.
//!
//! [`Interpreter`] runs that code against a [`sims_sim::World`]. An
//! object's thread is its saved stack of frames: [`Interpreter::step`]
//! executes the top frame's instruction, [`Interpreter::turn`] runs the
//! thread until it yields or returns, and [`Interpreter::run_tree`] runs a
//! tree on an object to completion. Primitives without an implementation,
//! and memory scopes over state the simulation doesn't hold yet, fail with
//! a [`Fault`] that names them.
//!
//! [`Interpreter::create`] is the original's object factory, and
//! [`Interpreter::remove_now`] and [`Interpreter::delete`] take an object
//! off the lot and destroy it. [`Interpreter::resize`],
//! [`Interpreter::clear`], [`Interpreter::read_types`],
//! [`Interpreter::reconcile_controllers`], [`Interpreter::assign_rooms`],
//! [`Interpreter::visit_objects`] and [`Interpreter::create_indicators`]
//! are the lot load's steps that run scripts or need the linked code.
//! Visiting an object can rebuild it, which takes it off its tile and
//! puts it back (`placement.rs`). Visiting a person gives it the fields
//! its neighborhood record keeps and resets it in its own way
//! (`people.rs`). [`Interpreter::update_rooms`] counts the rooms with the
//! objects that stand in them (`rooms.rs`). The load ends with
//! [`Interpreter::announce_house`], [`Interpreter::select_resident`],
//! [`Interpreter::go_live`] and [`Interpreter::before_frame`]
//! (`selection.rs`), which leave the lot as the first tick finds it.
//!
//! [`boot::Lot`] runs all of that for a house file, then one tick at a
//! time: what `sims boot` prints and what presentation crates watch.

mod animator;
mod autonomy;
pub mod boot;
mod both_ways;
mod build;
mod buy;
pub mod caf;
mod cancel;
mod clip_events;
pub mod coop;
mod daily;
pub mod dialog_non_modal;
mod error;
mod factory;
mod fault;
mod footsteps;
mod forget;
mod frame;
mod go_here;
mod group_factory;
mod head;
mod interpreter;
pub mod lifecycle;
mod load;
mod memory;
pub mod neighborhood_open;
mod neighborhood_requests;
mod object_uses;
mod objects;
pub mod orders;
mod outfits;
mod people;
mod person_factory;
mod pick;
mod placement;
pub mod play;
mod primitives;
mod program;
mod removal;
mod restore;
mod rooms;
mod routing;
mod selection;
pub mod sounds;
#[cfg(test)]
mod test_support;
mod tick;
pub mod travel;
mod visits;

pub use animator::snap_to_path;
pub use boot::{EventIconTrigger, SHOW_SITUATION_INFO_TREE};
pub use build::{
    ARCHITECTURE_BUDGET, BuildHistory, BuildPrices, DEFAULT_GRASS_PRICE, DEFAULT_POOL_PRICE,
    DEFAULT_ROOF_PATTERN, DEFAULT_TERRAIN_PRICE, DEFAULT_WATER_PRICE, FLAG_LOCKED, FloorDragMode,
    FloorPlan, GRASS_ARRAY, GRASS_RESTORED_VALUE, MAX_TERRAIN_SLOPE, PoolMode, PoolPlan,
    ROOF_META_ARRAY, RoofPitch, RoofPlan, RoofState, SPLIT_FLOOR_ID, TARGET_GRASS_ARRAY,
    TERRAIN_DIRT_GRASS, TerrainMode, TerrainPlan, ToolPrices, WALL_ASCENDING, WALL_CURSOR_GUID,
    WALL_DESCENDING, WALL_EAST, WALL_NORTH, WALL_SOUTH, WALL_WEST, WallCursor, WallDragMode,
    WallFace, WallPlan, WallPress, WallSegment, WallStyle, WallpaperDragMode, WallpaperPlan,
    WaterMode, WaterPlan, build_refund, is_buildable_tile, is_grass_tile_editable, is_pool_tile,
    is_terrain_vertex_editable, is_water_tile, plan_floor_edit, plan_pool_edit, plan_roof_edit,
    plan_roof_edit_with_base, plan_roof_pattern, plan_roof_pattern_with_base, plan_roof_pitch,
    plan_roof_pitch_with_base, plan_terrain_edit, plan_wall_drag, plan_wall_drag_in_view,
    plan_wall_drag_with_catalog, plan_wall_drag_with_definitions, plan_wallpaper_edit,
    plan_water_edit, preview_floor_on_world, preview_pool_on_world, preview_roof_on_world,
    preview_terrain_on_world, preview_wall_on_world, preview_wallpaper_on_world,
    preview_water_on_world, roof_state, roof_state_with_base, room_wallpaper_faces,
    snap_wall_corner, snap_wall_corner_in_view, snap_wall_corner_turned, terrain_vertex_height,
    wall_cursor_fine, wall_line_segments, wall_press_at, wall_room_box_segments,
    wall_segment_refund, wallpaper_cursor_facing, wallpaper_cursor_fine,
};
pub use buy::{
    BuyActionKind, BuyCursor, BuyPlacement, BuyPurchase, BuyRefusal, COMEANDSEE_GUID,
    CatalogSource, PointerBits, SellRefund, TILE_CURSOR_GUID, ToolClass, WallObjectSale,
    available_funds, default_buy_direction, panel_mode, snap_to_tile_centre,
};
pub use coop::{
    CoopBatchReport, CoopCommandStatus, CoopError, CoopFork, CoopVmContext,
    build_prices_from_install, cancel_uid_to_wire, menu_entry_to_pick_command,
    player_mode_to_panel_mode,
};
pub use dialog_non_modal::{NonModalAnswerError, NonModalDialog};
pub use error::Error;
pub use factory::{MAX_CREATION_DEPTH, TURN_BUDGET};
pub use fault::{Fault, Location, Trap, TrapKind};
pub use footsteps::FootstepFloors;
pub use frame::PanelMode;
pub use go_here::FLOOR_MARKER;
pub use interpreter::{Asked, Interpreter, MAX_STACK, Status, Stream};
pub use lifecycle::VmInstallCache;
pub use load::{INDICATORS, Reconciled, Roomed};
pub use memory::scope_name;
pub use objects::{READ_BEFORE_THE_FIRST_LOAD, SavedRead, read_before_the_first_load};
pub use people::{curve_table, persistent_fields, reload_profile};
pub use pick::{PickFor, PickPoint};
pub use primitives::dialog::{
    CALL_NEIGHBOR_CANCELLED, SPECIAL_PANEL_ACCEPTED, SPECIAL_PANEL_CANCELLED, SpecialPanelRequest,
    SpecialPanelResponse, SpecialPanels,
};
pub use primitives::primitive_name;
pub use primitives::ui_effect::{HeadlineIcon, SpecialEffect, UiEffectEvent};
pub use program::{
    Callback, Career, Careers, DEFINITION_WORDS, FAME_FILE, ICON_FILE, LABEL_FILE, Library,
    LibraryData, LoadedStrings, Program, Tree, fame_strings, icon_frames, labels_hold_no_token,
    load_library, loaded_order, sprite_frames, unported_strings,
};
pub use selection::selected;
pub use sounds::SoundEvent;
pub use tick::{
    Answer, Answers, Player, ScriptedPlayer, Shown, ShownSpecialPanel, SkippedFrame, TICK_BUDGET,
    TickError, Update,
};
pub use visits::Visited;

pub type Result<T> = std::result::Result<T, Error>;
