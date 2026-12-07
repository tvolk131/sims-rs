//! Window size, moving and dragging the camera, and centring the view.

use super::*;

impl Game {
    /// Resizes the canvas to `size` of the original's pixels.
    pub fn resize(&mut self, size: [i32; 2]) -> bool {
        if size == self.view.size {
            return false;
        }
        self.camera_pan = None;
        self.view.resize(size);
        self.sync_view_centre();
        self.hud.resize_menu(size);
        self.hud.relayout_dialog(size);
        self.hud.layout_camera_strip(size);
        let sell = self.buy_sell_info();
        self.hud.relayout_panel(
            size,
            self.lot.world(),
            self.lot.residential(),
            self.lot.lot_zoning(),
            self.lot_visibility(),
            &self.assets,
            sell.as_ref(),
        );
        if self.hud.controls.mode == Mode::Build {
            self.layout_build();
        }
        true
    }

    /// Moves the camera. The view's rotation and screen-centre pick are the
    /// lot's inputs too ([`Lot::set_view_rotation`], [`Lot::set_view_centre`]),
    /// synced only when the picker's camera geometry actually changes so
    /// no-op or wall-mode commands preserve a restored pick. Going up a
    /// floor does nothing while the upper floor cannot be shown
    /// ([`Game::floor_up_enabled`]): the original's panel puts the view
    /// back on the ground floor at its next update (`0x53ad12..0x53ad31`).
    pub fn apply(&mut self, command: Move) -> bool {
        if self.travel_splash.is_some() {
            return false;
        }
        if command == Move::LevelUp && !self.floor_up_enabled() {
            return false;
        }
        // Scrolling, by the arrow keys (0x4d4f4c..0x4d4f62) or the
        // pointer (0x4d4e57..0x4d4e70), ends the follow (0x51ea7a).
        if matches!(command, Move::Scroll(_)) {
            self.set_followed(None);
        }
        self.move_camera(command)
    }

    /// [`Game::apply`] without the follow's end, for an edge scroll that
    /// is already under way.
    pub(in crate::game) fn move_camera(&mut self, command: Move) -> bool {
        let cancelled_pan = self.camera_pan.take().is_some();
        let cleared_roof = matches!(command, Move::Walls(_)) && self.roof_view;
        if cleared_roof {
            self.roof_view = false;
            self.hud.set_roof_view(false);
        }
        let before = self.view.camera;
        let (w, h) = self.house_viewport_size();
        let viewport = [w as i32, h as i32];
        let moved = match command {
            Move::ZoomIn | Move::ZoomOut | Move::Rotate(_) if self.lot_shape.size > 0 => {
                let changed = native_zoom_or_rotate(
                    &self.lot_shape,
                    &mut self.view.camera,
                    viewport,
                    command,
                );
                self.view.bound();
                changed || self.view.camera != before
            }
            // `0x4a7777` (a point to the middle) clamps its target to the
            // scroll limits (`0x4a9fa9`) and `0x4a81cc` aligns its x.
            Move::Centre(at) if self.lot_shape.size > 0 => {
                let goal = centred_origin(&self.lot_shape, &self.view.camera, at, viewport);
                self.view.set_origin(goal)
            }
            // The arrow keys (`0x4a7888`), the edge scroll (`0x4d5160`) and
            // the drag all end in `0x4a81cc`, which keeps the origin inside
            // the lot's scroll limits (`0x4a9fa9`): a scroll stops at the
            // lot's edge and owes nothing on the way back.
            Move::Scroll(_) if self.lot_shape.size > 0 => {
                self.view.apply_in(command, viewport, pick::ORIGIN_COLUMN);
                let limits = scroll_limits(&self.lot_shape, &self.view.camera, viewport);
                self.view.clamp_origin(limits, pick::ORIGIN_COLUMN);
                self.view.camera != before
            }
            _ => self.view.apply_in(command, viewport, pick::ORIGIN_COLUMN),
        };
        let after = self.view.camera;
        if after.rotation != before.rotation && self.coop.is_active() {
            let _ = self.coop.submit_command(NetCommand::SetCameraRotation {
                rotation: CameraRotation::new(after.rotation),
            });
        }
        if cancelled_pan
            || after.origin != before.origin
            || after.zoom != before.zoom
            || after.rotation != before.rotation
            || after.level != before.level
        {
            self.sync_view();
        }
        // `0x4a7b92` returns early on the same zoom, unforced; a zoom that
        // changes signals global 2 (`0xf9`).
        if after.zoom != before.zoom {
            self.sync_zoom_global();
        }
        // A zoom that changes (`0xf9`, `0x4a86e0` -> the tool's `+0x70`)
        // and a rotation (`0x84`, `0x4a7fc6` -> `0x4a83c4` -> `+0x74`) both
        // reach the Buy tool's `0x487241`, which sets a held object's grab
        // offset to (0, 0): from then on it follows the pointer by its
        // anchor tile.
        if (after.zoom != before.zoom || after.rotation != before.rotation)
            && self.buy_cursor.is_some()
        {
            self.buy_grab_offset = [0, 0];
        }
        if after.rotation != before.rotation {
            // 0x4a7f20 -> 0x4a7f9b: rotating the house view refreshes every
            // visible person's animator at the lot's tick count (`0x4b1bda`).
            let _ = self.refresh_visible_people_for_view();
        }
        moved || cleared_roof
    }

