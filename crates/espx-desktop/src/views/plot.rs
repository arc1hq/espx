use crate::console::{Console, Entry};
use espx_core::event::Event;
use espx_core::plot::{Plot, Series};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    decimate, Button, ButtonSize, ButtonStyle, Chart, ChartLine, Label, LabelSize, Page, Tooltip,
};
use std::collections::BTreeSet;

const MAX_POINTS: usize = 20_000;
const DIGIT_WIDTH: f32 = 0.62;
const BUCKETS: usize = 600;
const BOOT_GAP: u64 = 2_000;
const BOOTS: usize = 200;
const FLAT: f64 = 0.02;
const SPLIT_TICKS: usize = 2;
const SPLIT_ROW: f32 = 96.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    TenSeconds,
    Minute,
    FiveMinutes,
    All,
}

impl Span {
    pub const ALL: [(Span, &'static str); 4] = [
        (Span::TenSeconds, "10 s"),
        (Span::Minute, "1 min"),
        (Span::FiveMinutes, "5 min"),
        (Span::All, "All"),
    ];

    fn ms(self) -> Option<u64> {
        match self {
            Span::TenSeconds => Some(10_000),
            Span::Minute => Some(60_000),
            Span::FiveMinutes => Some(300_000),
            Span::All => None,
        }
    }
}

pub struct PlotState {
    plot: Plot,
    boots: Vec<u64>,
    end: u64,
    generation: u64,
    revision: u64,
    pub span: Span,
    pub split: bool,
    frozen: Option<u64>,
    hidden: BTreeSet<String>,
    widths: Vec<usize>,
}

impl PlotState {
    pub fn new(bounded: bool) -> PlotState {
        PlotState {
            plot: Plot::new(usize::MAX, MAX_POINTS),
            boots: Vec::new(),
            end: 0,
            generation: 0,
            revision: u64::MAX,
            span: if bounded { Span::Minute } else { Span::All },
            split: false,
            frozen: None,
            hidden: BTreeSet::new(),
            widths: Vec::new(),
        }
    }

    pub fn sync(&mut self, console: &Console) {
        if console.revision() == self.revision {
            return;
        }
        self.revision = console.revision();
        if console.generation() != self.generation {
            self.generation = console.generation();
            self.plot.clear();
            self.boots.clear();
            self.frozen = None;
            self.hidden.clear();
            self.widths.clear();
            self.end = console.first();
        }
        for sequence in self.end.max(console.first())..console.end() {
            let Some(Entry::Device { ts, event }) = console.get(sequence) else {
                continue;
            };
            match event {
                Event::Line { .. } => {
                    self.plot.push(*ts, event);
                }
                Event::Reset | Event::Reconnected { .. } | Event::Boot { .. } => self.boot(*ts),
                _ => {}
            }
        }
        self.end = console.end();
        self.measure();
    }

    fn measure(&mut self) {
        self.widths.resize(self.plot.series().len(), 0);
        for (width, series) in self.widths.iter_mut().zip(self.plot.series()) {
            *width = (*width).max(reading(series).chars().count());
        }
    }

    fn boot(&mut self, ts: u64) {
        if self
            .boots
            .last()
            .is_some_and(|last| ts.saturating_sub(*last) < BOOT_GAP)
        {
            return;
        }
        self.boots.push(ts);
        let excess = self.boots.len().saturating_sub(BOOTS);
        self.boots.drain(..excess);
    }

    pub fn freeze(&mut self) {
        self.frozen = self.latest();
    }

    pub fn toggle(&mut self, name: &str) {
        if !self.hidden.remove(name) {
            self.hidden.insert(name.to_string());
        }
    }

    fn latest(&self) -> Option<u64> {
        self.plot
            .series()
            .iter()
            .filter_map(|series| series.points.back().map(|point| point.ts))
            .max()
    }

    fn earliest(&self) -> Option<u64> {
        self.plot
            .series()
            .iter()
            .filter_map(|series| series.points.front().map(|point| point.ts))
            .min()
    }

