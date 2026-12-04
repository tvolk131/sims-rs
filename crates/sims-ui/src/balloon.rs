//! The help balloons the live-mode panels open over the lot: a title,
//! a body of text, and up to two picture slots on a bevelled tile
//! background (`0x50f6f2`, `0x50fc30`, `0x510547`).
//!
//! The original keeps one balloon for the control panel (made by
//! `0x50f6f2`, set up by `0x50f7cd`) and gives it its text and pictures
//! when a control asks for help.
//!
//! The texts are the game's own and are read from the install
//! ([`Texts::load`]); none is kept here.

use crate::art::Art;
use crate::frame::{Frame, Rect};
use crate::household::{Relation, Work};
use crate::hud::{LABEL, id};
use crate::thumbnail::Thumbnails;
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::iff::Iff;
use sims_formats::strings::StringTable;

mod draw;
mod fade;
mod help;
#[cfg(test)]
mod tests;
mod texts;

pub use draw::{
    Balloon, composite, crop_face, draw, draw_with_alpha, draw_with_thumbnails, lay_out,
    slot_vertical,
};
pub use fade::{BalloonFadeState, FADE_DURATION_MS};
pub use help::{Help, JobGadget, Picture};
pub use texts::{Text, Texts, format_relation_full_name};

/// The balloon's background (UIGraphics 3008, `kCatalogPopupBackTiles`):
/// 36 by 36, cut in three each way into `TILE`-sized corners, edges and
/// a middle (`0x50fe18`).
pub const BACKGROUND: i32 = 3008;
/// How wide the balloon is (`0x50f7cd`).
pub const WIDTH: i32 = 559;
/// A third of the background's side.
const TILE: i32 = 12;
/// The title's font (`0x6f2aec`) and the body's (`0x6f2ae8`).
const TITLE_FONT: u8 = 10;
const BODY_FONT: u8 = 9;
/// The text's left and right edges, inside the balloon, with no picture
/// (`0x50fc30`): the right one is 530 in language 0x13, which is not
/// ported.
const TEXT_LEFT: i32 = 5;
const TEXT_RIGHT: i32 = 535;
/// What the balloon adds to its text's height, and its least height
/// (`0x50fd24`): text shorter than this less [`PADDING`] takes 103.
const PADDING: i32 = 24;
const MIN_HEIGHT: i32 = 127;
