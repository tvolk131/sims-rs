//! The HIT virtual machine: runs sound events and mixes their samples.
//!
//! A [`SoundEvent::Play`] finds its HOT event, whose kind says what to do
//! with its track (see Events, below); most start a *thread*: the
//! track's HIT routine, run for one object. A
//! thread has its own registers, a call stack and a loop point; it starts
//! notes (samples of a patch) and waits for them, for a time, or for a
//! register condition. *(code)* Every 20 ms ([`TIMER_FRAMES`] = 441 frames
//! at [`RATE`], 50 Hz, `0x572fc3` → `0x572fd6` → `0x57cf37`), the player
//! increments its HIT clock (`[hit + 0x58]`) and runs every unheld running
//! thread (`0x57d7cd`: one fade step, instructions while `wake != 0 &&
//! hit_clock >= wake`, and timed `note` auto-stop), then mixes the playing
//! notes into stereo 16-bit PCM at [`RATE`] ([`Player::render`] gives its
//! mono mix). Ambience scores update once per [`BLOCK`] (64 frames, ~2.9 ms).
//!
//! Where the instructions' meanings come from. Marked *(code)*: the
//! original's own code, read from a memory image of the running game
//! (never written, not traced at run time). The register names are the
//! HSM files' own. The rest follows public notes (FreeSO's HIT player,
//! the Niotso wiki) and what the install's programs need.
//!
//! - Registers below 100 belong to a thread; 100 and above are globals
//!   shared by every thread (`SimSpeed` is 100). A new thread's `patch`
//!   register (50) holds its track's patch. *(code)* `arg1` to `arg3`
//!   (registers 1 to 3) hold the arguments it was started with, whatever
//!   the track's argument kind (0x57d9cb): the first is the object that
//!   started it, which routines pass to `getsrcdatafield`
//!   ([`crate::sources`]). A track a script starts (`play_trk`) gets
//!   the caller's own `arg1` to `arg3` (0x57f1f2). A fresh start also
//!   writes `extvol` and `pan` from the arguments as the argument kind
//!   says (0x57db01): `arg1` and `arg2` for `kArgsVolPan`, `arg2` and
//!   `arg3` for `kArgsIdVolPan`.
//! - *(code)* The registers in [`DEFAULTS`] start as the original's
//!   default register bank holds them, then `vol` (18) and `duckpri` (25)
//!   take the HOT track's volume and duck priority; every other starts
//!   at 0.
//! - *(code)* Every register write sets the written thread's comparison
//!   flags from the value; `cmp a, b` sets them from `a - b` and `test r`
//!   from `r`. The `if` branches test them.
//! - *(code)* Writing `target` (53) with a registered track number
//!   (0x57e023 → 0x573312) sends this thread's later reads and writes of
//!   registers other than 53 to that track, and on through that track's
//!   own `target`; 0, its own track, or an unregistered number sends them
//!   back here (0x57de57). When the destination track has stopped, writes
//!   still go to that stopped track rather than falling back to the
//!   caller (with `fade_on` forced to 0 at 0x57e059..0x57e064), and once
//!   that track starts again the link reaches it again.
//! - *(code)* `main_duckpri` (123) is a request per thread: the global
//!   holds the largest, and a thread's request goes as soon as it ends.
//! - *(code)* Volume, pan and pitch: see [`crate::levels`]. Each note
//!   plays at its thread's levels, updated after the threads run in each
//!   block and on placement or volume changes (the original updates them
//!   as registers change). A sample plays at the rate
//!   its pitch sets, whatever its own rate.
//! - *(code)* `note` (0x57e145..0x57e18d) reads key and duration (in 20 ms
//!   HIT ticks), arms `[esi + 0x194] = [hit + 0x58] + duration` (auto-stopped
//!   at the end of `0x57d7cd`, `0x57d929..0x57d951`), and starts the patch in
//!   register 50; `note_on` (0x57e17f → 0x57f595 → 0x58015a) starts the patch
//!   in register 50 on the track's single active voice without writing
//!   back to its operand register; `note_off` (0x57e192 → 0x5801a0) stops
//!   that voice unconditionally; `wait_samp` (0x57e468 → 0x57e6bd) polls every
//!   `POLL_TICKS` (2) timer ticks (40 ms) until the track's active note ends.
//! - *(code)* `end` (and `return`, 0x57e3ee) returns from a `call`, or
//!   with an empty call stack calls fade-out-and-kill (0x57edc8 → vtable
//!   +0x34, 0x57dca3): with no note playing it kills the track at once
//!   (0x57dd3e); with a note still playing it fades `extvol` to 0 at
//!   speed 100 and keeps the track running until the fade ends, while the
//!   run loop (0x57d8b3) goes on at the next byte because nothing moves
//!   the wait deadline. (No program in the install has a `return`,
//!   against 2,504 calls, and no routine in the install reaches `end`
//!   with a note still playing.)
//! - *(code)* `set_loop` marks the next instruction; `loop` (0x57ee33) jumps
//!   back to it (or to the routine's start when nothing was marked) in the
//!   same tick with no implicit wait (the looping generic routine is
//!   `note_on v1; wait_samp; loop`).
//! - *(code)* The `smart_*` instructions work on the track's current smart
//!   list (`player/smart.rs`): its own, which every fresh start
//!   empties and points it back at, or a sound table's list
//!   `smart_setlist` names, shared with every track and kind 53 event
//!   naming it. `smart_add` and `smart_remove` (35, 36) add and remove
//!   the register's value, `smart_removeall` (37) empties the list,
//!   `smart_setcrit` (38) fixes how many choices it keeps from coming
//!   back, and `smart_choose` (39) writes a choice through `target`,
//!   drawn with the player's own random numbers. Each stops the track on
//!   register 0 or past 127, `smart_choose` on an empty list, and
//!   `smart_setlist` on a list ID no sound table defines.
//! - *(code)* `chain_patch` (83, 0x57e116) chains a patch as kind 53 does.
//!   While the track's note still plays, the patch is queued after it
//!   and the script goes on, even when no such patch exists (the
//!   missing patch is reported and nothing is queued). Otherwise the
//!   patch is written to `patch` through `target` and the track's own
//!   note starts; there, a patch or track ID that is neither registered
//!   nor 0, or a note that does not start, stops the track.
//! - *(code)* `wait r` (0x57e42d..0x57e459) sets the thread's wake tick to
//!   `hit_clock + r` (20 ms HIT ticks; `r == 0` continues in the same tick);
//!   the `wait` comparisons (`waiteq..waitle`, 0x57e48a..0x57e6cd) poll every
//!   `POLL_TICKS` (2) timer ticks (40 ms) until their condition holds.
//! - *(code)* Sequence groups. A group is a slot holding the track number
//!   that last claimed it. `seqgroup_return g` claims group `g` and ends
//!   its own thread if another track held it. `seqgroup_kill g` claims it
//!   too; if another track held it, that track's newest thread ends at
//!   once when its `extvol` is 0, and otherwise starts fading `extvol` at
//!   speed 200 (unless it already is) while this thread runs the
//!   instruction again `POLL_TICKS` (2) timer ticks (40 ms) later
//!   (0x57efc0..0x57efd2). Slots are never cleared when a thread
//!   ends (only [`SoundEvent::StopAll`] clears them here). `seqgroup_trkid
//!   g, r` writes group `g`'s holder to `r`.
//! - *(code)* A fade moves register `fade_var` toward `fade_dest` by
//!   `fade_speed` once per 20 ms timer tick (0x57d7ff..0x57d868), before the
//!   thread's instructions, and reads and writes it through `target`.
//!
//! Events. *(code)* Every kind goes through the original's dispatcher
//! (0x573617) with the event's track and three arguments: each is the
//! event's own number when not 0, else the caller's (the object for the
//! first, 0 for the others). [`kind`] lists them; ported are:
//!
//! - 1, play: starts the track (or refreshes it, when it runs), and lets
//!   it go. Only when the track's arguments are
//!   `kArgsIdVolPan`, its object is recorded as an *instance* of the
//!   track, and the track's `extvol` and `pan` are set from where all its
//!   objects are ([`crate::placement`]; 0x573756, 0x5737b3); an object
//!   of 0 starts nothing.
//!   A track with no running thread loses its stale instances first.
//! - 18, fade: fades the track's `extvol` to 0 (see [`Player::play_from`]
//!   for the speed), ending it after when the third argument says so.
//! - 19, `radio_next_song`: stops the radio tracks' notes.
//! - 20, kill all; 23, kill an object's instances (what
//!   [`SoundEvent::StopObject`] does); 105, kill the instances of every
//!   object above 0. Killing an instance lets go of its track: a track no
//!   object still has fades out at speed 100 and ends, or ends at once
//!   when it has no note playing (0x57dca3). Kill all also stops every
//!   ambient score.
//! - 21, pause, and 22, unpause ([`SoundEvent::Pause`] and
//!   [`SoundEvent::Unpause`], what the game sends): a pause holds every
//!   track that runs or plays, but for the interface's clicks, the speed
//!   buttons and the main music loop ([`PAUSE_SPARES`]), stops the day and
//!   night loop and pauses the live ambience; an unpause (while sound is
//!   active) lets them all go on from where they were, updates the day and
//!   night loop, and lets `MainMusicLoop` go. See [`Player::pause`] and
//!   [`Player::unpause`].
//! - 25, sound active ([`Player::set_active`], 0x573c64): what the
//!   original's `WM_ACTIVATEAPP` handler sends when the window loses or
//!   regains focus (0x4f7608 → 0x4f76d5). Inactive sound skips kind 1,
//!   holds kind 30 starts, suppresses unpause's resume, stops the day and
//!   night loop, and pauses all ambience scores in live mode. Turning it
//!   back on starts a 100-update volume-nudge countdown (`+0x114`,
//!   0x573019, 0x574701), resumes if unpaused (or in neighbourhood mode),
//!   and lets `MainMusicLoop` go.
//! - 30, `kTurnOnTv` (radios too): kills the object's instances, then
//!   records the object as an instance of the track (even 0), starts it
//!   and sets its `extvol` and `pan` as kind 1 does.
//! - 53, `kSequenceTrackHitList`: picks a patch from a hit list and
//!   chains it to the note the track is playing, to start with no gap
//!   when that one ends; with no note playing, starts it.
//! - 52, `kSetAmbienceMode`: makes a score current and starts it,
//!   stopping the one before (see [`crate::ambience`] and
//!   [`Player::add_scores`]); a mode with no score stops the current one.
//! - 36, `kSetMusicMode`: changes the music for the game's mode, then
//!   the ambience and the day and night loop (see `Player::set_music_mode`).
//! - 37, 38, 39: effects, music and voice volume sliders
//!   ([`Player::set_fx_volume_step`], [`Player::set_music_volume_step`],
//!   [`Player::set_vox_volume_step`], 0x57408f..0x574136): map slider
//!   steps `0..=10` through [`VOLUME_STEPS`] (0x67156c) to groups 1, 2
//!   and 3; kind 37 also sets every ambience score's volume and runs the
//!   day and night loop update (0x5741b7 → 0x574978).
//! - 43, `kPlayPiano`: starts the piano (track [`PIANO`]) where its
//!   object is, and the skill track [`PIANO_SKILL`] (see
//!   `Player::play_piano`).
//!
//! The game's code also calls kind 33 when the camera moves: it places
//! every track again from where its objects are now, moves the
//! ambience's cursor from the camera and the hour, and updates the day
//! and night loop (`nite_loop` 2985 or `BeachLoop` 68259, 0x574978)
//! ([`Player::camera_moved`]; the cursor alone is
//! [`Player::set_ambience_view`]). The scores'
//! voices mix with the notes, at the effects group's volume.
//!
//! The radio, television and music hit lists are built from directories
//! (see [`crate::stations`] and [`Player::add_stations`]). An MP3 is
//! resampled to [`RATE`] when loaded, so at pitch 3600 it plays at its
//! own speed. *(code)* The original's MP3 source reports the file's own
//! rate (0x5f7faf, from the rate table 0x67606c; 44,100 Hz in the
//! install), and its buffer starts at that rate. A pitch sets an absolute
//! rate, `22050 * 2^((pitch - 3600) / 1200)` (0x57ffba, 22,050.0 at
//! 0x671d50), through the voice (vtable 0x6763e0 +0x8c, 0x5facef) to the
//! buffer's `SetFrequency` (0x5f96b4, clamped to 100..100,000), whatever
//! the source's rate. Whether a note playing an MP3 has its pitch set,
//! which would play a 44.1 kHz song an octave low, is not settled here;
//! the port plays it at its own speed.
//!
//! *(code)* The original has one track object per track number, shared
//! by every object playing it; here a track runs one thread at most. A
//! start of a track whose thread runs starts no second one: it refreshes
//! that one, and starts it anew only when its `interrupt` is set (see
//! `Player::start`). An object letting go of a track that others still
//! have leaves it playing, placed again from where they are (0x5746d9).
//! When a script reaches `end` (or `return`) with nothing to return to
//! while a note is still playing (0x57e3ee → 0x57edc8, vtable +0x34,
//! 0x57dca3), the track stays running, fades `extvol` to 0 at speed 100
//! (writing the fade registers through `target` and setting its own
//! kill-after-fade flag at +0x1cf), and continues executing at the next
//! byte in the run loop (0x57d8b3) because nothing moves the wait
//! deadline. A start during that fade still sees the track running,
//! clears the fade, and reads `interrupt`. If execution runs past the
//! end of the program buffer (where the original would read past its
//! heap buffer), this player faults and stops the thread and its notes.
//! Kinds not ported (pausing, reloading, and the sound object calls only
//! the game's code makes) are reported as faults; kinds whose case does
//! nothing for sound are ignored.
//!
//! **Unverified** against the original at run time: all of the above.
//! *(code)* Kind 1 checks a limit of [`VOICES`] running track objects
//! before it starts anything (0x574a87): see [`VOICES`] and [`VOICE_CUT`].
//! *(code)* A note's pitch adds the patch object's own `pitch` register,
//! less 3600 (0x57f71d): a patch's registers start unset (0x80000000,
//! 0x57bec8), which reads as the default 3600 (0x57bf71 → 0x5802a0), and
//! no `[Patch]` field writes one (0x57b33b). **Kept:** a script that
//! points `target` at a patch could write it; this player takes it as
//! 3600. *(code)* A track group's own volume (+0xc0 of the group object,
//! 0x57bde7, 0x57be6b) starts at 1024 and only the three sliders set it
//! (0x5740a7, 0x574125 → 0x57c0ea), which is
//! [`Player::set_group_volume`].
//! *(code)* `seqgroup_wait`, `add_to_group` and `remove_from_group` do
//! nothing and take no operands (0x57f408); `error` and `assert` fade the
//! track out and kill it (0x57edc8, 0x57edad), even inside a call;
//! `max` (45) writes the smaller of a register and a number and `min`
//! (46) the larger, the other way round from their names (0x57ed67,
//! 0x57ed21). `test1` to `test4` (58 to 61, 0x57f379..0x57f3f2) are
//! decoded but not ported: a thread that reaches one ends with a fault.
//! They are a debug voice: `test1` makes one global voice of patch 251,
//! which no install module registers (the original dereferences the
//! failed lookup), and plays it; `test2` to `test4` set its pitch to
//! 3600, 4100 and 4624. No event in the install reaches them.
//! `setll`, `setlt` and `settl` copy like `set`.
//!
//! Limits, so no script can hang or exhaust the host: *(code)* one thread runs
//! at most [`STEPS`] (102) instructions per 20 ms timer tick before
//! `0x57d909..0x57d91f` kills it as stuck; at most [`THREADS`] threads,
//! [`NOTES`] notes, [`SEQGROUPS`] sequence groups and [`INSTANCES`] instances
//! exist at once; calls nest at most
//! [`CALL_DEPTH`] deep; a newly started other thread from `play_trk` first runs
//! in the next tick (while a track restarting itself runs on in the same tick,
//! `0x57dc0d` → `0x57dc8e`); a patch that does not exist is not cached. A
//! track, patch, hit list or track data ID that several modules define is the
//! last one registered (`owners`, `hit_lists`, `entry_points`), and so
//! is an event several lines name (`event_owners`).

