//! The mixer: its inputs and voices, the open-pack audio bank and WAV decoding, rendering, and spatial and stereo gains.

use super::*;

/// What the mixer is told between blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Events from a tick, in order.
    Events(Vec<SoundEvent>),
    /// The hour of the game's clock (global 0), sent after
    /// [`Input::Sources`] and [`Input::View`]. Once set, a change of
    /// hour runs kind 33 (`camera_moved`), as the original's clock does
    /// at minute zero (`0x46d4d3` → `0x4f66bc`..`0x4f66c6` → `0x57aac5`),
    /// except to hour 0: at midnight the clock's signal is the day's
    /// (0xdc, `0x46d3fe`), whose case sends nothing.
    Hour(u32),
    /// The clock was set to this hour at minute 0 (0x46d86f, the hour
    /// cheat 0x4f91ba): the setter raises the minute's signal (0x46d87a)
    /// whatever the hour was, so kind 33 runs even to the hour already
    /// shown and to 00:00, unlike [`Input::Hour`]'s rollover.
    ClockSet(u32),
    /// The ambience's camera value (see the module documentation).
    View(i32),
    /// The game's speed (global 16). The mixer sets the scripts' speed
    /// register from it ([`speed_register`]) when the next event comes, as
    /// the original does ([`Mixer::input`]).
    Speed(i16),
    /// What the sound scripts may ask about the lot's objects, shared zero-copy
    /// between the UI thread's [`Feed`] and the mixer thread.
    Sources(Arc<Snapshot>),
    /// The camera moved (kind 33): sent after the [`Input::Sources`]
    /// and [`Input::View`] that show the lot through the moved camera.
    Camera,
    /// The window gained or lost focus (kind 25, `0x4f7608` → `0x4f76d5`).
    Active(bool),
    /// Sound effects volume slider step `0..=10` (kind 37, `0x4e6182` → `0x57408f`).
    FxVolume(u8),
    /// Music volume slider step `0..=10` (kind 38, `0x4e61bb` → `0x5740f9`).
    MusicVolume(u8),
    /// Voice volume slider step `0..=10` (kind 39, `0x4e61f4` → `0x57410d`).
    VoxVolume(u8),
    /// Streaming mode music transition (`kSetMusicMode`, `0x575170`).
    MusicMode(MusicMode),
    /// Native 1.91 FSC ambience score mode (`0..=3`, `kSetAmbienceMode` at `0x573f7a`).
    AmbienceMode(u32),
    /// Environmental lot ambience zone (`Residential`, `Downtown`, `Vacation*`,
    /// `StudioTown`, `MagicTown`).
    AmbienceZone(AmbienceZone),
    /// Camera zoom level (`1` = Far, `2` = Medium, `3` = Near, matching
    /// [`sims_render::Zoom::level`]) for environmental ambience attenuation.
    Zoom(u32),
    /// Tunes an in-lot stereo or TV emitter (`object_id`) to `station`.
    RadioTune { emitter: u32, station: StationId },
    /// Skips to the next shuffled track on an active stereo/TV emitter.
    RadioSkip { emitter: u32 },
    /// Turns off one active stereo/TV emitter.
    RadioStop { emitter: u32 },
    /// Stops all active stereo/TV emitters.
    RadioStopAll,
    /// Plays a Simlish voice clip from [`VoiceCatalog`] (for Sim speech/reactions
    /// or Create-a-Sim voice previews).
    PlayVoice {
        voice: VoiceAgeGender,
        category: Option<String>,
        pitch: VoicePitch,
        seed: u64,
        /// Optional lot object ID for spatial placement & pause gating (`None`
        /// for UI / Create-a-Family previews).
        object: Option<u32>,
    },
    /// Stops all active Simlish voice streams immediately.
    StopVoices,
}

/// Maximum concurrent [`VoiceStream`] instances mixed simultaneously.
const MAX_ACTIVE_VOICES: usize = 16;

struct ActiveVoice {
    stream: VoiceStream,
    object: Option<u32>,
}

/// Pre-decoded mono PCM16 clip at [`RATE`] (22,050 Hz) for standalone
/// `open-pack/` synthesized WAV playback.
struct OpenPackActiveClip {
    samples: Arc<[i16]>,
    cursor: usize,
    object: Option<u32>,
}

