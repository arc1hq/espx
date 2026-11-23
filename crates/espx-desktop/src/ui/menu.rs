use super::button::{foreground, Corners};
use super::{
    prelude::*, Button, ButtonLike, ButtonSize, ButtonStyle, Icon, IconButton, IconName, IconSize,
    KeyHint, Label, LabelSize,
};
use gpui::{
    actions, anchored, deferred, point, relative, Action, Anchor, AnyElement, Entity, FocusHandle,
    Hsla, KeyBinding, MouseButton, Pixels, Point, WeakEntity,
};
use std::rc::Rc;

actions!(menu, [Open, SelectNext, SelectPrevious, Confirm, Cancel]);

pub(super) const TRIGGER: &str = "MenuTrigger";
const MENU: &str = "Menu";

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

type EntryHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leading {
    Check(bool),
    Icon(IconName),
}

pub struct MenuEntry {
    label: SharedString,
    leading: Option<Leading>,
    color: Color,
    disabled: bool,
    divided: bool,
    binding: Option<Box<dyn Action>>,
    on_select: EntryHandler,
}

impl MenuEntry {
    pub fn new(
        label: impl Into<SharedString>,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> MenuEntry {
        MenuEntry {
            label: label.into(),
            leading: None,
            color: Color::Default,
            disabled: false,
            divided: false,
            binding: None,
            on_select: Rc::new(on_select),
        }
    }

    pub fn action(label: impl Into<SharedString>, action: impl Action) -> MenuEntry {
        MenuEntry::boxed(label, Box::new(action))
    }

    pub(super) fn boxed(label: impl Into<SharedString>, action: Box<dyn Action>) -> MenuEntry {
        let binding = Some(action.boxed_clone());
        let mut entry = MenuEntry::new(label, move |window, cx| {
            window.dispatch_action(action.boxed_clone(), cx);
        });
        entry.binding = binding;
        entry
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> MenuEntry {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub fn divided(mut self, divided: bool) -> MenuEntry {
        self.divided = divided;
        self
    }

    #[cfg(test)]
    pub(super) fn is_divided(&self) -> bool {
        self.divided
    }

    #[must_use]
    pub fn icon(mut self, icon: IconName) -> MenuEntry {
        self.leading = Some(Leading::Icon(icon));
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> MenuEntry {
        self.color = color;
        self
    }

    #[must_use]
    pub fn checked(mut self, checked: bool) -> MenuEntry {
        self.leading = Some(Leading::Check(checked));
        self
    }

    pub(super) fn is_checked(&self) -> bool {
        self.leading == Some(Leading::Check(true))
    }
}

pub(super) struct MenuState {
    trigger: FocusHandle,
    menu: FocusHandle,
    open: bool,
    highlighted: usize,
    restore: Option<FocusHandle>,
    pointer: Option<Point<Pixels>>,
}

impl MenuState {
    pub(super) fn new(cx: &mut Context<MenuState>) -> MenuState {
        MenuState {
            trigger: cx.focus_handle().tab_stop(true),
            menu: cx.focus_handle(),
            open: false,
            highlighted: 0,
            restore: None,
            pointer: None,
        }
    }

    pub(super) fn trigger(&self) -> &FocusHandle {
        &self.trigger
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    pub(super) fn show(
        &mut self,
        highlighted: usize,
        window: &mut Window,
        cx: &mut Context<MenuState>,
    ) {
        if self.open {
            return;
        }
        self.restore = window.focused(cx);
        self.open = true;
        self.pointer = None;
        self.highlighted = highlighted;
        self.menu.focus(window, cx);
        cx.notify();
    }

    fn show_at(
        &mut self,
        pointer: Point<Pixels>,
        highlighted: usize,
        window: &mut Window,
        cx: &mut Context<MenuState>,
    ) {
        self.show(highlighted, window, cx);
        self.pointer = Some(pointer);
    }

    fn opened_at(&self) -> Option<Point<Pixels>> {
        self.pointer.filter(|_| self.open)
    }

    pub(super) fn hide(&mut self, window: &mut Window, cx: &mut Context<MenuState>) {
        if !self.open {
            return;
        }
        self.open = false;
        match self.restore.take() {
            Some(previous) => previous.focus(window, cx),
            None => window.blur(cx),
        }
        cx.notify();
    }

    pub(super) fn toggle(
        &mut self,
        highlighted: usize,
        window: &mut Window,
        cx: &mut Context<MenuState>,
    ) {
        if self.open {
            self.hide(window, cx);
        } else {
            self.show(highlighted, window, cx);
        }
    }

    fn step(&mut self, forward: bool, count: usize, cx: &mut Context<MenuState>) {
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

    fn highlight(&mut self, index: usize, cx: &mut Context<MenuState>) {
        if self.highlighted != index {
            self.highlighted = index;
            cx.notify();
        }
    }
}

fn choose(state: &WeakEntity<MenuState>, entries: &[MenuEntry], window: &mut Window, cx: &mut App) {
    let Ok(Some(index)) = state.update(cx, |state, cx| {
        let index = state.open.then_some(state.highlighted);
        state.hide(window, cx);
        index
    }) else {
        return;
    };
    if let Some(entry) = entries.get(index).filter(|entry| !entry.disabled) {
        (entry.on_select)(window, cx);
    }
}

fn leading(leading: Option<Leading>, aligned: bool) -> Option<AnyElement> {
    let slot = div().size(IconSize::Small.rems()).flex_none();
    match leading {
        None if aligned => Some(slot.into_any_element()),
        None => None,
        Some(Leading::Check(checked)) => Some(
            slot.when(checked, |slot| {
                slot.child(
                    Icon::new(IconName::Check)
                        .size(IconSize::Small)
                        .color(Color::Accent),
                )
            })
            .into_any_element(),
        ),
        Some(Leading::Icon(icon)) => Some(
            slot.child(Icon::new(icon).size(IconSize::Small).color(Color::Muted))
                .into_any_element(),
        ),
    }
}

fn divider(entry: &MenuEntry, color: Hsla) -> Option<Div> {
    entry.divided.then(|| div().h(px(1.)).my(px(4.)).bg(color))
}

fn hint(entry: &MenuEntry, window: &Window) -> Option<KeyHint> {
    let action = entry.binding.as_ref()?;
    let binding = window.highest_precedence_binding_for_action(action.as_ref())?;
    Some(
        KeyHint::for_binding(&binding)
            .size(LabelSize::Small)
            .color(Color::Placeholder),
    )
}

fn surface(
    state: &Entity<MenuState>,
    entries: &Rc<[MenuEntry]>,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme().clone();
    let colors = theme.colors();
    let highlight = colors.ghost_element_hover;
    let current = state.read(cx);
    let highlighted = current.highlighted;
    let focus = current.menu.clone();
    let weak = state.downgrade();
    let count = entries.len();
    let aligned = entries.iter().any(|entry| entry.leading.is_some());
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
            let entries = Rc::clone(entries);
            move |_: &Confirm, window, cx| choose(&weak, &entries, window, cx)
        })
        .on_action({
            let weak = weak.clone();
            move |_: &Cancel, window, cx| {
                weak.update(cx, |state, cx| state.hide(window, cx)).ok();
            }
        })
        .children(entries.iter().enumerate().map(|(index, entry)| {
            let hover = weak.clone();
            let click = weak.clone();
            let entries = Rc::clone(entries);
            let enabled = !entry.disabled;
            let hint = hint(entry, window);
            let row = h_flex()
                .id(index)
                .h(px(26.))
                .pl(Spacing::Small.px())
                .pr(Spacing::Large.px())
                .gap(Spacing::Small.px())
                .rounded(px(5.))
                .when(enabled, |row| {
                    row.cursor_pointer()
                        .when(index == highlighted, |row| row.bg(highlight))
                        .on_hover(move |hovered, _, cx| {
                            if *hovered {
                                hover
                                    .update(cx, |state, cx| state.highlight(index, cx))
                                    .ok();
                            }
                        })
                        .on_click(move |_, window, cx| {
                            click
                                .update(cx, |state, cx| state.highlight(index, cx))
                                .ok();
                            choose(&click, &entries, window, cx);
                        })
                })
                .children(leading(entry.leading, aligned))
                .child(
                    Label::new(entry.label.clone())
                        .size(LabelSize::Small)
                        .color(if enabled {
                            entry.color
                        } else {
                            Color::Disabled
                        })
                        .grow(),
                )
                .children(hint.map(|hint| div().pl(Spacing::XLarge.px()).child(hint)));
            v_flex().children(divider(entry, colors.border)).child(row)
        }))
}

fn backdrop(state: &Entity<MenuState>, top: Pixels, window: &Window) -> AnyElement {
    let viewport = window.viewport_size();
    let left = state.downgrade();
    let right = state.downgrade();
    deferred(
        anchored().position(point(px(0.), top)).child(
            div()
                .id("backdrop")
                .w(viewport.width)
                .h(viewport.height - top)
                .occlude()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    left.update(cx, |state, cx| state.hide(window, cx)).ok();
                })
                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    right.update(cx, |state, cx| state.hide(window, cx)).ok();
                }),
        ),
    )
    .with_priority(1)
    .into_any_element()
}

