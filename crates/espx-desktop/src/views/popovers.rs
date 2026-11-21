use super::{
    agents, dispatch, navigate, on_store, CheckToolchain, ConfirmErase, ConnectClient, Page,
    ToggleRecording,
};
use crate::connections::Work;
use crate::live::{self, Setup};
use crate::store::{BoardTask, Store};
use espx_core::audit::Outcome;
use espx_core::doctor::Status;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, Icon, IconName, IconSize, Indicator, Label, LabelSize,
    Popover, Tag,
};
use gpui::Entity;

fn value(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .mono()
        .size(LabelSize::XSmall)
        .color(Color::Muted)
}

pub fn toolchain(store: &Store, handle: &Entity<Store>) -> Popover {
    let description = match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => format!("Installing in the background: {step}."),
        (Setup::Failed(error), _) => format!("Setup failed: {error}"),
        (Setup::Idle, None) if store.checking_toolchain() => {
            "Checking what is installed…".to_string()
        }
        (Setup::Idle, None) => "Not checked yet. Check to see what is installed.".to_string(),
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => {
            "Everything espx needs is installed in ~/.espx.".to_string()
        }
        (Setup::Idle, Some(toolchain)) => {
            format!("{} tools are missing.", toolchain.missing().len())
        }
    };
    let rows = store
        .toolchain
        .iter()
        .flat_map(|toolchain| toolchain.checks.iter().filter(|check| !check.optional))
        .map(|check| {
            let state = match &check.status {
                Status::Ok(version) => h_flex()
                    .gap(px(6.))
                    .child(value(
                        version.split(" (").next().unwrap_or(version).to_string(),
                    ))
                    .child(
                        Icon::new(IconName::CircleCheck)
                            .size(IconSize::XSmall)
                            .color(Color::Success),
                    )
                    .into_any_element(),
                Status::Outdated { latest, .. } => {
                    Tag::new(format!("{latest} available"), Severity::Warning).into_any_element()
                }
                Status::Missing => Tag::new("missing", Severity::Error).into_any_element(),
            };
            (check.name.clone(), state)
        })
        .collect::<Vec<_>>();
    rows.into_iter()
        .fold(
            Popover::new("Toolchain").description(description),
            |popover, (name, state)| popover.row(name, state),
        )
        .footer(
            Button::new("popover-check", "Check again")
                .size(ButtonSize::Compact)
                .on_click(dispatch(CheckToolchain)),
        )
        .footer(div().flex_1())
        .footer(
            Button::new("popover-toolchain", "Details")
                .size(ButtonSize::Compact)
                .on_click(navigate(Page::Toolchain)),
        )
        .footer(
            div().when(
                store
                    .toolchain
                    .as_ref()
                    .is_some_and(|toolchain| !toolchain.ready()),
                |slot| {
                    let installing = matches!(store.setup, Setup::Running(_));
                    slot.child(
                        Button::new(
                            "popover-install",
                            if installing {
                                "Installing…"
                            } else {
                                "Install"
                            },
                        )
                        .style(ButtonStyle::Filled)
                        .size(ButtonSize::Compact)
                        .busy(installing)
                        .on_click(on_store(handle, Store::install)),
                    )
                },
            ),
        )
}

pub fn board(store: &Store) -> Popover {
    let Some(board) = store.live.boards.first() else {
        return Popover::new("No board plugged in")
            .leading(
                Icon::new(IconName::Usb)
                    .size(IconSize::Small)
                    .color(Color::Muted),
            )
            .description(
                "Connect an ESP32 dev board with a USB cable. espx notices it within a second.",
            );
    };
    let task = store.board_tasks.get(&board.id).copied();
    let model = board
        .model
        .map_or_else(|| board.interface(), str::to_string);
    let id = board.id.clone();
    Popover::new(board.label())
        .leading(Indicator::dot(Color::Success))
        .description(format!("{model} · connected"))
        .row("Port", value(board.port.path.clone()))
        .row("Board id", value(board.id.clone()))
        .when(store.live.boards.len() > 1, |popover| {
            popover.row(
                "Also attached",
                value(format!("{} more", store.live.boards.len() - 1)),
            )
        })
        .footer(
            Button::new(
                "popover-reset",
                if task == Some(BoardTask::Reset) {
                    "Resetting…"
                } else {
                    "Reset"
                },
            )
            .size(ButtonSize::Compact)
            .icon(IconName::Refresh)
            .busy(task == Some(BoardTask::Reset))
            .disabled(task.is_some())
            .on_click(dispatch(super::ResetBoard { board: id.clone() })),
        )
        .footer(
            Button::new(
                "popover-erase",
                if task == Some(BoardTask::Erase) {
                    "Erasing…"
                } else {
                    "Erase…"
                },
            )
            .size(ButtonSize::Compact)
            .color(Color::Error)
            .busy(task == Some(BoardTask::Erase))
            .disabled(task.is_some())
            .on_click(dispatch(ConfirmErase { board: id.clone() })),
        )
        .footer(div().flex_1())
        .footer(
            Button::new("popover-board", "Details")
                .size(ButtonSize::Compact)
                .on_click(navigate(Page::Board(Some(id)))),
        )
}