/// Clean-room synthesized WAV sound bank loaded from `sims_antics::StandalonePack`.
struct OpenPackAudioBank {
    /// Lowercased FWAV sound event name -> mono 16-bit PCM resampled to `RATE`.
    clips: BTreeMap<String, Arc<[i16]>>,
    active: Vec<OpenPackActiveClip>,
}

impl OpenPackAudioBank {
    fn from_wav_map(wavs: &BTreeMap<String, Vec<u8>>) -> Self {
        let mut clips = BTreeMap::new();
        for (name, bytes) in wavs {
            if let Some(samples) = decode_pcm16_wav_to_mono_rate(bytes, RATE) {
                clips.insert(name.to_ascii_lowercase(), Arc::from(samples));
            }
        }
        Self {
            clips,
            active: Vec::new(),
        }
    }

    fn trigger(&mut self, name: &str, object: Option<u32>) -> bool {
        let key = name.to_ascii_lowercase();
        let Some(samples) = self.clips.get(&key) else {
            return false;
        };
        if self.active.len() >= MAX_ACTIVE_VOICES {
            self.active.remove(0);
        }
        self.active.push(OpenPackActiveClip {
            samples: Arc::clone(samples),
            cursor: 0,
            object,
        });
        true
    }
}

/// Decodes a standard uncompressed 16-bit PCM RIFF/WAVE buffer into mono `i16`
/// samples resampled cleanly via linear interpolation to `target_rate`.
fn decode_pcm16_wav_to_mono_rate(bytes: &[u8], target_rate: u32) -> Option<Vec<i16>> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.checked_add(size)?.min(bytes.len());
        let payload = &bytes[payload_start..payload_end];
        if tag == b"fmt " && payload.len() >= 16 {
            let audio_format = u16::from_le_bytes(payload[0..2].try_into().ok()?);
            if audio_format != 1 {
                return None;
            }
            channels = u16::from_le_bytes(payload[2..4].try_into().ok()?);
            sample_rate = u32::from_le_bytes(payload[4..8].try_into().ok()?);
            bits_per_sample = u16::from_le_bytes(payload[14..16].try_into().ok()?);
        } else if tag == b"data" {
            data = Some(payload);
        }
        pos = payload_start.saturating_add(size + (size & 1));
    }
    let pcm_bytes = data?;
    if channels == 0 || sample_rate == 0 || bits_per_sample != 16 {
        return None;
    }
    let frame_bytes = usize::from(channels) * 2;
    let frame_count = pcm_bytes.len() / frame_bytes;
    if frame_count == 0 {
        return None;
    }
    let mut mono = Vec::with_capacity(frame_count);
    for frame in pcm_bytes.chunks_exact(frame_bytes) {
        let mut sum = 0i32;
        for &ch in frame.as_chunks::<2>().0 {
            sum += i32::from(i16::from_le_bytes(ch));
        }
        mono.push((sum / i32::from(channels)) as i16);
    }
    if sample_rate == target_rate || target_rate == 0 {
        return Some(mono);
    }
    let out_len =
        ((mono.len() as u64) * u64::from(target_rate) / u64::from(sample_rate)).max(1) as usize;
    let mut resampled = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * (sample_rate as f64) / (target_rate as f64);
        let idx = (src_pos as usize).min(mono.len() - 1);
        let next = (idx + 1).min(mono.len() - 1);
        let frac = src_pos - idx as f64;
        let sample = mono[idx] as f64 * (1.0 - frac) + mono[next] as f64 * frac;
        resampled.push(
            sample
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16,
        );
    }
    Some(resampled)
}

/// The sound player with every module, station and ambient score of an
/// install, paired with streaming Neighborhood/Buy/Build/expansion mode music,
/// in-lot stereo/TV radio streaming, environmental lot ambience beds, and
/// Simlish voice bank playback.
pub struct Mixer {
    player: Player<Arc<SoundFiles>>,
    music: ModeMusicPlayer<Arc<SoundFiles>>,
    radio: RadioPlayer<Arc<SoundFiles>>,
    ambience: AmbienceMixer<Arc<SoundFiles>>,
    voices: VoiceCatalog,
    active_voices: Vec<ActiveVoice>,
    voice_scratch: Vec<i16>,
    open_pack_bank: Option<OpenPackAudioBank>,
    hour: u32,
    view: i32,
    sources: Arc<Snapshot>,
    /// Whether the host window is focused (`Input::Active`).
    active: bool,
    /// Whether live gameplay audio is paused (`SoundEvent::Pause` / `Unpause`).
    paused_by_game: bool,
    /// The game's speed (global 16) last sent ([`Input::Speed`]).
    speed: i16,
    /// The speed the speed register was last set from, or −1 before the
    /// first (the original's 0x6ceb18, −1 in its image).
    speed_set: i16,
    /// Whether an active lot has enabled the streaming environmental ambience bed.
    ambience_active: bool,
    /// Faults already reported, so each is reported once.
    reported: BTreeSet<String>,
}

