//! The live-mode control panel: the cluster of mode, camera and speed
//! controls at the bottom left, and the strip beside it with the
//! household's portraits, the mood gauge and the needs.
//!
//! The positions are the original's at 800 by 600. The old prototype
//! captured them from the running game's windows
//! (legacy-final:crates/sims-app/src/hud_cluster.rs and original_hud.rs); the
//! rest were measured on a screenshot of the original (see
//! `docs/decisions/`). At another size the cluster keeps to the bottom
//! left, the strip runs from it to the right edge, the needs keep to the
//! right edge and the strip's background stretches its last column, as
//! the original does when its window is wider than 800.

use crate::art::Art;
use crate::balloon::{self, Balloon, Help, JobGadget, Texts};
use crate::command::{
    Camera, Command, InventoryTab, Mode, Panel, Relations, Speed, VolumeChannel, Walls,
};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::house::{self, House};
use crate::household::{
    Faces, InventoryEntry, JobPanel, PetKind, PortraitBadge, Relation, Snapshot, Work, money,
};
use crate::needs_history;
use crate::options::{self, OptionsState, OptionsTexts};
use crate::thumbnail::Thumbnails;
use sims_content::ui_graphics::US_ENGLISH;
use sims_formats::bitmap::Image;

mod controls;
mod draw;
mod hit;
mod interests;
mod item;
mod layout;
mod live_strip;
mod panels;
mod relationships;
#[cfg(test)]
mod tests;
mod work;

pub use controls::{
    CameraState, ClockBlinkMode, Controls, FundsShown, Selected, clock_blink_mode,
    performance_blinks,
};
use draw::mood_bars;
pub use draw::{NEEDS, draw, draw_with_thumbnails, mood_segments};
pub use hit::{
    check_press, covers, disabled_panel, hovered, in_options_panel, in_subpanel, lit_relation,
    on_balloon, press, right_press, slider_at, slider_rect,
};
use interests::{
    ADULT_INTERESTS, CHILD_INTERESTS, draw_interest, draw_inventory_item, gifts, interests,
};
pub use interests::{clamp_pages, inventory_kind_matches_tab};
pub use item::{Align, Item, Kind, edit_modes_enabled, mode_enabled, speed_for};
use item::{Cell, GREEN, WithSize};
pub(crate) use item::{LABEL, rgb565};
pub use layout::{
    JobHelpPress, balloon_objects, fit, help_matches_snapshot, help_stays_open, layout,
    layout_with_options, layout_with_options_lot,
};
use live_strip::live_strip;
pub use live_strip::{portrait_at, portrait_block, relation_at};
use panels::{
    FAME_FRIENDS_BUTTON, FAME_LEVEL_BUTTON, FAME_SKILL_LABEL, HOUSE_TITLE, PET_SKILL_LABEL,
    PET_SKILLS_TITLE, Pointer, REPORT_CARD_GRADE_FONT, SKILL_PITCH, ZODIAC_FONT, ZODIAC_NAMES,
    draw_fame, draw_house, draw_personality, draw_pet_skills, draw_report_card, draw_skills,
    draw_zodiac, house_labels, job_layout, job_skill_button, job_title, trait_rows,
};
pub use panels::{JobLayout, personality_lift};
pub(crate) use panels::{native_tables, text_box_y};
pub use relationships::visible_relations;
use relationships::{draw_relation, relationships};
use work::{draw_portrait_badge, draw_work, job_friends_shown};
pub use work::{job_gadget_rect, job_gadget_rect_in};

/// The cluster's size, the size of its background (kUniversalBkgTGA).
pub const CLUSTER: [i32; 2] = [220, 183];
/// The strip's height in live mode, and in buy mode (kTallSubpanel).
pub const STRIP: i32 = 100;
pub const TALL_STRIP: i32 = 150;
/// How far from the strip's right end the needs gadget starts: its 108
/// pixels and the needs panel after it. Measured on the original's screen
/// (the old prototype used 388).
pub const NEEDS_WIDTH: i32 = 387;
/// The live subpanel's width at 800 by 600 (0x517d9e), and so how far
/// past the gadget's left edge it starts: at 800 by 600 that is the
/// strip's 300 (0x517e3d), one pixel under the gadget's right edge.
const SUBPANEL_WIDTH: i32 = 280;
const SUBPANEL_FROM_GADGET: i32 = NEEDS_WIDTH - SUBPANEL_WIDTH;

/// Resources the panel draws (`UIGraphics/Res_CPanel.h`).
pub mod id;

