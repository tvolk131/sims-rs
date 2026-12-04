//! The interface pass: portrait tips, overheads and headlines, needs trends, modal holds,
//! fades and the panel layout.

use super::*;

impl Hud {
    /// Updates the HUD's cached presentation clock in microseconds (`0` for
    /// static/headless deterministic frames).
    pub fn set_clock_us(&mut self, clock_us: u64) {
        // A redraw at the clock the press saw is no time after it: the
        // tip's timer starts on the first clock that moved on.
        let moved = clock_us > self.last_clock_us;
        self.last_clock_us = clock_us;
        if moved && let Some(tip) = &mut self.portrait_tip {
            tip.armed_us.get_or_insert(clock_us);
        }
    }

    /// Microseconds from the last clock until an armed portrait tip is due
    /// (0 when it is, or when its press still needs a clock), or `None`
    /// with nothing armed.
    pub fn portrait_tip_due_us(&self) -> Option<u64> {
        let tip = self.portrait_tip?;
        if tip.now {
            return Some(0);
        }
        let Some(armed) = tip.armed_us else {
            return Some(0);
        };
        let delay = tip_delay_us(self.controls.options.play.quick_tips);
        Some((armed + delay + 1).saturating_sub(self.last_clock_us))
    }

    /// Drops an armed portrait tip and the portrait the last press named:
    /// something in front took the pointer, or the world was replaced.
    pub fn cancel_portrait_tip(&mut self) {
        self.portrait_tip = None;
        self.pressed_portrait = None;
    }

    /// Makes an armed portrait tip due at the next layout, as on a still
    /// frame, where no clock runs (for the ratchet's replays).
    #[doc(hidden)]
    pub fn portrait_tip_now(&mut self) {
        if let Some(tip) = &mut self.portrait_tip {
            tip.now = true;
        }
    }

    /// The portrait the last press reached the panel on; a press that
    /// something in front took clears it ([`Hud::forget_pressed_portrait`]).
    pub fn pressed_portrait(&self) -> Option<u16> {
        self.pressed_portrait
    }

    pub fn forget_pressed_portrait(&mut self) {
        self.pressed_portrait = None;
    }

    /// Records the screen click origin of a pie-menu interaction choice so the
    /// newly queued action icon slides smoothly into its slot over 500 ms.
    pub fn set_queue_origin(&mut self, person: Option<u16>, origin: [i32; 2]) {
        self.pending_queue_origin = Some((person, origin, self.last_clock_us));
    }

    /// Whether any temporal UI animation (250 ms help-balloon fade, modal
    /// dialog fade-in, 500 ms action-queue icon slide, or a shown need bar's
    /// 500 ms trend-arrow fade) is actively in flight
    /// at `clock_us`. Always `false` when `clock_us == 0`.
    pub fn is_ui_animating(&self, clock_us: u64) -> bool {
        if clock_us == 0 {
            return false;
        }
        let now_ms = (clock_us / 1_000) as u32;
        let effects = self.controls.options.graphics.interface_effects;
        // `cWinHelpBalloon::Draw` (`0x50f915`) animates over 250 ms in both
        // modes (alpha fade when Interface Effects is on, vertical reveal slide
        // when off). `cWinActionQueueIcon` (`0x4cb190`) never checks
        // `GetInterfaceEffects`. Modal dialog fade (`0x439f5a`, `0x4f6a09`,
        // `0x4f6b2a`) and the dispose popup (`0x50a7b2`) snap when off.
        self.balloon_fade.is_animating(now_ms)
            || (effects && self.dialog_fade.is_animating(now_ms))
            || self.queue_slide.is_animating(now_ms)
            || (effects && self.dispose_slide.is_animating(clock_us))
            || (self.needs_trend_shown
                && self
                    .needs_trend
                    .animating_for(self.interface_clock.peek(now_ms), self.needs_trend_pet))
    }

