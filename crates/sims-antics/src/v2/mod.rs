//! High-level `.antics` v2 authoring language frontend and `.antics -> .air -> .iff`
//! lowering compiler.
//!
//! Architectural split:
//! - **`.air` (Antics IR):** Explicit low-level textual IR (`bcon`, `tree`, `interaction`,
//!   `my.attr[...]`, `stack.attr[...]`, `op 0xNNNN`) handled by `lexer`/`parser`/`ast`/`lower`/
//!   `lift`/`structure_lift`/`verify`.
//! - **`.antics` v2 (this module):** High-level Rust-flavored object authoring language with
//!   `use` imports, `pub fn` helpers, `pub trait T: Object`, objects as `struct Name { fields }`
//!   with `impl Object for Name { consts, hooks }` and `impl Name { members }`, `const`
//!   declarations (`Sound`, `Slot`, overridable `i16`/`bool`), `impl Object`
//!   lifecycle hooks (`init`/`run`/`load`/`reset`/`cleanup`), explicit `&self`/`&mut self`
//!   receivers, `self`/`sim` context safety, `with lock(...)`, `defer { ... }`,
//!   `for _ in 0..N cancel_on_abort { ... }`, and short-circuit boolean expressions, lowering
//!   cleanly to `.air` + IFF metadata.
//!
//! Object `for` loops accept an `else { ... }` block on exhaustion, including when
//! `self.parts()` wraps to its starting part. A `break` in the loop bypasses the block.
//! The block can fall through and cannot access the iteration binding or use `break` or
//! `continue` to target an enclosing loop. Range loops do not accept `else`.
//!
//! `set_to_next(part, dest: stack_obj)` steps the current stack object in place. The caller
//! initializes the cursor when needed. `set_to_next(category, dest: stack_obj)` uses
//! `param[0]` as the category, and `set_to_next(on_tile, dest: stack_obj)` uses mode 8
//! to step through the current object's tile. An explicit `dest:` preserves the destination
//! flag in the operand bytes. `create_object(GUID, dest: stack_obj)` leaves the primitive's
//! result in the cursor. In Sim trees that use these operations, `self` still names the entry
//! object and temporary cursor moves preserve the current value.

pub mod ast;
mod attrs;
mod cursor;
pub mod decompile;
pub mod fmt;
pub mod lexer;
pub mod lint;
pub mod loader;
pub mod lower;
mod mir;
mod opt;
pub mod parser;
mod raw_facts;
mod slot_params;
mod specialize;
pub mod visibility;
mod zero_temp;

pub use decompile::{
    DecompileV2Options, DecompileV2Report, DecompiledTree, TreeCheck, TreeStyle,
    decompile_iff_to_v2, decompile_iff_to_v2_report,
};
pub use fmt::{format_v2_source, is_v2_formatted};
pub use lint::{
    Applicability, AppliedFixPlan, LINT_RULES, LintDiagnostic, LintFix, LintFixOutcome, LintInput,
    LintRule, MAX_FIX_PASSES, Severity, TextEdit, apply_fix_plan, apply_fix_plan_raw,
    apply_verified_fixes, diagnostics_to_json, fix_v2_input, fix_v2_inputs, lint_v2_paths,
    lint_v2_source, lint_v2_sources, pack_dir_of, render_diagnostic, select_non_overlapping_fixes,
};
pub use loader::{PackResolverConfig, ResolvedModule, resolve_v2_file, resolve_v2_source};
pub use lower::{ExpandedV2Object, VariantSpec, lower_resolved_module};
pub use parser::parse_v2_file;

use crate::compile::{
    CompiledObject, CompiledPack, CompiledPackObject, compile_object_from_manifest,
    compile_object_from_manifest_for_check, compile_object_from_manifest_with_symbols, package_far,
};
use crate::error::{Error, Result};
use crate::manifest::PackManifest;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Whether `source` is `.antics` v2 rather than `.air` (Antics IR), which shares the
/// `.antics` extension. Every command that takes either (`check`, `equiv`, `fmt`, `lint`)
/// decides with this.
///
/// The two languages' top-level keywords are disjoint. `.air` starts every item with
/// `tree`, `interaction`, `bcon` or `str`; v2 with `use`, `pub`, `const`, `fn`,
/// `template`, `object`, `enum`, `bitflags` or `extern`, optionally after `#[..]`
/// attributes. So the first keyword past whitespace, comments and attributes decides:
/// anything but an `.air` keyword is v2, which sends a mistyped keyword to the v2 parser
/// and its diagnostics. A file with no keyword at all (empty, or only comments) is not
/// v2.
///
/// The file is read both ways, and `.air` wins when its reading starts with an `.air`
/// keyword. Both skip whitespace, `//` and nested `/* */` comments. `.air` skips a `#` line
/// comment to the end of its line, even one starting `#[`. v2 skips a `#[..]` attribute
/// (to its matching `]`, past strings), and the next keyword may follow on the same line.
#[must_use]
pub fn is_v2_source(source: &str) -> bool {
    let air_word = |w: Option<&str>| matches!(w, Some("tree" | "interaction" | "bcon" | "str"));
    let v2 = first_word(source, true);
    if air_word(first_word(source, false)) {
        // The languages' comment rules can disagree (`.air` comments do not nest, and `#[`
        // starts one): then the file is v2 only if it parses as v2.
        return v2.is_some() && !air_word(v2) && parse_v2_file(source).is_ok();
    }
    v2.is_some()
}

