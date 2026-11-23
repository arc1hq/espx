use super::{prelude::*, IconName, InputEvent, InputField, Label, TextInput};
use crate::primary;
use gpui::{
    actions, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding,
    MouseMoveEvent, Pixels, ScrollHandle, Subscription,
};

actions!(
    picker,
    [SelectNext, SelectPrevious, SelectFirst, SelectLast, Cancel]
);

const CONTEXT: &str = "Picker";
const ROW_HEIGHT: f32 = 30.;
const MAX_HEIGHT: f32 = 320.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some(CONTEXT)),
        KeyBinding::new("ctrl-n", SelectNext, Some(CONTEXT)),
        KeyBinding::new("up", SelectPrevious, Some(CONTEXT)),
        KeyBinding::new("ctrl-p", SelectPrevious, Some(CONTEXT)),
        KeyBinding::new(primary!("up"), SelectFirst, Some(CONTEXT)),
        KeyBinding::new(primary!("down"), SelectLast, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

pub trait PickerDelegate: Sized + 'static {
    type ListItem: IntoElement;

    fn placeholder(&self) -> SharedString;

    fn no_matches(&self) -> SharedString;

    fn match_count(&self) -> usize;

    fn selected_index(&self) -> usize;

    fn set_selected_index(&mut self, index: usize);

    fn update_matches(&mut self, query: &str);

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Picker<Self>>);

    fn selection_changed(&mut self, _cx: &mut Context<Picker<Self>>) {}

    fn render_match(
        &self,
        index: usize,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Picker<Self>>,
    ) -> Option<Self::ListItem>;
}

pub struct Picker<D: PickerDelegate> {
    pub delegate: D,
    query: Entity<TextInput>,
    scroll: ScrollHandle,
    max_height: Pixels,
    _query_events: Subscription,
}

impl<D: PickerDelegate> EventEmitter<DismissEvent> for Picker<D> {}

impl<D: PickerDelegate> Focusable for Picker<D> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl<D: PickerDelegate> Picker<D> {
    pub fn new(mut delegate: D, window: &mut Window, cx: &mut Context<Picker<D>>) -> Picker<D> {
        let placeholder = delegate.placeholder();
        let query = cx.new(|cx| TextInput::new(placeholder, cx));
        let query_events = cx.subscribe_in(&query, window, Picker::on_query_event);
        delegate.update_matches("");
        Picker {
            delegate,
            query,
            scroll: ScrollHandle::new(),
            max_height: px(MAX_HEIGHT),
            _query_events: query_events,
        }
    }

    #[must_use]
    pub fn max_height(mut self, height: Pixels) -> Picker<D> {
        self.max_height = height;
        self
    }

    pub fn set_selected_index(&mut self, index: usize, scroll: bool, cx: &mut Context<Picker<D>>) {
        if index >= self.delegate.match_count() || index == self.delegate.selected_index() {
            return;
        }
        self.delegate.set_selected_index(index);
        self.delegate.selection_changed(cx);
        if scroll {
            self.scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Picker<D>>) {
        if self.delegate.match_count() > 0 {
            self.delegate.confirm(window, cx);
        }
    }

    fn on_query_event(
        &mut self,
        _: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Picker<D>>,
    ) {
        match event {
            InputEvent::Changed(query) => {
                self.delegate.update_matches(query);
                self.delegate.selection_changed(cx);
                self.scroll.scroll_to_item(self.delegate.selected_index());
                cx.notify();
            }
            InputEvent::Submitted(_) => self.confirm(window, cx),
        }
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Picker<D>>) {
        let count = self.delegate.match_count();
        if count > 0 {
            let next = (self.delegate.selected_index() + 1) % count;
            self.set_selected_index(next, true, cx);
        }
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Picker<D>>) {
        let count = self.delegate.match_count();
        if count > 0 {
            let previous = self
                .delegate
                .selected_index()
                .checked_sub(1)
                .unwrap_or(count - 1);
            self.set_selected_index(previous, true, cx);
        }
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Picker<D>>) {
        self.set_selected_index(0, true, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Picker<D>>) {
        if let Some(last) = self.delegate.match_count().checked_sub(1) {
            self.set_selected_index(last, true, cx);
        }
    }

    fn render_row(
        &self,
        index: usize,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Picker<D>>,
    ) -> AnyElement {
        let background = cx.theme().colors().ghost_element_selected;
        h_flex()
            .id(("picker-match", index))
            .h(px(ROW_HEIGHT))
            .flex_none()
            .px(Spacing::Medium.px())
            .rounded(px(5.))
            .cursor_pointer()
            .when(selected, |row| row.bg(background))
            .on_mouse_move(cx.listener(move |picker, _: &MouseMoveEvent, _, cx| {
                if picker.delegate.selected_index() != index {
                    picker.set_selected_index(index, false, cx);
                }
            }))
            .on_click(cx.listener(move |picker, _: &ClickEvent, window, cx| {
                picker.set_selected_index(index, false, cx);
                picker.confirm(window, cx);
            }))
            .children(self.delegate.render_match(index, selected, window, cx))
            .into_any_element()
    }
}

impl<D: PickerDelegate> Render for Picker<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Picker<D>>) -> impl IntoElement {
        let border = cx.theme().colors().border;
        let count = self.delegate.match_count();
        let selected = self.delegate.selected_index();
        let rows: Vec<AnyElement> = (0..count)
            .map(|index| self.render_row(index, index == selected, window, cx))
            .collect();
        v_flex()
            .key_context(CONTEXT)
            .w_full()
            .on_action(cx.listener(Picker::select_next))
            .on_action(cx.listener(Picker::select_previous))
            .on_action(cx.listener(Picker::select_first))
            .on_action(cx.listener(Picker::select_last))
            .on_action(cx.listener(|_, _: &Cancel, _, cx| cx.emit(DismissEvent)))
            .child(
                div()
                    .p(Spacing::Medium.px())
                    .child(InputField::new(&self.query).icon(IconName::Search)),
            )
            .child(
                v_flex()
                    .id("picker-matches")
                    .max_h(self.max_height)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(Spacing::XSmall.px())
                    .border_t_1()
                    .border_color(border)
                    .when(count == 0, |list| {
                        list.child(
                            div()
                                .px(Spacing::Medium.px())
                                .py(Spacing::Small.px())
                                .child(
                                    Label::new(self.delegate.no_matches())
                                        .color(Color::Placeholder),
                                ),
                        )
                    })
                    .children(rows),
            )
    }
}
