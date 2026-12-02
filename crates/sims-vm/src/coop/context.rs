//! The co-op context a lot carries: frozen dialog ticks, forks, non-modal prompts, command statuses, batch reports and errors.

use super::*;

/// Complete frozen pre-tick co-op inputs preserved across every blocking modal
/// dialog in an interrupted tick (and through answered-but-paused states and
/// snapshots) so live replay and snapshot restore always execute the exact
/// same interrupted tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FrozenDialogTick {
    pub session: SessionState,
    pub activity_owners: BTreeMap<u16, PlayerId>,
    pub free_will: bool,
    /// Players who issued an accepted `Command::SelectPerson` while this
    /// interrupted tick remained frozen; post-replay merge never overwrites
    /// their explicit choice even if they reselected the original Sim.
    pub intervening_selections: BTreeSet<PlayerId>,
}

impl FrozenDialogTick {
    pub(super) fn digest(&self) -> [u8; 32] {
        #[derive(Serialize)]
        struct Canonical<'a> {
            session_fp: StateFingerprint,
            activity_owners: &'a BTreeMap<u16, PlayerId>,
            free_will: bool,
            intervening_selections: &'a BTreeSet<PlayerId>,
        }
        let body = postcard::to_allocvec(&Canonical {
            session_fp: self.session.session_fingerprint(),
            activity_owners: &self.activity_owners,
            free_will: self.free_will,
            intervening_selections: &self.intervening_selections,
        })
        .expect("FrozenDialogTick postcard serialization is infallible");
        let mut h = Sha256::new();
        h.update(b"sims-vm/coop-frozen-dialog/v2\0");
        h.update(&body);
        h.finalize().into()
    }
}

/// A warm fork of a co-op lot ([`Lot::fork_coop`]), which only
/// [`Lot::restore_coop_fork`] takes: the lot's in-memory save and its
/// co-op context, taken together when the lot could be forked.
#[derive(Clone)]
pub struct CoopFork {
    pub(super) saved: Saved,
    pub(super) ctx: CoopVmContext,
}

/// Co-op multiplayer context attached to a [`Lot`] / [`Interpreter`].
///
/// Always `None` in single-player so single-player execution stays 100%
/// bit-for-bit identical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoopVmContext {
    /// Deterministic shared co-op session state.
    pub session: SessionState,
    /// Maps an object/Sim ID to the player whose command most recently started
    /// an activity involving it (used to answer *"Who is the player's Sim?"*
    /// for Global 3 and per-player camera rotation on non-Sim activity scripts).
    pub activity_owners: BTreeMap<u16, PlayerId>,
    /// Next deterministic blocking modal [`DialogId`] to allocate.
    pub next_dialog_id: u64,
    /// Currently open blocking modal dialog awaiting first-answer-wins, if any.
    pub active_dialog: Option<DialogId>,
    /// Currently open blocking special panel (`Dialog` kinds `5..=15`) awaiting
    /// first-answer-wins, if any.
    pub active_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    /// Frozen pre-tick inputs for an interrupted dialog tick (preserved across
    /// every dialog in the tick and through answered-but-paused states until
    /// replay completes).
    pub(crate) frozen_dialog: Option<FrozenDialogTick>,
    /// Deferred `Command::SetSpeed` received while a blocking dialog froze
    /// `self.world`, applied as soon as the dialog replay completes.
    pub(crate) pending_speed_sync: bool,
    /// Authoritative co-op frame draw schedule installed on every peer so
    /// animator/room/outfit side effects of drawing never diverge after resync.
    pub frames: Frames,
    /// Optional authoritative lot-coordinate tile `[tx, ty]` used as the
    /// portrait search start in co-op mode (never influenced by local camera
    /// panning or per-player rotation). `None` uses tile-independent search.
    pub portrait_anchor: Option<[i8; 2]>,
    /// Shared Architecture pricing table used for co-op Build Mode edits.
    pub build_prices: BuildPrices,
    /// Whether [`Lot::apply_coop_batch`] steps in play mode (`Lot::step_play`)
    /// instead of strict mode (`Lot::step`). Defaults to `false`.
    pub play_mode: bool,
    /// Temporary per-player override active only during throwaway local checks
    /// (such as [`Lot::coop_pie_menu`]) so check trees see that exact player's
    /// selected Sim and camera rotation.
    pub(crate) active_player_override: Option<PlayerId>,
    /// The identity of each dialog that does not stop the game shown now
    /// ([`NonModalPrompts`]).
    pub non_modal_prompts: NonModalPrompts,
    /// Every object deleted since [`Lot::apply_coop_batch`] last took them,
    /// in deletion order ([`CoopVmContext::remove_object`]). The batch
    /// moves the ones its commands and its mode change deleted to the
    /// lot's [`Lot::take_removed`], before it steps, and drops the step's,
    /// whose `0x87` reaches the UI through [`Update::ui_effects`]. It is not
    /// hashed.
    pub(crate) removals: Vec<u16>,
}

