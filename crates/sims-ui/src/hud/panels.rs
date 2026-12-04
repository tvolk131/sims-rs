//! The personality, zodiac, skills, pet skills, report card, fame and house sub-panels.

use super::*;
use crate::dialog::{BUTTON_HOVER, BUTTON_SELECTED};

/// The personality's labels in the panel's order (Live.iff STR# 131).
const TRAITS: [&str; 5] = ["Neat", "Outgoing", "Active", "Playful", "Nice"];
/// Pet personality labels in the panel's order (Live.iff STR# 170,
/// swapped in by `0x52157e..0x5215c0` when `person.data[65] > 1`).
const PET_TRAITS: [&str; 5] = ["Quiet", "Friendly", "Playful", "Smart", "Loyal"];
/// The labels' font (0x6f2ae4, font 8).
pub(super) const TRAIT_FONT: u8 = 8;
/// Where the bars end and start in the subpanel, and how far apart they
/// are (0x519cc8..0x519d20): 8 and 18 in most languages, 15 and 25 in
/// the tall ones ([`JobLayout::is_tall`], 0x519c5e..0x519cc6). The rows
/// go down from the top, `pitch` apart (0x4ebdfa).
const TRAITS_RIGHT: i32 = 202;
const TRAITS_TOP: i32 = 8;
const TRAITS_PITCH: i32 = 18;
const TALL_TRAITS_TOP: i32 = 15;
const TALL_TRAITS_PITCH: i32 = 25;
/// How far language 0x13 moves the last row right (0x519d6c..0x519dd2):
/// its rect's left 25 in (vtable `+0x60`), then 3 more as it is moved
/// to its rect's new left plus 3 (0x4cb0bb).
const LAST_ROW_SHIFT: i32 = 25 + 3;

/// A personality row laid out (0x519c5e..0x519dd7, 0x521491): the
/// label's box, which is also the row's hit test (`+0x1e8`), and where
/// the bar goes. The label is right aligned in its box and goes
/// [`personality_lift`] above the box's top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TraitRow {
    pub label: Rect,
    pub bar: [i32; 2],
}

/// The five personality rows in the subpanel `panel` in `language`
/// (the game's language byte), or `None` without the labels' font or
/// the bars. The tall languages' tables apply only where [`tall_panel`].
///
/// Every row's label box is as wide as the widest human label plus 3
/// (`0x51e062..0x51e0c9`, `0x52144a`); its bar starts 3 after that, and
/// the bars end at [`TRAITS_RIGHT`]. In language 0x13 (tall, so only
/// where [`tall_panel`]) the last row is measured again on its own after
/// the rows are laid out (0x519d77..0x519dbd): its box is its own
/// label's measure plus 3, its
/// bar 3 after that, and the row goes [`LAST_ROW_SHIFT`] right of where
/// the others start. It measures the human label it was made with: a
/// pet's labels are swapped in later without resizing (0x52157e).
pub(super) fn trait_rows(art: &Art, panel: Rect, language: u8) -> Option<[TraitRow; 5]> {
    let font = art.font(TRAIT_FONT)?;
    let empty = art.image(id::TRAIT_EMPTY)?;
    let [empty_w, empty_h] = [empty.width, empty.height].map(|v| i32::try_from(v).unwrap_or(0));
    let widest = TRAITS.iter().map(|t| font.box_width(t)).max().unwrap_or(0);
    // 0x5214e1, 0x52152f: the font's 0x70 method (0x60b927), the row
    // under an "A", not the line's height.
    let line = font
        .char_box('A')
        .map_or(font.line_height, |[_, bottom]| bottom);
    let (text_y, bar_y) = if line < empty_h {
        ((empty_h - line) / 2, 0)
    } else {
        (0, (line - empty_h) / 2)
    };
    let row_h = font.line_height.max(empty_h);
    let width = |label: i32| label.saturating_add(empty_w.saturating_add(3 + 3));
    let label = widest.saturating_add(3);
    let left = panel
        .x
        .saturating_add(TRAITS_RIGHT.saturating_sub(width(label)));
    let tall = tall_panel(panel, language);
    let (top, pitch) = if tall {
        (TALL_TRAITS_TOP, TALL_TRAITS_PITCH)
    } else {
        (TRAITS_TOP, TRAITS_PITCH)
    };
    Some(std::array::from_fn(|n| {
        let top = panel.y.saturating_add(top + pitch * n as i32);
        let (left, label) = if tall && language == 0x13 && n == 4 {
            (
                left.saturating_add(LAST_ROW_SHIFT),
                font.box_width(TRAITS[n]).saturating_add(3),
            )
        } else {
            (left, label)
        };
        TraitRow {
            // The hit test's text box is moved down with the text
            // (0x521508, 0x52150e).
            label: Rect::new(left, top.saturating_add(text_y), label, row_h),
            bar: [left.saturating_add(label + 3), top.saturating_add(bar_y)],
        }
    }))
}

