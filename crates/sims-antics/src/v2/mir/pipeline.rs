//! The per-tree backend pipeline: from the body lowering wrote (already carrying the lowering's
//! own bookkeeping, such as the `__saved_stack_obj` save and the resolved pin slot) to the final
//! `.air` body: the entry-save drop or the optimizer, the pinned slot, the raw blocks'
//! constants, and `#[slot(N)]` frame placement.

use super::*;

/// What the backend needs to know about a lowered tree besides its body text.
#[derive(Clone)]
pub(crate) struct FrameFacts<'a> {
    /// The tree keeps main's rules: some tree of its object may read global 34
    /// (`ObjectEnv::reads_global_34`), or it pins a `push_interaction` slot, which must pin
    /// exactly where main's body lets it. Its text reads are then `Unknown` when it formats text.
    pub(crate) main_rules: bool,
    /// The tree's header sets its frame size (`#[frame(locals = K)]`), which main's coalescing
    /// fits: out-operand locals share words as on main.
    pub(crate) fixed_frame: bool,
    /// The frame words the tree's text may read: what the object's strings read
    /// ([`text_reads`](mod@super::text_reads)) when the tree formats text (a raw block's, or a
    /// dialog or action string in the body), and none when it does not.
    pub(crate) text_reads: TableLocals,
    /// [`FrameFacts::text_reads`] apart from what a `$Me` name may name
    /// ([`strings_read_besides_me`]); `Unknown` too when the layout itself is observable (a
    /// bottom frame, or main's rules).
    pub(crate) text_reads_besides_me: TableLocals,
    /// The source assigns `stack_obj` itself, so the stack object at exit is the source's: the
    /// frame's header keeps it in the frame storage after the return, and the store is an
    /// Expression (scratch pointer). No `stack_obj` store is then dropped for being dead at the
    /// exit; one overwritten first, or already holding its value, still goes.
    pub(crate) keeps_exit_stack_obj: bool,
    /// Keep the body's node layout: a raw block, `local[N]` read, or `#[slot]` in the tree may
    /// depend on it, so only the unread entry save may go.
    pub(crate) keep_layout: bool,
    /// The tree starts with the Sim-tree entry save `let __self_obj = stack_obj;`.
    pub(crate) has_self_obj_local: bool,
    /// The tree has a pinned `push_interaction` object slot (local 0).
    pub(crate) pinned: bool,
    /// The raw blocks' constants (`name -> value`).
    pub(crate) raw_consts: &'a BTreeMap<String, String>,
    /// Names the raw blocks declare themselves.
    pub(crate) raw_declared: &'a BTreeSet<String>,
    /// The tree has `#[slot(N)] let` locals, placed by `assign_frame_slots`.
    pub(crate) has_slots: bool,
    /// The tree is `packed`: `assign_frame_slots` places only the `#[slot(N)]` locals.
    pub(crate) packed: bool,
    /// The `#[slot(N)]` locals.
    pub(crate) pinned_locals: &'a BTreeMap<String, usize>,
    /// Each inlined helper local's declaration (`TreeLowerer::local_origins`).
    pub(crate) local_origins: &'a BTreeMap<String, String>,
    /// The `min_locals` floor the tree's header will carry (0 for none).
    pub(crate) min_locals: usize,
    /// The locals that copy an option call's result out of its temp (`if let Some(v) = f()`,
    /// `let Some(v) = f() else { .. };`), which may read the temp in place
    /// ([`alias_option_temps_nodes`]).
    pub(crate) option_aliases: &'a BTreeSet<String>,
    /// Set when [`alias_option_temps_nodes`] read some binding in place (dropped its copy), which
    /// moves nodes and frame words as a staging in place does.
    pub(crate) aliased: &'a std::cell::Cell<bool>,
}

/// Everything [`finish_body`] reads: the body and every fact but the [`FrameFacts::aliased`]
/// report.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct FinishKey {
    out: String,
    flags: [bool; 8],
    text_reads: Option<BTreeSet<i16>>,
    text_reads_besides_me: Option<BTreeSet<i16>>,
    raw_consts: BTreeMap<String, String>,
    raw_declared: BTreeSet<String>,
    pinned_locals: BTreeMap<String, usize>,
    local_origins: BTreeMap<String, String>,
    min_locals: usize,
    option_aliases: BTreeSet<String>,
}

impl FinishKey {
    fn of(out: &str, facts: &FrameFacts<'_>) -> Self {
        let known = |t: &TableLocals| match t {
            TableLocals::Known(words) => Some(words.clone()),
            TableLocals::Unknown => None,
        };
        Self {
            out: out.to_owned(),
            flags: [
                facts.main_rules,
                facts.fixed_frame,
                facts.keeps_exit_stack_obj,
                facts.keep_layout,
                facts.has_self_obj_local,
                facts.pinned,
                facts.has_slots,
                facts.packed,
            ],
            text_reads: known(&facts.text_reads),
            text_reads_besides_me: known(&facts.text_reads_besides_me),
            raw_consts: facts.raw_consts.clone(),
            raw_declared: facts.raw_declared.clone(),
            pinned_locals: facts.pinned_locals.clone(),
            local_origins: facts.local_origins.clone(),
            min_locals: facts.min_locals,
            option_aliases: facts.option_aliases.clone(),
        }
    }