use crate::ambience::{self, Fresh, Host, Key, Voice};
use crate::files::SoundFiles;
use crate::fsc::Score;
use crate::hit::Instruction;
use crate::hot::Object;
use crate::levels::{self, Inputs, Levels};
use crate::module::Module;
use crate::placement::{self, Projection};
use crate::registry::Registry;
use crate::stations::StationLists;
use crate::{Pcm, SoundEvent};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod ambient;
mod control;
mod hosts;
mod instances;
mod lifecycle;
mod music_modes;
mod registration;
mod render;
mod sample;
mod smart;
mod threads;
mod tracks;
mod vm;

use ambient::ambient_gains;
pub use hosts::{MIDDLE, NoSources, Samples, Sources};
use registration::{
    PatchMeta, Place, add_station_lists, entry_points, event_owners, hit_lists, owners,
    registration_order, registry,
};
pub use render::resample;
use render::step;
pub use sample::{CACHE_BYTES, Loaded};
use sample::{Cursor, Frames, Sample, SampleCache, Unloaded};
use smart::SmartList;
use threads::{splitmix, xorshift};
use tracks::place_itself;

/// The output sample rate: that of nearly every sample in the install.
pub const RATE: u32 = 22_050;
/// Frames mixed between two runs of the threads (about 2.9 ms).
pub const BLOCK: usize = 64;
/// *(code)* Frames per 20 ms (50 Hz) periodic sound-manager timer tick
/// (`0x572fc3`: `push 0x14` → `0x572fd6` → `0x573019`), exact at [`RATE`].
pub const TIMER_FRAMES: usize = (RATE as usize * 20) / 1000;
/// *(code)* Instructions one thread may execute in a single 20 ms HIT timer
/// tick before `0x57d909..0x57d91f` (`cmp eax, 0x64; jle` after each
/// instruction) kills it as an infinite loop (`0x57bd45` → `0x57bd91`).
pub const STEPS: usize = 102;
/// Threads that may exist at once, those waiting to start included. A
/// thread started beyond it is a fault.
pub const THREADS: usize = 256;
/// Notes that may play at once. A note started beyond it is a fault and
/// does not play.
pub const NOTES: usize = 1024;
/// Faults the player records before it drops further ones.
pub const FAULTS: usize = 1000;
/// How deep `call`s may nest in one thread.
pub const CALL_DEPTH: usize = 64;
/// How many sequence groups may exist; slots are never freed.
pub const SEQGROUPS: usize = 256;
/// The first global register.
pub const GLOBALS: u8 = 100;
/// The register a new note's patch is read from.
pub const PATCH: u8 = 50;