    fn window(&self, follow: bool) -> Option<(u64, u64)> {
        let latest = self.latest()?;
        let right = if follow {
            latest
        } else {
            self.frozen.unwrap_or(latest)
        };
        let earliest = self.earliest().unwrap_or(right);
        let left = match self.span.ms() {
            Some(span) => right.saturating_sub(span).max(earliest),
            None => earliest,
        };
        Some((left, right.max(left + 1)))
    }
}

fn seconds(ts: u64, started: u64) -> f64 {
    (ts as f64 - started as f64) / 1000.
}

fn clock(value: f64, step: f64) -> String {
    let sign = if value < 0. { "-" } else { "" };
    let value = if step < 1. {
        (value.abs() * 10.).round() / 10.
    } else {
        value.abs()
    };
    let minutes = (value / 60.).floor();
    let rest = value - minutes * 60.;
    if step < 1. {
        format!("{sign}{minutes:02.0}:{rest:04.1}")
    } else {
        format!("{sign}{minutes:02.0}:{:02.0}", rest.floor())
    }
}

fn reading(series: &Series) -> String {
    match series.unit() {
        Some(unit) => format!("{} {unit}", series.summary.last),
        None => series.summary.last.to_string(),
    }
}

fn line_of(series: &Series, color: gpui::Hsla, window: (u64, u64), started: u64) -> ChartLine {
    let start = series
        .points
        .partition_point(|point| point.ts < window.0)
        .saturating_sub(1);
    let points = series
        .points
        .range(start..)
        .map(|point| (seconds(point.ts, started), point.value));
    ChartLine {
        name: series.name().to_string().into(),
        color,
        points: decimate(
            points,
            seconds(window.0, started),
            seconds(window.1, started),
            BUCKETS,
        ),
    }
}

fn spread(line: &ChartLine) -> Option<(f64, f64)> {
    let mut values = line.points.iter().map(|(_, value)| *value);
    let first = values.next()?;
    Some(values.fold((first, first), |(low, high), value| {
        (low.min(value), high.max(value))
    }))
}

pub fn flattened(lines: &[ChartLine]) -> bool {
    let spreads: Vec<(f64, f64)> = lines.iter().filter_map(spread).collect();
    if spreads.len() < 2 {
        return false;
    }
    let low = spreads
        .iter()
        .map(|(low, _)| *low)
        .fold(f64::INFINITY, f64::min);
    let high = spreads
        .iter()
        .map(|(_, high)| *high)
        .fold(f64::NEG_INFINITY, f64::max);
    let span = high - low;
    span > 0.
        && spreads
            .iter()
            .any(|(low, high)| high > low && high - low < span * FLAT)
}

fn split_hint(on_split: impl Fn(&mut App) + 'static) -> Div {
    h_flex()
        .gap(Spacing::Small.px())
        .px(Spacing::Small.px())
        .child(
            Label::new("Some lines are too flat to read here.")
                .size(LabelSize::XSmall)
                .color(Color::Muted),
        )
        .child(
            Button::new("split-hint", "Split lines")
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(move |_, _, cx| on_split(cx)),
        )
}

fn legend(
    state: &PlotState,
    on_toggle: impl Fn(String, &mut App) + Clone + 'static,
    hint: Option<Div>,
    cx: &App,
) -> Div {
    let colors = cx.theme().colors();
    let theme = cx.theme();
    let items = state
        .plot
        .series()
        .iter()
        .enumerate()
        .map(|(index, series)| {
            let shown = !state.hidden.contains(series.name());
            let color = theme.series(index);
            let swatch = div().w(px(12.)).h(px(3.)).rounded(px(1.5));
            let swatch = if shown {
                swatch.bg(color)
            } else {
                swatch.border_1().border_color(color)
            };
            let tip = if shown {
                "Hide this line"
            } else {
                "Show this line"
            };
            let chars = state.widths.get(index).copied().unwrap_or(0);
            let width = gpui::rems(LabelSize::XSmall.mono_rems().0 * DIGIT_WIDTH * chars as f32);
            let name = series.name().to_string();
            let toggle = on_toggle.clone();
            h_flex()
                .id(("series", index))
                .gap(Spacing::Small.px())
                .px(Spacing::Small.px())
                .py(px(2.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|row| row.bg(colors.ghost_element_hover))
                .tooltip(Tooltip::text(tip))
                .on_click(move |_, _, cx| toggle(name.clone(), cx))
                .child(swatch)
                .child(
                    Label::new(series.name().to_string())
                        .size(LabelSize::Small)
                        .color(if shown {
                            Color::Muted
                        } else {
                            Color::Placeholder
                        }),
                )
                .child(
                    div().min_w(width).child(
                        Label::new(reading(series))
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(if shown {
                                Color::Default
                            } else {
                                Color::Placeholder
                            }),
                    ),
                )
        });
    h_flex()
        .flex_none()
        .flex_wrap()
        .gap(Spacing::Small.px())
        .px(Page::MARGIN.px())
        .ml(-Spacing::Small.px())
        .pt(Spacing::Small.px())
        .children(items)
        .children(hint)
}

pub fn body(
    state: &PlotState,
    follow: bool,
    started: u64,
    on_toggle: impl Fn(String, &mut App) + Clone + 'static,
    on_split: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let Some(window) = state.window(follow) else {
        return h_flex()
            .flex_1()
            .items_start()
            .justify_center()
            .pt(Spacing::XXLarge.px())
            .child(
                Label::new(
                    "Nothing to plot yet. Lines of numbers, such as temp=21.5 hum=40 or 0.5, 1.2, show up here.",
                )
                .size(LabelSize::Small)
                .color(Color::Placeholder),
            )
            .into_any_element();
    };
    let theme = cx.theme();
    let lines: Vec<ChartLine> = state
        .plot
        .series()
        .iter()
        .enumerate()
        .filter(|(_, series)| !state.hidden.contains(series.name()))
        .map(|(index, series)| line_of(series, theme.series(index), window, started))
        .collect();
    let marks = state
        .boots
        .iter()
        .map(|ts| seconds(*ts, started))
        .collect::<Vec<_>>();
    let hint = (!state.split && flattened(&lines)).then(|| split_hint(on_split));
    let (from, to) = (seconds(window.0, started), seconds(window.1, started));
    let charts = if state.split {
        let count = lines.len();
        v_flex()
            .id("plot-stack")
            .size_full()
            .overflow_y_scroll()
            .gap(Spacing::Medium.px())
            .children(lines.into_iter().enumerate().map(|(index, line)| {
                div().flex_1().flex_shrink_0().min_h(px(SPLIT_ROW)).child(
                    Chart::new(("plot-split", index), from, to)
                        .title(line.name.clone())
                        .lines([line])
                        .marks(marks.clone())
                        .y_ticks(SPLIT_TICKS)
                        .x_axis(index + 1 == count)
                        .x_label(clock),
                )
            }))
            .into_any_element()
    } else {
        Chart::new("plot", from, to)
            .lines(lines)
            .marks(marks)
            .x_label(clock)
            .into_any_element()
    };
    v_flex()
        .flex_1()
        .min_h_0()
        .child(legend(state, on_toggle, hint, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .pl(Spacing::Small.px())
                .pr(Page::MARGIN.px())
                .pt(Spacing::Large.px())
                .pb(Spacing::Medium.px())
                .child(charts),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{clock, PlotState, Span};
    use espx_core::event::Event;

    #[test]
    fn a_line_dwarfed_by_another_asks_for_a_split() {
        let line = |points: Vec<(f64, f64)>| espx_desktop::ui::ChartLine {
            name: "a".into(),
            color: gpui::Hsla::default(),
            points,
        };
        let uptime = line(vec![(0., 900_000.), (1., 960_000.)]);
        let temp = line(vec![(0., 19.), (1., 25.)]);
        let flat = line(vec![(0., 5.), (1., 5.)]);
        let wave = line(vec![(0., -1.), (1., 1.)]);
        assert!(super::flattened(&[uptime.clone(), temp.clone()]));
        assert!(!super::flattened(&[temp.clone(), wave]));
        assert!(!super::flattened(&[uptime, flat]));
        assert!(!super::flattened(&[temp]));
    }

    #[test]
    fn every_series_shows_and_its_reading_keeps_its_widest_width() {
        let mut state = PlotState::new(false);
        let line = |text: String| Event::Line {
            text,
            level: None,
            module: None,
            location: None,
        };
        let many = (1..=40)
            .map(|index| format!("s{index}={index}"))
            .collect::<Vec<_>>()
            .join(" ");
        state.plot.push(0, &line(many));
        state.plot.push(1, &line("s1=-0.125".to_string()));
        state.measure();
        state.plot.push(2, &line("s1=2".to_string()));
        state.measure();
        assert_eq!(state.plot.series().len(), 40);
        assert!(state.plot.left_out().is_empty());
        assert_eq!(state.widths[0], 6);
        state.toggle("s7");
        assert!(state.hidden.contains("s7"));
        state.toggle("s7");
        assert!(state.hidden.is_empty());
    }

    #[test]
    fn the_time_axis_reads_as_minutes_and_seconds() {
        assert_eq!(clock(0., 2.), "00:00");
        assert_eq!(clock(75., 5.), "01:15");
        assert_eq!(clock(4.5, 0.5), "00:04.5");
        assert_eq!(clock(-3., 1.), "-00:03");
        assert_eq!(clock(59.97, 0.5), "01:00.0");
    }

    #[test]
    fn a_window_follows_the_newest_point_or_stays_where_it_was_frozen() {
        let mut state = PlotState::new(true);
        let line = |text: &str| Event::Line {
            text: text.to_string(),
            level: None,
            module: None,
            location: None,
        };
        let mut plot = espx_core::plot::Plot::new(6, 10);
        for (ts, text) in [(1_000, "a=1"), (5_000, "a=2"), (90_000, "a=3")] {
            plot.push(ts, &line(text));
        }
        state.plot = plot;
        assert_eq!(state.window(true), Some((30_000, 90_000)));
        state.span = Span::All;
        assert_eq!(state.window(true), Some((1_000, 90_000)));
        state.frozen = Some(5_000);
        assert_eq!(state.window(false), Some((1_000, 5_000)));
        state.span = Span::Minute;
        assert_eq!(state.window(false), Some((1_000, 5_000)));
    }
}
