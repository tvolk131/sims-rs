//! A minimal PNG writer (8-bit RGB, stored without compression), so tools
//! can save renders without an image library.

use crate::Canvas;
use crate::canvas::unpack_rgb;

/// The PNG file signature.
const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
/// The most bytes a stored deflate block holds.
const BLOCK: usize = 65535;
/// Adler-32's modulus.
const ADLER: u32 = 65521;
/// The most bytes Adler-32's sums can take before they must be reduced
/// without a `u32` overflowing (zlib's `NMAX`).
const ADLER_RUN: usize = 5552;

/// The canvas as a PNG file.
pub fn encode(canvas: &Canvas) -> Vec<u8> {
    let rows = canvas.color.chunks(canvas.width.max(1));
    let raw_len = canvas.color.len() * 3 + rows.len();
    let mut raw = Vec::with_capacity(raw_len);
    for row in rows {
        raw.push(0);
        for &c in row {
            raw.extend_from_slice(&unpack_rgb(c));
        }
    }
    let blocks = raw.len().div_ceil(BLOCK).max(1);
    let zlib_len = 2 + blocks * 5 + raw.len() + 4;
    // Signature, then IHDR (13 data bytes), IDAT and IEND, each with a
    // 12-byte frame.
    let mut out = Vec::with_capacity(SIGNATURE.len() + (12 + 13) + (12 + zlib_len) + 12);
    out.extend_from_slice(SIGNATURE);
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&(canvas.width as u32).to_be_bytes());
    header[4..8].copy_from_slice(&(canvas.height as u32).to_be_bytes());
    header[8..].copy_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", |out| out.extend_from_slice(&header));
    chunk(&mut out, b"IDAT", |out| zlib_stored(out, &raw));
    chunk(&mut out, b"IEND", |_| {});
    out
}

/// Appends a chunk of type `kind` whose data `data` writes, framed by its
/// length and CRC.
fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: impl FnOnce(&mut Vec<u8>)) {
    let at = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(kind);
    data(out);
    let len = (out.len() - at - 8) as u32;
    out[at..at + 4].copy_from_slice(&len.to_be_bytes());
    let crc = crc32(&out[at + 4..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Appends `data` as a zlib stream of stored deflate blocks.
fn zlib_stored(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&[0x78, 0x01]);
    if data.is_empty() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    let mut blocks = data.chunks(BLOCK).peekable();
    while let Some(block) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
}

/// Adler-32 of `data`, reducing the sums once per [`ADLER_RUN`] bytes
/// rather than once per byte: the same value, as both sums stay below
/// `2^32` over a run.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for run in data.chunks(ADLER_RUN) {
        for &byte in run {
            a += u32::from(byte);
            b += a;
        }
        a %= ADLER;
        b %= ADLER;
    }
    (b << 16) | a
}

