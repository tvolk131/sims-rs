//! A standalone multiline biography editor built on the shared text field.

use crate::{
    art::{Art, build_clean_room_font},
    dialog::{self, DialogState, FrameStyle, Layout, Message},
    frame::{Frame, Rect},
};

const LIMIT: usize = 2048;
const TITLE: &str = "Biography";
const BUTTONS: [&str; 2] = ["Discard", "Apply"];
const SIZE: [i32; 2] = [420, 280];
const PAPER: [u8; 3] = [250, 248, 242];
const TEXT: [u8; 3] = [26, 43, 38];

pub fn art() -> Art {
    let mut art = Art::default();
    for size in [12, 16] {
        art.insert_font(size, build_clean_room_font(size));
    }
    art
}

#[derive(Clone, Copy)]
pub enum Key {
    Backspace,
    Delete,
    Horizontal { right: bool, word: bool },
    Vertical { down: bool, page: bool },
    Edge { end: bool, whole: bool },
    Overwrite,
    SelectAll,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Discard,
    Apply,
}

pub struct Editor {
    message: Message,
    state: DialogState,
    hot_button: Option<usize>,
}

impl Editor {
    pub fn new(text: String) -> Self {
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
            presentation: Default::default(),
        };
        Self {
            state: DialogState::for_multiline_entry(&message, LIMIT),
            message,
            hot_button: None,
        }
    }

    pub fn text(&self) -> &str {
        self.message.entry.as_deref().unwrap_or_default()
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
                let layout = self.layout(screen);
                let step = if page {
                    art.font(12).map_or(1, |font| {
                        ((layout.entry.unwrap().height - 4) / font.line_height.max(1)).max(1)
                    }) as isize
                } else {
                    1
                };
                self.state.move_vertical(
                    message,
                    Some(&layout),
                    art,
                    if down { step } else { -step },
                    extend,
                )
            }
            Key::Edge { end, whole } => {
                let layout = self.layout(screen);
                match (end, whole) {
                    (false, false) => {
                        self.state
                            .home_in_layout(message, Some(&layout), Some(art), extend)
                    }
                    (true, false) => {
                        self.state
                            .end_in_layout(message, Some(&layout), Some(art), extend)
                    }
                    (false, true) => self.state.text_home(message, extend),
                    (true, true) => self.state.text_end(message, extend),
                }
            }
            Key::Overwrite => self.state.toggle_overwrite(),
            Key::SelectAll => self.state.select_all(message),
        }
    }

    pub fn layout(&self, screen: [i32; 2]) -> Layout {
        let [w, h] = SIZE;
        let [x, y] = [(screen[0] - w) / 2, (screen[1] - h) / 2];
        Layout {
            caller: 0,
            rect: Rect::new(x, y, w, h),
            title: [x + 18, y + 13],
            icon: None,
            lines: Vec::new(),
            buttons: vec![
                Rect::new(x + 204, y + 231, 92, 31),
                Rect::new(x + 310, y + 231, 92, 31),
            ],
            entry: Some(Rect::new(x + 18, y + 45, 384, 172)),
            secondary_entry: None,
        }
    }

    pub fn press(&mut self, point: [i32; 2], extend: bool, screen: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(screen);
        self.hot_button = button_at(&layout, point);
        self.state.pressed_button = self.hot_button;
        self.state
            .click_entry(&layout, &self.message, art, point, extend);
        self.hot_button.is_some()
    }

    pub fn double_click(&mut self, point: [i32; 2], screen: [i32; 2]) -> bool {
        let field = self.layout(screen).entry.unwrap();
        field.contains(point[0], point[1]) && self.state.select_word(&self.message)
    }

    pub fn hover(&mut self, point: Option<[i32; 2]>, screen: [i32; 2], art: &Art) -> bool {
        let layout = self.layout(screen);
        let hot = point.and_then(|point| button_at(&layout, point));
        let changed = self.hot_button != hot;
        self.hot_button = hot;
        let dragged =
            point.is_some_and(|point| self.state.drag_entry(&layout, &self.message, art, point));
        changed || dragged
    }

    pub fn dragging_entry(&self) -> bool {
        self.state.dragging_entry.is_some()
    }

    pub fn release(&mut self, point: Option<[i32; 2]>, screen: [i32; 2]) -> Option<Action> {
        self.state.release_entry();
        let pressed = self.state.pressed_button.take()?;
        let released = button_at(&self.layout(screen), point?)?;
        (pressed == released).then_some([Action::Discard, Action::Apply][pressed])
    }

    pub fn sync_blink(&mut self, clock_us: u64) -> bool {
        self.state.sync_blink(clock_us)
    }

    pub fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        self.state.next_blink_us(clock_us)
    }

    pub fn draw(&self, frame: &mut Frame, screen: [i32; 2], art: &Art) {
        let layout = self.layout(screen);
        let rect = layout.rect;
        frame.fill(
            Rect::new(rect.x + 4, rect.y + 4, rect.width, rect.height),
            [24, 32, 30],
        );
        frame.fill(rect, [220, 228, 220]);
        frame.fill(Rect::new(rect.x, rect.y, rect.width, 3), [51, 108, 85]);
        if let Some(font) = art.font(16) {
            font.draw(frame, TITLE, layout.title, TEXT);
        }
        let Some(font) = art.font(12) else {
            return;
        };
        dialog::draw_multiline_entry(
            frame,
            font,
            layout.entry.unwrap(),
            self.text(),
            &self.state,
            [PAPER, TEXT],
        );
        for (index, (rect, label)) in layout.buttons.into_iter().zip(BUTTONS).enumerate() {
            let hot = self.hot_button == Some(index);
            let held = hot && self.state.pressed_button == Some(index);
            let (fill, ink) = match (index, held, hot) {
                (_, true, _) => ([28, 68, 53], PAPER),
                (1, _, true) => ([43, 89, 71], PAPER),
                (1, _, _) => ([51, 108, 85], PAPER),
                (_, _, true) => ([239, 244, 237], TEXT),
                _ => (PAPER, TEXT),
            };
            frame.fill(rect, fill);
            font.draw(
                frame,
                label,
                [
                    rect.x + (rect.width - font.width(label)) / 2,
                    rect.y + (rect.height - font.line_height) / 2,
                ],
                ink,
            );
        }
    }
}

