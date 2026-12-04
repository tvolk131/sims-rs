# sims-content: a cached character splice, the Buy listing apart from its text, and #784 R1

*Decided 2026-12-04.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-content/src/{catalog.rs, catalog/splice.rs, buy_catalog.rs, animations.rs, import_wardrobe.rs, lib.rs}`
  - `crates/sims-content/tests/integration/{catalog.rs, catalog_splice.rs, buy_catalog.rs, cc_resilience.rs, main.rs}`
  - this ADR
- **Follows:** the `sims-content` residuals of
  [#784](20261204-legacy-sims-sim-rescan-and-residuals-audit.md) (R1),
  [#785](20261204-sims-content-object-cache-numbered-clips-and-split-assets.md),
  [#786](20261204-sims-ui-buy-subcategory-availability-and-cutaway-door-window-tool.md)
  and the legacy mining audit's items 16 and 19 as #789 left them.

The public API changes are additions, and no other workspace crate
changes. The new items are `SpliceBase`, `Catalog::build_with_splice_base`,
`Catalog::splice` and the field `BuyVisit::listed`. No workspace crate
builds a `BuyVisit` or destructures one without `..`; a caller outside the
workspace that does would need to add the field or `..`.
`Saved::FORMAT` stays 18, `PROTOCOL_VERSION` 12 and `ALBUM_FORMAT` 2. The
Complete Collection catalog still registers 5,282 objects, and
`crates/sims-game/tests/ratchet.txt` is unchanged.

All addresses are Complete Collection 1.91, read from
`cache/harness-runtime/sims-image-00400000.bin` (base 0x400000).

## Summary

| Item | From | Status |
| --- | --- | --- |
| The character splice bypasses the object cache | audit 16, #785 | **Fixed in `sims-content`**; `sims-vm` hook below |
| A Buy definition's listing apart from its readable text | #786 | **Fixed in `sims-content`**; `sims-ui` hook below |
| R1: a 3-byte name and 0x43a4df's `.iff` test | #784 | **Verified**: the port already matches |
| A numbered clip's twin read at the numbered entry's place | #785 | **Fixed** |
| A download opened under a key that was let go | #785 | **Fixed** |
| 0x43ba52's OBJD `+0x20` filter | #785 list | **Already closed** by #769 (`Catalog::passes_over`) |

## The character splice through the object cache (Fixed)

`sims-vm`'s `splice_character_catalog` (`lifecycle/store.rs`) registers a
neighborhood's `Characters` files on their own and keeps the base catalog
around them. It tests collisions by lowercase file name, so it misses
what the object cache does:

- an inserted file whose 31-byte key the cache already holds adds
  nothing;
- a link finds a held file before `GameData/Global`;
- a key an inserted file holds changes what a later download registers.

1.91 has no splice. It registers a neighborhood's people in its one
object scan (0x43c609), after the user objects and before `Downloads`,
through the same cache as every other object file (0x43b89c → 0x43e44b →
0x411b1b). So the contract of a splice is to give exactly what
`Catalog::build_with_pool` gives for the index with the files added.

`sims-content` now provides that:

- **`Catalog::build_with_splice_base(index, pool)`** builds the base
  catalog and a `SpliceBase`. The build records what the splice needs:
  - the object cache as the scan reaches the place where
    `Index::add_character_files` puts the files (`characters_mount`),
    with the number of objects and diagnostics at that point;
  - every key a later object file asks the cache for;
  - every key a later link asks for, with the file each one found;
  - the file names links searched further for;
  - whether any file asked for a sibling;
  - a copy of the base catalog, to check that `splice` is called on it.
- **`Catalog::splice(&base_catalog, &splice_base, &index, &pool, inserted)`**
  returns `(Catalog, bool)`. It scans only the inserted files and replays
  them through the shared `register_scanned`, starting from the recorded
  cache. Their links search the spliced index's first `.iff` of each name.
  The base objects, links and diagnostics after them are then shifted
  past the inserted files.
- **Fallback.** The splice builds the whole index instead, returning
  `false`, when the inserted files could change what a later base file
  registers:
  - an inserted file holds a key that a later object file asks for, or
    that a later link asks for after finding another file or none;
  - an inserted file has the name of a file a link searched further for;
  - a base file or an inserted one opens a sibling (`<name>.iff.iff`
    opens `<name>.iff` in its folder), which can lie on the other side of
    the inserted files, so a registration before them could name a file
    after them, or the reverse;
  - an inserted definition shares a GUID with a later base definition;
  - the range or the mount does not match, or the catalog is not the
    one built with the `SpliceBase` (compared field for field: the
    global file, objects, GUID map, links and diagnostics).

A later link that finds a semi-global already held under its key gets
the same file the link would have opened and held itself. That is the
case for the pets' `CatGlobals` and `DogGlobals`: `UserData`'s pets hold
them before the expansion packs' later objects ask for them. Without this rule every
neighborhood with pets would fall back.

**Cost on the Complete Collection.** The splice took 0.4–1.0 ms per
neighborhood against 18–26 ms for the whole build. The traced base build
took within the run-to-run noise of a plain one (17–22 ms).

**Tests** (`catalog_splice`):
- character files that link a held semi-global, replace an earlier GUID,
  or share a held key;
- no character files;
- the three later-file collisions;
- a semi-global held first by a pet;
- a 31-byte link key held for another file;
- a sibling on either side, and another catalog of the same size;
- every template neighborhood of the install, which splices with no
  fallback and matches the whole build field for field. The base is
  5,282 objects.

**`sims-vm` hook (not done here; `sims-vm` is out of this lane's
scope).** In `lifecycle/cache.rs`:
- build the base catalog with `Catalog::build_with_splice_base` and keep
  the `SpliceBase`;
- drop the precomputed `base_first_by_name`, `base_qualified_names` and
  `base_missing_*_semi_globals` sets.

In `lifecycle/store.rs`:
- replace `splice_character_catalog` and its helpers
  (`spliced_first_by_file_name`, `inserted_first_by_file_name`) with
  `base_catalog.splice(&splice_base, &index, &pool, range)`;
- it already returns `(Catalog, bool)`. Map the error as it does now.

Whether `sims-vm` reuses the base program can stay keyed to the flag. A
spliced catalog differs from the base only in the inserted files'
objects, links and diagnostics.

## The Buy listing apart from its text (Fixed)

The native list appends a definition (0x4cd8a6) when its eligibility
tests pass (0x4cd840..0x4cd86b), whether or not its catalog text reads:

- a `BuyEligibility::Listed` definition always passes;
- a `NeedsInteractions` one passes when its interaction table has an
  entry (0x4575a1).

`buy_entries_visiting` already decides this before it reads the text.
`BuyVisit` now reports it as `listed`, true:

- for every definition that yields an entry;
- for a listed definition whose text does not read.

It is false for one that is not listed.

**Test:** `buy_catalog::the_listing_is_reported_apart_from_the_catalog_text`
checks:
- a `NeedsInteractions` definition with a table entry and broken text;
- one without a table entry;
- a `Listed` one with broken text;
- one that reads;
- a person.

**`sims-ui` hook.** In `crates/sims-ui/src/buy/catalog.rs`, the
availability pass marks
`if visit.entry.is_some() || visit.definition.eligibility() == BuyEligibility::Listed`.
It becomes `if visit.listed`. That closes the case #786 left: a
`NeedsInteractions` definition with an entry whose text does not read.

## R1: a 3-byte file name (Verified, nothing to port)

0x43a4df, the object folders' `.iff` test, calls 0x46fa19(`.iff`,
`len - 4`). That is an A–Z case-insensitive find, which returns −1 when
it finds nothing and is compared signed. The name is taken when the
result equals `len - 4`. For a 3-byte name that place is −1, which is
also what a failed find returns, so the name passes to 0x43b89c.

0x43b89c splits the name through 0x412196 → 0x41200b. The extension
starts at the last `.` after the last separator, dot included. It goes
on only when the extension is `.iff` (0x43b937..0x43b945, compared
through 0x46f874; the `jne` skips the file). No 3-byte name has that
extension, so such a file registers nothing and asks the cache for
nothing. The port's `len >= 4` test (`catalog::is_iff`) therefore gives
the same result.

**Test:** `catalog::a_three_byte_file_name_registers_nothing`.

## A numbered clip's twin read at the numbered entry's place (Fixed)

0x5c1f62 opens a numbered `.bcf` entry from its own folder, plain twin
first, and the registry reads the twin there: at the numbered entry's
place in its reading. A clip read twice keeps its first reading
(0x59ed2c). The port placed the twin only at its own place, or nowhere
when another folder's file held its plain listing.

`Animations::load` now records each file a numbered entry opens instead
of itself (its plain twin, or `_<decimal id>_name.bcf` under another
spelling). `place_twins` sets that file's place to the earlier of its
own and the entry's. An entry's place is where the listing lists it, so
every place is taken before any moves: when `_1__2_step` opens
`_2_step` and `_2_step`'s own entry opens `step`, `step` takes
`_2_step`'s listed place, not the earlier one `_2_step` was read at. A
file whose own entry opens another file is not read at its own place:
when `_1_step` opens `step` and a later `_5__1_step` opens `_1_step`,
`_1_step` is read only at `_5__1_step`'s place. This happens both where the reading order is replayed for a listing tie
and where it is replayed for a clip tie.

**Tests:**
- `cc_resilience::a_numbered_registry_file_reads_its_twin_at_the_numbered_place`.
  The registry reads three providers in the order Q, R, P. Q's
  `twin.bcf` holds the plain listing, and R's `_5_twin.bcf` opens R's
  `twin.bcf` before P's rival definition. It failed before the change.
- `animations::tests::a_twin_takes_the_listing_place_of_the_entry_opening_it`
  and `a_file_whose_own_entry_opens_another_is_read_only_where_it_is_opened`
  cover the nested names.

## A download opened under a key that was let go (Fixed)

`download_providers` passes over a download whose key an object or
global file uses. But 1.91 lets go of an object file that registers
nothing (0x43ba46), so a later download of that name is opened as
itself (0x465949).

The provider replay already gave the right folders. What was missing:
when such a download did not parse, the strict load did not fail and the
lenient load recorded no diagnostic.

The changes:
- The catalog build can now record every file the cache opened as
  itself (`Catalog::build_recording_opened`, crate-internal).
- `cached_providers` returns those download files' locations. A
  location two download files share (names that differ only in bytes
  the location does not keep, such as non-UTF-8 bytes on Unix) tells
  neither apart, so neither is taken as reopened.
- Nor is a download file whose key another download file shares. Which
  of the two the scan opens depends on how their folders' names sort
  (non-ASCII names among them), and the replay need not sort them as the
  startup scan does. Only a key the base game or user objects held and
  let go is told apart.
- Such a file keeps the old behaviour: passed over, not checked.
- `download_providers` runs the replay before its direct pass, and reads
  and checks the reopened files there like any other download.

**Test:** `cc_resilience::a_download_opened_under_a_key_let_go_is_read`.
A broken `rug.iff` behind a base `Rug.iff` whose only definition is
passed over:
- fails the strict load;
- is the lenient load's one diagnostic.

A shadowed broken `CHAIR.iff` is still never read. The test failed
before the change. `cc_resilience::two_downloads_of_a_key_let_go_are_not_told_apart`
keeps two broken downloads of one released key unread.

## Residuals and boundaries

- **0x43ba52's OBJD `+0x20` filter.** It was closed by #769
  (`Catalog::passes_over`), which the catalog build, the provider pass
  and now the splice all apply. Nothing is left.
- **Audit item 19's other leftovers** are outside this crate or need an
  install that has them, and they are unchanged:
  - `0x5c2f41`'s callers outside `sims-content`;
  - a folder on both library lists (#785).
- **Two download files of one released key.** Which one 1.91 opens
  depends on the scan's folder order for names the replay may sort
  otherwise, so neither is read; a broken one is not reported.
- **The `sims-vm` and `sims-ui` adoptions** above are each one call-site
  change in a crate this lane does not touch.

## What would reopen this

- A capture showing 1.91 registering a neighborhood's people anywhere
  but in the one object scan.
- A listing test 0x4cd840..0x4cd86b applies beyond eligibility and the
  interaction table.
- A capture of a numbered `.bcf` read at its twin's own place.
