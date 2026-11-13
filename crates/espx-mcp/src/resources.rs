use crate::params;
use crate::tools::{self, Call, Shared};
use espx_core::boards;
use espx_core::error::Error;
use rmcp::model::{
    GetPromptResult, Prompt, PromptArgument, PromptMessage, Resource, ResourceContents,
    ResourceTemplate, Role,
};
use serde_json::{Map, Value};
use std::sync::Arc;

const SCHEME: &str = "espx://";
const JSON: &str = "application/json";
const MARKDOWN: &str = "text/markdown";
const TEXT: &str = "text/plain";

pub fn list() -> Vec<Resource> {
    let mut resources = vec![
        Resource::new("espx://boards", "boards")
            .with_title("Attached boards")
            .with_description("Attached dev boards with their id, port, lease holder and open monitor session.")
            .with_mime_type(JSON),
        Resource::new("espx://project/context", "project-context")
            .with_title("Project context")
            .with_description("Chip, board pins, esp-hal version, matching examples and attached boards for the project espx mcp was started in.")
            .with_mime_type(MARKDOWN),
    ];
    for board in boards::BOARDS {
        resources.push(
            Resource::new(
                format!("espx://catalog/{}", board.id),
                format!("catalog-{}", board.id),
            )
            .with_title(board.name)
            .with_description(format!("Pin facts for the {}.", board.name))
            .with_mime_type(JSON),
        );
    }
    resources
}

pub fn templates() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new("espx://boards/{id}/log", "board-log")
            .with_title("Board log")
            .with_description("The current boot's log of a board with an open monitor session; id is the board id, its port, or the port's file name (URL-encode slashes).")
            .with_mime_type(TEXT),
        ResourceTemplate::new("espx://catalog/{board}", "catalog")
            .with_title("Board catalog entry")
            .with_description("Pin facts for a known dev board.")
            .with_mime_type(JSON),
        ResourceTemplate::new("espx://examples/{name}", "example")
            .with_title("esp-hal example")
            .with_description("An example from the project's exact esp-hal release, by name or path.")
            .with_mime_type("text/x-rust"),
    ]
}

pub fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if let Some(byte) = text
                .get(index + 1..index + 3)
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn read(shared: &Arc<Shared>, uri: &str) -> Result<ResourceContents, Error> {
    let path = uri.strip_prefix(SCHEME).ok_or_else(|| unknown(uri))?;
    let call = Call {
        shared: Arc::clone(shared),
        client: "resource".to_string(),
        involved: tools::Involved::default(),
    };
    let (text, mime) = if path == "boards" {
        (
            tools::devices(&call)
                .data
                .get("boards")
                .cloned()
                .unwrap_or_default()
                .to_string(),
            JSON,
        )
    } else if path == "project/context" {
        let reply = tools::context(&call, &params::Context::default())?;
        (reply.body.unwrap_or_default(), MARKDOWN)
    } else if let Some(id) = path.strip_prefix("catalog/") {
        let board = boards::find(&decode(id))?;
        (serde_json::to_string(board).unwrap_or_default(), JSON)
    } else if let Some(name) = path.strip_prefix("examples/") {
        let reply = tools::example_read(
            &call,
            &params::Example {
                name: decode(name),
                dir: None,
            },
        )?;
        (reply.body.unwrap_or_default(), "text/x-rust")
    } else if let Some(id) = path
        .strip_prefix("boards/")
        .and_then(|rest| rest.strip_suffix("/log"))
    {
        (tools::board_log(shared, &decode(id))?, TEXT)
    } else {
        return Err(unknown(uri));
    };
    Ok(ResourceContents::text(text, uri).with_mime_type(mime))
}

fn unknown(uri: &str) -> Error {
    Error::CommandFailed(format!(
        "unknown resource {uri}; espx serves espx://boards, espx://boards/{{id}}/log, espx://project/context, espx://catalog/{{board}} and espx://examples/{{name}}"
    ))
}

pub fn prompts() -> Vec<Prompt> {
    vec![
        Prompt::new(
            "new-firmware",
            Some("Start firmware from an empty folder: create the project, write the code, build, flash and verify on the board."),
            Some(vec![
                PromptArgument::new("goal").with_description("What the firmware should do.").with_required(true),
                PromptArgument::new("board").with_description("Board id from board_catalog, if known."),
                PromptArgument::new("name").with_description("Project name (default: firmware)."),
            ]),
        ),
        Prompt::new(
            "debug-crash",
            Some("Find and fix a panic, exception or watchdog reset from the board's own output."),
            Some(vec![
                PromptArgument::new("symptom").with_description("What was observed, if anything."),
            ]),
        ),
        Prompt::new(
            "port-example",
            Some("Bring an esp-hal example from the project's exact release onto this board."),
            Some(vec![
                PromptArgument::new("example").with_description("Example name or path from examples_list.").with_required(true),
            ]),
        ),
    ]
}

