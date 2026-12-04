//! Startup: the sound output, the startup loading screen and the running session.

use super::*;

/// The sound the window plays, or none.
#[cfg(any(target_os = "macos", feature = "sound"))]
pub(super) struct Sound(Option<sims_game::output::Output>);

#[cfg(any(target_os = "macos", feature = "sound"))]
impl Sound {
    pub(super) fn empty() -> Self {
        Self(None)
    }

    pub(super) fn from_mixer(mixer: Result<sims_game::sound::Mixer, String>) -> Self {
        let started = mixer.and_then(sims_game::output::Output::start);
        match started {
            Ok(output) => Self(Some(output)),
            Err(e) => {
                eprintln!("sims-game: playing without sound: {e}");
                Self(None)
            }
        }
    }

    pub(super) fn start(install: &std::path::Path, mute: bool) -> Self {
        if mute {
            return Self(None);
        }
        Self::from_mixer(sims_game::sound::Mixer::open(install))
    }

    pub(super) fn start_open_pack(
        wavs: Option<&std::collections::BTreeMap<String, Vec<u8>>>,
        mute: bool,
    ) -> Self {
        if mute {
            return Self(None);
        }
        let empty = std::collections::BTreeMap::new();
        Self::from_mixer(Ok(sims_game::sound::Mixer::open_pack(
            wavs.unwrap_or(&empty),
        )))
    }

    pub(super) fn send(&self, input: Input) {
        if let Some(output) = &self.0 {
            output.send(input);
        }
    }
}

#[cfg(not(any(target_os = "macos", feature = "sound")))]
pub(super) struct Sound;

#[cfg(not(any(target_os = "macos", feature = "sound")))]
impl Sound {
    pub(super) fn empty() -> Self {
        Self
    }

    pub(super) fn start(_: &std::path::Path, mute: bool) -> Self {
        if !mute {
            eprintln!("sims-game: built without sound (the `sound` feature)");
        }
        Self
    }

    pub(super) fn start_open_pack(
        _: Option<&std::collections::BTreeMap<String, Vec<u8>>>,
        mute: bool,
    ) -> Self {
        if !mute {
            eprintln!("sims-game: built without sound (the `sound` feature)");
        }
        Self
    }

    pub(super) fn send(&self, _: Input) {}
}

pub(super) type StartupResult = Result<
    (
        NeighborhoodShell,
        Option<Result<sims_game::sound::Mixer, String>>,
    ),
    String,
>;

/// Native startup loading screen state shown while `NeighborhoodShell::open`
/// and `Mixer::open` run in the background.
pub(super) struct StartupLoading {
    pub(super) loading_screen: LoadingScreen,
    loading_art: Art,
    loading_strings: LoadingStrings,
    canvas: Canvas,
    pub(super) size: [i32; 2],
    pub(super) started: Instant,
    last_tick: Instant,
    pub(super) rx: mpsc::Receiver<StartupResult>,
    pub(super) install: PathBuf,
    pub(super) mute: bool,
}

impl StartupLoading {
    pub(super) fn new(install: PathBuf, mute: bool, rx: mpsc::Receiver<StartupResult>) -> Self {
        let mut loading_screen = LoadingScreen::new();
        let _ = loading_screen.begin(1);
        let (loading_art, loading_strings) = match Install::detect(&install) {
            Ok(inst) => {
                let art = UiGraphics::open(&inst)
                    .ok()
                    .and_then(|ui| sims_ui::loading::load_art(&ui, US_ENGLISH).ok())
                    .unwrap_or_default();
                let strings = LoadingStrings::load(&inst, US_ENGLISH).unwrap_or_default();
                (art, strings)
            }
            Err(_) => (Art::default(), LoadingStrings::default()),
        };
        let now = Instant::now();
        Self {
            loading_screen,
            loading_art,
            loading_strings,
            canvas: Canvas::new(800, 600, [0, 0, 0]),
            size: [800, 600],
            started: now,
            last_tick: now,
            rx,
            install,
            mute,
        }
    }

    fn resize(&mut self, size: [i32; 2]) -> bool {
        let size = [size[0].max(1), size[1].max(1)];
        if self.size == size {
            return false;
        }
        self.size = size;
        self.canvas = Canvas::new(size[0] as usize, size[1] as usize, [0, 0, 0]);
        true
    }

    pub(super) fn tick(&mut self, now: Instant) {
        let dt_ms = now.saturating_duration_since(self.last_tick).as_millis() as u64;
        self.last_tick = now;
        self.loading_screen.tick(dt_ms);
    }

