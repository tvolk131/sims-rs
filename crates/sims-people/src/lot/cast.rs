//! Opening the cast, detail levels, the clock and pointer, and simple queries.

use super::*;

impl People {
    /// Everything needed to draw the people of `house` (a house file in a
    /// neighborhood's `Houses` directory) from the install at `root`.
    pub fn open(root: &Path, house: &Path) -> Result<Self, String> {
        let assets = Assets::scan(root)?;
        let library = Library::scan(&assets)?;
        let cast = Cast::of_house(root, house)?;
        Ok(Self::new(assets, library, cast))
    }

    pub fn new(assets: Assets, library: Library, cast: Cast) -> Self {
        Self {
            assets,
            library,
            cast,
            clips: BTreeMap::new(),
            people: BTreeMap::new(),
            hold_bones: false,
            held: BTreeMap::new(),
            wardrobe: None,
            bobs: BTreeMap::new(),
            bob_models: BTreeMap::new(),
            clock: 0,
            levels: BTreeMap::new(),
            drew_fading: false,
            pointed: None,
            scratch: PeopleScratch::default(),
            drawn_attach: BTreeMap::new(),
            censor_boxes: BTreeMap::new(),
            drawn_censor: Vec::new(),
            mesh_default: MeshDetail::High,
        }
    }

    /// The detail new meshes take: the Options panel's Character Detail
    /// as last set (`0x5d1665`). High to start with.
    pub fn character_detail(&self) -> MeshDetail {
        self.mesh_default
    }

    /// The detail `person`'s meshes are at, or None before their model is
    /// loaded.
    pub fn mesh_detail(&self, person: u16) -> Option<MeshDetail> {
        self.people.get(&person).map(|l| l.meshes.get().detail)
    }

    /// The detail the meshes of the bob `bob` (its object ID) are at, or
    /// None before a draw has seen it over a holder ([`bob::Model`]).
    pub fn bob_mesh_detail(&self, bob: u16) -> Option<MeshDetail> {
        self.bob_models.get(&bob).map(|m| m.meshes.detail)
    }

    /// The Options panel's Character Detail set to `level` (`0x4e6085`):
    /// each loaded person's model takes `level` and is tinted again with
    /// their flags in `world` as they are now ([`Meshes::set`]), then new
    /// meshes take `level` (`0x5d166b`). A person no flag tints keeps the
    /// detail new meshes took before, until their model is built again
    /// ([`People::update`]) or tinted.
    pub fn set_character_detail(&mut self, world: &World, level: MeshDetail) {
        let default = self.mesh_default;
        for (id, loaded) in &mut self.people {
            let words = world
                .objects
                .get(id)
                .and_then(|o| o.person.as_ref())
                .map_or(&[][..], |p| &p.data[..]);
            loaded
                .meshes
                .get_mut()
                .set(level, Tint::of_person(words), default);
        }
        self.mesh_default = level;
    }

    /// Opens at Character Detail `level`: new meshes take it, and each
    /// model already loaded is built again at it ([`Meshes::rebuild`]),
    /// as if it had been loaded under it. For a lot opened with the
    /// option already set, not for the option changing
    /// ([`People::set_character_detail`]).
    pub fn open_at_character_detail(&mut self, level: MeshDetail) {
        self.mesh_default = level;
        for loaded in self.people.values_mut() {
            loaded.meshes.get_mut().rebuild(level);
        }
        for model in self.bob_models.values_mut() {
            model.meshes.rebuild(level);
        }
    }

    /// The object `id` is gone (signal `0x87`). A person made later under
    /// the same ID is a new model, built at the detail new meshes take,
    /// even when the body this keeps for them is drawn again unchanged.
    pub fn object_removed(&mut self, id: u16) {
        let default = self.mesh_default;
        if let Some(loaded) = self.people.get_mut(&id) {
            *loaded.meshes.get_mut() = Meshes::new(default);
        }
        // A bob made later under the same ID is a new graphic too.
        self.bob_models.remove(&id);
        // So is a skin: a person made later under the same ID starts at
        // rest ([`People::set_hold_bones`]).
        if self.held.remove(&id).is_some()
            && let Some(loaded) = self.people.get_mut(&id)
        {
            loaded.cached_pose = None;
        }
    }

    /// Every model is built again, as for a lot read again (a co-op
    /// snapshot replacing the world): each takes the detail new meshes
    /// take and is tinted when next drawn.
    pub fn models_rebuilt(&mut self) {
        let default = self.mesh_default;
        for loaded in self.people.values_mut() {
            *loaded.meshes.get_mut() = Meshes::new(default);
        }
        for model in self.bob_models.values_mut() {
            model.meshes = Meshes::new(default);
        }
        // Every skin is made again too, at rest.
        if self.hold_bones {
            self.held.clear();
            for loaded in self.people.values_mut() {
                loaded.cached_pose = None;
            }
        }
    }

    /// Sets the clock, in milliseconds, that spins the plumb bob (the
    /// original's 0x6e54e0) and fades each person's level to a new one
    /// ([`LevelFade`]). It starts at 0, where the bob has not spun; while
    /// it is 0 (a still frame) a level is taken at once.
    pub fn set_clock(&mut self, milliseconds: u32) {
        self.clock = milliseconds;
    }

    /// Sets the person drawn at full light, whatever their room's: the one
    /// under the pointer, or whose pie menu is open, when they have
    /// something to pick (object +0x114 bit 0, set at 0x48c8cf and read at
    /// 0x590de6). The level fades to and from it as to any other. None to
    /// start with.
    pub fn set_pointed(&mut self, person: Option<u16>) {
        self.pointed = person;
    }

    /// Whether the last draw drew a person still fading to a new level, so
    /// a later frame differs though nothing else moves.
    pub fn level_fading(&self) -> bool {
        self.drew_fading
    }

    /// Where each person the last draw drew draws what they hold, in the
    /// lot renderer's units for `camera` ([`View::lot_point`]): their
    /// attach points ([`crate::attach`]), for
    /// `sims_render::draw_held_with_attach`.
    pub fn held_attach(&self, camera: &Camera) -> BTreeMap<u16, sims_render::PersonAttach> {
        let view = View::new(camera);
        self.drawn_attach
            .iter()
            .map(|(&id, points)| (id, person_attach(&view, points)))
            .collect()
    }

    /// Whether the object `id` is drawn as a bob when a person holds it in
    /// their head slot: its type has its own 3D graphic ([`bob::ANIMATED`])
    /// whose suit picks a [`bob::Mode`]. The 3D pick, the damage
    /// rectangles and the spin redraw should take every such object, not
    /// only the standard bob.
    pub fn is_bob(&self, world: &World, id: u16) -> bool {
        world
            .objects
            .get(&id)
            .and_then(|o| self.cast.animated_suit(world.characters.definition(o.guid)))
            .is_some_and(|suit| bob::Mode::of_suit(&suit).is_some())
    }

    /// The people the last draw drew whose censor word (person data word
    /// 30) is set, in ID order, with the screen bounds of their censor
    /// boxes, for `sims_render::draw_censor`.
    pub fn censored(&self) -> &[sims_render::Censored] {
        &self.drawn_censor
    }
}
