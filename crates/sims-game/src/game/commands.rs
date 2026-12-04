//! Saving and restoring, the panel's commands, hotkeys, walls and floors.

use super::*;

impl Game {
    /// The lot as it stands, to go back to later ([`Game::restore`]).
    /// While a dialog waits, the save is of the lot before the tick that
    /// showed it, so the restored lot shows it again. While an unpaid Buy
    /// Mode preview is held, the preview and its `"Tile Cursor"` are stripped
    /// from the saved snapshot without disturbing the live placement.
    pub fn save(&self) -> Result<Saved, String> {
        match &self.buy_cursor {
            Some(cursor) => self
                .lot
                .save_without_buy_cursor(cursor)
                .map_err(|e| e.to_string()),
            None => self.lot.save().map_err(|e| e.to_string()),
        }
    }

    /// Keeps the lot in `store` under `slot`, saying across the top how
    /// that went. Returns `true` if the save succeeded (`0x4f26cf`, checked by
    /// `0x4f29cc` before exiting).
    pub fn save_to(&mut self, store: &sims_sim::Snapshots, slot: &str) -> bool {
        if self.coop_blocks_local_save() {
            self.note = Some("Cannot save a remote host's co-op lot to a local save slot.".into());
            return false;
        }
        let saved = self.save().and_then(|saved| {
            store
                .save_lot(slot, &saved.encode())
                .map_err(|e| e.to_string())
        });
        let ok = saved.is_ok();
        let followup = self.pending_after_save_note.take();
        self.note = Some(match saved {
            Ok(()) => {
                self.dirty = false;
                match followup {
                    Some(extra) => format!("Saved after tick {}. {extra}", self.lot.ticks()),
                    None => format!("Saved after tick {}.", self.lot.ticks()),
                }
            }
            Err(e) => format!("The lot was not saved: {e}"),
        });
        ok
    }

    /// Goes back to the lot saved in `store` under `slot`, saying across
    /// the top how that went. False if nothing changed.
    pub fn restore_from(&mut self, store: &sims_sim::Snapshots, slot: &str) -> bool {
        if self.coop.is_active_or_starting() {
            self.note = Some("Leave the co-op session before restoring a local save.".into());
            return false;
        }
        let saved = match store.load_lot(slot) {
            Ok(Some(bytes)) => Saved::decode(&bytes).map_err(|e| e.to_string()),
            Ok(None) => Err("nothing is saved for this house".into()),
            Err(e) => Err(e.to_string()),
        };
        let restored = saved.and_then(|saved| self.restore(saved));
        self.note = Some(match &restored {
            Ok(()) => format!("Back to the save after tick {}.", self.lot.ticks()),
            Err(e) => format!("The save was not restored: {e}"),
        });
        restored.is_ok()
    }

    /// The stops the lot clear (0x44279a) sends for the lot this window
    /// leaves: first the stops not yet taken (an object deleted just
    /// before has already sent its own, which the original dispatched at
    /// once), then a stop for each object of the lot, in the order of its
    /// ID (the clear's own order is not settled). See [`Game::restore`].
    pub fn lot_clear_stops(&self) -> VecDeque<SoundEvent> {
        let held = self.pre_pause_audio.iter().filter_map(|audio| match audio {
            PrePauseAudio::Sound(sound) => Some(sound),
            PrePauseAudio::Pause(_) => None,
        });
        held.chain(&self.sounds)
            .filter(|sound| matches!(sound, SoundEvent::Stop { .. }))
            .cloned()
            .chain(
                self.lot
                    .world()
                    .objects
                    .keys()
                    .map(|&id| SoundEvent::Stop { object: id as i16 }),
            )
            .collect()
    }

    /// Whether the last change of [`Game::restore_generation`] was a
    /// [`Game::restore`], whose lot clear stops each object's sounds
    /// ([`Game::lot_clear_stops`]) rather than every sound, so the window
    /// sends no `StopAll` for it.
    pub fn restored_in_place(&self) -> bool {
        self.lot_clear_generation == Some(self.restore_generation)
    }

