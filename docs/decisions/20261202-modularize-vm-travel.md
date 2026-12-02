# Split `sims-vm`'s `travel.rs` into submodules

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/src/travel.rs` and the new `crates/sims-vm/src/travel/` modules. `travel/trip.rs` is unchanged.

This change moves code, apart from the two folded duplicates below. No logic, random draw, error message or test changed. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. Every scenario hash, the 28 ratchet scenes and `crates/sims-game/tests/ratchet.txt` are unchanged.

## Context

`travel.rs` had grown to 18,698 lines: about 10,000 of code and 8,700 of inline tests. It held many different jobs: the travel envelope, eligibility, departure, recovery, the merge back into the neighborhood, homecoming, onward trips, the frozen home lot, the held game and the save-store helpers. Reviews and merges kept touching unrelated parts of the same file.

## Decision

`travel.rs` is now a 260-line root. It keeps the module doc, the shared constants (expansion ids, fares, global and person word indices) and the re-exports. Each job has its own module:

| Module | Holds |
| --- | --- |
| `types` | the public result, family and destination types, `classify_destination` |
| `envelope` | the travel envelope and its encoding |
| `eligibility` | who may travel and who goes along |
| `tokens` | departure and companion tokens |
| `departure` | leaving a lot |
| `recovery` | aborting and recovering an interrupted trip |
| `trip_request` | the per-lot trip request, `same_trip`, `cancel_trip_request_in` |
| `merge` | merging travelers back into the neighborhood |
| `homecoming` | returning home, including bringing a companion home on the resumed home lot |
| `onward` | trips from one destination to the next |
| `visit_rows` | the visit rows |
| `edit` | opening an unoccupied destination in Build/Buy mode, outside a trip |
| `game` | `HeldGame`, `GameThread`, `AvatarCaches` |
| `arrival` | booting a destination and placing the arrivals |
| `frozen_home` | the frozen home lot and deferred joiners |
| `travelers` | the traveler records |
| `store` | save-store helpers and `ordered_wardrobe` |

Review moved four helpers next to their only callers: `hold_family_zero` and `arrival_clears_lot` sit in `arrival`, and `bring_companion_home` and `store_inventory` sit in `homecoming`. `homecoming` and `onward` call each other: the onward entry points end the current leg with `return_home`, which hands the next leg back to `onward`. That cycle is kept because it follows the trip itself, and folding the onward entry points into `homecoming` would leave `onward` without its own entry points.

Two internal duplicates were folded, with no change in behavior. `arrival`'s `person_neighbor` now calls `trip::person_neighbor(..).unwrap_or(0)`, the same lookup with the same 0 for every missing case. `COMPANION_TOKEN_KIND` is defined as `trip::OUTBOUND_COMPANION_KIND`, the same kind-1 token.

Every module is under 1,300 lines. Each module starts with `use super::*;`, so it sees the root's constants and imports. Items shared between modules are `pub(super)`.

The root keeps its own public constants and re-exports every moved `pub` and `pub(crate)` item, so every outside path (`sims_vm::travel::X`, `crate::travel::X`) is unchanged. No file outside `crates/sims-vm/src/travel*` and this entry changed.

The 81 inline tests moved to `travel/tests.rs`, which holds the shared fixtures, and twelve files under `travel/tests/` grouped by subject. Each test file is under 1,050 lines. Every test keeps its name; only its module path gained one segment (`travel::tests::<file>::<name>`). Test counts are identical before and after, with and without the private captures.

## How it was checked

- Every original item was split out of the old file and found again, whitespace-normalised, in the new files. The only differences are rustfmt reflows of lines that fit once the test bodies lost one indent level, plus the module headers and re-exports, the two folded duplicates above, and three doc links to private items that now sit in another module, which became plain code spans naming that module.
- The release gate ran on `main` and on this branch's final head: fmt, `clippy -D warnings`, and the `sims-vm`, `sims-sim`, `sims-net` and `sims-game` tests, both without and with the private captures (Scenarios 1, 2, 3, 3B and 4, the wire golden, and 28/28 ratchet scenes). The per-binary pass counts and test-name sets match.

## What would reopen it

Nothing, unless a module grows past about 2,000 lines. Then split it the same way.
