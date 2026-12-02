//! Maxis XA: 4-bit ADPCM (adaptive differential PCM) sound files.
//!
//! Nearly every sound effect and voice in the install is an XA file. The
//! decoder follows the original's own: its XA data source (vtable
//! 0x67665c; open 0x5fbfcf, rewind 0x5fc12e, read 0x5fc16f, a mono byte
//! 0x5fc254, a stereo byte pair 0x5fc3a9, the block read 0x5fc5f0).
//!
//! A file is a 24-byte header and then frames:
//!
//! | bytes | field |
//! | --- | --- |
//! | 0..2 | `XA` (checked at 0x5fc037) |
//! | 2..4 | a tag: 0, `J\0` or `0x12` in this install; not read |
//! | 4..8 | the decoded size in bytes |
//! | 8..24 | a `WAVEFORMATEX` without its size: format 1 (0x5fc072), channels, rate, byte rate, block align, 16 bits |
//!
//! A frame holds 28 samples per channel in `15 * channels` bytes: one
//! header byte per channel (high nibble: a predictor, low nibble: a
//! shift), then 14 groups of one byte per channel. Each byte holds two
//! samples, the high nibble first. Stereo samples alternate left, right.
//!
//! *(code)* What the original does, which this decoder does too:
//!
//! - The payload is read in blocks of [`BLOCK`] bytes (0x5fc5f0) into a
//!   buffer the source keeps, and samples are decoded only from that
//!   buffer. How many bytes a read returned is not looked at, so past the
//!   end of the file the bytes are what the buffer held: the block
//!   before's, or for the first block whatever its memory held (zeros
//!   here; the constructor, 0x5fbf2d, does not clear it).
//! - A sample is `step[shift][nibble] + w0 * current + w1 * previous` in
//!   floating point. The weights are floats (0x6d7cbc and 0x6d7ccc:
//!   [`FILTERS`] / 256), and the step table that follows them (0x6d7cdc)
//!   holds `nibble * 2^(12 - shift)` for shifts 0 to 12 and 0 for 13 to
//!   15. A predictor index above 3 reads on into the next table.
//! - The sum is rounded to the nearest integer, halves to even, by adding
//!   `2^52 + 2^31` (0x673d40) and taking the low word (0x5fc323). The
//!   predictor keeps that 32-bit integer and the output is its low 16
//!   bits, with no clamp (0x5fc334, 0x5fc387). This assumes the x87
//!   rounds to nearest with at least double precision, its default.
//! - A stereo file's left output is rounded to a single float before it
//!   is weighed (0x5fc47c).
//! - Mono reads a frame header after every 14 bytes (0x5fc27c..0x5fc2b4).
//!   Stereo sets its count to 13 after a header and takes 2 off per byte
//!   pair (0x5fc461, 0x5fc5e0), so the count never reaches 0 again; only
//!   the block read clears it. A stereo file so has one frame header per
//!   block, and its later frames' header bytes are decoded as samples.
//! - A read decodes whole calls of 2 samples per channel, and the decoded
//!   size cuts the last (0x5fc18c, 0x5fc1cf, 0x5fc220).
//!
//! This decodes a file from its start. The original rewinds a source
//! without clearing its predictors (0x5fc12e), so a second pass through
//! one source starts from the first pass's last outputs; whether a
//! looping note does that, or plays one decoded buffer again, is not
//! settled.

use crate::{Error, Pcm, Result};

/// The header's length in bytes.
pub const HEADER: usize = 24;

/// Predictor weights, in 1/256ths, for the current and previous output
/// (floats at 0x6d7cbc and 0x6d7ccc).
pub const FILTERS: [(i32, i32); 4] = [(0, 0), (240, 0), (460, -208), (392, -220)];

/// The bytes the original reads from the file at a time (0x5fc5f0).
pub const BLOCK: usize = 0xf00;

/// An XA file's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// Bytes 2 and 3, which the decoder does not read.
    pub tag: [u8; 2],
    /// The decoded size in bytes.
    pub decoded_size: u32,
    pub format: u16,
    pub channels: u16,
    pub rate: u32,
    pub byte_rate: u32,
    pub block_align: u16,
    pub bits: u16,
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let fail = |offset, message: &str| Err(Error::format("XA", offset, message));
        if bytes.len() < HEADER {
            return fail(bytes.len(), "header cut short");
        }
        if &bytes[..2] != b"XA" {
            return fail(0, "not an XA file");
        }
        let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("4 bytes"));
        let header = Self {
            tag: [bytes[2], bytes[3]],
            decoded_size: u32_at(4),
            format: u16_at(8),
            channels: u16_at(10),
            rate: u32_at(12),
            byte_rate: u32_at(16),
            block_align: u16_at(20),
            bits: u16_at(22),
        };
        if header.format != 1 {
            return fail(8, "format is not PCM");
        }
        if !matches!(header.channels, 1 | 2) {
            return fail(10, "only mono and stereo are supported");
        }
        if header.bits != 16 {
            return fail(22, "output is not 16-bit");
        }
        if header.rate == 0 {
            return fail(12, "sample rate is 0");
        }
        if !header
            .decoded_size
            .is_multiple_of(2 * u32::from(header.channels))
        {
            return fail(4, "decoded size is not a whole number of frames");
        }
        Ok(header)
    }
}

