# pkai

[![CI](https://github.com/pokax/pkai/actions/workflows/ci.yml/badge.svg)](https://github.com/pokax/pkai/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**PkAI v2.0** is a strongly-typed, viewer-isolated Pokémon battle protocol implemented in pure Rust — with zero simulator, Dex, or Python dependencies.

It serves as the canonical wire format and replay archive layer for [`pokax`](https://github.com/pokax/pokax) (a Pokémon Champions RL simulator and live Pokémon Showdown bridge), modeled after [`Equim-chan/Mortal`](https://github.com/Equim-chan/Mortal)'s `libriichi/src/mjai`.

---

## Why Not Consume Pokémon Showdown's Protocol Directly?

Pokémon Showdown's pipe-delimited protocol (`|move|`, `|-damage|`, `|request|`) is built for human browser clients and has four structural mismatches for reinforcement learning and offline Behavioral Cloning:

| Problem in Showdown Wire Logs | How `PkAI v2.0` Solves It |
|---|---|
| **Party slot indices mutate on every switch** (`side.pokemon[0]` swaps with the switched-in slot), breaking entity identity across turns. | Every Pokémon keeps an immutable `mon_id ∈ 0..=5` assigned at Team Preview; `ShowdownAdapter` tracks live `own_party_order` and translates actions back to Showdown `switch <pos>` indices. |
| **Cancelled moves vanish from public logs** (a slower Pokémon knocked out, flinched, asleep, or paralyzed never emits `\|move\|`), making offline BC labels lossy. | Emits private `choice { actor, action }` records strictly to `viewer == actor` and `viewer == omniscient`, pairing every actionable `request` 1:1 with ground-truth intent. |
| **Hidden information is scattered across pipe tags and private JSON** (`\|request\|`, `[from] item:`, `50/100g` color tags, `Illusion` disguises). | Enforces an explicit `viewer` (`p1 \| p2 \| spectator \| omniscient`), ruleset-aware HP masking (`Champions` floor vs `Gen9Mainline` ceil), Illusion `replace`, and a Rust auditor (`validate_viewer_isolation`) that rejects CTS leaks. |
| **Untyped strings with format-dependent quirks** (`\|-weather\|[upkeep]`, `\|-ability\|...\|boost`, `Shell Bell` `[of]` inversion, `Mega-Z` `detailschange` order). | Normalized into a deserialization-time bound-checked Rust enum (`PkAIEvent` / `PkAIAction`) with an embedded `RulesetSpec` header on line 1. |

---

## Scope & Guarantees

- **Pure protocol crate**: Depends only on `serde`, `serde_json`, `zstd`, and `flate2`. No game simulator, species/move dex, tracker state machine, or PyO3 bindings.
- **Multi-mode & multi-ruleset**:
  - Singles (`6-choose-3`, `6-choose-6`) and Doubles (`6-choose-4` VGC, `6-choose-6` DOU) with per-slot `SlotRequest` and `PkAIAction::Joint` validation (forbids double-Mega, double-Tera, or duplicate bench switch targets in the same turn).
  - Self-describing `RulesetSpec`: `ChampionsSp` vs `MainlineEvIv`, `Champions` vs `Gen9Mainline` status/HP rules, `MegaOnly` / `TeraOnly` / `MegaAndTera` / `None`, `ChampionsCap20` vs `Standard` PP.
  - First-class events for `Mega` (including Champions Mega-Z stones), `Terastallize`, `Replace` (Illusion), `SwapPositions` (Ally Switch), `FormeChange`, `TypeChange`, `AbilityChange`, `MoveSetChange` (Transform/Imposter), `SetBoosts`, `SlotCondition` (Wish/Healing Wish/Future Sight), `PpChange`, and `Revive` (Revival Blessing).
- **Parse-time bound validation**: Out-of-range `side ∉ 0..=1`, `slot ∉ 0..=1`, `mon_id ∉ 0..=5`, `move_slot ∉ 0..=3`, and `boost ∉ -6..=6` fail `serde` deserialization immediately.
- **Compressed archive I/O**: Native streaming read/write for `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz`.

---

## Wire Format Example

Every line in a `.pkai.jsonl` stream is a self-contained JSON object tagged by `"type"`:

```jsonl
{"type":"start_battle","pkai_version":"2.0","format_id":"gen9championsbssregmd","game_type":"singles","active_slots":1,"team_size":6,"bring_size":3,"open_team_sheets":false,"ruleset":{"stat_system":"champions_sp","status_ruleset":"champions","gimmick":"mega_only","pp_ruleset":"champions_cap20","level_cap":50,"species_clause":true,"item_clause":true,"best_of":1,"game_index":1},"viewer":"p1","seed":null}
{"type":"turn","turn":1}
{"type":"choice","actor":0,"action":{"type":"move","slot":0,"move_slot":1,"gimmick":"mega","target":"none"}}
{"type":"mega","side":0,"slot":0,"mon_id":0,"new_species":"lucariomegaz","item":"lucarionitez"}
{"type":"move","side":0,"slot":0,"mon_id":0,"move":"vacuumwave","targets":[{"side":1,"slot":0}],"spread":false,"failed":false}
{"type":"damage","side":1,"slot":0,"mon_id":2,"hp_num":73,"hp_den":100,"source":"move","crit":false,"effectiveness":1}
{"type":"end_battle","winner":0,"turns":7,"reason":"ko"}
```

Full schema reference: [`docs/pkai_spec.md`](docs/pkai_spec.md).

---

## Quickstart (Rust)

Add `pkai` as a Git submodule or Cargo Git dependency:

```toml
[dependencies]
pkai = { git = "https://github.com/pokax/pkai.git", branch = "main" }
```

### Translate Showdown Protocol Logs, Audit Viewer Isolation, and Format Actions

```rust
use pkai::{
    pkai_to_showdown_choice, validate_viewer_isolation, GimmickChoice, PkAIAction, RulesetSpec,
    ShowdownAdapter, TargetSlot, Viewer,
};

fn main() -> Result<(), String> {
    // 1. Translate Pokémon Showdown protocol chunks into typed PkAI v2.0 events
    let mut adapter = ShowdownAdapter::new(
        0, // viewer_side = p1
        "gen9championsbssregmd",
        false, // Closed Team Sheets (CTS)
        3,     // bring_size (6-choose-3)
        1,     // active_slots (Singles)
        RulesetSpec::default(),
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

    // 2. Verify zero CTS hidden-information leakage for viewer P1
    assert!(validate_viewer_isolation(&events, Viewer::P1).is_empty());

    // 3. Format a canonical PkAIAction back into Showdown choice syntax
    let action = PkAIAction::Move {
        slot: 0,
        move_slot: 1,
        gimmick: GimmickChoice::Mega,
        target: TargetSlot::None,
    };
    let party_order = [0u8, 2, 4];
    assert_eq!(pkai_to_showdown_choice(&action, &party_order)?, "move 2 mega");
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
# Ok::<(), String>(())
```

---

## Crate Architecture

| Module | Responsibility |
|---|---|
| [`src/ruleset.rs`](src/ruleset.rs) | `RulesetSpec`, `FormatShape`, `StatSystem`, `StatusRuleset`, `GimmickRule`, `PpRuleset` |
| [`src/event.rs`](src/event.rs) | `PkAIEvent`, `PkAIAction`, `SlotRequest`, `ActionCandidate`, `EventExt`, `Metadata`, ruleset-aware HP masking & `validate_viewer_isolation` |
| [`src/codec.rs`](src/codec.rs) | `singles_63` preview (`0..120`, canonical `60`) & battle (`0..16`) bijections, multi-mode `pkai_to_showdown_choice` |
| [`src/ps_adapter.rs`](src/ps_adapter.rs) | Stateful bidirectional `ShowdownAdapter` (Singles & Doubles, Mega-Z, Tera, Illusion, Revival Blessing, PP/stat/bench sync) |
| [`src/io.rs`](src/io.rs) | Bound-checked streaming I/O for `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz` |

**Layering boundary**: `pkai` owns *only* the protocol, codecs, Showdown translation, and replay file I/O. Stateful battle tracking (`Tracker`), entity-centric observation encoding (`encode`), exact battle simulation (`BattleEngine`), and Rayon parallel `ReplayLoader` live downstream in [`pokax/pokax`](https://github.com/pokax/pokax).

---

## Development

```bash
# Optional: enable shared pokax org Git hooks (Husky + Commitlint)
npm install

# Quality gates (enforced in pre-commit, pre-push, and GitHub Actions CI)
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo test --doc
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for commit conventions and protocol evolution rules, and [`docs/pkai_spec.md`](docs/pkai_spec.md) for the full schema specification.

## License

[MIT](LICENSE)
