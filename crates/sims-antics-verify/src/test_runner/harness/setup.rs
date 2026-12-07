//! Compiling a test file's sources and stubs, entry labels, and the case thread.

use super::*;

/// Behaviors of a module compiled with [`compile_antics`], as a library holds them.
pub(super) fn library_behaviors(source: &str) -> Result<Vec<(u16, Behavior, String)>> {
    let module = compile_antics(source)?;
    Ok(module
        .behaviors
        .iter()
        .map(|(&id, bhav)| {
            (
                id,
                Behavior {
                    format: bhav.format,
                    kind: bhav.kind,
                    args: bhav.args,
                    locals: bhav.locals,
                    revision: bhav.revision,
                    instructions: bhav.instructions.clone(),
                },
                bhav.label.clone(),
            )
        })
        .collect())
}

impl EntryLabel {
    /// The name shown: the label, or (a blank one too) "Interaction" and the menu number,
    /// with "*" before it for a debug entry unless the action carries the entry's stored
    /// name, as the offer to join does (the getter adds the "*" only to an empty name).
    pub(super) fn shown(&self, menu: u32, joins: bool) -> String {
        let name = self
            .label
            .clone()
            .unwrap_or_else(|| format!("Interaction {menu}"));
        if self.debug && !(joins && self.strings) {
            format!("*{name}")
        } else {
            name
        }
    }
}

/// The stack a case runs on. `sims-vm`'s factory runs a new object's Main for its first
/// turn inside the creation, so a Main (or Init) that makes another object of its own kind
/// nests creations until the lot runs out of object IDs (32,767), and the factory has no
/// depth limit of its own. That takes about 0.5 GiB of stack in a release build and 1 GiB
/// in a debug one: the case then fails on the factory's "no unused object ID" rather than
/// aborting the process on a stack overflow. Only the pages used are committed.
pub(super) const CASE_STACK: usize = 2 << 30;

/// Runs `f` on a thread with [`CASE_STACK`] of stack, or on this one if no such thread can
/// be made; the flag says whether it got its own thread. A panic in `f` is the caller's.
pub(super) fn on_case_thread<T: Send>(f: impl FnOnce() -> T + Send) -> (T, bool) {
    let mut f = Some(f);
    let run = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("sims-antics-test-case".to_owned())
            .stack_size(CASE_STACK)
            .spawn_scoped(scope, || (f.take().expect("taken once"))());
        thread.ok().map(|t| match t.join() {
            Ok(v) => v,
            Err(panic) => std::panic::resume_unwind(panic),
        })
    });
    match run {
        Some(v) => (v, true),
        None => ((f.take().expect("the thread did not start"))(), false),
    }
}

/// The longest failure line reported in full; a longer one (a fault nested through
/// thousands of creations) keeps its start and end.
const MAX_LINE: usize = 4000;

pub(super) fn elide(line: String) -> String {
    let chars = line.chars().count();
    if chars <= MAX_LINE {
        return line;
    }
    let keep = MAX_LINE / 2;
    let head: String = line.chars().take(keep).collect();
    let tail: String = line.chars().skip(chars - keep).collect();
    format!(
        "{head} [... {} characters elided ...] {tail}",
        chars - 2 * keep
    )
}

// ---------------------------------------------------------------------------------------
// The program
// ---------------------------------------------------------------------------------------

pub(super) fn compile_source(source: &Source) -> Result<ObjectFile> {
    let slug = source.slug();
    match source {
        Source::Antics { path, pack } => {
            // Refused before the compiler sees it (the v2 loader opens its files
            // nonblocking and checks them again).
            drop(super::open_regular_file(path)?);
            let compiled = sims_antics::v2::compile_v2_object_file(path, pack.as_deref())
                .map_err(|e| e.with_context(path.display()))?;
            let air = sims_antics::v2::expand_v2_to_air(path, pack.as_deref())
                .map_err(|e| e.with_context(path.display()))?;
            Ok(ObjectFile {
                slug,
                bytes: compiled.iff_bytes,
                guid: Some(compiled.guid),
                attr_names: attribute_names(&air),
            })
        }
        Source::Iff { path } => {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut super::open_regular_file(path)?, &mut bytes)
                .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
            Ok(ObjectFile {
                slug,
                bytes,
                guid: None,
                attr_names: BTreeMap::new(),
            })
        }
    }
}

/// The stub files' chunks: global trees and constants, and semi-global ones.
pub(super) fn stub_chunks(stubs: &[Stub]) -> Result<(Vec<ChunkData>, Vec<ChunkData>)> {
    let mut global = Vec::new();
    let mut semi = Vec::new();
    let mut seen = BTreeSet::new();
    for stub in stubs {
        let (origin, text) = match stub {
            Stub::Returns {
                id,
                label,
                args,
                result,
            } => (
                format!("stub {id}"),
                format!("tree {id} \"{label}\" (args: {args}) {{\n    return {result};\n}}\n"),
            ),
            Stub::Source { origin, text } => (origin.clone(), text.clone()),
        };
        let module = compile_antics(&text).map_err(|e| e.with_context(&origin))?;
        for bhav in module.behaviors.values() {
            if !super::stub_range(bhav.id) {
                return Err(Error::new(format!(
                    "{origin}: tree {} is not a global (256 to 4095) or semi-global (8192 and \
                     up) ID; the subject's own file holds 4096 to 8191",
                    bhav.id
                )));
            }
            if !seen.insert((*b"BHAV", bhav.id)) {
                return Err(Error::new(format!(
                    "{origin}: stub tree {} is defined twice",
                    bhav.id
                )));
            }
            let chunk = ChunkData {
                tag: *b"BHAV",
                id: bhav.id,
                flags: IFF_CONVERTED_FLAG,
                label: bhav.label.clone(),
                data: encode_bhav(bhav)?,
            };
            if bhav.id < 4096 {
                global.push(chunk);
            } else {
                semi.push(chunk);
            }
        }
        for bcon in module.constants.values() {
            if !super::stub_range(bcon.id) {
                return Err(Error::new(format!(
                    "{origin}: constants {} are not a global (256 to 4095) or semi-global \
                     (8192 and up) BCON ID",
                    bcon.id
                )));
            }
            if !seen.insert((*b"BCON", bcon.id)) {
                return Err(Error::new(format!(
                    "{origin}: stub constants {} are defined twice",
                    bcon.id
                )));
            }
            let chunk = ChunkData {
                tag: *b"BCON",
                id: bcon.id,
                flags: IFF_CONVERTED_FLAG,
                label: bcon.label.clone(),
                data: encode_bcon(bcon)?,
            };
            if bcon.id < 4096 {
                global.push(chunk);
            } else {
                semi.push(chunk);
            }
        }
    }
    Ok((global, semi))
}

pub(super) fn content_error(e: impl std::fmt::Display) -> Error {
    Error::new(e.to_string())
}
