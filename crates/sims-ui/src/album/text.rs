//! Wrapping text, moving the cursor and drawing text.

use super::*;

pub(super) fn wrap_text_ranges(
    text: &str,
    font: Option<&Font>,
    max_width: i32,
) -> Vec<WrappedLine> {
    let mut out = Vec::new();
    let max_width = max_width.max(16);
    let mut para_start = 0usize;

    for raw_para in text.split('\n') {
        let para_end = para_start + raw_para.len();
        if raw_para.is_empty() {
            out.push(WrappedLine {
                start: para_start,
                end: para_start,
            });
        } else {
            let mut line_start = para_start;
            let mut last_space: Option<usize> = None;
            let mut cursor = para_start;
            while cursor < para_end {
                let ch = text[cursor..para_end].chars().next().unwrap();
                let next = cursor + ch.len_utf8();
                if ch == ' ' {
                    last_space = Some(cursor);
                }
                let width = measure_text(font, &text[line_start..next]);
                if width > max_width && cursor > line_start {
                    if let Some(space_idx) = last_space
                        && space_idx > line_start
                    {
                        out.push(WrappedLine {
                            start: line_start,
                            end: space_idx,
                        });
                        line_start = space_idx + 1;
                        last_space = None;
                        cursor = line_start;
                        continue;
                    }
                    out.push(WrappedLine {
                        start: line_start,
                        end: cursor,
                    });
                    line_start = cursor;
                    last_space = None;
                } else {
                    cursor = next;
                }
            }
            out.push(WrappedLine {
                start: line_start,
                end: para_end,
            });
        }
        para_start = para_end + 1;
    }

    if out.is_empty() {
        out.push(WrappedLine { start: 0, end: 0 });
    }
    out
}

pub(super) fn locate_cursor(lines: &[WrappedLine], byte_cursor: usize) -> (usize, usize) {
    for (idx, line) in lines.iter().enumerate() {
        if byte_cursor >= line.start && byte_cursor <= line.end {
            return (idx, byte_cursor - line.start);
        }
    }
    let last = lines.len().saturating_sub(1);
    let col = lines.get(last).map_or(0, |l| l.end.saturating_sub(l.start));
    (last, col)
}

pub(super) fn advance_chars(text: &str, start: usize, end: usize, byte_offset: usize) -> usize {
    let target = (start + byte_offset).min(end);
    let mut pos = start;
    while pos < target {
        let next = next_char_boundary(text, pos);
        if next > target {
            break;
        }
        pos = next;
    }
    pos
}

pub(super) fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(super) fn next_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    if i >= s.len() {
        return s.len();
    }
    i += 1;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

pub(super) fn font_line_height(font: Option<&Font>) -> i32 {
    font.map_or(12, |f| f.line_height.max(10))
}

pub(super) fn caption_visible_lines(box_rect: &Rect, font: Option<&Font>) -> usize {
    let line_h = font_line_height(font) + 2;
    ((box_rect.height - 10) / line_h).max(1) as usize
}

pub(super) fn measure_text(font: Option<&Font>, text: &str) -> i32 {
    match font {
        Some(f) => f.width(text),
        None => (text.chars().count() as i32) * 6,
    }
}

pub(super) fn draw_text(
    frame: &mut Frame,
    font: Option<&Font>,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 3],
) {
    if let Some(f) = font {
        f.draw(frame, text, [x, y], color);
    }
}

pub(super) fn draw_text_clipped(
    frame: &mut Frame,
    font: Option<&Font>,
    x: i32,
    y: i32,
    max_width: i32,
    text: &str,
    color: [u8; 3],
) {
    let Some(f) = font else {
        return;
    };
    if f.width(text) <= max_width {
        f.draw(frame, text, [x, y], color);
        return;
    }
    let mut end = 0;
    for (idx, ch) in text.char_indices() {
        let next = idx + ch.len_utf8();
        if f.width(&text[..next]) > max_width {
            break;
        }
        end = next;
    }
    f.draw(frame, &text[..end], [x, y], color);
}

pub(super) fn draw_centered_text(
    frame: &mut Frame,
    font: Option<&Font>,
    rect: Rect,
    text: &str,
    color: [u8; 3],
) {
    let w = measure_text(font, text);
    let h = font_line_height(font);
    let x = rect.x + (rect.width - w) / 2;
    let y = rect.y + (rect.height - h) / 2;
    draw_text_clipped(
        frame,
        font,
        x.max(rect.x + 2),
        y,
        (rect.width - 4).max(4),
        text,
        color,
    );
}