/// The first word of `source` past whitespace, comments and, with `attributes`, v2
/// `#[..]` attributes (without, every `#` starts an `.air` comment line).
fn first_word(source: &str, attributes: bool) -> Option<&str> {
    let bytes = source.as_bytes();
    let mut pos = 0usize;
    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let rest = &bytes[pos..];
        if rest.starts_with(b"//") {
            pos = line_end(bytes, pos);
        } else if rest.starts_with(b"/*") {
            // v2 block comments nest; `.air`'s end at the first `*/`.
            pos = if attributes {
                block_comment_end(bytes, pos)
            } else {
                source[pos + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |n| pos + 2 + n + 2)
            };
        } else if attributes && rest.starts_with(b"#[") {
            match attribute_end(bytes, pos) {
                Some(end) => pos = end,
                // An unclosed `[` is broken v2.
                None => pos = line_end(bytes, pos),
            }
        } else if rest.starts_with(b"#") {
            pos = line_end(bytes, pos);
        } else {
            break;
        }
    }
    let start = pos;
    while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
        pos += 1;
    }
    (start < bytes.len()).then(|| &source[start..pos])
}

/// The offset of the `\n` ending the line `at` is on (or the end of `bytes`).
fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes[at..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |n| at + n)
}

/// One past the `*/` closing the (nested) block comment opening at `at`.
fn block_comment_end(bytes: &[u8], mut at: usize) -> usize {
    let mut depth = 0usize;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"/*") {
            depth += 1;
            at += 2;
        } else if bytes[at..].starts_with(b"*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            at += 1;
        }
    }
    bytes.len()
}

