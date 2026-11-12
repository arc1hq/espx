use crate::console::{Console, Entry, Note};
use crate::session::Problem;
use espx_core::event::{Event, Frame, Level};
use espx_desktop::theme::MONO_FONT;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    rems_from_px, Button, ButtonSize, ButtonStyle, IconName, Label, LabelSize, SegmentedControl,
    Tag,
};
use gpui::{Entity, ScrollHandle, Subscription};

const STICK: f32 = 48.;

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

pub fn visible(entry: &Entry, filter: LevelFilter) -> bool {
    let severity = match entry {
        Entry::Device { event, .. } => match event {
            Event::Line { text, level, .. } => line_level(text, *level),
            Event::Panic { .. } | Event::Exception { .. } => Some(Level::Error),
            Event::Warning { .. } | Event::Detached { .. } => Some(Level::Warn),
            _ => None,
        },
        Entry::Note { note, .. } => match note {
            Note::Failure => Some(Level::Error),
            Note::Build | Note::Flash | Note::Sent | Note::Stop => None,
        },
    };
    filter.admits(severity)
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

fn time(ts: u64, start: Option<u64>) -> Option<Label> {
    Some(
        Label::new(elapsed(ts, start?))
            .mono()
            .size(LabelSize::XSmall)
            .color(Color::Disabled),
    )
}

fn marker(
    ts: u64,
    start: Option<u64>,
    tag: Tag,
    text: String,
    detail: Option<String>,
) -> AnyElement {
    h_flex()
        .px(Spacing::Large.px())
        .py(Spacing::XXSmall.px())
        .my(Spacing::XXSmall.px())
        .gap(Spacing::Large.px())
        .children(time(ts, start))
        .child(tag)
        .child(
            Label::new(text)
                .size(LabelSize::Small)
                .color(Color::Muted)
                .grow(),
        )
        .when_some(detail, |row, detail| {
            row.child(
                Label::new(detail)
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
        })
        .into_any_element()
}

fn frame_line(frame: &Frame) -> String {
    let function = frame.function.as_deref().unwrap_or("??");
    match (&frame.file, frame.line) {
        (Some(file), Some(line)) => format!("at {function}  {file}:{line}"),
        (Some(file), None) => format!("at {function}  {file}"),
        (None, _) => format!("at {function}  0x{:08x}", frame.address),
    }
}

fn crash(label: &'static str, message: String, frames: &[Frame], cx: &App) -> AnyElement {
    let status = cx.theme().status();
    let place = frames
        .iter()
        .find_map(|frame| Some(format!("{}:{}", frame.file.as_deref()?, frame.line?)));
    v_flex()
        .mx(Spacing::Large.px())
        .my(Spacing::XSmall.px())
        .rounded(px(6.))
        .border_1()
        .border_color(status.error.opacity(0.25))
        .bg(status.error_background)
        .child(
            h_flex()
                .gap(px(10.))
                .px(Spacing::Medium.px())
                .py(Spacing::Small.px())
                .child(Tag::new(label, Severity::Error).strong())
                .child(Label::new(message).grow())
                .when_some(place, |header, place| {
                    header.child(
                        Label::new(place)
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Error),
                    )
                }),
        )
        .when(!frames.is_empty(), |block| {
            block.child(
                v_flex()
                    .px(Spacing::Medium.px())
                    .pb(Spacing::Medium.px())
                    .children(frames.iter().take(12).map(|frame| {
                        Label::new(frame_line(frame))
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                    })),
            )
        })
        .into_any_element()
}

fn line(
    ts: u64,
    start: Option<u64>,
    text: &str,
    level: Option<Level>,
    location: Option<&str>,
) -> AnyElement {
    let (label, color) = level_label(line_level(text, level));
    h_flex()
        .items_start()
        .px(Spacing::Large.px())
        .gap(px(12.))
        .font_family(MONO_FONT)
        .text_size(rems_from_px(12.))
        .line_height(rems_from_px(20.))
        .children(time(ts, start))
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

pub fn entry(entry: &Entry, start: Option<u64>, cx: &App) -> Option<AnyElement> {
    Some(match entry {
        Entry::Note {
            ts,
            note,
            text,
            detail,
        } => {
            let tag = match note {
                Note::Build => Tag::neutral("build"),
                Note::Flash => Tag::neutral("flash"),
                Note::Sent => Tag::new("sent", Severity::Info),
                Note::Stop => Tag::neutral("stopped"),
                Note::Failure => Tag::new("failed", Severity::Error),
            };
            marker(*ts, start, tag, text.clone(), detail.clone())
        }
        Entry::Device { ts, event } => match event {
            Event::Line {
                text,
                level,
                location,
                ..
            } => line(*ts, start, text, *level, location.as_deref()),
            Event::Boot { reason, raw, .. } => marker(
                *ts,
                start,
                Tag::new("boot", Severity::Success),
                format!("Started after a {}", reason.describe()),
                Some(raw.clone()),
            ),
            Event::Reset => marker(
                *ts,
                start,
                Tag::neutral("reset"),
                "Board reset".into(),
                None,
            ),
            Event::Detached { path } => marker(
                *ts,
                start,
                Tag::new("unplugged", Severity::Warning),
                "The board went away. Plug it back in to keep watching.".into(),
                Some(path.clone()),
            ),
            Event::Reconnected { path } => marker(
                *ts,
                start,
                Tag::new("back", Severity::Success),
                "The board is back".into(),
                Some(path.clone()),
            ),
            Event::Warning { message } => marker(
                *ts,
                start,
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
        .px(Spacing::Large.px())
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

pub struct OutputView {
    console: Entity<Console>,
    filter: LevelFilter,
    follow: bool,
    scroll: ScrollHandle,
    seen: u64,
    placeholder: SharedString,
    _console_changes: Subscription,
}

impl OutputView {
    pub fn new(
        console: Entity<Console>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<OutputView>,
    ) -> OutputView {
        let changes = cx.observe(&console, |_, _, cx| cx.notify());
        OutputView {
            console,
            filter: LevelFilter::All,
            follow: cx.settings().output.follow,
            scroll: ScrollHandle::new(),
            seen: 0,
            placeholder: placeholder.into(),
            _console_changes: changes,
        }
    }

    pub fn reuse<V: 'static>(
        slot: &mut Option<Entity<OutputView>>,
        console: &Entity<Console>,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<V>,
    ) -> Entity<OutputView> {
        if let Some(view) = slot
            .as_ref()
            .filter(|view| view.read(cx).console == *console)
        {
            return view.clone();
        }
        let console = console.clone();
        let placeholder = placeholder.into();
        let view = cx.new(|cx| OutputView::new(console, placeholder, cx));
        *slot = Some(view.clone());
        view
    }

    fn set_filter(&mut self, filter: LevelFilter, cx: &mut Context<OutputView>) {
        self.filter = filter;
        cx.notify();
    }

    fn toggle_follow(&mut self, cx: &mut Context<OutputView>) {
        self.follow = !self.follow;
        if self.follow {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn stick(&mut self, revision: u64) {
        if revision == self.seen {
            return;
        }
        let distance = self.scroll.max_offset().height + self.scroll.offset().y;
        if self.follow && (self.seen == 0 || distance < px(STICK)) {
            self.scroll.scroll_to_bottom();
        }
        self.seen = revision;
    }

    fn toolbar(&self, cx: &mut Context<OutputView>) -> Div {
        let view = cx.entity().downgrade();
        let levels = [
            ("All", LevelFilter::All),
            ("Warnings", LevelFilter::Warnings),
            ("Errors", LevelFilter::Errors),
        ]
        .into_iter()
        .fold(SegmentedControl::new("level"), |control, (label, value)| {
            let view = view.clone();
            control.option(label, self.filter == value, move |_, _, cx| {
                view.update(cx, |view, cx| view.set_filter(value, cx)).ok();
            })
        });
        let console = self.console.clone();
        h_flex()
            .flex_none()
            .gap(px(8.))
            .px(Spacing::Large.px())
            .py(Spacing::XSmall.px())
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(levels)
            .child(div().flex_1())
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

impl Render for OutputView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<OutputView>) -> impl IntoElement {
        let console = self.console.read(cx);
        let revision = console.revision();
        let start = cx.settings().output.timestamps.then_some(console.started());
        let filter = self.filter;
        let entries: Vec<AnyElement> = console
            .entries()
            .iter()
            .filter(|entry| visible(entry, filter))
            .filter_map(|entry| self::entry(entry, start, cx))
            .collect();
        self.stick(revision);
        let toolbar = self.toolbar(cx);
        let placeholder = entries.is_empty().then(|| {
            h_flex()
                .flex_1()
                .justify_center()
                .pt(Spacing::XXLarge.px())
                .child(
                    Label::new(self.placeholder.clone())
                        .size(LabelSize::Small)
                        .color(Color::Placeholder),
                )
        });
        v_flex().flex_1().min_h_0().child(toolbar).child(
            div()
                .id("stream")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .pt(Spacing::XSmall.px())
                .pb(Spacing::Medium.px())
                .children(placeholder)
                .children(entries),
        )
    }
}
