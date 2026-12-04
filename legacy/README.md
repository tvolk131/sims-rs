# Legacy prototype (reference only)

This directory held the first prototype, frozen at the `legacy-final` tag. Once
it moved under `legacy/` it was no longer part of the Cargo workspace and was not
built or tested. Every
legacy crate has now been mined and removed (the last, `sims-sim`, on
2026-12-04); all of them stay readable at `legacy-final`. Only this README and
`scripts/` remain here.

The prototype tried to mirror the original executable's internals: native
addresses, captured memory, emulated Win32 services, and resumable copies of
native call graphs. The vision (`docs/vision.md`) drops that goal. The code
still encodes hard-won knowledge of primitive semantics, file formats,
routing and rendering, so it stayed here to be read while the new crates were
written. Since every crate is mined, that knowledge now lives in `crates/`,
`docs/` and the citations to `legacy-final`.

## Rules

- **Never edit legacy code.** Read it, port from it, cite it.
- **A whole crate may be deleted** once a mining audit shows nothing in it is
  left to port: every piece of knowledge is either ported (with its new
  location) or deliberately dropped (with the vision, ADR or salvage-audit
  line that drops it). If in doubt, it stays. See
  `docs/decisions/20261123-legacy-crate-by-crate-cleanup.md`.
- **Everything stays recoverable** from the tag `legacy-final` (e1b72647). A
  citation of a deleted crate is written `legacy-final:crates/<crate>/...`. The
  tag predates the move under `legacy/`, so `legacy/crates/<crate>/<path>` here
  is `crates/<crate>/<path>` there. Read it with
  `git show legacy-final:crates/<crate>/<path>`.

## Crates

`docs/salvage-audit.md` gives the original port/reference/drop verdicts.
`docs/legacy-mining-audit.md` gives the per-crate mining audit and the
porting backlog, all of it now ported, closed or dropped.

| Crate | State |
| --- | --- |
| sims-fixtures | removed 2026-11-23; at `legacy-final` |
| sims-kernel | removed 2026-11-23; at `legacy-final` |
| sims-tools | removed 2026-11-23; at `legacy-final` |
| sims-formats (leftovers) | removed 2026-11-24; at `legacy-final` |
| sims-runtime | removed 2026-11-25; at `legacy-final` |
| sims-render | removed 2026-12-03; at `legacy-final` |
| sims-app | removed 2026-12-04; at `legacy-final` |
| sims-content | removed 2026-12-04; at `legacy-final` |
| sims-vm | removed 2026-12-04; at `legacy-final` |
| sims-sim | removed 2026-12-04; at `legacy-final` |

The suite manifests of the removed `sims-runtime` conformance runner,
`fixtures/suites/`, were removed on 2026-11-25 because nothing read them.
They are at `legacy-final:fixtures/suites/`.
