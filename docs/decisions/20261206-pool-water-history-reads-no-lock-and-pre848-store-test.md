# Pool and Water Undo/Redo read no lock, and the shell's refusal of an older store layout is tested

*Decided 2026-12-06.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/build/{land_commit.rs, history.rs, land_diffs.rs, pools_roofs.rs, tests.rs}`
  - `crates/sims-vm/tests/integration/build_terrain_pool_roof/regressions.rs`
  - `crates/sims-game/Cargo.toml` (`redb` as a dev-dependency), `Cargo.lock`
  - `crates/sims-game/src/neighborhood/tests.rs`, `tests/store_layout.rs` (new)
  - `docs/legacy-mining-audit.md`

This closes the "History replay" residual of
[the Pool and Water commit re-check](20261206-pool-water-commit-recheck-and-build-popup-whoosh.md)
(#853), which carried the one from
[the Build bypass and Pool/Water entry](20261204-sims-vm-build-bypass-pool-water-coop-mask.md)
(#821). It also commits the test that
[the save file hint](20261206-sims-game-pool-water-press-check-and-save-file-hint.md)
(#849) could not, for want of `redb` in `sims-game`'s tests.

`Saved::FORMAT` stays 18, `SNAPSHOT_FORMAT` 32 and `PROTOCOL_VERSION` 12.
No public API changes. `BuildHistory` is unchanged.

All addresses are Complete Collection 1.91, read statically from
`cache/harness-runtime/sims-image-00400000.bin`.

## 1. Pool and Water Undo/Redo read no lock

**1.91.** These are the four history handlers:

| Handler | Address | What it does |
| --- | --- | --- |
| Pool Undo | `0x48f2a7` | copies `+0x24` back with `0x461571` |
| Pool Redo | `0x48f36c` | copies `+0x28` back with `0x461571` |
| Water Undo | `0x497a4b` | copies `+0x24` back with `0x4771f6` |
| Water Redo | `0x497ae2` | copies `+0x28` back with `0x4771f6` |

Each handler then moves the entry's cost (`0x4929e7`, `0x4929f1`). None
of them calls a validator, tests the lock bit (Arry 8 `& 0x20`) or reads
the placement bypass (`0x6e4ad4`).

**Before.** The port's Pool and Water Undo/Redo re-checked the tiles an
entry turns wet or dry with `land_checks()`. That is the interpreter's
placement bypass, which a `Lot` masks under co-op. So:

- An edit made under the bypass over a locked tile did not undo or redo
  once the bypass was off or co-op was attached. `Lot::undo()` returned
  `false` and the entry stayed on top of the stack until the bypass came
  back.
- A tile locked after an ordinary edit held that edit's Undo and Redo the
  same way.
- The pond's basin vertices always tested the lock with no bypass. So a
  Water paint whose tile was locked afterwards could not be undone, even
  with the bypass on.

**Now.** History runs its checks through `Interpreter::history_land_checks()`.
That is `land_checks()` with the lock lifted, and the bypass no longer
matters. `water_changes_allowed` takes a `history` flag, which lifts the
lock on the basin vertices too. A Water commit and the Water planner still
keep the basin off locked land whatever the bypass, so a new basin never
moves a vertex beside a locked tile. Undo and Redo only put back heights
that the entry itself moved.

Undo and Redo no longer depend on the bypass, so a co-op attach no longer
changes their result. That does not make history a co-op action. The
lockstep protocol has no Undo command, and the game turns Undo/Redo off
while a session is active (`Game::apply_buy_history`).
Before this change, attaching co-op made a locked Pool/Water entry refuse.
A direct `Lot::undo()` under co-op now replays such an entry locally, as it
already did for every wall, floor and unlocked entry. See the residuals.

**What stays.** These checks are the port's own, and history keeps them:

- the diff match: the cells hold what the entry left;
- the connectivity masks and the flat, shared pool elevation;
- the ground tests: no wall, floor, pool or pond where the other one goes;
- the object guards:
  - a dig's Redo refuses any object on the tiles it floods;
  - a removal's Undo refuses a person or a pool fixture
    (`pool_restore_open`);
  - a pool tile going dry refuses a swimmer or a fixture;
  - Water refuses any object on a tile it changes.

1.91 has none of these. They keep a Sim out of the water and keep history
from overwriting edits made since.

**Not a whole-drag walk.** History entries do not carry the drag, and
1.91's history runs no validator. Re-walking the drag at Undo or Redo
would refuse entries that 1.91 restores, for example a removal whose
untouched dry tile has taken an object since. So history checks only the
tiles its entry changes. The whole-drag re-check stays at the commit
(#853).

## 2. The shell refuses an older store layout, tested

#849 checked by hand that `NeighborhoodShell::open` refuses a store an
older build wrote before compact saves (#848). Such a store has
`store_id` in `neighborhood_meta` and no `store_layout`. The refusal
reads `store layout none, expected 1` and carries the save file hint.
`sims-game` now takes `redb` as a dev-dependency (from
`[workspace.dependencies]`, already in `Cargo.lock`), so the test is
committed.

The test does not need an install. The shell opens the store before it
reads any of the install's files. A stub root with an empty
`GameData/Behavior.iff` and a `GameData/Objects/` directory passes
`Install::detect`.

## 3. Audit path

`docs/legacy-mining-audit.md` names the lift binary at its new path after
the crate split (#854):
`crates/sims-antics-lift/src/bin/sims-antics/main.rs`.

## Tests

- `sims-vm` `build::tests::pool_and_water_undo_and_redo_read_no_lock_or_bypass`:
  - A Pool dig and then its removal, and a Water paint and then its
    removal. Each is made under the bypass over a locked tile, and each
    undoes and redoes with the bypass off (the co-op case) and on.
  - Ordinary edits undo over tiles locked since. That includes a pond
    whose basin vertex is shared with a dry tile locked since: its own tile
    stays open, so only the vertex test sees the lock, and Undo and Redo
    put the heights back exactly.
  - A lock and an object elsewhere change nothing.
  - A chair still refuses a dig's Redo.

  It fails before the change, at the first Undo with the bypass off.
- `sims-vm` `regressions::undo_and_redo_enforce_live_terrain_pond_and_pool_guards`
  expected a lock to refuse a Pool dig's Redo and a pond paint's Undo. It
  now expects both to go through. Its floor and Sim guards are unchanged.
- `sims-game` `neighborhood::tests::store_layout::the_shell_refuses_a_store_an_older_build_laid_out_and_names_the_file`
  runs on a layout-less store and on a layout-0 store. Each:
  - refuses with the store's words, `(save file: <path>;` and
    `--saves <new file>`;
  - leaves the store as it was written: every metadata record (the
    identity, the `active` record, the missing or old layout), and no
    table added.

  It fails without the hint on the store's open.

## Residuals

- **`Lot::undo()` and `Lot::redo()` are not gated under co-op.** No kind
  of history is. The game refuses Undo/Redo while a session is active, but
  a direct `sims-vm` caller can still replay local history on an attached
  lot. The gate belongs in `boot/build_mode.rs`, at the `Lot` boundary,
  for every kind of entry.

- **Terrain Undo/Redo** still re-checks vertices with the current masked
  bypass. 1.91's Terrain history was not traced here.
- **Funds** are unchanged. The port still refuses an Undo or Redo the
  household cannot afford. 1.91's fund calls were not traced here.

## What would reopen this

- A live trace in which a Pool or Water Undo or Redo is refused over a
  locked tile.
- A co-op Undo command. Peers would then replay history, and they agree
  already, since it reads no bypass.
