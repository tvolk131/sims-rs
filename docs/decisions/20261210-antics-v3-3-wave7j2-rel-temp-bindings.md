# `sims-antics-lint`: `.antics` v3.3 Wave 7J-2: Relationship Temp Bindings the Compiler Now Takes

*Decided 2026-12-10.*

- **Status:** Accepted
- **Scope:**
  - **Temp bindings:** `sims-antics-lint/src/temp_binding.rs` (the Wave 7H-3 branch-test
    exclusion dropped; `test_stores` sees through an `if` without `else`; `name_free` with
    `Names` / `Braces`; `declared` tries a later writer; `words` by scope).
  - **Joins:** `sims-antics-lint/src/collapsible.rs` (`collapsible_if` joins through a
    leading temp binding: `lead_decl`, the `IfStep` alias).
  - **Tests:** `sims-antics-lint` `tests/integration/v3_3_wave7j2_lint.rs` (new) and
    `v3_3_wave7h3_lint.rs` (the case that pinned the exclusion now points at the new file).
- **Builds on:** [Wave 7J-1](20261210-antics-v3-3-wave7j1-temp-binding-rel-unblock.md) §3.3 and
  §4: the compiler now takes a read on the right of `&&` after a `&mut` store on its left, and a
  `Rel` chain's operand reads.
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and
  open-pack. No source spells anything new; the lifter's code is unchanged (its passes call the
  lint's rules).

## 1. Problem

Wave 7J-1 made the compiler accept the reads that kept relationship stores
(`try_daily(&mut temp[k])`, `Rel::..try_get(&mut temp[k])`) from being named. The lint still
held three walls of its own:

1. **The branch-test exclusion (Wave 7H-3).** A declared binding was not offered for an `if`
   whose branch opens on an `if` testing the register, because the lift's later join
   (`try_daily(&mut temp[0]) && temp[0] > 80`) did not compile with the name.
2. **A name spelled anywhere in the member.** `value` bound in one branch kept every other
   branch's store unnamed, so the sibling of a named branch stayed in `unsafe { }`.
3. **One declaration per run of writers.** Only the first statement since the register's last
   store was tried; a later one stayed raw when the first was refused.

And one wall in the joins: once a declaration sat inside `if a { #[temp(k)] let x: i16; if b
{ .. } }`, `collapsible_if` no longer saw a lone inner `if`, so the `&&` the baseline had
(`if a && try_daily(&mut temp[0]) && temp[0] > 80`) was lost in four strict files of one object
family.

## 2. Kept

### 2.1 The exclusion goes

`declared` now tries the statement itself for an `if` whose branch opens on a test of the
register. The lift's join then reads the store on the right of `&&`, which the compiler takes
with the name. `test_stores` also accepts an `if` without `else` holding just such an `if`, so
the declaration goes before both and the three tests join
(`if ready && try_daily(&mut value) && value > 80`).

### 2.2 A name in a disjoint scope is free

`name_free` replaces the member-wide veto. A spelling of the name is fine when its innermost
braces close before the new binding's statement or open after the `}` of its list. A
spelling in the header (a parameter), in the list itself, or in a block around it is not.
`Braces` is one stack pass over the member's tokens, built the first time a taken name is
asked about. `words` (`temps(word_0, ..)`) asks the same question from the store that opens
its scope.

### 2.3 Later writers

`declared` keeps a per-statement mask of the registers whose declaration it proposed in the
list. A later statement storing `k` on its branches is tried unless an earlier statement of
the list already got a declaration of `k` (two `let value`s in one list would shadow). A first
statement the compiler refused, or a store named over no range, no longer stops the rest.

### 2.4 Joining through a leading temp binding

`collapsible_if` takes an outer level opening on `#[temp(k)] let [mut] x: i16;` before its
single inner `if`, and writes the declaration before the joined `if`:

```rust
// before
if ready {
    #[temp(0)]
    let value: i16;
    if try_daily(&mut value) && value > 80 {
        return false;
    }
}
// after
#[temp(0)]
let value: i16;
if ready && try_daily(&mut value) && value > 80 {
    return false;
}
```

Only the outermost level of a chain may carry the declaration. The move is refused when:

