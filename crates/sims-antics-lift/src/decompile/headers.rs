//! Behavioral headers: the `#[bhav(..)]` fields and local pins the compiler gives anyway,
//! left out.

use super::*;

/// Builds a round may spend before the header pass settles for what it has proven.
const HEADER_ROUNDS: usize = 32;

/// What a tree leaves out: its `args = N`, its `locals = N`, and its locals' `#[slot(N)]`
/// pins. Each is kept again once the rebuilt tree's word it decides differs.
#[derive(Clone, Copy)]
struct Drops {
    args: bool,
    locals: bool,
    slots: bool,
}

const ALL: Drops = Drops {
    args: true,
    locals: true,
    slots: true,
};

/// A `#[bhav(..)]` header line split at the end of its label (`label = ".."`), so a field
/// spelled inside the label is never touched: `(head, fields)`.
fn split_label(line: &str) -> (&str, &str) {
    let Some(start) = line.find("label = \"") else {
        return ("", line);
    };
    let bytes = line.as_bytes();
    let mut i = start + "label = \"".len();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return line.split_at(i + 1),
            _ => i += 1,
        }
    }
    (line, "")
}

/// `fields` without `, name = <value>` (the value runs to the next `,` or `)`).
fn drop_field(fields: &str, name: &str) -> String {
    let key = format!(", {name} = ");
    let Some(at) = fields.find(&key) else {
        return fields.to_owned();
    };
    let rest = &fields[at + key.len()..];
    let end = rest.find([',', ')']).unwrap_or(rest.len());
    format!("{}{}", &fields[..at], &rest[end..])
}

/// The tree a `#[bhav(id = N, ..)]` or `#[id(N)]` line names.
fn header_id(trimmed: &str) -> Option<u16> {
    let rest = trimmed
        .strip_prefix("#[bhav(id = ")
        .or_else(|| trimmed.strip_prefix("#[id("))?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    rest[..end].parse().ok()
}

/// `line` without a leading `#[slot(N)] ` pin, when it has one before `keyword`.
fn unpinned(line: &str, keyword: &str) -> Option<String> {
    let rest = unpinned_rest(line, keyword)?;
    let indent = line.len() - line.trim_start().len();
    Some(format!("{}{keyword}{rest}", &line[..indent]))
}

/// What follows `keyword` in a `#[slot(N)] <keyword>..` line.
fn unpinned_rest<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = line.trim_start().strip_prefix("#[slot(")?;
    let close = rest.find(")] ")?;
    rest[..close]
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then_some(())?;
    rest[close + ")] ".len()..].strip_prefix(keyword)
}

/// The lines of a lifted file, with what each may leave out.
struct HeaderLines<'a> {
    lines: Vec<&'a str>,
    /// For each line, the tree it is in (a header line is its tree's).
    trees: Vec<Option<u16>>,
    /// The pinned `let` lines whose local nothing else in the tree names: the pin is what
    /// uses it (it holds the frame word), so it is kept, or the line goes when it declares
    /// the local alone.
    unread: BTreeSet<usize>,
}

/// The local a `#[slot(N)] let [mut] NAME..` line declares.
fn pinned_local(line: &str) -> Option<&str> {
    let rest = unpinned_rest(line, "let ")?;
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Whether `line` names `word` as a whole word.
fn names(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        let ok = |c: Option<char>| c.is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        ok(line[..at].chars().next_back()) && ok(line[at + word.len()..].chars().next())
    })
}

