use super::{prelude::*, rems_from_px, Icon, IconName, IconSize};
use gpui::{
    actions, fill, point, size, App, Bounds, ClipboardItem, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ShapedLine, Style, TextRun,
    UTF16Selection, UnderlineStyle,
};
use std::ops::Range;

actions!(
    text_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteToStart,
        Left,
        Right,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        ShowCharacterPalette
    ]
);

const CONTEXT: &str = "TextInput";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("alt-backspace", DeleteWordLeft, Some(CONTEXT)),
        KeyBinding::new("cmd-backspace", DeleteToStart, Some(CONTEXT)),
        KeyBinding::new("left", Left, Some(CONTEXT)),
        KeyBinding::new("right", Right, Some(CONTEXT)),
        KeyBinding::new("alt-left", WordLeft, Some(CONTEXT)),
        KeyBinding::new("alt-right", WordRight, Some(CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("cmd-left", Home, Some(CONTEXT)),
        KeyBinding::new("cmd-right", End, Some(CONTEXT)),
        KeyBinding::new("home", Home, Some(CONTEXT)),
        KeyBinding::new("end", End, Some(CONTEXT)),
        KeyBinding::new("cmd-v", Paste, Some(CONTEXT)),
        KeyBinding::new("cmd-x", Cut, Some(CONTEXT)),
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
        KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Changed(SharedString),
    Submitted(SharedString),
}

pub struct TextInput {
    focus: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    disabled: bool,
}

impl EventEmitter<InputEvent> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<TextInput>) -> TextInput {
        TextInput {
            focus: cx.focus_handle().tab_stop(true),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            selecting: false,
            disabled: false,
        }
    }

    pub fn text(&self) -> &SharedString {
        &self.content
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub fn clear(&mut self, cx: &mut Context<TextInput>) {
        self.set_content(SharedString::default(), 0..0, cx);
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<TextInput>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            self.focus = self.focus.clone().tab_stop(!disabled);
            cx.notify();
        }
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, cx: &mut Context<TextInput>) {
        let text = text.into();
        let end = text.len();
        self.set_content(text, end..end, cx);
    }

    pub fn set_text_selected(
        &mut self,
        text: impl Into<SharedString>,
        cx: &mut Context<TextInput>,
    ) {
        let text = text.into();
        let all = 0..text.len();
        self.set_content(text, all, cx);
    }

    fn cursor(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn set_content(
        &mut self,
        content: SharedString,
        selected: Range<usize>,
        cx: &mut Context<TextInput>,
    ) {
        let changed = content != self.content;
        self.content = content;
        self.selected = selected;
        self.reversed = false;
        self.marked = None;
        if changed {
            cx.emit(InputEvent::Changed(self.content.clone()));
        }
        cx.notify();
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<TextInput>) {
        self.selected = offset..offset;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<TextInput>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<TextInput>) {
        if self.disabled {
            return;
        }
        let content = format!(
            "{}{text}{}",
            &self.content[..range.start],
            &self.content[range.end..]
        );
        let cursor = range.start + text.len();
        self.set_content(content.into(), cursor..cursor, cx);
    }

    fn delete_back_to(&mut self, offset: usize, cx: &mut Context<TextInput>) {
        let range = if self.selected.is_empty() {
            offset..self.cursor()
        } else {
            self.selected.clone()
        };
        self.replace(range, "", cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<TextInput>) {
        self.delete_back_to(previous_boundary(&self.content, self.cursor()), cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        _: &mut Window,
        cx: &mut Context<TextInput>,
    ) {
        self.delete_back_to(previous_word(&self.content, self.cursor()), cx);
    }

    fn delete_to_start(&mut self, _: &DeleteToStart, _: &mut Window, cx: &mut Context<TextInput>) {
        self.delete_back_to(0, cx);
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<TextInput>) {
        let range = if self.selected.is_empty() {
            self.cursor()..next_boundary(&self.content, self.cursor())
        } else {
            self.selected.clone()
        };
        self.replace(range, "", cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<TextInput>) {
        if self.selected.is_empty() {
            self.move_to(previous_boundary(&self.content, self.cursor()), cx);
        } else {
            self.move_to(self.selected.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<TextInput>) {
        if self.selected.is_empty() {
            self.move_to(next_boundary(&self.content, self.cursor()), cx);
        } else {
            self.move_to(self.selected.end, cx);
        }
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<TextInput>) {
        self.move_to(previous_word(&self.content, self.cursor()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<TextInput>) {
        self.move_to(next_word(&self.content, self.cursor()), cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<TextInput>) {
        self.select_to(previous_boundary(&self.content, self.cursor()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<TextInput>) {
        self.select_to(next_boundary(&self.content, self.cursor()), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<TextInput>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        cx.notify();
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<TextInput>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<TextInput>) {
        self.move_to(self.content.len(), cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<TextInput>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let line = text.replace(['\n', '\r'], " ");
            self.replace(self.selected.clone(), &line, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<TextInput>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<TextInput>) {
        if !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected.clone()].to_string(),
            ));
            self.replace(self.selected.clone(), "", cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<TextInput>) {
        if self.disabled {
            return;
        }
        cx.emit(InputEvent::Submitted(self.content.clone()));
    }

    fn index_for_position(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(layout)) = (self.bounds.as_ref(), self.layout.as_ref()) else {
            return 0;
        };
        if self.content.is_empty() || position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.content.len();
        }
        layout.closest_index_for_x(position.x - bounds.left())
    }

    fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<TextInput>,
    ) {
        if self.disabled {
            return;
        }
        self.focus.focus(window);
        self.selecting = true;
        let index = self.index_for_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, cx);
        } else {
            self.move_to(index, cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<TextInput>) {
        self.selecting = false;
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<TextInput>) {
        if self.selecting {
            self.select_to(self.index_for_position(event.position), cx);
        }
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf8_to_utf16(&self.content, range.start)..utf8_to_utf16(&self.content, range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_to_utf8(&self.content, range.start)..utf16_to_utf8(&self.content, range.end)
    }

    fn target_range(&self, range_utf16: Option<&Range<usize>>) -> Range<usize> {
        range_utf16
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone())
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<TextInput>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<TextInput>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<TextInput>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<TextInput>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<TextInput>,
    ) {
        let range = self.target_range(range_utf16.as_ref());
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        selected_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<TextInput>,
    ) {
        if self.disabled {
            return;
        }
        let range = self.target_range(range_utf16.as_ref());
        let content = format!(
            "{}{text}{}",
            &self.content[..range.start],
            &self.content[range.end..]
        );
        let end = range.start + text.len();
        let selected = selected_utf16.as_ref().map_or(end..end, |selected| {
            let local = self.range_from_utf16(selected);
            range.start + local.start..range.start + local.end
        });
        self.set_content(content.into(), selected, cx);
        self.marked = (!text.is_empty()).then_some(range.start..end);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<TextInput>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let range = self.range_from_utf16(&range_utf16);
        Some(Bounds::from_corners(
            point(
                bounds.left() + layout.x_for_index(range.start),
                bounds.top(),
            ),
            point(
                bounds.left() + layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<TextInput>,
    ) -> Option<usize> {
        let local = self.bounds?.localize(&position)?;
        let index = self.layout.as_ref()?.index_for_x(local.x)?;
        Some(utf8_to_utf16(&self.content, index))
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<TextInput>) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(if self.disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .on_action(cx.listener(TextInput::backspace))
            .on_action(cx.listener(TextInput::delete))
            .on_action(cx.listener(TextInput::delete_word_left))
            .on_action(cx.listener(TextInput::delete_to_start))
            .on_action(cx.listener(TextInput::left))
            .on_action(cx.listener(TextInput::right))
            .on_action(cx.listener(TextInput::word_left))
            .on_action(cx.listener(TextInput::word_right))
            .on_action(cx.listener(TextInput::select_left))
            .on_action(cx.listener(TextInput::select_right))
            .on_action(cx.listener(TextInput::select_all))
            .on_action(cx.listener(TextInput::home))
            .on_action(cx.listener(TextInput::end))
            .on_action(cx.listener(TextInput::paste))
            .on_action(cx.listener(TextInput::cut))
            .on_action(cx.listener(TextInput::copy))
            .on_action(cx.listener(TextInput::submit))
            .on_action(|_: &ShowCharacterPalette, window, _| window.show_character_palette())
            .on_mouse_down(MouseButton::Left, cx.listener(TextInput::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(TextInput::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(TextInput::mouse_up))
            .on_mouse_move(cx.listener(TextInput::mouse_move))
            .text_size(rems_from_px(13.))
            .line_height(rems_from_px(20.))
            .child(TextLine { input: cx.entity() })
    }
}

struct TextLine {
    input: Entity<TextInput>,
}

struct LinePaint {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextLine {
    type Element = TextLine;

    fn into_element(self) -> TextLine {
        self
    }
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = LinePaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = gpui::relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> LinePaint {
        let colors = cx.theme().colors().clone();
        let input = self.input.read(cx);
        let style = window.text_style();
        let (text, color) = if input.content.is_empty() {
            (input.placeholder.clone(), colors.text_placeholder)
        } else {
            (input.content.clone(), colors.text)
        };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match input.marked.as_ref().filter(|_| !input.content.is_empty()) {
            Some(marked) => [
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        let cursor_index = if input.content.is_empty() {
            0
        } else {
            input.cursor()
        };
        let (selection, cursor) = if input.selected.is_empty() {
            let x = bounds.left() + line.x_for_index(cursor_index);
            (
                None,
                Some(fill(
                    Bounds::new(point(x, bounds.top()), size(px(1.5), bounds.size.height)),
                    colors.text_accent,
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        point(
                            bounds.left() + line.x_for_index(input.selected.start),
                            bounds.top(),
                        ),
                        point(
                            bounds.left() + line.x_for_index(input.selected.end),
                            bounds.bottom(),
                        ),
                    ),
                    colors.text_accent.opacity(0.25),
                )),
                None,
            )
        };
        LinePaint {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        prepaint: &mut LinePaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }
        let Some(line) = prepaint.line.take() else {
            return;
        };
        line.paint(bounds.origin, window.line_height(), window, cx)
            .ok();
        if focus.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }
        self.input.update(cx, |input, _| {
            input.layout = Some(line);
            input.bounds = Some(bounds);
        });
    }
}

#[derive(IntoElement)]
pub struct InputField {
    input: Entity<TextInput>,
    icon: Option<IconName>,
    end_slot: Option<AnyElement>,
    invalid: bool,
}

impl InputField {
    pub fn new(input: &Entity<TextInput>) -> InputField {
        InputField {
            input: input.clone(),
            icon: None,
            end_slot: None,
            invalid: false,
        }
    }

    #[must_use]
    pub fn invalid(mut self, invalid: bool) -> InputField {
        self.invalid = invalid;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: IconName) -> InputField {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> InputField {
        self.end_slot = Some(end.into_any_element());
        self
    }
}

impl RenderOnce for InputField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let input = self.input.read(cx);
        let focused = input.is_focused(window);
        let disabled = input.is_disabled();
        let border = match (self.invalid, focused) {
            (true, _) => cx.theme().status().error,
            (false, true) => colors.border_focused,
            (false, false) => colors.border_strong,
        };
        h_flex()
            .h(px(30.))
            .gap(Spacing::Medium.px())
            .px(Spacing::Medium.px())
            .rounded(px(6.))
            .border_1()
            .border_color(border)
            .bg(colors.surface)
            .when(disabled, |field| field.opacity(0.45))
            .when_some(self.icon, |field, icon| {
                field.child(
                    Icon::new(icon)
                        .size(IconSize::Small)
                        .color(Color::Placeholder),
                )
            })
            .child(self.input)
            .children(self.end_slot.map(|end| div().flex_none().child(end)))
    }
}

fn previous_boundary(text: &str, offset: usize) -> usize {
    text[..offset]
        .char_indices()
        .next_back()
        .map_or(0, |(index, _)| index)
}

fn next_boundary(text: &str, offset: usize) -> usize {
    text[offset..]
        .chars()
        .next()
        .map_or(text.len(), |next| offset + next.len_utf8())
}

fn previous_word(text: &str, offset: usize) -> usize {
    let trimmed = text[..offset].trim_end_matches(|c: char| !c.is_alphanumeric());
    trimmed
        .char_indices()
        .rev()
        .find(|(_, c)| !c.is_alphanumeric())
        .map_or(0, |(index, c)| index + c.len_utf8())
}

fn next_word(text: &str, offset: usize) -> usize {
    let after = &text[offset..];
    let skipped = after.len()
        - after
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .len();
    after[skipped..]
        .char_indices()
        .find(|(_, c)| !c.is_alphanumeric())
        .map_or(text.len(), |(index, _)| offset + skipped + index)
}

fn utf16_to_utf8(text: &str, target: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for character in text.chars() {
        if utf16 >= target {
            break;
        }
        utf16 += character.len_utf16();
        utf8 += character.len_utf8();
    }
    utf8
}

fn utf8_to_utf16(text: &str, target: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for character in text.chars() {
        if utf8 >= target {
            break;
        }
        utf8 += character.len_utf8();
        utf16 += character.len_utf16();
    }
    utf16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_boundaries_skip_punctuation() {
        let text = "flash the c6-devkit";
        assert_eq!(previous_word(text, text.len()), 13);
        assert_eq!(previous_word(text, 12), 10);
        assert_eq!(previous_word(text, 3), 0);
        assert_eq!(next_word(text, 0), 5);
        assert_eq!(next_word(text, 5), 9);
        assert_eq!(next_word(text, 13), text.len());
    }

    #[test]
    fn boundaries_respect_multibyte_characters() {
        let text = "a°b";
        assert_eq!(next_boundary(text, 1), 3);
        assert_eq!(previous_boundary(text, 3), 1);
        assert_eq!(previous_boundary(text, 0), 0);
        assert_eq!(next_boundary(text, text.len()), text.len());
    }

    #[test]
    fn utf16_offsets_round_trip() {
        let text = "a😀b";
        assert_eq!(utf8_to_utf16(text, 5), 3);
        assert_eq!(utf16_to_utf8(text, 3), 5);
        assert_eq!(
            utf16_to_utf8(text, utf8_to_utf16(text, text.len())),
            text.len()
        );
    }
}
