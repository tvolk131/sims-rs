//! v3.2 Wave 6G-2: each pass-through its callee's parameters can name, as a typed call.
//!
//! A callee declaring word parameters (positional, or `#[temp(k)]`) takes them by name:
//! `f(sim, temps(a, b))` to `fn f(.., x: i16, y: i16)` is `f(sim, a, b)`. Each temp the call
//! passes that no `temps(..)` entry stages is the `#[temp(k)]` binding in scope, or the value
//! of the run of raw stores right before the statement, which the call then makes itself:
//! `unsafe { temp[1] = v; } 'b: { if self.f(sim, temps) {` is `'b: { if self.f(sim, x, v) {`
//! (the block a label opens runs nothing first). Inside `unsafe { }`, a temp none of these
//! names is read by number (`temp[k]`, the word the call passes on unchanged).
//!
//! v3.4 Wave 10B-1: a callee's `#[stack_obj]` parameter takes the object the call passes last
//! (where the compiler reads the cursor of a pass-through), the words their places around it:
//! `f(sim, obj, temps(3))` to `fn f(.., x: i16, #[stack_obj] o: Object)` is `f(sim, 3, obj)`.
//! A run of stores may follow other statements in its `unsafe { }` block, which stay
//! (`unsafe { stack_obj = o; temp[0] = v; }`), where none of them names a temp. In behavioral
//! mode a call left outside `unsafe { }` with a temp nothing names reads it by number in the
//! block [`super::with_temps`] would write around the macro ([`register_rewrites`]).
//!
//! An `extern mod` fn the file declares with no parameters, or with positional words alone,
//! all of whose calls pass the temps, takes `#[temp(k)]` parameters for the temps the calls
//! stage. Its calls then name them: `#[temp(k)]` parameters store nothing for a binding of
//! their own temp, which is how the pass-through built them.
//!
//! Each call, and each extern with all its calls, is one group. A group is kept where the
//! object builds the same bytes. In behavioral mode a call the bytes refuse (a typed call
//! of literal words is an immediate call, not the temps') is kept where its tree's proof
//! holds ([`Model::behavioral_fixes`]). The pass-throughs left are written with
//! `call_with_temps!(..)` ([`super::with_temps`]).

use super::with_temps::{PassThrough, Src, pass_throughs};
use super::*;
use crate::zero_temp::{Callees, callees};
use sims_antics::v2::ast::AbiParamSlot;
use sims_antics::v2::lexer::TokenKind as K;
use sims_antics_lint::{Applicability, LintFix, TextEdit};

/// The run of raw stores (`unsafe { temp[k] = v; .. }`) right before a call's statement, past
/// the openings of plain and labelled blocks: its range, and each temp's value.
struct Prefix {
    range: std::ops::Range<usize>,
    /// Whether the run is the whole `unsafe { }` block (else its trailing statements).
    whole: bool,
    stores: BTreeMap<u8, String>,
}

