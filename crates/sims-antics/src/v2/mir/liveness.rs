//! Local-variable liveness over the MIR (interference edges, dead definitions, live-out sets), used
//! by dead-store elimination, copy forwarding and local coalescing.

use super::*;

pub(crate) type Set = BTreeSet<String>;

pub(crate) struct Liveness<'a> {
    pub(crate) locals: &'a BTreeSet<String>,
    /// The tree formats text (a dialog or action string), which reads frame locals by number
    /// (`$Local:N`, `$TimeLocal:N`): every such node reads every source local.
    pub(crate) text_reads_locals: bool,
    /// Primitive out-operands define their local ([`out_operand_write`]). Off in a tree that
    /// may read global 34 ([`may_read_global_34`]): a store they make dead is an Expression
    /// whose scratch-pointer write that read may depend on, so such a tree keeps main's rule.
    pub(crate) out_defs: bool,
    /// The interference edges, when asked for (`Some`).
    pub(crate) edges: Option<BTreeSet<(String, String)>>,
    /// For each plain store to a v2 local (`__...`): whether the local is dead after it. Loops
    /// revisit their bodies with growing live sets; the last visit, with the final sets, wins.
    pub(crate) dead_defs: BTreeMap<*const Stmt, bool>,
    /// The locals live after each simple statement (last visit wins, as above), when asked
    /// for (`Some`).
    pub(crate) live_out: Option<BTreeMap<*const Stmt, Set>>,
}

impl Liveness<'_> {
    pub(crate) fn mentions(&self, text: &str) -> Set {
        let mut out: Set = idents(text)
            .into_iter()
            .filter(|t| self.locals.contains(*t))
            .map(str::to_owned)
            .collect();
        if self.text_reads_locals && formats_text(text) {
            out.extend(self.locals.iter().filter(|l| is_source_local(l)).cloned());
        }
        out
    }

    /// Records that every mentioned local interferes with every local live around the point
    /// (the union of `around`), when the edges are asked for.
    pub(crate) fn record(&mut self, mentioned: &Set, around: &[&Set]) {
        let Some(edges) = &mut self.edges else {
            return;
        };
        for a in mentioned {
            for b in around.iter().flat_map(|s| s.iter()).chain(mentioned) {
                if a != b {
                    let (x, y) = if a < b { (a, b) } else { (b, a) };
                    edges.insert((x.clone(), y.clone()));
                }
            }
        }
    }

    /// The locals live on entry to the whole body (`nodes` a tree body: nothing is live at its
    /// end, and no loop surrounds it).
    pub(crate) fn body(&mut self, nodes: &[Stmt]) -> Set {
        self.block(nodes, Set::new(), &mut Vec::new())
    }

    /// The locals live on entry to `nodes`, given those live after it (`out`) and at each
    /// enclosing loop's or labelled block's jump targets (`targets`, innermost last).
    pub(crate) fn block(
        &mut self,
        nodes: &[Stmt],
        out: Set,
        targets: &mut Vec<Target<Set>>,
    ) -> Set {
        let mut live = out;
        for n in nodes.iter().rev() {
            live = self.node(n, live, targets);
        }
        live
    }

    /// What a jump carries: the live set at its target, or every local when the target is
    /// outside the analysed body.
    fn jump(&self, targets: &[Target<Set>], label: Option<&str>, is_continue: bool) -> Set {
        match jump_target(targets, label, is_continue) {
            Some(i) if is_continue => targets[i].cont.clone(),
            Some(i) => targets[i].brk.clone(),
            None => self.locals.clone(),
        }
    }

    pub(crate) fn node(&mut self, n: &Stmt, out: Set, targets: &mut Vec<Target<Set>>) -> Set {
        match n {
            Stmt::Inst(l) => {
                let (def, uses_text): (Option<&str>, &str) = match classify(l) {
                    InstKind::Return => return Set::new(),
                    InstKind::Break(label) => return self.jump(targets, label, false),
                    InstKind::Continue(label) => return self.jump(targets, label, true),
                    InstKind::Let { init: None, .. } => return out,
                    // A name outside `locals` (a pinned `#[slot]` word) is never a dead def.
                    InstKind::Let {
                        name,
                        init: Some(init),
                    } => (self.locals.contains(name).then_some(name), init),
                    InstKind::Assign { lhs, op: ":=", rhs } if self.locals.contains(lhs) => {
                        (Some(lhs), rhs)
                    }
                    _ => (None, l.text()),
                };
                // A primitive that stores into a local through an out-operand on both exits
                // defines it like a plain store (it is not a removable store, so it is never a
                // dead def). One that stores on only one exit defines nothing on the other, so
                // as a bare statement it stays a read.
                let out_def = match def {
                    None => self
                        .out_write(l.as_call())
                        .filter(|w| w.2 == WriteExit::Both),
                    Some(_) => None,
                };
                let (def, uses_text): (Option<&str>, &str) = match &out_def {
                    Some((name, rest, _)) => (Some(name.as_str()), rest.as_str()),
                    None => (def, uses_text),
                };
                if let Some(live_out) = &mut self.live_out {
                    live_out.insert(std::ptr::from_ref(n), out.clone());
                }
                if let Some(d) = def
                    && d.starts_with("__")
                    && out_def.is_none()
                {
                    self.dead_defs
                        .insert(std::ptr::from_ref(n), !out.contains(d));
                }
                let uses = self.mentions(uses_text);
                if self.edges.is_some() {
                    // Live around it: what is live after it, and what it mentions.
                    let mut mentioned = uses.clone();
                    mentioned.extend(def.map(str::to_owned));
                    self.record(&mentioned, &[&out]);
                }
                let mut live_in = out;
                if let Some(d) = def {
                    live_in.remove(d);
                }
                live_in.extend(uses);
                live_in
            }
            Stmt::If { arms, else_body } => {
                let mut acc = match else_body {
                    Some(body) => self.block(body, out.clone(), targets),
                    None => out.clone(),
                };
                for (cond, body) in arms.iter().rev() {
                    let mut then_in = self.block(body, out.clone(), targets);
                    let (m, kill) = self.cond_effect(cond);
                    if self.edges.is_some() {
                        // Live around the test: what is live after it, and what it reads.
                        self.record(&stored_and(&m, &kill), &[&then_in, &acc]);
                    }
                    if let Some((name, on_true, on_false)) = &kill {
                        if *on_true {
                            then_in.remove(name);
                        }
                        if *on_false {
                            acc.remove(name);
                        }
                    }
                    acc.extend(then_in);
                    acc.extend(m);
                }
                acc
            }
            Stmt::Block { label, body } => {
                targets.push(Target {
                    label: Some(label.clone()),
                    is_loop: false,
                    brk: out.clone(),
                    cont: Set::new(),
                });
                let live = self.block(body, out, targets);
                targets.pop();
                live
            }
            // A region defines nothing the analysis may rely on and may read every name it
            // mentions, whichever way it leaves.
            Stmt::Raw(region) => {
                let uses = self.mentions(region.text());
                let mut live_in = out;
                for t in targets.iter() {
                    live_in.extend(t.brk.iter().cloned());
                    live_in.extend(t.cont.iter().cloned());
                }
                live_in.extend(uses.iter().cloned());
                self.record(&uses, &[&live_in]);
                live_in
            }
            Stmt::While { label, cond, body } => {
                let (m, kill) = match cond {
                    Some(c) => self.cond_effect(c),
                    None => (Set::new(), None),
                };
                // The live set on the condition's false exit (the loop exit).
                let mut exit_live = out.clone();
                if let Some((name, _, true)) = &kill {
                    exit_live.remove(name);
                }
                let mut head: Set = m.clone();
                if cond.is_some() {
                    head.extend(exit_live.iter().cloned());
                }
                let mut around = head.clone();
                loop {
                    targets.push(Target {
                        label: label.clone(),
                        is_loop: true,
                        brk: out.clone(),
                        cont: head.clone(),
                    });
                    let body_in = self.block(body, head.clone(), targets);
                    targets.pop();
                    let mut body_in = body_in;
                    around.extend(body_in.iter().cloned());
                    if let Some((name, true, _)) = &kill {
                        body_in.remove(name);
                    }
                    let mut new_head = body_in;
                    if cond.is_some() {
                        new_head.extend(exit_live.iter().cloned());
                        new_head.extend(m.iter().cloned());
                    }
                    if new_head == head {
                        break;
                    }
                    head = new_head;
                }
                if self.edges.is_some() {
                    self.record(&stored_and(&m, &kill), &[&around, &head, &out]);
                }
                head
            }
        }
    }
}

