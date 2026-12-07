//! The pointer over the HUD: hovers, presses, releases, help balloons and pie menus,
//! and which modes and floors are enabled.

use super::*;

/// A help balloon the HUD fades: a Live one or an Options one. Both are
/// `cWinBalloon` windows (`0x50fc30`), with the same 250 ms ramp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FadingBalloon {
    Live(Balloon),
    Options(options::OptionsBalloon),
}

impl FadingBalloon {
    pub(super) fn of(item: &Item) -> Option<Self> {
        match &item.kind {
            hud::Kind::Balloon(b) => Some(Self::Live(b.clone())),
            hud::Kind::OptionsBalloon(b) => Some(Self::Options(b.clone())),
            _ => None,
        }
    }

    pub(super) fn rect(&self) -> Rect {
        match self {
            Self::Live(b) => b.rect,
            Self::Options(b) => b.rect,
        }
    }

    pub(super) fn is_options(&self) -> bool {
        matches!(self, Self::Options(_))
    }

    /// Draws it moved down by `dy` at `alpha`.
    pub(super) fn draw(
        &self,
        frame: &mut Frame,
        art: &Art,
        thumbnails: &Thumbnails,
        dy: i32,
        alpha: u8,
    ) {
        match self {
            Self::Live(b) => {
                let mut b = b.clone();
                b.rect.y = b.rect.y.saturating_add(dy);
                balloon::draw_with_alpha(frame, art, Some(thumbnails), &b, alpha);
            }
            Self::Options(b) => {
                let mut b = b.clone();
                b.rect.y = b.rect.y.saturating_add(dy);
                options::draw_balloon_with_alpha(frame, art, &b, alpha);
            }
        }
    }
}

impl Hud {
    /// The panel as it was last laid out.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// The laid-out panel, for tests that place an item the fixture lacks.
    #[cfg(test)]
    pub(crate) fn items_mut(&mut self) -> &mut Vec<Item> {
        &mut self.items
    }

    /// The first name of people of type `guid`, from their file.
    pub fn name(&self, guid: u32) -> Option<&str> {
        self.faces.name(guid)
    }

    /// The cached portrait bitmap of people of type `guid`, if loaded.
    pub fn face(&self, guid: u32) -> Option<&sims_formats::bitmap::Image> {
        self.faces.face(guid)
    }

    /// Cell `cell` (0 to 3) of the 45×45 portrait atlas of people of type
    /// `guid` (`0x4e92a8` → `0x4e7082`): the portrait template (4600, in
    /// the interface's art with the dialogs') with the face in it. None
    /// without the template or the face.
    pub fn portrait(&self, guid: u32, cell: u32) -> Option<sims_formats::bitmap::Image> {
        self.faces.portrait(&self.art, guid, cell)
    }

    /// Where the dialog drawn last is, and its buttons.
    pub fn dialog(&self) -> Option<&dialog::Layout> {
        self.dialog.as_ref()
    }

    /// Whether the panel or the status band covers `point` (canvas
    /// pixels), or a dialog or a pie menu is shown and takes every press:
    /// whether a press, a release or a move of the pointer there is the
    /// panel's and not the lot's, for presses, hover, the Buy cursor and the
    /// camera. An open help balloon does not count: `cWinHelpBalloon` keeps
    /// the base window's pointer handlers (`0x5dd85f`, `0x5dd89e`,
    /// `0x5dd948`), which hand each event to its parent, the lot view
    /// ([`hud::covers`]).
    pub fn covers(&self, point: [i32; 2]) -> bool {
        self.covers_outside_items(point) || hud::covers(&self.items, point)
    }

    /// Whether something other than the laid-out panel items covers
    /// `point`: a dialog, a pie menu, the status band, the camera strip,
    /// the save and co-op buttons, the Buy and Build catalogs or the queue.
    fn covers_outside_items(&self, point: [i32; 2]) -> bool {
        self.has_dialog()
            || self
                .non_modal_rect()
                .is_some_and(|r| r.contains(point[0], point[1]))
            || self.menu.is_some()
            || self.band.is_some_and(|b| b.contains(point[0], point[1]))
            || self
                .camera_strip_rect
                .is_some_and(|r| r.contains(point[0], point[1]))
            || self
                .saves_button_rect
                .is_some_and(|r| r.contains(point[0], point[1]))
            || self
                .coop_button_rect
                .is_some_and(|r| r.contains(point[0], point[1]))
            || (self.controls.mode == Mode::Buy
                && self.controls.expanded
                && self.buy_layout.covers(point))
            || (self.controls.mode == Mode::Build
                && self.controls.expanded
                && (self.build_layout.covers(point)
                    || self
                        .dispose_popup
                        .as_ref()
                        .is_some_and(|p| p.rect.contains(point[0], point[1]))))
            || (self.controls.mode == Mode::Live && self.queue.at(point).is_some())
    }

    /// The selected Sim's actions as last drawn.
    pub fn queue(&self) -> &Queue {
        &self.queue
    }

    /// The catalog pictures read so far.
    pub fn thumbnails(&self) -> &Thumbnails {
        &self.thumbnails
    }

    /// What could not be read while drawing since this was last asked.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// The interface's sounds since the last call.
    pub fn take_sounds(&mut self) -> Vec<SoundEvent> {
        std::mem::take(&mut self.sounds)
    }

    /// Plays one of the interface's sounds.
    pub fn play(&mut self, name: &str) {
        self.sounds.push(SoundEvent::Play {
            object: INTERFACE,
            name: name.into(),
        });
    }

    /// A press on the icon of the selected Sim's action at `point`
    /// (0x4cb126): the cancel it asks for, if any. A pet's icon only
    /// plays `UI_error`; an icon already pressed, or whose action is
    /// already cancelled, does nothing.
    fn press_queue(&mut self, point: [i32; 2]) -> Option<Option<Command>> {
        let icon = if self.last_clock_us > 0 {
            self.queue.at_clickable(
                point,
                &self.queue_slide,
                (self.last_clock_us / 1_000) as u32,
            )?
        } else {
            self.queue.at(point)?
        };
        let (uid, cancelled) = (icon.uid, icon.cancelled);
        let person = self.queue.person?;
        if self.queue.pet {
            self.play(ERROR);
            return Some(None);
        }
        if cancelled || !self.pressed.press(uid) {
            return Some(None);
        }
        Some(Some(Command::CancelAction {
            sim: person,
            action: uid,
        }))
    }

