#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::unwrap_used
)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError};

const ESPX: &str = env!("CARGO_BIN_EXE_espx");
const MONITOR_TIMEOUT: &str = "45s";
const HELLO: &str = "Hello world!";

static BOARD: Mutex<()> = Mutex::new(());

#[test]
#[ignore = "installs tools into ESPX_HOME and needs the network"]
fn setup_twice_installs_nothing_the_second_time() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let chip = chip();
    let cwd = Path::new("/");

    espx_ok(&["setup", "--chip", &chip], cwd);

    let second = espx_ok(&["setup", "--chip", &chip], cwd);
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
#[ignore = "needs a connected board and the tools from espx setup"]
fn project_lifecycle_on_the_board() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("project");

    espx_ok(&["setup", "--chip", &chip], &ws);
    let (target_flag, target) = if chip == "esp32c6" {
        ("--board", "esp32-c6-devkitc-1")
    } else {
        ("--chip", chip.as_str())
    };
    espx_ok(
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

    espx_ok(&["build"], &project);
    grounding_on_real_project(&project);
    let binary = release_binary(&project, "hello");
    assert!(
        binary.is_some(),
        "no release binary under {}/target",
        project.display()
    );

    espx_ok(&["flash", "--json"], &project);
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
    .expect("spawn espx");
    assert_eq!(timed_out.status.code(), Some(124), "{}", stderr(&timed_out));

    espx_ok(&["erase", "--port", &port], &project);
    let info = espx_ok(&["info", "--port", &port], &project);
    assert!(stdout(&info).contains(&chip), "{}", stdout(&info));

    let flashed = espx_ok(&["flash", "--port", &port, "--json"], &project);
    assert_writes_block_by_block(&stdout(&flashed));
    let output = monitor_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "firmware never said hello after erase:\n{output}"
    );

    let output = run_until(&project, &port, HELLO);
    assert!(
        output.contains(HELLO),
        "espx run never showed hello:\n{output}"
    );
    run_follows_the_board_through_the_flash(&project, &port);

    espx_ok(&["clean"], &project);
    assert!(!project.join("target").exists(), "cargo clean left target/");

    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
#[ignore = "needs a connected board and the tools from espx setup"]
fn defmt_project_decodes_on_the_board() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("defmt");

    espx_ok(&["setup", "--chip", &chip], &ws);
    espx_ok(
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

    espx_ok(&["flash", "--port", &port], &project);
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
        "espx run never decoded hello:\n{output}"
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

    let devices = espx_ok(&["devices"], cwd);
    assert!(stdout(&devices).contains(&port), "{}", stdout(&devices));
    let listed = espx_ok(&["devices", "--json"], cwd);
    let ports: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let mine = ports
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["path"] == port.as_str())
        .unwrap_or_else(|| panic!("{port} not in {ports}"));
    if mine["usb"]["vid"] == 0x303A {
        assert!(mine["usb"]["serial_number"].is_string(), "{mine}");
    }

    let probed = espx_ok(&["devices", "--probe"], cwd);
    let text = stdout(&probed);
    assert!(text.contains(&port) && text.contains(&chip), "{text}");

    let info = espx_ok(&["info", "--port", &port], cwd);
    let text = stdout(&info);
    assert!(
        text.contains("chip:") && text.contains(&chip) && text.contains("MAC:"),
        "{text}"
    );
}

