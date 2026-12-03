# sims-vm primitives: 1.91 sweep of the `unverified` markers

*Decided 2026-12-02.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/interpreter/frames.rs` (new `Machine::thread_depth`)
  - `crates/sims-vm/src/memory.rs` (`Machine::wake` uses it)
  - `crates/sims-vm/src/primitives/notify.rs` (uses it)
  - `crates/sims-vm/src/primitives/reach.rs` (a move callback that cannot
    be pushed)
  - doc comments only: `primitives/{expression, generic, change_suit,
    animate, make_character, dialog, distance, direction, reach, grab,
    drop}.rs` and `primitives/dialog/{portrait, text}.rs`
  - `crates/sims-vm/tests/interpreter/visits.rs` and `reach.rs` (one new
    test each)

Every `unverified` marker the sweep was given in
`crates/sims-vm/src/primitives/` was checked against the 1.91 image
(`sims-image-00400000.bin`, base `0x400000`). Each is now one of:

- **Fixed:** the port differed from the 1.91 code; it is changed and a
  synthetic test covers it.
- **Verified:** the port matches the 1.91 code. The doc comment cites the
  addresses. Where the old note said no capture covers the primitive, the
  comment now says it is verified against the disassembly and that no live
  capture exercises it yet; this ADR claims no new capture coverage.
- **Kept:** a scope boundary or deliberate substitute remains. The doc
  comment and the table below give the addresses and the reason.

No save or protocol change: `Saved::FORMAT` stays 18 and `PROTOCOL_VERSION`
stays 12.

## The fix: which frame a Notify or a wake looks at

Notify Stack Object out of Idle (`0x452159`) and the wake (`0x44574b`) both
pick the waiting frame with `0x474f4d` (called at `0x45218e` and
`0x44576b`). `0x474f4d` walks the object's frames up from the bottom, stops
at the first frame whose tree word is -1 (the mark `0x4749b5` pushes through
`0x4752be` before a synchronous run) and returns the frame below it. With no
mark it returns the top frame; a mark at the bottom, or no frames, returns
null. Notify tests for null (`0x452195`) and takes the true branch. The
wake does not test (`0x445776` reads the frame), so 1.91 would fault there;
the port guards it as it did before: the countdown still ends (-2) and no
parameter is written.

The port used `self.base` when the target was the running object in a
synchronous run, and the top frame otherwise. That matches 1.91 for one
level of callback on the running object. It differs in two cases:

1. Synchronous runs nested on one object (for example Run Tree By Name mode
   0 inside a callback): the port looked below the innermost run, 1.91
   below the outermost.
2. A target that is not the running object but is itself in a synchronous
   run further up the chain of calls: the port looked at its top frame, 1.91
   below its outermost run.

`Machine::thread_depth` now does what `0x474f4d` does. The port keeps the
mark in the frame storage rather than in the frame list:
`Machine::write_mark` writes eight words (-1, then zeros and a 1) between the
frame below and the first frame of the run. That gap is the only way two
live frames can be non-contiguous in the storage, so a frame whose offset is
eight words past the end of the frame below, with -1 in the first of those
words, is the first frame above a mark. An object with no frame storage has
never run a tree, so it has no mark.

One more case changes with this: a caller that goes on after a
synchronous run returned a fault leaves that run's frames and mark on the
stack, and a later Notify or wake now looks below that mark.

A mark the original saved is imported as a frame of its own with tree
0xffff (the object import copies the saved stack). `0x474f4d` compares the
raw tree word (`0x474f70..0x474f77`), so `thread_depth` stops at such a
frame too, with or without frame storage. Test:
`notify_stops_at_a_mark_imported_as_a_frame`.

Test: `notify_from_a_nested_callback_ends_the_sleep_below_the_outermost_one`
(`tests/interpreter/visits.rs`). A widget asleep in a Sleep called from its
Main tree runs a callback that runs a named tree at once on its own thread;
the named tree notifies the widget. The widget's Sleep ends (countdown 0,
parameter 0). With the old rule Notify looks at the callback's Run Tree By
Name instead, the countdown stays 19 and the test fails.

The strict day and scenario hashes are unchanged (see Verification), so
the states those runs compare still match. No branch count was taken of
how often either case occurs in them.

## The fix: a move callback Reach cannot push

Reach runs the moved object's grab or put callback through `0x452bed` ->
`0x4749b5` and does not read the result: it goes on to step 2
(`0x45cb60`). When `0x4749b5` will not push the tree (`0x474921`: the start
node is not below the instruction count, as for a tree with no
instructions), the mark it wrote is popped again (`0x474ada`) and it
returns false. The port called the tree regardless, so such a tree trapped
after the object had moved and the Reach never went on. It now uses the
same pushability check and mark as Run Tree By Name
(`primitives/named_tree.rs`).

Test: `a_move_callback_that_cannot_be_pushed_lets_the_reach_go_on`
(`tests/interpreter/reach.rs`): the object moves, step 2 follows and the
Reach takes the true branch. With the old code the turn faults.

## The table

| # | Marker | Outcome | 1.91 addresses | Note |
|---|--------|---------|----------------|------|
| 1 | `expression.rs` motive arithmetic precision | Kept | `0x452ea0..0x452fb5`, `0x452f71`, `0x4fad5c` (from `0x4f1af7`) | Each operator is one x87 op on the motive float and the widened 16-bit word, then `fstp dword`. `0x4fad5c` sets single precision and round to nearest. For a result in a float's normal range the port's one rounding gives the same float. A subnormal result is rounded twice natively (24 bits in the register, then the store), which the port, like `Ext::single` everywhere, does not model: `0x00c00002 / 3` stores `0x00400000` natively, `0x00400001` here. |
| 2 | `generic.rs` routine 6 Escape key | Kept | `0x44fc8b..0x44fcd5`, `0x4b4491`, `0x5da49f` | The call is verified: window +0x2c, skipped when null or unknown to the window manager, message {3, 0x10, 0x1b, 0} to method 0. The port does not model which window that is or what its Escape handler does. |
| 3 | `change_suit.rs` suit registry | Kept | `0x5a044d`, `0x5a223a`, `0x5a25dc`, `0x5a27f2`, `0x5a38da`, `0x5b94ae`, `0x59e60e` | Hash-table find, then a lazy decode. A file that does not decode is a miss. Whether `People::suits` holds the same entries is `sims-content`'s to show. `put_on` fails loudly when the lookup cannot tell (`ResolvedSuit::Unknown`); a definite miss is dressed unnamed. |
| 4 | `animate.rs` clip binds a bone | Kept | `0x597b41..0x597bb4` | A motion binds when its bone index (motion +0xc) is below the skeleton's bone count (skin +0x70..+0x74). The index comes from the content loader, which is not modeled, so a clip with motions is taken to bind. |
| 5a | `make_character.rs` file counter starts at 0 | Verified | `0x4244d2`, `0x424e8e` (in `0x424806`), `0x42616a`, `0x4263c2`, `0x426c3a`, `0x42cd07`, `0x42e1f4` | The constructor clears +0x160 and the neighborhood open resets it. No file is read into it, and every other reference is a copy. |
| 5b | `make_character.rs` GUID clock | Kept | `0x4725d5..0x472613`, import `0x666400`, `0x636c74` | The 1.91 GUID is a wall clock shifted left 16 and XORed with a CRT draw. The port substitutes the low bits of `World::ticks`, because the simulation is deterministic by design. |
| 6a | `dialog.rs` making a record changes nothing | Kept | `0x4443ab`, `0x435d8a`, `0x43601c`, `0x448514` | The port models the formatter, the portrait build and the reads. The other callees of `0x43601c` are listed in the doc comment and have not been audited transitively. |
| 6b | `dialog/portrait.rs` put undone by removal | Verified (portal bit) / Kept (draw order) | `0x4335ad..0x4335b4`, `0x4335d1`, `0x4330d7`, `0x440385`, `0x440397`, `0x433087` | The portal mark runs only for a portal, which a person never is. The put sets the +0x44 request (on the structure at object +0xdc) for `0x440397` to rebuild a draw-order list of the objects on its +0x30 list, for the camera rotation. Any moved object sets it. The port keeps no such list, and the rebuild is not audited further. |
| 6c | `dialog/text.rs` interface +0x64 | Verified | `0x4f2e0a..0x4f2e2a`, `0x4702b1..0x4702bb`, `0x46fff1..0x46fffc` | `USEnglish` gives +0x64 = 1, so the table language byte is 0. The loader maps code c to c - 1 and code 0 to the table's own, so it reads the entries of codes 0 and 1. The string parser files both as language 1. |
| 6d | `dialog/text.rs` token passes change nothing | Kept | `0x44bf1a..0x44caf3` | The searches and string edits (`0x44caf6`, `0x4558a0`, `0x455750`, `0x4557c0`) are known. The callees listed in the doc comment have not been audited for writes. |
| 7 | `notify.rs` nested callbacks | **Fixed** | `0x452159`, `0x45218e`, `0x474f4d`, `0x4749b5`/`0x4752be`; wake `0x44576b` | See above. The rest of the handler is verified too: error 0x15, the tree word masked (`0x47536b`) and the opcode masked (`0x4521b5`), the parameter cleared (`0x47518b`), and the countdown (`0x431dc9`). |
| 8 | `distance.rs` | Verified | `0x451f27`, `0x434148`, `0x66657c`, `0x666dbc`, `0x4fad5c` | No live capture of the primitive on its own. |
| 9 | `direction.rs` | Verified | `0x452003`, `0x4520e9` | No live capture of the primitive on its own. |
| 10 | `reach.rs` | Verified, and **Fixed** for a callback that cannot be pushed | `0x45c9ba`, `0x45c848`, `0x452bed`, `0x474921`, `0x474ada`, `0x45cb60` | See above. No live capture of a Reach. |
| 11 | `grab.rs` | Verified | `0x451dda`, `0x40743b` | The snack-order test checks the state after a Grab, but no capture isolates the handler. |
| 12 | `drop.rs` | Verified | `0x454430`, `0x42228a` | The original passes slot 0 with no container, and the port passes -1. With no container the move takes -1 either way. No live capture of a Drop. |

## Residuals

- **Notify on a frame outside its tree.** When the waiting frame's tree is
  missing or its node is out of range (`0x402052` returns null), 1.91 does
  nothing and takes the true branch (`0x4521b0`). The port fails loudly,
  because a frame that is waiting cannot be in that state.
- **The hook after a rejected push.** When `0x4749b5` pops the mark of a
  tree it would not push, it calls the running object's virtual function
  +8 (`0x474ae5`); the review read it, for a person, as the check of the
  object uses held, which this sweep did not audit. Neither Reach's
  callback nor Run Tree By Name (whose existing path this mirrors) calls it
  there, so a use recorded deeper than the stack would stay until the
  person's next check.
- **Kept boundaries.** Items 1, 2, 3, 4, 5b, 6a, 6b (draw order) and 6d. Each
  needs work outside this primitive to settle: the FPU control word at
  start-up, the interface's window stack, the content registry and bone
  binding (`sims-content`), and a transitive audit of `0x43601c`, the
  draw-order rebuild `0x440397`
  and `0x44bf1a`'s callees.
- **Live captures.** Distance, Direction, Reach, Grab, Drop and Notify's
  nested case are verified against the disassembly only. This ADR claims
  no capture coverage of them.
- **Subnormal motives.** Item 1's double rounding of a subnormal result.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --release --workspace
  --all-targets -- -D warnings`.
- `cargo test --release -p sims-vm`, both with `SIMS_INSTALL` unset and with
  `SIMS_INSTALL` and the scenario captures set. The strict day and
  scenario hashes are bit-exact.
- `python3 scripts/check_repository.py --history HEAD`: 0 violations.
