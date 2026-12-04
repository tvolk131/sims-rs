//! Laying a dialog out: its text boxes, its icon, its buttons and its size.

use super::*;

/// The fonts: the title in `variablesans_14`, the rest in `_12`.
pub(super) const TITLE_FONT: u8 = 14;
pub(super) const BODY_FONT: u8 = 12;
/// How far in from the frame's edge the parts are laid out: a third of
/// the frame's art (0x524a31) and 9 more (0x524257). The frame's art is
/// not identified; 12 gives the 21 pixels measured.
pub(super) const INSET: i32 = 12;
pub(super) const PAD: i32 = 9;
/// Space between the title, the text and the buttons, and beside the
/// icon (0x524257).
const GAP: i32 = 18;
/// A button is at least 100 wide (0x52373c); its height is the art's.
pub(crate) const BUTTON_SIZE: [i32; 2] = [100, 33];
/// The text is at least 30 wider than each button, together (0x524257).
const BUTTON_ROOM: i32 = 30;
/// The text's least width with neither title nor icon (0x524257).
const PLAIN_WIDTH: i32 = 100;
/// The title's box is its text and 4 more across: inferred from where
/// the measured title sits, since the title is centered by its box.
const TITLE_BOX: i32 = 4;
/// The width search (0x523fe3) aims at a dialog twice as wide as tall
/// (0x523409), is done within 0.05 of it, and halves the gap until it
/// is 20 or less, for at most 10 tries.
pub(super) const ASPECT: f64 = 2.0;
/// A large dialog's (operand 5 bit 7) aim: 1.2 times as wide as tall
/// (the old prototype's `choose_width`).
pub(super) const LARGE_ASPECT: f64 = 1.2;
const CLOSE: f64 = 0.05f32 as f64;
const STEP: i32 = 20;
const TRIES: i32 = 10;
/// The dialog's width before it is first laid out (0x524001).
const FIRST_WIDTH: i32 = 300;
/// The widest text tried. The original doubles without end until the
/// dialog is wide enough; a text of many short lines never gets there.
const WIDEST: i32 = 1 << 20;

/// A laid-out dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub caller: u16,
    pub rect: Rect,
    pub icon: Option<[i32; 2]>,
    pub title: [i32; 2],
    /// Each line of the message and where it starts.
    pub lines: Vec<(String, [i32; 2])>,
    /// The buttons, in answer order. A non-modal dialog has one: its
    /// [`DISMISS`] box, which answers with the first button.
    pub buttons: Vec<Rect>,
    /// The entry field of a dialog that asks for text (or Lot Name on a Save Card).
    pub entry: Option<Rect>,
    /// The Lot Description field of an edit-mode Save Card (`0x50dbb2..0x50dc50`).
    pub secondary_entry: Option<Rect>,
    /// A radio dialog's rows: each row's [`RADIO`] box (the only part a
    /// press checks) and where its label starts.
    pub choices: Vec<(Rect, [i32; 2])>,
}

/// The message box at `width` (0x535266): the lines beside the icon,
/// those under it, and its height. `band` is the room the icon takes,
/// across and down, in whole lines; the lines that fit down it go beside
/// the icon, the rest under the band.
pub(super) struct TextBox {
    pub(super) beside: Vec<String>,
    pub(super) below: Vec<String>,
    pub(super) height: i32,
    /// The one line left over that is drawn beside the icon (0x5350b8),
    /// as the last of `beside`.
    pub(super) promoted: bool,
}

/// Splits `text` into the lines a box `width` wide gives, at most
/// `most` of them, and how many characters they take.
fn split(font: &Font, text: &[char], width: i32, most: usize) -> (Vec<String>, usize) {
    let (mut lines, mut at) = (Vec::new(), 0);
    while at < text.len() && lines.len() < most {
        let n = font.fit(&text[at..], width).clamp(1, text.len() - at);
        lines.push(text[at..at + n].iter().filter(|&&c| c != '\n').collect());
        at += n;
    }
    (lines, at)
}

