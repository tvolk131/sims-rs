//! CLI entrypoint for expanding `.antics` v2 sources to `.air` (Antics IR),
//! compiling packs/objects, verifying safety, checking equivalence, and inspecting
//! lifted `.air` behavior trees from `.iff` files and `.far` archives.
//!
//! Usage:
//! - `sims-antics expand <file.antics> [--pack <pack_dir>]`
//! - `sims-antics check [--tests] <pack_dir|file.antics> [--pack <pack_dir>]` (`--tests` also builds
//!   each object's `#[test] fn`s, which a production build only parses)
//! - `sims-antics verify <pack_dir|file.antics> [--pack <pack_dir>]`
//! - `sims-antics equiv <a.antics|a.air> <b.iff> --tree <id> [--pack <pack_dir>] [--ignore-last-result] [--ignore-frame-residue]`
//! - `sims-antics verify-equiv <a.iff> <b.iff> [--tree <id>] [--global <Global.iff>] [--semi-global <semi.iff>] [--my-attributes <n>] [--ignore-scratch-pointer] [--ignore-last-result] [--ignore-frame-residue] [--ignore-fault-last-result] [--ignore-fault-scratch-pointer] [--behavioral] [--param-domain <tree>:<index>=<set>]... [--assume-equiv <id[,id...]>] [--v2-enum-domains <file.antics> [--pack <pack_dir>]] [--all]`
//!   (exit 0 equivalent, 1 different, 2 inconclusive or error). `--behavioral` compares
//!   without node numbers and frame storage (`docs/decisions/20261123-verifier-behavioral-mode.md`).
//!   The domain flags assume parameter values on entry and print every assumption
//!   (`docs/decisions/20261124-verifier-domains-and-speed.md`). `--assume-equiv` assumes
//!   private trees behave the same, `--ignore-fault-last-result` that nothing reads a
//!   faulting path's last result and `--ignore-fault-scratch-pointer` that nothing reads
//!   its scratch-pointer state; each prints an `ASSUME:` line
//!   (`docs/decisions/20261124-verifier-pilot-upgrades.md`,
//!   `docs/decisions/20261124-verifier-round2.md`).
//!   Only files that differ in BHAV bodies alone are compared; DIFFERENT is reported only when both trees, run in
//!   sims-vm from the same world, end differently; EQUIVALENT assumes neither run
//!   exhausts the VM's instruction budget.
//! - `sims-antics lift <file.iff|archive.far> [--entry <name.iff>] [--tree <id>] [--list] [--filter <substr>] [--raw] [--relax-padding] [--no-comments] [--verify-equiv] [--globals <Global.iff|archive.far[!member.iff]>] [--semiglobal <file.iff|archive.far!member.iff>] [--no-catalog]`
//! - `sims-antics build <pack_dir> --out <dir>`
//! - `sims-antics fmt [--check] [--stdout] <path...>` (canonical `.antics` v2 layout)
//! - `sims-antics lint [--deny-warnings] [--allow-raw-registers] [--json] <path...>` (`.antics` lints; raw registers outside `unsafe { }` are errors)
//! - `sims-antics check-corpus [--jobs N] [--deny-warnings|--allow-warnings] <path...>` (`check`,
//!   `fmt --check`, `lint` and `lint --fix --dry-run` on every `.antics` file, each alone, in
//!   parallel in one process; exits 1 when any file fails one)
//! - `sims-antics test [--filter <substr>] [--list] [--json] <file.antics|file.test.toml|dir...>`
//!   (inline `#[test] fn`s and `*.test.toml` cases on a live sims-vm lot, reported as `cargo test`
//!   reports them; `test_command.rs`)
//! - `sims-antics lift --v2 <file.iff|archive.far> [--entry <name.iff>] [--install <dir>] [--behavioral]` (decompile to `.antics` v2;
//!   `--behavioral` checks trees without node numbers and frame storage, like `verify-equiv --behavioral`)
//! - `sims-antics lift --v2 --batch <manifest.tsv|-> [--out-dir <dir>] [--jobs <N>] [--install <dir>] [--globals ...] [--semiglobal ...] [--no-catalog] [--behavioral]`
//!   (batch-decompile multiple entries in one process sharing the install catalog, library analysis, and FAR directories)

