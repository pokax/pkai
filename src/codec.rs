//! Modular quantized action codecs and multi-mode Showdown choice formatting for `PkAI v3.0`.
//!
//! Format-specific neural action indices are isolated inside dedicated submodules
//! (`singles_63`, `doubles_64`) instead of polluting core protocol structs.

use crate::error::{PkAIError, Result};
use crate::event::{GimmickChoice, PkAIAction, TargetSlot};
use crate::types::MonId;

/// O(1) lookup-table codecs for 6-choose-3 Singles (Pokémon Champions BSS / SV BSS).
pub mod singles_63 {
    use crate::event::{GimmickChoice, PkAIAction, TargetSlot};
    use crate::ruleset::GimmickRule;
    use crate::types::{MonId, MoveSlot, Slot};

    /// Total ordered 3-permutations `P(6, 3) = 120`.
    pub const PREVIEW_ACTION_DIM: usize = 120;
    /// Single-gimmick battle action space:
    /// `0..=3` moves, `4..=7` move + gimmick (Mega/Tera/Dynamax), `8..=13` switch, `14` struggle, `15` noop.
    pub const BATTLE_ACTION_DIM: usize = 16;
    /// Dual-gimmick (`MegaAndTera` / `MegaAndZmove`) battle action space (adds `16..=19` for second gimmick).
    pub const DUAL_GIMMICK_BATTLE_ACTION_DIM: usize = 20;

    pub const ACT_MOVE_BASE: usize = 0;
    pub const ACT_GIMMICK_MOVE_BASE: usize = 4;
    pub const ACT_SWITCH_BASE: usize = 8;
    pub const ACT_STRUGGLE: usize = 14;
    pub const ACT_NOOP: usize = 15;
    pub const ACT_SECOND_GIMMICK_MOVE_BASE: usize = 16;

    const fn build_preview_lut() -> [[u8; 3]; PREVIEW_ACTION_DIM] {
        let mut lut = [[0u8; 3]; PREVIEW_ACTION_DIM];
        let mut k = 0usize;
        let mut l = 0u8;
        while l < 6 {
            let mut b1 = 0u8;
            while b1 < 6 {
                if b1 != l {
                    let mut b2 = 0u8;
                    while b2 < 6 {
                        if b2 != l && b2 != b1 {
                            lut[k] = [l, b1, b2];
                            k += 1;
                        }
                        b2 += 1;
                    }
                }
                b1 += 1;
            }
            l += 1;
        }
        lut
    }

    const fn build_order_lut() -> [[[u8; 6]; 6]; 6] {
        let mut rev = [[[u8::MAX; 6]; 6]; 6];
        let lut = build_preview_lut();
        let mut k = 0usize;
        while k < PREVIEW_ACTION_DIM {
            let [l, b1, b2] = lut[k];
            rev[l as usize][b1 as usize][b2 as usize] = k as u8;
            k += 1;
        }
        rev
    }

    const PREVIEW_LUT: [[u8; 3]; PREVIEW_ACTION_DIM] = build_preview_lut();
    const ORDER_LUT: [[[u8; 6]; 6]; 6] = build_order_lut();

    /// O(1) deterministic mapping: preview index `0..120` -> `[lead, back1, back2]`.
    #[inline]
    pub const fn preview_index_to_order(index: usize) -> Option<[u8; 3]> {
        if index < PREVIEW_ACTION_DIM {
            Some(PREVIEW_LUT[index])
        } else {
            None
        }
    }

    /// O(1) inverse mapping: `[lead, back1, back2]` -> preview index `0..120`.
    #[inline]
    pub fn order_to_preview_index(order: &[u8]) -> Option<usize> {
        if order.len() != 3 {
            return None;
        }
        let (l, b1, b2) = (order[0] as usize, order[1] as usize, order[2] as usize);
        if l >= 6 || b1 >= 6 || b2 >= 6 {
            return None;
        }
        let idx = ORDER_LUT[l][b1][b2];
        if idx == u8::MAX {
            None
        } else {
            Some(idx as usize)
        }
    }

