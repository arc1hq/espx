use super::{prelude::*, Label, LabelSize};
use gpui::{canvas, fill, point, size, Bounds, ContentMask, Hsla, PathBuilder, Pixels, Point};
use std::cell::Cell;
use std::rc::Rc;

pub type AxisLabel = Rc<dyn Fn(f64, f64) -> String>;

#[derive(Clone)]
pub struct ChartLine {
    pub name: SharedString,
    pub color: Hsla,
    pub points: Vec<(f64, f64)>,
}

#[derive(Default)]
struct Hover {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    at: Option<f32>,
}

impl Hover {
    fn at(&self, x: Pixels) -> Option<f32> {
        let bounds = self.bounds.get();
        (bounds.size.width > px(0.))
            .then(|| ((x - bounds.left()) / bounds.size.width).clamp(0., 1.))
    }
}

#[derive(IntoElement)]
pub struct Chart {
    id: ElementId,
    lines: Vec<ChartLine>,
    from: f64,
    to: f64,
    marks: Vec<f64>,
    x_label: AxisLabel,
    title: Option<SharedString>,
    x_axis: bool,
    y_ticks: usize,
    sparkline: bool,
}

impl Chart {
    const Y_AXIS: f32 = 56.;
    const X_AXIS: f32 = 20.;
    const STROKE: f32 = 1.5;

    pub fn new(id: impl Into<ElementId>, from: f64, to: f64) -> Chart {
        Chart {
            id: id.into(),
            lines: Vec::new(),
            from,
            to: if to > from { to } else { from + 1. },
            marks: Vec::new(),
            x_label: Rc::new(value_text),
            title: None,
            x_axis: true,
            y_ticks: 4,
            sparkline: false,
        }
    }

    #[must_use]
    pub fn sparkline(mut self) -> Chart {
        self.sparkline = true;
        self
    }

    #[must_use]
    pub fn lines(mut self, lines: impl IntoIterator<Item = ChartLine>) -> Chart {
        self.lines.extend(lines);
        self
    }

    #[must_use]
    pub fn marks(mut self, marks: impl IntoIterator<Item = f64>) -> Chart {
        self.marks.extend(marks);
        self
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> Chart {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn x_axis(mut self, shown: bool) -> Chart {
        self.x_axis = shown;
        self
    }

    #[must_use]
    pub fn y_ticks(mut self, count: usize) -> Chart {
        self.y_ticks = count.max(1);
        self
    }

    #[must_use]
    pub fn x_label(mut self, label: impl Fn(f64, f64) -> String + 'static) -> Chart {
        self.x_label = Rc::new(label);
        self
    }
}

pub fn ticks(low: f64, high: f64, target: usize) -> (Vec<f64>, f64) {
    let span = high - low;
    if !(span.is_finite() && span > 0.) {
        return (vec![low], 1.);
    }
    let raw = span / f64::from(u32::try_from(target.max(1)).unwrap_or(u32::MAX));
    let magnitude = 10_f64.powf(raw.log10().floor());
    let step = [1., 2., 2.5, 5., 10.]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|step| *step >= raw)
        .unwrap_or(10. * magnitude);
    let first = (low / step).ceil();
    let mut values = Vec::new();
    for index in 0..u32::try_from(target * 2 + 3).unwrap_or(u32::MAX) {
        let value = (first + f64::from(index)) * step;
        if value > high + step * 1e-9 {
            break;
        }
        values.push(if value.abs() < step * 1e-9 { 0. } else { value });
    }
    (values, step)
}

pub fn value_text(value: f64, step: f64) -> String {
    let mut decimals = 0;
    let mut scaled = step;
    while scaled.is_finite() && scaled > 0. && scaled < 0.999 && decimals < 6 {
        scaled *= 10.;
        decimals += 1;
    }
    format!("{value:.decimals$}")
}

pub(crate) fn narrow(value: f64) -> f32 {
    Pixels::from(value) / px(1.)
}

pub fn extent<'a>(lines: impl IntoIterator<Item = &'a ChartLine>) -> (f64, f64) {
    let (low, high) = lines
        .into_iter()
        .flat_map(|line| line.points.iter().map(|(_, value)| *value))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
            (low.min(value), high.max(value))
        });
    if !(low.is_finite() && high.is_finite()) {
        return (0., 1.);
    }
    let span = high - low;
    if span <= f64::EPSILON * high.abs().max(1.) {
        let pad = (high.abs() * 0.1).max(1.);
        return (low - pad, high + pad);
    }
    (low - span * 0.08, high + span * 0.08)
}