/// The [`Prefix`] of the statement holding the pass-through `p`.
fn prefix(src: &Src, p: &PassThrough) -> Option<Prefix> {
    let mut b = src.block_of(p.temps)?;
    let mut s = src.stmt_start(b, p.head);
    loop {
        let prev = s.checked_sub(1)?;
        if prev == b {
            // The block's first statement: the block must be a statement of its own (plain
            // or labelled), which runs nothing before its first statement.
            let q = b.checked_sub(1)?;
            let start = if src.kind(q) == Some(&K::Colon)
                && matches!(src.kind(q.checked_sub(1)?), Some(K::Label(_)))
            {
                q - 1
            } else if matches!(src.kind(q), Some(K::Semicolon | K::LBrace | K::RBrace)) {
                b
            } else {
                return None;
            };
            let outer = src.block_of(start)?;
            if src.stmt_start(outer, start) != start {
                return None;
            }
            (s, b) = (start, outer);
            continue;
        }
        if src.kind(prev) != Some(&K::RBrace) {
            return None;
        }
        let open = *src.tree.pair.get(&prev)?;
        let kw = open.checked_sub(1)?;
        if !src.is_unsafe_brace(open) || src.stmt_start(b, kw) != kw {
            return None;
        }
        // The block's statements, each `(first token, its `;`)`.
        let mut stmts = Vec::new();
        let mut j = open + 1;
        while j < prev {
            let end = (j..prev)
                .find(|&e| src.tree.encl[e] == Some(open) && src.kind(e) == Some(&K::Semicolon))?;
            stmts.push((j, end));
            j = end + 1;
        }
        // The run is the block's trailing raw stores; statements before them stay (v3.4
        // Wave 10B-1: `unsafe { stack_obj = o; temp[0] = v; }` keeps `stack_obj = o;`).
        let is_store = |j: usize| {
            src.ident(j, "temp")
                && src.kind(j + 1) == Some(&K::LBracket)
                && matches!(src.kind(j + 2), Some(K::Int(_)))
                && src.kind(j + 3) == Some(&K::RBracket)
                && src.kind(j + 4) == Some(&K::Assign)
                && src
                    .start(j + 4)
                    .is_some_and(|at| !src.text[at..].starts_with(":="))
        };
        let lead = stmts.len()
            - stmts
                .iter()
                .rev()
                .take_while(|&&(j, _)| is_store(j))
                .count();
        if lead == stmts.len() {
            return None;
        }
        // A leading statement reading a temp the run stores would read it before the store.
        if stmts[..lead]
            .iter()
            .any(|&(a, e)| (a..e).any(|t| src.ident(t, "temp")))
        {
            return None;
        }
        let mut stores = BTreeMap::new();
        for &(j, end) in &stmts[lead..] {
            let Some(K::Int(n)) = src.kind(j + 2) else {
                return None;
            };
            let value = src.slice(j + 5, end.checked_sub(1)?)?.to_owned();
            if stores.insert(u8::try_from(*n).ok()?, value).is_some() {
                return None;
            }
        }
        let range = if lead == 0 {
            src.start(kw)?..src.end(prev)?
        } else {
            src.end(stmts[lead - 1].1)?..src.end(stmts[stmts.len() - 1].1)?
        };
        // The removal would take a comment with it (one after the kept statement's `;`).
        if slice_has_comment(&src.text[range.clone()]) {
            return None;
        }
        return Some(Prefix {
            range,
            whole: lead == 0,
            stores,
        });
    }
}

/// The temp each parameter takes, in order (a positional parameter its place's), `None` for
/// the one `#[stack_obj]` parameter (the object the call passes last).
fn temp_slots(slots: &[AbiParamSlot]) -> Option<Vec<Option<u8>>> {
    let mut place = 0u8;
    let out: Vec<Option<u8>> = slots
        .iter()
        .map(|s| match s {
            AbiParamSlot::Positional => {
                place += 1;
                Some(place - 1)
            }
            AbiParamSlot::Temp(k) => Some(*k),
            AbiParamSlot::StackObj => None,
        })
        .collect();
    (out.iter().filter(|k| k.is_none()).count() <= 1).then_some(out)
}

/// The callee's key in [`Callees::params`].
pub(super) fn callee_key(p: &PassThrough) -> Option<(Option<String>, String)> {
    match (p.path.as_slice(), p.module) {
        ([f], false) | ([_, f], false) => Some((None, f.clone())),
        ([m, f], true) => Some((Some(m.clone()), f.clone())),
        _ => None,
    }
}

