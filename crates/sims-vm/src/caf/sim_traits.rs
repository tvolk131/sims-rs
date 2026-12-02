//! A Sim's age, gender, skin tone, personality and zodiac sign.

use super::*;

/// Child starting career (`-1` = school) and starting report card grade (`4` = C).
pub(super) const CHILD_SCHOOL_CAREER: i16 = -1;
pub(super) const CHILD_START_GRADE: i16 = 4;

/// Each zodiac sign's native traits in `[Outgoing, Nice, Playful, Neat, Active]`
/// order (`0x6c5bf8`, Aries = index 0 through Pisces = index 11).
pub(super) const ZODIAC_PROFILES: [[f32; 5]; 12] = [
    [8.0, 3.0, 3.0, 5.0, 6.0],  // 1: Aries
    [5.0, 4.0, 8.0, 5.0, 3.0],  // 2: Taurus
    [7.0, 3.0, 3.0, 4.0, 8.0],  // 3: Gemini
    [3.0, 6.0, 4.0, 6.0, 6.0],  // 4: Cancer
    [10.0, 3.0, 4.0, 4.0, 4.0], // 5: Leo
    [2.0, 5.0, 3.0, 9.0, 6.0],  // 6: Virgo
    [8.0, 7.0, 6.0, 2.0, 2.0],  // 7: Libra
    [5.0, 3.0, 3.0, 6.0, 8.0],  // 8: Scorpio
    [3.0, 4.0, 7.0, 2.0, 9.0],  // 9: Sagittarius
    [4.0, 5.0, 8.0, 7.0, 1.0],  // 10: Capricorn
    [4.0, 6.0, 7.0, 4.0, 4.0],  // 11: Aquarius
    [3.0, 7.0, 3.0, 5.0, 7.0],  // 12: Pisces
];

/// English zodiac names indexed by `(sign - 1)` for diagnostics and testing.
const ZODIAC_NAMES: [&str; 12] = [
    "Aries",
    "Taurus",
    "Gemini",
    "Cancer",
    "Leo",
    "Virgo",
    "Libra",
    "Scorpio",
    "Sagittarius",
    "Capricorn",
    "Aquarius",
    "Pisces",
];

/// Sim age category in Create-a-Family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Age {
    Adult,
    Child,
}

impl Age {
    /// Skeleton name written to `STR# 200` row 0 (`"adult"` or `"child"`).
    #[must_use]
    pub const fn skeleton_name(self) -> &'static str {
        match self {
            Self::Adult => "adult",
            Self::Child => "child",
        }
    }

    /// Numeric age stored in `STR# 200` row 13 and `NBRS person_data[58]`.
    #[must_use]
    pub const fn age_years(self) -> i16 {
        match self {
            Self::Adult => 27,
            Self::Child => 9,
        }
    }

    /// String age stored in `STR# 200` row 13 (`"27"` or `"9"`).
    #[must_use]
    pub const fn age_string(self) -> &'static str {
        match self {
            Self::Adult => "27",
            Self::Child => "9",
        }
    }

    /// Single-letter skin appearance/texture age code (`'a'` or `'c'`).
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Adult => 'a',
            Self::Child => 'c',
        }
    }
}

/// Sim gender category in Create-a-Family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    /// Profile gender string stored in `STR# 200` row 12 (`"male"` or `"female"`).
    #[must_use]
    pub const fn profile_name(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
        }
    }

    /// Gender word stored in `NBRS person_data[65]` (`0` male, `1` female).
    #[must_use]
    pub const fn nbrs_value(self) -> i16 {
        match self {
            Self::Male => 0,
            Self::Female => 1,
        }
    }

    /// Single-letter skin appearance/texture gender code (`'m'` or `'f'`).
    #[must_use]
    pub const fn code(self) -> char {
        match self {
            Self::Male => 'm',
            Self::Female => 'f',
        }
    }
}

/// Sim skin-tone category in Create-a-Family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkinTone {
    Light,
    Medium,
    Dark,
}

impl SkinTone {
    /// Three-letter skin tone code stored in `STR# 200` row 14.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Light => "lgt",
            Self::Medium => "med",
            Self::Dark => "drk",
        }
    }

    /// One-based `PersonGlobals STR# 0x2000` skin tone index stored in
    /// `NBRS person_data[60]` (`1` = `lgt`, `2` = `drk`, `3` = `med`).
    #[must_use]
    pub const fn nbrs_index(self) -> i16 {
        match self {
            Self::Light => 1,
            Self::Dark => 2,
            Self::Medium => 3,
        }
    }

    /// Parses a three-letter skin tone string (case-insensitively).
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        if code.eq_ignore_ascii_case("lgt") {
            Some(Self::Light)
        } else if code.eq_ignore_ascii_case("med") {
            Some(Self::Medium)
        } else if code.eq_ignore_ascii_case("drk") {
            Some(Self::Dark)
        } else {
            None
        }
    }
}

/// The five Create-a-Sim personality traits (`0..=10` each, total `<= 25`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Personality {
    pub neat: u8,
    pub outgoing: u8,
    pub active: u8,
    pub playful: u8,
    pub nice: u8,
}

impl Personality {
    /// Constructs and validates a personality (`0..=10` per trait, total `<= 25`).
    pub fn new(
        neat: u8,
        outgoing: u8,
        active: u8,
        playful: u8,
        nice: u8,
    ) -> Result<Self, CafError> {
        let personality = Self {
            neat,
            outgoing,
            active,
            playful,
            nice,
        };
        personality.validate()?;
        Ok(personality)
    }

