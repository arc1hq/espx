use super::{prelude::*, rems_from_px};
use crate::theme::{MONO_FONT, UI_FONT};
use gpui::Rems;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelSize {
    Large,
    #[default]
    Default,
    Small,
    XSmall,
}

impl LabelSize {
    pub fn rems(self) -> Rems {
        rems_from_px(match self {
            LabelSize::Large => 14.,
            LabelSize::Default => 13.,
            LabelSize::Small => 12.5,
            LabelSize::XSmall => 11.5,
        })
    }

    pub fn mono_rems(self) -> Rems {
        rems_from_px(match self {
            LabelSize::Large => 13.,
            LabelSize::Default => 12.,
            LabelSize::Small => 11.5,
            LabelSize::XSmall => 11.,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LabelFont {
    #[default]
    Ui,
    Mono,
}

#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    size: LabelSize,
    color: Color,
    weight: Option<FontWeight>,
    font: LabelFont,
    truncate: bool,
    grow: bool,
    center: bool,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Label {
        Label {
            text: text.into(),
            size: LabelSize::Default,
            color: Color::Default,
            weight: None,
            font: LabelFont::Ui,
            truncate: false,
            grow: false,
            center: false,
        }
    }

    #[must_use]
    pub fn size(mut self, size: LabelSize) -> Label {
        self.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> Label {
        self.color = color;
        self
    }

    #[must_use]
    pub fn weight(mut self, weight: FontWeight) -> Label {
        self.weight = Some(weight);
        self
    }

    #[must_use]
    pub fn mono(mut self) -> Label {
        self.font = LabelFont::Mono;
        self
    }

    #[must_use]
    pub fn truncate(mut self) -> Label {
        self.truncate = true;
        self
    }

    #[must_use]
    pub fn grow(mut self) -> Label {
        self.grow = true;
        self
    }

    #[must_use]
    pub fn text_center(mut self) -> Label {
        self.center = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (family, size) = match self.font {
            LabelFont::Ui => (UI_FONT, self.size.rems()),
            LabelFont::Mono => (MONO_FONT, self.size.mono_rems()),
        };
        div()
            .font_family(family)
            .text_size(size)
            .text_color(self.color.color(cx))
            .when_some(self.weight, Styled::font_weight)
            .when(self.grow, |label| label.flex_1().min_w_0())
            .when(self.truncate, |label| label.min_w_0().truncate())
            .when(self.center, Styled::text_center)
            .child(self.text)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeadlineSize {
    #[default]
    Large,
    Medium,
    Small,
}

#[derive(IntoElement)]
pub struct Headline {
    text: SharedString,
    size: HeadlineSize,
    color: Color,
}

impl Headline {
    pub fn new(text: impl Into<SharedString>) -> Headline {
        Headline {
            text: text.into(),
            size: HeadlineSize::Large,
            color: Color::Default,
        }
    }

    #[must_use]
    pub fn size(mut self, size: HeadlineSize) -> Headline {
        self.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> Headline {
        self.color = color;
        self
    }
}

impl RenderOnce for Headline {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = match self.size {
            HeadlineSize::Large => rems_from_px(18.),
            HeadlineSize::Medium => rems_from_px(14.),
            HeadlineSize::Small => rems_from_px(13.),
        };
        div()
            .text_size(size)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.color.color(cx))
            .child(self.text)
    }
}

#[derive(IntoElement)]
pub struct Tag {
    text: SharedString,
    tone: Option<Severity>,
    strong: bool,
}

impl Tag {
    pub fn new(text: impl Into<SharedString>, tone: Severity) -> Tag {
        Tag {
            text: text.into(),
            tone: Some(tone),
            strong: false,
        }
    }

    pub fn neutral(text: impl Into<SharedString>) -> Tag {
        Tag {
            text: text.into(),
            tone: None,
            strong: false,
        }
    }

    #[must_use]
    pub fn strong(mut self) -> Tag {
        self.strong = true;
        self
    }
}

impl RenderOnce for Tag {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (background, color) = match (self.tone, self.strong) {
            (Some(tone), true) => (tone.color().color(cx), Color::Inverse),
            (Some(tone), false) => (tone.background(cx), tone.color()),
            (None, _) => (cx.theme().colors().element_background, Color::Muted),
        };
        div()
            .flex_none()
            .px(px(6.))
            .rounded(px(4.))
            .bg(background)
            .child(
                Label::new(self.text)
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(color)
                    .weight(FontWeight::MEDIUM),
            )
    }
}

#[derive(IntoElement)]
pub struct KeyHint {
    keys: SharedString,
    color: Color,
}

impl KeyHint {
    pub fn new(keys: impl Into<SharedString>) -> KeyHint {
        KeyHint {
            keys: keys.into(),
            color: Color::Placeholder,
        }
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> KeyHint {
        self.color = color;
        self
    }
}

impl RenderOnce for KeyHint {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        Label::new(self.keys)
            .mono()
            .size(LabelSize::XSmall)
            .color(self.color)
    }
}
