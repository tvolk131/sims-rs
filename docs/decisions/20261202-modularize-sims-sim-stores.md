# Split `sims-sim`'s neighborhood, album and autosave stores into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-sim/src/{neighborhood_store, album_store, autosave}.rs`
  and the new `neighborhood_store/`, `album_store/` and `autosave/` modules.

This change only moves code. Nothing changed in:

- persistence semantics, transactions or atomic writes;
- record framing, checksums or formats (`NEIGHBORHOOD_FORMAT`, `ALBUM_FORMAT`
  2, `AUTOSAVE_FORMAT`, `LOT_THUMBNAIL_FORMAT`; `Saved::FORMAT` stays 18 and
  `PROTOCOL_VERSION` 12);
- error variants or messages;
- any test.

## Context

The three REDB stores lived in single files: `neighborhood_store.rs` (3,383
lines), `album_store.rs` (2,708) and `autosave.rs` (2,301). Each held record
codecs, bounded deserializers, transaction helpers and one large store
`impl`, so unrelated reviews and merges touched the same file. None of the
three holds a `#[cfg(test)]` module; their tests live in
`crates/sims-sim/tests/` and are unchanged.

## Decision

Each file is now a slim root. The root keeps:

- the module docs, unchanged;
- the imports;
- the magics, hash domains and REDB table definitions that several modules
  share;
- the store struct (`NeighborhoodStore`, `PhotoAlbumStore`, `AutosaveStore`),
  whose private fields the child modules read directly;
- the re-exports.

The store `impl` is split at method boundaries across the modules listed
below.

| File | Root | Modules (lines) |
| --- | --- | --- |
| `neighborhood_store` | 177 | `thumbnail` 826, `record` 562, `lots` 391, `registry` 337, `neighborhoods` 333, `open` 284, `thumbnails` 241, `identity` 161, `txn` 141 |
| `album_store` | 169 | `record` 666, `codec` 469, `edit` 452, `image` 350, `read` 252, `photo` 239, `purge` 168 |
| `autosave` | 130 | `record` 553, `types` 500, `commit` 444, `load` 418, `recovery` 294 |

What each module holds:

- `neighborhood_store`:
  - `thumbnail`: the thumbnail surface, its versioned records and their
    encoding.
  - `txn`: helpers that run inside one transaction.
  - `record`: `StoredNeighborhood`, the format constants and lot and family
    values.
  - `identity`: store and instance identities, revisions and reading a
    directory.
  - `open`: opening a store, its handles and schema migration.
  - `registry`: import, listing, activation and deletion.
  - `neighborhoods`: loading and saving neighborhoods and character files.
  - `thumbnails`: lot thumbnail I/O.
  - `lots`: houses, saved lots, save inputs and the neighborhood file.
- `album_store`:
  - `image`: family tokens and images.
  - `photo`: photos, summaries and `AlbumError`.
  - `record`: versioned records and their bounded deserializers.
  - `codec`: framing, checksums, encode and decode, input checks.
  - `edit`: family tokens and edits.
  - `read`: listing and paging.
  - `purge`: the transaction purges.
- `autosave`:
  - `types`: policies, slots, payloads, jobs, results and `SaveError`.
  - `record`: the record envelope and validated decoding.
  - `commit`: opening a store and committing saves.
  - `load`: listing and loading.
  - `recovery`: fallback loads, slot deletion and the neighborhood purge.

Each module starts with `use super::*;`. Items and struct fields that one
child defines and another uses became `pub(super)`:

| File | `pub(super)` items | `pub(super)` fields |
| --- | --- | --- |
| `neighborhood_store` | 12 | 0 |
| `album_store` | 22 | 23 |
| `autosave` | 11 | 9 |

No other text changed.

The roots re-export every moved item at its old visibility: `pub use` for
public items and `pub(crate) use` for crate-internal ones. Plain `use` brings
in the private helpers that the root or another module needs. So every
`sims_sim::neighborhood_store::X`, `sims_sim::album_store::X` and
`sims_sim::autosave::X` source path keeps its visibility. That includes the
crate-internal `NEIGHBORHOODS`, `neighborhood_iff_path`,
`PhotoAlbumStore::from_shared_db`, `AutosaveStore::from_shared_db`, the three
album purges (`purge_family_in_txn`, `purge_neighborhood_in_txn`,
`purge_orphan_family_in_txn`) and autosave's own `purge_neighborhood_in_txn`.
The guarantee covers source paths, not diagnostics:
`std::any::type_name` now names the defining module, for example
`album_store::image::AlbumImage`. Nothing in the workspace snapshots a type
name.

## Verification

- **Verbatim.** Every item, method and doc comment of the three original
  files reappears in the new files. The comparison ignores whitespace and
  the optional trailing commas rustfmt added to six reflowed signatures:
  183, 141 and 118 chunks, none missing. The only new text is the module
  headers, `mod` declarations, re-exports, the `impl` headers and closing
  braces at the split points, and the `pub(super)` raises. The roots'
  module docs are byte-identical.
- **API.** `cargo doc -p sims-sim` lists the same pages at the same paths
  for all three modules and for the crate root. The only additions are
  rustdoc's redirect stubs inside the private modules. Rustdoc warnings are
  identical before and after, both with and without
  `--document-private-items`.
- **Gates.** `cargo fmt --all -- --check` and
  `cargo clippy --release --workspace --all-targets -- -D warnings` pass.
  The repository check (`scripts/check_repository.py --history HEAD`) reports
  0 violations. `cargo test --release -p sims-sim -p sims-vm -p sims-game`,
  run without the private install and captures and again with them, gives
  the same per-binary pass, fail and ignore counts and the same test-name
  multisets as the base commit `0acf99308`: 2,278 passed, 0 failed and 9
  ignored in each run. That covers `wire_golden`, Scenarios 1–4 and 3B,
  `coop_soak` and 28/28 ratchet scenes `ok`. After rebasing onto `4a6e20b35`,
  which adds tests outside `sims-sim`, the same gates pass again.

## Review

One independent review (GPT-6.2 Sol, high) found no P0, P1 or P2 issues.
Its four P3 notes were about this ADR's wording: the baseline commit, the
trailing-comma normalisation, the purge count, and `type_name`. All four are
fixed above. No code changed after the review, so no second round ran.

## Reopen if

A later change needs one of these modules to grow past about 1,000 lines,
or the store structs' fields need to move out of the roots.
