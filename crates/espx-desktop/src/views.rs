mod agents;
mod board;
mod command_palette;
mod home;
mod memory;
mod new_project;
mod output;
mod plot;
mod popovers;
mod project;
mod recording;
mod recordings;
mod sidebar;
mod status_bar;
mod theme_selector;
mod toasts;
mod toolchain;

use crate::connections::{Connections, ConnectionsEvent};
use crate::history::History;
use crate::live::{Allow, Asker, Need, ProjectId};
use crate::replay::ReplayId;
use crate::session::{Mode, RunSession};
use crate::store::{Store, StoreEvent};
use crate::updater::{Updater, UpdaterEvent};
use crate::wording;
use command_palette::CommandPalette;
use espx_core::clients::Client;
use espx_core::config::{self, Action as AgentAction};
use espx_core::hub::Since;
use espx_core::recover::HumanAction;
use espx_desktop::settings::{self, SettingsStore, SidebarPosition, DEFAULT_SIDEBAR_WIDTH};
use espx_desktop::theme::{self, UI_FONT};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    drag_area, Banner, Button, ButtonLike, ButtonSize, ButtonStyle, FocusToasts, Icon, IconButton,
    IconName, IconSize, KeyHint, Label, LabelSize, MenuBar, MenuEntry, Modal, OpenMenu,
    SplitButton, TitleBar, DRAWN_TITLE_BAR,
};
use gpui::{
    actions, deferred, Action, DismissEvent, DragMoveEvent, Entity, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Subscription,
};
use new_project::NewProjectDialog;
use std::collections::HashMap;
use std::path::PathBuf;
use toasts::Toasts;

pub use board::bind_keys as bind_board_keys;
pub use recording::bind_keys as bind_recording_keys;
pub use theme_selector::SelectTheme;

const RESIZE_HANDLE: Pixels = px(6.);
const CONTENT_MIN_WIDTH: Pixels = px(400.);
const SEARCH_LABEL_WIDTH: Pixels = px(900.);
const STATUS_BAR_HEIGHT: Pixels = px(28.);

#[derive(Clone)]
struct DraggedSidebar;

impl Render for DraggedSidebar {
    fn render(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<DraggedSidebar>,
    ) -> impl IntoElement {
        gpui::Empty
    }
}

fn crumb_inset(sidebar_left: bool) -> Pixels {
    if DRAWN_TITLE_BAR {
        Spacing::Medium.px()
    } else if sidebar_left {
        espx_desktop::ui::Page::MARGIN.px()
    } else {
        px(80.)
    }
}

fn menu_bar(cx: &mut Context<Workspace>) -> Option<Entity<MenuBar>> {
    let menus = cx.get_menus().filter(|_| DRAWN_TITLE_BAR)?;
    Some(cx.new(|cx| MenuBar::new(menus, cx)))
}

fn zoom_on_double_click(event: &MouseUpEvent, window: &mut Window, _: &mut App) {
    if event.click_count == 2 {
        window.titlebar_double_click();
    }
}

fn sidebar_width_at(pointer: Pixels, window: &Window, cx: &App) -> u16 {
    let viewport = window.viewport_size().width;
    let reach = match cx.settings().layout.sidebar {
        SidebarPosition::Left => pointer,
        SidebarPosition::Right => viewport - pointer,
    };
    settings::sidebar_width_for(reach, viewport - CONTENT_MIN_WIDTH)
}

actions!(
    espx,
    [
        Quit,
        ToggleSidebar,
        ToggleTheme,
        ToggleCommandPalette,
        OpenSettings,
        ShowKeyBindings,
        OpenFolder,
        OpenRecording,
        NewProject,
        CheckToolchain,
        InstallToolchain,
        InstallXtensa,
        InstallProbe,
        RunProject,
        BuildProject,
        FlashProject,
        CleanProject,
        StopProject,
        RunAndRecord,
        ToggleRecord,
        ShowRecordingSettings,
        GoBack,
        GoForward,
        Dismiss,
        CheckForUpdates,
        RestartToUpdate,
        InstallCommandLineTool
    ]
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Toolchain,
    Board(Option<String>),
    Agents,
    Project(ProjectId),
    Recordings,
    Recording(ReplayId),
    Memory,
}

impl Page {
    pub fn project(&self) -> Option<ProjectId> {
        match self {
            Page::Project(id) => Some(*id),
            Page::Home
            | Page::Toolchain
            | Page::Board(_)
            | Page::Agents
            | Page::Recordings
            | Page::Recording(_)
            | Page::Memory => None,
        }
    }