/// The typed call for the pass-through `p` to a callee whose parameters are `slots`, and
/// whether it takes the [`Prefix`] `pre` (whole: each of its stores a parameter's).
fn typed_call(
    src: &Src,
    p: &PassThrough,
    slots: &[AbiParamSlot],
    pre: Option<&Prefix>,
    force: bool,
) -> Option<(String, bool)> {
    let order = temp_slots(slots)?;
    let temps: Vec<u8> = order.iter().flatten().copied().collect();
    if temps.is_empty() {
        return None;
    }
    let own = |n: u8, value: &str, single: bool| {
        value.replace(' ', "") == format!("temp[{n}]")
            || (single
                && src
                    .binding_at(p.temps, n)
                    .is_some_and(|(name, _)| name == value))
    };
    // A word staged for no parameter must already be in its temp.
    for (n, &(a, b)) in p.staged.iter().enumerate() {
        let n = u8::try_from(n).ok()?;
        if !temps.contains(&n) && !own(n, src.slice(a, b)?, a == b) {
            return None;
        }
    }
    let mut values: Vec<String> = p.kept_text(src)?.into_iter().map(str::to_owned).collect();
    // A `#[stack_obj]` parameter's object is the call's last argument before the temps (where
    // the compiler reads it); it takes its place among the words.
    let mut object = if order.contains(&None) {
        Some(values.pop()?)
    } else {
        None
    };
    let mut taken = BTreeSet::new();
    // Inside `unsafe { }` a temp nothing names is read by number.
    let in_unsafe = src.in_unsafe(p.temps) || force;
    let register = |k: u8| in_unsafe.then(|| format!("temp[{k}]"));
    for &slot in &order {
        let Some(k) = slot else {
            values.push(object.take()?);
            continue;
        };
        if let Some(&(a, b)) = p.staged.get(usize::from(k)) {
            let value = src.slice(a, b)?;
            if value.replace(' ', "") == format!("temp[{k}]") {
                values.push(register(k)?);
            } else {
                values.push(value.to_owned());
            }
        } else if let Some((name, _)) = src.binding_at(p.temps, k) {
            values.push(name.to_owned());
        } else if let Some(value) = pre.and_then(|pre| pre.stores.get(&k)) {
            taken.insert(k);
            values.push(value.clone());
        } else {
            values.push(register(k)?);
        }
    }
    // The run of stores goes whole or stays whole.
    let takes = !taken.is_empty();
    if takes && pre.is_some_and(|pre| pre.stores.keys().copied().collect::<BTreeSet<_>>() != taken)
    {
        return None;
    }
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    Some((p.call_with(src, &values)?, takes))
}

/// Which typed calls [`call_groups`] writes. Each kind is tried in a step of its own: a step's
/// trials have a build budget, which candidates of another kind in the same tree would spend.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The typed calls of Wave 6G-2: no `#[stack_obj]` parameter, and a store run that is its
    /// whole `unsafe { }` block.
    Plain,
    /// v3.4 Wave 10B-1's: a `#[stack_obj]` parameter, or a store run after other statements.
    Wider,
    /// The register form ([`register_rewrites`]).
    Register,
}

/// The rewrites writing the pass-through `p` as the typed call to a callee taking `slots`,
/// and whether it is [`Kind::Wider`].
fn typed_rewrites(
    src: &Src,
    p: &PassThrough,
    slots: &[AbiParamSlot],
) -> Option<(Vec<Rewrite>, bool)> {
    let pre = prefix(src, p);
    let (call, takes) = typed_call(src, p, slots, pre.as_ref(), false)?;
    let wider = slots.iter().any(|s| matches!(s, AbiParamSlot::StackObj))
        || (takes && pre.as_ref().is_some_and(|pre| !pre.whole));
    let out = vec![Rewrite {
        range: src.start(p.head)?..src.end(p.close)?,
        text: call,
    }];
    Some((
        with_prefix(src, out, takes.then_some(pre).flatten())?,
        wider,
    ))
}

/// Behavioral (v3.4 Wave 10B-1): the pass-through `p` outside `unsafe { }` whose typed call
/// needs a temp nothing names, as that call reading it by number in the `unsafe { }` block
/// [`super::with_temps`] would write around `call_with_temps!(..)`: `unsafe { f(c, temp[0]) }`
/// for `unsafe { call_with_temps!(f(c)) }`. Its build stores the word into its own temp
/// (other bytes), so each is kept where its tree's proof holds.
fn register_rewrites(src: &Src, p: &PassThrough, slots: &[AbiParamSlot]) -> Option<Vec<Rewrite>> {
    if src.in_unsafe(p.temps) {
        return None;
    }
    let pre = prefix(src, p);
    let (call, takes) = typed_call(src, p, slots, pre.as_ref(), true)?;
    // A call naming every word is the typed call's, tried before.
    if typed_call(src, p, slots, pre.as_ref(), false).is_some() {
        return None;
    }
    let block = src.block_of(p.temps)?;
    let first = src.stmt_start(block, p.head);
    // An expression statement: the call (under `?`) and its `;`, in the block.
    let after = if src.kind(p.close + 1) == Some(&K::Question) {
        p.close + 2
    } else {
        p.close + 1
    };
    let out = if first == p.head && src.kind(after) == Some(&K::Semicolon) {
        let tail = src.text.get(src.end(p.close)?..src.end(after)?)?;
        vec![Rewrite {
            range: src.start(first)?..src.end(after)?,
            text: format!("unsafe {{ {call}{tail} }}"),
        }]
    } else {
        vec![Rewrite {
            range: src.start(p.head)?..src.end(p.close)?,
            text: format!("unsafe {{ {call} }}"),
        }]
    };
    with_prefix(src, out, takes.then_some(pre).flatten())
}

