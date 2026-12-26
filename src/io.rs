//! Pure `.pkai.jsonl`, `.pkai.jsonl.zst`, and `.pkai.jsonl.gz` event stream I/O.
//! Strictly bound-checks every event via `EventExt` deserialization.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::event::{EventExt, PkAIEvent};

/// Write typed `PkAIEvent`s to `.pkai.jsonl`, `.pkai.jsonl.zst`, or `.pkai.jsonl.gz`.
pub fn write_events_file(path: &Path, events: &[PkAIEvent]) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
        }
    }
    let file =
        File::create(path).map_err(|e| format!("failed to create {}: {e}", path.display()))?;
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    let write_all = |mut w: Box<dyn Write>| -> Result<usize, String> {
        for ev in events {
            serde_json::to_writer(&mut w, ev).map_err(|e| format!("serialize error: {e}"))?;
            w.write_all(b"\n")
                .map_err(|e| format!("write error: {e}"))?;
        }
        w.flush().map_err(|e| format!("flush error: {e}"))?;
        Ok(events.len())
    };

    match ext {
        "zst" => {
            let enc = zstd::stream::write::Encoder::new(file, 3)
                .map_err(|e| format!("zstd encoder init failed: {e}"))?
                .auto_finish();
            write_all(Box::new(BufWriter::new(enc)))
        }
        "gz" => {
            let enc = GzEncoder::new(file, Compression::fast());
            write_all(Box::new(BufWriter::new(enc)))
        }
        _ => write_all(Box::new(BufWriter::new(file))),
    }
}

/// Read and strictly bound-check `PkAIEvent`s from `.pkai.jsonl`, `.pkai.jsonl.zst`, or `.pkai.jsonl.gz`.
pub fn read_events_file(path: &Path) -> Result<Vec<PkAIEvent>, String> {
    let file = File::open(path).map_err(|e| format!("failed to open {}: {e}", path.display()))?;
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    let reader: Box<dyn BufRead> = match ext {
        "zst" => {
            let dec = zstd::stream::read::Decoder::new(file)
                .map_err(|e| format!("zstd decoder init failed: {e}"))?;
            Box::new(BufReader::new(dec))
        }
        "gz" => Box::new(BufReader::new(GzDecoder::new(file))),
        _ => Box::new(BufReader::new(file)),
    };

    let mut events = Vec::new();
    for (line_no, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read error at line {}: {e}", line_no + 1))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ext_ev: EventExt = serde_json::from_str(trimmed).map_err(|e| {
            format!(
                "PkAI parse error at {}:{}: {e}",
                path.display(),
                line_no + 1
            )
        })?;
        events.push(ext_ev.event);
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{PkAIAction, Viewer, PKAI_VERSION};
    use crate::ruleset::RulesetSpec;

    #[test]
    fn roundtrip_jsonl_zst_and_gz() {
        let events = vec![
            PkAIEvent::StartBattle {
                pkai_version: PKAI_VERSION.to_string(),
                format_id: "gen9championsbssregmd".to_string(),
                game_type: "singles".to_string(),
                active_slots: 1,
                team_size: 6,
                bring_size: 3,
                open_team_sheets: false,
                ruleset: RulesetSpec::default(),
                viewer: Viewer::P1,
                seed: None,
            },
            PkAIEvent::Choice {
                actor: 0,
                action: PkAIAction::TeamSelect {
                    order: vec![0, 2, 4],
                },
            },
            PkAIEvent::Turn { turn: 1 },
            PkAIEvent::EndBattle {
                winner: Some(0),
                turns: 1,
                reason: "ko".to_string(),
            },
        ];

        let dir = std::env::temp_dir().join("pkai_io_unit_test");
        for ext in ["pkai.jsonl", "pkai.jsonl.zst", "pkai.jsonl.gz"] {
            let p = dir.join(format!("sample.{ext}"));
            let n = write_events_file(&p, &events).unwrap();
            assert_eq!(n, events.len());
            let loaded = read_events_file(&p).unwrap();
            assert_eq!(loaded, events);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
