//! The Credits screen (the neighborhood logo's window, vtable `0x66af1c`):
//! the credit lines of the player's install fade in one after another
//! near the bottom of the screen, rise, brighten to white as they pass the
//! middle, and fade out near the top. The window closes itself after the
//! last line, or on its OK button, Escape or Enter.
//!
//! Nothing of the credits is in this crate: every line is read at run time
//! from the install's `GameData/Credits.iff` ([`load_lines`]).
//!
//! The behaviour is read from the exe;
//! `docs/decisions/20261201-edit-bio-and-credits-windows.md` gives the
//! addresses.

use crate::art::Art;
use crate::dialog::{self, BUTTON_HOVER, BUTTON_SELECTED, BUTTON_SIZE};
use crate::font::Font;
use crate::frame::{Frame, Rect};
use crate::hud::LABEL;
use crate::{Error, Result};
use sims_content::Install;
use sims_formats::{iff::Iff, strings::StringTable};

/// The lines' font (`[0x6f364c] = [0x6f2afc]` at `0x50b0f3`: font slot 14).
pub const FONT: u8 = 14;

/// The credits file's string tables, each read when its edition bit of
/// the installed packs (`[0x6e48bc] + 0x66`) is set, in the order `Init`
/// reads them (`0x50b11d..0x50b3f4`): bit, then `STR#` id. Bit 0x10's
/// table ends the list: `Init` jumps from it to its cleanup (`0x50b34a`),
/// past bit 0x01's table and the last one.
const TABLES: [(u8, u16); 8] = [
    (0x80, 171),
    (0x40, 170),
    (0x20, 169),
    (0x08, 167),
    (0x04, 166),
    (0x02, 165),
    (0x10, 168),
    (0x01, 164),
];
/// The table read last, unless bit 0x10's table was (`0x50b3c4`).
const LAST_TABLE: u16 = 163;
/// The bit whose table ends the list (`0x50b304`, `0x50b34a`).
const ENDS_LIST: u8 = 0x10;

/// The first line starts this long after the window opens (`0x50b104`).
pub const LEAD_MS: u64 = 1000;
/// Each line starts this long after the one before it (`0x50b528`,
/// `0x50b5ad`: `+0x2ee`).
pub const LINE_MS: u64 = 750;
/// A line fades in, and later out, over this long (`0x50ac8e`,
/// `0x50acbd`: `0x190`).
pub const FADE_MS: u64 = 400;
/// A line starts to rise once it is this far past its start, if its fade
/// has not ended first (`[0x66aee4] = 400`, `0x50ad22`).
pub const RISE_AFTER_MS: u64 = 400;
/// The roll's own clock catches up with the interface clock by at most
/// this much a frame (`0x50ac4b`: `0x32`).
pub const CATCH_UP_MS: u64 = 50;
/// The frame interval while the window is up: it sets the app's frame
/// rate (`[[0x6e48bc] + 0x2c] + 0x60`) to 30 a second (`0x50bc5d`), which
/// the pacing code turns into whole milliseconds a frame
/// (`0x5c8caa..0x5c8cc0`: 1000 / 30).
pub const FRAME_MS: u64 = 1000 / 30;
/// Pixels a millisecond the lines rise (`[0x6cc714]`).
const SPEED: f32 = f32::from_bits(0x3d0f_5c29);

/// The rows the lines fade out in and fade in at (`0x50b082..0x50b0e5`):
/// 16 in from each side; the top one from y 100 to 140, the bottom one
/// from 200 above the window's bottom to 160 above it.
const SIDE: i32 = 16;
const TOP_ROW: [i32; 2] = [100, 140];
const BOTTOM_ROW: [i32; 2] = [200, 160];
/// The OK button sits this far above the window's bottom, centred
/// (`0x50b04a..0x50b07d`).
const BUTTON_BOTTOM: i32 = 20;

/// The label colour (`[0x6f2a94]`), as the 16-bit display holds it.
const TEXT: u16 = 0xc679;
/// White, the colour a line reaches at the middle (`0x50ae0b`).
const WHITE: u16 = 0xffff;

