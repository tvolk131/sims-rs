//! Rendering a frame and the damage presented.

use super::*;

/// [`Game::set_lot_shape`] on the two fields, for a caller that holds a
/// borrow of the world meanwhile.
pub(super) fn replace_lot_shape(
    lot_shape: &mut sims_render::Lot,
    drawn_shape: &mut Option<sims_render::Lot>,
    shape: sims_render::Lot,
) {
    let drawn = std::mem::replace(lot_shape, shape);
    drawn_shape.get_or_insert(drawn);
}

impl Game {
    /// Replaces the lot's shape. The first replacement after a draw keeps
    /// the shape that draw used until the next one, for the pointer's pick
    /// on the frame shown ([`Game::under`]).
    pub(super) fn set_lot_shape(&mut self, shape: sims_render::Lot) {
        replace_lot_shape(&mut self.lot_shape, &mut self.drawn_shape, shape);
    }

    /// The lot's shape the frame last drawn was drawn from.
    pub(super) fn drawn_shape(&self) -> &sims_render::Lot {
        self.drawn_shape.as_ref().unwrap_or(&self.lot_shape)
    }

    /// Draws the tutorial marker over its control. A modal dialog hides it
    /// while it is up (`0x5dab61..0x5dab8e`); shown again after, it starts
    /// its animation over. A control not laid out, or a missing bitmap,
    /// shows no marker, and then nothing waits on its animation.
    fn draw_tutorial_marker(&mut self) {
        let modal = self.hud.has_dialog()
            || self.ui_modal_in_front()
            || self.coop_lobby.is_open()
            || self.shell_modal;
        let Some(marker) = &mut self.tutorial_marker else {
            self.marker_cell_drawn = None;
            return;
        };
        if modal {
            marker.hidden_by_modal = true;
            self.marker_cell_drawn = None;
            return;
        }
        if marker.hidden_by_modal {
            marker.hidden_by_modal = false;
            marker.shown_us = self.clock_us;
        }
        let elapsed = self.clock_us.saturating_sub(marker.shown_us);
        let target = marker.target;
        let drawn = marker_target_rect(self.hud.items(), target).is_some_and(|rect| {
            self.hud
                .draw_tutorial_marker(&mut self.canvas, rect, elapsed)
        });
        self.marker_cell_drawn = drawn.then(|| sims_ui::tutorial::cell_at(elapsed));
    }

    /// Draws the frame: the lot, its people, then the panel. When the
    /// frame shows a new object under the pointer (the object moved, or
    /// the view did), its pie menu is listed, as when the pointer moves
    /// onto it, and the frame drawn again if the listing changed the lot.
    pub fn render(&mut self) -> &Canvas {
        // An edit's deletions (a sale, leaving Buy Mode) reach the
        // interface before the frame that no longer shows them.
        self.deliver_lot_removals();
        let pointed_before = self.pointed();
        self.draw();
        if self.follow() || self.pointed() != pointed_before {
            self.prev_steady_key = None;
            self.present_damage = None;
            self.hud.reuse_needs_trend_for_redraw();
            self.draw();
        }
        self.buy_popup_up =
            self.hud.controls.mode == Mode::Buy && self.hud.buy_layout().popup.is_some();
        &self.canvas
    }

    /// Selection override for HUD/live-panel snapshots: in co-op, always
    /// reflects this player's local selection (including `Some(None)` when
    /// nobody is locally selected).
    pub(super) fn panel_selected_override(&self) -> Option<Option<u16>> {
        self.coop.is_active().then(|| self.local_selected_sim())
    }

    /// First half of one main-loop pass (`0x604ae6` → `0x4ce390`), run before
    /// the pass's lot updates and clock tick ([`Hud::interface_update`]).
    pub fn interface_update(&mut self, do_modal: bool) {
        self.sync_do_modal();
        let selected_override = self.panel_selected_override();
        let world = self.lot.world();
        let residential = self.lot.residential();
        self.hud
            .interface_update(world, residential, selected_override, do_modal);
    }

    /// Second half of one main-loop pass (`0x5d5e51` clock tick + `0x5d5eb5`
    /// need-bar draw), run after the pass's lot updates ([`Hud::interface_draw`]).
    pub fn interface_draw(&mut self, clock_ms: u64) {
        self.set_system_clock_ms(clock_ms);
        let selected_override = self.panel_selected_override();
        let world = self.lot.world();
        let residential = self.lot.residential();
        self.hud.interface_draw(
            world,
            residential,
            selected_override,
            clock_ms.max(1) * 1_000,
        );
    }

    /// Runs the interface's part of one frame with no picture drawn
    /// ([`Hud::interface_frame_for`]), the system's millisecond count standing
    /// at `clock_ms`: the live panel samples the needs and draws its
    /// arrows on the interface's clock. A replay of a capture calls
    /// [`Game::interface_update`] before each pass's lot updates and
    /// [`Game::interface_draw`] after them; callers without split passes
    /// may call this method instead. `menu_open`: the original had
    /// a pie menu open over the frame (the replay opens none of its own),
    /// so the live panel's update does not run. `clock_ms` counts on from
    /// its start without wrapping; a count of 0, which is a still frame's,
    /// is taken as 1 (the interface's clock wraps on its own, as the
    /// original's does).
    pub fn interface_frame(&mut self, clock_ms: u64, do_modal: bool) {
        self.set_system_clock_ms(clock_ms);
        self.sync_do_modal();
        let selected_override = self.panel_selected_override();
        let world = self.lot.world();
        let residential = self.lot.residential();
        self.hud.interface_frame_for(
            world,
            residential,
            selected_override,
            clock_ms.max(1) * 1_000,
            do_modal,
        );
    }

