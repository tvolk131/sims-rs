# `sims-antics-lift`: `.antics` v3.2 Wave 6B-Lift: Typed Pass-Through Calls, Named Person Words and Expansion Bits, Tail Returns and `Option` Adapters

*Decided 2026-12-07.*

- **Status:** Accepted
- **Scope:** the lifter only (`crates/sims-antics-lift/`): `zero_temp/{extern_params,
  bound_args}.rs`, `decompile/{engine_names, option_idioms, tidy, temps, ladder}.rs`, with
  tests in `sims-antics-lift`. `sims-antics`, `sims-antics-lint` and `open-pack/` are not
  changed.
- **Builds on:** [Wave 6B-1](20261207-antics-v3-2-wave6b1-expr-option.md) (tails,
  `.unwrap_or`, `.is_some()` / `.is_none()`) and
  [Wave 6B-2](20261207-antics-v3-2-wave6b2-enums-and-names.md) (person words, expansion
  bits, extern contexts with `#[temp(N)]`); this is the lift follow-up of Wave 6B-2 §2.5.
- **Bound:** the lifted corpus keeps its proofs: behavioral 26,206 / 26,206 trees proven, and
  strict 26,195 / 26,206 with no tree lost.

## 1. Problem

Waves 6B-1 and 6B-2 added forms that the lifter did not write:

- Extern signatures with both a context (`me: &mut Actor`, `lot: &mut Lot`) and `#[temp(k)]`
  parameters. The lifter dropped the contexts when it inferred the temp parameters.
- Pass-through calls `f(sim, temps)` that hand on temps the tree has already bound by name
  (`#[temp(0)] let roll = ..;`). The corpus has 1,510 (behavioral) and 10,704 (strict)
  such lines.
- The 17 named person words (`interest_*`, `zodiac`, `next_footprint_extension`) and the
  expansion bits `Extras` (1), `Parties` (2) and `BonusObjects` (5).
- Tail values for a function's final `return x;`, in strict mode.
- `.unwrap_or(d)` / `.unwrap_or_else(|| d)` for an `if let Some(v) = f() { x = v; }`
  over a default, and `.is_some()` / `.is_none()` for a `-> Option` call a condition tests.

## 2. Decision

Every rewrite below is a text rewrite in the lifter's ladder. A rewrite is kept only where
the object still builds the same bytes (`same_bytes`). Each pass groups its rewrites and
tries them with `keep_joint`: all at once, then by halves, so one rewrite that fails does
not sink the rest. Each pass spends at most 8 builds.

### 2.1 Extern contexts beside `#[temp(k)]` parameters