pub fn agents(store: &Store, cx: &App) -> Popover {
    let connections = store.connections.read(cx);
    let clients = connections
        .clients
        .iter()
        .enumerate()
        .fold(
            Popover::new("AI agents").description(
                "Optional. Lets your coding agent build, flash and read logs, only on boards you allow.",
            ),
            |popover, (index, connection)| {
                let client = connection.client();
                let connecting = connections.work(client) == Some(Work::Connecting);
                let state = if connections.can_connect(connection) || connecting {
                    Button::new(
                        ("popover-connect", index),
                        if connecting { "Connecting…" } else { "Connect" },
                    )
                    .size(ButtonSize::Compact)
                    .busy(connecting)
                    .on_click(dispatch(ConnectClient { client }))
                    .into_any_element()
                } else {
                    agents::connection_tag(connection, connections).into_any_element()
                };
                popover.row(client.label(), state)
            },
        );
    let recent: Vec<_> = store.live.activity.iter().rev().take(4).collect();
    recent
        .into_iter()
        .fold(clients, |popover, entry| {
            let (label, severity) = match &entry.outcome {
                Outcome::Ok => ("ok", Severity::Success),
                Outcome::Denied(_) => ("denied", Severity::Error),
                Outcome::Failed(_) => ("failed", Severity::Warning),
            };
            popover.child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(
                                Label::new(format!("{} · {}", entry.client, entry.tool))
                                    .size(LabelSize::Small)
                                    .truncate(),
                            )
                            .child(
                                Label::new(live::ago(entry.ts, store.now))
                                    .mono()
                                    .size(LabelSize::XSmall)
                                    .color(Color::Placeholder),
                            ),
                    )
                    .child(Tag::new(label, severity)),
            )
        })
        .footer(div().flex_1())
        .footer(
            Button::new("popover-agents", "Permissions and activity")
                .size(ButtonSize::Compact)
                .on_click(navigate(Page::Agents)),
        )
}

pub fn recordings(store: &Store, handle: &Entity<Store>) -> Popover {
    let now = store.recordings_now();
    let title = match now.len() {
        1 => "Recording".to_string(),
        count => format!("Recording {count} boards"),
    };
    let popover = Popover::new(title)
        .leading(Indicator::dot(Color::Error).pulsing())
        .description(
            "Everything the board prints goes into a file until you stop, or until its run or monitor ends.",
        );
    let several = now.len() > 1;
    now.into_iter()
        .enumerate()
        .fold(popover, |popover, (index, recording)| {
            let changing = store.recording_changing(&recording.board);
            let elapsed = live::uptime(store.now.saturating_sub(recording.since));
            popover.child(
                h_flex()
                    .gap(px(10.))
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .child(
                                Label::new(store.board_label(Some(&recording.board)))
                                    .size(LabelSize::Small)
                                    .truncate(),
                            )
                            .child(value(format!(
                                "{elapsed} · {}",
                                espx_desktop::ui::bytes_text(recording.bytes)
                            ))),
                    )
                    .child(
                        Button::new(("popover-stop-recording", index), "Stop")
                            .size(ButtonSize::Compact)
                            .icon(IconName::Stop)
                            .color(Color::Error)
                            .busy(changing)
                            .on_click(dispatch(ToggleRecording {
                                board: recording.board.clone(),
                            })),
                    ),
            )
        })
        .when(several, |popover| {
            popover.footer(
                Button::new("popover-stop-all", "Stop all")
                    .size(ButtonSize::Compact)
                    .on_click(on_store(handle, Store::stop_all_recordings)),
            )
        })
        .footer(div().flex_1())
        .footer(
            Button::new("popover-recordings", "All recordings")
                .size(ButtonSize::Compact)
                .on_click(navigate(Page::Recordings)),
        )
}
