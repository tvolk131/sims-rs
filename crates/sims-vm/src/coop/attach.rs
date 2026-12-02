//! Attaching a co-op session to a lot and detaching it.

use super::*;

impl Lot {
    /// Seeds a freshly created [`SessionState`] from this loaded lot's initial
    /// host selection, camera rotation, speed, and fixed session globals
    /// (`Free Will`, `Current Language`, `Machine Level`).
    ///
    /// Calling this on the host before starting a co-op session ensures the
    /// initial host state matches single-player load state with zero selection
    /// or speed churn on tick 1.
    pub fn sync_initial_coop_session(&self, session: &mut SessionState) {
        if let Some(host) = session.players.get_mut(&session.host_id) {
            host.selected_sim = self.world.selected();
            host.camera_rotation = CameraRotation::new(self.view_rotation);
        }
        session.config.free_will = self
            .world
            .globals
            .get(GLOBAL_FREE_WILL)
            .copied()
            .unwrap_or(1)
            != 0;
        session.config.sim_language = self
            .world
            .globals
            .get(GLOBAL_LANGUAGE)
            .copied()
            .unwrap_or(1);
        session.config.machine_level = self
            .world
            .globals
            .get(GLOBAL_MACHINE_LEVEL)
            .copied()
            .unwrap_or(2);
        session.time.speed = SimSpeed::new(self.world.speed());
    }

    /// Builds default co-op [`BuildPrices`] from this lot's loaded surface
    /// catalogs (`self.surfaces`) and built-in wall style prices.
    ///
    /// For full built-in floor/wallpaper pricing from `GameData/Build.iff`,
    /// construct [`BuildPrices`] via [`build_prices_from_install`] and pass it
    /// to [`CoopVmContext::with_build_prices`].
    pub fn default_coop_build_prices(&self) -> BuildPrices {
        default_build_prices_from_surfaces(&self.surfaces)
    }

    /// Attaches a co-op [`SessionState`] to this lot, installing the
    /// authoritative co-op [`Frames`] schedule, suppressing single-player
    /// Tutorial/Help System controllers, enabling interactive blocking dialog
    /// waits (`Lot::wait_for_answers`), and synchronizing fixed session globals,
    /// host camera rotation, host selection, mode, pause, and speed.
    ///
    /// Note: without an [`Install`] handle, built-in floor/wallpaper prices from
    /// `GameData/Build.iff` are not populated (only plug-in `.flr`/`.wll` prices
    /// and wall style prices are loaded), and co-op Build edits referencing
    /// unpriced built-in patterns are refused deterministically. For full
    /// install-backed pricing, use [`Self::attach_coop_with_install`].
    pub fn attach_coop(&mut self, session: SessionState) -> Result<(), OrderError> {
        self.attach_coop_context(CoopVmContext::new(session))
    }

    /// Attaches a co-op [`SessionState`] to this lot with full catalog
    /// [`BuildPrices`] loaded from `install` (`GameData/Build.iff`) and
    /// `self.surfaces`.
    pub fn attach_coop_with_install(
        &mut self,
        session: SessionState,
        install: &Install,
    ) -> Result<(), OrderError> {
        let prices = build_prices_from_install(install, &self.surfaces);
        self.attach_coop_context(CoopVmContext::new(session).with_build_prices(prices))
    }

