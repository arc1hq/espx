use super::output::{self, OutputView};
use super::{dispatch, mode_action, navigate, on_store, BuildProject, Page, RunProject};
use crate::live::{uptime, Opened, ProjectId};
use crate::session::{Mode, Phase, RunSession};
use crate::store::Store;
use espx_core::context::Context as ProjectContext;
use espx_core::Error;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Details, Disclosure, EmptyState, Icon, IconButton,
    IconName, IconSize, Indicator, Label, LabelSize, List, ListItem, Page as PageLayout, Section,
    StatusStrip, Tab, TabBar,
};
use gpui::{ClipboardItem, Entity, Subscription, Task};
use std::path::{Path, PathBuf};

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
enum Fetch {
    Idle,
    Fetching,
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
    fetch: Fetch,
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
            fetch: Fetch::Idle,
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
                    Err(error) => Facts::Failed(error.to_string()),
                });
                cx.notify();
            })
        }));
    }

    fn fetch_examples(&mut self, cx: &mut Context<ProjectView>) {
        let Some(project) = self
            .store
            .read(cx)
            .project(self.id)
            .map(|opened| opened.project.clone())
        else {
            return;
        };
        if self.fetch == Fetch::Fetching {
            return;
        }
        self.fetch = Fetch::Fetching;
        cx.notify();
        let fetched = Store::fetch_examples(project, cx);
        self.work.push(cx.spawn(async move |view, cx| {
            let result = fetched.await;
            view.update(cx, |view, cx| {
                view.fetch = match result {
                    Ok(()) => Fetch::Idle,
                    Err(error) => Fetch::Failed(error.to_string()),
                };
                view.gather(cx);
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
                    Err(error) => Copy::Failed(error.to_string()),
                };
                cx.notify();
            })
        }));
    }

    fn status(opened: &Opened, session: Option<&RunSession>, store: &Store) -> StatusStrip {
        let board = store.live.boards.first().map(crate::live::Board::label);
        let phase = session.map_or(&Phase::Idle, |session| &session.phase);
        let mode = session.map_or(Mode::Run, |session| session.mode);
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
            Phase::Cleaning => StatusStrip::new("Cleaning")
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail("cargo clean: removing the build artifacts"),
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
                .when_some(
                    needs.as_ref().map(|needs| needs.message.clone()),
                    StatusStrip::detail,
                )
                .end_slot(
                    Button::new("retry-run", "Try again")
                        .size(ButtonSize::Compact)
                        .on_click(move |_, window, cx| {
                            window.dispatch_action(mode_action(mode), cx);
                        }),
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
        cx: &mut Context<ProjectView>,
    ) -> AnyElement {
        let Some(console) = session.map(|session| session.read(cx).console.clone()) else {
            return blank_output(cx);
        };
        if console.read(cx).is_empty() {
            return blank_output(cx);
        }
        OutputView::reuse(
            &mut self.output,
            &console,
            "Nothing matches this filter",
            cx,
        )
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
            "The esp-rs crates Cargo.lock resolved, as espx deps lists them."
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

    fn examples(&self, cx: &mut Context<ProjectView>) -> Vec<AnyElement> {
        let Some(context) = self.context() else {
            return Vec::new();
        };
        let examples = &context.examples;
        let Some(tag) = examples.tag.clone() else {
            return vec![
                Section::new("esp-hal examples")
                    .description("Examples match the exact esp-hal version in Cargo.lock. Build the project once to pin it.")
                    .into_any_element(),
            ];
        };
        let chip = context.chip.map_or("this chip", |chip| chip.name);
        let mut elements = Vec::new();
        if let (Some(files), Some(cache)) = (&examples.files, &examples.cache) {
            elements.push(
                    Section::new("esp-hal examples")
                        .description(format!(
                            "{} examples from {tag} that build for {chip}, as espx examples lists them. Click one to open it.",
                            files.len()
                        ))
                        .into_any_element(),
                );
            elements.push(
                Disclosure::new(
                    "examples-list",
                    format!("Show the {} examples", files.len()),
                )
                .child(example_list(files, cache))
                .into_any_element(),
            );
        } else {
            let fetching = self.fetch == Fetch::Fetching;
            elements.push(
                    Section::new("esp-hal examples")
                        .description(format!(
                            "The {tag} examples are not downloaded yet. espx fetches that release's source from GitHub once and keeps it in its cache."
                        ))
                        .end_slot(
                            Button::new(
                                "fetch-examples",
                                if fetching { "Downloading…" } else { "Download examples" },
                            )
                            .icon(IconName::ArrowDown)
                            .size(ButtonSize::Compact)
                            .disabled(fetching)
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                view.fetch_examples(cx);
                            })),
                        )
                        .into_any_element(),
                );
        }
        if let Fetch::Failed(error) = &self.fetch {
            elements.push(Banner::new(Severity::Error, error.clone()).into_any_element());
        }
        elements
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
                    .description("What espx context prints: the chip, board, crates, examples and attached boards as markdown, for an agent that has no MCP connection.")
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

fn example_list(files: &[String], cache: &Path) -> List {
    files
        .iter()
        .enumerate()
        .fold(List::new(), |list, (index, file)| {
            let path = cache.join(file);
            let reveal = path.clone();
            let title = file.strip_prefix("examples/").unwrap_or(file).to_string();
            list.child(
                ListItem::new(("example", index), title)
                    .single_line()
                    .end_slot(
                        IconButton::new(("reveal-example", index), IconName::FolderOpen)
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                    )
                    .on_click(move |_, _, cx| cx.open_with_system(&path)),
            )
        })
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
                facts.extend(self.examples(cx));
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