/// Draws the personality bars (0x51df31, 0x521491, 0x5211bd) in the
/// subpanel `panel`. Each bar is a label and an empty bar with the full
/// one drawn over it, cut to 4 pixels a point. Every bar's label is as
/// wide as the widest human label (`0x51e062..0x51e0c9`, `0x52144a`;
/// `0x52157e` swaps pet text without resizing), plus 3, and its bar
/// starts 3 after that; the bars end at [`TRAITS_RIGHT`]. The shorter of
/// the label's line and the bar is centred on the other. A trait is
/// `value / 100` points, 0 to 10.
///
/// The height compared is the row under an "A" (0x60b927).
///
/// Each label is a text gadget (0x520b18) made with 4 states
/// (0x520f8b..0x520f91), right aligned (align 2, 0x5213c5) in a box the
/// widest label's measure (0x60b7e2, [`Font::box_width`]) plus 3 wide,
/// drawn in the 4-state text table's colour for the row's state
/// (0x521375..0x521394, [`label_colour`]): the row gadget is the label
/// and its bar, as high as the taller of the font's line and the empty
/// bar (0x520fbd..0x520fcb), and picks its state on every draw
/// (0x521248 -> 0x5e3b40). Its own hit test (0x521749..0x521785) is
/// only its text box (`+0x1e8`, set by 0x521491 to the widest label's
/// box from 0x52144a: its measure plus 3 wide, the row high, then moved
/// down with the text where the bar is taller than the "A", 0x521508),
/// so the pointer over the bar hovers nothing.
///
/// In language 0x13 the text goes 3 pixels higher in the row
/// (0x5213aa..0x5213b9, [`personality_lift`]). `language` is the game's
/// language byte (`[[0x6e48bc]+0x64]`); the rows are laid out for it by
/// [`trait_rows`].
///
/// A row whose balloon is open (`open`, [`Help::Trait`]) draws pressed
/// ([`latch_colour`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_personality(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    values: &[i16; 5],
    pet: bool,
    pointer: Pointer,
    language: u8,
    open: Option<u8>,
) {
    let (Some(font), Some(empty), Some(full), Some(rows)) = (
        art.font(TRAIT_FONT),
        art.image(id::TRAIT_EMPTY),
        art.image(id::TRAIT_FULL),
        trait_rows(art, panel, language),
    ) else {
        return;
    };
    let full_w = i32::try_from(full.width).unwrap_or(0);
    let full_h = i32::try_from(full.height).unwrap_or(0);
    // The lift moves only the paint's copy of the text box.
    let lift = personality_lift(language);
    let names = if pet { &PET_TRAITS } else { &TRAITS };
    for (n, ((name, value), row)) in names.iter().zip(values).zip(rows).enumerate() {
        let label = row.label;
        let x = label
            .x
            .saturating_add(label.width.saturating_sub(font.box_width(name)));
        let colour = latch_colour(label, pointer, open == Some(n as u8));
        font.draw(frame, name, [x, label.y.saturating_sub(lift)], colour);
        let at = row.bar;
        frame.draw_all(empty, at);
        let points = i32::from(*value / 100).clamp(0, 10);
        if points > 0 {
            // The full bar goes a pixel above the empty one (0x5212b2).
            let source = Rect::new(0, 0, (points * 4).min(full_w), full_h);
            frame.draw(full, source, [at[0], at[1].saturating_sub(1)]);
        }
    }
}

/// How many pixels higher the personality labels' text goes in
/// `language`, the game's language byte: 3 in language 0x13, whose
/// draw takes 3 off the text box's top and bottom (0x5213aa..0x5213b9),
/// else none. The port runs in US English, where it is 0.
pub fn personality_lift(language: u8) -> i32 {
    if language == 0x13 { 3 } else { 0 }
}

/// The pointer as the panel's text gadgets see it: where it is, and
/// where its button went down while the button is held
/// ([`Controls::pointer`], [`Controls::pointer_down`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Pointer {
    pub at: Option<[i32; 2]>,
    pub down: Option<[i32; 2]>,
}

impl Pointer {
    pub fn of(controls: &Controls) -> Self {
        Self {
            at: controls.pointer,
            down: controls.pointer_down,
        }
    }
}

/// The colour of a 4-state text gadget's text at `rect` (a base gadget,
/// `0x5e3844`, type 0, made with 4 states): the 4-state table's entry
/// (0x4ff509..0x4ff538, read through 0x5e4288) for the state 0x5e3b40
/// picks.
///
/// - **Pressed** (cyan, state 1, `+0xe0`): the button went down on the
///   gadget (0x5e4478 takes the mouse, 0x5d9a03, and presses it,
///   0x5e44dd) and the pointer is over it; leaving unpresses it and
///   coming back presses it again while the button is held (0x5e475c,
///   0x5e46bb), and letting go unpresses it (0x5e45ca).
/// - **Hovered** (white, state 2, `+0x169`): the pointer is over it
///   (0x5e46bb sets it through 0x4cc835, 0x5e475c clears it), with no
///   button held on another gadget, which then has the mouse.
/// - Otherwise the normal colour, [`LABEL`] (0xc679).
///
/// The gadgets are enabled (`+0x168`, set by 0x5e3844), so the disabled
/// colour does not arise.
///
/// This is the momentary button the zodiac box is (it keeps mode 0).
/// The personality rows and the house labels latch: [`latch_colour`].
pub(super) fn label_colour(rect: Rect, pointer: Pointer) -> [u8; 3] {
    let over = pointer.at.is_some_and(|[x, y]| rect.contains(x, y));
    match pointer.down {
        _ if !over => LABEL,
        Some([x, y]) if rect.contains(x, y) => BUTTON_SELECTED,
        Some(_) => LABEL,
        None => BUTTON_HOVER,
    }
}

