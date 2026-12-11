# `sims-antics`: `.antics` v3.3 Wave 9C-1: `min` / `max`, Random Offsets, BCON `match` Arms and Staged `while` Heads

*Decided 2026-12-11.*

- **Status:** Accepted
- **Scope:**
  - **Compiler:** `v2/lower/stmt/min_max.rs` (new), `v2/lower/stmt/random_value.rs`,
    `v2/lower/stmt/lets.rs`, `v2/lower/stmt/dispatch.rs`, `v2/lower/expr.rs`,
    `v2/lower/capabilities.rs`, `v2/lower/match_lower.rs`, `v2/cursor.rs`
    (`expand_staged_while_heads`, the per-name flag-test guard) and `v2/temp_bindings.rs`
    (`UNRESERVED_PURE_METHODS`, `pure_method_bits`).
  - **Tests:** `sims-antics` `tests/integration/v3_3_wave9c1_min_max_and_heads.rs` (new).
- **Not in scope:** the lift, the lint, the verifier, `v2/fmt.rs`, `sims-vm`,
  `docs/roadmap.md` and open-pack. No corpus file is rewritten. Every new form compiles to the
  bytes of a spelling that already compiled, so the lifter can write it wherever it builds the
  same bytes. Lift floors may move once it does, as they did after Wave 8D.
- **Builds on:** the in-place `if` cells of Wave 9A-1
  ([`20261211-antics-v3-3-wave9a1-inventory-if-expr-words.md`](20261211-antics-v3-3-wave9a1-inventory-if-expr-words.md)
  §3), the head-break survey of Wave 8D
  ([`20261211-antics-v3-3-wave8d-while-match-and-sprite-flags.md`](20261211-antics-v3-3-wave8d-while-match-and-sprite-flags.md)
  §4), and the `.on(o)` and `SetToNext::..first()` desugars of `v2/cursor.rs`.

Every source in the tests and in this document is synthetic.

## 1. Summary

| Target | Outcome |
| --- | --- |
| `a.min(b)` / `a.max(b)` | **Kept** (section 2): an in-place form, a `let` form and a value form. 189 `beh` and 122 `strict` sites build the same `.air` when rewritten. |
| Raw `flags2` / `flags` bits | **None named** (section 3): `sims-vm` reads none of the four bits. |
| `let x = random(n) + c;` | **Kept** (section 4): the draw goes straight into `x`, then `x += c`. 365 of 370 `beh` and 323 of 327 `strict` sites build the same `.air`. |
| BCON entry patterns in `match` | **Kept** (section 5): entries on an engine word's enum (`self.facing`) and extern entries. 50 `OrientationFacing` chains and 42 of 44 extern chains build the same bytes. |
| `.on(o)` and `first()` tests in `while` heads | **Kept** (section 6): all 63 head-break loops (28 + 28 `.on(o)` and 7 `first()`) build the same bytes. |

The full corpus build (`.air`, IFF, WAV and the open-pack FAR, every file of `v109-8d/beh`,
`v109-8d/strict` and open-pack) is byte-identical before and after this wave.

## 2. Kept: `a.min(b)` and `a.max(b)`

Before this wave, `x.min(b)` was not a value: `std::math` has `min(a, b)` and `max(a, b)`
helpers, but method syntax on an `i16` failed ("expression cannot be evaluated as a value").
The value is Rust's `Ord::min` / `Ord::max` on `i16`. The bound `b` must be a plain operand:
a literal, a constant, a binding, or a word of `self`, `me` or `stack_obj` with a literal
index (the operands `random(n)` already takes as a range). Such an operand reads one word, has
no side effect, and nothing changes it between two reads, so reading it twice is the same as
reading it once. Any other bound is refused with a note to bind it first.

| Spelling | Lowers to |
| --- | --- |
| `place = place.min(b);` | `if place > b { place = b; }`, two nodes, no scratch (`.max`: `<`) |
| `place = e.min(b);` | `place = e; if place > b { place = b; }`, for a bound read safely after a store (below) |
| `let x = e.min(b);` | `let x = e; if x > b { x = b; }` |
| any other `a.min(b)` | the value `if a < b { a } else { b }` (`.max`: `>`) for a plain `a`; otherwise `let m = a; if m > b { m = b; }` into a scratch local |

