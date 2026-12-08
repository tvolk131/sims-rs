//! The linked lot: loading the program, definitions, tables and interaction names.

use super::*;

impl Lot {
    pub(super) fn build(file: &TestFile) -> Result<Self> {
        Self::build_with_subject(file, compile_source(&file.subject)?)
    }

    /// [`Lot::build`] with the subject already compiled (`file.subject` is not read): the
    /// inline-test runner's test build ([`crate::test_runner::inline`]).
    pub(super) fn build_with_subject(file: &TestFile, subject: ObjectFile) -> Result<Self> {
        let also = file
            .also
            .iter()
            .map(compile_source)
            .collect::<Result<Vec<_>>>()?;
        let (global_chunks, semi_chunks) = stub_chunks(&file.stubs)?;

        // The files, as the loader sees them: Global.iff at the top, objects in a folder.
        const GLOBAL_FILE: &str = "Global.iff";
        const SEMI_FILE: &str = "Stubs/TestSemiGlobals.iff";
        let object_file = |slug: &str| format!("Objects/{slug}.iff");
        let mut files = BTreeMap::new();
        files.insert(
            GLOBAL_FILE.to_owned(),
            encode_iff_with_rsmp(&global_chunks)?,
        );
        if !semi_chunks.is_empty() {
            files.insert(SEMI_FILE.to_owned(), encode_iff_with_rsmp(&semi_chunks)?);
        }
        for o in std::iter::once(&subject).chain(&also) {
            files.insert(object_file(&o.slug), o.bytes.clone());
        }
        let mut index = Index {
            root: std::path::PathBuf::from("sims-antics-test"),
            mounts: Vec::new(),
            resources: Vec::new(),
            diagnostics: Vec::new(),
        };
        index.add_character_files(&files).map_err(content_error)?;
        let resource_of = |name: &str| {
            index
                .resources
                .iter()
                .position(|r| r.member.is_none() && r.path.ends_with(name))
                .ok_or_else(|| Error::new(format!("the test lot lost its file {name}")))
        };
        let mut catalog = Catalog::build(&index).map_err(content_error)?;
        let global = catalog.global;
        let semi_resource = if semi_chunks.is_empty() {
            None
        } else {
            Some(resource_of(SEMI_FILE)?)
        };

        let pool = ArchivePool::new();
        let mut libraries = BTreeMap::new();
        let load = |res: usize, is_global: bool| {
            sims_vm::load_library(&index, res, is_global, &pool).map_err(|e| {
                Error::new(format!(
                    "sims-vm cannot load {}: {e}",
                    index.resources[res].name()
                ))
            })
        };
        libraries.insert(global, load(global, true)?);
        if let Some(res) = semi_resource {
            libraries.insert(res, load(res, false)?);
        }
        let mut semi_globals = BTreeMap::new();
        let mut slugs = BTreeMap::new();
        let mut subject_resource = 0;
        let mut subject_guid = 0;
        // The objects given `idle_main`: resource, GUID, and the name reports give them.
        let mut idle_objects = Vec::new();
        for (n, o) in std::iter::once(&subject).chain(&also).enumerate() {
            let res = resource_of(&object_file(&o.slug))?;
            let lib = load(res, false)?;
            let guid = match o.guid {
                Some(g) => g,
                None => {
                    let first = lib.definition_order.first().ok_or_else(|| {
                        Error::new(format!("{} has no object definition (OBJD)", o.slug))
                    })?;
                    definition_guid(&lib.definitions[first])
                }
            };
            if catalog.object(guid).is_none_or(|c| c.resource != res) {
                return Err(Error::new(format!(
                    "{}: GUID {guid:#010x} does not resolve to this file (another file \
                     registers it too)",
                    o.slug
                )));
            }
            libraries.insert(res, lib);
            // Semi-global stubs stand in for the file's own semi-global link.
            let semi = semi_resource.or_else(|| catalog.semi_globals.get(&res).copied().flatten());
            if let Some(s) = semi
                && !libraries.contains_key(&s)
            {
                libraries.insert(s, load(s, false)?);
            }
            semi_globals.insert(res, semi);
            slugs.insert(o.slug.clone(), guid);
            if if n == 0 {
                file.idle_main
            } else {
                file.also_idle_main.contains(&o.slug)
            } {
                let owner = if n == 0 { "subject" } else { o.slug.as_str() };
                idle_objects.push((res, guid, owner.to_owned()));
            }
            if n == 0 {
                subject_resource = res;
                subject_guid = guid;
            }
        }

        // The Sim's type: a person definition whose main tree waits for interactions.
        for (guid, what) in [(SIM_GUID, "the test Sim"), (IDLE_GUID, "the idle loop")] {
            if catalog.by_guid.contains_key(&guid) {
                return Err(Error::new(format!(
                    "GUID {guid:#010x} is reserved for {what}"
                )));
            }
        }
        let sim_resource = index.resources.len();
        let mut sim_lib = Library::default();
        for (id, behavior, label) in library_behaviors(SIM_MAIN_SOURCE)? {
            sim_lib.behaviors.insert(id, behavior);
            sim_lib.names.insert(id, label);
        }
        let mut words = [0i16; DEFINITION_WORDS];
        words[9] = 2;
        // Definition word 102 bit 2, which keeps the person's animator from starting its
        // posture's base clip (0x590430, `sims-vm`'s `update_base`), as `sims-vm`'s own
        // fixtures' people have it: the test Sim's type has no animations or profile, so its
        // animator ticks with no layer to play.
        words[102] = 4;
        words[14] = SIM_GUID as u16 as i16;
        words[15] = (SIM_GUID >> 16) as u16 as i16;
        sim_lib.definitions.insert(128, words);
        sim_lib.definition_order.push(128);
        sim_lib.callbacks.insert(
            128,
            vec![
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: 0,
                },
                sims_formats::execution::ObjectFunction {
                    condition: 0,
                    action: SIM_MAIN,
                },
            ],
        );
        libraries.insert(sim_resource, sim_lib);
        semi_globals.insert(sim_resource, None);

