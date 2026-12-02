//! The step budget, wake clock, title throttle, redraw pacer and launch options.

use super::*;

#[test]
fn within_step_budget_allows_first_tick_and_stops_at_cap() {
    let budget = Duration::from_millis(8);
    assert!(within_step_budget(0, Duration::ZERO, budget));
    assert!(within_step_budget(0, Duration::from_millis(20), budget));
    assert!(within_step_budget(1, Duration::from_millis(7), budget));
    assert!(within_step_budget(3, Duration::from_micros(7_999), budget));
    assert!(!within_step_budget(1, Duration::from_millis(8), budget));
    assert!(!within_step_budget(4, Duration::from_millis(12), budget));
}

#[test]
fn wake_clock_preserves_presentation_time_across_capped_batches() {
    let t0 = Instant::now();
    let mut clock = WakeClock::new(t0);

    let w1_start = t0 + Duration::from_millis(16);
    let w1_end = w1_start + Duration::from_millis(2);
    assert_eq!(clock.elapsed_us(w1_start), (16_000, 16_000));
    clock.finish(w1_start, w1_end, false);

    let w2_start = w1_start + Duration::from_millis(16);
    let w2_end = w2_start + Duration::from_millis(9);
    assert_eq!(clock.elapsed_us(w2_start), (16_000, 16_000));
    clock.finish(w2_start, w2_end, true);

    let w3_start = w2_end + Duration::from_millis(5);
    assert_eq!(clock.elapsed_us(w3_start), (14_000, 5_000));
}

#[test]
fn title_throttle_rate_limits_running_and_flushes_state_transitions() {
    let mut throttle = TitleThrottle::default();
    let interval = Duration::from_millis(250);
    let t0 = Instant::now();

    assert_eq!(
        throttle.update(0, TitleState::Running, t0, interval),
        Some("sims-game: tick 0")
    );
    assert_eq!(
        throttle.update(
            5,
            TitleState::Running,
            t0 + Duration::from_millis(100),
            interval
        ),
        None
    );
    assert_eq!(
        throttle.update(
            9,
            TitleState::Running,
            t0 + Duration::from_millis(249),
            interval
        ),
        None
    );
    assert_eq!(
        throttle.update(
            10,
            TitleState::Running,
            t0 + Duration::from_millis(250),
            interval
        ),
        Some("sims-game: tick 10")
    );
    assert_eq!(
        throttle.update(
            10,
            TitleState::Running,
            t0 + Duration::from_millis(600),
            interval
        ),
        None
    );
    assert_eq!(
        throttle.update(
            11,
            TitleState::Running,
            t0 + Duration::from_millis(610),
            interval
        ),
        Some("sims-game: tick 11")
    );
    assert_eq!(
        throttle.update(
            11,
            TitleState::Paused,
            t0 + Duration::from_millis(611),
            interval
        ),
        Some("sims-game: tick 11, paused")
    );
    assert_eq!(
        throttle.update(
            12,
            TitleState::Paused,
            t0 + Duration::from_millis(650),
            interval
        ),
        None
    );
    assert_eq!(
        throttle.update(
            12,
            TitleState::Running,
            t0 + Duration::from_millis(660),
            interval
        ),
        Some("sims-game: tick 12")
    );
    assert_eq!(
        throttle.update(
            12,
            TitleState::Stopped,
            t0 + Duration::from_millis(661),
            interval
        ),
        Some("sims-game: tick 12, stopped")
    );
    assert_eq!(
        throttle.update(
            12,
            TitleState::Stopped,
            t0 + Duration::from_millis(1000),
            interval
        ),
        None
    );
}

#[test]
fn refresh_interval_handles_60hz_120hz_fallback_and_out_of_range() {
    assert_eq!(
        refresh_interval_from_millihertz(None),
        Duration::from_nanos(16_666_666)
    );
    assert_eq!(
        refresh_interval_from_millihertz(Some(60_000)),
        Duration::from_nanos(16_666_666)
    );
    assert_eq!(
        refresh_interval_from_millihertz(Some(120_000)),
        Duration::from_nanos(8_333_333)
    );
    // Zero / bogus OS values fall back safely to 60 Hz.
    assert_eq!(
        refresh_interval_from_millihertz(Some(0)),
        Duration::from_nanos(16_666_666)
    );
    assert_eq!(
        refresh_interval_from_millihertz(Some(5_000_000)),
        Duration::from_nanos(16_666_666)
    );
}

