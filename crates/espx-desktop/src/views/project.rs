use super::output::{self, LevelFilter};
use super::{dispatch, navigate, on_store, Page, RunProject};
use crate::live::{Opened, ProjectId};
use crate::session::{Phase, RunSession};
use crate::store::Store;
use crate::ui::prelude::*;
use crate::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Details, EmptyState, Icon, IconName, IconSize,
    Indicator, Label, LabelSize, Page as PageLayout, Section, SegmentedControl, StatusStrip, Tab,
    TabBar,
};
use gpui::{Entity, ScrollHandle, Subscription};

const STICK: f32 = 48.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectTab {
    Output,
    Problems,
    Details,
}

pub struct ProjectView {
    store: Entity<Store>,
    id: ProjectId,
    tab: ProjectTab,
    filter: LevelFilter,
    scroll: ScrollHandle,
    seen: u64,
    _store_changes: Subscription,
}

impl ProjectView {
    pub fn new(store: Entity<Store>, id: ProjectId, cx: &mut Context<ProjectView>) -> ProjectView {
        let changes = cx.observe(&store, |_, _, cx| cx.notify());
        ProjectView {
            store,
            id,
            tab: ProjectTab::Output,
            filter: LevelFilter::All,
            scroll: ScrollHandle::new(),
            seen: 0,
            _store_changes: changes,
        }
    }

    fn select(&mut self, tab: ProjectTab, cx: &mut Context<ProjectView>) {
        self.tab = tab;
        cx.notify();
    }

    fn follow(&mut self, revision: u64, enabled: bool) {
        if revision == self.seen {
            return;
        }
        let offset = self.scroll.offset();
        let max = self.scroll.max_offset();
        let distance = max.height + offset.y;
        if enabled && (self.seen == 0 || distance < px(STICK)) {
            self.scroll.scroll_to_bottom();
        }
        self.seen = revision;
    }

    fn status(opened: &Opened, session: Option<&RunSession>, store: &Store) -> StatusStrip {
        let board = store.live.boards.first().map(crate::live::Board::label);
        let phase = session.map_or(&Phase::Idle, |session| &session.phase);
        match phase {
            Phase::Idle | Phase::Stopped => {
                let message = match (board, phase) {
                    (_, Phase::Stopped) => {
                        "Stopped. The board keeps running its firmware.".to_string()
                    }
                    (Some(board), _) => format!(
                        "Ready. Run builds {}, flashes it to {board} and shows what it prints here.",
                        opened.project.name
                    ),
                    (None, _) => "Ready to build. Plug in a board to flash it too.".to_string(),
                };
                StatusStrip::new(message).leading(Indicator::idle())
            }
            Phase::Building { crates, current } => StatusStrip::new("Building")
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail(format!("compiling {current} · {crates} crates")),
            Phase::Flashing { board } => StatusStrip::new(format!("Flashing {board}"))
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail("writing the firmware, then resetting the board"),
            Phase::Running { board, since } => StatusStrip::new(format!("Running on {board}"))
                .tone(Some(Severity::Success))
                .leading(Indicator::dot(Color::Success))
                .detail(format!("up {}", uptime(store.now.saturating_sub(*since)))),
            Phase::Failed { message, hint } => StatusStrip::new(message.clone())
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                )
                .when_some(hint.clone(), StatusStrip::detail)
                .end_slot(
                    Button::new("retry-run", "Try again")
                        .size(ButtonSize::Compact)
                        .on_click(dispatch(RunProject)),
                ),
        }
    }

    fn tabs(&self, session: Option<&RunSession>, cx: &Context<ProjectView>) -> TabBar {
        let problems = session.map_or(0, |session| session.problems.len());
        let errors = session.map_or(0, RunSession::errors);
        TabBar::new()
            .child(
                Tab::new("tab-output", "Output")
                    .toggle_state(self.tab == ProjectTab::Output)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                        view.select(ProjectTab::Output, cx);
                    })),
            )
            .child(
                Tab::new("tab-problems", "Problems")
                    .count(problems, errors > 0)
                    .toggle_state(self.tab == ProjectTab::Problems)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                        view.select(ProjectTab::Problems, cx);
                    })),
            )
            .child(
                Tab::new("tab-details", "Details")
                    .toggle_state(self.tab == ProjectTab::Details)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                        view.select(ProjectTab::Details, cx);
                    })),
            )
    }

    fn output(
        &mut self,
        session: Option<&Entity<RunSession>>,
        cx: &Context<ProjectView>,
    ) -> AnyElement {
        let Some(handle) = session.cloned() else {
            return blank_output(cx);
        };
        let session = handle.read(cx);
        if session.output.is_empty() {
            return blank_output(cx);
        }
        let revision = session.revision;
        let output_settings = &cx.settings().output;
        let start = output_settings.timestamps.then_some(session.started);
        let follow = output_settings.follow;
        let filter = self.filter;
        let entries: Vec<AnyElement> = session
            .output
            .iter()
            .filter(|entry| output::visible(entry, filter))
            .filter_map(|entry| output::entry(entry, start, cx))
            .collect();
        self.follow(revision, follow);
        let border = cx.theme().colors().border;
        let view = cx.entity().downgrade();
        let control = [
            ("All", LevelFilter::All),
            ("Warnings", LevelFilter::Warnings),
            ("Errors", LevelFilter::Errors),
        ]
        .into_iter()
        .fold(SegmentedControl::new("level"), |control, (label, value)| {
            let view = view.clone();
            control.option(label, filter == value, move |_, _, cx| {
                view.update(cx, |view, cx| {
                    view.filter = value;
                    cx.notify();
                })
                .ok();
            })
        });
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(8.))
                    .px(Spacing::Large.px())
                    .py(Spacing::XSmall.px())
                    .border_b_1()
                    .border_color(border)
                    .child(control)
                    .child(div().flex_1())
                    .child(
                        Button::new("clear-output", "Clear")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(move |_, _, cx| {
                                handle.update(cx, RunSession::clear_output);
                            }),
                    ),
            )
            .child(
                div()
                    .id("stream")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .pt(Spacing::XSmall.px())
                    .pb(Spacing::Medium.px())
                    .children(entries),
            )
            .into_any_element()
    }

    fn problems(session: Option<&RunSession>, cx: &App) -> AnyElement {
        let problems = session
            .map(|session| &session.problems)
            .filter(|problems| !problems.is_empty());
        let Some(problems) = problems else {
            return PageLayout::new()
                .child(EmptyState::new(
                    IconName::CircleCheck,
                    "No problems",
                    "Compiler errors and warnings, and panics from the board, show up here.",
                ))
                .into_any_element();
        };
        let border = cx.theme().colors().border;
        div()
            .id("problems")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(problems.iter().enumerate().map(|(index, problem)| {
                div()
                    .border_b_1()
                    .border_color(border)
                    .child(output::problem(index, problem))
            }))
            .into_any_element()
    }

    fn details(&self, opened: &Opened, store: &Store) -> AnyElement {
        let project = &opened.project;
        let dir = project.dir.clone();
        let id = self.id;
        div()
            .id("details")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                PageLayout::new()
                    .child(
                        Details::new()
                            .row("Folder", project.dir.display().to_string())
                            .row("Chip", opened.chip())
                            .row(
                                "Target",
                                project.target.clone().unwrap_or_else(|| "—".to_string()),
                            )
                            .row(
                                "Toolchain",
                                project.channel.clone().unwrap_or_else(|| "—".to_string()),
                            )
                            .row("Logging", if project.defmt { "defmt" } else { "text" })
                            .row("Board", board_line(opened, store))
                            .row("Agents", policy_line(opened)),
                    )
                    .when_some(opened.config.as_ref().err().cloned(), |page, error| {
                        page.child(Banner::new(Severity::Error, error))
                    })
                    .child(Section::new("Actions"))
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .child(
                                Button::new("reveal", "Show in Finder")
                                    .icon(IconName::Folder)
                                    .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                            )
                            .when_some(opened.bound().map(str::to_string), |actions, board| {
                                actions.child(
                                    Button::new("project-board", "Open board")
                                        .icon(IconName::Chip)
                                        .on_click(navigate(Page::Board(Some(board)))),
                                )
                            })
                            .child(Button::new("close-project", "Close project").on_click(
                                on_store(&self.store, move |store, cx| store.close_project(id, cx)),
                            )),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ProjectView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cx: &Context<Self> = cx;
        let store_handle = self.store.clone();
        let store = store_handle.read(cx);
        let Some(opened) = store.project(self.id) else {
            return v_flex().child(
                PageLayout::new()
                    .child(Label::new("This project is no longer open.").color(Color::Muted)),
            );
        };
        let session_handle = store.session(self.id).cloned();
        let session = session_handle.as_ref().map(|session| session.read(cx));
        let status = ProjectView::status(opened, session, store);
        let tabs = self.tabs(session, cx);
        let body = match self.tab {
            ProjectTab::Output => self.output(session_handle.as_ref(), cx),
            ProjectTab::Problems => {
                let session = session_handle.as_ref().map(|session| session.read(cx));
                ProjectView::problems(session, cx)
            }
            ProjectTab::Details => {
                let store = store_handle.read(cx);
                match store.project(self.id) {
                    Some(opened) => self.details(opened, store),
                    None => div().into_any_element(),
                }
            }
        };
        v_flex().size_full().child(status).child(tabs).child(body)
    }
}

