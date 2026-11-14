use super::{dispatch, navigate, on_store, NewProject, OpenFolder, Page};
use crate::live::{self, Opened, Setup, Toolchain};
use crate::session::{Phase, RunSession};
use crate::store::Store;
use espx_desktop::settings::{self, ProjectsView};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Card, Checklist, ChecklistItem, DropdownMenu,
    Headline, Icon, IconName, IconSize, Indicator, KeyHint, Label, LabelSize, List, ListItem,
    MenuEntry, Page as PageLayout, Section, SegmentedControl, StepState, Tag,
};
use gpui::{Action, Entity};

#[derive(IntoElement)]
pub struct HomePage {
    store: Entity<Store>,
}

impl HomePage {
    pub fn new(store: Entity<Store>) -> HomePage {
        HomePage { store }
    }
}

fn toolchain_step(store: &Store, handle: &Entity<Store>) -> ChecklistItem {
    match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => {
            ChecklistItem::new("Installing the toolchain", StepState::Busy)
                .description(format!("{step}. This runs in the background, keep going."))
        }
        (Setup::Failed(error), _) => ChecklistItem::new("Toolchain setup failed", StepState::Todo)
            .description(error.clone())
            .action(
                Button::new("retry-setup", "Try again")
                    .style(ButtonStyle::Filled)
                    .on_click(on_store(handle, Store::install)),
            )
            .action(Button::new("setup-details", "Details").on_click(navigate(Page::Toolchain))),
        (Setup::Idle, None) if store.checking_toolchain() => {
            ChecklistItem::new("Checking the toolchain", StepState::Busy)
                .description("Looking for rustup, cargo and the pinned espflash tools.")
        }
        (Setup::Idle, None) => ChecklistItem::new("Check the toolchain", StepState::Todo)
            .description("espx looks for rustup, cargo and the pinned espflash tools.")
            .action(
                Button::new("check-now", "Check now")
                    .style(ButtonStyle::Filled)
                    .on_click(on_store(handle, Store::check_toolchain)),
            ),
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => {
            ChecklistItem::new("Toolchain installed", StepState::Done)
                .description("Pinned tools in ~/.espx")
        }
        (Setup::Idle, Some(toolchain)) if !toolchain.has_rustup() => {
            ChecklistItem::new("Install Rust", StepState::Todo)
                .description("espx needs rustup. Install it, then check again.")
                .action(
                    Button::new("rustup", "Open rustup.rs")
                        .style(ButtonStyle::Filled)
                        .on_click(|_, _, cx| cx.open_url("https://rustup.rs")),
                )
                .action(
                    Button::new("check-again", "Check again")
                        .on_click(on_store(handle, Store::check_toolchain)),
                )
        }
        (Setup::Idle, Some(toolchain)) => {
            ChecklistItem::new("Install the toolchain", StepState::Todo)
                .description(format!(
                    "{}. espx installs pinned versions into ~/.espx.",
                    toolchain.missing_summary()
                ))
                .action(
                    Button::new("install", "Install")
                        .style(ButtonStyle::Filled)
                        .on_click(on_store(handle, Store::install)),
                )
                .action(
                    Button::new("toolchain-details", "Details").on_click(navigate(Page::Toolchain)),
                )
        }
    }
}

fn board_step(store: &Store) -> ChecklistItem {
    match store.live.boards.first() {
        Some(board) => ChecklistItem::new(format!("{} connected", board.label()), StepState::Done)
            .description(format!("{} on {}", board.interface(), board.port.path)),
        None => ChecklistItem::new("Plug in a board", StepState::Waiting)
            .description("Connect an ESP32 dev board over USB. espx picks it up on its own."),
    }
}

fn project_step(store: &Store) -> ChecklistItem {
    match store.projects.first() {
        Some(opened) => ChecklistItem::new("Project open", StepState::Done)
            .description(opened.project.name.clone()),
        None => ChecklistItem::new("Create or open a project", StepState::Todo)
            .description("Start from esp-generate's template, or open a folder with a Cargo.toml.")
            .action(
                Button::new("guide-new", "New project")
                    .style(ButtonStyle::Filled)
                    .icon(IconName::Plus)
                    .on_click(dispatch(NewProject)),
            )
            .action(
                Button::new("guide-open", "Open folder")
                    .icon(IconName::Folder)
                    .on_click(dispatch(OpenFolder)),
            ),
    }
}

fn agent_step(store: &Store) -> ChecklistItem {
    match store.live.activity.last() {
        Some(entry) => ChecklistItem::new("Agent connected", StepState::Done).description(format!(
            "{} ran {} {}",
            entry.client,
            entry.tool,
            live::ago(entry.ts, store.now)
        )),
        None => ChecklistItem::new("Connect an AI agent", StepState::Todo)
            .description("Optional. Lets Claude Code, Cursor or Codex build, flash and read logs.")
            .action(Button::new("guide-agents", "Connect").on_click(navigate(Page::Agents))),
    }
}

