use super::{
    prelude::*, ClickHandler, Headline, HeadlineSize, Icon, IconName, IconSize, Label, LabelSize,
    Tooltip,
};
use gpui::{canvas, Bounds, Entity, Hsla, MouseButton, Pixels, Render, Stateful};
use std::cell::Cell;
use std::rc::Rc;

#[derive(IntoElement, Default)]
pub struct Page {
    children: Vec<AnyElement>,
}

impl Page {
    pub const MARGIN: Spacing = Spacing::XXLarge;
    pub const BOTTOM: Spacing = Spacing::Huge;
    pub const MAX_WIDTH: f32 = 960.;

    pub fn new() -> Page {
        Page::default()
    }
}

impl ParentElement for Page {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Page {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .px(Page::MARGIN.px())
            .pt(Page::MARGIN.px())
            .pb(Page::BOTTOM.px())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(Page::MAX_WIDTH))
                    .children(self.children),
            )
    }
}

#[derive(IntoElement)]
pub struct Section {
    title: SharedString,
    end_slot: Option<AnyElement>,
    description: Option<SharedString>,
    first: bool,
}

impl Section {
    pub fn new(title: impl Into<SharedString>) -> Section {
        Section {
            title: title.into(),
            end_slot: None,
            description: None,
            first: false,
        }
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> Section {
        self.end_slot = Some(end.into_any_element());
        self
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Section {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn first(mut self) -> Section {
        self.first = true;
        self
    }
}

impl RenderOnce for Section {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let described = self.description.is_some();
        h_flex()
            .when(!self.first, |section| section.mt(Spacing::XXLarge.px()))
            .mb(Spacing::Medium.px())
            .gap(Spacing::Large.px())
            .when(described, Styled::items_start)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .child(Headline::new(self.title).size(HeadlineSize::Small))
                    .when_some(self.description, |column, description| {
                        column.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                                .description(),
                        )
                    }),
            )
            .children(self.end_slot.map(|end| div().flex_none().child(end)))
    }
}

