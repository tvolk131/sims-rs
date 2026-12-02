//! The machine's view of its thread: the active frame, the cached owner, faults, the object, its definition and behaviors.

use super::*;

/// Cached decode state for the top stack frame within a [`Machine`].
#[derive(Clone, Copy)]
pub(super) struct ActiveFrame<'a> {
    depth: usize,
    code_owner_type: i16,
    tree_id: u16,
    owner_res: usize,
    behavior: &'a Behavior,
}

/// Cached resolved owner library and semi-global library for a
/// `code_owner_type`, eliminating per-instruction `world.types` and
/// `Program::libraries` `BTreeMap` traversals.
#[derive(Clone, Copy)]
pub(super) struct CachedOwner<'a> {
    code_owner_type: i16,
    owner_res: usize,
    owner_lib: Option<&'a Library>,
    semi_lib: Option<(usize, &'a Library)>,
}

/// The catalog's object a GUID is looked up as: for a person type made
/// while the game ran (Make New Character, [`sims_sim::characters`]), its
/// template's, as the made type's file is a copy of the template's.
pub(crate) fn object_definition<'a>(
    catalog: &'a Catalog,
    world: &World,
    guid: u32,
) -> Option<&'a sims_content::Object> {
    catalog.object(world.characters.definition(guid))
}

