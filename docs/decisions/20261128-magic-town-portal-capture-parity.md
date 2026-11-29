# Magic Town portal round trip against a recording

*Decided 2026-11-28.*

- Status: the visited lot matches the recording update by update, and the
  return matches its clock, streams, budget and roster. The residuals
  below are open.
- Scope: `sims-vm`. One rule is in `sims-content`, the animation library's
  choice between packs (below), outside this work's usual crates.
- Builds on: `20261127-goth-late-day-rng-parity.md`, the travel ADRs of
  2026-11-26 to 2026-11-28, and #521 (chained captures).
- Supersedes: `20261113-placeholder-objects-carry-no-registry-word.md`
  as to why the word is missing (below). What the reader stores for it
  is unchanged here.

## Context

A private recording of the original (`goth-magic-town-portal-20261127`)
follows one household member from the home lot through a hole's Jump In to
Magic Town lot 96. There it buys from a food cart ($5, budget 2542 to
2537), and goes home through the hole's Go Home. Eight segments on lot 96
log 2,492 updates, each with the tick, both random streams, the C
runtime's stream and the object count. Before the departure, after the
departure and after the return, each has a UserData snapshot.

`tests/integration/scenario1.rs` replays it when `SIMS_SCENARIO1_CAPTURE`
names the recording. Without it, or without `SIMS_INSTALL`, it passes
without doing anything. It:

1. starts from the after-departure snapshot;
2. departs from the request the Jump In wrote;
3. steps every update with the player's input (the paused stretches, the
   cart's first pie entry at seg1o update 115, and the hole's first entry
   at seg1r update 79);
4. compares each update's summary;
5. goes home when the trip request comes, at seg1r update 347;
6. compares the home lot with seg1r's `ended_at`: tick 94439, both
   streams, the C runtime's stream, budget 2537, and people
   16/18/21/29/36.

All 2,492 updates match, and so does the return.

## The seams the recording fills

Three values are not in any house file. The recording supplies them, and
the port takes them through new setters on `Lot`:

- **Host clock** (`Lot::set_host_clock`). A lot that is not zoned
  residential seeds both streams from `timeGetTime` (`0x46d0d3`,
  `0x46d0db`). Before this change the port used the destination's saved
  tick count. The departure takes the reading; `None` keeps that
  stand-in.
- **C runtime stream** (`Lot::set_crt_rng`). `rand`'s state belongs to the
  game thread, not the lot, and so does the set of skeleton and
  appearance files already read (`World::skeleton_files`).
  `travel::GameThread` carries both:
  - The departure carries the home lot's state into the destination's
    load. The stream used to restart at 1, and the file set to start
    from the files read before the first load.
  - The return carries the destination's state into the home lot's
    reread (below).
  - A lot that was edited in Build or Buy, and is booted from its
    snapshot, takes these inputs too. Its read draws as the reread does,
    with the indicator pair the snapshot already holds.
  - A resume or an edit keeps the snapshot's state, or starts at 1 as
    before.
  The 3,081 draws the map screen makes between the home lot's last update
  and the destination's load are not modeled. The test starts from the
  stream after them.
