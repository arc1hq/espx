#![expect(clippy::disallowed_methods)]

use crate::error::Error;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub type EnvMap = HashMap<String, String>;

pub enum Sink<'a> {
    Inherit,
    Stderr,
    Lines(&'a mut dyn FnMut(String)),
    Cancellable(&'a mut dyn FnMut(String), &'a AtomicBool),
}

const CANCEL_POLL: Duration = Duration::from_millis(100);
const TERM_GRACE: Duration = Duration::from_secs(3);

fn build_command(
    program: impl AsRef<OsStr>,
    args: &[&str],
    envs: Option<&EnvMap>,
    cwd: Option<&Path>,
) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(envs) = envs {
        cmd.env_clear().envs(envs);
    }
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    cmd
}

fn spawn_error(program: &OsStr, source: std::io::Error) -> Error {
    Error::Spawn {
        command: program.to_string_lossy().into_owned(),
        source,
    }
}

pub fn capture(
    program: impl AsRef<OsStr>,
    args: &[&str],
    envs: Option<&EnvMap>,
    cwd: Option<&Path>,
) -> Result<Output, Error> {
    build_command(&program, args, envs, cwd)
        .output()
        .map_err(|source| spawn_error(program.as_ref(), source))
}

pub fn run(
    program: impl AsRef<OsStr>,
    args: &[&str],
    envs: Option<&EnvMap>,
    cwd: Option<&Path>,
    sink: Sink,
) -> Result<ExitStatus, Error> {
    let mut cmd = build_command(&program, args, envs, cwd);
    let (on_line, cancel) = match sink {
        Sink::Inherit => return cmd.status().map_err(|e| spawn_error(program.as_ref(), e)),
        Sink::Stderr => {
            return cmd
                .stdout(Stdio::from(std::io::stderr()))
                .status()
                .map_err(|e| spawn_error(program.as_ref(), e))
        }
        Sink::Lines(on_line) => (on_line, None),
        Sink::Cancellable(on_line, cancel) => {
            own_process_group(&mut cmd);
            (on_line, Some(cancel))
        }
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(program.as_ref(), e))?;
    let (tx, rx) = mpsc::channel::<String>();
    if let Some(stdout) = child.stdout.take() {
        let tx = tx.clone();
        std::thread::spawn(move || read_lines(stdout, &tx));
    }
    if let Some(stderr) = child.stderr.take() {
        let tx = tx.clone();
        std::thread::spawn(move || read_lines(stderr, &tx));
    }
    drop(tx);
    loop {
        match rx.recv_timeout(CANCEL_POLL) {
            Ok(line) => on_line(line),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            stop(&mut child);
            return Err(Error::Interrupted);
        }
    }
    child.wait().map_err(Error::Io)
}