    /// Clears `lot_cache` while preserving the last drawn lot depth in
    /// `self.lot_depth` so `Game::under` stays exact until the next `draw()`.
    pub(super) fn clear_lot_cache(&mut self) {
        if self.lot_depth_from_cache {
            if let Some(cached) = self.lot_cache.last_lot_depth() {
                self.lot_depth.clear();
                self.lot_depth.extend_from_slice(cached);
            }
            self.lot_depth_from_cache = false;
        }
        self.lot_cache.clear();
        self.prev_lot_restore_dirty = None;
        self.prev_steady_key = None;
        self.present_damage = None;
        // A lot restored or rebuilt starts with nothing moving for the
        // interface, and its IDs may name other objects now.
        self.highlights.forget();
    }

    /// Drops the cached `Pass::Lot` surface without resetting `highlights`, so
    /// tests can compare incremental Tier-2 restores against a full repaint.
    #[doc(hidden)]
    pub fn invalidate_lot_cache_surface(&mut self) {
        self.lot_cache.clear();
        self.lot_depth_from_cache = false;
        self.prev_lot_restore_dirty = None;
        self.prev_steady_key = None;
        self.present_damage = None;
    }

    /// Read-only view of the lot depth buffer for the frame last drawn
    /// (borrowing directly from [`LotCache::last_lot_depth`](sims_render::LotCache::last_lot_depth) on cached draws
    /// with zero per-frame copy, or falling back to `self.lot_depth`).
    pub fn lot_depth_slice(&self) -> &[u16] {
        if self.lot_depth_from_cache
            && let Some(cached) = self
                .lot_cache
                .last_lot_depth()
                .filter(|d| d.len() == self.canvas.width.saturating_mul(self.canvas.height))
        {
            return cached;
        }
        &self.lot_depth
    }

    /// Whether `Game::under` is currently borrowing lot depth directly from
    /// [`LotCache`](sims_render::LotCache) without a per-frame clone.
    pub fn lot_depth_from_cache(&self) -> bool {
        self.lot_depth_from_cache
    }

    /// Number of pixels currently stored in the sparse `people_ids` buffer.
    pub fn people_ids_stored_pixels(&self) -> usize {
        self.people_ids.stored_pixels()
    }

    /// Canvas-space dirty rects accumulated since the last successful window
    /// present, or `None` when a full blit/present is required.
    pub fn peek_present_damage(&self) -> Option<&[sims_render::canvas::Rect]> {
        self.present_damage.as_deref()
    }

    /// Marks the current canvas as successfully presented to the window
    /// backbuffer so subsequent steady-state frames can accumulate bounded
    /// partial damage relative to it.
    pub fn on_presented(&mut self) {
        self.present_damage = Some(Vec::new());
    }

    /// Forces the next present of this lot to perform a full blit (e.g. when a
    /// shell-level modal overlay was composited over the lot canvas).
    pub fn invalidate_present_damage(&mut self) {
        self.present_damage = None;
    }

    /// Draws the frame.
    pub(super) fn draw(&mut self) {
        // A centred Special Effect snapshot is taken from the house view
        // drawn alone before the frame (0x4a8f76..0x4a91e9).
        if self.centre_snapshot_asked() {
            self.take_centre_snapshot();
        }
        self.draw_frame(false);
    }

    /// The live panel's selection hook ([`Hud::sign_to_save`]) and open
    /// Relationships card balloon hook ([`Hud::relation_sign_to_save`]):
    /// writes person data 70 where it is 0 (`0x51cd44`, `0x528c9c`). In a
    /// co-op session neither hook writes: the write is the local interface's,
    /// which the other players' lots would not make, and the session compares
    /// the lots' worlds.
    pub(super) fn save_selected_sign(&mut self) {
        if self.coop.is_active_or_starting() {
            return;
        }
        self.sync_do_modal();
        if let Some((person, sign)) = self.hud.sign_to_save(self.lot.world()) {
            self.lot.save_sign(person, sign);
        }
        if !self.hud.do_modal_held() {
            self.hud.sync_live_selection_refresh(
                self.lot.world(),
                self.lot.residential(),
                self.view.size,
            );
            self.save_relation_sign();
        }
    }

    /// Writes `data[70]` for the open Relationships card balloon's neighbor
    /// (`0x528bdd` -> `0x528c9c`) in single-player when its `0x4e9af8` full
    /// name is non-empty and its `0x4ea662` person or neighbor-record
    /// `data[70]` is still `0`.
    pub(super) fn save_relation_sign(&mut self) {
        if self.coop.is_active_or_starting() {
            return;
        }
        if let Some((guid, sign)) =
            self.hud
                .relation_sign_to_save(self.lot.world(), self.lot.residential(), self.view.size)
        {
            self.lot.save_sign_for_guid(guid, sign);
        }
    }

    /// The lot renderer's options from the Options panel's Graphics tab:
    /// shadows, lighting and Terrain Detail. Purely local: none of them
    /// reaches the world or a co-op peer.
    pub(super) fn render_options(&self) -> sims_render::RenderOptions {
        let graphics = &self.hud.controls.options.graphics;
        sims_render::RenderOptions {
            shadows: graphics.shadows,
            lighting: graphics.lighting,
            terrain_detail: terrain_detail(graphics.terrain_detail),
        }
    }

