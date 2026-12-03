# Simulation and audio 1.91 parity residuals

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/{motives.rs, load.rs, animator.rs, world/construction.rs, world/person_state.rs}`
  - `crates/sims-sim/tests/integration/motives.rs`
  - `crates/sims-audio/src/{hot.rs, player.rs, player/*.rs}` (new: `player/instances.rs`)
  - `crates/sims-audio/tests/integration/{player.rs, player/*.rs, tables.rs, install_tables.rs}`

This closes the residuals that the 1.91 parity passes for sims-sim (#686)
and audio (#688) left open, plus the `BoundSlot` provenance residual of
"Content and people 1.91 follow-ups" (#694). Each item is marked
**Fixed** (ported here, with an install-free synthetic test),
**Verified** (the port already matched; the docs now give the addresses)
or **Kept** (left as it is, with the address and the reason, here and in
the doc comment).

All addresses are the 1.91 executable's, read from
`cache/harness-runtime/sims-image-00400000.bin`. No game names or strings
are quoted. `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12.
`crates/sims-game/tests/ratchet.txt` is unchanged, and the strict house
and scenario hashes are bit-exact.

## Summary

| Item | Status |
| --- | --- |
| 1. `Curve::parse` on malformed text | **Fixed**; the stack overrun **Kept** |
| 2. `update_statistics`: global 22, the two values, the family bits | **Verified** |
| 3. `World::empty` against the simulator's constructor and setup | **Verified**, the start values **Kept** |
| 4. The animator's unkept presentation state | **Kept** |
| 5. `BoundSlot` provenance (index path or registry path) | **Kept** |
| 6. Object instances: a hash multimap, growth and order | **Fixed** |
| 7. Kind 105 rebuilding the instances | **Fixed** |
| 8. Destroying a patch queued on another's voice; one pending patch per voice | **Fixed**; preloaded voices **Kept** |
| 9. Where `.fsc` cell samples are looked up | **Verified** |
| 10. Duplicate events | **Fixed** (the last one registered wins); download order **Kept** |
| 11. The 16-voice check of kind 1 | **Fixed** |
| 11b. Kind 1's stale-instance drop tests only the running flag | **Fixed** |
| 12. The second pitch | **Verified**; a script-written patch pitch **Kept** |
| 13. A track group's own volume | **Verified** |

## sims-sim

### 1. `Curve::parse` (0x461423, 0x46137b)

The text ends at its first NUL. Each group runs from a `(` to the first
`)` after it (0x461435..0x461466). A `(` with no `)` after it ends the
reading. The whole group, brackets included, goes to `sscanf` with
`(%d;%d)` (0x6c4670, 0x634dd4). A point is added only when both numbers
are filled (0x4614aa). 0x46137b then drops a point when the curve is full
(0x461384) or its x repeats (0x46139b). Otherwise it inserts the point
before the first one with a greater x (0x4613a4).

The new `scan_point` is the C runtime's scanner (0x63ed95) for that
format:

- `(` and `;` match exactly, with no space skipped before them.
- Each `%d` first skips space and 0x09..0x0d (0x63f822). It takes one
  sign, then digits.
- The digits accumulate in 32 bits and wrap (0x63f63d, 0x63f683). A `-`
  negates the result (0x63f6b8).
- A `%d` with no digits ends the scan (0x63f6c3).
- Nothing after the second number is checked.

The old parser trimmed both numbers, so it accepted space before `;`. It
also rejected trailing text and parsed numbers with overflow checks. The
test `malformed_curve_groups_read_as_the_c_runtime_scans_them` covers
inner whitespace, trailing junk, signs, wrapping, empty fields, unclosed
groups and NUL.

**Kept:** 1.91 copies each group into a 256-byte stack buffer without a
length check (0x461426, 0x46147d). A group longer than 264 bytes
overwrites the curve pointer (`[ebp-0xc]`). The port reads groups of any
length.

### 2. `update_statistics` (0x416085, 0x444cb9)

The doc now covers the whole of 0x416085:

- **Family bits:** +0x138 masks 1 and 2, set when the record's ID
  (+0x10c) is not 0 (0x4160d3..0x416110). They come from the category 1
  check (0x444f31 through 0x432595) and the category 9 check (0x444f4b).
- **Values:** the objects' value goes to +0xa0 (0x416118). +0xa4 gets
  0x47b006's sum plus the objects counted as architecture (0x416121,
  0x416126).
- **Globals:** 23, then 22, then 37 (0x416137, 0x416147, 0x416154), each
  through 0x46d9c4. Global 22 is set at 0x4160bf..0x4160cc.
- **Coverage:** the category switch runs over the whole registration list
  (+0x30 linked by +0xe0, 0x444d85..0x44500c), so global 37 counts every
  object.

The code is unchanged. sims-vm's `day_statistics` and its price and store
passes port everything that needs object definitions, which `World` does
not hold.

### 3. `World::empty` (0x46cdc6, 0x46ceb9)

The doc now says this is the port's blank start, not a 1.91 state. It
lists what the constructor and setup write:

- globals 0 = 1, 1 = 15, 7 = 6, 8 = 1997, 16 = 2 then 760, 18 = -1 and
  25 = 0;
- global 4 from 0x46d525, global 15 from the mode byte, and global 20
  from the expansions word;
- the lot stream from the program-wide stream word 0x6e54ac (0x46f447);
- the per-thread C runtime stream, set to 1 by `_initptd` (0x63e2ab) and
  reseeded by `srand` (0x636c67) only from 0x4f97d2 and 0x619e5a.

None of this shows after a load: every setup global is below 32, and
`read_simulator` / `apply_context` replace them all.

**Kept:** a caller that uses `World::empty` without a read sees zeros, and
stream state 0.

### 4. The animator's presentation state

**Kept.** Proving that the simulation never reads the unkept state means
tracing the person tick 0x58dc72 and Animate Sim 0x58950b. That covers
animator vtable +0xd0/+0xf8/+0xfc, 0x5920e8 and 0x598636, checked against
skin +0x7c bones, the draw state 0x434101 and the face 0x58faf6. This
pass did not trace them, and the doc now says so instead of calling it
unverified.

### 5. `BoundSlot` provenance

**Kept.** In 1.91 an index entry becomes a placeholder that records the
index path (0x5a2326, from 0x59fc48 in 0x5a0212). The placeholder is
added only when the registry has no entry of that name (0x59fd07,
0x59fe4e), and meshes and samples resolve on that path (0x59e32a,
0x5972a2).

Storing which path won needs a new field in `BoundSlotMeta`. Its postcard
layout is part of `Saved` from format 15, so this needs a format bump. The
setter (sims-vm) and the reader (sims-people) are outside this change.

## sims-audio

### 6. Object instances (manager +0xd4)

1.91 keeps them in its C++ library's `hash_multimap`. The new
`player/instances.rs` models it:

- **Construction:** the table is built as `hashtable(100)`, so it has 193
  buckets (0x5757de → 0x575b22). The prime list is at 0x666474, read by
  0x402a88; the list is shared with `registry::PRIMES`.
- **Insert (0x5761c2):** a new pair goes right after the first pair of
  its track, else at the bucket's front.
- **Growth (0x5762c7):** the table grows before an insert that would
  exceed the bucket count. Each node moves to the front of its new
  bucket, so the 194th pair reverses each track's order.
- **Iteration:** bucket order (0x5807c2, 0x576be5). Erase (0x43ecfe)
  keeps order, and clear (0x43ed58) keeps the bucket count.

`place_all` (0x57447f) now places tracks in table order, once per track.
Before this change, `instances` was a `Vec` in insertion order, so a
camera move placed tracks in the order they were first recorded. Two
placement tests were renumbered so that the track whose `target` write
is under test is placed last. One now also checks the reverse numbering,
where the target places itself afterwards and keeps the centre. Unit
tests in `instances.rs` cover chain order and growth reversal.

### 7. Kind 105 (0x574560)

One pass over the table, in order (0x5745a3..0x5745f4):

- a pair with an object above 0 fades out and kills its track there and
  then;
- any other pair is copied into a fresh `hashtable(100)`.

Then the table is cleared, keeping its buckets (0x5745f8). The copies go
back in the fresh table's order (0x5745fd..0x574642), and every track is
placed again.

### 8. Destroying a queued patch (0x57fd25)

- **Releasing a patch:** 0x57fd25 calls vtable +0xa8 (0x57fcd2), which
  stops the voices the patch made and deletes its own buffers.
- **Voice ownership:** a voice belongs to the patch that made it
  (0x57fdb1 → 0x57ff0f: owner +0xbc, owner buffer +0xc0).
- **Queuing:** a queued patch's path is copied into that buffer (0x57e088
  → 0x57ff5f, 0x57ff7e..0x57ff9a).

So destroying the queued patch leaves it queued on the voice, and it
still plays after the current patch. Destroying the owner stops the
voice, whichever patch it is playing.

The buffer holds one pending path (+0x14). Queuing assigns it (0x57ff9a →
vtable +0x18, 0x5f8925 / 0x5fac16), so a later queue replaces an earlier
one. At the end of the samples the buffer opens the pending path
(0x5fa88f → vtable +0x14), and opening a source clears it (0x5f895e,
0x5f89ce). The port's 64-deep FIFO (`CHAIN`) is gone: `Note::queued` is
one slot that a later queue replaces. The queue copies the patch's path
(0x57fd42) and replaces the pending one whenever that path is not empty
(0x57ff8a), even when its file is missing. A patch whose samples do not
load is therefore queued all the same, and the note ends where it would
have gone on to it.

**Kept:** only a streaming buffer's refill opens the pending path
(0x5fa606, 0x5fa757 → 0x5fa88f). A buffer with +0x25 clear plays from
memory (0x5f9865) and never reaches it, so in 1.91 a patch queued on a
preloaded voice may never play. Which voices stream is not traced. +0x25
is set from the load mode at 0x5f89a0..0x5f89c5: mode 1 streams, and
mode 2 asks vtable +0xd8. The port plays a queued patch on every voice.

The port's `Note` now records the owning patch (`voice`). When a playing
or queued patch's object is destroyed, the note keeps that patch's
samples (`own`, and the queued slot). Tests:

- `destroying_a_queued_patch_leaves_it_on_the_voice_it_was_queued_on`:
  the output is identical to an undisturbed twin, although the station
  patch that replaces the object names a different sample;
- `destroying_the_patch_that_made_a_voice_stops_it_and_its_queue`: both
  while the owner plays and after the voice has gone on to the queued
  patch;
- `a_patch_queued_on_a_voice_replaces_the_one_queued_before`;
- `a_queued_patch_whose_sample_is_missing_still_replaces_the_one_before`.

### 9. `.fsc` cell samples

**Verified.**

- **Directory:** each ambience player's directory (+0x4094, set by
  0x5775d4) is the score's own directory (0x571fc7..0x5722cb).
- **Path:** a cell's path is that directory plus the cell name
  (0x579a20..0x579a40, 0x579b4d, 0x579c6a).
- **No redirect:** every caller passes 0 for the redirect object (+0x38).
- **Missing samples:** a sample that fails to open releases the cell
  (0x579aa4 → 0x579c0d).

So the cells counted as "other" and "missing" in the install never sound.
That matches `Fresh::tick`, and the comment in `install_tables.rs` now
says so.

### 10. Duplicate events

The manager keeps one event map (+0x24) for all modules. Each
`[EventMapping]` line (0x57124a → 0x5723a1) does three things:

1. lowercases the name (0x5d4e71);
2. erases any entry with that name (0x59b536, 0x576c66);
3. inserts its own (0x5758ab).

Plays look names up in that map (0x573295). Modules load in registration
order, each `.hot` read through (0x572470 → 0x571278). So the last line
registered wins, across modules and within one file.

The port used to take the first module in name order, and the first line
in a file. The changes:

- `Player` now builds `event_owners` once, in `registration_order`.
- `Hot::event` takes the last matching line.
- The install `trace` helper takes the last module.

Tests: `the_last_module_defining_an_event_wins_and_play_from_picks_one`
and `the_last_line_naming_an_event_in_a_module_wins_whatever_its_case`.
Three older tests were updated to match.

**Kept:** downloaded modules of one rank go by name. 1.91 visits the
download folders in the order the content list names them (0x43bdc5,
the loop at 0x41446c..0x41447c). That list belongs to the content scan
and is not ported here (see `registry.rs`). Two downloads that define
one event could therefore resolve differently.

### 11. The 16-voice check (0x574a87)

Kind 1 calls this after dropping stale instances and before anything else
(0x573734). The check works on the number of running track objects (the
manager list at +0x2c, 0x574bbf):

1. Below 16, the start goes ahead.
2. From 16, a track whose `duckpri` (register 25, read through `target`
   via 0x57de16) is 0 starts nothing and records no instance
   (0x574ab0..0x574ad0).
3. Above 16, before the start goes ahead, the last running track object
   in group 3 is faded out and killed (vtable +0x34; 0x574b40..0x574b9d).
   This happens only while global 124 is below 0x400. The group is the
   object's +0x320, set by its constructor at 0x57d4b5.

The list holds the track objects that run and are not held. A hold
takes an object out (0x57dc53 → 0x57d050), and a fresh start or a let-go
puts it last (0x57dc9a → 0x57d017). The port counts threads whose track
is not held, and picks the group-3 victim with the greatest
`Thread::order`, which is updated at once, so not by vector position.

The port adds `VOICES` and `VOICE_CUT` and implements this in
`Player::room_for`. Three tests that start more than 16 kind-1 tracks
(thread-limit and held-track tests) now give those tracks a `duckpri`, so
that they test what they were written for. The new test is
`kind_1_checks_sixteen_running_tracks_before_it_starts_one`, with
`held_tracks_are_not_counted_against_the_sixteen` and
`the_sixteen_check_cuts_the_group_3_track_let_go_last`.

### 11b. Kind 1's stale-instance drop (0x573719..0x57372a)

Kind 1 drops a track's recorded instances when the track object's
running flag (+0x1c4, read by 0x57d567) is clear. The port also counted
any note of the track, so an idle kind-53 note kept stale instances.
That count is gone.

### 12. The second pitch (0x57f71d)

**Verified.** The pitch adds the patch object's register 21, minus 3600:

- a patch's registers start unset (0x80000000, from the constructor at
  0x57bec8), which 0x57bf71 → 0x5802a0 reads as the default 3600;
- no `[Patch]` field writes the register (0x57b33b).

**Kept:** a script that points `target` at a patch could write it. The
port takes 3600.

### 13. A track group's own volume

**Verified.** The group object (0x57bde7, 0x57be6b) starts at 1024
(+0xc0). Only the three sliders write it (0x5740a7, 0x574125 →
0x57c0ea), which is `Player::set_group_volume`.

## Verification

- `cargo fmt --all -- --check`
- `cargo clippy --release --workspace --all-targets -- -D warnings`
- `cargo test --release -p sims-sim -p sims-audio -p sims-vm
  --no-fail-fast`, with `SIMS_INSTALL` unset and set