    /// Validates that each trait is in `0..=10` and the sum does not exceed 25.
    pub fn validate(&self) -> Result<(), CafError> {
        for (name, value) in [
            ("neat", self.neat),
            ("outgoing", self.outgoing),
            ("active", self.active),
            ("playful", self.playful),
            ("nice", self.nice),
        ] {
            if value > TRAIT_MAX {
                return Err(CafError::InvalidPersonality(format!(
                    "trait {name} value {value} exceeds maximum {TRAIT_MAX}"
                )));
            }
        }
        let total = self.total();
        if total > PERSONALITY_BUDGET {
            return Err(CafError::InvalidPersonality(format!(
                "personality total {total} exceeds budget {PERSONALITY_BUDGET}"
            )));
        }
        Ok(())
    }

    /// Total personality points spent (`0..=25`).
    #[must_use]
    pub const fn total(&self) -> u8 {
        self.neat + self.outgoing + self.active + self.playful + self.nice
    }

    /// Native zodiac sign (`1` = Aries .. `12` = Pisces) computed via `0x4841fc`.
    #[must_use]
    pub fn zodiac(&self) -> u8 {
        compute_zodiac(*self)
    }

    /// Maps the 0..=10 sliders to Complete Collection `NBRS` `person_data`
    /// `(word_index, value * 100)` pairs.
    #[must_use]
    pub const fn to_nbrs_words(&self) -> [(usize, i16); 5] {
        [
            (person_word::NEAT, (self.neat as i16) * 100),
            (person_word::OUTGOING, (self.outgoing as i16) * 100),
            (person_word::ACTIVE, (self.active as i16) * 100),
            (person_word::PLAYFUL, (self.playful as i16) * 100),
            (person_word::NICE, (self.nice as i16) * 100),
        ]
    }
}

/// Computes the native zodiac sign (`1` = Aries .. `12` = Pisces) for
/// `personality`, matching `Sims.exe` `0x4841fc` (`f32` squared Euclidean
/// distance against [`ZODIAC_PROFILES`], first sign wins ties).
#[must_use]
pub fn compute_zodiac(personality: Personality) -> u8 {
    let traits = [
        i16::from(personality.outgoing) * 100,
        i16::from(personality.nice) * 100,
        i16::from(personality.playful) * 100,
        i16::from(personality.neat) * 100,
        i16::from(personality.active) * 100,
    ];
    let scale = f32::from_bits(0x3c23_d70a);
    let points = traits.map(|t| f32::from(t) * scale);
    let mut best = f32::from_bits(0x7e96_7699);
    let mut sign = 1u8;
    for (index, profile) in ZODIAC_PROFILES.iter().enumerate() {
        let distance = points.iter().zip(profile).fold(0.0f32, |sum, (p, q)| {
            let d = p - q;
            d * d + sum
        });
        if distance < best {
            best = distance;
            sign = index as u8 + 1;
        }
    }
    sign
}

/// Returns the English zodiac name for sign `1..=12` (clamped to `1..=12`).
#[must_use]
pub fn zodiac_name(sign: u8) -> &'static str {
    ZODIAC_NAMES[usize::from(sign.clamp(1, 12) - 1)]
}

/// The six native `BMP_` portrait resources stored inside `User%05d.iff`
/// (`2002..=2007`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortraitKind {
    Faces2002,
    Relationship2003,
    NewImage2004,
    SpeechMed2005,
    SpeechLarge2006,
    WebImage2007,
}

impl PortraitKind {
    /// All six portrait resources in native chunk-ID order (`2002..=2007`).
    pub const ALL: [Self; 6] = [
        Self::Faces2002,
        Self::Relationship2003,
        Self::NewImage2004,
        Self::SpeechMed2005,
        Self::SpeechLarge2006,
        Self::WebImage2007,
    ];

    /// IFF `BMP_` chunk ID (`2002..=2007`).
    #[must_use]
    pub const fn chunk_id(self) -> u16 {
        match self {
            Self::Faces2002 => 2002,
            Self::Relationship2003 => 2003,
            Self::NewImage2004 => 2004,
            Self::SpeechMed2005 => 2005,
            Self::SpeechLarge2006 => 2006,
            Self::WebImage2007 => 2007,
        }
    }

    /// Native IFF chunk label stored in `User00172.iff`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Faces2002 => "faces",
            Self::Relationship2003 => "rel. images",
            Self::NewImage2004 => "newimage",
            Self::SpeechMed2005 => "speech_med",
            Self::SpeechLarge2006 => "speech_large",
            Self::WebImage2007 => "web_image",
        }
    }

    /// Expected `[width, height]` dimensions of this `BMP_` resource.
    #[must_use]
    pub const fn expected_size(self) -> [u32; 2] {
        match self {
            Self::Faces2002 => [105, 41],
            Self::Relationship2003 => [200, 40],
            Self::NewImage2004 => [25, 25],
            Self::SpeechMed2005 => [16, 16],
            Self::SpeechLarge2006 => [32, 32],
            Self::WebImage2007 => [45, 45],
        }
    }

    /// Native fallback background color used by [`PortraitBitmaps::placeholder`].
    #[must_use]
    pub(super) const fn default_bg(self) -> [u8; 3] {
        match self {
            Self::Faces2002 => [0x00, 0x00, 0x50],
            Self::Relationship2003 => [0x40, 0x5c, 0x58],
            Self::NewImage2004 => [0x00, 0x00, 0xf8],
            Self::SpeechMed2005 | Self::SpeechLarge2006 => [0xf8, 0xfc, 0xf8],
            Self::WebImage2007 => [0xc8, 0xc4, 0xc0],
        }
    }
}