pub(super) fn overlay(
    state: &Entity<MenuState>,
    entries: &Rc<[MenuEntry]>,
    window: &Window,
    cx: &App,
) -> [AnyElement; 2] {
    let menu = div().absolute().top(relative(1.)).right_0().child(
        deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(surface(state, entries, window, cx)),
        )
        .with_priority(2),
    );
    [backdrop(state, px(0.), window), menu.into_any_element()]
}

pub(super) fn under(
    state: &Entity<MenuState>,
    entries: &Rc<[MenuEntry]>,
    top: Pixels,
    window: &Window,
    cx: &App,
) -> [AnyElement; 2] {
    let menu = div().absolute().top(relative(1.)).left_0().child(
        deferred(
            anchored()
                .offset(point(px(0.), px(4.)))
                .snap_to_window_with_margin(px(8.))
                .child(surface(state, entries, window, cx)),
        )
        .with_priority(2),
    );
    [backdrop(state, top, window), menu.into_any_element()]
}

fn at_pointer(
    state: &Entity<MenuState>,
    entries: &Rc<[MenuEntry]>,
    pointer: Point<Pixels>,
    window: &Window,
    cx: &App,
) -> [AnyElement; 2] {
    let menu = deferred(
        anchored()
            .position(pointer)
            .offset(point(px(2.), px(2.)))
            .child(surface(state, entries, window, cx)),
    )
    .with_priority(2);
    [backdrop(state, px(0.), window), menu.into_any_element()]
}

