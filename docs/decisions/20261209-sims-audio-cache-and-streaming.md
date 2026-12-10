# sims-audio: a bounded sample cache, MP3 patches streamed as they play

*Decided 2026-12-09.*

- **Status:** Accepted
- **Scope:**
  - `crates/sims-audio/src/mp3.rs`
  - `crates/sims-audio/src/player/sample.rs` (new),
    `crates/sims-audio/src/player/{hosts.rs, vm.rs, threads.rs, tracks.rs, ambient.rs, render.rs, control.rs}`,
    `crates/sims-audio/src/player.rs`
  - `crates/sims-audio/examples/sample_bench.rs` (new)
  - `crates/sims-audio/tests/integration/{player/streaming.rs, ambience.rs, decoders.rs, install_player.rs, common.rs}`
- **Follows:** `20261203-sims-audio-smart-lists-chain-patch-downloads-order.md`.
  This record changes no rule of the HIT player. Every sample it mixes is
  the one it mixed before. What changes is when the samples are decoded
  and how long they are kept.

`sims-game` needs no edit. Its player is a `Player<Arc<SoundFiles>>`,
which gets the streaming path and the cache bound through two provided
trait methods. The public API only grows: `Player` stays `Send`, `Sync`,
`UnwindSafe` and `RefUnwindSafe` (a test asserts it).

## Problem

A profile of the game in live mode on a stock lot (samply at 4 kHz,
about 12 s at Normal speed) showed most of the `sound` thread's CPU in one
place. When a station song started, `load_patch` decoded the whole MP3
(`mp3::decode`, which decodes every frame) and resampled all of it to
22,050 Hz. Only then did it mix the first block.

- That took 140–190 ms on one block of 64 frames.
- The output ring holds 64 blocks, about 186 ms.
- One stall therefore came close to draining the ring. It sometimes did:
  "A buffer underrun or overrun occurred" was logged once in the profile
  the coordinator took.

Two smaller costs sat on the same path:

- `decode_packets` allocated a fresh `SampleBuffer<i16>` for every MPEG
  frame, about 7,000 times per song.
- The decoded song stayed in the player's patch cache for the whole
  session (30–50 MB each). The cache had no bound.

## Method

Each item was tried, measured, and kept only if two things held: it was
a real win, and every existing test still passed bit-exact. Two
measurements were taken.

1. **Focused benchmark.** `cargo run --release -p sims-audio --example
   sample_bench [seconds]` builds the player the way the game does: every
   module, the stations, the scores, global volume. It then measures
   three things:
   - a live-mode start (the music, ambience and score events) followed by
     N seconds of rendering in 1,024-frame chunks;
   - 200 plays of one short effect, one second apart;
   - every distinct event in the modules (4,481 of them), one second
     apart.

   It prints the times, the slowest chunk, the peak cache size, the
   faults and an FNV-1a digest of all the output. The digests of
   `origin/main` and this branch match.
2. **Live profile.** sims-game release build with line tables, samply at
   4 kHz, live mode on the same stock lot, about 14 s. The profile was
   taken twice for each build.

## Results

### Focused benchmark (release, the same machine, `main` vs this branch)

| Measure | `main` | Branch |
| --- | --- | --- |
| Live start + 10 s render, total | 146.1–146.4 ms | 11.2–11.8 ms |
| Slowest 1,024-frame chunk | 138 ms | 2.5 ms |
| Live start + 60 s render, total | — | 37.3 ms |
| 200 plays of one effect | ~56 ms | ~54–56 ms (no change) |
| Every event, one second apart | 13.5 s | 22.4–24.7 s (see the tradeoff below) |
| Peak cache over every event | unbounded | 78.6 MB (399 MB with no bound) |
| Output digest | `4bb993941176eae8` / `3523e9c4872cc158` | identical |

The machine was loaded (load average 27–37) during the stress run, so
its times are noisy. The other rows repeated within the ranges shown.

### Live profile (`sound` thread)

