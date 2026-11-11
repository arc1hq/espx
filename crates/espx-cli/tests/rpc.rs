mod common;

use common::{Daemon, FIXTURES};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const PORT: &str = "/dev/cu.usbmodem101";
const NO_PORT: &str = "/dev/cu.espx-conformance";
const HELLO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/recording-c6-hello.jsonl"
);

fn fake_home(name: &str) -> PathBuf {
    let home = common::temp_dir(&format!("rpc-{name}"));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(
        &bin.join("espflash"),
        &format!(
            r#"#!/bin/sh
case "$1" in
  --version) echo "espflash 4.5.0" ;;
  list-ports) cat "{FIXTURES}/list-ports-board.txt" ;;
  board-info) cat "{FIXTURES}/board-info-c6.txt" ;;
  erase-flash) echo "$@" > "{home}/espflash-args"; echo "Erasing flash"; echo "Flash erased" ;;
  *) echo "unexpected espflash $@" >&2; exit 2 ;;
esac
"#,
            home = home.display()
        ),
    );
    script(
        &bin.join("cargo-espflash"),
        "#!/bin/sh\necho \"cargo-espflash 4.5.0\"\n",
    );
    script(
        &bin.join("cargo"),
        &format!(
            r#"#!/bin/sh
case "$1" in
  --version) echo "cargo 1.98.1" ;;
  build) echo "$@" > "{home}/cargo-args"; echo "   Compiling c6demo v0.1.0" >&2; echo "    Finished release" >&2 ;;
  clean) echo "$@" > "{home}/cargo-args"; echo "     Removed 12 files" >&2 ;;
  espflash) echo "$@" > "{home}/cargo-args"; echo "    Finished release" >&2; echo "[00:00:01] Flashing has completed!" ;;
  *) echo "unexpected cargo $@" >&2; exit 2 ;;
esac
"#,
            home = home.display()
        ),
    );
    script(
        &bin.join("rustup"),
        &format!(
            r#"#!/bin/sh
case "$1" in
  --version) echo "rustup 1.29.0" ;;
  toolchain) cat "{FIXTURES}/rustup-toolchain-list.txt" ;;
  target) cat "{FIXTURES}/rustup-target-list.txt" ;;
  component) cat "{FIXTURES}/rustup-component-list.txt" ;;
  *) exit 2 ;;
esac
"#
        ),
    );
    script(
        &bin.join("esp-generate"),
        &format!(
            r#"#!/bin/sh
case "$1" in --version) echo "esp-generate 1.3.0"; exit 0 ;; esac
echo "$@" > "{home}/generate-args"
for last; do true; done
name="$last"
out=""
prev=""
for arg; do
  if [ "$prev" = "--output-path" ]; then out="$arg"; fi
  prev="$arg"
done
mkdir -p "$out/$name/.cargo" "$out/$name/src/bin"
cp "{FIXTURES}/Cargo-c6.toml" "$out/$name/Cargo.toml"
cp "{FIXTURES}/rust-toolchain-c6.toml" "$out/$name/rust-toolchain.toml"
cp "{FIXTURES}/cargo-config-c6.toml" "$out/$name/.cargo/config.toml"
echo "fn main() {{}}" > "$out/$name/src/bin/main.rs"
echo "Generated $name"
"#,
            home = home.display()
        ),
    );
    home
}