        // `idle_main`: the idle loop, the only tree of a library of its own whose one
        // definition no object is made from. A frame running it names that definition's
        // type as its code's owner; every call resolves a private tree in its caller's own
        // file, so nothing in the lot can call it.
        let idle_resource = sim_resource + 1;
        let mut idle_lib = Library::default();
        let mut idle_frame = None;
        for (id, behavior, label) in library_behaviors(IDLE_MAIN_SOURCE)? {
            idle_frame = Some(behavior.frame_dimensions().map_err(|e| {
                Error::new(format!("idle_main: the idle loop cannot be called: {e:?}"))
            })?);
            idle_lib.behaviors.insert(id, behavior);
            idle_lib.names.insert(id, label);
        }
        let idle_frame = idle_frame.expect("the idle loop is one tree");
        let mut words = [0i16; DEFINITION_WORDS];
        words[14] = IDLE_GUID as u16 as i16;
        words[15] = (IDLE_GUID >> 16) as u16 as i16;
        idle_lib.definitions.insert(128, words);
        idle_lib.definition_order.push(128);
        libraries.insert(idle_resource, idle_lib);
        semi_globals.insert(idle_resource, None);
        catalog.by_guid.insert(IDLE_GUID, catalog.objects.len());
        catalog.objects.push(sims_content::Object {
            guid: IDLE_GUID,
            resource: idle_resource,
            chunk: 128,
            kind: 0,
            master: 0,
        });
        catalog.by_guid.insert(SIM_GUID, catalog.objects.len());
        catalog.objects.push(sims_content::Object {
            guid: SIM_GUID,
            resource: sim_resource,
            chunk: 128,
            kind: 2,
            master: 0,
        });

        let program = Program {
            global,
            libraries,
            semi_globals,
            careers: None,
            career_texts_end: true,
            labels_hold_no_token: true,
            zoning: BTreeMap::new(),
            animations: Default::default(),
            people: Default::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: Default::default(),
        };

        // The definitions given `idle_main`: each object's own, with the tiles of its group.
        let mut idle_defs = BTreeMap::new();
        for (res, guid, owner) in idle_objects {
            let def = catalog
                .object(guid)
                .ok_or_else(|| Error::new(format!("{owner}: GUID {guid:#010x} is not loaded")))?;
            for chunk in group_definitions(&program, res, def.chunk) {
                let words = program
                    .definition(res, chunk)
                    .expect("listed by its library");
                idle_defs.insert(
                    (res, chunk),
                    IdleDef {
                        owner: owner.clone(),
                        guid: definition_guid(words),
                    },
                );
            }
        }
        let subject_chunk = catalog
            .object(subject_guid)
            .ok_or_else(|| Error::new("the subject is not in the catalog"))?
            .chunk;
        let subject_group = group_definitions(&program, subject_resource, subject_chunk)
            .into_iter()
            .map(|chunk| (subject_resource, chunk))
            .collect();

