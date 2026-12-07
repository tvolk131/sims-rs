# Split `sims-antics` into four crates

*Decided 2026-12-06.*

`crates/sims-antics` held the `.antics` compiler, the linter, the equivalence verifier, the
spec test runner, the decompiler and the `sims-antics` command, about 177,000 lines in one
crate. Every change rebuilt all of it. `sims-game` needs only the compiler (it builds
`open-pack/`), yet it waited on the whole crate. The crate is now four crates:

| Crate | Holds | Depends on |
| --- | --- | --- |
| `sims-antics` | compiler, formatter, `.air` lifter, encoders, FAR/IFF writer, sprites, WAV | `sims-formats` |
| `sims-antics-lint` | `.antics` lints and autofixes | `sims-antics` |
| `sims-antics-verify` | BHAV/IFF equivalence checker (counterexamples replayed in `sims-vm`), safety verifier, `*.test.toml` runner | `sims-antics`, `sims-vm`, `sims-sim`, `sims-content` |
| `sims-antics-lift` | `.iff` → `.antics` v2 decompiler and its polishing ladder, install arity catalog, the `sims-antics` binary | all three, `sims-vm`, `sims-content` |

`sims-antics-lint` and `sims-antics-verify` build in parallel once `sims-antics` is built.
`sims-game` depends on `sims-antics` alone. The binary keeps its name, `sims-antics`, so
scripts and docs that run `cargo run --bin sims-antics` still work.

The static facts the compiler shares with the verifier and the linter moved into the
compiler crate instead of the reverse dependency:

- `sims_antics::analysis` holds the BHAV facts: operand canonicalization, frame uses,
  never-false primitives, the live-context model, parameter domains, and local packing.
- `sims_antics::v2::analysis` holds the source facts: the AST walks, definite
  initialization, the `std::engine` tables, and the raw `.air` text and flow helpers.

The verifier's `verify` module re-exports the items that moved, so they keep their
`sims_antics_verify::verify::` paths. Code that only one downstream crate runs lives in that
crate: the zero-`temp` passes (`zero_temp`) in `sims-antics-lift`, the constant slot
parameters (`slot_params`) and draw sites in `sims-antics-lint`, and the live checker's
`LiveOptions` in `sims-antics-verify`.

The `install-catalog` and `vm-replay` Cargo features are gone, along with every
`#[cfg(not(feature = ...))]` fallback. They existed only so that a compiler-only build could
leave out `sims-vm`. The crate boundary does that now: `sims-antics` and `sims-antics-lint`
never depend on `sims-vm`, and the `dependency_weight` integration test checks this with
`cargo tree`, dev-dependencies included. Without the features:

- `verify` always replays a counterexample.
- `lift --install` always reads the catalog.
- `sims-antics test` always runs.

CI dropped its two `--no-default-features` rustdoc steps.

Each crate's integration tests are one test binary, as before. A test module sits in the
lowest crate that has everything it calls, so a module whose tests mostly call the verifier
stays in `sims-antics-lift` when one of them runs the `sims-antics` binary (`live_equiv`). The shared helpers (`common`, `v2_helpers`,
`equiv_helpers`) are layered with `#[path]`: a crate's helper file includes the upstream
crate's file and adds its own helpers, so no helper is copied. The `structure_lift`
round trips that prove the recompiled tree equivalent are `sims-antics-verify` integration
tests.

Reopen this if a later split of the decompiler (its ladder is most of `sims-antics-lift`)
would cut build times more, or if `sims-antics` again needs something from the verifier.
