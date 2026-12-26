//! Structured error type for `pkai` (zero external dependencies).

use std::fmt;
use std::io;

/// Unified error type returned across `pkai` parsing, validation, translation, and I/O.
#[derive(Debug)]
pub enum PkAIError {
    /// A bounded protocol index or stage fell outside its legal domain.
    OutOfRange {
        field: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },
    /// An unrecognized variant or identifier was supplied for a closed enum.
    InvalidVariant { field: &'static str, value: String },
    /// A format shape or ruleset specification is internally inconsistent.
    InvalidFormat(String),
    /// A candidate action violates phase, slot, target, or joint legality rules.
    InvalidAction(String),
    /// A protocol chunk or Showdown payload could not be translated.
    InvalidProtocol(String),
    /// JSON serialization or deserialization failed.
    Json {
        context: String,
        source: serde_json::Error,
    },
    /// Stream or file I/O (including compression framing/flush) failed.
    Io { context: String, source: io::Error },
}

/// Convenience alias used across `pkai`.
pub type Result<T> = std::result::Result<T, PkAIError>;

impl fmt::Display for PkAIError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange {
                field,
                value,
                min,
                max,
            } => write!(
                f,
                "out-of-range {field} value {value}, expected {min}..={max}"
            ),
            Self::InvalidVariant { field, value } => {
                write!(f, "invalid {field} '{value}'")
            }
            Self::InvalidFormat(msg) => write!(f, "invalid format: {msg}"),
            Self::InvalidAction(msg) => write!(f, "invalid action: {msg}"),
            Self::InvalidProtocol(msg) => write!(f, "invalid protocol: {msg}"),
            Self::Json { context, source } => write!(f, "{context}: {source}"),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for PkAIError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json { source, .. } => Some(source),
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
