//! Plays the [`Mixer`] on the default output device.
//!
//! A thread owns the mixer: it renders 22,050 Hz stereo blocks into a
//! ring about a fifth of a second long and, once the ring is full, waits
//! for an [`Input`] from the game or until the device has played the
//! ring down to seven eighths full. It fills the ring before it hands the
//! mixer an input, so an input lands a full ring ahead of the device, as
//! if the ring were always kept full. The device's callback takes frames
//! from the ring, converting them to the device's rate and format by
//! linear interpolation. The ring is a single-producer, single-consumer
//! queue of atomics, so the callback never takes a lock,
//! never waits on the mixer and allocates nothing. When the ring runs dry
//! the device plays silence; the game never waits on sound. When the
//! stream fails for good, the mixer thread ends.

use crate::sound::{Input, Mixer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use sims_audio::player::{BLOCK, RATE};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;

/// Frames rendered ahead of the device: about 0.2 s.
const CAPACITY: usize = 64 * BLOCK;

/// 1.0 in the converter's 16.16 fixed point.
const ONE: u64 = 1 << 16;

/// How full the ring is when the mixer thread, with no input to wake it,
/// fills it again: seven eighths, about 163 ms ahead of the device. The
/// thread then wakes about 40 times a second, where polling for room to
/// keep the ring full woke it some 155 times. The ring holds about 20 ms
/// less at its lowest, so a stall of the thread must be about that much
/// shorter to run the device dry.
const LOW_WATER: usize = CAPACITY - CAPACITY / 8;

/// How often [`Output::start`] looks at the ring while it fills before
/// the device starts.
const NAP: Duration = Duration::from_millis(5);

/// The longest the device waits for the mixer before it starts.
const PREFILL: Duration = Duration::from_millis(500);

/// A ring of stereo frames for one producer and one consumer. The read
/// and write counts only grow (wrapping), and a frame's slot is its count
/// modulo the capacity. Each side writes only its own count, publishing
/// it with release ordering after the slots it covers.
struct Ring {
    slots: Box<[AtomicU32]>,
    read: AtomicUsize,
    write: AtomicUsize,
}

fn pack([l, r]: [i16; 2]) -> u32 {
    u32::from(l as u16) | (u32::from(r as u16) << 16)
}

fn unpack(word: u32) -> [i16; 2] {
    [word as u16 as i16, (word >> 16) as u16 as i16]
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            slots: (0..capacity.max(1)).map(|_| AtomicU32::new(0)).collect(),
            read: AtomicUsize::new(0),
            write: AtomicUsize::new(0),
        }
    }

    fn len(&self) -> usize {
        let write = self.write.load(Ordering::Acquire);
        write.wrapping_sub(self.read.load(Ordering::Acquire))
    }

    /// The producer adds `frames`, all or none. False if they do not fit.
    fn push(&self, frames: &[[i16; 2]]) -> bool {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        if write.wrapping_sub(read) + frames.len() > self.slots.len() {
            return false;
        }
        for (i, &frame) in frames.iter().enumerate() {
            let slot = write.wrapping_add(i) % self.slots.len();
            self.slots[slot].store(pack(frame), Ordering::Relaxed);
        }
        self.write
            .store(write.wrapping_add(frames.len()), Ordering::Release);
        true
    }

    /// The consumer's `n`th frame from the front, if there is one.
    fn peek(&self, n: usize) -> Option<[i16; 2]> {
        let read = self.read.load(Ordering::Relaxed);
        let write = self.write.load(Ordering::Acquire);
        if write.wrapping_sub(read) <= n {
            return None;
        }
        let slot = read.wrapping_add(n) % self.slots.len();
        Some(unpack(self.slots[slot].load(Ordering::Relaxed)))
    }

    /// The consumer drops the front frame, if there is one.
    fn pop(&self) {
        let read = self.read.load(Ordering::Relaxed);
        if self.write.load(Ordering::Acquire) != read {
            self.read.store(read.wrapping_add(1), Ordering::Release);
        }
    }
}

struct Shared {
    ring: Ring,
    /// Set when the stream has failed for good.
    failed: AtomicBool,
    /// Set once an underrun is reported, so later ones are not.
    underrun: AtomicBool,
}

/// Sound playing on the device. Dropping it stops the sound, and the
/// mixer thread ends as soon as it sees the game's end of the channel
/// close.
pub struct Output {
    inputs: Sender<Input>,
    _stream: cpal::Stream,
}

