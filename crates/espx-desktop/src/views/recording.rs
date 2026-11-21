use super::output::OutputView;
use super::recordings::{facts, moment_label, moment_tone, problem_tags};
use super::{dispatch, CloseRecording, ConfirmDeleteRecording};
use crate::live::{self, Now};
use crate::replay::{Playback, Replay, ReplayId, SPEEDS};
use crate::store::Store;
use espx_core::recording::{MomentKind, Summary};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    clock_of, Button, ButtonSize, ButtonStyle, Headline, Icon, IconName, IconSize, Indicator,
    InputEvent, InputField, Label, LabelSize, Mark, Page as PageLayout, SegmentedControl,
    StatusStrip, TextInput, Timeline,
};
use gpui::{
    actions, AnyElement, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyBinding, Render,
    Subscription, Task, Window,
};

actions!(recording, [CancelRecordingRename]);

const RENAME: &str = "RecordingRename";
const RENAME_WIDTH: f32 = 320.;
const MARKS: usize = 400;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "escape",
        CancelRecordingRename,
        Some(RENAME),
    )]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Jump {
    Boot,
    Panic,
    Exception,
    Unplugged,
}

impl Jump {
    const ALL: [Jump; 4] = [Jump::Panic, Jump::Exception, Jump::Boot, Jump::Unplugged];

    fn matches(self, kind: &MomentKind) -> bool {
        match (self, kind) {
            (Jump::Boot, MomentKind::Boot { .. })
            | (Jump::Panic, MomentKind::Panic { .. })
            | (Jump::Exception, MomentKind::Exception { .. })
            | (Jump::Unplugged, MomentKind::Unplugged) => true,
            (Jump::Boot | Jump::Panic | Jump::Exception | Jump::Unplugged, _) => false,
        }
    }

    fn label(self, count: usize) -> String {
        let (one, many) = match self {
            Jump::Boot => ("boot", "boots"),
            Jump::Panic => ("panic", "panics"),
            Jump::Exception => ("exception", "exceptions"),
            Jump::Unplugged => ("unplug", "unplugs"),
        };
        format!("{count} {}", if count == 1 { one } else { many })
    }

    fn color(self) -> Color {
        match self {
            Jump::Panic | Jump::Exception => Color::Error,
            Jump::Boot | Jump::Unplugged => Color::Muted,
        }
    }
}

struct Rename {
    input: Entity<TextInput>,
    error: Option<SharedString>,
    saving: Option<Task<gpui::Result<()>>>,
    _submitted: Subscription,
}

