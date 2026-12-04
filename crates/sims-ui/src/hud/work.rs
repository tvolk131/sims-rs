//! The job sub-panel's work column, its gadget rects, and the portraits' badges.

use super::*;

/// The job panel's left column (0x52f2ff): four gadgets, the first at
/// (3, 4) in the subpanel and each of the others under the one before
/// (0x52fe37), 95 wide; their fonts (0x6ccce4: the career's, the
/// salary's, the performance's and the friends'); and the strings the
/// panel shows in a western language (Live.iff STR# 136, strings 7 to
/// 10; work.iff STR# 4096, strings 1 to 5, 0x4034fd).
#[cfg(test)]
pub(super) const WORK_LEFT: [i32; 2] = [
    JobLayout::WESTERN.gadgets[0][0],
    JobLayout::WESTERN.gadgets[0][1],
];
#[cfg(test)]
pub(super) const WORK_WIDTH: i32 = JobLayout::WESTERN.gadgets[0][2];
pub(super) const WORK_FONTS: [u8; 4] = [7, 8, 7, 7];
const UNEMPLOYED: &str = "Unemployed";
const NOT_AVAILABLE: &str = "n/a";
const PERFORMANCE_NAMES: [&str; 5] = ["Dismal", "Poor", "Average", "Good", "Excellent"];
/// The career icons' grid: four states across and 22 careers down
/// (0x52fc27); the other icons have the four states alone (0x52fc64).
const WORK_ICON_STATES: u32 = 4;
pub(super) const CAREER_ROWS: u32 = 22;
/// The bottom of the career title's box, from the gadget's top: the
/// gadget's first height (0x6f4210).
#[cfg(test)]
pub(super) const TITLE_BOTTOM: i32 = JobLayout::WESTERN.gadgets[0][3];

/// The performance's name (0x4034fd): below -60, -30, 30 and 60, then
/// the best.
pub(super) fn performance_name(performance: i16) -> &'static str {
    let n = [-60, -30, 30, 60]
        .iter()
        .position(|&bound| performance < bound)
        .unwrap_or(4);
    PERFORMANCE_NAMES[n]
}

/// The career badge's scale (`[0x66743c]` = 0.75f, passed to `0x4ba778`
/// at `0x51ebfc..0x51ec07`: 28×22 cells shrink to 21×17).
const BADGE_SCALE: f64 = 0.75;
/// The state column of the career icons the badge shows (`0x51ebd6..
/// 0x51ebe1`: the cell moved two widths across).
const BADGE_STATE: u32 = 2;
/// The gaps between a badge and the portrait's bottom-right corner: the
/// career badge's (`0x51ed7a`, `0x51ed82`) and the replacement picture's
/// (`0x51ee5d`, `0x51ee5e`).
const CAREER_BADGE_INSET: i32 = 4;
const REPLACEMENT_INSET: i32 = 1;
/// The width of the frame drawn for the follow marker when the art has
/// none (ours, not the original's).
const FOLLOW_FALLBACK_EDGE: i32 = 2;

/// The badge drawn over the bottom-right of a portrait in `rect` as the
/// original sets it on the portrait each time the panel draws (0x51eafd →
/// 0x5938a4): a career icon from the job panel's sheet (state column 2,
/// [`PortraitBadge::Career`]'s row) shrunk to three quarters, or the whole
/// replacement picture.
pub(super) fn draw_portrait_badge(frame: &mut Frame, art: &Art, badge: PortraitBadge, rect: Rect) {
    let corner = |image: &Image, inset: i32| {
        let size = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        [
            rect.x + rect.width - size(image.width) - inset,
            rect.y + rect.height - size(image.height) - inset,
        ]
    };
    match badge {
        PortraitBadge::None => {}
        PortraitBadge::Career(row) => {
            let Some(sheet) = art.image(id::CAREERS) else {
                return;
            };
            let (w, h) = (sheet.width / WORK_ICON_STATES, sheet.height / CAREER_ROWS);
            let Ok(row) = u32::try_from(row) else { return };
            let icon = sheet
                .crop(BADGE_STATE * w, row * h, w, h)
                .and_then(|cell| crate::resample::scale(&cell, BADGE_SCALE));
            if let Some(icon) = icon {
                frame.draw_all(&icon, corner(&icon, CAREER_BADGE_INSET));
            }
        }
        PortraitBadge::Transformed => {
            if let Some(image) = art.image(id::REPLACEMENT_PORTRAIT) {
                frame.draw_all(image, corner(image, REPLACEMENT_INSET));
            }
        }
        // 0x51eeec..0x51ef0a: at the portrait's origin, whole. Without the
        // art (the open pack), a frame round the portrait in the label
        // colour, so the follow still shows.
        PortraitBadge::Followed => match art.image(id::FOLLOW_MARKER) {
            Some(image) => frame.draw_all(image, [rect.x, rect.y]),
            None => {
                let Rect {
                    x,
                    y,
                    width,
                    height,
                } = rect;
                let edge = FOLLOW_FALLBACK_EDGE;
                frame.fill(Rect::new(x, y, width, edge), LABEL);
                frame.fill(Rect::new(x, y + height - edge, width, edge), LABEL);
                frame.fill(Rect::new(x, y, edge, height), LABEL);
                frame.fill(Rect::new(x + width - edge, y, edge, height), LABEL);
            }
        },
    }
}

