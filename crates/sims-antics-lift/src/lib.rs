//! SimAntics `.iff` to `.antics` v2 decompiler and the `sims-antics` CLI.
//!
//! - [`decompile`]: the structured lift of an object's trees to `.antics` v2, polished by
//!   a ladder of rewrites, each kept only when the equivalence checker
//!   (`sims-antics-verify`) and the linter (`sims-antics-lint`) accept it.
//! - [`install_catalog`]: callee arities from an install's libraries, resolved with the
//!   VM's own loader.
//! - [`zero_temp`]: the decompiler's passes that fold `temp[k]` staging into call arguments,
//!   parameters, return values and expressions.
//!
//! The `sims-antics` binary (`src/bin/sims-antics/`) is the command-line front end for the
//! compiler, linter, verifier and lifter. See
//! `docs/decisions/20261206-sims-antics-crate-split.md`.

pub mod decompile;
pub mod install_catalog;
pub mod zero_temp;

pub use decompile::{
    DecompileV2Options, DecompileV2Report, DecompiledTree, TreeCheck, TreeStyle,
    decompile_iff_to_v2, decompile_iff_to_v2_report,
};
pub use install_catalog::InstallArityCatalog;