/// The colour of a latching 4-state label at `rect`: a personality row
/// (mode 2, notification mode 1, 0x521010..0x52101a) or a house label
/// (mode 1, notification mode 1, 0x52e025..0x52e036). `latched` is
/// whether the label's balloon is open.
///
/// Both tell their panel on the press (0x5e4478, notification modes 1
/// and 2), and the panel opens, replaces or closes the label's balloon
/// there (0x51bf4b..0x51bfb3, 0x52e857..0x52e9ab). The gadget's press
/// (`+0xe0`) follows the balloon:
///
/// - A press on a label whose balloon is shut presses it: a row toggles
///   (mode 2, 0x5e4478), a house label presses (mode 1), and the house
///   panel lets go of every other label (0x52e89f..0x52e8cd).
/// - A press on a label whose balloon is open shuts the balloon, whose
///   detach lets go of the label (0x50fb7f -> 0x510718); a row's own
///   toggle has let go of it already.
/// - Neither lets go when the pointer leaves or the button comes up:
///   notification mode 1 keeps the press (0x5e47a8..0x5e47b5,
///   0x5e45a4..0x5e45b2).
///
/// So the label is pressed (state 1, cyan, 0x5e3bea..0x5e3bf7, whatever
/// the hover) while its balloon is open, and otherwise hovered (white)
/// while the pointer is over it with no button held on another gadget.
///
/// **Kept:** a row toggles again each time the pointer comes back over it
/// while the button is still held (0x5e46bb, mode 2) with no balloon
/// change; the port shows the balloon's state.
pub(super) fn latch_colour(rect: Rect, pointer: Pointer, latched: bool) -> [u8; 3] {
    if latched {
        return BUTTON_SELECTED;
    }
    let over = pointer.at.is_some_and(|[x, y]| rect.contains(x, y));
    match pointer.down {
        _ if !over => LABEL,
        Some([x, y]) if !rect.contains(x, y) => LABEL,
        _ => BUTTON_HOVER,
    }
}

/// The signs of the zodiac, Aries first (UIText.iff STR# 164, strings 1
/// to 12, read by 0x48410b), and their font (0x6f2af4).
pub(super) const ZODIAC_NAMES: [&str; 12] = [
    "Aries",
    "Taurus",
    "Gemini",
    "Cancer",
    "Leo",
    "Virgo",
    "Libra",
    "Scorpio",
    "Sagittarius",
    "Capricorn",
    "Aquarius",
    "Pisces",
];
pub(super) const ZODIAC_FONT: u8 = 12;

/// The personality panel's sign of the zodiac (0x51cd11..0x51cdfe): a
/// text box sized to the name and the font's line, 5 from the panel's
/// left and 5 above its bottom, the name centred in it as a text box's
/// is ([`text_box_y`]). The box is made at 0x519dd7..0x519e65 with 4
/// states (0x519e44..0x519e51) and no table of its own, so it draws in
/// the 4-state text colours' normal 0xc679 (0x5e3ed0..0x5e3ee5),
/// centred in a box the name's measure wide (0x51cd7f..0x51cdcc). The
/// base draw picks its state on every draw (0x5e3d17 -> 0x5e3b40), so
/// the name is white while hovered and cyan while pressed
/// ([`label_colour`]), over the box: the name's box measure
/// ([`Font::box_width`], `+0x68`) wide and the line high.
pub(super) fn draw_zodiac(frame: &mut Frame, art: &Art, panel: Rect, sign: u8, pointer: Pointer) {
    let Some(font) = art.font(ZODIAC_FONT) else {
        return;
    };
    let name = ZODIAC_NAMES[usize::from(sign.clamp(1, 12) - 1)];
    let line = font.line_height;
    let top = panel.y.saturating_add(panel.height - line - 5);
    let left = panel.x.saturating_add(5);
    let colour = label_colour(Rect::new(left, top, font.box_width(name), line), pointer);
    font.draw(frame, name, [left, text_box_y(font, top, line)], colour);
}

/// Where the original's text box (0x5e3f3c..0x5e3f78) draws its line in
/// a box `height` high from `top`: centred by the box the font gives an
/// "A" ([`Font::char_box`]), not by the line, the odd pixel truncated
/// toward zero.
pub(crate) fn text_box_y(font: &Font, top: i32, height: i32) -> i32 {
    let [a_top, a_bottom] = font.char_box('A').unwrap_or([0, font.line_height]);
    top.saturating_add((height - (a_bottom - a_top)) / 2 - a_top)
}

/// The job panel's title, from the subpanel (0x530340), and where the
/// tall languages put it (0x53034b, [`JobLayout::is_tall`]).
pub(super) const JOB_TITLE: [i32; 2] = [35, 3];
pub(super) const TALL_JOB_TITLE: [i32; 2] = [13, 8];

/// How high a subpanel of the tall languages' Live strip is: the strip
/// is `4918`'s 150 (`0x509db8..0x509dc9`), not 100.
pub(super) const TALL_SUBPANEL_HEIGHT: i32 = 150;

/// Whether the subpanel `panel` is laid out with the tall languages'
/// tables in `language` (0x4cfde1). They go with the tall strip, whose
/// subpanels are [`TALL_SUBPANEL_HEIGHT`] high: the port draws the
/// 100-high strip in every language, and a tall table in a 100-high
/// subpanel would put rows and labels below the screen, so a subpanel
/// shorter than the tall strip's keeps the western tables. The tall
/// tables take over by themselves where a subpanel is that high.
pub(super) fn tall_panel(panel: Rect, language: u8) -> bool {
    JobLayout::is_tall(language) && panel.height >= TALL_SUBPANEL_HEIGHT
}

/// The job panel's tables for the subpanel `panel` in `language`:
/// [`JobLayout::for_language`] where [`tall_panel`], else
/// [`JobLayout::WESTERN`].
pub(super) fn job_layout(panel: Rect, language: u8) -> JobLayout {
    if tall_panel(panel, language) {
        JobLayout::for_language(language)
    } else {
        JobLayout::WESTERN
    }
}

