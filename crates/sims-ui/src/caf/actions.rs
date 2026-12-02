//! Clicks on the family and sim screens, edits, confirmations and hit
//! testing.

use super::*;

impl CafController {
    pub(super) fn handle_family_click(
        &mut self,
        x: i32,
        y: i32,
        hit: Option<ControlId>,
        layout: &CafLayout,
    ) -> Option<CafCommand> {
        if layout.family_name_field.contains(x, y) {
            self.set_focus(FocusField::FamilyLastName);
            return None;
        }
        if layout.family_bio_field.contains(x, y) {
            self.set_focus(FocusField::FamilyBio);
            return None;
        }

        match hit {
            Some(ControlId::MemberSlot(i)) => {
                if i < self.family.members.len() {
                    self.selected_member = Some(i);
                }
                None
            }
            Some(ControlId::FamilyAdd) => {
                if self.can_click_add_sim() {
                    self.begin_add_sim()
                } else {
                    None
                }
            }
            Some(ControlId::FamilyEdit) => {
                let idx = self.selected_member?;
                self.begin_edit_sim(idx)
            }
            Some(ControlId::FamilyDelete) => {
                let idx = self.selected_member?;
                if idx < self.family.members.len() {
                    self.confirm = Some(ConfirmKind::DeleteSim(idx));
                }
                None
            }
            Some(ControlId::FamilyDone) => {
                if self.family.can_finish() {
                    self.confirm = Some(ConfirmKind::FinishFamily);
                }
                None
            }
            Some(ControlId::FamilyCancel) => self.request_cancel_family(),
            _ => None,
        }
    }