    /// Forgets the press on `uid`'s icon, whose cancel never reached the
    /// simulation (the lot refused it, or has stopped), so that the icon
    /// takes the next press. In the original a cancel cannot fail.
    pub fn release(&mut self, uid: i32) {
        self.pressed.release(uid);
    }

    /// The pointer's current position in canvas pixels, if inside the window.
    pub fn pointer(&self) -> Option<[i32; 2]> {
        self.controls.pointer
    }

    /// Sets the pointer position directly (used when opening a pie menu so the
    /// opening frame seeds its head pose and hit state from the press or
    /// on-screen clamp warp rather than a stale hover, `0x5ebd05` / `0x5ebd29`).
    pub fn set_pointer(&mut self, point: [i32; 2]) {
        self.controls.pointer = Some(point);
    }

    /// Whether a dialog message is loaded and will cover/close any open pie
    /// menu on this frame (`Hud::draw`).
    pub fn will_show_dialog(&self, size: [i32; 2]) -> bool {
        self.active_message()
            .filter(|m| self.ui_dialog.is_some() || m.presentation.modal)
            .and_then(|m| self.lay_out_dialog(size, m))
            .is_some()
    }

    /// Moves the pointer; true if what it hovers changed, a pie menu is open
    /// (so the Sim's 3D head follows the pointer), or an open help balloon was
    /// dismissed by moving outside the subpanel (including onto the balloon
    /// itself, which attaches outside `LivePanel` at `0x51a0a2..0x51a0b5`,
    /// `0x51f1f2..0x51f3e5`, `0x51d2ee..0x51d359`).
    pub fn hover(&mut self, point: [i32; 2]) -> bool {
        let moved_for_pie =
            self.menu.is_some() && self.dialog.is_none() && self.controls.pointer != Some(point);
        let mut dragged = false;
        if let Some(channel) = self.dragging_slider
            && !self.stale_options_press(&Command::SetVolume { channel, step: 0 })
            && let Some(rect) = hud::slider_rect(&self.items, channel)
        {
            let step = options::slider_value_at(rect, point[0]);
            dragged = self.controls.options.sound.set(channel, step);
        }
        if self.dialog_state.dragging_entry.is_some() {
            dragged |= self.drag_dialog_entry(point);
        }
        let button = |pointer: Option<[i32; 2]>| {
            let layout = self.dialog.as_ref()?;
            let [x, y] = pointer?;
            layout.buttons.iter().position(|b| b.contains(x, y))
        };
        let entry = |pointer: Option<[i32; 2]>| {
            let menu = self.menu.as_ref()?;
            Some(menu.hovered(pointer?))
        };
        let buy_widget = |pointer: Option<[i32; 2]>| {
            let [x, y] = pointer?;
            self.buy_layout
                .widgets
                .iter()
                .rposition(|w| w.rect.contains(x, y))
        };
        let build_widget = |pointer: Option<[i32; 2]>| {
            let [x, y] = pointer?;
            let w = self
                .build_layout
                .widgets
                .iter()
                .rposition(|w| w.rect.contains(x, y));
            let s = self
                .build_layout
                .subtools
                .iter()
                .rposition(|w| w.rect.contains(x, y));
            Some((w, s))
        };
        let over_saves = |pointer: Option<[i32; 2]>| {
            let s = pointer
                .is_some_and(|[x, y]| self.saves_button_rect.is_some_and(|r| r.contains(x, y)));
            let c = pointer
                .is_some_and(|[x, y]| self.coop_button_rect.is_some_and(|r| r.contains(x, y)));
            (s, c)
        };
        let prev_camera_hover = self.camera_panel.hovered();
        let before = (
            hud::hovered(&self.items, self.controls.pointer),
            hud::lit_relation(&self.items, self.controls.pointer),
            button(self.controls.pointer),
            entry(self.controls.pointer),
            buy_widget(self.controls.pointer),
            build_widget(self.controls.pointer),
            over_saves(self.controls.pointer),
        );
        self.controls.pointer = Some(point);
        let camera_hover_changed = if self.camera_strip_open
            && let Some(strip) = self.camera_strip_rect
        {
            let state = self.camera_state();
            let next = self.camera_panel.hover(
                point[0],
                point[1],
                strip,
                &state,
                &self.camera_strings,
                &self.art,
            );
            next != prev_camera_hover
        } else {
            false
        };
        let after = (
            hud::hovered(&self.items, self.controls.pointer),
            hud::lit_relation(&self.items, self.controls.pointer),
            button(self.controls.pointer),
            entry(self.controls.pointer),
            buy_widget(self.controls.pointer),
            build_widget(self.controls.pointer),
            over_saves(self.controls.pointer),
        );
        // `0x5eb52b..0x5eb598`: a move that changes the menu's highlighted
        // slot (`+0xd4`) to one of its slots plays the highlight sound;
        // moving off every slot plays nothing.
        if let Some((_, Some(_))) = after.3
            && after.3 != before.3
        {
            self.play(PIE_HIGHLIGHT);
        }
        let hovered_changed = after != before || camera_hover_changed;
        let dismissed_live = self.hover_portraits(point);
        // `0x517957..0x5179cd`: Options help balloons also dismiss when the
        // pointer leaves the Options panel (`cWinOptions`).
        let dismissed_options = self.controls.options.help.is_some()
            && !hud::in_options_panel(&self.items, point)
            && self.dismiss_options_help();
        moved_for_pie || dragged || hovered_changed || dismissed_live || dismissed_options
    }

    /// Clears transient pointer hover state (hovered control, card highlight,
    /// camera-strip hover, and any armed portrait tooltip) without dismissing
    /// open help balloons — used when a right-click camera drag starts.
    pub fn clear_hover(&mut self) -> bool {
        let pointer = self.controls.pointer.take();
        let cam_hovered = self.camera_panel.hovered().is_some();
        self.camera_panel.clear_hover();
        self.portrait_tip = None;
        let Some(point) = pointer else {
            return cam_hovered;
        };
        let [x, y] = point;
        let over_button = self
            .dialog
            .as_ref()
            .is_some_and(|l| l.buttons.iter().any(|b| b.contains(x, y)));
        let over_menu = self
            .menu
            .as_ref()
            .is_some_and(|m| m.hovered(point).1.is_some());
        let over_buy = self
            .buy_layout
            .widgets
            .iter()
            .any(|w| w.rect.contains(x, y));
        let over_build = self
            .build_layout
            .widgets
            .iter()
            .any(|w| w.rect.contains(x, y))
            || self
                .build_layout
                .subtools
                .iter()
                .any(|w| w.rect.contains(x, y));
        let over_saves = self.saves_button_rect.is_some_and(|r| r.contains(x, y))
            || self.coop_button_rect.is_some_and(|r| r.contains(x, y));
        cam_hovered
            || hud::hovered(&self.items, Some(point)).is_some()
            || hud::lit_relation(&self.items, Some(point)).is_some()
            || over_button
            || over_menu
            || over_buy
            || over_build
            || over_saves
    }

