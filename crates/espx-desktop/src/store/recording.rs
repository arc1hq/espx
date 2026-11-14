use super::{Report, Store, StoreEvent};
use crate::live::ProjectId;
use crate::monitor::Watching;
use crate::replay::{Replay, ReplayId};
use crate::session::{Mode, Phase};
use crate::wording;
use espx_core::board::BoardId;
use espx_core::event::now_ms;
use espx_core::hub::{Attachment, MonitorOptions, Since};
use espx_core::recording::{self, Details, Saved, Summary};
use espx_core::Error;
use espx_desktop::settings::ActiveSettings;
use gpui::{AppContext, Context, Entity, PathPromptOptions, Task};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Recording {
    pub board: String,
    pub path: PathBuf,
    pub since: u64,
    pub bytes: u64,
    pub quiet: bool,
    _attachment: Attachment,
}

pub(super) struct Summarized {
    bytes: u64,
    summary: Result<Summary, String>,
}

fn board_key(id: &str) -> String {
    id.to_ascii_lowercase()
}

impl Store {
    pub fn recording(&self, id: &str) -> Option<&Recording> {
        self.recordings.get(&board_key(id))
    }

    pub fn recordings_now(&self) -> Vec<&Recording> {
        let mut now: Vec<&Recording> = self.recordings.values().collect();
        now.sort_by_key(|recording| recording.since);
        now
    }

    pub fn recording_changing(&self, id: &str) -> bool {
        self.recording_work.contains_key(&board_key(id))
    }

    pub fn is_recording(&self, path: &Path) -> bool {
        self.recordings
            .values()
            .any(|recording| recording.path == path)
    }

    pub fn streaming(&self, id: &str, cx: &gpui::App) -> bool {
        let watching = self
            .monitor(id)
            .is_some_and(|monitor| matches!(monitor.read(cx).state, Watching::Live { .. }));
        watching
            || self.sessions.values().any(|running| {
                let session = running.session.read(cx);
                matches!(session.phase, Phase::Running { .. })
                    && session
                        .board
                        .as_deref()
                        .is_some_and(|board| board.eq_ignore_ascii_case(id))
            })
    }

    fn uses_board(&self, id: &str, cx: &gpui::App) -> bool {
        let watching = self
            .monitor(id)
            .is_some_and(|monitor| monitor.read(cx).state.active());
        watching || self.project_on(id, cx).is_some()
    }

    pub fn project_on(&self, id: &str, cx: &gpui::App) -> Option<ProjectId> {
        self.sessions
            .iter()
            .find(|(_, running)| {
                let session = running.session.read(cx);
                session.phase.busy()
                    && session
                        .board
                        .as_deref()
                        .is_some_and(|board| board.eq_ignore_ascii_case(id))
            })
            .map(|(project, _)| *project)
    }

    pub fn toggle_recording(&mut self, id: &str, cx: &mut Context<Store>) {
        if self.recording(id).is_some() {
            self.stop_recording(id, cx);
        } else {
            self.start_recording(id, Since::Now, false, cx);
        }
    }

