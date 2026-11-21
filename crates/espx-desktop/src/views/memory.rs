mod firmware;
mod flash;

use super::{dispatch, navigate, OpenFolder, Page};
use crate::live::ProjectId;
use crate::session::{Mode, Phase};
use crate::store::{Firmware, Store};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, EmptyState, IconName, Label, Page as PageLayout,
    Select, Tab, TabBar,
};
use firmware::Explorer;
use flash::FlashTab;
use gpui::{Entity, Subscription};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryTab {
    Firmware,
    Flash,
}

pub struct MemoryView {
    store: Entity<Store>,
    project: Option<ProjectId>,
    board: Option<String>,
    tab: MemoryTab,
    explorer: Explorer,
    flash: FlashTab,
    _store_changes: Subscription,
}

impl MemoryView {
    pub fn new(store: Entity<Store>, cx: &mut Context<MemoryView>) -> MemoryView {
        let changes = cx.observe(&store, |_, _, cx| cx.notify());
        MemoryView {
            store,
            project: None,
            board: None,
            tab: MemoryTab::Firmware,
            explorer: Explorer::new(cx),
            flash: FlashTab::new(cx),
            _store_changes: changes,
        }
    }

    fn board_for(store: &Store, project: ProjectId) -> Option<String> {
        let opened = store.project(project)?;
        let boards = &store.live.boards;
        match boards.iter().find(|board| opened.binds(board)) {
            Some(board) => Some(board.id.clone()),
            None if opened.bound().is_none() && boards.len() == 1 => {
                boards.first().map(|board| board.id.clone())
            }
            None => None,
        }
    }

    fn project_for(store: &Store, board: &str) -> Option<ProjectId> {
        let board = store.live.board(board)?;
        store
            .projects
            .iter()
            .find(|opened| opened.binds(board))
            .map(|opened| opened.id)
    }

    pub fn forget(&mut self, project: ProjectId, cx: &mut Context<MemoryView>) {
        if self.project == Some(project) {
            self.project = None;
            self.board = None;
            self.aim(None, None, cx);
        }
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
        if board != self.board {
            self.flash.reset(cx);
        }
        self.project = project;
        self.board = board;
        if let Some(project) = project {
            self.store
                .update(cx, |store, cx| store.inspect(project, cx));
        }
        cx.notify();
    }

    pub fn show(&mut self, tab: MemoryTab, cx: &mut Context<MemoryView>) {
        self.tab = tab;
        cx.notify();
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
        h_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pt(Spacing::XLarge.px())
            .pb(Spacing::Large.px())
            .gap(Spacing::Small.px())
            .child(project_select.disabled(store.projects.is_empty()))
            .child(board_select)
    }

    fn body(&mut self, cx: &mut Context<MemoryView>) -> AnyElement {
        let store = self.store.read(cx);
        let Some(project) = self.project.filter(|id| store.project(*id).is_some()) else {
            return blank(
                None,
                IconName::Memory,
                "No project open",
                "Open the project to see its firmware: what it puts in flash and RAM, by section, crate and symbol.",
                Button::new("memory-open", "Open folder…")
                    .icon(IconName::FolderOpen)
                    .on_click(dispatch(OpenFolder)),
            );
        };
        let session = store.session(project).map(|session| session.read(cx));
        let busy = session.is_some_and(|session| session.phase.busy());
        let building = busy && session.is_some_and(|session| session.mode == Mode::Build);
        let rebuild = Button::new("memory-build", "Build")
            .icon(IconName::Wrench)
            .busy(building)
            .disabled(busy && !building)
            .on_click(super::on_store(&self.store, move |store, cx| {
                store.start(project, Mode::Build, cx);
            }));
        let failed = session.and_then(|session| {
            let Phase::Failed { message, .. } = &session.phase else {
                return None;
            };
            let compiled = session.mode == Mode::Build || session.errors() > 0;
            compiled.then(|| {
                Banner::new(Severity::Error, message.clone())
                    .title("The last build failed")
                    .end_slot(
                        Button::new("memory-problems", "Show problems")
                            .size(ButtonSize::Compact)
                            .on_click(navigate(Page::Project(project))),
                    )
                    .into_any_element()
            })
        });
        match store.firmware(project).cloned() {
            None | Some(Firmware::Reading(None)) => PageLayout::new()
                .child(Label::new("Reading the firmware…").color(Color::Muted))
                .into_any_element(),
            Some(Firmware::NotBuilt) => blank(
                failed,
                IconName::Wrench,
                "Not built yet",
                "Build the project once to see what its release build puts in flash and RAM.",
                rebuild.style(ButtonStyle::Filled),
            ),
            Some(Firmware::Failed(error)) => PageLayout::new()
                .child(
                    v_flex()
                        .gap(Spacing::Large.px())
                        .children(failed)
                        .child(Banner::new(Severity::Error, error))
                        .child(div().child(rebuild)),
                )
                .into_any_element(),
            Some(Firmware::Reading(Some(built)) | Firmware::Ready(built)) => {
                self.firmware_tab(project, &built, rebuild, failed, cx)
            }
        }
    }
}

fn blank(
    notice: Option<AnyElement>,
    icon: IconName,
    title: &str,
    body: &str,
    action: Button,
) -> AnyElement {
    PageLayout::new()
        .child(
            v_flex().gap(Spacing::Large.px()).children(notice).child(
                v_flex()
                    .items_center()
                    .gap(Spacing::Large.px())
                    .child(EmptyState::new(icon, title.to_string(), body.to_string()))
                    .child(action),
            ),
        )
        .into_any_element()
}

impl Render for MemoryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<MemoryView>) -> impl IntoElement {
        let header = self.header(cx);
        let (scroll, body) = match self.tab {
            MemoryTab::Firmware => ("memory-firmware-scroll", self.body(cx)),
            MemoryTab::Flash => ("memory-flash-scroll", self.flash_tab(cx)),
        };
        let tab = |id: &'static str,
                   label: &'static str,
                   tab: MemoryTab,
                   cx: &mut Context<MemoryView>| {
            Tab::new(id, label)
                .toggle_state(self.tab == tab)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.tab = tab;
                    cx.notify();
                }))
        };
        let tabs = TabBar::new()
            .child(tab(
                "memory-tab-firmware",
                "Firmware",
                MemoryTab::Firmware,
                cx,
            ))
            .child(tab("memory-tab-flash", "Flash", MemoryTab::Flash, cx));
        v_flex().size_full().child(header).child(tabs).child(
            div()
                .id(scroll)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        )
    }
}
