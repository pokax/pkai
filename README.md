# pkai

[![Crates.io](https://img.shields.io/crates/v/pkai.svg)](https://crates.io/crates/pkai)
[![Docs.rs](https://docs.rs/pkai/badge.svg)](https://docs.rs/pkai)
[![CI](https://github.com/pokax/pkai/actions/workflows/ci.yml/badge.svg)](https://github.com/pokax/pkai/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**PkAI v3.0** is a strongly-typed, viewer-isolated, multi-mode Pokémon battle protocol implemented in pure Rust — with zero simulator, Dex, or Python dependencies.

It serves as the canonical wire format, replay archive layer, and Pokémon Showdown translator for [`pokax`](https://github.com/pokax/pokax), modeled after [`Equim-chan/Mortal`](https://github.com/Equim-chan/Mortal)'s `libriichi/src/mjai`.

---

## Why Not Consume Pokémon Showdown's Protocol Directly?

Pokémon Showdown's pipe-delimited protocol (`|move|`, `|-damage|`, `|request|`) is built for browser clients and has four structural mismatches for reinforcement learning and offline Behavioral Cloning:

| Problem in Showdown Wire Logs | How `PkAI v3.0` Solves It |
|---|---|
| **Party slot indices mutate on every switch** (`side.pokemon[0]` swaps with the switched-in slot), breaking entity identity across turns. | Every Pokémon keeps an immutable `MonId(0..=5)` assigned at Team Preview; `ShowdownAdapter` tracks `own_party_order` and translates actions back to Showdown `switch <pos>` indices without species-prefix collisions (`Porygon` vs `Porygon2`). |
| **Cancelled moves vanish from public logs** (a slower Pokémon knocked out, flinched, asleep, or paralyzed never emits `\|move\|`), making offline BC labels lossy. | Emits private `choice { actor, action }` records strictly to `viewer == actor` and `Viewer::Omniscient`, pairing every actionable `request` 1:1 with ground-truth intent. |
| **Hidden information is scattered across pipe tags and private JSON** (`\|request\|`, `\|showteam\|`, `[from] item:`, `50/100g`, Illusion disguises). | Enforces an explicit `Viewer` (`p1 \| p2 \| spectator \| omniscient`), complete viewer projection (`filter_event_for_viewer` covering `Request`, `Choice`, CTS/OTS `TeamPreview`, Illusion `disguised_as`, HP rounding, and hidden durations), and a full auditor (`validate_viewer_isolation`). |
| **Untyped strings cause dialect splits** (`SunnyDay` vs `sun`, `"Fairy"` vs `"fairy"`, raw `\|-start\|` args dropped). | Closed-domain enums (`GameType`, `Gender`, `MajorStatus`, `Weather`, `Terrain`, `StatStage`, `PokeType`, `EndReason`) and bounded newtypes (`Side`, `Slot`, `MonId`, `MoveSlot`, `BoostStage`) reject invalid values both at Rust construction time and at `serde` parse time. |

---

## Scope & Guarantees

- **Pure protocol crate**: Depends only on `serde`, `serde_json`, `zstd`, and `flate2`. Zero simulator, Dex, tracker, or Python bindings.
- **Full-information Omniscient & Multi-Mode**:
  - Singles (`6-choose-3`, `6-choose-6`) and Doubles (`6-choose-4` VGC, `6-choose-6` DOU) with per-slot `SlotRequest`, per-move Doubles target legality (`move_target_masks`), Commander `can_pass`, and `PkAIAction::Joint` validation.
  - Orthogonal `RulesetSpec`: `generation`, `StatSystem`, `StatusRuleset`, `HpRounding`, `GimmickRule` (`MegaOnly`, `TeraOnly`, `DynamaxOnly`, `ZmoveOnly`, `MegaAndZmove`, `MegaAndTera`, `All`, `None`), `PpRuleset`, `PrngAlgorithm`, `has_team_preview`, `sleep_clause`, and Bo3 `series_score` / `match_id`.
  - Symmetric `TeamPreview { teams: [Vec<PreviewMon>; 2] }` supporting full spreads (`sp`, `evs`, `ivs`, `happiness`, `gigantamax`, `dynamax_level`, `move_max_pp`) for Omniscient replay and VGC Open Team Sheets (`|showteam|`).
  - Omniscient-only hidden metadata (`Switch.disguised_as`, `Volatile.sub_hp`, event `duration`, `SlotCondition.source_mon`) automatically stripped for non-Omniscient viewers.
- **Zero-flatten streaming & error-checked compressed I/O**: Generic `Read`/`Write` streaming (`EventReader`), explicit `finish()` error checking on `.pkai.jsonl.zst` and `.pkai.jsonl.gz`, plus separate `EventExt` telemetry helpers.

---

## Wire Format Example (`PkAI v3.0`)

Every line in a `.pkai.jsonl` stream is a self-contained JSON object tagged by `"type"`:

```jsonl
{"type":"start_battle","pkai_version":"3.0","format_id":"gen9championsbssregmd","game_type":"singles","shape":{"active_slots":1,"team_size":6,"bring_size":3},"open_team_sheets":false,"ruleset":{"generation":9,"stat_system":"champions_sp","status_ruleset":"champions","hp_rounding":"champions_floor","gimmick":"mega_only","pp_ruleset":"champions_cap20","prng":"champions_sodium","level_cap":50,"has_team_preview":true,"species_clause":true,"item_clause":true,"sleep_clause":false,"best_of":1,"game_index":1,"series_score":[0,0]},"viewer":"p1"}
{"type":"turn","turn":1}
{"type":"choice","actor":0,"action":{"type":"move","slot":0,"move_slot":1,"gimmick":"mega","target":"none"}}
{"type":"mega","side":0,"slot":0,"mon_id":0,"new_species":"lucariomegaz","item":"lucarionitez"}
{"type":"weather","weather":"sun","source":"drought"}
{"type":"move","side":0,"slot":0,"mon_id":0,"move":"vacuumwave","targets":[{"side":1,"slot":0}],"spread":false,"failed":false}
{"type":"damage","side":1,"slot":0,"mon_id":2,"hp_num":73,"hp_den":100,"source":"move","source_ref":{"side":0,"slot":0},"crit":false,"effectiveness":1}
{"type":"end_battle","winner":0,"turns":7,"reason":"ko"}
```

Full schema reference: [`docs/pkai_spec.md`](docs/pkai_spec.md).

---

## Quickstart (Rust)

```toml
[dependencies]
pkai = "3.0"
```

### Translate Showdown Protocol Logs, Audit Viewer Isolation, and Format Actions

```rust
use pkai::{
    pkai_to_showdown_choice, validate_viewer_isolation, FormatShape, GimmickChoice, MonId,
    MoveSlot, PkAIAction, RulesetSpec, ShowdownAdapter, Side, Slot, TargetSlot, Viewer,
};

fn main() -> pkai::Result<()> {
    let mut adapter = ShowdownAdapter::new(
        Side::P1,
        "gen9championsbssregmd",
        false, // Closed Team Sheets (CTS)
        FormatShape::SINGLES_63,
        RulesetSpec::champions_reg_md(),
    )?;

    let ps_logs: Vec<String> = [
        "|poke|p1|Lucario, L50, M",
        "|poke|p2|Garchomp, L50, F",
        "|teampreview|3",
        "|switch|p1a: Lucario|Lucario, L50, M|147/147",
        "|switch|p2a: Garchomp|Garchomp, L50, F|100/100",
        "|turn|1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();

    let events = adapter.parse_protocol(&ps_logs, None)?;
    assert!(validate_viewer_isolation(&events, Viewer::P1).is_empty());

    let action = PkAIAction::Move {
        slot: Slot::A,
        move_slot: MoveSlot::new(1)?,
        gimmick: GimmickChoice::Mega,
        target: TargetSlot::None,
    };
    let party = [MonId::new(0)?, MonId::new(2)?, MonId::new(4)?];
    assert_eq!(pkai_to_showdown_choice(&action, &party)?, "move 2 mega");
    Ok(())
}
```

### Read & Write Compressed `.pkai.jsonl.zst` Archives

```rust,no_run
use std::path::Path;
use pkai::{read_events_file, write_events_file, PkAIEvent};

let events = vec![PkAIEvent::Turn { turn: 1 }];
let path = Path::new("replays/match_001.pkai.jsonl.zst");
write_events_file(path, &events)?;
let loaded = read_events_file(path)?;
assert_eq!(loaded, events);
# Ok::<(), pkai::PkAIError>(())
```

---

## Crate Architecture

| Module | Responsibility |
|---|---|
| [`src/error.rs`](src/error.rs) | Structured zero-dependency `PkAIError` and `Result<T>` |
| [`src/types.rs`](src/types.rs) | Construction- and parse-checked newtypes (`Side`, `Slot`, `MonId`, `MoveSlot`, `BoostStage`) & canonical enums (`Weather`, `Terrain`, `MajorStatus`, `StatStage`, `PokeType`, `Gender`, `GameType`, `EndReason`, `target_mask`) |
| [`src/ruleset.rs`](src/ruleset.rs) | Orthogonal `RulesetSpec`, `FormatShape`, `StatSystem`, `StatusRuleset`, `HpRounding`, `GimmickRule`, `PpRuleset`, `PrngAlgorithm` |
| [`src/event.rs`](src/event.rs) | `PkAIEvent`, `PkAIAction`, `SlotRequest`, `ActionCandidate`, `EventExt`, `Metadata`, complete `filter_event_for_viewer`, and `validate_viewer_isolation` |
| [`src/codec.rs`](src/codec.rs) | Modular O(1) LUT codecs (`codec::singles_63`, `codec::doubles_64`) and multi-mode `pkai_to_showdown_choice` |
| [`src/ps_adapter.rs`](src/ps_adapter.rs) | Stateful bidirectional `ShowdownAdapter` (Singles, Doubles, Mega-Z, Tera, Dynamax, OTS `\|showteam\|`, Illusion, Revival Blessing, Transform) |
| [`src/io.rs`](src/io.rs) | Streaming `Read`/`Write` and explicit error-checked `.pkai.jsonl(.zst\|.gz)` archive I/O |

**Layering boundary**: `pkai` owns *only* the protocol, codecs, Showdown translation, and replay I/O. Battle tracking (`Tracker`), entity-centric observation encoding (`encode`), exact simulation (`BattleEngine`), and Rayon `ReplayLoader` live downstream in [`pokax/pokax`](https://github.com/pokax/pokax).

---

## Development

Follows the shared [`pokax` organization standards](https://github.com/pokax/.github/blob/main/STANDARDS.md).

```bash
# Optional locally: enable Husky + Commitlint hooks (enforced unconditionally in CI)
npm install

# Quality gates
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --doc
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

## License

[MIT](LICENSE)