    /// Opens the people at the Character Detail radio the first time,
    /// before anything draws them (a frame, a picture-in-picture), so a
    /// lot opened with a saved level never draws at another.
    pub(super) fn follow_character_detail(&mut self) {
        let level = self.hud.controls.options.graphics.character_detail;
        self.people.follow_character_detail(self.lot.world(), level);
    }

    /// Runs the Character Detail setter (`0x4e6085`) with the radio's
    /// level: on each press of the radio and each preference file read,
    /// whether or not the level changed, as the original does. Two in a
    /// row run it twice.
    pub(super) fn apply_character_detail(&mut self) {
        let level = self.hud.controls.options.graphics.character_detail;
        self.people.apply_character_detail(self.lot.world(), level);
    }

    /// Draws the frame, or with `photo` only the house view (the lot, its
    /// people and what they hold) without menus, panel or dialogs: what
    /// Camera Mode photographs.
    pub(super) fn draw_frame(&mut self, photo: bool) {
        self.check_travel_splash_fallback();
        if !photo && let Some(splash) = self.travel_splash {
            // Preserve simulation-visible panel sign-save timing (`0x51cd44`)
            // so `World::hash()` never diverges while the splash covers the lot.
            self.save_selected_sign();
            let [w, h] = self.view.size.map(|n| n.max(1) as usize);
            if (self.canvas.width, self.canvas.height) != (w, h) {
                self.canvas = Canvas::new(w, h, [0, 0, 0]);
            }
            let empty_art = Art::default();
            let art = self.travel_splash_art.as_ref().unwrap_or(&empty_art);
            let mut frame = sims_ui::frame::Frame::new(w as u32, h as u32, [0, 0, 0]);
            sims_ui::loading::draw_travel_splash(&mut frame, splash.kind, art);
            self.canvas.color = frame.into_packed();
            self.drawn_us = self.clock_us;
            self.blink_dirty = false;
            self.present_damage = None;
            self.prev_steady_key = None;
            self.prev_lot_restore_dirty = None;
            return;
        }
        // The panel's update runs before the frame is drawn.
        self.save_selected_sign();
        self.drop_to_ground_floor();
        self.follow_camera();
        let [w, h] = self.view.size.map(|n| n.max(1) as usize);
        if (self.canvas.width, self.canvas.height) != (w, h) {
            self.canvas = Canvas::new(w, h, [0, 0, 0]);
            self.prev_lot_restore_dirty = None;
        }
        let sell = self.buy_sell_info();
        let tool = self.cutaway_tool();
        self.view.camera.focus.tool = tool;
        self.view.camera.focus.door_or_window_tool = self.door_or_window_tool();
        if self.camera_dragging {
            self.view.camera.focus.pointer = None;
        } else if tool.is_some() {
            self.view.camera.focus.pointer = self.pointer.filter(|&point| !self.over_panel(point));
        }
        self.people.set_pointed(self.pointed_person());
        let highlights = self.frame_highlights();
        let world = self.lot.world();
        // The cutaway also opens the room the local player's selected Sim is in.
        self.view.camera.focus.selected = if self.coop.is_active() {
            self.local_selected_sim()
                .and_then(|id| world.objects.get(&id))
                .map(|o| Selected {
                    tile: [o.position[0].div_euclid(16), o.position[1].div_euclid(16)],
                    level: o.position[2],
                    room: o.data.get(29).copied().unwrap_or(NO_ROOM),
                })
        } else {
            world.selected_whereabouts().map(|w| Selected {
                tile: [i32::from(w.tile[0]), i32::from(w.tile[1])],
                level: w.level,
                room: w.room.unwrap_or(NO_ROOM),
            })
        };
        let viewport = self.house_viewport_size();
        let render_options = self.render_options();
        // Character Detail reaches the people before they are drawn.
        self.people
            .follow_character_detail(world, self.hud.controls.options.graphics.character_detail);
        // The lot, then the people, then the objects that hold someone
        // (a bench a Sim sits on), as the original's frame does.
        let preview = self.buy_cursor.as_ref().map(|c| (c.cursor, c.held));
        let draw_shape = self.build_preview_shape.as_ref().unwrap_or(&self.lot_shape);
        let dirty_restore =
            self.prev_lot_restore_dirty
                .as_ref()
                .map(|dirty| sims_render::DirtyRestore {
                    full_rects: dirty.full.as_slice(),
                    color_only_rects: dirty.color_only.as_slice(),
                });
        let deferred_moving =
            sims_render::moving_pass_objects(world, &mut self.assets, &highlights, preview);
        self.lot_cache
            .draw_static_lot_with_preview_options_highlights_and_dirty(
                world,
                draw_shape,
                &mut self.assets,
                &self.view.camera,
                viewport,
                preview,
                render_options,
                &highlights,
                deferred_moving.clone(),
                dirty_restore,
                &mut self.canvas,
            );
        let lot_hit = self.lot_cache.last_hit();
        self.drawn_camera = self.view.camera;
        self.drawn_shape = None;
        self.drawn_restore_generation = self.restore_generation;
        self.drag_pan_unrendered = false;
        if self
            .lot_cache
            .last_lot_depth()
            .is_some_and(|d| d.len() == self.canvas.width.saturating_mul(self.canvas.height))
        {
            self.lot_depth_from_cache = true;
        } else {
            self.lot_depth.clone_from(&self.canvas.depth);
            self.lot_depth_from_cache = false;
        }
        // The plumb bob spins by the game's clock in milliseconds (the
        // original's 0x6e54e0, read at 0x585fca); here the time passed in.
        // *(code)* The original's runs on while the lot is paused or a
        // dialog waits too: its only writer (0x473509, from the system
        // time) is the first thing OnIdle does (0x5d5e51), and OnIdle runs
        // from the main loop and from a modal dialog's loop (0x5dac72).
        // It moves at most 2000 ms a pass, which is not ported.
        self.drawn_us = self.clock_us;
        let milliseconds = (self.clock_us / 1000) as u32;
        self.people.set_clock(milliseconds);
        self.people_rects.clear();
        // The lot's depth from before the people, which the censor's test
        // reads.
        let pixels = self.canvas.width.saturating_mul(self.canvas.height);
        let lot_depth: &[u16] = self
            .lot_cache
            .last_lot_depth()
            .filter(|d| self.lot_depth_from_cache && d.len() == pixels)
            .unwrap_or(&self.lot_depth);
        let mut headline_rects = Vec::new();
        let mut person_moving: Vec<(u16, sims_render::PersonAttach)> = Vec::new();
        self.hud.prune_headlines(world);
        let headline_selected = if self.coop.is_active() {
            self.local_selected_sim()
        } else {
            world.selected()
        };
        if self.open_pack_mode {
            crate::open_pack::draw_open_pack_sims(
                world,
                draw_shape,
                &self.view.camera,
                viewport,
                &mut self.canvas,
                &mut self.people_rects,
            );
        } else {
            // 0x438274..0x438298: before drawing people and their headlines,
            // regenerate missing kind-7 person portraits (SpeechMed2005 /
            // SpeechLarge2006) via the 3D portrait renderer when stored BMP_
            // chunks are absent.
            let camera = self.view.camera;
            if camera.zoom != sims_render::Zoom::Far {
                for &person_id in world.people.iter().chain(world.animators.keys()) {
                    if let Some(headline) = self
                        .hud
                        .person_headline_for_draw(person_id, headline_selected)
                        && let Some(sims_render::HeadlineIconDraw::Picture(guid)) = headline.icon
                        && self.assets.headline_picture(guid, camera.zoom).is_none()
                        && let Some(img) =
                            self.people.render_speech_portrait(world, guid, camera.zoom)
                    {
                        self.assets.set_headline_picture(guid, camera.zoom, img);
                    }
                }
            }
            // All 3D people and plumb bobs draw and composite first
            // (`0x4a9458` -> `0x4ab56d`), recording each visible Sim's attach
            // points so the moving 2D sprite pass (`0x4aa1d7`) can walk one
            // unified view-tile-sorted root list (`0x440397` -> `0x440489` ->
            // `0x44054c`) for person-held slot objects (`0x459e25`..`0x45a047`),
            // active headlines (`0x45a07b`..`0x45a100`), and non-person holders
            // (benches/chairs). Censor ordering follows the active 1.91 path:
            // dirty-rect redraws (`0x4b3489`) censor before `0x4aa1d7`
            // (`0x4b3510` then `0x4b3532`), while full-view redraws (`0x4a8de6`)
            // censor after `0x4aa1d7` (`0x4a94ab` then `0x4a8e42`/`0x4a8e6c`).
            self.people.draw_in_viewport_tracked_holding(
                world,
                &camera,
                viewport,
                &mut self.canvas,
                &mut self.people_rects,
                |person, attach, _canvas| {
                    person_moving.push((person, attach));
                },
            );
        }
        let bobs = self.people.bobs(world);
        for (&id, obj) in &world.objects {
            if (obj.person.is_some() || bobs.contains(&id))
                && let Some(rect) = self.canvas.drawn(id)
            {
                self.people_rects.push(rect);
            }
        }
        // Who the pick notes: the people as drawn, before moving 2D sprites
        // (held objects, headlines, benches) draw over them, captured only
        // within their tight drawn rects (`0x590ebd`..`0x590f84`).
        self.people_ids.take_rects(&self.canvas, &self.people_rects);
        let dirty_rect_redraw = self.lot_cache.last_restore_was_partial();
        let attach = self.held_attach();
        let camera = self.view.camera;
        let mut censor_rects = Vec::new();
        // What the pick reads (`0x4a97c3`) is the working buffer's depth:
        // the lot's, with what the moving pass's depth-writing 2D sprites
        // (moving objects, held objects, headlines) write over it. The 3D
        // people do not write it, but here they write the canvas's depth,
        // so it is tracked apart, in the censor's shadow buffer, which only
        // those sprites update (and only where they also win the canvas's
        // test). Only a frame whose moving pass may write depth tracks it.
        // A person's draw draws slots 0, 2, 3 and 4 and what they hold
        // (`0x459e25`..`0x45a047`); slot 1 (the head's) and the rest it
        // skips, so a Sim holding only those draws nothing here.
        let draws_held = |person: u16| {
            world.objects.get(&person).is_some_and(|o| {
                [0usize, 2, 3, 4].into_iter().any(|slot| {
                    o.slots.get(slot + 1).is_some_and(|entry| {
                        u16::try_from(entry.object).is_ok_and(|id| {
                            id != 0 && id != person && world.objects.contains_key(&id)
                        })
                    })
                })
            })
        };
        let track_moving_depth = !deferred_moving.is_empty()
            || world.people.iter().any(|&person| draws_held(person))
            || person_moving.iter().any(|&(person, _)| {
                self.hud
                    .person_headline_for_draw(person, headline_selected)
                    .is_some()
            });
        let moving_shadow;
        let held_by_people = if dirty_rect_redraw {
            // Dirty-rect redraw (`0x4b3489`): censor mosaic (`0x4b3510` ->
            // `0x4ac707`) reads static `lot_depth` before the moving 2D sprite
            // pass (`0x4b3532` -> `0x4aa1d7`). Open-pack Sims have no censor
            // boxes.
            if !self.open_pack_mode {
                self.people.draw_censor(
                    world,
                    draw_shape,
                    &camera,
                    viewport,
                    lot_depth,
                    self.restore_generation,
                    &mut self.canvas,
                    &mut censor_rects,
                );
            }
            if track_moving_depth {
                let buf = std::mem::take(&mut self.moving_shadow_buf);
                self.canvas.begin_censor_depth_tracking_in(buf, lot_depth);
            }
            let held_by_people = sims_render::draw_moving_pass_for_objects(
                world,
                draw_shape,
                &mut self.assets,
                &camera,
                viewport,
                render_options,
                &deferred_moving,
                &person_moving,
                &attach,
                &highlights,
                &mut self.canvas,
                |person| self.hud.person_headline_for_draw(person, headline_selected),
                |rect| headline_rects.push(rect),
            );
            moving_shadow = self.canvas.take_censor_depth();
            held_by_people
        } else {
            // Full-view redraw (`0x4a8de6`): `0x4a9262` runs the moving 2D
            // sprite pass (`0x4a94ab` -> `0x4aa1d7`) first, then returns to
            // `0x4a8e42` (`0x4b017b` LockBuffers) and `0x4a8e6c` (`0x4ac707`
            // censor). Because 3D people in 1.91 do not write `[0x6f0c20]`
            // while winning depth-writing moving 2D sprites do (unlike
            // color-only kind-7 headline pictures and legacy color-only
            // sprites), seed a shadow censor depth buffer from `lot_depth`
            // when a Sim is censored (or the pick needs it, above); updating
            // it only when a moving
            // sprite wins the main depth test guarantees visible 3D Sim pixels
            // (`mesh < sprite <= censor_plane`) are never left uncensored.
            let will_censor = !self.open_pack_mode && self.people.has_censored();
            if will_censor || track_moving_depth {
                let buf = std::mem::take(&mut self.moving_shadow_buf);
                self.canvas.begin_censor_depth_tracking_in(buf, lot_depth);
            }
            let held_by_people = sims_render::draw_moving_pass_for_objects(
                world,
                draw_shape,
                &mut self.assets,
                &camera,
                viewport,
                render_options,
                &deferred_moving,
                &person_moving,
                &attach,
                &highlights,
                &mut self.canvas,
                |person| self.hud.person_headline_for_draw(person, headline_selected),
                |rect| headline_rects.push(rect),
            );
            moving_shadow = self.canvas.take_censor_depth();
            if will_censor && let Some(full_view_censor_depth) = &moving_shadow {
                self.people.draw_censor(
                    world,
                    draw_shape,
                    &camera,
                    viewport,
                    full_view_censor_depth,
                    self.restore_generation,
                    &mut self.canvas,
                    &mut censor_rects,
                );
            }
            held_by_people
        };
        // Kept over the rectangles the moving pass drew in, from the shadow
        // depth tracked through it (`0x4aa1d7`, on both redraws).
        match moving_shadow {
            Some(shadow) if track_moving_depth => {
                let canvas = &self.canvas;
                let held_by_persons = world
                    .people
                    .iter()
                    .flat_map(|&person| sims_render::held_by(world, person));
                let objects = deferred_moving
                    .iter()
                    .chain(&held_by_people)
                    .copied()
                    .chain(held_by_persons);
                let rects = objects
                    .filter_map(|id| canvas.drawn(id))
                    .chain(headline_rects.iter().copied());
                self.moving_depth
                    .capture(canvas.width, canvas.height, &shadow, rects);
                self.moving_shadow_buf = shadow;
            }
            Some(shadow) => {
                self.moving_depth.clear();
                self.moving_shadow_buf = shadow;
            }
            None => self.moving_depth.clear(),
        }
        self.highlights.drawn(&self.canvas, self.clock_us);
        // The boxes over the people (what a meal cost), drawn with the
        // people's draws in the original (0x437e68), here over the lot.
        let overhead_rects = self.hud.draw_overheads(
            world,
            draw_shape,
            &self.view.camera,
            viewport,
            &mut self.canvas,
        );
        let mut cur_dynamic_rects = self.people_rects.clone();
        cur_dynamic_rects.extend_from_slice(&headline_rects);
        cur_dynamic_rects.extend_from_slice(&censor_rects);
        cur_dynamic_rects.extend_from_slice(&overhead_rects);
        for &id in &deferred_moving {
            if let Some(rect) = self.canvas.drawn(id) {
                cur_dynamic_rects.push(rect);
            }
        }
        let mut cur_restore_full_rects = cur_dynamic_rects.clone();
        for &id in &held_by_people {
            if let Some(rect) = self.canvas.drawn(id) {
                cur_restore_full_rects.push(rect);
            }
        }
        for &person_id in &world.people {
            for id in sims_render::held_by(world, person_id) {
                if !held_by_people.contains(&id)
                    && let Some(rect) = self.canvas.drawn(id)
                {
                    cur_restore_full_rects.push(rect);
                }
            }
        }
        // Build Mode Part 2 previews (Terrain overlay, Water/Pool digging preview
        // with coping border, and isometric Roof preview). Never drawn during static
        // Live Mode frames when `roof_view` is false, keeping ratchet frames bit-exact.
        if self.hud.controls.mode == Mode::Build {
            if let Some(overlay) = self.terrain_hover_overlay {
                let _ = render_build::draw_terrain_preview(
                    &self.lot_shape,
                    Some(world),
                    &self.view.camera,
                    &overlay,
                    &mut self.canvas,
                );
            }
            if let Some(overlay) = self.water_hover_overlay {
                let _ = render_build::draw_water_preview(
                    &self.lot_shape,
                    Some(world),
                    &self.view.camera,
                    &overlay,
                    &mut self.canvas,
                );
            }
        }
        if self.roof_view
            || (self.hud.controls.mode == Mode::Build
                && self.hud.build_state.tool == Some(BuildTool::Roof))
        {
            self.draw_roof_preview();
        }
        if photo {
            // The next frame presents in full: this one never reaches the
            // window.
            self.prev_lot_restore_dirty = None;
            self.prev_steady_key = None;
            self.present_damage = None;
            self.prev_dynamic_rects = cur_dynamic_rects;
            return;
        }
        if self.coop.is_active() {
            self.draw_coop_remote_indicators(viewport);
            self.draw_coop_buy_preview(viewport);
        }
        // In co-op the panel, and the Help it answers, are this player's
        // Sim's even when the lot's selection matches it now.
        let selected_override = self.panel_selected_override();
        self.log_debug_note_if_new();
        self.hud.set_clock_us(self.clock_us);
        self.sync_special_panel();
        // No portrait tip opens under a modal (checked again below for a
        // dialog this frame reads).
        self.drop_blocked_portrait_tip();
        let status = self.debug.then(|| self.status()).flatten();
        let world = self.lot.world();
        // A dialog the lot waits on is in the lot as the tick left it when
        // it was shown. Read it before the pie menu so a newly opened dialog
        // suppresses the pie's dark backdrop and head on the frame it closes
        // the menu.
        self.hud.sync_character_names(self.lot.character_names());
        match self.lot.asking() {
            Some(asking) => self.hud.read_dialog_with_character_names(
                &asking.world,
                &self.assets,
                &asking.character_names,
            ),
            None => self.hud.read_shown_dialogs(world, &self.assets),
        }
        if self.hud.has_dialog() {
            self.hud.cancel_portrait_tip();
        }
        // The pie menu shades the house viewport behind it (0x4a94ec →
        // 0x4ac8ff) and renders the Sim's 3D head tracking the pointer
        // (0x4a953e → 0x462290 → 0x462985) directly into the house viewport
        // before the 2D HUD draws, so oversized headwear is clipped only by
        // the house viewport (not the 201×201 face bitmap), the bottom control
        // strip hides anything below the viewport, and pie labels draw on top.
        if !self.hud.will_show_dialog(self.view.size) {
            self.hud.resize_menu(self.view.size);
            let pointer = self.hud.pointer();
            if let Some(menu) = &mut self.hud.menu {
                if let Some(backdrop) = menu.backdrop_at(milliseconds) {
                    crate::people::shade_pie_face_with_radius(
                        &mut self.canvas,
                        backdrop.center,
                        backdrop.radius,
                        viewport,
                    );
                }
                if let Some(center) = menu.main_center()
                    && !self.open_pack_mode
                {
                    let rendered = if let Some(pose) = menu.head_pose_at(pointer, milliseconds) {
                        self.people.head_in_viewport_pose(
                            world,
                            menu.person,
                            viewport,
                            center,
                            self.view.camera.zoom,
                            pose,
                        )
                    } else {
                        let look = menu.head_look(pointer);
                        self.people.head_in_viewport(
                            world,
                            menu.person,
                            viewport,
                            center,
                            self.view.camera.zoom,
                            look,
                        )
                    };
                    match rendered {
                        Ok((origin, head, depth)) => {
                            if head.width > 0 && head.height > 0 {
                                crate::people::composite_pie_head(
                                    &mut self.canvas,
                                    origin,
                                    &head,
                                    &depth,
                                    viewport,
                                );
                            }
                            menu.head_origin = origin;
                            menu.head = Some(head);
                            menu.head_depth = depth;
                        }
                        Err(e) => {
                            self.people
                                .note(vec![format!("the pie menu has no head: {e}")]);
                            menu.head_origin = [0, 0];
                            menu.head = None;
                            menu.head_depth.clear();
                        }
                    }
                }
            }
        }
        // The event owner's icon, a child of the lot view (0x4d0759): over
        // what the view drew (the lot, the pie's shade and head), under the
        // panel and the dialogs. It is drawn after this frame's dialog is
        // read, so an anchored one hides it on the frame it shows. Its
        // rectangle goes back to the cached lot on the next frame like a
        // person's.
        let event_icon = self.draw_event_icon();
        if let Some(rect) = event_icon {
            let drawn = [rect.x, rect.y, rect.x + rect.width, rect.y + rect.height];
            cur_dynamic_rects.push(drawn);
            cur_restore_full_rects.push(drawn);
        }
        // The picture-in-picture window, the view's other child (0x4d0976),
        // likewise: it is never drawn without a Special Effect showing it,
        // and its rectangle goes back to the cached lot when it goes.
        let pip = self.draw_pip();
        if let Some(rect) = pip {
            let drawn = [rect.x, rect.y, rect.x + rect.width, rect.y + rect.height];
            cur_dynamic_rects.push(drawn);
            cur_restore_full_rects.push(drawn);
        }
        let world = self.lot.world();
        let was_ui_animating = self.ui_animating_prev;
        let blink_changed = self.hud.sync_clock_blink(world, self.clock_us);
        self.hud.sync_character_names(self.lot.character_names());
        self.blink_dirty = false;
        if self.hud.controls.mode == Mode::Build && self.hud.controls.expanded {
            self.hud.layout_build(
                self.view.size,
                world,
                &self.assets,
                self.lot.can_undo(),
                self.lot.can_redo(),
            );
            self.hud.ensure_build_swatches(&mut self.assets);
        }
        // 0x53ab01..0x53ab2e: the Help Topics dialog holds the view, and
        // the Budget dialog holds the pause button (0x53a857, 0x4d3d98(1)).
        self.hud.controls.modal_pause = self.modal_reader_open();
        let external_modal = self.external_modal_active();
        self.hud.set_external_modal(external_modal);
        self.hud
            .set_emergency_override(self.lot.has_active_emergency());
        // A notice over the destination picker (a UI dialog, which takes
        // input before it) is drawn over the picker
        // ([`Game::draw_picker_notice`]); a simulation dialog under the
        // picker stays under it.
        self.hud.set_dialog_over_overlay(self.picker_notice_open());
        self.hud.draw_for_lot_at_with_selection(
            world,
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            &self.view,
            &self.pace,
            status.as_deref(),
            sell.as_ref(),
            self.clock_us,
            selected_override,
            &mut self.canvas,
        );
        // The queue just read gives its new icons their tooltips, once
        // (`0x4d2cfd` -> `0x4caaa3`, the label getter `0x41f167`).
        let (lot, assets) = (&self.lot, &self.assets);
        self.hud.sync_queue_tooltips(lot.world(), |action| {
            crate::menu::action_label(lot, assets, action)
        });
        self.ui_animating_prev = self.hud.is_ui_animating(self.clock_us);
        self.draw_tutorial_marker();
        self.draw_build_cost_label();
        self.draw_shop_dialog();
        self.draw_book_dialog();
        self.draw_phonebook_dialog();
        self.draw_destination_picker();
        self.draw_coop_hud();
        self.draw_picker_notice();
        self.draw_coop_lobby();
        self.draw_help_dialog();
        self.draw_budget_dialog();
        self.draw_edit_bio();
        // The help balloon closed by the selection's going.
        let sounds = self.hud.take_sounds();
        self.keep_sounds(sounds);
        let problems = self.hud.take_problems();
        self.people.note(problems);

        let steady_eligible = lot_hit == sims_render::CacheHit::Full
            && self.hud.controls.mode == Mode::Live
            && self.hud.controls.help.is_none()
            && !blink_changed
            && !was_ui_animating
            && !self.ui_animating_prev
            && !self.debug
            && !self.roof_view
            && self.terrain_hover_overlay.is_none()
            && self.water_hover_overlay.is_none()
            && self.build_preview_shape.is_none()
            && self.buy_cursor.is_none()
            && self.buy_selected.is_none()
            && !self.coop.is_active_or_starting()
            && !self.coop_lobby.is_open()
            && self.hud.menu.is_none()
            && self.hud.dialog().is_none()
            && !self.hud.has_ui_dialog()
            && !self.modal_reader_open()
            && self.lot.asking().is_none()
            && self.lot.asking_special_panel().is_none()
            && !self.hud.camera_strip_open()
            && !self.cheat_console_open()
            && !self.shop_dialog.is_open()
            && !self.book_dialog.is_open()
            && !self.phonebook_dialog.is_open()
            && self.destination_picker.is_none()
            && self.tutorial_marker.is_none()
            && pip.is_none()
            && sell.is_none();
        let cur_steady_key = if steady_eligible {
            let world = self.lot.world();
            Some(SteadyFrameKey {
                width: self.canvas.width,
                height: self.canvas.height,
                viewport,
                camera: self.view.camera,
                ticks: self.lot.ticks(),
                restore_generation: self.restore_generation,
                world_sound_rev: self.world_sound_rev,
                controls: self.hud.controls,
                selected: world.selected(),
                funds: world.budget.funds,
                paused: world.paused(),
                speed: world.speed(),
                return_speed: world.return_speed(),
                clock_nonzero: self.clock_us > 0,
                queue: self.hud.queue().clone(),
                hud_items: self.hud.items().to_vec(),
                event_icon,
            })
        } else {
            None
        };
        if cur_steady_key.is_some() && self.prev_steady_key == cur_steady_key {
            if let Some(dmg) = &mut self.present_damage {
                dmg.extend_from_slice(&self.prev_dynamic_rects);
                dmg.extend_from_slice(&cur_dynamic_rects);
                if dmg.len() > 32 {
                    self.present_damage = None;
                }
            }
        } else {
            self.present_damage = None;
        }
        let partial_restore_eligible = self.hud.controls.mode == Mode::Live
            && self.hud.controls.help.is_none()
            && !self.hud.has_visible_balloon()
            && !self.debug
            && !self.roof_view
            && self.terrain_hover_overlay.is_none()
            && self.water_hover_overlay.is_none()
            && self.build_preview_shape.is_none()
            && self.build_drag.is_none()
            && self.buy_cursor.is_none()
            && self.buy_selected.is_none()
            && !self.coop.is_active_or_starting()
            && !self.coop_lobby.is_open()
            && self.hud.menu.is_none()
            && self.hud.dialog().is_none()
            && !self.hud.has_ui_dialog()
            && !self.modal_reader_open()
            && self.lot.asking().is_none()
            && self.lot.asking_special_panel().is_none()
            && !self.hud.camera_strip_open()
            && !self.cheat_console_open()
            && !self.shop_dialog.is_open()
            && !self.book_dialog.is_open()
            && !self.phonebook_dialog.is_open()
            && self.destination_picker.is_none()
            && self.tutorial_marker.is_none()
            && sell.is_none();
        let hud_color_dirty = self.hud.take_last_color_dirty_rects();
        self.prev_lot_restore_dirty =
            if partial_restore_eligible && let Some(color_only) = hud_color_dirty {
                Some(LotRestoreDirty {
                    full: cur_restore_full_rects,
                    color_only,
                })
            } else {
                None
            };
        self.prev_dynamic_rects = cur_dynamic_rects;
        self.prev_steady_key = cur_steady_key;
    }

