use crate::error::{Error, ErrorReport};
use crate::event::now_ms;
use crate::paths;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AuditEntry")]
pub struct Entry {
    pub ts: u64,
    pub client: String,
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    #[serde(flatten)]
    pub outcome: Outcome,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", content = "detail", rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Denied(ErrorReport),
    Failed(ErrorReport),
}

impl Outcome {
    pub fn of<T>(result: &Result<T, Error>) -> Outcome {
        match result {
            Ok(_) => Outcome::Ok,
            Err(error @ Error::PolicyDenied { .. }) => Outcome::Denied(error.report()),
            Err(error) => Outcome::Failed(error.report()),
        }
    }

    pub fn tag(&self) -> &'static str {
        match self {
            Outcome::Ok => "ok",
            Outcome::Denied(_) => "denied",
            Outcome::Failed(_) => "failed",
        }
    }
}

pub struct Call {
    ts: u64,
    started: Instant,
    client: String,
    tool: String,
    args: Value,
    board: Option<String>,
}

impl Call {
    pub fn start(client: &str, tool: &str, args: Value) -> Call {
        Call {
            ts: now_ms(),
            started: Instant::now(),
            client: client.to_string(),
            tool: tool.to_string(),
            args,
            board: None,
        }
    }

    pub fn board(&mut self, board: &str) {
        self.board = Some(board.to_string());
    }

    pub fn finish<T>(self, result: &Result<T, Error>) -> Entry {
        Entry {
            ts: self.ts,
            client: self.client,
            tool: self.tool,
            args: self.args,
            board: self.board,
            outcome: Outcome::of(result),
            ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }
}

pub fn record(entry: &Entry) -> Result<(), Error> {
    append(&paths::agent_log(), entry)
}

pub fn append(path: &Path, entry: &Entry) -> Result<(), Error> {
    let failed = |source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    };
    let mut line = serde_json::to_string(entry).map_err(|e| failed(io::Error::other(e)))?;
    line.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .map_err(failed)
}

pub fn read(tail: Option<usize>) -> Result<Vec<Entry>, Error> {
    read_from(&paths::agent_log(), tail)
}

pub fn read_from(path: &Path, tail: Option<usize>) -> Result<Vec<Entry>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(parse(&text, tail)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Error::Io(e)),
    }
}

pub fn parse(text: &str, tail: Option<usize>) -> Vec<Entry> {
    let entries: Vec<Entry> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let skip = tail.map_or(0, |n| entries.len().saturating_sub(n));
    entries.into_iter().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use serde_json::json;

    fn entry(tool: &str, outcome: Outcome) -> Entry {
        Entry {
            ts: 1_762_000_000_000,
            client: "claude-code".to_string(),
            tool: tool.to_string(),
            args: json!({"dir": "/p"}),
            board: Some("58:8C:81:53:AD:2C".to_string()),
            outcome,
            ms: 1200,
        }
    }

    #[test]
    fn entries_are_one_flat_json_line() {
        let text = serde_json::to_string(&entry("flash", Outcome::Ok)).unwrap();
        assert_eq!(
            text,
            r#"{"ts":1762000000000,"client":"claude-code","tool":"flash","args":{"dir":"/p"},"board":"58:8C:81:53:AD:2C","outcome":"ok","ms":1200}"#
        );
        let denied = Error::PolicyDenied {
            action: "erase",
            board: "58:8C:81:53:AD:2C".to_string(),
        };
        let value = serde_json::to_value(entry("erase", Outcome::of::<()>(&Err(denied)))).unwrap();
        assert_eq!(value["outcome"], "denied");
        assert_eq!(value["detail"]["code"], "policy_denied");
        let failed = Outcome::of::<()>(&Err(Error::Interrupted));
        assert!(
            matches!(&failed, Outcome::Failed(report) if report.code == ErrorCode::Interrupted)
        );
        assert_eq!(failed.tag(), "failed");
    }

    #[test]
    fn a_call_times_itself() {
        let mut call = Call::start("cursor", "reset", json!({}));
        call.board("/dev/cu.usbmodem2101");
        let entry = call.finish(&Ok::<(), Error>(()));
        assert_eq!(entry.outcome, Outcome::Ok);
        assert_eq!(entry.board.as_deref(), Some("/dev/cu.usbmodem2101"));
        assert!(entry.ts > 0);
    }

    #[test]
    fn the_log_appends_and_reads_back_its_tail() {
        let dir = std::env::temp_dir().join(format!("espx-audit-{}", std::process::id()));
        let path = dir.join("nested").join("agent.log");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(read_from(&path, None).unwrap().is_empty());
        for tool in ["build", "flash", "monitor_read"] {
            append(&path, &entry(tool, Outcome::Ok)).unwrap();
        }
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"{\"truncated\n")
            .unwrap();
        let all = read_from(&path, None).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], entry("build", Outcome::Ok));
        let tail: Vec<String> = read_from(&path, Some(2))
            .unwrap()
            .into_iter()
            .map(|e| e.tool)
            .collect();
        assert_eq!(tail, ["flash", "monitor_read"]);
        assert_eq!(read_from(&path, Some(10)).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
