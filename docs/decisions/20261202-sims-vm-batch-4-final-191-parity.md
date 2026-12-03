# sims-vm batch 4: the last 1.91 markers, the SLOT word-20 guard and clip binding

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:** `crates/sims-vm/` only:
  - `program/lookup.rs`, `selection.rs`, `people.rs`,
    `primitives/{animate, reach}.rs`, `animator/base.rs`, `restore.rs`,
    `objects.rs`;
  - doc comments in `boot/step.rs`, `animator.rs`,
    `animator/{walk, turns}.rs`, `head.rs`, `frame.rs`, `tick.rs`,
    `tick/end_of_update.rs`, `placement/{removal, redraw, find}.rs`;
  - tests in `program/tests.rs` and
    `tests/interpreter/animate/animate_and_look.rs`.

This is the last batch of the 1.91 sweep, after
[batch 3](20261202-sims-vm-batch-3-191-parity.md). It takes the 20
markers still flagged unverified in `sims-vm` and two follow-ups:
batch 3's residual on definition word 20, and the clip binding that
[#713](20261202-content-and-people-191-registry-and-zoning.md) left as a scope
boundary. Each was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`). After it, `sims-vm/src`
holds no marker of that kind.

Outcomes are as in batch 3:

- **Fixed:** the port differed, is changed, and an install-free
  synthetic test covers it.
- **Verified:** the port matches. The check is against the disassembly
  unless the row says a capture covers it; a "static sweep" follows
  direct calls only.
- **Kept:** the port still differs, or a question stays open. The doc
  comment and the table give the addresses and the reason.

Every strict pin stays bit-exact: the full-day capture, the first-ticks
capture, the imports and the five scenarios.

No save or protocol change: `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## Fixes

### Definition word 20 of 0 names no SLOT, for every reader (`program/lookup.rs`)

The base constructor (`0x431aaf`) parses the definition's SLOT
(`0x46e2d1`) only when word 20 (+0x28) is not 0 (`cmp word [def+0x28], 0`
at `0x431afb`). That parse fills the container records (+0x130) and the
routing slot table (+0x13c, +0x148). A definition whose word 20 is 0 has
neither, whatever its file holds.

Batch 3 guarded only the selection's flag test. This covers every
reader in `sims-vm`. `Program::slots` and
`Program::containers` still looked up SLOT 0 for such a definition, so
the head slot, Reach, Snap, Find Location and the stars could see entries
1.91 never made. Both now go through one helper, `slot_chunk`, which
gives no chunk for a word 20 of 0. `Program::routing_slot` reads
`Program::slots`, so it follows. `Interpreter::head_slot_flag` drops its
own check.

Three installed files have a definition with word 20 of 0 beside a SLOT 0
holding two container entries. None is a person, and no pinned run makes
one.

Test: `a_definition_whose_word_20_is_0_has_no_slots` (word 20 of 0 beside
a SLOT 0; word 20 of 5 naming SLOT 5).

### A layer binds only motions whose bone the skeleton has (`people.rs`, `primitives/animate.rs`)

A layer's start (`0x597a88`; a restored layer's make, `0x597874`, calls
it too) walks the clip's motions (`0x597b41..0x597bb4`). A motion binds
when its bone number (motion +0xc) is inside the skin's bone vector
(skin +0x70 to +0x74) and the entry there is not null, that is, when the
person's skeleton has a bone of the motion's name. The skin's bones are
the skeleton's (`0x598da3`, from the skin's constructor `0x5a06d4`). Each
bound motion adds a binding, with its event cursor, to the layer's vector
(+8 to +0xc, counted at `0x597c66`); a motion whose bone the skin lacks
gets neither (`0x597b7a`), so its timed events are never reached. A
layer that binds nothing never advances
(`sims_sim::animator::Layer::update`).

