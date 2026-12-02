//! Starting a session as host or joiner, and leaving and shutting it down.

use super::*;

impl CoopController {
    /// Starts hosting over real `iroh` asynchronously on a background Tokio
    /// runtime (zero blocking on the `winit` UI thread).
    pub fn start_host_iroh_async(
        &mut self,
        install_root: PathBuf,
        options: CoopStartOptions,
    ) -> Result<(), String> {
        if self.is_active_or_starting() {
            return Err("a co-op session is already active or starting".into());
        }
        options
            .session_config
            .validate()
            .map_err(|e| format!("invalid co-op config: {e}"))?;
        let runtime = build_iroh_runtime()?;
        let (tx, rx) = mpsc::channel();
        let iroh_config = options.iroh_config;
        let manifest_override = options.manifest_override;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_bg = Arc::clone(&cancelled);
        let cancelled_task = Arc::clone(&cancelled);
        let handle = runtime.spawn(async move {
            let outcome = async {
                let manifest = match manifest_override {
                    Some(digest) => digest,
                    None => tokio::task::spawn_blocking(move || {
                        build_install_manifest_cancellable(&install_root, &cancelled_bg)
                            .map(|m| m.digest())
                    })
                    .await
                    .map_err(|e| format!("manifest task failed: {e}"))??,
                };
                if cancelled_task.load(Ordering::Relaxed) {
                    return Err("co-op startup cancelled".to_owned());
                }
                let transport = IrohTransport::bind(iroh_config)
                    .await
                    .map_err(|e| format!("could not bind iroh endpoint: {e}"))?;
                Ok((transport, manifest))
            }
            .await;
            let _ = tx.send(outcome);
        });
        self.pending_offline_focus_pause = false;
        self.phase = CoopPhase::Starting(PendingIrohStart {
            is_host: true,
            ticket: None,
            options,
            runtime: Some(runtime),
            abort_handle: handle.abort_handle(),
            cancelled: Arc::clone(&cancelled),
            rx,
            pending_focus_pause: None,
        });
        Ok(())
    }

    /// Validates `ticket` synchronously and starts joining a host over real
    /// `iroh` asynchronously on a background Tokio runtime (zero blocking on
    /// the UI thread).
    pub fn start_join_iroh_async(
        &mut self,
        install_root: PathBuf,
        ticket: String,
        options: CoopStartOptions,
    ) -> Result<(), String> {
        if self.is_active_or_starting() {
            return Err("a co-op session is already active or starting".into());
        }
        let trimmed = ticket.trim().to_owned();
        if let Err(err) = InviteTicket::decode_string(&trimmed) {
            let msg = format!("invalid invite ticket: {err}");
            self.phase = CoopPhase::Failed(ConnectionState::Error(msg.clone()));
            return Err(msg);
        }
        let runtime = build_iroh_runtime()?;
        let (tx, rx) = mpsc::channel();
        let iroh_config = options.iroh_config;
        let manifest_override = options.manifest_override;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_bg = Arc::clone(&cancelled);
        let cancelled_task = Arc::clone(&cancelled);
        let handle = runtime.spawn(async move {
            let outcome = async {
                let manifest = match manifest_override {
                    Some(digest) => digest,
                    None => tokio::task::spawn_blocking(move || {
                        build_install_manifest_cancellable(&install_root, &cancelled_bg)
                            .map(|m| m.digest())
                    })
                    .await
                    .map_err(|e| format!("manifest task failed: {e}"))??,
                };
                if cancelled_task.load(Ordering::Relaxed) {
                    return Err("co-op startup cancelled".to_owned());
                }
                let transport = IrohTransport::bind(iroh_config)
                    .await
                    .map_err(|e| format!("could not bind iroh endpoint: {e}"))?;
                Ok((transport, manifest))
            }
            .await;
            let _ = tx.send(outcome);
        });
        self.pending_offline_focus_pause = false;
        self.phase = CoopPhase::Starting(PendingIrohStart {
            is_host: false,
            ticket: Some(trimmed),
            options,
            runtime: Some(runtime),
            abort_handle: handle.abort_handle(),
            cancelled: Arc::clone(&cancelled),
            rx,
            pending_focus_pause: None,
        });
        Ok(())
    }

