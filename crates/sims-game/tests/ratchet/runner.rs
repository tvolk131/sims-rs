//! Running the scenes: opening the house, setting the panel and the pointer, and drawing and
//! comparing each frame.

use super::*;

/// Opens or closes the panel's strip (the live mode's needs and the
/// like) with the mode's own button, as the player does, to match the
/// screenshot.
fn set_strip(game: &mut Game, open: bool) -> Result<(), String> {
    for _ in 0..2 {
        game.render();
        let items = game.panel();
        if items.iter().any(|i| matches!(i.kind, Kind::Stretched(_))) == open {
            return Ok(());
        }
        let toggle = items
            .iter()
            .find(|i| i.command == Some(Command::TogglePanel))
            .ok_or("the panel has no button that opens or closes its strip")?
            .rect;
        game.press([toggle.x + toggle.width / 2, toggle.y + toggle.height / 2]);
    }
    Err(format!(
        "the strip does not {}",
        if open { "open" } else { "close" }
    ))
}

/// Opens the live-mode panel `panel` with its own button, as the player
/// does, if it is not the one shown.
pub(super) fn set_panel(game: &mut Game, panel: Option<LivePanel>) -> Result<(), String> {
    let Some(panel) = panel else {
        return Ok(());
    };
    if game.live_panel() != Some(panel) {
        game.render();
        let button = game
            .panel()
            .iter()
            .find(|i| i.command == Some(Command::OpenPanel(panel)))
            .ok_or(format!("the panel has no button that opens {panel:?}"))?
            .rect;
        game.press([button.x + button.width / 2, button.y + button.height / 2]);
    }
    if game.live_panel() != Some(panel) {
        return Err(format!("the {panel:?} panel does not open"));
    }
    Ok(())
}

/// Moves the pointer along `points`, as the original's did before its
/// screenshot, so the cutaway holds the rooms it passed over. A point on
/// the lot must have no object under it: reaching one lists the selected
/// Sim's pie menu on it, which changes the lot. So no menu may be listed
/// at any step: checked after each move (which follows the pointer on the
/// last frame) and after each frame drawn with the cutaway the move left
/// (which follows it again, and may expose an object there).
fn move_pointer(game: &mut Game, points: &[[i32; 2]]) -> Result<(), String> {
    let listed = |game: &Game, step: &str| match game.listed() {
        Some(listed) => Err(format!("{step} lists a pie menu {listed:?}")),
        None => Ok(()),
    };
    if points.is_empty() {
        return Ok(());
    }
    game.render();
    listed(game, "the frame before the pointer's path")?;
    for &point in points {
        if !game.over_panel(point)
            && let Some(object) = game.under(point)
        {
            return Err(format!(
                "the pointer's point {point:?} is on object {object}, which would list a pie menu"
            ));
        }
        game.hover(point);
        listed(game, &format!("the move to {point:?}"))?;
        game.render();
        listed(game, &format!("the frame after the move to {point:?}"))?;
    }
    Ok(())
}

/// Presses the selected person's family portrait at `point`, as the
/// player did, so its tip balloon opens at the next frame (on a static
/// frame, at once). The press on the selected person's portrait centres
/// the camera on them; the scene's `camera` is put back, as the original
/// had it when the screenshot was taken.
fn press_portrait(game: &mut Game, point: [i32; 2], camera: Camera) -> Result<(), String> {
    game.render();
    let (person, _) = sims_ui::hud::portrait_at(game.panel(), point)
        .ok_or(format!("no family portrait is at {point:?}"))?;
    if game.local_selected_sim() != Some(person) {
        return Err(format!(
            "the portrait at {point:?} is person {person}'s, who is not selected: the press would select them"
        ));
    }
    game.hover(point);
    let _ = game.press(point);
    let _ = game.release(point);
    // A still frame runs no clock, so the tip's timer is taken as run out.
    game.portrait_tip_now();
    game.view.camera = camera;
    Ok(())
}