    /// True if this preview index belongs to the canonical 60 unordered-back subset (`back1 < back2`).
    #[inline]
    pub const fn is_canonical_preview_60(index: usize) -> bool {
        match preview_index_to_order(index) {
            Some([_, b1, b2]) => b1 < b2,
            None => false,
        }
    }

    /// Decode `singles_63` preview index `0..120` into canonical `PkAIAction::TeamSelect`.
    pub fn decode_preview_action(index: usize) -> Option<PkAIAction> {
        let [a, b, c] = preview_index_to_order(index)?;
        Some(PkAIAction::TeamSelect {
            order: vec![
                MonId::new(a).ok()?,
                MonId::new(b).ok()?,
                MonId::new(c).ok()?,
            ],
        })
    }

    /// Decode battle index under a specific `GimmickRule` (collision-free even for `MegaAndTera`).
    pub fn decode_battle_action(index: usize, rule: GimmickRule) -> Option<PkAIAction> {
        let primary_gimmick = match rule {
            GimmickRule::TeraOnly => GimmickChoice::Tera,
            GimmickRule::DynamaxOnly => GimmickChoice::Dynamax,
            GimmickRule::ZmoveOnly => GimmickChoice::Zmove,
            GimmickRule::None => GimmickChoice::None,
            GimmickRule::MegaOnly
            | GimmickRule::MegaAndZmove
            | GimmickRule::MegaAndTera
            | GimmickRule::All => GimmickChoice::Mega,
        };
        let secondary_gimmick = match rule {
            GimmickRule::MegaAndTera | GimmickRule::All => Some(GimmickChoice::Tera),
            GimmickRule::MegaAndZmove => Some(GimmickChoice::Zmove),
            _ => None,
        };

        match index {
            0..=3 => Some(PkAIAction::Move {
                slot: Slot::A,
                move_slot: MoveSlot::new(index as u8).ok()?,
                gimmick: GimmickChoice::None,
                target: TargetSlot::None,
            }),
            4..=7 => {
                if primary_gimmick == GimmickChoice::None {
                    return None;
                }
                Some(PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new((index - ACT_GIMMICK_MOVE_BASE) as u8).ok()?,
                    gimmick: primary_gimmick,
                    target: TargetSlot::None,
                })
            }
            8..=13 => Some(PkAIAction::Switch {
                slot: Slot::A,
                to_mon: MonId::new((index - ACT_SWITCH_BASE) as u8).ok()?,
            }),
            ACT_STRUGGLE => Some(PkAIAction::Struggle { slot: Slot::A }),
            ACT_NOOP => Some(PkAIAction::Noop),
            16..=19 => {
                let g = secondary_gimmick?;
                Some(PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new((index - ACT_SECOND_GIMMICK_MOVE_BASE) as u8).ok()?,
                    gimmick: g,
                    target: TargetSlot::None,
                })
            }
            _ => None,
        }
    }

    /// Encode canonical `PkAIAction` into quantized `singles_63` index (collision-free under `MegaAndTera`).
    pub fn encode_battle_action(action: &PkAIAction, rule: GimmickRule) -> Option<usize> {
        match action {
            PkAIAction::Move {
                slot,
                move_slot,
                gimmick,
                ..
            } if *slot == Slot::A => {
                let ms = move_slot.as_usize();
                match gimmick {
                    GimmickChoice::None => Some(ACT_MOVE_BASE + ms),
                    GimmickChoice::Mega if rule.allows_mega() => Some(ACT_GIMMICK_MOVE_BASE + ms),
                    GimmickChoice::Tera => match rule {
                        GimmickRule::TeraOnly => Some(ACT_GIMMICK_MOVE_BASE + ms),
                        GimmickRule::MegaAndTera | GimmickRule::All => {
                            Some(ACT_SECOND_GIMMICK_MOVE_BASE + ms)
                        }
                        _ => None,
                    },
                    GimmickChoice::Dynamax if rule == GimmickRule::DynamaxOnly => {
                        Some(ACT_GIMMICK_MOVE_BASE + ms)
                    }
                    GimmickChoice::Zmove => match rule {
                        GimmickRule::ZmoveOnly => Some(ACT_GIMMICK_MOVE_BASE + ms),
                        GimmickRule::MegaAndZmove => Some(ACT_SECOND_GIMMICK_MOVE_BASE + ms),
                        _ => None,
                    },
                    _ => None,
                }
            }
            PkAIAction::Switch { slot, to_mon } if *slot == Slot::A => {
                Some(ACT_SWITCH_BASE + to_mon.as_usize())
            }
            PkAIAction::Struggle { slot } if *slot == Slot::A => Some(ACT_STRUGGLE),
            PkAIAction::Noop => Some(ACT_NOOP),
            _ => None,
        }
    }
}

