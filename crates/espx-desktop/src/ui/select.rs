use super::menu::{self, MenuEntry, MenuState};
use super::{prelude::*, ButtonLike, ButtonStyle, Icon, IconName, IconSize, Label, LabelSize};
use gpui::Pixels;
use std::rc::Rc;

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    current: SharedString,
    options: Vec<MenuEntry>,
    disabled: bool,
    full_width: bool,
    min_width: Pixels,
}

impl Select {
    pub fn new(id: impl Into<ElementId>, current: impl Into<SharedString>) -> Select {
        Select {
            id: id.into(),
            current: current.into(),
            options: Vec::new(),
            disabled: false,
            full_width: false,
            min_width: px(140.),
        }
    }

    #[must_use]
    pub fn min_width(mut self, width: Pixels) -> Select {
        self.min_width = width;
        self
    }

    #[must_use]
    pub fn full_width(mut self) -> Select {
        self.full_width = true;
        self
    }

    #[must_use]
    pub fn option(
        mut self,
        label: impl Into<SharedString>,
        selected: bool,
        on_select: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Select {
        self.options
            .push(MenuEntry::new(label, on_select).checked(selected));
        self
    }
}

impl Disableable for Select {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| MenuState::new(cx));
        let options: Rc<[MenuEntry]> = self.options.into();
        let current = options.iter().position(MenuEntry::is_checked).unwrap_or(0);
        let (open, trigger_focus) = {
            let state = state.read(cx);
            (state.is_open(), state.trigger().clone())
        };
        let weak = state.downgrade();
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
            .on_click(move |event, window, cx| {
                if event.is_keyboard() {
                    return;
                }
                weak.update(cx, |state, cx| state.toggle(current, window, cx))
                    .ok();
            });
        div()
            .id(self.id)
            .relative()
            .flex_none()
            .min_w(self.min_width)
            .when(self.full_width, Styled::w_full)
            .child(menu::on_open(div(), &state, current, !self.disabled).child(trigger))
            .when(open, |select| {
                select.children(menu::overlay(&state, &options, window, cx))
            })
    }
}
