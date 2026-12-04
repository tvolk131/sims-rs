//! Dialogs the lot's scripts show: reading them, non-modal dialogs, auto answers and blinks.

use super::*;

#[derive(PartialEq, Eq)]
struct FrameSnapshot {
    depth: usize,
    code_owner_type: i16,
    tree: u16,
    node: u16,
    stack_object: i16,
    locals: Vec<i16>,
}

/// Captured non-modal dialog entry held in [`Hud::non_modal_read`]: keeps the
/// caller's stack depth and top frame at capture time so a later context-name
/// refresh only re-reads when the caller is still in that exact same frame.
pub(super) struct CapturedNonModal {
    pub(super) key: (u16, [u8; 8]),
    message: Message,
    rev: u64,
    frame_snapshot: Option<FrameSnapshot>,
}

fn caller_frame_snapshot(world: &World, caller: u16) -> Option<FrameSnapshot> {
    let obj = world.objects.get(&caller)?;
    let top = obj.stack.last()?;
    Some(FrameSnapshot {
        depth: obj.stack.len(),
        code_owner_type: top.code_owner_type,
        tree: top.tree,
        node: top.node,
        stack_object: top.stack_object,
        locals: top.locals.to_vec(),
    })
}

impl Hud {
    /// Updates the native `[control_panel + 0x1ec]` idle-blink flag
    /// (`0x109(1/0)` at `0x4f688e`, or cleared by manual Live-mode speed
    /// clicks at `0x53a5e3..0x53a6e1`).
    pub fn set_idle_speed(&mut self, active: bool) {
        self.idle_speed = active;
    }

    /// Resolves `[control_panel + 0x1ec]` against `world`: `return_speed < 0`
    /// means idle speed has exited (`0x109(0)`), `speed == IDLE` with
    /// `return_speed >= 0` means idle speed is active (`0x109(1)`), and
    /// `return_speed >= 0` with `speed != IDLE` preserves `self.idle_speed`
    /// so scripted `0x10c` speed resets keep state 3 armed while manual
    /// Live-mode speed clicks keep it cleared.
    pub(super) fn effective_idle_speed(&self, world: &World) -> bool {
        if world.return_speed() < 0 {
            false
        } else if world.speed() == sims_sim::speed::IDLE {
            true
        } else {
            self.idle_speed
        }
    }

    /// Microseconds until the next HUD blink timer (`ClockBlink`, modal
    /// text-entry caret, or cheat-console caret) needs a wakeup, or `None`
    /// when no blink is active.
    pub fn next_blink_us(&self, clock_us: u64) -> Option<u64> {
        self.next_blink_us_with_modal(clock_us, false)
    }

    /// Like [`Hud::next_blink_us`], also suppressing future needs-sample
    /// wakeups while `external_modal` reports a `Game`-level `DoModal` loop
    /// (`0x5dab4b`).
    pub(crate) fn next_blink_us_with_modal(
        &self,
        clock_us: u64,
        external_modal: bool,
    ) -> Option<u64> {
        let mut best: Option<u64> = None;
        let mut consider = |us: u64| {
            best = Some(best.map_or(us, |prev| prev.min(us)));
        };
        if let Some(us) = self.clock_blink.next_blink_us(clock_us) {
            consider(us);
        }
        if let Some(us) = self.performance_blink.next_blink_us(clock_us) {
            consider(us);
        }
        if let Some(us) = self.funds_flash.next_us(clock_us) {
            consider(us);
        }
        if self.active_message().is_some_and(|m| m.entry.is_some())
            && let Some(us) = self.dialog_state.next_blink_us(clock_us)
        {
            consider(us);
        }
        if let Some(us) = self.cheat_console.next_blink_us(clock_us) {
            consider(us);
        }
        // The live panel samples the needs on its own clock, paused or not
        // (`0x4ce390`). A sample already due made the advance at this clock
        // mark the frame dirty (`needs_sample_due`), so the redraw pacer owns
        // that deadline; only a later one needs a wakeup.
        // Any `cGZWinMgr::DoModal` loop (`0x5dab4b`) holds `0x4ce390`, so its
        // future sample deadline is not waited for.
        if clock_us > 0
            && self.controls.mode == Mode::Live
            && !self.do_modal_held()
            && !external_modal
            && let Some(ms) = self
                .needs_trend
                .due_in(self.interface_clock.peek((clock_us / 1_000) as u32))
            && ms > 0
        {
            let ms = u64::from(ms);
            consider((ms * 1_000).saturating_sub(clock_us % 1_000).max(1_000));
        }
        best
    }

