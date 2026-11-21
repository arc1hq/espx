use super::output::OutputView;
use super::{dispatch, navigate, ConfirmErase, InspectMemory, Page, ReadBoardInfo, ResetBoard};
use crate::live::{ago, Board, Now, Opened};
use crate::monitor::{BoardMonitor, Watching};
use crate::store::{BoardTask, Store};
use espx_core::boards;
use espx_core::config::Action;
use espx_core::espflash::BoardInfo;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, Details, EmptyState, Headline, Icon, IconName, IconSize,
    Indicator, InputEvent, InputField, KeyHint, Label, LabelSize, List, ListItem,
    Page as PageLayout, Section, StatusStrip, Tab, TabBar, Tag, TextInput,
};
use gpui::{actions, Entity, FocusHandle, Focusable, KeyBinding, Subscription, Task};

actions!(board, [CancelRename]);

const RENAME: &str = "BoardRename";
const RENAME_WIDTH: f32 = 280.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CancelRename, Some(RENAME))]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoardTab {
    Overview,
    Monitor,
}

struct Rename {
    input: Entity<TextInput>,
    error: Option<SharedString>,
    saving: Option<Task<gpui::Result<()>>>,
    _submitted: Subscription,
}

pub struct BoardView {
    focus: FocusHandle,
    store: Entity<Store>,
    board: String,
    tab: BoardTab,
    rename: Option<Rename>,
    output: Option<Entity<OutputView>>,
    send: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for BoardView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl BoardView {
    pub fn new(store: Entity<Store>, board: String, cx: &mut Context<BoardView>) -> BoardView {
        let send = cx.new(|cx| TextInput::new("Send a line to the board", cx));
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(&send, |view, _, event: &InputEvent, cx| {
                if let InputEvent::Submitted(line) = event {
                    view.send_line(line, cx);
                }
            }),
        ];
        BoardView {
            focus: cx.focus_handle(),
            store,
            board,
            tab: BoardTab::Overview,
            rename: None,
            output: None,
            send,
            _subscriptions: subscriptions,
        }
    }

    pub fn show_monitor(&mut self, cx: &mut Context<BoardView>) {
        self.tab = BoardTab::Monitor;
        let board = self.board.clone();
        self.store
            .update(cx, |store, cx| store.start_monitor(&board, cx));
        cx.notify();
    }

    fn show_overview(&mut self, cx: &mut Context<BoardView>) {
        self.tab = BoardTab::Overview;
        cx.notify();
    }

    fn monitor(&self, cx: &App) -> Option<Entity<BoardMonitor>> {
        self.store.read(cx).monitor(&self.board).cloned()
    }

    fn stop_monitor(&mut self, cx: &mut Context<BoardView>) {
        let board = self.board.clone();
        self.store
            .update(cx, |store, cx| store.stop_monitor(&board, cx));
    }

