//! Self-describing ruleset & format-shape descriptors embedded into `PkAIEvent::StartBattle`.

use serde::{Deserialize, Serialize};

/// Structural shape of a battle format (Singles 6-choose-3, Doubles 6-choose-4, etc.).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    #[inline]
    pub const fn is_singles(&self) -> bool {
        self.active_slots == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatSystem {
    /// Pokémon Champions: 66 total Stat Points, max 32/stat, no IVs.
    #[default]
    ChampionsSp,
    /// Mainline Gen 9: 510 total EVs, max 252/stat, 0..=31 IVs.
    MainlineEvIv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusRuleset {
    /// Pokémon Champions: par 1/8, slp `[2, 3, 3]`, frz 1/4 & turn-3 guaranteed thaw, salt cure halved,
    /// public HP percentage uses `Math.floor(100 * hp / maxhp) || 1`.
    #[default]
    Champions,
    /// Mainline Gen 9: par 1/4, slp `[2, 3, 4]`, frz 1/5 unlimited turns,
    /// public HP percentage uses `Math.ceil(100 * hp / maxhp)` clamped to `99`.
    Gen9Mainline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GimmickRule {
    /// Pokémon Champions: 1 Mega Evolution per battle, persists after fainting, no Tera.
    #[default]
    MegaOnly,
    /// Mainline SV: 1 Terastallization per battle.
    TeraOnly,
    /// Mixed / National Dex formats supporting both Mega Evolution and Terastallization.
    MegaAndTera,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PpRuleset {
    /// Pokémon Champions: base PP capped at 20, max PP = (min(pp, 20)/5 + 1) * 4 unless noPPBoosts.
    #[default]
    ChampionsCap20,
    /// Standard Gen 9: pp * 8 / 5 unless noPPBoosts.
    Standard,
}

/// Self-describing ruleset block embedded into `PkAIEvent::StartBattle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesetSpec {
    #[serde(default)]
    pub stat_system: StatSystem,
    #[serde(default)]
    pub status_ruleset: StatusRuleset,
    #[serde(default)]
    pub gimmick: GimmickRule,
    #[serde(default)]
    pub pp_ruleset: PpRuleset,
    #[serde(default = "default_level_cap")]
    pub level_cap: u8,
    #[serde(default = "default_true")]
    pub species_clause: bool,
    #[serde(default = "default_true")]
    pub item_clause: bool,
    #[serde(default = "default_one")]
    pub best_of: u8,
    #[serde(default = "default_one")]
    pub game_index: u8,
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
        Self {
            stat_system: StatSystem::ChampionsSp,
            status_ruleset: StatusRuleset::Champions,
            gimmick: GimmickRule::MegaOnly,
            pp_ruleset: PpRuleset::ChampionsCap20,
            level_cap: 50,
            species_clause: true,
            item_clause: true,
            best_of: 1,
            game_index: 1,
        }
    }
}
