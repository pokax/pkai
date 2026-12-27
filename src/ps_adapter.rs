//! Native Rust Pokémon Showdown Protocol <-> `PkAI v3.0` bidirectional translator.
//!
//! Supports Singles (`active_slots = 1`) and Doubles (`active_slots = 2`, `p1a`/`p1b`/`p2a`/`p2b`),
//! Champions Mega / Mega-Z, SV Terastallization, SwSh Dynamax, Gen 7 Z-Moves, VGC Open Team
//! Sheets (`|showteam|`), Illusion `|replace|`, `|swap|`, multi-target spread moves, per-move
//! Doubles target legality, Revival Blessing (`Revive`), Transform (`MoveSetChange`), parameterized
//! volatiles (`Disable`/`Encore`/`Protosynthesis`/`Commander`), and strict CTS/OTS isolation.

use std::collections::HashMap;

use crate::codec::{pkai_to_showdown_choice, singles_63};
use crate::error::{PkAIError, Result};
use crate::event::{
    GimmickChoice, ItemState, Phase, PkAIAction, PkAIEvent, PreviewMon, SlotRequest, TargetRef,
    Viewer, PKAI_VERSION,
};
use crate::ruleset::{FormatShape, RulesetSpec};
use crate::types::{
    target_mask, to_id, BoostStage, EndReason, Gender, MajorStatus, MonId, MoveSlot, PokeType,
    Side, Slot, StatStage, Terrain, Weather,
};

fn parse_hp_status(raw: &str) -> (u16, u16, Option<MajorStatus>) {
    let raw = raw.trim();
    if raw.starts_with("0 fnt") || raw == "0" {
        return (0, 100, None);
    }
    let mut parts = raw.split_whitespace();
    let hp_part = parts.next().unwrap_or("0/100");
    let status = parts
        .next()
        .and_then(|s| MajorStatus::parse_opt(s).ok().flatten());
    if let Some((n_s, d_s)) = hp_part.split_once('/') {
        let n = n_s
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse::<u16>()
            .unwrap_or(0);
        // Showdown Champions/Gen 5+ appends health-bar color hints (`g`/`y`/`r`, e.g. `50/100g`)
        let d = d_s
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse::<u16>()
            .unwrap_or(100);
        (n, d, status)
    } else {
        let n = hp_part
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse::<u16>()
            .unwrap_or(0);
        (n, 100, status)
    }
}

/// Extract `(species_id, base_species_id, level, gender)` from Showdown details
/// (e.g. `"Charizard-Mega-X, L50, M"` -> `("charizardmegax", "charizard", 50, Male)`).
fn parse_details(details: &str) -> (String, String, u8, Gender) {
    let mut iter = details.split(',').map(str::trim);
    let raw_sp = iter.next().unwrap_or("");
    let species = to_id(raw_sp);
    let base_species = to_id(raw_sp.split('-').next().unwrap_or(raw_sp));
    let mut level = 50u8;
    let mut gender = Gender::Genderless;
    for p in iter {
        if let Some(rest) = p.strip_prefix('L') {
            if let Ok(lv) = rest.parse::<u8>() {
                level = lv;
            }
        } else if p == "M" {
            gender = Gender::Male;
        } else if p == "F" {
            gender = Gender::Female;
        }
    }
    (species, base_species, level, gender)
}

/// Parse Showdown ident `"p1a: Charizard"` / `"p2b: Heatran"` / `"p1: Blastoise"` -> `Some((side, slot, norm_ident))`.
fn parse_ident(ident: &str) -> Option<(Side, Slot, String)> {
    let trimmed = ident.trim();
    let side = if trimmed.starts_with("p1") {
        Side::P1
    } else if trimmed.starts_with("p2") {
        Side::P2
    } else {
        return None;
    };
    let slot = if trimmed.len() >= 3 && trimmed.as_bytes()[2] == b'b' {
        Slot::B
    } else {
        Slot::A
    };
    let norm = match trimmed.split_once(':') {
        Some((_, rest)) => format!("p{}:{}", side.as_u8() + 1, rest),
        None => trimmed.to_string(),
    };
    Some((side, slot, norm))
}

#[inline]
fn is_active_slot_ident(ident: &str) -> bool {
    let bytes = ident.trim().as_bytes();
    bytes.len() >= 3 && matches!(bytes[2], b'a' | b'b')
}

/// Strip Showdown `[from] `, `move: `, `ability: `, `item: ` wrappers into a clean normalized source.
fn clean_source(raw: &str) -> String {
    let s = raw.trim();
    let s = s.strip_prefix("[from] ").unwrap_or(s);
    let s = s
        .strip_prefix("move: ")
        .or_else(|| s.strip_prefix("ability: "))
        .or_else(|| s.strip_prefix("item: "))
        .unwrap_or(s);
    to_id(s)
}

fn is_partial_trap_move(mv_id: &str) -> bool {
    matches!(
        mv_id,
        "wrap"
            | "bind"
            | "firespin"
            | "whirlpool"
            | "sandtomb"
            | "infestation"
            | "magmastorm"
            | "snaptrap"
            | "thundercage"
            | "clamp"
    )
}

#[derive(Clone, Debug)]
struct PreviewMeta {
    mon_id: MonId,
    species: String,
    base_species: String,
    level: u8,
    gender: Gender,
}

#[derive(Clone, Debug, Default)]
struct OtsSheetEntry {
    species: String,
    base_species: String,
    ability: Option<String>,
    item: Option<String>,
    moves: Option<Vec<String>>,
    tera_type: Option<PokeType>,
    gigantamax: Option<bool>,
}

/// Parse Showdown packed OTS string from `|showteam|pX|<packed>` (sets separated by `]`).
fn parse_showteam_packed(packed: &str) -> Vec<OtsSheetEntry> {
    let mut entries = Vec::new();
    for raw_mon in packed.split(']') {
        let raw_mon = raw_mon.trim();
        if raw_mon.is_empty() {
            continue;
        }
        let fields: Vec<&str> = raw_mon.split('|').collect();
        let nick = fields.first().copied().unwrap_or("").trim();
        let sp_field = fields.get(1).copied().unwrap_or("").trim();
        let raw_sp = if sp_field.is_empty() { nick } else { sp_field };
        let species = to_id(raw_sp);
        if species.is_empty() {
            continue;
        }
        let base_species = to_id(raw_sp.split('-').next().unwrap_or(raw_sp));
        let item = fields.get(2).map(|s| to_id(s)).filter(|s| !s.is_empty());
        let ability = fields.get(3).map(|s| to_id(s)).filter(|s| !s.is_empty());
        let moves = fields.get(4).map(|s| {
            s.split(',')
                .map(to_id)
                .filter(|m| !m.is_empty())
                .collect::<Vec<_>>()
        });
        let moves = moves.filter(|v| !v.is_empty());
        // Packed field 11: `happiness,pokeball,hpType,gigantamax,dynamaxLevel,teraType`
        let mut tera_type = None;
        let mut gigantamax = None;
        if let Some(misc) = fields.get(11) {
            let sub: Vec<&str> = misc.split(',').collect();
            if sub.get(3).is_some_and(|s| s.eq_ignore_ascii_case("G")) {
                gigantamax = Some(true);
            }
            if let Some(tt) = sub.get(5).filter(|s| !s.trim().is_empty()) {
                tera_type = PokeType::from_showdown_id(tt).ok();
            }
        }
        entries.push(OtsSheetEntry {
            species,
            base_species,
            ability,
            item,
            moves,
            tera_type,
            gigantamax,
        });
    }
    entries
}

type SwitchSnapshot = (MonId, (u16, u16), Option<MajorStatus>);

/// Stateful Pokémon Showdown protocol -> viewer-isolated `PkAI v3.0` translator (Singles & Doubles).
#[derive(Clone, Debug)]
pub struct ShowdownAdapter {
    pub viewer_side: Side,
    pub viewer: Viewer,
    pub format_id: String,
    pub shape: FormatShape,
    pub open_team_sheets: bool,
    pub ruleset: RulesetSpec,
    pub turn: u16,
    started: bool,
    preview_emitted: bool,
    player_names: [String; 2],
    preview_meta: [Vec<PreviewMeta>; 2],
    ots_sheets: [Vec<OtsSheetEntry>; 2],
    ident_to_mon: HashMap<(Side, String), MonId>,
    pub own_party_order: Vec<MonId>,
    active_mon_id: [[Option<MonId>; 2]; 2],
    active_boosts: [[[BoostStage; 7]; 2]; 2],
    side_spikes: [u8; 2],
    side_tspikes: [u8; 2],
    last_hp: [[(u16, u16); 6]; 2],
    last_status: [[Option<MajorStatus>; 6]; 2],
    own_known_stats: [Option<[u16; 6]>; 6],
    own_move_pp: [[Option<(String, u8)>; 4]; 6],
    pending_crit: Option<(Side, Slot)>,
    pending_eff: Option<(Side, Slot, i8)>,
    active_ability: [[String; 2]; 2],
    item_consumed: [[bool; 6]; 2],
    /// Remaining Wish residuals indexed by `[side][slot]` (supports both Singles and Doubles!).
    wish_turns_rem: [[u8; 2]; 2],
    /// Per-slot flag when Showdown's latest active move list had length 1 (`struggle`/`recharge`/`lockedmove`).
    last_single_move_request: [bool; 2],
    /// Suppresses `RevealItem` on the next `|-heal|` after `[from] stealeat` (`Pluck`/`Bug Bite`).
    suppress_next_heal_item: bool,
    /// Own party slots whose ability is `Illusion` (for resolving disguised own `|switch|` via `|request|`).
    own_has_illusion: [bool; 6],
    /// Saved pre-switch `(mon_id, hp, status)` for the mon targeted by the last `|switch|` in `[side][slot]`,
    /// enabling exact HP/status restoration & transfer when `|replace|` breaks `Illusion`.
    pre_switch_snapshot: [[Option<SwitchSnapshot>; 2]; 2],
}

impl ShowdownAdapter {
    pub fn new(
        viewer_side: Side,
        format_id: impl Into<String>,
        open_team_sheets: bool,
        shape: FormatShape,
        ruleset: RulesetSpec,
    ) -> Result<Self> {
        shape.validate()?;
        Ok(Self {
            viewer_side,
            viewer: if viewer_side == Side::P1 {
                Viewer::P1
            } else {
                Viewer::P2
            },
            format_id: format_id.into(),
            shape,
            open_team_sheets,
            ruleset,
            turn: 0,
            started: false,
            preview_emitted: false,
            player_names: [String::new(), String::new()],
            preview_meta: [Vec::new(), Vec::new()],
            ots_sheets: [Vec::new(), Vec::new()],
            ident_to_mon: HashMap::new(),
            own_party_order: Vec::new(),
            active_mon_id: [[None; 2]; 2],
            active_boosts: [[[BoostStage::ZERO; 7]; 2]; 2],
            side_spikes: [0; 2],
            side_tspikes: [0; 2],
            last_hp: [[(100, 100); 6]; 2],
            last_status: [[None; 6]; 2],
            own_known_stats: [None; 6],
            own_move_pp: Default::default(),
            pending_crit: None,
            pending_eff: None,
            active_ability: Default::default(),
            item_consumed: [[false; 6]; 2],
            wish_turns_rem: [[0; 2]; 2],
            last_single_move_request: [false; 2],
            suppress_next_heal_item: false,
            own_has_illusion: [false; 6],
            pre_switch_snapshot: [[None; 2]; 2],
        })
    }

    /// Resolve a Pokémon's stable `MonId` without prefix-collision bugs (e.g. `Porygon` vs `Porygon2`
    /// or `Zoroark` vs `Zoroark-Hisui`).
    fn resolve_mon_id(
        &mut self,
        side: Side,
        ident: &str,
        species: &str,
        base_species: &str,
    ) -> MonId {
        let key = (side, ident.to_string());
        if let Some(&mid) = self.ident_to_mon.get(&key) {
            return mid;
        }
        let s = side.as_usize();
        let used: Vec<MonId> = self
            .ident_to_mon
            .iter()
            .filter_map(|((ks, _), &m)| if *ks == side { Some(m) } else { None })
            .collect();

        // 1. Exact species match against an unused Team Preview slot
        for pm in &self.preview_meta[s] {
            if !used.contains(&pm.mon_id) && pm.species == species {
                self.ident_to_mon.insert(key, pm.mon_id);
                return pm.mon_id;
            }
        }
        // 2. Base-species forme match (e.g. Charizard -> Charizard-Mega-X, Palafin -> Palafin-Hero)
        //    against an unused slot — never confuses Porygon with Porygon2!
        for pm in &self.preview_meta[s] {
            if !used.contains(&pm.mon_id)
                && !base_species.is_empty()
                && pm.base_species == base_species
            {
                self.ident_to_mon.insert(key, pm.mon_id);
                return pm.mon_id;
            }
        }
        // 3. Exact species fallback (already-bound slot)
        for pm in &self.preview_meta[s] {
            if pm.species == species {
                self.ident_to_mon.insert(key, pm.mon_id);
                return pm.mon_id;
            }
        }
        // 4. Base-species fallback
        for pm in &self.preview_meta[s] {
            if !base_species.is_empty() && pm.base_species == base_species {
                self.ident_to_mon.insert(key, pm.mon_id);
                return pm.mon_id;
            }
        }
        // 5. Dynamically allocate a new slot (e.g. no-TeamPreview formats like Random Battles)
        let next_idx = self.preview_meta[s].len().min(5) as u8;
        let mid = MonId::new(next_idx).expect("next_idx <= 5");
        if self.preview_meta[s].len() < 6 {
            self.preview_meta[s].push(PreviewMeta {
                mon_id: mid,
                species: species.to_string(),
                base_species: base_species.to_string(),
                level: self.ruleset.level_cap,
                gender: Gender::Genderless,
            });
        }
        self.ident_to_mon.insert(key, mid);
        mid
    }