    fn send_line(&mut self, line: &SharedString, cx: &mut Context<BoardView>) {
        let Some(monitor) = self.monitor(cx) else {
            return;
        };
        if !matches!(monitor.read(cx).state, Watching::Live { .. }) {
            return;
        }
        monitor.update(cx, |monitor, cx| monitor.send(line, cx));
        self.send.update(cx, TextInput::clear);
    }

    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<BoardView>) {
        let current = self
            .store
            .read(cx)
            .live
            .board(&self.board)
            .and_then(|board| board.name.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("kitchen-c6", cx);
            input.set_text_selected(current, cx);
            input
        });
        let submitted = cx.subscribe_in(
            &input,
            window,
            |view, _, event: &InputEvent, window, cx| match event {
                InputEvent::Submitted(_) => view.save_rename(window, cx),
                InputEvent::Changed(_) => {
                    if let Some(rename) = view.rename.as_mut() {
                        rename.error = None;
                    }
                    cx.notify();
                }
            },
        );
        input.focus_handle(cx).focus(window, cx);
        self.rename = Some(Rename {
            input,
            error: None,
            saving: None,
            _submitted: submitted,
        });
        cx.notify();
    }

    fn save_rename(&mut self, window: &mut Window, cx: &mut Context<BoardView>) {
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        if rename.saving.is_some() {
            return;
        }
        let name = rename.input.read(cx).text().trim().to_string();
        let current = self
            .store
            .read(cx)
            .live
            .board(&self.board)
            .and_then(|board| board.name.clone());
        if name.is_empty() {
            rename.error = Some("Type a name, or press Escape to keep the current one.".into());
            cx.notify();
            return;
        }
        if current.as_deref() == Some(name.as_str()) {
            self.finish_rename(window, cx);
            return;
        }
        let board = self.board.clone();
        let saved = self
            .store
            .update(cx, |_, cx| Store::name_board(board, name, cx));
        rename.saving = Some(cx.spawn_in(window, async move |this, cx| {
            let result = saved.await;
            this.update_in(cx, |view, window, cx| match result {
                Ok(_) => view.finish_rename(window, cx),
                Err(error) => {
                    if let Some(rename) = view.rename.as_mut() {
                        rename.error = Some(
                            error
                                .downcast_ref::<espx_core::Error>()
                                .map_or_else(|| error.to_string(), crate::wording::error)
                                .into(),
                        );
                        rename.saving = None;
                    }
                    cx.notify();
                }
            })
        }));
        cx.notify();
    }

    fn cancel_rename(
        &mut self,
        _: &CancelRename,
        window: &mut Window,
        cx: &mut Context<BoardView>,
    ) {
        self.finish_rename(window, cx);
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<BoardView>) {
        self.rename = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn title(&self, board: &Board, cx: &Context<BoardView>) -> AnyElement {
        let Some(rename) = self.rename.as_ref() else {
            return h_flex()
                .gap(Spacing::Medium.px())
                .child(
                    div()
                        .id("board-title")
                        .cursor_pointer()
                        .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                            view.start_rename(window, cx);
                        }))
                        .child(Headline::new(board.label())),
                )
                .child(
                    Button::new("rename-board", "Rename")
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .icon(IconName::Pencil)
                        .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                            view.start_rename(window, cx);
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::new("board-memory", "Inspect memory")
                        .size(ButtonSize::Compact)
                        .icon(IconName::Memory)
                        .on_click(dispatch(InspectMemory {
                            project: None,
                            board: Some(board.id.clone()),
                        })),
                )
                .into_any_element();
        };
        let saving = rename.saving.is_some();
        let message = rename.error.clone().map_or_else(
            || {
                Label::new("Letters, digits, -, _ and ., up to 64 characters. Saved in ~/.espx/boards.toml, where the espx command-line tool reads names too.")
                    .size(LabelSize::Small)
                    .color(Color::Muted)
            },
            |error| Label::new(error).size(LabelSize::Small).color(Color::Error),
        );
        v_flex()
            .key_context(RENAME)
            .on_action(cx.listener(BoardView::cancel_rename))
            .gap(Spacing::Small.px())
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .child(
                        div()
                            .w(px(RENAME_WIDTH))
                            .child(InputField::new(&rename.input).icon(IconName::Pencil)),
                    )
                    .child(
                        Button::new("rename-save", if saving { "Saving…" } else { "Save" })
                            .style(ButtonStyle::Filled)
                            .size(ButtonSize::Large)
                            .disabled(saving)
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.save_rename(window, cx);
                            })),
                    )
                    .child(
                        Button::new("rename-cancel", "Cancel")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Large)
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.finish_rename(window, cx);
                            })),
                    ),
            )
            .child(message)
            .into_any_element()
    }

    fn header(&self, board: &Board, watching: bool, cx: &Context<BoardView>) -> Div {
        v_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pt(Spacing::XLarge.px())
            .pb(Spacing::Medium.px())
            .gap(Spacing::Small.px())
            .child(self.title(board, cx))
            .child(
                h_flex()
                    .gap(Spacing::Small.px())
                    .child(
                        Label::new(
                            board
                                .model
                                .map_or_else(|| board.interface(), str::to_string),
                        )
                        .color(Color::Muted),
                    )
                    .child(Label::new("·").color(Color::Disabled))
                    .child(Tag::new("connected", Severity::Success))
                    .when(watching, |row| {
                        row.child(Tag::new("monitoring", Severity::Info))
                    })
                    .when_some(
                        board
                            .holder
                            .as_deref()
                            .and_then(crate::wording::holder_name),
                        |row, holder| {
                            row.child(Tag::new(format!("in use by {holder}"), Severity::Warning))
                        },
                    ),
            )
    }

    fn tabs(&self, watching: bool, cx: &Context<BoardView>) -> TabBar {
        TabBar::new()
            .child(
                Tab::new("board-tab-overview", "Overview")
                    .toggle_state(self.tab == BoardTab::Overview)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.show_overview(cx))),
            )
            .child(
                h_flex()
                    .gap(px(2.))
                    .child(
                        Tab::new("board-tab-monitor", "Monitor")
                            .toggle_state(self.tab == BoardTab::Monitor)
                            .on_click(
                                cx.listener(|view, _: &ClickEvent, _, cx| view.show_monitor(cx)),
                            ),
                    )
                    .when(watching, |tab| tab.child(Indicator::dot(Color::Success))),
            )
    }

    fn overview(board: &Board, store: &Store, cx: &App) -> AnyElement {
        let bound: Vec<&Opened> = store
            .projects
            .iter()
            .filter(|opened| binds(opened, board))
            .collect();
        let banner = driver_banner(board);
        let details_section = if banner.is_some() {
            Section::new("Details")
        } else {
            Section::new("Details").first()
        };
        div()
            .id("board-overview")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                PageLayout::new()
                    .children(banner)
                    .child(details_section)
                    .child(details(board, store.now, &store.users(&board.id, cx)))
                    .children(pins(catalog(board, &bound)))
                    .children(board_info(
                        board,
                        store.info(&board.id),
                        store.board_tasks.get(&board.id).copied(),
                    ))
                    .child(Section::new("Actions").description(
                        "Reset restarts the firmware. Erase wipes the firmware and anything it stored.",
                    ))
                    .child(actions(board, store.board_tasks.get(&board.id).copied()))
                    .child(Section::new("Projects").when(bound.is_empty(), |section| {
                        section.description(
                            "No open project flashes this board. A project flashes the board its espx.toml names under [board], and its agents may only touch boards it allows.",
                        )
                    }))
                    .when(!bound.is_empty(), |page| {
                        page.child(List::new().children(bound.into_iter().map(|opened| {
                            ListItem::new(("bound", opened.id.0), opened.project.name.clone())
                                .description(format!(
                                    "Flashes here by default · agents may flash and reset: {}, erase: {}",
                                    allowed(opened, Action::Flash, board),
                                    allowed(opened, Action::Erase, board)
                                ))
                                .end_slot(
                                    Label::new(opened.chip())
                                        .mono()
                                        .size(LabelSize::Small)
                                        .color(Color::Muted),
                                )
                                .on_click(navigate(Page::Project(opened.id)))
                        })))
                    }),
            )
            .into_any_element()
    }

    fn monitor_status(
        board: &Board,
        monitor: Option<&BoardMonitor>,
        store: &Store,
        cx: &Context<BoardView>,
    ) -> StatusStrip {
        let spinner = || {
            Icon::new(IconName::Loader)
                .spinning()
                .size(IconSize::Small)
                .color(Color::Muted)
        };
        let resetting = store.board_tasks.get(&board.id).copied();
        let start = || {
            Button::new("monitor-start", "Start")
                .size(ButtonSize::Compact)
                .icon(IconName::Play)
                .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.show_monitor(cx)))
        };
        let state = monitor.map_or(&Watching::Stopped, |monitor| &monitor.state);
        match state {
            Watching::Starting => {
                StatusStrip::new(format!("Opening {}", board.port.path)).leading(spinner())
            }
            Watching::Stopping => StatusStrip::new("Stopping").leading(spinner()),
            Watching::Live { since, shared } => {
                let detail = if *shared {
                    "sharing the port with a project run"
                } else {
                    "reading the port, no reset"
                };
                StatusStrip::new(format!("Watching {}", board.label()))
                    .tone(Some(Severity::Success))
                    .leading(Indicator::dot(Color::Success))
                    .detail(format!(
                        "{detail} · since {}",
                        Now::system().time_of(*since)
                    ))
                    .end_slot(
                        h_flex()
                            .gap(px(6.))
                            .child(
                                Button::new(
                                    "monitor-reset",
                                    if resetting == Some(BoardTask::Reset) {
                                        "Resetting…"
                                    } else {
                                        "Reset"
                                    },
                                )
                                .size(ButtonSize::Compact)
                                .icon(IconName::Refresh)
                                .busy(resetting == Some(BoardTask::Reset))
                                .disabled(resetting.is_some())
                                .on_click(dispatch(ResetBoard {
                                    board: board.id.clone(),
                                })),
                            )
                            .child(
                                Button::new("monitor-stop", "Stop")
                                    .size(ButtonSize::Compact)
                                    .icon(IconName::Stop)
                                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                                        view.stop_monitor(cx);
                                    })),
                            ),
                    )
            }
            Watching::Stopped => {
                StatusStrip::new("Not watching. Start the monitor to see what the board prints.")
                    .leading(Indicator::idle())
                    .end_slot(start())
            }
            Watching::Failed(message) => StatusStrip::new(message.clone())
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                )
                .end_slot(start()),
        }
    }

    fn monitor_body(
        &self,
        monitor: Option<&BoardMonitor>,
        output: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let (Some(monitor), Some(output)) = (monitor, output) else {
            return PageLayout::new()
                .child(EmptyState::new(
                    IconName::Terminal,
                    "Watch the board",
                    "The monitor reads the board's serial port and shows what the firmware prints, without a project.",
                ))
                .into_any_element();
        };
        let live = matches!(monitor.state, Watching::Live { .. });
        v_flex()
            .flex_1()
            .min_h_0()
            .child(output)
            .when(live, |body| {
                body.child(
                    h_flex()
                        .flex_none()
                        .px(Spacing::Large.px())
                        .py(Spacing::Small.px())
                        .border_t_1()
                        .border_color(cx.theme().colors().border)
                        .child(
                            div().flex_1().child(
                                InputField::new(&self.send)
                                    .icon(IconName::Terminal)
                                    .end_slot(KeyHint::new("enter")),
                            ),
                        ),
                )
            })
            .into_any_element()
    }
}