/// The track argument kind `kArgsVolPan`: `arg1` and `arg2` are the
/// levels.
pub const ARGS_VOL_PAN: i64 = 1;
/// The track argument kind `kArgsIdVolPan`: `arg1` is the object.
pub const ARGS_ID_VOL_PAN: i64 = 2;
/// The piano's track, which kind 43 starts (0x573e5a).
pub const PIANO: u32 = 1906;
/// The track kind 43 starts after the piano, with the player's skill.
pub const PIANO_SKILL: u32 = 1907;
/// *(code)* The night loop track (`nite_loop`, 0x6ceb08), picked by
/// `0x57492a` when the hour is below 6 or above 18 outside lots 20 to 29.
pub const NITE_LOOP: u32 = 2985;
/// *(code)* The beach loop track (`BeachLoop`, 0x6ceb10), picked by
/// `0x57492a` when the current ambience is Beach (mode 1, manager +0x108).
pub const BEACH_LOOP: u32 = 68_259;
/// *(code)* How many sound-manager updates kind 25 on (`0x573c64`) nudges
/// placed tracks' volumes for (`+0x114`, decremented in `0x573019`).
const NUDGE_UPDATES: u32 = 100;
/// *(code)* `fade_speed` written when starting a day and night loop
/// (`0x574a46`: 0x1388 = 5000).
const DAY_NIGHT_FADE_SPEED: i32 = 5000;
/// *(code)* The 11-step volume slider table (`0x67156c`) used by kinds
/// 37, 38 and 39 (`0x57408f`, `0x5740f9`, `0x57410d`) and the day and
/// night loop (`0x574a10`). Steps `0..=10` map to HIT group volumes
/// `0..=1024`; the sound manager initializes all three sliders to step
/// `10` (`0x5713ee`..`0x571409`).
pub const VOLUME_STEPS: [i32; 11] = [0, 300, 390, 490, 590, 690, 790, 840, 895, 960, 1024];
/// The `extvol` register, which `seqgroup_kill` fades out.
pub const EXTVOL: u8 = 19;
/// The fade registers: the value to reach, the register that moves, how
/// far it moves per block, and whether it is moving.
pub const FADE_DEST: u8 = 40;
pub const FADE_VAR: u8 = 41;
pub const FADE_SPEED: u8 = 42;
pub const FADE_ON: u8 = 45;
/// `source`, which `play_trk` hands on to the track it starts.
pub const SOURCE: u8 = 47;
/// `interrupt`: when not 0, a start of the track while it runs starts it
/// again (see `Player::start`). In the install only `loadb` writes it;
/// `set` can too (0x57e219 to 0x57e2da).
pub const INTERRUPT: u8 = 55;
/// `isplaying`, which a fresh start sets to 1.
pub const ISPLAYING: u8 = 46;
/// `Spl`, which the placement reads ([`crate::placement`]).
pub const SPL: u8 = 57;
/// A new thread's registers that do not start at 0, as the original's
/// default register banks hold them (written at 0x57c83a to 0x57c97b):
/// `priority`, `vol`, `extvol`, `pan`, `pitch`, `MinDistance`,
/// `MaxDistance`, `BufSizeMult`, `tempo` and `Spl`. A fresh start copies
/// both banks into the track's registers 17 to 47 and 50 to 62
/// (0x57da3a to 0x57da87); a register never written reads the bank's
/// value too (0x5802cf).
pub const DEFAULTS: [(u8, i32); 10] = [
    (17, 32),
    (18, 1024),
    (EXTVOL, 1024),
    (20, 512),
    (21, 3600),
    (28, 100),
    (29, 10000),
    (39, 1),
    (52, 120),
    (SPL, SPL_NORMAL),
];
/// `Spl`'s default, the HSM files' `spl_normal`.
pub const SPL_NORMAL: i32 = 20;
/// The registers a fresh start sets to their starting values, first and
/// last: the two default banks (0x57d727 to 0x57d741).
pub const BANKS: [(u8, u8); 2] = [(17, 47), (50, 62)];
/// Registers with side effects: `vol`, `duckpri`, 3D, `target` and the
/// global `main_duckpri`.
pub const VOL: u8 = 18;
pub const PAN: u8 = 20;
pub const PITCH: u8 = 21;
pub const DUCKPRI: u8 = 25;
pub const THREE_D: u8 = 26;
pub const TARGET: u8 = 53;
pub const MAIN_DUCKPRI: u8 = 123;
/// The music tracks and hit lists kind 36 uses (0x575170).
pub mod music {
    /// `MainMusicLoop`.
    pub const MAIN_MUSIC_LOOP: u32 = 515;
    /// `SetMainMusicSongAndHitList`.
    pub const SET_MAIN_MUSIC: u32 = 516;
    /// `SetMainAndHitListKillFirst`.
    pub const SET_MAIN_KILL_FIRST: u32 = 517;
    /// `FadeAndKillTrackSlow`, which fades out the track its first
    /// argument names.
    pub const FADE_AND_KILL_SLOW: u32 = 519;
    /// `river_loop`.
    pub const RIVER_LOOP: u32 = 2957;
    /// `Grimreaper_loop`.
    pub const GRIM_REAPER_LOOP: u32 = 5323;
    /// `mt_river_loop`.
    pub const MT_RIVER_LOOP: u32 = 114_370;
    /// `ui_nhood_bdoze_loop`.
    pub const NHOOD_DOZE_LOOP: u32 = 1551;
    /// The buy, build and neighbourhood mode lists.
    pub const BUY: u32 = 221;
    pub const BUILD: u32 = 222;
    pub const NEIGHBOURHOOD: u32 = 223;
    /// The lists of modes 10 to 18: `dt_nhood`, `Vacation`, `UnlSpeak`,
    /// Superstar's mode and station lists, then Makin' Magic's, its
    /// credits', build's and buy's.
    pub const EXPANSION_LISTS: [u32; 9] = [
        6_100, 14_093, 20_902, 100_102, 100_101, 103_100, 103_101, 103_102, 103_104,
    ];
    /// The expansions in, as a byte of the configuration
    /// (`[0x6e48bc]+0x66`) has them: every one, as in the memory image
    /// read (as [`crate::stations`] registers them all).
    pub const EXPANSIONS: u8 = 0xff;

