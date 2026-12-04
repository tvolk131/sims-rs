# sims-ui: the Buy matrices and damaged-text listing read `BuyVisit::listed`

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-ui/src/buy/catalog.rs`
  - `crates/sims-ui/tests/integration/{buy_listed.rs, main.rs}`
  - this ADR
- **Follows:**
  - [#786](20261204-sims-ui-buy-subcategory-availability-and-cutaway-door-window-tool.md)'s
    one residual;
  - the `sims-ui` hook that
    [#794](20261204-sims-content-character-splice-catalog-listing-and-r1.md)
    recorded.

No public API changes. `Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12
and `ALBUM_FORMAT` 2. `crates/sims-game/tests/ratchet.txt` is unchanged.

## The availability matrices (0x5050e4)

The native list appends a definition (0x4cd8a6) when its eligibility
tests pass (0x4cd840..0x4cd86b), whether or not its catalog text reads.
0x5050e4 marks the matrices from that list.

#786 marked a definition when it had a `BuyEntry` (listed, and its text
read) or when it was `BuyEligibility::Listed`. That missed one case: a
`NeedsInteractions` definition whose interaction table has an entry
(0x4575a1) but whose catalog text does not read. Since #794,
`BuyVisit::listed` reports exactly the eligibility result. The condition
is now `if visit.listed`.

## The other `BuyVisit` reader: listing a definition with damaged text

`BuyCatalog::load` also lists a definition whose catalog text does not
read, under the empty-name rule (`*` and the OBJD label), when it has a
sort word. It used to decide that with its own approximation of
eligibility: `Listed`, or an interaction table ID above 0. That listed a
definition whose table is empty or missing, which the native list
leaves out.

It now reads `visit.listed` too. On the installed Complete Collection
no definition falls in that case. The loaded catalog, matrices
included, dumps identically (`buy_load`'s `SIMS_BUY_DUMP`) before and
after the change.

`BuyVisit` has no other readers in `sims-ui`.

## Tests

`buy_listed::a_listed_definition_whose_text_does_not_read_marks_the_matrices`
builds a synthetic install with five definitions, each with broken
catalog text:
- one that needs a table and has one with an entry: it marks its cell
  and is listed as `*tabled`;
- one whose table is empty: it marks nothing and is not listed;
- one with graphics: it marks its cell and is listed as `*drawn`;
- one that needs a table and has one, replaced under its GUID by a later
  file's drawn definition: both mark their cells, and only the later one
  is listed, as `*later`.

What 1.91 names a definition whose text does not read is not traced
here; the empty-name rule is the port's.

The test failed before the change. With `SIMS_INSTALL` and `SIMS_BINARY`
set, `installed_buy_availability_matrices` still matches all 448 native
bytes.