impl Output {
    /// Starts the device and the mixer thread.
    pub fn start(mixer: Mixer) -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no sound output device")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("sound output: {e}"))?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let shared = Arc::new(Shared {
            ring: Ring::new(CAPACITY),
            failed: AtomicBool::new(false),
            underrun: AtomicBool::new(false),
        });
        let stream = match format {
            SampleFormat::I16 => stream::<i16>(&device, config, shared.clone()),
            SampleFormat::I32 => stream::<i32>(&device, config, shared.clone()),
            SampleFormat::F32 => stream::<f32>(&device, config, shared.clone()),
            SampleFormat::F64 => stream::<f64>(&device, config, shared.clone()),
            format => return Err(format!("sound sample format {format} is not supported")),
        }?;
        let ready = Arc::clone(&shared);
        let (inputs, received) = mpsc::channel();
        std::thread::Builder::new()
            .name("sound".into())
            .spawn(move || mix(mixer, &received, &shared))
            .map_err(|e| format!("sound thread: {e}"))?;
        // Half a ring ahead before the device starts, so it does not
        // start dry; a mixer too slow for that starts it anyway.
        let mut waited = Duration::ZERO;
        while ready.ring.len() < CAPACITY / 2 && waited < PREFILL {
            std::thread::sleep(NAP);
            waited += NAP;
        }
        stream.play().map_err(|e| format!("sound output: {e}"))?;
        Ok(Self {
            inputs,
            _stream: stream,
        })
    }

    /// Sends the mixer an input. Sound that has stopped is not an error
    /// the game should stop for, so a closed thread is ignored.
    pub fn send(&self, input: Input) {
        let _ = self.inputs.send(input);
    }
}

/// What the mixer thread does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Render a block into the ring.
    Render,
    /// Wait for an input, at most this long: until the device has played
    /// the ring down to [`LOW_WATER`].
    Wait(Duration),
}

/// The mixer thread's next step with `len` frames in the ring, `filling`
/// once the ring has run down to [`LOW_WATER`] until it is full again;
/// returns the step and whether it is still filling after it.
fn step(len: usize, filling: bool) -> (Step, bool) {
    let room = len + BLOCK <= CAPACITY;
    if room && (filling || len <= LOW_WATER) {
        return (Step::Render, true);
    }
    // The device takes `RATE` of the ring's frames a second, whatever its
    // own rate. A ring that has not run down (a device not started yet,
    // or stopped) is looked at again as often.
    let surplus = len.saturating_sub(LOW_WATER).max(1);
    let micros = surplus as u64 * 1_000_000 / u64::from(RATE);
    (Step::Wait(Duration::from_micros(micros.max(1))), false)
}

/// The mixer and what the mixer thread keeps between its wakes.
struct Pump {
    mixer: Mixer,
    block: Vec<i16>,
    filling: bool,
}

impl Pump {
    fn new(mixer: Mixer) -> Self {
        Self {
            mixer,
            block: Vec::with_capacity(2 * BLOCK),
            filling: true,
        }
    }

    /// Hands the mixer `input` once `ring` is full. An input thus starts
    /// or stops sound a full ring ahead of the device, wherever the ring
    /// was when it came: what the device plays does not depend on when
    /// the thread last woke.
    fn input(&mut self, ring: &Ring, input: Input) {
        while ring.len() + BLOCK <= CAPACITY {
            self.render(ring);
        }
        self.mixer.input(input);
    }

    /// The wait for `ring` to run down to [`LOW_WATER`] ended: fill it.
    /// A device takes frames a chunk at a time, so the ring may still be
    /// a little above low water. Waiting for the rest would wake the
    /// thread over and over until the device's next chunk.
    fn ran_down(&mut self) {
        self.filling = true;
    }

    /// Renders a block if `ring` needs one, or returns how long to wait
    /// for an input before it does.
    fn pump(&mut self, ring: &Ring) -> Option<Duration> {
        let (next, filling) = step(ring.len(), self.filling);
        self.filling = filling;
        match next {
            Step::Wait(time) => Some(time),
            Step::Render => {
                self.render(ring);
                None
            }
        }
    }

    fn render(&mut self, ring: &Ring) {
        self.mixer.render_into(BLOCK, &mut self.block);
        // Only this thread adds frames, and it renders only into room
        // it has checked.
        ring.push(self.block.as_chunks::<2>().0);
    }
}

