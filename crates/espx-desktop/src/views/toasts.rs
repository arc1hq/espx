use super::{
    CheckForUpdates, ConfirmErase, Navigate, OpenMonitor, Page, ReadBoardFlash, ReadBoardInfo,
    ResetBoard, RestartToUpdate, RunAgain, ShowRecording,
};
use crate::connections::{Outcome, Work};
use crate::live::{Asker, Need};
use crate::session::Mode;
use crate::store::{BoardTask, Report};
use espx_core::clients::Client;
use espx_core::recover::HumanAction;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{Expiry, IconName, Toast, ToastAction, ToastId, ToastManager};
use gpui::Entity;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Toasts {
    pub manager: Entity<ToastManager>,
    boards: HashMap<String, ToastId>,
    tasks: HashMap<String, ToastId>,
    clients: HashMap<Client, ToastId>,
    needs: Vec<(Need, ToastId)>,
    update: Option<ToastId>,
}

fn reported(report: &Report) -> Toast {
    let severity = if report.failed {
        Severity::Error
    } else {
        Severity::Success
    };
    let toast = Toast::new(report.title.clone()).severity(severity);
    match &report.detail {
        Some(detail) => toast.description(detail.clone()),
        None => toast,
    }
}

fn retry(task: BoardTask, board: String) -> ToastAction {
    match task {
        BoardTask::Reset => ToastAction::new("Retry", ResetBoard { board }),
        BoardTask::Erase => ToastAction::new("Retry", ConfirmErase { board }),
        BoardTask::Info => ToastAction::new("Retry", ReadBoardInfo { board }),
        BoardTask::Flash => ToastAction::new("Retry", ReadBoardFlash { board }),
    }
}

fn show_agents() -> Navigate {
    Navigate { page: Page::Agents }
}

fn need_description(need: &Need) -> String {
    let what = match need.action {
        HumanAction::DownloadMode => "Hold BOOT, tap RESET, then let go of BOOT.",
        HumanAction::Replug => "Plug the board in again with a data cable.",
    };
    match &need.asker {
        Asker::Run(_) => what.to_string(),
        Asker::Agent(client) => format!("{what} Then ask {client} to flash again."),
    }
}

impl Toasts {
    pub fn new(window: &mut Window, cx: &mut App) -> Toasts {
        Toasts {
            manager: cx.new(|cx| ToastManager::new(window, cx)),
            boards: HashMap::new(),
            tasks: HashMap::new(),
            clients: HashMap::new(),
            needs: Vec::new(),
            update: None,
        }
    }

    fn show(&self, slot: Option<ToastId>, toast: Toast, cx: &mut App) -> ToastId {
        self.manager.update(cx, |manager, cx| {
            match slot.filter(|id| manager.contains(*id)) {
                Some(id) => {
                    manager.update(id, toast, cx);
                    id
                }
                None => manager.add(toast, cx),
            }
        })
    }

    pub fn board_attached(&mut self, board: &str, label: &str, warned: bool, cx: &mut App) {
        let toast = Toast::new(format!("{label} plugged in"))
            .icon(IconName::Usb)
            .when(warned, |toast| {
                toast
                    .description("Flashing won't work until its USB driver is sorted out. Open the board to see how.")
                    .severity(Severity::Warning)
            })
            .action(ToastAction::new(
                "Open board",
                Navigate {
                    page: Page::Board(Some(board.to_string())),
                },
            ))
            .action(ToastAction::new(
                "Open monitor",
                OpenMonitor {
                    board: board.to_string(),
                },
            ))
            .expiry(Expiry::Timed);
        let key = board.to_ascii_lowercase();
        let id = self.show(self.boards.get(&key).copied(), toast, cx);
        self.boards.insert(key, id);
    }

    pub fn board_detached(&mut self, board: &str, label: &str, cx: &mut App) {
        let toast = Toast::new(format!("{label} unplugged")).icon(IconName::Usb);
        let key = board.to_ascii_lowercase();
        let id = self.show(self.boards.get(&key).copied(), toast, cx);
        self.boards.insert(key, id);
    }

    pub fn board_task_started(&mut self, board: &str, title: &str, cx: &mut App) {
        let key = board.to_ascii_lowercase();
        let slot = self.tasks.get(&key).copied();
        let id = self.show(slot, Toast::new(title.to_string()).loading(), cx);
        self.tasks.insert(key, id);
    }

    pub fn board_task_done(&mut self, board: &str, task: BoardTask, report: &Report, cx: &mut App) {
        let toast = reported(report);
        let toast = if report.failed {
            toast.action(retry(task, board.to_string()))
        } else {
            toast
        };
        let slot = self.tasks.remove(&board.to_ascii_lowercase());
        self.show(slot, toast, cx);
    }

    pub fn recording_saved(&mut self, label: &str, path: &Path, quiet: bool, cx: &mut App) {
        let description = if quiet {
            "Every run is recorded, as Settings asks. It is with the others on the Recordings page."
        } else {
            "It is with the others on the Recordings page."
        };
        let toast = Toast::new(format!("Saved the recording of {label}"))
            .severity(Severity::Success)
            .description(description)
            .action(ToastAction::new(
                "Open",
                ShowRecording {
                    path: path.to_path_buf(),
                },
            ))
            .action(ToastAction::new(
                "All recordings",
                Navigate {
                    page: Page::Recordings,
                },
            ))
            .expiry(Expiry::Timed);
        self.show(None, toast, cx);
    }

    pub fn recording_empty(&mut self, label: &str, cx: &mut App) {
        let toast = Toast::new("Nothing was recorded")
            .severity(Severity::Info)
            .description(format!(
                "{label} printed nothing while it was recording, so no file was kept."
            ));
        self.show(None, toast, cx);
    }