/// Where the job panel's title goes in the subpanel `panel` in
/// `language` ([`JOB_TITLE`], [`TALL_JOB_TITLE`] where [`tall_panel`]).
pub(super) fn job_title(panel: Rect, language: u8) -> [i32; 2] {
    if tall_panel(panel, language) {
        TALL_JOB_TITLE
    } else {
        JOB_TITLE
    }
}
/// The job panel's skill labels, in a western language (Live.iff STR#
/// 136, strings 1 to 6).
const SKILL_NAMES: [&str; 6] = [
    "Cooking",
    "Mechanical",
    "Charisma",
    "Body",
    "Logic",
    "Creativity",
];
/// The skill labels' font (0x6f2ae0) and the boxes they are right
/// aligned in: 62 by 16 at the label table's origins ([`JobLayout`],
/// 0x6f4420, which starts them at (93, 6), 15 apart). On the original's
/// screen the text is a pixel higher than a 16-high box at 6 centres
/// it: the box is taken [`SKILL_LABEL_RAISE`] above the table's origin
/// (measured in US English; what sizes the boxes is not found).
pub(super) const SKILL_FONT: u8 = 7;
const SKILL_LABEL_SIZE: [i32; 2] = [62, 16];
const SKILL_LABEL_RAISE: i32 = 1;
/// The skill labels as buttons, where `0x6f4420` puts them: 62 by 16 from
/// (93, 6), 15 apart.
#[cfg(test)]
pub(super) const JOB_SKILL_BUTTON: [i32; 4] = [
    JobLayout::WESTERN.skill_labels[0][0],
    JobLayout::WESTERN.skill_labels[0][1],
    SKILL_LABEL_SIZE[0],
    SKILL_LABEL_SIZE[1],
];

/// Skill `n`'s label as a button in the job subpanel `panel` for
/// `layout` (62 by 16 from (93, 6), 15 apart, in the western tables).
pub(super) fn job_skill_button(layout: &JobLayout, panel: Rect, n: usize) -> Rect {
    let [x, y] = layout.skill_labels[n];
    let [w, h] = SKILL_LABEL_SIZE;
    Rect::new(panel.x.saturating_add(x), panel.y.saturating_add(y), w, h)
}
/// The first skill bar, from the subpanel; the others are 15 below each
/// other (0x6f4300).
#[cfg(test)]
pub(super) const SKILL_BAR: [i32; 2] = JobLayout::WESTERN.skill_bars[0];
/// The rows' pitch, which the pet and fame panels' tables share.
pub(super) const SKILL_PITCH: i32 = 15;

/// Where the job panel puts its skill labels, skill bars and left-column
/// gadgets, in the subpanel. The panel's constructor picks the tables by
/// the game's language (`0x52f40b..0x52f515`): a western language keeps
/// the tables as they start, 15 apart ([`JobLayout::WESTERN`]), and the
/// languages of [`JobLayout::is_tall`] copy in taller ones, 20 apart, from
/// the tables the static initializers fill (`0x52ea21..0x52eec8`).
///
/// The HUD lays the panel out with the tables for
/// [`Controls::language`] (US English, [`JobLayout::WESTERN`], by
/// default). The left column's gadgets after the first are moved under
/// the one before as their fonts need (`0x52fe37`,
/// [`job_gadget_rect_in`]), whatever the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobLayout {
    /// The six skill labels' origins (`0x6f4420`).
    pub skill_labels: [[i32; 2]; 6],
    /// The six skill bars' origins (`0x6f4300`).
    pub skill_bars: [[i32; 2]; 6],
    /// The left column's four gadgets: their origins (`0x6f4270`) and
    /// sizes (`0x6f4210`), as `[x, y, width, height]`.
    pub gadgets: [[i32; 4]; 4],
}

impl JobLayout {
    /// The tables as they start (`0x52ea21`, `0x52ec73`, `0x52edc3`,
    /// `0x52ee92`).
    pub const WESTERN: Self = Self {
        skill_labels: Self::column(93, 6, 15),
        skill_bars: Self::column(157, 7, 15),
        gadgets: [
            [3, 4, 95, 45],
            [3, 45, 95, 15],
            [3, 65, 95, 15],
            [3, 85, 95, 15],
        ],
    };

    /// Six points from `(x, y)`, `pitch` apart down the panel.
    const fn column(x: i32, y: i32, pitch: i32) -> [[i32; 2]; 6] {
        let mut points = [[0; 2]; 6];
        let mut n = 0;
        while n < 6 {
            points[n] = [x, y + pitch * n as i32];
            n += 1;
        }
        points
    }

    /// Whether the job panel takes the taller tables in `language`, the
    /// game's language byte (`0x4cfde1`: `0xF`, `0x11`, `0x12`, `0x13`
    /// and `0x14`).
    pub fn is_tall(language: u8) -> bool {
        matches!(language, 0x0F | 0x11..=0x14)
    }

    /// The tables the panel uses in `language` (`0x52f418..0x52f515`).
    /// The skill labels have one table for each of four languages and
    /// another for the rest (`0x6f4330`, `0x6f4360`, `0x6f43c0`,
    /// `0x6f4390`, else `0x6f43f0`). The skill bars have one
    /// (`0x6f42d0`). The gadgets' origins have one for language `0x13`
    /// (`0x6f4230`) and another for the rest (`0x6f4250`), and their sizes
    /// one (`0x6f41f0`).
    pub fn for_language(language: u8) -> Self {
        if !Self::is_tall(language) {
            return Self::WESTERN;
        }
        let skill_labels = match language {
            0x14 => Self::column(93, 21, 20),
            0x13 => Self::column(91, 15, 20),
            0x12 => Self::column(93, 17, 20),
            0x0F => Self::column(93, 20, 20),
            _ => Self::column(93, 15, 20),
        };
        let first = if language == 0x13 { 15 } else { 25 };
        Self {
            skill_labels,
            skill_bars: Self::column(157, 19, 20),
            gadgets: [
                [10, first, 95, 100],
                [10, 65, 95, 20],
                [10, 95, 95, 20],
                [10, 115, 95, 20],
            ],
        }
    }
}

