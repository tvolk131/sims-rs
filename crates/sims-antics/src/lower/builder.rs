//! Tree builder state: operands, locals, dialog strings, node emission and call targets.

use super::*;

impl<'a> TreeBuilder<'a> {
    pub(super) fn new(
        symbols: &'a ModuleSymbols,
        named_locals: BTreeMap<String, u8>,
        min_locals_needed: usize,
        idle_scratch_local: Option<usize>,
        max_allowed_args: usize,
        max_allowed_locals: usize,
        is_verbatim_explicit: bool,
    ) -> Self {
        Self {
            symbols,
            named_locals,
            nodes: Vec::new(),
            labels: BTreeMap::new(),
            loop_stack: Vec::new(),
            next_sentinel_id: 1,
            max_local_needed: min_locals_needed,
            max_param_needed: 0,
            idle_scratch_local,
            max_allowed_args,
            max_allowed_locals,
            is_verbatim_explicit,
            wide: false,
            dead_false_error: false,
            loop_draws_break: false,
        }
    }

    pub(super) fn alloc_sentinel(&mut self) -> u32 {
        let id = self.next_sentinel_id;
        self.next_sentinel_id = self.next_sentinel_id.wrapping_add(1);
        id
    }

    pub(super) fn resolve_operand(&mut self, op: &OperandRef, span: Span) -> Result<Operand> {
        let resolved = match op {
            OperandRef::Direct(direct) => *direct,
            OperandRef::NamedLocal(name) => {
                let &idx = self.named_locals.get(name).ok_or_else(|| {
                    Error::at(
                        span,
                        format!("unknown operand or undeclared local '{name}'"),
                    )
                })?;
                Operand::new(25, i16::from(idx))
            }
            OperandRef::NamedBcon(name) => {
                let &addr = self.symbols.bcon_by_name.get(name).ok_or_else(|| {
                    Error::at(span, format!("unknown named BCON constant 'bcon.{name}'"))
                })?;
                Operand::new(26, addr)
            }
            OperandRef::NamedStr(name) => match self.symbols.strings_by_name.get(name) {
                Some(Some(idx)) => Operand::literal(i16::from(*idx)),
                Some(None) => {
                    return Err(Error::at(
                        span,
                        format!(
                            "ambiguous string name 'str.{name}' declared in multiple STR# tables"
                        ),
                    ));
                }
                None => {
                    return Err(Error::at(
                        span,
                        format!("unknown string reference 'str.{name}'"),
                    ));
                }
            },
        };
        self.note_operand(resolved, span)?;
        Ok(resolved)
    }

    pub(super) fn resolve_local_ref(
        &mut self,
        local: &LocalRef,
        span: Span,
        record_usage: bool,
    ) -> Result<u8> {
        let idx = match local {
            LocalRef::Index(i) => *i,
            LocalRef::Named(name) => *self
                .named_locals
                .get(name)
                .ok_or_else(|| Error::at(span, format!("undeclared local variable '{name}'")))?,
        };
        if record_usage {
            self.note_operand(Operand::new(25, i16::from(idx)), span)?;
        }
        Ok(idx)
    }

    pub(super) fn resolve_dialog_string(&self, sref: &StringRef, span: Span) -> Result<u8> {
        match sref {
            StringRef::Index(idx) => Ok(*idx),
            StringRef::Named(name) => self
                .symbols
                .dialog_strings_by_name
                .get(name)
                .copied()
                .ok_or_else(|| {
                    Error::at(
                        span,
                        format!("dialog string 'str.{name}' not found in STR# 301"),
                    )
                }),
        }
    }

