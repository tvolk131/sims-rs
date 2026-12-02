//! Co-op pie menus and picks, parked picks and cancels.

use super::*;

impl Lot {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute_coop_pick(
        &mut self,
        issuer: PlayerId,
        sim_id: u16,
        target_id: u16,
        menu: u32,
        joining: bool,
        args: [i16; 4],
        ctx: &mut CoopVmContext,
    ) -> CoopCommandStatus {
        if let Err(err) = self.ready() {
            return CoopCommandStatus::Refused(err.to_string());
        }

        // 0. Refuse a pick that names an object parked off the lot.
        if let Some(status) = self.refuse_parked_pick(sim_id, target_id, joining, args) {
            return status;
        }

        // 1. Validate availability against a throwaway issuer-specific
        //    `pie_menu` probe (CoW World clone, zero side effects on shared
        //    state) so stale, unavailable, or forged picks and join offers are
        //    rejected cleanly and join offers retain their exact running flags.
        let matched_entry = {
            let mut probe_ctx = ctx.clone();
            probe_ctx.active_player_override = Some(issuer);
            let player_rotation = probe_ctx
                .session
                .players
                .get(&issuer)
                .map(|p| p.camera_rotation.quarter_turns())
                .unwrap_or_else(|| probe_ctx.host_camera_rotation());
            let probe_coop = RefCell::new(probe_ctx);
            let probe_sounds = RefCell::new(Vec::new());
            let probe_names = RefCell::new(self.character_names.clone());
            let probe_interp = Interpreter {
                sounds: Some(&probe_sounds),
                view_rotation: player_rotation,
                view_centre: None,
                character_names: Some(&probe_names),
                default_character_name: Some(&self.default_character_name),
                architecture_prices: Some(&self.architecture_prices),
                active_family: self.coop_active_family(),
                coop: Some(&probe_coop),
                ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
            };
            let mut throwaway_world = self.world.clone();
            let (probe_caller, probe_clicked) = if joining {
                let Ok(origin_sim) = u16::try_from(args[2]) else {
                    return CoopCommandStatus::Refused(format!(
                        "invalid join origin Sim ID {}",
                        args[2]
                    ));
                };
                if origin_sim == 0 {
                    return CoopCommandStatus::Refused("join action missing origin Sim ID".into());
                }
                (origin_sim, sim_id)
            } else {
                (sim_id, target_id)
            };
            let entries =
                match probe_interp.pie_menu(&mut throwaway_world, probe_caller, probe_clicked) {
                    Ok(entries) => entries,
                    Err(fault) => return CoopCommandStatus::Refused(fault.to_string()),
                };
            let want_join = if joining { 1 } else { 0 };
            entries.into_iter().find(|entry| {
                entry.action.caller == sim_id as i16
                    && entry.action.target == target_id as i16
                    && entry.action.table_index == menu as i32
                    && (entry.action.join != 0) == (want_join != 0)
                    && entry.action.args == args
            })
        };

        let Some(entry) = matched_entry else {
            return CoopCommandStatus::Refused(format!(
                "interaction (sim={sim_id}, target={target_id}, menu={menu}, joining={joining}) \
                 is not currently offered"
            ));
        };

        // 2. Stage `(mut world, coop_cell)` with `issuer` recorded as activity
        //    owner BEFORE running `interpreter.pick` so any `at_once` script
        //    observes the new owner. Commit ONLY on `Ok(Some(uid))` so a failed
        //    at-once check or full queue (`Ok(None)`) never leaks RNG draws,
        //    check-tree mutations, or phantom ownership into shared state.
        let target_lead = u16::try_from(entry.action.target).ok().unwrap_or(target_id);
        let mut staged_ctx = ctx.clone();
        staged_ctx.record_activity_owner(sim_id, issuer);
        staged_ctx.record_activity_owner(target_id, issuer);
        staged_ctx.record_activity_owner(target_lead, issuer);

        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(staged_ctx);
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        match interpreter.pick(&mut world, sim_id, entry.action) {
            Ok(Some(uid)) => {
                self.world = world;
                self.character_names = character_names.into_inner();
                *ctx = coop_cell.into_inner();
                CoopCommandStatus::QueuedInteraction { uid: Some(uid) }
            }
            Ok(None) => CoopCommandStatus::QueuedInteraction { uid: None },
            Err(fault) => CoopCommandStatus::Refused(fault.to_string()),
        }
    }

