//! Cursor facts across files: exported and imported `extern` slots, moving imports and file guards.

use super::*;

/// The `#[stack_obj]` slots of the `extern mod` fns `file` exports, read before
/// [`desugar_file`] takes the parameters out: its module signature's
/// [`ModuleSignature::externs`].
pub(crate) fn exported_externs(file: &V2File) -> ExportedExterns {
    let blocks = block_slots(file.items.iter().filter_map(|item| match item {
        V2Item::ExternMod(e) if e.is_pub => Some(e),
        _ => None,
    }));
    let templates = file
        .items
        .iter()
        .filter_map(|item| match item {
            V2Item::Template(t) if t.is_pub => {
                let blocks = block_slots(t.members.iter().filter_map(|m| match m {
                    ObjectMember::ExternMod(e) => Some(e),
                    _ => None,
                }));
                (!blocks.is_empty()).then(|| (t.name.clone(), blocks))
            }
            _ => None,
        })
        .collect();
    ExportedExterns { blocks, templates }
}

/// Each block's fns' `#[stack_obj]` slots.
fn block_slots<'a>(blocks: impl Iterator<Item = &'a crate::v2::ast::ExternModDecl>) -> ExternSlots {
    let mut out = ExternSlots::new();
    for e in blocks {
        let fns = out.entry(e.name.clone()).or_default();
        for f in &e.fns {
            note_slot(fns, f.name.clone(), StackObjSlot::of_extern(f));
        }
    }
    out
}

/// The names a module's `use`s bind (by local name) to inline helpers that may move the cursor,
/// and to `extern mod` blocks with their fns' `#[stack_obj]` slots, given `signature` (`None`
/// for a module that does not load, whose `use` binds nothing). As the loader binds them: a
/// glob binds no name the file declares, another `use` names explicitly or an earlier glob
/// bound, except that a block merges with a block of its name. An imported template's helpers
/// are its objects' own methods.
pub(crate) fn moving_imports<'a>(
    file: &V2File,
    mut signature: impl FnMut(&[String]) -> Option<ModuleSignature<'a>>,
) -> Imports {
    let signatures: Vec<_> = file
        .uses
        .iter()
        .map(|u| signature(&u.module_path))
        .collect();
    // The names bound to `extern mod` blocks, here, by an explicit import or by an earlier
    // glob: a glob's block of one of them merges with it.
    let mut blocks: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            V2Item::ExternMod(e) => Some(e.name.clone()),
            _ => None,
        })
        .collect();
    for (u, sig) in file.uses.iter().zip(&signatures) {
        let Some(sig) = sig else { continue };
        for item in u.items.iter().filter(|i| i.name != "*") {
            if sig.externs.blocks.contains_key(&item.name) {
                blocks.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
            }
        }
    }
    let mut externs = ImportedExterns::default();
    let mut note_block = |local: &str, fns: &BTreeMap<String, CursorSlot>| {
        for (f, slot) in fns {
            note_slot(
                &mut externs.blocks,
                (local.to_owned(), f.clone()),
                slot.clone(),
            );
        }
    };
    let mut templates = BTreeMap::new();
    let mut bound: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(item_name)
        .map(str::to_owned)
        .collect();
    bound.extend(file.uses.iter().flat_map(|u| {
        u.items
            .iter()
            .filter(|i| i.name != "*")
            .map(|i| i.alias.clone().unwrap_or_else(|| i.name.clone()))
    }));
    let mut out = BTreeSet::new();
    for (u, sig) in file.uses.iter().zip(&signatures) {
        let Some(sig) = sig else {
            continue;
        };
        for item in &u.items {
            if item.name == "*" {
                for (name, fns) in &sig.externs.blocks {
                    // The loader's glob skips the prelude type names, as `bound` does not.
                    if crate::v2::ast::is_reserved_type_name(name) {
                        continue;
                    }
                    if !bound.contains(name) || blocks.contains(name) {
                        note_block(name, fns);
                        blocks.insert(name.clone());
                    }
                }
                out.extend(
                    sig.moving
                        .iter()
                        .filter(|n| !bound.contains(n.as_str()))
                        .cloned(),
                );
                // An imported helper named like the builtin shadows it (`note_shadows`).
                for n in SHADOWABLE {
                    if sig.names.contains(n) && !bound.contains(n) {
                        out.insert(n.to_owned());
                    }
                }
                for fns in sig.templates.values() {
                    out.extend(fns.iter().cloned());
                }
                for (name, blocks) in &sig.externs.templates {
                    if !bound.contains(name) {
                        templates.insert(name.clone(), blocks.clone());
                    }
                }
                bound.extend(sig.names.iter().cloned());
            } else {
                let local = item.alias.as_ref().unwrap_or(&item.name);
                if sig.moving.contains(&item.name) || SHADOWABLE.contains(&local.as_str()) {
                    out.insert(local.clone());
                }
                if let Some(fns) = sig.externs.blocks.get(&item.name) {
                    note_block(local, fns);
                }
                if let Some(fns) = sig.templates.get(&item.name) {
                    out.extend(fns.iter().cloned());
                }
                if let Some(blocks) = sig.externs.templates.get(&item.name) {
                    templates.insert(local.clone(), blocks.clone());
                }
            }
        }
    }
    externs.templates = templates;
    Imports {
        moving: out,
        externs,
    }
}

