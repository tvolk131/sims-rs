//! The interaction-table and callback-table entries hosted by `#[bhav] fn`s and `impl` blocks.

use super::merge::ObjectUnits;
use super::*;
use crate::v2::ast::{CallbackSlotRef, TableAction, TableGuard};

/// The last callback-table entry `#[callback(N)]` names: the game's tables hold 31 entries
/// (0..=30), and the definition fallback the engine reads without one holds 30.
const MAX_CALLBACK_ENTRY: usize = 30;

/// Pushes the interaction-table entries after the interactions'.
pub(super) fn push_table_entries(
    env: &ObjectEnv<'_>,
    obj: &ObjectDecl,
    units: &ObjectUnits,
    interaction_specs: &mut Vec<InteractionSpec>,
) -> Result<()> {
    let ObjectUnits {
        interactions,
        tree_members,
        ..
    } = units;
    // 8i. `#[interaction(..)]` on a `#[bhav] fn`: interaction-table entries whose action is
    // the tree, after the interactions above, in source order or by their `index`.
    // (`index = N`, the attribute's span, the entry)
    // `#[interaction(.., action = ..)]` on an `impl Name` block (v3.1) follow them: entries
    // whose action is a library tree.
    type Entry = (Option<(Span, u16)>, Span, InteractionSpec);
    let mut table: Vec<Entry> = Vec::new();
    let library_entries = obj.table_entries.iter().map(|e| {
        let action = match &e.action {
            Some(TableAction::Id(_, id)) => Ok(*id),
            Some(TableAction::Path(aspan, module, name)) => env
                .lookup_extern_mod(&env.resolved.module_id, module, true)
                .and_then(|(_, _, decl)| {
                    decl.fns
                        .iter()
                        .find(|f| &f.name == name)
                        .map(|f| (decl, f.id))
                })
                .ok_or_else(|| {
                    Error::at(
                        *aspan,
                        format!("'action = {module}::{name}' names no tree of an 'extern mod {module}' block"),
                    )
                })
                // A semi-global tree is the linked library's: `extern "Other" mod` names
                // another library's tree at that ID, as a qualified call would.
                .and_then(|(decl, id)| env.check_extern_library(decl, *aspan).map(|()| id)),
            None => Err(Error::at(e.span, "an entry on an 'impl' block names its action")),
        };
        action.map(|id| (e, TreeRef::Id(id)))
    });
    let hosted = tree_members.iter().flat_map(|t| {
        t.decl
            .interactions
            .iter()
            .map(|e| Ok((e, TreeRef::Id(env.trees[&t.decl.ident].id))))
    });
    for entry in hosted.chain(library_entries) {
        let (e, action) = entry?;
        let test = match &e.guard {
            None => None,
            Some(TableGuard::Id(_, id)) => Some(TreeRef::Id(*id)),
            Some(TableGuard::Tree(gspan, name)) => {
                let Some(g) = env.trees.get(name) else {
                    return Err(Error::at(
                        *gspan,
                        format!("'guard = Self::{name}' names no '#[bhav] fn' of this object"),
                    ));
                };
                Some(TreeRef::Id(g.id))
            }
        };
        table.push((
            e.index,
            e.span,
            InteractionSpec {
                name: e.label.clone(),
                action,
                test,
                flags: e.flags,
                flags2: e.flags2,
                autonomy: e.autonomy,
                attenuation_code: e.attenuation_code,
                attenuation: e.attenuation,
                joining_index: e.joining_index,
                menu_id: e.menu_id.map(|(_, m)| m),
                motives: resolve_advertises(env, &e.advertises)?,
            },
        ));
    }
    if let Some(&(Some(_), _, _)) = table.first() {
        let base = interaction_specs.len();
        let mut seen = vec![false; table.len()];
        for (index, espan, spec) in &table {
            let Some((ispan, i)) = *index else {
                return Err(Error::at(
                    *espan,
                    format!(
                        "interaction-table entry '{}' has no 'index' (an object's entries are all indexed or none is)",
                        spec.name
                    ),
                ));
            };
            let at = usize::from(i)
                .checked_sub(base)
                .filter(|&a| a < table.len());
            match at {
                Some(a) if !seen[a] => seen[a] = true,
                _ => {
                    return Err(Error::at(
                        ispan,
                        format!(
                            "'index = {i}': the entries' indices are {base}..{} in some order, each once",
                            base + table.len()
                        ),
                    ));
                }
            }
        }
        table.sort_by_key(|(index, _, _)| index.map(|(_, i)| i));
    } else if let Some((Some((ispan, _)), _, _)) = table.iter().find(|(i, _, _)| i.is_some()) {
        return Err(Error::at(
            *ispan,
            "an object's interaction-table entries are all indexed or none is",
        ));
    }
    if !interactions.is_empty()
        && let Some((_, espan, _)) = table.first()
    {
        // One table, one form: the entries' order would otherwise depend on the form.
        return Err(Error::at(
            *espan,
            "an object's interaction table is written as interaction methods or as entries on '#[bhav] fn's, not both",
        ));
    }
    // Menu IDs: every entry names one or none does; an ID names one label.
    {
        let named: Vec<MenuIdEntry<'_>> = interactions
            .iter()
            .map(|i| (i.decl.span, i.decl.label.as_str(), i.decl.menu_id))
            .chain(tree_members.iter().flat_map(|t| {
                t.decl
                    .interactions
                    .iter()
                    .map(|e| (e.span, e.label.as_str(), e.menu_id))
            }))
            .chain(
                obj.table_entries
                    .iter()
                    .map(|e| (e.span, e.label.as_str(), e.menu_id)),
            )
            .collect();
        check_menu_ids(&named)?;
    }
    interaction_specs.extend(table.into_iter().map(|(_, _, spec)| spec));
    Ok(())
}

