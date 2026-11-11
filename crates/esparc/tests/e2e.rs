mod common;

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

const ESPARC: &str = env!("CARGO_BIN_EXE_esparc");
const MONITOR_TIMEOUT: &str = "45s";
const HELLO: &str = "Hello world!";

static BOARD: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "installs tools into ESPARC_HOME and needs the network"]
fn setup_twice_installs_nothing_the_second_time() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let chip = chip();
    let cwd = Path::new("/");

    esparc_ok(&["setup", "--chip", &chip], cwd);

    let second = esparc_ok(&["setup", "--chip", &chip], cwd);
    let out = stdout(&second);
    let err = stderr(&second);
    assert!(
        !err.contains("downloading"),
        "second setup downloaded:\n{err}"
    );
    assert!(!out.contains("->"), "second setup replaced a tool:\n{out}");
    assert!(
        !err.contains("espup install"),
        "second setup re-ran espup:\n{err}"
    );
    for tool in ["espflash", "cargo-espflash", "esp-generate"] {
        assert!(
            out.contains(&format!("{tool} ")),
            "{tool} missing from:\n{out}"
        );
    }
}

#[test]
#[ignore = "needs a connected board and the tools from esparc setup"]
fn project_lifecycle_on_the_board() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("project");

    esparc_ok(&["setup", "--chip", &chip], &ws);
    let (target_flag, target) = if chip == "esp32c6" {
        ("--board", "esp32-c6-devkitc-1")
    } else {
        ("--chip", chip.as_str())
    };
    esparc_ok(
        &[
            "new",
            "hello",
            target_flag,
            target,
            "--port",
            &port,
            "--dir",
            path_str(&ws),
        ],
        &ws,
    );
    let project = ws.join("hello");
    for file in [
        "Cargo.toml",
        "rust-toolchain.toml",
        ".cargo/config.toml",
        "espflash_ports.toml",
        "README.md",
        "src/bin/main.rs",
    ] {
        assert!(project.join(file).is_file(), "new did not write {file}");
    }
    if target_flag == "--board" {
        assert!(std::fs::read_to_string(project.join("README.md"))
            .unwrap()
            .contains(target));
    }
    let ports_file = std::fs::read_to_string(project.join("espflash_ports.toml")).unwrap();
    assert!(ports_file.contains(&port), "{ports_file}");

    esparc_ok(&["build"], &project);
    grounding_on_real_project(&project);
    let binary = release_binary(&project, "hello");
    assert!(
        binary.is_some(),
        "no release binary under {}/target",
        project.display()
    );

    esparc_ok(&["flash", "--json"], &project);
    let output = monitor_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "firmware never said hello:\n{output}"
    );
    monitor_json_says_hello(&project, &port);
    record_and_replay(&ws, &project, &port);

    let timed_out = command(
        &[
            "monitor",
            "--port",
            &port,
            "--until",
            "never printed",
            "--timeout",
            "3s",
        ],
        &project,
    )
    .output()
    .expect("spawn esparc");
    assert_eq!(timed_out.status.code(), Some(124), "{}", stderr(&timed_out));

    esparc_ok(&["erase", "--port", &port], &project);
    let info = esparc_ok(&["info", "--port", &port], &project);
    assert!(stdout(&info).contains(&chip), "{}", stdout(&info));

    esparc_ok(&["flash", "--port", &port], &project);
    let output = monitor_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "firmware never said hello after erase:\n{output}"
    );

    let output = run_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "esparc run never showed hello:\n{output}"
    );

    esparc_ok(&["clean"], &project);
    assert!(!project.join("target").exists(), "cargo clean left target/");

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
#[ignore = "needs a connected board and the tools from esparc setup"]
fn defmt_project_decodes_on_the_board() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("defmt");

    esparc_ok(&["setup", "--chip", &chip], &ws);
    esparc_ok(
        &[
            "new",
            "frames",
            "--chip",
            &chip,
            "--port",
            &port,
            "--dir",
            path_str(&ws),
            "-o",
            "defmt",
        ],
        &ws,
    );
    let project = ws.join("frames");
    let manifest = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("defmt"), "{manifest}");

    esparc_ok(&["flash", "--port", &port], &project);
    let output = monitor_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO) && output.contains("src/bin/main.rs:"),
        "defmt output was not decoded:\n{output}"
    );
    let output = monitor_json_until(&project, &port, HELLO);
    assert!(
        output
            .lines()
            .any(|line| line.contains("\"event\":\"line\"")
                && line.contains(HELLO)
                && line.contains("\"level\":\"info\"")
                && line.contains("\"location\":\"src/bin/main.rs:")),
        "no decoded line event carried level and location:\n{output}"
    );

    let output = run_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "esparc run never decoded hello:\n{output}"
    );

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
#[ignore = "needs a connected board"]
fn devices_probe_and_info_name_the_chip() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let cwd = Path::new("/");

    let devices = esparc_ok(&["devices"], cwd);
    assert!(stdout(&devices).contains(&port), "{}", stdout(&devices));

    let probed = esparc_ok(&["devices", "--probe"], cwd);
    let text = stdout(&probed);
    assert!(text.contains(&port) && text.contains(&chip), "{text}");

    let info = esparc_ok(&["info", "--port", &port], cwd);
    let text = stdout(&info);
    assert!(
        text.contains("chip:") && text.contains(&chip) && text.contains("MAC:"),
        "{text}"
    );
}

