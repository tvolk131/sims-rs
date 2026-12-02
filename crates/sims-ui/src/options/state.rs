//! The Options settings (`cTSOptions`): per-lot visibility, the Graphics,
//! Sound and Play subpanels, the `OPTN` chunk, and applying a command.

use super::*;

/// Per-lot Options control visibility rules from Complete Collection 1.91
/// (`0x4f2490..0x4f24e7`, `0x5174ac..0x5174c5`, `0x5177aa..0x517833`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LotVisibility {
    /// Whether the Save action button is visible (`!no_save`, `0x5174ac..0x5174c5`).
    pub can_save: bool,
    /// Whether the Play subpanel's Free Will label and checkbox are visible
    /// (`0x5177aa..0x51788e`: hidden on Downtown `21..=30` (`0x40749a`),
    /// Studio Town `81..=89` (`0x4074b1`), and Magic Town `93..=98` (`0x428825`);
    /// explicitly shown on Vacation Island `40..=49` (`0x4074c8`),
    /// Old Town Community (`zoning == 2`, `0x40747c`), and Residential lots).
    pub show_free_will: bool,
    /// Whether the Play subpanel's Reset Tutorial button is visible
    /// (`0x5175d5..0x5175f4`, `0x40745f`: residential lots only).
    pub show_reset_tutorial: bool,
}

impl LotVisibility {
    /// Computes native Options visibility from the lot's ID (`globals[10]`,
    /// house `+0x24`), neighborhood zoning (`0x42b9e3`: 1 residential, 2
    /// community/Studio Town), whether a family occupies the lot
    /// (`[lot + 0x10c] != 0`), and whether the lot is open in edit/build mode
    /// (`[house + 0x50] != 0`).
    pub const fn for_lot(
        lot_id: i16,
        zoning: Option<i32>,
        has_family: bool,
        edit_mode: bool,
    ) -> Self {
        let is_residential = matches!(zoning, Some(1));
        let is_downtown = lot_id >= 21 && lot_id <= 30;
        let is_studio_town = lot_id >= 81 && lot_id <= 89;
        let is_magic_town = lot_id >= 93 && lot_id <= 98;
        // 0x4f2490..0x4f24e7: community/Studio Town (zoning == 2) or Magic Town
        // lots 93..=99 (`0x5d..=0x63`) cannot save while visiting (`!edit_mode`);
        // other lots cannot save while visiting without an active family.
        let no_save = if matches!(zoning, Some(2)) || (lot_id >= 93 && lot_id <= 99) {
            !edit_mode
        } else {
            !edit_mode && !has_family
        };
        Self {
            can_save: !no_save,
            // 0x5177b2 (`0x40749a` Downtown 21..=30), 0x51780a (`0x4074b1`
            // Studio Town 81..=89), and 0x51781b (`0x428825` Magic Town 93..=98)
            // hide Free Will; 0x51782c (`0x4074c8` Vacation Island 40..=49),
            // 0x51783d (`0x40747c` zoning == 2 Community), and Residential keep it visible.
            show_free_will: !(is_downtown || is_studio_town || is_magic_town),
            show_reset_tutorial: is_residential,
        }
    }

    /// Fallback visibility when only the residential boolean is supplied.
    pub const fn from_residential(residential: bool) -> Self {
        Self {
            can_save: residential,
            show_free_will: true,
            show_reset_tutorial: residential,
        }
    }
}

impl Default for LotVisibility {
    fn default() -> Self {
        Self::from_residential(true)
    }
}

/// Maximum volume slider step (`0..=10`, 11 steps matching `0x5153a8` and
/// `sims_audio::player::VOLUME_STEPS` at `0x67156c`).
pub const VOLUME_MAX: u8 = 10;