#[test]
fn redraw_pacer_caps_passive_to_60fps_and_unlocks_display_refresh_on_input() {
    let t0 = Instant::now();
    // 120 Hz ProMotion monitor.
    let mut pacer = RedrawPacer::new(Some(120_000));
    assert_eq!(pacer.display_interval(), Duration::from_nanos(8_333_333));

    // First dirty frame always presents immediately.
    assert!(pacer.should_request_redraw(t0, true, false));
    // Duplicate request while redraw is already in flight is suppressed.
    assert!(!pacer.should_request_redraw(t0 + Duration::from_millis(1), true, false));
    pacer.on_present(t0);

    // Passive sim-only tick at +9 ms is suppressed (60 FPS passive cap = 16.67 ms).
    let t_9ms = t0 + Duration::from_millis(9);
    assert!(!pacer.should_request_redraw(t_9ms, true, false));
    assert_eq!(
        pacer.next_redraw_deadline(t_9ms, true, false),
        Some(t0 + PASSIVE_FPS_INTERVAL)
    );
    // Passive sim-only tick at +17 ms is allowed.
    let t_17ms = t0 + Duration::from_millis(17);
    assert!(pacer.should_request_redraw(t_17ms, true, false));
    pacer.on_present(t_17ms);

    // User interaction switches immediately to 120 Hz (8.33 ms interval).
    let t_interact = t_17ms + Duration::from_millis(9);
    pacer.note_interaction(t_interact);
    assert!(pacer.should_request_redraw(t_interact, true, false));
    pacer.on_present(t_interact);

    // Still inside 250 ms hold: 5 ms is throttled, 9 ms is allowed.
    assert!(!pacer.should_request_redraw(t_interact + Duration::from_millis(5), true, false));
    let t_next = t_interact + Duration::from_millis(9);
    assert!(pacer.should_request_redraw(t_next, true, false));
    pacer.on_present(t_next);

    // After 250 ms hold expires without continuous interaction, returns to 60 FPS cap.
    let t_quiet = t_interact + INTERACTIVE_HOLD + Duration::from_millis(1);
    pacer.on_present(t_quiet);
    assert!(!pacer.should_request_redraw(t_quiet + Duration::from_millis(10), true, false));
    // Continuous interaction (e.g. Buy/Build cursor or drag) keeps 120 Hz active.
    assert!(pacer.should_request_redraw(t_quiet + Duration::from_millis(10), true, true));
}

#[test]
fn redraw_pacer_respects_low_refresh_display_and_monitor_changes() {
    let t0 = Instant::now();
    // 30 Hz display: even passive mode never exceeds 30 Hz (33.3 ms).
    let mut pacer = RedrawPacer::new(Some(30_000));
    assert!(pacer.should_request_redraw(t0, true, false));
    pacer.on_present(t0);
    assert!(!pacer.should_request_redraw(t0 + Duration::from_millis(20), true, false));
    assert!(pacer.should_request_redraw(t0 + Duration::from_millis(34), true, false));
    pacer.on_present(t0 + Duration::from_millis(34));

    // Moving window to a 120 Hz monitor updates display_interval cleanly.
    pacer.set_refresh_millihertz(Some(120_000));
    assert_eq!(pacer.display_interval(), Duration::from_nanos(8_333_333));
    pacer.request_immediate();
    assert!(pacer.should_request_redraw(t0 + Duration::from_millis(35), true, false));
}