    /// Shows `value` (person word 1, from the person's tick, `0x45ce61`)
    /// over `person` in `world`, the simulator's clock standing at
    /// `world.ticks` (`0x4a69aa` -> `0x4d322c`). A person keeps one box: a
    /// value that comes while the last one is no more than 100 ticks old
    /// is not shown, and the box keeps its text and its age (`0x4d334d`).
    /// Otherwise the box takes the new text and starts its 100 ticks
    /// ([`sims_ui::overhead`]). The box is the object's while the object
    /// keeps its GUID: an ID taken by someone else is a new person.
    pub fn show_overhead(&mut self, world: &World, person: u16, value: i16) {
        let Some(text) = Overhead::of(value) else {
            return;
        };
        let Some(guid) = world.objects.get(&person).map(|o| o.guid) else {
            return;
        };
        let made = world.ticks;
        if self.overheads.get(&person).is_some_and(|shown| {
            shown.guid == guid && made.wrapping_sub(shown.made) <= overhead::LIFETIME
        }) {
            return;
        }
        self.overheads.insert(person, Shown { text, made, guid });
    }

    /// Forgets the transient overhead boxes and headline presentation state over
    /// people when a world is replaced from elsewhere (such as a co-op snapshot
    /// join or resync); [`Hud::forget`] does it for a local restore.
    ///
    /// Headline presentation state is intentionally HUD-local (not serialized in
    /// `World::headlines` or co-op snapshots), so a peer joining mid-headline
    /// stays clear until the next `Set Balloon/Headline` call without affecting
    /// simulation determinism or `World::hash()`.
    pub fn clear_overheads(&mut self) {
        self.overheads.clear();
        self.headlines.clear();
    }

    /// Records the presentation fields of an object's active headline set by
    /// Set Balloon/Headline (opcode 41, `0x44b724`).
    #[allow(clippy::too_many_arguments)]
    pub fn show_headline(
        &mut self,
        world: &World,
        target: u16,
        backdrop: u16,
        icon: sims_vm::HeadlineIcon,
        overlay: u16,
        always_visible: bool,
        frames: u16,
        frame: u16,
        step: i8,
    ) {
        let Some(guid) = world.objects.get(&target).map(|o| o.guid) else {
            return;
        };
        if !world.headlines.contains_key(&target) {
            return;
        }
        let frames = frames.max(1);
        self.headlines.insert(
            target,
            ShownHeadline {
                guid,
                backdrop,
                icon,
                overlay,
                always_visible,
                frames,
                frame: frame % frames,
                step,
                ticks: 0,
            },
        );
    }

    /// Advances an active headline's 12-tick animation counter (`0x46e004`).
    pub fn step_headline(&mut self, world: &World, target: u16) {
        let Some(guid) = world.objects.get(&target).map(|o| o.guid) else {
            self.headlines.remove(&target);
            return;
        };
        if !world.headlines.contains_key(&target) {
            self.headlines.remove(&target);
            return;
        }
        let Some(shown) = self.headlines.get_mut(&target) else {
            return;
        };
        if shown.guid != guid {
            self.headlines.remove(&target);
            return;
        }
        shown.step();
    }

    /// Drops headlines no longer present in `world.headlines` or whose object
    /// ID was reused for another GUID.
    pub fn prune_headlines(&mut self, world: &World) {
        self.headlines.retain(|id, shown| {
            world.headlines.contains_key(id)
                && world.objects.get(id).is_some_and(|o| o.guid == shown.guid)
        });
    }

    /// Returns what to draw for `person`'s active headline (`0x45a07b..0x45a09f`),
    /// honoring `always_visible` (`+0x38`) vs selected-Sim visibility (`+0x114 & 2`).
    pub fn person_headline_for_draw(
        &self,
        person: u16,
        selected: Option<u16>,
    ) -> Option<sims_render::HeadlineDraw> {
        self.headlines.get(&person)?.for_draw(person, selected)
    }

