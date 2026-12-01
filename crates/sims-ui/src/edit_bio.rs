//! The editable biography (vtable `0x66b3fc`, ctor `0x50d057`, `Init`
//! `0x50d0f7`), opened by a Ctrl+click on a Live-mode roster portrait
//! (`0x51bc08`), drawn and laid out the way the original does it.
//!
//! - **Layout** (`Init`): the inset art ([`INSET`]) sits 16 in from the
//!   window's corner. The window is the inset plus 16 on every side, plus
//!   the buttons' height and 16 more below. The text field is the inset
//!   less 4 on every side. OK (standard label 3) and Cancel (standard
//!   label 1) share the width in three equal gaps, 16 above the bottom.
//!   The opener centres the window on the screen (`0x51bc6b..0x51bcd0`).
//! - **The field** (`0x50d269..0x50d34a`): font 10 (`[0x6f2aec]`), white
//!   text and caret (`[0x6f2a98]`), a fill of colour 0, no outline,
//!   unlimited lines (`+0x134 = -1`, so Enter breaks the line, `0x5f28c4`),
//!   at most 2048 bytes (`0x5f45ba(0x800)`). It opens with the whole text
//!   selected (`0x5f45c7`) and focused (vtable `+0x138`, `0x50d67a`).
//! - **Closing** (`0x50d5aa`, `0x50d651`): OK writes the text
//!   (`0x4e9a1a`) and closes; Cancel and Escape close without writing.
//! - **Drawing** (`0x50d4d4`): the dialog frame (`3008`) as a nine-slice
//!   over the window, then the inset at (16, 16).

use crate::{
    art::Art,
    dialog::{
        self, BUTTON_HOVER, BUTTON_SELECTED, BUTTON_SIZE, DialogState, FrameStyle,
        Layout as Fields, Message,
    },
    frame::{Frame, Rect},
    help,
    hud::LABEL,
};
use sims_content::ui_graphics::UiGraphics;

/// The inset art the field sits on (`0x137f`, read at `0x50d149`).
pub const INSET: i32 = 4991;
/// The art the window reads (`0x50d2b0` -> `0x5f4afa(1)` attaches `WinScrol`).
pub const RESOURCES: [i32; 4] = [dialog::BACKGROUND, dialog::BUTTON, INSET, help::SCROLLBAR];
/// The field's font size (`[0x6f2aec]`, the `0x6f2ac4 + 4 * size` table).
pub const FONT: u8 = 10;
/// The field's most bytes (`0x5f45ba(0x800)` at `0x50d345`).
pub const LIMIT: usize = 2048;
/// The inset's place in the window, and the margins around it and below
/// the buttons (`+0xec = +0xf0 = 0x10`, `0x50d16d..0x50d17f`, `0x50d3e6`).
const MARGIN: i32 = 16;
/// How far the field is in from the inset's edge (`0x50d2bb..0x50d2cb`).
const FIELD_IN: i32 = 4;
/// The inset's size in the reference install, for art without it.
const DEFAULT_INSET: [i32; 2] = [337, 164];
/// The field's fill (`0x5f44b1(0, ..)`, `+0x148`).
const FILL: [u8; 3] = [0, 0, 0];
/// The field's text and caret (`[0x6f2a98]`, `+0x164` and `+0x14c`).
const INK: [u8; 3] = [255, 255, 255];

/// Reads the window's art ([`RESOURCES`]) and the default fonts.
pub fn load_art(ui: &UiGraphics, language: u8) -> crate::Result<Art> {
    Art::load_with_optional(ui, language, &[], &RESOURCES)
}

/// Where the window's parts are on a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub window: Rect,
    pub inset: Rect,
    pub field: Rect,
    /// OK, then Cancel.
    pub buttons: [Rect; 2],
}

