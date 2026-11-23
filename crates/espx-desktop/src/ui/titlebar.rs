use super::menu::{self, MenuEntry, MenuState};
use super::{prelude::*, ButtonLike, ButtonSize, ButtonStyle, IconName, Label, LabelSize};
use gpui::{
    actions, svg, Action, Entity, Hsla, KeyBinding, MouseButton, OwnedMenu, OwnedMenuItem,
    Subscription, WindowControlArea,
};
use std::rc::Rc;

actions!(menu_bar, [NextMenu, PreviousMenu]);

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = menu_bar, no_json)]
pub struct OpenMenu {
    pub index: usize,
}

pub const DRAWN: bool = cfg!(windows);

const CONTEXT: &str = "MenuBar";
const HEIGHT: f32 = 34.;
const CONTROL: f32 = 44.;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("right", NextMenu, Some("MenuBar > Menu")),
        KeyBinding::new("left", PreviousMenu, Some("MenuBar > Menu")),
    ]);
    if DRAWN {
        cx.bind_keys([
            KeyBinding::new("f10", OpenMenu { index: 0 }, None),
            KeyBinding::new("alt-e", OpenMenu { index: 0 }, None),
            KeyBinding::new("alt-f", OpenMenu { index: 1 }, None),
            KeyBinding::new("alt-v", OpenMenu { index: 2 }, None),
            KeyBinding::new("alt-p", OpenMenu { index: 3 }, None),
            KeyBinding::new("alt-g", OpenMenu { index: 4 }, None),
        ]);
    }
}

pub fn drag_area(element: Div) -> Div {
    if DRAWN {
        element
    } else {
        element.window_control_area(WindowControlArea::Drag)
    }
}

pub struct MenuBar {
    menus: Vec<OwnedMenu>,
    states: Vec<Entity<MenuState>>,
    _subscriptions: Vec<Subscription>,
}

impl MenuBar {
    pub fn new(menus: Vec<OwnedMenu>, cx: &mut Context<MenuBar>) -> MenuBar {
        let states: Vec<Entity<MenuState>> = menus.iter().map(|_| cx.new(MenuState::new)).collect();
        let subscriptions = states
            .iter()
            .map(|state| cx.observe(state, |_, _, cx| cx.notify()))
            .collect();
        MenuBar {
            menus,
            states,
            _subscriptions: subscriptions,
        }
    }

    fn opened(&self, cx: &App) -> Option<usize> {
        self.states
            .iter()
            .position(|state| state.read(cx).is_open())
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<MenuBar>) {
        for state in &self.states {
            state.update(cx, |state, cx| state.hide(window, cx));
        }
    }

    pub fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<MenuBar>) {
        self.close(window, cx);
        if let Some(state) = self.states.get(index) {
            state.update(cx, |state, cx| state.show(0, window, cx));
        }
    }

    fn toggle(&mut self, index: usize, window: &mut Window, cx: &mut Context<MenuBar>) {
        if self.opened(cx) == Some(index) {
            self.close(window, cx);
        } else {
            self.open(index, window, cx);
        }
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<MenuBar>) {
        if let Some(index) = self.opened(cx) {
            self.open(stepped(index, self.states.len(), forward), window, cx);
        }
    }

    fn item(&self, index: usize, window: &Window, cx: &Context<MenuBar>) -> Option<AnyElement> {
        let menu = self.menus.get(index)?;
        let state = self.states.get(index)?;
        let open = state.read(cx).is_open();
        let trigger = ButtonLike::new("trigger")
            .style(ButtonStyle::Subtle)
            .size(ButtonSize::Compact)
            .toggle_state(open)
            .on_click(cx.listener(move |bar, _: &ClickEvent, window, cx| {
                bar.toggle(index, window, cx);
            }))
            .child(
                Label::new(menu.name.clone())
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            );
        let item = div()
            .id(("menu-bar", index))
            .relative()
            .flex_none()
            .on_hover(cx.listener(move |bar, hovered: &bool, window, cx| {
                let opened = bar.opened(cx);
                if *hovered && opened.is_some() && opened != Some(index) {
                    bar.open(index, window, cx);
                }
            }))
            .child(trigger);
        if !open {
            return Some(item.into_any_element());
        }
        let shown: Rc<[MenuEntry]> = entries(menu.clone()).into();
        Some(
            item.children(menu::under(state, &shown, px(HEIGHT), window, cx))
                .into_any_element(),
        )
    }
}

fn stepped(index: usize, count: usize, forward: bool) -> usize {
    if forward {
        (index + 1) % count
    } else {
        (index + count - 1) % count
    }
}