impl<'a> Machine<'a, '_> {
    /// An interpreter over the same code, for services that run other
    /// objects' trees.
    pub(crate) fn interpreter(&self) -> Interpreter<'a> {
        Interpreter {
            program: self.program,
            catalog: self.catalog,
            stream: self.stream,
            asked: self.asked,
            deleted: self.deleted,
            sounds: self.sounds,
            ui_effects: self.ui_effects,
            masks_rebuilt: self.masks_rebuilt,
            creation_depth: self.creation_depth,
            menu: self.menu,
            running_at_once: self.running_at_once,
            letting_go: self.letting_go,
            deleting: self.deleting,
            view_rotation: self.view_rotation,
            view_centre: self.view_centre,
            refreshing: self.refreshing,
            taken_off: self.taken_off,
            take_off_refresh: false,
            callbacks_must_be_pure: false,
            dialog_text: self.dialog_text,
            character_names: self.character_names,
            default_character_name: self.default_character_name,
            active_family: self.active_family,
            coop: self.coop,
            special_panels: self.special_panels,
            inline_special_panel: self.inline_special_panel,
            in_both_ways: self.in_both_ways,
            nonzero_low_pointer_checks: self.nonzero_low_pointer_checks,
            move_objects: false,
            live_pip: self.live_pip,
            architecture_prices: None,
            draining_removals: false,
            floor_categories: self.floor_categories,
            global_lib: self.global_lib,
            fast: self.fast,
            // Only the scheduler's own pass counts objects down.
            rollback: None,
        }
    }

    /// Returns whether `guid` appears more than once in `catalog.objects`
    /// (`O(1)` via [`ProgramFast::duplicate_guids`] when attached).
    #[inline]
    pub(crate) fn is_duplicate_guid(&self, guid: u32) -> bool {
        if let Some(fast) = self.fast {
            !fast.duplicate_guids.is_empty() && fast.duplicate_guids.contains(&guid)
        } else {
            self.catalog
                .objects
                .iter()
                .filter(|o| o.guid == guid)
                .count()
                > 1
        }
    }

    #[inline]
    pub(super) fn resolve_owner(&mut self, code_owner_type: i16) -> Result<CachedOwner<'a>, Trap> {
        if let Some(cached) = self.cached_owner
            && cached.code_owner_type == code_owner_type
        {
            return Ok(cached);
        }
        let id = u16::try_from(code_owner_type)
            .map_err(|_| Trap::invalid(format!("negative code owner type {code_owner_type}")))?;
        let guid = *self.world.types.get(&id).ok_or_else(|| {
            Trap::invalid(format!(
                "code owner type {id} is not in the lot's type table"
            ))
        })?;
        let owner_res = self.definition(guid)?.resource;
        let owner_lib = self.program.libraries.get(&owner_res);
        let semi_res = match self.fast {
            Some(fast) => fast.semi_global(owner_res),
            None => self.program.semi_globals.get(&owner_res).copied().flatten(),
        };
        let semi_lib = semi_res.and_then(|res| self.program.libraries.get(&res).map(|l| (res, l)));
        let cached = CachedOwner {
            code_owner_type,
            owner_res,
            owner_lib,
            semi_lib,
        };
        self.cached_owner = Some(cached);
        Ok(cached)
    }

    #[inline]
    pub(super) fn behavior_from_owner(
        &self,
        owner: CachedOwner<'a>,
        id: u16,
    ) -> Result<&'a Behavior, Trap> {
        let lib = match TreeScope::of(id) {
            None => {
                return Err(Trap::invalid(format!(
                    "tree ID {id} names a primitive, not a BHAV"
                )));
            }
            Some(TreeScope::Global) => self.global_lib,
            Some(TreeScope::Private) => owner.owner_lib,
            // 0x40215f..0x402180: GetFile returns null above 0x2328 (9000).
            Some(TreeScope::SemiGlobal) if id <= 9000 => owner.semi_lib.map(|(_, l)| l),
            Some(TreeScope::SemiGlobal) => return Err(Trap::missing_tree(id)),
        };
        lib.and_then(|l| l.behaviors.get(&id))
            .ok_or_else(|| Trap::missing_tree(id))
    }

    /// Reads a BCON constant for `frame` using cached library references when
    /// available (scope 26).
    #[inline]
    pub(crate) fn frame_constant(&self, frame: &Frame, address: u16) -> Result<Option<i16>, Trap> {
        if let Some(owner) = self.cached_owner
            && owner.code_owner_type == frame.code_owner_type
        {
            let table = address >> 7;
            let entry = usize::from(address & 127);
            let (lib, id) = match table {
                0..=63 => (owner.owner_lib, table + 4096),
                64..=127 => (owner.semi_lib.map(|(_, l)| l), table - 64 + 8192),
                128..=191 => (self.global_lib, table - 128 + 256),
                _ => return Ok(None),
            };
            return Ok(lib.and_then(|l| l.constants.get(&id)?.get(entry).copied()));
        }
        let owner = self.owner(frame)?;
        Ok(self.program.constant(owner, address))
    }

    #[inline]
    pub(super) fn resolve_active_frame(&mut self) -> Result<(usize, &'a Behavior, u16), Trap> {
        let me = self.me()?;
        let depth = me.stack.len();
        let frame = me
            .stack
            .last()
            .ok_or_else(|| Trap::invalid("empty stack".into()))?;
        let code_owner_type = frame.code_owner_type;
        let tree_id = frame.tree_id();
        let node = frame.node;
        if let Some(cached) = self.active_frame
            && cached.depth == depth
            && cached.code_owner_type == code_owner_type
            && cached.tree_id == tree_id
        {
            return Ok((cached.owner_res, cached.behavior, node));
        }
        let owner = self.resolve_owner(code_owner_type)?;
        let behavior = self.behavior_from_owner(owner, tree_id)?;
        self.active_frame = Some(ActiveFrame {
            depth,
            code_owner_type,
            tree_id,
            owner_res: owner.owner_res,
            behavior,
        });
        Ok((owner.owner_res, behavior, node))
    }

    /// Resolves the top frame's current instruction using the active frame
    /// decode cache.
    #[inline]
    pub(super) fn current_cached(
        &mut self,
    ) -> Result<(usize, &'a Behavior, &'a Instruction), Trap> {
        let (owner_res, behavior, node) = self.resolve_active_frame()?;
        if node > u16::from(LAST_NODE) {
            return Err(Trap::native(0x44c, "invalid instruction index"));
        }
        let instruction = behavior
            .instructions
            .get(usize::from(node))
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "node {} is outside the tree's {} instructions",
                    node,
                    behavior.instructions.len()
                ))
            })?;
        Ok((owner_res, behavior, instruction))
    }

    /// Resolves the camera rotation (`0..=3`) for the currently executing
    /// script. Returns [`Self::view_rotation`] unchanged in single-player.
    pub(crate) fn effective_view_rotation(&self) -> u8 {
        match self.coop {
            Some(coop) => {
                let stack_object = self.frame().ok().map(|f| f.stack_object);
                coop.borrow()
                    .resolve_camera_rotation(self.world, self.me, stack_object)
            }
            None => self.view_rotation,
        }
    }

    /// Notes a request to the sound system ([`crate::sounds`]).
    pub(crate) fn sound(&self, event: SoundEvent) {
        if let Some(sounds) = self.sounds {
            sounds.borrow_mut().push(event);
        }
    }

    /// Notes a HUD highlight request from UI Effect (opcode 34, `0x44acff`).
    pub(crate) fn emit_ui_effect(&self, event: UiEffectEvent) {
        if let Some(ui_effects) = self.ui_effects {
            ui_effects.borrow_mut().push(event);
        }
    }

    pub fn fault(&self, trap: Trap) -> Fault {
        let at = self
            .world
            .objects
            .get(&self.me)
            .and_then(|o| o.stack.last())
            .map(|f| Location {
                tree: f.tree,
                node: f.node,
            });
        Fault {
            object: self.me,
            at,
            trap,
        }
    }

    pub fn me(&self) -> Result<&Object, Trap> {
        self.world
            .objects
            .get(&self.me)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    pub(crate) fn me_mut(&mut self) -> Result<&mut Object, Trap> {
        self.world
            .objects
            .get_mut(&self.me)
            .ok_or_else(|| Trap::native(10, "missing object"))
    }

    /// The frame operands resolve against.
    pub fn frame(&self) -> Result<&Frame, Trap> {
        self.me()?
            .stack
            .last()
            .ok_or_else(|| Trap::invalid("empty stack".into()))
    }

    pub fn frame_mut(&mut self) -> Result<&mut Frame, Trap> {
        self.me_mut()?
            .stack
            .last_mut()
            .ok_or_else(|| Trap::invalid("empty stack".into()))
    }

    /// The resource whose private and semi-global trees a frame resolves:
    /// the file of the object its code owner type names.
    pub fn owner(&self, frame: &Frame) -> Result<usize, Trap> {
        let id = u16::try_from(frame.code_owner_type).map_err(|_| {
            Trap::invalid(format!(
                "negative code owner type {}",
                frame.code_owner_type
            ))
        })?;
        let guid = *self.world.types.get(&id).ok_or_else(|| {
            Trap::invalid(format!(
                "code owner type {id} is not in the lot's type table"
            ))
        })?;
        self.definition(guid).map(|d| d.resource)
    }

    pub fn definition(&self, guid: u32) -> Result<&'a sims_content::Object, Trap> {
        crate::interpreter::object_definition(self.catalog, self.world, guid)
            .ok_or_else(|| Trap::invalid(format!("no definition for GUID 0x{guid:08X}")))
    }

    /// Word `index` of the object definition a GUID resolves to, as a
    /// tree reads it. A made person type's words are its template's
    /// ([`object_definition`]) but for the GUID words: its own GUID, and
    /// its template's as the GUID it was copied from (0x4725d5).
    pub fn definition_word(&self, guid: u32, index: usize) -> Result<i16, Trap> {
        let mut words = *self.definition_words(guid)?;
        if let Some(made) = self.world.characters.made.get(&guid) {
            characters::put_guid(&mut words, characters::GUID_WORDS, guid);
            characters::put_guid(&mut words, characters::ORIGINAL_GUID_WORDS, made.template);
        }
        words
            .get(index)
            .copied()
            .ok_or_else(|| Trap::invalid(format!("definition word {index} out of range")))
    }

    /// The words of the object definition a GUID resolves to.
    pub fn definition_words(&self, guid: u32) -> Result<&'a [i16; DEFINITION_WORDS], Trap> {
        let definition = self.definition(guid)?;
        self.program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| {
                Trap::invalid(format!(
                    "the program holds no definition for GUID 0x{guid:08X}"
                ))
            })
    }

    pub(super) fn behavior(&self, owner: usize, id: u16) -> Result<&'a Behavior, Trap> {
        match self.program.tree(owner, id) {
            Tree::Behavior(_, behavior) => Ok(behavior),
            Tree::Missing => Err(Trap::missing_tree(id)),
            Tree::Primitive(_) => Err(Trap::invalid(format!(
                "tree ID {id} names a primitive, not a BHAV"
            ))),
        }
    }
}
