use espx_core::error::Error;
use rmcp::model::{CallToolResult, ContentBlock};
use serde::Serialize;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub summary: String,
    pub data: Box<Map<String, Value>>,
    pub body: Option<String>,
    pub error: bool,
}

pub fn value(data: &impl Serialize) -> Value {
    serde_json::to_value(data).unwrap_or(Value::Null)
}

impl Reply {
    pub fn ok(summary: impl Into<String>, data: Value) -> Reply {
        Reply {
            summary: summary.into(),
            data: Box::new(match data {
                Value::Object(map) => map,
                Value::Null => Map::new(),
                other => {
                    let mut map = Map::new();
                    map.insert("data".to_string(), other);
                    map
                }
            }),
            body: None,
            error: false,
        }
    }

    pub fn fail(summary: impl Into<String>, data: Value) -> Reply {
        Reply {
            error: true,
            ..Reply::ok(summary, data)
        }
    }

    pub fn from_error(error: &Error) -> Reply {
        Reply::fail(error.to_string(), json!({ "error": error.report() }))
    }

    pub fn invalid(tool: &str, message: impl std::fmt::Display) -> Reply {
        Reply::fail(
            format!("invalid arguments for {tool}: {message}"),
            json!({ "error": { "code": "invalid_arguments", "message": message.to_string() } }),
        )
    }

    pub fn with_body(mut self, body: impl Into<String>) -> Reply {
        self.body = Some(body.into());
        self
    }

    pub fn with(mut self, key: &str, data: Value) -> Reply {
        self.data.insert(key.to_string(), data);
        self
    }

    pub fn structured(&self) -> Value {
        let mut map = Map::new();
        map.insert("summary".to_string(), Value::String(self.summary.clone()));
        map.extend(
            self.data
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        Value::Object(map)
    }

    pub fn text(&self) -> String {
        let body = match &self.body {
            Some(body) => body.clone(),
            None if self.data.is_empty() => String::new(),
            None => Value::Object(self.data.as_ref().clone()).to_string(),
        };
        if body.is_empty() {
            self.summary.clone()
        } else {
            format!("{}\n\n{body}", self.summary)
        }
    }

    pub fn into_result(self) -> CallToolResult {
        let mut result = if self.error {
            CallToolResult::error(vec![ContentBlock::text(self.text())])
        } else {
            CallToolResult::success(vec![ContentBlock::text(self.text())])
        };
        result.structured_content = Some(self.structured());
        result
    }
}

impl From<Error> for Reply {
    fn from(error: Error) -> Reply {
        Reply::from_error(&error)
    }
}

pub fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

pub fn seconds(ms: u128) -> String {
    let tenths = ms / 100;
    format!("{}.{} s", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_a_summary_and_its_data() {
        let reply = Reply::ok("2 chips", json!({"chips": ["a", "b"]}));
        let result = reply.clone().into_result();
        assert_eq!(result.is_error, Some(false));
        let structured = result.structured_content.unwrap();
        assert_eq!(structured["summary"], "2 chips");
        assert_eq!(structured["chips"][1], "b");
        assert_eq!(reply.text(), "2 chips\n\n{\"chips\":[\"a\",\"b\"]}");
        let error = Reply::from(Error::ToolMissing("espflash"));
        assert!(error.error);
        assert_eq!(error.data["error"]["code"], "tool_missing");
        assert_eq!(
            Reply::ok("x", Value::Null).with_body("log").text(),
            "x\n\nlog"
        );
        assert_eq!(plural(1, "event", "events"), "1 event");
        assert_eq!(plural(3, "event", "events"), "3 events");
        assert_eq!(seconds(41_234), "41.2 s");
    }
}