    /// The pointer left the window: no button is hovered, no name shows, and
    /// any open Live or Options help balloon is dismissed (`0x51d2ee..0x51d317`,
    /// `0x517995..0x5179bd`). Active slider drag capture (`0x5f6245..0x5f625b`)
    /// is preserved until mouse release. True if the frame changes.
    pub fn leave(&mut self) -> bool {
        let left = self.controls.pointer.take().is_some();
        let cam_hovered = self.camera_panel.hovered().is_some();
        self.camera_panel.clear_pointer();
        self.portrait_tip = None;
        let dismissed = self.dismiss_help();
        left || cam_hovered || dismissed
    }

    /// Moves the pointer over the open dialog alone (`None`: the pointer
    /// left), for a dialog up inside another modal loop such as a
    /// destination picker's: nothing under that loop sees the move, so no
    /// help balloon is dismissed, no panel or camera strip hover changes
    /// and nothing plays. True if the hovered button changed.
    pub fn hover_dialog(&mut self, point: Option<[i32; 2]>) -> bool {
        let button = |pointer: Option<[i32; 2]>| {
            let layout = self.dialog.as_ref()?;
            let [x, y] = pointer?;
            layout.buttons.iter().position(|b| b.contains(x, y))
        };
        let before = button(self.controls.pointer);
        self.controls.pointer = point;
        button(point) != before
    }

    /// Where the pointer is to be moved, as the original moves it when a
    /// pie menu opens; the panel's pointer is moved there.
    pub fn take_pointer(&mut self) -> Option<[i32; 2]> {
        let point = self.menu.as_mut()?.take_pointer()?;
        self.controls.pointer = Some(point);
        Some(point)
    }

    /// Re-lays out an open pie menu for a new canvas `size`.
    pub fn resize_menu(&mut self, size: [i32; 2]) {
        if let Some(menu) = &mut self.menu {
            menu.layout(&self.art, size);
        }
    }

    /// Starts the help balloon's 250 ms fade-out (`0x50fb7f`), or drops it at
    /// once on a static frame.
    pub(super) fn close_balloon_fade(&mut self) {
        if self.last_clock_us > 0 {
            self.balloon_fade.close((self.last_clock_us / 1_000) as u32);
        } else {
            self.balloon_fade = BalloonFadeState::new();
            self.last_balloon = None;
        }
    }

    /// Whether a closed help balloon of the Options kind (`options`) or the
    /// Live kind is still fading out at the last clock.
    fn balloon_fading_out(&self, options: bool) -> bool {
        self.last_clock_us > 0
            && !self.balloon_fade.is_open()
            && self
                .balloon_fade
                .is_visible((self.last_clock_us / 1_000) as u32)
            && self
                .last_balloon
                .as_ref()
                .is_some_and(|b| b.is_options() == options)
    }

    /// After a command that may open or close a help balloon (`open`: one
    /// was open before): a close starts the fade-out at once and whooshes;
    /// an open whooshes, unless a balloon of its kind is still fading out
    /// (0x50fad3..0x50fb2f: the ramp turns around silently).
    pub(crate) fn balloon_whoosh(&mut self, open: bool) {
        let live = self.controls.help.is_some();
        let options = self.controls.options.help.is_some();
        let now_open = live || options;
        if open && !now_open {
            self.close_balloon_fade();
            self.play(WHOOSH);
        } else if !open && now_open && !self.balloon_fading_out(options && !live) {
            self.play(WHOOSH);
        }
    }

    /// Dismisses any open live-mode help balloon (`0x50fb7f`) and plays `UI_whoosh`.
    fn dismiss_live_help(&mut self) -> bool {
        if self.controls.help.take().is_some() {
            self.close_balloon_fade();
            self.play(WHOOSH);
            true
        } else {
            false
        }
    }

    /// What the pointer at `point` does to the live help balloon and to a
    /// portrait's tip; true if the frame changes.
    ///
    /// - An armed tip disarms when the pointer leaves its portrait
    ///   (`0x5e475c`).
    /// - A portrait's balloon stays while the pointer is in the portraits'
    ///   block and closes when it leaves (`0x51f268..0x51f39f` ->
    ///   `0x50fb7f`). The pointer on another portrait swaps the balloon
    ///   to that person at once (`0x51f401`).
    /// - Any other live balloon closes when the pointer leaves the
    ///   subpanel (`0x51d2ee..0x51d359`).
    fn hover_portraits(&mut self, point: [i32; 2]) -> bool {
        let at = hud::portrait_at(&self.items, point).map(|(object, _)| object);
        if let Some(tip) = self.portrait_tip
            && !tip.now
            && at != Some(tip.object)
        {
            self.portrait_tip = None;
        }
        match self.controls.help {
            Some(Help::Portrait { object, .. }) => {
                let [x, y] = point;
                if !hud::portrait_block(&self.items).is_some_and(|block| block.contains(x, y)) {
                    self.portrait_tip = None;
                    self.dismiss_live_help()
                } else if let Some(other) = at
                    && other != object
                {
                    self.portrait_tip = Some(PortraitTip {
                        object: other,
                        point,
                        armed_us: None,
                        now: true,
                    });
                    true
                } else {
                    // Back on the shown portrait, or between portraits: a
                    // swap queued by an earlier move is dropped.
                    if self.portrait_tip.is_some_and(|tip| tip.now) {
                        self.portrait_tip = None;
                    }
                    false
                }
            }
            Some(_) => !hud::in_subpanel(&self.items, point) && self.dismiss_live_help(),
            None => false,
        }
    }

