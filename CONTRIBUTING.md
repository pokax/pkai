# Contributing to `pokax/pkai`

This repository follows the shared **`pokax` organization engineering standards** (`rustfmt`, `clippy -D warnings`, Conventional Commits via Husky + Commitlint, and GitHub Actions CI).

## 1. Local Setup

```bash
# Install Husky Git hooks + commitlint (requires Node.js >= 20)
npm install
# or: pnpm install
```

Installing dev dependencies activates three Git hooks under `.husky/`:

| Hook | Runs | Purpose |
|---|---|---|
| `pre-commit` | `cargo fmt --all -- --check` + `cargo clippy --all-targets -- -D warnings` | Formatting and zero-warning lints |
| `commit-msg` | `commitlint --edit "$1"` | Enforces Conventional Commits |
| `pre-push` | `cargo test --all-targets`, `cargo test --doc`, `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` | Full test and rustdoc gate |

## 2. Commit Convention

All commits must follow [Conventional Commits](https://www.conventionalcommits.org/):

```text
<type>(<optional-scope>): <short imperative summary>
```

- **Allowed types**: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`
- **Recommended scopes for `pkai`**: `event`, `codec`, `adapter`, `io`, `ruleset`, `spec`, `ci`
- **Header length**: ≤ 100 characters

Examples:
- `feat(event): add MoveSetChange event for Transform and Imposter`
- `fix(adapter): preserve item_consumed across follow-up heal tags`
- `docs(spec): clarify Champions vs Gen9Mainline public HP rounding`

## 3. Protocol Compatibility Rules

- **Zero simulator dependencies**: `pkai` must depend only on serialization and compression crates (`serde`, `serde_json`, `zstd`, `flate2`). Never import game-specific dex tables, trackers, engines, or Python bindings here.
- **Additive schema evolution**: New optional fields on `PkAIEvent` / `SlotRequest` / `PreviewMon` must use `#[serde(default)]` so older `.pkai.jsonl(.zst)` archives remain readable.
- **Viewer isolation invariant**: Any new private field or event must be explicitly handled in `filter_event_for_viewer_with_ruleset` and audited by `validate_viewer_isolation`.
- **Tests required**: Every protocol tag or Showdown adapter change must include a deterministic unit test in `src/`.
