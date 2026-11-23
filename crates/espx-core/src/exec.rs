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
    if WINDOWLESS.load(Ordering::SeqCst) {
        hide_window(&mut cmd);
    }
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

#[cfg(windows)]
fn own_process_group(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static WINDOWLESS: AtomicBool = AtomicBool::new(false);

pub fn hide_console_windows() {
    WINDOWLESS.store(true, Ordering::SeqCst);
}

#[cfg(unix)]
fn hide_window(cmd: &mut Command) -> &mut Command {
    cmd
}

#[cfg(windows)]
fn hide_window(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

fn quiet(program: &str, args: &[&str]) -> bool {
    let mut cmd = Command::new(program);
    hide_window(&mut cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn kill_tree(pid: u32) -> bool {
    quiet("taskkill", &["/PID", &pid.to_string(), "/T", "/F"])
}

fn stop(child: &mut Child) {
    if cfg!(windows) {
        kill_tree(child.id());
    } else {
        quiet("kill", &["-s", "TERM", "--", &format!("-{}", child.id())]);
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
    let mut cmd = Command::new(program);
    let _ = hide_window(&mut cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(windows)]
fn powershell(script: &str) {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let program = Path::new(&root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    spawn_detached(
        program,
        &["-NoProfile", "-NonInteractive", "-Command", script],
    );
}

#[cfg(windows)]
pub fn remove_after_exit(path: &Path) {
    let quoted = path.display().to_string().replace('\'', "''");
    powershell(&format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; Remove-Item -LiteralPath '{quoted}' -Force",
        std::process::id()
    ));
}

#[cfg(windows)]
pub fn start_after_exit(program: &Path) {
    let quoted = program.display().to_string().replace('\'', "''");
    powershell(&format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; Start-Process -FilePath '{quoted}'",
        std::process::id()
    ));
}

#[cfg(unix)]
pub fn start_after_exit(program: &Path) {
    spawn_detached(program, &[]);
}

#[cfg(unix)]
pub fn remove_after_exit(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[cfg(windows)]
fn guard(parent: u32, child: u32) {
    powershell(&format!(
        "$c = Get-Process -Id {child} -ErrorAction SilentlyContinue; \
         if ($null -eq $c) {{ exit }}; $null = $c.Handle; \
         $p = Get-Process -Id {parent} -ErrorAction SilentlyContinue; \
         while ($null -ne $p -and -not $p.HasExited -and -not $c.HasExited) {{ $null = $c.WaitForExit(1000) }}; \
         if (-not $c.HasExited) {{ $c.Kill() }}"
    ));
}

#[cfg(unix)]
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

#[cfg(unix)]
const GONE: Duration = Duration::from_secs(2);

impl Group {
    #[cfg(unix)]
    fn alive(self) -> bool {
        self.signal("0")
    }

    #[cfg(unix)]
    fn signal(self, signal: &str) -> bool {
        quiet("kill", &["-s", signal, "--", &format!("-{}", self.0)])
    }

    #[cfg(unix)]
    pub fn kill(self) {
        self.signal("KILL");
    }

    #[cfg(windows)]
    pub fn kill(self) {
        kill_tree(self.0);
    }
}

#[cfg(unix)]
fn kill_the_rest(group: Group) {
    group.kill();
    let deadline = Instant::now() + GONE;
    while group.alive() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(windows)]
fn kill_the_rest(_group: Group) {}

pub struct Piped {
    child: Child,
    group: Group,
    stdin: Option<std::process::ChildStdin>,
    stdout: Option<std::process::ChildStdout>,
    stderr: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[cfg(unix)]
fn guarded(program: &OsStr, args: &[&str]) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c")
        .arg(GUARD)
        .arg(std::process::id().to_string())
        .arg(program)
        .args(args);
    cmd
}

#[cfg(windows)]
fn guarded(program: &OsStr, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd
}

#[cfg(unix)]
fn guard(_parent: u32, _child: u32) {}

pub fn spawn_guarded(program: impl AsRef<OsStr>, args: &[&str]) -> Result<Piped, Error> {
    let mut cmd = guarded(program.as_ref(), args);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_process_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| spawn_error(program.as_ref(), e))?;
    guard(std::process::id(), child.id());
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
                kill_the_rest(self.group);
                return true;
            }
            if Instant::now() >= deadline {
                self.group.kill();
                let _ = self.child.kill();
                let _ = self.child.wait();
                kill_the_rest(self.group);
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
            let _ = self.child.kill();
            let _ = self.child.wait();
            kill_the_rest(self.group);
        }
    }
}

const CONTROL_C: i32 = -1_073_741_510;

pub fn exit_code(status: ExitStatus) -> Result<i32, Error> {
    match status.code() {
        Some(code) if !(cfg!(windows) && code == CONTROL_C) => Ok(code),
        Some(_) | None => Err(Error::Interrupted),
    }
}

pub fn check_status(status: ExitStatus, what: &str) -> Result<(), Error> {
    if status.success() {
        return Ok(());
    }
    let code = exit_code(status)?;
    Err(Error::CommandFailed(format!(
        "{what} failed (exit code {code})"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn script(unix: &'static str, _windows: &'static str) -> (&'static str, [&'static str; 2]) {
        ("sh", ["-c", unix])
    }

    #[cfg(windows)]
    fn script(_unix: &'static str, windows: &'static str) -> (&'static str, [&'static str; 2]) {
        ("cmd", ["/c", windows])
    }

    fn sleeper() -> (&'static str, Vec<&'static str>) {
        if cfg!(windows) {
            ("ping", vec!["-n", "30", "127.0.0.1"])
        } else {
            ("sleep", vec!["30"])
        }
    }

    fn shown(lines: &[String]) -> Vec<&str> {
        lines.iter().map(|line| line.trim_end()).collect()
    }

    #[test]
    fn lines_sink_merges_stdout_and_stderr_and_keeps_the_status() {
        let mut lines = Vec::new();
        let (program, args) = script(
            "echo out; echo err >&2; printf 'no newline'; exit 3",
            "echo out& echo err>&2& <nul set /p =no newline& exit 3",
        );
        let status = run(
            program,
            &args,
            None,
            None,
            Sink::Lines(&mut |line| lines.push(line)),
        )
        .unwrap();
        assert_eq!(status.code(), Some(3));
        lines.sort();
        assert_eq!(shown(&lines), ["err", "no newline", "out"]);
        assert!(matches!(
            check_status(status, "sh"),
            Err(Error::CommandFailed(message)) if message == "sh failed (exit code 3)"
        ));
    }

    #[test]
    fn split_runs_keep_stdout_apart_from_stderr() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let (program, args) = script(
            "echo '{}'; echo progress >&2; echo done; exit 2",
            "echo {}& echo progress>&2& echo done& exit 2",
        );
        let status = run_split(
            program,
            &args,
            None,
            None,
            &mut |line| out.push(line),
            Sink::Lines(&mut |line| err.push(line)),
        )
        .unwrap();
        assert_eq!(status.code(), Some(2));
        assert_eq!(shown(&out), ["{}", "done"]);
        assert_eq!(shown(&err), ["progress"]);
    }

    #[test]
    fn a_cancelled_sink_stops_the_child_and_its_group() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let mut lines = Vec::new();
        let (program, args) = script(
            "echo started; sleep 30 & wait",
            "echo started& ping -n 30 127.0.0.1 >nul",
        );
        let result = run(
            program,
            &args,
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
        assert_eq!(shown(&lines), ["started"]);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_cancelled_split_run_stops_the_build() {
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let mut out = Vec::new();
        let (program, args) = script(
            "echo '{}'; echo Compiling >&2; sleep 30 & wait",
            "echo {}& echo Compiling>&2& ping -n 30 127.0.0.1 >nul",
        );
        let result = run_split(
            program,
            &args,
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
        let (program, args) = script(
            "read line; echo \"got $line\"; echo oops >&2",
            "set /p line=& call echo got %^line%& echo oops>&2",
        );
        let mut piped = spawn_guarded(program, &args).unwrap();
        let mut stdin = piped.take_stdin().unwrap();
        stdin.write_all(b"hello\n").unwrap();
        drop(stdin);
        let mut out = String::new();
        piped
            .take_stdout()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out.trim_end(), "got hello");
        assert!(piped.finish(Duration::from_secs(5)));
        let started = Instant::now();
        while piped.stderr_tail().is_empty() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(shown(&piped.stderr_tail()), ["oops"]);
    }

    #[test]
    fn a_guarded_child_dies_with_its_parent() {
        let (program, args) = sleeper();
        let mut parent = Command::new(program)
            .args(&args)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut child = guarded_by(parent.id(), program, &args);
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none());
        parent.kill().unwrap();
        parent.wait().unwrap();
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(15));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(unix)]
    fn guarded_by(parent: u32, program: &str, args: &[&str]) -> Child {
        Command::new("sh")
            .arg("-c")
            .arg(GUARD)
            .arg(parent.to_string())
            .arg(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    #[cfg(windows)]
    fn guarded_by(parent: u32, program: &str, args: &[&str]) -> Child {
        let child = Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        guard(parent, child.id());
        child
    }

    #[test]
    fn a_hung_guarded_child_is_killed_with_its_group() {
        let (program, args) = script("trap '' TERM; sleep 30", "ping -n 30 127.0.0.1 >nul");
        let mut piped = spawn_guarded(program, &args).unwrap();
        let started = Instant::now();
        assert!(!piped.finish(Duration::from_millis(200)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn finishing_waits_until_no_process_of_the_group_is_left() {
        let (program, args) = sleeper();
        let mut piped = spawn_guarded(program, &args).unwrap();
        assert!(running(&mut piped), "the group answers while it runs");
        piped.finish(Duration::from_millis(100));
        assert!(
            !running(&mut piped),
            "a process of the group outlived finish"
        );
    }

    #[cfg(unix)]
    fn running(piped: &mut Piped) -> bool {
        piped.group().alive()
    }

    #[cfg(windows)]
    fn running(piped: &mut Piped) -> bool {
        piped.child.try_wait().unwrap().is_none()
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