type Picked = [(usize, (f64, f64)); 4];

fn flush(out: &mut Vec<(f64, f64)>, picked: Picked) {
    let mut picked = picked.to_vec();
    picked.sort_by_key(|(index, _)| *index);
    picked.dedup_by_key(|(index, _)| *index);
    out.extend(picked.into_iter().map(|(_, point)| point));
}

pub fn decimate(
    points: impl IntoIterator<Item = (f64, f64)>,
    from: f64,
    to: f64,
    buckets: usize,
) -> Vec<(f64, f64)> {
    let buckets = buckets.max(1);
    let width = (to - from) / f64::from(u32::try_from(buckets).unwrap_or(u32::MAX));
    let mut out = Vec::new();
    let mut before = None;
    let mut bucket: Option<Picked> = None;
    let mut bucket_end = from + width;
    for (index, (x, y)) in points.into_iter().enumerate() {
        if x < from {
            before = Some((x, y));
            continue;
        }
        if let Some(previous) = before.take() {
            out.push(previous);
        }
        if x > to {
            if let Some(picked) = bucket.take() {
                flush(&mut out, picked);
            }
            out.push((x, y));
            return out;
        }
        if x >= bucket_end {
            if let Some(picked) = bucket.take() {
                flush(&mut out, picked);
            }
            while x >= bucket_end && bucket_end < to {
                bucket_end += width;
            }
        }
        match &mut bucket {
            Some(picked) => {
                if y < picked[1].1 .1 {
                    picked[1] = (index, (x, y));
                }
                if y > picked[2].1 .1 {
                    picked[2] = (index, (x, y));
                }
                picked[3] = (index, (x, y));
            }
            None => bucket = Some([(index, (x, y)); 4]),
        }
    }
    if let Some(picked) = bucket {
        flush(&mut out, picked);
    }
    out
}

fn nearest(points: &[(f64, f64)], x: f64) -> Option<(f64, f64)> {
    let index = points.partition_point(|(at, _)| *at < x);
    let after = points.get(index);
    let before = index.checked_sub(1).and_then(|index| points.get(index));
    match (before, after) {
        (Some(before), Some(after)) => Some(if x - before.0 <= after.0 - x {
            *before
        } else {
            *after
        }),
        (Some(only), None) | (None, Some(only)) => Some(*only),
        (None, None) => None,
    }
}

fn fraction(value: f64, low: f64, high: f64) -> f32 {
    narrow((value - low) / (high - low)).clamp(0., 1.)
}

struct Drawing {
    lines: Vec<ChartLine>,
    marks: Vec<f32>,
    mark_color: Hsla,
    grid: Vec<f32>,
    grid_color: Hsla,
    x: (f64, f64),
    y: (f64, f64),
}

impl Drawing {
    fn point(&self, bounds: Bounds<Pixels>, (x, y): (f64, f64)) -> Point<Pixels> {
        let across = narrow((x - self.x.0) / (self.x.1 - self.x.0));
        let up = narrow((y - self.y.0) / (self.y.1 - self.y.0));
        point(
            bounds.left() + bounds.size.width * across,
            bounds.bottom() - bounds.size.height * up,
        )
    }

    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for at in &self.grid {
                let y = bounds.bottom() - bounds.size.height * *at;
                window.paint_quad(fill(
                    Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(1.))),
                    self.grid_color,
                ));
            }
            for at in &self.marks {
                let x = bounds.left() + bounds.size.width * *at;
                window.paint_quad(fill(
                    Bounds::new(point(x, bounds.top()), size(px(1.), bounds.size.height)),
                    self.mark_color,
                ));
            }
            for line in &self.lines {
                self.paint_line(bounds, line, window);
            }
        });
    }

    fn paint_line(&self, bounds: Bounds<Pixels>, line: &ChartLine, window: &mut Window) {
        if let [only] = line.points.as_slice() {
            let center = self.point(bounds, *only);
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(center.x - px(2.), center.y - px(2.)),
                        size(px(4.), px(4.)),
                    ),
                    line.color,
                )
                .corner_radii(px(2.)),
            );
            return;
        }
        let mut builder = PathBuilder::stroke(px(Chart::STROKE));
        for (index, value) in line.points.iter().enumerate() {
            if index == 0 {
                builder.move_to(self.point(bounds, *value));
            } else {
                builder.line_to(self.point(bounds, *value));
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, line.color);
        }
    }
}

