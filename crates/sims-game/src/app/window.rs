//! The `App` that owns the window, and the window's size, scale and canvas points.

use super::*;

type SharedSurface = Rc<RefCell<Option<Surface<Rc<Window>, Rc<Window>>>>>;

type SharedSurfaceSize = Rc<Cell<Option<(NonZeroU32, NonZeroU32)>>>;

pub(super) type PresentSig = (usize, usize, usize, usize, usize, ScreenKind);

type SharedPresentSig = Rc<Cell<Option<PresentSig>>>;

pub(super) struct App {
    pub(super) session: Session,
    pub(super) last_screen: ScreenKind,
    pub(super) last_lot_generation: (u64, u64),
    /// The shell's [`PointerLayer`] when the window last looked
    /// ([`App::rehover_after_switch`]).
    pub(super) last_pointer_layer: Option<PointerLayer>,
    /// The cursor last set on the window ([`App::sync_cursor_icon`]); a
    /// new window starts with the arrow.
    pub(super) shown_cursor: ShellCursor,
    pub(super) window: Option<Rc<Window>>,
    pub(super) surface: SharedSurface,
    pub(super) surface_size: SharedSurfaceSize,
    pub(super) last_present_sig: SharedPresentSig,
    pub(super) title_throttle: TitleThrottle,
    pub(super) redraw_pacer: RedrawPacer,
    pub(super) scale: Rc<Cell<u32>>,
    pub(super) cursor: Option<PhysicalPosition<f64>>,
    /// Most recent cursor position reported by winit (including outside the
    /// client rect) so captured Sound slider drags evaluate out-of-window
    /// release coordinates (`0x5f62ba..0x5f62de`).
    pub(super) last_cursor: Option<PhysicalPosition<f64>>,
    pub(super) drag: Option<PhysicalPosition<f64>>,
    /// Whether this session currently owns an accepted left-button press so
    /// orphaned left releases (from presses swallowed during right-drag or
    /// across screen/lot transitions) are ignored and held left captures block
    /// starting a right-click camera drag.
    pub(super) left_pressed: bool,
    pub(super) last_left_press: Option<(Instant, [i32; 2])>,
    pub(super) wake_clock: WakeClock,
    pub(super) dirty: bool,
    pub(super) photos: usize,
    /// The stop already printed, so it is printed once.
    pub(super) reported: bool,
    /// How many of the game's caught errors are printed.
    pub(super) printed: usize,
    pub(super) sound: Rc<RefCell<Sound>>,
    /// Tracks what the sound has been told about the lot and camera.
    pub(super) sound_feed: sound::Feed,
    /// Filters winit's synthetic pre-activation focus events at startup
    /// (notably macOS `WindowEvent::Focused(false)` queued during
    /// `create_window` before `makeKeyAndOrderFront`).
    pub(super) focus_filter: FocusFilter,
    /// The REDB file of saves (used directly in Standalone mode).
    pub(super) saves: PathBuf,
    /// Modifier keys tracked from `WindowEvent::ModifiersChanged` for Buy Mode
    /// shortcuts (`Ctrl/Cmd+Z` Undo, `Ctrl+Y`/`Ctrl/Cmd+Shift+Z` Redo) and
    /// `Alt` suppression (`Alt+F4` / OS chords).
    pub(super) ctrl_or_cmd_held: bool,
    pub(super) shift_held: bool,
    pub(super) alt_held: bool,
    /// Keys gone down since a key was last let go (`[lot+0x170]`).
    pub(super) key_downs: KeyDowns,
    /// Fatal background startup error propagated as a nonzero exit status from `run()`.
    pub(super) startup_error: Option<String>,
    /// Deferred CLI co-op action applied once the Neighborhood shell finishes loading.
    pub(super) pending_coop: CoopCliConfig,
}

/// Filters startup `WindowEvent::Focused` notifications so ordinary window
/// launch sends no kind 25 (matching `0x4eee14` + `0x4f7610`).
#[derive(Default)]
pub(super) struct FocusFilter {
    activated: bool,
}

impl FocusFilter {
    pub(super) fn filter(&mut self, focused: bool) -> Option<bool> {
        if !self.activated {
            if focused {
                self.activated = true;
            }
            return None;
        }
        Some(focused)
    }
}

/// Default initial logical window size (`1024×768`).
pub(super) const INITIAL_WINDOW_SIZE: [u32; 2] = [1024, 768];

/// Minimum logical window size (`800×600`), matching The Sims 1's smallest
/// native resolution so the neighborhood map and top bar never crush below
/// native dimensions.
pub(super) const MIN_WINDOW_SIZE: [u32; 2] = [800, 600];

