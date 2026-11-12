use super::{dispatch, navigate, on_store, NewProject, OpenFolder, Page};
use crate::live::{self, Opened, Setup, Toolchain};
use crate::session::{Phase, RunSession};
use crate::settings;
use crate::store::Store;
use crate::ui::prelude::*;
use crate::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Card, DropdownMenu, Headline, HeadlineSize, Icon,
    IconName, IconSize, Indicator, Label, LabelSize, MenuEntry, Page as PageLayout, Section,
};
use gpui::Entity;

#[derive(IntoElement)]
pub struct HomePage {
    store: Entity<Store>,
}

impl HomePage {
    pub fn new(store: Entity<Store>) -> HomePage {
        HomePage { store }
    }
}

#[derive(Clone, Copy)]
enum Step {
    Done,
    Busy,
    Waiting,
    Todo,
}

struct GuideRow {
    step: Step,
    title: SharedString,
    detail: SharedString,
    actions: Vec<AnyElement>,
}

impl GuideRow {
    fn new(
        step: Step,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> GuideRow {
        GuideRow {
            step,
            title: title.into(),
            detail: detail.into(),
            actions: Vec::new(),
        }
    }

    fn action(mut self, action: impl IntoElement) -> GuideRow {
        self.actions.push(action.into_any_element());
        self
    }

    fn render(self, cx: &App) -> Div {
        let colors = cx.theme().colors();
        let ring = || {
            div()
                .size(px(14.))
                .flex_none()
                .rounded_full()
                .border(px(1.5))
        };
        let marker = match self.step {
            Step::Done => h_flex()
                .size(px(14.))
                .flex_none()
                .justify_center()
                .rounded_full()
                .bg(cx.theme().status().success)
                .child(
                    Icon::new(IconName::Check)
                        .size(IconSize::XSmall)
                        .color(Color::Inverse),
                ),
            Step::Busy => ring().border_color(colors.text),
            Step::Waiting => ring().border_dashed().border_color(colors.text_placeholder),
            Step::Todo => ring().border_color(colors.border_strong),
        };
        h_flex()
            .gap(Spacing::Large.px())
            .px(Spacing::Large.px())
            .py(Spacing::Medium.px())
            .border_t_1()
            .border_color(colors.border)
            .child(marker)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(self.title).weight(FontWeight::MEDIUM).color(
                        if matches!(self.step, Step::Done) {
                            Color::Muted
                        } else {
                            Color::Default
                        },
                    ))
                    .child(
                        Label::new(self.detail)
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
            )
            .child(h_flex().flex_none().gap(px(6.)).children(self.actions))
    }
}

