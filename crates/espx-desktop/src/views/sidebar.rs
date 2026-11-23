use super::{dispatch, navigate, OpenFolder, Page};
use crate::live::Setup;
use crate::store::Store;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    drag_area, ButtonLike, ButtonSize, ButtonStyle, Icon, IconButton, IconName, IconSize,
    Indicator, Label, LabelSize, DRAWN_TITLE_BAR,
};
use gpui::{Entity, MouseButton, MouseUpEvent, Pixels};

const RECENT_ACTIVITY_MS: u64 = 60_000;

#[derive(IntoElement)]
pub struct Sidebar {
    store: Entity<Store>,
    page: Page,
    width: Pixels,
    travel: Option<AnyElement>,
}

impl Sidebar {
    pub fn new(store: Entity<Store>, page: Page, width: Pixels) -> Sidebar {
        Sidebar {
            store,
            page,
            width,
            travel: None,
        }
    }

    #[must_use]
    pub fn travel(mut self, travel: Option<AnyElement>) -> Sidebar {
        self.travel = travel;
        self
    }
}

fn item(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    active: bool,
    quiet: bool,
) -> ButtonLike {
    let color = if active || !quiet {
        Color::Chrome
    } else {
        Color::ChromePlaceholder
    };
    ButtonLike::new(id)
        .style(ButtonStyle::Subtle)
        .size(ButtonSize::Large)
        .full_width()
        .toggle_state(active)
        .child(Icon::new(icon).color(Color::ChromeMuted))
        .child(
            Label::new(label)
                .color(if active { Color::Chrome } else { color })
                .when(active, |label| label.weight(FontWeight::MEDIUM))
                .grow()
                .truncate(),
        )
}

fn state(text: impl Into<SharedString>, color: Color) -> AnyElement {
    Label::new(text)
        .size(LabelSize::XSmall)
        .color(color)
        .into_any_element()
}

fn spinner() -> AnyElement {
    Icon::new(IconName::Loader)
        .size(IconSize::XSmall)
        .color(Color::ChromePlaceholder)
        .spinning()
        .into_any_element()
}

fn recording_mark(text: impl Into<SharedString>) -> Vec<AnyElement> {
    vec![
        Indicator::dot(Color::Error).pulsing().into_any_element(),
        Label::new(text)
            .mono()
            .size(LabelSize::XSmall)
            .color(Color::Error)
            .into_any_element(),
    ]
}

fn recordings_state(store: &Store) -> Vec<AnyElement> {
    let now = store.recordings_now();
    match now.as_slice() {
        [] => Vec::new(),
        [only] => recording_mark(crate::live::uptime(store.now.saturating_sub(only.since))),
        several => recording_mark(format!("{} on", several.len())),
    }
}

fn toolchain_state(store: &Store) -> Vec<AnyElement> {
    match (&store.setup, &store.toolchain) {
        (Setup::Running(_), _) => vec![spinner(), state("Installing", Color::ChromeMuted)],
        (Setup::Failed(_), _) => vec![state("Failed", Color::Error)],
        (Setup::Idle, None) if store.checking_toolchain() => vec![spinner()],
        (Setup::Idle, None) => vec![state("Not checked", Color::ChromePlaceholder)],
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => {
            vec![state("Ready", Color::ChromePlaceholder)]
        }
        (Setup::Idle, Some(toolchain)) => vec![state(
            format!("Missing {}", toolchain.missing().len()),
            Color::Warning,
        )],
    }
}

fn agents_state(store: &Store, cx: &App) -> Vec<AnyElement> {
    let connected = store.connections.read(cx).connected().count();
    let active = store
        .live
        .activity
        .last()
        .is_some_and(|entry| store.now.saturating_sub(entry.ts) < RECENT_ACTIVITY_MS);
    let text = match connected {
        0 => state("Connect", Color::ChromePlaceholder),
        count => state(format!("{count} connected"), Color::ChromePlaceholder),
    };
    if active {
        vec![Indicator::dot(Color::Accent).into_any_element(), text]
    } else {
        vec![text]
    }
}

fn titlebar_strip(travel: Option<AnyElement>) -> Div {
    h_flex()
        .h(px(42.))
        .flex_none()
        .justify_end()
        .children(travel)
        .on_mouse_up(MouseButton::Left, |event: &MouseUpEvent, window, _| {
            if event.click_count == 2 {
                window.titlebar_double_click();
            }
        })
}

