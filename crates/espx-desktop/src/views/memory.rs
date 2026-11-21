mod firmware;

use super::{dispatch, OpenFolder};
use crate::live::{Opened, ProjectId};
use crate::session::Mode;
use crate::store::{Firmware, Store};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonStyle, EmptyState, Headline, IconName, Label, Page as PageLayout, Select,
    Tab, TabBar,
};
use firmware::Explorer;
use gpui::{Entity, Subscription};

pub struct MemoryView {
    store: Entity<Store>,
    project: Option<ProjectId>,
    board: Option<String>,
    explorer: Explorer,
    _store_changes: Subscription,
}

fn binds(opened: &Opened, board: &str) -> bool {
    opened
        .bound()
        .is_some_and(|bound| bound.eq_ignore_ascii_case(board))
}

impl MemoryView {
    pub fn new(store: Entity<Store>, cx: &mut Context<MemoryView>) -> MemoryView {
        let changes = cx.observe(&store, |_, _, cx| cx.notify());
        MemoryView {
            store,
            project: None,
            board: None,
            explorer: Explorer::new(cx),
            _store_changes: changes,
        }
    }

    fn board_for(store: &Store, project: ProjectId) -> Option<String> {
        let bound = store.project(project).and_then(Opened::bound);
        match bound.and_then(|bound| store.live.board(bound)) {
            Some(board) => Some(board.id.clone()),
            None if bound.is_none() && store.live.boards.len() == 1 => {
                store.live.boards.first().map(|board| board.id.clone())
            }
            None => None,
        }
    }

    fn project_for(store: &Store, board: &str) -> Option<ProjectId> {
        store
            .projects
            .iter()
            .find(|opened| binds(opened, board))
            .map(|opened| opened.id)
    }

    pub fn aim(
        &mut self,
        project: Option<ProjectId>,
        board: Option<String>,
        cx: &mut Context<MemoryView>,
    ) {
        let store = self.store.read(cx);
        let open = |id: ProjectId| store.project(id).map(|opened| opened.id);
        let (project, board) = match (project.and_then(open), board) {
            (Some(project), Some(board)) => (Some(project), Some(board)),
            (Some(project), None) => (Some(project), MemoryView::board_for(store, project)),
            (None, Some(board)) => (
                MemoryView::project_for(store, &board)
                    .or_else(|| self.project.and_then(open))
                    .or_else(|| store.projects.first().map(|opened| opened.id)),
                Some(board),
            ),
            (None, None) => {
                let project = self
                    .project
                    .and_then(open)
                    .or_else(|| store.projects.first().map(|opened| opened.id));
                let board = self
                    .board
                    .clone()
                    .filter(|board| store.live.board(board).is_some())
                    .or_else(|| project.and_then(|project| MemoryView::board_for(store, project)));
                (project, board)
            }
        };
        if project != self.project {
            self.explorer.reset(cx);
        }
        self.project = project;
        self.board = board;
        if let Some(project) = project {
            self.store
                .update(cx, |store, cx| store.inspect(project, cx));
        }
        cx.notify();
    }

    pub fn board(&self) -> Option<&str> {
        self.board.as_deref()
    }

    pub fn title(&self, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        let project = store.project(self.project?)?;
        let board = self
            .board
            .as_deref()
            .and_then(|board| store.live.board(board));
        Some(match board {
            Some(board) => format!("{} on {}", project.project.name, board.label()),
            None => project.project.name.clone(),
        })
    }

