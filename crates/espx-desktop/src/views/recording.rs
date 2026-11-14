use super::output::OutputView;
use super::{dispatch, CloseRecording};
use crate::live::Now;
use crate::replay::{Playback, Replay, ReplayId};
use crate::store::Store;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, Headline, Icon, IconName, IconSize, Indicator, Label,
    LabelSize, Page as PageLayout, StatusStrip,
};
use gpui::{AnyElement, ClickEvent, Context, Entity, Render, Window};

pub struct RecordingView {
    store: Entity<Store>,
    id: ReplayId,
    output: Option<Entity<OutputView>>,
}

impl RecordingView {
    pub fn new(store: Entity<Store>, id: ReplayId) -> RecordingView {
        RecordingView {
            store,
            id,
            output: None,
        }
    }

    fn header(replay: &Replay) -> AnyElement {
        let path = replay.path.clone();
        let when = replay.recorded_at.map(|ts| Now::system().time_of(ts));
        let summary = match (when, replay.events) {
            (Some(when), events) => format!("Recorded {when} · {events} events"),
            (None, _) => "Reading the recording".to_string(),
        };
        v_flex()
            .flex_none()
            .px(PageLayout::MARGIN.px())
            .pt(Spacing::XLarge.px())
            .pb(Spacing::Medium.px())
            .gap(Spacing::Small.px())
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Headline::new(replay.title())),
                    )
                    .child(
                        Button::new("recording-reveal", "Show in Finder")
                            .size(ButtonSize::Compact)
                            .style(ButtonStyle::Subtle)
                            .icon(IconName::Folder)
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .child(
                        Button::new("recording-close", "Close")
                            .size(ButtonSize::Compact)
                            .style(ButtonStyle::Subtle)
                            .icon(IconName::Close)
                            .on_click(dispatch(CloseRecording { replay: replay.id })),
                    ),
            )
            .child(Label::new(summary).color(Color::Muted))
            .child(
                Label::new(replay.path.display().to_string())
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder)
                    .truncate(),
            )
            .into_any_element()
    }

    fn status(replay: &Replay, handle: &Entity<Replay>) -> StatusStrip {
        let play = |id: &'static str, label: &'static str, fast: bool| {
            let handle = handle.clone();
            Button::new(id, label)
                .size(ButtonSize::Compact)
                .icon(IconName::Play)
                .on_click(move |_: &ClickEvent, _, cx| {
                    handle.update(cx, |replay, cx| replay.play(fast, cx));
                })
        };
        let again = || {
            h_flex()
                .gap(px(6.))
                .child(play("recording-play", "Play again", false))
                .child(play("recording-fast", "Play fast", true))
        };
        let spinner = Icon::new(IconName::Loader)
            .spinning()
            .size(IconSize::Small)
            .color(Color::Muted);
        match &replay.state {
            Playback::Loading => StatusStrip::new("Opening the recording").leading(spinner),
            Playback::Playing { fast } => {
                let stop = handle.clone();
                StatusStrip::new(format!("Playing {}", replay.title()))
                    .tone(Some(Severity::Success))
                    .leading(Indicator::dot(Color::Success))
                    .detail(if *fast {
                        "as fast as it can"
                    } else {
                        "with the gaps it was recorded with"
                    })
                    .end_slot(
                        Button::new("recording-stop", "Stop")
                            .size(ButtonSize::Compact)
                            .icon(IconName::Stop)
                            .on_click(move |_: &ClickEvent, _, cx| {
                                stop.update(cx, Replay::stop);
                            }),
                    )
            }
            Playback::Finished => StatusStrip::new("Played to the end")
                .leading(
                    Icon::new(IconName::CircleCheck)
                        .size(IconSize::Small)
                        .color(Color::Success),
                )
                .end_slot(again()),
            Playback::Stopped => StatusStrip::new("Stopped")
                .leading(Indicator::idle())
                .end_slot(again()),
            Playback::Failed(message) => StatusStrip::new(message.clone())
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                )
                .end_slot(again()),
        }
    }
}

impl Render for RecordingView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<RecordingView>,
    ) -> impl IntoElement {
        let root = v_flex().size_full();
        let Some(handle) = self.store.read(cx).replay(self.id).cloned() else {
            return root;
        };
        let console = handle.read(cx).console.clone();
        let output = OutputView::reuse(
            &mut self.output,
            &console,
            "Nothing played from this recording yet",
            cx,
        );
        let replay = handle.read(cx);
        root.child(RecordingView::header(replay))
            .child(RecordingView::status(replay, &handle))
            .child(div().flex_1().min_h_0().child(output))
    }
}