/// A [`Mixer`]'s mode music, radio and ambience players and voice catalog.
type StreamedPlayers = (
    ModeMusicPlayer<Arc<SoundFiles>>,
    RadioPlayer<Arc<SoundFiles>>,
    AmbienceMixer<Arc<SoundFiles>>,
    VoiceCatalog,
);

/// The mode music, radio and ambience players and the voice catalog over
/// `files`.
fn streamed_players(files: &Arc<SoundFiles>) -> StreamedPlayers {
    let catalog = ModeCatalog::from_sound_files(files, true, ALL_EXPANSIONS);
    let music = ModeMusicPlayer::new(catalog, Arc::clone(files), SEED);
    let radio_catalog = RadioCatalog::from_sound_files(files);
    let radio = RadioPlayer::new(radio_catalog, Arc::clone(files), SEED ^ 0x5241_4449);
    let ambience_catalog = AmbienceCatalog::from_sound_files(files);
    let ambience = AmbienceMixer::new(ambience_catalog, Arc::clone(files));
    let voices = VoiceCatalog::from_shared_sound_files(Arc::clone(files));
    (music, radio, ambience, voices)
}

impl Mixer {
    /// Reads the install's sound files at `root`. The download modules
    /// read are those in the folders of the downloaded objects, in their
    /// order (`0x43bdc5`, `sound/downloads.rs`); the install is
    /// indexed for them while its sound files are listed.
    pub fn open(root: &Path) -> Result<Self, String> {
        let (files, folders) = std::thread::scope(|scope| {
            let folders = scope.spawn(|| downloads::install_download_folders(root));
            let files = SoundFiles::scan(root);
            (files, folders.join().unwrap_or_default())
        });
        let files = Arc::new(files.map_err(|e| format!("sound files: {e}"))?);
        let modules = downloads::load_modules(&files, &folders)?;
        let lists = StationLists::build(&files);
        let (music, radio, ambience, voices) = streamed_players(&files);
        let mut player = Player::new(modules, Arc::clone(&files), SEED);
        player.add_stations(&lists);
        player.add_scores(&files);
        Ok(Self {
            player,
            music,
            radio,
            ambience,
            voices,
            active_voices: Vec::new(),
            voice_scratch: Vec::new(),
            open_pack_bank: None,
            hour: u32::MAX,
            view: 0,
            sources: Arc::new(Snapshot::default()),
            active: true,
            paused_by_game: false,
            speed: sims_sim::speed::NORMAL,
            speed_set: -1,
            ambience_active: false,
            reported: BTreeSet::new(),
        })
    }

    /// Creates a clean-room standalone [`Mixer`] backed solely by synthesized
    /// PCM WAV clips from `open-pack/` (zero commercial `SoundData` required).
    pub fn open_pack(wavs: &BTreeMap<String, Vec<u8>>) -> Self {
        let files = Arc::new(SoundFiles::default());
        let (music, radio, ambience, voices) = streamed_players(&files);
        let player = Player::new(Vec::new(), Arc::clone(&files), SEED);
        Self {
            player,
            music,
            radio,
            ambience,
            voices,
            active_voices: Vec::new(),
            voice_scratch: Vec::new(),
            open_pack_bank: Some(OpenPackAudioBank::from_wav_map(wavs)),
            hour: u32::MAX,
            view: 0,
            sources: Arc::new(Snapshot::default()),
            active: true,
            paused_by_game: false,
            speed: sims_sim::speed::NORMAL,
            speed_set: -1,
            ambience_active: false,
            reported: BTreeSet::new(),
        }
    }

    /// Number of currently playing standalone `open-pack/` synthesized WAV clips.
    pub fn active_open_pack_clips(&self) -> usize {
        self.open_pack_bank.as_ref().map_or(0, |b| b.active.len())
    }

