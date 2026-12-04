# sims-audio: smart lists, `chain_patch`, the downloads' load order

*Decided 2026-12-03.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-audio/src/player/smart.rs` (new),
    `crates/sims-audio/src/player/{vm.rs, threads.rs, registration.rs, control.rs, lifecycle.rs}`,
    `crates/sims-audio/src/player.rs`
  - `crates/sims-audio/src/{module.rs, registry.rs, hit.rs}`
  - `crates/sims-audio/tests/integration/{player/smart.rs, downloads.rs, install_player.rs}`
- **Follows:** `20261202-audio-and-game-191-parity-verification.md`. That
  record left the HIT opcodes `smart_add`, `chain_patch` and
  `test1`..`test4` unported, and kept three residuals: the downloads'
  module order, MP3 pitch and ambience 3D. This record settles the
  opcodes and the download order, and records what the 1.91 disassembly
  shows for the other two.

All addresses are Complete Collection 1.91. `Saved::FORMAT` stays 18 and
`PROTOCOL_VERSION` stays 12; the crate has no saved state.

## Summary

| Item | Status |
| --- | --- |
| Smart lists: `smart_add`, `smart_remove`, `smart_removeall`, `smart_setcrit`, `smart_choose`, `smart_setlist`, kind 53 | **Fixed** |
| `chain_patch` (83) | **Fixed** |
| `test1`..`test4` (58–61) | **Residual**: debug voice, still a fault |
| Other unported opcodes (21, 22, 23, 25, 31, 34, 40–44, 47–49) | **Residual**: no program in the install uses them |
| Download modules: listing order within a directory | **Fixed** |
| Download modules: which directories, in what order, `;` | **Fixed** (an API the caller feeds) |
| MP3 pitch | **Residual**, finding sharpened |
| Ambience 3D | **Verified** placement; the 3D rendering stays **Residual** |

## Smart lists (Fixed)

A hit list in 1.91 is a smart list object (vtable 0x6719ac, made at
0x57d273). It is not a plain array, and the port used to treat it as one.

It holds two `std::list`s and two fields:

- `fresh` (+4): the items not chosen lately;
- `played` (+8): the items chosen lately, oldest first;
- `crit` (+0xc);
- whether `crit` is fixed (+0x10).

Its operations:

- **Add** (0x5803e4) pushes the item to the front of `fresh`. A list
  built item by item therefore holds its items last first. The HOT
  reader's `[GlobalHitList]` lines are built this way (0x57bab9), and so
  are the stations (0x574e74, 0x5750e7).
- **Remove** (0x58038e) removes every copy of the item from both lists.
- **Recount.** Unless `crit` is fixed, both add and remove recompute it
  as `(fresh + played) >> 1` (0x5803f7..0x580413, 0x5803bf..0x5803d9).
- **Choose** (slot 0, 0x58041e):
  - **`fresh` not empty:** draws `r` below the size of `fresh` from the
    manager's generator (+0x68, 0x5bc882). The `r`-th item of `fresh`
    moves to the back of `played`. Then, while `played` holds more than
    `crit` items (a signed comparison, 0x5804b8), the front of `played`
    moves to the back of `fresh`.
  - **`fresh` empty:** the front of `played` moves to its back, with no
    draw.

A track object points at its current list (+0x1c0). The instructions
that use it:

| Opcode | 1.91 | Port |
| --- | --- | --- |
| `smart_add` 35 (0x57f0a8) | Adds the value its register holds, read through `target`, to the current list. | Same. |
| `smart_remove` 36 (0x57f0de) | Removes that value. | Same. |
| `smart_removeall` 37 (0x57f114) | Has no operand. Empties both lists; `crit` and whether it is fixed stay. | Same. |
| `smart_setcrit` 38 (0x57f12f) | Sets `crit` to the register's value and fixes it. | Same. |
| `smart_choose` 39 (0x57f166) | An empty list stops the track (0x57f198). Otherwise it calls slot 0 and writes the result through `target` (vtable +0x84). | Same. |
| `smart_setlist` 68 (0x57ee9e) | A value of 0 points the track at its own list (+0x1ac). Any other value points it at the sound tables' list of that ID (0x57d1eb), shared rather than copied. A missing ID stops the track (0x57eedf). | Same. The port used to copy the list. |

- **Register checks.** Each of these instructions stops the track when
  its register is 0 or above 127 (0x57f0b1, 0x57f0e7, 0x57f138,
  0x57f171, 0x57eea7). The port used to have no such check.
- **Fresh start.** A fresh start empties the track's own list, keeps its
  `crit`, and points the track back at it (0x57db85..0x57dba7). The own
  list lives with the track object, so here it is kept per track number.
  The port also empties it when the track stops, to let go of its
  memory. Nothing can tell: no smart instruction runs without the track,
  kind 53 reads only the sound tables' lists, and the next start empties
  it anyway.
- **Kind 53.** A kind 53 event chooses from its list with the same slot 0
  (0x573f1b..0x573f24). A track and a kind 53 event that name the same list share
  its `played` history.

What the port does differently:

- **Random numbers.** The draw uses the player's own generator, so a seed
  replays its choices, but they are not 1.91's.
- **Item cap.** A script's `smart_add` may bring a list to at most
  65,536 items (`smart::MAX_ITEMS`); one more stops the track. This is a
  host guard: 1.91 has no bound. Lists built from the sound tables are
  bounded by the HOT reader instead (100,000 entries per file,
  `hot::MAX_HIT_LIST_ENTRIES`), so one may hold more than 65,536, and
  every `smart_add` to it is then refused.
- **Undefined behaviour.** In 1.91 two cases read past the list:
  - choosing from a list with both sublists empty, which `smart_choose`
    refuses but kind 53 does not check (0x573f1b..0x573f24). A script
    can empty a shared list (`smart_setlist`, then `smart_removeall`)
    before a kind 53 event names it. Kind 53 does not check that the
    list exists either; the port reports a missing list, as before;
  - a negative fixed `crit`, once `played` has emptied.

  For the first, the port reports the empty list, and kind 53 writes
  nothing and starts no note. For the second, it stops the loop.
- **Stations added late.** `Player::add_stations` rebuilds the lists from
  their items, which resets any choice history. The game adds stations
  at startup, before anything plays.

### Install digests that move (intentional)

The previous model picked uniformly from a copy of the list, in item
order. The new model indexes `fresh`, which holds its items last first,
and remembers recent choices. Three pinned install results change. In
each, the samples played are the same files, decoded and mixed
unchanged.

- **Footsteps** (`a_sim_takes_a_soft_footstep`). The sample each seed
  maps to changes. Seed 1, for example, moves from `footstep_soft4` to
  `footstep_soft2`. Every chosen sample still plays bit for bit.
- **Television** (`a_television_plays_its_station`). The station
  routine's choices of sub-list and programme change, and with them the
  two-second digest.
- **The all-events run** (`every_event_definition_runs_without_a_bad_instruction`).
  `trainset_play_large_toot` (track 3027) runs the generic hit-list
  routine (`smart_setlist v1; smart_choose v1; …`) with `v1` = 0. Before,
  that was a missing list 0 ("hit list not found"). Now, as in 1.91, 0
  means the track's own list (0x57eecb). That list is empty, so
  `smart_choose` stops the track (0x57f198). The tally changes from
  "hit list not found: 1" to "smart list empty: 1".

The phone ring, backyard ambience, night and beach loop digests and
every decoder digest are unchanged.

## `chain_patch` (Fixed)

Opcode 83 (0x57e116) reads its register through `target`. A register
above 127 is reported (0x57f561); register 0 is not checked. It then
calls the track's vtable +0xa8 (0x57e088), the routine kind 53 also uses:

1. If the track's voice (+0x1d0) exists and is playing (+0x70), the
   patch is queued to play after it (voice +0xa0), and the call
   succeeds.
2. Otherwise the call writes `patch` through `target`
   (`+0x84(0x32, value, 0)`). If that write takes, it starts this
   track's note (0x57f595).
3. A failed call stops the track (0x57e13b).

The write takes when the value is 0 or when the lookup finds a patch or
track of that ID (0x57f69a).

The port does the same, using its existing `chain` queue. In step 1 a
patch that does not exist is reported and nothing is queued, and the
script goes on: only step 2 can stop the track. One case follows from
step 2: when `target` points at another track, the write
goes there, but the note started is this track's own `patch`.

## `test1`..`test4` (Residual: a debug voice)

The four handlers are 0x57f379, 0x57f3b8, 0x57f3cb and 0x57f3de.

- **`test1`:** when the global voice [0x6f6ad0] is null, it looks up
  patch 251 ([0x6cf498]) with 0x573312 and stores it at [0x6f6acc]. It
  then makes a voice from the patch (+0xa0), with no null check, and
  plays it (+0x94). The voice is never released.
- **`test2`..`test4`:** set that voice's pitch (+0x44) to 3600, 4100 and
  4624.

No install module registers patch 251, so in the shipped game `test1`
dereferences a null patch. The only program that contains these
instructions is `simssound`, once each, and no event reaches them. They
stay a fault ("… is not supported"). Porting a global voice of a patch
that does not exist would add nothing.

## Other unported opcodes (Residual)

No program in the install uses any of these. They still fault.

- **Handlers read:** `less` 21 (0x57e995), `greater` 22 (0x57e9f5) and
  40–44 (0x57ea4d, 0x57eaab, 0x57eb0e, 0x57eb70, 0x57ebd5). Each checks
  both registers (1..=127) and writes its result to the first register
  through `target` (vtable +0x84). The results:
  - 21: `r1 < r2`;
  - 22 and 40: `r1 > r2`. Despite its table name, 40 (`and`) computes a
    comparison;
  - 41: `r1 != 0 && r2 != 0`;
  - 42: `r1 | r2`;
  - 43: `!(r1 || r2)`;
  - 44: `r1 ^ r2`.
- **Handlers not read:** `not` 23 (0x57ec37), `abs` 25 (0x57ecf5),
  `get_var` 31 (0x57edde), `callback` 34 (0x57ee4b), `inc` 47
  (0x57e34d, which writes `r + 1`), `dec` 48 (0x57e380) and `printreg`
  49 (0x57f1cb).

A later pass can port these when some content needs them. Opcode 40's
name is the one thing to settle first.

## Downloads' load order (Fixed)

The startup's download loop (0x414462..0x414485) walks a list made by
0x43bdc5. That function takes the content scan's object records in
order and keeps the Downloads ones (flags at +0xb4 & 0xc == 8, set at
0x43bd07). For each record it takes the folder of the object's file
(0x4120af, separator kept), skipping a record whose next record has the
same file. A folder already in the list, compared without case
(0x46f874), is not added again. For each folder, 0x57a33d → 0x57244c →
0x572470 lists `*.hit` (0x6cf018) with `FindFirstFile`/`FindNextFile`.

- **Not recursive.** Only the folder itself is listed.
- **No `;` split.** No call path from 0x57a33d reaches the object
  loader's search-path splitter (0x5c2f41, 0x5c3136, the rule #739 and
  #748 ported for `sims-content`). A folder name containing `;` is used
  as it is.
- **Listing order.** NTFS lists whole names, extension included, in
  upper-case order. So `_`, `[`, `\`, `]`, `^` and `` ` `` come after
  the letters, and `a!.hit` comes before `a.hit` (`!` is below `.`).

