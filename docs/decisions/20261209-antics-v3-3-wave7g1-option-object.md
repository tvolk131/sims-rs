# `sims-antics`: `.antics` v3.3 Wave 7G-1: `SetToNext::..first() -> Option<Object>`

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** `crates/sims-antics` only:
  - **`first()` and its forms** (§2): `v2/cursor.rs` (desugaring, cursor soundness),
    `v2/parser/{stmts, branches, exprs, loops}.rs` and `v2/parser.rs` (`Some(mut o)`,
    `#[stack_obj]` on a statement), `v2/lower/ast_facts.rs` (a cursor move),
    `v2/lower/stmt/option.rs` and `v2/lower/builders/interactions.rs` (refusals).
  - **`Option<Object>` locals** (§3): surveyed and ditched; no code.
  - The AST, the lint and the lifter are unchanged. Wave 7G-2 (lifter) writes the new forms.
- **Builds on:**
  - [Wave 3B](20261207-antics-v3-1-wave3b-set-to-next-walks-and-on-targets.md) (`for o in
    SetToNext::..` walks, `#[stack_obj] for`);
  - [Wave 7A-1](20261209-antics-v3-3-wave7a1-option-try-and-fields.md) (`?` on an `Option`);
  - [Wave 7E-1](20261209-antics-v3-3-wave7e1-let-chains-and-capabilities.md) (`let` chains, a
    `SetToNext` step leaves its runner read-only).
- **Policy:** the IFF, WAV and PACK bytes of all 2,382 v99-7e files (`beh`, `strict`) and of
  open-pack stay identical, and `check-corpus` on them keeps 0 failures, 0 lint errors and 0
  `--fix` changes. A sub-item that would break either is dropped and recorded here.

## 1. Problem

The corpus finds "the first object of a kind on the lot" with a local the step writes:

```rust
let mut obj: Object = 0;
if SetToNext::guid(G).step(&mut obj) {
    obj.attr[1] = 2;
}
```

A Rust reader writes this as an `Option`: `if let Some(obj) = things.first() { .. }`. The
local, its reset and the `&mut` destination are the engine's cursor protocol, not the
program's meaning. Wave 7G-1 gives the front end that spelling, at the same bytes and with
no local, so the 7G-2 lifter can write it.

## 2. `SetToNext::X(..).first()`

### 2.1 What it is

`SetToNext::X(..).first()` is the first object `SetToNext::X(..)` finds from the start of
the lot, an `Option<Object>`. It is two nodes, the ones the cursor spelling builds:

- `stack_obj = 0;`, the reset that makes the step start from the first object;
- the step, whose `true` leaves the found object in the cursor.

The step is `.step()` by default, as a `for` walk's is. Under `#[stack_obj]` on the
statement it is `.step(&mut stack_obj)` (the destination flag `0x80`), as `#[stack_obj]
for` is. The two encodings are different bytes and the same behaviour. All 606 corpus sites
of §3 use `0x80`, so the lifter writes `#[stack_obj]`. The attribute pins the `first()` of
its own statement (its condition, initializer or value, at any depth). It does not reach a
block (a nested `first()` keeps `.step()`), an `else if`, a match arm or a closure. On a
statement with no `first()` it is refused.

`first()` takes no argument and no type argument. Its builder takes every `SetToNext` mode;
`first()` replaces only the terminal.

### 2.2 Forms

Each form desugars in `cursor::desugar_block`, before the cursor handles are rewritten:

| Form | Is |
| --- | --- |
| `if let Some(o) = F.first() { A } else { B }` | `stack_obj = 0; if step { A } else { B }`, `o` a handle in `A` |
| `if c && let Some(o) = F.first() && d { A }` | 7E-1's chain, the reset just before the step |
| `let Some(o) = F.first() else { B };` | `stack_obj = 0; if !step { B }`, `o` a handle after it |
| `let o = F.first()?;`, `F.first()?;`, `let _ = F.first()?;` | `stack_obj = 0;` and `?` on the step (§2.3) |
| `F.first().is_some()` / `.is_none()` | `stack_obj = 0;` and `step` / `!step` |

