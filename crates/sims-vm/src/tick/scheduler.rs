//! A lot's update: running it, the scheduler's pass and counting down.

use super::*;

impl Interpreter<'_> {
    /// One lot update (0x46d345). See the module's documentation.
    ///
    /// On an error the world is left as the failing step left it.
    pub fn lot_update(
        &self,
        world: &mut World,
        tuning: &Tuning,
        player: &mut dyn Player,
    ) -> Result<Update, TickError> {
        self.lot_update_with(world, tuning, player, None)
    }

    /// One lot update, in play mode when `play` is given ([`crate::play`]):
    /// an error in an object's tick is caught and the object reset, and
    /// the update goes on.
    pub fn lot_update_with(
        &self,
        world: &mut World,
        tuning: &Tuning,
        player: &mut dyn Player,
        play: Option<&mut Play>,
    ) -> Result<Update, TickError> {
        let (update, result) = self.lot_update_kept(world, tuning, player, play);
        result.map(|()| update)
    }

    /// One lot update as [`Interpreter::lot_update_with`] runs it, with
    /// what it did whether or not it failed: on an error the update holds
    /// what came before it, such as, in play mode, the errors caught in
    /// the objects' ticks, and the sounds.
    pub fn lot_update_kept(
        &self,
        world: &mut World,
        tuning: &Tuning,
        player: &mut dyn Player,
        play: Option<&mut Play>,
    ) -> (Update, Result<(), TickError>) {
        let mut update = Update::default();
        // In play mode the deletions are noted, so that an object reset
        // and a later one given its ID are told apart (Interpreter::recover).
        let deleted = RefCell::new(Vec::new());
        let sink = RefCell::new(Vec::new());
        let ui_sink = RefCell::new(Vec::new());
        let this = Interpreter {
            sounds: Some(self.sounds.unwrap_or(&sink)),
            ui_effects: Some(self.ui_effects.unwrap_or(&ui_sink)),
            deleted: match play {
                Some(_) => Some(&deleted),
                None => self.deleted,
            },
            ..*self
        };
        let result = this.run_update(world, tuning, player, play, &deleted, &mut update);
        update.sounds = sink.into_inner();
        update.ui_effects = ui_sink.into_inner();
        (update, result)
    }

    /// The lot update's work, for [`Interpreter::lot_update_kept`].
    fn run_update(
        &self,
        world: &mut World,
        tuning: &Tuning,
        player: &mut dyn Player,
        play: Option<&mut Play>,
        deleted: &RefCell<Vec<u16>>,
        update: &mut Update,
    ) -> Result<(), TickError> {
        let mut play = play;
        let lot = Interpreter {
            stream: Stream::Lot,
            ..*self
        };
        update.full = lot.pass(world, tuning, update, play.as_deref_mut(), Some(player))?;
        let game = Interpreter {
            stream: Stream::Global,
            ..*self
        };
        let mut signal = None;
        let mut hour_turned = false;
        if update.full {
            world.ticks = world.ticks.wrapping_add(1);
            let seconds = global(world, SECONDS)?.wrapping_add(2);
            set_global(world, SECONDS, seconds)?;
            if seconds >= 60 {
                set_global(world, SECONDS, seconds.wrapping_sub(60))?;
                let minutes = global(world, MINUTES)?.wrapping_add(1);
                set_global(world, MINUTES, minutes)?;
                signal = Some(0xdb);
                if minutes >= 60 {
                    set_global(world, MINUTES, minutes.wrapping_sub(60))?;
                    let hours = global(world, HOURS)?.wrapping_add(1);
                    set_global(world, HOURS, hours)?;
                    hour_turned = true;
                    if hours >= 24 {
                        set_global(world, HOURS, hours.wrapping_sub(24))?;
                        signal = Some(0xdc);
                        if play.is_some() {
                            daily::turn_day_play(&game, world, &mut update.errors);
                        } else {
                            daily::turn_day(&game, world).map_err(TickError::Fault)?;
                        }
                    }
                }
            }
        }
        game.end_of_update_with(world, !update.full, player, play.as_deref_mut(), update)?;
        if let Some(play) = play.as_deref_mut() {
            for gone in deleted.take() {
                play.fresh.remove(&gone);
            }
        }
        // Signal 0xdb reaches only the interface among the subscribers
        // (see the module's documentation). Of 0xdc the lot's subscriber
        // takes its part (see `daily`).
        if signal == Some(0xdc) {
            daily::shift_usage(world);
            if play.is_some() {
                game.day_statistics_play(world, &mut update.errors);
            } else {
                game.day_statistics(world).map_err(TickError::Fault)?;
            }
        }
        if hour_turned {
            let period = time_of_day(global(world, HOURS)?);
            if period != global(world, TIME_OF_DAY)? {
                // The interface's call (0x4c4648) changes nothing kept
                // here. Signal 0xf8 grows the lawn when global 36 is set
                // (0x47b2e0), and signal 0xdd makes the lot mark every
                // room (0x416446, 0x466ba3). See the module's
                // documentation. The original sets global 4 first; neither
                // the growth nor the marking reads it, so growing first,
                // which leaves the lot unchanged when it fails, is the same.
                if global(world, GROW_LAWN)? != 0
                    && let Err(msg) = world.grow_grass(LAWN_GROWTH)
                {
                    if play.is_some() {
                        update.errors.push(ScriptError {
                            tick: world.ticks,
                            object: 0,
                            fault: Fault {
                                object: 0,
                                at: None,
                                trap: Trap::unsupported(msg),
                            },
                            in_thread: false,
                            then: None,
                            recovery: Recovery::Reset,
                        });
                    } else {
                        return Err(TickError::Unsupported(msg));
                    }
                }
                set_global(world, TIME_OF_DAY, period)?;
                world.mark_all_rooms();
            }
        }
        Ok(())
    }

    /// The scheduler's pass over the objects (0x46d553). Returns whether
    /// it was a full one.
    ///
    /// The pass is partial if global 17 is not 0, or if globals 19 and 10
    /// both are not. It goes by ID from the cursor (or 1) up to the
    /// highest ID it saw when it started; an object made during the pass
    /// with a higher ID waits for the next pass. For each object:
    ///
    /// 1. If its scheduler flags have bit 2 (value 4), the pass checks for
    ///    a deferred thread error (`0x46d5da` → `0x439a6f`), represented here
    ///    by a ready object whose stack was cleared when `0x474aae` caught an
    ///    error on another thread (stopping the pass and recovering in play
    ///    mode, or failing loudly in strict mode); otherwise the flag is
    ///    cleared.
    /// 2. Without flag 1 it is skipped, and in a partial pass so is one
    ///    without flag 2.
    /// 3. A countdown above 0 is counted down by 1. Otherwise the object
    ///    is ticked ([`Interpreter::tick_object`], or
    ///    [`Interpreter::tick_person`] for a person) with the tick count.
    ///    A tick that returns false stops the pass with the cursor on the
    ///    object.
    ///
    /// After the last object the cursor goes back to 0.
    ///
    /// The pass runs to the length of the registry's table of objects,
    /// read once as it starts (0x46d553: `(+0x1c - +0x18) / 4 + 1`), which
    /// can be past the highest object held: a deletion only clears its
    /// slot ([`World::registry_len`]). An object made during the pass with
    /// an ID up to that length gets its turn in the same pass, as the
    /// people Scenario 2's lot 26 makes at update 48 of segment 3i do.
    pub fn scheduler_pass(
        &self,
        world: &mut World,
        tuning: &Tuning,
        update: &mut Update,
    ) -> Result<bool, TickError> {
        self.pass(world, tuning, update, None, None)
    }

    /// The scheduler's countdown for an object it skips this pass: its
    /// countdown goes down by one. Under an interactive tick's
    /// [`crate::boot::Rollback`], an object the snapshot still shares is changed in
    /// place and the snapshot notes its old registry word, rather than the
    /// whole object being copied for a countdown.
    fn count_down(&self, world: &mut World, id: u16, countdown: i16) {
        if let Some(rollback) = self.rollback {
            rollback.borrow_mut().count_down(world, id, countdown);
        } else if let Some(object) = world.objects.get_mut(&id) {
            object.set_countdown(countdown - 1);
        }
    }

    /// The scheduler's pass, in play mode when `play` is given: a fault in
    /// an object's tick is dealt with as the original deals with a
    /// SimAntics error ([`crate::play`]), and the pass stops partial with
    /// the cursor on the object.
    fn pass(
        &self,
        world: &mut World,
        tuning: &Tuning,
        update: &mut Update,
        mut play: Option<&mut Play>,
        player: Option<&mut dyn Player>,
    ) -> Result<bool, TickError> {
        let partial =
            global(world, PAUSED)? != 0 || (global(world, MODE)? != 0 && global(world, LOT)? != 0);
        let end = world.registry_len();
        if world.scheduler_cursor == 0 {
            world.scheduler_cursor = 1;
        }
        let start = scheduler_cursor(world)?;
        let taken_off = RefCell::new(BTreeMap::new());
        let inline_tick = world.ticks.wrapping_add(u32::from(!partial));
        let inline_panel = player.map(|p| InlineSpecialPanel::new(inline_tick, p));
        let inline_sink: Option<&(dyn crate::primitives::dialog::InlinePanelSink + '_)> =
            inline_panel
                .as_ref()
                .map(|p| p as &dyn crate::primitives::dialog::InlinePanelSink);
        let this = Interpreter {
            taken_off: Some(&taken_off),
            inline_special_panel: inline_sink,
            ..*self
        };
        let mut cursor = start;
        while cursor <= end {
            let Some(id) = world.objects.next_key_from(cursor) else {
                break;
            };
            if id > end {
                break;
            }
            cursor = id.saturating_add(1);
            world.scheduler_cursor = id as i16;
            let Some(object) = world.objects.get(&id) else {
                continue;
            };
            let mut flags = object.flags();
            let mut countdown = object.countdown().unwrap_or(0);
            let mut is_person = object.person.is_some();
            if flags & CHECK_ERROR != 0 {
                if flags & READY != 0 && object.stack.is_empty() {
                    // 0x46d5da -> 0x46d68c -> 0x439a6f: a deferred thread
                    // error recorded by 0x474aae (such as a faulted "init
                    // visitor") stops the pass and resets the object instead
                    // of running its tick.
                    let fault = Fault {
                        object: id,
                        at: None,
                        trap: Trap::unsupported(format!(
                            "object {id} has a deferred thread error (0x46d5da -> 0x439a6f)"
                        )),
                    };
                    if let Some(play) = play.as_deref_mut() {
                        let recovery = self.recover(world, id, play);
                        update.errors.push(ScriptError {
                            tick: world.ticks,
                            object: id,
                            fault,
                            in_thread: true,
                            then: None,
                            recovery,
                        });
                        if let Some(panel) = &inline_panel {
                            panel.drain_answered(&mut update.special_panels_answered);
                        }
                        return Ok(false);
                    }
                    return Err(fault.into());
                }
                if let Some(object) = world.objects.get_mut(&id) {
                    object.set_flags(CHECK_ERROR, false);
                    flags = object.flags();
                    countdown = object.countdown().unwrap_or(0);
                    is_person = object.person.is_some();
                }
            }
            if flags & READY == 0 || (partial && flags & IN_PARTIAL == 0) {
                if id == u16::MAX {
                    break;
                }
                continue;
            }
            if countdown > 0 {
                self.count_down(world, id, countdown);
                update.counted.push(id);
                if id == u16::MAX {
                    break;
                }
                continue;
            }
            let tick = world.ticks as i32;
            update.ticked.push(id);
            let mut caught = None;
            let catch = play.is_some().then_some(&mut caught);
            let mut inline_err = None;
            let result = if is_person {
                this.person_tick_with_player(world, id, tick, tuning, catch, &mut inline_err)
            } else {
                this.object_tick_with_player(world, id, catch, &mut inline_err)
            };
            if let Some(panel) = &inline_panel {
                panel.drain_answered(&mut update.special_panels_answered);
            }
            if let Some(err) = inline_err {
                return Err(err);
            }
            // The fault caught in the thread, whether it was, and a fault
            // in the rest of the tick after it.
            let (carried_on, error) = match result {
                Ok(carried_on) => (carried_on, caught.map(|fault| (fault, true, None))),
                Err(fault) if play.is_some() => match caught {
                    Some(first) => (true, Some((first, true, Some(fault)))),
                    None => (true, Some((fault, false, None))),
                },
                Err(fault) => return Err(fault.into()),
            };
            if let Some(play) = play.as_deref_mut() {
                if let Some((fault, in_thread, then)) = error {
                    let recovery = self.recover(world, id, play);
                    update.errors.push(ScriptError {
                        tick: world.ticks,
                        object: id,
                        fault,
                        in_thread,
                        then,
                        recovery,
                    });
                    return Ok(false);
                }
                play.fresh.remove(&id);
            }
            if !carried_on {
                return Err(TickError::Unsupported(format!(
                    "object {id}'s tick returned false, which stops the scheduler's pass with \
                     the cursor kept; carrying on in the next update is not ported"
                )));
            }
            // 0x46d666 increments the cursor as the tick left it: an
            // object deleted under the cursor moved it on by one already
            // (0x87, 0x46d329), so the next ID waits for the next pass.
            let after = scheduler_cursor(world)?;
            if after == u16::MAX {
                break;
            }
            cursor = after + 1;
        }
        world.scheduler_cursor = 0;
        Ok(!partial)
    }
}
