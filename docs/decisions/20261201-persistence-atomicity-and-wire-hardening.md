# Persistence atomicity, wire-format golden baseline, and the community-lot funds trace

*Decided 2026-12-01.*

This entry closes residuals from three earlier entries:

- Rezone residuals 10 to 14 of
  [the neighborhood and HUD windows entry](20261201-p2-neighborhood-and-hud-windows.md).
- The missing end-to-end wire baseline named in
  [the memory layout entry](20261201-vm-memory-layout-and-cow-perf.md).
- The community-lot funds residual of
  [the auto-save senders entry](20261201-gsc-autosave-senders-and-travel-parity.md).

Every address below is from `sims-image-00400000.bin` (1.91, base `0x400000`).

## 1. Rezone fences

Native Rezone (`0x558b1c`) cannot race: the picker and its questions are
modal, and nothing else writes the neighborhood meanwhile. The port's
store can still change under them (a re-import, or another writer such as
the tests). The fix carries one fence through the whole flow.

1. **The picker carries a fence.** `ShellDialogKind::ChooseZone` now holds
   the `RezoneFence` taken when the picker opens. The fence is the
   neighborhood's `instance_id` and `revision` plus the household living on
   the lot.
2. **Every read comes from one snapshot.** On OK, `rezone_lot_to` reads one
   store snapshot (`load_lot_snapshot`). The trip check, the occupant, the
   built flag and the fence passed to the questions all come from it.
3. **The fence is checked before anything else.** If the snapshot does not
   match the picker's fence, the original's failure notice (`STR# 131[11]`,
   titled `[10]`) opens.
   - This check comes before the same-zoning no-op (`0x558bdb..0x558c19`).
   - `execute_rezone_checked` does the same: a stale fence fails before the
     same-zoning return. Before, that return came first (residual 10).
   - The failure notice is now one helper, `rezone_failed`, shared with
     `finish_rezone`.
4. **The built flag comes from the snapshot.** The bulldoze question
   follows the lot's built flag: house global 22 at the lot record's
   `+0x18`, `0x558c64`, `0x558dc1`.
   - `execute_rezone` (the direct entry) and `rezone_lot_to` now read that
     flag from the snapshot that fences the commit, through
     `lot_built_flag`. That helper reads the bytes the same way the lot
     card does: the saved lot's world if it decodes, otherwise the base
     house's `SIMI`. Before, `execute_rezone` read the shell's cached
     `LotMeta::built` (residual 11).
   - `LotMeta::built` had no other reader, so it is gone.
   - `execute_rezone_checked` takes `bulldoze: Option<bool>`. `None` means
     "bulldoze exactly when the snapshot's lot is built".
5. **One occupant rule.** The fence's occupant is the family whose home lot
   is this lot. `rezone_lot_to` used to use `family_in`, which also matches
   a trip's second lot. Trips are refused before the occupant is used, so
   the two rules never disagreed in practice, but they now share
   `rezone_fence`.

## 2. A bulldozed lot's thumbnail goes in the same transaction

`NeighborhoodStore::save_lot_and_neighborhood_removing_thumbnail_checked`
commits three things in one REDB write transaction:

- the cleared lot;
- the neighborhood, with its fence checked;
- the character-file removals;

and also removes the `(neighborhood, lot)` row from
`NEIGHBORHOOD_LOT_THUMBNAILS` in that same transaction. The three public
checked saves and this one share one private body,
`commit_lots_neighborhood_and_characters`, which takes the thumbnail to
remove.

- **Bulldoze.** `lifecycle::evict_or_bulldoze` uses the new method when
  bulldozing, so `lifecycle::bulldoze` drops the thumbnail atomically.
  `NeighborhoodShell::execute_bulldoze` no longer deletes the thumbnail
  after the commit, and its "thumbnail cleanup warning" note is gone. It
  still drops the shell's cached copy.
- **Rezone with bulldoze.** The rezone commit uses the new method too, so
  the thumbnail goes with the cleared lot and the new zoning (residual
  12). There is no longer a window after a commit where the old house's
  picture survives.
- **Fence refused.** If the fence is refused, nothing changes, the
  thumbnail included. The store test
  `bulldoze_commit_removes_the_lot_thumbnail_in_the_same_transaction`
  pins both outcomes. It also pins that another lot's thumbnail, and a
  plain checked save's, are untouched.

`delete_lot_thumbnail_checked` stays for callers that only drop a
picture.

**A late picture cannot bring the thumbnail back.** A house save commits
the lot first and captures the map thumbnail after. A thumbnail write
does not bump the neighborhood revision, so a fence on the instance alone
let a bulldoze that landed between the two be undone by a picture of the
old house. The capture now writes through
`save_lot_thumbnail_at_revision_checked`, fenced on the revision the save
itself committed (`crates/sims-game/src/neighborhood/lot_saves.rs`,
`capture_active_lot_thumbnail`). Any commit in between refuses it with
`RevisionMismatch`, and the store is left as that commit wrote it. The
store test pins the refusal and a write at the current revision.

The store test also adds a character file and checks that the refused
commit keeps it and the accepted one removes it with the lot and the
thumbnail.