/// The job panel's skills as the original draws them (0x5301ca). Each
/// skill's label and empty bar, then the full bar over it cut to 4
/// pixels a point (at 10 points, all of it). Where the next level of
/// the career needs more of a skill, its label is underlined (0x5e4c01
/// sets the label's font flag 4) and a line marks the need: down the
/// bar at the need, and along the bar's bottom from 16 pixels left of
/// the bar to it, in the labels' color (0x6f2a94).
pub(super) fn draw_skills(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    skills: &[i16; 6],
    needs: &[i32; 6],
    layout: &JobLayout,
) {
    let (Some(font), Some(empty), Some(full)) = (
        art.font(SKILL_FONT),
        art.image(id::SKILL_EMPTY),
        art.image(id::SKILL_FULL),
    ) else {
        return;
    };
    let full_w = i32::try_from(full.width).unwrap_or(0);
    let full_h = i32::try_from(full.height).unwrap_or(0);
    for (n, ((name, skill), need)) in SKILL_NAMES.iter().zip(skills).zip(needs).enumerate() {
        let bar = [
            panel.x.saturating_add(layout.skill_bars[n][0]),
            panel.y.saturating_add(layout.skill_bars[n][1]),
        ];
        frame.draw_all(empty, bar);
        let points = i32::from(*skill / 100).clamp(0, 10);
        let width = points * 4;
        if points > 0 {
            let cut = if width <= full_w && points != 10 {
                width
            } else {
                full_w
            };
            frame.draw(full, Rect::new(0, 0, cut, full_h), bar);
        }
        let label = job_skill_button(layout, panel, n);
        let label = Rect::new(
            label.x,
            label.y.saturating_sub(SKILL_LABEL_RAISE),
            label.width,
            label.height,
        );
        let at = [
            label.x.saturating_add(label.width - font.box_width(name)),
            label
                .y
                .saturating_add((label.height - font.line_height) / 2),
        ];
        if *need <= 0 {
            font.draw(frame, name, at, LABEL);
            continue;
        }
        font.draw_underlined(frame, name, at, LABEL);
        let mark = bar[0]
            .saturating_add((*need / 100).saturating_mul(4))
            .saturating_sub(1);
        let bottom = bar[1].saturating_add(full_h - 1);
        frame.fill(Rect::new(mark, bar[1], 1, full_h), LABEL);
        frame.fill(
            Rect::new(
                bar[0].saturating_sub(16),
                bottom,
                mark.saturating_sub(bar[0].saturating_sub(16))
                    .saturating_add(1),
                1,
            ),
            LABEL,
        );
    }
}

/// The pet skills panel's title position (`0x531b7a..0x531bbf`,
/// `0x5326a9..0x5326d4`), labels (`Live.iff STR# 171`, `0x532262..0x532285`),
/// label boxes (`0x6f4518`, `0x66 x 0x10` right-aligned in font 7), and bar
/// origins (`0x6f4488`, pitch 15).
pub(super) const PET_SKILLS_TITLE: [i32; 2] = [13, 8];
const DOG_SKILL_NAMES: [&str; 3] = ["House Breaking", "Tricks", "Obedience"];
const CAT_SKILL_NAMES: [&str; 3] = ["Hunting", "Tricks", "Obedience"];
pub(super) const PET_SKILL_LABEL: [i32; 4] = [103, 25, 102, 16];
const PET_SKILL_BAR: [i32; 2] = [207, 27];

/// Draws the Dog (`0x5319f8..0x531b5c`) or Cat (`0x532512..0x532676`)
/// Pet Skills panel in `panel`: three right-aligned labels and skill bars
/// using `id::SKILL_EMPTY` (4920) and `id::SKILL_FULL` (4901) for
/// `person.data` words `[10, 12, 11]` (`0x66e360`).
pub(super) fn draw_pet_skills(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    kind: PetKind,
    skills: &[i16; 3],
) {
    let (Some(font), Some(empty), Some(full)) = (
        art.font(SKILL_FONT),
        art.image(id::SKILL_EMPTY),
        art.image(id::SKILL_FULL),
    ) else {
        return;
    };
    let full_w = i32::try_from(full.width).unwrap_or(0);
    let full_h = i32::try_from(full.height).unwrap_or(0);
    let names = match kind {
        PetKind::Dog => &DOG_SKILL_NAMES,
        PetKind::Cat => &CAT_SKILL_NAMES,
    };
    for (n, (name, skill)) in names.iter().zip(skills).enumerate() {
        let row = SKILL_PITCH * n as i32;
        let bar = [
            panel.x.saturating_add(PET_SKILL_BAR[0]),
            panel.y.saturating_add(PET_SKILL_BAR[1] + row),
        ];
        frame.draw_all(empty, bar);
        let points = i32::from(*skill / 100).clamp(0, 10);
        let width = points * 4;
        if points > 0 {
            let cut = if width <= full_w && points != 10 {
                width
            } else {
                full_w
            };
            frame.draw(full, Rect::new(0, 0, cut, full_h), bar);
        }
        let [x, y, w, h] = PET_SKILL_LABEL;
        let label = Rect::new(
            panel.x.saturating_add(x),
            panel.y.saturating_add(y + row),
            w,
            h,
        );
        let at = [
            label.x.saturating_add(label.width - font.box_width(name)),
            // 0x53180d..0x531826, 0x5321e7..0x532200, 0x5e3f0d..0x5e4053:
            // text rect local top is 0 and the renderer draws directly at it.
            label.y,
        ];
        font.draw(frame, name, at, LABEL);
    }
}

/// The Child Report Card subpanel's title font (`0x6f2aec` = font 10) and
/// centered grade button font (`0x6f2b0c` = font 18, `0x532bb1`).
const REPORT_CARD_TITLE_FONT: u8 = 10;
pub(super) const REPORT_CARD_GRADE_FONT: u8 = 18;
const REPORT_CARD_TITLE: &str = "Report Card";