    /// Goes back to `saved`, a save of this house ([`Lot::restore`]). The
    /// lot then steps as the saved one would have. What the window kept
    /// of the lot before is dropped: why it stopped, the errors caught,
    /// the sounds not yet taken, an open or listed pie menu, the icons
    /// pressed and the dialog read. The panel's speed follows the saved
    /// lot's ([`pace::shown`]), the view turns to the saved lot's
    /// rotation, which the lot's code reads, and its people and rooms are
    /// read again.
    ///
    /// *(code)* The original loads a lot through its lot clear
    /// (0x44279a), which deletes every object, and each deletion stops
    /// the object's sounds (kind 23, 0x4323c9); it sends no stop of every
    /// sound (kind 20, 0x57a45b, only at shutdown and for signal 0xfa).
    /// So the sounds not yet taken are dropped but their stops, and each
    /// object of the lot left sends its stop ([`Game::lot_clear_stops`]).
    /// A track an object let go of fades out and ends (0x574688 →
    /// 0x57dca3) unless another object still has it; one that no object
    /// holds plays on. The window sends no stop of every sound for it
    /// ([`Game::restored_in_place`]).
    pub fn restore(&mut self, saved: Saved) -> Result<(), String> {
        let stops = self.lot_clear_stops();
        self.lot.restore(saved).map_err(|e| e.to_string())?;
        self.world_mutated_via_restore = true;
        self.restore_generation = self.restore_generation.wrapping_add(1);
        self.lot_clear_generation = Some(self.restore_generation);
        self.clear_lot_cache();
        self.stopped = None;
        self.errors = Errors::default();
        self.pre_pause_audio.clear();
        self.pending_audio_pause = false;
        self.sounds = stops;
        self.ui_effects.clear();
        self.highlighted_buttons.clear();
        self.highlighted_portraits.clear();
        self.highlighted_relationships.clear();
        self.tutorial_marker = None;
        self.marker_cell_drawn = None;
        self.reached = None;
        self.listed = None;
        self.highlighted = None;
        self.camera_dragging = false;
        self.buy_selected = None;
        self.buy_cursor = None;
        self.coop_buy_preview = None;
        self.buy_in_house = false;
        self.buy_last_guid = None;
        self.buy_facing = None;
        self.buy_dragging = None;
        self.buy_grab_offset = [0, 0];
        self.buy_commit_on_release = false;
        self.wall_cursor = None;
        self.build_drag = None;
        self.build_preview_shape = None;
        self.live_panel_expanded = true;
        self.submitted_coop_special_panel = None;
        self.coop_last_submitted_mode = None;
        if !self.coop.is_active_or_starting() {
            self.coop_remote_world = false;
        }
        self.close_special_panel_ui();
        if let Some(dialog) = &mut self.help_dialog {
            dialog.close();
        }
        self.budget_dialog = None;
        self.edit_bio_dialog = None;
        self.pending_bio_edit = None;
        self.forget_event_icon();
        self.pending_travel_lot = None;
        self.travel_splash = None;
        self.travel_splash_art = None;
        self.ui_animating_prev = false;
        self.hud.forget();
        self.buy_popup_up = false;
        // `0x4f2510..0x4f254a`: loading a lot with an active emergency
        // (`!world.fires.is_empty()`) or a community visit cannot remain in
        // Buy/Build when Live is enabled; drop back to Live so a Save Manager
        // or co-op restore never leaves Buy/Build active over an active fire.
        let mut mode = ui_mode(self.lot.mode());
        if !self.mode_enabled(mode) && self.mode_enabled(Mode::Live) {
            let _ = self.lot.set_mode(panel_mode_for(Mode::Live));
            mode = Mode::Live;
        }
        self.hud.controls.mode = mode;
        self.blink_dirty = false;
        self.dirty = false;
        self.restore_dirty_on_quit_cancel = false;
        self.pending_after_save_note = None;
        self.edge_scroll_rem = None;
        self.camera_pan = None;
        self.camera_pan_moved = false;
        // A new world's objects are new people: loading destroys the old
        // ones, which ends the follow (`0x5880c9`).
        self.set_followed(None);
        // `0x517c21`, `0x46d8c9`: edit mode and the §999,999 edit budget both
        // read `[lot + 0x50]` (`global[32]`), so keep `edit_mode` synced with
        // the restored snapshot's global 32.
        self.edit_mode = self.lot.world().globals.get(32).copied().unwrap_or(0) == 1;
        // `0x4e66eb..0x4e6704 -> 0x432220`: restoring a lot keeps the player's
        // persisted Free Will preference and applies it to the restored lot.
        let free_will = self.hud.controls.options.play.free_will;
        if self.lot.world().globals.get(30).copied().unwrap_or(1) != i16::from(free_will) {
            let _ = self.lot.set_free_will(free_will);
        }
        // A load sets the camera zoom forced (`0x4a8610`): the restored
        // lot's global 2 becomes the zoom shown, not the one it was saved at.
        self.sync_zoom_global();
        self.hud.reset_character_names(self.lot.character_names());
        let world = self.lot.world();
        self.hud.sync_clock_blink(world, self.clock_us);
        if let Some(speed) = pace::shown(world) {
            self.pace.speed = speed;
        }
        match sims_render::Lot::from_world(world) {
            Ok(shape) => super::drawing::replace_lot_shape(
                &mut self.lot_shape,
                &mut self.drawn_shape,
                shape.with_floor_rotation(self.lot.floor_rotation()),
            ),
            Err(e) => self
                .people
                .note(vec![format!("the lot is not redrawn: {e}")]),
        }
        // The view turns as the turn keys do, keeping the middle of the
        // screen, until it shows the lot as the saved lot was turned.
        let (w, h) = self.house_viewport_size();
        let viewport = [w as i32, h as i32];
        let rotation = self.lot.view_rotation();
        for _ in 0..4 {
            if self.view.camera.rotation == rotation {
                break;
            }
            if self.lot_shape.size > 0 {
                native_zoom_or_rotate(
                    &self.lot_shape,
                    &mut self.view.camera,
                    viewport,
                    Move::Rotate(true),
                );
                self.view.bound();
            } else {
                self.view
                    .apply_in(Move::Rotate(true), viewport, pick::ORIGIN_COLUMN);
            }
        }
        self.pace.restart();
        if !self.open_pack_mode {
            // The restored world's people are models built anew.
            self.people.models_rebuilt();
            self.people.refresh(world);
        }
        self.hud.relayout_panel(
            self.view.size,
            self.lot.world(),
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            None,
        );
        if self.hud.controls.mode == Mode::Build {
            self.layout_build();
        }
        Ok(())
    }