The port now:

- orders each directory's modules by `module::listing_key`, the
  directory and then the upper-cased file name with `.HIT`, in
  `Module::load_all`. For
  the install's 27 modules this is the lower-case order the port used
  before, in every directory, so no digest moves;
- adds `Module::load_with_downloads(files, folders)` for a caller that
  has the content scan's folder list. A download module in no listed
  folder is never read, so its missing or broken files are no error, as
  in 1.91. `Module::arrange_downloads(modules, folders)` applies the
  same rule to modules already loaded. It keeps the base and expansion
  modules as they are. It keeps a download module only when its file is
  directly in a listed folder, and orders the downloads by their
  folder's first mention, then by `listing_key`. Folders and module
  names are compared by `files::key` (case-insensitive, `/` or `\`,
  trailing separator optional) and never split at `;`.
  `Registry::rank`, which places the downloads after the expansions,
  compares in the same form;
- reads a download module in `load_with_downloads` only when its HIT
  file is a loose file in the folder. The `*.hit` listing finds neither
  a lone HSM or HOT file nor a file inside an archive;
- upper-cases letters past ASCII in `listing_key` too, each to its one
  upper-case letter (`é` to `É`; `ß` stays), as the volume's table does.
  NTFS compares UTF-16 units, which would put letters past U+FFFF before
  U+E000..U+FFFF; here they come after. No install name can show the
  difference.

`sims-audio` cannot see the content scan: it depends only on
`sims-core` and `sims-formats`. Wiring the folder list from
`sims-content` through `sims-game` is follow-up work. Until then,
`load_all` alone loads every download module, by directory and name, as
before.

## MP3 pitch (Residual, sharpened)

- **The pitch path.** Every `patch` write (0x57f625) makes the voice
  (patch +0xa0 → a sample channel whose +0xc0 is the patch's low-level
  voice, vtable 0x6763e0). It then refreshes gains (0x57f759) and pitch
  (0x57f71d). The pitch is `track pitch + patch pitch − 3600`, given to
  the channel's +0x44 (0x57ffba). That computes
  `22050 * 2^((p − 3600) / 1200)` and sets it through 0x5facef →
  0x5f96b4 → `IDirectSoundBuffer::SetFrequency` (buffer +0x80, vtable
  +0x44), clamped to 100..100,000.
- **No bypass.** The only gate is the sound service's ready check
  (+8, [0x6fedc0], set at 0x6034c7), which pan and volume also pass
  through. 0x6763e0 is the only low-level voice class with this setter.
  Play (+0x94, 0x580074) stops and replays the buffer without resetting
  its frequency.

So statically every patch voice, MP3 included, is set to an absolute
22,050 Hz at the default pitch. A 44.1 kHz MP3 buffer would then play an
octave low, unless the MP3 source hands DirectSound data already at
22,050 Hz. Only a run-time check can settle which. The port keeps
playing MP3s at their own speed. Changing that would move every radio
and music digest on a reading that is not yet confirmed, so it is not a
clean fix.

**What would reopen it:** a harness capture of a radio station's buffer
frequency, or of its output pitch.

## Ambience 3D (placement Verified, rendering Residual)

The placement at 0x579d01 matches the port's `pan`:

- `x` and `y` are `(LR − 512)` and `(FB − 512)` times 1/512.
- **Random, both centred:** with `rand?` and both centred, `rand() & 3`
  picks `(0, 1)`, `(0, −1)`, `(−1, 0)` or `(1, 0)`.
- **Random, `LR` centred:** `x` is a random side.
- **Random, `FB` centred:** `y` is a random side.

The debug overrides at 0x579d15 (force random, [0x6f647d]) and 0x579d74
(force the four-way pick, [0x6f647c] / [0x6f6480]) are read only there.
Nothing in the image writes them, so they stay 0 and are inert.
[0x6f6478] only counts cells started (0x579ae8).

The minimum and maximum distances (0x579acd, 0x579ae2) are as recorded
before. What a listener hears is DirectSound's 3D rendering (in software
without 3D hardware, 0x5faf0b), which the port does not model. It pans
by `x` alone. No clean, digest-safe change is available.