/// The original's float tables from 0x6d7cbc as one run: the current
/// output's weights, the previous output's, then the step table
/// (`step[shift * 16 + nibble]`). A predictor index above 3 reads on.
fn table(index: usize) -> f64 {
    match index {
        0..4 => f64::from(FILTERS[index].0) / 256.0,
        4..8 => f64::from(FILTERS[index - 4].1) / 256.0,
        _ => {
            let (shift, nibble) = ((index - 8) / 16, (index - 8) % 16);
            if shift > 12 {
                0.0
            } else {
                // Sign-extend the nibble, then scale it.
                f64::from(((nibble as i32) << 28 >> 28) << (12 - shift))
            }
        }
    }
}

/// Rounds as 0x5fc323..0x5fc32b does: add `2^52 + 2^31`, take the low
/// word, take `2^31` off again.
fn round(sum: f64) -> i32 {
    const MAGIC: f64 = 4_503_601_774_854_144.0;
    ((sum + MAGIC).to_bits() as u32).wrapping_add(0x8000_0000) as i32
}

/// One channel's predictor: its weights, its shift, and its last two
/// outputs as 32-bit integers (0x5fbf51 clears them).
#[derive(Clone, Copy, Default)]
struct Channel {
    w0: f64,
    w1: f64,
    shift: usize,
    current: i32,
    previous: i32,
}

impl Channel {
    /// Takes a frame header byte (0x5fc28c..0x5fc2c2).
    fn header(&mut self, byte: u8) {
        let filter = usize::from(byte >> 4);
        self.w0 = table(filter);
        self.w1 = table(4 + filter);
        self.shift = usize::from(byte & 0x0f);
    }

    /// Decodes one byte's two samples. `single` rounds the current output
    /// to a float first, as a stereo file's left channel does.
    fn byte(&mut self, byte: u8, single: bool) -> [i16; 2] {
        let step = |nibble: u8| table(8 + self.shift * 16 + usize::from(nibble));
        let current = if single {
            f64::from(self.current as f32)
        } else {
            f64::from(self.current)
        };
        let first = round(f64::from(self.previous) * self.w1 + step(byte >> 4) + current * self.w0);
        let second = round(f64::from(first) * self.w0 + step(byte & 0x0f) + current * self.w1);
        self.previous = first;
        self.current = second;
        [first as i16, second as i16]
    }
}

/// How many samples the original decodes before its reads pass the block
/// the file ends in. Past it the original decodes the stale buffer again
/// and again; the port refuses such a file instead.
fn most_samples(payload: usize, channels: usize) -> usize {
    // Mono: 28 samples per 15 bytes; stereo: 4 per byte pair after one
    // header pair per block.
    let per_block = if channels == 1 {
        BLOCK / 15 * 28
    } else {
        (BLOCK - 2) / 2 * 4
    };
    payload.div_ceil(BLOCK).saturating_mul(per_block)
}

/// Decodes an XA file into PCM, as the original's source decodes it from
/// its start.
pub fn decode(bytes: &[u8]) -> Result<Pcm> {
    let header = Header::parse(bytes)?;
    let channels = usize::from(header.channels);
    let wanted = header.decoded_size as usize / 2;
    // Check the claimed size against what the payload can hold before
    // reserving memory for it: a header may claim up to 4 GiB.
    let available = most_samples(bytes.len() - HEADER, channels);
    if wanted > available {
        return Err(Error::format(
            "XA",
            bytes.len(),
            format!("data holds at most {available} of {wanted} samples"),
        ));
    }
    let payload = &bytes[HEADER..];
    let mut samples: Vec<i16> = Vec::with_capacity(wanted + 4);
    let mut buffer = [0u8; BLOCK];
    let (mut read, mut at, mut count) = (0, BLOCK, 0i32);
    let mut left = Channel::default();
    let mut right = Channel::default();
    while samples.len() < wanted {
        // 0x5fc25c, 0x5fc3b3: the next block once this one is used up.
        if at >= BLOCK {
            let n = (payload.len() - read).min(BLOCK);
            buffer[..n].copy_from_slice(&payload[read..read + n]);
            read += n;
            at = 0;
            count = 0;
        }
        if channels == 1 {
            if count == 0 {
                left.header(buffer[at]);
                at += 1;
                count = 14;
            }
            samples.extend(left.byte(buffer[at], false));
            at += 1;
            count -= 1;
        } else {
            if count == 0 {
                left.header(buffer[at]);
                right.header(buffer[at + 1]);
                at += 2;
                count = 13;
            }
            let l = left.byte(buffer[at], true);
            let r = right.byte(buffer[at + 1], false);
            samples.extend([l[0], r[0], l[1], r[1]]);
            at += 2;
            count -= 2;
        }
    }
    samples.truncate(wanted);
    Ok(Pcm {
        rate: header.rate,
        channels: header.channels,
        samples,
    })
}