/// The identity of each dialog that does not stop the game shown in co-op,
/// one per prompt, which [`Command::AnswerNonModalPrompt`] names.
///
/// A choice is shown again every tick its caller runs, each time as a new
/// record with the same operands, so neither the record nor its operands
/// tell one prompt from the same prompt asked again after an answer. The
/// table is shared simulation state: after every completed tick (and when
/// co-op attaches) each caller's first shown record keeps its prompt if it
/// still has the operands the prompt was for, or takes the next one; an
/// applied answer ends its caller's prompt, so a record shown after it,
/// even with the same operands, is a new prompt that a late answer does
/// not reach. Every peer applies the same batches to the same records, so
/// every peer numbers them alike; the table is in the co-op fingerprint
/// and the co-op snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NonModalPrompts {
    /// The last prompt given (0 before the first).
    last: u64,
    /// Each caller's shown prompt: the operands it was for and its number.
    shown: BTreeMap<u16, ([u8; 8], u64)>,
}

impl NonModalPrompts {
    /// The prompt `caller` shows, if it still shows `operands`.
    pub fn prompt(&self, caller: u16, operands: [u8; 8]) -> Option<u64> {
        self.shown
            .get(&caller)
            .filter(|(shown, _)| *shown == operands)
            .map(|&(_, prompt)| prompt)
    }

    /// Brings the table up to `shown` (the records shown now, in the
    /// registry's order).
    pub(super) fn sync(&mut self, shown: &[crate::NonModalDialog]) {
        let mut next = BTreeMap::new();
        for dialog in shown {
            if next.contains_key(&dialog.caller) {
                continue;
            }
            let prompt = match self.shown.get(&dialog.caller) {
                Some(&(operands, prompt)) if operands == dialog.operands => prompt,
                _ => {
                    self.last = self.last.saturating_add(1);
                    self.last
                }
            };
            next.insert(dialog.caller, (dialog.operands, prompt));
        }
        self.shown = next;
    }

    /// Ends `caller`'s prompt: it was answered.
    pub(super) fn answered(&mut self, caller: u16) {
        self.shown.remove(&caller);
    }
}

impl CoopVmContext {
    /// Creates a new co-op VM context wrapping `session` with the authoritative
    /// default [`Frames`] schedule.
    pub fn new(session: SessionState) -> Self {
        Self {
            session,
            activity_owners: BTreeMap::new(),
            next_dialog_id: 1,
            active_dialog: None,
            active_special_panel: None,
            frozen_dialog: None,
            pending_speed_sync: false,
            frames: Frames::default(),
            portrait_anchor: None,
            build_prices: BuildPrices::default(),
            play_mode: false,
            active_player_override: None,
            non_modal_prompts: NonModalPrompts::default(),
            removals: Vec::new(),
        }
    }

    /// Configures whether [`Lot::apply_coop_batch`] runs in play mode.
    pub fn with_play_mode(mut self, play_mode: bool) -> Self {
        self.play_mode = play_mode;
        self
    }

