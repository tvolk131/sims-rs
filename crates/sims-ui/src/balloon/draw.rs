//! Laying out a balloon over its owner and drawing it: the tiled
//! background, the text, the pictures and the fade.

use super::*;

/// Picture slot geometry (`0x50fc5d..0x50fc7a`): left slot `(0, 0, 168, 127)`
/// pushes `text_left` to `168`; right slot `(372, 0, 168, 127)` pulls
/// `text_right` to `372`.
const SLOT_WIDTH: i32 = 168;
const SLOT_HEIGHT: i32 = 127;
const RIGHT_SLOT_X: i32 = 372;
/// How far the text is drawn right of its edges, and where the title and
/// the body start (`0x50fea6..`).
const TEXT_INDENT: i32 = 10;
const TITLE_TOP: i32 = 12;

/// A balloon laid out: where it goes, its text broken into lines, and its
/// left/right picture slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balloon {
    pub rect: Rect,
    pub title: String,
    pub lines: Vec<String>,
    /// Left text edge inside `rect` before `TEXT_INDENT` (`5` without a left
    /// picture, `168` with one, `0x50fc83..0x50fc9c`).
    pub text_left: i32,
    pub pictures: [Option<Picture>; 2],
    /// The person a relationship balloon shows, by GUID: the original
    /// ties the balloon to its entry (0x51c09c..0x51c0c0), which stays
    /// pressed while it is open. `None` for other balloons.
    pub relation: Option<u32>,
    /// The picture a [`Picture::Face`] slot shows, filled in by the HUD as
    /// it lays the balloon out: the personality balloon passes the
    /// person's portrait atlas cell 0 (`Faces::portrait`, the 45 by 45 at
    /// `(0, 0)` of the atlas `0x4e92a8` hands back). `None` draws the slot
    /// empty.
    pub face: Option<sims_formats::bitmap::Image>,
}

impl Balloon {
    /// Object GUIDs referenced by this balloon's picture slots, for
    /// pre-loading via [`Thumbnails::read_balloon`].
    pub fn objects(&self) -> impl Iterator<Item = u32> + '_ {
        self.pictures.iter().filter_map(|slot| match slot {
            Some(Picture::Object { guid, .. }) => Some(*guid),
            _ => None,
        })
    }
}

/// Lays `text` out in a balloon over `owner`, the subpanel that asked
/// for it (`0x50fc30`). The body is broken to the text's width (narrowed
/// by any left or right picture slot); the balloon is as tall as the
/// title's line and the body's lines, plus `PADDING`, and at least
/// `MIN_HEIGHT`. Its right edge is the owner's and its bottom the
/// owner's top.
///
/// The owner is taken 50 lower when it is 150 tall: only the live panel,
/// the portraits' owner, is, and that caller passes the rect already
/// moved (the strip), so this does not move it again.
///
/// **Not ported:** the 50 pixels more an East Asian language takes.
pub fn lay_out(art: &Art, text: &Text, owner: Rect) -> Balloon {
    let text_left = if text.pictures[0].is_some() {
        SLOT_WIDTH
    } else {
        TEXT_LEFT
    };
    let text_right = if text.pictures[1].is_some() {
        RIGHT_SLOT_X
    } else {
        TEXT_RIGHT
    };
    let title_line = art.font(TITLE_FONT).map_or(0, |f| f.line_height);
    let (body_line, lines) = art.font(BODY_FONT).map_or((0, Vec::new()), |f| {
        (
            f.line_height,
            f.break_lines(&text.body, text_right - text_left),
        )
    });
    let count = i32::try_from(lines.len()).unwrap_or(i32::MAX);
    let mut inner = title_line.saturating_add(body_line.saturating_mul(count));
    if inner.saturating_add(PADDING) < MIN_HEIGHT {
        inner = MIN_HEIGHT - PADDING;
    }
    let height = inner.saturating_add(PADDING);
    let right = owner.x.saturating_add(owner.width);
    // The original runs at 800 by 600 or more, where the balloon always
    // fits. In a smaller window it goes where the same sum puts it, partly
    // off the screen, and never over the panel whose control closes it.
    Balloon {
        rect: Rect::new(
            right.saturating_sub(WIDTH),
            owner.y.saturating_sub(height),
            WIDTH,
            height,
        ),
        title: text.title.clone(),
        lines,
        text_left,
        pictures: text.pictures,
        relation: None,
        face: None,
    }
}