    /// Refuses a [`Command::SimActionPick`] whose Sim, target or (for a join)
    /// origin Sim is an object parked off the lot at [`PARKED`]: a factory's
    /// or a removal's helper, or a person who is not on the lot. The lot
    /// never draws such an object, so no player can click it, and some of
    /// their menus fault when run that way (#458: a Scold whose stack object
    /// is 0, native error 0x34), which halts a strict co-op lot for every
    /// peer. The command came over the wire, so it is refused before its
    /// menu is even listed, the same on every peer.
    fn refuse_parked_pick(
        &self,
        sim_id: u16,
        target_id: u16,
        joining: bool,
        args: [i16; 4],
    ) -> Option<CoopCommandStatus> {
        let origin = joining
            .then(|| u16::try_from(args[2]).ok())
            .flatten()
            .map(|id| ("join origin Sim", id));
        [("Sim", sim_id), ("target", target_id)]
            .into_iter()
            .chain(origin)
            .find(|&(_, id)| {
                self.world
                    .objects
                    .get(&id)
                    .is_some_and(|object| object.position[..2] == PARKED)
            })
            .map(|(role, id)| {
                CoopCommandStatus::Refused(format!(
                    "{role} {id} is parked off the lot at [-16, -16], where no player can pick it"
                ))
            })
    }

    pub(super) fn cancel_with_coop(
        &mut self,
        person: u16,
        uid: i32,
        ctx: &mut CoopVmContext,
    ) -> Result<bool, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let coop_cell = RefCell::new(ctx.clone());
        let interpreter = self.coop_interpreter(&sounds, &character_names, &coop_cell);
        let mut world = self.world.clone();
        let counts = interpreter
            .cancel(&mut world, person, uid)
            .map_err(OrderError::Refused)?;
        self.world = world;
        self.character_names = character_names.into_inner();
        *ctx = coop_cell.into_inner();
        Ok(counts)
    }
}

impl Lot {
    /// Runs a throwaway per-player pie-menu availability check for `player`'s
    /// currently selected Sim on `target` (`docs/vision.md` lines 174–176).
    ///
    /// Takes `&self`, running all check trees against a throwaway CoW clone of
    /// [`World`] with `player`'s selected Sim and `camera_rotation` so random
    /// draws and scratch mutations never touch the shared simulation.
    pub fn coop_pie_menu(&self, player: PlayerId, target: u16) -> Result<Menu, OrderError> {
        let ctx = self.coop.as_ref().ok_or_else(|| {
            OrderError::Refused(crate::Fault {
                object: target,
                at: None,
                trap: crate::Trap::invalid("co-op context is not attached".into()),
            })
        })?;
        let sim_id = ctx
            .session
            .players
            .get(&player)
            .and_then(|p| p.selected_sim)
            .ok_or_else(|| {
                OrderError::Refused(crate::Fault {
                    object: target,
                    at: None,
                    trap: crate::Trap::invalid(format!("{player} has no selected Sim")),
                })
            })?;
        self.coop_pie_menu_for_sim(player, sim_id, target)
    }

    /// Runs a throwaway per-player pie-menu availability check for `sim_id` on
    /// `target` under `player`'s co-op context (`&self`: never mutates the
    /// shared simulation).
    pub fn coop_pie_menu_for_sim(
        &self,
        player: PlayerId,
        sim_id: u16,
        target: u16,
    ) -> Result<Menu, OrderError> {
        self.ready()?;
        let ctx = self.coop.as_ref().ok_or_else(|| {
            OrderError::Refused(crate::Fault {
                object: sim_id,
                at: None,
                trap: crate::Trap::invalid("co-op context is not attached".into()),
            })
        })?;
        let mut probe_ctx = ctx.clone();
        probe_ctx.active_player_override = Some(player);
        let player_rotation = probe_ctx
            .session
            .players
            .get(&player)
            .map(|p| p.camera_rotation.quarter_turns())
            .unwrap_or_else(|| probe_ctx.host_camera_rotation());
        let coop_cell = RefCell::new(probe_ctx);
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            sounds: Some(&sounds),
            view_rotation: player_rotation,
            view_centre: None,
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            architecture_prices: Some(&self.architecture_prices),
            active_family: self.coop_active_family(),
            coop: Some(&coop_cell),
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut throwaway_world = self.world.clone();
        let entries = interpreter
            .pie_menu(&mut throwaway_world, sim_id, target)
            .map_err(OrderError::Refused)?;
        Ok(Menu {
            entries,
            sounds: sounds.into_inner(),
        })
    }

    /// The prompt of the dialog that does not stop the game `caller` shows
    /// in co-op, if it still shows `operands` ([`NonModalPrompts`]): what
    /// [`Command::AnswerNonModalPrompt`] names. None outside co-op.
    pub fn coop_non_modal_prompt(&self, caller: u16, operands: [u8; 8]) -> Option<u64> {
        self.coop
            .as_ref()?
            .non_modal_prompts
            .prompt(caller, operands)
    }
}
