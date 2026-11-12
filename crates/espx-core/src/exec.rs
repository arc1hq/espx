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
    fn lines_are_lossy_utf8_without_line_endings() {
        let (tx, rx) = mpsc::channel();
        read_lines(&b"a\r\n\xff\n"[..], &tx);
        drop(tx);
        let lines: Vec<String> = rx.iter().collect();
        assert_eq!(lines, ["a", "\u{fffd}"]);
    }
}