    /// Forgets the live panel's motive trend histories, bars, drawn arrows,
    /// owner, and latched meters while keeping the interface clock monotonic:
    /// used on lot reset ([`Hud::forget`]) and co-op snapshot restore.
    pub fn clear_needs_trend(&mut self) {
        self.needs_trend = NeedsTrend::default();
        self.needs_trend_shown = false;
        self.needs_trend_pet = false;
        self.needs_trend_owner = None;
        self.needs_trend_drawn_owner = None;
        self.needs_trend_drawn = [None; 8];
        self.needs_trend_meters_drawn = None;
        self.needs_trend_pass_updated = None;
        self.needs_trend_reuse_redraw = false;
        self.external_modal = false;
        self.emergency_override = false;
        self.last_live_snapshot = None;
        self.last_live_snapshot_has_fame = false;
        self.modal_held_relation = None;
        self.pressed_relation_sign = None;
        self.controls.trends = [None; 8];
        self.controls.meters = None;
    }

    /// Draws the boxes over the people in `world` on `canvas`, each over
    /// its person's screen point (`0x437e68..0x437f4e`), and drops those
    /// 100 ticks old or more, as the person's draw does (`0x437e9f`,
    /// `0x437f65`; the clock read as unsigned, so a clock gone back drops
    /// them too). A box whose person is gone, or whose ID now holds
    /// another object, is dropped; one whose person is hidden (object data
    /// 34, which the people's draw skips), off the lot or on a level above
    /// the view's is kept, not drawn. Each box is made as a
    /// surface of its own (`0x4d322c`) and copied onto the house view,
    /// clipped to `viewport` (`0x49b994` clips to the view). Returns the
    /// rectangles of the pixels written.
    pub fn draw_overheads(
        &mut self,
        world: &World,
        lot: &sims_render::Lot,
        camera: &sims_render::Camera,
        viewport: (u32, u32),
        canvas: &mut Canvas,
    ) -> Vec<sims_render::canvas::Rect> {
        let ticks = world.ticks;
        self.overheads.retain(|id, shown| {
            world.objects.get(id).is_some_and(|o| o.guid == shown.guid)
                && ticks.wrapping_sub(shown.made) < overhead::LIFETIME
        });
        let Some(font) = self.art.font(overhead::FONT) else {
            return Vec::new();
        };
        let right = (viewport.0 as usize).min(canvas.width);
        let bottom = (viewport.1 as usize).min(canvas.height);
        let mut drawn = Vec::new();
        for (id, shown) in &self.overheads {
            let Some(person) = world.objects.get(id) else {
                continue;
            };
            let [x, y, level] = person.position;
            let hidden = person.data.get(HIDDEN).is_some_and(|&w| w != 0);
            if hidden || x < 0 || y < 0 || level > camera.level {
                continue;
            }
            let point = sims_render::object_screen(camera, lot, person.position);
            let rect = shown.text.rect(font, point, camera.zoom.level());
            let surface = shown.text.surface(font);
            let mut drawn_rect: Option<sims_render::canvas::Rect> = None;
            for sy in 0..rect.height {
                for sx in 0..rect.width {
                    let (cx, cy) = (rect.x + sx, rect.y + sy);
                    if cx < 0 || cy < 0 || cx as usize >= right || cy as usize >= bottom {
                        continue;
                    }
                    if let Some(rgb) = surface.pixel(sx, sy) {
                        canvas.color[cy as usize * canvas.width + cx as usize] =
                            sims_render::pack_rgb(rgb);
                        let r = drawn_rect.get_or_insert([cx, cy, cx + 1, cy + 1]);
                        *r = [
                            r[0].min(cx),
                            r[1].min(cy),
                            r[2].max(cx + 1),
                            r[3].max(cy + 1),
                        ];
                    }
                }
            }
            drawn.extend(drawn_rect);
        }
        drawn
    }

    /// Records whether a `Game`-level `cGZWinMgr::DoModal` window (`0x5dab4b`)
    /// is open in front of the live panel (Help Topics, blocking simulation
    /// prompt, special panel, shop/book/phonebook, destination picker, co-op
    /// lobby, or shell modal).
    pub fn set_external_modal(&mut self, modal: bool) {
        self.external_modal = modal;
    }

    /// Records whether the lot currently has an active emergency, including in
    /// a suspended dialog/special-panel tick whose rolled-back `world` does
    /// not yet contain the registered fire entry.
    pub fn set_emergency_override(&mut self, active: bool) {
        self.emergency_override = active;
    }

