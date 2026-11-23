#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::unwrap_used
)]

use serde_json::{json, Value};
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const ESPX: &str = env!("CARGO_BIN_EXE_espx");
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");

struct Server {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<String>,
    next: u64,
    home: PathBuf,
}

struct Answer {
    result: Value,
    notifications: Vec<Value>,
}

impl Server {
    fn start(name: &str) -> (Server, PathBuf) {
        let root = std::env::temp_dir().join(format!("espx-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = fake_home(&root.join("home"));
        let project = project_in(&root);
        (Server::spawn(home, &project), project)
    }

    fn spawn(home: PathBuf, project: &Path) -> Server {
        let mut child = Command::new(ESPX)
            .arg("mcp")
            .current_dir(project)
            .env("ESPX_HOME", &home)
            .env("ESPX_NO_UPDATE_CHECK", "1")
            .env_remove("RUSTUP_TOOLCHAIN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn espx mcp");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Server {
            child,
            stdin,
            rx,
            next: 0,
            home,
        };
        let init = server.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "conformance", "version": "1.0" }
            }),
        );
        assert_eq!(init.result["serverInfo"]["name"], "espx");
        assert!(init.result["capabilities"]["tools"].is_object());
        assert!(init.result["capabilities"]["resources"].is_object());
        assert!(init.result["capabilities"]["prompts"].is_object());
        assert!(init.result["instructions"]
            .as_str()
            .unwrap()
            .contains("job_wait"));
        server.notify("notifications/initialized", json!({}));
        server
    }

    fn send(&mut self, message: &Value) {
        eprintln!("-> {message}");
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        let mut message = json!({"jsonrpc": "2.0", "method": method});
        message["params"] = params;
        self.send(&message);
    }

    fn begin(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        message["params"] = params;
        self.send(&message);
        id
    }

    fn wait_for(&mut self, id: u64, timeout: Duration) -> Answer {
        let deadline = Instant::now() + timeout;
        let mut notifications = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .rx
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no answer to request {id}"));
            eprintln!("<- {}", &line[..line.len().min(400)]);
            let message: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
                panic!("stdout carried something other than JSON-RPC: {line} ({e})")
            });
            assert_eq!(message["jsonrpc"], "2.0");
            if message.get("id").is_none() {
                notifications.push(message);
                continue;
            }
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                panic!("request {id} failed: {error}");
            }
            return Answer {
                result: message["result"].clone(),
                notifications,
            };
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Answer {
        let id = self.begin(method, params);
        self.wait_for(id, Duration::from_secs(60))
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let mut params = json!({ "name": tool });
        params["arguments"] = arguments;
        self.request("tools/call", params).result
    }

    fn audit(&self) -> String {
        std::fs::read_to_string(self.home.join("agent.log")).unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
fn script(path: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(windows)]
const FAKE_TOOL: &str = r##"
use std::path::Path;
use std::time::Duration;
fn fixture(name: &str) { print!("{}", std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()); }
fn sleep(seconds: u64) { std::thread::sleep(Duration::from_secs(seconds)); }
fn main() {
    let mut args = std::env::args();
    let tool = args.next().unwrap_or_default();
    let tool = Path::new(&tool).file_stem().unwrap().to_string_lossy().into_owned();
    let verb = args.next().unwrap_or_default();
    match (tool.as_str(), verb.as_str()) {
        ("espflash", "--version") => println!("espflash 4.5.0"),
        ("espflash", "list-ports") => fixture("list-ports-none.txt"),
        ("cargo-espflash", _) => println!("cargo-espflash 4.5.0"),
        ("esp-generate", _) => println!("esp-generate 1.3.0"),
        ("rustup", "--version") => println!("rustup 1.29.0"),
        ("rustup", "toolchain") => fixture("rustup-toolchain-list.txt"),
        ("rustup", "target") => fixture("rustup-target-list.txt"),
        ("rustup", "component") => fixture("rustup-component-list.txt"),
        ("cargo", "--version") => println!("cargo 1.98.1"),
        ("cargo", "build") => {
            eprintln!("   Compiling c6demo v0.1.0");
            if Path::new("slow").exists() { sleep(30); }
            sleep(4);
            if Path::new("broken").exists() {
                println!("{}", r#"{"reason":"compiler-message","message":{"level":"error","code":{"code":"E0425"},"message":"cannot find value `led` in this scope","spans":[{"is_primary":true,"file_name":"src/bin/main.rs","line_start":31,"column_start":5}],"rendered":"error[E0425]: cannot find value `led` in this scope\n  --> src/bin/main.rs:31:5\n"}}"#);
                println!("{}", r#"{"reason":"compiler-message","message":{"level":"error","code":null,"message":"aborting due to 1 previous error","spans":[],"rendered":"error: aborting due to 1 previous error\n"}}"#);
                eprintln!("error: could not compile c6demo");
                std::process::exit(101);
            }
            eprintln!("    Finished `release` profile [optimized] target(s)");
        }
        _ => std::process::exit(2),
    }
}
"##;

#[cfg(windows)]
fn fake_tool() -> &'static Path {
    static TOOL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    TOOL.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("espx-mcp-tool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("tool.rs");
        let fixtures = format!("const FIXTURES: &str = r\"{FIXTURES}\";");
        std::fs::write(&source, format!("{fixtures}{FAKE_TOOL}")).unwrap();
        let tool = dir.join("tool.exe");
        let compiled = Command::new("rustc")
            .args(["--edition", "2021", "-o"])
            .arg(&tool)
            .arg(&source)
            .status()
            .expect("run rustc");
        assert!(compiled.success(), "the fake tool compiles");
        tool
    })
}

#[cfg(windows)]
fn fake_home(home: &Path) -> PathBuf {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for name in [
        "espflash",
        "cargo-espflash",
        "cargo",
        "rustup",
        "esp-generate",
    ] {
        std::fs::copy(fake_tool(), bin.join(format!("{name}.exe"))).unwrap();
    }
    home.to_path_buf()
}

#[cfg(windows)]
fn reachable(socket: &Path) -> bool {
    let address = std::fs::read_to_string(socket).unwrap_or_default();
    let port = address.split(' ').next().and_then(|port| port.parse().ok());
    port.is_some_and(|port: u16| std::net::TcpStream::connect(("127.0.0.1", port)).is_ok())
}

#[cfg(unix)]
fn reachable(socket: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(socket).is_ok()
}

#[cfg(unix)]
fn fake_home(home: &Path) -> PathBuf {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(
        &bin.join("espflash"),
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo \"espflash 4.5.0\" ;;\n  list-ports) cat \"{FIXTURES}/list-ports-none.txt\" ;;\n  *) exit 2 ;;\nesac\n"
        ),
    );
    script(
        &bin.join("cargo-espflash"),
        "#!/bin/sh\necho \"cargo-espflash 4.5.0\"\n",
    );
    script(
        &bin.join("cargo"),
        r#"#!/bin/sh
case "$1" in
  --version) echo "cargo 1.98.1" ;;
  build)
    echo "   Compiling c6demo v0.1.0" >&2
    if [ -f slow ]; then sleep 30; fi
    sleep 4
    if [ -f broken ]; then
      echo '{"reason":"compiler-message","message":{"level":"error","code":{"code":"E0425"},"message":"cannot find value `led` in this scope","spans":[{"is_primary":true,"file_name":"src/bin/main.rs","line_start":31,"column_start":5}],"rendered":"error[E0425]: cannot find value `led` in this scope\\n  --> src/bin/main.rs:31:5\\n"}}'
      echo '{"reason":"compiler-message","message":{"level":"error","code":null,"message":"aborting due to 1 previous error","spans":[],"rendered":"error: aborting due to 1 previous error\\n"}}'
      echo "error: could not compile c6demo" >&2
      exit 101
    fi
    echo "    Finished \`release\` profile [optimized] target(s)" >&2 ;;
  *) exit 2 ;;