    /// Opens an armed portrait tip that is due at `clock_us` (`0x5e3e8d`:
    /// once the time since the press is over the tip delay, or at once for
    /// a swap), while the pointer is still on that portrait. The balloon
    /// (`0x51b891..0x51ba17`) is the person's sign and biography; it
    /// replaces an open balloon in place (`0x50fbdf`) or opens with the
    /// fade (`0x50fa95`).
    pub(super) fn open_portrait_tip(&mut self, snapshot: &Snapshot, clock_us: u64) {
        let Some(tip) = self.portrait_tip else {
            return;
        };
        let delay = tip_delay_us(self.controls.options.play.quick_tips);
        let due = tip.now
            || tip
                .armed_us
                .is_some_and(|armed| clock_us.saturating_sub(armed) > delay);
        if !due {
            return;
        }
        self.portrait_tip = None;
        let on_it = hud::portrait_at(&self.items, self.controls.pointer.unwrap_or(tip.point))
            .is_some_and(|(at, _)| at == tip.object);
        let Some(resident) = snapshot
            .residents
            .iter()
            .find(|r| r.object == tip.object)
            .filter(|_| on_it)
        else {
            return;
        };
        let open = self.controls.help.is_some() || self.controls.options.help.is_some();
        self.controls.options.help = None;
        self.controls.help = Some(Help::Portrait {
            object: tip.object,
            guid: resident.guid,
            sign: resident.balloon_sign(),
        });
        self.balloon_whoosh(open);
    }

    /// Dismisses any open Options help balloon (`0x517995..0x5179bd` -> `0x50fb7f`)
    /// and plays `UI_whoosh`.
    pub(crate) fn dismiss_options_help(&mut self) -> bool {
        if self.controls.options.help.take().is_some() {
            self.close_balloon_fade();
            self.play(WHOOSH);
            true
        } else {
            false
        }
    }

    /// Dismisses any open help balloon (Live or Options, `0x50fb7f`) and plays
    /// `UI_whoosh`. Returns true if a balloon was open.
    pub fn dismiss_help(&mut self) -> bool {
        let live = self.controls.help.take().is_some();
        let opts = self.controls.options.help.take().is_some();
        if live || opts {
            self.close_balloon_fade();
            self.play(WHOOSH);
            true
        } else {
            false
        }
    }

