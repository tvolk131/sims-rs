//! Object, string and sound gaps and the callees that keep a tree from being proven.

use super::*;

impl Model {
    /// Why tree `t`, proven by its code, still may not behave the same in the rebuilt
    /// object, where no other spelling of it helps:
    /// - it is labelled differently (a lifecycle block is named after its kind), which
    ///   Run Tree By Name may see;
    /// - it runs a tree by name, and the rebuilt file's tree labels differ;
    /// - it is the object's `init`/`main`, and the rebuilt object's entry runs another
    ///   tree (a plain tree written for it gets a compiler-made block);
    /// - the rebuilt object links another semi-global file, which any of its trees may
    ///   reach (semi-global calls and constants, and global trees, which run with this
    ///   object as their owner);
    /// - the rebuilt file drops this file's non-private trees or constant tables, which
    ///   its trees reach when it is another object's global or semi-global file;
    /// - it may read an object definition's words ([`definition_read`]) and the rebuilt
    ///   object's definitions differ;
    /// - it may run object callbacks or read a callback table ([`runs_callbacks`],
    ///   [`reads_callback_table`]) and the rebuilt object's callback tables differ.
    pub(super) fn object_gap(&self, t: &TreeModel, recompiled: &RecompiledFile) -> Option<String> {
        let b = recompiled.trees.get(&t.id)?;
        if b.label != t.original.label {
            return Some(format!(
                "the rebuilt tree is labelled {:?}, not {:?}, which Run Tree By Name may see",
                b.label, t.original.label
            ));
        }
        if self.original_lookup.glob != recompiled.lookup.glob {
            return Some(
                "the rebuilt object links another semi-global file, which its trees reach \
                 through semi-global calls and constants and the global trees they call"
                    .to_owned(),
            );
        }
        let foreign = |of: &BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>| {
            of.iter()
                .filter(|(key, _)| foreign_code(key))
                .map(|(key, data)| (*key, data.clone()))
                .collect::<Vec<_>>()
        };
        let dropped = foreign(&self.original_resources);
        if dropped != foreign(&recompiled.resources) {
            let names: Vec<String> = dropped
                .iter()
                .map(|((tag, id), _)| format!("{} {id}", String::from_utf8_lossy(tag)))
                .collect();
            return Some(format!(
                "the rebuilt file does not keep this file's non-private code ({}), which its \
                 trees reach by number or by name when it is another object's global or \
                 semi-global file",
                names.join(", ")
            ));
        }
        let callbacks = || match (&self.original_callbacks, &recompiled.callbacks) {
            (Some(a), Some(b)) => Some(a.tables == b.tables),
            _ => None,
        };
        let definitions_differ = self.original_definitions.is_none()
            || self.original_definitions != recompiled.definitions;
        let object_type_differs = definition_word_differs(
            self.original_definitions.as_deref(),
            recompiled.definitions.as_deref(),
            OBJECT_TYPE_WORD,
        );
        for i in &t.original.instructions {
            let differs = match definition_read(i) {
                DefinitionRead::None => false,
                DefinitionRead::ObjectType => object_type_differs,
                DefinitionRead::Any => definitions_differ,
            };
            if differs {
                return Some(
                    "may read an object definition's words (through an operand, or its object \
                     type, as Get Distance To and a person write do), which the rebuilt \
                     object's definitions give differently"
                        .to_owned(),
                );
            }
            if (runs_callbacks(i) || reads_callback_table(i)) && callbacks() != Some(true) {
                return Some(
                    "may run object callbacks or read a callback table (creating, moving or \
                     removing an object, building a portrait person, cancelling an action or \
                     finding the best object), which the rebuilt object's tables give differently"
                        .to_owned(),
                );
            }
            let names = self.names_run(i, &self.original_strings);
            if names != self.names_run(i, &recompiled.strings) {
                return Some(
                    "runs a tree by a name the rebuilt object's names table gives differently"
                        .to_owned(),
                );
            }
            if let Some(name) = names
                .iter()
                .find(|n| !self.original_lookup.same_result(&recompiled.lookup, n))
            {
                return Some(match name {
                    TreeName::Known(n) => format!(
                        "runs the tree named {:?} by name, which the rebuilt object may \
                         resolve differently",
                        String::from_utf8_lossy(n)
                    ),
                    TreeName::Unknown | TreeName::Entry(_) => {
                        "runs a tree by a name not known here, which the rebuilt object's tree \
                         labels may resolve differently"
                            .to_owned()
                    }
                });
            }
            if let Some(slot) = functional_callback(i) {
                let (Some(a), Some(b)) = (&self.original_callbacks, &recompiled.callbacks) else {
                    return Some("an object's callback table does not parse".to_owned());
                };
                if a.actions_at(slot) != b.actions_at(slot) {
                    return Some(format!(
                        "runs callback {slot} of an object, which the rebuilt object's callback \
                         tables give another tree"
                    ));
                }
            }
            if self.runs_shared_code(i) && !self.same_owner_environment(recompiled) {
                return Some(
                    "may run code outside this file's private trees (a global or semi-global \
                     tree, a tree found by name, a callback), which may read this object's \
                     data the rebuilt object gives differently"
                        .to_owned(),
                );
            }
        }
        let slots = |c: &Option<Callbacks>| {
            c.as_ref()
                .map(|c| c.by_tree.get(&t.id).cloned().unwrap_or_default())
        };
        match (
            slots(&self.original_callbacks),
            slots(&recompiled.callbacks),
        ) {
            (Some(a), Some(b)) if a == b => None,
            (Some(_), Some(_)) => Some(
                "the rebuilt object's callback tables do not register this tree where the \
                 original's do"
                    .to_owned(),
            ),
            _ => Some("an object's callback table does not parse".to_owned()),
        }
    }

