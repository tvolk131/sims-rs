//! The sell (dispose) popup: its slide, its layout and drawing it.

use super::*;

/// Native `cWinDisposePopup` (`0x66b25c`, `0x50a104..0x50a134`) horizontal
/// origin (`[0x6f3640] = 0xdc = 220`, flush with [`crate::hud::CLUSTER`]).
pub const DISPOSE_POPUP_X: i32 = 220;

/// Native `cWinDisposePopup` isometric thumbnail rectangle (`[0x6f3698] =
/// (0, 0, 168, 100)`, `0xa8 × 0x64`) relative to the popup window origin.
pub const DISPOSE_THUMB_RECT: Rect = Rect::new(0, 0, 168, 100);

/// Native `cWinDisposePopup` text rectangle (`[0x6f3670] = (178, 12, 568, 52)`,
/// `0xb2, 0x0c, 0x238, 0x34`) relative to the popup window origin.
pub const DISPOSE_TEXT_X: i32 = 178;
pub const DISPOSE_TEXT_Y: i32 = 12;

/// Native `cWinDisposePopup` vertical slide-up duration in microseconds
/// (`cWinDisposePopup + 0xe4` linear interpolator, `0x50cf8b..0x50cfc8`).
pub const DISPOSE_SLIDE_DURATION_US: u64 = 150_000;

/// Temporal vertical slide-up animation state for `cWinDisposePopup`
/// (`0x50cf8b..0x50d031`).
///
/// At `clock_us == 0`, always snaps to `0` so headless and pixel-ratchet
/// renders remain 100% bit-exact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DisposeSlidePhase {
    #[default]
    Idle,
    Snapped,
    Sliding {
        start_us: u64,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DisposeSlideState {
    phase: DisposeSlidePhase,
}

impl DisposeSlideState {
    /// Resets the slide state (called when the dispose popup hides).
    pub fn reset(&mut self) {
        self.phase = DisposeSlidePhase::Idle;
    }

    /// Snaps the popup directly to its final resting position (`offset = 0`)
    /// when `active` is true (e.g. `GraphicsOptions::interface_effects == false`,
    /// `0x50a7b2`), or resets it when `active` is false.
    pub fn snap(&mut self, active: bool) {
        self.phase = if active {
            DisposeSlidePhase::Snapped
        } else {
            DisposeSlidePhase::Idle
        };
    }

    /// Whether the dispose popup slide-up animation is currently in flight at
    /// `clock_us`. Always `false` when snapped or when `clock_us == 0`.
    pub fn is_animating(&self, clock_us: u64) -> bool {
        if clock_us == 0 {
            return false;
        }
        matches!(
            self.phase,
            DisposeSlidePhase::Sliding { start_us }
                if clock_us.saturating_sub(start_us) < DISPOSE_SLIDE_DURATION_US
        )
    }

    /// Read-only view of the current downward pixel offset (`0..=height`) at
    /// `clock_us` without mutating slide phase.
    pub fn current_offset_y(&self, clock_us: u64, height: i32) -> i32 {
        if height <= 0 {
            return 0;
        }
        match self.phase {
            DisposeSlidePhase::Idle | DisposeSlidePhase::Snapped => 0,
            DisposeSlidePhase::Sliding { start_us } => {
                let elapsed = clock_us.saturating_sub(start_us);
                if elapsed >= DISPOSE_SLIDE_DURATION_US {
                    0
                } else {
                    let remaining = DISPOSE_SLIDE_DURATION_US - elapsed;
                    let frac = remaining as f64 / DISPOSE_SLIDE_DURATION_US as f64;
                    ((f64::from(height) * frac) + 0.5)
                        .floor()
                        .clamp(0.0, f64::from(height)) as i32
                }
            }
        }
    }

    /// Computes the current downward pixel offset (`0..=height`) for
    /// `cWinDisposePopup` at presentation clock `clock_us`.
    ///
    /// A popup opened at `clock_us == 0` snaps directly to `Snapped` so
    /// headless/pixel-ratchet frames draw fully and never jump out of view if
    /// the clock advances to `1 µs` on the next frame.
    pub fn offset_y(&mut self, active: bool, clock_us: u64, height: i32) -> i32 {
        if !active || height <= 0 {
            self.phase = DisposeSlidePhase::Idle;
            return 0;
        }
        if clock_us == 0 {
            if self.phase == DisposeSlidePhase::Idle {
                self.phase = DisposeSlidePhase::Snapped;
            }
            return 0;
        }
        match self.phase {
            DisposeSlidePhase::Idle => {
                self.phase = DisposeSlidePhase::Sliding { start_us: clock_us };
                height
            }
            DisposeSlidePhase::Snapped => 0,
            DisposeSlidePhase::Sliding { start_us } => {
                let elapsed = clock_us.saturating_sub(start_us);
                if elapsed >= DISPOSE_SLIDE_DURATION_US {
                    self.phase = DisposeSlidePhase::Snapped;
                    0
                } else {
                    let remaining = DISPOSE_SLIDE_DURATION_US - elapsed;
                    let frac = remaining as f64 / DISPOSE_SLIDE_DURATION_US as f64;
                    ((f64::from(height) * frac) + 0.5)
                        .floor()
                        .clamp(0.0, f64::from(height)) as i32
                }
            }
        }
    }
}

/// Information about a picked-up existing lot object needed to build the
/// `cWinDisposePopup` (`0x66b25c`, `0x487d7a` → `0x4cf90b` → `0x50a343`)
/// sell/dispose prompt in Buy or Build Mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellInfo {
    /// Catalog master GUID (or object GUID fallback) for the thumbnail icon.
    pub guid: u32,
    /// Display name of the held object.
    pub name: String,
    /// Depreciated resale value (`0x43219a`).
    pub refund: i32,
    /// Whether `CanDelete` (`0x435440` / `0x423135`) permits deleting/selling.
    pub can_delete: bool,
    /// Whether the object has a nonzero Build Mode kind (`OBJD + 0x8a != 0`,
    /// `0x50cdf1`), selecting `STR# 136` entries `3..=5` instead of `0..=2`.
    pub is_build_object: bool,
}