    #[inline]
    fn active_mon(&self, side: Side, slot: Slot) -> Option<MonId> {
        self.active_mon_id[side.as_usize()][slot.as_usize()]
    }

    fn resolve_existing_or_active(&self, side: Side, slot: Slot, norm: &str) -> Option<MonId> {
        if let Some(&mid) = self.ident_to_mon.get(&(side, norm.to_string())) {
            return Some(mid);
        }
        self.active_mon(side, slot)
    }

    /// Resolve an ident string, preferring the currently active mon in `(side, slot)` when the
    /// Showdown ident carries an active slot marker (`p1a:`/`p2a:`/`p1b:`/`p2b:`), so hits and
    /// effects on an `Illusion`-disguised active Pokémon always target the real active `MonId`.
    fn resolve_ident_target(
        &self,
        raw_ident: &str,
        side: Side,
        slot: Slot,
        norm: &str,
    ) -> Option<MonId> {
        if is_active_slot_ident(raw_ident) {
            if let Some(mid) = self.active_mon(side, slot) {
                return Some(mid);
            }
        }
        self.resolve_existing_or_active(side, slot, norm)
    }

    /// Emit `RevealAbility` or `RevealItem` whenever Showdown tags a line with
    /// `[from] ability: <name>` or `[from] item: <name>` (taking `[of] <ident>` as owner if present).
    fn maybe_emit_from_source(
        &mut self,
        parts: &[&str],
        default_target: Option<(Side, Slot, MonId)>,
        allow_item: bool,
        out: &mut Vec<PkAIEvent>,
    ) {
        let mut of_target: Option<(Side, Slot, MonId)> = None;
        let mut from_ability: Option<String> = None;
        let mut from_item: Option<String> = None;
        for &p in parts.iter().skip(3) {
            if let Some(rest) = p.strip_prefix("[of] ") {
                if let Some((s, sl, norm)) = parse_ident(rest) {
                    if let Some(mid) = self.resolve_ident_target(rest, s, sl, &norm) {
                        of_target = Some((s, sl, mid));
                    }
                }
            } else if let Some(rest) = p.strip_prefix("[from] ability: ") {
                from_ability = Some(to_id(rest));
            } else if let Some(rest) = p.strip_prefix("[from] item: ") {
                from_item = Some(to_id(rest));
            }
        }
        let target = of_target.or(default_target);
        // Abilities where Showdown logs `[of] <other>` (the attacker/victim) while the ability
        // belongs to the primary subject (`default_target`):
        // - `|-heal|p1a: Orthworm|...|[from] ability: Earth Eater|[of] p2a: Espeon`
        // - `|-heal|p1a: Politoed|...|[from] ability: Water Absorb|[of] p2a: Attacker`
        // - `|-heal|p1a: Dedenne|...|[from] ability: Cheek Pouch|[of] p2a: Lopunny`
        // - `|-item|p2a: Delphox|Hard Stone|[from] ability: Magician|[of] p1a: Overqwil`
        // - `|-item|p2a: Weavile|Focus Sash|[from] ability: Pickpocket|[of] p1a: Victim`
        let ab_target = match from_ability.as_deref() {
            Some(
                "cheekpouch" | "magician" | "pickpocket" | "eartheater" | "waterabsorb"
                | "voltabsorb" | "dryskin",
            ) => default_target,
            _ => target,
        };
        if let (Some(ab), Some((s, sl, mid))) = (from_ability, ab_target) {
            if !ab.is_empty() {
                if self.active_mon(s, sl) == Some(mid) {
                    self.active_ability[s.as_usize()][sl.as_usize()] = ab.clone();
                }
                out.push(PkAIEvent::RevealAbility {
                    side: s,
                    slot: sl,
                    mon_id: mid,
                    ability: ab,
                });
            }
        }
        if allow_item {
            if let Some(it) = from_item {
                // `|-heal|p1a: X|...|[from] item: Shell Bell|[of] p2a: Y` belongs to healer (`default`), NOT `[of]`!
                let item_owner = if it == "shellbell" {
                    default_target
                } else {
                    target
                };
                if let Some((is, isl, imid)) = item_owner {
                    if !it.is_empty() && !self.item_consumed[is.as_usize()][imid.as_usize()] {
                        out.push(PkAIEvent::RevealItem {
                            side: is,
                            slot: isl,
                            mon_id: imid,
                            item: it,
                            state: ItemState::Held,
                        });
                    }
                }
            }
        }
    }

