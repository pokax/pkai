//! `PkAI v3.0` Multi-Mode, Full-Information, Viewer-Isolated Protocol Schema.
//!
//! Modeled after `Equim-chan/Mortal`'s `libriichi/src/mjai/event.rs`, upgraded with:
//! - Construction-time AND deserialization-time bounded newtypes (`Side`, `Slot`, `MonId`, `MoveSlot`, `BoostStage`).
//! - Canonical closed-domain enums (`GameType`, `Weather`, `Terrain`, `MajorStatus`, `StatStage`, `PokeType`, `Gender`, `EndReason`) preventing producer dialect splits.
//! - Symmetric `TeamPreview { teams: [Vec<PreviewMon>; 2] }` and complete viewer filtering/auditing across `P1`, `P2`, `Spectator`, and `Omniscient`.
//! - Full-information Omniscient metadata (Illusion `disguised_as`, hidden durations, Substitute HP, initial `move_max_pp`, private `own_move_pp`).
//! - Per-move target legality (`SlotRequest.move_target_masks`), multi-gimmick (`Mega`, `Tera`, `Dynamax`, `Zmove`), `Commander` pass (`can_pass`), and `Revival Blessing`.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{PkAIError, Result};
use crate::ruleset::{FormatShape, GimmickRule, HpRounding, RulesetSpec};
use crate::types::{
    target_mask, BoostStage, EndReason, GameType, Gender, MajorStatus, MonId, MoveSlot, PokeType,
    Side, Slot, StatStage, Terrain, Weather,
};

pub const PKAI_VERSION: &str = "3.0";

const fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

const fn is_false(v: &bool) -> bool {
    !*v
}

// ---------------------------------------------------------------------------
// Viewer, Phase, TargetSlot, GimmickChoice, ItemState
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Viewer {
    P1,
    P2,
    Spectator,
    Omniscient,
}

impl Viewer {
    #[inline]
    pub const fn side(self) -> Option<Side> {
        match self {
            Self::P1 => Some(Side::P1),
            Self::P2 => Some(Side::P2),
            Self::Spectator | Self::Omniscient => None,
        }
    }

    #[inline]
    pub const fn side_index(self) -> Option<usize> {
        match self {
            Self::P1 => Some(0),
            Self::P2 => Some(1),
            Self::Spectator | Self::Omniscient => None,
        }
    }

    pub fn from_str_name(s: &str) -> Result<Self> {
        match s {
            "p1" => Ok(Self::P1),
            "p2" => Ok(Self::P2),
            "spectator" => Ok(Self::Spectator),
            "omniscient" => Ok(Self::Omniscient),
            other => Err(PkAIError::InvalidVariant {
                field: "viewer",
                value: other.to_string(),
            }),
        }
    }
}