    /// The canvas last drawn.
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// The Character Detail new person models take, as the last
    /// [`Game::render`] left it.
    pub fn character_detail(&self) -> sims_people::tint::MeshDetail {
        self.people.character_detail()
    }

    /// The detail `person`'s meshes are at, or None before their model is
    /// loaded. Each person keeps their own (`0x5a1a1c`/`0x5a1a8f`): an
    /// untinted model keeps the detail it was built at.
    pub fn mesh_detail(&self, person: u16) -> Option<sims_people::tint::MeshDetail> {
        self.people.mesh_detail(person)
    }

    /// Where each person the last [`Game::render`] drew draws what they
    /// hold: their attach points ([`sims_render::PersonAttach`]), as the
    /// held pass took them. Empty in open-pack mode, whose sprite Sims have
    /// no hands.
    pub fn held_attach(&self) -> BTreeMap<u16, sims_render::PersonAttach> {
        if self.open_pack_mode {
            return BTreeMap::new();
        }
        self.people.held_attach(&self.drawn_camera)
    }

    /// Passes the house view's screen-centre pick (`0x4a7b58` over the active
    /// house viewport [`Game::house_viewport_size`], at the original's origin
    /// column `camera.origin[0] + pick::ORIGIN_COLUMN`, cut to a tile via
    /// `0x433067`) into the simulation.
    pub(super) fn sync_view_centre(&mut self) {
        if self.coop.is_active() {
            return;
        }
        let (w, h) = self.house_viewport_size();
        let mut camera = self.view.camera;
        camera.origin[0] = camera.origin[0].saturating_add(pick::ORIGIN_COLUMN);
        let centre =
            sims_render::screen_centre_pick(&self.lot_shape, &camera, [w as i32, h as i32])
                .map(|[x, y]| [(x >> 4) as i8, (y >> 4) as i8]);
        self.lot.set_view_centre(centre);
    }