    fn start_voice_stream(&mut self, stream: VoiceStream, object: Option<u32>) {
        if let Some(obj) = object {
            self.active_voices.retain(|v| v.object != Some(obj));
        } else {
            // Keep only one UI / CAF preview voice active at once so rapid
            // appearance clicks stay crisp rather than overlapping.
            self.active_voices.retain(|v| v.object.is_some());
        }
        if self.active_voices.len() >= MAX_ACTIVE_VOICES {
            self.active_voices.remove(0);
        }
        self.active_voices.push(ActiveVoice { stream, object });
    }

    fn mix_active_voices(&mut self, out: &mut [i16]) {
        if !self.active || self.active_voices.is_empty() || out.is_empty() {
            return;
        }
        let vox_step = self.player.vox_volume_step();
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        let mut scratch = std::mem::take(&mut self.voice_scratch);
        for voice in &mut self.active_voices {
            if voice.object.is_some() && self.paused_by_game {
                continue;
            }
            let ch = usize::from(voice.stream.channels());
            if ch == 0 {
                continue;
            }
            scratch.resize(frames * ch, 0i16);
            let read = voice.stream.read_frames(&mut scratch);
            if read == 0 || vox_step == 0 {
                continue;
            }
            let spatial = voice
                .object
                .map(|obj| spatial_for_object(&self.sources, obj));
            let [left_gain, right_gain] = voice_stereo_gains(vox_step, spatial);
            if left_gain <= 0.0 && right_gain <= 0.0 {
                continue;
            }
            for i in 0..read {
                let (sl, sr) = if ch == 1 {
                    let s = f32::from(scratch[i]);
                    (s, s)
                } else {
                    (f32::from(scratch[i * ch]), f32::from(scratch[i * ch + 1]))
                };
                let dl = (f32::from(out[i * 2]) + sl * left_gain)
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                    as i16;
                let dr = (f32::from(out[i * 2 + 1]) + sr * right_gain)
                    .round()
                    .clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                    as i16;
                out[i * 2] = dl;
                out[i * 2 + 1] = dr;
            }
        }
        self.voice_scratch = scratch;
        self.active_voices.retain(|v| !v.stream.is_finished());
    }

    fn sync_stream_pause(&mut self) {
        let paused = !self.active || self.paused_by_game;
        self.radio.set_paused(paused);
        self.ambience.set_paused(paused);
    }

    fn spatial_for_emitter(&self, emitter_id: u32) -> SpatialAttenuation {
        spatial_for_object(&self.sources, emitter_id)
    }

    fn refresh_radio_spatial(&mut self) {
        if self.radio.active_emitters() == 0 {
            return;
        }
        let ids: Vec<u32> = self
            .sources
            .screen
            .keys()
            .filter_map(|&id| u32::try_from(id).ok())
            .filter(|&id| self.radio.emitter_station(id).is_some())
            .collect();
        for id in ids {
            let spatial = self.spatial_for_emitter(id);
            self.radio.set_emitter_spatial(id, spatial);
        }
    }

    /// The scripts' speed register as it stands.
    #[cfg(test)]
    pub(super) fn speed_global(&self) -> i32 {
        self.player.global(SPEED_REGISTER)
    }

    /// Sets the scripts' speed register from the game's speed if it was
    /// last set from another (0x57367c..0x5736a9).
    fn sync_speed(&mut self) {
        if self.speed != self.speed_set {
            self.speed_set = self.speed;
            self.player
                .set_global(SPEED_REGISTER, speed_register(self.speed));
        }
    }

