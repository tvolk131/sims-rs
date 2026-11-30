"""Scripted input for a capture: point at objects, choose pie-menu entries, press keys.

capture.py runs a scenario with --scenario FILE --guest-dir DIR. The game is
only ever told things through the pointer and the keyboard: the commands are
xdotool calls that a small agent in the guest (guest/input-agent.sh) runs
against the game's window in Xvfb. QEMU's own input devices do not reach the
game, because the guest's X server is Xvfb, which reads no device. Every
check of what the game did is a read of guest memory at a lot-update stop.

A scenario is a text file, one step per line, words split as in a shell,
`#` starts a comment:

  until 5                      wait until lot update 5 has returned
  wait 10                      let 10 more lot updates return
  move X Y                     move the pointer (window coordinates)
  click X Y                    move there, rest, press and release the left button
  drag X1 Y1 X2 Y2             move to (X1, Y1), hold left button across midpoint to (X2, Y2), release
  answer-dialog X Y            wait for a dialog to show, then click X Y
  key KEYSYM                   press a key (an xdotool key name, e.g. F2)
  click-object ID              aim at object ID until the game's picker tool
                               reports it under the pointer, click, and keep
                               the pie menu only if its actions aim at ID
                               (else close it with Escape and aim again)
  choose LABEL                 click the open pie menu's entry LABEL (@N: the
                               N-th item, from 0); for an entry that opens a
                               submenu ("Talk..."), wait for the submenu and
                               log it, and choose again
  expect-queued PERSON [TARGET] [within N]
                               fail unless the pie menu pushed an action on
                               PERSON (aimed at object TARGET) within N updates
  shot NAME                    save the game window as <capture>/input-shots/NAME.png,
                               logging the camera and the tick before and after
  shot-dialog NAME [SECONDS]   wait for a dialog to show, then save the window
                               SECONDS (default 15, at most 60) later, while the
                               dialog holds the update; not waited on, so
                               answer-dialog can follow (it runs after the shot)
  snapshot-userdata NAME [FOLDER...]
                               copy the game's UserData folders (default UserData)
                               as they are on the guest's disk to
                               <capture>/userdata/NAME.tar, logging each file's digest
  press X Y                    press a button of the game's panels (the buy-mode
                               button, a catalog entry): rest, move over it, press
  expect-mode live|build|buy|N [within N]
                               fail unless the lot's mode word becomes N
  expect-new-object [within N] fail unless an object appears in the registry
                               (logs it and the budget's change)

Each step starts at a lot-update return, after the previous step ended. A
step that fails is logged, and the scenario stops there; the capture goes
on. Everything is logged to <capture>/input.jsonl with the lot update it
happened at (see `Runner`).

Memory layout read here (addresses in Sims.exe 1.91 as it runs, found with
Ghidra on the decrypted image and checked in the running game):

- The game object is the word at 0x6e48bc. Its +0x18 is the tool manager,
  whose first word points at 12 tools; tool 6 is the object picker
  (cObjPickerTool, vtable 0x667f1c; 0x51bb42 fetches it).
- Picker +0x2e (16 bits): the ID of the object under the pointer (0x48c834
  sets it from the pointer moves).
- Picker +0x58: the open pie menu's entries, a pointer to a vector
  (begin, end) of 0x28-byte records: +0 the label (begin, end, capacity of
  its characters), +0x14 nonzero for an entry that opens a submenu, +0x24
  the action it queues. +0x64 is the index of the first shown entry: the
  pie's item i is entry i + (+0x64). +0xe4 is the pie window the menu is
  in; a submenu opens in the people panel's other window.
- The people panel (cWinPeople) is the word at 0x6f3b2c. Its +0xdc and
  +0xe0 are the two pie menus (cTSPieMenu, vtable 0x674b54) it draws.
  Pie +0x13c, +0x140: the menu window's origin on the screen; +0xd4: the
  highlighted item (-1 for none); +0x190: the items, a vector of 0x28-byte
  records: +0 the label, +0x10 enabled, +0x14 angle (float), +0x18 x,
  +0x1c y, +0x20 width, +0x24 height, relative to the origin (hit test at
  0x5eb7c9).
- The house view: zoom at 0x6f00d8, rotation at 0x6f00dc, the screen
  position of tile (0, 0) at 0x6f00d0 and 0x6f00d4. The view object is the
  word at the game object's +4: its +0x18 is the floor shown (1 or 2), +0x48
  the walls-down flag and +0x49 the cutaway flag (`read_camera`). 0x4b3c88 puts a tile (a, b, level) at
  x = (a - b) * (8 << zoom) + x0, y = (a + b) * (4 << zoom) + y0, minus a
  level height above level 1. An object's position is at +0xf4 and +0xf8
  in sixteenths of a tile; a = (+0xf8) / 16, b = (+0xf4) / 16, rotated on
  the 64x64 tile array (0x407704) by the quarter turns at 0x6f00dc.
  Terrain elevation and upper-floor height are not subtracted here; aiming
  always confirms through the picker.
- The lot (the lot update's ecx at entry, ebx at return): +0x36 the mode
  (0 live, 1 build, 2 buy), +0x90 the budget, signed, +0xb0 the registry,
  whose +0x18..+0x1c are the object slots. In build and buy modes the lot
  update still runs (without advancing time), so the runner goes on there.
- 0x48ddcb is the call in the pie menu's select handler (0x48dd67) that
  pushes the chosen action onto the person's queue (0x45d20b): edi (= ecx)
  is the person, esi the pushed record. At 0x45d30d (0x45d2f6 in the
  social path), the call to 0x41f158 increments the counter at 0x6e4904
  and writes the uid to the pushed record itself at +0x3c. At the queue
  call's return (0x48ddd0), al says whether the push was accepted.
"""
import json
import re
import shlex
import shutil
import struct
import time
from pathlib import Path

GAME = 0x6e48bc
PEOPLE_PANEL = 0x6f3b2c
VIEW_ZOOM, VIEW_X0, VIEW_Y0, VIEW_ROTATION = 0x6f00d8, 0x6f00d0, 0x6f00d4, 0x6f00dc
VIEWER_LEVEL, VIEWER_WALLS_DOWN, VIEWER_CUTAWAY = 0x18, 0x48, 0x49
SIM_TICK = 0x98  # the simulator's tick (capture.py's Memory.summary)
GAME_DIR = '/root/installer-prefix/drive_c/Program Files/Maxis/The Sims'  # where launch.sh puts UserData
USERDATA_FOLDERS = ('UserData',) + tuple(f'UserData{i}' for i in range(2, 9))
QUEUE_PUSH = 0x48ddcb
QUEUE_RESULT = 0x48ddd0
ACTIVE_ACTION = 0xa48  # a person's running action (0x44 bytes); the queue is at +0x820
ACTION_UID = 0x3c
PICKER_TOOL = 6
PICKER_ACTIVE_PIE = 0xe4  # the pie window the picker's menu is in (a submenu's, once one opens)
WINDOW = '0xe00013'

STEPS = {
    'until': (1, 1), 'wait': (1, 1), 'move': (2, 2), 'click': (2, 2), 'drag': (4, 4), 'answer-dialog': (2, 2),
    'key': (1, 1), 'click-object': (1, 1), 'choose': (1, 1), 'expect-queued': (1, 4), 'shot': (1, 1),
    'press': (2, 2), 'expect-mode': (1, 3), 'expect-new-object': (0, 2), 'snapshot-userdata': (1, 9),
    'shot-dialog': (1, 2),
}
# The lot's mode word (sim +0x36), as read in the running game: 0 in live
# mode, 1 in build mode, 2 in buy mode.
MODES = {'live': 0, 'build': 1, 'buy': 2}


class ScenarioError(ValueError):
    pass


class StepFailed(RuntimeError):
    pass