/// The name a top-level item binds.
fn item_name(item: &V2Item) -> Option<&str> {
    Some(match item {
        V2Item::Fn(f) => &f.name,
        V2Item::Const(c) => &c.name,
        V2Item::Template(t) => &t.name,
        V2Item::Enum(e) => &e.name,
        V2Item::Bitflags(b) => &b.name,
        V2Item::ExternMod(m) => &m.name,
        V2Item::ExternBcon(b) => &b.name,
        _ => return None,
    })
}

/// The inline helpers (`fn`) a file declares, at the top level and in its objects and
/// templates.
pub(super) fn file_fns(file: &V2File) -> Vec<&crate::v2::ast::FnDecl> {
    let mut out = Vec::new();
    for item in &file.items {
        match item {
            V2Item::Fn(f) => out.push(f),
            V2Item::Object(o) => out.extend(member_fns(&o.members)),
            V2Item::Template(t) => out.extend(member_fns(&t.members)),
            _ => {}
        }
    }
    out
}

/// Whether `file` declares a helper or tree with a name `named` accepts, or imports one so
/// named.
fn declares_callable(file: &V2File, named: impl Fn(&str) -> bool) -> bool {
    file.uses
        .iter()
        .flat_map(|u| &u.items)
        .any(|u| named(u.alias.as_deref().unwrap_or(&u.name)))
        || file_fns(file).iter().any(|f| named(&f.name))
        || file.items.iter().any(|item| {
            let members = match item {
                V2Item::Object(o) => &o.members,
                V2Item::Template(t) => &t.members,
                _ => return false,
            };
            members
                .iter()
                .any(|m| matches!(m, ObjectMember::Tree(t) if named(&t.ident)))
        })
}

impl FileGuards {
    pub(crate) fn of(file: &V2File) -> Self {
        let place = |n: &str| crate::v2::temp_bindings::PLACE_BUILTINS.contains(&n);
        // A glob of a module outside `std` may bind any of the names (`std` is the bundled
        // modules' alone, and binds none of them).
        let glob = file.uses.iter().any(|u| {
            u.module_path.first().is_none_or(|m| m != "std")
                && u.items.iter().any(|i| i.name == "*")
        });
        let extern_fn = |named: &dyn Fn(&str) -> bool| {
            file.items.iter().any(
                |item| matches!(item, V2Item::ExternMod(e) if e.fns.iter().any(|f| named(&f.name))),
            )
        };
        Self {
            draw: declares_callable(file, |n| n == "random") || glob,
            flag_test: crate::v2::temp_bindings::pure_method_bits(|m| {
                declares_callable(file, |n| n == m) || extern_fn(&|n| n == m) || glob
            }),
            rel: may_rebind_rel(file),
            place: declares_callable(file, place) || extern_fn(&place) || glob,
        }
    }
}

