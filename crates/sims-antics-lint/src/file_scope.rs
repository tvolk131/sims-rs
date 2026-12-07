//! Per-file scope facts: templates, callables, inline helpers, slots, extern mods, `std::rel` imports, consts, states and enums.

use super::*;

/// Whether `o` is built `from` a template its own file does not declare. A template of the
/// same name elsewhere in the file set may not be the one its `use` imports, so only the
/// file's own template is known.
pub(super) fn foreign_template(file: &V2File, o: &ObjectDecl) -> bool {
    o.from_template.as_ref().is_some_and(|(t, _)| {
        !file
            .items
            .iter()
            .any(|i| matches!(i, V2Item::Template(d) if &d.name == t))
    })
}

/// Resolves an imported template alias (`use crate::base::Base as B;`) back to its declared name.
pub(super) fn resolve_imported_template_name<'a>(
    uses: &'a [sims_antics::v2::ast::UseDecl],
    name: &'a str,
) -> &'a str {
    for u in uses {
        for item in &u.items {
            if item.alias.as_deref() == Some(name) {
                return &item.name;
            }
        }
    }
    name
}

/// The bare names a call in `file` may resolve to a user function or tree by, which then
/// takes the call over a builtin of the same name: the file's own functions and trees, the
/// names it imports (by alias when it has one, and a `std` module's `pub fn`s for its glob; see
/// [`std_glob_fns`]), and every template's members (an object may
/// extend a template of another file). `None` when a glob import other than `std::*` may bring
/// in any name, or an object extends a template the linted files do not declare (its members
/// are unknown). Another file's private methods are not visible here.
///
/// With `only`, the names a call in that object's body may resolve to: as above, but of the
/// file's objects only `only`'s members (another object's helper is not in scope there, so a
/// builtin of its name is still the builtin).
pub(super) fn file_callables(
    file: &V2File,
    symbols: &Symbols,
    only: Option<&ObjectDecl>,
) -> Option<BTreeSet<String>> {
    file_callables_with(file, symbols, only, true)
}