fn heading(text: &'static str) -> Div {
    h_flex()
        .justify_between()
        .pt(Spacing::Large.px())
        .pb(Spacing::XSmall.px())
        .px(Spacing::Small.px())
        .child(
            Label::new(text)
                .size(LabelSize::XSmall)
                .weight(FontWeight::MEDIUM)
                .color(Color::ChromePlaceholder),
        )
}

fn project_items(store: &Store, page: &Page, cx: &App) -> Vec<AnyElement> {
    if store.projects.is_empty() {
        vec![div()
            .px(Spacing::Small.px())
            .py(Spacing::XXSmall.px())
            .child(
                Label::new("No projects yet")
                    .size(LabelSize::Small)
                    .color(Color::ChromePlaceholder),
            )
            .into_any_element()]
    } else {
        store
            .projects
            .iter()
            .map(|opened| {
                let target = Page::Project(opened.id);
                item(
                    ("project", opened.id.0),
                    IconName::Folder,
                    opened.project.name.clone(),
                    *page == target,
                    false,
                )
                .children(super::session_glyph(store.session(opened.id), cx))
                .on_click(navigate(target))
                .into_any_element()
            })
            .collect()
    }
}

fn board_items(store: &Store, page: &Page) -> Vec<AnyElement> {
    let shown = match page {
        Page::Board(Some(id)) => store.live.board(id).map(|board| board.id.clone()),
        Page::Board(None) => store.live.boards.first().map(|board| board.id.clone()),
        Page::Home
        | Page::Toolchain
        | Page::Agents
        | Page::Project(_)
        | Page::Recordings
        | Page::Recording(_)
        | Page::Memory => None,
    };
    if store.live.boards.is_empty() {
        vec![item(
            "board-none",
            IconName::Usb,
            "No board plugged in",
            matches!(page, Page::Board(_)),
            true,
        )
        .on_click(navigate(Page::Board(None)))
        .into_any_element()]
    } else {
        store
            .live
            .boards
            .iter()
            .enumerate()
            .map(|(index, board)| {
                let state = if store.recording(&board.id).is_some() {
                    recording_mark("REC")
                } else {
                    vec![Indicator::dot(Color::Success).into_any_element()]
                };
                item(
                    ("board", index),
                    IconName::Chip,
                    board.label(),
                    shown.as_deref() == Some(board.id.as_str()),
                    false,
                )
                .children(state)
                .on_click(navigate(Page::Board(Some(board.id.clone()))))
                .into_any_element()
            })
            .collect()
    }
}

impl RenderOnce for Sidebar {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let travel = self.travel.take();
        let store = self.store.read(cx);
        let page = &self.page;
        let projects = project_items(store, page, cx);
        let boards = board_items(store, page);
        drag_area(v_flex())
            .w(self.width)
            .flex_none()
            .pb(Spacing::Medium.px())
            .pl(Spacing::Medium.px())
            .pr(Spacing::Small.px())
            .map(|sidebar| {
                if DRAWN_TITLE_BAR {
                    sidebar.pt(Spacing::Small.px())
                } else {
                    sidebar.child(titlebar_strip(travel))
                }
            })
            .child(
                item("home", IconName::Home, "Home", *page == Page::Home, false)
                    .on_click(navigate(Page::Home)),
            )
            .child(
                item(
                    "toolchain",
                    IconName::Wrench,
                    "Toolchain",
                    *page == Page::Toolchain,
                    false,
                )
                .children(toolchain_state(store))
                .on_click(navigate(Page::Toolchain)),
            )
            .child(
                item(
                    "agents",
                    IconName::Sparkle,
                    "AI agents",
                    *page == Page::Agents,
                    false,
                )
                .children(agents_state(store, cx))
                .on_click(navigate(Page::Agents)),
            )
            .child(
                item(
                    "recordings",
                    IconName::Record,
                    "Recordings",
                    matches!(page, Page::Recordings | Page::Recording(_)),
                    false,
                )
                .children(recordings_state(store))
                .on_click(navigate(Page::Recordings)),
            )
            .child(
                item(
                    "memory",
                    IconName::Memory,
                    "Memory",
                    *page == Page::Memory,
                    false,
                )
                .on_click(navigate(Page::Memory)),
            )
            .child(
                heading("Projects").child(
                    IconButton::new("open-folder", IconName::Plus)
                        .color(Color::ChromePlaceholder)
                        .on_click(dispatch(OpenFolder)),
                ),
            )
            .children(projects)
            .child(heading(if store.live.boards.len() > 1 {
                "Boards"
            } else {
                "Board"
            }))
            .children(boards)
    }
}
