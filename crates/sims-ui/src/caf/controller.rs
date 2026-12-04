//! Opening the screens, accessors, tooltips, and pointer and keyboard input.

use super::*;

impl CafController {
    /// Starts a fresh Create-a-Family session with localized `texts`.
    pub fn new(texts: CafTexts) -> Self {
        Self {
            screen: CafScreen::Family,
            family: FamilyDraft::default(),
            selected_member: None,
            editing_sim: None,
            saved_look_indices: [(0, 0); 4],
            confirm: None,
            focus: FocusField::FamilyLastName,
            text_state: TextFieldState::default(),
            hovered: None,
            pressed: None,
            active_slider: None,
            dragging_preview_x: None,
            clock_us: 0,
            texts,
        }
    }

    /// Starts Create-a-Family pre-populated with an existing [`FamilyDraft`].
    /// Members past [`MAX_MEMBERS`] are truncated so the roster matches what
    /// the screen renders and commits.
    pub fn with_family(texts: CafTexts, mut family: FamilyDraft) -> Self {
        family.members.truncate(MAX_MEMBERS);
        let mut ctrl = Self::new(texts);
        let name_len = family.last_name.chars().count();
        ctrl.selected_member = (!family.members.is_empty()).then_some(0);
        ctrl.family = family;
        ctrl.text_state.caret = name_len;
        ctrl
    }

    pub const fn screen(&self) -> CafScreen {
        self.screen
    }

    pub const fn family(&self) -> &FamilyDraft {
        &self.family
    }

    /// Updates the rendered portrait bitmap for household member `index`.
    pub fn set_member_portrait(&mut self, index: usize, portrait: Option<Image>) -> bool {
        let Some(member) = self.family.members.get_mut(index) else {
            return false;
        };
        member.portrait = portrait;
        true
    }

    pub const fn selected_member(&self) -> Option<usize> {
        self.selected_member
    }

    pub fn editing_sim(&self) -> Option<&SimDraft> {
        self.editing_sim.as_ref().map(|(_, sim)| sim)
    }

    pub fn editing_sim_mut(&mut self) -> Option<&mut SimDraft> {
        self.editing_sim.as_mut().map(|(_, sim)| sim)
    }

    pub const fn confirm(&self) -> Option<ConfirmKind> {
        self.confirm
    }

    pub const fn focus(&self) -> FocusField {
        self.focus
    }

    pub const fn hovered(&self) -> Option<ControlId> {
        self.hovered
    }

    pub const fn texts(&self) -> &CafTexts {
        &self.texts
    }

    /// Updates available head/body catalog counts for the currently edited Sim.
    pub fn set_skin_catalog_counts(&mut self, head_count: usize, body_count: usize) {
        if let Some((_, sim)) = &mut self.editing_sim {
            sim.appearance.set_catalog_counts(head_count, body_count);
            let slot = look_slot(sim.appearance.age, sim.appearance.gender);
            self.saved_look_indices[slot] = (sim.appearance.head_index, sim.appearance.body_index);
        }
    }

    /// Whether the `Add a Sim` button on the Family screen is enabled
    /// (`cWinDesignFamily` `0x549ab9..0x549af4`: requires a non-empty family
    /// last name and fewer than [`MAX_MEMBERS`] members).
    pub fn can_click_add_sim(&self) -> bool {
        self.family.can_add_member() && !self.family.last_name.trim().is_empty()
    }

    /// Advances the text-field caret blink timer (`500 ms` half-period).
    pub fn tick(&mut self, clock_us: u64) -> bool {
        self.clock_us = clock_us;
        self.text_state.sync_blink(clock_us)
    }

