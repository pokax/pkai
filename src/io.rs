//! Streaming & file I/O for `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz`.
//!
//! - Uses direct `PkAIEvent` deserialization on the default path (zero `#[serde(flatten)]` overhead).
//! - Provides separate `*_ext` helpers for `EventExt` telemetry archives.
//! - Explicitly finishes and flushes both `zstd` and `gzip` encoders so trailer/flush I/O errors
//!   are never silently swallowed on `Drop`.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::{PkAIError, Result};
use crate::event::{EventExt, PkAIEvent};

/// Streaming lazy iterator over newline-delimited `PkAIEvent` JSON objects.
pub struct EventReader<R: BufRead> {
    reader: R,
    buf: String,
    line_no: usize,
    source_name: String,
}

impl<R: BufRead> EventReader<R> {
    pub fn new(reader: R) -> Self {
        Self::with_source_name(reader, "<stream>")
    }

    pub fn with_source_name(reader: R, source_name: impl Into<String>) -> Self {
        Self {
            reader,
            buf: String::new(),
            line_no: 0,
            source_name: source_name.into(),
        }
    }
}

impl<R: BufRead> Iterator for EventReader<R> {
    type Item = Result<PkAIEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            self.buf.clear();
            match self.reader.read_line(&mut self.buf) {
                Ok(0) => return None,
                Ok(_) => {
                    self.line_no += 1;
                    let trimmed = self.buf.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let ev: PkAIEvent = match serde_json::from_str(trimmed) {
                        Ok(e) => e,
                        Err(e) => {
                            return Some(Err(PkAIError::Json {
                                context: format!(
                                    "PkAI parse error at {}:{}",
                                    self.source_name, self.line_no
                                ),
                                source: e,
                            }));
                        }
                    };
                    if let Err(err) = ev.validate() {
                        return Some(Err(err));
                    }
                    return Some(Ok(ev));
                }
                Err(e) => {
                    return Some(Err(PkAIError::Io {
                        context: format!("read error at {}:{}", self.source_name, self.line_no + 1),
                        source: e,
                    }));
                }
            }
        }
    }
}

fn write_jsonl_slice<T: Serialize, W: Write>(mut writer: W, items: &[T]) -> Result<usize> {
    for item in items {
        serde_json::to_writer(&mut writer, item).map_err(|e| PkAIError::Json {
            context: "PkAI serialize error".to_string(),
            source: e,
        })?;
        writer.write_all(b"\n").map_err(|e| PkAIError::Io {
            context: "PkAI write error".to_string(),
            source: e,
        })?;
    }
    writer.flush().map_err(|e| PkAIError::Io {
        context: "PkAI flush error".to_string(),
        source: e,
    })?;
    Ok(items.len())
}

fn read_jsonl_vec<T: DeserializeOwned, R: BufRead>(
    mut reader: R,
    source_name: &str,
) -> Result<Vec<T>> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut line_no = 0usize;
    loop {
        buf.clear();
        let n = reader.read_line(&mut buf).map_err(|e| PkAIError::Io {
            context: format!("read error at {source_name}:{}", line_no + 1),
            source: e,
        })?;
        if n == 0 {
            break;
        }
        line_no += 1;
        let trimmed = buf.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item: T = serde_json::from_str(trimmed).map_err(|e| PkAIError::Json {
            context: format!("PkAI parse error at {source_name}:{line_no}"),
            source: e,
        })?;
        out.push(item);
    }
    Ok(out)
}

/// Write typed `PkAIEvent`s to any `Write` stream as JSONL.
pub fn write_events<W: Write>(writer: W, events: &[PkAIEvent]) -> Result<usize> {
    write_jsonl_slice(writer, events)
}

/// Read and validate `PkAIEvent`s from any `BufRead` stream (zero `#[serde(flatten)]` overhead).
pub fn read_events<R: BufRead>(reader: R) -> Result<Vec<PkAIEvent>> {
    EventReader::new(reader).collect()
}

/// Create a lazy streaming `Iterator<Item = Result<PkAIEvent>>` over any `BufRead` stream.
pub fn read_events_iter<R: BufRead>(reader: R) -> EventReader<R> {
    EventReader::new(reader)
}

/// Write `EventExt` records (with optional `Metadata`) to any `Write` stream as JSONL.
pub fn write_events_ext<W: Write>(writer: W, events: &[EventExt]) -> Result<usize> {
    write_jsonl_slice(writer, events)
}

/// Read `EventExt` records (with optional `Metadata`) from any `BufRead` stream.
pub fn read_events_ext<R: BufRead>(reader: R) -> Result<Vec<EventExt>> {
    let items: Vec<EventExt> = read_jsonl_vec(reader, "<stream>")?;
    for ext in &items {
        ext.event.validate()?;
    }
    Ok(items)
}