    /// The relation the Relationships card in `slot` at `point` shows, if
    /// the card laid out there still shows it by `snapshot`: a card laid
    /// out before the list changed is not pressed.
    fn card_relation<'a>(
        &self,
        slot: u16,
        point: [i32; 2],
        snapshot: &'a Snapshot,
    ) -> Option<&'a sims_ui::household::Relation> {
        let (hit_slot, hit_guid) = hud::relation_at(&self.items, point)?;
        if hit_slot != slot {
            return None;
        }
        let (_, _, visible) =
            hud::visible_relations(snapshot, &self.controls, self.laid_out_view_size());
        let relation = visible.get(usize::from(slot)).copied()?;
        (relation.guid == hit_guid).then_some(relation)
    }

    /// A right press at `point`: the command it asks for, if any. 1.91
    /// sends `WM_RBUTTONDOWN` to the window under the pointer (its `+0xe8`
    /// slot), so a right press on the panel is the panel's, as a left press
    /// there is ([`Hud::covers`]):
    ///
    /// - A Relationships card centres the view on its person (`0x528bbf`,
    ///   [`Command::CentreOnRelation`]).
    /// - A family portrait toggles the camera's follow of its Sim (`0x1b`
    ///   from `0x5e4bd6`, `0x51b83d` → `0x51c4c3`, [`Command::ToggleFollow`]).
    /// - An action icon in the queue acts as a left press does: its
    ///   `+0xe8` is its `+0xe4` (`0x4cb406` → `0x4cb126`), cancelling the
    ///   action ([`Command::CancelAction`]). An icon still sliding into its
    ///   place takes the press and cancels nothing.
    /// - Anything else the panel covers takes the press and does nothing
    ///   (`0x525be1` on the control panel and the live panel, and every
    ///   other button's `0x1b`, which the live panel ignores): `Some`
    ///   [`Command::Refused`] without the error sound. So do the camera
    ///   strip (`cWinCamera` hands the press up to the control panel) and
    ///   the port's own status band, save and co-op buttons, which take
    ///   left presses too.
    /// - A help balloon takes no press (`0x5dd89e` hands it to the lot
    ///   view), and empty space is the lot's: `None`, for the camera drag.
    ///
    /// A non-modal simulation dialog is a child of the lot view, added in
    /// front of the panel (`0x4f6b95` → `0x4f6c0e`):
    ///
    /// - its dismiss box is a plain button (`0x523940..0x523957`), whose
    ///   right press (`0x5e4bd6`) posts `0x1b`, which the dialog's listener
    ///   ignores (`0x435d4e` → `0x524811`): taken, and nothing happens;
    /// - the rest of it keeps the base `+0xe8` (`0x5dd89e`), which hands the
    ///   press to the lot view, which starts the camera drag (`0x4d1fe4`):
    ///   `None`.
    ///
    /// A modal dialog and an open pie menu leave the press to the host
    /// (`None`), which starts no drag while they are up. A card laid
    /// out before the strip collapsed, the mode changed or the list changed
    /// is not centred on, and a portrait laid out before the strip
    /// collapsed or the mode changed, or for a Sim no longer in the
    /// household, is not followed; the press is still the panel's.
    pub fn right_press(
        &mut self,
        point: [i32; 2],
        world: &World,
        residential: bool,
    ) -> Option<Command> {
        if self.has_dialog() || self.menu.is_some() {
            return None;
        }
        let swallowed = Some(Command::Refused { error: false });
        if self.over_non_modal_dialog(point) {
            let on_button = self
                .dialog
                .as_ref()
                .is_some_and(|l| l.buttons.iter().any(|b| b.contains(point[0], point[1])));
            return if on_button { swallowed } else { None };
        }
        let on = |rect: Option<Rect>| rect.is_some_and(|r| r.contains(point[0], point[1]));
        if on(self.band)
            || on(self.camera_strip_rect)
            || on(self.saves_button_rect)
            || on(self.coop_button_rect)
        {
            return swallowed;
        }
        // An icon still sliding into its place takes the press but cancels
        // nothing (`0x4cb406` checks `[+0xf0]` and returns 1 either way).
        if self.controls.mode == Mode::Live && self.queue.at(point).is_some() {
            return match self.press_queue(point) {
                Some(command) => {
                    self.dismiss_help();
                    command.or(swallowed)
                }
                None => swallowed,
            };
        }
        if (self.controls.mode == Mode::Buy
            && self.controls.expanded
            && self.buy_layout.covers(point))
            || (self.controls.mode == Mode::Build
                && self.controls.expanded
                && (self.build_layout.covers(point)
                    || self
                        .dispose_popup
                        .as_ref()
                        .is_some_and(|p| p.rect.contains(point[0], point[1]))))
        {
            return swallowed;
        }
        match hud::right_press(&self.items, point)? {
            Command::CentreOnRelation { slot, guid } => {
                if !self.controls.takes_help_press() {
                    return swallowed;
                }
                let household = self.household(world, residential, self.drawn_selection);
                let snapshot = self.for_panel(household, world);
                if !hud::help_matches_snapshot(Help::Relation(slot), &snapshot, self.controls.panel)
                {
                    return swallowed;
                }
                match self.card_relation(slot, point, &snapshot) {
                    Some(relation) if relation.guid == guid => {
                        Some(Command::CentreOnRelation { slot, guid })
                    }
                    _ => swallowed,
                }
            }
            // Portraits are on the strip, shown only expanded in Live mode:
            // one laid out before the strip collapsed or the mode changed
            // follows no one.
            Command::ToggleFollow { sim } => {
                if self.controls.takes_help_press()
                    && self.resident_object_ids(world).contains(&sim)
                {
                    Some(Command::ToggleFollow { sim })
                } else {
                    swallowed
                }
            }
            _ => swallowed,
        }
    }

    /// A press at `point`: the command it asks for, if any. Commands that
    /// change only the panel are applied here too. A gadget button's
    /// press is checked against `world` and `residential` (whether the lot
    /// is, `sims_vm::Lot::residential`) as they are at the press, not as
    /// the frame drew them ([`hud::check_press`]).
    pub fn press(&mut self, point: [i32; 2], world: &World, residential: bool) -> Option<Command> {
        // Any press disarms a portrait's tip timer; a press on a portrait
        // arms it again below.
        self.portrait_tip = None;
        self.pressed_portrait = None;
        // A non-modal dialog takes only the presses on it; any other goes on
        // to what is under it.
        let non_modal = self.has_non_modal_dialog();
        self.non_modal_press = false;
        if let Some(layout) = self
            .dialog
            .clone()
            .filter(|l| !non_modal || l.rect.contains(point[0], point[1]))
        {
            self.non_modal_press = non_modal;
            // 0x5249f9: a mouse button going down on the simulation
            // dialog stops its timer until the release.
            if self.ui_dialog.is_none() && layout.rect.contains(point[0], point[1]) {
                self.auto_answer.press();
            }
            if let Some(message) = self.active_message().cloned()
                && self.dialog_state.click_entry(
                    &layout,
                    &message,
                    &self.art,
                    point,
                    self.shift_held,
                )
            {
                self.dialog_state.pressed_button = None;
                return None;
            }
            // 0x5e44b4..0x5e45fc: cTSWinBtn captures on mouse-down and marks
            // the button pressed; activation happens on matching mouse-up
            // (`Hud::release_dialog`) if the pointer is still inside it.
            let hit = layout
                .buttons
                .iter()
                .position(|r| r.contains(point[0], point[1]))
                .filter(|&idx| !self.dialog_state.is_disabled(idx));
            self.dialog_state.dragging_entry = None;
            self.dialog_state.pressed_button = hit;
            return None;
        }
        // A modal dialog that has not yet been drawn still captures every
        // press so underlying controls cannot fire through it.
        if self.has_dialog() {
            return None;
        }
        // A press on an open pie menu only marks the button held
        // (0x5eb3d1 with +0x170 clear); choosing happens on release
        // (`Hud::release_menu`, 0x5eb433).
        if self.menu.is_some() {
            self.press_menu(point);
            return None;
        }
        // The status band is drawn over everything else on the lot,
        // the icons too, and takes the press.
        if self.band.is_some_and(|b| b.contains(point[0], point[1])) {
            self.dismiss_help();
            return None;
        }
        if self.camera_strip_open
            && let Some(strip) = self.camera_strip_rect
        {
            let state = self.camera_state();
            if self.camera_panel.press(
                point[0],
                point[1],
                strip,
                &state,
                &self.camera_strings,
                &self.art,
            ) {
                // The strip's buttons are `cTSWinBtn`s: each clicks at the
                // press when enabled and errors when not (`0x5e44a8`,
                // `0x5e4486`); the release plays nothing.
                if let Some(button) = self.camera_panel.hovered() {
                    self.play(if camera_button_enabled(button, &state) {
                        CLICK
                    } else {
                        ERROR
                    });
                }
                self.dismiss_help();
                return None;
            }
        }
        // The Saves and Co-op buttons sit on the expanded Options strip:
        // laid out before `F10` or a mode change, they are gone.
        if self.options_strip_shown()
            && self
                .saves_button_rect
                .is_some_and(|r| r.contains(point[0], point[1]))
        {
            self.pressed_saves_button = true;
            return None;
        }
        if self.options_strip_shown()
            && self
                .coop_button_rect
                .is_some_and(|r| r.contains(point[0], point[1]))
        {
            self.pressed_coop_button = true;
            return None;
        }
        if self.controls.mode == Mode::Live
            && let Some(command) = self.press_queue(point)
        {
            self.dismiss_help();
            return command;
        }
        // The catalog strips' buttons and item cells are `cTSWinBtn`s too:
        // the press clicks before the strip acts on it, and a disabled
        // button errors and does nothing else.
        if self.controls.mode == Mode::Buy
            && self.controls.expanded
            && let Some(widget) = self
                .buy_layout
                .widgets
                .iter()
                .rev()
                .find(|w| w.rect.contains(point[0], point[1]))
        {
            let enabled = !matches!(
                widget.kind,
                sims_ui::buy::BuyWidgetKind::Button { enabled: false, .. }
            );
            self.play(if enabled { CLICK } else { ERROR });
            if !enabled {
                return None;
            }
        }
        if self.controls.mode == Mode::Build
            && self.controls.expanded
            && let Some(widget) = self
                .build_layout
                .widgets
                .iter()
                .rev()
                .find(|w| w.rect.contains(point[0], point[1]))
        {
            let enabled = !matches!(
                widget.kind,
                sims_ui::build::BuildWidgetKind::Button { enabled: false, .. }
            );
            self.play(if enabled { CLICK } else { ERROR });
            if !enabled {
                return None;
            }
        }
        if self.controls.mode == Mode::Buy
            && self.controls.expanded
            && let Some(command) = self.buy_layout.press(point)
        {
            let changed = self.buy_state.apply(&command);
            // Re-selecting the current subcategory does nothing at all
            // (`0x4cf4c4` and its twins return before anything else), so
            // it leaves an armed item armed.
            if !changed && matches!(command, Command::BuySubcategory(_)) {
                return None;
            }
            return Some(command);
        }
        if self.controls.mode == Mode::Build
            && self.controls.expanded
            && let Some(command) = self.build_layout.press(point)
        {
            return Some(command);
        }
        // A Sound slider laid out before `F10`, a mode change or a tab
        // change is gone: its press captures no drag ([`Hud::stale_options_press`]).
        if let Some((channel, _)) = hud::slider_at(&self.items, point)
            && !self.stale_options_press(&Command::SetVolume { channel, step: 0 })
        {
            self.dragging_slider = Some(channel);
        }
        // What the button itself sounds at the press (`0x5e4478`), before
        // what it asks for is carried out.
        let mut sound = pressed_item(&self.items, point).and_then(button_sound);
        let command = match hud::press(&self.items, point) {
            Some(command) => command,
            None => {
                // If Interests/Gifts was laid out disabled (e.g. while a pet
                // was selected) and selection switched to a human before
                // redraw, the press still opens the panel (0x51c5a6): the
                // button is enabled again by then, so it clicks.
                if let Some(panel) = hud::disabled_panel(&self.items, point) {
                    let snapshot = Snapshot::read(world, self.members(world));
                    if Selected::of(&snapshot) == Selected::Human {
                        sound = Some(ButtonSound::Click);
                        Command::OpenPanel(panel)
                    } else {
                        self.play_button_sound(sound);
                        return None;
                    }
                } else {
                    // A disabled button errors (`0x5e4484`) and hands the
                    // press on to its parent, which does nothing with it.
                    self.play_button_sound(sound);
                    // A balloon takes no press ([`Hud::covers`]): one
                    // drawn over the panel outside the subpanel is dismissed
                    // as the panel there is.
                    if !hud::in_subpanel(&self.items, point) {
                        self.dismiss_help();
                    }
                    return None;
                }
            }
        };
        // An Options control laid out before the strip collapsed (`F10`),
        // the mode changed or another tab opened is no longer there: its
        // press neither clicks nor acts.
        if self.stale_options_press(&command) {
            return None;
        }
        self.pressed_relation_sign = None;
        let mut help_snapshot = None;
        let mut pressed_relation = None;
        let mut own_mode = false;
        let command = match command {
            Command::OpenPanel(_) => {
                let snapshot = Snapshot::read(world, self.members(world));
                let selected = Selected::of(&snapshot);
                hud::check_press(command, selected, residential)
            }
            // Guard stale subpanel hit rects before redraw so a hidden control
            // (e.g. zodiac on a pet, Report Card on an adult, or Fame on a
            // regular career) does not open a balloon or play `UI_whoosh`.
            // Every help balloon's control is on the live strip, which shows
            // only expanded in Live mode: a press laid out before the strip
            // collapsed (`F10`) or the mode changed does nothing.
            Command::Help(help) => {
                if !self.controls.takes_help_press() {
                    return None;
                }
                let household = self.household(world, residential, self.drawn_selection);
                let snapshot = self.for_panel(household, world);
                if !hud::help_matches_snapshot(help, &snapshot, self.controls.panel) {
                    return None;
                }
                if let Help::Relation(slot) = help {
                    let relation = self.card_relation(slot, point, &snapshot)?;
                    pressed_relation = Some(relation.clone());
                }
                help_snapshot = Some(snapshot);
                command
            }
            // An inventory item laid out before the strip collapsed (`F10`),
            // the mode changed or another panel opened is no longer there:
            // its press neither clicks nor selects.
            Command::SelectInventoryItem(_)
                if !self.controls.takes_help_press()
                    || self.controls.panel != Some(UiPanel::Gifts) =>
            {
                return None;
            }
            // A mode button laid out before its mode was locked (a lot
            // opened for editing, or a visit, since the last redraw) acts
            // as the disabled button it now is: it plays `UI_error`
            // (`0x5e4484`) and does nothing else. The Buy and Build
            // buttons' own presses come from their panels above only while
            // that mode is current.
            Command::SetMode(mode)
                if !mode_enabled(mode, world, residential)
                    || (self.emergency_override && matches!(mode, Mode::Buy | Mode::Build)) =>
            {
                self.play(ERROR);
                return None;
            }
            Command::TogglePanel | Command::BuyToggleSort
                if !mode_enabled(self.controls.mode, world, residential)
                    || (self.emergency_override
                        && matches!(self.controls.mode, Mode::Buy | Mode::Build)) =>
            {
                self.play(ERROR);
                return None;
            }
            // Only the Live button toggles the panel in its own mode
            // (`0x53a43a..0x53a463`). The Build and Options buttons
            // (`0x53a4f4..0x53a566`) expand a collapsed panel and then set
            // their mode (`0x4cea5d`), which returns at once for the
            // current mode: on an expanded panel they only click. The
            // command still reaches the game, which in co-op submits the
            // mode again so the press outlasts a pending switch away.
            Command::TogglePanel if self.controls.mode != Mode::Live && self.controls.expanded => {
                own_mode = true;
                command
            }
            // In Camera Mode the mode is no longer Live (`0x416920` is 4),
            // so the Live button enters Live Mode, closing the strip, and
            // leaves the panel as it is.
            Command::TogglePanel if self.camera_strip_open => Command::SetMode(Mode::Live),
            other => other,
        };
        // The enabled button clicks at the press (`0x5e44a8`), whatever its
        // parent then makes of it: a refused panel press clicks too, and a
        // refused House press then errors (`0x51be1a`).
        self.play_button_sound(sound);
        if command == (Command::Refused { error: true }) {
            self.play(ERROR);
        }
        // `0x514170..0x514176` + `0x5e45d2..0x5e45f3`: Options action buttons
        // (`Save`, `Neighborhood`, `Quit`, `Reset Tutorial`) capture on press
        // and dispatch on mouse-up inside the same button so dragging off
        // cancels them cleanly.
        if let Command::OptionsAction(action) = command {
            self.pressed_options_action = Some(action);
            self.controls.pressed_options_action = Some(action);
            return None;
        }
        let open = self.controls.help.is_some() || self.controls.options.help.is_some();
        let needs_was_open = self.controls.panel == Some(UiPanel::Needs);
        let was_expanded = self.controls.expanded;
        if !own_mode {
            self.controls.apply(&command);
        }
        // The Live button in Live Mode (`0x53a43a..0x53a463`) collapses or
        // expands the panel through `0x4cfc75(state, 0)`, which whooshes
        // only when it expands (`0x4cfc93..0x4cfca6`).
        if command == Command::TogglePanel && !was_expanded && self.controls.expanded {
            self.play(WHOOSH);
        }
        if command == Command::ToggleOption(sims_ui::command::OptionsToggle::InterfaceEffects) {
            self.snap_interface_effects();
        }
        if command == Command::OpenPanel(UiPanel::Needs)
            && !needs_was_open
            && self.controls.mode == Mode::Live
            && self.controls.panel == Some(UiPanel::Needs)
        {
            self.needs_pressed(world, residential);
        }
        self.balloon_whoosh(open);
        // A job gadget's balloon is filled once, at the press (`0x530af1`),
        // from the household the press was checked against.
        if let Some(snapshot) = &help_snapshot {
            self.job_help = hud::JobHelpPress::take(self.controls.help, snapshot);
        }
        if let Some(relation) = pressed_relation
            && matches!(self.controls.help, Some(Help::Relation(_)))
        {
            self.pressed_relation_sign = self.relation_sign_for(world, &relation);
            self.modal_held_relation = Some(relation);
        } else if !matches!(self.controls.help, Some(Help::Relation(_))) {
            self.modal_held_relation = None;
        }
        // 0x5e4478 -> 0x5e4510: a press on a portrait (tooltip flag 2,
        // 0x51f0cf) arms its tip timer; hovering alone never does.
        if let Command::Select { sim } = command
            && hud::portrait_at(&self.items, point).is_some_and(|(at, _)| at == sim)
        {
            self.portrait_tip = Some(PortraitTip {
                object: sim,
                point,
                armed_us: None,
                now: false,
            });
            self.pressed_portrait = Some(sim);
        }
        Some(command)
    }

    /// A left release on an open pie menu at `point` (0x5eb433): settles
    /// the opening press, opens or leaves a submenu, chooses an entry, or
    /// closes the menu.
    pub fn release_menu(&mut self, point: [i32; 2]) -> (Release, Option<Command>) {
        self.release_menu_at(point, 0)
    }

    /// Like [`Hud::release_menu`], driving submenu transitions on
    /// [`sims_people::pie_head::PieAnimState`] at `now_ms`.
    pub fn release_menu_at(&mut self, point: [i32; 2], now_ms: u32) -> (Release, Option<Command>) {
        self.release_menu_keeping(point, now_ms, false)
    }

    /// Like [`Hud::release_menu_at`]; a choice with `keep_open` (Shift held,
    /// `0x48dd67`) leaves the menu open, settled where it is
    /// ([`crate::menu::Menu::keep_open_after_pick`]), instead of closing it.
    pub fn release_menu_keeping(
        &mut self,
        point: [i32; 2],
        now_ms: u32,
        keep_open: bool,
    ) -> (Release, Option<Command>) {
        let Some(mut menu) = self.menu.take() else {
            return (Release::Closed, None);
        };
        let release = menu.release_at(&self.art, point, now_ms);
        match release {
            Release::Chose(choice) => {
                let command =
                    u16::try_from(choice)
                        .ok()
                        .map(|interaction| Command::ChooseInteraction {
                            sim: menu.person,
                            object: menu.object,
                            interaction,
                        });
                if keep_open {
                    menu.keep_open_after_pick();
                    self.menu = Some(menu);
                }
                (release, command)
            }
            Release::Settled => {
                // Settling does not create a new cursor warp (`0x5eb53c`);
                // leave the pointer at the release coordinate rather than
                // re-applying an unconsumed opening warp.
                self.menu = Some(menu);
                (release, None)
            }
            Release::Stays => {
                // A submenu opening (`0x48da4f`) and the first menu shown
                // again on the way back (`0x48db38` -> `0x48d8d0`) each
                // show the menu window (vtable `+0x254`, `0x5eba03`),
                // which plays its appear sound again (`0x5eba1b`).
                self.play(PIE_APPEAR);
                if let Some(point) = menu.pending_pointer() {
                    self.controls.pointer = Some(point);
                }
                self.menu = Some(menu);
                (release, None)
            }
            Release::Closed => (release, None),
        }
    }

    /// A left release on an open pie menu while the pointer is outside the
    /// window: settles a moved opening menu or closes the pie.
    pub fn release_menu_outside(&mut self) -> Release {
        let Some(mut menu) = self.menu.take() else {
            return Release::Closed;
        };
        let release = menu.release_outside();
        if release == Release::Settled {
            self.menu = Some(menu);
        }
        release
    }
}

