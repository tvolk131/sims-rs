//! SPR# byte RLE. Original 0x4ba3d4/0x4ba5de decode runs; 0x4ba52a skips rows
//! using their stored lengths. We check both lengths and destination bounds.
use crate::{
    Error, Result,
    reader::Reader,
    sprite::{Frame, Palette},
};

/// Where a frame's runs go: nowhere (a check, of the indices against a
/// palette of the given length if there is one), RGBA through a palette,
/// or the raw palette indices.
enum Sink<'a> {
    Check(Option<usize>),
    Rgba(&'a Palette, &'a mut [u8]),
    Indices(&'a mut [u8]),
}

/// A frame's rectangle and where its rows start.
struct Header {
    top: i16,
    left: i16,
    width: usize,
    height: usize,
    rows: usize,
}

fn header(data: &[u8], big_endian: bool) -> Result<Header> {
    let mut r = Reader::new(data);
    let word = |r: &mut Reader<'_>| if big_endian { r.be16() } else { r.u16() };
    // Native Rect is top, left, bottom, right; the two following bytes are
    // skipped by the original draw wrapper (0x4c7213).
    let top = word(&mut r)? as i16;
    let left = word(&mut r)? as i16;
    let bottom = word(&mut r)? as i16;
    let right = word(&mut r)? as i16;
    r.skip(2)?;
    let width = usize::try_from(i32::from(right) - i32::from(left))
        .map_err(|_| Error::new(0, "negative SPR# width"))?;
    let height = usize::try_from(i32::from(bottom) - i32::from(top))
        .map_err(|_| Error::new(0, "negative SPR# height"))?;
    width
        .checked_mul(height)
        .filter(|&n| n <= 16 * 1024 * 1024)
        .ok_or_else(|| Error::new(0, "SPR# exceeds pixel limit"))?;
    Ok(Header {
        top,
        left,
        width,
        height,
        rows: r.pos,
    })
}

pub(crate) fn decode_frame(data: &[u8], big_endian: bool, palette: &Palette) -> Result<Frame> {
    let h = header(data, big_endian)?;
    let pixels = h.width * h.height;
    // Validate the entire compressed SPR# row stream, palette indices
    // included, before allocating up to 64 MiB of RGBA + depth buffers so
    // malformed payloads fail fast.
    decode_spr1_rows(
        data,
        h.rows,
        h.width,
        h.height,
        Sink::Check(Some(palette.0.len())),
    )?;
    let mut rgba = vec![0; pixels * 4];
    decode_spr1_rows(
        data,
        h.rows,
        h.width,
        h.height,
        Sink::Rgba(palette, &mut rgba),
    )?;
    Ok(Frame {
        width: h.width as u32,
        height: h.height as u32,
        x: i32::from(h.left),
        y: i32::from(h.top),
        flags: 0,
        rgba,
        depth: vec![255; pixels],
    })
}

/// A frame's raw bytes, row by row across its own width, 255 where no
/// run wrote: what the depth blitters read from a depth companion's
/// row buffer, which is filled with 255 between rows (0x4ca62e).
pub(crate) fn decode_indices(data: &[u8], big_endian: bool) -> Result<(usize, usize, Vec<u8>)> {
    let h = header(data, big_endian)?;
    decode_spr1_rows(data, h.rows, h.width, h.height, Sink::Check(None))?;
    let mut bytes = vec![255; h.width * h.height];
    decode_spr1_rows(data, h.rows, h.width, h.height, Sink::Indices(&mut bytes))?;
    Ok((h.width, h.height, bytes))
}

fn decode_spr1_rows(
    data: &[u8],
    start_pos: usize,
    width: usize,
    height: usize,
    mut sink: Sink<'_>,
) -> Result<()> {
    let mut r = Reader::new(data);
    r.pos = start_pos;
    let mut row = 0;
    loop {
        let start = r.pos;
        let op = r.u8()?;
        let count = usize::from(r.u8()?);
        match op {
            5 => {
                if r.remaining() != 0 {
                    return r.fail("trailing SPR# frame bytes");
                }
                break;
            }
            9 => {
                // Native row fetch treats a zero count as one empty row.
                row += count.max(1);
                if row > height {
                    return r.fail("SPR# empty rows exceed image");
                }
            }
            4 => {
                if row >= height {
                    return r.fail("SPR# row exceeds image");
                }
                let length = if count == 2
                    && r.pos.checked_add(2).and_then(|end| r.data.get(r.pos..end))
                        == Some(&[5, 255])
                {
                    r.skip(2)?;
                    usize::from(r.be16()?)
                } else {
                    count
                };
                if length < r.pos - start {
                    return r.fail("invalid SPR# row length");
                }
                let bytes = r.take(length - (r.pos - start))?;
                let mut line = Reader::new(bytes);
                let mut col = 0;
                while line.remaining() > 0 {
                    let op = line.u8()?;
                    let n = usize::from(line.u8()?);
                    if n > width - col {
                        return line.fail("SPR# pixel run exceeds row");
                    }
                    match op {
                        1 => {}
                        2 | 3 => {
                            let colors = if op == 2 {
                                line.take(2)?
                            } else {
                                line.take(n)?
                            };
                            for i in 0..n {
                                let index = colors[if op == 2 { 0 } else { i }];
                                let at = (row * width) + col + i;
                                match &mut sink {
                                    Sink::Check(Some(len)) if usize::from(index) >= *len => {
                                        return Err(Error::new(
                                            start,
                                            format!("SPR# palette index {index} out of range"),
                                        ));
                                    }
                                    Sink::Check(_) => {}
                                    Sink::Rgba(palette, rgba) => {
                                        let rgb =
                                            palette.0.get(usize::from(index)).ok_or_else(|| {
                                                Error::new(
                                                    start,
                                                    format!(
                                                        "SPR# palette index {index} out of range"
                                                    ),
                                                )
                                            })?;
                                        rgba[at * 4..at * 4 + 3].copy_from_slice(rgb);
                                        rgba[at * 4 + 3] = 255;
                                    }
                                    Sink::Indices(bytes) => bytes[at] = index,
                                }
                            }
                            if op == 3 && n % 2 != 0 {
                                line.skip(1)?;
                            }
                        }
                        _ => return line.fail(format!("unsupported SPR# pixel command {op}")),
                    }
                    col += n;
                }
                row += 1;
            }
            _ => return r.fail(format!("unsupported SPR# row command {op}")),
        }
    }
    Ok(())
}
