//! `pkai` — PkAI v2.0 Multi-Mode & Multi-Ruleset Pokémon AI Protocol.
//!
//! Pure, zero-simulator-dependency Rust crate (modeled after Equim-chan/Mortal's
//! `libriichi/src/mjai`) providing:
//! - Self-describing ruleset descriptors (`ruleset::RulesetSpec`, `FormatShape`, `StatSystem`,
//!   `StatusRuleset`, `GimmickRule`, `PpRuleset`).
//! - Deserialization-time bound-checked events & actions (`event::PkAIEvent`, `PkAIAction`,
//!   `SlotRequest`, `ActionCandidate`, `EventExt`, `Metadata`).
//! - Strict CTS viewer-isolation filtering & auditing (`filter_event_for_viewer`,
//!   `filter_event_for_viewer_with_ruleset`, `validate_viewer_isolation`).
//! - Quantized action codecs & Showdown choice formatting (`codec::*`).
//! - Pure bidirectional Pokémon Showdown protocol translator (`ps_adapter::ShowdownAdapter`).
//! - Native Rust `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz` event I/O (`io::*`).
//!
//! # Example
//!
//! ```rust
//! use pkai::{
//!     pkai_to_showdown_choice, validate_viewer_isolation, GimmickChoice, PkAIAction,
//!     RulesetSpec, ShowdownAdapter, TargetSlot, Viewer,
//! };
//!
//! let mut adapter = ShowdownAdapter::new(
//!     0,
//!     "gen9championsbssregmd",
//!     false,
//!     3,
//!     1,
//!     RulesetSpec::default(),
//! )
//! .unwrap();
//!
//! let ps_logs: Vec<String> = [
//!     "|poke|p1|Lucario, L50, M",
//!     "|poke|p2|Garchomp, L50, F",
//!     "|teampreview|3",
//!     "|switch|p1a: Lucario|Lucario, L50, M|147/147",
//!     "|switch|p2a: Garchomp|Garchomp, L50, F|100/100",
//!     "|turn|1",
//! ]
//! .iter()
//! .map(|s| s.to_string())
//! .collect();
//!
//! let events = adapter.parse_protocol(&ps_logs, None).unwrap();
//! assert!(validate_viewer_isolation(&events, Viewer::P1).is_empty());
//!
//! let action = PkAIAction::Move {
//!     slot: 0,
//!     move_slot: 1,
//!     gimmick: GimmickChoice::Mega,
//!     target: TargetSlot::None,
//! };
//! assert_eq!(pkai_to_showdown_choice(&action, &[0, 2, 4]).unwrap(), "move 2 mega");
//! ```

pub mod codec;
pub mod event;
pub mod io;
pub mod ps_adapter;
pub mod ruleset;

pub use codec::{
    decode_singles_battle_action, decode_singles_battle_action_with_gimmick,
    decode_singles_preview_action, encode_singles_battle_action, is_canonical_preview_60,
    order_to_preview_index, pkai_to_showdown_choice, preview_index_to_order,
};
pub use event::{
    filter_event_for_viewer, filter_event_for_viewer_with_ruleset, public_hp_fraction,
    public_hp_fraction_for_ruleset, validate_viewer_isolation, ActionCandidate, EventExt,
    EventWithCanAct, GimmickChoice, ItemState, Metadata, Phase, PkAIAction, PkAIEvent, PreviewMon,
    SlotRequest, TargetRef, TargetSlot, Viewer, ACT_MEGA_MOVE_BASE, ACT_MOVE_BASE, ACT_NOOP,
    ACT_STRUGGLE, ACT_SWITCH_BASE, BATTLE_ACTION_DIM, PKAI_VERSION, PREVIEW_ACTION_DIM,
};
pub use io::{read_events_file, write_events_file};
pub use ps_adapter::{to_id, ShowdownAdapter};
pub use ruleset::{FormatShape, GimmickRule, PpRuleset, RulesetSpec, StatSystem, StatusRuleset};