    /// Whether the pointer is over the panel at `point`, for hover, the Buy
    /// cursor and the camera. An open help balloon over the lot does not
    /// count: its mouse move (`0x5dd948`) goes on to the lot view, whose
    /// tool follows the pointer there (`0x4d2044`), as its presses do
    /// ([`Hud::covers`](crate::hud::Hud::covers)).
    pub fn over_panel(&self, point: [i32; 2]) -> bool {
        self.travel_splash.is_some()
            || self.coop_lobby.is_open()
            || self.coop_overlay_buttons.contains(point)
            || self.has_dialog()
            || self.hud.covers(point)
    }

    /// Whether `point` lies inside the canvas (`[0..width, 0..height)`).
    pub(in crate::game) fn in_view(&self, point: [i32; 2]) -> bool {
        point[0] >= 0
            && point[1] >= 0
            && point[0] < self.view.size[0]
            && point[1] < self.view.size[1]
    }

    /// Whether the last drawn frame's hit buffers (`drawn_camera`, `lot_depth`,
    /// `people_ids`, and `canvas` object IDs) are stale relative to the live
    /// camera, wall mode, viewport size, or restore generation until the next
    /// draw.
    pub(in crate::game) fn pick_buffers_stale(&self) -> bool {
        self.drawn_restore_generation != self.restore_generation
            || self.drawn_camera.origin != self.view.camera.origin
            || self.drawn_camera.zoom != self.view.camera.zoom
            || self.drawn_camera.rotation != self.view.camera.rotation
            || self.drawn_camera.level != self.view.camera.level
            || self.drawn_camera.walls != self.view.camera.walls
            || self.canvas.width != self.view.size[0].max(1) as usize
            || self.canvas.height != self.view.size[1].max(1) as usize
    }

    /// Whether a left-click lot pick (`under()`) must wait for the next draw:
    /// true after a restore (old IDs belong to a replaced world), a wall-mode
    /// or canvas-size change, or a right-drag pan whose final frame has not yet
    /// been drawn. Ordinary clicks during smooth pan / portrait-centre still
    /// pick from `drawn_camera` (what is currently visible on screen).
    pub(super) fn press_pick_buffers_stale(&self) -> bool {
        self.drag_pan_unrendered
            || self.drawn_restore_generation != self.restore_generation
            || self.drawn_camera.walls != self.view.camera.walls
            || self.canvas.width != self.view.size[0].max(1) as usize
            || self.canvas.height != self.view.size[1].max(1) as usize
    }

    /// Current live camera origin in canvas pixels.
    pub fn camera_origin(&self) -> [i32; 2] {
        self.view.camera.origin
    }

    /// Whether a right-click camera drag is currently active.
    pub fn camera_dragging(&self) -> bool {
        self.camera_dragging
    }