## 3. Emptied lot name or description (residual 13): traced, not fixable at `FORMAT` 18

**What native does.** The Save Card's accept path (`0x50e28f..0x50e431`)
works like this:

1. It copies the two edit controls' text (`+0xe4` of each) into the
   window's name (`+0x108`) and description (`+0x114`) with no empty check
   (`0x50e2a4..0x50e2d3`).
2. It picks the description file by lot range:
   - `0x15..=0x1e`;
   - `0x28..=0x30`;
   - `0x51..=0x59`;
   - `0x5a..=0x63`;
   - a community zoning (`0x42b9e3`);
   - the default file otherwise.
3. It opens that file. If the open succeeds, it writes `STR# (2000 + lot)`
   entries 1 and 2 from those strings (`0x50e3cd..0x50e421`: `0x470c39`,
   `0x471234` twice, `0x470696`).
4. The read path (`0x50e14b..0x50e263`) shows whatever those entries hold.

So in 1.91 an emptied name or description stays empty.

**What the port does.**

- The port never writes the install's description files. It carries the
  text in `Saved::lot_name` and `Saved::lot_description`.
- An empty string there means one of two things:
  - **Never loaded.** `lifecycle` boots a base house with both empty; only
    the install boot path calls `read_lot_info`.
  - **Emptied on purpose** through the Save Card.
- `build_lot_meta` cannot tell these apart, so it falls back to the
  description file's text.

**Why it is not fixed here.** The clean fix carries "was this text
loaded" with the text. In `Saved` that is a new field or an `Option`: a
`Saved::FORMAT` bump with a migration, and this track holds `FORMAT == 18`.

Three cheaper fixes were weighed and not taken:

- Filling the text at every boot would make every older save's empty
  strings read as "emptied". That would regress existing stores.
- A sentinel string would leak into save and co-op bytes.
- A per-lot "text was loaded" row in REDB, committed in the same
  transaction as the lot, keeps `Saved` as it is. But manual save slots
  and co-op snapshots carry raw `Saved` bytes without that row. A slot
  load or a peer restore would then read an emptied text as "never
  loaded" again, so the same lot would show different text depending on
  how it arrived. It is viable only if every path that moves `Saved`
  bytes also moves the row, which is a larger change than this track.

**Lot-2 test (residual 14).** The end-to-end test no longer accepts either
branch for lot 2. It reads lot 2's built flag from the store the way
`lot_built_flag` does, asserts that it is set and that the lot is vacant,
and then requires the bulldoze question.

## 4. Community-lot funds save (`0x4f26cf`): traced, not ported

**The selector.** The save routine `0x4f26cf` starts by checking
`byte [0x6f2a54]` and setting the neighborhood's `+0x12e` to 1. It then
chooses between a funds-only save and the full house save
(`0x4f2709..0x4f27f5`).

The simulator is `[[0x6e48bc] + 0x1c]`. Its word at `+0x50` is global 32,
`BUDGET_MODE`: 1 means edit-mode unlimited funds, 0 means live spending.
`+0x24` is global 10, the lot number.

The funds-only path runs when global 32 is 0 and any one of these holds:

| Predicate | Condition on the lot number |
|---|---|
| `0x40749a` | `0x14 < lot <= 0x1e` (21..=30) |
| `0x4074b1` | `0x51 <= lot <= 0x59` (81..=89) |
| `0x428825` | `0x5d <= lot <= 0x62` (93..=98) |
| `0x40747c` | zoning (`0x42b9e3`) == 2, community |
| `0x4074c8` | `0x28 <= lot < 0x32` (40..=49) **and** the current family record's ID (`[[[0x6e48bc]] + 0x10] + 0x10c`) is 0 |

`0x40745f`, the residential test (zoning == 1), is not part of the
selector.

**The funds-only path** (`0x4f272a..0x4f2773`):

1. It takes the selected Sim (`0x4e986d` → `0x4e9608`) and its family
   number, the person's word at `+0x606`.
2. It reads the lot's funds (`0x46d8c9`).
3. It stores the funds in that family's budget: `0x425d69(family) + 0x118`.
4. It runs `0x425abb`.
5. It saves the neighborhood (`0x4252cc` with `[[0x6e48bc] + 0x44]`).
6. It jumps to `0x4f28b2`.

It skips the house save and the orphan cleanup `0x428687`. So a live
community or destination lot writes back only the visiting family's
money, never the lot.

**Why it is not ported.** The port reaches the selector in two ways, and
neither is a safe place to write the family budget.

- **During a trip.** A destination lot runs with live spending. A direct
  save there is refused ("return home first", `lot_saves.rs`), and the
  trip carries the family's money home on its own path: it records
  `funds_at_arrival` on the way out and fences the family's budget on the
  way back (`crates/sims-vm/src/travel.rs`, `latest_fam.budget !=
  baseline.home_family_budget`). Porting the branch here would write the
  budget behind that fence and break the trip merge.