impl fmt::Display for Viewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::P1 => write!(f, "p1"),
            Self::P2 => write!(f, "p2"),
            Self::Spectator => write!(f, "spectator"),
            Self::Omniscient => write!(f, "omniscient"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    TeamPreview = 0,
    Turn = 1,
    ForceSwitch = 2,
    Terminal = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
pub enum TargetSlot {
    #[default]
    #[serde(rename = "none")]
    None,
    #[serde(rename = "opp_0")]
    Opp0,
    #[serde(rename = "opp_1")]
    Opp1,
    #[serde(rename = "ally_0")]
    Ally0,
    #[serde(rename = "ally_1")]
    Ally1,
}

impl TargetSlot {
    #[inline]
    pub const fn bit(self) -> u8 {
        match self {
            Self::None => target_mask::AUTO,
            Self::Opp0 => target_mask::OPP_0,
            Self::Opp1 => target_mask::OPP_1,
            Self::Ally0 => target_mask::ALLY_0,
            Self::Ally1 => target_mask::ALLY_1,
        }
    }

    pub fn from_str_name(s: &str) -> Result<Self> {
        match s {
            "none" | "" => Ok(Self::None),
            "opp_0" => Ok(Self::Opp0),
            "opp_1" => Ok(Self::Opp1),
            "ally_0" => Ok(Self::Ally0),
            "ally_1" => Ok(Self::Ally1),
            other => Err(PkAIError::InvalidVariant {
                field: "target",
                value: other.to_string(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GimmickChoice {
    #[default]
    None,
    Mega,
    Tera,
    Dynamax,
    Zmove,
}

impl GimmickChoice {
    pub fn from_str_name(s: &str) -> Result<Self> {
        match s {
            "none" | "" => Ok(Self::None),
            "mega" => Ok(Self::Mega),
            "tera" | "terastallize" => Ok(Self::Tera),
            "dynamax" => Ok(Self::Dynamax),
            "zmove" => Ok(Self::Zmove),
            other => Err(PkAIError::InvalidVariant {
                field: "gimmick",
                value: other.to_string(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    #[default]
    Held,
    Consumed,
    Removed,
    Tricked,
    Restored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TargetRef {
    pub side: Side,
    #[serde(default)]
    pub slot: Slot,
}

/// Per-active-slot legality & constraint metadata inside `PkAIEvent::Request` (Singles or Doubles).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotRequest {
    #[serde(default)]
    pub slot: Slot,
    #[serde(default)]
    pub mon_id: Option<MonId>,
    #[serde(default)]
    pub force_switch: bool,
    /// True when this slot may legally emit `PkAIAction::Noop` during `Phase::Turn`
    /// (e.g. empty slot in late-game Doubles or `Commander`-eaten Tatsugiri).
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_pass: bool,
    #[serde(default)]
    pub can_mega: bool,
    #[serde(default)]
    pub can_tera: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_dynamax: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub can_zmove: bool,
    /// 4-bit mask over move slots `0..3` eligible for Z-Move activation.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub zmove_mask: u8,
    #[serde(default)]
    pub trapped: bool,
    /// 4-bit mask over move slots `0..3`.
    #[serde(default)]
    pub legal_move_mask: u8,
    /// Per-move 4-bit legal target mask (`target_mask::AUTO == 0` requires `TargetSlot::None`;
    /// non-zero masks enumerate legal explicit `TargetSlot` bits `[Opp0, Opp1, Ally0, Ally1]`).
    #[serde(default)]
    pub move_target_masks: [u8; 4],
    #[serde(default)]
    pub can_struggle: bool,
    /// True when `Revival Blessing` requires choosing a fainted bench ally to revive.
    #[serde(default)]
    pub can_revive: bool,
}

impl SlotRequest {
    /// Returns true if `target` is legal for `move_slot` given `self.move_target_masks`.
    #[inline]
    pub const fn is_target_legal(&self, move_slot: MoveSlot, target: TargetSlot) -> bool {
        let mask = self.move_target_masks[move_slot.as_usize()];
        if mask == target_mask::AUTO {
            matches!(target, TargetSlot::None)
        } else {
            let bit = target.bit();
            bit != 0 && (mask & bit) != 0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PkAIAction {
    TeamSelect {
        order: Vec<MonId>,
    },
    Move {
        #[serde(default)]
        slot: Slot,
        move_slot: MoveSlot,
        #[serde(default)]
        gimmick: GimmickChoice,
        #[serde(default)]
        target: TargetSlot,
    },
    Switch {
        #[serde(default)]
        slot: Slot,
        to_mon: MonId,
    },
    /// Choose a fainted party ally to revive (`Revival Blessing`).
    Revive {
        #[serde(default)]
        slot: Slot,
        to_mon: MonId,
    },
    Struggle {
        #[serde(default)]
        slot: Slot,
    },
    Noop,
    /// Simultaneous multi-slot action pair for Doubles (`64 VGC` / `66 DOU`).
    Joint {
        slot_actions: Vec<PkAIAction>,
    },
}

/// Complete party slot descriptor at Team Preview (capable of full-information Omniscient replay).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewMon {
    pub mon_id: MonId,
    pub species: String,
    pub level: u8,
    #[serde(default)]
    pub gender: Gender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nature: Option<String>,
    /// Champions Stat Points (0..=32 per stat, total <= 66).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sp: Option<[u8; 6]>,
    /// Mainline EVs (0..=252 per stat, total <= 510).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evs: Option<[u8; 6]>,
    /// Mainline IVs (0..=31 per stat).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ivs: Option<[u8; 6]>,
    /// Mainline SV Tera Type (public under OTS, hidden under CTS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tera_type: Option<PokeType>,
    /// Gen 4–7 Friendship/Happiness (0..=255, affects `Return` / `Frustration`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub happiness: Option<u8>,
    /// Gen 8 Gigantamax factor (public under OTS, hidden under CTS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gigantamax: Option<bool>,
    /// Gen 8 Dynamax level (0..=10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamax_level: Option<u8>,
    /// Computed exact stats `[hp, atk, def, spa, spd, spe]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<[u16; 6]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moves: Option<Vec<String>>,
    /// Exact initial max PP per move slot (for non-maxed PP Ups / deterministic replay).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_max_pp: Option<Vec<u8>>,
}

impl PreviewMon {
    /// Construct a minimal public-only `PreviewMon` (all secret fields `None`).
    pub fn public(mon_id: MonId, species: impl Into<String>, level: u8, gender: Gender) -> Self {
        Self {
            mon_id,
            species: species.into(),
            level,
            gender,
            ability: None,
            item: None,
            nature: None,
            sp: None,
            evs: None,
            ivs: None,
            tera_type: None,
            happiness: None,
            gigantamax: None,
            dynamax_level: None,
            stats: None,
            moves: None,
            move_max_pp: None,
        }
    }

    /// Strip private fields for an opponent/spectator viewer.
    /// - Under CTS (`!open_team_sheets`): strips every secret field.
    /// - Under OTS (`open_team_sheets`): keeps official public OTS fields
    ///   (`ability`, `item`, `tera_type`, `gigantamax`, `moves`) and strips spreads/stats/PP.
    pub fn strip_secrets(&self, open_team_sheets: bool) -> Self {
        Self {
            mon_id: self.mon_id,
            species: self.species.clone(),
            level: self.level,
            gender: self.gender,
            ability: if open_team_sheets {
                self.ability.clone()
            } else {
                None
            },
            item: if open_team_sheets {
                self.item.clone()
            } else {
                None
            },
            nature: None,
            sp: None,
            evs: None,
            ivs: None,
            tera_type: if open_team_sheets {
                self.tera_type
            } else {
                None
            },
            happiness: None,
            gigantamax: if open_team_sheets {
                self.gigantamax
            } else {
                None
            },
            dynamax_level: None,
            stats: None,
            moves: if open_team_sheets {
                self.moves.clone()
            } else {
                None
            },
            move_max_pp: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PkAIEvent {
    StartBattle {
        pkai_version: String,
        format_id: String,
        game_type: GameType,
        shape: FormatShape,
        open_team_sheets: bool,
        #[serde(default)]
        ruleset: RulesetSpec,
        viewer: Viewer,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<String>,
    },
    /// Symmetric Team Preview: `teams[0]` is always P1 (`Side::P1`), `teams[1]` is always P2 (`Side::P2`).
    TeamPreview {
        teams: [Vec<PreviewMon>; 2],
    },
    Request {
        turn: u16,
        phase: Phase,
        actor: Side,
        needs_action: bool,
        #[serde(default)]
        shape: FormatShape,
        /// Per-slot legality & gimmick flags (length 1 in Singles, 2 in Doubles).
        #[serde(default)]
        slot_requests: Vec<SlotRequest>,
        /// 6-bit mask over stable bench `MonId(0..=5)` that are legal switch targets.
        #[serde(default)]
        legal_switch_mask: u8,
        /// 6-bit mask over fainted `MonId(0..=5)` that are legal `Revive` targets (`Revival Blessing`).
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        legal_revive_mask: u8,
        #[serde(default)]
        active_mon_ids: Vec<MonId>,
        #[serde(default)]
        brought_mon_ids: Vec<MonId>,
        #[serde(default)]
        legal_actions: Vec<PkAIAction>,
        /// Private post-Mega / post-FormeChange exact stat updates for `actor`'s own party.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        own_stats: Vec<(MonId, [u16; 6])>,
        /// Optional private exact current PP snapshot for `actor`'s party (`(mon_id, [(move_id, pp)])`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        own_move_pp: Vec<(MonId, Vec<(String, u8)>)>,
    },
    /// Ground-truth action committed by `actor`. Emitted ONLY to `viewer == actor` and `Omniscient`.
    Choice {
        actor: Side,
        action: PkAIAction,
    },
    Turn {
        turn: u16,
    },
    Switch {
        side: Side,
        #[serde(default)]
        slot: Slot,
        /// Under `Omniscient` or own viewer with active Illusion, `mon_id` is the true Pokémon
        /// and `disguised_as` records the apparent ally; `filter_event_for_viewer` replaces
        /// `mon_id` with `disguised_as` and clears `disguised_as` for opponents/spectators.
        mon_id: MonId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        disguised_as: Option<MonId>,
        species: String,
        hp_num: u16,
        hp_den: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<MajorStatus>,
        #[serde(default)]
        reason: String,
    },
    /// Illusion break (Zoroark / Zoroark-Hisui): re-binds active `slot` to `true_mon_id`.
    Replace {
        side: Side,
        #[serde(default)]
        slot: Slot,
        true_mon_id: MonId,
        species: String,
        hp_num: u16,
        hp_den: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<MajorStatus>,
    },
    /// Doubles positional swap (`Ally Switch`).
    SwapPositions {
        side: Side,
        slot_a: Slot,
        slot_b: Slot,
    },
    Mega {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        new_species: String,
        item: String,
    },
    /// Mainline SV Terastallization.
    Terastallize {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        tera_type: PokeType,
    },
    /// Gen 8 Dynamax / Gigantamax start or end.
    Dynamax {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        #[serde(default)]
        gigantamax: bool,
        active: bool,
    },
    /// Non-Mega forme changes (`Battle Bond`, `Disguise`, `Palafin-Hero`, `Transform`, `Aegislash`).
    FormeChange {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        new_species: String,
        #[serde(default)]
        permanent: bool,
    },
    /// Dynamic typing replacement (`Protean`, `Libero`, `Soak`, `Burn Up`) or addition (`Trick-or-Treat`, `Forest's Curse`).
    TypeChange {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        types: Vec<PokeType>,
        /// True for `typeadd` (appends type rather than replacing existing types).
        #[serde(default, skip_serializing_if = "is_false")]
        added: bool,
    },
    /// Dynamic ability changes (`Skill Swap`, `Trace`, `Mummy`, `Entrainment`).
    AbilityChange {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        ability: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_ability: Option<String>,
    },
    /// Dynamic moveset replacement (`Transform`, `Imposter`, `Mimic`, `Sketch`).
    MoveSetChange {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        moves: Vec<(String, u8)>,
    },
    /// Move declaration supporting single-target, ally-target, and Doubles spread moves.
    Move {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        #[serde(rename = "move")]
        move_id: String,
        #[serde(default)]
        targets: Vec<TargetRef>,
        #[serde(default)]
        spread: bool,
        #[serde(default)]
        failed: bool,
    },
    /// Atomic per-target miss (essential for multi-target spread moves in Doubles).
    Miss {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        target_side: Side,
        #[serde(default)]
        target_slot: Slot,
        #[serde(rename = "move")]
        move_id: String,
    },
    /// Atomic per-target immunity (type or ability).
    Immune {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        #[serde(default)]
        reason: String,
        #[serde(default, skip_serializing_if = "Option::is_none", rename = "move")]
        move_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attacker: Option<TargetRef>,
    },
    /// Atomic effect activation (`protect`, `substitute`, `focussash`, `sturdy`, `commander`, etc.).
    Activate {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        effect: String,
    },
    Damage {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        hp_num: u16,
        hp_den: u16,
        #[serde(default)]
        source: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_ref: Option<TargetRef>,
        #[serde(default)]
        crit: bool,
        #[serde(default)]
        effectiveness: i8,
    },
    Heal {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        hp_num: u16,
        hp_den: u16,
        #[serde(default)]
        source: String,
    },
    Status {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        status: MajorStatus,
        #[serde(default)]
        source: String,
        /// Omniscient-only hidden sleep total turns / toxic counter (stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    CureStatus {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        status: MajorStatus,
        #[serde(default)]
        source: String,
    },
    Cant {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        reason: String,
    },
    Boost {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        stat: StatStage,
        delta: BoostStage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Absolute stat stage overwrite (`Haze`, `Clear Smog`, `Belly Drum`, `Heart Swap`, `Topsy-Turvy`).
    SetBoosts {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        boosts: [BoostStage; 7],
        #[serde(default)]
        source: String,
    },
    Weather {
        weather: Weather,
        #[serde(default)]
        source: String,
        /// Omniscient-only hidden duration (e.g. 5 vs 8 turns with weather rock; stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    Terrain {
        terrain: Terrain,
        #[serde(default)]
        source: String,
        /// Omniscient-only hidden duration (e.g. 5 vs 8 turns with Terrain Extender; stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    FieldEffect {
        effect: String,
        active: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    SideCondition {
        side: Side,
        condition: String,
        layers: u8,
        /// Omniscient-only hidden duration (e.g. 5 vs 8 turns with Light Clay; stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    /// Per-slot delayed condition (`Wish`, `Future Sight`, `Doom Desire`, `Healing Wish`, `Lunar Dance`).
    SlotCondition {
        side: Side,
        #[serde(default)]
        slot: Slot,
        condition: String,
        active: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source_mon: Option<(Side, MonId)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
    },
    Volatile {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        volatile: String,
        active: bool,
        /// Structured payload for parameterized volatiles (e.g. `Disable`/`Encore` move ID,
        /// `Protosynthesis`/`Quark Drive` boosted stat, `Stockpile` count, `Perish` count, `Commander` partner).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// Omniscient-only hidden remaining duration (e.g. Confusion, Bind; stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration: Option<u8>,
        /// Omniscient-only exact Substitute HP (stripped for non-Omniscient).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sub_hp: Option<u16>,
    },
    RevealAbility {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        ability: String,
    },
    RevealItem {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        item: String,
        #[serde(default)]
        state: ItemState,
    },
    /// Direct PP delta (`Spite`, `Eerie Spell`, `Pressure`, `Leppa Berry`).
    PpChange {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
        #[serde(rename = "move")]
        move_id: String,
        delta: i8,
    },
    /// `Revival Blessing` ally revival.
    Revive {
        side: Side,
        mon_id: MonId,
        hp_num: u16,
        hp_den: u16,
    },
    Faint {
        side: Side,
        #[serde(default)]
        slot: Slot,
        mon_id: MonId,
    },
    EndBattle {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        winner: Option<Side>,
        turns: u16,
        #[serde(default)]
        reason: EndReason,
    },
}

impl PkAIEvent {
    /// Remap `mon_id` from `true_mon` to `fake_mon` for all active-slot battle events belonging
    /// to `target_side` while an `Illusion` disguise is active, preventing CTS identity leaks
    /// to opponents and spectators prior to `PkAIEvent::Replace`.
    pub fn remap_active_illusion(&mut self, target_side: Side, true_mon: MonId, fake_mon: MonId) {
        if true_mon == fake_mon {
            return;
        }
        let target_ref: Option<(Side, &mut MonId)> = match self {
            Self::Mega { side, mon_id, .. }
            | Self::Terastallize { side, mon_id, .. }
            | Self::Dynamax { side, mon_id, .. }
            | Self::FormeChange { side, mon_id, .. }
            | Self::TypeChange { side, mon_id, .. }
            | Self::AbilityChange { side, mon_id, .. }
            | Self::MoveSetChange { side, mon_id, .. }
            | Self::Move { side, mon_id, .. }
            | Self::Miss { side, mon_id, .. }
            | Self::Immune { side, mon_id, .. }
            | Self::Activate { side, mon_id, .. }
            | Self::Damage { side, mon_id, .. }
            | Self::Heal { side, mon_id, .. }
            | Self::Status { side, mon_id, .. }
            | Self::CureStatus { side, mon_id, .. }
            | Self::Cant { side, mon_id, .. }
            | Self::Boost { side, mon_id, .. }
            | Self::SetBoosts { side, mon_id, .. }
            | Self::Volatile { side, mon_id, .. }
            | Self::RevealAbility { side, mon_id, .. }
            | Self::RevealItem { side, mon_id, .. }
            | Self::PpChange { side, mon_id, .. }
            | Self::Faint { side, mon_id, .. } => Some((*side, mon_id)),
            Self::StartBattle { .. }
            | Self::TeamPreview { .. }
            | Self::Request { .. }
            | Self::Choice { .. }
            | Self::Turn { .. }
            | Self::Switch { .. }
            | Self::Replace { .. }
            | Self::SwapPositions { .. }
            | Self::Weather { .. }
            | Self::Terrain { .. }
            | Self::FieldEffect { .. }
            | Self::SideCondition { .. }
            | Self::SlotCondition { .. }
            | Self::Revive { .. }
            | Self::EndBattle { .. } => None,
        };
        if let Some((s, mid)) = target_ref {
            if s == target_side && *mid == true_mon {
                *mid = fake_mon;
            }
        }
    }

    /// Validate cross-field semantic invariants (such as `StartBattle.shape` vs `game_type`).
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::StartBattle {
                game_type, shape, ..
            } => {
                shape.validate()?;
                if *game_type != shape.game_type() {
                    return Err(PkAIError::InvalidFormat(format!(
                        "game_type {game_type:?} disagrees with shape.active_slots={}",
                        shape.active_slots
                    )));
                }
                Ok(())
            }
            Self::SwapPositions { slot_a, slot_b, .. } => {
                if slot_a == slot_b {
                    return Err(PkAIError::InvalidProtocol(
                        "swap_positions requires distinct slot_a and slot_b".to_string(),
                    ));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

// ---------------------------------------------------------------------------
// Inference Telemetry & Live Bot Wrappers (Mortal EventExt / EventWithCanAct)
// ---------------------------------------------------------------------------

/// Optional inference / evaluation telemetry attached to an event.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Metadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q_values: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen_action: Option<PkAIAction>,
    /// Arbitrary-width hexadecimal action bitmask (supports 16-bit, 120-bit, 360-bit, 720-bit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_greedy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_time_ns: Option<u64>,
}

/// Event paired with optional policy telemetry (use `io::read_events_ext` / `write_events_ext`
/// when telemetry is present; use `io::read_events` / `write_events` for zero-flatten speed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventExt {
    #[serde(flatten)]
    pub event: PkAIEvent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Metadata>,
}

impl EventExt {
    pub const fn no_meta(event: PkAIEvent) -> Self {
        Self { event, meta: None }
    }
}

impl From<PkAIEvent> for EventExt {
    fn from(event: PkAIEvent) -> Self {
        Self::no_meta(event)
    }
}

/// Event wrapper supporting live bot `can_act` gating (cf. Mortal's `EventWithCanAct`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventWithCanAct {
    #[serde(flatten)]
    pub event: PkAIEvent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_act: Option<bool>,
}

// ---------------------------------------------------------------------------
// Multi-Mode ActionCandidate & Reaction Validator
// ---------------------------------------------------------------------------

/// Multi-mode legality summary returned by battle trackers and engines.
///
/// Decoupled from `singles_63`-specific fixed bitmasks so Singles 63, Singles 66, Doubles 64,
/// and Doubles 66 all share one exact validation model; fast `singles_63` bitmask helpers are
/// provided via dedicated methods.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionCandidate {
    pub phase: Phase,
    pub turn: u16,
    pub shape: FormatShape,
    #[serde(default)]
    pub gimmick_rule: GimmickRule,
    pub needs_action: bool,
    /// Per-slot legality (length 1 in Singles, 2 in Doubles).
    pub slot_requests: Vec<SlotRequest>,
    /// 6-bit mask over stable bench `MonId(0..=5)` that can be switched in.
    pub legal_switch_mask: u8,
    /// 6-bit mask over fainted `MonId(0..=5)` that can be revived (`Revival Blessing`).
    #[serde(default)]
    pub legal_revive_mask: u8,
}

impl ActionCandidate {
    /// Construct an `ActionCandidate` directly from a `PkAIEvent::Request` and active `GimmickRule`.
    pub fn from_request(ev: &PkAIEvent, gimmick_rule: GimmickRule) -> Result<Self> {
        match ev {
            PkAIEvent::Request {
                turn,
                phase,
                needs_action,
                shape,
                slot_requests,
                legal_switch_mask,
                legal_revive_mask,
                ..
            } => Ok(Self {
                phase: *phase,
                turn: *turn,
                shape: *shape,
                gimmick_rule,
                needs_action: *needs_action,
                slot_requests: slot_requests.clone(),
                legal_switch_mask: *legal_switch_mask,
                legal_revive_mask: *legal_revive_mask,
            }),
            other => Err(PkAIError::InvalidProtocol(format!(
                "expected Request event, got {other:?}"
            ))),
        }
    }

    #[inline]
    pub const fn can_act(&self) -> bool {
        self.needs_action && !matches!(self.phase, Phase::Terminal)
    }

    #[inline]
    pub fn can_mega(&self) -> bool {
        self.gimmick_rule.allows_mega() && self.slot_requests.iter().any(|s| s.can_mega)
    }

    #[inline]
    pub fn can_tera(&self) -> bool {
        self.gimmick_rule.allows_tera() && self.slot_requests.iter().any(|s| s.can_tera)
    }

    #[inline]
    pub fn can_dynamax(&self) -> bool {
        self.gimmick_rule.allows_dynamax() && self.slot_requests.iter().any(|s| s.can_dynamax)
    }

    #[inline]
    pub fn can_zmove(&self) -> bool {
        self.gimmick_rule.allows_zmove() && self.slot_requests.iter().any(|s| s.can_zmove)
    }

    #[inline]
    pub fn any_trapped(&self) -> bool {
        self.slot_requests.iter().any(|s| s.trapped)
    }

    #[inline]
    pub fn all_trapped(&self) -> bool {
        !self.slot_requests.is_empty() && self.slot_requests.iter().all(|s| s.trapped)
    }

    #[inline]
    pub fn can_move(&self) -> bool {
        self.slot_requests
            .iter()
            .any(|sr| sr.legal_move_mask != 0 || sr.can_struggle)
    }

    #[inline]
    pub const fn can_switch(&self) -> bool {
        self.legal_switch_mask != 0
    }

    #[inline]
    pub fn can_revive(&self) -> bool {
        self.legal_revive_mask != 0 && self.slot_requests.iter().any(|s| s.can_revive)
    }

    /// Fast 120-bit preview legality mask for `singles_63` (returns `0` outside TeamPreview or non-63 formats).
    pub fn singles_63_preview_mask_bits(&self) -> u128 {
        if !self.needs_action || self.phase != Phase::TeamPreview || self.shape.bring_size != 3 {
            return 0;
        }
        let mut bits = 0u128;
        let n = self.shape.team_size.min(6);
        for idx in 0..crate::codec::singles_63::PREVIEW_ACTION_DIM {
            if let Some([a, b, c]) = crate::codec::singles_63::preview_index_to_order(idx) {
                if a < n && b < n && c < n {
                    bits |= 1u128 << idx;
                }
            }
        }
        bits
    }

    /// Fast 16-bit single-gimmick battle legality mask for `singles_63` (`0..=3` moves, `4..=7`
    /// gimmick moves, `8..=13` switches, `14` struggle, `15` noop).
    pub fn singles_63_battle_mask_bits(&self) -> u16 {
        use crate::codec::singles_63::{
            ACT_GIMMICK_MOVE_BASE, ACT_MOVE_BASE, ACT_NOOP, ACT_STRUGGLE, ACT_SWITCH_BASE,
        };
        if !self.needs_action || !self.shape.is_singles() {
            return 1u16 << ACT_NOOP;
        }
        let mut bits = 0u16;
        match self.phase {
            Phase::TeamPreview | Phase::Terminal => return 1u16 << ACT_NOOP,
            Phase::ForceSwitch => {
                for m in 0..self.shape.team_size.min(6) {
                    if (self.legal_switch_mask & (1u8 << m)) != 0 {
                        bits |= 1u16 << (ACT_SWITCH_BASE + m as usize);
                    }
                }
                if bits == 0 && !self.can_revive() {
                    bits |= 1u16 << ACT_NOOP;
                }
            }
            Phase::Turn => {
                if let Some(sr) = self.slot_requests.first() {
                    if sr.can_struggle {
                        bits |= 1u16 << ACT_STRUGGLE;
                    } else {
                        let has_gimmick = (sr.can_mega && self.gimmick_rule.allows_mega())
                            || (sr.can_tera && self.gimmick_rule.allows_tera())
                            || (sr.can_dynamax && self.gimmick_rule.allows_dynamax());
                        for ms in 0..4usize {
                            if (sr.legal_move_mask & (1u8 << ms)) != 0 {
                                bits |= 1u16 << (ACT_MOVE_BASE + ms);
                                if has_gimmick {
                                    bits |= 1u16 << (ACT_GIMMICK_MOVE_BASE + ms);
                                }
                            }
                        }
                    }
                    if !sr.trapped {
                        for m in 0..self.shape.team_size.min(6) {
                            if (self.legal_switch_mask & (1u8 << m)) != 0 {
                                bits |= 1u16 << (ACT_SWITCH_BASE + m as usize);
                            }
                        }
                    }
                    if bits == 0 && sr.can_pass {
                        bits |= 1u16 << ACT_NOOP;
                    }
                }
            }
        }
        bits
    }

    #[inline]
    pub fn is_legal_singles_63_preview(&self, idx: usize) -> bool {
        idx < crate::codec::singles_63::PREVIEW_ACTION_DIM
            && ((self.singles_63_preview_mask_bits() >> idx) & 1) != 0
    }

    #[inline]
    pub fn is_legal_singles_63_battle(&self, idx: usize) -> bool {
        idx < crate::codec::singles_63::BATTLE_ACTION_DIM
            && ((self.singles_63_battle_mask_bits() >> idx) & 1) != 0
    }

    /// Strict multi-mode reaction validator covering Singles, Doubles `Joint`, short teams,
    /// per-move target legality, gimmick rules, Commander `can_pass`, and Revival Blessing.
    pub fn validate_action(&self, action: &PkAIAction) -> Result<()> {
        if !self.needs_action {
            return match action {
                PkAIAction::Noop => Ok(()),
                other => Err(PkAIError::InvalidAction(format!(
                    "side does not need action, expected Noop, got {other:?}"
                ))),
            };
        }
        match self.phase {
            Phase::Terminal => Err(PkAIError::InvalidAction(
                "battle has already terminated".to_string(),
            )),
            Phase::TeamPreview => match action {
                PkAIAction::TeamSelect { order } => {
                    let expected = self.shape.bring_size.max(1) as usize;
                    let team_size = self.shape.team_size.min(6);
                    if order.len() != expected {
                        return Err(PkAIError::InvalidAction(format!(
                            "team_select length {} != bring_size {expected}",
                            order.len()
                        )));
                    }
                    let mut seen = [false; 6];
                    for &m in order {
                        let idx = m.as_u8();
                        if idx >= team_size || seen[idx as usize] {
                            return Err(PkAIError::InvalidAction(format!(
                                "invalid or duplicate mon_id {idx} for team_size={team_size} in {order:?}"
                            )));
                        }
                        seen[idx as usize] = true;
                    }
                    Ok(())
                }
                other => Err(PkAIError::InvalidAction(format!(
                    "expected team_select in TeamPreview, got {other:?}"
                ))),
            },
            Phase::Turn | Phase::ForceSwitch => {
                if self.shape.is_singles() {
                    let sr = self.slot_requests.first().ok_or_else(|| {
                        PkAIError::InvalidAction("missing slot_request for slot 0".to_string())
                    })?;
                    let mut gimmicks = GimmickUsage::default();
                    let mut used_sw = 0u8;
                    let mut used_rev = 0u8;
                    self.validate_slot_action(
                        0,
                        sr,
                        action,
                        &mut gimmicks,
                        &mut used_sw,
                        &mut used_rev,
                    )
                } else {
                    self.validate_doubles_joint(action)
                }
            }
        }
    }

    fn validate_doubles_joint(&self, action: &PkAIAction) -> Result<()> {
        let slot_actions = match action {
            PkAIAction::Joint { slot_actions } => slot_actions,
            other => {
                return Err(PkAIError::InvalidAction(format!(
                    "doubles format (active_slots={}) requires Joint action, got {other:?}",
                    self.shape.active_slots
                )))
            }
        };
        if slot_actions.len() != self.shape.active_slots as usize {
            return Err(PkAIError::InvalidAction(format!(
                "Joint action len {} != active_slots {}",
                slot_actions.len(),
                self.shape.active_slots
            )));
        }
        let mut gimmicks = GimmickUsage::default();
        let mut used_switch_targets = 0u8;
        let mut used_revive_targets = 0u8;

        for (slot_i, act) in slot_actions.iter().enumerate() {
            let sr = self.slot_requests.get(slot_i).ok_or_else(|| {
                PkAIError::InvalidAction(format!("missing slot_request for slot {slot_i}"))
            })?;
            self.validate_slot_action(
                slot_i,
                sr,
                act,
                &mut gimmicks,
                &mut used_switch_targets,
                &mut used_revive_targets,
            )?;
        }
        Ok(())
    }

    fn validate_slot_action(
        &self,
        slot_i: usize,
        sr: &SlotRequest,
        act: &PkAIAction,
        gimmicks: &mut GimmickUsage,
        used_switch_targets: &mut u8,
        used_revive_targets: &mut u8,
    ) -> Result<()> {
        match act {
            PkAIAction::Noop => {
                if self.phase == Phase::ForceSwitch && (sr.force_switch || sr.can_revive) {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} requires a forced switch or revive, got Noop"
                    )));
                }
                if self.phase == Phase::Turn && sr.mon_id.is_some() && !sr.can_pass {
                    return Err(PkAIError::InvalidAction(format!(
                        "active slot {slot_i} cannot Noop during Turn"
                    )));
                }
                Ok(())
            }
            PkAIAction::Move {
                slot,
                move_slot,
                gimmick,
                target,
            } => {
                if slot.as_usize() != slot_i {
                    return Err(PkAIError::InvalidAction(format!(
                        "action slot {} != expected slot {slot_i}",
                        slot.as_u8()
                    )));
                }
                if self.phase != Phase::Turn || sr.mon_id.is_none() || sr.can_revive {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} cannot use Move in phase {:?}",
                        self.phase
                    )));
                }
                if (sr.legal_move_mask & move_slot.bit()) == 0 {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} move_slot {} is illegal",
                        move_slot.as_u8()
                    )));
                }
                if !sr.is_target_legal(*move_slot, *target) {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} move_slot {} target {target:?} is illegal (mask=0x{:02x})",
                        move_slot.as_u8(),
                        sr.move_target_masks[move_slot.as_usize()]
                    )));
                }
                if !self.gimmick_rule.allows_choice(*gimmick) {
                    return Err(PkAIError::InvalidAction(format!(
                        "gimmick {gimmick:?} is forbidden by ruleset {:?}",
                        self.gimmick_rule
                    )));
                }
                match gimmick {
                    GimmickChoice::None => {}
                    GimmickChoice::Mega => {
                        if !sr.can_mega {
                            return Err(PkAIError::InvalidAction(format!(
                                "slot {slot_i} cannot Mega Evolve"
                            )));
                        }
                        if gimmicks.mega {
                            return Err(PkAIError::InvalidAction(
                                "cannot Mega Evolve two slots in the same turn".to_string(),
                            ));
                        }
                        gimmicks.mega = true;
                    }
                    GimmickChoice::Tera => {
                        if !sr.can_tera {
                            return Err(PkAIError::InvalidAction(format!(
                                "slot {slot_i} cannot Terastallize"
                            )));
                        }
                        if gimmicks.tera {
                            return Err(PkAIError::InvalidAction(
                                "cannot Terastallize two slots in the same turn".to_string(),
                            ));
                        }
                        gimmicks.tera = true;
                    }
                    GimmickChoice::Dynamax => {
                        if !sr.can_dynamax {
                            return Err(PkAIError::InvalidAction(format!(
                                "slot {slot_i} cannot Dynamax"
                            )));
                        }
                        if gimmicks.dynamax {
                            return Err(PkAIError::InvalidAction(
                                "cannot Dynamax two slots in the same turn".to_string(),
                            ));
                        }
                        gimmicks.dynamax = true;
                    }
                    GimmickChoice::Zmove => {
                        if !sr.can_zmove || (sr.zmove_mask & move_slot.bit()) == 0 {
                            return Err(PkAIError::InvalidAction(format!(
                                "slot {slot_i} move_slot {} cannot use Z-Move",
                                move_slot.as_u8()
                            )));
                        }
                        if gimmicks.zmove {
                            return Err(PkAIError::InvalidAction(
                                "cannot use Z-Move on two slots in the same turn".to_string(),
                            ));
                        }
                        gimmicks.zmove = true;
                    }
                }
                Ok(())
            }
            PkAIAction::Struggle { slot } => {
                if slot.as_usize() != slot_i {
                    return Err(PkAIError::InvalidAction(format!(
                        "action slot {} != expected slot {slot_i}",
                        slot.as_u8()
                    )));
                }
                if self.phase != Phase::Turn || !sr.can_struggle {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} cannot Struggle"
                    )));
                }
                Ok(())
            }
            PkAIAction::Switch { slot, to_mon } => {
                if slot.as_usize() != slot_i {
                    return Err(PkAIError::InvalidAction(format!(
                        "action slot {} != expected slot {slot_i}",
                        slot.as_u8()
                    )));
                }
                if sr.can_revive {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} must choose a Revive target, not Switch"
                    )));
                }
                if self.phase == Phase::ForceSwitch && !sr.force_switch {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} does not require a forced switch"
                    )));
                }
                if self.phase == Phase::Turn && sr.trapped {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} is trapped and cannot switch"
                    )));
                }
                let bit = to_mon.bit();
                if (self.legal_switch_mask & bit) == 0 {
                    return Err(PkAIError::InvalidAction(format!(
                        "mon_id {} is not a legal switch target",
                        to_mon.as_u8()
                    )));
                }
                if (*used_switch_targets & bit) != 0 {
                    return Err(PkAIError::InvalidAction(format!(
                        "cannot switch two active slots to the same bench mon_id {}",
                        to_mon.as_u8()
                    )));
                }
                *used_switch_targets |= bit;
                Ok(())
            }
            PkAIAction::Revive { slot, to_mon } => {
                if slot.as_usize() != slot_i {
                    return Err(PkAIError::InvalidAction(format!(
                        "action slot {} != expected slot {slot_i}",
                        slot.as_u8()
                    )));
                }
                if !sr.can_revive {
                    return Err(PkAIError::InvalidAction(format!(
                        "slot {slot_i} cannot revive"
                    )));
                }
                let bit = to_mon.bit();
                if (self.legal_revive_mask & bit) == 0 {
                    return Err(PkAIError::InvalidAction(format!(
                        "mon_id {} is not a legal revive target",
                        to_mon.as_u8()
                    )));
                }
                if (*used_revive_targets & bit) != 0 {
                    return Err(PkAIError::InvalidAction(format!(
                        "cannot revive the same mon_id {} twice",
                        to_mon.as_u8()
                    )));
                }
                *used_revive_targets |= bit;
                Ok(())
            }
            other => Err(PkAIError::InvalidAction(format!(
                "invalid slot action for slot {slot_i}: {other:?}"
            ))),
        }
    }
}

