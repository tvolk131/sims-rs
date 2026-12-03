//! Stepping a lot: a tick, the idle loop and co-op ticks.

use super::*;

impl Lot {
    /// Runs the next tick: the lot update, then the house view's frame if
    /// one is drawn after it. The first step first draws the frame before
    /// the first tick, if one is drawn there.
    ///
    /// After a step fails in its tick or a frame, every later step fails
    /// with [`StepError::Halted`] and changes nothing. A step that fails
    /// before it starts ([`StepError::Incomplete`], [`StepError::Tuning`])
    /// changes nothing either.
    ///
    /// The update's [`Update::sounds`] holds the requests to the sound
    /// system the step made, the frames' included ([`crate::sounds`]).
    pub fn step(&mut self) -> Result<Update, StepError> {
        self.step_in(false)
    }

    /// Runs the next tick in play mode ([`crate::play`]): an error in an
    /// object's tick, such as an unported primitive, resets the object as
    /// the original does on a SimAntics error, and the lot goes on. Faults
    /// during end-of-update removals, resident reselection, and midnight
    /// daily rollover are caught in [`Update::errors`] and cleaned up safely
    /// (force-removing faulting queued objects without dangling references)
    /// rather than halting the lot. A frame that fails is skipped and noted
    /// in [`Update::frame_errors`]. Missing required globals or unanswered
    /// dialogs still stop the step as in [`Lot::step`].
    ///
    /// Play mode is not the original's behaviour wherever a caught error
    /// comes from something not ported, so a lot stepped this way is not
    /// one to compare with the original. [`Lot::step`] is unchanged by it.
    pub fn step_play(&mut self) -> Result<Update, StepError> {
        self.step_in(true)
    }

    pub(crate) fn step_in(&mut self, play: bool) -> Result<Update, StepError> {
        if self.halted {
            return Err(StepError::Halted);
        }
        if self.load.finished.is_none() {
            return Err(StepError::Incomplete);
        }
        if self.tuning.is_none() {
            let tuning = self
                .program
                .motive_tuning()
                .map_err(|error| StepError::Tuning(error.to_string()))?;
            self.tuning = Some(tuning);
        }
        if !self.asks {
            // A lot restored from a save made once a dialog was answered
            // takes input again after this step, as the saved lot would.
            self.answered = false;
            self.answered_emergency = false;
            let result = self.advance(play, None).map_err(Stop::into_step);
            self.replay_view = None;
            if result.is_err() {
                self.halted = true;
            } else {
                self.apply_deferred_offline_sync();
            }
            self.sync_active_buy_cursor();
            return result;
        }
        if self.asking.is_some() || self.asking_special_panel.is_some() {
            return Err(StepError::Asking {
                tick: self.ticks + 1,
            });
        }
        // The tick may stop at a dialog the player has not answered; it
        // then runs again from here once they have, using the original
        // camera view (`replay_view`) even if the player moved the camera
        // while the dialog was showing. The objects of the snapshot it goes
        // back to are kept in a `Rollback` the scheduler can reach.
        let mut world = self.world.clone();
        let rollback = (!full_clone_rollback()).then(|| RefCell::new(Rollback::take(&mut world)));
        let before = (
            world,
            self.play.clone(),
            self.ticks,
            self.player.clone(),
            self.special_panels.clone(),
            self.special_panel_responses.clone(),
            self.answered_emergency,
            self.coop.clone(),
        );
        self.answered = false;
        self.answered_emergency = false;
        let result = self.advance(play, rollback.as_ref());
        let go_back = |lot: &mut Self| {
            let (
                mut world,
                play,
                ticks,
                player,
                special_panels,
                special_panel_responses,
                answered_emergency,
                coop,
            ) = before;
            if let Some(rollback) = rollback {
                rollback.into_inner().restore(&mut world);
            }
            let partway = std::mem::replace(&mut lot.world, world);
            lot.play = play;
            lot.ticks = ticks;
            lot.player = player;
            lot.special_panels = special_panels;
            lot.special_panel_responses = special_panel_responses;
            lot.answered_emergency = answered_emergency;
            lot.coop = coop;
            lot.replay_view
                .get_or_insert((lot.view_rotation, lot.view_centre));
            partway
        };
        match result {
            Err(Stop::Asks {
                tick,
                shown,
                character_names,
            }) => {
                let partway = go_back(self);
                self.asking = Some(Box::new(Asking {
                    shown,
                    world: partway,
                    character_names,
                }));
                Err(StepError::Asking { tick })
            }
            Err(Stop::AsksSpecialPanel { tick, shown }) => {
                let partway = go_back(self);
                self.asking_special_panel = Some(Box::new(AskingSpecialPanel {
                    shown,
                    world: partway,
                }));
                Err(StepError::Asking { tick })
            }
            result => {
                self.replay_view = None;
                let result = result.map_err(Stop::into_step);
                if result.is_err() {
                    self.halted = true;
                } else {
                    self.apply_deferred_offline_sync();
                }
                self.sync_active_buy_cursor();
                result
            }
        }
    }

