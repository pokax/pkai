//! Strongly-typed bounded indices and canonical closed-domain enums for `PkAI v3.0`.
//!
//! Every bounded index (`Side`, `Slot`, `MonId`, `MoveSlot`, `BoostStage`) is enforced both at
//! Rust construction time and at `serde` deserialization time, while serializing transparently as
//! plain JSON integers (`0..=1`, `0..=5`, `0..=3`, `-6..=6`).

use std::fmt;
use std::str::FromStr;

use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{PkAIError, Result};

/// Canonical Pokémon Showdown alphanumeric lowercase identifier (`toID`).
#[inline]
pub fn to_id(s: &str) -> String {
    s.bytes()
        .filter(|b| b.is_ascii_alphanumeric())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect()
}

// ---------------------------------------------------------------------------
// Bounded Newtypes (Mortal-style invalid-state unrepresentability)
// ---------------------------------------------------------------------------

macro_rules! impl_bounded_u8 {
    ($name:ident, $field:literal, $min:expr, $max:expr, $doc:literal) => {
        #[doc = $doc]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        #[serde(transparent)]
        pub struct $name(u8);

        impl $name {
            pub const MIN: u8 = $min;
            pub const MAX: u8 = $max;

            #[inline]
            pub const fn new(v: u8) -> Result<Self> {
                if v >= Self::MIN && v <= Self::MAX {
                    Ok(Self(v))
                } else {
                    Err(PkAIError::OutOfRange {
                        field: $field,
                        value: v as i64,
                        min: Self::MIN as i64,
                        max: Self::MAX as i64,
                    })
                }
            }

            #[inline]
            pub fn from_usize(v: usize) -> Result<Self> {
                if v >= Self::MIN as usize && v <= Self::MAX as usize {
                    Ok(Self(v as u8))
                } else {
                    Err(PkAIError::OutOfRange {
                        field: $field,
                        value: v as i64,
                        min: Self::MIN as i64,
                        max: Self::MAX as i64,
                    })
                }
            }

            #[inline]
            pub const fn as_u8(self) -> u8 {
                self.0
            }

            #[inline]
            pub const fn as_usize(self) -> usize {
                self.0 as usize
            }

            #[inline]
            pub const fn bit(self) -> u8 {
                1u8 << self.0
            }
        }

        impl TryFrom<u8> for $name {
            type Error = PkAIError;

            #[inline]
            fn try_from(v: u8) -> Result<Self> {
                Self::new(v)
            }
        }

        impl TryFrom<usize> for $name {
            type Error = PkAIError;

            #[inline]
            fn try_from(v: usize) -> Result<Self> {
                Self::from_usize(v)
            }
        }

        impl From<$name> for u8 {
            #[inline]
            fn from(v: $name) -> u8 {
                v.0
            }
        }

        impl From<$name> for usize {
            #[inline]
            fn from(v: $name) -> usize {
                v.0 as usize
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                let v = u8::deserialize(deserializer)?;
                Self::new(v).map_err(de::Error::custom)
            }
        }
    };
}

impl_bounded_u8!(
    Side,
    "side",
    0,
    1,
    "Player side index (`0` = P1, `1` = P2)."
);
impl_bounded_u8!(
    Slot,
    "slot",
    0,
    1,
    "Active field slot index (`0` = A, `1` = B in Doubles)."
);
impl_bounded_u8!(
    MonId,
    "mon_id",
    0,
    5,
    "Immutable party Pokémon identity (`0..=5`) assigned at Team Preview."
);
impl_bounded_u8!(MoveSlot, "move_slot", 0, 3, "Move slot index (`0..=3`).");

impl Side {
    pub const P1: Self = Self(0);
    pub const P2: Self = Self(1);

    #[inline]
    pub const fn opponent(self) -> Self {
        Self(1 - self.0)
    }
}

impl Slot {
    pub const A: Self = Self(0);
    pub const B: Self = Self(1);

    #[inline]
    pub const fn other(self) -> Self {
        Self(1 - self.0)
    }
}

/// Stat stage or stat stage delta strictly bounded to `-6..=6`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct BoostStage(i8);

impl BoostStage {
    pub const MIN: i8 = -6;
    pub const MAX: i8 = 6;
    pub const ZERO: Self = Self(0);

    #[inline]
    pub const fn new(v: i8) -> Result<Self> {
        if v >= Self::MIN && v <= Self::MAX {
            Ok(Self(v))
        } else {
            Err(PkAIError::OutOfRange {
                field: "boost",
                value: v as i64,
                min: Self::MIN as i64,
                max: Self::MAX as i64,
            })
        }
    }

    #[inline]
    pub const fn clamped(v: i8) -> Self {
        if v < Self::MIN {
            Self(Self::MIN)
        } else if v > Self::MAX {
            Self(Self::MAX)
        } else {
            Self(v)
        }
    }

