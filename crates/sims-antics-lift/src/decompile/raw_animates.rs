//! Which trees write the Animates the decoder leaves raw (flag `0x20`, events past the frame)
//! as `.event_local(N)` ([`Translator::raw_animate`], v3.3 Wave 8C-2), and the idiom floors
//! that decide it.
//!
//! Reading such an Animate as typed can take a whole raw region apart: the code around it is
//! then written typed too, and may spell the `unsafe`, `loop` and temp forms the raw block
//! held. The lift keeps a tree's typed reading only where it costs none of the tree's idiom
//! floors ([`Floors::worse_than`]), against the lift that leaves every such Animate raw.

use super::*;

/// The trees whose raw-op Animates [`Translator::raw_animate`] reads as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum RawAnimates {
    /// Every tree's.
    #[default]
    All,
    /// Every tree's but these.
    Except(BTreeSet<u16>),
    /// No tree's: each stays a raw op.
    None,
}

impl RawAnimates {
    /// Whether tree `id` reads its raw-op Animates as typed.
    pub(super) fn allows(&self, id: u16) -> bool {
        match self {
            Self::All => true,
            Self::Except(off) => !off.contains(&id),
            Self::None => false,
        }
    }
}

/// The idiom counts of a piece of lifted source: the forms that make it less Rust-like
/// (`raw { }` and `unsafe { }` blocks, `#[slot(N)]` pins, `call_with_temps!`, `temp[N] =`
/// stores, `loop { }`, labelled blocks, `!(..)` negations), and the forms that make it more
/// (`.on(o)`, `for .. in SetToNext`, `= if` / `= match` values, `&&`/`||` tests and the
/// or-patterns that replace them, `&self`,
/// `#[ret(temp = N)]` Option trees, `let Some(..)` chains, shared context references).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Floors {
    up: [usize; 8],
    keep: [usize; 9],
}

impl Floors {
    /// Whether `self` has more of any form that makes source less Rust-like than `base`, or
    /// fewer of any that makes it more.
    pub(super) fn worse_than(&self, base: &Self) -> bool {
        self.up.iter().zip(&base.up).any(|(a, b)| a > b)
            || self.keep.iter().zip(&base.keep).any(|(a, b)| a < b)
    }
}

/// The [`Floors`] of `source`, per `fn` item: an item runs from its attributes (`#[..]`,
/// `pub`) to its body's `}` (or its `;`), keyed by its name with the tree ID its `#[bhav(id =
/// N` or `#[id(N)]` gives. The text outside every item is the key `""`'s. `None` when `source`
/// does not lex.
pub(super) fn floors_by_item(source: &str) -> Option<BTreeMap<String, (Option<u16>, Floors)>> {
    use sims_antics::v2::lexer::TokenKind as K;
    let tokens = sims_antics::v2::lexer::tokenize(source).ok()?;
    let ident =
        |i: usize, s: &str| matches!(tokens.get(i).map(|t| &t.kind), Some(K::Ident(x)) if x == s);
    let kind = |i: usize| tokens.get(i).map(|t| &t.kind);
    // Each `{` / `[` / `#[` with its closer.
    let mut close_of = BTreeMap::new();
    let mut open_of = BTreeMap::new();
    let mut stack = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            K::LBrace | K::LBracket | K::HashBracket => stack.push(i),
            K::RBrace | K::RBracket => {
                if let Some(o) = stack.pop() {
                    close_of.insert(o, i);
                    open_of.insert(i, o);
                }
            }
            _ => {}
        }
    }
    // The items: `(first token, last token, name, tree ID)`.
    let mut items = Vec::new();
    for f in 0..tokens.len() {
        let Some(K::Ident(name)) = kind(f + 1) else {
            continue;
        };
        if !ident(f, "fn") {
            continue;
        }
        let mut first = f;
        loop {
            if first > 0 && ident(first - 1, "pub") {
                first -= 1;
            } else if first > 0
                && matches!(kind(first - 1), Some(K::RBracket))
                && let Some(&o) = open_of.get(&(first - 1))
                && matches!(kind(o), Some(K::HashBracket))
            {
                first = o;
            } else {
                break;
            }
        }
        let id = (first..f).find_map(|i| {
            let n = if matches!(kind(i), Some(K::HashBracket))
                && ident(i + 1, "bhav")
                && ident(i + 3, "id")
                && matches!(kind(i + 4), Some(K::Assign))
            {
                kind(i + 5)
            } else if matches!(kind(i), Some(K::HashBracket))
                && ident(i + 1, "id")
                && matches!(kind(i + 2), Some(K::LParen))
            {
                kind(i + 3)
            } else {
                None
            };
            match n {
                Some(K::Int(n)) => u16::try_from(*n).ok(),
                _ => None,
            }
        });
        // The body's `{` (the first at bracket depth 0 after the name) or the `;`.
        let mut depth = 0i32;
        let mut last = None;
        for q in f + 2..tokens.len() {
            match kind(q) {
                Some(K::LParen | K::LBracket | K::HashBracket) => depth += 1,
                Some(K::RParen | K::RBracket) => depth -= 1,
                Some(K::LBrace) if depth == 0 => {
                    last = close_of.get(&q).copied();
                    break;
                }
                Some(K::Semicolon) if depth == 0 => {
                    last = Some(q);
                    break;
                }
                _ => {}
            }
        }
        if let Some(last) = last {
            items.push((first, last, name.clone(), id));
        }
    }
    let mut out: BTreeMap<String, (Option<u16>, Floors)> = BTreeMap::new();
    let mut item = 0;
    for (i, t) in tokens.iter().enumerate() {
        while items.get(item).is_some_and(|it| it.1 < i) {
            item += 1;
        }
        let (key, id) = match items.get(item) {
            Some((first, _, name, id)) if *first <= i => (name.as_str(), *id),
            _ => ("", None),
        };
        let (_, f) = out.entry(key.to_owned()).or_insert((id, Floors::default()));
        let up = [
            matches!(t.kind, K::RawBlock(_)),
            ident(i, "unsafe") && matches!(kind(i + 1), Some(K::LBrace)),
            matches!(t.kind, K::HashBracket) && ident(i + 1, "slot"),
            ident(i, "call_with_temps") && matches!(kind(i + 1), Some(K::Bang)),
            ident(i, "temp")
                && matches!(kind(i + 1), Some(K::LBracket))
                && matches!(kind(i + 2), Some(K::Int(_)))
                && matches!(kind(i + 3), Some(K::RBracket))
                && matches!(kind(i + 4), Some(K::Assign)),
            ident(i, "loop") && matches!(kind(i + 1), Some(K::LBrace)),
            matches!(t.kind, K::Label(_))
                && matches!(kind(i + 1), Some(K::Colon))
                && matches!(kind(i + 2), Some(K::LBrace)),
            matches!(t.kind, K::Bang) && matches!(kind(i + 1), Some(K::LParen)),
        ];
        let keep = [
            matches!(t.kind, K::Dot)
                && ident(i + 1, "on")
                && matches!(kind(i + 2), Some(K::LParen)),
            ident(i, "in") && ident(i + 1, "SetToNext"),
            matches!(t.kind, K::Assign) && ident(i + 1, "if"),
            matches!(t.kind, K::Assign) && ident(i + 1, "match"),
            matches!(t.kind, K::AndAnd | K::OrOr) || or_pattern(&tokens, i),
            matches!(t.kind, K::Amp) && ident(i + 1, "self"),
            matches!(t.kind, K::HashBracket) && ident(i + 1, "ret"),
            ident(i, "let")
                && ident(i + 1, "Some")
                && i > 0
                && (matches!(kind(i - 1), Some(K::AndAnd)) || ident(i - 1, "if")),
            matches!(t.kind, K::Colon)
                && matches!(kind(i + 1), Some(K::Amp))
                && ["Actor", "Sim", "Lot", "World"]
                    .iter()
                    .any(|c| ident(i + 2, c)),
        ];
        for (n, hit) in f.up.iter_mut().zip(up) {
            *n += usize::from(hit);
        }
        for (n, hit) in f.keep.iter_mut().zip(keep) {
            *n += usize::from(hit);
        }
    }
    Some(out)
}