The two assignment forms store into the place before it holds the result, and leave it as it
is where it already does. So they take only a place where nothing can see those stores: an
`i16` cell of the Wave 9A-1 in-place `if` (locals, temps, parameters, attributes, and the
object's own data words except the guarded and lockout words). The bound must also not be the
place's own word. With a receiver other than the place, `place = e;` runs before the bound
is read. If that read faulted, the place would keep `e`, where the value form leaves it as it
was. So the bound must be an operand whose read cannot fault, run a node, or reach an object's
word: an integer literal, a `const`, an entry of a BCON table the file declares, a local, or
`temp[N]`. An extern entry may be absent from the library. An attribute may be past the
object's count, and `stack_obj` may be the object itself. Any other bound, and any other place
(a Sim's motive or skill, another object's word), takes the value form, which computes the
result and stores it once.

In the `let` form, the receiver is evaluated once into the new local before the bound is
read, which is Rust's order. A bound that names the `let`'s own name (an outer binding or
constant) means what the name meant before the `let`, so it takes the value form, which reads
it before the binding.

The type checks of both operands emit nothing. A plain operand may still run nodes when
lowered: a definition word such as `self.catalog_price` switches the cursor. Its read runs
where the spelling puts it, after the receiver.

A file's own `min` or `max` (a tree, a hook, a helper or an import) is called in place of the
builtin, as before. The temp-binding check (`temp_bindings.rs`) treats the builtin as no call,
because it writes only its destination or a local of its own. `min` and `max` join
`intersects` and `is_empty` in `UNRESERVED_PURE_METHODS`. A file that declares or imports a
callable of one of these names loses that trust for that name only (one bit per name), so a
file's own `min` leaves `is_empty` trusted. Without this, the
`.min` rewrite of a `#[temp(1)]` site in both modes was refused ("may no longer hold it") where
the `= if` spelling compiled.

**Corpus probe.** Each `if X > B { X = B; }` (or `<`, the `.max`) was rewritten as
`X = X.min(B);`. A `let` directly before it was folded into `let X = (e).min(B);`, and an
`else if` tail into `} else { X = X.min(B); }`. The `.air` was then compared:

| Corpus | Statement | `let` | Chain tail | Same `.air` |
| --- | --- | --- | --- | --- |
| `beh` (492 sites) | 105 same, 299 different, 1 error | 19 / 19 | 65 / 68 | 189 |
| `strict` (395 sites) | 114 same, 268 different | 2 / 2 | 6 / 11 | 122 |

Every statement that differs sits on a cell outside the in-place rules, so it takes the value
form: 85 `sim.motive`, 44 `me.motive`, 42 `me.skill`, 37 `sim.skill` and 29 `sim.priority`
(`beh`), then another object's attributes and data words. The one error is a motive site in a
tree that declares `locals = 0`, so the value form's scratch local does not fit. The `>=` and
`<=` guards (13 `beh`) were not rewritten, because they are `min` only for integer bounds
shifted by one.

## 3. None named: raw `flags2` / `flags` bits

`std/flags.antics` names bits of the object flags (word 8) and flags 2 (word 40) where
`sims-vm` gives them a meaning. The four raw bits the corpus still sets were searched in
`sims-vm`, `sims-sim`, `sims-game`, `sims-ui` and `sims-render`. Bits are 1-based
(`set_bit(8)` is mask `0x80`).

| Word | Bit | Mask | Read by the engine |
| --- | --- | --- | --- |
| flags 2 (40) | 8 | `0x0080` | nowhere |
| flags 2 (40) | 14 | `0x2000` | nowhere |
| flags 2 (40) | 3 | `0x0004` | nowhere |
| flags (8) | 11 | `0x0400` | nowhere |

Flags 2 is read only for `0x20` (burning), `0x400` (light source: rooms, placement, portrait
and render), and `0x4000` / `0x8000` (picking). Flags is read for `0x2`, `0x4`, `0x8`, `0x10`,
`0x20`, `0x40`, `0x100`, `0x200`, `0x800`, `0x1000`, `0x2000` and `0x4000`. A name with no
verified meaning would be a guess, so the bits stay raw. This is the same stance as the engine
words of Wave 9A-1, section 4.

## 4. Kept: `let x = random(n) + c;`

`let x = random(n) + c;` and `x = random(n) + c;` (and `-`) draw into `x` and then add `c`
(`x += c`), as `let mut x = random(n); x += c;` does. Before this wave the sum went through a
scratch local. The conditions are:

- the offset `c` is an `i16` whose read cannot fault or run a node: an integer literal, a
  `const`, an entry of a declared BCON table, a local, or `temp[N]`. The offset is read after
  the draw has stored into the destination, so an attribute past the object's count (or an
  extern entry absent from the library) would fault with the draw already there;
- the range is one the draw takes;
- the destination is one the draw writes: a local, or `temp[0..=7]`;
- the offset does not read the destination. `z = random(5) + z;` reads the old `z`, so the
  draw cannot go first and the old form is kept.

| Corpus | `let` | Assignment | `random(&mut x, n)` + `op=` |
| --- | --- | --- | --- |
| `beh` | 276 / 279 | 89 / 91 | 0 / 46 |
| `strict` | 179 / 179 | 144 / 148 | 0 / 43 |

Every corpus offset that builds the same bytes is a literal or a declared entry, so the
fault rule moves none of these counts. The remaining `let` sites add an object word
(`me.skill.body`). The assignment sites store into an object data word or a temp-bound name,
which the draw does not take. The
`random(&mut x, n)` sites are a statement followed by `x += c`; folding them would change the
spelling the lifter chose, not what is built, so they are left as is.