/// Whether the text goes beside the icon alone is the font's line count
/// at the width beside it ([`Font::line_count`], `0x5352e0`) against the
/// lines the band holds (`0x5352e9`). The lines beside are then that
/// many fitted lines. At a width of exactly 0 the count is 1 (when the
/// band holds a line): 1.91 draws the whole text in a box one line high
/// beside the icon, its draw (`0x60b4a1`) stops at the box's bottom
/// (`0x60b510`), so only the first line shows, and the dialog keeps the
/// band's height with nothing under it.
pub(super) fn text_box(font: &Font, text: &[char], width: i32, band: [i32; 2]) -> TextBox {
    let line = font.line_height.max(1);
    let fits = usize::try_from(band[1] / line).unwrap_or(0);
    let narrow = width.saturating_sub(band[0]);
    let count = font.line_count(text, narrow);
    if count <= fits {
        let (beside, _) = split(font, text, narrow, count);
        return TextBox {
            beside,
            below: Vec::new(),
            height: band[1],
            promoted: false,
        };
    }
    let (mut beside, used) = split(font, text, narrow, fits);
    let (mut below, _) = split(font, &text[used..], width, usize::MAX);
    let rows = i32::try_from(below.len()).unwrap_or(i32::MAX);
    // One line left over that fits beside the icon is drawn there, on
    // down from the others (0x534fe5). It fits by the font's measure
    // (0x5350ad: 0x60b7e2, the advances up to a zero byte and the
    // font's `width_extra`).
    let rest: String = text[used..].iter().take_while(|&&c| c != '\0').collect();
    let promoted = below.len() == 1 && font.box_width(&rest) <= narrow;
    if promoted {
        beside.append(&mut below);
    }
    TextBox {
        beside,
        below,
        height: band[1].saturating_add(rows.saturating_mul(line)),
        promoted,
    }
}

/// The dialog with its text `width` wide (or the least it may be).
struct Arranged {
    text_width: i32,
    text: TextBox,
    /// The buttons' top, from the dialog's.
    buttons: i32,
    size: [i32; 2],
}

impl Arranged {
    fn ratio(&self) -> f64 {
        f64::from(self.size[0]) / f64::from(self.size[1].max(1))
    }
}

/// Lays `message` out centered in a window of `size`, as the original's
/// message dialog lays itself out (0x523fe3, 0x524257). None without
/// the fonts.
///
/// - The text is at least as wide as the title, the icon and 18
///   between them, or the icon, or 100, and as the buttons with 30 more
///   each. Its width is then searched for a dialog twice as wide as
///   tall: doubled until it is at least that, halved until it is at
///   most that, then the two halved toward each other; the closer of the
///   last two is kept.
/// - The icon is at the top left; the text's lines that fit down the
///   icon's band go beside it, the rest under the band.
/// - The buttons are spread evenly across the text's width, an equal
///   gap before, between and after them, 18 under the text.
///
/// A dialog bigger than the window is narrowed to it, loses lines from
/// its end and keeps to the window's bottom, so a centered modal
/// dialog's buttons are on screen in any window 100 a button wide and
/// 54 high (an anchored one keeps to the window's right edge). That
/// guard is the port's own: the original sizes a dialog without the window
/// (0x523fe3, 0x524582..0x5245a0) and centers it (0x5dc247) without a clamp
/// (0x5ddb0c), so one bigger than the window overhangs every side by
/// half the excess and a modal one's buttons can be off screen.
///
/// An anchored dialog ([`Presentation::anchored`]) that fits the window
/// is put by the event owner's icon at its home
/// ([`crate::tutorial_icon::home`]), as the first anchored dialog is in
/// the original; [`layout_with_anchor`] takes another anchor.
pub fn layout(size: [i32; 2], message: &Message, art: &Art) -> Option<Layout> {
    layout_with_anchor(size, message, art, None)
}