/// Optional / expansion-gated panel and help-balloon artwork loaded with
/// [`Art::load_optional`] so installs without later expansions still open cleanly.
pub const OPTIONAL_RESOURCES: [i32; 35] = [
    balloon::BACKGROUND,
    id::SOCIAL_POPUP,
    id::JOB_POPUP,
    id::FAME_RUNWAY,
    id::FAME_MOVIE_SET,
    id::FAME_MUSIC_VIDEO,
    id::FAME_BAR_FULL,
    id::FAME_BAR_EMPTY,
    id::FAME_FRIENDS,
    1600,
    1601,
    1602,
    1603,
    1604,
    1605,
    1606,
    1607,
    1608,
    1609,
    1610,
    1611,
    1612,
    1613,
    1614,
    1615,
    1616,
    1617,
    1618,
    id::INTEREST_BARS,
    id::INTEREST_BARS_BG,
    id::INVENTORY_GIFT_SORT,
    id::INVENTORY_MAGIC_SORT,
    id::INVENTORY_OTHER_SORT,
    id::REPLACEMENT_PORTRAIT,
    id::FOLLOW_MARKER,
];

/// Every resource the panel needs, for [`Art::load`]. The help
/// balloon's background, [`balloon::BACKGROUND`], is loaded apart with
/// [`Art::load_optional`]: without it the balloon shows its text alone.
pub const RESOURCES: [i32; 57] = [
    id::WALLS_DOWN,
    id::CUTAWAY,
    id::WALLS_UP,
    id::ROOF,
    id::PHOTO,
    id::BACK_PATCH,
    id::CLUSTER,
    id::STRIP,
    id::GAUGE,
    id::LIVE,
    id::BUY,
    id::BUILD,
    id::OPTIONS,
    id::ROTATE_RIGHT,
    id::ROTATE_LEFT,
    id::ZOOM_IN,
    id::ZOOM_OUT,
    id::FLOOR_DOWN,
    id::FLOOR_UP,
    id::PAUSE,
    id::NEEDS,
    id::PERSONALITY,
    id::HOUSE,
    id::JOB,
    id::RELATIONSHIPS,
    id::INTERESTS,
    id::GREEN_BARS,
    id::GIFTS,
    id::RED_BARS,
    id::TRAIT_FULL,
    id::TRAIT_EMPTY,
    id::SKILL_FULL,
    id::SKILL_EMPTY,
    id::RATING_EMPTY,
    id::CAREERS,
    id::SALARY,
    id::PERFORMANCE,
    id::FRIENDS_NEEDED,
    id::PAGE_BACK,
    id::PAGE_ON,
    id::FAMILY,
    id::FRIENDS,
    id::STARS,
    id::EVERYONE,
    id::FRIENDS_ICON,
    id::PINK_HEART,
    id::RED_HEART,
    id::TEMPLATE,
    id::NORMAL,
    id::FAST,
    id::ULTRA,
    id::LIVE_TRIM,
    id::BUY_TRIM,
    id::BUILD_TRIM,
    id::OPTIONS_TRIM,
    id::HELP,
    4918,
];

/// Half-period of the control-panel clock blink timer in microseconds:
/// 500 ms (`0x1f4` ms, `0x53b528`, `0x53b6f7`, `0x53b71e`), shared by both
/// pause blinking (state 2) and ultra-speed idle blinking (state 3).
pub const PAUSE_BLINK_US: u64 = 500_000;

/// The job panel performance blink's half period: `0x530530..0x5306c6`
/// starts it with `0x5306df(333)`, and the timer `0x52c659` re-arms with
/// the same period each time it flips the color.
pub const PERFORMANCE_BLINK_US: u64 = 333_000;

/// The performance text's color on the lit half of its blink: `[0x6f2ab0]`,
/// RGB (0, 202, 57) packed to 16 bits at `0x4ff43a`.
pub const PERFORMANCE_LIT: [u8; 3] = rgb565(0x0647);

/// How long a change of the funds keeps the old amount lit (`[panel +
/// 0x18c]` = 250 ms, set at `0x537fcd`), and then the new amount lit
/// (`[panel + 0x190]` = 200 ms, `0x537fd7`), before the box goes back to
/// its own color (`0x53af5f..0x53afea`).
pub const FUNDS_OLD_US: u64 = 250_000;
pub const FUNDS_NEW_US: u64 = 200_000;

/// The funds box's color while it is lit (`0x5e480a(1)`), measured on the
/// original's screen.
pub const FUNDS_LIT: [u8; 3] = rgb565(0x07ff);

/// The most the funds box shows: the funds' text is written from the
/// funds capped at 9,999,999 (`0x4cecf5`), and is not capped below.
pub const FUNDS_SHOWN_MAX: i32 = 9_999_999;
