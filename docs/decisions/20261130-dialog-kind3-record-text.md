# Each text-entry dialog keeps its own text, a real install's non-modal dialog, and the vacated lot's trip drop

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-sim/src/world.rs`, `tests/integration/world.rs`
  - `crates/sims-vm/src/primitives/dialog.rs`, `tick.rs`, `dialog_non_modal.rs`, `both_ways.rs`, `boot/save.rs`, `coop.rs`, `lifecycle.rs`, `travel.rs`, `removal.rs`, `tests/interpreter/tick.rs`, `tests/interpreter/deletion.rs`
  - `crates/sims-game/src/neighborhood/lot_saves.rs` (loading a world snapshot)
  - `crates/sims-net/src/protocol.rs`, `tests/integration/lockstep_memory.rs`
  - `crates/sims-game/tests/integration/non_modal_dialogs.rs`, `install_non_modal_dialog.rs` (new, in the merged integration binary)
- **Track:** Game parity wave, Track B.
- **Resolves residuals of:**
  - [20261127-coop-non-modal-dialogs-and-sell-refund.md](20261127-coop-non-modal-dialogs-and-sell-refund.md): one text shared by every text-entry answer; no test with a real install's non-modal dialog.
  - [20261129-travel-path-a-and-coop-modal-robustness.md](20261129-travel-path-a-and-coop-modal-robustness.md): "The vacated lot's drop" of a pending trip request is untested.

Format changes, each read back from the version before:

- `Saved` goes from format 13 to 14.
- The co-op protocol goes from 6 to 7.

`World::encode` (snapshot format 32) and the world hash are unchanged.

## Decision 1: the text lives with its dialog until its caller reads it

Read from the disassembly:

- The Dialog primitive's status switch is at `0x4519d1`. Status 2, the first button, goes to `0x451a6b`.
- At `0x451a6b..0x451a85`, when operand 5 (bits 0 to 6) is 3, it copies the record's text (`+0x44`) to the global string at `[0x6e4ac0]`. The game reads the typed text from that global, for example Make New Character's name.
- A text-entry dialog (kind 3) has one button, so its text reaches the global only when its caller's next `Dialog` reads a first-button answer. Until then each record holds its own text.
- The read takes the caller's first record (`0x44435c`). A shown record there is closed and counts as none, so a new record is made. A caller that posted two informs and then asks a text-entry dialog can therefore make two text records, both answered before it reads either. Its reads take the first record's text, then the second's.

Before, an answer wrote the global directly (`Lot::last_dialog_text`). That covered a modal answer and every non-modal one. So two text-entry dialogs answered before either caller ran both read the second answer's text.

The port now does what the original does:

- **Where the text is kept.** `sims_sim::Dialogs::texts` maps each caller to a list: entry `n` is the text of the caller's `n`th record that holds one (`Dialog::holds_text`: kind 3, status 2). It sits beside `Dialogs::records`, not in `Dialog`, because other crates build `Dialog` literals.
  - It is `#[serde(skip)]`, so `World::encode` and every world hash are as before.
- **Answering.** A first-button answer to a kind-3 record stores its text at that record's place in its caller's list (`Dialogs::keep_text`):
  - a modal answer, at the end of the update (`tick.rs`);
  - `Lot::answer_non_modal` and `Lot::answer_non_modal_in_coop`;
  - play mode's at-once answer to a non-modal text-entry dialog it does not present, with an empty text.

  An answer that only closes an inform stores nothing: an inform's caller has gone on and never reads it.
- **Reading.** When `Dialog` reads status 2 with kind 3, it takes the first record's text (`Dialogs::take_text`, before the read closes the record) into the global (`Machine::dialog_text`, then `Lot::last_dialog_text`). It does this at `0x451a6b`'s place.
- **Dropping.** `Dialogs::prune_texts` makes each caller's list one per record that holds a text: a record read, closed, or removed with its caller takes its text with it.
  - It runs at the end of each update, after the queued removals, and on every save and decode, so a save or a co-op snapshot holds only the texts of the records it holds.
  - The co-op fingerprint reads the same view (`Dialogs::aligned_texts`), so a removal outside an update does not set peers apart.
  - A record of the same caller ahead of it, such as an inform still shown, does not drop it. The original's text stays on its record until the read.
  - A record that holds a text none was kept for (from a save made before texts were kept) reads an empty one.
- **Objects taken away.** An object that reuses an id never reads the text of the object that had it:
  - the deletion (`removal.rs`) drops the deleted object's texts where it frees the id;
  - the orphaned-person purge and the travel strip now drop the person's dialog records and texts, as the deletion of a lot's objects does.
- **Speculative ticks.** The both-ways speculative tick (`both_ways::Cells`) now copies and compares the global's cell too, since the read writes it.

