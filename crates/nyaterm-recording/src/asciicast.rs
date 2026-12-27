//! Streaming reader for asciinema cast files.
//!
//! The reader deliberately keeps the event payload as text. This matches the
//! v3 cast contract and lets callers preserve unknown event types for audit
//! views while the terminal playback path handles only output and resize
//! events. Compressed casts are decoded as a stream and are never loaded into
//! memory in full.

use nyaterm_terminal::playback::PlaybackTextFilter;
use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AsciicastError {
    #[error("failed to open cast file {path}: {source}")]
    Open { path: PathBuf, source: io::Error },
    #[error("failed to read cast file: {0}")]
    Io(#[from] io::Error),
    #[error("invalid asciicast header: {0}")]
    Header(String),
    #[error("invalid asciicast event: {0}")]
    Event(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AsciicastTerm {
    pub cols: u16,
    pub rows: u16,
    pub term_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AsciicastHeader {
    pub version: u8,
    pub term: AsciicastTerm,
    pub timestamp: Option<i64>,
    pub title: Option<String>,
    pub tags: Vec<String>,
    /// Header fields unknown to this version are preserved for callers that
    /// need to round-trip or display metadata from newer asciinema versions.
    pub extra: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AsciicastEvent {
    /// Absolute time since the start of the recording.
    pub at: Duration,
    /// `o`, `i`, `r`, `m`, or an event type introduced by a newer writer.
    pub code: String,
    pub data: String,
    /// Additional event fields from newer cast versions.
    pub extra: Vec<Value>,
    /// Original JSON payload, retained when a future event uses an object or
    /// another value instead of the text payload used by v3 output/input.
    pub raw_data: Value,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AsciicastMetadata {
    pub duration: Duration,
    pub event_count: u64,
    pub output_bytes: u64,
    pub input_bytes: u64,
    pub has_resize: bool,
    pub has_binary_graphics: bool,
}

pub struct AsciicastReader {
    source: Box<dyn BufRead + Send>,
    header: AsciicastHeader,
    elapsed: Duration,
    line: Vec<u8>,
}

const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const MAX_GEOMETRY: u64 = 2048;
const MAX_CELLS: u32 = 512 * 1024;
const MAX_EVENT_SECONDS: f64 = 366.0 * 24.0 * 60.0 * 60.0;

impl std::fmt::Debug for AsciicastReader {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AsciicastReader")
            .field("version", &self.header.version)
            .field("elapsed", &self.elapsed)
            .finish_non_exhaustive()
    }
}

impl AsciicastReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AsciicastError> {
        let path = path.as_ref();
        let file = File::open(path).map_err(|source| AsciicastError::Open {
            path: path.to_path_buf(),
            source,
        })?;
        if path.extension().is_some_and(|extension| extension == "zst") {
            let mut decoder = zstd::stream::read::Decoder::new(file)?;
            decoder.window_log_max(25)?;
            Self::from_reader(BufReader::new(decoder))
        } else {
            Self::from_reader(BufReader::new(file))
        }
    }

    pub fn from_reader<R>(reader: R) -> Result<Self, AsciicastError>
    where
        R: BufRead + Send + 'static,
    {
        let mut source: Box<dyn BufRead + Send> = Box::new(reader);
        let mut line = Vec::new();
        read_line_limited(&mut source, &mut line, true)?;
        if line.iter().all(u8::is_ascii_whitespace) {
            return Err(AsciicastError::Header("missing header".into()));
        }
        let value: Value = serde_json::from_slice(&line)
            .map_err(|error| AsciicastError::Header(error.to_string()))?;
        let object = value
            .as_object()
            .ok_or_else(|| AsciicastError::Header("header must be a JSON object".into()))?;
        let version = object
            .get("version")
            .and_then(Value::as_u64)
            .ok_or_else(|| AsciicastError::Header("missing version".into()))?;
        let version = u8::try_from(version)
            .map_err(|_| AsciicastError::Header("version is out of range".into()))?;
        if !matches!(version, 2 | 3) {
            return Err(AsciicastError::Header(format!(
                "unsupported asciicast version {version}"
            )));
        }
        // v3 stores terminal geometry under `term`. v2 uses top-level
        // `width`/`height`, so accept both for external cast compatibility.
        let term_value = object.get("term").and_then(Value::as_object);
        let cols = term_value
            .and_then(|term| term.get("cols"))
            .or_else(|| object.get("width"))
            .and_then(Value::as_u64)
            .filter(|value| (1..=MAX_GEOMETRY).contains(value))
            .and_then(|value| u16::try_from(value).ok())
            .ok_or_else(|| AsciicastError::Header("invalid term.cols".into()))?;
        let rows = term_value
            .and_then(|term| term.get("rows"))
            .or_else(|| object.get("height"))
            .and_then(Value::as_u64)
            .filter(|value| (1..=MAX_GEOMETRY).contains(value))
            .and_then(|value| u16::try_from(value).ok())
            .ok_or_else(|| AsciicastError::Header("invalid term.rows".into()))?;
        if u32::from(cols) * u32::from(rows) > MAX_CELLS {
            return Err(AsciicastError::Header("terminal grid too large".into()));
        }
        let title = object
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let tags = object
            .get("tags")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let timestamp = object.get("timestamp").and_then(Value::as_i64);
        let term_type = term_value
            .and_then(|term| term.get("type"))
            .and_then(Value::as_str)
            .or_else(|| {
                object
                    .get("env")
                    .and_then(Value::as_object)
                    .and_then(|env| env.get("TERM"))
                    .and_then(Value::as_str)
            })
            .map(str::to_owned);
        let mut extra = value
            .as_object()
            .map(|object| {
                object
                    .iter()
                    .filter_map(|(key, value)| {
                        if matches!(
                            key.as_str(),
                            "version" | "term" | "timestamp" | "title" | "tags"
                        ) {
                            None
                        } else {
                            Some((key.clone(), value.clone()))
                        }
                    })
                    .collect::<serde_json::Map<_, _>>()
            })
            .map(Value::Object)
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        if let Some(term) = term_value {
            let term_extra = term
                .iter()
                .filter_map(|(key, value)| {
                    (!matches!(key.as_str(), "cols" | "rows" | "type"))
                        .then_some((key.clone(), value.clone()))
                })
                .collect::<serde_json::Map<_, _>>();
            if !term_extra.is_empty() {
                extra["term"] = Value::Object(term_extra);
            }
        }
        Ok(Self {
            source,
            header: AsciicastHeader {
                version,
                term: AsciicastTerm {
                    cols,
                    rows,
                    term_type,
                },
                timestamp,
                title,
                tags,
                extra,
            },
            elapsed: Duration::ZERO,
            line: Vec::new(),
        })
    }

    pub fn header(&self) -> &AsciicastHeader {
        &self.header
    }

    pub fn next_event(&mut self) -> Result<Option<AsciicastEvent>, AsciicastError> {
        read_line_limited(&mut self.source, &mut self.line, false)?;
        if self.line.is_empty() {
            return Ok(None);
        }
        let value: Value = serde_json::from_slice(&self.line)
            .map_err(|error| AsciicastError::Event(error.to_string()))?;
        let values = value
            .as_array()
            .ok_or_else(|| AsciicastError::Event("event must be a JSON array".into()))?;
        if values.len() < 3 {
            return Err(AsciicastError::Event(
                "event must contain interval, code and data".into(),
            ));
        }
        let seconds = values[0]
            .as_f64()
            .filter(|value| value.is_finite() && (0.0..=MAX_EVENT_SECONDS).contains(value))
            .ok_or_else(|| AsciicastError::Event("invalid event timestamp/interval".into()))?;
        let code = values[1]
            .as_str()
            .ok_or_else(|| AsciicastError::Event("event code must be a string".into()))?;
        if matches!(code, "o" | "i" | "r" | "m") && !values[2].is_string() {
            return Err(AsciicastError::Event("expected text payload".into()));
        }
        let raw_data = values[2].clone();
        let data = raw_data.as_str().map_or_else(
            || serde_json::to_string(&raw_data).unwrap_or_default(),
            str::to_owned,
        );
        let timestamp = Duration::try_from_secs_f64(seconds)
            .map_err(|_| AsciicastError::Event("event time is out of range".into()))?;
        self.elapsed = if self.header.version == 2 {
            if timestamp < self.elapsed {
                return Err(AsciicastError::Event(
                    "v2 event timestamps must be non-decreasing".into(),
                ));
            }
            timestamp
        } else {
            self.elapsed
                .checked_add(timestamp)
                .ok_or_else(|| AsciicastError::Event("event timeline is out of range".into()))?
        };
        if code == "r" {
            parse_resize(&data)?;
        }
        Ok(Some(AsciicastEvent {
            at: self.elapsed,
            code: code.to_owned(),
            data,
            extra: values.iter().skip(3).cloned().collect(),
            raw_data,
        }))
    }

    pub fn scan_metadata(mut self) -> Result<AsciicastMetadata, AsciicastError> {
        let mut metadata = AsciicastMetadata::default();
        let mut filter = PlaybackTextFilter::default();
        while let Some(event) = self.next_event()? {
            metadata.event_count = metadata.event_count.saturating_add(1);
            metadata.duration = event.at;
            match event.code.as_str() {
                "o" => {
                    metadata.output_bytes = metadata
                        .output_bytes
                        .saturating_add(event.data.len() as u64);
                    if !metadata.has_binary_graphics {
                        filter.push(&event.data);
                        metadata.has_binary_graphics = filter.saw_binary_graphics();
                    }
                }
                "i" => {
                    metadata.input_bytes =
                        metadata.input_bytes.saturating_add(event.data.len() as u64);
                }
                "r" => metadata.has_resize = true,
                _ => {}
            }
        }
        Ok(metadata)
    }
}

fn read_line_limited(
    source: &mut dyn BufRead,
    line: &mut Vec<u8>,
    header: bool,
) -> Result<(), AsciicastError> {
    line.clear();
    let limit = if header { 256 * 1024 } else { MAX_LINE_BYTES };
    Read::take(source, limit as u64 + 1).read_until(b'\n', line)?;
    if line.len() > limit {
        return Err(if header {
            AsciicastError::Header("header too large".into())
        } else {
            AsciicastError::Event("event too large".into())
        });
    }
    Ok(())
}

pub fn parse_resize(data: &str) -> Result<(u16, u16), AsciicastError> {
    let invalid = || AsciicastError::Event("invalid resize geometry".into());
    let (cols, rows) = data.split_once('x').ok_or_else(invalid)?;
    let parse = |s: &str| {
        s.parse::<u16>()
            .ok()
            .filter(|n| (1..=MAX_GEOMETRY).contains(&u64::from(*n)))
            .ok_or_else(invalid)
    };
    let (cols, rows) = (parse(cols)?, parse(rows)?);
    if u32::from(cols) * u32::from(rows) > MAX_CELLS {
        return Err(invalid());
    }
    Ok((cols, rows))
}

#[cfg(test)]
mod tests {
    use super::AsciicastReader;
    use std::io::Cursor;
    use std::time::Duration;

    #[test]
    fn reads_v3_events_and_preserves_unknown_codes() {
        let source = concat!(
            "{\"version\":3,\"term\":{\"cols\":80,\"rows\":24,\"type\":\"xterm\",\"futureTerm\":true},\"future\":true}\n",
            "[0,\"o\",\"hello\"]\n",
            "[0.125,\"m\",\"marker\"]\n",
            "[0.125,\"x\",{\"status\":0},\"future\"]\n",
            "[0.25,\"r\",\"100x30\"]\n",
        );
        let mut reader = AsciicastReader::from_reader(Cursor::new(source.as_bytes())).unwrap();
        assert_eq!(reader.header().term.cols, 80);
        assert_eq!(reader.header().extra["future"], true);
        assert_eq!(reader.header().extra["term"]["futureTerm"], true);
        assert_eq!(reader.next_event().unwrap().unwrap().code, "o");
        let marker = reader.next_event().unwrap().unwrap();
        assert_eq!(marker.at, Duration::from_millis(125));
        assert_eq!(marker.code, "m");
        let exit = reader.next_event().unwrap().unwrap();
        assert_eq!(exit.raw_data["status"], 0);
        let metadata = reader.scan_metadata().unwrap();
        assert!(metadata.has_resize);
    }

    #[test]
    fn accepts_v2_top_level_geometry() {
        let source = "{\"version\":2,\"width\":100,\"height\":40,\"env\":{\"TERM\":\"vt100\"}}\n";
        let reader = AsciicastReader::from_reader(Cursor::new(source.as_bytes())).unwrap();
        assert_eq!(reader.header().version, 2);
        assert_eq!(reader.header().term.cols, 100);
        assert_eq!(reader.header().term.rows, 40);
        assert_eq!(reader.header().term.term_type.as_deref(), Some("vt100"));
    }

    #[test]
    fn v2_timestamps_are_absolute_and_v3_values_are_deltas() {
        let v2 =
            "{\"version\":2,\"width\":80,\"height\":24}\n[1.5,\"o\",\"a\"]\n[2.0,\"o\",\"b\"]\n";
        let mut reader = AsciicastReader::from_reader(Cursor::new(v2)).unwrap();
        assert_eq!(reader.next_event().unwrap().unwrap().at.as_secs_f64(), 1.5);
        assert_eq!(reader.next_event().unwrap().unwrap().at.as_secs_f64(), 2.0);
        let v3 = "{\"version\":3,\"term\":{\"cols\":80,\"rows\":24}}\n[1.5,\"o\",\"a\"]\n[2.0,\"o\",\"b\"]\n";
        let mut reader = AsciicastReader::from_reader(Cursor::new(v3)).unwrap();
        assert_eq!(reader.next_event().unwrap().unwrap().at.as_secs_f64(), 1.5);
        assert_eq!(reader.next_event().unwrap().unwrap().at.as_secs_f64(), 3.5);
    }

    #[test]
    fn rejects_unsupported_versions_unbounded_grids_and_bad_events() {
        for header in [
            r#"{"version":4,"term":{"cols":80,"rows":25}}"#,
            r#"{"version":3,"term":{"cols":2000,"rows":2000}}"#,
        ] {
            assert!(AsciicastReader::from_reader(Cursor::new(header)).is_err());
        }
        for event in [
            r#"[1e200,"o","x"]"#,
            r#"[1,"o",{}]"#,
            r#"[1,"r","0x0"]"#,
            r#"[1,"r","2000x2000"]"#,
        ] {
            let input = format!("{1}\n{0}", event, r#"{"version":2,"width":80,"height":24}"#);
            let mut reader = AsciicastReader::from_reader(Cursor::new(input)).unwrap();
            assert!(reader.next_event().is_err());
        }
    }
}