impl Layout {
    /// The window for an inset of `inset` pixels, centred on `screen`.
    pub fn new(screen: [i32; 2], [inset_w, inset_h]: [i32; 2]) -> Self {
        let [button_w, button_h] = BUTTON_SIZE;
        let width = inset_w + MARGIN * 2;
        let height = inset_h + MARGIN * 2 + button_h + MARGIN;
        // `0x51bcb6..0x51bccd`: halved, rounding toward zero.
        let x = (screen[0] - width) / 2;
        let y = (screen[1] - height) / 2;
        let inset = Rect::new(x + MARGIN, y + MARGIN, inset_w, inset_h);
        let field = Rect::new(
            inset.x + FIELD_IN,
            inset.y + FIELD_IN,
            inset_w - FIELD_IN * 2,
            inset_h - FIELD_IN * 2,
        );
        // `0x50d39b..0x50d42d`: the width less both buttons, in thirds.
        let gap = (width - button_w * 2) / 3;
        let top = y + height - button_h - MARGIN;
        Self {
            window: Rect::new(x, y, width, height),
            inset,
            field,
            buttons: [
                Rect::new(x + gap, top, button_w, button_h),
                Rect::new(x + gap * 2 + button_w, top, button_w, button_h),
            ],
        }
    }
}

/// What a button did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// OK: write the text, then close.
    Ok,
    /// Cancel: close.
    Cancel,
}

/// The editing keys the field reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Backspace,
    Delete,
    Horizontal { right: bool, word: bool },
    Vertical { down: bool, page: bool },
    Edge { end: bool, whole: bool },
    Overwrite,
    SelectAll,
}

/// Captured vertical scrollbar interaction (`cTSWinScrollbar`, `0x50d2b0` -> `0x5f4afa(1)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarCapture {
    Arrow(i32),
    Track(i32),
    Thumb { grab_y: i32 },
}

#[derive(Debug, Clone, Copy)]
struct ScrollGeometry {
    text_field: Rect,
    bar: Option<help::Scrollbar>,
    scroll_row: usize,
    max_row: usize,
    visible_rows: usize,
}

fn follow_caret_row(
    current_row: usize,
    caret_line: usize,
    visible_rows: usize,
    max_row: usize,
    follow: bool,
) -> usize {
    let mut row = current_row.min(max_row);
    if follow {
        let vis = visible_rows.max(1);
        if caret_line < row {
            row = caret_line;
        } else if caret_line >= row.saturating_add(vis) {
            row = caret_line + 1 - vis;
        }
    }
    row.min(max_row)
}

/// The open window.
#[derive(Debug, Clone)]
pub struct Editor {
    message: Message,
    state: DialogState,
    /// OK's and Cancel's labels.
    labels: [String; 2],
    inset: [i32; 2],
    pointer: Option<[i32; 2]>,
    scroll_row: usize,
    scroll_follows_caret: bool,
    bar_capture: Option<BarCapture>,
    /// Stopwatch for a held scrollbar arrow or track (`0x5f6dc8..0x5f6e13`,
    /// `help::REPEAT_US` = 200 ms). Unset on press so the next [`Editor::tick`]
    /// starts it from a fresh clock.
    bar_stepped_us: Option<u64>,
    /// Most recently computed text-entry rectangle (narrowed by `BAR_WIDTH`
    /// while the scrollbar is visible), used by [`Editor::double_click`] to
    /// exclude both the scrollbar and its right-edge gutter.
    last_text_field: Option<Rect>,
}

impl Editor {
    /// The window showing `text`, its buttons reading `labels` (OK, then
    /// Cancel), sized for `art`'s inset.
    pub fn new(text: String, labels: [String; 2], art: &Art) -> Self {
        let message = Message {
            caller: 0,
            title: String::new(),
            text: String::new(),
            buttons: Vec::new(),
            icon: None,
            entry: Some(text),
            secondary_entry: None,
            frame: FrameStyle::default(),
            save_card: false,
            choices: Vec::new(),
            presentation: Default::default(),
        };
        let inset = art.image(INSET).map_or(DEFAULT_INSET, |image| {
            [image.width as i32, image.height as i32]
        });
        Self {
            state: DialogState::for_multiline_entry(&message, LIMIT, FONT),
            message,
            labels,
            inset,
            pointer: None,
            scroll_row: 0,
            scroll_follows_caret: true,
            bar_capture: None,
            bar_stepped_us: None,
            last_text_field: None,
        }
    }

    pub fn text(&self) -> &str {
        self.message.entry.as_deref().unwrap_or_default()
    }

    pub fn layout(&self, screen: [i32; 2]) -> Layout {
        Layout::new(screen, self.inset)
    }