#[test]
fn redraw_pacer_recovers_after_skipped_or_failed_redraw() {
    let t0 = Instant::now();
    let mut pacer = RedrawPacer::new(Some(60_000));

    // Request initial redraw; duplicate request while in flight is suppressed.
    assert!(pacer.should_request_redraw(t0, true, false));
    assert!(!pacer.should_request_redraw(t0 + Duration::from_millis(1), true, false));
    assert_eq!(pacer.next_redraw_deadline(t0, true, false), None);

    // Redraw event is consumed, then skipped (e.g. minimized / zero size):
    // once resized back to drawable, a fresh request succeeds immediately.
    pacer.on_redraw_consumed();
    assert!(pacer.should_request_redraw(t0 + Duration::from_millis(2), true, false));
    pacer.on_present(t0 + Duration::from_millis(2));

    // A surface resize / buffer / present failure clears `redraw_requested`
    // AND paces retries separately so failed attempts cannot busy-spin.
    let t_fail = t0 + Duration::from_millis(20);
    assert!(pacer.should_request_redraw(t_fail, true, false));
    pacer.on_redraw_consumed();
    pacer.on_redraw_failed(t_fail);
    assert!(!pacer.should_request_redraw(t_fail + Duration::from_millis(1), true, false));
    assert_eq!(
        pacer.next_redraw_deadline(t_fail + Duration::from_millis(1), true, false),
        Some(t_fail + PASSIVE_FPS_INTERVAL)
    );
    // Once backoff elapses (or resize calls `request_immediate`), retry succeeds.
    assert!(pacer.should_request_redraw(t_fail + Duration::from_millis(17), true, false));
    pacer.on_present(t_fail + Duration::from_millis(17));
    // Even while in failure backoff, `request_immediate` (e.g. on Resize) wakes immediately.
    let t_fail2 = t_fail + Duration::from_millis(40);
    assert!(pacer.should_request_redraw(t_fail2, true, false));
    pacer.on_redraw_failed(t_fail2);
    pacer.request_immediate();
    assert!(pacer.should_request_redraw(t_fail2 + Duration::from_millis(1), true, false));
}