#[test]
#[ignore = "needs a connected board and the tools from esparc setup"]
fn rpc_drives_the_board() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("rpc");
    esparc_ok(&["setup", "--chip", &chip], &ws);

    let (_daemon, mut rpc) = common::Daemon::stdio(None, &ws);
    assert_eq!(
        rpc.call("hello", json!({"client": "e2e"})).ok()["client"],
        "e2e"
    );

    let devices = rpc.call("devices", Value::Null);
    let mine = |devices: &Value| {
        devices
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["port"]["path"] == port)
            .cloned()
            .unwrap_or_else(|| panic!("{port} not in {devices}"))
    };
    assert_eq!(mine(devices.ok())["lease"], Value::Null);

    let created = rpc.call(
        "new",
        json!({"name": "hello", "chip": chip, "dir": ws, "port": port}),
    );
    assert_eq!(created.ok()["chip"]["id"], chip);
    let project = ws.join("hello");
    assert!(project.join("espflash_ports.toml").is_file());

    let ran = rpc.call(
        "run",
        json!({"dir": project, "port": port, "until": HELLO, "timeout": MONITOR_TIMEOUT}),
    );
    assert_eq!(ran.ok()["event"], "matched");
    let lines = ran.lines();
    assert!(lines.iter().any(|l| l.contains(HELLO)), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("Flashing has completed") || l.contains("Finished")),
        "no build or flash output streamed: {lines:?}"
    );
    assert!(release_binary(&project, "hello").is_some());
    let deps = rpc.call("deps", json!({"dir": project}));
    assert!(deps
        .ok()
        .as_array()
        .unwrap()
        .iter()
        .any(|dep| dep["name"] == "esp-hal"));
    let examples = rpc.call("examples", json!({"dir": project}));
    let path = examples.ok().as_str().unwrap().lines().next().unwrap();
    let source = rpc.call("examples", json!({"dir": project, "name": path}));
    assert!(source.ok().as_str().unwrap().contains("fn main"));

    assert_eq!(rpc.call("info", json!({"port": port})).ok()["chip"], chip);

    assert_eq!(
        rpc.call("port.lease", json!({"port": port})).ok()["client"],
        "e2e"
    );
    let probed = rpc.call("devices", json!({"probe": true}));
    let device = mine(probed.ok());
    assert_eq!(device["lease"]["client"], "e2e");
    assert_eq!(device["board"]["chip"], chip, "{device}");

    let timed_out = rpc.call_within(
        "monitor",
        json!({"dir": project, "port": port, "until": "never printed", "timeout": "3s"}),
        Duration::from_secs(30),
    );
    assert_eq!(timed_out.err()["data"]["code"], "timeout");

    assert_eq!(rpc.call("erase", json!({"port": port})).ok(), &Value::Null);
    assert_eq!(
        rpc.call("flash", json!({"dir": project, "port": port}))
            .ok()["name"],
        "hello"
    );
    let recording = ws.join("boot.jsonl");
    let watched = rpc.call(
        "monitor",
        json!({"dir": project, "port": port, "until": HELLO, "timeout": MONITOR_TIMEOUT, "record": recording}),
    );
    assert_eq!(watched.ok()["event"], "matched");
    assert_eq!(watched.events.first().unwrap()["event"], "reset");
    assert!(recording.is_file());
    let replayed = rpc.call(
        "replay",
        json!({"path": recording, "fast": true, "until": HELLO}),
    );
    assert_eq!(replayed.ok()["event"], "matched");
    assert_eq!(replayed.lines(), watched.lines());
    assert_eq!(
        rpc.call("port.release", json!({"port": port})).ok(),
        &Value::Null
    );
    assert_eq!(
        mine(rpc.call("devices", Value::Null).ok())["lease"],
        Value::Null
    );

    rpc.call("clean", json!({"dir": project})).ok();
    assert!(!project.join("target").exists());

    drop(rpc);
    let _ = std::fs::remove_dir_all(&ws);
}

fn monitor_json_says_hello(project: &Path, port: &str) {
    let output = monitor_json_until(project, port, HELLO);
    let lines: Vec<&str> = output.lines().collect();
    assert!(
        lines.iter().all(|line| line.starts_with("{\"ts\":")),
        "not every stdout line is an event:\n{output}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("\"event\":\"line\"") && line.contains(HELLO)),
        "no line event said hello:\n{output}"
    );
    assert_eq!(
        lines
            .last()
            .map(|line| line.contains("\"event\":\"matched\"")),
        Some(true),
        "{output}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("\"event\":\"reset\"")),
        "no reset event before the boot log:\n{output}"
    );
}

