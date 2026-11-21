use super::{
    BuildProject, CheckForUpdates, CheckToolchain, CleanProject, ConfirmErase, ConnectClient,
    FlashProject, GoBack, GoForward, InspectMemory, InstallCommandLineTool, InstallProbe,
    InstallToolchain, InstallXtensa, Navigate, NewProject, OpenFolder, OpenMonitor, OpenRecording,
    OpenSettings, Page, Quit, ReadBoardInfo, ResetBoard, RestartToUpdate, RunAndRecord, RunProject,
    SelectTheme, ShowKeyBindings, StartRecording, StopProject, ToggleRecording, ToggleSidebar,
    ToggleTheme, Travel,
};
use crate::live::ProjectId;
use crate::live::Setup;
use crate::session::Phase;
use crate::store::Store;
use crate::updater::Updater;
use espx_core::hub::Since;
use espx_desktop::fuzzy;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{HighlightedLabel, KeyHint, Picker, PickerDelegate};
use gpui::{
    Action, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, MouseButton, Subscription,
};

const WIDTH: f32 = 520.;

pub struct Command {
    label: SharedString,
    action: Box<dyn Action>,
}

impl Command {
    fn new(label: impl Into<SharedString>, action: impl Action) -> Command {
        Command {
            label: label.into(),
            action: Box::new(action),
        }
    }
}

pub fn commands(
    store: &Store,
    page: &Page,
    current: Option<ProjectId>,
    travel: Travel,
    cx: &App,
) -> Vec<Command> {
    let mut commands = Vec::new();
    let phase = |id| store.session(id).map(|session| &session.read(cx).phase);
    if let Some(opened) = current.and_then(|id| store.project(id)) {
        let running = matches!(phase(opened.id), Some(Phase::Running { .. }));
        let name = &opened.project.name;
        commands.push(Command::new(
            if running {
                format!("Run {name} again")
            } else {
                format!("Run {name}")
            },
            RunProject,
        ));
        commands.push(Command::new(format!("Run and record {name}"), RunAndRecord));
        commands.push(Command::new(format!("Build {name}"), BuildProject));
        commands.push(Command::new(format!("Flash {name}"), FlashProject));
        if !store.busy(opened.id, cx) {
            commands.push(Command::new(format!("Clean {name}"), CleanProject));
        }
    }
    let stoppable = current
        .or_else(|| store.running(cx))
        .filter(|id| phase(*id).is_some_and(Phase::busy))
        .and_then(|id| store.project(id));
    if let Some(opened) = stoppable {
        commands.push(Command::new(
            format!("Stop {}", opened.project.name),
            StopProject,
        ));
    }
    if travel.back {
        commands.push(Command::new("Go back", GoBack));
    }
    if travel.forward {
        commands.push(Command::new("Go forward", GoForward));
    }
    commands.push(Command::new("New project…", NewProject));
    commands.push(Command::new("Open folder…", OpenFolder));
    commands.push(Command::new("Open recording…", OpenRecording));
    for (label, target) in [
        ("Go to Home", Page::Home),
        ("Go to Toolchain", Page::Toolchain),
        ("Go to AI agents", Page::Agents),
        ("Go to Recordings", Page::Recordings),
        ("Go to Memory", Page::Memory),
    ] {
        if *page != target {
            commands.push(Command::new(label, Navigate { page: target }));
        }
    }
    for opened in &store.projects {
        if current != Some(opened.id) {
            commands.push(Command::new(
                format!("Open project {}", opened.project.name),
                Navigate {
                    page: Page::Project(opened.id),
                },
            ));
        }
    }
    for opened in &store.projects {
        commands.push(Command::new(
            format!("Inspect memory of {}", opened.project.name),
            InspectMemory {
                project: Some(opened.id),
                board: None,
            },
        ));
    }
    board_commands(store, page, &mut commands, cx);
    commands.extend(connect_commands(store, cx));
    commands.push(Command::new("Open settings", OpenSettings));
    commands.push(Command::new("Toggle sidebar", ToggleSidebar));
    commands.push(Command::new("Toggle dark mode", ToggleTheme));
    commands.push(Command::new("Select theme…", SelectTheme));
    match (&store.setup, &store.toolchain) {
        (Setup::Idle | Setup::Failed(_), Some(toolchain)) => {
            commands.push(Command::new("Check toolchain again", CheckToolchain));
            if !toolchain.ready() {
                commands.push(Command::new("Install toolchain", InstallToolchain));
            } else if !toolchain.outdated().is_empty() {
                commands.push(Command::new("Update toolchain", InstallToolchain));
            }
            if toolchain.has_rustup() && toolchain.xtensa_missing() {
                commands.push(Command::new("Install Xtensa toolchain", InstallXtensa));
            }
            if toolchain.has_rustup() && toolchain.probe_missing() {
                commands.push(Command::new("Install probe-rs", InstallProbe));
            }
        }
        (Setup::Running(_), _) | (Setup::Idle | Setup::Failed(_), None) => {}
    }
    commands.extend(updater_commands(cx));
    commands.push(Command::new("Show key bindings", ShowKeyBindings));
    commands.push(Command::new("Quit espx", Quit));
    commands
}

