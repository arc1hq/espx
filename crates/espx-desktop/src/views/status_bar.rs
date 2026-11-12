use super::{dispatch, navigate, Page, PopoverKind, TogglePopover, ToggleSidebar, ToggleTheme};
use crate::live::{self, Setup};
use crate::session::Phase;
use crate::store::Store;
use espx_desktop::theme::Appearance;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    ButtonLike, ButtonSize, ButtonStyle, Icon, IconButton, IconName, IconSize, Indicator, Label,
    LabelSize,
};
use gpui::Entity;

#[derive(IntoElement)]
pub struct StatusBar {
    store: Entity<Store>,
    open: Option<PopoverKind>,
}

impl StatusBar {
    pub fn new(store: Entity<Store>, open: Option<PopoverKind>) -> StatusBar {
        StatusBar { store, open }
    }
}

fn item(id: &'static str) -> ButtonLike {
    ButtonLike::new(id)
        .style(ButtonStyle::Subtle)
        .size(ButtonSize::Compact)
}

fn popover_item(id: &'static str, kind: PopoverKind, open: Option<PopoverKind>) -> ButtonLike {
    item(id)
        .toggle_state(open == Some(kind))
        .on_click(dispatch(TogglePopover { kind }))
}

fn icon(name: IconName, color: Color) -> AnyElement {
    let icon = Icon::new(name).size(IconSize::Small).color(color);
    if name == IconName::Loader {
        icon.spinning().into_any_element()
    } else {
        icon.into_any_element()
    }
}

const DETAILED_WIDTH: f32 = 900.;

struct Parts {
    detailed: bool,
    items: Vec<AnyElement>,
}

impl Parts {
    fn new(detailed: bool) -> Parts {
        Parts {
            detailed,
            items: Vec::new(),
        }
    }

    fn icon(mut self, name: IconName, color: Color) -> Parts {
        self.items.push(icon(name, color));
        self
    }

    fn dot(mut self, color: Color) -> Parts {
        self.items.push(Indicator::dot(color).into_any_element());
        self
    }

    fn text(mut self, content: impl Into<SharedString>) -> Parts {
        self.items.push(label(content, Color::ChromeMuted));
        self
    }

    fn faint(mut self, content: impl Into<SharedString>) -> Parts {
        self.items.push(label(content, Color::ChromePlaceholder));
        self
    }

    fn detail(self, content: impl Into<SharedString>) -> Parts {
        if self.detailed {
            self.faint(content)
        } else {
            self
        }
    }

    fn finish(self) -> Vec<AnyElement> {
        self.items
    }
}

fn label(content: impl Into<SharedString>, color: Color) -> AnyElement {
    Label::new(content)
        .size(LabelSize::XSmall)
        .color(color)
        .into_any_element()
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn toolchain(store: &Store, parts: Parts) -> Vec<AnyElement> {
    match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => parts
            .icon(IconName::Loader, Color::ChromeMuted)
            .text("Setting up")
            .detail(step.clone()),
        (Setup::Failed(_), _) => parts
            .icon(IconName::CircleX, Color::Error)
            .text("Setup failed"),
        (Setup::Idle, None) if store.checking_toolchain() => parts
            .icon(IconName::Loader, Color::ChromePlaceholder)
            .faint("Checking toolchain"),
        (Setup::Idle, None) => parts
            .icon(IconName::Refresh, Color::ChromePlaceholder)
            .faint("Toolchain not checked"),
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => {
            let outdated = toolchain.outdated().len();
            let parts = parts
                .icon(IconName::CircleCheck, Color::Success)
                .text("Toolchain ready");
            if outdated > 0 {
                parts.detail(plural(outdated, "update", "updates"))
            } else {
                parts
            }
        }
        (Setup::Idle, Some(toolchain)) => parts
            .icon(IconName::Warning, Color::Warning)
            .text("Toolchain incomplete")
            .detail(format!("{} missing", toolchain.missing().len())),
    }
    .finish()
}

fn problems(store: &Store, parts: Parts, cx: &App) -> Vec<AnyElement> {
    let (errors, warnings) = store
        .projects
        .iter()
        .filter_map(|opened| store.session(opened.id))
        .fold((0, 0), |(errors, warnings), session| {
            let session = session.read(cx);
            let found = session.errors();
            (errors + found, warnings + session.problems.len() - found)
        });
    let mut parts = parts;
    if errors > 0 {
        parts = parts
            .icon(IconName::CircleX, Color::Error)
            .text(plural(errors, "error", "errors"));
    }
    if warnings > 0 {
        parts = parts
            .icon(IconName::Warning, Color::Warning)
            .text(plural(warnings, "warning", "warnings"));
    }
    if errors == 0 && warnings == 0 {
        parts = parts
            .icon(IconName::CircleCheck, Color::ChromePlaceholder)
            .detail("No problems");
    }
    parts.finish()
}