#[derive(IntoElement)]
pub struct Card {
    id: ElementId,
    dashed: bool,
    on_click: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

impl Card {
    pub fn new(id: impl Into<ElementId>) -> Card {
        Card {
            id: id.into(),
            dashed: false,
            on_click: None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn dashed(mut self) -> Card {
        self.dashed = true;
        self
    }
}

impl Clickable for Card {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl ParentElement for Card {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Card {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let hover = colors.border_strong;
        v_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .min_h(px(64.))
            .gap(px(2.))
            .px(Spacing::Large.px())
            .py(Spacing::Large.px())
            .border_1()
            .border_color(colors.border)
            .rounded(px(8.))
            .when(self.dashed, |card| {
                card.border_dashed()
                    .h_flex()
                    .justify_center()
                    .gap(Spacing::Small.px())
            })
            .when_some(self.on_click, |card, handler| {
                card.cursor_pointer()
                    .hover(move |style| style.border_color(hover))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .children(self.children)
    }
}

#[derive(IntoElement)]
pub struct Banner {
    severity: Severity,
    title: Option<SharedString>,
    message: SharedString,
    below: Option<AnyElement>,
    end_slot: Option<AnyElement>,
}

impl Banner {
    pub fn new(severity: Severity, message: impl Into<SharedString>) -> Banner {
        Banner {
            severity,
            title: None,
            message: message.into(),
            below: None,
            end_slot: None,
        }
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Banner {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn below(mut self, below: impl IntoElement) -> Banner {
        self.below = Some(below.into_any_element());
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> Banner {
        self.end_slot = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for Banner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rich = self.title.is_some() || self.below.is_some();
        h_flex()
            .mt(Spacing::Large.px())
            .gap(Spacing::Medium.px())
            .when(rich, |banner| banner.items_start().py(Spacing::Medium.px()))
            .when(!rich, |banner| banner.py(Spacing::Small.px()))
            .px(Spacing::Large.px())
            .rounded(px(6.))
            .bg(self.severity.background(cx))
            .child(
                div().flex_none().when(rich, |icon| icon.pt(px(1.))).child(
                    Icon::new(self.severity.icon())
                        .size(IconSize::Medium)
                        .color(self.severity.color()),
                ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .children(self.title.map(|title| {
                        Label::new(title)
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM)
                    }))
                    .child(
                        Label::new(self.message)
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .children(
                        self.below
                            .map(|below| div().mt(Spacing::Small.px()).child(below)),
                    ),
            )
            .children(self.end_slot.map(|end| div().flex_none().child(end)))
    }
}

#[derive(IntoElement)]
pub struct Callout {
    severity: Severity,
    title: SharedString,
    detail: Option<SharedString>,
    leading: Option<AnyElement>,
    end_slot: Option<AnyElement>,
}

impl Callout {
    pub fn new(severity: Severity, title: impl Into<SharedString>) -> Callout {
        Callout {
            severity,
            title: title.into(),
            detail: None,
            leading: None,
            end_slot: None,
        }
    }

    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Callout {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn leading(mut self, leading: impl IntoElement) -> Callout {
        self.leading = Some(leading.into_any_element());
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> Callout {
        self.end_slot = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for Callout {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tone = self.severity.color().color(cx);
        let leading = self.leading.unwrap_or_else(|| {
            Icon::new(self.severity.icon())
                .size(IconSize::Small)
                .color(self.severity.color())
                .into_any_element()
        });
        h_flex()
            .items_start()
            .gap(Spacing::Medium.px())
            .px(Spacing::Large.px())
            .py(Spacing::Medium.px())
            .rounded(px(6.))
            .border_1()
            .border_color(tone.opacity(0.25))
            .bg(self.severity.background(cx))
            .child(div().flex_none().pt(px(3.)).child(leading))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .child(Label::new(self.title).size(LabelSize::Small))
                    .when_some(self.detail, |column, detail| {
                        column.child(
                            Label::new(detail)
                                .mono()
                                .size(LabelSize::XSmall)
                                .color(Color::Muted)
                                .truncate(),
                        )
                    }),
            )
            .children(self.end_slot.map(|end| div().flex_none().child(end)))
    }
}

#[derive(IntoElement)]
pub struct EmptyState {
    icon: IconName,
    title: SharedString,
    body: SharedString,
}

impl EmptyState {
    pub fn new(
        icon: IconName,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
    ) -> EmptyState {
        EmptyState {
            icon,
            title: title.into(),
            body: body.into(),
        }
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tile = cx.theme().colors().element_background;
        h_flex().w_full().min_h(px(220.)).justify_center().child(
            v_flex()
                .max_w(px(340.))
                .items_center()
                .child(
                    h_flex()
                        .size(px(32.))
                        .justify_center()
                        .rounded(px(8.))
                        .bg(tile)
                        .child(
                            Icon::new(self.icon)
                                .size(IconSize::Large)
                                .color(Color::Muted),
                        ),
                )
                .child(
                    div()
                        .mt(Spacing::Large.px())
                        .mb(Spacing::XXSmall.px())
                        .child(Headline::new(self.title).size(HeadlineSize::Small)),
                )
                .child(Label::new(self.body).color(Color::Muted).text_center()),
        )
    }
}

#[derive(IntoElement)]
pub struct Tab {
    id: ElementId,
    label: SharedString,
    selected: bool,
    count: Option<(usize, bool)>,
    on_click: Option<ClickHandler>,
}

impl Tab {
    pub const PADDING: Spacing = Spacing::Medium;

    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Tab {
        Tab {
            id: id.into(),
            label: label.into(),
            selected: false,
            count: None,
            on_click: None,
        }
    }

    #[must_use]
    pub fn count(mut self, count: usize, alarming: bool) -> Tab {
        self.count = (count > 0).then_some((count, alarming));
        self
    }
}

impl Toggleable for Tab {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl Clickable for Tab {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Tab {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let underline = if self.selected {
            colors.text
        } else {
            gpui::transparent_black()
        };
        h_flex()
            .id(self.id)
            .h(px(30.))
            .px(Tab::PADDING.px())
            .gap(px(6.))
            .border_b(px(1.5))
            .border_color(underline)
            .cursor_pointer()
            .when_some(self.on_click, |tab, handler| {
                tab.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(
                Label::new(self.label)
                    .size(LabelSize::Small)
                    .weight(FontWeight::MEDIUM)
                    .color(if self.selected {
                        Color::Default
                    } else {
                        Color::Placeholder
                    }),
            )
            .when_some(self.count, |tab, (count, alarming)| {
                tab.child(if alarming {
                    super::Tag::new(count.to_string(), Severity::Error).strong()
                } else {
                    super::Tag::neutral(count.to_string())
                })
            })
    }
}

#[derive(IntoElement, Default)]
pub struct TabBar {
    tabs: Vec<AnyElement>,
}

impl TabBar {
    pub fn new() -> TabBar {
        TabBar::default()
    }
}

impl ParentElement for TabBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.tabs.extend(elements);
    }
}

impl RenderOnce for TabBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .flex_none()
            .gap(px(2.))
            .px(Page::MARGIN.px() - Tab::PADDING.px())
            .pt(Spacing::XSmall.px())
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .children(self.tabs)
    }
}

#[derive(IntoElement)]
pub struct ProgressBar {
    fraction: f32,
}

impl ProgressBar {
    pub fn new(fraction: f32) -> ProgressBar {
        ProgressBar {
            fraction: fraction.clamp(0., 1.),
        }
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        div()
            .w_full()
            .h(px(2.))
            .flex_none()
            .bg(colors.border)
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(self.fraction))
                    .bg(colors.text),
            )
    }
}

#[derive(IntoElement)]
pub struct StatusStrip {
    tone: Option<Severity>,
    leading: Option<AnyElement>,
    message: SharedString,
    detail: Option<SharedString>,
    progress: Option<f32>,
    end_slot: Option<AnyElement>,
}

impl StatusStrip {
    pub fn new(message: impl Into<SharedString>) -> StatusStrip {
        StatusStrip {
            tone: None,
            leading: None,
            message: message.into(),
            detail: None,
            progress: None,
            end_slot: None,
        }
    }

    #[must_use]
    pub fn tone(mut self, tone: Option<Severity>) -> StatusStrip {
        self.tone = tone;
        self
    }

    #[must_use]
    pub fn leading(mut self, leading: impl IntoElement) -> StatusStrip {
        self.leading = Some(leading.into_any_element());
        self
    }

    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> StatusStrip {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn progress(mut self, progress: Option<f32>) -> StatusStrip {
        self.progress = progress;
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> StatusStrip {
        self.end_slot = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for StatusStrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let (background, border) = match self.tone {
            Some(tone) => (tone.background(cx), tone.color().color(cx).opacity(0.25)),
            None => (colors.surface_subtle, colors.border),
        };
        v_flex()
            .flex_none()
            .mx(Page::MARGIN.px())
            .mt(Spacing::Large.px())
            .mb(Spacing::Medium.px())
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(background)
            .overflow_hidden()
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .px(Spacing::Large.px())
                    .py(Spacing::Small.px())
                    .children(self.leading)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .gap(px(8.))
                            .child(Label::new(self.message).truncate())
                            .when_some(self.detail, |row, detail| {
                                row.child(
                                    Label::new(detail)
                                        .size(LabelSize::XSmall)
                                        .color(Color::Placeholder)
                                        .truncate()
                                        .grow(),
                                )
                            }),
                    )
                    .children(self.end_slot.map(|end| div().flex_none().child(end))),
            )
            .when_some(self.progress, |strip, progress| {
                strip.child(ProgressBar::new(progress))
            })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub at: f32,
    pub tone: Option<Severity>,
    pub label: SharedString,
}

impl Mark {
    pub fn new(at: f32, label: impl Into<SharedString>) -> Mark {
        Mark {
            at: at.clamp(0., 1.),
            tone: None,
            label: label.into(),
        }
    }

    #[must_use]
    pub fn tone(mut self, tone: Option<Severity>) -> Mark {
        self.tone = tone;
        self
    }
}

type MarkHandler = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;
type SeekHandler = Rc<dyn Fn(f32, &mut Window, &mut App) + 'static>;

pub fn part_of(total: u64, fraction: f32) -> u64 {
    let wanted = f64::from(fraction.clamp(0., 1.)) * total as f64;
    let (mut low, mut high) = (0, total);
    while low < high {
        let middle = low + (high - low) / 2;
        if (middle as f64) < wanted {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

pub fn clock_of(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

#[derive(Clone)]
struct Scrubbing;

impl Render for Scrubbing {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Scrubbing>) -> impl IntoElement {
        gpui::Empty
    }
}

#[derive(Default)]
struct Scrub {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    hover: Option<f32>,
    held: Option<f32>,
}

impl Scrub {
    fn at(&self, x: Pixels) -> f32 {
        let bounds = self.bounds.get();
        if bounds.size.width <= px(0.) {
            return 0.;
        }
        ((x - bounds.left()) / bounds.size.width).clamp(0., 1.)
    }
}

#[derive(IntoElement)]
pub struct Timeline {
    id: ElementId,
    marks: Vec<Mark>,
    playhead: Option<f32>,
    duration: u64,
    on_mark: Option<MarkHandler>,
    on_seek: Option<SeekHandler>,
}

impl Timeline {
    const HEIGHT: f32 = 24.;
    const TRACK: f32 = 4.;
    const MARK: f32 = 14.;
    const KNOB: f32 = 12.;

    pub fn new(id: impl Into<ElementId>) -> Timeline {
        Timeline {
            id: id.into(),
            marks: Vec::new(),
            playhead: None,
            duration: 0,
            on_mark: None,
            on_seek: None,
        }
    }

    #[must_use]
    pub fn marks(mut self, marks: impl IntoIterator<Item = Mark>) -> Timeline {
        self.marks.extend(marks);
        self
    }

    #[must_use]
    pub fn playhead(mut self, at: Option<f32>) -> Timeline {
        self.playhead = at.map(|at| at.clamp(0., 1.));
        self
    }

    #[must_use]
    pub fn duration(mut self, ms: u64) -> Timeline {
        self.duration = ms;
        self
    }

    #[must_use]
    pub fn on_mark(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Timeline {
        self.on_mark = Some(Rc::new(handler));
        self
    }

    #[must_use]
    pub fn on_seek(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Timeline {
        self.on_seek = Some(Rc::new(handler));
        self
    }

    fn time(&self, at: f32) -> String {
        clock_of(part_of(self.duration, at))
    }
}

fn release(state: &Entity<Scrub>, seek: Option<&SeekHandler>, window: &mut Window, cx: &mut App) {
    let held = state.update(cx, |scrub, cx| {
        cx.notify();
        scrub.held.take()
    });
    if let (Some(at), Some(seek)) = (held, seek) {
        seek(at, window, cx);
    }
}

fn mark_element(
    index: usize,
    mark: Mark,
    fill: Hsla,
    handler: Option<MarkHandler>,
) -> Stateful<Div> {
    div()
        .id(("mark", index))
        .absolute()
        .top(px((Timeline::HEIGHT - Timeline::MARK) / 2.))
        .left(gpui::relative(mark.at))
        .ml(px(-4.))
        .w(px(8.))
        .h(px(Timeline::MARK))
        .flex()
        .justify_center()
        .cursor_pointer()
        .tooltip(Tooltip::text(mark.label))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().w(px(3.)).h_full().rounded(px(1.5)).bg(fill))
        .when_some(handler, |element, handler| {
            element.on_click(move |_, window, cx| handler(index, window, cx))
        })
}

fn bubble(text: String, at: f32, cx: &App) -> Div {
    div()
        .absolute()
        .bottom(px(Timeline::HEIGHT + 2.))
        .left(gpui::relative(at))
        .ml(px(-22.))
        .w(px(44.))
        .flex()
        .justify_center()
        .child(
            div()
                .px(Spacing::XSmall.px())
                .rounded(px(4.))
                .bg(cx.theme().colors().text)
                .child(
                    Label::new(text)
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Inverse),
                ),
        )
}

fn scrubbable(
    track: Stateful<Div>,
    state: &Entity<Scrub>,
    seek: Option<SeekHandler>,
) -> Stateful<Div> {
    let moved = state.clone();
    let left = state.clone();
    let pressed = state.clone();
    let dragged = state.clone();
    let up = state.clone();
    let out = state.clone();
    let dropped = state.clone();
    let seek_up = seek.clone();
    let seek_out = seek.clone();
    track
        .on_mouse_move(move |event, _, cx| {
            moved.update(cx, |scrub, cx| {
                let at = scrub.at(event.position.x);
                scrub.hover = Some(at);
                if scrub.held.is_some() {
                    scrub.held = Some(at);
                }
                cx.notify();
            });
        })
        .on_hover(move |hovered, _, cx| {
            if !hovered {
                left.update(cx, |scrub, cx| {
                    scrub.hover = None;
                    cx.notify();
                });
            }
        })
        .on_mouse_down(MouseButton::Left, move |event, _, cx| {
            pressed.update(cx, |scrub, cx| {
                scrub.held = Some(scrub.at(event.position.x));
                cx.notify();
            });
        })
        .on_drag(Scrubbing, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        .on_drag_move::<Scrubbing>(move |event, _, cx| {
            dragged.update(cx, |scrub, cx| {
                if scrub.held.is_some() {
                    scrub.held = Some(scrub.at(event.event.position.x));
                    cx.notify();
                }
            });
        })
        .on_mouse_up(MouseButton::Left, move |_, window, cx| {
            release(&up, seek_up.as_ref(), window, cx);
        })
        .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
            release(&out, seek_out.as_ref(), window, cx);
        })
        .on_drop::<Scrubbing>(move |_, window, cx| {
            release(&dropped, seek.as_ref(), window, cx);
        })
}

impl RenderOnce for Timeline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Scrub::default());
        let colors = cx.theme().colors().clone();
        let (hover, held) = {
            let scrub = state.read(cx);
            (scrub.hover, scrub.held)
        };
        let shown = held.or(self.playhead);
        let bounds = Rc::clone(&state.read(cx).bounds);
        let track_top = px((Timeline::HEIGHT - Timeline::TRACK) / 2.);
        let knob_top = px((Timeline::HEIGHT - Timeline::KNOB) / 2.);
        let marks = self.marks.iter().cloned().enumerate().map(|(index, mark)| {
            let fill = mark
                .tone
                .map_or(colors.text_muted, |tone| tone.color().color(cx));
            mark_element(index, mark, fill, self.on_mark.clone())
        });
        let bubble = held.or(hover).map(|at| bubble(self.time(at), at, cx));
        let hairline = hover.filter(|_| held.is_none()).map(|at| {
            div()
                .absolute()
                .top(px(2.))
                .left(gpui::relative(at))
                .w(px(1.))
                .h(px(Timeline::HEIGHT - 4.))
                .bg(colors.text_placeholder)
        });
        let rail = |width: Option<f32>, fill: Hsla| {
            div()
                .absolute()
                .left_0()
                .when(width.is_none(), Styled::right_0)
                .when_some(width, |rail, at| rail.w(gpui::relative(at)))
                .top(track_top)
                .h(px(Timeline::TRACK))
                .rounded_full()
                .bg(fill)
        };
        let track = div()
            .id(self.id.clone())
            .relative()
            .w_full()
            .h(px(Timeline::HEIGHT))
            .flex_none()
            .when(self.on_seek.is_some(), Styled::cursor_pointer)
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(rail(None, colors.border))
            .when_some(shown, |track, at| {
                track.child(rail(Some(at), colors.text_placeholder))
            })
            .children(hairline)
            .children(marks)
            .when_some(shown, |track, at| {
                track.child(
                    div()
                        .absolute()
                        .top(knob_top)
                        .left(gpui::relative(at))
                        .ml(px(-Timeline::KNOB / 2.))
                        .size(px(Timeline::KNOB))
                        .rounded_full()
                        .border_2()
                        .border_color(colors.surface)
                        .bg(colors.text),
                )
            })
            .children(bubble);
        let track = match self.on_seek.clone() {
            Some(seek) => scrubbable(track, &state, Some(seek)),
            None => track,
        };
        let current = shown.map_or_else(|| clock_of(0), |at| self.time(at));
        v_flex()
            .w_full()
            .gap(px(2.))
            .child(track)
            .when(self.duration > 0, |timeline| {
                timeline.child(
                    h_flex()
                        .justify_between()
                        .child(
                            Label::new(current)
                                .mono()
                                .size(LabelSize::XSmall)
                                .color(Color::Muted),
                        )
                        .child(
                            Label::new(clock_of(self.duration))
                                .mono()
                                .size(LabelSize::XSmall)
                                .color(Color::Placeholder),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::clock_of;

    #[test]
    fn a_fraction_of_a_length_is_found_without_a_cast() {
        assert_eq!(super::part_of(118_000, 0.5), 59_000);
        assert_eq!(super::part_of(118_000, 0.), 0);
        assert_eq!(super::part_of(118_000, 1.), 118_000);
        assert_eq!(super::part_of(0, 0.7), 0);
    }

    #[test]
    fn times_on_the_timeline_read_as_minutes_then_hours() {
        assert_eq!(clock_of(0), "00:00");
        assert_eq!(clock_of(118_400), "01:58");
        assert_eq!(clock_of(3_725_000), "1:02:05");
    }
}
