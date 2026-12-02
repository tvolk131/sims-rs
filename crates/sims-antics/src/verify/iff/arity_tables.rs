//! Arities and argless trees read from a file or a library.

use super::*;

pub(super) fn has_bhav(iff: &Iff, id: u16) -> bool {
    iff.chunks.iter().any(|c| &c.tag == b"BHAV" && c.id == id)
}

/// Callee argument counts as the VM resolves them for code of an object whose file is
/// `iff`: its private `BHAV`s (`sims-vm` loads deleted chunks too, `program.rs:601`),
/// and `extra` for the global and semi-global libraries. A tree the file holds in a
/// library's range is never the one a call runs, so it supplies no arity.
pub(super) fn arities(iff: &Iff, extra: &BTreeMap<u16, usize>) -> BTreeMap<u16, usize> {
    let mut map: BTreeMap<u16, usize> = extra
        .iter()
        .filter(|&(&id, _)| !runs_from_own_file(id))
        .map(|(&id, &n)| (id, n))
        .collect();
    map.extend(
        loaded_arities(iff)
            .into_iter()
            .filter(|&(id, _)| runs_from_own_file(id))
            .filter_map(|(id, n)| Some((id, n?))),
    );
    map
}

/// The argument count of each tree of a file as the VM's loader keeps the trees
/// (`load_library_with_pool`, `program.rs:588`, selected by [`vm_kept_bhavs`]): every
/// `BHAV` chunk in physical order, deleted ones included, the last copy of an ID
/// replacing the earlier ones. `None` when that last copy does not parse (the loader
/// then refuses the file, so the count is unknown).
fn loaded_arities(iff: &Iff) -> BTreeMap<u16, Option<usize>> {
    vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| {
            (
                c.id,
                Behavior::parse(iff.data(c))
                    .ok()
                    .map(|bhav| bhav_param_limit(&bhav)),
            )
        })
        .collect()
}

/// The trees of a file, as the VM's loader keeps them ([`loaded_arities`]), that a
/// call runs the same with any operand bytes: no arguments, not indexed
/// ([`LiveContext::argless_callees`]).
fn loaded_argless(iff: &Iff) -> BTreeSet<u16> {
    // The last copy of an ID is the one the loader keeps, as in [`loaded_arities`].
    let kept: BTreeMap<u16, bool> = vm_kept_bhavs(iff)
        .chunks
        .into_iter()
        .map(|c| {
            let reads_none = Behavior::parse(iff.data(c)).is_ok_and(|b| reads_no_call_operands(&b));
            (c.id, reads_none)
        })
        .collect();
    kept.into_iter()
        .filter_map(|(id, reads_none)| reads_none.then_some(id))
        .collect()
}

/// The callees of a file's trees that read no call operand bytes: its own private
/// trees, and the library trees in `extra` that `extra_arities` also gives no
/// arguments (a library tree the two disagree on, or one with no stated count, is
/// treated as reading its operands).
pub(super) fn argless(
    iff: &Iff,
    extra: &BTreeSet<u16>,
    extra_arities: &BTreeMap<u16, usize>,
) -> BTreeSet<u16> {
    let mut set: BTreeSet<u16> = extra
        .iter()
        .copied()
        .filter(|&id| !runs_from_own_file(id) && extra_arities.get(&id) == Some(&0))
        .collect();
    set.extend(
        loaded_argless(iff)
            .into_iter()
            .filter(|&id| runs_from_own_file(id)),
    );
    set
}

/// [`loaded_argless`] of a library file, for [`IffEquivOptions::extra_argless`],
/// limited to the IDs the VM takes from that library (`program.rs:1015`): 256 to 4095
/// from the global file, 8192 and up from a semi-global one. The same ID in the other
/// library's range names a different tree.
///
/// # Errors
///
/// When the file is not an IFF.
pub fn library_argless_from_iff(iff_bytes: &[u8], semi_global: bool) -> Result<BTreeSet<u16>> {
    let in_range = |id: u16| {
        if semi_global {
            id >= 8192
        } else {
            (256..=4095).contains(&id)
        }
    };
    Ok(loaded_argless(&Iff::parse(iff_bytes.to_vec())?)
        .into_iter()
        .filter(|&id| in_range(id))
        .collect())
}

/// [`loaded_arities`] of a library file (`--global`, `--semi-global`, or the file a
/// source is compared against).
///
/// # Errors
///
/// When the file is not an IFF.
pub fn library_arities_from_iff(iff_bytes: &[u8]) -> Result<BTreeMap<u16, Option<usize>>> {
    Ok(loaded_arities(&Iff::parse(iff_bytes.to_vec())?))
}

pub(super) fn bcons(iff: &Iff) -> BTreeMap<u16, Vec<i16>> {
    iff.chunks
        .iter()
        .filter(|c| &c.tag == b"BCON")
        .filter_map(|c| constants(iff.data(c)).ok().map(|v| (c.id, v)))
        .collect()
}