## 5. Kept: BCON entry patterns on engine words, and extern entries

A BCON entry pattern (`Table::entry`) already worked on an `i16` scrutinee. Two cases were
refused:

- **An engine word's enum.** `match self.facing { OrientationFacing::E0 => .. }` failed with
  "unknown enum 'OrientationFacing'", although `self.facing == OrientationFacing::E0`
  compiles. The pattern now takes the scrutinee wherever `==` does: an `i16`, or an engine
  word whose enum `==` already compares with an `i16` operand. Because an entry covers no
  variant of the enum, a `match` on an enum with an entry arm needs a `_` arm.
- **An extern table's entry** (`library_consts::G260_0`, whose value the file does not know).
  It is tested in arm order like any other operand arm, so the first arm whose test holds
  runs, as in the `else if` chain it stands for. Since the value is unknown, it covers no
  value and overlaps none (the empty range), so no later arm is dropped or folded because of
  it, and no later range is a duplicate of it. Naming the same entry twice is a duplicate. An
  extern entry must be its arm's only pattern: the lowerings of an `|` pattern fold its
  alternatives by the values they cover, and the entry has none.

**Corpus probe.** Each `if X == P1 { .. } else if X == P2 { .. } [else { .. }]` chain (two or
more arms, every `P` a path) was rewritten as `match X { P1 => { .. } P2 => { .. } _ => { .. } }`
and built:

| Corpus | `OrientationFacing` | Extern `library_consts` | Others |
| --- | --- | --- | --- |
| `beh` | 40 / 40 | 27 / 29 | unchanged from the base compiler |
| `strict` | 10 / 10 | 15 / 15 | unchanged from the base compiler |

Before this wave, all 94 of these chains (69 `beh`, 25 `strict`) failed to build as `match`. The two extern chains
that differ build the same tests; the bytes differ only where the source chain shares a tail
statement (`my.attr[10] := 0`) that the `match` arms repeat. The "Others" column covers chains
on enums and `i16` BCON tables that already built: the base and new compilers agree on every
one of them.

## 6. Kept: `while` heads that need a statement first

Two tests start with a statement before the one that holds them:

- a `.on(o)` primitive moves the cursor first: `stack_obj = o;`;
- a `SetToNext::..first()` test starts the search first: `stack_obj = 0;`.

An `if` or an expression statement takes them. A `while` head refused them, because the
statement would run once, before the loop. The cursor desugar now rewrites
`['l:] while C { B }` as `['l:] loop { if !C { break; } B }` when `C` is such a test (a
`.on(o)` primitive under `!`, or a `first()` test as the first operand). The existing passes
then put the statement inside the loop, before the `if`, so it runs before each test, after a
`continue` too. `!C` drops a leading `!` and flips a `first()` test
(`.is_some()` ↔ `.is_none()`), so the result is exactly the `loop` the source would have
written. A `.on(o)` in a later operand (`while Route..on(o)..run() && b`) is still refused, and
`cancel_on_abort` loops are left as they are.

**Corpus probe.** Each `loop { if C { break; } B }` whose `C` holds a `.on(` or a
`.first().is_` test was rewritten as `while !C { B }` and built:

| Corpus | `.on(o)` | `first()` |
| --- | --- | --- |
| `beh` | 28 / 28 | 7 / 7 |
| `strict` | 28 / 28 | — |

The 22 `beh` and 8 `strict` `a && b` heads from Wave 8D §4.1 stay as they are: they need
De Morgan or a `!(..)` group, which the 7H-2 rule refuses.

## 7. Review fixes

One review pass found six faults in the first draft. Each now has a test that fails when the
fault is restored:

- an early store before a bound or offset that can fault (sections 2 and 4);
- a `let` bound naming an outer constant of the `let`'s name, read as the new local;
- an extern entry inside an `|` pattern, which the flag and exhaustive lowerings dropped;
- the empty range of an extern entry, which `0..=1` saw as an overlap;
- operand type checks that emitted their reads before the receiver's;
- a file's own `min` turning off the `is_empty` trust (now per name).

## 8. Verification

- Corpus build: the `.air`, IFF and WAV of every file of `v109-8d/beh` and `v109-8d/strict`,
  and the open-pack objects and FAR, are byte-identical with the base compiler (0 diff lines).
- `check-corpus` on `beh`, `strict` and `open-pack/objects`, and the open-pack tests.
- The tests named in the scope, which pin each form to the bytes of the spelling it stands
  for, each refusal, each review fix, a user `min` winning over the builtin, and the
  temp-binding trust and its loss.
- The review's VM probes (a fault in a bound or offset after an early store, and a definition
  word's cursor switch) were run again on the final compiler. Each leaves the state of the
  spelling it stands for.
