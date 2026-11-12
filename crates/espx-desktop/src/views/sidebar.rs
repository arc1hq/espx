use super::{dispatch, navigate, OpenFolder, Page};
use crate::store::Store;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    ButtonLike, ButtonSize, ButtonStyle, Icon, IconButton, IconName, Indicator, Label, LabelSize,
};
use gpui::{Entity, Pixels, WindowControlArea};

#[derive(IntoElement)]
pub struct Sidebar {
    store: Entity<Store>,
    page: Page,
    width: Pixels,
}

impl Sidebar {
    pub fn new(store: Entity<Store>, page: Page, width: Pixels) -> Sidebar {
        Sidebar { store, page, width }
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
        Page::Home | Page::Toolchain | Page::Agents | Page::Project(_) => None,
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
                item(
                    ("board", index),
                    IconName::Chip,
                    board.label(),
                    shown.as_deref() == Some(board.id.as_str()),
                    false,
                )
                .child(Indicator::dot(Color::Success))
                .on_click(navigate(Page::Board(Some(board.id.clone()))))
                .into_any_element()
            })
            .collect()
    }
}

impl RenderOnce for Sidebar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let page = &self.page;
        let projects = project_items(store, page, cx);
        let boards = board_items(store, page);
        let agent = store.live.activity.last().map(|entry| entry.client.clone());
        v_flex()
            .w(self.width)
            .flex_none()
            .pt(px(42.))
            .pb(Spacing::Medium.px())
            .pl(Spacing::Medium.px())
            .pr(Spacing::Small.px())
            .window_control_area(WindowControlArea::Drag)
            .child(
                item("home", IconName::Home, "Home", *page == Page::Home, false)
                    .on_click(navigate(Page::Home)),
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
            .child(heading("AI agents"))
            .child(
                item(
                    "agents",
                    IconName::Sparkle,
                    agent
                        .clone()
                        .unwrap_or_else(|| "Connect an agent".to_string()),
                    *page == Page::Agents,
                    agent.is_none(),
                )
                .on_click(navigate(Page::Agents)),
            )
    }
}