/// Graphics subpanel settings (`cTSOptions`, `0x4e5f5d..0x4e6090`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphicsOptions {
    /// Anti-aliasing (`[0x6f0189]`). Hidden in Complete Collection 1.91
    /// (`0x517485..0x51749b`), kept in state for parity.
    pub anti_alias: bool,
    /// Object shadows (`[0x6f0188]`, `0x4e5fac`).
    pub shadows: bool,
    /// Object lighting (`[0x6f018a]`, `0x4e5fcf`).
    pub lighting: bool,
    /// Interface effects / UI translucency (`0x4e5ff2`).
    pub interface_effects: bool,
    /// Terrain detail (`0x4e6000` / `0x4e6025`).
    pub terrain_detail: DetailLevel,
    /// Character detail (`0x4e606a` / `0x4e6085`).
    pub character_detail: DetailLevel,
}

impl Default for GraphicsOptions {
    fn default() -> Self {
        Self {
            anti_alias: false,
            shadows: true,
            lighting: true,
            interface_effects: true,
            terrain_detail: DetailLevel::High,
            character_detail: DetailLevel::High,
        }
    }
}

/// Sound subpanel settings (`0x4e6166..0x4e620e`): three 11-step (`0..=10`)
/// volume sliders corresponding to audio kinds 37, 38, and 39.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundOptions {
    /// Sound effects volume step `0..=10` (kind 37, `0x4e6182 -> 0x57ad03`).
    pub fx: u8,
    /// Music volume step `0..=10` (kind 38, `0x4e61bb -> 0x57ad6a`).
    pub music: u8,
    /// Voice volume step `0..=10` (kind 39, `0x4e61f4 -> 0x57add1`).
    pub vox: u8,
}

impl Default for SoundOptions {
    fn default() -> Self {
        Self {
            fx: VOLUME_MAX,
            music: VOLUME_MAX,
            vox: VOLUME_MAX,
        }
    }
}

impl SoundOptions {
    /// Reads the current step (`0..=10`) for `channel`.
    pub fn get(self, channel: VolumeChannel) -> u8 {
        match channel {
            VolumeChannel::Fx => self.fx,
            VolumeChannel::Music => self.music,
            VolumeChannel::Vox => self.vox,
        }
    }

    /// Sets `channel` to `step` (clamped to `0..=10`), returning whether the
    /// stored step changed.
    pub fn set(&mut self, channel: VolumeChannel, step: u8) -> bool {
        let clamped = step.min(VOLUME_MAX);
        let slot = match channel {
            VolumeChannel::Fx => &mut self.fx,
            VolumeChannel::Music => &mut self.music,
            VolumeChannel::Vox => &mut self.vox,
        };
        if *slot == clamped {
            false
        } else {
            *slot = clamped;
            true
        }
    }

    /// Returns `[fx, music, vox]`.
    pub fn steps(self) -> [u8; 3] {
        [self.fx, self.music, self.vox]
    }
}

/// Play subpanel settings (`0x4e6211..0x4e6310`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayOptions {
    /// Auto-centering (`[0x6c2981]`, `0x4e6211`).
    pub auto_centering: bool,
    /// Free will (`[0x6c2980]`, `0x4e6223`).
    pub free_will: bool,
    /// Edge scrolling (`[options + 0xc]`, `0x4e6242`).
    pub edge_scrolling: bool,
    /// Simulate in background (`![0x6c9fa1]`, `0x4e6229`).
    pub sim_in_background: bool,
    /// Quick tips (`[options + 2]`, `0x4e629d`).
    pub quick_tips: bool,
    /// Auto snapshot (`0x4e62ec`).
    pub auto_snapshot: bool,
    /// Live picture-in-picture (`0x4cfe18`).
    pub live_pip: bool,
    /// Export HTML (`0x4e6304`).
    pub export_html: bool,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            auto_centering: true,
            free_will: true,
            edge_scrolling: true,
            sim_in_background: false,
            quick_tips: false,
            auto_snapshot: true,
            live_pip: true,
            export_html: true,
        }
    }
}