/// Reads the credit lines from the install's `GameData/Credits.iff`, in
/// the order the original shows them for the packs in `editions` (the
/// original's edition bits, `sims_content::Expansions`). Empty when the
/// file is missing.
pub fn load_lines(install: &Install, language: u8, editions: u8) -> Result<Vec<String>> {
    let Ok(path) = install.file("GameData/Credits.iff") else {
        return Ok(Vec::new());
    };
    let bytes = std::fs::read(path).map_err(Error::Io)?;
    lines_from_iff(bytes, language, editions)
}

fn lines_from_iff(bytes: Vec<u8>, language: u8, editions: u8) -> Result<Vec<String>> {
    let iff = Iff::parse(bytes).map_err(Error::Format)?;
    let mut lines = Vec::new();
    for id in tables(editions) {
        // `0x4fff1b` failing leaves a table out (`0x50b150`).
        let Some(chunk) = iff.get(b"STR#", id) else {
            continue;
        };
        let Ok(table) = StringTable::parse_chunk(iff.data(chunk), iff.resource_flags(chunk)) else {
            continue;
        };
        for string in strings(&table, language) {
            split(string, &mut lines);
        }
    }
    Ok(lines)
}

/// The tables read for `editions`, in order.
fn tables(editions: u8) -> Vec<u16> {
    let mut ids = Vec::new();
    for (bit, id) in TABLES {
        if editions & bit == 0 {
            continue;
        }
        ids.push(id);
        if bit == ENDS_LIST {
            return ids;
        }
    }
    ids.push(LAST_TABLE);
    ids
}

/// Every string of `table` in `language`, or in US English when it has
/// none in `language` (`0x471597`, `0x4704fa` count and read the table's
/// language).
fn strings(table: &StringTable, language: u8) -> Vec<&str> {
    let of = |wanted: u8| -> Vec<&str> {
        table
            .entries
            .iter()
            .filter(|entry| entry.language == wanted)
            .map(|entry| entry.text.as_str())
            .collect()
    };
    let local = of(language);
    if local.is_empty() { of(1) } else { local }
}

/// One string's lines (`0x50b425`): every CR and LF ends a line. The first
/// line is kept even when empty, later empty lines are dropped, and a
/// string ending in CR LF adds one empty line more. An empty string adds
/// none.
fn split(string: &str, lines: &mut Vec<String>) {
    if string.is_empty() {
        return;
    }
    let mut parts = string.split(['\r', '\n']);
    if let Some(first) = parts.next() {
        lines.push(first.to_owned());
    }
    lines.extend(parts.filter(|part| !part.is_empty()).map(str::to_owned));
    if string.len() >= 2 && string.ends_with("\r\n") {
        lines.push(String::new());
    }
}

/// Where a line is in its life (`+0x00` of the line, set by `0x50ac77`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Not started yet: not drawn.
    Waiting,
    /// Fading in where it starts.
    FadingIn,
    /// Rising.
    Rising,
    /// Fading out where it stopped.
    FadingOut,
}

/// A linear ramp on the interface clock (`0x4733b7` sets it, `0x473390`
/// reads it).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ramp {
    to: f32,
    /// Change a millisecond, as `f32`.
    rate: f32,
    end: u64,
}

impl Ramp {
    fn new(from: f32, to: f32, start: u64) -> Self {
        Self {
            to,
            rate: ((f64::from(to) - f64::from(from)) / FADE_MS as f64) as f32,
            end: start.saturating_add(FADE_MS),
        }
    }

    fn value(&self, now: u64) -> f64 {
        if now >= self.end {
            return f64::from(self.to);
        }
        f64::from(self.to) - (self.end - now) as f64 * f64::from(self.rate)
    }
}

/// One credit line (`0x50b602`, 0x48 bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    /// When it starts, on the roll's clock (`+0x44`).
    pub start: u64,
    pub phase: Phase,
    /// Where it is drawn (`+0x10`): as wide as its text and one font line
    /// tall, or empty for an empty line.
    pub rect: Rect,
    ramp: Ramp,
}

/// The rows a window of `size` lays out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// Where the lines stop rising and fade out (`+0x118`).
    pub top: Rect,
    /// Where the lines fade in (`+0x128`).
    pub bottom: Rect,
    /// The OK button (`+0x144`).
    pub button: Rect,
}

