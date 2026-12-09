# `sims-antics-lift`: `.antics` v3.3 Wave 6I: `let x = if` / `let x = match` Initialization

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:** the lifter only: the new `crates/sims-antics-lift/src/decompile/let_branch_init.rs`,
  its call in `decompile/ladder.rs` (`finish_finalize_lift`), two helpers made `pub(super)`
  (`guards::for_each_ast_stmt_list`, `idioms::lint_counts_kept`) and the unit tests in
  `decompile/tests/wave6i_let_init.rs`. `sims-antics`, `sims-antics-lint`,
  `sims-antics-verify` and `open-pack/` are not changed.
- **Builds on:** the compiler's `let x = if ..;` / `let x = match ..;` expressions, which are
  lowered in place (no scratch local) for a plain binding and for a `#[temp(k)]` binding
  whose staging is not observable; the ladder's per-candidate byte trials (`keep_joint`) and
  the behavioral per-tree proof (`behavioral_fixes`).
- **Policy:** a fold is kept only where the object still builds the same bytes and no gating
  lint rule reports more (both modes), or, in behavioral mode, where its tree is proven to
  behave as before. Every verdict stays as it was.

## 1. Problem

The lifter writes a value chosen by a test as a declaration followed by assignments:

```rust
let x: i16;
if self.a < 3 {
    x = self.a;
} else if self.b == 0 {
    x = 5;
} else {
    x = Tuning::E1;
}
```

Rust writes this as one initializer. The v94-6h behavioral corpus had 8,408 uninitialized
`let x: T;` declarations. Of the ones followed directly by an `if` or `match`, about 170
assigned the binding on every arm and nothing else, so the declaration could take the
`if` / `match` as its initializer.

## 2. Decision

### 2.1 The shape that folds

A new text pass (`let_branch_inits`) looks at each statement list of the parsed file for an
uninitialized `let [mut] x: T;` (not a `#[param(N)]` alias; a `#[temp(k)]` attribute on the
line above or a `#[slot(N)]` attribute on the same line is kept) followed directly by:

- an `if … else if … else` chain that ends in a plain `else`, or
- a `match` with at least two arms (the compiler checks exhaustiveness, as before).

Every arm must be exactly one of:

- `x = <value>;`, a plain `=` with no `#[pad4]` and a value that does not name `x`;
- one diverging statement: `return ..;`, `break;`, `continue;` or `panic!()`;
- one nested `if` / `match` that fills the arm's block alone and folds the same way. Only one
  level of nesting is taken.

At least one arm must be a value. The heads (tests and scrutinees) must not name `x`.

These cases stay written out:

- an arm with more than its assignment (`self.b = 1; x = 2;`): an initializer holding side
  effects reads worse than the statements;
- a self-read (`x = x + 1;`);
- a missing `else`, so some path leaves `x` unassigned;
- every arm diverging;
- a comment anywhere between the `let` and the closing `}`, since the rewrite would drop it;
- a bare nested arm (`0 => if .. { .. } else { .. },`). Neither corpus writes one.

### 2.2 The text it writes

```rust
let x = if self.a < 3 {
    self.a
} else if self.b == 0 {
    5
} else {
    Tuning::E1
};
```

- **One line or one arm per line.** A two-arm `if` whose values are plain expressions takes
  one line (`let x = if c { a } else { b };`) when the whole line fits in 100 columns.
  Everything else is written one arm per line. A diverging arm stays a block of its own
  (`} else {\n    return false;\n}`). `match` arms are written `pattern => value,`, with no
  comma after the last arm, as `fmt` writes them.
- **`mut`.** The fold drops `mut`. Each fold is then checked on its own with the
  mutability analysis (`file_mutability_violations`), and gets `mut` back only when the
  binding is written again after its initializer. A fold whose text does not parse is
  dropped, so it cannot change another fold's result.
- **`: T`.** The annotation is dropped when the values give the binding the declared type
  without it. For `i16`, that means no value is an upper-case path outside a file table
  (`mod Name { const .. }`). A value such as an engine enum constant would type the binding
  as that enum. For another `T`, every value must be a `T::V` path. When the
  annotation-free form is refused, a second round tries the same fold with `: T` kept.

### 2.3 Gating

`Model::let_branch_inits` runs two rounds, first the preferred text and then the annotated
fallback. Each round regenerates its candidates from the current text, so offsets never go
stale. In each round, `keep_joint` bisects the candidates within a budget of 24 builds. A
set is kept when:

1. the object builds byte-identical to the current `recompiled` bytes; and
2. `idioms::lint_counts_kept` holds, so no rule that gates the lift's rewrites reports more.

In behavioral mode, the folds that no byte trial kept are passed as lint fixes to
`behavioral_fixes`. That keeps a fold only where its tree's proof still holds after the
whole file is rebuilt.

### 2.4 Placement

