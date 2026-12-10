//! The window shell behind `main`: launch options, startup, the `App` that owns the window,
//! its input, ticking and redraws, and the event loop's handler.

use sims_content::Install;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_game::game::goth_house;
use sims_game::hud::DialogKey;
use sims_game::neighborhood::{
    LoadingPresenter, NeighborhoodShell, PointerLayer, ScreenKind, ShellCursor, ShellOutcome,
};
use sims_game::sound::{self, Input};
use sims_game::user_files;
use sims_game::view::Move;
use sims_game::{Game, Options};
use sims_render::{Canvas, png};
use sims_ui::art::Art;
use sims_ui::command::{Mode, Speed};
use sims_ui::frame::Frame;
use sims_ui::loading::{LoadingKind, LoadingScreen, LoadingState, LoadingStrings};
use softbuffer::{Context, Surface};
use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::window::{CursorIcon, Window, WindowId};

mod cli;
mod events;
mod input;
mod launch;
mod pacing;
mod present;
mod redraw;
mod shell;
mod startup;
#[cfg(test)]
mod tests;
mod ticking;
mod window;

use cli::{CoopCliConfig, options};
use input::{
    EntryClipboard, KeyDowns, KeyboardFocus, LotHotkey, cheat_toggle_allowed, classify_lot_hotkey,
    coop_toggle_allowed, entry_clipboard_key, escape_acts, lot_hotkeys_blocked,
    pie_has_the_keyboard,
};
pub(crate) use launch::run;
use pacing::{
    RedrawPacer, SIM_BUDGET, STARTUP_POLL, TITLE_INTERVAL, TitleState, TitleThrottle, WakeClock,
    within_step_budget,
};
use present::{PresentSig, Presenter};
use startup::{Session, Sound, StartupLoading, StartupResult};
#[cfg(target_os = "macos")]
use window::live_macos_cursor_point;
use window::{
    App, FocusFilter, canvas_point, canvas_size, unclamped_canvas_point, window_attributes,
    window_scale,
};