`extern_params.rs` keeps an extern's context declarations ahead of the `#[temp(k)] arg_k:
i16` parameters it infers:

```text
fn global_3000(me: &mut Actor, lot: &mut Lot, #[temp(0)] arg_0: i16) -> bool;
..
global_3000(7)
```

Call sites do not pass contexts, so they are unchanged (`global_3000(7)`).

### 2.2 Pass-through calls name their bindings

`bound_args.rs` walks each member body (trees, hooks, `fn`s, interactions) with a scope of
bindings. A pass-through call `f(c0, .., temps)` (capability names, then `temps`) to a
private tree or extern is rewritten when temps `0..n` of the callee's word parameters are
all `#[temp(k)]` bindings in scope:

| Callee's parameters | Lift |
|---|---|
| all `#[temp(k)]` | `f(sim, roll, other)`: each name is its own parameter's binding |
| positional `arg_0..arg_n-1` | `f(sim, temps(roll, other))` |
| anything else (gaps, `#[stack_obj]`) | unchanged |

- **Same bytes.** A `#[temp(k)]` binding is temp `k`'s cell. Staging it into temp `k`
  (`temps(b)` entry `k`, or a `#[temp(k)]` parameter) stores nothing, so the call builds
  the pass-through's bytes. The positional spelling `f(roll)` is not used: it stages
  `roll` as the callee's last store, an extra node (Wave 6B-2 §2.4).
- **Scope.** A later binding of the same name, of any kind, shadows an earlier one. A
  temp whose latest binding is shadowed is not named, and the call is left alone.

### 2.3 Person words and expansion bits by name

`engine_names.rs` rewrites `X.person[N]` to `X.<name>` for the 17 new words
(`sim.person[46]` → `sim.interest_travel`), on a Sim, a handle or `stack_obj`, and
`has_bit(N)` on `world.expansions` to the flag:

- Inside a padded `expr(..)` it writes `has_bit(Expansions::Parties)`. Elsewhere it writes
  `.contains(Expansions::Parties)`, because `contains` inside `expr(..)` builds other
  bytes. "Inside" means any open `(` of the statement that `expr` opens, however many
  grouping or call parentheses lie between.
- Unchanged:
  - a file that declares its own `Expansions` keeps the bit numbers. The declaration is
    read from tokens, so a string such as `"enum Expansions"` declares nothing;
  - a word nested inside another index keeps its number;
  - reads in `raw { }` blocks keep their numbers;
  - reads on `me: &Actor` / `&mut Actor` keep their numbers, because the person names
    resolve on a Sim and a handle, not on an `Actor` (unknown field).

Person-word rewrites are grouped by root, and each bit test is its own group, so a refused
bit does not take the others with it.

**The lint still does not propose the names.** `sims-antics-lint/src/fields.rs` keeps
`UNPROPOSED_PERSON_WORDS` and `UNPROPOSED_FLAGS`. Its test
`the_new_names_are_not_proposed_yet` asserts that, so this change leaves it alone (§6).

### 2.4 Final returns as tails, in both modes

`tidy.rs` makes one group per function of its final `return x;` statements (the body's
last statement, and each arm's last statement of a final `if` / `match`), written `x`.

- **Signatures after attributes.** `fn_signature` strips `#[..]` from the line, so a
  `#[ret(..)] fn` takes a tail too.
- **Behavioral** keeps its early pass, before the passes that move `let`s, and runs the
  late one too.
- **Strict** runs only the late pass, after the register quarantine and the table entries.
  The early pass raised strict `unsafe` lines on the sample (+91). Its tails split a body
  the quarantine would otherwise have wrapped whole, as one block.
- **Not inside `unsafe { }`.** The parser refuses a tail inside an `unsafe { }` block
  ("expected `;`"), even where `compile_v2_source` accepts the text. A trial that went
  through `unsafe { }` broke 21 of 30 strict sample lifts, so it was reverted. A strict body
  the quarantine wraps whole keeps its `return`s. These account for most of the strict
  `return true;` lines that remain (§4.2).
- **Not before a `dead_nodes { .. }` footer.** The parser takes a tail there, but the
  formatter writes it on the footer's line (`true dead_nodes {`). On the strict sample that
  happened 91 times, which reads worse than the `return`, so the `return` stays (§7, finding 3).

### 2.5 `Option` adapters

`option_idioms.rs`:

- **`.unwrap_or` / `.unwrap_or_else`.** Two forms, run just before `mut_bindings`, after
  the passes that sink a `let` onto its default:
  - `if let Some(v) = CALL { x = v; } else { x = d; }` → `x = CALL.unwrap_or(d);`
  - `[#[slot(N)]] let [mut] x[: T] = d; if let Some(v) = CALL { x = v; }` →
    `let [mut] x[: T] = CALL.unwrap_or(d);`

  In the first form, a default that calls takes `.unwrap_or_else(|| d)`. The rewrite is
  refused when `CALL` reads `x`. `mut` is kept only when `x` is written later in the block.
  - **The second form takes only a literal default** (`4`, `-1`, `true`). For a fresh
    local, the adapter lowers the default on the `None` path, after the call, while the
    text stores it before. The two orders give the same bytes only for a literal, so any
    other default would just spend a build.
  - **The `#[slot(N)]` pin is dropped.** A pinned local makes the compiler stage the value
    through a scratch local, so the bytes differ. Unpinned, the compiler allocates the
    same slot, and the byte check confirms it.
- **`.is_some()` / `.is_none()`.** A call to a `-> Option` tree that an `if` / `while`
  condition tests bare (after a keyword, `&&`, `||`, `!` or `(`, and before `&&`, `||`,
  `)` or `{`) takes `.is_some()`. A negated call `!f(..)` becomes `f(..).is_none()`.
  - In a test position these build the bare call's bytes (Wave 6B-1 §2.3).
  - A call's arguments are values, not the test, so the scan steps over each call whole.
    The edits never overlap.
  - The pass runs last, so the earlier passes that read such a test's `Some` value as an
    `if let` see the bare form first.
  - `if let`, and calls read as values, are left alone.

### 2.6 Ladder order

1. behavioral early `tail_expressions`
2. `option_defaults` (before `mut_bindings`)
3. `bound_temp_calls` (after `temp_bindings`), then `engine_names`, before the register
   quarantine (a named word needs no `unsafe { }`)
4. after the quarantine and the tables: late `tail_expressions` (both modes), then
   `option_tests`, then field names and `pub fn`

`engine_names` first ran early, after the lint spellings. On the full corpus that cost one
behavioral object its `#[temp(0)] let roll` binding (13 `temp[0]` lines). The lint's
`temp_binding` rule proposes a binding across `has_bit(1)`, but not across
`contains(Expansions::Extras)`. Running the names after the bindings keeps the binding.
That object keeps one of its four bit tests as a number.

### 2.7 Spellings after the behavioral flips

Wave 5D-4 (#898, merged while this change was open) lets behavioral mode prove more
negation flips: `!(x.object_type != 2)` becomes `x.object_type == 2`. `flip_negations` runs
after `lint_spellings`, so the flipped comparison kept a spelling that `prefer_std_sim`
names (`is_person(x)`). On `main`, two behavioral files failed `lint --fix --dry-run` in
`check-corpus` because of it. When a flip changes the text, the ladder now runs
`lint_spellings` again on the flipped build's bytes.

## 3. Tests

Synthetic sources only. No game strings.

- `decompile/tests/wave6b_lift.rs` (13 tests; the last five are the review's regressions, §7):
  - `person_words_and_expansion_bits_are_named`
  - `unnamed_and_nested_person_words_and_raw_blocks_keep_their_numbers`
  - `a_file_with_its_own_expansions_keeps_bit_numbers`
  - `an_option_call_a_condition_tests_takes_is_some_or_is_none`
  - `an_option_call_read_as_a_value_is_left_alone`
  - `a_default_given_first_is_unwrap_or`
  - `an_if_let_else_default_is_unwrap_or_or_else`
  - `a_signature_after_an_attribute_takes_a_tail`
  - `an_object_label_naming_expansions_declares_nothing`
  - `a_parenthesized_padded_bit_is_has_bit_and_its_own_group`
  - `an_option_call_inside_a_tested_calls_arguments_is_not_rewritten_twice`
  - `a_default_that_is_not_a_literal_keeps_its_if_let`
  - `a_return_before_a_dead_nodes_footer_stays_a_return`
- `tests/integration/v3_2_wave6b_lift.rs` (8 tests, lifted from compiled objects; strict and
  behavioral):
  - `a_pass_through_names_the_bindings_it_stages`
  - `bound_temps_follow_scope_and_shadowing`
  - `extern_signatures_keep_their_contexts_beside_temp_parameters`
  - `person_words_and_expansion_bits_lift_by_name`
  - `final_returns_are_tails_in_both_modes`
  - `a_default_then_some_lifts_as_unwrap_or`
  - `an_option_call_tested_lifts_as_is_some_or_is_none`
  - `a_flipped_comparison_takes_its_std_spelling` (§2.7; it fails with the second
    spelling pass turned off)
- Updated expectations: `decompile/tests/emission.rs`
  `calls_and_flag_tests_are_returned_whole`, and `tests/integration/v2_lift_pilot.rs`
  `comparisons_returned_whole_lift_as_return` and
  `lifts_literal_private_calls_and_names_library_calls`. Each strict final `return x;` is
  now the tail `x`.

## 4. Verification

### 4.1 Corpus

The before build is main after #892, from Wave 6A-2's rebased corpus (`v87-6a2`,
`out3-rebased-*`). The after build is this change. Each lifted the 1,191 objects of the full
install, with `--jobs 4`, in behavioral and strict modes.

| Mode | Build | Identical | Equivalent | Inconclusive | Omitted | Different | Proven |
|---|---|---|---|---|---|---|---|
| behavioral | before | 2,781 | 23,425 | 0 | 0 | 0 | 26,206 / 26,206 |
| behavioral | after | 2,781 | 23,425 | 0 | 0 | 0 | **26,206 / 26,206** |
| strict | before | 24,278 | 1,917 | 10 | 1 | 0 | 26,195 / 26,206 |
| strict | after | 24,278 | 1,917 | 10 | 1 | 0 | **26,195 / 26,206** |

- **Per file:** every file's verdict counts are unchanged in both modes (0 of 1,191 files
  differ). No tree was lost.
- **`check-corpus --jobs 4`** on both outputs: 1,191 files each, with 0 check failures,
  0 unformatted files, 0 fmt errors, 0 lint errors and 0 files `lint --fix` would change.
  - Strict warnings are unchanged at 8,399.
  - Behavioral warnings rise from 7,234 to 7,236: one `separate_let_init` in each of two
    files. In both, naming the person words dissolved an `unsafe { }` block. The lint can
    now see a `let` pair that was already there and is assigned on the next lines.

#### After rebasing onto `main` (#896–#898)

Three PRs merged while this change was open: Waves 5D-3, 6C and 5D-4. The rebased build
lifted the full corpus again, and so did plain `main` (`2055cf7eb`) in behavioral mode, as
the before build.

| Mode | Build | Identical | Equivalent | Inconclusive | Omitted | Different | Proven |
|---|---|---|---|---|---|---|---|
| behavioral | `main` | 2,449 | 23,757 | 0 | 0 | 0 | 26,206 / 26,206 |
| behavioral | rebased | 2,449 | 23,757 | 0 | 0 | 0 | **26,206 / 26,206** |
| strict | rebased | 24,278 | 1,917 | 10 | 1 | 0 | **26,195 / 26,206** |

- **Behavioral:** every file's counts match plain `main`'s. The 332 trees that moved from
  identical to equivalent since the first run moved on `main` too, with Wave 5D-4.
- **Strict:** the output is file for file the same as the pre-rebase run.
- **`check-corpus`:** 0 failures in both modes. Strict warnings stay at 8,399, and behavioral
  warnings are 6,979. On plain `main`, 2 behavioral files fail `lint --fix --dry-run`. §2.7
  fixes them.
- **The scorecard below is the pre-rebase comparison**, like for like with `v87-6a2`.
  Against plain `main`, the rebased behavioral text moves the same way:
  - `f(temps)` 1,462 → 1,403;
  - typed calls 639 → 697;
  - `.person[N]` 4,237 → 3,119;
  - `has_bit(` 1,396 → 1,031;
  - `Expansions::` 970 → 1,332;
  - `return Some(..)` 361 → 130;
  - `.unwrap_or` 30, `.is_some()` 102, `.is_none()` 71;
  - `temp[` 15,429 → 15,429;
  - `unsafe` 31,457 → 31,310.

### 4.2 Scorecard

Lines in the lifted text that match each pattern (1,191 files):

| Pattern | Behavioral before | Behavioral after | Strict before | Strict after |
|---|---|---|---|---|
| `f(temps)` (untyped pass-through) | 1,510 | **1,451** | 10,704 | **10,663** |
| `f(temps(..))` (typed) | 644 | **702** | 468 | **509** |
| numeric `.person[N]` | 4,247 | **3,129** | 6,319 | **5,263** |
| `has_bit(` | 1,396 | **1,031** | 1,147 | **845** |
| `Expansions::` | 971 | **1,333** | 894 | **1,194** |
| `return true;` | 11,480 | 11,480 | 25,670 | **15,806** |
| `return false;` | 13,517 | 13,517 | 15,714 | **14,125** |
| `return Some(..)` | 361 | **130** | 144 | **120** |
| `return None;` | 308 | **302** | 172 | 172 |
| `.unwrap_or` | 0 | **30** | 0 | **1** |
| `.is_some()` | 0 | **104** | 0 | **23** |
| `.is_none()` | 0 | **71** | 0 | **86** |
| `temp[` | 15,502 | 15,502 | 24,417 | 24,417 |
| `unsafe` | 31,324 | **31,177** | 38,722 | **38,658** |

- **Behavioral `return true;` / `return false;` do not move.** Behavioral mode already wrote
  tails (Wave 6B-1). The lines that remain are mostly early exits.
- **Strict `return true;` falls by 9,864.** What remains is mostly in bodies the quarantine
  wraps whole in `unsafe { }`, early exits, and returns before a `dead_nodes` footer (§2.4).
- **Remaining numeric `.person[N]`** are on `Actor` contexts and in raw blocks (§2.3).
  `has_bit(` counts the padded `has_bit(Expansions::X)` form too.
- **Remaining untyped `f(temps)`** pass temps that are not all named bindings in scope.
  Strict mode keeps most of its temps as `temp[N]` registers.
- **Strict keeps one `.unwrap_or`.** The other strict candidates did not rebuild the same
  bytes, or were not proposed because the strict text keeps a different shape.
- **`temp[` does not move**, and `unsafe` falls a little because the named words need no
  `unsafe { }`.

### 4.3 Gates

With +1.99.0 and `-j4`:

- `cargo fmt --all --check` passes.
- `clippy --locked -p sims-antics-lift -p sims-antics-lint --all-targets -- -D warnings`
  passes.
- `rustdoc -D warnings` passes for `sims-antics-lift`: the library, the library with
  `--document-private-items`, and `--bins`.
- `cargo test -p sims-antics-lift -p sims-antics-lint`:
  - lift: 98 unit, 7 binary and 1,357 integration tests;
  - lint: 434 tests;
  - 0 failed.
- `check_repository.py --history HEAD`: 0 violations.

## 5. Consequences

- Lifted code names a pass-through's bindings, the new person words and expansion bits,
  and writes tails and `Option` adapters, as v3.2 code is written by hand.
- Numeric `.person[N]` reads remain on `Actor` contexts and in raw blocks. Untyped
  `f(temps)` calls remain where a temp is not a named binding in scope (most strict trees
  keep `temp[N]` registers in `unsafe { }`).

What would reopen this:

- a kept rewrite whose bytes differ from the text it replaced;
- the parser accepting a tail inside `unsafe { }`, which would let strict bodies the
  quarantine wraps whole take tails.

## 6. Follow-ups

- **Lint `temp_binding` across `contains(Expansions::..)`** (`sims-antics-lint`). It should
  bind across a flag test as it does across `has_bit(N)`. The lifter could then name bits
  before the bindings.
- **Lint (1 line):** empty `UNPROPOSED_PERSON_WORDS` / `UNPROPOSED_FLAGS` in
  `sims-antics-lint/src/fields.rs` and flip `the_new_names_are_not_proposed_yet`, now that
  the lift writes the names. Then relift the corpus.
- **`.person` names on `Actor`.** The names do not resolve on `me: &Actor`. Accepting them
  there (`sims-antics`) would let the lifter name the remaining reads.
- **Tails inside `unsafe { }`** (`sims-antics` parser), for strict bodies the quarantine
  wraps whole.
- **A line break between a tail and a `dead_nodes` footer** (`sims-antics` formatter). The
  lifter could then write those tails too.
- **`#[rel_row]` enums** for scripts' own relationship columns 3 and 4 (Wave 6B-2 §2.5, step
  1) are not lifted yet.

## 7. Review

One review round (GPT-6.2 Sol, high effort) found no byte-changing rewrite. Its five
findings are below. Each has a regression test in `decompile/tests/wave6b_lift.rs`.

1. **Nested `Option` tests could panic** (medium). In
   `if !self.outer(sim, true && self.pick(sim))`, where both trees return `Option`, the
   scanner proposed the outer `.is_none()` and an inner `.is_some()` inside its range, and
   the rewrite applicator panicked on the overlap. This was reproduced with the scanner, not
   with a corpus lift. **Fixed:** the scan steps over each call's arguments
   (`an_option_call_inside_a_tested_calls_arguments_is_not_rewritten_twice`).
2. **Non-literal preset defaults spent the build budget** (medium). Four
   `let mut x = sim.motive.hunger; if let Some(v) = ..` candidates, which can never build
   the same bytes, spent all 8 builds before a literal one was tried. **Fixed:** the preset
   form proposes only literal defaults (§2.5). The scan also now reaches a preset in the
   text's last four lines (`a_default_that_is_not_a_literal_keeps_its_if_let`).
3. **A `return` before a `dead_nodes` footer was not made a tail** (low). The fix worked,
   but the formatter then writes `true dead_nodes {`. **Kept as a `return`, on purpose**
   (§2.4), with the formatter change as a follow-up
   (`a_return_before_a_dead_nodes_footer_stays_a_return`).
4. **A string could switch off the expansion names** (low). `const NAME: &str =
   "enum Expansions";` passed the substring check for a declaration. **Fixed:** the check
   reads tokens (`an_object_label_naming_expansions_declares_nothing`).
5. **A parenthesized padded test could sink the whole bits group** (low).
   `expr((world.expansions.has_bit(5)), 0xff)` got `contains`, which the compiler refuses,
   and the shared group lost the valid edits too. **Fixed:** the enclosing `expr(` is found
   by paren depth, and each bit test is its own group
   (`a_parenthesized_padded_bit_is_has_bit_and_its_own_group`).