    fn scroll_geometry(&self, screen: [i32; 2], art: &Art) -> ScrollGeometry {
        let layout = self.layout(screen);
        let field = layout.field;
        let Some(font) = art.font(FONT) else {
            return ScrollGeometry {
                text_field: field,
                bar: None,
                scroll_row: 0,
                max_row: 0,
                visible_rows: 1,
            };
        };
        let (_caret_line, total_lines, visible_rows) =
            dialog::multiline_caret_metrics(font, self.text(), field, &self.state);
        let needs_bar = total_lines > visible_rows
            && field.width >= help::BAR_WIDTH + 24
            && field.height >= help::BAR_CELL * 3;
        if !needs_bar {
            return ScrollGeometry {
                text_field: field,
                bar: None,
                scroll_row: 0,
                max_row: 0,
                visible_rows,
            };
        }
        let text_field = Rect::new(
            field.x,
            field.y,
            (field.width - help::BAR_WIDTH).max(16),
            field.height,
        );
        let (caret_line, total_lines, visible_rows) =
            dialog::multiline_caret_metrics(font, self.text(), text_field, &self.state);
        let max_row = total_lines.saturating_sub(visible_rows);
        let scroll_row = follow_caret_row(
            self.scroll_row,
            caret_line,
            visible_rows,
            max_row,
            self.scroll_follows_caret,
        );
        let bar = help::Scrollbar::new(field, scroll_row as i32, max_row as i32);
        ScrollGeometry {
            text_field,
            bar,
            scroll_row,
            max_row,
            visible_rows,
        }
    }

    /// Whether the vertical scrollbar is currently shown for `screen` and `art`.
    pub fn has_scrollbar(&self, screen: [i32; 2], art: &Art) -> bool {
        self.scroll_geometry(screen, art).bar.is_some()
    }

    /// Current top visible wrapped row in the field for `screen` and `art`.
    pub fn scroll_row(&self, screen: [i32; 2], art: &Art) -> usize {
        self.scroll_geometry(screen, art).scroll_row
    }

    fn fields(&self, screen: [i32; 2], text_field: Rect) -> Fields {
        let layout = self.layout(screen);
        Fields {
            caller: 0,
            rect: layout.window,
            title: [layout.window.x, layout.window.y],
            icon: None,
            lines: Vec::new(),
            buttons: layout.buttons.to_vec(),
            entry: Some(text_field),
            secondary_entry: None,
            choices: Vec::new(),
        }
    }

    fn sync_scroll_to_caret(&mut self, screen: [i32; 2], art: &Art) -> bool {
        let prev = self.scroll_row;
        self.scroll_follows_caret = true;
        let geom = self.scroll_geometry(screen, art);
        self.scroll_row = geom.scroll_row;
        self.state.scroll_row = Some(geom.scroll_row);
        self.last_text_field = Some(geom.text_field);
        self.scroll_row != prev
    }

    fn held_step(&self, geom: &ScrollGeometry) -> Option<i32> {
        let [x, y] = self.pointer?;
        let bar = geom.bar?;
        let (delta, on) = match self.bar_capture? {
            BarCapture::Arrow(dir) => {
                let arrow = if dir < 0 { bar.up } else { bar.down };
                (dir, arrow.contains(x, y))
            }
            BarCapture::Track(dir) => {
                let side = if dir < 0 {
                    y < bar.thumb.y
                } else {
                    y >= bar.thumb.y + bar.thumb.height
                };
                let page = i32::try_from(geom.visible_rows.max(1)).unwrap_or(1);
                (dir * page, bar.track.contains(x, y) && side)
            }
            BarCapture::Thumb { .. } => return None,
        };
        on.then_some(delta)
    }

    fn held_arrow(&self, geom: &ScrollGeometry) -> Option<i32> {
        let Some(BarCapture::Arrow(dir)) = self.bar_capture else {
            return None;
        };
        let [x, y] = self.pointer?;
        let bar = geom.bar?;
        let arrow = if dir < 0 { bar.up } else { bar.down };
        arrow.contains(x, y).then_some(dir)
    }

    /// Advances a held scrollbar arrow or track repeat timer (`0x5f6dc8..0x5f6e13`,
    /// strictly greater than `help::REPEAT_US` = 200 ms). Returns whether the
    /// visible scroll row changed.
    pub fn tick(&mut self, now_us: u64, screen: [i32; 2], art: &Art) -> bool {
        if !matches!(
            self.bar_capture,
            Some(BarCapture::Arrow(_) | BarCapture::Track(_))
        ) {
            return false;
        }
        let Some(stepped) = self.bar_stepped_us else {
            self.bar_stepped_us = Some(now_us);
            return false;
        };
        if now_us.saturating_sub(stepped) <= help::REPEAT_US {
            return false;
        }
        let geom = self.scroll_geometry(screen, art);
        let Some(delta) = self.held_step(&geom) else {
            return false;
        };
        self.bar_stepped_us = Some(now_us);
        let next = geom
            .scroll_row
            .saturating_add_signed(delta as isize)
            .min(geom.max_row);
        self.scroll_row = next;
        self.state.scroll_row = Some(next);
        self.scroll_follows_caret = false;
        next != geom.scroll_row
    }