pub(super) fn on_open(
    slot: Div,
    state: &Entity<MenuState>,
    highlighted: usize,
    enabled: bool,
) -> Div {
    let weak = state.downgrade();
    slot.key_context(TRIGGER).when(enabled, |slot| {
        slot.on_action(move |_: &Open, window, cx| {
            weak.update(cx, |state, cx| state.show(highlighted, window, cx))
                .ok();
        })
    })
}

#[derive(IntoElement)]
pub struct DropdownMenu {
    id: ElementId,
    icon: IconName,
    entries: Vec<MenuEntry>,
}

impl DropdownMenu {
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> DropdownMenu {
        DropdownMenu {
            id: id.into(),
            icon,
            entries: Vec::new(),
        }
    }

    #[must_use]
    pub fn entry(mut self, entry: MenuEntry) -> DropdownMenu {
        self.entries.push(entry);
        self
    }
}

impl RenderOnce for DropdownMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| MenuState::new(cx));
        let entries: Rc<[MenuEntry]> = self.entries.into();
        let (open, trigger_focus) = {
            let state = state.read(cx);
            (state.is_open(), state.trigger().clone())
        };
        let weak = state.downgrade();
        let trigger = IconButton::new("trigger", self.icon)
            .track_focus(&trigger_focus)
            .toggle_state(open)
            .on_click(move |event, window, cx| {
                if event.is_keyboard() {
                    return;
                }
                weak.update(cx, |state, cx| state.toggle(0, window, cx))
                    .ok();
            });
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(on_open(div(), &state, 0, true).child(trigger))
            .when(open, |dropdown| {
                dropdown.children(overlay(&state, &entries, window, cx))
            })
    }
}

