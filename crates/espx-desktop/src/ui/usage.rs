use super::{prelude::*, Label, LabelSize, Tooltip};
use gpui::{canvas, Bounds, Hsla, Pixels};
use std::cell::Cell;
use std::rc::Rc;

type IndexHandler = Rc<dyn Fn(usize, &mut Window, &mut App) + 'static>;

pub fn bytes_text(bytes: u64) -> String {
    const KIB: u64 = 1024;
    if bytes < KIB {
        return format!("{bytes} B");
    }
    let kib = bytes as f64 / KIB as f64;
    if kib < 10. {
        return format!("{kib:.1} KB");
    }
    if kib < 1024. {
        return format!("{kib:.0} KB");
    }
    format!("{:.1} MB", kib / 1024.)
}

pub fn percent_text(part: u64, whole: u64) -> String {
    if whole == 0 {
        return String::new();
    }
    let percent = part as f64 * 100. / whole as f64;
    if percent > 0. && percent < 1. {
        "<1%".to_string()
    } else {
        format!("{percent:.0}%")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Series(usize),
    Muted,
    Warning,
}

impl Tone {
    pub fn color(self, cx: &App) -> Hsla {
        match self {
            Tone::Series(index) => cx.theme().series(index),
            Tone::Muted => cx.theme().colors().text_placeholder,
            Tone::Warning => cx.theme().status().warning,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageSegment {
    pub label: SharedString,
    pub bytes: u64,
    pub tone: Tone,
}

impl UsageSegment {
    pub fn new(label: impl Into<SharedString>, bytes: u64, tone: Tone) -> UsageSegment {
        UsageSegment {
            label: label.into(),
            bytes,
            tone,
        }
    }
}

#[derive(IntoElement)]
pub struct UsageBar {
    id: ElementId,
    title: SharedString,
    segments: Vec<UsageSegment>,
    capacity: Option<u64>,
    capacity_label: Option<SharedString>,
    summary: Option<SharedString>,
    note: Option<SharedString>,
    selected: Option<usize>,
    legend: bool,
    on_segment: Option<IndexHandler>,
}

impl UsageBar {
    const HEIGHT: f32 = 12.;

    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> UsageBar {
        UsageBar {
            id: id.into(),
            title: title.into(),
            segments: Vec::new(),
            capacity: None,
            capacity_label: None,
            summary: None,
            note: None,
            selected: None,
            legend: true,
            on_segment: None,
        }
    }

    #[must_use]
    pub fn segments(mut self, segments: impl IntoIterator<Item = UsageSegment>) -> UsageBar {
        self.segments.extend(segments);
        self
    }

    #[must_use]
    pub fn capacity(mut self, capacity: Option<u64>) -> UsageBar {
        self.capacity = capacity.filter(|capacity| *capacity > 0);
        self
    }

    #[must_use]
    pub fn capacity_label(mut self, label: impl Into<SharedString>) -> UsageBar {
        self.capacity_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn summary(mut self, summary: impl Into<SharedString>) -> UsageBar {
        self.summary = Some(summary.into());
        self
    }

    #[must_use]
    pub fn note(mut self, note: impl Into<SharedString>) -> UsageBar {
        self.note = Some(note.into());
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: Option<usize>) -> UsageBar {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn legend(mut self, shown: bool) -> UsageBar {
        self.legend = shown;
        self
    }

    #[must_use]
    pub fn on_segment(
        mut self,
        handler: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> UsageBar {
        self.on_segment = Some(Rc::new(handler));
        self
    }

    fn used(&self) -> u64 {
        self.segments.iter().map(|segment| segment.bytes).sum()
    }

    fn summary_text(&self) -> String {
        if let Some(summary) = &self.summary {
            return summary.to_string();
        }
        let used = self.used();
        match self.capacity {
            Some(capacity) => format!(
                "{} of {}{} · {}",
                bytes_text(used),
                bytes_text(capacity),
                self.capacity_label
                    .as_ref()
                    .map(|label| format!(" {label}"))
                    .unwrap_or_default(),
                percent_text(used, capacity)
            ),
            None => bytes_text(used),
        }
    }
}

fn fraction(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        return 0.;
    }
    let value = part as f64 / whole as f64;
    super::chart::narrow(value).clamp(0., 1.)
}

impl UsageBar {
    fn legend_row(&self, cx: &App) -> Div {
        h_flex()
            .flex_wrap()
            .gap_x(Spacing::Large.px())
            .gap_y(Spacing::XSmall.px())
            .children(self.segments.iter().enumerate().map(|(index, item)| {
                let handler = self.on_segment.clone();
                h_flex()
                    .id(("legend", index))
                    .gap(Spacing::Small.px())
                    .when(
                        self.selected.is_some_and(|selected| selected != index),
                        |entry| entry.opacity(0.5),
                    )
                    .child(div().size(px(8.)).rounded(px(2.)).bg(item.tone.color(cx)))
                    .child(
                        Label::new(item.label.clone())
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        Label::new(bytes_text(item.bytes))
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Placeholder),
                    )
                    .when_some(handler, |entry, handler| {
                        entry
                            .cursor_pointer()
                            .on_click(move |_, window, cx| handler(index, window, cx))
                    })
            }))
    }
}

impl RenderOnce for UsageBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors().clone();
        let used = self.used();
        let whole = self.capacity.unwrap_or(used).max(used);
        let summary = self.summary_text();
        let segment = |index: usize, item: &UsageSegment| {
            let fill = item.tone.color(cx);
            let dimmed = self.selected.is_some_and(|selected| selected != index);
            let tip = format!(
                "{}: {}{}",
                item.label,
                bytes_text(item.bytes),
                self.capacity
                    .map(|capacity| format!(" ({})", percent_text(item.bytes, capacity)))
                    .unwrap_or_default()
            );
            let handler = self.on_segment.clone();
            div()
                .id(("segment", index))
                .h_full()
                .w(gpui::relative(fraction(item.bytes, whole)))
                .min_w(px(2.))
                .bg(fill)
                .when(dimmed, |segment| segment.opacity(0.35))
                .border_r_1()
                .border_color(colors.surface)
                .tooltip(Tooltip::text(tip))
                .when_some(handler, |segment, handler| {
                    segment
                        .cursor_pointer()
                        .hover(|style| style.opacity(0.8))
                        .on_click(move |_, window, cx| handler(index, window, cx))
                })
        };
        let bar = h_flex()
            .w_full()
            .h(px(UsageBar::HEIGHT))
            .rounded(px(3.))
            .overflow_hidden()
            .bg(colors.element_background)
            .children(
                self.segments
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.bytes > 0)
                    .map(|(index, item)| segment(index, item)),
            );
        let legend = self.legend.then(|| self.legend_row(cx));
        v_flex()
            .id(self.id.clone())
            .w_full()
            .min_w_0()
            .gap(Spacing::Small.px())
            .child(
                h_flex()
                    .w_full()
                    .gap(Spacing::Medium.px())
                    .child(
                        Label::new(self.title)
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM),
                    )
                    .child(div().flex_1())
                    .child(
                        Label::new(summary)
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    ),
            )
            .child(bar)
            .children(legend)
            .when_some(self.note, |column, note| {
                column.child(
                    Label::new(note)
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                )
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

fn worst(row: &[f64], side: f64) -> f64 {
    let sum: f64 = row.iter().sum();
    let (low, high) = row
        .iter()
        .fold((f64::INFINITY, 0_f64), |(low, high), area| {
            (low.min(*area), high.max(*area))
        });
    if sum <= 0. || low <= 0. {
        return f64::INFINITY;
    }
    let side = side * side;
    let sum = sum * sum;
    (side * high / sum).max(sum / (side * low))
}

pub fn squarify(values: &[f64], width: f64, height: f64) -> Vec<Rect> {
    let mut rects = vec![
        Rect {
            x: 0.,
            y: 0.,
            width: 0.,
            height: 0.,
        };
        values.len()
    ];
    let total: f64 = values.iter().filter(|value| **value > 0.).sum();
    if total <= 0. || width <= 0. || height <= 0. {
        return rects;
    }
    let mut order: Vec<usize> = (0..values.len())
        .filter(|index| values[*index] > 0.)
        .collect();
    order.sort_by(|left, right| values[*right].total_cmp(&values[*left]));
    let scale = width * height / total;
    let mut rest = Rect {
        x: 0.,
        y: 0.,
        width,
        height,
    };
    let mut row: Vec<usize> = Vec::new();
    let mut areas: Vec<f64> = Vec::new();
    let mut next = 0;
    while next < order.len() {
        let area = values[order[next]] * scale;
        let side = rest.width.min(rest.height);
        let mut grown = areas.clone();
        grown.push(area);
        if areas.is_empty() || worst(&grown, side) <= worst(&areas, side) {
            row.push(order[next]);
            areas = grown;
            next += 1;
        } else {
            rest = lay_out(&row, &areas, rest, &mut rects);
            row.clear();
            areas.clear();
        }
    }
    lay_out(&row, &areas, rest, &mut rects);
    rects
}

fn lay_out(row: &[usize], areas: &[f64], rest: Rect, rects: &mut [Rect]) -> Rect {
    let sum: f64 = areas.iter().sum();
    if sum <= 0. {
        return rest;
    }
    if rest.width >= rest.height {
        let strip = sum / rest.height;
        let mut y = rest.y;
        for (index, area) in row.iter().zip(areas) {
            let height = area / strip;
            rects[*index] = Rect {
                x: rest.x,
                y,
                width: strip,
                height,
            };
            y += height;
        }
        Rect {
            x: rest.x + strip,
            width: (rest.width - strip).max(0.),
            ..rest
        }
    } else {
        let strip = sum / rest.width;
        let mut x = rest.x;
        for (index, area) in row.iter().zip(areas) {
            let width = area / strip;
            rects[*index] = Rect {
                x,
                y: rest.y,
                width,
                height: strip,
            };
            x += width;
        }
        Rect {
            y: rest.y + strip,
            height: (rest.height - strip).max(0.),
            ..rest
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TreemapItem {
    pub label: SharedString,
    pub bytes: u64,
    pub tone: Tone,
}

impl TreemapItem {
    pub fn new(label: impl Into<SharedString>, bytes: u64, tone: Tone) -> TreemapItem {
        TreemapItem {
            label: label.into(),
            bytes,
            tone,
        }
    }
}

#[derive(Default)]
struct Measured {
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

#[derive(IntoElement)]
pub struct Treemap {
    id: ElementId,
    items: Vec<TreemapItem>,
    height: Pixels,
    selected: Option<usize>,
    on_item: Option<IndexHandler>,
}

impl Treemap {
    const LABEL_WIDTH: f32 = 56.;
    const LABEL_HEIGHT: f32 = 40.;

    pub fn new(id: impl Into<ElementId>) -> Treemap {
        Treemap {
            id: id.into(),
            items: Vec::new(),
            height: px(180.),
            selected: None,
            on_item: None,
        }
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = TreemapItem>) -> Treemap {
        self.items.extend(items);
        self
    }

    #[must_use]
    pub fn height(mut self, height: Pixels) -> Treemap {
        self.height = height;
        self
    }

    #[must_use]
    pub fn selected(mut self, selected: Option<usize>) -> Treemap {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn on_item(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Treemap {
        self.on_item = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Treemap {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Measured::default());
        let bounds = Rc::clone(&state.read(cx).bounds);
        let measured = bounds.get();
        let width = if measured.size.width > px(0.) {
            f64::from(measured.size.width / px(1.))
        } else {
            600.
        };
        let height = f64::from(self.height / px(1.));
        let values: Vec<f64> = self.items.iter().map(|item| item.bytes as f64).collect();
        let rects = squarify(&values, width, height);
        let total: u64 = self.items.iter().map(|item| item.bytes).sum();
        let colors = cx.theme().colors().clone();
        let tiles = self
            .items
            .iter()
            .zip(rects)
            .enumerate()
            .filter(|(_, (_, rect))| rect.width > 0. && rect.height > 0.)
            .map(|(index, (item, rect))| {
                let fill = item.tone.color(cx);
                let selected = self.selected == Some(index);
                let dimmed = self.selected.is_some() && !selected;
                let roomy = rect.width >= f64::from(Treemap::LABEL_WIDTH)
                    && rect.height >= f64::from(Treemap::LABEL_HEIGHT);
                let tip = format!(
                    "{}: {} ({})",
                    item.label,
                    bytes_text(item.bytes),
                    percent_text(item.bytes, total)
                );
                let handler = self.on_item.clone();
                div()
                    .id(("tile", index))
                    .absolute()
                    .left(gpui::relative(super::chart::narrow(rect.x / width)))
                    .top(gpui::relative(super::chart::narrow(rect.y / height)))
                    .w(gpui::relative(super::chart::narrow(rect.width / width)))
                    .h(gpui::relative(super::chart::narrow(rect.height / height)))
                    .p(px(1.))
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .size_full()
                            .overflow_hidden()
                            .when(roomy, |tile| {
                                tile.px(Spacing::Small.px()).py(Spacing::XSmall.px())
                            })
                            .rounded(px(3.))
                            .bg(fill.opacity(if dimmed { 0.08 } else { 0.22 }))
                            .border_1()
                            .border_color(if selected { fill } else { fill.opacity(0.35) })
                            .when(roomy, |tile| {
                                tile.child(
                                    Label::new(item.label.clone())
                                        .size(LabelSize::XSmall)
                                        .weight(FontWeight::MEDIUM)
                                        .truncate(),
                                )
                                .child(
                                    Label::new(bytes_text(item.bytes))
                                        .mono()
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted)
                                        .truncate(),
                                )
                            }),
                    )
                    .tooltip(Tooltip::text(tip))
                    .when_some(handler, |tile, handler| {
                        tile.cursor_pointer()
                            .hover(move |style| style.opacity(0.85))
                            .on_click(move |_, window, cx| handler(index, window, cx))
                    })
            });
        div()
            .id(self.id)
            .relative()
            .w_full()
            .h(self.height)
            .rounded(px(4.))
            .bg(colors.surface)
            .child(
                canvas(move |area, _, _| bounds.set(area), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .children(tiles)
    }
}

#[derive(IntoElement)]
pub struct SizeRow {
    id: ElementId,
    title: SharedString,
    detail: Option<SharedString>,
    bytes: u64,
    largest: u64,
    tone: Tone,
    mono: bool,
    tooltip: Option<SharedString>,
    on_click: Option<super::ClickHandler>,
}

impl SizeRow {
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        bytes: u64,
        largest: u64,
    ) -> SizeRow {
        SizeRow {
            id: id.into(),
            title: title.into(),
            detail: None,
            bytes,
            largest: largest.max(bytes),
            tone: Tone::Muted,
            mono: false,
            tooltip: None,
            on_click: None,
        }
    }

    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> SizeRow {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn tone(mut self, tone: Tone) -> SizeRow {
        self.tone = tone;
        self
    }

    #[must_use]
    pub fn mono(mut self) -> SizeRow {
        self.mono = true;
        self
    }

    #[must_use]
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> SizeRow {
        self.tooltip = Some(tooltip.into());
        self
    }
}

impl Clickable for SizeRow {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for SizeRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill = self.tone.color(cx);
        let hover = cx.theme().colors().surface_subtle;
        let title = Label::new(self.title)
            .size(LabelSize::Small)
            .truncate()
            .grow();
        h_flex()
            .id(self.id)
            .relative()
            .w_full()
            .min_w_0()
            .h(px(28.))
            .px(Spacing::Medium.px())
            .gap(Spacing::Large.px())
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(3.))
                    .bottom(px(3.))
                    .w(gpui::relative(fraction(self.bytes, self.largest)))
                    .rounded(px(3.))
                    .bg(fill.opacity(0.14)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .child(if self.mono { title.mono() } else { title }),
            )
            .children(self.detail.map(|detail| {
                div().flex_none().child(
                    Label::new(detail)
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                )
            }))
            .child(
                div().flex_none().w(px(64.)).flex().justify_end().child(
                    Label::new(bytes_text(self.bytes))
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                ),
            )
            .when_some(self.tooltip, |row, tip| row.tooltip(Tooltip::text(tip)))
            .when_some(self.on_click, |row, handler| {
                row.cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{bytes_text, percent_text, squarify};

    #[test]
    fn sizes_read_in_the_largest_unit_that_fits() {
        assert_eq!(bytes_text(4), "4 B");
        assert_eq!(bytes_text(1536), "1.5 KB");
        assert_eq!(bytes_text(49_000), "48 KB");
        assert_eq!(bytes_text(4_128_768), "3.9 MB");
        assert_eq!(percent_text(1, 400), "<1%");
        assert_eq!(percent_text(200, 400), "50%");
        assert_eq!(percent_text(1, 0), "");
    }

    #[test]
    fn a_treemap_fills_its_rectangle_with_areas_in_proportion() {
        let values = [6., 6., 4., 3., 2., 2., 1., 0.];
        let rects = squarify(&values, 6., 4.);
        let area: f64 = rects.iter().map(|rect| rect.width * rect.height).sum();
        assert!((area - 24.).abs() < 1e-9);
        for (value, rect) in values.iter().zip(&rects) {
            assert!((rect.width * rect.height - value).abs() < 1e-9, "{value}");
            assert!(rect.x >= -1e-9 && rect.y >= -1e-9);
            assert!(rect.x + rect.width <= 6. + 1e-9 && rect.y + rect.height <= 4. + 1e-9);
        }
        for (index, left) in rects.iter().enumerate() {
            for right in &rects[index + 1..] {
                let overlap_x =
                    (left.x + left.width).min(right.x + right.width) - left.x.max(right.x);
                let overlap_y =
                    (left.y + left.height).min(right.y + right.height) - left.y.max(right.y);
                assert!(overlap_x <= 1e-9 || overlap_y <= 1e-9);
            }
        }
        let worst = rects
            .iter()
            .filter(|rect| rect.width > 0.)
            .map(|rect| (rect.width / rect.height).max(rect.height / rect.width))
            .fold(0_f64, f64::max);
        assert!(worst < 3., "{worst}");
        assert!(squarify(&[0., 0.], 10., 10.)
            .iter()
            .all(|rect| rect.width == 0.));
        assert!(squarify(&[], 10., 10.).is_empty());
    }
}
