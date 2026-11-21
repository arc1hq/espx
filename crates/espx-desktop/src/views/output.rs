use super::plot::{self as plotting, PlotState, Span};
use super::{dispatch, StartRecording, ToggleRecording};
use crate::console::{Console, Entry, Note};
use crate::live;
use crate::session::Problem;
use espx_core::event::{Event, Frame, Level};
use espx_core::hub::Since;
use espx_desktop::settings::{OutputClock, SettingsStore};
use espx_desktop::theme::MONO_FONT;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    rems_from_px, Button, ButtonSize, ButtonStyle, ContextMenu, IconName, Label, LabelSize,
    MenuEntry, Page, RecordingBadge, SegmentedControl, Tag,
};
use gpui::{
    list, Entity, ListAlignment, ListOffset, ListState, Pixels, StyleRefinement, Subscription,
    WeakEntity,
};
use jiff::tz::TimeZone;
use std::collections::VecDeque;

const STICK: f32 = 48.;
const REVEAL_ABOVE: usize = 3;
const OVERDRAW: f32 = 400.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelFilter {
    All,
    Warnings,
    Errors,
}

impl LevelFilter {
    fn admits(self, level: Option<Level>) -> bool {
        match self {
            LevelFilter::All => true,
            LevelFilter::Warnings => level.is_some_and(|level| level >= Level::Warn),
            LevelFilter::Errors => level == Some(Level::Error),
        }
    }
}

fn line_level(text: &str, level: Option<Level>) -> Option<Level> {
    level.or_else(|| Level::of_text(text))
}

fn visible(entry: &Entry, filter: LevelFilter) -> bool {
    match entry {
        Entry::Device { event, .. } => match event {
            Event::Line { text, level, .. } => filter.admits(line_level(text, *level)),
            Event::Panic { .. } | Event::Exception { .. } => filter.admits(Some(Level::Error)),
            Event::Warning { .. } | Event::Detached { .. } => filter.admits(Some(Level::Warn)),
            Event::Boot { .. } | Event::Reset | Event::Reconnected { .. } => filter.admits(None),
            Event::Bytes { .. }
            | Event::Diagnostic(_)
            | Event::Size(_)
            | Event::Expected { .. }
            | Event::Rejected { .. }
            | Event::Matched { .. }
            | Event::Timeout { .. }
            | Event::Done
            | Event::Attached { .. }
            | Event::Flashing { .. }
            | Event::Flashed { .. } => false,
        },
        Entry::Note { note, .. } => filter.admits(match note {
            Note::Failure => Some(Level::Error),
            Note::Build | Note::Clean | Note::Flash | Note::Sent | Note::Stop => None,
        }),
    }
}

fn elapsed(ts: u64, start: u64) -> String {
    let tenths = ts.saturating_sub(start) / 100;
    format!(
        "{:02}:{:02}.{}",
        tenths / 600,
        (tenths / 10) % 60,
        tenths % 10
    )
}

fn level_label(level: Option<Level>) -> (&'static str, Color) {
    match level {
        Some(Level::Error) => ("ERROR", Color::Error),
        Some(Level::Warn) => ("WARN", Color::Warning),
        Some(Level::Info) => ("INFO", Color::Success),
        Some(Level::Debug) => ("DEBUG", Color::Placeholder),
        Some(Level::Trace) => ("TRACE", Color::Placeholder),
        None => ("", Color::Placeholder),
    }
}

#[derive(Clone)]
enum Stamps {
    Elapsed(u64),
    Clock(TimeZone),
}

impl Stamps {
    fn format(&self, ts: u64) -> String {
        match self {
            Stamps::Elapsed(start) => elapsed(ts, *start),
            Stamps::Clock(zone) => live::clock(ts, zone),
        }
    }
}

fn time(ts: u64, stamps: Option<&Stamps>) -> Option<Label> {
    Some(
        Label::new(stamps?.format(ts))
            .mono()
            .size(LabelSize::XSmall)
            .color(Color::Disabled),
    )
}

enum Detail {
    Prose(String),
    Code(String),
}

