use crate::reply::{seconds, Reply};
use espx_core::error::Error;
use serde::Serialize;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const KEPT_LINES: usize = 400;
const TAIL: usize = 20;
const KEPT_JOBS: usize = 64;
pub const DEFAULT_WAIT: Duration = Duration::from_secs(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progress {
    pub step: u64,
    pub total: Option<u64>,
    pub message: String,
}

#[derive(Default)]
struct Inner {
    lines: VecDeque<String>,
    count: u64,
    progress: Option<Progress>,
    outcome: Option<Reply>,
}

pub struct Job {
    pub id: String,
    pub tool: &'static str,
    pub started: Instant,
    pub cancel: Arc<AtomicBool>,
    inner: Mutex<Inner>,
    version: watch::Sender<u64>,
}

impl Job {
    fn new(id: String, tool: &'static str) -> Job {
        Job {
            id,
            tool,
            started: Instant::now(),
            cancel: Arc::new(AtomicBool::new(false)),
            inner: Mutex::new(Inner::default()),
            version: watch::Sender::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn bump(&self) {
        self.version.send_modify(|v| *v += 1);
    }

    pub fn line(&self, text: impl Into<String>) {
        let mut inner = self.lock();
        inner.lines.push_back(text.into());
        inner.count += 1;
        while inner.lines.len() > KEPT_LINES {
            inner.lines.pop_front();
        }
        drop(inner);
        self.bump();
    }

    pub fn progress(&self, message: impl Into<String>, total: Option<u64>) {
        let mut inner = self.lock();
        let step = inner.progress.as_ref().map_or(1, |p| p.step + 1);
        inner.progress = Some(Progress {
            step,
            total,
            message: message.into(),
        });
        drop(inner);
        self.bump();
    }

    pub fn lines(&self) -> Vec<String> {
        self.lock().lines.iter().cloned().collect()
    }

    pub fn tail(&self) -> Vec<String> {
        let inner = self.lock();
        inner
            .lines
            .iter()
            .skip(inner.lines.len().saturating_sub(TAIL))
            .cloned()
            .collect()
    }

    pub fn latest_progress(&self) -> Option<Progress> {
        self.lock().progress.clone()
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.bump();
    }

    pub fn outcome(&self) -> Option<Reply> {
        self.lock().outcome.clone()
    }

    pub fn finish(&self, reply: Reply) {
        self.lock().outcome = Some(reply);
        self.bump();
    }

    pub fn state(&self) -> State {
        match self.lock().outcome.as_ref() {
            None => State::Running,
            Some(_) if self.is_cancelled() => State::Cancelled,
            Some(reply) if reply.error => State::Failed,
            Some(_) => State::Done,
        }
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }

    pub fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub fn status(&self) -> Reply {
        let state = self.state();
        let elapsed = seconds(self.started.elapsed().as_millis());
        let outcome = self.outcome();
        let summary = match (&outcome, state) {
            (_, State::Running) => format!(
                "{} is still running ({elapsed} so far). Call job_wait with job `{}` to keep waiting, or job_cancel to stop it.",
                self.tool, self.id
            ),
            (Some(reply), _) => format!("{} {}: {}", self.tool, label(state), reply.summary),
            (None, _) => format!("{} {}", self.tool, label(state)),
        };
        Reply::ok(
            summary,
            json!({
                "job": self.id,
                "tool": self.tool,
                "state": state,
                "elapsed_ms": self.elapsed_ms(),
                "progress": self.latest_progress(),
                "tail": self.tail(),
            }),
        )
    }

    pub fn reply(&self) -> Reply {
        match self.outcome() {
            Some(reply) => reply
                .with("job", json!(self.id))
                .with("state", json!(self.state())),
            None => self.status(),
        }
    }
}

fn label(state: State) -> &'static str {
    match state {
        State::Running => "is running",
        State::Done => "finished",
        State::Failed => "failed",
        State::Cancelled => "was cancelled",
    }
}

#[derive(Default)]
pub struct Jobs {
    next: AtomicU64,
    table: Mutex<VecDeque<Arc<Job>>>,
}

impl Jobs {
    pub fn start(
        &self,
        tool: &'static str,
        work: impl FnOnce(&Job) -> Result<Reply, Error> + Send + 'static,
    ) -> Arc<Job> {
        let id = format!("job-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1);
        let job = Arc::new(Job::new(id, tool));
        {
            let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
            table.push_back(Arc::clone(&job));
            while table.len() > KEPT_JOBS {
                let Some(position) = table.iter().position(|job| job.state() != State::Running)
                else {
                    break;
                };
                table.remove(position);
            }
        }
        let worker = Arc::clone(&job);
        tokio::task::spawn_blocking(move || {
            let reply = match work(&worker) {
                Ok(reply) => reply,
                Err(Error::Interrupted) if worker.is_cancelled() => {
                    Reply::fail(format!("{} was cancelled", worker.tool), json!({}))
                }
                Err(error) => Reply::from_error(&error).with("tail", json!(worker.tail())),
            };
            worker.finish(reply);
        });
        job
    }

    pub fn find(&self, id: &str) -> Result<Arc<Job>, Error> {
        self.table
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|job| job.id == id)
            .cloned()
            .ok_or_else(|| {
                Error::CommandFailed(format!(
                    "there is no job `{id}`; jobs are kept until 64 newer ones finish, and are lost when espx mcp restarts"
                ))
            })
    }

    pub fn cancel_all(&self) {
        for job in self
            .table
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
        {
            if job.state() == State::Running {
                job.cancel();
            }
        }
    }
}

pub enum Waited {
    Finished,
    Running,
    Cancelled,
}

pub async fn wait(
    job: &Job,
    wait: Duration,
    cancelled: impl std::future::Future<Output = ()>,
    mut on_progress: impl FnMut(&Progress),
) -> Waited {
    let deadline = tokio::time::Instant::now() + wait;
    let mut updates = job.subscribe();
    let mut sent: Option<Progress> = None;
    tokio::pin!(cancelled);
    loop {
        if job.outcome().is_some() {
            return Waited::Finished;
        }
        if let Some(progress) = job.latest_progress().filter(|p| sent.as_ref() != Some(p)) {
            on_progress(&progress);
            sent = Some(progress);
        }
        tokio::select! {
            () = &mut cancelled => {
                job.cancel();
                return Waited::Cancelled;
            }
            () = tokio::time::sleep_until(deadline) => {
                return if job.outcome().is_some() { Waited::Finished } else { Waited::Running };
            }
            changed = updates.changed() => {
                if changed.is_err() {
                    return Waited::Finished;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_outlives_its_wait_and_finishes_later() {
        let jobs = Jobs::default();
        let job = jobs.start("build", |job| {
            job.line("Compiling a");
            job.progress("Compiling a", None);
            std::thread::sleep(Duration::from_millis(400));
            job.line("Finished");
            Ok(Reply::ok("built", json!({})))
        });
        let mut seen = Vec::new();
        let first = wait(
            &job,
            Duration::from_millis(100),
            std::future::pending(),
            |p| {
                seen.push(p.message.clone());
            },
        )
        .await;
        assert!(matches!(first, Waited::Running));
        let status = job.status();
        assert_eq!(status.data["state"], "running");
        assert!(status.summary.contains("job_wait"));
        let second = wait(&job, Duration::from_secs(5), std::future::pending(), |_| {}).await;
        assert!(matches!(second, Waited::Finished));
        assert_eq!(seen, ["Compiling a"]);
        let reply = jobs.find(&job.id).unwrap().reply();
        assert_eq!(reply.summary, "built");
        assert_eq!(reply.data["state"], "done");
        assert_eq!(job.tail(), ["Compiling a", "Finished"]);
        assert!(jobs.find("job-99").is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancelling_the_wait_cancels_the_job() {
        let jobs = Jobs::default();
        let job = jobs.start("flash", |job| {
            while !job.is_cancelled() {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(Error::Interrupted)
        });
        let cancelled = wait(
            &job,
            Duration::from_secs(10),
            tokio::time::sleep(Duration::from_millis(100)),
            |_| {},
        )
        .await;
        assert!(matches!(cancelled, Waited::Cancelled));
        let done = wait(&job, Duration::from_secs(5), std::future::pending(), |_| {}).await;
        assert!(matches!(done, Waited::Finished));
        assert_eq!(job.state(), State::Cancelled);
        assert!(job.reply().summary.contains("cancelled"));
    }
}