impl Render for BoardView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<BoardView>) -> impl IntoElement {
        let monitor_handle = self.monitor(cx);
        let output = match (self.tab, &monitor_handle) {
            (BoardTab::Monitor, Some(monitor)) => {
                let monitor = monitor.read(cx);
                let console = monitor.console.clone();
                let recorder = matches!(monitor.state, Watching::Live { .. })
                    .then(|| super::output::recorder(self.store.read(cx), self.board.clone()));
                let output = OutputView::reuse(
                    &mut self.output,
                    &console,
                    "Waiting for the board to print something",
                    cx,
                );
                OutputView::set_recorder(self.output.as_ref(), recorder, cx);
                Some(output)
            }
            (BoardTab::Monitor | BoardTab::Overview, _) => None,
        };
        let cx: &Context<BoardView> = cx;
        let root = v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("BoardView");
        let store = self.store.read(cx);
        let Some(board) = store.live.board(&self.board) else {
            return root.child(no_board());
        };
        let monitor = monitor_handle.as_ref().map(|monitor| monitor.read(cx));
        let watching = monitor.is_some_and(|monitor| monitor.state.active());
        let body = match self.tab {
            BoardTab::Overview => BoardView::overview(board, store, cx),
            BoardTab::Monitor => v_flex()
                .flex_1()
                .min_h_0()
                .child(BoardView::monitor_status(board, monitor, store, cx))
                .child(self.monitor_body(monitor, output, cx))
                .into_any_element(),
        };
        root.child(self.header(board, watching, cx))
            .child(self.tabs(watching, cx))
            .child(body)
    }
}

