# pkai (`PkAI v2.0`)

Strongly-typed, viewer-isolated **Pokémon AI Battle Protocol** in pure Rust (zero simulator, Dex, or Python dependencies).

Designed after `Equim-chan/Mortal`'s `libriichi/src/mjai` for exact online RL, offline Behavioral Cloning (`.pkai.jsonl.zst`), and live Pokémon Showdown interoperability across **Singles (6-choose-3, 6-choose-6)** and **Doubles (6-choose-4 VGC, DOU)**, **CTS / OTS**, **Champions Mega Evolution**, and **Mainline Terastallization**.

## Crate Modules

- `pkai::ruleset`: Self-describing `RulesetSpec`, `FormatShape`, `StatSystem`, `StatusRuleset`, `GimmickRule`, `PpRuleset`.
- `pkai::event`: Bound-checked `PkAIEvent`, `PkAIAction`, `SlotRequest`, `ActionCandidate`, `EventExt`, `Metadata`, ruleset-aware `filter_event_for_viewer_with_ruleset`, and CTS `validate_viewer_isolation`.
- `pkai::codec`: Canonical `singles_63` preview (`0..120`, canonical `60`) & battle (`0..16`) codecs + multi-mode `pkai_to_showdown_choice` (`Move`, `Switch`, `Revive`, `Struggle`, `Noop`, Doubles `Joint`).
- `pkai::ps_adapter`: Pure stateful `ShowdownAdapter` translating Pokémon Showdown protocol logs + `|request|` JSON into canonical viewer-isolated `Vec<PkAIEvent>` and Showdown choice strings.
- `pkai::io`: Streaming `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz` reader/writer.

## Quick Check

```bash
cargo test
```

See [docs/pkai_spec.md](docs/pkai_spec.md) for the complete protocol specification.