    /// Takes one input.
    ///
    /// *(code)* Before each sound event of any kind, the original's
    /// handler (0x573338) sets the scripts' speed register when the game's
    /// speed is not the one it last set it from (0x57365f..0x5736a9,
    /// 0x6ceb18), unless its application object's state (0x6f6374 +0xe8,
    /// set to 5 at 0x5e3c2b) is 5, which this port does not have. So a
    /// change of speed reaches the scripts with the next event, not at
    /// once; the inputs here that are events do the same
    /// (`Mixer::sync_speed`).
    pub fn input(&mut self, input: Input) {
        let event = match &input {
            Input::Events(events) => !events.is_empty(),
            Input::Hour(hour) => self.hour != u32::MAX && self.hour != *hour && *hour != 0,
            Input::ClockSet(_)
            | Input::Camera
            | Input::Active(_)
            | Input::FxVolume(_)
            | Input::MusicVolume(_)
            | Input::VoxVolume(_)
            | Input::MusicMode(_)
            | Input::AmbienceMode(_) => true,
            _ => false,
        };
        if event {
            self.sync_speed();
        }
        match input {
            Input::Events(events) => {
                // Placed where the last snapshot has their objects, which
                // the game sends before a tick's events.
                for event in &events {
                    match event {
                        SoundEvent::StopAll => {
                            self.music.stop();
                            self.radio.stop_all();
                            self.ambience.stop();
                            self.active_voices.clear();
                            if let Some(bank) = &mut self.open_pack_bank {
                                bank.active.clear();
                            }
                            self.ambience_active = false;
                            self.paused_by_game = false;
                            self.sync_stream_pause();
                        }
                        SoundEvent::Pause => {
                            self.paused_by_game = true;
                            self.sync_stream_pause();
                        }
                        SoundEvent::Unpause => {
                            self.paused_by_game = false;
                            self.sync_stream_pause();
                        }
                        SoundEvent::StopObject { object } => {
                            self.radio.stop_emitter(*object);
                            self.active_voices.retain(|v| v.object != Some(*object));
                            if let Some(bank) = &mut self.open_pack_bank {
                                bank.active.retain(|c| c.object != Some(*object));
                            }
                        }
                        SoundEvent::Play { object, name } => {
                            if let Some(bank) = &mut self.open_pack_bank {
                                let obj = (*object != 0).then_some(*object);
                                if !self.active {
                                    if bank.clips.contains_key(&name.to_ascii_lowercase()) {
                                        continue;
                                    }
                                } else if bank.trigger(name, obj) {
                                    continue;
                                }
                            }
                            if is_radio_stop_event(name) {
                                self.radio.stop_emitter(*object);
                            } else if let Some(station) = station_for_sound_event(name) {
                                let spatial = self.spatial_for_emitter(*object);
                                if self.radio.tune(*object, station, spatial) {
                                    continue;
                                }
                            } else if name.eq_ignore_ascii_case("radio_next_song")
                                && self.radio.skip_track(*object)
                            {
                                continue;
                            } else if let Some(clip) = self.voices.resolve_path(name) {
                                // Match 1.91 kind 25 (`0x573c64`): skip one-shot voice
                                // starts while window focus is inactive rather than
                                // queueing a burst that plays on refocus.
                                if !self.active {
                                    continue;
                                }
                                if let Ok(stream) =
                                    self.voices.open_stream(clip, VoicePitch::NATIVE, RATE)
                                {
                                    let obj = (*object != 0).then_some(*object);
                                    self.start_voice_stream(stream, obj);
                                    continue;
                                }
                            }
                        }
                    }
                    self.player.handle(event, &*self.sources);
                }
                if self.music.is_playing() {
                    self.player.stop_main_music();
                }
            }
            Input::ClockSet(hour) => {
                self.hour = hour;
                if self.ambience_active {
                    self.ambience.set_hour((hour % 24) as u8);
                }
                self.player
                    .camera_moved(self.view, self.hour, &*self.sources);
            }
            Input::Hour(hour) => {
                let changed = self.hour != u32::MAX && self.hour != hour && hour != 0;
                self.hour = hour;
                if self.ambience_active {
                    self.ambience.set_hour((hour % 24) as u8);
                }
                if changed {
                    self.player
                        .camera_moved(self.view, self.hour, &*self.sources);
                }
            }
            Input::View(view) => {
                self.view = view;
                self.ambience.set_outdoor_percent(view.clamp(0, 100) as u8);
            }
            Input::Sources(sources) => {
                self.sources = sources;
                self.refresh_radio_spatial();
            }
            Input::Camera => {
                self.player
                    .camera_moved(self.view, self.hour, &*self.sources);
                self.refresh_radio_spatial();
            }
            Input::Active(active) => {
                self.active = active;
                self.player.set_active(active, &*self.sources);
                self.music.set_paused(!active);
                self.sync_stream_pause();
            }
            Input::FxVolume(step) => {
                let idx = usize::from(step);
                self.player.set_fx_volume_step(idx, &*self.sources);
                self.radio.set_fx_volume_step(idx);
                self.ambience.set_volume_step(idx);
            }
            Input::MusicVolume(step) => {
                let idx = usize::from(step);
                self.player.set_music_volume_step(idx);
                self.music.set_volume_step(idx);
                self.radio.set_music_volume_step(idx);
            }
            Input::VoxVolume(step) => self.player.set_vox_volume_step(usize::from(step)),
            Input::Speed(speed) => self.speed = speed,
            Input::MusicMode(mode) => {
                self.music.set_mode(mode);
                if self.music.is_playing() {
                    self.player.stop_main_music();
                }
            }
            Input::AmbienceMode(mode) => {
                self.player.set_ambience_mode_id(mode, &*self.sources);
            }
            Input::AmbienceZone(zone) => {
                self.ambience_active = true;
                self.ambience.set_zone(zone);
                if self.hour != u32::MAX {
                    self.ambience.set_hour((self.hour % 24) as u8);
                }
                self.ambience
                    .set_outdoor_percent(self.view.clamp(0, 100) as u8);
            }
            Input::Zoom(zoom) => {
                self.ambience.set_zoom(zoom_level_from_u32(zoom));
            }
            Input::RadioTune { emitter, station } => {
                let spatial = self.spatial_for_emitter(emitter);
                self.radio.tune(emitter, station, spatial);
            }
            Input::RadioSkip { emitter } => {
                self.radio.skip_track(emitter);
            }
            Input::RadioStop { emitter } => {
                self.radio.stop_emitter(emitter);
            }
            Input::RadioStopAll => {
                self.radio.stop_all();
            }
            Input::PlayVoice {
                voice,
                category,
                pitch,
                seed,
                object,
            } => {
                if !self.active {
                    return;
                }
                let clip = self
                    .voices
                    .pick(voice, category.as_deref(), seed)
                    .or_else(|| self.voices.pick(voice, None, seed));
                if let Some(clip) = clip
                    && let Ok(stream) = self.voices.open_stream(clip, pitch, RATE)
                {
                    self.start_voice_stream(stream, object);
                }
            }
            Input::StopVoices => {
                self.active_voices.clear();
            }
        }
    }

