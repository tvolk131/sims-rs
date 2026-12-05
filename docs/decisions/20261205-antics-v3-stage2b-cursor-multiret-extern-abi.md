# `sims-antics`: `.antics` v3.0 Stage 2B: Cursor Handles, Multi-Value Returns, Typed `extern` ABIs and Expression `unsafe`

*Decided 2026-12-05.*

- **Status:** Accepted
- **Scope:**
  - The compiler-managed cursor (D1, D2):
    - cursor handles `let o: Object = E;` and `#[stack_obj] o: Object` parameters, which
      are desugared to the cursor before lowering (`src/v2/cursor.rs`, new; `parser.rs`:
      `parse_v2_for_lowering`; `ast.rs`: `AbiParamSlot::StackObj`; `attrs.rs`;
      `parser/decls.rs`; `loader.rs`; `lower/{ast_facts,callable,trees,mod}.rs`;
      `zero_temp/call_args.rs`);
    - incremental trials of files with handles (`lower/incremental{,/build,/trial}.rs`);
    - the lift's own rule `cursor_handle` (`lint/cursor_handle.rs`, new;
      `lint.rs`, `lint/{entry,linter,ast_walk,fixes}.rs`), `Model::cursor_handles`
      (`decompile/{polish,ladder}.rs`) and `sims-antics lint --fix --cursor-handles`
      (`src/bin/sims-antics/{commands,args}.rs`).
  - Object-wide `#[stack_obj]` promotion in the lift (D5), in the same rule.
  - Multi-value returns (D3): `#[ret(temp = [a, b])] -> Option<(T, U)>` and tuple bindings
    (`ast.rs`, `attrs.rs`, `parser/{decls,stmts,branches}.rs`, `lower/stmt/option.rs`,
    `lower/callable.rs`, the lints that read bindings).
  - Typed `extern mod` ABIs with contexts (D4): `src/v2/decompile/library_contexts.rs`
    (new), `lower/{capabilities,env,callable}.rs`, `lower/incremental/trial.rs`.
  - Expression-level `unsafe { expr }` (D6): `ast.rs` (`V2Expr::Unsafe`), `parser{,/exprs}.rs`,
    `fmt.rs`, `lint/{quarantine,walk,entry}.rs`, `specialize.rs`.
  - Tests: new `tests/integration/v3_stage2b_{cursor_handles,multi_return,extern_contexts,unsafe_expr}.rs`
    (19 + 11 + 7 + 9 tests).
- **Track:** Track 8 `.antics` language, lints and lifter.
- **Builds on:**
  [`20261205-antics-v3-stage2-allocators-temp-promotion-and-raw-quarantine.md`](20261205-antics-v3-stage2-allocators-temp-promotion-and-raw-quarantine.md)
  (Stage 2, whose §4 designed these features). It keeps the #817 §1 rule: each surface
  cleanup lives once, as a byte-checked `--fix` lint in `v2/lint`, which the lifter applies.
- **Not touched:**
  - the verifier's soundness and strictness;
  - every other crate, `docs/roadmap.md` and `open-pack/`.

Stage 2B is non-breaking. Every addition is a new spelling that builds bytes a v2.37,
Stage 1 or Stage 2 spelling already builds, and every existing source builds as before. The
strict lift's output is byte-identical to v66's. Every source, name, GUID and string in the
tests and in this document is synthetic.

## 1. Cursor handles (D1)

**The machine.** Each SimAntics frame has its own stack object, `stack_obj` in `.antics`.
A call pushes a frame that starts with the caller's cursor, and returning drops the
callee's frame: the caller's cursor is never written back. So:

- a call of a tree (private, semi-global or global) never moves the caller's cursor;
- a callee is entered with the caller's cursor, which it may read as an implicit
  argument;
- a tree cannot return an object in the cursor (§2).