    /// Current tooltip string for the hovered control, if any.
    ///
    /// Only a control of the screen on show has one: a click that changes
    /// screens (Add, Edit, Done, Cancel) leaves the pointer's last hover
    /// on a control of the screen it left until the pointer moves, and
    /// that hidden control's tip does not show over the new screen.
    pub fn tooltip(&self) -> Option<&str> {
        let control = self.hovered?;
        let family_control = matches!(
            control,
            ControlId::FamilyAdd
                | ControlId::FamilyDelete
                | ControlId::FamilyEdit
                | ControlId::FamilyDone
                | ControlId::FamilyCancel
        );
        if family_control != (self.screen == CafScreen::Family) {
            return None;
        }
        let t = &self.texts;
        Some(match control {
            ControlId::FamilyAdd => &t.tip_add_sim,
            ControlId::FamilyDelete => &t.tip_delete_sim,
            ControlId::FamilyEdit => &t.tip_edit_sim,
            ControlId::FamilyDone => &t.tip_family_done,
            ControlId::FamilyCancel => &t.tip_family_cancel,
            ControlId::SimAdult => &t.tip_adult,
            ControlId::SimChild => &t.tip_child,
            ControlId::SimFemale => &t.tip_female,
            ControlId::SimMale => &t.tip_male,
            ControlId::SimDark => &t.tip_dark,
            ControlId::SimMedium => &t.tip_medium,
            ControlId::SimLight => &t.tip_light,
            ControlId::HeadPrev => &t.tip_prev_head,
            ControlId::HeadNext => &t.tip_next_head,
            ControlId::BodyPrev => &t.tip_prev_body,
            ControlId::BodyNext => &t.tip_next_body,
            ControlId::ZodiacBadge => &t.zodiac_tooltip,
            ControlId::SimDone => &t.tip_sim_done,
            ControlId::SimCancel => &t.tip_sim_cancel,
            ControlId::MemberSlot(_)
            | ControlId::RotateLeft
            | ControlId::RotateRight
            | ControlId::TraitSlider(_)
            | ControlId::DialogPrimary
            | ControlId::DialogSecondary => return None,
        })
    }

    /// Forgets the hover when the pointer leaves the window, keeping any
    /// press, slider or turntable drag it holds. Returns whether a control
    /// was hovered (its tooltip goes with it).
    pub fn clear_hover(&mut self) -> bool {
        self.hovered.take().is_some()
    }

    pub(super) fn clear_pointer_capture(&mut self) {
        self.pressed = None;
        self.active_slider = None;
        self.dragging_preview_x = None;
    }

    /// Opens the Create-a-Sim screen for a new Sim (if under [`MAX_MEMBERS`]).
    pub fn begin_add_sim(&mut self) -> Option<CafCommand> {
        if !self.family.can_add_member() {
            return None;
        }
        self.clear_pointer_capture();
        self.saved_look_indices = [(0, 0); 4];
        self.editing_sim = Some((None, SimDraft::default()));
        self.screen = CafScreen::EditSim;
        self.confirm = None;
        self.focus = FocusField::SimFirstName;
        self.text_state.reset_to_end("", self.clock_us);
        Some(CafCommand::OpenSimEditor { index: None })
    }

    /// Opens the Create-a-Sim screen to edit household member `index`.
    pub fn begin_edit_sim(&mut self, index: usize) -> Option<CafCommand> {
        let member = self.family.members.get(index)?.clone();
        if member.kind != MemberKind::Sim {
            return None;
        }
        self.clear_pointer_capture();
        self.saved_look_indices = [(0, 0); 4];
        let slot = look_slot(member.appearance.age, member.appearance.gender);
        self.saved_look_indices[slot] =
            (member.appearance.head_index, member.appearance.body_index);
        let name_len = member.first_name.chars().count();
        self.editing_sim = Some((Some(index), member));
        self.screen = CafScreen::EditSim;
        self.confirm = None;
        self.focus = FocusField::SimFirstName;
        self.text_state.caret = name_len;
        self.text_state.caret_visible = true;
        self.text_state.blink_since_us = self.clock_us;
        Some(CafCommand::OpenSimEditor { index: Some(index) })
    }