/// Cell `cell` of the icons `id`, `rows` careers down: four states
/// across, and the gadgets show the first (0x5e4b0f).
pub(super) fn work_icon(art: &Art, id: i32, rows: u32, row: u32) -> Option<(&Image, Rect)> {
    let image = art.image(id)?;
    let (w, h) = (image.width / WORK_ICON_STATES, image.height / rows.max(1));
    let (w, h) = (i32::try_from(w).ok()?, i32::try_from(h).ok()?);
    Some((
        image,
        Rect::new(0, h.checked_mul(i32::try_from(row).ok()?)?, w, h),
    ))
}

/// Whether the job panel shows the family friends the next level needs:
/// only while the family has fewer (`0x531050`, `0x410260`).
pub(super) fn job_friends_shown(work: &Work, family_friends: i32) -> bool {
    work.friends > family_friends
}

/// Where `gadget` is in the job subpanel `panel` (tables `0x6f4270` and
/// `0x6f4210`, `0x52fcd8..0x52fe37`): 95 wide at the column's left,
/// stacked from its top. The career's is a row of the career icons tall
/// plus two of its font's lines; the others are one line of their font
/// (`WORK_FONTS`). `None` without the fonts. This is the western layout
/// ([`JobLayout::WESTERN`]); [`job_gadget_rect_in`] takes another.
pub fn job_gadget_rect(art: &Art, panel: Rect, gadget: JobGadget) -> Option<Rect> {
    job_gadget_rect_in(art, panel, gadget, &JobLayout::WESTERN)
}

/// Where `gadget` is in the job subpanel `panel` laid out with `layout`
/// ([`JobLayout::for_language`]): as [`job_gadget_rect`], from the first
/// gadget's origin and as wide as it (`0x52f4c5`: `0x6f4230` in
/// language 0x13, `0x6f4250` in the other tall languages).
pub fn job_gadget_rect_in(
    art: &Art,
    panel: Rect,
    gadget: JobGadget,
    layout: &JobLayout,
) -> Option<Rect> {
    let [career, salary, rating, friends] = WORK_FONTS.map(|size| art.font(size));
    let cell = work_icon(art, id::CAREERS, CAREER_ROWS, 0).map_or(22, |(_, source)| source.height);
    let heights = [
        cell.saturating_add(career?.line_height.saturating_mul(2)),
        salary?.line_height,
        rating?.line_height,
        friends?.line_height,
    ];
    let n = usize::from(gadget.index());
    let top: i32 = heights[..n].iter().fold(0, |sum, &h| sum.saturating_add(h));
    let [left, first, width, _] = layout.gadgets[0];
    Some(Rect::new(
        panel.x.saturating_add(left),
        panel.y.saturating_add(first).saturating_add(top),
        width,
        heights[n],
    ))
}