#[derive(IntoElement)]
pub struct SplitButton {
    id: ElementId,
    primary: Button,
    style: ButtonStyle,
    size: ButtonSize,
    entries: Vec<MenuEntry>,
}

impl SplitButton {
    pub fn new(id: impl Into<ElementId>, primary: Button) -> SplitButton {
        SplitButton {
            id: id.into(),
            primary,
            style: ButtonStyle::default(),
            size: ButtonSize::default(),
            entries: Vec::new(),
        }
    }

    #[must_use]
    pub fn style(mut self, style: ButtonStyle) -> SplitButton {
        self.style = style;
        self
    }

    #[must_use]
    pub fn size(mut self, size: ButtonSize) -> SplitButton {
        self.size = size;
        self
    }

    #[must_use]
    pub fn entry(mut self, entry: MenuEntry) -> SplitButton {
        self.entries.push(entry);
        self
    }
}

impl RenderOnce for SplitButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| MenuState::new(cx));
        let entries: Rc<[MenuEntry]> = self.entries.into();
        let (open, trigger_focus) = {
            let state = state.read(cx);
            (state.is_open(), state.trigger().clone())
        };
        let weak = state.downgrade();
        let chevron = ButtonLike::new("split-menu")
            .style(self.style)
            .size(self.size)
            .square()
            .corners(Corners::Right)
            .track_focus(&trigger_focus)
            .toggle_state(open)
            .on_click(move |event, window, cx| {
                if event.is_keyboard() {
                    return;
                }
                weak.update(cx, |state, cx| state.toggle(0, window, cx))
                    .ok();
            })
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(IconSize::XSmall)
                    .color(foreground(self.style)),
            );
        h_flex()
            .id(self.id)
            .relative()
            .flex_none()
            .gap(px(1.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.primary
                    .style(self.style)
                    .size(self.size)
                    .corners(Corners::Left),
            )
            .child(on_open(div(), &state, 0, !entries.is_empty()).child(chevron))
            .when(open, |split| {
                split.children(overlay(&state, &entries, window, cx))
            })
    }
}

#[derive(IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    trigger: AnyElement,
    entries: Vec<MenuEntry>,
}

impl ContextMenu {
    pub fn new(id: impl Into<ElementId>, trigger: impl IntoElement) -> ContextMenu {
        ContextMenu {
            id: id.into(),
            trigger: trigger.into_any_element(),
            entries: Vec::new(),
        }
    }

    #[must_use]
    pub fn entry(mut self, entry: MenuEntry) -> ContextMenu {
        self.entries.push(entry);
        self
    }

    #[must_use]
    pub fn entries(mut self, entries: impl IntoIterator<Item = MenuEntry>) -> ContextMenu {
        self.entries.extend(entries);
        self
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| MenuState::new(cx));
        let entries: Rc<[MenuEntry]> = self.entries.into();
        let pointer = state.read(cx).opened_at();
        let highlighted = entries.iter().position(MenuEntry::is_checked).unwrap_or(0);
        let weak = state.downgrade();
        div()
            .id(self.id)
            .flex_none()
            .when(!entries.is_empty(), |slot| {
                slot.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    cx.stop_propagation();
                    weak.update(cx, |state, cx| {
                        state.show_at(event.position, highlighted, window, cx);
                    })
                    .ok();
                })
            })
            .child(self.trigger)
            .when_some(pointer, |slot, pointer| {
                slot.children(at_pointer(&state, &entries, pointer, window, cx))
            })
    }
}