    /// Sets the authoritative co-op [`Frames`] draw schedule.
    pub fn with_frames(mut self, frames: Frames) -> Self {
        self.frames = frames;
        self
    }

    /// Sets the authoritative lot-coordinate portrait search anchor `[tx, ty]`.
    pub fn with_portrait_anchor(mut self, anchor: Option<[i8; 2]>) -> Self {
        self.portrait_anchor = anchor;
        self
    }

    /// Sets the authoritative catalog [`BuildPrices`] table for co-op Build
    /// Mode edits (e.g. from [`build_prices_from_install`]).
    pub fn with_build_prices(mut self, prices: BuildPrices) -> Self {
        self.build_prices = prices;
        self
    }

    /// Records that `player` initiated an activity on `object_id`.
    pub fn record_activity_owner(&mut self, object_id: u16, player: PlayerId) {
        if object_id != 0 {
            self.activity_owners.insert(object_id, player);
        }
    }

    /// Removes a deleted object/Sim from `activity_owners` and clears any
    /// player selection pointing to it.
    pub fn remove_object(&mut self, id: u16) {
        self.removals.push(id);
        self.activity_owners.remove(&id);
        self.session.apply_script_selection_change(id, None);
    }

    /// Returns all unique Sim IDs currently selected by any player, in
    /// deterministic ascending order.
    pub fn selected_sims(&self) -> Vec<u16> {
        let mut sims = BTreeSet::new();
        for player in self.session.players.values() {
            if let Some(sim) = player.selected_sim {
                sims.insert(sim);
            }
        }
        sims.into_iter().collect()
    }

    /// Resolves a script read of Global 3 (`Selected Person ID`) according to
    /// `docs/vision.md` lines 155–168:
    ///
    /// 1. During a throwaway per-player check (`active_player_override`),
    ///    returns that player's selected Sim.
    /// 2. *"Am I the selected Sim?"*: when a Sim's own script (`me` is a
    ///    person) reads Global 3 and **any** player has `me` selected, returns
    ///    `me` so every player's Sim behaves identically to a selected Sim.
    /// 3. *"Who is the player's Sim?"*: otherwise resolves the most relevant
    ///    player's selected Sim — the player whose command started an activity
    ///    on `me`, then `stack_object`, then whichever player currently selects
    ///    `stack_object`, falling back to the host's selected Sim.
    pub fn resolve_global_3(&self, world: &World, me: u16, stack_object: i16) -> i16 {
        if let Some(player_id) = self.active_player_override {
            return self
                .session
                .players
                .get(&player_id)
                .and_then(|p| p.selected_sim)
                .map_or(0, |id| id as i16);
        }

        let me_is_person = world.objects.get(&me).is_some_and(|o| o.person.is_some());
        if me_is_person && self.session.is_sim_selected_by_any(me) {
            return me as i16;
        }

        let stack_u16 = u16::try_from(stack_object).ok().filter(|&id| id != 0);
        let actor_player = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            .or_else(|| {
                stack_u16.and_then(|id| {
                    self.session
                        .players
                        .values()
                        .find(|p| p.selected_sim == Some(id))
                        .map(|p| p.player_id)
                })
            });

        self.session
            .selected_sim_for_activity(actor_player)
            .map_or(0, |id| id as i16)
    }

