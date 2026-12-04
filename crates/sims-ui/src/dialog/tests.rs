//! The dialog tests and their shared fixtures.

use super::draw::{BOTTOM, FILL, LEFT, RIGHT, TOP, draw_entry, frame_color};
use super::icons::{global_picture, in_portrait_table, job_picture};
use super::layout::{PAD, text_box};
use super::state::word_target;
use super::tokens::{parse_token_numbers, replace_token_safe};
use super::*;

mod drawing;
mod editing;
mod format;
mod layout;
mod presentation;

fn art() -> Art {
    let mut art = Art::default();
    art.insert_font(TITLE_FONT, crate::font::tests::font());
    art.insert_font(BODY_FONT, crate::font::tests::font());
    art.insert(
        BUTTON,
        Image {
            width: 260,
            height: 33,
            rgba: vec![255; 260 * 33 * 4],
        },
    );
    art
}

/// An 80 by 20 strip of four 20 by 20 cells, cell `k` filled with
/// `[base, 40 * k, 0]`.
fn radio_strip(base: u8) -> Image {
    let mut rgba = Vec::with_capacity(80 * 20 * 4);
    for _ in 0..20 {
        for x in 0..80u8 {
            rgba.extend_from_slice(&[base, 40 * (x / 20), 0, 255]);
        }
    }
    Image {
        width: 80,
        height: 20,
        rgba,
    }
}

fn message(text: &str, buttons: usize) -> Message {
    Message {
        caller: 7,
        title: "AB".into(),
        text: text.into(),
        buttons: vec!["AB".into(); buttons],
        icon: None,
        entry: None,
        secondary_entry: None,
        frame: FrameStyle::Popup,
        save_card: false,
        choices: Vec::new(),
        presentation: Presentation::default(),
    }
}

fn field(text: &str) -> (Message, DialogState) {
    let m = Message::prompt("Name", "Enter name:", text, vec!["OK".into()]);
    let mut state = DialogState::for_message(&m);
    state.selection = None;
    (m, state)
}

fn presented(text: &str, buttons: usize, presentation: Presentation) -> Message {
    Message {
        presentation,
        ..message(text, buttons)
    }
}

const NON_MODAL: Presentation = Presentation {
    modal: false,
    anchored: false,
    hide_title: false,
    large: false,
};
