use crate::config::Action;
use crate::error::{Error, ErrorReport};
use crate::event::now_ms;
use crate::paths;
use crate::recover::NeedsHuman;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

const CATCH_UP: u64 = 1 << 20;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(flatten)]
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub denied: Option<Action>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs_human: Option<NeedsHuman>,
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", content = "detail", rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Denied(ErrorReport),
    Failed(ErrorReport),
}

impl Entry {
    pub fn arguments(&self) -> Vec<(String, String)> {
        let text = |value: &Value| match value {
            Value::Null => None,
            Value::Array(items) if items.is_empty() => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        };
        match &self.args {
            Value::Object(map) => map
                .iter()
                .filter_map(|(key, value)| text(value).map(|value| (key.clone(), value)))
                .collect(),
            other => text(other)
                .map(|value| vec![(String::new(), value)])
                .unwrap_or_default(),
        }
    }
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
    project: Option<String>,
    needs_human: Option<NeedsHuman>,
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
            project: None,
            needs_human: None,
        }
    }

    pub fn board(&mut self, board: &str) {
        self.board = Some(board.to_string());
    }

    pub fn project(&mut self, dir: &Path) {
        self.project = Some(dir.display().to_string());
    }

    pub fn needs_human(&mut self, needs: NeedsHuman) {
        self.needs_human = Some(needs);
    }

    pub fn finish<T>(self, result: &Result<T, Error>) -> Entry {
        let denied = match result {
            Err(Error::PolicyDenied { action, .. }) => Action::named(action),
            Ok(_) | Err(_) => None,
        };
        self.entry(Outcome::of(result), denied)
    }

    pub fn failed(self, report: ErrorReport) -> Entry {
        self.entry(Outcome::Failed(report), None)
    }

    fn entry(self, outcome: Outcome, denied: Option<Action>) -> Entry {
        Entry {
            ts: self.ts,
            client: self.client,
            tool: self.tool,
            args: self.args,
            board: self.board,
            project: self.project,
            outcome,
            denied,
            needs_human: self.needs_human,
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

pub struct Tail {
    path: PathBuf,
    limit: usize,
    offset: u64,
    partial: Vec<u8>,
    entries: VecDeque<Entry>,
}

impl Tail {
    pub fn new(limit: usize) -> Tail {
        Tail::at(paths::agent_log(), limit)
    }

    pub fn at(path: PathBuf, limit: usize) -> Tail {
        Tail {
            path,
            limit,
            offset: 0,
            partial: Vec::new(),
            entries: VecDeque::new(),
        }
    }

    pub fn entries(&self) -> &VecDeque<Entry> {
        &self.entries
    }

    pub fn poll(&mut self) -> Result<bool, Error> {
        let length = match std::fs::metadata(&self.path) {
            Ok(metadata) => metadata.len(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(Error::Io(e)),
        };
        let mut changed = false;
        if length < self.offset {
            changed = !self.entries.is_empty();
            self.offset = 0;
            self.partial.clear();
            self.entries.clear();
        }
        if length == self.offset {
            return Ok(changed);
        }
        let start = self.offset.max(length.saturating_sub(CATCH_UP));
        let skip_first = start > self.offset;
        let mut file = std::fs::File::open(&self.path).map_err(Error::Io)?;
        file.seek(SeekFrom::Start(start)).map_err(Error::Io)?;
        let mut bytes = Vec::new();
        file.take(length - start)
            .read_to_end(&mut bytes)
            .map_err(Error::Io)?;
        self.offset = start + bytes.len() as u64;
        if skip_first {
            self.partial.clear();
            let first = bytes
                .iter()
                .position(|b| *b == b'\n')
                .map_or(bytes.len(), |at| at + 1);
            bytes.drain(..first);
        }
        self.partial.extend_from_slice(&bytes);
        let complete = self
            .partial
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1);
        let lines: Vec<u8> = self.partial.drain(..complete).collect();
        for entry in String::from_utf8_lossy(&lines)
            .lines()
            .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
        {
            self.entries.push_back(entry);
            changed = true;
        }
        while self.entries.len() > self.limit {
            self.entries.pop_front();
        }
        Ok(changed)
    }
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
            project: None,
            outcome,
            denied: None,
            needs_human: None,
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
    fn arguments_are_flat_text_without_nulls_or_empty_lists() {
        let mut call = entry("run", Outcome::Ok);
        call.args =
            json!({"dir": "/p", "wait_s": 60, "expect": [], "port": null, "reject": ["WDT"]});
        assert_eq!(
            call.arguments(),
            [
                ("dir".to_string(), "/p".to_string()),
                ("wait_s".to_string(), "60".to_string()),
                ("reject".to_string(), "[\"WDT\"]".to_string()),
            ]
        );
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
    fn a_call_keeps_its_project_the_denied_action_and_what_a_person_must_do() {
        let mut call = Call::start("claude-code", "erase", json!({}));
        call.project(Path::new("/p"));
        let denied = call.finish::<()>(&Err(Error::PolicyDenied {
            action: "erase",
            board: "58:8C".to_string(),
        }));
        assert_eq!(denied.denied, Some(Action::Erase));
        assert_eq!(denied.project.as_deref(), Some("/p"));
        let mut call = Call::start("claude-code", "flash", json!({}));
        call.needs_human(NeedsHuman::new(crate::recover::HumanAction::DownloadMode));
        let entry = call.failed(ErrorReport {
            code: ErrorCode::BoardUnreachable,
            message: "Flashing failed and needs a person".into(),
        });
        let line = serde_json::to_value(&entry).unwrap();
        assert_eq!(line["needs_human"]["action"], "download_mode");
        assert_eq!(line["outcome"], "failed");
        assert_eq!(line["detail"]["code"], "board_unreachable");
        assert!(line.get("denied").is_none());
        assert_eq!(
            parse(&serde_json::to_string(&entry).unwrap(), None),
            [entry]
        );
    }

    #[test]
    fn a_tail_reads_only_what_was_appended_and_starts_over_when_the_log_shrinks() {
        let dir = std::env::temp_dir().join(format!("espx-tail-{}", std::process::id()));
        let path = dir.join("agent.log");
        let _ = std::fs::remove_dir_all(&dir);
        let mut tail = Tail::at(path.clone(), 2);
        assert!(!tail.poll().unwrap());
        for tool in ["build", "flash", "reset"] {
            append(&path, &entry(tool, Outcome::Ok)).unwrap();
        }
        assert!(tail.poll().unwrap());
        let tools: Vec<&str> = tail.entries().iter().map(|e| e.tool.as_str()).collect();
        assert_eq!(tools, ["flash", "reset"]);
        assert!(!tail.poll().unwrap());
        let line = serde_json::to_string(&entry("erase", Outcome::Ok)).unwrap();
        let (head, rest) = line.split_at(20);
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(head.as_bytes()).unwrap();
        assert!(!tail.poll().unwrap());
        file.write_all(format!("{rest}\n").as_bytes()).unwrap();
        assert!(tail.poll().unwrap());
        assert_eq!(tail.entries().back().unwrap().tool, "erase");
        std::fs::write(&path, "").unwrap();
        assert!(tail.poll().unwrap());
        assert!(tail.entries().is_empty());
        append(&path, &entry("monitor_read", Outcome::Ok)).unwrap();
        assert!(tail.poll().unwrap());
        assert_eq!(tail.entries().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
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