- anything sits between the previous statement and the outer `if`: a comment, a lint
  directive or an attribute would otherwise cover the declaration;
- the outer `if` does not open a statement of a braced block (`else` on the line before);
- the name is spelled elsewhere in the member outside braces wholly before or after the
  new scope: in the header, in the outer test (`if let Some(x) = ..`), in the block or in
  a block around it.

The line ending is the file's (CRLF kept).

### 2.5 Verification

Every proposal is byte-checked as before. The new tests cover:

- **Positive:** the joined branch test (negated and `else` forms too), the hoist before an `if`
  holding just the test, a name in a sibling branch, a later store after an unnamed one,
  consecutive test stores sharing one binding, the join through a leading binding, and a
  pass-through word whose name ended in a sibling block.
- **Negative:** an enclosing or earlier `let value`, an `if let Some(value)` around the
  store; for the join, a directive above the `if`, an `if let` outer test binding the name, a
  binding around the block, an unbraced `else`; two declarations of one register in a list.
  Each negative was checked to fail with its guard removed, except the unbraced `else`, which
  the byte check already rejects (no API offers the candidate).

## 3. Remaining

### 3.1 False-edge reads (compiler, Track 8)

The largest group left in `beh` reads the register on the false edge of a later `try_get`
(`} else if temp[0] <= -50` after a failed second store). The primitive writes nothing when it
fails, so the read sees the earlier store; the compiler's `check_binding` still refuses it.
That is a compiler rule (out of scope here).

### 3.2 A binding inside another of the same register (compiler, Track 8)

A few sites bind `temp[k]` again (`#[temp(0)] let roll`) inside the range of an outer binding
of it. The compiler refuses the inner one ("bound again").

### 3.3 Stores with no reader, statement-form `try_get`

Out of scope by the brief: about 320 stores no statement reads, and the 9 statement-form
`try_get` sites Wave 7J-1 §3.2 found unsound to name.

### 3.4 `else if` positions

A store tested in an `} else if` header has no statement before it to declare a name in.

## 4. Measured

Full relift of all 1,191 objects, `v104-7i2` → `v105-7j2`:

| Metric | beh | strict |
|---|---|---|
| `try_*(&mut temp[k])` | 383 → 376 (−7) | 369 → 359 (−10) |
| `unsafe {` | 26,106 → 26,094 (−12) | 32,017 → 32,014 (−3) |
| `unsafe` blocks around a try | 327 → 322 | 319 → 315 |
| `#[temp(N)]` | 7,089 → 7,100 | 4,992 → 5,000 |
| `&&` | 7,246 → 7,247 | 5,269 → 5,270 |
| mixed `if` joins | 124 → 125 | 58 → 59 |
| `let x = if` | 208 → 208 | 22 → 22 |
| same-list shadows | 87 → 87 | 19 → 19 |

- **Proofs:** behavioral 26,206 / 26,206 proven (2,395 identical, 23,811 equivalent);
  strict 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted, 0 different.
- **check-corpus** on beh, strict and `open-pack/objects`: 0 failures, 0 unformatted, 0 lint
  errors, 0 files `lint --fix` would change (warnings as in `v104-7i2`).
- **open-pack:** builds byte-identical to main (93 files), 604 / 604 tests, verify 0
  violations.
- **Per-file idiom floors** against `v104-7i2`: 0 regressions in 1,191 beh files and 1,191
  strict files. Before §2.4, the four strict files of §1 each lost one `&&`; with it, all
  four keep the baseline's chain under the new name.

Of the readable sites left in `beh` (out of about 62 at the start), about 20 are the false-edge
reads of §3.1, 4 are "bound again" (§3.2), 3 sit in `else if` headers (§3.4), and one is a
binding nested in a same-named one. The rest have no reader.

## 5. Review

One round by an independent model reviewer on the full diff. Its seven findings are fixed with
tests: a `clippy::type_complexity` on the new step tuple (now `IfStep`); a lint directive above
the outer `if` that the moved declaration would come under; shadowing reversed or widened by
the move (an `if let` outer test, a parameter); an unbraced `else` before the outer `if`; two
declarations of one register in a list in one pass; `words` still vetoing a name ended in a
sibling block; and a CRLF file getting bare LF in the moved lines.