    /// Whether a `cGZWinMgr::DoModal` loop (`0x5dab4b`) is currently active.
    ///
    /// In `Sims.exe` 1.91, `cGZWinMgr::DoModal`'s idle branch (`0x5dac72..
    /// 0x5dac77`) invokes `cSimsFramework::OnIdle` (`0x5d5e49`) directly,
    /// skipping the normal main loop's `0x604ae6` (`0x4f59d5` → `0x4ce390`)
    /// live-panel update while still ticking the interface clock (`0x5d5e51`),
    /// `cGZWinMgr` timers (`0x5da820`), and window redraws / need-bar arrow
    /// fades (`0x5d98a4` → `0x50c2fa`). Non-modal simulation dialogs
    /// (`0x4f6c0e`) do not enter `DoModal` and therefore do not hold
    /// `0x4ce390`.
    pub fn do_modal_held(&self) -> bool {
        self.menu.is_some() || self.has_dialog() || self.external_modal
    }

    /// The game's language byte (`[[0x6e48bc]+0x64]`): US English, the
    /// only language the port loads. Each draw hands it to `sims-ui` as
    /// `Controls::language`, which the panel's personality rows read
    /// (`sims_ui::hud::personality_lift`, `0x5213aa`).
    pub fn language(&self) -> u8 {
        self.language
    }

    /// Sets the game's language byte, for tests: the port loads only US
    /// English.
    #[cfg(test)]
    pub(crate) fn set_language(&mut self, language: u8) {
        self.language = language;
    }

    /// The live panel's selection hook (`0x51c5a6`), run once per frame
    /// before the panel draws: the person whose sign it works out into
    /// person data 70 (`0x51cd2d..0x51cd44`), with that sign, if any.
    ///
    /// The live panel runs the hook when its update has flag 8
    /// (`0x51d23f`): a selection sets it (`0x4cf9c4`, at `0x4cfa57`), and
    /// going to live mode sets every flag (`0x4ce432`). A press on a
    /// portrait runs it at once (`0x51bd8f`). The update reaches the live
    /// panel only in live mode (`0x50a98d`) and outside `cGZWinMgr::DoModal`
    /// (`0x5dab4b`). So the hook runs on the first non-modal live frame after
    /// a change of the selected person, and on the first non-modal frame in
    /// live mode.
    ///
    /// It looks for the selected person among the family's members
    /// (`0x51c5ef..0x51c607`), as their neighbor's first person on the lot
    /// (`0x4ea662`). For one who is not a pet (person data 65 not above 1,
    /// `0x51cd17`) and whose data 70 is 0, the sign is the one whose traits
    /// are nearest (`0x4841fc`), written in place. A person of the family
    /// who is not on the lot has the sign written into the neighbor's
    /// record instead (`0x4ea693`), which the port leaves out: the panel
    /// shows only people on the lot.
    ///
    /// The original also writes the sign when a Relationships card balloon
    /// opens or refreshes (`0x528c9c`), handled by [`Hud::relation_sign_to_save`]
    /// and `Hud::take_pressed_relation_sign`.
    pub fn sign_to_save(&mut self, world: &World) -> Option<(u16, i16)> {
        if self.do_modal_held() {
            return None;
        }
        let live = self.controls.mode == Mode::Live;
        let selected = world
            .objects
            .values()
            .find(|o| o.selected && o.person.is_some())
            .map(|o| o.id);
        if !self.sign_hook.runs(live, selected) {
            return None;
        }
        let household = Snapshot::read(world, self.members(world));
        let resident = household.selected_resident()?;
        match (resident.sign_word, resident.zodiac) {
            (0, Some(sign)) => Some((resident.object, i16::from(sign))),
            _ => None,
        }
    }

