# `sims-antics`: `.antics` v3.3 Wave 7D-1: Per-Tree `Rel` Copy Staging (Dropped) and Cursor Reads Around a Restore

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - **Per-tree `copy_staging` for `Rel::..().get()`** (§2): an audit and a probe, no change.
  - **A bare handle in a closure** (§3): regression tests, no change.
  - **Cursor reads around a restore** (§4): `v2/cursor.rs` (an ordered check after
    allocation) and doc comments in `v2/mir/cursor.rs`.
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave7d1_restored_cursor_reads.rs`.
- **Builds on:** [Wave 7B-1](20261209-antics-v3-3-wave7b1-compiler-ergonomics.md) §4.1 ("Where
  `get()` keeps its copy"), [Wave 7C-3](20261209-antics-v3-3-wave7c3-compiler-stack-obj-followups.md)
  §4.4 and §8, and [v2.2](20261125-antics-v2-2-temps-and-flags.md) Decision 2 (when a call
  stages in place).
- **Not in scope:** the lifter (`sims-antics-lift`), the lint (`sims-antics-lint`), the verifier
  (`sims-antics-verify`) and `docs/roadmap.md`.
- **Policy:**
  - The IFF, WAV and PACK bytes of all 2,382 v97-7c2 files (`beh`, `strict`) and of open-pack
    stay identical, and so does their `.air`. v96-7b2 keeps `check-corpus` at 0 failures.
  - Every kept change must be sound and make the language more Rust-like, or leave it as is.
  - An idea that cannot meet that is dropped and recorded here.

## 1. Problem

1. **`let x = Rel::..().get();` keeps its copy object-wide.** Wave 7B-1 drops the scratch copy
   only where the object does not stage calls in the copying form (`copy_staging`). That is an
   object-wide decision: one tree with a kept layout, or text naming frame words, re-lowers
   every tree of the object with copies. The brief asked whether the gate can be per tree, and
   how many of the corpus's `get(&mut x)` sites would then build the same bytes as
   `let x = Rel::..().get();`. It also asked the same of the other forms that share the gate:
   the `Rel` value forms, `let x = if ..` and `temp[k] = if ..`.
2. **Two open items of Wave 7C-3 §8:**
   - a bare cursor handle inside a closure (`|| h == 11`) was recorded as not resolving to the
     handle in lowering;
   - a step that assigns a mutable handle may read the moved cursor *before* the assignment,
     and the restore placed ahead of the step changes what that read sees.

## 2. Dropped: per-tree `copy_staging` for `Rel` value forms

### 2.1 Probe

Each `Rel::..().get(&mut x)` site in v97-7c2 `beh` (332 sites: 185 `let x; .. get(&mut x)`,
147 assignments) and `strict` (199 sites) was rewritten alone to its value form
(`let x = Rel::..().get();` or `x = Rel::..().get();`), and the object was built and compared
with its original bytes.

| Build | `beh` sites byte-identical | `strict` sites byte-identical |
| --- | --- | --- |
| `main` (object-wide gate) | 0 / 332 | 0 / 199 |
| E1: gate per tree (the tree's own copy reasons only) | 33 / 332 | not run |

The 332 `beh` sites, by what keeps them from building the same bytes:

| Reason | Sites |
| --- | --- |
| The object has a tree that keeps its layout. (E1 builds these 33 identically.) | 33 |
| The object's text names frame words (`$Local:N`), which is decided once for the whole object | 130 |
| The target is a `#[temp(k)]` binding or a parameter, which the value form does not take | 135 |
| The receiver is `.on(o)`, which the value form refuses | 34 |

### 2.2 Why E1 is unsound

All 33 sites E1 gains are in objects with a kept-layout tree. v2.2 Decision 2 explains why such
an object stages every call in the copying form. A tree that keeps its layout may read, through
a raw block or a slot read, a frame word that another tree's call left there. So the compiler
may not change which word holds what in any tree of that object. The VM models this residue:
each object's frames are stack storage, and a word that was never written traps.