/// The job panel's left column as the original draws it (0x530501), top
/// to bottom:
/// - the career: its icon (the row of [`Work::icon`]; none for a row the
///   icons lack) and under it the level's title, wrapped to the
///   gadget's width, or "Unemployed" (0x5303b3, 0x530674);
/// - the salary in money, or "n/a", after its icon, centered down the
///   line (0x5305f7, 0x52fdbb);
/// - the performance's name, or "n/a", after its icon (0x530563);
/// - "Need" and the family friends the next level needs, where the
///   family has fewer, with the icon after it, 2 down (0x531050).
///
/// Text is in the labels' color, but the performance's is
/// [`PERFORMANCE_LIT`] on the lit half of its blink (`lit`, while
/// [`performance_blinks`]; `0x52c659` swaps the gadget's text color, not
/// its icon). **Not drawn:** the tooltips. The title's box is 95 wide,
/// from the icon cell's height down to 45 under the gadget's top
/// (0x52fe74; 23 high for a cell of 22). A title that wraps past it
/// shows every line whose top is above the box's bottom, drawn whole:
/// the wrapped draw stops at the first line that starts at or below it
/// (0x60b510) and gives the line no clip of its own (0x60b5ab,
/// 0x60b2c1).
///
/// The column starts at the first gadget's origin in `layout`, as wide
/// as it, and the title's box ends at its height ([`JobLayout`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_work(
    frame: &mut Frame,
    art: &Art,
    panel: Rect,
    work: &Work,
    performance: i16,
    family_friends: i32,
    lit: bool,
    layout: &JobLayout,
) {
    let [left, first, width, title_bottom] = layout.gadgets[0];
    let lit = lit && work.level.is_some() && performance < 0;
    let [Some(career), Some(salary), Some(rating), Some(friends)] =
        WORK_FONTS.map(|size| art.font(size))
    else {
        return;
    };
    let x = panel.x.saturating_add(left);
    let mut y = panel.y.saturating_add(first);

    let row = u32::try_from(work.icon).ok().filter(|&r| r < CAREER_ROWS);
    let icon = work_icon(art, id::CAREERS, CAREER_ROWS, row.unwrap_or(0));
    let cell = icon.map_or(22, |(_, source)| source.height);
    if let (Some((image, source)), Some(_)) = (icon, row) {
        frame.draw(image, source, [x, y]);
    }
    let title = work.level.as_ref().map_or(UNEMPLOYED, |l| l.title.as_str());
    // A line shows when its top is above the box's bottom, as the
    // original's wrapped text does (0x60b510), however far it reaches.
    let mut top = cell;
    for line in career.break_lines(title, width) {
        if top >= title_bottom {
            break;
        }
        career.draw(frame, &line, [x, y.saturating_add(top)], LABEL);
        top = top.saturating_add(career.line_height.max(1));
    }
    y = y.saturating_add(cell.saturating_add(career.line_height.saturating_mul(2)));

    for (font, id, text) in [
        (
            salary,
            id::SALARY,
            work.level
                .as_ref()
                .map_or_else(|| NOT_AVAILABLE.to_owned(), |l| money(l.salary)),
        ),
        (
            rating,
            id::PERFORMANCE,
            if work.level.is_some() {
                performance_name(performance)
            } else {
                NOT_AVAILABLE
            }
            .to_owned(),
        ),
    ] {
        let mut text_x = x;
        if let Some((image, source)) = work_icon(art, id, 1, 0) {
            // The salary's icon is centered down its line; the
            // performance's is at the top (0x52fdfd).
            let down = if id == id::SALARY {
                (font.line_height - source.height) / 2
            } else {
                0
            };
            frame.draw(image, source, [x, y.saturating_add(down)]);
            text_x = x.saturating_add(source.width + 3);
        }
        let rgb = if lit && id == id::PERFORMANCE {
            PERFORMANCE_LIT
        } else {
            LABEL
        };
        font.draw(frame, &text, [text_x, y], rgb);
        y = y.saturating_add(font.line_height);
    }

    if job_friends_shown(work, family_friends) {
        let text = format!("Need {}", work.friends);
        friends.draw(frame, &text, [x, y], LABEL);
        if let Some((image, source)) = work_icon(art, id::FRIENDS_NEEDED, 1, 0) {
            let at = x.saturating_add(friends.width(&text)).saturating_add(3);
            frame.draw(image, source, [at, y.saturating_add(2)]);
        }
    }
}