The port took every clip with a motion to bind, and every motion's events
to be reached. `people::clip_binds` now asks `sims_content::Clip::binds`
against the person's skeleton (`people::binding_skeleton`), and every
layer start uses it: Animate (`lookup_animation`), the base and carry
starts and the stop (`animator/base.rs`), Reach (`primitives/reach.rs`),
and a load's restored layers (`restore.rs`, by type, as the person may not
be on the lot yet, with the `People` the load is given). Both event
dispatches (`clip_events.rs`, and the restore's forced update) pass over
a motion whose bone the skeleton lacks (`people::track_binds`); its
cursor stays at 0. A live-restored base layer fails only if a bound
motion has events.

Where there is no skin to check, every motion is taken to bind, as
before: a program with no skeleton at all (a fixture), a skeleton with no
bones (the open pack's clean-room stand-in), and a type whose skeleton the
read-only lookup (`people::skeleton`) does not find. The last is kept
rather than failing: the person factory can resolve a skeleton through a
catalog or body row that lookup does not see, and a load reads its people
before the registry it builds is the world's.

Tests: `a_clip_binds_only_a_motion_whose_bone_the_skeleton_has` (a channel
naming the skeleton's bone binds; another name, or the same name in
another case, does not, and that layer does not advance; no skeleton, or
one with no bones, binds), `only_a_bound_motions_timed_events_are_handled`
(two motions with events, one bone present: only its event is queued)
and `only_a_bound_motions_events_are_reached`.

## The table

| # | Marker | Outcome | 1.91 addresses | Note |
|---|--------|---------|----------------|------|
| 1 | `boot/step.rs:252` (idle backlog) | Kept | `0x46d9d6`, `0x46da42..0x46dac7`, `0x4732de`, `0x4732fb..0x47330c`, `0x46da49`, `0x473311`, `0x4d1a8b`, `0x4764fe` | The idle call runs one update per whole period in its backlog (simulator +0xc4), capped by +0xd0, while +0xbc is at least +0xc0. How many fall in one call is the wall clock's, which the input schedule does not record, so every update is taken to follow a poll. |
| 2 | `boot/step.rs:314` (0x6e54a8) | Verified | `0x46da90`, `0x4f8405` (switch `0x4f8815`, case 52 at `0x4f9936`), `0x48d068`, `0x48d0b9` | Zero-initialised. Its one lasting writer is typed text command 52, which the simulation does not take. The pie menu saves it and puts it back. |
| 3 | `boot/step.rs:316` (+0xd4 and the peek) | Verified (writers) / Kept (pie case) | `0x46da75`, `0x46da86`, `0x46da98`, `0x46dacc`, `0x46ce47`, `0x4f9ecd` (command 70), `0x48cbec`, `0x48d56c`, `0x48d07d..0x48d0b0` | +0xd4 starts 0 (`0x46ce47`). Command 70 sets it, and the pie menu sets it to 1 while it runs modally. A pie open with a message waiting would leave global 11 set and serve no request in 1.91; the port does not model the modal pie inside an update. The draw-timer point stays as it was. |
| 4 | `animator.rs:74` (presentation) | Verified (static sweep) / Kept (three cases) | `0x434101` (`0x58f873`), `0x4325b5`, `0x43264c`, `0x434657`, `0x58faf6`, `0x599427`, `0x599469`, `0x58f898`, `0x6f6d70`, `0x58dc9b`, `0x58f756..0x58f7ee`, `0x58f8f1..0x58fa91`, `0x58fa3d`, `0x58fa7f`, `0x585a46` | The face, the anchor fields and the draw fields are presentation. Kept: the climb's data word 14 write; a person in the head slot ticked again; an object with no graphic read through null. The tail follows the head slot (the third container entry), not the hand. |
| 5 | `animator.rs:292` (stop-walk trig) | Kept | `0x58e125`, `0x58e1a0..0x58e1a2`, `0x58e1a5`, `0x58e1c2` | The cosine is stored as a float and matches the FPU (#710's `Ext::cos`) for directions within about 41,700 eighths. The sine stays in an 80-bit register (64-bit mantissa) for the product, where the port's libm rounds to 53 bits. The direction is a stored float without bound. |
| 6 | `animator/walk.rs:76` | Kept | as row 5 | Same text, short form. |
| 7 | `animator/turns.rs:227` (sidestep trig) | Kept | `0x58f3de` (FCOS), `0x58f431` (FSIN), `0x58f433..0x58f45d` | Both of the float at ebp-0x5c and kept in registers for the products. The angle is an arc tangent anywhere in -pi..pi, past #710's float-rounded check. |
| 8 | `head.rs:60` (skin at rest) | Verified | `0x5a06d4`, `0x5a0384`, `0x5a074f`, `0x598da3`, `0x598efc`, `0x5864a4`, `0x595947`, `0x595a5c..0x595a8f` | The skin's constructor copies the registered skeleton's rest translation and rotation as read from the file. The registered skeleton was not swept for other writers. |
| 9 | `frame.rs:53` (the body) | Verified (static sweep) / Kept (bit 3) | `0x58a178`, `0x58a1e4`, `0x58a1f8`, `0x58a201`, `0x58a20a`, `0x58a21a`, `0x58a224`, `0x58a2e5`, `0x58c3cf`, `0x58c3dc`, `0x583559`, `0x409315`, `0x457f60` | The doc was stale: dressing ports the body. Kept: with definition flag 8 and word 8 above 0, every call sets +0xd9, +0x109 and the skin's +0x94, so the draw updates the skin again at the same clock. Setting the port's `skin_dirty` there would trip the later-draw check, as +0xd9 is not kept anywhere. |
| 10 | `frame.rs:90` (pose, bounds, censor, out-of-view) | Verified (static sweep) / Kept (+0x109, pose) | `0x5a1092`, `0x5a15bc`, `0x6f7700..0x6f775c`, `0x6d2038..0x6d2040`, `0x45e414`, `0x5929cb`, `0x4ac707`, `0x590b8b`, `0x58da2c`, `0x58f878`, `0x5994c3`, `0x590a3f`, `0x590b6e`, `0x59615b`, `0x59638f`, `0x595f32` | Censor and out-of-view writes are presentation. The bounds' +0x109 and the pose's bones are read by the simulation; the port fails on +0x109 where it matters and poses again from the layers for the head. |
| 11 | `tick.rs:51` (headlines, scale, 0xf7) | Verified (static sweep) / Kept (two cases) | `0x46e004`, `0x46e0d0`, `0x434101`, `0x4325b5`, `0x43264c`, `0x5a0932`, `0x45cd0b`, `0x45e4d9`, `0x4a8683`, `0x4ab992`, `0x46876f` | A headline step writes only its record; the duration is already counted. Only the house view takes 0xf7, and its outdoors memo matches `Room::outdoors`. No random draws. Kept: the redraw climb's word 14 write, and the scale matrix's readers (not traced). |
| 12 | `tick.rs:56` (view and panel handlers) | Verified (static sweep) | `0x4a82db`, `0x4a83df`, `0x4a869e`, `0x438fe7`, `0x4b0615`, `0x4c3ea5`, `0x4c41ea`, `0x4c4209`, `0x4c41bf`, `0x4a4a29..0x4a4aaa`, `0x49c9a9..0x49c9f9` | The panels' terrain redraw seeds the game's stream and puts it back. The heap allocator was not followed. |
| 13 | `tick.rs:104` (`TICK_BUDGET`) | Kept | `0x4434cd`, `0x443800..0x44382e`, `0x427118`, `0x423f30`, `0x6c4d70`, `0x474bff..0x474c0b`, `0x474ea1` | 1.91 resets the budget at every registration: 10,000 + 15 × (ID vector length) + 15 × n², n the neighborhood's characters of the right kind. A run gets one instruction fewer than the value. 458,605 in a capture, 459,550 in the image. Following it needs the registry's ID high-water mark, which is not kept; `sims-antics` uses the constant as the game's limit. |
| 14 | `tick/end_of_update.rs:439` | Verified | `0x442563`, `0x6e4f64`, `0x4f961d` (command 41) | A dword (the comment said byte), zero-initialised, set only by a typed text command. |
| 15 | `placement/removal.rs:120` | Kept | `0x45e791..0x45ecee`, `0x45ecf1`, `0x45e6cd`, `0x45ea80`, `0x45ed40`, `0x45e86e`, `0x444306`, `0x59053c..0x5905ef`, `0x5907a6..0x59087b` | The last reset reads no animator in its own code, but runs trees at once (Reset, function 4 of queued actions' targets, the used objects' resets) that may read person words 41, 42 and 45. |
| 16 | `placement/removal.rs:275` | Kept | `0x58da2c`, `0x5847c6`, `0x58f6c6`, `0x58f6e4`, `0x590b8b`, `0x6e48c0`, `0x590cf2`, `0x58a20a`, `0x4332e9` | Byte +0x109's writers are listed; whether the view drew the person is not kept. |
| 17 | `placement/removal.rs:288` | Kept | as row 15 | Same trees. |
| 18 | `placement/redraw.rs:28` | Verified (static sweep) | `0x416a08`, `0x5867bf`, `0x5867e6`, `0x585515`, `0x58605d`, `0x59875c`, `0x51d372`, `0x585a46` | The redraw writes only the graphic (vtable `0x671d6c`). The tick's tail ends with the graphic's own tick, not a redraw (corrected). |
| 19 | `placement/redraw.rs:91` | Verified (static sweep) | `0x57a54c`, `0x573338`, `0x573617`, `0x570dc9`, `0x570e61`, `0x57a6fb`, `0x592132` | The sound manager reads nothing the refresh writes. |
| 20 | `placement/find.rs:596` | Verified | `0x6e4ad4`, `0x4f89c7` (command 10), `0x4b2b24`, `0x4b2b73`, `0x4b30a5` | Zero-initialised, set for good only by a typed text command; 0x4b2b24 saves, clears and restores it. |
| F1 | #717 residual (`0x431afb`) | **Fixed** | `0x431aaf`, `0x431afb`, `0x46e2d1` | See above. |
| F2 | #713 R2 (`0x597b41..0x597bb4`) | **Fixed** | `0x597a88`, `0x597874`, `0x597b41..0x597bb4`, `0x598da3`, `0x5a06d4` | See above. |
| F3 | #718 note (`read_types` doc) | Not touched | | `load.rs` is not changed by this batch. |

Also corrected on the way: `selection.rs`'s deselect redraw (the climb's
word 14 write) and `restore.rs`'s load path (0x434101 at `0x591dfb` is the
draw-state mark, not a clock read).

## Residuals

- **The tick budget** (13). 1.91 recomputes it at each registration and
  gives one instruction fewer; the port keeps the captured constant,
  which `sims-antics` also uses.
- **The modal pie with a message waiting** (3), and **the idle backlog's
  batching** (1).
- **Trig precision** (5, 6, 7). The FPU keeps sine and cosine products at
  64 bits where libm rounds to 53; #710's float check covers only stored
  floats of bounded angles.
- **The body's flag-8 path** (9): +0xd9, +0x109 and skin +0x94 are not
  kept, so the forced skin update at the same clock is not modeled.
- **The pose's bones and the draw bounds' +0x109** (10).
- **The draw-state climb's data word 14 write** (4, 11), done here only
  when links are captured; **a person or graphic-less object in the head
  slot** (4); **the scale matrix's readers** (11).
- **What a removed person's last reset runs** (15, 16, 17): trees that
  may read person words 41, 42 and 45.
- **Binding where the lookup fails** (F2). A type whose skeleton the
  read-only lookup does not find, or finds differently from the factory
  (a sibling skeleton a load's catalog registers before the registry is
  the world's), binds every motion, as before this batch. 1.91 binds
  against the skin it built; keeping that skeleton per person is new
  state, left out here.
- **Snapshots taken before this batch.** A layer's `bound` is saved with
  it, so a port snapshot written before this change keeps the value it
  was started with. A house file's layers are bound again as they are
  restored.
- **Outside this PR's scope:** `sims-antics` relies on `TICK_BUDGET`
  (batch 3's version-5 SLOT residual is fixed in `sims-formats` by
  [#721](20261202-formats-slot-v5-and-ui-hud-language.md)); and the
  renderer (`sims-render`, `assets/objects.rs`) still reads SLOT 0 for a
  definition whose word 20 is 0, which matters only for a containment
  link such a definition cannot have in 1.91.
- **Static sweeps** follow direct calls only, and resolved virtual calls
  where the vtable was known. Nothing in this batch is checked against a
  live capture beyond the existing pins.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `cargo test --release -p sims-vm --no-fail-fast`, both with every
  `SIMS_*` variable unset and with `SIMS_INSTALL`, `SIMS_UD2_AFTER` and the
  five scenario captures set. Every pinned hash is bit-exact.
- `Saved::FORMAT == 18`, `PROTOCOL_VERSION == 12`; no files left in
  `$TMPDIR`.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
