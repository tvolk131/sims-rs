//! `sims_render::png::encode` on a full 1024×768 frame: its speed, and a
//! digest of its bytes so builds can be compared byte for byte.

use sha2::{Digest, Sha256};
use sims_render::{Canvas, png};
use std::time::Instant;

/// A 1024×768 canvas of deterministic noise (a 32-bit xorshift), with the
/// top byte of some pixels set as stray packing bits.
fn noise_canvas(width: usize, height: usize) -> Canvas {
    let mut canvas = Canvas::new(width, height, [0, 0, 0]);
    let mut state = 0x2545_f491_u32;
    for pixel in &mut canvas.color {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *pixel = state;
    }
    canvas
}

#[test]
#[allow(clippy::disallowed_methods)] // A benchmark times itself.
#[ignore = "benchmark; run with --ignored --nocapture"]
fn bench_png_encode_1024x768() {
    let canvas = noise_canvas(1024, 768);
    let mut times = Vec::new();
    let mut bytes = Vec::new();
    for _ in 0..21 {
        let start = Instant::now();
        bytes = png::encode(&canvas);
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let digest = Sha256::digest(&bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    eprintln!(
        "BENCH_PNG 1024x768 encode: median={:.3} ms (min={:.3}), {} bytes, sha256={hex}",
        times[times.len() / 2],
        times[0],
        bytes.len()
    );
}