    pub(super) fn note_operand(&mut self, op: Operand, span: Span) -> Result<()> {
        if op.scope == 25 {
            let idx = usize::try_from(op.index).map_err(|_| {
                Error::at(span, format!("local index {} cannot be negative", op.index))
            })?;
            let needed = idx + 1;
            if needed > self.max_allowed_locals {
                return Err(Error::at(
                    span,
                    format!(
                        "local[{idx}] exceeds format limit of {} locals",
                        self.max_allowed_locals
                    ),
                ));
            }
            self.max_local_needed = self.max_local_needed.max(needed);
        } else if matches!(op.scope, 9 | 22) {
            let idx = usize::try_from(op.index).map_err(|_| {
                Error::at(
                    span,
                    format!("parameter index {} cannot be negative", op.index),
                )
            })?;
            let needed = idx + 1;
            if needed > self.max_allowed_args {
                return Err(Error::at(
                    span,
                    format!(
                        "param[{idx}] exceeds format limit of {} arguments",
                        self.max_allowed_args
                    ),
                ));
            }
            self.max_param_needed = self.max_param_needed.max(needed);
        }
        Ok(())
    }

    pub(super) fn emit(
        &mut self,
        span: Span,
        opcode: u16,
        operands: [u8; 8],
        on_true: PendingTarget,
        on_false: PendingTarget,
    ) -> Result<usize> {
        let idx = self.nodes.len();
        let max_nodes = if self.is_verbatim_explicit || self.wide {
            usize::from(u16::MAX)
        } else {
            MAX_BHAV_NODES
        };
        if idx >= max_nodes {
            return Err(Error::at(
                span,
                format!("BHAV tree exceeds maximum of {max_nodes} instructions"),
            ));
        }
        self.nodes.push(PendingNode {
            span,
            opcode,
            operands,
            on_true,
            on_false,
        });
        Ok(idx)
    }

    /// Emits a statement node: it runs `opcode` and goes on to `next`. Its false branch is
    /// `next` too, or `false: error` under `dead_false: error` when the instruction always
    /// branches true, so that branch is never taken.
    pub(super) fn emit_stmt(
        &mut self,
        span: Span,
        opcode: u16,
        operands: [u8; 8],
        next: PendingTarget,
    ) -> Result<usize> {
        let always_true = never_branches_false(&Instruction {
            opcode,
            on_true: 0,
            on_false: 0,
            operands,
        });
        let on_false = if self.dead_false_error && always_true {
            PendingTarget::Resolved(TARGET_ERROR)
        } else {
            next.clone()
        };
        self.emit(span, opcode, operands, next, on_false)
    }

    pub(super) fn emit_return_node(&mut self, span: Span, ret: PendingTarget) -> Result<usize> {
        let noop_ops = encode_expr_operands(Operand::literal(0), 2, Operand::literal(0));
        self.emit(span, 2, noop_ops, ret.clone(), ret)
    }

    pub(super) fn target_from_ast(&self, target: &Target, span: Span) -> PendingTarget {
        match target {
            Target::Label(name) => PendingTarget::Label {
                name: name.clone(),
                span,
            },
            Target::Node(n) => PendingTarget::Node {
                index: usize::from(*n),
                span,
            },
            Target::Raw(b) => PendingTarget::Resolved(*b),
            Target::ReturnTrue => PendingTarget::Resolved(TARGET_TRUE),
            Target::ReturnFalse => PendingTarget::Resolved(TARGET_FALSE),
            Target::Error => PendingTarget::Resolved(TARGET_ERROR),
        }
    }

    pub(super) fn resolve_call_target(&self, target: &CallTarget, span: Span) -> Result<u16> {
        match target {
            CallTarget::Id(id) => {
                if *id < 256 {
                    return Err(Error::at(
                        span,
                        format!("subroutine id {id} must be >= 256 (0..255 are primitives)"),
                    ));
                }
                Ok(*id)
            }
            CallTarget::Name(name) => {
                if self.symbols.ambiguous_tree_names.contains(name) {
                    return Err(Error::at(
                        span,
                        format!("ambiguous subroutine tree name '{name}'"),
                    ));
                }
                self.symbols
                    .tree_ids_by_name
                    .get(name)
                    .copied()
                    .ok_or_else(|| Error::at(span, format!("unknown subroutine tree '{name}'")))
            }
        }
    }
}