The value form's lowering before Wave 7B-1 was the copy. In such an object, E1 drops the copy
from every `let x = Rel::..().get();`, so the frames of a source that already uses the value
form change under a tree that may read them. The 33 corpus sites build the same bytes because
they were lifted from code with no copy. The gate, though, applies to every source. It is the
residue rule that E1 skips, not a byte difference.

Text that names frame words is the same: `object_text_reads` is a union over all of the object's
strings, because which tree formats which string is not known when the object is lowered.

### 2.3 The sound per-tree gate gains nothing on the corpus

A per-tree gate is sound only for an object with no kept-layout tree and no frame-word text.
11 `beh` objects are copy-staged with neither. They hold no `get(&mut x)` site. They hold 3
`let x = if ..` / `temp[k] = if ..` sites, which share the gate. So the sound version changes no
`Rel` site and at most those 3 value-`if` sites, and it costs a second staging decision in every
tree. It is dropped. §6 lists what would make the residue rules more precise.

## 3. Not reproduced: a bare handle in a closure

Wave 7C-3 §7 finding 2 recorded that a bare `h` in a closure resolves to a constant of that name,
or fails. On `main` (`416968e41`) it resolves to the handle:

- `self.maybe().unwrap_or_else(|| h == 11)` builds `if stack_obj == 11`, also with a file-level
  `const h: i16 = 5;` in scope. The handle shadows the constant, as a Rust `let` does.
- `lot.objects().any(|p| p == h)` compares each object with `stack_obj`, which is saved before
  the walk and restored after it.
- After a move (`stack_obj = self.id;`), the handle's restore goes before the statement, and
  nothing in the statement reads the moved cursor.

No compiler change. The tests in §5 pin all three behaviours.

## 4. Kept: a read of the cursor between a restore and its use is refused

### 4.1 The miscompile

A handle names the object the cursor holds, and a use of it puts the cursor back *at the use*.
Cursor allocation puts a restore before the whole statement that holds the use: before a step
(a statement allocation does not look into), or before a region's head. From the restore to the
use, the build holds the handle's object, while the source still holds the object it last moved
the cursor to. Two orders read the cursor in that gap.

**A step that reads the cursor before it assigns a mutable handle** (7C-3 §8). Wave 7C-3 §4.4
exempted such a step from its refusal to keep the order where the assignment comes first:

```rust
let mut h: Object = 11;
stack_obj = self.id;
if c == 1 { self.n = stack_obj.attr[2]; self.m = h.attr[0]; h = 22; }
```

```text
stack_obj := 11;                       // the move to my.id was dropped as dead
if param[0] == 1 { my.attr[0] := stack.attr[2]; my.attr[1] := stack.attr[0]; stack_obj := 22; }
```

`self.n` read object 11. The source reads `self`.

**A read after a step that uses the handle on some paths only.** This one was not in the brief;
it came up while probing the first:

```rust
let h: Object = 11;
stack_obj = self.id;
if c == 1 { self.m = h.attr[0]; }
self.n = stack_obj.attr[2];
```

```text
stack_obj := 11;
if param[0] == 1 { my.attr[1] := stack.attr[0]; }
my.attr[0] := stack.attr[2];
```

When `c != 1`, the source reads `self` and the build reads object 11. The same happens when the
read comes after the handle's own block ends, or when it is a handle bound to the cursor as it
is (`let g: Object = stack_obj;`).

### 4.2 The check

After allocation places its restores, `allocate_handle` walks the rest of the handle's list in
source order (`Skew`). The walk carries one fact: "the cursor may hold the handle's object where
the source holds another".

- A restore sets the fact.
- A statement ends it when it reads the handle on every path, or when it assigns the handle or
  `stack_obj` (`o = E;`, `stack_obj = E;`). A read on every path means one outside a
  short-circuit operand, a branch arm, a closure or a call's arguments, since a builtin may
  evaluate an argument on some paths only (`unwrap_or_else`).
- Branches join with *or*. A loop is walked until its head's state is stable. A list that holds
  a `break`, `continue`, `return` or raw block may leave with any state it reaches.