    /// The names instruction `i` may look a tree up by, reading Run Tree By Name's name
    /// from `strings`.
    fn names_run(
        &self,
        i: &sims_formats::behavior::Instruction,
        strings: &BTreeMap<([u8; 4], u16), StringTexts>,
    ) -> Vec<TreeName> {
        if let Some((_, names)) = FIXED_NAME_LOOKUPS.iter().find(|(op, _)| *op == i.opcode) {
            if i.opcode == CREATE_OBJECT && i.operands[5] & CREATE_FROM_RECORD == 0 {
                return Vec::new();
            }
            return names
                .iter()
                .map(|n| TreeName::Known(n.as_bytes().to_vec()))
                .collect();
        }
        if i.opcode != RUN_TREE_BY_NAME {
            return Vec::new();
        }
        if i.operands[4] == 0 {
            // Entry 0 names nothing, in either table.
            return Vec::new();
        }
        // The name comes from whichever text table operand 0 names (`sims-vm`
        // `primitives/named_tree.rs`), not only the tree names table.
        let table = u16::from_le_bytes([i.operands[0], i.operands[1]]);
        let entry = match strings.get(&(*b"STR#", table)) {
            // No table: the VM looks nothing up.
            None => Some(None),
            Some(Ok(texts)) => Some(
                usize::from(i.operands[4])
                    .checked_sub(1)
                    .and_then(|i| texts.get(i))
                    .filter(|n| !n.is_empty())
                    .cloned(),
            ),
            Some(Err(_)) => None,
        };
        if i.operands[2] & 1 != 0 {
            // The global file's table. This file may be the global file, so its own entry
            // must not change either.
            return vec![TreeName::Unknown, TreeName::Entry(entry)];
        }
        match entry {
            // No name: the VM looks nothing up.
            Some(None) => Vec::new(),
            Some(Some(n)) => vec![TreeName::Known(n)],
            None => vec![TreeName::Unknown],
        }
    }

