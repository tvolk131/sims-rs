//! `explicit_contexts`: the lift's rewrite of an object's v2 ambient access into the v3
//! explicit capability contexts (`me: &mut Actor`, `sim: &Sim`, `lot: &Lot`, `world: &World`,
//! `neighborhood: &Neighborhood`, `advert: &mut Advert`), with each call of a rewritten tree
//! passing the caller's contexts. Contexts take no frame word, so the object builds the same
//! bytes; the rule is proposed only in the lift's own mode (`lint` never reports it while the
//! v2 forms stand, until Stage 3's cutover).

use super::*;
use crate::v2::ast::{CapSet, Capability, LifecycleBlock, TreeMemberDecl};
use crate::v2::lexer::TokenKind as K;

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
                                receiver: t.receiver != crate::v2::ast::SelfReceiver::None,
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
        // The calls, inside the braces around the object's members.
        let Some((open, close)) = self.member_braces(first) else {
            return;
        };
        for k in open + 1..close {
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

    /// The signature rewrite of tree `t` (see [`Self::explicit_contexts`]), or `None` where its
    /// signature does not sit as the formatter writes it or already declares a context.
    fn tree_contexts(&self, t: &TreeMemberDecl, read: CapSet, write: CapSet) -> Option<Rewrite> {
        if !t.ctx.contexts.is_empty() || t.ctx.sim_access != crate::v2::ast::SimAccess::Value {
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
            crate::v2::ast::LifecycleKind::Init => "init",
            crate::v2::ast::LifecycleKind::Run => "run",
            crate::v2::ast::LifecycleKind::Load => "load",
            crate::v2::ast::LifecycleKind::Reset => "reset",
            crate::v2::ast::LifecycleKind::Cleanup => "cleanup",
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

    /// The token indices of the `{` and `}` around token `at`.
    fn member_braces(&self, at: usize) -> Option<(usize, usize)> {
        let mut depth = 0usize;
        let open = (0..at).rev().find(|&k| match self.tokens[k].kind {
            K::RBrace => {
                depth += 1;
                false
            }
            K::LBrace if depth == 0 => true,
            K::LBrace => {
                depth -= 1;
                false
            }
            _ => false,
        })?;
        Some((open, self.closing_brace(open)?))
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