- A statement that reads `stack_obj` (raw code naming `stack_obj` or `stack` included) where the
  fact holds is refused.

The fact can still hold where the handle's list ends. In that case each enclosing list passes
down the first read of the cursor that may follow (`cursor_read_after`): in the statement itself
when it is a loop, in the statements after it until `stack_obj = E;`, or after the enclosing
list. If such a read exists, it is refused.

The error names the read and says what to do instead:

```text
this statement reads 'stack_obj', which the source last moved, but the compiler has already put
the cursor back to 'h' for a use of it that has not run here (later, or on another path): use 'h'
on every path before the read, or move the cursor again ('stack_obj = ..;')
```

The orders that were already right still build as before:

- the assignment before the read (`if c { h = 22; self.n = stack_obj.attr[2]; .. }`);
- a use in every arm;
- a move before the read;
- a straight-line use before the read.

The check only refuses. It places nothing and changes no bytes. It runs only for a handle whose
plan has a restore.

### 4.3 Why here, and not in `mir::cursor`

The allocator's IR (`Node`) records what a statement does, not in what order: a step is one set
of effects. The order inside a step, and the statements after the handle's last use, are only
visible to the front end. Wave 7C-3's refusal of a step that reads the moved cursor and uses the
handle (`reads_cursor_first`) is unchanged. The new walk covers what that refusal leaves to the
Stage 2B placement, and it is documented there.

## 5. Verification

- **Parity:**
  - IFF, WAV and `.air` byte-identical on all 2,382 v97-7c2 files (`beh`, `strict`), the
    open-pack objects and the 81 open-pack PACK hashes, compared with `main` (`416968e41`);
  - `.air` diff: 0 lines.
- **`check-corpus --jobs 4 --allow-warnings`:** 0 failures on v97-7c2 `beh` and `strict`,
  `open-pack/objects`, and v96-7b2 `beh` and `strict`.
- **Gates:**
  - `cargo +1.99.0` fmt, clippy (`-D warnings`), and the tests of `sims-antics`,
    `sims-antics-lint`, `sims-antics-lift` and `sims-antics-verify`;
  - `RUSTDOCFLAGS="-D warnings" cargo +1.99.0 doc --locked -p sims-antics --no-deps
    --document-private-items`;
  - open-pack `test` (604/604) and `verify` (0 violations);
  - `scripts/check_repository.py --history HEAD`.
- **Tests** (`v3_3_wave7d1_restored_cursor_reads`):
  - the §4.1 step order (refused), and the assignment-first order, which builds the read on the
    new object;
  - a read after a use on some paths (refused), also after the handle's block and through
    `let g: Object = stack_obj;`;
  - a use in every arm, a move before the read, and a straight-line use, which build as before;
  - the §3 closure forms, with and without a constant of the same name, and after a move.

## 6. Review

One round (Codex Sol, GPT-6.2 Sol, high effort).

| # | Finding | Severity | Outcome |
| --- | --- | --- | --- |

## 7. Follow-ups

- **Reader-side precision for frame residue.** To make `copy_staging` per tree, two things are
  needed. First, record which tree formats which string, so text that names frame words blocks
  only the trees that may be on the stack when it is formatted. Second, a definite-assignment
  pass for kept-layout trees, so a raw block or slot read that writes before it reads no longer
  counts as a residue reader. Until then, §2 stays object-wide.
- **`#[temp(k)]` and parameter targets of `get()`** (135 `beh` sites). The value form needs a
  register target (`#[temp(k)] let x = Rel::..().get();`) and an assignment to a parameter.
- **`.on(o)` value forms** (34 `beh` sites): `let x = Rel::..().on(o).get();`.
- **Value-`if` forms in the 11 copy-staged objects** (3 sites). A per-tree gate could reach
  them once the object-level reasons in v2.2 Decision 2 are per tree.
- **A more precise sync.** A handle read in a call's arguments, or a `SetToNext` step of the
  handle, does not end the §4.2 fact. Counting the tree calls whose arguments are always
  evaluated would accept more sources. The corpus does not need it.