/// Lays out `cWinDisposePopup` (`0x66b25c`, `0x50a104..0x50a134`) for a canvas
/// of `size`, positioned at `([0x6f3640] = 220, height - 100)` spanning
/// `(width - 220) × 100` for either Buy Mode or Build Mode.
pub fn layout_dispose_popup(size: [i32; 2], labels: &SellLabels, info: &SellInfo) -> SellPrompt {
    let [width, height] = size.map(|v| v.clamp(0, 1 << 15));
    let strip_y = height - STRIP;
    let prompt_x = DISPOSE_POPUP_X.min(width);
    let prompt_w = (width - prompt_x).max(0);
    SellPrompt {
        rect: Rect::new(prompt_x, strip_y, prompt_w, STRIP),
        guid: info.guid,
        name: info.name.clone(),
        refund: info.refund,
        can_delete: info.can_delete,
        lines: labels.format(info),
    }
}

/// Draws the authentic `cWinDisposePopup` (`0x66b25c`, `0x50cc85..0x50d040`)
/// window into `frame` at vertical slide offset `slide_offset_y` (`0` = fully
/// visible, `height` = hidden below the bottom edge).
///
/// Mirrors the 1.91 layout:
/// - Own `kUniversalCPBkg` (`4910`, `hud::id::STRIP`) window surface across
///   `prompt.rect` (`x = 220`, `y = height - 100`, `width = frame_w - 220`,
///   `height = 100`), with a navy + bevel fallback when art is absent.
/// - Isometric object preview centered inside [`DISPOSE_THUMB_RECT`]
///   (`(0, 0, 168, 100)`, `[0x6f3698]`). `0x50cd37` draws the held
///   object's definition through `0x4e52e4`, which takes the definition's
///   preview graphic (`0x457569`, OBJD word 75) and `0x4384c8`'s fit of
///   the rect with no forced zoom ([`Thumbnails::dialog_preview`]). A host
///   that read only graphic 0 ([`Thumbnails::read_balloon`]) gets that
///   instead; the two are the same picture for a definition whose word 75
///   is 0. With neither read, the catalog icon or thumbnail stands in.
/// - Formatted `STR# 136` prompt text in 10pt font inside `[0x6f3670]`
///   starting at `(prompt.rect.x + 178, prompt.rect.y + 12 + slide_offset_y)`.
pub fn draw_dispose_popup(
    frame: &mut Frame,
    art: &Art,
    thumbnails: &Thumbnails,
    prompt: &SellPrompt,
    slide_offset_y: i32,
) {
    let r = prompt.rect;
    let y_off = slide_offset_y.clamp(0, r.height.max(0));
    let vis_h = (r.height - y_off).max(0);
    if r.width <= 0 || vis_h <= 0 {
        return;
    }
    let dst_y = r.y + y_off;
    let clip_bottom = r.y + r.height;

    // 1. Own `cWinDisposePopup` window background (`0x50cc85..0x50ccdb`,
    // `kUniversalCPBkg` / `hud::id::STRIP` `4910`).
    if let Some(bg) = art.image(crate::hud::id::STRIP) {
        let bw = i32::try_from(bg.width).unwrap_or(0);
        let bh = i32::try_from(bg.height).unwrap_or(0);
        let draw_h = bh.min(vis_h);
        if bw > 0 && draw_h > 0 {
            if r.width > bw && bw > 16 {
                const RIGHT_BEZEL: i32 = 8;
                let body_w = bw - RIGHT_BEZEL;
                frame.draw(bg, Rect::new(0, 0, body_w, draw_h), [r.x, dst_y]);
                let left = i64::from(r.x);
                let fill_col = bw - 16;
                let start = i64::from(body_w).max(-left);
                let end = i64::from(r.width - RIGHT_BEZEL).min(i64::from(frame.width()) - left);
                for x in start..end {
                    frame.draw(
                        bg,
                        Rect::new(fill_col, 0, 1, draw_h),
                        [(left + x) as i32, dst_y],
                    );
                }
                frame.draw(
                    bg,
                    Rect::new(body_w, 0, RIGHT_BEZEL, draw_h),
                    [r.x.saturating_add(r.width - RIGHT_BEZEL), dst_y],
                );
            } else {
                frame.draw(bg, Rect::new(0, 0, bw.min(r.width), draw_h), [r.x, dst_y]);
            }
        }
    } else {
        // Headless / open-pack fallback window when UIGraphics art is absent.
        let vis_rect = Rect::new(r.x, dst_y, r.width, vis_h);
        frame.fill(vis_rect, [20, 32, 92]);
        let border = [120, 148, 212];
        frame.fill(Rect::new(r.x, dst_y, r.width, 2.min(vis_h)), border);
        frame.fill(Rect::new(r.x, dst_y, 2.min(r.width), vis_h), border);
        if r.width >= 2 {
            frame.fill(Rect::new(r.x + r.width - 2, dst_y, 2, vis_h), border);
        }
    }

    // 2. Isometric preview centered in `[0x6f3698]` `(0, 0, 168, 100)`.
    let thumb_w = DISPOSE_THUMB_RECT.width.min(r.width).max(1);
    let thumb_h = DISPOSE_THUMB_RECT.height.min(r.height).max(1);
    let thumb_x = r.x + DISPOSE_THUMB_RECT.x;
    let draw_clipped =
        |frame: &mut Frame, img: &sims_formats::bitmap::Image, src: Rect, dx: i32, dy: i32| {
            let max_h = (clip_bottom - dy).min(src.height);
            if max_h > 0 && src.width > 0 {
                frame.draw(img, Rect::new(src.x, src.y, src.width, max_h), [dx, dy]);
            }
        };
    // 0x4e52e4 draws the preview graphic (0x457569) with 0x4384c8's fit,
    // which may take a zoom that draws nothing, leaving the preview blank;
    // graphic 0 stands in where only it was read, and the catalog art
    // only where no preview was read.
    let fitted = if thumbnails.has_dialog_preview(prompt.guid) {
        Some(thumbnails.dialog_preview(prompt.guid, thumb_w, thumb_h))
    } else if thumbnails.has_balloon_pictures(prompt.guid) {
        Some(thumbnails.balloon_picture(prompt.guid, None, thumb_w, thumb_h))
    } else {
        None
    };
    if let Some(fitted) = fitted {
        if let Some(pic) = fitted {
            let draw_w = (pic.width as i32).min(thumb_w);
            let draw_h = (pic.height as i32).min(thumb_h);
            let src_x = ((pic.width as i32 - draw_w) / 2).max(0);
            let src_y = ((pic.height as i32 - draw_h) / 2).max(0);
            let dx = thumb_x + (thumb_w - draw_w) / 2;
            let dy = dst_y + (thumb_h - draw_h) / 2;
            draw_clipped(frame, pic, Rect::new(src_x, src_y, draw_w, draw_h), dx, dy);
        }
    } else if let Some(icon) = thumbnails.icon(art, prompt.guid) {
        let draw_w = (icon.width as i32).min(thumb_w);
        let draw_h = (icon.height as i32).min(thumb_h);
        let src_y = ((icon.height as i32 - draw_h) / 2).max(0);
        let dx = thumb_x + (thumb_w - draw_w) / 2;
        let dy = dst_y + ((thumb_h - draw_h) / 2).max(0);
        draw_clipped(frame, &icon, Rect::new(0, src_y, draw_w, draw_h), dx, dy);
    } else if let Some(thumb) = thumbnails
        .item(prompt.guid)
        .and_then(|i| i.thumbnail.as_ref())
    {
        let half = if thumb.width > CELL {
            thumb.width / 2
        } else {
            thumb.width
        };
        let draw_w = (half as i32).min(thumb_w);
        let draw_h = (thumb.height as i32).min(thumb_h);
        let dx = thumb_x + (thumb_w - draw_w) / 2;
        let dy = dst_y + ((thumb_h - draw_h) / 2).max(0);
        draw_clipped(frame, thumb, Rect::new(0, 0, draw_w, draw_h), dx, dy);
    }

    // 3. Formatted `STR# 136` prompt text in `[0x6f3670]` `(178, 12, 568, 52)`.
    if let Some(font) = art.font(10) {
        let text_x = r.x + DISPOSE_TEXT_X;
        let max_w = (r.width - DISPOSE_TEXT_X - 12).max(40);
        let mut wrapped = Vec::new();
        for line in &prompt.lines {
            wrapped.extend(font.wrap(line, max_w));
        }
        let line_step = 19;
        let mut y = dst_y + DISPOSE_TEXT_Y;
        for line in wrapped {
            if y + font.line_height <= clip_bottom {
                font.draw(frame, &line, [text_x, y], [235, 240, 255]);
            }
            y += line_step;
        }
    }
}