fn readout(lines: &[ChartLine], x: f64, at: f32, time: String, cx: &App) -> impl IntoElement {
    let colors = cx.theme().colors();
    let rows = lines.iter().filter_map(|line| {
        let (_, value) = nearest(&line.points, x)?;
        Some(
            h_flex()
                .gap(Spacing::Small.px())
                .child(div().w(px(10.)).h(px(2.)).rounded(px(1.)).bg(line.color))
                .child(
                    Label::new(line.name.clone())
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .child(div().flex_1())
                .child(Label::new(value.to_string()).mono().size(LabelSize::XSmall)),
        )
    });
    let card = v_flex()
        .min_w(px(120.))
        .gap(px(2.))
        .px(Spacing::Medium.px())
        .py(Spacing::Small.px())
        .rounded(px(6.))
        .border_1()
        .border_color(colors.border_strong)
        .bg(colors.surface)
        .shadow(cx.theme().elevated_shadow())
        .child(
            Label::new(time)
                .mono()
                .size(LabelSize::XSmall)
                .color(Color::Placeholder),
        )
        .children(rows);
    let anchor = div().absolute().top(px(6.));
    if at > 0.6 {
        anchor
            .right(gpui::relative(1. - at))
            .mr(Spacing::Medium.px())
            .child(card)
    } else {
        anchor
            .left(gpui::relative(at))
            .ml(Spacing::Medium.px())
            .child(card)
    }
}

fn title(text: SharedString) -> Div {
    div()
        .absolute()
        .top(px(2.))
        .left(Spacing::Small.px())
        .child(Label::new(text).size(LabelSize::XSmall).color(Color::Muted))
}

fn y_axis(ticks: &[f64], step: f64, (low, high): (f64, f64), x_axis: bool) -> Div {
    let labels = ticks.iter().map(|value| {
        div()
            .absolute()
            .right(Spacing::Small.px())
            .bottom(gpui::relative(fraction(*value, low, high)))
            .mb(px(-7.))
            .child(
                Label::new(value_text(*value, step))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
    });
    v_flex()
        .w(px(Chart::Y_AXIS))
        .h_full()
        .flex_none()
        .child(div().relative().flex_1().min_h_0().children(labels))
        .when(x_axis, |column| column.child(div().h(px(Chart::X_AXIS))))
}

fn x_axis(ticks: &[f64], step: f64, (from, to): (f64, f64), label: &AxisLabel) -> Div {
    let labels = ticks.iter().map(|value| {
        div()
            .absolute()
            .top(px(3.))
            .left(gpui::relative(fraction(*value, from, to)))
            .ml(px(-30.))
            .w(px(60.))
            .flex()
            .justify_center()
            .child(
                Label::new(label(*value, step))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
    });
    div()
        .relative()
        .h(px(Chart::X_AXIS))
        .flex_none()
        .children(labels)
}

const SPARKLINE_BUCKETS: usize = 120;

fn sparkline(lines: Vec<ChartLine>, x: (f64, f64)) -> AnyElement {
    let lines: Vec<ChartLine> = lines
        .into_iter()
        .map(|line| ChartLine {
            points: decimate(line.points, x.0, x.1, SPARKLINE_BUCKETS),
            ..line
        })
        .collect();
    let y = extent(&lines);
    let drawing = Drawing {
        grid: Vec::new(),
        grid_color: gpui::transparent_black(),
        marks: Vec::new(),
        mark_color: gpui::transparent_black(),
        lines,
        x,
        y,
    };
    canvas(
        |_, _, _| {},
        move |area, (), window, _| drawing.paint(area, window),
    )
    .size_full()
    .into_any_element()
}

impl RenderOnce for Chart {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.sparkline {
            return div()
                .id(self.id)
                .size_full()
                .min_w_0()
                .child(sparkline(self.lines, (self.from, self.to)))
                .into_any_element();
        }
        self.full(window, cx)
    }
}

impl Chart {
    fn full(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Hover::default());
        let hover = state.read(cx).at;
        let bounds = Rc::clone(&state.read(cx).bounds);
        let colors = cx.theme().colors().clone();
        let y = extent(&self.lines);
        let x = (self.from, self.to);
        let (y_ticks, y_step) = ticks(y.0, y.1, self.y_ticks);
        let (x_ticks, x_step) = ticks(x.0, x.1, 6);
        let card = hover.and_then(|at| {
            let at_x = x.0 + f64::from(at) * (x.1 - x.0);
            (!self.lines.is_empty()).then(|| {
                readout(
                    &self.lines,
                    at_x,
                    at,
                    (self.x_label)(at_x, x_step / 10.),
                    cx,
                )
            })
        });
        let hairline = hover.map(|at| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(gpui::relative(at))
                .w(px(1.))
                .bg(colors.border_strong)
        });
        let drawing = Drawing {
            grid: y_ticks
                .iter()
                .map(|value| fraction(*value, y.0, y.1))
                .collect(),
            marks: self
                .marks
                .iter()
                .filter(|at| (x.0..=x.1).contains(*at))
                .map(|at| fraction(*at, x.0, x.1))
                .collect(),
            mark_color: colors.text_placeholder,
            grid_color: colors.border,
            lines: self.lines,
            x,
            y,
        };
        let moved = state.clone();
        let left = state.clone();
        let plot = div()
            .id(self.id.clone())
            .relative()
            .flex_1()
            .min_h_0()
            .border_b_1()
            .border_l_1()
            .border_color(colors.border_strong)
            .child(
                canvas(
                    move |area, _, _| bounds.set(area),
                    move |area, (), window, _| drawing.paint(area, window),
                )
                .absolute()
                .size_full(),
            )
            .children(self.title.clone().map(title))
            .children(hairline)
            .children(card)
            .on_mouse_move(move |event, _, cx| {
                moved.update(cx, |hover, cx| {
                    let at = hover.at(event.position.x);
                    if hover.at != at {
                        hover.at = at;
                        cx.notify();
                    }
                });
            })
            .on_hover(move |hovered, _, cx| {
                if !hovered {
                    left.update(cx, |hover, cx| {
                        hover.at = None;
                        cx.notify();
                    });
                }
            });
        h_flex()
            .size_full()
            .min_w_0()
            .child(y_axis(&y_ticks, y_step, y, self.x_axis))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(plot)
                    .when(self.x_axis, |column| {
                        column.child(x_axis(&x_ticks, x_step, x, &self.x_label))
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{decimate, extent, nearest, ticks, value_text, ChartLine};
    use gpui::Hsla;

    #[test]
    fn ticks_fall_on_round_steps() {
        assert_eq!(ticks(0., 10., 5), (vec![0., 2., 4., 6., 8., 10.], 2.));
        assert_eq!(ticks(18.7, 25.3, 4).0, vec![20., 22., 24.]);
        assert_eq!(ticks(-1.06, 1.06, 4), (vec![-1., 0., 1.], 1.));
        let (values, step) = ticks(0.05, 0.42, 4);
        let labels: Vec<String> = values
            .iter()
            .map(|value| value_text(*value, step))
            .collect();
        assert_eq!(labels, ["0.1", "0.2", "0.3", "0.4"]);
        assert_eq!(ticks(3., 3., 4).0, vec![3.]);
    }

    #[test]
    fn values_show_as_many_decimals_as_the_step_needs() {
        assert_eq!(value_text(22., 2.), "22");
        assert_eq!(value_text(-0.5, 0.5), "-0.5");
        assert_eq!(value_text(0.25, 0.05), "0.25");
    }

    #[test]
    fn a_flat_line_still_gets_room_above_and_below() {
        let line = |points: Vec<(f64, f64)>| ChartLine {
            name: "a".into(),
            color: Hsla::default(),
            points,
        };
        assert_eq!(extent(&[line(vec![(0., 5.), (1., 5.)])]), (4., 6.));
        assert_eq!(extent(&[line(Vec::new())]), (0., 1.));
        let (low, high) = extent(&[line(vec![(0., 0.), (1., 10.)])]);
        assert!(low < 0. && high > 10.);
    }

    #[test]
    fn decimating_keeps_the_extremes_and_the_neighbours_of_the_window() {
        let points: Vec<(f64, f64)> = (0..1000)
            .map(|index| {
                let x = f64::from(index) / 100.;
                (x, if index == 501 { 99. } else { x })
            })
            .collect();
        let kept = decimate(points.iter().copied(), 1., 9., 8);
        assert!(kept.len() <= 8 * 4 + 2, "{}", kept.len());
        assert_eq!(kept.first().map(|point| point.0), Some(0.99));
        assert!(kept.iter().any(|point| point.1 > 98.));
        assert!(kept.last().is_some_and(|point| point.0 > 9.));
        assert!(kept.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    }

    #[test]
    fn the_readout_takes_the_nearest_point() {
        let points = [(0., 1.), (1., 2.), (3., 4.)];
        assert_eq!(nearest(&points, 1.4), Some((1., 2.)));
        assert_eq!(nearest(&points, 2.6), Some((3., 4.)));
        assert_eq!(nearest(&points, 10.), Some((3., 4.)));
        assert_eq!(nearest(&[], 1.), None);
    }
}
