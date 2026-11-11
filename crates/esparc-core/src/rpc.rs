use crate::error::{Error, ErrorReport};
use crate::event::{self, Event};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: &str = "2.0";
pub const EVENT: &str = "event";

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const COMMAND_FAILED: i64 = -32000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Response {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<ErrorReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Notification {
    pub jsonrpc: String,
    pub method: String,
    pub params: Notice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Notice {
    pub id: Value,
    pub ts: u64,
    #[serde(flatten)]
    pub event: Event,
}

impl Response {
    pub fn ok(id: Value, result: Value) -> Response {
        Response {
            jsonrpc: VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn fail(id: Value, code: i64, message: impl Into<String>) -> Response {
        Response {
            jsonrpc: VERSION.to_string(),
            id,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }

    pub fn from_error(id: Value, error: &Error) -> Response {
        Response {
            jsonrpc: VERSION.to_string(),
            id,
            result: None,
            error: Some(RpcError {
                code: COMMAND_FAILED,
                message: error.to_string(),
                data: Some(error.report()),
            }),
        }
    }
}

impl Notification {
    pub fn event(id: &Value, event: Event) -> Notification {
        Notification {
            jsonrpc: VERSION.to_string(),
            method: EVENT.to_string(),
            params: Notice {
                id: id.clone(),
                ts: event::now_ms(),
                event,
            },
        }
    }
}

pub fn parse_request(line: &str) -> Result<Request, Box<Response>> {
    let value: Value = serde_json::from_str(line)
        .map_err(|e| Box::new(Response::fail(Value::Null, PARSE_ERROR, e.to_string())))?;
    if value.is_array() {
        return Err(Box::new(Response::fail(
            Value::Null,
            INVALID_REQUEST,
            "batch requests are not supported; send one request per line",
        )));
    }
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    let request: Request = serde_json::from_value(value)
        .map_err(|e| Box::new(Response::fail(id.clone(), INVALID_REQUEST, e.to_string())))?;
    if request.jsonrpc != VERSION {
        return Err(Box::new(Response::fail(
            id,
            INVALID_REQUEST,
            format!("jsonrpc must be \"{VERSION}\""),
        )));
    }
    Ok(request)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Hello,
    Chips,
    Boards,
    Board,
    Deps,
    Examples,
    Doctor,
    Devices,
    Info,
    New,
    Build,
    Flash,
    Run,
    Monitor,
    Replay,
    Erase,
    Clean,
    Env,
    #[serde(rename = "port.lease")]
    PortLease,
    #[serde(rename = "port.release")]
    PortRelease,
}

impl Method {
    pub fn parse(name: &str) -> Option<Method> {
        serde_json::from_value(Value::String(name.to_string())).ok()
    }
}

pub fn params<T: for<'de> Deserialize<'de> + Default>(
    method: &str,
    params: Option<&Value>,
) -> Result<T, Box<Response>> {
    let value = match params {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(value) => value.clone(),
    };
    serde_json::from_value(value).map_err(|e| {
        Box::new(Response::fail(
            Value::Null,
            INVALID_PARAMS,
            format!("invalid params for `{method}`: {e}"),
        ))
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Session {
    pub client: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct HelloParams {
    #[serde(default)]
    pub client: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct DevicesParams {
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub probe: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct PortParams {
    pub port: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct DirParams {
    pub dir: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct BoardParams {
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct ExamplesParams {
    pub dir: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct NewParams {
    pub name: String,
    #[serde(default)]
    pub chip: Option<String>,
    #[serde(default)]
    pub board: Option<String>,
    pub dir: String,
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct BuildParams {
    pub dir: String,
    #[serde(default)]
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct FlashParams {
    pub dir: String,
    pub port: String,
    #[serde(default)]
    pub baud: Option<u32>,
    #[serde(default)]
    pub monitor: bool,
    #[serde(default)]
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct RunParams {
    pub dir: String,
    pub port: String,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub timeout: Option<String>,
    #[serde(default)]
    pub extra: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct MonitorParams {
    #[serde(default)]
    pub dir: Option<String>,
    pub port: String,
    #[serde(default)]
    pub baud: Option<u32>,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub timeout: Option<String>,
    #[serde(default)]
    pub record: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct ReplayParams {
    pub path: String,
    #[serde(default)]
    pub fast: bool,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub timeout: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse_and_bad_ones_name_the_problem() {
        let request = parse_request(r#"{"jsonrpc":"2.0","id":1,"method":"chips"}"#).unwrap();
        assert_eq!(request.method, "chips");
        assert_eq!(request.id, Some(Value::from(1)));
        assert_eq!(request.params, None);

        let parse = parse_request("{nope").unwrap_err();
        assert_eq!(parse.error.as_ref().unwrap().code, PARSE_ERROR);
        assert_eq!(parse.id, Value::Null);

        let batch = parse_request("[]").unwrap_err();
        assert_eq!(batch.error.as_ref().unwrap().code, INVALID_REQUEST);

        let old = parse_request(r#"{"jsonrpc":"1.0","id":"a","method":"chips"}"#).unwrap_err();
        assert_eq!(old.error.as_ref().unwrap().code, INVALID_REQUEST);
        assert_eq!(old.id, Value::from("a"));

        let no_method = parse_request(r#"{"jsonrpc":"2.0","id":2}"#).unwrap_err();
        assert_eq!(no_method.id, Value::from(2));
    }

    #[test]
    fn methods_are_named_like_the_commands() {
        assert_eq!(Method::parse("build"), Some(Method::Build));
        assert_eq!(Method::parse("port.lease"), Some(Method::PortLease));
        assert_eq!(Method::parse("port.release"), Some(Method::PortRelease));
        assert_eq!(Method::parse("replay"), Some(Method::Replay));
        assert_eq!(Method::parse("setup"), None);
        assert_eq!(Method::parse("Build"), None);
    }

    #[test]
    fn params_default_when_absent_and_reject_unknown_fields() {
        let devices: DevicesParams = params("devices", None).unwrap();
        assert_eq!(devices, DevicesParams::default());
        let devices: DevicesParams =
            params("devices", Some(&serde_json::json!({"probe": true}))).unwrap();
        assert!(devices.probe && !devices.all);

        let flash =
            params::<FlashParams>("flash", Some(&serde_json::json!({"dir": "/p"}))).unwrap_err();
        let error = flash.error.unwrap();
        assert_eq!(error.code, INVALID_PARAMS);
        assert!(
            error.message.contains("missing field `port`"),
            "{}",
            error.message
        );

        let typo =
            params::<BuildParams>("build", Some(&serde_json::json!({"dir": "/p", "prot": 1})))
                .unwrap_err();
        assert!(typo.error.unwrap().message.contains("unknown field `prot`"));

        let monitor: MonitorParams =
            params("monitor", Some(&serde_json::json!({"port": "/dev/x"}))).unwrap();
        assert_eq!(monitor.dir, None);
        assert_eq!(monitor.record, None);
        let replay: ReplayParams =
            params("replay", Some(&serde_json::json!({"path": "x.jsonl"}))).unwrap();
        assert_eq!(replay.path, "x.jsonl");
        assert!(!replay.fast);
    }

    #[test]
    fn responses_and_notifications_follow_json_rpc() {
        let ok = serde_json::to_string(&Response::ok(Value::from(1), Value::Bool(true))).unwrap();
        assert_eq!(ok, r#"{"jsonrpc":"2.0","id":1,"result":true}"#);

        let failed = Response::from_error(Value::from("x"), &Error::ToolMissing("espflash"));
        let text = serde_json::to_string(&failed).unwrap();
        assert!(text.starts_with(r#"{"jsonrpc":"2.0","id":"x","error":{"code":-32000,"message":""#));
        assert!(text.contains(r#""data":{"code":"tool_missing""#));

        let notice = Notification::event(&Value::from(7), Event::line("hi"));
        let value = serde_json::to_value(&notice).unwrap();
        assert_eq!(value["method"], "event");
        assert_eq!(value["params"]["id"], 7);
        assert_eq!(value["params"]["event"], "line");
        assert_eq!(value["params"]["text"], "hi");
        assert!(value["params"]["ts"].as_u64().is_some());
        let back: Notification = serde_json::from_value(value).unwrap();
        assert_eq!(back, notice);
    }
}