fn record_and_replay(ws: &Path, project: &Path, port: &str) {
    let recording = ws.join("boot.jsonl");
    let recorded = esparc_ok(
        &[
            "monitor",
            "--port",
            port,
            "--record",
            path_str(&recording),
            "--until",
            HELLO,
            "--timeout",
            MONITOR_TIMEOUT,
        ],
        project,
    );
    assert!(stdout(&recorded).contains(HELLO), "{}", stdout(&recorded));
    let text = std::fs::read_to_string(&recording).unwrap();
    assert!(
        text.contains("\"event\":\"bytes\"") && text.contains("\"event\":\"reset\""),
        "{text}"
    );
    let replayed = esparc_ok(
        &["replay", path_str(&recording), "--fast", "--until", HELLO],
        ws,
    );
    assert!(stdout(&replayed).contains(HELLO), "{}", stdout(&replayed));
    let replayed = esparc_ok(&["replay", path_str(&recording), "--json"], ws);
    assert!(
        stdout(&replayed)
            .lines()
            .all(|line| line.starts_with("{\"ts\":") && !line.contains("\"bytes\"")),
        "{}",
        stdout(&replayed)
    );
}

fn port() -> String {
    if let Ok(port) = std::env::var("ESPARC_E2E_PORT") {
        return port;
    }
    let prefixes = [
        "cu.usbmodem",
        "cu.usbserial",
        "cu.wchusbserial",
        "cu.SLAB_USB",
        "ttyUSB",
        "ttyACM",
    ];
    let mut ports: Vec<PathBuf> = std::fs::read_dir("/dev")
        .expect("read /dev")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            prefixes.iter().any(|prefix| name.starts_with(prefix))
        })
        .collect();
    ports.sort();
    match ports.as_slice() {
        [one] => one.display().to_string(),
        [] => panic!("no USB serial port found; connect a board or set ESPARC_E2E_PORT"),
        many => panic!("several serial ports ({many:?}); set ESPARC_E2E_PORT"),
    }
}

fn chip() -> String {
    std::env::var("ESPARC_E2E_CHIP").unwrap_or_else(|_| "esp32c6".to_string())
}

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("esparc-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create workspace");
    dir
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

fn command(args: &[&str], cwd: &Path) -> Command {
    eprintln!("$ esparc {}", args.join(" "));
    let mut cmd = Command::new(ESPARC);
    cmd.args(args)
        .current_dir(cwd)
        .env("ESPARC_NO_UPDATE_CHECK", "1")
        .env_remove("RUSTUP_TOOLCHAIN")
        .stdin(Stdio::null());
    cmd
}

fn esparc_ok(args: &[&str], cwd: &Path) -> Output {
    let output = command(args, cwd).output().expect("spawn esparc");
    assert!(
        output.status.success(),
        "esparc {} failed ({}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
        args.join(" "),
        output.status,
        stdout(&output),
        stderr(&output)
    );
    output
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn release_binary(project: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(project.join("target"))
        .ok()?
        .flatten()
        .map(|e| e.path().join("release").join(name))
        .find(|p| p.is_file())
}

fn monitor_until(project: &Path, port: &str, needle: &str) -> String {
    let output = esparc_ok(
        &[
            "monitor",
            "--port",
            port,
            "--dir",
            path_str(project),
            "--until",
            needle,
            "--timeout",
            MONITOR_TIMEOUT,
        ],
        project,
    );
    stdout(&output)
}

fn monitor_json_until(project: &Path, port: &str, needle: &str) -> String {
    let output = esparc_ok(
        &[
            "monitor",
            "--json",
            "--port",
            port,
            "--dir",
            path_str(project),
            "--until",
            needle,
            "--timeout",
            MONITOR_TIMEOUT,
        ],
        project,
    );
    stdout(&output)
}

fn run_until(project: &Path, port: &str, needle: &str) -> String {
    let output = esparc_ok(
        &[
            "run",
            "--port",
            port,
            "--until",
            needle,
            "--timeout",
            MONITOR_TIMEOUT,
        ],
        project,
    );
    stdout(&output)
}

fn grounding_on_real_project(project: &Path) {
    let output = esparc_ok(&["deps", "--json"], project);
    let deps: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(deps
        .as_array()
        .unwrap()
        .iter()
        .any(|dep| dep["name"] == "esp-hal"));
    let output = esparc_ok(&["examples"], project);
    let listing = stdout(&output);
    let first = listing.lines().next().expect("at least one example");
    let source = esparc_ok(&["examples", first], project);
    assert!(stdout(&source).contains("fn main"));
    let again = esparc_ok(&["examples"], project);
    assert_eq!(listing, stdout(&again));
    let boards = esparc_ok(&["boards", "--json"], project);
    let boards: Value = serde_json::from_slice(&boards.stdout).unwrap();
    assert!(boards
        .as_array()
        .unwrap()
        .iter()
        .any(|board| board["chip"] == chip()));
}
