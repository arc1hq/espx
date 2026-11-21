use super::{prelude::*, Icon, IconName, IconSize, Label, LabelSize, Tag, Tooltip};
use gpui::Hsla;
use std::rc::Rc;

type PinHandler = Rc<dyn Fn(u8, &mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinKind {
    Gpio,
    Power,
    Ground,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Input,
    Output,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinView {
    pub label: SharedString,
    pub gpio: Option<u8>,
    pub kind: PinKind,
    pub level: Option<bool>,
    pub direction: Option<Direction>,
    pub function: Option<SharedString>,
    pub changed: bool,
}

impl PinView {
    pub fn gpio(label: impl Into<SharedString>, gpio: u8) -> PinView {
        PinView {
            label: label.into(),
            gpio: Some(gpio),
            kind: PinKind::Gpio,
            level: None,
            direction: None,
            function: None,
            changed: false,
        }
    }

    pub fn fixed(label: impl Into<SharedString>, kind: PinKind) -> PinView {
        PinView {
            label: label.into(),
            gpio: None,
            kind,
            level: None,
            direction: None,
            function: None,
            changed: false,
        }
    }

    #[must_use]
    pub fn level(mut self, level: Option<bool>) -> PinView {
        self.level = level;
        self
    }

    #[must_use]
    pub fn direction(mut self, direction: Option<Direction>) -> PinView {
        self.direction = direction;
        self
    }

    #[must_use]
    pub fn function(mut self, function: Option<SharedString>) -> PinView {
        self.function = function;
        self
    }

    #[must_use]
    pub fn changed(mut self, changed: bool) -> PinView {
        self.changed = changed;
        self
    }

    fn name(&self) -> SharedString {
        match self.gpio {
            Some(gpio) if self.label.as_ref() != format!("GPIO{gpio}") => {
                format!("{} · GPIO{gpio}", self.label).into()
            }
            _ => self.label.clone(),
        }
    }

    fn describe(&self) -> String {
        let level = match self.level {
            Some(true) => "high",
            Some(false) => "low",
            None => "not read",
        };
        let direction = match self.direction {
            Some(Direction::Output) => ", output",
            Some(Direction::Input) => ", input",
            None => "",
        };
        match self.kind {
            PinKind::Gpio => format!("{}: {level}{direction}", self.name()),
            PinKind::Power => format!("{}: power", self.label),
            PinKind::Ground => format!("{}: ground", self.label),
            PinKind::Other => self.label.to_string(),
        }
    }
}

fn pad(pin: &PinView, cx: &App) -> Div {
    let colors = cx.theme().colors();
    let status = cx.theme().status();
    let (fill, edge): (Hsla, Hsla) = match (pin.kind, pin.level) {
        (PinKind::Gpio, Some(true)) => (status.success, status.success),
        (PinKind::Gpio, Some(false)) => (colors.surface, colors.border_strong),
        (PinKind::Gpio, None) => (colors.surface, colors.border),
        (PinKind::Power, _) => (status.error.opacity(0.7), status.error),
        (PinKind::Ground, _) => (colors.text_muted, colors.text_muted),
        (PinKind::Other, _) => (colors.element_background, colors.border),
    };
    div()
        .flex_none()
        .size(px(PinHeader::PAD))
        .rounded_full()
        .bg(fill)
        .border_2()
        .border_color(if pin.changed {
            colors.border_focused
        } else {
            edge
        })
}

fn direction_icon(direction: Option<Direction>, facing_left: bool) -> Option<Icon> {
    let (name, color) = match direction? {
        Direction::Output if facing_left => (IconName::ArrowLeft, Color::Accent),
        Direction::Output => (IconName::ArrowRight, Color::Accent),
        Direction::Input if facing_left => (IconName::ArrowRight, Color::Muted),
        Direction::Input => (IconName::ArrowLeft, Color::Muted),
    };
    Some(Icon::new(name).size(IconSize::XSmall).color(color))
}

fn pin_row(
    index: usize,
    side: &'static str,
    pin: &PinView,
    selected: Option<u8>,
    handler: Option<&PinHandler>,
    cx: &App,
) -> AnyElement {
    let left = side == "left";
    let hover = cx.theme().colors().surface_subtle;
    let chosen = cx.theme().colors().ghost_element_selected;
    let is_selected = pin.gpio.is_some() && pin.gpio == selected;
    let name = Label::new(pin.name())
        .mono()
        .size(LabelSize::XSmall)
        .color(match pin.kind {
            PinKind::Gpio => Color::Default,
            PinKind::Power | PinKind::Ground | PinKind::Other => Color::Muted,
        });
    let tag = pin
        .function
        .clone()
        .map(|function| Tag::neutral(function).into_any_element());
    let arrow = direction_icon(pin.direction, left).map(IntoElement::into_any_element);
    let mut parts: Vec<AnyElement> = Vec::new();
    if left {
        parts.push(div().flex_1().into_any_element());
        parts.extend(tag);
        parts.extend(arrow);
        parts.push(name.into_any_element());
        parts.push(pad(pin, cx).into_any_element());
    } else {
        parts.push(pad(pin, cx).into_any_element());
        parts.push(name.into_any_element());
        parts.extend(arrow);
        parts.extend(tag);
        parts.push(div().flex_1().into_any_element());
    }
    let gpio = pin.gpio;
    h_flex()
        .id((side, index))
        .h(px(PinHeader::ROW))
        .px(Spacing::Small.px())
        .gap(Spacing::Small.px())
        .rounded(px(4.))
        .when(is_selected, |row| row.bg(chosen))
        .tooltip(Tooltip::text(pin.describe()))
        .when_some(gpio.zip(handler.cloned()), |row, (gpio, handler)| {
            row.cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(move |_, window, cx| handler(gpio, window, cx))
        })
        .children(parts)
        .into_any_element()
}

#[derive(IntoElement)]
pub struct PinHeader {
    id: ElementId,
    title: SharedString,
    left: Vec<PinView>,
    right: Vec<PinView>,
    selected: Option<u8>,
    on_pin: Option<PinHandler>,
}

impl PinHeader {
    const PAD: f32 = 12.;
    const ROW: f32 = 28.;
    const BODY: f32 = 132.;

    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> PinHeader {
        PinHeader {
            id: id.into(),
            title: title.into(),
            left: Vec::new(),
            right: Vec::new(),
            selected: None,
            on_pin: None,
        }
    }

    #[must_use]
    pub fn left(mut self, pins: impl IntoIterator<Item = PinView>) -> PinHeader {
        self.left.extend(pins);
        self
    }

    #[must_use]
    pub fn right(mut self, pins: impl IntoIterator<Item = PinView>) -> PinHeader {
        self.right.extend(pins);
        self
    }

    #[must_use]
    pub fn selected(mut self, gpio: Option<u8>) -> PinHeader {
        self.selected = gpio;
        self
    }

    #[must_use]
    pub fn on_pin(mut self, handler: impl Fn(u8, &mut Window, &mut App) + 'static) -> PinHeader {
        self.on_pin = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PinHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors().clone();
        let rows = self.left.len().max(self.right.len());
        let height = PinHeader::ROW * f32::from(u16::try_from(rows).unwrap_or(u16::MAX));
        let column = |side: &'static str, pins: &[PinView]| {
            v_flex()
                .flex_1()
                .min_w_0()
                .children(pins.iter().enumerate().map(|(index, pin)| {
                    pin_row(index, side, pin, self.selected, self.on_pin.as_ref(), cx)
                }))
        };
        let body = v_flex()
            .flex_none()
            .w(px(PinHeader::BODY))
            .h(px(height + 24.))
            .mt(px(-12.))
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(colors.border_strong)
            .bg(colors.surface_subtle)
            .child(
                div()
                    .mt(px(-1.))
                    .w(px(40.))
                    .h(px(14.))
                    .rounded_b(px(3.))
                    .border_1()
                    .border_color(colors.border_strong)
                    .bg(colors.element_background),
            )
            .child(div().flex_1())
            .child(
                div().px(Spacing::Medium.px()).child(
                    Label::new(self.title)
                        .size(LabelSize::XSmall)
                        .color(Color::Muted)
                        .text_center(),
                ),
            )
            .child(div().flex_1());
        h_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .items_start()
            .pt(Spacing::Large.px())
            .pb(Spacing::Large.px())
            .child(column("left", &self.left))
            .child(body)
            .child(column("right", &self.right))
    }
}

#[derive(IntoElement)]
pub struct PinGrid {
    id: ElementId,
    pins: Vec<PinView>,
    columns: usize,
    selected: Option<u8>,
    on_pin: Option<PinHandler>,
}

impl PinGrid {
    pub fn new(id: impl Into<ElementId>) -> PinGrid {
        PinGrid {
            id: id.into(),
            pins: Vec::new(),
            columns: 4,
            selected: None,
            on_pin: None,
        }
    }

    #[must_use]
    pub fn pins(mut self, pins: impl IntoIterator<Item = PinView>) -> PinGrid {
        self.pins.extend(pins);
        self
    }

    #[must_use]
    pub fn columns(mut self, columns: usize) -> PinGrid {
        self.columns = columns.max(1);
        self
    }

    #[must_use]
    pub fn selected(mut self, gpio: Option<u8>) -> PinGrid {
        self.selected = gpio;
        self
    }

    #[must_use]
    pub fn on_pin(mut self, handler: impl Fn(u8, &mut Window, &mut App) + 'static) -> PinGrid {
        self.on_pin = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PinGrid {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors().clone();
        let rows: Vec<Vec<PinView>> = self
            .pins
            .chunks(self.columns)
            .map(<[PinView]>::to_vec)
            .collect();
        let columns = self.columns;
        let cell = |index: usize, pin: &PinView| {
            let handler = self.on_pin.clone();
            let gpio = pin.gpio;
            let selected = gpio.is_some() && gpio == self.selected;
            let hover = colors.surface_subtle;
            h_flex()
                .id(("pin", index))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .h(px(34.))
                .px(Spacing::Medium.px())
                .gap(Spacing::Small.px())
                .rounded(px(6.))
                .border_1()
                .border_color(if pin.changed {
                    colors.border_focused
                } else {
                    colors.border
                })
                .when(selected, |cell| cell.bg(colors.ghost_element_selected))
                .tooltip(Tooltip::text(pin.describe()))
                .child(pad(pin, cx))
                .child(
                    Label::new(pin.name())
                        .mono()
                        .size(LabelSize::XSmall)
                        .truncate(),
                )
                .children(direction_icon(pin.direction, false))
                .child(div().flex_1())
                .children(pin.function.clone().map(Tag::neutral))
                .when_some(gpio.zip(handler), |cell, (gpio, handler)| {
                    cell.cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(move |_, window, cx| handler(gpio, window, cx))
                })
        };
        v_flex()
            .id(self.id)
            .w_full()
            .gap(Spacing::Small.px())
            .children(rows.iter().enumerate().map(|(row, pins)| {
                h_flex()
                    .w_full()
                    .gap(Spacing::Small.px())
                    .children(
                        pins.iter()
                            .enumerate()
                            .map(|(column, pin)| cell(row * columns + column, pin)),
                    )
                    .children((pins.len()..columns).map(|_| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(Spacing::Medium.px())
                            .border_1()
                            .border_color(gpui::transparent_black())
                    }))
            }))
    }
}
