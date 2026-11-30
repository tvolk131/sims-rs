# Comparison harness

Runs the original game (`Sims.exe` 1.91 from the Complete Collection) under
Wine in an i386 QEMU guest, stops it at every lot update, and saves the state
we compare with our simulation. Step 4 of the roadmap's met goal (a headless
lot boot that matches the original); the current goal's recordings use it
too.

Nothing here holds game data. The inputs below are private and stay out of
the repository, and so do the captures.

## Inputs (private, not in the repository)

- The game ISO.
- An installed guest disk: an ext4 image of an i386 Debian with Wine, with the
  game installed in `/root/installer-prefix` and booting through
  `/sims-init.sh`. `prepare_guest.sh` clones it and never writes it, so it
  can be kept read-only. Its kernel is in `/boot` and its modules in
  `/lib/modules`.
- The kernel and initramfs the guest boots, made from that disk by
  `build_runtime.sh <installed guest ext4> <new out dir>`. It works on a clone
  of the disk with its journal replayed (what a prepared guest boots), and
  copies the disk's `/boot/vmlinuz-<version>` and builds an initramfs with the disk's static
  busybox, the modules for the root disk (virtio_pci, virtio_blk,
  crc32c_generic, ext4 and what they need) and `runtime/init`, which mounts
  `/dev/vda`, moves `/dev`, `/proc` and `/sys` onto it and switch_roots into
  `/sims-init.sh`. The 9p share and the CD-ROM drivers are loaded later, from
  the disk. The same disk gives the same two files byte for byte, and
  `runtime.txt` next to them records the kernel version, the modules and
  the digests. Nothing else is needed to make them again.
- The install whose `UserData*` folders the game should read. They are the
  same folders our simulation reads, so the dump needs no other
  neighborhood file.

## Files

| File | What it does |
| --- | --- |
| `Dockerfile` | The `sims-harness-qemu:bookworm` image: Debian bookworm with `qemu-system-i386`, e2fsprogs and perl. |
| `build_runtime.sh` | Makes the kernel and initramfs from an installed guest disk (see Inputs), with debugfs inside the image. It works in a staging directory next to the new output directory, on an APFS clone of the disk (free on the disk's volume; elsewhere `cp -c` makes a full copy, removed afterwards), and only the staging directory is mounted in the container. The output directory must not exist: the finished one is renamed into place in one step that replaces nothing, so it appears whole or not at all. |
| `runtime/init` | `/init` of the initramfs. |
| `runtime/build_in_image.sh` | The part of `build_runtime.sh` that runs in the image: it replays the clone's journal, reads the kernel, busybox and modules off it (checking each file's size, and that busybox is a static i386 ELF), and packs them. Any failure stops it, and `build_runtime.sh` then publishes nothing. |
| `runtime/newc.pl` | Writes a directory as a cpio archive in the kernel's initramfs format, with names sorted, owner root and mtime 0. Only perl-base, which the image has. |
| `prepare_guest.sh` | Makes a new guest directory. It clones the disk, copies the UserData folders and their hashes, and installs `guest/sims-init.sh`. |
| `guest/sims-init.sh` | PID 1 in the guest. It mounts the host share at `/research` and runs each `/research/cmd/<n>.sh` once. |
| `guest/prepare_disk.sh` | Replaces `/sims-init.sh` on the cloned disk, using debugfs inside the image. |
| `guest/launch.sh` | Guest job. It checks `Sims.exe` and `version.dll` against pinned SHA-256 digests (another build stops the launch) and writes the verified digests to the share (`game-identity.txt`), puts the UserData copy in place and checks its hashes, then starts Xvfb (1024x768x16) and `Sims.exe -w -nosound`. |
| `start_vm.sh` | Starts the guest in a container named `sims-harness-vm`: TCG, one CPU, 1 GiB, no network. The GDB stub and QMP listen only on the container's loopback. |
| `guest.py` | Drives the guest through the share: `run`, `shot` (PNG of the game window), `click` and `move`. Several processes can hand it jobs at once. `click` and `move` exit with the guest job's exit code, and `click` stops if the pointer cannot be placed. |
| `answer.sh` | Presses a dialog button and logs the press to the capture's `input-log.txt`. |
| `rsp.py` | A small GDB remote-protocol client, reached through `docker exec`. It reads memory and registers and sets hardware breakpoints. It never writes guest memory or registers. |
| `capture.py` | The capture: the breakpoints, the state readers and the output format. |
| `qmp.py` | A small QMP client, reached through `docker exec`, for memory dumps. It sends only `info mem` and `memsave`, which read the guest. |
| `qemu_retained_owners.py`, `qemu_neighborhood_owners.py` | The old prototype's readers for the registry and the neighborhood. |
| `input.py` | Scripted input for a capture (`--scenario`): the scenario format, the memory readers for the pointer, the pie menu and the people's queues, and the runner. |
| `guest/input-agent.sh` | Guest job that `input.py` starts. It runs the input commands the host drops in `/research/input`, in order, and polls often. |
| `test_input.py` | Tests of `input.py` against a fake guest memory. They need no Docker. |
| `manifest.py` | Writes `manifest.json` next to a capture: the updates and ticks it covers, which updates have a full state and why, the hours turned and the length of the game day, the objects that appeared or left, the dialogs and how each was answered, the presses and the queued actions. |
| `test_manifest.py` | Tests for `manifest.py` against a synthetic capture. |
| `test_capture.py` | Tests for `capture.py`, `guest.py` and `rsp.py` against a fake stub and fake memory, with no Docker: `python3 -B -m unittest discover -s tools/harness -p 'test_*.py'`. |

