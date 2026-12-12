# `sims-antics`: `.antics` v3.4 Wave 10A-1: `.on(o)` on Three More Primitives; Direct `||` Exit Guards Measured and Left; Brace-less `match` Arms Pinned

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:**
    - `prim_schema.rs`: Find Location For (16), Run Tree By Name (28) and Special Effect (35)
      now have target `Cursor`.
    - `v2/cursor.rs`: `.on(o)` takes `RunTreeByName`, `FindLocation` and `SpecialEffect`
      (`cursor_target`, `TARGET_NOUNS`, the refusal message and the module docs). Every
      `.on(o)` now refuses a chain operand that runs code (section 5).
    - `v2/temp_bindings.rs`: a `#[temp]` binding may be the `o` of `.on(o)` (section 5).
  - **Tests:** `sims-antics`: `tests/integration/v3_4_wave10a1_shortcircuit_targets_braceless.rs`
    (new).
- **Not in scope:** the lift, lint and verify crates, `format_v2_source` (Track A moves the
  emitter to brace-less arms in Wave 10A-2), `docs/roadmap.md` and open-pack.
- **Byte parity:** `v113-9d2` `beh` and `strict` and open-pack build byte-identical to `main`
  (`d81c38c20`). Every `.air`, `.iff` and `.wav` hash and the pack archive match: 0 lines
  differ.