    /// Translate Showdown protocol lines (including inline `|request|` lines) + optional
    /// standalone `request_json` into viewer-isolated `PkAIEvent`s (`PkAI v3.0`).
    pub fn parse_protocol(
        &mut self,
        log_lines: &[String],
        request_json: Option<&str>,
    ) -> Result<Vec<PkAIEvent>> {
        let mut req_val: Option<serde_json::Value> = match request_json {
            Some(s) if !s.trim().is_empty() => {
                Some(serde_json::from_str(s).map_err(|e| PkAIError::Json {
                    context: "invalid Showdown request JSON".to_string(),
                    source: e,
                })?)
            }
            _ => None,
        };

        let mut out = Vec::with_capacity(log_lines.len() + 4);
        if !self.started {
            self.started = true;
            out.push(PkAIEvent::StartBattle {
                pkai_version: PKAI_VERSION.to_string(),
                format_id: self.format_id.clone(),
                game_type: self.shape.game_type(),
                shape: self.shape,
                open_team_sheets: self.open_team_sheets,
                ruleset: self.ruleset.clone(),
                viewer: self.viewer,
                seed: None,
            });
        }

        let mut last_move_id = String::new();
        let mut last_move_actor: Option<TargetRef> = None;
        let mut last_move_out_idx: Option<(usize, Side, Slot)> = None;
        let mut pending_slot_cond: Option<(Side, Slot, String)> = None;

        // Track last switch line index per viewer slot so own-side Illusion disguises can be
        // resolved directly against `req_val`'s true active Pokémon.
        let last_own_switch_idx = [0usize, 1usize].map(|sl_i| {
            let want_prefix = format!(
                "|switch|p{}{}:",
                self.viewer_side.as_u8() + 1,
                if sl_i == 0 { 'a' } else { 'b' }
            );
            let want_drag = format!(
                "|drag|p{}{}:",
                self.viewer_side.as_u8() + 1,
                if sl_i == 0 { 'a' } else { 'b' }
            );
            log_lines
                .iter()
                .enumerate()
                .rev()
                .find(|(_, l)| l.starts_with(&want_prefix) || l.starts_with(&want_drag))
                .map(|(i, _)| i)
        });

        for (line_idx, raw) in log_lines.iter().enumerate() {
            if !raw.starts_with('|') {
                continue;
            }
            // Handle inline `|request|{...}` lines directly (JSON may contain `|` characters!)
            if let Some(rest) = raw.strip_prefix("|request|") {
                let trimmed = rest.trim();
                if !trimmed.is_empty() {
                    let parsed: serde_json::Value =
                        serde_json::from_str(trimmed).map_err(|e| PkAIError::Json {
                            context: "invalid inline Showdown |request| JSON".to_string(),
                            source: e,
                        })?;
                    if !self.preview_emitted
                        && parsed
                            .get("teamPreview")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                    {
                        self.emit_preview(&mut out, Some(&parsed));
                    }
                    // If an explicit `request_json` argument wasn't supplied, translate inline requests too.
                    if request_json.is_none() {
                        let req_ev = self.translate_request(&parsed, &mut out);
                        out.push(req_ev);
                    } else {
                        req_val = Some(parsed);
                    }
                }
                continue;
            }
            // `|showteam|pX|<packed>` contains `|` inside the packed payload, so splitn(4, '|')!
            if let Some(rest) = raw.strip_prefix("|showteam|") {
                if let Some((player_str, packed)) = rest.split_once('|') {
                    let side_idx = if player_str.trim() == "p1" {
                        Some(0usize)
                    } else if player_str.trim() == "p2" {
                        Some(1usize)
                    } else {
                        None
                    };
                    if let Some(si) = side_idx {
                        self.ots_sheets[si] = parse_showteam_packed(packed);
                    }
                }
                continue;
            }

            let parts: Vec<&str> = raw.split('|').collect();
            let tag = parts.get(1).copied().unwrap_or("");

            // Flush delayed `Wish` / `Healing Wish` slot condition once we see a non-`-fail` tag
            if tag != "-fail" && tag != "-hint" && !tag.is_empty() {
                if let Some((ps, psl, pcond)) = pending_slot_cond.take() {
                    if pcond == "wish" {
                        self.wish_turns_rem[ps.as_usize()][psl.as_usize()] = 2;
                    }
                    out.push(PkAIEvent::SlotCondition {
                        side: ps,
                        slot: psl,
                        condition: pcond,
                        active: true,
                        source_mon: None,
                        duration: None,
                    });
                }
            }

            match tag {
                "player" if parts.len() >= 4 => {
                    let s = if parts[2] == "p1" {
                        Some(0usize)
                    } else if parts[2] == "p2" {
                        Some(1usize)
                    } else {
                        None
                    };
                    if let Some(si) = s {
                        let uname = parts[3].trim();
                        if !uname.is_empty() {
                            self.player_names[si] = uname.to_ascii_lowercase();
                        }
                    }
                }
                "poke" if parts.len() >= 4 => {
                    let side_idx = if parts[2] == "p1" {
                        0usize
                    } else if parts[2] == "p2" {
                        1usize
                    } else {
                        continue;
                    };
                    let (sp, base_sp, lv, gen) = parse_details(parts[3]);
                    let mid_idx = self.preview_meta[side_idx].len();
                    if mid_idx < 6 {
                        self.preview_meta[side_idx].push(PreviewMeta {
                            mon_id: MonId::new(mid_idx as u8).expect("mid_idx < 6"),
                            species: sp,
                            base_species: base_sp,
                            level: lv,
                            gender: gen,
                        });
                    }
                }
                "teampreview" if !self.preview_emitted => {
                    self.emit_preview(&mut out, req_val.as_ref());
                }
                "upkeep" => {
                    for (s_idx, side_rems) in self.wish_turns_rem.iter_mut().enumerate() {
                        let side = Side::new(s_idx as u8).expect("s_idx < 2");
                        for (sl_idx, rem) in side_rems
                            .iter_mut()
                            .enumerate()
                            .take(self.shape.active_slots as usize)
                        {
                            if *rem > 0 {
                                *rem -= 1;
                                if *rem == 0 {
                                    out.push(PkAIEvent::SlotCondition {
                                        side,
                                        slot: Slot::new(sl_idx as u8).expect("sl_idx < 2"),
                                        condition: "wish".to_string(),
                                        active: false,
                                        source_mon: None,
                                        duration: None,
                                    });
                                }
                            }
                        }
                    }
                }
                "turn" if parts.len() >= 3 => {
                    self.pending_crit = None;
                    self.pending_eff = None;
                    self.suppress_next_heal_item = false;
                    last_move_out_idx = None;
                    if let Ok(t) = parts[2].trim().parse::<u16>() {
                        self.turn = t;
                        out.push(PkAIEvent::Turn { turn: t });
                    }
                }
                "switch" | "drag" if parts.len() >= 5 => {
                    let Some((side, slot, norm)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    self.pending_crit = None;
                    self.pending_eff = None;
                    self.suppress_next_heal_item = false;
                    last_move_out_idx = None;
                    let (mut sp, base_sp, _, _) = parse_details(parts[3]);
                    let mut mid = self.resolve_mon_id(side, &norm, &sp, &base_sp);
                    let mut disguised_as: Option<MonId> = None;
                    let (hp_n, hp_d, st) = parse_hp_status(parts[4]);

                    // Resolve own-side Illusion disguise from `req_val`'s true active mon when
                    // this is the final switch for our own slot in this protocol chunk.
                    if side == self.viewer_side
                        && self.own_has_illusion.iter().any(|&x| x)
                        && last_own_switch_idx[slot.as_usize()] == Some(line_idx)
                    {
                        if let Some(mons) = req_val
                            .as_ref()
                            .and_then(|r| r.get("side"))
                            .and_then(|s| s.get("pokemon"))
                            .and_then(|p| p.as_array())
                        {
                            let mut active_slot_seen = 0usize;
                            for p in mons {
                                if p.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
                                    if active_slot_seen == slot.as_usize() {
                                        let (rsp, rbase, _, _) =
                                            parse_details(p["details"].as_str().unwrap_or(""));
                                        let rnorm = parse_ident(p["ident"].as_str().unwrap_or(""))
                                            .map(|(_, _, n)| n)
                                            .unwrap_or_default();
                                        let real_mid =
                                            self.resolve_mon_id(side, &rnorm, &rsp, &rbase);
                                        if real_mid != mid
                                            && self.own_has_illusion[real_mid.as_usize()]
                                        {
                                            disguised_as = Some(mid);
                                            mid = real_mid;
                                            sp = rsp;
                                        }
                                        break;
                                    }
                                    active_slot_seen += 1;
                                }
                            }
                        }
                    }

                    // Snapshot target slot's pre-switch HP/status in case it is an Illusion disguise
                    // that will later be undone by `|replace|`.
                    let prev_hp = self.last_hp[side.as_usize()][mid.as_usize()];
                    let prev_st = self.last_status[side.as_usize()][mid.as_usize()];
                    self.pre_switch_snapshot[side.as_usize()][slot.as_usize()] =
                        Some((mid, prev_hp, prev_st));

                    self.active_mon_id[side.as_usize()][slot.as_usize()] = Some(mid);
                    self.active_boosts[side.as_usize()][slot.as_usize()] = [BoostStage::ZERO; 7];
                    self.active_ability[side.as_usize()][slot.as_usize()].clear();
                    self.last_hp[side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                    self.last_status[side.as_usize()][mid.as_usize()] = st;
                    let from_shed_tail = parts.iter().skip(5).any(|&p| p == "[from] Shed Tail");
                    out.push(PkAIEvent::Switch {
                        side,
                        slot,
                        mon_id: mid,
                        disguised_as,
                        species: sp,
                        hp_num: hp_n,
                        hp_den: hp_d,
                        status: st,
                        reason: if tag == "drag" {
                            "drag".to_string()
                        } else if self.turn == 0 {
                            "lead".to_string()
                        } else {
                            "switch".to_string()
                        },
                    });
                    if from_shed_tail {
                        out.push(PkAIEvent::Volatile {
                            side,
                            slot,
                            mon_id: mid,
                            volatile: "substitute".to_string(),
                            active: true,
                            detail: None,
                            duration: None,
                            sub_hp: None,
                        });
                    }
                }
                "replace" if parts.len() >= 4 => {
                    let Some((side, slot, norm)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let (sp, base_sp, _, _) = parse_details(parts[3]);
                    let mid = self.resolve_mon_id(side, &norm, &sp, &base_sp);
                    let fake_active = self.active_mon(side, slot);
                    // Showdown's `|replace|ident|details` omits HP: transfer the active slot's
                    // current HP/status to the real mon and restore the disguise mon's snapshot.
                    let (hp_n, hp_d, st) = if let Some(hp_str) = parts.get(4) {
                        parse_hp_status(hp_str)
                    } else if let Some(fmid) = fake_active {
                        let cur_hp = self.last_hp[side.as_usize()][fmid.as_usize()];
                        let cur_st = self.last_status[side.as_usize()][fmid.as_usize()];
                        if fmid != mid {
                            if let Some((snap_mid, snap_hp, snap_st)) =
                                self.pre_switch_snapshot[side.as_usize()][slot.as_usize()].take()
                            {
                                if snap_mid == fmid {
                                    self.last_hp[side.as_usize()][fmid.as_usize()] = snap_hp;
                                    self.last_status[side.as_usize()][fmid.as_usize()] = snap_st;
                                }
                            }
                        }
                        (cur_hp.0, cur_hp.1, cur_st)
                    } else {
                        let cur_hp = self.last_hp[side.as_usize()][mid.as_usize()];
                        let cur_st = self.last_status[side.as_usize()][mid.as_usize()];
                        (cur_hp.0, cur_hp.1, cur_st)
                    };
                    self.active_mon_id[side.as_usize()][slot.as_usize()] = Some(mid);
                    self.last_hp[side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                    self.last_status[side.as_usize()][mid.as_usize()] = st;
                    out.push(PkAIEvent::Replace {
                        side,
                        slot,
                        true_mon_id: mid,
                        species: sp,
                        hp_num: hp_n,
                        hp_den: hp_d,
                        status: st,
                    });
                }
                "swap" if parts.len() >= 4 => {
                    let Some((side, slot_a, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let slot_b_raw = parts[3]
                        .trim()
                        .parse::<u8>()
                        .unwrap_or(slot_a.other().as_u8())
                        .min(1);
                    let slot_b = Slot::new(slot_b_raw).expect("slot_b <= 1");
                    if slot_a != slot_b {
                        self.active_mon_id[side.as_usize()]
                            .swap(slot_a.as_usize(), slot_b.as_usize());
                        self.active_boosts[side.as_usize()]
                            .swap(slot_a.as_usize(), slot_b.as_usize());
                        self.active_ability[side.as_usize()]
                            .swap(slot_a.as_usize(), slot_b.as_usize());
                        out.push(PkAIEvent::SwapPositions {
                            side,
                            slot_a,
                            slot_b,
                        });
                    }
                }
                "-mega" if parts.len() >= 5 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let base = to_id(parts[3]);
                    let item = to_id(parts[4]);
                    let prev_dc_sp = match out.last() {
                        Some(PkAIEvent::FormeChange {
                            side: fs,
                            mon_id: fm,
                            new_species,
                            ..
                        }) if *fs == side && *fm == mid => Some(new_species.clone()),
                        _ => None,
                    };
                    let new_sp = if let Some(sp) = prev_dc_sp {
                        out.pop();
                        sp
                    } else if item.ends_with("itex") {
                        format!("{base}megax")
                    } else if item.ends_with("itey") {
                        format!("{base}megay")
                    } else if item.ends_with("itez") {
                        format!("{base}megaz")
                    } else {
                        format!("{base}mega")
                    };
                    out.push(PkAIEvent::Mega {
                        side,
                        slot,
                        mon_id: mid,
                        new_species: new_sp,
                        item,
                    });
                }
                "-terastallize" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    if let Ok(tera_type) = PokeType::from_showdown_id(parts[3]) {
                        out.push(PkAIEvent::Terastallize {
                            side,
                            slot,
                            mon_id: mid,
                            tera_type,
                        });
                    }
                }
                "detailschange" | "-formechange" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let (sp, _, _, _) = parse_details(parts[3]);
                    let is_mega_dup = out.last().is_some_and(|ev| {
                        matches!(
                            ev,
                            PkAIEvent::Mega { side: ms, mon_id: mm, new_species, .. }
                            if *ms == side && *mm == mid && *new_species == sp
                        )
                    });
                    if !is_mega_dup {
                        out.push(PkAIEvent::FormeChange {
                            side,
                            slot,
                            mon_id: mid,
                            new_species: sp,
                            permanent: tag == "detailschange",
                        });
                    }
                }
                "-transform" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), false, &mut out);
                    if let Some((ts, tsl, _)) = parse_ident(parts[3]) {
                        // Copy target's boosts as Showdown Transform copies stat stages without `-copyboost`
                        let copied = self.active_boosts[ts.as_usize()][tsl.as_usize()];
                        self.active_boosts[side.as_usize()][slot.as_usize()] = copied;
                        out.push(PkAIEvent::SetBoosts {
                            side,
                            slot,
                            mon_id: mid,
                            boosts: copied,
                            source: "transform".to_string(),
                        });
                        if let Some(tmid) = self.active_mon(ts, tsl) {
                            if let Some(sp) = self.preview_meta[ts.as_usize()]
                                .iter()
                                .find(|p| p.mon_id == tmid)
                                .map(|p| p.species.clone())
                            {
                                out.push(PkAIEvent::FormeChange {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    new_species: sp,
                                    permanent: false,
                                });
                            }
                        }
                    }
                }
                "move" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.pending_crit = None;
                    self.pending_eff = None;
                    self.suppress_next_heal_item = false;
                    let mv_id = to_id(parts[3]);
                    last_move_id = mv_id.clone();
                    last_move_actor = Some(TargetRef { side, slot });
                    let mut targets = Vec::new();
                    let mut spread = false;
                    let mut failed = false;
                    let mut from_tag: Option<&str> = None;
                    if let Some(t_str) = parts.get(4) {
                        if let Some((ts, tsl, _)) = parse_ident(t_str) {
                            targets.push(TargetRef {
                                side: ts,
                                slot: tsl,
                            });
                        }
                    }
                    for &extra in parts.iter().skip(5) {
                        if let Some(rest) = extra.strip_prefix("[spread]") {
                            spread = true;
                            targets.clear();
                            for item in rest.split(',') {
                                if let Some((ts, tsl, _)) = parse_ident(item) {
                                    targets.push(TargetRef {
                                        side: ts,
                                        slot: tsl,
                                    });
                                }
                            }
                        } else if extra == "[still]" {
                            failed = true;
                        } else if let Some(rest) = extra.strip_prefix("[from] ") {
                            from_tag = Some(rest.trim());
                        }
                    }
                    // Reflected moves (`[from] ability: Magic Bounce` / `[from] ability: Dancer`):
                    // reveal the bouncer's ability without polluting its tracked moveset or PP!
                    if let Some(ft) = from_tag {
                        if let Some(ab_raw) = ft.strip_prefix("ability: ") {
                            let ab_id = to_id(ab_raw);
                            if !ab_id.is_empty() {
                                self.active_ability[side.as_usize()][slot.as_usize()] =
                                    ab_id.clone();
                                out.push(PkAIEvent::RevealAbility {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    ability: ab_id,
                                });
                            }
                            continue;
                        }
                    }
                    // A chained Round is a reordered, independently chosen move.
                    // Sleep Talk or Copycat calling Round still costs no Round PP.
                    let is_free_pp = from_tag.is_some_and(|ft| {
                        ft == "lockedmove"
                            || ft == "Pursuit"
                            || ft.strip_prefix("move: ").is_some_and(|source| {
                                mv_id != "round" || !source.eq_ignore_ascii_case("round")
                            })
                    });
                    let opp_side = side.opponent();
                    let is_must_pressure = matches!(
                        mv_id.as_str(),
                        "spikes" | "stealthrock" | "toxicspikes" | "imprison" | "snatch"
                    );
                    let pressure_hits: u8 = if is_must_pressure {
                        self.active_mon_id[opp_side.as_usize()]
                            .iter()
                            .enumerate()
                            .filter(|&(sl, mid)| {
                                mid.is_some()
                                    && self.active_ability[opp_side.as_usize()][sl] == "pressure"
                            })
                            .count() as u8
                    } else {
                        targets
                            .iter()
                            .filter(|t| {
                                t.side == opp_side
                                    && self.active_ability[opp_side.as_usize()][t.slot.as_usize()]
                                        == "pressure"
                            })
                            .count() as u8
                    };
                    let dec = 1u8.saturating_add(pressure_hits);
                    // Track own PP decrement matching Pressure across ALL targeted opposing slots!
                    if !is_free_pp && side == self.viewer_side {
                        for (m, pp) in self.own_move_pp[mid.as_usize()].iter_mut().flatten() {
                            if *m == mv_id {
                                *pp = pp.saturating_sub(dec);
                                break;
                            }
                        }
                    }
                    let mv_idx = out.len();
                    out.push(PkAIEvent::Move {
                        side,
                        slot,
                        mon_id: mid,
                        move_id: mv_id.clone(),
                        targets,
                        spread,
                        failed,
                    });
                    if is_free_pp {
                        // Compensate for the 1+pressure PP deduction `Tracker::feed(Move)` applies
                        // on `[from] lockedmove` / `Sleep Talk` / `Copycat` continuations.
                        out.push(PkAIEvent::PpChange {
                            side,
                            slot,
                            mon_id: mid,
                            move_id: mv_id.clone(),
                            delta: dec as i8,
                        });
                    }
                    last_move_out_idx = Some((mv_idx, side, slot));
                    if !failed && (mv_id == "wish" || mv_id == "healingwish") {
                        pending_slot_cond = Some((side, slot, mv_id));
                    }
                }
                "-fail" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    if let Some((idx, ms, msl)) = last_move_out_idx {
                        if ms == side && msl == slot {
                            if let Some(PkAIEvent::Move { failed, .. }) = out.get_mut(idx) {
                                *failed = true;
                            }
                        }
                    }
                    if pending_slot_cond
                        .as_ref()
                        .is_some_and(|(ps, psl, _)| *ps == side && *psl == slot)
                    {
                        pending_slot_cond = None;
                    }
                    if let Some(mid) = self.active_mon(side, slot) {
                        self.maybe_emit_from_source(
                            &parts,
                            Some((side, slot, mid)),
                            true,
                            &mut out,
                        );
                    }
                }
                "-crit" if parts.len() >= 3 => {
                    if let Some((side, slot, _)) = parse_ident(parts[2]) {
                        self.pending_crit = Some((side, slot));
                    }
                }
                "-supereffective" if parts.len() >= 3 => {
                    if let Some((side, slot, _)) = parse_ident(parts[2]) {
                        let mag = parts
                            .get(3)
                            .and_then(|s| s.trim().parse::<i8>().ok())
                            .unwrap_or(1)
                            .clamp(1, 2);
                        self.pending_eff = Some((side, slot, mag));
                    }
                }
                "-resisted" if parts.len() >= 3 => {
                    if let Some((side, slot, _)) = parse_ident(parts[2]) {
                        let mag = parts
                            .get(3)
                            .and_then(|s| s.trim().parse::<i8>().ok())
                            .unwrap_or(1)
                            .clamp(1, 2);
                        self.pending_eff = Some((side, slot, -mag));
                    }
                }
                "-miss" if parts.len() >= 4 => {
                    let (Some((side, slot, _)), Some((ts, tsl, _))) =
                        (parse_ident(parts[2]), parse_ident(parts[3]))
                    else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    out.push(PkAIEvent::Miss {
                        side,
                        slot,
                        mon_id: mid,
                        target_side: ts,
                        target_slot: tsl,
                        move_id: last_move_id.clone(),
                    });
                }
                "-immune" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    let reason = parts
                        .get(3)
                        .map(|s| clean_source(s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "type".to_string());
                    out.push(PkAIEvent::Immune {
                        side,
                        slot,
                        mon_id: mid,
                        reason,
                        move_id: if last_move_id.is_empty() {
                            None
                        } else {
                            Some(last_move_id.clone())
                        },
                        attacker: last_move_actor,
                    });
                }
                "-activate" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let raw_eff = parts[3].trim();
                    let eff = clean_source(raw_eff);
                    if let Some(item_raw) = raw_eff.strip_prefix("item: ") {
                        let it_id = to_id(item_raw);
                        let consumed = parts.iter().skip(4).any(|&p| p == "[consumed]");
                        // When `Fling` throws a Berry at the opponent OR `Bug Bite` / `Pluck` steals
                        // and eats the opponent's Berry (`|-activate|...|item: Leppa Berry|...|[consumed]`),
                        // do NOT mark the consumer's OWN held item as consumed or revealed!
                        let is_external_item = (last_move_id == "fling"
                            && last_move_actor.is_some_and(|a| a.side != side || a.slot != slot))
                            || last_move_id == "bugbite"
                            || last_move_id == "pluck";
                        if !is_external_item {
                            if consumed {
                                self.item_consumed[side.as_usize()][mid.as_usize()] = true;
                            }
                            if consumed || !self.item_consumed[side.as_usize()][mid.as_usize()] {
                                out.push(PkAIEvent::RevealItem {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    item: it_id.clone(),
                                    state: if consumed {
                                        ItemState::Consumed
                                    } else {
                                        ItemState::Held
                                    },
                                });
                            }
                        }
                        if it_id == "leppaberry" {
                            if let Some(mv_name) = parts.get(4) {
                                let mv_id = to_id(mv_name);
                                if !mv_id.is_empty() && !mv_name.starts_with('[') {
                                    let add = if self.active_ability[side.as_usize()]
                                        [slot.as_usize()]
                                        == "ripen"
                                    {
                                        20i8
                                    } else {
                                        10i8
                                    };
                                    if side == self.viewer_side {
                                        for (m, pp) in
                                            self.own_move_pp[mid.as_usize()].iter_mut().flatten()
                                        {
                                            if *m == mv_id {
                                                *pp = pp.saturating_add(add as u8);
                                                break;
                                            }
                                        }
                                    }
                                    out.push(PkAIEvent::PpChange {
                                        side,
                                        slot,
                                        mon_id: mid,
                                        move_id: mv_id,
                                        delta: add,
                                    });
                                }
                            }
                        }
                    } else if let Some(ab_raw) = raw_eff.strip_prefix("ability: ") {
                        let ab_id = to_id(ab_raw);
                        if !ab_id.is_empty() {
                            self.active_ability[side.as_usize()][slot.as_usize()] = ab_id.clone();
                            out.push(PkAIEvent::RevealAbility {
                                side,
                                slot,
                                mon_id: mid,
                                ability: ab_id.clone(),
                            });
                            // `|-activate|p2a: Cofagrigus|ability: Mummy|p1a: Gardevoir|[ability] Synchronize`
                            // (and `Lingering Aroma`) also overwrites the attacker's ability!
                            if (ab_id == "mummy" || ab_id == "lingeringaroma") && parts.len() >= 5 {
                                if let Some((ts, tsl, tnorm)) = parse_ident(parts[4]) {
                                    if let Some(tmid) =
                                        self.resolve_ident_target(parts[4], ts, tsl, &tnorm)
                                    {
                                        let old_ab = parts
                                            .iter()
                                            .skip(5)
                                            .find_map(|&p| p.strip_prefix("[ability] ").map(to_id));
                                        self.active_ability[ts.as_usize()][tsl.as_usize()] =
                                            ab_id.clone();
                                        out.push(PkAIEvent::AbilityChange {
                                            side: ts,
                                            slot: tsl,
                                            mon_id: tmid,
                                            ability: ab_id,
                                            old_ability: old_ab,
                                        });
                                    }
                                }
                            }
                        }
                    } else if eff == "skillswap" {
                        // `|-activate|p1a: User|Skill Swap|GainedAb|GivenAb|[of] p2a: Target`
                        if let (Some(ab_user_raw), Some(ab_target_raw)) =
                            (parts.get(4), parts.get(5))
                        {
                            let ab_user = to_id(ab_user_raw);
                            let ab_target = to_id(ab_target_raw);
                            if !ab_user.is_empty() && !ab_target.is_empty() {
                                self.active_ability[side.as_usize()][slot.as_usize()] =
                                    ab_user.clone();
                                out.push(PkAIEvent::AbilityChange {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    ability: ab_user.clone(),
                                    old_ability: Some(ab_target.clone()),
                                });
                                for &p in parts.iter().skip(6) {
                                    if let Some(rest) = p.strip_prefix("[of] ") {
                                        if let Some((os, osl, norm)) = parse_ident(rest) {
                                            if let Some(omid) =
                                                self.resolve_ident_target(rest, os, osl, &norm)
                                            {
                                                self.active_ability[os.as_usize()]
                                                    [osl.as_usize()] = ab_target.clone();
                                                out.push(PkAIEvent::AbilityChange {
                                                    side: os,
                                                    slot: osl,
                                                    mon_id: omid,
                                                    ability: ab_target.clone(),
                                                    old_ability: Some(ab_user.clone()),
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else if eff == "eeriespell" || eff == "spite" {
                        if let (Some(mv_name), Some(ded_s)) = (parts.get(4), parts.get(5)) {
                            let mv_id = to_id(mv_name);
                            let ded = ded_s.trim().parse::<i8>().unwrap_or(3).abs();
                            if side == self.viewer_side {
                                for (m, pp) in self.own_move_pp[mid.as_usize()].iter_mut().flatten()
                                {
                                    if *m == mv_id {
                                        *pp = pp.saturating_sub(ded as u8);
                                        break;
                                    }
                                }
                            }
                            out.push(PkAIEvent::PpChange {
                                side,
                                slot,
                                mon_id: mid,
                                move_id: mv_id,
                                delta: -ded,
                            });
                        }
                    } else if is_partial_trap_move(&eff) {
                        out.push(PkAIEvent::Volatile {
                            side,
                            slot,
                            mon_id: mid,
                            volatile: "partiallytrapped".to_string(),
                            active: true,
                            detail: Some(eff.clone()),
                            duration: None,
                            sub_hp: None,
                        });
                    }
                    out.push(PkAIEvent::Activate {
                        side,
                        slot,
                        mon_id: mid,
                        effect: eff,
                    });
                }
                "-block" if parts.len() >= 4 => {
                    // `|-block|p1a: Alcremie|ability: Sweet Veil|[of] p1a: Alcremie`
                    // `|-block|p2a: Target|ability: Aroma Veil|[of] p2a: Target`
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let raw_eff = parts[3].trim();
                    let of_target = parts.iter().skip(4).find_map(|&p| {
                        let rest = p.strip_prefix("[of] ")?;
                        let (os, osl, norm) = parse_ident(rest)?;
                        let omid = self.resolve_ident_target(rest, os, osl, &norm)?;
                        Some((os, osl, omid))
                    });
                    let (ts, tsl, tmid) = of_target.unwrap_or((side, slot, mid));
                    if let Some(ab_raw) = raw_eff.strip_prefix("ability: ") {
                        let ab_id = to_id(ab_raw);
                        if !ab_id.is_empty() {
                            if self.active_mon(ts, tsl) == Some(tmid) {
                                self.active_ability[ts.as_usize()][tsl.as_usize()] = ab_id.clone();
                            }
                            out.push(PkAIEvent::RevealAbility {
                                side: ts,
                                slot: tsl,
                                mon_id: tmid,
                                ability: ab_id,
                            });
                        }
                    } else if let Some(it_raw) = raw_eff.strip_prefix("item: ") {
                        let it_id = to_id(it_raw);
                        if !it_id.is_empty() && !self.item_consumed[ts.as_usize()][tmid.as_usize()]
                        {
                            out.push(PkAIEvent::RevealItem {
                                side: ts,
                                slot: tsl,
                                mon_id: tmid,
                                item: it_id,
                                state: ItemState::Held,
                            });
                        }
                    }
                }
                "-damage" if parts.len() >= 4 => {
                    let Some((side, slot, norm)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.resolve_ident_target(parts[2], side, slot, &norm) else {
                        continue;
                    };
                    let (hp_n, hp_d, _) = parse_hp_status(parts[3]);
                    self.last_hp[side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    let src = parts
                        .get(4)
                        .map(|s| clean_source(s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "move".to_string());
                    let source_ref = parts
                        .iter()
                        .skip(4)
                        .find_map(|p| p.strip_prefix("[of] ").and_then(parse_ident))
                        .map(|(s, sl, _)| TargetRef { side: s, slot: sl })
                        .or(if src == "move" { last_move_actor } else { None });
                    let crit = if self.pending_crit == Some((side, slot)) {
                        self.pending_crit = None;
                        true
                    } else {
                        false
                    };
                    let eff = match self.pending_eff {
                        Some((es, esl, val)) if es == side && esl == slot => {
                            self.pending_eff = None;
                            val
                        }
                        _ => 0,
                    };
                    out.push(PkAIEvent::Damage {
                        side,
                        slot,
                        mon_id: mid,
                        hp_num: hp_n,
                        hp_den: hp_d,
                        source: src,
                        source_ref,
                        crit,
                        effectiveness: eff,
                    });
                }
                "-heal" if parts.len() >= 4 => {
                    let Some((side, slot, norm)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.resolve_ident_target(parts[2], side, slot, &norm) else {
                        continue;
                    };
                    let src = parts
                        .get(4)
                        .map(|s| clean_source(s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "heal".to_string());
                    let is_silent = parts.iter().skip(4).any(|&p| p == "[silent]");
                    // Suppress `[silent]` opponent bench Regenerator heals (CTS zero-leakage:
                    // real HP becomes public only when the opponent switches back in).
                    if is_silent && side != self.viewer_side && src == "regenerator" {
                        continue;
                    }
                    let (hp_n, hp_d, _) = parse_hp_status(parts[3]);
                    self.last_hp[side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                    let allow_item = !self.suppress_next_heal_item;
                    self.suppress_next_heal_item = false;
                    self.maybe_emit_from_source(
                        &parts,
                        Some((side, slot, mid)),
                        allow_item,
                        &mut out,
                    );
                    if src == "revivalblessing" {
                        out.push(PkAIEvent::Revive {
                            side,
                            mon_id: mid,
                            hp_num: hp_n,
                            hp_den: hp_d,
                        });
                        continue;
                    }
                    if src == "wish" {
                        self.wish_turns_rem[side.as_usize()][slot.as_usize()] = 0;
                        out.push(PkAIEvent::SlotCondition {
                            side,
                            slot,
                            condition: "wish".to_string(),
                            active: false,
                            source_mon: None,
                            duration: None,
                        });
                    } else if src == "healingwish" || src == "lunardance" {
                        out.push(PkAIEvent::SlotCondition {
                            side,
                            slot,
                            condition: src.clone(),
                            active: false,
                            source_mon: None,
                            duration: None,
                        });
                    }
                    out.push(PkAIEvent::Heal {
                        side,
                        slot,
                        mon_id: mid,
                        hp_num: hp_n,
                        hp_den: hp_d,
                        source: src,
                    });
                }
                "-sethp" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let (hp_n, hp_d, _) = parse_hp_status(parts[3]);
                    let (prev_n, prev_d) = self.last_hp[side.as_usize()][mid.as_usize()];
                    self.last_hp[side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                    let src = parts
                        .get(4)
                        .map(|s| clean_source(s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "sethp".to_string());
                    let lowered =
                        (hp_n as u32 * prev_d.max(1) as u32) < (prev_n as u32 * hp_d.max(1) as u32);
                    if lowered {
                        out.push(PkAIEvent::Damage {
                            side,
                            slot,
                            mon_id: mid,
                            hp_num: hp_n,
                            hp_den: hp_d,
                            source: src,
                            source_ref: last_move_actor,
                            crit: false,
                            effectiveness: 0,
                        });
                    } else {
                        out.push(PkAIEvent::Heal {
                            side,
                            slot,
                            mon_id: mid,
                            hp_num: hp_n,
                            hp_den: hp_d,
                            source: src,
                        });
                    }
                }
                "-status" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    if let Ok(Some(st)) = MajorStatus::parse_opt(parts[3]) {
                        self.last_status[side.as_usize()][mid.as_usize()] = Some(st);
                        let source = parts
                            .get(4)
                            .map(|s| clean_source(s))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "move".to_string());
                        out.push(PkAIEvent::Status {
                            side,
                            slot,
                            mon_id: mid,
                            status: st,
                            source,
                            duration: None,
                        });
                    }
                }
                "-curestatus" if parts.len() >= 4 => {
                    let Some((side, slot, norm)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.resolve_ident_target(parts[2], side, slot, &norm) else {
                        continue;
                    };
                    let source = parts
                        .get(4)
                        .map(|s| clean_source(s))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "cure".to_string());
                    let is_silent = parts.iter().skip(4).any(|&p| p == "[silent]");
                    if is_silent && side != self.viewer_side && source == "naturalcure" {
                        continue;
                    }
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    self.last_status[side.as_usize()][mid.as_usize()] = None;
                    if let Ok(Some(st)) = MajorStatus::parse_opt(parts[3]) {
                        out.push(PkAIEvent::CureStatus {
                            side,
                            slot,
                            mon_id: mid,
                            status: st,
                            source,
                        });
                    }
                }
                "cant" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    out.push(PkAIEvent::Cant {
                        side,
                        slot,
                        mon_id: mid,
                        reason: clean_source(parts[3]),
                    });
                }
                "-boost" | "-unboost" if parts.len() >= 5 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    if let (Ok(stat), Ok(mag)) = (
                        StatStage::from_showdown_id(parts[3]),
                        parts[4].trim().parse::<i8>(),
                    ) {
                        let raw_delta = if tag == "-boost" { mag } else { -mag };
                        let delta = BoostStage::clamped(raw_delta);
                        let b =
                            &mut self.active_boosts[side.as_usize()][slot.as_usize()][stat.index()];
                        *b = BoostStage::clamped(b.as_i8() + delta.as_i8());
                        let source = parts
                            .get(5)
                            .map(|s| clean_source(s))
                            .filter(|s| !s.is_empty());
                        out.push(PkAIEvent::Boost {
                            side,
                            slot,
                            mon_id: mid,
                            stat,
                            delta,
                            source,
                        });
                    }
                }
                "-setboost" if parts.len() >= 5 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    if let (Ok(stat), Ok(val)) = (
                        StatStage::from_showdown_id(parts[3]),
                        parts[4].trim().parse::<i8>(),
                    ) {
                        self.active_boosts[side.as_usize()][slot.as_usize()][stat.index()] =
                            BoostStage::clamped(val);
                        out.push(PkAIEvent::SetBoosts {
                            side,
                            slot,
                            mon_id: mid,
                            boosts: self.active_boosts[side.as_usize()][slot.as_usize()],
                            source: "setboost".to_string(),
                        });
                    }
                }
                "-clearboost" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.active_boosts[side.as_usize()][slot.as_usize()] = [BoostStage::ZERO; 7];
                    out.push(PkAIEvent::SetBoosts {
                        side,
                        slot,
                        mon_id: mid,
                        boosts: [BoostStage::ZERO; 7],
                        source: "clearboost".to_string(),
                    });
                }
                "-clearallboost" => {
                    for s_idx in 0..2u8 {
                        let side = Side::new(s_idx).expect("s_idx < 2");
                        for sl_idx in 0..self.shape.active_slots {
                            let slot = Slot::new(sl_idx).expect("sl_idx < 2");
                            self.active_boosts[side.as_usize()][slot.as_usize()] =
                                [BoostStage::ZERO; 7];
                            if let Some(mid) = self.active_mon(side, slot) {
                                out.push(PkAIEvent::SetBoosts {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    boosts: [BoostStage::ZERO; 7],
                                    source: "haze".to_string(),
                                });
                            }
                        }
                    }
                }
                "-clearnegativeboost" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    for b in &mut self.active_boosts[side.as_usize()][slot.as_usize()] {
                        if b.as_i8() < 0 {
                            *b = BoostStage::ZERO;
                        }
                    }
                    out.push(PkAIEvent::SetBoosts {
                        side,
                        slot,
                        mon_id: mid,
                        boosts: self.active_boosts[side.as_usize()][slot.as_usize()],
                        source: "clearnegativeboost".to_string(),
                    });
                }
                "-invertboost" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    for b in &mut self.active_boosts[side.as_usize()][slot.as_usize()] {
                        *b = BoostStage::clamped(-b.as_i8());
                    }
                    out.push(PkAIEvent::SetBoosts {
                        side,
                        slot,
                        mon_id: mid,
                        boosts: self.active_boosts[side.as_usize()][slot.as_usize()],
                        source: "topsyturvy".to_string(),
                    });
                }
                "-copyboost" if parts.len() >= 4 => {
                    let (Some((dst_s, dst_sl, _)), Some((src_s, src_sl, _))) =
                        (parse_ident(parts[2]), parse_ident(parts[3]))
                    else {
                        continue;
                    };
                    let Some(dst_mid) = self.active_mon(dst_s, dst_sl) else {
                        continue;
                    };
                    let copied = self.active_boosts[src_s.as_usize()][src_sl.as_usize()];
                    self.active_boosts[dst_s.as_usize()][dst_sl.as_usize()] = copied;
                    out.push(PkAIEvent::SetBoosts {
                        side: dst_s,
                        slot: dst_sl,
                        mon_id: dst_mid,
                        boosts: copied,
                        source: "psychup".to_string(),
                    });
                }
                "-swapboost" if parts.len() >= 4 => {
                    let (Some((s1, sl1, _)), Some((s2, sl2, _))) =
                        (parse_ident(parts[2]), parse_ident(parts[3]))
                    else {
                        continue;
                    };
                    let (Some(m1), Some(m2)) = (self.active_mon(s1, sl1), self.active_mon(s2, sl2))
                    else {
                        continue;
                    };
                    let stats_filter: Vec<usize> = parts
                        .get(4)
                        .filter(|p| !p.starts_with('['))
                        .map(|s| {
                            s.split(',')
                                .filter_map(|t| {
                                    StatStage::from_showdown_id(t.trim())
                                        .ok()
                                        .map(|st| st.index())
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if stats_filter.is_empty() {
                        let tmp = self.active_boosts[s1.as_usize()][sl1.as_usize()];
                        self.active_boosts[s1.as_usize()][sl1.as_usize()] =
                            self.active_boosts[s2.as_usize()][sl2.as_usize()];
                        self.active_boosts[s2.as_usize()][sl2.as_usize()] = tmp;
                    } else {
                        for si in stats_filter {
                            let tmp = self.active_boosts[s1.as_usize()][sl1.as_usize()][si];
                            self.active_boosts[s1.as_usize()][sl1.as_usize()][si] =
                                self.active_boosts[s2.as_usize()][sl2.as_usize()][si];
                            self.active_boosts[s2.as_usize()][sl2.as_usize()][si] = tmp;
                        }
                    }
                    out.push(PkAIEvent::SetBoosts {
                        side: s1,
                        slot: sl1,
                        mon_id: m1,
                        boosts: self.active_boosts[s1.as_usize()][sl1.as_usize()],
                        source: "swapboost".to_string(),
                    });
                    out.push(PkAIEvent::SetBoosts {
                        side: s2,
                        slot: sl2,
                        mon_id: m2,
                        boosts: self.active_boosts[s2.as_usize()][sl2.as_usize()],
                        source: "swapboost".to_string(),
                    });
                }
                "-weather" if parts.len() >= 3 => {
                    if parts.iter().skip(3).any(|&p| p == "[upkeep]") {
                        continue;
                    }
                    // No fabricated default owner when `[of]` is absent!
                    self.maybe_emit_from_source(&parts, None, false, &mut out);
                    if let Ok(weather) = Weather::from_showdown_id(parts[2]) {
                        let source = parts
                            .get(3)
                            .map(|s| clean_source(s))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "ps".to_string());
                        out.push(PkAIEvent::Weather {
                            weather,
                            source,
                            duration: None,
                        });
                    }
                }
                "-fieldstart" if parts.len() >= 3 => {
                    self.maybe_emit_from_source(&parts, None, false, &mut out);
                    let eff = clean_source(parts[2]);
                    if let Ok(terrain) = Terrain::from_showdown_id(&eff) {
                        if terrain != Terrain::None {
                            let source = parts
                                .get(3)
                                .map(|s| clean_source(s))
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "ps".to_string());
                            out.push(PkAIEvent::Terrain {
                                terrain,
                                source,
                                duration: None,
                            });
                            continue;
                        }
                    }
                    out.push(PkAIEvent::FieldEffect {
                        effect: eff,
                        active: true,
                        duration: None,
                    });
                }
                "-fieldend" if parts.len() >= 3 => {
                    let eff = clean_source(parts[2]);
                    if eff.ends_with("terrain") {
                        out.push(PkAIEvent::Terrain {
                            terrain: Terrain::None,
                            source: "expire".to_string(),
                            duration: None,
                        });
                    } else {
                        out.push(PkAIEvent::FieldEffect {
                            effect: eff,
                            active: false,
                            duration: None,
                        });
                    }
                }
                "-sidestart" | "-sideend" if parts.len() >= 4 => {
                    let side = if parts[2].trim().starts_with("p1") {
                        Side::P1
                    } else if parts[2].trim().starts_with("p2") {
                        Side::P2
                    } else {
                        continue;
                    };
                    let cond = clean_source(parts[3]);
                    let layers = if tag == "-sidestart" {
                        match cond.as_str() {
                            "spikes" => {
                                self.side_spikes[side.as_usize()] =
                                    (self.side_spikes[side.as_usize()] + 1).min(3);
                                self.side_spikes[side.as_usize()]
                            }
                            "toxicspikes" => {
                                self.side_tspikes[side.as_usize()] =
                                    (self.side_tspikes[side.as_usize()] + 1).min(2);
                                self.side_tspikes[side.as_usize()]
                            }
                            _ => 1,
                        }
                    } else {
                        match cond.as_str() {
                            "spikes" => self.side_spikes[side.as_usize()] = 0,
                            "toxicspikes" => self.side_tspikes[side.as_usize()] = 0,
                            _ => {}
                        }
                        0
                    };
                    out.push(PkAIEvent::SideCondition {
                        side,
                        condition: cond,
                        layers,
                        duration: None,
                    });
                }
                "-ability" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let ab_id = to_id(parts[3]);
                    self.active_ability[side.as_usize()][slot.as_usize()] = ab_id.clone();

                    let from_trace = parts.iter().skip(4).any(|&p| p == "[from] ability: Trace");
                    let is_change = from_trace
                        || parts.iter().skip(4).any(|&p| {
                            p.starts_with("[from] move: Skill Swap")
                                || p.starts_with("[from] move: Entrainment")
                                || p.starts_with("[from] move: Worry Seed")
                                || p.starts_with("[from] move: Simple Beam")
                                || p.starts_with("[from] move: Role Play")
                                || p.starts_with("[from] move: Doodle")
                                || p.starts_with("[from] ability: Mummy")
                                || p.starts_with("[from] ability: Lingering Aroma")
                                || p.starts_with("[from] ability: Wandering Spirit")
                                || p.starts_with("[from] ability: Receiver")
                                || p.starts_with("[from] ability: Power of Alchemy")
                        });
                    let old_ab = if is_change {
                        parts
                            .get(4)
                            .filter(|p| {
                                !p.starts_with('[')
                                    && !p.trim().is_empty()
                                    && !p.eq_ignore_ascii_case("boost")
                            })
                            .map(|s| to_id(s))
                    } else {
                        None
                    };
                    if is_change {
                        out.push(PkAIEvent::AbilityChange {
                            side,
                            slot,
                            mon_id: mid,
                            ability: ab_id.clone(),
                            old_ability: old_ab.or_else(|| {
                                if from_trace {
                                    Some("trace".to_string())
                                } else {
                                    None
                                }
                            }),
                        });
                        let reveals_of_source = from_trace
                            || parts.iter().skip(4).any(|&p| {
                                p.starts_with("[from] move: Role Play")
                                    || p.starts_with("[from] move: Entrainment")
                                    || p.starts_with("[from] move: Doodle")
                                    || p.starts_with("[from] ability: Receiver")
                                    || p.starts_with("[from] ability: Power of Alchemy")
                            });
                        if reveals_of_source {
                            let mut found_of = false;
                            for &p in parts.iter().skip(4) {
                                if let Some(rest) = p.strip_prefix("[of] ") {
                                    if let Some((os, osl, norm)) = parse_ident(rest) {
                                        if let Some(omid) =
                                            self.resolve_ident_target(rest, os, osl, &norm)
                                        {
                                            found_of = true;
                                            self.active_ability[os.as_usize()][osl.as_usize()] =
                                                ab_id.clone();
                                            out.push(PkAIEvent::RevealAbility {
                                                side: os,
                                                slot: osl,
                                                mon_id: omid,
                                                ability: ab_id.clone(),
                                            });
                                        }
                                    }
                                }
                            }
                            // `|-ability|p1a: Grafaiai|Shield Dust|Unburden|[from] move: Doodle`
                            // omits `[of]`; in Singles, the copied ability comes from the opposing active mon.
                            if !found_of
                                && self.shape.is_singles()
                                && parts.iter().skip(4).any(|&p| {
                                    p.starts_with("[from] move: Doodle")
                                        || p.starts_with("[from] move: Role Play")
                                })
                            {
                                let os = side.opponent();
                                if let Some(omid) = self.active_mon(os, Slot::A) {
                                    self.active_ability[os.as_usize()][0] = ab_id.clone();
                                    out.push(PkAIEvent::RevealAbility {
                                        side: os,
                                        slot: Slot::A,
                                        mon_id: omid,
                                        ability: ab_id.clone(),
                                    });
                                }
                            }
                        }
                    } else {
                        out.push(PkAIEvent::RevealAbility {
                            side,
                            slot,
                            mon_id: mid,
                            ability: ab_id,
                        });
                    }
                }
                "-item" | "-enditem" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    // Extract `[from] ability: Frisk/Pickup/Harvest/Magician/Pickpocket|[of] ...`.
                    // Note: Showdown logs `|-enditem|victim|item|[silent]|[from] ability: Pickpocket|[of] victim`
                    // where BOTH target and `[of]` are the victim — skip attributing Pickpocket there!
                    let is_pickpocket_enditem = tag == "-enditem"
                        && parts
                            .iter()
                            .skip(4)
                            .any(|&p| p == "[from] ability: Pickpocket");
                    if !is_pickpocket_enditem {
                        self.maybe_emit_from_source(
                            &parts,
                            Some((side, slot, mid)),
                            false,
                            &mut out,
                        );
                    }
                    if tag == "-enditem" && parts.iter().skip(4).any(|&p| p == "[from] stealeat") {
                        self.suppress_next_heal_item = true;
                    }
                    let item = to_id(parts[3]);
                    // `Magician`, `Pickpocket`, `Symbiosis`, `Covet`, and `Thief` may transfer an
                    // item via `|-item|thief|Item|[from] ...|[of] victim` without a separate
                    // `|-enditem|` on the victim — emit `ItemState::Removed` on `[of]` directly!
                    if tag == "-item"
                        && parts.iter().skip(4).any(|&p| {
                            p == "[from] ability: Magician"
                                || p == "[from] ability: Pickpocket"
                                || p == "[from] ability: Symbiosis"
                                || p == "[from] move: Covet"
                                || p == "[from] move: Thief"
                        })
                    {
                        for &p in parts.iter().skip(4) {
                            if let Some(rest) = p.strip_prefix("[of] ") {
                                if let Some((os, osl, norm)) = parse_ident(rest) {
                                    if let Some(omid) =
                                        self.resolve_ident_target(rest, os, osl, &norm)
                                    {
                                        self.item_consumed[os.as_usize()][omid.as_usize()] = true;
                                        out.push(PkAIEvent::RevealItem {
                                            side: os,
                                            slot: osl,
                                            mon_id: omid,
                                            item: item.clone(),
                                            state: ItemState::Removed,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    let state = if tag == "-enditem" {
                        self.item_consumed[side.as_usize()][mid.as_usize()] = true;
                        let is_removed = item == "airballoon"
                            || parts.iter().skip(4).any(|&p| {
                                p.starts_with("[from] move: Knock Off")
                                    || p.starts_with("[from] move: Thief")
                                    || p.starts_with("[from] move: Covet")
                                    || p.starts_with("[from] move: Trick")
                                    || p.starts_with("[from] move: Switcheroo")
                                    || p.starts_with("[from] move: Incinerate")
                                    || p.starts_with("[from] move: Corrosive Gas")
                            });
                        if is_removed {
                            ItemState::Removed
                        } else {
                            ItemState::Consumed
                        }
                    } else {
                        self.item_consumed[side.as_usize()][mid.as_usize()] = false;
                        let is_tricked = parts.iter().skip(4).any(|&p| {
                            p.starts_with("[from] move: Trick")
                                || p.starts_with("[from] move: Switcheroo")
                                || p.starts_with("[from] move: Thief")
                                || p.starts_with("[from] move: Covet")
                        });
                        if is_tricked {
                            ItemState::Tricked
                        } else {
                            ItemState::Held
                        }
                    };
                    out.push(PkAIEvent::RevealItem {
                        side,
                        slot,
                        mon_id: mid,
                        item,
                        state,
                    });
                }
                "-singlemove" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    let vol = clean_source(parts[3]);
                    if vol == "destinybond" || vol == "glaiverush" {
                        out.push(PkAIEvent::Volatile {
                            side,
                            slot,
                            mon_id: mid,
                            volatile: vol,
                            active: true,
                            detail: None,
                            duration: None,
                            sub_hp: None,
                        });
                    }
                }
                "-start" | "-end" if parts.len() >= 4 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.maybe_emit_from_source(&parts, Some((side, slot, mid)), true, &mut out);
                    let vol = clean_source(parts[3]);
                    let active = tag == "-start";

                    // `|-start|p2a: Regigigas|ability: Slow Start` reveals the holder's ability!
                    if active {
                        if let Some(ab_raw) = parts[3].trim().strip_prefix("ability: ") {
                            let ab_id = to_id(ab_raw);
                            if !ab_id.is_empty() {
                                self.active_ability[side.as_usize()][slot.as_usize()] =
                                    ab_id.clone();
                                out.push(PkAIEvent::RevealAbility {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    ability: ab_id,
                                });
                            }
                        }
                    }

                    if !active && parts.iter().skip(4).any(|&p| p == "[partiallytrapped]") {
                        out.push(PkAIEvent::Volatile {
                            side,
                            slot,
                            mon_id: mid,
                            volatile: "partiallytrapped".to_string(),
                            active: false,
                            detail: None,
                            duration: None,
                            sub_hp: None,
                        });
                        continue;
                    }
                    if vol == "dynamax" {
                        let gigantamax = parts.get(4).is_some_and(|p| to_id(p) == "gmax");
                        out.push(PkAIEvent::Dynamax {
                            side,
                            slot,
                            mon_id: mid,
                            gigantamax,
                            active,
                        });
                        continue;
                    }
                    if vol == "typechange" || vol == "typeadd" {
                        if let Some(t_str) = parts.get(4) {
                            let types: Vec<PokeType> = t_str
                                .split('/')
                                .filter_map(|s| PokeType::from_showdown_id(s).ok())
                                .collect();
                            if !types.is_empty() {
                                out.push(PkAIEvent::TypeChange {
                                    side,
                                    slot,
                                    mon_id: mid,
                                    types,
                                    added: vol == "typeadd",
                                });
                                continue;
                            }
                        }
                    }
                    // Preserve structured detail argument for parameterized volatiles
                    // (`Disable`, `Encore`, `Protosynthesis`, `Quark Drive`, `Stockpile`, `Commander`, etc.)
                    let detail = parts
                        .get(4)
                        .filter(|p| !p.starts_with('[') && !p.trim().is_empty())
                        .map(|p| to_id(p))
                        .or_else(|| {
                            parts
                                .iter()
                                .skip(4)
                                .find_map(|p| p.strip_prefix("[of] "))
                                .map(|s| s.trim().to_string())
                        });
                    out.push(PkAIEvent::Volatile {
                        side,
                        slot,
                        mon_id: mid,
                        volatile: vol,
                        active,
                        detail,
                        duration: None,
                        sub_hp: None,
                    });
                }
                "faint" if parts.len() >= 3 => {
                    let Some((side, slot, _)) = parse_ident(parts[2]) else {
                        continue;
                    };
                    let Some(mid) = self.active_mon(side, slot) else {
                        continue;
                    };
                    self.pending_crit = None;
                    self.pending_eff = None;
                    self.active_boosts[side.as_usize()][slot.as_usize()] = [BoostStage::ZERO; 7];
                    self.last_hp[side.as_usize()][mid.as_usize()].0 = 0;
                    self.last_status[side.as_usize()][mid.as_usize()] = None;
                    out.push(PkAIEvent::Faint {
                        side,
                        slot,
                        mon_id: mid,
                    });
                }
                "win" if parts.len() >= 3 => {
                    let name = parts[2].trim().to_ascii_lowercase();
                    let w = if !self.player_names[0].is_empty() && name == self.player_names[0] {
                        Some(Side::P1)
                    } else if !self.player_names[1].is_empty() && name == self.player_names[1] {
                        Some(Side::P2)
                    } else if name == "p1" || name == "player 1" {
                        Some(Side::P1)
                    } else if name == "p2" || name == "player 2" {
                        Some(Side::P2)
                    } else {
                        None
                    };
                    out.push(PkAIEvent::EndBattle {
                        winner: w,
                        turns: self.turn,
                        reason: EndReason::Ko,
                    });
                }
                "tie" => {
                    out.push(PkAIEvent::EndBattle {
                        winner: None,
                        turns: self.turn,
                        reason: EndReason::Tie,
                    });
                }
                _ => {}
            }
        }

        if let Some((ps, psl, pcond)) = pending_slot_cond.take() {
            if pcond == "wish" {
                self.wish_turns_rem[ps.as_usize()][psl.as_usize()] = 2;
            }
            out.push(PkAIEvent::SlotCondition {
                side: ps,
                slot: psl,
                condition: pcond,
                active: true,
                source_mon: None,
                duration: None,
            });
        }

        if let Some(req) = req_val.as_ref() {
            if !self.preview_emitted
                && req
                    .get("teamPreview")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            {
                self.emit_preview(&mut out, Some(req));
            }
            let req_ev = self.translate_request(req, &mut out);
            out.push(req_ev);
        }

        Ok(out)
    }

    /// Translate a quantized `singles_63` action index straight to Showdown syntax.
    pub fn index_to_showdown(&self, phase: Phase, action_index: usize) -> Result<String> {
        if phase == Phase::Turn && action_index < 8 && self.last_single_move_request[0] {
            return Ok("move 1".to_string());
        }
        let act = match phase {
            Phase::TeamPreview => {
                singles_63::decode_preview_action(action_index).ok_or_else(|| {
                    PkAIError::InvalidAction(format!("invalid preview action index {action_index}"))
                })?
            }
            _ => singles_63::decode_battle_action(action_index, self.ruleset.gimmick).ok_or_else(
                || PkAIError::InvalidAction(format!("invalid battle action index {action_index}")),
            )?,
        };
        pkai_to_showdown_choice(&act, &self.own_party_order)
    }

    fn emit_preview(&mut self, out: &mut Vec<PkAIEvent>, req: Option<&serde_json::Value>) {
        self.preview_emitted = true;
        let own_side = self.viewer_side;
        let opp_side = own_side.opponent();
        let mut own_team = Vec::new();

        if let Some(mons) = req
            .and_then(|r| r.get("side"))
            .and_then(|s| s.get("pokemon"))
            .and_then(|p| p.as_array())
        {
            for (idx, p) in mons.iter().take(6).enumerate() {
                let mid = MonId::new(idx as u8).expect("idx < 6");
                let (sp, _, lv, gen) = parse_details(p["details"].as_str().unwrap_or(""));
                if let Some((_, _, norm)) = parse_ident(p["ident"].as_str().unwrap_or("")) {
                    self.ident_to_mon.insert((own_side, norm), mid);
                }
                let (hp_n, hp_d, st_opt) =
                    parse_hp_status(p["condition"].as_str().unwrap_or("100/100"));
                self.last_hp[own_side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                self.last_status[own_side.as_usize()][mid.as_usize()] = st_opt;
                let st = &p["stats"];
                let stats_arr = [
                    hp_d,
                    st["atk"].as_u64().unwrap_or(0) as u16,
                    st["def"].as_u64().unwrap_or(0) as u16,
                    st["spa"].as_u64().unwrap_or(0) as u16,
                    st["spd"].as_u64().unwrap_or(0) as u16,
                    st["spe"].as_u64().unwrap_or(0) as u16,
                ];
                self.own_known_stats[mid.as_usize()] = Some(stats_arr);
                let ability = p
                    .get("baseAbility")
                    .or_else(|| p.get("ability"))
                    .and_then(|v| v.as_str())
                    .map(to_id);
                self.own_has_illusion[mid.as_usize()] = ability.as_deref() == Some("illusion");
                let item = p.get("item").and_then(|v| v.as_str()).map(to_id);
                let tera_type = p
                    .get("teraType")
                    .and_then(|v| v.as_str())
                    .and_then(|s| PokeType::from_showdown_id(s).ok());
                let moves = p.get("moves").and_then(|v| v.as_array()).map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.as_str().map(to_id))
                        .collect::<Vec<_>>()
                });
                let mut pm = PreviewMon::public(mid, sp, lv, gen);
                pm.ability = ability;
                pm.item = item;
                pm.tera_type = tera_type;
                pm.stats = Some(stats_arr);
                pm.moves = moves;
                own_team.push(pm);
            }
        } else {
            for pm in &self.preview_meta[own_side.as_usize()] {
                own_team.push(PreviewMon::public(
                    pm.mon_id,
                    pm.species.clone(),
                    pm.level,
                    pm.gender,
                ));
            }
        }

        // Populate opponent Team Preview (respecting OTS `|showteam|` if open_team_sheets == true!)
        let ots_opp = &self.ots_sheets[opp_side.as_usize()];
        let mut used_ots = vec![false; ots_opp.len()];
        let opp_team: Vec<PreviewMon> = self.preview_meta[opp_side.as_usize()]
            .iter()
            .map(|pm| {
                let mut out_mon =
                    PreviewMon::public(pm.mon_id, pm.species.clone(), pm.level, pm.gender);
                if self.open_team_sheets && !ots_opp.is_empty() {
                    let matched_idx = ots_opp
                        .iter()
                        .enumerate()
                        .position(|(i, e)| !used_ots[i] && e.species == pm.species)
                        .or_else(|| {
                            ots_opp.iter().enumerate().position(|(i, e)| {
                                !used_ots[i] && e.base_species == pm.base_species
                            })
                        });
                    if let Some(oi) = matched_idx {
                        used_ots[oi] = true;
                        let sheet = &ots_opp[oi];
                        out_mon.ability = sheet.ability.clone();
                        out_mon.item = sheet.item.clone();
                        out_mon.moves = sheet.moves.clone();
                        out_mon.tera_type = sheet.tera_type;
                        out_mon.gigantamax = sheet.gigantamax;
                    }
                }
                out_mon
            })
            .collect();

        let teams = if own_side == Side::P1 {
            [own_team, opp_team]
        } else {
            [opp_team, own_team]
        };
        out.push(PkAIEvent::TeamPreview { teams });
    }

    fn translate_request(
        &mut self,
        req: &serde_json::Value,
        out: &mut Vec<PkAIEvent>,
    ) -> PkAIEvent {
        let side_mons = req
            .get("side")
            .and_then(|s| s.get("pokemon"))
            .and_then(|p| p.as_array());

        let mut party_order: Vec<MonId> = Vec::new();
        let mut legal_switch_mask: u8 = 0;
        let mut legal_revive_mask: u8 = 0;
        let mut active_mon_ids: Vec<MonId> = Vec::new();
        let mut own_stats_updates: Vec<(MonId, [u16; 6])> = Vec::new();
        let mut own_move_pp_updates: Vec<(MonId, Vec<(String, u8)>)> = Vec::new();

        if let Some(mons) = side_mons {
            for p in mons {
                let (sp, base_sp, _, _) = parse_details(p["details"].as_str().unwrap_or(""));
                let norm = parse_ident(p["ident"].as_str().unwrap_or(""))
                    .map(|(_, _, n)| n)
                    .unwrap_or_default();
                let mid = self.resolve_mon_id(self.viewer_side, &norm, &sp, &base_sp);
                party_order.push(mid);
                let is_active = p.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
                let cond = p.get("condition").and_then(|v| v.as_str()).unwrap_or("");
                let (hp_n, hp_d, st_opt) = parse_hp_status(cond);
                if is_active {
                    active_mon_ids.push(mid);
                } else if cond.starts_with('0') {
                    legal_revive_mask |= mid.bit();
                } else {
                    legal_switch_mask |= mid.bit();
                    // Silent bench heals/cures (Regenerator / Natural Cure) visible ONLY to own viewer!
                    let (prev_n, prev_d) =
                        self.last_hp[self.viewer_side.as_usize()][mid.as_usize()];
                    if hp_d > 0 && prev_d == hp_d && hp_n > prev_n {
                        self.last_hp[self.viewer_side.as_usize()][mid.as_usize()] = (hp_n, hp_d);
                        out.push(PkAIEvent::Heal {
                            side: self.viewer_side,
                            slot: Slot::A,
                            mon_id: mid,
                            hp_num: hp_n,
                            hp_den: hp_d,
                            source: "regenerator".to_string(),
                        });
                    }
                    let prev_st = self.last_status[self.viewer_side.as_usize()][mid.as_usize()];
                    if let (Some(old_st), None) = (prev_st, st_opt) {
                        self.last_status[self.viewer_side.as_usize()][mid.as_usize()] = None;
                        out.push(PkAIEvent::CureStatus {
                            side: self.viewer_side,
                            slot: Slot::A,
                            mon_id: mid,
                            status: old_st,
                            source: "naturalcure".to_string(),
                        });
                    }
                }
                // Post-Mega / post-FormeChange exact stat updates for own party
                if let Some(st) = p.get("stats").and_then(|v| v.as_object()) {
                    let base_hp = self.own_known_stats[mid.as_usize()]
                        .map(|s| s[0])
                        .unwrap_or(if cond.starts_with('0') { 100 } else { hp_d });
                    let cur_stats = [
                        base_hp,
                        st.get("atk").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        st.get("def").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        st.get("spa").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        st.get("spd").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                        st.get("spe").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
                    ];
                    if cur_stats[1] > 0 && self.own_known_stats[mid.as_usize()] != Some(cur_stats) {
                        self.own_known_stats[mid.as_usize()] = Some(cur_stats);
                        own_stats_updates.push((mid, cur_stats));
                    }
                }
            }
        }
        self.own_party_order = party_order.clone();

        // Reconcile exact own active PP & detect Transform/Mimic moveset changes!
        if let Some(active_arr) = req.get("active").and_then(|a| a.as_array()) {
            for (slot_i, info) in active_arr
                .iter()
                .take(self.shape.active_slots as usize)
                .enumerate()
            {
                let slot = Slot::new(slot_i as u8).expect("slot_i < 2");
                let Some(&mid) = active_mon_ids.get(slot_i) else {
                    continue;
                };
                if let Some(moves) = info.get("moves").and_then(|m| m.as_array()) {
                    if moves.len() == 1
                        && matches!(
                            moves[0].get("id").and_then(|v| v.as_str()),
                            Some("struggle") | Some("recharge")
                        )
                    {
                        continue;
                    }
                    let mut parsed_moves: Vec<(String, u8)> = Vec::new();
                    let mut moveset_changed = false;
                    let had_prev_moves =
                        self.own_move_pp[mid.as_usize()].iter().any(Option::is_some);

                    for (ms, m) in moves.iter().take(4).enumerate() {
                        let mv_id = m
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(to_id)
                            .unwrap_or_default();
                        let Some(req_pp) = m.get("pp").and_then(|v| v.as_u64()).map(|x| x as u8)
                        else {
                            continue;
                        };
                        if mv_id.is_empty() {
                            continue;
                        }
                        parsed_moves.push((mv_id.clone(), req_pp));
                        if let Some((ref prev_id, prev_pp)) = self.own_move_pp[mid.as_usize()][ms] {
                            if *prev_id != mv_id {
                                moveset_changed = true;
                            } else if prev_pp != req_pp {
                                let delta = (req_pp as i16 - prev_pp as i16).clamp(-64, 64) as i8;
                                out.push(PkAIEvent::PpChange {
                                    side: self.viewer_side,
                                    slot,
                                    mon_id: mid,
                                    move_id: mv_id.clone(),
                                    delta,
                                });
                            }
                        } else if had_prev_moves {
                            moveset_changed = true;
                        }
                        self.own_move_pp[mid.as_usize()][ms] = Some((mv_id, req_pp));
                    }
                    if moveset_changed && !parsed_moves.is_empty() {
                        out.push(PkAIEvent::MoveSetChange {
                            side: self.viewer_side,
                            slot,
                            mon_id: mid,
                            moves: parsed_moves.clone(),
                        });
                    }
                    if !parsed_moves.is_empty() {
                        own_move_pp_updates.push((mid, parsed_moves));
                    }
                }
            }
        }

        if req.get("wait").and_then(|v| v.as_bool()).unwrap_or(false) {
            return PkAIEvent::Request {
                turn: self.turn,
                phase: Phase::ForceSwitch,
                actor: self.viewer_side,
                needs_action: false,
                shape: self.shape,
                slot_requests: Vec::new(),
                legal_switch_mask: 0,
                legal_revive_mask: 0,
                active_mon_ids,
                brought_mon_ids: party_order,
                legal_actions: vec![PkAIAction::Noop],
                own_stats: own_stats_updates,
                own_move_pp: own_move_pp_updates,
            };
        }

        if req
            .get("teamPreview")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let mut legal = Vec::new();
            if self.shape.is_singles() && self.shape.bring_size == 3 {
                let n = party_order.len().min(6) as u8;
                for idx in 0..singles_63::PREVIEW_ACTION_DIM {
                    if let Some([a, b, c]) = singles_63::preview_index_to_order(idx) {
                        if a < n && b < n && c < n {
                            legal.push(PkAIAction::TeamSelect {
                                order: vec![
                                    MonId::new(a).unwrap(),
                                    MonId::new(b).unwrap(),
                                    MonId::new(c).unwrap(),
                                ],
                            });
                        }
                    }
                }
            }
            return PkAIEvent::Request {
                turn: 0,
                phase: Phase::TeamPreview,
                actor: self.viewer_side,
                needs_action: true,
                shape: self.shape,
                slot_requests: Vec::new(),
                legal_switch_mask: 0,
                legal_revive_mask: 0,
                active_mon_ids: Vec::new(),
                brought_mon_ids: Vec::new(),
                legal_actions: legal,
                own_stats: Vec::new(),
                own_move_pp: Vec::new(),
            };
        }

        if let Some(fs_arr) = req.get("forceSwitch").and_then(|v| v.as_array()) {
            let is_reviving = side_mons.is_some_and(|mons| {
                mons.iter()
                    .any(|p| p.get("reviving").and_then(|v| v.as_bool()).unwrap_or(false))
            });
            let mut slot_requests = Vec::new();
            for (slot_i, flag) in fs_arr
                .iter()
                .take(self.shape.active_slots as usize)
                .enumerate()
            {
                let slot = Slot::new(slot_i as u8).expect("slot_i < 2");
                let fs = flag.as_bool().unwrap_or(false);
                slot_requests.push(SlotRequest {
                    slot,
                    mon_id: active_mon_ids.get(slot_i).copied(),
                    force_switch: fs,
                    can_revive: fs && is_reviving,
                    ..Default::default()
                });
            }
            let mut legal = Vec::new();
            if self.shape.is_singles() {
                if is_reviving {
                    for m in 0..6u8 {
                        let mid = MonId::new(m).unwrap();
                        if (legal_revive_mask & mid.bit()) != 0 {
                            legal.push(PkAIAction::Revive {
                                slot: Slot::A,
                                to_mon: mid,
                            });
                        }
                    }
                } else {
                    for m in 0..6u8 {
                        let mid = MonId::new(m).unwrap();
                        if (legal_switch_mask & mid.bit()) != 0 {
                            legal.push(PkAIAction::Switch {
                                slot: Slot::A,
                                to_mon: mid,
                            });
                        }
                    }
                }
                if legal.is_empty() {
                    legal.push(PkAIAction::Noop);
                }
            }
            return PkAIEvent::Request {
                turn: self.turn,
                phase: Phase::ForceSwitch,
                actor: self.viewer_side,
                needs_action: true,
                shape: self.shape,
                slot_requests,
                legal_switch_mask: if is_reviving { 0 } else { legal_switch_mask },
                legal_revive_mask: if is_reviving { legal_revive_mask } else { 0 },
                active_mon_ids,
                brought_mon_ids: party_order,
                legal_actions: legal,
                own_stats: own_stats_updates,
                own_move_pp: own_move_pp_updates,
            };
        }

        let active_arr = req
            .get("active")
            .and_then(|a| a.as_array())
            .cloned()
            .unwrap_or_default();
        self.last_single_move_request = [false; 2];

        let mut slot_requests = Vec::new();
        for slot_i in 0..self.shape.active_slots as usize {
            let slot = Slot::new(slot_i as u8).expect("slot_i < 2");
            let Some(info) = active_arr.get(slot_i) else {
                // Missing active slot (e.g. only 1 mon remaining in late-game Doubles) -> legal `pass`
                slot_requests.push(SlotRequest {
                    slot,
                    mon_id: None,
                    can_pass: true,
                    ..Default::default()
                });
                continue;
            };
            if info.is_null() {
                slot_requests.push(SlotRequest {
                    slot,
                    mon_id: active_mon_ids.get(slot_i).copied(),
                    can_pass: true,
                    ..Default::default()
                });
                continue;
            }

            let can_mega = info
                .get("canMegaEvo")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let can_tera = info.get("canTerastallize").is_some();
            let can_dynamax = info
                .get("canDynamax")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut zmove_mask = 0u8;
            if let Some(zm) = info.get("canZMove").and_then(|v| v.as_array()) {
                for (zi, entry) in zm.iter().take(4).enumerate() {
                    if !entry.is_null() {
                        zmove_mask |= 1u8 << zi;
                    }
                }
            }
            let can_zmove = zmove_mask != 0;
            let mut trapped = info
                .get("trapped")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                || info
                    .get("maybeTrapped")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
            let mut legal_move_mask = 0u8;
            let mut move_target_masks = [target_mask::AUTO; 4];
            let mut can_struggle = false;
            let mut can_pass = false;

            if let Some(moves) = info.get("moves").and_then(|m| m.as_array()) {
                self.last_single_move_request[slot_i] = moves.len() == 1;
                if moves.is_empty() {
                    can_pass = true;
                } else if moves.len() == 1
                    && moves[0].get("id").and_then(|v| v.as_str()) == Some("struggle")
                {
                    can_struggle = true;
                } else if moves.len() == 1
                    && moves[0].get("id").and_then(|v| v.as_str()) == Some("recharge")
                {
                    legal_move_mask = 1u8;
                    trapped = true;
                } else if moves.len() == 1 {
                    trapped = true;
                    let locked_id = moves[0]
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(to_id)
                        .unwrap_or_default();
                    let mapped_slot = active_mon_ids
                        .get(slot_i)
                        .and_then(|&mid| {
                            side_mons.and_then(|sm| {
                                sm.iter().find_map(|p| {
                                    let norm = parse_ident(p["ident"].as_str().unwrap_or(""))
                                        .map(|(_, _, n)| n)
                                        .unwrap_or_default();
                                    if self.ident_to_mon.get(&(self.viewer_side, norm))
                                        == Some(&mid)
                                    {
                                        p.get("moves").and_then(|v| v.as_array()).and_then(|arr| {
                                            arr.iter().position(|m| {
                                                m.as_str().map(to_id).as_deref()
                                                    == Some(locked_id.as_str())
                                            })
                                        })
                                    } else {
                                        None
                                    }
                                })
                            })
                        })
                        .unwrap_or(0);
                    if mapped_slot < 4 {
                        legal_move_mask |= 1u8 << mapped_slot;
                    }
                } else {
                    for (ms, m) in moves.iter().take(4).enumerate() {
                        if !m.get("disabled").and_then(|v| v.as_bool()).unwrap_or(false) {
                            legal_move_mask |= 1u8 << ms;
                            let target_str = m.get("target").and_then(|v| v.as_str()).unwrap_or("");
                            move_target_masks[ms] = target_mask::from_showdown_target(
                                target_str,
                                slot_i as u8,
                                self.shape.active_slots,
                            );
                        }
                    }
                }
            } else {
                // Commander-eaten Tatsugiri sends an active slot object with no `moves` array
                can_pass = true;
            }
            slot_requests.push(SlotRequest {
                slot,
                mon_id: active_mon_ids.get(slot_i).copied(),
                force_switch: false,
                can_pass,
                can_mega,
                can_tera,
                can_dynamax,
                can_zmove,
                zmove_mask,
                trapped,
                legal_move_mask,
                move_target_masks,
                can_struggle,
                can_revive: false,
            });
        }

        let mut legal = Vec::new();
        if self.shape.is_singles() {
            if let Some(sr) = slot_requests.first() {
                if sr.can_struggle {
                    legal.push(PkAIAction::Struggle { slot: Slot::A });
                } else {
                    for ms in 0..4u8 {
                        let move_slot = MoveSlot::new(ms).unwrap();
                        if (sr.legal_move_mask & move_slot.bit()) != 0 {
                            legal.push(PkAIAction::Move {
                                slot: Slot::A,
                                move_slot,
                                gimmick: GimmickChoice::None,
                                target: crate::event::TargetSlot::None,
                            });
                            if sr.can_mega {
                                legal.push(PkAIAction::Move {
                                    slot: Slot::A,
                                    move_slot,
                                    gimmick: GimmickChoice::Mega,
                                    target: crate::event::TargetSlot::None,
                                });
                            }
                            if sr.can_tera {
                                legal.push(PkAIAction::Move {
                                    slot: Slot::A,
                                    move_slot,
                                    gimmick: GimmickChoice::Tera,
                                    target: crate::event::TargetSlot::None,
                                });
                            }
                            if sr.can_dynamax {
                                legal.push(PkAIAction::Move {
                                    slot: Slot::A,
                                    move_slot,
                                    gimmick: GimmickChoice::Dynamax,
                                    target: crate::event::TargetSlot::None,
                                });
                            }
                            if sr.can_zmove && (sr.zmove_mask & move_slot.bit()) != 0 {
                                legal.push(PkAIAction::Move {
                                    slot: Slot::A,
                                    move_slot,
                                    gimmick: GimmickChoice::Zmove,
                                    target: crate::event::TargetSlot::None,
                                });
                            }
                        }
                    }
                }
                if !sr.trapped {
                    for m in 0..6u8 {
                        let mid = MonId::new(m).unwrap();
                        if (legal_switch_mask & mid.bit()) != 0 {
                            legal.push(PkAIAction::Switch {
                                slot: Slot::A,
                                to_mon: mid,
                            });
                        }
                    }
                }
            }
        }

        PkAIEvent::Request {
            turn: self.turn,
            phase: Phase::Turn,
            actor: self.viewer_side,
            needs_action: true,
            shape: self.shape,
            slot_requests,
            legal_switch_mask,
            legal_revive_mask: 0,
            active_mon_ids,
            brought_mon_ids: party_order,
            legal_actions: legal,
            own_stats: own_stats_updates,
            own_move_pp: own_move_pp_updates,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::validate_viewer_isolation;

    #[test]
    fn showdown_adapter_handles_upkeep_spikes_megaz_crit_shellbell_and_canonical_weather() {
        let mut adapter = ShowdownAdapter::new(
            Side::P1,
            "gen9championsbssregmd",
            false,
            FormatShape::SINGLES_63,
            RulesetSpec::default(),
        )
        .unwrap();

        let logs: Vec<String> = [
            "|player|p1|Alice|",
            "|player|p2|Bob|",
            "|poke|p1|Lucario, L50, M",
            "|poke|p2|Blastoise, L50, F",
            "|teampreview|3",
            "|switch|p1a: Lucario|Lucario, L50, M|147/147",
            "|switch|p2a: Blastoise|Blastoise, L50, F|100/100",
            "|turn|1",
            "|detailschange|p1a: Lucario|Lucario-Mega-Z, L50, M",
            "|-mega|p1a: Lucario|Lucario|Lucarionite Z",
            "|-sidestart|p2: Bob|Spikes",
            "|-sidestart|p2: Bob|Spikes",
            "|-weather|SunnyDay|[from] ability: Drought|[of] p1a: Lucario",
            "|-weather|SunnyDay|[upkeep]",
            "|-crit|p2a: Blastoise",
            "|-supereffective|p2a: Blastoise|2",
            "|-damage|p2a: Blastoise|50/100g",
            "|-heal|p2a: Blastoise|58/100|[from] item: Shell Bell|[of] p1a: Lucario",
            "|win|Alice",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let evs = adapter.parse_protocol(&logs, None).unwrap();
        assert!(validate_viewer_isolation(&evs, Viewer::P1).is_empty());
        // Canonical Weather::Sun emitted once ([upkeep] skipped)!
        let weather_evs: Vec<_> = evs
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    PkAIEvent::Weather {
                        weather: Weather::Sun,
                        ..
                    }
                )
            })
            .collect();
        assert_eq!(weather_evs.len(), 1);
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Mega { new_species, item, .. }
            if new_species == "lucariomegaz" && item == "lucarionitez"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::SideCondition { side, condition, layers: 2, .. }
            if *side == Side::P2 && condition == "spikes"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Damage { side, hp_num: 50, hp_den: 100, crit: true, effectiveness: 2, .. }
            if *side == Side::P2
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealItem { side, item, state: ItemState::Held, .. }
            if *side == Side::P2 && item == "shellbell"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::EndBattle { winner: Some(w), reason: EndReason::Ko, .. } if *w == Side::P1
        )));
    }

    #[test]
    fn resolves_prefix_similar_species_ots_showteam_revive_and_doubles_slot_b_wish() {
        let mut adapter = ShowdownAdapter::new(
            Side::P1,
            "gen9vgc2026regh",
            true,
            FormatShape::DOUBLES_64,
            RulesetSpec::sv_mainline(3),
        )
        .unwrap();

        let logs: Vec<String> = [
            "|poke|p1|Porygon, L50",
            "|poke|p1|Porygon2, L50",
            "|poke|p1|Zoroark, L50, M",
            "|poke|p1|Zoroark-Hisui, L50, F",
            "|poke|p2|Flutter Mane, L50",
            "|poke|p2|Incineroar, L50, M",
            "|showteam|p2|Flutter Mane||Booster Energy|Protosynthesis|Moonblast,ShadowBall,DazzlingGleam,Protect||||||50|,,,,,Fairy]Incineroar||Safety Goggles|Intimidate|FakeOut,FlareBlitz,PartingShot,KnockOff|||M|||50|,,,,,Ghost",
            "|teampreview|4",
            "|switch|p1a: Porygon2|Porygon2, L50|192/192",
            "|switch|p1b: Zoroark-Hisui|Zoroark-Hisui, L50, F|131/131",
            "|switch|p2a: Flutter Mane|Flutter Mane, L50|100/100",
            "|switch|p2b: Incineroar|Incineroar, L50, M|100/100",
            "|turn|1",
            "|-start|p2a: Flutter Mane|protosynthesis|protosynthesisspe",
            "|-start|p1a: Porygon2|typeadd|Ghost",
            "|move|p1b: Zoroark-Hisui|Wish|p1b: Zoroark-Hisui",
            "|upkeep",
            "|turn|2",
            "|upkeep",
            "|-heal|p1: Porygon|96/192|[from] move: Revival Blessing",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let evs = adapter.parse_protocol(&logs, None).unwrap();
        assert!(validate_viewer_isolation(&evs, Viewer::P1).is_empty());

        // Porygon2 MUST bind to mon_id=1 (NOT Porygon mon_id=0!), Zoroark-Hisui -> mon_id=3 (NOT 2!)
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Switch { side, slot, mon_id, species, .. }
            if *side == Side::P1 && *slot == Slot::A && mon_id.as_u8() == 1 && species == "porygon2"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Switch { side, slot, mon_id, species, .. }
            if *side == Side::P1 && *slot == Slot::B && mon_id.as_u8() == 3 && species == "zoroarkhisui"
        )));

        // OTS |showteam| populated opp Flutter Mane ability/item/moves/tera_type while keeping EVs/stats None!
        assert!(evs.iter().any(|e| match e {
            PkAIEvent::TeamPreview { teams } => {
                let fm = &teams[1][0];
                fm.ability.as_deref() == Some("protosynthesis")
                    && fm.item.as_deref() == Some("boosterenergy")
                    && fm.tera_type == Some(PokeType::Fairy)
                    && fm.moves.as_ref().is_some_and(|m| m.len() == 4)
                    && fm.evs.is_none()
                    && fm.stats.is_none()
            }
            _ => false,
        }));

        // Protosynthesis detail preserved!
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Volatile { volatile, detail: Some(d), .. }
            if volatile == "protosynthesis" && d == "protosynthesisspe"
        )));

        // typeadd emits TypeChange { added: true }!
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::TypeChange { types, added: true, .. }
            if types == &[PokeType::Ghost]
        )));

        // Doubles Slot B Wish expires on Slot::B (NOT Slot::A)!
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::SlotCondition { side, slot, condition, active: false, .. }
            if *side == Side::P1 && *slot == Slot::B && condition == "wish"
        )));

        // Revival Blessing emits PkAIEvent::Revive!
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Revive { side, hp_num: 96, hp_den: 192, .. } if *side == Side::P1
        )));
    }

    #[test]
    fn chained_round_spends_pp_but_called_round_is_free() {
        let mut adapter = ShowdownAdapter::new(
            Side::P1,
            "gen9championsbssregmd",
            false,
            FormatShape::SINGLES_63,
            RulesetSpec::champions_reg_md(),
        )
        .unwrap();
        let logs = [
            "|poke|p2|Ariados, L50, F",
            "|switch|p2a: Ariados|Ariados, L50, F|100/100",
            "|move|p2a: Ariados|Round|p1a: Salamence|[from] move: Round",
        ]
        .map(String::from);
        let events = adapter.parse_protocol(&logs, None).unwrap();
        assert!(events.iter().any(|event| matches!(
            event, PkAIEvent::Move { move_id, .. } if move_id == "round"
        )));
        assert!(!events.iter().any(|event| matches!(
            event, PkAIEvent::PpChange { move_id, .. } if move_id == "round"
        )));
        let called =
            ["|move|p2a: Ariados|Round|p1a: Salamence|[from] move: Sleep Talk".to_string()];
        let events = adapter.parse_protocol(&called, None).unwrap();
        assert!(events.iter().any(|event| matches!(
            event, PkAIEvent::PpChange { move_id, delta: 1, .. } if move_id == "round"
        )));
    }

    #[test]
    fn v301_handles_magic_bounce_free_pp_magician_mummy_block_maybe_trapped_and_external_berries() {
        let mut adapter = ShowdownAdapter::new(
            Side::P1,
            "gen9championsbssregmd",
            false,
            FormatShape::SINGLES_63,
            RulesetSpec::champions_reg_md(),
        )
        .unwrap();

        let logs: Vec<String> = [
            "|poke|p1|Orthworm, L50, M",
            "|poke|p1|Zoroark-Hisui, L50, F",
            "|poke|p1|Delphox, L50, F",
            "|poke|p2|Espeon, L50, F",
            "|poke|p2|Cofagrigus, L50, F",
            "|poke|p2|Alcremie, L50, F",
            "|teampreview|3",
            "|switch|p1a: Orthworm|Orthworm, L50, M|166/166",
            "|switch|p2a: Espeon|Espeon, L50, F|100/100",
            "|turn|1",
            // Magic Bounce reflected move reveals ability without recording move on Espeon
            "|move|p1a: Orthworm|Stealth Rock|p2a: Espeon",
            "|move|p2a: Espeon|Stealth Rock|p1a: Orthworm|[from] ability: Magic Bounce",
            // Earth Eater heal `[of] p2a: Espeon` must attribute Earth Eater to p1a Orthworm (NOT Espeon!)
            "|-heal|p1a: Orthworm|166/166|[from] ability: Earth Eater|[of] p2a: Espeon",
            // Magician steals item without separate -enditem on victim
            "|switch|p1a: Delphox|Delphox, L50, F|150/150",
            "|-item|p1a: Delphox|Hard Stone|[from] ability: Magician|[of] p2a: Espeon",
            // Fling Leppa Berry must NOT mark target's own item as consumed
            "|move|p2a: Espeon|Fling|p1a: Delphox",
            "|-activate|p1a: Delphox|item: Leppa Berry|Flamethrower|[consumed]",
            "|-enditem|p2a: Espeon|Leppa Berry|[from] move: Fling",
            // Mummy activates on defender and changes attacker's ability
            "|switch|p2a: Cofagrigus|Cofagrigus, L50, F|100/100",
            "|-activate|p2a: Cofagrigus|ability: Mummy|p1a: Delphox|[ability] Magician",
            // -block reveals Sweet Veil
            "|switch|p2a: Alcremie|Alcremie, L50, F|100/100",
            "|-block|p2a: Alcremie|ability: Sweet Veil|[of] p2a: Alcremie",
            // Silent opponent Regenerator heal must be suppressed for CTS zero-leakage
            "|-heal|p2a: Espeon|100/100|[from] ability: Regenerator|[silent]",
            // Locked move continuation emits compensating PpChange
            "|move|p1a: Delphox|Outrage|p2a: Alcremie|[from] lockedmove",
            // Power Swap with space after comma parses both atk and spa
            "|-swapboost|p1a: Delphox|p2a: Alcremie|atk, spa|[from] move: Power Swap",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        let req_json = r#"{"active":[{"moves":[{"move":"Flamethrower","id":"flamethrower","pp":15,"maxpp":16,"target":"normal","disabled":false}],"maybeTrapped":true}],"side":{"name":"P1","id":"p1","pokemon":[{"ident":"p1: Delphox","details":"Delphox, L50, F","condition":"150/150","active":true,"stats":{"atk":80,"def":90,"spa":140,"spd":110,"spe":120},"moves":["flamethrower"],"baseAbility":"magician","item":"hardstone"},{"ident":"p1: Orthworm","details":"Orthworm, L50, M","condition":"166/166","active":false,"stats":{"atk":100,"def":160,"spa":70,"spd":75,"spe":80},"moves":["stealthrock"],"baseAbility":"eartheater","item":""}]}}"#;

        let evs = adapter.parse_protocol(&logs, Some(req_json)).unwrap();
        assert!(validate_viewer_isolation(&evs, Viewer::P1).is_empty());

        // Magic Bounce revealed without recording Stealth Rock on Espeon
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P2 && ability == "magicbounce"
        )));
        assert!(!evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Move { side, move_id, .. }
            if *side == Side::P2 && move_id == "stealthrock"
        )));

        // Earth Eater attributed to p1a Orthworm (NOT p2a Espeon)
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P1 && ability == "eartheater"
        )));
        assert!(!evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P2 && ability == "eartheater"
        )));

        // Magician attributed to p1a Delphox AND emitted ItemState::Removed for p2a Espeon
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P1 && ability == "magician"
        )));
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealItem { side, item, state: ItemState::Removed, .. }
            if *side == Side::P2 && item == "hardstone"
        )));

        // Fling Leppa Berry did NOT mark p1a Delphox's own item as consumed
        assert!(!evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealItem { side, item, state: ItemState::Consumed, .. }
            if *side == Side::P1 && item == "leppaberry"
        )));

        // Mummy revealed Cofagrigus AND changed Delphox's ability
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::AbilityChange { side, ability, old_ability, .. }
            if *side == Side::P1 && ability == "mummy" && old_ability.as_deref() == Some("magician")
        )));

        // -block revealed Sweet Veil on p2a Alcremie
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P2 && ability == "sweetveil"
        )));

        // Silent opponent Regenerator was suppressed
        assert!(!evs.iter().any(|e| matches!(
            e,
            PkAIEvent::RevealAbility { side, ability, .. }
            if *side == Side::P2 && ability == "regenerator"
        )));

        // Locked move continuation emitted compensating +1 PpChange
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::PpChange { side, move_id, delta: 1, .. }
            if *side == Side::P1 && move_id == "outrage"
        )));

        // maybeTrapped prevented switch actions in Request
        assert!(evs.iter().any(|e| matches!(
            e,
            PkAIEvent::Request { slot_requests, legal_actions, .. }
            if slot_requests.first().is_some_and(|sr| sr.trapped)
                && !legal_actions.iter().any(|a| matches!(a, PkAIAction::Switch { .. }))
        )));
    }
}