## Running a capture

```sh
docker build --platform linux/arm64 -t sims-harness-qemu:bookworm tools/harness
tools/harness/build_runtime.sh <installed guest ext4> <runtime dir>   # once; makes <runtime dir>
tools/harness/prepare_guest.sh <install> <installed guest ext4> <new guest dir>
tools/harness/start_vm.sh <guest dir> <game iso> <runtime dir>/vmlinuz <runtime dir>/initramfs.cpio.gz
python3 tools/harness/guest.py <guest dir>/share run 'sh /research/launch.sh' 900
```

The game reaches the neighborhood view in about 4 minutes. Check that it got
there with `guest.py <guest dir>/share shot view.png`.

Then start the capture in the background, before entering the house:

```sh
python3 -u tools/harness/capture.py --container sims-harness-vm \
    --output <new capture dir> --lot 5 --updates 1000 \
    --full 1-100,110-1000/10 --stop-file <stop file>
```

Enter the Goth house by holding the left button on it:

```sh
python3 tools/harness/guest.py <guest dir>/share click 658 214 15
```

The house loads in about 70 seconds. Answer the dialogs as they appear,
using `events.jsonl` (`dialog_show`) and a screenshot to tell when one is up:

- Update 1: five one-button notices. Press OK at about (400,378) or (400,400).
- Update 2: the Help System dialog. Press No at (490,378).

After that the household runs on its own.

The notices can close without a press. In one run (2026-11-14) only the
second notice was pressed; every notice and the Help System dialog still
logged a `dialog_result`, and the run went on as the others did.

Things to know:

- **Presses are handled late.** The game takes a press about 20 seconds after
  it is made. Wait for that dialog's `dialog_read` event before pressing
  again; otherwise a queued press lands on whatever comes next.
- **The neighborhood view runs the update too.** The lot update also runs
  there with lot 0. Those stops are only counted, as `entry_elsewhere`.
- **How long it takes.** A full state takes 4–7 seconds to read. An update
  that is not saved takes well under a second.
- **A state it cannot read stops the run.** The full state checks that
  every object a retained list names is in the registry. When one is not,
  the capture logs an `error` event, detaches and ends; the updates before
  it are kept.
- **The spatial-order cache can be stale.** The registry keeps a cache of
  objects in drawing order (registry +0x4c). Removing an object (0x44383c)
  only marks the cache dirty (0x443b65), and the draw rebuilds it before
  reading it (0x440349, 0x440397). So a dirty cache can name an object that
  is gone. The reader keeps a stale cache's pointers as read, with no
  identities (`stale`, `ids: null`), and checks identities only in a
  current cache. Before this, a run stopped at update 609 with `unknown
  retained spatial-order object identity`.
