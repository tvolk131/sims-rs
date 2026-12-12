//! Sprite encoding: `SPR2` frames and rows, and legacy `SPR#` frames, rows and segments.

use super::*;

fn encode_spr2_frame(frame: &Spr2Frame) -> Result<Vec<u8>> {
    let width = usize::from(frame.width);
    let height = usize::from(frame.height);
    let expected = width
        .checked_mul(height)
        .ok_or_else(|| Error::new("SPR2 frame dimensions overflow"))?;
    if expected > MAX_SPR2_PIXELS {
        return Err(Error::new(format!(
            "SPR2 frame pixel count {expected} exceeds 16 megapixel reader limit"
        )));
    }
    if frame.pixels.len() != expected {
        return Err(Error::new(format!(
            "SPR2 frame expected {expected} pixels, got {}",
            frame.pixels.len()
        )));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&frame.width.to_le_bytes());
    out.extend_from_slice(&frame.height.to_le_bytes());
    out.extend_from_slice(&frame.flags.to_le_bytes());
    out.extend_from_slice(&frame.palette_id.to_le_bytes());
    out.extend_from_slice(&frame.transparent_index.to_le_bytes());
    // Note: Frame::decode reads `y` before `x`.
    out.extend_from_slice(&frame.y.to_le_bytes());
    out.extend_from_slice(&frame.x.to_le_bytes());

    let has_depth = frame.flags & 2 != 0;
    let mut row = 0usize;
    while row < height {
        // Group consecutive completely transparent rows using row command 4.
        let mut empty_rows = 0usize;
        while row + empty_rows < height && empty_rows < 0x1FFF {
            let start = (row + empty_rows) * width;
            if frame.pixels[start..start + width]
                .iter()
                .all(|p| p.alpha == 0)
            {
                empty_rows += 1;
            } else {
                break;
            }
        }
        if empty_rows > 0 {
            let marker = (4u16 << 13) | (empty_rows as u16);
            out.extend_from_slice(&marker.to_le_bytes());
            row += empty_rows;
            continue;
        }

        let row_pixels = &frame.pixels[row * width..(row + 1) * width];
        let row_bytes = encode_spr2_row(row_pixels, has_depth)?;
        let row_size = u16::try_from(row_bytes.len() + 2)
            .ok()
            .filter(|&n| n <= 0x1FFF)
            .ok_or_else(|| Error::new("SPR2 encoded row exceeds 8191-byte limit"))?;
        // Row command 0: pixel row of `row_size` bytes including the 2-byte marker.
        out.extend_from_slice(&row_size.to_le_bytes());
        out.extend_from_slice(&row_bytes);
        row += 1;
    }
    // End of sprite marker: command 5.
    out.extend_from_slice(&(5u16 << 13).to_le_bytes());
    Ok(out)
}

fn encode_spr2_row(pixels: &[Spr2Pixel], has_depth: bool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut col = 0usize;
    let width = pixels.len();
    while col < width {
        let p = pixels[col];
        if p.alpha > 31 {
            return Err(Error::new("SPR2 pixel alpha exceeds 5-bit range (0..=31)"));
        }
        if p.alpha == 0 {
            let start = col;
            while col < width && col - start < 0x1FFF && pixels[col].alpha == 0 {
                col += 1;
            }
            let n = (col - start) as u16;
            // Op 3: skip transparent pixels.
            out.extend_from_slice(&((3u16 << 13) | n).to_le_bytes());
        } else if p.alpha == 31 && !has_depth {
            let start = col;
            while col < width && col - start < 0x1FFF && pixels[col].alpha == 31 {
                col += 1;
            }
            let n = col - start;
            // Op 6: opaque pixels without z-buffer.
            out.extend_from_slice(&((6u16 << 13) | (n as u16)).to_le_bytes());
            for px in &pixels[start..col] {
                out.push(px.color);
            }
            if !n.is_multiple_of(2) {
                out.push(0);
            }
        } else if p.alpha == 31 {
            let start = col;
            while col < width && col - start < 0x1FFF && pixels[col].alpha == 31 {
                col += 1;
            }
            let n = col - start;
            // Op 1: opaque pixels with z-buffer (2 bytes per pixel, always even).
            out.extend_from_slice(&((1u16 << 13) | (n as u16)).to_le_bytes());
            for px in &pixels[start..col] {
                out.push(px.depth);
                out.push(px.color);
            }
        } else {
            let start = col;
            while col < width
                && col - start < 0x1FFF
                && pixels[col].alpha > 0
                && pixels[col].alpha < 31
            {
                col += 1;
            }
            let n = col - start;
            // Op 2: translucent pixels with z-buffer + color + 5-bit alpha.
            out.extend_from_slice(&((2u16 << 13) | (n as u16)).to_le_bytes());
            for px in &pixels[start..col] {
                out.push(px.depth);
                out.push(px.color);
                out.push(px.alpha);
            }
            if !n.is_multiple_of(2) {
                out.push(0);
            }
        }
    }
    Ok(out)
}