pub fn run_split(
    program: impl AsRef<OsStr>,
    args: &[&str],
    envs: Option<&EnvMap>,
    cwd: Option<&Path>,
    on_stdout: &mut dyn FnMut(String),
    stderr: Sink,
) -> Result<ExitStatus, Error> {
    let mut cmd = build_command(&program, args, envs, cwd);
    let (on_stderr, cancel) = match stderr {
        Sink::Inherit | Sink::Stderr => (None, None),
        Sink::Lines(on_line) => {
            cmd.stderr(Stdio::piped());
            (Some(on_line), None)
        }
        Sink::Cancellable(on_line, cancel) => {
            cmd.stderr(Stdio::piped());
            own_process_group(&mut cmd);
            (Some(on_line), Some(cancel))
        }
    };
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(program.as_ref(), e))?;
    let (out_tx, rx) = mpsc::channel::<(bool, String)>();
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let tx = out_tx.clone();
        readers.push(std::thread::spawn(move || tag_lines(stdout, &tx, true)));
    }
    if let Some(stderr) = child.stderr.take() {
        let tx = out_tx.clone();
        readers.push(std::thread::spawn(move || tag_lines(stderr, &tx, false)));
    }
    drop(out_tx);
    let mut on_stderr = on_stderr;
    loop {
        match rx.recv_timeout(CANCEL_POLL) {
            Ok((true, line)) => on_stdout(line),
            Ok((false, line)) => {
                if let Some(on_line) = on_stderr.as_mut() {
                    on_line(line);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            stop(&mut child);
            return Err(Error::Interrupted);
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    child.wait().map_err(Error::Io)
}

fn tag_lines(reader: impl Read, tx: &mpsc::Sender<(bool, String)>, is_stdout: bool) {
    each_line(reader, |text| tx.send((is_stdout, text)).is_ok());
}

#[cfg(unix)]
fn own_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(not(unix))]
fn own_process_group(_cmd: &mut Command) {}

fn stop(child: &mut Child) {
    if cfg!(unix) {
        let group = format!("-{}", child.id());
        let _ = Command::new("kill")
            .args(["-s", "TERM", "--", &group])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let deadline = Instant::now() + TERM_GRACE;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(CANCEL_POLL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn read_lines(reader: impl Read, tx: &mpsc::Sender<String>) {
    each_line(reader, |text| tx.send(text).is_ok());
}

fn each_line(reader: impl Read, mut on: impl FnMut(String) -> bool) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                if !on(text.trim_end_matches(['\n', '\r']).to_string()) {
                    break;
                }
            }
        }
    }
}

pub fn spawn_detached(program: impl AsRef<OsStr>, args: &[&str]) {
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

const GUARD: &str = r#"parent=$0
exec 3<&0
"$@" <&3 3<&- &
child=$!
exec 3<&-
(while kill -0 "$parent" 2>/dev/null; do sleep 1; done; kill -9 "$child" 2>/dev/null) </dev/null >/dev/null 2>&1 &
watcher=$!
wait "$child"
status=$?
kill "$watcher" 2>/dev/null
exit $status"#;

const STDERR_TAIL: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group(u32);

const GONE: Duration = Duration::from_secs(2);

impl Group {
    fn signal(self, signal: &str) -> bool {
        let group = format!("-{}", self.0);
        Command::new("kill")
            .args(["-s", signal, "--", &group])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    pub fn kill(self) {
        self.signal("KILL");
    }

    fn kill_and_wait(self) {
        self.kill();
        let deadline = Instant::now() + GONE;
        while self.signal("0") && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub struct Piped {
    child: Child,
    group: Group,
    stdin: Option<std::process::ChildStdin>,
    stdout: Option<std::process::ChildStdout>,
    stderr: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

pub fn spawn_guarded(program: impl AsRef<OsStr>, args: &[&str]) -> Result<Piped, Error> {
    let parent = std::process::id().to_string();
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(GUARD)
        .arg(&parent)
        .arg(program.as_ref())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_process_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| spawn_error(program.as_ref(), e))?;
    let stderr = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    if let Some(pipe) = child.stderr.take() {
        let tail = std::sync::Arc::clone(&stderr);
        std::thread::spawn(move || {
            each_line(pipe, |line| {
                let mut lines = tail
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if lines.len() == STDERR_TAIL {
                    lines.remove(0);
                }
                lines.push(line);
                true
            });
        });
    }
    Ok(Piped {
        group: Group(child.id()),
        stdin: child.stdin.take(),
        stdout: child.stdout.take(),
        stderr,
        child,
    })
}

impl Piped {
    pub fn group(&self) -> Group {
        self.group
    }

    pub fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        self.stdin.take()
    }

    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.stdout.take()
    }

    pub fn stderr_tail(&self) -> Vec<String> {
        self.stderr
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn finish(&mut self, grace: Duration) -> bool {
        self.stdin.take();
        let deadline = Instant::now() + grace;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                self.group.kill_and_wait();
                return true;
            }
            if Instant::now() >= deadline {
                self.group.kill();
                let _ = self.child.wait();
                self.group.kill_and_wait();
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Piped {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            self.group.kill();
            let _ = self.child.wait();
            self.group.kill_and_wait();
        }
    }
}

pub fn check_status(status: ExitStatus, what: &str) -> Result<(), Error> {
    if status.success() {
        return Ok(());
    }
    match status.code() {
        None => Err(Error::Interrupted),
        Some(code) => Err(Error::CommandFailed(format!(
            "{what} failed (exit code {code})"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_sink_merges_stdout_and_stderr_and_keeps_the_status() {
        let mut lines = Vec::new();
        let status = run(
            "sh",
            &["-c", "echo out; echo err >&2; printf 'no newline'; exit 3"],
            None,
            None,
            Sink::Lines(&mut |line| lines.push(line)),
        )
        .unwrap();
        assert_eq!(status.code(), Some(3));
        lines.sort();
        assert_eq!(lines, ["err", "no newline", "out"]);
        assert!(matches!(
            check_status(status, "sh"),
            Err(Error::CommandFailed(message)) if message == "sh failed (exit code 3)"
        ));
    }

    #[test]
    fn split_runs_keep_stdout_apart_from_stderr() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let status = run_split(
            "sh",
            &[
                "-c",
                "echo '{\"a\":1}'; echo progress >&2; echo done; exit 2",
            ],
            None,
            None,
            &mut |line| out.push(line),
            Sink::Lines(&mut |line| err.push(line)),
        )
        .unwrap();
        assert_eq!(status.code(), Some(2));
        assert_eq!(out, ["{\"a\":1}", "done"]);
        assert_eq!(err, ["progress"]);
    }

    #[test]
    fn a_cancelled_sink_stops_the_child_and_its_group() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let mut lines = Vec::new();
        let result = run(
            "sh",
            &["-c", "echo started; sleep 30 & wait"],
            None,
            None,
            Sink::Cancellable(
                &mut |line| {
                    lines.push(line);
                    cancel.store(true, Ordering::SeqCst);
                },
                &cancel,
            ),
        );
        assert!(matches!(result, Err(Error::Interrupted)));
        assert_eq!(lines, ["started"]);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_cancelled_split_run_stops_the_build() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let mut out = Vec::new();
        let result = run_split(
            "sh",
            &["-c", "echo '{}'; echo Compiling >&2; sleep 30 & wait"],
            None,
            None,
            &mut |line| out.push(line),
            Sink::Cancellable(&mut |_| cancel.store(true, Ordering::SeqCst), &cancel),
        );
        assert!(matches!(result, Err(Error::Interrupted)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_guarded_child_talks_through_its_pipes() {
        use std::io::Write;
        let mut piped = spawn_guarded(
            "sh",
            &["-c", "read line; echo \"got $line\"; echo oops >&2"],
        )
        .unwrap();
        let mut stdin = piped.take_stdin().unwrap();
        stdin.write_all(b"hello\n").unwrap();
        drop(stdin);
        let mut out = String::new();
        piped
            .take_stdout()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "got hello\n");
        assert!(piped.finish(Duration::from_secs(5)));
        let started = Instant::now();
        while piped.stderr_tail().is_empty() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(piped.stderr_tail(), ["oops"]);
    }

    #[test]
    fn a_guarded_child_dies_with_its_parent() {
        let mut parent = Command::new("sleep").arg("30").spawn().unwrap();
        let mut guard = Command::new("sh")
            .arg("-c")
            .arg(GUARD)
            .arg(parent.id().to_string())
            .args(["sleep", "30"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(guard.try_wait().unwrap().is_none());
        parent.kill().unwrap();
        parent.wait().unwrap();
        let started = Instant::now();
        while guard.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn a_hung_guarded_child_is_killed_with_its_group() {
        let mut piped = spawn_guarded("sh", &["-c", "trap '' TERM; sleep 30"]).unwrap();
        let started = Instant::now();
        assert!(!piped.finish(Duration::from_millis(200)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn finishing_waits_until_no_process_of_the_group_is_left() {
        let mut piped = spawn_guarded("sleep", &["30"]).unwrap();
        let group = piped.group();
        assert!(group.signal("0"), "the group answers while it runs");
        piped.finish(Duration::from_millis(100));
        assert!(!group.signal("0"), "a process of the group outlived finish");
    }

    #[test]
    fn lines_are_lossy_utf8_without_line_endings() {
        let (tx, rx) = mpsc::channel();
        read_lines(&b"a\r\n\xff\n"[..], &tx);
        drop(tx);
        let lines: Vec<String> = rx.iter().collect();
        assert_eq!(lines, ["a", "\u{fffd}"]);
    }
}
