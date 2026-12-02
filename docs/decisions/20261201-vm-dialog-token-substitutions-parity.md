# Dialog text token substitution parity

*Decided 2026-12-01.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-vm/src/primitives/dialog.rs` (the formatter's passes)
  - `crates/sims-vm/src/program.rs` (`Careers`, `LoadedStrings`, the career, title, grade and fame tables), `crates/sims-vm/src/lib.rs` (exports)
  - `crates/sims-vm/tests/interpreter/dialog_tokens.rs` (new), `crates/sims-vm/tests/interpreter/{action_string,portrait,push,memory,services,ui_effect}.rs`, `crates/sims-vm/tests/integration/boot.rs`
- **Follows:** `20261121-action-string-uses-dialog-formatter.md` and `20261130-dialog-kind3-record-text.md`.

`Saved::FORMAT` stays 18 and `PROTOCOL_VERSION` stays 12. Nothing new is saved or sent: the tables are read from the install at boot, as `Program::careers` already was. Every ratchet scene, scenario and wire golden is unchanged, because no recorded run reaches a pass that used to fail.

## Context

The original's string formatter (0x44bf1a, in 1.91's image) rewrites a dialog's or a pie entry's text through a fixed list of token passes. The port ran `$Me`, `$Object`, `$Local`, `$NeighborLocal`, `$Neighbor` and `$TimeLocal`. Every other pass failed loudly with `Trap::Unsupported` as soon as its token appeared in a text. Those were `$FamilyAssets`, `$Family`, `$Attrib`, `$NameAttrib`, `$NameLocal`, `$TokenNameLocal`, `$CatalogLocal`, `$FameTitleLocal`, `$Grade` and the career tokens. The career tokens were partly handled: a dialog left them for the interface, and an exact text such as a pie label failed.

## Decision 1: the pass order is the binary's

`Machine::format_text` runs the passes in this order. Each one reads the text the one before it left:

| # | Pass | Token string | Code |
|---|------|--------------|------|
| 1 | `$FamilyAssets:N` | 0x6e5080 | 0x44bf66 to 0x44c031 |
| 2 | `$Family` | 0x6e5070 | 0x44c034 to 0x44c0f7 |
| 3 | `$Me` | 0x6e5060 | 0x44c0fc |
| 4 | `$Object` | 0x6e5050 | 0x44c155 to 0x44c1af |
| 5 | `$Local` | | unchanged |
| 6 | `$Attrib:N` | 0x6e4fb0 | 0x44c280 |
| 7 | `$NameAttrib:N` | 0x6e4fd0 | 0x44c330 |
| 8 | `$NameLocal:N` | 0x6e4fe0 | 0x44c3ff |
| 9 | `$TokenNameLocal:N` | 0x6e4f80 | 0x44c490 to 0x44c590 |
| 10 | `$NeighborLocal` | 0x6e4fc0 | 0x44c590 to 0x44c65a (unchanged) |
| 11 | `$Neighbor` | 0x6e5090 | 0x44c65f to 0x44c6e8 |
| 12 | `$CatalogLocal:N` | | 0x44c6ea |
| 13 | `$FameTitleLocal:N` | | before 0x44c861 |
| 14 | `$Grade:N` | | 0x44c861 to 0x44c8c4 |
| 15 | `$TimeLocal` | | 0x44c8c4 to 0x44c965 |
| 16 | `$JobOffer`, `$JobDesc`, `$Job` | | 0x44c966 to 0x44cae0 |

Most passes read their token with numbers (0x44caf6) and search again from one past the place they found. The exceptions are `$Family`, `$Me`, `$Object` and `$Neighbor`, which use a plain find (0x4558a0). This is why:

- a token that an earlier pass writes is read by every later pass;
- a token written by a later pass stays as text;
- a replacement that holds its own token past its first character would never end its pass, and fails loudly (`never_ends`).

A number of -1 means none was read.

## Decision 2: what each pass writes

**`$FamilyAssets:N`.** When local N names a family (0x425d69), the original writes the family's assets with `%d` (0x410271). Otherwise the token stays.

**`$Family`.** The stack object names a neighbor record. When the family in that record's word 61 (+0xee) exists, the original writes its name (0x410241). Otherwise the token stays. Because this is a plain find, it also matches what is left of an unreplaced `$FamilyAssets`.

**`$Attrib:N`** (N ≥ 0). Writes attribute N of the stack object in decimal. A number past the attribute count leaves the token. The stack object must be an object ID above 0 that the lot lists. With no stack object, the original reads the attribute count through a null (0x44c2dd). The port reproduces that as a genuine fault (`Trap::invalid`), not an unported one.

**`$NameAttrib:N`.** Has the same null fault (0x44c381). The attribute's value, when above 0 and naming an object, is replaced by that object's catalog name (0x4573d9, 0x455750).

**`$NameLocal:N`.** Local N names an object, and its catalog name replaces the token.

**`$TokenNameLocal:N`.** Runs when N is one of the locals:
- The running object is cast to a person. When it is not one, the original throws native error 0x1c (0x44c57b).
- The person's inventory is looked up by its neighbor ID (person data word 31).
- The token at local N's place names a type by GUID (0x43ac10). When the type exists, its catalog name replaces the token.
- A place outside the inventory reads GUID 0, which names no type, so the token stays.

**`$CatalogLocal:N`.** Local N names an object. The token is replaced by its type's catalog description, which is entry 2 of the CTSS (0x4573de). An empty description is written as it is.

**`$FameTitleLocal:N`.** Reads local N's value v:
- v from 0 to 10: writes fame title v, which is entry v + 1 of STR# 1 in `GameData/fame.iff` (0x405241, loaded at 0x404e74).
- v outside 0 to 10: writes empty text.

**`$Grade:N`.** Takes N itself, checked against the locals count; the local's value is not read. It writes entry N of the grade table, which is STR# 0x1001 of the Work set (0x4034ce, loaded at 0x403f43). Past the table it writes empty text, and with no grade table it writes empty text.

**Career tokens: which career and level.**
- **Both numbers read and both are locals:** the two locals' values (0x44c9fc, 0x44ca0b).
- **Both numbers read but not both locals:** career 0, at the level the pass last stored at 0x44ca23 into its portrait argument `[ebp+0x14]`.
- **A number missing:** the person's career and level, from data words 56 and 57.

**Career tokens: what each writes.** The pass always reads the person's gender, from word 65 bit 0 (0x44ca27). On a non-person that read faults, so the port does the same with `Trap::invalid`. The career is found by ID (0x404cb3), and the level must be from 0 to below the level count. Then:
- `$JobOffer` writes the female offer for a woman when it is not empty, and the male offer otherwise (0x4035d0).
- `$JobDesc` writes the level's description (+0x3b4).
- `$Job` writes the female title for a woman when it is not empty, and the male title otherwise (0x4033d2).

**The career loader (0x403d64).** It fills the texts of these careers:
- the first 11 in the list;
- the first 16 when the expansions word (+0x66, read signed) is above 0;
- 5 more when the expansions word is 0x20 or above;
- never the career at place 10 (0x403f8f). The install's career at place 10 has ID -1.

For a filled career, the loader reads the STR# with the career's ID. Entries are counted from 0:
- entries 1 and 2 are the male and female offers;
- for level k from 0 to 9, entry 4 + 2k is the description;
- for level k, the male and female titles are entries 3 + 2k and 23 + k of the STR# with ID + 1000. When that table does not load, they are entries 1003 + 2k and 1023 + k of the career's own table.

A career that is not filled keeps only the CARR level's male title (`Level::strings[0]`). Its female title, description and offers are empty.

## Decision 3: the tables are loaded strings, or known to be missing

`Program::careers` is now `Option<Careers>`. `Careers` derefs to the `Vec<Career>` it had before, and adds `grades` and `fame`. Each `Career` gains `strings` and `titles`. Every table is a `LoadedStrings`:

- **`Loaded`:** read in the original's loaded order (`loaded_order`).
- **`Missing`:** the original would find no table.
- **`Unknown`:** the port cannot say what the original would read. This covers:
  - a Work set that is not a single file;
  - a CST chunk;
  - a layout that is not ported (`unported_strings`);
  - an English fallback;
  - a fame file that cannot be read.

A pass that needs an `Unknown` table fails loudly. It fails only when one of its tokens actually needs the table: for example, a fame title out of 0 to 10 needs none.

`Careers::list_unknown` is set when the Work set is not `work.iff` alone. In that case the career list itself may not be the original's, so every career token fails loudly, including one whose career the list lacks.

The loader fills a whole career before any token reads it. So a filled career's texts are written only when the whole fill is known, whatever level the token names:
- ten levels;
- the name, entry 0, below 63 bytes (a 64-byte copy);
- the offers, entries 1 and 2;
- for each of the ten levels:
  - the table's own copies of the titles, entries 3 + 2k and 23 + k, below 127 bytes;
  - the description, entry 4 + 2k;
  - the title entries, also below 127 bytes;
- a title table that is not `Unknown`.

A gap anywhere in the fill fails every career token for that career, not just the one whose entry is missing.

## Decision 4: exact text and dialogs

A career text the port cannot know behaves differently depending on where the text goes:
- **Exact text** (a pie label from Add/Change Action String) fails loudly.
- **A dialog** leaves the token for the interface to present, as it did before. This holds only while `Program::career_texts_end` holds; otherwise the dialog fails loudly too.

Every other pass now writes the same text in both cases.

A `$JobOffer` or `$JobDesc` left for the interface still holds `$Job`, and the last pass finds it. When that later pass would write text, the token that was left would be rewritten rather than presented, so the text fails loudly instead. A Special Effect caption publishes the formatter's text, so this matters there as well as in dialogs.

## Residuals (intentionally not ported; they fail loudly)

- **`$FamilyAssets` and `$Family` for a family that exists.** The assets (0x410271) need the neighborhood house record (+0x164) and the family budget, and the name (0x410241) needs the family name. `World` holds neither, and `$Family` also writes a second value through `out+2`. Porting them needs new saved state and a format bump.
- **`$TokenNameLocal` with no inventory for the person's neighbor ID.** The original adds an empty inventory (0x42a8a1), which is a side effect. The port fails loudly and changes nothing.
- **`$NeighborLocal`'s interface table.** Unchanged from before.
- **A career level read before any store.** The value is the low word of the caller's pointer, so it is not known. It fails only when a career 0 exists.
- **An empty offer.** The original passes a null begin pointer to 0x4557c0.
- **A title of 127 bytes or more.** The loader's 0x80-byte bounded copies may cut it.
- **A loaded career with fewer than ten levels.** The loader writes ten levels regardless.
- **A table entry the table lacks.** The loader copies a null (0x4704fa).
- **`Unknown` tables.** There is also no career table at all when the install has a `Careers.txt` (loader 0x4036e8) or no `work.iff`.
- **A made character's catalog description**, and legacy catalog strings.
- **The button label pass (0x43600a).** It formats STR# 142 entries. These are still gated by `Program::labels_hold_no_token`, which the install meets, so it is unchanged.
- **The interface's presentation of a dialog's text.** A dialog's text is formatted by `sims-vm` for its faults, its portrait and its side effects, and then formatted again for display by `sims-ui`'s own `format_dialog_text`, which this track was not to touch. That presenter is approximate:
  - it has no `$CatalogLocal` or `$TokenNameLocal` pass;
  - it searches again past what it writes;
  - it leaves an empty grade or fame title as the token;
  - it picks its own offer.

  So a dialog that used to fail loudly on these tokens now shows the presenter's text, which can differ from the original's. The fix belongs to the UI track: present the VM's formatted text, or port these rules into the presenter. Exact texts (pie labels, Special Effect captions) use the VM's text and are not affected.

## Residuals that fail loudly where the original may not

These come from the second review. Each makes the port stricter than the original, so it can stop a run but never writes the wrong text:

- **A career text left for the interface, followed by a later `$Job` pass that writes text.** This fails even when the text the later pass writes does not overlap the token that was left. The port does not track which spans were left. A Special Effect caption that fails this way is shown raw.
- **A replacement that holds its own token past its first character.** This always fails as "never ends", even when the token it holds would stay on the rescan, for example a local number out of range.
- **The fame table is loaded with the career tables.** An install with a `Careers.txt` has no `Careers`, so `$FameTitleLocal` fails loudly there even when `fame.iff` is readable.

## Unverified

- That 1.91's std::string storage keeps a NUL after the text, so an empty description writes empty text.
- That 0x4033d2's virtual call is the non-empty test on the female title.
- The offset of `Level::strings[0]` as the CARR male title (+0x54).
- That the fame table object always exists once the game has booted.

## What would reopen this

- A recorded run that reaches a residual above.
- A saved-format change that adds family names, budgets or house records to `World`; then `$Family` and `$FamilyAssets` can write.
