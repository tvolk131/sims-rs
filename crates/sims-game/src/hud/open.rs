//! Opening the HUD for a lot, and what it forgets or keeps between lots.

use super::*;

impl Hud {
    /// Reads the art, and the household of `house` from its neighborhood
    /// with the portraits from the people's files. `world` is the booted
    /// lot's: the faces of everyone its neighborhood records hold are
    /// read, for the relationship panel. `friendship` is the autonomy
    /// tuning's friendship threshold.
    pub fn open(
        install: &Path,
        house: &Path,
        assets: &Assets,
        world: &World,
        friendship: i32,
    ) -> Result<Self, String> {
        let neighborhood = house
            .parent()
            .and_then(Path::parent)
            .ok_or("the house file is not in a Houses folder")?;
        let neighborhood = Neighborhood::open(neighborhood).map_err(|e| e.to_string())?;
        let number = neighborhood
            .houses()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|(_, path)| path.file_name() == house.file_name())
            .map(|(n, _)| n);
        let members = number
            .and_then(|n| neighborhood.family_in(n))
            .map(|(_, f)| f.members.clone())
            .unwrap_or_default();
        let mut hud = Self::open_with_members(install, members, assets, world, friendship)?;
        hud.families = load_neighborhood_families(&neighborhood);
        Ok(hud)
    }

    /// Reads the art and faces for a lot whose occupying household members
    /// come from a `NeighborhoodStore` rather than a `Houses/HouseXX.iff` path.
    pub fn open_with_members(
        install: &Path,
        members: Vec<u32>,
        assets: &Assets,
        world: &World,
        friendship: i32,
    ) -> Result<Self, String> {
        let install = Install::detect(install).map_err(|e| e.to_string())?;
        let pool = Arc::new(ArchivePool::new());
        let static_part = HudStatic::load(&install, Arc::clone(&pool))?;
        // Load Careers + Tuning in parallel with Faces while deferring their
        // error checks until after `Faces::load`.
        let (shared_res, faces_res) = std::thread::scope(|scope| {
            let shared_handle =
                scope.spawn(|| HudShared::load(assets.index(), assets.catalog(), &pool));
            let faces_res = {
                let mut people = members.clone();
                for record in world.neighbors.slots.iter().flatten() {
                    if !people.contains(&record.guid) {
                        people.push(record.guid);
                    }
                }
                Faces::load_with_pool(assets.index(), assets.catalog(), &people, &pool)
                    .map_err(|e| e.to_string())
            };
            (
                shared_handle.join().expect("hud shared worker panicked"),
                faces_res,
            )
        });
        let faces = faces_res?;
        let shared_part = shared_res?;
        Ok(Self::assemble(
            &install,
            assets,
            friendship,
            static_part,
            shared_part,
            members,
            faces,
        ))
    }

    /// Builds a [`Hud`] from preloaded [`HudStatic`] and [`HudShared`] tables
    /// plus the shared [`Install`], [`Neighborhood`], and [`ArchivePool`],
    /// preserving original error precedence (`houses` -> `Faces` -> `HudShared`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_preloaded(
        install: &Install,
        house: &Path,
        neighborhood: &Neighborhood,
        assets: &Assets,
        world: &World,
        friendship: i32,
        static_part: HudStatic,
        shared_part: Result<HudShared, String>,
        pool: &ArchivePool,
    ) -> Result<Self, String> {
        let number = neighborhood
            .houses()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|(_, path)| path.file_name() == house.file_name())
            .map(|(n, _)| n);
        let members = number
            .and_then(|n| neighborhood.family_in(n))
            .map(|(_, f)| f.members.clone())
            .unwrap_or_default();
        let mut hud = Self::from_preloaded_with_members(
            install,
            members,
            assets,
            world,
            friendship,
            static_part,
            shared_part,
            pool,
        )?;
        hud.families = load_neighborhood_families(neighborhood);
        Ok(hud)
    }

    /// Builds a [`Hud`] from preloaded [`HudStatic`] and [`HudShared`] tables
    /// for a lot whose occupying household members are already known (e.g. from
    /// a REDB `NeighborhoodStore` snapshot).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_preloaded_with_members(
        install: &Install,
        members: Vec<u32>,
        assets: &Assets,
        world: &World,
        friendship: i32,
        static_part: HudStatic,
        shared_part: Result<HudShared, String>,
        pool: &ArchivePool,
    ) -> Result<Self, String> {
        let mut people = members.clone();
        for record in world.neighbors.slots.iter().flatten() {
            if !people.contains(&record.guid) {
                people.push(record.guid);
            }
        }
        let faces = Faces::load_with_pool(assets.index(), assets.catalog(), &people, pool)
            .map_err(|e| e.to_string())?;
        let shared_part = shared_part?;
        Ok(Self::assemble(
            install,
            assets,
            friendship,
            static_part,
            shared_part,
            members,
            faces,
        ))
    }

    /// Builds a clean-room standalone [`Hud`] backed by
    /// [`Art::clean_room_procedural`] and procedural starter Sim portraits with
    /// zero commercial EA/Maxis UI assets.
    pub(crate) fn open_open_pack(
        install: &Install,
        members: Vec<u32>,
        starter_sims: &[sims_antics::house::StarterSimSpec],
        assets: &Assets,
        world: &World,
        friendship: i32,
        pool: &ArchivePool,
    ) -> Result<Self, String> {
        let mut people = members.clone();
        for record in world.neighbors.slots.iter().flatten() {
            if !people.contains(&record.guid) {
                people.push(record.guid);
            }
        }
        let mut faces = Faces::load_with_pool(assets.index(), assets.catalog(), &people, pool)
            .unwrap_or_default();
        for (idx, sim) in starter_sims.iter().enumerate() {
            if faces.name(sim.guid).is_none() {
                faces.insert_name(sim.guid, &sim.name);
            }
            if faces.face(sim.guid).is_none() {
                faces.insert(sim.guid, crate::open_pack::procedural_sim_portrait(idx));
            }
        }
        let shared_part = HudShared {
            careers: Careers::default(),
            house: house::Tuning::default(),
        };
        Ok(Self::assemble(
            install,
            assets,
            friendship,
            HudStatic::clean_room_procedural(),
            shared_part,
            members,
            faces,
        ))
    }

    fn assemble(
        install: &Install,
        assets: &Assets,
        friendship: i32,
        static_part: HudStatic,
        shared_part: HudShared,
        members: Vec<u32>,
        faces: Faces,
    ) -> Self {
        let known = Acquaintances::read(
            assets.index(),
            assets.catalog(),
            install.expansions,
            friendship,
        );
        let thumbnails = Thumbnails::with_template(&static_part.art);
        Self {
            art: static_part.art,
            ui: static_part.ui,
            boot_faces: faces.clone(),
            faces,
            thumbnails,
            problems: Vec::new(),
            careers: shared_part.careers,
            fame: static_part.fame,
            house: shared_part.house,
            kinds: house::Kinds::default(),
            known,
            labels: static_part.labels,
            texts: static_part.texts,
            options_texts: static_part.options_texts,
            members,
            // The strip opens as if Live had been pressed, with preferences
            // loaded from `UserData/Options.iff` (`Optn` 128, `0x4e6505`).
            controls: Controls {
                expanded: true,
                options: static_part.options_state,
                ..Controls::default()
            },
            items: Vec::new(),
            message: None,
            ui_dialog: None,
            dialog_state: DialogState::default(),
            non_modal_press: false,
            shift_held: false,
            auto_answer: AutoAnswer::default(),
            auto_answer_status: None,
            key_press: None,
            non_modal_read: Vec::new(),
            dialog_context_rev: 0,
            synced_character_names: std::collections::BTreeMap::new(),
            message_names_key: (0, std::collections::BTreeMap::new()),
            dialog: None,
            dialog_view_size: None,
            dialog_anchor: None,
            anchor_owner: 0,
            closed_by_owner_change: Vec::new(),
            covered_dialog_rect: None,
            dragging_slider: None,
            pressed_options_action: None,
            pressed_saves_button: false,
            saves_button_rect: None,
            pressed_coop_button: false,
            coop_button_rect: None,
            album_button_enabled: false,
            camera_strip_open: false,
            camera_panel: CameraPanel::new(),
            camera_state: CameraState {
                album_enabled: false,
                ..CameraState::default()
            },
            camera_strings: static_part.camera_strings,
            camera_layout: None,
            camera_strip_rect: None,
            roof_view: false,
            cheat_console: CheatConsole::new(),
            menu: None,
            band: None,
            queue: Queue::default(),
            queue_shown: Default::default(),
            pressed: Pressed::default(),
            queue_slide: QueueSlideState::new(),
            queue_tooltips: QueueTooltips::new(),
            pending_queue_origin: None,
            balloon_fade: BalloonFadeState::new(),
            last_balloon: None,
            drawn_selection: None,
            language: US_ENGLISH,
            dialog_fade: DialogFadeState::hidden(),
            dialog_over_overlay: false,
            last_clock_us: 0,
            portrait_tip: None,
            pressed_portrait: None,
            job_help: None,
            needs_trend: NeedsTrend::default(),
            interface_clock: InterfaceClock::default(),
            needs_trend_shown: false,
            needs_trend_pet: false,
            needs_trend_owner: None,
            needs_trend_drawn_owner: None,
            needs_trend_drawn: [None; 8],
            needs_trend_meters_drawn: None,
            needs_trend_pass_updated: None,
            needs_trend_reuse_redraw: false,
            external_modal: false,
            emergency_override: false,
            clock_blink: ClockBlink::default(),
            performance_blink: PerformanceBlink::default(),
            funds_flash: FundsFlash::default(),
            sign_hook: SignHook::default(),
            last_live_snapshot: None,
            last_live_snapshot_has_fame: false,
            last_color_dirty_rects: None,
            modal_held_relation: None,
            pressed_relation_sign: None,
            overheads: std::collections::BTreeMap::new(),
            headlines: std::collections::BTreeMap::new(),
            idle_speed: false,
            buy_catalog: None,
            rating_labels: static_part.rating_labels,
            sell_labels: static_part.sell_labels,
            category_labels: static_part.category_labels,
            buy_state: BuyState::default(),
            buy_layout: BuyLayout::default(),
            dispose_popup: None,
            dispose_slide: sims_ui::buy::DisposeSlideState::default(),
            install: install.clone(),
            build_catalog: None,
            build_swatches: BuildSwatches::default(),
            build_state: BuildState {
                last_wall_style: 1,
                ..BuildState::default()
            },
            build_layout: BuildLayout::default(),
            build_card_drawn: false,
            families: std::collections::BTreeMap::new(),
            sounds: Vec::new(),
        }
    }

    /// Replaces the cached neighborhood family table used for ordinary VM dialog
    /// `$Family` / `$FamilyAssets:N` formatting and Spellbook/Cookbook titles.
    pub fn set_families(&mut self, families: std::collections::BTreeMap<i32, dialog::FamilyInfo>) {
        if self.families != families {
            self.families = families;
            self.dialog_context_rev = self.dialog_context_rev.wrapping_add(1);
        }
    }

    /// Returns the household's localized family surname (`FAMs`) for `family_id`,
    /// if present and non-empty.
    pub fn family_surname(&self, family_id: i32) -> Option<&str> {
        self.families
            .get(&family_id)
            .map(|f| f.name.trim())
            .filter(|s| !s.is_empty())
    }

    /// Forgets what the panel kept of the lot it showed, for a lot put
    /// back to a save: the pie menu, the dialog read, the icons pressed,
    /// the Buy/Build Mode catalog state, and the pause button's blink timer. The
    /// rest is read from the lot at the next frame.
    pub fn forget(&mut self) {
        // A press held across the restore has no release to come: the
        // app drops it with the old lot (`left_pressed`).
        self.controls.pointer_down = None;
        self.menu = None;
        self.message = None;
        self.disarm_auto_answer();
        self.key_press = None;
        self.non_modal_read.clear();
        self.ui_dialog = None;
        self.dialog_state = DialogState::default();
        self.dialog = None;
        // A house load (signal 0xf6) runs `0x4ffd1d`, which empties the
        // icon's remembered rect.
        self.dialog_anchor = None;
        self.closed_by_owner_change.clear();
        self.covered_dialog_rect = None;
        self.dragging_slider = None;
        self.pressed_options_action = None;
        self.pressed_saves_button = false;
        self.saves_button_rect = None;
        self.pressed_coop_button = false;
        self.coop_button_rect = None;
        self.camera_strip_open = false;
        self.camera_panel.clear_pointer();
        self.camera_layout = None;
        self.camera_strip_rect = None;
        self.roof_view = false;
        self.controls.pressed_options_action = None;
        self.controls.help = None;
        self.portrait_tip = None;
        self.pressed_portrait = None;
        self.controls.options.tab = None;
        self.controls.options.help = None;
        self.items.clear();
        self.pressed = Pressed::default();
        self.queue_slide = QueueSlideState::new();
        self.queue_tooltips = QueueTooltips::new();
        self.queue_shown.clear();
        self.pending_queue_origin = None;
        self.balloon_fade = BalloonFadeState::new();
        self.last_balloon = None;
        self.last_color_dirty_rects = None;
        self.dialog_fade = DialogFadeState::hidden();
        self.clock_blink.reset();
        self.performance_blink = PerformanceBlink::default();
        self.controls.performance_lit = false;
        self.funds_flash = FundsFlash::default();
        self.controls.funds = None;
        self.sign_hook = SignHook::default();
        self.overheads.clear();
        self.headlines.clear();
        self.idle_speed = false;
        self.controls.pause_lit = false;
        self.controls.ultra_lit = false;
        self.buy_state.reset();
        // A new lot gets a new Buy Mode controller, whose page memory
        // starts zeroed (`0x4ce1e5..0x4ce25c`).
        self.buy_state.clear_page_memory();
        self.buy_layout = BuyLayout::default();
        self.dispose_popup = None;
        self.dispose_slide.reset();
        self.build_state.reset();
        self.build_layout = BuildLayout::default();
        self.build_card_drawn = false;
        // A restored or newly entered lot gets a new live panel, so its
        // need histories and bars start empty.
        self.clear_needs_trend();
    }
}

/// Reads neighborhood family surnames (`FAMs`) and net assets (`FAMI` budget +
/// architecture value, `0x410241` / `0x410271`) from `Neighborhood.iff` so
/// ordinary VM dialog `$Family` / `$FamilyAssets:N` tokens have live data.
fn load_neighborhood_families(
    neighborhood: &Neighborhood,
) -> std::collections::BTreeMap<i32, dialog::FamilyInfo> {
    let mut out = std::collections::BTreeMap::new();
    let mut surnames = neighborhood.family_surnames();
    for (&id, fam) in &neighborhood.families {
        let name = surnames.remove(&id).unwrap_or_default();
        let assets = fam.budget.saturating_add(fam.architecture_value);
        out.insert(i32::from(id), dialog::FamilyInfo { name, assets });
    }
    out
}