/// The mixer thread: inputs in, blocks out, until the game drops its end
/// or the stream fails for good.
fn mix(mixer: Mixer, inputs: &Receiver<Input>, shared: &Shared) {
    let mut pump = Pump::new(mixer);
    let mut wait = None;
    loop {
        if let Some(wait) = wait.take() {
            match inputs.recv_timeout(wait) {
                Ok(input) => pump.input(&shared.ring, input),
                Err(RecvTimeoutError::Timeout) => pump.ran_down(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        loop {
            match inputs.try_recv() {
                Ok(input) => pump.input(&shared.ring, input),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if shared.failed.load(Ordering::Relaxed) {
            return;
        }
        for fault in pump.mixer.new_faults() {
            eprintln!("sims-game: sound: {fault}");
        }
        wait = pump.pump(&shared.ring);
    }
}

/// Converts 22,050 Hz frames to the device's rate by linear
/// interpolation.
struct Converter {
    /// Source frames per device frame, 16.16.
    step: u64,
    /// Position between the first two frames, 16.16.
    phase: u64,
}

impl Converter {
    fn new(rate: u32) -> Self {
        Self {
            step: (u64::from(RATE) << 16) / u64::from(rate.max(1)),
            phase: 0,
        }
    }

    /// The next device frame, or None when the frames have run out.
    fn next(&mut self, ring: &Ring) -> Option<[f32; 2]> {
        while self.phase >= ONE && ring.peek(1).is_some() {
            ring.pop();
            self.phase -= ONE;
        }
        if self.phase >= ONE {
            return None;
        }
        let (a, b) = (ring.peek(0)?, ring.peek(1)?);
        let t = self.phase as f32 / ONE as f32;
        let mix = |x: i16, y: i16| (f32::from(x) * (1.0 - t) + f32::from(y) * t) / 32768.0;
        self.phase += self.step;
        Some([mix(a[0], b[0]), mix(a[1], b[1])])
    }
}

fn stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = usize::from(config.channels).max(1);
    let mut converter = Converter::new(config.sample_rate);
    let failed = Arc::clone(&shared);
    let callback = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        for frame in out.chunks_mut(channels) {
            let [left, right] = converter.next(&shared.ring).unwrap_or([0.0, 0.0]);
            match frame {
                [only] => *only = T::from_sample((left + right) / 2.0),
                [l, r, rest @ ..] => {
                    *l = T::from_sample(left);
                    *r = T::from_sample(right);
                    for sample in rest {
                        *sample = T::from_sample(0.0);
                    }
                }
                [] => {}
            }
        }
    };
    let on_error = move |error: cpal::Error| {
        let underrun = error.kind() == ErrorKind::Xrun;
        if !underrun || !failed.underrun.swap(true, Ordering::Relaxed) {
            eprintln!("sims-game: sound: {error}");
        }
        // An underrun, a device change or a denied priority leaves the
        // stream running; anything else ends it.
        if !matches!(
            error.kind(),
            ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
        ) {
            failed.failed.store(true, Ordering::Relaxed);
        }
    };
    device
        .build_output_stream(config, callback, on_error, None)
        .map_err(|e| format!("sound output: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_wraps_and_refuses_what_does_not_fit() {
        let ring = Ring::new(4);
        assert!(ring.push(&[[1, -1], [2, -2], [3, -3]]));
        assert!(!ring.push(&[[4, 4], [5, 5]]));
        assert_eq!(ring.peek(0), Some([1, -1]));
        ring.pop();
        ring.pop();
        assert!(ring.push(&[[4, -4], [i16::MIN, i16::MAX], [6, 6]]));
        assert_eq!(ring.len(), 4);
        let mut seen = Vec::new();
        while let Some(frame) = ring.peek(0) {
            seen.push(frame);
            ring.pop();
        }
        assert_eq!(seen, [[3, -3], [4, -4], [i16::MIN, i16::MAX], [6, 6]]);
        ring.pop();
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn the_mixer_fills_from_low_water_and_waits_while_full() {
        // Below low water: render until full.
        assert_eq!(step(0, false), (Step::Render, true));
        assert_eq!(step(LOW_WATER, false), (Step::Render, true));
        assert_eq!(step(CAPACITY - BLOCK, true), (Step::Render, true));
        // Full: wait until the device has played the surplus.
        let surplus = CAPACITY - BLOCK + 1 - LOW_WATER;
        let wait = Duration::from_micros(surplus as u64 * 1_000_000 / u64::from(RATE));
        assert_eq!(step(CAPACITY - BLOCK + 1, true), (Step::Wait(wait), false));
        // Above low water, not filling: wait for the rest.
        let (next, filling) = step(LOW_WATER + 1, false);
        assert!(!filling);
        assert_eq!(next, Step::Wait(Duration::from_micros(45)));
        assert_eq!(step(CAPACITY, false).0, Step::Wait(wait_for(CAPACITY)));
        // Between low water and full while filling: keep going.
        assert_eq!(step(LOW_WATER + 1, true), (Step::Render, true));
        // A wait is about an eighth of the ring at most.
        assert!(wait_for(CAPACITY) <= Duration::from_millis(24));
    }

    fn wait_for(len: usize) -> Duration {
        Duration::from_micros((len - LOW_WATER) as u64 * 1_000_000 / u64::from(RATE))
    }

    /// Waits up to five seconds for `done`.
    fn eventually(mut done: impl FnMut() -> bool) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        done()
    }

    #[test]
    fn the_mixer_thread_refills_the_ring_and_ends_with_its_channel() {
        let shared = Arc::new(Shared {
            ring: Ring::new(CAPACITY),
            failed: AtomicBool::new(false),
            underrun: AtomicBool::new(false),
        });
        let (inputs, received) = mpsc::channel();
        let mixer = Mixer::open_pack(&std::collections::BTreeMap::new());
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::spawn(move || mix(mixer, &received, &thread_shared));
        assert!(eventually(|| shared.ring.len() + BLOCK > CAPACITY));
        // The device plays the ring down past low water: it fills again.
        while shared.ring.len() > LOW_WATER - BLOCK {
            shared.ring.pop();
        }
        assert!(eventually(|| shared.ring.len() + BLOCK > CAPACITY));
        // Inputs reach it while it waits on a full ring.
        inputs.send(Input::Active(true)).expect("the mixer listens");
        // Dropping the game's end wakes it to end, though the ring is full.
        let full = shared.ring.len();
        drop(inputs);
        assert!(eventually(|| thread.is_finished()));
        assert_eq!(shared.ring.len(), full);
        thread.join().expect("the mixer thread ends cleanly");
    }

    /// A mono 22,050 Hz WAV of `frames` frames at a constant level.
    fn constant_wave(frames: u32) -> Vec<u8> {
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&(36 + frames * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        for field in [16u32.to_le_bytes(), [1, 0, 1, 0]] {
            wav.extend_from_slice(&field);
        }
        wav.extend_from_slice(&RATE.to_le_bytes());
        wav.extend_from_slice(&(RATE * 2).to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(frames * 2).to_le_bytes());
        for _ in 0..frames {
            wav.extend_from_slice(&10_000i16.to_le_bytes());
        }
        wav
    }

    /// The simulated device's rate and how many of its frames it takes
    /// at a time: a common default, a chunk of about 236 of the ring's.
    const DEVICE: (u64, usize) = (48_000, 512);

    /// What the device played in [`simulate`].
    #[derive(Debug, Default)]
    struct Played {
        /// Device frames that were not silent.
        audible: usize,
        /// Device frames the ring did not have.
        missing: usize,
        /// The fewest frames the ring held when the device took some.
        lowest: usize,
        /// How many times the thread woke.
        wakes: usize,
        /// A digest of every device frame.
        digest: u64,
    }

    /// Runs the mixer thread's [`Pump`] as [`mix`] does, on a clock in
    /// microseconds, against a [`DEVICE`] that takes a chunk at a time:
    /// an input wakes the thread at once, and otherwise its wait ending
    /// does. `events` are inputs at their times; the thread cannot run
    /// during `stall`. Runs for `until`. With `keep_full`, it runs a
    /// thread that fills the ring after every chunk the device takes
    /// instead, and is woken only by inputs.
    fn simulate(
        events: Vec<(u64, Input)>,
        stall: std::ops::Range<u64>,
        until: u64,
        keep_full: bool,
    ) -> Played {
        use std::collections::{BTreeMap, VecDeque};
        let (rate, chunk) = DEVICE;
        let mut mixer = Mixer::open_pack(&BTreeMap::from([("tone".into(), constant_wave(16_384))]));
        mixer.input(Input::FxVolume(10));
        let mut pump = Pump::new(mixer);
        let ring = Ring::new(CAPACITY);
        while pump.pump(&ring).is_none() {}
        let mut converter = Converter::new(rate as u32);
        let mut events = VecDeque::from(events);
        let mut played = Played {
            lowest: usize::MAX,
            ..Played::default()
        };
        let (mut wake_at, mut callbacks) = (0, 1);
        if keep_full {
            wake_at = u64::MAX;
        }
        loop {
            let callback_at = callbacks * chunk as u64 * 1_000_000 / rate;
            let input_at = events.front().map_or(u64::MAX, |&(at, _)| at);
            let mut thread_at = wake_at.min(input_at);
            if stall.contains(&thread_at) {
                thread_at = stall.end;
            }
            let now = thread_at.min(callback_at);
            if now >= until {
                return played;
            }
            if now == callback_at {
                played.lowest = played.lowest.min(ring.len());
                for _ in 0..chunk {
                    let frame = converter.next(&ring);
                    match frame {
                        Some(frame) if frame != [0.0, 0.0] => played.audible += 1,
                        Some(_) => {}
                        None => played.missing += 1,
                    }
                    let [l, r] = frame.unwrap_or([f32::NAN; 2]);
                    for word in [l.to_bits(), r.to_bits()] {
                        played.digest =
                            (played.digest ^ u64::from(word)).wrapping_mul(0x100_0000_01b3);
                    }
                }
                callbacks += 1;
                if keep_full {
                    while ring.len() + BLOCK <= CAPACITY {
                        pump.render(&ring);
                    }
                }
                continue;
            }
            played.wakes += 1;
            if keep_full {
                let (_, input) = events.pop_front().expect("only inputs wake it");
                pump.mixer.input(input);
                continue;
            }
            if input_at > now {
                pump.ran_down();
            }
            while events.front().is_some_and(|&(at, _)| at <= now) {
                let (_, input) = events.pop_front().expect("an input is due");
                pump.input(&ring, input);
            }
            wake_at = loop {
                if let Some(wait) = pump.pump(&ring) {
                    break now + wait.as_micros() as u64;
                }
            };
        }
    }

    #[test]
    fn a_sound_plays_from_its_input_to_the_next_wherever_the_thread_woke() {
        use sims_audio::SoundEvent;
        // Started and stopped 20 ms apart, at every phase of the
        // thread's waits: exactly what a thread that kept the ring full
        // plays, as one that polled for room did, within its polls.
        let play = || {
            Input::Events(vec![SoundEvent::Play {
                object: 0,
                name: "tone".into(),
            }])
        };
        let stop = || Input::Events(vec![SoundEvent::StopAll]);
        for start in (1_000..60_000).step_by(700) {
            let events = || vec![(start, play()), (start + 20_000, stop())];
            let played = simulate(events(), 0..0, 400_000, false);
            let full = simulate(events(), 0..0, 400_000, true);
            assert!(played.audible > 0, "started at {start} us: {played:?}");
            assert_eq!(
                (played.audible, played.digest, played.missing),
                (full.audible, full.digest, 0),
                "started at {start} us"
            );
        }
    }

    #[test]
    fn the_thread_wakes_once_a_refill_and_keeps_the_ring_ahead() {
        // With no input, it wakes once for each eighth of the ring the
        // device plays, give or take, never polling for the device's next
        // chunk, and the device never finds the ring below low water less
        // a chunk.
        let played = simulate(Vec::new(), 0..0, 2_000_000, false);
        let refills = 2 * RATE as usize / (CAPACITY - LOW_WATER);
        assert!(played.wakes <= refills + refills / 4, "{played:?}");
        let (rate, chunk) = DEVICE;
        let chunk = (chunk * RATE as usize).div_ceil(rate as usize);
        assert!(played.lowest + chunk >= LOW_WATER, "{played:?}");
        assert_eq!(played.missing, 0);
        // So the thread can stall for 145 ms whenever it stalls, with or
        // without inputs, and the device never runs dry.
        let inputs = || (1..40).map(|i| (i * 23_000, Input::Active(true))).collect();
        for start in (0..100_000).step_by(1_300) {
            for events in [Vec::new(), inputs()] {
                let played = simulate(events, start..start + 145_000, 600_000, false);
                assert_eq!(played.missing, 0, "stalled at {start} us: {played:?}");
            }
        }
    }

    #[test]
    fn the_converter_stays_in_range_and_keeps_the_rate() {
        for rate in [11_025, 22_050, 44_100, 48_000] {
            let mut converter = Converter::new(rate);
            let ring = Ring::new(22_050);
            let frames: Vec<[i16; 2]> = (0..22_050)
                .map(|i| {
                    if i % 2 == 0 {
                        [30_000; 2]
                    } else {
                        [-30_000; 2]
                    }
                })
                .collect();
            assert!(ring.push(&frames));
            let mut out = 0usize;
            while let Some([l, r]) = converter.next(&ring) {
                assert!(l.abs() <= 30_000.0 / 32_768.0 + 1e-6 && (l - r).abs() < 1e-6);
                out += 1;
            }
            let expected = 22_050 * rate as usize / RATE as usize;
            assert!(
                out.abs_diff(expected) <= expected / 1000 + 2,
                "{rate}: {out}"
            );
        }
    }
}