    /// Current `[fx, music, vox]` slider steps (`0..=10`) stored in the player.
    pub fn volume_steps(&self) -> [u8; 3] {
        [
            self.player.fx_volume_step(),
            self.player.music_volume_step(),
            self.player.vox_volume_step(),
        ]
    }

    /// Current streaming mode-music station.
    pub fn music_mode(&self) -> MusicMode {
        self.music.mode()
    }

    /// Whether streaming mode music currently has an active or fading deck.
    pub fn music_playing(&self) -> bool {
        self.music.is_playing()
    }

    /// In-lot streaming stereo/TV radio player.
    pub fn radio(&self) -> &RadioPlayer<Arc<SoundFiles>> {
        &self.radio
    }

    /// Streaming environmental lot ambience mixer.
    pub fn ambience(&self) -> &AmbienceMixer<Arc<SoundFiles>> {
        &self.ambience
    }

    /// Indexed Simlish voice bank catalog.
    pub fn voices(&self) -> &VoiceCatalog {
        &self.voices
    }

    /// Number of currently playing Simlish [`VoiceStream`] instances.
    pub fn active_voice_count(&self) -> usize {
        self.active_voices.len()
    }

    /// Renders `frames` stereo frames at [`sims_audio::player::RATE`],
    /// moving the ambience's cursor to the latest hour and view first, then
    /// mixing streaming mode music, stereo/TV radio, environmental ambience,
    /// and Simlish voice playback into the output buffer.
    pub fn render(&mut self, frames: usize) -> Vec<i16> {
        let mut out = Vec::new();
        self.render_into(frames, &mut out);
        out
    }

    /// Renders `frames` stereo frames into `out`, reusing `out`'s allocation
    /// and the mixer's internal voice scratch buffer for zero steady-state
    /// per-block heap allocations.
    pub fn render_into(&mut self, frames: usize, out: &mut Vec<i16>) {
        self.player.render_stereo_into(frames, &*self.sources, out);
        self.music.mix_into_stereo(out);
        self.radio.mix_into_stereo(out);
        // When HIT's native FSC ambience score is started, skip layering the
        // fallback streaming bed so beach/outdoor loops never double up.
        if !self
            .player
            .ambience()
            .is_some_and(sims_audio::ambience::Fresh::is_started)
        {
            self.ambience.mix_into_stereo(out);
        }
        self.mix_active_voices(out);
        self.mix_open_pack_clips(out);
    }

