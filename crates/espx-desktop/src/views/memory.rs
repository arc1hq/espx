mod firmware;
mod flash;
mod pins;
mod variables;

use super::{dispatch, navigate, OpenFolder, Page};
use crate::live::ProjectId;
use crate::session::{Mode, Phase};
use crate::store::SetupFor;
use crate::store::{Firmware, Store};
use crate::watcher::{Rate, Shown, Watcher, Watching};
use espx_core::chips::{self, Chip};
use espx_core::error::ErrorCode;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, EmptyState, IconName, Indicator, Label, LabelSize,
    Page as PageLayout, SegmentedControl, Select, Tab, TabBar,
};
use firmware::Explorer;
use flash::FlashTab;
use gpui::{Entity, Subscription};
use variables::Variables;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryTab {
    Firmware,
    Flash,
    Variables,
    Pins,
}

pub struct MemoryView {
    store: Entity<Store>,
    project: Option<ProjectId>,
    board: Option<String>,
    tab: MemoryTab,
    explorer: Explorer,
    flash: FlashTab,
    variables: Variables,
    pin: Option<u8>,
    visible: bool,
    watched: Option<(Entity<Watcher>, Subscription)>,
    _store_changes: Subscription,
}

impl MemoryView {
    pub fn new(store: Entity<Store>, cx: &mut Context<MemoryView>) -> MemoryView {
        let changes = cx.observe(&store, |view, _, cx| {
            view.sync(cx);
            cx.notify();
        });
        MemoryView {
            store,
            project: None,
            board: None,
            tab: MemoryTab::Firmware,
            explorer: Explorer::new(cx),
            flash: FlashTab::new(cx),
            variables: Variables::new(cx),
            pin: None,
            visible: false,
            watched: None,
            _store_changes: changes,
        }
    }

