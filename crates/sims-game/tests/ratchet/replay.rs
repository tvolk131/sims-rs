//! Replaying a recording up to a scene's tick, in a temporary folder.

use super::*;

/// A folder removed when this is dropped, on an error or a panic too.
pub(super) struct TempDir(pub(super) PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl TempDir {
    /// A new folder under the system's temporary folder.
    pub(super) fn new() -> Result<TempDir, String> {
        let mut n = 0;
        loop {
            let dir =
                std::env::temp_dir().join(format!("ratchet-replay-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(TempDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(format!("{dir:?}: {e}")),
            }
        }
    }
}

/// Unpacks a plain ustar archive (directories and regular files) under
/// `into`, refusing a member that would land outside it.
pub(super) fn untar(bytes: &[u8], into: &Path) -> Result<(), String> {
    let field = |block: &[u8], at: usize, len: usize| -> Result<String, String> {
        let raw = &block[at..at + len];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(len);
        String::from_utf8(raw[..end].to_vec()).map_err(|e| format!("archive: {e}"))
    };
    let mut at = 0;
    while at + 512 <= bytes.len() {
        let block = &bytes[at..at + 512];
        if block.iter().all(|&b| b == 0) {
            // The end: two zero blocks, and nothing but zeros after them.
            let rest = &bytes[at..];
            if rest.len() < 1024 || rest.iter().any(|&b| b != 0) {
                return Err("the archive's end is not two zero blocks and zero padding".into());
            }
            return Ok(());
        }
        let name = field(block, 0, 100)?;
        let prefix = field(block, 345, 155)?;
        let path = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let relative = Path::new(&path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(format!(
                "archive member {path:?} is not a plain relative path"
            ));
        }
        let size = usize::from_str_radix(field(block, 124, 12)?.trim(), 8)
            .map_err(|e| format!("archive member {path:?}: size: {e}"))?;
        let body = at + 512;
        let past = || format!("archive member {path:?} runs past the end");
        let end = body.checked_add(size).ok_or_else(past)?;
        let padded = size
            .div_ceil(512)
            .checked_mul(512)
            .and_then(|padded| body.checked_add(padded))
            .filter(|&padded| padded <= bytes.len())
            .ok_or_else(past)?;
        let data = bytes.get(body..end).ok_or_else(past)?;
        let target = into.join(relative);
        let made = |r: std::io::Result<()>| r.map_err(|e| format!("{target:?}: {e}"));
        match block[156] {
            b'5' => made(std::fs::create_dir_all(&target))?,
            b'0' | 0 => {
                if let Some(parent) = target.parent() {
                    made(std::fs::create_dir_all(parent))?;
                }
                made(std::fs::write(&target, data))?;
            }
            other => {
                return Err(format!(
                    "archive member {path:?} of type {other} is not handled"
                ));
            }
        }
        at = padded;
    }
    Err("the archive has no end".into())
}

/// A recording, replayed in a neighborhood store of its own, in a folder
/// removed when this is dropped.
pub(super) struct Replay {
    pub(super) index: usize,
    /// The leg `game` runs (its index in the recording's legs).
    leg: usize,
    /// How many of the leg's answers have been given.
    answered: usize,
    /// How many of the leg's special panels have been answered.
    panelled: usize,
    /// Whether the leg's trip request has been seen (and its update
    /// checked).
    asked_trip: bool,
    /// The leg's last pie listing, and the action the last highlight of
    /// one of its entries left, which a `Pick` chooses from.
    pie: Pie,
    /// The system's millisecond count the interface's frames are run at
    /// ([`Game::interface_draw`]), the update after which the leg's last one
    /// ran, and whether the current pass's `0x604ae6` → `0x4ce390` update
    /// ([`Game::interface_update`]) has already run before its lot updates.
    interface_ms: u64,
    framed: Option<u32>,
    pass_updated: bool,
    /// Whether the recording's pie menu is open ([`Input::Menu`]).
    menu: bool,
    // Declared before the store and the folder, so the game drops first.
    pub(super) game: Game,
    install: PathBuf,
    /// The trip under way: from the departure to the trip home. A house
    /// opened from the neighborhood view is reached by none.
    session: Option<sims_vm::travel::TravelSession>,
    store: NeighborhoodStore,
    dir: TempDir,
}

impl Replay {
    pub(super) fn open(install: &Path, references: &Path, index: usize) -> Result<Replay, String> {
        let recording = &RECORDINGS[index];
        let destination = recording.legs[0].house;
        let file = references.join(recording.archive);
        let bytes = std::fs::read(&file).map_err(|e| format!("{file:?}: {e}"))?;
        let got = sha256(&bytes);
        if got != recording.archive_sha256 {
            return Err(format!(
                "{file:?} has SHA-256 {got}, not {}: the recording is frozen",
                recording.archive_sha256
            ));
        }
        let dir = TempDir::new()?;
        untar(&bytes, &dir.0)?;
        let store = NeighborhoodStore::open(&dir.0.join("store.redb"))
            .map_err(|e| format!("the replay's store does not open: {e}"))?;
        store
            .import_directory(NEIGHBORHOOD, &dir.0.join("UserData"), 0xff)
            .map_err(|e| format!("the recording's neighborhood does not import: {e}"))?;
        let mut home = sims_vm::lifecycle::enter_lot(
            install,
            &store,
            NEIGHBORHOOD,
            recording.home,
            &[3],
            Frames::default(),
        )
        .map_err(|e| format!("house {} does not open: {e}", recording.home))?;
        let guid = home
            .world()
            .objects
            .get(&recording.traveler)
            .filter(|o| o.person.is_some())
            .ok_or(format!(
                "house {} has no person {}",
                recording.home, recording.traveler
            ))?
            .guid;
        hold_lists(&mut home, recording)?;
        home.set_crt_rng(sims_core::CrtRng::from_state(recording.crt_at_departure));
        home.set_host_clock(Some(recording.host_clock));
        if let Some(serial) = recording.action_serial {
            home.set_action_serial(serial);
        }
        let request = sims_sim::TripRequest {
            house: i16::try_from(destination).map_err(|e| format!("house {destination}: {e}"))?,
            leader_guid: guid,
            family: 0,
            caller: recording.traveler,
            saved: vec![recording.saved],
        };
        if recording.from_tree {
            home.set_trip_request_from_tree(request);
        } else {
            home.set_trip_request(Some(request));
        }
        // No scripted answers on the destination: each leg queues its own
        // at its load.
        let departure = sims_vm::travel::TripDeparture {
            frames: recording.legs[0].frames(),
            ..Default::default()
        };
        let departed = sims_vm::travel::depart_from_request_with(
            install,
            &store,
            NEIGHBORHOOD,
            &mut home,
            &departure,
        )
        .map_err(|e| format!("the trip to house {destination} fails: {e}"))?;
        let family = departed.session.home_family;
        let destination_lot = departed.destination_lot;
        let game = wrap(
            install,
            &store,
            &dir.0.join(NEIGHBORHOOD),
            destination_lot,
            &recording.legs[0],
            |n| n.families.get(&family).map(|f| f.members.clone()),
        )?;
        Ok(Replay {
            index,
            leg: 0,
            answered: 0,
            panelled: 0,
            asked_trip: false,
            pie: Pie::default(),
            interface_ms: 0,
            framed: None,
            pass_updated: false,
            menu: false,
            game,
            install: install.to_path_buf(),
            session: Some(departed.session),
            store,
            dir,
        })
    }

    /// Runs the recording on to `update` of the leg `leg`, with the
    /// recorded input, travelling on or going home first if `leg` is
    /// later.
    pub(super) fn run_to(&mut self, leg: usize, update: u32) -> Result<(), String> {
        while self.leg < leg {
            let legs = RECORDINGS[self.index].legs;
            let house = legs[self.leg].house;
            let leaves = legs[self.leg]
                .leaves_after
                .ok_or(format!("house {house} is the recording's last leg"))?;
            self.run_leg_to(leaves)?;
            let at = self.game.lot().ticks();
            if at != leaves {
                return Err(format!(
                    "house {house} is at update {at}, past the update {leaves} it leaves after"
                ));
            }
            let next = &legs[self.leg + 1];
            // A trip needs its request; the neighborhood view needs none.
            let loaded = matches!(next.via, Via::Load { .. });
            if self.asked_trip == loaded {
                return Err(if loaded {
                    format!(
                        "house {house} asked for a trip, and the recording opens house {} from the neighborhood",
                        next.house
                    )
                } else {
                    format!("house {house} asked for no trip by update {leaves}")
                });
            }
            let lot = self.game.lot_mut();
            let (arrived, family) = match next.via {
                Via::Load { crt, tree_bits } => (
                    if self.session.is_some() {
                        return Err(format!(
                            "house {house}: the recording opens house {} from the neighborhood \
                             view during a trip",
                            next.house
                        ));
                    } else {
                        load_in_game(
                            &self.install,
                            &self.store,
                            &self.dir.0,
                            lot,
                            next.house,
                            next.frames(),
                            crt,
                            tree_bits,
                        )?
                    },
                    None,
                ),
                Via::Home => {
                    let session = self.session.take().ok_or(format!(
                        "house {house}: the trip home to house {} with no trip under way",
                        next.house
                    ))?;
                    let returned = sims_vm::travel::return_from_request(
                        &self.install,
                        &self.store,
                        &session,
                        lot,
                        &[],
                        next.frames(),
                    )
                    .map_err(|e| format!("the trip home from house {house} fails: {e}"))?;
                    if returned.report.home_house != next.house {
                        return Err(format!(
                            "the trip from house {house} went home to house {}, not {}",
                            returned.report.home_house, next.house
                        ));
                    }
                    (returned.home_lot, None)
                }
                Via::On { host_clock } => {
                    lot.set_host_clock(Some(host_clock));
                    let session = self.session.as_ref().ok_or(format!(
                        "house {house}: the trip on to house {} with no trip under way",
                        next.house
                    ))?;
                    let on = sims_vm::travel::travel_on_from_request(
                        &self.install,
                        &self.store,
                        session,
                        lot,
                        &sims_vm::travel::TripDeparture {
                            frames: next.frames(),
                            ..Default::default()
                        },
                    )
                    .map_err(|e| format!("the trip on from house {house} fails: {e}"))?;
                    let family = on.session.home_family;
                    self.session = Some(on.session);
                    (on.destination_lot, Some(family))
                }
                Via::Depart => {
                    return Err(format!("house {}: only the first leg departs", next.house));
                }
            };
            let reached = arrived.load_report().house;
            if reached != next.house {
                return Err(format!(
                    "the trip from house {house} reached house {reached}, not {}",
                    next.house
                ));
            }
            self.game = wrap(
                &self.install,
                &self.store,
                &self.dir.0.join(NEIGHBORHOOD),
                arrived,
                next,
                |n| match family {
                    Some(family) => n.families.get(&family).map(|f| f.members.clone()),
                    None => n.family_in(next.house).map(|(_, f)| f.members.clone()),
                },
            )?;
            self.leg += 1;
            self.answered = 0;
            self.panelled = 0;
            self.asked_trip = false;
            self.pie = Pie::default();
            self.interface_ms = 0;
            self.framed = None;
            self.pass_updated = false;
            self.menu = false;
        }
        if self.leg > leg {
            return Err("the replay is past that leg".into());
        }
        self.run_leg_to(update)
    }

    /// Runs the current leg on to `update`, with the recorded input.
    fn run_leg_to(&mut self, update: u32) -> Result<(), String> {
        let leg = &RECORDINGS[self.index].legs[self.leg];
        let (inputs, answers, panels) = (leg.inputs, leg.answers, leg.panels);
        let checks = leg.checks;
        let frames = leg.frames();
        // A leg whose frames the capture did not record (the default
        // schedule) runs no interface passes: its frames' timing in the
        // original, and so its needs samples, are unknown.
        let framed_leg = leg.frames.is_some();
        let game = &mut self.game;
        let pie = &mut self.pie;
        let (interface_ms, framed, pass_updated) = (
            &mut self.interface_ms,
            &mut self.framed,
            &mut self.pass_updated,
        );
        let menu = &mut self.menu;
        // Second half of each main-loop pass (`0x5d5e51` clock tick +
        // `0x5d5eb5` bar draw), run after the pass's lot updates finish at
        // `at`. Repeated frames at the same `at` (zero-update passes) run
        // their own `interface_update` before drawing.
        let mut draw_pass = |game: &mut Game, menu_open: bool| -> bool {
            let at = game.lot().ticks();
            if !framed_leg || *framed == Some(at) {
                return false;
            }
            let count = frames_after(&frames, at);
            if count == 0 {
                return false;
            }
            let period = sims_sim::speed::period_ms(game.lot().world().speed());
            for drawn in 0..count {
                if drawn > 0 {
                    game.interface_update(menu_open);
                }
                // The first frame after the tick ran the updates since the
                // last (from 0 on the leg's first frame); any more ran none.
                let ran = if drawn == 0 {
                    Some(at.saturating_sub(framed.unwrap_or(0)))
                } else {
                    Some(0)
                };
                *interface_ms += u64::from(pass_ms(ran, period));
                game.interface_draw(*interface_ms);
                *framed = Some(at);
            }
            true
        };
        while game.lot().ticks() < update {
            let next = game.lot().ticks() + 1;
            let mut options = false;
            for &(_, input) in inputs.iter().filter(|(at, _)| *at == next) {
                match input {
                    Input::Options => {
                        game.set_mode(Mode::Options);
                        if game.mode() != Mode::Options {
                            return Err(format!("update {next}: the options panel was refused"));
                        }
                        options = true;
                    }
                    Input::Pause | Input::Unpause => {
                        if game.paused() == matches!(input, Input::Pause) {
                            return Err(format!("update {next}: {input:?}, already so"));
                        }
                        game.toggle_pause();
                    }
                    Input::Choose { person, object }
                    | Input::Named { person, object, .. }
                    | Input::Routine { person, object, .. } => {
                        // This pick lists and closes a menu of its own.
                        *pie = Pie::default();
                        let lot = game.lot_mut();
                        let menu = lot
                            .pie_menu(person, object)
                            .map_err(|e| format!("update {next}: the pie menu: {e:?}"))?;
                        let action = menu
                            .entries
                            .iter()
                            .find(|entry| match input {
                                Input::Named { text, .. } => {
                                    entry.name.as_deref().is_some_and(|n| n.contains(text))
                                }
                                Input::Routine { routine, .. } => entry.action.action == routine,
                                _ => true,
                            })
                            .ok_or(format!(
                                "update {next}: object {object}'s pie has no {input:?}"
                            ))?
                            .action
                            .clone();
                        lot.pick(person, action)
                            .map_err(|e| format!("update {next}: the pick: {e:?}"))?
                            .ok_or(format!("update {next}: the pick was refused"))?;
                    }
                    Input::Cancel { person, uid } => {
                        let cancel = game
                            .lot_mut()
                            .cancel(person, uid)
                            .map_err(|e| format!("update {next}: the cancel: {e:?}"))?;
                        if !cancel.counts {
                            return Err(format!("update {next}: {input:?} cancelled nothing"));
                        }
                    }
                    Input::Select { person } => {
                        game.select(person);
                        if game.lot().world().selected() != Some(person) {
                            return Err(format!("update {next}: {input:?} selected nobody"));
                        }
                    }
                    Input::Rotate(rotation) => game.lot_mut().set_view_rotation(rotation),
                    Input::List { person, object } => {
                        pie.menu = Some((
                            person,
                            game.lot_mut()
                                .pie_menu(person, object)
                                .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?,
                        ));
                        pie.highlighted = None;
                    }
                    Input::Highlight { person, routine } => {
                        let action = pie
                            .action(person, routine)
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                        pie.highlighted = Some(
                            game.lot_mut()
                                .highlight(person, action)
                                .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?
                                .action,
                        );
                    }
                    Input::Pick { person, routine } => {
                        let action = pie
                            .action(person, routine)
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                        let lot = game.lot_mut();
                        let action = lot
                            .highlight(person, action)
                            .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?
                            .action;
                        // The menu closes with the pick.
                        *pie = Pie::default();
                        lot.pick(person, action)
                            .map_err(|e| format!("update {next}: the pick: {e:?}"))?
                            .ok_or(format!("update {next}: the pick was refused"))?;
                    }
                    Input::Refresh { person } => {
                        game.lot_mut()
                            .refresh_animator(person)
                            .map_err(|e| format!("update {next}: {input:?}: {e:?}"))?;
                    }
                    Input::Panel(panel) => {
                        set_panel(game, Some(panel))
                            .map_err(|e| format!("update {next}: {input:?}: {e}"))?;
                    }
                    Input::Menu(open) => *menu = open,
                }
            }
            // In `cSimsFramework::OnIdle` (`0x604a64..0x604af0`), Win32
            // messages (`0x604ac3`) run first, then `0x604ae6` -> `0x4ce390`
            // (`interface_update`, reading the previous pass's clock and
            // motives), then `0x5d5e51` clock tick, `0x46d9d6` lot updates,
            // and `0x5d5eb5` draw (`draw_pass`).
            if framed_leg && !*pass_updated {
                game.interface_update(*menu);
                *pass_updated = true;
            }
            // On to the update before the next input, to the next check, or
            // to `update`.
            let before_input = inputs
                .iter()
                .map(|(at, _)| *at)
                .filter(|at| *at > next)
                .map(|at| at - 1);
            let checked = checks.iter().map(|(at, _)| *at).filter(|at| *at >= next);
            let drawn = (next..update).find(|&at| frames.after(at));
            let last = before_input
                .chain(checked)
                .chain(drawn)
                .min()
                .map_or(update, |at| at.min(update));
            // The lot runs to `target`; answering a dialog runs its update
            // again, so the count is the lot's, not ours.
            let target = if options { next } else { last };
            while game.lot().ticks() < target {
                if game.trip_request().is_some() {
                    // The game stops at a trip request; the original runs
                    // the lot on until its shell leaves. No dialog or
                    // special panel is recorded there, so a step that
                    // shows one fails.
                    let at = game.lot().ticks() + 1;
                    game.lot_mut()
                        .step()
                        .map_err(|e| format!("update {at}, after the trip request: {e:?}"))?;
                    continue;
                }
                game.run(target - game.lot().ticks());
                if let Some(stop) = game.stopped() {
                    return Err(format!("update {next}: {stop}"));
                }
                note_trip(game, leg, &mut self.asked_trip)?;
                if game.lot().ticks() == target || game.trip_request().is_some() {
                    continue;
                }
                let shown = game.lot().ticks() + 1;
                if let Some(asking) = game.asking_special_panel() {
                    // A special panel: the recording's answer for it.
                    let request = &asking.shown.request;
                    let kind = request.kind();
                    let reply = match panels.get(self.panelled) {
                        Some(&(at, ref want, panel))
                            if at == shown
                                && want == request
                                && request.accepts(&panel.response()) =>
                        {
                            panel
                        }
                        _ => {
                            return Err(format!(
                                "house {}: update {shown}: the lot shows the special panel \
                                 {request:?} (kind {kind}), and the recording has no answer \
                                 for it",
                                leg.house
                            ));
                        }
                    };
                    // As the panel answers: the update runs again.
                    if !game.answer_special_panel(reply.response()) {
                        return Err(format!(
                            "update {shown}: the special panel of kind {kind} refuses {reply:?}"
                        ));
                    }
                    if let Some(stop) = game.stopped() {
                        return Err(format!("update {shown}: {stop}"));
                    }
                    self.panelled += 1;
                    note_trip(game, leg, &mut self.asked_trip)?;
                    continue;
                }
                // A dialog: the recording's answer for it.
                let asking = game
                    .asking()
                    .ok_or(format!("the replay stopped short in update {shown}"))?;
                let (object, offered) = (asking.shown.object, asking.shown.answers);
                let reply = match answers.get(self.answered) {
                    Some(reply) if reply.update == shown && reply.caller == object => reply,
                    _ => {
                        return Err(format!(
                            "house {}: update {shown}: object {object} shows a dialog with \
                             answers {offered:?}, and the recording has no answer for it",
                            leg.house
                        ));
                    }
                };
                let button = offered
                    .iter()
                    .position(|&a| a == reply.status)
                    .ok_or(format!(
                        "update {shown}: object {object} offers {offered:?}, not the \
                         recording's {}",
                        reply.status
                    ))?;
                if reply.pressed {
                    // As the window answers: the button's bitmap to global
                    // 12, and the update runs again.
                    game.answer(object, button as u8);
                } else {
                    // Global 12 left alone; the next run gives the update
                    // its answer (and the frame reads the dialogs afresh).
                    game.lot_mut()
                        .answer(reply.status)
                        .map_err(|e| format!("update {shown}: object {object}: {e:?}"))?;
                }
                // `Game::answer` runs the update again itself.
                if let Some(stop) = game.stopped() {
                    return Err(format!("update {shown}: {stop}"));
                }
                self.answered += 1;
                note_trip(game, leg, &mut self.asked_trip)?;
            }
            if game.lot().ticks() != target {
                return Err(format!(
                    "the replay ran to update {}, past {target}",
                    game.lot().ticks()
                ));
            }
            if let Some(reply) = answers
                .get(self.answered)
                .filter(|reply| reply.update <= game.lot().ticks())
            {
                return Err(format!(
                    "house {}: the recording answers object {}'s dialog at update {} that ours \
                     did not show",
                    leg.house, reply.caller, reply.update
                ));
            }
            if let Some((at, _, panel)) = panels
                .get(self.panelled)
                .filter(|(at, _, _)| *at <= game.lot().ticks())
            {
                return Err(format!(
                    "house {}: the recording answers a special panel with {panel:?} at update \
                     {at} that ours did not show",
                    leg.house
                ));
            }
            if options {
                game.set_mode(Mode::Live);
                if game.mode() != Mode::Live {
                    return Err(format!("update {next}: returning to live mode was refused"));
                }
            }
            check(game, leg)?;
            if draw_pass(game, *menu) {
                *pass_updated = false;
            }
        }
        Ok(())
    }
}

/// How many frames the original drew after update `at`: one for each
/// time the capture's frame watch lists it.
fn frames_after(frames: &Frames, at: u32) -> usize {
    let listed = frames.after.iter().filter(|&&after| after == at).count();
    let repeating = frames
        .every
        .iter()
        .any(|&(from, step)| at >= from && (at - from).is_multiple_of(step));
    listed + usize::from(repeating && listed == 0)
}

/// The most lot updates one pass of the original's main loop runs: the
/// cap of the lot's update pacer (`0x46ce67`, `push 0x1e`, at
/// `0x473325`). The pacer adds the interface's clock (`0x46da12`), so a
/// pass that ran all 30 moved that clock at least 30 periods.
const UPDATES_A_PASS: u32 = 30;

/// How far the system's millisecond count moves between two frames of
/// the original in its captures, for a pass that ran `ran` lot updates
/// (`None`: not known) at `period` ms an update.
///
/// The debugger stops the game at each update, and the guest's clock
/// stands still while it does, so a pass's time is the guest's own. A
/// pass that ran fewer than [`UPDATES_A_PASS`] took that many periods (to
/// within one): the frames one update apart that the captures show
/// (`seg4k` 420 and 421) come a few hundredths of a second apart for the
/// lot. A full pass took 30 periods or more; the replay takes it as
/// [`CAPTURE_FRAME_MS`], which moves the interface's clock its most, 2000
/// ms (`sims_ui::interface_clock`): of the steps tried (1000, 1500 and
/// 2000 ms) it is the one the arrows of the scenes' screenshots match.
fn pass_ms(ran: Option<u32>, period: u32) -> u32 {
    match ran {
        Some(ran) if ran < UPDATES_A_PASS => ran * period,
        _ => CAPTURE_FRAME_MS,
    }
}

/// The system's millisecond count a full pass of the capture moves:
/// anything over 2000 ms.
const CAPTURE_FRAME_MS: u32 = 30_000;

/// The last pie listing of a leg, and the action the last highlight of
/// one of its entries left.
#[derive(Default)]
struct Pie {
    /// The person the last listing was for, and the listing.
    menu: Option<(u16, sims_vm::boot::Menu)>,
    highlighted: Option<sims_formats::saved_objects::Interaction>,
}

impl Pie {
    /// The action of the last listing's entry that runs `routine`, as the
    /// last highlight left it if it reached that entry.
    fn action(
        &self,
        person: u16,
        routine: u16,
    ) -> Result<sims_formats::saved_objects::Interaction, String> {
        let (listed, menu) = self.menu.as_ref().ok_or("no pie listing before it")?;
        if *listed != person {
            return Err(format!("the last pie listing is for person {listed}"));
        }
        if let Some(action) = self.highlighted.as_ref().filter(|a| a.action == routine) {
            return Ok(action.clone());
        }
        menu.entries
            .iter()
            .find(|entry| entry.action.action == routine)
            .map(|entry| entry.action.clone())
            .ok_or(format!("the last pie listing has no routine {routine}"))
    }
}

/// House `house` loaded from the neighborhood view in the game `lot` ran
/// in ([`Via::Load`]): from the replay's store, which must hold no save of
/// the house, and the house file of the recording's archive (unpacked in
/// `dir`), whose people's files are the archive's too.
#[allow(clippy::too_many_arguments)]
fn load_in_game(
    install: &Path,
    store: &NeighborhoodStore,
    dir: &Path,
    lot: &sims_vm::boot::Lot,
    house: u32,
    frames: Frames,
    crt: u32,
    tree_bits: &[(u16, usize)],
) -> Result<sims_vm::boot::Lot, String> {
    let snapshot = store
        .load_lot_snapshot(NEIGHBORHOOD, house)
        .map_err(|e| format!("house {house}: {e}"))?
        .ok_or(format!("no neighborhood at house {house}"))?;
    if snapshot.saved_lot.is_some() {
        return Err(format!(
            "house {house} has a save, and the recording loads its house file"
        ));
    }
    let user_data = dir.join(NEIGHBORHOOD);
    let file = user_data.join(format!("Houses/House{house:02}.iff"));
    let bytes = std::fs::read(&file).map_err(|e| format!("{file:?}: {e}"))?;
    if snapshot.base_house.as_deref() != Some(bytes.as_slice()) {
        return Err(format!(
            "house {house}: the store's house file is not the archive's"
        ));
    }
    let mut neighborhood = snapshot.neighborhood.to_content_neighborhood();
    neighborhood.directory = user_data;
    sims_vm::boot::Lot::load_in_game(
        install,
        neighborhood,
        &file,
        &[],
        frames,
        sims_core::CrtRng::from_state(crt),
        &tree_bits.iter().copied().collect(),
        &sims_vm::boot::Handoff {
            game: Some(sims_vm::travel::HeldGame::of(lot)),
            indicators_made: true,
            ..Default::default()
        },
    )
    .map_err(|e| format!("house {house} does not load: {e}"))
}

/// Gives the recording's home lot, as loaded and before the departure,
/// the instance lists of its `held_lists` objects' types as the original's
/// game kept them.
fn hold_lists(lot: &mut sims_vm::boot::Lot, recording: &Recording) -> Result<(), String> {
    let types = recording
        .held_lists
        .iter()
        .map(|id| {
            lot.world()
                .objects
                .get(id)
                .map(|object| object.guid)
                .ok_or(format!(
                    "house {}: no object {id} to hold the list of",
                    recording.home
                ))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !types.is_empty() {
        lot.hold_instance_lists(&types);
    }
    Ok(())
}

/// Checks a trip request the lot holds, the first time it is seen: the
/// update that asked for it must be the leg's `asks_trip_at`.
fn note_trip(game: &Game, leg: &Leg, seen: &mut bool) -> Result<(), String> {
    if *seen || game.trip_request().is_none() {
        return Ok(());
    }
    let at = game.lot().ticks();
    if leg.asks_trip_at != Some(at) {
        return Err(format!(
            "house {}: update {at} asks for a trip, where the recording's leg asks at {:?}",
            leg.house, leg.asks_trip_at
        ));
    }
    *seen = true;
    Ok(())
}

/// The game over a leg's freshly loaded `lot`, which asks for every
/// dialog's answer, with its family's members (`members` picks them from the
/// stored neighborhood) and the recording's preferences (`Options.iff` in
/// `user_data`, not the install's), checked against the leg's update-0
/// checks.
fn wrap(
    install: &Path,
    store: &NeighborhoodStore,
    user_data: &Path,
    mut lot: sims_vm::boot::Lot,
    leg: &Leg,
    members: impl FnOnce(&sims_sim::neighborhood_store::StoredNeighborhood) -> Option<Vec<u32>>,
) -> Result<Game, String> {
    let house = leg.house;
    // Every dialog asks, notices too, so the replay sees each one.
    lot.replay_dialogs(&[])
        .map_err(|e| format!("house {house}: the replay's answers: {e:?}"))?;
    let snapshot = store
        .load_lot_snapshot(NEIGHBORHOOD, house)
        .map_err(|e| format!("house {house}: {e}"))?
        .ok_or(format!("no neighborhood at house {house}"))?;
    let members = members(&snapshot.neighborhood).unwrap_or_default();
    let mut game = Game::from_loaded_lot(
        install,
        lot,
        members,
        &snapshot.character_files,
        snapshot.base_house.as_deref(),
        false,
    )
    .map_err(|e| format!("house {house} does not open: {e}"))?;
    if let Some(stop) = game.stopped() {
        return Err(stop.to_string());
    }
    // Free Will steers the simulation and Shadows the drawing: take the
    // recording's, whatever the install's preferences are.
    game.load_options(&user_data.join("Options.iff"))
        .map_err(|e| format!("the recording's preferences: {e}"))?;
    game.resize([WIDTH as i32, HEIGHT as i32]);
    check(&game, leg)?;
    Ok(game)
}

/// Checks the leg's tick and streams where it has a check at the game's
/// update.
fn check(game: &Game, leg: &Leg) -> Result<(), String> {
    let at = game.lot().ticks();
    for (_, want) in leg.checks.iter().filter(|(check, _)| *check == at) {
        let got = streams_of(game);
        if !leg.holds(at, got, *want) {
            return Err(format!(
                "house {}: the replay left tick and streams {got:?} at update {at}, \
                 not the recording's {want:?}",
                leg.house
            ));
        }
    }
    Ok(())
}

/// The neighborhood a recording's archive holds.
const NEIGHBORHOOD: &str = "UserData";

/// The system's milliseconds one update of the captures takes, where
/// the replay does not split them into passes: a full pass of
/// [`UPDATES_A_PASS`] updates takes [`CAPTURE_FRAME_MS`] ([`pass_ms`]).
pub(super) const CAPTURE_UPDATE_MS: u64 = (CAPTURE_FRAME_MS / UPDATES_A_PASS) as u64;
