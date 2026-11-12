use super::{prelude::*, ButtonLike, ButtonStyle, Icon, IconName, IconSize, Label, LabelSize};
use gpui::{
    actions, anchored, deferred, point, relative, Corner, Entity, FocusHandle, KeyBinding,
    MouseButton, WeakEntity,
};
use std::rc::Rc;

actions!(select, [Open, SelectNext, SelectPrevious, Confirm, Cancel]);

const TRIGGER: &str = "SelectTrigger";
const MENU: &str = "SelectMenu";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Open, Some(TRIGGER)),
        KeyBinding::new("space", Open, Some(TRIGGER)),
        KeyBinding::new("down", Open, Some(TRIGGER)),
        KeyBinding::new("up", Open, Some(TRIGGER)),
        KeyBinding::new("down", SelectNext, Some(MENU)),
        KeyBinding::new("up", SelectPrevious, Some(MENU)),
        KeyBinding::new("enter", Confirm, Some(MENU)),
        KeyBinding::new("space", Confirm, Some(MENU)),
        KeyBinding::new("escape", Cancel, Some(MENU)),
    ]);
}

type SelectHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

struct SelectOption {
    label: SharedString,
    selected: bool,
    on_select: SelectHandler,
}

struct SelectState {
    trigger: FocusHandle,
    menu: FocusHandle,
    open: bool,
    highlighted: usize,
    restore: Option<FocusHandle>,
}

impl SelectState {
    fn new(cx: &mut Context<SelectState>) -> SelectState {
        SelectState {
            trigger: cx.focus_handle().tab_stop(true),
            menu: cx.focus_handle(),
            open: false,
            highlighted: 0,
            restore: None,
        }
    }

    fn show(&mut self, highlighted: usize, window: &mut Window, cx: &mut Context<SelectState>) {
        if self.open {
            return;
        }
        self.restore = window.focused(cx);
        self.open = true;
        self.highlighted = highlighted;
        self.menu.focus(window);
        cx.notify();
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<SelectState>) {
        if !self.open {
            return;
        }
        self.open = false;
        match self.restore.take() {
            Some(previous) => previous.focus(window),
            None => window.blur(),
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, count: usize, cx: &mut Context<SelectState>) {
        if count == 0 {
            return;
        }
        self.highlighted = if forward {
            (self.highlighted + 1) % count
        } else {
            (self.highlighted + count - 1) % count
        };
        cx.notify();
    }
}

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    current: SharedString,
    options: Vec<SelectOption>,
    disabled: bool,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, current: impl Into<SharedString>) -> Select {
        Select {
            id: id.into(),
            current: current.into(),
            options: Vec::new(),
            disabled: false,
        }
    }

    #[must_use]
    pub fn option(
        mut self,
        label: impl Into<SharedString>,
        selected: bool,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Select {
        self.options.push(SelectOption {
            label: label.into(),
            selected,
            on_select: Rc::new(on_select),
        });
        self
    }
}

