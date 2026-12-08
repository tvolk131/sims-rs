//! Inline `#[test] fn`s run on `sims-vm` (v3.2 Wave 6E-2A): the runner's contract on
//! synthetic objects, the open-pack objects' own suites, and a `match` / `if` in a constant
//! argument (v3.2 Wave 6F-1).

mod const_branch;
mod open_pack;
mod runner;