fn argument<'a>(arguments: Option<&'a Map<String, Value>>, name: &str) -> Option<&'a str> {
    arguments?
        .get(name)?
        .as_str()
        .filter(|text| !text.trim().is_empty())
}

pub fn prompt(
    name: &str,
    arguments: Option<&Map<String, Value>>,
) -> Result<GetPromptResult, Error> {
    let text = match name {
        "new-firmware" => {
            let goal = argument(arguments, "goal").ok_or_else(|| {
                Error::CommandFailed("new-firmware needs a `goal` argument".to_string())
            })?;
            let project = argument(arguments, "name").unwrap_or("firmware");
            let board = argument(arguments, "board").map_or_else(
                || "Find the board with devices; if board_catalog lists a matching board, use its id as `board`.".to_string(),
                |board| format!("The board is `{board}`; read its pins with board_catalog."),
            );
            format!(
                "Goal: {goal}\n\n\
                 Use only the espx tools to get there, and verify on the real board.\n\n\
                 1. Run doctor; if anything required is missing, run setup.\n\
                 2. {board}\n\
                 3. Run devices and note the attached board's id. Create the project with project_new (name `{project}`, `board` if known, `board_id` set to that id so flashing is allowed).\n\
                 4. Build it once so Cargo.lock pins esp-hal, then read context and use examples_list / example_read for the peripherals you need. Use the pins from context or board_catalog, never from memory.\n\
                 5. Write the code in src/bin/main.rs. Log what the firmware does with log::info! (or defmt) so it can be verified.\n\
                 6. build; fix every error from the diagnostics. Then run with `until` set to a line that proves the goal works.\n\
                 7. If the log shows a panic or a reset loop, read monitor_read since \"boot\": the panic frames carry the source lines. Fix, then build and run again.\n\
                 8. Finish when the board's log shows the goal working, and say which log lines prove it."
            )
        }
        "debug-crash" => {
            let symptom = argument(arguments, "symptom")
                .map(|s| format!("Reported symptom: {s}\n\n"))
                .unwrap_or_default();
            format!(
                "{symptom}Debug the firmware from what the board itself reports.\n\n\
                 1. Run devices. If no monitor session is open, monitor_start (it resets the board so the log starts at boot).\n\
                 2. monitor_read with since \"boot\" and wait_s 15. Look for PANIC or exception events, repeated resets and the ROM banner's rst: reason (watchdog resets show as TG*WDT or RTC_WDT).\n\
                 3. For a panic, the frames in this project come with the source lines around them. Read that code, find the cause and fix it; do not just remove the panic.\n\
                 4. For a watchdog reset, find the loop or blocking call that starves the watchdog (a busy loop without yielding, a blocking delay in an interrupt, a deadlock).\n\
                 5. build, then run with `until` set to a line printed after the fixed code path, and confirm with monitor_read that no panic or reset follows for a while.\n\
                 6. Report the cause, the fix and the log lines that show it is gone."
            )
        }
        "port-example" => {
            let example = argument(arguments, "example").ok_or_else(|| {
                Error::CommandFailed("port-example needs an `example` argument".to_string())
            })?;
            format!(
                "Port the esp-hal example `{example}` to this project and board.\n\n\
                 1. Read context for the chip, board pins and esp-hal version. If Cargo.lock is missing, build once.\n\
                 2. example_read `{example}`; it comes from the exact esp-hal release this project resolves, so its API is the one to use.\n\
                 3. Adapt the pins to the board (context or board_catalog), keep the project's logging setup, and add any crates or esp-hal features the example needs to Cargo.toml.\n\
                 4. build until it compiles cleanly, then run with `until` set to a line the example prints.\n\
                 5. Report what changed relative to the example and the log lines that show it working."
            )
        }
        other => {
            return Err(Error::CommandFailed(format!(
                "unknown prompt `{other}`; espx has new-firmware, debug-crash and port-example"
            )))
        }
    };
    Ok(GetPromptResult::new(vec![PromptMessage::new_text(
        Role::User,
        text,
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_decode_and_prompts_need_their_arguments() {
        assert_eq!(decode("%2Fdev%2Fcu.usbmodem101"), "/dev/cu.usbmodem101");
        assert_eq!(decode("58:8C%3A81"), "58:8C:81");
        assert_eq!(decode("100%"), "100%");
        assert!(prompt("new-firmware", None).is_err());
        let mut arguments = Map::new();
        arguments.insert("goal".into(), Value::from("blink the LED"));
        let result = prompt("new-firmware", Some(&arguments)).unwrap();
        assert_eq!(result.messages.len(), 1);
        assert!(prompt("debug-crash", None).is_ok());
        assert!(prompt("nope", None).is_err());
        assert_eq!(prompts().len(), 3);
        assert!(list()
            .iter()
            .any(|r| r.uri == "espx://catalog/xiao-esp32c6"));
        assert_eq!(templates().len(), 3);
    }
}
