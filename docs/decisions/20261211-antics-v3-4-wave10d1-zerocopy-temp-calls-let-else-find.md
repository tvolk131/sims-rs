# `sims-antics`: `.antics` v3.4 Wave 10D-1: `call_with_temps!` Names Its Words (Zero-Copy and Staged Constants), `let Some(x) = SetToNext::..find(|x| test) else { .. };`; a Default Zero-Copy Lowering Measured and Left

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler (`sims-antics`) only:**
    - `lower/callable.rs`: `call_with_temps!(f(..))` takes the callee's argument words
      (`stage_with_temps_words`, `check_temps_width`).
    - `cursor.rs`: `expand_find_lets` (the `find` desugar), `set_find`, and
      `stack_obj_arg` placing the object of a `call_with_temps!` call that names its words.
    - `parser/exprs.rs`, `parser.rs`: a block closure of `find` ends in its test, written
      without `;` (`take_find_test_tail`, `block_closures`).
    - `parser/loops.rs`: `#[stack_obj]` pins a `find`'s destination as it pins `first()`'s.
    - `parser/stmts.rs`: `Some(mut x)` of a `find` is a mutable handle.
    - `lower/builders/interactions.rs`, `lower/stmt/option.rs`: any other use of `find` is
      refused.
    - `lower/ast_facts.rs`, `lower/mod.rs`: the loop-exit facts are crate-visible.
  - **Tests:** `tests/integration/v3_4_wave10d1_zerocopy_temp_calls_let_else_find.rs` (new).
    `v3_2_wave6g1_call_with_temps.rs` now expects the arity message for a call naming some of
    its words; a call naming all of them is accepted.
- **Not in scope:** the lift, lint and verify crates, `docs/roadmap.md`, and the corpus
  (`v114-10b1`, unchanged). Open-pack and both corpora build byte-identical to `main`.
- **Builds on:**
  - Wave 6G-1 (`call_with_temps!`);
  - Wave 7G-1 (`SetToNext::..first()`);
  - Wave 10B-1, whose section 3.1 asks for the zero-copy call and a staged constant word, and
    whose section 3.3 asks for a find form that keeps the handle.

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| A call whose every word is in its own temp, lowered with no stores | **Kept as an opt-in** (section 2.1): `call_with_temps!(f(c, temp[0], temp[1]))`. **Left as the default** (section 3.1): it changes 264 `beh` files. |
| Constant and BCON words staged through their temps | **Kept** (section 2.1): `call_with_temps!(f(c, LIMIT, temp[1]))` stores `LIMIT` to `temp[0]` and passes the temps. |
| `let Some(x) = S.first() else { .. };` | **Already supported** since Wave 7G-1; measured (section 3.2). |
| `let Some(x) = S.find(\|x\| test) else { .. };` | **Kept** (section 2.2). |

## 2. Kept

### 2.1 `call_with_temps!(f(..))` names the callee's words

Before this wave, `call_with_temps!(f(c))` named the call's Sim, contexts and `#[stack_obj]`
object, and **no** argument word. Now it names either none of the callee's words or all of
them, in parameter order:

```rust
unsafe {
    // No stores: each word is already in the temp its parameter reads.
    call_with_temps!(self.snap(sim, temp[0], temp[1]));
    // `temp[0] := 9;` (`LIMIT`), then the call with the temps.
    call_with_temps!(self.snap(sim, LIMIT, temp[1]));
}
```

- **A word already in its own temp** (`temp[i]` for the parameter read from `temp[i]`, or the
  `#[temp(i)]` binding there) stores nothing.
- **Any other word** is stored to its temp, in parameter order, before the call. These are the
  bytes of the `temp[N] = ..;` statements it replaces. The word must not read a temp, since an
  earlier store may have overwritten it. It must not run code either, since a call between two
  stores may overwrite the first. So it is a literal, a constant (including an enum variant
  or an `extern bcon` read), a local or a parameter. Anything else is refused, and the message
  says to stage it first.
- **The call is always `call ID(temps)`**, the pass-through. Unlike a typed call, it never
  gets immediate operands, so the callee and the code after it see the temps the original
  leaves.