    /// Microseconds from `now_us` until a held scrollbar arrow or track steps
    /// again, or `None` when nothing is repeating.
    pub fn next_step_us(&self, now_us: u64, screen: [i32; 2], art: &Art) -> Option<u64> {
        let geom = self.scroll_geometry(screen, art);
        self.held_step(&geom)?;
        let Some(stepped) = self.bar_stepped_us else {
            return Some(0);
        };
        Some((help::REPEAT_US + 1).saturating_sub(now_us.saturating_sub(stepped)))
    }

    pub fn selected_text(&self) -> Option<String> {
        self.state.selected_text(&self.message)
    }

    pub fn cut(&mut self) -> Option<String> {
        let out = self.state.cut(&mut self.message);
        if out.is_some() {
            self.scroll_follows_caret = true;
        }
        out
    }

    pub fn insert(&mut self, ch: char) -> bool {
        let changed = self.state.insert(&mut self.message, ch);
        if changed {
            self.scroll_follows_caret = true;
        }
        changed
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let changed = self.state.paste(&mut self.message, text);
        if changed {
            self.scroll_follows_caret = true;
        }
        changed
    }

    pub fn key(&mut self, key: Key, extend: bool, screen: [i32; 2], art: &Art) -> bool {
        let geom = self.scroll_geometry(screen, art);
        self.state.scroll_row = Some(geom.scroll_row);
        let fields = self.fields(screen, geom.text_field);
        let message = &self.message;
        let changed = match key {
            Key::Backspace => self.state.backspace(&mut self.message),
            Key::Delete => self.state.delete(&mut self.message),
            Key::Horizontal { right, word: true } => {
                self.state
                    .move_word(message, if right { 1 } else { -1 }, extend)
            }
            Key::Horizontal { right: true, .. } => self.state.move_right(message, extend),
            Key::Horizontal { right: false, .. } => self.state.move_left(message, extend),
            Key::Vertical { down, page } => {
                let step = if page {
                    geom.visible_rows.max(1) as isize
                } else {
                    1
                };
                self.state.move_vertical(
                    message,
                    Some(&fields),
                    art,
                    if down { step } else { -step },
                    extend,
                )
            }
            Key::Edge {
                end: false,
                whole: false,
            } => self
                .state
                .home_in_layout(message, Some(&fields), Some(art), extend),
            Key::Edge {
                end: true,
                whole: false,
            } => self
                .state
                .end_in_layout(message, Some(&fields), Some(art), extend),
            Key::Edge {
                end: false,
                whole: true,
            } => self.state.text_home(message, extend),
            Key::Edge {
                end: true,
                whole: true,
            } => self.state.text_end(message, extend),
            Key::Overwrite => self.state.toggle_overwrite(),
            Key::SelectAll => self.state.select_all(message),
        };
        if key != Key::Overwrite {
            let scrolled = self.sync_scroll_to_caret(screen, art);
            return changed || scrolled;
        }
        changed
    }

    /// Scrolls the text viewport by `delta_lines` (positive scrolls down,
    /// negative scrolls up) without moving the caret.
    pub fn wheel(&mut self, delta_lines: i32, screen: [i32; 2], art: &Art) -> bool {
        if delta_lines == 0 {
            return false;
        }
        let geom = self.scroll_geometry(screen, art);
        if geom.max_row == 0 {
            return false;
        }
        let next = geom
            .scroll_row
            .saturating_add_signed(delta_lines as isize)
            .min(geom.max_row);
        self.scroll_row = next;
        self.state.scroll_row = Some(next);
        self.scroll_follows_caret = false;
        next != geom.scroll_row
    }