- **Sparse recordings.** For a long run (a whole game day is about 43,200
  updates) save the full state sparsely and around what happens:
  `--full 1-20,30-44000/10 --around 20 --before-hour 10`. `--around N`
  saves the update in which an object appears on or leaves the registry, a
  dialog is shown, or the hour turns, and the N updates after it
  (`objects_changed` and `hour_turned` events name what happened). The
  registry and the clock are compared from update 1's entry on, and every
  object's ID is read again at each return (an object made at a freed
  object's address is another object; the IDs of about 330 objects lie on
  about 80 pages).
  `--before-hour B` saves the last B updates before each hour turns. With
  either, every line of `updates.jsonl` also has the clock (`clock`:
  globals 0, 5 and 6), the date globals 1 to 3, 7 and 8 (`date`) and the
  registry's object count, and a saved update's line has `saved_for`. The
  random streams are on every line in any case. A full state takes about
  6 seconds and an update that is not saved about 0.16 seconds, so a day
  takes about 10 hours.
- **Dialogs during a long run.** `--answer-stuck 150 --guest-dir <guest dir>
  --window <window>` presses Return in the game window when a dialog shown
  in update `--answer-from` (default 3) or later has had no result for 150
  seconds, and again every 150 seconds, three times at most. Many notices
  close on their own (one at 7:00 did, in update 901 of the Goth house);
  this only keeps a run from waiting forever. Each press is logged
  (`dialog_auto_answer`, and `input-log.txt`). The dialogs are told apart
  by their record: a result ends its own dialog's presses, and a press job
  the guest has not run yet is cancelled (`dialog_auto_answer_cancelled`;
  the job checks its `.cancel` file right before it presses, and presses
  nothing if the game window cannot be focused). The result
  is `dialog_result`'s `result`, the function's argument: the stop is at
  its entry, where the record's `status` still holds the old value. Answer the first dialogs (updates 1 and 2) by hand as above:
  Return may not be the answer wanted there.
- **Manifest.** `python3 tools/harness/manifest.py <capture dir> --house
  'UserData/Houses/House05.iff (the Goths)' --note '...'` writes
  `manifest.json` from the capture's own files.
- **Stopping.** To end the capture, create the stop file. The capture then
  detaches, which resumes the game.
- **Taking over a running capture.** Kill `capture.py` and its `docker exec`
  relay while the guest is stopped, so the run never detaches. Then start
  `capture.py` again with the same arguments plus `--resume`. It continues the
  same directory and numbering, and redoes the update it was in the middle of
  (and a dump it was in the middle of). The events that update's return wrote
  are dropped first and written again (`resume_dropped`), when the run can
  write them again: an hour turn needs the last row's clock, an object
  change the registry of the last recorded return, which comes from
  `status.json` (`registry_unknown` if it is of another update). The
  dialogs still waiting for a result are taken up again, with the presses
  already handed to the guest (`resume_open_dialogs`). Only a run that
  reached its baseline can be taken over; `--resume` refuses one that did
  not, before it attaches. Taken over at a return, the run checks that the
  return is not one already recorded, if it is on the captured lot in the
  game's process (`took_over_at_return`; one elsewhere has `elsewhere`
  true). A dialog show's registers are kept in `status.json`
  (`show_stop`) from when it is handled until the step past it. Taken over
  at that stop (every register the same), the dialog is not shown again
  (`took_over_at_dialog_show`); its presses go on from
  `resume_open_dialogs`. A run killed after logging the show and before
  keeping `show_stop` has its show logged twice. A row cut short by the
  kill at the end of `events.jsonl`, `updates.jsonl`, `watch.jsonl` or
  `input.jsonl` is taken off, or ended with a newline if it is whole. Both
  are logged in one
  `resume_torn` event: `rows`, the cut rows by log, and `ended`, the logs
  ended. They are kept in `resume-torn.json` with a `mark` until then, so a
  takeover killed first hands them on. Each cut row is kept with where it
  starts, its bytes, and whether it has been taken off: a takeover killed before it
  cut the row finds it where it was and notes it once; one killed after
  the cut and before noting it has the cut noted by the next; and a row
  cut short at the same place after the cut is another and noted too. One
  killed after logging them finds the event's `mark` and does not log them
  again. A `resume-torn.json` of another form (left by an earlier revision
  of the script) refuses the takeover, as does one whose entries are not of
  that form: read it, note its rows by hand, and remove it. Every check reads rows as the takeover does: split at
  newlines only, strict UTF-8, a JSON object (a cut row is not one, and a
  last row that is not one is cut, not ended). A row of `events.jsonl` or
  `updates.jsonl` anywhere else that is not a JSON object (a blank one, or
  two objects split by a line break other than a newline, included)
  refuses the takeover before it attaches. Rows are split at newlines
  only. `watch.jsonl` is only appended to, and not checked. Taken over off a breakpoint, the run logs
  `took_over_off_break`; a run killed between a stop at a watchpoint and
  its rows loses those rows (see below for one found by a step).