    /// The credits' list (mode 6) for the expansions in: the newest's.
    pub fn credits(expansions: u8) -> u32 {
        [
            (0x80, 103_101),
            (0x40, 100_102),
            (0x20, 20_902),
            (0x08, 14_093),
            (0x02, 1_589),
            (0x04, 6_100),
        ]
        .into_iter()
        .find(|&(bit, _)| expansions & bit != 0)
        .map_or(NEIGHBOURHOOD, |(_, list)| list)
    }
}

/// *(code)* How many 20 ms HIT timer ticks (`+2` = 40 ms = 882 frames)
/// polling instructions (`wait_samp`, `waiteq`..`waitle`, `seqgroup_kill`)
/// sleep before re-checking (`0x57e6c5..0x57e6c7`, `0x57efd0..0x57efd2`).
const POLL_TICKS: u32 = 2;
/// Frames one call renders at most: an hour.
pub const RENDER_LIMIT: usize = 3600 * RATE as usize;
/// Frames a resampled sound holds at most: half an hour.
pub const RESAMPLE_LIMIT: usize = 1800 * RATE as usize;
/// *(code)* The running track objects from which kind 1 checks a new
/// track's `duckpri` (0x574aa7, 0x574ad5; see `Player::room_for`).
pub const VOICES: usize = 16;
/// *(code)* The global register that, at 0x400 or above, keeps kind 1
/// from cutting a group-3 thread when more than [`VOICES`] run
/// (0x574b55..0x574b66).
pub const VOICE_CUT: u8 = 124;
/// Object instances recorded at most; more are not recorded.
pub const INSTANCES: usize = 4096;