/// [`layout()`], with the rect an anchored dialog is put by (mode 1,
/// `0x5235f5(1, &anchor)` at `0x436d36`), in window coordinates. The
/// caller (`0x436cea..0x436d5e`) passes the event owner's icon's
/// remembered rect (`+0x10c`, read by `0x4ff7fa`) while that is
/// non-empty, and the icon's own rect otherwise; `None` takes the icon's
/// home. The anchor is used only for an anchored dialog; any other is
/// centered.
pub fn layout_with_anchor(
    size: [i32; 2],
    message: &Message,
    art: &Art,
    anchor: Option<Rect>,
) -> Option<Layout> {
    let (title_font, body) = (art.font(TITLE_FONT)?, art.font(BODY_FONT)?);
    let size = size.map(|n| n.clamp(0, 32768));
    if message.save_card {
        return Some(layout_save_card(size, message, body));
    }
    if message.frame == FrameStyle::Generic {
        // A radio row's box is one cell of [`RADIO`] (20×20).
        let radio = art.cell(RADIO, 4, 0).map_or([20, 20], |cell| {
            [
                i32::try_from(cell.width).unwrap_or(20),
                i32::try_from(cell.height).unwrap_or(20),
            ]
        });
        return Some(layout_generic(size, message, body, radio));
    }
    // 0x524a31 / 0x5e8f6a: frame inset is (frame_bmp.width / 3, frame_bmp.height / 3):
    // (12, 12) for `PopupInfoTiles.bmp` (3008, 36×36), (10, 10) for `GenDlg.bmp` (22, 30×30).
    let fallback_inset = message.frame.default_inset();
    let (inset_x, inset_y) = art
        .image(message.frame.resource_id())
        .filter(|bmp| bmp.width >= 3 && bmp.height >= 3)
        .map_or((fallback_inset, fallback_inset), |bmp| {
            (
                i32::try_from(bmp.width / 3).unwrap_or(fallback_inset),
                i32::try_from(bmp.height / 3).unwrap_or(fallback_inset),
            )
        });
    // 0x524a6c..0x524ae7: a 45×45 (`0x2d × 0x2d`) portrait icon reserves
    // `SimStub.BMP` (`ICON_STUB` = 4992, 133×103) dimensions.
    let icon = message.icon.as_ref().map(|i| {
        if i.width == 45
            && i.height == 45
            && let Some(stub) = art.image(ICON_STUB)
        {
            return [
                i32::try_from(stub.width).unwrap_or(0).min(1024),
                i32::try_from(stub.height).unwrap_or(0).min(1024),
            ];
        }
        [
            i32::try_from(i.width).unwrap_or(0).min(1024),
            i32::try_from(i.height).unwrap_or(0).min(1024),
        ]
    });
    // Line heights come from the font files: keep them sane so nothing
    // below can overflow.
    let title_line = title_font.line_height.clamp(0, 1024);
    let line = body.line_height.clamp(1, 1024);
    let presentation = message.presentation;
    let aspect = presentation.aspect();
    let title = (!message.title.is_empty() && !presentation.hide_title)
        .then(|| title_font.width(&message.title).clamp(0, 1 << 16) + TITLE_BOX);
    let text: Vec<char> = message.text.chars().collect();
    // A non-modal dialog has no buttons along its bottom: its dismiss box
    // sits in the top right corner.
    let count = if presentation.modal {
        message.buttons.len().min(3)
    } else {
        0
    };
    let buttons = i32::try_from(count).unwrap_or(0);
    let icon_width = icon.map_or(0, |[w, _]| w);
    let least = match title {
        Some(title) => title + icon_width + GAP,
        None if icon_width != 0 => icon_width,
        None => PLAIN_WIDTH,
    }
    .max(buttons * (BUTTON_SIZE[0] + BUTTON_ROOM));
    let top = inset_x + PAD;
    let top_y = inset_y + PAD;
    let text_top = match title {
        Some(_) => top_y + title_line + GAP,
        None => top_y,
    };
    // The icon's band reaches 18 under it (from the inset's top,
    // 0x524048..0x52408b), from where the text is first put, rounded to
    // the nearest whole line, down on a tie (0x5351cc). The text is first
    // put 18 under the title's box as it was made (0x524006..0x524041):
    // sized to its text with a margin of 2 all round (0x523705, 0x5e9b53),
    // so the title's line and 4 more. The final pass then cuts the title
    // to its line (0x52434a) and puts the text 18 under that (0x5243dd),
    // which is `text_top`.
    let first_top = match title {
        Some(_) => text_top + TITLE_BOX,
        None => text_top,
    };
    let band = icon.map_or([0, 0], |[w, h]| {
        let reach = top_y + h + GAP - first_top;
        let lines = reach / line;
        let over = reach - lines * line;
        let lines = if over > (lines + 1) * line - reach {
            lines + 1
        } else {
            lines
        };
        [w + GAP, lines * line]
    });
    // The dialog's width as the last pass left it: the title is
    // centered on it (0x5243b5). It is 300 before the first (0x524001).
    let last_width = Cell::new(FIRST_WIDTH);
    let arrange_within = |width: i32, least: i32| {
        let text_width = width.clamp(least, WIDEST);
        let text = text_box(body, &text, text_width, band);
        // An entry field goes 9 under the text, as wide as it and 36 high,
        // and the buttons 18 under where they would have been and its
        // height lower (0x52440d).
        let entry_room = if message.entry.is_some() {
            ENTRY_HEIGHT + GAP
        } else {
            0
        };
        let buttons_top = text_top
            .saturating_add(text.height)
            .saturating_add(GAP + entry_room);
        let bottom = if count > 0 {
            buttons_top.saturating_add(BUTTON_SIZE[1] + PAD)
        } else {
            buttons_top
        };
        let size = [text_width + 2 * top, bottom.saturating_add(inset_y)];
        last_width.set(size[0]);
        Arranged {
            text_width,
            text,
            buttons: buttons_top,
            size,
        }
    };
    let arrange = |width: i32| arrange_within(width, least);

    // The width search (0x523fe3). The text starts with no width.
    let first = arrange(0);
    let start = first.text_width;
    let (mut wide, mut narrow) = (start, start);
    let (mut wide_ratio, mut narrow_ratio) = (first.ratio() as f32, first.ratio() as f32);
    if (first.ratio() - aspect).abs() > CLOSE {
        loop {
            let a = arrange(wide);
            wide_ratio = a.ratio() as f32;
            if a.ratio() >= aspect || a.text_width >= WIDEST {
                break;
            }
            wide = a.text_width.saturating_mul(2).min(WIDEST);
        }
        for tries in 1.. {
            let a = arrange(narrow);
            narrow_ratio = a.ratio() as f32;
            if a.ratio() <= aspect {
                break;
            }
            narrow = a.text_width / 2;
            if tries + 1 >= TRIES {
                break;
            }
        }
        for tries in 1.. {
            if (wide - narrow).abs() <= STEP {
                break;
            }
            let a = arrange((wide + narrow) / 2);
            if a.ratio() >= aspect {
                (wide, wide_ratio) = (a.text_width, a.ratio() as f32);
            } else {
                (narrow, narrow_ratio) = (a.text_width, a.ratio() as f32);
            }
            if tries + 1 >= TRIES {
                break;
            }
        }
    }
    let off = |ratio: f32| (f64::from(ratio) - aspect).abs();
    let mut before = last_width.get();
    let mut a = arrange(if off(wide_ratio) <= off(narrow_ratio) {
        wide
    } else {
        narrow
    });

    // A dialog bigger than the window is narrowed to it, no narrower
    // than its buttons side by side, loses lines from its end, and is
    // then kept to the window's bottom, so that its buttons are on
    // screen in any window 100 a button wide and 54 high. None of it is
    // the original's, which lets the dialog overhang the window (its
    // size ignores the window, 0x5240f1, 0x524582; its centering is not
    // clamped, 0x5dc247, 0x5ddb0c). A dialog that fits is placed as the
    // original places it.
    let room = size[0] - 2 * top;
    let oversized = a.size[0] > size[0] || a.size[1] > size[1];
    if oversized {
        a = arrange_within(a.text_width.min(room), buttons * BUTTON_SIZE[0]);
        before = a.size[0];
    }
    let mut height = a.size[1];
    while height > size[1] && a.text.below.len() + a.text.beside.len() > 1 {
        if a.text.below.pop().is_none() {
            break;
        }
        height -= line;
        a.buttons -= line;
    }
    let width = a.size[0];
    // An anchored dialog is put by its anchor (mode 1, 0x436d36;
    // [`anchored_origin`]); any other is centered (0x5dc247, `/` as the
    // original's division). Mode 2 (0x523b5f..0x523d3b) has no caller here.
    // One taller than the window keeps to its bottom, where a modal
    // dialog's buttons are, or, non-modal, to its top, where its dismiss
    // box is. Nothing clamps an anchored dialog that fits (0x523ee2); one
    // the guard above cut down is placed as the port placed it before it
    // had the anchor, at the window's top right.
    let (x, y) = if presentation.anchored && !oversized {
        let anchor =
            anchor.unwrap_or_else(|| crate::tutorial_icon::home(Rect::new(0, 0, size[0], size[1])));
        // Kept within [`WIDEST`] of the window so that no part's place
        // below can overflow, whatever anchor the host passes.
        anchored_origin(size, [width, height], anchor)
            .map(|n| n.clamp(-WIDEST, WIDEST))
            .into()
    } else {
        // Centered, or an anchored dialog the guard above cut down: flush
        // with the window's right edge, so its dismiss box (top right) and
        // its last button stay on screen as far as the window allows.
        let x = if presentation.anchored {
            size[0] - width
        } else {
            (size[0] - width) / 2
        };
        let y = if presentation.anchored {
            0
        } else {
            (size[1] - height) / 2
        };
        let y = if presentation.modal {
            y.min(size[1] - height)
        } else {
            y.max(0)
        };
        (x, y)
    };
    let rect = Rect::new(x, y, width, height);
    let title_x = match (title, icon) {
        (Some(title), Some(_)) => {
            top - PAD + icon_width + GAP + (a.text_width - band[0] - title) / 2
        }
        (title, _) => (before - title.unwrap_or(0)) / 2,
    };
    // Each region is its own wrapped draw (0x53507b beside the icon,
    // 0x535176 under it or for the line left over), which ends at a line
    // that starts with a zero byte (0x60b510); the dialog keeps the size
    // it measured. The line left over goes the band's lines down
    // (0x5350b8: the band's height over the line's, times the line's),
    // which is above the text's top for a band that rounds below zero.
    let drawn = |text: &String| !text.starts_with('\0');
    let mut beside = a.text.beside;
    let promoted = if a.text.promoted { beside.pop() } else { None };
    let beside_x = rect.x + top + band[0];
    let beside = beside.into_iter().take_while(drawn).enumerate();
    let beside = beside.map(|(n, text)| (text, [beside_x, rect.y + text_top + line * n as i32]));
    let promoted = promoted
        .filter(drawn)
        .map(|text| (text, [beside_x, rect.y + text_top + band[1]]));
    let below = a.text.below.into_iter().take_while(drawn).enumerate();
    let below = below.map(|(n, text)| {
        let y = text_top + band[1] + line * n as i32;
        (text, [rect.x + top, rect.y + y])
    });
    let lines = beside.chain(promoted).chain(below).collect();
    let gap = (a.text_width - buttons * BUTTON_SIZE[0]) / (buttons + 1);
    let buttons = if presentation.modal {
        (0..buttons)
            .map(|n| {
                Rect::new(
                    rect.x + top + gap * (n + 1) + BUTTON_SIZE[0] * n,
                    rect.y + a.buttons,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                )
            })
            .collect()
    } else if message.buttons.is_empty() {
        Vec::new()
    } else {
        vec![dismiss_rect(rect)]
    };
    Some(Layout {
        caller: message.caller,
        rect,
        icon: icon.map(|_| [rect.x + top, rect.y + top_y]),
        entry: message.entry.as_ref().map(|_| {
            Rect::new(
                rect.x + top,
                rect.y + a.buttons - GAP - ENTRY_HEIGHT - GAP + PAD,
                a.text_width,
                ENTRY_HEIGHT,
            )
        }),
        secondary_entry: None,
        title: [rect.x + title_x, rect.y + top_y],
        lines,
        buttons,
        choices: Vec::new(),
    })
}

