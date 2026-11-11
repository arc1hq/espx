use espx_core::error::Error;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    ClaudeDesktop,
    Cursor,
    Codex,
    Vscode,
}

impl Client {
    pub fn label(self) -> &'static str {
        match self {
            Client::ClaudeCode => "Claude Code",
            Client::ClaudeDesktop => "Claude Desktop",
            Client::Cursor => "Cursor",
            Client::Codex => "Codex",
            Client::Vscode => "VS Code",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    Command(String),
    File {
        path: PathBuf,
        content: String,
        written: bool,
    },
}

pub const SERVER: &str = "espx";

fn quote(text: &str) -> String {
    if text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+:@".contains(c))
    {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

pub fn config_path(client: Client, project: &Path) -> Option<PathBuf> {
    match client {
        Client::ClaudeCode | Client::Codex => None,
        Client::ClaudeDesktop => Some(
            dirs::config_dir()?
                .join("Claude")
                .join("claude_desktop_config.json"),
        ),
        Client::Cursor => Some(dirs::home_dir()?.join(".cursor").join("mcp.json")),
        Client::Vscode => Some(project.join(".vscode").join("mcp.json")),
    }
}

pub fn entry(client: Client, exe: &Path) -> (&'static str, Value) {
    let command = exe.display().to_string();
    match client {
        Client::Vscode => (
            "servers",
            json!({ "type": "stdio", "command": command, "args": ["mcp"] }),
        ),
        _ => ("mcpServers", json!({ "command": command, "args": ["mcp"] })),
    }
}

pub fn merge(existing: &str, key: &str, server: Value, path: &Path) -> Result<String, Error> {
    let mut root: Value = if existing.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(existing).map_err(|e| {
            Error::CommandFailed(format!(
                "{} is not valid JSON ({e}); fix or move it, then run this again",
                path.display()
            ))
        })?
    };
    let Some(object) = root.as_object_mut() else {
        return Err(Error::CommandFailed(format!(
            "{} does not hold a JSON object; fix or move it, then run this again",
            path.display()
        )));
    };
    let servers = object
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err(Error::CommandFailed(format!(
            "`{key}` in {} is not an object",
            path.display()
        )));
    };
    servers.insert(SERVER.to_string(), server);
    let mut text = serde_json::to_string_pretty(&root).unwrap_or_default();
    text.push('\n');
    Ok(text)
}

pub fn install(client: Client, exe: &Path, project: &Path, write: bool) -> Result<Install, Error> {
    let exe_text = quote(&exe.display().to_string());
    match client {
        Client::ClaudeCode => {
            return Ok(Install::Command(format!(
                "claude mcp add {SERVER} -- {exe_text} mcp"
            )))
        }
        Client::Codex => {
            return Ok(Install::Command(format!(
                "codex mcp add {SERVER} -- {exe_text} mcp"
            )))
        }
        Client::ClaudeDesktop | Client::Cursor | Client::Vscode => {}
    }
    let path = config_path(client, project).ok_or_else(|| {
        Error::CommandFailed(format!(
            "cannot find where {} keeps its configuration",
            client.label()
        ))
    })?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::Io(e)),
    };
    let (key, server) = entry(client, exe);
    let content = merge(&existing, key, server, &path)?;
    if write {
        let failed = |source| Error::WriteFailed {
            path: path.display().to_string(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        std::fs::write(&path, &content).map_err(failed)?;
    }
    Ok(Install::File {
        path,
        content,
        written: write,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_quote_the_binary_and_files_keep_other_servers() {
        let exe = Path::new("/Users/me/.cargo/bin/espx");
        assert_eq!(
            install(Client::ClaudeCode, exe, Path::new("."), false).unwrap(),
            Install::Command("claude mcp add espx -- /Users/me/.cargo/bin/espx mcp".into())
        );
        assert_eq!(
            install(
                Client::Codex,
                Path::new("/Apps/My Tools/espx"),
                Path::new("."),
                false
            )
            .unwrap(),
            Install::Command("codex mcp add espx -- '/Apps/My Tools/espx' mcp".into())
        );
        let path = Path::new("mcp.json");
        let (key, server) = entry(Client::Cursor, exe);
        let merged = merge(
            r#"{"mcpServers":{"other":{"command":"x"}},"theme":"dark"}"#,
            key,
            server,
            path,
        )
        .unwrap();
        let value: Value = serde_json::from_str(&merged).unwrap();
        assert_eq!(value["mcpServers"]["other"]["command"], "x");
        assert_eq!(value["mcpServers"]["espx"]["args"][0], "mcp");
        assert_eq!(value["theme"], "dark");
        assert!(merge("not json", key, json!({}), path).is_err());
        assert!(merge("[1]", key, json!({}), path).is_err());

        let project = std::env::temp_dir().join(format!("espx-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&project);
        let Install::File { path, written, .. } =
            install(Client::Vscode, exe, &project, true).unwrap()
        else {
            panic!("vscode writes a file");
        };
        assert!(written);
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(value["servers"]["espx"]["type"], "stdio");
        let _ = std::fs::remove_dir_all(&project);
    }
}