pub fn no_board() -> PageLayout {
    PageLayout::new().child(EmptyState::new(
        IconName::Usb,
        "No board plugged in",
        "Connect an ESP32 dev board with a USB cable. espx notices it within a second, no setup needed.",
    ))
}

fn details(board: &Board, now: u64, users: &[String]) -> Details {
    let usb = board.port.usb.as_ref();
    let field = |value: Option<&String>| value.cloned().unwrap_or_else(|| "—".to_string());
    Details::new()
        .row("Board id", board.id.clone())
        .row("Port", board.port.path.clone())
        .row(
            "USB",
            usb.map_or_else(
                || "—".to_string(),
                |usb| format!("{:04X}:{:04X} · {}", usb.vid, usb.pid, board.interface()),
            ),
        )
        .text(
            "Manufacturer",
            field(usb.and_then(|usb| usb.manufacturer.as_ref())),
        )
        .text("Product", field(usb.and_then(|usb| usb.product.as_ref())))
        .text(
            "Model",
            board
                .model
                .map_or_else(|| "not identified from USB".to_string(), str::to_string),
        )
        .row(
            "Name",
            board.name.clone().unwrap_or_else(|| "—".to_string()),
        )
        .text(
            "In use by",
            if users.is_empty() {
                "nothing right now".to_string()
            } else {
                users.join(" · ")
            },
        )
        .text(
            "Last boot",
            board.boot.map_or_else(
                || "not seen yet; the monitor shows the next one".to_string(),
                |boot| format!("{} · {}", boot.reason.describe(), ago(boot.at, now)),
            ),
        )
}