    /// The tick and its frames, for a lot that can step. An interactive
    /// tick's `rollback` holds the objects it would go back to.
    pub(super) fn advance(
        &mut self,
        play: bool,
        rollback: Option<&RefCell<Rollback>>,
    ) -> Result<Update, Stop> {
        let coop_cell = self.coop.take().map(RefCell::new);
        let result = self.advance_with_coop(play, coop_cell.as_ref(), rollback);
        self.coop = coop_cell.map(RefCell::into_inner);
        result
    }

    /// Inner tick execution with an optional co-op context cell so `self.coop`
    /// is unconditionally restored on every exit path (including `Stop::Asks`
    /// and errors).
    fn advance_with_coop(
        &mut self,
        play: bool,
        coop: Option<&RefCell<crate::coop::CoopVmContext>>,
        rollback: Option<&RefCell<Rollback>>,
    ) -> Result<Update, Stop> {
        let tuning = self.tuning.as_ref().ok_or(StepError::Incomplete)?;
        let asks = self.asks;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = Cell::new(0);
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let character_names = RefCell::new(self.character_names.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let (view_rotation, view_centre) = if let Some(coop_cell) = coop {
            // In co-op mode, local camera panning (`self.view_centre`) is UI-only
            // and never feeds the shared simulation (`docs/vision.md`); portrait
            // search reads the authoritative lot-coordinate `portrait_anchor`
            // from `CoopVmContext`, and base rotation comes from the host's
            // stamped rotation in `CoopVmContext`.
            (coop_cell.borrow().host_camera_rotation(), None)
        } else {
            self.replay_view
                .unwrap_or((self.view_rotation, self.view_centre))
        };
        // When `world.families` holds family 0, leave `active_family` as `None`
        // so `family_zero_members` reads `world.families` live across any
        // mid-tick routine 4/6 mutations; supply an empty slice only on
        // unoccupied lots with no family 0 record.
        let active_family = (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..]);
        let interpreter = Interpreter {
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            view_rotation,
            view_centre,
            dialog_text: Some(&dialog_text),
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family,
            coop,
            special_panels: Some(&special_panels),
            rollback,
            nonzero_low_pointer_checks: (coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut frame_errors = Vec::new();
        let mode = crate::panel_mode(&self.world);
        if self.ticks == 0
            && self.frames.after(0)
            && let Err(error) = interpreter.draw_frame_in(&mut self.world, VIEW_LEVEL, mode)
        {
            if !play {
                return Err(StepError::Frame {
                    tick: 0,
                    error: error.to_string(),
                    update: None,
                }
                .into());
            }
            frame_errors.push(SkippedFrame {
                after: 0,
                error: error.to_string(),
            });
        }
        let tick = self.ticks + 1;
        // The idle loop sets a speed of its own before it runs the update
        // (0x46d9d6, `World::idle_speed`).
        let residential = residential(&self.world, &self.program);
        self.world.idle_speed(residential);
        // The application's poll (0x4d1a8b → 0x4764fe) before the next
        // update sees 0 once the clicked dialog's button is destroyed.
        // The poll runs once per pass of the application's loop, whose
        // idle call can run several updates (0x46da42 to 0x46dac7). It
        // adds the time since its last call to a backlog (0x4732de, at
        // simulator +0xc4), capped at the period times +0xd0 when that is
        // set (0x4732fb..0x47330c), and, while simulator +0xbc is at
        // least +0xc0 (0x46da49), runs one update for each whole period
        // the backlog holds (0x473311). How many fall in one call
        // is the wall clock's to say, which the input schedule does not
        // record, so every update is taken to follow a poll (kept). Inside
        // such a batch, the original would still show a clicked bitmap.
        if let Err(error) = publish_waited_for(&mut self.world, 0) {
            return Err(StepError::Tick {
                tick,
                start: self.start.wrapping_add(self.ticks),
                error: TickError::from(error).to_string(),
                update: None,
            }
            .into());
        }
        let mut lot_player = LotPlayer {
            answers: &mut self.player,
            special_panels: &mut self.special_panel_responses,
            wait_for_books: asks,
        };
        let (update, result) = interpreter.lot_update_kept(
            &mut self.world,
            tuning,
            &mut lot_player,
            play.then_some(&mut self.play),
        );
        let mut update = Update {
            frame_errors,
            ..update
        };
        if let Err(error) = result {
            return Err(match error {
                // Nobody has answered: the player is asked.
                TickError::Unanswered { shown, given: None } if asks => Stop::Asks {
                    tick,
                    shown,
                    character_names: character_names.into_inner(),
                },
                TickError::UnansweredSpecialPanel { shown, given: None } if asks => {
                    Stop::AsksSpecialPanel { tick, shown }
                }
                error => {
                    // In play mode what came before the failure goes with
                    // it: the errors caught, a skipped first frame, and
                    // the sounds.
                    update.sounds = sounds.take();
                    update.ui_effects = ui_effects.take();
                    update.masks_rebuilt = masks_rebuilt.get();
                    StepError::Tick {
                        tick,
                        start: self.start.wrapping_add(self.ticks),
                        error: error.to_string(),
                        update: play.then(|| Box::new(update)),
                    }
                    .into()
                }
            });
        }
        self.ticks = tick;
        // After each update (0x46da70) the idle call looks at global 11,
        // which Special Effect sets (0x44aad6): when it is set, the call
        // clears it and returns (0x46da98, 0x46dacc), leaving the rest of
        // its time to the next idle call, which sets the idle speed again
        // (changing nothing more) before its first update. The call
        // returns without clearing it when 0x6e54a8 is set (0x46da90), or
        // when the simulator's byte +0xd4 is set and a message is waiting
        // (0x46da75; 0x46da86 is a five-argument call through a protection
        // stub, shaped as a message peek, whose four 0xcc bytes stand for
        // the return test). 0x6e54a8 starts at 0 (past `.data`'s raw
        // bytes) and only typed command 52 sets it (0x4f9936 in 0x4f8405);
        // the pie menu saves and restores it (0x48d068, 0x48d0b9). Byte
        // +0xd4 starts at 0 (0x46ce47), typed command 70 sets it
        // (0x4f9ecd), and the pie menu sets it to 1 while it runs modally
        // (0x48d07d..0x48d0b0, around 0x48d56c). Typed commands are taken
        // as never typed. Kept: the step does not know whether a pie menu
        // is open, nor whether a message waits; when both hold, the
        // original leaves global 11 set and serves no request after that
        // update. Whether the message loop draws in between is the draw
        // timer's to say, which the input schedule's frames stand for, so
        // no draw is added (kept, for the same reason). See
        // docs/decisions/20261115-snap-offset-order.md.
        let effect_shown = self
            .world
            .globals
            .get_mut(EFFECT_SHOWN)
            .is_some_and(|effect| std::mem::replace(effect, 0) != 0);
        // Otherwise the idle call serves the simulator's neighborhood
        // requests (0x46daa0, [`crate::neighborhood_requests`]); one that
        // succeeds sets the auto-save request (0x46dc55) the idle call then
        // drains (0x46daa5, [`Lot::take_auto_save_requested`]). In play
        // mode a request the port cannot serve fails instead of halting
        // the lot, and its trap is noted in [`Update::errors`].
        if !effect_shown {
            let mut caught = Vec::new();
            let served = crate::neighborhood_requests::serve(&mut self.world, |world, request| {
                match crate::neighborhood_requests::native_service(world, request) {
                    Err(trap) if play => {
                        caught.push((request.object, trap));
                        Ok(false)
                    }
                    result => result,
                }
            });
            match served {
                Ok(succeeded) => {
                    if succeeded {
                        self.auto_save_requested = true;
                    }
                }
                Err(trap) => {
                    return Err(StepError::Tick {
                        tick,
                        start: self.start.wrapping_add(tick - 1),
                        error: TickError::from(crate::fault::Fault {
                            object: 0,
                            at: None,
                            trap,
                        })
                        .to_string(),
                        update: None,
                    }
                    .into());
                }
            }
            update
                .errors
                .extend(
                    caught
                        .into_iter()
                        .map(|(object, trap)| crate::play::ScriptError {
                            tick,
                            object,
                            fault: crate::fault::Fault {
                                object,
                                at: None,
                                trap,
                            },
                            in_thread: false,
                            then: None,
                            recovery: crate::play::Recovery::Reset,
                        }),
                );
        }
        if self.deferred_joiners.is_some()
            && let Err(error) = crate::travel::reconcile_deferred_joiners(
                &interpreter,
                &mut self.world,
                &mut self.deferred_joiners,
            )
            && !play
        {
            return Err(StepError::Tick {
                tick,
                start: self.start.wrapping_add(tick - 1),
                error: TickError::from(error).to_string(),
                update: None,
            }
            .into());
        }
        // Between lot updates the game handles its messages, which
        // redraws the family panel.
        interpreter.refresh_family_panel(&mut self.world);
        let frame = if self.frames.after(tick) {
            let mode = crate::panel_mode(&self.world);
            interpreter
                .draw_frame_in(&mut self.world, VIEW_LEVEL, mode)
                .err()
        } else {
            None
        };
        // The step's sounds go with its update whether or not the frame
        // failed.
        update.sounds = sounds.into_inner();
        update.ui_effects = ui_effects.into_inner();
        update.masks_rebuilt = masks_rebuilt.get();
        self.last_dialog_text = dialog_text.into_inner();
        self.character_names = character_names.into_inner();
        self.special_panels = special_panels.into_inner();
        if let Some(error) = frame {
            if play {
                update.frame_errors.push(SkippedFrame {
                    after: tick,
                    error: error.to_string(),
                });
                return Ok(update);
            }
            return Err(StepError::Frame {
                tick,
                error: error.to_string(),
                update: Some(Box::new(update)),
            }
            .into());
        }
        Ok(update)
    }
}

/// Keeps the deletions an edit's interpreter announced (`0x87`,
/// [`crate::UiEffectEvent::Removed`]) once the edit commits
/// ([`Lot::removed`]).
pub(super) fn keep_removed(removed: &mut Vec<u16>, effects: &RefCell<Vec<crate::UiEffectEvent>>) {
    removed.extend(
        effects
            .take()
            .into_iter()
            .filter_map(|effect| match effect {
                crate::UiEffectEvent::Removed { object } => Some(object),
                _ => None,
            }),
    );
}