    /// Attaches a preconfigured [`CoopVmContext`] to this lot.
    pub fn attach_coop_context(&mut self, mut ctx: CoopVmContext) -> Result<(), OrderError> {
        self.ready()?;
        if self
            .world
            .globals
            .get(GLOBAL_TUTORIAL)
            .copied()
            .unwrap_or(0)
            != 0
        {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "tutorial lots are single-player only and cannot be attached in co-op mode"
                        .into(),
                ),
            }));
        }
        if ctx.build_prices.styles.is_empty()
            && ctx.build_prices.floors.is_empty()
            && ctx.build_prices.walls.is_empty()
        {
            ctx.build_prices = self.default_coop_build_prices();
        }
        self.wait_for_answers();
        self.frames = ctx.frames.clone();
        self.disable_coop_tutorial_and_help();
        self.sanitize_session_selections(&mut ctx.session);
        self.enforce_emergency_live_mode(&mut ctx.session);
        self.sync_world_from_session(&mut ctx, true)?;
        ctx.non_modal_prompts.sync(&self.non_modal_dialogs());
        self.deferred_offline_sync = None;
        self.coop = Some(ctx);
        Ok(())
    }

    /// Deterministically parks single-player Tutorial and Help System
    /// controllers (non-person objects whose linked library uses opcode 10
    /// `Tutorial` or opcode 34 `UI Effect`, per `docs/vision.md` line 153) so
    /// single-player help prompts never pause a co-op lot.
    pub(super) fn disable_coop_tutorial_and_help(&mut self) {
        let mut parked_ids = BTreeSet::new();
        for (&id, obj) in &self.world.objects {
            if obj.person.is_some() {
                continue;
            }
            let Some(def) = self.catalog.object(obj.guid) else {
                continue;
            };
            let Some(library) = self.program.libraries.get(&def.resource) else {
                continue;
            };
            let is_tutorial_or_help = library.behaviors.values().any(|beh| {
                beh.instructions
                    .iter()
                    .any(|ins| ins.opcode == OPCODE_TUTORIAL || ins.opcode == OPCODE_UI_EFFECT)
            });
            if is_tutorial_or_help {
                parked_ids.insert(id);
            }
        }
        if parked_ids.is_empty() {
            return;
        }
        for &id in &parked_ids {
            if let Some(obj) = self.world.objects.get_mut(&id) {
                obj.set_flags(SCHEDULER_READY, false);
            }
            if self.world.event_owner == id {
                self.world.event_owner = 0;
            }
        }
        self.world
            .dialogs
            .records
            .retain(|rec| !parked_ids.contains(&rec.caller));
    }

    /// Detaches and returns the active [`CoopVmContext`], restoring
    /// single-player execution (`coop == None`) and reconciling global 17 to
    /// the session's committed manual pause state.
    pub fn detach_coop(&mut self) -> Option<CoopVmContext> {
        self.detach_coop_with_local_mode(None)
    }

    /// Like [`Lot::detach_coop`], also reconciling the detached lot to the
    /// local player's committed [`PanelMode`] (e.g. restoring Live when another
    /// player held Buy/Build, or applying a local Buy/Build switch that
    /// committed while a blocking dialog froze the VM). When a blocking dialog
    /// has frozen `self.world`, both the mode and manual pause state are
    /// deferred until the interrupted dialog tick finishes replaying offline.
    pub fn detach_coop_with_local_mode(
        &mut self,
        local_mode: Option<PanelMode>,
    ) -> Option<CoopVmContext> {
        let ctx = self.coop.take()?;
        let manual_pause =
            ctx.session.time.explicit_pause && !ctx.session.time.explicit_pause_is_focus;
        if ctx.frozen_dialog.is_some() || self.has_pending_dialog() || self.answered {
            self.deferred_offline_sync = Some(crate::boot::DeferredOfflineSync {
                manual_pause,
                mode: local_mode,
            });
        } else {
            self.deferred_offline_sync = None;
            if let Some(mode) = local_mode
                && self.mode() != mode
                && self.set_mode(mode).is_err()
            {
                crate::buy::write_mode_global(&mut self.world, mode);
            }
            sync_pause_global(&mut self.world, manual_pause);
        }
        Some(ctx)
    }

    /// Read-only access to the attached [`CoopVmContext`], if any.
    pub fn coop(&self) -> Option<&CoopVmContext> {
        self.coop.as_ref()
    }

    /// Mutable access to the attached [`CoopVmContext`], if any.
    pub fn coop_mut(&mut self) -> Option<&mut CoopVmContext> {
        self.coop.as_mut()
    }
}
