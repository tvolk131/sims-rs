# `sims-antics`: `.antics` v3.4 Wave 10D-2: The Lift Writes the Compiler's New Forms: Brace-less `match` Arms, Named `call_with_temps!` Words, `let Some(x) = S.find(..) else { .. };` and a Neighbor's Person Words

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Lift (`sims-antics-lift`):**
    - `decompile/braceless_arms.rs` (new) and `ladder.rs`: a final pass that writes each
      one-line `match` arm holding one plain statement without its braces.
    - `decompile/with_temps.rs` (`named_groups`, `named_site`): a pass-through call names the
      words it stages. `typed_temps.rs`: `callee_key` is visible to the module's siblings.
    - `decompile/first_finds.rs` (`find_site`, `leaves_in`): a search loop becomes
      `let Some(x) = S.find(|x| test) else { .. };`.
    - `decompile/engine_names.rs`: a neighbor's person word by its name
      (`neighbor_person_word`, `quarantined_blocks`).
  - **Lint (`sims-antics-lint`):** `common_tail.rs`. `hoist_common_tail` reads a brace-less arm
    the way it reads the arm's braced layout.
  - **Tests:**
    - New: `decompile/tests/wave10d2_lift.rs`, the `with_temps.rs` and `braceless_arms.rs`
      unit tests, and `tests/integration/v3_4_wave10d2_lint.rs`.
    - Updated to the named-word spelling: three lift integration tests
      (`v2_8_step2_finale`, `v2_lift_wave2`, `v3_2_wave6g2_lift`). Each still covers a call
      that stages no word, which passes the temps through bare.
- **Not in scope:** the compiler (`sims-antics`), the verifier (`sims-antics-verify`),
  `docs/roadmap.md` and open-pack. Open-pack builds byte-identical to `main`.
- **Corpus:** `v115-base` (`main` at `5f7584afa`, relifted) moves to `v115-10d2`. Deltas are
  also given against `v114-10b1`.
- **Builds on:**
  - Wave 10A-1 (brace-less arms pinned in the compiler; `.on(o)` on three more primitives);
  - Wave 10B-1 (`hoist_common_tail` on one-line arms);
  - Wave 10C-1 (the numeric engine-word audit);
  - Wave 10D-1 (`call_with_temps!` naming its words; `S.find(..)`).

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `.on(o)` on `RunTreeByName`, `FindLocation`, `SpecialEffect` | **Already written** on `v115-base`: `main`'s lift took Wave 10A-1's targets as soon as the compiler did. Measured, and the rest is left (section 3.1). |
| Brace-less one-line `match` arms (≤ 100 columns) | **Kept** (section 2.1). The lint reads them too, and `--fix` changes 0 files. |
| Named words in `call_with_temps!` | **Kept** (section 2.2). |
| `let Some(x) = S.find(\|x\| test) else { .. };` | **Kept** (section 2.3). |
| `let Some(x) = S.first() else { .. };`, clean sites | **Measured and left** (section 3.2). The byte-identical sites leave the declared handle unused. |
| The nine engine words of Wave 10C-1's audit | **Two kept** for a neighbor (section 2.4). Every other site is counted with its reason (section 3.3). |

On the corpus (`v115-10d2` against `v115-base`):

| Idiom | `beh`: `v114-10b1` → `v115-base` → `v115-10d2` | `strict`: `v114-10b1` → `v115-base` → `v115-10d2` |
| --- | --- | --- |
| one-line braced arms `pat => { S; }` | 4,927 → 4,927 → **24** | 1,324 → 1,324 → **25** |
| `call_with_temps!` calls naming their words | 0 → 0 → **713** (of 4,766) | 0 → 0 → **354** (of 2,234) |
| `temp[k] = ..` stores | 9,950 → 9,951 → **8,663** | 11,402 → 11,405 → **10,924** |
| `.find(\|x\| ..)` searches | 0 → 0 → **219** | 0 → 0 → **212** |
| `loop {` | 7,958 → 7,959 → **7,740** | 6,416 → 6,416 → **6,202** |
| `neighbor.person[N]` | 136 → 136 → **70** | 128 → 128 → **63** |
| `unsafe {` | 25,524 → 25,448 → **25,315** | 31,168 → 31,263 → **31,158** |
| lines | 782,744 → 782,115 → **779,410** | 919,972 → 919,576 → **917,798** |

## 2. Kept

### 2.1 Brace-less one-line `match` arms

