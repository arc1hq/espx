use super::{
    dispatch, navigate, CheckToolchain, ConfirmErase, ConnectClient, InstallToolchain, Navigate,
    OpenMonitor, Page, PopoverKind, RenameBoard, ResetBoard, RestartToUpdate, SelectTheme,
    TogglePopover, ToggleRecording, ToggleSidebar, ToggleTheme,
};
use crate::live::{self, Setup};
use crate::session::Phase;
use crate::store::Store;
use crate::updater::Updater;
use espx_desktop::settings::{self, ThemeMode};
use espx_desktop::theme::Appearance;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    ButtonLike, ButtonSize, ButtonStyle, ContextMenu, Icon, IconButton, IconName, IconSize,
    Indicator, Label, LabelSize, MenuEntry,
};
use gpui::{anchored, deferred, point, Anchor, ClipboardItem, Entity, Pixels};

pub const HEIGHT: Pixels = px(28.);
const ITEM_HEIGHT: Pixels = px(22.);
const POPOVER_GAP: Pixels = px(4.);
const WINDOW_MARGIN: Pixels = px(8.);

#[derive(IntoElement)]
pub struct StatusBar {
    store: Entity<Store>,
    open: Option<PopoverKind>,
    popover: Option<AnyElement>,
}

impl StatusBar {
    pub fn new(
        store: Entity<Store>,
        open: Option<PopoverKind>,
        popover: Option<AnyElement>,
    ) -> StatusBar {
        StatusBar {
            store,
            open,
            popover,
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

fn anchor(item: impl IntoElement, popover: Option<AnyElement>, side: Side) -> Div {
    let lift = (HEIGHT - ITEM_HEIGHT) / 2. + POPOVER_GAP;
    div()
        .relative()
        .flex_none()
        .child(item)
        .when_some(popover, |slot, popover| {
            let edge = div().absolute().top_0();
            let (edge, corner) = match side {
                Side::Left => (edge.left_0(), Anchor::BottomLeft),
                Side::Right => (edge.right_0(), Anchor::BottomRight),
            };
            slot.child(
                edge.child(
                    deferred(
                        anchored()
                            .anchor(corner)
                            .offset(point(px(0.), -lift))
                            .snap_to_window_with_margin(WINDOW_MARGIN)
                            .child(popover),
                    )
                    .with_priority(1),
                ),
            )
        })
}

fn toolchain_menu(store: &Store) -> Vec<MenuEntry> {
    let mut entries =
        vec![MenuEntry::action("Check again", CheckToolchain).icon(IconName::Refresh)];
    let install = match (&store.setup, &store.toolchain) {
        (Setup::Running(_), _) | (_, None) => None,
        (_, Some(toolchain)) if !toolchain.ready() => Some("Install"),
        (_, Some(toolchain)) if !toolchain.outdated().is_empty() => Some("Update"),
        (_, Some(_)) => None,
    };
    if let Some(label) = install {
        entries.push(MenuEntry::action(label, InstallToolchain).icon(IconName::ArrowDown));
    }
    entries.push(
        MenuEntry::action(
            "Show toolchain",
            Navigate {
                page: Page::Toolchain,
            },
        )
        .icon(IconName::Wrench),
    );
    entries
}

fn copy(label: &'static str, text: String) -> MenuEntry {
    MenuEntry::new(label, move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
    })
}

fn board_menu(store: &Store) -> Vec<MenuEntry> {
    let Some(board) = store.live.boards.first() else {
        return Vec::new();
    };
    let id = board.id.clone();
    let mut entries = Vec::new();
    if !store.board_tasks.contains_key(&id) {
        entries.push(
            MenuEntry::action("Reset", ResetBoard { board: id.clone() }).icon(IconName::Refresh),
        );
        entries.push(
            MenuEntry::action("Erase…", ConfirmErase { board: id.clone() })
                .icon(IconName::Trash)
                .color(Color::Error),
        );
    }
    entries.push(
        MenuEntry::action("Rename", RenameBoard { board: id.clone() }).icon(IconName::Pencil),
    );
    entries.push(
        MenuEntry::action("Open monitor", OpenMonitor { board: id.clone() })
            .icon(IconName::Terminal),
    );
    entries.push(copy("Copy port", board.port.path.clone()));
    entries.push(copy("Copy board id", id));
    entries
}

fn agent_menu(store: &Store, cx: &App) -> Vec<MenuEntry> {
    let connect = store
        .connections
        .read(cx)
        .connectable()
        .map(|connection| {
            let client = connection.client();
            MenuEntry::action(
                format!("Connect {}", client.label()),
                ConnectClient { client },
            )
            .icon(IconName::Plus)
        })
        .collect::<Vec<_>>();
    std::iter::once(
        MenuEntry::action("Open AI agents page", Navigate { page: Page::Agents })
            .icon(IconName::Sparkle),
    )
    .chain(connect)
    .collect()
}

fn theme_entry(label: &'static str, mode: ThemeMode, current: ThemeMode) -> MenuEntry {
    MenuEntry::new(label, move |_, cx| {
        settings::update(cx, |settings| settings.appearance.theme = mode);
    })
    .checked(mode == current)
}

fn theme_menu(cx: &App) -> Vec<MenuEntry> {
    let current = cx.settings().appearance.theme;
    vec![
        theme_entry("Light", ThemeMode::Light, current),
        theme_entry("Dark", ThemeMode::Dark, current),
        theme_entry("Follow system", ThemeMode::System, current),
        MenuEntry::action("Select theme…", SelectTheme),
    ]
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

    fn pulse(mut self) -> Parts {
        self.items
            .push(Indicator::dot(Color::Error).pulsing().into_any_element());
        self
    }

    fn alert(mut self, content: impl Into<SharedString>) -> Parts {
        self.items.push(label(content, Color::Error));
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
            Phase::Flashing => (
                parts.icon(IconName::Loader, Color::ChromeMuted),
                "flashing".to_string(),
            ),
            Phase::Running { since, .. } => (
                parts.dot(Color::Success),
                format!("running since {}", live::Now::system().time_of(*since)),
            ),
            Phase::Cleaning => (
                parts.icon(IconName::Loader, Color::ChromeMuted),
                "cleaning".to_string(),
            ),
            Phase::Idle
            | Phase::Done { .. }
            | Phase::Stopped
            | Phase::BoardBack
            | Phase::Failed { .. } => return None,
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
            let parts = parts.dot(Color::Success).text(first.label());
            let parts = if first.path_in_label() {
                parts
            } else {
                parts.detail(first.short_path().to_string())
            };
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

fn recording(store: &Store, parts: Parts) -> Option<Vec<AnyElement>> {
    let now = store.recordings_now();
    let first = now.first()?;
    let elapsed = live::uptime(store.now.saturating_sub(first.since));
    let parts = parts.pulse();
    let parts = match now.len() {
        1 => parts
            .alert(format!(
                "Recording {}",
                store.board_label(Some(&first.board))
            ))
            .detail(format!(
                "{elapsed} · {}",
                espx_desktop::ui::bytes_text(first.bytes)
            )),
        count => parts
            .alert(format!("Recording {count} boards"))
            .detail(elapsed),
    };
    Some(parts.finish())
}

fn recording_item(
    store: &Store,
    parts: Parts,
    open: Option<PopoverKind>,
    popover: Option<AnyElement>,
) -> Option<Div> {
    let parts = recording(store, parts)?;
    Some(anchor(
        ContextMenu::new(
            "recording-menu",
            popover_item("recording-status", PopoverKind::Recording, open).children(parts),
        )
        .entries(recording_menu(store)),
        popover,
        Side::Right,
    ))
}

fn recording_menu(store: &Store) -> Vec<MenuEntry> {
    store
        .recordings_now()
        .into_iter()
        .map(|recording| {
            MenuEntry::action(
                format!(
                    "Stop recording {}",
                    store.board_label(Some(&recording.board))
                ),
                ToggleRecording {
                    board: recording.board.clone(),
                },
            )
            .icon(IconName::Stop)
            .color(Color::Error)
        })
        .chain(std::iter::once(
            MenuEntry::action(
                "Show recordings",
                Navigate {
                    page: Page::Recordings,
                },
            )
            .icon(IconName::Record),
        ))
        .collect()
}

fn update_item(detailed: bool, cx: &App) -> Option<ButtonLike> {
    let updater = Updater::global(cx)?;
    let version = updater.read(cx).status.ready()?.to_string();
    let parts = Parts::new(detailed)
        .icon(IconName::ArrowDown, Color::Accent)
        .text("Restart to update")
        .detail(version)
        .finish();
    Some(
        item("update")
            .children(parts)
            .on_click(dispatch(RestartToUpdate)),
    )
}

fn agent(store: &Store, parts: Parts, cx: &App) -> Vec<AnyElement> {
    let parts = parts.icon(IconName::Sparkle, Color::ChromeMuted);
    let connected: Vec<&str> = store
        .connections
        .read(cx)
        .connected()
        .map(|connection| connection.client().label())
        .collect();
    let parts = match connected.as_slice() {
        [] => parts.text("No agent connected"),
        [only] => parts.text(*only),
        several => parts.text(plural(several.len(), "agent", "agents")),
    };
    match store.live.activity.last() {
        _ if connected.is_empty() => parts,
        Some(entry) => parts.detail(format!(
            "last call {} {}",
            entry.tool,
            live::ago(entry.ts, store.now)
        )),
        None => parts.detail("connected"),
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
        let mut popover = self.popover;
        let mut popover_for = |kind: PopoverKind| {
            if open == Some(kind) {
                popover.take()
            } else {
                None
            }
        };
        let work = work(store, detailed, cx);
        let leading = h_flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap(px(1.))
            .child(anchor(
                ContextMenu::new(
                    "toolchain-menu",
                    popover_item("toolchain", PopoverKind::Toolchain, open)
                        .children(toolchain(store, Parts::new(detailed))),
                )
                .entries(toolchain_menu(store)),
                popover_for(PopoverKind::Toolchain),
                Side::Left,
            ))
            .child(
                item("problems")
                    .children(problems(store, Parts::new(detailed), cx))
                    .on_click(navigate(Page::Home)),
            )
            .when_some(work, |group, (page, parts)| {
                group.child(item("work").children(parts).on_click(navigate(page)))
            });
        let board_popover = popover_for(PopoverKind::Board);
        let agent_popover = popover_for(PopoverKind::Agents);
        let recording = recording_item(
            store,
            Parts::new(detailed),
            open,
            popover_for(PopoverKind::Recording),
        );
        let update = update_item(detailed, cx);
        let trailing =
            h_flex()
                .min_w_0()
                .overflow_hidden()
                .gap(px(1.))
                .children(update)
                .children(recording)
                .child(anchor(
                    ContextMenu::new(
                        "board-menu",
                        popover_item("board-status", PopoverKind::Board, open)
                            .children(board(store, Parts::new(detailed))),
                    )
                    .entries(board_menu(store)),
                    board_popover,
                    Side::Right,
                ))
                .when(show_agent, |group| {
                    group.child(anchor(
                        ContextMenu::new(
                            "agent-menu",
                            popover_item("agent-status", PopoverKind::Agents, open)
                                .children(agent(store, Parts::new(detailed), cx)),
                        )
                        .entries(agent_menu(store, cx)),
                        agent_popover,
                        Side::Right,
                    ))
                });
        h_flex()
            .h(HEIGHT)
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
            .child(theme_button(dark, cx))
    }
}

fn theme_button(dark: bool, cx: &App) -> ContextMenu {
    ContextMenu::new(
        "theme-menu",
        IconButton::new(
            "toggle-theme",
            if dark { IconName::Sun } else { IconName::Moon },
        )
        .color(Color::ChromeMuted)
        .on_click(dispatch(ToggleTheme)),
    )
    .entries(theme_menu(cx))
}
