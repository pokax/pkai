//! Orthogonal, self-describing ruleset & format-shape descriptors embedded into
//! `PkAIEvent::StartBattle`.

use serde::{Deserialize, Serialize};

use crate::error::{PkAIError, Result};
use crate::event::GimmickChoice;
use crate::types::GameType;

/// Structural shape of a battle format (Singles 6-choose-3, Doubles 6-choose-4, 6-choose-6, etc.).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FormatShape {
    pub active_slots: u8,
    pub team_size: u8,
    pub bring_size: u8,
}

impl FormatShape {
    pub const SINGLES_63: Self = Self {
        active_slots: 1,
        team_size: 6,
        bring_size: 3,
    };

    pub const DOUBLES_64: Self = Self {
        active_slots: 2,
        team_size: 6,
        bring_size: 4,
    };

    pub const SINGLES_66: Self = Self {
        active_slots: 1,
        team_size: 6,
        bring_size: 6,
    };

    pub const DOUBLES_66: Self = Self {
        active_slots: 2,
        team_size: 6,
        bring_size: 6,
    };

    #[inline]
    pub const fn is_singles(&self) -> bool {
        self.active_slots == 1
    }

    #[inline]
    pub const fn game_type(&self) -> GameType {
        if self.active_slots == 1 {
            GameType::Singles
        } else {
            GameType::Doubles
        }
    }

    /// Validate internal shape invariants (`1 <= active_slots <= 2`, `active_slots <= bring_size <= team_size <= 6`).
    pub fn validate(&self) -> Result<()> {
        if self.active_slots == 0 || self.active_slots > 2 {
            return Err(PkAIError::InvalidFormat(format!(
                "active_slots must be 1 or 2, got {}",
                self.active_slots
            )));
        }
        if self.team_size == 0 || self.team_size > 6 {
            return Err(PkAIError::InvalidFormat(format!(
                "team_size must be in 1..=6, got {}",
                self.team_size
            )));
        }
        if self.bring_size < self.active_slots || self.bring_size > self.team_size {
            return Err(PkAIError::InvalidFormat(format!(
                "bring_size {} must be in {}..={}",
                self.bring_size, self.active_slots, self.team_size
            )));
        }
        Ok(())
    }
}

