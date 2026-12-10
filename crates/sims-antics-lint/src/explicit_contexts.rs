//! `explicit_contexts`: the lift's rewrite of an object's v2 ambient access into the v3
//! explicit capability contexts (`me: &mut Actor`, `sim: &Sim`, `lot: &Lot`, `world: &World`,
//! `neighborhood: &Neighborhood`, `advert: &mut Advert`), with each call of a rewritten tree
//! passing the caller's contexts. Contexts take no frame word, so the object builds the same
//! bytes; the rule is proposed only in the lift's own mode (the forms it rewrites build only
//! under [`sims_antics::v2::LiftSyntaxGuard`], so `lint` never sees them).

use super::*;
use sims_antics::v2::ast::{CapSet, Capability, LifecycleBlock, TreeMemberDecl};
use sims_antics::v2::lexer::TokenKind as K;

/// How a rewritten tree is called: what its calls pass, and where.
struct Callee {
    /// A Sim tree: its context arguments follow its Sim argument.
    sim: bool,
    /// The contexts its calls pass, in order (`Actor` passes the caller's runner).
    caps: Vec<Capability>,
    /// It takes `&self` / `&mut self`: a bare `f(..)` names it only in an inherit tree (any
    /// other tree's bare call is a `std::prelude` verb of that name, or an error).
    receiver: bool,
}

/// The ambient contexts, in signature order.
const AMBIENT: [Capability; 4] = [
    Capability::Lot,
    Capability::World,
    Capability::Neighborhood,
    Capability::Advert,
];

