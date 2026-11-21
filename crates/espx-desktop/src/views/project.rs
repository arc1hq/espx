use super::output::{self, OutputView};
use super::{
    dispatch, mode_action, navigate, on_store, BuildProject, InspectMemory, Page, RunProject,
};
use crate::live::{Now, Opened, ProjectId};
use crate::session::{Mode, Phase, RunSession};
use crate::store::Store;
use espx_core::context::Context as ProjectContext;
use espx_core::Error;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Details, EmptyState, Icon, IconName, IconSize,
    Indicator, Label, LabelSize, Page as PageLayout, Section, StatusStrip, Tab, TabBar,
};
use gpui::{ClipboardItem, Entity, Subscription, Task};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProjectTab {
    Output,
    Problems,
    Details,
}

enum Facts {
    Loading,
    Ready(Box<ProjectContext>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Copy {
    Idle,
    Copying,
    Copied,
    Failed(String),
}

pub struct ProjectView {
    store: Entity<Store>,
    id: ProjectId,
    tab: ProjectTab,
    output: Option<Entity<OutputView>>,
    facts: Option<Facts>,
    copy: Copy,
    work: Vec<Task<gpui::Result<()>>>,
    _store_changes: Subscription,
}

impl ProjectView {
    pub fn new(store: Entity<Store>, id: ProjectId, cx: &mut Context<ProjectView>) -> ProjectView {
        let changes = cx.observe(&store, |_, _, cx| cx.notify());
        ProjectView {
            store,
            id,
            tab: ProjectTab::Output,
            output: None,
            facts: None,
            copy: Copy::Idle,
            work: Vec::new(),
            _store_changes: changes,
        }
    }

    fn select(&mut self, tab: ProjectTab, cx: &mut Context<ProjectView>) {
        self.tab = tab;
        if tab == ProjectTab::Details {
            self.gather(cx);
        }
        cx.notify();
    }

    fn dir(&self, cx: &App) -> Option<PathBuf> {
        self.store
            .read(cx)
            .project(self.id)
            .map(|opened| opened.project.dir.clone())
    }

    fn gather(&mut self, cx: &mut Context<ProjectView>) {
        let Some(dir) = self.dir(cx) else {
            return;
        };
        if self.facts.is_none() {
            self.facts = Some(Facts::Loading);
        }
        let gathered = Store::gather(dir, cx);
        self.work.retain(|task| !task.is_ready());
        self.work.push(cx.spawn(async move |view, cx| {
            let result = gathered.await;
            view.update(cx, |view, cx| {
                view.facts = Some(match result {
                    Ok(context) => Facts::Ready(Box::new(context)),
                    Err(error) => Facts::Failed(crate::wording::error(&error)),
                });
                cx.notify();
            })
        }));
    }

    fn copy_context(&mut self, cx: &mut Context<ProjectView>) {
        let Some(dir) = self.dir(cx) else {
            return;
        };
        self.copy = Copy::Copying;
        cx.notify();
        let markdown = Store::agent_context(dir, cx);
        self.work.push(cx.spawn(async move |view, cx| {
            let result: Result<String, Error> = markdown.await;
            view.update(cx, |view, cx| {
                view.copy = match result {
                    Ok(text) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        Copy::Copied
                    }
                    Err(error) => Copy::Failed(crate::wording::error(&error)),
                };
                cx.notify();
            })
        }));
    }

    fn status(opened: &Opened, session: Option<&RunSession>, store: &Store) -> StatusStrip {
        let board = store.live.boards.first().map(crate::live::Board::label);
        let phase = session.map_or(&Phase::Idle, |session| &session.phase);
        let mode = session.map_or(Mode::Run, |session| session.mode);
        let on = store.board_label(session.and_then(|session| session.board.as_deref()));
        let again = move |id: &'static str| {
            Button::new(id, format!("{} again", mode.verb()))
                .size(ButtonSize::Compact)
                .on_click(move |_, window, cx| {
                    window.dispatch_action(mode_action(mode), cx);
                })
        };
        match phase {
            Phase::Idle | Phase::Stopped => {
                let message = match (board, phase) {
                    (_, Phase::Stopped) => match mode {
                        Mode::Run => "Stopped. The board keeps running its firmware.".to_string(),
                        Mode::Build => "Build stopped.".to_string(),
                        Mode::Flash => "Stopped before flashing.".to_string(),
                        Mode::Clean => "Clean stopped.".to_string(),
                    },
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
            Phase::Flashing => StatusStrip::new(format!("Flashing {on}"))
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail("writing the firmware, then resetting the board"),
            Phase::Running { since } => StatusStrip::new(format!("Running on {on}"))
                .tone(Some(Severity::Success))
                .leading(Indicator::dot(Color::Success))
                .detail(format!("since {}", Now::system().time_of(*since))),
            Phase::Cleaning => StatusStrip::new("Cleaning")
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail("removing the build artifacts"),
            Phase::Done { summary } => StatusStrip::new(summary.clone())
                .tone(Some(Severity::Success))
                .leading(
                    Icon::new(IconName::CircleCheck)
                        .size(IconSize::Small)
                        .color(Color::Success),
                ),
            Phase::Failed { message, needs } => StatusStrip::new(message.clone())
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                )
                .when(needs.is_none(), |strip| strip.end_slot(again("retry-run"))),
            Phase::BoardBack => {
                StatusStrip::new(format!("{on} is back. {} again to flash it.", mode.verb()))
                    .leading(Indicator::dot(Color::Success))
                    .end_slot(again("board-back-run"))
            }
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
            .child(div().flex_1())
            .child(
                div().flex_none().pb(Spacing::XSmall.px()).child(
                    Button::new("project-memory", "Inspect memory")
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .icon(IconName::Memory)
                        .on_click(dispatch(InspectMemory {
                            project: Some(self.id),
                            board: None,
                        })),
                ),
            )
    }

    fn output(
        &mut self,
        session: Option<&Entity<RunSession>>,
        cx: &mut Context<ProjectView>,
    ) -> AnyElement {
        let Some(console) = session.map(|session| session.read(cx).console.clone()) else {
            return blank_output(cx);
        };
        if console.read(cx).is_empty() {
            return blank_output(cx);
        }
        let recorder = session
            .map(|session| session.read(cx))
            .filter(|session| matches!(session.phase, Phase::Running { .. }))
            .and_then(|session| session.board.clone())
            .map(|board| super::output::recorder(self.store.read(cx), board));
        let output = OutputView::reuse(
            &mut self.output,
            &console,
            "Nothing matches this filter",
            cx,
        );
        OutputView::set_recorder(self.output.as_ref(), recorder, cx);
        output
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

    fn details(&self, opened: &Opened, store: &Store, facts: Vec<AnyElement>) -> AnyElement {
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
                    .children(facts)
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

impl ProjectView {
    fn context(&self) -> Option<&ProjectContext> {
        match &self.facts {
            Some(Facts::Ready(context)) => Some(context),
            Some(Facts::Loading | Facts::Failed(_)) | None => None,
        }
    }

    fn crates(&self) -> Vec<AnyElement> {
        let context = match &self.facts {
            None | Some(Facts::Loading) => {
                return vec![Section::new("Crates")
                    .description("Reading Cargo.lock…")
                    .into_any_element()]
            }
            Some(Facts::Failed(error)) => {
                return vec![
                    Section::new("Crates").into_any_element(),
                    Banner::new(Severity::Error, error.clone()).into_any_element(),
                ]
            }
            Some(Facts::Ready(context)) => context,
        };
        let description = if context.locked {
            "The esp-rs crates Cargo.lock resolved."
        } else {
            "Not built yet, so these are the requirements in Cargo.toml; a build pins exact versions."
        };
        let details = context
            .crates
            .iter()
            .fold(Details::new(), |details, dependency| {
                details.row(dependency.name.clone(), dependency.version.clone())
            });
        let details = if context.hal_features.is_empty() {
            details
        } else {
            details.row("esp-hal features", context.hal_features.join(", "))
        };
        vec![
            Section::new("Crates")
                .description(description)
                .into_any_element(),
            details.into_any_element(),
        ]
    }

    fn examples(&self) -> Option<AnyElement> {
        let context = self.context()?;
        let section = Section::new("esp-hal examples");
        let section = match (context.hal(), context.examples.clone()) {
            (Some(hal), Some(url)) => section
                .description(format!(
                    "The examples of esp-hal {}, the version this project builds with, on GitHub.",
                    hal.version
                ))
                .end_slot(
                    Button::new("open-examples", "Open on GitHub")
                        .icon(IconName::ArrowUpRight)
                        .size(ButtonSize::Compact)
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                ),
            (None, _) | (Some(_), None) => section.description(
                "Build the project once to see the examples that match its esp-hal version.",
            ),
        };
        Some(section.into_any_element())
    }

    fn agent_context(&self, cx: &mut Context<ProjectView>) -> AnyElement {
        let label = match &self.copy {
            Copy::Idle | Copy::Failed(_) => "Copy agent context",
            Copy::Copying => "Copying…",
            Copy::Copied => "Copied",
        };
        v_flex()
            .child(
                Section::new("Agent context")
                    .description("The chip, board, crates, examples link and attached boards as markdown, for an agent that has no MCP connection.")
                    .end_slot(
                        Button::new("copy-context", label)
                            .icon(if self.copy == Copy::Copied {
                                IconName::Check
                            } else {
                                IconName::Sparkle
                            })
                            .size(ButtonSize::Compact)
                            .disabled(self.copy == Copy::Copying)
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.copy_context(cx);
                            })),
                    ),
            )
            .when_some(
                match &self.copy {
                    Copy::Failed(error) => Some(error.clone()),
                    Copy::Idle | Copy::Copying | Copy::Copied => None,
                },
                |column, error| column.child(Banner::new(Severity::Error, error)),
            )
            .into_any_element()
    }
}

impl Render for ProjectView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tab == ProjectTab::Details && self.facts.is_none() {
            self.gather(cx);
        }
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
                let mut facts = self.crates();
                facts.extend(self.examples());
                facts.push(self.agent_context(cx));
                let store = store_handle.read(cx);
                match store.project(self.id) {
                    Some(opened) => self.details(opened, store, facts),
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
                    Label::new("Run builds the project, flashes it to the board and shows what the firmware prints. Build only compiles it.")
                        .size(LabelSize::Small)
                        .color(Color::Muted)
                        .text_center(),
                )
                .child(
                    h_flex()
                        .mt(Spacing::Large.px())
                        .gap(Spacing::Small.px())
                        .child(
                            Button::new("blank-run", "Run")
                                .style(ButtonStyle::Filled)
                                .icon(IconName::Play)
                                .key_binding(RunProject)
                                .on_click(dispatch(RunProject)),
                        )
                        .child(
                            Button::new("blank-build", "Build")
                                .icon(IconName::Wrench)
                                .key_binding(BuildProject)
                                .on_click(dispatch(BuildProject)),
                        ),
                ),
        )
        .into_any_element()
}

fn board_line(opened: &Opened, store: &Store) -> String {
    opened.bound().map_or_else(
        || "none bound (set id under [board] in espx.toml)".to_string(),
        |id| match store.live.board(id) {
            Some(board) => format!("{} · plugged in on {}", board.label(), board.port.path),
            None => format!("{} · not plugged in", store.board_label(Some(id))),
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