/// O(1) lookup-table Team Preview codecs for 6-choose-4 Doubles (VGC / Champions Doubles).
pub mod doubles_64 {
    use crate::event::PkAIAction;
    use crate::types::MonId;

    /// Total ordered 4-permutations `P(6, 4) = 360`.
    pub const PREVIEW_ACTION_DIM: usize = 360;
    /// Canonical unordered-leads × unordered-backs subset `C(6, 2) * C(4, 2) = 90`.
    pub const CANONICAL_PREVIEW_DIM: usize = 90;

    const fn build_preview_lut() -> [[u8; 4]; PREVIEW_ACTION_DIM] {
        let mut lut = [[0u8; 4]; PREVIEW_ACTION_DIM];
        let mut k = 0usize;
        let mut l0 = 0u8;
        while l0 < 6 {
            let mut l1 = 0u8;
            while l1 < 6 {
                if l1 != l0 {
                    let mut b0 = 0u8;
                    while b0 < 6 {
                        if b0 != l0 && b0 != l1 {
                            let mut b1 = 0u8;
                            while b1 < 6 {
                                if b1 != l0 && b1 != l1 && b1 != b0 {
                                    lut[k] = [l0, l1, b0, b1];
                                    k += 1;
                                }
                                b1 += 1;
                            }
                        }
                        b0 += 1;
                    }
                }
                l1 += 1;
            }
            l0 += 1;
        }
        lut
    }

    const PREVIEW_LUT: [[u8; 4]; PREVIEW_ACTION_DIM] = build_preview_lut();

    #[inline]
    pub const fn preview_index_to_order(index: usize) -> Option<[u8; 4]> {
        if index < PREVIEW_ACTION_DIM {
            Some(PREVIEW_LUT[index])
        } else {
            None
        }
    }

    pub fn order_to_preview_index(order: &[u8]) -> Option<usize> {
        if order.len() != 4 {
            return None;
        }
        let target = [order[0], order[1], order[2], order[3]];
        PREVIEW_LUT.iter().position(|&ord| ord == target)
    }

    /// True if `lead0 < lead1` and `back0 < back1` (90 canonical 6-choose-4 selections).
    #[inline]
    pub const fn is_canonical_preview_90(index: usize) -> bool {
        match preview_index_to_order(index) {
            Some([l0, l1, b0, b1]) => l0 < l1 && b0 < b1,
            None => false,
        }
    }

    pub fn decode_preview_action(index: usize) -> Option<PkAIAction> {
        let [a, b, c, d] = preview_index_to_order(index)?;
        Some(PkAIAction::TeamSelect {
            order: vec![
                MonId::new(a).ok()?,
                MonId::new(b).ok()?,
                MonId::new(c).ok()?,
                MonId::new(d).ok()?,
            ],
        })
    }
}