fn marker(
    ts: u64,
    stamps: Option<&Stamps>,
    tag: Tag,
    text: String,
    detail: Option<Detail>,
) -> AnyElement {
    h_flex()
        .px(Page::MARGIN.px())
        .py(Spacing::XXSmall.px())
        .my(Spacing::XXSmall.px())
        .gap(Spacing::Large.px())
        .items_start()
        .children(time(ts, stamps))
        .child(div().flex_none().child(tag))
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .child(Label::new(text).size(LabelSize::Small).color(Color::Muted))
                .when_some(detail, |column, detail| {
                    column.child(match detail {
                        Detail::Prose(text) => Label::new(text)
                            .size(LabelSize::Small)
                            .color(Color::Placeholder),
                        Detail::Code(text) => Label::new(text)
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Placeholder),
                    })
                }),
        )
        .into_any_element()
}

fn frame_line(frame: &Frame) -> String {
    let Some(function) = frame.function.as_deref() else {
        return format!("0x{:08x}", frame.address);
    };
    match (&frame.file, frame.line) {
        (Some(file), Some(line)) => format!("at {function}  {file}:{line}"),
        (Some(file), None) => format!("at {function}  {file}"),
        (None, _) => format!("at {function}  0x{:08x}", frame.address),
    }
}

const ADDRESSES_ONLY: &str = "Only addresses: the monitor does not know which firmware is on the board. Run the board's project here to see function names and lines.";

fn crash(label: &'static str, message: String, frames: &[Frame], cx: &App) -> AnyElement {
    let status = cx.theme().status();
    let place = frames
        .iter()
        .find_map(|frame| Some(format!("{}:{}", frame.file.as_deref()?, frame.line?)));
    let unresolved = !frames.is_empty() && frames.iter().all(|frame| frame.function.is_none());
    h_flex()
        .mx(Page::MARGIN.px())
        .my(Spacing::XSmall.px())
        .px(Spacing::Medium.px())
        .py(Spacing::Medium.px())
        .gap(px(10.))
        .items_start()
        .rounded(px(6.))
        .border_1()
        .border_color(status.error.opacity(0.25))
        .bg(status.error_background)
        .child(
            div()
                .flex_none()
                .pt(px(1.))
                .child(Tag::new(label, Severity::Error).strong()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(Spacing::Small.px())
                .child(Label::new(message))
                .when(!frames.is_empty(), |column| {
                    column.child(v_flex().children(frames.iter().take(12).map(|frame| {
                        Label::new(frame_line(frame))
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                    })))
                })
                .when(unresolved, |column| {
                    column.child(
                        Label::new(ADDRESSES_ONLY)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                }),
        )
        .when_some(place, |block, place| {
            block.child(
                div().flex_none().child(
                    Label::new(place)
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Error),
                ),
            )
        })
        .into_any_element()
}

fn line(
    ts: u64,
    stamps: Option<&Stamps>,
    text: &str,
    level: Option<Level>,
    location: Option<&str>,
) -> AnyElement {
    let (label, color) = level_label(line_level(text, level));
    h_flex()
        .items_start()
        .px(Page::MARGIN.px())
        .gap(px(12.))
        .font_family(MONO_FONT)
        .text_size(rems_from_px(12.))
        .line_height(rems_from_px(20.))
        .children(time(ts, stamps))
        .child(
            div().w(px(42.)).flex_none().child(
                Label::new(label)
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(color),
            ),
        )
        .child(div().w_full().min_w_0().child(text.to_string()))
        .when_some(location, |row, location| {
            row.child(
                div().flex_none().child(
                    Label::new(location.to_string())
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
            )
        })
        .into_any_element()
}

fn entry(entry: &Entry, stamps: Option<&Stamps>, cx: &App) -> Option<AnyElement> {
    Some(match entry {
        Entry::Note {
            ts,
            note,
            text,
            detail,
        } => {
            let tag = match note {
                Note::Build => Tag::neutral("build"),
                Note::Clean => Tag::neutral("clean"),
                Note::Flash => Tag::neutral("flash"),
                Note::Sent => Tag::new("sent", Severity::Info),
                Note::Stop => Tag::neutral("stopped"),
                Note::Failure => Tag::new("failed", Severity::Error),
            };
            let detail = detail.clone().map(|detail| match note {
                Note::Failure | Note::Stop => Detail::Prose(detail),
                Note::Build | Note::Clean | Note::Flash | Note::Sent => Detail::Code(detail),
            });
            marker(*ts, stamps, tag, text.clone(), detail)
        }
        Entry::Device { ts, event } => match event {
            Event::Line {
                text,
                level,
                location,
                ..
            } => line(*ts, stamps, text, *level, location.as_deref()),
            Event::Boot { reason, raw, .. } => marker(
                *ts,
                stamps,
                Tag::new("boot", Severity::Success),
                format!("Started after a {}", reason.describe()),
                Some(Detail::Code(raw.clone())),
            ),
            Event::Reset => marker(
                *ts,
                stamps,
                Tag::neutral("reset"),
                "Board reset".into(),
                None,
            ),
            Event::Detached { path } => marker(
                *ts,
                stamps,
                Tag::new("unplugged", Severity::Warning),
                "The board went away. Plug it back in to keep watching.".into(),
                Some(Detail::Code(path.clone())),
            ),
            Event::Reconnected { path } => marker(
                *ts,
                stamps,
                Tag::new("back", Severity::Success),
                "The board is back".into(),
                Some(Detail::Code(path.clone())),
            ),
            Event::Warning { message } => marker(
                *ts,
                stamps,
                Tag::new("warning", Severity::Warning),
                message.clone(),
                None,
            ),
            Event::Panic { message, frames } => crash("panic", message.clone(), frames, cx),
            Event::Exception { kind, frames, .. } => crash("exception", kind.clone(), frames, cx),
            Event::Bytes { .. }
            | Event::Diagnostic(_)
            | Event::Size(_)
            | Event::Expected { .. }
            | Event::Rejected { .. }
            | Event::Matched { .. }
            | Event::Timeout { .. }
            | Event::Done
            | Event::Attached { .. }
            | Event::Flashing { .. }
            | Event::Flashed { .. } => return None,
        },
    })
}

pub fn problem(index: usize, problem: &Problem) -> AnyElement {
    let (tag, message, place) = match problem {
        Problem::Diagnostic(diagnostic) => {
            let severity = if diagnostic.level == "error" {
                Severity::Error
            } else {
                Severity::Warning
            };
            let code = diagnostic.code.as_ref().map_or_else(
                || diagnostic.level.clone(),
                |code| format!("{} {code}", diagnostic.level),
            );
            (
                Tag::new(code, severity),
                diagnostic.message.clone(),
                diagnostic.place(),
            )
        }
        Problem::Crash { message, place } => (
            Tag::new("panic", Severity::Error).strong(),
            message.clone(),
            place.clone(),
        ),
    };
    h_flex()
        .id(("problem", index))
        .items_start()
        .gap(Spacing::Large.px())
        .px(Page::MARGIN.px())
        .py(Spacing::Medium.px())
        .child(div().pt(px(1.)).child(tag))
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .child(Label::new(message))
                .when_some(place, |column, place| {
                    column.child(
                        Label::new(place)
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Placeholder),
                    )
                }),
        )
        .into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    Lines,
    Plot,
}