- **Builds on:**
  - Wave 3B (`prim_schema`'s `Target` column and `.on(o)`).
  - The readability-guards decision
    ([`20261130-antics-readability-guards-and-engine-words.md`](20261130-antics-readability-guards-and-engine-words.md)),
    which proved when a flat `||` exit guard may jump straight to its exit.
  - Wave 9D-2's guard joins
    ([`20261211-antics-v3-3-wave9d2-guard-joins-beh-clamps-and-tuples.md`](20261211-antics-v3-3-wave9d2-guard-joins-beh-clamps-and-tuples.md)).
  - Wave 9E-1's match arms.

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `if a \|\| b { break; }` / `continue` as direct jumps | **Measured and left** (section 3.1). 1,206 more `beh` guard pairs would join with no more nodes or locals. Each of them changes the last result a test or the exit target can read. |
| `if a \|\| b { return ..; }` | **Already free** (section 2.3). All 274 `beh` and 235 `strict` pairs that build were already byte-identical. |
| Wave 9D-2's temp-read blocker | **Inherent** (section 3.2). It is a source rule, and the guards apart refuse the read too. |
| `.on(o)` on `RunTreeByName`, `FindLocation`, `SpecialEffect` | **Kept** (section 2.1). 286 corpus sites, all byte-identical. |
| `action_label` explicit object | **Left** (section 3.3). Action String reads the cursor as an argument; it acts on nothing. |
| Typed temp arguments for `run_functional_with_icon` | **Left** (section 3.4). The temps outlive the call, and their meaning depends on the function. |
| Typed arguments for `job_field` | **Left** (section 3.5). No site writes the temps next to the read. |
| Brace-less `match` arms | **Already supported; pinned** (section 2.2). 6,202 corpus arms build byte-identical, and the formatter keeps them. |

## 2. Kept

### 2.1 `.on(o)` on Run Tree By Name, Find Location and Special Effect

`P.on(o)` is source sugar for `stack_obj = o;` followed by the statement holding `P`. It is
allowed only where `P`'s primitive acts on the cursor's object (`prim_schema`'s `Target`).
`sims-vm` shows these three do, in every mode:

- **Find Location For** (`find_location.rs`) places the stack object, or takes it off the lot.
  Without one it raises native error 0x15.
- **Run Tree By Name** (`named_tree.rs`) first looks up its name; no name is the false branch
  before it looks at the stack object. In each of its three modes it then runs a tree of the
  stack object's type, found among its file's trees. Without a stack object it raises native
  error 0x15. `.global()` picks only the string table.
- **Special Effect** (`special_effect.rs`) shows its effect over the stack object. Without one
  it raises native error 0x17.

Their rows now say `Cursor`, and `cursor_target` names the three nouns:

```rust
RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).on(x).run();
FindLocation::new(FindLocationMode::OffLot).on(x).run();
SpecialEffect::new(1).duration(5).size(2).on(x).run();
```

Each line builds the bytes of `unsafe { stack_obj = x; }` followed by the same call without
`.on(x)`. As for every `.on(o)`, the cursor holds `x` afterwards.

**Corpus probe.** Each `unsafe { stack_obj = X; }` directly followed by one of these statements
was rewritten to the `.on(X)` form (a statement, `if`, `if !` or `while` condition). Every site
builds the same object bytes:

| Noun | `beh` | `strict` |
| --- | --- | --- |
| `RunTreeByName` | 97 | 70 |
| `FindLocation` | 26 | 13 |
| `SpecialEffect` | 39 | 41 |
| **Total** | **162** | **124** |

On `main` all 162 `beh` rewrites fail ("unknown ... modifier '.on()'").

The lint's `cursor_target` rule folds only a plain `stack_obj = o;` statement. The corpus spells
these `unsafe { stack_obj = o; }`, so no `beh`, `strict` or open-pack finding appears.
Teaching the lift to emit `.on(o)` for the three nouns is Track A's.

### 2.2 Brace-less `match` arms

The parser already takes a bare arm in both kinds of `match`:

- in a statement `match`: `pat => stmt,` (an assignment, a call, `break`, `continue`,
  `return ..`), including a last arm without a comma;
- in a value `match`: `pat => expr,`, including `pat => return ..,`.

Each builds the bytes of `pat => { stmt; }`, and `format_v2_source` keeps both spellings as
written. Nothing new was needed, so this wave pins the behaviour with tests (section 4).

A bare `return` in a value `match` must sit in a `let x = match ..` like its braced form; the
assignment `x = match ..` refuses both.

**Corpus probe.** Every one-line `pat => { stmt; }` arm in a file was rewritten to
`pat => stmt,`, one variant per file:

| Corpus | Files | Arms | Same bytes | `fmt --check` |
| --- | --- | --- | --- | --- |
| `beh` | 449 | 4,903 | 449 | clean |
| `strict` | 183 | 1,299 | 183 | clean |

`fmt --check` on `v113-9d2` `beh` and `strict` reports no file that would change, so the
corpus is idempotent under `format_v2_source`. This wave does not touch the formatter's
output: braced arms stay braced until Wave 10A-2.

### 2.3 `||` guards that return

`if a || b { return v; }` with no `else` already lowers through a single-pass `while true`
block, which builds no node of its own. Every corpus pair that builds was already
byte-identical to the guards apart:

- `beh`: 274 of 274;
- `strict`: 235 of 235.

## 3. Measured and left

### 3.1 Direct jumps for every `||` loop-exit guard

**What was tried.** `if a || b { break; }` (or `continue`) with no `else` jumps straight to the
exit, one test node per operand, only where the readability-guards rule holds:

- each test overwrites the last result with its first node, without reading it, faulting,
  yielding or calling;
- a negated test jumps only to a target that ignores the last result;
- a negated last test falls through only to code that ignores it.

Elsewhere the guard tests through a `__cond` local, one node and one local more than the guards
apart. The trial sent every such guard through the logic-tree lowering (Wave 7H-1), which
joins any tests with direct jumps, as long as each is a simple `.air` condition.

**Measured.** The probe joins each pair of adjacent same-exit guards, then each whole run, and
compares the object with the original:

| Probe | `main` same / larger / refused | Trial same / larger / refused |
| --- | --- | --- |
| `beh` pairs (1,731) | 350 / 1,159 / 222 | 1,556 / 27 / 148 |
| `beh` runs (1,389) | 312 / 911 / 166 | 1,250 / 24 / 115 |
| `strict` pairs (2,106) | 300 / 0 / 1,806 | 1,263 / 0 / 843 |

`strict` pins `node_order`, so a larger tree there is refused, not larger.

In `beh`, 1,206 more pairs built the same bytes:

- 1,073 with `break` (1,000 larger and 73 refused on `main`);
- 133 with `continue`.

`return` gained nothing. The trial kept byte parity on `beh`, `strict` and open-pack, once it
excluded `cancel_on_abort` loops and inline helpers with a `return`.

**Why it is left.** The trial broke two `sims-antics-lift` tests from the readability-guards
work. They run the built trees in `sims-vm`:

- **A negated test before a reader.** In `if !(temp[0] == 1) || temp[1] == 2 { break; }`
  followed by `gosub_found_action()`, the test node jumps on false. The loop is left with the
  last result false, and `gosub_found_action` records that in bit 0x20 of the previous
  action's flags. Through the `__cond` local it is left true.
- **A call as the first test.** In `if f(sim) || temp[1] == 2 { break; }`, the tree `f` sees
  the last result it is entered with. Through the `__cond` local that is true; directly, it is
  whatever came before the `if`.
- **Fallible operands.** These are pinned the same way. A read that may fault leaves the last
  result as it found it.

The gained pairs are almost all of these kinds: calls to other trees (routing, waiting,
helpers), attribute reads through an object word, and negated tests. Excluding them leaves
exactly the cases the existing direct path already takes. So no sound subset is worth a rule,
and the change was reverted.

Wave 7H-1 accepted this difference for mixed `&&`/`||` trees. For flat `||` guards the
readability-guards decision settled it the other way, and its VM tests hold.

New tests pin both sides of this boundary:

- A guard over tests that overwrite the last result (`temp[0] == 1 || temp[1] != 3`) joins
  directly and builds the guards' bytes.
- A guard with a fallible operand, a call or a negated test before a reader keeps its
  `__cond` local.

### 3.2 Wave 9D-2's temp-read blocker

Wave 9D-2 reported joins refused with "`'word_0' is read where temp[0] may no longer hold it`".
That refusal is the source-level temp-binding rule (`v2/temp_bindings.rs`), not the lowering:

- A `#[temp(N)]` binding read after a call that may write temps is refused.
- The rule applies whether the read sits in a later guard ("may no longer hold it") or after
  the call on the left of `||` ("read after a call of the same statement").

In both spellings the read comes after the call. The join only moves it into the same
statement, which reports it under the other message. No guard pair in the probe failed this
way on `main` or in the trial. A test pins that both
spellings refuse the read after a call, and that a read before the call builds.

### 3.3 `action_label` with an explicit object

There are 139 `beh` sites where `unsafe { stack_obj = X; }` directly precedes `action_label(..)`,
and 130 in `strict`. Action String (opcode 50, `action_string.rs`) keeps the cursor and acts on
nothing:

- while a pie menu is being built, it reads `stack_object` as the new entry's first argument
  (`args[0]`);
- `format_text` reads it for `$Object`-style tokens;
- otherwise the string is dropped.

The values bear this out. The commonest are a parameter (30) and enum constants such as
interaction kinds (about 100), which are menu arguments, not objects. `.on(o)` would misname
them. An explicit argument would hide a cursor move that outlives the call. Neither form is
kept.

### 3.4 Typed temp arguments for `run_functional_with_icon`

Run Functional Tree (opcode 20, `run_functional_tree.rs`) gives the called action the running
object's temps as its arguments, all eight. Corpus sites write some of them first:

- 39 `beh` and 26 `strict` calls with function 3 are directly preceded by `temp[1] = ..;
  temp[2] = ..;`;
- 39 `beh` `run_functional_with_icon` and 9 `run_functional` calls are directly preceded by
  `temp[0..2]`.

A typed form would map positional arguments to temps, but:

- the slots differ by function (3 uses `temp[1]` and `temp[2]`, 7 uses `temp[0]` and
  `temp[1]`);
- `temp[0]` is also read back after the call (`if temp[0] == 0`);
- the writes outlive the call in the caller's frame.

Arguments that silently write the caller's temps are the hidden clobber this wave excludes.

### 3.5 Typed arguments for `job_field`

`job_field(f)` is a plain operand (scope 33): field `f` of the job named by `temp[0]` and
`temp[1]`. Of the 45 `beh` reads, none sits directly after the two temp writes. They are set
in an earlier branch, or one pair of writes serves several reads
(`a = job_field(12); b = job_field(13);`). An operand cannot write temps first, and no site
would use a form that did.

## 4. Tests

`v3_4_wave10a1_shortcircuit_targets_braceless.rs` (10 tests):

- **`.on(o)`:**
  - Each new noun builds the bytes of the cursor spelling as a statement. `RunTreeByName` and
    `FindLocation` do so as an `if` or `if !` condition too, and `SpecialEffect` with a
    `from_raw` flags operand.
  - A `#[temp]` binding as the `o` builds the bytes of `stack_obj = o;` before the statement.
  - An operand that calls (a cursor-reading builtin, a pure method, a tree) is refused.
  - A primitive that does not act on the cursor is still refused, and the message names the
    new nouns.
- **Brace-less arms:**
  - Statement and value `match` arms build the bytes of their braced form: assignments, calls,
    `break`, `continue`, `return`, and a last arm without a comma.
  - The formatter keeps bare and braced arms as written and is idempotent on both.
- **`||` guards:**
  - Over tests that overwrite the last result, a `break` / `continue` guard joins directly and
    builds the guards' bytes. A `return` guard builds the guards' bytes.
  - A fallible operand, a call, or a negated test before a reader keeps the `__cond` local.
  - The temp-read refusal applies joined and apart. A read before the call builds both ways,
    to the same bytes.

## 5. Verification

- **Byte parity:** a dump of every `.air`, `.iff` and `.wav` hash for `v113-9d2` `beh` and
  `strict` and open-pack, plus the pack archive, matches `main`: 0 lines differ.
- **Rust:**
  - `cargo +1.99.0 fmt --all --check`;
  - `clippy --workspace --all-targets -D warnings`;
  - both `sims-antics` doc builds with `-D warnings`.
- **Test suites:** `sims-antics`, `sims-antics-lint`, `sims-antics-lift` and
  `sims-antics-verify` all pass.
- **Open-pack:** 604 specs pass, verify reports 0 violations, and `check-corpus` reports 0
  failures and 0 warnings.
- **Corpus:** `check-corpus` on `v113-9d2` reports the same counts as `main`: 0 failures,
  0 unformatted files and 0 lint errors, with 6,937 warnings in `beh` and 8,387 in `strict`.

## 6. Review

GPT-6.2 Sol reviewed the change. It confirmed `Target::Cursor` for the three rows against
`sims-vm`, and that MIR cursor analysis reads the separate `Keeps` column, which this change
leaves alone. It reported:

- **An operand could read the cursor after the move.** `.on(o)` refused operands that name
  `stack_obj` or a handle. A call reads the register without naming it, as in
  `RunTreeByName::new(303, 1).args([if is_using_stack_obj() { 1 } else { 0 }]).on(x)`.
  - Fixed for every `.on(o)`, as the `#[stack_obj]` argument rule already does: a chain operand
    that runs code (a call, a method, a block or a closure) is refused.
  - A `&mut place` destination and the built-in `T::from_raw(v)` conversion run none. The
    `Rel` getters and the corpus's `SpecialEffect` flags use them.
  - All 286 corpus sites still build, and parity holds.
- **A `#[temp]` binding as the `.on` target was refused.** The temp analysis runs before the
  desugar, and it saw the builder chain's calls run before the read.
  - Fixed: on a cursor-target chain, `o` is read before anything in the statement runs.
- **Left (they were there before this change; the cursor spelling shows each too):**
  - In Run Tree By Name's mode 1 the named tree reads the stack object's own temps, so
    `.args([..])`, which stages the caller's temps, does not reach it.
  - Find Location's builder declares that it mutates `me`, while the VM moves the stack
    object. `stack_obj = self.id;` followed by Find Location in a `&self` tree a Sim runs is
    accepted either way. Changing the self-effect table changes the lift's receiver inference,
    which is Track A's.
- **Nits, fixed:**
  - The Run Tree By Name wording.
  - The test coverage this record claims.
  - A "read before the call" test without a call.
  - The order of read and call in section 3.2.
