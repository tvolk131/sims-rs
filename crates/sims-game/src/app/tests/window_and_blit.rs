//! Canvas points, the focus filter, window attributes and blitting the canvas.

use super::*;

#[test]
fn canvas_point_matches_draw_clamp_on_odd_scaled_edges() {
    let size = PhysicalSize::new(801, 561);
    assert_eq!(canvas_size(size, 2), Some([400, 280]));
    assert_eq!(
        canvas_point(PhysicalPosition::new(800.0, 560.0), size, 2),
        Some([399, 279])
    );
    assert_eq!(
        canvas_point(PhysicalPosition::new(801.0, 560.0), size, 2),
        None
    );
    assert_eq!(
        canvas_point(PhysicalPosition::new(400.0, 561.0), size, 2),
        None
    );
    assert_eq!(
        canvas_point(PhysicalPosition::new(400.0, -1.0), size, 2),
        None
    );
}

#[test]
fn canvas_point_rejects_cached_cursor_after_shrink() {
    let pos = PhysicalPosition::new(260.0, 204.0);
    assert_eq!(
        canvas_point(pos, PhysicalSize::new(800, 600), 1),
        Some([260, 204])
    );
    assert_eq!(canvas_point(pos, PhysicalSize::new(260, 600), 1), None);
    assert_eq!(canvas_point(pos, PhysicalSize::new(0, 600), 1), None);
}

#[test]
fn unclamped_canvas_point_maps_out_of_window_slider_coordinates() {
    let size = PhysicalSize::new(800, 600);
    assert_eq!(
        unclamped_canvas_point(PhysicalPosition::new(-25.0, 520.0), size, 1),
        Some([-25, 520])
    );
    assert_eq!(
        unclamped_canvas_point(PhysicalPosition::new(1050.0, 520.0), size, 1),
        Some([1050, 520])
    );
    assert_eq!(
        unclamped_canvas_point(PhysicalPosition::new(-10.0, 520.0), size, 2),
        Some([-5, 260])
    );
}

#[test]
fn focus_filter_drops_macos_startup_false_then_forwards_transitions() {
    let mut filter = FocusFilter::default();
    assert_eq!(filter.filter(false), None);
    assert_eq!(filter.filter(true), None);
    assert_eq!(filter.filter(false), Some(false));
    assert_eq!(filter.filter(true), Some(true));

    let mut direct = FocusFilter::default();
    assert_eq!(direct.filter(true), None);
    assert_eq!(direct.filter(false), Some(false));
}

fn blit_reference(
    canvas: &sims_render::Canvas,
    buffer: &mut [u32],
    bw: usize,
    bh: usize,
    scale: usize,
) {
    for y in 0..bh {
        let cy = (y / scale).min(canvas.height.saturating_sub(1));
        let row = &canvas.color[cy * canvas.width..(cy + 1) * canvas.width];
        for x in 0..bw {
            let cx = (x / scale).min(canvas.width.saturating_sub(1));
            buffer[y * bw + x] = row.get(cx).copied().unwrap_or(0);
        }
    }
}

#[test]
fn blit_canvas_matches_reference_across_scales_and_odd_sizes() {
    let mut canvas = sims_render::Canvas::new(11, 7, [0, 0, 0]);
    for y in 0..canvas.height {
        for x in 0..canvas.width {
            canvas.color[y * canvas.width + x] = sims_render::pack_rgb([
                ((x * 23 + y * 7) & 0xff) as u8,
                ((x * 11 + y * 31) & 0xff) as u8,
                ((x * 5 + y * 19 + 42) & 0xff) as u8,
            ]);
        }
    }
    let sizes = [
        (11, 7),
        (22, 14),
        (23, 15),
        (21, 13),
        (25, 17),
        (33, 21),
        (35, 22),
        (1, 1),
        (7, 5),
        (15, 10),
    ];
    for scale in [1usize, 2, 3, 4] {
        for (bw, bh) in sizes {
            let mut got = vec![0xDEAD_BEEF; bw * bh];
            let mut want = vec![0xDEAD_BEEF; bw * bh];
            blit_canvas(&canvas, &mut got, bw, bh, scale);
            blit_reference(&canvas, &mut want, bw, bh, scale);
            assert_eq!(got, want, "scale={scale} bw={bw} bh={bh}");
        }
    }
}