#[derive(Default)]
struct GimmickUsage {
    mega: bool,
    tera: bool,
    dynamax: bool,
    zmove: bool,
}

// ---------------------------------------------------------------------------
// Complete Ruleset-Aware HP Masking, Viewer Filtering & CTS/OTS Auditing
// ---------------------------------------------------------------------------

/// Convert exact HP to public Showdown percentage (`0..=100 / 100`).
/// - `HpRounding::ChampionsFloor`: `Math.floor(100 * hp / maxhp) || 1`
/// - `HpRounding::MainlineCeil`: `Math.ceil(100 * hp / maxhp)` clamped to `99`
#[inline]
pub fn public_hp_fraction(hp: u16, max_hp: u16, rounding: HpRounding) -> (u16, u16) {
    if hp == 0 || max_hp == 0 {
        return (0, 100);
    }
    if hp >= max_hp {
        return (100, 100);
    }
    let pct = match rounding {
        HpRounding::ChampionsFloor => ((hp as u32 * 100) / max_hp as u32).clamp(1, 99) as u16,
        HpRounding::MainlineCeil => (hp as u32 * 100).div_ceil(max_hp as u32).clamp(1, 99) as u16,
    };
    (pct, 100)
}

/// Complete viewer-isolation projection for ANY `PkAIEvent`.
///
/// Returns `None` when the event is strictly private to another side (opponent `Choice` or
/// `Request`). Otherwise returns the redacted event with:
/// - `StartBattle.seed` stripped and `viewer` rewritten for non-Omniscient viewers;
/// - `TeamPreview.teams` redacted per CTS/OTS rules for every non-owned side;
/// - Opponent exact HP quantized using `hp_rounding`;
/// - `Switch.disguised_as` applied and stripped for non-owner/non-Omniscient viewers;
/// - Omniscient-only hidden `duration` and `sub_hp` stripped for non-Omniscient viewers.
pub fn filter_event_for_viewer(
    ev: &PkAIEvent,
    viewer: Viewer,
    hp_rounding: HpRounding,
    open_team_sheets: bool,
) -> Option<PkAIEvent> {
    let viewer_side = viewer.side();
    let is_omniscient = viewer == Viewer::Omniscient;
    let mask_hp = |side: Side, hp_num: u16, hp_den: u16| -> (u16, u16) {
        if is_omniscient || viewer_side == Some(side) {
            (hp_num, hp_den)
        } else {
            public_hp_fraction(hp_num, hp_den, hp_rounding)
        }
    };

    match ev {
        PkAIEvent::StartBattle {
            pkai_version,
            format_id,
            game_type,
            shape,
            open_team_sheets: ev_ots,
            ruleset,
            seed,
            ..
        } => Some(PkAIEvent::StartBattle {
            pkai_version: pkai_version.clone(),
            format_id: format_id.clone(),
            game_type: *game_type,
            shape: *shape,
            open_team_sheets: *ev_ots,
            ruleset: ruleset.clone(),
            viewer,
            seed: if is_omniscient { seed.clone() } else { None },
        }),
        PkAIEvent::TeamPreview { teams } => {
            if is_omniscient {
                return Some(ev.clone());
            }
            let filter_side = |s: usize| -> Vec<PreviewMon> {
                if viewer_side.map(|vs| vs.as_usize()) == Some(s) {
                    teams[s].clone()
                } else {
                    teams[s]
                        .iter()
                        .map(|m| m.strip_secrets(open_team_sheets))
                        .collect()
                }
            };
            Some(PkAIEvent::TeamPreview {
                teams: [filter_side(0), filter_side(1)],
            })
        }
        PkAIEvent::Choice { actor, .. } => {
            if is_omniscient || viewer_side == Some(*actor) {
                Some(ev.clone())
            } else {
                None
            }
        }
        PkAIEvent::Request { actor, .. } => {
            if is_omniscient || viewer_side == Some(*actor) {
                Some(ev.clone())
            } else {
                None
            }
        }
        PkAIEvent::Switch {
            side,
            slot,
            mon_id,
            disguised_as,
            species,
            hp_num,
            hp_den,
            status,
            reason,
        } => {
            let (hn, hd) = mask_hp(*side, *hp_num, *hp_den);
            let sees_true = is_omniscient || viewer_side == Some(*side);
            let visible_mon_id = if sees_true {
                *mon_id
            } else {
                disguised_as.unwrap_or(*mon_id)
            };
            Some(PkAIEvent::Switch {
                side: *side,
                slot: *slot,
                mon_id: visible_mon_id,
                disguised_as: if sees_true { *disguised_as } else { None },
                species: species.clone(),
                hp_num: hn,
                hp_den: hd,
                status: *status,
                reason: reason.clone(),
            })
        }
        PkAIEvent::Replace {
            side,
            slot,
            true_mon_id,
            species,
            hp_num,
            hp_den,
            status,
        } => {
            let (hn, hd) = mask_hp(*side, *hp_num, *hp_den);
            Some(PkAIEvent::Replace {
                side: *side,
                slot: *slot,
                true_mon_id: *true_mon_id,
                species: species.clone(),
                hp_num: hn,
                hp_den: hd,
                status: *status,
            })
        }
        PkAIEvent::Damage {
            side,
            slot,
            mon_id,
            hp_num,
            hp_den,
            source,
            source_ref,
            crit,
            effectiveness,
        } => {
            let (hn, hd) = mask_hp(*side, *hp_num, *hp_den);
            Some(PkAIEvent::Damage {
                side: *side,
                slot: *slot,
                mon_id: *mon_id,
                hp_num: hn,
                hp_den: hd,
                source: source.clone(),
                source_ref: *source_ref,
                crit: *crit,
                effectiveness: *effectiveness,
            })
        }
        PkAIEvent::Heal {
            side,
            slot,
            mon_id,
            hp_num,
            hp_den,
            source,
        } => {
            let (hn, hd) = mask_hp(*side, *hp_num, *hp_den);
            Some(PkAIEvent::Heal {
                side: *side,
                slot: *slot,
                mon_id: *mon_id,
                hp_num: hn,
                hp_den: hd,
                source: source.clone(),
            })
        }
        PkAIEvent::Revive {
            side,
            mon_id,
            hp_num,
            hp_den,
        } => {
            let (hn, hd) = mask_hp(*side, *hp_num, *hp_den);
            Some(PkAIEvent::Revive {
                side: *side,
                mon_id: *mon_id,
                hp_num: hn,
                hp_den: hd,
            })
        }
        PkAIEvent::Status {
            side,
            slot,
            mon_id,
            status,
            source,
            duration,
        } => Some(PkAIEvent::Status {
            side: *side,
            slot: *slot,
            mon_id: *mon_id,
            status: *status,
            source: source.clone(),
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::Weather {
            weather,
            source,
            duration,
        } => Some(PkAIEvent::Weather {
            weather: *weather,
            source: source.clone(),
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::Terrain {
            terrain,
            source,
            duration,
        } => Some(PkAIEvent::Terrain {
            terrain: *terrain,
            source: source.clone(),
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::FieldEffect {
            effect,
            active,
            duration,
        } => Some(PkAIEvent::FieldEffect {
            effect: effect.clone(),
            active: *active,
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::SideCondition {
            side,
            condition,
            layers,
            duration,
        } => Some(PkAIEvent::SideCondition {
            side: *side,
            condition: condition.clone(),
            layers: *layers,
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::SlotCondition {
            side,
            slot,
            condition,
            active,
            source_mon,
            duration,
        } => Some(PkAIEvent::SlotCondition {
            side: *side,
            slot: *slot,
            condition: condition.clone(),
            active: *active,
            source_mon: if is_omniscient { *source_mon } else { None },
            duration: if is_omniscient { *duration } else { None },
        }),
        PkAIEvent::Volatile {
            side,
            slot,
            mon_id,
            volatile,
            active,
            detail,
            duration,
            sub_hp,
        } => Some(PkAIEvent::Volatile {
            side: *side,
            slot: *slot,
            mon_id: *mon_id,
            volatile: volatile.clone(),
            active: *active,
            detail: detail.clone(),
            duration: if is_omniscient { *duration } else { None },
            sub_hp: if is_omniscient { *sub_hp } else { None },
        }),
        other => Some(other.clone()),
    }
}

/// Complete CTS & OTS viewer-isolation auditor covering every private field and event type.
pub fn validate_viewer_isolation(events: &[PkAIEvent], viewer: Viewer) -> Vec<String> {
    let mut violations = Vec::new();
    if viewer == Viewer::Omniscient {
        return violations;
    }
    let own_side = viewer.side();
    let mut ots = false;

    for (i, ev) in events.iter().enumerate() {
        match ev {
            PkAIEvent::StartBattle {
                open_team_sheets,
                seed,
                ..
            } => {
                ots = *open_team_sheets;
                if seed.is_some() {
                    violations.push(format!(
                        "event[{i}] start_battle leaked RNG seed to viewer={viewer}"
                    ));
                }
            }
            PkAIEvent::TeamPreview { teams } => {
                for (side_idx, team) in teams.iter().enumerate() {
                    if own_side.map(|s| s.as_usize()) == Some(side_idx) {
                        continue;
                    }
                    for mon in team {
                        // Private spread/stat fields must NEVER leak to non-owners, even under OTS!
                        if mon.nature.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} nature to viewer={viewer}"
                            ));
                        }
                        if mon.sp.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} sp to viewer={viewer}"
                            ));
                        }
                        if mon.evs.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} evs to viewer={viewer}"
                            ));
                        }
                        if mon.ivs.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} ivs to viewer={viewer}"
                            ));
                        }
                        if mon.happiness.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} happiness to viewer={viewer}"
                            ));
                        }
                        if mon.dynamax_level.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} dynamax_level to viewer={viewer}"
                            ));
                        }
                        if mon.stats.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} stats to viewer={viewer}"
                            ));
                        }
                        if mon.move_max_pp.is_some() {
                            violations.push(format!(
                                "event[{i}] team_preview leaked side={side_idx} move_max_pp to viewer={viewer}"
                            ));
                        }
                        // CTS-only secret fields (allowed under OTS, forbidden under CTS)
                        if !ots {
                            if mon.ability.is_some() {
                                violations.push(format!(
                                    "event[{i}] team_preview leaked side={side_idx} ability under CTS"
                                ));
                            }
                            if mon.item.is_some() {
                                violations.push(format!(
                                    "event[{i}] team_preview leaked side={side_idx} item under CTS"
                                ));
                            }
                            if mon.tera_type.is_some() {
                                violations.push(format!(
                                    "event[{i}] team_preview leaked side={side_idx} tera_type under CTS"
                                ));
                            }
                            if mon.gigantamax.is_some() {
                                violations.push(format!(
                                    "event[{i}] team_preview leaked side={side_idx} gigantamax under CTS"
                                ));
                            }
                            if mon.moves.is_some() {
                                violations.push(format!(
                                    "event[{i}] team_preview leaked side={side_idx} moves under CTS"
                                ));
                            }
                        }
                    }
                }
            }
            PkAIEvent::Choice { actor, .. } => {
                if own_side != Some(*actor) {
                    violations.push(format!(
                        "event[{i}] choice leaked private decision of actor={actor} to viewer={viewer}"
                    ));
                }
            }
            PkAIEvent::Request { actor, .. } => {
                if own_side != Some(*actor) {
                    violations.push(format!(
                        "event[{i}] request leaked private request of actor={actor} to viewer={viewer}"
                    ));
                }
            }
            PkAIEvent::Switch {
                side,
                disguised_as,
                hp_den,
                ..
            } => {
                if own_side != Some(*side) {
                    if disguised_as.is_some() {
                        violations.push(format!(
                            "event[{i}] switch leaked Illusion disguised_as of side={side} to viewer={viewer}"
                        ));
                    }
                    if *hp_den != 100 && *hp_den != 0 {
                        violations.push(format!(
                            "event[{i}] switch leaked exact max_hp={hp_den} of side={side}"
                        ));
                    }
                }
            }
            PkAIEvent::Replace { side, hp_den, .. }
            | PkAIEvent::Damage { side, hp_den, .. }
            | PkAIEvent::Heal { side, hp_den, .. }
            | PkAIEvent::Revive { side, hp_den, .. }
                if own_side != Some(*side) && *hp_den != 100 && *hp_den != 0 =>
            {
                violations.push(format!(
                    "event[{i}] leaked exact max_hp={hp_den} of side={side} (expected 100)"
                ));
            }
            PkAIEvent::Status {
                duration: Some(_), ..
            }
            | PkAIEvent::Weather {
                duration: Some(_), ..
            }
            | PkAIEvent::Terrain {
                duration: Some(_), ..
            }
            | PkAIEvent::FieldEffect {
                duration: Some(_), ..
            }
            | PkAIEvent::SideCondition {
                duration: Some(_), ..
            } => {
                violations.push(format!(
                    "event[{i}] leaked Omniscient-only hidden duration to viewer={viewer}"
                ));
            }
            PkAIEvent::SlotCondition {
                source_mon,
                duration,
                ..
            } if source_mon.is_some() || duration.is_some() => {
                violations.push(format!(
                    "event[{i}] slot_condition leaked Omniscient-only metadata to viewer={viewer}"
                ));
            }
            PkAIEvent::Volatile {
                duration, sub_hp, ..
            } if duration.is_some() || sub_hp.is_some() => {
                violations.push(format!(
                    "event[{i}] volatile leaked Omniscient-only duration/sub_hp to viewer={viewer}"
                ));
            }
            _ => {}
        }
    }
    violations
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_consistency_v3_singles_doubles_and_full_info_events() {
        let lines = [
            r#"{"type":"turn","turn":1}"#,
            r#"{"type":"switch","side":0,"slot":1,"mon_id":2,"species":"latios","hp_num":157,"hp_den":157,"reason":"lead"}"#,
            r#"{"type":"replace","side":1,"slot":0,"true_mon_id":4,"species":"zoroarkhisui","hp_num":100,"hp_den":100}"#,
            r#"{"type":"swap_positions","side":0,"slot_a":0,"slot_b":1}"#,
            r#"{"type":"mega","side":0,"slot":0,"mon_id":0,"new_species":"charizardmegay","item":"charizarditey"}"#,
            r#"{"type":"terastallize","side":1,"slot":1,"mon_id":3,"tera_type":"fairy"}"#,
            r#"{"type":"dynamax","side":0,"slot":0,"mon_id":0,"gigantamax":true,"active":true}"#,
            r#"{"type":"forme_change","side":0,"slot":0,"mon_id":1,"new_species":"palafinhero","permanent":true}"#,
            r#"{"type":"type_change","side":0,"slot":0,"mon_id":1,"types":["fire"]}"#,
            r#"{"type":"type_change","side":0,"slot":0,"mon_id":1,"types":["ghost"],"added":true}"#,
            r#"{"type":"ability_change","side":1,"slot":0,"mon_id":2,"ability":"intimidate","old_ability":"levitate"}"#,
            r#"{"type":"move_set_change","side":0,"slot":0,"mon_id":1,"moves":[["earthquake",5],["protect",5]]}"#,
            r#"{"type":"move","side":0,"slot":0,"mon_id":0,"move":"heatwave","targets":[{"side":1,"slot":0},{"side":1,"slot":1}],"spread":true,"failed":false}"#,
            r#"{"type":"miss","side":0,"slot":0,"mon_id":0,"target_side":1,"target_slot":1,"move":"heatwave"}"#,
            r#"{"type":"immune","side":1,"slot":0,"mon_id":2,"reason":"flashfire","move":"heatwave"}"#,
            r#"{"type":"activate","side":1,"slot":1,"mon_id":3,"effect":"protect"}"#,
            r#"{"type":"weather","weather":"sun","source":"drought","duration":8}"#,
            r#"{"type":"terrain","terrain":"grassy","source":"grassysurge"}"#,
            r#"{"type":"volatile","side":0,"slot":0,"mon_id":0,"volatile":"protosynthesis","active":true,"detail":"protosynthesisatk"}"#,
            r#"{"type":"set_boosts","side":1,"slot":0,"mon_id":2,"boosts":[0,0,0,0,0,0,0],"source":"haze"}"#,
            r#"{"type":"slot_condition","side":0,"slot":0,"condition":"wish","active":true}"#,
            r#"{"type":"reveal_item","side":1,"slot":0,"mon_id":2,"item":"focussash","state":"consumed"}"#,
            r#"{"type":"pp_change","side":1,"slot":0,"mon_id":2,"move":"protect","delta":-4}"#,
            r#"{"type":"revive","side":0,"mon_id":5,"hp_num":78,"hp_den":156}"#,
            r#"{"type":"choice","actor":0,"action":{"type":"joint","slot_actions":[{"type":"move","slot":0,"move_slot":0,"gimmick":"mega","target":"opp_0"},{"type":"switch","slot":1,"to_mon":4}]}}"#,
            r#"{"type":"end_battle","winner":0,"turns":9,"reason":"ko"}"#,
        ];
        for line in lines {
            let expected: serde_json::Value = serde_json::from_str(line).unwrap();
            let ev: PkAIEvent = serde_json::from_str(line).unwrap();
            let actual = serde_json::to_value(&ev).unwrap();
            assert_eq!(expected, actual, "roundtrip mismatch for {line}");
        }
    }

    #[test]
    fn bound_and_enum_checks_reject_invalid_values() {
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"faint","side":2,"slot":0,"mon_id":0})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"faint","side":0,"slot":2,"mon_id":0})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"faint","side":0,"slot":0,"mon_id":6})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIAction>(
            json!({"type":"move","slot":0,"move_slot":4})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"boost","side":0,"slot":0,"mon_id":0,"stat":"banana","delta":1})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"boost","side":0,"slot":0,"mon_id":0,"stat":"atk","delta":7})
        )
        .is_err());
        assert!(serde_json::from_value::<PkAIEvent>(
            json!({"type":"weather","weather":"sunnyday","source":"ps"})
        )
        .is_err());
        // Rust constructors enforce bounds too!
        assert!(Side::new(2).is_err());
        assert!(MonId::new(6).is_err());
        assert!(MoveSlot::new(4).is_err());
        assert!(BoostStage::new(7).is_err());
    }

    #[test]
    fn doubles_joint_validates_targets_gimmicks_commander_and_force_switch() {
        let cand = ActionCandidate {
            phase: Phase::Turn,
            turn: 1,
            shape: FormatShape::DOUBLES_64,
            gimmick_rule: GimmickRule::MegaOnly,
            needs_action: true,
            slot_requests: vec![
                SlotRequest {
                    slot: Slot::A,
                    mon_id: Some(MonId::new(0).unwrap()),
                    can_mega: true,
                    legal_move_mask: 0b0011,
                    // Move 0 = single foe/ally, Move 1 = spread (auto)
                    move_target_masks: [
                        target_mask::OPP_0 | target_mask::OPP_1 | target_mask::ALLY_1,
                        target_mask::AUTO,
                        0,
                        0,
                    ],
                    ..Default::default()
                },
                SlotRequest {
                    slot: Slot::B,
                    mon_id: Some(MonId::new(1).unwrap()),
                    can_pass: true, // e.g. Commander-eaten Tatsugiri
                    can_mega: true,
                    legal_move_mask: 0b0001,
                    move_target_masks: [target_mask::ALLY_0, 0, 0, 0], // Helping Hand (ally only)
                    ..Default::default()
                },
            ],
            legal_switch_mask: (1 << 2) | (1 << 3),
            legal_revive_mask: 0,
        };

        // Valid: slot 0 Mega targeted Opp0, slot 1 Commander Noop
        let ok = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new(0).unwrap(),
                    gimmick: GimmickChoice::Mega,
                    target: TargetSlot::Opp0,
                },
                PkAIAction::Noop,
            ],
        };
        assert!(cand.validate_action(&ok).is_ok());

        // Invalid: Helping Hand (ALLY_0 only) targeting Opp0
        let bad_target = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new(1).unwrap(),
                    gimmick: GimmickChoice::None,
                    target: TargetSlot::None,
                },
                PkAIAction::Move {
                    slot: Slot::B,
                    move_slot: MoveSlot::new(0).unwrap(),
                    gimmick: GimmickChoice::None,
                    target: TargetSlot::Opp0,
                },
            ],
        };
        assert!(cand.validate_action(&bad_target).is_err());

        // Invalid: spread move with explicit target
        let bad_spread_target = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new(1).unwrap(),
                    gimmick: GimmickChoice::None,
                    target: TargetSlot::Opp0,
                },
                PkAIAction::Noop,
            ],
        };
        assert!(cand.validate_action(&bad_spread_target).is_err());

        // Invalid: Dynamax forbidden under MegaOnly
        let bad_gimmick = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new(0).unwrap(),
                    gimmick: GimmickChoice::Dynamax,
                    target: TargetSlot::Opp0,
                },
                PkAIAction::Noop,
            ],
        };
        assert!(cand.validate_action(&bad_gimmick).is_err());

        // Invalid: ForceSwitch rejects Switch on non-forcing slot
        let fs_cand = ActionCandidate {
            phase: Phase::ForceSwitch,
            turn: 2,
            shape: FormatShape::DOUBLES_64,
            gimmick_rule: GimmickRule::MegaOnly,
            needs_action: true,
            slot_requests: vec![
                SlotRequest {
                    slot: Slot::A,
                    force_switch: true,
                    ..Default::default()
                },
                SlotRequest {
                    slot: Slot::B,
                    mon_id: Some(MonId::new(1).unwrap()),
                    force_switch: false,
                    ..Default::default()
                },
            ],
            legal_switch_mask: (1 << 2) | (1 << 3),
            legal_revive_mask: 0,
        };
        let bad_fs = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Switch {
                    slot: Slot::A,
                    to_mon: MonId::new(2).unwrap(),
                },
                PkAIAction::Switch {
                    slot: Slot::B,
                    to_mon: MonId::new(3).unwrap(),
                },
            ],
        };
        assert!(fs_cand.validate_action(&bad_fs).is_err());
    }

    #[test]
    fn complete_viewer_filter_and_auditor_cover_request_spectator_illusion_and_durations() {
        let mut p1_mon = PreviewMon::public(MonId::new(0).unwrap(), "zoroark", 50, Gender::Male);
        p1_mon.ability = Some("illusion".to_string());
        p1_mon.sp = Some([0, 0, 0, 32, 2, 32]);
        p1_mon.moves = Some(vec!["darkpulse".to_string()]);

        let omniscient_stream = vec![
            PkAIEvent::StartBattle {
                pkai_version: PKAI_VERSION.to_string(),
                format_id: "gen9championsbssregmd".to_string(),
                game_type: GameType::Singles,
                shape: FormatShape::SINGLES_63,
                open_team_sheets: false,
                ruleset: RulesetSpec::default(),
                viewer: Viewer::Omniscient,
                seed: Some("sodium,1,2,3,4".to_string()),
            },
            PkAIEvent::TeamPreview {
                teams: [vec![p1_mon.clone()], vec![p1_mon]],
            },
            PkAIEvent::Request {
                turn: 1,
                phase: Phase::Turn,
                actor: Side::P1,
                needs_action: true,
                shape: FormatShape::SINGLES_63,
                slot_requests: vec![],
                legal_switch_mask: 0,
                legal_revive_mask: 0,
                active_mon_ids: vec![],
                brought_mon_ids: vec![],
                legal_actions: vec![],
                own_stats: vec![],
                own_move_pp: vec![],
            },
            PkAIEvent::Choice {
                actor: Side::P1,
                action: PkAIAction::Noop,
            },
            PkAIEvent::Switch {
                side: Side::P1,
                slot: Slot::A,
                mon_id: MonId::new(0).unwrap(),
                disguised_as: Some(MonId::new(2).unwrap()),
                species: "garchomp".to_string(),
                hp_num: 135,
                hp_den: 135,
                status: None,
                reason: "lead".to_string(),
            },
            PkAIEvent::Weather {
                weather: Weather::Sun,
                source: "drought".to_string(),
                duration: Some(8),
            },
            PkAIEvent::Volatile {
                side: Side::P1,
                slot: Slot::A,
                mon_id: MonId::new(0).unwrap(),
                volatile: "substitute".to_string(),
                active: true,
                detail: None,
                duration: None,
                sub_hp: Some(33),
            },
        ];

        // Raw omniscient stream must be flagged heavily for Spectator & P2!
        assert!(validate_viewer_isolation(&omniscient_stream, Viewer::Omniscient).is_empty());
        assert!(validate_viewer_isolation(&omniscient_stream, Viewer::Spectator).len() >= 6);
        assert!(validate_viewer_isolation(&omniscient_stream, Viewer::P2).len() >= 5);

        // Filtering through `filter_event_for_viewer` must yield ZERO violations for every viewer!
        for v in [Viewer::P1, Viewer::P2, Viewer::Spectator] {
            let filtered: Vec<PkAIEvent> = omniscient_stream
                .iter()
                .filter_map(|e| filter_event_for_viewer(e, v, HpRounding::ChampionsFloor, false))
                .collect();
            assert!(
                validate_viewer_isolation(&filtered, v).is_empty(),
                "violations for {v}: {:?}",
                validate_viewer_isolation(&filtered, v)
            );
            // Verify Illusion switch was rewritten to disguised_as=2 for P2 & Spectator
            if v != Viewer::P1 {
                assert!(filtered.iter().any(|e| matches!(
                    e,
                    PkAIEvent::Switch { mon_id, disguised_as: None, hp_den: 100, .. }
                    if mon_id.as_u8() == 2
                )));
            }
        }
    }

    #[test]
    fn hp_rounding_matches_champions_floor_and_mainline_ceil() {
        assert_eq!(
            public_hp_fraction(0, 200, HpRounding::ChampionsFloor),
            (0, 100)
        );
        assert_eq!(
            public_hp_fraction(1, 200, HpRounding::ChampionsFloor),
            (1, 100)
        );
        assert_eq!(
            public_hp_fraction(99, 200, HpRounding::ChampionsFloor),
            (49, 100)
        );
        assert_eq!(
            public_hp_fraction(199, 200, HpRounding::ChampionsFloor),
            (99, 100)
        );
        assert_eq!(
            public_hp_fraction(99, 200, HpRounding::MainlineCeil),
            (50, 100)
        );
        assert_eq!(
            public_hp_fraction(199, 200, HpRounding::MainlineCeil),
            (99, 100)
        );
    }

    #[test]
    fn remap_active_illusion_masks_battle_events_without_touching_replace() {
        let true_id = MonId::new(1).unwrap();
        let fake_id = MonId::new(4).unwrap();
        let mut mv = PkAIEvent::Move {
            side: Side::P1,
            slot: Slot::A,
            mon_id: true_id,
            move_id: "lowkick".to_string(),
            targets: vec![TargetRef {
                side: Side::P2,
                slot: Slot::A,
            }],
            spread: false,
            failed: false,
        };
        mv.remap_active_illusion(Side::P1, true_id, fake_id);
        assert!(matches!(mv, PkAIEvent::Move { mon_id, .. } if mon_id == fake_id));

        let mut opp_mv = PkAIEvent::Move {
            side: Side::P2,
            slot: Slot::A,
            mon_id: true_id,
            move_id: "tackle".to_string(),
            targets: Vec::new(),
            spread: false,
            failed: false,
        };
        opp_mv.remap_active_illusion(Side::P1, true_id, fake_id);
        assert!(matches!(opp_mv, PkAIEvent::Move { mon_id, .. } if mon_id == true_id));

        let mut rep = PkAIEvent::Replace {
            side: Side::P1,
            slot: Slot::A,
            true_mon_id: true_id,
            species: "zoroarkhisui".to_string(),
            hp_num: 100,
            hp_den: 100,
            status: None,
        };
        rep.remap_active_illusion(Side::P1, true_id, fake_id);
        assert!(matches!(rep, PkAIEvent::Replace { true_mon_id, .. } if true_mon_id == true_id));
    }
}