def parse_scenario(text):
    """The steps of a scenario: [dict(line=, text=, op=, args=[...])]."""
    steps = []
    shots = set()
    for n, raw in enumerate(text.splitlines(), 1):
        words = shlex.split(raw, comments=True)
        if not words:
            continue
        op, args = words[0], words[1:]
        if op not in STEPS:
            raise ScenarioError(f'line {n}: unknown step {op!r}')
        lo, hi = STEPS[op]
        if not lo <= len(args) <= hi:
            raise ScenarioError(f'line {n}: {op} takes {lo} to {hi} arguments')
        step = dict(line=n, text=raw.strip(), op=op)
        try:
            if op in ('until', 'wait', 'click-object'):
                step['args'] = [int(args[0])]
            elif op in ('move', 'click', 'answer-dialog', 'press'):
                x, y = int(args[0]), int(args[1])
                if x < 0 or y < 0:
                    raise ScenarioError(f'line {n}: {op} coordinates must be non-negative')
                step['args'] = [x, y]
            elif op == 'drag':
                coords = [int(a) for a in args]
                if any(v < 0 for v in coords):
                    raise ScenarioError(f'line {n}: drag coordinates must be non-negative')
                step['args'] = coords
            elif op == 'expect-queued':
                person, target, within = int(args[0]), None, 100
                rest = args[1:]
                if rest and rest[0] != 'within':
                    target, rest = int(rest[0]), rest[1:]
                if rest:
                    if len(rest) != 2 or rest[0] != 'within':
                        raise ScenarioError(f'line {n}: expect-queued PERSON [TARGET] [within N]')
                    within = int(rest[1])
                step['args'] = [person, target, within]
            elif op in ('expect-mode', 'expect-new-object'):
                rest, args_out = list(args), []
                if op == 'expect-mode':
                    name = rest.pop(0)
                    args_out.append(MODES[name] if name in MODES else int(name))
                within = 200
                if rest:
                    if len(rest) != 2 or rest[0] != 'within':
                        raise ScenarioError(f'line {n}: {op} ... [within N]')
                    within = int(rest[1])
                step['args'] = args_out + [within]
            elif op == 'shot-dialog':
                delay = int(args[1]) if len(args) > 1 else 15
                if not 0 <= delay <= 60:  # the dialog holds the capture (and later input) that long
                    raise ScenarioError(f'line {n}: shot-dialog waits 0 to 60 seconds')
                step['args'] = [args[0], delay]
            elif op == 'snapshot-userdata':
                folders = list(dict.fromkeys(args[1:])) or ['UserData']
                bad = [f for f in folders if f not in USERDATA_FOLDERS]
                if bad:
                    raise ScenarioError(f'line {n}: not a UserData folder: {bad[0]!r}')
                step['args'] = [args[0], folders]
            else:
                step['args'] = [args[0]]
        except ValueError as e:
            if isinstance(e, ScenarioError):
                raise
            raise ScenarioError(f'line {n}: {e}') from None
        if op in ('shot', 'shot-dialog', 'snapshot-userdata'):  # each has its own file in guest and capture
            if not re.fullmatch(r'[A-Za-z0-9_-]+', args[0]):  # ASCII: file names on any disk
                raise ScenarioError(f'line {n}: bad name {args[0]!r}')
            kind = 'snapshot' if op == 'snapshot-userdata' else 'shot'
            # Compared without case: the capture may be on a disk that does not tell `a` from `A`.
            if (kind, args[0].lower()) in shots:
                raise ScenarioError(f'line {n}: a {kind} named {args[0]!r} is taken already')
            shots.add((kind, args[0].lower()))
        steps.append(step)
    return steps


# Pointer and key commands (run by the guest agent).

def move_command(x, y, window=WINDOW):
    """Move the pointer to (x, y) in the window, then one pixel over: the game
    acts on a pointer that has moved over a place, not one that jumped there."""
    pre_x = x - 1 if x > 0 else 1
    return f'xdotool mousemove --window {window} {pre_x} {y} sleep 0.2 mousemove --window {window} {x} {y}'


# A press on the house view or a pie menu is held while lot updates return.
# capture.py holds the game still for seconds at each stop; a short press
# (down and up 0.3 s apart) can fall inside one stop, and the game, which
# reads the button between frames, then never sees it down. Seen twice: a
# press on the porch bench and one on the bookcase, each with the picker on
# the object, opened no pie menu in 200 updates. The settling counts the
# update return at which the press is seen to have ended, so at least
# HOLD_UPDATES - 1 whole updates run with the button down.
HOLD_UPDATES = 3

# A pie menu is built over a few updates, and a read in the middle can follow
# one of its pointers before the game has set it (an unmapped page, or an
# address below 0x10000). Such a read is retried at the next update, up to
# this many times, before the step fails with its error.
MENU_SETTLE_UPDATES = 10


def press_down_command():
    return 'xdotool mousedown 1'


def press_up_command():
    return 'xdotool mouseup 1'


def dialog_press_command(x, y, window=WINDOW):
    """A press on a dialog's button, as answer.sh makes it: the game takes it
    only after the pointer has rested and then moved over the button."""
    return (f'xdotool windowfocus --sync {window} sleep 3 mousemove --window {window} {x} {y} sleep 4 '
            f'mousemove --window {window} {x + 2} {y} sleep 2 mousedown 1 sleep 3 mouseup 1')


def key_command(keysym):
    if not keysym.replace('_', '').isalnum():
        raise ScenarioError(f'not a key name: {keysym!r}')
    return f'xdotool key {keysym}'


def shot_command(window, guest_path):
    return f'xwd -id {window} -silent -out {shlex.quote(guest_path)}'


def snapshot_command(folders, guest_path):
    """Copy UserData folders as they are on the guest's disk into one tar (written
    beside, then renamed, so the host never sees half of it)."""
    names = ' '.join(shlex.quote(f) for f in folders)
    part, path = shlex.quote(guest_path + '.part'), shlex.quote(guest_path)
    return f'sync && tar -C {shlex.quote(GAME_DIR)} -cf {part} {names} && mv {part} {path}'


def tar_digests(path):
    """[{name, size, sha256}] of the regular files in a tar, in its order. A
    file tar stored as a hard link to an earlier one gets that file's digest
    and `link`, the name it links to."""
    import hashlib
    import tarfile
    out, by_name = [], {}
    with tarfile.open(path) as tar:
        for member in tar:
            if member.isfile():
                data = tar.extractfile(member).read()
                row = dict(name=member.name, size=member.size, sha256=hashlib.sha256(data).hexdigest())
            elif member.islnk() and member.linkname in by_name:
                target = by_name[member.linkname]
                row = dict(name=member.name, size=target['size'], sha256=target['sha256'], link=member.linkname)
            else:
                continue
            by_name[member.name] = row
            out.append(row)
    return out


# Projection and aiming.

LOT_TILES = 64  # the lot's rotation array is 64x64 tiles (0x407704)


def rotate_fine(a, b, rotation):
    """Rotate fine tile coordinates (a = +0xf8, b = +0xf4, 16 units per tile)
    by quarter turns `rotation` (0..3) on the 64x64 lot array (0x407704)."""
    m = LOT_TILES * 16
    r = rotation & 3
    if r == 1:
        return m - b, a
    if r == 2:
        return m - a, m - b
    if r == 3:
        return b, m - a
    return a, b


def project(position, view):
    """The screen point of an object's position (the +0xf4, +0xf8 words), in the
    house view described by view = dict(zoom, x0, y0[, rotation])."""
    a, b = rotate_fine(position[1], position[0], view.get('rotation', 0))
    z = view['zoom']
    return ((a - b) * (8 << z)) // 16 + view['x0'], ((a + b) * (4 << z)) // 16 + view['y0']