#[test]
fn blit_canvas_rect_matches_full_blit_across_scales_and_edges() {
    let mut base = sims_render::Canvas::new(11, 7, [0, 0, 0]);
    let mut updated = sims_render::Canvas::new(11, 7, [0, 0, 0]);
    for y in 0..base.height {
        for x in 0..base.width {
            let px = sims_render::pack_rgb([
                ((x * 17 + y * 9) & 0xff) as u8,
                ((x * 5 + y * 29) & 0xff) as u8,
                ((x * 13 + y * 3 + 7) & 0xff) as u8,
            ]);
            base.color[y * base.width + x] = px;
            updated.color[y * updated.width + x] = px;
        }
    }
    let rects: &[[i32; 4]] = &[
        [0, 0, 3, 2],   // top-left corner
        [3, 2, 7, 5],   // interior
        [8, 4, 11, 7],  // right + bottom edge (exercises trailing clamp)
        [-2, 1, 2, 10], // partially out-of-bounds
    ];
    for &[x0, y0, x1, y1] in rects {
        for y in y0.clamp(0, 7)..y1.clamp(0, 7) {
            for x in x0.clamp(0, 11)..x1.clamp(0, 11) {
                updated.color[y as usize * 11 + x as usize] ^= 0x005A_A53C;
            }
        }
    }
    let sizes = [
        (11, 7),
        (22, 14),
        (23, 15),
        (21, 13),
        (25, 17),
        (33, 21),
        (35, 22),
        (7, 5),
        (15, 10),
    ];
    for scale in [1usize, 2, 3, 4] {
        for (bw, bh) in sizes {
            let mut partial = vec![0u32; bw * bh];
            let mut full = vec![0u32; bw * bh];
            blit_canvas(&base, &mut partial, bw, bh, scale);
            blit_canvas(&updated, &mut full, bw, bh, scale);
            for &rect in rects {
                let _ = blit_canvas_rect(&updated, &mut partial, bw, bh, scale, rect);
            }
            assert_eq!(
                partial, full,
                "partial rect mismatch scale={scale} bw={bw} bh={bh}"
            );
        }
    }
}

#[test]
#[ignore]
#[allow(clippy::disallowed_methods)]
fn bench_blit_canvas() {
    let (cw, ch) = (1024usize, 768usize);
    let mut canvas = sims_render::Canvas::new(cw, ch, [0, 0, 0]);
    for y in 0..ch {
        for x in 0..cw {
            canvas.color[y * cw + x] = sims_render::pack_rgb([
                ((x * 23 + y * 7) & 0xff) as u8,
                ((x * 11 + y * 31) & 0xff) as u8,
                ((x * 5 + y * 19 + 42) & 0xff) as u8,
            ]);
        }
    }
    let mut buf_1x = vec![0u32; cw * ch];
    let mut buf_2x = vec![0u32; (cw * 2) * (ch * 2)];
    // Warmup
    blit_canvas(&canvas, &mut buf_1x, cw, ch, 1);
    blit_canvas(&canvas, &mut buf_2x, cw * 2, ch * 2, 2);

    let iters = 200usize;
    let t0 = Instant::now();
    for _ in 0..iters {
        blit_canvas(&canvas, &mut buf_1x, cw, ch, 1);
        std::hint::black_box(&buf_1x);
    }
    let ms_1x = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    let t1 = Instant::now();
    for _ in 0..iters {
        blit_canvas(&canvas, &mut buf_2x, cw * 2, ch * 2, 2);
        std::hint::black_box(&buf_2x);
    }
    let ms_2x = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    println!(
        "BENCH_BLIT 1024x768 1x: {ms_1x:.4} ms/frame, 2x (2048x1536): {ms_2x:.4} ms/frame ({iters} iters, checksum={:08x}/{:08x})",
        buf_1x[0] ^ buf_1x[cw * ch - 1],
        buf_2x[0] ^ buf_2x[(cw * 2) * (ch * 2) - 1],
    );
}

#[test]
fn window_attributes_enforces_800x600_min_size_and_hidpi_scale_floor() {
    assert_eq!(MIN_WINDOW_SIZE, [800, 600]);
    assert_eq!(INITIAL_WINDOW_SIZE, [1024, 768]);

    let attrs = window_attributes();
    assert_eq!(
        attrs.inner_size,
        Some(winit::dpi::Size::Logical(LogicalSize::new(1024.0, 768.0)))
    );
    assert_eq!(
        attrs.min_inner_size,
        Some(winit::dpi::Size::Logical(LogicalSize::new(800.0, 600.0)))
    );

    assert_eq!(window_scale(1.0), 1);
    assert_eq!(window_scale(1.25), 1);
    assert_eq!(window_scale(1.5), 1);
    assert_eq!(window_scale(1.75), 1);
    assert_eq!(window_scale(1.99999), 2);
    assert_eq!(window_scale(2.0), 2);
    assert_eq!(window_scale(2.5), 2);
    assert_eq!(window_scale(3.0), 3);
    assert_eq!(window_scale(0.0), 1);
    assert_eq!(window_scale(-2.0), 1);
    assert_eq!(window_scale(f64::NAN), 1);

    // Odd physical rounding right at the 800×600 logical minimum on Retina/HiDPI
    // never drops the canvas below 800×600, while non-boundary odd sizes keep
    // their existing floor behavior.
    assert_eq!(
        canvas_size(PhysicalSize::new(1600, 1200), 2),
        Some([800, 600])
    );
    assert_eq!(
        canvas_size(PhysicalSize::new(1599, 1199), 2),
        Some([800, 600])
    );
    assert_eq!(
        canvas_size(PhysicalSize::new(1598, 1198), 2),
        Some([799, 599])
    );
    assert_eq!(
        canvas_size(PhysicalSize::new(2399, 1799), 3),
        Some([800, 600])
    );
    assert_eq!(
        canvas_size(PhysicalSize::new(1200, 900), window_scale(1.5)),
        Some([1200, 900])
    );
}