/// Builds the desktop window attributes with initial `1024×768` size and a
/// `800×600` minimum logical inner size.
pub(super) fn window_attributes() -> winit::window::WindowAttributes {
    Window::default_attributes()
        .with_title("sims-game")
        .with_inner_size(LogicalSize::new(
            f64::from(INITIAL_WINDOW_SIZE[0]),
            f64::from(INITIAL_WINDOW_SIZE[1]),
        ))
        .with_min_inner_size(LogicalSize::new(
            f64::from(MIN_WINDOW_SIZE[0]),
            f64::from(MIN_WINDOW_SIZE[1]),
        ))
}

/// Converts a display `scale_factor` into an integer pixel-doubling scale.
///
/// Uses floor (with a tiny epsilon for floating-point noise like `1.99999`)
/// rather than round so fractional HiDPI scales (e.g. `1.5×` or `1.75×`)
/// never divide an `800×600` logical minimum window down below `800×600`
/// canvas pixels (`1200 / 2 = 600 < 800`), while keeping integer Retina
/// scales (`1.0 → 1`, `2.0 → 2`, `3.0 → 3`) exact.
pub(super) fn window_scale(scale_factor: f64) -> u32 {
    if !scale_factor.is_finite() || scale_factor <= 1.0 {
        return 1;
    }
    ((scale_factor + 1e-4).floor().clamp(1.0, 16.0)) as u32
}

/// The canvas dimensions for a physical client area `size` at `scale`,
/// matching [`App::redraw`].
pub(super) fn canvas_size(size: winit::dpi::PhysicalSize<u32>, scale: u32) -> Option<[i32; 2]> {
    if size.width == 0 || size.height == 0 {
        return None;
    }
    let scale = scale.max(1);
    let snap_min = |phys: u32, min_logical: u32| -> i32 {
        let floored = phys / scale;
        let dim = if scale > 1 && floored < min_logical && phys.div_ceil(scale) == min_logical {
            min_logical
        } else {
            floored
        };
        i32::try_from(dim).unwrap_or(i32::MAX).max(1)
    };
    Some([
        snap_min(size.width, MIN_WINDOW_SIZE[0]),
        snap_min(size.height, MIN_WINDOW_SIZE[1]),
    ])
}

/// Maps a physical pointer `position` inside `size` at `scale` to its
/// canvas pixel using the same edge clamp as [`App::redraw`]; `None` when
/// `position` is outside `[0..size.width, 0..size.height)` or the client
/// area is empty.
pub(super) fn canvas_point(
    position: PhysicalPosition<f64>,
    size: winit::dpi::PhysicalSize<u32>,
    scale: u32,
) -> Option<[i32; 2]> {
    let [w, h] = canvas_size(size, scale)?;
    if position.x < 0.0
        || position.y < 0.0
        || position.x >= f64::from(size.width)
        || position.y >= f64::from(size.height)
    {
        return None;
    }
    let scale = f64::from(scale.max(1));
    let x = ((position.x / scale) as i32).clamp(0, w - 1);
    let y = ((position.y / scale) as i32).clamp(0, h - 1);
    Some([x, y])
}

/// Maps any physical pointer `position` (including out-of-bounds coordinates
/// during captured slider drags, `0x5f6245..0x5f62de`) to canvas pixels.
pub(super) fn unclamped_canvas_point(
    position: PhysicalPosition<f64>,
    size: winit::dpi::PhysicalSize<u32>,
    scale: u32,
) -> Option<[i32; 2]> {
    let _ = canvas_size(size, scale)?;
    let scale = f64::from(scale.max(1));
    Some([
        (position.x / scale).floor() as i32,
        (position.y / scale).floor() as i32,
    ])
}

/// Queries the live Quartz cursor position relative to `window`'s content area
/// so a macOS Sound slider release outside the window evaluates the true
/// release X coordinate (`0x5f62ba..0x5f62de`) even when winit filters
/// `mouse_motion` after button release.
#[cfg(target_os = "macos")]
pub(super) fn live_macos_cursor_point(window: &Window, scale: u32) -> Option<[i32; 2]> {
    use core_graphics::event::CGEvent;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    let inner = window.inner_position().ok()?;
    let size = window.inner_size();
    let winit_scale = window.scale_factor();
    if !(winit_scale.is_finite() && winit_scale > 0.0) {
        return None;
    }
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
    let event = CGEvent::new(source).ok()?;
    let loc = event.location();
    let phys = PhysicalPosition::new(
        loc.x * winit_scale - f64::from(inner.x),
        loc.y * winit_scale - f64::from(inner.y),
    );
    unclamped_canvas_point(phys, size, scale)
}
