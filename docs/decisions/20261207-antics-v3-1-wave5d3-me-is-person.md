# `sims-antics-verify`: `.antics` v3.1 Wave 5D-3: Pure Person Data Reads Once the Running Object Is a Person

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the behavioral relation of the live checker,
  `crates/sims-antics-verify/src/verify/live/`: `live.rs` (`MY_PERSON_WORDS`,
  `UNKNOWN_PERSON_WORD`, `PathState::{me_is_person, unknown_word_read}`),
  `live/{state,values,interner,describe,difference,bisim,explore}.rs`. The strict
  relation is unchanged.
- **Tests:** `tests/integration/me_is_person.rs` (new, 11 tests), each rewrite run in
  `sims-vm` on people and on an object that is not a person.
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261207-antics-v3-1-wave5d2-algebra-and-pure-reads.md`](20261207-antics-v3-1-wave5d2-algebra-and-pure-reads.md).
- **Not touched:** `sims-antics`, `sims-antics-lift`, `sims-antics-lint` and `sims-vm`. Every
  `sims-vm` line cited here was read, not changed.

## 1. Problem

Lifted code such as

```rust
slot_1 = match sim.route_side { 1 => 0, 4 => 2, 16 => 4, 64 => 6, _ => 0 };
```

lowers to a chain of `==` tests on person data word 37 (scope 18, "my person data").
Dropping the redundant `1 => 0` arm turns one read into four when the word is 1. Every
scope 18 read was an opaque `Read` event that may fault, so the checker rejected the
rewrite.

## 2. What `sims-vm` does (audit)

| Step | Line | Effect |
|---|---|---|
| Resolve scope 18 | `memory.rs:500` → `person(me_id, i)`, `memory.rs:416` | running object (always present), then `object.person` or native error 0x1c (`memory.rs:421`), then `i < 256` (0x21) and `i < person.data.len()` (`memory.rs:424`) |
| Resolve side effects | `memory.rs:137`, `:146`, `:158` | only data word 25 wakes; person words 68/74/84/77/81 act only with **write** intent |
| Read `Cell::Person` | `memory.rs:747`–`754` | plain array read, **except** a word in `world.routing.unknown_words`, which fails (`Unsupported`) |
| Unknown words | `routing/slot.rs:1257` (0x45c418) | the only insert: `(person, 37)` from Go To Routing Slot; writes, removal and travel only remove (`memory.rs:926`, `removal.rs:676`, `lifecycle/residents.rs:505`) |
| Word count | `saved_objects.rs:225`, `objects.rs:684`, `factory.rs:697` | a save holds 80 (pre-0x47) or 256 words; building the object grows them to 256; the factory makes 256. Only test fixtures make fewer |
| Person-ness | `primitives/generic.rs:1104` | nothing clears `object.person` or shrinks its words (Routine 15 swaps in a copy of the same length) |
| Motives (scope 14) | `memory.rs:790`–`796` | fail on a NaN or out-of-range float: **not** modeled, stays an event |

So for `0 <= i < 80`, a scope 18 read fails exactly when the running object is not a
person, except word 37, which also fails while it is unknown. That second condition
depends on the index, so a single index-free check cannot cover word 37.

## 3. Decision

Under the behavioral relation, for scope 18 and `0 <= i < 80`:

1. **Words other than 37.** The first read on a path records one
   `EventKind::RequirePerson` event (no index), which may fault, and sets
   `PathState::me_is_person`. Every read once it is set, of any of these words, is the
   symbol `SymKey::MyPerson(prefix, i)`, keyed by the last event as `MyData` and the
   pure globals are. Two trees that read different words first record the same check,
   so reads of different words reorder and merge.
2. **Word 37.** A read stays a `Read { scope: 18, idx: 37 }` event that may fault,
   unless the last event is such a read (`PathState::unknown_word_read == prefix`); its
   value is `MyPerson(prefix, 37)`, so re-reads with no event between merge. A
   successful read also sets `me_is_person`.
3. **Values change at events.** Any event (a write to scope 18 or 19, a primitive, a
   call, a Random draw, any other read) starts a new prefix, so no value survives it.
   `me_is_person` survives, as `sims-vm` never takes personhood away.
4. **Cut points.** `ProductState` carries each side's `me_is_person`; a cut starts a new
   history, so `unknown_word_read` resets.
5. **Differences.** `RequirePerson` counts as a read (`is_read_kind`): an extra or
   different one is only a possible difference. `MyPerson` is not an input, so
   `can_differ` never makes it a definite one, and an event before it keeps
   `decisive_difference` (`reached_without_events`) from firing.

6. **Only `Expression` reads.** The rule applies where an `Expression` reads an
   operand (`Machine::read`, read intent, `memory.rs:962`). A primitive operand that
   names a person word stays opaque: Relationship (26) resolves its value operand with
   **write** intent in both directions (`primitives/relationship.rs:179`), and with that
   intent words 68, 74 and 84 release portraits and 77 and 81 queue indicator refreshes
   (`memory.rs:146`, `memory.rs:158`). So `safe_tracked_read` (Random range, Get Distance
   To source, Relationship value) does not take the pure path.

Words 80 to 255, scope 19 (another person) and scope 14 (motives) stay opaque events.

## 4. Soundness argument

The `RequirePerson` fault atom is a function of its history, and its condition (the
running object is not a person) is a function of the world, so two trees that make the
check at the same point agree on it. Once it passed, a read of word `i ≠ 37` below 80
cannot fail (every person holds at least 80 words) and changes nothing, and its value
can change only at an event. Word 37 keeps the index in its event, so its extra failure
condition is never shared with another word's check: a tree that reads 37 before 38 and
one that reads 38 before 37 stay apart, and `sims-vm` shows they differ when 37 is
unknown (`word_37_keeps_its_own_read_event`).

### 4.1 Model assumptions

As with `MY_DATA_WORDS` (72 data words) and `PURE_GLOBALS` (32 globals), `Equivalent`
holds for worlds `sims-vm` builds itself: every person holds at least 80 data words, and
`routing.unknown_words` holds no word of the running object other than 37. A caller can
break both through the public entry points (`Interpreter::run_tree` on a hand-built
world, or a decoded snapshot, `sims-sim/src/world/encoding.rs:58`): then
`person[0] == person[0]` and `person[79] == person[79]` are proved equivalent though the
second fails on a one-word person or with word 79 marked unknown. No `sims-vm` code path
makes such a world (§2); if one ever marks another word unknown, it joins word 37 in
`UNKNOWN_PERSON_WORD`'s treatment.

## 5. Review

One Sol (`gpt-6.2-sol`, high) soundness round. Findings:

1. **Fixed (high):** the first version also let `safe_tracked_read` return pure person
   words, so `temp[0] := person[77]; Relationship(value person[77])` was proved equivalent
   to the same with `value temp[0]`, though only the first queues a date refresh in
   `sims-vm` (write-intent resolve, §3.6). Reverted; regression test
   `primitive_operands_naming_person_words_stay_opaque` (checker rejects it; `sims-vm`
   shows the queue differs).
2. **Documented (low):** caller-built worlds that break the assumptions in §4.1.

No spurious counterexample and no strict-mode change were found.

## 6. Tests (`me_is_person.rs`)

- The route-side match with and without `1 => 0`, for words 37, 12, 0 and 79, into a temp
  or a local: proved under the behavioral relation, not under the strict one. In
  `sims-vm`: equal on a person for route sides 0, 1, 2, 4, 8, 16, 32, 64, 128 and -1, and
  both fail with native error 0x1c on an object that is not a person, or at the first
  read when word 37 is unknown.
- Merging: a word read on both branches, two words in either order, a dummy comparison,
  word 37 re-read after a pure read of another word, a loop (cut-point bisimulation).
- Rejected: dropping every read of a word (`sims-vm`: only one tree fails on an object
  that is not a person); words 80, 100, 255, 256 and -1 (`sims-vm`: an 80-word person fails
  on word 80); scopes 19 and 14; 37 and 38 swapped; re-reads after a write to the word,
  another word or another person's word, a primitive, or a Random draw (`sims-vm`: the
  write changes what the re-read sees).
- No counterexample from a difference behind a person word or after its check.
- A Relationship value operand naming a person word stays opaque (words 77, 81, 68,
  12); `sims-vm` queues my date indicator for word 77 only when the operand names it.