    fn chip(&self, cx: &App) -> Option<&'static Chip> {
        let store = self.store.read(cx);
        let board = self
            .board
            .as_deref()
            .and_then(|board| store.live.board(board));
        let project = self
            .project
            .and_then(|id| store.project(id))
            .and_then(|opened| opened.project.chip);
        board
            .and_then(|board| {
                board
                    .chip
                    .and_then(chips::named)
                    .or_else(|| board.catalog().and_then(|known| chips::find(known.chip)))
            })
            .or(project)
    }

    pub fn project(&self) -> Option<ProjectId> {
        self.project
    }

    pub fn hide(&mut self, cx: &mut Context<MemoryView>) {
        self.visible = false;
        self.sync(cx);
    }

    fn sync(&mut self, cx: &mut Context<MemoryView>) {
        let board = self
            .board
            .clone()
            .filter(|board| self.store.read(cx).live.board(board).is_some());
        let wanted = board.zip(self.chip(cx));
        let current = self
            .watched
            .as_ref()
            .map(|(watcher, _)| watcher.read(cx).board.0.to_ascii_lowercase());
        let same = wanted.as_ref().is_some_and(|(board, _)| {
            current.as_deref() == Some(board.to_ascii_lowercase().as_str())
        });
        if !same {
            if let Some((watcher, _)) = self.watched.take() {
                watcher.update(cx, |watcher, cx| watcher.show(Shown::Hidden, cx));
            }
            if let Some((board, chip)) = &wanted {
                let watcher = self
                    .store
                    .update(cx, |store, cx| store.watcher(board, chip, cx));
                let changes = cx.observe(&watcher, |_, _, cx| cx.notify());
                self.watched = Some((watcher, changes));
            }
        }
        let Some((watcher, _)) = &self.watched else {
            return;
        };
        let shown = match self.tab {
            _ if !self.visible => Shown::Hidden,
            MemoryTab::Variables => Shown::Values,
            MemoryTab::Pins => Shown::Pins,
            MemoryTab::Firmware | MemoryTab::Flash => Shown::Hidden,
        };
        let footprint = self
            .project
            .and_then(|id| self.store.read(cx).firmware(id))
            .and_then(Firmware::built)
            .cloned();
        let chip = wanted.map(|(_, chip)| chip);
        let probe_ready = self
            .store
            .read(cx)
            .toolchain
            .as_ref()
            .is_some_and(|toolchain| !toolchain.probe_missing());
        watcher.update(cx, |watcher, cx| {
            if probe_ready
                && matches!(
                    watcher.state,
                    Watching::Failed {
                        code: ErrorCode::ProbeMissing,
                        ..
                    }
                )
            {
                watcher.retry(cx);
            }
            if let Some(chip) = chip {
                watcher.set_chip(chip, cx);
            }
            if let Some(built) = &footprint {
                watcher.resolve(&built.footprint, cx);
            }
            watcher.show(shown, cx);
        });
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
            self.target(None, None, self.visible, cx);
        }
    }

    pub fn aim(
        &mut self,
        project: Option<ProjectId>,
        board: Option<String>,
        cx: &mut Context<MemoryView>,
    ) {
        self.target(project, board, true, cx);
    }

    fn target(
        &mut self,
        project: Option<ProjectId>,
        board: Option<String>,
        visible: bool,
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
            self.pin = None;
        }
        self.project = project;
        self.board = board;
        self.visible = visible;
        if let Some(project) = project.filter(|_| visible) {
            self.store
                .update(cx, |store, cx| store.inspect(project, cx));
        }
        self.sync(cx);
        cx.notify();
    }

    pub fn show(&mut self, tab: MemoryTab, cx: &mut Context<MemoryView>) {
        self.tab = tab;
        self.sync(cx);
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

impl MemoryView {
    fn live_gate(&self, cx: &Context<MemoryView>) -> Result<Entity<Watcher>, AnyElement> {
        let store = self.store.read(cx);
        let empty = |title: &str, body: &str| {
            PageLayout::new()
                .child(EmptyState::new(
                    IconName::Memory,
                    title.to_string(),
                    body.to_string(),
                ))
                .into_any_element()
        };
        if self
            .board
            .as_deref()
            .and_then(|board| store.live.board(board))
            .is_none()
        {
            return Err(empty(
                "No board plugged in",
                "Plug the board in by its own USB port to read its memory and pins while it runs.",
            ));
        }
        let Some(chip) = self.chip(cx) else {
            return Err(empty(
                "Which chip is this?",
                "The app cannot tell this board's chip. Pick its project above, or bind the project to the board.",
            ));
        };
        if !chip.usb_jtag {
            return Err(empty(
                "No built-in debug port",
                &format!("The {} has no built-in USB-JTAG, so its variables and pins need an external JTAG probe.", chip.name),
            ));
        }
        let Some((watcher, _)) = &self.watched else {
            return Err(empty("Starting…", ""));
        };
        let missing = store
            .toolchain
            .as_ref()
            .is_some_and(crate::live::Toolchain::probe_missing)
            || matches!(
                &watcher.read(cx).state,
                Watching::Failed {
                    code: ErrorCode::ProbeMissing,
                    ..
                }
            );
        if missing {
            let installing = matches!(store.setup, crate::live::Setup::Running(_))
                && store.setup_for == SetupFor::Probe;
            return Err(blank(
                None,
                IconName::Wrench,
                "Install probe-rs",
                "probe-rs reads the running board's memory and pins over the chip's own USB port, without stopping it.",
                Button::new("memory-install-probe", "Install probe-rs")
                    .style(ButtonStyle::Filled)
                    .busy(installing)
                    .on_click(super::on_store(&self.store, Store::install_probe)),
            ));
        }
        Ok(watcher.clone())
    }

    fn live_status(&self, watcher: &Entity<Watcher>, cx: &Context<MemoryView>) -> Div {
        let state = watcher.read(cx);
        let rate = Rate::ALL.iter().fold(
            SegmentedControl::new("memory-rate").size(ButtonSize::Compact),
            |control, rate| {
                let rate = *rate;
                let watcher = watcher.downgrade();
                control.option(rate.label(), state.rate == rate, move |_, _, cx| {
                    watcher
                        .update(cx, |watcher, cx| watcher.set_rate(rate, cx))
                        .ok();
                })
            },
        );
        let (dot, line) = match (&state.state, state.rate) {
            (_, Rate::Off) => (
                Color::Muted,
                "Not reading. Pick 1 Hz or 4 Hz to read the board.".to_string(),
            ),
            (Watching::Live, rate) => {
                let often = match rate {
                    Rate::Four => "four times a second",
                    Rate::One | Rate::Off => "once a second",
                };
                let line = if state.chip.reads_pause() {
                    format!(
                        "Reading over the board's USB-JTAG {often}. Each read pauses the {} for a moment, the pins for longer.",
                        state.chip.name
                    )
                } else {
                    format!("Reading over the board's USB-JTAG while it runs, {often}")
                };
                (Color::Success, line)
            }
            (Watching::Paused(_), _) => (Color::Warning, "Paused".to_string()),
            (Watching::Stopped, _)
                if self.tab == MemoryTab::Variables && state.watches.is_empty() =>
            {
                (Color::Muted, "Watch a static below to read it".to_string())
            }
            (Watching::Stopped, _) => (Color::Muted, "Not reading".to_string()),
            (Watching::Failed { .. }, _) => (Color::Error, "Stopped".to_string()),
        };
        let notice = match &state.state {
            Watching::Paused(holder) => {
                Some(Banner::new(Severity::Info, self.paused(holder, cx)).into_any_element())
            }
            Watching::Failed { message, .. } => {
                let watcher = watcher.downgrade();
                Some(
                    Banner::new(Severity::Error, message.clone())
                        .title("Could not read the board")
                        .end_slot(
                            Button::new("memory-live-retry", "Try again")
                                .size(ButtonSize::Compact)
                                .on_click(move |_, _, cx| {
                                    watcher.update(cx, Watcher::retry).ok();
                                }),
                        )
                        .into_any_element(),
                )
            }
            Watching::Live | Watching::Stopped => None,
        };
        v_flex()
            .gap(Spacing::Large.px())
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .child(Indicator::dot(dot))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Label::new(line).size(LabelSize::Small).truncate()),
                    )
                    .child(div().flex_none().child(rate)),
            )
            .children(notice)
    }

    fn paused(&self, holder: &str, cx: &App) -> String {
        let store = self.store.read(cx);
        let board = self.board.as_deref().unwrap_or_default();
        if let Some(project) = store.flashing(board, cx) {
            return format!(
                "Paused while {project} is flashed to the board. Reading resumes on the new firmware."
            );
        }
        let name = crate::wording::holder_name(holder).filter(|name| !name.is_empty());
        match name {
            Some(name) if holder == "espx flash" => {
                format!(
                    "Paused while {name} flashes the board. Reading resumes on the new firmware."
                )
            }
            Some(name) => {
                format!("Paused while {name} uses the board. Reading resumes when it is done.")
            }
            None if holder.is_empty() => {
                "Paused while another program uses the board. Reading resumes when it is done."
                    .to_string()
            }
            None => {
                "Paused while the app uses the board. Reading resumes when it is done.".to_string()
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
            MemoryTab::Variables => ("memory-variables-scroll", self.variables_tab(cx)),
            MemoryTab::Pins => ("memory-pins-scroll", self.pins_tab(cx)),
        };
        let tab = |id: &'static str,
                   label: &'static str,
                   tab: MemoryTab,
                   cx: &mut Context<MemoryView>| {
            Tab::new(id, label)
                .toggle_state(self.tab == tab)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.show(tab, cx);
                }))
        };
        let tabs = TabBar::new()
            .child(tab(
                "memory-tab-firmware",
                "Firmware",
                MemoryTab::Firmware,
                cx,
            ))
            .child(tab("memory-tab-flash", "Flash", MemoryTab::Flash, cx))
            .child(tab(
                "memory-tab-variables",
                "Variables",
                MemoryTab::Variables,
                cx,
            ))
            .child(tab("memory-tab-pins", "Pins", MemoryTab::Pins, cx));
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
