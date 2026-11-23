use crate::env::{self, program_in};
use crate::error::Error;
use crate::exec::{self, EnvMap};
use crate::paths;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io;
use std::path::{Path, PathBuf};

pub const SERVER: &str = "espx";

const USER_BINS: &[&str] = &[
    "AppData/Roaming/npm",
    "AppData/Local/pnpm",
    "scoop/shims",
    ".local/bin",
    ".claude/local",
    ".npm-global/bin",
    ".bun/bin",
    ".volta/bin",
    ".cargo/bin",
];

const SYSTEM_BINS: &[&str] = if cfg!(windows) {
    &[]
} else {
    &["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "McpClient")]
pub enum Client {
    ClaudeCode,
    Codex,
    Cursor,
    Vscode,
    ClaudeDesktop,
}

impl Client {
    pub const ALL: [Client; 5] = [
        Client::ClaudeCode,
        Client::Codex,
        Client::Cursor,
        Client::Vscode,
        Client::ClaudeDesktop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Client::ClaudeCode => "Claude Code",
            Client::Codex => "Codex",
            Client::Cursor => "Cursor",
            Client::Vscode => "VS Code",
            Client::ClaudeDesktop => "Claude Desktop",
        }
    }

    pub fn flag(self) -> &'static str {
        match self {
            Client::ClaudeCode => "claude-code",
            Client::Codex => "codex",
            Client::Cursor => "cursor",
            Client::Vscode => "vscode",
            Client::ClaudeDesktop => "claude-desktop",
        }
    }

    pub fn program(self) -> Option<&'static str> {
        match self {
            Client::ClaudeCode => Some("claude"),
            Client::Codex => Some("codex"),
            Client::Cursor | Client::Vscode | Client::ClaudeDesktop => None,
        }
    }

    pub fn needs_restart(self) -> bool {
        match self {
            Client::ClaudeCode | Client::Codex => false,
            Client::Cursor | Client::Vscode | Client::ClaudeDesktop => true,
        }
    }

    fn launcher(self) -> Option<&'static str> {
        match self {
            Client::Cursor => Some("cursor"),
            Client::Vscode => Some("code"),
            Client::ClaudeCode | Client::Codex | Client::ClaudeDesktop => None,
        }
    }

    fn bundle(self) -> Option<&'static str> {
        match self {
            Client::Cursor => Some("Cursor.app"),
            Client::Vscode => Some("Visual Studio Code.app"),
            Client::ClaudeDesktop => Some("Claude.app"),
            Client::ClaudeCode | Client::Codex => None,
        }
    }

    fn servers_key(self) -> &'static str {
        match self {
            Client::Vscode => "servers",
            Client::ClaudeCode | Client::Codex | Client::Cursor | Client::ClaudeDesktop => {
                "mcpServers"
            }
        }
    }

    fn entry(self, espx: &str) -> Value {
        match self {
            Client::Vscode => json!({ "type": "stdio", "command": espx, "args": ["mcp"] }),
            Client::ClaudeCode | Client::Codex | Client::Cursor | Client::ClaudeDesktop => {
                json!({ "command": espx, "args": ["mcp"] })
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    User,
    Project(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Machine {
    home: PathBuf,
    config: PathBuf,
    claude: PathBuf,
    codex: PathBuf,
    espx_bin: PathBuf,
    beside: Option<PathBuf>,
    applications: Vec<PathBuf>,
    search: Vec<PathBuf>,
}

impl Machine {
    pub fn current() -> Machine {
        let home = paths::user_home().unwrap_or_else(|| PathBuf::from("/tmp"));
        let config = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
        let mut search: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        search.extend(USER_BINS.iter().map(|dir| home.join(dir)));
        search.extend(SYSTEM_BINS.iter().map(PathBuf::from));
        let mut seen = Vec::new();
        search.retain(|dir| {
            let fresh = !dir.as_os_str().is_empty() && !seen.contains(dir);
            seen.push(dir.clone());
            fresh
        });
        Machine {
            claude: directory_from("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.clone()),
            codex: directory_from("CODEX_HOME").unwrap_or_else(|| home.join(".codex")),
            espx_bin: paths::bin_dir(),
            beside: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf)),
            applications: vec![PathBuf::from("/Applications"), home.join("Applications")],
            config,
            search,
            home,
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn find(&self, program: &str) -> Option<PathBuf> {
        self.search.iter().find_map(|dir| program_in(dir, program))
    }

    pub fn espx(&self) -> Result<PathBuf, Error> {
        std::iter::once(&self.espx_bin)
            .chain(self.beside.iter())
            .find_map(|dir| program_in(dir, SERVER))
            .or_else(|| self.find(SERVER))
            .map(paths::canonical_or)
            .ok_or_else(|| Error::EspxNotFound {
                bin: self.espx_bin.display().to_string(),
            })
    }

    pub fn config_file(&self, client: Client, scope: &Scope) -> PathBuf {
        match (client, scope) {
            (Client::ClaudeCode, _) => self.claude.join(".claude.json"),
            (Client::Codex, _) => self.codex.join("config.toml"),
            (Client::Cursor, _) => self.home.join(".cursor").join("mcp.json"),
            (Client::Vscode, Scope::User) => self.config.join("Code").join("User").join("mcp.json"),
            (Client::Vscode, Scope::Project(dir)) => dir.join(".vscode").join("mcp.json"),
            (Client::ClaudeDesktop, _) => self
                .config
                .join("Claude")
                .join("claude_desktop_config.json"),
        }
    }

    fn installed(&self, client: Client) -> Option<PathBuf> {
        if let Some(program) = client.program() {
            return self.find(program);
        }
        let data = match client {
            Client::Cursor => self.home.join(".cursor"),
            Client::Vscode => self.config.join("Code"),
            Client::ClaudeDesktop => self.config.join("Claude"),
            Client::ClaudeCode | Client::Codex => return None,
        };
        let bundles = client
            .bundle()
            .into_iter()
            .flat_map(|bundle| self.applications.iter().map(move |dir| dir.join(bundle)));
        std::iter::once(data)
            .chain(bundles)
            .find(|candidate| candidate.exists())
            .or_else(|| client.launcher().and_then(|launcher| self.find(launcher)))
    }

    fn environment(&self, program: &Path) -> EnvMap {
        let mut env: EnvMap = std::env::vars().collect();
        let dirs: Vec<String> = program
            .parent()
            .into_iter()
            .chain(self.search.iter().map(PathBuf::as_path))
            .map(|dir| dir.display().to_string())
            .collect();
        env::take(&mut env, "PATH");
        env.insert("PATH".to_string(), env::join(&dirs));
        env
    }
}

fn directory_from(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "McpServerEntry")]
pub struct Server {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl Server {
    fn of_json(entry: &Value) -> Server {
        Server {
            command: entry
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            args: entry
                .get("args")
                .and_then(Value::as_array)
                .map(|args| {
                    args.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    fn of_toml(entry: &toml::Value) -> Server {
        Server {
            command: entry
                .get("command")
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            args: entry
                .get("args")
                .and_then(toml::Value::as_array)
                .map(|args| {
                    args.iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn line(&self) -> String {
        shell_line(&self.command, &self.args)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "McpClientState")]
pub struct State {
    pub client: Client,
    pub installed: bool,
    pub config: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl State {
    pub fn connected(&self) -> bool {
        self.server.is_some()
    }
}

pub fn state(machine: &Machine, client: Client, scope: &Scope) -> State {
    let found = machine.installed(client);
    let (server, problem) = match configured(machine, client, scope) {
        Ok(server) => (server, None),
        Err(error) => (None, Some(error.to_string())),
    };
    State {
        client,
        installed: found.is_some(),
        config: machine.config_file(client, scope),
        found,
        server,
        problem,
    }
}

pub fn states(machine: &Machine, scope: &Scope) -> Vec<State> {
    Client::ALL
        .iter()
        .map(|client| state(machine, *client, scope))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "change")]
#[schemars(rename = "McpClientChange")]
pub enum Change {
    Command {
        program: String,
        args: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        dir: Option<PathBuf>,
    },
    File {
        path: PathBuf,
        content: String,
    },
    Unchanged,
}

impl Change {
    fn command(program: &str, args: &[&str], dir: Option<&Path>) -> Change {
        Change::Command {
            program: program.to_string(),
            args: args.iter().map(|arg| (*arg).to_string()).collect(),
            dir: dir.map(Path::to_path_buf),
        }
    }
}

pub fn shell_line(program: &str, args: &[String]) -> String {
    std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote(text: &str) -> String {
    let plain = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:@".contains(c));
    if plain {
        text.to_string()
    } else if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

fn claude_code(verb: &str, scope: &Scope, rest: &[&str]) -> Change {
    let mut args = vec!["mcp", verb];
    let dir = match scope {
        Scope::User => {
            args.extend(["--scope", "user"]);
            None
        }
        Scope::Project(dir) => Some(dir.as_path()),
    };
    args.extend(rest);
    Change::command("claude", &args, dir)
}

pub fn connect(
    machine: &Machine,
    client: Client,
    espx: &Path,
    scope: &Scope,
) -> Result<Change, Error> {
    let espx = espx.display().to_string();
    match client {
        Client::ClaudeCode => Ok(claude_code("add", scope, &[SERVER, "--", &espx, "mcp"])),
        Client::Codex => Ok(Change::command(
            "codex",
            &["mcp", "add", SERVER, "--", &espx, "mcp"],
            None,
        )),
        Client::Cursor | Client::Vscode | Client::ClaudeDesktop => {
            let path = machine.config_file(client, scope);
            let mut root = read_json(&path)?.unwrap_or_else(|| Value::Object(Map::new()));
            servers_mut(&mut root, client.servers_key(), &path)?
                .insert(SERVER.to_string(), client.entry(&espx));
            Ok(Change::File {
                content: pretty(&root, &path)?,
                path,
            })
        }
    }
}

pub fn disconnect(machine: &Machine, client: Client, scope: &Scope) -> Result<Change, Error> {
    let removal = match client {
        Client::ClaudeCode => claude_code("remove", scope, &[SERVER]),
        Client::Codex => Change::command("codex", &["mcp", "remove", SERVER], None),
        Client::Cursor | Client::Vscode | Client::ClaudeDesktop => {
            return remove_entry(machine, client, scope);
        }
    };
    match configured(machine, client, scope)? {
        Some(_) => Ok(removal),
        None => Ok(Change::Unchanged),
    }
}

fn remove_entry(machine: &Machine, client: Client, scope: &Scope) -> Result<Change, Error> {
    let path = machine.config_file(client, scope);
    let Some(mut root) = read_json(&path)? else {
        return Ok(Change::Unchanged);
    };
    let removed = servers_mut(&mut root, client.servers_key(), &path)?
        .remove(SERVER)
        .is_some();
    if !removed {
        return Ok(Change::Unchanged);
    }
    Ok(Change::File {
        content: pretty(&root, &path)?,
        path,
    })
}

pub fn apply(machine: &Machine, change: &Change) -> Result<(), Error> {
    match change {
        Change::Command { program, args, dir } => run(machine, program, args, dir.as_deref()),
        Change::File { path, content } => write(path, content),
        Change::Unchanged => Ok(()),
    }
}

fn run(machine: &Machine, program: &str, args: &[String], dir: Option<&Path>) -> Result<(), Error> {
    let command = shell_line(program, args);
    let Some(binary) = machine.find(program) else {
        return Err(Error::ClientNotFound {
            program: program.to_string(),
            command,
        });
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = exec::capture(&binary, &args, Some(&machine.environment(&binary)), dir)?;
    if output.status.success() {
        return Ok(());
    }
    let code = exec::exit_code(output.status)?;
    let detail = [&output.stderr, &output.stdout]
        .into_iter()
        .find_map(|stream| {
            String::from_utf8_lossy(stream)
                .lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| format!("exit code {code}"));
    Err(Error::ClientCommandFailed { command, detail })
}

fn write(path: &Path, content: &str) -> Result<(), Error> {
    let failed = |source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let mut staged = path.as_os_str().to_os_string();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    std::fs::write(&staged, content).map_err(failed)?;
    std::fs::rename(&staged, path).map_err(failed)
}

fn configured(machine: &Machine, client: Client, scope: &Scope) -> Result<Option<Server>, Error> {
    match client {
        Client::ClaudeCode => claude_code_server(machine, scope),
        Client::Codex => codex_server(&machine.config_file(client, scope)),
        Client::Cursor | Client::Vscode | Client::ClaudeDesktop => {
            let path = machine.config_file(client, scope);
            Ok(read_json(&path)?
                .as_ref()
                .and_then(|root| espx_entry(root, client.servers_key())))
        }
    }
}

fn espx_entry(holder: &Value, key: &str) -> Option<Server> {
    holder.get(key)?.get(SERVER).map(Server::of_json)
}

fn claude_code_server(machine: &Machine, scope: &Scope) -> Result<Option<Server>, Error> {
    let settings = read_json(&machine.config_file(Client::ClaudeCode, scope))?;
    let user = settings
        .as_ref()
        .and_then(|root| espx_entry(root, "mcpServers"));
    let Scope::Project(dir) = scope else {
        return Ok(user);
    };
    let local = settings
        .as_ref()
        .and_then(|root| {
            root.get("projects")?
                .get(dir.display().to_string().as_str())
        })
        .and_then(|project| espx_entry(project, "mcpServers"));
    let shared = read_json(&dir.join(".mcp.json"))?
        .as_ref()
        .and_then(|root| espx_entry(root, "mcpServers"));
    Ok(local.or(shared).or(user))
}

fn codex_server(path: &Path) -> Result<Option<Server>, Error> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    let table: toml::Table =
        text.parse()
            .map_err(|error: toml::de::Error| Error::ClientConfig {
                path: path.display().to_string(),
                problem: format!("is not valid TOML ({})", error.message()),
            })?;
    Ok(table
        .get("mcp_servers")
        .and_then(|servers| servers.get(SERVER))
        .map(Server::of_toml))
}

fn read_text(path: &Path) -> Result<Option<String>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::ClientConfig {
            path: path.display().to_string(),
            problem: format!("cannot be read ({error})"),
        }),
    }
}

fn read_json(path: &Path) -> Result<Option<Value>, Error> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| Error::ClientConfig {
            path: path.display().to_string(),
            problem: format!("is not valid JSON ({error})"),
        })
}

fn servers_mut<'a>(
    root: &'a mut Value,
    key: &str,
    path: &Path,
) -> Result<&'a mut Map<String, Value>, Error> {
    let problem = |problem: String| Error::ClientConfig {
        path: path.display().to_string(),
        problem,
    };
    root.as_object_mut()
        .ok_or_else(|| problem("does not hold a JSON object".to_string()))?
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| problem(format!("has a `{key}` that is not an object")))
}

fn pretty(root: &Value, path: &Path) -> Result<String, Error> {
    let mut text = serde_json::to_string_pretty(root).map_err(|error| Error::ClientConfig {
        path: path.display().to_string(),
        problem: format!("cannot be written back as JSON ({error})"),
    })?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");

    struct Scratch {
        root: PathBuf,
        machine: Machine,
    }

    fn fixture(name: &str, to: &Path) {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(FIXTURES).join(name), to).unwrap();
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let root =
                std::env::temp_dir().join(format!("espx-clients-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let home = root.join("home");
            let machine = Machine {
                config: root.join("config"),
                claude: home.clone(),
                codex: home.join(".codex"),
                espx_bin: root.join("espx-home").join("bin"),
                beside: None,
                applications: vec![root.join("Applications")],
                search: vec![root.join("bin")],
                home,
            };
            Scratch { root, machine }
        }

        fn everything(name: &str) -> Scratch {
            let scratch = Scratch::new(name);
            let machine = &scratch.machine;
            fixture(
                "clients-claude.json",
                &machine.config_file(Client::ClaudeCode, &Scope::User),
            );
            fixture(
                "clients-codex.toml",
                &machine.config_file(Client::Codex, &Scope::User),
            );
            fixture(
                "clients-cursor.json",
                &machine.config_file(Client::Cursor, &Scope::User),
            );
            fixture(
                "clients-vscode.json",
                &machine.config_file(Client::Vscode, &Scope::User),
            );
            fixture(
                "clients-claude-desktop.json",
                &machine.config_file(Client::ClaudeDesktop, &Scope::User),
            );
            scratch.program(
                "claude",
                "echo \"$@\" >> \"$0.log\"",
                ">> \"%~dpn0.log\" echo %*",
            );
            scratch.program(
                "codex",
                "echo 'Error: no MCP server named espx' >&2; exit 2",
                "echo Error: no MCP server named espx>&2& exit /b 2",
            );
            scratch
        }

        #[cfg(unix)]
        fn program(&self, name: &str, body: &str, _windows: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let path = self.root.join("bin").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        }

        #[cfg(windows)]
        fn program(&self, name: &str, _unix: &str, body: &str) -> PathBuf {
            let path = self.root.join("bin").join(format!("{name}.cmd"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
            path
        }

        fn state(&self, client: Client) -> State {
            state(&self.machine, client, &Scope::User)
        }

        fn json(&self, client: Client) -> Value {
            let path = self.machine.config_file(client, &Scope::User);
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        }
    }

    #[test]
    fn states_read_each_clients_own_config() {
        let scratch = Scratch::everything("states");
        let states = states(&scratch.machine, &Scope::User);
        let summary: Vec<(Client, bool, bool)> = states
            .iter()
            .map(|state| (state.client, state.installed, state.connected()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Client::ClaudeCode, true, true),
                (Client::Codex, true, true),
                (Client::Cursor, true, false),
                (Client::Vscode, true, true),
                (Client::ClaudeDesktop, true, false),
            ]
        );
        assert!(states.iter().all(|state| state.problem.is_none()));
        assert_eq!(
            states[0].server.as_ref().unwrap().line(),
            "/Users/me/.espx/bin/espx mcp"
        );
        assert_eq!(
            states[0].found,
            program_in(&scratch.root.join("bin"), "claude")
        );
        assert_eq!(
            states[1].server.as_ref().unwrap().command,
            "/Users/me/.espx/bin/espx"
        );

        let empty = Scratch::new("empty");
        for state in super::states(&empty.machine, &Scope::User) {
            assert!(!state.installed && !state.connected(), "{state:?}");
            assert_eq!(state.problem, None);
        }
    }

    #[test]
    fn claude_code_projects_see_local_shared_and_user_servers() {
        let scratch = Scratch::everything("claude-scopes");
        let project = |dir: &str| {
            state(
                &scratch.machine,
                Client::ClaudeCode,
                &Scope::Project(PathBuf::from(dir)),
            )
            .server
            .unwrap()
            .command
        };
        assert_eq!(
            project("/Users/me/code/blinky"),
            "/Users/me/code/espx/target/debug/espx"
        );
        assert_eq!(
            project("/Users/me/code/website"),
            "/Users/me/.espx/bin/espx"
        );
        let shared = scratch.root.join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(
            shared.join(".mcp.json"),
            r#"{"mcpServers":{"espx":{"command":"espx","args":["mcp"]}}}"#,
        )
        .unwrap();
        assert_eq!(project(shared.to_str().unwrap()), "espx");
    }

    #[test]
    fn connect_and_disconnect_touch_only_espx_in_json_files() {
        let scratch = Scratch::everything("files");
        let espx = Path::new("/opt/espx/bin/espx");

        let change = connect(&scratch.machine, Client::Cursor, espx, &Scope::User).unwrap();
        apply(&scratch.machine, &change).unwrap();
        let cursor = scratch.json(Client::Cursor);
        assert_eq!(
            cursor["mcpServers"]["espx"]["command"],
            "/opt/espx/bin/espx"
        );
        assert_eq!(cursor["mcpServers"]["espx"]["args"][0], "mcp");
        assert_eq!(cursor["mcpServers"]["playwright"]["command"], "npx");
        assert!(scratch.state(Client::Cursor).connected());

        let change = disconnect(&scratch.machine, Client::Cursor, &Scope::User).unwrap();
        apply(&scratch.machine, &change).unwrap();
        let cursor = scratch.json(Client::Cursor);
        assert!(cursor["mcpServers"].get("espx").is_none());
        assert_eq!(cursor["mcpServers"]["playwright"]["command"], "npx");
        assert!(!scratch.state(Client::Cursor).connected());
        assert_eq!(
            disconnect(&scratch.machine, Client::Cursor, &Scope::User).unwrap(),
            Change::Unchanged
        );

        let change = disconnect(&scratch.machine, Client::Vscode, &Scope::User).unwrap();
        apply(&scratch.machine, &change).unwrap();
        let vscode = scratch.json(Client::Vscode);
        assert!(vscode["servers"].get("espx").is_none());
        assert_eq!(vscode["servers"]["fetch"]["command"], "uvx");
        assert_eq!(vscode["inputs"], json!([]));
        let change = connect(&scratch.machine, Client::Vscode, espx, &Scope::User).unwrap();
        apply(&scratch.machine, &change).unwrap();
        assert_eq!(
            scratch.json(Client::Vscode)["servers"]["espx"]["type"],
            "stdio"
        );

        let change = connect(&scratch.machine, Client::ClaudeDesktop, espx, &Scope::User).unwrap();
        let Change::File { path, content } = &change else {
            panic!("Claude Desktop is configured by file: {change:?}");
        };
        assert!(path.ends_with("Claude/claude_desktop_config.json"));
        let keys: Vec<&str> = content
            .lines()
            .filter_map(|line| line.strip_prefix("  \"")?.split('"').next())
            .collect();
        assert_eq!(keys, ["mcpServers", "globalShortcut"]);
        assert!(!scratch.machine.home.join(".cursor/mcp.json.new").exists());
    }

    #[test]
    fn json_files_are_created_and_refused_when_malformed() {
        let scratch = Scratch::new("create");
        let project = scratch.root.join("blinky");
        let espx = Path::new("/opt/espx/bin/espx");
        let change = connect(
            &scratch.machine,
            Client::Vscode,
            espx,
            &Scope::Project(project.clone()),
        )
        .unwrap();
        apply(&scratch.machine, &change).unwrap();
        let written: Value = serde_json::from_str(
            &std::fs::read_to_string(project.join(".vscode/mcp.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            written,
            json!({"servers": {"espx": {"type": "stdio", "command": "/opt/espx/bin/espx", "args": ["mcp"]}}})
        );

        let cursor = scratch.machine.config_file(Client::Cursor, &Scope::User);
        std::fs::create_dir_all(cursor.parent().unwrap()).unwrap();
        for (text, problem) in [
            ("{ not json", "is not valid JSON"),
            ("[1]", "does not hold a JSON object"),
            (
                r#"{"mcpServers": 3}"#,
                "has a `mcpServers` that is not an object",
            ),
        ] {
            std::fs::write(&cursor, text).unwrap();
            let error = connect(&scratch.machine, Client::Cursor, espx, &Scope::User).unwrap_err();
            assert!(matches!(error, Error::ClientConfig { .. }), "{error:?}");
            assert!(error.to_string().contains(problem), "{error}");
        }
        std::fs::write(&cursor, "{ not json").unwrap();
        let state = scratch.state(Client::Cursor);
        assert!(state
            .problem
            .as_ref()
            .unwrap()
            .contains("is not valid JSON"));
        assert!(!state.connected());
    }

    #[test]
    fn command_clients_run_their_own_cli() {
        let scratch = Scratch::everything("commands");
        let espx = Path::new("/Users/me/.espx/bin/espx");
        let user = connect(&scratch.machine, Client::ClaudeCode, espx, &Scope::User).unwrap();
        let Change::Command { program, args, dir } = &user else {
            panic!("Claude Code is configured by its CLI: {user:?}");
        };
        assert_eq!(
            shell_line(program, args),
            "claude mcp add --scope user espx -- /Users/me/.espx/bin/espx mcp"
        );
        assert_eq!(dir, &None);
        apply(&scratch.machine, &user).unwrap();
        let removal = disconnect(&scratch.machine, Client::ClaudeCode, &Scope::User).unwrap();
        apply(&scratch.machine, &removal).unwrap();
        let log = std::fs::read_to_string(scratch.root.join("bin/claude.log")).unwrap();
        assert_eq!(
            log.replace('"', "").lines().collect::<Vec<_>>(),
            [
                "mcp add --scope user espx -- /Users/me/.espx/bin/espx mcp",
                "mcp remove --scope user espx"
            ]
        );

        let project = connect(
            &scratch.machine,
            Client::ClaudeCode,
            espx,
            &Scope::Project(PathBuf::from("/work")),
        )
        .unwrap();
        let Change::Command { program, args, dir } = &project else {
            panic!("{project:?}");
        };
        assert_eq!(
            shell_line(program, args),
            "claude mcp add espx -- /Users/me/.espx/bin/espx mcp"
        );
        assert_eq!(dir.as_deref(), Some(Path::new("/work")));

        let codex = connect(
            &scratch.machine,
            Client::Codex,
            Path::new("/Apps/My Tools/espx"),
            &Scope::User,
        )
        .unwrap();
        let Change::Command { program, args, .. } = &codex else {
            panic!("{codex:?}");
        };
        let quoted = if cfg!(windows) {
            "\"/Apps/My Tools/espx\""
        } else {
            "'/Apps/My Tools/espx'"
        };
        assert_eq!(
            shell_line(program, args),
            format!("codex mcp add espx -- {quoted} mcp")
        );
        let failed = apply(&scratch.machine, &codex).unwrap_err();
        assert_eq!(
            failed.to_string(),
            format!("`codex mcp add espx -- {quoted} mcp` failed: Error: no MCP server named espx. Run it in a terminal to see why.")
        );

        let bare = Scratch::new("bare");
        let missing = apply(&bare.machine, &user).unwrap_err();
        assert!(
            matches!(missing, Error::ClientNotFound { .. }),
            "{missing:?}"
        );
        assert!(missing
            .to_string()
            .contains("claude mcp add --scope user espx"));
        assert_eq!(
            disconnect(&bare.machine, Client::ClaudeCode, &Scope::User).unwrap(),
            Change::Unchanged
        );
        assert_eq!(
            disconnect(&bare.machine, Client::Codex, &Scope::User).unwrap(),
            Change::Unchanged
        );
    }

    #[test]
    fn apps_are_found_by_their_data_bundle_or_launcher() {
        let scratch = Scratch::new("apps");
        assert!(!scratch.state(Client::ClaudeDesktop).installed);
        std::fs::create_dir_all(scratch.root.join("Applications/Claude.app")).unwrap();
        assert!(scratch.state(Client::ClaudeDesktop).installed);
        assert!(!scratch.state(Client::Vscode).installed);
        scratch.program("code", "exit 0", "exit /b 0");
        assert!(scratch.state(Client::Vscode).installed);
        assert!(!scratch.state(Client::Cursor).installed);
        std::fs::create_dir_all(scratch.machine.home.join(".cursor")).unwrap();
        assert!(scratch.state(Client::Cursor).installed);
    }

    #[test]
    fn the_espx_binary_is_found_in_espx_home_then_beside_then_on_the_path() {
        let mut scratch = Scratch::new("espx");
        let error = scratch.machine.espx().unwrap_err();
        assert!(matches!(error, Error::EspxNotFound { .. }), "{error:?}");
        let found = |dir: &Path| paths::canonical_or(program_in(dir, "espx").unwrap());
        let on_path = scratch.program("espx", "exit 0", "exit /b 0");
        let copy = |dir: &Path| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::copy(&on_path, dir.join(on_path.file_name().unwrap())).unwrap();
        };
        assert_eq!(
            scratch.machine.espx().unwrap(),
            found(&scratch.root.join("bin"))
        );
        let beside = scratch.root.join("app");
        copy(&beside);
        scratch.machine.beside = Some(beside.clone());
        assert_eq!(scratch.machine.espx().unwrap(), found(&beside));
        copy(&scratch.machine.espx_bin);
        assert_eq!(
            scratch.machine.espx().unwrap(),
            found(&scratch.machine.espx_bin)
        );
    }

    #[test]
    fn wire_names_are_snake_case() {
        assert_eq!(
            serde_json::to_value(Client::ClaudeDesktop).unwrap(),
            "claude_desktop"
        );
        assert_eq!(
            serde_json::to_value(Change::Unchanged).unwrap(),
            json!({"change": "unchanged"})
        );
        assert_eq!(
            Client::ALL.map(Client::flag),
            ["claude-code", "codex", "cursor", "vscode", "claude-desktop"]
        );
    }
}