    fn header(&self, cx: &Context<MemoryView>) -> Div {
        let store = self.store.read(cx);
        let opened = self.project.and_then(|id| store.project(id));
        let project_select = store.projects.iter().fold(
            Select::new(
                "memory-project",
                opened.map_or_else(
                    || "No project".to_string(),
                    |opened| opened.project.name.clone(),
                ),
            ),
            |select, opened| {
                let id = opened.id;
                let weak = cx.weak_entity();
                select.option(
                    opened.project.name.clone(),
                    self.project == Some(id),
                    move |_, cx| {
                        weak.update(cx, |view, cx| view.aim(Some(id), None, cx))
                            .ok();
                    },
                )
            },
        );
        let board_label = self
            .board
            .as_deref()
            .and_then(|board| store.live.board(board))
            .map_or_else(|| "No board".to_string(), crate::live::Board::label);
        let board_select = store
            .live
            .boards
            .iter()
            .fold(Select::new("memory-board", board_label), |select, board| {
                let id = board.id.clone();
                let weak = cx.weak_entity();
                let project = self.project;
                select.option(
                    board.label(),
                    self.board
                        .as_deref()
                        .is_some_and(|chosen| chosen.eq_ignore_ascii_case(&board.id)),
                    move |_, cx| {
                        let id = id.clone();
                        weak.update(cx, |view, cx| view.aim(project, Some(id), cx))
                            .ok();
                    },
                )
            })
            .disabled(store.live.boards.is_empty());
        let detail = opened.map_or_else(
            || "Open a project to see what its firmware puts in flash and RAM.".to_string(),
            |opened| {
                opened
                    .project
                    .chip
                    .map_or_else(|| "Unknown chip".to_string(), |chip| chip.name.to_string())
            },
        );
        h_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pt(Spacing::XLarge.px())
            .pb(Spacing::Medium.px())
            .gap(Spacing::Medium.px())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(Spacing::XSmall.px())
                    .child(Headline::new(opened.map_or_else(
                        || "Memory".to_string(),
                        |opened| opened.project.name.clone(),
                    )))
                    .child(Label::new(detail).color(Color::Muted).truncate()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(Spacing::Small.px())
                    .child(project_select.disabled(store.projects.is_empty()))
                    .child(board_select),
            )
    }

    fn body(&mut self, cx: &mut Context<MemoryView>) -> AnyElement {
        let store = self.store.read(cx);
        let Some(project) = self.project.filter(|id| store.project(*id).is_some()) else {
            return blank(
                IconName::Memory,
                "No project open",
                "Open the project to see its firmware: what it puts in flash and RAM, by section, crate and symbol.",
                Button::new("memory-open", "Open folder…")
                    .icon(IconName::FolderOpen)
                    .on_click(dispatch(OpenFolder)),
            );
        };
        let building = store.session(project).is_some_and(|session| {
            let session = session.read(cx);
            session.mode == Mode::Build && session.phase.busy()
        });
        let rebuild = Button::new("memory-build", "Build")
            .icon(IconName::Wrench)
            .busy(building)
            .on_click(super::on_store(&self.store, move |store, cx| {
                store.start(project, Mode::Build, cx);
            }));
        match store.firmware(project).cloned() {
            None | Some(Firmware::Reading(None)) => PageLayout::new()
                .child(Label::new("Reading the firmware…").color(Color::Muted))
                .into_any_element(),
            Some(Firmware::NotBuilt) => blank(
                IconName::Wrench,
                "Not built yet",
                "Build the project once to see what its release build puts in flash and RAM.",
                rebuild.style(ButtonStyle::Filled),
            ),
            Some(Firmware::Failed(error)) => PageLayout::new()
                .child(
                    v_flex()
                        .gap(Spacing::Large.px())
                        .child(Banner::new(Severity::Error, error))
                        .child(div().child(rebuild)),
                )
                .into_any_element(),
            Some(Firmware::Reading(Some(built)) | Firmware::Ready(built)) => {
                self.firmware_tab(project, &built, rebuild, cx)
            }
        }
    }
}

fn blank(icon: IconName, title: &str, body: &str, action: Button) -> AnyElement {
    PageLayout::new()
        .child(
            v_flex()
                .items_center()
                .gap(Spacing::Large.px())
                .child(EmptyState::new(icon, title.to_string(), body.to_string()))
                .child(action),
        )
        .into_any_element()
}

impl Render for MemoryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<MemoryView>) -> impl IntoElement {
        let header = self.header(cx);
        let body = self.body(cx);
        v_flex()
            .size_full()
            .child(header)
            .child(
                TabBar::new().child(Tab::new("memory-tab-firmware", "Firmware").toggle_state(true)),
            )
            .child(
                div()
                    .id("memory-firmware-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}
