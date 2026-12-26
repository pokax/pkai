//! `pkai` — **PkAI v3.0** Strongly-Typed, Multi-Mode, Full-Information Pokémon AI Protocol.
//!
//! Pure, zero-simulator-dependency Rust crate (modeled after Equim-chan/Mortal's
//! `libriichi/src/mjai`) providing:
//! - Structured zero-dependency error handling (`error::PkAIError`, `Result`).
//! - Construction-time & deserialization-time bounded value types (`types::Side`, `Slot`, `MonId`,
//!   `MoveSlot`, `BoostStage`) and canonical closed-domain enums (`GameType`, `Gender`, `MajorStatus`,
//!   `Weather`, `Terrain`, `StatStage`, `PokeType`, `EndReason`) preventing dialect splits.
//! - Orthogonal self-describing ruleset descriptors (`ruleset::RulesetSpec`, `FormatShape`,
//!   `StatSystem`, `StatusRuleset`, `HpRounding`, `GimmickRule`, `PpRuleset`, `PrngAlgorithm`).
//! - Multi-mode, full-information events & actions (`event::PkAIEvent`, `PkAIAction`, `SlotRequest`,
//!   `ActionCandidate`, `EventExt`, `Metadata`) with complete viewer projection & CTS/OTS auditing
//!   (`filter_event_for_viewer`, `validate_viewer_isolation`).
//! - Modular O(1) quantized action codecs (`codec::singles_63`, `codec::doubles_64`) and Showdown
//!   choice formatting (`codec::pkai_to_showdown_choice`).
//! - Pure bidirectional Pokémon Showdown translator (`ps_adapter::ShowdownAdapter`) supporting
//!   Singles, Doubles, Champions Mega/Mega-Z, SV Tera, SwSh Dynamax, VGC OTS `|showteam|`,
//!   Illusion `|replace|`, Revival Blessing, and Transform.
//! - Explicit error-checked streaming & file I/O for `.pkai.jsonl`, `.pkai.jsonl.zst`, and
//!   `.pkai.jsonl.gz` (`io::*`).
//!
//! # Example
//!
//! ```rust
//! use pkai::{
//!     pkai_to_showdown_choice, validate_viewer_isolation, FormatShape, GimmickChoice, MonId,
//!     MoveSlot, PkAIAction, RulesetSpec, ShowdownAdapter, Side, Slot, TargetSlot, Viewer,
//! };
//!
//! let mut adapter = ShowdownAdapter::new(
//!     Side::P1,
//!     "gen9championsbssregmd",
//!     false,
//!     FormatShape::SINGLES_63,
//!     RulesetSpec::champions_reg_md(),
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
//!     slot: Slot::A,
//!     move_slot: MoveSlot::new(1).unwrap(),
//!     gimmick: GimmickChoice::Mega,
//!     target: TargetSlot::None,
//! };
//! let party = [MonId::new(0).unwrap(), MonId::new(2).unwrap(), MonId::new(4).unwrap()];
//! assert_eq!(pkai_to_showdown_choice(&action, &party).unwrap(), "move 2 mega");
//! ```

pub mod codec;
pub mod error;
pub mod event;
pub mod io;
pub mod ps_adapter;
pub mod ruleset;
pub mod types;

pub use codec::pkai_to_showdown_choice;
pub use error::{PkAIError, Result};
pub use event::{
    filter_event_for_viewer, public_hp_fraction, validate_viewer_isolation, ActionCandidate,
    EventExt, EventWithCanAct, GimmickChoice, ItemState, Metadata, Phase, PkAIAction, PkAIEvent,
    PreviewMon, SlotRequest, TargetRef, TargetSlot, Viewer, PKAI_VERSION,
};
pub use io::{
    read_events, read_events_ext, read_events_ext_file, read_events_file, read_events_iter,
    write_events, write_events_ext, write_events_ext_file, write_events_file, EventReader,
};
pub use ps_adapter::ShowdownAdapter;
pub use ruleset::{
    FormatShape, GimmickRule, HpRounding, PpRuleset, PrngAlgorithm, RulesetSpec, StatSystem,
    StatusRuleset,
};
pub use types::{
    target_mask, to_id, BoostStage, EndReason, GameType, Gender, MajorStatus, MonId, MoveSlot,
    PokeType, Side, Slot, StatStage, Terrain, Weather,
};