impl Layout {
    pub fn new([width, height]: [i32; 2]) -> Self {
        let row = |top: i32, bottom: i32| Rect::new(SIDE, top, width - SIDE * 2, bottom - top);
        Self {
            top: row(TOP_ROW[0], TOP_ROW[1]),
            bottom: row(height - BOTTOM_ROW[0], height - BOTTOM_ROW[1]),
            button: Rect::new(
                (width - BUTTON_SIZE[0]) / 2,
                height - BUTTON_SIZE[1] - BUTTON_BOTTOM,
                BUTTON_SIZE[0],
                BUTTON_SIZE[1],
            ),
        }
    }
}

/// The running Credits screen.
#[derive(Debug, Clone)]
pub struct CreditsRoll {
    lines: Vec<Line>,
    layout: Layout,
    size: [i32; 2],
    /// When the first line starts (`+0x150`).
    start: u64,
    /// The roll's clock (`[0x6f3654]`). 0 is unset, and is taken as
    /// unset on every frame (`0x50ac4b..0x50ac59`).
    clock: u64,
    /// The interface clock at the last frame, which the fades read.
    now: u64,
    /// How far the lines have risen in all, negative (`+0x158`).
    risen: i32,
    /// Whether no frame has run yet (`+0x14c`).
    first: bool,
    ok: String,
    pressed: bool,
    pointer: Option<[i32; 2]>,
    clicked: bool,
}

