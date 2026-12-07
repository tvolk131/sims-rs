//! Drawing the HUD.

use super::*;

impl Hud {
    /// Draws the panel over the lot in `canvas`, from `world` as it is
    /// now (reading the highlighted speed button directly from `world` via
    /// [`hud::speed_for`]), `residential` (`sims_vm::Lot::residential`),
    /// and `status` (a line across the top) if there is one; the dialog is
    /// the one [`Hud::read_dialog`] last read. The catalog pictures the
    /// queue shows are read from `assets` the first time each type shows.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        world: &World,
        residential: bool,
        assets: &Assets,
        view: &View,
        pace: &Pace,
        status: Option<&str>,
        canvas: &mut Canvas,
    ) {
        self.draw_for_lot(
            world,
            residential,
            options::LotVisibility::from_residential(residential),
            assets,
            view,
            pace,
            status,
            None,
            canvas,
        );
    }

    /// Like [`Hud::draw`], using exact per-lot [`options::LotVisibility`]
    /// (`0x4f2490..0x4f24e7`, `0x5177aa..0x517833`) and optionally showing the
    /// Buy Mode Hand Tool sell prompt (`0x487d7a` → `0x4cf90b` → `0x50a343`)
    /// when `sell` is `Some`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_for_lot(
        &mut self,
        world: &World,
        residential: bool,
        visibility: options::LotVisibility,
        assets: &Assets,
        view: &View,
        pace: &Pace,
        status: Option<&str>,
        sell: Option<&SellInfo>,
        canvas: &mut Canvas,
    ) {
        self.draw_for_lot_at(
            world,
            residential,
            visibility,
            assets,
            view,
            pace,
            status,
            sell,
            0,
            canvas,
        );
    }

    /// Like [`Hud::draw_for_lot`], advancing temporal UI animations
    /// (`BalloonFadeState`, `DialogFadeState`, `QueueSlideState`) at
    /// presentation clock `clock_us`. When `clock_us == 0`, all animations
    /// snap instantaneously so headless and static pixel-ratchet frames remain
    /// 100% bit-exact.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_for_lot_at(
        &mut self,
        world: &World,
        residential: bool,
        visibility: options::LotVisibility,
        assets: &Assets,
        view: &View,
        pace: &Pace,
        status: Option<&str>,
        sell: Option<&SellInfo>,
        clock_us: u64,
        canvas: &mut Canvas,
    ) {
        self.draw_for_lot_at_with_selection(
            world,
            residential,
            Some(if residential { 1 } else { 2 }),
            visibility,
            assets,
            view,
            pace,
            status,
            sell,
            clock_us,
            None,
            canvas,
        );
    }

    /// Like [`Hud::draw_for_lot_at`], optionally overriding the HUD's displayed
    /// selected Sim (`selected_override`: `Some(local_sel)`) in co-op mode
    /// without cloning `world` and passing exact neighborhood `lot_zoning`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_for_lot_at_with_selection(
        &mut self,
        world: &World,
        residential: bool,
        lot_zoning: Option<i32>,
        visibility: options::LotVisibility,
        assets: &Assets,
        view: &View,
        _pace: &Pace,
        status: Option<&str>,
        sell: Option<&SellInfo>,
        clock_us: u64,
        selected_override: Option<Option<u16>>,
        canvas: &mut Canvas,
    ) {
        self.last_color_dirty_rects = None;
        self.last_clock_us = clock_us;
        let now_ms = (clock_us / 1_000) as u32;
        let camera = &view.camera;
        self.controls.camera = hud::CameraState {
            floor: u8::try_from(camera.level).unwrap_or(1),
            floor_up: floor_up_enabled(self.controls.mode, world),
            walls: match camera.walls {
                Walls::Up => UiWalls::Up,
                Walls::Cutaway => UiWalls::Cutaway,
                Walls::Down => UiWalls::Down,
            },
            roof: self.roof_view,
            zoom_in: camera.zoom != Zoom::Near,
            zoom_out: camera.zoom != Zoom::Far,
        };
        self.controls.speed = hud::speed_for(world);
        // The panel's personality rows read the game's language byte
        // (`[[0x6e48bc]+0x64]`, `0x5213aa`) through `Controls::language`.
        self.controls.language = self.language;
        // The panel follows the selection first, so that the snapshot
        // reads what the open panel needs. While `cGZWinMgr::DoModal`
        // (`0x5dab4b`) holds `0x4ce390` -> `0x51ce79`, retain the last applied
        // live snapshot so a background selection change does not rebind or
        // dismiss an open balloon until the live-panel update resumes.
        let do_modal = self.do_modal_held();
        let live_household = self.household(world, residential, selected_override);
        let snapshot = if do_modal {
            self.step_needs_trend(world, &live_household, clock_us, true);
            self.held_live_snapshot(world, |hud| hud.for_panel(live_household, world))
        } else {
            self.drawn_selection = selected_override;
            if self.controls.follow(Selected::of(&live_household)) {
                self.play(WHOOSH);
            }
            // 0x51d3f9..0x51d412: rejecting House on a non-residential lot stores
            // panel 0 (`None`) so a reused HUD does not reopen House on a later
            // residential lot.
            if !residential && self.controls.panel == Some(UiPanel::House) {
                self.controls.panel = None;
                if self.controls.help.take().is_some() {
                    self.play(WHOOSH);
                }
            }
            self.step_needs_trend(world, &live_household, clock_us, false);
            if self.controls.expanded && residential && self.controls.panel == Some(UiPanel::House)
            {
                self.kinds.learn(world, assets.index(), assets.catalog());
            }
            if self.controls.expanded && self.controls.panel == Some(UiPanel::Gifts) {
                self.ensure_buy_catalog(assets);
            }
            // The pause button shows global 17, which the game's pause sets.
            let snapshot = self.for_panel(live_household, world);
            hud::clamp_pages(&mut self.controls, &snapshot, view.size);
            if self.controls.expanded && self.controls.panel == Some(UiPanel::Gifts) {
                for entry in &snapshot.inventory {
                    let _ = self
                        .thumbnails
                        .read(assets.index(), assets.catalog(), entry.guid);
                }
            }
            self.open_portrait_tip(&snapshot, clock_us);
            self.controls.funds = self.funds_flash.step(snapshot.funds, clock_us);
            let relation_slot_missing = matches!(
                self.controls.help,
                Some(Help::Relation(slot))
                    if hud::visible_relations(&snapshot, &self.controls, view.size)
                        .2
                        .get(usize::from(slot))
                        .is_none()
            );
            if let Some(help) = self.controls.help
                && (!hud::help_stays_open(help, &snapshot, self.controls.panel)
                    || relation_slot_missing)
            {
                self.controls.help = None;
                self.job_help = None;
                self.close_balloon_fade();
                self.play(WHOOSH);
            }
            self.last_live_snapshot = Some(snapshot.clone());
            self.last_live_snapshot_has_fame = self.controls.panel == Some(UiPanel::Job);
            snapshot
        };
        self.items = hud::layout_with_options_lot(
            view.size,
            &snapshot,
            &self.controls,
            &self.options_texts,
            visibility,
            Some(&self.art),
        );
        self.pin_job_help();
        if do_modal {
            self.pin_modal_held_relation();
        } else {
            self.modal_held_relation = self.items.iter().find_map(|item| match &item.kind {
                hud::Kind::RelationHelp { relation, .. } => Some(relation.clone()),
                _ => None,
            });
        }
        hud::fit(&mut self.items, &self.art, &self.texts, &self.faces);
        self.sync_options_extra_button_rects(view.size);
        // A job panel that blinks starts its timer the frame it is first laid
        // out, not at the next clock sync.
        if clock_us > 0
            && self.performance_blink.since.is_none()
            && self.items.iter().any(|i| hud::performance_blinks(&i.kind))
        {
            self.performance_blink.since = Some(clock_us);
        }
        // `0x4d2a4a..0x4d2aae`: every action of the selected Sim's queue
        // with no icon of its action number gets one (`0x4d2cfd`), which
        // plays `UI_queued` (`0x4d2d9c`). The icons are matched by number
        // alone, so a newly selected Sim's actions get theirs too. The
        // queue shows only in Live Mode, so an action queued while it is
        // hidden (a co-op pick that commits in Options) sounds when its
        // icon first shows.
        self.queue = Queue::read(world, snapshot.selected);
        if self.controls.mode == Mode::Live {
            let shown: BTreeSet<i32> = self.queue.icons.iter().map(|i| i.uid).collect();
            let new_icons = shown.difference(&self.queue_shown).count();
            for _ in 0..new_icons {
                self.play(QUEUED);
            }
            self.queue_shown = shown;
        }
        if clock_us > 0 {
            let origin = self.pending_queue_origin.and_then(|(person, pos, ts)| {
                if person == self.queue.person && clock_us.saturating_sub(ts) <= 2_000_000 {
                    Some(pos)
                } else {
                    None
                }
            });
            let has_new_icon = self
                .queue
                .icons
                .iter()
                .any(|icon| self.queue_slide.position(icon.uid, now_ms).is_none());
            self.queue_slide.sync(&self.queue, origin, now_ms);
            if has_new_icon || origin.is_none() {
                self.pending_queue_origin = None;
            }
            self.queue_slide.apply_to(&mut self.queue, now_ms);
        } else {
            self.pending_queue_origin = None;
            self.queue_slide.sync(&self.queue, None, 0);
        }
        self.pressed.keep(&self.queue);
        let queue_objects: Vec<u32> = self.queue.objects().collect();
        for guid in queue_objects {
            // A type whose picture fails is kept as the error left it
            // (`Thumbnails::read`), and not read again.
            if let Err(e) = self.thumbnails.read(assets.index(), assets.catalog(), guid) {
                self.problems
                    .push(format!("the catalog picture of type 0x{guid:08X}: {e}"));
            }
        }
        let balloon_objects: Vec<u32> = hud::balloon_objects(&self.items).collect();
        for guid in balloon_objects {
            if let Err(e) = self
                .thumbnails
                .read_balloon(assets.index(), assets.catalog(), guid)
            {
                self.problems
                    .push(format!("the balloon picture of type 0x{guid:08X}: {e}"));
            }
        }
        let (width, height) = (
            u32::try_from(canvas.width).unwrap_or(u32::MAX),
            u32::try_from(canvas.height).unwrap_or(u32::MAX),
        );
        let mut frame =
            match Frame::from_packed_tracked(width, height, std::mem::take(&mut canvas.color)) {
                Ok(frame) => frame,
                Err(pixels) => {
                    canvas.color = pixels;
                    return;
                }
            };
        let current_balloon = self.items.iter().find_map(FadingBalloon::of);
        if clock_us == 0 {
            if let Some(b) = current_balloon {
                self.balloon_fade = BalloonFadeState::visible();
                self.last_balloon = Some(b);
            } else {
                self.balloon_fade = BalloonFadeState::new();
                self.last_balloon = None;
            }
            hud::draw_with_thumbnails(
                &mut frame,
                &self.art,
                &self.faces,
                Some(&self.thumbnails),
                &self.items,
                &self.controls,
            );
        } else {
            // A balloon of the other kind does not take over this one's
            // ramp: an Options balloon is the Options panel's child and goes
            // with it (out of Options, or with the panel collapsed), and a
            // new kind starts its own fade.
            let kind_changed = self.last_balloon.as_ref().is_some_and(|last| {
                current_balloon.as_ref().map_or(
                    last.is_options()
                        && (self.controls.mode != Mode::Options || !self.controls.expanded),
                    |b| b.is_options() != last.is_options(),
                )
            });
            if kind_changed {
                self.balloon_fade = BalloonFadeState::new();
                self.last_balloon = None;
            }
            if let Some(b) = &current_balloon {
                self.last_balloon = Some(b.clone());
                if !self.balloon_fade.is_open() {
                    self.balloon_fade.open(now_ms);
                }
            } else if self.balloon_fade.is_open() {
                self.balloon_fade.close(now_ms);
            }
            let animate_balloon = self.balloon_fade.is_animating(now_ms)
                || (current_balloon.is_none() && self.balloon_fade.is_visible(now_ms));
            if animate_balloon {
                let non_balloons: Vec<Item> = self
                    .items
                    .iter()
                    .filter(|item| FadingBalloon::of(item).is_none())
                    .cloned()
                    .collect();
                hud::draw_with_thumbnails(
                    &mut frame,
                    &self.art,
                    &self.faces,
                    Some(&self.thumbnails),
                    &non_balloons,
                    &self.controls,
                );
                if let Some(balloon) = current_balloon.as_ref().or(self.last_balloon.as_ref()) {
                    if self.controls.options.graphics.interface_effects {
                        let alpha = self.balloon_fade.alpha(now_ms);
                        balloon.draw(&mut frame, &self.art, &self.thumbnails, 0, alpha);
                    } else {
                        let dy = self
                            .balloon_fade
                            .slide_offset_y(now_ms, balloon.rect().height);
                        balloon.draw(&mut frame, &self.art, &self.thumbnails, dy, 255);
                    }
                }
            } else {
                if !self.balloon_fade.is_visible(now_ms) {
                    self.last_balloon = None;
                }
                hud::draw_with_thumbnails(
                    &mut frame,
                    &self.art,
                    &self.faces,
                    Some(&self.thumbnails),
                    &self.items,
                    &self.controls,
                );
            }
        }
        if let Some(rect) = self.saves_button_rect {
            self.draw_options_strip_button(&mut frame, rect, "Saves", self.pressed_saves_button);
        }
        if let Some(rect) = self.coop_button_rect {
            self.draw_options_strip_button(&mut frame, rect, "Co-op", self.pressed_coop_button);
        }
        let dispose_active = matches!(self.controls.mode, Mode::Buy | Mode::Build)
            && self.controls.expanded
            && sell.is_some();
        let dispose_slide_offset = if self.controls.options.graphics.interface_effects {
            self.dispose_slide
                .offset_y(dispose_active, clock_us, hud::STRIP)
        } else {
            // `0x50a7b2..0x50a7df`: Interface Effects off snaps immediately.
            self.dispose_slide.snap(dispose_active);
            0
        };
        if self.controls.mode == Mode::Buy && self.controls.expanded {
            self.layout_buy_for_lot(view.size, world, lot_zoning, assets, sell);
            let mut guids: Vec<u32> = self
                .buy_layout
                .widgets
                .iter()
                .filter_map(|w| match w.kind {
                    BuyWidgetKind::Slot { guid, .. } => Some(guid),
                    BuyWidgetKind::Button { .. } => None,
                })
                .collect();
            if let Some(card) = &self.buy_layout.popup {
                guids.push(card.guid);
            }
            if let Some(prompt) = &self.buy_layout.sell_prompt {
                guids.push(prompt.guid);
                // The sell popup draws the definition's preview graphic
                // (`0x50cd37` -> `0x4e52e4`), read here so it does not
                // wait on a dialog having shown the object; graphic 0's
                // balloon picture is its fallback.
                let _ = self.thumbnails.read_dialog_preview(
                    assets.index(),
                    assets.catalog(),
                    prompt.guid,
                );
                let _ = self
                    .thumbnails
                    .read_balloon(assets.index(), assets.catalog(), prompt.guid);
            }
            for guid in guids {
                let _ = self.thumbnails.read(assets.index(), assets.catalog(), guid);
            }
            buy::draw_with_slide(
                &mut frame,
                &self.art,
                &self.thumbnails,
                &self.buy_layout,
                self.controls.pointer,
                dispose_slide_offset,
            );
        } else {
            self.buy_layout = BuyLayout::default();
        }
        let mut build_card_drawn = false;
        if self.controls.mode == Mode::Build && self.controls.expanded {
            if let Some(info) = sell {
                let prompt = buy::layout_dispose_popup(view.size, &self.sell_labels, info);
                // The preview graphic, as in Buy mode (`0x50cd37`).
                let _ = self.thumbnails.read_dialog_preview(
                    assets.index(),
                    assets.catalog(),
                    prompt.guid,
                );
                let _ = self
                    .thumbnails
                    .read_balloon(assets.index(), assets.catalog(), prompt.guid);
                let _ = self
                    .thumbnails
                    .read(assets.index(), assets.catalog(), prompt.guid);
                buy::draw_dispose_popup(
                    &mut frame,
                    &self.art,
                    &self.thumbnails,
                    &prompt,
                    dispose_slide_offset,
                );
                self.dispose_popup = Some(prompt);
            } else {
                self.dispose_popup = None;
                let mut guids: Vec<u32> = self
                    .build_layout
                    .widgets
                    .iter()
                    .filter_map(|w| match w.kind {
                        BuildWidgetKind::Slot {
                            item: BuildItemId::Object(guid),
                            ..
                        } => Some(guid),
                        _ => None,
                    })
                    .collect();
                if let Some(card) = &self.build_layout.popup
                    && let BuildItemId::Object(guid) = card.item
                {
                    guids.push(guid);
                }
                for guid in guids {
                    let _ = self.thumbnails.read(assets.index(), assets.catalog(), guid);
                }
                build::draw_with_catalog(
                    &mut frame,
                    &self.art,
                    &self.thumbnails,
                    &self.build_swatches,
                    self.build_catalog.as_ref(),
                    &self.build_layout,
                    self.controls.pointer,
                );
                build_card_drawn = self.build_layout.card_shown();
            }
        } else {
            self.build_layout = BuildLayout::default();
            if self.controls.mode != Mode::Buy {
                self.dispose_popup = None;
            }
        }
        // L7: `cWinCatalogPopup::Show` (`0x508387`) plays `UI_whoosh`
        // (`0x5083e3`) only when the popup was not already up (vtable
        // `+0x38`, `0x5083b3..0x5083b8`). cWinArch's hover shows it for a
        // catalog entry (`0x500fdf`), and its Roof panel's, on the same
        // popup (`0x500afc..0x500b02`), for a Roof control (`0x529c5e`).
        // So a frame that draws a Build card whooshes when the frame before
        // drew none: moving from one entry to the next keeps the card up in
        // silence, and a layout no frame draws (between frames, or under
        // the dispose prompt) plays nothing.
        if build_card_drawn && !self.build_card_drawn {
            self.play(WHOOSH);
        }
        self.build_card_drawn = build_card_drawn;
        self.layout_camera_strip(view.size);
        if self.camera_strip_open {
            self.draw_camera_strip(&mut frame, view.size);
        }
        if self.controls.mode == Mode::Live {
            self.queue
                .draw(&mut frame, &self.art, &self.faces, &self.thumbnails);
        }
        self.dialog_view_size = Some(view.size);
        self.dialog = self
            .active_message()
            .and_then(|m| self.lay_out_dialog(view.size, m));
        // A modal dialog takes every press until it is answered, so a menu
        // open under it is closed rather than left to be chosen from after.
        // A non-modal one leaves the game to be played around it.
        if self.dialog.is_some() && !self.has_non_modal_dialog() {
            self.menu = None;
            self.close_camera_strip();
        }
        // A modal dialog closes any pie menu (above), so only a non-modal
        // one is ever drawn with a menu open: it goes over the menu's
        // labels, as presses on it go to it first (`Game::dialog_takes`).
        if let Some(menu) = &mut self.menu {
            menu.layout(&self.art, view.size);
            menu.draw_labels(&mut frame, &self.art, self.controls.pointer);
        }
        if self.dialog.is_some() && !self.controls.options.graphics.interface_effects {
            self.dialog_fade = DialogFadeState::opaque();
        }
        if !self.dialog_over_overlay {
            self.draw_dialog_into(&mut frame, clock_us);
        }
        self.band = status.and_then(|status| self.status(&mut frame, status));
        if self.cheat_console.is_open() {
            self.cheat_console.draw(&mut frame, &self.art);
        }
        let (pixels, dirty_rects) = frame.into_packed_and_dirty();
        canvas.color = pixels;
        self.last_color_dirty_rects = dirty_rects;
    }

    /// Computes non-overlapping `(coop_rect, saves_rect)` placements for the
    /// synthetic Options-strip `"Co-op"` and `"Saves"` buttons across all
    /// resolutions (`640×480`, `800×600`, `1024×768`, `1280×720`, etc.) and all
    /// Options subpanel tabs (`None`, `Graphics`, `Sound`, `Play`).
    ///
    /// Guarantees pairwise disjointness against `CLUSTER`, every laid-out
    /// Options strip widget (actions, tabs, dividers, checkboxes, radios,
    /// sliders, labels, Reset Tutorial), and any open Options help balloon or
    /// Quick Tips tooltip.
    fn compute_options_extra_button_rects(&self, size: [i32; 2]) -> Option<(Rect, Rect)> {
        if self.controls.mode != Mode::Options || !self.controls.expanded {
            return None;
        }
        let divider_x = self
            .items
            .iter()
            .find(|i| {
                matches!(
                    i.kind,
                    hud::Kind::Image(id) if id == options::id::TOOTHPICK_VERT
                )
            })
            .map(|i| i.rect.x)?;
        let strip_y = (size[1] - hud::STRIP).max(0);
        const BTN_W: i32 = 48;
        const BTN_H: i32 = 22;
        const GAP: i32 = 4;
        const PAIR_W: i32 = BTN_W * 2 + GAP; // 100

        let pair_at = |x: i32, y: i32| {
            (
                Rect::new(x, y, BTN_W, BTN_H),
                Rect::new(x + BTN_W + GAP, y, BTN_W, BTN_H),
            )
        };
        let rects_overlap = |a: Rect, b: Rect| {
            a.width > 0
                && a.height > 0
                && b.width > 0
                && b.height > 0
                && a.x < b.x + b.width
                && a.x + a.width > b.x
                && a.y < b.y + b.height
                && a.y + a.height > b.y
        };
        let cluster_rect = Rect::new(
            0,
            (size[1] - hud::CLUSTER[1]).max(0),
            hud::CLUSTER[0],
            hud::CLUSTER[1],
        );
        let is_clear = |coop: Rect, saves: Rect| -> bool {
            let inside = |r: Rect| {
                r.x >= 0 && r.y >= 0 && r.x + r.width <= size[0] && r.y + r.height <= size[1]
            };
            if !inside(coop) || !inside(saves) {
                return false;
            }
            if rects_overlap(coop, cluster_rect) || rects_overlap(saves, cluster_rect) {
                return false;
            }
            for item in &self.items {
                if matches!(
                    item.kind,
                    hud::Kind::Stretched(_)
                        | hud::Kind::Image(hud::id::STRIP | hud::id::BACK_PATCH)
                ) {
                    continue;
                }
                let obstacle = match &item.kind {
                    hud::Kind::OptionsTooltip(text) => {
                        options::tooltip_rect(size, &self.art, item.rect, text).unwrap_or(item.rect)
                    }
                    _ => item.rect,
                };
                if rects_overlap(coop, obstacle) || rects_overlap(saves, obstacle) {
                    return false;
                }
            }
            true
        };

        // 1. When no subpanel tab is open, the entire right side of the Options
        //    strip (`x > divider_x`) is empty: dock neatly beside the divider.
        if self.controls.options.tab.is_none() {
            let (coop, saves) = pair_at(divider_x + 12, strip_y + (hud::STRIP - BTN_H) / 2);
            if is_clear(coop, saves) {
                return Some((coop, saves));
            }
        }

        // 2. When a subpanel tab IS open and there is room to the right of all
        //    subpanel controls inside the strip (e.g. 1024×768, 1280×720, or
        //    Sound at 800×600), right-align inside the strip with >= 8 px margin.
        let subpanel_right = self
            .items
            .iter()
            .filter(|item| {
                !matches!(
                    item.kind,
                    hud::Kind::Stretched(_)
                        | hud::Kind::Image(hud::id::STRIP | hud::id::BACK_PATCH)
                        | hud::Kind::OptionsBalloon(_)
                        | hud::Kind::OptionsTooltip(_)
                ) && item.rect.x >= divider_x
            })
            .map(|item| item.rect.x + item.rect.width)
            .max()
            .unwrap_or(divider_x + 2);
        let right_x = size[0] - PAIR_W - 6;
        if right_x >= subpanel_right + 8 {
            let (coop, saves) = pair_at(right_x, size[1] - BTN_H - 8);
            if is_clear(coop, saves) {
                return Some((coop, saves));
            }
        }

        // 3. Compact / full-width subpanel fallback (e.g. Graphics & Play at
        //    800×600 or 640×480): dock cleanly right ABOVE the Options strip
        //    (`y = strip_y - BTN_H - 4`), strictly right of `CLUSTER` so it can
        //    never cover `"Export HTML"`, `"Character Detail"`, or any other
        //    Options subpanel control.
        let above_y = (strip_y - BTN_H - 4).max(4);
        let min_x = hud::CLUSTER[0] + 8;
        let max_x = (size[0] - PAIR_W - 6).max(min_x);
        for candidate_x in [min_x, max_x, divider_x + 4, (min_x + max_x) / 2] {
            let x = candidate_x.clamp(min_x, max_x);
            let (coop, saves) = pair_at(x, above_y);
            if is_clear(coop, saves) {
                return Some((coop, saves));
            }
        }
        // If an Options help balloon or Quick Tips tooltip occupies the row
        // immediately above the strip, step up cleanly above their actual drawn boxes.
        let top_float = self
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                hud::Kind::OptionsBalloon(_) => Some(i.rect.y),
                hud::Kind::OptionsTooltip(text) => {
                    options::tooltip_rect(size, &self.art, i.rect, text).map(|r| r.y)
                }
                _ => None,
            })
            .min()
            .unwrap_or(above_y);
        let lifted_y = (top_float - BTN_H - 4).max(4);
        for candidate_x in [min_x, max_x, divider_x + 4, (min_x + max_x) / 2] {
            let x = candidate_x.clamp(min_x, max_x);
            let (coop, saves) = pair_at(x, lifted_y);
            if is_clear(coop, saves) {
                return Some((coop, saves));
            }
        }
        None
    }

    /// Synchronizes stored `"Saves"` and `"Co-op"` hitboxes with the latest
    /// laid-out Options items so pointer hits immediately after resize or
    /// Options tab switches never target stale rectangles.
    pub(super) fn sync_options_extra_button_rects(&mut self, size: [i32; 2]) {
        if let Some((coop, saves)) = self.compute_options_extra_button_rects(size) {
            self.coop_button_rect = Some(coop);
            self.saves_button_rect = Some(saves);
        } else {
            self.coop_button_rect = None;
            self.saves_button_rect = None;
        }
    }

    fn draw_options_strip_button(&self, frame: &mut Frame, rect: Rect, label: &str, pressed: bool) {
        let hovered = self
            .controls
            .pointer
            .is_some_and(|[px, py]| rect.contains(px, py));
        let (bg, border, text_rgb) = if pressed && hovered {
            ([30, 88, 176], [0, 255, 255], [0, 255, 255])
        } else if hovered {
            ([26, 62, 146], [136, 178, 232], [255, 255, 255])
        } else {
            ([16, 36, 108], [88, 120, 204], [195, 205, 205])
        };
        frame.fill(rect, bg);
        frame.fill(Rect::new(rect.x, rect.y, rect.width, 1), border);
        frame.fill(
            Rect::new(rect.x, rect.y + rect.height - 1, rect.width, 1),
            border,
        );
        frame.fill(Rect::new(rect.x, rect.y, 1, rect.height), border);
        frame.fill(
            Rect::new(rect.x + rect.width - 1, rect.y, 1, rect.height),
            border,
        );
        if let Some(font) = self.art.font(10).or_else(|| self.art.font(12)) {
            let tw = font.width(label);
            let tx = rect.x + (rect.width - tw) / 2;
            let ty = rect.y + (rect.height - font.line_height) / 2;
            font.draw(frame, label, [tx, ty], text_rgb);
        }
    }

    /// A line of text on a band across the top of the frame; the band.
    fn status(&self, frame: &mut Frame, text: &str) -> Option<Rect> {
        let font = self.art.font(STATUS_SIZE)?;
        let width = i32::try_from(frame.width()).unwrap_or(i32::MAX);
        let lines = font.wrap(text, (width - 16).max(16));
        let line_height = i32::from(STATUS_SIZE) + 4;
        let height = line_height * i32::try_from(lines.len()).unwrap_or(1) + 8;
        let band = Rect::new(0, 0, width, height);
        frame.fill(band, STATUS_BACK);
        for (i, line) in lines.iter().enumerate() {
            let y = 4 + line_height * i32::try_from(i).unwrap_or(0);
            font.draw(frame, line, [8, y], STATUS_TEXT);
        }
        Some(band)
    }

    /// Draws the open dialog, laid out by the last [`Hud::draw`], into
    /// `frame` at its fade's alpha for `clock_us`.
    fn draw_dialog_into(&self, frame: &mut Frame, clock_us: u64) {
        let Some((message, layout)) = self.active_message().zip(self.dialog.as_ref()) else {
            return;
        };
        let alpha = if clock_us == 0 || !self.controls.options.graphics.interface_effects {
            255
        } else {
            self.dialog_fade.alpha((clock_us / 1_000) as u32)
        };
        dialog::draw_with_state_alpha(
            frame,
            &self.art,
            message,
            layout,
            self.controls.pointer,
            &self.dialog_state,
            alpha,
        );
    }

    /// Sets whether the game draws an overlay over the panel that the
    /// dialog goes above this frame: the panel's pass then leaves the
    /// dialog out, and [`Hud::draw_dialog_over`] draws it after the
    /// overlay.
    pub fn set_dialog_over_overlay(&mut self, over: bool) {
        self.dialog_over_overlay = over;
    }

    /// Whether the last frame left the dialog for
    /// [`Hud::draw_dialog_over`].
    #[cfg(test)]
    pub(crate) fn dialog_over_overlay(&self) -> bool {
        self.dialog_over_overlay
    }

    /// Draws the open dialog onto `canvas` over whatever the game drew
    /// after the panel (see [`Hud::set_dialog_over_overlay`]). Returns
    /// whether a dialog was drawn.
    pub fn draw_dialog_over(&self, canvas: &mut Canvas, clock_us: u64) -> bool {
        if !self.dialog_over_overlay || self.dialog.is_none() {
            return false;
        }
        let (width, height) = (
            u32::try_from(canvas.width).unwrap_or(u32::MAX),
            u32::try_from(canvas.height).unwrap_or(u32::MAX),
        );
        match Frame::from_packed(width, height, std::mem::take(&mut canvas.color)) {
            Ok(mut frame) => {
                self.draw_dialog_into(&mut frame, clock_us);
                canvas.color = frame.into_packed();
                true
            }
            Err(pixels) => {
                canvas.color = pixels;
                false
            }
        }
    }

    /// Draws the tutorial highlight marker over `target` on `canvas`,
    /// `elapsed_us` after it was shown ([`sims_ui::tutorial`]). Returns
    /// whether it drew (not without its bitmap).
    pub fn draw_tutorial_marker(&self, canvas: &mut Canvas, target: Rect, elapsed_us: u64) -> bool {
        let (width, height) = (
            u32::try_from(canvas.width).unwrap_or(u32::MAX),
            u32::try_from(canvas.height).unwrap_or(u32::MAX),
        );
        match Frame::from_packed(width, height, std::mem::take(&mut canvas.color)) {
            Ok(mut frame) => {
                let drawn = sims_ui::tutorial::draw(&mut frame, &self.art, target, elapsed_us);
                canvas.color = frame.into_packed();
                drawn
            }
            Err(pixels) => {
                canvas.color = pixels;
                false
            }
        }
    }
}