The formatter writes an arm holding one short statement on one line, `pat => { S; }`. Wave
10A-1 pinned the compiler's short arm, `pat => S,`, which builds the same bytes. A final lift
pass (`braceless_arms`) now writes that short form. It runs on the formatted source, after
every other pass and before the final build, so it sees the formatter's one-line arms.

An arm is written without braces where all of these hold:

- its block holds one statement ending in `;`, with nothing nested in it;
- the statement does not open a scope or block of its own (`let`, `if`, `while`, `loop`,
  `for`, `match`, `unsafe`, `raw`, `const`, `static`);
- the arm has no comment, sits on one line, and ends that line (with or without its `,`);
- the new line fits in 100 columns.

```rust
match self.level {
    0 => self.level = 4,
    1 => return false,
    _ => self.reset(),
}
```

All the arms are tried together, then in halves (`keep_joint`, 8 builds). An arm is kept only
where the object builds the same bytes.

Arms left braced: in `beh`, 24 one-line arms, and in `strict` 25.
Every one of them is `let _ = f(..);`. A `let` is no short-arm statement, so the brace-less
form cannot write it.

**The lint.** `hoist_common_tail` hoists a statement every arm of a `match` ends in. It now
reads `pat => S,` as it reads `pat => { S; }`:

- A bare exit (`return ..`, `break`, `continue`, `panic!(..)`) or an assignment is the
  statement `S;`.
- An expression is the arm's value and is never hoisted.
- A hoisted arm is left `pat => {}`, as a braced one is.
- The last arm may have no `,` when its `}` opens the next line.

Without this, `lint --fix` would leave a brace-less arm's statement in place while it hoisted
its braced siblings' statements. The corpus fixed point would then move. `check-corpus` reports
0 files `--fix` would change on both corpora.

### 2.2 `call_with_temps!` names its words

Wave 10D-1 let `call_with_temps!(f(c, words..))` name all of a callee's words. The lift's
pass-through stage (`f(c, temps(v0, ..))`, which it writes as stores and a bare
`call_with_temps!(f(c))`) now first tries the named form:

```rust
// Before
unsafe {
    temp[0] = 3;
    temp[1] = 4;
    call_with_temps!(self.add())?;
}
// After
unsafe { call_with_temps!(self.add(3, 4))?; }
```

A call is named only where every rule here holds:

- **The callee's parameters are known.** The callee is a tree of the file, a library tree or an
  extern the source declares (`zero_temp::callees`). Each parameter's temp is its position, or
  `#[temp(k)]`'s `k`. A callee taking the `#[stack_obj]` object as a parameter is left.
- **Each staged word has a parameter.** A parameter no staged word fills is named by its own
  temp, `temp[k]`.
- **A staged word is pure:**
  - it reads no `temp[..]`, `param[..]` or `local[..]`;
  - it reads no `#[temp(k)]` binding's register;
  - it runs no code (no `(`).

  An earlier store could otherwise have changed what it reads. Those calls keep their stores.
- **The source reads no more raw temps.** The `temp[k]` words a call names are never more than
  the stores it drops.

The `unsafe { }` the call needs stays. The compiler takes the form only there, since the callee
still sees all 8 temps. A call with no staged word (the temps pass through untouched) stays
bare: naming its words would only add `temp[k]` reads.

Calls are tried in three rounds: named, then the existing by-name stores, then by-number
stores. A call is kept only where the object builds the same bytes.

### 2.3 `let Some(x) = S.find(|x| test) else { .. };`

```rust
// Before
obj = 0;
loop {
    if !SetToNext::person().step(&mut obj) {
        return false;
    }
    if obj.attr[1] > 0 {
        break;
    }
}
// After
#[stack_obj]
let Some(obj) = SetToNext::person().find(|obj| obj.attr[1] > 0) else {
    return false;
};
```

`find_site` (in `first_finds.rs`, pinned spelling) takes a loop where all of these hold:

- **The handle is reset** to 0 right before the `loop`, with nothing between.
- **The loop is unlabelled** and has the shape `if !S.step(&mut x) { E } B* if T { break; }`.
  No branch has an `else`, the step's argument is the reset handle, and the test's `break;`
  sits right before the loop's `}`.
- **`E` diverges.** It holds no raw code, no bare `break` or `continue` (it runs inside the
  search's loop) and no handle name.
- **`B*` and `T` only read.** They write neither the handle nor `stack_obj`. They never leave:
  no `return`, `?`, `panic!()`, `break`, `continue` or raw code. They hold no comment.

`B*` goes into a block closure, `|x| { B* T }`. `Some(mut x)` is written where the rest of the
block writes the handle. Wave 10D-1's checks in the compiler (the cursor rules, the escape
check) run again on the rewritten source, and the site is kept only where the object builds
the same bytes.