#[test]
fn cli_defaults_to_neighborhood_while_keeping_house_and_png_backwards_compatible() {
    let env = Some(PathBuf::from("/sims"));

    // Default with no house arg -> Neighborhood shell in graceful play mode, debug off.
    let cfg = parse_launch_args(Vec::<OsString>::new(), env.clone()).unwrap();
    assert_eq!(cfg.install, PathBuf::from("/sims"));
    assert!(cfg.house.is_none());
    assert!(cfg.still.is_none());
    assert!(
        cfg.play,
        "interactive Neighborhood mode defaults to play mode"
    );
    assert!(!cfg.debug, "--debug defaults to false");

    // Explicit --neighborhood --strict --debug -> strict halt mode + debug banners.
    let cfg = parse_launch_args(
        [
            OsString::from("--neighborhood"),
            OsString::from("--strict"),
            OsString::from("--debug"),
        ],
        env.clone(),
    )
    .unwrap();
    assert!(cfg.house.is_none());
    assert!(!cfg.play, "--strict disables play mode");
    assert!(cfg.debug, "--debug enables diagnostic banner mode");

    // Explicit <install> <house> -> direct interactive house launch defaults to play mode.
    let cfg = parse_launch_args(
        [
            OsString::from("/sims"),
            OsString::from("/sims/UserData/Houses/House05.iff"),
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        cfg.house,
        Some(PathBuf::from("/sims/UserData/Houses/House05.iff"))
    );
    assert!(
        cfg.play,
        "interactive direct house launch defaults to play mode"
    );
    assert!(!cfg.debug);

    // Explicit --play remains accepted for backwards compatibility.
    let cfg = parse_launch_args(
        [
            OsString::from("/sims"),
            OsString::from("/sims/UserData/Houses/House05.iff"),
            OsString::from("--play"),
        ],
        None,
    )
    .unwrap();
    assert!(cfg.play);

    // --play and --strict together are rejected.
    assert!(
        parse_launch_args(
            [OsString::from("--play"), OsString::from("--strict")],
            env.clone(),
        )
        .is_err()
    );

    // --png without house -> defaults to Goth house with answers = [3] and strict mode.
    let cfg = parse_launch_args(
        [OsString::from("--png"), OsString::from("out.png")],
        env.clone(),
    )
    .unwrap();
    assert_eq!(cfg.house, Some(goth_house(std::path::Path::new("/sims"))));
    assert_eq!(cfg.answers, vec![3]);
    assert!(cfg.still.is_some());
    assert!(!cfg.play, "headless --png defaults to strict mode");
    assert!(!cfg.debug);

    // --png --play explicitly opts into play mode for still capture.
    let cfg = parse_launch_args(
        [
            OsString::from("--png"),
            OsString::from("out.png"),
            OsString::from("--play"),
        ],
        env.clone(),
    )
    .unwrap();
    assert!(cfg.play);
}

#[test]
fn cli_parses_coop_host_join_and_rejects_invalid_combinations() {
    let env = Some(PathBuf::from("/sims"));

    let host_cfg = parse_launch_args(
        [
            OsString::from("--host"),
            OsString::from("--player-name"),
            OsString::from("Alice"),
            OsString::from("--coop-loopback"),
        ],
        env.clone(),
    )
    .unwrap();
    assert!(host_cfg.coop.host);
    assert!(host_cfg.coop.join.is_none());
    assert_eq!(host_cfg.coop.player_name.as_deref(), Some("Alice"));
    assert!(host_cfg.coop.loopback);

    // Generate a real canonical simscoop1... invite ticket via loopback IrohBridge.
    let mut bridge =
        sims_game::coop::IrohBridge::bind_blocking(sims_net::IrohConfig::Loopback).unwrap();
    let ticket = bridge.invite_ticket_string().to_owned();
    bridge.shutdown();
    let join_cfg = parse_launch_args(
        [
            OsString::from("--join"),
            OsString::from(&ticket),
            OsString::from("--player-name"),
            OsString::from("Bob"),
        ],
        env.clone(),
    )
    .unwrap();
    assert!(!join_cfg.coop.host);
    assert_eq!(join_cfg.coop.join.as_deref(), Some(ticket.as_str()));
    assert_eq!(join_cfg.coop.player_name.as_deref(), Some("Bob"));

    // Invalid ticket fails immediately.
    assert!(
        parse_launch_args(
            [OsString::from("--join"), OsString::from("not-a-ticket")],
            env.clone(),
        )
        .is_err()
    );
    // --host + --join rejected.
    assert!(
        parse_launch_args(
            [
                OsString::from("--host"),
                OsString::from("--join"),
                OsString::from(&ticket),
            ],
            env.clone(),
        )
        .is_err()
    );
    // --png + --host rejected.
    assert!(
        parse_launch_args(
            [
                OsString::from("--png"),
                OsString::from("out.png"),
                OsString::from("--host"),
            ],
            env,
        )
        .is_err()
    );
}

#[test]
fn cli_supports_open_pack_flag_and_automatic_standalone_fallback() {
    // Explicit `--open-pack` discovers workspace open-pack/ even when SIMS_INSTALL is set.
    let cfg = parse_launch_args(
        [OsString::from("--open-pack")],
        Some(PathBuf::from("/sims")),
    )
    .unwrap();
    assert!(cfg.open_pack.is_some());
    assert!(cfg.house.is_none());
    assert!(cfg.play);

    // Explicit `--open-pack <dir> --png out.png --ticks 5`.
    let cfg = parse_launch_args(
        [
            OsString::from("--open-pack"),
            OsString::from("custom-pack"),
            OsString::from("--png"),
            OsString::from("out.png"),
            OsString::from("--ticks"),
            OsString::from("5"),
        ],
        None,
    )
    .unwrap();
    assert_eq!(cfg.open_pack, Some(PathBuf::from("custom-pack")));
    assert_eq!(cfg.still.as_ref().map(|s| s.ticks), Some(5));
    assert!(
        !cfg.play,
        "headless --open-pack --png defaults to strict mode"
    );

    // Automatic fallback when neither <install> nor SIMS_INSTALL is given.
    let cfg = parse_launch_args(Vec::<OsString>::new(), None).unwrap();
    assert!(cfg.open_pack.is_some());
    assert!(cfg.play);

    // Automatic fallback with `--png` and no SIMS_INSTALL.
    let cfg =
        parse_launch_args([OsString::from("--png"), OsString::from("shot.png")], None).unwrap();
    assert!(cfg.open_pack.is_some());
    assert!(cfg.still.is_some());

    // --open-pack + --neighborhood or --host is rejected.
    assert!(
        parse_launch_args(
            [
                OsString::from("--open-pack"),
                OsString::from("--neighborhood"),
            ],
            None,
        )
        .is_err()
    );
    assert!(
        parse_launch_args(
            [OsString::from("--open-pack"), OsString::from("--host")],
            None,
        )
        .is_err()
    );
}