    /// Syncs the clock controls' shared 500 ms blink timer (`0x53b4b0..0x53b7e7`)
    /// with `world` and the monotonic `clock_us`:
    /// - state 2 (`Paused`): blinks `id::PAUSE` row 0 <-> row 1 whenever
    ///   paused (including outside Live mode, `0x53b58a -> 0x53b5e8`);
    /// - state 3 (`IdleUltra`): armed on `0x109(1)` from Live (`0x53b56f..0x53b57b`,
    ///   even when `return_speed == ULTRA`) or when returning from Pause/non-Live
    ///   with `return_speed != ULTRA` (`0x53b627..0x53b645`); toggles `id::ULTRA`
    ///   selected state every 500 ms when `speed != Ultra` (`0x53b4c9..0x53b4fe`),
    ///   and clears `ultra_lit` (without resetting the timer) on a speed refresh
    ///   such as Special Effect `0x10c` (`0x53b0d3`, `0x53b121..0x53b128`).
    ///
    /// Returns true if either `controls.pause_lit` or `controls.ultra_lit` changed.
    pub fn sync_clock_blink(&mut self, world: &World, clock_us: u64) -> bool {
        self.idle_speed = self.effective_idle_speed(world);
        let speed = hud::speed_for(world);
        let speed_pair = (world.speed(), world.return_speed());
        let changed = self.clock_blink.sync(
            world.paused(),
            self.controls.mode,
            self.idle_speed,
            speed,
            speed_pair,
            clock_us,
        );
        self.controls.pause_lit = self.clock_blink.pause_lit();
        self.controls.ultra_lit = self.clock_blink.ultra_lit();
        // The job panel shown last blinks its performance while the Sim
        // has a job and performance is below 0 (`0x530530..0x5306c6`).
        let blinks = self.items.iter().any(|i| hud::performance_blinks(&i.kind));
        let flipped = self.performance_blink.sync(blinks, clock_us);
        self.controls.performance_lit = self.performance_blink.lit;
        // The funds flash steps when a frame is drawn, so a due step asks
        // for one.
        changed || flipped || self.funds_flash.due(clock_us)
    }

    /// Clears the cached VM dialog and its input state after answering so a
    /// consecutive identical prompt (`(caller, operands)`) initializes fresh
    /// text state (`0x523825..0x523887`).
    pub fn clear_vm_dialog(&mut self) {
        self.remember_anchored_dialog();
        self.covered_dialog_rect = None;
        self.message = None;
        self.disarm_auto_answer();
        self.key_press = None;
        if self.ui_dialog.is_none() {
            self.dialog = None;
            self.dialog_state = DialogState::default();
            self.dialog_fade = DialogFadeState::hidden();
        }
    }

    /// Drops the text read for each non-modal dialog shown: after a
    /// snapshot restore the same record (caller and operands) may show
    /// other text, read again from the restored world.
    pub fn forget_non_modal_text(&mut self) {
        self.non_modal_read.clear();
    }

    /// The non-modal dialog of `key` (its caller and operands) was answered
    /// (in co-op, when the command ran): its widget and the text read for
    /// it go, as `0x4370be` destroys it, so the caller's next identical
    /// prompt is a new widget with fresh input state.
    pub fn close_non_modal(&mut self, key: (u16, [u8; 8])) {
        self.non_modal_read.retain(|entry| entry.key != key);
        if self.message.as_ref().is_some_and(|(_, k)| *k == key) {
            self.clear_vm_dialog();
        }
    }

    /// Reads the dialog `world` waits on, if it changed. The lot's world,
    /// or, while the lot waits for the player, the world as the tick left
    /// it when it showed the dialog.
    ///
    /// A modal dialog comes first. Otherwise it is the first non-modal
    /// dialog still shown whose text was read ([`Hud::read_non_modal_shown`])
    /// or can be read now, so one whose caller's frame is gone does not
    /// hide the others.
    pub fn read_dialog(&mut self, world: &World, assets: &Assets) {
        self.sync_anchor_owner(world);
        self.read_dialog_inner(world, assets, true, None);
    }