/// Whether token `i` of `tokens` is the `|` of a `match` arm's or-pattern (`a | b =>`): the
/// logic test a chain arm `x == a || x == b` is written as (v3.3 Wave 9B-2: it counts as the
/// `||` it replaces).
fn or_pattern(tokens: &[sims_antics::v2::lexer::Token], i: usize) -> bool {
    use sims_antics::v2::lexer::TokenKind as K;
    if !matches!(tokens[i].kind, K::Pipe) {
        return false;
    }
    tokens[i + 1..]
        .iter()
        .find(|t| {
            !matches!(
                t.kind,
                K::Ident(_)
                    | K::Int(_)
                    | K::ColonColon
                    | K::Minus
                    | K::Plus
                    | K::Pipe
                    | K::DotDot
                    | K::DotDotEq
            )
        })
        .is_some_and(|t| matches!(t.kind, K::FatArrow))
}

/// [`worse_trees`] with the `!(..)` negation floor left out: a loop that never goes round,
/// written as its `if`, takes its head's test into the `if`'s and negates the `break` test it
/// held (`while !(a) { if b { break; } .. }` is `if !(a) && !(b) { .. }`).
pub(super) fn worse_trees_past_negations(cand: &str, base: &str) -> Option<BTreeSet<Option<u16>>> {
    let (cand, base) = (floors_by_item(cand)?, floors_by_item(base)?);
    let past = |mut f: Floors| {
        f.up[NEGATIONS] = 0;
        f
    };
    Some(
        cand.iter()
            .filter(|(name, (_, f))| {
                past(*f).worse_than(&past(base.get(*name).map(|b| b.1).unwrap_or_default()))
            })
            .map(|(name, (id, _))| id.or_else(|| base.get(name).and_then(|b| b.0)))
            .collect(),
    )
}

/// The index of the `!(..)` negations in [`Floors`]' `up` counts.
const NEGATIONS: usize = 7;

/// The trees of the items of `cand` whose [`Floors`] are worse than the same item's in
/// `base` ([`floors_by_item`]), or `None` when either does not lex. An item `base` lacks
/// counts against empty floors. A worse item with no tree ID (the text outside every item,
/// a hook written without one) is `None` in the set: no tree can be left raw for it.
pub(super) fn worse_trees(cand: &str, base: &str) -> Option<BTreeSet<Option<u16>>> {
    let (cand, base) = (floors_by_item(cand)?, floors_by_item(base)?);
    Some(
        cand.iter()
            .filter(|(name, (_, f))| {
                f.worse_than(&base.get(*name).map(|b| b.1).unwrap_or_default())
            })
            .map(|(name, (id, _))| id.or_else(|| base.get(name).and_then(|b| b.0)))
            .collect(),
    )
}

/// The [`Floors`] of all of `source`, or `None` when it does not lex.
pub(super) fn file_floors(source: &str) -> Option<Floors> {
    Some(
        floors_by_item(source)?
            .into_values()
            .fold(Floors::default(), |mut a, (_, f)| {
                for (x, y) in a.up.iter_mut().zip(f.up) {
                    *x += y;
                }
                for (x, y) in a.keep.iter_mut().zip(f.keep) {
                    *x += y;
                }
                a
            }),
    )
}