def aim_points(x, y, zoom):
    """Where to look for an object anchored at (x, y): from just above the anchor
    upward (sprites stand above their anchor), then a little to each side."""
    scale = 1 << zoom
    out = []
    for dx in (0, -4, 4):
        for dy in (-4, -10, -16, -22, -28, -34, -40, 2):
            out.append((x + dx * scale, y + dy * scale))
    return out


def clamp(point, width=800, height=600):
    return min(max(point[0], 1), width - 2), min(max(point[1], 1), height - 2)


# Reading the game (all reads).

def signed(v):
    return struct.unpack('<i', struct.pack('<I', v))[0]


def read_string(m, p):
    """A label: three words (begin, end, capacity) of single-byte characters."""
    begin, end = m.word(p), m.word(p + 4)
    if not begin or end <= begin or end - begin > 256:
        raise MemoryError(f'invalid label {begin:#x}..{end:#x}')
    label = m.read(begin, end - begin).split(b'\0')[0].decode('latin-1')
    if not label:
        raise MemoryError(f'empty label at {begin:#x}')
    return label


def read_view(m):
    return dict(zoom=m.word(VIEW_ZOOM), rotation=m.word(VIEW_ROTATION),
                x0=signed(m.word(VIEW_X0)), y0=signed(m.word(VIEW_Y0)))


def wall_mode(walls_down, cutaway):
    """The panel's wall mode from the view's two flags."""
    return 'down' if walls_down else 'cutaway' if cutaway else 'up'


def read_camera(m):
    """The house view's camera as the game holds it: zoom, rotation, the screen
    position of tile (0, 0) (`origin`), the floor shown and the wall flags."""
    view = read_view(m)
    out = dict(zoom=view['zoom'], rotation=view['rotation'], origin=[view['x0'], view['y0']])
    viewer = m.word(m.word(GAME) + 4)
    if not viewer:
        return dict(out, level=None, walls_down=None, cutaway=None, wall_mode=None)
    walls_down, cutaway = m.byte(viewer + VIEWER_WALLS_DOWN), m.byte(viewer + VIEWER_CUTAWAY)
    return dict(out, level=signed(m.word(viewer + VIEWER_LEVEL)), walls_down=walls_down, cutaway=cutaway,
                wall_mode=wall_mode(walls_down, cutaway))


def camera_or_error(m):
    if m is None:
        return dict(error='no memory read yet')
    try:
        return read_camera(m)
    except Exception as e:  # logging a shot's camera must never fail the step
        return dict(error=f'{type(e).__name__}: {e}')


def dialog_moment(m, sim, update):
    """The tick and the camera at a dialog_show stop inside lot update `update`,
    which the dialog holds (neither moves until it is answered). The tick is the
    simulator's at the stop, which may already be one past the last return's."""
    try:
        tick = m.word(sim + SIM_TICK) if sim else None
    except Exception:
        tick = None
    return dict(update=None, in_update=update, tick=tick, camera=camera_or_error(m))


def shot_exact(before, after):
    """True if the shot shows a known moment: the tick did not move and the
    camera read the same at both ends; None if an end is not known (a dialog cut
    the wait short, or it could not be read). Only the ends are compared."""
    if after is None or before['tick'] is None or after['tick'] is None:
        return None
    if any('error' in c or None in c.values() for c in (before['camera'], after['camera'])):
        return None  # unread, or read without the view (no floor or wall flags)
    return before['tick'] == after['tick'] and before['camera'] == after['camera']


def picker(m):
    return m.word(m.word(m.word(m.word(GAME) + 0x18)) + PICKER_TOOL * 4)


def read_hover(m):
    return m.half(picker(m) + 0x2e)


def entry_vector(m):
    """The picker's entry vector: its pointer and its begin (a new menu rebuilds it)."""
    vec = m.word(picker(m) + 0x58)
    return (vec, m.word(vec) if vec else 0)


def shows_entries(pie, entries, first):
    """Whether the pie window shows these entries (from `first` on): its
    items are drawn from the picker's entries, under the same labels."""
    if first < 0:
        return False
    labels = [it['label'] for it in pie['items']]
    return labels == [e['label'] for e in entries[first:first + len(labels)]]


def first_shown(m):
    """The picker entry shown as the pie's item 0 (a long menu is paged)."""
    return signed(m.word(picker(m) + 0x64))


def read_entries(m):
    """The open pie menu's entries as the picker holds them."""
    p = picker(m)
    vec = m.word(p + 0x58)
    if not vec:
        return []
    begin, end = m.word(vec), m.word(vec + 4)
    if begin == end:
        if begin and begin < 0x10000:
            raise MemoryError(f'invalid entry vector {begin:#x}..{end:#x}')
        return []
    if not begin or end < begin or (end - begin) % 0x28 or end - begin > 0x28 * 64:
        raise MemoryError(f'invalid entry vector {begin:#x}..{end:#x}')
    out = []
    for q in range(begin, end, 0x28):
        label = read_string(m, q)
        submenu = m.byte(q + 0x14)
        action = m.word(q + 0x24)
        if not submenu and not action:
            raise MemoryError(f'missing action for entry {label!r}')
        out.append(dict(label=label, submenu=submenu, action=action))
    return out


def read_pie(m):
    """The pie menu on the screen, or None: dict(pointer, origin, highlighted, items)
    with items [dict(label, enabled, x, y, w, h)] in screen coordinates. A
    submenu opens in the panel's other window while the parent keeps its
    items, so only the picker's active window (+0xe4) is read when it is one
    of the two (an active window showing no items is no menu, never the
    parent's); either window, when the picker names neither."""
    panel = m.word(PEOPLE_PANEL)
    if not panel:
        return None
    pies = [m.word(panel + off) for off in (0xdc, 0xe0)]
    active = m.word(picker(m) + PICKER_ACTIVE_PIE)
    if active and active in pies:
        pies = [active]
    err = None
    for pie in pies:
        if not pie:
            continue
        try:
            begin, end = m.word(pie + 0x190), m.word(pie + 0x194)
            if begin == end:
                if begin and begin < 0x10000:
                    raise MemoryError(f'invalid pie items {begin:#x}..{end:#x}')
                continue
            if not begin or end < begin or (end - begin) % 0x28 or end - begin > 0x28 * 64:
                raise MemoryError(f'invalid pie items {begin:#x}..{end:#x}')
            ox, oy = signed(m.word(pie + 0x13c)), signed(m.word(pie + 0x140))
            items = []
            for q in range(begin, end, 0x28):
                x, y, w, h = (signed(v) for v in m.words(q + 0x18, 4))
                items.append(dict(label=read_string(m, q), enabled=m.byte(q + 0x10), x=ox + x, y=oy + y, w=w, h=h))
            return dict(pointer=pie, origin=[ox, oy], highlighted=signed(m.word(pie + 0xd4)), items=items)
        except MemoryError as e:
            err = err or e
    if err is not None:
        raise err
    return None


def menu_rows(m, entries):
    """The pie's entries as logged: label, submenu flag and the action each
    entry would push (read from the guest)."""
    rows = []
    for e in entries:
        row = dict(label=e['label'], submenu=e['submenu'])
        if e['action']:
            row['action'] = m.action(e['action'])
        elif not e['submenu']:
            raise MemoryError(f'missing action for entry {e["label"]!r}')
        rows.append(row)
    return rows


def find_object(m, sim, oid):
    """The pointer of the object with ID oid in the lot's registry, or 0."""
    reg = m.word(sim + 0xb0)
    for q in range(m.word(reg + 0x18), m.word(reg + 0x1c), 4):
        p = m.word(q)
        if p and m.object_id(p) == oid:
            return p
    return 0