    /// Carries out a panel command. `menu` is the pie menu that was open
    /// when it was pressed.
    pub(super) fn command(&mut self, command: Command, menu: Option<&Menu>) -> Outcome {
        match command {
            Command::SetSpeed(speed) => {
                self.set_speed(speed);
                Outcome::redraw()
            }
            Command::TogglePause => {
                self.toggle_pause();
                Outcome::redraw()
            }
            Command::Camera(camera) => match camera {
                UiCamera::ZoomIn => {
                    self.apply(Move::ZoomIn);
                    Outcome::redraw()
                }
                UiCamera::ZoomOut => {
                    self.apply(Move::ZoomOut);
                    Outcome::redraw()
                }
                // *(code)* The control panel's handler (0x53a2c3): the
                // kRotRight button (x 9) adds 1 to the view's rotation
                // (0x53a369 → 0x4cedac) and the one beside it (x 43) takes
                // 1 off (0x53a383 → 0x4ced90), both through the view's
                // setter (0x4a7dfe, global 0x6f00dc, the port's
                // `Camera::rotation`).
                UiCamera::RotateRight => {
                    self.apply(Move::Rotate(true));
                    Outcome::redraw()
                }
                UiCamera::RotateLeft => {
                    self.apply(Move::Rotate(false));
                    Outcome::redraw()
                }
                // 0x53a2e5..0x53a342: a floor button for another floor
                // than the one shown ends the follow (0x51ea7a).
                UiCamera::FloorUp => {
                    let level = self.view.camera.level;
                    if self.apply(Move::LevelUp) && self.view.camera.level != level {
                        self.set_followed(None);
                    }
                    Outcome::redraw()
                }
                UiCamera::FloorDown => {
                    let level = self.view.camera.level;
                    if self.apply(Move::LevelDown) && self.view.camera.level != level {
                        self.set_followed(None);
                    }
                    Outcome::redraw()
                }
                UiCamera::Walls(w) => {
                    self.apply(Move::Walls(match w {
                        UiWalls::Up => Walls::Up,
                        UiWalls::Cutaway => Walls::Cutaway,
                        UiWalls::Down => Walls::Down,
                    }));
                    Outcome::redraw()
                }
                UiCamera::Photo => {
                    self.toggle_camera_strip();
                    Outcome::redraw()
                }
                UiCamera::Roof => {
                    // Native `Sims.exe` `0x53a34d -> 0x4cef10(8, 1)`: 4-way
                    // mutually exclusive radio button (`ROOF` / `WALLS_UP` /
                    // `CUTAWAY` / `WALLS_DOWN`). Selecting Roof raises walls
                    // and enables roof rendering, unlighting all 3 wall buttons.
                    // The button's own click is its press's
                    // ([`crate::hud::button_sound`]).
                    self.set_roof_view(true);
                    Outcome::redraw()
                }
            },
            Command::ChooseInteraction {
                sim,
                object,
                interaction,
            } => {
                // `interaction` is the entry's index in the open menu.
                match menu.and_then(|m| m.entries.get(usize::from(interaction))) {
                    Some(entry) => self.order(sim, object, entry),
                    None => self.note = Some(format!("No menu entry {interaction} to choose.")),
                }
                Outcome::redraw()
            }
            Command::Select { sim } => {
                self.select(sim);
                // A press on a portrait runs the live panel's selection
                // hook at once (0x51bd8f), before any tick.
                self.save_selected_sign();
                Outcome::redraw()
            }
            Command::CancelAction { sim, action } => {
                self.cancel(sim, action);
                Outcome::redraw()
            }
            Command::AnswerDialog { caller, button } => {
                if caller == 0 && self.hud.has_ui_dialog() {
                    if let Some((kind, choice, entry, secondary)) =
                        self.hud.take_ui_dialog_answer(button)
                    {
                        // A refusal answered is no longer the picker's to
                        // close ([`Game::close_destination_picker`]).
                        self.picker_refusal = None;
                        self.hud.play(crate::hud::CLICK);
                        let apply_save_card = |lot: &mut Lot, dirty: &mut bool| {
                            let name = entry.unwrap_or_else(|| lot.lot_name().to_owned());
                            let desc =
                                secondary.unwrap_or_else(|| lot.lot_description().to_owned());
                            if name != lot.lot_name() || desc != lot.lot_description() {
                                *dirty = true;
                            }
                            lot.set_lot_info(name, desc);
                        };
                        match (kind, choice) {
                            (OptionsDialog::SaveCardSave, 0) => {
                                apply_save_card(&mut self.lot, &mut self.dirty);
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmQuit, 0) => {
                                self.restore_dirty_on_quit_cancel = false;
                                return Outcome {
                                    redraw: true,
                                    quit: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmQuit, 1) => {
                                if std::mem::take(&mut self.restore_dirty_on_quit_cancel) {
                                    self.dirty = true;
                                }
                                self.note = None;
                            }
                            // `0x51681a..0x51686f`: edit-mode Save Card during
                            // Quit saves on Yes (`0x4f26cf`) and then enters
                            // the regular Quit confirmation (`0x4f290d`); on No
                            // it clears `dirty` temporarily for `ConfirmQuit`
                            // and restores `dirty` if the player declines.
                            (OptionsDialog::SaveCardQuit, 0) => {
                                apply_save_card(&mut self.lot, &mut self.dirty);
                                self.restore_dirty_on_quit_cancel = false;
                                self.hud.open_options_dialog(
                                    OptionsDialog::ConfirmQuit,
                                    self.view.size,
                                    self.lot.lot_name(),
                                    self.lot.lot_description(),
                                );
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::SaveCardQuit, 1) => {
                                self.restore_dirty_on_quit_cancel = self.dirty;
                                self.dirty = false;
                                self.hud.open_options_dialog(
                                    OptionsDialog::ConfirmQuit,
                                    self.view.size,
                                    self.lot.lot_name(),
                                    self.lot.lot_description(),
                                );
                            }
                            (OptionsDialog::ConfirmSaveBeforeQuit, 0) => {
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    quit: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmSaveBeforeQuit, 1) => {
                                return Outcome {
                                    redraw: true,
                                    quit: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::SaveCardNeighborhood, 0) => {
                                apply_save_card(&mut self.lot, &mut self.dirty);
                                let note = "Returning to Neighborhood.";
                                self.pending_after_save_note = Some(note);
                                self.note = Some(note.into());
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    neighborhood: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmSaveBeforeNeighborhood, 0) => {
                                let note = "Returning to Neighborhood.";
                                self.pending_after_save_note = Some(note);
                                self.note = Some(note.into());
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    neighborhood: true,
                                    ..Outcome::default()
                                };
                            }
                            (
                                OptionsDialog::SaveCardNeighborhood
                                | OptionsDialog::ConfirmSaveBeforeNeighborhood,
                                1,
                            ) => {
                                self.pending_after_save_note = None;
                                self.note = None;
                                return Outcome {
                                    redraw: true,
                                    neighborhood: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmResetTutorial, 0) => {
                                // `0x4f25ea -> 0x4f1a11..0x4f1ac6`: confirming
                                // Reset Tutorial on a dirty savable lot runs
                                // the native save confirmation before reset.
                                if self.edit_mode && self.dirty {
                                    self.hud.open_options_dialog(
                                        OptionsDialog::SaveCardResetTutorial,
                                        self.view.size,
                                        self.lot.lot_name(),
                                        self.lot.lot_description(),
                                    );
                                } else if self.dirty && self.lot_visibility().can_save {
                                    self.hud.open_options_dialog(
                                        OptionsDialog::ConfirmSaveBeforeResetTutorial,
                                        self.view.size,
                                        self.lot.lot_name(),
                                        self.lot.lot_description(),
                                    );
                                } else {
                                    self.note = Some("Tutorial reset is not ported yet.".into());
                                }
                            }
                            (OptionsDialog::SaveCardResetTutorial, 0) => {
                                apply_save_card(&mut self.lot, &mut self.dirty);
                                let note = "Tutorial reset is not ported yet.";
                                self.pending_after_save_note = Some(note);
                                self.note = Some(note.into());
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    ..Outcome::default()
                                };
                            }
                            (OptionsDialog::ConfirmSaveBeforeResetTutorial, 0) => {
                                let note = "Tutorial reset is not ported yet.";
                                self.pending_after_save_note = Some(note);
                                self.note = Some(note.into());
                                return Outcome {
                                    redraw: true,
                                    save: true,
                                    ..Outcome::default()
                                };
                            }
                            (
                                OptionsDialog::SaveCardResetTutorial
                                | OptionsDialog::ConfirmSaveBeforeResetTutorial,
                                1,
                            ) => {
                                self.pending_after_save_note = None;
                                self.note = Some("Tutorial reset is not ported yet.".into());
                            }
                            (OptionsDialog::SpecialBook, _) => {
                                if !self.answer_special_panel(SpecialPanelResponse::Dismissed) {
                                    // Restore the book modal if co-op submission failed so
                                    // the blocking panel never becomes invisible.
                                    self.active_special_panel = None;
                                    self.sync_special_panel();
                                }
                            }
                            (OptionsDialog::Notice, _) => {
                                self.note = None;
                                if let Some(next) = self.pending_after_notice.take() {
                                    let name = self.lot.lot_name().to_owned();
                                    let desc = self.lot.lot_description().to_owned();
                                    self.hud.open_options_dialog(
                                        next,
                                        self.view.size,
                                        &name,
                                        &desc,
                                    );
                                }
                            }
                            _ => {
                                self.note = None;
                            }
                        }
                    }
                } else {
                    self.answer(caller, button);
                }
                Outcome::redraw()
            }
            Command::OptionsAction(action) => {
                if self.coop.is_peer()
                    && matches!(action, OptionsAction::Save | OptionsAction::Neighborhood)
                {
                    self.note = Some(
                        "Only the host can save or return to Neighborhood; use Co-op -> Leave to disconnect."
                            .into(),
                    );
                    return Outcome::redraw();
                }
                if self.coop_blocks_local_save() && matches!(action, OptionsAction::Save) {
                    self.note = Some(
                        "Cannot save a remote co-op host's lot locally; return to Neighborhood for local saves."
                            .into(),
                    );
                    return Outcome::redraw();
                }
                let can_save = self.lot_visibility().can_save && !self.coop_blocks_local_save();
                match action {
                    // `0x516874`: calls `0x517c03(0)` (shows the save card only
                    // when `[lot + 0x50] == 1` edit mode at `0x517c21`) and
                    // otherwise proceeds directly to `0x4f26cf` (save).
                    OptionsAction::Save if !self.edit_mode => {
                        self.pending_after_save_note = None;
                        Outcome {
                            redraw: true,
                            save: true,
                            ..Outcome::default()
                        }
                    }
                    OptionsAction::Save => {
                        self.hud.open_options_dialog(
                            OptionsDialog::SaveCardSave,
                            self.view.size,
                            self.lot.lot_name(),
                            self.lot.lot_description(),
                        );
                        Outcome::redraw()
                    }
                    // `0x516809..0x51686f` -> `0x4f290d`:
                    // - edit mode & dirty -> save card (`0x517c03(1)`)
                    // - ordinary dirty & savable -> 3-button `STR# 153[5..6]` (`0x4f298e`)
                    // - clean or non-savable -> 2-button `STR# 153[1..2]` (`0x4f29f1`/`0x4f2a46`)
                    OptionsAction::Quit => {
                        let dialog = if self.edit_mode && self.dirty && can_save {
                            OptionsDialog::SaveCardQuit
                        } else if self.dirty && can_save {
                            OptionsDialog::ConfirmSaveBeforeQuit
                        } else {
                            OptionsDialog::ConfirmQuit
                        };
                        self.hud.open_options_dialog(
                            dialog,
                            self.view.size,
                            self.lot.lot_name(),
                            self.lot.lot_description(),
                        );
                        Outcome::redraw()
                    }
                    // `0x5170f0..0x51713c`: prompts only when `dirty && can_save`;
                    // edit mode uses the save card (`0x517c03(1)`), ordinary lots
                    // fall back to `0x4f1a11` (`STR# 153[3..4]`).
                    OptionsAction::Neighborhood if !self.dirty || !can_save => Outcome {
                        redraw: true,
                        neighborhood: true,
                        ..Outcome::default()
                    },
                    OptionsAction::Neighborhood => {
                        let dialog = if self.edit_mode {
                            OptionsDialog::SaveCardNeighborhood
                        } else {
                            OptionsDialog::ConfirmSaveBeforeNeighborhood
                        };
                        self.hud.open_options_dialog(
                            dialog,
                            self.view.size,
                            self.lot.lot_name(),
                            self.lot.lot_description(),
                        );
                        Outcome::redraw()
                    }
                    // `0x4f25b4`: 2-button `STR# 153[7..8]` confirmation.
                    OptionsAction::TutorialReset => {
                        self.hud.open_options_dialog(
                            OptionsDialog::ConfirmResetTutorial,
                            self.view.size,
                            self.lot.lot_name(),
                            self.lot.lot_description(),
                        );
                        Outcome::redraw()
                    }
                }
            }
            Command::ToggleOption(toggle) => {
                if toggle == OptionsToggle::InterfaceEffects {
                    self.hud.snap_interface_effects();
                } else if toggle == OptionsToggle::FreeWill {
                    // `0x432220..0x432242` -> `0x46d9c4(0x1e, al)`: write global 30.
                    let enabled = self.hud.controls.options.play.free_will;
                    if self.coop.is_active() {
                        if let Err(e) = self
                            .coop
                            .submit_command(NetCommand::SetFreeWill { enabled })
                        {
                            self.note = Some(format!("Free Will was not changed: {e}"));
                        }
                    } else if let Err(e) = self.lot.set_free_will(enabled) {
                        self.note = Some(format!("Free Will was not changed: {e}"));
                    } else {
                        self.dirty = true;
                    }
                }
                Outcome::redraw()
            }
            Command::OpenHelp => self.open_help(),
            Command::OpenBudget => self.open_budget(),
            // A mode button (`0x53a43a..0x53a566`) first expands a
            // collapsed panel (`0x4cfc75(0, 0)`, `UI_whoosh`), then sets
            // its mode.
            Command::SetMode(mode) => {
                self.set_mode_expanding(mode);
                Outcome::redraw()
            }
            Command::BuyCategory(_) | Command::BuySubcategory(_) | Command::BuyBack => {
                self.cancel_buy();
                self.layout_buy();
                Outcome::redraw()
            }
            // The Buy button pressed in Buy Mode (`0x53a4c2..0x53a4eb`):
            // toggle the sort only for catalog modes 0 to 2, then forget
            // the remembered category pages (`0x4cfe1c`) in every zone. A
            // collapsed panel expands first (`0x53a49e..0x53a4ae`,
            // `0x4cfc75(0, 0)`).
            Command::BuyToggleSort => {
                if self.hud.controls.mode == Mode::Buy && !self.hud.controls.expanded {
                    self.toggle_panel();
                }
                let zone = sims_ui::buy::BuyZone::for_lot(self.lot.lot_id(), self.lot.lot_zoning());
                if sims_ui::buy::BuyState::buy_button_toggles_sort(zone) {
                    self.toggle_buy_sort();
                }
                if self.hud.controls.mode == Mode::Buy {
                    self.hud.buy_state.clear_page_memory();
                }
                self.submit_coop_same_mode_if_needed(NetPlayerMode::Buy);
                Outcome::redraw()
            }
            Command::BuyPage(_) => {
                self.layout_buy();
                Outcome::redraw()
            }
            Command::BuyItem(guid) => {
                self.select_buy_item(guid);
                Outcome::redraw()
            }
            Command::BuildTool(tool) => {
                self.select_build_tool(tool);
                Outcome::redraw()
            }
            Command::BuildPage(delta) => {
                self.page_build(delta);
                Outcome::redraw()
            }
            Command::BuildItem(item) => {
                self.select_build_item(item);
                Outcome::redraw()
            }
            Command::Undo => {
                self.undo_buy();
                Outcome::redraw()
            }
            Command::Redo => {
                self.redo_buy();
                Outcome::redraw()
            }
            Command::TogglePanel => {
                self.hud.close_camera_strip();
                if self.hud.controls.mode == Mode::Live {
                    self.live_panel_expanded = self.hud.controls.expanded;
                }
                self.sync_view_centre();
                if self.hud.controls.mode == Mode::Buy {
                    self.layout_buy();
                } else if self.hud.controls.mode == Mode::Build {
                    self.layout_build();
                }
                if let Some(net_mode) = match self.hud.controls.mode {
                    Mode::Live => Some(NetPlayerMode::Live),
                    Mode::Buy => Some(NetPlayerMode::Buy),
                    Mode::Build => Some(NetPlayerMode::Build),
                    Mode::Options => None,
                } {
                    self.submit_coop_same_mode_if_needed(net_mode);
                }
                Outcome::redraw()
            }
            Command::OpenOptionsTab(_) | Command::OptionsHelp(_) => {
                self.hud.relayout_panel(
                    self.view.size,
                    self.lot.world(),
                    self.lot.residential(),
                    self.lot.lot_zoning(),
                    self.lot_visibility(),
                    &self.assets,
                    None,
                );
                Outcome::redraw()
            }
            Command::Help(sims_ui::balloon::Help::Relation(_)) => {
                // `0x51c0c5` / `0x51c0dd` -> `0x528bdd` -> `0x528c9c`: opening
                // or switching to a Relationships card balloon immediately
                // writes `data[70]` if `0` for the exact card resolved from the
                // hit layout (skipped on toggle-close and co-op).
                let target = self.hud.take_pressed_relation_sign();
                if !self.coop.is_active_or_starting()
                    && let Some((guid, sign)) = target
                {
                    self.lot.save_sign_for_guid(guid, sign);
                }
                Outcome::redraw()
            }
            // `0x528bbf`: the card's record names a type (`0x4e8c35`); the
            // first person on the lot of that type (`0x4e9608`, by lot
            // order) is centred with the slide (`0x434ced(1)`). No such
            // person (one off the lot, or a record gone) does nothing. The
            // follow is kept and no sound plays; the view is this
            // player's own, so co-op sends nothing.
            Command::CentreOnRelation { guid, .. } => {
                let Some(id) =
                    sims_ui::household::first_person_for_guid(self.lot.world(), guid).map(|o| o.id)
                else {
                    return Outcome::default();
                };
                let smooth = self.smooth_pan_active();
                self.centre_on_with_pan(id, smooth);
                Outcome::redraw()
            }
            // A portrait's right press (`0x1b` from `0x5e4bd6`, `0x51b83d`
            // -> `0x51c4c3`): follow its Sim, or stop following them.
            Command::ToggleFollow { sim } => Outcome {
                redraw: self.toggle_follow(sim),
                ..Outcome::default()
            },
            Command::OpenPanel(_)
            | Command::Refused { .. }
            | Command::ShowRelations(_)
            | Command::RelationsPage(_)
            | Command::InterestsPage(_)
            | Command::ShowInventory(_)
            | Command::InventoryPage(_)
            | Command::SelectInventoryItem(_)
            | Command::Help(_)
            | Command::SetVolume { .. } => Outcome::redraw(),
            // The Character Detail radio runs its setter on every press,
            // the level it shows or not (0x5162cd -> 0x4e6085).
            Command::SetDetail {
                radio: sims_ui::command::OptionsRadio::CharacterDetail,
                ..
            } => {
                self.apply_character_detail();
                Outcome::redraw()
            }
            Command::SetDetail { .. } => Outcome::redraw(),
        }
    }

    /// The active control-panel mode (`Mode::Live`, `Mode::Buy`, etc.).
    pub fn mode(&self) -> Mode {
        self.hud.controls.mode
    }

    /// The active simulation speed (`Speed::Normal`, `Speed::Fast`, `Speed::Ultra`).
    pub fn speed(&self) -> Speed {
        self.pace.speed
    }

    /// Whether the bottom control panel strip is currently expanded.
    pub fn panel_expanded(&self) -> bool {
        self.hud.controls.expanded
    }

    /// The live-mode panel the strip shows (`Panel::Needs`, `Panel::Job`,
    /// etc.), if any.
    pub fn live_panel(&self) -> Option<sims_ui::command::Panel> {
        self.hud.controls.panel
    }

    /// Active wall display mode (`Walls::Up`, `Walls::Cutaway`, `Walls::Down`).
    pub fn walls(&self) -> Walls {
        self.view.camera.walls
    }

    /// Active displayed floor level (`1` = ground, `2` = upper).
    pub fn level(&self) -> i32 {
        self.view.camera.level
    }

    pub(super) fn flush_hud_sounds(&mut self) {
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
    }

    /// Dismisses any open Live, Buy, Build, or Options help balloon, flushing
    /// its `UI_whoosh` sound. Returns `true` if a balloon was dismissed.
    pub fn dismiss_help(&mut self) -> bool {
        let dismissed = self.hud.dismiss_help() || self.hud.dismiss_options_help();
        if dismissed {
            self.flush_hud_sounds();
        }
        dismissed
    }

    /// Toggles the bottom control panel strip collapsed/expanded (`F10` or
    /// pressing `F1` while already in Live Mode, `0x4cfc75`). Closes the Camera
    /// strip if open, clears any open help balloons (`Command::TogglePanel`),
    /// and re-centers the active house viewport. Defers while a Buy or Build
    /// pointer drag is in progress so expanding the strip underneath a held
    /// object cannot turn a move release into an unintended sale.
    pub fn toggle_panel(&mut self) -> bool {
        if self.travel_splash.is_some()
            || self.buy_dragging.is_some()
            || self.buy_commit_on_release
            || self.build_drag.is_some()
        {
            return false;
        }
        self.hud.close_camera_strip();
        let had_balloon =
            self.hud.controls.help.is_some() || self.hud.controls.options.help.is_some();
        self.hud.controls.apply(&Command::TogglePanel);
        if self.hud.controls.mode == Mode::Live {
            self.live_panel_expanded = self.hud.controls.expanded;
        }
        self.sync_view_centre();
        if self.hud.controls.mode == Mode::Buy {
            self.layout_buy();
        } else if self.hud.controls.mode == Mode::Build {
            self.layout_build();
        }
        // `TogglePanel` drops any help balloon: it fades out and whooshes.
        self.hud.balloon_whoosh(had_balloon);
        // `0x4cfc75(state, 0)` whooshes only when the panel expands
        // (`0x4cfc93..0x4cfca6`). No key presses a button, so none clicks;
        // the Live button's click is its press's.
        if self.hud.controls.expanded {
            self.hud.play(crate::hud::WHOOSH);
        }
        self.flush_hud_sounds();
        true
    }

    /// `q` on the lot (0x4d1014): the app's Quit prompt (its virtual
    /// `+0x28`, 0x4f290d), as the Options panel's Quit button opens it but
    /// without that button's edit-mode Save Card step (0x517c03): "Do you
    /// want to save before quitting?" when the game is dirty and may be
    /// saved, "Are you sure you want to quit?" otherwise. Nothing while a
    /// dialog is up (0x4f290d's re-entry guard, 0x6f2a60).
    pub fn quit_key(&mut self) -> bool {
        if self.hud.has_dialog() || self.travel_splash.is_some() {
            return false;
        }
        let can_save = self.lot_visibility().can_save && !self.coop_blocks_local_save();
        let dialog = if self.dirty && can_save {
            OptionsDialog::ConfirmSaveBeforeQuit
        } else {
            OptionsDialog::ConfirmQuit
        };
        self.hud.open_options_dialog(
            dialog,
            self.view.size,
            self.lot.lot_name(),
            self.lot.lot_description(),
        );
        true
    }

    /// `s` on the lot (0x4d1194): flips object shadows (`0x6f0188`, the
    /// Options panel's Graphics checkbox, 0x4e5fac) and refreshes the view
    /// as that checkbox does (`[[0x6e48bc]+4]`, virtual `+0x48`). Purely
    /// local; the options file takes it when the lot closes.
    pub fn toggle_shadows(&mut self) -> bool {
        let graphics = &mut self.hud.controls.options.graphics;
        graphics.shadows = !graphics.shadows;
        true
    }

    /// `v` on the lot (0x4d104b): the build version notice
    /// ([`Hud::open_build_version_notice`]). Nothing while a dialog is up.
    pub fn build_version_key(&mut self) -> bool {
        if self.hud.has_dialog() || self.travel_splash.is_some() {
            return false;
        }
        self.hud.open_build_version_notice(self.view.size);
        true
    }

    /// Sets `mode` as a mode button or `F2`/`F3`/`F5` does: a collapsed
    /// panel expands first, whooshing (`0x53a468..0x53a479` and its twins,
    /// `0x4d16f2..0x4d17b4` for the keys, each `0x4cfc75(0, 0)`).
    ///
    /// In co-op a Live, Buy or Build switch waits for the session, so the
    /// panel stays collapsed for now; the whoosh plays when the session
    /// takes the mode and the panel expands ([`Game::coop_expand_whoosh`]).
    pub(super) fn set_mode_expanding(&mut self, mode: Mode) {
        let was_expanded = self.hud.controls.expanded;
        self.set_mode(mode);
        if self.coop.is_active()
            && !was_expanded
            && !self.hud.controls.expanded
            && !self.coop_expand_whoosh.contains(&mode)
        {
            self.coop_expand_whoosh.push(mode);
        }
        self.whoosh_if_expanded(was_expanded);
    }

    /// Plays `UI_whoosh` if the panel, collapsed before (`was_expanded`
    /// false), is expanded now: the expand of `0x4cfc75(0, 0)`.
    fn whoosh_if_expanded(&mut self, was_expanded: bool) {
        if !was_expanded && self.hud.controls.expanded {
            self.hud.play(crate::hud::WHOOSH);
            self.flush_hud_sounds();
        }
    }

    /// Opens the Camera / Photo Mode strip (`F4`, `0x4d1712..0x4d174e`).
    /// Leaving Camera Mode uses `F1`/`F2`/`F3`/`F5` or `Escape`; pressing `F4`
    /// while already in Camera Mode keeps it open (`0x4d174b` `SetMode(4, 0)`).
    pub fn open_camera_strip(&mut self) -> bool {
        if self.hud.camera_strip_open() {
            return false;
        }
        self.toggle_camera_strip()
    }

    /// Toggles the Camera / Photo Mode strip (panel Camera button `0x53a543`).
    /// Disabled when Live/Camera mode is locked (`0x4cea2f` / `0x53b25a`,
    /// e.g. uninhabited edit mode) and defers while a Buy or Build pointer
    /// drag is in progress.
    pub fn toggle_camera_strip(&mut self) -> bool {
        if self.travel_splash.is_some()
            || (!self.hud.camera_strip_open() && !self.mode_enabled(Mode::Live))
            || self.buy_dragging.is_some()
            || self.buy_commit_on_release
            || self.build_drag.is_some()
        {
            return false;
        }
        let was_expanded = self.hud.controls.expanded;
        self.hud.toggle_camera_strip(self.view.size);
        if self.hud.controls.expanded != was_expanded {
            if self.hud.controls.mode == Mode::Live {
                self.live_panel_expanded = self.hud.controls.expanded;
            }
            self.sync_view_centre();
            if self.hud.controls.mode == Mode::Buy {
                self.layout_buy();
            } else if self.hud.controls.mode == Mode::Build {
                self.layout_build();
            }
        }
        // The Camera button and `F4` expand a collapsed panel first
        // (`0x53a54d..0x53a55e`, `0x4d173e..0x4d1746`, `0x4cfc75(0, 0)`).
        // The button's click is its press's.
        self.whoosh_if_expanded(was_expanded);
        true
    }

    /// Authentic `Sims.exe` 1.91 `F1`/`F2`/`F3`/`F5` mode hotkey dispatch
    /// (`0x4d16e2..0x4d1869`):
    /// - `F1` (`Mode::Live`, `0x4d1826`): enters Live Mode, closes Camera strip
    ///   if open, or toggles panel collapse/expand when already in Live Mode.
    /// - `F2` (`Mode::Buy`, `0x4d1787`): expands/enters Buy Mode, or toggles
    ///   `ByFunction` ↔ `ByRoom` sort when already in Buy Mode (`0x4cf3af`).
    /// - `F3` (`Mode::Build`, `0x4d1750`): expands and enters Build Mode.
    /// - `F5` (`Mode::Options`, `0x4d16e2`): expands and enters Options Mode.
    ///
    /// A key whose mode is disabled does nothing and plays no sound
    /// ([`Game::mode_enabled`]).
    pub fn hotkey_mode(&mut self, mode: Mode) {
        if self.travel_splash.is_some() || !self.mode_enabled(mode) {
            return;
        }
        match mode {
            Mode::Live => {
                if self.hud.controls.mode == Mode::Live {
                    // In Camera Mode `F1` enters Live Mode (`0x4d183d`,
                    // `0x4cea5d(2, 0)`), which plays nothing.
                    if self.hud.camera_strip_open() {
                        self.hud.close_camera_strip();
                    } else {
                        self.toggle_panel();
                    }
                    self.submit_coop_same_mode_if_needed(NetPlayerMode::Live);
                } else {
                    self.set_mode(Mode::Live);
                }
            }
            // F2 (`0x4d179a..0x4d17e5`): a collapsed panel expands
            // (`0x4cfc75(0,0)`) and then falls through to the sort toggle
            // (`0x4cf3af`) like an expanded one; outside Buy Mode it enters
            // Buy Mode (`0x4cea5d`). Both end at `0x4d17d5`, which forgets
            // the remembered category pages (`0x4cfe1c`).
            Mode::Buy => {
                if self.hud.controls.mode == Mode::Buy && !self.hud.camera_strip_open() {
                    if !self.hud.controls.expanded {
                        if self.toggle_panel() {
                            self.toggle_buy_sort();
                            self.hud.buy_state.clear_page_memory();
                        }
                    } else {
                        // `0x4cf3af` → `0x4cf3da` plays nothing.
                        self.toggle_buy_sort();
                        self.hud.buy_state.clear_page_memory();
                    }
                    self.submit_coop_same_mode_if_needed(NetPlayerMode::Buy);
                } else {
                    self.set_mode_expanding(Mode::Buy);
                    if self.hud.controls.mode == Mode::Buy {
                        self.hud.buy_state.clear_page_memory();
                    }
                }
            }
            Mode::Build => {
                if self.hud.controls.mode == Mode::Build && !self.hud.camera_strip_open() {
                    if !self.hud.controls.expanded {
                        self.toggle_panel();
                    }
                    self.submit_coop_same_mode_if_needed(NetPlayerMode::Build);
                } else {
                    self.set_mode_expanding(Mode::Build);
                }
            }
            Mode::Options => {
                self.set_mode_expanding(Mode::Options);
            }
        }
    }

    /// Space in Live Mode (the Live tool's key handler 0x48de56, at
    /// 0x48de94): selects the next Sim in the household roster, wrapping
    /// around (0x445501, `Game::step_next_sim`), then ends the follow
    /// unless that Sim is the followed one (0x48dead..0x48debf →
    /// 0x51ea7a) and centres the view on it (0x434ced with 1). With one
    /// Sim in the household it only centres. It plays no click (0x4cfa51
    /// is a click's). A select the lot refuses leaves the view alone and
    /// shows why. Only Live Mode's tool takes keys, so Buy, Build and
    /// Options never switch the selection. The key does it only as the
    /// first key down since a key was let go (`[lot+0x170] == 1`,
    /// 0x48de94; the app counts).
    pub fn select_next_sim(&mut self) -> bool {
        if !self.next_sim_keys_live() {
            return false;
        }
        let redraw = match self.step_next_sim() {
            // In co-op the select is a lockstep command: the view moves
            // once it applies (`Game::resolve_space_centre`), not if the
            // host refuses it.
            Ok(next) if self.coop.is_active() && self.local_selected_sim() != Some(next) => {
                self.space_centre = Some(next);
                true
            }
            Ok(next) => {
                self.end_follow_and_centre(next);
                true
            }
            Err(noted) => noted,
        };
        self.flush_hud_sounds();
        redraw
    }

    /// `n` or `N` in Live Mode (0x48de56, at 0x48de7f): selects the next
    /// Sim (0x445501) as Space does, without centring the view. Like
    /// Space, only as the first key down since a key was let go
    /// (`[lot+0x170] == 1`), so Shift+`n` does nothing.
    pub fn select_next_sim_in_place(&mut self) -> bool {
        if !self.next_sim_keys_live() {
            return false;
        }
        let redraw = self.step_next_sim().map_or_else(|noted| noted, |_| true);
        self.flush_hud_sounds();
        redraw
    }

    /// Whether the Live tool takes Space and `n`: Live Mode, no travel
    /// splash, the camera strip closed.
    fn next_sim_keys_live(&self) -> bool {
        self.travel_splash.is_none()
            && self.hud.controls.mode == Mode::Live
            && !self.hud.camera_strip_open()
    }

    /// The next resident after the selected one, in the panel's order,
    /// wrapping around; the first when nobody is selected. `None` when
    /// the lot has no residents, or when someone outside them is
    /// selected (0x445501 then finds no index, 0x445677, and returns 0
    /// without selecting anyone).
    fn next_resident(&self) -> Option<u16> {
        let residents = self.hud.resident_object_ids(self.lot.world());
        if residents.is_empty() {
            return None;
        }
        let world = self.lot.world();
        let current = self.local_selected_sim();
        let current_guid = current
            .and_then(|id| world.objects.get(&id))
            .map(|o| o.guid);
        let current_idx = residents.iter().position(|&id| {
            current == Some(id)
                || current_guid.is_some() && world.objects.get(&id).map(|o| o.guid) == current_guid
        });
        match (current, current_idx) {
            (_, Some(idx)) => Some(residents[(idx + 1) % residents.len()]),
            (None, None) => Some(residents[0]),
            (Some(_), None) => None,
        }
    }

    /// 0x445501: selects the next resident (0x445449, which returns at
    /// once when that person is already selected, 0x445460..0x445465)
    /// and returns it. Unlike a click (0x4cf9c4) it plays no click. In
    /// co-op the selection is sent. The person's sign is written at once.
    /// `Err(true)` when the select was refused (the note says why),
    /// `Err(false)` when there is no next resident ([`Game::next_resident`]).
    pub(in crate::game) fn step_next_sim(&mut self) -> Result<u16, bool> {
        let next = self.next_resident().ok_or(false)?;
        if self.local_selected_sim() == Some(next) {
            return Ok(next);
        }
        self.forget_pie_repress();
        self.close_menu();
        let selected = if self.coop.is_active() {
            self.coop
                .submit_command(NetCommand::SelectPerson { sim_id: Some(next) })
                .map(|()| self.highlighted = None)
                .map_err(|e| e.to_string())
        } else {
            self.lot
                .select(next)
                .map(|sounds| {
                    self.dirty = true;
                    self.world_sound_rev = self.world_sound_rev.wrapping_add(1);
                    self.keep_sounds(sounds);
                })
                .map_err(|e| e.to_string())
        };
        self.listed = None;
        self.reached = None;
        if let Err(e) = selected {
            self.note = Some(format!("Person {next} was not selected: {e}"));
            return Err(true);
        }
        self.save_selected_sign();
        Ok(next)
    }

    /// The open pie's Space (`0x51ba53`..`0x51ba5d` → `0x445501`, with
    /// no check of its own): the next resident after the selected one,
    /// in the panel's order, selected (in co-op, the selection sent)
    /// through [`Game::step_next_sim`], as the Live tool's Space does.
    /// The Sim chosen, or `None` when there is no next resident. A next
    /// Sim that is already the selected one is left alone, as
    /// `0x445501`'s select (`0x445449`) returns at once when the selected
    /// person is its target (`0x445460`..`0x445465`). A select the lot
    /// (or the co-op session) refuses is `None` too, so no reopened pie
    /// waits on a selection that will never come; the note says why.
    ///
    /// No click: neither `0x445501` nor the answer that follows
    /// (`0x51ba62`..`0x51bae0` → `0x5eb762`; the picker's −2,
    /// `0x48dc0d` → `0x48dce2`) plays one. `UI_click` (`0x6c7b64`) is
    /// played by a click's select only (`0x4cf9c4`, at `0x4cfa51`).
    pub(in crate::game) fn cycle_next_sim(&mut self) -> Option<u16> {
        let next = self.step_next_sim().ok();
        self.flush_hud_sounds();
        next
    }

    /// The person the camera follows (`[0x6f6bac]`), if any.
    pub fn followed(&self) -> Option<u16> {
        self.followed
    }

    /// Enter (`OnKeyDown`, `0x4d1330 -> 0x4d14d2..0x4d1507`): in Live Mode
    /// (`mode == 2`, `0x4d14dd`), toggles the camera's follow of the selected
    /// Sim's first person in registry order (`0x4e986d -> 0x4e9608`), as
    /// [`Game::toggle_follow`] does.
    pub fn toggle_follow_selected(&mut self) -> bool {
        if self.travel_splash.is_some()
            || self.hud.controls.mode != Mode::Live
            || self.hud.camera_strip_open()
        {
            return false;
        }
        let Some(sim) = self.local_selected_sim() else {
            return false;
        };
        let world = self.lot.world();
        let person = world
            .objects
            .get(&sim)
            .and_then(|o| sims_ui::household::first_person_for_guid(world, o.guid))
            .map_or(sim, |o| o.id);
        self.toggle_follow(person)
    }

    /// Toggles the camera's follow of `person` (`0x51c4c3`). True if
    /// anything changed or the camera moved.
    ///
    /// - The followed person stops being followed (`0x586db2(0)`); the
    ///   camera stays.
    /// - Anyone without a family portrait is ignored (`0x4e9784`,
    ///   `0x4e981b`).
    /// - A person with a replacement object (word 86 above 0, as the
    ///   portrait badge reads it) centres the camera on that object
    ///   (`0x40743b`, `0x434ced`); who is followed does not change.
    /// - Anyone else is followed, and the camera centres on them.
    pub fn toggle_follow(&mut self, person: u16) -> bool {
        if self.followed == Some(person) {
            self.set_followed(None);
            return true;
        }
        let world = self.lot.world();
        if !self.hud.resident_object_ids(world).contains(&person) {
            return false;
        }
        let replacement = world
            .objects
            .get(&person)
            .and_then(|o| o.person.as_ref())
            .and_then(|p| p.data.get(sims_ui::household::REPLACEMENT_WORD).copied())
            .unwrap_or(0);
        let smooth = self.smooth_pan_active();
        if replacement > 0 {
            if let Ok(object) = u16::try_from(replacement) {
                self.centre_on_with_pan(object, smooth);
            }
            return true;
        }
        self.set_followed(Some(person));
        self.centre_on_with_pan(person, smooth);
        true
    }

    /// Sets who the camera follows, and the portrait the marker goes on.
    pub(super) fn set_followed(&mut self, person: Option<u16>) {
        self.followed = person;
        self.hud.controls.followed = person;
    }

    /// Keeps the camera on the followed person each frame (`0x4a7d43`),
    /// unless a smooth pan is still on its way. A followed person who is
    /// gone is no longer followed (`0x5880c9..0x5880d8`).
    pub(super) fn follow_camera(&mut self) {
        let Some(person) = self.followed else {
            return;
        };
        let world = self.lot.world();
        if !world
            .objects
            .get(&person)
            .is_some_and(|o| o.person.is_some())
        {
            self.set_followed(None);
            return;
        }
        if self.camera_pan.is_none() {
            self.centre_on_with_pan(person, false);
        }
    }

    /// Steps wall display mode upward (`Home`: `Down → Cutaway → Up`, `0x4d135b`)
    /// or downward (`End`: `Up → Cutaway → Down`, `0x4d1393`), playing
    /// `UI_error` at either boundary. When Roof view (`[ui + 0x48] == 8`) is
    /// active, `Home`/`End` do not match `1`/`2`/`4` in `Sims.exe` 1.91 and
    /// leave Roof view unchanged without playing an error.
    pub fn step_walls(&mut self, up: bool) -> bool {
        if self.travel_splash.is_some() || self.roof_view {
            return false;
        }
        let next = match (self.view.camera.walls, up) {
            (Walls::Down, true) => Some(Walls::Cutaway),
            (Walls::Cutaway, true) => Some(Walls::Up),
            (Walls::Up, true) => None,
            (Walls::Up, false) => Some(Walls::Cutaway),
            (Walls::Cutaway, false) => Some(Walls::Down),
            (Walls::Down, false) => None,
        };
        match next {
            Some(walls) => self.apply(Move::Walls(walls)),
            None => {
                self.hud.play(crate::hud::ERROR);
                self.flush_hud_sounds();
                false
            }
        }
    }

    /// Steps the camera floor up (`PageUp`, `0x4d142b..0x4d14a3`) or down
    /// (`PageDown`, `0x4d1409..0x4d1429`), playing `UI_error` (`0x4d148f`) at
    /// either boundary or when the upper floor cannot be shown
    /// ([`Game::floor_up_enabled`]).
    pub fn step_floor(&mut self, up: bool) -> bool {
        if self.travel_splash.is_some() {
            return false;
        }
        if up {
            if self.view.camera.level >= 2 || !self.floor_up_enabled() {
                self.hud.play(crate::hud::ERROR);
                self.flush_hud_sounds();
                return false;
            }
            self.apply(Move::LevelUp)
        } else {
            if self.view.camera.level <= 1 {
                self.hud.play(crate::hud::ERROR);
                self.flush_hud_sounds();
                return false;
            }
            self.apply(Move::LevelDown)
        }
    }

    /// Whether the upper floor can be shown now: the floor-up button's
    /// enabled state (`crate::hud::floor_up_enabled`).
    pub fn floor_up_enabled(&self) -> bool {
        crate::hud::floor_up_enabled(self.hud.controls.mode, self.lot.world())
    }

    /// Puts a view on the upper floor back on the ground floor once the
    /// floor-up button is disabled, as the original's panel update does
    /// each time it runs (`0x53ad12..0x53ad31`: with the button disabled and
    /// the floor at 2, `0x4cee08(1, 0)` sets floor 1 and the floor-down
    /// button is selected). Nothing else of the view changes, and a pan in
    /// progress goes on. True if the floor changed.
    pub(super) fn drop_to_ground_floor(&mut self) -> bool {
        if self.view.camera.level < 2 || self.floor_up_enabled() {
            return false;
        }
        let (w, h) = self.house_viewport_size();
        let changed = self
            .view
            .apply_in(Move::Floor(1), [w as i32, h as i32], pick::ORIGIN_COLUMN);
        if changed {
            self.sync_view();
        }
        changed
    }

    /// Toggles between ground floor (`1`) and upper floor (`2`) (`Tab` in
    /// `OnKeyDown`, `0x4d1324 -> 0x4d150c`). Going up plays `UI_error`
    /// instead when the upper floor cannot be shown (`0x4d1524..0x4d156d`,
    /// the floor-up button's test).
    pub fn toggle_floor(&mut self) -> bool {
        if self.travel_splash.is_some() {
            return false;
        }
        if self.view.camera.level <= 1 {
            if !self.floor_up_enabled() {
                self.hud.play(crate::hud::ERROR);
                self.flush_hud_sounds();
                return false;
            }
            self.apply(Move::LevelUp)
        } else {
            self.apply(Move::LevelDown)
        }
    }
}