impl Render for MenuBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items: Vec<AnyElement> = (0..self.menus.len())
            .filter_map(|index| self.item(index, window, cx))
            .collect();
        h_flex()
            .key_context(CONTEXT)
            .flex_none()
            .on_action(cx.listener(|bar, _: &NextMenu, window, cx| bar.step(true, window, cx)))
            .on_action(cx.listener(|bar, _: &PreviousMenu, window, cx| {
                bar.step(false, window, cx);
            }))
            .children(items)
    }
}

#[derive(IntoElement)]
pub struct TitleBar {
    menus: Option<Entity<MenuBar>>,
    title: Option<SharedString>,
}

impl TitleBar {
    pub fn new() -> TitleBar {
        TitleBar {
            menus: None,
            title: None,
        }
    }

    #[must_use]
    pub fn menus(mut self, menus: Entity<MenuBar>) -> TitleBar {
        self.menus = Some(menus);
        self
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<SharedString>) -> TitleBar {
        self.title = Some(title.into());
        self
    }
}

impl Default for TitleBar {
    fn default() -> TitleBar {
        TitleBar::new()
    }
}

pub fn entries(menu: OwnedMenu) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    let mut divided = false;
    for item in menu.items {
        match item {
            OwnedMenuItem::Separator => divided = !entries.is_empty(),
            OwnedMenuItem::Action {
                name,
                action,
                disabled,
                ..
            } => {
                entries.push(
                    MenuEntry::boxed(name, action)
                        .disabled(disabled)
                        .divided(divided),
                );
                divided = false;
            }
            OwnedMenuItem::Submenu(_) | OwnedMenuItem::SystemMenu(_) => {}
        }
    }
    entries
}

impl RenderOnce for TitleBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors().clone();
        let menus = self.menus.clone();
        h_flex()
            .id("title-bar")
            .h(px(HEIGHT))
            .w_full()
            .flex_none()
            .pl(Spacing::Small.px())
            .bg(colors.background)
            .border_b_1()
            .border_color(colors.border_chrome)
            .children(self.menus)
            .child(
                h_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .window_control_area(WindowControlArea::Drag)
                    .when_some(menus, |bar, menus| {
                        bar.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            menus.update(cx, |menus, cx| menus.close(window, cx));
                        })
                    })
                    .when_some(self.title, |bar, title| {
                        bar.child(
                            div().pl(Spacing::XSmall.px()).child(
                                Label::new(title).size(LabelSize::Small).color(Color::Muted),
                            ),
                        )
                    }),
            )
            .child(WindowControls)
    }
}

#[derive(IntoElement)]
pub struct WindowControls;

impl RenderOnce for WindowControls {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let maximize = if window.is_maximized() {
            IconName::WindowRestore
        } else {
            IconName::WindowMaximize
        };
        h_flex()
            .id("window-controls")
            .h_full()
            .flex_none()
            .child(WindowControl {
                id: "minimize",
                icon: IconName::WindowMinimize,
                area: WindowControlArea::Min,
            })
            .child(WindowControl {
                id: "maximize",
                icon: maximize,
                area: WindowControlArea::Max,
            })
            .child(WindowControl {
                id: "close",
                icon: IconName::Close,
                area: WindowControlArea::Close,
            })
    }
}

#[derive(IntoElement)]
struct WindowControl {
    id: &'static str,
    icon: IconName,
    area: WindowControlArea,
}

impl RenderOnce for WindowControl {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let (hover, hover_icon): (Hsla, Hsla) = if self.area == WindowControlArea::Close {
            (cx.theme().status().error, colors.text_inverse)
        } else {
            (colors.ghost_element_hover, colors.text)
        };
        h_flex()
            .id(self.id)
            .group(self.id)
            .w(px(CONTROL))
            .h_full()
            .flex_none()
            .justify_center()
            .occlude()
            .hover(move |style| style.bg(hover))
            .window_control_area(self.area)
            .child(
                svg()
                    .path(self.icon.path())
                    .size(px(14.))
                    .flex_none()
                    .text_color(colors.text_muted)
                    .group_hover(self.id, move |style| style.text_color(hover_icon)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Menu, MenuItem};

    actions!(title_bar_tests, [First, Second]);

    #[test]
    fn arrow_keys_wrap_around_the_menus() {
        assert_eq!(stepped(4, 5, true), 0);
        assert_eq!(stepped(0, 5, false), 4);
        assert_eq!(stepped(1, 5, true), 2);
    }

    #[test]
    fn a_separator_divides_the_entry_after_it() {
        let menu = Menu {
            name: "File".into(),
            disabled: false,
            items: vec![
                MenuItem::separator(),
                MenuItem::action("First", First),
                MenuItem::separator(),
                MenuItem::action("Second", Second),
            ],
        };
        let entries = entries(menu.owned());
        let divided: Vec<bool> = entries.iter().map(MenuEntry::is_divided).collect();
        assert_eq!(divided, [false, true]);
    }
}