/// Draws the Child Report Card subpanel (`[esi + 0x124]`, `0x532d47..0x532e63`):
/// title `"Report Card"` in font 10 at `(panel.x, panel.y)` (western), and
/// the child's grade (`work.iff STR# 4097` or `"No cJob Object!"`) inside
/// its `cTSWinButton` (`[esi + 0xf8]`, `0x532c08..0x532c4a`: width = `panel.width`,
/// height = `font.line_height`, `y = (panel.height - font.line_height) / 2`),
/// drawn by `cTSWinButton::Draw` (`0x5e3f3c..0x5e4017`) centered horizontally
/// by `font.box_width` and vertically by the `'A'` glyph box ([`text_box_y`]).
///
/// **Not drawn:** the 333 ms blink for grades `>= 10` (`0x532de9 -> 0x5306df`,
/// same blink button as the Adult Job panel's performance).
pub(super) fn draw_report_card(frame: &mut Frame, art: &Art, panel: Rect, grade: &str) {
    if let Some(font) = art.font(REPORT_CARD_TITLE_FONT) {
        font.draw(frame, REPORT_CARD_TITLE, [panel.x, panel.y], LABEL);
    }
    if let Some(font) = art.font(REPORT_CARD_GRADE_FONT) {
        let w = font.box_width(grade);
        let x = panel.x.saturating_add((panel.width - w) / 2);
        let button_y = panel
            .y
            .saturating_add((panel.height - font.line_height) / 2);
        let y = text_box_y(font, button_y, font.line_height);
        font.draw(frame, grade, [x, y], LABEL);
    }
}

/// Superstar / Fame subpanel (`[esi + 0x11c]`, `0x52b8cc..0x52d503`) layout
/// constants for western languages (`0x6f3c38`, `0x6f3c48`, `0x6f3c58`,
/// `0x6f3d28..0x6f3d58`, `0x6f3eb0`).
const FAME_TITLE_POS: [i32; 2] = [5, 0];
const FAME_TITLE_FONT: u8 = 11;
const FAME_TITLE: &str = "Fame";
const FAME_BAR_POS: [i32; 2] = [3, 30];
pub(super) const FAME_LEVEL_BUTTON: [i32; 4] = [3, 45, 102, 16];
pub(super) const FAME_FRIENDS_BUTTON: [i32; 4] = [3, 75, 120, 15];
pub(super) const FAME_SKILL_LABEL: [i32; 4] = [145, 6, 62, 16];
const FAME_SKILL_BAR: [i32; 2] = [210, 7];

/// Draws the Superstar / Fame subpanel (`0x52c8cc`, `0x52ca13`, `0x52cb7f`,
/// `0x52cc11`, `0x52d1af`, `0x52d3e6`) in `panel`:
/// - title `"Fame"` in font 11 at `(5, 0)`;
/// - 5-star fame bar (`id::FAME_BAR_EMPTY` / `id::FAME_BAR_FULL`, 80x16) at
///   `(3, 30)`, filled 8 px per half-star (`fame_level` in `0..=10`);
/// - fame rank title in font 7 left-aligned in `(3, 45, 102, 16)`;
/// - friends starpower icon (`id::FAME_FRIENDS`, 4 cells) and text in font 7
///   at `(3, 75)`;
/// - six skill labels `(145, 6 + 15*n, 62, 16)` and bars `(210, 7 + 15*n)`
///   with underline + L-shaped target mark when `needs[n] > 0` (`needs` in
///   whole skill points `1..=10`).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_fame(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    pointer: Option<[i32; 2]>,
    fame_level: i16,
    fame_title: &str,
    skills: &[i16; 6],
    needs: &[i32; 6],
    friends_text: &str,
) {
    if let Some(title_font) = art.font(FAME_TITLE_FONT) {
        title_font.draw(
            frame,
            FAME_TITLE,
            [
                panel.x.saturating_add(FAME_TITLE_POS[0]),
                panel.y.saturating_add(FAME_TITLE_POS[1]),
            ],
            LABEL,
        );
    }
    // 0x52c8cc..0x52ca02: empty 5-star bar, then full bar cut to 8 px per
    // half-star (full width at level 10 or when level * 8 > full_w).
    let bar_at = [
        panel.x.saturating_add(FAME_BAR_POS[0]),
        panel.y.saturating_add(FAME_BAR_POS[1]),
    ];
    if let Some(empty) = art.image(id::FAME_BAR_EMPTY) {
        frame.draw_all(empty, bar_at);
    }
    if fame_level > 0
        && let Some(full) = art.image(id::FAME_BAR_FULL)
    {
        let full_w = i32::try_from(full.width).unwrap_or(0);
        let full_h = i32::try_from(full.height).unwrap_or(0);
        let level = i32::from(fame_level);
        let width = level.saturating_mul(8);
        let cut = if width <= full_w && level != 10 {
            width
        } else {
            full_w
        };
        if cut > 0 {
            frame.draw(full, Rect::new(0, 0, cut, full_h), bar_at);
        }
    }
    if let Some(font) = art.font(SKILL_FONT) {
        // Fame level title top-aligned, left-aligned at (3, 45) (`0x52c026..0x52c05c`,
        // `0x5e3f04..0x5e3f35`).
        let [tx, ty, _, _] = FAME_LEVEL_BUTTON;
        font.draw(
            frame,
            fame_title,
            [panel.x.saturating_add(tx), panel.y.saturating_add(ty)],
            LABEL,
        );
        // Friends total starpower 4-cell button icon + text at (3, 75)
        // (`0x52c369..0x52c4a1`, hover cell 2 via `0x5e3be6..0x5e3c11`).
        let [fx, fy, fw, fh] = FAME_FRIENDS_BUTTON;
        let button = Rect::new(
            panel.x.saturating_add(fx),
            panel.y.saturating_add(fy),
            fw,
            fh,
        );
        let mut text_x = button.x;
        let cell = if pointer.is_some_and(|[px, py]| button.contains(px, py)) {
            Cell::Hover
        } else {
            Cell::Normal
        };
        if let Some(icon) = art.cell(id::FAME_FRIENDS, 4, cell as u32) {
            frame.draw_all(&icon, [button.x, button.y]);
            text_x = button
                .x
                .saturating_add(i32::try_from(icon.width).unwrap_or(0) + 3);
        }
        font.draw(frame, friends_text, [text_x, button.y], LABEL);
    }
    // Six skills shifted to (145, 6) labels and (210, 7) bars (0x52ca13..0x52ccdf).
    let (Some(font), Some(empty), Some(full)) = (
        art.font(SKILL_FONT),
        art.image(id::SKILL_EMPTY),
        art.image(id::SKILL_FULL),
    ) else {
        return;
    };
    let full_w = i32::try_from(full.width).unwrap_or(0);
    let full_h = i32::try_from(full.height).unwrap_or(0);
    for (n, ((name, skill), need)) in SKILL_NAMES.iter().zip(skills).zip(needs).enumerate() {
        let row = SKILL_PITCH * n as i32;
        let bar = [
            panel.x.saturating_add(FAME_SKILL_BAR[0]),
            panel.y.saturating_add(FAME_SKILL_BAR[1] + row),
        ];
        frame.draw_all(empty, bar);
        let points = i32::from(*skill / 100).clamp(0, 10);
        let width = points * 4;
        if points > 0 {
            let cut = if width <= full_w && points != 10 {
                width
            } else {
                full_w
            };
            frame.draw(full, Rect::new(0, 0, cut, full_h), bar);
        }
        let [x, y, w, h] = FAME_SKILL_LABEL;
        let label = Rect::new(
            panel.x.saturating_add(x),
            panel.y.saturating_add(y + row),
            w,
            h,
        );
        // 0x52c026..0x52c0c8, 0x5e3f04..0x5e3f35: top-aligned, right-aligned.
        let at = [
            label.x.saturating_add(label.width - font.box_width(name)),
            label.y,
        ];
        if *need <= 0 {
            font.draw(frame, name, at, LABEL);
            continue;
        }
        font.draw_underlined(frame, name, at, LABEL);
        let mark = bar[0]
            .saturating_add(need.saturating_mul(4))
            .saturating_sub(1);
        let bottom = bar[1].saturating_add(full_h - 1);
        frame.fill(Rect::new(mark, bar[1], 1, full_h), LABEL);
        frame.fill(
            Rect::new(
                bar[0].saturating_sub(16),
                bottom,
                mark.saturating_sub(bar[0].saturating_sub(16))
                    .saturating_add(1),
                1,
            ),
            LABEL,
        );
    }
}

