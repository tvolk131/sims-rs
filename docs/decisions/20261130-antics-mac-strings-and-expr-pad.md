# `.antics`: classic `STR#` tables, the empty dialog table, and `expr(cmp, pad4:)`

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/{ast,parser,lower,compile,encode}.rs` (the `.air` `mac_resource`
    word);
  - `src/v2/{ast,attrs,parser}.rs`, `src/v2/lower/{object,cond,expr,stmt}.rs`,
    `src/v2/mir/{effects,text_reads}.rs`, `src/v2/lint.rs`, `src/v2/decompile.rs`, `src/verify/text.rs`;
  - new `tests/integration/v2_9_mac_strings_expr_pad.rs`.
- **Track:** Track 8 (compiler) and Track 9 (lifter), as one change.
- **Builds on:**
  - [`20261130-antics-indexed-tail-and-label-lint.md`](20261130-antics-indexed-tail-and-label-lint.md):
    its indexed tree still read an unwritten `STR# 300`;
  - [`20261129-antics-v2-7-compiler.md`](20261129-antics-v2-7-compiler.md) Decision 4: the
    deferred `expr(cmp, padN:)` item.

Every source, name and string in the tests is synthetic.

## 1. `#[mac_resource] strings N`

**Problem.** The lifter writes a `STR#` table only when `plain_string_table` accepts it. That
check refuses any chunk without flag 0x10: such a chunk is a classic Mac resource whose header
the original loader byte-swaps, and `sims-vm` does not model that loader. So the lift left the
table out (`// strings 300 is not written`), and every tree that reads it stayed inconclusive
("reads STR# 300"). In the install, 14 objects in each mode have such a table. Among them is
the one indexed tree that #567 left at Equivalent-or-better except for this read.

**Fix: write the bytes back, interpret nothing.** A new attribute, `#[mac_resource]` on a
`strings` table, writes it in the classic layout with chunk flags 0:

- a big-endian count, then one Pascal string per entry;
- the `.air` form is `str N "label" mac_resource { .. }`. `encode_string_table` already
  had the `StringFormat::MacResource` layout, and `encode_iff_with_rsmp` keeps flags 0.

The lifter writes the attribute only when rebuilding the texts in that layout gives back the
chunk's exact bytes, with chunk flags 0, resource-map flags 0, one chunk for the id, and a map
entry naming it. It never does for table 301, which v2 refuses as classic (below); the
compile would fail and the lift would then drop every table. Anything else, such as a stray
trailing byte, is still left out with its comment.

The rebuilt file therefore has the same bytes and flags as the original. `StringTexts`
compares a non-plain table by `(flags, data)`, so the check needs no claim about what the
loader does with them. `sims-vm` gains no semantics for this layout.

**One loader quirk the verifier now covers.** The loader turns bytes 0xa1 into `o` and 0xd5
into `'` in length-prefixed strings (0x4700f5). That is not ported. So a text spelled
`$L\xa1cal:0` reads local 0 when the game formats it, and the behavioral verifier, which
looks for such tokens to know which locals a string reads, missed it. Now that such tables
are written and their readers proven, `verify/text.rs` also reads each text with those two
bytes changed. Reading more ways only finds more locals, so this cannot make a proof
unsound.

The compiler reads them the same way. Its fact about which frame words an object's text may
read (`mir::strings_read`, which decides whether a tree must keep a word a sibling's text
shows) reads each source text also with `¡` as `o` and `Õ` as `'`. A `$Me` right after `¡`
leaves the fact unknown, as after a letter. Without this, `"$L¡cal:0"` in a classic table
let the compiler drop a word the game then shows.

**Refused:**
- **on table 301.** Dialogs add their texts to 301, so it is always the plain layout.
- **on an empty table.** A classic table's count would read as a format word.
- **with arguments, given twice, or on anything but a `strings` table.**
- **an entry over 255 bytes.** It does not fit a Pascal string ("exceeds 255 bytes").
- **more than 32,767 entries** (`.air` encoder). The loader reads the count signed, so the
  table would read as empty.

## 2. An empty declared `strings 301` is written

v2 dropped a declared `strings 301` when no dialog added text to it. The original files hold
it anyway: `fd ff 00 00`, which is format -3, count 0, flag 0x10. A declared 301 is now always
written, with its label and entries. An undeclared 301 still is not.

This is the one change to what existing sources build. The byte sweep below shows it: 14 of
2,382 lifts (7 objects in each mode) declare an empty 301, and each now gains exactly that
`str 301 .. { }` table in its `.air`.

## 3. `expr(a <op> b, pad4: 0xNN)`

**Problem.** Byte 4 of an Expression's operand is the one byte the VM never reads
(`canonicalize_primitive_operands`). `.air` already spells it (`expr(..) pad 0xNN`), but v2
had no form for a padded comparison. The lifter wrote the plain comparison whenever the rest of
the node allowed it. In strict mode the rebuilt node then lost its pad, failed the byte check,
and fell back to raw. In behavioral mode it built a slightly different node, which the
verifier then had to prove equivalent.

**Fix.** A builtin `expr` that wraps one comparison and its pad. It lowers to the plain
comparison's node with byte 4 replaced, and nothing else changes:
- it works in every condition position: `if`, `while`, `!expr(..)`, `return`, and as an `&&`
  or `||` operand;
- in a value position (`let b = expr(..)`) it goes through the same bool store as any other
  condition. `!expr(a > b, ..)` there flips the operator to `a <= b`, as `!(a > b)` does. In
  a condition both keep the operator and swap the exits;
- `while expr(..) cancel_on_abort` tests it before the priority check, as it does a plain
  comparison;
- as a statement (`expr(..);` or `let _ = expr(..);`) it is the node alone, both exits on to
  the next statement, as `if expr(..) {}`;
