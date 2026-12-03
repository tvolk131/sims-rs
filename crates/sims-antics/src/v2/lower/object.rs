//! Object expansion: one concrete `object` declaration to `.air` trees plus its `ObjectManifest`,
//! and variant resolution.

use super::*;

mod expand;
mod resolve;

use expand::lower_object_with;
pub(super) use resolve::{resolve_guid_value, resolve_variants, validate_helper_self_usage};

pub(super) fn lower_object(
    resolved: &ResolvedModule,
    obj: &ObjectDecl,
) -> Result<ExpandedV2Object> {
    Ok(lower_object_with(resolved, obj, None, false, false, false, false, None)?.0)
}

pub(super) fn lower_object_capturing(
    resolved: &ResolvedModule,
    obj: &ObjectDecl,
    capture: bool,
) -> Result<(ExpandedV2Object, Option<incremental::CapturedObjectLower>)> {
    crate::deep_stack::run(|| {
        lower_object_with(resolved, obj, None, false, false, false, capture, None)
    })
}

/// The frame words the object's strings may make the formatter read (see
/// [`mir::strings_read`]): its `strings` tables, its `STR#` 301 dialog table (declared entries and
/// interned inline literals), and its catalog strings (each `CTSS`: a name and a description);
/// paired with the same fact apart from what a `$Me` name may name
/// ([`mir::strings_read_besides_me`]).
fn object_text_reads(
    strings: &BTreeMap<u16, StringsDecl>,
    dialog_strings: &DialogStringTable,
    catalog: &[&str],
) -> (mir::TableLocals, mir::TableLocals) {
    let texts: Vec<&str> = strings
        .values()
        .flat_map(|t| t.entries.iter().map(|(_, _, text)| text.as_str()))
        .chain(
            dialog_strings
                .entries
                .iter()
                .map(|(_, _, text)| text.as_str()),
        )
        .chain(catalog.iter().copied())
        .collect();
    (
        mir::strings_read(texts.iter().copied()),
        mir::strings_read_besides_me(texts.iter().copied()),
    )
}