impl CreditsRoll {
    /// The window opened at `now` (the interface clock, in milliseconds)
    /// over a screen of `size`, showing `lines` in `font`, its button
    /// reading `ok` (the standard OK label, `0x5e5214(3)`).
    pub fn new(
        lines: Vec<String>,
        size: [i32; 2],
        now: u64,
        font: Option<&Font>,
        ok: &str,
    ) -> Self {
        let layout = Layout::new(size);
        let start = now.saturating_add(LEAD_MS);
        let bottom = layout.bottom;
        let lines = lines
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                let (width, height) = match font {
                    Some(font) if !text.is_empty() => (font.box_width(&text), font.line_height),
                    _ => (0, 0),
                };
                // `0x50b73e`: centred across the bottom row (the halving
                // rounds toward zero), at its top.
                let x = bottom.x + (bottom.width - width) / 2;
                Line {
                    text,
                    start: start.saturating_add(LINE_MS.saturating_mul(i as u64)),
                    phase: Phase::Waiting,
                    rect: Rect::new(x, bottom.y, width, height),
                    ramp: Ramp::new(0.0, 0.0, 0),
                }
            })
            .collect();
        Self {
            lines,
            layout,
            size,
            start,
            clock: 0,
            now,
            risen: 0,
            first: true,
            ok: ok.to_owned(),
            pressed: false,
            pointer: None,
            clicked: false,
        }
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The size the window was laid out for.
    pub fn size(&self) -> [i32; 2] {
        self.size
    }

    /// Lays the window out again for a screen of `size`. The original's
    /// window keeps its size; here a resized window centres the lines
    /// again and moves them with the bottom row, and a line moved past the
    /// top row stops there on the next frame.
    pub fn resize(&mut self, size: [i32; 2], font: Option<&Font>) {
        if size == self.size {
            return;
        }
        let old = self.layout;
        self.layout = Layout::new(size);
        self.size = size;
        let bottom = self.layout.bottom;
        let dy = bottom.y - old.bottom.y;
        for line in &mut self.lines {
            if line.rect.width == 0 && !line.text.is_empty() {
                // Measured late: the window opened without its font.
                if let Some(font) = font {
                    line.rect.width = font.box_width(&line.text);
                    line.rect.height = font.line_height;
                }
            }
            line.rect.x = bottom.x + (bottom.width - line.rect.width) / 2;
            line.rect.y = match line.phase {
                Phase::FadingOut => self.layout.top.y,
                _ => line.rect.y.saturating_add(dy),
            };
        }
    }

    /// Whether every line has gone: the window then closes itself
    /// (`0x50bbfd..0x50bc09`: vtable `+0x12c` with 1, as its OK does).
    pub fn finished(&self) -> bool {
        self.lines.is_empty()
    }

    /// Whether a frame is due at `now`: the first one at once, then one
    /// every [`FRAME_MS`] (the window's 30 frames a second). Advancing only
    /// on due frames keeps the clock's catch-up independent of how often
    /// the host happens to tick, for instance on pointer moves.
    pub fn frame_due(&self, now: u64) -> bool {
        self.first || now.saturating_sub(self.now) >= FRAME_MS
    }

    /// One frame of the window at `now` on the interface clock (`0x50b7fd`):
    /// moves the roll's clock, the lines' rise and their phases on.
    pub fn advance(&mut self, now: u64) {
        let clock = match self.clock {
            0 => now,
            clock if now.saturating_sub(clock) > CATCH_UP_MS => clock + CATCH_UP_MS,
            _ => now,
        };
        self.clock = clock;
        self.now = now;
        let rise = if std::mem::take(&mut self.first) {
            0
        } else {
            // `0x50b88a..0x50b8bc`: the elapsed milliseconds as an unsigned
            // 32-bit count, times the speed, rounded.
            let elapsed = (clock as u32).wrapping_sub(self.start as u32);
            let risen =
                ((f64::from(elapsed) * f64::from(SPEED) + 0.5) as i64 as i32).wrapping_neg();
            let rise = risen.wrapping_sub(self.risen);
            self.risen = risen;
            rise
        };
        let top = self.layout.top.y;
        self.lines
            .retain_mut(|line| step(line, clock, now, rise, top));
    }

    /// 0x50b7fd's drawing: the frame over the whole window, the lines in
    /// their colours, then the OK button.
    pub fn draw(&self, frame: &mut Frame, art: &Art) {
        let window = Rect::new(0, 0, self.size[0], self.size[1]);
        let background = match art.image(dialog::BACKGROUND) {
            Some(sheet) => {
                dialog::draw_nine_slice(frame, sheet, window);
                // `0x50ba9c..0x50bae0`: the pixel the sheet's size in from
                // the window's corner, which is the frame's fill.
                let at = [sheet.width as i32, sheet.height as i32];
                frame.pixel(at[0], at[1]).map_or(0, to565)
            }
            None => {
                frame.fill(window, crate::hud::rgb565(0));
                0
            }
        };
        if let Some(font) = art.font(FONT) {
            let (scale, offset) = self.position_scale();
            for line in &self.lines {
                let Some(color) = color(line, self.now, background, scale, offset) else {
                    continue;
                };
                font.draw(
                    frame,
                    &line.text,
                    [line.rect.x, line.rect.y],
                    crate::hud::rgb565(color),
                );
            }
        }
        let button = self.layout.button;
        let inside = self.pointer.is_some_and(|[x, y]| button.contains(x, y));
        let (cell, rgb) = match (self.pressed, inside) {
            (true, true) => (1, BUTTON_SELECTED),
            (false, true) => (2, BUTTON_HOVER),
            _ => (0, LABEL),
        };
        dialog::draw_button(frame, art, button, &self.ok, cell, rgb);
    }

    /// `0x50bb82..0x50bbbd`: how far up the rows a line's top is, as
    /// `top * scale + offset`, 0 at the bottom row's top and 1 at the top
    /// row's, each kept as `f32`.
    fn position_scale(&self) -> (f32, f32) {
        let span = self.layout.top.y - self.layout.bottom.y;
        let scale = (1.0 / f64::from(span)) as f32;
        let offset = (-(f64::from(self.layout.bottom.y) * f64::from(scale))) as f32;
        (scale, offset)
    }

    /// A press: on the OK button it holds the button and clicks
    /// (`0x5e4855`). Returns whether the window changed.
    pub fn press(&mut self, point: [i32; 2]) -> bool {
        self.pointer = Some(point);
        let [x, y] = point;
        self.pressed = self.layout.button.contains(x, y);
        self.clicked |= self.pressed;
        self.pressed
    }

    /// The pointer moved to `point` (or left the window).
    pub fn hover(&mut self, point: Option<[i32; 2]>) -> bool {
        let inside =
            |p: Option<[i32; 2]>| p.is_some_and(|[x, y]| self.layout.button.contains(x, y));
        let changed = inside(point) != inside(self.pointer);
        self.pointer = point;
        changed
    }

    /// A release: whether it lets go of a held OK over the button, which
    /// closes the window (vtable `+0x12c` with 1, `0x50bc93`).
    pub fn release(&mut self, point: Option<[i32; 2]>) -> bool {
        if point.is_some() {
            self.pointer = point;
        }
        std::mem::take(&mut self.pressed)
            && point.is_some_and(|[x, y]| self.layout.button.contains(x, y))
    }

    /// Whether a press sounded the interface click since the last call.
    pub fn take_click(&mut self) -> bool {
        std::mem::take(&mut self.clicked)
    }
}