/// Full state of the Options panel (`cWinOptions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OptionsState {
    /// Which subpanel is open (`[esi + 0xdc]`): `None` on initial open
    /// (`0x514083` / `0x5179eb` calls `ShowSubpanel(0)`), or one of Graphics,
    /// Sound, Play.
    pub tab: Option<OptionsTab>,
    /// Which Options setting's help balloon is currently open (`[esi + 0x194]`,
    /// `0x516719..0x51679a`).
    pub help: Option<OptionsHelp>,
    pub graphics: GraphicsOptions,
    pub sound: SoundOptions,
    pub play: PlayOptions,
    /// Native `cTSOptions` header flag `[esi + 0]` serialized at `Optn` byte 14
    /// (`0x4e6541..0x4e6554`), preserved across round-trips.
    pub opt_byte0: u8,
    /// Native `cTSOptions` field `[esi + 8]` serialized at `Optn` bytes 28..32
    /// (`0x4e6772..0x4e6780`), preserved across round-trips.
    pub opt_dword8: u32,
}

/// IFF chunk ID of the `Optn` preferences record inside `UserData/Options.iff`
/// (`0x4e64a6..0x4e64cd`: tag `Optn`, id `0x80` = 128).
pub const OPTN_CHUNK_ID: u16 = 128;

impl OptionsState {
    /// Decodes a native `Optn` chunk body (`cTSOptions::Serialize`,
    /// `0x4e6505..0x4e685e`, `UserData/Options.iff` chunk `Optn` id `128`).
    ///
    /// Exact 1.91 byte layout:
    /// - `12..14`: `u16` version
    /// - `14`: `[esi + 0]` (`opt_byte0`, `0x4e6545`)
    /// - `15`: `anti_alias` (`[0x6f0189]`, `0x4e6556..0x4e6579`)
    /// - `16`: `shadows` (`[0x6f0188]`, `0x4e658d`)
    /// - `17`: `lighting` (`[0x6f018a]`, `0x4e65be`)
    /// - `18`: `terrain_detail` (`0x4e65f1`)
    /// - `19`: `character_detail` (`0x4e6627`)
    /// - `20..=22`: `sound.{fx, music, vox}` (`0x4e6649..0x4e66b5`)
    /// - `23..=26`: `play.{auto_centering, free_will, edge_scrolling, sim_in_background}`
    ///   (`0x4e66c8..0x4e674e`)
    /// - `27`: `graphics.interface_effects` (`[esi + 1]`, `0x4e6753..0x4e676d`)
    /// - `28..32`: `[esi + 8]` (`opt_dword8`, version > 1, `0x4e6772`)
    /// - `32..=34`: `play.{quick_tips, auto_snapshot, live_pip}` (version > 2)
    /// - `35`: `play.export_html` (version > 3)
    ///
    /// Returns `None` if `body` is shorter than the 28-byte v1 header+payload
    /// or lacks the `'Optn'` LE signature (`6e 74 70 4f` at bytes `8..12`).
    pub fn from_optn(body: &[u8]) -> Option<Self> {
        if body.len() < 28 || &body[8..12] != b"ntpO" {
            return None;
        }
        let version = u16::from_le_bytes([body[12], body[13]]);
        let detail = |b: u8| match b {
            0 => DetailLevel::Low,
            1 => DetailLevel::Med,
            _ => DetailLevel::High,
        };
        let opt_dword8 = if version > 1 && body.len() >= 32 {
            u32::from_le_bytes([body[28], body[29], body[30], body[31]])
        } else {
            0
        };
        // `0x4e650f..0x4e6513` (`bl = 1`), `0x4e6814..0x4e681a` (`version <= 2`
        // defaults Quick Tips, Auto Snapshot, and Live PIP to `true`), and
        // `0x4e6842` (`version <= 3` defaults Export HTML to `true`).
        let (quick_tips, auto_snapshot, live_pip) = if version > 2 && body.len() >= 35 {
            (body[32] != 0, body[33] != 0, body[34] != 0)
        } else {
            (true, true, true)
        };
        let export_html = if version > 3 && body.len() >= 36 {
            body[35] != 0
        } else {
            true
        };
        Some(Self {
            tab: None,
            help: None,
            graphics: GraphicsOptions {
                // `0x4e6541..0x4e662c`, `0x4e6753..0x4e676d`:
                anti_alias: body[15] != 0,
                shadows: body[16] != 0,
                lighting: body[17] != 0,
                interface_effects: body[27] != 0,
                terrain_detail: detail(body[18]),
                character_detail: detail(body[19]),
            },
            sound: SoundOptions {
                // `0x4e6638..0x4e66c3`: FX, Music, Vox volume steps `0..=10`.
                fx: body[20].min(VOLUME_MAX),
                music: body[21].min(VOLUME_MAX),
                vox: body[22].min(VOLUME_MAX),
            },
            play: PlayOptions {
                // `0x4e66c8..0x4e674e`, `0x4e6784..0x4e6842`:
                auto_centering: body[23] != 0,
                free_will: body[24] != 0,
                edge_scrolling: body[25] != 0,
                sim_in_background: body[26] != 0,
                quick_tips,
                auto_snapshot,
                live_pip,
                export_html,
            },
            opt_byte0: u8::from(body[14] != 0),
            opt_dword8,
        })
    }