impl Default for FormatShape {
    fn default() -> Self {
        Self::SINGLES_63
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatSystem {
    /// Pokémon Champions: 66 total Stat Points, max 32/stat, no IVs.
    #[default]
    ChampionsSp,
    /// Mainline Gen 3–9: 510 total EVs, max 252/stat, 0..=31 IVs.
    MainlineEvIv,
    /// Legacy Gen 1–2: Stat Experience & 0..=15 DVs.
    LegacyDv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusRuleset {
    /// Pokémon Champions: par 1/8, slp `[2, 3, 3]`, frz 1/4 & turn-3 guaranteed thaw, salt cure halved.
    #[default]
    Champions,
    /// Mainline Gen 9: par 1/4, slp `[2, 3, 4]`, frz 1/5 unlimited turns.
    Gen9Mainline,
    /// Mainline Gen 7–8: par 1/4 + 50% speed drop, burn 1/16, slp `[2, 3, 4]`, frz 1/5.
    Gen7Mainline,
    /// Mainline Gen 5–6: par 1/4 + 75% speed drop, burn 1/8, sleep reset on switch in Gen 5.
    Gen5Mainline,
}

/// Public opponent HP percentage rounding convention (decoupled from `StatusRuleset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HpRounding {
    /// Pokémon Champions (`Math.floor(100 * hp / maxhp) || 1`).
    #[default]
    ChampionsFloor,
    /// Mainline Gen 7–9 (`Math.ceil(100 * hp / maxhp)` clamped to `99`).
    MainlineCeil,
}

impl HpRounding {
    #[inline]
    pub const fn for_status_ruleset(sr: StatusRuleset) -> Self {
        match sr {
            StatusRuleset::Champions => Self::ChampionsFloor,
            StatusRuleset::Gen9Mainline
            | StatusRuleset::Gen7Mainline
            | StatusRuleset::Gen5Mainline => Self::MainlineCeil,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GimmickRule {
    /// Pokémon Champions / Gen 6: 1 Mega Evolution per battle.
    #[default]
    MegaOnly,
    /// Mainline SV: 1 Terastallization per battle.
    TeraOnly,
    /// Mainline SwSh: 1 Dynamax / Gigantamax per battle.
    DynamaxOnly,
    /// Mainline SM/USUM: 1 Z-Move per battle.
    ZmoveOnly,
    /// Gen 7 mixed (Mega + Z-Move).
    MegaAndZmove,
    /// National Dex Gen 9 (Mega + Terastallization).
    MegaAndTera,
    /// Unrestricted custom formats allowing any gimmick.
    All,
    None,
}

impl GimmickRule {
    #[inline]
    pub const fn allows_mega(self) -> bool {
        matches!(
            self,
            Self::MegaOnly | Self::MegaAndZmove | Self::MegaAndTera | Self::All
        )
    }

    #[inline]
    pub const fn allows_tera(self) -> bool {
        matches!(self, Self::TeraOnly | Self::MegaAndTera | Self::All)
    }

    #[inline]
    pub const fn allows_dynamax(self) -> bool {
        matches!(self, Self::DynamaxOnly | Self::All)
    }

    #[inline]
    pub const fn allows_zmove(self) -> bool {
        matches!(self, Self::ZmoveOnly | Self::MegaAndZmove | Self::All)
    }

    #[inline]
    pub const fn allows_choice(self, choice: GimmickChoice) -> bool {
        match choice {
            GimmickChoice::None => true,
            GimmickChoice::Mega => self.allows_mega(),
            GimmickChoice::Tera => self.allows_tera(),
            GimmickChoice::Dynamax => self.allows_dynamax(),
            GimmickChoice::Zmove => self.allows_zmove(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PpRuleset {
    /// Pokémon Champions: base PP capped at 20, max PP = (min(pp, 20)/5 + 1) * 4 unless noPPBoosts.
    #[default]
    ChampionsCap20,
    /// Standard Gen 3–9: pp * 8 / 5 unless noPPBoosts.
    Standard,
}

/// PRNG algorithm paired with `StartBattle.seed` for deterministic Omniscient replay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrngAlgorithm {
    /// Pokémon Champions Showdown ChaCha20 (`SodiumRNG`).
    #[default]
    ChampionsSodium,
    /// Standard Pokémon Showdown Gen 5–9 64-bit LCRNG (`PRNG`).
    ShowdownLcrng,
    /// Custom or external RNG engine.
    Custom,
}

/// Self-describing ruleset block embedded into `PkAIEvent::StartBattle`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesetSpec {
    #[serde(default = "default_gen")]
    pub generation: u8,
    #[serde(default)]
    pub stat_system: StatSystem,
    #[serde(default)]
    pub status_ruleset: StatusRuleset,
    #[serde(default)]
    pub hp_rounding: HpRounding,
    #[serde(default)]
    pub gimmick: GimmickRule,
    #[serde(default)]
    pub pp_ruleset: PpRuleset,
    #[serde(default)]
    pub prng: PrngAlgorithm,
    #[serde(default = "default_level_cap")]
    pub level_cap: u8,
    #[serde(default = "default_true")]
    pub has_team_preview: bool,
    #[serde(default = "default_true")]
    pub species_clause: bool,
    #[serde(default = "default_true")]
    pub item_clause: bool,
    #[serde(default)]
    pub sleep_clause: bool,
    #[serde(default = "default_one")]
    pub best_of: u8,
    #[serde(default = "default_one")]
    pub game_index: u8,
    #[serde(default)]
    pub series_score: [u8; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_id: Option<String>,
}

const fn default_gen() -> u8 {
    9
}
const fn default_level_cap() -> u8 {
    50
}
const fn default_true() -> bool {
    true
}
const fn default_one() -> u8 {
    1
}

impl Default for RulesetSpec {
    fn default() -> Self {
        Self::champions_reg_md()
    }
}

impl RulesetSpec {
    /// Pokémon Champions Ranked Singles / VGC (Regulation Set M-D).
    pub fn champions_reg_md() -> Self {
        Self {
            generation: 9,
            stat_system: StatSystem::ChampionsSp,
            status_ruleset: StatusRuleset::Champions,
            hp_rounding: HpRounding::ChampionsFloor,
            gimmick: GimmickRule::MegaOnly,
            pp_ruleset: PpRuleset::ChampionsCap20,
            prng: PrngAlgorithm::ChampionsSodium,
            level_cap: 50,
            has_team_preview: true,
            species_clause: true,
            item_clause: true,
            sleep_clause: false,
            best_of: 1,
            game_index: 1,
            series_score: [0, 0],
            match_id: None,
        }
    }

    /// Mainline Scarlet/Violet Battle Stadium Singles or VGC.
    pub fn sv_mainline(best_of: u8) -> Self {
        Self {
            generation: 9,
            stat_system: StatSystem::MainlineEvIv,
            status_ruleset: StatusRuleset::Gen9Mainline,
            hp_rounding: HpRounding::MainlineCeil,
            gimmick: GimmickRule::TeraOnly,
            pp_ruleset: PpRuleset::Standard,
            prng: PrngAlgorithm::ShowdownLcrng,
            level_cap: 50,
            has_team_preview: true,
            species_clause: true,
            item_clause: true,
            sleep_clause: false,
            best_of,
            game_index: 1,
            series_score: [0, 0],
            match_id: None,
        }
    }

    /// Smogon Gen 9 OU (6-choose-6, Lv.100, Sleep Clause, no Item Clause).
    pub fn smogon_gen9_ou() -> Self {
        Self {
            generation: 9,
            stat_system: StatSystem::MainlineEvIv,
            status_ruleset: StatusRuleset::Gen9Mainline,
            hp_rounding: HpRounding::MainlineCeil,
            gimmick: GimmickRule::TeraOnly,
            pp_ruleset: PpRuleset::Standard,
            prng: PrngAlgorithm::ShowdownLcrng,
            level_cap: 100,
            has_team_preview: true,
            species_clause: true,
            item_clause: false,
            sleep_clause: true,
            best_of: 1,
            game_index: 1,
            series_score: [0, 0],
            match_id: None,
        }
    }
}