/// The top left 45 by 45 of `faces` (`0x521707..0x52171d`, the rect
/// `(0, 0, 45, 45)`), cut to what there is. 1.91 cuts it from the
/// portrait atlas, whose cell 0 the HUD already has as
/// `Faces::portrait(art, guid, 0)`, so the HUD's personality balloon no
/// longer calls this.
pub fn crop_face(faces: &sims_formats::bitmap::Image) -> sims_formats::bitmap::Image {
    const FACE: u32 = 45;
    let width = faces.width.min(FACE);
    let height = faces.height.min(FACE);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            rgba.extend_from_slice(&faces.pixel(x, y).unwrap_or([0; 4]));
        }
    }
    sims_formats::bitmap::Image {
        width,
        height,
        rgba,
    }
}

/// Computes the vertical span `(top, height)` of picture slot `slot_index`
/// inside a balloon of `balloon_height` on a screen of `frame_width`
/// (`0x50fef5..0x50ff91`): at widescreen widths `>= 1024`, slot 0 subtracts
/// `50` from the effective layout height while still clamping `bottom` to
/// `balloon_height` (preserving exact 800×600 and 1024×768 parity while
/// preventing a 50 px discontinuity at `1024 → 1025`).
pub fn slot_vertical(slot_index: usize, balloon_height: i32, frame_width: u32) -> (i32, i32) {
    let effective = if slot_index == 0 && frame_width >= 1024 {
        balloon_height.saturating_sub(50)
    } else {
        balloon_height
    };
    let mut top = 0;
    let mut bottom = SLOT_HEIGHT;
    if effective > bottom - top {
        let dy = (effective - (bottom - top)) / 2 - top;
        top += dy;
        bottom += dy;
        if bottom > balloon_height {
            let shift = balloon_height - bottom;
            top += shift;
            bottom += shift;
        }
        let expand = (effective - (bottom - top)) / 2 - 5;
        top -= expand;
        bottom += expand;
    }
    (top, (bottom - top).max(0))
}

/// Draws `balloon` without isometric object pictures.
pub fn draw(frame: &mut Frame, art: &Art, balloon: &Balloon) {
    draw_with_thumbnails(frame, art, None, balloon);
}

/// Draws `balloon`: the background's corners, its edges and middle
/// repeated from their top left to fill the rest (`0x5df45d`), the left
/// and right picture slots (`0x50fef5..0x50fff9`, `0x510547`), and then
/// the title and as many of the body's lines as start above the body's
/// bottom, in the labels' colour, left aligned.
pub fn draw_with_thumbnails(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
) {
    let screen_width = frame.width();
    draw_with_thumbnails_inner(frame, art, thumbnails, balloon, screen_width);
}

/// Draws `balloon` composited at `alpha` (`0` = fully transparent, `255` =
/// opaque), matching `cWinBalloon`'s 250 ms fade-in / fade-out animation
/// (`0x50f882..0x50fbdc`, `0x5e8c93..0x5e8e10`).
///
/// Pair with [`BalloonFadeState::alpha`] when Interface Effects are enabled,
/// or offset `balloon.rect.y` by [`BalloonFadeState::slide_offset_y`] and pass
/// `255` when Interface Effects are disabled.
pub fn draw_with_alpha(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    if alpha == 255 {
        draw_with_thumbnails(frame, art, thumbnails, balloon);
        return;
    }
    let screen_width = frame.width();
    composite(frame, balloon.rect, alpha, |scratch, [x0, y0]| {
        let mut shifted = balloon.clone();
        shifted.rect.x -= x0;
        shifted.rect.y -= y0;
        draw_with_thumbnails_inner(scratch, art, thumbnails, &shifted, screen_width);
    });
}

