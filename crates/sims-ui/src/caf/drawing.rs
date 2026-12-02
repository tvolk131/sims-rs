//! Drawing the family and sim screens.

use super::*;

impl CafController {
    /// Renders the active CAF screen into `frame` using loaded `art` and an
    /// optional 3D turntable `preview_image` (for Create-a-Sim).
    pub fn draw(&self, frame: &mut Frame, art: &Art, preview_image: Option<&Image>) {
        let layout = CafLayout::compute(frame.width(), frame.height());
        frame.fill(
            Rect::new(
                0,
                0,
                i32::try_from(frame.width()).unwrap_or(0),
                i32::try_from(frame.height()).unwrap_or(0),
            ),
            FALLBACK_BG,
        );

        match self.screen {
            CafScreen::Family => self.draw_family(frame, art, &layout),
            CafScreen::EditSim => self.draw_sim(frame, art, &layout, preview_image),
        }

        if let Some(kind) = self.confirm {
            self.draw_confirm(frame, art, &layout, kind);
        } else if let Some(tip) = self.tooltip() {
            self.draw_tooltip(frame, art, &layout, tip);
        }
    }

    fn draw_family(&self, frame: &mut Frame, art: &Art, layout: &CafLayout) {
        let has_bkg = art.image(id::FAMILY_BKG).is_some();
        if let Some(bg) = art.image(id::FAMILY_BKG) {
            draw_scaled_or_direct(frame, bg, layout.canvas, layout.compact);
        } else {
            draw_well(frame, layout.family_roster_well, false);
        }

        let title_font = art.font(14).or_else(|| art.font(12));
        let body_font = art.font(12).or_else(|| art.font(11));
        let small_font = art.font(10).or(body_font);

        if let Some(font) = title_font {
            let w = font.width(&self.texts.family_title);
            font.draw(
                frame,
                &self.texts.family_title,
                [
                    layout.family_title_pos[0] - w / 2,
                    layout.family_title_pos[1],
                ],
                LABEL,
            );
        }

        if let Some(font) = body_font {
            let lw = font.width(&self.texts.enter_last_name);
            font.draw(
                frame,
                &self.texts.enter_last_name,
                [
                    layout.family_name_label_right[0] - lw,
                    layout.family_name_label_right[1],
                ],
                LABEL,
            );
        }

        let name_focused = self.confirm.is_none() && self.focus == FocusField::FamilyLastName;
        draw_text_box(
            frame,
            body_font,
            layout.family_name_field,
            &self.family.last_name,
            name_focused,
            &self.text_state,
            false,
            !has_bkg,
        );

        // Family bio box: 1.91 `DsgnFamBkg.bmp` has no separate bio well below the
        // roster, so only paint the optional bio box when focused, non-empty, or
        // in headless/fallback mode without background art.
        let bio_focused = self.confirm.is_none() && self.focus == FocusField::FamilyBio;
        if !has_bkg || bio_focused || !self.family.bio.is_empty() {
            if let Some(font) = small_font {
                font.draw(
                    frame,
                    &self.texts.bio_label,
                    layout.family_bio_label_pos,
                    LABEL,
                );
            }
            draw_text_box(
                frame,
                small_font,
                layout.family_bio_field,
                &self.family.bio,
                bio_focused,
                &self.text_state,
                true,
                true,
            );
        }

        // Up to 8 member portrait slots inside the roster well.
        for (i, member) in self.family.members.iter().take(MAX_MEMBERS).enumerate() {
            let slot = layout.family_slots[i];
            let selected = self.selected_member == Some(i);
            let portrait_side = (slot.width.min(slot.height - 20)).clamp(20, 48);
            let portrait_rect = Rect::new(
                slot.x + (slot.width - portrait_side) / 2,
                slot.y + 4,
                portrait_side,
                portrait_side,
            );
            frame.fill(portrait_rect, PORTRAIT_BG);
            if let Some(img) = &member.portrait {
                draw_scaled_or_direct(frame, img, portrait_rect, true);
            } else {
                // Simple placeholder silhouette + species marker for headless tests.
                let inner = Rect::new(
                    portrait_rect.x + 8,
                    portrait_rect.y + 8,
                    (portrait_rect.width - 16).max(4),
                    (portrait_rect.height - 16).max(4),
                );
                let tone = match member.kind {
                    MemberKind::Sim => [0x74, 0x98, 0xc8],
                    MemberKind::Dog => [0xc8, 0x98, 0x58],
                    MemberKind::Cat => [0xb8, 0x84, 0xc8],
                };
                frame.fill(inner, tone);
            }
            draw_outline(
                frame,
                portrait_rect,
                if selected {
                    PORTRAIT_SELECTED
                } else {
                    WELL_BORDER
                },
            );
            if let Some(font) = small_font {
                let nw = font.width(&member.first_name);
                font.draw(
                    frame,
                    &member.first_name,
                    [
                        slot.x + (slot.width - nw) / 2,
                        portrait_rect.y + portrait_rect.height + 6,
                    ],
                    if selected { PORTRAIT_SELECTED } else { LABEL },
                );
            }
        }

        // Right semicircular action cluster: Add, Delete, Edit.
        let has_sel = self
            .selected_member
            .is_some_and(|i| i < self.family.members.len());
        let can_edit = self
            .selected_member
            .and_then(|i| self.family.members.get(i))
            .is_some_and(|m| m.kind == MemberKind::Sim);

        self.draw_strip_button(
            frame,
            art,
            id::FAMILY_ADD,
            4,
            layout.family_add,
            ControlId::FamilyAdd,
            self.can_click_add_sim(),
            false,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::FAMILY_DELETE,
            4,
            layout.family_delete,
            ControlId::FamilyDelete,
            has_sel,
            false,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::FAMILY_EDIT,
            4,
            layout.family_edit,
            ControlId::FamilyEdit,
            can_edit,
            false,
            layout.compact,
        );

        // Done & Cancel pill buttons.
        self.draw_labeled_pill_button(
            frame,
            art,
            id::FAMILY_DONE,
            6,
            layout.family_done,
            ControlId::FamilyDone,
            self.family.can_finish(),
            &self.texts.family_done,
            layout.compact,
        );
        self.draw_labeled_pill_button(
            frame,
            art,
            id::FAMILY_CANCEL,
            6,
            layout.family_cancel,
            ControlId::FamilyCancel,
            true,
            &self.texts.family_cancel,
            layout.compact,
        );
    }