    /// The main loop's interface update (`0x604ae6` → `0x4ce390` → `0x51ce79`),
    /// which runs BEFORE `0x5d5e51` ticks the interface clock and BEFORE
    /// `0x46d9d6` runs the pass's lot updates: it reads `[0x6e54e0]` as the
    /// last pass left it (`self.interface_clock.now()`) and the motives from
    /// before this pass's lot updates. Skipped during any `cGZWinMgr::DoModal`
    /// loop (`0x5dab4b`, `do_modal == true`).
    fn update_needs_trend(&mut self, world: &World, household: &Snapshot, do_modal: bool) {
        if do_modal {
            return;
        }
        let live = self.controls.mode == Mode::Live;
        let open = self.controls.panel == Some(UiPanel::Needs);
        let now = self.interface_clock.now();
        let members = Self::panel_members(household);
        self.needs_trend.update(&Self::panel_frame(
            world, household, &members, now, live, open,
        ));
        self.needs_trend_owner = household.selected;
    }

    /// The main loop's clock tick (`0x5d5e51` → `0x473509`) and need-bar draw
    /// (`0x5d5eb5` → `0x50c2fa`), which run AFTER `update_needs_trend` and
    /// after the pass's lot updates: only the visible bar set (`+0x128` human
    /// or `+0x134` pet) draws at the new clock, and the latched meter integers
    /// (`[esi + 0x194]`) from the last `update_needs_trend` are shown.
    fn draw_needs_trend(&mut self, household: &Snapshot, clock_us: u64) {
        self.needs_trend_pass_updated = None;
        let shown = household.selected_resident();
        let live = self.controls.mode == Mode::Live;
        let open = self.controls.panel == Some(UiPanel::Needs);
        let showing = live && open && self.controls.expanded && shown.is_some();
        self.controls.trends = [None; 8];
        self.controls.meters = None;
        self.needs_trend_shown = false;
        self.needs_trend_drawn = [None; 8];
        self.needs_trend_meters_drawn = None;
        self.needs_trend_drawn_owner = None;
        let now = self.interface_clock.tick((clock_us / 1_000) as u32);
        if let Some(resident) = shown
            && showing
        {
            // The visible bar set draws (and fades) whoever it shows. A menu
            // that held the update over a new selection (a co-op player's)
            // leaves the bars on the last one's trends, which this frame
            // leaves out.
            let drawn = self.needs_trend.draw_for(now, resident.pet);
            self.needs_trend_shown = true;
            self.needs_trend_pet = resident.pet;
            if self.needs_trend_owner == household.selected {
                let meters = self.needs_trend.meters();
                self.controls.trends = drawn;
                self.controls.meters = meters;
                self.needs_trend_drawn = drawn;
                self.needs_trend_meters_drawn = meters;
                self.needs_trend_drawn_owner = household.selected;
            }
        }
    }

    /// One frame of the live panel's need sampling and its bars' draw
    /// (`0x604ae6` → `0x4ce390` → `0x51ce79`, then `0x5d5e51` clock tick and
    /// `0x5d5eb5` → `0x50c2fa`), at the presentation clock: the arrows and
    /// latched meters the layout shows go to `controls.trends` and
    /// `controls.meters`.
    ///
    /// A still frame (`clock_us == 0`) neither samples nor draws the bars:
    /// it shows the arrows and latched meters the last timed frame drew, while
    /// the bars show for the selection they were drawn for, and none otherwise
    /// (the bars are pointed at a new selection only by an update). Hiding
    /// them for one still frame does not lose them for the next.
    ///
    /// While any `cGZWinMgr::DoModal` window is open (`do_modal`, `0x5dab4b`:
    /// pie menu, Help Topics, modal UI dialog, blocking simulation dialog, or
    /// special panel), `DoModal`'s idle branch (`0x5dac77` → `0x5d5e49`) still
    /// ticks the interface clock and draws the bars, but skips `0x604ae6` →
    /// `0x4ce390`, so the live panel neither samples nor points the bars,
    /// arrows shown fade out, latched meters stay frozen, and no new arrow
    /// lights up.
    pub(super) fn step_needs_trend(
        &mut self,
        world: &World,
        household: &Snapshot,
        clock_us: u64,
        do_modal: bool,
    ) {
        let reuse_redraw = std::mem::take(&mut self.needs_trend_reuse_redraw);
        let shown = household.selected_resident();
        let live = self.controls.mode == Mode::Live;
        let open = self.controls.panel == Some(UiPanel::Needs);
        // The bars draw only while the Needs panel shows (the layout's
        // condition in `live_strip`).
        let showing = live && open && self.controls.expanded && shown.is_some();
        if clock_us == 0 || reuse_redraw {
            if showing && self.needs_trend_drawn_owner == household.selected {
                self.controls.trends = self.needs_trend_drawn;
                self.controls.meters = self.needs_trend_meters_drawn;
            } else {
                self.controls.trends = [None; 8];
                self.controls.meters = None;
                self.needs_trend_shown = false;
            }
            return;
        }
        let key = PreparedNeedsPass {
            mode: self.controls.mode,
            panel: self.controls.panel,
            selected: household.selected,
            do_modal,
        };
        if self.needs_trend_pass_updated != Some(key) {
            self.update_needs_trend(world, household, do_modal);
        }
        self.draw_needs_trend(household, clock_us);
    }

