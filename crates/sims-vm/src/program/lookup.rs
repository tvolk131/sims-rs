//! What a linked program answers: tuning, trees, constants, definitions, interactions, slots, type attributes and callbacks.

use super::*;

impl Program {
    /// The constants the room scores are worked out with (0x4665d1): the
    /// global file's tuning table 3, read by name, with the original's
    /// default for each name the table lacks.
    ///
    /// Ported from the old prototype's `Tuning::from_program`
    /// (legacy-final:crates/sims-sim/src/lot_environment.rs).
    pub fn room_tuning(&self) -> Tuning {
        let global = self.libraries.get(&self.global);
        if let Some(cached) = global
            .and_then(|l| l.cached_tuning.as_ref())
            .and_then(|c| c.room_tuning)
        {
            return cached;
        }
        compute_room_tuning(global)
    }

    /// The constants a person's motives are updated with
    /// ([`sims_sim::motives::Tuning`]): the decay rates from the global
    /// file's tuning tables 1, 5 and 6, read by name, and the mood curves
    /// from its string tables 502 (adult) and 504 (child), one curve per
    /// entry for the motives in [`sims_sim::motives::MOOD_MOTIVES`] order.
    ///
    /// Ported from the old prototype's `Tuning::from_program`
    /// (legacy-final:crates/sims-vm/src/motives.rs). The original loads these
    /// when the game starts (rates: 0x420c36). That the curves come from
    /// these tables in this order is the prototype's finding, compared
    /// there with the original's tables at 0x6e51f8 and 0x6e5160 in a
    /// memory image; here it is checked only through the mood a decay
    /// works out, which equals the original's (`docs/decisions/`).
    pub fn motive_tuning(&self) -> Result<sims_sim::motives::Tuning> {
        use sims_sim::motives::{Curve, MOOD_MOTIVES, MOOD_POINTS, Rates, Tuning};
        let global = self.libraries.get(&self.global);
        let rates = MOTIVE_TUNING.map(|id| {
            let table = global.and_then(|library| library.tuning.get(&id));
            (id, table)
        });
        if let Some((id, _)) = rates.iter().find(|(_, table)| table.is_none()) {
            return Err(Error::Unsupported(format!(
                "the global file has no tuning table {id} with motive rates"
            )));
        }
        let curves = |id: u16| -> Result<Vec<Curve>> {
            let strings = global
                .and_then(|library| library.strings.get(&id))
                .ok_or_else(|| {
                    Error::Unsupported(format!("the global file has no string table {id}"))
                })?;
            MOOD_MOTIVES
                .iter()
                .enumerate()
                .map(|(i, &motive)| {
                    let text = strings.get(i).ok_or_else(|| {
                        Error::Unsupported(format!("string table {id} has no entry {i}"))
                    })?;
                    Ok(Curve::parse(motive, text, MOOD_POINTS))
                })
                .collect()
        };
        let mut profile = 0;
        let rates = rates.map(|(_, table)| {
            let made = Rates::from_lookup(profile, |name| table.and_then(|t| t.get(name)));
            profile += 1;
            made
        });
        Ok(Tuning {
            rates,
            adult_mood: curves(ADULT_MOOD)?,
            child_mood: curves(CHILD_MOOD)?,
        })
    }

    /// The constants Find Best Interaction works with
    /// (`crate::autonomy::Constants`): the global file's tuning table 2,
    /// read by name, with the original's default for each name the table
    /// lacks.
    ///
    /// The original reads them once (0x459120): it looks each name up
    /// ignoring the case of A to Z (0x4131f4), adds a missing one with its
    /// default, and stores the values at 0x6c4384 to 0x6c4d94. The
    /// random selection count is stored as a whole number, truncated
    /// (`__ftol`). Names, addresses and defaults are the old prototype's
    /// (legacy-final:crates/sims-vm/src/autonomy_constants.rs, `SPECS`). The
    /// values read here were compared with the stored ones in a memory
    /// image of the original (`docs/decisions/`).
    pub fn autonomy_constants(&self) -> crate::autonomy::Constants {
        let global = self.libraries.get(&self.global);
        if let Some(cached) = global
            .and_then(|l| l.cached_tuning.as_ref())
            .and_then(|c| c.autonomy_constants)
        {
            return cached;
        }
        compute_autonomy_constants(global)
    }