/// Composites what `draw` draws inside `rect` onto `frame` at `alpha`, as
/// `cTSWinFade` fades a window (`0x5e8c93..0x5e8e10`). `draw` gets a
/// scratch frame holding the part of `frame` under `rect` (clipped to it)
/// and that part's top left, to subtract from what it places; the pixels
/// it changes are blended back at `alpha`, the others left bit-exact.
pub fn composite(
    frame: &mut Frame,
    rect: Rect,
    alpha: u8,
    draw: impl FnOnce(&mut Frame, [i32; 2]),
) {
    if alpha == 0 {
        return;
    }
    let fw = i32::try_from(frame.width()).unwrap_or(i32::MAX);
    let fh = i32::try_from(frame.height()).unwrap_or(i32::MAX);
    let x0 = rect.x.clamp(0, fw);
    let y0 = rect.y.clamp(0, fh);
    let x1 = rect.x.saturating_add(rect.width).clamp(x0, fw);
    let y1 = rect.y.saturating_add(rect.height).clamp(y0, fh);
    let w = (x1 - x0) as u32;
    let h = (y1 - y0) as u32;
    if w == 0 || h == 0 {
        return;
    }
    // Render into a clipped scratch frame seeded with the existing background
    // so untouched pixels outside rounded corners stay bit-exact, then alpha
    // blend changed pixels back onto `frame`.
    let mut scratch = Frame::new(w, h, [0, 0, 0]);
    for sy in 0..h as i32 {
        for sx in 0..w as i32 {
            if let Some(bg) = frame.pixel(x0 + sx, y0 + sy) {
                scratch.blend(sx, sy, bg, 255);
            }
        }
    }
    draw(&mut scratch, [x0, y0]);
    for sy in 0..h as i32 {
        for sx in 0..w as i32 {
            if let (Some(src), Some(bg)) = (scratch.pixel(sx, sy), frame.pixel(x0 + sx, y0 + sy))
                && src != bg
            {
                frame.blend(x0 + sx, y0 + sy, src, alpha);
            }
        }
    }
}

fn draw_with_thumbnails_inner(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    balloon: &Balloon,
    screen_width: u32,
) {
    let r = balloon.rect;
    if let Some(back) = art.image(BACKGROUND) {
        let (right, bottom) = (r.x.saturating_add(r.width), r.y.saturating_add(r.height));
        let columns = [
            (r.x, TILE, 0),
            (r.x + TILE, r.width - 2 * TILE, TILE),
            (right - TILE, TILE, 2 * TILE),
        ];
        let rows = [
            (r.y, TILE, 0),
            (r.y + TILE, r.height - 2 * TILE, TILE),
            (bottom - TILE, TILE, 2 * TILE),
        ];
        for &(y, height, sy) in &rows {
            for &(x, width, sx) in &columns {
                tile(
                    frame,
                    back,
                    Rect::new(sx, sy, TILE, TILE),
                    Rect::new(x, y, width, height),
                );
            }
        }
    }
    for (slot_index, picture) in balloon.pictures.iter().enumerate() {
        let Some(picture) = picture else { continue };
        let (slot_y, slot_h) = slot_vertical(slot_index, r.height, screen_width);
        let slot_x = if slot_index == 0 { 0 } else { RIGHT_SLOT_X };
        let slot = Rect::new(
            r.x.saturating_add(slot_x),
            r.y.saturating_add(slot_y),
            SLOT_WIDTH,
            slot_h,
        );
        if let Picture::Face(_) = picture {
            // Drawn as a bitmap picture is (`0x5105cb..0x51065d`).
            if let Some(face) = &balloon.face {
                let w = i32::try_from(face.width).unwrap_or(0);
                let h = i32::try_from(face.height).unwrap_or(0);
                frame.draw(face, Rect::new(0, 0, w, h), centered(slot, w, h));
            }
            continue;
        }
        draw_picture(frame, art, thumbnails, *picture, slot);
    }
    let left = r.x.saturating_add(balloon.text_left + TEXT_INDENT);
    if let Some(font) = art.font(TITLE_FONT) {
        font.draw(
            frame,
            &balloon.title,
            [left, r.y.saturating_add(TITLE_TOP)],
            LABEL,
        );
    }
    if let (Some(title), Some(font)) = (art.font(TITLE_FONT), art.font(BODY_FONT)) {
        let top = r.y.saturating_add(TITLE_TOP + title.line_height);
        // The body's box ends 12 above the balloon's bottom.
        let bottom = r.y.saturating_add(r.height - PADDING + TITLE_TOP);
        let mut y = top;
        for line in &balloon.lines {
            if y >= bottom {
                break;
            }
            font.draw(frame, line, [left, y], LABEL);
            y = y.saturating_add(font.line_height.max(1));
        }
    }
}