- **Memory dumps.** `--dump 14,47 --guest-dir <guest dir>` also saves,
  at the entry of each listed lot update, every present user page of the
  game's process (`dump-NNNN/`; update 1's entry is the baseline's stop). QEMU writes each range into the guest
  directory (the container's `/g`), and the script moves it to the output.
  A dump holds the whole game, about 320 MB, so keep the list short. The
  dumps let a routine of the original be run alone on real memory.
- **Write watchpoints.** `--watch NAME=EXPR[:SIZE]` (repeatable) sets a
  hardware write watchpoint on SIZE bytes (1, 2, 4 or 8; default 4) and logs
  a row to `watch.jsonl` at each stop at it. EXPR starts with a hexadecimal
  address, `object:<id>` (the object with that ID) or `person:<id>` (the
  same, once it is a person), followed by steps: `+HEX` adds, `@HEX` reads
  the word at the address plus HEX. For example `dir=person:259@0xadc+0x88`
  watches the direction of person 259's animator. The watchpoint is set as
  soon as the address can be worked out, from the baseline on (the first
  lot update, where the game's CR3 is known). With `--watch` the lot update's
  entry and return stay armed, so each write can be placed inside or
  outside an update. Each row holds the stopped instruction's registers, its
  return addresses along the frame-pointer chain, the bytes before and
  after, and the update it falls in. A row is an observation at a watch
  stop, not a write: its `address` is the watchpoint base the stop gives
  (see below).

  A watch stop before the baseline is logged as `unknown_watch`, with no row
  and no value taken: its memory may be another process's. After it, a stop
  by another process at the same virtual address, including one found while
  stepping past a breakpoint, is logged as a `foreign_watch` event, not in
  `watch.jsonl`. A watch through an object or a pointer is worked out again
  at every breakpoint stop in the game, not at a stop at a watchpoint. If the address moved (an animator was
  replaced), the watchpoint moves too (`watch_moved`). If it cannot be worked
  out or read, it waits again (`watch_lost`). Writes between the change and
  that stop are missed. Watches on the same bytes share a watchpoint, and a
  stop there gives a row for each of them (`named`, or `one_of` if another
  watchpoint has the same base).

  QEMU's stop gives the base of the watchpoint that fired, not the bytes
  written. Which watchpoint fires, and whether it was written at all,
  depends on how QEMU split and checked the store. In QEMU 7.2 the newest
  watchpoint a check overlaps fires. An unaligned store on a watched page
  can be checked from the page's base. One instruction may be several
  stores. So each row's `match` says only what the stop and memory show:
  - `named`: the watch is on the watchpoint whose base the stop gives. It
    is `one_of` when several watchpoints share that base.
  - `changed`: the watch's value is not the one last seen. This store may
    have written it, or an earlier write that stopped nothing (through
    another mapping of the same memory). The new value is taken up, so a
    change is logged once.
  - `at`: the stop gives no watchpoint's base (QEMU never does this), and
    the watch holds the address.

  A watch that is not on the base the stop gives and kept its value has no
  row, even if the store wrote it the value it held: the stop does not
  show that. A stop that matches no watch gives one row with `name` and
  `match` null.

  When a step over a breakpoint stops on a watchpoint, QEMU gives a second,
  plain stop at the next instruction on the following resume. The pc, CR3
  and thread the step left are kept in `status.json` (`stepped_to`), so a
  run taken over with `--resume` knows them too. A plain trap (`T05`, no
  watchpoint or breakpoint given) there, off a breakpoint, is logged as `step_after_watch` and
  passed over; any other stop is dealt with as usual, and clears it. The
  thread must be the same ID, process prefix included (`p1.1`); two stops
  that give none match. A reattach's reply, which may give no thread, is
  not the pending trap: it leaves the check to the next stop. The pending
  trap can also take a step past a breakpoint before its instruction runs:
  a plain trap that leaves every register as it was is logged as
  `step_swallowed`, and the step is made again, once. A second one stops
  the capture with an error, and so does a step whose reply is not a trap
  (such as `E22`) or is a trap giving a breakpoint (`step_failed`).

  The watch stop's reply is kept in `status.json` (`stepped_watch`) with
  `stepped_to` before its rows are written, and taken off once they are.
  A run that takes over one killed in between logs it, once attached, as
  `unsettled_watch` (that stop's rows may be missing from `watch.jsonl`),
  and keeps it in its own `status.json` until then, so a takeover killed
  first hands it on (one killed just after may log it twice). A run
  killed after the step stopped and before `stepped_to` was kept is taken
  over off a breakpoint; with `--watch` or `--late-watch` given (whether or
  not a watchpoint was set yet), at the next resume a plain trap
  (`T05` giving no watchpoint or breakpoint) at the same pc and CR3 off a
  breakpoint, in the thread the reattach gave (any, if it gave none), is
  that step's pending trap, logged as `step_after_watch` with
  `unrecorded_watch` true (its watch stop has no rows).

## Scripted input

`capture.py --scenario FILE --guest-dir <guest dir>` drives the game from a
scenario while it captures. The game only gets pointer moves, button presses
and keys, made with xdotool in the guest (QEMU's input devices do not reach
Xvfb). Each step's effect is checked in guest memory at a lot-update stop.
Nothing is written to guest memory.

A scenario has one step per line; `#` starts a comment:

```
answer-dialog 400 400          # wait for a dialog, press (400,400), wait for its result
until 20                       # wait until lot update 20 has returned
wait 10                        # let 10 more updates return
move 300 200                   # move the pointer
click 300 200                  # move, rest, press and release
drag 470 380 530 350           # move to start, hold left button across midpoint to end, release
key Escape                     # press a key (an xdotool key name)
click-object 173               # aim at object 173, click, keep the pie menu only if it is for 173
choose Sit                     # click the open pie menu's entry
expect-queued 21 173 within 100  # fail unless the menu pushed an action on person 21 aimed at 173
shot after                     # save the game window to input-shots/after.png (names are unique)
shot-dialog box 15             # wait for a dialog, save the window 15 s later; not waited on
snapshot-userdata before-trip  # tar the guest's UserData (or the folders named) into userdata/
press 93 458                   # press a button of the game's panels (rest, move over it, press)
expect-mode buy within 300     # fail unless the lot's mode becomes buy (2); also live (0), build (1), or a number
expect-new-object within 600   # fail unless an object appears in the registry; logs it and the budget
```

For example, from a fresh boot (start the capture before entering the house,
as above):

```
answer-dialog 400 400
answer-dialog 400 378
answer-dialog 400 378
answer-dialog 400 400
answer-dialog 400 400
answer-dialog 490 378          # the Help System: No
wait 10
click-object 173               # the porch bench
choose Sit
expect-queued 21 173 within 100
```

And to buy a chair, after the same six dialogs and `wait 10`:

```
press 93 458                   # the buy-mode button
expect-mode buy within 300
press 258 524                  # Seating (after a fresh boot it opens on chairs)
wait 30
press 437 523                  # the catalog's first entry, the $80 Werkbunnst chair
wait 30
press 480 380                  # a free spot on the lawn
expect-new-object within 600
press 36 445                   # the live-mode button
expect-mode live within 300
```

How the checks work (the addresses are in `input.py`):

- **Aiming.** `click-object` puts the object's position through the house
  view's projection, moves the pointer above that point, and reads the ID of
  the object under the pointer from the picker tool. It presses when that
  reads the object three updates in a row. The game takes pointer moves
  late (tens of updates under TCG), so that reading can be stale. The pie
  menu that opens is the real check: if its actions are aimed at another
  object, Escape closes it and the next aim point is tried.
- **Pressing.** A press on the house view or a pie menu (`click`, `drag`,
  `click-object`, `choose`) keeps the button down until three lot
  updates have returned, then lets it go (`drag` holds it across the
  midpoint and end moves as well). capture.py holds the game still
  for seconds at each stop, and a short press (down and up 0.3 s apart)
  that falls inside one stop is never seen: the game reads the button
  between frames. Twice such a press, with the picker on the object,
  opened no pie menu in 200 updates. The release is not waited on, so a
  press that opens a modal dialog does not hold up the steps after it.
  If the step fails or the capture ends while the button is down, it is
  let go then (a `command` row with a `reason`).
  `press` and `answer-dialog` hold the button 3 s, as `answer.sh` does.
- **Choosing.** `choose` reads the pie menu's items and their places on the
  screen (from the pie window the picker names at `+0xe4`), moves to the
  entry, waits until the menu shows it highlighted, and presses. A long menu
  is paged: item i is picker entry i + `+0x64`. An entry that opens a
  submenu (entry `+0x14` set; "Talk...", "Hug..." on a person) pushes
  nothing: the submenu opens in the people panel's other window, the parent
  window keeping its items. The step waits for the picker's window or
  entries to change, logs that `pie`, and the next `choose` picks from it.
  `choose @N` picks the N-th item (from 0), for a submenu whose labels are
  not known ahead; the logged pie names it. A pie menu is built across a few
  updates, so a menu read that follows an unset or unmapped pointer logs
  `menu_unreadable` and is retried on the next update (up to 10 times before
  failing the step).
- **Confirming.** capture.py logs the chosen action at the pie menu's queue
  call (`0x48ddcb`) and reads the result and the assigned UID at its return
  (`0x48ddd0`). `expect-queued` checks the first push on the requested
  person after the choice (a push whose person could not be read counts
  as that push). A refused push, an unreadable pushed action, an
  unexpected target, a UID that is zero or cannot be read, a UID equal to
  the one the action held before the call, or a UID that already
  confirmed an earlier push fails the step at once. The step looks for the assigned UID in the person's
  queue (`+0x820`) and running action (`+0xa48`). The UID also identifies
  a social whose target, routine, and menu changed. `taken.where` is
  `queue` or `active`.
- **Dialogs.** A modal dialog holds the update it shows in, so
  `answer-dialog` runs on the dialog stops. It presses once, like
  `answer.sh`. If the game misses the press, the step waits until the dialog
  is answered some other way (for example with `answer.sh`).
  A step that waits on memory (`wait`, `until`, aiming, the pie menu's
  waits) waits on update returns, so a dialog the scenario did not open
  (the carpool, a visitor) holds it until the dialog is answered: run
  captures with `--answer-stuck` for those (it answers from update `--answer-from`, 3 by default). The menu may have closed by
  then; `choose` presses an item only while the menu shows it highlighted
  under the same label.
- **Build and buy modes.** `expect-mode` reads the lot's mode word (lot
  `+0x36`: 0 in live mode, 1 in build mode, 2 in buy mode). In build and
  buy modes the lot update still returns,
  without advancing time, so the steps go on there. `expect-new-object`
  compares the registry's object pointers with those at the scenario's
  first update return (or at the last `expect-new-object`), less the
  objects removed since, so an object that reuses a sold object's ID or
  memory still counts as new. It logs each new object (ID, type, position,
  level, and the definition's bytes and the data words as the full state
  has them) and the budget (lot `+0x90`) before and after.

A failed step is logged and ends the scenario; the capture goes on. A
dialog that opens while a step waits for update returns ends a command's
settling; the command's exit code (and a shot's conversion) is checked at a
later stop, and the scenario is done only when every command has ended (a
`scenario` row with `status` done, or unfinished if the capture ends first).
A choice that pushes an action and then opens a dialog ends at the dialog
stop. Steps that read memory wait for the next update return. A
scenario cannot be resumed: `--scenario` with `--resume` is refused.

`input.jsonl` is the record to replay. A `queued` row holds the update it
falls in: `update` N with `in_update` false means the push came before lot
update N, after update N-1 returned. Its `action` holds the caller, the
target, the routine, the priority, the menu number, the arguments and the
flags. Each `queued` or `queued_unread` row has a `push` ID, starting at 1
and increasing for each push. The same ID appears on its `queue_result`
row, even when several pushes occur in one update. The result's `uid` is
the record's `+0x3c` after the call, read whether or not the call
accepted the push (a refused call may still have used a uid from the
counter). A replay must make every push, refused ones included, so the
counter and the queues come out as in the original; only pushes whose
`queue_result` has `accepted` true should end up held. `manifest.json`'s
`queued` list carries each push's `accepted` and `uid` when its return was
captured; a push with no `accepted` (the capture ended before the call
returned, or a capture made before results were logged) has an unknown
outcome. The other
rows log the steps, each guest command and when it ended, the hover
readings and the pie menus.

**Unverified.** Projection rotates by `0x6f00dc` on the 64x64 tile array
(`0x407704`), but does not subtract terrain elevation or upper-floor height
(aiming confirms through the picker). The dialog, panel and catalog places
are fixed in the scenario, not read from the screen. What the catalog shows
depends on the panel's last state: after a fresh boot, Seating opens on
chairs. A press that lands on the wrong spot of the buy panel can sell an
object.

```sh
python3 -B -m unittest discover -s tools/harness -p 'test_*.py'
```

- **Shots and the camera.** `shot` reads the camera at the update return
  before the window is saved and at the one after (`shot` rows in
  `input.jsonl`, and `shots` in `manifest.json`): the update, the tick, the
  zoom (0x6f00d8), the rotation (0x6f00dc), the screen position of tile
  (0, 0) (`origin`, 0x6f00d0 and 0x6f00d4), the floor shown (the view
  object's +0x18; the view object is the game object's +4) and the wall
  flags (its +0x48, walls down, and +0x49, cutaway), with `wall_mode` worked
  out from them. The window is read while the game runs between the two
  stops, so a shot is `exact` only when neither the tick nor the camera
  moved: pause the game, or shoot in buy or build mode, for a shot pinned to
  a tick. A dialog that shows while the shot runs leaves `after` unknown.
  `shot-dialog NAME [SECONDS]` is for a modal dialog, which holds the update
  it shows in (no update returns until it is answered): it waits for the
  dialog to show and saves the window SECONDS later (default 15; the game
  draws a dialog late; at most 60), with the camera and tick read at the
  show's stop (the tick there may be one past the last return's). It is not
  waited on, so an `answer-dialog` can follow it; the agent runs the press
  after the shot, so the dialog (and the capture) waits that long. Its
  `shot` row is written once the PNG is made, so a run that ends first logs
  none. Don't use it with `--answer-stuck` shorter than SECONDS: that may
  answer the dialog before the shot.