### 2.4 A neighbor's person words by name

`h.neighbor.person[N]` is now written `h.neighbor.<name>` where a person word has index `N`.
The neighbor scope lowers it to the same `scope(32, N)` read. Only two names build the same
bytes:

- `person[65]` as `gender_kind`;
- `person[32]` as `visitor_kind`.

The neighbor table's own fields (`age`, `friend_count`, ..) are other words, so `person[58]`
keeps its number (section 3.3). A store needs a writable word.

**A guard on the quarantine.** A named word can leave a statement in the middle of a
quarantined run with no raw word left in it. The register quarantine then splits the run's
`unsafe { }` into two blocks: one file in the first relift went from 35 to 36. The pass now
keeps a neighbor's names only where the quarantine writes no more `unsafe { }` blocks than with
their numbers (`quarantined_blocks`). This is a text check, so it spends no build. The guard
applies only to the new neighbor names. The person words named since Wave 6B-2 are unchanged.

## 3. Left, with the reasons

### 3.1 `.on(o)`: the sites left

Counts of `.on(o)` on the three primitives (`v114-10b1` had none):

| | `beh` | `strict` |
| --- | --- | --- |
| `RunTreeByName` | 505 | 467 |
| `FindLocation` | 126 | 72 |
| `SpecialEffect` | 63 | 61 |

Wave 10A-1 allowed `.on(o)` on these three, and `main`'s lift writes it already, so this wave
adds no `.on(o)` site. On `strict`, a `stack_obj = o;` store still leads 115 statements on
these primitives. None can take `.on(o)`:

- **109 gap sites** (`SpecialEffect` 64, `RunTreeByName` 28, `FindLocation` 17): a statement
  between the store and the call reads `stack_obj`, or calls a tree that may.
- **6 adjacent sites** (`FindLocation` 3, `RunTreeByName` 3). Each falls into one of two
  shapes:
  - the call's own condition reads the cursor before it (`if stack_obj == 0 || P..`), so the
    store must come first;
  - the new object is read through the cursor itself (`stack_obj = stack_obj.hand;`), and the
    lift's `.on(o)` pass leaves an operand naming `stack_obj`.

In the gap sites and the first adjacent shape, moving the store into the call would change
what is read.

### 3.2 `let Some(x) = S.first() else { .. };`

The census of `x = 0; if !S.step(&mut x) { E }` sites on `v115-base`:

| | `beh` | `strict` |
| --- | --- | --- |
| sites | 102 | 44 |
| `let Some(x) = S.first() else { E };`, byte-identical | 18 | 4 |
| other bytes, no tree larger | — | 3 |
| refused (the handle is read outside the `if`) | 83 | 37 |
| a tree larger | 1 | — |

At every byte-identical site, nothing reads the handle by name after the step. So the lift's
own spelling there is the test `if S.first().is_none() { E }`, which is byte-identical too.
Both spellings leave the handle's declaration, `let mut x: Object = unsafe { stack_obj };`,
with no use, and the lint warns (`unused_variable`). The lift keeps a rewrite only where the
lint's counts do not rise, so it keeps the step loop. Writing these sites would mean also
dropping the declaration, which reads the cursor. Dropping it is a pass of its own, and it is
left.

### 3.3 The engine words of Wave 10C-1's audit

Each site was probed on `v115-base`, outside raw code: one site rewritten per build, bytes
compared.

| Word | Sites (`beh` / `strict`) | Outcome |
| --- | --- | --- |
| `data[11]` (`id`) | 41 / 38 | **None.** Every site is a store, and `id` is read-only. |
| `data[1]` (`facing`) | 280 / 197 | **None.** `facing` is a `Direction`: the sites compare it to integer patterns or do arithmetic on it, which the strict enum refuses. |
| `me.person[32]` (`visitor_kind`) | 15 / 6 | **None.** `me` has no such field in the compiler. |
| neighbor `person[32]` | 5 / 5 | **Kept** as `visitor_kind` (section 2.4). |
| neighbor `person[58]` | 69 / 63 | **None.** The neighbor's `age` is the table's field 2, another word: other bytes everywhere. |
| `me.person[65]` (`gender_kind`) | 41 / 39 | **None.** `me` has no such field in the compiler. |
| neighbor `person[65]` | 50 / 48 | **Kept** as `gender_kind` (section 2.4). |
| `data[29]`, `data[25]`, `data[5]`, `global[9]` | 0 / 0 | **No source sites.** Every use is in raw code. |

