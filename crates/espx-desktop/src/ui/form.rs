use super::{prelude::*, Icon, IconName, IconSize, Label, LabelSize};

#[derive(IntoElement)]
pub struct FormField {
    label: SharedString,
    optional: bool,
    description: Option<SharedString>,
    error: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl FormField {
    pub fn new(label: impl Into<SharedString>) -> FormField {
        FormField {
            label: label.into(),
            optional: false,
            description: None,
            error: None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn optional(mut self) -> FormField {
        self.optional = true;
        self
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> FormField {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> FormField {
        self.error = error.map(Into::into);
        self
    }
}

impl ParentElement for FormField {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FormField {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let note = match (self.error, self.description) {
            (Some(error), _) => Some(
                h_flex()
                    .gap(Spacing::XSmall.px())
                    .items_start()
                    .child(
                        div().pt(px(2.)).child(
                            Icon::new(IconName::CircleX)
                                .size(IconSize::XSmall)
                                .color(Color::Error),
                        ),
                    )
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new(error)
                                .size(LabelSize::XSmall)
                                .color(Color::Error),
                        ),
                    ),
            ),
            (None, Some(description)) => Some(
                h_flex().child(
                    div().w_full().min_w_0().child(
                        Label::new(description)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    ),
                ),
            ),
            (None, None) => None,
        };
        v_flex()
            .gap(Spacing::XSmall.px())
            .child(
                h_flex()
                    .gap(Spacing::Small.px())
                    .child(
                        Label::new(self.label)
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM),
                    )
                    .when(self.optional, |row| {
                        row.child(
                            Label::new("Optional")
                                .size(LabelSize::XSmall)
                                .color(Color::Placeholder),
                        )
                    }),
            )
            .children(self.children)
            .children(note)
    }
}