fn work(store: &Store, detailed: bool, cx: &App) -> Option<(Page, Vec<AnyElement>)> {
    store.projects.iter().find_map(|opened| {
        let session = store.session(opened.id)?.read(cx);
        let parts = Parts::new(detailed);
        let (parts, detail) = match &session.phase {
            Phase::Building { crates, .. } => (
                parts.icon(IconName::Loader, Color::ChromeMuted),
                format!("building · {crates} crates"),
            ),
            Phase::Flashing { .. } => (
                parts.icon(IconName::Loader, Color::ChromeMuted),
                "flashing".to_string(),
            ),
            Phase::Running { since, .. } => {
                let seconds = store.now.saturating_sub(*since) / 1000;
                (
                    parts.dot(Color::Success),
                    format!("running {:02}:{:02}", seconds / 60, seconds % 60),
                )
            }
            Phase::Idle | Phase::Stopped | Phase::Failed { .. } => return None,
        };
        Some((
            Page::Project(opened.id),
            parts
                .text(opened.project.name.clone())
                .detail(detail)
                .finish(),
        ))
    })
}

fn board(store: &Store, parts: Parts) -> Vec<AnyElement> {
    match store.live.boards.first() {
        Some(first) => {
            let parts = parts
                .dot(Color::Success)
                .text(first.label())
                .detail(first.short_path().to_string());
            match store.live.boards.len() {
                0 | 1 => parts,
                count => parts.detail(format!("+{} more", count - 1)),
            }
        }
        None => parts
            .icon(IconName::Usb, Color::ChromeMuted)
            .text("No board"),
    }
    .finish()
}

fn agent(store: &Store, parts: Parts, cx: &App) -> Vec<AnyElement> {
    let parts = parts.icon(IconName::Sparkle, Color::ChromeMuted);
    let connected: Vec<&str> = store
        .connections
        .read(cx)
        .connected()
        .map(|connection| connection.client().label())
        .collect();
    match (store.live.activity.last(), connected.as_slice()) {
        (Some(entry), _) => parts.text(entry.client.clone()).detail(format!(
            "{} {}",
            entry.tool,
            live::ago(entry.ts, store.now)
        )),
        (None, []) => parts.text("No agent connected"),
        (None, [only]) => parts.text(*only).detail("connected"),
        (None, several) => parts
            .text(plural(several.len(), "agent", "agents"))
            .detail("connected"),
    }
    .finish()
}

impl RenderOnce for StatusBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let dark = cx.theme().appearance == Appearance::Dark;
        let border = cx.theme().colors().border_chrome;
        let background = cx.theme().colors().status_bar_background;
        let detailed = window.viewport_size().width >= px(DETAILED_WIDTH);
        let show_agent = cx.settings().agents.status_bar;
        let store = self.store.read(cx);
        let open = self.open;
        let work = work(store, detailed, cx);
        let leading = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap(px(1.))
            .child(
                popover_item("toolchain", PopoverKind::Toolchain, open)
                    .children(toolchain(store, Parts::new(detailed))),
            )
            .child(
                item("problems")
                    .children(problems(store, Parts::new(detailed), cx))
                    .on_click(navigate(Page::Home)),
            )
            .when_some(work, |group, (page, parts)| {
                group.child(item("work").children(parts).on_click(navigate(page)))
            });
        let trailing = h_flex()
            .min_w_0()
            .overflow_hidden()
            .gap(px(1.))
            .child(
                popover_item("board-status", PopoverKind::Board, open)
                    .children(board(store, Parts::new(detailed))),
            )
            .when(show_agent, |group| {
                group.child(
                    popover_item("agent-status", PopoverKind::Agents, open).children(agent(
                        store,
                        Parts::new(detailed),
                        cx,
                    )),
                )
            });
        h_flex()
            .h(px(28.))
            .flex_none()
            .gap(px(1.))
            .pl(Spacing::XSmall.px())
            .pr(Spacing::Small.px())
            .bg(background)
            .border_t_1()
            .border_color(border)
            .child(
                IconButton::new("toggle-sidebar", IconName::Sidebar)
                    .color(Color::ChromeMuted)
                    .on_click(dispatch(ToggleSidebar)),
            )
            .child(leading)
            .child(trailing)
            .child(
                IconButton::new("shortcuts", IconName::Keyboard)
                    .color(Color::ChromeMuted)
                    .toggle_state(open == Some(PopoverKind::Shortcuts))
                    .on_click(dispatch(TogglePopover {
                        kind: PopoverKind::Shortcuts,
                    })),
            )
            .child(
                IconButton::new(
                    "toggle-theme",
                    if dark { IconName::Sun } else { IconName::Moon },
                )
                .color(Color::ChromeMuted)
                .on_click(dispatch(ToggleTheme)),
            )
    }
}
