use super::MemoryView;
use crate::watcher::Watcher;
use espx_core::boards::{self, PinRole};
use espx_core::gpio::PinState;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Direction, EmptyState, IconName, Indicator, Label, LabelSize, Page as PageLayout, PinGrid,
    PinHeader, PinKind, PinView, Popover, Section,
};
use gpui::Entity;
use std::collections::BTreeSet;

fn direction(pin: &PinState) -> Option<Direction> {
    if pin.is_output() {
        Some(Direction::Output)
    } else {
        pin.pad.input_enabled.then_some(Direction::Input)
    }
}

fn view(
    label: impl Into<SharedString>,
    pin: Option<&PinState>,
    gpio: u8,
    changed: bool,
) -> PinView {
    PinView::gpio(label.into(), gpio)
        .level(pin.map(PinState::shown_level))
        .direction(pin.and_then(direction))
        .function(
            pin.and_then(|pin| pin.label.clone())
                .map(SharedString::from),
        )
        .changed(changed)
}

fn details(pin: &PinState) -> Popover {
    let on = |value: bool| if value { "on" } else { "off" };
    let mono = |text: String| Label::new(text).mono().size(LabelSize::XSmall);
    Popover::new(format!("GPIO{}", pin.gpio))
        .leading(Indicator::dot(if pin.shown_level() {
            Color::Success
        } else {
            Color::Muted
        }))
        .description(format!(
            "{} · {}",
            if pin.shown_level() { "high" } else { "low" },
            if pin.is_output() { "output" } else { "input" }
        ))
        .row(
            "IO_MUX function",
            mono(format!(
                "{} ({})",
                pin.function,
                pin.label.clone().unwrap_or_else(|| "GPIO".into())
            )),
        )
        .row("Pull", mono(pin.pad.pull.label().to_string()))
        .row("Drive", mono(pin.pad.drive.to_string()))
        .row("Input enable", mono(on(pin.pad.input_enabled).to_string()))
        .row(
            "Output signal",
            mono(
                pin.signal
                    .clone()
                    .unwrap_or_else(|| "GPIO OUT register".into()),
            ),
        )
        .row(
            "Inputs from it",
            mono(if pin.inputs.is_empty() {
                "none".into()
            } else {
                pin.inputs.join(", ")
            }),
        )
        .row("IO_MUX_GPIO", mono(format!("{:#010x}", pin.io_mux_word)))
        .row("FUNC_OUT_SEL", mono(format!("{:#010x}", pin.out_sel_word)))
}

impl MemoryView {
    fn catalog(&self, cx: &App) -> Option<&'static boards::Board> {
        let store = self.store.read(cx);
        let board = self
            .board
            .as_deref()
            .and_then(|board| store.live.board(board))?;
        board.catalog().or_else(|| {
            store
                .projects
                .iter()
                .find(|opened| opened.binds(board))
                .and_then(|opened| opened.catalog)
        })
    }

    fn pick(cx: &Context<MemoryView>) -> impl Fn(u8, &mut Window, &mut App) + 'static {
        let weak = cx.weak_entity();
        move |gpio, _, cx| {
            weak.update(cx, |view, cx| {
                view.pin = if view.pin == Some(gpio) {
                    None
                } else {
                    Some(gpio)
                };
                cx.notify();
            })
            .ok();
        }
    }

    pub(super) fn pins_tab(&mut self, cx: &mut Context<MemoryView>) -> AnyElement {
        let watcher = match self.live_gate(cx) {
            Ok(watcher) => watcher,
            Err(blocked) => return blocked,
        };
        if !watcher.read(cx).reads_pins() {
            let chip = watcher.read(cx).chip.name;
            return PageLayout::new()
                .child(EmptyState::new(
                    IconName::Memory,
                    "Pins are not known for this chip yet",
                    format!("The app does not know the {chip}'s pin registers yet; the ESP32-C6 and ESP32-S3 are known. Its variables can still be read."),
                ))
                .into_any_element();
        }
        let status = self.live_status(&watcher, cx);
        let body = self.pins_body(&watcher, cx);
        PageLayout::new()
            .child(v_flex().gap(Spacing::XLarge.px()).child(status).child(body))
            .into_any_element()
    }

    fn pins_body(&self, watcher: &Entity<Watcher>, cx: &Context<MemoryView>) -> Div {
        let state = watcher.read(cx);
        if state.pins.is_empty() {
            return v_flex().child(
                Label::new("The pins show once the board has been read.")
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            );
        }
        let pins = &state.pins;
        let changed: &BTreeSet<u8> = &state.pins_changed;
        let find = |gpio: u8| pins.iter().find(|pin| pin.gpio == gpio);
        let popover = self.pin.and_then(find).map(details);
        let catalog = self.catalog(cx);
        let header = catalog
            .filter(|board| board.headers.len() >= 2)
            .map(|board| {
                let column = |index: usize| -> Vec<PinView> {
                    board.headers[index]
                        .pins
                        .iter()
                        .map(|pin| match pin.role {
                            PinRole::Gpio(gpio) => {
                                view(pin.label, find(gpio), gpio, changed.contains(&gpio))
                            }
                            PinRole::Power => PinView::fixed(pin.label, PinKind::Power),
                            PinRole::Ground => PinView::fixed(pin.label, PinKind::Ground),
                            PinRole::Other => PinView::fixed(pin.label, PinKind::Other),
                        })
                        .collect()
                };
                PinHeader::new("memory-header", board.name)
                    .left(column(0))
                    .right(column(1))
                    .selected(self.pin)
                    .on_pin(MemoryView::pick(cx))
            });
        let on_board = catalog.map(|board| {
            let mut wired = Vec::new();
            if let Some(led) = board.led {
                wired.push(view("LED", find(led), led, changed.contains(&led)));
            }
            wired.push(view(
                "BOOT",
                find(board.button),
                board.button,
                changed.contains(&board.button),
            ));
            PinGrid::new("memory-onboard")
                .columns(2)
                .pins(wired)
                .selected(self.pin)
                .on_pin(MemoryView::pick(cx))
        });
        let grid = PinGrid::new("memory-grid")
            .columns(if popover.is_some() && header.is_none() {
                2
            } else {
                4
            })
            .pins(pins.iter().map(|pin| {
                view(
                    format!("GPIO{}", pin.gpio),
                    Some(pin),
                    pin.gpio,
                    changed.contains(&pin.gpio),
                )
            }))
            .selected(self.pin)
            .on_pin(MemoryView::pick(cx));
        let (top, below) = match header {
            Some(header) => (header.into_any_element(), Some(grid)),
            None => (grid.into_any_element(), None),
        };
        v_flex()
            .gap(Spacing::XLarge.px())
            .child(
                h_flex()
                    .items_start()
                    .gap(Spacing::XLarge.px())
                    .child(div().flex_1().min_w_0().child(top))
                    .children(popover.map(|popover| div().flex_none().child(popover))),
            )
            .when_some(on_board, |column, on_board| {
                column
                    .child(Section::new("On the board").description(
                        "Wired to the board's LED and BOOT button. Press BOOT to see its pin change.",
                    ))
                    .child(div().max_w(px(420.)).child(on_board))
            })
            .when_some(below, |column, grid| {
                column
                    .child(
                        Section::new("Every GPIO")
                            .description("Click a pin to see its function, pad and registers."),
                    )
                    .child(grid)
            })
    }
}