/// Translate any `PkAIAction` (Singles, Doubles `Joint`, Mega, Tera, Dynamax, Z-Move, Revive)
/// into Pokémon Showdown choice syntax.
pub fn pkai_to_showdown_choice(action: &PkAIAction, party_order: &[MonId]) -> Result<String> {
    match action {
        PkAIAction::TeamSelect { order } => {
            let digits: String = order.iter().map(|m| (m.as_u8() + 1).to_string()).collect();
            Ok(format!("team {digits}"))
        }
        PkAIAction::Move {
            move_slot,
            gimmick,
            target,
            ..
        } => {
            let mut s = format!("move {}", move_slot.as_u8() + 1);
            match target {
                TargetSlot::None => {}
                TargetSlot::Opp0 => s.push_str(" +1"),
                TargetSlot::Opp1 => s.push_str(" +2"),
                TargetSlot::Ally0 => s.push_str(" -1"),
                TargetSlot::Ally1 => s.push_str(" -2"),
            }
            match gimmick {
                GimmickChoice::None => {}
                GimmickChoice::Mega => s.push_str(" mega"),
                GimmickChoice::Tera => s.push_str(" terastallize"),
                GimmickChoice::Dynamax => s.push_str(" dynamax"),
                GimmickChoice::Zmove => s.push_str(" zmove"),
            }
            Ok(s)
        }
        PkAIAction::Switch { to_mon, .. } | PkAIAction::Revive { to_mon, .. } => {
            let pos = party_order
                .iter()
                .position(|&m| m == *to_mon)
                .ok_or_else(|| {
                    PkAIError::InvalidAction(format!(
                        "mon_id {} not in active party {party_order:?}",
                        to_mon.as_u8()
                    ))
                })?;
            Ok(format!("switch {}", pos + 1))
        }
        PkAIAction::Struggle { .. } => Ok("move 1".to_string()),
        PkAIAction::Noop => Ok("pass".to_string()),
        PkAIAction::Joint { slot_actions } => {
            let parts: Result<Vec<String>> = slot_actions
                .iter()
                .map(|a| pkai_to_showdown_choice(a, party_order))
                .collect();
            Ok(parts?.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ruleset::GimmickRule;
    use crate::types::{MoveSlot, Slot};

    #[test]
    fn singles_63_preview_bijection_and_canonical_60() {
        let mut canonical = 0usize;
        for idx in 0..singles_63::PREVIEW_ACTION_DIM {
            let order = singles_63::preview_index_to_order(idx).unwrap();
            assert_eq!(singles_63::order_to_preview_index(&order), Some(idx));
            if singles_63::is_canonical_preview_60(idx) {
                canonical += 1;
            }
        }
        assert_eq!(canonical, 60);
    }

    #[test]
    fn doubles_64_preview_bijection_and_canonical_90() {
        let mut canonical = 0usize;
        for idx in 0..doubles_64::PREVIEW_ACTION_DIM {
            let order = doubles_64::preview_index_to_order(idx).unwrap();
            assert_eq!(doubles_64::order_to_preview_index(&order), Some(idx));
            if doubles_64::is_canonical_preview_90(idx) {
                canonical += 1;
            }
        }
        assert_eq!(canonical, doubles_64::CANONICAL_PREVIEW_DIM);
    }

    #[test]
    fn singles_63_dual_gimmick_mega_and_tera_have_distinct_indices() {
        let rule = GimmickRule::MegaAndTera;
        let mega = PkAIAction::Move {
            slot: Slot::A,
            move_slot: MoveSlot::new(1).unwrap(),
            gimmick: GimmickChoice::Mega,
            target: TargetSlot::None,
        };
        let tera = PkAIAction::Move {
            slot: Slot::A,
            move_slot: MoveSlot::new(1).unwrap(),
            gimmick: GimmickChoice::Tera,
            target: TargetSlot::None,
        };
        let i_mega = singles_63::encode_battle_action(&mega, rule).unwrap();
        let i_tera = singles_63::encode_battle_action(&tera, rule).unwrap();
        assert_ne!(i_mega, i_tera);
        assert_eq!(singles_63::decode_battle_action(i_mega, rule), Some(mega));
        assert_eq!(singles_63::decode_battle_action(i_tera, rule), Some(tera));
    }

    #[test]
    fn doubles_and_tera_showdown_formatting() {
        let party: Vec<MonId> = (0..4).map(|i| MonId::new(i).unwrap()).collect();
        let act = PkAIAction::Joint {
            slot_actions: vec![
                PkAIAction::Move {
                    slot: Slot::A,
                    move_slot: MoveSlot::new(2).unwrap(),
                    gimmick: GimmickChoice::Tera,
                    target: TargetSlot::Opp1,
                },
                PkAIAction::Switch {
                    slot: Slot::B,
                    to_mon: MonId::new(3).unwrap(),
                },
            ],
        };
        assert_eq!(
            pkai_to_showdown_choice(&act, &party).unwrap(),
            "move 3 +2 terastallize, switch 4"
        );
    }
}