/// What a panel button sounds at its press (`0x5e4478`): `UI_click`
/// (event 1) when it is enabled, `UI_error` (event 8) when it is not, each
/// only if its sound mask (`+0x150`) has the bit (`0x5e4855`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonSound {
    Click,
    Error,
}

impl Hud {
    /// A left press at `point` on the open pie menu (`0x5eb3d1`): it marks
    /// the button held ([`crate::menu::Menu::press`]) and, with an entry highlighted
    /// (`+0xd4 > -1`), plays the select sound (`0x5eb40f..0x5eb426`). True
    /// if the held state changed.
    pub fn press_menu(&mut self, point: [i32; 2]) -> bool {
        let Some(menu) = &mut self.menu else {
            return false;
        };
        let changed = menu.press();
        if menu.hovered(point).1.is_some() {
            self.play(PIE_SELECT);
        }
        changed
    }

    /// Whether `command` comes from an Options control that is no longer
    /// laid out: the whole panel shows only expanded in Options mode, so a
    /// press laid out before the strip collapsed (`F10`) or the mode changed
    /// is stale, and a subpanel control is stale once another tab (or none)
    /// is open. A stale control's press neither clicks nor acts, and a
    /// stale slider captures no drag.
    ///
    /// A control captured at a press that was not stale goes stale the same
    /// way before its release: its drag and release then act no more.
    pub(super) fn stale_options_press(&self, command: &Command) -> bool {
        let Some(tab) = options_control_tab(command) else {
            return false;
        };
        !self.options_strip_shown() || tab.is_some_and(|tab| self.controls.options.tab != Some(tab))
    }

