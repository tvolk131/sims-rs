//! Running the game: a window, a still image or a PNG.

use super::*;

pub(crate) fn run() -> Result<(), String> {
    let config = options()?;
    if let Some(pack_dir) = config.open_pack {
        eprintln!(
            "sims-game: booting clean-room open-pack ({})",
            pack_dir.display()
        );
        let started = Instant::now();
        let mut game = Game::open_open_pack(
            &pack_dir,
            &config.answers,
            config.play,
            sims_game::Frames::default(),
        )?;
        game.set_debug(config.debug);
        eprintln!(
            "sims-game: booted open-pack in {:.2} s",
            started.elapsed().as_secs_f32()
        );
        for problem in game.problems() {
            eprintln!("sims-game: {problem}");
        }
        if let Some(still) = config.still {
            let started = Instant::now();
            let ran = run_still(&mut game, still.ticks);
            eprintln!(
                "sims-game: ran {ran} ticks in {:.2} s",
                started.elapsed().as_secs_f32()
            );
            for error in game.errors() {
                eprintln!("sims-game: error caught: {error}");
            }
            if let Some(stop) = game.stopped() {
                eprintln!("sims-game: {stop}");
                return Err(format!(
                    "open-pack headless run stopped after {ran}/{} ticks: {stop}",
                    still.ticks
                ));
            }
            if !config.play && !game.errors().is_empty() {
                return Err(format!(
                    "open-pack headless strict run encountered {} VM error(s) after {ran}/{} ticks",
                    game.errors().len(),
                    still.ticks
                ));
            }
            if ran < still.ticks {
                if let Some(dialog) = game.asking() {
                    return Err(format!(
                        "open-pack headless run paused on dialog (object {}, answers {:?}) after {ran}/{} ticks (supply --answers)",
                        dialog.shown.object, dialog.shown.answers, still.ticks
                    ));
                }
                return Err(format!(
                    "open-pack headless run completed only {ran}/{} ticks",
                    still.ticks
                ));
            }
            game.resize(still.size);
            let started = Instant::now();
            game.render();
            eprintln!(
                "sims-game: drew the frame in {} ms",
                started.elapsed().as_millis()
            );
            return std::fs::write(&still.file, png::encode(game.canvas()))
                .map_err(|e| format!("{}: {e}", still.file.display()));
        }
        if let Some(saved) = user_files::options_to_load(&config.saves)
            && let Err(e) = game.load_options(&saved)
        {
            eprintln!("sims-game: {}: {e}", saved.display());
        }
        let options_file = user_files::options_path(&config.saves);
        let saved_optn = game.options().to_optn();
        let sound = Sound::start_open_pack(game.open_pack_sounds(), config.mute);
        let save_slot = game.open_pack_save_slot().unwrap_or("open-pack").to_owned();
        let mut app = App {
            session: Session::Standalone {
                game: Box::new(game),
                slot: save_slot,
                options_file,
                saved_optn,
            },
            last_screen: ScreenKind::Lot,
            last_pointer_layer: None,
            shown_cursor: ShellCursor::Default,
            last_lot_generation: (0, 0),
            window: None,
            surface: Rc::new(RefCell::new(None)),
            surface_size: Rc::new(Cell::new(None)),
            last_present_sig: Rc::new(Cell::new(None)),
            title_throttle: TitleThrottle::default(),
            redraw_pacer: RedrawPacer::new(None),
            scale: Rc::new(Cell::new(1)),
            cursor: None,
            last_cursor: None,
            drag: None,
            left_pressed: false,
            last_left_press: None,
            wake_clock: WakeClock::new(Instant::now()),
            dirty: true,
            photos: 0,
            reported: false,
            printed: 0,
            sound: Rc::new(RefCell::new(sound)),
            sound_feed: sound::Feed::default(),
            focus_filter: FocusFilter::default(),
            saves: config.saves,
            ctrl_or_cmd_held: false,
            shift_held: false,
            alt_held: false,
            key_downs: KeyDowns::default(),
            startup_error: None,
            pending_coop: CoopCliConfig::default(),
        };
        let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
        return event_loop.run_app(&mut app).map_err(|e| e.to_string());
    }
    if let Some(house) = config.house {
        let game_options = Options {
            install: config.install.clone(),
            house: house.clone(),
            answers: config.answers,
            play: config.play,
            frames: sims_game::Frames::default(),
        };
        eprintln!("sims-game: booting {}", game_options.house.display());
        let started = Instant::now();
        #[cfg(any(target_os = "macos", feature = "sound"))]
        let (mut game, preloaded_mixer) = if config.still.is_none() && !config.mute {
            let (game_res, mixer_res) = std::thread::scope(|scope| {
                let mixer_handle =
                    scope.spawn(|| sims_game::sound::Mixer::open(&game_options.install));
                let game_res = Game::open(&game_options);
                (
                    game_res,
                    mixer_handle
                        .join()
                        .unwrap_or_else(|_| Err("sound mixer worker panicked".to_owned())),
                )
            });
            (game_res?, Some(mixer_res))
        } else {
            (Game::open(&game_options)?, None)
        };
        #[cfg(not(any(target_os = "macos", feature = "sound")))]
        let mut game = Game::open(&game_options)?;
        game.set_debug(config.debug);
        eprintln!(
            "sims-game: booted in {:.1} s",
            started.elapsed().as_secs_f32()
        );
        for problem in game.problems() {
            eprintln!("sims-game: {problem}");
        }
        if let Some(still) = config.still {
            let started = Instant::now();
            let ran = run_still(&mut game, still.ticks);
            eprintln!(
                "sims-game: ran {ran} ticks in {:.1} s",
                started.elapsed().as_secs_f32()
            );
            for error in game.errors() {
                eprintln!("sims-game: error caught: {error}");
            }
            let sounds = game.take_sounds();
            if !sounds.is_empty() {
                eprintln!("sims-game: {} sound requests, not played", sounds.len());
            }
            if let Some(stop) = game.stopped() {
                eprintln!("sims-game: {stop}");
            }
            game.resize(still.size);
            let started = Instant::now();
            game.render();
            eprintln!(
                "sims-game: drew the frame in {} ms",
                started.elapsed().as_millis()
            );
            return std::fs::write(&still.file, png::encode(game.canvas()))
                .map_err(|e| format!("{}: {e}", still.file.display()));
        }
        if let Some(saved) = user_files::options_to_load(&config.saves)
            && let Err(e) = game.load_options(&saved)
        {
            eprintln!("sims-game: {}: {e}", saved.display());
        }
        let options_file = user_files::options_path(&config.saves);
        let saved_optn = game.options().to_optn();
        if let Some(name) = config.coop.player_name.clone() {
            game.coop_set_player_name(name);
        }
        if config.coop.loopback {
            game.coop_set_iroh_config(sims_net::IrohConfig::Loopback);
        }
        if config.coop.host {
            if let Err(err) = game.coop_start_host_async(None) {
                eprintln!("sims-game: co-op host failed: {err}");
                game.show_notice("Co-op", format!("Co-op host failed: {err}"));
            } else {
                game.open_coop_lobby(Some(sims_ui::coop::LobbyTab::Host));
            }
        } else if let Some(ticket) = config.coop.join.clone() {
            if let Err(err) = game.coop_start_join_async(ticket, None) {
                eprintln!("sims-game: co-op join failed: {err}");
                game.show_notice("Co-op", format!("Co-op join failed: {err}"));
            } else {
                game.open_coop_lobby(Some(sims_ui::coop::LobbyTab::Join));
            }
        }
        #[cfg(any(target_os = "macos", feature = "sound"))]
        let sound = match preloaded_mixer {
            Some(mixer) => Sound::from_mixer(mixer),
            None => Sound::start(&config.install, config.mute),
        };
        #[cfg(not(any(target_os = "macos", feature = "sound")))]
        let sound = Sound::start(&config.install, config.mute);
        let mut app = App {
            session: Session::Standalone {
                game: Box::new(game),
                slot: slot(&house),
                options_file,
                saved_optn,
            },
            last_screen: ScreenKind::Lot,
            last_pointer_layer: None,
            shown_cursor: ShellCursor::Default,
            last_lot_generation: (0, 0),
            window: None,
            surface: Rc::new(RefCell::new(None)),
            surface_size: Rc::new(Cell::new(None)),
            last_present_sig: Rc::new(Cell::new(None)),
            title_throttle: TitleThrottle::default(),
            redraw_pacer: RedrawPacer::new(None),
            scale: Rc::new(Cell::new(1)),
            cursor: None,
            last_cursor: None,
            drag: None,
            left_pressed: false,
            last_left_press: None,
            wake_clock: WakeClock::new(Instant::now()),
            dirty: true,
            photos: 0,
            reported: false,
            printed: 0,
            sound: Rc::new(RefCell::new(sound)),
            sound_feed: sound::Feed::default(),
            focus_filter: FocusFilter::default(),
            saves: config.saves,
            ctrl_or_cmd_held: false,
            shift_held: false,
            alt_held: false,
            key_downs: KeyDowns::default(),
            startup_error: None,
            pending_coop: CoopCliConfig::default(),
        };
        let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
        return event_loop.run_app(&mut app).map_err(|e| e.to_string());
    }

    eprintln!(
        "sims-game: opening Neighborhood shell ({})",
        config.install.display()
    );
    let (tx, rx) = mpsc::channel();
    let install_bg = config.install.clone();
    let saves_bg = config.saves.clone();
    let play_bg = config.play;
    let debug_bg = config.debug;
    let answers_bg = config.answers;
    let mute_bg = config.mute;
    std::thread::spawn(move || {
        #[cfg(any(target_os = "macos", feature = "sound"))]
        let result: StartupResult = if !mute_bg {
            let install_for_mixer = install_bg.clone();
            let (shell_res, mixer_res) = std::thread::scope(|scope| {
                let mixer_handle =
                    scope.spawn(|| sims_game::sound::Mixer::open(&install_for_mixer));
                let web_pages = user_files::web_pages_dir(&saves_bg);
                let shell_res = NeighborhoodShell::open(
                    install_bg.clone(),
                    saves_bg.clone(),
                    1,
                    play_bg,
                    answers_bg,
                    sims_game::Frames::default(),
                )
                .map(|mut shell| {
                    shell.set_debug(debug_bg);
                    shell.set_html_export_root(Some(web_pages));
                    shell
                });
                (
                    shell_res,
                    mixer_handle
                        .join()
                        .unwrap_or_else(|_| Err("sound mixer worker panicked".to_owned())),
                )
            });
            shell_res.map(|shell| (shell, Some(mixer_res)))
        } else {
            let web_pages = user_files::web_pages_dir(&saves_bg);
            NeighborhoodShell::open(
                install_bg,
                saves_bg,
                1,
                play_bg,
                answers_bg,
                sims_game::Frames::default(),
            )
            .map(|mut shell| {
                shell.set_debug(debug_bg);
                shell.set_html_export_root(Some(web_pages));
                (shell, None)
            })
        };
        #[cfg(not(any(target_os = "macos", feature = "sound")))]
        let result: StartupResult = {
            let _ = mute_bg;
            let web_pages = user_files::web_pages_dir(&saves_bg);
            NeighborhoodShell::open(
                install_bg,
                saves_bg,
                1,
                play_bg,
                answers_bg,
                sims_game::Frames::default(),
            )
            .map(|mut shell| {
                shell.set_debug(debug_bg);
                shell.set_html_export_root(Some(web_pages));
                (shell, None)
            })
        };
        let _ = tx.send(result);
    });
    let startup = StartupLoading::new(config.install.clone(), config.mute, rx);
    let mut app = App {
        session: Session::Starting(Box::new(startup)),
        last_screen: ScreenKind::Loading,
        last_pointer_layer: None,
        shown_cursor: ShellCursor::Default,
        last_lot_generation: (0, 0),
        window: None,
        surface: Rc::new(RefCell::new(None)),
        surface_size: Rc::new(Cell::new(None)),
        last_present_sig: Rc::new(Cell::new(None)),
        title_throttle: TitleThrottle::default(),
        redraw_pacer: RedrawPacer::new(None),
        scale: Rc::new(Cell::new(1)),
        cursor: None,
        last_cursor: None,
        drag: None,
        left_pressed: false,
        last_left_press: None,
        wake_clock: WakeClock::new(Instant::now()),
        dirty: true,
        photos: 0,
        reported: false,
        printed: 0,
        sound: Rc::new(RefCell::new(Sound::empty())),
        sound_feed: sound::Feed::default(),
        focus_filter: FocusFilter::default(),
        saves: config.saves,
        ctrl_or_cmd_held: false,
        shift_held: false,
        alt_held: false,
        key_downs: KeyDowns::default(),
        startup_error: None,
        pending_coop: config.coop,
    };
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    if let Some(err) = app.startup_error {
        return Err(err);
    }
    Ok(())
}

/// The name of `house`'s save in the saves file: its full path, so houses
/// of the same number in two neighborhoods keep apart.
fn slot(house: &std::path::Path) -> String {
    let path = std::fs::canonicalize(house).unwrap_or_else(|_| house.to_path_buf());
    path.to_string_lossy().into_owned()
}

/// Runs a headless still's ticks. A still has no neighborhood to travel
/// in, so a trip a script asks for (Generic Sims Call 17) is reported and
/// declined, and the lot plays on to the still's tick.
fn run_still(game: &mut Game, ticks: u32) -> u32 {
    let mut ran = 0;
    loop {
        ran += game.run(ticks - ran);
        // A trip asked for on the still's last tick is reported too.
        let Some(trip) = game.trip_request() else {
            break;
        };
        eprintln!(
            "sims-game: tick {ran}: a script asked to travel to house {} (caller {}); a headless still stays on the lot",
            trip.house, trip.caller
        );
        // Declining drops the request. Another needs a tick to ask for
        // it, so the loop ends when no tick runs.
        game.decline_trip();
        if ran == ticks {
            break;
        }
    }
    ran
}