fn toolchain_row(store: &Store, handle: &Entity<Store>) -> GuideRow {
    match (&store.setup, &store.toolchain) {
        (Setup::Running(step), _) => GuideRow::new(
            Step::Busy,
            "Installing the toolchain",
            format!("{step}. This runs in the background, keep going."),
        ),
        (Setup::Failed(error), _) => {
            GuideRow::new(Step::Todo, "Toolchain setup failed", error.clone()).action(
                Button::new("retry-setup", "Try again")
                    .style(ButtonStyle::Filled)
                    .on_click(on_store(handle, Store::install)),
            )
        }
        (Setup::Idle, None) if store.checking_toolchain() => GuideRow::new(
            Step::Busy,
            "Checking the toolchain",
            "Looking for rustup, cargo and the pinned espflash tools.",
        ),
        (Setup::Idle, None) => GuideRow::new(
            Step::Todo,
            "Check the toolchain",
            "espx looks for rustup, cargo and the pinned espflash tools.",
        )
        .action(
            Button::new("check-now", "Check now")
                .style(ButtonStyle::Filled)
                .on_click(on_store(handle, Store::check_toolchain)),
        ),
        (Setup::Idle, Some(toolchain)) if toolchain.ready() => GuideRow::new(
            Step::Done,
            "Toolchain installed",
            "Pinned espflash, cargo-espflash and esp-generate in ~/.espx.",
        ),
        (Setup::Idle, Some(toolchain)) if !toolchain.has_rustup() => GuideRow::new(
            Step::Todo,
            "Install Rust",
            "espx needs rustup. Install it, then check again.",
        )
        .action(
            Button::new("check-again", "Check again")
                .on_click(on_store(handle, Store::check_toolchain)),
        )
        .action(
            Button::new("rustup", "Open rustup.rs")
                .style(ButtonStyle::Filled)
                .on_click(|_, _, cx| cx.open_url("https://rustup.rs")),
        ),
        (Setup::Idle, Some(toolchain)) => GuideRow::new(
            Step::Todo,
            "Install the toolchain",
            format!(
                "Missing {}. espx installs pinned versions into ~/.espx.",
                toolchain
                    .missing()
                    .iter()
                    .map(|check| check.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )
        .action(
            Button::new("install", "Install")
                .style(ButtonStyle::Filled)
                .on_click(on_store(handle, Store::install)),
        ),
    }
}

fn guide_rows(store: &Store, handle: &Entity<Store>) -> Vec<GuideRow> {
    let board = match store.live.boards.first() {
        Some(board) => GuideRow::new(
            Step::Done,
            format!("{} connected", board.label()),
            format!("{} on {}", board.interface(), board.port.path),
        ),
        None => GuideRow::new(
            Step::Waiting,
            "Plug in a board",
            "Connect any ESP32 dev board over USB. espx picks it up on its own.",
        ),
    };
    let project = match store.projects.first() {
        Some(opened) => GuideRow::new(
            Step::Done,
            "Project open",
            format!("{} is in your sidebar.", opened.project.name),
        ),
        None => GuideRow::new(
            Step::Todo,
            "Create or open a project",
            "Start one from esp-generate's template, or open a folder that has a Cargo.toml.",
        )
        .action(
            Button::new("guide-open", "Open folder")
                .icon(IconName::Folder)
                .on_click(dispatch(OpenFolder)),
        )
        .action(
            Button::new("guide-new", "New project")
                .style(ButtonStyle::Filled)
                .icon(IconName::Plus)
                .on_click(dispatch(NewProject)),
        ),
    };
    let agent = match store.live.activity.last() {
        Some(entry) => GuideRow::new(
            Step::Done,
            "Agent connected",
            format!(
                "Last call: {} ran {} {}.",
                entry.client,
                entry.tool,
                live::ago(entry.ts, store.now)
            ),
        ),
        None => GuideRow::new(
            Step::Todo,
            "Connect an AI agent",
            "Optional. Lets Claude Code, Cursor or Codex build, flash and read logs.",
        )
        .action(Button::new("guide-agents", "Connect").on_click(navigate(Page::Agents))),
    };
    vec![toolchain_row(store, handle), board, project, agent]
}

fn guide_header(
    done: [bool; 4],
    hide: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let colors = cx.theme().colors();
    h_flex()
        .justify_between()
        .px(Spacing::Large.px())
        .py(Spacing::Medium.px())
        .gap(Spacing::Large.px())
        .bg(colors.surface_subtle)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(Headline::new("Get started").size(HeadlineSize::Small))
                .child(
                    Label::new("Do these in any order. Nothing here is required to explore.")
                        .size(LabelSize::Small)
                        .color(Color::Placeholder),
                )
                .child(
                    h_flex()
                        .mt(Spacing::Small.px())
                        .gap(px(3.))
                        .children(done.map(|finished| {
                            div().w(px(18.)).h(px(3.)).rounded(px(2.)).bg(if finished {
                                colors.text
                            } else {
                                colors.border_strong
                            })
                        })),
                ),
        )
        .child(
            Button::new("hide-guide", "Hide")
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(hide),
        )
}

fn run_state(session: &RunSession, now: u64) -> (AnyElement, String) {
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
        Phase::Flashing { board } => (spinner(), format!("Flashing {board}")),
        Phase::Running { board, since } => (
            Indicator::dot(Color::Success).into_any_element(),
            format!(
                "Running on {board} · up {}",
                live::uptime(now.saturating_sub(*since))
            ),
        ),
        Phase::Stopped => (Indicator::idle().into_any_element(), "Stopped".to_string()),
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

fn project_card(opened: &Opened, store: &Store, handle: &Entity<Store>, cx: &App) -> Card {
    let bound = opened.bound().map_or_else(
        || "No board bound".to_string(),
        |id| {
            store.live.board(id).map_or_else(
                || format!("Bound to {id}"),
                |board| format!("Bound to {}", board.label()),
            )
        },
    );
    let state = store
        .session(opened.id)
        .map(|session| run_state(session.read(cx), store.now));
    Card::new(("project-card", opened.id.0))
        .on_click(navigate(Page::Project(opened.id)))
        .child(
            h_flex()
                .gap(Spacing::Small.px())
                .child(
                    Label::new(opened.project.name.clone())
                        .weight(FontWeight::MEDIUM)
                        .grow()
                        .truncate(),
                )
                .child(project_menu(opened, handle)),
        )
        .child(
            Label::new(opened.project.dir.display().to_string())
                .mono()
                .size(LabelSize::XSmall)
                .color(Color::Placeholder)
                .truncate(),
        )
        .child(
            div().mt(Spacing::Small.px()).child(
                Label::new(format!("{} · {bound}", opened.chip()))
                    .size(LabelSize::Small)
                    .color(Color::Muted)
                    .truncate(),
            ),
        )
        .when_some(state, |card, (glyph, text)| {
            card.child(
                h_flex()
                    .mt(Spacing::XSmall.px())
                    .gap(Spacing::Small.px())
                    .child(glyph)
                    .child(
                        Label::new(text)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                            .grow()
                            .truncate(),
                    ),
            )
        })
}

fn project_cards(store: &Store, handle: &Entity<Store>, cx: &App) -> Vec<AnyElement> {
    let mut cards: Vec<AnyElement> = store
        .projects
        .iter()
        .map(|opened| project_card(opened, store, handle, cx).into_any_element())
        .collect();
    cards.push(
        Card::new("new-card")
            .dashed()
            .on_click(dispatch(NewProject))
            .child(Icon::new(IconName::Plus).color(Color::Placeholder))
            .child(Label::new("New project").color(Color::Placeholder))
            .into_any_element(),
    );
    cards.push(
        Card::new("open-card")
            .dashed()
            .on_click(dispatch(OpenFolder))
            .child(Icon::new(IconName::Folder).color(Color::Placeholder))
            .child(Label::new("Open folder").color(Color::Placeholder))
            .into_any_element(),
    );
    cards
}

impl RenderOnce for HomePage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.store.clone();
        let store = self.store.read(cx);
        let done = [
            store.toolchain.as_ref().is_some_and(Toolchain::ready),
            !store.live.boards.is_empty(),
            !store.projects.is_empty(),
            !store.live.activity.is_empty(),
        ];
        let show_guide = cx.settings().layout.get_started && !done.iter().all(|finished| *finished);
        let border = cx.theme().colors().border;
        PageLayout::new()
            .child(Headline::new(if store.projects.is_empty() {
                "Welcome to espx"
            } else {
                "Welcome back"
            }))
            .child(
                div().mt(Spacing::XXSmall.px()).child(
                    Label::new("Build, flash and watch Rust firmware on ESP32 boards.")
                        .color(Color::Muted),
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
                page.child(
                    v_flex()
                        .mt(Spacing::XLarge.px())
                        .border_1()
                        .border_color(border)
                        .rounded(px(8.))
                        .overflow_hidden()
                        .child(guide_header(
                            done,
                            |_, _, cx| {
                                settings::update(cx, |settings| {
                                    settings.layout.get_started = false;
                                });
                            },
                            cx,
                        ))
                        .children(
                            guide_rows(store, &handle)
                                .into_iter()
                                .map(|row| row.render(cx)),
                        ),
                )
            })
            .child(Section::new("Projects"))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap(Spacing::Medium.px())
                    .children(project_cards(store, &handle, cx)),
            )
    }
}