use sims_antics::arity_catalog::{
    AritySource, FileArities, FileIdentity, GLOBAL_TREES, KeptBhavs, ResolvedArities,
    SEMI_GLOBAL_TREES, bhav_arities_in_range, vm_kept_bhavs,
};
use sims_antics::ir::BhavChunk;
use sims_antics::{
    LiftOptions, StructuredLiftOutcome, UnsupportedHeaderReason, callee_scope_name, compile_air,
    compile_pack_dir, compile_standalone_pack_dir, compile_v2_object_file, expand_v2_to_air,
    extract_lift_symbols_from_iff,
    lift::{format_bhav_labeled_air_with_context, format_bhav_raw_air, lift_bhav},
    lift_bhav_structured_with_arities, lift_bhav_structured_with_context,
    structured_lift_header_check,
    v2::{ast::ContextSig, is_v2_source},
};
use sims_antics_lift::{
    DecompileV2Options, TreeCheck, decompile::infer_library_contexts, decompile_iff_to_v2_report,
};
use sims_antics_verify::{
    EquivOptions, EquivResult, IffEquivOptions, IffVerdict, LiveOptions, ResourceVerdict,
    check_bhav_equivalent_with_arities, check_iff_equivalent,
    verify::{
        LibraryPrivateCallers, ParamDomain, check_tree_with_callees, extract_bhav_from_iff,
        library_argless_from_iff, library_arities_from_iff, library_private_callers_from_iff,
        library_temp_effects_from_iff, parse_param_domain_arg, single_file_problem,
        v2_enum_param_domains,
    },
    verify_object_safety, verify_pack_safety,
};
use sims_formats::far;
use sims_formats::iff::Iff;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

mod args;
mod arities;
mod batch;
mod batch_command;
mod check_corpus;
mod commands;
mod dispatch;
mod files;
mod inputs;
mod lift;
mod lift_v2;
mod test_command;
#[cfg(test)]
mod tests;
mod verify_equiv;

use args::{
    BUDGET_ASSUMPTION, format_ambiguous_matches, is_iff_entry_name, os_arg_starts_with_dash,
    os_arg_to_str, parse_tree_id, print_usage, resolve_far_entry, sanitize_path_display,
    sanitize_single_line,
};
use arities::{
    detailed_lift_reason, lift_reason, read_override_iff, resolve_lift_arities, short_lift_reason,
};
use batch::{
    BatchItemOutcome, LibInfoCacheKey, MAX_BATCH_MANIFEST_BYTES, PreloadedOverride,
    override_spec_path, parse_batch_manifest, record_protected_input, resolve_batch_output_target,
};
use batch_command::cmd_lift_v2_batch;
use check_corpus::cmd_check_corpus;
use commands::{cmd_expand, cmd_fmt, cmd_lint};
use dispatch::run;
use files::{
    duplicates_note, ensure_real_dir, parse_path_and_optional_pack, read_regular_text_file,
    write_contained_file, write_contained_file_verified, write_stdout_line,
};
use inputs::{
    bhav_matches_filter, open_regular_file_nonblocking, read_bounded_iff_file, read_far_directory,
    read_far_directory_raw, read_far_member, read_regular_file_prefix, resolve_far_entry_exact,
};
use lift::cmd_lift;
#[cfg(test)]
use lift::emit_lifted_bhavs;
use lift_v2::{
    LiftV2Mode, lift_v2, lift_v2_library_info, print_lift_v2_report_summary, summarize_v2_report,
};
use test_command::{check_object_tests, check_pack_tests, cmd_test};
use verify_equiv::cmd_verify_equiv;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
enum CliError {
    Message(String),
    BrokenPipe,
    /// Exit with this status after the subcommand printed its own report.
    Exit(u8),
}

impl From<String> for CliError {
    fn from(msg: String) -> Self {
        Self::Message(msg)
    }
}

struct OutWriter<W: Write> {
    writer: W,
}

impl OutWriter<BufWriter<std::io::StdoutLock<'static>>> {
    fn stdout() -> Self {
        Self {
            writer: BufWriter::new(std::io::stdout().lock()),
        }
    }
}

impl<W: Write> OutWriter<W> {
    #[cfg(test)]
    fn from_writer(writer: W) -> Self {
        Self { writer }
    }

    fn map_io(err: std::io::Error) -> CliError {
        if err.kind() == std::io::ErrorKind::BrokenPipe {
            CliError::BrokenPipe
        } else {
            CliError::Message(format!("failed writing to stdout: {err}"))
        }
    }