    /// Whether the Options panel is shown: Options mode, the strip
    /// expanded.
    pub(super) fn options_strip_shown(&self) -> bool {
        self.controls.mode == Mode::Options && self.controls.expanded
    }

    fn play_button_sound(&mut self, sound: Option<ButtonSound>) {
        match sound {
            Some(ButtonSound::Click) => self.play(CLICK),
            Some(ButtonSound::Error) => self.play(ERROR),
            None => {}
        }
    }
}

/// Whether the camera strip's `button` takes a press, by `sims_ui`'s own
/// rule for it (`CameraPanel::press`): the album only while there is one,
/// Custom only while it is the size.
fn camera_button_enabled(button: CameraButton, state: &CameraState) -> bool {
    match button {
        CameraButton::ViewAlbum => state.album_enabled,
        CameraButton::Custom => state.size == camera::SnapshotSize::Custom,
        _ => true,
    }
}

/// The item a press at `point` lands on, by `sims_ui`'s own hit rule
/// ([`hud::press`]): each item that has a command, and each button,
/// disabled ones too, is given a stand-in command naming it, and the
/// command the press finds names the item. Marking a button changes no
/// hit, since a button takes presses with or without a command. A slider
/// answers with its volume step, so a press on one finds nothing.
pub(super) fn pressed_item(items: &[Item], point: [i32; 2]) -> Option<&Item> {
    let marked: Vec<Item> = items
        .iter()
        .enumerate()
        .map(|(n, item)| Item {
            command: (item.command.is_some() || matches!(item.kind, hud::Kind::Button { .. }))
                .then(|| Command::InterestsPage(u32::try_from(n).unwrap_or(u32::MAX))),
            ..item.clone()
        })
        .collect();
    match hud::press(&marked, point)? {
        Command::InterestsPage(n) => items.get(usize::try_from(n).ok()?),
        _ => None,
    }
}

