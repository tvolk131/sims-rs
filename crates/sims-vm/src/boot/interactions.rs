//! Interactions and live orders: pie menus, picks, cancels, the selection, speed and pause.

use super::*;

impl Lot {
    /// Queues on `person` the interaction of `object` with menu number
    /// `menu`, as picking it from the pie menu does ([`crate::orders`]).
    /// Returns the action's number, or None when the person's queue took
    /// nothing. Call it between steps, as the original takes the player's
    /// input between lot updates.
    ///
    /// An order that fails changes nothing, and does not halt the lot. One
    /// the full queue does not take still changes it: the action took its
    /// number before the queue was checked (0x45d30d, before 0x45d4c8's
    /// count), as in the original.
    pub fn queue_interaction(
        &mut self,
        person: u16,
        object: u16,
        menu: u32,
    ) -> Result<Option<i32>, OrderError> {
        self.ready()?;
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let queued = interpreter
            .order(&mut world, person, object, menu)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(queued)
    }

    /// Lists the pie menu `person` is offered on `object`
    /// ([`Interpreter::pie_menu`]). Call it between steps, at the moments
    /// the original lists it: when the cursor first reaches an object
    /// (0x48c834), not on the click. Listing runs the entries' check trees,
    /// which change the lot as the original's do, so a recording of play
    /// must note each call.
    ///
    /// A listing that fails on something not ported changes nothing (the
    /// original has no such failure), and does not halt the lot.
    pub fn pie_menu(&mut self, person: u16, object: u16) -> Result<Menu, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let entries = interpreter
            .pie_menu(&mut world, person, object)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Menu {
            entries,
            sounds: sounds.into_inner(),
        })
    }

    /// Checks again the action of the pie menu's entry the pointer has
    /// reached ([`Interpreter::highlight`], 0x48df28). Call it between
    /// steps when the pointer reaches an entry of an open menu: the check
    /// tree changes the lot, so a recording of play must note each call.
    /// Returns the action as the check left it, and the requests to the
    /// sound system its tree made. A check that fails on something not
    /// ported changes nothing, as for [`Lot::pie_menu`].
    pub fn highlight(
        &mut self,
        person: u16,
        action: sims_formats::saved_objects::Interaction,
    ) -> Result<Highlight, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let action = interpreter
            .highlight(&mut world, person, action)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Highlight {
            action,
            sounds: sounds.into_inner(),
        })
    }

    /// Queues the action of an entry [`Lot::pie_menu`] listed for
    /// `person` on the action's caller, as picking it does
    /// ([`Interpreter::pick`]): `person`, but for the offer to join
    /// `person`'s running interaction, which is queued on the person the
    /// menu was listed on. Returns the action's number, or None when the
    /// queue took nothing (it is full, the action's entry is gone, or the
    /// action has no caller). An order that fails changes nothing, as for
    /// [`Lot::queue_interaction`].
    pub fn pick(
        &mut self,
        person: u16,
        action: sims_formats::saved_objects::Interaction,
    ) -> Result<Option<i32>, OrderError> {
        self.ready()?;
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let queued = interpreter
            .pick(&mut world, person, action)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(queued)
    }

    /// Cancels `person`'s action numbered `uid`, as a press on its icon
    /// in the queue does ([`Interpreter::cancel`], 0x45d5f8), between
    /// steps. Returns whether the press counts (the original then plays
    /// `UI_queue_delete`, else `UI_error`), and the requests to the sound
    /// system the trees it ran made. A cancel that fails changes nothing,
    /// as for [`Lot::queue_interaction`].
    pub fn cancel(&mut self, person: u16, uid: i32) -> Result<Cancelled, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let counts = interpreter
            .cancel(&mut world, person, uid)
            .map_err(OrderError::Refused)?;
        self.world = world;
        Ok(Cancelled {
            counts,
            sounds: sounds.into_inner(),
        })
    }

    /// Puts down the marker a press on the floor makes for `person`, the
    /// selected person, as the live mode's press handler does when the
    /// press finds no object ([`Interpreter::place_floor_marker`],
    /// `0x48cbec`). `at` is the press's lot position in sixteenths of a
    /// tile (the caller turns the view's point to the lot, `0x47bc1f`) and
    /// `level` the viewed level. Call it between steps.
    ///
    /// The caller then lists the marker's menu for `person`
    /// ([`Lot::pie_menu`]). A pick ([`Lot::pick`]) leaves the marker in
    /// place; a listing with no entries, or a menu closed with no pick,
    /// removes it ([`Lot::remove_floor_marker`]). A press outside the open
    /// menu leaves it on the lot, as in the original.
    ///
    /// A press that fails on something not ported changes nothing, and
    /// does not halt the lot.
    pub fn place_floor_marker(
        &mut self,
        person: u16,
        at: [i32; 2],
        level: i32,
    ) -> Result<FloorClick, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let character_names = RefCell::new(self.character_names.clone());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let marker = interpreter
            .place_floor_marker(&mut world, person, at, level)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        Ok(FloorClick {
            marker,
            sounds: sounds.into_inner(),
        })
    }

    /// Removes at once a marker [`Lot::place_floor_marker`] put down
    /// (`0x44123f`, from `0x48d1a9` when its menu offers nothing and from
    /// `0x48d310` when the menu closes with no pick). Returns the requests
    /// to the sound system the removal made (it stops the marker's sounds,
    /// `0x4323c9`); the deletion goes to [`Lot::take_removed`] (`0x87`,
    /// `0x441009`). Refuses an object that is not a floor marker (type
    /// `0x7c4`). A removal that fails changes nothing, and does not halt
    /// the lot.
    pub fn remove_floor_marker(
        &mut self,
        marker: u16,
    ) -> Result<Vec<crate::SoundEvent>, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .remove_floor_marker(&mut world, marker)
            .map_err(OrderError::Refused)?;
        self.world = world;
        keep_removed(&mut self.removed, &ui_effects);
        Ok(sounds.into_inner())
    }

    /// Runs the event owner's `"show situation info"` named tree synchronously
    /// on the owner's thread (`cTutorialIcon::OnMouseDownL` `0x4ffefa` ->
    /// `0x444c73` -> `0x452bed` -> `0x4021f2` / `0x4749b5`), with `stack_object
    /// = 0` and empty arguments.
    ///
    /// Returns `EventIconTrigger { ran: false, .. }` silently when there is no
    /// event owner (`World::event_owner == 0`), the owner is missing, or the
    /// owner has no `"show situation info"` tree (`0x452c29` -> `0x452c3e`).
    /// On a fault (including native error `0x44f` if the tree attempts to
    /// yield), leaves the lot unchanged and does not halt it.
    pub fn trigger_event_owner_icon(&mut self) -> Result<EventIconTrigger, OrderError> {
        self.ready()?;
        let owner = self.world.event_owner;
        if owner == 0 {
            return Ok(EventIconTrigger::default());
        }
        let Some(owner_obj) = self.world.objects.get(&owner) else {
            return Ok(EventIconTrigger::default());
        };
        let Some(def) =
            crate::interpreter::object_definition(&self.catalog, &self.world, owner_obj.guid)
        else {
            return Ok(EventIconTrigger::default());
        };
        let tree = match self
            .program
            .named_tree(def.resource, SHOW_SITUATION_INFO_TREE)
        {
            Ok(Some(tree)) => tree,
            Ok(None) => return Ok(EventIconTrigger::default()),
            Err(message) => {
                return Err(OrderError::Refused(crate::Fault {
                    object: owner,
                    at: None,
                    trap: crate::Trap::unsupported(message),
                }));
            }
        };
        let sounds = RefCell::new(Vec::new());
        let ui_effects = RefCell::new(Vec::new());
        let masks_rebuilt = Cell::new(0u8);
        let character_names = RefCell::new(self.character_names.clone());
        let dialog_text = RefCell::new(self.last_dialog_text.clone());
        let special_panels = RefCell::new(self.special_panels.clone());
        let active_family = (self.load.house != 0
            && self.load.family == 0
            && !self.world.families.iter().any(|f| f.id == 0))
        .then_some(&[][..]);
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            ui_effects: Some(&ui_effects),
            masks_rebuilt: Some(&masks_rebuilt),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            character_names: Some(&character_names),
            default_character_name: Some(&self.default_character_name),
            active_family,
            dialog_text: Some(&dialog_text),
            special_panels: Some(&special_panels),
            architecture_prices: Some(&self.architecture_prices),
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let prev_dialogs = world.dialogs.records.len();
        interpreter
            .run_tree(&mut world, owner, tree, 0, &[], crate::TURN_BUDGET)
            .map_err(OrderError::Refused)?;
        let panels = special_panels.into_inner();
        let mut non_modal_shown = Vec::new();
        if panels.present_non_modal {
            for record in &mut world.dialogs.records[prev_dialogs..] {
                let kind = record.operands[5] & 0x7f;
                if record.status == 0
                    && !crate::primitives::dialog::modal(&record.operands)
                    && kind <= 4
                {
                    record.status = 1; // SHOWN
                    non_modal_shown.push(record.caller);
                }
            }
        }
        self.world = world;
        self.character_names = character_names.into_inner();
        self.last_dialog_text = dialog_text.into_inner();
        self.special_panels = panels;
        Ok(EventIconTrigger {
            ran: true,
            sounds: sounds.into_inner(),
            ui_effects: ui_effects.into_inner(),
            masks_rebuilt: masks_rebuilt.get(),
            non_modal_shown,
        })
    }

    /// Selects the Sim `person` as the player does from a portrait,
    /// between steps ([`Interpreter::select`], 0x445449): the Sim
    /// selected before is deselected, and the indicators move. Returns
    /// the requests to the sound system the indicators' trees made.
    ///
    /// Deselecting refreshes the deselected Sim's animator at the lot's
    /// tick count (0x58da12 with 0), which can move its head and person
    /// words 42 and 45.
    ///
    /// A selection that fails changes nothing, as for
    /// [`Lot::queue_interaction`]. Only a person can be selected; which
    /// people the interface lets the player select (the portraits of the
    /// household) is the caller's to decide.
    pub fn select(&mut self, person: u16) -> Result<Vec<crate::SoundEvent>, OrderError> {
        self.ready()?;
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .select(&mut world, Some(person))
            .map_err(OrderError::Refused)?;
        // Selection triggers a control-panel redraw (0x53a01f -> 0x4cfcdb),
        // refreshing the selected Sim's family-friends cache on non-residential
        // lots (and global 9's family on residential lots).
        interpreter.refresh_family_panel(&mut world);
        self.world = world;
        Ok(sounds.into_inner())
    }

    /// Refreshes the animator of the person `person` between steps, at the
    /// lot's tick count, as the original's interface does with 0x58da12
    /// and 0 (deselecting a Sim, putting an interface marker in its head;
    /// `Interpreter::refresh_animator`). The refresh can end a clip a
    /// step early and so move the person's next script a tick earlier,
    /// which changes the lot.
    ///
    /// This is for a host replaying a recording of the original that made
    /// such a refresh from interface code not ported (Scenario 4's
    /// seg4a, docs/decisions/20261129-scenario4-goth-night-parity.md); a
    /// host of its own play has no use for it. A refresh that fails
    /// changes nothing, as for [`Lot::queue_interaction`]. The sounds the
    /// refresh's clip events play are returned, as [`Lot::select`]'s are.
    pub fn refresh_animator(&mut self, person: u16) -> Result<Vec<crate::SoundEvent>, OrderError> {
        self.ready()?;
        if self
            .world
            .objects
            .get(&person)
            .is_none_or(|object| object.person.is_none())
        {
            return Err(OrderError::Refused(crate::Fault {
                object: person,
                at: None,
                trap: crate::fault::Trap::invalid(format!(
                    "object {person} is not a person on the lot"
                )),
            }));
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (self.coop.is_none()
                && !self.nonzero_low_pointer_checks.is_empty())
            .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        interpreter
            .refresh_animator(&mut world, person)
            .map_err(|trap| {
                OrderError::Refused(crate::Fault {
                    object: person,
                    at: None,
                    trap,
                })
            })?;
        self.world = world;
        Ok(sounds.into_inner())
    }

    /// Refreshes every visible person's animator at the lot's tick count for
    /// `level` (`0x4b1bda` -> `0x58da12(0)`), as the house view does when Live
    /// Mode pauses (`0x4cee7f`) or rotates (`0x4a7f9b`).
    pub fn refresh_visible_people_at_level(
        &mut self,
        level: i8,
    ) -> Result<PeopleRefresh, OrderError> {
        self.ready()?;
        if self.coop.is_some() {
            return Err(OrderError::Refused(crate::Fault {
                object: 0,
                at: None,
                trap: crate::Trap::invalid(
                    "cannot invoke local refresh_visible_people while co-op session is attached"
                        .into(),
                ),
            }));
        }
        let size = i32::from(self.world.size);
        let has_visible = self.world.people.iter().any(|&id| {
            let Some(object) = self.world.objects.get(&id) else {
                return false;
            };
            let Some(person) = object.person.as_ref() else {
                return false;
            };
            let [x, y, z] = World::tile(object.position);
            let inside =
                (1..size - 1).contains(&i32::from(x)) && (1..size - 1).contains(&i32::from(y));
            let upper = person.data.get(40).copied().unwrap_or(0) != 0;
            (z <= level && inside) || (i32::from(z) == i32::from(level) + 1 && upper)
        });
        if !has_visible {
            return Ok(PeopleRefresh::default());
        }
        let sounds = RefCell::new(Vec::new());
        let interpreter = Interpreter {
            floor_categories: Some(self.architecture_prices.floor_categories()),
            fast: Some(&self.fast),
            sounds: Some(&sounds),
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            nonzero_low_pointer_checks: (!self.nonzero_low_pointer_checks.is_empty())
                .then_some(&self.nonzero_low_pointer_checks),
            live_pip: self.coop.is_some() || self.live_pip,
            ..Interpreter::new(&self.program, &self.catalog, Stream::Global)
        };
        let mut world = self.world.clone();
        let refreshed = interpreter
            .refresh_visible_people(&mut world, level)
            .map_err(|(object, trap)| {
                OrderError::Refused(crate::Fault {
                    object,
                    at: None,
                    trap,
                })
            })?;
        self.world = world;
        Ok(PeopleRefresh {
            refreshed,
            sounds: sounds.into_inner(),
        })
    }

    /// Sets the idle loop's own speed between ticks (`0x46d9d6`,
    /// [`World::idle_speed`]), as the original's idle loop does on each
    /// pass, whether an update is due or not and paused or not. Each step
    /// does it too, before its update, so a host that only steps gets the
    /// same ticks; a host with a clock calls this on each pass of its own,
    /// so that a speed set between ticks meets the idle loop's as the
    /// original's does. Returns whether it called the setter, which
    /// restarts the original's clocks, even when the speed stays the same.
    pub fn idle_speed(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        let residential = residential(&self.world, &self.program);
        Ok(self.world.idle_speed(residential))
    }

    /// Sets the game's speed between ticks, as the panel's speed buttons
    /// do ([`sims_sim::speed`], `0x46d697`): globals 16 and 18. Returns
    /// the milliseconds the original waits between two lot updates at
    /// that speed; when to step is the caller's.
    pub fn set_speed(&mut self, speed: i32) -> Result<u32, OrderError> {
        self.ready()?;
        Ok(self.world.set_speed(speed))
    }

    /// Refreshes every visible person's animator at the lot's current tick on
    /// the default view level (`0x4b1bda`, `HouseView::RefreshAllPeople`), as
    /// `HouseView::SetRotation` (`0x4a7dfe` -> `0x4a7f9b`) and Live-mode
    /// `cSimUI::SetPaused(true)` (`0x4cee4a` -> `0x4cee7f`) do in `Sims.exe` 1.91.
    pub fn refresh_visible_people(&mut self) -> Result<(), OrderError> {
        self.refresh_visible_people_at_level(VIEW_LEVEL).map(|_| ())
    }

    /// Pauses the game between ticks (`0x46d813`): global 17 is set, and
    /// each step from now on is a partial pass in which the clock stands.
    /// The original goes on updating the lot while paused, so the caller
    /// should go on stepping it. Returns whether the game was running.
    ///
    /// Note: in `Sims.exe` 1.91, Live-mode `cSimUI::SetPaused(true)`
    /// (`0x4cee4a` -> `0x4cee7f`) also calls `HouseView::RefreshAllPeople`
    /// ([`Lot::refresh_visible_people`]); callers that want that exact refresh
    /// can invoke it explicitly (leaving `Lot::pause` pure so existing
    /// visual-ratchet baselines remain unchanged until re-pinned).
    pub fn pause(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        Ok(self.world.pause())
    }

    /// Runs the game again between ticks (`0x46d83a`): global 17 is
    /// cleared. Returns whether the game was paused.
    pub fn unpause(&mut self) -> Result<bool, OrderError> {
        self.ready()?;
        Ok(self.world.unpause())
    }

    /// Enables or disables the Buy Mode `move_objects` cheat override on this
    /// live lot (default `false`). When enabled, Buy Mode Hand tool pickup,
    /// placement, rotation, and deletion bypass normal occupancy/in-use/locked
    /// guards while still enforcing lot coordinate bounds and protecting
    /// persons, reserved sentinels, global controllers, and surface children.
    /// Does not affect normal simulation ticks.
    pub fn set_move_objects(&mut self, enabled: bool) {
        self.move_objects = enabled;
    }

    /// Whether the Buy Mode `move_objects` cheat override is currently enabled.
    pub fn move_objects(&self) -> bool {
        self.move_objects
    }

    /// The `move_objects` bypass the Buy and Build checks actually run with:
    /// off while a co-op session is attached, since the lockstep peers never
    /// share one player's cheat flag (as [`Self::can_delete`],
    /// [`Self::buy_sell`] and [`Self::wall_press`] already did).
    /// The Build planners on [`Lot`] (`Lot::plan_wall_drag` and the rest)
    /// take it; [`Self::move_objects`] is the flag itself.
    pub fn placement_bypass(&self) -> bool {
        self.coop.is_none() && self.move_objects
    }

    /// Sets the Options panel's live picture-in-picture check box (options
    /// +4, `0x4cfe18`) this lot's scripts read (Special Effect, `0x44ab49`).
    /// It changes how long a Special Effect waits, so a co-op lot ignores it
    /// and runs with it on.
    pub fn set_live_pip(&mut self, enabled: bool) {
        self.live_pip = enabled;
    }

    /// The live picture-in-picture check box this lot was given.
    pub fn live_pip(&self) -> bool {
        self.live_pip
    }
}