/// Pushes the callback-table entries the `#[bhav] fn`s host.
pub(super) fn push_tree_callbacks(
    env: &ObjectEnv<'_>,
    tree_members: &[OwnedTree],
    callback_specs: &mut Vec<CallbackSpec>,
) -> Result<()> {
    // 8j. `#[functional(kind)]` / `#[callback(N)]` on a `#[bhav] fn`: callback-table (OBJf)
    // entries whose action is the tree. Entries 0 and 1 are the definition's init and main;
    // every entry is filled once (a lifecycle hook or functional method fills its own).
    for t in tree_members {
        for e in &t.decl.callbacks {
            let index = match &e.slot {
                CallbackSlotRef::Kind(kspan, kind) => functional_kind_info(kind, *kspan)?.0,
                CallbackSlotRef::Index(ispan, n) => {
                    let n = usize::from(*n);
                    if !(2..=MAX_CALLBACK_ENTRY).contains(&n) {
                        return Err(Error::at(
                            *ispan,
                            format!(
                                "'#[callback({n})]': entries 0 and 1 are the object's 'init' and 'run'; a callback is entry 2..={MAX_CALLBACK_ENTRY}"
                            ),
                        ));
                    }
                    n
                }
            };
            let condition = match &e.guard {
                None => None,
                Some(TableGuard::Id(_, id)) => Some(TreeRef::Id(*id)),
                Some(TableGuard::Tree(gspan, name)) => {
                    let Some(g) = env.trees.get(name) else {
                        return Err(Error::at(
                            *gspan,
                            format!("'guard = Self::{name}' names no '#[bhav] fn' of this object"),
                        ));
                    };
                    Some(TreeRef::Id(g.id))
                }
            };
            if callback_specs
                .iter()
                .any(|c: &CallbackSpec| c.index == index)
            {
                return Err(Error::at(
                    e.span,
                    format!("callback-table entry {index} is filled twice"),
                ));
            }
            callback_specs.push(CallbackSpec {
                index,
                action: Some(TreeRef::Id(env.trees[&t.decl.ident].id)),
                condition,
            });
        }
    }
    Ok(())
}

/// An interaction-table entry's span, label and `menu_id` key (with its span).
type MenuIdEntry<'a> = (Span, &'a str, Option<(Span, u16)>);

/// The `menu_id` keys of one object's interaction-table entries: each entry names one or none
/// does, and one ID names one label (it indexes the table's strings).
fn check_menu_ids(entries: &[MenuIdEntry<'_>]) -> Result<()> {
    let Some(first) = entries.iter().find(|e| e.2.is_some()) else {
        return Ok(());
    };
    let mut labels: BTreeMap<u16, &str> = BTreeMap::new();
    for (span, label, menu_id) in entries {
        let Some((mspan, id)) = *menu_id else {
            return Err(Error::at(
                *span,
                format!(
                    "interaction '{label}' has no 'menu_id' (an object's entries all name their menu ID or none does; another names 'menu_id = {}')",
                    first.2.map_or(0, |(_, m)| m)
                ),
            ));
        };
        // The labels' string table holds `id + 1` strings, and counts them in a u16.
        if id == u16::MAX {
            return Err(Error::at(
                mspan,
                format!(
                    "'menu_id = {id}' is out of range: a menu ID is at most {}",
                    u16::MAX - 1
                ),
            ));
        }
        if let Some(other) = labels.insert(id, label)
            && other != *label
        {
            return Err(Error::at(
                mspan,
                format!(
                    "'menu_id = {id}' names the label '{other}' already: a menu ID indexes one label"
                ),
            ));
        }
    }
    Ok(())
}