        // Interaction names: each definition's effective TTAB (its own, or its group
        // master's for a tile whose word 7 is -1; in its file or its semi-global file),
        // named by the TTAs of the same ID in the file that holds the table.
        let mut bytes_of = BTreeMap::new();
        for (name, bytes) in &files {
            bytes_of.insert(resource_of(name)?, bytes.as_slice());
        }
        let mut menus = BTreeMap::new();
        let mut labels = BTreeMap::new();
        let attr_names = std::iter::once(&subject)
            .chain(&also)
            .map(|o| (o.slug.clone(), o.attr_names.clone()))
            .collect();
        for o in std::iter::once(&subject).chain(&also) {
            let res = resource_of(&object_file(&o.slug))?;
            for (chunk, (names, shown)) in interaction_names(&program, res, &bytes_of)? {
                menus.insert((res, chunk), names);
                labels.insert((res, chunk), shown);
            }
        }

        Ok(Self {
            program,
            catalog,
            subject_guid,
            subject_resource,
            subject_attr_names: subject.attr_names,
            attr_names,
            slugs,
            menus,
            labels,
            subject_group,
            idle_defs,
            idle_frame,
        })
    }

    /// The subject's tree with this ID or label: its own file first, then the stubs.
    pub(super) fn tree(&self, r: &TreeRef) -> Result<u16> {
        match r {
            TreeRef::Id(id) => Ok(*id),
            TreeRef::Label(label) => {
                let mut libs = vec![self.subject_resource, self.program.global];
                if let Some(Some(s)) = self.program.semi_globals.get(&self.subject_resource) {
                    libs.push(*s);
                }
                for res in libs {
                    let Some(lib) = self.program.libraries.get(&res) else {
                        continue;
                    };
                    let ids: Vec<u16> = lib
                        .names
                        .iter()
                        .filter(|(_, n)| *n == label)
                        .map(|(id, _)| *id)
                        .collect();
                    match ids.as_slice() {
                        [] => {}
                        [id] => return Ok(*id),
                        many => {
                            return Err(Error::new(format!(
                                "tree label \"{label}\" names trees {many:?}; give the ID"
                            )));
                        }
                    }
                }
                let known: Vec<&str> = self.program.libraries[&self.subject_resource]
                    .names
                    .values()
                    .map(String::as_str)
                    .collect();
                Err(Error::new(format!(
                    "no tree labelled \"{label}\" (the subject has: {})",
                    known.join(", ")
                )))
            }
        }
    }

    /// The subject's own definition: its resource and OBJD chunk.
    fn subject_definition(&self) -> Result<(usize, u16)> {
        let def = self
            .catalog
            .object(self.subject_guid)
            .ok_or_else(|| Error::new("the subject is not in the catalog"))?;
        Ok((def.resource, def.chunk))
    }

    /// The subject's interaction entry with this name, from its own definition's table: its
    /// menu number, check tree, and action tree.
    pub(super) fn interaction(&self, name: &str) -> Result<(u32, u16, u16)> {
        let (resource, chunk) = self.subject_definition()?;
        let empty = BTreeMap::new();
        let names = self.menus.get(&(resource, chunk)).unwrap_or(&empty);
        let menu = names
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(m, _)| *m)
            .ok_or_else(|| {
                Error::new(format!(
                    "the subject has no interaction \"{name}\" (it has: {})",
                    names
                        .values()
                        .map(|n| format!("\"{n}\""))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })?;
        let table = self
            .program
            .interactions(resource, chunk)
            .map_err(Error::new)?
            .ok_or_else(|| Error::new("the subject has no interaction table"))?;
        let entry = table
            .interactions
            .iter()
            .find(|i| i.string_index == menu)
            .ok_or_else(|| Error::new(format!("no TTAB entry for menu number {menu}")))?;
        Ok((menu, entry.test, entry.action))
    }

    /// Whether the subject's definition, or a tile of its group, names an interaction
    /// `name`, by its TTAs name or by a name the game's menu shows for it (a pie menu on a
    /// multi-tile object may offer another tile's entry). Other definitions of the file are
    /// not the subject's menu.
    pub(super) fn menu_names_interaction(&self, name: &str) -> bool {
        self.subject_group.iter().any(|def| {
            self.menus
                .get(def)
                .is_some_and(|names| names.values().any(|n| n == name))
                || self.labels.get(def).is_some_and(|labels| {
                    labels.iter().any(|(&menu, l)| {
                        l.shown(menu, false) == name || l.shown(menu, true) == name
                    })
                })
        })
    }

    fn attr_index(&self, key: &AttrKey) -> Result<u16> {
        match key {
            AttrKey::Index(i) => Ok(*i),
            AttrKey::Name(n) => self.subject_attr_names.get(n).copied().ok_or_else(|| {
                if self.subject_attr_names.is_empty() {
                    Error::new(format!(
                        "attribute '{n}': the subject has no named states (name attributes by \
                         index)"
                    ))
                } else {
                    Error::new(format!(
                        "the subject has no state '{n}' (it has: {})",
                        self.subject_attr_names
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                }
            }),
        }
    }

    pub(super) fn attr_label(&self, key: &AttrKey, index: u16) -> String {
        match key {
            AttrKey::Index(i) => match self.subject_attr_names.iter().find(|(_, v)| **v == *i) {
                Some((n, _)) => format!("attrs.{i} ({n})"),
                None => format!("attrs.{i}"),
            },
            AttrKey::Name(n) => format!("attrs.{n} (attr[{index}])"),
        }
    }

    /// Resolves a table of attribute keys to indices, refusing two keys for one attribute
    /// (a state name and its index: the table would keep one value and drop the other).
    pub(super) fn attr_indices<'k>(
        &self,
        map: &'k BTreeMap<AttrKey, i16>,
        what: &str,
    ) -> Result<Vec<(&'k AttrKey, u16, i16)>> {
        let mut seen: BTreeMap<u16, &AttrKey> = BTreeMap::new();
        let mut out = Vec::new();
        for (key, &v) in map {
            let i = self.attr_index(key)?;
            if let Some(prev) = seen.insert(i, key) {
                return Err(Error::new(format!(
                    "{what}: '{prev}' and '{key}' both set attribute {i}; give it once"
                )));
            }
            out.push((key, i, v));
        }
        Ok(out)
    }

    /// Whether the entry with menu number `menu` of `target`'s table runs at once (TTAB
    /// flag 4), as `sims-vm`'s `pick` decides (0x45d235); None when the table has no such
    /// entry.
    pub(super) fn runs_at_once(&self, world: &World, target: i16, menu: i32) -> Option<bool> {
        let guid = world.objects.get(&u16::try_from(target).ok()?)?.guid;
        let def = self.catalog.object(guid)?;
        let table = self.program.interactions(def.resource, def.chunk).ok()??;
        let menu = u32::try_from(menu).ok()?;
        table
            .interactions
            .iter()
            .find(|i| i.string_index == menu)
            .map(|i| i.flags & AT_ONCE != 0)
    }

    /// The name the pie menu shows for `entry`, as `sims-game`'s menu names it: the one a
    /// check tree gave it (Add/Change Action String), or else (an empty one too) its TTAs
    /// name, "Interaction" and its menu number for a blank or missing one, with "*" before
    /// a debug entry's (0x41f167, [`EntryLabel::shown`]).
    pub(super) fn displayed_name(&self, world: &World, entry: &MenuEntry) -> Option<String> {
        if let Some(name) = entry.name.clone().filter(|n| !n.is_empty()) {
            return Some(name);
        }
        let guid = world
            .objects
            .get(&u16::try_from(entry.action.target).ok()?)?
            .guid;
        let def = self.catalog.object(guid)?;
        let menu = u32::try_from(entry.action.table_index).ok()?;
        // The offer to join keeps its entry's stored name unless a check named it.
        let joins = entry.action.join == JOINS && entry.name.is_none();
        Some(
            self.labels
                .get(&(def.resource, def.chunk))?
                .get(&menu)?
                .shown(menu, joins),
        )
    }

    /// The name of menu number `menu` in the table of `target`'s own definition.
    pub(super) fn menu_name(&self, world: &World, target: i16, menu: i32) -> Option<String> {
        let guid = world.objects.get(&u16::try_from(target).ok()?)?.guid;
        let def = self.catalog.object(guid)?;
        self.menus
            .get(&(def.resource, def.chunk))?
            .get(&u32::try_from(menu).ok()?)
            .cloned()
    }
}

/// An object definition's GUID (words 14 and 15).
fn definition_guid(words: &[i16; DEFINITION_WORDS]) -> u32 {
    u32::from(words[14] as u16) | (u32::from(words[15] as u16) << 16)
}

/// The definitions of `res` one creation of definition `chunk` makes: itself, or for a tile
/// of a multi-tile object (word 10, its group's ID, not 0) every definition of the file in
/// its group (the factory makes the whole group: `sims-vm`'s `group_plan`, 0x440b2d).
fn group_definitions(program: &Program, res: usize, chunk: u16) -> Vec<u16> {
    let Some(lib) = program.libraries.get(&res) else {
        return vec![chunk];
    };
    let group = lib.definitions.get(&chunk).map_or(0, |w| w[10]);
    if group == 0 {
        return vec![chunk];
    }
    lib.definition_order
        .iter()
        .copied()
        .filter(|c| lib.definitions.get(c).is_some_and(|w| w[10] == group))
        .collect()
}

/// Where a definition's interaction table is, as `Program::interactions` finds it: the
/// resource holding the TTAB and its ID. Word 7 names the table; a tile whose word 7 is -1
/// uses its group master's (0x45726a, 0x43ae0a). The table is in the definition's own file,
/// or else in its semi-global file.
fn table_source(program: &Program, res: usize, chunk: u16) -> Option<(usize, u16)> {
    let words = program.definition(res, chunk)?;
    let mut id = words[7];
    if id == -1 {
        id = (words[10] != 0)
            .then(|| program.master_definition(res, chunk).ok().flatten())
            .flatten()
            .map_or(0, |master| master[7]);
    }
    let id = u16::try_from(id).ok().filter(|&id| id != 0)?;
    if program.libraries.get(&res)?.interactions.contains_key(&id) {
        return Some((res, id));
    }
    let semi = program.semi_globals.get(&res).copied().flatten()?;
    program
        .libraries
        .get(&semi)?
        .interactions
        .contains_key(&id)
        .then_some((semi, id))
}

/// Each definition's interaction names, by OBJD chunk and menu number: its effective table
/// ([`table_source`]), named by the TTAs of the table's ID in the file that holds it; and
/// what the game's menu shows for each of the table's entries ([`EntryLabel`]).
#[allow(clippy::type_complexity)]
fn interaction_names(
    program: &Program,
    res: usize,
    bytes_of: &BTreeMap<usize, &[u8]>,
) -> Result<BTreeMap<u16, (BTreeMap<u32, String>, BTreeMap<u32, EntryLabel>)>> {
    let mut parsed: BTreeMap<usize, Iff> = BTreeMap::new();
    let mut by_definition = BTreeMap::new();
    let lib = &program.libraries[&res];
    for &chunk in &lib.definition_order {
        let mut out = BTreeMap::new();
        let mut shown = BTreeMap::new();
        let table = match program.interactions(res, chunk) {
            Ok(Some(table)) => table,
            Ok(None) => continue,
            Err(e) => return Err(Error::new(e)),
        };
        let (holder, id) = table_source(program, res, chunk).ok_or_else(|| {
            Error::new(format!(
                "OBJD #{chunk}: sims-vm finds an interaction table the runner cannot locate"
            ))
        })?;
        let iff = match parsed.entry(holder) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let bytes = bytes_of.get(&holder).ok_or_else(|| {
                    Error::new(format!(
                        "OBJD #{chunk}: its interaction table's file is not one the runner \
                         loaded"
                    ))
                })?;
                e.insert(Iff::parse(bytes.to_vec()).map_err(|e| Error::new(e.to_string()))?)
            }
        };
        let ttas = iff
            .get(b"TTAs", id)
            .and_then(|c| StringTable::parse(iff.data(c)).ok());
        for entry in &table.interactions {
            let name = ttas
                .as_ref()
                .and_then(|t| t.get(entry.string_index as usize, LANGUAGE));
            if let Some(name) = name {
                out.entry(entry.string_index)
                    .or_insert_with(|| name.to_owned());
            }
            shown
                .entry(entry.string_index)
                .or_insert_with(|| EntryLabel {
                    label: name.filter(|n| !n.trim().is_empty()).map(str::to_owned),
                    strings: ttas.is_some(),
                    debug: entry.flags & DEBUG != 0,
                });
        }
        by_definition.insert(chunk, (out, shown));
    }
    Ok(by_definition)
}