- The pattern is `Some(o)`, `Some(o: Object)`, `Some(mut o)` or `Some(_)`.
- `o` is a cursor handle: it names `stack_obj` and has no local.
- `.is_some()` / `.is_none()` are taken as the first operand of an `if` condition, a
  `return` value, a tail or expression statement, an assignment's value or a `let`
  initializer, under `!`, `?`, `unsafe` and as the left operand of `&&` / `||`.
- A whole statement `F.first().is_none();` (or `.is_some();`) is the step, its result
  dropped.
- A guard whose body is one such value (`fn can_act(&self, lot: &Lot) -> bool {
  F.first().is_some() }`) keeps its block body, so the test is desugared as in any block.
- A later operand is refused: the reset would run before the operands before it, which a
  short-circuit may skip. The message points to a `let` chain, which places the reset at its
  link. A chain splits its boolean operands at `&&` into nested `if`s, so in
  `if a && F.first().is_some() && let Some(o) = .. { .. }` the test is the first operand of
  its own `if`, after `a`. It is accepted, with the bytes of the nested spelling.
- `assert!(F.first())` is refused: `assert!` takes a `bool`. `assert!(F.first().is_some())` is
  the step's error exit.

For example, this helper is byte-identical to `let mut obj: Object = 0;
SetToNext::guid(G).step(&mut obj)`:

```rust
fn have_one(&self) -> bool {
    #[stack_obj]
    SetToNext::guid(G).first().is_some()
}
```

### 2.3 `?`

`first()?` follows 7A-1's rules for `?` on an `Option`:

- In a tree body it is the error exit, like `?` on the step (`return error;`).
- In a `-> Option<T>` helper it returns `None`. The bytes equal
  `let Some(o) = F.first() else { return None; };`.
- In any other helper it is refused: "cannot use '?' on 'Option<Object>' in a function that
  returns 'bool': declare the function '-> Option<..>', or bind the object with
  'let Some(o) = ..first() else { .. };'". A plain step's `?` in such a helper is still the
  error exit, unchanged.

The desugaring knows which applies from a new `TryExit` on its `Callees`: a tree, or a
helper with its declared return type.

### 2.4 Cursor soundness and mutability

- `first()` moves the cursor. `node_moves_cursor_implicitly` says so. A live outer handle
  is saved and restored around it, as around a step, and a walk body refuses it, with the
  messages of Waves 3B and 7D-1.
- The binding is a cursor handle with the handle rules. `Some(o)` and `let o = ..first()?;`
  are immutable. `Some(mut o)` and `let mut o = ..first()?;` may be assigned and stepped
  (`F.step(&mut o)`), as `let mut o: Object` may. The immutable message now names
  `'Some(mut o)' in a pattern`.
- `Some(mut o)` needs no AST change. The parser records it as the pattern type
  `&mut Object`, which a written pattern cannot carry: `Some(o: &mut Object)` is refused, by
  the type parser and by the pattern. The lint destructures `V2Stmt::LetSome` exhaustively,
  so a new field would have reached it.