/// Draws one picture slot centered inside `slot` (`0x510547`):
/// - `Picture::Image` and `Picture::Row` follow `0x5105cb..0x51065d` (center
///   using truncation toward zero whenever the slot is larger than the image).
/// - `Picture::Object` draws the object's rendered isometric sprite
///   (`0x4e5306 -> 0x4384c8`) via [`Thumbnails::balloon_picture`], centered
///   and clipped to `slot` (`0x4e5544`).
fn draw_picture(
    frame: &mut Frame,
    art: &Art,
    thumbnails: Option<&Thumbnails>,
    picture: Picture,
    slot: Rect,
) {
    let center = |w: i32, h: i32| centered(slot, w, h);
    match picture {
        // Drawn by the caller, which has the balloon's face.
        Picture::Face(_) => {}
        Picture::Image(id) => {
            let Some(image) = art.image(id) else { return };
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height).unwrap_or(0);
            frame.draw(image, Rect::new(0, 0, w, h), center(w, h));
        }
        Picture::Row { id, rows, row } => {
            let Some(image) = art.image(id) else { return };
            let rows = rows.max(1);
            if row >= rows {
                return;
            }
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height / rows).unwrap_or(0);
            let Some(sy) = h.checked_mul(i32::try_from(row).unwrap_or(i32::MAX)) else {
                return;
            };
            frame.draw(image, Rect::new(0, sy, w, h), center(w, h));
        }
        Picture::Object { guid, zoom } => {
            let Some(image) =
                thumbnails.and_then(|t| t.balloon_picture(guid, zoom, slot.width, slot.height))
            else {
                return;
            };
            let w = i32::try_from(image.width).unwrap_or(0);
            let h = i32::try_from(image.height).unwrap_or(0);
            let dx = (slot.width - w) / 2;
            let dy = (slot.height - h) / 2;
            let src_x = (-dx).max(0);
            let src_y = (-dy).max(0);
            let dst_x = slot.x.saturating_add(dx.max(0));
            let dst_y = slot.y.saturating_add(dy.max(0));
            let draw_w = (w - src_x).min(slot.width - dx.max(0));
            let draw_h = (h - src_y).min(slot.height - dy.max(0));
            if draw_w > 0 && draw_h > 0 {
                frame.draw(
                    image,
                    Rect::new(src_x, src_y, draw_w, draw_h),
                    [dst_x, dst_y],
                );
            }
        }
    }
}

/// Where a `w` by `h` picture goes in `slot` (`0x5105cb..0x51065d`):
/// centred, truncating toward zero, on each axis the slot is larger in.
fn centered(slot: Rect, w: i32, h: i32) -> [i32; 2] {
    let x = if slot.width > w {
        slot.x.saturating_add((slot.width - w) / 2)
    } else {
        slot.x
    };
    let y = if slot.height > h {
        slot.y.saturating_add((slot.height - h) / 2)
    } else {
        slot.y
    };
    [x, y]
}

/// Fills `target` with copies of `source`, the first at its top left.
fn tile(frame: &mut Frame, image: &sims_formats::bitmap::Image, source: Rect, target: Rect) {
    if source.width <= 0 || source.height <= 0 {
        return;
    }
    let mut y = 0;
    while y < target.height {
        let mut x = 0;
        while x < target.width {
            let part = Rect::new(
                source.x,
                source.y,
                source.width.min(target.width - x),
                source.height.min(target.height - y),
            );
            frame.draw(image, part, [target.x + x, target.y + y]);
            x += source.width;
        }
        y += source.height;
    }
}
