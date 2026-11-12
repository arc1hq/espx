use super::{dispatch, navigate, Page, PopoverKind, TogglePopover, ToggleSidebar, ToggleTheme};
use crate::live::{self, Setup};
use crate::session::Phase;
use crate::store::Store;
use crate::theme::Appearance;
use crate::ui::prelude::*;
use crate::ui::{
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

fn text(content: impl Into<SharedString>) -> AnyElement {
    Label::new(content)
        .size(LabelSize::XSmall)
        .color(Color::ChromeMuted)
        .into_any_element()
}

fn faint(content: impl Into<SharedString>) -> AnyElement {
    Label::new(content)
        .size(LabelSize::XSmall)
        .color(Color::ChromePlaceholder)
        .into_any_element()
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn toolchain(store: &Store) -> Vec<AnyElement> {
    match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => vec![
            icon(IconName::Loader, Color::ChromeMuted),
            text("Setting up"),
            faint(step.clone()),
        ],
        (Setup::Failed(_), _) => vec![icon(IconName::CircleX, Color::Error), text("Setup failed")],
        (Setup::Idle, None) if store.checking_toolchain() => vec![
            icon(IconName::Loader, Color::ChromePlaceholder),
            faint("Checking toolchain"),
        ],
        (Setup::Idle, None) => vec![
            icon(IconName::Refresh, Color::ChromePlaceholder),
            faint("Toolchain not checked"),
        ],
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => {
            let outdated = toolchain.outdated().len();
            let mut parts = vec![
                icon(IconName::CircleCheck, Color::Success),
                text("Toolchain ready"),
            ];
            if outdated > 0 {
                parts.push(faint(plural(outdated, "update", "updates")));
            }
            parts
        }
        (Setup::Idle, Some(toolchain)) => vec![
            icon(IconName::Warning, Color::Warning),
            text("Toolchain incomplete"),
            faint(format!("{} missing", toolchain.missing().len())),
        ],
    }
}

fn problems(store: &Store, cx: &App) -> Vec<AnyElement> {
    let (errors, warnings) = store
        .projects
        .iter()
        .fold((0, 0), |(errors, warnings), opened| {
            match store.session(opened.id) {
                Some(session) => {
                    let session = session.read(cx);
                    let found = session.errors();
                    (errors + found, warnings + session.problems.len() - found)
                }
                None => (errors, warnings),
            }
        });
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(icon(IconName::CircleX, Color::Error));
        parts.push(text(plural(errors, "error", "errors")));
    }
    if warnings > 0 {
        parts.push(icon(IconName::Warning, Color::Warning));
        parts.push(text(plural(warnings, "warning", "warnings")));
    }
    if parts.is_empty() {
        parts.push(icon(IconName::CircleCheck, Color::ChromePlaceholder));
        parts.push(faint("No problems"));
    }
    parts
}

fn work(store: &Store, cx: &App) -> Option<(Page, Vec<AnyElement>)> {
    store.projects.iter().find_map(|opened| {
        let session = store.session(opened.id)?.read(cx);
        let (glyph, detail) = match &session.phase {
            Phase::Building { crates, .. } => (
                icon(IconName::Loader, Color::ChromeMuted),
                format!("building · {crates} crates"),
            ),
            Phase::Flashing { .. } => (
                icon(IconName::Loader, Color::ChromeMuted),
                "flashing".to_string(),
            ),
            Phase::Running { since, .. } => {
                let seconds = store.now.saturating_sub(*since) / 1000;
                (
                    Indicator::dot(Color::Success).into_any_element(),
                    format!("running {:02}:{:02}", seconds / 60, seconds % 60),
                )
            }
            Phase::Idle | Phase::Stopped | Phase::Failed { .. } => return None,
        };
        Some((
            Page::Project(opened.id),
            vec![glyph, text(opened.project.name.clone()), faint(detail)],
        ))
    })
}

fn board(store: &Store) -> Vec<AnyElement> {
    match store.live.boards.first() {
        Some(first) => {
            let mut parts = vec![
                Indicator::dot(Color::Success).into_any_element(),
                text(first.label()),
                faint(first.short_path().to_string()),
            ];
            if store.live.boards.len() > 1 {
                parts.push(faint(format!("+{} more", store.live.boards.len() - 1)));
            }
            parts
        }
        None => vec![icon(IconName::Usb, Color::ChromeMuted), text("No board")],
    }
}

fn agent(store: &Store, cx: &App) -> Vec<AnyElement> {
    let mut parts = vec![icon(IconName::Sparkle, Color::ChromeMuted)];
    let connected: Vec<&str> = store
        .connections
        .read(cx)
        .connected()
        .map(|connection| connection.client().label())
        .collect();
    match (store.live.activity.last(), connected.as_slice()) {
        (Some(entry), _) => {
            parts.push(text(entry.client.clone()));
            parts.push(faint(format!(
                "{} {}",
                entry.tool,
                live::ago(entry.ts, store.now)
            )));
        }
        (None, []) => parts.push(text("No agent connected")),
        (None, [only]) => {
            parts.push(text(*only));
            parts.push(faint("connected"));
        }
        (None, several) => {
            parts.push(text(plural(several.len(), "agent", "agents")));
            parts.push(faint("connected"));
        }
    }
    parts
}

impl RenderOnce for StatusBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let dark = cx.theme().appearance == Appearance::Dark;
        let border = cx.theme().colors().border_chrome;
        let background = cx.theme().colors().status_bar_background;
        let store = self.store.read(cx);
        let work = work(store, cx);
        let problems = problems(store, cx);
        let open = self.open;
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
            .child(
                popover_item("toolchain", PopoverKind::Toolchain, open).children(toolchain(store)),
            )
            .child(
                item("problems")
                    .children(problems)
                    .on_click(navigate(Page::Home)),
            )
            .when_some(work, |bar, (page, parts)| {
                bar.child(item("work").children(parts).on_click(navigate(page)))
            })
            .child(div().flex_1())
            .child(popover_item("board-status", PopoverKind::Board, open).children(board(store)))
            .when(cx.settings().agents.status_bar, |bar| {
                bar.child(
                    popover_item("agent-status", PopoverKind::Agents, open)
                        .children(agent(store, cx)),
                )
            })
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