/// *(code)* The tracks `radio_next_song` (kind 19) stops the notes of, in
/// the original's order.
pub const RADIO_TRACKS: [u32; 10] = [
    0x104, 0x10d, 0x10e, 0x118, 0x1a19, 0x1a1a, 0x1a1b, 0x1a1c, 0x1a1d, 0x18704,
];

/// *(code)* The tracks a pause leaves playing (0x5748a2 to 0x5748c3):
/// `ui_click` (1541), `MainMusicLoop` (515) and the speed buttons'
/// `ui_speed_1top` to `ui_speed_3top` (2727, 2733, 2739).
pub const PAUSE_SPARES: [u32; 5] = [0x605, 0x203, 0xaa7, 0xaad, 0xab3];

/// Event kinds: the HOT files' `kSndob` equates, and how the original's
/// dispatcher (0x573617) treats the rest.
pub mod kind {
    pub const PLAY: i64 = 1;
    pub const FADE: i64 = 18;
    pub const CANCEL_NOTE: i64 = 19;
    pub const KILL_ALL: i64 = 20;
    pub const PAUSE: i64 = 21;
    pub const UNPAUSE: i64 = 22;
    pub const KILL_INSTANCE: i64 = 23;
    pub const SET_ACTIVE: i64 = 25;
    pub const TURN_ON_TV: i64 = 30;
    pub const SET_MUSIC_MODE: i64 = 36;
    pub const SET_FX_VOLUME: i64 = 37;
    pub const SET_MUSIC_VOLUME: i64 = 38;
    pub const SET_VOX_VOLUME: i64 = 39;
    pub const PLAY_PIANO: i64 = 43;
    pub const SET_AMBIENCE_MODE: i64 = 52;
    pub const SEQUENCE_TRACK_HIT_LIST: i64 = 53;
    pub const KILL_OBJECT_SOUNDS: i64 = 105;
    /// *(code)* Kinds whose case does nothing for sound: the
    /// dispatcher's empty cases (27 to 29, 31 `kTurnOffTv`, 50, 51),
    /// debugging switches (44 to 49), a debugging dump (101) and a
    /// debugging flag (102).
    pub const NOTHING_FOR_SOUND: [i64; 14] =
        [27, 28, 29, 31, 44, 45, 46, 47, 48, 49, 50, 51, 101, 102];
    /// Kinds the original does something for that this player does not:
    /// reported when an event has one. (Kind 33 is ported for the game's
    /// own calls, [`super::Player::camera_moved`], which carry the
    /// camera; no event in the install has it.)
    pub const NOT_PORTED: [i64; 27] = [
        2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 24, 26, 32, 33, 34, 35, 40, 41, 42,
        103, 104,
    ];
}