    fn draw_sim(
        &self,
        frame: &mut Frame,
        art: &Art,
        layout: &CafLayout,
        preview_image: Option<&Image>,
    ) {
        let Some((_, sim)) = &self.editing_sim else {
            return;
        };

        let has_bkg = art.image(id::CHAR_BKG).is_some();
        if let Some(bg) = art.image(id::CHAR_BKG) {
            draw_scaled_or_direct(frame, bg, layout.canvas, layout.compact);
        } else {
            draw_well(frame, layout.personality_well, false);
            draw_well(frame, layout.preview_rect, false);
        }

        let title_font = art.font(14).or_else(|| art.font(12));
        let body_font = art.font(12).or_else(|| art.font(11));
        let small_font = art.font(10).or(body_font);

        if let Some(font) = title_font {
            let w = font.width(&self.texts.sim_title);
            font.draw(
                frame,
                &self.texts.sim_title,
                [layout.sim_title_pos[0] - w / 2, layout.sim_title_pos[1]],
                LABEL,
            );
        }

        if let Some(font) = body_font {
            let lw = font.width(&self.texts.enter_first_name);
            font.draw(
                frame,
                &self.texts.enter_first_name,
                [
                    layout.sim_name_label_right[0] - lw,
                    layout.sim_name_label_right[1],
                ],
                LABEL,
            );

            let pw = font.width(&self.texts.personality_heading);
            font.draw(
                frame,
                &self.texts.personality_heading,
                [
                    layout.personality_heading_pos[0] - pw / 2,
                    layout.personality_heading_pos[1],
                ],
                LABEL,
            );
        }

        let name_focused = self.confirm.is_none() && self.focus == FocusField::SimFirstName;
        draw_text_box(
            frame,
            body_font,
            layout.sim_name_field,
            &sim.first_name,
            name_focused,
            &self.text_state,
            false,
            !has_bkg,
        );

        // 5 Personality sliders + LEDs.
        let led_art = art.image(id::CHAR_PERS_LED);
        for trait_ in Trait::ALL {
            let idx = trait_.index();
            let slider = layout.trait_sliders[idx];
            if let Some(font) = body_font {
                let label = &self.texts.trait_names[idx];
                let tw = font.width(label);
                font.draw(
                    frame,
                    label,
                    [
                        layout.trait_label_right_x - tw,
                        slider.y + (slider.height - font.line_height) / 2,
                    ],
                    LABEL,
                );
            }
            draw_personality_bar(
                frame,
                led_art,
                slider,
                sim.personality.get(trait_),
                TRAIT_MAX,
            );
        }

        // Live zodiac sign below Nice when at least 1 personality point is spent.
        // Clickable button in 1.91 (`0x547357..0x5474dc`) cycling through the 12 signs.
        if let Some(sign) = sim.personality.zodiac()
            && let Some(font) = body_font
        {
            let text = format!("({})", self.texts.zodiac_name(sign));
            let tw = font.width(&text);
            let color = if self.pressed == Some(ControlId::ZodiacBadge) {
                BUTTON_PRESSED
            } else if self.hovered == Some(ControlId::ZodiacBadge) {
                BUTTON_HOVER
            } else {
                LABEL
            };
            font.draw(
                frame,
                &text,
                [
                    layout.zodiac_rect.x + (layout.zodiac_rect.width - tw) / 2,
                    layout.zodiac_rect.y + (layout.zodiac_rect.height - font.line_height) / 2,
                ],
                color,
            );
        }

        // Remaining 25-point budget bar (`0x546dc6..0x546df4`: `remaining * 6` px,
        // clamped to bar width `149`).
        draw_remaining_points_bar(
            frame,
            art.image(id::CHAR_POINTS_BAR),
            layout.remaining_points_rect,
            sim.personality.remaining(),
        );

        // Age, skin-tone, and gender toggle cluster.
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_CHILD,
            4,
            layout.sim_child,
            ControlId::SimChild,
            true,
            sim.appearance.age == Age::Child,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_ADULT,
            4,
            layout.sim_adult,
            ControlId::SimAdult,
            true,
            sim.appearance.age == Age::Adult,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_LIGHT,
            4,
            layout.sim_light,
            ControlId::SimLight,
            true,
            sim.appearance.skin_tone == SkinTone::Light,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_MEDIUM,
            4,
            layout.sim_medium,
            ControlId::SimMedium,
            true,
            sim.appearance.skin_tone == SkinTone::Medium,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_DARK,
            4,
            layout.sim_dark,
            ControlId::SimDark,
            true,
            sim.appearance.skin_tone == SkinTone::Dark,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_MALE,
            4,
            layout.sim_male,
            ControlId::SimMale,
            true,
            sim.appearance.gender == Gender::Male,
            layout.compact,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_FEMALE,
            4,
            layout.sim_female,
            ControlId::SimFemale,
            true,
            sim.appearance.gender == Gender::Female,
            layout.compact,
        );