esac
"#,
    );
    script(
        &bin.join("rustup"),
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  --version) echo \"rustup 1.29.0\" ;;\n  toolchain) cat \"{FIXTURES}/rustup-toolchain-list.txt\" ;;\n  target) cat \"{FIXTURES}/rustup-target-list.txt\" ;;\n  component) cat \"{FIXTURES}/rustup-component-list.txt\" ;;\n  *) exit 2 ;;\nesac\n"
        ),
    );
    script(
        &bin.join("esp-generate"),
        "#!/bin/sh\necho \"esp-generate 1.3.0\"\n",
    );
    home.to_path_buf()
}

fn project_in(root: &Path) -> PathBuf {
    let project = root.join("c6demo");
    std::fs::create_dir_all(project.join(".cargo")).unwrap();
    std::fs::create_dir_all(project.join("src/bin")).unwrap();
    for (from, to) in [
        ("Cargo-c6.toml", "Cargo.toml"),
        ("rust-toolchain-c6.toml", "rust-toolchain.toml"),
        ("cargo-config-c6.toml", ".cargo/config.toml"),
    ] {
        std::fs::copy(Path::new(FIXTURES).join(from), project.join(to)).unwrap();
    }
    let source = (1..=50).fold(String::new(), |mut text, n| {
        let _ = writeln!(text, "// line {n}");
        text
    });
    std::fs::write(project.join("src/bin/main.rs"), source).unwrap();
    project
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

#[test]
fn flash_reads_check_their_range_before_the_board() {
    let (mut server, _project) = Server::start("flash-read");
    let tools = server.request("tools/list", json!({})).result["tools"].clone();
    let find = |name: &str| {
        tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(find("board_firmware")["annotations"]["readOnlyHint"], false);
    assert!(find("flash_read")["inputSchema"]["properties"]["address"].is_object());
    let long = server.call("flash_read", json!({"address": "0x8000", "length": 8192}));
    assert_eq!(long["isError"], true);
    assert!(text(&long).contains("pass path"), "{}", text(&long));
    let empty = server.call("flash_read", json!({"address": 0, "length": "0x0"}));
    assert_eq!(empty["isError"], true);
    assert_eq!(empty["structuredContent"]["error"]["code"], "flash_range");
}

#[test]
fn live_reads_check_their_arguments_before_the_board() {
    let (mut server, _project) = Server::start("live-read");
    let tools = server.request("tools/list", json!({})).result["tools"].clone();
    let find = |name: &str| {
        tools
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
            .clone()
    };
    for name in ["memory_read", "pins_read"] {
        assert_eq!(find(name)["annotations"]["readOnlyHint"], true, "{name}");
    }
    assert!(find("memory_read")["inputSchema"]["properties"]["as"].is_object());
    let neither = server.call("memory_read", json!({}));
    assert_eq!(neither["isError"], true);
    assert!(
        text(&neither).contains("symbol or address"),
        "{}",
        text(&neither)
    );
    let both = server.call("memory_read", json!({"symbol": "COUNTER", "address": 4}));
    assert_eq!(both["isError"], true);
    let kind = server.call("memory_read", json!({"symbol": "COUNTER", "as": "u128"}));
    assert_eq!(kind["isError"], true);
    assert!(text(&kind).contains("f32"), "{}", text(&kind));
    let unknown = server.call("pins_read", json!({"gpio": [1], "extra": true}));
    assert_eq!(unknown["isError"], true);
}

#[test]
fn tools_list_and_data_tools() {
    let (mut server, project) = Server::start("list");
    let tools = server.request("tools/list", json!({})).result["tools"].clone();
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 27);
    let find = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    assert_eq!(find("flash")["annotations"]["destructiveHint"], true);
    assert_eq!(find("erase")["annotations"]["destructiveHint"], true);
    assert_eq!(find("monitor_read")["annotations"]["readOnlyHint"], true);
    assert_eq!(find("build")["annotations"]["readOnlyHint"], false);
    assert!(find("monitor_read")["inputSchema"]["properties"]["since"].is_object());

    let chips = server.call("chips", json!({}));
    assert_eq!(chips["isError"], false);
    assert_eq!(
        chips["structuredContent"]["chips"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    assert!(text(&chips).starts_with("espx supports 9 chips"));

    let doctor = server.call("doctor", json!({}));
    assert!(doctor["structuredContent"]["checks"].is_array());
    assert!(doctor["structuredContent"]["summary"].is_string());

    let bad = server.call("chips", json!({"nope": 1}));
    assert_eq!(bad["isError"], true);
    assert_eq!(
        bad["structuredContent"]["error"]["code"],
        "invalid_arguments"
    );

    let unbuilt = server.call("memory_map", json!({}));
    assert_eq!(unbuilt["isError"], true);
    assert_eq!(unbuilt["structuredContent"]["error"]["code"], "not_built");
    let release = project.join("target/riscv32imac-unknown-none-elf/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::copy(
        Path::new(FIXTURES).join("memtest-c6.elf"),
        release.join("c6demo"),
    )
    .unwrap();
    let map = server.call("memory_map", json!({"top": 3}));
    assert_eq!(map["isError"], false, "{}", text(&map));
    assert!(
        text(&map).starts_with("c6demo for the ESP32-C6: Flash "),
        "{}",
        text(&map)
    );
    assert!(text(&map).contains("the rest"), "{}", text(&map));
    assert!(
        text(&map).contains("Biggest crates in Flash: "),
        "{}",
        text(&map)
    );
    let footprint = &map["structuredContent"]["footprint"];
    assert_eq!(footprint["symbols"].as_array().unwrap().len(), 3);
    assert_eq!(footprint["regions"][1]["name"], "RAM");
    let statics = server.call("memory_map", json!({"region": "RAM", "crate": "memtest"}));
    assert!(
        text(&statics).contains("memtest::BUFFER 64 B"),
        "{}",
        text(&statics)
    );
    let wrong = server.call("memory_map", json!({"region": "psram"}));
    assert_eq!(
        wrong["structuredContent"]["error"]["code"],
        "unknown_region"
    );

    let catalog = server.call("board_catalog", json!({"board": "xiao-esp32c6"}));
    assert!(text(&catalog).contains("GPIO15"));

    let context = server.call("context", json!({"board": "xiao-esp32c6"}));
    assert!(text(&context).contains("## The espx loop"));
    assert!(text(&context).contains("## Attached"));

    let resources = server.request("resources/list", json!({})).result;
    assert!(resources["resources"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["uri"] == "espx://project/context"));
    let read = server
        .request(
            "resources/read",
            json!({"uri": "espx://catalog/xiao-esp32c6"}),
        )
        .result;
    assert!(read["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("XIAO"));
    let prompt = server
        .request(
            "prompts/get",
            json!({"name": "debug-crash", "arguments": {}}),
        )
        .result;
    assert_eq!(prompt["messages"][0]["role"], "user");

    let devices = server.call("devices", json!({}));
    assert!(devices["structuredContent"]["boards"].is_array());

    let audit = server.audit();
    assert!(audit.contains("\"tool\":\"chips\""), "{audit}");
    assert!(audit.contains("\"client\":\"conformance\""));
}

#[test]
fn replayed_sessions_run_on_the_hub_with_writes_resets_and_scripts() {
    let (mut server, _) = Server::start("monitor");
    let hello = std::fs::canonicalize(format!("{FIXTURES}/recording-c6-hello.jsonl")).unwrap();
    let started = server.call("monitor_start", json!({"replay": hello}));
    let session = started["structuredContent"]["session"].as_u64().unwrap();
    let port = started["structuredContent"]["port"]
        .as_str()
        .unwrap()
        .to_string();
    let read = server.call(
        "monitor_read",
        json!({"session": session, "since": "boot", "until": "Hello world!", "wait_s": 20}),
    );
    let body = text(&read);
    assert_eq!(
        read["structuredContent"]["matched"], "Hello world!",
        "{body}"
    );
    assert!(body.contains("Matched `Hello world!`"), "{body}");
    assert!(body.contains("INFO - Hello world!"));
    assert!(body.contains("--- boot: reset over USB"), "{body}");
    assert!(!body.contains('\u{1b}'));
    assert!(read["structuredContent"]["cursor"].as_u64().unwrap() > 0);

    let warnings = server.call(
        "monitor_read",
        json!({"since": "boot", "level": "warn", "wait_s": 1}),
    );
    assert!(!text(&warnings).contains("Hello world!"));

    let written = server.call("monitor_write", json!({"data": "help"}));
    assert_eq!(written["isError"], false, "{written}");
    assert_eq!(written["structuredContent"]["bytes"], 5);

    let reset = server.call("reset", json!({"port": port}));
    assert_eq!(reset["isError"], false, "{reset}");
    assert!(
        text(&reset).contains("it booted again (reset over USB"),
        "{}",
        text(&reset)
    );
    let scripted = server.call(
        "monitor_read",
        json!({"since": "boot", "expect": ["ESP-ROM", "Hello world!"], "wait_s": 20}),
    );
    assert!(
        text(&scripted).contains("Matched all 2 expected patterns, the last `Hello world!`."),
        "{}",
        text(&scripted)
    );
    assert_eq!(
        scripted["structuredContent"]["expected"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    server.call("reset", json!({"port": port}));
    let rejected = server.call(
        "monitor_read",
        json!({"since": "boot", "reject": ["Hello world"], "wait_s": 20}),
    );
    assert_eq!(
        rejected["structuredContent"]["rejected"]["pattern"],
        "Hello world"
    );
    assert!(text(&rejected).contains("Rejected: `Hello world` matched"));

    let resource = server
        .request(
            "resources/read",
            json!({"uri": format!("espx://boards/{}/log", urlencode(&port))}),
        )
        .result;
    assert!(resource["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Hello world!"));
    server.call("monitor_stop", json!({"session": session}));
}

#[test]
fn replayed_boots_and_panics_are_named_in_the_summary() {
    let (mut server, _) = Server::start("reboots");
    let hello = std::fs::canonicalize(format!("{FIXTURES}/recording-c6-hello.jsonl")).unwrap();
    let watchdog = format!("{FIXTURES}/recording-c6-watchdog.jsonl");
    server.call("monitor_start", json!({"replay": watchdog}));
    let read = server.call(
        "monitor_read",
        json!({"since": "start", "until": "never printed", "wait_s": 4}),
    );
    let summary = text(&read);
    assert!(summary.contains("watchdog reset"), "{summary}");
    assert!(summary.contains("rebooted by the watchdog"), "{summary}");
    server.call("monitor_stop", json!({}));

    let panic = format!("{FIXTURES}/recording-c6-panicreset.jsonl");
    server.call("monitor_start", json!({"replay": panic}));
    let read = server.call(
        "monitor_read",
        json!({"since": "start", "reject": ["planted panic"], "wait_s": 10}),
    );
    let summary = text(&read);
    assert!(summary.contains("Rejected: `planted panic`"), "{summary}");
    let read = server.call(
        "monitor_read",
        json!({"since": "start", "until": "never printed", "wait_s": 4}),
    );
    let summary = text(&read);
    assert!(
        summary.contains("The firmware panicked: panicked at src/bin/main.rs:27:9"),
        "{summary}"
    );
    assert!(summary.contains("rebooted after a panic"), "{summary}");

    let flash = server.call(
        "flash",
        json!({"port": format!("replay:{}", hello.display()), "wait_s": 20}),
    );
    assert_eq!(flash["isError"], true);
}

#[test]
fn replayed_numbers_come_back_as_series() {
    let (mut server, _) = Server::start("series");
    let plot = format!("{FIXTURES}/recording-c6-plot.jsonl");
    server.call("monitor_start", json!({"replay": plot}));
    let read = server.call(
        "monitor_read",
        json!({"since": "start", "until": "Uptime: [0-9]{4} ms", "wait_s": 10}),
    );
    let summary = text(&read);
    assert!(summary.contains("Values: temp "), "{summary}");
    assert!(summary.contains("Uptime "), "{summary}");
    let series = read["structuredContent"]["series"].as_array().unwrap();
    let names: Vec<&str> = series
        .iter()
        .map(|series| series["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["temp", "hum", "value 1", "value 2", "value 3", "Uptime"]
    );
    assert_eq!(series[5]["unit"], "ms");
    assert!(series[0]["count"].as_u64().unwrap() >= 10);
}

#[test]
fn joining_an_open_session_resets_it_reads_from_the_join_and_gives_it_the_firmware() {
    let (mut server, project) = Server::start("joined");
    let panic = format!("{FIXTURES}/recording-c6-panicreset.jsonl");
    let first = server.call("monitor_start", json!({"replay": panic}));
    assert_eq!(first["structuredContent"]["joined"], false, "{first}");
    assert_eq!(first["structuredContent"]["elf"], Value::Null);
    std::thread::sleep(Duration::from_secs(3));

    let release = project.join("target/riscv32imac-unknown-none-elf/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::copy(
        Path::new(FIXTURES).join("panicreset-c6.elf"),
        release.join("c6demo"),
    )
    .unwrap();
    let joined = server.call(
        "monitor_start",
        json!({"replay": panic, "dir": project, "reset": true}),
    );
    let summary = text(&joined);
    assert_eq!(joined["isError"], false, "{summary}");
    assert_eq!(
        joined["structuredContent"]["session"],
        first["structuredContent"]["session"]
    );
    assert_eq!(joined["structuredContent"]["joined"], true);
    assert_eq!(joined["structuredContent"]["reused"], true);
    assert_eq!(joined["structuredContent"]["reset"], true);
    assert!(
        joined["structuredContent"]["elf"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with("release/c6demo"),
        "{joined}"
    );
    assert!(summary.contains("backtraces resolve against"), "{summary}");
    assert!(summary.contains("Reset the board"), "{summary}");

    let read = server.call(
        "monitor_read",
        json!({"expect": ["planted panic", "ESP-ROM"], "wait_s": 15}),
    );
    let body = text(&read);
    assert_eq!(
        read["structuredContent"]["events"][0]["event"], "reset",
        "{body}"
    );
    assert!(body.contains("0x42010336 sig::explode"), "{body}");

    let earlier = server.call(
        "monitor_read",
        json!({"since": "start", "expect": ["planted panic", "ESP-ROM"], "wait_s": 5}),
    );
    assert!(
        text(&earlier).contains("0x42010336 ??"),
        "{}",
        text(&earlier)
    );
}

fn urlencode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[test]
fn a_build_outlives_wait_s_reports_progress_and_finishes_in_job_wait() {
    let (mut server, project) = Server::start("jobs");
    let id = server.begin(
        "tools/call",
        json!({"name": "build", "arguments": {"wait_s": 2}, "_meta": {"progressToken": "p1"}}),
    );
    let answer = server.wait_for(id, Duration::from_secs(30));
    let running = answer.result;
    assert_eq!(
        running["structuredContent"]["state"], "running",
        "{running}"
    );
    let job = running["structuredContent"]["job"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(text(&running).contains("job_wait"));
    let id = server.begin(
        "tools/call",
        json!({"name": "job_wait", "arguments": {"job": job, "wait_s": 20}, "_meta": {"progressToken": "p2"}}),
    );
    let waited = server.wait_for(id, Duration::from_secs(30));
    assert!(answer
        .notifications
        .iter()
        .chain(&waited.notifications)
        .any(|n| n["method"] == "notifications/progress"
            && n["params"]["message"] == "Compiling c6demo v0.1.0"));
    let done = waited.result;
    assert_eq!(done["structuredContent"]["state"], "done", "{done}");
    assert!(text(&done).starts_with("Built c6demo for the ESP32-C6"));

    std::fs::write(project.join("broken"), "").unwrap();
    let failed = server.call("build", json!({"wait_s": 20}));
    assert_eq!(failed["isError"], true);
    assert!(text(&failed).starts_with(
        "The build failed with 1 error. First: E0425 cannot find value `led` in this scope at src/bin/main.rs:31:5."
    ));
    assert_eq!(failed["structuredContent"]["diagnostics"][0]["line"], 31);
    std::fs::remove_file(project.join("broken")).unwrap();

    let audit = server.audit();
    let failed: Value = audit
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .rfind(|entry| entry["tool"] == "build" && entry["outcome"] == "failed")
        .expect(&audit);
    assert_eq!(failed["detail"]["code"], "build_failed", "{failed}");
    assert!(failed["detail"]["message"]
        .as_str()
        .unwrap()
        .starts_with("The build failed with 1 error. First: E0425"));
}

#[test]
fn cancelling_the_call_cancels_the_job_and_policy_guards_the_board() {
    let (mut server, project) = Server::start("cancel");
    std::fs::write(project.join("slow"), "").unwrap();
    let id = server.begin(
        "tools/call",
        json!({"name": "build", "arguments": {"wait_s": 20}}),
    );
    std::thread::sleep(Duration::from_millis(800));
    server.notify("notifications/cancelled", json!({"requestId": id}));
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = server.call("job_status", json!({"job": "job-1"}));
        if status["structuredContent"]["state"] == "cancelled" {
            break;
        }
        assert!(Instant::now() < deadline, "job never cancelled: {status}");
        std::thread::sleep(Duration::from_millis(200));
    }

    let id = server.begin(
        "tools/call",
        json!({"name": "build", "arguments": {"wait_s": 1}}),
    );
    let running = server.wait_for(id, Duration::from_secs(20)).result;
    let job = running["structuredContent"]["job"]
        .as_str()
        .unwrap()
        .to_string();
    let cancelled = server.call("job_cancel", json!({"job": job}));
    assert_eq!(
        cancelled["structuredContent"]["state"], "cancelled",
        "{cancelled}"
    );

    let denied = server.call(
        "flash",
        json!({"port": "/dev/cu.espx-conformance", "wait_s": 10}),
    );
    assert_eq!(denied["isError"], true);
    assert_eq!(
        denied["structuredContent"]["error"]["code"], "policy_denied",
        "{denied}"
    );
    let audit = server.audit();
    assert!(audit.contains("\"outcome\":\"denied\""), "{audit}");
    assert!(audit.contains("\"denied\":\"flash\""), "{audit}");
    assert!(audit.contains("\"project\":"), "{audit}");
}

#[test]
fn a_second_server_goes_through_the_first_ones_hub_and_takes_over_when_it_quits() {
    let (first, project) = Server::start("share");
    let socket = first.home.join("hub.sock");
    assert!(socket.exists(), "the first espx mcp serves its hub");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let mut second = Server::spawn(first.home.clone(), &project);
    let devices = second.call("devices", json!({}));
    assert_eq!(devices["isError"], false, "{devices}");
    assert!(devices["structuredContent"]["boards"].is_array());

    let hello = std::fs::canonicalize(format!("{FIXTURES}/recording-c6-hello.jsonl")).unwrap();
    let started = second.call("monitor_start", json!({"replay": hello}));
    let session = started["structuredContent"]["session"].as_u64().unwrap();
    assert!(session > 1_000_000, "{started}");
    let read = second.call(
        "monitor_read",
        json!({"session": session, "since": "boot", "until": "Hello world!", "wait_s": 20}),
    );
    assert_eq!(
        read["structuredContent"]["matched"], "Hello world!",
        "{read}"
    );

    drop(first);
    assert!(!reachable(&socket));
    let devices = second.call("devices", json!({}));
    assert_eq!(devices["isError"], false, "{devices}");
    assert!(
        reachable(&socket),
        "the second espx mcp replaces the killed one's stale socket and serves"
    );
}