/// Opens the selected Sim's pie menu on the object under `point`, as the
/// player's press there does (it lists the menu on the lot).
fn open_pie(game: &mut Game, point: [i32; 2]) -> Result<(), String> {
    game.render();
    let object = game
        .under(point)
        .ok_or(format!("nothing is under the pie's press at {point:?}"))?;
    game.press(point);
    if game.menu().is_none() {
        return Err(format!(
            "object {object}'s pie menu does not open at {point:?}"
        ));
    }
    Ok(())
}

/// Opens a fresh Goth house at the ratchet's frame size.
fn open_goth(install: &Path) -> Result<Game, String> {
    let mut game = Game::open(&Options {
        house: goth_house(install),
        install: install.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .map_err(|e| format!("the Goth house does not open: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    Ok(game)
}

fn open_unrecorded_house(install: &Path, house: i16) -> Result<Game, String> {
    let mut game = Game::open(&Options {
        house: install.join(format!("UserData/Houses/House{house:02}.iff")),
        install: install.to_path_buf(),
        answers: vec![3],
        play: false,
        frames: Frames::default(),
    })
    .map_err(|e| format!("house {house} does not open: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    Ok(game)
}

/// Runs the lot on to `tick`, answering each dialog with its first
/// button. The system's clock moves [`CAPTURE_UPDATE_MS`] an update, so
/// what runs on it (the picture-in-picture window's timer) runs out as
/// it did in the capture.
fn run_to(game: &mut Game, tick: u32) -> Result<(), String> {
    while game.lot().ticks() < tick {
        let before = game.lot().ticks();
        let ran = game.run(1);
        let moved = u64::from(game.lot().ticks().saturating_sub(before));
        game.set_system_clock_ms(game.system_clock_ms() + moved * CAPTURE_UPDATE_MS);
        if ran < 1 {
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
            let caller = game
                .asking()
                .ok_or(format!("the lot stopped short of {tick}"))?
                .shown
                .object;
            game.answer(caller, 0);
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
        }
    }
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    Ok(())
}

/// Runs `ticks` partial scheduler passes while the game is paused
/// (`0x46d553`), answering any dialog with its first button and verifying
/// that the lot stays paused with its clock standing still.
fn run_paused(game: &mut Game, ticks: u32) -> Result<(), String> {
    if ticks == 0 {
        return Ok(());
    }
    if !game.paused() {
        return Err("run_paused called while unpaused".into());
    }
    let world_ticks_before = game.lot().world().ticks;
    let target = game
        .lot()
        .ticks()
        .checked_add(ticks)
        .ok_or("paused tick count overflow")?;
    while game.lot().ticks() < target {
        let left = target - game.lot().ticks();
        if game.run(left) < left {
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
            let caller = game
                .asking()
                .ok_or(format!("the lot stopped short of {ticks} paused ticks"))?
                .shown
                .object;
            game.answer(caller, 0);
            if let Some(stop) = game.stopped() {
                return Err(stop.to_string());
            }
        }
        if !game.paused() {
            return Err("the lot unpaused during paused_ticks".into());
        }
        if game.lot().world().ticks != world_ticks_before {
            return Err(format!(
                "the lot clock moved during paused_ticks ({world_ticks_before} -> {})",
                game.lot().world().ticks
            ));
        }
    }
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    Ok(())
}

pub(super) fn run(config: &Config) -> Result<(), Vec<String>> {
    let fail = |e: String| vec![e];
    let Manifest {
        path,
        read,
        text,
        scenes,
    } = &config.manifest;
    let diff = config
        .diff
        .as_deref()
        .map(DiffOut::create)
        .transpose()
        .map_err(fail)?;
    if let Some(diff) = &diff {
        println!("ratchet: difference images in {:?}", diff.dir);
    }

    // Every reference first: a changed screenshot stops the run.
    let corpus = &config.references;
    let mut originals = Vec::new();
    for scene in scenes {
        let name = &scene.name;
        let file = config.references.join(&scene.file);
        // With links resolved, the file is still in the folder.
        let real = file
            .canonicalize()
            .map_err(|e| fail(format!("{name}: {file:?}: {e}")))?;
        if real.parent() != Some(corpus.as_path()) {
            return Err(fail(format!(
                "{name}: {file:?} resolves to {real:?}, outside SIMS_RATCHET {corpus:?}"
            )));
        }
        let bytes = std::fs::read(&file).map_err(|e| fail(format!("{name}: {file:?}: {e}")))?;
        let got = sha256(&bytes);
        if got != scene.original_sha256 {
            return Err(fail(format!(
                "{name}: {file:?} has SHA-256 {got}, not the manifest's {}: the references \
                 are frozen",
                scene.original_sha256
            )));
        }
        originals.push(read_ppm(&bytes).map_err(|e| fail(format!("{name}: {e}")))?);
    }

    let install = &config.install;
    let mut game = open_goth(install).map_err(fail)?;
    let initial_camera = game.view.camera;
    let initial_panel = game.live_panel();
    // Every unrecorded scene renders on an isolated branch restored from the
    // clean unpaused `game` at `scene.tick`, so neither pause/rotation
    // animator refreshes nor earlier scene camera/UI changes can leak into
    // later scenes. Distinct `(tick, paused_ticks, level)` snapshots cache
    // their paused-pass world to avoid re-running thousands of paused passes.
    let mut unrecorded_branch: Option<Game> = None;
    let mut paused_saved: Option<(u32, u32, i32, u8, sims_vm::boot::save::Saved)> = None;

    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut order: Vec<usize> = (0..scenes.len()).collect();
    // The Goth house's scenes first, then each recording's, in tick order.
    order.sort_by_key(|&i| (scenes[i].recording, scenes[i].tick, scenes[i].paused_ticks));
    // A replay runs to its last scene: it must be on the recording's last
    // leg, and each check, answer and special panel on that leg must come
    // by then, or it would be skipped. A scene on a leg that leaves must
    // come by the update that asks for the trip.
    for (index, recording) in RECORDINGS.iter().enumerate() {
        for scene in scenes {
            let Some((_, leg)) = scene.recording.filter(|r| r.0 == index) else {
                continue;
            };
            let leg = &recording.legs[leg];
            // Past the trip request the replay steps the lot itself, not
            // through the game, whose refresh of the people and the lot's
            // shape a frame draws from.
            if leg.asks_trip_at.is_some_and(|asks| scene.tick > asks) {
                return Err(fail(format!(
                    "{}: update {} of house {} comes after the lot asks for its trip",
                    scene.name, scene.tick, leg.house
                )));
            }
            // The next leg starts from the lot as it stood at that update.
            if leg.leaves_after.is_some_and(|leaves| scene.tick > leaves) {
                return Err(fail(format!(
                    "{}: update {} of house {} comes after the update it leaves after",
                    scene.name, scene.tick, leg.house
                )));
            }
        }
        let last = scenes
            .iter()
            .filter_map(|s| s.recording.filter(|r| r.0 == index).map(|r| (r.1, s.tick)))
            .max();
        {
            let Some((leg, tick)) = last else {
                return Err(fail(format!(
                    "recording {}: no scene replays it, so none of its legs would run",
                    recording.name
                )));
            };
            if leg + 1 != recording.legs.len() {
                return Err(fail(format!(
                    "recording {}: no scene is on its last leg, so the legs after house {} \
                     would not run",
                    recording.name, recording.legs[leg].house
                )));
            }
            let leg = &recording.legs[leg];
            if let Some((at, _, _)) = leg.panels.iter().find(|(at, _, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s special panel at update {at} comes after its \
                     last scene (update {tick}), so it would not be checked",
                    recording.name, leg.house
                )));
            }
            if let Some((at, _)) = leg.checks.iter().find(|(at, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s check at update {at} comes after its last scene \
                     (update {tick}), so it would not run",
                    recording.name, leg.house
                )));
            }
            if let Some((at, _)) = leg.inputs.iter().find(|(at, _)| *at > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s input at update {at} comes after its last scene \
                     (update {tick}), so it would not run",
                    recording.name, leg.house
                )));
            }
            if let Some(reply) = leg.answers.iter().find(|reply| reply.update > tick) {
                return Err(fail(format!(
                    "recording {}: house {}'s answer at update {} comes after its last scene \
                     (update {tick}), so it would not be checked",
                    recording.name, leg.house, reply.update
                )));
            }
        }
    }
    let mut replay: Option<Replay> = None;
    // The strip as the replay had it before the last scene moved it: it
    // goes back before the replay runs on, as the interface's passes read
    // it (the needs bars draw only while it is open).
    let mut strip_back: Option<bool> = None;
    let mut failures = Vec::new();
    println!(
        "ratchet: {:<24} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "scene", "frame", "surface", "objects", "people", "panel"
    );
    for i in order {
        let scene = &scenes[i];
        let name = &scene.name;
        let starting = config.new.contains(name);
        let (active_game, canvas) = if let Some((index, leg)) = scene.recording {
            if replay.as_ref().is_none_or(|r| r.index != index) {
                // The last replay's folder goes before the next is made.
                drop(replay.take());
                strip_back = None;
                replay = Some(
                    Replay::open(install, corpus, index)
                        .map_err(|e| fail(format!("{name}: {e}")))?,
                );
            }
            let replay = replay.as_mut().expect("the replay");
            if let Some(open) = strip_back.take()
                && replay.game.panel_expanded() != open
            {
                // A still frame finds the strip's button; the view is put
                // back as the scene's own frame puts it back.
                let game = &mut replay.game;
                let (rotation, centre) = (game.lot().view_rotation(), game.lot().view_centre());
                set_strip(game, open).map_err(|e| fail(format!("{name}: {e}")))?;
                game.lot_mut().set_view_rotation(rotation);
                game.lot_mut().set_view_centre(centre);
            }
            replay
                .run_to(leg, scene.tick)
                .map_err(|e| fail(format!("{name}: {e}")))?;
            let held = &RECORDINGS[index].legs[leg];
            let game = &mut replay.game;
            let got = streams_of(game);
            if let Some(want) = scene
                .streams
                .filter(|&want| !held.holds(scene.tick, got, want))
            {
                return Err(fail(format!(
                    "{name}: the replay left tick and streams {got:?} at update {}, not the \
                     recording's {want:?}",
                    scene.tick
                )));
            }
            // The recording's input pauses the game; the scene says so too.
            if game.paused() != scene.paused {
                return Err(fail(format!(
                    "{name}: the recording is {}paused at update {}",
                    if game.paused() { "" } else { "not " },
                    scene.tick
                )));
            }
            // The camera and the strip move the view's rotation and centre,
            // which the simulation reads. Put them back after the frame, so
            // the replay goes on as recorded whatever this scene looked at.
            let (rotation, centre) = (game.lot().view_rotation(), game.lot().view_centre());
            game.view.camera = scene.camera;
            let strip = game.panel_expanded();
            set_strip(game, scene.strip).map_err(|e| fail(format!("{name}: {e}")))?;
            // The panel's buttons run the live panel's update (the Needs
            // button samples the needs), so a replay's scene shows the
            // panel the recording opened ([`Input::Panel`]), pressing
            // nothing.
            if let Some(want) = scene.panel
                && game.live_panel() != Some(want)
            {
                return Err(fail(format!(
                    "{name}: the scene shows the {want:?} panel, and the recording has the {:?} \
                     panel open at update {}: add the recording's press (`Input::Panel`)",
                    game.live_panel(),
                    scene.tick
                )));
            }
            move_pointer(game, &scene.pointer).map_err(|e| fail(format!("{name}: {e}")))?;
            if let Some(point) = scene.tip {
                press_portrait(game, point, scene.camera)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
            }
            if let Some(point) = scene.pie {
                open_pie(game, point).map_err(|e| fail(format!("{name}: {e}")))?;
            }
            game.render();
            let canvas = game.canvas().clone();
            // The pie menu was opened for the frame only: the recording's
            // stayed open longer, and no entry was picked from it.
            if scene.pie.is_some() {
                game.close_menu();
            }
            // What the scene changed for its frame goes back, so a later
            // scene does not depend on which scenes came before it: the
            // pointer, which would list a pie menu at the next frame if it
            // rested on an object. The strip goes back before the replay
            // goes on (`strip_back`): its state is read with the frame's
            // classes below.
            game.leave();
            strip_back = Some(strip);
            game.leave();
            game.lot_mut().set_view_rotation(rotation);
            game.lot_mut().set_view_centre(centre);
            // Opening the pie menu runs its entries' checks on the lot;
            // none of what the scene did may move the tick or a stream,
            // which the later checks would then measure.
            let after = streams_of(game);
            if after != got {
                return Err(fail(format!(
                    "{name}: the scene's frame moved the tick and streams from {got:?} to {after:?}"
                )));
            }
            (&*game, canvas)
        } else {
            run_to(&mut game, scene.tick).map_err(|e| fail(format!("{name}: {e}")))?;
            let branch = match unrecorded_branch.as_mut() {
                Some(branch) => branch,
                None => unrecorded_branch
                    .insert(open_unrecorded_house(install, game.lot().lot_id()).map_err(fail)?),
            };
            if scene.paused_ticks == 0 {
                let saved = game.save().map_err(|e| fail(format!("{name}: {e}")))?;
                branch
                    .restore(saved)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
                branch.view.camera = initial_camera;
                branch.view.camera.level = scene.camera.level;
                branch.view.camera.rotation = scene.pre_rotation;
                branch.lot_mut().set_view_rotation(scene.pre_rotation);
                // The restore wrote global 2 from the camera the branch had;
                // write it again from the camera it now has, as a load would.
                branch.sync_zoom_global();
                if scene.paused {
                    branch.toggle_pause();
                }
            } else {
                let saved = match &paused_saved {
                    Some((tick, paused_ticks, level, pre_rotation, saved))
                        if *tick == scene.tick
                            && *paused_ticks == scene.paused_ticks
                            && *level == scene.camera.level
                            && *pre_rotation == scene.pre_rotation =>
                    {
                        saved.clone()
                    }
                    _ => {
                        let base = game.save().map_err(|e| fail(format!("{name}: {e}")))?;
                        branch
                            .restore(base)
                            .map_err(|e| fail(format!("{name}: {e}")))?;
                        branch.view.camera = initial_camera;
                        branch.view.camera.level = scene.camera.level;
                        branch.view.camera.rotation = scene.pre_rotation;
                        branch.lot_mut().set_view_rotation(scene.pre_rotation);
                        // The restore wrote global 2 from the camera the branch had;
                        // write it again from the camera it now has, as a load would.
                        branch.sync_zoom_global();
                        branch.toggle_pause();
                        run_paused(branch, scene.paused_ticks)
                            .map_err(|e| fail(format!("{name}: {e}")))?;
                        let after = branch.save().map_err(|e| fail(format!("{name}: {e}")))?;
                        paused_saved = Some((
                            scene.tick,
                            scene.paused_ticks,
                            scene.camera.level,
                            scene.pre_rotation,
                            after.clone(),
                        ));
                        after
                    }
                };
                branch
                    .restore(saved)
                    .map_err(|e| fail(format!("{name}: {e}")))?;
                branch.view.camera = initial_camera;
                branch.view.camera.level = scene.camera.level;
                branch.view.camera.rotation = scene.pre_rotation;
                branch.lot_mut().set_view_rotation(scene.pre_rotation);
                // The restore wrote global 2 from the camera the branch had;
                // write it again from the camera it now has, as a load would.
                branch.sync_zoom_global();
            }
            for step in 0..4 {
                if branch.view.camera.rotation == scene.camera.rotation {
                    break;
                }
                let before = branch.view.camera.rotation;
                branch.apply(sims_game::view::Move::Rotate(true));
                if branch.view.camera.rotation == before {
                    return Err(fail(format!(
                        "{name}: Move::Rotate(true) did not advance camera rotation from \
                         {before} (target {}, step {step})",
                        scene.camera.rotation
                    )));
                }
            }
            if branch.view.camera.rotation != scene.camera.rotation {
                return Err(fail(format!(
                    "{name}: camera rotation {} did not reach target {}",
                    branch.view.camera.rotation, scene.camera.rotation
                )));
            }
            branch.view.camera = scene.camera;
            branch.sync_zoom_global();
            // Restore the baseline panel tab while `restore()`'s strip is
            // expanded so an earlier unrecorded scene's `panel` cannot leak
            // into a later scene whose manifest omits `panel`.
            set_panel(branch, initial_panel).map_err(|e| fail(format!("{name}: {e}")))?;
            set_strip(branch, scene.strip).map_err(|e| fail(format!("{name}: {e}")))?;
            set_panel(branch, scene.panel).map_err(|e| fail(format!("{name}: {e}")))?;
            branch.render();
            let canvas = branch.canvas().clone();
            (&*branch, canvas)
        };
        let mut image = diff.as_ref().map(|_| Canvas::new(WIDTH, HEIGHT, [0, 0, 0]));
        let shares = compare(
            active_game,
            &canvas,
            &originals[i],
            &scene.leave_out,
            image.as_mut(),
        );
        if let (Some(diff), Some(image)) = (&diff, &image) {
            for (file, picture) in [
                (format!("{name}.png"), image),
                (format!("{name}-ours.png"), &canvas),
            ] {
                if let Err(e) = diff.write(&file, &sims_render::png::encode(picture)) {
                    failures.push(format!("{name}: {e}"));
                }
            }
        }
        // A class with no pixels in the frame shows as `-` and keeps no
        // floor: there is nothing to match.
        let row: Vec<String> = CLASSES
            .iter()
            .map(|c| match shares[c] {
                (_, 0) => format!("{:>8}", "-"),
                share => format!("{:>7}%", shown(share_of(share))),
            })
            .collect();
        println!("ratchet: {name:<24} {}", row.join(" "));

        if shares["frame"].1 == 0 {
            failures.push(format!("{name}: every pixel is left out"));
            continue;
        }
        let ours = sha256(&canvas.color_rgb().concat());
        if ours != scene.ours_sha256 {
            if config.update || starting {
                lines[scene.ours_line] = format!("ours = {ours}");
            } else {
                failures.push(format!(
                    "{name}: our frame's SHA-256 is {ours}, not the pinned {}: re-pin it \
                     (SIMS_RATCHET_UPDATE=1) and give the new shares in the PR",
                    scene.ours_sha256
                ));
            }
        }
        if scene.new && !starting {
            failures.push(format!(
                "{name} has no floors yet: set them with SIMS_RATCHET_NEW={name}"
            ));
            continue;
        }
        let mut floors = Vec::new();
        for c in CLASSES {
            let floor = scene.floors.get(c).copied();
            if shares[c].1 == 0 {
                // The frame lost what the floor was kept for.
                if let Some(floor) = floor {
                    failures.push(format!(
                        "{name}: {c} has no pixels, but it has a floor of {}%: remove the \
                         floor by hand, with the reason in the PR",
                        shown(floor)
                    ));
                }
                continue;
            }
            let share = share_of(shares[c]);
            let kept = match floor {
                _ if starting => share,
                Some(floor) if share < floor => {
                    failures.push(format!(
                        "{name}: {c} matches {}%, below its floor {}%",
                        shown(share),
                        shown(floor)
                    ));
                    floor
                }
                Some(floor) if config.update => floor.max(share),
                Some(floor) => floor,
                None => {
                    failures.push(format!(
                        "{name}: {c} matches {}% and has no floor: an existing scene's floors \
                         are kept by hand; only SIMS_RATCHET_NEW sets a new scene's",
                        shown(share)
                    ));
                    continue;
                }
            };
            floors.push(format!("{c} {}", shown(kept)));
        }
        if config.update || starting {
            lines[scene.floors_line] = format!("floors = {}", floors.join(" "));
        }
    }
    let writes = config.update || !config.new.is_empty();
    // A run that failed writes nothing: it must not re-pin a frame that
    // fails, or keep a floor it could not meet.
    if writes && failures.is_empty() {
        let text = lines.join("\n") + "\n";
        replace_manifest(path, read, &text).map_err(fail)?;
        println!("ratchet: wrote {path:?}");
    } else if writes {
        println!("ratchet: wrote nothing: the run failed");
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}