/// The sound a press on `item` makes by itself. Every button of the lot
/// panels is a `cTSWinBtn` (constructor `0x5e3844`) with press handler
/// `0x5e4478` and the default mask 9 (`0x5e38a9`), click and error:
///
/// - the control panel's 16 buttons (`+0xd8..+0x114`, handler
///   `0x53a2c3`): the modes, rotate, zoom, floors, roof, walls, the
///   camera and the money box (`+0x108`, enabled at `0x5390e2`), which
///   is laid out as an area that opens the Budget dialog;
/// - the live panel's gadget, list and page buttons, and the portraits
///   (`0x5189e5`), whose press also selects with a click of its own
///   (`0x4cfa51`);
/// - the Options panel's tabs, actions, checkboxes and radios;
/// - every help balloon's trigger and every inventory item. Their classes
///   all derive from `cTSWinBtn`, keep its mask and are never disabled.
///   `cWinMotive` (the needs), `cWinPersonality` (the traits),
///   `cWinInterest`, `cWinRelationship` and `cWinGift` (the inventory)
///   press through `0x50e854`, which only calls `0x5e4478`. The report
///   card, the job's skills and gadgets, the pet skills and the fame
///   controls are `cFlashyBtn` (`0x52c60d`), or `cPerformanceBtn` for the
///   performance. The sign (`0x519df1`) and the house labels
///   (`0x52df1e`) are plain `cTSWinBtn`s.
/// - the Options panel's help labels, the setting names that open its
///   help balloon (`0x516719..0x51679a`). Each is a plain `cTSWinBtn`
///   (`0x514578`, `0x514867`, `0x515067`, `0x5155c3`, `0x515b88`) with
///   no picture (`+0x19c`), a toggle (`+0xf8 = 2`), a font (`0x5e418b`)
///   and its help record (`+0xac`); the panel neither changes its mask
///   nor disables it.
///
/// The pause, speed and help buttons clear their mask
/// (`0x538d23..0x538fd7`), so they make no button sound at all. A Sound
/// volume slider is a `cTSWinSlider` (vtable `0x6758d4`), which is no
/// `cTSWinBtn`. Its press, drag and release (`0x5f6245`, `0x5f62ef`,
/// `0x5f6294`) and the Options panel's answer (`0x516624..0x5166ab`)
/// call no sound, so it is silent.
pub(super) fn button_sound(item: &Item) -> Option<ButtonSound> {
    use sims_ui::hud::id;
    let enabled = if item.command.is_some() {
        ButtonSound::Click
    } else {
        ButtonSound::Error
    };
    match item.kind {
        hud::Kind::Button {
            id: id::HELP | id::NORMAL | id::FAST | id::ULTRA,
            ..
        } => None,
        hud::Kind::Button { .. } | hud::Kind::Toggle { .. } | hud::Kind::Portrait { .. } => {
            Some(enabled)
        }
        hud::Kind::Area if item.command == Some(Command::OpenBudget) => Some(ButtonSound::Click),
        _ if matches!(
            item.command,
            Some(Command::Help(_) | Command::OptionsHelp(_) | Command::SelectInventoryItem(_))
        ) =>
        {
            Some(ButtonSound::Click)
        }
        _ => None,
    }
}

/// Where the Options panel (`cWinOptions`) lays out the control that
/// sends `command`:
/// - `None`: not an Options control;
/// - `Some(None)`: on the panel whatever tab is open, as the top-row
///   Neighborhood, Save and Quit buttons (`0x514101..0x514235`) and the
///   three tab buttons (`0x514236..0x514374`) are;
/// - `Some(Some(tab))`: only on `tab`'s subpanel. Graphics lays out the
///   checkboxes, detail radios and their labels (`0x514578`, `0x514867`),
///   Sound the volume sliders and their rows (`0x515067`), and Play its
///   checkboxes, labels and Reset Tutorial (`0x5155c3`, `0x515939..0x515a59`,
///   `0x515b88`).
fn options_control_tab(command: &Command) -> Option<Option<sims_ui::command::OptionsTab>> {
    use sims_ui::command::{OptionsAction as A, OptionsHelp as H, OptionsTab, OptionsToggle as T};
    Some(match *command {
        Command::OpenOptionsTab(_)
        | Command::OptionsAction(A::Neighborhood | A::Save | A::Quit) => None,
        Command::OptionsAction(A::TutorialReset) => Some(OptionsTab::Play),
        Command::SetDetail { .. }
        | Command::ToggleOption(T::AntiAlias | T::Shadows | T::Lighting | T::InterfaceEffects)
        | Command::OptionsHelp(
            H::AntiAlias
            | H::Shadows
            | H::Lighting
            | H::InterfaceEffects
            | H::TerrainDetail
            | H::CharacterDetail,
        ) => Some(OptionsTab::Graphics),
        Command::SetVolume { .. } | Command::OptionsHelp(H::Fx | H::Music | H::Vox) => {
            Some(OptionsTab::Sound)
        }
        Command::ToggleOption(
            T::AutoCentering
            | T::FreeWill
            | T::EdgeScrolling
            | T::SimInBackground
            | T::QuickTips
            | T::AutoSnapshot
            | T::LivePip
            | T::ExportHtml,
        )
        | Command::OptionsHelp(
            H::AutoCentering
            | H::FreeWill
            | H::EdgeScrolling
            | H::SimInBackground
            | H::ResetTutorial
            | H::QuickTips
            | H::AutoSnapshot
            | H::LivePip
            | H::ExportHtml,
        ) => Some(OptionsTab::Play),
        _ => return None,
    })
}