impl Liveness<'_> {
    /// When `call` stores into one of the locals through a primitive out-operand
    /// ([`out_operand_write`]): that local, the call's spelling without the operand, and the
    /// exits that store.
    fn out_write(&self, call: Option<&Call>) -> Option<(String, String, WriteExit)> {
        let call = call.filter(|_| self.out_defs)?;
        call.operands().find_map(|(_, operand)| {
            let name = operand.to_string();
            if !self.locals.contains(&name) {
                return None;
            }
            out_operand_write(call, &name).map(|(rest, exit)| (name, rest.text(), exit))
        })
    }

    /// A branch condition's reads, and the local its primitive stores into, if any, with
    /// whether the store happens on the condition's true and false exits (a leading `!` swaps
    /// the primitive's exits). On an exit that does not store, the local keeps its old value,
    /// so it stays live there exactly when the successor reads it.
    fn cond_effect(&self, cond: &Cond) -> (Set, Option<(String, bool, bool)>) {
        let negated = cond.as_call().is_some_and(|(not, _)| not);
        let Some((name, rest, exit)) = self.out_write(cond.as_call().map(|(_, c)| c)) else {
            return (self.mentions(cond), None);
        };
        let (prim_true, prim_false) = (exit != WriteExit::False, exit != WriteExit::True);
        let (on_true, on_false) = if negated {
            (prim_false, prim_true)
        } else {
            (prim_true, prim_false)
        };
        (self.mentions(&rest), Some((name, on_true, on_false)))
    }
}

/// A condition's reads plus the local it stores into: every local the condition touches, which
/// interferes with every local live around it.
fn stored_and(reads: &Set, kill: &Option<(String, bool, bool)>) -> Set {
    let mut all = reads.clone();
    if let Some((name, _, _)) = kill {
        all.insert(name.clone());
    }
    all
}

/// A local the source names (`let x`, an inlined helper's `let x`, `#[slot(N)] let x`), as
/// opposed to a compiler temporary: a tree that formats text may read its word by number.
pub(crate) fn is_source_local(name: &str) -> bool {
    name.starts_with("__v_") || name.starts_with("__inline_v_") || name.starts_with("__slot")
}