fn button_at(layout: &Layout, [x, y]: [i32; 2]) -> Option<usize> {
    layout.buttons.iter().position(|rect| rect.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_centers_the_panel_and_contains_the_field_and_actions() {
        let layout = Editor::new(String::new()).layout([801, 601]);
        assert_eq!(layout.rect, Rect::new(190, 160, 420, 280));
        assert_eq!(layout.entry, Some(Rect::new(208, 205, 384, 172)));
        assert_eq!(
            layout.buttons,
            [Rect::new(394, 391, 92, 31), Rect::new(500, 391, 92, 31)]
        );
    }

    #[test]
    fn existing_text_is_selected_and_controls_except_newline_are_ignored() {
        let mut editor = Editor::new("Bio one.".into());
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
        let mut editor = Editor::new(String::new());
        for _ in 0..LIMIT {
            assert!(editor.insert('é'));
        }
        assert!(!editor.insert('b'));
        let mut editor = Editor::new("Bio one.".into());
        assert!(editor.paste(&format!("{}\\r\\n", "é".repeat(LIMIT + 1))));
        assert_eq!(editor.text(), "é".repeat(LIMIT));
        assert!(!editor.paste("b"));
        let mut editor = Editor::new(String::new());
        assert!(editor.paste("a\r\nb\0\u{0001}c"));
        assert_eq!(editor.text(), "a\nbc");
    }

    #[test]
    fn navigation_uses_wrapped_rows_and_page_height() {
        let art = art();
        let mut editor = Editor::new("abc def ".repeat(200));
        let screen = [800, 600];
        assert!(editor.key(
            Key::Edge {
                end: false,
                whole: true
            },
            false,
            screen,
            &art
        ));
        assert!(editor.key(
            Key::Vertical {
                down: true,
                page: false
            },
            false,
            screen,
            &art
        ));
        let second_row = editor.state.caret.unwrap();
        assert!(second_row > 0 && second_row < 100);
        assert!(editor.key(
            Key::Vertical {
                down: true,
                page: true
            },
            false,
            screen,
            &art
        ));
        assert!(editor.state.caret.unwrap() > second_row + 100);
    }
}