    /// Like [`Hud::read_dialog`], passing runtime Make New Character names
    /// captured alongside an `Asking` snapshot so same-tick creations format
    /// immediately without mutating the committed `Faces` cache.
    pub fn read_dialog_with_character_names(
        &mut self,
        world: &World,
        assets: &Assets,
        character_names: &std::collections::BTreeMap<u32, String>,
    ) {
        self.sync_anchor_owner(world);
        self.read_dialog_inner(world, assets, true, Some(character_names));
    }

    /// Reads only already-shown non-modal dialogs (`status == 1`, `operands[7]
    /// & 0x80 != 0`) when the lot is not waiting on a blocking `Asking` prompt,
    /// so an un-promoted `status == 0` (`NEW`) record created mid-command while
    /// paused is never displayed as an un-answerable dialog.
    pub fn read_shown_dialogs(&mut self, world: &World, assets: &Assets) {
        self.sync_anchor_owner(world);
        self.read_dialog_inner(world, assets, false, None);
    }

    fn read_dialog_inner(
        &mut self,
        world: &World,
        assets: &Assets,
        include_new: bool,
        character_names: Option<&std::collections::BTreeMap<u32, String>>,
    ) {
        // What was read of a dialog no longer shown is dropped.
        self.non_modal_read.retain(|entry| {
            world.dialogs.records.iter().any(|r| {
                (if include_new {
                    r.status <= 1
                } else {
                    r.status == 1
                }) && r.operands[7] & 0x80 != 0
                    && (r.caller, r.operands) == entry.key
            })
        });
        let waiting = || {
            world.dialogs.records.iter().filter(move |r| {
                if include_new {
                    r.status <= 1
                } else {
                    r.status == 1 && r.operands[7] & 0x80 != 0
                }
            })
        };
        let modal = waiting().find(|r| r.operands[7] & 0x80 == 0);
        let candidates: Vec<&sims_sim::Dialog> = match modal {
            Some(record) => vec![record],
            None => waiting().collect(),
        };
        if candidates.is_empty() {
            self.disarm_auto_answer();
            self.key_press = None;
            self.remember_anchored_dialog();
            if self.message.take().is_some() && self.ui_dialog.is_none() {
                self.dialog = None;
                self.dialog_fade = DialogFadeState::hidden();
            }
            return;
        }
        let rev = self.dialog_context_rev;
        let same_names = self.message_names_key.0 == rev
            && match character_names {
                Some(names) => &self.message_names_key.1 == names,
                None => self.message_names_key.1.is_empty(),
            };
        for pending in candidates {
            let key = (pending.caller, pending.operands);
            let is_non_modal = pending.operands[7] & 0x80 != 0;
            if self.message.as_ref().is_some_and(|(_, k)| *k == key) {
                if same_names {
                    return;
                }
                // Context names changed since this dialog was first read (e.g.,
                // co-op opened the modal before `drawing.rs` passed
                // `asking.character_names`, or committed names synced after
                // non-modal capture): re-format in place while preserving any
                // typed reply (`entry` / `secondary_entry`), input state, and
                // auto-answer timer. For a captured non-modal dialog, only
                // re-read if the caller is still in the exact same stack frame
                // so an exited informing dialog never picks up a parent or
                // later frame's `$Local`s or code owner.
                let cached_idx = self.non_modal_read.iter().position(|e| e.key == key);
                let frame_matches = if is_non_modal {
                    match cached_idx {
                        Some(idx) => {
                            let snap = caller_frame_snapshot(world, pending.caller);
                            snap.is_some() && snap == self.non_modal_read[idx].frame_snapshot
                        }
                        None => true,
                    }
                } else {
                    true
                };
                if frame_matches
                    && let Some(mut fresh) =
                        self.read_message(world, assets, pending, character_names)
                {
                    if let Some(idx) = cached_idx {
                        self.non_modal_read[idx].message = fresh.clone();
                        self.non_modal_read[idx].rev = rev;
                    }
                    if let Some((shown, _)) = &mut self.message {
                        if shown.entry.is_some() && fresh.entry.is_some() {
                            fresh.entry = shown.entry.clone();
                        }
                        if shown.secondary_entry.is_some() && fresh.secondary_entry.is_some() {
                            fresh.secondary_entry = shown.secondary_entry.clone();
                        }
                        let changed = !same_dialog(shown, &fresh);
                        *shown = fresh;
                        if changed && self.ui_dialog.is_none() {
                            self.dialog = None;
                        }
                    }
                } else if let Some(idx) = cached_idx {
                    self.non_modal_read[idx].rev = rev;
                }
                self.message_names_key = (rev, character_names.cloned().unwrap_or_default());
                return;
            }
            let cached_idx = self.non_modal_read.iter().position(|e| e.key == key);
            let read = match cached_idx {
                Some(idx) if self.non_modal_read[idx].rev == rev => {
                    Some(self.non_modal_read[idx].message.clone())
                }
                Some(idx) => {
                    let snap = caller_frame_snapshot(world, pending.caller);
                    let frame_matches =
                        snap.is_some() && snap == self.non_modal_read[idx].frame_snapshot;
                    if frame_matches
                        && let Some(fresh) =
                            self.read_message(world, assets, pending, character_names)
                    {
                        self.non_modal_read[idx].message = fresh.clone();
                        self.non_modal_read[idx].rev = rev;
                        Some(fresh)
                    } else {
                        self.non_modal_read[idx].rev = rev;
                        Some(self.non_modal_read[idx].message.clone())
                    }
                }
                None => self.read_message(world, assets, pending, character_names),
            };
            if let Some(m) = read {
                self.show_message(m, key);
                self.message_names_key = (rev, character_names.cloned().unwrap_or_default());
                return;
            }
        }
        self.disarm_auto_answer();
        self.key_press = None;
        self.remember_anchored_dialog();
        if self.message.take().is_some() && self.ui_dialog.is_none() {
            self.dialog = None;
            self.dialog_fade = DialogFadeState::hidden();
        }
    }