/// [`file_callables`], with the names the file's imports bring in or not (`uses`): without
/// them, the names its own functions, trees and templates' members take, which a call resolves
/// to before any import.
pub(super) fn file_callables_with(
    file: &V2File,
    symbols: &Symbols,
    only: Option<&ObjectDecl>,
    uses: bool,
) -> Option<BTreeSet<String>> {
    let unknown_template = file.items.iter().any(|item| {
        matches!(item, V2Item::Object(o)
            if only.is_none_or(|only| std::ptr::eq(o, only))
                && o.from_template.as_ref().is_some_and(|(t, _)| !symbols.template_names.contains(t)))
    });
    if unknown_template {
        return None;
    }
    // An object calls the members of the template it extends; elsewhere (a top-level function)
    // any template's may be meant.
    let mut out: BTreeSet<String> = match only {
        Some(o) => o
            .from_template
            .as_ref()
            .and_then(|(t, _)| symbols.template_fns.get(t))
            .cloned()
            .unwrap_or_default(),
        None => symbols.template_fns.values().flatten().cloned().collect(),
    };
    for u in file.uses.iter().filter(|_| uses) {
        for item in &u.items {
            if item.name == "*" {
                if u.module_path.first().map(String::as_str) != Some("std") {
                    return None;
                }
                out.extend(std_glob_fns(&u.module_path).iter().cloned());
            } else {
                out.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            match m {
                ObjectMember::Fn(f) => {
                    out.insert(f.name.clone());
                }
                ObjectMember::Tree(t) => {
                    out.insert(t.ident.clone());
                }
                _ => {}
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
            }
            V2Item::Object(o) if only.is_none_or(|only| std::ptr::eq(o, only)) => {
                add_members(&o.members, &mut out);
            }
            V2Item::Template(t) if only.is_none() => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    Some(out)
}

/// The names a call in `file` may run an inline helper by: its own plain `fn`s (objects'
/// and templates' too) and the names it imports by name from a non-`std` module. `None` when
/// it globs a non-`std` module, which may bring any name.
pub(super) fn file_inline_helpers(file: &V2File) -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for u in &file.uses {
        let is_std = u.module_path.first().is_some_and(|m| m == "std");
        for item in &u.items {
            if item.name == "*" && !is_std {
                return None;
            }
            // A `std` item under another name is not followed by name (`animate as spin`
            // still lands events in word 0): taken as a helper.
            match (&item.alias, is_std) {
                (Some(a), _) => {
                    out.insert(a.clone());
                }
                (None, false) => {
                    out.insert(item.name.clone());
                }
                (None, true) => {}
            }
        }
    }
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::Fn(f) = m {
                out.insert(f.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
            }
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    Some(out)
}

/// Whether `file` imports from a non-`std` module: an imported template may bring routing
/// slots and members the file does not show.
pub(super) fn file_has_foreign_uses(file: &V2File) -> bool {
    file.uses
        .iter()
        .any(|u| u.module_path.first().is_none_or(|m| m != "std"))
}

/// The routing slot names `file` declares in an object or template: `to(name)` of one is that
/// slot, even where a parameter has the name too.
pub(super) fn file_slot_names(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::Slot(s) = m {
                out.insert(s.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    out
}

/// The `extern mod` names `file` declares (at the top level or in an object or template).
pub(super) fn file_extern_mods(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let add_members = |members: &[ObjectMember], out: &mut BTreeSet<String>| {
        for m in members {
            if let ObjectMember::ExternMod(e) = m {
                out.insert(e.name.clone());
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::ExternMod(e) => {
                out.insert(e.name.clone());
            }
            V2Item::Object(o) => add_members(&o.members, &mut out),
            V2Item::Template(t) => add_members(&t.members, &mut out),
            _ => {}
        }
    }
    out
}

/// The [`REL_TRY_HELPERS`] a bare call in `file` surely resolves to in `std::rel` under its
/// own name: imported by name (unaliased) or by a `use std::rel::*;`, and brought by no other
/// import or declaration. A name imported by name wins over a glob's, as in the compiler's
/// scopes, so a glob of a user module (which may bring any name) drops only the names the
/// `std::rel` glob brought.
pub(super) fn file_std_rel_try(file: &V2File) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    let mut globbed = BTreeSet::new();
    let mut renamed = BTreeSet::new();
    for u in file.uses.iter().filter(|u| u.module_path == ["std", "rel"]) {
        for item in &u.items {
            if item.name == "*" {
                globbed.extend(REL_TRY_HELPERS.iter().map(|&h| h.to_owned()));
            } else if let Some(alias) = item.alias.as_ref().filter(|a| **a != item.name) {
                // `use std::rel::try_lifetime as try_daily`: the call names another helper.
                renamed.insert(alias.clone());
            } else if REL_TRY_HELPERS.contains(&item.name.as_str()) {
                named.insert(item.name.clone());
            }
        }
    }
    // A name another import may bring (a glob of a user module brings any), or a function
    // or tree the file declares, makes the call another's.
    for u in file.uses.iter().filter(|u| u.module_path != ["std", "rel"]) {
        for item in &u.items {
            if item.name == "*" {
                if u.module_path.first().is_some_and(|m| m == "std") {
                    let fns = std_glob_fns(&u.module_path);
                    named.retain(|h| !fns.contains(h));
                    globbed.retain(|h| !fns.contains(h));
                } else {
                    globbed.clear();
                }
            } else {
                renamed.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    // Declarations are judged per body, against the callables in its scope
    // ([`FileLinter::std_rel_sure`]).
    named
        .into_iter()
        .chain(globbed)
        .filter(|h| !renamed.contains(h))
        .collect()
}

/// Whether `RelColumn` in `file` surely is `std::engine`'s: imported from it by name
/// (unaliased) or by its glob, and neither declared by the file (as any item or member) nor
/// brought by another import.
pub(super) fn file_std_rel_column(file: &V2File) -> bool {
    const NAME: &str = "RelColumn";
    let imported = file.uses.iter().any(|u| {
        u.module_path == ["std", "engine"]
            && u.items
                .iter()
                .any(|i| i.name == "*" || (i.name == NAME && i.alias.is_none()))
    });
    let other_import = file.uses.iter().any(|u| {
        u.module_path != ["std", "engine"]
            && u.items.iter().any(|i| {
                (i.name == "*" && u.module_path.first().is_none_or(|m| m != "std"))
                    || i.alias.as_ref().unwrap_or(&i.name) == NAME
            })
    });
    let declares = |members: &[ObjectMember]| {
        members.iter().any(|m| match m {
            ObjectMember::Enum(e) => e.name == NAME,
            ObjectMember::Bitflags(b) => b.name == NAME,
            ObjectMember::Const(c) => c.name == NAME,
            _ => false,
        })
    };
    let declared = file.items.iter().any(|item| match item {
        V2Item::Enum(e) => e.name == NAME,
        V2Item::Bitflags(b) => b.name == NAME,
        V2Item::Const(c) => c.name == NAME,
        V2Item::Object(o) => declares(&o.members),
        V2Item::Template(t) => declares(&t.members),
        _ => false,
    });
    imported && !other_import && !declared
}

pub(super) fn file_sure_callables(file: &V2File) -> BTreeSet<String> {
    let mut out = declared_callables(&file.items);
    for u in &file.uses {
        for item in &u.items {
            if item.name == "*" {
                out.extend(std_glob_fns(&u.module_path).iter().cloned());
            } else {
                out.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    out
}

/// The functions and trees a file declares, at top level and in its objects and templates.
fn declared_callables(items: &[V2Item]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in items {
        let members = match item {
            V2Item::Fn(f) => {
                out.insert(f.name.clone());
                continue;
            }
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            match m {
                ObjectMember::Fn(f) => {
                    out.insert(f.name.clone());
                }
                ObjectMember::Tree(t) => {
                    out.insert(t.ident.clone());
                }
                _ => {}
            }
        }
    }
    out
}

/// A file's object and template states by name, with their type (`None` when two
/// declarations disagree).
pub(super) fn file_consts(file: &V2File) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in &file.items {
        match item {
            V2Item::Const(c) => {
                out.insert(c.name.clone());
            }
            V2Item::Object(o) => {
                for m in &o.members {
                    if let ObjectMember::Const(c) = m {
                        out.insert(c.name.clone());
                    }
                }
            }
            V2Item::Template(t) => {
                for m in &t.members {
                    if let ObjectMember::Const(c) = m {
                        out.insert(c.name.clone());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The enum and bitflags types and the states an object's body sees as members.
pub(super) struct BodyScope {
    pub(super) types: BTreeSet<String>,
    pub(super) states: BTreeSet<String>,
}

/// The members object `o` sees: its own and its template's. `None` when the template is
/// not in `file`: its members are unknown here.
pub(super) fn body_scope(file: &V2File, o: &ObjectDecl) -> Option<BodyScope> {
    let mut members = vec![o.members.as_slice()];
    if let Some((t, _)) = &o.from_template {
        let template = file.items.iter().find_map(|item| match item {
            V2Item::Template(d) if d.name == *t => Some(d),
            _ => None,
        })?;
        members.push(&template.members);
    }
    Some(BodyScope {
        types: members.iter().flat_map(|m| member_type_names(m)).collect(),
        states: members
            .iter()
            .flat_map(|m| m.iter())
            .filter_map(|m| match m {
                ObjectMember::State(st) => Some(st.name.clone()),
                _ => None,
            })
            .collect(),
    })
}

/// Whether `raw` is the cell `root.cell[..]` as written, spaces aside: not
/// `(root).cell[..]`, whose range would start inside the parentheses.
pub(super) fn cell_text_is(raw: &str, root: &str, cell: &str) -> bool {
    let blank = |t: &str| t.trim_start_matches([' ', '\t', '\r']).to_owned();
    let Some(rest) = raw.strip_prefix(root).map(blank) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix('.').map(blank) else {
        return false;
    };
    rest.strip_prefix(cell)
        .map(blank)
        .is_some_and(|rest| rest.starts_with('['))
}

pub(super) fn file_states(file: &V2File) -> BTreeMap<String, Option<StateType>> {
    let mut out: BTreeMap<String, Option<StateType>> = BTreeMap::new();
    for item in &file.items {
        let members = match item {
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            if let ObjectMember::State(st) = m {
                out.entry(st.name.clone())
                    .and_modify(|t| {
                        if t.as_ref() != Some(&st.ty) {
                            *t = None;
                        }
                    })
                    .or_insert_with(|| Some(st.ty.clone()));
            }
        }
    }
    out
}

/// The enums a file can name: its own declarations, then its `use` imports (under their
/// alias) as the module loader resolves them. A name declared twice with different
/// variants maps to `None`. Imports are left out when the file's imports do not resolve
/// (no pack on disk), since a same-named enum elsewhere may not be the one imported.
pub(super) fn file_enums(
    input: &LintInput,
    file: &V2File,
) -> BTreeMap<String, Option<Vec<String>>> {
    let mut local = BTreeMap::new();
    let mut add = |e: &sims_antics::v2::ast::EnumDecl| {
        let names = e.variants.iter().map(|v| v.name.clone()).collect();
        merge_enum(&mut local, &e.name, Some(names));
    };
    for item in &file.items {
        let members = match item {
            V2Item::Enum(e) => {
                add(e);
                continue;
            }
            V2Item::Object(o) => &o.members,
            V2Item::Template(t) => &t.members,
            _ => continue,
        };
        for m in members {
            if let ObjectMember::Enum(e) = m {
                add(e);
            }
        }
    }
    if file.uses.is_empty() {
        return local;
    }
    let resolved = match (&input.path, &input.pack_dir) {
        (Some(path), Some(pack)) => sims_antics::v2::resolve_v2_file(path, Some(pack)).ok(),
        _ => None,
    };
    let Some(resolved) = resolved else {
        return local;
    };
    for u in &file.uses {
        for item in &u.items {
            let name = item.alias.as_deref().unwrap_or(&item.name);
            if local.contains_key(name) {
                continue;
            }
            if let Some((_, e)) = resolved.enums.get(name) {
                let names = e.variants.iter().map(|v| v.name.clone()).collect();
                local.insert(name.to_owned(), Some(names));
            }
        }
    }
    local
}

/// The enums a path value `E::V` surely names in every body of `file`, where a BCON table of
/// the same name could otherwise be meant (an extern entry's read faults when it is missing):
/// the file's top-level enums and those `std` brings in (an enum wins the path from a table),
/// and an object's or template's own enum where no table and no other import has its name.
pub(super) fn file_enum_value_heads(
    file: &V2File,
    enums: &BTreeMap<String, Option<Vec<String>>>,
) -> BTreeSet<String> {
    let mut tables: BTreeSet<String> = BTreeSet::new();
    let mut members: Vec<String> = Vec::new();
    let mut out = BTreeSet::new();
    let mut add_members = |ms: &[ObjectMember], tables: &mut BTreeSet<String>| {
        for m in ms {
            match m {
                ObjectMember::Bcon(b) => tables.extend(super::consts::bcon_names(&b.name)),
                ObjectMember::ExternBcon(b) => {
                    tables.insert(b.name.clone());
                }
                ObjectMember::Enum(e) => members.push(e.name.clone()),
                _ => {}
            }
        }
    };
    for item in &file.items {
        match item {
            V2Item::Enum(e) => {
                out.insert(e.name.clone());
            }
            V2Item::ExternBcon(b) => {
                tables.insert(b.name.clone());
            }
            V2Item::Object(o) => add_members(&o.members, &mut tables),
            V2Item::Template(t) => add_members(&t.members, &mut tables),
            _ => {}
        }
    }
    let mut imported: BTreeSet<&str> = BTreeSet::new();
    let mut glob = false;
    for u in &file.uses {
        let from_std = u.module_path.first().is_some_and(|m| m == "std");
        for item in &u.items {
            let name = item.alias.as_deref().unwrap_or(&item.name);
            if from_std && enums.contains_key(name) {
                out.insert(name.to_owned());
            } else {
                glob |= item.name == "*";
                imported.insert(name);
            }
        }
    }
    if !glob {
        for m in members {
            if !tables.contains(&m) && !imported.contains(m.as_str()) {
                out.insert(m);
            }
        }
    }
    out
}