/// `out` and, where the call takes it, the removal of its [`Prefix`].
fn with_prefix(src: &Src, mut out: Vec<Rewrite>, pre: Option<Prefix>) -> Option<Vec<Rewrite>> {
    if let Some(pre) = pre {
        // The run's line goes whole when nothing else is on it.
        let mut range = pre.range;
        let line = src.text[..range.start].rfind('\n').map_or(0, |n| n + 1);
        if pre.whole
            && src.text[line..range.start].trim().is_empty()
            && src.text[range.end..].starts_with('\n')
        {
            range = line..range.end + 1;
        }
        out.push(Rewrite {
            range,
            text: String::new(),
        });
    }
    Some(out)
}

/// Whether no two of `group`'s rewrites touch the same bytes (an insertion at a point
/// another's range starts or ends at is apart from it, but two at one point are not).
fn disjoint(group: &[Rewrite]) -> bool {
    let mut ranges: Vec<&std::ops::Range<usize>> = group.iter().map(|r| &r.range).collect();
    ranges.sort_by_key(|r| (r.start, r.end));
    ranges
        .windows(2)
        .all(|w| w[0].end <= w[1].start && w[0] != w[1])
}

/// The byte span a group touches.
fn span_of(group: &[Rewrite]) -> std::ops::Range<usize> {
    let start = group.iter().map(|r| r.range.start).min().unwrap_or(0);
    let end = group.iter().map(|r| r.range.end).max().unwrap_or(0);
    start..end
}

/// `groups` with the groups of one `fn` of `text` that write the same text joined: a proof
/// keeps all of them or none. One kept alone would part copies a later pass joins (two
/// branches ending in one call, its tail hoisted), and leave the tree with more `unsafe`.
fn same_text_joined(text: &str, groups: Vec<Vec<Rewrite>>) -> Vec<Vec<Rewrite>> {
    let mut joined: BTreeMap<(Option<usize>, Vec<String>), Vec<Rewrite>> = BTreeMap::new();
    let mut order = Vec::new();
    for g in groups {
        let at = text[..span_of(&g).start].rfind("fn ");
        let key = (at, g.iter().map(|r| r.text.clone()).collect::<Vec<_>>());
        if !joined.contains_key(&key) {
            order.push(key.clone());
        }
        joined.entry(key).or_default().extend(g);
    }
    order
        .into_iter()
        .filter_map(|k| joined.remove(&k))
        .collect()
}

/// Each pass-through to a callee declaring word parameters, as its typed call of `kind`: one
/// group a call, disjoint (a call in another's arguments waits a round).
fn call_groups(
    src: &Src,
    callees: &Callees,
    sites: &[PassThrough],
    kind: Kind,
) -> Vec<Vec<Rewrite>> {
    let mut groups: Vec<Vec<Rewrite>> = sites
        .iter()
        .filter_map(|p| {
            let slots = callees.params.get(&callee_key(p)?)?;
            match kind {
                Kind::Register => register_rewrites(src, p, slots),
                _ => {
                    let (g, wider) = typed_rewrites(src, p, slots)?;
                    (wider == (kind == Kind::Wider)).then_some(g)
                }
            }
        })
        .collect();
    groups.sort_by_key(|g| {
        let s = span_of(g);
        (s.end - s.start, s.start)
    });
    let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
    groups.retain(|g| {
        let s = span_of(g);
        if taken.iter().any(|r| r.start < s.end && s.start < r.end) {
            return false;
        }
        taken.push(s);
        true
    });
    groups
}