- **UserData snapshots.** `snapshot-userdata NAME [FOLDER...]` tars the
  UserData folders (default `UserData`) as they are on the guest's disk
  into `userdata/NAME.tar`, and logs a `userdata` row with each file's size
  and SHA-256 and the update and tick its command was handed over at. Take
  one before a trip, on the destination lot and back home, to see what the
  game wrote.
- **Dense saves around input.** With `--around N` and a scenario, an update
  in which a scenario command was handed to the guest or the pie menu pushed
  an action is saved too, with the N updates after it (`input`). Because the
  runner hands a command over at a return, the activity is seen, and saved,
  at the next return.

## Across lots: chained runs

A run captures one lot. A trip (a cab, a portal object) leaves the lot
and loads another, and the trip home loads the first again. To capture all
of it with no update missed, chain runs, one per lot:

- `--end-on-leave` keeps the lot update's entry a breakpoint, and ends the
  run at the first entry on another lot after the baseline (a `left_lot`
  event with that lot, the simulator and its tick and streams; `status.json`
  `state` `left`). It neither steps past that entry nor detaches: it clears
  its breakpoints and closes the connection (`Remote.abandon`), and QEMU
  keeps the guest stopped there.
- `--from-stop` starts a new run that deals with the stop the guest is at
  first, as a takeover does (a `from_stop` event). Started on the lot the
  guest stopped at (`--lot`), its baseline (`entry-0000`) is that entry.
  Started on another lot (the guest stopped on the neighborhood, lot 0),
  it waits for that lot's first entry as usual.
