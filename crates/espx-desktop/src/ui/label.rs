use super::{prelude::*, rems_from_px};
use crate::theme::{MONO_FONT, UI_FONT};
use gpui::{Action, FocusHandle, HighlightStyle, Modifiers, Rems, StyledText};
use std::ops::Range;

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

#[derive(Clone, Copy, Debug, Default)]
struct LabelStyle {
    size: LabelSize,
    color: Color,
    weight: Option<FontWeight>,
    font: LabelFont,
    truncate: bool,
    grow: bool,
    center: bool,
}

impl LabelStyle {
    fn container(self, cx: &App) -> Div {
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
            .when(self.truncate, |label| {
                label
                    .min_w_0()
                    .overflow_hidden()
                    .line_clamp(1)
                    .text_ellipsis()
            })
            .when(self.center, Styled::text_center)
    }
}

#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    style: LabelStyle,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Label {
        Label {
            text: text.into(),
            style: LabelStyle::default(),
        }
    }

    #[must_use]
    pub fn size(mut self, size: LabelSize) -> Label {
        self.style.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> Label {
        self.style.color = color;
        self
    }

    #[must_use]
    pub fn weight(mut self, weight: FontWeight) -> Label {
        self.style.weight = Some(weight);
        self
    }

    #[must_use]
    pub fn mono(mut self) -> Label {
        self.style.font = LabelFont::Mono;
        self
    }

    #[must_use]
    pub fn truncate(mut self) -> Label {
        self.style.truncate = true;
        self
    }

    #[must_use]
    pub fn grow(mut self) -> Label {
        self.style.grow = true;
        self
    }

    #[must_use]
    pub fn text_center(mut self) -> Label {
        self.style.center = true;
        self
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.style.container(cx).child(self.text)
    }
}

#[derive(IntoElement)]
pub struct HighlightedLabel {
    text: SharedString,
    positions: Vec<usize>,
    style: LabelStyle,
}

impl HighlightedLabel {
    pub fn new(text: impl Into<SharedString>, positions: Vec<usize>) -> HighlightedLabel {
        HighlightedLabel {
            text: text.into(),
            positions,
            style: LabelStyle::default(),
        }
    }

    #[must_use]
    pub fn size(mut self, size: LabelSize) -> HighlightedLabel {
        self.style.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> HighlightedLabel {
        self.style.color = color;
        self
    }

    #[must_use]
    pub fn mono(mut self) -> HighlightedLabel {
        self.style.font = LabelFont::Mono;
        self
    }

    #[must_use]
    pub fn truncate(mut self) -> HighlightedLabel {
        self.style.truncate = true;
        self
    }

    #[must_use]
    pub fn grow(mut self) -> HighlightedLabel {
        self.style.grow = true;
        self
    }
}

impl RenderOnce for HighlightedLabel {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let highlight = HighlightStyle {
            color: Some(Color::Accent.color(cx)),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let ranges = highlight_ranges(&self.text, &self.positions);
        self.style.container(cx).child(
            StyledText::new(self.text)
                .with_highlights(ranges.into_iter().map(|range| (range, highlight))),
        )
    }
}

fn highlight_ranges(text: &str, positions: &[usize]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for &position in positions {
        let Some(character) = text.get(position..).and_then(|rest| rest.chars().next()) else {
            continue;
        };
        let end = position + character.len_utf8();
        match ranges.last_mut() {
            Some(last) if last.end == position => last.end = end,
            Some(_) | None => ranges.push(position..end),
        }
    }
    ranges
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

    pub fn for_action_in(
        action: &dyn Action,
        focus: &FocusHandle,
        window: &Window,
    ) -> Option<KeyHint> {
        let binding = window.highest_precedence_binding_for_action_in(action, focus)?;
        let keys: Vec<String> = binding
            .keystrokes()
            .iter()
            .map(|keystroke| keystroke_text(*keystroke.modifiers(), keystroke.key()))
            .collect();
        Some(KeyHint::new(keys.join(" ")))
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

fn keystroke_text(modifiers: Modifiers, key: &str) -> String {
    let held = [
        (modifiers.function, "fn "),
        (modifiers.control, "⌃"),
        (modifiers.alt, "⌥"),
        (modifiers.shift, "⇧"),
        (modifiers.platform, "⌘"),
    ];
    let mut text: String = held
        .into_iter()
        .filter_map(|(down, glyph)| down.then_some(glyph))
        .collect();
    text.push_str(&key_text(key));
    text
}

fn key_text(key: &str) -> String {
    let glyph = match key {
        "escape" => "esc",
        "enter" => "↵",
        "backspace" => "⌫",
        "delete" => "⌦",
        "tab" => "⇥",
        "space" => "␣",
        "up" => "↑",
        "down" => "↓",
        "left" => "←",
        "right" => "→",
        other => return other.to_uppercase(),
    };
    glyph.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_ranges_merge_adjacent_characters() {
        assert_eq!(highlight_ranges("Toggle", &[0, 1, 2, 4]), [0..3, 4..5]);
        assert_eq!(highlight_ranges("Café ö", &[3, 6]), [3..5, 6..8]);
        let merged = highlight_ranges("Café", &[2, 3]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0], 2..5);
        assert!(highlight_ranges("abc", &[]).is_empty());
    }

    #[test]
    fn highlight_ranges_skip_positions_outside_the_text() {
        let kept = highlight_ranges("Café", &[4, 9, 0]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0], 0..1);
    }

    #[test]
    fn keystrokes_read_like_a_mac_menu() {
        let command = Modifiers {
            platform: true,
            ..Modifiers::default()
        };
        let command_shift = Modifiers {
            platform: true,
            shift: true,
            ..Modifiers::default()
        };
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert_eq!(keystroke_text(command_shift, "p"), "⇧⌘P");
        assert_eq!(keystroke_text(command, "."), "⌘.");
        assert_eq!(keystroke_text(control, "n"), "⌃N");
        assert_eq!(keystroke_text(Modifiers::default(), "escape"), "esc");
        assert_eq!(keystroke_text(command, "up"), "⌘↑");
    }
}