/// What [`Player::start`] did: the threads it started or refreshed
/// (none when it could not start), and whether it started one anew.
#[derive(Debug, Default)]
struct Started {
    threads: Vec<u32>,
    fresh: bool,
}

/// *(code)* Which smart list a track's `smart_*` instructions work on
/// (+0x1c0): its own (+0x1ac, made with the track object at
/// `0x57d6e3`), where every fresh start points it (`0x57dba7`), or a
/// sound table's list `smart_setlist` named, shared with every track
/// and kind 53 event that names it (`0x57eed3`, `0x57d1eb`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListRef {
    Own,
    Hit(u32),
}

#[derive(Debug, Clone)]
struct Thread {
    id: u32,
    /// The module whose program the thread is running: where its track's
    /// entry point, or the last `jump` or `call`, led ([`entry_points`]).
    module: usize,
    track: u32,
    pc: u32,
    registers: [i32; GLOBALS as usize],
    stack: Vec<Place>,
    loop_point: Place,
    kept: i64,
    /// The smart list `smart_*` work on (the track object's +0x1c0).
    list: ListRef,
    last_note: u32,
    /// *(code)* HIT clock tick at which instructions may next run (`[esi + 0x198]`;
    /// `0` stops instruction execution, `0x57d8b3..0x57d8c0`).
    wake: u32,
    /// The track's HOT group (`kGroupSfx` 1, `kGroupMusic` 2, `kGroupVox`
    /// 3), whose volume scales its own.
    group: i64,
    /// Where register reads and writes go: this thread, or the track
    /// register 53 named (see [`Player::resolve_target`]).
    target: Target,
    /// End the thread when its fade ends (the original's flag at +0x1cf).
    kill_after_fade: bool,
    /// Where the thread is in the original's list of running tracks:
    /// threads run in this order, from the next block. A fresh start and
    /// a let-go put it last (0x57dc9a, 0x57d017).
    order: i64,
    /// *(code)* The voice's latched stereo gains (`0x57f759`) and pitch step
    /// (`0x57f71d`), initialized on fresh start / `PATCH` write and updated
    /// on level/pan/pitch/group/ducking refreshes. Non-streamed `note_on`
    /// (`0x57f601..0x57f60d`) reuses these without re-reading through `target`.
    latched_gains: [i32; 2],
    latched_step: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Own,
    /// A registered track object ID (`0x57e023` → `0x573312`), kept across
    /// stop and restart until `target` is written again or the holder starts
    /// anew (`0x57d9c3`) or is killed (`0x57dd87`).
    Track(u32),
}

