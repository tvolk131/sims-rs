//! The presenter: the window-to-canvas pixel mapping both paths share, the
//! damage clamp, the pixel byte order, and the one file allowed `unsafe`.

use super::*;
use crate::app::present::{damage_region, source_pixel, usable_damage, wants_softbuffer};

fn patterned_canvas(width: usize, height: usize) -> sims_render::Canvas {
    let mut canvas = sims_render::Canvas::new(width, height, [0, 0, 0]);
    for y in 0..height {
        for x in 0..width {
            canvas.color[y * width + x] = sims_render::pack_rgb([
                ((x * 37 + y * 3) & 0xff) as u8,
                ((x * 7 + y * 41) & 0xff) as u8,
                ((x * 13 + y * 17 + 99) & 0xff) as u8,
            ]);
        }
    }
    canvas
}

/// Every window pixel the CPU blit writes is the canvas pixel the Metal
/// shader's formula names, at 1× and 2× (Retina) and beyond, on windows a
/// little larger and a little smaller than `canvas × scale`.
#[test]
fn shader_mapping_matches_blit_canvas_pixel_for_pixel() {
    let canvas = patterned_canvas(13, 9);
    for scale in 1..=4usize {
        for (bw, bh) in [
            (13 * scale, 9 * scale),
            (13 * scale + scale - 1, 9 * scale + 1),
            (13 * scale - 1, 9 * scale - scale / 2),
            (1, 1),
            (40, 3),
        ] {
            let mut blit = vec![0xDEAD_BEEF; bw * bh];
            blit_canvas(&canvas, &mut blit, bw, bh, scale);
            for y in 0..bh {
                for x in 0..bw {
                    let (cx, cy) = source_pixel(x, y, scale, canvas.width, canvas.height);
                    assert_eq!(
                        blit[y * bw + x],
                        canvas.color[cy * canvas.width + cx],
                        "scale={scale} window={bw}x{bh} pixel=({x},{y})"
                    );
                }
            }
        }
    }
}

/// The canvas size a 1024×768 window at 2× gives, and the snapped 800×600
/// minimum a window one physical pixel short of it gives, map edge pixels to
/// the canvas's last row and column.
#[test]
fn shader_mapping_clamps_retina_edges() {
    let size = PhysicalSize::new(2048, 1536);
    assert_eq!(canvas_size(size, 2), Some([1024, 768]));
    assert_eq!(source_pixel(2047, 1535, 2, 1024, 768), (1023, 767));
    assert_eq!(source_pixel(0, 0, 2, 1024, 768), (0, 0));
    assert_eq!(source_pixel(1, 1, 2, 1024, 768), (0, 0));
    assert_eq!(source_pixel(2, 3, 2, 1024, 768), (1, 1));
    let short = PhysicalSize::new(1599, 1199);
    assert_eq!(canvas_size(short, 2), Some([800, 600]));
    assert_eq!(source_pixel(1598, 1198, 2, 800, 600), (799, 599));
    assert_eq!(source_pixel(1023, 767, 1, 1024, 768), (1023, 767));
    assert_eq!(source_pixel(1030, 770, 1, 1024, 768), (1023, 767));
    // A zero scale is treated as 1, as `blit_canvas` does.
    assert_eq!(source_pixel(5, 6, 0, 1024, 768), (5, 6));
}

#[test]
fn damage_region_clamps_to_the_canvas() {
    assert_eq!(damage_region([2, 3, 7, 5], 11, 7), Some((2, 3, 5, 2)));
    assert_eq!(damage_region([-4, -2, 3, 2], 11, 7), Some((0, 0, 3, 2)));
    assert_eq!(damage_region([8, 4, 40, 90], 11, 7), Some((8, 4, 3, 3)));
    assert_eq!(damage_region([0, 0, 11, 7], 11, 7), Some((0, 0, 11, 7)));
    assert_eq!(
        damage_region([i32::MIN, i32::MIN, i32::MAX, i32::MAX], 11, 7),
        Some((0, 0, 11, 7))
    );
    // Empty, inverted and off-canvas rectangles copy nothing.
    assert_eq!(damage_region([3, 3, 3, 6], 11, 7), None);
    assert_eq!(damage_region([5, 5, 2, 2], 11, 7), None);
    assert_eq!(damage_region([11, 0, 15, 7], 11, 7), None);
    assert_eq!(damage_region([0, -9, 11, 0], 11, 7), None);
    assert_eq!(damage_region([0, 0, 4, 4], 0, 0), None);
}