/// Where a `dialog`-sized dialog goes against `anchor` in a window of
/// `size` (mode 1, `0x523d3e..0x523ee2`): by the anchor's corner for the
/// window's quarter the anchor overlaps most.
///
/// - The quarters split the window at its middle, `(w / 2, h / 2)`
///   truncated, in the order top left, top right, bottom left, bottom
///   right. Each is clipped to the anchor (`0x5de95f`) and the strictly
///   largest overlap wins; a tie keeps the earlier quarter, and no overlap
///   gives the top left.
/// - Top left puts the dialog's top left on the anchor's; top right its
///   top right (`0x523e83`); bottom left its bottom left (`0x523e67`);
///   bottom right its bottom right (`0x523e4b`). Right and bottom are
///   exclusive, as [`Rect`]'s are.
/// - Nothing is clamped to the window.
///
/// At its home in an 800-wide window the event owner's icon is
/// (754, 1)..(799, 46), wholly in the top right quarter (as it is in any
/// window at least 92 by 92), so a `w`-wide
/// dialog goes at (799 − w, 1).
pub fn anchored_origin(size: [i32; 2], dialog: [i32; 2], anchor: Rect) -> [i32; 2] {
    let [w, h] = size.map(i64::from);
    let [cx, cy] = [w / 2, h / 2];
    let quarters = [
        [0, 0, cx, cy],
        [cx, 0, w, cy],
        [0, cy, cx, h],
        [cx, cy, w, h],
    ];
    let [al, at] = [i64::from(anchor.x), i64::from(anchor.y)];
    let [ar, ab] = [al + i64::from(anchor.width), at + i64::from(anchor.height)];
    let overlap = |[l, t, r, b]: [i64; 4]| {
        let across = r.min(ar) - l.max(al);
        let down = b.min(ab) - t.max(at);
        if across > 0 && down > 0 {
            across * down
        } else {
            0
        }
    };
    let mut best = 0;
    let mut most = overlap(quarters[0]);
    for (n, quarter) in quarters.into_iter().enumerate().skip(1) {
        let area = overlap(quarter);
        if area > most {
            (best, most) = (n, area);
        }
    }
    let [dw, dh] = dialog.map(i64::from);
    let [x, y] = match best {
        0 => [al, at],
        1 => [ar - dw, at],
        2 => [al, ab - dh],
        _ => [ar - dw, ab - dh],
    };
    [x, y].map(|n| i32::try_from(n).unwrap_or(if n < 0 { i32::MIN } else { i32::MAX }))
}