    /// Encodes this [`OptionsState`] as a 36-byte v4 native `Optn` chunk body
    /// (`cTSOptions::Serialize`, `0x4e6505..0x4e685e`).
    pub fn to_optn(&self) -> Vec<u8> {
        let mut body = Vec::with_capacity(36);
        // 12-byte native cRZSerialize header matching `UserData/Options.iff`.
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&62u32.to_le_bytes());
        body.extend_from_slice(b"ntpO");
        // Version 4 (matching installed Complete Collection `Options.iff`).
        body.extend_from_slice(&4u16.to_le_bytes());
        body.push(u8::from(self.opt_byte0 != 0));
        body.push(u8::from(self.graphics.anti_alias));
        body.push(u8::from(self.graphics.shadows));
        body.push(u8::from(self.graphics.lighting));
        body.push(self.graphics.terrain_detail as u8);
        body.push(self.graphics.character_detail as u8);
        body.push(self.sound.fx.min(VOLUME_MAX));
        body.push(self.sound.music.min(VOLUME_MAX));
        body.push(self.sound.vox.min(VOLUME_MAX));
        body.push(u8::from(self.play.auto_centering));
        body.push(u8::from(self.play.free_will));
        body.push(u8::from(self.play.edge_scrolling));
        body.push(u8::from(self.play.sim_in_background));
        body.push(u8::from(self.graphics.interface_effects));
        body.extend_from_slice(&self.opt_dword8.to_le_bytes());
        body.push(u8::from(self.play.quick_tips));
        body.push(u8::from(self.play.auto_snapshot));
        body.push(u8::from(self.play.live_pip));
        body.push(u8::from(self.play.export_html));
        body
    }

    /// Loads an `Options.iff` file from `path` (chunk `Optn` id `128`).
    pub fn load_iff(path: &std::path::Path) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(Error::Io)?;
        let iff = Iff::parse(bytes).map_err(Error::Format)?;
        let chunk = iff.get(b"Optn", OPTN_CHUNK_ID).ok_or_else(|| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Options.iff has no Optn 128 chunk",
            ))
        })?;
        Self::from_optn(iff.data(chunk)).ok_or_else(|| {
            Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid Optn chunk body",
            ))
        })
    }

    /// Loads preferences from the install's `UserData/Options.iff` (`Optn` 128).
    pub fn load_install(install: &Install) -> Result<Self> {
        let path = install
            .file("UserData/Options.iff")
            .map_err(Error::Content)?;
        Self::load_iff(&path)
    }

    /// Writes this [`OptionsState`] as a valid IFF 2.5 file containing chunk
    /// `Optn` id `128`, readable by [`OptionsState::load_iff`] and the original.
    pub fn save_iff(&self, path: &std::path::Path) -> Result<()> {
        let body = self.to_optn();
        let mut out = Vec::with_capacity(64 + 76 + body.len());
        let mut header = [0u8; 64];
        let sig = b"IFF FILE 2.5:TYPE FOLLOWED BY SIZE\0 JAMIE DOORNBOS & MAXIS 1\0\0\0\0";
        header[..60].copy_from_slice(&sig[..60]);
        out.extend_from_slice(&header);
        out.extend_from_slice(b"Optn");
        let chunk_size = u32::try_from(76 + body.len()).unwrap_or(u32::MAX);
        out.extend_from_slice(&chunk_size.to_be_bytes());
        out.extend_from_slice(&OPTN_CHUNK_ID.to_be_bytes());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 64]);
        out.extend_from_slice(&body);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(Error::Io)?;
        }
        std::fs::write(path, out).map_err(Error::Io)
    }

    /// Reads whether `toggle` is currently checked.
    pub fn is_checked(self, toggle: OptionsToggle) -> bool {
        match toggle {
            OptionsToggle::AntiAlias => self.graphics.anti_alias,
            OptionsToggle::Shadows => self.graphics.shadows,
            OptionsToggle::Lighting => self.graphics.lighting,
            OptionsToggle::InterfaceEffects => self.graphics.interface_effects,
            OptionsToggle::AutoCentering => self.play.auto_centering,
            OptionsToggle::FreeWill => self.play.free_will,
            OptionsToggle::EdgeScrolling => self.play.edge_scrolling,
            OptionsToggle::SimInBackground => self.play.sim_in_background,
            OptionsToggle::QuickTips => self.play.quick_tips,
            OptionsToggle::AutoSnapshot => self.play.auto_snapshot,
            OptionsToggle::LivePip => self.play.live_pip,
            OptionsToggle::ExportHtml => self.play.export_html,
        }
    }

    /// Reads the selected level of `radio`.
    pub fn detail(self, radio: OptionsRadio) -> DetailLevel {
        match radio {
            OptionsRadio::TerrainDetail => self.graphics.terrain_detail,
            OptionsRadio::CharacterDetail => self.graphics.character_detail,
        }
    }

    /// Applies an options-panel command, returning whether state changed.
    pub fn apply(&mut self, command: &Command) -> bool {
        match *command {
            Command::OpenOptionsTab(tab) => {
                // 0x5167d5..0x5167fb: clicking the active tab closes it to 0 (`None`).
                self.tab = if self.tab == Some(tab) {
                    None
                } else {
                    Some(tab)
                };
                self.help = None;
                true
            }
            Command::OptionsHelp(help) => {
                // 0x516719..0x51679a: clicking the same setting closes its
                // balloon; clicking another switches to that setting's balloon.
                self.help = if self.help == Some(help) {
                    None
                } else {
                    Some(help)
                };
                true
            }
            Command::ToggleOption(toggle) => {
                let slot = match toggle {
                    OptionsToggle::AntiAlias => &mut self.graphics.anti_alias,
                    OptionsToggle::Shadows => &mut self.graphics.shadows,
                    OptionsToggle::Lighting => &mut self.graphics.lighting,
                    OptionsToggle::InterfaceEffects => &mut self.graphics.interface_effects,
                    OptionsToggle::AutoCentering => &mut self.play.auto_centering,
                    OptionsToggle::FreeWill => &mut self.play.free_will,
                    OptionsToggle::EdgeScrolling => &mut self.play.edge_scrolling,
                    OptionsToggle::SimInBackground => &mut self.play.sim_in_background,
                    OptionsToggle::QuickTips => &mut self.play.quick_tips,
                    OptionsToggle::AutoSnapshot => &mut self.play.auto_snapshot,
                    OptionsToggle::LivePip => &mut self.play.live_pip,
                    OptionsToggle::ExportHtml => &mut self.play.export_html,
                };
                *slot = !*slot;
                true
            }
            Command::SetDetail { radio, level } => {
                let slot = match radio {
                    OptionsRadio::TerrainDetail => &mut self.graphics.terrain_detail,
                    OptionsRadio::CharacterDetail => &mut self.graphics.character_detail,
                };
                if *slot == level {
                    false
                } else {
                    *slot = level;
                    true
                }
            }
            Command::SetVolume { channel, step } => self.sound.set(channel, step),
            _ => false,
        }
    }
}