impl<'a> HeaderLines<'a> {
    fn new(text: &'a str) -> Self {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut trees = Vec::with_capacity(lines.len());
        let (mut pending, mut tree) = (None, None);
        // The line closing the tree's `fn`: a body line may sit at any indent (a lifted
        // `#[param(N)] let` is written at the line's start).
        let mut close = String::new();
        for line in &lines {
            let trimmed = line.trim_start();
            let indent = line.len() - trimmed.len();
            if tree.is_some() {
                trees.push(tree);
                if *line == close {
                    tree = None;
                }
                continue;
            }
            if let Some(id) = header_id(trimmed) {
                // A member header names the `fn` after it (and is its tree's own line).
                pending = Some(id);
                trees.push(Some(id));
                continue;
            }
            let is_fn = trimmed.starts_with("fn ")
                || trimmed.starts_with("pub fn ")
                || (trimmed.starts_with("#[") && trimmed.contains("] fn "));
            if indent <= 8 && is_fn {
                // A member `fn`: a tree when a header came first, else in no tree. A body
                // on its own line (`fn init(&self) {}`) ends there.
                let id = pending.take();
                if trimmed.ends_with('{') {
                    tree = id;
                    close = format!("{}}}", &line[..indent]);
                } else {
                    trees.push(id);
                    continue;
                }
            } else if indent <= 4
                && !trimmed.is_empty()
                && !trimmed.starts_with("//")
                && !(trimmed.starts_with("#[") && trimmed.ends_with(']'))
            {
                // Any other object member (a state, a constant, the `}` ending a member). A
                // comment or an attribute between a header and its `fn` keeps the header's.
                pending = None;
            }
            trees.push(tree);
        }
        let unread = (0..lines.len())
            .filter(|&i| {
                let (Some(local), Some(tree)) = (pinned_local(lines[i]), trees[i]) else {
                    return false;
                };
                !(0..lines.len())
                    .any(|j| j != i && trees[j] == Some(tree) && names(lines[j], local))
            })
            .collect();
        Self {
            lines,
            trees,
            unread,
        }
    }

    /// The trees with something to leave out (a header field the compiler may infer, or a
    /// pinned local).
    fn candidates(&self) -> BTreeSet<u16> {
        self.lines
            .iter()
            .zip(&self.trees)
            .filter_map(|(line, tree)| {
                let trimmed = line.trim_start();
                let has = (trimmed.starts_with("#[bhav(")
                    && (trimmed.contains(", args = ") || trimmed.contains(", locals = ")))
                    || unpinned(line, "let ").is_some();
                has.then_some(*tree).flatten()
            })
            .collect()
    }

    /// The text with every `format = 0x8002` and `revision = 0` left out, each tree's fields and local pins left
    /// out as `drops` says (a tree not named keeps them; the lines `pinned` names keep their
    /// pins), and the line of this text each of its lines comes from.
    fn render(
        &self,
        drops: &BTreeMap<u16, Drops>,
        pinned: &BTreeSet<usize>,
    ) -> (String, Vec<usize>) {
        let mut out: Vec<String> = Vec::with_capacity(self.lines.len());
        let mut from = Vec::with_capacity(self.lines.len());
        for (i, (line, tree)) in self.lines.iter().zip(&self.trees).enumerate() {
            let slots = slots_of(tree, drops) && !pinned.contains(&i);
            let (args, locals) = tree
                .and_then(|t| drops.get(&t))
                .map_or((false, false), |d| (d.args, d.locals));
            let trimmed = line.trim_start();
            let before = out.len();
            if trimmed.starts_with("#[bhav(") {
                let (head, fields) = split_label(line);
                let mut fields = without_zero_revision(&fields.replace(", format = 0x8002", ""));
                if args {
                    fields = drop_field(&fields, "args");
                }
                if locals {
                    fields = drop_field(&fields, "locals");
                }
                out.push(format!("{head}{fields}"));
            } else if slots && self.unread.contains(&i) {
                // An unread local declared alone goes; one with a value keeps its pin.
                if !(trimmed.ends_with(';') && !trimmed.contains(" = ")) {
                    out.push((*line).to_owned());
                }
            } else if let Some(plain) = slots.then(|| unpinned(line, "let ")).flatten() {
                out.push(plain);
            } else {
                out.push((*line).to_owned());
            }
            from.extend(std::iter::repeat_n(i, out.len() - before));
        }
        (out.join("\n"), from)
    }
}

/// Whether `tree`'s local pins go, by `drops`.
fn slots_of(tree: &Option<u16>, drops: &BTreeMap<u16, Drops>) -> bool {
    tree.and_then(|t| drops.get(&t)).is_some_and(|d| d.slots)
}

