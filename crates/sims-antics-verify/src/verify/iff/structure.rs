//! The single-file and structure preconditions, the chunk map, and comparing two `BHAV` chunks.

use super::*;

/// Why one file's resources may depend on which loader reads them: an unusable
/// resource map, two chunks of one type and ID (the original keeps the one its map or
/// first live copy names, `sims-vm` parses every copy and keeps the last,
/// `program.rs:601`), or a map that selects a different chunk than the physical order
/// does. `None` when every resource has exactly one chunk both loaders agree on.
///
/// `sims-antics equiv` checks this on its IFF before extracting the tree.
#[must_use]
pub fn single_file_problem(iff: &Iff) -> Option<String> {
    if let Some(e) = iff.map_error() {
        return Some(format!("the resource map is unusable ({e})"));
    }
    let mut seen: BTreeMap<([u8; 4], u16), usize> = BTreeMap::new();
    for chunk in &iff.chunks {
        *seen.entry((chunk.tag, chunk.id)).or_default() += 1;
    }
    let dups: Vec<String> = seen
        .iter()
        .filter(|&(_, &n)| n > 1)
        .map(|((tag, id), _)| format!("{} #{id}", String::from_utf8_lossy(tag)))
        .collect();
    if !dups.is_empty() {
        return Some(format!(
            "more than one chunk of the same type and ID ({}), which the loaders resolve \
             differently",
            shown(&dups)
        ));
    }
    let disagree: Vec<String> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .filter(|c| !iff.get(&c.tag, c.id).is_some_and(|r| std::ptr::eq(r, *c)))
        .map(|c| format!("{} #{}", String::from_utf8_lossy(&c.tag), c.id))
        .collect();
    (!disagree.is_empty()).then(|| {
        format!(
            "the resource map does not select the only chunk of {} (deleted or unmapped \
             chunks), so the result depends on the loader",
            shown(&disagree)
        )
    })
}

fn shown(items: &[String]) -> String {
    let first: Vec<&str> = items.iter().take(4).map(String::as_str).collect();
    format!(
        "{}{}",
        first.join(", "),
        if items.len() > 4 { ", ..." } else { "" }
    )
}

/// Why the two files are not the same apart from `BHAV` bodies, if they are not.
///
/// Every byte of both files is accounted for: an IFF is its 64-byte header followed by
/// its chunks, back to back (`Iff::parse` rejects anything else). The header must be
/// the same bytes, except that its resource-map offset (bytes 60..64) may differ when
/// both name the same chunk. Each chunk's 76-byte header must be the same bytes (label
/// field included, past its terminator), except a `BHAV`'s size. Each chunk that is not
/// a `BHAV` must have the same payload, except that the offsets in a resource map may
/// differ when they name the same chunks; anything else in the map, its padding and
/// label bytes included, must be the same bytes.
pub(super) fn structure_problem(a: &Iff, b: &Iff) -> Option<String> {
    if a.chunks.len() != b.chunks.len() {
        return Some(format!(
            "the files have different chunk layouts ({} vs {} chunks); only files that \
             differ in BHAV bodies alone are compared",
            a.chunks.len(),
            b.chunks.len()
        ));
    }
    let name = |c: &Chunk| format!("{} #{}", String::from_utf8_lossy(&c.tag), c.id);
    let mut differ: Vec<String> = Vec::new();
    if a.bytes.get(..MAP_OFFSET) != b.bytes.get(..MAP_OFFSET)
        || file_map_target(a) != file_map_target(b)
    {
        differ.push("the file header".to_owned());
    }
    for (i, (ca, cb)) in a.chunks.iter().zip(&b.chunks).enumerate() {
        let is_bhav = &ca.tag == b"BHAV";
        let (ha, hb) = (chunk_header(a, ca), chunk_header(b, cb));
        let what = if (ca.tag, ca.id) != (cb.tag, cb.id) {
            Some(format!(
                "chunk {i} is {} in A but {} in B",
                name(ca),
                name(cb)
            ))
        } else if ha[12..] != hb[12..] {
            // The whole 64-byte label field, bytes after its terminator included.
            Some(format!("{} has different labels", name(ca)))
        } else if ha[10..12] != hb[10..12] {
            Some(format!("{} has different header flags", name(ca)))
        } else if a.resource_flags(ca) != b.resource_flags(cb) {
            Some(format!("{} has different resource-map flags", name(ca)))
        } else if &ca.tag == b"rsmp" {
            (ha != hb || map_bytes(a, ca) != map_bytes(b, cb))
                .then(|| format!("{} (the resource map) differs", name(ca)))
        } else if !is_bhav && (ha != hb || a.data(ca) != b.data(cb)) {
            Some(format!("{} has different contents", name(ca)))
        } else {
            // Tag, ID, flags and label are compared above; a BHAV's size may differ.
            None
        };
        differ.extend(what);
    }
    (!differ.is_empty()).then(|| {
        format!(
            "the files differ in more than BHAV bodies: {}; only files that differ in BHAV \
             bodies alone are compared",
            shown(&differ)
        )
    })
}