- **Trip request** (`Lot::set_trip_request`). Generic Sims Call 17 keeps
  the request in the game object (`0x4fc713`'s fields), so a save taken
  between the call and the departure loses it.

## What changed

**The arrival's clean-up (`0x445cd7`).** `0x4f1ae9` runs it at
`0x4f1ff2` on Vacation 40–49, a lot zoned 2, and Magic Town 93–99. It
never runs on Downtown 21–30 or Studio Town 81–89, which branch off first
at `0x4f1c32` and `0x4f1dbd`. It walks the registry's table by ID:

- a person is removed at once (`0x44123f`);
- anything else acts on its definition's word 98
  (`factory::word::ON_ARRIVAL`):
  - 1 resets it with no first turn (`0x431be1` with 0). The object
    leaves the slot or grid cell that names it without moving and
    without a callback (`0x432844`, `0x4328d5`). Its storage is cleared
    and its thread restarts at Main. It goes back into that slot or cell
    the same way (`0x43272a`), and its container words are read again
    (`0x4325b5`). Only then does Init run, and the first turn is skipped
    (`0x431d74`). A tile resets its whole group (`0x423175`): every tile
    first, then the group's offsets, then each tile's Init.
    `Interpreter::rebuild_with` holds it, with
    `placement::unlink_for_reset` and `relink_after_reset`.
  - 2 queues it for removal without resetting its dependents (`0x442d70`
    with 0).
  - Anything else does nothing.

`Interpreter::clear_for_arrival` and `travel::arrival_clears_lot` hold
the code. A person seated in a slot with a horizontal animator offset
fails the removal: that take-off is not ported in `remove_now`. Shipped
destination lots hold no people, and an edited lot's snapshot holds no
visitors.

**The return rereads the house's people for the C runtime's stream.** The
original saved the home house when the trip left and reads it back. The
read draws as any load does:

- 64 draws for the indicator pair;
- each person's constructor, in registration order;
- 64 draws again.

The skeleton and appearance files are already read, so each person builds
only its own copy (1,392 draws). A character made at run time resolves its
skeleton through its template and body strings. A person draws default
interests only when its record holds none. The reread happens once the
records and made characters are read. It skips the characters deleted
while away, because a load strips them before it reads. Whatever their
strip then draws comes after the reread, and so does a member who joined
while away.
The recording moves the stream 7,168 draws: 64 + 5 × 1,392 + two
members' default interests + 64.
`objects::crt_after_rereading` computes it. Our fresh House05 load would
draw 9,988, because it also reads the files.

**The registry word of a grown type: found, not applied.** The house
read reads no registry word for a type in `GROWN` (from ObjM version
0x36). It sets the registration's flag 1 instead (`0x44010d..0x440155`:
`entry |= 0x10000`), and the scheduler runs only objects that have it.
This answers the 2026-11-13 entry: the placeholder (0x3C08965F) is the
first type in `GROWN`, so its records end without a word because the
reader never asks for one.

Setting the flag is left for a follow-up, for two reasons:
- This recording matches with and without it.
- Downtown lot 21 holds 27 placeholders. Once they run, the lot's object
  IDs move, and `sims-game`'s two Downtown cab tests
  (`trip_requests_and_neighborhood_iff`) stop reaching the cab: the
  traveler waits on an NPC for good.

The follow-up needs a Downtown recording and those tests reworked.

**A placeholder always resets on a visit.** The visit resets an object of
the placeholder's type whether or not its scripts changed
(`0x431f39..0x431f55`, through `0x43df98`/`0x43ac10`). It runs no Init;
only a changed type does (`0x431f6b`).

**Timed events at a restored layer's first update.** On a load that keeps
a person's animator, the skin update (`0x5992b3`) reaches every timed
event up to the saved phase. It handles each one (`0x5912fd`) before the
data words are read:

- an `xevt` joins the animator's queue;
- `interruptable` sets the layer's flag;
- hand and censor words are overwritten by the data words;
- a sound writes nothing the lot reads;
- `dress` and `undress` are not ported and still fail.