    /// Applies a script-driven write to Global 3 (`docs/vision.md` lines
    /// 169–171, e.g. *Magic – Kid To Adult Backfire*).
    ///
    /// Updates every player who currently had the affected Sim selected
    /// (preferring `me` if it is a person, then `stack_object` if it is a
    /// person), falling back to the activity owner and finally the host.
    /// Returns the list of affected [`PlayerId`]s.
    pub fn write_global_3(
        &mut self,
        world: &World,
        me: u16,
        stack_object: i16,
        value: i16,
    ) -> Vec<PlayerId> {
        let new_sim = u16::try_from(value)
            .ok()
            .filter(|&id| id != 0 && world.objects.get(&id).is_some_and(|o| o.person.is_some()));
        if let Some(player_id) = self.active_player_override {
            if let Some(player) = self.session.players.get_mut(&player_id) {
                player.selected_sim = new_sim;
                return vec![player_id];
            }
            return Vec::new();
        }

        let me_is_person = world.objects.get(&me).is_some_and(|o| o.person.is_some());
        let stack_u16 = u16::try_from(stack_object).ok().filter(|&id| id != 0);
        let stack_is_person = stack_u16
            .and_then(|id| world.objects.get(&id))
            .is_some_and(|o| o.person.is_some());

        if me_is_person {
            let updated = self.session.apply_script_selection_change(me, new_sim);
            if !updated.is_empty() {
                return updated;
            }
        }
        if stack_is_person && let Some(target_sim) = stack_u16 {
            let updated = self
                .session
                .apply_script_selection_change(target_sim, new_sim);
            if !updated.is_empty() {
                return updated;
            }
        }
        if let Some(owner) = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            && let Some(player) = self.session.players.get_mut(&owner)
        {
            player.selected_sim = new_sim;
            return vec![owner];
        }
        let host = self.session.host_id;
        if let Some(player) = self.session.players.get_mut(&host) {
            player.selected_sim = new_sim;
            return vec![host];
        }
        Vec::new()
    }

    /// Resolves per-player `camera_rotation` (`0..=3`) for a script or
    /// simulation query on behalf of `me` (`docs/vision.md` lines 130–134).
    ///
    /// - For a **person** (`me` is a Sim): strictly resolves via
    ///   [`SessionState::camera_rotation_for_sim`], using the rotation of the
    ///   player selecting `me` (lowest [`PlayerId`] tie-breaker) and falling
    ///   back directly to the host's rotation if `me` is unselected.
    /// - For a **non-person** script: resolves via the player selecting
    ///   `stack_object` or owning the activity on `me`/`stack_object`, falling
    ///   back to the host's rotation.
    pub fn resolve_camera_rotation(&self, world: &World, me: u16, stack_object: Option<i16>) -> u8 {
        if let Some(player_id) = self.active_player_override {
            if let Some(player) = self.session.players.get(&player_id) {
                return player.camera_rotation.quarter_turns();
            }
            return self.host_camera_rotation();
        }

        if world.objects.get(&me).is_some_and(|o| o.person.is_some()) {
            return self.session.camera_rotation_for_sim(me).quarter_turns();
        }

        let stack_u16 = stack_object
            .and_then(|id| u16::try_from(id).ok())
            .filter(|&id| id != 0);
        if let Some(stack_id) = stack_u16
            && world
                .objects
                .get(&stack_id)
                .is_some_and(|o| o.person.is_some())
            && self.session.is_sim_selected_by_any(stack_id)
        {
            return self
                .session
                .camera_rotation_for_sim(stack_id)
                .quarter_turns();
        }

        if let Some(owner) = self
            .activity_owners
            .get(&me)
            .copied()
            .or_else(|| stack_u16.and_then(|id| self.activity_owners.get(&id).copied()))
            && let Some(player) = self.session.players.get(&owner)
        {
            return player.camera_rotation.quarter_turns();
        }

        self.host_camera_rotation()
    }

    /// Returns the host's normalized camera rotation (`0..=3`).
    pub fn host_camera_rotation(&self) -> u8 {
        self.session
            .players
            .get(&self.session.host_id)
            .map(|p| p.camera_rotation.quarter_turns())
            .unwrap_or(0)
    }
}