/// The CRC-32 (IEEE) a PNG chunk ends with.
fn crc32(data: &[u8]) -> u32 {
    crc32fast::hash(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The writer as it was before it used `crc32fast` and batched its
    /// Adler-32 sums: what [`encode`] must match byte for byte.
    mod reference {
        use crate::Canvas;
        use crate::canvas::unpack_rgb;

        pub fn encode(canvas: &Canvas) -> Vec<u8> {
            let mut raw = Vec::with_capacity((canvas.width * 3 + 1) * canvas.height);
            for row in canvas.color.chunks(canvas.width.max(1)) {
                raw.push(0);
                for &c in row {
                    raw.extend_from_slice(&unpack_rgb(c));
                }
            }
            let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
            let mut header = Vec::new();
            header.extend_from_slice(&(canvas.width as u32).to_be_bytes());
            header.extend_from_slice(&(canvas.height as u32).to_be_bytes());
            header.extend_from_slice(&[8, 2, 0, 0, 0]);
            chunk(&mut out, b"IHDR", &header);
            chunk(&mut out, b"IDAT", &zlib_stored(&raw));
            chunk(&mut out, b"IEND", &[]);
            out
        }

        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let crc = crc32(&out[start..]);
            out.extend_from_slice(&crc.to_be_bytes());
        }

        fn zlib_stored(data: &[u8]) -> Vec<u8> {
            let mut out = vec![0x78, 0x01];
            let blocks: Vec<&[u8]> = data.chunks(65535).collect();
            if blocks.is_empty() {
                out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
            }
            for (i, block) in blocks.iter().enumerate() {
                out.push(u8::from(i + 1 == blocks.len()));
                let len = block.len() as u16;
                out.extend_from_slice(&len.to_le_bytes());
                out.extend_from_slice(&(!len).to_le_bytes());
                out.extend_from_slice(block);
            }
            let (mut a, mut b) = (1u32, 0u32);
            for &byte in data {
                a = (a + u32::from(byte)) % 65521;
                b = (b + a) % 65521;
            }
            out.extend_from_slice(&((b << 16) | a).to_be_bytes());
            out
        }

        pub fn crc32(data: &[u8]) -> u32 {
            let mut crc = !0u32;
            for &byte in data {
                crc ^= u32::from(byte);
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xEDB8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
    }

    /// A canvas of deterministic noise (a 32-bit xorshift), stray top bytes
    /// included.
    fn noise(width: usize, height: usize, seed: u32) -> Canvas {
        let mut canvas = Canvas::new(width, height, [0, 0, 0]);
        let mut state = seed | 1;
        for pixel in &mut canvas.color {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *pixel = state;
        }
        canvas
    }

    #[test]
    fn checksums_match_known_values() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn the_checksums_match_the_bitwise_crc_and_the_per_byte_adler() {
        // Runs of 0xff push Adler-32's sums hardest; lengths straddle the
        // batch size and the stored block size.
        for len in [
            0,
            1,
            7,
            ADLER_RUN - 1,
            ADLER_RUN,
            ADLER_RUN + 1,
            3 * ADLER_RUN + 17,
            BLOCK,
            BLOCK + 1,
            200_000,
        ] {
            for fill in [0x00u8, 0x5a, 0xff] {
                let data = vec![fill; len];
                assert_eq!(
                    crc32(&data),
                    reference::crc32(&data),
                    "crc {len} x {fill:#x}"
                );
                let (mut a, mut b) = (1u32, 0u32);
                for &byte in &data {
                    a = (a + u32::from(byte)) % 65521;
                    b = (b + a) % 65521;
                }
                assert_eq!(adler32(&data), (b << 16) | a, "adler {len} x {fill:#x}");
            }
        }
    }

    #[test]
    fn a_tiny_image_has_the_png_layout() {
        let canvas = Canvas::new(2, 1, [1, 2, 3]);
        let png = encode(&canvas);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn the_writer_matches_the_reference_writer_byte_for_byte() {
        // Empty, tiny and non-aligned sizes; 28 x 771 fills exactly one
        // stored block ((28 * 3 + 1) * 771 = 65,535 bytes) and 28 x 772
        // spills one row into a second; the larger ones span many blocks.
        for (width, height) in [
            (0, 0),
            (0, 5),
            (5, 0),
            (1, 1),
            (2, 1),
            (7, 3),
            (13, 17),
            (28, 771),
            (28, 772),
            (1456, 15),
            (128, 171),
            (333, 257),
            (1024, 768),
        ] {
            let canvas = noise(width, height, (width * 31 + height) as u32);
            assert_eq!(
                encode(&canvas),
                reference::encode(&canvas),
                "{width} x {height}"
            );
        }
        // A pixel buffer that does not fill its last row.
        let mut ragged = noise(9, 4, 7);
        ragged.color.push(0x00ab_cdef);
        assert_eq!(encode(&ragged), reference::encode(&ragged), "ragged");
        // A flat canvas.
        let flat = Canvas::new(640, 480, [0xff, 0xff, 0xff]);
        assert_eq!(encode(&flat), reference::encode(&flat), "flat");
    }
}