    pub fn start_recording(
        &mut self,
        id: &str,
        since: Since,
        quiet: bool,
        cx: &mut Context<Store>,
    ) {
        let key = board_key(id);
        if self.recording_work.contains_key(&key) || self.recordings.contains_key(&key) {
            return;
        }
        let label = self.board_label(Some(id));
        if !self.streaming(id, cx) {
            cx.emit(StoreEvent::RecordingFailed(Report::failed(
                format!("Could not record {label}"),
                format!("Nothing is reading {label} right now. Run a project on it, or open its monitor, then record."),
            )));
            return;
        }
        let path = recording::next_path(&BoardId(id.to_string()));
        let details = Details {
            name: None,
            board: Some(label.clone()),
            project: self
                .project_on(id, cx)
                .and_then(|project| self.project(project))
                .map(|opened| opened.project.dir.clone()),
        };
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.to_string());
        let baud = cx.settings().boards.monitor_baud;
        let target = path.clone();
        let started = cx.background_executor().spawn(async move {
            let attachment = hub.share(
                &board,
                MonitorOptions {
                    baud: Some(baud),
                    reset: false,
                    ..MonitorOptions::default()
                },
            )?;
            if !attachment.joined() {
                return Err(Error::NotAttached(board.to_string()));
            }
            hub.record_since(&board, Some(&target), since)?;
            let _ = recording::write_details(&target, &details);
            Ok(attachment)
        });
        let board = id.to_string();
        let task = cx.spawn(async move |this, cx| {
            let result = started.await;
            this.update(cx, |store, cx| {
                store.recording_work.remove(&key);
                match result {
                    Ok(attachment) => {
                        let bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
                        store.recordings.insert(
                            key,
                            Recording {
                                board,
                                path,
                                since: now_ms(),
                                bytes,
                                quiet,
                                _attachment: attachment,
                            },
                        );
                    }
                    Err(error) => {
                        let _ = recording::delete(&path);
                        cx.emit(StoreEvent::RecordingFailed(Report::failed(
                            format!("Could not record {label}"),
                            wording::error(&error),
                        )));
                    }
                }
                cx.notify();
            })
        });
        self.recording_work.insert(board_key(id), task);
        cx.notify();
    }

    pub fn stop_recording(&mut self, id: &str, cx: &mut Context<Store>) {
        let key = board_key(id);
        if self.recording_work.contains_key(&key) {
            return;
        }
        let Some(recording) = self.recordings.remove(&key) else {
            return;
        };
        let hub = Arc::clone(&self.hub);
        let board = BoardId(recording.board.clone());
        let stopped = cx.background_executor().spawn(async move {
            let result = match hub.recording(&board) {
                Some(path) if path == recording.path => hub.record(&board, None),
                Some(_) | None => Ok(()),
            };
            let Recording {
                board, path, quiet, ..
            } = recording;
            (result, board, path, quiet)
        });
        let finished = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let (result, board, path, quiet) = stopped.await;
            this.update(cx, |store, cx| {
                store.recording_work.remove(&finished);
                match result {
                    Ok(()) | Err(Error::NotAttached(_) | Error::BoardNotAttached(_)) => {
                        let empty = std::fs::metadata(&path).map_or(true, |meta| meta.len() == 0);
                        if empty {
                            let _ = recording::delete(&path);
                            cx.emit(StoreEvent::RecordingEmpty { board, quiet });
                        } else {
                            cx.emit(StoreEvent::RecordingSaved { board, path, quiet });
                        }
                    }
                    Err(error) => cx.emit(StoreEvent::RecordingFailed(Report::failed(
                        "Could not stop the recording".to_string(),
                        wording::error(&error),
                    ))),
                }
                store.list_recordings(cx);
                cx.notify();
            })
        });
        self.recording_work.insert(key, task);
        cx.notify();
    }

    pub fn stop_all_recordings(&mut self, cx: &mut Context<Store>) {
        let boards: Vec<String> = self
            .recordings
            .values()
            .map(|recording| recording.board.clone())
            .collect();
        for board in boards {
            self.stop_recording(&board, cx);
        }
    }

    pub(super) fn check_recordings(&mut self, cx: &mut Context<Store>) {
        let mut ended = Vec::new();
        for (key, recording) in &mut self.recordings {
            if self.recording_work.contains_key(key) {
                continue;
            }
            if let Ok(meta) = std::fs::metadata(&recording.path) {
                recording.bytes = meta.len();
            }
            let writing = self.hub.recording(&BoardId(recording.board.clone()));
            if writing.as_deref() != Some(recording.path.as_path()) {
                ended.push(recording.board.clone());
            }
        }
        let unused: Vec<String> = self
            .recordings
            .values()
            .filter(|recording| !self.uses_board(&recording.board, cx))
            .map(|recording| recording.board.clone())
            .collect();
        for board in ended.into_iter().chain(unused) {
            self.stop_recording(&board, cx);
        }
        self.record_runs(cx);
    }

    fn record_runs(&mut self, cx: &mut Context<Store>) {
        let every = cx.settings().recordings.record_runs;
        let armed = &self.armed;
        let sessions = &self.sessions;
        self.armed = armed
            .iter()
            .filter(|project| {
                sessions
                    .get(project)
                    .is_some_and(|running| running.session.read(cx).phase.busy())
            })
            .copied()
            .collect();
        let running: Vec<(ProjectId, u64, String)> = self
            .sessions
            .iter()
            .filter_map(|(project, running)| {
                let session = running.session.read(cx);
                let Phase::Running { since } = session.phase else {
                    return None;
                };
                Some((*project, since, session.board.clone()?))
            })
            .collect();
        for (project, since, board) in running {
            let armed = self.armed.contains(&project);
            if !(armed || every) || !self.recorded_runs.insert((project, since)) {
                continue;
            }
            self.armed.remove(&project);
            if self.recording(&board).is_none() && !self.recording_changing(&board) {
                self.start_recording(&board, Since::Boot, !armed, cx);
            }
        }
    }

    pub fn run_and_record(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        self.armed.insert(id);
        self.start(id, Mode::Run, cx);
    }

    pub fn list_recordings(&mut self, cx: &mut Context<Store>) {
        let keep = cx.settings().recordings.keep();
        let protect: Vec<PathBuf> = self
            .recordings
            .values()
            .map(|recording| recording.path.clone())
            .chain(
                self.replays
                    .iter()
                    .map(|(_, replay)| replay.read(cx).path.clone()),
            )
            .collect();
        let listed = cx.background_executor().spawn(async move {
            let pruned = recording::prune(keep, &protect);
            (pruned, recording::saved())
        });
        self.listing = Some(cx.spawn(async move |this, cx| {
            let (pruned, files) = listed.await;
            this.update(cx, |store, cx| {
                if !pruned.is_empty() {
                    cx.emit(StoreEvent::RecordingsPruned {
                        count: pruned.len(),
                    });
                }
                if store.recording_files != files {
                    store.recording_files = files;
                    cx.notify();
                }
                store.summarize(cx);
            })
        }));
    }

    fn summarize(&mut self, cx: &mut Context<Store>) {
        let files = &self.recording_files;
        self.summaries
            .retain(|path, _| files.iter().any(|file| &file.path == path));
        let wanted: Vec<(PathBuf, u64)> = files
            .iter()
            .filter(|file| !self.is_recording(&file.path))
            .filter(|file| {
                self.summaries
                    .get(&file.path)
                    .is_none_or(|known| known.bytes != file.bytes)
            })
            .map(|file| (file.path.clone(), file.bytes))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let read = cx.background_executor().spawn(async move {
            wanted
                .into_iter()
                .map(|(path, bytes)| {
                    let summary = recording::summary(&path).map_err(|error| wording::error(&error));
                    (path, bytes, summary)
                })
                .collect::<Vec<_>>()
        });
        self.summarizing = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |store, cx| {
                for (path, bytes, summary) in read {
                    store.summaries.insert(path, Summarized { bytes, summary });
                }
                cx.notify();
            })
        }));
    }

    pub fn summary_of(&self, file: &Saved) -> Option<&Result<Summary, String>> {
        self.summaries
            .get(&file.path)
            .filter(|known| known.bytes == file.bytes)
            .map(|known| &known.summary)
    }

    pub fn saved_recording(&self, path: &Path) -> Option<&Saved> {
        self.recording_files.iter().find(|file| file.path == path)
    }

    pub fn rename_recording(
        path: PathBuf,
        name: String,
        cx: &mut Context<Store>,
    ) -> Task<gpui::Result<Result<Details, String>>> {
        let target = path.clone();
        let saved = cx
            .background_executor()
            .spawn(async move { recording::rename(&target, Some(&name)) });
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            this.update(cx, |store, cx| match result {
                Ok(details) => {
                    store.renamed(&path, &details, cx);
                    Ok(details)
                }
                Err(error) => Err(wording::error(&error)),
            })
        })
    }

    fn renamed(&mut self, path: &Path, details: &Details, cx: &mut Context<Store>) {
        for file in &mut self.recording_files {
            if file.path == path {
                file.details = details.clone();
            }
        }
        for (_, replay) in &self.replays {
            replay.update(cx, |replay, cx| {
                if replay.path == path {
                    replay.details = details.clone();
                    cx.notify();
                }
            });
        }
        cx.notify();
    }

    pub fn delete_recording(&mut self, path: PathBuf, title: String, cx: &mut Context<Store>) {
        let target = path.clone();
        let deleted = cx
            .background_executor()
            .spawn(async move { recording::delete(&target) });
        self.deleting = Some(cx.spawn(async move |this, cx| {
            let result = deleted.await;
            this.update(cx, |store, cx| {
                match result {
                    Ok(()) => {
                        store.recording_files.retain(|file| file.path != path);
                        cx.emit(StoreEvent::RecordingDeleted { title });
                    }
                    Err(error) => cx.emit(StoreEvent::RecordingFailed(Report::failed(
                        format!("Could not delete {title}"),
                        wording::error(&error),
                    ))),
                }
                store.list_recordings(cx);
                cx.notify();
            })
        }));
    }

    pub fn folder_label(&self, folder: &str) -> String {
        let named = |id: &str| {
            BoardId(id.to_string())
                .file_name()
                .eq_ignore_ascii_case(folder)
        };
        self.live
            .boards
            .iter()
            .find(|board| named(&board.id))
            .map(crate::live::Board::label)
            .or_else(|| {
                self.live
                    .labels
                    .iter()
                    .find(|(id, _)| named(id))
                    .map(|(_, label)| label.clone())
            })
            .unwrap_or_else(|| folder.replace('_', ":"))
    }

    pub fn saved_board(&self, file: &Saved) -> String {
        file.details
            .board
            .clone()
            .unwrap_or_else(|| self.folder_label(&file.folder))
    }

    pub fn replays(&self) -> impl Iterator<Item = &Entity<Replay>> {
        self.replays.iter().map(|(_, replay)| replay)
    }

    pub fn replay(&self, id: ReplayId) -> Option<&Entity<Replay>> {
        self.replays
            .iter()
            .find(|(known, _)| *known == id)
            .map(|(_, replay)| replay)
    }

    pub fn replay_of(&self, path: &Path, cx: &gpui::App) -> Option<ReplayId> {
        self.replays
            .iter()
            .find(|(_, replay)| replay.read(cx).path == path)
            .map(|(id, _)| *id)
    }

    pub fn pick_recording(cx: &mut Context<Store>) -> Task<gpui::Result<Option<ReplayId>>> {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let Some(path) = picked.await??.and_then(|paths| paths.into_iter().next()) else {
                return Ok(None);
            };
            this.update(cx, |store, cx| Some(store.open_recording(path, cx)))
        })
    }

    pub fn open_recording(&mut self, path: PathBuf, cx: &mut Context<Store>) -> ReplayId {
        if let Some((id, _)) = self
            .replays
            .iter()
            .find(|(_, replay)| replay.read(cx).path == path)
        {
            return *id;
        }
        self.next_replay += 1;
        let id = ReplayId(self.next_replay);
        let details = recording::read_details(&path);
        let sessions = espx_core::paths::sessions();
        let managed = path.starts_with(&sessions);
        let replay = cx.new(|cx| Replay::new(id, path, details, managed, cx));
        self.replays.push((id, replay));
        cx.notify();
        id
    }

    pub fn close_replay(&mut self, id: ReplayId, cx: &mut Context<Store>) {
        self.replays.retain(|(known, _)| *known != id);
        cx.notify();
    }
}
