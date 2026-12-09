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
        let mut stores = BTreeMap::new();
        let mut j = open + 1;
        while j < prev {
            let Some(K::Int(n)) = src.kind(j + 2) else {
                return None;
            };
            if !src.ident(j, "temp")
                || src.kind(j + 1) != Some(&K::LBracket)
                || src.kind(j + 3) != Some(&K::RBracket)
                || src.kind(j + 4) != Some(&K::Assign)
                || src
                    .start(j + 4)
                    .is_none_or(|at| src.text[at..].starts_with(":="))
            {
                return None;
            }
            let end = (j + 5..prev)
                .find(|&e| src.tree.encl[e] == Some(open) && src.kind(e) == Some(&K::Semicolon))?;
            let value = src.slice(j + 5, end.checked_sub(1)?)?.to_owned();
            if stores.insert(u8::try_from(*n).ok()?, value).is_some() {
                return None;
            }
            j = end + 1;
        }
        return Some(Prefix {
            range: src.start(kw)?..src.end(prev)?,
            stores,
        });
    }
}

/// The temp each parameter takes, in order (a positional parameter its place's).
fn temp_slots(slots: &[AbiParamSlot]) -> Option<Vec<u8>> {
    let mut place = 0u8;
    slots
        .iter()
        .map(|s| match s {
            AbiParamSlot::Positional => {
                place += 1;
                Some(place - 1)
            }
            AbiParamSlot::Temp(k) => Some(*k),
            AbiParamSlot::StackObj => None,
        })
        .collect()
}

/// The callee's key in [`Callees::params`].
fn callee_key(p: &PassThrough) -> Option<(Option<String>, String)> {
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
) -> Option<(String, bool)> {
    let temps = temp_slots(slots)?;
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
    let mut taken = BTreeSet::new();
    // Inside `unsafe { }` a temp nothing names is read by number.
    let in_unsafe = src.in_unsafe(p.temps);
    let register = |k: u8| in_unsafe.then(|| format!("temp[{k}]"));
    for &k in &temps {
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

/// The rewrites writing the pass-through `p` as the typed call to a callee taking `slots`.
fn typed_rewrites(src: &Src, p: &PassThrough, slots: &[AbiParamSlot]) -> Option<Vec<Rewrite>> {
    let pre = prefix(src, p);
    let (call, takes) = typed_call(src, p, slots, pre.as_ref())?;
    let mut out = vec![Rewrite {
        range: src.start(p.head)?..src.end(p.close)?,
        text: call,
    }];
    if takes {
        // The run's line goes whole when nothing else is on it.
        let mut range = pre?.range;
        let line = src.text[..range.start].rfind('\n').map_or(0, |n| n + 1);
        if src.text[line..range.start].trim().is_empty() && src.text[range.end..].starts_with('\n')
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

/// Each pass-through to a callee declaring word parameters, as its typed call: one group a
/// call, disjoint (a call in another's arguments waits a round).
fn call_groups(src: &Src, callees: &Callees, sites: &[PassThrough]) -> Vec<Vec<Rewrite>> {
    let mut groups: Vec<Vec<Rewrite>> = sites
        .iter()
        .filter_map(|p| {
            let slots = callees.params.get(&callee_key(p)?)?;
            typed_rewrites(src, p, slots)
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
            .map(|p| typed_rewrites(src, p, &temps))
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
            // Externs (each with its calls), then calls, by the bytes; then, behavioral,
            // the calls the bytes refused, by the proofs.
            for step in 0..3 {
                if step == 2 && !self.behavioral {
                    break;
                }
                let Some(found) = callees(&text, &std_globals) else {
                    break;
                };
                let Some(src) = Src::new(&text) else {
                    break;
                };
                let sites = pass_throughs(&src);
                let groups = if step == 0 {
                    extern_groups(&src, &found, &sites)
                } else {
                    call_groups(&src, &found, &sites)
                };
                if groups.is_empty() {
                    continue;
                }
                if step == 2 {
                    let fixes = groups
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
        apply_groups(text, &call_groups(&src, &found, &sites))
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