    /// Whether the lot is in a state that permits starting or continuing a
    /// right-click camera drag (no modal dialog, shop, co-op lobby, shell
    /// overlay, cheat console, open pie menu, or active left-button capture).
    pub fn can_camera_drag(&self) -> bool {
        self.travel_splash.is_none()
            && !self.has_dialog()
            && !self.shop_dialog.is_open()
            && !self.coop_lobby.is_open()
            && !self.shell_modal
            && !self.cheat_console_open()
            && self.hud.menu.is_none()
            && self.buy_dragging.is_none()
            && self.build_drag.is_none()
            && !self.hud.has_pointer_capture()
            && !self.coop_overlay_buttons.has_capture()
    }

    /// Sets whether a right-click camera drag is active in the host window.
    ///
    /// Starting a drag clears `self.pointer`, live-mode hover listings
    /// (`reached`/`listed`), edge scrolling, cutaway tool pointer, transient
    /// Build hover overlays/cursor, and transient HUD hover — without
    /// dismissing open help balloons or hiding or cancelling open pie menus or
    /// held Buy/Build items — so panning never picks, highlights, or lists
    /// objects sliding under the drag-start pixel. Ending a drag clears the
    /// flag; the host should follow with [`Game::hover`] or [`Game::leave`] at
    /// the release position.
    pub fn set_camera_dragging(&mut self, dragging: bool) -> bool {
        if dragging && self.travel_splash.is_some() {
            return false;
        }
        if self.camera_dragging == dragging {
            return false;
        }
        let pointed_before = self.pointed();
        self.camera_dragging = dragging;
        if !dragging {
            if self.pick_buffers_stale() {
                self.drag_pan_unrendered = true;
            }
            return self.pointed() != pointed_before;
        }
        let had_coop_overlay_hover = self
            .pointer
            .is_some_and(|p| self.coop_overlay_buttons.contains(p));
        self.pointer = None;
        self.reached = None;
        self.listed = None;
        self.highlighted = None;
        self.end_edge_scroll();
        let hud_changed = self.hud.clear_hover();
        let build_changed = self.hud.controls.mode == Mode::Build
            && self.build_drag.is_none()
            && self.hide_build_cursor();
        let had_cutaway_pointer = self.view.camera.focus.pointer.take().is_some()
            && (self.view.camera.walls == Walls::Cutaway
                || self.drawn_camera.walls == Walls::Cutaway);
        hud_changed
            || build_changed
            || had_coop_overlay_hover
            || had_cutaway_pointer
            || self.pointed() != pointed_before
    }
}

impl Game {
    /// Centres the view on the object `id` as 0x434ced does with 1, but
    /// at once: the original slides the view there over a while
    /// (0x4c9a27, the time at 0x6c7788), which is left out.
    ///
    /// Nothing happens unless object data word 34 is 0 and word 29 is not
    /// negative. For a multi-tile object, `0x4071a3` walks the group from
    /// its lead tile through `next_parts` and averages the parts' `x` and
    /// `y` positions before rotating and projecting. The original's house
    /// view sits above the 100-pixel live-mode strip
    /// (`0x49ae5e` → `0x5cf1b6`, `0x4b136b`), so its middle is
    /// `[width / 2, height / 2]` over [`Game::house_viewport_size`] (full
    /// canvas while the strip is collapsed, `height - 100` while expanded).
    /// A person on the floor shown is
    /// centred a little above its feet: its screen point on the lot's
    /// terrain ([`sound::object_point_on_lot`]) raised by half of 2 √6
    /// times 2.0 times 2 to the power of the zoom plus one, cut to a whole
    /// number (19, 39 and 78 pixels from far to near), comes to the house
    /// view's middle (0x4a7777). Anything else, or a person on another
    /// floor, shows its floor (0x4a80c7) and, unless it stands off the
    /// lot's rotated tile bounds (0x4a7af0), its screen point on that
    /// floor comes to the middle (0x4a7996). Both paths then clamp the
    /// origin to the scroll limits (0x4a9fa9) and align its x coordinate
    /// with `(x + 1) & !3` (0x4a81cc).
    pub fn centre_on(&mut self, id: u16) {
        self.centre_on_with_pan(id, false);
    }