    #[inline]
    pub const fn as_i8(self) -> i8 {
        self.0
    }
}

impl TryFrom<i8> for BoostStage {
    type Error = PkAIError;

    #[inline]
    fn try_from(v: i8) -> Result<Self> {
        Self::new(v)
    }
}

impl From<BoostStage> for i8 {
    #[inline]
    fn from(v: BoostStage) -> i8 {
        v.0
    }
}

impl fmt::Display for BoostStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl<'de> Deserialize<'de> for BoostStage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let v = i8::deserialize(deserializer)?;
        Self::new(v).map_err(de::Error::custom)
    }
}

// ---------------------------------------------------------------------------
// Closed-Domain Enums (Canonical Wire Values — Zero Dialect Split)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameType {
    #[default]
    Singles,
    Doubles,
}

impl GameType {
    #[inline]
    pub const fn active_slots(self) -> u8 {
        match self {
            Self::Singles => 1,
            Self::Doubles => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Gender {
    Male,
    Female,
    #[default]
    Genderless,
}

impl Gender {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Male => "M",
            Self::Female => "F",
            Self::Genderless => "N",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "m" | "male" => Ok(Self::Male),
            "f" | "female" => Ok(Self::Female),
            "n" | "" | "genderless" => Ok(Self::Genderless),
            other => Err(PkAIError::InvalidVariant {
                field: "gender",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for Gender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Gender {
    type Err = PkAIError;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

impl Serialize for Gender {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Gender {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::parse(&raw).map_err(de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MajorStatus {
    Brn,
    Par,
    Slp,
    Frz,
    Psn,
    Tox,
}

impl MajorStatus {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Brn => "brn",
            Self::Par => "par",
            Self::Slp => "slp",
            Self::Frz => "frz",
            Self::Psn => "psn",
            Self::Tox => "tox",
        }
    }

    pub fn parse_opt(s: &str) -> Result<Option<Self>> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "fnt" => Ok(None),
            "brn" => Ok(Some(Self::Brn)),
            "par" => Ok(Some(Self::Par)),
            "slp" => Ok(Some(Self::Slp)),
            "frz" => Ok(Some(Self::Frz)),
            "psn" => Ok(Some(Self::Psn)),
            "tox" => Ok(Some(Self::Tox)),
            other => Err(PkAIError::InvalidVariant {
                field: "status",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for MajorStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MajorStatus {
    type Err = PkAIError;

    fn from_str(s: &str) -> Result<Self> {
        match Self::parse_opt(s)? {
            Some(st) => Ok(st),
            None => Err(PkAIError::InvalidVariant {
                field: "status",
                value: s.to_string(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather {
    #[default]
    None,
    Sun,
    Rain,
    Sand,
    Snow,
    HarshSun,
    HeavyRain,
    StrongWinds,
}

impl Weather {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sun => "sun",
            Self::Rain => "rain",
            Self::Sand => "sand",
            Self::Snow => "snow",
            Self::HarshSun => "harsh_sun",
            Self::HeavyRain => "heavy_rain",
            Self::StrongWinds => "strong_winds",
        }
    }

    /// Parse any Showdown or canonical weather identifier into canonical `Weather`.
    pub fn from_showdown_id(s: &str) -> Result<Self> {
        match to_id(s).as_str() {
            "" | "none" => Ok(Self::None),
            "sun" | "sunnyday" => Ok(Self::Sun),
            "rain" | "raindance" => Ok(Self::Rain),
            "sand" | "sandstorm" => Ok(Self::Sand),
            "snow" | "snowscape" | "hail" => Ok(Self::Snow),
            "harshsun" | "desolateland" => Ok(Self::HarshSun),
            "heavyrain" | "primordialsea" => Ok(Self::HeavyRain),
            "strongwinds" | "deltastream" => Ok(Self::StrongWinds),
            other => Err(PkAIError::InvalidVariant {
                field: "weather",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for Weather {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Terrain {
    #[default]
    None,
    Electric,
    Grassy,
    Misty,
    Psychic,
}

impl Terrain {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Electric => "electric",
            Self::Grassy => "grassy",
            Self::Misty => "misty",
            Self::Psychic => "psychic",
        }
    }

    pub fn from_showdown_id(s: &str) -> Result<Self> {
        match to_id(s).as_str() {
            "" | "none" => Ok(Self::None),
            "electric" | "electricterrain" => Ok(Self::Electric),
            "grassy" | "grassyterrain" => Ok(Self::Grassy),
            "misty" | "mistyterrain" => Ok(Self::Misty),
            "psychic" | "psychicterrain" => Ok(Self::Psychic),
            other => Err(PkAIError::InvalidVariant {
                field: "terrain",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for Terrain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatStage {
    Atk,
    Def,
    Spa,
    Spd,
    Spe,
    Acc,
    Eva,
}

impl StatStage {
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::Atk => 0,
            Self::Def => 1,
            Self::Spa => 2,
            Self::Spd => 3,
            Self::Spe => 4,
            Self::Acc => 5,
            Self::Eva => 6,
        }
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Atk => "atk",
            Self::Def => "def",
            Self::Spa => "spa",
            Self::Spd => "spd",
            Self::Spe => "spe",
            Self::Acc => "acc",
            Self::Eva => "eva",
        }
    }

    pub fn from_showdown_id(s: &str) -> Result<Self> {
        match to_id(s).as_str() {
            "atk" => Ok(Self::Atk),
            "def" => Ok(Self::Def),
            "spa" => Ok(Self::Spa),
            "spd" => Ok(Self::Spd),
            "spe" => Ok(Self::Spe),
            "acc" | "accuracy" => Ok(Self::Acc),
            "eva" | "evasion" => Ok(Self::Eva),
            other => Err(PkAIError::InvalidVariant {
                field: "stat",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for StatStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PokeType {
    Normal,
    Fire,
    Water,
    Electric,
    Grass,
    Ice,
    Fighting,
    Poison,
    Ground,
    Flying,
    Psychic,
    Bug,
    Rock,
    Ghost,
    Dragon,
    Dark,
    Steel,
    Fairy,
    Stellar,
    Typeless,
}

impl PokeType {
    pub fn from_showdown_id(s: &str) -> Result<Self> {
        match to_id(s).as_str() {
            "normal" => Ok(Self::Normal),
            "fire" => Ok(Self::Fire),
            "water" => Ok(Self::Water),
            "electric" => Ok(Self::Electric),
            "grass" => Ok(Self::Grass),
            "ice" => Ok(Self::Ice),
            "fighting" => Ok(Self::Fighting),
            "poison" => Ok(Self::Poison),
            "ground" => Ok(Self::Ground),
            "flying" => Ok(Self::Flying),
            "psychic" => Ok(Self::Psychic),
            "bug" => Ok(Self::Bug),
            "rock" => Ok(Self::Rock),
            "ghost" => Ok(Self::Ghost),
            "dragon" => Ok(Self::Dragon),
            "dark" => Ok(Self::Dark),
            "steel" => Ok(Self::Steel),
            "fairy" => Ok(Self::Fairy),
            "stellar" => Ok(Self::Stellar),
            "typeless" | "" | "???" => Ok(Self::Typeless),
            other => Err(PkAIError::InvalidVariant {
                field: "poke_type",
                value: other.to_string(),
            }),
        }
    }
}

/// Battle termination reason (canonical known reasons + lossless fallback).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EndReason {
    #[default]
    Ko,
    Forfeit,
    Timeout,
    Tie,
    Rule,
    Other(String),
}

impl EndReason {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Ko => "ko",
            Self::Forfeit => "forfeit",
            Self::Timeout => "timeout",
            Self::Tie => "tie",
            Self::Rule => "rule",
            Self::Other(s) => s.as_str(),
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "ko" => Self::Ko,
            "forfeit" => Self::Forfeit,
            "timeout" => Self::Timeout,
            "tie" | "draw" => Self::Tie,
            "rule" | "turn_limit" => Self::Rule,
            other => Self::Other(other.to_string()),
        }
    }
}

impl fmt::Display for EndReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for EndReason {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for EndReason {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Ok(Self::parse(&raw))
    }
}

/// Bitmask over explicit Doubles move targets (`0` means auto-targeted / `TargetSlot::None`).
pub mod target_mask {
    /// Target requires no explicit slot (`TargetSlot::None`).
    pub const AUTO: u8 = 0;
    pub const OPP_0: u8 = 1 << 0;
    pub const OPP_1: u8 = 1 << 1;
    pub const ALLY_0: u8 = 1 << 2;
    pub const ALLY_1: u8 = 1 << 3;
    pub const ANY_FOE: u8 = OPP_0 | OPP_1;
    pub const ANY_TARGET: u8 = OPP_0 | OPP_1 | ALLY_0 | ALLY_1;

    /// Compute the 4-bit legal target mask for a Showdown `move.target` string from `user_slot`.
    pub fn from_showdown_target(target: &str, user_slot: u8, active_slots: u8) -> u8 {
        if active_slots <= 1 {
            return AUTO;
        }
        let ally_bit = if user_slot == 0 { ALLY_1 } else { ALLY_0 };
        let self_bit = if user_slot == 0 { ALLY_0 } else { ALLY_1 };
        match target {
            "normal" | "any" => OPP_0 | OPP_1 | ally_bit,
            "adjacentFoe" => OPP_0 | OPP_1,
            "adjacentAlly" => ally_bit,
            "adjacentAllyOrSelf" => ally_bit | self_bit,
            // Spread / self / field / random moves take no explicit target in Showdown
            _ => AUTO,
        }
    }
}