/// Where a register read/write or placement routed through `target` lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Destination {
    /// The starting thread itself.
    Own,
    /// A running thread in `self.threads`.
    Running(u32),
    /// A registered track object that is currently stopped (`is_running == 0`).
    Stopped(u32),
}

#[derive(Debug)]
struct Note {
    id: u32,
    /// The thread that started it: 0 for one a kind 53 event started on
    /// a track with no thread.
    thread: u32,
    track: u32,
    /// The patch it is playing now.
    patch: u32,
    /// The patch whose voice it is: the one it started with. A patch's
    /// voice is made by that patch (vtable +0xa0, 0x57fdb1 → 0x57ff0f),
    /// which keeps it as its owner (+0xbc) with the owner's buffer
    /// (+0xc0, from 0x5f82d8). Destroying the owner stops it (0x57fcd2).
    voice: u32,
    /// The samples of `patch`, its own share of them: they play on when
    /// the cache lets them go, and when the patch's object is destroyed
    /// while queued on this voice (the voice plays on from the path it
    /// copied into its owner's buffer, 0x57ff7e to 0x57ff9a, not from the
    /// patch).
    sample: Sample,
    /// Where an MP3 `sample` is decoded to ([`Cursor`]): opened when the
    /// note first mixes it, and again whenever it plays another patch.
    stream: Option<Box<Cursor>>,
    /// Position in source frames, 16.16 fixed point.
    position: u64,
    step: u64,
    /// Left and right gains, 16.16 fixed point.
    gains: [i32; 2],
    /// The patch to play after this one, without a gap, with its samples
    /// once its object is destroyed (see `own`). *(code)* The voice's
    /// buffer holds one pending path (+0x14): queuing a patch assigns it
    /// (0x57ff9a → vtable +0x18, 0x5f8925 / 0x5fac16), so a later one
    /// replaces it; at the end of the samples the buffer opens it
    /// (0x5fa88f → vtable +0x14), which clears it (0x5f895e, 0x5f89ce).
    ///
    /// **Kept:** only a streaming buffer's refill opens it (0x5fa606,
    /// 0x5fa757). A buffer whose +0x25 is clear plays from memory
    /// (0x5f9865) and never reaches it, so in 1.91 a patch queued on such
    /// a voice may never play. Which voices stream (+0x25, set from the
    /// load mode at 0x5f89a0..0x5f89c5: mode 1 streams, mode 2 asks
    /// vtable +0xd8) is not traced; this player plays the queued patch on
    /// every voice.
    ///
    /// Its samples are taken when it is queued (see `sample`); a patch
    /// queued without samples is looked up again when it would start.
    queued: Option<(u32, Option<Sample>)>,
    /// Whether it starts again from its beginning when it ends (an
    /// ambience cell's looping sample).
    looping: bool,
}

/// An ambience cell's sound: its note, and the volume and pan it was
/// given, to recompute its gains when the master volume changes.
#[derive(Debug)]
struct AmbientVoice {
    key: Key,
    volume: i32,
    pan: i32,
    note: Note,
}

/// What one instruction did to its thread.
enum Flow {
    Next,
    Jump(Place),
    /// Stay on this instruction and sleep for [`POLL_TICKS`] timer ticks
    /// (`0x57e6bd..0x57e6c7`, `0x57efc8..0x57efd2`).
    Block,
    End,
    /// Fade the track out and kill it, whatever called it, as `end` with
    /// nothing to return to does (`error`, `assert`: 0x57edc8 → vtable
    /// +0x34).
    FadeKill,
    /// End the thread, whatever called it, and stop its notes.
    Kill,
}