pub struct RecordingView {
    focus: FocusHandle,
    store: Entity<Store>,
    id: ReplayId,
    output: Option<Entity<OutputView>>,
    rename: Option<Rename>,
    jumped: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for RecordingView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RecordingView {
    pub fn new(
        store: Entity<Store>,
        id: ReplayId,
        cx: &mut Context<RecordingView>,
    ) -> RecordingView {
        let mut subscriptions = vec![cx.observe(&store, |_, _, cx| cx.notify())];
        if let Some(replay) = store.read(cx).replay(id).cloned() {
            subscriptions.push(cx.observe(&replay, |_, _, cx| cx.notify()));
        }
        RecordingView {
            focus: cx.focus_handle(),
            store,
            id,
            output: None,
            rename: None,
            jumped: None,
            _subscriptions: subscriptions,
        }
    }

    fn replay(&self, cx: &App) -> Option<Entity<Replay>> {
        self.store.read(cx).replay(self.id).cloned()
    }

    pub fn start_rename(&mut self, window: &mut Window, cx: &mut Context<RecordingView>) {
        let Some(replay) = self.replay(cx) else {
            return;
        };
        let current = replay.read(cx).details.name.clone().unwrap_or_default();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("Boot loop after the OTA update", cx);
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

    fn save_rename(&mut self, window: &mut Window, cx: &mut Context<RecordingView>) {
        let Some(replay) = self.replay(cx) else {
            return;
        };
        let Some(rename) = self.rename.as_mut() else {
            return;
        };
        if rename.saving.is_some() {
            return;
        }
        let name = rename.input.read(cx).text().to_string();
        let path = replay.read(cx).path.clone();
        let saved = self
            .store
            .update(cx, |_, cx| Store::rename_recording(path, name, cx));
        rename.saving = Some(cx.spawn_in(window, async move |this, cx| {
            let result = saved.await?;
            this.update_in(cx, |view, window, cx| match result {
                Ok(_) => view.finish_rename(window, cx),
                Err(error) => {
                    if let Some(rename) = view.rename.as_mut() {
                        rename.error = Some(error.into());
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
        _: &CancelRecordingRename,
        window: &mut Window,
        cx: &mut Context<RecordingView>,
    ) {
        self.finish_rename(window, cx);
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<RecordingView>) {
        self.rename = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn jump_to(&mut self, moment: usize, cx: &mut Context<RecordingView>) {
        let Some(replay) = self.replay(cx) else {
            return;
        };
        let index = replay
            .read(cx)
            .opened
            .as_ref()
            .and_then(|opened| opened.summary.moments.get(moment))
            .map(|moment| moment.index);
        let Some(index) = index else {
            return;
        };
        self.jumped = Some(moment);
        let sequence = replay.update(cx, |replay, cx| replay.seek(index, cx));
        if let (Some(sequence), Some(output)) = (sequence, self.output.as_ref()) {
            output.update(cx, |output, cx| output.reveal(sequence, cx));
        }
        cx.notify();
    }

    fn scrub(&mut self, at: f32, cx: &mut Context<RecordingView>) {
        let Some(replay) = self.replay(cx) else {
            return;
        };
        let sequence = replay.update(cx, |replay, cx| replay.scrub(at, cx));
        if let Some(output) = self.output.as_ref() {
            output.update(cx, |output, cx| match sequence {
                Some(sequence) => output.reveal(sequence, cx),
                None => output.follow_to_end(cx),
            });
        }
        cx.notify();
    }

    fn jump(&mut self, jump: Jump, cx: &mut Context<RecordingView>) {
        let Some(replay) = self.replay(cx) else {
            return;
        };
        let next = replay.read(cx).opened.as_ref().and_then(|opened| {
            let moments = &opened.summary.moments;
            let after = self.jumped.map_or(0, |last| last + 1);
            moments
                .iter()
                .enumerate()
                .skip(after)
                .chain(moments.iter().enumerate().take(after))
                .find(|(_, moment)| jump.matches(&moment.kind))
                .map(|(at, _)| at)
        });
        if let Some(next) = next {
            self.jump_to(next, cx);
        }
    }

    fn title(&self, replay: &Replay, now: &Now, cx: &Context<RecordingView>) -> AnyElement {
        let Some(rename) = self.rename.as_ref() else {
            return h_flex()
                .flex_1()
                .min_w_0()
                .gap(Spacing::Medium.px())
                .child(
                    div()
                        .id("recording-title")
                        .min_w_0()
                        .when(replay.managed, |title| {
                            title.cursor_pointer().on_click(cx.listener(
                                |view, _: &ClickEvent, window, cx| {
                                    view.start_rename(window, cx);
                                },
                            ))
                        })
                        .child(Headline::new(replay.title(now))),
                )
                .when(replay.managed, |title| {
                    title.child(
                        Button::new("recording-rename", "Rename")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .icon(IconName::Pencil)
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.start_rename(window, cx);
                            })),
                    )
                })
                .into_any_element();
        };
        let saving = rename.saving.is_some();
        let message = rename.error.clone().map_or_else(
            || {
                Label::new("A name says what this recording shows. Named recordings are never deleted to make room.")
                    .size(LabelSize::Small)
                    .color(Color::Muted)
            },
            |error| Label::new(error).size(LabelSize::Small).color(Color::Error),
        );
        v_flex()
            .flex_1()
            .min_w_0()
            .key_context(RENAME)
            .on_action(cx.listener(RecordingView::cancel_rename))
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

    fn header(&self, replay: &Replay, cx: &Context<RecordingView>) -> AnyElement {
        let now = Now::system();
        let store = self.store.read(cx);
        let saved = store.saved_recording(&replay.path);
        let summary = replay.opened.as_ref().map(|opened| &opened.summary);
        let mut line = Vec::new();
        if let Some(board) = saved.map(|file| store.saved_board(file)) {
            line.push(board);
        }
        if let Some(project) = replay
            .details
            .project
            .as_ref()
            .and_then(|dir| dir.file_name())
        {
            line.push(project.to_string_lossy().into_owned());
        }
        if replay.details.name.is_some() {
            if let Some(started) = replay.started() {
                line.push(now.day_and_time(started));
            }
        }
        if let Some(summary) = summary {
            line.push(facts(summary));
        }
        if let Some(file) = saved {
            line.push(espx_desktop::ui::bytes_text(file.bytes));
        }
        let reveal = replay.path.clone();
        v_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pt(Spacing::XLarge.px())
            .pb(Spacing::Medium.px())
            .gap(Spacing::Small.px())
            .child(
                h_flex()
                    .gap(Spacing::Small.px())
                    .items_start()
                    .child(self.title(replay, &now, cx))
                    .child(
                        Button::new("recording-reveal", "Show in Finder")
                            .size(ButtonSize::Compact)
                            .style(ButtonStyle::Subtle)
                            .icon(IconName::Folder)
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                    )
                    .when(replay.managed, |actions| {
                        actions.child(
                            Button::new("recording-delete", "Delete…")
                                .size(ButtonSize::Compact)
                                .style(ButtonStyle::Subtle)
                                .icon(IconName::Trash)
                                .color(Color::Error)
                                .on_click(dispatch(ConfirmDeleteRecording {
                                    path: replay.path.clone(),
                                })),
                        )
                    })
                    .child(
                        Button::new("recording-close", "Close")
                            .size(ButtonSize::Compact)
                            .style(ButtonStyle::Subtle)
                            .icon(IconName::Close)
                            .on_click(dispatch(CloseRecording { replay: replay.id })),
                    ),
            )
            .child(
                h_flex()
                    .gap(Spacing::Small.px())
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .child(Label::new(line.join(" · ")).color(Color::Muted).truncate()),
                    )
                    .children(summary.into_iter().flat_map(problem_tags)),
            )
            .into_any_element()
    }

    fn moments(replay: &Replay, summary: &Summary, cx: &Context<RecordingView>) -> AnyElement {
        let started = summary.started.unwrap_or_default();
        let total = summary.duration_ms().max(1);
        let marks = summary
            .moments
            .iter()
            .take(MARKS)
            .map(|moment| {
                let at = moment.ts.saturating_sub(started) as f32 / total as f32;
                Mark::new(
                    at,
                    format!(
                        "{} · {}",
                        live::uptime(moment.ts.saturating_sub(started)),
                        moment_label(&moment.kind)
                    ),
                )
                .tone(moment_tone(&moment.kind))
            })
            .collect::<Vec<_>>();
        let playhead = replay.playhead();
        let view = cx.entity().downgrade();
        let jumps = Jump::ALL.into_iter().filter_map(|jump| {
            let count = summary.count(|kind| jump.matches(kind));
            (count > 0).then(|| {
                let view = view.clone();
                Button::new(("recording-jump", jump as usize), jump.label(count))
                    .size(ButtonSize::Compact)
                    .style(ButtonStyle::Subtle)
                    .icon(IconName::ArrowRight)
                    .color(jump.color())
                    .on_click(move |_, _, cx| {
                        view.update(cx, |view, cx| view.jump(jump, cx)).ok();
                    })
            })
        });
        let jumps: Vec<Button> = jumps.collect();
        let scrubbed = view.clone();
        let timeline = Timeline::new("recording-timeline")
            .marks(marks)
            .playhead(playhead)
            .duration(summary.duration_ms())
            .on_mark(move |index, _, cx| {
                view.update(cx, |view, cx| view.jump_to(index, cx)).ok();
            })
            .on_seek(move |at, _, cx| {
                scrubbed.update(cx, |view, cx| view.scrub(at, cx)).ok();
            });
        v_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pb(Spacing::Small.px())
            .gap(Spacing::XSmall.px())
            .when(!jumps.is_empty(), |column| {
                column.child(
                    h_flex()
                        .gap(Spacing::XSmall.px())
                        .child(
                            Label::new("Jump to")
                                .size(LabelSize::Small)
                                .color(Color::Placeholder),
                        )
                        .children(jumps),
                )
            })
            .child(timeline)
            .into_any_element()
    }

    fn speed(replay: &Replay, handle: &Entity<Replay>) -> SegmentedControl {
        SPEEDS.into_iter().fold(
            SegmentedControl::new("recording-speed").size(ButtonSize::Compact),
            |control, speed| {
                let handle = handle.clone();
                control.option(
                    format!("{speed}×"),
                    replay.speed == speed,
                    move |_, _, cx| {
                        handle.update(cx, |replay, cx| replay.set_speed(speed, cx));
                    },
                )
            },
        )
    }

    fn status(replay: &Replay, handle: &Entity<Replay>) -> StatusStrip {
        let button = |id: &'static str, label: &'static str, icon: IconName| {
            Button::new(id, label).size(ButtonSize::Compact).icon(icon)
        };
        let act = |run: fn(&mut Replay, &mut Context<Replay>)| {
            let handle = handle.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                handle.update(cx, run);
            }
        };
        let controls = |main: Button, extra: Option<Button>| {
            h_flex()
                .gap(Spacing::Small.px())
                .child(RecordingView::speed(replay, handle))
                .children(extra)
                .child(main)
        };
        let total = replay
            .opened
            .as_ref()
            .map_or(0, |opened| opened.summary.duration_ms());
        let progress = format!(
            "{} of {}",
            live::uptime(replay.elapsed()),
            live::uptime(total)
        );
        match &replay.state {
            Playback::Loading => StatusStrip::new("Reading the recording").leading(
                Icon::new(IconName::Loader)
                    .spinning()
                    .size(IconSize::Small)
                    .color(Color::Muted),
            ),
            Playback::Shown => StatusStrip::new("Showing everything")
                .leading(Indicator::idle())
                .end_slot(controls(
                    Button::new(
                        "recording-play",
                        replay.cursor.map_or_else(
                            || "Play".to_string(),
                            |_| format!("Play from {}", clock_of(replay.cursor_ms())),
                        ),
                    )
                    .size(ButtonSize::Compact)
                    .icon(IconName::Play)
                    .style(ButtonStyle::Filled)
                    .on_click(act(Replay::play)),
                    None,
                )),
            Playback::Playing => StatusStrip::new(format!("Playing at {}×", replay.speed))
                .tone(Some(Severity::Success))
                .leading(Indicator::dot(Color::Success))
                .detail(progress)
                .progress(Some(replay.fraction()))
                .end_slot(controls(
                    button("recording-pause", "Pause", IconName::Pause)
                        .on_click(act(Replay::pause)),
                    Some(
                        button("recording-all", "Show all", IconName::ArrowDown)
                            .style(ButtonStyle::Subtle)
                            .on_click(act(Replay::show_all)),
                    ),
                )),
            Playback::Paused => StatusStrip::new("Paused")
                .leading(Indicator::dot(Color::Warning))
                .detail(progress)
                .progress(Some(replay.fraction()))
                .end_slot(controls(
                    button("recording-resume", "Resume", IconName::Play)
                        .style(ButtonStyle::Filled)
                        .on_click(act(Replay::resume)),
                    Some(
                        button("recording-all", "Show all", IconName::ArrowDown)
                            .style(ButtonStyle::Subtle)
                            .on_click(act(Replay::show_all)),
                    ),
                )),
            Playback::Finished => StatusStrip::new("Played to the end")
                .leading(
                    Icon::new(IconName::CircleCheck)
                        .size(IconSize::Small)
                        .color(Color::Success),
                )
                .end_slot(controls(
                    button("recording-again", "Play again", IconName::Play)
                        .on_click(act(Replay::play)),
                    None,
                )),
            Playback::Failed(message) => StatusStrip::new(message.clone())
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                ),
        }
    }
}

impl Render for RecordingView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<RecordingView>,
    ) -> impl IntoElement {
        let root = v_flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context("RecordingView");
        let Some(handle) = self.replay(cx) else {
            return root;
        };
        let console = handle.read(cx).console.clone();
        let output = OutputView::reuse(
            &mut self.output,
            &console,
            "This recording holds no output",
            cx,
        );
        let replay = handle.read(cx);
        let moments = replay
            .opened
            .as_ref()
            .map(|opened| RecordingView::moments(replay, &opened.summary, cx));
        root.child(self.header(replay, cx))
            .children(moments)
            .child(RecordingView::status(replay, &handle))
            .child(v_flex().flex_1().min_h_0().child(output))
    }
}