- **Each named word is type-checked** against its parameter, as a call argument is. So a
  callee with an enum parameter, which the argless form refuses ("not every word is"),
  accepts the variant. The frame-width check (more than 8 words) still applies.
- **A `#[stack_obj]` object** of a call naming all its words is placed as in a call with its
  arguments. Before, it was placed right before the marker.

The form stays inside `unsafe { }`: the callee still sees all 8 temps, including the ones the
call does not name.

**Why an opt-in, not a new spelling.** A plain typed call `f(c, 9)` already has a meaning: an
inline `call ID(9)` with immediate operands. Inside `call_with_temps!(..)`, it is clear that
the words go through the temps. No new syntax is needed, and the AST, the lift and the lint are
unchanged.

**Measured** on `v114-10b1`. Each probe rewrites one site, compiles the file and compares its
bytes. The probe tries word counts from the staged temp up to four positional words and keeps
the best result.

| Sites rewritten | `beh` | `strict` |
| --- | --- | --- |
| `temp[k] = v;` + `call_with_temps!(f(c))` → `call_with_temps!(f(c, .., v, ..))` | 646 | 319 |
| byte-identical | **512** | **255** |
| other bytes, no tree larger | 4 | 1 |
| refused | 130 | 63 |
| `call_with_temps!(f(c))` with no store → `call_with_temps!(f(c, temp[0], ..))` (first 300 `beh` sites) | 300 | — |
| byte-identical | **268** | — |

The refused sites fall into three groups:

- the callee declares fewer words than the probe guessed, or none (the staged temp is read
  elsewhere);
- the word runs code (`random(..)`, arithmetic, a call) or reads a temp: refused by design;
- the temp has a `#[temp(N)]` binding, which must be written by its name (the probe wrote
  `temp[N]`).

Existing builds are untouched: a `call_with_temps!` with no words lowers as before.

### 2.2 `let Some(x) = SetToNext::..find(|x| test) else { .. };`

```rust
#[stack_obj] let Some(obj) = SetToNext::person().find(|o| o.attr[1] > 0) else {
    return false;
};
obj.attr[2] = 1;
```

This builds the bytes of the reset and the step loop:

```rust
let mut obj: Object = 0;
loop {
    if !SetToNext::person().step(&mut obj) {
        return false;
    }
    if obj.attr[1] > 0 {
        break;
    }
}
obj.attr[2] = 1;
```

- **Scope:** `obj` stays in scope after the statement. `Some(mut obj)` is a mutable handle.
  Without `#[stack_obj]` the handle is the cursor (`stack_obj`), as with `first()`.