/// Whether two builds of a tree are the same, header words included.
fn same_tree(a: Option<&BhavChunk>, b: Option<&BhavChunk>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => {
            same_tree_bytes(a, b) && a.revision == b.revision && a.trailing == b.trailing
        }
        (None, None) => true,
        _ => false,
    }
}

/// `fields` without a `, revision = 0` (the revision a header leaves out builds as 0).
fn without_zero_revision(fields: &str) -> String {
    let key = ", revision = 0";
    match fields.find(key) {
        Some(at) if fields[at + key.len()..].starts_with([',', ')']) => {
            format!("{}{}", &fields[..at], &fields[at + key.len()..])
        }
        _ => fields.to_owned(),
    }
}

impl Model {
    /// In behavioral mode, the final `text` with what the compiler gives anyway left out,
    /// kept only where the object still builds `recompiled`'s bytes:
    /// - `format = 0x8002` (the default format) on every header;
    /// - `args = N` where the parameters give `N`, `locals = N` where the body's locals and
    ///   pins give `N`, and the `#[slot(N)]` pins on `let`s where the compiler gives each
    ///   local that word anyway. These are tried for every tree at once; where a rebuilt
    ///   tree differs, the tree keeps what decides the word that differs (`args` for its
    ///   argument count, `locals` for its local count, its pins for its code), round by
    ///   round;
    ///
    /// A `state`'s `#[slot(N)]` pin stays: an unpinned state is zeroed when the object is
    /// made, a pinned one is not.
    ///
    /// Strict mode keeps every field: it is the faithful spelling.
    pub(super) fn plain_headers(&self, text: String, recompiled: &RecompiledFile) -> String {
        if !self.behavioral {
            return text;
        }
        // Built as the user's file is (`finish_finalize_lift`'s last build): an argument
        // word named outside the tree's argument count fails, rather than widening it.
        let _strict_params = sims_antics::v2::AmbientParamsGuard::set(false);
        let _lint_memo = lint_memo::LintMemoPause::open();
        let lines = HeaderLines::new(&text);
        // A build, or the tree a failed one names (`None` when it names none) and whether the
        // error is a local read before it is set, which a dropped pin causes.
        // `from` maps the built text's lines to `lines` (a rendered text may leave lines out).
        let build = |t: &str, from: &[usize]| {
            if !sims_antics::v2::take_trial_build() {
                return Err((None, false));
            }
            self.compile_full_unchecked(t).map_err(|e| match e {
                Failure::V2 { line, message } => (
                    line.and_then(|l| {
                        let i = *from.get(l.checked_sub(1)?)?;
                        lines.trees.get(i).copied().flatten()
                    }),
                    message.contains("may be read before it is initialized"),
                ),
                Failure::Air { tree, .. } => (tree, false),
                Failure::Budget => (None, false),
            })
        };
        // A tree naming a `param` word reads its frame's arguments: it keeps its count.
        let reads_params: BTreeSet<u16> = lines
            .lines
            .iter()
            .zip(&lines.trees)
            .filter(|(l, _)| l.contains("param"))
            .filter_map(|(_, t)| *t)
            .collect();
        let mut drops: BTreeMap<u16, Drops> = lines
            .candidates()
            .into_iter()
            .map(|t| {
                let args = !reads_params.contains(&t);
                (t, Drops { args, ..ALL })
            })
            .collect();
        let mut kept = None;
        for _ in 0..HEADER_ROUNDS {
            let (candidate, from) = lines.render(&drops, &BTreeSet::new());
            let built = build(&candidate, &from);
            if let Ok(b) = &built
                && b.iff_bytes == recompiled.iff_bytes
            {
                kept = Some(candidate);
                break;
            }
            let mut moved = false;
            let mut keep = |d: &mut bool| {
                moved |= std::mem::replace(d, false);
            };
            match &built {
                Ok(b) => {
                    for (id, d) in &mut drops {
                        let (Some(new), Some(old)) = (b.trees.get(id), recompiled.trees.get(id))
                        else {
                            continue;
                        };
                        if same_tree(Some(new), Some(old)) {
                            continue;
                        }
                        // Each word is decided by what the tree leaves out for it; anything
                        // else that differs keeps everything.
                        let mut decided = false;
                        if new.args != old.args {
                            keep(&mut d.args);
                            decided = true;
                        }
                        if new.locals != old.locals {
                            keep(&mut d.locals);
                            decided = true;
                        }
                        let code = |x: &BhavChunk| {
                            x.instructions
                                .iter()
                                .map(|i| (i.opcode, i.on_true, i.on_false, i.operands))
                                .collect::<Vec<_>>()
                        };
                        // The code differs: the pins decide it first; a tree whose pins
                        // are kept and whose code still differs (a local count the body's
                        // allocation reads) keeps its counts too.
                        if code(new) != code(old) {
                            if d.slots {
                                keep(&mut d.slots);
                            } else {
                                keep(&mut d.locals);
                                keep(&mut d.args);
                            }
                            decided = true;
                        }
                        if !decided {
                            keep(&mut d.args);
                            keep(&mut d.locals);
                            keep(&mut d.slots);
                        }
                    }
                }
                // The file does not build: the tree the error names keeps its argument count,
                // then its local count, then its pins; a local read before it is set keeps
                // its pins first.
                Err((Some(id), unset)) => {
                    if let Some(d) = drops.get_mut(id) {
                        if *unset && d.slots {
                            keep(&mut d.slots);
                        } else if d.args {
                            keep(&mut d.args);
                        } else if d.locals {
                            keep(&mut d.locals);
                        } else {
                            keep(&mut d.slots);
                        }
                    }
                }
                Err((None, _)) => {}
            }
            if !moved {
                // What differs is not a tree's own header or pins.
                break;
            }
        }
        let kept = kept.and_then(|candidate| {
            // A local only its pin used (one the tree writes and never reads) keeps the pin:
            // `unused_decl` reports it unpinned. A tree whose bytes that changes keeps all.
            // One report can hide the next (a frame read names the first unpinned slot), so
            // pins are added until the lint reports no more.
            let mut pinned: BTreeSet<usize> = BTreeSet::new();
            let mut text = candidate.clone();
            for _ in 0..HEADER_ROUNDS {
                let (_, from) = lines.render(&drops, &pinned);
                let more: Vec<usize> =
                    sims_antics_lint::lint_v2_no_byte_trials(&text, "decompiled.antics")
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|d| d.rule == sims_antics_lint::UNUSED_DECL)
                        .filter_map(|d| from.get(d.line.checked_sub(1)?).copied())
                        .filter(|&i| pinned_local(lines.lines[i]).is_some() && !pinned.contains(&i))
                        .collect();
                if more.is_empty() {
                    break;
                }
                pinned.extend(more);
                text = lines.render(&drops, &pinned).0;
            }
            if pinned.is_empty() {
                return Some(candidate);
            }
            let (repinned, from) = lines.render(&drops, &pinned);
            if build(&repinned, &from).is_ok_and(|b| b.iff_bytes == recompiled.iff_bytes) {
                return Some(repinned);
            }
            let mut drops = drops.clone();
            for &i in &pinned {
                if let Some(d) = lines.trees[i].and_then(|t| drops.get_mut(&t)) {
                    d.slots = false;
                }
            }
            let (fewer, from) = lines.render(&drops, &BTreeSet::new());
            build(&fewer, &from)
                .is_ok_and(|b| b.iff_bytes == recompiled.iff_bytes)
                .then_some(fewer)
        });
        kept.or_else(|| {
            // Only the format fields: the same bytes, but a build tells.
            let (candidate, from) = lines.render(&BTreeMap::new(), &BTreeSet::new());
            build(&candidate, &from)
                .is_ok_and(|b| b.iff_bytes == recompiled.iff_bytes)
                .then_some(candidate)
        })
        .unwrap_or(text)
    }
}