/// Whether a key closes the window: Escape or Enter (`0x50bcbe`).
pub fn closes(key: Key) -> bool {
    matches!(key, Key::Escape | Key::Enter)
}

/// The keys the window reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Escape,
    Enter,
    Other,
}

/// One line's frame (`0x50acd7`): returns false once it has faded out.
fn step(line: &mut Line, clock: u64, now: u64, rise: i32, top: i32) -> bool {
    match line.phase {
        Phase::Waiting => {
            if clock >= line.start {
                line.phase = Phase::FadingIn;
                line.ramp = Ramp::new(0.0, 1.0, now);
            }
        }
        Phase::FadingIn => {
            if now >= line.ramp.end || clock >= line.start.saturating_add(RISE_AFTER_MS) {
                line.phase = Phase::Rising;
            }
        }
        Phase::Rising => {
            line.rect.y = line.rect.y.wrapping_add(rise);
            if top >= line.rect.y {
                line.rect.y = top;
                line.phase = Phase::FadingOut;
                line.ramp = Ramp::new(1.0, 0.0, now);
            }
        }
        Phase::FadingOut => {}
    }
    !(line.phase == Phase::FadingOut && now >= line.ramp.end)
}

/// The colour a line is drawn in (`0x50ad95`), or none while it is not
/// drawn: waiting, or empty.
fn color(line: &Line, now: u64, background: u16, scale: f32, offset: f32) -> Option<u16> {
    if line.rect.width <= 0 || line.rect.height <= 0 || line.phase == Phase::Waiting {
        return None;
    }
    let level = |value: f64| ((value * 255.0 + 0.5) as i64 as i32 >> 3) as u8;
    Some(match line.phase {
        Phase::Rising => {
            // 0 at the bottom row and the top row, white at the middle.
            let t =
                f64::from((f64::from(line.rect.y) * f64::from(scale) + f64::from(offset)) as f32);
            let bright = if t > 0.5 { 2.0 - 2.0 * t } else { 2.0 * t };
            blend565(TEXT, WHITE, level(bright))
        }
        _ => blend565(background, TEXT, level(line.ramp.value(now))),
    })
}

/// `base` moved toward `to` by `alpha` of 31 (`0x49a60b`), through the
/// original's blend table.
fn blend565(base: u16, to: u16, alpha: u8) -> u16 {
    let table = sims_formats::blend_table::blend_table();
    let a = usize::from(alpha & 31) << 10;
    let channel = |shift: u16| {
        let pick = |c: u16| usize::from((c >> shift) & 31);
        u16::from(table[a | (pick(to) << 5) | pick(base)])
    };
    (channel(11) << 11) | (channel(6) << 6) | channel(0)
}