- `Some(mut _)` and `mut` before a tuple pattern are refused. A `mut` on a value pattern (a
  helper's `Some(mut v)`) is accepted and changes nothing: the mutability rule covers `let`
  only. `mut` is the modifier only when a pattern follows it: `Some(mut)` and
  `Some(mut: i16)` still bind a variable named `mut`, as before.

### 2.5 Capabilities

`first()` reads the lot like the step it stands for. Under 7E-1's read-only `SetToNext`
rule it writes no cell of the runner:

- a `&self` tree or helper that uses `first()` keeps its receiver, and `me: &Actor` is
  enough;
- the bytes are those of `&mut self` / `&mut Actor`;
- a signature that declares contexts must still name `lot`.

### 2.6 Refusals

| Use | Message (start) |
| --- | --- |
| `let x = F.first();`, `F.first().unwrap()`, any other operand | "'SetToNext::..first()' is an 'Option<Object>': bind it (..), or test it with '.is_some()' / '.is_none()' as the first operand .." |
| a later operand: `a && F.first().is_some()`, `while F.first().is_some()` | the same message, naming the `let` chain |
| `Some(v: ObjectId)`, `Some((a, b))` | "'SetToNext::..first()' finds an 'Object', which names the object the cursor holds: bind it as 'Some(v)' or 'Some(mut v)' (..), and read a value from it ('let id = v.id;')" |
| `F.first(3)`, `F.first::<T>()` | "'SetToNext::..first()' takes no argument: it finds from the start of the lot (..)" |
| `assert!(F.first())` | "'assert!' takes a 'bool', and 'SetToNext::..first()' is an 'Option<Object>': write 'assert!(..first().is_some())'" |
| `#[stack_obj]` on a statement without `first()` | "'#[stack_obj]' names the destination of a 'SetToNext' step: it goes on a walk (..) or on a statement taking 'SetToNext::..(..).first()'" |
| `o = ..` / `F.step(&mut o)` on an immutable `Some(o)` | "cursor handle 'o' is immutable: declare it 'mut' (.., 'Some(mut o)' in a pattern, ..)" |

## 3. `Option<Object>` locals: surveyed, ditched

The survey covered `let mut obj: Object = 0;` in v99-7e. There are 606 sites in `beh` and
564 in `strict`. Every one steps with `.step(&mut obj)` (flag `0x80`). In `beh` (counts by
the shape after the reset):

| Shape | Sites | Spelling now |
| --- | --- | --- |
| a `while` walk (with and without a chain after it) | 174 + 15 | `#[stack_obj] for` (Wave 3B), unchanged |
| one step, `obj` not written again: `if`, `if !` (exit), a tail, chain links | 194 | §2 `first()` with `Some(obj)` |
| one step, then `obj` assigned or stepped again | 82 | §2 `first()` with `Some(mut obj)` |
| statements between the reset and the step (`let mut slot_0 = 0;` and others) | 137 | unchanged: `first()` would move the reset past them, so other nodes |
| the handle read only through `stack_obj` | 4 | unchanged |

About 276 of the 606 have a byte-exact `first()` spelling. The 7G-2 lifter decides site by
site and verifies the bytes.

A `let mut obj: Option<Object> = None;` local was ditched. It is neither zero-cost nor Rust-like:

- **Not zero-cost.** The engine has no `None` object word, and the corpus sites keep their
  object in the cursor, not in a local. An `Option` local's later `if let Some(o) = obj`
  would be a test the source does not have, or a `0` sentinel that `Option` exists to hide.
- **Not Rust-like.** The corpus reads the object (`obj.attr[1]`) and steps on from it
  (`.step(&mut obj)`). On an `Option` both need an unwrap at every use: Rust has no
  `obj.attr` on an `Option`.

`let mut obj: Object = 0;` stays as it is and keeps building (tested by the corpus parity).
7G-2 rewrites it where §2 applies.

## 4. Verification

- **Parity:** IFF, WAV and `.air` are byte-identical with `main` (`879ba0451`) on all 2,382
  v99-7e files (`beh`, `strict`), the 27 open-pack objects and the 81 open-pack PACK hashes.
  The `.air` diff is 0 lines.
- **`check-corpus --jobs 4 --allow-warnings`:** 0 failures, 0 unformatted, 0 lint errors and
  0 `--fix` changes on v99-7e `beh` and `strict` and on `open-pack/objects`.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-verify` and `sims-antics-lift`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` (604/604) and `verify` (0 violations);
  - `scripts/check_repository.py --history HEAD`.
- **`sims-antics check` / `lint` / `fmt`** on a synthetic file with every form: it builds,
  the lint reports no error, and `--fix` makes no change.
- **Tests** (`v3_3_wave7g1_first`), each form compared byte for byte with the cursor spelling
  it stands for:
  - `if let` in both encodings, `Some(o: Object)`, `Some(_)`, `else`, `else if`, a `let` chain
    with and without `else`, and `Some(mut o)` stepped again;
  - `let .. else` in both encodings, and `Some(mut o)` stepped again after it;
  - `?` in a tree (`let o`, `let mut o`, `let o: Object`, `let _`, a statement), in an
    `Option` helper (equal to `let .. else { return None; }`), and refused in a `bool` helper;
  - `.is_some()` / `.is_none()` as a tail, a `return`, an `if`'s first `&&` / `||` operand and
    a `let` initializer, and a helper tail;
  - cursor soundness: an outer handle saved and restored around a nested `first()`, a live
    `let` handle, and a walk body that refuses it;
  - mutability: immutable handles refuse a write and a step, and `Some(mut _)` and
    `Some(mut (a, b))` are refused;
  - capabilities: `&self` and `me: &Actor` build, with the bytes of `&mut`, and still need `lot`;
  - refusals: every row of §2.6, a labelled `#[stack_obj]` statement, and the attribute not
    reaching a nested `first()`, an `else if` or a match arm (braced or not);
  - the review's cases (§5): `assert!`, a guard value, a dropped `.is_none();`,
    `Some(mut)` / `Some(mut: i16)`, and a test split into its own `if` by a `let` chain.

## 5. Review

One round (Codex Sol, GPT-6.2 Sol, high effort) on the first commit. Each finding came with a
reproducer. All are fixed with a regression test, or kept and tested as noted.

| # | Finding | Severity | Outcome |
| --- | --- | --- | --- |
| 1 | `assert!(F.first())` was read as `F.first()?`: in an `Option` helper a failed find returned `None` instead of the error exit | Medium | Fixed: refused (§2.6). Test `assert_takes_the_test_not_the_find` |
| 2 | A guard whose body is one `F.first().is_some()` became an expression guard, which the desugaring does not reach, and was refused | Medium | Fixed: such a guard keeps its block (§2.2). Test `a_guard_value_tests_the_first_find` |
| 3 | A statement `F.first().is_none();` became `!step;`, refused as having no effect | Medium | Fixed: it is the step (§2.2). Test `a_dropped_test_is_the_step` |
| 4 | `Some(mut)` and `Some(mut: i16)`, a variable named `mut`, no longer parsed | Medium | Fixed: `mut` is the modifier only before a pattern (§2.4). Test `a_value_named_mut_still_binds` |
| 5 | `#[stack_obj]` pinned the `first()` of an unbraced match arm | Low | Fixed: no arm, closure or `else if` takes the pin (§2.1). Test `stack_obj_reaches_only_its_statement` |
| 6 | `a && F.first().is_some() && let Some(o) = ..` was accepted though the test is a later operand | Low | Kept: the chain makes it the first operand of its own `if`, with a sound reset (§2.2). Test `a_let_chain_splits_a_first_test_into_its_own_if` |
| 7 | A pinned `first::<T>()` reported that its statement had no `first()` | Low | Fixed: the turbofish call takes the pin, and the type argument is refused. Test `stack_obj_reaches_only_its_statement` |

## 6. Follow-ups

- **The lifter (Wave 7G-2)** rewrites the 276 sites of §3 to `#[stack_obj]` `first()` forms
  and verifies the bytes.
- **The lint** could propose `first()` for a written `let mut obj: Object = 0;` and step
  with nothing between them. The bytes are equal, so the proposal is byte-verified as
  `collapsible_if` is.
- **`while let Some(o) = ..`** has no form: a walk is `for o in SetToNext::..`.
