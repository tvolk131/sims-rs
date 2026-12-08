//! Argument and path helpers: OS argument checks, usage text, tree ids, display sanitizing and FAR entry lookup.

use super::*;

pub(super) fn os_arg_to_str<'a>(arg: &'a OsStr, context: &str) -> Result<&'a str, CliError> {
    arg.to_str()
        .ok_or_else(|| CliError::Message(format!("{context} contains invalid UTF-8")))
}

pub(super) fn os_arg_starts_with_dash(arg: &OsStr) -> bool {
    arg.as_encoded_bytes().starts_with(b"-")
}

/// The model assumption every EQUIVALENT verdict carries: the checkers compare what the
/// trees do, not how many instructions they take, and `sims-vm` faults a run that
/// exceeds its per-tick instruction budget (`interpreter.rs:494`).
pub(super) const BUDGET_ASSUMPTION: &str =
    ", assuming neither run exhausts the VM instruction budget";

pub(super) fn print_usage() {
    eprintln!(
        "Usage:\n  \
         sims-antics expand <file.antics> [--pack <pack_dir>]\n  \
         sims-antics check [--tests] <pack_dir|file.antics> [--pack <pack_dir>]   (--tests also builds each object's #[test] fns, without running them)\n  \
         sims-antics verify <pack_dir|file.antics> [--pack <pack_dir>]\n  \
         sims-antics equiv <a.antics|a.air> <b.iff> --tree <id> [--pack <pack_dir>] [--ignore-last-result] [--ignore-frame-residue]\n  \
         sims-antics verify-equiv <a.iff> <b.iff> [--tree <id>] [--global <Global.iff>] [--semi-global <semi.iff>] [--my-attributes <n>] [--ignore-scratch-pointer] [--ignore-last-result] [--ignore-frame-residue] [--ignore-fault-last-result] [--ignore-fault-scratch-pointer] [--behavioral] [--param-domain <tree>:<index>=<set>]... [--assume-equiv <id[,id...]>] [--v2-enum-domains <file.antics> [--pack <pack_dir>]] [--all]   (exit 0 equivalent, 1 different, 2 inconclusive)\n    \
             (files must differ in BHAV bodies alone; DIFFERENT needs a sims-vm replay that ends differently;\n    \
              EQUIVALENT assumes neither run exhausts the VM instruction budget; the same holds for equiv;\n    \
              a tree is EQUIVALENT only if every tree it may run is the same bytes or proven equivalent too;\n    \
              --ignore-last-result and --ignore-frame-residue relax the named tree only: the trees it may run are\n    \
              proven with both observed, since a primitive may run one as an object use whose return records them;\n    \
              only private trees, 4096 to 8191, are run from an object's file: --global and --semi-global\n    \
              name the libraries calls to 256-4095 and 8192 and up run; they are trusted to be the game's,\n    \
              and two that disagree on a tree are refused;\n    \
              --my-attributes is the attribute count of whatever runs as me, which call_as may make another\n    \
              object than the one whose file holds the tree: give the smallest count of anything that runs it;\n    \
              --behavioral ignores node numbers and frame storage (implies --ignore-frame-residue) and holds\n    \
              only for runs that start and end under one build, see docs/decisions/20261123-verifier-behavioral-mode.md;\n    \
              --param-domain assumes param[<index>] of <tree> is in <set> (1,4,9 or 0..=3) on entry, and\n    \
              --v2-enum-domains assumes it for every enum-typed parameter of the file's trees: EQUIVALENT then\n    \
              holds only for such runs; every assumption is printed, with how the files' own calls stand against it;\n    \
              --assume-equiv assumes the listed private trees behave the same (unless shown to differ), and\n    \
              --ignore-fault-last-result that nothing reads the last result a faulting path leaves, and\n    \
              --ignore-fault-scratch-pointer that nothing reads the scratch-pointer state it leaves: each is\n    \
              printed as an ASSUME line; an INCONCLUSIVE run names the trees it is EQUIVALENT modulo)\n  \
         sims-antics lift <file.iff|archive.far> [--entry <name.iff>] [--tree <id>] [--list] [--filter <substr>] [--raw] [--relax-padding] [--no-comments] [--verify-equiv] [--globals <Global.iff|archive.far[!member.iff]>] [--semiglobal <file.iff|archive.far!member.iff>] [--no-catalog]   (lifts to .air Antics IR)\n  \
         sims-antics lift --v2 <file.iff|archive.far> [--entry <name.iff>] [--install <dir>] [--globals ...] [--semiglobal ...] [--no-catalog] [--behavioral] [--overlay]   (decompiles an object to checked .antics v2;\n              --overlay checks each build overlaid on the input file's assets (definitions, texts, slots, art, sounds),\n              so the verdicts hold for `build <file.antics> --overlay <input> --out <file.iff>`; the source header says so;\n              --behavioral checks each tree like verify-equiv --behavioral: node numbers and frame storage are not compared,\n              so proofs hold only for runs that start and end under one build; the source header says so)\n  \
         sims-antics lift --v2 --batch <manifest.tsv|-> [--out-dir <dir>] [--jobs <N>] [--install <dir>] [--globals ...] [--semiglobal ...] [--no-catalog] [--behavioral] [--overlay]   (batch-decompiles TSV manifest lines `<src>\\t<out>` or `<src>\\t<entry>\\t<out>` in one process,\n              sharing one install catalog, library analysis cache, and FAR directory cache across worker threads)\n  \
         sims-antics build <pack_dir> --out <dir>\n  \
         sims-antics build <file.antics> --overlay <file.iff|archive.far!member.iff> --out <file.iff>   (the object inside the base file's asset envelope:\n              its private trees, constant tables, interaction and callback tables and semi-global link from the source, everything else from the base)\n  \
         sims-antics fmt [--check] [--stdout] <file.antics|dir...>   (canonical .antics v2 layout; --check exits 1 if any file would change)\n  \
         sims-antics lint [--fix [--dry-run] [--cursor-handles]] [--deny-warnings] [--allow-raw-registers] [--json] <file.antics|dir...>   (.antics v2 lints; --fix applies verified machine-applicable fixes and formats modified files; --dry-run exits 1 if any file would change; --cursor-handles then writes the cursor's reads with handles (`let o: Object`, `#[stack_obj]` parameters) where the files build the same bytes; exits 1 on an error, or on any remaining finding with --deny-warnings; a raw register, frame word or index named outside `unsafe {{ }}` / `raw {{ }}` is an error, and --allow-raw-registers makes it a warning)\n  \
         sims-antics check-corpus [--jobs N] [--deny-warnings|--allow-warnings] <dir|file.antics...>   (check, fmt --check, lint and lint --fix --dry-run on each .antics file alone,
              in parallel in one process; lint warnings are counted, and fail the run with --deny-warnings; exits 1 when any file fails a check)
  \
         sims-antics test [--filter <substr>|--filter=<substr>] [--list] [--json] <file.antics|file.test.toml|dir...>   (runs objects' inline #[test] fns and *.test.toml cases\n              on a live sims-vm lot, reported as `cargo test` reports them; a directory is walked for both, skipping .antics modules\n              that declare no object; --filter runs only the tests whose `file::name` contains the substring (--filter=<substr> for one starting with '-'); --list lists them\n              without building or running them; exits 1 when a test fails or a file cannot be read, built or run, else 0,\n              also when no test is selected)\n\
         lift arities: inside an install, global and semi-global callee arities come from its catalog;\n  \
         --globals/--semiglobal replace one range; --no-catalog disables catalog lookup (private arities\n  \
         from the file only). Equivalent is relative to the arities shown in the `// arity sources:` header.\n  \
         Assumes the install is not modified during a run; supported hosts are macOS and Linux (x86_64/aarch64)."
    );
}

