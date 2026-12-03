//! The relationships sub-panel: its pages, its entries and their colors.

use super::*;
use crate::dialog::{BUTTON_HOVER, BUTTON_SELECTED};

/// The relationship panel's list buttons, top to bottom, and whom each
/// lists (0x51d9aa); the Superstar one is disabled without that pack
/// (0x51a7ea, [`Snapshot::superstar`]).
const RELATION_BUTTONS: [(i32, Relations); 4] = [
    (id::FAMILY, Relations::Family),
    (id::FRIENDS, Relations::Friends),
    (id::STARS, Relations::Stars),
    (id::EVERYONE, Relations::Everyone),
];
/// The height of the font the panel lays out by (font 6, 0x6f2adc).
/// The install has no 6-point font: the font table (0x4ff546..0x4ff62b)
/// loads sizes 0 to 23, drops those missing, and fills each empty slot
/// below the smallest font with it, so slot 6 is the 7-point font, 13
/// high.
const RELATIONS_FONT_HEIGHT: i32 = 13;
/// The panel's title, in that font (a label in slot 6's font), measured
/// on the original's screen.
const RELATIONS_TITLE: [i32; 2] = [7, 2];
/// The list's entries (0x5281cb, 0x51db6e): 45 by 90, in rows from (6
/// right of the arrow and the first button, 18), to 2 short of the
/// panel's right edge.
const RELATION_SIZE: [i32; 2] = [45, 90];
const RELATIONS_TOP: i32 = 18;

/// Visible Relationships cards on the current page for `snapshot`, `controls`,
/// and viewport `size` (`0x519247..0x51926a`, `0x51da2e`): returns
/// `(per_page, clamped_page, visible_cards)`.
pub fn visible_relations<'a>(
    snapshot: &'a Snapshot,
    controls: &Controls,
    size: [i32; 2],
) -> (usize, usize, Vec<&'a Relation>) {
    let extra = size[0].saturating_sub(800).max(0);
    let panel_width = SUBPANEL_WIDTH + extra;
    visible_relations_in_width(snapshot, controls, panel_width)
}

fn visible_relations_in_width<'a>(
    snapshot: &'a Snapshot,
    controls: &Controls,
    panel_width: i32,
) -> (usize, usize, Vec<&'a Relation>) {
    let [arrow_w, _] = [9, 49];
    let button_w = 20;
    let [w, _] = RELATION_SIZE;
    let left = arrow_w + button_w + 6;
    let right = panel_width - arrow_w - 2;
    let per_page = ((right - left) / w).max(1) as usize;
    let shown: Vec<&Relation> = snapshot
        .relations
        .iter()
        .filter(|r| match controls.relations {
            Relations::Family => r.family,
            Relations::Friends => r.friends,
            Relations::Stars => r.star,
            Relations::Everyone => true,
        })
        .collect();
    let pages = shown.len().div_ceil(per_page).max(1);
    let page = (controls.relations_page as usize).min(pages - 1);
    let visible = shown
        .into_iter()
        .skip(page * per_page)
        .take(per_page)
        .collect();
    (per_page, page, visible)
}