/// The names among `Rel` (the builder noun) and `std::rel`'s
/// [`REL_TRY_HELPERS`](crate::v2::analysis::definite_init::REL_TRY_HELPERS) that `file` may
/// give a meaning of its own, one bit each
/// ([`crate::v2::temp_bindings::rel_name_bit`]), which `temp_bindings` then reads as any other
/// call ([`crate::v2::temp_bindings::UserRelGuard`]):
///
/// - an item, or an object's or template's member, of that name (a type, `extern mod`,
///   constant, helper or tree);
/// - an import binding `Rel`, or binding a try helper's name to anything but that `std::rel`
///   helper;
/// - a glob of a module outside `std`, which may bind any name an explicit import does not:
///   `use std::rel::try_daily;` binds `try_daily` beside one (a glob never shadows an
///   import, and an import of a name a glob bound is refused).
///
/// A local binding needs no check: a variable named `Rel` makes `Rel::to_me()` no builder,
/// and lowering refuses the statement (a variable is never called, so none stands in for a
/// try helper). Helpers another file declares that a scope's calls may reach (an imported
/// template's, or those of the objects of another file made from a `pub` template) are the
/// scope's business ([`CursorParams::trust_no_builtin_name`]).
fn may_rebind_rel(file: &V2File) -> u8 {
    use crate::v2::temp_bindings::{ALL_REL_NAMES, rel_name_bit};
    let mut user = 0;
    let mut pinned = 0;
    let mut glob = false;
    for u in &file.uses {
        let std = u.module_path.first().is_some_and(|m| m == "std");
        let std_rel = u.module_path == ["std", "rel"];
        for i in &u.items {
            let bound = i.alias.as_deref().unwrap_or(&i.name);
            if i.name == "*" {
                glob |= !std;
            } else if std_rel && i.name == bound && bound != "Rel" {
                pinned |= rel_name_bit(bound);
            } else {
                user |= rel_name_bit(bound);
            }
        }
    }
    if glob {
        user |= ALL_REL_NAMES & !pinned;
    }
    let member_bit = |m: &ObjectMember| match m {
        ObjectMember::Const(c) => rel_name_bit(&c.name),
        ObjectMember::Enum(e) => rel_name_bit(&e.name),
        ObjectMember::Bitflags(b) => rel_name_bit(&b.name),
        ObjectMember::Fn(f) => rel_name_bit(&f.name),
        ObjectMember::ExternMod(e) => rel_name_bit(&e.name),
        ObjectMember::ExternBcon(e) => rel_name_bit(&e.name),
        ObjectMember::Tree(t) => rel_name_bit(&t.ident),
        _ => 0,
    };
    let members = |ms: &[ObjectMember]| ms.iter().fold(0, |acc, m| acc | member_bit(m));
    for item in &file.items {
        user |= match item {
            V2Item::Const(c) => rel_name_bit(&c.name),
            V2Item::Fn(f) => rel_name_bit(&f.name),
            V2Item::Template(t) => rel_name_bit(&t.name) | members(&t.members),
            V2Item::Object(o) => rel_name_bit(&o.name) | members(&o.members),
            V2Item::Enum(e) => rel_name_bit(&e.name),
            V2Item::Bitflags(b) => rel_name_bit(&b.name),
            V2Item::ExternMod(e) => rel_name_bit(&e.name),
            V2Item::ExternBcon(e) => rel_name_bit(&e.name),
        };
    }
    user
}

fn member_fns(members: &[ObjectMember]) -> impl Iterator<Item = &crate::v2::ast::FnDecl> {
    members.iter().filter_map(|m| match m {
        ObjectMember::Fn(f) => Some(f),
        _ => None,
    })
}

/// What [`desugar_file`] reads off the whole of `source` for its object (its `#[stack_obj]`
/// signatures and the inline helpers that may move the cursor; every object's merged when
/// the file has more than one, empty when it does not parse), for [`desugar_members`].
/// `imported` and `externs` are [`Imports`]' fields, as for [`desugar_file`].
pub(crate) fn params_in_source(
    source: &str,
    imported: &BTreeSet<String>,
    externs: &ImportedExterns,
) -> CursorParams {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return CursorParams::default();
    };
    let FileParams { scopes, shared } = file_params(&file, imported, externs);
    let objects: Vec<usize> = file
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, V2Item::Object(_)))
        .map(|(index, _)| index)
        .collect();
    match objects.as_slice() {
        [one] => scopes.get(one).cloned().unwrap_or(shared),
        _ => shared,
    }
}

/// `params_in_source` without the module loader, for a lint that sees one file: every name
/// the file imports from a module outside `std` is taken as a helper that may move the cursor
/// (no `std` helper does), `None` when a glob of such a module may bring any name.
pub fn params_in_unresolved_source(source: &str) -> Option<CursorParams> {
    let Ok(file) = crate::v2::parser::parse_v2_file(source) else {
        return Some(CursorParams::default());
    };
    let mut imported = BTreeSet::new();
    for u in &file.uses {
        if u.module_path.first().is_some_and(|m| m == "std") {
            continue;
        }
        for item in &u.items {
            if item.name == "*" {
                return None;
            }
            imported.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
        }
    }
    Some(params_in_source(
        source,
        &imported,
        &ImportedExterns::default(),
    ))
}