    /// A press: a button is held, a scrollbar part acts, or the caret moves in
    /// the field. Returns whether it held a button (which clicks).
    pub fn press(&mut self, point: [i32; 2], extend: bool, screen: [i32; 2], art: &Art) -> bool {
        self.pointer = Some(point);
        self.bar_capture = None;
        self.bar_stepped_us = None;
        let layout = self.layout(screen);
        let held = button_at(&layout, point);
        self.state.pressed_button = held;
        if held.is_some() {
            return true;
        }
        let geom = self.scroll_geometry(screen, art);
        self.last_text_field = Some(geom.text_field);
        let [x, y] = point;
        if let Some(bar) = geom.bar {
            if bar.up.contains(x, y) {
                let next = geom.scroll_row.saturating_sub(1);
                self.scroll_row = next;
                self.state.scroll_row = Some(next);
                self.scroll_follows_caret = false;
                self.bar_capture = Some(BarCapture::Arrow(-1));
                self.bar_stepped_us = None;
                return false;
            }
            if bar.down.contains(x, y) {
                let next = (geom.scroll_row + 1).min(geom.max_row);
                self.scroll_row = next;
                self.state.scroll_row = Some(next);
                self.scroll_follows_caret = false;
                self.bar_capture = Some(BarCapture::Arrow(1));
                self.bar_stepped_us = None;
                return false;
            }
            if bar.thumb.contains(x, y) {
                self.scroll_row = geom.scroll_row;
                self.state.scroll_row = Some(geom.scroll_row);
                self.scroll_follows_caret = false;
                self.bar_capture = Some(BarCapture::Thumb {
                    grab_y: y - bar.thumb.y,
                });
                return false;
            }
            if bar.track.contains(x, y) {
                let page = geom.visible_rows.max(1);
                let (next, dir) = if y < bar.thumb.y {
                    (geom.scroll_row.saturating_sub(page), -1)
                } else {
                    ((geom.scroll_row + page).min(geom.max_row), 1)
                };
                self.scroll_row = next;
                self.state.scroll_row = Some(next);
                self.scroll_follows_caret = false;
                self.bar_capture = Some(BarCapture::Track(dir));
                self.bar_stepped_us = None;
                return false;
            }
        }
        self.scroll_row = geom.scroll_row;
        self.state.scroll_row = Some(geom.scroll_row);
        let fields = self.fields(screen, geom.text_field);
        if self
            .state
            .click_entry(&fields, &self.message, art, point, extend)
        {
            let _ = self.sync_scroll_to_caret(screen, art);
        }
        false
    }

    pub fn double_click(&mut self, point: [i32; 2], screen: [i32; 2]) -> bool {
        let [x, y] = point;
        let text_field = self
            .last_text_field
            .unwrap_or_else(|| self.layout(screen).field);
        self.bar_capture.is_none()
            && text_field.contains(x, y)
            && self.state.select_word(&self.message)
    }

    /// The pointer moved to `point` (or left): a held thumb scrolls, a held
    /// entry drag selects, and a button under it lights.
    pub fn hover(&mut self, point: Option<[i32; 2]>, screen: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(screen);
        let geom_before = self.scroll_geometry(screen, art);
        let arrow_before = self.held_arrow(&geom_before);
        let changed = point.and_then(|p| button_at(&layout, p))
            != self.pointer.and_then(|p| button_at(&layout, p));
        self.pointer = point;
        if let Some(capture) = self.bar_capture {
            if let (BarCapture::Thumb { grab_y }, Some([_, y])) = (capture, point) {
                let geom = self.scroll_geometry(screen, art);
                if let Some(bar) = geom.bar
                    && geom.max_row > 0
                {
                    let travel = (bar.track.height - help::BAR_CELL).max(1);
                    let thumb_top = (y - grab_y - bar.track.y).clamp(0, travel);
                    let next = ((i64::from(thumb_top) * i64::from(geom.max_row as i32)
                        + i64::from(travel) / 2)
                        / i64::from(travel))
                    .clamp(0, i64::from(geom.max_row as i32))
                        as usize;
                    let moved = next != self.scroll_row;
                    self.scroll_row = next;
                    self.state.scroll_row = Some(next);
                    self.scroll_follows_caret = false;
                    return changed || moved;
                }
            }
            let arrow_after = self.held_arrow(&geom_before);
            return changed || arrow_before != arrow_after;
        }
        let geom = self.scroll_geometry(screen, art);
        self.last_text_field = Some(geom.text_field);
        self.state.scroll_row = Some(geom.scroll_row);
        let fields = self.fields(screen, geom.text_field);
        let dragged =
            point.is_some_and(|point| self.state.drag_entry(&fields, &self.message, art, point));
        if dragged {
            let _ = self.sync_scroll_to_caret(screen, art);
        }
        changed || dragged
    }