/// Encodes an `SPR2` sprite set chunk (version `1000` or `1001`).
pub fn encode_spr2(chunk: &Spr2Chunk) -> Result<Vec<u8>> {
    if !matches!(chunk.version, 1000 | 1001) {
        return Err(Error::new(format!(
            "unsupported SPR2 version {}",
            chunk.version
        )));
    }
    let count = u32::try_from(chunk.frames.len())
        .map_err(|_| Error::new("SPR2 frame count exceeds u32::MAX"))?;
    let mut encoded_frames = Vec::with_capacity(chunk.frames.len());
    for frame in &chunk.frames {
        encoded_frames.push(encode_spr2_frame(frame)?);
    }

    let mut out = Vec::new();
    out.extend_from_slice(&chunk.version.to_le_bytes());
    if chunk.version == 1000 {
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&chunk.default_palette.to_le_bytes());
        let mut offset = 12usize
            .checked_add(encoded_frames.len().saturating_mul(4))
            .ok_or_else(|| Error::new("SPR2 offset overflow"))?;
        for frame_bytes in &encoded_frames {
            let off_u32 =
                u32::try_from(offset).map_err(|_| Error::new("SPR2 frame offset exceeds u32"))?;
            out.extend_from_slice(&off_u32.to_le_bytes());
            offset = offset
                .checked_add(frame_bytes.len())
                .ok_or_else(|| Error::new("SPR2 total size overflow"))?;
        }
        for frame_bytes in encoded_frames {
            out.extend_from_slice(&frame_bytes);
        }
    } else {
        out.extend_from_slice(&chunk.default_palette.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        for frame_bytes in encoded_frames {
            let len_u32 = u32::try_from(frame_bytes.len())
                .map_err(|_| Error::new("SPR2 frame length exceeds u32"))?;
            out.extend_from_slice(&1001u32.to_le_bytes());
            out.extend_from_slice(&len_u32.to_le_bytes());
            out.extend_from_slice(&frame_bytes);
        }
    }
    Ok(out)
}