/// Where the file header's resource-map offset starts (an IFF 2.5 header keeps it in
/// bytes 60..64, big-endian; `sims-formats` `iff.rs`).
const MAP_OFFSET: usize = 60;

/// A file offset, as the chunk it names (by physical index) or, when it names none,
/// the raw value.
type Target = std::result::Result<usize, u32>;

fn target(iff: &Iff, offset: u32) -> Target {
    iff.chunks
        .iter()
        .position(|c| c.offset as u64 == u64::from(offset))
        .ok_or(offset)
}

/// The file header's resource-map offset, as the chunk it names.
fn file_map_target(iff: &Iff) -> Option<Target> {
    let raw: [u8; 4] = iff.bytes.get(MAP_OFFSET..MAP_OFFSET + 4)?.try_into().ok()?;
    Some(target(iff, u32::from_be_bytes(raw)))
}

/// A chunk's raw 76-byte header: tag, size, ID, flags and the whole label field.
fn chunk_header<'a>(iff: &'a Iff, chunk: &Chunk) -> &'a [u8] {
    &iff.bytes[chunk.offset..chunk.payload.start]
}

/// A resource map's bytes with each entry's offset replaced by the chunk it names. The
/// walk follows the `sims-formats` map parser (`parse_rsmp_raw`) field for field and
/// copies every other byte as it is; a map it cannot walk compares by its raw bytes.
fn map_bytes(iff: &Iff, chunk: &Chunk) -> std::result::Result<Vec<u8>, Vec<u8>> {
    let data = iff.data(chunk);
    walk_map(iff, data).ok_or_else(|| data.to_vec())
}

fn walk_map(iff: &Iff, data: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    let mut out = Vec::with_capacity(data.len() + 16);
    let take = |pos: &mut usize, n: usize| -> Option<&[u8]> {
        let bytes = data.get(*pos..pos.checked_add(n)?)?;
        *pos += n;
        Some(bytes)
    };
    let le32 = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().expect("four bytes"));
    // Eight zero bytes, "pmsr", an unused word, and the type count.
    let head = take(&mut pos, 20)?;
    if head[..8] != [0; 8] || &head[8..12] != b"pmsr" {
        return None;
    }
    out.extend_from_slice(head);
    let types = le32(&head[16..20]);
    for _ in 0..types {
        // The type's tag and entry count.
        let ty = take(&mut pos, 8)?;
        out.extend_from_slice(ty);
        for _ in 0..le32(&ty[4..8]) {
            let offset = le32(take(&mut pos, 4)?);
            match target(iff, offset) {
                Ok(index) => {
                    out.push(0);
                    out.extend_from_slice(&(index as u32).to_le_bytes());
                }
                Err(raw) => {
                    out.push(1);
                    out.extend_from_slice(&raw.to_le_bytes());
                }
            }
            // ID, flags, the NUL-terminated label, and a pad byte to an even offset.
            out.extend_from_slice(take(&mut pos, 4)?);
            let len = data.get(pos..)?.iter().position(|&b| b == 0)? + 1;
            out.extend_from_slice(take(&mut pos, len)?);
            if pos & 1 != 0 {
                out.extend_from_slice(take(&mut pos, 1)?);
            }
        }
    }
    (pos == data.len()).then_some(out)
}

