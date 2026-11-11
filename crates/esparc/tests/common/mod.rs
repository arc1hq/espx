#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const ESPARC: &str = env!("CARGO_BIN_EXE_esparc");
pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");

pub struct Rpc {
    writer: Box<dyn Write + Send>,
    rx: Receiver<String>,
    next_id: u64,
}

#[derive(Debug)]
pub struct Reply {
    pub id: Value,
    pub result: Result<Value, Value>,
    pub events: Vec<Value>,
}

impl Reply {
    pub fn ok(&self) -> &Value {
        match &self.result {
            Ok(value) => value,
            Err(error) => panic!("request {} failed: {error}", self.id),
        }
    }

    pub fn err(&self) -> &Value {
        match &self.result {
            Ok(value) => panic!("request {} succeeded with {value}", self.id),
            Err(error) => error,
        }
    }

    pub fn lines(&self) -> Vec<String> {
        self.events
            .iter()
            .filter(|e| e["event"] == "line")
            .filter_map(|e| e["text"].as_str().map(str::to_string))
            .collect()
    }
}

impl Rpc {
    pub fn new(writer: impl Write + Send + 'static, reader: impl Read + Send + 'static) -> Rpc {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                match std::io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line.trim_end().to_string()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Rpc {
            writer: Box::new(writer),
            rx,
            next_id: 0,
        }
    }

    pub fn send_raw(&mut self, line: &str) {
        self.writer
            .write_all(format!("{line}\n").as_bytes())
            .expect("write request");
        self.writer.flush().expect("flush request");
    }

    pub fn read_line(&mut self, timeout: Duration) -> Option<Value> {
        let line = self.rx.recv_timeout(timeout).ok()?;
        Some(serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad JSON `{line}`: {e}")))
    }

    pub fn call(&mut self, method: &str, params: Value) -> Reply {
        self.call_within(method, params, Duration::from_secs(120))
    }

    pub fn call_within(&mut self, method: &str, params: Value, timeout: Duration) -> Reply {
        self.next_id += 1;
        let id = Value::from(self.next_id);
        let mut request = json!({"jsonrpc": "2.0", "id": id, "method": method});
        if !params.is_null() {
            request["params"] = params;
        }
        eprintln!("-> {request}");
        self.send_raw(&request.to_string());
        let deadline = Instant::now() + timeout;
        let mut events = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self
                .read_line(left)
                .unwrap_or_else(|| panic!("no response to {method} within {timeout:?}"));
            eprintln!("<- {message}");
            if message["method"] == "event" {
                if message["params"]["id"] == id {
                    events.push(message["params"].clone());
                }
                continue;
            }
            assert_eq!(message["jsonrpc"], "2.0", "{message}");
            assert_eq!(message["id"], id, "{message}");
            let result = if message.get("error").is_some() {
                Err(message["error"].clone())
            } else {
                Ok(message["result"].clone())
            };
            return Reply { id, result, events };
        }
    }
}

pub struct Daemon {
    pub child: Child,
}

impl Daemon {
    pub fn stdio(home: Option<&Path>, cwd: &Path) -> (Daemon, Rpc) {
        let mut child = serve_command(home, &[], cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn esparc serve");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        (Daemon { child }, Rpc::new(stdin, stdout))
    }

    pub fn socket(home: &Path, path: &Path, cwd: &Path) -> Daemon {
        let path_str = path.to_str().unwrap();
        let child = serve_command(Some(home), &["--socket", path_str], cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("spawn esparc serve --socket");
        let started = Instant::now();
        while UnixStream::connect(path).is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "nothing listening at {}",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Daemon { child }
    }

    pub fn connect(path: &Path) -> Rpc {
        let stream = UnixStream::connect(path).expect("connect");
        let reader = stream.try_clone().expect("clone stream");
        Rpc::new(Socket(stream), reader)
    }
}

struct Socket(UnixStream);

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn serve_command(home: Option<&Path>, extra: &[&str], cwd: &Path) -> Command {
    let mut cmd = Command::new(ESPARC);
    cmd.arg("serve")
        .args(extra)
        .current_dir(cwd)
        .env("ESPARC_NO_UPDATE_CHECK", "1")
        .env_remove("RUSTUP_TOOLCHAIN");
    if let Some(home) = home {
        cmd.env("ESPARC_HOME", home);
    }
    cmd
}

pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("esparc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