What moves the cursor inside one frame: an assignment `stack_obj = E;`, a `&mut stack_obj`
destination (`SetToNext..step(&mut stack_obj)`, `find_top_section(..)`), an object loop,
a builtin that moves it without naming it (`CreateObject..spawn_into_stack()`,
`SetToNext` on the cursor, `find_best_object`, `find_best_interaction`,
`make_new_character`), a raw block that may write it, and an inline `fn` (lowered in
place) that does any of these.

**Handles.** A handle names the object the cursor holds:

```rust
#[bhav(id = 4310)]
fn tidy(&mut self) -> bool {
    let shelf: Object = self.slot[0];
    shelf.attr[1] = 2;
    if shelf.attr[2] == 3 {
        self.dust = shelf.attr[4];
    }
    true
}
```

- `let o: Object = E;` (no `#[slot]`, no tuple) puts `E` in the cursor; `let o: Object =
  stack_obj;` names what is already there and emits nothing.
- A handle is immutable (no assignment, no `&mut o`) and is not bound again in its scope
  by anything but another handle, which shadows it.
- A raw block may not name a handle; a statement may not both use a handle and move the
  cursor, except a last use of the form `stack_obj = <expr reading o>;`, which reads before
  it moves.
- A `defer` block may not name a handle bound outside it (it runs as its block ends, after
  the cursor may have moved). No raw block that defines a jump label may stand between a
  handle's binding and its last use (a jump to the label would skip the binding or a save,
  or come back after the cursor moved), and no raw block at all may stand between a save
  the compiler inserts and the use it serves (raw code may write any frame local,
  including the one holding the save).

**Desugaring.** `cursor::desugar_file` runs on the lowering parse
(`parse_v2_for_lowering`), after expression `unsafe` is erased; `fmt` and the lints see
the handles. Nested statement lists go first, then a list's handles from last to first:

1. the handle's `let` becomes `stack_obj = E;` (or goes, for `= stack_obj`);
2. each use of the handle up to its last becomes `stack_obj`;
3. where a statement between two uses moves the cursor, the compiler saves the cursor in a
   fresh local before the first move after a use (`let __cursor_o_N = stack_obj;`, a name
   the body does not use) and restores it before the next use (`stack_obj = __cursor_o_N;`).

What moves the cursor: an assignment to `stack_obj`, a `&mut stack_obj` destination, an
object loop, a builtin that moves it implicitly (a `SetToNext` step, a spawn into the
cursor, a best-object search), a raw block that may write it, a call of an inline helper
of the file that does any of these (a `let o: Object` in its body, or a parameter default
an omitted argument evaluates, included), another handle's binding, and a use of a
handle bound earlier (in this list or an enclosing one), which the compiler puts back in
the cursor when it rewrites that handle. Handles may be bound in any statement list,
including the diverging branches of a `let` initializer; a closure body takes none.

This is "the compiler owns the word": it saves and restores the cursor around the moves
it can see, and only those. A call is not one (Stage 2 §4 planned saves around calls;
the frame model makes them unnecessary). Because the desugared tree is a cursor spelling
that already builds, a handle program builds exactly those bytes; a handle whose uses all
come before the next move costs nothing at all.

**Limit.** Moving inline helpers are found within the file (`CursorParams::moving_fns`,
to a fixed point). An inline `fn` declared in another module is not looked through, so a
handle used across a call of one is not saved around it. No lift writes such a call (the
lift inlines nothing across modules), and a hand-written one should name the cursor
explicitly; Stage 3 can carry the fact in the module's signature.

## 2. `#[stack_obj]` parameters; no cursor returns (D2)

```rust
#[bhav(id = 4311)]
fn polish(&mut self, n: i16, #[stack_obj] o: Object) {
    o.attr[1] = n;
}

#[bhav(id = 4312)]
fn run(&mut self) -> bool {
    let rag: Object = self.slot[1];
    self.polish(5, rag);
    true
}
```