pub struct OutputView {
    console: Entity<Console>,
    shown: Shown,
    plot: PlotState,
    filter: LevelFilter,
    follow: bool,
    list: ListState,
    rows: VecDeque<u64>,
    revision: u64,
    generation: u64,
    end: u64,
    measured: Option<(Option<OutputClock>, Pixels)>,
    placeholder: SharedString,
    recorder: Option<Recorder>,
    highlight: Option<u64>,
    _subscriptions: [Subscription; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorder {
    pub board: String,
    pub recording: Option<(String, String)>,
    pub changing: bool,
}

impl OutputView {
    pub fn new(
        console: Entity<Console>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<OutputView>,
    ) -> OutputView {
        let subscriptions = [
            cx.observe(&console, |_, _, cx| cx.notify()),
            cx.observe_global::<SettingsStore>(|_, cx| cx.notify()),
        ];
        let bounded = console.read(cx).is_bounded();
        let mut view = OutputView {
            console,
            shown: Shown::Lines,
            plot: PlotState::new(bounded),
            filter: LevelFilter::All,
            follow: cx.settings().output.follow,
            list: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            rows: VecDeque::new(),
            revision: 0,
            generation: 0,
            end: 0,
            measured: None,
            placeholder: placeholder.into(),
            recorder: None,
            highlight: None,
            _subscriptions: subscriptions,
        };
        view.rebuild(cx);
        view
    }

    pub fn reuse<V: 'static>(
        slot: &mut Option<Entity<OutputView>>,
        console: &Entity<Console>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<V>,
    ) -> AnyElement {
        if let Some(view) = slot
            .as_ref()
            .filter(|view| view.read(cx).console == *console)
        {
            return OutputView::cached(view.clone());
        }
        let console = console.clone();
        let placeholder = placeholder.into();
        let view = cx.new(|cx| OutputView::new(console, placeholder, cx));
        *slot = Some(view.clone());
        OutputView::cached(view)
    }

    pub fn set_recorder(
        slot: Option<&Entity<OutputView>>,
        recorder: Option<Recorder>,
        cx: &mut App,
    ) {
        let Some(view) = slot else {
            return;
        };
        view.update(cx, |view, cx| {
            if view.recorder != recorder {
                view.recorder = recorder;
                cx.notify();
            }
        });
    }

    pub fn reveal(&mut self, sequence: u64, cx: &mut Context<OutputView>) {
        self.sync(cx);
        let index = self.rows.partition_point(|shown| *shown < sequence);
        let Some(found) = self.rows.get(index).or_else(|| self.rows.back()).copied() else {
            return;
        };
        let index = self.rows.partition_point(|shown| *shown < found);
        self.follow = false;
        self.plot.sync(self.console.read(cx));
        self.plot.freeze();
        self.highlight = Some(found);
        self.list.scroll_to(ListOffset {
            item_ix: index.saturating_sub(REVEAL_ABOVE),
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    pub fn follow_to_end(&mut self, cx: &mut Context<OutputView>) {
        self.sync(cx);
        self.follow = true;
        self.highlight = None;
        self.scroll_to_end();
        cx.notify();
    }

    fn cached(view: Entity<OutputView>) -> AnyElement {
        view.cached(StyleRefinement::default().flex_1().min_h_0().w_full())
            .into_any_element()
    }

    fn rebuild(&mut self, cx: &App) {
        let console = self.console.read(cx);
        let filter = self.filter;
        self.rows = (console.first()..console.end())
            .filter(|sequence| {
                console
                    .get(*sequence)
                    .is_some_and(|entry| visible(entry, filter))
            })
            .collect();
        self.revision = console.revision();
        self.generation = console.generation();
        self.end = console.end();
        self.highlight = None;
        self.list.reset(self.rows.len());
        if self.follow {
            self.scroll_to_end();
        }
    }

    fn sync(&mut self, cx: &App) -> bool {
        let console = self.console.read(cx);
        if console.revision() == self.revision {
            return false;
        }
        if console.generation() != self.generation {
            self.rebuild(cx);
            return true;
        }
        self.revision = console.revision();
        let first = console.first();
        let gone = self
            .rows
            .iter()
            .take_while(|sequence| **sequence < first)
            .count();
        if gone > 0 {
            self.rows.drain(..gone);
            self.list.splice(0..gone, 0);
        }
        let filter = self.filter;
        let shown = self.rows.len();
        self.rows
            .extend((self.end.max(first)..console.end()).filter(|sequence| {
                console
                    .get(*sequence)
                    .is_some_and(|entry| visible(entry, filter))
            }));
        self.list.splice(shown..shown, self.rows.len() - shown);
        self.end = console.end();
        true
    }

    fn remeasure(&mut self, key: (Option<OutputClock>, Pixels)) {
        if self.measured == Some(key) {
            return;
        }
        if self.measured.is_some() {
            let top = self.list.logical_scroll_top();
            let count = self.rows.len();
            self.list.splice(0..count, count);
            self.list.scroll_to(top);
        }
        self.measured = Some(key);
    }

    fn at_bottom(&self) -> bool {
        let Some(last) = self.rows.len().checked_sub(1) else {
            return true;
        };
        let viewport = self.list.viewport_bounds();
        self.list
            .bounds_for_item(last)
            .is_some_and(|item| item.bottom() - viewport.bottom() < px(STICK))
    }

    fn scroll_to_end(&self) {
        self.list.scroll_to(ListOffset {
            item_ix: self.rows.len(),
            offset_in_item: px(0.),
        });
    }

    fn set_filter(&mut self, filter: LevelFilter, cx: &mut Context<OutputView>) {
        if self.filter != filter {
            self.filter = filter;
            self.rebuild(cx);
        }
        cx.notify();
    }

    fn toggle_follow(&mut self, cx: &mut Context<OutputView>) {
        self.follow = !self.follow;
        if !self.follow {
            self.plot.freeze();
        }
        if self.follow {
            self.highlight = None;
            self.scroll_to_end();
        }
        cx.notify();
    }

    fn toolbar(&self, cx: &mut Context<OutputView>) -> Div {
        let view = cx.entity().downgrade();
        let levels = [
            ("All", LevelFilter::All),
            ("Warnings", LevelFilter::Warnings),
            ("Errors", LevelFilter::Errors),
        ]
        .into_iter()
        .fold(
            SegmentedControl::new("level").size(ButtonSize::Compact),
            |control, (label, value)| {
                let view = view.clone();
                control.option(label, self.filter == value, move |_, _, cx| {
                    view.update(cx, |view, cx| view.set_filter(value, cx)).ok();
                })
            },
        );
        let shown = [("Lines", Shown::Lines), ("Plot", Shown::Plot)]
            .into_iter()
            .fold(
                SegmentedControl::new("shown").size(ButtonSize::Compact),
                |control, (label, value)| {
                    let view = view.clone();
                    control.option(label, self.shown == value, move |_, _, cx| {
                        view.update(cx, |view, cx| {
                            view.shown = value;
                            cx.notify();
                        })
                        .ok();
                    })
                },
            );
        let spans = Span::ALL.into_iter().fold(
            SegmentedControl::new("span").size(ButtonSize::Compact),
            |control, (value, label)| {
                let view = view.clone();
                control.option(label, self.plot.span == value, move |_, _, cx| {
                    view.update(cx, |view, cx| {
                        view.plot.span = value;
                        cx.notify();
                    })
                    .ok();
                })
            },
        );
        let console = self.console.clone();
        h_flex()
            .flex_none()
            .gap(px(8.))
            .px(Page::MARGIN.px())
            .py(Spacing::XSmall.px())
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(shown)
            .map(|bar| match self.shown {
                Shown::Lines => bar.child(levels),
                Shown::Plot => bar.child(spans).child(
                    Button::new("split-plot", "Split")
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .toggle_state(self.plot.split)
                        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                            view.plot.split = !view.plot.split;
                            cx.notify();
                        })),
                ),
            })
            .child(div().flex_1())
            .children(self.recorder.clone().map(recorder_control))
            .child(
                Button::new("follow-output", "Follow")
                    .style(ButtonStyle::Subtle)
                    .size(ButtonSize::Compact)
                    .icon(IconName::ArrowDown)
                    .toggle_state(self.follow)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.toggle_follow(cx))),
            )
            .child(
                Button::new("clear-output", "Clear")
                    .style(ButtonStyle::Subtle)
                    .size(ButtonSize::Compact)
                    .on_click(move |_, _, cx| console.update(cx, Console::clear)),
            )
    }
}