The pass runs at the end of `finish_finalize_lift`, after the temp bindings have named their
`#[temp(k)] let`s and after the pass-through and temp-call rewrites. It runs just before
`polish::with_needed_mut` settles `mut`. That way no earlier pass that reads, moves or
inlines a `let` sees the new shape, and the `recompiled` / `checks` pair it is gated on is the
final one. It also comes after `inline_selector`, `branch_polish` and `mut_bindings`, so
those passes do not have to learn the expression form.

### 2.5 Why some `#[temp(k)]` folds build other bytes

`#[temp(k)] let x = if ..;` becomes `temp[k] = if ..;`. The compiler lowers it in place,
with each arm writing `temp[k]`, only when that staging is not observable. When it is
observable, the compiler re-lowers the object with the copying form: a scratch local takes
each arm's value and one more node copies it to `temp[k]`. A tree's staging is observable
when:

- the tree keeps its layout (`node_order`, `keep_layout`);
- the tree follows main's rules;
- its text may name frame words;
- its bottom frame would have no word at all.

The copying form has more nodes, so the strict byte trial refuses it.

- **Strict:** 25 of the 26 strict sites left are in layout-kept trees.
- **Behavioral:** 12 sites (11 `#[temp]`, 1 plain) still build other bytes in both forms,
  and their trees' proofs do not hold, so they stay written out.

## 3. Results

Full 1,191-object lift (`-j4`, toolchain 1.99.0), v94-6h → v95-6i:

| Behavioral corpus | v94-6h | v95-6i | Change |
|---|---:|---:|---:|
| lines | 857,974 | 857,451 | −523 |
| `let x = if` | 35 | 192 | +157 |
| `let x = match` | 39 | 47 | +8 |
| uninitialized `let x: T;` | 8,408 | 8,243 | −165 |
| lint warnings | 7,013 (774 files) | 7,013 (774 files) | 0 |

| Strict corpus | v94-6h | v95-6i | Change |
|---|---:|---:|---:|
| lines | 967,124 | 967,032 | −92 |
| `let x = if` | 7 | 22 | +15 |
| `let x = match` | 0 | 5 | +5 |
| uninitialized `let x: T;` | 15,843 | 15,823 | −20 |
| lint warnings | 8,399 (889 files) | 8,399 (889 files) | 0 |

Folded sites by binding and branch:

| | plain `if` | plain `match` | `#[temp]` `if` | `#[temp]` `match` | `#[slot]` `if` | `#[slot]` `match` | total |
|---|---:|---:|---:|---:|---:|---:|---:|
| behavioral | 112 | 8 | 43 | 0 | 2 | 0 | 165 |
| strict | 0 | 0 | 0 | 0 | 15 | 5 | 20 |

The strict corpus has few plain uninitialized bindings, because its bindings stay pinned to
frame words (`#[slot(N)]`).

The verdicts are unchanged:

- **Behavioral:** 2,399 identical and 23,807 equivalent, so all 26,206 trees are proven, with
  0 inconclusive, 0 omitted and 0 different.
- **Strict:** 24,278 identical, 1,917 equivalent, 10 inconclusive, 1 omitted and 0 different,
  as in v94-6h.

`check-corpus` on both corpora reports 0 check failures, 0 unformatted files, 0 lint errors
and 0 `lint --fix` diffs.

Open-pack builds byte-identical with the v94 and v95 binaries. Its 604 tests pass, and
`verify` reports 0 violations.

## 4. Review

One review round found four issues, three of which were fixed:

- **Comments.** A comment between a head and its `{`, inside the declaration, or after a
  bare `match` arm's value would have been dropped. Such text can still build the same
  bytes. A fold whose range holds any comment is now refused.
- **Proposals that do not parse.** `mut` was computed on all proposals applied together. One
  proposal that did not parse could therefore cost every other fold its `mut`. Each fold is
  now checked on its own, and a fold that does not parse is dropped.
- **A binding named like a keyword.** A binding named `unsafe` (`if unsafe { .. }`) could
  make the token scan skip the real `then` block. Each arm's parsed statement must now lie
  inside the block the tokens give.
- **Bare nested arms** (`0 => if .. { .. } else { .. },`) are not folded. Neither corpus
  writes one, so this was left (§2.1).

## 5. Tests

`decompile/tests/wave6i_let_init.rs` (14 tests). Each fold case checks that the folded
object builds the same bytes as the original:

- an `else if` chain of runtime values;
- a `#[temp(0)]` binding, which keeps its attribute and drops `mut`;
- a short two-arm `if`, written on one line;
- a diverging `else { return false; }` arm;
- a `match` init, including one whose last arm is `panic!()`;
- a nested `if` filling an arm;
- a binding written again, which keeps `mut`; with two folds, each settles its own `mut`;
- refused shapes: a multi-statement arm, a self-read `x = x + 1`, a missing `else`, all
  arms diverging, and comments in the head, the declaration or a bare arm;
- a value of another type (an engine enum constant next to a literal), which keeps `: i16`;
- a binding named `unsafe`;
- the ladder end to end: a strict lift folds a `#[slot(0)]` chain with its attribute on the
  `let`'s line.