/// Copying each damaged region of the new canvas over the old one (what the
/// Metal path does to its texture) gives the new canvas, and the regions
/// are the canvas rectangles `blit_canvas_rect` redraws at 1×.
#[test]
fn damage_regions_rebuild_the_updated_canvas() {
    let base = patterned_canvas(11, 7);
    let mut updated = patterned_canvas(11, 7);
    let rects: &[[i32; 4]] = &[[0, 0, 3, 2], [3, 2, 7, 5], [8, 4, 11, 7], [-2, 1, 2, 10]];
    for &[x0, y0, x1, y1] in rects {
        for y in y0.clamp(0, 7)..y1.clamp(0, 7) {
            for x in x0.clamp(0, 11)..x1.clamp(0, 11) {
                updated.color[y as usize * 11 + x as usize] ^= 0x0033_CC55;
            }
        }
    }
    let mut texture = base.color.clone();
    for &rect in rects {
        let (x, y, w, h) = damage_region(rect, 11, 7).expect("on the canvas");
        for row in y..y + h {
            texture[row * 11 + x..row * 11 + x + w]
                .copy_from_slice(&updated.color[row * 11 + x..row * 11 + x + w]);
        }
        let mut buffer = vec![0; 11 * 7];
        let blitted = blit_canvas_rect(&updated, &mut buffer, 11, 7, 1, rect).expect("drawn");
        assert_eq!(
            (
                blitted.x as usize,
                blitted.y as usize,
                blitted.width.get() as usize,
                blitted.height.get() as usize
            ),
            (x, y, w, h),
            "rect={rect:?}"
        );
    }
    assert_eq!(texture, updated.color);
}

/// A canvas pixel `0x00RRGGBB` lies in memory as `B, G, R, 0`: the layout of
/// `BGRA8Unorm`, so the texture takes the canvas's bytes as they are.
#[test]
fn canvas_pixels_are_bgra_bytes_in_memory() {
    let px = sims_render::pack_rgb([0x12, 0x34, 0x56]);
    assert_eq!(px, 0x0012_3456);
    assert_eq!(px.to_ne_bytes(), [0x56, 0x34, 0x12, 0x00]);
    let canvas = patterned_canvas(3, 2);
    let bytes: Vec<u8> = canvas.color.iter().flat_map(|p| p.to_ne_bytes()).collect();
    for (i, &p) in canvas.color.iter().enumerate() {
        let [r, g, b] = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        assert_eq!(&bytes[i * 4..i * 4 + 4], &[b, g, r, 0]);
    }
}

#[test]
fn damage_is_used_only_for_a_frame_like_the_last() {
    let sig: PresentSig = (2048, 1536, 2, 1024, 768, ScreenKind::Lot);
    let other: PresentSig = (2048, 1536, 2, 1024, 768, ScreenKind::Neighborhood);
    let rects: &[[i32; 4]] = &[[0, 0, 4, 4]];
    assert_eq!(
        usable_damage(Some(sig), Some(sig), Some(rects)),
        Some(rects)
    );
    assert_eq!(usable_damage(None, Some(sig), Some(rects)), None);
    assert_eq!(usable_damage(Some(other), Some(sig), Some(rects)), None);
    assert_eq!(usable_damage(Some(sig), None, Some(rects)), None);
    assert_eq!(usable_damage(Some(sig), Some(sig), None), None);
    assert_eq!(usable_damage(Some(sig), Some(sig), Some(&[])), None);
}

#[test]
fn sims_presenter_softbuffer_picks_the_cpu_path() {
    assert!(wants_softbuffer(Some(std::ffi::OsStr::new("softbuffer"))));
    assert!(wants_softbuffer(Some(std::ffi::OsStr::new("SoftBuffer"))));
    assert!(!wants_softbuffer(Some(std::ffi::OsStr::new("metal"))));
    assert!(!wants_softbuffer(Some(std::ffi::OsStr::new(""))));
    assert!(!wants_softbuffer(None));
}