pub(super) fn parse_tree_id(val: &str) -> Result<u16, String> {
    if let Some(hex) = val.strip_prefix("0x").or_else(|| val.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16)
    } else {
        val.parse::<u16>()
    }
    .map_err(|_| format!("invalid --tree ID '{val}'"))
}

pub(super) fn sanitize_single_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).as_bytes() {
                    let _ = write!(out, "\\x{b:02x}");
                }
            }
            c => out.push(c),
        }
    }
    out
}

pub(super) fn sanitize_path_display(path: &Path) -> String {
    sanitize_single_line(&path.display().to_string())
}

fn normalize_archive_path(s: &str) -> String {
    s.replace('\\', "/")
}

pub(super) fn is_iff_entry_name(name: &str) -> bool {
    name.as_bytes()
        .last_chunk::<4>()
        .is_some_and(|tail| tail.eq_ignore_ascii_case(b".iff"))
}

pub(super) fn format_ambiguous_matches(what: &str, query: &str, matches: &[&far::Entry]) -> String {
    const MAX_LISTED: usize = 20;
    let mut names: Vec<String> = matches
        .iter()
        .map(|e| sanitize_single_line(&e.name))
        .collect();
    names.sort();
    let mut msg = format!(
        "ambiguous {what} '{}' matched {} FAR entries:",
        sanitize_single_line(query),
        names.len()
    );
    for name in names.iter().take(MAX_LISTED) {
        msg.push_str("\n  ");
        msg.push_str(name);
    }
    if names.len() > MAX_LISTED {
        msg.push_str(&format!("\n  ... and {} more", names.len() - MAX_LISTED));
    }
    msg
}