    /// Passes the house view's rotation and screen-centre pick into the
    /// simulation.
    pub(super) fn sync_view(&mut self) {
        if self.coop.is_active() {
            return;
        }
        self.lot.set_view_rotation(self.view.camera.rotation);
        self.sync_view_centre();
    }

    /// Passes the camera's zoom into simulator global 2
    /// ([`Lot::set_zoom_global`]): 1 for far, 2 for medium and 3 for near
    /// ([`sims_render::Zoom::level`], the original's `[0x6f00d8]`, whose
    /// tiles are `16 << zoom` wide). The original's zoom setter `0x4a7b92`
    /// signals it (`0xf9`, `0x4a7db0` → `0x46d2e9`) when the zoom changes,
    /// and the house load calls the setter forced (`0x4a8610`), so global 2
    /// is written at every load even when the zoom is the same. Callers do
    /// the same: `Game::move_camera` after a zoom that changed, each
    /// house opening and [`Game::restore`]. A caller that sets
    /// `view.camera` itself calls it after, as a load would.
    ///
    /// In co-op the global does not follow the camera: each player has a
    /// camera but the simulation has one global, and a local zoom must not
    /// change the shared world (no command carries it). A session starts
    /// with it at 1 (`Game::zoom_global_for_coop`), and when the session
    /// ends or fails to start the global follows the camera again.
    pub fn sync_zoom_global(&mut self) {
        if self.coop.is_active_or_starting() {
            return;
        }
        self.lot
            .set_zoom_global(self.view.camera.zoom.level() as i16);
    }

    /// Sets global 2 to 1, the far zoom every house opens at and so the
    /// value each house opening writes, before a co-op session starts. A
    /// peer that joins at tick zero takes no snapshot and runs its own
    /// world, so the global cannot be the host's or the peer's camera zoom:
    /// both start from the value a freshly opened lot has.
    ///
    /// A start refused because a session is already running or starting
    /// writes nothing: that session's world is shared.
    pub(super) fn zoom_global_for_coop(&mut self) {
        if self.coop.is_active_or_starting() {
            return;
        }
        self.lot
            .set_zoom_global(sims_render::Zoom::Far.level() as i16);
    }
}

/// The Options panel's Terrain Detail as the grass's ([`sims_render::TerrainDetail`]):
/// `0x4e6025` passes 0, 1 and 2 through to `0x4c4243`, `0x4c425a` and
/// `0x4c4271`.
pub(crate) fn terrain_detail(level: sims_ui::command::DetailLevel) -> sims_render::TerrainDetail {
    use sims_render::TerrainDetail;
    use sims_ui::command::DetailLevel;
    match level {
        DetailLevel::Low => TerrainDetail::Low,
        DetailLevel::Med => TerrainDetail::Medium,
        DetailLevel::High => TerrainDetail::High,
    }
}