        // 3D turntable preview image (`100×220` at `(618, 145)`, `0x5464a9..0x5464d5`).
        if let Some(img) = preview_image {
            draw_scaled_or_direct(frame, img, layout.preview_rect, layout.compact);
        }

        // Head & body prev/next arrows (`0x547654..0x5476dd`: hidden when fewer
        // than 2 skins exist) and turntable rotate controls.
        let heads_visible = sim.appearance.head_count > 1;
        let bodies_visible = sim.appearance.body_count > 1;
        if heads_visible {
            self.draw_strip_button(
                frame,
                art,
                id::CHAR_SKINS_LEFT,
                4,
                layout.head_prev,
                ControlId::HeadPrev,
                true,
                false,
                layout.compact,
            );
            self.draw_strip_button(
                frame,
                art,
                id::CHAR_SKINS_RIGHT,
                4,
                layout.head_next,
                ControlId::HeadNext,
                true,
                false,
                layout.compact,
            );
        }
        if bodies_visible {
            self.draw_strip_button(
                frame,
                art,
                id::CHAR_SKINS_LEFT,
                4,
                layout.body_prev,
                ControlId::BodyPrev,
                true,
                false,
                layout.compact,
            );
            self.draw_strip_button(
                frame,
                art,
                id::CHAR_SKINS_RIGHT,
                4,
                layout.body_next,
                ControlId::BodyNext,
                true,
                false,
                layout.compact,
            );
        }
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_SKINS_LEFT,
            4,
            layout.rotate_left,
            ControlId::RotateLeft,
            true,
            false,
            true,
        );
        self.draw_strip_button(
            frame,
            art,
            id::CHAR_SKINS_RIGHT,
            4,
            layout.rotate_right,
            ControlId::RotateRight,
            true,
            false,
            true,
        );

        // Bio heading + multiline bio input.
        if let Some(font) = small_font {
            let heading = self
                .texts
                .format_bio_heading(&sim.first_name, &self.family.last_name);
            font.draw(frame, &heading, layout.sim_bio_label_pos, LABEL);
        }
        let bio_focused = self.confirm.is_none() && self.focus == FocusField::SimBio;
        draw_text_box(
            frame,
            small_font,
            layout.sim_bio_field,
            &sim.bio,
            bio_focused,
            &self.text_state,
            true,
            !has_bkg,
        );

        // Done & Cancel pill buttons (`0x5476dd..0x54771a`: Done requires a
        // non-empty first name AND non-empty head & body catalogs).
        let can_done = !sim.first_name.trim().is_empty()
            && sim.appearance.head_count > 0
            && sim.appearance.body_count > 0;
        self.draw_labeled_pill_button(
            frame,
            art,
            id::CHAR_DONE,
            6,
            layout.sim_done,
            ControlId::SimDone,
            can_done,
            &self.texts.sim_done,
            layout.compact,
        );
        self.draw_labeled_pill_button(
            frame,
            art,
            id::CHAR_CANCEL,
            6,
            layout.sim_cancel,
            ControlId::SimCancel,
            true,
            &self.texts.sim_cancel,
            layout.compact,
        );
    }
}