fn to565([r, g, b]: [u8; 3]) -> u16 {
    (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll(lines: &[&str], size: [i32; 2], now: u64) -> CreditsRoll {
        let font = Art::clean_room_procedural().font(FONT).cloned();
        CreditsRoll::new(
            lines.iter().map(|s| (*s).to_owned()).collect(),
            size,
            now,
            font.as_ref(),
            "OK",
        )
    }

    #[test]
    fn the_file_is_read_by_the_edition_bits() {
        use sims_formats::iff::{ChunkData, write};
        let table = |id: u16, text: &str| {
            let mut data = vec![0xfd, 0xff, 1, 0, 1];
            data.extend(text.as_bytes());
            data.extend([0, 0]);
            ChunkData {
                tag: *b"STR#",
                id,
                flags: 0x10,
                label: String::new(),
                data,
            }
        };
        let bytes = write(&[table(163, "Last"), table(164, "First"), table(168, "Pack")]).unwrap();
        let read = |editions| lines_from_iff(bytes.clone(), 1, editions).unwrap();
        assert_eq!(read(0), ["Last"]);
        assert_eq!(read(0x01), ["First", "Last"]);
        // Bit 0x10's table ends the list, past 164 and 163.
        assert_eq!(read(0x11), ["Pack"]);
        // A table missing from the file is passed over.
        assert_eq!(read(0x80 | 0x01), ["First", "Last"]);
    }

    #[test]
    fn tables_follow_the_edition_bits() {
        assert_eq!(tables(0), vec![163]);
        assert_eq!(tables(0x01), vec![164, 163]);
        assert_eq!(tables(0xff), vec![171, 170, 169, 167, 166, 165, 168]);
        assert_eq!(tables(0x01 | 0x80), vec![171, 164, 163]);
        assert_eq!(tables(0x10 | 0x01), vec![168]);
        assert_eq!(tables(0x10), vec![168]);
    }

    #[test]
    fn strings_split_on_every_line_break() {
        let mut lines = Vec::new();
        split("", &mut lines);
        assert!(lines.is_empty());
        split("One", &mut lines);
        split("Two\r\nThree", &mut lines);
        split("\r\nFour\r\n\r\nFive\r\n", &mut lines);
        split("Six\n\rSeven\r", &mut lines);
        assert_eq!(
            lines,
            [
                "One", "Two", "Three", "", "Four", "Five", "", "Six", "Seven"
            ]
        );
    }

    #[test]
    fn layout_reads_the_rows_and_button() {
        let layout = Layout::new([800, 600]);
        assert_eq!(layout.top, Rect::new(16, 100, 768, 40));
        assert_eq!(layout.bottom, Rect::new(16, 400, 768, 40));
        assert_eq!(layout.button, Rect::new(350, 547, 100, 33));
    }

    #[test]
    fn lines_start_centred_on_the_bottom_row_three_quarters_of_a_second_apart() {
        let roll = roll(&["Alpha", "", "Beta gamma"], [800, 600], 5_000);
        let lines = roll.lines();
        assert_eq!(lines[0].start, 6_000);
        assert_eq!(lines[1].start, 6_750);
        assert_eq!(lines[2].start, 7_500);
        for line in lines {
            assert_eq!(line.rect.y, 400);
            assert_eq!(line.rect.x, 16 + (768 - line.rect.width) / 2);
        }
        assert_eq!(lines[1].rect.width, 0);
        assert!(lines[0].rect.width > 0 && lines[0].rect.height > 0);
    }

    #[test]
    fn the_clock_catches_up_fifty_milliseconds_a_frame() {
        let mut roll = roll(&["Alpha"], [800, 600], 0);
        roll.advance(1_000);
        assert_eq!(roll.clock, 1_000);
        roll.advance(1_400);
        assert_eq!(roll.clock, 1_050);
        roll.advance(1_420);
        assert_eq!(roll.clock, 1_100);
        roll.advance(1_120);
        assert_eq!(roll.clock, 1_120);
        // A clock still at 0 is unset: it takes the time whole.
        let mut roll = super::tests::roll(&["Alpha"], [800, 600], 0);
        roll.advance(0);
        assert_eq!(roll.clock, 0);
        roll.advance(1_000);
        assert_eq!(roll.clock, 1_000);
    }

    #[test]
    fn frames_are_due_every_frame_period_only() {
        let mut roll = roll(&["Alpha"], [800, 600], 0);
        assert!(roll.frame_due(0), "the first frame is due at once");
        roll.advance(1_000);
        assert!(!roll.frame_due(1_000 + FRAME_MS - 1));
        assert!(roll.frame_due(1_000 + FRAME_MS));
        // A stall then extra host ticks: only due frames catch the clock up.
        let mut ticks = 0;
        for now in (1_400..1_400 + FRAME_MS).step_by(5) {
            if roll.frame_due(now) {
                roll.advance(now);
                ticks += 1;
            }
        }
        assert_eq!(ticks, 1);
        assert_eq!(roll.clock, 1_000 + CATCH_UP_MS);
    }

    /// Runs `roll` frame by frame from `from` to `to` every [`FRAME_MS`].
    fn run(roll: &mut CreditsRoll, from: u64, to: u64) {
        let mut now = from;
        while now <= to {
            roll.advance(now);
            now += FRAME_MS;
        }
    }

    #[test]
    fn a_line_fades_in_rises_and_fades_out() {
        let mut roll = roll(&["Alpha"], [800, 600], 0);
        run(&mut roll, 0, 990);
        assert_eq!(roll.lines()[0].phase, Phase::Waiting);
        run(&mut roll, 1_020, 1_020);
        assert_eq!(roll.lines()[0].phase, Phase::FadingIn);
        run(&mut roll, 1_050, 1_380);
        assert_eq!(roll.lines()[0].phase, Phase::FadingIn);
        // 400 ms past its start it rises, from the next frame on.
        run(&mut roll, 1_410, 1_410);
        assert_eq!(roll.lines()[0].phase, Phase::Rising);
        assert_eq!(roll.lines()[0].rect.y, 400);
        run(&mut roll, 1_440, 1_440);
        assert_eq!(roll.lines()[0].rect.y, 399);
        // 35 pixels a second: from 400 to 100 takes about 8.6 seconds.
        run(&mut roll, 1_470, 5_000);
        let y = roll.lines()[0].rect.y;
        assert!((250..=280).contains(&y), "{y}");
        run(&mut roll, 5_030, 10_000);
        assert_eq!(roll.lines()[0].phase, Phase::FadingOut);
        assert_eq!(roll.lines()[0].rect.y, 100);
        assert!(!roll.finished());
        run(&mut roll, 10_030, 10_600);
        assert!(roll.finished());
    }

    #[test]
    fn rising_is_measured_from_the_first_start() {
        let mut roll = roll(&["Alpha", "Beta"], [800, 600], 0);
        run(&mut roll, 0, 3_000);
        let [a, b] = [roll.lines()[0].rect.y, roll.lines()[1].rect.y];
        // The second line started 750 ms later, so it is 750 ms of rise
        // (about 26 pixels) below the first.
        assert!((25..=27).contains(&(b - a)), "{a} {b}");
    }

    #[test]
    fn colours_ramp_from_the_fill_and_brighten_to_white_at_the_middle() {
        // The blend keeps five bits of green, so the label's odd green
        // comes back one lower.
        const TEXT: u16 = super::TEXT & !0x20;
        let mut roll = roll(&["Alpha"], [800, 600], 0);
        let background = 0x000a;
        let (scale, offset) = roll.position_scale();
        // The first frame past the start (31 frames of 33 ms).
        run(&mut roll, 0, 1_023);
        let line = roll.lines()[0].clone();
        assert_eq!(line.phase, Phase::FadingIn);
        // The fade began this frame: the fill's colour.
        assert_eq!(
            color(&line, 1_023, background, scale, offset),
            Some(background)
        );
        assert_eq!(color(&line, 1_423, background, scale, offset), Some(TEXT));
        let mut rising = line.clone();
        rising.phase = Phase::Rising;
        rising.rect.y = 400;
        assert_eq!(color(&rising, 0, background, scale, offset), Some(TEXT));
        rising.rect.y = 250;
        assert_eq!(
            color(&rising, 0, background, scale, offset),
            Some(WHITE & !0x20)
        );
        rising.rect.y = 100;
        assert_eq!(color(&rising, 0, background, scale, offset), Some(TEXT));
        let mut empty = rising.clone();
        empty.rect = Rect::new(400, 250, 0, 0);
        assert_eq!(color(&empty, 0, background, scale, offset), None);
    }

    #[test]
    fn the_button_closes_on_a_release_over_it() {
        let mut roll = roll(&["Alpha"], [800, 600], 0);
        let button = roll.layout().button;
        let inside = [button.x + 5, button.y + 5];
        assert!(!roll.press([10, 10]));
        assert!(!roll.take_click());
        assert!(!roll.release(Some([10, 10])));
        assert!(roll.press(inside));
        assert!(roll.take_click());
        assert!(!roll.release(Some([10, 10])));
        assert!(roll.press(inside));
        assert!(roll.release(Some(inside)));
        assert!(closes(Key::Escape) && closes(Key::Enter) && !closes(Key::Other));
    }

    #[test]
    fn drawing_shows_the_frame_lines_and_button() {
        let art = Art::clean_room_procedural();
        let mut roll = roll(&["Alpha"], [640, 480], 0);
        run(&mut roll, 0, 3_000);
        let mut frame = Frame::new(640, 480, [9, 9, 9]);
        roll.draw(&mut frame, &art);
        let line = roll.lines()[0].rect;
        let inked = (line.y..line.y + line.height)
            .flat_map(|y| (line.x..line.x + line.width).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) != frame.pixel(320, 30))
            .count();
        assert!(inked > 0);
    }
}