/// Lays out the relationship panel in the subpanel `panel` (0x51d75b,
/// in a western language): the four list buttons down its left, the
/// page arrows when there is a page that way, and a page of entries.
pub(super) fn relationships(
    items: &mut Vec<Item>,
    panel: Rect,
    snapshot: &Snapshot,
    controls: &Controls,
) {
    let fh = RELATIONS_FONT_HEIGHT;
    items.push(Item {
        rect: panel
            .offset(RELATIONS_TITLE[0], RELATIONS_TITLE[1])
            .with_size(100, fh),
        kind: Kind::Text {
            text: "Relationships".into(),
            size: RELATION_FONT,
            rgb: LABEL,
            align: Align::Left,
        },
        command: None,
    });
    // 0x51dd1d: the first button 3 in, the others 2, each a pixel below
    // the one before.
    let mut y = fh + 1;
    let mut button_w = 0;
    for (n, (id, list)) in RELATION_BUTTONS.iter().enumerate() {
        let rect = panel
            .offset(if n == 0 { 3 } else { 2 }, y)
            .with_size(20, 20);
        if n == 0 {
            button_w = rect.width;
        }
        y += rect.height + 1;
        items.push(Item {
            rect,
            kind: Kind::Button {
                id: *id,
                cells: 4,
                selected: controls.relations == *list,
            },
            command: (*list != Relations::Stars || snapshot.superstar)
                .then_some(Command::ShowRelations(*list)),
        });
    }
    let shown_count = snapshot
        .relations
        .iter()
        .filter(|r| match controls.relations {
            Relations::Family => r.family,
            Relations::Friends => r.friends,
            Relations::Stars => r.star,
            Relations::Everyone => true,
        })
        .count();
    // 0x519247..0x51926a: 5 people per page at 800px (`panel.width = 280`),
    // 10 at 1024px (`panel.width = 504`), scaling cleanly with wider panels
    // while keeping a gutter for the right page arrow (`arrow_w + 2`).
    let [arrow_w, arrow_h] = [9, 49];
    let [w, h] = RELATION_SIZE;
    let left = arrow_w + button_w + 6;
    let (per_page, page, visible) = visible_relations_in_width(snapshot, controls, panel.width);
    // 0x51ddec: the arrows centred on the panel below the font's line.
    let arrow_y = (panel.height - arrow_h - fh) / 2 + fh;
    if page > 0 {
        items.push(Item {
            rect: panel
                .offset(button_w + 4, arrow_y)
                .with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_BACK,
                cells: 4,
                selected: false,
            },
            command: Some(Command::RelationsPage((page - 1) as u32)),
        });
    }
    if (page + 1) * per_page < shown_count {
        items.push(Item {
            rect: panel
                .offset(panel.width - arrow_w - 2, arrow_y)
                .with_size(arrow_w, arrow_h),
            kind: Kind::Button {
                id: id::PAGE_ON,
                cells: 4,
                selected: false,
            },
            command: Some(Command::RelationsPage((page + 1) as u32)),
        });
    }
    // 0x4ebdfa: single row of `per_page` entries from `left` across the panel.
    for (idx, relation) in visible.into_iter().enumerate() {
        let x = left.saturating_add(w.saturating_mul(i32::try_from(idx).unwrap_or(0)));
        let rect = panel.offset(x, RELATIONS_TOP).with_size(w, h);
        let card_help = Help::Relation(u16::try_from(idx).unwrap_or(u16::MAX));
        // 0x5285c7: a card draws its bright bars when hovered (`+0x169`) or
        // toggled open (`+0xe0`).
        let lit = controls.help == Some(card_help)
            || controls
                .pointer
                .is_some_and(|[px, py]| rect.contains(px, py));
        items.push(Item {
            rect,
            kind: Kind::Relation {
                relation: relation.clone(),
                lit,
            },
            command: Some(Command::Help(card_help)),
        });
    }
}

/// The 16-bit colors the relationship entries are drawn in, made from
/// the original's 8-bit values as its display does (0x4ff3c8): the
/// numbers' background, the bars' base, the colors they lean to, green
/// for the part filled and red for the rest, and the brighter pair of a
/// lit entry (0x5285c7).
pub(super) const NUMBER_BACK: u16 = to565([0, 0, 0x4a]);
pub(super) const BAR_BASE: u16 = to565([0x40, 0x5d, 0x5f]);
pub(super) const BAR_GREEN: u16 = to565([0, 0xca, 0x39]);
const BAR_RED: u16 = to565([0xd1, 0, 0]);
const LIT_GREEN: u16 = to565([0, 0xff, 0]);
const LIT_RED: u16 = to565([0xff, 0, 0]);
/// The friends smiley's width in the install (4105), where the heart's
/// place is measured from when the art has no smiley.
const FRIENDS_ICON_WIDTH: i32 = 9;
/// The entries' font (0x5281cb).
pub(super) const RELATION_FONT: u8 = 7;