    /// Marks the next `step_needs_trend` inside an internal redraw of the same
    /// [`Game::render`](crate::Game::render) call to reuse the first draw's arrows, latched meters,
    /// and interface clock instead of re-sampling the post-tick world.
    pub(crate) fn reuse_needs_trend_for_redraw(&mut self) {
        self.needs_trend_reuse_redraw = true;
    }

    /// Each household member's object ID and motives, in member order, for
    /// the live panel's update.
    fn panel_members(household: &Snapshot) -> Vec<(u16, [f32; 16])> {
        household
            .residents
            .iter()
            .map(|r| (r.object, r.motives))
            .collect()
    }

    /// What the live panel's update reads at `now`.
    fn panel_frame<'a>(
        world: &World,
        household: &Snapshot,
        members: &'a [(u16, [f32; 16])],
        now: u32,
        live: bool,
        open: bool,
    ) -> PanelFrame<'a> {
        let shown = household.selected_resident();
        PanelFrame {
            now,
            speed: world.speed(),
            live,
            open,
            members,
            selected: household.selected,
            member: shown.and_then(|s| household.residents.iter().position(|r| std::ptr::eq(r, s))),
            motives: hud::NEEDS.map(|(_, motive)| motive),
        }
    }

    /// Runs the pre-tick needs-panel update (`0x604ae6` → `0x4ce390`) once
    /// ahead of an interactive standalone or co-op tick batch so motives are
    /// sampled before the batch advances the lot, and the subsequent draw step
    /// only ticks the interface clock and draws (`0x5d5e51` + `0x5d5eb5`).
    pub fn prepare_needs_trend_pass(
        &mut self,
        world: &World,
        residential: bool,
        selected_override: Option<Option<u16>>,
    ) {
        let household = self.household(world, residential, selected_override);
        if self.controls.follow(Selected::of(&household)) {
            self.play(WHOOSH);
        }
        let do_modal = self.do_modal_held();
        let key = PreparedNeedsPass {
            mode: self.controls.mode,
            panel: self.controls.panel,
            selected: household.selected,
            do_modal,
        };
        if self.needs_trend_pass_updated == Some(key) {
            return;
        }
        self.update_needs_trend(world, &household, do_modal);
        self.needs_trend_pass_updated = Some(key);
    }

    /// The Needs button's press in live mode (`0x51d694`): the live panel
    /// points its bars and samples at once, on the interface's clock as
    /// the last frame left it, before any frame. The bars go to the Sim
    /// the last frame drew the panel for (a co-op player's own).
    pub(super) fn needs_pressed(&mut self, world: &World, residential: bool) {
        let household = self.household(world, residential, self.drawn_selection);
        let members = Self::panel_members(&household);
        let now = self.interface_clock.now();
        if self.needs_trend.open_panel(&Self::panel_frame(
            world, &household, &members, now, true, true,
        )) {
            self.needs_trend_owner = household.selected;
            self.needs_trend_pass_updated = None;
        }
    }

    /// First half of one main-loop pass (`0x604ae6` → `0x4ce390` → `0x51ce79`),
    /// run BEFORE the pass's clock tick (`0x5d5e51`) and lot updates
    /// (`0x46d9d6`): follows the selection and samples the needs on the
    /// interface clock as the last pass left it (`self.interface_clock.now()`).
    pub fn interface_update(
        &mut self,
        world: &World,
        residential: bool,
        selected_override: Option<Option<u16>>,
        do_modal: bool,
    ) {
        let household = self.household(world, residential, selected_override);
        if self.controls.follow(Selected::of(&household)) {
            self.play(WHOOSH);
        }
        let do_modal = do_modal || self.do_modal_held();
        self.update_needs_trend(world, &household, do_modal);
        self.needs_trend_pass_updated = Some(PreparedNeedsPass {
            mode: self.controls.mode,
            panel: self.controls.panel,
            selected: household.selected,
            do_modal,
        });
    }

    /// Second half of one main-loop pass (`0x5d5e51` clock tick + `0x5d5eb5`
    /// need-bar draw), run AFTER the pass's lot updates: ticks the interface
    /// clock to `clock_us`, draws the visible need-bar set (`+0x128` human or
    /// `+0x134` pet), and publishes the drawn arrows and latched meters.
    pub fn interface_draw(
        &mut self,
        world: &World,
        residential: bool,
        selected_override: Option<Option<u16>>,
        clock_us: u64,
    ) {
        let household = self.household(world, residential, selected_override);
        if self.controls.follow(Selected::of(&household)) {
            self.play(WHOOSH);
        }
        self.draw_needs_trend(&household, clock_us);
    }

    /// One pass of the main loop's interface update and bar draw with no
    /// picture drawn (`0x604ae6` → `0x4ce390`, then `0x5d5e51` + `0x5d5eb5`),
    /// using the world's own selection.
    pub fn interface_frame(
        &mut self,
        world: &World,
        residential: bool,
        clock_us: u64,
        menu_open: bool,
    ) {
        self.interface_frame_for(world, residential, None, clock_us, menu_open);
    }

    /// Like [`Hud::interface_frame`], honoring co-op's local selection
    /// override when provided.
    pub fn interface_frame_for(
        &mut self,
        world: &World,
        residential: bool,
        selected_override: Option<Option<u16>>,
        clock_us: u64,
        do_modal: bool,
    ) {
        let household = self.household(world, residential, selected_override);
        if self.controls.follow(Selected::of(&household)) {
            self.play(WHOOSH);
        }
        let do_modal = do_modal || self.do_modal_held();
        self.step_needs_trend(world, &household, clock_us, do_modal);
    }

    /// Whether the live panel's next need sample is due at `clock_us`, so
    /// a frame should be drawn to take it.
    /// Never while a `cGZWinMgr::DoModal` loop (`0x5dab4b`) holds `0x4ce390`.
    pub fn needs_sample_due(&self, clock_us: u64) -> bool {
        clock_us > 0
            && self.controls.mode == Mode::Live
            && !self.do_modal_held()
            && self
                .needs_trend
                .due_in(self.interface_clock.peek((clock_us / 1_000) as u32))
                == Some(0)
    }

    /// Whether the interface clock already stands at or past the next need
    /// sample deadline, so the next pass's `update_needs_trend` will take a
    /// sample immediately.
    pub fn needs_sample_ready(&self) -> bool {
        self.controls.mode == Mode::Live
            && !self.do_modal_held()
            && self.needs_trend.due_in(self.interface_clock.now()) == Some(0)
    }

    /// Current Live help-balloon fade state (`BalloonFadeState`).
    pub fn balloon_fade(&self) -> &BalloonFadeState {
        &self.balloon_fade
    }

    /// Current modal dialog fade state (`DialogFadeState`).
    pub fn dialog_fade(&self) -> &DialogFadeState {
        &self.dialog_fade
    }

    /// Current action-queue icon slide state (`QueueSlideState`).
    pub fn queue_slide(&self) -> &QueueSlideState {
        &self.queue_slide
    }

    /// Brings the queue icons' tooltips up to date with the queue last
    /// drawn, as the queue builder does each time it runs in Live Mode
    /// (`0x4d28df`): a new icon takes `label` of its action (`0x4caaa3`),
    /// an icon that stays keeps the tooltip it was made with, and a gone
    /// icon's goes. Outside Live Mode the builder does not run
    /// (`0x4d2903`) and nothing changes.
    pub fn sync_queue_tooltips(
        &mut self,
        world: &World,
        label: impl FnMut(&sims_formats::saved_objects::Interaction) -> String,
    ) {
        if self.controls.mode == Mode::Live {
            self.queue_tooltips.sync(world, &self.queue, label);
        }
    }

    /// Drops every queue icon's tooltip, as when the icons are made anew for
    /// another world (a co-op snapshot restore).
    pub(crate) fn forget_queue_tooltips(&mut self) {
        self.queue_tooltips = QueueTooltips::new();
    }

    /// The tooltip of the queue icon of action `uid` (`0x5ddabc`), if one
    /// was set.
    pub fn queue_tooltip(&self, uid: i32) -> Option<&str> {
        self.queue_tooltips.tooltip(uid)
    }

    pub(super) fn start_dialog_fade(&mut self) {
        // `0x439f5a`, `0x4f6a09`, `0x4f6b2a`: `GetInterfaceEffects()` off
        // skips `Fade(1, 0, 0)` and calls `Show` immediately at full opacity.
        if self.last_clock_us > 0 && self.controls.options.graphics.interface_effects {
            let now_ms = (self.last_clock_us / 1_000) as u32;
            self.dialog_fade = DialogFadeState::hidden();
            self.dialog_fade
                .fade_to(1.0, now_ms, DIALOG_FADE_DURATION_MS);
        } else {
            self.dialog_fade = DialogFadeState::opaque();
        }
    }

    /// Snaps in-flight `Interface Effects`-gated transitions (`dialog_fade`,
    /// `dispose_slide`) immediately when `GraphicsOptions::interface_effects`
    /// is disabled (`0x4f6a09`, `0x50a7b2`).
    pub(crate) fn snap_interface_effects(&mut self) {
        if !self.controls.options.graphics.interface_effects {
            self.dialog_fade = if self.active_message().is_some() {
                DialogFadeState::opaque()
            } else {
                DialogFadeState::hidden()
            };
            let dispose_active = matches!(self.controls.mode, Mode::Buy | Mode::Build)
                && self.controls.expanded
                && (self.buy_layout.sell_prompt.is_some() || self.dispose_popup.is_some());
            self.dispose_slide.snap(dispose_active);
        }
    }

    /// Makes the laid-out job balloon show the job as it stood at its
    /// press ([`hud::JobHelpPress`]).
    pub(super) fn pin_job_help(&mut self) {
        if let Some(press) = &self.job_help {
            press.pin(&mut self.items);
        }
    }

    /// Re-lays out the control panel items and Buy/Build strip for `size`
    /// after a mode or panel toggle, so consecutive clicks work even before
    /// the next [`Hud::draw`].
    #[allow(clippy::too_many_arguments)]
    pub fn relayout_panel(
        &mut self,
        size: [i32; 2],
        world: &World,
        residential: bool,
        lot_zoning: Option<i32>,
        visibility: options::LotVisibility,
        assets: &Assets,
        sell: Option<&SellInfo>,
    ) {
        let snapshot = if self.do_modal_held() {
            self.held_live_snapshot(world, |hud| {
                hud.for_panel(
                    hud.household(world, residential, hud.drawn_selection),
                    world,
                )
            })
        } else {
            let s = self.for_panel(
                self.household(world, residential, self.drawn_selection),
                world,
            );
            hud::clamp_pages(&mut self.controls, &s, size);
            s
        };
        self.items = hud::layout_with_options_lot(
            size,
            &snapshot,
            &self.controls,
            &self.options_texts,
            visibility,
            Some(&self.art),
        );
        self.pin_job_help();
        if self.do_modal_held() {
            self.pin_modal_held_relation();
        }
        hud::fit(&mut self.items, &self.art, &self.texts, &self.faces);
        self.sync_options_extra_button_rects(size);
        self.layout_buy_for_lot(size, world, lot_zoning, assets, sell);
        self.layout_build(size, world, assets, false, false);
        self.layout_dispose_popup(size, sell);
        self.layout_camera_strip(size);
    }
}