fn script(path: &Path, content: &str) {
    std::fs::write(path, content).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn project_in(dir: &Path) -> PathBuf {
    let project = dir.join("c6demo");
    std::fs::create_dir_all(project.join(".cargo")).unwrap();
    for (from, to) in [
        ("Cargo-c6.toml", "Cargo.toml"),
        ("rust-toolchain-c6.toml", "rust-toolchain.toml"),
        ("cargo-config-c6.toml", ".cargo/config.toml"),
    ] {
        std::fs::copy(Path::new(FIXTURES).join(from), project.join(to)).unwrap();
    }
    project
}

fn recorded(home: &Path, file: &str) -> String {
    std::fs::read_to_string(home.join(file)).unwrap_or_default()
}

fn slow_recording(dir: &Path) -> PathBuf {
    let path = dir.join("slow.jsonl");
    std::fs::write(
        &path,
        "{\"ts\":1000,\"event\":\"reset\"}\n\
         {\"ts\":1001,\"event\":\"line\",\"text\":\"first\"}\n\
         {\"ts\":61001,\"event\":\"line\",\"text\":\"much later\"}\n",
    )
    .unwrap();
    path
}

fn replay_streams_recordings(rpc: &mut common::Rpc, ws: &Path) {
    let replayed = rpc.call(
        "replay",
        json!({"path": HELLO, "until": "Hello world!", "timeout": "20s"}),
    );
    assert_eq!(replayed.ok()["event"], "matched");
    assert_eq!(replayed.ok()["pattern"], "Hello world!");
    assert_eq!(replayed.events.first().unwrap()["event"], "reset");
    assert!(replayed.lines().iter().any(|l| l.contains("Hello world!")));
    assert_eq!(replayed.events.last().unwrap()["event"], "matched");
    assert!(replayed.events.iter().all(|e| e["ts"].as_u64().is_some()));
    assert!(replayed.events.iter().all(|e| e["event"] != "bytes"));

    let ended = rpc.call("replay", json!({"path": HELLO, "fast": true}));
    assert_eq!(ended.ok()["event"], "done");
    let unmatched = rpc.call(
        "replay",
        json!({"path": HELLO, "fast": true, "until": "never printed"}),
    );
    assert_eq!(unmatched.err()["data"]["code"], "monitor_closed");

    let slow = slow_recording(ws);
    let timed_out = rpc.call(
        "replay",
        json!({"path": slow, "until": "never printed", "timeout": "1s"}),
    );
    assert_eq!(timed_out.err()["code"], -32000);
    assert_eq!(timed_out.err()["data"]["code"], "timeout");
    assert_eq!(timed_out.events.last().unwrap()["event"], "timeout");
    assert_eq!(timed_out.lines(), ["first"]);

    let missing = rpc.call("replay", json!({"path": ws.join("nope.jsonl")}));
    assert_eq!(missing.err()["data"]["code"], "recording");
}

#[test]
fn stdio_protocol_and_data_methods() {
    let home = fake_home("stdio");
    let ws = common::temp_dir("rpc-stdio-ws");
    let project = project_in(&ws);
    let (mut daemon, mut rpc) = Daemon::stdio(Some(&home), &ws);

    let hello = rpc.call("hello", json!({"client": "conformance"}));
    assert_eq!(hello.ok()["client"], "conformance");
    assert_eq!(hello.ok()["version"], env!("CARGO_PKG_VERSION"));

    let chips = rpc.call("chips", Value::Null);
    assert_eq!(chips.ok().as_array().unwrap().len(), 9);
    assert_eq!(chips.ok()[0]["id"], "esp32");

    let unknown = rpc.call("setup", Value::Null);
    assert_eq!(unknown.err()["code"], -32601);

    rpc.send_raw("{not json");
    let parse = rpc.read_line(Duration::from_secs(5)).unwrap();
    assert_eq!(parse["error"]["code"], -32700);
    assert_eq!(parse["id"], Value::Null);

    rpc.send_raw(r#"{"jsonrpc":"2.0","method":"chips"}"#);
    rpc.send_raw(r#"[{"jsonrpc":"2.0","id":9,"method":"chips"}]"#);
    let batch = rpc.read_line(Duration::from_secs(5)).unwrap();
    assert_eq!(batch["error"]["code"], -32600);

    let missing = rpc.call("flash", json!({"dir": project}));
    assert_eq!(missing.err()["code"], -32602);
    assert!(missing.err()["message"]
        .as_str()
        .unwrap()
        .contains("missing field `port`"));

    let devices = rpc.call("devices", Value::Null);
    let list = devices.ok().as_array().unwrap().clone();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["port"]["path"], PORT);
    assert_eq!(list[0]["port"]["usb"]["vid"], 0x303A);
    assert_eq!(list[0]["lease"], Value::Null);
    assert_eq!(list[0]["board"], Value::Null);

    let lease = rpc.call("port.lease", json!({"port": PORT}));
    assert_eq!(lease.ok()["client"], "conformance");
    let devices = rpc.call("devices", json!({"probe": true}));
    assert_eq!(devices.ok()[0]["lease"]["client"], "conformance");
    assert_eq!(devices.ok()[0]["board"]["chip"], "esp32c6");
    assert_eq!(
        rpc.call("port.release", json!({"port": PORT})).ok(),
        &Value::Null
    );
    let devices = rpc.call("devices", Value::Null);
    assert_eq!(devices.ok()[0]["lease"], Value::Null);

    let info = rpc.call("info", json!({"port": PORT}));
    assert_eq!(info.ok()["chip"], "esp32c6");
    assert_eq!(info.ok()["mac"], "58:8c:81:53:ad:2c");

    let doctor = rpc.call("doctor", Value::Null);
    let rows = doctor.ok().as_array().unwrap().clone();
    assert!(rows
        .iter()
        .any(|r| r["name"] == "espflash" && r["status"] == "ok"));

    let env = rpc.call("env", Value::Null);
    assert!(env.ok()[0]
        .as_str()
        .unwrap()
        .contains(&home.join("bin").display().to_string()));

    drop(rpc);
    let status = daemon.child.wait().unwrap();
    assert!(status.success(), "{status}");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn stdio_project_methods_stream_their_output() {
    let home = fake_home("project");
    let ws = common::temp_dir("rpc-project-ws");
    let project = project_in(&ws);
    let (mut daemon, mut rpc) = Daemon::stdio(Some(&home), &ws);

    let created = rpc.call(
        "new",
        json!({"name": "hello", "dir": ws, "port": PORT, "options": ["wifi"]}),
    );
    assert_eq!(created.ok()["chip"]["id"], "esp32c6");
    assert_eq!(created.ok()["name"], "c6demo");
    assert!(ws.join("hello/README.md").is_file());
    assert!(
        std::fs::read_to_string(ws.join("hello/espflash_ports.toml"))
            .unwrap()
            .contains(PORT)
    );
    let generate = recorded(&home, "generate-args");
    assert!(generate.contains("--headless"), "{generate}");
    assert!(generate.contains("--option log"), "{generate}");
    assert!(generate.contains("--option wifi"), "{generate}");
    assert!(created.lines().iter().any(|l| l == "Generated hello"));

    let build = rpc.call(
        "build",
        json!({"dir": project, "extra": ["--features", "wifi"]}),
    );
    assert_eq!(build.ok()["name"], "c6demo");
    assert_eq!(build.ok()["defmt"], false);
    assert!(build.lines().iter().any(|l| l.contains("Compiling c6demo")));
    assert_eq!(
        recorded(&home, "cargo-args").trim(),
        "build --release --message-format=json --features wifi"
    );

    let flash = rpc.call(
        "flash",
        json!({"dir": project, "port": PORT, "baud": 921_600}),
    );
    assert_eq!(flash.ok()["chip"]["id"], "esp32c6");
    assert!(flash
        .lines()
        .iter()
        .any(|l| l.contains("Flashing has completed")));
    assert_eq!(
        recorded(&home, "cargo-args").trim(),
        format!("espflash flash --release --port {PORT} --baud 921600 --non-interactive")
    );

    let run = rpc.call(
        "run",
        json!({"dir": project, "port": NO_PORT, "until": "Hello world!", "timeout": "20s"}),
    );
    assert_eq!(run.err()["data"]["code"], "board_unreachable", "{run:?}");
    assert!(run.err()["message"].as_str().unwrap().contains(NO_PORT));
    assert!(run
        .lines()
        .iter()
        .any(|l| l.contains("Flashing has completed")));
    assert_eq!(
        recorded(&home, "cargo-args").trim(),
        format!("espflash flash --release --port {NO_PORT} --non-interactive")
    );

    let unreachable = rpc.call("monitor", json!({"port": NO_PORT, "timeout": "1s"}));
    assert_eq!(unreachable.err()["data"]["code"], "board_unreachable");
    assert!(unreachable.events.is_empty());

    replay_streams_recordings(&mut rpc, &ws);

    let not_project = rpc.call(
        "monitor",
        json!({"port": NO_PORT, "dir": ws, "timeout": "1s"}),
    );
    assert_eq!(not_project.err()["data"]["code"], "not_project");

    let erase = rpc.call("erase", json!({"port": PORT}));
    assert_eq!(erase.ok(), &Value::Null);
    assert!(erase.lines().iter().any(|l| l == "Flash erased"));
    assert!(recorded(&home, "espflash-args").contains("--non-interactive"));

    let clean = rpc.call("clean", json!({"dir": project}));
    assert_eq!(clean.ok()["name"], "c6demo");
    assert!(clean.lines().iter().any(|l| l.contains("Removed")));

    let doctor = rpc.call("doctor", Value::Null);
    let rows = doctor.ok().as_array().unwrap().clone();
    assert!(rows
        .iter()
        .any(|r| r["name"] == "espflash" && r["status"] == "ok"));

    let env = rpc.call("env", Value::Null);
    assert!(env.ok()[0]
        .as_str()
        .unwrap()
        .contains(&home.join("bin").display().to_string()));

    drop(rpc);
    let status = daemon.child.wait().unwrap();
    assert!(status.success(), "{status}");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn socket_leases_are_exclusive_and_die_with_the_client() {
    let home = fake_home("socket");
    let ws = common::temp_dir("rpc-socket-ws");
    let project = project_in(&ws);
    let socket = home.join("test.sock");
    let daemon = Daemon::socket(&home, &socket, &ws);

    let mut a = Daemon::connect(&socket);
    let mut b = Daemon::connect(&socket);
    assert_eq!(a.call("hello", json!({"client": "a"})).ok()["client"], "a");
    assert_eq!(b.call("hello", json!({"client": "b"})).ok()["client"], "b");

    assert_eq!(
        a.call("port.lease", json!({"port": PORT})).ok()["client"],
        "a"
    );
    let denied = b.call("port.lease", json!({"port": PORT}));
    assert_eq!(denied.err()["data"]["code"], "port_leased");
    assert!(denied.err()["message"]
        .as_str()
        .unwrap()
        .contains("leased by a"));
    let denied = b.call("flash", json!({"dir": project, "port": PORT}));
    assert_eq!(denied.err()["data"]["code"], "port_leased");
    let denied = b.call("port.release", json!({"port": PORT}));
    assert_eq!(denied.err()["data"]["code"], "port_leased");

    let seen_by_b = b.call("devices", json!({"probe": true}));
    assert_eq!(seen_by_b.ok()[0]["lease"]["client"], "a");
    assert_eq!(seen_by_b.ok()[0]["board"], Value::Null);
    assert_eq!(seen_by_b.ok()[0]["error"], "leased by a");

    let flashed = a.call("flash", json!({"dir": project, "port": PORT}));
    assert_eq!(flashed.ok()["name"], "c6demo");
    assert_eq!(
        a.call("devices", Value::Null).ok()[0]["lease"]["client"],
        "a",
        "an explicit lease survives an implicit one"
    );

    drop(a);
    let mut leased = None;
    for _ in 0..100 {
        let attempt = b.call("port.lease", json!({"port": PORT}));
        if attempt.result.is_ok() {
            leased = Some(attempt);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        leased.expect("lease released on disconnect").ok()["client"],
        "b"
    );

    let busy = common::serve_command(Some(&home), &["--socket", socket.to_str().unwrap()], &ws)
        .output()
        .unwrap();
    assert!(!busy.status.success());
    assert!(String::from_utf8_lossy(&busy.stderr).contains("already listening"));

    drop(b);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn a_stale_socket_file_is_replaced() {
    let home = fake_home("stale");
    let socket = home.join("stale.sock");
    std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let daemon = Daemon::socket(&home, &socket, &home);
    let mut rpc = Daemon::connect(&socket);
    assert_eq!(rpc.call("chips", Value::Null).ok()[4]["id"], "esp32c6");
    drop(rpc);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_client_can_leave_in_the_middle_of_a_stream() {
    let home = fake_home("leave");
    let socket = home.join("leave.sock");
    let slow = slow_recording(&home);
    let daemon = Daemon::socket(&home, &socket, &home);
    let mut rpc = Daemon::connect(&socket);
    rpc.send_raw(
        &json!({"jsonrpc": "2.0", "id": 1, "method": "replay", "params": {"path": slow}})
            .to_string(),
    );
    let first = rpc.read_line(Duration::from_secs(10)).unwrap();
    assert_eq!(first["params"]["event"], "reset");
    let second = rpc.read_line(Duration::from_secs(10)).unwrap();
    assert_eq!(second["params"]["text"], "first");
    drop(rpc);

    let mut other = Daemon::connect(&socket);
    assert_eq!(other.call("chips", Value::Null).ok()[4]["id"], "esp32c6");
    let replayed = other.call("replay", json!({"path": HELLO, "fast": true}));
    assert_eq!(replayed.ok()["event"], "done");
    drop(other);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn grounding_methods_use_the_lockfile_and_cached_release() {
    let home = fake_home("grounding");
    let ws = common::temp_dir("grounding-ws");
    let project = project_in(&ws);
    let cache = home.join("cache/esp-hal-v1.1.0");
    std::fs::create_dir_all(cache.join("examples/src/bin")).unwrap();
    std::fs::write(cache.join(".complete"), "fixture").unwrap();
    std::fs::write(
        cache.join("examples/src/bin/hello.rs"),
        "//% CHIPS: esp32c6\nfn main() {}\n",
    )
    .unwrap();
    std::fs::write(
        cache.join("examples/src/bin/other.rs"),
        "//% CHIPS: esp32s3\nfn main() {}\n",
    )
    .unwrap();
    std::fs::write(project.join("Cargo.lock"), "version = 4\n[[package]]\nname = \"esp-hal\"\nversion = \"1.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
    let (mut daemon, mut rpc) = Daemon::stdio(Some(&home), &ws);
    assert!(
        rpc.call("boards", Value::Null)
            .ok()
            .as_array()
            .unwrap()
            .len()
            >= 5
    );
    assert_eq!(
        rpc.call("board", json!({"id": "xiao-esp32c6"})).ok()["led"],
        15
    );
    assert_eq!(
        rpc.call("board", json!({"id": "missing"})).err()["data"]["code"],
        "unknown_board"
    );
    assert_eq!(
        rpc.call("deps", json!({"dir": project})).ok()[0]["version"],
        "1.1.0"
    );
    assert_eq!(
        rpc.call("examples", json!({"dir": project})).ok(),
        "examples/src/bin/hello.rs\n"
    );
    assert!(rpc
        .call("examples", json!({"dir": project, "name": "hello"}))
        .ok()
        .as_str()
        .unwrap()
        .contains("fn main()"));
    assert_eq!(
        rpc.call("examples", json!({"dir": project, "name": "other"}))
            .err()["data"]["code"],
        "examples"
    );
    assert_eq!(
        rpc.call(
            "new",
            json!({"name": "board-project", "dir": ws, "board": "xiao-esp32c6"})
        )
        .ok()["chip"]["id"],
        "esp32c6"
    );
    assert!(std::fs::read_to_string(ws.join("board-project/README.md"))
        .unwrap()
        .contains("xiao-esp32c6"));
    assert_eq!(
        rpc.call(
            "new",
            json!({"name": "conflict", "dir": ws, "board": "xiao-esp32c6", "chip": "esp32s3"})
        )
        .err()["data"]["code"],
        "board_chip_mismatch"
    );
    drop(rpc);
    assert!(daemon.child.wait().unwrap().success());
    std::fs::remove_dir_all(home).unwrap();
    std::fs::remove_dir_all(ws).unwrap();
}