- **The `map_edit` cheat on an edit-mode lot.** Edit-mode entry to a
  community lot runs with global 32 == 1, which takes the full save in
  native too. But `map_edit off` sets global 32 to 0
  (`crates/sims-game/src/game/shell_state.rs`, `set_edit_budget`). A
  manual save after that, with no trip, matches the selector and native
  would take the funds-only path. On such a lot there is usually no
  visiting family: the selected Sim `0x4e986d` returns may be none, and
  what native then writes as "family" has not been traced. The port takes
  the full save there. This is the one live difference, and it needs a
  cheat.

**What would reopen it.** A port of mid-trip saving, or a trace of
`0x4e986d`/`0x425d69` with no selected Sim for the cheat case. The branch
above is then exactly what to port, with the trip merge taught to accept
the budget it writes.

## 5. End-to-end wire golden baseline

`crates/sims-vm/src/coop/tests/wire_golden.rs` builds one world by hand
(not booted, so behaviour fixes leave it alone). It holds:

- a plain object;
- a person with a `Multipart` record and a frame whose words stay inline
  (`InlineWords`);
- a person with one frame whose parameters spill and one whose locals
  spill, under a tree word with the dispatch-hook bit;
- filled `CowBox` tables and the `CowMap` of live outfits, with metadata;
- lot-level text: the last dialog text, character names, and the lot
  name and description.

It pins SHA-256 digests and byte lengths of:

- `World::encode` and `World::hash` (the same digest, since the hash
  streams the encoding);
- `Saved::encode` (`FORMAT` 18, world format 32);
- `Lot::coop_snapshot_bytes` (co-op snapshot version 3);
- `Lot::coop_world_hash`;
- the `SnapshotEnvelope` that carries the snapshot (`PROTOCOL_VERSION` 12).

The test also asserts the three version constants. A drift prints every
moved value and says to find out why first: a change to this file's
fixture is re-pinned as is, and a change to what a type serializes needs a
version bump with a migration.

The world uses this file's own person and object builders, not the
world fixture shared with other tests. The session (`two_player_session`)
and the peer lot (`synthetic_coop_lot`) are still the shared co-op test
helpers, so editing those (a player's name, say) moves the snapshot and
envelope digests without a wire change. The round-trip test uses the same populated envelope (one
stamped command, one stamped focus acquire) as the hash test.

A second test round-trips each payload byte for byte:

- strict and checked `Saved` decode both re-encode to the same bytes;
- a second lot that restores the snapshot under its fingerprint writes the
  same snapshot, world hash and save;
- the envelope decodes and re-encodes to the same bytes.

The suite pins encodings only. Behaviour that changes what a boot puts
into a world, such as filling empty lot text, does not show up here.

A third test asserts that the world really holds every shape it claims.

The baseline is pinned at `53c44a518`. Per-type equality with the
pre-#614 layouts is already proven in `crates/sims-sim/tests/integration/layout.rs`,
so the baseline was not rebuilt at #614's parent.

## 6. Invariants

- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`, co-op snapshot version 3.
- No change to `crates/sims-game/tests/ratchet.txt`.
- No crate outside `sims-sim`, `sims-vm` and `sims-game` changes.

## 7. Residuals

1. The emptied lot name or description (section 3) needs a `Saved` format
   bump.
2. The community-lot funds-only save (section 4) is not ported. Without
   mid-trip saving it is reachable only through `map_edit off`, where
   native's no-visitor behaviour is untraced.
3. The failure notice still covers fence conflicts, which native cannot
   have. A stale picker answer now uses it too.
4. The store test proves the outcome of one transaction (fence refused:
   nothing changed; accepted: lot, neighborhood, character file and
   thumbnail all changed). It cannot prove there is only one transaction:
   the store has no fault injection between writes. The code path is one
   `begin_write` and one `commit` in `commit_lots_neighborhood_and_characters`.

5. The store test checks outcomes, not the payload: it resubmits the
   unchanged neighborhood, so a commit that bumped the revision but
   dropped the supplied neighborhood bytes would also pass.
6. The late-thumbnail fence is tested at the store API. No shell-level
   test runs save, then bulldoze, then capture, so a revert of
   `capture_active_lot_thumbnail` to the instance-only writer would not
   fail a test.
7. The capture fences on the instance ID the session held before the
   save. A save that rolls the revision over (`u64::MAX`) gets a new
   instance ID that the session does not copy, so that one capture is
   refused with `InstanceMismatch`. This bookkeeping predates this entry
   and needs 2^64 commits to reach.
8. The golden digests depend on the shared co-op session and lot helpers
   (section 5).

## 8. Review

Two cross-model review rounds.

- **Round 1** found one P1: a thumbnail captured after a save could
  recreate a thumbnail that a bulldoze in between had removed. Fixed with
  the revision-fenced capture (section 2). Its P2 and P3 findings are
  addressed above: the `map_edit` reach of the funds selector (section 4),
  the REDB-row alternative for emptied text (section 3), the
  character-file check and the single-transaction residual (section 2,
  residual 4), and the golden suite's own fixture, drift message and
  shared envelope (section 5).
- **Round 2** found no P0 or P1. Its two P2 and two P3 findings are
  residuals 4 to 8: test strength (two transactions, payload,
  shell-level fence), the revision-rollover instance ID, and the golden
  suite's shared co-op helpers.