impl FileLinter<'_> {
    /// `explicit_contexts`: every tree and lifecycle hook of the object declaring the contexts
    /// lowering found it reaches (`ExpandedV2Object::context_needs`) and nothing more:
    ///
    /// - a `context = inherit` tree takes `me: &Actor` (`&mut Actor` where it changes its
    ///   runner) as its first parameter, and drops the attribute;
    /// - a Sim tree's `sim: Sim` becomes `sim: &Sim` or `sim: &mut Sim`;
    /// - the lot, world, neighborhood and advertisement each tree or hook reaches are declared
    ///   after its receiver and Sim (`&mut` where it changes them);
    /// - each call of a tree that now declares contexts passes the caller's, first (after a
    ///   Sim tree's Sim): `f(me, lot)`, `self.g(sim, world)`, a Sim caller's runner by its Sim.
    ///
    /// One proposal per object, kept where the object builds the same bytes. An object with a
    /// signature that already declares a context, or a unit lowering did not report, is left
    /// alone.
    pub(super) fn explicit_contexts(&mut self, members: &[ObjectMember]) {
        if self.context_needs.is_empty() {
            return;
        }
        let needs: BTreeMap<(usize, usize), (CapSet, CapSet)> = self
            .context_needs
            .iter()
            .map(|n| (n.at, (n.read, n.write)))
            .collect();
        let mut edits: Vec<TextEdit> = Vec::new();
        let mut callees: BTreeMap<&str, Callee> = BTreeMap::new();
        // Each tree's or hook's token range, with the name its calls pass for the runner and
        // whether it is an inherit tree.
        let mut bodies: Vec<(usize, usize, String, bool)> = Vec::new();
        // A token among the object's members (a tree's `fn`, an `impl Object`'s `impl`).
        let mut anchor: Option<usize> = None;
        let mut changed = 0usize;
        for m in members {
            match m {
                ObjectMember::Tree(t) => {
                    let Some(&(read, write)) = needs.get(&(t.span.line, t.span.column)) else {
                        return;
                    };
                    let Some(rewrite) = self.tree_contexts(t, read, write) else {
                        return;
                    };
                    anchor.get_or_insert(rewrite.fn_at);
                    bodies.push((
                        rewrite.fn_at,
                        rewrite.end,
                        t.sim_binding.clone().unwrap_or_else(|| "me".to_owned()),
                        t.inherit_context,
                    ));
                    if !rewrite.edits.is_empty() {
                        changed += 1;
                    }
                    edits.extend(rewrite.edits);
                    if !rewrite.caps.is_empty() {
                        callees.insert(
                            t.ident.as_str(),
                            Callee {
                                sim: t.sim_binding.is_some(),
                                caps: rewrite.caps,
                                receiver: t.receiver != sims_antics::v2::ast::SelfReceiver::None,
                            },
                        );
                    }
                }
                ObjectMember::ImplObject(imp) => {
                    let Some(at) = self.token_at(imp.span) else {
                        return;
                    };
                    anchor.get_or_insert(at);
                    for b in &imp.hooks {
                        let Some(&(read, write)) = needs.get(&(b.span.line, b.span.column)) else {
                            return;
                        };
                        let Some(rewrite) = self.hook_contexts(b, read, write) else {
                            return;
                        };
                        bodies.push((rewrite.fn_at, rewrite.end, "me".to_owned(), false));
                        if !rewrite.edits.is_empty() {
                            changed += 1;
                        }
                        edits.extend(rewrite.edits);
                    }
                }
                _ => {}
            }
        }
        let Some(first) = anchor else {
            return;
        };
        if edits.is_empty() {
            return;
        }
        // The calls, inside the braces around the object's members: its `impl Object for`
        // (the hooks) and its inherent `impl` (the trees).
        let Some(blocks) = bodies
            .first()
            .and_then(|&(fn_at, ..)| self.object_blocks(fn_at))
        else {
            return;
        };
        for k in blocks.iter().flat_map(|&(open, close)| open + 1..close) {
            let K::Ident(name) = &self.tokens[k].kind else {
                continue;
            };
            let Some(callee) = callees.get(name.as_str()) else {
                continue;
            };
            if self.tokens.get(k + 1).map(|t| &t.kind) != Some(&K::LParen) {
                continue;
            }
            let body = bodies.iter().find(|(a, b, ..)| (*a..=*b).contains(&k));
            let prev = &self.tokens[k - 1].kind;
            let receiver_ok = match prev {
                K::Ident(w) if w == "fn" => false,
                K::Dot => {
                    matches!(&self.tokens[k - 2].kind, K::Ident(w) if w == "self" || w == "stack_obj")
                }
                K::ColonColon => matches!(&self.tokens[k - 2].kind, K::Ident(w) if w == "Self"),
                _ => !callee.receiver || body.is_some_and(|(.., inherit)| *inherit),
            };
            if !receiver_ok {
                continue;
            }
            let runner = body.map_or("me", |(_, _, r, _)| r.as_str());
            let names: Vec<&str> = callee
                .caps
                .iter()
                .map(|c| match c {
                    Capability::Actor => runner,
                    c => c.param_name(),
                })
                .collect();
            let list = names.join(", ");
            let lparen = k + 1;
            if callee.sim {
                // After the first argument (the callee's Sim).
                let Some(end) = self.arg_end(lparen + 1) else {
                    return;
                };
                if end == lparen + 1 {
                    return;
                }
                let Some(at) = self.offset(self.tokens[end].span) else {
                    return;
                };
                edits.push(TextEdit {
                    start: at,
                    end: at,
                    replacement: format!(", {list}"),
                });
            } else {
                let Some(at) = self.offset(self.tokens[lparen].span) else {
                    return;
                };
                let empty = self.tokens.get(lparen + 1).map(|t| &t.kind) == Some(&K::RParen);
                edits.push(TextEdit {
                    start: at + 1,
                    end: at + 1,
                    replacement: if empty { list } else { format!("{list}, ") },
                });
            }
        }
        let at = self.tokens[first].span;
        let saved = self.stmt.take();
        self.propose(
            EXPLICIT_CONTEXTS,
            at,
            format!("{changed} tree(s) or hook(s) reach contexts their signatures leave ambient"),
            "declare each one's contexts (`me: &mut Actor`, `sim: &Sim`, `lot: &Lot`, `world: &mut World`, ..) and pass them at its calls".to_owned(),
            String::new(),
            edits,
            None,
        );
        self.stmt = saved;
    }

    /// `narrow_contexts` (v3.3 Wave 7E-2): each `&mut` a signature declares that its body no
    /// longer needs, written `&`. The lift declares its contexts ([`Self::explicit_contexts`])
    /// before the passes that drop raw writes (cursor handles, temp bindings, engine names), so
    /// a context it declared `&mut` may now be only read. Lowering's needs say which: a
    /// context parameter (`me: &mut Actor`, `sim: &mut Sim`, `lot: &mut Lot`, ..) whose unit
    /// writes no such context, its callees' signatures counted, becomes `&`. A narrowed callee
    /// lets its callers narrow on the next round.
    ///
    /// The receiver has no such need: `&mut self` becomes `&self` only where the body names
    /// no `self`, `stack_obj` or raw block, calls none of the object's helpers that mutate it
    /// (`destroy_self`, `set_graphic`, `set_dynamic_sprite`), calls no tree of the object
    /// taking `&mut self` (save one narrowed with it) or a `me: &mut Actor`, and, in a tree
    /// with no `sim` / `me` of its own (it runs as the object), writes no runner; a lifecycle
    /// hook (`init`, `run`, ..) runs as the object and narrows on the same terms. The build
    /// decides the rest: the contexts and the receiver are two proposals, each kept where the
    /// object builds the same bytes (contexts and receivers cost no byte, so a kept one only
    /// compiles). Proposed only in the lift's own mode.
    pub(super) fn narrow_contexts(&mut self, members: &[ObjectMember]) {
        use sims_antics::v2::ast::SelfReceiver;
        if !self.narrow_contexts || self.context_needs.is_empty() {
            return;
        }
        let needs: BTreeMap<(usize, usize), CapSet> =
            self.context_needs.iter().map(|n| (n.at, n.write)).collect();
        let trees: Vec<&TreeMemberDecl> = members
            .iter()
            .filter_map(|m| match m {
                ObjectMember::Tree(t) => Some(t),
                _ => None,
            })
            .collect();
        let sigs: Vec<Option<Signature>> = trees
            .iter()
            .map(|t| self.signature(t.span, &t.ident))
            .collect();
        // The trees whose calls may write the object or the runner (which may be the object).
        let writers: BTreeSet<&str> = trees
            .iter()
            .filter(|t| {
                // A declared `me: &Actor` / `&mut Actor` says; the older inherited runner
                // without one may write it.
                t.receiver == SelfReceiver::MutRef
                    || t.ctx
                        .get(Capability::Actor)
                        .map_or(t.inherit_context, |c| c.mutable)
            })
            .map(|t| t.ident.as_str())
            .collect();
        // The words a body names. A statement attribute's name (`#[stack_obj]`, `#[temp(3)]`)
        // is no use of what it spells: `#[stack_obj]` pins where a step leaves its object,
        // and lowering checks that store as it checks any other (v3.3 Wave 7H-2). A tree taking
        // the cursor as a `#[stack_obj]` parameter is the exception: its caller may pass `self`
        // in it, so a pinned step there still counts as a use of the object.
        let names = |sig: &Signature| -> BTreeSet<&str> {
            let cursor_param = self.tokens[sig.open..sig.close].windows(2).any(|w| {
                matches!(w[0].kind, K::HashBracket)
                    && matches!(&w[1].kind, K::Ident(n) if n == "stack_obj")
            });
            let body = &self.tokens[sig.close..sig.end];
            body.iter()
                .enumerate()
                .filter_map(|(k, t)| match &t.kind {
                    K::Ident(w)
                        if cursor_param
                            || k == 0
                            || !matches!(body[k - 1].kind, K::HashBracket) =>
                    {
                        Some(w.as_str())
                    }
                    _ => None,
                })
                .collect()
        };
        const SELF_WORDS: [&str; 7] = [
            "self",
            "Self",
            "stack_obj",
            "raw",
            "destroy_self",
            "set_graphic",
            "set_dynamic_sprite",
        ];
        // A tree with no `sim` / `me` of its own runs as the object: a write to the runner
        // (any primitive's, as lowering's needs record) writes `self`.
        let runs_as_self =
            |t: &TreeMemberDecl| t.sim_binding.is_none() && t.ctx.get(Capability::Actor).is_none();
        let mut receivers: BTreeSet<&str> = trees
            .iter()
            .zip(&sigs)
            .filter(|(t, sig)| {
                let write = needs.get(&(t.span.line, t.span.column));
                t.receiver == SelfReceiver::MutRef
                    && write.is_some_and(|w| !(runs_as_self(t) && w.has(Capability::Actor)))
                    && sig.as_ref().is_some_and(|sig| {
                        names(sig).iter().all(|w| !SELF_WORDS.contains(w))
                            && !self.tokens[sig.close..sig.end]
                                .iter()
                                .any(|t| matches!(t.kind, K::RawBlock(_)))
                    })
            })
            .map(|(t, _)| t.ident.as_str())
            .collect();
        // To a fixed point: no call of a writer that is not narrowed too.
        loop {
            let keep: BTreeSet<&str> = receivers
                .iter()
                .copied()
                .filter(|name| {
                    let k = trees.iter().position(|t| t.ident == *name);
                    k.and_then(|k| sigs[k].as_ref()).is_some_and(|sig| {
                        names(sig)
                            .iter()
                            .all(|w| !writers.contains(w) || receivers.contains(w))
                    })
                })
                .collect();
            if keep.len() == receivers.len() {
                break;
            }
            receivers = keep;
        }
        for (t, sig) in trees.iter().zip(&sigs) {
            let Some(sig) = sig else {
                continue;
            };
            let write = needs.get(&(t.span.line, t.span.column)).copied();
            // The receiver on its own: a refused one never holds back the contexts.
            self.propose_narrowing(sig, self.narrowed_params(sig, write));
            if receivers.contains(t.ident.as_str())
                && let Some(edit) = self.narrowed_receiver(sig)
            {
                self.propose_narrowing(sig, vec![edit]);
            }
        }
        for m in members {
            let ObjectMember::ImplObject(imp) = m else {
                continue;
            };
            for b in &imp.hooks {
                let name = match b.kind {
                    sims_antics::v2::ast::LifecycleKind::Init => "init",
                    sims_antics::v2::ast::LifecycleKind::Run => "run",
                    sims_antics::v2::ast::LifecycleKind::Load => "load",
                    sims_antics::v2::ast::LifecycleKind::Reset => "reset",
                    sims_antics::v2::ast::LifecycleKind::Cleanup => "cleanup",
                };
                let Some(sig) = self.signature(b.span, name) else {
                    continue;
                };
                let write = needs.get(&(b.span.line, b.span.column)).copied();
                let edits = self.narrowed_params(&sig, write);
                self.propose_narrowing(&sig, edits);
                // A hook runs as the object, and no tree calls it: its receiver narrows as a
                // tree's that runs as the object does, once the trees' receivers are settled.
                let receiver = write.is_some_and(|w| !w.has(Capability::Actor))
                    && names(&sig).iter().all(|w| {
                        !SELF_WORDS.contains(w) && (!writers.contains(w) || receivers.contains(w))
                    })
                    && !self.tokens[sig.close..sig.end]
                        .iter()
                        .any(|t| matches!(t.kind, K::RawBlock(_)));
                if receiver && let Some(edit) = self.narrowed_receiver(&sig) {
                    self.propose_narrowing(&sig, vec![edit]);
                }
            }
        }
    }

    /// The edits writing `&` for each `name: &mut Context` parameter of `sig` whose context
    /// `write` (its unit's, as lowering found it) leaves out. None without a need.
    fn narrowed_params(&self, sig: &Signature, write: Option<CapSet>) -> Vec<TextEdit> {
        let Some(write) = write else {
            return Vec::new();
        };
        let mut edits = Vec::new();
        for &(a, b) in &sig.segments {
            // `name: &mut Type`.
            let toks = &self.tokens[a..=b];
            let [K::Ident(_), K::Colon, K::Amp, K::Ident(m), K::Ident(ty)] =
                toks.iter().map(|t| &t.kind).collect::<Vec<_>>()[..]
            else {
                continue;
            };
            if m != "mut" {
                continue;
            }
            let cap = match ty.as_str() {
                "Sim" => Capability::Actor,
                ty => match Capability::ALL.into_iter().find(|c| c.type_name() == ty) {
                    Some(c) => c,
                    None => continue,
                },
            };
            if write.has(cap) {
                continue;
            }
            if let Some(edit) = self.drop_mut(a + 3) {
                edits.push(edit);
            }
        }
        edits
    }

    /// The edit writing `&self` for the `&mut self` receiver of `sig`.
    fn narrowed_receiver(&self, sig: &Signature) -> Option<TextEdit> {
        let &(a, b) = sig.segments.first()?;
        let kinds: Vec<&K> = self.tokens[a..=b].iter().map(|t| &t.kind).collect();
        match kinds[..] {
            [K::Amp, K::Ident(m), K::Ident(s)] if m == "mut" && s == "self" => self.drop_mut(a + 1),
            _ => None,
        }
    }

    /// The edit deleting the `mut` at token `at` and the space after it.
    fn drop_mut(&self, at: usize) -> Option<TextEdit> {
        let start = self.offset(self.tokens[at].span)?;
        let end = self.offset(self.tokens[at + 1].span)?;
        (self.source.get(start..end)?.trim() == "mut").then(|| TextEdit {
            start,
            end,
            replacement: String::new(),
        })
    }

    /// Proposes `edits`, the narrowing of `sig`, as one `narrow_contexts` finding.
    fn propose_narrowing(&mut self, sig: &Signature, edits: Vec<TextEdit>) {
        if edits.is_empty() {
            return;
        }
        let saved = self.stmt.take();
        self.propose(
            NARROW_CONTEXTS,
            self.tokens[sig.fn_at].span,
            format!(
                "{} `&mut` in this signature the body does not need",
                edits.len()
            ),
            "write `&`: the body writes none of it (`&self`, `me: &Actor`, `lot: &Lot`, ..)"
                .to_owned(),
            String::new(),
            edits,
            None,
        );
        self.stmt = saved;
    }

    /// The signature rewrite of tree `t` (see [`Self::explicit_contexts`]), or `None` where its
    /// signature does not sit as the formatter writes it or already declares a context.
    fn tree_contexts(&self, t: &TreeMemberDecl, read: CapSet, write: CapSet) -> Option<Rewrite> {
        if !t.ctx.contexts.is_empty() || t.ctx.sim_access != sims_antics::v2::ast::SimAccess::Value
        {
            return None;
        }
        let sig = self.signature(t.span, &t.ident)?;
        let mut edits = Vec::new();
        let mut caps: Vec<Capability> = Vec::new();
        let mut decls: Vec<String> = Vec::new();
        let decl = |cap: Capability| {
            format!(
                "{}: &{}{}",
                cap.param_name(),
                if write.has(cap) { "mut " } else { "" },
                cap.type_name()
            )
        };
        if t.inherit_context {
            caps.push(Capability::Actor);
            decls.push(decl(Capability::Actor));
            edits.push(self.drop_inherit(sig.fn_at)?);
        }
        if t.sim_binding.is_some() {
            // `name: Sim` -> `name: &Sim` / `name: &mut Sim`.
            let (a, b) = sig.segments.get(sig.lead.checked_sub(1)?).copied()?;
            let ty = (a..=b)
                .rev()
                .find(|&k| matches!(&self.tokens[k].kind, K::Ident(w) if w == "Sim"))?;
            if self.tokens[ty - 1].kind != K::Colon {
                return None;
            }
            let at = self.offset(self.tokens[ty].span)?;
            edits.push(TextEdit {
                start: at,
                end: at,
                replacement: if write.has(Capability::Actor) {
                    "&mut ".to_owned()
                } else {
                    "&".to_owned()
                },
            });
        }
        for cap in AMBIENT {
            if read.has(cap) {
                caps.push(cap);
                decls.push(decl(cap));
            }
        }
        if !decls.is_empty() {
            edits.push(self.insert_params(&sig, &decls)?);
        }
        Some(Rewrite {
            fn_at: sig.fn_at,
            end: sig.end,
            edits,
            caps,
        })
    }

    /// The signature rewrite of lifecycle hook `b`: its ambient contexts after its receiver.
    fn hook_contexts(&self, b: &LifecycleBlock, read: CapSet, write: CapSet) -> Option<Rewrite> {
        if !b.ctx.contexts.is_empty() {
            return None;
        }
        let name = match b.kind {
            sims_antics::v2::ast::LifecycleKind::Init => "init",
            sims_antics::v2::ast::LifecycleKind::Run => "run",
            sims_antics::v2::ast::LifecycleKind::Load => "load",
            sims_antics::v2::ast::LifecycleKind::Reset => "reset",
            sims_antics::v2::ast::LifecycleKind::Cleanup => "cleanup",
        };
        let sig = self.signature(b.span, name)?;
        let decls: Vec<String> = AMBIENT
            .iter()
            .filter(|c| read.has(**c))
            .map(|&c| {
                format!(
                    "{}: &{}{}",
                    c.param_name(),
                    if write.has(c) { "mut " } else { "" },
                    c.type_name()
                )
            })
            .collect();
        let mut edits = Vec::new();
        if !decls.is_empty() {
            edits.push(self.insert_params(&sig, &decls)?);
        }
        Some(Rewrite {
            fn_at: sig.fn_at,
            end: sig.end,
            edits,
            // A hook is called as `self.run()`: its contexts are its caller's to declare.
            caps: Vec::new(),
        })
    }

    /// The `fn name(..)` of the declaration at `span`: its parameter list's top-level
    /// segments, how many lead (receiver and Sim), and the token range of the whole item.
    fn signature(&self, span: Span, name: &str) -> Option<Signature> {
        let from = self.token_at(span)?;
        let fn_at = (from..self.tokens.len())
            .take(64)
            .find(|&k| matches!(&self.tokens[k].kind, K::Ident(w) if w == "fn"))?;
        if !matches!(&self.tokens.get(fn_at + 1)?.kind, K::Ident(w) if w == name) {
            return None;
        }
        let open = fn_at + 2;
        if self.tokens.get(open)?.kind != K::LParen {
            return None;
        }
        let mut segments: Vec<(usize, usize)> = Vec::new();
        let mut start = open + 1;
        let mut depth = 0i32;
        let mut close = None;
        for k in open + 1..self.tokens.len() {
            match self.tokens[k].kind {
                K::LParen | K::LBracket | K::HashBracket | K::Lt => depth += 1,
                K::RParen if depth == 0 => {
                    if k > start {
                        segments.push((start, k - 1));
                    }
                    close = Some(k);
                    break;
                }
                K::RParen | K::RBracket | K::Gt => depth -= 1,
                K::Comma if depth == 0 => {
                    segments.push((start, k - 1));
                    start = k + 1;
                }
                K::LBrace | K::Semicolon | K::Eof => return None,
                _ => {}
            }
        }
        let close = close?;
        // The receiver (`&self`, `&mut self`, `self`) and the Sim (`name: Sim`) lead.
        let is_self = |&(a, b): &(usize, usize)| {
            (a..=b).any(|k| matches!(&self.tokens[k].kind, K::Ident(w) if w == "self"))
        };
        let is_sim = |&(a, b): &(usize, usize)| {
            b == a + 2
                && self.tokens[a + 1].kind == K::Colon
                && matches!(&self.tokens[b].kind, K::Ident(w) if w == "Sim")
        };
        let mut lead = 0;
        if segments.first().is_some_and(is_self) {
            lead = 1;
        }
        if segments.get(lead).is_some_and(is_sim) {
            lead += 1;
        }
        let body = (close..self.tokens.len()).find(|&k| match self.tokens[k].kind {
            K::LBrace => true,
            K::Semicolon | K::Eof => false,
            _ => false,
        })?;
        let end = self.closing_brace(body)?;
        Some(Signature {
            fn_at,
            open,
            close,
            segments,
            lead,
            end,
        })
    }

    /// The edit declaring `decls` after the signature's leading parameters.
    fn insert_params(&self, sig: &Signature, decls: &[String]) -> Option<TextEdit> {
        let list = decls.join(", ");
        if sig.lead == 0 {
            let at = self.offset(self.tokens[sig.open].span)? + 1;
            return Some(TextEdit {
                start: at,
                end: at,
                replacement: if sig.segments.is_empty() {
                    list
                } else {
                    format!("{list}, ")
                },
            });
        }
        // Before the `,` or `)` after the last leading parameter.
        let (_, b) = sig.segments[sig.lead - 1];
        let next = b + 1;
        if !(next == sig.close || self.tokens[next].kind == K::Comma) {
            return None;
        }
        let at = self.offset(self.tokens[next].span)?;
        Some(TextEdit {
            start: at,
            end: at,
            replacement: format!(", {list}"),
        })
    }

    /// The edit dropping `context = inherit` from the `#[bhav(..)]` above the `fn` at `fn_at`.
    fn drop_inherit(&self, fn_at: usize) -> Option<TextEdit> {
        let fn_off = self.offset(self.tokens[fn_at].span)?;
        let head = &self.source[..fn_off];
        let attr = head.rfind("#[bhav(")?;
        let close = attr + head[attr..].find(")]")?;
        let inner = &head[attr + "#[bhav(".len()..close];
        let words = "context = inherit";
        let k = attr + "#[bhav(".len() + inner.find(words)?;
        let (start, end, replacement) = if head[..k].ends_with(", ") {
            (k - 2, k + words.len(), "")
        } else if head[k + words.len()..].starts_with(", ") {
            (k, k + words.len() + 2, "")
        } else if inner.trim() == words {
            (attr, close + 2, "#[bhav]")
        } else {
            return None;
        };
        Some(TextEdit {
            start,
            end,
            replacement: replacement.to_owned(),
        })
    }

    /// The token index of the `,` or `)` that ends the call argument starting at `from`.
    fn arg_end(&self, from: usize) -> Option<usize> {
        let mut depth = 0i32;
        for k in from..self.tokens.len() {
            match self.tokens[k].kind {
                K::LParen | K::LBracket | K::HashBracket | K::LBrace => depth += 1,
                K::RParen if depth == 0 => return Some(k),
                K::RParen | K::RBracket | K::RBrace => depth -= 1,
                K::Comma if depth == 0 => return Some(k),
                K::Eof => return None,
                _ => {}
            }
        }
        None
    }
}

/// One signature's rewrite.
struct Rewrite {
    fn_at: usize,
    /// The token index of the body's `}`.
    end: usize,
    edits: Vec<TextEdit>,
    /// The contexts its calls now pass.
    caps: Vec<Capability>,
}

/// A `fn name(..)` signature's tokens.
struct Signature {
    fn_at: usize,
    open: usize,
    close: usize,
    /// Each top-level parameter's first and last token.
    segments: Vec<(usize, usize)>,
    /// How many of them are the receiver and the Sim.
    lead: usize,
    /// The token index of the body's `}`.
    end: usize,
}