    /// Reads `record`'s dialog from `world`, or None when it cannot be
    /// read (its caller has no frame, its strings are missing).
    fn read_message(
        &mut self,
        world: &World,
        assets: &Assets,
        record: &sims_sim::Dialog,
        character_names: Option<&std::collections::BTreeMap<u32, String>>,
    ) -> Option<Message> {
        let mut ctx = dialog::DialogContext {
            faces: Some(&self.faces),
            character_names,
            thumbnails: Some(&mut self.thumbnails),
            art: Some(&self.art),
            careers: Some(&self.careers),
            fame: Some(&self.fame),
            families: Some(&self.families),
            ui: self.ui.as_ref(),
            known: Some(&self.known),
            members: &self.members,
        };
        Message::read_with_context(
            world,
            assets.index(),
            assets.catalog(),
            &self.labels,
            record,
            &mut ctx,
        )
        .ok()
        .flatten()
    }

    /// Shows `m`, the dialog of `key` (its caller and operands), as a new
    /// widget: fresh input state and, at `0x436c89`, its timer. A
    /// non-modal dialog that replaces one already laid out is laid out at
    /// once, at the view size last drawn, so a press before the next draw
    /// hits the new widget's rect and dismiss box, not those of the one it
    /// replaced. Any other dialog is laid out when drawn, and the layout
    /// of the one it replaced is dropped, so no press reaches a modal one
    /// before it is seen.
    pub(crate) fn show_message(&mut self, m: Message, key: (u16, [u8; 8])) {
        // The dialog this one replaces is gone (`0x437058`).
        self.remember_anchored_dialog();
        // Under a UI dialog, the new one is not laid out until the cover
        // goes, so it has stood nowhere yet.
        self.covered_dialog_rect = None;
        if self.ui_dialog.is_none() {
            self.dialog_state = DialogState::for_message(&m);
            // Any layout left is the replaced dialog's: a press on it must
            // not answer a modal that has not been seen.
            self.dialog = if !m.presentation.modal && self.dialog.is_some() {
                self.dialog_view_size
                    .and_then(|size| self.lay_out_dialog(size, &m))
            } else {
                None
            };
            self.start_dialog_fade();
        }
        // A key's press belonged to the widget this one replaces.
        self.key_press = None;
        self.auto_answer_status = dialog_timer::auto_answer_status(&key.1, m.presentation.anchored);
        match self.auto_answer_status {
            Some(_) => self.auto_answer.arm(self.last_clock_us),
            None => self.auto_answer.disarm(),
        }
        self.message = Some((m, key));
    }