    /// Synchronously starts hosting on `lot` using an already-constructed
    /// [`CoopTransport`] (`MemoryMesh` or pre-bound [`IrohBridge`]).
    #[allow(clippy::too_many_arguments)]
    pub fn start_host_with_transport(
        &mut self,
        lot: &mut Lot,
        install: &Install,
        play_mode: bool,
        frames: Frames,
        transport: CoopTransport,
        manifest: ManifestDigest,
        options: CoopStartOptions,
    ) -> Result<(), String> {
        if self.is_active_or_starting() {
            return Err("a co-op session is already active or starting".into());
        }
        options
            .session_config
            .validate()
            .map_err(|e| format!("invalid co-op config: {e}"))?;
        let invite_ticket = transport.invite_ticket_string();
        let endpoint_hint = invite_ticket
            .clone()
            .or_else(|| Some(transport.local_address().0.clone()));
        let mut node = LockstepNode::new_host(
            options.player_name.clone(),
            endpoint_hint,
            manifest,
            options.session_config.clone(),
        );
        lot.sync_initial_coop_session(node.session_mut());
        lot.attach_coop_with_install(node.session().clone(), install)
            .map_err(|e| format!("could not attach co-op VM: {e}"))?;
        if let Some(ctx) = lot.coop_mut() {
            ctx.play_mode = play_mode;
            ctx.frames = frames;
        }
        let mut active = ActiveCoop {
            node,
            transport,
            invite_ticket: invite_ticket.clone(),
            connection: ConnectionState::Hosting {
                invite_ticket: invite_ticket.unwrap_or_else(|| "local-memory-session".to_owned()),
            },
            resync_reason: None,
            resync_progress_ticks: 0,
            time_toast: None,
            host_accum_us: 0,
            drift_count: 0,
            snapshot_restore_count: 0,
            known_names: BTreeMap::new(),
            pending_restage: None,
            prime_report: None,
            pending_local_pauses: VecDeque::new(),
            focus_goal: FocusPauseGoal::Idle,
            window_focused: true,
            focus_rollback_recovery: None,
            wait_batch_before_focus_retry: false,
            last_local_mode: None,
        };
        active.refresh_known_names();
        if options.prime_tick_on_start && active.node.session().current_tick == Tick::ZERO {
            // Prime tick 1 so `current_tick >= 1` and every subsequent joiner
            // receives a verified `"SCOP"` v2 snapshot immediately on `Welcome`.
            let _ = active.node.advance_host_tick(&mut active.transport);
            if let Ok(Some(applied)) = active.node.step_next_tick(true) {
                let report = match lot.apply_coop_batch(&applied, active.node.session_mut()) {
                    Ok(report) => report,
                    Err(e) => {
                        let _ = lot.detach_coop_with_local_mode(None);
                        return Err(format!("co-op prime tick failed: {e}"));
                    }
                };
                let _ = active.node.report_local_tick(
                    &mut active.transport,
                    report.tick,
                    0,
                    Some(report.world_hash),
                );
                active.prime_report = Some(Box::new(report));
            }
        }
        self.pending_offline_focus_pause = false;
        self.phase = CoopPhase::Active(Box::new(active));
        Ok(())
    }

