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
    hud::LABEL,
};
use sims_content::ui_graphics::UiGraphics;

/// The inset art the field sits on (`0x137f`, read at `0x50d149`).
pub const INSET: i32 = 4991;
/// The art the window reads.
pub const RESOURCES: [i32; 3] = [dialog::BACKGROUND, dialog::BUTTON, INSET];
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

/// The open window.
#[derive(Debug, Clone)]
pub struct Editor {
    message: Message,
    state: DialogState,
    /// OK's and Cancel's labels.
    labels: [String; 2],
    inset: [i32; 2],
    pointer: Option<[i32; 2]>,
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
        }
    }

    pub fn text(&self) -> &str {
        self.message.entry.as_deref().unwrap_or_default()
    }

    pub fn layout(&self, screen: [i32; 2]) -> Layout {
        Layout::new(screen, self.inset)
    }

    fn fields(&self, screen: [i32; 2]) -> Fields {
        let layout = self.layout(screen);
        Fields {
            caller: 0,
            rect: layout.window,
            title: [layout.window.x, layout.window.y],
            icon: None,
            lines: Vec::new(),
            buttons: layout.buttons.to_vec(),
            entry: Some(layout.field),
            secondary_entry: None,
            choices: Vec::new(),
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        self.state.selected_text(&self.message)
    }

    pub fn cut(&mut self) -> Option<String> {
        self.state.cut(&mut self.message)
    }

    pub fn insert(&mut self, ch: char) -> bool {
        self.state.insert(&mut self.message, ch)
    }

    pub fn paste(&mut self, text: &str) -> bool {
        self.state.paste(&mut self.message, text)
    }

    pub fn key(&mut self, key: Key, extend: bool, screen: [i32; 2], art: &Art) -> bool {
        let fields = self.fields(screen);
        let message = &self.message;
        match key {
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
                    let field = self.layout(screen).field;
                    art.font(FONT).map_or(1, |font| {
                        ((field.height - 4) / font.line_height.max(1)).max(1)
                    }) as isize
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
        }
    }

    /// A press: a button is held, or the caret moves in the field.
    /// Returns whether it held a button (which clicks).
    pub fn press(&mut self, point: [i32; 2], extend: bool, screen: [i32; 2], art: &Art) -> bool {
        self.pointer = Some(point);
        let fields = self.fields(screen);
        let held = button_at(&self.layout(screen), point);
        self.state.pressed_button = held;
        if held.is_none() {
            self.state
                .click_entry(&fields, &self.message, art, point, extend);
        }
        held.is_some()
    }

    pub fn double_click(&mut self, point: [i32; 2], screen: [i32; 2]) -> bool {
        let [x, y] = point;
        self.layout(screen).field.contains(x, y) && self.state.select_word(&self.message)
    }

    /// The pointer moved to `point` (or left): a held drag selects, and a
    /// button under it lights.
    pub fn hover(&mut self, point: Option<[i32; 2]>, screen: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(screen);
        let changed = point.and_then(|p| button_at(&layout, p))
            != self.pointer.and_then(|p| button_at(&layout, p));
        self.pointer = point;
        let fields = self.fields(screen);
        let dragged =
            point.is_some_and(|point| self.state.drag_entry(&fields, &self.message, art, point));
        changed || dragged
    }

    pub fn dragging_entry(&self) -> bool {
        self.state.dragging_entry.is_some()
    }

    /// A release: the button it lets go of over itself acts.
    pub fn release(&mut self, point: Option<[i32; 2]>, screen: [i32; 2]) -> Option<Action> {
        if point.is_some() {
            self.pointer = point;
        }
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

    /// `0x50d4d4`: the frame, the inset, the field, then the buttons.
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
        if let Some(font) = art.font(FONT) {
            dialog::draw_multiline_entry(
                frame,
                font,
                layout.field,
                self.text(),
                &self.state,
                [FILL, INK],
                false,
            );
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
}
