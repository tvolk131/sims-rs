//! `prefer_void_fn`: a private `-> bool` tree whose every exit returns `true`, called only as
//! a statement, instead of the void `fn` it is.

use super::*;

impl FileLinter<'_> {
    /// `prefer_void_fn`: a `#[bhav(id = N)]` tree in the private range whose every exit is
    /// `return true;` (or a tail `true`), which the file names only as the callee of a call
    /// statement (`f(..);` or `let _ = f(..);`, each also as `self.f(..)`), written as a void
    /// `fn`: `-> bool` goes, the tail `true` goes, an earlier `return true;` is `return;`,
    /// and each `let _ = f(..);` is `f(..);` ([`void_helper_candidates`]). Reported only where
    /// the rewrite builds the same bytes (the rewrite is the fix): a void tree returns `true`
    /// where its body ends, as the `-> bool` one did, so nothing that runs it (this file's
    /// calls, an interaction, a callback) sees another result.
    ///
    /// A tree the file never calls (an entry point: what runs it reads its result), a tree a
    /// caller runs as `f(..)?;` (dropping the `?` changes the caller's bytes), one a
    /// `raw { }` block names, a semi-global or global tree (another file may call it, and a
    /// `let _ =` there would no longer build) and a file whose object takes a template from
    /// another file (that template's trees may call it) are left alone.
    pub(super) fn prefer_void_fn(&mut self, file: &V2File) {
        if file
            .items
            .iter()
            .any(|i| matches!(i, V2Item::Object(o) if foreign_template(file, o)))
        {
            return;
        }
        for c in body_facts::void_helper_candidates_in(self.source, file, self.tokens) {
            if c.tries != 0
                || c.calls == 0
                || !sims_antics::arity_catalog::PRIVATE_TREES.contains(&c.id)
            {
                continue;
            }
            let saved = (self.stmt, self.stmt_flows, self.secondary);
            (self.stmt, self.stmt_flows, self.secondary) = (Some(c.at), false, false);
            let name = &c.name;
            self.propose(
                PREFER_VOID_FN,
                c.at,
                format!("`{name}` returns `true` on every exit, and its calls drop the result"),
                format!(
                    "make it a void `fn` (no `-> bool`, no tail `true`) and call it `{name}(..);`; it builds the same nodes"
                ),
                format!("fn {name}(..) {{ .. }}"),
                c.edits,
                None,
            );
            (self.stmt, self.stmt_flows, self.secondary) = saved;
        }
    }
}