    pub fn dragging_entry(&self) -> bool {
        self.state.dragging_entry.is_some() || self.bar_capture.is_some()
    }

    /// A release: the button it lets go of over itself acts.
    pub fn release(&mut self, point: Option<[i32; 2]>, screen: [i32; 2]) -> Option<Action> {
        if point.is_some() {
            self.pointer = point;
        }
        self.bar_capture = None;
        self.bar_stepped_us = None;
        self.state.release_entry();
        let pressed = self.state.pressed_button.take()?;
        let released = button_at(&self.layout(screen), point?)?;
        (pressed == released).then_some([Action::Ok, Action::Cancel][pressed])
    }

    pub fn sync_blink(&mut self, clock_us: u64) -> bool {
        self.state.sync_blink(clock_us)
    }

    pub fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        self.state.next_blink_us(clock_us)
    }

    /// `0x50d4d4`: the frame, the inset, the field (and scrollbar when
    /// overflowing), then the buttons.
    pub fn draw(&self, frame: &mut Frame, screen: [i32; 2], art: &Art) {
        let layout = self.layout(screen);
        match art.image(dialog::BACKGROUND) {
            Some(sheet) => dialog::draw_nine_slice(frame, sheet, layout.window),
            None => frame.fill(layout.window, FILL),
        }
        if let Some(inset) = art.image(INSET) {
            let source = Rect::new(0, 0, inset.width as i32, inset.height as i32);
            frame.draw(inset, source, [layout.inset.x, layout.inset.y]);
        }
        let geom = self.scroll_geometry(screen, art);
        if let Some(font) = art.font(FONT) {
            if geom.bar.is_some() {
                frame.fill(layout.field, FILL);
            }
            let mut draw_state = self.state.clone();
            draw_state.scroll_row = Some(geom.scroll_row);
            dialog::draw_multiline_entry(
                frame,
                font,
                geom.text_field,
                self.text(),
                &draw_state,
                [FILL, INK],
                false,
            );
        }
        if let Some(bar) = geom.bar {
            bar.draw(frame, art, self.held_arrow(&geom));
        }
        let hot = self.pointer.and_then(|p| button_at(&layout, p));
        for (index, (rect, label)) in layout.buttons.into_iter().zip(&self.labels).enumerate() {
            let held = self.state.pressed_button == Some(index);
            let (cell, rgb) = match (held, hot == Some(index)) {
                (true, true) => (1, BUTTON_SELECTED),
                (_, true) => (2, BUTTON_HOVER),
                _ => (0, LABEL),
            };
            dialog::draw_button(frame, art, rect, label, cell, rgb);
        }
    }
}