pub fn recorder(store: &crate::store::Store, board: String) -> Recorder {
    let recording = store.recording(&board).map(|recording| {
        (
            live::uptime(store.now.saturating_sub(recording.since)),
            espx_desktop::ui::bytes_text(recording.bytes),
        )
    });
    let changing = store.recording_changing(&board);
    Recorder {
        board,
        recording,
        changing,
    }
}

fn recorder_control(recorder: Recorder) -> AnyElement {
    let Recorder {
        board,
        recording,
        changing,
    } = recorder;
    let toggle = ToggleRecording {
        board: board.clone(),
    };
    let Some((elapsed, size)) = recording else {
        let record = Button::new("record", "Record")
            .style(ButtonStyle::Subtle)
            .size(ButtonSize::Compact)
            .icon(IconName::Record)
            .busy(changing)
            .on_click(dispatch(toggle.clone()));
        return ContextMenu::new("record-menu", record)
            .entries(vec![
                MenuEntry::action("Record from now", toggle).icon(IconName::Record),
                MenuEntry::action(
                    "Record from the last boot",
                    StartRecording {
                        board,
                        since: Since::Boot,
                    },
                )
                .icon(IconName::Refresh),
            ])
            .into_any_element();
    };
    RecordingBadge::new("recording-badge", format!("REC {elapsed}"))
        .detail(size)
        .stopping(changing)
        .on_stop(dispatch(toggle))
        .into_any_element()
}

