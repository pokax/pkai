# Contributing to `pokax/pkai`

This repository follows the shared **`pokax` organization standards** defined in [`pokax/.github/STANDARDS.md`](https://github.com/pokax/.github/blob/main/STANDARDS.md) (Conventional Commits, `rustfmt`, `clippy -D warnings`, Husky + Commitlint hooks, and reusable org CI + standards drift check).

## Local Hooks

```bash
# Optional locally (requires Node.js >= 20); enforced unconditionally in CI
npm install
```

- `pre-commit`: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`
- `commit-msg`: `commitlint --edit "$1"`
- `pre-push`: `cargo test --all-targets`, `cargo test --doc`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`

## Recommended Commit Scopes

`event`, `codec`, `adapter`, `io`, `ruleset`, `spec`, `ci`

## Repository-Specific Rules

- **Zero simulator dependencies**: `pkai` must depend only on serialization and compression crates (`serde`, `serde_json`, `zstd`, `flate2`). Never import game-specific dex tables, trackers, engines, or Python bindings here.
- **Additive schema evolution**: New optional fields on `PkAIEvent` / `SlotRequest` / `PreviewMon` must use `#[serde(default)]` so older `.pkai.jsonl(.zst)` archives remain readable.
- **Viewer isolation invariant**: Any new private field or event must be explicitly handled in `filter_event_for_viewer_with_ruleset` and audited by `validate_viewer_isolation`.
- **Package purity**: Verify `cargo package --list` excludes dev/CI files before tagging a release.
- **Tests required**: Every protocol tag or Showdown adapter change must include a deterministic unit test in `src/`.