So the names need compiler work first: `me.visitor_kind` and `me.gender_kind`, an `id` the
compiler lets a script store, and integer patterns for `facing`. **For the coordinator:** these
are the Wave 10E items for `sims-antics`, outside this wave's fence.

### 3.4 Pass-through calls left without names

The staged sites left on `v115-10d2`:

- **Callees that declare no words:** engine globals (`globals::..()`) and library externs a
  source declares with no parameters. The lift cannot tell which temps such a callee reads.
- **Words that read a temp, a binding's register or run code** (section 2.2).
- **Calls whose named form builds other bytes,** most often a typed parameter the staged word
  does not match.

A call that stages nothing is never named (section 2.2).

## 4. Gates

| Gate | `beh` | `strict` |
| --- | --- | --- |
| Verdicts (`v115-10d2`) | 26,206 / 26,206 proven (2,394 identical, 23,812 equivalent); 0 inconclusive, 0 omitted, 0 different | 24,278 identical, 1,917 equivalent; 10 inconclusive, 1 omitted, 0 different (as `v115-base`) |
| Per-file idiom floors against `v115-base` | **0** regressions | **0** regressions |
| Per-file idiom floors against `v114-10b1` | 57 files (`v115-base` itself: 65) | 48 files (`v115-base` itself: 57) |
| `check-corpus` | 0 failures, 0 unformatted, 0 lint errors, 0 files `--fix` would change | the same |

The floors against `v114-10b1` were already raised by `main` before this wave: mostly
`unsafe {` and `temp[k] =` in files Waves 10C-1 and 10D-1 relifted. This wave adds none, and
it removes some of them. No floor rises against `v115-base`.

**The first relift** had one regression: the `unsafe {` split of section 2.4, in one `beh`
file. The guard fixed it. A lift of that file with the fixed binary had 0 regressions and kept
its other neighbor names. `v115-10d2` is the relift after the guard and the review's fixes.

## 5. Review

GPT-6.2 Sol reviewed the change. It found no accepted rewrite that moved the cursor
incorrectly, read an overwritten temp, or skipped a byte check. It reported four findings, all
fixed:

- **Three lift integration tests expected the old spelling.** They expected the stores and a
  bare `call_with_temps!(f())` where the lift now names the words. The expectations are
  updated, and each test still covers a call that stages no word.
- **An implicit tail value read as a statement.** In
  `fn t(&mut self) -> bool { match .. { 0 => false, _ => false, } }`, each arm is an implicit
  `return`, so `hoist_common_tail` proposed hoisting `false;`.
  - Fixed: an exit counts only as its keyword writes it (`return ..`, `break`, `continue`,
    `panic!(..)`).
- **A `,` inside a call's arguments read as the arm's end.** In
  `0 => self.level = self.pick(1,` followed by `2),` on the next line, the arm was read as
  ending at that `,`.
  - Fixed: an arm's text must close every `(`, `[` and `{` it opens.
- **A hoist after a `match` that is a brace-less arm's body.** In `0 =>` followed by
  `match self.mood { .. }`, the hoisted statement became a second statement in the outer arm.
  - Fixed: a chain whose token before it is `=>` is left alone.

The three lint fixes are covered by
`a_braceless_arm_tail_value_split_call_or_nested_match_is_left_alone`. That test fails with
the fixes taken out. The quarantine guard of section 2.4 is covered by
`a_neighbor_word_that_splits_a_quarantined_run_is_counted`.

## 6. Verification

- **Final relift** into `cache/track8/v115-10d2/{beh,strict}`, with the gates of section 4.
- **Per-file idiom floors:** 0 regressions in either mode against `v115-base`.
- **`check-corpus`** on `beh`, `strict` and `open-pack/objects`: 0 failures, 0 unformatted
  files, 0 lint errors, and 0 files `lint --fix` would change.
- **Open-pack:** byte-identical to `main`, its 604 specs pass, and verify reports 0
  violations.
- **Toolchain** (`cargo +1.99.0`, `-j4`):
  - `fmt --check`;
  - workspace clippy with `--all-targets -D warnings`;
  - docs for the lift and lint crates, with and without private items;
  - the `sims-antics`, lint, lift and verify tests;
  - `check_repository.py --history`.
