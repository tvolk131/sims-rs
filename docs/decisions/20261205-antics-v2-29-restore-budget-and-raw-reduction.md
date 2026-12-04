# `sims-antics`: A Restore Budget Every Object Finishes, and Three More Node Spellings

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - Lifter only. No compiler, lint or verifier change.
  - `RESTORE_BUILDS_BEHAVIORAL` goes from 64 to 512 builds
    (`crates/sims-antics/src/v2/decompile/restore.rs`). The strict budget
    (`RESTORE_BUILDS`, 24) is unchanged.
  - A Test Object Type node both of whose exits go on is spelled
    `let _ = x.is_type(guid);` (`Translator::simple`, `src/v2/decompile/patterns.rs`).
  - An Animate Sim node both of whose exits go on is spelled as the `Anim` builder's
    statement, `Anim::new(clip)..step();` (`Translator::prim_stmt`,
    `src/v2/decompile/exprs.rs`).
  - A Relationship node is spelled with an object's `i16` word as its value, not only a
    local, a temp or a parameter (`src/v2/decompile/builtin_calls.rs`). A statement's
    animation step counts its event local for the named-locals declaration
    (`builtin_local`, `src/v2/decompile/builtins.rs`).
  - Tests: `tests/integration/v2_29_raw_reduction.rs`.
