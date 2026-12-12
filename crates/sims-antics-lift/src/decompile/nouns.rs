//! Nouns: slots, locals, values, handles and places.

use super::*;

impl Translator<'_> {
    /// A slot operand of `drop_onto`: a number, or the tree parameter that holds it.
    pub(super) fn slot_spec(&self, spec: &SlotSpec) -> Option<String> {
        match spec {
            SlotSpec::Literal(n) => Some(n.to_string()),
            SlotSpec::Param(p) => self.param_slot(*p),
        }
    }

    /// `param[p]`, which a slot argument reads by index. Inside an animation handler too:
    /// the argument names the parameter by index, not the handler's `event` binding.
    pub(super) fn param_slot(&self, p: i16) -> Option<String> {
        (p >= 0).then(|| format!("param[{p}]"))
    }

    pub(super) fn local_name(&self, slot: u16) -> Option<String> {
        (slot < self.named_locals && (self.plain_names || self.extra()))
            .then(|| format!("slot_{slot}"))
    }

    pub(super) fn rvalue(&self, r: &OperandRef) -> Option<String> {
        let OperandRef::Direct(o) = r else {
            return None;
        };
        match o.scope {
            7 => Some(o.index.to_string()),
            26 => {
                let addr = o.index as u16;
                let table = addr >> 7;
                // v2 code names an entry by path (`Table::entry`); raw `.air` keeps the dot.
                let named = if table < 64 {
                    self.model.bcon_path(addr).map(|p| p.replacen('.', "::", 1))
                } else {
                    self.model
                        .extern_bcons
                        .get(&addr)
                        .map(|name| format!("library_consts::{name}"))
                };
                // #532's numbered read, for an address no table names (owner, semi-global
                // and global tables, 0..=191).
                named.or_else(|| (table < 192 && self.wave3()).then(|| format!("bcon[{addr}]")))
            }
            10 if o.index == 0 && self.cursor.is_some() => self.cursor.clone(),
            9 if o.index == 0 && self.in_handler => Some("event".to_owned()),
            20 if !self.sim && !self.inherit && o.index >= 0 && self.extra() => {
                Some(format!("self.slot[{}]", o.index))
            }
            20 if self.sim && (0..=255).contains(&o.index) && self.extra() => {
                Some(format!("sim.slot[{}]", o.index))
            }
            16 if self.sim && o.index >= 0 && self.extra() => {
                let handle = if self.stack_moves {
                    "stack_obj"
                } else {
                    "self"
                };
                Some(format!("{handle}.slot[{}]", o.index))
            }
            3 if self.sim && o.index == 2 && self.extra() => Some("sim.container".to_owned()),
            // The stack object's definition words (read-only).
            21 if matches!(o.index, 9 | 11) && self.wave2() => {
                let field = if o.index == 9 {
                    "object_type"
                } else {
                    "sub_index"
                };
                Some(format!("{}.{field}", self.definition_handle()?))
            }
            // #532's other definition words, read the same way.
            21 if (0..=107).contains(&o.index) && self.wave3() => Some(format!(
                "{}.definition[{}]",
                self.definition_handle()?,
                o.index
            )),
            // The neighborhood data's words (read-only). Word 2 by the name lowering gives it
            // (v3.4 Wave 10E-1, `lower/tree.rs` `NEIGHBORHOOD_WORDS`), the same cell.
            34 if o.index == 2 && self.wave3() => Some("neighborhood.tutorial_house".to_owned()),
            34 if (1..=15).contains(&o.index) && self.wave3() => {
                Some(format!("neighborhood.data[{}]", o.index))
            }
            // A field of the job named by `temp[0]` (career) and `temp[1]` (level).
            33 if o.index >= 0 && self.wave2() => Some(format!("job_field({})", o.index)),
            19 if o.index == 65 && self.person_binding().is_some() => {
                Some(format!("{}.kind", self.person_binding()?))
            }
            // The stack object's neighborhood record, read-only: its fields (24) and its
            // person's words (32).
            24 | 32
                if (0..=if o.scope == 24 { 9 } else { 255 }).contains(&o.index)
                    && self.neighbor_handle().is_some()
                    && self.wave3() =>
            {
                let handle = self.neighbor_handle()?;
                Some(neighbor_cell(handle, o.scope, o.index))
            }
            25 => self
                .place(r, false)
                .or_else(|| self.local_word(o.index, false)),
            _ => self.lvalue(r),
        }
    }

    /// `local[N]`, v2's frame word `N`, for a local the tree leaves by number: a statement
    /// that reads or (`write`) writes it is then v2 code instead of a `raw { }` line. Either
    /// keeps the tree's layout as a raw block does. Only once the lift has converged
    /// ([`read_locals_in_place`]), and not for a tree in [`Plan::raw_local_reads`]. A write
    /// only in that pass's second stage ([`Plan::local_writes`]), and not for a tree in
    /// [`Plan::raw_local_writes`].
    pub(super) fn local_word(&self, index: i16, write: bool) -> Option<String> {
        // A word past the declared frame stays raw: v2 sizes the frame to cover `local[N]`.
        if self.plan.local_reads.is_none()
            || !u16::try_from(index).is_ok_and(|i| i < self.tree.frame_locals())
            || self.plan.raw_local_reads.contains(&self.tree.id)
            || (write
                && (!self.plan.local_writes || self.plan.raw_local_writes.contains(&self.tree.id)))
        {
            return None;
        }
        self.local_read.set(true);
        if write {
            self.local_write.set(true);
        }
        Some(format!("local[{index}]"))
    }

    /// The handle that reads the stack object's definition cells in place (`x.object_type`,
    /// `x.has_function[N]`): `stack_obj`, or `self` in a Sim tree whose stack object is the
    /// entry object. In a cursor loop they are left numbered: another handle moves the
    /// stack object.
    pub(super) fn definition_handle(&self) -> Option<&'static str> {
        if self.cursor.is_some() {
            return None;
        }
        Some(if self.sim && !self.inherit && !self.stack_moves {
            "self"
        } else {
            "stack_obj"
        })
    }

    /// The handle the stack object's neighborhood record is read through: the cursor
    /// binding inside a `for` loop whose cursor is `stack_obj`, else [`Self::stack_handle`].
    fn neighbor_handle(&self) -> Option<&str> {
        match &self.cursor {
            Some(c) => Some(c),
            None => self.stack_handle(),
        }
    }

    /// The handle the stack object's cells are read through in place, outside cursor and
    /// Sim loops: `stack_obj`, or `self` in a Sim tree that never moves the stack object.
    fn stack_handle(&self) -> Option<&'static str> {
        if self.cursor.is_some() || self.sims_loop.is_some() {
            return None;
        }
        Some(if self.sim && !self.inherit && !self.stack_moves {
            "self"
        } else {
            "stack_obj"
        })
    }

    /// The `for p in lot.sims()` binding that `stack.person[..]` reads through. v2 points
    /// `stack_obj` at `p` around each access and restores it after.
    fn person_binding(&self) -> Option<&str> {
        let p = self.sims_loop.as_deref()?;
        self.extra().then_some(p)
    }

    fn personality(&self, handle: &str, index: i16) -> Option<String> {
        let trait_name = match index {
            2 => "nice",
            3 => "active",
            5 => "playful",
            6 => "outgoing",
            7 => "neat",
            _ => return None,
        };
        self.extra()
            .then(|| format!("{handle}.personality.{trait_name}"))
    }

    /// Numeric uses of the same word keep the `.data[8]` spelling: `.flags` is typed.
    pub(super) fn flags_place(&self, r: &OperandRef) -> Option<String> {
        let handle = if is_operand(r, 4, 8) {
            self.cursor.as_deref().unwrap_or("stack_obj")
        } else if !self.sim && !self.inherit && is_operand(r, 3, 8) {
            "self"
        } else {
            return None;
        };
        Some(format!("{handle}.flags"))
    }

    pub(super) fn lvalue(&self, r: &OperandRef) -> Option<String> {
        self.place(r, true)
    }

    /// [`Self::lvalue`], for a cell the statement writes (`write`) or only reads.
    fn place(&self, r: &OperandRef, write: bool) -> Option<String> {
        let OperandRef::Direct(o) = r else {
            return None;
        };
        let i = o.index;
        if i < 0 {
            return None;
        }
        if let Some(c) = &self.cursor {
            // Inside a `stack_obj`-cursor loop the stack object is the binding, and
            // `stack_obj` itself may not be written.
            match o.scope {
                1 => return Some(format!("{c}.attr[{i}]")),
                4 => return Some(format!("{c}.data[{i}]")),
                16 => return Some(format!("{c}.slot[{i}]")),
                19 if i == 65 => return Some(format!("{c}.kind")),
                19 if i == FAME && self.wave3() => return Some(format!("{c}.fame")),
                31 if i < 8 && self.wave3() => return Some(format!("{c}.person[temp[{i}]]")),
                37 if self.wave3() => return Some(format!("{c}.type_attr[{i}]")),
                19 => {
                    return self
                        .personality(c, i)
                        .or_else(|| Some(format!("{c}.person[{i}]")));
                }
                10 | 13 | 15 | 27 => return None,
                _ => {}
            }
        }
        if self.inherit {
            // `me` is whatever runs the tree; its person words and the stack object's.
            match o.scope {
                18 if i == FAME && self.wave3() => return Some("me.fame".to_owned()),
                19 if i == FAME && self.person_binding().is_none() && self.wave3() => {
                    return Some("stack_obj.fame".to_owned());
                }
                30 if i < 8 && self.wave3() => return Some(format!("me.person[temp[{i}]]")),
                _ => {}
            }
            let cell = match o.scope {
                0 => Some(("me", "attr")),
                3 => Some(("me", "data")),
                14 => Some(("me", "motive")),
                18 => Some(("me", "person")),
                20 => Some(("me", "slot")),
                1 => Some(("stack_obj", "attr")),
                4 => Some(("stack_obj", "data")),
                16 => Some(("stack_obj", "slot")),
                19 if self.person_binding().is_none() => Some(("stack_obj", "person")),
                _ => None,
            };
            if let Some((handle, field)) = cell {
                let index = if field == "motive" {
                    motive_index(i)
                } else {
                    i.to_string()
                };
                return (i <= 255).then(|| format!("{handle}.{field}[{index}]"));
            }
        }
        Some(match (o.scope, self.sim) {
            (8, _) => format!("temp[{i}]"),
            // With the names v3.4 Wave 10E-1 held back from the lift (`world.tutorial`).
            (6, _) => sims_antics::v2::parser::WORLD_GLOBALS
                .iter()
                .chain(sims_antics::v2::parser::WORLD_GLOBALS_UNLIFTED)
                .find(|&&(_, index)| i16::from(index) == i)
                .map_or_else(
                    || format!("global[{i}]"),
                    |(name, _)| format!("world.{name}"),
                ),
            (10, _) if i == 0 => "stack_obj".to_owned(),
            (1, true) if self.stack_moves && i <= 255 => format!("stack_obj.attr[{i}]"),
            (0, false) | (1, true) if i <= self.model.state_limit => format!("self.attr_{i}"),
            (3, false) => format!("self.data[{i}]"),
            (0, true) if i <= 255 && self.extra() => format!("sim.attr[{i}]"),
            (3, true) if i <= 255 && self.extra() => format!("sim.data[{i}]"),
            (4, _) if i == 8 && self.extra() => "stack_obj.data[8]".to_owned(),
            // The stack object's cells: `stack_obj.*` in an object tree; in a Sim tree,
            // where the stack object is `self`, `self.*` unless the tree moves `stack_obj`.
            (0, false) if i <= 255 && self.extra() => format!("self.attr[{i}]"),
            (1, _) | (4, _) if i <= 255 && self.extra() => {
                let handle = if self.sim && !self.stack_moves {
                    "self"
                } else {
                    "stack_obj"
                };
                let field = if o.scope == 1 { "attr" } else { "data" };
                format!("{handle}.{field}[{i}]")
            }
            (15, _) if i <= 255 && self.extra() => format!("stack_obj.motive[{}]", motive_index(i)),
            (14, true) => format!("sim.motive[{}]", motive_index(i)),
            // PR I-4's typed person word (the lint's table does not name it).
            (18, true) if i == FAME && self.wave3() => "sim.fame".to_owned(),
            (19, _) if i == FAME && self.wave3() => {
                format!("{}.fame", self.person_binding().unwrap_or("stack_obj"))
            }
            (18, true) => self
                .personality("sim", i)
                .unwrap_or_else(|| format!("sim.person[{i}]")),
            (9, _) if !(self.in_handler && i == 0) && self.extra() => format!("param[{i}]"),
            (19, _) => {
                let binding = self.person_binding();
                self.personality(binding.unwrap_or("stack_obj"), i)
                    .or_else(|| binding.map(|p| format!("{p}.person[{i}]")))
                    .or_else(|| {
                        (i <= 255 && self.extra()).then(|| format!("stack_obj.person[{i}]"))
                    })?
            }
            (25, _) => self
                .local_name(i as u16)
                .or_else(|| self.local_word(i, write))?,
            // The check tree's advertisement: its motive deltas (12), personality (28) and
            // minimums (29).
            (12 | 28 | 29, _) if i < 16 && self.wave3() => {
                let field = match o.scope {
                    12 => "delta",
                    28 => "personality",
                    _ => "minimum",
                };
                format!("advert.{field}[{i}]")
            }
            // The cells whose number is in `temp[i]`: the stack object's sprite flag (27),
            // the running Sim's person word (30) and the stack object's (31).
            (27, _) if i < 8 && self.stack_handle().is_some() && self.wave3() => {
                format!("{}.sprite_flags[temp[{i}]]", self.stack_handle()?)
            }
            (30, true) if i < 8 && !self.inherit && self.wave3() => {
                format!("sim.person[temp[{i}]]")
            }
            (31, _) if i < 8 && self.stack_handle().is_some() && self.wave3() => {
                format!("stack_obj.person[temp[{i}]]")
            }
            // #532's cells: the stack object's attribute numbered by `param[i]` (22), and the
            // running object's type attribute `i` (36).
            (22, _)
                if usize::try_from(i).is_ok_and(|i| i < usize::from(self.tree.frame_args()))
                    && !(self.in_handler && i == 0)
                    && self.wave3() =>
            {
                format!("stack_obj.attr[param[{i}]]")
            }
            (36, _) if self.wave3() => format!("me.type_attr[{i}]"),
            // #541's twin: the stack object's type attribute `i` (37), in place.
            (37, _) if self.stack_handle().is_some() && self.wave3() => {
                format!("stack_obj.type_attr[{i}]")
            }
            // The running object's person words and motives, in a lifecycle or self tree
            // (#532: they lower to the scope-18 and scope-14 cells in every tree context).
            (18, false) if i <= 255 && self.wave3() => format!("me.person[{i}]"),
            (14, false) if i <= 255 && self.wave3() => format!("me.motive[{}]", motive_index(i)),
            _ => return None,
        })
    }
}