const fn to565([r, g, b]: [u8; 3]) -> u16 {
    ((r as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (b as u16 >> 3)
}

/// One channel of the original's blend table (built by 0x49a2fb): 5-bit
/// `base` moved toward 5-bit `to` by `alpha` of 31, as the mean of the
/// 512 8-bit colors each value stands for, each rounded.
fn blend_channel(alpha: u16, to: u16, base: u16) -> u16 {
    let step = f64::from(f32::from_bits(0x3b80_8081));
    let mut sum = 0i64;
    for u in 0..8 {
        let a = f64::from(base * 8 + u);
        for v in 0..8 {
            let d = f64::from(to * 8 + v) - a;
            for w in 0..8 {
                let t = f64::from(alpha * 8 + w);
                sum += (t * step * d + a + 0.5) as i64;
            }
        }
    }
    ((sum as f64 * (1.0 / 512.0) + 0.5) as i64 >> 3) as u16
}

/// `base` moved toward `to` by `alpha` of 31, a channel at a time, in
/// the 16-bit display (0x49a60b); green keeps its top five bits.
pub(super) fn blend565(base: u16, to: u16, alpha: u16) -> u16 {
    let alpha = alpha & 31;
    let r = blend_channel(alpha, (to >> 11) & 31, (base >> 11) & 31);
    let g = blend_channel(alpha, (to >> 6) & 31, (base >> 6) & 31);
    let b = blend_channel(alpha, to & 31, base & 31);
    (r << 11) | (g << 6) | b
}

/// The bars' two colors for a lifetime relationship (0x528565): the
/// filled part leans to green by the relationship, the rest to red by
/// what it lacks.
pub(super) fn relation_colors(lifetime: i32, lit: bool) -> ([u8; 3], [u8; 3]) {
    let t = (f64::from(lifetime.saturating_add(100)) * f64::from(f32::from_bits(0x3fa3_3333)) + 0.5)
        as i32;
    let (green, red) = if lit {
        (LIT_GREEN, LIT_RED)
    } else {
        (BAR_GREEN, BAR_RED)
    };
    let shade = |v: i32| (v >> 3) as u16;
    (
        rgb565(blend565(BAR_BASE, green, shade(t))),
        rgb565(blend565(BAR_BASE, red, shade(255 - t))),
    )
}

/// Draws a relationship entry (0x52838f) in `r`. The face is the one of
/// five for the lifetime relationship, centred at the top; the daily
/// relationship's number goes in a box across the entry two pixels over
/// the face's bottom; under it the daily bar, 2 high, then 2 below that
/// the lifetime bar, 4 high, each 40 wide and centred, a fifth of a
/// pixel a point from -100; then the lifetime's number, and the icons
/// a pixel below its box less the 3 the original takes off: the smiley
/// for friends, then the red heart, or else the pink one, 3 pixels on.
///
/// The numbers take the entry's colour from the 4-state text table
/// (0x5284a2..0x5284ca, 0x528911..0x528939; the entry is made with 4
/// states, 0x5281ef..0x5281f5, and stays pressed while its balloon is
/// open, 0x528230): cyan while `open` (pressed, +0xe0), white while
/// only `lit` (hovered, +0x169), else the labels' colour. The bars are
/// bright when the entry is enabled and hovered or pressed
/// (0x52859e..0x5285b8, 0x52866a..0x528680); 0x528598 only picks the
/// blend. The icons go a pixel below the lifetime number's box
/// (0x5289d2..0x5289df, +1 at 0x528a24, less the 3 at 0x528a2c).
///
/// **Kept:** where the lifetime number's box starts. Its x (the bar's
/// left, 0x52895a), width (40, 0x528960), height (the font's line,
/// 0x52896d..0x528978) and fill (`[0x6f2aa8]`) are read; its top sits in
/// bytes the copy protection overwrites with int3 (0x528951..0x528959),
/// and under the lifetime bar is taken.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_relation(
    frame: &mut Frame,
    art: &Art,
    faces: &Faces,
    r: Rect,
    relation: &Relation,
    lit: bool,
    open: bool,
) {
    let mut bottom = r.y;
    if let Some(moods) = faces.moods(relation.guid) {
        let w = i32::try_from(moods.width / 5).unwrap_or(0);
        let h = i32::try_from(moods.height).unwrap_or(0);
        if w > 0 {
            // The original divides by the strip's cell width, not by a
            // fifth of the 200 points (0x5283fa..0x528424): with the
            // install's 40-pixel cells, the same.
            let face = ((relation.lifetime + 100) / w).min(4);
            let source = Rect::new(face * w, 0, w, h);
            frame.draw(moods, source, [r.x.saturating_add((r.width - w) / 2), r.y]);
        }
        bottom = r.y.saturating_add(h);
    }
    let font = art.font(RELATION_FONT);
    let color = if open {
        BUTTON_SELECTED
    } else if lit {
        BUTTON_HOVER
    } else {
        LABEL
    };
    let number = |frame: &mut Frame, value: i32, box_: Rect| {
        let Some(font) = font else { return };
        frame.fill(box_, rgb565(NUMBER_BACK));
        let text = value.to_string();
        // The font's centred draw (0x60b574..0x60b58d): half the box,
        // less half the text, each halved toward zero.
        let x = box_
            .x
            .saturating_add(box_.width / 2 - font.box_width(&text) / 2);
        font.draw(frame, &text, [x, box_.y], color);
    };
    let fh = font.map_or(0, |f| f.line_height);
    if font.is_some() {
        let top = bottom.saturating_sub(2);
        number(frame, relation.daily, Rect::new(r.x, top, r.width, fh));
        bottom = top.saturating_add(fh);
    }
    let (green, red) = relation_colors(relation.lifetime, lit);
    let x0 = r.x.saturating_add((r.width - 40) / 2);
    let x1 = r.x.saturating_add((r.width + 40) / 2);
    let bar = |frame: &mut Frame, value: i32, top: i32, height: i32| {
        let end = x0.saturating_add(
            (f64::from(value + 100) * f64::from(f32::from_bits(0x3e4c_cccd))) as i32,
        );
        frame.fill(Rect::new(x0, top, end.saturating_sub(x0), height), green);
        frame.fill(Rect::new(end, top, x1.saturating_sub(end), height), red);
        // A dark line ends the filled part where two pixels or more are
        // left (0x5287e9). Unlike the needs' meters (0x51376e) the
        // original does not ask for a filled part: with none it draws the
        // line a pixel left of the bar.
        if x1.saturating_sub(end) > 1 {
            frame.fill(Rect::new(end.saturating_sub(1), top, 1, height), [0, 0, 0]);
        }
    };
    bar(frame, relation.daily, bottom, 2);
    bar(frame, relation.lifetime, bottom.saturating_add(4), 4);
    let top = bottom.saturating_add(8);
    if font.is_some() {
        number(frame, relation.lifetime, Rect::new(x0, top, 40, fh));
    }
    let y = top.saturating_add(fh - 2);
    let friends = art.image(id::FRIENDS_ICON);
    if relation.friends
        && let Some(icon) = friends
    {
        frame.draw_all(icon, [x0, y]);
    }
    let heart = if relation.red_heart {
        art.image(id::RED_HEART)
    } else if relation.pink_heart {
        art.image(id::PINK_HEART)
    } else {
        None
    };
    // The heart goes 3 past the smiley's width whether the smiley shows
    // or not; art without a smiley takes the install's 9.
    if let Some(heart) = heart {
        let w = friends.map_or(FRIENDS_ICON_WIDTH, |f| {
            i32::try_from(f.width).unwrap_or(FRIENDS_ICON_WIDTH)
        });
        frame.draw_all(heart, [x0.saturating_add(w.saturating_add(3)), y]);
    }
}