fn updater_commands(cx: &App) -> Vec<Command> {
    let Some(updater) = Updater::global(cx) else {
        return Vec::new();
    };
    let updater = updater.read(cx);
    let mut commands = Vec::new();
    if let Some(version) = updater.status.ready() {
        commands.push(Command::new(
            format!("Restart to update to espx {version}"),
            RestartToUpdate,
        ));
    } else if updater.status.can_check() {
        commands.push(Command::new("Check for updates", CheckForUpdates));
    }
    if updater.cli.offered() {
        commands.push(Command::new(
            "Install command line tool",
            InstallCommandLineTool,
        ));
    }
    commands
}

fn connect_commands(store: &Store, cx: &App) -> Vec<Command> {
    store
        .connections
        .read(cx)
        .connectable()
        .map(|connection| {
            let client = connection.client();
            Command::new(
                format!("Connect {}", client.label()),
                ConnectClient { client },
            )
        })
        .collect()
}

fn board_commands(store: &Store, page: &Page, commands: &mut Vec<Command>, cx: &App) {
    for board in &store.live.boards {
        let target = Page::Board(Some(board.id.clone()));
        if *page != target {
            commands.push(Command::new(
                format!("Go to board {}", board.label()),
                Navigate { page: target },
            ));
        }
    }
    for board in &store.live.boards {
        let recording = store.recording(&board.id).is_some();
        if recording {
            commands.push(Command::new(
                format!("Stop recording {}", board.label()),
                ToggleRecording {
                    board: board.id.clone(),
                },
            ));
        } else if store.streaming(&board.id, cx) {
            commands.push(Command::new(
                format!("Record {}", board.label()),
                ToggleRecording {
                    board: board.id.clone(),
                },
            ));
            commands.push(Command::new(
                format!("Record {} from the last boot", board.label()),
                StartRecording {
                    board: board.id.clone(),
                    since: Since::Boot,
                },
            ));
        }
    }
    for board in &store.live.boards {
        commands.push(Command::new(
            format!("Open monitor on {}", board.label()),
            OpenMonitor {
                board: board.id.clone(),
            },
        ));
    }
    for board in &store.live.boards {
        if !store.board_tasks.contains_key(&board.id) {
            let label = board.label();
            commands.push(Command::new(
                format!("Reset {label}"),
                ResetBoard {
                    board: board.id.clone(),
                },
            ));
            commands.push(Command::new(
                format!("Erase flash on {label}…"),
                ConfirmErase {
                    board: board.id.clone(),
                },
            ));
            commands.push(Command::new(
                format!("Read board info from {label}"),
                ReadBoardInfo {
                    board: board.id.clone(),
                },
            ));
        }
    }
}

pub struct CommandPalette {
    picker: Entity<Picker<CommandPaletteDelegate>>,
    _picker_dismissed: Subscription,
}

impl EventEmitter<DismissEvent> for CommandPalette {}

impl Focusable for CommandPalette {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.focus_handle(cx)
    }
}

impl CommandPalette {
    pub fn new(
        commands: Vec<Command>,
        previous_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<CommandPalette>,
    ) -> CommandPalette {
        let delegate = CommandPaletteDelegate {
            commands,
            matches: Vec::new(),
            selected: 0,
            previous_focus,
        };
        let picker = cx.new(|cx| Picker::new(delegate, window, cx));
        let dismissed = cx.subscribe(&picker, |_, _, _: &DismissEvent, cx| {
            cx.emit(DismissEvent);
        });
        CommandPalette {
            picker,
            _picker_dismissed: dismissed,
        }
    }
}

impl Render for CommandPalette {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<CommandPalette>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        v_flex()
            .key_context("CommandPalette")
            .w(px(WIDTH))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .rounded(px(10.))
            .shadow(theme.elevated_shadow())
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.picker.clone())
    }
}

pub struct CommandPaletteDelegate {
    commands: Vec<Command>,
    matches: Vec<fuzzy::Match>,
    selected: usize,
    previous_focus: FocusHandle,
}

impl CommandPaletteDelegate {
    fn command(&self, index: usize) -> Option<(&Command, &fuzzy::Match)> {
        let found = self.matches.get(index)?;
        Some((self.commands.get(found.candidate)?, found))
    }
}

impl PickerDelegate for CommandPaletteDelegate {
    type ListItem = Div;

    fn placeholder(&self) -> SharedString {
        "Search commands".into()
    }

    fn no_matches(&self) -> SharedString {
        "No matching commands".into()
    }

    fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn selected_index(&self) -> usize {
        self.selected
    }

    fn set_selected_index(&mut self, index: usize) {
        self.selected = index;
    }

    fn update_matches(&mut self, query: &str) {
        self.matches = fuzzy::rank(
            query,
            self.commands.iter().map(|command| command.label.as_ref()),
        );
        self.selected = 0;
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        let Some((command, _)) = self.command(self.selected) else {
            return;
        };
        let action = command.action.boxed_clone();
        self.previous_focus.focus(window, cx);
        cx.emit(DismissEvent);
        window.dispatch_action(action, cx);
    }

    fn render_match(
        &self,
        index: usize,
        _selected: bool,
        window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Option<Div> {
        let (command, found) = self.command(index)?;
        Some(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(Spacing::Large.px())
                .child(
                    HighlightedLabel::new(command.label.clone(), found.positions.clone())
                        .grow()
                        .truncate(),
                )
                .children(KeyHint::for_action_in(
                    command.action.as_ref(),
                    &self.previous_focus,
                    window,
                )),
        )
    }
}