fn row(
    view: &WeakEntity<OutputView>,
    index: usize,
    stamps: Option<&Stamps>,
    cx: &App,
) -> AnyElement {
    let mut highlighted = false;
    let drawn = view.upgrade().and_then(|view| {
        let view = view.read(cx);
        let sequence = *view.rows.get(index)?;
        highlighted = view.highlight == Some(sequence);
        let shown = view.console.read(cx).get(sequence)?;
        entry(shown, stamps, cx)
    });
    let colors = cx.theme().colors();
    v_flex()
        .w_full()
        .when(highlighted, |row| row.bg(colors.ghost_element_selected))
        .children(drawn)
        .into_any_element()
}

impl Render for OutputView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<OutputView>) -> impl IntoElement {
        let stuck = self.follow && self.at_bottom();
        if self.sync(cx) && stuck {
            self.scroll_to_end();
        }
        let output = &cx.settings().output;
        let clock = output.timestamps.then_some(output.clock);
        let stamps = clock.map(|clock| match clock {
            OutputClock::Elapsed => Stamps::Elapsed(self.console.read(cx).started()),
            OutputClock::Local => Stamps::Clock(TimeZone::system()),
        });
        self.remeasure((clock, window.rem_size()));
        let console = self.console.read(cx);
        self.plot.sync(console);
        let started = console.started();
        let toolbar = self.toolbar(cx);
        let body = if self.shown == Shown::Plot {
            let view = cx.entity().downgrade();
            let toggle = move |name: String, cx: &mut App| {
                view.update(cx, |view, cx| {
                    view.plot.toggle(&name);
                    cx.notify();
                })
                .ok();
            };
            let view = cx.entity().downgrade();
            let split = move |cx: &mut App| {
                view.update(cx, |view, cx| {
                    view.plot.split = true;
                    cx.notify();
                })
                .ok();
            };
            plotting::body(&self.plot, self.follow, started, toggle, split, cx)
        } else if self.rows.is_empty() {
            h_flex()
                .flex_1()
                .items_start()
                .justify_center()
                .pt(Spacing::XXLarge.px())
                .child(
                    Label::new(self.placeholder.clone())
                        .size(LabelSize::Small)
                        .color(Color::Placeholder),
                )
                .into_any_element()
        } else {
            let view = cx.entity().downgrade();
            list(self.list.clone(), move |index, _, cx| {
                row(&view, index, stamps.as_ref(), cx)
            })
            .flex_1()
            .min_h_0()
            .pt(Spacing::XSmall.px())
            .pb(Spacing::Medium.px())
            .into_any_element()
        };
        v_flex().size_full().min_h_0().child(toolbar).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{visible, LevelFilter};
    use crate::console::{Entry, Note};
    use espx_core::event::{Event, Level};