fn encode_legacy_spr_frame(frame: &LegacySprFrame, big_endian: bool) -> Result<Vec<u8>> {
    let width = usize::from(frame.width);
    let height = usize::from(frame.height);
    let expected = width
        .checked_mul(height)
        .ok_or_else(|| Error::new("SPR# frame dimensions overflow"))?;
    if expected > MAX_SPR2_PIXELS {
        return Err(Error::new("SPR# frame exceeds 16 megapixel reader limit"));
    }
    if frame.pixels.len() != expected {
        return Err(Error::new(format!(
            "SPR# frame expected {expected} pixels, got {}",
            frame.pixels.len()
        )));
    }
    let bottom = i16::try_from(i32::from(frame.y) + i32::from(frame.height))
        .map_err(|_| Error::new("SPR# frame bottom exceeds i16::MAX"))?;
    let right = i16::try_from(i32::from(frame.x) + i32::from(frame.width))
        .map_err(|_| Error::new("SPR# frame right exceeds i16::MAX"))?;

    let mut out = Vec::new();
    // Native Rect: top, left, bottom, right, then the skipped word, in the
    // set's byte order.
    for word in [frame.y, frame.x, bottom, right].map(i16::cast_unsigned) {
        out.extend_from_slice(&if big_endian {
            word.to_be_bytes()
        } else {
            word.to_le_bytes()
        });
    }
    out.extend_from_slice(&if big_endian {
        frame.flags.to_be_bytes()
    } else {
        frame.flags.to_le_bytes()
    });

    let mut row = 0usize;
    while row < height {
        let mut empty = 0usize;
        while row + empty < height && empty < 255 {
            let start = (row + empty) * width;
            if frame.pixels[start..start + width]
                .iter()
                .all(Option::is_none)
            {
                empty += 1;
            } else {
                break;
            }
        }
        if empty > 0 {
            out.push(9);
            out.push(empty as u8);
            row += empty;
            continue;
        }

        let pixels = &frame.pixels[row * width..(row + 1) * width];
        let mut row_buf =
            encode_legacy_spr_row(pixels, SPR_FILL_WHOLE_SEGMENT, SPR_FILL_IN_SEGMENT);
        if row_buf.len() + 6 > usize::from(u16::MAX) {
            // Too long for a row's 16-bit length in the shipped layout: take
            // the shorter of two denser layouts. One also fills segments of
            // one colour from 3 pixels (a fill's 4 bytes are shorter than any
            // literal of 3 or more); the other is the encoder's previous
            // layout, without its transparent tail, so every row it could
            // write stays writable.
            let dense = encode_legacy_spr_row(pixels, 3, SPR_FILL_IN_SEGMENT);
            let previous = encode_legacy_spr_row_previous(pixels);
            row_buf = if previous.len() < dense.len() {
                previous
            } else {
                dense
            };
        }
        if row_buf.len() + 2 <= 255 {
            out.push(4);
            out.push((row_buf.len() + 2) as u8);
            out.extend_from_slice(&row_buf);
        } else {
            let total = u16::try_from(row_buf.len() + 6)
                .map_err(|_| Error::new("SPR# encoded row exceeds u16::MAX"))?;
            out.push(4);
            out.push(2);
            out.push(5);
            out.push(255);
            out.extend_from_slice(&total.to_be_bytes());
            out.extend_from_slice(&row_buf);
        }
        row += 1;
    }
    out.push(5);
    out.push(0);
    Ok(out)
}

/// The pixel commands of one `SPR#` row that has an opaque pixel, laid out as
/// the shipped sets are: transparent runs (command 1) up to the last opaque
/// pixel and none after it, and each opaque segment through
/// [`encode_legacy_spr_segment`] with the given fill thresholds.
fn encode_legacy_spr_row(pixels: &[Option<u8>], whole: usize, inner: usize) -> Vec<u8> {
    let end = pixels
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |i| i + 1);
    let mut out = Vec::new();
    let mut col = 0usize;
    while col < end {
        let start = col;
        if pixels[col].is_none() {
            while col < end && pixels[col].is_none() {
                col += 1;
            }
            for n in chunks_of_255(col - start) {
                out.push(1);
                out.push(n as u8);
            }
        } else {
            while col < end && pixels[col].is_some() {
                col += 1;
            }
            let segment: Vec<u8> = pixels[start..col].iter().flatten().copied().collect();
            encode_legacy_spr_segment(&segment, whole, inner, &mut out);
        }
    }
    out
}

/// The encoder's layout before the shipped one, up to the last opaque pixel:
/// a run of 3 or more of one colour where a literal would start is a fill;
/// otherwise a literal runs to the next transparent pixel.
fn encode_legacy_spr_row_previous(pixels: &[Option<u8>]) -> Vec<u8> {
    let end = pixels
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |i| i + 1);
    let mut out = Vec::new();
    let mut col = 0usize;
    while col < end {
        let start = col;
        match pixels[col] {
            None => {
                while col < end && col - start < 255 && pixels[col].is_none() {
                    col += 1;
                }
                out.extend_from_slice(&[1, (col - start) as u8]);
            }
            Some(first) => {
                let mut same = 1usize;
                while col + same < end && same < 255 && pixels[col + same] == Some(first) {
                    same += 1;
                }
                if same >= 3 {
                    out.extend_from_slice(&[2, same as u8, first, first]);
                    col += same;
                } else {
                    let mut literal = Vec::new();
                    while col < end && col - start < 255 {
                        let Some(c) = pixels[col] else {
                            break;
                        };
                        literal.push(c);
                        col += 1;
                    }
                    push_legacy_spr_literal(&literal, &mut out);
                }
            }
        }
    }
    out
}