/// One past the `]` closing the `#[` attribute at `at`, skipping nested brackets and string
/// literals; `None` when it never closes.
fn attribute_end(bytes: &[u8], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Expands one `.antics` v2 source file on disk into its lowered `.air` (Antics IR) text.
///
/// If the file contains multiple `object` declarations, their lowered `.air` outputs
/// are separated cleanly by blank lines.
pub fn expand_v2_to_air(file_path: &Path, pack_dir: Option<&Path>) -> Result<String> {
    let resolved = resolve_v2_file(file_path, pack_dir)?;
    let expanded = lower_resolved_module(&resolved)?;
    Ok(expanded
        .into_iter()
        .map(|o| o.air_source)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Expands an in-memory `.antics` v2 source string (with optional virtual/on-disk pack resolver)
/// into lowered [`ExpandedV2Object`]s containing both `.air` text and `ObjectManifest`.
pub fn expand_v2_source_to_objects(
    source_name: &str,
    source: &str,
    config: &PackResolverConfig,
) -> Result<Vec<ExpandedV2Object>> {
    let resolved = resolve_v2_source(source_name, source, config)?;
    lower_resolved_module(&resolved)
}

/// Compiles one in-memory `.antics` v2 source string (containing a single `object`)
/// through `.antics -> .air -> .iff` into a [`CompiledObject`].
pub fn compile_v2_source(
    source_name: &str,
    source: &str,
    config: &PackResolverConfig,
) -> Result<CompiledObject> {
    let mut expanded = expand_v2_source_to_objects(source_name, source, config)?;
    if expanded.len() != 1 {
        return Err(Error::new(format!(
            "'{source_name}' declares {} objects; compile_v2_source expects exactly 1",
            expanded.len()
        )));
    }
    let obj = expanded.remove(0);
    compile_expanded_v2_object(obj)
}

/// Compiles one `.antics` v2 object file on disk through `.antics -> .air -> .iff`
/// into a [`CompiledObject`].
pub fn compile_v2_object_file(file_path: &Path, pack_dir: Option<&Path>) -> Result<CompiledObject> {
    compile_v2_object_file_with_private(file_path, pack_dir).map(|(compiled, _)| compiled)
}

/// [`compile_v2_object_file`], with the IDs of its trees no other object may run by name
/// ([`ExpandedV2Object::private_trees`]).
pub(crate) fn compile_v2_object_file_with_private(
    file_path: &Path,
    pack_dir: Option<&Path>,
) -> Result<(CompiledObject, BTreeSet<u16>)> {
    let resolved = resolve_v2_file(file_path, pack_dir)?;
    let mut expanded = lower_resolved_module(&resolved)?;
    if expanded.len() != 1 {
        return Err(Error::new(format!(
            "{} declares {} objects; compile_v2_object_file expects exactly 1",
            file_path.display(),
            expanded.len()
        )));
    }
    let expanded = expanded.remove(0);
    let private = expanded.private_trees.clone();
    Ok((compile_expanded_v2_object(expanded)?, private))
}

thread_local! {
    static AMBIENT_PARAMS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII scope in which the v2 lowering accepts ambient `param[N]` outside `raw { }` on this
/// thread. Only the lifter opens one, for its intermediate builds, whose text names argument
/// words `param[N]` until its last pass names them; everything it emits is built without one.
pub(crate) struct AmbientParamsGuard {
    previous: bool,
}

impl AmbientParamsGuard {
    pub(crate) fn set(allowed: bool) -> Self {
        Self {
            previous: AMBIENT_PARAMS.with(|a| a.replace(allowed)),
        }
    }
}

impl Drop for AmbientParamsGuard {
    fn drop(&mut self) {
        AMBIENT_PARAMS.with(|a| a.set(self.previous));
    }
}

/// Whether ambient `param[N]` is accepted outside `raw { }` ([`AmbientParamsGuard`]).
pub(crate) fn ambient_params_allowed() -> bool {
    AMBIENT_PARAMS.with(std::cell::Cell::get)
}

thread_local! {
    static LIFT_SYNTAX: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII scope in which this thread accepts the tree signature forms the lifter writes until
/// its last passes declare each tree's contexts: `context = inherit`, a tree's by-value `sim:
/// Sim`, `#[param(N)] let` and the unchecked ambient access of a signature that declares no
/// context (`explicit_contexts`). v3.0 refuses every one of them in a user's file; only the
/// lifter opens the scope, and its final build runs without it.
pub(crate) struct LiftSyntaxGuard {
    previous: bool,
}

impl LiftSyntaxGuard {
    pub(crate) fn set(allowed: bool) -> Self {
        Self {
            previous: LIFT_SYNTAX.with(|a| a.replace(allowed)),
        }
    }
}

impl Drop for LiftSyntaxGuard {
    fn drop(&mut self) {
        LIFT_SYNTAX.with(|a| a.set(self.previous));
    }
}

/// A scope in which this thread accepts the lifter's intermediate tree signature forms
/// ([`LiftSyntaxGuard`]): for the tests of the lift's passes and of the lints they run.
/// Never for a user build.
#[doc(hidden)]
#[must_use = "the lift's forms parse only while the scope is held"]
pub fn lift_syntax_scope() -> impl Drop {
    LiftSyntaxGuard::set(true)
}

/// Whether the lifter's intermediate forms parse on this thread ([`LiftSyntaxGuard`]).
pub(crate) fn lift_syntax_allowed() -> bool {
    LIFT_SYNTAX.with(std::cell::Cell::get)
}

thread_local! {
    static OVERLAY_LOWERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII scope in which this thread lowers objects for an asset overlay
/// ([`crate::overlay`]): an object with no `init` hook (and nothing its generated init would
/// write but zero defaults) and no `run` hook gets no generated `Init`/`Main` tree, and its
/// definitions name none (0), because an overlay keeps the base definitions' entry points.
/// `build --overlay` and `lift --v2 --overlay` open one; nothing else does.
pub(crate) struct OverlayLoweringGuard {
    previous: bool,
}

impl OverlayLoweringGuard {
    pub(crate) fn set(overlay: bool) -> Self {
        Self {
            previous: OVERLAY_LOWERING.with(|a| a.replace(overlay)),
        }
    }
}

impl Drop for OverlayLoweringGuard {
    fn drop(&mut self) {
        OVERLAY_LOWERING.with(|a| a.set(self.previous));
    }
}

/// Whether this thread lowers for an asset overlay ([`OverlayLoweringGuard`]).
pub(crate) fn overlay_lowering() -> bool {
    OVERLAY_LOWERING.with(std::cell::Cell::get)
}

/// The parse and lowering modes of a thread ([`thread_modes`]): `(lift syntax, ambient
/// params, overlay lowering)`.
pub(crate) type ThreadModes = (bool, bool, bool);

/// The parse and lowering modes of this thread, which [`crate::deep_stack::run`] carries to the
/// thread it runs on.
pub(crate) fn thread_modes() -> ThreadModes {
    (
        lift_syntax_allowed(),
        ambient_params_allowed(),
        overlay_lowering(),
    )
}

/// Sets this thread's parse and lowering modes ([`thread_modes`]).
pub(crate) fn set_thread_modes((lift, ambient, overlay): ThreadModes) {
    LIFT_SYNTAX.with(|a| a.set(lift));
    AMBIENT_PARAMS.with(|a| a.set(ambient));
    OVERLAY_LOWERING.with(|a| a.set(overlay));
}

thread_local! {
    static TRIAL_BUDGET: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static TRIAL_EXHAUSTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII scope that enforces a per-thread compile budget across every v2 compile path
/// (decompiler, locals census, and linter byte checks) during a `try_drop_callee_inherit` trial.
pub(crate) struct TrialBudgetGuard {
    active: bool,
}

impl TrialBudgetGuard {
    pub(crate) fn start(budget: usize) -> Self {
        TRIAL_BUDGET.with(|b| b.set(Some(budget)));
        TRIAL_EXHAUSTED.with(|e| e.set(false));
        Self { active: true }
    }

    pub(crate) fn finish(mut self) -> (usize, bool) {
        self.active = false;
        let remaining = TRIAL_BUDGET.with(|b| b.replace(None).unwrap_or(0));
        let exhausted = TRIAL_EXHAUSTED.with(|e| e.replace(false));
        (remaining, exhausted)
    }
}

impl Drop for TrialBudgetGuard {
    fn drop(&mut self) {
        if self.active {
            TRIAL_BUDGET.with(|b| b.set(None));
            TRIAL_EXHAUSTED.with(|e| e.set(false));
        }
    }
}

/// Whether the active trial budget on this thread has been exhausted.
pub(crate) fn trial_exhausted() -> bool {
    TRIAL_EXHAUSTED.with(std::cell::Cell::get)
}

/// Charges one compile against the active trial budget on this thread, returning `false`
/// (and setting [`trial_exhausted`]) if the budget is already zero. Outside a trial, returns `true`.
pub(crate) fn take_trial_build() -> bool {
    TRIAL_BUDGET.with(|b| match b.get() {
        None => true,
        Some(0) => {
            TRIAL_EXHAUSTED.with(|e| e.set(true));
            false
        }
        Some(n) => {
            b.set(Some(n - 1));
            true
        }
    })
}

/// Compiles an already-expanded [`ExpandedV2Object`] through the `.air` compiler and IFF encoder.
pub fn compile_expanded_v2_object(expanded: ExpandedV2Object) -> Result<CompiledObject> {
    compile_expanded_v2_object_inner(expanded, true)
}

/// Like [`compile_expanded_v2_object`], skipping WAV PCM synthesis for internal trial/lint checks.
pub(crate) fn compile_expanded_v2_object_for_check(
    expanded: ExpandedV2Object,
) -> Result<CompiledObject> {
    compile_expanded_v2_object_inner(expanded, false)
}

/// Like [`compile_expanded_v2_object_for_check`], also returning `.air` symbols, module tree IDs,
/// and sibling calls for incremental single-tree recompilation.
pub(crate) fn compile_expanded_v2_object_with_symbols(
    expanded: ExpandedV2Object,
) -> Result<(
    CompiledObject,
    crate::lower::ModuleSymbols,
    BTreeSet<u16>,
    Vec<crate::lower::SiblingCall>,
)> {
    let air_label = format!("{}.air", expanded.slug);
    let objd_id = expanded.manifest.objd_id;
    let ctss_id = expanded.manifest.ctss_id;
    let (mut compiled, symbols, module_trees, sibling_calls) =
        compile_object_from_manifest_with_symbols(
            expanded.manifest,
            &[(&air_label, &expanded.air_source)],
        )?;
    if !expanded.variants.is_empty() {
        compiled.iff_bytes =
            append_variants(&compiled.iff_bytes, objd_id, ctss_id, &expanded.variants)?;
    }
    if !expanded.shared_sound_names.is_empty() {
        compiled.iff_bytes =
            rename_shared_sounds(&compiled.iff_bytes, &expanded.shared_sound_names)?;
        for (_, placeholder, _) in &expanded.shared_sound_names {
            compiled.sounds_wav.remove(placeholder);
        }
    }
    Ok((compiled, symbols, module_trees, sibling_calls))
}

fn compile_expanded_v2_object_inner(
    expanded: ExpandedV2Object,
    synthesize_wavs: bool,
) -> Result<CompiledObject> {
    let air_label = format!("{}.air", expanded.slug);
    let objd_id = expanded.manifest.objd_id;
    let ctss_id = expanded.manifest.ctss_id;
    let mut compiled = if synthesize_wavs {
        compile_object_from_manifest(expanded.manifest, &[(&air_label, &expanded.air_source)])?
    } else {
        compile_object_from_manifest_for_check(
            expanded.manifest,
            &[(&air_label, &expanded.air_source)],
        )?
    };
    if !expanded.variants.is_empty() {
        compiled.iff_bytes =
            append_variants(&compiled.iff_bytes, objd_id, ctss_id, &expanded.variants)?;
    }
    if !expanded.shared_sound_names.is_empty() {
        compiled.iff_bytes =
            rename_shared_sounds(&compiled.iff_bytes, &expanded.shared_sound_names)?;
        for (_, placeholder, _) in &expanded.shared_sound_names {
            compiled.sounds_wav.remove(placeholder);
        }
    }
    Ok(compiled)
}

/// Gives each listed FWAV chunk (`(id, placeholder, name)`) its shared sound name and label
/// back. The compiler rejects repeated sound names, so the manifest carried placeholders.
fn rename_shared_sounds(iff_bytes: &[u8], renames: &[(u16, String, String)]) -> Result<Vec<u8>> {
    use crate::encode::{encode_fwav, encode_iff_with_rsmp};
    use crate::ir::FwavChunk;
    use sims_formats::iff::{ChunkData, Iff};

    let iff = Iff::parse(iff_bytes.to_vec())
        .map_err(|e| Error::new(format!("re-reading compiled IFF for sound names: {e}")))?;
    let mut chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    for (id, placeholder, name) in renames {
        let chunk = chunks
            .iter_mut()
            .find(|c| &c.tag == b"FWAV" && c.id == *id && c.label == *placeholder)
            .ok_or_else(|| Error::new(format!("compiled IFF has no FWAV #{id} '{placeholder}'")))?;
        chunk.label = name.clone();
        chunk.data = encode_fwav(&FwavChunk {
            id: *id,
            label: name.clone(),
            sound_name: name.clone(),
        })?;
    }
    encode_iff_with_rsmp(&chunks)
}

/// OBJD words a catalog variant replaces (word index into the chunk, version words included).
const OBJD_MAIN_ID: usize = 5;
const OBJD_GUID_LO: usize = 14;
const OBJD_GUID_HI: usize = 15;
const OBJD_PRICE: usize = 18;
const OBJD_CATALOG_STRINGS_ID: usize = 41;
const OBJD_INIT_ID: usize = 43;

/// Appends one OBJD + OBJf + CTSS per catalog variant to a compiled single-tile IFF. Each is
/// the primary's chunk with the variant's words replaced, so every other definition word (and
/// the whole BHAV/BCON/STR#/TTAB/SLOT/graphics pool) is shared. Ids follow the primary's.
fn append_variants(
    iff_bytes: &[u8],
    objd_id: u16,
    ctss_id: u16,
    variants: &[VariantSpec],
) -> Result<Vec<u8>> {
    use crate::encode::{encode_iff_with_rsmp, encode_string_table};
    use crate::ir::{StringEntry, StringFormat, StringTableChunk};
    use sims_formats::iff::{ChunkData, Iff};

    let iff = Iff::parse(iff_bytes.to_vec())
        .map_err(|e| Error::new(format!("re-reading compiled IFF for variants: {e}")))?;
    let mut chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    let find = |chunks: &[ChunkData], tag: &[u8; 4], id: u16| {
        chunks.iter().position(|c| &c.tag == tag && c.id == id)
    };
    let objd_pos = find(&chunks, b"OBJD", objd_id)
        .ok_or_else(|| Error::new("compiled IFF has no primary OBJD"))?;
    let objf_pos = find(&chunks, b"OBJf", objd_id)
        .ok_or_else(|| Error::new("compiled IFF has no primary OBJf"))?;
    let ctss_pos = find(&chunks, b"CTSS", ctss_id)
        .ok_or_else(|| Error::new("compiled IFF has no primary CTSS"))?;
    let objd = chunks[objd_pos].clone();
    let objf = chunks[objf_pos].clone();
    let ctss_flags = chunks[ctss_pos].flags;
    if objd.data.len() < 2 * (OBJD_INIT_ID + 1) {
        return Err(Error::new("primary OBJD is too short for catalog variants"));
    }
    if objf.data.len() < 16 + 2 * 4 {
        return Err(Error::new("primary OBJf has fewer than 2 entries"));
    }

    let mut defs = Vec::new();
    let mut strings = Vec::new();
    for (k, v) in variants.iter().enumerate() {
        let offset = u16::try_from(k + 1).map_err(|_| Error::new("too many variants"))?;
        let (Some(vid), Some(vctss)) = (objd_id.checked_add(offset), ctss_id.checked_add(offset))
        else {
            return Err(Error::new(format!(
                "variant '{}' runs past the last OBJD/CTSS id",
                v.name
            )));
        };
        for (tag, id) in [(b"OBJD", vid), (b"OBJf", vid), (b"CTSS", vctss)] {
            if find(&chunks, tag, id).is_some() {
                return Err(Error::new(format!(
                    "variant '{}' needs {} id {id}, which the object already uses",
                    v.name,
                    String::from_utf8_lossy(tag)
                )));
            }
        }
        let mut def = objd.data.clone();
        let mut put = |word: usize, value: u16| {
            def[2 * word..2 * word + 2].copy_from_slice(&value.to_le_bytes());
        };
        put(OBJD_GUID_LO, (v.guid & 0xFFFF) as u16);
        put(OBJD_GUID_HI, (v.guid >> 16) as u16);
        put(OBJD_PRICE, v.price);
        put(OBJD_CATALOG_STRINGS_ID, vctss);
        put(OBJD_INIT_ID, v.init_id);
        put(OBJD_MAIN_ID, v.main_id);
        defs.push(ChunkData {
            tag: *b"OBJD",
            id: vid,
            flags: objd.flags,
            label: v.name.clone(),
            data: def,
        });
        let mut funcs = objf.data.clone();
        funcs[18..20].copy_from_slice(&v.init_id.to_le_bytes());
        funcs[22..24].copy_from_slice(&v.main_id.to_le_bytes());
        defs.push(ChunkData {
            tag: *b"OBJf",
            id: vid,
            flags: objf.flags,
            label: format!("{} Functions", v.name),
            data: funcs,
        });
        let table = StringTableChunk::new(
            *b"CTSS",
            vctss,
            format!("{} Catalog", v.name),
            StringFormat::Localized,
            vec![
                StringEntry::english(&v.name),
                StringEntry::english(&v.description),
            ],
        );
        strings.push(ChunkData {
            tag: *b"CTSS",
            id: vctss,
            flags: ctss_flags,
            label: table.label.clone(),
            data: encode_string_table(&table)?,
        });
    }
    // Definitions go right after the primary's OBJf, catalog strings after its CTSS.
    let (first, second) = if objf_pos < ctss_pos {
        ((objf_pos, defs), (ctss_pos, strings))
    } else {
        ((ctss_pos, strings), (objf_pos, defs))
    };
    chunks.splice(second.0 + 1..second.0 + 1, second.1);
    chunks.splice(first.0 + 1..first.0 + 1, first.1);
    encode_iff_with_rsmp(&chunks)
}

/// Every GUID an IFF's OBJD chunks define (primary, tiles, and catalog variants).
fn iff_objd_guids(iff_bytes: &[u8]) -> Result<Vec<u32>> {
    use sims_formats::iff::Iff;
    let iff = Iff::parse(iff_bytes.to_vec())
        .map_err(|e| Error::new(format!("re-reading compiled IFF: {e}")))?;
    Ok(iff
        .chunks
        .iter()
        .filter(|c| &c.tag == b"OBJD")
        .filter_map(|c| {
            let d = iff.data(c);
            let word = |w: usize| {
                d.get(2 * w..2 * w + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
            };
            Some(u32::from(word(OBJD_GUID_LO)?) | (u32::from(word(OBJD_GUID_HI)?) << 16))
        })
        .collect())
}

/// Compiles a `.antics` v2 pack directory containing `pack.toml` and v2 object `.antics` files
/// (`objects/<slug>.antics` or `objects/<slug>/object.antics`) into a [`CompiledPack`].
pub fn compile_v2_pack_dir(dir: &Path) -> Result<CompiledPack> {
    let root_meta = std::fs::symlink_metadata(dir)
        .map_err(|e| Error::new(format!("failed to access {}: {e}", dir.display())))?;
    if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
        return Err(Error::new(format!(
            "pack directory {} must be a real directory, not a symlink",
            dir.display()
        )));
    }
    let root_canon = std::fs::canonicalize(dir)
        .map_err(|e| Error::new(format!("failed to resolve {}: {e}", dir.display())))?;
    let pack_toml_path = root_canon.join("pack.toml");
    let pack_toml = loader::read_regular_file_checked(&pack_toml_path, &root_canon)?;
    let manifest =
        PackManifest::parse(&pack_toml).map_err(|e| e.with_context(pack_toml_path.display()))?;

    let mut objects = Vec::with_capacity(manifest.objects.len());
    let mut seen_guids = BTreeMap::new();
    let mut seen_iff_lower = BTreeSet::new();
    let mut sounds_wav: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_sound_lower: BTreeMap<String, String> = BTreeMap::new();
    let mut private_trees: Vec<BTreeSet<u16>> = Vec::with_capacity(manifest.objects.len());

    for slug in &manifest.objects {
        let iff_name = format!("{}.iff", slug.replace('-', "_"));
        if !seen_iff_lower.insert(iff_name.to_ascii_lowercase()) {
            return Err(Error::new(format!(
                "object slug '{slug}' produces colliding IFF filename '{iff_name}'"
            )));
        }
        let v2_path = resolve_v2_object_path_in_pack(&root_canon, slug)?.ok_or_else(|| {
            Error::new(format!(
                "v2 object '{slug}' not found (expected objects/{slug}.antics or objects/{slug}/object.antics)"
            ))
        })?;
        let (compiled, private) = compile_v2_object_file_with_private(&v2_path, Some(&root_canon))
            .map_err(|e| e.with_context(format!("object '{slug}'")))?;
        private_trees.push(private);

        let mut guids: BTreeSet<u32> = iff_objd_guids(&compiled.iff_bytes)?.into_iter().collect();
        guids.insert(compiled.guid);
        guids.extend(compiled.tile_guids.iter().copied());
        for guid in guids {
            if let Some(prev_slug) = seen_guids.insert(guid, slug.clone()) {
                return Err(Error::new(format!(
                    "duplicate GUID {guid:#010x} between objects '{prev_slug}' and '{slug}'"
                )));
            }
        }
        for (sound_name, wav_bytes) in &compiled.sounds_wav {
            let lower = sound_name.to_ascii_lowercase();
            if let Some(prev_name) = seen_sound_lower.get(&lower)
                && prev_name != sound_name
            {
                return Err(Error::new(format!(
                    "case-colliding sound names '{prev_name}' and '{sound_name}' in '{slug}'"
                )));
            }
            seen_sound_lower.insert(lower, sound_name.clone());
            if let Some(existing) = sounds_wav.get(sound_name) {
                if existing != wav_bytes {
                    return Err(Error::new(format!(
                        "conflicting synthesized audio for sound name '{sound_name}' in '{slug}'"
                    )));
                }
            } else {
                sounds_wav.insert(sound_name.clone(), wav_bytes.clone());
            }
        }
        objects.push(CompiledPackObject {
            slug: slug.clone(),
            iff_name,
            object: compiled,
        });
    }

    visibility::check_pack_visibility(
        &objects
            .iter()
            .zip(&private_trees)
            .map(|(o, private)| visibility::PackObject {
                slug: &o.slug,
                iff_bytes: &o.object.iff_bytes,
                private,
            })
            .collect::<Vec<_>>(),
    )?;

    let far_members: Vec<(&str, &[u8])> = objects
        .iter()
        .map(|o| (o.iff_name.as_str(), o.object.iff_bytes.as_slice()))
        .collect();
    let far_bytes = package_far(&far_members)?;

    Ok(CompiledPack {
        name: manifest.name,
        version: manifest.version,
        archive_name: manifest.archive,
        objects,
        far_bytes,
        sounds_wav,
    })
}

/// Resolves a v2 object `.antics` source file for `slug` inside `root_canon` without following symlinks.
/// Checks `objects/<slug>.antics` and `objects/<slug>/object.antics`.
pub(crate) fn resolve_v2_object_path_in_pack(
    root_canon: &Path,
    slug: &str,
) -> Result<Option<PathBuf>> {
    let objects_dir = root_canon.join("objects");
    if let Ok(ometa) = std::fs::symlink_metadata(&objects_dir) {
        if ometa.file_type().is_symlink() || !ometa.file_type().is_dir() {
            return Err(Error::new(format!(
                "objects directory {} must be a real directory",
                objects_dir.display()
            )));
        }
    } else {
        return Ok(None);
    }

    let flat = objects_dir.join(format!("{slug}.antics"));
    if let Ok(meta) = std::fs::symlink_metadata(&flat) {
        if meta.file_type().is_symlink() {
            return Err(Error::new(format!(
                "refusing to follow symlink {}",
                flat.display()
            )));
        }
        if meta.file_type().is_file() {
            let canon = std::fs::canonicalize(&flat)
                .map_err(|e| Error::new(format!("failed to resolve {}: {e}", flat.display())))?;
            if !canon.starts_with(root_canon) {
                return Err(Error::new(format!(
                    "object file {} escapes pack root",
                    canon.display()
                )));
            }
            return Ok(Some(canon));
        }
    }

    let sub_dir = objects_dir.join(slug);
    if let Ok(dmeta) = std::fs::symlink_metadata(&sub_dir) {
        if dmeta.file_type().is_symlink() {
            return Err(Error::new(format!(
                "refusing to follow symlink {}",
                sub_dir.display()
            )));
        }
        if dmeta.file_type().is_dir() {
            let nested = sub_dir.join("object.antics");
            if let Ok(fmeta) = std::fs::symlink_metadata(&nested) {
                if fmeta.file_type().is_symlink() {
                    return Err(Error::new(format!(
                        "refusing to follow symlink {}",
                        nested.display()
                    )));
                }
                if fmeta.file_type().is_file() {
                    let canon = std::fs::canonicalize(&nested).map_err(|e| {
                        Error::new(format!("failed to resolve {}: {e}", nested.display()))
                    })?;
                    if !canon.starts_with(root_canon) {
                        return Err(Error::new(format!(
                            "object file {} escapes pack root",
                            canon.display()
                        )));
                    }
                    return Ok(Some(canon));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::is_v2_source;

    #[test]
    fn v2_detection_reads_past_consts_comments_and_attributes() {
        for source in [
            "use std::globals::*;\nobject \"A\" {}",
            "const HOUR = 0;\nconst B = 1;\nconst C = 2;\nobject \"A\" {}",
            "// a header\n/* nested /* block */ comment */\nconst X = 1;",
            "pub const X = 1;",
            "extern mod globals { #[id(256)] fn f(); }",
            "#[inline]\nfn helper() {}",
            "#[bhav(id = 4096, label = \"a ] b\")] #[inline] fn f() {}",
            "#[a]\n#[b(c = [1, 2])]\nobject \"A\" {}",
            "enum Mode { A, B }",
            "bitflags F { a = 1 }",
            "template T {}",
            // A mistyped keyword goes to the v2 parser and its diagnostic.
            "objekt \"A\" {}",
            // A nested v2 comment hiding a line `.air` would read as a tree.
            "/* a /* b */\ntree x\n*/\n#[derive(Default)]\nstruct A {}\nimpl Object for A { const NAME: &str = \"A\"; const GUID: u32 = 1; }",
        ] {
            assert!(is_v2_source(source), "{source:?} is v2");
        }
    }

    #[test]
    fn air_detection_by_its_four_keywords() {
        for source in [
            "tree 4096 \"main\" { return true; }",
            "interaction 4097 \"x\" { return true; }",
            "bcon 4096 \"T\" { a = 1; }",
            "str 300 \"s\" { \"a\" }",
            "# an .air comment\n// another\n/* and a block */\ntree 4096 \"main\" {}",
            // `.air` reads `#[` as a comment line too; the keyword after it decides.
            "#[not an attribute\ntree 4096 \"main\" {}",
            "#[x]\nbcon 4096 \"T\" {}",
            // A `#[..]` line `.air` reads as a comment, whatever follows on it.
            "#[tag] generated source\ntree 4096 \"T\" { return true; }",
            // `.air` block comments do not nest: the first `*/` ends this one.
            "/* an opening marker /* is text */\ntree 4096 \"T\" { return true; }\n# */ generated",
            // `.air` reads a v2 comment's line as a tree; v2 does not parse it.
            "/* a /* b */\ntree 4096 \"T\" { return true; }\n*/",
        ] {
            assert!(!is_v2_source(source), "{source:?} is .air");
        }
    }

    #[test]
    fn a_file_with_no_keyword_is_not_v2() {
        for source in [
            "",
            "  \n",
            "// only a comment\n",
            "/* unclosed",
            "# air comment",
        ] {
            assert!(!is_v2_source(source), "{source:?}");
        }
    }
}