    fn line(text: &str, level: Option<Level>) -> Entry {
        Entry::Device {
            ts: 0,
            event: Event::Line {
                text: text.to_string(),
                level,
                module: None,
                location: None,
            },
        }
    }

    #[test]
    fn filters_lines_by_level() {
        let warning = line("careful", Some(Level::Warn));
        let plain = line("hello", None);
        let prefixed = line("ERROR - broke", None);
        assert!(visible(&plain, LevelFilter::All));
        assert!(!visible(&plain, LevelFilter::Warnings));
        assert!(visible(&warning, LevelFilter::Warnings));
        assert!(!visible(&warning, LevelFilter::Errors));
        assert!(visible(&prefixed, LevelFilter::Errors));
    }

    #[test]
    fn leaves_out_events_it_does_not_draw() {
        let flashing = Entry::Device {
            ts: 0,
            event: Event::Flashing {
                percent: 50,
                offset: Some(0x10000),
            },
        };
        let done = Entry::Device {
            ts: 0,
            event: Event::Done,
        };
        assert!(!visible(&flashing, LevelFilter::All));
        assert!(!visible(&done, LevelFilter::All));
        assert!(visible(
            &Entry::Device {
                ts: 0,
                event: Event::Reset
            },
            LevelFilter::All
        ));
        assert!(visible(
            &Entry::note(Note::Failure, "failed", None),
            LevelFilter::Errors
        ));
    }
}