fn write_slice_file<T: Serialize>(path: &Path, items: &[T]) -> Result<usize> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| PkAIError::Io {
                context: format!("failed to create dir {}", parent.display()),
                source: e,
            })?;
        }
    }
    let file = File::create(path).map_err(|e| PkAIError::Io {
        context: format!("failed to create {}", path.display()),
        source: e,
    })?;
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext {
        "zst" => {
            let mut enc =
                zstd::stream::write::Encoder::new(BufWriter::new(file), 3).map_err(|e| {
                    PkAIError::Io {
                        context: "zstd encoder init failed".to_string(),
                        source: e,
                    }
                })?;
            let count = write_jsonl_slice(&mut enc, items)?;
            let mut inner = enc.finish().map_err(|e| PkAIError::Io {
                context: format!("zstd finish failed for {}", path.display()),
                source: e,
            })?;
            inner.flush().map_err(|e| PkAIError::Io {
                context: format!("flush failed for {}", path.display()),
                source: e,
            })?;
            Ok(count)
        }
        "gz" => {
            let mut enc = GzEncoder::new(BufWriter::new(file), Compression::fast());
            let count = write_jsonl_slice(&mut enc, items)?;
            let mut inner = enc.finish().map_err(|e| PkAIError::Io {
                context: format!("gzip finish failed for {}", path.display()),
                source: e,
            })?;
            inner.flush().map_err(|e| PkAIError::Io {
                context: format!("flush failed for {}", path.display()),
                source: e,
            })?;
            Ok(count)
        }
        _ => write_jsonl_slice(BufWriter::new(file), items),
    }
}

fn open_file_reader(path: &Path) -> Result<Box<dyn BufRead>> {
    let file = File::open(path).map_err(|e| PkAIError::Io {
        context: format!("failed to open {}", path.display()),
        source: e,
    })?;
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    match ext {
        "zst" => {
            let dec = zstd::stream::read::Decoder::new(file).map_err(|e| PkAIError::Io {
                context: "zstd decoder init failed".to_string(),
                source: e,
            })?;
            Ok(Box::new(BufReader::new(dec)))
        }
        "gz" => Ok(Box::new(BufReader::new(GzDecoder::new(file)))),
        _ => Ok(Box::new(BufReader::new(file))),
    }
}

/// Write typed `PkAIEvent`s to `.pkai.jsonl`, `.pkai.jsonl.zst`, or `.pkai.jsonl.gz`.
pub fn write_events_file(path: &Path, events: &[PkAIEvent]) -> Result<usize> {
    write_slice_file(path, events)
}

/// Read and strictly validate `PkAIEvent`s from `.pkai.jsonl`, `.pkai.jsonl.zst`, or `.pkai.jsonl.gz`.
pub fn read_events_file(path: &Path) -> Result<Vec<PkAIEvent>> {
    let reader = open_file_reader(path)?;
    EventReader::with_source_name(reader, path.display().to_string()).collect()
}

/// Write `EventExt` records (with optional `Metadata`) to `.pkai.jsonl(.zst|.gz)`.
pub fn write_events_ext_file(path: &Path, events: &[EventExt]) -> Result<usize> {
    write_slice_file(path, events)
}

/// Read `EventExt` records (with optional `Metadata`) from `.pkai.jsonl(.zst|.gz)`.
pub fn read_events_ext_file(path: &Path) -> Result<Vec<EventExt>> {
    let reader = open_file_reader(path)?;
    let items: Vec<EventExt> = read_jsonl_vec(reader, &path.display().to_string())?;
    for ext in &items {
        ext.event.validate()?;
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Metadata, PkAIAction, Viewer, PKAI_VERSION};
    use crate::ruleset::{FormatShape, RulesetSpec};
    use crate::types::{EndReason, GameType, MonId, Side};

    #[test]
    fn roundtrip_jsonl_zst_gz_and_streaming() {
        let events = vec![
            PkAIEvent::StartBattle {
                pkai_version: PKAI_VERSION.to_string(),
                format_id: "gen9championsbssregmd".to_string(),
                game_type: GameType::Singles,
                shape: FormatShape::SINGLES_63,
                open_team_sheets: false,
                ruleset: RulesetSpec::default(),
                viewer: Viewer::P1,
                seed: None,
            },
            PkAIEvent::Choice {
                actor: Side::P1,
                action: PkAIAction::TeamSelect {
                    order: vec![
                        MonId::new(0).unwrap(),
                        MonId::new(2).unwrap(),
                        MonId::new(4).unwrap(),
                    ],
                },
            },
            PkAIEvent::Turn { turn: 1 },
            PkAIEvent::EndBattle {
                winner: Some(Side::P1),
                turns: 1,
                reason: EndReason::Ko,
            },
        ];

        // In-memory stream roundtrip
        let mut buf = Vec::new();
        assert_eq!(write_events(&mut buf, &events).unwrap(), events.len());
        let streamed: Vec<PkAIEvent> = read_events_iter(buf.as_slice())
            .collect::<Result<_>>()
            .unwrap();
        assert_eq!(streamed, events);

        // File roundtrip across plain, zst, gz
        let dir = std::env::temp_dir().join("pkai_io_v3_unit_test");
        for ext in ["pkai.jsonl", "pkai.jsonl.zst", "pkai.jsonl.gz"] {
            let p = dir.join(format!("sample.{ext}"));
            assert_eq!(write_events_file(&p, &events).unwrap(), events.len());
            assert_eq!(read_events_file(&p).unwrap(), events);
        }

        // EventExt roundtrip with arbitrary-width hex mask
        let ext_events = vec![EventExt {
            event: PkAIEvent::Turn { turn: 2 },
            meta: Some(Metadata {
                value: Some(0.75),
                mask_hex: Some("ffffffffffffffffffffffffffffff".to_string()),
                ..Default::default()
            }),
        }];
        let p_ext = dir.join("sample_ext.pkai.jsonl.zst");
        assert_eq!(
            write_events_ext_file(&p_ext, &ext_events).unwrap(),
            ext_events.len()
        );
        assert_eq!(read_events_ext_file(&p_ext).unwrap(), ext_events);

        let _ = fs::remove_dir_all(&dir);
    }
}