| Run | `sound` CPU, `main` → branch | `Player::render_into`, `main` → branch |
| --- | --- | --- |
| 1 | 232.1 → 68.3 ms | 188.8 → 7.4 ms |
| 2 | 275.1 → 82.8 ms | 222.7 → 11.7 ms |

- In run 1 on `main`, `load_patch` (the up-front decode plus resample)
  took 185.3 ms of the 188.8.
- On the branch:
  - streamed decoding (`mp3::Stream::next_frame`) is 0.8–1.2 ms;
  - the header scan (`scan_shared`) is 0.4 ms;
  - most of the rest of the thread is its own sleep between blocks.
- Neither build logged an underrun in these four runs. On `main`, that
  depends on load: one stall of about 185 ms sits on the ring's about
  186 ms. On the branch, the worst block is about 3 ms.

## Kept

### 1. One conversion buffer per MP3 stream (`mp3::Stream`)

`mp3::Stream` decodes one MPEG frame at a time. It keeps its
`SampleBuffer<i16>` from frame to frame and rebuilds it only when a frame
does not fit.

- `decode_packets` and `decode` are now loops over a `Stream`. They stay
  public, with the same signatures and the same output.
- `Stream` and `Frame` are new public items.

### 2. MP3 patches streamed by each voice (`player/sample.rs`)

A patch whose path ends in `.mp3` used to be decoded and resampled whole
when it was loaded. Now it is kept as its file (`Arc<[u8]>`) plus the
frame count its headers give (`mp3::scan`). Each voice playing it has a
`Cursor`, which works like this:

- It decodes ahead only as far as the mix reads.
- It resamples each output frame once, in runs of 1,024 frames. It uses
  `resample`'s exact integer formula between the same two decoded frames.
- It drops what the mix has passed.
- When a loop wraps, it starts again from the top of the file.

Why this is exact:

- Output frame *i* of a voice is frame *i* of
  `resample(&mp3::decode(file), 22050)`.
- The voice's length is the resampled length, computed from the header
  frame count.
- The ignored census test `every_mp3_decodes_in_full` already checks that
  the header count equals the decoded count for all 141 MP3s in the
  install.

How the store opts in: `Samples` gains a provided method `load_sample`.
It defaults to `load` (decoded PCM), so other stores behave exactly as
before. `SoundFiles` and `Arc<SoundFiles>` override it to hand over an
MP3 undecoded (`Loaded::Mp3`). Some MP3s fall back to an up-front decode,
exactly as before:

- an MP3 whose header gives no rate, channels or frames;
- MP3 bytes at a path that does not end in `.mp3`.

A streamed file's length follows `resample` exactly. A file already at
22,050 Hz passes through at any length. Any other rate is refused
("too long") past `RESAMPLE_LIMIT` output frames.

Each voice's decoder sits behind `AssertUnwindSafe`. The reader holds a
`dyn` source that is not unwind safe. A panic mid-decode can at worst
spoil that one voice's stream, not the player's memory.

### 3. A bounded, shared cache (`SampleCache`, `CACHE_BYTES` = 64 MB)

The two caches (the HIT patches' and the ambience's) were each an
unbounded map, and notes copied out of them. Each is now an LRU map of
`Arc`-shared samples:

- Its budget comes from the store. A new provided method
  `Samples::cache_bytes` returns None by default, which keeps every
  sample, as before. A store whose `load` might not give the same samples
  twice (one that hands each file over once, say) therefore plays as it
  always did.
- `SoundFiles`, `Arc<SoundFiles>` and `BTreeMap<String, Pcm>` load a path
  the same way every time, so they return `CACHE_BYTES`. The budget
  counts decoded samples at 2 bytes each, and an MP3 at its file size.
- When an insert takes the cache past its budget, it lets go of the
  entries used longest ago. It never lets go of the entry just inserted.
  A single sample larger than the whole budget is therefore kept alone
  until the next load. The bound is soft by that one sample, which saves
  decoding it again on every play.