fn button_at(layout: &Layout, [x, y]: [i32; 2]) -> Option<usize> {
    layout.buttons.iter().position(|rect| rect.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> [String; 2] {
        ["Yes".into(), "No".into()]
    }

    fn editor(text: &str) -> (Editor, Art) {
        let art = Art::clean_room_procedural();
        (Editor::new(text.into(), labels(), &art), art)
    }

    #[test]
    fn layout_is_the_inset_with_margins_and_two_buttons_in_thirds() {
        let layout = Layout::new([800, 600], DEFAULT_INSET);
        assert_eq!(layout.window, Rect::new(215, 177, 369, 245));
        assert_eq!(layout.inset, Rect::new(231, 193, 337, 164));
        assert_eq!(layout.field, Rect::new(235, 197, 329, 156));
        assert_eq!(
            layout.buttons,
            [
                Rect::new(215 + 56, 177 + 196, 100, 33),
                Rect::new(215 + 212, 177 + 196, 100, 33),
            ]
        );
        // An odd leftover halves toward zero.
        let odd = Layout::new([801, 601], DEFAULT_INSET);
        assert_eq!([odd.window.x, odd.window.y], [216, 178]);
    }

    #[test]
    fn the_text_opens_selected_and_only_newline_of_the_controls_types() {
        let (mut editor, _) = editor("Bio one.");
        assert_eq!(editor.selected_text().as_deref(), Some("Bio one."));
        assert!(!editor.insert('\t'));
        assert!(!editor.insert('\0'));
        assert!(!editor.insert('🦊'));
        assert!(editor.insert('é'));
        assert!(editor.insert('\n'));
        assert_eq!(editor.text(), "é\n");
    }

    #[test]
    fn insert_and_paste_cap_windows_1252_bytes() {
        let (mut editor, art) = editor("");
        for _ in 0..LIMIT {
            assert!(editor.insert('é'));
        }
        assert!(!editor.insert('b'));
        let mut editor = Editor::new("Bio one.".into(), labels(), &art);
        assert!(editor.paste(&format!("{}\r\n", "é".repeat(LIMIT + 1))));
        assert_eq!(editor.text(), "é".repeat(LIMIT));
        assert!(!editor.paste("b"));
        let mut editor = Editor::new(String::new(), labels(), &art);
        assert!(editor.paste("a\r\nb\0\u{0001}c"));
        assert_eq!(editor.text(), "a\nbc");
    }

    #[test]
    fn navigation_uses_wrapped_rows_and_the_page_height() {
        let (mut editor, art) = editor(&"abc def ".repeat(200));
        let screen = [800, 600];
        let edge = Key::Edge {
            end: false,
            whole: true,
        };
        assert!(editor.key(edge, false, screen, &art));
        let down = Key::Vertical {
            down: true,
            page: false,
        };
        assert!(editor.key(down, false, screen, &art));
        let second_row = editor.state.caret.unwrap();
        assert!(second_row > 0 && second_row < 100);
        let page = Key::Vertical {
            down: true,
            page: true,
        };
        assert!(editor.key(page, false, screen, &art));
        assert!(editor.state.caret.unwrap() > second_row + 100);
    }

    #[test]
    fn buttons_act_on_release_over_the_button_pressed() {
        let (mut editor, art) = editor("Bio");
        let screen = [800, 600];
        let [ok, cancel] = editor.layout(screen).buttons;
        let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
        assert!(editor.press(centre(ok), false, screen, &art));
        assert_eq!(editor.release(Some(centre(cancel)), screen), None);
        assert!(editor.press(centre(cancel), false, screen, &art));
        assert_eq!(
            editor.release(Some(centre(cancel)), screen),
            Some(Action::Cancel)
        );
        assert!(editor.press(centre(ok), false, screen, &art));
        assert_eq!(editor.release(Some(centre(ok)), screen), Some(Action::Ok));
        // A press in the field holds no button.
        let field = editor.layout(screen).field;
        assert!(!editor.press(centre(field), false, screen, &art));
        assert_eq!(editor.release(Some(centre(ok)), screen), None);
    }

    #[test]
    fn draws_the_frame_field_and_buttons_inside_the_window() {
        let (editor, art) = editor("Bio");
        let mut frame = Frame::new(800, 600, [1, 2, 3]);
        editor.draw(&mut frame, [800, 600], &art);
        let layout = editor.layout([800, 600]);
        let w = layout.window;
        for (x, y) in [(w.x - 1, w.y), (w.x, w.y - 1), (w.x + w.width, w.y)] {
            assert_eq!(frame.pixel(x, y), Some([1, 2, 3]), "outside ({x}, {y})");
        }
        // The field's fill under no text.
        let f = layout.field;
        assert_eq!(
            frame.pixel(f.x + f.width - 3, f.y + f.height - 3),
            Some(FILL)
        );
        let drawn = (w.y..w.y + w.height)
            .flat_map(|y| (w.x..w.x + w.width).map(move |x| (x, y)))
            .filter(|&(x, y)| frame.pixel(x, y) != Some([1, 2, 3]))
            .count();
        assert_eq!(drawn, (w.width * w.height) as usize);
    }

    #[test]
    fn scrollbar_appears_on_overflow_and_scrolls_via_arrows_track_thumb_and_wheel() {
        let screen = [800, 600];
        let (short_ed, art) = editor("Short bio");
        assert!(!short_ed.has_scrollbar(screen, &art));
        assert_eq!(short_ed.scroll_row(screen, &art), 0);

        // Long text overflows the 156 px field height and attaches the native
        // vertical scrollbar (`0x50d2b0` -> `0x5f4afa(1)`).
        let long_text: String = (1..=45)
            .map(|i| format!("Line {i:02} biography text\n"))
            .collect();
        let (mut long_ed, art) = editor(&long_text);
        assert!(long_ed.has_scrollbar(screen, &art));
        let bottom_row = long_ed.scroll_row(screen, &art);
        assert!(bottom_row > 0, "initial caret at end should scroll down");
        let initial_caret = long_ed.state.caret;

        // Up arrow decrements scroll row by 1 without moving the caret, and
        // holding it repeats strictly after `help::REPEAT_US` (200 ms, `0x5f6e13`).
        let bar = long_ed.scroll_geometry(screen, &art).bar.expect("bar");
        let centre = |r: Rect| [r.x + r.width / 2, r.y + r.height / 2];
        assert!(!long_ed.press(centre(bar.up), false, screen, &art));
        assert!(long_ed.dragging_entry(), "held arrow captures pointer");
        assert_eq!(long_ed.scroll_row(screen, &art), bottom_row - 1);
        assert_eq!(long_ed.state.caret, initial_caret);
        assert_eq!(long_ed.next_step_us(1_000_000, screen, &art), Some(0));
        assert!(!long_ed.tick(1_000_000, screen, &art));
        assert!(!long_ed.tick(1_000_000 + help::REPEAT_US, screen, &art));
        assert!(long_ed.tick(1_000_000 + help::REPEAT_US + 1, screen, &art));
        assert_eq!(long_ed.scroll_row(screen, &art), bottom_row - 2);
        assert_eq!(long_ed.release(Some(centre(bar.up)), screen), None);
        assert!(!long_ed.dragging_entry());

        // Down arrow increments back toward bottom.
        assert!(!long_ed.press(centre(bar.down), false, screen, &art));
        assert_eq!(long_ed.scroll_row(screen, &art), bottom_row - 1);
        assert_eq!(long_ed.release(Some(centre(bar.down)), screen), None);

        // Double-clicking the 3 px gutter right of the scrollbar must not
        // select a word in the text field.
        let field = long_ed.layout(screen).field;
        let gutter_pt = [field.x + field.width - 1, field.y + 10];
        assert!(!long_ed.double_click(gutter_pt, screen));

        // Clicking track above thumb pages up; wheel scrolls up/down cleanly.
        let bar = long_ed.scroll_geometry(screen, &art).bar.expect("bar");
        let above_thumb = [bar.track.x + 8, bar.track.y + 2];
        assert!(!long_ed.press(above_thumb, false, screen, &art));
        let after_page = long_ed.scroll_row(screen, &art);
        assert!(after_page < bottom_row - 1);
        assert_eq!(long_ed.release(Some(above_thumb), screen), None);

        assert!(long_ed.wheel(-3, screen, &art));
        assert!(long_ed.scroll_row(screen, &art) < after_page);

        // Dragging thumb to top of track scrolls to row 0 and keeps capture.
        let bar = long_ed.scroll_geometry(screen, &art).bar.expect("bar");
        let thumb_pt = centre(bar.thumb);
        assert!(!long_ed.press(thumb_pt, false, screen, &art));
        assert!(long_ed.dragging_entry());
        let _ = long_ed.hover(Some([thumb_pt[0], bar.track.y]), screen, &art);
        assert_eq!(long_ed.scroll_row(screen, &art), 0);
        assert_eq!(
            long_ed.release(Some([thumb_pt[0], bar.track.y]), screen),
            None
        );

        // Caret is still at the end of text while scrolled to row 0: pressing
        // Down (which leaves the caret unchanged at the last line) must still
        // re-follow and scroll back to the caret.
        assert!(long_ed.key(
            Key::Vertical {
                down: true,
                page: false,
            },
            false,
            screen,
            &art,
        ));
        assert!(long_ed.scroll_row(screen, &art) > 0);

        // Typing brings the caret back into view (`scroll_follows_caret`).
        let _ = long_ed.key(
            Key::Edge {
                end: true,
                whole: true,
            },
            false,
            screen,
            &art,
        );
        assert!(long_ed.insert('!'));
        assert!(long_ed.scroll_row(screen, &art) > 0);

        // Drawing with scrollbar paints cleanly inside the window rect.
        let mut frame = Frame::new(800, 600, [1, 2, 3]);
        long_ed.draw(&mut frame, screen, &art);
        let w = long_ed.layout(screen).window;
        assert_eq!(frame.pixel(w.x - 1, w.y), Some([1, 2, 3]));
        let bar = long_ed.scroll_geometry(screen, &art).bar.expect("bar");
        assert_ne!(
            frame.pixel(bar.up.x + 8, bar.up.y + 8),
            Some(FILL),
            "scrollbar up arrow should draw over the black field"
        );
    }
}
