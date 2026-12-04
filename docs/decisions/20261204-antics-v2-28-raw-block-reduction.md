# `sims-antics`: Get Direction To as Builtins, and `Distance::from` an Object ID

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - Compiler: the builtins `direction_to(target)` and `direction_from(from, target)`
    (`crates/sims-antics/src/v2/lower/direction.rs`). `Distance::to(..).from(..)` now
    also takes an `i16` word holding an object's ID (`lower_distance_handle`,
    `src/v2/lower/expr.rs`). A `#[temp]` loop counter may be either measure's `from`
    (`counter_only_read`, `src/v2/lower/stmt.rs`).
  - Lifter: Get Direction To is spelled as the builtins (`Translator::direction`,
    `src/v2/decompile/exprs.rs`). It spells an `i16` ID word as its `from`
    (`Translator::measure_from`, `src/v2/decompile/patterns.rs`). So does Get Distance
    To, as `.into(&mut place)` when the next statement stores its value, and as a value in
    behavioral mode only.
  - Lint: `fields` and `definite_init` treat the statement forms like `random` and
    `distance_to`, as builtins that write their `&mut` argument.
  - Tests: `tests/integration/v2_28_direction_builtins.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261203-antics-v2-27-zero-dry-run-fixes.md`](20261203-antics-v2-27-zero-dry-run-fixes.md)
  (v2.27, #752).
- **Not touched:** the verifier, every other crate, `open-pack/` and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Why the v54 lift keeps `raw { }`

In the v54 behavioral lift (`cache/track8/v54/beh`), 564 of the 1,191 objects hold
2,671 `raw { }` blocks, with 2,930 raw statements. A profiling build of the ladder
recorded, for each raw statement, whether its tree had stepped down a rung. The
verdicts were the same as v54's. The raw statements split into two groups:

- **1,767 (60%) sit in 739 trees that stepped down.** These trees dropped the extras
  (1,147 statements), wave 2 (1,509) or wave 3 (1,021) spellings. The idioms that
  `restore_idioms` cannot give back within its build budget stay raw.
- **1,163 (40%) sit in 849 trees that did not step down.** Those nodes have no v2
  spelling at all.

Single-statement blocks show the missing spellings most clearly. In v54 behavioral, the
most common are:

| Single-statement block | Blocks |
| --- | --- |
| Get Direction To, in five operand shapes | 125 |
| `animate(clip: ..)` | 54 |
| `stop_all_sounds(true) pad(..)` | 53 |
| `ui_effect(mode, target: local[N], flags)` | 50 |
| `play_sound(N)` / `play_sound(N, stack_obj)` | 40 / 36 |
| `while !animate(..)` | 34 |
| `notify_idle() pad 0xff` | 31 |
| `get_distance_to(temp[N], from: <i16 word>)` | 31 |
| `set_headline(..)` | 27 |

Most of these are a padded node, which has no v2 form without new syntax, or a node that
stays raw only because its tree stepped down. Get Direction To had no v2 spelling in any
form. It is the largest group, and the lowest-risk one to add. Get Distance To from an
`i16` word is the same kind of measure and needs only a wider type check. This change
adds those two.

## 2. `direction_to` and `direction_from`

Get Direction To stores the direction from one object to the stack object, in eighths
of a turn (0 to 7), into a word it names. Without its `from` operand it measures from
the running object (object data word 11, its own ID).

```rust
temp[0] = direction_to(stack_obj);              // get_direction_to(temp[0]);
let d = direction_from(self.id, stack_obj);     // let d; get_direction_to(d, from: my.id);
direction_from(&mut self.heading, temp[2], o);  // the statement form
if direction_to(o) == 2 { .. }                  // value position: a fresh local first
```

Both are plain function calls with Rust's argument order, `from` before `target`, like
`distance_to(target)`. A user function or tree of the same name takes precedence.
`direction_call` checks `lookup_fn` and `user_callable_named`. The stack-object analysis
(`expr_may_clobber_stack_obj`) applies the same rule, so it does not save and restore
`stack_obj` around a call that reaches the user's tree.

- **Into a word.** `place = direction_to(..);`, `let x[: i16] = direction_to(..);` and
  `direction_to(&mut place, ..);` lower to the one node, storing into the place. This
  holds when the place is a direct `i16` word of the frame or of this object: a local, a
  parameter, a temp, a numbered frame word, or an attribute of `self`. The node stores
  there as an assignment would. Any other place takes the value from a fresh local. That
  includes another object's cells, motives and object data words, which the node writes by
  their own rules. A place whose resolution emits code also takes the value.
- **Value position.** The measure goes to a fresh `let __dir_N;`, and the expression names
  it.
- **The target.** It must be an object handle. A target other than `stack_obj` points the
  stack object at it for the node and puts it back after, as `distance_to` does
  (`save_stack_obj_for_move`). `expr_may_clobber_stack_obj` counts such a call as moving
  the stack object.
- **The `from`.** It is an object handle, or an `i16` word holding an object's ID.
  Arguments are evaluated left to right, so `from` is read first in two cases:
  - it is copied into a local before the target is lowered when the target's code may
    write anything;
  - when the target moves the stack object, which reads the target and may fault, `from`
    is copied before the move unless it is a local or a number. Every other read may fail
    or act: a BCON entry or a numbered word may be missing or out of range, a global or
    another object's word may fault, and reading object data word 25 wakes the object. So
    a missing table faults before a missing slot, and a wake happens before the move, as
    written.

  Without a move, the node reads `from` itself, which is already the written order.
  Global 34 is refused as `from`. When the node names the object by global 34, it stores
  into that global instead of into its destination, and a copy read first can fault where
  the node's own read does not: an Expression reads it before the frame binds its scratch
  pointer. Without a move, the node reads any other global itself.
- **A `#[temp]` loop counter** may be the `from`. The counter check reads a measure's
  `from:` operand as a read (`counter_only_read`), for Get Distance To too.
- **The saved `self`.** A word that held `self` no longer does once a direction is stored
  into it (`forget_saved_self`), so calling a tree after moving `stack_obj` through it is
  refused, as after any other store.
- **Lints.** `fields` and `definite_init` treat `direction_to(&mut x, ..)` and
  `direction_from(&mut x, .., ..)` as writes of `x`, as they treat `random` and
  `distance_to`.

The misuses are refused with a message naming the fix:

- a target that is not an object;
- a `from` that is neither an object nor an `i16`;
- a wrong argument count;
- an `out` that is not a direct `i16` word;
- a `let` typed other than `i16`;
- the `&mut out` form in value position.

## 3. `Distance::from` an object ID

Get Distance To reads its `from` operand as an object ID (the read at 0x453141), so an
`i16` word holding one is as good as a handle:

```rust
temp[0] = Distance::to(stack_obj).from(slot_1).get();  // get_distance_to(temp[0], from: local[1]);
```

`lower_distance_handle` accepts an `i16` (or a lenient engine flags word) for `from`
alone. The target must still be an object, and the error names what each takes. The
stack-relative copy before a move is unchanged.

A `from` whose lowering emits no code leaves the target uncopied. That now includes a frame
word named by number (`local[2]`), as for the direction builtins
(`pure_measure_operand`). Before this change such a `from` was refused as an `i16`, so no
source that built before builds differently.

## 4. The lift

`prim_stmt` spells Get Direction To as `place = direction_to(target)` or
`place = direction_from(from, target)` when all of these hold:

- the destination is an attribute, a parameter, a frame word, or a temp below 8;
- wave 3 is on;
- the object defines no tree named like a builtin;
- the flags and the `from` operand agree (no `from` with flags 0, a `from` with flags 1).

The target is `stack_obj`, so the node never moves the stack object in the lift. Inside a
`for` loop over the stack object the node stays raw. There `stack_obj` names the loop's
cursor, and a call on the cursor binding is lowered as a move, so it would not build the
same bytes.

`measure_from` spells a `from`. It tries the object handles
`distance_handle` already knew (`self.id`, `sim`, `me.id`, `stack_obj`, the container
and the slots) first. It then accepts an `i16` word of the frame or of this object:

- an attribute;
- an object data word;
- a temp;
- a parameter;
- a frame word.

A global `from` stays raw. The compiler reads any global but 34 in place when the target
does not move the stack object (the lift's target is always `stack_obj`, so it never
moves), but an engine global's spelling may be typed (an enum or a flags word), and a candidate that
fails to build costs its tree a ladder step.

Get Direction To uses `measure_from` in both modes, since it stores straight into its
word. Get Distance To keeps its old spellings for a handle. For an `i16` word it differs,
because of how the value reaches its place:

- `place = Distance::to(..).get()` goes through `let tmp = temp[N];`. Lowering keeps that
  copy in a frame word of its own where it cannot fold it away. Two cases show this: a tree
  whose locals are declared by slot, and a tree that uses every local it declares (the
  build then fails: "declares 4 locals but requires at least 5"). Both hold for a handle
  `from` too.
- `Distance::to(..).from(word).into(&mut place);` measures and stores `temp[N]` into the
  place, exactly as the node and the next statement do. When the next statement stores
  the temp into a place the lift can spell, other than that temp, the lift writes this
  form, in both modes.
- When the next statement stores the temp into a place the lift cannot spell yet (a frame
  word, before the lift reads frame words in place), the node stays raw. The value form's
  copy would need a frame word the tree may not have. A failed build at that stage costs
  the tree every frame word it reads by number.
- Otherwise the value form, `temp[N] = Distance::to(..).from(word).get();`, is written in
  behavioral mode only. Behavioral mode does not compare frame storage. Strict mode does,
  so there the copy rarely builds the same bytes.

Each rule comes from a regression in a trial relift:

- In the first strict relift with the wider `from`, the value form built the same bytes in
  only 1 file. In 3 files it failed, and each of those trees stepped down a rung. The
  strict restore budget (`RESTORE_BUILDS`, 24 builds) did not win back what the step
  cost, so each file gained 3 `raw { }` blocks.
- In the behavioral relift, 2 objects gained 3 raw statements each, through the frame-word
  stage described above.

Each spelling is a candidate like any other. A tree keeps it only where its build is
proven, and the ladder steps down as before where it is not. A tree whose spelling did
not verify has the node raw again, as in v54.

## 5. Results: v55 relift (1,191 objects, `cache/track8/v55`)

Both passes come from `sims-antics-c.bin` (`run3.sh`). They are compared with the v54
lifts (`cache/track8/v54/{beh,strict}`). The builds after each review round's fixes
(`sims-antics-d.bin`, `run4.sh`; the final `sims-antics-e.bin`, `run5.sh`) write the same
files byte for byte (`v55/beh_d`, `v55/strict_d`, `v55/beh_e`, `v55/strict_e`) with the
same verdict lines. The trial relifts behind §4's rules
are kept in `v55/old_ab` and `v55/strict_a`.

| | Behavioral v54 | Behavioral v55 | Strict v54 | Strict v55 |
| --- | --- | --- | --- | --- |
| objects lifted | 1191/1191 | 1191/1191 | 1191/1191 | 1191/1191 |
| identical / equivalent / inconclusive / omitted | 1153 / 6393 / 18659 / 1 | same | 4807 / 2739 / 18659 / 1 | same |
| different | 0 | 0 | 0 | 0 |
| objects whose verdict counts changed | | 0 | | 0 |
| objects whose raw-statement count went down / up | | 94 / 0 | | 60 / 0 |
| files gaining `raw { }` | | 0 | | 0 |
| files with `raw { }` | 564 | 547 | 799 | 798 |
| `raw { }` blocks | 2671 | 2516 | 12896 | 12792 |
| raw statements (lift report) | 2930 | 2769 | 16210 | 16082 |
| raw `get_direction_to` | 149 | 17 | 157 | 63 |
| raw `get_distance_to` | 83 | 64 | 293 | 291 |
| `direction_to` / `direction_from` calls | | 32 / 101 | | 28 / 66 |
| `Distance::from` an `i16` word (as `.into`) | | 25 (2) | | 2 (2) |
| `fmt --check` and `check` | 1191 | 1191 | 1191 | 1191 |
| gated lint findings | 0 | 0 | 0 | 0 |
| `lint --fix --dry-run` fixes | 0 | 0 | 0 | 0 |

The verdict counts are compared per object. The objects whose verdict line changed differ
only in their raw-statement count, and every one went down.

The raw Get Direction To nodes that remain sit inside larger raw regions forced by other
causes. Examples: a `has_function` test against a number other than 0, or a tree that
stepped down a rung. A few have a global `from` (§4). In strict mode, more of the trees
that hold the node step down for other reasons.

The open pack builds 65/65 files SHA-identical to v54. `check`, `fmt --check`,
`lint --deny-warnings`, `lint --fix --dry-run` (0 fixes), `verify` and `test` (156
passed) all pass with no source change.

## 6. Compatibility

- Bytes: no existing source builds differently. The builtins are new names, and a user
  function or tree of the same name still wins. `Distance::from` accepts more than it
  did and builds what it built before for every source that compiled. The open pack
  builds 65/65 files SHA-identical to v54 (`cache/track8/v54/pack.sha`).
- A lifted file that uses the new spellings needs this compiler.
- `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12) are unchanged.

## 7. Later

- **Padded nodes.** `stop_all_sounds(true) pad(..)`, `notify_idle() pad 0xff` and their
  kind (about 90 single-statement blocks) need a v2 form for a node's padding bytes.
- **The restore budget.** 60% of raw statements sit in trees that stepped down a rung.
  Giving `restore_idioms` a larger or smarter budget for trees with few unproven
  statements is the largest remaining lever.
- **`direction_from` then a store.** `temp[0] = direction_from(..); x = temp[0];` could be
  `x = direction_from(..);` with `distance_to`'s adjacent-store fold.
- **A global `from`.** The lift could spell a global other than 34 as `from` where its
  spelling is an `i16`. The compiler already reads it in place when the target stays put.
- **`if !call ..` across contexts** and `set_to_next(N, guid, dest: stack_obj)` (22 single
  blocks each) need their context checks reworked.