/// A segment of one colour shorter than this is a literal.
const SPR_FILL_WHOLE_SEGMENT: usize = 16;
/// A run of one colour inside a mixed segment this long or longer is a fill.
const SPR_FILL_IN_SEGMENT: usize = 8;

/// Encodes one run of opaque pixels: fills (command 2) for a segment of one
/// colour from `whole` pixels ([`SPR_FILL_WHOLE_SEGMENT`] in the shipped
/// layout) and, in a mixed segment, for each run from `inner`
/// ([`SPR_FILL_IN_SEGMENT`]); literals (command 3, padded to even length with a
/// zero) for the rest.
fn encode_legacy_spr_segment(segment: &[u8], whole: usize, inner: usize, out: &mut Vec<u8>) {
    let uniform = segment.iter().all(|&c| c == segment[0]);
    let threshold = if uniform { whole } else { inner };
    let mut literal_start = 0usize;
    let mut i = 0usize;
    while i < segment.len() {
        let mut j = i + 1;
        while j < segment.len() && segment[j] == segment[i] {
            j += 1;
        }
        if j - i >= threshold {
            push_legacy_spr_literal(&segment[literal_start..i], out);
            for n in chunks_of_255(j - i) {
                out.extend_from_slice(&[2, n as u8, segment[i], segment[i]]);
            }
            literal_start = j;
        }
        i = j;
    }
    push_legacy_spr_literal(&segment[literal_start..], out);
}

fn push_legacy_spr_literal(literal: &[u8], out: &mut Vec<u8>) {
    for chunk in literal.chunks(255) {
        out.push(3);
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
        if !chunk.len().is_multiple_of(2) {
            out.push(0);
        }
    }
}

/// `n` split into counts of at most 255.
fn chunks_of_255(n: usize) -> impl Iterator<Item = usize> {
    (0..n.div_ceil(255)).map(move |k| (n - k * 255).min(255))
}

/// Encodes a legacy `SPR#` sprite set chunk (versions `501..=506`, either byte
/// order) compatible with `sims_formats::sprite::LegacySpriteSet::parse`.
/// Version 501 has no palette word (`0x4c158b`), so its `default_palette` must
/// be `u32::MAX`.
pub fn encode_legacy_spr(chunk: &LegacySprChunk) -> Result<Vec<u8>> {
    if !(501..=506).contains(&chunk.version) {
        return Err(Error::new(format!(
            "unsupported SPR# version {} (supported: 501..=506)",
            chunk.version
        )));
    }
    let has_palette = chunk.version >= 502;
    if !has_palette && chunk.default_palette != u32::MAX {
        return Err(Error::new(
            "SPR# version 501 stores no palette word (default_palette must be u32::MAX)",
        ));
    }
    if chunk.frames.len() > 4096 {
        return Err(Error::new("SPR# frame count exceeds 4096 limit"));
    }
    let total = chunk
        .frames
        .iter()
        .map(|f| usize::from(f.width) * usize::from(f.height))
        .fold(0usize, usize::saturating_add);
    if total > MAX_LEGACY_SPR_SET_PIXELS {
        return Err(Error::new("SPR# set exceeds 16 megapixels over its frames"));
    }
    let mut encoded_frames = Vec::with_capacity(chunk.frames.len());
    for frame in &chunk.frames {
        encoded_frames.push(encode_legacy_spr_frame(frame, chunk.big_endian)?);
    }
    let word = |n: u32| {
        if chunk.big_endian {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut out = Vec::new();
    out.extend_from_slice(&word(chunk.version));
    out.extend_from_slice(&word(encoded_frames.len() as u32));
    if has_palette {
        out.extend_from_slice(&word(chunk.default_palette));
    }
    let mut offset = out
        .len()
        .checked_add(encoded_frames.len().saturating_mul(4))
        .ok_or_else(|| Error::new("SPR# offset overflow"))?;
    for frame_bytes in &encoded_frames {
        let off_u32 =
            u32::try_from(offset).map_err(|_| Error::new("SPR# frame offset exceeds u32"))?;
        out.extend_from_slice(&word(off_u32));
        offset = offset
            .checked_add(frame_bytes.len())
            .ok_or_else(|| Error::new("SPR# total size overflow"))?;
    }
    for frame_bytes in encoded_frames {
        out.extend_from_slice(&frame_bytes);
    }
    Ok(out)
}
