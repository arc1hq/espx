use super::{prelude::*, rems_from_px};
use crate::theme::{MONO_FONT, UI_FONT};
use gpui::{
    point, Action, AvailableSpace, Bounds, Element, FocusHandle, GlobalElementId, HighlightStyle,
    InspectorElementId, KeyBinding, LayoutId, Modifiers, Pixels, Rems, ShapedLine, Size, Style,
    StyledText, TextAlign, TextRun, TextStyle,
};
use std::ops::Range;
use std::panic::Location;

const ELLIPSIS: &str = "…";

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
            .when(self.center, Styled::text_center)
    }

    fn element(
        self,
        text: SharedString,
        highlights: Vec<(Range<usize>, HighlightStyle)>,
        cx: &App,
    ) -> Div {
        let container = self.container(cx);
        if self.truncate {
            container.child(TruncatedText { text, highlights })
        } else if highlights.is_empty() {
            container.child(text)
        } else {
            container.child(StyledText::new(text).with_highlights(highlights))
        }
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
        self.style.element(self.text, Vec::new(), cx)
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
        let highlights = highlight_ranges(&self.text, &self.positions)
            .into_iter()
            .map(|range| (range, highlight))
            .collect();
        self.style.element(self.text, highlights, cx)
    }
}

struct TruncatedText {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

struct TruncatedLayout {
    style: TextStyle,
    font_size: Pixels,
    line_height: Pixels,
    runs: Vec<TextRun>,
}

fn text_runs(
    text: &str,
    style: &TextStyle,
    highlights: &[(Range<usize>, HighlightStyle)],
) -> Vec<TextRun> {
    let mut runs = Vec::new();
    let mut at = 0;
    for (range, highlight) in highlights {
        if range.start > at {
            runs.push(style.to_run(range.start - at));
        }
        runs.push(style.clone().highlight(*highlight).to_run(range.len()));
        at = range.end;
    }
    if text.len() > at {
        runs.push(style.to_run(text.len() - at));
    }
    runs
}

impl Element for TruncatedText {
    type RequestLayoutState = TruncatedLayout;
    type PrepaintState = Option<ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, TruncatedLayout) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size());
        let runs = text_runs(&self.text, &style, &self.highlights);
        let width = window
            .text_system()
            .shape_line(self.text.clone(), font_size, &runs, None)
            .width;
        let mut layout = Style::default();
        layout.min_size.width = px(0.).into();
        let layout_id = window.request_measured_layout(layout, move |known, available, _, _| {
            let fitted = known.width.unwrap_or(match available.width {
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::Definite(_) | AvailableSpace::MaxContent => width,
            });
            Size {
                width: fitted,
                height: line_height,
            }
        });
        (
            layout_id,
            TruncatedLayout {
                style,
                font_size,
                line_height,
                runs,
            },
        )
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut TruncatedLayout,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<ShapedLine> {
        let mut runs = layout.runs.clone();
        let text = cx
            .text_system()
            .line_wrapper(layout.style.font(), layout.font_size)
            .truncate_line(self.text.clone(), bounds.size.width, ELLIPSIS, &mut runs);
        Some(
            window
                .text_system()
                .shape_line(text, layout.font_size, &runs, None),
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut TruncatedLayout,
        line: &mut Option<ShapedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(line) = line.as_ref() else {
            return;
        };
        let slack = (bounds.size.width - line.width).max(px(0.));
        let offset = match layout.style.text_align {
            TextAlign::Left => px(0.),
            TextAlign::Center => slack / 2.,
            TextAlign::Right => slack,
        };
        line.paint(
            point(bounds.origin.x + offset, bounds.origin.y),
            layout.line_height,
            window,
            cx,
        )
        .ok();
    }
}

impl IntoElement for TruncatedText {
    type Element = TruncatedText;

    fn into_element(self) -> TruncatedText {
        self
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
        Some(KeyHint::new(binding_text(&binding)))
    }

    pub fn for_action(action: &dyn Action, cx: &App) -> Vec<KeyHint> {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap
            .bindings_for_action(action)
            .rev()
            .map(|binding| KeyHint::new(binding_text(binding)))
            .collect()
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

fn binding_text(binding: &KeyBinding) -> String {
    let keys: Vec<String> = binding
        .keystrokes()
        .iter()
        .map(|keystroke| keystroke_text(*keystroke.modifiers(), keystroke.key()))
        .collect();
    keys.join(" ")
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