- `--handoff-file F`: when F appears, the run ends at the next entry on
  its own lot, the same way (a `handoff` event), so that a new run with
  `--from-stop` and a new scenario goes on from the next update. Use it to
  change the scenario as the game goes (the IDs of objects that appeared,
  the labels of a pie menu). F must not exist when the run starts.

If the state at the stop cannot be read, the run still ends there, with the
error in the event's `summary`; with `--end-on-leave`, an entry in the
game's process whose lot cannot be read ends the run too (`lot` null).
Presses `--answer-stuck` handed to the guest are cancelled when a run
hands off (a run that may be taken over with `--resume` leaves them). A
press the guest has already started (past its cancel check, before the key)
when the guest stops can still land in the next run: don't hand off while
an auto-answer is due. A run's scenario ends with it (`scenario`
`unfinished` if steps are left), and its commands the guest has not started
are taken back (renamed `.withdrawn`; a `commands_withdrawn` row), so none
runs after the capture, ahead of the next run's input.
Start the next run right after one ends: the guest waits, stopped, with no
time limit. Input that has to happen while no run is attached (a click on
a neighborhood map) goes through `guest.py click` once the next run is
attached and the guest runs again.

## Output

| Path | Contents |
| --- | --- |
| `entry-0000/` | The state at the entry of the first lot update on the lot. This is the state the load ends in, before tick 1. |
| `update-NNNN/` | The state at the end of lot update N, for the updates in `--full`. |
| `state.json.gz` | In both kinds of directory: the scheduler, the three random streams, the 64 globals, and every object with its frames (people with person data, motives and actions; doors, objects of type 8, with their portal costs as float bit patterns, `portal_bits`). |
| `full-state.json.gz` | In both kinds of directory: the registry, the neighborhood, and the object and animator pointers. |
| `pages.json.gz` | In both kinds of directory: the memory pages of the people and their animators. |
| `updates.jsonl` | One line per lot update: the tick, whether it was a full pass, the three random streams and the scheduler cursor; with `--around` or `--before-hour` also the clock, the date and the object count, and for a saved update why it was saved. |
| `events.jsonl` | The dialog functions passed (each record, its status and modal byte; a result also has `result`), the baseline, other stops, the game's identity (`game_identity`), the watch events, and with `--around` the objects that appeared or left (`objects_changed`), the hours turned (`hour_turned`) and the presses of `--answer-stuck` (`dialog_auto_answer`). |
| `dump-NNNN/` | With `--dump`: the user memory at the entry of lot update N. `ranges.json` lists the ranges (start, size, protection, file); `registers.json` holds the stop's registers and the stub's whole register packet. |
| `watch.jsonl` | With `--watch` or `--late-watch`: at each stop at a watchpoint from the baseline on, one line for each watch the stop matches, or one with no watch if it matches none, with the base the stop gives and the match (see above). |
| `status.json` | Progress, and `game_identity`: the digests `launch.sh` verified, or null if the game was not started by it. |
| `input-log.txt` | Every press made, with its time (written by `answer.sh`). |
| `input.jsonl` | With `--scenario`: the steps, the guest commands, the pie menus and every action the pie menu queued, each with its lot update (see Scripted input). |
| `input-shots/` | With `--scenario`: the `shot` and `shot-dialog` steps' screenshots. |
| `userdata/` | With `--scenario`: the `snapshot-userdata` steps' tars. |
| `manifest.json` | Written by `manifest.py` (see above). |