fn guide(store: &Store, handle: &Entity<Store>) -> Checklist {
    Checklist::new("Get started")
        .description("A few steps to your first flash. Do them in any order.")
        .end_slot(
            Button::new("hide-guide", "Hide")
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(|_, _, cx| {
                    settings::update(cx, |settings| settings.layout.get_started = false);
                }),
        )
        .items([
            toolchain_step(store, handle),
            board_step(store),
            project_step(store),
            agent_step(store),
        ])
}

fn run_state(session: &RunSession, store: &Store) -> (AnyElement, String) {
    let now = store.now;
    let board = store.board_label(session.board.as_deref());
    let spinner = || {
        Icon::new(IconName::Loader)
            .spinning()
            .size(IconSize::XSmall)
            .color(Color::Muted)
            .into_any_element()
    };
    match &session.phase {
        Phase::Idle => (
            Indicator::idle().into_any_element(),
            "Not run yet".to_string(),
        ),
        Phase::Building { crates, .. } => (spinner(), format!("Building · {crates} crates")),
        Phase::Flashing => (spinner(), format!("Flashing {board}")),
        Phase::Running { since } => (
            Indicator::dot(Color::Success).into_any_element(),
            format!(
                "Running on {board} · up {}",
                live::uptime(now.saturating_sub(*since))
            ),
        ),
        Phase::Cleaning => (spinner(), "Cleaning".to_string()),
        Phase::Done { summary } => (Indicator::idle().into_any_element(), summary.clone()),
        Phase::Stopped => (Indicator::idle().into_any_element(), "Stopped".to_string()),
        Phase::BoardBack => (
            Indicator::idle().into_any_element(),
            format!("{board} is back"),
        ),
        Phase::Failed { message, .. } => (
            Indicator::dot(Color::Error).into_any_element(),
            message.clone(),
        ),
    }
}

const REVEAL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else {
    "Show in file manager"
};

fn project_menu(opened: &Opened, handle: &Entity<Store>) -> DropdownMenu {
    let dir = opened.project.dir.clone();
    let id = opened.id;
    let store = handle.clone();
    DropdownMenu::new(("project-menu", opened.id.0), IconName::Ellipsis)
        .entry(MenuEntry::new(REVEAL, move |_, cx| cx.reveal_path(&dir)).icon(IconName::FolderOpen))
        .entry(
            MenuEntry::new("Close project", move |_, cx| {
                store.update(cx, |store, cx| store.close_project(id, cx));
            })
            .icon(IconName::Close),
        )
}

const CARD_WIDTH: f32 = 264.;

fn bound_text(opened: &Opened, store: &Store) -> String {
    opened.bound().map_or_else(
        || "No board bound".to_string(),
        |id| {
            store.live.board(id).map_or_else(
                || format!("Bound to {id}"),
                |board| format!("Bound to {}", board.label()),
            )
        },
    )
}

fn state_line(glyph: AnyElement, text: String) -> Div {
    h_flex()
        .min_w_0()
        .gap(Spacing::Small.px())
        .child(glyph)
        .child(
            Label::new(text)
                .size(LabelSize::XSmall)
                .color(Color::Muted)
                .truncate(),
        )
}

fn folder_icon(cx: &App) -> Div {
    h_flex()
        .size(px(28.))
        .justify_center()
        .rounded(px(6.))
        .bg(cx.theme().colors().element_background)
        .child(
            Icon::new(IconName::Folder)
                .size(IconSize::Small)
                .color(Color::Muted),
        )
}

fn project_row(opened: &Opened, store: &Store, handle: &Entity<Store>, cx: &App) -> ListItem {
    let (glyph, text) = store.session(opened.id).map_or_else(
        || {
            (
                Indicator::idle().into_any_element(),
                bound_text(opened, store),
            )
        },
        |session| run_state(session.read(cx), store),
    );
    ListItem::new(("project-row", opened.id.0), opened.project.name.clone())
        .start_slot(folder_icon(cx))
        .single_line()
        .title_suffix(Tag::neutral(opened.chip()))
        .description(live::abbreviate(&opened.project.dir))
        .end_width(px(ListItem::ACTION_COLUMN))
        .end_slot(
            h_flex()
                .w_full()
                .min_w_0()
                .justify_end()
                .gap(Spacing::Small.px())
                .child(state_line(glyph, text))
                .child(project_menu(opened, handle)),
        )
        .on_click(navigate(Page::Project(opened.id)))
}

