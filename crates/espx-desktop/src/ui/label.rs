use super::{prelude::*, rems_from_px, ButtonSize, ClickHandler, IconButton, IconName, Indicator};
use crate::theme::{MONO_FONT, UI_FONT};
use gpui::{
    relative, svg, Action, AvailableSpace, Bounds, FocusHandle, GlobalElementId, HighlightStyle,
    InspectorElementId, KeyBinding, Keystroke, LayoutId, Modifiers, Pixels, Rems, Size, StyledText,
    WrappedLine,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum LabelWrap {
    #[default]
    Greedy,
    Balance,
    Truncate,
}

#[derive(Clone, Copy, Debug, Default)]
struct LabelStyle {
    size: LabelSize,
    color: Color,
    weight: Option<FontWeight>,
    font: LabelFont,
    wrap: LabelWrap,
    grow: bool,
    center: bool,
    measure: Option<usize>,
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
            .when(self.wrap == LabelWrap::Truncate, |label| {
                label
                    .min_w_0()
                    .overflow_x_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
            })
            .when(self.center, Styled::text_center)
    }

    fn element(
        self,
        text: SharedString,
        highlights: Vec<(Range<usize>, HighlightStyle)>,
        cx: &App,
    ) -> Div {
        let container = self.container(cx);
        let prose = match self.wrap {
            LabelWrap::Balance => true,
            LabelWrap::Greedy => self.measure.is_some(),
            LabelWrap::Truncate => false,
        };
        if highlights.is_empty() && prose {
            container.child(Prose::new(
                text,
                self.wrap == LabelWrap::Balance,
                self.measure,
            ))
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
    pub const MEASURE: usize = 65;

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
        self.style.wrap = LabelWrap::Truncate;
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

    #[must_use]
    pub fn balance(mut self) -> Label {
        self.style.wrap = LabelWrap::Balance;
        self
    }

    #[must_use]
    pub fn measure(mut self, characters: usize) -> Label {
        self.style.measure = Some(characters);
        self
    }

    #[must_use]
    pub fn description(self) -> Label {
        self.balance().measure(Label::MEASURE)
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
        self.style.wrap = LabelWrap::Truncate;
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

struct Prose {
    text: SharedString,
    balance: bool,
    measure: Option<usize>,
    layout: Rc<RefCell<Option<ProseLayout>>>,
}

struct ProseLayout {
    lines: Vec<WrappedLine>,
    line_height: Pixels,
}

impl Prose {
    fn new(text: SharedString, balance: bool, measure: Option<usize>) -> Prose {
        Prose {
            text,
            balance,
            measure,
            layout: Rc::default(),
        }
    }
}

impl Element for Prose {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(
            style
                .line_height
                .to_pixels(font_size.into(), window.rem_size()),
        );
        let runs = vec![style.to_run(self.text.len())];
        let readable = self.measure.map(|characters| {
            let zero = window
                .text_system()
                .layout_line("0", font_size, &[style.to_run(1)], None);
            zero.width * characters as f32
        });
        let text = self.text.clone();
        let balance = self.balance;
        let layout = Rc::clone(&self.layout);
        let id = window.request_measured_layout(
            gpui::Style::default(),
            move |known, available, window, _cx| {
                let room = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
                });
                let limit = match (room, readable) {
                    (Some(room), Some(readable)) => Some(room.min(readable)),
                    (room, readable) => room.or(readable),
                };
                let shape = |width: Option<Pixels>| {
                    window
                        .text_system()
                        .shape_text(text.clone(), font_size, &runs, width, None)
                        .map(|lines| lines.into_iter().collect::<Vec<_>>())
                        .unwrap_or_default()
                };
                let width = match limit {
                    Some(limit) if balance => Some(balanced_width(limit, |width| {
                        line_count(&shape(Some(width)))
                    })),
                    other => other,
                };
                let lines = shape(width);
                let mut size: Size<Pixels> = Size::default();
                for line in &lines {
                    let line_size = line.size(line_height);
                    size.height += line_size.height;
                    size.width = size.width.max(line_size.width).ceil();
                }
                layout
                    .borrow_mut()
                    .replace(ProseLayout { lines, line_height });
                size
            },
        );
        (id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        let align = window.text_style().text_align;
        let mut origin = bounds.origin;
        for line in &layout.lines {
            if line
                .paint(origin, layout.line_height, align, Some(bounds), window, cx)
                .is_err()
            {
                return;
            }
            origin.y += line.size(layout.line_height).height;
        }
    }
}

fn line_count(lines: &[WrappedLine]) -> usize {
    lines
        .iter()
        .map(|line| line.wrap_boundaries().len() + 1)
        .sum()
}

fn balanced_width(limit: Pixels, mut lines_at: impl FnMut(Pixels) -> usize) -> Pixels {
    let lines = lines_at(limit);
    if lines <= 1 {
        return limit;
    }
    let mut fits = limit;
    let mut narrow = limit / lines as f32;
    while fits - narrow > px(1.) {
        let middle = (fits + narrow) / 2.;
        if lines_at(middle) <= lines {
            fits = middle;
        } else {
            narrow = middle;
        }
    }
    fits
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    Icon(IconName),
    Text(SharedString),
}

#[derive(IntoElement)]
pub struct KeyHint {
    strokes: Vec<Vec<Key>>,
    size: LabelSize,
    color: Color,
}

impl KeyHint {
    pub fn new(source: &'static str) -> KeyHint {
        KeyHint::of(parse_keys(source))
    }

    fn of(strokes: Vec<Vec<Key>>) -> KeyHint {
        KeyHint {
            strokes,
            size: LabelSize::Default,
            color: Color::Placeholder,
        }
    }

    pub fn for_binding(binding: &KeyBinding) -> KeyHint {
        KeyHint::of(binding_keys(binding))
    }

    pub fn for_action_in(
        action: &dyn Action,
        focus: &FocusHandle,
        window: &Window,
    ) -> Option<KeyHint> {
        let binding = window.highest_precedence_binding_for_action_in(action, focus)?;
        Some(KeyHint::for_binding(&binding))
    }

    pub fn for_action(action: &dyn Action, cx: &App) -> Vec<KeyHint> {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        keymap
            .bindings_for_action(action)
            .rev()
            .map(KeyHint::for_binding)
            .collect()
    }

    #[must_use]
    pub fn size(mut self, size: LabelSize) -> KeyHint {
        self.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> KeyHint {
        self.color = color;
        self
    }
}

fn key_rems(size: LabelSize) -> Rems {
    rems_from_px(match size {
        LabelSize::Large => 13.,
        LabelSize::Default => 12.,
        LabelSize::Small => 11.5,
        LabelSize::XSmall => 11.,
    })
}

impl RenderOnce for KeyHint {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = key_rems(self.size);
        let color = self.color.color(cx);
        h_flex()
            .flex_none()
            .gap(Spacing::XSmall.px())
            .children(self.strokes.into_iter().map(|stroke| {
                h_flex().flex_none().children(stroke.into_iter().map(|key| {
                    match key {
                        Key::Icon(name) => svg()
                            .path(name.path())
                            .size(size)
                            .flex_none()
                            .text_color(color)
                            .into_any_element(),
                        Key::Text(text) => h_flex()
                            .flex_none()
                            .justify_center()
                            .h(size)
                            .min_w(size)
                            .font_family(UI_FONT)
                            .text_size(size)
                            .line_height(relative(1.))
                            .text_color(color)
                            .child(text)
                            .into_any_element(),
                    }
                }))
            }))
    }
}

fn binding_keys(binding: &KeyBinding) -> Vec<Vec<Key>> {
    binding
        .keystrokes()
        .iter()
        .map(|keystroke| keystroke_keys(*keystroke.modifiers(), keystroke.key()))
        .collect()
}

fn parse_keys(source: &'static str) -> Vec<Vec<Key>> {
    source
        .split_whitespace()
        .map(|part| match Keystroke::parse(part) {
            Ok(keystroke) => keystroke_keys(keystroke.modifiers, &keystroke.key),
            Err(_) => vec![Key::Text(part.to_uppercase().into())],
        })
        .collect()
}

const MAC: bool = cfg!(target_os = "macos");

fn keystroke_keys(modifiers: Modifiers, key: &str) -> Vec<Key> {
    keys_on(MAC, modifiers, key)
}

fn keys_on(mac: bool, modifiers: Modifiers, key: &str) -> Vec<Key> {
    let held = [
        (modifiers.function, IconName::Keyboard, "Fn"),
        (modifiers.control, IconName::Control, "Ctrl"),
        (modifiers.alt, IconName::Option, "Alt"),
        (modifiers.shift, IconName::Shift, "Shift"),
        (modifiers.platform, IconName::Command, SUPER),
    ];
    let mut keys: Vec<Key> = held
        .into_iter()
        .filter(|(down, _, _)| *down)
        .map(|(_, icon, name)| match (mac, name) {
            (true, "Fn") => Key::Text("fn".into()),
            (true, _) => Key::Icon(icon),
            (false, _) => Key::Text(format!("{name}+").into()),
        })
        .collect();
    keys.push(key_cap(mac, key));
    if mac {
        keys
    } else {
        joined(keys)
    }
}

fn joined(keys: Vec<Key>) -> Vec<Key> {
    let mut joined: Vec<Key> = Vec::new();
    for key in keys {
        match (joined.last_mut(), key) {
            (Some(Key::Text(before)), Key::Text(text)) => {
                *before = format!("{before}{text}").into();
            }
            (_, key) => joined.push(key),
        }
    }
    joined
}

const SUPER: &str = if cfg!(windows) { "Win" } else { "Super" };

fn key_cap(mac: bool, key: &str) -> Key {
    let named = match key {
        "cmd" | "platform" => Some((IconName::Command, SUPER)),
        "shift" => Some((IconName::Shift, "Shift")),
        "alt" => Some((IconName::Option, "Alt")),
        "control" => Some((IconName::Control, "Ctrl")),
        _ => None,
    };
    if let Some((icon, name)) = named {
        return if mac {
            Key::Icon(icon)
        } else {
            Key::Text(name.into())
        };
    }
    let icon = match key {
        "enter" => IconName::Return,
        "escape" => IconName::Escape,
        "backspace" => IconName::Backspace,
        "delete" => IconName::Delete,
        "tab" => IconName::Tab,
        "space" => IconName::Space,
        "up" => IconName::ArrowUp,
        "down" => IconName::ArrowDown,
        "left" => IconName::ArrowLeft,
        "right" => IconName::ArrowRight,
        other => return Key::Text(key_text(other).into()),
    };
    Key::Icon(icon)
}

fn key_text(key: &str) -> String {
    match key {
        "pageup" => "PgUp".to_string(),
        "pagedown" => "PgDn".to_string(),
        "function" => "fn".to_string(),
        other if other.chars().count() == 1 => other.to_uppercase(),
        other => {
            let mut characters = other.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(characters).collect()
            })
        }
    }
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

    fn greedy_lines(words: &[f32], width: Pixels) -> usize {
        let mut lines = 1;
        let mut line = 0.;
        for &word in words {
            let next = if line == 0. { word } else { line + 1. + word };
            if px(next) > width && line > 0. {
                lines += 1;
                line = word;
            } else {
                line = next;
            }
        }
        lines
    }

    #[test]
    fn balanced_width_keeps_the_line_count_and_evens_the_lines() {
        let words = [40., 40., 40., 40., 40., 40., 40., 10.];
        let limit = px(250.);
        assert_eq!(greedy_lines(&words, limit), 2);
        let width = balanced_width(limit, |width| greedy_lines(&words, width));
        assert_eq!(greedy_lines(&words, width), 2);
        assert!(width < px(170.));
        assert!(greedy_lines(&words, width - px(2.)) > 2);
    }

    #[test]
    fn balanced_width_leaves_one_line_alone() {
        let words = [40., 40.];
        assert_eq!(
            balanced_width(px(300.), |width| greedy_lines(&words, width)),
            px(300.)
        );
    }

    #[test]
    fn highlight_ranges_skip_positions_outside_the_text() {
        let kept = highlight_ranges("Café", &[4, 9, 0]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0], 0..1);
    }

    fn icon(name: IconName) -> Key {
        Key::Icon(name)
    }

    fn text(text: &str) -> Key {
        Key::Text(text.to_string().into())
    }

    #[test]
    fn keystrokes_read_like_a_mac_menu() {
        let command = Modifiers {
            platform: true,
            ..Modifiers::default()
        };
        let everything = Modifiers {
            platform: true,
            shift: true,
            alt: true,
            control: true,
            function: false,
        };
        assert_eq!(
            keys_on(true, everything, "p"),
            [
                icon(IconName::Control),
                icon(IconName::Option),
                icon(IconName::Shift),
                icon(IconName::Command),
                text("P"),
            ]
        );
        assert_eq!(
            keys_on(true, command, "o"),
            [icon(IconName::Command), text("O")]
        );
        assert_eq!(
            keys_on(true, command, "."),
            [icon(IconName::Command), text(".")]
        );
        assert_eq!(
            keys_on(true, Modifiers::default(), "escape"),
            [icon(IconName::Escape)]
        );
        assert_eq!(
            keys_on(true, command, "up"),
            [icon(IconName::Command), icon(IconName::ArrowUp)]
        );
    }

    #[test]
    fn keystrokes_read_like_a_windows_menu() {
        let held = Modifiers {
            control: true,
            shift: true,
            alt: true,
            ..Modifiers::default()
        };
        assert_eq!(keys_on(false, held, "p"), [text("Ctrl+Alt+Shift+P")]);
        assert_eq!(
            keys_on(false, held, "enter"),
            [text("Ctrl+Alt+Shift+"), icon(IconName::Return)]
        );
        assert_eq!(key_cap(false, "control"), text("Ctrl"));
        assert_eq!(key_cap(false, "enter"), icon(IconName::Return));
    }

    #[test]
    fn named_keys_are_capitalised() {
        assert_eq!(key_cap(true, "f12"), text("F12"));
        assert_eq!(key_cap(true, "home"), text("Home"));
        assert_eq!(key_cap(true, "pageup"), text("PgUp"));
        assert_eq!(key_cap(true, "é"), text("É"));
        assert_eq!(key_cap(true, "enter"), icon(IconName::Return));
        assert_eq!(key_cap(true, "space"), icon(IconName::Space));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sources_parse_like_the_keymap() {
        assert_eq!(
            parse_keys("cmd-shift-p"),
            [vec![
                icon(IconName::Shift),
                icon(IconName::Command),
                text("P")
            ]]
        );
        assert_eq!(parse_keys("enter"), [vec![icon(IconName::Return)]]);
        assert_eq!(
            parse_keys("cmd-k cmd-s"),
            [
                vec![icon(IconName::Command), text("K")],
                vec![icon(IconName::Command), text("S")]
            ]
        );
        assert_eq!(
            parse_keys("cmd--"),
            [vec![icon(IconName::Command), text("-")]]
        );
        assert_eq!(parse_keys("ctrl"), [vec![icon(IconName::Control)]]);
        assert!(parse_keys("").is_empty());
    }
}