/// Each open `extern mod` fn ([`Callees::open_externs`]) all of whose calls pass the temps,
/// with `#[temp(k)]` parameters for the temps they stage, and its calls naming them: one
/// group an extern.
fn extern_groups(src: &Src, callees: &Callees, sites: &[PassThrough]) -> Vec<Vec<Rewrite>> {
    let mut out = Vec::new();
    for (m, f) in &callees.open_externs {
        let Some(slots) = callees.params.get(&(Some(m.clone()), f.clone())) else {
            continue;
        };
        let mine: Vec<&PassThrough> = sites
            .iter()
            .filter(|p| p.module && p.path.len() == 2 && p.path[0] == *m && p.path[1] == *f)
            .collect();
        let calls = (0..src.tokens.len())
            .filter(|&k| {
                src.ident(k, m)
                    && src.kind(k + 1) == Some(&K::ColonColon)
                    && src.ident(k + 2, f)
                    && !matches!(src.kind(k.wrapping_sub(1)), Some(K::Dot | K::ColonColon))
            })
            .count();
        if mine.is_empty() || calls != mine.len() {
            continue;
        }
        let width = if slots.is_empty() {
            mine.iter().map(|p| p.staged.len()).max().unwrap_or(0)
        } else {
            slots.len()
        };
        if width == 0 || width > 8 {
            continue;
        }
        let temps: Vec<AbiParamSlot> = (0..width)
            .filter_map(|k| u8::try_from(k).ok().map(AbiParamSlot::Temp))
            .collect();
        let Some(mut group) = mine
            .iter()
            .map(|p| typed_rewrites(src, p, &temps).map(|(g, _)| g))
            .collect::<Option<Vec<_>>>()
            .map(|g| g.concat())
        else {
            continue;
        };
        let Some(decl) = extern_decl(src, m, f, slots.len(), width) else {
            continue;
        };
        group.extend(decl);
        // Two calls taking one run of stores (`f(temps) && f(temps)` after it), or a call
        // in another's arguments, touch one range twice: no group.
        if !disjoint(&group) {
            continue;
        }
        out.push(group);
    }
    out
}

/// The rewrites declaring `m::f`'s `width` words as `#[temp(k)]` parameters: its positional
/// parameters (`positional` of them) marked, or new ones `arg_k: i16`.
fn extern_decl(
    src: &Src,
    m: &str,
    f: &str,
    positional: usize,
    width: usize,
) -> Option<Vec<Rewrite>> {
    let module = (0..src.tokens.len()).find(|&j| {
        src.ident(j, "mod") && src.ident(j + 1, m) && src.kind(j + 2) == Some(&K::LBrace)
    })? + 2;
    let end = *src.tree.pair.get(&module)?;
    let open = (module..end).find(|&k| {
        src.tree.encl[k] == Some(module)
            && src.ident(k, "fn")
            && src.ident(k + 1, f)
            && src.kind(k + 2) == Some(&K::LParen)
    })? + 2;
    let close = *src.tree.pair.get(&open)?;
    let params = src.args(open, close);
    // A context parameter is a reference (`me: &mut Actor`).
    let words: Vec<usize> = params
        .iter()
        .filter(|&&(a, _)| src.kind(a + 2) != Some(&K::Amp))
        .map(|&(a, _)| a)
        .collect();
    if words.len() != positional {
        return None;
    }
    if positional > 0 {
        return words
            .iter()
            .enumerate()
            .map(|(k, &a)| {
                let at = src.start(a)?;
                Some(Rewrite {
                    range: at..at,
                    text: format!("#[temp({k})] "),
                })
            })
            .collect();
    }
    let new: Vec<String> = (0..width)
        .map(|k| format!("#[temp({k})] arg_{k}: i16"))
        .collect();
    let at = src.start(close)?;
    Some(vec![Rewrite {
        range: at..at,
        text: if params.is_empty() {
            new.join(", ")
        } else {
            format!(", {}", new.join(", "))
        },
    }])
}

/// The most builds a round of [`Model::typed_temp_calls`] spends on each kind of group.
const TYPED_TEMP_BUILDS: usize = 32;

/// The most rounds [`Model::typed_temp_calls`] runs.
const TYPED_TEMP_ROUNDS: usize = 4;