pub(super) fn resolve_far_entry<'a>(
    entries: &'a [far::Entry],
    query: &str,
    archive_path: &Path,
) -> Result<&'a far::Entry, String> {
    // 1. Exact match.
    let exact: Vec<&far::Entry> = entries.iter().filter(|e| e.name == query).collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    if exact.len() > 1 {
        return Err(format_ambiguous_matches("--entry", query, &exact));
    }

    // 2. Unicode case-insensitive exact match (normalizing `\` and `/`).
    let q_norm = normalize_archive_path(query);
    let q_folded = q_norm.to_lowercase();
    let ci_exact: Vec<&far::Entry> = entries
        .iter()
        .filter(|e| normalize_archive_path(&e.name).to_lowercase() == q_folded)
        .collect();
    if ci_exact.len() == 1 {
        return Ok(ci_exact[0]);
    }
    if ci_exact.len() > 1 {
        return Err(format_ambiguous_matches("--entry", query, &ci_exact));
    }

    // 3. Unique path-segment suffix / basename match (Unicode case-insensitive, separator-normalized).
    let q_trimmed = q_norm.trim_start_matches('/');
    if !q_trimmed.is_empty() {
        let q_lower = q_trimmed.to_lowercase();
        let seg_suffix: Vec<&far::Entry> = entries
            .iter()
            .filter(|e| {
                let norm = normalize_archive_path(&e.name).to_lowercase();
                if norm == q_lower {
                    true
                } else if let Some(prefix) = norm.strip_suffix(&q_lower) {
                    prefix.ends_with('/')
                } else {
                    false
                }
            })
            .collect();
        if seg_suffix.len() == 1 {
            return Ok(seg_suffix[0]);
        }
        if seg_suffix.len() > 1 {
            return Err(format_ambiguous_matches("--entry", query, &seg_suffix));
        }

        // 4. Unique general Unicode case-insensitive suffix fallback.
        let general_suffix: Vec<&far::Entry> = entries
            .iter()
            .filter(|e| {
                normalize_archive_path(&e.name)
                    .to_lowercase()
                    .ends_with(&q_lower)
            })
            .collect();
        if general_suffix.len() == 1 {
            return Ok(general_suffix[0]);
        }
        if general_suffix.len() > 1 {
            return Err(format_ambiguous_matches("--entry", query, &general_suffix));
        }
    }

    Err(format!(
        "FAR entry '{}' not found in {} (use --list to list .iff entries)",
        sanitize_single_line(query),
        sanitize_path_display(archive_path)
    ))
}