    fn write_str(&mut self, s: &str) -> Result<(), CliError> {
        self.writer.write_all(s.as_bytes()).map_err(Self::map_io)
    }

    fn writeln_str(&mut self, s: &str) -> Result<(), CliError> {
        self.writer.write_all(s.as_bytes()).map_err(Self::map_io)?;
        self.writer.write_all(b"\n").map_err(Self::map_io)
    }

    fn flush(&mut self) -> Result<(), CliError> {
        self.writer.flush().map_err(Self::map_io)
    }
}

#[derive(Default)]
struct LiftSummary {
    counterexamples: usize,
    compile_errors: usize,
    inconclusive: usize,
    parse_errors: usize,
}

impl LiftSummary {
    fn into_result(self, broken_pipe: bool) -> Result<(), CliError> {
        if self.counterexamples > 0 || self.compile_errors > 0 {
            let mut msg = format!(
                "verify-equiv failed ({} counterexample(s), {} compile error(s)",
                self.counterexamples, self.compile_errors
            );
            if self.inconclusive > 0 {
                msg.push_str(&format!(", {} inconclusive", self.inconclusive));
            }
            msg.push(')');
            if self.parse_errors > 0 {
                msg.push_str(&format!("; {} BHAV(s) failed to parse", self.parse_errors));
            }
            return Err(CliError::Message(msg));
        }
        if self.parse_errors > 0 {
            return Err(CliError::Message(format!(
                "failed to parse {} BHAV chunk(s)",
                self.parse_errors
            )));
        }
        if self.inconclusive > 0 {
            eprintln!(
                "warning: verify-equiv reported {} inconclusive tree(s)",
                self.inconclusive
            );
        }
        if broken_pipe {
            return Err(CliError::BrokenPipe);
        }
        Ok(())
    }
}

/// Where `lift` looks for callee arities.
#[derive(Default)]
struct ArityOptions {
    no_catalog: bool,
    /// `--install <dir>`: the install whose catalog to use instead of one found above the input.
    install: Option<PathBuf>,
    globals: Option<String>,
    semi_global: Option<String>,
}

#[derive(Clone)]
struct LiftV2LibraryInfo {
    names: BTreeMap<u16, String>,
    temp_effects: BTreeMap<u16, (u8, u8)>,
    contexts: BTreeMap<u16, ContextSig>,
    /// The library trees a call runs the same with any operand bytes
    /// ([`library_argless_from_iff`]), for [`DecompileV2Options::library_argless`].
    argless: BTreeSet<u16>,
    private_callers: LibraryPrivateCallers,
}

#[derive(Debug, Clone)]
struct BatchSpec {
    src: PathBuf,
    entry: Option<String>,
    out_raw: PathBuf,
}

struct PreparedBatchItem {
    src: PathBuf,
    entry: Option<String>,
    parent_canon: PathBuf,
    parent_id: FileIdentity,
    file_name: String,
    est_bytes: u64,
}

struct CachedFarDir {
    identity: Result<FileIdentity, String>,
    file_len: u64,
    header: [u8; 16],
    manifest_off: u32,
    dir_bytes: Vec<u8>,
    entries: Vec<far::Entry>,
}

type CachedInstallCatalog = Result<Arc<Mutex<sims_antics_lift::InstallArityCatalog>>, String>;

struct BatchLiftRuntime<'a> {
    arity_opts: &'a ArityOptions,
    behavioral: bool,
    /// `lift --v2 --overlay`: check each object overlaid on its own file.
    overlay: bool,
    out_root: Option<(PathBuf, FileIdentity)>,
    globals_override: Option<PreloadedOverride>,
    semi_override: Option<PreloadedOverride>,
    explicit_catalog: Option<CachedInstallCatalog>,
    auto_catalogs: Mutex<BTreeMap<PathBuf, CachedInstallCatalog>>,
    far_dirs: Mutex<BTreeMap<PathBuf, Arc<CachedFarDir>>>,
    lib_info_cache: Mutex<BTreeMap<LibInfoCacheKey, Arc<LiftV2LibraryInfo>>>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) | Err(CliError::BrokenPipe) => ExitCode::SUCCESS,
        Err(CliError::Message(msg)) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
        Err(CliError::Exit(code)) => ExitCode::from(code),
    }
}