This is the fix for the post-trip House05 load that stopped at
`0x5992b3` (#522, item 2).

**The animation library takes the first pack on the search path
(`sims-content`).** Two packs can define one clip differently. On lot 96,
EP4 and EP7 both define a golf clip, and EP7's adds two `xevt`s. The
original's loader (`0x59e864..0x59e8da`) keeps the first definition it
loads: a later one replaces it only if the earlier one is unmarked
(`+0x2c`, which the constructor `0x5a2100` sets to 1). The search path is
built at `0x583800` (path ids through `0x415336`, table `0x41558c`), in
this order:

1. the base directories;
2. ExpansionShared;
3. EP7, EP6, EP5;
4. Deluxe;
5. EP4, EP3, EP2;
6. the first ExpansionPack.

Each pack contributes three directories, in this order: `Skins/`,
`Animations/`, `Accessories/`. ExpansionShared contributes its Skins,
SkinsBuy, Animations and Skeletons, then TemplateNPCs, then its
Accessories. The first ExpansionPack contributes itself and its
`ExpansionPackAssets/`.

An archive is read as part of the directory it sits in. So a member's
directory is the archive's directory joined to the directory in the
member's name: `ExpansionPack7.far`'s `Animations\…` is
`ExpansionPack7/Animations`. `Animations::clip` takes the definition
earliest among these exact directories. It still fails when:
- two differing definitions are in one directory; or
- one is in a directory that is not on the path, such as the base
  game's, a pack's `Objects/`, or an archive at a pack's top.

The evidence: with EP4 preferred, lot 96's object 76 reads 1247 in its
local 2 where the recording has 302, EP7's event. This is the
fix for #522 item 3 (strict mode stopping at tick 1001).

**#522 item 1 (arrival clock hour 19 vs 10:00)** is not a bug in the
departure.
- `depart_to_destination` draws the arrival's minutes again.
- `depart_from_request`, given a request whose tokens are already
  written, gives 10:19, as the recording does.
- The 10:00 belongs to the other route, Path A (below).

## Residuals, not fixed here

- **A resumed trip's arrival.** Resuming a trip to a lot that was never
  edited rebuilds the arrival from C runtime state 1 and the saved tick.
  It does not use the inputs the departure had. Keeping them would take a
  travel-envelope field and a version bump.
- **Path A.** A zoned lot's load outside a trip runs the clean-up and sets
  the clock to 10:00. It is not ported.
- **The visit's reset (`Interpreter::rebuild`, with a first turn).** It
  is the same `0x431be1` as the arrival's reset, but it keeps its first
  port: it takes the object off and puts it back with the placement's
  callbacks, and it runs Init before the put-back. Moving it to the raw
  form touches the pinned day streams, so it waits for its own check.
- **Timed events on a motion that binds no bone.** Every layer, live or
  restored, keeps a cursor for each motion that has events, and the live
  dispatch (`clip_events.rs`) walks them all. The restore matches that.
  If the original makes no cursor for a motion whose bone the skeleton
  lacks, both paths need the change together.
- **The return model.** The original reloads the frozen home house as the
  departure saved it, including the traveler's stack: tree 4097 node 52
  on the hole, whose tail runs in the first home segment, with selection
  moving from 21 to 18 by about update 27. The kind-2 tokens stay in
  inventory 33, and the house's family keeps flag 0x08. The port instead
  places travelers from live state:
  - the stack is reset and selection is 18 at once;
  - the tokens are erased and the family flags are 17, not 25;
  - family 0 friends 2 and Neighborhood data[2] 0 come out differently.
  Matching this needs a return built the original's way. That is a
  follow-up; the clock, streams, budget and roster already match.
- **Object state the summary does not cover.**
  - The traveler's CHECKED word (object data 50) and last result differ
    on and off from seg1l update 210 to seg1r 340: the tail of the
    autonomy check.
  - Person 9's hand words 22/23 are set at the first paused update in the
    recording (seg1o 205), but at 295 in ours: clip events in the
    scheduler's partial pass.
  - The traveler's frame 4 local 0 is 4099 in the recording: leftover
    frame contents.
- **Earlier ones.**
  - The walk's tile chain lags at seg1k updates 45 and 48 (data 14 and
    26), and person 52 faces differently at update 50.
  - Resource changed-bits go stale.
  - Zodiac word 70 is written by the interface (`0x528c78`), not the sim.
  - The shell's g19 partial pass is only partly modeled.
  - The map screen's 3,081 C runtime draws are taken from the recording.

What would reopen this: a recording where the clean-up or the reread
draws differently, or a fixture where two definitions of a clip share a
search-path rank.