impl Disableable for Select {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

fn choose(
    state: &WeakEntity<SelectState>,
    options: &[SelectOption],
    window: &mut Window,
    cx: &mut App,
) {
    let Ok(Some(index)) = state.update(cx, |state, cx| {
        let index = state.open.then_some(state.highlighted);
        state.hide(window, cx);
        index
    }) else {
        return;
    };
    if let Some(option) = options.get(index) {
        (option.on_select)(window, cx);
    }
}

fn menu(state: &Entity<SelectState>, options: &Rc<[SelectOption]>, cx: &App) -> impl IntoElement {
    let theme = cx.theme().clone();
    let colors = theme.colors();
    let highlight = colors.ghost_element_hover;
    let current = state.read(cx);
    let highlighted = current.highlighted;
    let focus = current.menu.clone();
    let weak = state.downgrade();
    let count = options.len();
    v_flex()
        .id("menu")
        .key_context(MENU)
        .track_focus(&focus)
        .min_w(px(168.))
        .p(px(4.))
        .bg(colors.surface)
        .border_1()
        .border_color(colors.border)
        .rounded(px(8.))
        .shadow(theme.elevated_shadow())
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_action({
            let weak = weak.clone();
            move |_: &SelectNext, _, cx| {
                weak.update(cx, |state, cx| state.step(true, count, cx))
                    .ok();
            }
        })
        .on_action({
            let weak = weak.clone();
            move |_: &SelectPrevious, _, cx| {
                weak.update(cx, |state, cx| state.step(false, count, cx))
                    .ok();
            }
        })
        .on_action({
            let weak = weak.clone();
            let options = Rc::clone(options);
            move |_: &Confirm, window, cx| choose(&weak, &options, window, cx)
        })
        .on_action({
            let weak = weak.clone();
            move |_: &Cancel, window, cx| {
                weak.update(cx, |state, cx| state.hide(window, cx)).ok();
            }
        })
        .children(options.iter().enumerate().map(|(index, option)| {
            let hover = weak.clone();
            let click = weak.clone();
            let options = Rc::clone(options);
            h_flex()
                .id(index)
                .h(px(26.))
                .pl(Spacing::Small.px())
                .pr(Spacing::Large.px())
                .gap(Spacing::Small.px())
                .rounded(px(5.))
                .cursor_pointer()
                .when(index == highlighted, |row| row.bg(highlight))
                .on_hover(move |hovered, _, cx| {
                    if *hovered {
                        hover
                            .update(cx, |state, cx| {
                                state.highlighted = index;
                                cx.notify();
                            })
                            .ok();
                    }
                })
                .on_click(move |_, window, cx| {
                    click
                        .update(cx, |state, cx| {
                            state.highlighted = index;
                            cx.notify();
                        })
                        .ok();
                    choose(&click, &options, window, cx);
                })
                .child(div().size(IconSize::Small.rems()).flex_none().when(
                    option.selected,
                    |slot| {
                        slot.child(
                            Icon::new(IconName::Check)
                                .size(IconSize::Small)
                                .color(Color::Accent),
                        )
                    },
                ))
                .child(Label::new(option.label.clone()).size(LabelSize::Small))
        }))
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| SelectState::new(cx));
        let options: Rc<[SelectOption]> = self.options.into();
        let current = options
            .iter()
            .position(|option| option.selected)
            .unwrap_or(0);
        let (open, trigger_focus) = {
            let state = state.read(cx);
            (state.open, state.trigger.clone())
        };
        let weak = state.downgrade();
        let viewport = window.viewport_size();
        let trigger = ButtonLike::new("trigger")
            .style(ButtonStyle::Outlined)
            .full_width()
            .track_focus(&trigger_focus)
            .disabled(self.disabled)
            .child(
                Label::new(self.current)
                    .size(LabelSize::Small)
                    .grow()
                    .truncate(),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(IconSize::Small)
                    .color(Color::Muted),
            )
            .on_click({
                let weak = weak.clone();
                move |event, window, cx| {
                    if event.is_keyboard() {
                        return;
                    }
                    weak.update(cx, |state, cx| {
                        if state.open {
                            state.hide(window, cx);
                        } else {
                            state.show(current, window, cx);
                        }
                    })
                    .ok();
                }
            });
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .min_w(px(140.))
            .child(
                div()
                    .key_context(TRIGGER)
                    .when(!self.disabled, |slot| {
                        let weak = weak.clone();
                        slot.on_action(move |_: &Open, window, cx| {
                            weak.update(cx, |state, cx| state.show(current, window, cx))
                                .ok();
                        })
                    })
                    .child(trigger),
            )
            .when(open, |select| {
                let dismiss = weak.clone();
                select
                    .child(
                        deferred(
                            anchored().position(point(px(0.), px(0.))).child(
                                div()
                                    .id("backdrop")
                                    .w(viewport.width)
                                    .h(viewport.height)
                                    .occlude()
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        dismiss.update(cx, |state, cx| state.hide(window, cx)).ok();
                                    }),
                            ),
                        )
                        .with_priority(1),
                    )
                    .child(
                        div().absolute().top(relative(1.)).right_0().child(
                            deferred(
                                anchored()
                                    .anchor(Corner::TopRight)
                                    .offset(point(px(0.), px(4.)))
                                    .snap_to_window_with_margin(px(8.))
                                    .child(menu(&state, &options, cx)),
                            )
                            .with_priority(2),
                        ),
                    )
            })
    }
}