/// A motive index as v2 writes it: `Motive::Hunger` for the motives `std` names (the
/// lowering's own table, `motive_by_name`), else the number.
pub(super) fn motive_index(i: i16) -> String {
    const NAMES: [(i16, &str); 10] = [
        (3, "Mood"),
        (5, "Energy"),
        (6, "Comfort"),
        (7, "Hunger"),
        (8, "Hygiene"),
        (9, "Bladder"),
        (11, "Alertness"),
        (13, "Room"),
        (14, "Social"),
        (15, "Fun"),
    ];
    NAMES
        .iter()
        .find(|(m, _)| *m == i)
        .map_or_else(|| i.to_string(), |(_, n)| format!("Motive::{n}"))
}

pub(super) fn assign_operator(op: &AssignOp) -> Option<&'static str> {
    Some(match op {
        AssignOp::Set => "=",
        AssignOp::Add => "+=",
        AssignOp::Sub => "-=",
        AssignOp::Mul => "*=",
        AssignOp::Div => "/=",
        AssignOp::Mod => "%=",
        AssignOp::BitAnd => "&=",
        AssignOp::BitOr => "|=",
        AssignOp::BitXor => "^=",
        AssignOp::FlagSet | AssignOp::FlagClear | AssignOp::Sqrt => return None,
    })
}

/// The part of a tree's header the code checker does not compare but the game reads and
/// `#[frame]` writes: the revision (saved objects are matched against it). The label is
/// [`Model::object_gap`]'s.
pub(super) fn header_gap(original: &BhavChunk, rebuilt: &BhavChunk) -> Option<String> {
    (original.revision != rebuilt.revision).then(|| {
        format!(
            "the rebuilt tree has revision {}, not {}",
            rebuilt.revision, original.revision
        )
    })
}