/// Where a non-modal dialog at `rect` has its [`DISMISS`] box: 5 in
/// from its top right corner.
pub fn dismiss_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.x + rect.width - DISMISS_SIZE[0] - DISMISS_MARGIN,
        rect.y + DISMISS_MARGIN,
        DISMISS_SIZE[0],
        DISMISS_SIZE[1],
    )
}

/// Lays out the edit-mode Save Card (`cWinEditLotInfo`, `0x50d8c5..0x50de10`,
/// `PopupInfoTiles.bmp` 3008 + `SAVE_CARD` 4994 + Lot Name & multiline Lot
/// Description `cTSWinTextEdit2` fields + centered 3-button confirmation prompt
/// at `0x50dfb2..0x50e056`).
fn layout_save_card(size: [i32; 2], message: &Message, font: &Font) -> Layout {
    let [card_w, card_h] = message.icon.as_ref().map_or([280, 180], |img| {
        [
            i32::try_from(img.width).unwrap_or(280).clamp(120, 1024),
            i32::try_from(img.height).unwrap_or(180).clamp(100, 1024),
        ]
    });
    let line_h = font.line_height.clamp(1, 1024);
    let has_prompt = !message.text.is_empty();
    let prompt_w = if has_prompt {
        font.width(&message.text).clamp(0, 1 << 16)
    } else {
        0
    };
    // `0x50d8d9..0x50d9e5`: expand card rect by 16 px on each side, then add
    // button height + 16 px below (3-button prompt paints above the buttons
    // within this frame at `0x50dfef..0x50e056`).
    let width = (card_w + 32)
        .max(3 * BUTTON_SIZE[0] + 20)
        .max(prompt_w + 32);
    let height = card_h + 32 + BUTTON_SIZE[1] + 16;
    let rect = Rect::new(
        ((size[0] - width) / 2).max(0),
        ((size[1] - height) / 2).max(0),
        width,
        height,
    );
    let card_x = rect.x + (width - card_w) / 2;
    let card_y = rect.y + 16;
    // `0x50da8f..0x50dac3`: Lot Name edit box (`left = card_x + 8`,
    // `right = card_x + card_w`, width `card_w - 8`, `y = 25..45`).
    let field_x = card_x + 8;
    let field_w = (card_w - 8).max(40);
    let name_rect = Rect::new(field_x, rect.y + 25, field_w, 20);
    // `0x50dbb2..0x50dc16`: multiline Lot Description edit box below Lot Name
    // (`top = card_y + 38`, `bottom = card_y + card_h - 30`, height `card_h - 68`).
    let desc_top = card_y + 38;
    let desc_h = (card_h - 68).max(36);
    let desc_rect = Rect::new(field_x, desc_top, field_w, desc_h);
    let count = message.buttons.len().min(3);
    let buttons = match count {
        0 => Vec::new(),
        1 => vec![Rect::new(
            rect.x + (width - BUTTON_SIZE[0]) / 2,
            rect.y + height - 16 - BUTTON_SIZE[1],
            BUTTON_SIZE[0],
            BUTTON_SIZE[1],
        )],
        2 => {
            let y = rect.y + height - 5 - BUTTON_SIZE[1];
            vec![
                Rect::new(rect.x + 5, y, BUTTON_SIZE[0], BUTTON_SIZE[1]),
                Rect::new(
                    rect.x + width - 5 - BUTTON_SIZE[0],
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
            ]
        }
        _ => {
            // `0x50dd5d..0x50de0b`: Yes at left (x=5), No centered, Cancel at right.
            let y = rect.y + height - 5 - BUTTON_SIZE[1];
            vec![
                Rect::new(rect.x + 5, y, BUTTON_SIZE[0], BUTTON_SIZE[1]),
                Rect::new(
                    rect.x + (width - BUTTON_SIZE[0]) / 2,
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
                Rect::new(
                    rect.x + width - 5 - BUTTON_SIZE[0],
                    y,
                    BUTTON_SIZE[0],
                    BUTTON_SIZE[1],
                ),
            ]
        }
    };
    // `0x50dfb2..0x50e056`: centered confirmation prompt 9 px above the buttons.
    let lines = if has_prompt {
        let btn_top = buttons
            .first()
            .map_or(rect.y + height - 16 - BUTTON_SIZE[1], |b| b.y);
        let px = rect.x + (width - prompt_w) / 2;
        let py = btn_top - line_h - 9;
        vec![(message.text.clone(), [px, py])]
    } else {
        Vec::new()
    };
    Layout {
        caller: message.caller,
        rect,
        icon: message.icon.as_ref().map(|_| [card_x, card_y]),
        title: [rect.x + 16, rect.y + 16],
        lines,
        buttons,
        entry: message.entry.as_ref().map(|_| name_rect),
        secondary_entry: message.secondary_entry.as_ref().map(|_| desc_rect),
        choices: Vec::new(),
    }
}

/// Lays out a native `cTSWinGenDlg` confirmation dialog (`0x5e542f..0x5e589b`,
/// `0x5e5d46..0x5e5eac`, `GenDlg.bmp` 22):
/// - upper-left title at `(16, 16)` in `BODY_FONT` (`variablesans_12`),
/// - horizontally centered body starting at `16 + title_h + 8`,
/// - width `>= 200`, `>= (16 + btn_w) * count + 48` (`396` for 3×100 buttons),
/// - height `btn_h + title_h + body_h + 56` (`135` for 1-line title + 1-line body).
fn layout_generic(size: [i32; 2], message: &Message, font: &Font, radio: [i32; 2]) -> Layout {
    let line = font.line_height.clamp(1, 1024);
    let title_w = if message.title.is_empty() {
        0
    } else {
        font.width(&message.title).clamp(0, 1 << 16)
    };
    let title_h = if message.title.is_empty() { 0 } else { line };
    let mut wrap_w = (200 - 32).max(title_w);
    let chars: Vec<char> = message.text.chars().collect();
    let (mut body_lines, _) = split(font, &chars, wrap_w, usize::MAX);
    // `0x5e5586..0x5e55bb`: if body wrapped past 1 line, grow width by 3/2.
    if body_lines.len() > 1 {
        wrap_w = (wrap_w * 3) / 2;
        body_lines = split(font, &chars, wrap_w, usize::MAX).0;
    }
    // `0x5e55dd..0x5e560c`: if still > 1 line, grow width by 4/3.
    if body_lines.len() > 1 {
        wrap_w = (wrap_w * 4) / 3;
        body_lines = split(font, &chars, wrap_w, usize::MAX).0;
    }
    let body_w = body_lines.iter().map(|l| font.width(l)).max().unwrap_or(0);
    let count = message.buttons.len().min(3);
    let count_i = i32::try_from(count).unwrap_or(0);
    let btn_w = message
        .buttons
        .iter()
        .take(count)
        .map(|label| font.width(label) + 24)
        .fold(BUTTON_SIZE[0], i32::max);
    let btn_row_w = if count_i > 0 {
        (16 + btn_w) * count_i + 32 + 16
    } else {
        200
    };
    let mut width = 200.max(btn_row_w).max(title_w + 32).max(body_w + 32);
    if size[0] > 0 && width > size[0] {
        width = size[0].max(count_i * BUTTON_SIZE[0]);
        let inner = (width - 32).max(40);
        body_lines = split(font, &chars, inner, usize::MAX).0;
    }
    let body_h = line * i32::try_from(body_lines.len()).unwrap_or(0);
    // `0x5e579d`: height = btn_h + title_h + body_h + 0x38 (56). A radio
    // dialog adds a row as tall as its box or its label, and 8, for each
    // choice, and 8 more (`0x52747a..0x527505`: 0x40 in place of 0x38).
    let rows = i32::try_from(message.choices.len()).unwrap_or(0);
    let row_h = radio[1].max(line);
    let height = if rows > 0 {
        BUTTON_SIZE[1] + title_h + body_h + 64 + rows * (row_h + 8)
    } else {
        BUTTON_SIZE[1] + title_h + body_h + 56
    };
    let rect = Rect::new(
        (size[0] - width) / 2,
        ((size[1] - height) / 2).min(size[1] - height),
        width,
        height,
    );
    let body_y0 = rect.y + if title_h > 0 { 16 + title_h + 8 } else { 16 };
    let inner_w = (width - 32).max(0);
    let lines = body_lines
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let lw = font.width(&text);
            let lx = rect.x + 16 + (inner_w - lw) / 2;
            let ly = body_y0 + line * i32::try_from(i).unwrap_or(0);
            (text, [lx, ly])
        })
        .collect();
    let gap = if count_i > 0 {
        ((width - 32 - count_i * btn_w) / (count_i + 1)).max(16)
    } else {
        16
    };
    // `0x5279dc`: the rows sit right above the buttons, 32 up from the
    // bottom, one row height apart (without the 8 the height allows), and
    // each box and its label, 8 apart, are centered together across the
    // dialog by the widest label. The labels do not widen the dialog.
    let label_w = message
        .choices
        .iter()
        .map(|label| font.width(label))
        .max()
        .unwrap_or(0);
    let row_x = rect.x + (width - radio[0] - label_w - 8) / 2;
    let choices = (0..rows)
        .map(|i| {
            let y = rect.y + height - 32 - BUTTON_SIZE[1] - (rows - i) * row_h;
            (
                Rect::new(row_x, y, radio[0], radio[1]),
                [row_x + radio[0] + 8, y],
            )
        })
        .collect();
    let btn_y = rect.y + height - 16 - BUTTON_SIZE[1];
    let buttons = (0..count_i)
        .map(|i| {
            Rect::new(
                rect.x + 16 + gap * (i + 1) + btn_w * i,
                btn_y,
                btn_w,
                BUTTON_SIZE[1],
            )
        })
        .collect();
    Layout {
        caller: message.caller,
        rect,
        icon: None,
        title: [rect.x + 16, rect.y + 16],
        lines,
        buttons,
        entry: None,
        secondary_entry: None,
        choices,
    }
}