    fn exists(&self, store: &Store) -> bool {
        match self {
            Page::Project(id) => store.project(*id).is_some(),
            Page::Board(Some(id)) => store.live.board(id).is_some(),
            Page::Recording(id) => store.replay(*id).is_some(),
            Page::Home
            | Page::Toolchain
            | Page::Agents
            | Page::Recordings
            | Page::Board(None)
            | Page::Memory => true,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Travel {
    pub back: bool,
    pub forward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverKind {
    Toolchain,
    Board,
    Agents,
    Recording,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct Navigate {
    pub page: Page,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct TogglePopover {
    pub kind: PopoverKind,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ConfirmErase {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ResetBoard {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ReadBoardInfo {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ReadBoardFlash {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct RenameBoard {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ConnectClient {
    pub client: Client,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct DisconnectClient {
    pub client: Client,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct AllowAgent {
    pub allow: Allow,
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct OpenMonitor {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct InspectMemory {
    pub project: Option<ProjectId>,
    pub board: Option<String>,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct RunAgain {
    pub project: ProjectId,
    pub mode: Mode,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ToggleRecording {
    pub board: String,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct StartRecording {
    pub board: String,
    pub since: Since,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct PlayRecording {
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ShowRecording {
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct RenameRecording {
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct ConfirmDeleteRecording {
    pub path: PathBuf,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = espx, no_json)]
pub struct CloseRecording {
    pub replay: ReplayId,
}

pub use new_project::bind_keys as bind_new_project_keys;

pub fn navigate(page: Page) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    dispatch(Navigate { page })
}

pub fn mode_action(mode: Mode) -> Box<dyn Action> {
    match mode {
        Mode::Run => Box::new(RunProject),
        Mode::Build => Box::new(BuildProject),
        Mode::Flash => Box::new(FlashProject),
        Mode::Clean => Box::new(CleanProject),
    }
}

pub fn dispatch(
    action: impl Action + Clone,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)
}

pub fn on_store(
    store: &Entity<Store>,
    update: impl Fn(&mut Store, &mut Context<Store>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| store.update(cx, |store, cx| update(store, cx))
}

enum Dialog {
    Erase { board: String, label: String },
    Allow { allow: Allow, label: String },
    DeleteRecording { path: PathBuf, title: String },
}

struct PaletteLayer {
    palette: gpui::AnyView,
    _dismissed: Subscription,
}

struct NewProjectLayer {
    dialog: Entity<NewProjectDialog>,
    _dismissed: Subscription,
}

pub struct Workspace {
    focus: FocusHandle,
    store: Entity<Store>,
    page: Page,
    history: History<Page>,
    sidebar_open: bool,
    sidebar_resize: Option<u16>,
    popover: Option<PopoverKind>,
    dialog: Option<Dialog>,
    command_palette: Option<PaletteLayer>,
    new_project: Option<NewProjectLayer>,
    toasts: Toasts,
    menu_bar: Option<Entity<MenuBar>>,
    projects: HashMap<ProjectId, Entity<project::ProjectView>>,
    boards: HashMap<String, Entity<board::BoardView>>,
    recordings: HashMap<ReplayId, Entity<recording::RecordingView>>,
    memory: Option<Entity<memory::MemoryView>>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Workspace {
        let store = cx.new(Store::new);
        let connections = store.read(cx).connections.clone();
        let mut subscriptions = vec![
            cx.observe(&store, |workspace, store, cx| {
                let needs = store.read(cx).needs(cx);
                workspace.toasts.resolve_needs(&needs, cx);
                cx.notify();
            }),
            cx.subscribe_in(&store, window, |workspace, _, event, window, cx| {
                if matches!(event, StoreEvent::NeedsYou(_)) {
                    window.request_attention();
                }
                workspace.handle_store_event(event, cx);
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::system_changed(window.appearance(), cx);
            }),
            cx.observe_global::<SettingsStore>(|_, cx| cx.notify()),
            cx.subscribe(&connections, |workspace, _, event, cx| match event {
                ConnectionsEvent::Started { client, work } => {
                    workspace.toasts.connection_started(*client, *work, cx);
                }
                ConnectionsEvent::Finished(outcome) => {
                    workspace.toasts.connection_finished(outcome, cx);
                }
            }),
        ];
        if let Some(updater) = Updater::global(cx) {
            subscriptions.push(cx.observe(&updater, |_, _, cx| cx.notify()));
            subscriptions.push(cx.subscribe(&updater, Workspace::handle_updater_event));
        }
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let toasts = Toasts::new(window, cx);
        Workspace {
            focus,
            store,
            page: Page::Home,
            history: History::default(),
            sidebar_open: true,
            sidebar_resize: None,
            popover: None,
            dialog: None,
            command_palette: None,
            new_project: None,
            toasts,
            menu_bar: menu_bar(cx),
            projects: HashMap::new(),
            boards: HashMap::new(),
            recordings: HashMap::new(),
            memory: None,
            _subscriptions: subscriptions,
        }
    }

    fn title_bar(&self) -> Option<TitleBar> {
        let menus = self.menu_bar.clone()?;
        Some(TitleBar::new().menus(menus))
    }

    fn open_menu(&mut self, menu: &OpenMenu, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(bar) = &self.menu_bar {
            bar.update(cx, |bar, cx| bar.open(menu.index, window, cx));
        }
    }

    fn navigate(&mut self, page: Page, cx: &mut Context<Workspace>) {
        self.popover = None;
        if page == Page::Recordings {
            self.store.update(cx, Store::list_recordings);
        }
        self.leave(&page, cx);
        if page == Page::Memory {
            self.inspect(None, None, cx);
        }
        if self.page != page {
            let left = std::mem::replace(&mut self.page, page);
            self.history.visit(left);
        }
        cx.notify();
    }

    fn travel(&self, cx: &App) -> Travel {
        let store = self.store.read(cx);
        Travel {
            back: self
                .history
                .can_go_back(&self.page, |page| page.exists(store)),
            forward: self
                .history
                .can_go_forward(&self.page, |page| page.exists(store)),
        }
    }

    fn go_back(&mut self, cx: &mut Context<Workspace>) {
        let store = self.store.read(cx);
        if let Some(page) = self.history.back(&self.page, |page| page.exists(store)) {
            self.popover = None;
            self.arrive(page, cx);
        }
    }

    fn go_forward(&mut self, cx: &mut Context<Workspace>) {
        let store = self.store.read(cx);
        if let Some(page) = self.history.forward(&self.page, |page| page.exists(store)) {
            self.popover = None;
            self.arrive(page, cx);
        }
    }

    fn leave(&mut self, next: &Page, cx: &mut Context<Workspace>) {
        if self.page == Page::Memory && *next != Page::Memory {
            self.store.update(cx, |store, _| store.stop_inspecting());
            if let Some(view) = &self.memory {
                view.update(cx, memory::MemoryView::hide);
            }
        }
    }

    fn arrive(&mut self, page: Page, cx: &mut Context<Workspace>) {
        self.leave(&page, cx);
        if page == Page::Memory {
            self.inspect(None, None, cx);
        }
        self.page = page;
        cx.notify();
    }

    fn memory_view(&mut self, cx: &mut Context<Workspace>) -> Entity<memory::MemoryView> {
        let store = self.store.clone();
        self.memory
            .get_or_insert_with(|| cx.new(|cx| memory::MemoryView::new(store, cx)))
            .clone()
    }

    fn inspect(
        &mut self,
        project: Option<ProjectId>,
        board: Option<String>,
        cx: &mut Context<Workspace>,
    ) {
        let view = self.memory_view(cx);
        let tab = match (project, &board) {
            (None, Some(_)) => Some(memory::MemoryTab::Flash),
            (Some(_), None) => Some(memory::MemoryTab::Firmware),
            _ => None,
        };
        view.update(cx, |view, cx| {
            view.aim(project, board, cx);
            if let Some(tab) = tab {
                view.show(tab, cx);
            }
        });
    }

    fn current_project(&self, cx: &App) -> Option<ProjectId> {
        match (&self.page, &self.memory) {
            (Page::Memory, Some(view)) => view.read(cx).project(),
            _ => self.page.project(),
        }
    }

    fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if self.command_palette.is_some() {
            self.close_command_palette(window, cx);
            return;
        }
        let travel = self.travel(cx);
        let current = self.current_project(cx);
        let commands =
            command_palette::commands(self.store.read(cx), &self.page, current, travel, cx);
        let previous_focus = self.focus.clone();
        let palette = cx.new(|cx| CommandPalette::new(commands, previous_focus, window, cx));
        let dismissed = cx.subscribe_in(
            &palette,
            window,
            |workspace, _, _: &DismissEvent, window, cx| {
                workspace.close_command_palette(window, cx);
            },
        );
        palette.focus_handle(cx).focus(window, cx);
        self.popover = None;
        self.command_palette = Some(PaletteLayer {
            palette: palette.into(),
            _dismissed: dismissed,
        });
        cx.notify();
    }

    fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if self.command_palette.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(layer) = &self.new_project {
            layer.dialog.focus_handle(cx).focus(window, cx);
            return;
        }
        self.close_command_palette(window, cx);
        let store = self.store.clone();
        let dialog = cx.new(|cx| NewProjectDialog::new(store, cx));
        let dismissed = cx.subscribe_in(
            &dialog,
            window,
            |workspace, _, _: &DismissEvent, window, cx| {
                workspace.close_new_project(window, cx);
            },
        );
        dialog.focus_handle(cx).focus(window, cx);
        self.popover = None;
        self.dialog = None;
        self.new_project = Some(NewProjectLayer {
            dialog,
            _dismissed: dismissed,
        });
        cx.notify();
    }

    fn close_new_project(&mut self, window: &mut Window, cx: &mut Context<Workspace>) {
        if self.new_project.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn handle_store_event(&mut self, event: &StoreEvent, cx: &mut Context<Workspace>) {
        let notifications = cx.settings().notifications.clone();
        match event {
            StoreEvent::ProjectOpened(id) => self.navigate(Page::Project(*id), cx),
            StoreEvent::ProjectClosed(id) => {
                self.projects.remove(id);
                if let Some(memory) = &self.memory {
                    memory.update(cx, |view, cx| view.forget(*id, cx));
                }
                if self.page == Page::Project(*id) {
                    self.navigate(Page::Home, cx);
                }
            }
            StoreEvent::BoardAttached { board, label } if notifications.board_connections => {
                let warned = self.store.read(cx).live.boards.iter().any(|known| {
                    known.id.eq_ignore_ascii_case(board) && known.driver_warning().is_some()
                });
                self.toasts.board_attached(board, label, warned, cx);
            }
            StoreEvent::BoardDetached { board, label } if notifications.board_connections => {
                self.toasts.board_detached(board, label, cx);
            }
            StoreEvent::BoardTaskStarted { board, title } if notifications.board_actions => {
                self.toasts.board_task_started(board, title, cx);
            }
            StoreEvent::BoardTaskDone {
                board,
                task,
                report,
            } if notifications.board_actions => {
                self.toasts.board_task_done(board, *task, report, cx);
            }
            StoreEvent::PolicyChanged(report) => self.toasts.policy_changed(report, cx),
            StoreEvent::NeedsYou(need) => {
                let store = self.store.read(cx);
                let title = store.need_title(need, cx);
                let mode = store.need_mode(need, cx);
                self.toasts.needs_you(need, title, mode, cx);
            }
            StoreEvent::RecordingSaved { board, path, quiet } => {
                let label = self.store.read(cx).board_label(Some(board));
                self.toasts.recording_saved(&label, path, *quiet, cx);
            }
            StoreEvent::RecordingFailed(report) => self.toasts.recording_failed(report, cx),
            StoreEvent::RecordingEmpty { board, quiet } => {
                if !quiet {
                    let label = self.store.read(cx).board_label(Some(board));
                    self.toasts.recording_empty(&label, cx);
                }
            }
            StoreEvent::RecordingsPruned { count } => {
                self.toasts.recordings_pruned(*count, cx);
            }
            StoreEvent::RecordingDeleted { title } => self.toasts.recording_deleted(title, cx),
            StoreEvent::BoardAttached { .. }
            | StoreEvent::BoardDetached { .. }
            | StoreEvent::BoardTaskStarted { .. }
            | StoreEvent::BoardTaskDone { .. } => {}
        }
    }

    fn handle_updater_event(
        &mut self,
        _: Entity<Updater>,
        event: &UpdaterEvent,
        cx: &mut Context<Workspace>,
    ) {
        match event {
            UpdaterEvent::Checking => self.toasts.update_checking(cx),
            UpdaterEvent::UpToDate { version } => self.toasts.up_to_date(version, cx),
            UpdaterEvent::Ready { version } => self.toasts.update_ready(version, cx),
            UpdaterEvent::Failed { message, retry } => {
                self.toasts.update_failed(message, *retry, cx);
            }
            UpdaterEvent::CliLinked(linked) => {
                self.toasts.cli_linked(linked, cx);
                let connections = self.store.read(cx).connections.clone();
                connections.update(cx, Connections::refresh);
            }
        }
    }

    fn project_view(
        &mut self,
        id: ProjectId,
        cx: &mut Context<Workspace>,
    ) -> Entity<project::ProjectView> {
        let store = self.store.clone();
        self.projects
            .entry(id)
            .or_insert_with(|| cx.new(|cx| project::ProjectView::new(store, id, cx)))
            .clone()
    }

    fn board_view(&mut self, id: String, cx: &mut Context<Workspace>) -> Entity<board::BoardView> {
        let store = self.store.clone();
        self.boards
            .entry(id.to_ascii_lowercase())
            .or_insert_with(|| cx.new(|cx| board::BoardView::new(store, id, cx)))
            .clone()
    }

    fn recording_view(
        &mut self,
        id: ReplayId,
        cx: &mut Context<Workspace>,
    ) -> Entity<recording::RecordingView> {
        let store = self.store.clone();
        self.recordings
            .entry(id)
            .or_insert_with(|| cx.new(|cx| recording::RecordingView::new(store, id, cx)))
            .clone()
    }

    fn start_current(&mut self, mode: Mode, cx: &mut Context<Workspace>) {
        if let Some(id) = self.current_project(cx) {
            self.store.update(cx, |store, cx| store.start(id, mode, cx));
        }
    }

    fn stop_current(&mut self, cx: &mut Context<Workspace>) {
        let id = self
            .current_project(cx)
            .or_else(|| self.store.read(cx).running(cx));
        if let Some(id) = id {
            self.store.update(cx, |store, cx| store.stop(id, cx));
        }
    }

    fn crumb(&self, cx: &App) -> Vec<AnyElement> {
        let store = self.store.read(cx);
        let current = |text: SharedString| {
            Label::new(text)
                .weight(FontWeight::MEDIUM)
                .truncate()
                .into_any_element()
        };
        let parent = |text: &'static str| {
            Label::new(text)
                .color(Color::Placeholder)
                .into_any_element()
        };
        let slash = || Label::new("/").color(Color::Disabled).into_any_element();
        match &self.page {
            Page::Home => vec![current("Home".into())],
            Page::Toolchain => vec![current("Toolchain".into())],
            Page::Agents => vec![current("AI agents".into())],
            Page::Recordings => vec![current("Recordings".into())],
            Page::Memory => match self
                .memory
                .as_ref()
                .and_then(|view| view.read(cx).title(cx))
            {
                Some(title) => vec![parent("Memory"), slash(), current(title.into())],
                None => vec![current("Memory".into())],
            },
            Page::Board(id) => {
                let label = id
                    .as_deref()
                    .and_then(|id| store.live.board(id))
                    .or_else(|| store.live.boards.first())
                    .map_or_else(|| "None".to_string(), crate::live::Board::label);
                vec![parent("Board"), slash(), current(label.into())]
            }
            Page::Project(id) => match store.project(*id) {
                Some(opened) => vec![
                    parent("Projects"),
                    slash(),
                    current(opened.project.name.clone().into()),
                    div()
                        .ml(px(4.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(format!(
                                "{} · {}",
                                opened.project.dir.display(),
                                opened.chip()
                            ))
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Placeholder)
                            .truncate(),
                        )
                        .into_any_element(),
                ],
                None => vec![current("Projects".into())],
            },
            Page::Recording(id) => {
                let now = crate::live::Now::system();
                let title = store
                    .replay(*id)
                    .map_or_else(|| "Gone".to_string(), |replay| replay.read(cx).title(&now));
                vec![parent("Recordings"), slash(), current(title.into())]
            }
        }
    }

    fn travel_buttons(&self, cx: &App) -> AnyElement {
        let travel = self.travel(cx);
        h_flex()
            .flex_none()
            .gap(px(2.))
            .child(
                IconButton::new("go-back", IconName::ChevronLeft)
                    .disabled(!travel.back)
                    .on_click(dispatch(GoBack)),
            )
            .child(
                IconButton::new("go-forward", IconName::ChevronRight)
                    .disabled(!travel.forward)
                    .on_click(dispatch(GoForward)),
            )
            .into_any_element()
    }

    fn search_field(&self, window: &Window) -> AnyElement {
        let labelled = window.viewport_size().width >= SEARCH_LABEL_WIDTH;
        ButtonLike::new("search")
            .style(ButtonStyle::Outlined)
            .size(ButtonSize::Default)
            .child(
                Icon::new(IconName::Search)
                    .size(IconSize::Small)
                    .color(Color::Placeholder),
            )
            .when(labelled, |field| {
                field.child(
                    div().w(px(120.)).child(
                        Label::new("Search…")
                            .size(LabelSize::Small)
                            .color(Color::Placeholder),
                    ),
                )
            })
            .children(
                KeyHint::for_action_in(&ToggleCommandPalette, &self.focus, window)
                    .map(|hint| hint.size(LabelSize::Small).color(Color::Placeholder)),
            )
            .on_click(dispatch(ToggleCommandPalette))
            .into_any_element()
    }

    fn crumb_actions(&self, cx: &App) -> Option<AnyElement> {
        let id = self.current_project(cx)?;
        let store = self.store.read(cx);
        let busy = store.busy(id, cx);
        let running = store.session(id).is_some_and(|session| {
            matches!(
                session.read(cx).phase,
                crate::session::Phase::Running { .. }
            )
        });
        let run = Button::new("run", if running { "Run again" } else { "Run" })
            .icon(IconName::Play)
            .key_binding(RunProject)
            .on_click(dispatch(RunProject));
        Some(
            h_flex()
                .flex_none()
                .gap(px(8.))
                .when(busy, |actions| {
                    actions.child(
                        Button::new("stop", "Stop")
                            .icon(IconName::Stop)
                            .on_click(dispatch(StopProject)),
                    )
                })
                .child(
                    SplitButton::new("run-split", run)
                        .style(ButtonStyle::Filled)
                        .entry(
                            MenuEntry::action("Run and record", RunAndRecord)
                                .icon(IconName::Record),
                        )
                        .entry(MenuEntry::action("Build", BuildProject).icon(IconName::Wrench))
                        .entry(MenuEntry::action("Flash", FlashProject).icon(IconName::Chip))
                        .entry(
                            MenuEntry::action("Clean", CleanProject)
                                .icon(IconName::Trash)
                                .disabled(busy),
                        ),
                )
                .into_any_element(),
        )
    }

    fn page(&mut self, cx: &mut Context<Workspace>) -> AnyElement {
        let store = self.store.clone();
        match self.page.clone() {
            Page::Home => home::HomePage::new(store).into_any_element(),
            Page::Toolchain => toolchain::ToolchainPage::new(store).into_any_element(),
            Page::Board(id) => {
                let shown = {
                    let live = &store.read(cx).live;
                    id.as_deref()
                        .and_then(|id| live.board(id))
                        .or_else(|| live.boards.first())
                        .map(|board| board.id.clone())
                };
                match shown {
                    Some(board) => self.board_view(board, cx).into_any_element(),
                    None => board::no_board().into_any_element(),
                }
            }
            Page::Agents => agents::AgentsPage::new(store).into_any_element(),
            Page::Recordings => recordings::RecordingsPage::new(store).into_any_element(),
            Page::Project(id) => self.project_view(id, cx).into_any_element(),
            Page::Recording(id) => self.recording_view(id, cx).into_any_element(),
            Page::Memory => self.memory_view(cx).into_any_element(),
        }
    }

    fn scroll_id(&self) -> Option<&'static str> {
        match self.page {
            Page::Home => Some("home-scroll"),
            Page::Toolchain => Some("toolchain-scroll"),
            Page::Agents => Some("agents-scroll"),
            Page::Recordings => Some("recordings-scroll"),
            Page::Project(_) | Page::Board(_) | Page::Recording(_) | Page::Memory => None,
        }
    }

    fn popover(&self, kind: PopoverKind, cx: &App) -> AnyElement {
        let store = self.store.read(cx);
        match kind {
            PopoverKind::Toolchain => popovers::toolchain(store, &self.store).into_any_element(),
            PopoverKind::Board => popovers::board(store).into_any_element(),
            PopoverKind::Agents => popovers::agents(store, cx).into_any_element(),
            PopoverKind::Recording => popovers::recordings(store, &self.store).into_any_element(),
        }
    }

    fn status_bar(
        &self,
        shown: bool,
        cx: &mut Context<Workspace>,
    ) -> (Option<status_bar::StatusBar>, Option<AnyElement>) {
        if !shown {
            return (None, None);
        }
        let popover = self.popover.map(|kind| self.popover(kind, cx));
        let backdrop = self.popover.map(|_| Workspace::popover_backdrop(cx));
        let bar = status_bar::StatusBar::new(self.store.clone(), self.popover, popover);
        (Some(bar), backdrop)
    }

    fn popover_backdrop(cx: &mut Context<Workspace>) -> AnyElement {
        let close = |workspace: &mut Workspace,
                     _: &MouseDownEvent,
                     _: &mut Window,
                     cx: &mut Context<Workspace>| {
            workspace.popover = None;
            cx.notify();
        };
        div()
            .id("popover-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(close))
            .on_mouse_down(MouseButton::Right, cx.listener(close))
            .into_any_element()
    }

    fn dialog_layer(&self, cx: &mut Context<Workspace>) -> Option<AnyElement> {
        let dialog = self.dialog.as_ref()?;
        let close = cx.listener(|workspace, _: &ClickEvent, _, cx| {
            workspace.dialog = None;
            cx.notify();
        });
        let dismiss = cx.entity().downgrade();
        let modal = match dialog {
            Dialog::Erase { board, label } => {
                let board = board.clone();
                let store = self.store.clone();
                Modal::new(format!("Erase all flash on {label}?"))
                    .description(
                        "This removes the firmware and anything it stored. The board runs nothing until you flash it again.",
                    )
                    .action(Button::new("erase-cancel", "Cancel").on_click(close))
                    .action(
                        Button::new("erase-confirm", "Erase flash")
                            .style(ButtonStyle::Destructive)
                            .on_click(cx.listener(move |workspace, _: &ClickEvent, _, cx| {
                                workspace.dialog = None;
                                let board = board.clone();
                                store.update(cx, |store, cx| store.erase_board(board, cx));
                                cx.notify();
                            })),
                    )
            }
            Dialog::Allow { allow, label } => {
                let project = allow.project.file_name().map_or_else(
                    || allow.project.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                let what = match allow.action {
                    AgentAction::Flash => "turns on flash",
                    AgentAction::Erase => "turns on erase",
                    AgentAction::Reset => "changes nothing else",
                };
                let allow = allow.clone();
                let store = self.store.clone();
                Modal::new(format!(
                    "Let agents {} {label} in {project}?",
                    allow.action.as_str()
                ))
                .description(format!(
                    "This edits [agent] in {}: it adds the board to the allowed boards if it is not listed and {what}. Every agent working in {project} gets the same permission; the rest of the file stays as it is.",
                    crate::live::abbreviate(&config::ProjectConfig::path(&allow.project)),
                ))
                .action(Button::new("allow-cancel", "Cancel").on_click(close))
                .action(
                    Button::new("allow-confirm", format!("Allow {}", allow.action.as_str()))
                        .style(ButtonStyle::Filled)
                        .on_click(cx.listener(move |workspace, _: &ClickEvent, _, cx| {
                            workspace.dialog = None;
                            let allow = allow.clone();
                            store.update(cx, |store, cx| {
                                store.allow_agent(allow.project, allow.action, allow.board, cx);
                            });
                            cx.notify();
                        })),
                )
            }
            Dialog::DeleteRecording { path, title } => {
                let path = path.clone();
                let title = title.clone();
                Modal::new(format!("Delete {title}?"))
                    .description(
                        "The recording is removed from this Mac for good, with its name. Recordings being played are closed first.",
                    )
                    .action(Button::new("delete-recording-cancel", "Cancel").on_click(close))
                    .action(
                        Button::new("delete-recording-confirm", "Delete recording")
                            .style(ButtonStyle::Destructive)
                            .on_click(cx.listener(move |workspace, _: &ClickEvent, _, cx| {
                                workspace.dialog = None;
                                workspace.delete_recording(path.clone(), title.clone(), cx);
                            })),
                    )
            }
        };
        Some(
            modal
                .on_dismiss(move |_, cx| {
                    dismiss
                        .update(cx, |workspace, cx| {
                            workspace.dialog = None;
                            cx.notify();
                        })
                        .ok();
                })
                .into_any_element(),
        )
    }

    fn needs_layer(&self, cx: &App) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let needs = store.needs(cx);
        if needs.is_empty() {
            return None;
        }
        Some(
            v_flex()
                .flex_none()
                .px(espx_desktop::ui::Page::MARGIN.px())
                .children(
                    needs
                        .iter()
                        .enumerate()
                        .map(|(index, need)| self.need_banner(index, need, store, cx)),
                )
                .into_any_element(),
        )
    }

    fn need_banner(&self, index: usize, need: &Need, store: &Store, cx: &App) -> Banner {
        let mode = store.need_mode(need, cx);
        let then = match &need.asker {
            Asker::Run(_) => format!("Then {} again.", mode.verb().to_lowercase()),
            Asker::Agent(client) => format!("Then ask {client} to flash again."),
        };
        let clears = match need.action {
            HumanAction::DownloadMode => "",
            HumanAction::Replug => " This clears once it is back.",
        };
        let message = format!("{}{clears} {then}", wording::need(need.action));
        let dismiss = {
            let need = need.clone();
            on_store(&self.store, move |store, cx| store.dismiss_need(&need, cx))
        };
        let actions = h_flex()
            .gap(Spacing::Small.px())
            .when_some(
                match &need.asker {
                    Asker::Run(id) => Some(*id),
                    Asker::Agent(_) => None,
                },
                |actions, id| {
                    actions.child(
                        Button::new(("need-run", index), format!("{} again", mode.verb()))
                            .size(ButtonSize::Compact)
                            .on_click(on_store(&self.store, move |store, cx| {
                                store.start(id, mode, cx);
                            })),
                    )
                },
            )
            .child(
                Button::new(("need-dismiss", index), "Dismiss")
                    .style(ButtonStyle::Subtle)
                    .size(ButtonSize::Compact)
                    .on_click(dismiss),
            );
        Banner::new(Severity::Warning, message)
            .title(store.need_title(need, cx))
            .end_slot(actions)
    }

    fn palette_layer(&self, cx: &mut Context<Workspace>) -> Option<AnyElement> {
        let layer = self.command_palette.as_ref()?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(48.))
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|workspace, _, window, cx| {
                        workspace.close_command_palette(window, cx);
                    }),
                )
                .child(layer.palette.clone())
                .into_any_element(),
        )
    }

    fn toast_layer(&self, status_bar: bool) -> AnyElement {
        let above = if status_bar {
            STATUS_BAR_HEIGHT + Spacing::Medium.px()
        } else {
            Spacing::Large.px()
        };
        div()
            .absolute()
            .right(Spacing::Large.px())
            .bottom(above)
            .child(self.toasts.manager.clone())
            .into_any_element()
    }

    fn sidebar(
        &self,
        position: SidebarPosition,
        travel: Option<AnyElement>,
        window: &Window,
        cx: &mut Context<Workspace>,
    ) -> Div {
        let wanted = self
            .sidebar_resize
            .unwrap_or(cx.settings().layout.sidebar_width);
        let width = settings::sidebar_width_for(
            settings::sidebar_pixels(wanted),
            window.viewport_size().width - CONTENT_MIN_WIDTH,
        );
        let handle = div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .h_full()
            .w(RESIZE_HANDLE)
            .cursor_col_resize()
            .on_drag(DraggedSidebar, |dragged, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| dragged.clone())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|workspace, event: &MouseUpEvent, _, cx| {
                    if event.click_count == 2 {
                        workspace.sidebar_resize = None;
                        settings::update(cx, |settings| {
                            settings.layout.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
                        });
                        cx.stop_propagation();
                    }
                }),
            )
            .on_drop(cx.listener(Workspace::finish_sidebar_resize))
            .occlude();
        let handle = match position {
            SidebarPosition::Left => handle.right(-RESIZE_HANDLE / 2.),
            SidebarPosition::Right => handle.left(-RESIZE_HANDLE / 2.),
        };
        div()
            .flex()
            .flex_none()
            .relative()
            .child(
                sidebar::Sidebar::new(
                    self.store.clone(),
                    self.page.clone(),
                    settings::sidebar_pixels(width),
                )
                .travel(travel),
            )
            .child(deferred(handle))
    }

    fn resize_sidebar(
        &mut self,
        event: &DragMoveEvent<DraggedSidebar>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let width = sidebar_width_at(event.event.position.x, window, cx);
        if self.sidebar_resize != Some(width) {
            self.sidebar_resize = Some(width);
            cx.notify();
        }
    }

    fn finish_sidebar_resize(
        &mut self,
        _: &DraggedSidebar,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let width = sidebar_width_at(window.mouse_position().x, window, cx);
        self.sidebar_resize = None;
        settings::update(cx, |settings| settings.layout.sidebar_width = width);
    }

    fn register_board_actions(div: Div, cx: &mut Context<Workspace>) -> Div {
        div.on_action(cx.listener(|workspace, action: &ConfirmErase, _, cx| {
            if !cx.settings().boards.confirm_erase {
                workspace.popover = None;
                let board = action.board.clone();
                workspace
                    .store
                    .update(cx, |store, cx| store.erase_board(board, cx));
                cx.notify();
                return;
            }
            let label = workspace
                .store
                .read(cx)
                .live
                .board(&action.board)
                .map_or_else(|| action.board.clone(), crate::live::Board::label);
            workspace.popover = None;
            workspace.dialog = Some(Dialog::Erase {
                board: action.board.clone(),
                label,
            });
            cx.notify();
        }))
        .on_action(cx.listener(|workspace, action: &AllowAgent, _, cx| {
            workspace.popover = None;
            workspace.dialog = Some(Dialog::Allow {
                allow: action.allow.clone(),
                label: action.board.clone(),
            });
            cx.notify();
        }))
        .on_action(cx.listener(|workspace, action: &ReadBoardInfo, _, cx| {
            workspace.popover = None;
            let board = action.board.clone();
            workspace
                .store
                .update(cx, |store, cx| store.read_board_info(board, cx));
            cx.notify();
        }))
        .on_action(cx.listener(|workspace, action: &ReadBoardFlash, _, cx| {
            workspace.popover = None;
            let board = action.board.clone();
            workspace
                .store
                .update(cx, |store, cx| store.read_board_flash(board, cx));
            cx.notify();
        }))
        .on_action(cx.listener(|workspace, action: &ResetBoard, _, cx| {
            workspace.popover = None;
            let board = action.board.clone();
            workspace
                .store
                .update(cx, |store, cx| store.reset_board(board, cx));
            cx.notify();
        }))
    }

    fn close_replay(&mut self, id: ReplayId, cx: &mut Context<Workspace>) {
        self.store
            .update(cx, |store, cx| store.close_replay(id, cx));
        self.recordings.remove(&id);
        if self.page == Page::Recording(id) {
            self.navigate(Page::Recordings, cx);
        }
    }

    fn delete_recording(&mut self, path: PathBuf, title: String, cx: &mut Context<Workspace>) {
        if let Some(id) = self.store.read(cx).replay_of(&path, cx) {
            self.close_replay(id, cx);
        }
        self.store
            .update(cx, |store, cx| store.delete_recording(path, title, cx));
        cx.notify();
    }

    fn show_recording(&mut self, path: PathBuf, cx: &mut Context<Workspace>) -> ReplayId {
        let id = self
            .store
            .update(cx, |store, cx| store.open_recording(path, cx));
        self.navigate(Page::Recording(id), cx);
        id
    }

    fn play_recording(&mut self, path: PathBuf, cx: &mut Context<Workspace>) {
        let id = self.show_recording(path, cx);
        if let Some(replay) = self.store.read(cx).replay(id).cloned() {
            replay.update(cx, |replay, cx| {
                if replay.state == crate::replay::Playback::Loading {
                    replay.play_when_loaded(cx);
                } else if !replay.state.active() {
                    replay.play(cx);
                }
            });
        }
    }

    fn confirm_delete_recording(&mut self, path: PathBuf, cx: &mut Context<Workspace>) {
        let now = crate::live::Now::system();
        let title = self.store.read(cx).saved_recording(&path).map_or_else(
            || crate::replay::title(None, crate::replay::started_of(&path), &path, &now),
            |file| {
                crate::replay::title(file.details.name.as_deref(), file.when(), &file.path, &now)
            },
        );
        self.popover = None;
        self.dialog = Some(Dialog::DeleteRecording { path, title });
        cx.notify();
    }

    fn page_board(&self, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        match &self.page {
            Page::Project(id) => store.session(*id)?.read(cx).board.clone(),
            Page::Board(Some(id)) => Some(id.clone()),
            Page::Board(None) => store.live.boards.first().map(|board| board.id.clone()),
            Page::Home
            | Page::Toolchain
            | Page::Agents
            | Page::Recordings
            | Page::Recording(_)
            | Page::Memory => None,
        }
    }

    fn register_recording_actions(div: Div, cx: &mut Context<Workspace>) -> Div {
        div.on_action(cx.listener(|workspace, action: &ToggleRecording, _, cx| {
            let board = action.board.clone();
            workspace.popover = None;
            workspace
                .store
                .update(cx, |store, cx| store.toggle_recording(&board, cx));
        }))
        .on_action(cx.listener(|workspace, action: &StartRecording, _, cx| {
            let (board, since) = (action.board.clone(), action.since);
            workspace.store.update(cx, |store, cx| {
                store.start_recording(&board, since, false, cx);
            });
        }))
        .on_action(cx.listener(|workspace, _: &ToggleRecord, _, cx| {
            let board = workspace.page_board(cx).or_else(|| {
                let store = workspace.store.read(cx);
                store
                    .recordings_now()
                    .first()
                    .map(|recording| recording.board.clone())
            });
            if let Some(board) = board {
                workspace
                    .store
                    .update(cx, |store, cx| store.toggle_recording(&board, cx));
            }
        }))
        .on_action(cx.listener(|workspace, _: &RunAndRecord, _, cx| {
            if let Some(id) = workspace.current_project(cx) {
                workspace
                    .store
                    .update(cx, |store, cx| store.run_and_record(id, cx));
            }
        }))
        .on_action(cx.listener(|workspace, _: &OpenRecording, _, cx| {
            let picked = workspace
                .store
                .update(cx, |_, cx| Store::pick_recording(cx));
            cx.spawn(async move |workspace, cx| {
                let Ok(Some(id)) = picked.await else {
                    return;
                };
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.navigate(Page::Recording(id), cx);
                    })
                    .ok();
            })
            .detach();
        }))
        .on_action(cx.listener(|workspace, action: &ShowRecording, _, cx| {
            workspace.show_recording(action.path.clone(), cx);
        }))
        .on_action(cx.listener(|workspace, action: &PlayRecording, _, cx| {
            workspace.play_recording(action.path.clone(), cx);
        }))
        .on_action(
            cx.listener(|workspace, action: &RenameRecording, window, cx| {
                let id = workspace.show_recording(action.path.clone(), cx);
                workspace
                    .recording_view(id, cx)
                    .update(cx, |view, cx| view.start_rename(window, cx));
            }),
        )
        .on_action(
            cx.listener(|workspace, action: &ConfirmDeleteRecording, _, cx| {
                workspace.confirm_delete_recording(action.path.clone(), cx);
            }),
        )
        .on_action(cx.listener(|workspace, action: &CloseRecording, _, cx| {
            workspace.close_replay(action.replay, cx);
        }))
    }

    fn register_memory_actions(div: Div, cx: &mut Context<Workspace>) -> Div {
        div.on_action(cx.listener(|workspace, action: &InspectMemory, _, cx| {
            workspace.inspect(action.project, action.board.clone(), cx);
            workspace.popover = None;
            if workspace.page != Page::Memory {
                let left = std::mem::replace(&mut workspace.page, Page::Memory);
                workspace.history.visit(left);
            }
            cx.notify();
        }))
    }

    fn register_actions(div: Div, cx: &mut Context<Workspace>) -> Div {
        let div = Workspace::register_recording_actions(div, cx);
        let div = Workspace::register_memory_actions(div, cx);
        Workspace::register_board_actions(div, cx)
            .on_action(cx.listener(|workspace, action: &Navigate, _, cx| {
                workspace.navigate(action.page.clone(), cx);
            }))
            .on_action(cx.listener(|workspace, action: &TogglePopover, _, cx| {
                workspace.popover = if workspace.popover == Some(action.kind) {
                    None
                } else {
                    Some(action.kind)
                };
                cx.notify();
            }))
            .on_action(cx.listener(|workspace, action: &ConnectClient, _, cx| {
                let client = action.client;
                let connections = workspace.store.read(cx).connections.clone();
                connections.update(cx, |connections, cx| connections.connect(client, cx));
            }))
            .on_action(cx.listener(|workspace, action: &DisconnectClient, _, cx| {
                let client = action.client;
                let connections = workspace.store.read(cx).connections.clone();
                connections.update(cx, |connections, cx| connections.disconnect(client, cx));
            }))
            .on_action(cx.listener(|workspace, action: &RenameBoard, window, cx| {
                workspace.navigate(Page::Board(Some(action.board.clone())), cx);
                workspace
                    .board_view(action.board.clone(), cx)
                    .update(cx, |view, cx| view.start_rename(window, cx));
            }))
            .on_action(cx.listener(|workspace, action: &RunAgain, _, cx| {
                let (project, mode) = (action.project, action.mode);
                workspace
                    .store
                    .update(cx, |store, cx| store.start(project, mode, cx));
            }))
            .on_action(cx.listener(|workspace, _: &FocusToasts, window, cx| {
                workspace
                    .toasts
                    .manager
                    .update(cx, |toasts, cx| toasts.toggle_focus(window, cx));
            }))
            .on_action(cx.listener(|workspace, action: &OpenMonitor, _, cx| {
                workspace.navigate(Page::Board(Some(action.board.clone())), cx);
                workspace
                    .board_view(action.board.clone(), cx)
                    .update(cx, board::BoardView::show_monitor);
            }))
            .on_action(cx.listener(|workspace, _: &Dismiss, window, cx| {
                workspace.popover = None;
                workspace.dialog = None;
                workspace.close_command_palette(window, cx);
                workspace.close_new_project(window, cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|workspace, _: &ToggleCommandPalette, window, cx| {
                    workspace.toggle_command_palette(window, cx);
                }),
            )
            .on_action(cx.listener(|workspace, _: &SelectTheme, window, cx| {
                workspace.toggle_theme_selector(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &ToggleSidebar, _, cx| {
                workspace.sidebar_open = !workspace.sidebar_open;
                cx.notify();
            }))
            .on_action(cx.listener(|workspace, _: &GoBack, _, cx| workspace.go_back(cx)))
            .on_action(cx.listener(|workspace, _: &GoForward, _, cx| workspace.go_forward(cx)))
            .on_action(cx.listener(|workspace, _: &RunProject, _, cx| {
                workspace.start_current(Mode::Run, cx);
            }))
            .on_action(cx.listener(|workspace, _: &BuildProject, _, cx| {
                workspace.start_current(Mode::Build, cx);
            }))
            .on_action(cx.listener(|workspace, _: &FlashProject, _, cx| {
                workspace.start_current(Mode::Flash, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CleanProject, _, cx| {
                workspace.start_current(Mode::Clean, cx);
            }))
            .on_action(cx.listener(|workspace, _: &StopProject, _, cx| workspace.stop_current(cx)))
            .on_action(cx.listener(|workspace, _: &OpenFolder, _, cx| {
                workspace.store.update(cx, Store::open_folder);
            }))
            .on_action(cx.listener(|workspace, _: &NewProject, window, cx| {
                workspace.open_new_project(window, cx);
            }))
            .on_action(cx.listener(|workspace, _: &CheckToolchain, _, cx| {
                workspace.store.update(cx, Store::check_toolchain);
            }))
            .on_action(cx.listener(|workspace, _: &InstallToolchain, _, cx| {
                workspace.store.update(cx, Store::install);
            }))
            .on_action(cx.listener(|workspace, _: &InstallXtensa, _, cx| {
                workspace.store.update(cx, Store::install_xtensa);
            }))
            .on_action(cx.listener(|workspace, _: &InstallProbe, _, cx| {
                workspace.store.update(cx, Store::install_probe);
            }))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = cx.settings().layout.clone();
        window.set_rem_size(cx.settings().appearance.ui_font_size.rem_size());
        let sidebar_left = self.sidebar_open && layout.sidebar == SidebarPosition::Left;
        let sidebar_right = self.sidebar_open && layout.sidebar == SidebarPosition::Right;
        let theme = cx.theme().clone();
        let colors = theme.colors();
        let page = self.page(cx);
        let scroll_id = self.scroll_id();
        let (status_bar, backdrop) = self.status_bar(layout.status_bar, cx);
        let dialog = self.dialog_layer(cx);
        let palette = self.palette_layer(cx);
        let mut travel = Some(self.travel_buttons(cx));
        let strip = sidebar_left && !DRAWN_TITLE_BAR;
        let sidebar_travel = if strip { travel.take() } else { None };
        let needs = self.needs_layer(cx);
        let search = self.search_field(window);
        let title_bar = self.title_bar();
        let root = div().track_focus(&self.focus).key_context("Workspace");
        let body = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(sidebar_left, |row| {
                        row.child(self.sidebar(SidebarPosition::Left, sidebar_travel, window, cx))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .bg(colors.surface)
                            .border_color(colors.border_chrome)
                            .when(sidebar_left, Styled::border_l_1)
                            .when(sidebar_right, Styled::border_r_1)
                            .overflow_hidden()
                            .child(
                                drag_area(h_flex())
                                    .h(px(40.))
                                    .flex_none()
                                    .gap(px(7.))
                                    .pr(Spacing::Medium.px())
                                    .pl(crumb_inset(sidebar_left))
                                    .border_b_1()
                                    .border_color(colors.border)
                                    .whitespace_nowrap()
                                    .on_mouse_up(MouseButton::Left, zoom_on_double_click)
                                    .children(travel)
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(7.))
                                            .overflow_hidden()
                                            .children(self.crumb(cx)),
                                    )
                                    .children(self.crumb_actions(cx))
                                    .child(search),
                            )
                            .children(needs)
                            .map(|panel| {
                                if let Some(scroll_id) = scroll_id {
                                    panel.child(
                                        div()
                                            .id(scroll_id)
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .child(page),
                                    )
                                } else {
                                    panel.child(v_flex().flex_1().min_h_0().child(page))
                                }
                            }),
                    )
                    .when(sidebar_right, |row| {
                        row.child(self.sidebar(SidebarPosition::Right, None, window, cx))
                    }),
            )
            .children(status_bar)
            .children(backdrop)
            .children(dialog)
            .children(self.new_project.as_ref().map(|layer| layer.dialog.clone()))
            .children(palette)
            .child(self.toast_layer(layout.status_bar));
        Workspace::register_actions(root, cx)
            .on_action(cx.listener(Workspace::open_menu))
            .on_drag_move(cx.listener(Workspace::resize_sidebar))
            .on_drop(cx.listener(Workspace::finish_sidebar_resize))
            .size_full()
            .v_flex()
            .bg(colors.background)
            .font_family(UI_FONT)
            .text_color(colors.text)
            .children(title_bar)
            .child(body)
    }
}

pub fn session_glyph(session: Option<&Entity<RunSession>>, cx: &App) -> Option<AnyElement> {
    use crate::session::Phase;
    let phase = &session?.read(cx).phase;
    let color = match phase {
        Phase::Running { .. } => Color::Success,
        Phase::Building { .. } | Phase::Flashing | Phase::Cleaning => Color::Accent,
        Phase::Failed { .. } => Color::Error,
        Phase::Idle | Phase::Done { .. } | Phase::Stopped | Phase::BoardBack => return None,
    };
    Some(espx_desktop::ui::Indicator::dot(color).into_any_element())
}
