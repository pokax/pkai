# PkAI v3.0 Protocol Specification (Multi-Mode & Full-Information)

`PkAI` (Pokémon AI Protocol) is a canonical, strongly-typed, viewer-isolated event and action protocol implemented in the standalone pure-Rust [`pkai`](https://crates.io/crates/pkai) crate (`pokax/pkai`), modeled after **Equim-chan/Mortal (`libriichi/src/mjai`)**, **Pokémon Showdown**, **OpenSpiel**, and **AlphaStar**.

`PkAI v3.0` supports lossless partial-information (`P1`, `P2`, `Spectator`) and full-information (`Omniscient`) streams across:
- **6-choose-3 Singles** (Pokémon Champions Ranked Reg M-D, SV Battle Stadium Singles)
- **6-choose-4 Doubles** (Pokémon Champions VGC Reg M-D, SV VGC Bo1/Bo3)
- **6-choose-6 Singles / Doubles** (Smogon OU / DOU, Random Battles without Team Preview)
- **Closed Team Sheets (CTS) & Open Team Sheets (OTS)** (`|showteam|`)
- **Multi-generation gimmicks** (Mega / Mega-Z, Terastallization, Dynamax / Gigantamax, Z-Moves, Dual-Gimmick, None)

---

## 1. Core Design Guarantees

1. **Construction-Time & Parse-Time Type Safety**:
   - Bounded newtypes (`Side(0..=1)`, `Slot(0..=1)`, `MonId(0..=5)`, `MoveSlot(0..=3)`, `BoostStage(-6..=6)`) serialize as plain JSON integers while preventing invalid states both in Rust memory and during JSON deserialization.
   - Closed domains (`GameType`, `Gender`, `MajorStatus`, `Weather`, `Terrain`, `StatStage`, `PokeType`, `EndReason`) use canonical `snake_case` enums (e.g. `Weather::Sun` is always `"sun"`, eliminating `"sun"` vs `"sunnyday"` dialect splits).
2. **Orthogonal Self-Describing Ruleset Header**:
   - `start_battle` embeds `shape: FormatShape` (`active_slots`, `team_size`, `bring_size`) and `ruleset: RulesetSpec` (`generation`, `stat_system`, `status_ruleset`, `hp_rounding`, `gimmick`, `pp_ruleset`, `prng`, `level_cap`, `has_team_preview`, `species_clause`, `item_clause`, `sleep_clause`, `best_of`, `game_index`, `series_score`, `match_id`).
3. **Complete Viewer Projection & CTS/OTS Auditing**:
   - `team_preview` uses canonical absolute `teams: [Vec<PreviewMon>; 2]` (`teams[0]` = P1, `teams[1]` = P2), eliminating relative-side ambiguity for `Spectator` and `Omniscient`.
   - `filter_event_for_viewer` projects ANY `PkAIEvent` into `Option<PkAIEvent>`, dropping opponent `choice`/`request`, stripping `seed`, redacting `PreviewMon` per CTS vs OTS rules, rewriting Illusion `disguised_as` on `switch`, quantizing opponent HP per `HpRounding`, and stripping Omniscient-only `duration`/`sub_hp`/`source_mon`.
   - `validate_viewer_isolation` audits every one of these invariants across `P1`, `P2`, and `Spectator`.
4. **Full-Information `Omniscient` Support**:
   - `PreviewMon` captures full spreads (`sp`, `evs`, `ivs`, `happiness`, `gigantamax`, `dynamax_level`, `stats`, `moves`, `move_max_pp`).
   - Hidden battle states (`Switch.disguised_as`, `Status`/`Weather`/`Terrain`/`FieldEffect`/`SideCondition`/`SlotCondition`/`Volatile` `duration`, `Volatile.sub_hp`, `Volatile.detail` for `Disable`/`Encore`/`Protosynthesis`/`Commander`, `Request.own_stats` and `Request.own_move_pp`) are preserved in `Omniscient` streams and stripped automatically for partial viewers.
5. **Exact Multi-Slot Doubles Action Legality**:
   - `SlotRequest` carries per-move 4-bit target masks (`move_target_masks: [u8; 4]`), multi-gimmick flags (`can_mega`, `can_tera`, `can_dynamax`, `can_zmove`, `zmove_mask`), `can_pass` (late-game empty slot / `Commander`), `force_switch`, and `can_revive`.
   - `ActionCandidate::validate_action` validates per-move target legality, ruleset gimmick legality, joint single-use gimmick caps, non-duplicate switch/revive targets, and short-team preview bounds.

---

## 2. Canonical Event Schema (`PkAI v3.0`)

| Event `type` | Key Fields | Notes |
|---|---|---|
| `start_battle` | `pkai_version`, `format_id`, `game_type`, `shape`, `open_team_sheets`, `ruleset`, `viewer`, `seed?` | Line 1 header; `seed` Omniscient-only |
| `team_preview` | `teams: [Vec<PreviewMon>; 2]` | Absolute P1/P2 indexing; CTS/OTS redacted for non-owners |
| `request` | `turn`, `phase`, `actor`, `needs_action`, `shape`, `slot_requests`, `legal_switch_mask`, `legal_revive_mask?`, `active_mon_ids`, `brought_mon_ids`, `legal_actions`, `own_stats?`, `own_move_pp?` | Private to `actor` and `Omniscient` |
| `choice` | `actor`, `action` | Private ground-truth action for lossless BC / Offline RL |
| `turn` | `turn` | Turn boundary |
| `switch` | `side`, `slot`, `mon_id`, `disguised_as?`, `species`, `hp_num`, `hp_den`, `status?`, `reason` | Illusion dual-identity preserved in Omniscient/owner, projected for opp/spectator |
| `replace` | `side`, `slot`, `true_mon_id`, `species`, `hp_num`, `hp_den`, `status?` | Illusion break |
| `swap_positions` | `side`, `slot_a`, `slot_b` | Doubles `Ally Switch` (`slot_a != slot_b`) |
| `mega` | `side`, `slot`, `mon_id`, `new_species`, `item` | Mega / Mega-Z Evolution |
| `terastallize` | `side`, `slot`, `mon_id`, `tera_type` | Canonical `PokeType` |
| `dynamax` | `side`, `slot`, `mon_id`, `gigantamax`, `active` | Gen 8 Dynamax / Gigantamax |
| `forme_change` | `side`, `slot`, `mon_id`, `new_species`, `permanent` | Non-Mega forme shifts |
| `type_change` | `side`, `slot`, `mon_id`, `types`, `added?` | `typechange` and `typeadd` (`added: true`) |
| `ability_change` | `side`, `slot`, `mon_id`, `ability`, `old_ability?` | Skill Swap, Trace, Mummy, etc. |
| `move_set_change` | `side`, `slot`, `mon_id`, `moves: [(move_id, pp)]` | Transform, Imposter, Mimic, Sketch |
| `move` | `side`, `slot`, `mon_id`, `move`, `targets`, `spread`, `failed` | Single, ally, and spread moves |
| `miss` | `side`, `slot`, `mon_id`, `target_side`, `target_slot`, `move` | Atomic per-target miss |
| `immune` | `side`, `slot`, `mon_id`, `reason`, `move?`, `attacker?` | Atomic per-target immunity |
| `activate` | `side`, `slot`, `mon_id`, `effect` | Protect, Substitute, Focus Sash, Sturdy, Commander |
| `damage` / `heal` | `side`, `slot`, `mon_id`, `hp_num`, `hp_den`, `source`, (`source_ref?`, `crit`, `effectiveness`) | Exact HP for self/Omniscient; quantized for opp/spectator |
| `status` / `cure_status` | `side`, `slot`, `mon_id`, `status: MajorStatus`, `source`, (`duration?`) | Canonical status enum; `duration` Omniscient-only |
| `cant` | `side`, `slot`, `mon_id`, `reason` | Par, Slp, Frz, Flinch, Recharge, Taunt |
| `boost` / `set_boosts` | `side`, `slot`, `mon_id`, `stat: StatStage` / `boosts: [BoostStage; 7]`, `source?` | Bounded `-6..=6` stages |
| `weather` / `terrain` | `weather: Weather` / `terrain: Terrain`, `source`, `duration?` | Canonical enums; `duration` Omniscient-only |
| `field_effect` | `effect`, `active`, `duration?` | Trick Room, Gravity, Magic/Wonder Room |
| `side_condition` | `side`, `condition`, `layers`, `duration?` | Hazards, Screens, Tailwind, Wide/Quick Guard |
| `slot_condition` | `side`, `slot`, `condition`, `active`, `source_mon?`, `duration?` | Wish, Future Sight, Healing Wish, Lunar Dance |
| `volatile` | `side`, `slot`, `mon_id`, `volatile`, `active`, `detail?`, `duration?`, `sub_hp?` | Parameterized volatiles + Omniscient `sub_hp`/`duration` |
| `reveal_ability` / `reveal_item` | `side`, `slot`, `mon_id`, `ability` / (`item`, `state`) | CTS discovery & item ownership transitions |
| `pp_change` | `side`, `slot`, `mon_id`, `move`, `delta` | Spite, Eerie Spell, Pressure, Leppa Berry |
| `revive` | `side`, `mon_id`, `hp_num`, `hp_den` | Revival Blessing |
| `faint` | `side`, `slot`, `mon_id` | Knockout |
| `end_battle` | `winner?`, `turns`, `reason: EndReason` | Match termination |

---

## 3. Canonical Action Schema (`PkAIAction`)

- `{"type": "team_select", "order": [2, 0, 5]}`
- `{"type": "move", "slot": 0, "move_slot": 1, "gimmick": "none" | "mega" | "tera" | "dynamax" | "zmove", "target": "none" | "opp_0" | "opp_1" | "ally_0" | "ally_1"}`
- `{"type": "switch", "slot": 0, "to_mon": 4}`
- `{"type": "revive", "slot": 0, "to_mon": 4}`
- `{"type": "struggle", "slot": 0}`
- `{"type": "noop"}`
- `{"type": "joint", "slot_actions": [action_slot_0, action_slot_1]}`