    /// Synchronously begins joining a host at `host_addr` using an
    /// already-constructed [`CoopTransport`] (`MemoryMesh` or pre-bound [`IrohBridge`]).
    pub fn start_join_with_transport(
        &mut self,
        mut transport: CoopTransport,
        host_addr: PeerAddress,
        manifest: ManifestDigest,
        player_name: impl Into<String>,
    ) -> Result<(), String> {
        if self.is_active_or_starting() {
            return Err("a co-op session is already active or starting".into());
        }
        let local_hint = transport
            .invite_ticket_string()
            .or_else(|| Some(transport.local_address().0.clone()));
        transport
            .connect(&host_addr)
            .map_err(|e| format!("could not connect to host: {e}"))?;
        let node = LockstepNode::new_peer(player_name, local_hint, manifest, host_addr);
        let mut active = ActiveCoop {
            node,
            transport,
            invite_ticket: None,
            connection: ConnectionState::Connecting,
            resync_reason: Some("Connecting to host...".to_owned()),
            resync_progress_ticks: 0,
            time_toast: None,
            host_accum_us: 0,
            drift_count: 0,
            snapshot_restore_count: 0,
            known_names: BTreeMap::new(),
            pending_restage: None,
            prime_report: None,
            pending_local_pauses: VecDeque::new(),
            focus_goal: FocusPauseGoal::Idle,
            window_focused: true,
            focus_rollback_recovery: None,
            wait_batch_before_focus_retry: false,
            last_local_mode: None,
        };
        active.refresh_known_names();
        self.pending_offline_focus_pause = false;
        self.phase = CoopPhase::Active(Box::new(active));
        Ok(())
    }
}

impl CoopController {
    /// Gracefully leaves any active session (sending `Goodbye`), detaches
    /// `lot.detach_coop()`, and cleanly shuts down any `iroh` endpoint and
    /// Tokio worker runtime synchronously (blocking up to bounded drain/close
    /// timeouts so tests and process exit leave zero background threads).
    /// Returns whether an attached co-op lot was detached.
    pub fn leave_and_shutdown(&mut self, lot: &mut Lot) -> bool {
        let detached = self.shutdown_active(lot, true);
        self.phase = CoopPhase::Idle;
        detached
    }

    /// Interactive non-blocking leave/cancel for UI buttons: sends `Goodbye`,
    /// detaches `lot.detach_coop()`, and hands endpoint drain/close + runtime
    /// shutdown to a short-lived background teardown thread so the `winit` UI
    /// thread never stalls. Returns whether an attached co-op lot was detached.
    pub fn leave_nonblocking(&mut self, lot: &mut Lot) -> bool {
        let detached = self.shutdown_active(lot, false);
        self.phase = CoopPhase::Idle;
        detached
    }

    pub(super) fn shutdown_active(&mut self, lot: &mut Lot, blocking: bool) -> bool {
        let prev = std::mem::replace(&mut self.phase, CoopPhase::Idle);
        let was_attached = lot.coop().is_some();
        let mut restore_mode: Option<sims_vm::PanelMode> = None;
        match prev {
            CoopPhase::Starting(mut pending) => {
                if pending.pending_focus_pause == Some(true) {
                    self.pending_offline_focus_pause = true;
                }
                if blocking {
                    pending.cancel_blocking();
                } else {
                    pending.cancel_background();
                }
            }
            CoopPhase::Active(mut active) => {
                if !active.window_focused {
                    self.pending_offline_focus_pause = true;
                }
                if was_attached {
                    let session = active.node.session();
                    restore_mode = active
                        .node
                        .local_player_id()
                        .and_then(|id| session.players.get(&id))
                        .map(|p| match p.mode {
                            PlayerMode::Live => sims_vm::PanelMode::Live,
                            PlayerMode::Buy => sims_vm::PanelMode::Buy,
                            PlayerMode::Build => sims_vm::PanelMode::Build,
                        })
                        .or(active.last_local_mode);
                }
                let _ = active.node.leave_gracefully(&mut active.transport);
                if blocking {
                    active.transport.shutdown();
                } else {
                    active.transport.shutdown_background();
                }
            }
            CoopPhase::Idle | CoopPhase::Failed(_) => {}
        }
        // `detach_coop_with_local_mode` atomically reconciles both the local
        // player's committed panel mode and global 17 manual pause state
        // (deferring both until after dialog replay if a blocking dialog froze
        // the VM, and leaving an unattached offline lot completely untouched).
        let _ = lot.detach_coop_with_local_mode(restore_mode);
        was_attached
    }
}
