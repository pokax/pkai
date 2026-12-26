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
//! - Streaming `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz` event I/O (`io::*`).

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