    pub(super) fn handle_sim_click(
        &mut self,
        x: i32,
        y: i32,
        hit: Option<ControlId>,
        layout: &CafLayout,
    ) -> Option<CafCommand> {
        if layout.sim_name_field.contains(x, y) {
            self.set_focus(FocusField::SimFirstName);
            return None;
        }
        if layout.sim_bio_field.contains(x, y) {
            self.set_focus(FocusField::SimBio);
            return None;
        }

        match hit {
            Some(ControlId::SimAdult) => self.set_age(Age::Adult),
            Some(ControlId::SimChild) => self.set_age(Age::Child),
            Some(ControlId::SimLight) => self.set_skin(SkinTone::Light),
            Some(ControlId::SimMedium) => self.set_skin(SkinTone::Medium),
            Some(ControlId::SimDark) => self.set_skin(SkinTone::Dark),
            Some(ControlId::SimMale) => self.set_gender(Gender::Male),
            Some(ControlId::SimFemale) => self.set_gender(Gender::Female),
            Some(ControlId::HeadPrev) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                if sim.appearance.head_count < 2 {
                    return None;
                }
                let prev = sim.appearance.head_index;
                sim.appearance.prev_head();
                let slot = look_slot(sim.appearance.age, sim.appearance.gender);
                let saved = (sim.appearance.head_index, sim.appearance.body_index);
                let changed = sim.appearance.head_index != prev;
                let out = changed.then(|| CafCommand::AppearanceChanged(sim.appearance.clone()));
                self.saved_look_indices[slot] = saved;
                out
            }
            Some(ControlId::HeadNext) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                if sim.appearance.head_count < 2 {
                    return None;
                }
                let prev = sim.appearance.head_index;
                sim.appearance.next_head();
                let slot = look_slot(sim.appearance.age, sim.appearance.gender);
                let saved = (sim.appearance.head_index, sim.appearance.body_index);
                let changed = sim.appearance.head_index != prev;
                let out = changed.then(|| CafCommand::AppearanceChanged(sim.appearance.clone()));
                self.saved_look_indices[slot] = saved;
                out
            }
            Some(ControlId::BodyPrev) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                if sim.appearance.body_count < 2 {
                    return None;
                }
                let prev = sim.appearance.body_index;
                sim.appearance.prev_body();
                let slot = look_slot(sim.appearance.age, sim.appearance.gender);
                let saved = (sim.appearance.head_index, sim.appearance.body_index);
                let changed = sim.appearance.body_index != prev;
                let out = changed.then(|| CafCommand::AppearanceChanged(sim.appearance.clone()));
                self.saved_look_indices[slot] = saved;
                out
            }
            Some(ControlId::BodyNext) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                if sim.appearance.body_count < 2 {
                    return None;
                }
                let prev = sim.appearance.body_index;
                sim.appearance.next_body();
                let slot = look_slot(sim.appearance.age, sim.appearance.gender);
                let saved = (sim.appearance.head_index, sim.appearance.body_index);
                let changed = sim.appearance.body_index != prev;
                let out = changed.then(|| CafCommand::AppearanceChanged(sim.appearance.clone()));
                self.saved_look_indices[slot] = saved;
                out
            }
            Some(ControlId::RotateLeft) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                sim.appearance.rotate_preview(-30.0);
                Some(CafCommand::RotatePreview(sim.appearance.preview_yaw_deg))
            }
            Some(ControlId::RotateRight) => {
                let (_, sim) = self.editing_sim.as_mut()?;
                sim.appearance.rotate_preview(30.0);
                Some(CafCommand::RotatePreview(sim.appearance.preview_yaw_deg))
            }
            Some(ControlId::TraitSlider(trait_)) => {
                self.active_slider = Some(trait_);
                self.apply_slider_at(trait_, x, layout);
                None
            }
            Some(ControlId::ZodiacBadge) => {
                if let Some((_, sim)) = &mut self.editing_sim {
                    sim.personality.cycle_zodiac();
                }
                None
            }
            Some(ControlId::SimDone) => self.request_finish_sim(),
            Some(ControlId::SimCancel) => self.cancel_sim(),
            _ => {
                if layout.preview_rect.contains(x, y) {
                    self.dragging_preview_x = Some(x);
                }
                None
            }
        }
    }

    fn set_age(&mut self, age: Age) -> Option<CafCommand> {
        let (_, sim) = self.editing_sim.as_mut()?;
        if sim.appearance.age != age {
            let old_slot = look_slot(sim.appearance.age, sim.appearance.gender);
            self.saved_look_indices[old_slot] =
                (sim.appearance.head_index, sim.appearance.body_index);
            sim.appearance.age = age;
            let new_slot = look_slot(sim.appearance.age, sim.appearance.gender);
            let (head, body) = self.saved_look_indices[new_slot];
            sim.appearance.head_index = head;
            sim.appearance.body_index = body;
            return Some(CafCommand::AppearanceChanged(sim.appearance.clone()));
        }
        None
    }

    fn set_gender(&mut self, gender: Gender) -> Option<CafCommand> {
        let (_, sim) = self.editing_sim.as_mut()?;
        if sim.appearance.gender != gender {
            let old_slot = look_slot(sim.appearance.age, sim.appearance.gender);
            self.saved_look_indices[old_slot] =
                (sim.appearance.head_index, sim.appearance.body_index);
            sim.appearance.gender = gender;
            let new_slot = look_slot(sim.appearance.age, sim.appearance.gender);
            let (head, body) = self.saved_look_indices[new_slot];
            sim.appearance.head_index = head;
            sim.appearance.body_index = body;
            return Some(CafCommand::AppearanceChanged(sim.appearance.clone()));
        }
        None
    }

    fn set_skin(&mut self, skin: SkinTone) -> Option<CafCommand> {
        let (_, sim) = self.editing_sim.as_mut()?;
        if sim.appearance.skin_tone != skin {
            let slot = look_slot(sim.appearance.age, sim.appearance.gender);
            self.saved_look_indices[slot] = (sim.appearance.head_index, sim.appearance.body_index);
            sim.appearance.skin_tone = skin;
            let (head, body) = self.saved_look_indices[slot];
            sim.appearance.head_index = head;
            sim.appearance.body_index = body;
            return Some(CafCommand::AppearanceChanged(sim.appearance.clone()));
        }
        None
    }

    pub(super) fn apply_slider_at(&mut self, trait_: Trait, x: i32, layout: &CafLayout) {
        let rect = layout.trait_sliders[trait_.index()];
        if rect.width <= 0 {
            return;
        }
        let rel = x - rect.x;
        let target = if rel <= 0 {
            0
        } else {
            let pip = ((i64::from(rel) * i64::from(TRAIT_MAX)) / i64::from(rect.width)) + 1;
            pip.clamp(1, i64::from(TRAIT_MAX)) as u8
        };
        if let Some((_, sim)) = &mut self.editing_sim {
            sim.personality.set(trait_, target);
        }
    }

    fn request_finish_sim(&mut self) -> Option<CafCommand> {
        let (_, sim) = self.editing_sim.as_ref()?;
        if sim.first_name.trim().is_empty()
            || sim.appearance.head_count == 0
            || sim.appearance.body_count == 0
        {
            return None;
        }
        if sim.personality.remaining() > 0 {
            self.clear_pointer_capture();
            self.confirm = Some(ConfirmKind::MorePersonality);
            return None;
        }
        self.commit_sim()
    }

    fn commit_sim(&mut self) -> Option<CafCommand> {
        self.clear_pointer_capture();
        let (slot, sim) = self.editing_sim.take()?;
        let (index, is_new) = match slot {
            Some(i) if i < self.family.members.len() => {
                self.family.members[i] = sim;
                (i, false)
            }
            _ => {
                if !self.family.can_add_member() {
                    self.screen = CafScreen::Family;
                    return None;
                }
                self.family.members.push(sim);
                (self.family.members.len() - 1, true)
            }
        };
        self.selected_member = Some(index);
        self.screen = CafScreen::Family;
        self.confirm = None;
        self.set_focus(FocusField::FamilyLastName);
        Some(CafCommand::SimSaved { index, is_new })
    }

    pub(super) fn cancel_sim(&mut self) -> Option<CafCommand> {
        self.clear_pointer_capture();
        self.editing_sim = None;
        self.screen = CafScreen::Family;
        self.confirm = None;
        self.set_focus(FocusField::FamilyLastName);
        Some(CafCommand::CancelSim)
    }

    pub(super) fn request_cancel_family(&mut self) -> Option<CafCommand> {
        self.clear_pointer_capture();
        // `cWinDesignFamily` `0x54976a..0x54979d`: only prompt confirmation
        // when the draft family has at least one member.
        if !self.family.members.is_empty() {
            self.confirm = Some(ConfirmKind::CancelFamily);
            None
        } else {
            Some(CafCommand::CancelFamily)
        }
    }

    pub(super) fn accept_confirm(&mut self, kind: ConfirmKind) -> Option<CafCommand> {
        self.confirm = None;
        match kind {
            ConfirmKind::DeleteSim(idx) => {
                if idx < self.family.members.len() {
                    self.family.members.remove(idx);
                    // `cWinDesignFamily` `0x5494fe`: clears selection to -1 on delete.
                    self.selected_member = None;
                    return Some(CafCommand::SimDeleted(idx));
                }
                None
            }
            ConfirmKind::CancelFamily => Some(CafCommand::CancelFamily),
            ConfirmKind::FinishFamily => {
                if self.family.can_finish() {
                    Some(CafCommand::CommitFamily(self.family.clone()))
                } else {
                    None
                }
            }
            ConfirmKind::MorePersonality => self.commit_sim(),
        }
    }

    pub(super) fn hit_test(&self, x: i32, y: i32, layout: &CafLayout) -> Option<ControlId> {
        if self.confirm.is_some() {
            if layout.dialog_primary.contains(x, y) {
                return Some(ControlId::DialogPrimary);
            }
            if layout.dialog_secondary.contains(x, y) {
                return Some(ControlId::DialogSecondary);
            }
            return None;
        }

        match self.screen {
            CafScreen::Family => {
                if layout.family_add.contains(x, y) {
                    return Some(ControlId::FamilyAdd);
                }
                if layout.family_delete.contains(x, y) {
                    return Some(ControlId::FamilyDelete);
                }
                if layout.family_edit.contains(x, y) {
                    return Some(ControlId::FamilyEdit);
                }
                if layout.family_done.contains(x, y) {
                    return Some(ControlId::FamilyDone);
                }
                if layout.family_cancel.contains(x, y) {
                    return Some(ControlId::FamilyCancel);
                }
                for (i, slot) in layout.family_slots.iter().enumerate() {
                    if i < self.family.members.len() && slot.contains(x, y) {
                        return Some(ControlId::MemberSlot(i));
                    }
                }
                None
            }
            CafScreen::EditSim => {
                if layout.sim_child.contains(x, y) {
                    return Some(ControlId::SimChild);
                }
                if layout.sim_adult.contains(x, y) {
                    return Some(ControlId::SimAdult);
                }
                if layout.sim_light.contains(x, y) {
                    return Some(ControlId::SimLight);
                }
                if layout.sim_medium.contains(x, y) {
                    return Some(ControlId::SimMedium);
                }
                if layout.sim_dark.contains(x, y) {
                    return Some(ControlId::SimDark);
                }
                if layout.sim_male.contains(x, y) {
                    return Some(ControlId::SimMale);
                }
                if layout.sim_female.contains(x, y) {
                    return Some(ControlId::SimFemale);
                }
                let (heads_visible, bodies_visible, zodiac_visible) = self
                    .editing_sim
                    .as_ref()
                    .map_or((false, false, false), |(_, sim)| {
                        (
                            sim.appearance.head_count > 1,
                            sim.appearance.body_count > 1,
                            sim.personality.zodiac().is_some(),
                        )
                    });
                if heads_visible && layout.head_prev.contains(x, y) {
                    return Some(ControlId::HeadPrev);
                }
                if heads_visible && layout.head_next.contains(x, y) {
                    return Some(ControlId::HeadNext);
                }
                if bodies_visible && layout.body_prev.contains(x, y) {
                    return Some(ControlId::BodyPrev);
                }
                if bodies_visible && layout.body_next.contains(x, y) {
                    return Some(ControlId::BodyNext);
                }
                if layout.rotate_left.contains(x, y) {
                    return Some(ControlId::RotateLeft);
                }
                if layout.rotate_right.contains(x, y) {
                    return Some(ControlId::RotateRight);
                }
                for trait_ in Trait::ALL {
                    if layout.trait_sliders[trait_.index()].contains(x, y) {
                        return Some(ControlId::TraitSlider(trait_));
                    }
                }
                if zodiac_visible && layout.zodiac_rect.contains(x, y) {
                    return Some(ControlId::ZodiacBadge);
                }
                if layout.sim_done.contains(x, y) {
                    return Some(ControlId::SimDone);
                }
                if layout.sim_cancel.contains(x, y) {
                    return Some(ControlId::SimCancel);
                }
                None
            }
        }
    }
}