/// The house panel's title, where its draw puts it in a western language
/// (0x52e7af: (5, 0), font 11).
pub(super) const HOUSE_TITLE: [i32; 2] = [5, 0];
/// The house panel's labels' font (0x6f2ae4, font 8; Japanese takes
/// 0x6f2ae0 for the lot's).
pub(super) const HOUSE_FONT: u8 = 8;
/// Where each rating's label starts down the subpanel, the label's right
/// end being 3 left of its bar (0x52e0bb), and where each bar is
/// (0x6f4170, 0x6f3f30).
const RATING_TOPS: [i32; 5] = [7, 25, 43, 61, 79];
pub(super) const RATING_BARS: [[i32; 2]; 5] =
    [[157, 6], [157, 24], [157, 42], [157, 60], [157, 79]];
/// The facts' boxes, 80 by 16, at x 0 (0x6f4170, 0x6f4008), the text
/// right aligned in each (0x5e4bf4 sets alignment 2).
const FACT_TOPS: [i32; 4] = [18, 38, 58, 78];
const FACT_SIZE: [i32; 2] = [80, 16];

/// Draws the house panel (0x52e49e) in the subpanel `panel`.
///
/// - **Ratings:** each rating's label, in the labels' font, in a text box
///   the font's measure wide (`+0x68`) and its line high (`+0x58`), its
///   right end 3 left of its bar (0x52e0bb..0x52e10c); the empty bar
///   ([`id::RATING_EMPTY`]); and the full bar ([`id::TRAIT_FULL`]) over
///   it, cut to 4 pixels a tenth: the rating kept to 0 to 100, over 10,
///   times 4, at most the bar's width. A rating not ported draws its
///   empty bar.
/// - **Facts:** "Sq. Ft.", "Bedrooms", "Bathrooms" and "Lot" with their
///   values (Live.iff `STR#` 133, strings 6 to 9; the lot's size from
///   `STR#` 138), right aligned in their boxes. The square feet are not
///   converted to square meters, as the original does where the
///   language measures in meters.
///
/// The labels and facts are centred in their boxes by the rows an "A"
/// inks, as the original's text boxes are (0x5e3f42..0x5e3f78), and
/// placed by the font's measure ([`Font::box_width`]).
///
/// The labels and the facts are the same base text boxes, made in one
/// loop over `Live.iff STR# 133` (0x52df06..0x52e09c): right aligned
/// (align 2, 0x52e03f) with 4 states (0x52e044..0x52e04d), in the
/// 4-state colour of their state (the base draw picks it on every draw,
/// 0x5e3d17 -> 0x5e3b40), normally 0xc679. They latch while their
/// balloon is open (`open`, [`Help::House`], [`latch_colour`]).
pub(super) fn draw_house(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    house: &House,
    pointer: Pointer,
    open: Option<u8>,
) {
    let (Some(font), Some(empty), Some(full)) = (
        art.font(HOUSE_FONT),
        art.image(id::RATING_EMPTY),
        art.image(id::TRAIT_FULL),
    ) else {
        return;
    };
    let full_w = i32::try_from(full.width).unwrap_or(0);
    let full_h = i32::try_from(full.height).unwrap_or(0);
    let at = |[x, y]: [i32; 2]| [panel.x.saturating_add(x), panel.y.saturating_add(y)];
    for (n, name) in house::RATINGS.iter().enumerate() {
        let bar = at(RATING_BARS[n]);
        // A text box as high as the line (0x52e0f3), its text centred
        // as a text box's is.
        let rect = rating_label(font, panel, n);
        let colour = latch_colour(rect, pointer, open == Some(n as u8));
        let label = [rect.x, text_box_y(font, rect.y, rect.height)];
        font.draw(frame, name, label, colour);
        frame.draw_all(empty, bar);
        let tenths = house.ratings[n].map_or(0, |r| r.clamp(0, 100) / 10);
        if tenths > 0 {
            let width = (tenths * 4).min(full_w);
            frame.draw(full, Rect::new(0, 0, width, full_h), bar);
        }
    }
    let lot = house::LOT_SIZES.get(house.lot).copied().unwrap_or("");
    let facts = [
        format!("Sq. Ft.: {}", house.square_feet),
        format!("Bedrooms: {}", house.bedrooms),
        format!("Bathrooms: {}", house.bathrooms),
        format!("Lot: {lot}"),
    ];
    for (n, text) in facts.iter().enumerate() {
        let rect = fact_box(panel, n);
        let place = [
            rect.x.saturating_add(rect.width - font.box_width(text)),
            text_box_y(font, rect.y, rect.height),
        ];
        let colour = latch_colour(rect, pointer, open == Some((RATINGS + n) as u8));
        font.draw(frame, text, place, colour);
    }
}