### Saves and co-op

- **`Saved` format 14.** It adds `dialog_texts` after format 13's fields. A save and a restore keep each text.
- **Migrating format 13.** A format-13 save had only the global. Its migration gives each record that holds a text the global's text. That is the text such a save's caller would have read.
- **World-only save slots.** A world snapshot (`WorldSnapshot`) carries no texts. Loading one splices its world into the open lot's `Saved`, which would lend that lot's texts to the snapshot's records. Loading one now forgets them (`Saved::forget_dialog_texts`), so each record that holds a text reads an empty one. Saving a lot through the same splice keeps its own texts.
- **Co-op.** The co-op fingerprint tail (`CoopWorldFingerprintTail`) gains the texts, so peers that differ in one are told apart. The co-op snapshot is a `Saved`, so a joiner gets them. The protocol goes to 7.
- **Commands.** `Command::AnswerNonModalDialog` already carried a kind-3 answer's text (`DialogAnswer::text`), so each peer stores the same text for the same caller.

### Tests

- **`sims-sim`:** the encoding and hash leave the texts out; the prune keeps a text only while an answer waits; one caller's texts go in its records' order and are read in that order.
- **`sims-vm` unit:**
  - each non-modal text answer keeps its own text, and an inform's gets none;
  - format 14 round-trips, and format 13 migrates;
  - two co-op text answers in one batch keep their own text on host and peer with equal fingerprints, a joiner's snapshot carries them, and the fingerprint differs when one text differs.
- **`sims-vm` interpreter:**
  - two modal text dialogs asked in the same tick each deliver their own text to their own caller, read in separate ticks;
  - one caller with two answered text records reads the first record's text, then the second's.
- **`sims-game`, on the open pack:**
  - two non-modal text fields typed and submitted keep their own text through a tick and a save/restore, and a record removed takes its text with it;
  - in co-op, a peer's answer and the host's each keep their own text on both, and the world hashes agree.

## Decision 2: a real install's non-modal dialog, end to end

`install_non_modal_dialog.rs` (skipped without `SIMS_INSTALL`) runs a non-modal dialog that install code raises, through `Game`.

Which install code raises one was read from the lifted corpus:

- The only non-modal dialogs (operand 7 bit 7) are informs (bit 0), asked by the help object and the tutorial object.
- No install house holds the tutorial object, so the test cannot open one that runs it.
- All but four are kind 4, a message. The original arms its 40-second timer only for kinds 0 to 2 (`0x436c89`, `sims_ui::dialog_timer::auto_answer_status`). The four exceptions are kind-0 dialogs of the tutorial object.

How the test drives it:

1. It opens the test suite's default install house, in play mode.
2. It answers that house's first dialog with a press. The object that asked it is the help object.
3. Through a save and a restore, it sends that object's thread into its own tree 4123. That tree asks a kind-4 non-modal inform with the install's text, then waits for a press without asking again.

The first test checks:

- the dialog is drawn and nothing waits for the player, while ticks keep running;
- 80 s of game time do not answer it, because a message has no timer;
- it survives a save to a `Snapshots` store in a `TempDir` and a restore. The temporary folder's entries with the test's prefix are the same after the guard drops as before;
- a press of its button closes it (status 5), and it is not asked again.

The second test makes the same record kind 0, as the tutorial object's are. Its timer runs, does not answer at 40 s less 1 µs while ticks go on, and answers at 40 s.

## Decision 3: the vacated lot's pending trip

`lifecycle::tests::a_vacated_lot_drops_its_pending_trip_request_through_a_reload` (skipped without `SIMS_INSTALL`) runs twice, once evicting and once bulldozing the lot:

1. It enters an occupied lot and sets a pending trip request with its asking frame.
2. It saves and leaves, then checks that the stored bytes hold the request.
3. It evicts or bulldozes the lot.

It then checks:

- the stored bytes hold neither the request nor its frame, in the world or in `Saved`;
- the lot reloads asking for none, and 30 ticks later still asks for none;
- after it saves and leaves again, the stored bytes still hold none.

With `saved.drop_trip_request()` removed from `evict_or_bulldoze`, the test fails.

## Residuals

- **Records whose caller left.** The deletion still leaves a deleted object's dialog records, as before this change. Its texts go with it, so such a record reads an empty text.
- **Order, not identity.** A caller's texts are matched to its records by order. Only a read takes a text-holding record away (the caller's first), and removals take all of a caller's records, so the order holds. A path that removed one answered record from the middle would shift the texts after it. None is known.
- **The timer on a real install record.** The 40 s timer is tested on a real install record only after changing its kind. The kind-0 non-modal dialogs that would run it unchanged belong to an object no install house holds.