    pub fn recording_deleted(&mut self, title: &str, cx: &mut App) {
        let toast = Toast::new(format!("Deleted {title}"))
            .severity(Severity::Info)
            .expiry(Expiry::Timed);
        self.show(None, toast, cx);
    }

    pub fn recordings_pruned(&mut self, count: usize, cx: &mut App) {
        let toast = Toast::new(if count == 1 {
            "Deleted an old recording".to_string()
        } else {
            format!("Deleted {count} old recordings")
        })
        .severity(Severity::Info)
        .description(
            "They were past the age or space Settings keeps. Recordings you name are always kept.",
        )
        .action(ToastAction::new(
            "All recordings",
            Navigate {
                page: Page::Recordings,
            },
        ))
        .expiry(Expiry::Timed);
        self.show(None, toast, cx);
    }

    pub fn recording_failed(&mut self, report: &Report, cx: &mut App) {
        self.show(None, reported(report), cx);
    }

    pub fn policy_changed(&mut self, report: &Report, cx: &mut App) {
        let toast = reported(report);
        let toast = if report.failed {
            toast.action(ToastAction::new("Show details", show_agents()))
        } else {
            toast
        };
        self.show(None, toast, cx);
    }

    pub fn needs_you(&mut self, need: &Need, title: String, mode: Mode, cx: &mut App) {
        let mut toast = Toast::new(title)
            .severity(Severity::Warning)
            .description(need_description(need));
        if let Some(board) = &need.board {
            toast = toast.action(ToastAction::new(
                "Show board",
                Navigate {
                    page: Page::Board(Some(board.clone())),
                },
            ));
        }
        if let Asker::Run(project) = need.asker {
            toast = toast.action(ToastAction::new(
                format!("{} again", mode.verb()),
                RunAgain { project, mode },
            ));
        }
        let slot = self
            .needs
            .iter()
            .find(|(known, _)| known == need)
            .map(|(_, id)| *id);
        let id = self.show(slot, toast, cx);
        if slot != Some(id) {
            self.needs.push((need.clone(), id));
        }
    }

    pub fn resolve_needs(&mut self, current: &[Need], cx: &mut App) {
        let (kept, resolved): (Vec<_>, Vec<_>) = std::mem::take(&mut self.needs)
            .into_iter()
            .partition(|(need, _)| current.contains(need));
        self.needs = kept;
        if resolved.is_empty() {
            return;
        }
        self.manager.update(cx, |manager, cx| {
            for (_, id) in resolved {
                manager.close(id, cx);
            }
        });
    }

    pub fn connection_started(&mut self, client: Client, work: Work, cx: &mut App) {
        let title = match work {
            Work::Connecting => format!("Connecting {}…", client.label()),
            Work::Disconnecting => format!("Disconnecting {}…", client.label()),
        };
        let slot = self.clients.get(&client).copied();
        let id = self.show(slot, Toast::new(title).loading(), cx);
        self.clients.insert(client, id);
    }

    pub fn connection_finished(&mut self, outcome: &Outcome, cx: &mut App) {
        let toast = Toast::new(outcome.title.clone());
        let toast = match &outcome.detail {
            Some(detail) => toast.description(detail.clone()),
            None => toast,
        };
        let toast = match (outcome.failed, outcome.work) {
            (true, Work::Connecting | Work::Disconnecting) => toast
                .severity(Severity::Error)
                .action(ToastAction::new("Show details", show_agents())),
            (false, Work::Connecting) => toast
                .severity(Severity::Success)
                .action(ToastAction::new("Open AI agents page", show_agents()))
                .expiry(Expiry::Timed),
            (false, Work::Disconnecting) => toast.severity(Severity::Success),
        };
        let slot = self.clients.remove(&outcome.client);
        self.show(slot, toast, cx);
    }

    pub fn update_checking(&mut self, cx: &mut App) {
        let toast = Toast::new("Checking for updates…").loading();
        self.update = Some(self.show(self.update, toast, cx));
    }

    pub fn up_to_date(&mut self, version: &str, cx: &mut App) {
        let toast = Toast::new("espx is up to date")
            .severity(Severity::Success)
            .description(format!("This is espx {version}, the newest release."))
            .expiry(Expiry::Timed);
        self.update = Some(self.show(self.update, toast, cx));
    }

    pub fn update_ready(&mut self, version: &str, cx: &mut App) {
        let toast = Toast::new(format!("espx {version} is ready"))
            .severity(Severity::Success)
            .icon(IconName::ArrowDown)
            .description("Restart espx to use it. Runs and board monitors stop when it quits.")
            .action(ToastAction::new("Restart to update", RestartToUpdate));
        self.update = Some(self.show(self.update, toast, cx));
    }

    pub fn update_failed(&mut self, message: &str, retry: bool, cx: &mut App) {
        let toast = Toast::new("Could not update espx")
            .severity(Severity::Error)
            .description(message.to_string())
            .when(retry, |toast| {
                toast.action(ToastAction::new("Try again", CheckForUpdates))
            });
        self.update = Some(self.show(self.update, toast, cx));
    }

    pub fn cli_linked(&mut self, linked: &Result<PathBuf, String>, cx: &mut App) {
        let toast = match linked {
            Ok(link) => Toast::new("Installed the espx command-line tool")
                .severity(Severity::Success)
                .description(format!(
                    "{} now runs the espx inside this app, and updates with it.",
                    crate::live::abbreviate(link)
                )),
            Err(message) => Toast::new("Could not install the command-line tool")
                .severity(Severity::Error)
                .description(message.clone()),
        };
        self.show(None, toast, cx);
    }
}