    /// Handles pointer motion for hover state, active slider drags, and
    /// turntable preview rotation drags.
    pub fn pointer_move(&mut self, x: i32, y: i32, frame_size: [u32; 2]) -> Option<CafCommand> {
        let layout = CafLayout::compute(frame_size[0], frame_size[1]);
        self.hovered = self.hit_test(x, y, &layout);

        if self.confirm.is_some() {
            return None;
        }

        if let Some(trait_) = self.active_slider {
            self.apply_slider_at(trait_, x, &layout);
            return None;
        }

        if let Some(prev_x) = self.dragging_preview_x {
            let dx = x - prev_x;
            self.dragging_preview_x = Some(x);
            if dx != 0
                && let Some((_, sim)) = &mut self.editing_sim
            {
                sim.appearance.rotate_preview(dx as f32 * 1.5);
                return Some(CafCommand::RotatePreview(sim.appearance.preview_yaw_deg));
            }
        }
        None
    }

    /// Handles a left mouse button press at `(x, y)` in frame coordinates.
    pub fn pointer_down(&mut self, x: i32, y: i32, frame_size: [u32; 2]) -> Option<CafCommand> {
        let layout = CafLayout::compute(frame_size[0], frame_size[1]);
        let hit = self.hit_test(x, y, &layout);
        self.hovered = hit;
        self.pressed = hit;

        if let Some(kind) = self.confirm {
            return match hit {
                Some(ControlId::DialogPrimary) => self.accept_confirm(kind),
                Some(ControlId::DialogSecondary) => {
                    self.confirm = None;
                    None
                }
                _ => None,
            };
        }

        match self.screen {
            CafScreen::Family => self.handle_family_click(x, y, hit, &layout),
            CafScreen::EditSim => self.handle_sim_click(x, y, hit, &layout),
        }
    }

    /// Handles a left double-click at `(x, y)` in frame coordinates, matching
    /// `cWinDesignFamily`'s distinct double-click dispatch (`0x5491d6` ->
    /// `0x54921b..0x54924d`): double-clicking a human household member portrait
    /// selects it and opens Create-a-Sim for that member.
    pub fn pointer_double_click(
        &mut self,
        x: i32,
        y: i32,
        frame_size: [u32; 2],
    ) -> Option<CafCommand> {
        let layout = CafLayout::compute(frame_size[0], frame_size[1]);
        let hit = self.hit_test(x, y, &layout);
        self.hovered = hit;
        if self.confirm.is_some() {
            return self.pointer_down(x, y, frame_size);
        }
        if self.screen == CafScreen::Family
            && let Some(ControlId::MemberSlot(i)) = hit
            && i < self.family.members.len()
        {
            self.selected_member = Some(i);
            return self.begin_edit_sim(i);
        }
        self.pointer_down(x, y, frame_size)
    }

    /// Handles left mouse button release.
    pub fn pointer_up(&mut self) {
        self.pressed = None;
        self.active_slider = None;
        self.dragging_preview_x = None;
    }