- A note holds its own `Arc`, so letting an entry go never cuts off a
  sound.
- A sample that has been let go is loaded again, identically, the next
  time it is played.
- A load that failed costs nothing and is never let go, so its fault is
  still reported once.
- Destroying a voice track drops its cache entry. The notes still using
  that entry keep their share. This replaces the old per-note `own` copy.
- A patch queued on a note while it had no samples used to be looked up
  in the cache at the handoff. It now gets its samples the moment they
  next load. The cache may let them go before the handoff, and the note
  still plays them.

`Player::cached_bytes` reports the sum of both caches.

## Tradeoff: many songs at once

Every voice streams the file on its own. When several voices play the
same or different songs at once, each one decodes. The stress row above
plays every event one second apart and keeps about five songs going at
once, so it decodes about five times as much as `main`, which decoded
each song once and kept it.

The game plays one music voice at a time, and the live profile improves
3–4×, so this tradeoff stays. A shared, decode-once frame store would win
that row back, but it would cost the memory bound or add locking on the
mix path. It is left as a possible follow-up.

## Discarded

- **Interpolating every sample on each read.** The first `Cursor`
  resampled on every mix read. The stress row went from 13.5 s to 22.8 s
  with it. Resampling once in runs replaced it. Profiling then showed
  that per-voice decoding, not interpolation, dominates that row (17 of
  23.7 s in `next_frame`).
- **A separate cross-patch decoded cache.** The player already cached
  each patch once (200 plays of one effect cost the same before and
  after). The existing per-patch map became the bounded LRU instead.
- **Cloning `Pcm` out of the cache.** Notes and the cache now share one
  `Arc`. No sample is copied.
- **The mode-music and radio players (`music.rs`).** They already stream
  packet by packet. Their own per-packet `SampleBuffer` is outside this
  record's measurement and was left as is.

## Residual divergences (Kept)

Some facts are only known once a voice has decoded the whole file:

- **A file that fails to decode partway.** It now plays up to the
  failure. On `main` it would have had no samples. The same "no sample"
  fault is still reported, once per loaded file, when the first voice
  reaches the failure rather than at the load. Refusing to play the
  prefix would mean decoding the whole file first, which is the cost this
  record removes.
- **A file whose frames change rate or channels partway.** It now ends
  there. On `main` it would have been resampled at its last frame's rate.

No MP3 in the install does either.

## Tests

- `player::streaming`:
  - A streamed MP3 plays bit-for-bit what the whole decoded file plays.
    This holds at six pitches and through pitch changes mid-play, to the
    file's end. It holds for stereo and mono, at 44,100, 48,000 and
    32,000 Hz, and for MP3 bytes at a non-MP3 path.
  - Chaining to and from other patches and to itself.
  - Every one of these also runs with a 1-byte budget, so each load lets
    go of every other sample while voices still play them or have them
    queued. The output is unchanged.
  - A queued patch with no samples, loaded since and then let go, still
    plays at the handoff.
  - An MP3 that does not decode has no samples. One that fails partway
    plays its prefix and reports its fault once over two plays.
  - The cache lets the samples used longest ago go and reloads them
    identically. A sample past the whole budget is kept alone. A store
    with no budget, whose loads cannot be repeated, replays as before.
  - `Player` keeps its thread and unwind safety.
- `player::sample` (unit): the streamed length follows `resample`,
  including the pass-through at 22,050 Hz.
- `ambience`: a looping MP3 cell, streamed, matches the decoded one over
  8 s of loops.
- `decoders`:
  - Hand-built noisy MPEG frames decode to noise, and their header count
    equals their decoded count.
  - `mp3::decode` of those frames at the three rates matches digests
    taken from the decoder before this change (`ce636c154`).
- `install_player` (needs the install): 20 s of the live-mode start,
  streamed, matches decoding up front. The faults are the same, and it
  holds at least 4 MB less in its cache.