fn actions(board: &Board, task: Option<BoardTask>) -> Div {
    h_flex()
        .gap(px(8.))
        .child(
            Button::new(
                "board-reset",
                if task == Some(BoardTask::Reset) {
                    "Resetting…"
                } else {
                    "Reset"
                },
            )
            .icon(IconName::Refresh)
            .busy(task == Some(BoardTask::Reset))
            .disabled(task.is_some())
            .on_click(dispatch(ResetBoard {
                board: board.id.clone(),
            })),
        )
        .child(
            Button::new(
                "board-erase",
                if task == Some(BoardTask::Erase) {
                    "Erasing…"
                } else {
                    "Erase flash…"
                },
            )
            .icon(IconName::Trash)
            .color(Color::Error)
            .busy(task == Some(BoardTask::Erase))
            .disabled(task.is_some())
            .on_click(dispatch(ConfirmErase {
                board: board.id.clone(),
            })),
        )
}

fn catalog(board: &Board, bound: &[&Opened]) -> Option<&'static boards::Board> {
    board
        .catalog()
        .or_else(|| bound.iter().find_map(|opened| opened.catalog))
}

fn pins(catalog: Option<&'static boards::Board>) -> Vec<AnyElement> {
    let Some(model) = catalog else {
        return Vec::new();
    };
    let led = model.led.map_or_else(
        || model.led_kind.to_string(),
        |pin| format!("GPIO{pin} · {}", model.led_kind),
    );
    let usb = model
        .usb
        .iter()
        .map(|usb| format!("{:04X}:{:04X}", usb.vid, usb.pid))
        .collect::<Vec<_>>()
        .join(", ");
    vec![
        Section::new("Pins")
            .description(format!(
                "The {} ({}) pins from espx's board catalog. Check them before driving a GPIO.",
                model.name, model.id
            ))
            .into_any_element(),
        Details::new()
            .text("LED", led)
            .text("Button", format!("GPIO{} · BOOT, active-low", model.button))
            .text(
                "UART",
                format!("TX GPIO{} · RX GPIO{}", model.uart_tx, model.uart_rx),
            )
            .row("USB", usb)
            .row("Guide", model.link)
            .into_any_element(),
    ]
}

fn board_info(
    board: &Board,
    info: Option<&Result<BoardInfo, String>>,
    task: Option<BoardTask>,
) -> Vec<AnyElement> {
    let reading = task == Some(BoardTask::Info);
    let section = Section::new("Board info")
        .description("What espflash board-info reads from the chip: revision, crystal, flash size and MAC. Reading it resets the board.")
        .end_slot(
            Button::new(
                "board-info",
                if reading {
                    "Reading…"
                } else if info.is_some() {
                    "Read again"
                } else {
                    "Read board info"
                },
            )
            .icon(IconName::Chip)
            .size(ButtonSize::Compact)
            .busy(reading)
            .disabled(task.is_some())
            .on_click(dispatch(ReadBoardInfo {
                board: board.id.clone(),
            })),
        );
    let field = |value: &Option<String>| value.clone().unwrap_or_else(|| "—".to_string());
    let body = match info {
        None => None,
        Some(Ok(info)) => Some(
            Details::new()
                .row("Chip", info.chip.clone())
                .row("Revision", field(&info.revision))
                .text("Crystal", field(&info.crystal))
                .row("Flash size", field(&info.flash_size))
                .text("Features", field(&info.features))
                .row("MAC", field(&info.mac))
                .into_any_element(),
        ),
        Some(Err(error)) => {
            Some(espx_desktop::ui::Banner::new(Severity::Error, error.clone()).into_any_element())
        }
    };
    std::iter::once(section.into_any_element())
        .chain(body)
        .collect()
}

fn driver_banner(board: &Board) -> Option<AnyElement> {
    let message = board.driver_warning()?;
    let page = board.driver_page().map(str::to_string);
    let banner = espx_desktop::ui::Banner::new(Severity::Warning, message)
        .title("Flashing will probably fail");
    Some(
        match page {
            Some(page) => banner.end_slot(
                Button::new("driver-page", "Get the driver")
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            ),
            None => banner,
        }
        .into_any_element(),
    )
}

fn binds(opened: &Opened, board: &Board) -> bool {
    opened.bound().is_some_and(|bound| {
        bound.eq_ignore_ascii_case(&board.id)
            || board.name.as_deref() == Some(bound)
            || bound == board.port.path
    })
}

fn allowed(opened: &Opened, action: Action, board: &Board) -> &'static str {
    match &opened.policy {
        Ok(policy) if policy.allows(action, &board.id) => "allowed",
        Ok(_) => "not allowed",
        Err(_) => "unreadable espx.toml",
    }
}