    /// The bytes the entry holds, roughly, for the memo's bound.
    fn weight(&self, body_len: usize) -> usize {
        let map = |m: &BTreeMap<String, String>| -> usize {
            m.iter().map(|(k, v)| k.len() + v.len()).sum()
        };
        self.out.len() + body_len + map(&self.raw_consts) + map(&self.local_origins) + 256
    }
}

/// The finished bodies of the trees built so far, process-wide (a build lowers on a thread of
/// its own, `deep_stack`): a lift builds its object hundreds of times, and most trees come out
/// of the lowering the same each time. [`finish_body`] reads only its arguments, so an entry is
/// its result for good; the memo is emptied when it outgrows [`FINISH_MEMO_BYTES`].
type FinishMemo = (BTreeMap<FinishKey, (Finished, bool)>, usize);

static FINISH_MEMO: std::sync::Mutex<FinishMemo> = std::sync::Mutex::new((BTreeMap::new(), 0));

/// The bound of [`FINISH_MEMO`]: what it may hold before it starts over.
const FINISH_MEMO_BYTES: usize = 128 << 20;

/// Runs the backend passes over one lowered tree body ([`finish_body_uncached`]), or gives
/// back what they gave for the same body and facts before.
pub(crate) fn finish_body(out: String, facts: &FrameFacts<'_>) -> Finished {
    let key = FinishKey::of(&out, facts);
    let lock = || {
        FINISH_MEMO
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if let Some((body, aliased)) = lock().0.get(&key) {
        if *aliased {
            facts.aliased.set(true);
        }
        return body.clone();
    }
    let was = facts.aliased.replace(false);
    let body = finish_body_uncached(out, facts);
    let aliased = facts.aliased.get();
    facts.aliased.set(was || aliased);
    let weight = key.weight(body.text_len());
    let mut memo = lock();
    if memo.1 + weight > FINISH_MEMO_BYTES {
        memo.0.clear();
        memo.1 = 0;
    }
    memo.1 += weight;
    memo.0.insert(key, (body.clone(), aliased));
    body
}

/// Runs the backend passes over one lowered tree body: on its MIR nodes, and on its text where
/// it is outside the MIR subset or a pass keeps its own layout (see [`Finished`]).
fn finish_body_uncached(out: String, facts: &FrameFacts<'_>) -> Finished {
    let body = finish_frame(Finished::from_text(out), facts);
    // The raw blocks' constants, which no pass before this one reads.
    let mut consts = String::new();
    for (name, value) in facts.raw_consts {
        if !facts.raw_declared.contains(name) {
            consts.push_str(&format!("    const {name} = {value};\n"));
        }
    }
    let body = if consts.is_empty() {
        body
    } else {
        Finished::from_text(consts + &body.text())
    };
    if !facts.has_slots {
        return body;
    }
    match &body {
        Finished::Mir(nodes) => {
            match assign_frame_slots_nodes(
                nodes,
                facts.pinned_locals,
                facts.raw_declared,
                facts.packed,
            ) {
                Some(nodes) => Finished::from_nodes(nodes),
                None => body,
            }
        }
        // Placement edits the text in place, keeping its layout.
        Finished::Laid { text, .. } | Finished::Text(text) => {
            let placed =
                assign_frame_slots(text, facts.pinned_locals, facts.raw_declared, facts.packed);
            if placed == *text {
                body
            } else {
                Finished::from_text(placed)
            }
        }
    }
}

/// The entry-save drop or the optimizer, and the pinned slot.
fn finish_frame(out: Finished, facts: &FrameFacts<'_>) -> Finished {
    let text_reads = &facts.text_reads;
    let reads_text = reads_a_word(text_reads);
    let unmoved = |before: Body<'_>, after: Body<'_>| text_words_unmoved(before, after, facts);
    // A tree that may read global 34 keeps main's rules: the entry save and the pin's copies are
    // Expressions, whose scratch-pointer writes that read depends on, so the tree neither
    // keeps nor drops one where main would not. So does every tree of its object, since a call
    // carries the scratch pointer between trees, and a tree that pins (`FrameFacts::main_rules`).
    let main_rules = facts.main_rules || may_read_global_34(out.body(), facts.raw_consts);
    let ranges = DrawRanges::for_tree(main_rules);
    if facts.keep_layout {
        if facts.has_self_obj_local
            && let Some(trimmed) = drop_entry_save(&out, &unmoved, ranges)
        {
            trimmed
        } else {
            out
        }
    } else {
        // An option binding reads its temp in place while nothing can write it. The copy it
        // drops is an Expression (a scratch-pointer write, which main's rules keep), and the
        // frame words it frees move the others (which text that names frame words may see).
        let out = if !main_rules && !reads_text {
            match out.map_nodes(|n| alias_option_temps_nodes(n, facts.option_aliases)) {
                Some(aliased) => {
                    facts.aliased.set(true);
                    aliased
                }
                None => out,
            }
        } else {
            out
        };
        let optimize = |decl_groups| {
            out.map_nodes(|n| {
                crate::v2::opt::optimize_nodes(
                    n,
                    reads_text,
                    facts.local_origins,
                    decl_groups,
                    main_rules,
                    facts.keeps_exit_stack_obj,
                )
            })
            .unwrap_or_else(|| out.clone())
        };
        // Declaration groups keep some words main's coalescing shares, so a tree they leave
        // within a word of the largest frame (`MAX_FRAME_LOCALS`; the `idle` scratch word may
        // take one more) coalesces as main does.
        let grouped = optimize(!facts.fixed_frame);
        let out =
            if !facts.fixed_frame && count_frame_locals(grouped.body()) + 1 >= MAX_FRAME_LOCALS {
                optimize(false)
            } else {
                grouped
            };
        // Pinning moves every named local down a word and fills word 0 from the start, which a
        // primitive may read implicitly (`relationship` without `local:` reads the word-0 pair).
        // The tree pins exactly where main's literal-range analysis pins, on the body main's
        // rules give (`FrameFacts::main_rules`), never on this branch's wider range rule.
        let out = if facts.pinned {
            out.map_nodes(|n| pin_in_place_nodes(n, DrawRanges::Literal))
                .unwrap_or(out)
        } else {
            out
        };
        // The optimizer keeps the entry save of a tree whose text may read a frame word. The
        // frame's locals are final here, so the save still goes when no word the text reads
        // changes hands.
        if facts.has_self_obj_local
            && reads_text
            && let Some(trimmed) = drop_entry_save(&out, &unmoved, ranges)
        {
            trimmed
        } else {
            out
        }
    }
}

/// [`drop_unread_entry_save`] on a finished body: on its nodes when they are its printed form,
/// and on its own text (whose layout the drop keeps) otherwise.
fn drop_entry_save(
    body: &Finished,
    unmoved: &dyn Fn(Body<'_>, Body<'_>) -> bool,
    ranges: DrawRanges,
) -> Option<Finished> {
    match body {
        Finished::Mir(nodes) => {
            drop_unread_entry_save_nodes(nodes, unmoved, ranges).map(Finished::from_nodes)
        }
        Finished::Laid { text, .. } | Finished::Text(text) => {
            drop_unread_entry_save(text, unmoved, ranges).map(Finished::from_text)
        }
    }
}

/// Whether dropping the entry save from `before` (giving `after`) leaves every frame word the
/// tree's text may read ([`FrameFacts::text_reads`]) holding the same local
/// ([`frame_occupancy`]). The save's own word changes hands, so text that may read it keeps
/// the save.
///
/// Text whose reads are unbounded only through `$Me` ([`FrameFacts::text_reads_besides_me`]
/// known) may read any word through a name holding a token, so every word must keep its local
/// then too, except the save's own: the save goes when no other occupant moves. (A name naming
/// that word would show the entry object's number with the save and the token itself or an
/// earlier frame's leftovers without it: an accepted gap, as no source local lives there.)
fn text_words_unmoved(before: Body<'_>, after: Body<'_>, facts: &FrameFacts<'_>) -> bool {
    let (words, names_any_word) = match (&facts.text_reads, &facts.text_reads_besides_me) {
        (TableLocals::Known(words), _) if words.is_empty() => return true,
        (TableLocals::Known(words), _) => (words, false),
        (TableLocals::Unknown, TableLocals::Known(words)) => (words, true),
        (TableLocals::Unknown, TableLocals::Unknown) => return false,
    };
    let occupancy = |body: Body<'_>| {
        frame_occupancy(
            body,
            facts.pinned_locals,
            facts.raw_declared,
            facts.has_slots,
            facts.packed,
            facts.min_locals,
        )
    };
    let (Some(was), Some(now)) = (occupancy(before), occupancy(after)) else {
        return false;
    };
    let explicit_unmoved = words
        .iter()
        .all(|&w| usize::try_from(w).is_ok_and(|w| was.get(&w) == now.get(&w)));
    let besides_save = |frame: &BTreeMap<usize, String>, w: usize| {
        frame.get(&w).filter(|n| n.as_str() != SELF_OBJ).cloned()
    };
    explicit_unmoved
        && (!names_any_word
            || was
                .keys()
                .chain(now.keys())
                .all(|&w| besides_save(&was, w) == besides_save(&now, w)))
}