fn project_card(opened: &Opened, store: &Store, handle: &Entity<Store>, cx: &App) -> Card {
    let state = store
        .session(opened.id)
        .map(|session| run_state(session.read(cx), store));
    Card::new(("project-card", opened.id.0))
        .on_click(navigate(Page::Project(opened.id)))
        .child(
            h_flex()
                .gap(Spacing::Medium.px())
                .mb(Spacing::Medium.px())
                .child(folder_icon(cx))
                .child(div().flex_1())
                .child(project_menu(opened, handle)),
        )
        .child(
            Label::new(opened.project.name.clone())
                .weight(FontWeight::MEDIUM)
                .truncate(),
        )
        .child(
            Label::new(format!("{} · {}", opened.chip(), bound_text(opened, store)))
                .size(LabelSize::Small)
                .color(Color::Muted)
                .truncate(),
        )
        .child(
            Label::new(live::abbreviate(&opened.project.dir))
                .mono()
                .size(LabelSize::XSmall)
                .color(Color::Placeholder)
                .truncate(),
        )
        .when_some(state, |card, (glyph, text)| {
            card.child(div().mt(Spacing::Small.px()).child(state_line(glyph, text)))
        })
}

fn start_card<A: Action + Clone>(
    id: &'static str,
    icon: IconName,
    title: &'static str,
    description: &'static str,
    action: A,
    cx: &App,
) -> Card {
    let background = cx.theme().colors().element_background;
    let hint = KeyHint::for_action(&action, cx).into_iter().next();
    Card::new(id)
        .on_click(dispatch(action))
        .child(
            h_flex()
                .justify_between()
                .mb(Spacing::Medium.px())
                .child(
                    h_flex()
                        .size(px(28.))
                        .justify_center()
                        .rounded(px(6.))
                        .bg(background)
                        .child(Icon::new(icon).size(IconSize::Medium).color(Color::Muted)),
                )
                .children(hint),
        )
        .child(Label::new(title).weight(FontWeight::MEDIUM))
        .child(
            Label::new(description)
                .size(LabelSize::Small)
                .color(Color::Muted),
        )
}

fn start_cards(cx: &App) -> Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_start()
        .gap(Spacing::Medium.px())
        .child(div().w(px(CARD_WIDTH)).child(start_card(
            "new-card",
            IconName::Plus,
            "New project",
            "Start from esp-generate's template for your chip.",
            NewProject,
            cx,
        )))
        .child(div().w(px(CARD_WIDTH)).child(start_card(
            "open-card",
            IconName::Folder,
            "Open folder",
            "Open a project you have, any folder with a Cargo.toml.",
            OpenFolder,
            cx,
        )))
}

fn view_toggle(view: ProjectsView) -> SegmentedControl {
    let choose = |view: ProjectsView| {
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            settings::update(cx, |settings| settings.layout.projects_view = view);
        }
    };
    SegmentedControl::new("projects-view")
        .option(
            "List",
            view == ProjectsView::List,
            choose(ProjectsView::List),
        )
        .option(
            "Grid",
            view == ProjectsView::Grid,
            choose(ProjectsView::Grid),
        )
}

fn projects_header(store: &Store, view: ProjectsView) -> Section {
    if store.projects.is_empty() {
        return Section::new("Projects").description(
            "Nothing open yet. Projects you open come back the next time espx starts.",
        );
    }
    Section::new("Projects").end_slot(
        h_flex()
            .gap(Spacing::Small.px())
            .child(view_toggle(view))
            .child(
                Button::new("projects-open", "Open folder")
                    .icon(IconName::Folder)
                    .on_click(dispatch(OpenFolder)),
            )
            .child(
                Button::new("projects-new", "New project")
                    .style(ButtonStyle::Filled)
                    .icon(IconName::Plus)
                    .on_click(dispatch(NewProject)),
            ),
    )
}

fn grid_columns(window: &Window, cx: &App) -> u16 {
    let sidebar = f32::from(cx.settings().layout.sidebar_width);
    let content = f32::from(window.viewport_size().width) - sidebar - 48.;
    let fits = (content / CARD_WIDTH).floor();
    if fits >= 4. {
        4
    } else if fits >= 3. {
        3
    } else if fits >= 2. {
        2
    } else {
        1
    }
}

fn projects(
    store: &Store,
    handle: &Entity<Store>,
    view: ProjectsView,
    window: &Window,
    cx: &App,
) -> AnyElement {
    if store.projects.is_empty() {
        return start_cards(cx).into_any_element();
    }
    match view {
        ProjectsView::List => List::new()
            .children(
                store
                    .projects
                    .iter()
                    .map(|opened| project_row(opened, store, handle, cx)),
            )
            .into_any_element(),
        ProjectsView::Grid => div()
            .w_full()
            .grid()
            .grid_cols(grid_columns(window, cx))
            .gap(Spacing::Medium.px())
            .children(
                store
                    .projects
                    .iter()
                    .map(|opened| project_card(opened, store, handle, cx)),
            )
            .into_any_element(),
    }
}