    /// After an update that showed the non-modal dialogs of `callers`
    /// (`sims_vm::Update::non_modal_shown`), reads each one from `world`
    /// as that update left it, as the original makes the widget then
    /// (`0x436da0`), and then the dialog to show ([`Hud::read_dialog`]).
    ///
    /// A caller shows its choice again each tick it runs, closing the old
    /// widget and making a new one (`0x451552` → `0x437058`). The new one's
    /// timer starts over. When its text differs from the one shown (the
    /// same instruction with other `$Local` values), it replaces it with
    /// fresh input state, so a press held on the old text answers nothing.
    pub fn read_non_modal_shown(&mut self, world: &World, assets: &Assets, callers: &[u16]) {
        for record in &world.dialogs.records {
            if record.status != 1
                || record.operands[7] & 0x80 == 0
                || !callers.contains(&record.caller)
            {
                continue;
            }
            let key = (record.caller, record.operands);
            let Some(m) = self.read_message(world, assets, record, None) else {
                continue;
            };
            let rev = self.dialog_context_rev;
            let frame_snapshot = caller_frame_snapshot(world, record.caller);
            if self
                .message
                .as_ref()
                .is_some_and(|(shown, k)| *k == key && !same_dialog(shown, &m))
            {
                self.show_message(m.clone(), key);
                self.message_names_key = (rev, std::collections::BTreeMap::new());
            }
            match self.non_modal_read.iter_mut().find(|e| e.key == key) {
                Some(kept) => {
                    kept.message = m;
                    kept.rev = rev;
                    kept.frame_snapshot = frame_snapshot;
                }
                None => self.non_modal_read.push(CapturedNonModal {
                    key,
                    message: m,
                    rev,
                    frame_snapshot,
                }),
            }
        }
        self.read_shown_dialogs(world, assets);
        for &caller in callers {
            self.restart_auto_answer(caller);
        }
    }

    pub(super) fn disarm_auto_answer(&mut self) {
        self.auto_answer.disarm();
        self.auto_answer_status = None;
    }

    /// The simulation showed `caller`'s dialog again (a non-modal choice,
    /// which its caller makes again each tick it runs: `0x451552` →
    /// `0x437058`): the new widget's timer starts over with the whole 40 s.
    pub fn restart_auto_answer(&mut self, caller: u16) {
        if self.auto_answer_status.is_some()
            && self
                .message
                .as_ref()
                .is_some_and(|(message, _)| message.caller == caller)
        {
            // A press held on the widget kept holds the timer: its release
            // starts the whole 40 s (`0x524a13`).
            self.auto_answer.restart(self.last_clock_us);
        }
    }

    /// Whether the simulation dialog shown has its 40 s timer running.
    pub fn auto_answer_running(&self) -> bool {
        self.auto_answer.running()
    }

    /// How long until the simulation dialog's timer runs out at
    /// `clock_us`, or None while it does not run: when the host must wake
    /// to press its button, drawn or not.
    pub fn auto_answer_remaining_us(&self, clock_us: u64) -> Option<u64> {
        if self.ui_dialog.is_some() || self.message.is_none() || self.auto_answer_status.is_none() {
            return None;
        }
        self.auto_answer.remaining_us(clock_us)
    }

    /// The simulation dialog shown, as its caller and the Dialog
    /// instruction's operands, if one is read.
    pub fn vm_dialog_key(&self) -> Option<(u16, [u8; 8])> {
        self.message.as_ref().map(|(_, key)| *key)
    }

    /// The answer the simulation dialog's timer gives if it has run out
    /// at `clock_us` (`0x5248a8` presses the stored button): its caller,
    /// the answer's status and whether the dialog is modal. Taken once.
    /// A shell dialog in front holds it.
    pub fn take_auto_answer(&mut self, clock_us: u64) -> Option<(u16, u8, bool)> {
        if self.ui_dialog.is_some() {
            return None;
        }
        let (message, _) = self.message.as_ref()?;
        let status = self.auto_answer_status?;
        let answer = (message.caller, status, message.presentation.modal);
        self.auto_answer.take_due(clock_us).then_some(answer)
    }
}

/// Whether `fresh`, a dialog read again, says what `shown` says: the
/// same text, buttons and look. What the player typed into `shown`'s
/// fields is theirs, not the dialog's, so it is not compared.
fn same_dialog(shown: &Message, fresh: &Message) -> bool {
    let mut typed = shown.clone();
    typed.entry.clone_from(&fresh.entry);
    typed.secondary_entry.clone_from(&fresh.secondary_entry);
    typed == *fresh
}