- **The closure:**
  - It is `|o| test`, or a block `|o| { stmts; test }` whose last line is the test, written
    without `;`.
  - Its statements run once for each object, before the test.
  - It may not leave the search, so these are refused: `return`, `?` (a `try_lock()?`
    guard's too), `panic!()` and other error exits, a `break` or `continue`, and raw code.
  - It may not move the cursor: the object under test is the search's place. Without this
    rule, a handle to another object, a step or a moving call would make the search return
    another object, or resume from one.
  - Its `#[temp(N)]` bindings are statements of the loop.
- **The else block:**
  - It must diverge.
  - It runs inside the search's loop, so a bare `break` or `continue` there is refused. A
    labelled one names the loop around the search.
  - It may not hold raw code. The divergence check does not read raw code's jumps, so
    `loop { raw { break; } }` would fall through to the code after the search.
- **Other uses:** any other use of `find` is refused with one message. This covers
  `if let Some(..) = ..find(..)`, `.is_some()`, a builder argument and an expression. Type
  arguments (`find::<T>`) are refused.
- **Cursor analysis:** a `find` moves the cursor, as a `first()` does. An inline helper that
  holds one is a moving helper, so its caller saves and restores a handle it reads after the
  call.
- **`#[slot(k)]` does not apply.** A handle is the cursor, not a frame word.
- **`format_v2_source`** is idempotent on the new form. `fmt` is a token reflow, and a test
  pins it.

**Measured:** the census rewrote every `x = 0; loop { if !S.step(&mut x) { E } S* if T { break; } }`
site into the `let Some(x) = S.find(|x| { S* T }) else { E };` form, and kept the better of
`Some(x)` and `Some(mut x)`:

| | `beh` | `strict` |
| --- | --- | --- |
| sites | 136 | 175 |
| byte-identical | **130** | **173** |

The 8 left:

- **3:** the handle is named `stack_obj`, an artifact of the rewriter.
- **1:** the test steps the handle. The closure's parameter is immutable.
- **2:** the cursor checks refuse the site: the handle moves the cursor while it is in use.
- **2 (`strict`):** the same causes.

The census pattern is narrower than Wave 10B-1's count of 437 reset loops. Those also include
other exits (section 3.3).

## 3. Left, with the reasons

### 3.1 Zero-copy as the default lowering

Lowering every typed call whose words are all at their own temps to the pass-through, with no
stores, changes **264 `beh` files** (0 `strict`, 0 open-pack). That breaks the hard gate:
existing builds must stay byte-identical. These are Wave 10B-1's behavioral register-form calls
(`unsafe { f(c, temp[0]) }`), which lower with a `temp[0] := temp[0]` node, and the lift kept
them on the strength of those bytes. The flip would make only 7 more `beh` trees identical to
the original. The rest differ elsewhere.

The opt-in of section 2.1 gives the zero-copy bytes wherever a source asks for them. **For the
coordinator:** to make it the default, the lift would have to write the opt-in, or relift the
register-form calls in the same change.

### 3.2 `let Some(x) = S.first() else { .. };`

Wave 7G-1 already compiles this form. On the census of reset-and-one-step sites
(`x = 0; if !S.step(&mut x) { E }`, `E` diverging):

| | `beh` | `strict` |
| --- | --- | --- |
| sites | 102 | 39 |
| byte-identical, `Some(x)` | 18 | — |
| byte-identical, `Some(mut x)` | 21 (+4 larger) | 9 (+3 other bytes, no tree larger) |

Most of the sites left read the handle outside the `if` that holds the reset. A typical case
is the reset and step repeated in each arm of an `if` / `else if` chain, with the handle read
after the chain. No `let` form serves those. The other sites either have an `if` body that does
not diverge (not candidates) or are pinned by node order.

### 3.3 Find loops with no reset

A loop with no reset resumes the walk from the handle's current object, and `find` starts
from the start of the lot. Those loops stay as written.

## 4. Review

One independent review found seven issues. All are fixed, and each has a regression test in
the new test file:

| Finding | Fix |
| --- | --- |
| A `find` closure that moves the cursor (a handle to another object) returns, or resumes from, the wrong object. | The closure may not move the cursor. |
| A `find` in an inline helper was not seen as moving the cursor, so a caller's handle was not saved. | `node_moves_cursor_implicitly` counts `find`. |
| `loop { raw { break; } }` in the else-block passed the divergence check and fell through. | Raw code in the else-block is refused. |
| Raw code, `panic!()` and a `try_lock()?` guard in the closure could leave the search. | The escape check refuses all three. |
| Naming the words skipped the check on another declaration of the same tree, which may read an unnamed temp as an enum. | That check runs for the named form too. |
| A block closure ending in a bare `if` test got an unclear message. | The message says to parenthesize it. |
| `find::<T>(..)` dropped its type arguments. | Refused. |

After the fixes, the find census is unchanged (130/136 `beh`, 173/175 `strict`). The sites
the new cursor check refuses were already refused.

## 5. Verification

- **Byte identity:** `beh`, `strict` (`v114-10b1`) and open-pack build byte-identical to
  `main`, IFF and `.air` alike.
- **Toolchain:**
  - `cargo +1.99.0 fmt --check`;
  - workspace clippy with `-D warnings`;
  - `sims-antics` docs with and without private items, with `-D warnings`;
  - the `sims-antics`, lint, lift and verify tests;
  - the open-pack specs and verify;
  - `check-corpus` on `beh`, `strict` and `open-pack/objects`;
  - `check_repository.py --history`.