fn blank_output(cx: &App) -> AnyElement {
    let tile = cx.theme().colors().element_background;
    h_flex()
        .flex_1()
        .justify_center()
        .child(
            v_flex()
                .max_w(px(340.))
                .items_center()
                .gap(px(4.))
                .child(
                    h_flex()
                        .size(px(32.))
                        .mb(Spacing::Medium.px())
                        .justify_center()
                        .rounded(px(8.))
                        .bg(tile)
                        .child(Icon::new(IconName::Terminal).size(IconSize::Large).color(Color::Muted)),
                )
                .child(Label::new("No output yet").weight(FontWeight::SEMIBOLD))
                .child(
                    Label::new("Run builds the project, flashes it to the board and shows what the firmware prints.")
                        .size(LabelSize::Small)
                        .color(Color::Muted)
                        .text_center(),
                )
                .child(
                    div().mt(Spacing::Large.px()).child(
                        Button::new("blank-run", "Run")
                            .style(ButtonStyle::Filled)
                            .icon(IconName::Play)
                            .key_hint("⌘R")
                            .on_click(dispatch(RunProject)),
                    ),
                ),
        )
        .into_any_element()
}

fn uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn board_line(opened: &Opened, store: &Store) -> String {
    opened.bound().map_or_else(
        || "none bound (set `[board] id` in espx.toml)".to_string(),
        |id| match store.live.board(id) {
            Some(board) => format!("{} · plugged in on {}", board.label(), board.port.path),
            None => format!("{id} · not plugged in"),
        },
    )
}

fn policy_line(opened: &Opened) -> String {
    match &opened.policy {
        Ok(policy) if policy.boards.is_empty() => "no boards allowed".to_string(),
        Ok(policy) => format!(
            "{} · flash {} · erase {}",
            policy.boards.join(", "),
            if policy.flash { "yes" } else { "no" },
            if policy.erase { "yes" } else { "no" }
        ),
        Err(error) => error.clone(),
    }
}