    /// A person's score curves: the curves Find Best Interaction weighs
    /// its motives with. They are the entries of a string table, one per
    /// motive in `crate::autonomy::SCORE_MOTIVES` order, each holding up
    /// to four points ([`sims_sim::motives::Curve::parse`]). `global` and
    /// `table` say which table ([`crate::curve_table`]); a table that is
    /// not the global file's is the person's own file's, `resource`.
    ///
    /// The order and the four points are the old prototype's
    /// (`Tuning::from_program` in legacy-final:crates/sims-vm/src/motives.rs).
    /// The curves read here were compared, point for point, with people's
    /// curves in a memory image of the original (`docs/decisions/`).
    pub fn score_curves(
        &self,
        global: bool,
        resource: usize,
        table: u16,
    ) -> std::result::Result<Vec<sims_sim::motives::Curve>, String> {
        self.score_curves_ref(global, resource, table)
            .map(Cow::into_owned)
    }

    /// Borrowing variant of [`Self::score_curves`] returning precomputed
    /// curves by reference when linked via [`Self::link_with_pool`].
    pub fn score_curves_ref(
        &self,
        global: bool,
        resource: usize,
        table: u16,
    ) -> std::result::Result<Cow<'_, [sims_sim::motives::Curve]>, String> {
        let file = if global { self.global } else { resource };
        let library = self
            .libraries
            .get(&file)
            .ok_or_else(|| format!("resource {file} has no string table {table}"))?;
        if let Some(cached) = library
            .cached_tuning
            .as_ref()
            .and_then(|c| c.score_curves.get(&table))
        {
            return Ok(Cow::Borrowed(cached.as_slice()));
        }
        let strings = library
            .strings
            .get(&table)
            .ok_or_else(|| format!("resource {file} has no string table {table}"))?;
        parse_score_curves(strings, table).map(Cow::Owned)
    }

    /// Resolves a tree ID for code running on behalf of the object whose
    /// file is `owner`: 256..=4095 are global, 4096..=8191 the object's own,
    /// and 8192..=9000 (`0x2000..=0x2328`) its semi-global file's (`0x402154`
    /// returns null above `0x2328`). Calls made from inside a global or
    /// semi-global tree still resolve from the object's file.
    pub fn tree(&self, owner: usize, id: u16) -> Tree<'_> {
        let resource = match id {
            0..=255 => return Tree::Primitive(id),
            256..=4095 => self.global,
            4096..=8191 => owner,
            8192..=9000 => match self.semi_globals.get(&owner).copied().flatten() {
                Some(resource) => resource,
                None => return Tree::Missing,
            },
            _ => return Tree::Missing,
        };
        match self
            .libraries
            .get(&resource)
            .and_then(|l| l.behaviors.get(&id))
        {
            Some(behavior) => Tree::Behavior(resource, behavior),
            None => Tree::Missing,
        }
    }

    /// A tuning constant, addressed as BCON table (high 9 bits) and entry
    /// (low 7 bits): tables 0..64 are the object's own BCONs from 4096,
    /// 64..128 its semi-global's from 8192, and 128..192 the global ones
    /// from 256.
    pub fn constant(&self, owner: usize, address: u16) -> Option<i16> {
        let table = address >> 7;
        let entry = usize::from(address & 127);
        let (resource, id) = match table {
            0..=63 => (owner, table + 4096),
            64..=127 => (
                self.semi_globals.get(&owner).copied().flatten()?,
                table - 64 + 8192,
            ),
            128..=191 => (self.global, table - 128 + 256),
            _ => return None,
        };
        self.libraries
            .get(&resource)?
            .constants
            .get(&id)?
            .get(entry)
            .copied()
    }

    /// An object definition's words, by the resource and OBJD chunk ID that
    /// hold it.
    pub fn definition(&self, resource: usize, chunk: u16) -> Option<&[i16; DEFINITION_WORDS]> {
        self.libraries.get(&resource)?.definitions.get(&chunk)
    }

    /// The interaction table an object definition uses: the TTAB its word 7
    /// names, in its own file or else its semi-global file. A tile of a
    /// multi-tile object whose word 7 is -1 uses its group's catalog
    /// definition's table (0x45726a, 0x43ae0a). Ok(None) is no table.
    ///
    /// Ported from the old prototype (legacy-final:crates/sims-content/src/vm.rs:448-490).
    pub fn interactions(
        &self,
        resource: usize,
        chunk: u16,
    ) -> std::result::Result<Option<&InteractionTable>, String> {
        let Some(library) = self.libraries.get(&resource) else {
            return Err(format!("resource {resource} is not linked"));
        };
        let Some(words) = library.definitions.get(&chunk) else {
            return Err(format!("resource {resource} has no OBJD #{chunk}"));
        };
        let mut table = words[7];
        if table == -1 {
            table = (words[10] != 0)
                .then(|| group_master(library, words))
                .flatten()
                .map_or(0, |parent| parent[7]);
        }
        if table <= 0 {
            return Ok(None);
        }
        let id = table as u16;
        let semi_global = self.semi_globals.get(&resource).copied().flatten();
        let found = library.interactions.get(&id).or_else(|| {
            self.libraries
                .get(&semi_global?)
                .and_then(|l| l.interactions.get(&id))
        });
        match found {
            None => Ok(None),
            Some(Some(table)) => Ok(Some(table)),
            Some(None) => Err(format!(
                "TTAB #{id} for OBJD #{chunk} of resource {resource} has no reader"
            )),
        }
    }

    /// The definition an object's definition stands for (0x45728d, through
    /// 0x43ae0a): itself when its word 10 (the group) is 0; otherwise the
    /// first definition of its file, in the file's order, of the same
    /// group whose word 11 is -1 (0x43adf7), the group's master. Ok(None)
    /// is a tile whose group has no master, for which the original's
    /// callers read through a null pointer.
    pub fn master_definition(
        &self,
        resource: usize,
        chunk: u16,
    ) -> std::result::Result<Option<&[i16; DEFINITION_WORDS]>, String> {
        let Some(library) = self.libraries.get(&resource) else {
            return Err(format!("resource {resource} is not linked"));
        };
        let Some(words) = library.definitions.get(&chunk) else {
            return Err(format!("resource {resource} has no OBJD #{chunk}"));
        };
        if words[10] == 0 {
            return Ok(Some(words));
        }
        Ok(group_master(library, words))
    }

    /// How many objects an object definition's slots can hold: the kind 0
    /// entries of the SLOT chunk its word 20 names, or none when the file
    /// has no such chunk or word 20 is 0 (0x431aaf, 0x431afb skips
    /// 0x46e2d1).
    pub fn containers(&self, resource: usize, chunk: u16) -> usize {
        let Some(library) = self.libraries.get(&resource) else {
            return 0;
        };
        library
            .definitions
            .get(&chunk)
            .and_then(slot_chunk)
            .and_then(|slots| library.containers.get(&slots))
            .copied()
            .unwrap_or(0)
    }

    /// The SLOT entries an object definition's word 20 names, or none when
    /// the file has no such chunk or word 20 is 0 (0x431afb skips the SLOT
    /// parse, 0x46e2d1). Each entry is as 1.91's reader (0x46e0de) leaves
    /// it: a chunk older than version 10 is converted when the library
    /// loads (proximities, gradient, the facing and its flags, and the
    /// constructor's defaults before version 5).
    pub fn slots(&self, resource: usize, chunk: u16) -> &[sims_formats::execution::Slot] {
        self.libraries
            .get(&resource)
            .and_then(|library| {
                let slots = slot_chunk(library.definitions.get(&chunk)?)?;
                library.slots.get(&slots)
            })
            .map_or(&[], Vec::as_slice)
    }

    /// Routing slot `index` of an object definition, with its index in the
    /// SLOT chunk: an object's routing slot table (+0x13c) holds the
    /// chunk's entries of kind 3, in order, each with its index plus one
    /// as its number (the SLOT parse at construction, 0x46e2d1). None
    /// when there is no such entry.
    pub fn routing_slot(
        &self,
        resource: usize,
        chunk: u16,
        index: usize,
    ) -> Option<(usize, &sims_formats::execution::Slot)> {
        self.slots(resource, chunk)
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.kind == ROUTING_SLOT)
            .nth(index)
    }

    /// The lot's global routing slot `index`, with its index in the SLOT
    /// chunk: the lot's table (+0x9c) holds the kind 3 entries of SLOT 100
    /// of the global file, in order, as an object's table holds its type's
    /// (made as the lot loads, 0x440635 and 0x4430e9). None when there is
    /// no such entry.
    pub fn global_routing_slot(
        &self,
        index: usize,
    ) -> Option<(usize, &sims_formats::execution::Slot)> {
        self.libraries
            .get(&self.global)?
            .slots
            .get(&GLOBAL_SLOT_CHUNK)?
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.kind == ROUTING_SLOT)
            .nth(index)
    }

    /// The type attribute records the catalog makes, all zero: one for
    /// every definition whose word 90 asks for a number of words, in
    /// catalog order, two definitions with one GUID included (0x43ba52,
    /// 0x455f09). A count outside 0..32000 makes a record with no words.
    /// Every catalog definition must be linked.
    ///
    /// Ported from the old prototype (`resource_storage` in
    /// legacy-final:crates/sims-content/src/object_catalog/household.rs). A definition
    /// whose word 91 has bit 1 set wants its words cleared for each lot.
    /// When the original does that is not known, so one is an error; the
    /// Complete Collection has none.
    pub fn type_attributes(&self, catalog: &Catalog) -> Result<Vec<TypeAttributes>> {
        let mut records = Vec::new();
        for object in &catalog.objects {
            let words = self
                .definition(object.resource, object.chunk)
                .ok_or(Error::MissingDefinition(object.guid))?;
            records.extend(type_attribute_record(object.guid, words)?);
        }
        Ok(records)
    }

    /// The tree with a name, looked up for an object whose file is
    /// `owner` (0x4021f2): in that file, then its semi-global file, then
    /// the global file, first by the exact name and then ignoring case.
    /// Returns the tree's ID, or None. Two trees with the name in one file
    /// are an error: which one the original takes is not known.
    pub fn named_tree(&self, owner: usize, name: &str) -> std::result::Result<Option<u16>, String> {
        let files = [
            Some(owner),
            self.semi_globals.get(&owner).copied().flatten(),
            Some(self.global),
        ];
        for exact in [true, false] {
            for file in files.into_iter().flatten() {
                let Some(library) = self.libraries.get(&file) else {
                    continue;
                };
                let mut found = library.names.iter().filter(|(_, label)| {
                    if exact {
                        label.as_str() == name
                    } else {
                        label.eq_ignore_ascii_case(name)
                    }
                });
                if let Some((&id, _)) = found.next() {
                    if found.next().is_some() {
                        return Err(format!("two trees are named {name:?} in one file"));
                    }
                    return Ok((id != 0).then_some(id));
                }
            }
        }
        Ok(None)
    }

    /// The tree an object's callback names, or 0 when it names none.
    pub fn callback(&self, object: &Object, callback: Callback) -> u16 {
        self.libraries
            .get(&object.resource)
            .and_then(|l| l.callbacks.get(&object.chunk))
            .and_then(|table| table.get(callback as usize))
            .map_or(0, |f| f.action)
    }

    /// The original's behavior signature (0x4026ed): the root tree's
    /// revision shifted left 16, plus the revision of every distinct tree
    /// reachable from the root through calls, the root included. Missing
    /// trees add nothing, and the sum wraps.
    pub fn signature(&self, owner: usize, root: u16) -> u32 {
        let revision = |id| match self.tree(owner, id) {
            Tree::Behavior(_, behavior) => behavior.revision,
            _ => 0,
        };
        let mut value = revision(root).wrapping_shl(16);
        let mut seen = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            value = value.wrapping_add(revision(id));
            if let Tree::Behavior(_, behavior) = self.tree(owner, id) {
                for instruction in &behavior.instructions {
                    let target = instruction.opcode & 0x7fff;
                    if target >= 256 {
                        pending.push(target);
                    }
                }
            }
        }
        value
    }
}

/// The SLOT chunk an object definition names, from its word 20 (+0x28).
/// The base constructor reads a SLOT only when that word is not 0
/// (0x431afb skips 0x46e2d1), so a definition whose word 20 is 0 has no
/// container slots (+0x130 holds only record 0) and no routing slots
/// (+0x13c), whatever SLOT 0 of its file holds. Of the installed files,
/// three have such a definition beside a SLOT 0, which holds two
/// container entries.
fn slot_chunk(words: &[i16; DEFINITION_WORDS]) -> Option<u16> {
    (words[20] != 0).then_some(words[20] as u16)
}
