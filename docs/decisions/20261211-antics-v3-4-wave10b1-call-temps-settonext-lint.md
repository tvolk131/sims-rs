# `sims-antics`: `.antics` v3.4 Wave 10B-1: Typed Calls Past `stack_obj`, Walks From Declared and Parted Resets, One-Line Arm Tails; `.first()` Residuals, Find Loops and Sprite Flags Measured and Left

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift:**
    - `decompile/typed_temps.rs`: a callee's `#[stack_obj]` parameter, a store run after
      other statements in its `unsafe { }` block, and the behavioral register form
      (`register_rewrites`).
    - `decompile/for_mut_walks.rs`: `let mut x = 0;` resets (`let_reset`), and the behavioral
      `commuted_walks` pass (`commuted_walk_fixes`). `decompile/ladder.rs` runs it after
      `for_mut_walks`.
    - `decompile/arith_lets.rs`: `line_prefix` is shared with the walks.
  - **Lint:** `common_tail.rs`: `hoist_common_tail` reads a one-line match arm.
  - **Tests:**
    - `sims-antics-lift`: `decompile/tests/wave10b1_walks.rs` (new) and three tests in
      `decompile/typed_temps.rs`. Two integration tests (`v2_lift_wave2.rs`,
      `v3_2_wave6g2_lift.rs`) now expect the typed behavioral calls; their strict
      expectations are unchanged.
    - `sims-antics-lint`: `tests/integration/v3_4_wave10b1_lint.rs` (new).
- **Not in scope:** the compiler (`sims-antics`), the verifier, `docs/roadmap.md` and
  open-pack (byte-identical). The corpus moves from `v113-9d2` to `v114-10b1`.
