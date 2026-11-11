use crate::error::Error;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::mpsc;

pub type EnvMap = HashMap<String, String>;

pub enum Sink<'a> {
    Inherit,
    Stderr,
    Lines(&'a mut dyn FnMut(String)),
}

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
    let on_line = match sink {
        Sink::Inherit => return cmd.status().map_err(|e| spawn_error(program.as_ref(), e)),
        Sink::Stderr => {
            return cmd
                .stdout(Stdio::from(std::io::stderr()))
                .status()
                .map_err(|e| spawn_error(program.as_ref(), e))
        }
        Sink::Lines(on_line) => on_line,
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
    for line in rx {
        on_line(line);
    }
    child.wait().map_err(Error::Io)
}

pub fn read_lines(reader: impl Read, tx: &mpsc::Sender<String>) {
    let mut reader = BufReader::new(reader);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                let text = text.trim_end_matches(['\n', '\r']);
                if tx.send(text.to_string()).is_err() {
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
    fn lines_are_lossy_utf8_without_line_endings() {
        let (tx, rx) = mpsc::channel();
        read_lines(&b"a\r\n\xff\n"[..], &tx);
        drop(tx);
        let lines: Vec<String> = rx.iter().collect();
        assert_eq!(lines, ["a", "\u{fffd}"]);
    }
}