- The parameter names the cursor the tree is entered with. It takes no argument word: the
  desugar drops it (and inserts `let o: Object = stack_obj;` at the body's start), so the
  tree's `args` count and frame are as before.
- At most one per tree or `extern mod` fn, written exactly `#[stack_obj] o: Object`.
- Every in-file call passes the cursor in its place: a handle, a `#[stack_obj]` parameter
  or `stack_obj` itself, in any call spelling the lowerer takes for a tree (`self.f(..)`,
  `f(..)`, `Self::f(..)`, and in a Sim tree `o.f(sim, ..)` on the cursor). A call that
  passes fewer arguments than the signature is refused. Signatures are per object (an
  object's trees and its template's, its `extern mod`s, the file's top-level `extern
  mod`s); a top-level helper resolves a name every object declares alike, and keeps the
  arguments of a name two objects declare differently. Anything else is an error ("a '#[stack_obj]' argument is the
  object the cursor holds"), since the callee gets the caller's cursor whatever the
  argument says. The desugar drops the argument. Calls from outside the file (by number,
  from other objects, from the engine) are unaffected.
- A Sim tree's `self.f(sim, ..)` after the cursor moved enters `f` with the tree's own
  object (the lowerer switches the cursor to the saved `self` for the call), not the
  caller's cursor, so it is refused when `f` takes a `#[stack_obj]` parameter: call it on
  the cursor, `o.f(sim, o)`.
- `#[ret(stack_obj)]` is rejected: the returning frame's stack object goes with the frame,
  so a tree returns an object the way it returns any word, `#[ret(temp = N)] -> ObjectId`.

**Incremental trials.** The incremental base records the file's `#[stack_obj]` signatures.
A trial whose count of them changes, or whose changed tree or `extern mod` slice names one,
falls back to the full build; otherwise each dirty tree is desugared with the base's
signatures.

## 3. The lift: `cursor_handle` and object-wide promotion (D1, D5)

`cursor_handle` is the behavioral lift's own rule (like `quarantine_raw_registers`): it is
proposed only in its mode, every proposal is kept only where the object builds the same
bytes, and strict output keeps the cursor spelling. It runs just before the quarantine.
The rule cuts each tree and hook body into stretches that nothing in moves the cursor, and
names each stretch's reads (with the reads of the value of the move that ends it) after
what put the object there:

- `stack_obj = E;` becomes `let obj: Object = E;` (chained runs, where one run's ending
  move starts the next, are one proposal);
- a handle the source binds names the reads its stretch still spells `stack_obj`;
- a move that names nothing (a step, a spawn, the start of a moving loop's body) gets
  `let obj: Object = stack_obj;` before its first read, where that replaces at least two
  reads.

No stretch's reads cross a move, so no rewrite needs a save: each one is byte-identical by
construction, and the build check confirms it. `Identical` stays `Identical`, and every
other verdict is unchanged because the bytes are.

**Object-wide promotion (D5).** A tree whose first stretch reads the object it is entered
with gets `#[stack_obj] obj: Object` as its last parameter, its entry reads renamed, and
every in-file call of it passes the caller's handle (or `stack_obj` where the caller's
stretch is named in the next pass, which renames it). A caller whose cursor at the call is
in a stretch nothing names would spell `stack_obj` at the call, so the parameter is written
when no such caller exists, or one does and the tree reads its entry object at least
twice (the cost of `let obj: Object = stack_obj;`); otherwise the tree names the object
with a handle of the cursor. The pass runs up to three times, so a caller's
`stack_obj` argument is renamed once its stretch has its handle. Promotion is one proposal
(the parameter, the entry reads and every call), kept only where the object builds the
same bytes.

**The handle name** is `obj` (or `obj_N` where the file already spells `obj`), shared by
every handle of the file; each shadows the one before.

**`lint --fix --cursor-handles`.** The same rule (one implementation) is available to
hand-written sources: after the ordinary fixes, `--cursor-handles` applies `cursor_handle`'s
proposals, each kept where every file builds the same bytes. A behavioral lift's file needs
none (the lift has applied them).

## 4. Multi-value returns (D3)

Stage 2 §4 decided the form; Stage 2B ships it:

```rust
#[bhav(id = 4313)]
#[ret(temp = [2, 5])]
fn span_of(&self, x: i16) -> Option<(i16, i16)> {
    if x < 0 {
        return None;
    }
    Some((x, 15))
}
```

- `#[ret(temp = [a, b, ..])]` with `-> Option<(T, U, ..)>`: `Some((..))` writes each
  temp and exits true; `None` exits false, leaving the temps as they were.
- Callers bind the tuple: `let (a, b) = self.span_of(3)?;`, `let Some((a, b)) = .. else { .. };`
  and `if let Some((a, b)) = .. { .. }`. The bound names are locals read from the temps
  after the call, as for the one-temp form.
- Shape errors are reported: 2 to 8 distinct temps in `0..=7`, the tuple's arity against
  them and against each `Some((..))`, a multi-return call bound without a tuple (or a tuple
  bound from anything else), duplicate bindings.
- The behavioral lift adopts a tuple where a tree's verified true exit writes temps that
  its callers read right after a successful call, kept where the object builds the same
  bytes. On the 1,191-object relift no tree qualifies (0 tuples written): the
  lifted trees that return two words return them to callers that read only one, or not
  right after the call. The form is there for hand-written code and the Stage 3
  interprocedural pass.

## 5. Typed `extern mod` ABIs with contexts (D4)

An `extern mod` fn declares contexts like a tree:

```rust
extern mod library {
    #[id(3000)]
    fn chime(me: &mut Actor, lot: &Lot) -> bool;
}
```

- The contexts take no frame slots, so the call builds the bytes the untyped declaration
  builds.
- A call needs the contexts the declaration names in the caller (mutability checked), and
  a raw call of the same tree propagates them too.
- The lift infers each catalogued global and semi-global's contexts
  (`infer_library_contexts`): the primitives it runs plus, to a fixed point, the trees it
  calls, across the two libraries and through cycles. An unreadable tree, an unmodelled
  primitive or an unresolved call needs every context (conservative). Behavioral lifts
  write the typed declarations and widen callers' signatures; strict output is unchanged.

## 6. Expression `unsafe { expr }` (D6)

Stage 2's `unsafe { }` blocks could not hold a tail value, a `let` initializer or a test
without ending a scope. An expression may now be quarantined in place:

```rust
let slot_0 = unsafe { temp[0] };
if unsafe { local[1] } > 3 { .. }
unsafe { PushInteraction::new(0, local[2]).run() }
```

`unsafe { expr }` lowers as `expr` (it is erased by the lowering parse) and quiets the
purity lints inside it; `unused_unsafe` reports one that names no register or sits in
another quarantine, and its fix keeps precedence and comments. The lift's
`quarantine_raw_registers` wraps the registers the block form could not reach.

## 7. Verification

**v67 relift** (`--release`, 1,191 objects, `cache/track8/v67/r3_{beh,strict}`, the build
after review round 2, against
`cache/track8/v66/r5_{beh,strict}`):

| | v66 behavioral | v67 behavioral | v66 strict | v67 strict |
| --- | --- | --- | --- | --- |
| identical / equivalent / inconclusive | 1,153 / 6,393 / 18,659 | 1,153 / 6,393 / 18,659 | 4,814 / 2,732 / 18,659 | 4,814 / 2,732 / 18,659 |
| omitted / different | 1 / 0 | 1 / 0 | 1 / 0 | 1 / 0 |
| wall time | 4:14 | 4:30 | 4:05 | 4:09 |

- **Verdicts.** 0 per-tree verdict changes in either mode, and 0 different. `raw {`
  regressions: 0 (`raw_up == 0` in both modes).
- **Round 2.** Every file of both modes is byte-identical to the build after review
  round 1: round 2's checks refuse no proposal the lift writes.
- **Strict** output is byte-identical to v66's for every file: every Stage 2B lift pass is
  behavioral-only.
- **Wall time.** The behavioral lift is about 7% slower (4:14 → 4:30; 4:17 before the review
  rounds' desugar checks). Most `cursor_handle` trials build the same bytes at the first
  try. A trial that adds a `#[stack_obj]` parameter takes the full build.

**Census** (behavioral, 1,191 objects; mentions outside `unsafe { }` and `raw { }`):

| | v66 | v67 | change |
| --- | ---: | ---: | ---: |
| `stack_obj` outside | 91,853 | 40,191 | −56.2% |
| `stack_obj` in `unsafe { }` | 9,856 | 2,809 | −71.5% |
| `temp[N]` outside | 359 | 130 | −63.8% |
| `local[N]` outside | 367 | 49 | −86.6% |
| `.person[N]` outside | 168 | 16 | −90.5% |
| `.data[N]` outside | 54 | 0 | −100% |
| `unsafe { }` blocks and expressions | 21,919 | 23,013 | +1,094 |
| `raw { }` blocks | 1,343 | 1,343 | 0 |

New spellings in the behavioral lift: 6,496 `#[stack_obj] obj: Object` parameters
(object-wide promotion), 13,555 handles (`let obj: Object = ..;`), of which 4,753 name a
move that names nothing (`= stack_obj`), 648 expression quarantines in a `let`
initializer, test or argument, and 2,682 of the 3,575 `extern mod` fns typed with contexts.
Before review round 1 the count was 37,946 (−58.7%) with 7,523 parameters. The stricter
desugar of §8 (interleaved handles count as moves, raw code stays out of a handle's
saves, and a call must pass the cursor) refuses some of those proposals, and the lift keeps
the bytes it can prove.

The cursor mentions left are mostly writes whose stretch reads nothing by name: the object
is an implicit argument of what follows (a primitive that acts on the stack object, a
global entered with it), and `SetToNext` iterations (`stack_obj = 0;` then
`while SetToNext..step(&mut stack_obj)`, `while !stack_obj.is_type(..)` searches). Naming
them needs typed primitive signatures and object loops (§9). The registers left outside in
`temp`/`local`/`.person` are in positions neither quarantine form reaches without changing
the bytes (`raw_register` and `direct_temp_access` report them).

- **Gates.** `fmt --check` and `check` pass 1,191/1,191 in each mode; 0 gated lint findings,
  0 `lint --fix --dry-run` changes in either mode.
- **Open pack.** 65/65 files SHA-identical to v58 (`cache/track8/v58/pack_g.sha`), the 7 gates
  clean, tests 156/156.
- **Invariants.** `Saved::FORMAT`, `PROTOCOL_VERSION` and `ALBUM_FORMAT` are unchanged, and
  `crates/sims-game/tests/ratchet.txt` is untouched (no crate but `sims-antics` changes).
- **Toolchain.** `cargo fmt --all -- --check`; `cargo clippy --release --workspace
  --all-targets -- -D warnings`; `sims-antics` `--no-default-features` check and clippy;
  the five CI rustdoc builds with `RUSTDOCFLAGS="-D warnings"`; `cargo test --release -p
  sims-antics` (238 lib, 7 bin and 1,958 integration tests pass);
  `scripts/check_repository.py --history HEAD`: 0 violations.

## 8. Review fixes

Review round 1 (an independent read-only review of the branch) reproduced nine ways a
hand-written handle program built bytes other than its meaning, and three more gaps. No
proposal of the lift's `cursor_handle` had changed bytes (each is rebuilt and compared),
but the desugar is what makes hand-written handles safe, so each is fixed and tested
(`v3_stage2b_cursor_handles.rs`, `v3_stage2b_unsafe_expr.rs`, `cursor.rs`):

1. **Interleaved handles.** `let a; let b; a..; b..;` wrote `b`'s uses to `a`'s object:
   `b` was rewritten first and did not see the restore `a` would get. A use of a handle
   bound earlier now counts as a move (§1).
2. **Save-name capture.** The save local's name could be one the body binds: names are
   now chosen outside every name the body binds, reads or names in raw code.
3. **`defer`.** A deferred use read the cursor of the block's end: refused.
4. **Raw labels.** A jump into the stretch between a save and its use skipped the save:
   a label-defining raw block there is refused.
5. **Inline helpers.** A helper that bound a handle, or whose omitted parameter default
   stepped the cursor, was not seen to move it: both now count.
6. **Sim `self.f(sim, o)`.** After a move, the lowerer enters `f` with the caller's own
   object: refused for a `#[stack_obj]` callee (`TreeMemberDecl::cursor_param`, checked
   where the lowerer would switch the cursor).
7. **Argument checks.** A call without the cursor argument compiled; `o.f(sim, o)` and
   `Self::f(..)` kept the argument. Short calls are refused; both spellings are stripped.
8. **Per-object signatures.** Two objects' trees of one name shared a signature (§2).
9. **Expression branches.** A handle in a `let` initializer's diverging branch was not
   rewritten (an "unsupported value type" error): it is now.
10. **Bare `unsafe` tail.** `fn f(&self) -> bool { unsafe { e } }` did not parse: an
    `unsafe { .. }` holding one expression, with no `;` and no leading statement keyword,
    that ends its block is the tail value (such a block was an error before, so no
    statement block parses differently).

Two were kept as they are. A multi-value tree's raw `return true` that sets no output
temps passes, as a single-value `#[ret(temp = N)] -> Option<i16>` tree's raw `return true`
always has: raw code is trusted to write its own registers, and refusing the edge would
refuse raw code that does set them. And `lint --fix --cursor-handles` writes its verified
fixes and then reports what remains (an error under `--deny-raw-registers` included), in
the same single write pass as every other `--fix`; a failed write leaves earlier files
written, as `--fix` always has.

Review round 2 (a fresh independent review of the fixes) found three more ways to get
bytes past the desugar or the parser, and three places the `#[stack_obj]` argument check
did not reach. All six are fixed and tested:

1. **Raw jumps across a binding.** The label check covered only the stretch from the first
   save, so a jump could reach a use while skipping its binding (no save at all), or a
   backedge could reach it after the cursor moved. Now a label-defining raw block anywhere
   from the binding to the last use is refused.
2. **Raw writes to a save.** A save gets a fresh source name, but raw code can write the
   frame local it lowers to (by number, or by its lowered name). Now any raw block between
   a save and its restore is refused.
3. **`unsafe` tails.** `unsafe { raw { .. } }` ending a void body parsed as a tail (the
   lexer's raw token was not seen as a statement), and `unsafe { e }` before a
   `dead_nodes` footer did not parse as one. Both now parse as they should.
4. **Interaction and functional handlers** are entered with a Sim: their
   `o.f(sim, o)` calls of a `#[stack_obj]` Sim tree are checked and stripped like a Sim
   tree's.
5. **Helper defaults and expression guards** are checked and stripped too.
6. **Templates.** A template's tree resolves calls against its own trees and those of the
   objects made from it (one body serves them all, so a name whose slot differs between
   them has none, and its call is left as written).

A short call to a Sim tree, whose missing argument lines up with the `sim` argument, now
gives an error naming the position the `#[stack_obj]` argument takes.

## 9. Stage 3

- `--deny-raw-registers` becomes the default; the cursor's remaining spellings are
  writes that feed an implicit reader (a primitive or global that reads the stack object)
  and `SetToNext` iterations, which Stage 3's object loops and typed primitive signatures
  retire.
- Moving inline helpers declared in other modules are carried in module signatures (§1).
- The interprocedural pass that adopts multi-value returns and promotes staged temps
  object-wide.
