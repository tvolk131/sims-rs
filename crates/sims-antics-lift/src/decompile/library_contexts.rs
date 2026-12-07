//! Capability contracts for global and semi-global library trees.

use super::*;
use sims_antics::arity_catalog::{GLOBAL_TREES, SEMI_GLOBAL_TREES};
use sims_antics::v2::ast::{CapSet, Capability, ContextParam, ContextSig};
use sims_antics::v2::lower::capabilities::primitive_contexts;
use sims_formats::behavior::Behavior;

/// Infers zero-slot context requirements for the trees kept by the VM from the supplied
/// global and semi-global IFFs. Each instruction counts, including alternate entry points.
/// Unreadable trees, unmodeled primitives and unresolved calls require every context.
#[must_use]
pub fn infer_library_contexts(
    global: Option<&Iff>,
    semi_global: Option<&Iff>,
) -> BTreeMap<u16, ContextSig> {
    let trees: BTreeMap<_, _> = [(global, GLOBAL_TREES), (semi_global, SEMI_GLOBAL_TREES)]
        .into_iter()
        .filter_map(|(iff, range)| iff.map(|iff| (iff, range)))
        .flat_map(|(iff, range)| {
            vm_kept_bhavs(iff)
                .chunks
                .into_iter()
                .filter(move |chunk| range.contains(&chunk.id))
                .map(move |chunk| (chunk.id, Behavior::parse(iff.data(chunk)).ok()))
        })
        .collect();

    let all = CapSet(
        Capability::ALL
            .iter()
            .map(|cap| cap.bit())
            .fold(0, |a, b| a | b),
    );
    let mut needs = BTreeMap::new();
    let mut callers: BTreeMap<u16, BTreeSet<u16>> = BTreeMap::new();
    for (&id, tree) in &trees {
        let (mut read, mut write) = (CapSet(Capability::Actor.bit()), CapSet::default());
        if let Some(tree) = tree {
            for ins in &tree.instructions {
                match ins.opcode {
                    callee if callee >= 256 && trees.contains_key(&callee) => {
                        callers.entry(callee).or_default().insert(id);
                    }
                    // Indirect dispatch through a test, callback, action or tree name.
                    3 | 14 | 20 | 28 | 30 | 47 | 256.. => {
                        (read, write) = (all, all);
                        break;
                    }
                    opcode => {
                        let Some((r, w)) = primitive_contexts(opcode, &ins.operands) else {
                            (read, write) = (all, all);
                            break;
                        };
                        read = read.union(r);
                        write = write.union(w);
                        write.insert(Capability::Actor);
                    }
                }
            }
        } else {
            (read, write) = (all, all);
        }
        needs.insert(id, (read, write));
    }

    // Only wake callers of a tree whose requirements grew. Each bit can be added once.
    let mut pending: BTreeSet<_> = callers.keys().copied().collect();
    while let Some(id) = pending.pop_first() {
        let (read, write) = needs[&id];
        for caller in &callers[&id] {
            let effects = needs.get_mut(caller).expect("catalogued caller");
            let union = (effects.0.union(read), effects.1.union(write));
            if union != *effects {
                *effects = union;
                if callers.contains_key(caller) {
                    pending.insert(*caller);
                }
            }
        }
    }

    needs
        .into_iter()
        .map(|(id, (read, write))| {
            let contexts = read
                .iter()
                .map(|cap| ContextParam {
                    span: Default::default(),
                    cap,
                    mutable: write.has(cap),
                })
                .collect();
            (
                id,
                ContextSig {
                    contexts,
                    ..ContextSig::default()
                },
            )
        })
        .collect()
}