/// How many of the house panel's labels are ratings; the facts follow.
const RATINGS: usize = 5;

/// Rating `n`'s label box in the subpanel `panel`: the label's measure
/// (`+0x68`) wide and the line (`+0x58`) high, its right end 3 left of
/// its bar (0x52e0bb..0x52e10c).
fn rating_label(font: &Font, panel: Rect, n: usize) -> Rect {
    let measure = font.box_width(house::RATINGS[n]);
    let bar = panel.x.saturating_add(RATING_BARS[n][0]);
    Rect::new(
        bar.saturating_sub(3).saturating_sub(measure),
        panel.y.saturating_add(RATING_TOPS[n]),
        measure,
        font.line_height,
    )
}

/// Fact `n`'s box in the subpanel `panel` ([`FACT_SIZE`]).
fn fact_box(panel: Rect, n: usize) -> Rect {
    let [w, h] = FACT_SIZE;
    Rect::new(panel.x, panel.y.saturating_add(FACT_TOPS[n]), w, h)
}

/// The house panel's nine labels' boxes in the subpanel `panel`, which
/// are their hit tests: the five ratings', then the four facts'
/// ([`Help::House`]). `None` without the labels' font.
pub(super) fn house_labels(art: &Art, panel: Rect) -> Option<[Rect; 9]> {
    let font = art.font(HOUSE_FONT)?;
    Some(std::array::from_fn(|n| {
        if n < RATINGS {
            rating_label(font, panel, n)
        } else {
            fact_box(panel, n - RATINGS)
        }
    }))
}

/// The panels' static tables (see [`crate::native_tables`]).
pub(crate) fn native_tables() -> Vec<crate::native_tables::NativeTable> {
    use crate::native_tables::NativeTable;
    fn column(origin: [i32; 2], rows: i32) -> Vec<[i32; 2]> {
        (0..rows)
            .map(|n| [origin[0], origin[1] + SKILL_PITCH * n])
            .collect()
    }
    vec![
        NativeTable {
            address: 0x6f3c38,
            what: "fame panel title",
            points: || vec![FAME_TITLE_POS],
        },
        NativeTable {
            address: 0x6f3c58,
            what: "fame panel friends button",
            points: || vec![[FAME_FRIENDS_BUTTON[0], FAME_FRIENDS_BUTTON[1]]],
        },
        NativeTable {
            address: 0x6f3d28,
            what: "fame skill bars, then the fame bar",
            points: || {
                let mut points = column(FAME_SKILL_BAR, 6);
                points.push(FAME_BAR_POS);
                points
            },
        },
        NativeTable {
            address: 0x6f3eb0,
            what: "fame skill labels, then the fame level button",
            points: || {
                let mut points = column([FAME_SKILL_LABEL[0], FAME_SKILL_LABEL[1]], 6);
                points.push([FAME_LEVEL_BUTTON[0], FAME_LEVEL_BUTTON[1]]);
                points
            },
        },
        NativeTable {
            address: 0x6f3f30,
            what: "house rating bars",
            points: || RATING_BARS.to_vec(),
        },
        NativeTable {
            address: 0x6f4030,
            what: "house fact box sizes",
            points: || vec![FACT_SIZE; FACT_TOPS.len()],
        },
        NativeTable {
            address: 0x6f4198,
            what: "house fact boxes",
            points: || FACT_TOPS.iter().map(|&y| [0, y]).collect(),
        },
        NativeTable {
            address: 0x6f4488,
            what: "pet skill bars",
            points: || column(PET_SKILL_BAR, 3),
        },
        NativeTable {
            address: 0x6f4518,
            what: "pet skill labels",
            points: || column([PET_SKILL_LABEL[0], PET_SKILL_LABEL[1]], 3),
        },
    ]
}
