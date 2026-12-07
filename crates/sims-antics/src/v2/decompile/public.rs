//! `pub fn`: the private trees other files run.
//!
//! A tree of an inherent `impl Name` block is `pub` when code outside the object runs it:
//! another object's `Run Tree By Name`, or a global or semi-global tree calling its ID. With
//! an install's reachability index ([`DecompileV2Options::external_trees`]) those are the
//! trees it finds. Without one the lift cannot see other files, so each private tree nothing
//! in the object runs (no call, table, slot or name) is `pub`: it is dead code unless
//! something else runs it. `pub` changes no byte, and the pass keeps its text only when it
//! builds the same bytes.

use super::model::entry_tree_refs;
use super::*;

/// The private trees [`Model::mark_public`] writes `pub fn`.
pub(super) fn public_trees(
    iff: &Iff,
    trees: &[TreeModel],
    entries: (u16, u16),
    variants: &[VariantModel],
    options: &DecompileV2Options,
) -> BTreeSet<u16> {
    let ids: BTreeSet<u16> = trees
        .iter()
        .map(|t| t.id)
        .filter(|id| PRIVATE_TREES.contains(id))
        .collect();
    if let Some(external) = &options.external_trees {
        return external.intersection(&ids).copied().collect();
    }
    // The object's own references; when a table does not parse, none is `pub`.
    let Some(mut used) = entry_tree_refs(
        iff,
        trees,
        entries,
        variants,
        &options.library_private_callers,
        true,
    ) else {
        return BTreeSet::new();
    };
    for t in trees {
        used.extend(t.original_callees.iter().filter(|&&c| c != t.id));
    }
    ids.difference(&used).copied().collect()
}

/// `text` with `pub` before each inherent-impl `fn` whose `#[bhav(id = N ..)]` is in
/// `public` and that has no interaction, callback or functional attribute (those are run
/// through their tables).
pub(super) fn mark_public(text: &str, public: &BTreeSet<u16>) -> String {
    let mut out = String::with_capacity(text.len() + 4 * public.len());
    let mut inherent = false;
    let mut pending: Option<u16> = None;
    let mut tabled = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if !line.starts_with(char::is_whitespace) {
            // A top-level item: is it an inherent impl block?
            inherent = trimmed.starts_with("impl ") && !trimmed.contains(" for ");
            pending = None;
            tabled = false;
            out.push_str(line);
            continue;
        }
        let indent = &line[..line.len() - trimmed.len()];
        if indent == "    " && trimmed.starts_with("#[") {
            if let Some(rest) = trimmed.strip_prefix("#[bhav(id = ") {
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                pending = digits.parse().ok();
            } else if ["#[interaction", "#[functional", "#[callback"]
                .iter()
                .any(|a| trimmed.starts_with(a))
            {
                tabled = true;
            }
            out.push_str(line);
            continue;
        }
        if indent == "    "
            && trimmed.starts_with("fn ")
            && inherent
            && !tabled
            && pending.is_some_and(|id| public.contains(&id))
        {
            out.push_str(indent);
            out.push_str("pub ");
            out.push_str(trimmed);
        } else {
            out.push_str(line);
        }
        if indent == "    " && !trimmed.starts_with("//") {
            pending = None;
            tabled = false;
        }
    }
    out
}

impl Model {
    /// `text` with its [`Self::public_trees`] written `pub fn`, when that builds
    /// `iff_bytes` (the text's own build); else `text`.
    pub(super) fn mark_public(&self, text: String, iff_bytes: &[u8]) -> String {
        if self.public_trees.is_empty() {
            return text;
        }
        let marked = mark_public(&text, &self.public_trees);
        if marked == text || !self.same_bytes(&marked, iff_bytes) {
            return text;
        }
        marked
    }
}