- **Builds on:**
  - Wave 6G-2 (the lift's `call_with_temps!`,
    [`20261208-antics-v3-2-wave6g2-lifter-call-with-temps.md`](20261208-antics-v3-2-wave6g2-lifter-call-with-temps.md));
  - Wave 8C-2 (`for mut` walks);
  - Wave 7G-2 (`.first()` finds);
  - Wave 9E-1 (#972, one-line match arms).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `call_with_temps!` after `unsafe { stack_obj = o; temp[k] = v; }` | **Kept** (section 2.1). The store run may follow other statements in its block. |
| Typed calls to a callee with a `#[stack_obj]` parameter | **Kept** (section 2.1). |
| Pass-throughs whose callee declares words, as `unsafe { f(c, temp[k]) }` | **Kept**, behavioral only (section 2.2). |
| The order the typed calls are tried in | **Changed** (section 2.3). Each kind in a step of its own; copies of one call go together. |
| BCON / constant staged words, helpers that read their temps internally | **Left** for Track 8 (section 3.1). |
| `let mut x = 0; while S.step(&mut x)` walks | **Kept** (section 2.4). |
| A walk whose reset one statement parts from its loop | **Kept**, behavioral only (section 2.5). |
| `x = 0; if (!)S.step(&mut x)` as `.first()` | **Left** (section 3.2). The handle is live after the site. |
| `loop { if !S.step(..) { exit } .. }` find loops | **Surveyed and left** (section 3.3). They need a compiler form. |
| The last 95 sprite-flag sites | **Left** (section 3.4). Restoring them raises the `unsafe {` floor. |
| `hoist_common_tail` on one-line arms | **Fixed** (section 2.6). |

## 2. Kept

Each rewrite is kept only where one of these holds:

- the object builds the same bytes (both modes); or
- in behavioral mode, the tree's proof holds.

Either way, no tree's idiom floors may get worse, and no gated lint rule may report more.

### 2.1 Typed calls past `stack_obj` and a `#[stack_obj]` parameter

Wave 6G-2's typed-call pass writes a call whose words go through temps as the callee's typed
call. It missed two shapes.

**The store run shares its block.** A call often stages its object and its words in one block.
The finished corpus shows it as:

```rust
unsafe {
    stack_obj = self.id;
    temp[0] = 3;
    call_with_temps!(globals::g())?;
}
```

When the typed-call pass runs, the stores are still a block of their own, just before the
call: `unsafe { stack_obj = self.id; temp[0] = 3; } globals::g(temps)?;`. A later pass
(`with_temps`) moves the call into the block. The typed-call pass took a store run only where
it was the whole block. Now the run may be the block's trailing statements. The statements
before it stay, so the call above becomes:

```rust
unsafe {
    stack_obj = self.id;
}
globals::g(3)?;
```

The run is taken only where no statement before it names a temp. Such a statement would read
or write the temp before the run stores it.

None of these calls built the same bytes in the corpus: each is kept only by the behavioral
proof. `v113-9d2/beh` passes the temps to one such global 25 times; 9 of those calls are now typed.
Each of the other 16 stages a constant word in this shape; section 3.1 gives why they stay.

**A `#[stack_obj]` parameter.** A callee such as `fn f(&mut self, x: i16, #[stack_obj] o:
Object)` takes the object the call passes last. The compiler reads that object from the
cursor of the pass-through. The pass refused any callee with such a parameter. Now the words
take their places around the object: `f(sim, obj, temps(3))` becomes `f(sim, 3, obj)`. A
callee with two `#[stack_obj]` parameters names no place and stays.

### 2.2 The register form, behavioral only

A pass-through to a callee that declares its words is sometimes left as
`call_with_temps!(f(c))`. The typed call `f(c, v)` needs a value `v` for each word, and here
nothing names the temp: no store comes before the call in its tree.

`register_rewrites` writes such a call reading the temp by number:

```rust
unsafe { f(c, temp[0]) }
```

This is the `unsafe { }` block that `with_temps` writes around the macro, with the call typed.
It builds other bytes: the compiler stores `temp[0]` into `temp[0]`. So each site is kept only
where its tree's proof holds. A call already inside `unsafe { }`, and a call the typed form
can write, are not proposed.

### 2.3 The order the typed calls are tried in

Each kind of typed call is tried in a step of its own, in this order:

1. plain typed calls (Wave 6G-2's), by the bytes;
2. the wider ones of section 2.1, by the bytes;
3. plain typed calls, by the proofs (behavioral);
4. the wider ones, by the proofs (behavioral);
5. the register form, by the proofs (behavioral).

Each step's trials share a build budget per tree. In the first full relift, the new kinds were
tried in the same steps as the old ones. In one large file, the budget ran out before the
trials got back to five typed calls `v113-9d2` had kept. Separate steps keep every call an
older step took.

In the proof steps, copies of one call in one `fn` that would be written the same way are one
candidate: the proof keeps all of them or none. In the first full relift, a proof kept one of
two copies of a call that ended both branches of an `if`. The copies then differed, the later
tail hoist could no longer join them, and the tree gained an `unsafe { }` block. That
regressed four files' floors.

### 2.4 Walks from a declared handle

Wave 8C-2 writes `x = 0; while S.step(&mut x) { .. }` as `#[stack_obj] for mut x in S { .. }`.
It now also takes a declared handle:

```rust
let mut x: Object = 0;
while SetToNext::person().step(&mut x) {
    ..
}
```

The walk's `x` is scoped to the loop. So the site is taken only where nothing after the loop in
the declaration's block names `x`. It is kept only where the object builds the same bytes.

### 2.5 A reset parted from its loop, behavioral only

The lift often puts one statement between a reset and its step loop:

```rust
x = 0;
k += 1;
while SetToNext::person().step(&mut x) {
    ..
}
```

`commuted_walks` moves that statement before the reset, and writes the walk:

```rust
k += 1;
#[stack_obj] for mut x in SetToNext::person() {
    ..
}
```

The unflagged form, `unsafe { stack_obj = 0; } S; while W.step() { let o: Object = unsafe {
stack_obj }; .. }`, becomes `S; for o in W { .. }` the same way.

Where the body never writes the handle, the walk is tried as `for x` first. A walk the
compiler refuses as `for` is tried again as `for mut`: a body may move the cursor and put it
back without writing the handle.

The moved statement must be one that cannot fail and moves no object (`pure_stmt_end`):

- `[#[temp(N)]] let [mut] x: T[ = v];` with `T` other than `Object`; or
- `x = v;`, `x += v;` or `x -= v;`, where the fn declares `x` with a type other than
  `Object`, or as a `let` of a `random(..)` draw;
- `v` an integer literal, or a negated one;
- the statement names neither the handle nor the cursor.

An `Object` binding, or an untyped local, may be the cursor itself: a store to it moves the
walk's start. A constant's read can fail where the constant is an `extern` one.

Moving the reset past anything else did not prove in the samples:

- **Past a call** (7 sites, such as `self.f(lot)?`): on the call's failing path,
  the scratch state differs.
- **Past a `library_consts::..` read** (23 sites): the read of an `extern` constant can fail,
  and on that path `stack_obj` differs.

Each site is kept only where its tree's proof holds. Its bytes differ, since the reset moves.

### 2.6 `hoist_common_tail` on a one-line arm

Wave 9E-1 (#972) writes a match arm with one statement on one line: `pat => { T }`.
`hoist_common_tail` read a tail only from a statement on its own line, so it missed every
such arm. Where every branch ends with `T`, the lint now reads the one-line arm as it reads
the expanded layout, and leaves the arm `pat => {}` (or `pat => {},`).

It is left alone where:

- the arm's line has a comment;
- a comment ends on the line above it (that comment speaks of the arm);
- `T` holds a block.

Wave 9D-1 (#971) made the same change for one-line `unsafe { T }`.

## 3. Left, with the reasons

### 3.1 `call_with_temps!` the compiler cannot type yet (for Track 8)

The census of the calls left, by callee and by what comes before the call:

| `call_with_temps!` left in `v114-10b1` | `beh` | `strict` |
| --- | --- | --- |
| private callee that declares words, no store before the call | 3,252 | 1,267 |
| private callee that declares words, stores before the call | 844 | 268 |
| global, semi-global or `extern` callee, no store before the call | 384 | 323 |
| global, semi-global or `extern` callee, stores before the call | 285 | 372 |
| private callee that declares no words | 3 | 4 |
| total | 4,768 | 2,234 |

The census reads the source text: a store counts as "before the call" on the call's line or on
the lines straight above it. In `beh`, the stores before 491 calls hold only constants
(literals, the file's constants and enum values), and those before 155 hold an expression.

**Calls whose words are already in the temps (Track 8's main need).** Most calls left go to a
private helper that declares its words, with no store before the call: the caller's temps
already hold the words. The only typed spelling is the register form of section 2.2,
`unsafe { f(c, temp[0]) }`. The compiler lowers it with an expression node that stores
`temp[0]` into `temp[0]` before the call. On a sample tree, the proof is inconclusive because
of that node: the scratch-pointer state at the call differs (inherited in the original, set
by the expression in the rewrite), on a path where the call fails.

- **Need:** lower a call whose every word is `temp[i]` at its own place `i` (and whose other
  arguments the pass-through takes) to the pass-through call itself, with no stores. Its
  bytes are then the original's, and the lift can write every such site in both modes.

**Constant and BCON words.** A typed call with constant words compiles to a call with
immediate arguments, which is other bytes. Its proof is often inconclusive. On a sample tree,
the original stores the word into `temp[0]` and passes the temps; the typed call passes the
word directly and leaves `temp[0]` as it was. Temps are shared across the thread, so the callee
or the code after it may read that temp. The checker reports the paths as possibly different
and cannot decide them. A `#[temp(k)]` binding also builds other bytes, and so does a `mut`
binding or a binding passed to a global.

- **Need:** a call form that stages a constant word through its temp, as the original does.

**Globals that read their temps internally.** Some globals declare no parameters but read the
words their callers stage.

- **Need:** declared parameters on those `extern` trees.

**A binding read after a call.** The compiler refuses a binding read after a call or a
primitive that may write its temp: "`'value' is read where temp[0] may no longer hold it`".
Such sites stay as stores and a pass-through.

### 3.2 `.first()` for a reset and one step

The census of `v113-9d2/beh` finds 342 `if` sites that reset a handle and step it once: 177
positive, 161 negated and 4 compound. Wave 7G-2's `first_finds` already tries every one, and
refuses those whose handle is read after the `if`:

- `if let Some(x) = S.first() { .. }` scopes `x` to the `if`;
- after a failed step, the handle holds what the engine left there, which code after the site
  may read.

The other 1,248 positive and 925 negated `if S.step(..)` sites have no reset. They resume a
walk from the handle's current object, which `.first()` does not do.

### 3.3 Find loops

`v113-9d2/beh` holds 1,039 loops shaped like this:

```rust
loop {
    if !SetToNext::person().step(&mut x) {
        return false;
    }
    if x.attr[2] == 1 {
        break;
    }
}
```

The loop finds the first object that passes a test and leaves it in the handle, which the code
after the loop reads. Each loop by its reset and its exit:

| Reset before the loop | Exit when the walk ends | Loops |
| --- | --- | --- |
| yes | `return false` | 332 |
| no | `return false` | 251 |
| no | `return None` | 105 |
| no | `return true` | 90 |
| no | `return;` | 79 |
| yes | `return;` | 48 |
| no | `break 'b` | 38 |
| yes | `return None` | 33 |
| yes | `return true` | 24 |
| no | `continue` | 19 |
| other | | 20 |

A `for` walk cannot write these:

- its handle is scoped to the loop, and the code after the loop reads it;
- a `break` out of a `for` walk leaves the loop with no way to tell "found" from "ended";
- at least 582 loops have no reset and resume from the handle's current object.

The compiler has no form that keeps the handle live after a find, such as
`let Some(x) = S.find(|x| ..) else { return false; };`. **Need (Track 8):** a find form that
binds the found object for the code after it, lowered to the same step loop. The 437 reset
loops would be its first sites.

### 3.4 The last 95 sprite flags

The last 95 behavioral `scope(27, 0)` sprite-flag sites sit in 18 nested `raw { }` blocks.
`restore_idioms` restores only top-level raw statements. Restoring these would not help:

- **4 blocks (14 sites)** hold only `local[1] := 1;` and `refresh(target: 1, mode: 0)`. The
  refresh is `obj.refresh(RefreshMode::Redraw)`, but the `local[1]` test and store would each
  need an `unsafe { }` block. That raises the tree's `unsafe {` floor.
- **14 blocks (81 sites)** also hold steps, routes, animations, calls, random draws, constant
  reads and `scope(..)` reads. These stay raw as a whole. Restoring the sprite flags alone
  would split the block without removing it.

No code was written for them.

## 4. Measured

Full relift of all 1,191 objects, `v113-9d2` → `v114-10b1`:

| | beh | strict |
| --- | --- | --- |
| verdicts | 2,394 identical + 23,812 equivalent = 26,206 proven; 0 inconclusive, 0 omitted, 0 different | 24,278 identical + 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different |
| files changed | 185 | 5 |
| per-file idiom floor regressions | 0 / 1,191 | 0 / 1,191 |
| `call_with_temps!` | 5,498 → **4,768** | 2,234 → 2,234 |
| `temp[k] =` | 10,118 → 9,950 | unchanged |
| `unsafe {` | 25,605 → 25,524 | unchanged |
| `for` walks over `SetToNext` | 1,409 → 1,433 | 1,014 → 1,019 |
| `while SetToNext::..step(..)` | 640 → 616 | — |
| `if … \|\| …` | 3,754 → 3,797 | unchanged |
| lines | 784,100 → 783,935 | 921,168 → 921,163 |
| `check-corpus` warnings | 6,937 → 6,937 | 8,387 → 8,387 |
| `raw {`, `loop {`, `#[slot(`, labelled blocks, `!(` tests | unchanged | unchanged |

- **`strict`.** The five files that change each take a declared-handle walk (section 2.4).
  No typed call changed there: none of the wider typed calls of section 2.1 built the same
  bytes anywhere in the corpus, so only behavioral mode keeps them, by proof.
- **`if … || …`.** No join is new: the corpus holds 6,022 `||` before and after. The count
  reads an `if` test up to its first `{`, so it missed tests that start with
  `unsafe { call_with_temps!(..) }`. Those tests now start with the typed call.
- **First relift.** The first full relift regressed 7 floors in 5 `beh` files, with the same
  verdicts. Section 2.3 gives the two causes and their fixes. A behavioral lift of those 5
  files with the fixed binary had 0 regressions before the final relift. `v114-10b1` is the
  final relift.

`check-corpus` on `beh`, `strict` and `open-pack/objects` reports 0 failures, 0 unformatted
files, 0 lint errors and 0 files `lint --fix` would change. Open-pack builds byte-identical to
`main`, its 604 specs pass, and verify reports 0 violations.

## 5. Review

GPT-6.2 Sol reviewed the change. It found no way for the register step to drop a typed call an
earlier step kept: step 3 starts from step 2's accepted source and build. It reported six
findings. Each is fixed with a test:

- **A comment could go with a store run.** In `unsafe { stack_obj = 1; // note` / `temp[0] =
  2; }`, the run's removal starts at the kept statement's `;`, so the comment went with it.
  The bytes stay the same, so the byte gate kept it.
  - Fixed: a removal that would take a comment is not proposed.
  - Test: the commented case in
    `a_store_run_after_other_statements_in_its_block_is_taken_and_they_stay`.
- **The moved statement could move an object.** `let p: Object = 2;` before an unflagged
  step loop compiled as a store to the cursor, and `k = Other::Value;` can read an `extern`
  constant. The proof gate refused the first, but the finder should not propose it.
  - Fixed: the rules of section 2.5 (typed non-`Object` targets, literal values).
  - Test: the new cases in `a_statement_that_may_fail_names_the_handle_or_opens_a_block_stays`.
- **No `for mut` retry for a commuted walk.** A body that moves the cursor and restores it,
  without writing the handle, is refused as `for` but proves as `for mut`.
  - Fixed: a second round proposes `for mut` for the walks left (section 2.5).
  - Test: `a_walk_the_compiler_refuses_as_for_is_retried_as_for_mut`.
- **The declared-handle check read past the binding's scope.** A `let o` in an outer block
  after the loop's block counted as a use of the walk's handle.
  - Fixed: the check reads the declaration's block only.
  - Test: `a_name_past_the_declared_handles_block_is_another_binding`.
- **`hoist_common_tail` could put the tail in a `match` header.** With `match unsafe { .. }`
  and the arms' `{` on the next line, the candidate read the scrutinee's block as the arms'.
  The byte check refused the fix, but the candidate API offered it.
  - Fixed: every arm must sit inside the braces read as the arms'.
  - Test: `a_match_whose_scrutinee_holds_a_block_is_left_alone`.
- **A `{` in a string literal hid a one-line arm.** `0 => { Dialog::ok("T", "{x}").show(); }`
  was read as holding a block.
  - Fixed: the check skips string literals.
  - Test: `a_one_line_arm_whose_string_holds_braces_is_hoisted_as_its_expanded_layout_is`.

The review also asked for two more tests, both added:

- a two-statement one-line arm (`a_one_line_arm_of_two_statements_stays`);
- a tree whose typed call and register-form call are each kept by their own proof step
  (`a_typed_call_and_a_register_call_in_one_tree_are_each_kept_by_their_step`).

## 6. Verification

- **Full relift:** both modes, with the gates of section 4.
- **Per-file idiom floors:** 0 regressions in either mode against `v113-9d2`.
- **`check-corpus`:** run on `beh`, `strict` and `open-pack/objects`.
- **Open-pack:** byte-identical, its specs pass, and verify reports 0 violations.
- **Toolchain:**
  - `cargo +1.99.0 fmt --check`;
  - workspace clippy with `-D warnings`;
  - docs for the lift and lint crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests;
  - `check_repository.py --history`.