def object_slots(m, sim):
    """The object pointers in the lot's registry: one read of its slot
    vector, cheap enough for every update return."""
    reg = m.word(sim + 0xb0)
    first, end = m.word(reg + 0x18), m.word(reg + 0x1c)
    if not (first <= end and end - first <= 131072 and (end - first) % 4 == 0):
        raise MemoryError(f'registry slots {first:#x}..{end:#x}')
    return {p for p in m.words(first, (end - first) // 4) if p}


def placed_object(m, p):
    """What a replay needs to place object p: its ID, its type, its position
    and level, its definition (0xa6 bytes) and its 72 data words, read as
    capture.py's full state reads them, so a replay can decode them the same
    way. Which bytes hold the GUID and the facing is not checked here."""
    definition = m.word(p + 0x118)
    return dict(id=m.object_id(p), pointer=p, type=m.half(definition + 0x12), position=object_position(m, p),
                level=m.byte(p + 0xfe), definition=m.read(definition, 0xa6).hex(), data=m.words(p + 0x4a, 72, 2))


def read_mode(m, sim):
    return m.half(sim + 0x36)


def read_budget(m, sim):
    return signed(m.word(sim + 0x90))


def object_position(m, p):
    return [signed(v) for v in m.words(p + 0xf4, 2)]


def selected_person(m, sim):
    """The ID of the selected person (object flags +0x114 bit 1, as 0x4456e4 finds it), or None."""
    reg = m.word(sim + 0xb0)
    for q in range(m.word(reg + 0x18), m.word(reg + 0x1c), 4):
        p = m.word(q)
        if p and m.half(m.word(p + 0x118) + 0x12) == 2 and m.word(p + 0x114) & 2:
            return m.object_id(p)
    return None


def queue_slots(m, person):
    first, end = m.word(person + 0xa40), m.word(person + 0xa44)
    if (end - first) & 0xffffffff > 8:
        return []
    return [person + 0x820 + (i & 7) * 0x44 for i in range(first, end)]


def check_window(window):
    """The window ID as xdotool takes it; anything else is refused, since it
    goes into guest shell commands."""
    if not re.fullmatch(r'0x[0-9a-fA-F]{1,8}|[0-9]{1,10}', str(window)):
        raise ScenarioError(f'not an X window ID: {window!r}')
    return str(window)


def match_item(items, label):
    """The index of the item whose label is label (case and surrounding space ignored), or None.
    `@N` is the N-th item (from 0), for a menu whose labels are not known ahead."""
    if re.fullmatch(r'@[0-9]+', label):
        n = int(label[1:])
        return n if n < len(items) else None
    want = label.strip().lower()
    for i, item in enumerate(items):
        if item['label'].strip().lower() == want:
            return i
    return None


# The guest agent.

class Agent:
    """Hands commands to guest/input-agent.sh through <share>/input."""

    def __init__(self, share, window=WINDOW):
        self.share = Path(share)
        self.dir = self.share / 'input'
        self.window = check_window(window)
        self.n = 0

    def numbered(self):
        """The highest command number used in the input folder (as .cmd,
        claimed as .run, or ended as .done)."""
        return max([int(p.stem) for p in self.dir.iterdir() if p.stem.isdigit()] + [0])

    def start(self):
        """Start the agent in the guest, unless one already answers. Returns
        True if one was asked to start. A second agent is harmless: it exits
        while a live one holds the agent's lock, and each command is claimed
        by a rename, so only one agent runs it."""
        self.dir.mkdir(exist_ok=True)
        self.n = self.numbered()
        if (self.dir / 'agent.pid').exists() and self.alive():
            return False
        source = Path(__file__).parent / 'guest' / 'input-agent.sh'
        (self.share / 'input-agent.sh').write_text(source.read_text())
        from guest import submit  # reserves the job number (other processes hand the guest jobs too)
        submit(self.share, 'sh /research/input-agent.sh\n')
        return True

    def alive(self, seconds=5):
        """True if an agent runs a probe command within `seconds` (the pid
        file outlives a guest restart, so it alone proves nothing)."""
        n = self.submit('true')
        end = time.time() + seconds
        while time.time() < end:
            if self.result(n) is not None:
                return True
            time.sleep(0.1)
        return False

    def submit(self, command):
        self.n += 1
        tmp = self.dir / f'{self.n:05d}.tmp'
        tmp.write_text(command + '\n')
        tmp.rename(self.dir / f'{self.n:05d}.cmd')
        return self.n

    def withdraw(self, n):
        """Take back command n if the agent has not claimed it: 'withdrawn' if it
        will not run, 'running' if the agent claimed it, 'ended' if it ended. (The
        agent claims a command by the same kind of rename, so only one wins.)"""
        if self.result(n) is not None:
            return 'ended'
        try:
            (self.dir / f'{n:05d}.cmd').rename(self.dir / f'{n:05d}.withdrawn')
            return 'withdrawn'
        except FileNotFoundError:
            if self.result(n) is not None:
                return 'ended'
            return 'withdrawn' if (self.dir / f'{n:05d}.withdrawn').exists() else 'running'

    def result(self, n):
        """None while command n runs, else its exit code."""
        done = self.dir / f'{n:05d}.done'
        if not done.exists():
            return None
        text = done.read_text().strip()
        return int(text) if text else None


# The scenario runner.

class Job:
    """Yielded by a step: run this command in the guest, then wait `settle`
    lot updates after it ended."""

    def __init__(self, kind, command, settle=3, wait=True, **info):
        self.kind, self.command, self.settle, self.wait, self.info = kind, command, settle, wait, info


class Event:
    """Yielded by a step: wait until capture.py has reported more than `after`
    dialog stops of this kind (dialog_show, dialog_result, dialog_read). A
    modal dialog holds the lot update it shows in, so these waits are driven
    by the dialog stops, not by update returns."""

    def __init__(self, kind, after):
        self.kind, self.after = kind, after


class Fresh:
    """Yielded by a step before it reads guest memory: go on at once if the
    runner's memory was read at this update return, else at the next one.
    (At a dialog stop, the memory the runner holds is an older stop's.)"""


class Updates:
    """Yielded by a step: let n more lot updates return."""

    def __init__(self, n):
        self.n = n


class UntilPush:
    """Yielded by a step: go on at the next update return, or at the first
    stop of any kind (a dialog stop too) once more than `pushes` queue pushes
    have been seen. A choice can push and then open a modal dialog, which
    stops update returns."""

    def __init__(self, pushes):
        self.pushes = pushes


class Runner:
    """Runs a scenario from capture.py's stops.

    capture.py calls on_update(update, m, sim) at the return of every lot
    update on the lot (update is the number of updates returned so far),
    on_queue_push(update, in_update, m, regs) at QUEUE_PUSH (update is the
    number of the lot update that comes next), on_queue_result(m, regs) at
    QUEUE_RESULT, and on_dialog(kind, update) for the dialog stops. m reads
    guest memory.

    input.jsonl rows (each has `kind`, `update` and `time`):
      step     a step started, ended (`status` done) or failed (`error`).
      command  a command handed to the guest: `what` (move, press, key, shot),
               `x`, `y` or `key`, and the command.
      command_ended  the stop at which its end was seen, with its exit `code`.
      command_wait_ended  a dialog showed while the step waited on the
               command: the step went on (its end is still checked later).
      hover    the object under the pointer after a move during aiming.
      pie      the pie menu after it opened or before a choice: its items
               and the picker's entries (label, submenu, action).
      menu_unreadable  a pie-menu memory read hit an unmapped or low address
               mid-build and will be retried at the next lot update (up to
               MENU_SETTLE_UPDATES times before failing the step).
      queued   the action the pie menu pushed on a person, read at the push.
               `update` N means before lot update N (`in_update` false) or
               inside it (true). Replay every push (refused ones included,
               since they may advance the UID counter) before update N; only
               pushes whose `queue_result` has `accepted` true should end up
               held.
      queued_unread  a push whose person or action could not be read.
      queue_result  the return of the queue call, with `accepted` and the
               assigned `uid` if readable. `push` pairs this row with its
               `queued` or `queued_unread` row, starting at 1 per scenario.
      mode     expect-mode saw the mode.
      placed   expect-new-object's new objects (ID, pointer, type, position,
               level, the definition's 0xa6 bytes and the 72 data words)
               with the budget before and after and the cost.
      taken    expect-queued found the pushed action on the person: `where`
               is queue or active, including for converted socials. The
               row holds its `uid` and the person's active action and queue
               at that update return, or an error if decoding failed.
      scenario `status` done (every step and command ended) or unfinished
               (the capture ended first, with the commands still unchecked).
    """

    def __init__(self, steps, agent, log_path, shots_dir=None, guest_share='/research', userdata_dir=None):
        self.steps = steps
        self.agent = agent
        self.log = open(log_path, 'a')
        self.shots_dir = Path(shots_dir) if shots_dir else None
        self.userdata_dir = Path(userdata_dir) if userdata_dir else None
        self.activity = 0  # commands handed to the guest and pushes seen (capture.py's --around input)
        self.tick_now = None  # the tick at the last update return
        self.submitted = {}  # id -> command row: the commands handed to the guest and not yet seen to end
        self.shown_moment = None  # the moment (see moment()) at the last dialog_show stop
        self.last_job = None  # the row of the last command handed to the guest
        self.guest_share = guest_share
        self.index = 0
        self.gen = None
        self.waiting = None  # ('job', n, settle, seen, row), ('updates', left), ('event', kind, after),
        #                      ('fresh',), ('push', pushes) or ('drain',)
        self.pushes = []
        self.push_cursor = 0  # pushes before it were matched by an expect-queued
        self.pending_pushes = {}  # pie menu stack frame -> push waiting for its result
        self.taken_uids = set()  # a queued or running action can confirm only one push
        self.fresh = False  # self.m was read at this update return (not at a dialog stop)
        self.unchecked = []  # (n, row): commands whose exit code is still to be checked
        self.held = None  # the info of a held press whose release is not yet submitted
        self.releasing = None  # (n, info): an in-flight release; restored to self.held if it fails
        self.dialogs = []
        self.finished = False
        self.failed = None
        self.update = 0
        self.m = None
        self.sim = None
        # (object pointers, budget), for expect-new-object: the registry at the
        # scenario's first update return or the last expect-new-object, less
        # the objects removed since (so a pointer or ID used again is new).
        self.known = None

    def close(self, handed_off=False):
        """End the scenario with the capture. Commands the agent has not started are
        taken back, so none runs after the capture (a run that hands off leaves the
        guest stopped, and the next run's input would come after them)."""
        withdrawn, running = [], []
        try:
            for n, row in list(self.submitted.items()):
                if self.releasing and self.releasing[0] == n:
                    continue  # a release is owed whatever happens
                try:
                    state = self.agent.withdraw(n)
                except Exception as e:  # one command must not keep the others (or the release) back
                    self.note(kind='withdraw_failed', id=n, error=f'{type(e).__name__}: {e}')
                    continue
                if state == 'withdrawn':
                    withdrawn.append(n)
                elif state == 'running':
                    running.append(n)
                else:  # ended since the last stop: keep its picture or archive
                    self.unchecked = [u for u in self.unchecked if u[0] != n]
                    if row.get('what') == 'shot':
                        row['row_owed'] = True  # its step never goes on to write the row
                    try:
                        self.ended(n, row)
                    except Exception as e:
                        self.note(kind='ended_at_close_failed', id=n, error=f'{type(e).__name__}: {e}')
        finally:
            try:
                if self.held is None and self.releasing is not None:
                    n, info = self.releasing
                    if self.agent.result(n):
                        self.held = info
                        self.releasing = None
            finally:
                self.let_go('capture ended')
        if withdrawn or running:
            self.write(kind='commands_withdrawn', withdrawn=withdrawn, running=running, handed_off=handed_off)
        if not self.finished:
            self.write(kind='scenario', status='unfinished', index=self.index,
                       unchecked=[n for n, _ in self.unchecked if n not in withdrawn],
                       withdrawn=withdrawn, handed_off=handed_off)
        self.log.close()

    def note(self, **row):
        """write(), for a row that must not stop what is being cleaned up."""
        try:
            self.write(**row)
        except Exception:
            pass

    def write(self, **row):
        row.setdefault('update', self.update)
        row['time'] = time.time()
        self.log.write(json.dumps(row, default=str) + '\n')
        self.log.flush()

    # Calls from capture.py.

    def on_queue_push(self, update, in_update, m, regs):
        self.activity += 1
        person, action = regs['edi'], regs['esi']
        row = dict(kind='queued', update=update, in_update=in_update, push=len(self.pushes) + 1,
                   person=None, action_pointer=action, step=self.index)
        try:
            row['person'] = m.object_id(person)
            row['action'] = m.action(action)
        except Exception as e:  # reading the push must never end the capture
            row.update(kind='queued_unread', person_pointer=person, error=f'{type(e).__name__}: {e}')
        self.pending_pushes[regs['ebp']] = row
        self.pushes.append(row)  # a choice goes on even if the push was unreadable
        self.write(**row)

    def on_queue_result(self, m, regs):
        push = self.pending_pushes.pop(regs['ebp'], None)
        if push is None:
            return
        push['accepted'] = bool(regs['eax'] & 0xff)
        push['uid'] = None
        try:  # read even when refused: the game may give the uid before it finds the queue full
            push['uid'] = m.word(push['action_pointer'] + ACTION_UID) or None
        except Exception:  # the return may be readable even when the uid is not
            pass
        self.write(kind='queue_result', push=push['push'], person=push['person'],
                   accepted=push['accepted'], uid=push['uid'], pushed_update=push['update'])

    def on_dialog(self, kind, update, m=None, sim=None, regs=None):
        """A dialog stop. A modal dialog holds the lot update it shows in, so
        no update returns until it is answered. So here a command's end is
        checked but no settling is counted, and a dialog that shows while a
        command settles ends the settling: if the command has not ended yet,
        its exit code is checked at a later stop (the agent runs commands in
        order, so a later press still comes after it; a shot's file is
        converted then). Memory is not read here (see Fresh), except at a show:
        m (read at this stop) gives the tick and the camera a dialog shot is
        logged with."""
        self.dialogs.append((kind, update))
        self.fresh = False
        if kind == 'dialog_show' and m is not None:
            self.shown_moment = dialog_moment(m, sim, update)
        if self.finished:
            return
        try:
            if kind == 'dialog_show' and self.waiting and self.waiting[0] == 'job':
                _, n, settle, seen, row = self.waiting
                if seen is None and self.agent.result(n) is None:
                    self.unchecked.append((n, row))
                elif seen is None and not self.ended(n, row):
                    return
                self.write(kind='command_wait_ended', id=n, reason='dialog_show', in_update=update)
                self.waiting = None
            if self.waiting and self.waiting[0] not in ('event', 'job', 'push', 'drain'):
                return
            self.tick(at_update=False)
        except Exception as e:
            self.fail(f'{type(e).__name__}: {e}')

    def count(self, kind):
        return sum(1 for d in self.dialogs if d[0] == kind)

    def on_update(self, update, m, sim, tick=None):
        self.update, self.m, self.sim, self.tick_now = update, m, sim, tick
        self.fresh = True
        if self.finished:
            return
        try:
            slots = object_slots(m, sim)
            if self.known is None:
                self.known = (slots, read_budget(m, sim))
            else:
                self.known = (self.known[0] & slots, self.known[1])
            self.tick(at_update=True)
        except Exception as e:  # a scenario must never end the capture
            self.fail(f'{type(e).__name__}: {e}')

    def ended(self, n, row):
        """Log command n's end; False (and the scenario failed) if it failed."""
        self.submitted.pop(n, None)
        code = self.agent.result(n)
        self.write(kind='command_ended', id=n, code=code, what=row['what'])
        releasing = self.releasing
        if releasing and releasing[0] == n:
            self.releasing = None
        if code:
            if releasing and releasing[0] == n:
                self.held = releasing[1]
            # The step that handed it over: a command checked late (a dialog cut its wait short) ends
            # after its step did.
            self.fail(f'guest command {n} ({row["what"]}) failed with {code}', index=row.get('step'))
            return False
        if row['what'] == 'shot':
            local = self.agent.dir / f'shot-{row["name"]}.xwd'
            self.shots_dir.mkdir(exist_ok=True)
            from guest import xwd_to_png
            xwd_to_png(local, self.shots_dir / f'{row["name"]}.png')
            local.unlink()
            if row.get('dialog') or row.get('row_owed'):  # logged only now: no row names a picture not made
                self.write(kind='shot', name=row['name'], file=f'input-shots/{row["name"]}.png',
                           before=row['moment'], after=None, dialog=row.get('dialog'), exact=None,
                           command_update=row['update'])
        elif row['what'] == 'snapshot':
            local = self.agent.dir / f'userdata-{row["name"]}.tar'
            self.userdata_dir.mkdir(exist_ok=True)
            kept = self.userdata_dir / f'{row["name"]}.tar'
            shutil.move(local, kept)  # the capture may be on another volume than the share
            self.write(kind='userdata', name=row['name'], folders=row['folders'], file=str(kept),
                       command_update=row.get('update'), command_tick=row.get('tick'), files=tar_digests(kept))
        return True

    def tick(self, at_update=True):
        for item in list(self.unchecked):
            if self.agent.result(item[0]) is not None:
                self.unchecked.remove(item)
                if not self.ended(*item):
                    return
        if self.waiting:
            kind = self.waiting[0]
            if kind == 'job':
                _, n, settle, seen, row = self.waiting
                if seen is None:
                    if self.agent.result(n) is None:
                        return
                    if not self.ended(n, row):
                        return
                    seen = 0
                if seen < settle:
                    if at_update:
                        seen += 1
                    if seen < settle:
                        self.waiting = ('job', n, settle, seen, row)
                        return
            elif kind == 'event':
                if self.count(self.waiting[1]) <= self.waiting[2]:
                    return
            elif kind == 'fresh':
                if not self.fresh:
                    return
            elif kind == 'push':
                if not at_update and len(self.pushes) <= self.waiting[1]:
                    return
            elif kind == 'drain':
                if self.unchecked:
                    return
            else:
                left = self.waiting[1] - 1
                if left > 0:
                    self.waiting = ('updates', left)
                    return
            self.waiting = None
        self.advance()

    # Stepping.

    def advance(self):
        while not self.finished and not self.waiting:
            if self.gen is None and self.index >= len(self.steps):
                if self.unchecked:  # a dialog cut a command's wait short: see its end first
                    self.waiting = ('drain',)
                    return
                self.finished = True
                self.write(kind='scenario', status='done')
                return
            if self.gen is None:
                step = self.steps[self.index]
                self.write(kind='step', status='start', index=self.index, line=step['line'], text=step['text'])
                self.gen = getattr(self, 'step_' + step['op'].replace('-', '_'))(*step['args'])
                send = None
            else:
                send = self.m
            try:
                want = self.gen.send(send) if send is not None else next(self.gen)
            except StopIteration:
                self.write(kind='step', status='done', index=self.index)
                self.gen = None
                self.index += 1
                continue
            except (StepFailed, MemoryError) as e:
                self.fail(str(e))
                return
            if isinstance(want, Job):
                n = self.agent.submit(want.command)  # if it raises, the step fails (and let_go retries a release)
                self.activity += 1
                if want.command == press_down_command():
                    self.held = want.info
                    self.releasing = None
                elif want.command == press_up_command():
                    self.releasing = (n, want.info)
                    self.held = None
                row = dict(kind='command', id=n, update=self.update, what=want.kind, command=want.command,
                           step=self.index, **want.info)
                self.submitted[n] = self.last_job = row
                self.write(**row)
                if want.wait:
                    self.waiting = ('job', n, want.settle, None, row)
                else:  # not waited on, but its exit code is still checked
                    self.unchecked.append((n, row))
            elif isinstance(want, Event):
                self.waiting = ('event', want.kind, want.after)
            elif isinstance(want, Fresh):
                if not self.fresh:
                    self.waiting = ('fresh',)
            elif isinstance(want, Updates):
                if want.n > 0:
                    self.waiting = ('updates', want.n)
            elif isinstance(want, UntilPush):
                if len(self.pushes) <= want.pushes:
                    self.waiting = ('push', want.pushes)
            else:
                raise TypeError(want)

    def fail(self, error, index=None):
        """End the scenario; index is the failed step's (default the current one)."""
        self.failed = error
        self.finished = True
        self.gen = None
        self.write(kind='step', status='failed', index=self.index if index is None else index, error=error)
        self.let_go('step failed')

    def let_go(self, reason):
        """Let the button go if a held press's release was never submitted (the
        step failed, or the capture ended, while it was down). Its exit code is
        not checked: no stop is left to check it at. If the submission fails,
        the release is still owed and the next call tries again."""
        if self.held is None:
            return
        info = self.held
        try:
            n = self.agent.submit(press_up_command())
        except Exception as e:  # letting go must never end the capture
            self.write(kind='release_failed', reason=reason, error=f'{type(e).__name__}: {e}', **info)
            return
        self.held = None
        self.write(kind='command', id=n, what='release', command=press_up_command(), reason=reason, **info)

    # The steps. Each is a generator; after each yield self.m reads the game at
    # the update return where the wait ended.

    def step_until(self, n):
        while self.update < n:
            yield Updates(1)

    def step_wait(self, n):
        yield Updates(n)

    def step_move(self, x, y):
        yield Job('move', move_command(x, y, self.agent.window), x=x, y=y)

    def step_click(self, x, y):
        yield Job('move', move_command(x, y, self.agent.window), x=x, y=y)
        yield from self.held_press(x=x, y=y)

    def step_drag(self, x1, y1, x2, y2):
        shows = self.count('dialog_show')
        yield Job('move', move_command(x1, y1, self.agent.window), x=x1, y=y1)
        if self.count('dialog_show') > shows:
            return
        cur = (x1, y1)
        yield Job('press', press_down_command(), settle=HOLD_UPDATES, x=x1, y=y1)
        if (x2, y2) != (x1, y1) and self.count('dialog_show') == shows:
            mx, my = (x1 + x2) // 2, (y1 + y2) // 2
            if (mx, my) not in ((x1, y1), (x2, y2)):
                cur = (mx, my)
                yield Job('move', move_command(mx, my, self.agent.window), settle=HOLD_UPDATES, x=mx, y=my)
            if self.count('dialog_show') == shows:
                cur = (x2, y2)
                yield Job('move', move_command(x2, y2, self.agent.window), settle=HOLD_UPDATES, x=x2, y=y2)
        yield Job('release', press_up_command(), wait=False, x=cur[0], y=cur[1])

    def held_press(self, **info):
        """Press the left button where the pointer is, keep it down until
        HOLD_UPDATES lot updates have returned, then let it go. The release
        is not waited on (its exit code is still checked): the press can open
        a modal dialog, which stops update returns, and the agent runs
        commands in order, so a later press still comes after the release."""
        yield Job('press', press_down_command(), settle=HOLD_UPDATES, **info)
        yield Job('release', press_up_command(), wait=False, **info)

    def step_answer_dialog(self, x, y):
        """Wait for a dialog to be up, press (x, y) once, and wait for the
        dialog's result. The press is not waited on: no update returns while
        a modal dialog is up. If the game misses the press, the step waits
        until the dialog is answered some other way (answer.sh)."""
        shows, results = self.count('dialog_show'), self.count('dialog_result')
        if shows <= results:
            yield Event('dialog_show', shows)
        results = self.count('dialog_result')
        yield Job('press', dialog_press_command(x, y, self.agent.window), wait=False, x=x, y=y)
        yield Event('dialog_result', results)

    def step_press(self, x, y):
        """A press on a button of the game's panels (as on a dialog's)."""
        yield Job('press', dialog_press_command(x, y, self.agent.window), x=x, y=y)

    def step_expect_mode(self, mode, within):
        yield Fresh()
        start = self.update
        while read_mode(self.m, self.sim) != mode:
            if self.update - start >= within:
                raise StepFailed(f'mode is {read_mode(self.m, self.sim)}, not {mode}, after {within} updates')
            yield Updates(1)
        self.write(kind='mode', mode=mode)

    def step_expect_new_object(self, within):
        """Wait for objects that were not in the registry at the scenario's
        first update return (or the last expect-new-object), and log them
        with the budget then and now."""
        yield Fresh()
        start = self.update
        while True:
            known, budget = self.known
            slots = object_slots(self.m, self.sim)
            new = slots - known
            if new:
                rows = sorted((placed_object(self.m, p) for p in new), key=lambda o: o['id'])
                now = read_budget(self.m, self.sim)
                self.write(kind='placed', objects=rows, budget_before=budget, budget=now, cost=budget - now)
                self.known = (slots, now)
                return
            if self.update - start >= within:
                raise StepFailed(f'no new object within {within} updates')
            yield Updates(1)

    def step_key(self, keysym):
        yield Job('key', key_command(keysym), key=keysym)

    def step_shot(self, name):
        if not self.shots_dir:
            raise StepFailed('shot needs a capture directory')
        if not re.fullmatch(r'[A-Za-z0-9_-]+', name):
            raise StepFailed(f'bad shot name {name!r}')
        guest = f'{self.guest_share}/input/shot-{name}.xwd'
        yield Fresh()
        before = self.moment()
        # The PNG is made when the command is seen to end (Runner.ended).
        yield Job('shot', shot_command(self.agent.window, guest), settle=1, name=name,
                  tick=before['tick'], moment=before)
        # The window is read while the game runs between two stops: the picture is of a moment between
        # `before` and `after`. With the game paused (or in buy or build mode) the tick stands still. A
        # dialog that shows while the shot runs ends the wait at its stop (no update returns while it is
        # up): `after` is then not known.
        if not self.fresh and self.last_job['id'] in self.submitted:
            # A dialog ended the wait before the shot did: its row is written when the PNG is made
            # (Runner.ended), so a shot the capture ends first (or takes back) names no picture.
            self.last_job['row_owed'] = True
            return
        after = self.moment() if self.fresh else None
        self.write(kind='shot', name=name, file=f'input-shots/{name}.png', before=before, after=after,
                   exact=shot_exact(before, after))

    def step_shot_dialog(self, name, delay):
        """A shot of a modal dialog. No update returns while it is up, so the shot
        is taken `delay` seconds after the show (the game draws it late) and is not
        waited on; the camera and the tick are those at the show's stop (the dialog
        holds the update, so neither moves until it is answered)."""
        if not self.shots_dir:
            raise StepFailed('shot needs a capture directory')
        shows, results = self.count('dialog_show'), self.count('dialog_result')
        if shows <= results:
            yield Event('dialog_show', shows)
        at = self.shown_moment or dict(update=None, in_update=None, tick=None,
                                       camera=dict(error='no dialog_show stop was read'))
        guest = f'{self.guest_share}/input/shot-{name}.xwd'
        # The `shot` row is written when the PNG is made (Runner.ended), not here.
        yield Job('shot', f'sleep {delay} && ' + shot_command(self.agent.window, guest), wait=False, name=name,
                  tick=at['tick'], dialog=True, moment=at)

    def moment(self):
        """The update, the tick and the camera at this update return."""
        return dict(update=self.update, tick=self.tick_now, camera=camera_or_error(self.m))

    def step_snapshot_userdata(self, name, folders):
        if not self.userdata_dir:
            raise StepFailed('snapshot-userdata needs a capture directory')
        guest = f'{self.guest_share}/input/userdata-{name}.tar'
        yield Fresh()
        # The tar is moved into the capture and its files' digests logged when it ends (Runner.ended).
        yield Job('snapshot', snapshot_command(folders, guest), settle=1, name=name, folders=folders,
                  tick=self.tick_now)

    def step_click_object(self, oid):
        """Aim, press, and accept the pie menu only if its actions are aimed at
        oid. The picker's hover lags the pointer (the game takes pointer moves
        late), so it only says when to press; the pie menu's actions say what
        was clicked. A menu for something else is closed and the next aim
        point tried."""
        tried = []
        for attempt in range(len(aim_points(0, 0, 0))):
            yield Fresh()
            p = find_object(self.m, self.sim, oid)
            if not p:
                raise StepFailed(f'no object {oid}')
            view = read_view(self.m)
            anchor = project(object_position(self.m, p), view)
            point = clamp(aim_points(*anchor, view['zoom'])[attempt])
            yield Job('move', move_command(*point, self.agent.window), x=point[0], y=point[1],
                      aim=oid, anchor=anchor)
            yield Fresh()
            hover = yield from self.steady_hover()
            self.write(kind='hover', x=point[0], y=point[1], object=hover, want=oid)
            tried.append((point, hover))
            if hover != oid:
                continue
            yield from self.held_press(x=point[0], y=point[1], object=oid)
            yield Fresh()
            if not (yield from self.wait_entries(200)):
                raise StepFailed(f'no pie menu opened on object {oid}')
            pie, entries, _, _, rows = yield from self.wait_pie(60)
            if not pie or not entries or rows is None:
                raise StepFailed(f'no pie menu opened on object {oid}')
            targets = self.log_pie(pie, rows)
            if not targets or oid in targets:
                return
            self.write(kind='wrong_menu', want=oid, targets=sorted(targets))
            yield from self.close_pie()
        raise StepFailed(f'object {oid} was never clicked: {tried}')

    def steady_hover(self, reads=3, most=40):
        """The picker's hover once it reads the same `reads` times in a row."""
        last, same = None, 0
        for _ in range(most):
            hover = read_hover(self.m)
            same = same + 1 if hover == last else 1
            last = hover
            if same >= reads:
                break
            yield Updates(1)
        return last

    def poll_menu(self, read, ready, most):
        """Poll `read(self.m)` for at most `most` update waits until `ready(v)`
        holds, returning `(True, v)` or `(False, last)`. A `MemoryError` from a
        half-built pie menu logs `menu_unreadable` and retries on the next
        update, failing after `MENU_SETTLE_UPDATES` consecutive retries or when
        no wait remains."""
        misses, last = 0, None
        for step in range(most + 1):
            try:
                value = read(self.m)
                misses, last = 0, value
                if ready(value):
                    return True, value
            except MemoryError as e:
                if misses == MENU_SETTLE_UPDATES or step == most:
                    raise
                misses += 1
                self.write(kind='menu_unreadable', error=str(e), miss=misses)
            if step < most:
                yield Updates(1)
        return False, last

    def wait_pie(self, most):
        """Wait for the pie window to show the picker's current entries (from
        first_shown on, with readable actions), or for the picker's entries to
        disappear."""
        def read_state(m):
            pie, entries, first, vec = read_pie(m), read_entries(m), first_shown(m), entry_vector(m)
            ready = bool(pie and entries and shows_entries(pie, entries, first))
            rows = menu_rows(m, entries) if ready else None
            return pie, entries, first, vec, rows

        _, value = yield from self.poll_menu(
            read_state,
            lambda v: not v[1] or v[4] is not None,
            most,
        )
        return value

    def wait_entries(self, most):
        ok, entries = yield from self.poll_menu(read_entries, bool, most)
        return entries if ok else []

    def close_pie(self):
        yield Job('key', key_command('Escape'), key='Escape')
        yield Fresh()
        ok, _ = yield from self.poll_menu(read_entries, lambda e: not e, 200)
        if not ok:
            raise StepFailed('the pie menu did not close')

    def log_pie(self, pie, rows):
        self.write(kind='pie', items=pie and pie['items'], origin=pie and pie['origin'], entries=rows)
        return {r['action']['target'] for r in rows if 'action' in r}

    def step_choose(self, label):
        yield Fresh()
        pie, entries, first, vector, rows = yield from self.wait_pie(60)
        if not pie or not entries:
            raise StepFailed('no pie menu is open')
        if rows is None:
            raise StepFailed('pie menu does not match picker entries')
        i = match_item(pie['items'], label)
        if i is None:
            raise StepFailed(f'no entry {label!r} in {[it["label"] for it in pie["items"]]}')
        pushes = len(self.pushes)
        self.push_cursor = pushes  # expect-queued looks only at what this choice pushes
        k = i + first
        want_action = rows[k].get('action')
        if entries[k]['submenu']:
            yield from self.open_submenu(pie, i, label, entries, first, vector, want_action, pushes)
            return
        yield from self.press_entry(pie, i, label, entries, first, vector, want_action)
        misses = 0
        for step in range(201):
            if len(self.pushes) > pushes:  # known without reading memory (a dialog may be up)
                return
            yield Fresh()
            try:
                if not read_entries(self.m):
                    return
                misses = 0
            except MemoryError as e:
                if misses == MENU_SETTLE_UPDATES or step == 200:
                    raise
                misses += 1
                self.write(kind='menu_unreadable', error=str(e), miss=misses)
            if step < 200:
                yield UntilPush(pushes)
        raise StepFailed(f'choosing {label!r} did nothing')

    def press_entry(self, pie, i, label, entries, first, vector, want_action=None):
        """Move onto the pie's item i, wait until the game highlights it on the
        same menu, and press it."""
        item = pie['items'][i]
        want_entry = entries[i + first]
        point = clamp((item['x'] + item['w'] // 2, item['y'] + item['h'] // 2))
        yield Job('move', move_command(*point, self.agent.window), x=point[0], y=point[1], entry=label)
        yield Fresh()

        def read_highlight(m):
            shown = read_pie(m)
            if not shown or shown['pointer'] != pie['pointer']:
                return shown, False
            cur_entries = read_entries(m)
            cur_first = first_shown(m)
            cur_vec = entry_vector(m)
            if (cur_vec != vector or cur_first != first or not shows_entries(shown, cur_entries, cur_first)
                    or not (0 <= i + first < len(cur_entries)) or cur_entries[i + first] != want_entry):
                return shown, False
            if want_action is not None and m.action(cur_entries[i + first]['action']) != want_action:
                return shown, False
            highlighted = shown['highlighted'] == i < len(shown['items']) and shown['items'][i]['label'] == item['label']
            return shown, highlighted

        ok, last = yield from self.poll_menu(read_highlight, lambda v: v[1], 60)
        if not ok:
            shown = last[0] if last else None
            raise StepFailed(f'entry {label!r} ({i}) is not highlighted: {shown and shown["highlighted"]}')
        yield from self.held_press(x=point[0], y=point[1], entry=label)

    def open_submenu(self, pie, i, label, entries, first, vector, want_action, pushes):
        """Press the entry i that opens a submenu ("Talk...") and wait for the
        picker's entries to become the submenu's; log that pie. The next
        `choose` picks from it. Nothing is pushed by this press (if a same-label
        leaf unexpectedly pushes an action, return immediately so a modal dialog
        is not stalled)."""
        before_labels = [e['label'] for e in entries]
        yield from self.press_entry(pie, i, label, entries, first, vector, want_action)
        misses = 0
        last_entries = entries
        for step in range(201):  # the menu may be empty for a moment between the two
            if len(self.pushes) > pushes:  # known without reading memory (a dialog may be up)
                return
            yield Fresh()
            try:
                cur, shown, cur_first, cur_vec = (
                    read_entries(self.m), read_pie(self.m), first_shown(self.m), entry_vector(self.m)
                )
                ready = bool(
                    cur and shown and shows_entries(shown, cur, cur_first)
                    and (shown['pointer'] != pie['pointer'] or [e['label'] for e in cur] != before_labels)
                    and (cur_vec != vector or cur != entries)
                )
                rows = menu_rows(self.m, cur) if ready else None
                misses, last_entries = 0, cur
                if rows is not None:
                    self.log_pie(shown, rows)
                    return
            except MemoryError as e:
                if misses == MENU_SETTLE_UPDATES or step == 200:
                    raise
                misses += 1
                self.write(kind='menu_unreadable', error=str(e), miss=misses)
            if step < 200:
                yield UntilPush(pushes)
        if not last_entries:
            raise StepFailed(f'the pie menu closed when {label!r} was chosen, and no submenu opened')
        raise StepFailed(f'choosing {label!r} did not open its submenu')

    def step_expect_queued(self, person, target, within):
        """Check the first push on person, then wait for the person to hold
        that action, queued or already running."""
        yield Fresh()
        start = self.update
        push = None
        while True:
            if push is None:
                for i in range(self.push_cursor, len(self.pushes)):
                    r = self.pushes[i]
                    # Only pie choices are logged, so a push whose person could not be read
                    # may be this one: it is checked (and fails) rather than passed over.
                    if r['person'] in (person, None):
                        push, self.push_cursor = r, i + 1
                        break
            uid = push.get('uid') if push else None
            if push:
                accepted = push.get('accepted')
                if accepted is False:
                    raise StepFailed(f'the game did not queue the action pushed on {person} (its queue call returned 0)')
                if push['kind'] == 'queued_unread':
                    on = person if push['person'] is not None else f'{person} (or another person)'
                    raise StepFailed(f'the action pushed on {on} could not be read ({push["error"]})')
                pushed_target = push['action']['target']
                if target is not None and pushed_target != target:
                    raise StepFailed(f'the action pushed on {person} aimed at {pushed_target} (expected {target})')
                if accepted and not uid:
                    raise StepFailed(f'the uid the game gave the action pushed on {person} could not be read')
                if uid and uid == push['action']['uid']:
                    raise StepFailed(f'the action pushed on {person} returned with the uid it had before the call ({uid})')
                if uid and uid in self.taken_uids:
                    raise StepFailed(f'uid {uid}, given to the action pushed on {person}, already confirmed an earlier push')
            p = uid and find_object(self.m, self.sim, person)
            if p:
                active, queue = p + ACTIVE_ACTION, queue_slots(self.m, p)
                for where, addr in [('active', active)] + [('queue', q) for q in queue]:
                    if self.m.word(addr + ACTION_UID) != uid:
                        continue
                    self.taken_uids.add(uid)
                    row = dict(kind='taken', person=person, where=where, uid=uid, pushed_update=push['update'])
                    try:
                        row['active'] = self.m.action(active)
                        row['queue'] = [self.m.action(q) for q in queue]
                    except Exception as e:
                        row['error'] = f'{type(e).__name__}: {e}'
                    self.write(**row)
                    return
            if self.update - start >= within:
                if push and 'accepted' not in push:
                    raise StepFailed(f'the queue call for the action pushed on {person} was never seen to return '
                                     f'within {within} updates')
                if push:
                    raise StepFailed(f'the action pushed on {person} (uid {push["uid"]}) was in neither its queue '
                                     f'nor its active action within {within} updates')
                raise StepFailed(f'no action was queued on {person} within {within} updates')
            yield Updates(1)