/// The shader computes `source_pixel`'s formula and passes the colour
/// through with alpha one.
#[cfg(target_os = "macos")]
#[test]
fn shader_source_uses_the_blit_mapping() {
    let shader = crate::app::present::metal::SHADER;
    for needle in [
        "uint2 at = uint2(in.position.xy);",
        "min(at.x / p.scale, p.width - 1)",
        "min(at.y / p.scale, p.height - 1)",
        "return float4(canvas.read(src).rgb, 1.0);",
        "texture2d<float, access::read>",
    ] {
        assert!(shader.contains(needle), "shader lacks {needle:?}");
    }
    assert!(
        !shader.contains("sample("),
        "the shader reads, never filters"
    );
}

/// `unsafe` is denied crate-wide and allowed only for the Metal presenter:
/// no other source file uses it.
#[test]
fn only_the_metal_presenter_leaves_safe_rust() {
    let word = concat!("un", "safe");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src.clone()];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read src") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            seen += 1;
            let rel = path.strip_prefix(&src).expect("under src");
            if rel == std::path::Path::new("app/present/metal.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read source");
            for (n, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if !code.contains(word) {
                    continue;
                }
                let allowed = rel == std::path::Path::new("app/present.rs")
                    && code.trim() == format!("#[allow({word}_code)]");
                assert!(allowed, "{}:{}: {line}", rel.display(), n + 1);
            }
        }
    }
    assert!(seen > 100, "walked only {seen} files");
}

/// The Metal pipeline, drawn offscreen and read back, gives exactly the
/// pixels `blit_canvas` gives (alpha aside, which Metal sets to opaque),
/// at 1×, 2× and 3×, on targets larger and smaller than `canvas × scale`,
/// after a whole upload and after damaged rectangles only; with no canvas,
/// black.
#[cfg(target_os = "macos")]
#[test]
fn metal_pipeline_matches_blit_canvas_bit_for_bit() {
    use crate::app::present::metal::{Gpu, NO_DEVICE};
    let gpu = match Gpu::new() {
        Ok(gpu) => gpu,
        // Only a Mac with no GPU at all (a headless runner) skips; a shader,
        // pipeline or texture that fails on a real device fails the test.
        Err(e) if e == NO_DEVICE => {
            eprintln!("skipped: {NO_DEVICE}");
            return;
        }
        Err(e) => panic!("Metal set-up failed: {e}"),
    };
    if !gpu.can_read_back() {
        eprintln!("skipped: this GPU has no shared storage to read the target back");
        return;
    }
    let base = patterned_canvas(37, 23);
    let mut updated = patterned_canvas(37, 23);
    let rects: &[[i32; 4]] = &[
        [0, 0, 5, 3],
        [10, 8, 20, 15],
        [30, 18, 37, 23],
        [-3, 20, 4, 40],
    ];
    for &[x0, y0, x1, y1] in rects {
        for y in y0.clamp(0, 23)..y1.clamp(0, 23) {
            for x in x0.clamp(0, 37)..x1.clamp(0, 37) {
                updated.color[y as usize * 37 + x as usize] ^= 0x00A5_5AC3;
            }
        }
    }
    let texture = gpu.canvas_texture(37, 23).expect("texture");
    texture.write(&base, (0, 0, 37, 23));
    for &rect in rects {
        if let Some(region) = damage_region(rect, 37, 23) {
            texture.write(&updated, region);
        }
    }
    let mut checked = 0;
    for scale in 1..=3usize {
        for (bw, bh) in [
            (37 * scale, 23 * scale),
            (37 * scale + 1, 23 * scale + scale),
            (37 * scale - 1, 23 * scale - 1),
            (5, 4),
        ] {
            let got = gpu
                .render_offscreen(Some(&texture), bw, bh, scale)
                .unwrap_or_else(|e| panic!("scale={scale} target={bw}x{bh}: {e}"));
            let mut want = vec![0; bw * bh];
            blit_canvas(&updated, &mut want, bw, bh, scale);
            for (i, (&g, &w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(
                    (g & 0x00FF_FFFF, g >> 24),
                    (w, 0xFF),
                    "scale={scale} target={bw}x{bh} pixel=({}, {})",
                    i % bw,
                    i / bw
                );
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 12);
    let black = gpu
        .render_offscreen(None, 6, 4, 2)
        .unwrap_or_else(|e| panic!("no canvas: {e}"));
    assert!(black.iter().all(|&p| p == 0xFF00_0000), "{black:x?}");
}
