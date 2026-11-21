use super::{
    Batch, BoardState, Cursor, Decoding, Filter, FlashOptions, MonitorOptions, Sequenced,
    SessionId, Since,
};
use crate::board::BoardId;
use crate::error::{Error, ErrorReport};
use crate::espflash::{Port, Written};
use crate::event::Level;
use crate::probe::Span;
use regex_lite::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

pub const VERSION: u32 = 6;
pub const MAX_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "request", rename_all = "snake_case")]
#[schemars(rename = "HubRequest")]
pub enum Request {
    Hello {
        client: String,
        version: u32,
    },
    Boards,
    Attach {
        board: BoardId,
        options: MonitorOptions,
    },
    Detach {
        session: SessionId,
    },
    Read {
        session: SessionId,
        cursor: Cursor,
        max: usize,
        wait_ms: u64,
        filter: Filtering,
    },
    End {
        session: SessionId,
    },
    Write {
        board: BoardId,
        hex: String,
    },
    Record {
        board: BoardId,
        path: Option<PathBuf>,
        #[serde(default)]
        since: Since,
    },
    Reset {
        board: BoardId,
        holder: String,
    },
    Flash {
        board: BoardId,
        project: PathBuf,
        options: FlashOptions,
    },
    Borrow {
        board: BoardId,
        holder: String,
    },
    Return,
    Lease {
        board: BoardId,
        holder: String,
    },
    Release {
        board: BoardId,
        holder: String,
    },
    Holder {
        board: BoardId,
    },
    Probe {
        board: BoardId,
        chip: String,
        spans: Vec<Span>,
        holder: String,
    },
    LastBoot {
        board: BoardId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "response", rename_all = "snake_case")]
#[schemars(rename = "HubResponse")]
pub enum Response {
    Hello { server: String, version: u32 },
    Done,
    Boards { boards: Vec<BoardState> },
    Attached { attached: Attached },
    Batch { batch: Batch },
    Cursor { cursor: Cursor },
    Line { text: String },
    Written { written: Written },
    Borrowed { port: Port },
    Holder { holder: Option<String> },
    Boot { boot: Option<Sequenced> },
    Memory { hex: Vec<String> },
    Error { error: ErrorReport },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Attached {
    pub session: SessionId,
    pub joined: bool,
    pub start: Cursor,
    #[serde(default)]
    pub decoding: Decoding,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "HubFilter")]
pub struct Filtering {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_level: Option<Level>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default)]
    pub since_boot: bool,
}

impl Filtering {
    pub fn of(filter: &Filter) -> Filtering {
        Filtering {
            min_level: filter.min_level,
            module: filter.module.clone(),
            pattern: filter.pattern.as_ref().map(|re| re.as_str().to_string()),
            since_boot: filter.since_boot,
        }
    }

    pub fn filter(&self) -> Result<Filter, Error> {
        let pattern = self
            .pattern
            .as_deref()
            .map(|pattern| {
                Regex::new(pattern).map_err(|e| Error::BadPattern {
                    pattern: pattern.to_string(),
                    message: e.to_string(),
                })
            })
            .transpose()?;
        Ok(Filter {
            min_level: self.min_level,
            module: self.module.clone(),
            pattern,
            since_boot: self.since_boot,
        })
    }
}

impl Response {
    pub fn failed(error: &Error) -> Response {
        Response::Error {
            error: error.report(),
        }
    }
}