#[test]
#[ignore = "needs a connected board and the tools from espx setup"]
fn memory_firmware_names_this_build() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("firmware");
    espx_ok(
        &["new", "named", "--chip", &chip, "--dir", path_str(&ws)],
        &ws,
    );
    let project = ws.join("named");
    espx_ok(&["flash", "--port", &port], &project);

    let read = espx_ok(&["memory", "firmware", "--port", &port, "--json"], &project);
    let flash: Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(flash["identity"], "current_build", "{flash}");
    assert_eq!(flash["image"]["descriptor"]["project"], "named", "{flash}");
    assert!(
        flash["flash_size"].as_u64().unwrap_or(0) >= 1024 * 1024,
        "{flash}"
    );
    let app = flash["app_partition"]["offset"].as_u64().unwrap();

    let elsewhere = espx_ok(&["memory", "firmware", "--port", &port, "--json"], &ws);
    let other: Value = serde_json::from_slice(&elsewhere.stdout).unwrap();
    assert_eq!(other["identity"], "other", "{other}");

    let file = ws.join("table.bin");
    espx_ok(
        &[
            "memory",
            "dump",
            "0x8000",
            "0xc00",
            "--port",
            &port,
            "-o",
            path_str(&file),
        ],
        &ws,
    );
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 0xc00);
    let hex = espx_ok(
        &[
            "memory",
            "dump",
            &format!("{app:#x}"),
            "16",
            "--port",
            &port,
        ],
        &ws,
    );
    assert!(
        stdout(&hex).starts_with(&format!("{app:08x}  e9 ")),
        "{}",
        stdout(&hex)
    );
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
#[ignore = "needs a connected board with a USB-JTAG and probe-rs from espx setup --probe"]
fn probe_reads_memory_and_pins_through_the_hub() {
    use espx_core::board::{self, BoardId};
    use espx_core::hub::{Hub, IDLE};
    use espx_core::probe::Span;
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ports = board::ports(false).unwrap();
    let found = board::find(&ports, &port).expect("the board is plugged in");
    let id = BoardId::of(found);
    let hub = Hub::new();
    let map = espx_core::gpio::map(&chip).expect("a GPIO map for the chip");
    let ram = espx_core::memory::regions(&chip)
        .unwrap()
        .iter()
        .find(|region| region.kind == espx_core::memory::RegionKind::Ram)
        .unwrap()
        .windows[0]
        .0;
    let mut spans = vec![Span {
        address: ram,
        length: 64,
    }];
    spans.extend(map.spans().into_iter().map(|(address, words)| Span {
        address,
        length: 4 * words,
    }));
    let other_process_idles = std::time::Instant::now() + IDLE + std::time::Duration::from_secs(3);
    while matches!(
        hub.probe(&id, &chip, &spans, None),
        Err(espx_core::error::Error::BoardLeased { holder, .. }) if holder == "another espx process"
    ) {
        assert!(
            std::time::Instant::now() < other_process_idles,
            "another espx process keeps probing the board"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    std::thread::sleep(IDLE + std::time::Duration::from_secs(2));
    assert!(!hub.probing(&id));
    let started = std::time::Instant::now();
    let first = hub.probe(&id, &chip, &spans, None).unwrap();
    let opened = started.elapsed();
    let tick = std::time::Instant::now();
    let second = hub.probe(&id, &chip, &spans, None).unwrap();
    let ticked = tick.elapsed();
    eprintln!("probe: open and first read {opened:?}, next read {ticked:?}");
    assert_eq!(first.len(), spans.len());
    for (read, span) in second.iter().zip(&spans) {
        assert_eq!(u64::try_from(read.len()).unwrap(), span.length);
    }
    assert!(ticked < std::time::Duration::from_secs(1), "{ticked:?}");
    let mut words = std::collections::BTreeMap::new();
    for (read, span) in second.iter().zip(&spans).skip(1) {
        words.extend(espx_core::probe::words(span.address, read));
    }
    let pins = map.pins(&words);
    assert!(pins.iter().any(|pin| pin.pad.input_enabled), "{pins:?}");
    assert!(hub.probing(&id));

    hub.reset(&id, None).unwrap();
    assert!(!hub.probing(&id), "a reset closes the probe session first");
    std::thread::sleep(std::time::Duration::from_secs(1));
    hub.probe(&id, &chip, &spans, None).unwrap();
    std::thread::sleep(IDLE + std::time::Duration::from_secs(2));
    assert!(!hub.probing(&id), "an idle session closes");
}

#[test]
#[ignore = "needs a connected board with a USB-JTAG, probe-rs and the tools from espx setup"]
fn a_flash_pauses_the_probe_and_the_probe_resumes() {
    use espx_core::board::{self, BoardId};
    use espx_core::error::{Error, ErrorCode};
    use espx_core::hub::Handle;
    use espx_core::probe::Span;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let chip = chip();
    let ws = workspace("probe-flash");
    espx_ok(
        &["new", "probed", "--chip", &chip, "--dir", path_str(&ws)],
        &ws,
    );
    let project = ws.join("probed");
    espx_ok(&["build"], &project);
    let ports = board::ports(false).unwrap();
    let id = BoardId::of(board::find(&ports, &port).expect("the board is plugged in"));
    let handle = Arc::new(Handle::connect("espx e2e"));
    let _server = handle.serve("espx e2e").ok();
    let ram = espx_core::memory::regions(&chip)
        .unwrap()
        .iter()
        .find(|region| region.kind == espx_core::memory::RegionKind::Ram)
        .unwrap()
        .windows[0]
        .0;
    let spans = [Span {
        address: ram,
        length: 64,
    }];
    handle.probe(&id, &chip, &spans, None).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (handle, stop, id, chip) = (
            Arc::clone(&handle),
            Arc::clone(&stop),
            id.clone(),
            chip.clone(),
        );
        std::thread::spawn(move || {
            let mut outcomes = Vec::new();
            while !stop.load(Ordering::SeqCst) {
                outcomes.push(match handle.probe(&id, &chip, &spans, None) {
                    Ok(_) => "read".to_string(),
                    Err(Error::BoardLeased { holder, .. }) => format!("paused for {holder}"),
                    Err(Error::Remote(report)) if report.code == ErrorCode::BoardLeased => {
                        format!("paused: {}", report.message)
                    }
                    Err(other) => format!("failed: {other}"),
                });
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            outcomes
        })
    };
    espx_ok(&["flash", "--port", &port], &project);
    std::thread::sleep(std::time::Duration::from_secs(1));
    stop.store(true, Ordering::SeqCst);
    let outcomes = watcher.join().unwrap();
    eprintln!("probe during the flash: {outcomes:?}");
    assert!(
        outcomes
            .iter()
            .all(|outcome| !outcome.starts_with("failed")),
        "{outcomes:?}"
    );
    assert!(
        outcomes.iter().any(|outcome| outcome.starts_with("paused")),
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes.last().map(String::as_str),
        Some("read"),
        "{outcomes:?}"
    );
    handle.probe(&id, &chip, &spans, None).unwrap();
    let _ = std::fs::remove_dir_all(&ws);
}

const COUNTING: &str = r"#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};
use esp_backtrace as _;
use esp_hal::gpio::{Level, Output, OutputConfig};
use esp_hal::main;
use esp_hal::time::{Duration, Instant};

esp_bootloader_esp_idf::esp_app_desc!();

pub static COUNTER: AtomicU32 = AtomicU32::new(0);

#[main]
fn main() -> ! {
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let mut led = Output::new(peripherals.GPIO15, Level::High, OutputConfig::default());
    loop {
        COUNTER.fetch_add(1, Ordering::Relaxed);
        led.toggle();
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(250) {}
    }
}
";

fn flash_counting(ws: &Path, name: &str, port: &str) -> PathBuf {
    let chip = chip();
    espx_ok(
        &[
            "new",
            name,
            "--chip",
            &chip,
            "-o",
            "esp-backtrace",
            "--dir",
            path_str(ws),
        ],
        ws,
    );
    let project = ws.join(name);
    std::fs::write(project.join("src/bin/main.rs"), COUNTING).unwrap();
    espx_ok(&["flash", "--port", port], &project);
    project
}

#[test]
#[ignore = "needs a connected board with a USB-JTAG, probe-rs and the tools from espx setup"]
fn memory_peek_reads_the_counter() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let ws = workspace("peek");
    let project = flash_counting(&ws, "peeked", &port);
    let read = || {
        let output = espx_ok(
            &["memory", "peek", "COUNTER", "--port", &port, "--json"],
            &project,
        );
        let reading: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(reading["name"], "peeked::COUNTER", "{reading}");
        assert_eq!(reading["kind"], "u32", "{reading}");
        reading["number"].as_f64().unwrap()
    };
    let first = read();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let second = read();
    eprintln!("COUNTER: {first} then {second}");
    assert!(second > first, "{first} then {second}");
    let human = espx_ok(&["memory", "peek", "COUNTER", "--port", &port], &project);
    assert!(
        stdout(&human).contains("peeked::COUNTER = "),
        "{}",
        stdout(&human)
    );
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
#[ignore = "needs a connected board with a USB-JTAG, probe-rs and the tools from espx setup"]
fn memory_pins_see_the_led_toggle() {
    let _board = BOARD.lock().unwrap_or_else(PoisonError::into_inner);
    let port = port();
    let ws = workspace("pins");
    let project = flash_counting(&ws, "toggled", &port);
    let mut levels = std::collections::BTreeSet::new();
    let started = std::time::Instant::now();
    while levels.len() < 2 && started.elapsed() < std::time::Duration::from_secs(10) {
        let output = espx_ok(&["memory", "pins", "--port", &port, "--json"], &project);
        let pins: Value = serde_json::from_slice(&output.stdout).unwrap();
        let led = pins["pins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pin| pin["gpio"] == 15)
            .expect("GPIO15 in the pins")
            .clone();
        assert_eq!(led["direction"], "output", "{led}");
        levels.insert(led["driven"].as_bool().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    eprintln!("GPIO15 was seen {levels:?}");
    assert_eq!(levels.len(), 2, "GPIO15 did not toggle: {levels:?}");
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

fn run_follows_the_board_through_the_flash(project: &Path, port: &str) {
    let output = espx_ok(
        &[
            "run",
            "--port",
            port,
            "--json",
            "--until",
            HELLO,
            "--timeout",
            MONITOR_TIMEOUT,
        ],
        project,
    );
    let events: Vec<Value> = stdout(&output)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let at = |name: &str| {
        events
            .iter()
            .position(|e| e["event"] == name)
            .unwrap_or_else(|| panic!("no {name} event in {events:?}"))
    };
    let hello = events
        .iter()
        .position(|e| e["event"] == "line" && e["text"].as_str().unwrap().contains(HELLO))
        .unwrap();
    assert!(at("flashing") < at("flashed"), "{events:?}");
    assert!(at("flashed") < at("reconnected"), "{events:?}");
    assert!(at("reconnected") < hello, "{events:?}");
    assert!(events
        .iter()
        .any(|e| e["event"] == "flashing" && e["percent"] == 100));
    assert_eq!(events.last().unwrap()["event"], "matched");
}

fn assert_writes_block_by_block(json_lines: &str) {
    let segments: Vec<(u64, u64)> = json_lines
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|e| e["event"] == "flashing")
        .filter_map(|e| Some((e["offset"].as_u64()?, e["percent"].as_u64()?)))
        .collect();
    assert!(
        segments
            .iter()
            .any(|(_, percent)| *percent > 0 && *percent < 100),
        "no progress inside a segment: {segments:?}"
    );
    let finished = segments
        .iter()
        .filter(|(_, percent)| *percent == 100)
        .count();
    assert!(
        finished >= 2,
        "an erased board should get every segment: {segments:?}"
    );
}

fn record_and_replay(ws: &Path, project: &Path, port: &str) {
    let recording = ws.join("boot.jsonl");
    let recorded = espx_ok(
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
    let replayed = espx_ok(
        &["replay", path_str(&recording), "--fast", "--until", HELLO],
        ws,
    );
    assert!(stdout(&replayed).contains(HELLO), "{}", stdout(&replayed));
    let replayed = espx_ok(&["replay", path_str(&recording), "--json"], ws);
    assert!(
        stdout(&replayed)
            .lines()
            .all(|line| line.starts_with("{\"ts\":") && !line.contains("\"bytes\"")),
        "{}",
        stdout(&replayed)
    );
}

fn port() -> String {
    if let Ok(port) = std::env::var("ESPX_E2E_PORT") {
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
        [] => panic!("no USB serial port found; connect a board or set ESPX_E2E_PORT"),
        many => panic!("several serial ports ({many:?}); set ESPX_E2E_PORT"),
    }
}

fn chip() -> String {
    std::env::var("ESPX_E2E_CHIP").unwrap_or_else(|_| "esp32c6".to_string())
}

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("espx-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create workspace");
    dir
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

fn command(args: &[&str], cwd: &Path) -> Command {
    eprintln!("$ espx {}", args.join(" "));
    let mut cmd = Command::new(ESPX);
    cmd.args(args)
        .current_dir(cwd)
        .env("ESPX_NO_UPDATE_CHECK", "1")
        .env_remove("RUSTUP_TOOLCHAIN")
        .stdin(Stdio::null());
    cmd
}

fn espx_ok(args: &[&str], cwd: &Path) -> Output {
    let output = command(args, cwd).output().expect("spawn espx");
    assert!(
        output.status.success(),
        "espx {} failed ({}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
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
    let output = espx_ok(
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
    let output = espx_ok(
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
    let output = espx_ok(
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
    let output = espx_ok(&["deps", "--json"], project);
    let deps: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(deps
        .as_array()
        .unwrap()
        .iter()
        .any(|dep| dep["name"] == "esp-hal"));
    let hal = deps
        .as_array()
        .unwrap()
        .iter()
        .find(|dep| dep["name"] == "esp-hal")
        .unwrap();
    let context = espx_ok(&["context"], project);
    assert!(stdout(&context).contains(&format!(
        "https://github.com/esp-rs/esp-hal/tree/esp-hal-v{}/examples",
        hal["version"].as_str().unwrap()
    )));
    let boards = espx_ok(&["boards", "--json"], project);
    let boards: Value = serde_json::from_slice(&boards.stdout).unwrap();
    assert!(boards
        .as_array()
        .unwrap()
        .iter()
        .any(|board| board["chip"] == chip()));
}
