# `.antics`: a caller drops its callees' `inherit` first, `#[pad4]` assignments, two lint gaps

*Decided 2026-11-30.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-antics/src/v2/decompile.rs` (the ladder step and the padded-assignment
    spelling);
  - `src/v2/{ast,attrs,parser}.rs` and `src/v2/lower/stmt.rs` (`#[pad4(0xNN)]`);
  - `src/v2/lint.rs` (the two blind spots);
  - new `tests/integration/v2_9_pad4_assign.rs`.
- **Track:** Track 8 (compiler) and Track 9 (lifter), as one change.
- **Builds on:**
  [`20261130-antics-mac-strings-and-expr-pad.md`](20261130-antics-mac-strings-and-expr-pad.md)
  (#571). It closes that entry's residuals: the +37 strict raw statements, the
  `dialog(kind: 6 ..)` blocks and the two lint blind spots. It also corrects that entry on
  what kept the clothing-rack comparisons raw (section 2).

Every source, name and string in the tests is synthetic.

## 1. The ladder asks a caller's callees for their context first

**Problem.** A caller is checked together with its callees. A callee written
`context = inherit` lowers differently from one written in its own context, so a caller can
fail its check only because of how a callee is written. Its ladder then gives up its own
spellings, while the callee keeps `inherit` because the callee itself is proven.

#571 made several shared callees prove in round 0, so they kept `inherit`. Their callers
then dropped their wave-3 and wave-2 spellings, their builtin local names and their
extras before anything else changed. That cost 8 strict lifts +37 raw statements.

One traced example is a Souvenirs-style object:
- caller 4099 calls 4102 with `call 4102(temps)`;
- while 4102 is `context = inherit`, both trees "fault with a failing operand, but at
  different nodes";
- with 4102 in its own context, 4099 is proven at round 0.

**Fix.** There is a new ladder step, `Plan::drop_callee_inherit(model, id)`. It comes after
`unmerge` and before `drop_wave3`, which is the first step that gives up a tree's own
spellings.
- It writes every tree that `id` calls, other than `id` itself, in its own context from the
  next round, but only where the last round wrote that tree inherit.
- It is `drop_inherit` applied to each callee, so `retry_extras` (a new order or context)
  gives the context back as it already does.
- The callees keep their other extras, and each can still drop more on its own ladder.
- **Two callers of one callee in the same round.** Both were checked with the callee
  inherit. The second caller finds the context already taken, so it waits for the next build
  too instead of stepping down to `drop_wave3`.
- **Tentative, once per caller.** If the caller is still not proven a round later, the step
  did not help it. Without `inherit`, the callee's callers in the other context can only call
  it raw, so the caller gives the context back, once: to each callee that no proven caller
  took it for. That round counts as a change, and the round after it the caller steps down
  as before. A callee that a proven caller still needs stays in its own context.

The step can only fire for a caller that is not proven and has an inherit callee. It does
nothing in a lift where the ladder never reached `drop_wave3`.

## 2. `#[pad4(0xNN)] a = b;`

**Correction to #571.** That entry said the six padded comparisons of the clothing racks stay
inside `raw` because of `dialog(kind: 6 ..)`. That is wrong. v2 spells `dialog(kind: 6, ..)`,
and the lifter wrote it at round 0. For example, tree 4134 begins
`if dialog(kind: 6, message: 1, title: 0) {`. What failed was the trees' padded
*assignments*:
- `expr(stack.attr[4] := TryOnStates.e1) pad 0xff;` was written as plain
  `stack_obj.attr[4] = TryOnStates::e1;`, which loses byte 4;
- the strict byte check then failed;
- the ladder dropped wave 3, wave 2 and the extras, and the statements around them, the
  `if dialog` among them, went raw.

**Fix.** A statement attribute, the assignment form of `expr(a > b, pad4: 0xNN)`.
- `#[pad4(0xNN)]` before an assignment lowers it to one Expression node with operand byte 4
  set: `.air` `expr(a := b) pad 0xNN;`.
- Every assignment operator works: `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`,
  `flag_set` and `flag_clear`.
- The VM never reads byte 4 (`canonicalize_primitive_operands`), so the node does exactly
  what the plain one does.
- The lowering builds the plain assignment and checks that it wrote exactly one `.air`
  assignment line, then pads that line. A bracketed target counts:
  `#[pad4(0xab)] stack_obj.attr[param[0]] = 7;` is one node, `scope(22, 0) := 7` padded.

**Refused:**
- **a byte of 0 or over 255, `#[pad4]` given twice or without an argument.**
- **anything but an assignment.** That includes a `let`, an `expr(..)` statement, and an
  `if`. Also refused: `#[pad4]` combined with `#[slot]` or `#[temp]`.
- **an assignment that lowers to more than one node.** Examples are a computed value into
  another cell (`self.n = self.m + k;`) and a foreign object's cell. Put the value in a
  `let` first.
- **a local variable or `stack_obj` as the target.** The optimizer tracks writes to those by
  the plain `a := b` spelling (`mir::classify`), which the padded line does not have. The
  token scans that find temp and stack-object writes (`may_write_temp`,
  `may_write_stack_obj`) still see a padded cell write as a write.

**Lifter.** The lifter writes `#[pad4(0xNN)]` before a padded Expression assignment when the
same conditions as `expr(.., pad4:)` hold: the pad is byte 4 alone and not zero, the tree
keeps its pads, and PR I-4 spellings are on. It also requires that the assignment's text is
`target op value;` with a cell target, not a bare name.

**`fmt` and lint.** `fmt` keeps the attribute on the assignment's line. No lint rule needs to
know about it.

## 3. The two lint blind spots

- **Text tokens.** The rule `dialog_local_slot_mismatch` and the unused-`let` check now read
  `$Local:N` / `$TimeLocal:N` tokens the way the compiler and the verifier do: with `¡` read
  as `o` and `Õ` as `'`. A finding names the token as written, for example `` `$L¡cal:4` ``.
- **Builtin names in another object.** A call's builtin checks asked whether *any* object of
  the file set declares a function of that name. Now they ask whether one is in scope:
  - the call checks (`user_fn`, which `call_free` uses) see the file's top-level functions,
    its imports, the members of the object being linted, and the members of the template
    it extends (any template's, outside an object);
  - the no-yield check uses `user_fn` instead of the file-set-wide `user_defined`, except
    in a template body;
  - `dropped_bool_call` and the `Result`-callee check take a pure builtin's kind (`expr`,
    `can_afford`) where no user function of that name is in scope.

  Template bodies are unchanged. There every name may still be a user's (`call_free` is
  false), since an object in another file may extend the template, and the no-yield check
  still asks the file set (`user_defined`), so a loop of builtins is still flagged.

## Measurements

**Byte identity.** All 2,382 v2.8 lifts (`cache/track9/lift-v2-8-final-{beh,strict}`) build
the same bytes with this change and with `main` (`ac3eb4e34`). The open pack builds the same
bytes too.

**Relift.** MEASUREMENTS

## Residuals

RESIDUALS
