# `sims-game`: a Metal presenter on macOS

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the game's window shell (`crates/sims-game/`):
  - new `src/app/present.rs` (the `Presenter` that every redraw and the loading screen
    use; the `softbuffer` path and the CPU blit, moved from `redraw.rs`);
  - new `src/app/present/metal.rs` (the macOS `CAMetalLayer` backend);
  - `src/app/{redraw, shell, events, window, launch, mod, tests}.rs` (call the presenter,
    not `softbuffer`);
  - new tests in `src/app/tests/presenting.rs`;
  - `Cargo.toml` (four macOS-only dependencies, all already in `Cargo.lock`, and the
    crate's own `[lints]` table, §5) and `Cargo.lock` (those four edges, no new package).
- **Bound:** no change to `Canvas`, rendering or any screenshot ratchet. Off macOS the
  presenter is the old `softbuffer` code path, moved. On macOS the drawable holds the
  bytes `softbuffer`'s buffer held (§3).

## 1. Problem

A 4 kHz `samply` profile of the live game (lot 5, Normal speed, a `1024×768` window at
2× Retina, the steady window from 1.5 s to 13.15 s) spends about 20% of one M4 Pro core.
Two thirds of it is `softbuffer`'s macOS `present()`. That backend copies the whole 2×
buffer into a fresh `CGImage` every frame, and Core Animation then converts it
in-process with `vImage`. The game itself (`Game::render` and the tick) is under 2% of a
core. A maximised window on a larger Retina screen scales the presenter's share with the
pixel count.

## 2. Decision

`App` keeps one `Presenter` (`app/present.rs`) shared with the loading screen's presenter.
It owns the damage bookkeeping the redraw used to do inline: a frame may be presented
from its damaged canvas rectangles only when its signature (window size, scale, canvas
size, screen) equals the last frame that reached the window.

- **Off macOS** (and on a Mac with no Metal device, or with `SIMS_PRESENTER=softbuffer`):
  the `softbuffer` surface, with the old resize, retained-buffer (`age() == 1`) and
  `present_with_damage` rules unchanged.
- **On macOS:** a `CAMetalLayer` sublayer of the window view's layer, set up as
  `softbuffer`'s own layer is (top-left anchor and gravity, flipped geometry, the frame
  kept equal to the view layer's bounds, the same contents scale). Device, queue, shader
  and pipeline are created before the layer is attached, so a failure leaves the window
  untouched and falls back to `softbuffer`.
  - The canvas is uploaded unscaled into a persistent `BGRA8Unorm` texture. It uses
    shared storage on Apple-family GPUs and managed storage elsewhere, because an Intel GPU
    with unified memory still cannot share a texture. Set-up makes a 1 × 1 canvas texture
    before the layer is attached, so a device that cannot make one falls back to
    `softbuffer`. The whole canvas is uploaded when the texture is new or after any failed
    frame; afterwards only the damaged rectangles are, clamped to the canvas
    (`damage_region`, the clamp `blit_canvas_rect` now also uses). The upload pointer is
    taken from the canvas slice from the region's first pixel to the end, so it covers
    every pixel Metal reads.
  - One triangle covering the drawable runs a fragment shader that reads canvas pixel
    `(min(x / scale, w − 1), min(y / scale, h − 1))` with `texture.read` (no sampler, no
    filtering) and returns it with alpha 1. This is `blit_canvas`'s mapping. With no
    canvas the drawable is cleared to black, as `blit_canvas` fills it.
  - Each frame's command buffer is waited for right after it is committed, because the
    GPU's part is one triangle. So the texture is never written while the GPU reads it,
    and a buffer that ends in error fails that present. The redraw pacer then retries,
    instead of leaving an idle window showing the frame before. A `nil` drawable is a
    failed present in the same way. Each frame runs inside an autorelease pool.
  - The redraw reads the window's physical size once and passes it to both backends, so
    the canvas, the damage signature and the presented size always agree during a live
    resize.
  - `displaySyncEnabled` is off. The redraw pacer already paces frames, and `softbuffer`'s
    present never waited for the display either. Present rate was measured unchanged at
    19.7 presents/s steady on both paths.
  - While winit reports the window occluded, frames update the texture but do not ask for
    a drawable, which can block for up to a second. When the window is shown again the
    presenter is invalidated and a whole frame is requested. This applies only to Metal:
    `softbuffer` ignores occlusion as before, since X11 also reports it and exposure
    redraws already repaint there.
  - `Drop` removes the layer, then releases the colour space. No command buffer is still
    pending, since each frame's was waited for.

## 3. Pixel exactness

- **Bytes.** A canvas pixel `0x00RRGGBB` lies in memory as `B, G, R, 0` on a
  little-endian Mac (asserted at compile time), which is `BGRA8Unorm`'s layout, so it is
  uploaded with no CPU swizzle. Neither the texture nor the drawable is an `_sRGB` format,
  so reads and writes are plain unorm conversions, which round-trip 8-bit values exactly.
- **Tests** (`app/tests/presenting.rs`):
  - `metal_pipeline_matches_blit_canvas_bit_for_bit`: the real pipeline draws offscreen
    and the result is read back. At 1×, 2× and 3×, on targets larger and smaller than
    `canvas × scale`, after a whole upload followed by damaged-rectangle uploads, every
    pixel equals `blit_canvas`'s, with alpha `0xFF`. With no canvas, the result is opaque
    black.
  - The shader formula (`source_pixel`) against `blit_canvas`, pixel by pixel; the Retina
    edge clamps, including the snapped 800×600 minimum.
  - The damage clamp, and that copying the clamped regions rebuilds the new canvas.
  - The BGRA byte order, the damage-signature rule, and the shader text.
- **On screen** (window captures, content area only):
  - The refactored `softbuffer` path is identical to main's on a static frame: 3,145,728
    of 3,145,728 pixels.
  - The Metal layer is tagged with the same colour space `softbuffer` tags its images
    with (`CGColorSpaceCreateDeviceRGB`). Untagged and sRGB tags composite identically to
    it; Generic RGB shifts every pixel.
  - Against `softbuffer`, 92.8% of the static lot's pixels match exactly, and 7.2% differ
    by exactly one 8-bit step, in both directions. The same pattern holds at an odd
    window size (1301 × 869). That one-step difference comes from colour matching, which
    the CG path does in-process with `vImage` and the window server does on the GPU for a
    Metal layer. Geometry and colour values are otherwise unchanged. The only other
    differences are 12 pixels in the window's rounded bottom-left corner mask.
  - `SIMS_PRESENTER=softbuffer` keeps the old path for anyone who wants the CG rounding.

## 4. Measurements

The same workload before (`main` at `ce636c154`) and after: `samply record --save-only -r
4000`, release with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, lot 5 at Normal
speed in a `1024×768` window at 2×, steady window 1.5–13.15 s (11.65 s). Inclusive CPU
time, over all threads unless a row names one.

| | before (3 runs) | after (2 runs) |
|---|---|---|
| Total active CPU | 2,390.6 / 2,319.3 / 2,166.7 ms | 729.2 / 631.5 ms |
| Share of one core | **20.5% / 19.9% / 18.6%** | **6.3% / 5.4%** |
| Main thread | 2,080.9 / 2,030.7 / 1,932.9 ms | 360.4 / 352.1 ms |
| `softbuffer` `BufferImpl::present` | 1,577.5 / 1,650.9 / 1,595.3 ms | — |
| … of it `vImage` | 1,146.8 / 1,187.1 / 1,153.1 ms | — |
| `memcpy`/`memmove` (any) | 419.5 / 427.7 / 404.1 ms | 31.7 / 29.4 ms |
| `blit_canvas` | 81.9 / 74.5 / 80.9 ms | — |
| `Presenter::present` (Metal) | — | 91.1 / 89.3 ms |
| … of it the texture upload | — | 52.2 / 56.1 ms |
| `Game::render` | 221.1 / 174.9 / 185.7 ms | 167.0 / 187.8 ms |
| `App::tick_with_autosave` | 15.6 / 11.8 / 7.5 ms | 9.2 / 8.2 ms |
| `sound` thread | 218.9 / 247.2 / 202.9 ms | 259.0 / 198.7 ms |
| … of it `mp3::decode_packets` | 164.6 / 189.1 / 163.7 ms | 196.8 / 161.4 ms |

After the review fixes (a wait per frame, §2), the old and new Metal builds were
interleaved on a heavily loaded machine (load average 60–100). The two sat within noise of
each other:

| | Metal before the fixes | final |
|---|---|---|
| Share of one core (r5 / r6) | 7.5% / 5.5% | 7.7% / 5.9% |
| `Presenter::present` | 70.4 / 46.2 ms | 127.3 / 63.8 ms |
| `Game::render` | 145.4 / 149.8 ms | 175.4 / 161.2 ms |
| `sound` thread | 341.5 / 249.3 ms | 352.8 / 253.8 ms |

What is left of presenting is mostly the 1× upload: 3 MB per frame, because the live lot
reports no damage rectangles at Normal speed, so every frame is a whole upload. The rest
is Metal's command encoding.

**Audio.** The MP3 cost is not streaming. It is one burst, between 1.5 and 2.5 s, of
`Player::note_on → load_patch → Samples::load → decode`: a whole MP3 patch decoded and
resampled on its first use, then kept in `Player::cache`. The decode runs on the `sound`
thread inside `Mixer::render_into`. Whether that can starve the mixer's output buffer is
a question for the audio track; this wave does not change audio.

## 5. `unsafe`

The workspace forbids `unsafe`. Every Metal and Core Animation call goes through
Objective-C, so the presenter cannot avoid it. `sims-game` therefore replaces
`[lints] workspace = true` with the same three lints, except that `unsafe_code` is `deny`
instead of `forbid`. Only `app/present/metal.rs` allows it (`#[allow(unsafe_code)]` on its
`mod` line), and every `unsafe` block there carries a `SAFETY` comment. The test
`only_the_metal_presenter_leaves_safe_rust` walks the crate's sources and fails on any
other use of the word in code. Every other crate still inherits `forbid`.

## 6. Dependencies

`objc2` 0.5.3, `objc2-foundation` 0.2.2, `objc2-metal` 0.2.2 and `objc2-quartz-core`
0.2.2, all under `[target.'cfg(target_os = "macos")'.dependencies]`. These are the
versions winit 0.30 already locks. `Cargo.lock` gains four dependency edges on
`sims-game` and no package, so the dependency licence list is unchanged. Builds off macOS
compile none of it: `present/metal.rs` and every reference to it are behind
`cfg(target_os = "macos")`.