fn toolchain_row(store: &Store, handle: &Entity<Store>) -> ListItem {
    let item = ListItem::new("setup-toolchain", "Toolchain").end_width(px(ListItem::ACTION_COLUMN));
    let details =
        || Button::new("setup-toolchain-action", "Details").on_click(navigate(Page::Toolchain));
    match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => item
            .description(format!("Installing: {step}"))
            .end_slot(details()),
        (Setup::Failed(error), _) => item
            .description(error.clone())
            .description_color(Color::Error)
            .end_slot(
                Button::new("setup-toolchain-action", "Try again")
                    .on_click(on_store(handle, Store::install)),
            ),
        (Setup::Idle, None) if store.checking_toolchain() => item
            .description("Checking what is installed…")
            .end_slot(details()),
        (Setup::Idle, None) => item.description("Not checked yet.").end_slot(
            Button::new("setup-toolchain-action", "Check now")
                .on_click(on_store(handle, Store::check_toolchain)),
        ),
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => item
            .description("Pinned tools installed in ~/.espx.")
            .end_slot(details()),
        (Setup::Idle, Some(toolchain)) if !toolchain.has_rustup() => item
            .description("espx needs rustup. Install it, then check again.")
            .end_slot(
                Button::new("setup-toolchain-action", "Open rustup.rs")
                    .on_click(|_, _, cx| cx.open_url("https://rustup.rs")),
            ),
        (Setup::Idle, Some(toolchain)) => item
            .description(format!("{}.", toolchain.missing_summary()))
            .end_slot(
                Button::new("setup-toolchain-action", "Install")
                    .style(ButtonStyle::Filled)
                    .on_click(on_store(handle, Store::install)),
            ),
    }
}

fn board_row(store: &Store) -> ListItem {
    let item = ListItem::new("setup-board", "Board").end_width(px(ListItem::ACTION_COLUMN));
    match store.live.boards.first() {
        Some(board) => item
            .description(format!("{} on {}", board.label(), board.port.path))
            .end_slot(
                Button::new("setup-board-action", "Open")
                    .on_click(navigate(Page::Board(Some(board.id.clone())))),
            ),
        None => item.description("No board plugged in. Connect one over USB."),
    }
}

fn agents_row(store: &Store, cx: &App) -> ListItem {
    let connections = store.connections.read(cx);
    let connected: Vec<&str> = connections
        .clients
        .iter()
        .filter(|connection| connection.state.connected())
        .map(|connection| connection.state.client.label())
        .collect();
    let item = ListItem::new("setup-agents", "AI agents").end_width(px(ListItem::ACTION_COLUMN));
    if connected.is_empty() {
        item.description(
            "No agent connected. Optional: lets Claude Code, Codex or Cursor build and flash.",
        )
        .end_slot(Button::new("setup-agents-action", "Connect").on_click(navigate(Page::Agents)))
    } else {
        item.description(format!("{} connected.", connected.join(", ")))
            .end_slot(Button::new("setup-agents-action", "Manage").on_click(navigate(Page::Agents)))
    }
}

impl RenderOnce for HomePage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.store.clone();
        let store = self.store.read(cx);
        let finished = store.toolchain.as_ref().is_some_and(Toolchain::ready)
            && !store.live.boards.is_empty()
            && !store.projects.is_empty()
            && !store.live.activity.is_empty();
        let show_guide = cx.settings().layout.get_started && !finished;
        let view = cx.settings().layout.projects_view;
        PageLayout::new()
            .child(Headline::new(if store.projects.is_empty() {
                "Welcome to espx"
            } else {
                "Welcome back"
            }))
            .child(
                div().mt(Spacing::XXSmall.px()).child(
                    Label::new("Build, flash and watch Rust firmware on ESP32 boards.")
                        .color(Color::Muted)
                        .description(),
                ),
            )
            .when_some(store.notice.clone(), |page, notice| {
                page.child(
                    Banner::new(Severity::Error, notice).end_slot(
                        Button::new("dismiss", "Dismiss")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(on_store(&handle, Store::dismiss_notice)),
                    ),
                )
            })
            .children(
                store
                    .live
                    .problems
                    .iter()
                    .map(|problem| Banner::new(Severity::Warning, problem.clone())),
            )
            .when(show_guide, |page| {
                page.child(div().mt(Spacing::XLarge.px()).child(guide(store, &handle)))
            })
            .child(projects_header(store, view))
            .child(projects(store, &handle, view, window, cx))
            .when(!show_guide, |page| {
                page.child(Section::new("Setup")).child(
                    List::new()
                        .child(toolchain_row(store, &handle))
                        .child(board_row(store))
                        .child(agents_row(store, cx)),
                )
            })
    }
}