/// The HIT VM and mixer.
pub struct Player<S> {
    modules: Vec<Module>,
    samples: S,
    /// Patch ID to metadata: whose line registered it last ([`owners`]), its
    /// sample path, and its `IsStreamed` flag. An ID whose last line is a
    /// track's is not here.
    patches: BTreeMap<u32, PatchMeta>,
    /// Track ID to the module whose line registered it last
    /// ([`owners`]): the module every start of the track runs from. An ID
    /// whose last line is a patch's is not here.
    tracks: BTreeMap<u32, usize>,
    /// Track data ID to its place ([`entry_points`]).
    track_data: BTreeMap<u32, Place>,
    /// Each event's name, in lower case, to the module whose line
    /// registered it last ([`event_owners`]).
    events: BTreeMap<String, usize>,
    /// Hit list ID to its smart list ([`hit_lists`]), whose choices
    /// every track and kind 53 event naming it share.
    hit_lists: BTreeMap<u32, SmartList>,
    /// Each track's own smart list, kept with the track as the
    /// original's track object keeps it (+0x1ac).
    own_lists: BTreeMap<u32, SmartList>,
    /// The stations' hit lists added, merged.
    station_lists: BTreeMap<u32, Vec<u32>>,
    /// *(code)* The registry of patch and track objects (manager +0x80),
    /// for the order the unpause goes through them.
    registry: Registry,
    /// The station patches added, in the order they were made, with their
    /// samples' paths.
    station_patches: Vec<(u32, String)>,
    /// Patch ID to its samples, or why it has none ([`SampleCache`]).
    cache: SampleCache,
    globals: [i32; 256 - GLOBALS as usize],
    threads: Vec<Thread>,
    /// *(code)* Per-track timed `note` auto-stop deadlines (`[track + 0x194]`,
    /// initialized to `0` in constructor `0x57d6b6`, written by `note` at
    /// `0x57e177`, cleared only when `0x57d929..0x57d951` fires or when the
    /// track object is destroyed at `0x57ce04` — preserved across kill and
    /// restart).
    note_off: BTreeMap<u32, u32>,
    /// Sequence groups: the group a register names, to the ID of the
    /// thread that last claimed it with `seqgroup_kill` or
    /// `seqgroup_return`. A slot keeps its ID after that thread ends.
    seqgroups: BTreeMap<i32, u32>,
    /// `main_duckpri` requests by track (`0x57d2cb`); the global holds the largest.
    duck: BTreeMap<u32, i32>,
    /// Group volumes set by the host (the options' sliders), 1024 when
    /// not set.
    group_volumes: BTreeMap<i64, i32>,
    /// *(code)* The effects, music and voice slider steps (`+0xf0`,
    /// `+0xf4`, `+0xf8`, all initialized to `10` at `0x5713ee`..`0x571409`,
    /// updated by kinds 37, 38 and 39).
    volume_steps: [u8; 3],
    /// The master volume, 0 to 1024.
    master: i32,
    notes: Vec<Note>,
    /// The registers kind 53 played a track's own note with when no
    /// thread of it ran ([`Player::sequence`]), by track, kept while
    /// that note (thread 0) plays: the original's idle track object, for
    /// a camera move to place.
    idle: BTreeMap<u32, Thread>,
    /// *(code)* Persistent register banks for stopped registered tracks
    /// written through `target` (`0x57e023` → `0x57de57`) or muted
    /// `play_trk` (`0x57f261`), so reads see earlier writes (e.g.
    /// `SetMainMusicSongAndHitList` writing `v1` on stopped
    /// `MainMusicLoop`) and fresh starts keep registers outside
    /// [`BANKS`] (`0x57da3a`..`0x57da87`).
    stopped: BTreeMap<u32, [i32; GLOBALS as usize]>,
    /// The thread each track's last start made or let go, by track: the
    /// one whose `target` the original's track object still has
    /// ([`Player::camera_moved`]). Every start sets that `target` back
    /// to itself (0x57d9c3).
    last_start: BTreeMap<u32, u32>,
    /// *(code)* Object instances: a track and an object it plays for, as
    /// the original records them (its hash multimap at manager +0xd4),
    /// each pair once, in the order the original goes through them
    /// ([`Player::record`], [`instances`]).
    instances: instances::Instances,
    /// *(code)* Each track object's own object (+0xb0, read by vtable
    /// +0x24): set only by a fresh start of a `kArgsIdVolPan` track
    /// (0x57db2e), so a start that lets a held track go or is refused
    /// leaves it. 0 until then, as the track's constructor leaves it.
    track_objects: BTreeMap<u32, u32>,
    /// The ambience scores, by mode (see [`crate::ambience`]).
    scores: BTreeMap<u32, Fresh>,
    /// *(code)* The current ambience (manager +0x100), by mode.
    ambience: Option<u32>,
    /// *(code)* The music mode (manager +0xe8, 4 at first), and whether
    /// mode 3 has been set, after which modes are recorded (0x6f6428).
    music_mode: i64,
    music_started: bool,
    /// *(code)* Whether sound is active (manager +0xc, `true` at
    /// startup, `0x5712e9`; set by kind 25, `0x573c64`).
    active: bool,
    /// *(code)* Whether the sound is paused (manager +0xd).
    paused: bool,
    /// *(code)* Volume-nudge countdown (manager +0x114, `0` at startup,
    /// `0x571433`): set to `100` by kind 25 on (`0x573c64`) and counted
    /// down once per update (`0x573019`). While nonzero, `place_track`
    /// (`0x574701`) writes `vol - 1` (or `1` for `vol <= 0`).
    nudge: u32,
    /// *(code)* The remembered day and night loop track (`0x6f6424`),
    /// updated by `0x574978`.
    day_night: Option<u32>,
    /// *(code)* The tracks a pause holds (each track's +0x1c8): their
    /// threads do not run or fade and their notes stay where they are,
    /// silent, until an unpause or until the track starts again.
    held: BTreeSet<u32>,
    /// The ambience cells' sounds.
    voices: Vec<AmbientVoice>,
    /// Ambience sample paths to their numbers in `ambient_cache`.
    ambient_patches: BTreeMap<String, u32>,
    /// The ambience samples, by their number in `ambient_patches`: kept
    /// apart from `cache` so no HOT patch number can name one.
    ambient_cache: SampleCache,
    frame: u64,
    /// *(code)* Global 50 Hz (20 ms) HIT engine clock (`[hit + 0x58]`,
    /// initialized to `1` at `0x57c9be`, incremented by `1` on each 20 ms
    /// timer tick at `0x57cf74` and on unpause at `0x57cd46`).
    hit_clock: u32,
    /// The frame at which the unified 20 ms timer callback (`0x572fd6`:
    /// nudge `0x573019` then HIT `0x57cf37`) last ran.
    ticked_at: Option<u64>,
    /// The frame at which ambience scores last updated.
    ambience_at: Option<u64>,
    next_id: u32,
    /// The next [`Thread::order`].
    next_order: i64,
    random: u64,
    /// What went wrong while running, in order: unknown events, missing
    /// samples, threads ended for a bad instruction. At most [`FAULTS`].
    pub faults: Vec<String>,
}