- **Track:** Track 8 `.antics` v2 language, lints and lifter.
- **Builds on:**
  [`20261204-antics-v2-28-raw-block-reduction.md`](20261204-antics-v2-28-raw-block-reduction.md)
  (v2.28, #763).
- **Not touched:** the compiler, the lints, the verifier, every other crate, `open-pack/`
  and `docs/roadmap.md`.

Every source, name, GUID and string in the tests and in this document is synthetic.

## 1. Profile of the v55 behavioral raw

v2.28 (§7) named the restore budget as the largest remaining lever: 60% of raw statements
sat in trees that had stepped down a rung of the lift ladder. A ladder step drops a group
of spellings (wave 3, wave 2, the extras or the temps) from a whole tree. `restore_idioms`
then gives the dropped statements back by halving, keeping a give-back only when the tree's
check does not get worse (identical over proven over unproven) and its raw count does not
grow.

A profiling build recorded each object's restore: builds used, statements still untried
when the builds ran out, and, for each single statement it gave up on, the reason. Its
verdicts and output were the same as v55's.

**The budget runs out.** At v55's 64 builds, 413 objects run a restore, and 9 of them ran
out with 387 statements untried. The most builds any object needs to finish is 310. At
512, none runs out. Summed over objects, restore takes 86 s of CPU at 64 builds and 119 s
at 512. The slowest object's restore goes from 6.4 s to 7.9 s.

**Why a single statement is refused.** With the budget unlimited, restore gives up on 948
single statements:

| Reason | Statements |
| --- | --- |
| it builds, but the tree's check drops from proven to unproven | 720 |
| the raw count grows (the spelling takes a neighbour raw with it) | 116 |
| no build reason recorded | 83 |
| `.is_type` on a value that is not a handle | 14 |
| a parameter read outside the tree's declared arguments | 8 |
| a `push_interaction` slot | 5 |
| the stack object moved | 2 |

The 720 are the bulk. The spelled statement builds and lowers to the same node, but the
verifier can no longer prove the tree as a whole. Giving those back would trade a
verdict for a spelling, which the bar forbids. Even with an unlimited budget, trees that
stepped down still hold raw statements for these reasons.

**Trees that did not step down.** The largest single-node causes in v55 behavioral:

| Single-node cause | Statements |
| --- | --- |
| `call` of a tree in another context (temps / args forms) | 150 / 73 |
| `test_object_type(..)` with both exits going on | about 100 |
| `ui_effect(mode, target, flags)` | 58 |
| `relationship(..)` with a value other than a local, temp or parameter | about 60 |
| `animate(..)` with both exits going on | 55 |
| `op N` (an opcode with no decoded form) | 47 |
| `set_headline(..)` | 26 |

The compiler refuses the cross-context `call` by design: a tree that runs in the
Sim-on-object context can be called only from interactions or other Sim trees. A node with
no v2 spelling (`ui_effect`, `op N`) needs new syntax. The type test, the relationship and
the animation step already have v2 spellings for their other shapes, so this change adds
those three.

## 2. The restore budget

Behavioral mode keeps most of each tree, so its restores are long but cheap.
`RESTORE_BUILDS_BEHAVIORAL` is 512. No object in the corpus needs more than 310, so every
restore now finishes. Strict mode keeps its 24 builds. Its trees fail on frame storage,
so a longer restore there buys far less per build.

Alone, the larger budget gives back 219 raw statements in 8 objects (2,769 → 2,550), and no
object gets worse.

## 3. Three node spellings

Each spelling is written only from wave 3 on. A tree that steps down past wave 3 has the
node raw again, as in v55. Each spelling is also a candidate like any other. A tree keeps
it only where its build is proven, and the ladder steps down as before where it is not.

- **A discarded type test.** A Test Object Type node whose true and false exits both go to
  the next node is `let _ = stack_obj.is_type(0x7E29_0002);`. Lowering already builds that
  statement as the one node with both exits going on. `.is_type` takes an object handle,
  so the node's object must be one: the stack object, the running object's ID word
  (`self.id`, `me.id`), a Sim's container word (`sim.container`), or a slot from 0 to 255.
  A temp, an attribute or a frame word is an `i16`, and the node stays raw. So does a slot
  inside a `for` loop over the stack object, which lowering reads through a copy of the
  cursor with extra nodes.
- **A discarded animation step.** An Animate Sim node whose exits both go on is the
  builder's statement: `Anim::new(5).step();`, `Anim::new(0).flags(16).step();`, or with
  an event local (flag 0x20), `Anim::new(6).flags(16).step(&mut slot_1);`. The lift
  already spelled the builder in conditions (`while !Anim::new(..).step()`). The statement
  form lowers to the same node. Two details keep it exact:
  - Without flag 0x20, `.step()` builds the node's local byte as 0. Animate ignores the
    byte then, but a caller can read the node's operands, so a node with another byte there
    stays raw.
  - The event local needs a name. `builtin_local` counted it only for a step in an `if` or
    a `while`. It now counts a statement's step too, from wave 3 on. Otherwise a step whose
    event local nothing else names stayed raw.
- **A relationship with an object's word.** The Relationship node reads (flag 4) or writes
  its value. v55 spelled it only with a local, a temp, a parameter, or with flag 4 a
  literal. It now also takes an attribute, an object data word, a motive or a person word,
  of the running object or of the stack object. With flag 4 it also takes a value the node
  only reads: a global (`world.day` is `global[1]`, an `i16`), a constant, a job field or a
  neighborhood data word. Lowering reads or writes these words through the node's own
  operand, as the original does. Some nodes stay raw:
  - a node with a slot or a Sim's container word, which name an object, not an `i16`;
  - a node that writes a global, or names a frame word by number;
  - a node inside a `for` loop over the stack object. There a cell is spelled through the
    cursor binding, and lowering would restore the incoming `stack_obj` before the node,
    which then targets another object. A
  trial relift showed why the handles matter: spelling `value: stack_obj` failed to build,
  the tree took another ladder path, and the file gained a raw block.

Each spelling checks every other condition before it calls `wave3()`, so a node it refuses
does not mark its tree as using wave 3 spellings. The relationship checks its direction and
the local it names (`relationship_widens`) before it spells the value.

In the trial builds, with the larger budget, the type test and the relationship took
behavioral raw to 2,362, and the animation step took it to 2,305.

## 4. Results: v56 relift (1,191 objects, `cache/track8/v56`)

Both passes come from `sims-antics-f.bin` (`runf.sh`) and are compared with the v55 lifts (`cache/track8/v55/{beh,strict}`). The trial relifts are kept
beside them:

- `v56/a_beh`, `v56/b_*` and `v56/c_*`: trial builds (`c` also carried the profiling hooks).
- `v56/d_*`: the build before review.
- `v56/e_*`: the first round of review fixes. They kept a relationship read from a global
  or a constant raw, which cost 57 behavioral statements against `d`. `f` gives those back.
- `v56/beh` and `v56/strict`: the final binary, `sims-antics-g.bin` (`rung.sh`), built after
  the second round of review fixes. It writes the same files as `f` byte for byte, with the
  same verdict lines.

Against `d`, `f` differs only by the review's narrowing. One object holds one more raw
statement (an animation step whose local byte `.step()` would not keep), and one holds one
fewer, in each mode.

| | Behavioral v55 | Behavioral v56 | Strict v55 | Strict v56 |
| --- | --- | --- | --- | --- |
| objects lifted | 1191/1191 | 1191/1191 | 1191/1191 | 1191/1191 |
| identical / equivalent / inconclusive / omitted | 1153 / 6393 / 18659 / 1 | same | 4807 / 2739 / 18659 / 1 | same |
| different | 0 | 0 | 0 | 0 |
| objects whose verdict counts changed | | 0 | | 0 |
| objects whose raw-statement count went down / up | | 150 / 0 | | 108 / 0 |
| files gaining `raw { }` | | 0 | | 0 |
| files with `raw { }` | 547 | 494 | 798 | 778 |
| `raw { }` blocks | 2516 | 2135 | 12792 | 12599 |
| raw statements (lift report) | 2769 | 2305 | 16082 | 15881 |
| `let _ = x.is_type(..)` | 12 | 118 | 0 | 93 |
| `Anim::new(..)..step(..);` statements | 0 | 55 | 0 | 34 |
| `Rel::to_me()` / `Rel::from_me()` chains | 1202 | 1264 | 850 | 882 |
| `fmt --check` and `check` | 1191 | 1191 | 1191 | 1191 |
| gated lint findings | 0 | 0 | 0 | 0 |
| `lint --fix --dry-run` fixes | 0 | 0 | 0 | 0 |

The verdict counts are compared per object. The objects whose verdict line changed differ
only in their raw-statement count, and every one went down.

**Lift time.** The behavioral lift takes 1,922 s to 2,052 s of CPU (user) across the `c` to
`g` runs, against 1,994 s for v55's final binary. That is within about 4% either way. The
longer restores of §2 add about 33 s summed over objects (§1), which is less than the
run-to-run spread. The strict lift, with an unchanged budget, takes 1,952 s to 2,003 s.

Wall-clock time on the 12-job runs is noisy on this machine: v55's runs ranged from 3:26 to
6:16 for the same work. On a quiet machine, v56's behavioral pass took 3:40 and its strict
pass 6:18 (the `c` runs). The `d` to `f` runs shared the machine with workspace builds and
took 6:11 to 8:22 (behavioral) and 3:47 to 9:12 (strict).

With the final binary, the open pack builds 65/65 files SHA-identical to v55. `check`, `fmt --check`,
`lint --deny-warnings`, `lint --fix --dry-run` (0 fixes), `verify` and `test` all pass with
no source change.

## 5. Compatibility

- Bytes: the compiler is unchanged, so every source builds as it did. The open pack builds
  65/65 files SHA-identical to v55 (`cache/track8/v55/pack_e.sha`).
- The new spellings use syntax the v55 compiler already accepts.
- `Saved::FORMAT` (18) and `PROTOCOL_VERSION` (12) are unchanged.

## 6. Later

- **Proven to unproven.** 720 single statements build but leave their tree unproven.
  Teaching the verifier the shapes these restores produce would let restore give them back.
- **Cross-context `call`.** 223 statements call a tree in another context. Spelling them
  needs the compiler's context check reworked, not the lift.
- **`ui_effect`.** The node reads a mode, a target word (twice in mode 0, with the global
  34 quirk) and a highlight bit. It needs a v2 form that keeps both reads.
- **`set_headline` and `op N`** need v2 forms.
- **The strict budget.** Strict mode kept 24 builds. A profile of strict restores, like
  §1's, would show whether more builds pay there.