    pub(in crate::game) fn centre_on_with_pan(&mut self, id: u16, smooth: bool) {
        let world = self.lot.world();
        let Some(object) = world.objects.get(&id) else {
            return;
        };
        let word = |i: usize| object.data.get(i).copied().unwrap_or(0);
        if word(34) != 0 || word(29) < 0 {
            return;
        }
        let is_person = object.person.is_some();
        let Some(position) = centre_position(world, id) else {
            return;
        };
        let level = position[2];
        let (w, h) = self.house_viewport_size();
        let view_size = [w as i32, h as i32];
        if is_person && level == self.view.camera.level {
            let mut at = lot_point(&self.view.camera, &self.lot_shape, position);
            at[1] -= person_rise(self.view.camera.zoom.level());
            self.centre_screen_point_with_pan(at, view_size, smooth);
            return;
        }
        self.centre_position_with_pan(position, smooth);
    }

    /// Shows `position`'s floor (0x4a80c7) and, unless it stands off the
    /// lot's rotated tile bounds (0x4a7af0), brings its screen point on
    /// that floor to the middle (0x4a7996).
    pub(in crate::game) fn centre_position_with_pan(&mut self, position: [i32; 3], smooth: bool) {
        let level = position[2];
        let (w, h) = self.house_viewport_size();
        let view_size = [w as i32, h as i32];
        if self.view.apply(Move::Floor(level)) {
            self.sync_view();
        }
        if !self.on_lot(position) {
            return;
        }
        let at = lot_point(&self.view.camera, &self.lot_shape, position);
        self.centre_screen_point_with_pan(at, view_size, smooth);
    }

    /// The active 3D house viewport size (`0x49ae5e`, `0x4f4b43`, `0x4d363b`,
    /// `0x53b2eb` → `0x4b136b` → `0x49b0bf` → `0x5cf1b6`): full canvas
    /// `(width, height)` while the bottom strip is closed, and
    /// `(width, height - STRIP)` (`height - 150 + 50` from the shared
    /// 150-pixel panel container at `0x4f4b43`) while the strip is open in
    /// Live, Build, Buy, or Options mode.
    pub fn house_viewport_size(&self) -> (u32, u32) {
        viewport_for_controls(self.view.size, &self.hud.controls)
    }

    /// Whether `position` lies on the active lot's rotated tile bounds
    /// (`0x4a7af0`: rotated fine position shifted right by 4, narrowed to
    /// signed bytes, checked against `lot + 0x70..+0x7c`).
    pub(in crate::game) fn on_lot(&self, position: [i32; 3]) -> bool {
        if self.lot_shape.size == 0 {
            return false;
        }
        let rotated = sound::rotate_object_fine(&self.view.camera, [position[0], position[1]]);
        let tx = i32::from((rotated[0] >> 4) as i8);
        let ty = i32::from((rotated[1] >> 4) as i8);
        let b = sound::lot_bounds(&self.lot_shape, &self.view.camera);
        tx >= b[0] && tx <= b[1] && ty >= b[2] && ty <= b[3]
    }

    /// Moves the camera origin so screen point `at` comes to the middle
    /// of `view_size`, clamped to the original's scroll limits
    /// (`0x4a9fa9`) and x-aligned via `(x + 1) & !3` (`0x4a81cc`).
    ///
    /// `sims-render` draws walls and floors at `camera.origin[0]` and
    /// objects/people at `camera.origin[0] + 1`, whereas the original
    /// draws walls and floors one column left of `DAT_006f00d0`
    /// (`0x4ac14b`, `0x4ac25d`) and objects/people at it. So `0x4a9fa9`
    /// and `0x4a81cc` compute the original's `origin_x`, and we store
    /// `origin_x - pick::ORIGIN_COLUMN` so both walls and objects land on
    /// the original's exact screen columns.
    pub(in crate::game) fn centre_screen_point_with_pan(
        &mut self,
        at: [i32; 2],
        view_size: [i32; 2],
        smooth: bool,
    ) {
        let origin = self.view.camera.origin;
        let goal = centred_origin(&self.lot_shape, &self.view.camera, at, view_size);
        if smooth && origin != goal {
            if self.camera_pan.is_some_and(|pan| pan.target_origin == goal) {
                return;
            }
            self.camera_pan = Some(CameraPan {
                start_origin: origin,
                target_origin: goal,
                start_us: self.clock_us,
                duration_us: CAMERA_PAN_DURATION_US,
            });
            self.camera_pan_moved = true;
            return;
        }
        self.camera_pan = None;
        if self.view.set_origin(goal) {
            self.sync_view();
        }
    }
}