pub(super) fn lift(iff: &Iff, chunk: &Chunk) -> std::result::Result<BhavChunk, String> {
    lift_bhav(chunk.id, &chunk.label, iff.data(chunk)).map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compare_bhav(
    id: u16,
    ca: &Chunk,
    cb: &Chunk,
    iff_a: &Iff,
    iff_b: &Iff,
    ctx_a: &LiveContext,
    ctx_b: &LiveContext,
    opts: &IffEquivOptions,
    notes: &mut Vec<String>,
) -> ResourceVerdict {
    let (a, b) = match (lift(iff_a, ca), lift(iff_b, cb)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            return ResourceVerdict::Inconclusive {
                why: format!("tree #{id} does not parse: {e}"),
            };
        }
    };
    // The argument count is the caller-facing signature (`interpreter.rs:1182`).
    let (args_a, args_b) = (super::live::frame_dims(&a).0, super::live::frame_dims(&b).0);
    if args_a != args_b {
        return ResourceVerdict::Inconclusive {
            why: format!(
                "argument count differs ({args_a} vs {args_b}); callers see different trees"
            ),
        };
    }
    if a.locals != b.locals {
        notes.push(format!(
            "local count differs ({} vs {})",
            a.locals, b.locals
        ));
    }
    if a.format != b.format {
        notes.push(format!(
            "format differs ({:#06x} vs {:#06x})",
            a.format, b.format
        ));
    }
    if a.revision != b.revision {
        notes.push("revision differs".to_owned());
    }
    if a.trailing != b.trailing {
        notes.push("trailing bytes differ".to_owned());
    }
    if iff_a.data(ca) == iff_b.data(cb) {
        if let Some(reason) = context_mismatch(&a, ctx_a, &b, ctx_b) {
            return ResourceVerdict::Inconclusive {
                why: format!("same tree bytes, but {reason}"),
            };
        }
        let callee_arity_differs = a.instructions.iter().any(|ins| {
            ins.opcode >= 256
                && ctx_a
                    .callee_arities
                    .as_ref()
                    .and_then(|m| m.get(&ins.opcode))
                    != ctx_b
                        .callee_arities
                        .as_ref()
                        .and_then(|m| m.get(&ins.opcode))
        });
        if !callee_arity_differs {
            return ResourceVerdict::Identical;
        }
    }
    let (method, result) =
        check_bhav_equivalent_combined(&a, ctx_a, &b, ctx_b, &opts.lockstep, &opts.live);
    match result {
        EquivResult::Equivalent {
            states_checked,
            paths_verified,
        } => {
            let how = match method {
                EquivMethod::Lockstep => {
                    format!("lockstep: {states_checked} states")
                }
                EquivMethod::LiveOutput => {
                    let assumed = ctx_a
                        .param_domains
                        .get(&id)
                        .filter(|_| a.kind != 4)
                        .map(|d| {
                            d.iter()
                                .filter(|&(&i, _)| usize::from(i) < args_a)
                                .map(|(i, d)| format!("param[{i}] in {{{d}}}"))
                                .collect::<Vec<_>>()
                        })
                        .filter(|d| !d.is_empty())
                        .map(|d| format!(", assuming {}", d.join(", ")))
                        .unwrap_or_default();
                    format!("live-output: {paths_verified} paths, {states_checked} steps{assumed}")
                }
            };
            ResourceVerdict::Equivalent { how }
        }
        // The live-output checker reports a counterexample only after replaying it.
        EquivResult::Counterexample { divergence, .. } => ResourceVerdict::Different {
            why: format!("{method}: {divergence}"),
        },
        EquivResult::Inconclusive { reason } => ResourceVerdict::Inconclusive { why: reason },
    }
}
