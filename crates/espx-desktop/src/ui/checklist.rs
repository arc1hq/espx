use super::{
    prelude::*, Headline, HeadlineSize, Icon, IconName, IconSize, Label, LabelSize, ProgressBar,
};
use gpui::Hsla;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepState {
    Done,
    Busy,
    Waiting,
    Todo,
}

#[derive(IntoElement)]
pub struct ChecklistItem {
    title: SharedString,
    description: Option<SharedString>,
    state: StepState,
    actions: Vec<AnyElement>,
    number: usize,
    current: bool,
}

impl ChecklistItem {
    pub fn new(title: impl Into<SharedString>, state: StepState) -> ChecklistItem {
        ChecklistItem {
            title: title.into(),
            description: None,
            state,
            actions: Vec::new(),
            number: 0,
            current: false,
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> ChecklistItem {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn action(mut self, action: impl IntoElement) -> ChecklistItem {
        self.actions.push(action.into_any_element());
        self
    }

    fn marker(&self, cx: &App) -> Div {
        let colors = cx.theme().colors();
        let disc = || {
            h_flex()
                .size(px(20.))
                .flex_none()
                .justify_center()
                .rounded_full()
        };
        let ring = |border: Hsla| disc().border(px(1.5)).border_color(border);
        let number = |color: Color| {
            Label::new(self.number.to_string())
                .size(LabelSize::XSmall)
                .weight(FontWeight::SEMIBOLD)
                .color(color)
        };
        match (self.state, self.current) {
            (StepState::Done, _) => disc().bg(cx.theme().status().success).child(
                Icon::new(IconName::Check)
                    .size(IconSize::XSmall)
                    .color(Color::Inverse),
            ),
            (StepState::Busy, _) => disc().child(
                Icon::new(IconName::Loader)
                    .size(IconSize::Small)
                    .color(Color::Accent)
                    .spinning(),
            ),
            (StepState::Waiting | StepState::Todo, true) => ring(colors.text_accent)
                .bg(colors.accent_background)
                .child(number(Color::Accent)),
            (StepState::Waiting, false) => ring(colors.text_placeholder)
                .border_dashed()
                .child(number(Color::Placeholder)),
            (StepState::Todo, false) => ring(colors.border_strong).child(number(Color::Muted)),
        }
    }

    fn render_done(self, marker: Div) -> Div {
        h_flex()
            .gap(Spacing::Large.px())
            .px(Spacing::XLarge.px())
            .py(Spacing::Medium.px())
            .child(marker)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(Spacing::Medium.px())
                    .child(
                        div()
                            .flex_none()
                            .child(Label::new(self.title).color(Color::Muted)),
                    )
                    .when_some(self.description, |line, description| {
                        line.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Placeholder)
                                .grow()
                                .truncate(),
                        )
                    }),
            )
    }
}

impl RenderOnce for ChecklistItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let marker = self.marker(cx);
        if self.state == StepState::Done {
            return self.render_done(marker);
        }
        let highlight = cx.theme().colors().surface_subtle;
        h_flex()
            .items_start()
            .gap(Spacing::Large.px())
            .px(Spacing::XLarge.px())
            .py(Spacing::Large.px())
            .when(self.current, |item| item.bg(highlight))
            .child(marker)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(Spacing::XXSmall.px())
                    .child(Label::new(self.title).weight(FontWeight::MEDIUM))
                    .when_some(self.description, |column, description| {
                        column.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    })
                    .when(!self.actions.is_empty(), |column| {
                        column.child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .mt(Spacing::Medium.px())
                                .gap(Spacing::Small.px())
                                .children(self.actions),
                        )
                    }),
            )
    }
}

#[derive(IntoElement)]
pub struct Checklist {
    title: SharedString,
    description: Option<SharedString>,
    end_slot: Option<AnyElement>,
    items: Vec<ChecklistItem>,
}

impl Checklist {
    pub fn new(title: impl Into<SharedString>) -> Checklist {
        Checklist {
            title: title.into(),
            description: None,
            end_slot: None,
            items: Vec::new(),
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Checklist {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> Checklist {
        self.end_slot = Some(end.into_any_element());
        self
    }

    #[must_use]
    pub fn item(mut self, item: ChecklistItem) -> Checklist {
        self.items.push(item);
        self
    }

    #[must_use]
    pub fn items(mut self, items: impl IntoIterator<Item = ChecklistItem>) -> Checklist {
        self.items.extend(items);
        self
    }
}

fn progress(states: &[StepState]) -> (usize, Option<usize>) {
    let done = states
        .iter()
        .filter(|state| **state == StepState::Done)
        .count();
    let current = states.iter().position(|state| *state != StepState::Done);
    (done, current)
}

impl RenderOnce for Checklist {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let border = cx.theme().colors().border;
        let states: Vec<StepState> = self.items.iter().map(|item| item.state).collect();
        let (done, current) = progress(&states);
        let total = states.len();
        let fraction = if total == 0 {
            0.
        } else {
            done as f32 / total as f32
        };
        v_flex()
            .border_1()
            .border_color(border)
            .rounded(px(8.))
            .overflow_hidden()
            .child(
                h_flex()
                    .items_start()
                    .gap(Spacing::Large.px())
                    .px(Spacing::XLarge.px())
                    .pt(Spacing::Large.px())
                    .pb(Spacing::Medium.px())
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap(Spacing::XXSmall.px())
                            .child(
                                h_flex()
                                    .gap(Spacing::Medium.px())
                                    .child(Headline::new(self.title).size(HeadlineSize::Small))
                                    .child(
                                        Label::new(format!("{done} of {total}"))
                                            .size(LabelSize::XSmall)
                                            .color(Color::Placeholder),
                                    ),
                            )
                            .when_some(self.description, |header, description| {
                                header.child(
                                    Label::new(description)
                                        .size(LabelSize::Small)
                                        .color(Color::Muted),
                                )
                            }),
                    )
                    .children(self.end_slot.map(|end| div().flex_none().child(end))),
            )
            .child(ProgressBar::new(fraction))
            .children(self.items.into_iter().enumerate().map(|(index, item)| {
                let item = ChecklistItem {
                    number: index + 1,
                    current: current == Some(index),
                    ..item
                };
                div()
                    .when(index > 0, |row| row.border_t_1().border_color(border))
                    .child(item)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{progress, StepState};

    #[test]
    fn the_first_unfinished_step_is_current() {
        let states = [
            StepState::Done,
            StepState::Waiting,
            StepState::Todo,
            StepState::Done,
        ];
        assert_eq!(progress(&states), (2, Some(1)));
    }

    #[test]
    fn a_finished_checklist_has_no_current_step() {
        assert_eq!(progress(&[StepState::Done, StepState::Done]), (2, None));
        assert_eq!(progress(&[]), (0, None));
    }
}