    /// The trees a Run Functional Tree instruction `i` may run in the original: the
    /// action each of this file's definitions has for its function.
    fn functional_callees(
        &self,
        i: &sims_formats::behavior::Instruction,
    ) -> impl Iterator<Item = u16> + '_ {
        functional_callback(i)
            .zip(self.original_callbacks.as_ref())
            .into_iter()
            .flat_map(|(slot, c)| c.actions_at(slot).into_values())
            .filter(|&id| id != 0)
    }

    /// Whether instruction `i` may run code outside this file's private trees, which
    /// the lift does not see:
    /// - a global or semi-global tree, called by number;
    /// - a tree found by name, which may be another file's when this one has no match;
    /// - a callback run by function, from whichever object is the stack object;
    /// - callbacks a primitive runs ([`runs_callbacks`]): a created, moved or
    ///   removed object's, its container's, or a cancelled action's target's (any of
    ///   which may be another object).
    ///
    /// Such code may run on this thread with this object as owner, so it may run any
    /// of this file's trees by name, create an object, or read any of its data.
    fn runs_shared_code(&self, i: &sims_formats::behavior::Instruction) -> bool {
        (i.opcode >= 0x100 && !PRIVATE_TREES.contains(&i.opcode))
            || i.opcode == RUN_FUNCTIONAL_TREE
            || runs_callbacks(i)
            || !self.names_run(i, &self.original_strings).is_empty()
            || self
                .direct_named_callees(i)
                .iter()
                .any(|id| !PRIVATE_TREES.contains(id))
    }

    /// Whether the rebuilt object gives code running with it as owner
    /// ([`Self::runs_shared_code`]) the same environment: every resource as the VM
    /// loads it, tree labels and `GLOB` link, text tables, sounds, definitions and
    /// callback tables. The `GLOB` chunk is compared by the name it links (in
    /// `original_lookup`), as the catalog reads it: its NUL-terminated and length-prefixed
    /// forms link the same file, and no primitive reads its bytes. `OBJf` tables are
    /// compared as the VM reads them ([`callback_slots`]: only the callback table of a
    /// definition reads one, and none reads its trailing empty entries).
    fn same_owner_environment(&self, recompiled: &RecompiledFile) -> bool {
        let read_raw =
            |((tag, _), _): &(&([u8; 4], u16), &Vec<Vec<u8>>)| tag != b"GLOB" && tag != b"OBJf";
        self.original_resources
            .iter()
            .filter(read_raw)
            .eq(recompiled.resources.iter().filter(read_raw))
            && self.original_lookup == recompiled.lookup
            && self.original_strings == recompiled.strings
            && self.original_sounds == recompiled.sounds
            && self.original_definitions.is_some()
            && self.original_definitions == recompiled.definitions
            && self.original_callbacks.is_some()
            && self.original_callbacks.as_ref().map(|c| &c.tables)
                == recompiled.callbacks.as_ref().map(|c| &c.tables)
    }

    /// The trees of this file instruction `i` may run in the original other than by
    /// number: [`Self::direct_named_callees`], and every private tree when it may run
    /// code outside them ([`Self::runs_shared_code`]).
    fn named_callees(&self, i: &sims_formats::behavior::Instruction) -> Vec<u16> {
        let mut out = self.direct_named_callees(i);
        if self.runs_shared_code(i) {
            out.extend(
                self.original_lookup
                    .names
                    .keys()
                    .copied()
                    .filter(|id| PRIVATE_TREES.contains(id)),
            );
        }
        out
    }

    /// The trees of this file instruction `i` may run by name in the original (the tree
    /// each name finds here, or every tree for a name not known here), by function, or
    /// or as callbacks a primitive runs ([`runs_callbacks`]).
    fn direct_named_callees(&self, i: &sims_formats::behavior::Instruction) -> Vec<u16> {
        let mut out = Vec::new();
        for name in self.names_run(i, &self.original_strings) {
            match name {
                TreeName::Known(n) => out.extend(self.original_lookup.local_hit(&n)),
                TreeName::Unknown => out.extend(self.original_lookup.names.keys().copied()),
                TreeName::Entry(_) => {}
            }
        }
        out.extend(self.functional_callees(i));
        if runs_callbacks(i)
            && let Some(c) = &self.original_callbacks
        {
            // The object whose callbacks run may be one of this file's definitions.
            out.extend(c.by_tree.keys().copied());
        }
        out
    }

    /// Whether `tree` sees the same constants, attribute count and callee shapes in the
    /// recompiled file as in the original (constants as [`live_context`] normalizes
    /// them).
    pub(super) fn same_context_for(&self, tree: &BhavChunk, recompiled: &RecompiledFile) -> bool {
        let (a, b) = (&self.ctx_original, &recompiled.ctx);
        let callee = |c: &LiveContext, id: u16| {
            (
                c.callee_arities.as_ref().and_then(|m| m.get(&id).copied()),
                c.argless_callees.as_ref().map(|s| s.contains(&id)),
            )
        };
        a.my_attribute_count == b.my_attribute_count
            && self.attributes == recompiled.attributes
            && a.local_bcons == b.local_bcons
            && tree
                .instructions
                .iter()
                .filter(|i| i.opcode >= 0x100)
                .all(|i| callee(a, i.opcode) == callee(b, i.opcode))
    }

    /// Why `tree`'s strings may differ: a Show String (21) or Set Action String (50)
    /// naming a `STR#` table, or a private Dialog (36, `STR#` 301), whose table the
    /// recompiled object does not reproduce (its texts, per language, in order).
    pub(super) fn string_gap(
        &self,
        tree: &BhavChunk,
        recompiled: &RecompiledFile,
    ) -> Option<String> {
        tree.instructions
            .iter()
            .filter_map(string_table_read)
            .find(|&id| {
                STRING_TAGS.iter().any(|tag| {
                    let key = (**tag, id);
                    self.original_strings.get(&key) != recompiled.strings.get(&key)
                })
            })
            .map(|id| format!("reads STR# {id}, which the decompiled object does not reproduce"))
    }

    /// Why `tree`'s sounds may differ: a Play Sound Event (primitive 23) naming an FWAV
    /// whose event the recompiled object does not reproduce.
    pub(super) fn sound_gap(
        &self,
        tree: &BhavChunk,
        recompiled: &RecompiledFile,
    ) -> Option<String> {
        tree.instructions
            .iter()
            .filter(|i| i.opcode == PLAY_SOUND)
            .map(|i| u16::from_le_bytes([i.operands[0], i.operands[1]]))
            .find(|id| self.original_sounds.get(id) != recompiled.sounds.get(id))
            .map(|id| match self.sounds_skipped.get(&id) {
                Some(why) => format!("plays sound {id}: {why}"),
                None => format!("plays sound {id}, which the decompiled object does not reproduce"),
            })
    }

    pub(super) fn resources_not_reproduced(&self, recompiled: &RecompiledFile) -> Vec<String> {
        self.original_resources
            .iter()
            .filter(|(key, data)| recompiled.resources.get(key) != Some(*data))
            .map(|((tag, id), _)| {
                if tag == b"OBJD"
                    && let Some(v) = self.variants.iter().find(|v| v.objd_id == *id)
                {
                    return format!("OBJD {id} (variant \"{}\")", v.name);
                }
                format!("{} {id}", String::from_utf8_lossy(tag))
            })
            .collect()
    }

    /// The fields of a `variant` member, or why it cannot be written this round.
    pub(super) fn variant_fields(
        &self,
        v: &VariantModel,
        plan: &Plan,
    ) -> std::result::Result<Vec<String>, String> {
        if let Some(why) = &plan.variants_off {
            return Err(why.clone());
        }
        let mut fields = vec![
            format!("guid: {}", hex_u32(v.guid)),
            format!("price: {}", v.price),
        ];
        if let Some(d) = &v.description {
            fields.push(format!("description: \"{d}\""));
        }
        for (role, id, primary) in [
            ("init", v.init, self.primary_init),
            ("main", v.main, self.primary_main),
        ] {
            let tree = self.tree(id).filter(|t| t.omitted.is_none());
            let block = tree.and_then(|t| t.lifecycle.filter(|_| !plan.standalone.contains(&id)));
            if id == primary && (tree.is_none() || block.is_some()) {
                // The variant inherits the object's own init/main.
                continue;
            }
            match (tree, block) {
                (Some(t), None) if t.original.args <= 4 => {
                    fields.push(format!("{role}: {}", t.ident));
                }
                (Some(t), None) => {
                    return Err(format!(
                        "its {role} tree {id} takes {} arguments",
                        t.original.args
                    ));
                }
                (Some(_), Some(kind)) => {
                    return Err(format!(
                        "its {role} tree {id} is written as the object's {} block",
                        kind.keyword()
                    ));
                }
                (None, _) => {
                    return Err(format!(
                        "its {role} tree {id} is not a written private tree"
                    ));
                }
            }
        }
        Ok(fields)
    }

    /// Marks tree `id` as not writable at any level. Returns `false` if it already was.
    pub(super) fn omit(&mut self, id: u16, message: &str) -> bool {
        match self.trees.iter_mut().find(|t| t.id == id) {
            Some(t) if t.omitted.is_none() => {
                t.omitted = Some(format!(
                    "it does not compile at any level: {}",
                    message.lines().next().unwrap_or_default()
                ));
                true
            }
            _ => false,
        }
    }
}