- the comparison operators are `==`, `!=`, `<`, `<=`, `>`, `>=` and `flag_test`.

**Refused:**
- **no `pad4:`.** That is the comparison itself, so write it without `expr`.
- **`pad5:`–`pad7:` or `pad0:`–`pad3:`.** The other operand bytes are read.
- **`pad4: 0`.** The plain comparison already has 0 there.
- **a value over 255, or `pad4:` given twice.**
- **anything but one comparison of two plain operands.** That excludes two positional
  arguments, `&&` inside, and a non-comparison. An operand is plain when lowering it writes
  no node before the comparison (`local[0]` and `job_field(3)` are). A side that needs its own
  nodes goes in a `let` first.

A helper or tree named `expr` shadows the builtin, as for `create_object`. It then lowers as
any helper does.

**Optimizer.** Passes that read `.air` condition text took any `name(` in it as a call. The
`expr(..) pad(..)` spelling is an Expression, so it now counts as the comparison it is, and
the padded node builds the plain node's tree around it:
- a dead store before an `if` or `while` is dropped only when the condition reads no last
  result; a padded comparison of plain operands reads none;
- the stack-object and temp checks (`may_read_stack_obj`, `may_write_stack_obj`,
  `may_write_temp`, the option alias's `read_ok`, `value_operands_only`) no longer take
  `expr` or `pad` as a callee (`mir::callees`). What `expr(..)` wraps is still read, so a
  `scope(..)` operand or a writing operator (`expr(stack_obj := 3)`) counts as before.

**Lint.** `expr` never yields, so a `loop` whose only calls are `expr` still gets the
no-yield lint. Its result is a `bool`, so a bare `expr(..);` gets `dropped_bool_call`, and
`let _ = expr(..);` says the drop is meant.

**Lifter.** The unwrap rule changes in one place. The lifter writes the padded form, keeping
the pad, when all of the following hold. Otherwise it unwraps as before.
- the node is a padded Expression;
- the plain spelling is one top-level comparison: three parts, not negated;
- the pad is byte 4 alone and is not zero;
- the lift keeps pads: always in strict mode, and in behavioral mode for `keep_pads` and
  settled trees;
- PR I-4 spellings are on.

## Measurements

**Byte identity.** All 2,382 v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) were
rebuilt with this change and with `main` (`6d9bb08c6`):
- 2,368 build the same bytes;
- the other 14 differ only by the empty table 301 of section 2;
- the open pack builds the same bytes.

**Targeted relift.** Each lift was rerun with both binaries. A lift was in the set when it had
a padded comparison, a `strings N is not written` comment, or an empty table 301. That gave 27
behavioral and 202 strict lifts.

| mode | build | identical | equivalent | inconclusive | different | raw statements | raw trees |
|---|---|---|---|---|---|---|---|
| behavioral | `main` | 56 | 200 | 741 | 0 | 158 | 1 |
| behavioral | this | 57 | 201 | 739 | 0 | 157 | 1 |
| strict | `main` | 1,256 | 626 | 4,785 | 0 | 7,046 | 258 |
| strict | this | 1,259 | 625 | 4,783 | 0 | 5,985 | 258 |

In strict mode, 120 of the 129 changed lifts lose raw statements, mostly
`raw { if expr(..) pad 0xff { .. } }` blocks that are now plain `if expr(.., pad4: 0xff)`.
The indexed-tree object proves 2 more trees (0 → 2 identical), with the same raw count. The
other 8 gain 4–6 each (+37); see Residuals.

**Behavioral changes:**
- The object with the indexed tree now writes `#[mac_resource] strings 300`, and its trees
  that read the table are proven.
- In another object, a padded `flag_test` that was a whole `raw { if .. }` statement now
  lifts as `return !expr(stack_obj.flags flag_test ObjectFlags::InUse, pad4: 0xff);`.

**The "six top-level comparisons" of Decision 4.** These are three variants of one object,
two comparisons each. Each comparison sits inside a `raw` block that is raw for a different
reason (`dialog(kind: 6 ..)`), so it does not reach the condition writer. They gain nothing
until that dialog kind is spelled. In strict mode, the lifter's padded comparisons outside
such blocks now keep their pad.

## Residuals

- **Eight strict lifts gain raw statements (+37 in total).** They are 2 shared trees, each
  copied into 4 objects: a "pick up from the floor" tree and a "food entry test" tree. Each
  callee is now proven in round 0, so it keeps `context = inherit`. On `main` it was proven
  only after its own ladder had dropped that header. Its caller in the same object is
  unproven for three more rounds (traced: proven in round 8, not round 5). In those rounds
  its own ladder reaches `drop_wave3`, which writes the tree's PR I-4 spellings raw.
  `restore_idioms` does not give them back: in strict mode each statement it restores makes
  the tree worse, even with 200 builds instead of 24. Making the ladder ask a callee's
  header before a caller's spellings is a lifter change of its own.

- **`Main` vs `main`.** One tree in the indexed-tree object stays inconclusive because the
  rebuilt tree is labelled `"Main"`, not `"main"`, which Run Tree By Name may see. That is a
  separate lifter issue (tree labels), not a string-table one.
- **`dialog(kind: 6 ..)`.** It keeps the clothing-rack comparisons above inside `raw`.
- **Lint, two blind spots, advisory only.**
  - Its own text-token analysis does not map `¡` and `Õ`, so a lint about a text's locals
    may miss one. The compiler and the verifier do map them.
  - A helper named `expr` in another object of the same source hides the builtin from the
    lint's call checks there. That was already so for every builtin name.
- **Loader semantics.** `sims-vm` still reports classic tables as unported strings. This
  change only reproduces their bytes, so a tree that *displays* a classic table's text is
  still checked by its bytes alone.