impl Model {
    /// `text` with each pass-through its callee's parameters can name written as the typed
    /// call (see the module docs): externs first, then each call, kept where the object
    /// builds the same bytes or (behavioral mode) where the tree's proof holds.
    pub(super) fn typed_temp_calls(
        &self,
        mut text: String,
        (mut recompiled, mut checks): (RecompiledFile, BTreeMap<u16, TreeCheck>),
        cache: &mut TreeCheckCache,
    ) -> (String, RecompiledFile, BTreeMap<u16, TreeCheck>) {
        let std_globals: BTreeMap<&'static str, usize> = std_global_table()
            .values()
            .map(|g| (g.name, g.params))
            .collect();
        for _ in 0..TYPED_TEMP_ROUNDS {
            if !text.contains("temps") {
                break;
            }
            let before = text.clone();
            // Externs (each with its calls), then calls (plain, then wider), by the bytes;
            // then, behavioral, the calls the bytes refused (plain, then wider), by the
            // proofs; then the calls left reading their temps by number
            // ([`register_rewrites`]), by the proofs.
            for step in 0..6 {
                if step >= 3 && !self.behavioral {
                    break;
                }
                let Some(found) = callees(&text, &std_globals) else {
                    break;
                };
                let Some(src) = Src::new(&text) else {
                    break;
                };
                let sites = pass_throughs(&src);
                let kind = match step {
                    1 | 3 => Kind::Plain,
                    2 | 4 => Kind::Wider,
                    _ => Kind::Register,
                };
                let groups = if step == 0 {
                    extern_groups(&src, &found, &sites)
                } else {
                    call_groups(&src, &found, &sites, kind)
                };
                if groups.is_empty() {
                    continue;
                }
                if step >= 3 {
                    let fixes = same_text_joined(&text, groups)
                        .into_iter()
                        .map(|g| LintFix {
                            edits: g
                                .into_iter()
                                .map(|r| TextEdit {
                                    start: r.range.start,
                                    end: r.range.end,
                                    replacement: r.text,
                                })
                                .collect(),
                            imports: Vec::new(),
                            applicability: Applicability::MachineApplicable,
                        })
                        .collect();
                    (text, recompiled, checks) =
                        self.behavioral_fixes(text, (recompiled, checks), cache, fixes, false);
                    continue;
                }
                self.refresh_incremental_base(&text, &recompiled.iff_bytes);
                let base = text.clone();
                let ok = |g: &[Vec<Rewrite>]| {
                    self.same_bytes(&apply_groups(&base, g), &recompiled.iff_bytes)
                };
                let kept = keep_joint(&groups, &ok, TYPED_TEMP_BUILDS);
                if !kept.is_empty() {
                    text = apply_groups(&base, &kept);
                }
            }
            if text == before {
                break;
            }
        }
        (text, recompiled, checks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A callee's module (or none) and name, with its parameter slots.
    type Callee<'a> = ((Option<&'a str>, &'a str), Vec<AbiParamSlot>);

    fn typed(text: &str, params: &[Callee]) -> String {
        let mut found = Callees::default();
        for ((m, f), slots) in params {
            found
                .params
                .insert((m.map(str::to_owned), (*f).to_owned()), slots.clone());
        }
        let src = Src::new(text).expect("tokenizes");
        let sites = pass_throughs(&src);
        // Both typed kinds, as the bytes steps try them (one group a call, disjoint).
        let mut groups = call_groups(&src, &found, &sites, Kind::Plain);
        groups.extend(call_groups(&src, &found, &sites, Kind::Wider));
        apply_groups(text, &groups)
    }

    #[test]
    fn staged_words_bindings_and_a_store_run_name_the_parameters() {
        use AbiParamSlot::{Positional, Temp};
        let body = |b: &str| {
            format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n")
        };
        let pair = vec![Positional, Positional];
        assert_eq!(
            typed(
                &body("        globals::h(temps(3, x))?;"),
                &[((Some("globals"), "h"), pair.clone())]
            ),
            body("        globals::h(3, x)?;")
        );
        // A binding of the temp, then a store run before a labelled block.
        assert_eq!(
            typed(
                &body(
                    "        #[temp(0)] let mut v = 1;\n        unsafe { temp[1] = s; }\n        'b: {\n            if self.g(sim, temps) {\n                break 'b;\n            }\n        }"
                ),
                &[((None, "g"), pair.clone())]
            ),
            body(
                "        #[temp(0)] let mut v = 1;\n        'b: {\n            if self.g(sim, v, s) {\n                break 'b;\n            }\n        }"
            )
        );
        // `#[temp(k)]` parameters take their temps' words.
        assert_eq!(
            typed(
                &body("        semi::j(temps(a, b));"),
                &[((Some("semi"), "j"), vec![Temp(1), Temp(0)])]
            ),
            body("        semi::j(b, a);")
        );
        // A temp with no word to name it stays the pass-through's.
        assert_eq!(
            typed(
                &body("        self.g(sim, temps(a));"),
                &[((None, "g"), pair.clone())]
            ),
            body("        self.g(sim, temps(a));")
        );
        // A store run a parameter does not take stays, and so does the call.
        assert_eq!(
            typed(
                &body(
                    "        unsafe { temp[1] = s; temp[4] = t; }\n        self.g(sim, temps(a));"
                ),
                &[((None, "g"), pair)]
            ),
            body("        unsafe { temp[1] = s; temp[4] = t; }\n        self.g(sim, temps(a));")
        );
    }

    #[test]
    fn a_stack_obj_parameter_takes_the_object_the_call_passes_last() {
        use AbiParamSlot::{Positional, StackObj};
        let body = |b: &str| {
            format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n")
        };
        // v3.4 Wave 10B-1: the words take their places around the object.
        assert_eq!(
            typed(
                &body("        self.g(sim, obj, temps(3, x))?;"),
                &[((None, "g"), vec![Positional, StackObj, Positional])]
            ),
            body("        self.g(sim, 3, obj, x)?;")
        );
        assert_eq!(
            typed(
                &body("        unsafe { temp[0] = 2; }\n        self.g(sim, obj, temps);"),
                &[((None, "g"), vec![Positional, StackObj])]
            ),
            body("        self.g(sim, 2, obj);")
        );
        // Two `#[stack_obj]` parameters name no place.
        assert_eq!(
            typed(
                &body("        self.g(sim, obj, temps(3));"),
                &[((None, "g"), vec![Positional, StackObj, StackObj])]
            ),
            body("        self.g(sim, obj, temps(3));")
        );
    }

    #[test]
    fn a_temp_nothing_names_is_read_by_number_in_the_unsafe_block_the_macro_would_take() {
        use AbiParamSlot::Positional;
        let body = |b: &str| {
            format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n")
        };
        let registered = |text: &str| {
            let mut found = Callees::default();
            found
                .params
                .insert((None, "g".to_owned()), vec![Positional, Positional]);
            let src = Src::new(text).expect("tokenizes");
            let sites = pass_throughs(&src);
            apply_groups(text, &call_groups(&src, &found, &sites, Kind::Register))
        };
        // A statement takes the `unsafe { }` whole, an expression around the call.
        assert_eq!(
            registered(&body("        self.g(sim, temps)?;")),
            body("        unsafe { self.g(sim, temp[0], temp[1])?; }")
        );
        assert_eq!(
            registered(&body(
                "        if !self.g(sim, temps(3)) {\n            return false;\n        }"
            )),
            body(
                "        if !unsafe { self.g(sim, 3, temp[1]) } {\n            return false;\n        }"
            )
        );
        // Only where the proof step asks: the bytes step leaves it.
        let bare = body("        self.g(sim, temps)?;");
        assert_eq!(
            typed(&bare, &[((None, "g"), vec![Positional, Positional])]),
            bare
        );
    }

    #[test]
    fn a_store_run_after_other_statements_in_its_block_is_taken_and_they_stay() {
        use AbiParamSlot::Positional;
        let body = |b: &str| {
            format!("impl A {{\n    fn f(&mut self, sim: &mut Sim) -> bool {{\n{b}\n    }}\n}}\n")
        };
        assert_eq!(
            typed(
                &body(
                    "        unsafe { stack_obj = o; temp[0] = 2; }\n        self.g(sim, temps);"
                ),
                &[((None, "g"), vec![Positional])]
            ),
            body("        unsafe { stack_obj = o; }\n        self.g(sim, 2);")
        );
        // A statement before the run that reads a temp stays with the run.
        let reads = body(
            "        unsafe { stack_obj = temp[0]; temp[0] = 2; }\n        self.g(sim, temps);",
        );
        assert_eq!(typed(&reads, &[((None, "g"), vec![Positional])]), reads);
        // So does a block whose stores come first.
        let first =
            body("        unsafe { temp[0] = 2; stack_obj = o; }\n        self.g(sim, temps);");
        assert_eq!(typed(&first, &[((None, "g"), vec![Positional])]), first);
        // A comment the removal would take stays, with the run.
        let noted = body(
            "        unsafe {\n            stack_obj = o; // the note\n            temp[0] = 2;\n        }\n        self.g(sim, temps);",
        );
        assert_eq!(typed(&noted, &[((None, "g"), vec![Positional])]), noted);
    }

    #[test]
    fn copies_of_one_call_in_one_fn_are_one_proof_group() {
        let text = "fn f() {\n    if c {\n        g(temps)\n    } else {\n        g(temps)\n    }\n}\nfn h() {\n    g(temps)\n}\n";
        let at = |n: usize| {
            let k = text.match_indices("g(temps)").nth(n).expect("site").0;
            vec![Rewrite {
                range: k..k + 8,
                text: "g(temp[0])".into(),
            }]
        };
        let other = vec![Rewrite {
            range: 0..2,
            text: "fn".into(),
        }];
        let joined = same_text_joined(text, vec![at(0), other.clone(), at(1), at(2)]);
        // `f`'s two copies go together; `h`'s, and another text, stay apart.
        assert_eq!(joined.len(), 3);
        let ranges = |g: &[Rewrite]| g.iter().map(|r| r.range.clone()).collect::<Vec<_>>();
        assert_eq!(
            ranges(&joined[0]),
            [ranges(&at(0)), ranges(&at(1))].concat()
        );
        assert_eq!(ranges(&joined[1]), ranges(&other));
        assert_eq!(ranges(&joined[2]), ranges(&at(2)));
    }

    #[test]
    fn an_extern_whose_calls_all_pass_the_temps_takes_temp_parameters() {
        let text = "object A {\n    extern \"L\" mod lib {\n        #[id(8200)] fn k(me: &mut Actor) -> bool;\n    }\n}\nimpl A {\n    fn f(&mut self) -> bool {\n        #[temp(0)] let w = 1;\n        lib::k(temps(w, 2))?;\n        lib::k(temps(3, 4))\n    }\n}\n";
        let mut found = Callees::default();
        found
            .params
            .insert((Some("lib".into()), "k".into()), Vec::new());
        found.open_externs.insert(("lib".into(), "k".into()));
        let src = Src::new(text).expect("tokenizes");
        let groups = extern_groups(&src, &found, &pass_throughs(&src));
        assert_eq!(groups.len(), 1);
        assert_eq!(
            apply_groups(text, &groups),
            "object A {\n    extern \"L\" mod lib {\n        #[id(8200)] fn k(me: &mut Actor, #[temp(0)] arg_0: i16, #[temp(1)] arg_1: i16) -> bool;\n    }\n}\nimpl A {\n    fn f(&mut self) -> bool {\n        #[temp(0)] let w = 1;\n        lib::k(w, 2)?;\n        lib::k(3, 4)\n    }\n}\n"
        );
        // A call that passes no temps keeps the declaration as it is.
        let other = text.replace("lib::k(temps(3, 4))", "lib::k()");
        let src = Src::new(&other).expect("tokenizes");
        assert!(extern_groups(&src, &found, &pass_throughs(&src)).is_empty());
        // Two calls taking one run of stores make no group (their deletions overlap).
        let shared = text.replace("        #[temp(0)] let w = 1;\n", "").replace(
            "        lib::k(temps(w, 2))?;\n",
            "        unsafe { temp[0] = 3; temp[1] = 5; }\n        'b: {\n            if lib::k(temps) && lib::k(temps) {\n                return true;\n            }\n        }\n",
        );
        let src = Src::new(&shared).expect("tokenizes");
        assert!(extern_groups(&src, &found, &pass_throughs(&src)).is_empty());
    }
}
