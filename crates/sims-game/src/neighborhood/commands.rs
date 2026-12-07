//! Neighborhood and family bin commands, lots and the shell's dialogs.

use super::*;

impl NeighborhoodShell {
    pub(super) fn handle_neighborhood_command(&mut self, cmd: NeighborhoodCommand) -> ShellOutcome {
        match cmd {
            NeighborhoodCommand::PreviousNeighborhood => {
                let prev = self.nbhd_state.previous_neighborhood();
                if let Err(e) = self.switch_neighborhood(prev) {
                    self.note = Some(format!("Could not switch neighborhood: {e}"));
                }
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::NextNeighborhood => {
                let next = self.nbhd_state.next_neighborhood();
                if let Err(e) = self.switch_neighborhood(next) {
                    self.note = Some(format!("Could not switch neighborhood: {e}"));
                }
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenFamilyBin => {
                self.open_family_bin();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::CancelMoveIn => {
                self.nbhd_state.mode = NeighborhoodMode::Normal;
                self.move_in_family_id = None;
                self.refresh_hovered_lot();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::ToggleBulldoze => {
                let was_on = matches!(self.nbhd_state.mode, NeighborhoodMode::Bulldoze);
                self.play_ui_all(ui_sounds::bulldoze_toggle(false, was_on));
                self.nbhd_state.mode = if was_on {
                    NeighborhoodMode::Normal
                } else {
                    self.move_in_family_id = None;
                    NeighborhoodMode::Bulldoze
                };
                self.refresh_hovered_lot();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenDowntown => {
                self.toggle_sub_neighborhood(NeighborhoodKind::Downtown);
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenVacationIsland => {
                self.toggle_sub_neighborhood(NeighborhoodKind::Vacation);
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenStudioTown => {
                self.toggle_sub_neighborhood(NeighborhoodKind::StudioTown);
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenMagicTown => {
                self.toggle_sub_neighborhood(NeighborhoodKind::MagicTown);
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::Quit => {
                self.open_quit_dialog();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::ToggleRezone => {
                let was_on = matches!(self.nbhd_state.mode, NeighborhoodMode::Rezone);
                self.play_ui_all(ui_sounds::rezone_toggle(was_on));
                self.nbhd_state.mode = if was_on {
                    NeighborhoodMode::Normal
                } else {
                    self.move_in_family_id = None;
                    NeighborhoodMode::Rezone
                };
                self.refresh_hovered_lot();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::ImportFamily => {
                self.open_import_family_picker();
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenWeb => {
                let title = self
                    .chrome_strings
                    .bar
                    .get(sims_ui::neighborhood::BarButton::Web.tooltip_index())
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| "Web".into());
                self.open_dialog(
                    ShellDialogKind::Notice,
                    Message::notice(
                        title,
                        "This offline engine does not launch external web browsers.",
                        self.dialogs.ok(),
                    )
                    .with_frame(FrameStyle::Generic),
                );
                ShellOutcome::redraw()
            }
            NeighborhoodCommand::OpenCredits => {
                self.open_credits_with_music();
                ShellOutcome::redraw()
            }
        }
    }

    pub(super) fn toggle_sub_neighborhood(&mut self, target: NeighborhoodKind) {
        let next = if self.kind == target {
            default_map_kind(&self.install, self.slot)
        } else {
            target
        };
        if let Err(e) = self.switch_kind(next) {
            self.note = Some(format!("Could not open map view: {e}"));
        }
    }

    pub(super) fn handle_family_bin_command(&mut self, cmd: FamilyBinCommand) -> ShellOutcome {
        match cmd {
            FamilyBinCommand::SelectFamily(_) => ShellOutcome::redraw(),
            FamilyBinCommand::Cancel => {
                self.close_family_bin();
                ShellOutcome::redraw()
            }
            FamilyBinCommand::MoveInFamily(id) => {
                if let Ok(fam_id) = u16::try_from(id)
                    && let Err(e) = self.start_move_in(fam_id)
                {
                    self.note = Some(e);
                }
                ShellOutcome::redraw()
            }
            FamilyBinCommand::DeleteFamily(id) => {
                if let Ok(fam_id) = u16::try_from(id) {
                    let name = self
                        .family_names
                        .get(&fam_id)
                        .cloned()
                        .unwrap_or_else(|| format!("Family {fam_id}"));
                    let title = DialogStrings::get(&self.dialogs.family_bin.entries, 6, "Delete");
                    let tmpl = DialogStrings::get(&self.dialogs.family_bin.entries, 7, "%s");
                    let body = format_template(tmpl, &[&name]);
                    self.open_dialog(
                        ShellDialogKind::ConfirmDeleteFamily { family_id: fam_id },
                        Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                            .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            FamilyBinCommand::ExportFamily(id) => {
                match u16::try_from(id) {
                    Ok(fam_id) => self.export_family_with_notice(fam_id),
                    Err(_) => self.note = Some(format!("Could not export family {id}.")),
                }
                ShellOutcome::redraw()
            }
            FamilyBinCommand::CreateNewFamily => {
                if let Err(err) = self.open_create_family() {
                    self.note = Some(format!("Could not open Create-a-Family: {err}"));
                }
                ShellOutcome::redraw()
            }
        }
    }

    pub(super) fn activate_lot(&mut self, lot_id: u16) -> ShellOutcome {
        match self.nbhd_state.mode.clone() {
            NeighborhoodMode::Rezone => self.prompt_rezone_lot(lot_id),
            NeighborhoodMode::Normal | NeighborhoodMode::Visit => {
                let house = u32::from(lot_id);
                if let Ok(Some(trip)) =
                    vm_travel::inspect_active_trip(&self.store, &self.neighborhood_id, house)
                {
                    let title = format!("Active Travel Trip (Lot {house})");
                    let body = format!(
                        "This household has an interrupted trip at destination lot {}. Resume the trip or abort and restore the frozen home lot?",
                        trip.destination_house
                    );
                    self.open_dialog(
                        ShellDialogKind::ConfirmResumeOrAbortTrip {
                            home_house: house,
                            destination_house: trip.destination_house,
                        },
                        Message::confirm(
                            title,
                            body,
                            vec!["Resume Trip".into(), "Abort Trip".into(), "Cancel".into()],
                        )
                        .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let is_unoccupied_destination = destination_for_kind(self.kind).is_some()
                    && TravelDestination::classify(house, &self.stored.zoning).is_some()
                    && self.stored.family_in(house).is_none();
                let res = if is_unoccupied_destination {
                    self.open_destination_for_edit(house)
                } else {
                    self.enter_lot(house)
                };
                if let Err(e) = res {
                    // Non-destructive corrupt-save fallback: if intact autosaves
                    // exist for this lot, open the Save Manager with the error banner.
                    if self
                        .store
                        .autosaves()
                        .list_saves_metadata(&self.neighborhood_id, house)
                        .is_ok_and(|slots| !slots.is_empty())
                    {
                        self.save_manager_target_lot = Some(house);
                        self.open_save_manager(Some(format!("Could not open lot {lot_id}: {e}")));
                    } else {
                        self.note = Some(format!("Could not enter lot {lot_id}: {e}"));
                    }
                }
                ShellOutcome::redraw()
            }
            NeighborhoodMode::MoveIn {
                family_funds,
                family_magic_coins,
                ..
            } => {
                let Some(family_id) = self.move_in_family_id else {
                    self.nbhd_state.mode = NeighborhoodMode::Normal;
                    return ShellOutcome::redraw();
                };
                // `cWinMagicTown::MoveInClick` (`0x5560d7..0x5560e5 -> 0x5562d9`):
                // non-residential lots outside `90..=92` on `NeighborhoodKind::MagicTown`
                // show the dedicated `STR# 132[22..23]` notice before other checks.
                if self.kind == NeighborhoodKind::MagicTown && !(90..=92).contains(&lot_id) {
                    let title = DialogStrings::get(&self.dialogs.move_in, 22, "Community");
                    let body = DialogStrings::get(&self.dialogs.move_in, 23, "Not residential.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let meta = self.lot_meta.get(&lot_id);
                // `0x558614..0x558627`, `0x556128..0x556143`: tutorial lots
                // refuse Move-In with `STR# 132[16..17]` before zoning/occupancy/funds.
                if meta.is_some_and(|m| m.tutorial) {
                    let title = DialogStrings::get(&self.dialogs.move_in, 16, "Tutorial");
                    let body = DialogStrings::get(&self.dialogs.move_in, 17, "Tutorial lot.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let is_res = self.stored.is_residential(u32::from(lot_id));
                if !is_res {
                    let title = DialogStrings::get(&self.dialogs.move_in, 12, "Community");
                    let body = DialogStrings::get(&self.dialogs.move_in, 13, "Not residential.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                if self.stored.family_in(u32::from(lot_id)).is_some() {
                    let title = DialogStrings::get(&self.dialogs.move_in, 14, "Occupied");
                    let body = DialogStrings::get(&self.dialogs.move_in, 15, "Lot is occupied.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let cost = meta.map_or(0, |m| m.house_cost);
                let magic_cost = self.magic_cost_for_lot(lot_id);
                let has_house = meta.is_some_and(|m| m.has_house);
                // `0x5586ab -> 0x558686`, `0x55618b..0x5561bc -> 0x55623a`:
                // insufficient funds or secondary currency opens `STR# 132[2..3]`.
                if family_funds < cost || (magic_cost > 0 && family_magic_coins < magic_cost) {
                    let title = DialogStrings::get(&self.dialogs.move_in, 2, "Refused");
                    let body = DialogStrings::get(&self.dialogs.move_in, 3, "Cannot afford.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let (title_idx, body_idx) = if has_house { (0, 1) } else { (6, 7) };
                let title = DialogStrings::get(&self.dialogs.move_in, title_idx, "Move In");
                let body = DialogStrings::get(&self.dialogs.move_in, body_idx, "Move in?");
                self.open_dialog(
                    ShellDialogKind::ConfirmMoveIn { family_id, lot_id },
                    Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                        .with_frame(FrameStyle::Generic),
                );
                ShellOutcome::redraw()
            }
            NeighborhoodMode::Bulldoze => {
                let house = u32::from(lot_id);
                let house_i32 = i32::from(lot_id);
                let _ = self.refresh_from_store();
                let snapshot = match self.store.load_lot_snapshot(&self.neighborhood_id, house) {
                    Ok(Some(snapshot)) => snapshot,
                    Ok(None) => {
                        self.note =
                            Some(format!("neighborhood {:?} not found", self.neighborhood_id));
                        let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                        let body =
                            DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                        self.open_dialog(
                            ShellDialogKind::Notice,
                            Message::notice(title, body, self.dialogs.ok())
                                .with_frame(FrameStyle::Generic),
                        );
                        return ShellOutcome::redraw();
                    }
                    Err(e) => {
                        self.note = Some(format!("Bulldoze failed: {e}"));
                        let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                        let body =
                            DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                        self.open_dialog(
                            ShellDialogKind::Notice,
                            Message::notice(title, body, self.dialogs.ok())
                                .with_frame(FrameStyle::Generic),
                        );
                        return ShellOutcome::redraw();
                    }
                };
                let fence = lot_fence(&snapshot.neighborhood, house);
                let is_tutorial = lot_tutorial_flag(
                    snapshot.saved_lot.as_deref(),
                    snapshot.base_house.as_deref(),
                );
                // `0x55c787..0x55c790`, `STR# 131[12..13]`: refuse bulldozing
                // or evicting an active tutorial lot.
                if is_tutorial {
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 12, "Refused");
                    let body =
                        DialogStrings::get(&self.dialogs.bulldoze, 13, "Cannot bulldoze tutorial.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                // `0x5589bc`, `0x552be6`: the built check follows `SIMI` global 22
                // (`+0x18` on the lot record), not positive value heuristics.
                let built = lot_built_flag(
                    snapshot.saved_lot.as_deref(),
                    snapshot.base_house.as_deref(),
                );
                // `0x558817..0x55885b`, `0x552a20..0x552abe`: refuse eviction/bulldoze
                // while a household living on `lot_id` is away on a trip (`STR# 131[17]`/`[16]`).
                let resident_away = snapshot
                    .neighborhood
                    .families
                    .values()
                    .any(|f| f.house == house_i32 && f.secondary_house() != 0)
                    || snapshot
                        .saved_lot
                        .as_deref()
                        .is_some_and(|bytes| bytes.len() >= 4 && &bytes[0..4] == b"TRVL");
                if resident_away {
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 17, "Away");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, 16, "Family is away.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                // Destination visitor check:
                // - `NeighborhoodKind::Vacation` (`0x56a317..0x56a329`): Yes/No confirmation
                //   using `STR# 131[19]` (title) and `[18]` (body), chaining into optional
                //   `STR# 131[14..15]` demolition and returning the family home (`0x56a3a6`).
                // - Other destination maps (`0x5602e1..0x560379`): 1-button refusal
                //   `STR# 131[19]` / `[20]`.
                if let Some(visiting_fam) = snapshot
                    .neighborhood
                    .families
                    .values()
                    .find(|f| f.secondary_house() == house_i32 && f.house != house_i32)
                {
                    if self.kind == NeighborhoodKind::Vacation && visiting_fam.house > 0 {
                        let title = DialogStrings::get(&self.dialogs.bulldoze, 19, "Visiting");
                        let body =
                            DialogStrings::get(&self.dialogs.bulldoze, 18, "Return family home?");
                        self.open_dialog(
                            ShellDialogKind::ConfirmVacationEvict {
                                lot_id,
                                home_house: visiting_fam.house as u32,
                                built,
                                fence,
                            },
                            Message::confirm(
                                title,
                                body,
                                vec![self.dialogs.yes(), self.dialogs.no()],
                            )
                            .with_frame(FrameStyle::Generic),
                        );
                    } else {
                        let title = DialogStrings::get(&self.dialogs.bulldoze, 19, "Visiting");
                        let body =
                            DialogStrings::get(&self.dialogs.bulldoze, 20, "Family is visiting.");
                        self.open_dialog(
                            ShellDialogKind::Notice,
                            Message::notice(title, body, self.dialogs.ok())
                                .with_frame(FrameStyle::Generic),
                        );
                    }
                    return ShellOutcome::redraw();
                }
                if let Some((fam_id, fam)) = snapshot.neighborhood.family_in(house) {
                    let name = self
                        .family_names
                        .get(&fam_id)
                        .cloned()
                        .unwrap_or_else(|| format!("Family {fam_id}"));
                    let worth = format_simoleons(family_net_worth(fam));
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 2, "Evict");
                    let tmpl = DialogStrings::get(&self.dialogs.bulldoze, 3, "%s (%s)");
                    let body = format_template(tmpl, &[&name, &worth]);
                    self.open_dialog(
                        ShellDialogKind::ConfirmEvict {
                            lot_id,
                            built,
                            fence,
                        },
                        Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let is_destination_map = destination_for_kind(self.kind).is_some();
                if !built {
                    let (now, on_close) = ui_sounds::unbuilt_bulldoze(self.kind);
                    self.play_ui_all(now);
                    // `0x56a1ab..0x56a1e2`: vacant unbuilt Vacation destination lots
                    // exit without opening a modal dialog.
                    if self.kind == NeighborhoodKind::Vacation {
                        return ShellOutcome::redraw();
                    }
                    // Main map (`0x55888b..0x558897`, regardless of zoning) and
                    // `NeighborhoodKind::MagicTown` residential lots `90..=92` (`0x552a7a`)
                    // use `STR# 132[4..5]`; other destination lots (`0x54b688`, `0x565a12`)
                    // use `STR# 131[4..5]`.
                    let use_str_132 = !is_destination_map
                        || (self.kind == NeighborhoodKind::MagicTown
                            && (90..=92).contains(&lot_id));
                    let (title, body) = if use_str_132 {
                        (
                            DialogStrings::get(&self.dialogs.move_in, 4, "Bulldoze"),
                            DialogStrings::get(&self.dialogs.move_in, 5, "Empty lot."),
                        )
                    } else {
                        (
                            DialogStrings::get(&self.dialogs.bulldoze, 4, "Bulldoze"),
                            DialogStrings::get(&self.dialogs.bulldoze, 5, "Empty lot."),
                        )
                    };
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                    if let Some(name) = on_close {
                        self.play_when_dialog_closes(name);
                    }
                    return ShellOutcome::redraw();
                }
                // Main map (`0x5588be`, regardless of zoning) uses `STR# 131[0..1]`;
                // destination maps (`0x54b6bc`, `0x554943..0x55496a`, `0x565a46`)
                // use `STR# 131[14..15]`.
                let (title_idx, body_idx) = if is_destination_map { (14, 15) } else { (0, 1) };
                let title = DialogStrings::get(&self.dialogs.bulldoze, title_idx, "Bulldoze");
                let body = DialogStrings::get(&self.dialogs.bulldoze, body_idx, "Bulldoze?");
                self.open_dialog(
                    ShellDialogKind::ConfirmBulldoze { lot_id, fence },
                    Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                        .with_frame(FrameStyle::Generic),
                );
                ShellOutcome::redraw()
            }
        }
    }

    pub(super) fn open_quit_dialog(&mut self) {
        let (title, body) = (
            self.dialogs.options.confirm_quit.0.clone(),
            self.dialogs.options.confirm_quit.1.clone(),
        );
        self.open_dialog(
            ShellDialogKind::ConfirmQuit,
            Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                .with_frame(FrameStyle::Generic),
        );
    }

    pub(super) fn clear_hover_state(&mut self) {
        self.hovered_lot_id = None;
        self.hovered_lot_since_us = None;
        self.hover_card_shown_for = None;
        self.nbhd_state.hovered_lot = None;
        self.hover_fade.reset();
        self.hover_fade_was_animating = false;
    }

    /// Forgets the map's hover and the bar's and the lots' hover and press,
    /// for a modal that takes the pointer from them.
    pub(super) fn release_bar_pointer(&mut self) {
        self.clear_hover_state();
        self.chrome.clear_pointer();
        let _ = self.travel_chrome.clear_pointer();
        self.pressed_lot_id = None;
    }

    pub(super) fn open_dialog(&mut self, kind: ShellDialogKind, message: Message) {
        self.release_bar_pointer();
        let state = DialogState::for_message(&message);
        let layout = dialog::layout(self.size, &message, &self.dialog_art);
        self.dialog = Some(ShellDialog {
            kind,
            message,
            state,
            layout,
            close_sound: None,
        });
        // `0x439f5a`, `0x4f6a09`, `0x4f6b2a`: `GetInterfaceEffects()` off
        // skips the 250 ms modal fade-in and displays immediately opaque.
        if self.clock_us > 0 && self.options_state.graphics.interface_effects {
            let now_ms = (self.clock_us / 1_000) as u32;
            self.dialog_fade = DialogFadeState::hidden();
            self.dialog_fade
                .fade_to(1.0, now_ms, DIALOG_FADE_DURATION_MS);
            self.dialog_fade_was_animating = true;
        } else {
            self.dialog_fade = DialogFadeState::opaque();
            self.dialog_fade_was_animating = false;
        }
    }

    pub(super) fn relayout_dialog(&mut self) {
        if let Some(dlg) = &mut self.dialog {
            dlg.layout = dialog::layout(self.size, &dlg.message, &self.dialog_art);
        }
    }

    pub(super) fn answer_dialog(&mut self, button: u8) -> ShellOutcome {
        let Some(dlg) = self.dialog.take() else {
            return ShellOutcome::default();
        };
        self.dialog_fade = DialogFadeState::hidden();
        self.dialog_fade_was_animating = false;
        if let Some(name) = dlg.close_sound {
            self.play_ui(name);
        }
        if let ShellDialogKind::ConfirmResumeOrAbortTrip {
            home_house,
            destination_house,
        } = dlg.kind
        {
            match button {
                0 => {
                    if let Err(e) = self.resume_active_trip(home_house) {
                        self.note = Some(format!(
                            "Could not resume trip to lot {destination_house}: {e}"
                        ));
                    }
                }
                1 => match self.abort_active_trip(home_house) {
                    Ok(restored) => {
                        self.note = Some(format!(
                            "Aborted interrupted trip and restored home lot {restored}."
                        ));
                    }
                    Err(e) => {
                        self.note = Some(format!("Could not abort interrupted trip: {e}"));
                    }
                },
                _ => {}
            }
            return ShellOutcome::redraw();
        }
        // `0x5589c4..0x558a65`, `0x552bee..0x552c96`: after confirming Evict on
        // a built lot, answering Yes to the chained `STR# 131` prompt evicts AND
        // bulldozes under `fence`; answering No (or Escape) still evicts the
        // household while keeping the house standing.
        if let ShellDialogKind::ConfirmEvictBulldoze { lot_id, fence } = dlg.kind {
            let expected = Some((fence.instance_id, fence.revision));
            let res = if button == 0 {
                self.execute_bulldoze_fenced(u32::from(lot_id), expected)
                    .map(|_| ())
            } else {
                self.execute_evict_fenced(u32::from(lot_id), expected)
                    .map(|_| ())
            };
            // The sound only once the eviction is in: a stale fence plays
            // the failure notice instead.
            if res.is_ok()
                && let Some(name) = ui_sounds::evict(self.kind, button == 0)
            {
                self.play_ui(name);
            }
            if let Err(e) = res {
                self.note = Some(format!(
                    "{} failed: {e}",
                    if button == 0 { "Bulldoze" } else { "Evict" }
                ));
                let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                let body = DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                self.open_dialog(
                    ShellDialogKind::Notice,
                    Message::notice(title, body, self.dialogs.ok()).with_frame(FrameStyle::Generic),
                );
            }
            return ShellOutcome::redraw();
        }
        // `0x56a335..0x56a3a6`: after confirming Vacation visitor eviction on a
        // built lot, Yes returns the family home and demolishes the lot; No or
        // Escape returns the family home while keeping the lot standing.
        if let ShellDialogKind::ConfirmVacationEvictBulldoze {
            lot_id,
            home_house,
            fence,
        } = dlg.kind
        {
            let res = self.execute_vacation_return_and_optional_bulldoze(
                lot_id,
                home_house,
                fence,
                button == 0,
            );
            // `0x56a364`, `0x56a375`, once the return is in.
            if res.is_ok()
                && let Some(name) = ui_sounds::evict(NeighborhoodKind::Vacation, button == 0)
            {
                self.play_ui(name);
            }
            if let Err(e) = res {
                self.note = Some(format!("Vacation eviction failed: {e}"));
                let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                let body = DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                self.open_dialog(
                    ShellDialogKind::Notice,
                    Message::notice(title, body, self.dialogs.ok()).with_frame(FrameStyle::Generic),
                );
            }
            return ShellOutcome::redraw();
        }
        if button != 0 {
            return ShellOutcome::redraw();
        }
        match dlg.kind {
            ShellDialogKind::ConfirmQuit => ShellOutcome {
                redraw: true,
                quit: true,
                photo: false,
            },
            ShellDialogKind::ConfirmMoveIn { family_id, lot_id } => {
                if let Err(e) = self.execute_move_in(family_id, u32::from(lot_id)) {
                    self.note = Some(format!("Move-In failed: {e}"));
                    let title = DialogStrings::get(&self.dialogs.move_in, 18, "Error");
                    let body = DialogStrings::get(&self.dialogs.move_in, 19, "Could not move in.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            ShellDialogKind::ConfirmEvict {
                lot_id,
                built,
                fence,
            } => {
                // `0x5589bc..0x5589e1`, `0x552bee..0x552c05`, `0x554943..0x55496a`:
                // if the lot's built flag (`SIMI` global 22) is set, chain into
                // `STR# 131[0..1]` on the main map or `STR# 131[14..15]` on
                // destination maps before running `0x4e2991(lot, bulldoze)`.
                if built {
                    let (title_idx, body_idx) = if destination_for_kind(self.kind).is_some() {
                        (14, 15)
                    } else {
                        (0, 1)
                    };
                    let title = DialogStrings::get(&self.dialogs.bulldoze, title_idx, "Bulldoze");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, body_idx, "Bulldoze?");
                    self.open_dialog(
                        ShellDialogKind::ConfirmEvictBulldoze { lot_id, fence },
                        Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let res = self.execute_evict_fenced(
                    u32::from(lot_id),
                    Some((fence.instance_id, fence.revision)),
                );
                if res.is_ok()
                    && let Some(name) = ui_sounds::evict(self.kind, false)
                {
                    self.play_ui(name);
                }
                if let Err(e) = res {
                    self.note = Some(format!("Evict failed: {e}"));
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            ShellDialogKind::ConfirmEvictBulldoze { .. } => unreachable!(),
            ShellDialogKind::ConfirmVacationEvict {
                lot_id,
                home_house,
                built,
                fence,
            } => {
                if built {
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 14, "Bulldoze");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, 15, "Bulldoze?");
                    self.open_dialog(
                        ShellDialogKind::ConfirmVacationEvictBulldoze {
                            lot_id,
                            home_house,
                            fence,
                        },
                        Message::confirm(title, body, vec![self.dialogs.yes(), self.dialogs.no()])
                            .with_frame(FrameStyle::Generic),
                    );
                    return ShellOutcome::redraw();
                }
                let res = self.execute_vacation_return_and_optional_bulldoze(
                    lot_id, home_house, fence, false,
                );
                if res.is_ok()
                    && let Some(name) = ui_sounds::evict(NeighborhoodKind::Vacation, false)
                {
                    self.play_ui(name);
                }
                if let Err(e) = res {
                    self.note = Some(format!("Vacation eviction failed: {e}"));
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            ShellDialogKind::ConfirmVacationEvictBulldoze { .. } => unreachable!(),
            ShellDialogKind::ConfirmBulldoze { lot_id, fence } => {
                let res = self.execute_bulldoze_fenced(
                    u32::from(lot_id),
                    Some((fence.instance_id, fence.revision)),
                );
                // Yes demolishes on every map (`0x5588df`, `0x54b6da`,
                // `0x552aed`, `0x5603a9`, `0x565a64`, `0x56a20d`), once the
                // bulldozing is in.
                if res.is_ok() {
                    self.play_ui(ui_sounds::BDOZE_DEMOLISH);
                }
                if let Err(e) = res {
                    self.note = Some(format!("Bulldoze failed: {e}"));
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                    let body = DialogStrings::get(&self.dialogs.bulldoze, 11, "Operation failed.");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(title, body, self.dialogs.ok())
                            .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            ShellDialogKind::ConfirmDeleteFamily { family_id } => {
                if let Err(e) = self.execute_delete_family(family_id) {
                    self.note = Some(format!("Delete family failed: {e}"));
                    let title = DialogStrings::get(&self.dialogs.bulldoze, 10, "Error");
                    self.open_dialog(
                        ShellDialogKind::Notice,
                        Message::notice(
                            title,
                            format!("Delete family failed: {e}"),
                            self.dialogs.ok(),
                        )
                        .with_frame(FrameStyle::Generic),
                    );
                }
                ShellOutcome::redraw()
            }
            ShellDialogKind::ChooseZone { lot_id, fence } => {
                // OK answers with the checked row (`0x5278b0..0x5278dc`):
                // row 0 is Residential (1), row 1 Community (2).
                let zone = if dlg.state.choice == 1 { 2 } else { 1 };
                self.rezone_lot_to(lot_id, zone, fence)
            }
            ShellDialogKind::ConfirmRezoneEvict {
                lot_id,
                target_zone,
                built,
                fence,
            } => {
                if built {
                    self.confirm_rezone_bulldoze(lot_id, target_zone, fence)
                } else {
                    // `0x558e04`: an unbuilt lot's household is evicted.
                    self.finish_rezone(
                        lot_id,
                        target_zone,
                        fence,
                        false,
                        Some(ui_sounds::BDOZE_EVICT),
                    )
                }
            }
            ShellDialogKind::ConfirmRezoneBulldoze {
                lot_id,
                target_zone,
                fence,
            } => {
                // `0x558cb7` (a vacant house), `0x558df3` (after the eviction).
                self.finish_rezone(
                    lot_id,
                    target_zone,
                    fence,
                    true,
                    Some(ui_sounds::BDOZE_DEMOLISH),
                )
            }
            ShellDialogKind::ConfirmResumeOrAbortTrip { .. } => unreachable!(),
            ShellDialogKind::Notice => ShellOutcome::redraw(),
        }
    }
}