impl Model {
    /// A tree is only as proven as the private trees it calls: a proven caller of a tree
    /// that is not proven (or that the original lacks but the recompiled object has, such
    /// as v2's own `init`) becomes inconclusive. Repeats until callers of callers settle.
    pub(super) fn propagate_unproven_callees(
        &self,
        trees: &mut [DecompiledTree],
        recompiled: &RecompiledFile,
    ) {
        let proven = |c: &TreeCheck| matches!(c, TreeCheck::Identical | TreeCheck::Equivalent);
        loop {
            let status: BTreeMap<u16, bool> =
                trees.iter().map(|t| (t.id, proven(&t.check))).collect();
            let mut changed = false;
            for (t, model) in trees.iter_mut().zip(&self.trees) {
                if !proven(&t.check) {
                    continue;
                }
                let bad = model.original.instructions.iter().find_map(|ins| {
                    let direct = PRIVATE_TREES.contains(&ins.opcode).then_some(ins.opcode);
                    direct
                        .into_iter()
                        .chain(self.named_callees(ins))
                        .filter(|&callee| callee != t.id)
                        .find(|callee| !match status.get(callee) {
                            Some(&ok) => ok,
                            None => !recompiled.trees.contains_key(callee),
                        })
                });
                if let Some(callee) = bad {
                    t.check = TreeCheck::Inconclusive(format!(
                        "calls tree {callee}, which is not proven the same"
                    ));
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }
}

/// Which words of an object definition an instruction may read as the VM runs it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum DefinitionRead {
    None,
    /// Only the object-type word ([`OBJECT_TYPE_WORD`]).
    ObjectType,
    /// Any word.
    Any,
}

/// Which definition words instruction `i` may read as the VM runs it:
/// - any, through an operand scope that reads one ([`DEFINITION_SCOPES`]) or one that is
///   not modeled;
/// - the object type, as Get Distance To does of the object it measures to (`sims-vm`
///   `distance.rs`: type 7 is no distance), and as a write of person data (scopes 18, 19,
///   30 and 31) does of the running object, whose words 68, 74 and 84 check that type
///   against the portrait table (`memory.rs` `resolve` → `ui_effect.rs`
///   `in_portrait_table`).
///
/// Only the reads a tree's own operands and these primitives make: the VM reads an
/// object's definition in many more places (its animator's flags, placement and routing,
/// creation, dialogs, Set To Next, the end of an update), which no tree's check covers.
pub(super) fn definition_read(i: &sims_formats::behavior::Instruction) -> DefinitionRead {
    let person = |scope: u8| PERSON_SCOPES.contains(&scope);
    let mut read = if i.opcode == GET_DISTANCE_TO {
        DefinitionRead::ObjectType
    } else {
        DefinitionRead::None
    };
    let mut note = |any: bool, object_type: bool| {
        if any {
            read = DefinitionRead::Any;
        } else if object_type && read == DefinitionRead::None {
            read = DefinitionRead::ObjectType;
        }
    };
    if i.opcode == EXPRESSION {
        let (left, right) = (i.operands[6], i.operands[7]);
        note(
            DEFINITION_SCOPES.contains(&left) || DEFINITION_SCOPES.contains(&right),
            person(left),
        );
        return read;
    }
    for u in primitive_frame_uses(i.opcode, &i.operands) {
        match u {
            FrameUse::Read(scope, ..) => note(DEFINITION_SCOPES.contains(&scope), false),
            FrameUse::Dst(scope, ..) => note(DEFINITION_SCOPES.contains(&scope), person(scope)),
            FrameUse::AllLocals(_) => {}
            FrameUse::WholeFrame => note(true, false),
        }
    }
    read
}

/// Whether word `word` of the two files' object definitions may differ for an object the
/// rebuilt file defines: unless both parse, and each GUID the rebuilt file defines the
/// original defines with the same word. The VM finds a definition by GUID, not by chunk
/// ID, and zero-pads it to its full length. A GUID only the original defines (a variant
/// the decompiler drops) names no object of the rebuilt file, so no run of it reads
/// that word there.
pub(super) fn definition_word_differs(
    a: Option<&[(u16, u16, Vec<u8>)]>,
    b: Option<&[(u16, u16, Vec<u8>)]>,
    word: usize,
) -> bool {
    let by_guid = |defs: Option<&[(u16, u16, Vec<u8>)]>| -> Option<Vec<(u32, [u8; 2])>> {
        defs?
            .iter()
            .map(|(_, _, d)| {
                let guid = ObjectDefinition::parse(d).ok()?.guid;
                let at = |k: usize| d.get(word * 2 + k).copied().unwrap_or(0);
                Some((guid, [at(0), at(1)]))
            })
            .collect()
    };
    match (by_guid(a), by_guid(b)) {
        (Some(x), Some(y)) => y.iter().any(|(guid, w)| {
            let mut words = x.iter().filter(|(g, _)| g == guid).map(|(_, v)| v);
            words.next() != Some(w) || words.any(|v| v != w)
        }),
        _ => true,
    }
}

/// Whether instruction `i` may read a callback table through an operand: the stack
/// object's callback scope (35), or a scope that is not modeled.
pub(super) fn reads_callback_table(i: &sims_formats::behavior::Instruction) -> bool {
    if i.opcode == EXPRESSION {
        return i.operands[6] == CALLBACK_SCOPE || i.operands[7] == CALLBACK_SCOPE;
    }
    primitive_frame_uses(i.opcode, &i.operands)
        .into_iter()
        .any(|u| match u {
            FrameUse::Read(scope, ..) | FrameUse::Dst(scope, ..) => scope == CALLBACK_SCOPE,
            FrameUse::AllLocals(_) => false,
            FrameUse::WholeFrame => true,
        })
}