#[derive(IntoElement)]
pub struct RecordingBadge {
    id: ElementId,
    text: SharedString,
    detail: Option<SharedString>,
    on_stop: Option<ClickHandler>,
    stopping: bool,
}

impl RecordingBadge {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> RecordingBadge {
        RecordingBadge {
            id: id.into(),
            text: text.into(),
            detail: None,
            on_stop: None,
            stopping: false,
        }
    }

    #[must_use]
    pub fn detail(mut self, detail: impl Into<SharedString>) -> RecordingBadge {
        self.detail = Some(detail.into());
        self
    }

    #[must_use]
    pub fn on_stop(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> RecordingBadge {
        self.on_stop = Some(Box::new(handler));
        self
    }

    #[must_use]
    pub fn stopping(mut self, stopping: bool) -> RecordingBadge {
        self.stopping = stopping;
        self
    }
}

impl RenderOnce for RecordingBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let status = cx.theme().status();
        let stop = self.on_stop.map(|handler| {
            IconButton::new("stop", IconName::Stop)
                .color(Color::Error)
                .busy(self.stopping)
                .on_click(handler)
        });
        h_flex()
            .id(self.id)
            .flex_none()
            .h(ButtonSize::Compact.height())
            .pl(Spacing::Medium.px())
            .when(stop.is_none(), |badge| badge.pr(Spacing::Medium.px()))
            .gap(Spacing::Small.px())
            .rounded(px(6.))
            .border_1()
            .border_color(status.error.opacity(0.3))
            .bg(status.error_background)
            .child(Indicator::dot(Color::Error).pulsing())
            .child(
                Label::new(self.text)
                    .mono()
                    .size(LabelSize::XSmall)
                    .weight(FontWeight::MEDIUM)
                    .color(Color::Error),
            )
            .when_some(self.detail, |badge, detail| {
                badge.child(
                    Label::new(detail)
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Error),
                )
            })
            .children(stop)
    }
}