    fn render(&mut self) {
        let w = self.size[0].max(1) as u32;
        let h = self.size[1].max(1) as u32;
        let elapsed_s = self.started.elapsed().as_secs_f32();
        let progress = (0.1 + (elapsed_s / 6.0) * 0.85).clamp(0.1, 0.95);
        let state = LoadingState {
            kind: LoadingKind::Startup,
            progress,
            destination_label: None,
            caption_override: None,
        };
        let mut frame = match Frame::from_packed(w, h, std::mem::take(&mut self.canvas.color)) {
            Ok(mut frame) => {
                frame.fill(
                    sims_ui::frame::Rect::new(0, 0, w as i32, h as i32),
                    [0, 0, 0],
                );
                frame
            }
            Err(_) => Frame::new(w, h, [0, 0, 0]),
        };
        self.loading_screen
            .draw(&mut frame, &state, &self.loading_art, &self.loading_strings);
        self.canvas.width = w as usize;
        self.canvas.height = h as usize;
        self.canvas.color = frame.into_packed();
    }
}

/// Active desktop session: startup loading splash, standalone explicit house
/// launch, or the full Neighborhood ↔ Family Bin ↔ Lot shell.
pub(super) enum Session {
    Starting(Box<StartupLoading>),
    Standalone {
        game: Box<Game>,
        slot: String,
        options_file: PathBuf,
        saved_optn: Vec<u8>,
    },
    Shell(Box<NeighborhoodShell>),
}

impl Session {
    pub(super) fn game(&self) -> Option<&Game> {
        match self {
            Self::Starting(_) => None,
            Self::Standalone { game, .. } => Some(game),
            Self::Shell(shell) => shell.game(),
        }
    }

    pub(super) fn game_mut(&mut self) -> Option<&mut Game> {
        match self {
            Self::Starting(_) => None,
            Self::Standalone { game, .. } => Some(game),
            Self::Shell(shell) => shell.game_mut(),
        }
    }

    pub(super) fn screen_kind(&self) -> ScreenKind {
        match self {
            Self::Starting(_) => ScreenKind::Loading,
            Self::Standalone { .. } => ScreenKind::Lot,
            Self::Shell(shell) => shell.screen(),
        }
    }

    pub(super) fn has_dialog(&self) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.has_dialog(),
            Self::Shell(shell) => shell.has_dialog(),
        }
    }

    pub(super) fn coop_lobby_open(&self) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.coop_lobby_open(),
            Self::Shell(shell) => shell.coop_lobby_open(),
        }
    }

    pub(super) fn is_actively_interacting(&self) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.is_actively_interacting(),
            Self::Shell(shell) => shell.is_actively_interacting(),
        }
    }

    pub(super) fn resize(&mut self, size: [i32; 2]) -> bool {
        match self {
            Self::Starting(start) => start.resize(size),
            Self::Standalone { game, .. } => game.resize(size),
            Self::Shell(shell) => shell.resize(size),
        }
    }

    /// Draws the window's frame. The window draws the lot on each frame
    /// it shows, so a lot's skins hold their bones from frame to frame as
    /// 1.91's do ([`Game::set_hold_bones`]); a replay that draws only some
    /// ticks (the ratchet) never comes here and keeps posing from rest.
    pub(super) fn render(&mut self) {
        if let Some(game) = self.game_mut() {
            game.set_hold_bones(true);
        }
        match self {
            Self::Starting(start) => start.render(),
            Self::Standalone { game, .. } => {
                let _ = game.render();
            }
            Self::Shell(shell) => shell.render(),
        }
    }

    pub(super) fn canvas(&self) -> &sims_render::Canvas {
        match self {
            Self::Starting(start) => &start.canvas,
            Self::Standalone { game, .. } => game.canvas(),
            Self::Shell(shell) => shell.canvas(),
        }
    }

    pub(super) fn peek_present_damage(&self) -> Option<&[sims_render::canvas::Rect]> {
        match self {
            Self::Starting(_) => None,
            Self::Standalone { game, .. } => game.peek_present_damage(),
            Self::Shell(shell) => shell.peek_present_damage(),
        }
    }

    pub(super) fn on_presented(&mut self) {
        match self {
            Self::Starting(_) => {}
            Self::Standalone { game, .. } => game.on_presented(),
            Self::Shell(shell) => shell.on_presented(),
        }
    }

    pub(super) fn hover(&mut self, point: [i32; 2]) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.hover(point),
            Self::Shell(shell) => shell.hover(point),
        }
    }

    pub(super) fn leave(&mut self) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.leave(),
            Self::Shell(shell) => shell.leave(),
        }
    }

    pub(super) fn release_outside_redraw(&mut self) -> bool {
        match self {
            Self::Starting(_) => false,
            Self::Standalone { game, .. } => game.release_outside().redraw,
            Self::Shell(shell) => shell.release_outside().redraw,
        }
    }

    pub(super) fn persist_options(&mut self) {
        match self {
            Self::Starting(_) => {}
            Self::Standalone {
                game,
                options_file,
                saved_optn,
                ..
            } => {
                let current = game.options().to_optn();
                if current != *saved_optn {
                    match game.save_options(options_file) {
                        Ok(()) => *saved_optn = current,
                        Err(e) => eprintln!("sims-game: {}: {e}", options_file.display()),
                    }
                }
            }
            Self::Shell(shell) => shell.persist_options(),
        }
    }
}