    /// Handles a typed character into the currently focused text input.
    pub fn key_char(&mut self, ch: char) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        let clock = self.clock_us;
        let focus = self.focus;
        let mut state = self.text_state;
        let changed = match self.active_text_mut() {
            Some((text, max_chars, multiline)) => {
                let ok = state.insert_char(text, ch, max_chars, multiline);
                if ok {
                    state.blink_since_us = clock;
                }
                ok
            }
            None => false,
        };
        if changed {
            self.focus = focus;
            self.text_state = state;
        }
        changed
    }

    pub fn key_backspace(&mut self) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        let mut state = self.text_state;
        let changed = self
            .active_text_mut()
            .is_some_and(|(text, _, _)| state.backspace(text));
        if changed {
            state.blink_since_us = self.clock_us;
            self.text_state = state;
        }
        changed
    }

    pub fn key_delete(&mut self) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        let mut state = self.text_state;
        let changed = self
            .active_text_mut()
            .is_some_and(|(text, _, _)| state.delete(text));
        if changed {
            state.blink_since_us = self.clock_us;
            self.text_state = state;
        }
        changed
    }

    pub fn key_left(&mut self) {
        if self.confirm.is_none() {
            self.text_state.move_left();
            self.text_state.blink_since_us = self.clock_us;
        }
    }

    pub fn key_right(&mut self) {
        if self.confirm.is_none() {
            let len = self.active_text().map_or(0, |t| t.chars().count());
            self.text_state.caret = (self.text_state.caret + 1).min(len);
            self.text_state.caret_visible = true;
            self.text_state.blink_since_us = self.clock_us;
        }
    }

    pub fn key_home(&mut self) {
        if self.confirm.is_none() {
            self.text_state.move_home();
            self.text_state.blink_since_us = self.clock_us;
        }
    }

    pub fn key_end(&mut self) {
        if self.confirm.is_none() {
            let len = self.active_text().map_or(0, |t| t.chars().count());
            self.text_state.caret = len;
            self.text_state.caret_visible = true;
            self.text_state.blink_since_us = self.clock_us;
        }
    }

    /// Cycles focus between the active screen's name and bio fields.
    pub fn key_tab(&mut self) {
        if self.confirm.is_some() {
            return;
        }
        self.focus = match (self.screen, self.focus) {
            (CafScreen::Family, FocusField::FamilyLastName) => FocusField::FamilyBio,
            (CafScreen::Family, _) => FocusField::FamilyLastName,
            (CafScreen::EditSim, FocusField::SimFirstName) => FocusField::SimBio,
            (CafScreen::EditSim, _) => FocusField::SimFirstName,
        };
        let len = self.active_text().map_or(0, |t| t.chars().count());
        self.text_state.caret = len;
        self.text_state.caret_visible = true;
        self.text_state.blink_since_us = self.clock_us;
    }

    /// Handles `Enter`: confirms an open dialog, or inserts a newline in a
    /// focused bio field.
    pub fn key_enter(&mut self) -> Option<CafCommand> {
        if let Some(kind) = self.confirm {
            return self.accept_confirm(kind);
        }
        if matches!(self.focus, FocusField::FamilyBio | FocusField::SimBio) {
            self.key_char('\n');
        }
        None
    }

    /// Handles `Escape`: dismisses an open confirmation dialog, or triggers
    /// Cancel on the active screen.
    pub fn key_escape(&mut self) -> Option<CafCommand> {
        if self.confirm.take().is_some() {
            return None;
        }
        match self.screen {
            CafScreen::Family => self.request_cancel_family(),
            CafScreen::EditSim => self.cancel_sim(),
        }
    }

    fn active_text(&self) -> Option<&str> {
        match (self.screen, self.focus) {
            (CafScreen::Family, FocusField::FamilyLastName) => Some(&self.family.last_name),
            (CafScreen::Family, FocusField::FamilyBio) => Some(&self.family.bio),
            (CafScreen::EditSim, FocusField::SimFirstName) => self
                .editing_sim
                .as_ref()
                .map(|(_, s)| s.first_name.as_str()),
            (CafScreen::EditSim, FocusField::SimBio) => {
                self.editing_sim.as_ref().map(|(_, s)| s.bio.as_str())
            }
            _ => None,
        }
    }

    fn active_text_mut(&mut self) -> Option<(&mut String, usize, bool)> {
        match (self.screen, self.focus) {
            (CafScreen::Family, FocusField::FamilyLastName) => {
                Some((&mut self.family.last_name, FAMILY_NAME_MAX, false))
            }
            (CafScreen::Family, FocusField::FamilyBio) => {
                Some((&mut self.family.bio, BIO_MAX, true))
            }
            (CafScreen::EditSim, FocusField::SimFirstName) => self
                .editing_sim
                .as_mut()
                .map(|(_, s)| (&mut s.first_name, FIRST_NAME_MAX, false)),
            (CafScreen::EditSim, FocusField::SimBio) => self
                .editing_sim
                .as_mut()
                .map(|(_, s)| (&mut s.bio, BIO_MAX, true)),
            _ => None,
        }
    }

    pub(super) fn set_focus(&mut self, field: FocusField) {
        self.focus = field;
        let len = self.active_text().map_or(0, |t| t.chars().count());
        self.text_state.caret = len;
        self.text_state.caret_visible = true;
        self.text_state.blink_since_us = self.clock_us;
    }
}