    fn mix_open_pack_clips(&mut self, out: &mut [i16]) {
        let Some(bank) = &mut self.open_pack_bank else {
            return;
        };
        if !self.active || bank.active.is_empty() || out.is_empty() {
            return;
        }
        let fx_step = self.player.fx_volume_step();
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        for clip in &mut bank.active {
            if clip.object.is_some() && self.paused_by_game {
                continue;
            }
            let remaining = clip.samples.len().saturating_sub(clip.cursor);
            let n = remaining.min(frames);
            let spatial = clip
                .object
                .map(|obj| spatial_for_object(&self.sources, obj));
            let [left_gain, right_gain] = slider_stereo_gains(fx_step, spatial);
            if left_gain > 0.0 || right_gain > 0.0 {
                for i in 0..n {
                    let s = f32::from(clip.samples[clip.cursor + i]);
                    let li = i * 2;
                    let ri = li + 1;
                    out[li] = (f32::from(out[li]) + s * left_gain)
                        .round()
                        .clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                        as i16;
                    out[ri] = (f32::from(out[ri]) + s * right_gain)
                        .round()
                        .clamp(f32::from(i16::MIN), f32::from(i16::MAX))
                        as i16;
                }
            }
            clip.cursor = clip.cursor.saturating_add(n);
        }
        bank.active.retain(|c| c.cursor < c.samples.len());
    }

    /// Faults not reported yet, each once, up to `REPORTED` of them; a
    /// last line says when more are no longer shown. The player's list is
    /// emptied each time, so neither it nor this one grows without end.
    pub fn new_faults(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        for fault in self
            .player
            .faults
            .drain(..)
            .chain(self.music.faults.drain(..))
            .chain(self.radio.faults.drain(..))
        {
            if self.reported.len() >= REPORTED {
                continue;
            }
            if self.reported.insert(fault.clone()) {
                out.push(fault);
                if self.reported.len() == REPORTED {
                    out.push("further sound faults are not shown".into());
                }
            }
        }
        out
    }
}

/// Computes 1.91 screen-space [`SpatialAttenuation`] for `object_id` from
/// `sources` (`placement::project` with `SPL_NORMAL`), falling back to
/// `SpatialAttenuation::FULL` when the object has no screen projection.
fn spatial_for_object(sources: &Snapshot, object_id: u32) -> SpatialAttenuation {
    let key = object_id as i32;
    if let Some(proj) = sources.screen.get(&key) {
        let level = sources
            .positions
            .get(&key)
            .map_or(proj.shown_level, |pos| pos[2]);
        if let Ok(spatial) = SpatialAttenuation::from_projection(SPL_NORMAL, level, proj) {
            return spatial;
        }
    }
    SpatialAttenuation::FULL
}

/// Converts a 1.91 slider step (`0..=10`, [`VOLUME_STEPS`] at `0x67156c`) and
/// optional [`SpatialAttenuation`] (`volume: 0..=1024`, `pan: 0..=1024` with
/// `512` at center) into linear `[left, right]` stereo gains using 1.91's exact
/// DirectSound logarithmic dB curve ([`sims_audio::levels`]).
pub fn slider_stereo_gains(step: u8, spatial: Option<SpatialAttenuation>) -> [f32; 2] {
    let group_vol = VOLUME_STEPS[usize::from(step.min(10))];
    if group_vol <= 0 {
        return [0.0, 0.0];
    }
    let spatial = spatial.unwrap_or(SpatialAttenuation::FULL);
    if spatial.volume <= 0 {
        return [0.0, 0.0];
    }
    let eff_vol = (i64::from(spatial.volume) * i64::from(group_vol)) / 1024;
    if eff_vol <= 0 {
        return [0.0, 0.0];
    }
    let att = levels::attenuation(eff_vol, 1024);
    let [gl, gr] = levels::gains(att, levels::pan(spatial.pan));
    [gl as f32 / 65536.0, gr as f32 / 65536.0]
}

/// Converts a 1.91 `vox_volume_step` (`0..=10`) and optional [`SpatialAttenuation`]
/// (`volume: 0..=1024`, `pan: 0..=1024` with `512` at center) into linear `[left, right]`
/// stereo gains using the exact same [`sims_audio::levels`] conversion as [`RadioPlayer`].
pub fn voice_stereo_gains(vox_step: u8, spatial: Option<SpatialAttenuation>) -> [f32; 2] {
    slider_stereo_gains(vox_step, spatial)
}
