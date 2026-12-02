//! The help balloon's 250 ms fade-in and fade-out (`cWinHelpBalloon`,
//! `0x50f882..0x50fbdc`).

/// Duration of the help balloon's fade-in / fade-out (or vertical slide when
/// Interface Effects is disabled) in milliseconds (`0xfa` = 250 ms at
/// `0x50fb56`, `0x50fb9c`, `[0x66be20] = 250.0f`).
pub const FADE_DURATION_MS: u32 = 250;

/// Pure-state 250 ms fade-in / fade-out temporal animation helper for help
/// balloons (`cWinHelpBalloon`, `0x50f882..0x50fbdc`, using the native
/// `cRZLinearRamp` at `[esi + 0xe4]`, `0x4733b7` / `0x473390`).
///
/// - Calling [`Self::open`] ramps progress from `0.0 -> 1.0` over 250 ms; if
///   called while fading out (`0x50fad3..0x50fb2e`), it reverses seamlessly
///   from the current progress `p -> 1.0` over `round((1.0 - p) * 250.0)` ms.
/// - Calling [`Self::close`] ramps progress from the current progress `p -> 0.0`
///   over `round(p * 250.0)` ms (250 ms when fully open, `0x50fb7f..0x50fbd4`).
/// - [`Self::alpha`] converts progress to `[0..=255]` via `round(p * 255.0)`
///   (`0x50f9ac..0x50f9bd`), matching the 5-bit blend blitter `[0x6f06c4]`.
/// - [`Self::slide_offset_y`] computes the non-alpha vertical reveal offset
///   `round((1.0 - p) * height)` used when Interface Effects is disabled
///   (`0x50f8e6..0x50f909`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BalloonFadeState {
    open: bool,
    start_value: f32,
    target_value: f32,
    start_ms: u32,
    end_ms: u32,
}

impl BalloonFadeState {
    /// Creates a hidden (alpha 0) fade state.
    pub const fn new() -> Self {
        Self {
            open: false,
            start_value: 0.0,
            target_value: 0.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Creates a fully visible (alpha 255) fade state without animation.
    pub const fn visible() -> Self {
        Self {
            open: true,
            start_value: 1.0,
            target_value: 1.0,
            start_ms: 0,
            end_ms: 0,
        }
    }

    /// Whether the balloon is logically open (even if still fading in).
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Begins fading the balloon in at `now_ms` (`0x50fa95..0x50fb7a`).
    pub fn open(&mut self, now_ms: u32) {
        if self.open {
            return;
        }
        let cur = self.progress(now_ms);
        self.open = true;
        // `0x50fad3`: any fade-out still in flight reverses from where it
        // is, even one started this very millisecond (progress 1.0).
        if cur > 0.0 {
            let rem_ms = (((1.0 - cur) * FADE_DURATION_MS as f32) + 0.5).clamp(0.0, 250.0) as u32;
            self.start_value = cur;
            self.target_value = 1.0;
            self.start_ms = now_ms;
            self.end_ms = now_ms.saturating_add(rem_ms);
        } else {
            self.start_value = 0.0;
            self.target_value = 1.0;
            self.start_ms = now_ms;
            self.end_ms = now_ms.saturating_add(FADE_DURATION_MS);
        }
    }

    /// Begins fading the balloon out at `now_ms` (`0x50fb7f..0x50fbdc`).
    ///
    /// Native `0x50fb91..0x50fbb1` unconditionally starts a fresh `1.0 -> 0.0`
    /// ramp lasting [`FADE_DURATION_MS`] (250 ms), even if dismissed mid-open.
    pub fn close(&mut self, now_ms: u32) {
        if !self.open {
            return;
        }
        self.open = false;
        self.start_value = 1.0;
        self.target_value = 0.0;
        self.start_ms = now_ms;
        self.end_ms = now_ms.saturating_add(FADE_DURATION_MS);
    }

    /// Evaluates the normalized linear ramp in `0.0..=1.0` at `now_ms` (`0x473390`).
    pub fn progress(&self, now_ms: u32) -> f32 {
        if now_ms >= self.end_ms || self.end_ms <= self.start_ms {
            return self.target_value.clamp(0.0, 1.0);
        }
        if now_ms <= self.start_ms {
            return self.start_value.clamp(0.0, 1.0);
        }
        let dur = (self.end_ms - self.start_ms) as f64;
        let rem = (self.end_ms - now_ms) as f64;
        let rate = f64::from(self.target_value - self.start_value) / dur;
        (f64::from(self.target_value) - rem * rate).clamp(0.0, 1.0) as f32
    }

    /// Evaluates the 8-bit fade alpha `0..=255` at `now_ms` (`0x50f9ac..0x50f9bd`).
    pub fn alpha(&self, now_ms: u32) -> u8 {
        ((f64::from(self.progress(now_ms)) * 255.0 + 0.5).trunc() as i32).clamp(0, 255) as u8
    }

    /// Evaluates the downward vertical slide offset in pixels for a balloon of
    /// `height` pixels when Interface Effects is disabled (`0x50f8e6..0x50f909`).
    pub fn slide_offset_y(&self, now_ms: u32, height: i32) -> i32 {
        let h = height.max(0);
        ((1.0 - f64::from(self.progress(now_ms))) * f64::from(h) + 0.5).trunc() as i32
    }

    /// Whether the balloon still needs to be drawn at `now_ms`.
    pub fn is_visible(&self, now_ms: u32) -> bool {
        self.open || now_ms < self.end_ms
    }

    /// Whether the 250 ms transition is still in flight at `now_ms`.
    pub fn is_animating(&self, now_ms: u32) -> bool {
        now_ms < self.end_ms && self.end_ms > self.start_ms
    }
}
