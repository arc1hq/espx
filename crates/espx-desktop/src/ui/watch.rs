use super::usage::Tone;
use super::{prelude::*, Chart, ChartLine, ClickHandler, Label, LabelSize, ListItem, Tag};

#[derive(IntoElement)]
pub struct WatchRow {
    id: ElementId,
    name: SharedString,
    krate: Option<SharedString>,
    detail: SharedString,
    value: SharedString,
    changed: bool,
    stale: bool,
    history: Option<(Vec<(f64, f64)>, Tone)>,
    span: (f64, f64),
    controls: Vec<AnyElement>,
    expanded: Option<AnyElement>,
    on_click: Option<ClickHandler>,
}

impl WatchRow {
    const SPARKLINE: (f32, f32) = (96., 22.);
    const VALUE: f32 = 112.;

    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        detail: impl Into<SharedString>,
    ) -> WatchRow {
        WatchRow {
            id: id.into(),
            name: name.into(),
            krate: None,
            detail: detail.into(),
            value: "…".into(),
            changed: false,
            stale: false,
            history: None,
            span: (0., 1.),
            controls: Vec::new(),
            expanded: None,
            on_click: None,
        }
    }

    #[must_use]
    pub fn krate(mut self, krate: Option<SharedString>) -> WatchRow {
        self.krate = krate;
        self
    }

    #[must_use]
    pub fn value(mut self, value: impl Into<SharedString>, changed: bool) -> WatchRow {
        self.value = value.into();
        self.changed = changed;
        self
    }

    #[must_use]
    pub fn stale(mut self, stale: bool) -> WatchRow {
        self.stale = stale;
        self
    }

    #[must_use]
    pub fn history(mut self, points: Vec<(f64, f64)>, tone: Tone, span: (f64, f64)) -> WatchRow {
        self.history = (points.len() > 1).then_some((points, tone));
        self.span = span;
        self
    }

    #[must_use]
    pub fn control(mut self, control: impl IntoElement) -> WatchRow {
        self.controls.push(control.into_any_element());
        self
    }

    #[must_use]
    pub fn expanded(mut self, below: Option<AnyElement>) -> WatchRow {
        self.expanded = below;
        self
    }
}

impl Clickable for WatchRow {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for WatchRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let warning = cx.theme().status().warning_background;
        let (width, height) = WatchRow::SPARKLINE;
        let history = self.history.map(|(points, tone)| (points, tone.color(cx)));
        let sparkline = div().flex_none().w(px(width)).h(px(height)).when_some(
            history,
            |slot, (points, color)| {
                slot.child(
                    Chart::new(
                        ElementId::Name(format!("{}-spark", self.name).into()),
                        self.span.0,
                        self.span.1,
                    )
                    .lines([ChartLine {
                        name: self.name.clone(),
                        color,
                        points,
                    }])
                    .sparkline(),
                )
            },
        );
        let value = h_flex()
            .flex_none()
            .w(px(WatchRow::VALUE))
            .overflow_hidden()
            .justify_end()
            .child(
                div()
                    .min_w_0()
                    .px(Spacing::Small.px())
                    .rounded(px(4.))
                    .when(self.changed, |pill| pill.bg(warning))
                    .child(
                        Label::new(self.value)
                            .mono()
                            .size(LabelSize::Small)
                            .color(if self.stale {
                                Color::Placeholder
                            } else {
                                Color::Default
                            })
                            .truncate(),
                    ),
            );
        let end = h_flex()
            .gap(Spacing::Medium.px())
            .child(sparkline)
            .child(value)
            .children(self.controls);
        let item = ListItem::new(self.id, self.name)
            .single_line()
            .description(self.detail)
            .when_some(self.krate, |item, krate| {
                item.title_suffix(Tag::neutral(krate))
            })
            .end_slot(end);
        let item = match self.on_click {
            Some(handler) => item
                .on_click(move |event, window, cx| handler(event, window, cx))
                .into_any_element(),
            None => item.into_any_element(),
        };
        v_flex().child(item).when_some(self.expanded, |row, below| {
            row.child(
                div()
                    .px(Spacing::Large.px())
                    .pb(Spacing::Medium.px())
                    .child(below),
            )
        })
    }
}