/// Execution outcome of a single stamped command inside [`Lot::apply_coop_batch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoopCommandStatus {
    /// Command executed cleanly against session/lot state.
    Applied,
    /// `SimActionPick` queued an interaction (or queue was full / at-once
    /// declined -> `None`).
    QueuedInteraction { uid: Option<i32> },
    /// `SimActionCancel` executed (`counted` indicates whether an action matched).
    CancelledInteraction { counted: bool },
    /// Winning `AnswerBlockingDialog` answered the active modal dialog.
    DialogAnswered {
        dialog_id: DialogId,
        winner: PlayerId,
    },
    /// Buy or Build edit committed cleanly.
    BuyBuildApplied,
    /// Rejected deterministically by [`SessionState`] policy (e.g. host lock).
    RejectedBySession(CommandRejectReason),
    /// Ignored deterministically by [`SessionState`] (e.g. losing dialog race).
    IgnoredBySession(CommandIgnoreReason),
    /// Gameplay command could not execute while a blocking modal dialog awaits
    /// answer or replay.
    IgnoredWhileDialogPending,
    /// Command was refused cleanly by the lot without halting the session.
    Refused(String),
}

/// Result of executing one authoritative lockstep batch on a [`Lot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoopBatchReport {
    /// Lockstep tick number executed.
    pub tick: Tick,
    /// Whether the lot actually stepped a simulation tick (`false` while
    /// paused or waiting on an unanswered blocking dialog).
    pub stepped: bool,
    /// Lot update details when `stepped` is `true` and no blocking dialog
    /// interrupted the tick.
    pub update: Option<Update>,
    /// Newly opened blocking modal dialog if stepping hit an unanswered dialog.
    pub opened_dialog: Option<(DialogId, Shown)>,
    /// Newly opened blocking special panel (`Dialog` kinds `5..=15`) if stepping
    /// hit an unanswered special panel.
    pub opened_special_panel: Option<(DialogId, ShownSpecialPanel)>,
    /// Per-command deterministic outcomes in exact batch sequence order.
    pub command_results: Vec<(StampedCommand, CoopCommandStatus)>,
    /// Any player selections altered by scripts (including immediate at-once /
    /// cancel callbacks and end-of-update reselection) during this batch.
    pub script_selection_changes: Vec<(PlayerId, Option<u16>)>,
    /// Sound requests emitted by synchronous lockstep commands (such as
    /// [`Command::TriggerEventOwnerIcon`]) before the tick step.
    pub command_sounds: Vec<crate::SoundEvent>,
    /// UI Effect requests emitted by synchronous lockstep commands before the
    /// tick step.
    pub command_ui_effects: Vec<crate::UiEffectEvent>,
    /// Cutaway/light mask rebuild bitmask from synchronous lockstep commands.
    pub command_masks_rebuilt: u8,
    /// Callers whose informing non-modal dialogs were promoted to `SHOWN` by a
    /// synchronous lockstep command (such as [`Command::TriggerEventOwnerIcon`]).
    pub command_non_modal_shown: Vec<u16>,
    /// Deterministic VM world hash after this batch (pass to
    /// `LockstepNode::report_local_tick`).
    pub world_hash: [u8; 32],
    /// Combined [`StateFingerprint`] matching `session.combined_fingerprint(world_hash)`.
    pub state_fingerprint: StateFingerprint,
}

/// Error returned by co-op batch execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoopError {
    /// [`Lot::attach_coop`] has not been called on this lot.
    NotAttached,
    /// Lockstep [`SessionState::apply_batch`] or continuity validation rejected
    /// the batch.
    Session(SessionError),
    /// Simulation tick failed fatally.
    Step(StepError),
    /// Lot was not ready to attach or execute co-op commands.
    Order(OrderError),
}

impl fmt::Display for CoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAttached => f.write_str("co-op VM context is not attached to this lot"),
            Self::Session(e) => write!(f, "co-op session error: {e}"),
            Self::Step(e) => write!(f, "co-op step error: {e}"),
            Self::Order(e) => write!(f, "co-op order error: {e}"),
        }
    }
}

impl std::error::Error for CoopError {}

impl From<SessionError> for CoopError {
    fn from(e: SessionError) -> Self {
        Self::Session(e)
    }
}

impl From<StepError> for CoopError {
    fn from(e: StepError) -> Self {
        Self::Step(e)
    }
}

impl From<OrderError> for CoopError {
    fn from(e: OrderError) -> Self {
        Self::Order(e)
    }
}
