use super::prelude::*;
use gpui::MouseButton;

const GROUP: &str = "switch";

type ToggleHandler = Box<dyn Fn(bool, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    disabled: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Switch {
        Switch {
            id: id.into(),
            on,
            disabled: false,
            on_toggle: None,
        }
    }

    #[must_use]
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Switch {
        self.on_toggle = Some(Box::new(handler));
        self
    }
}

impl Disableable for Switch {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let (track, track_hover, thumb) = if self.on {
            (colors.text, colors.text_muted, colors.surface)
        } else {
            (colors.border_strong, colors.text_disabled, colors.surface)
        };
        let ring = colors.border_focused;
        let on = self.on;
        let handler = self.on_toggle.filter(|_| !self.disabled);
        let interactive = handler.is_some();
        h_flex()
            .id(self.id)
            .flex_none()
            .p(px(1.))
            .rounded_full()
            .border_2()
            .border_color(gpui::transparent_black())
            .group(GROUP)
            .when(self.disabled, |switch| switch.opacity(0.45))
            .when_some(handler, |switch, handler| {
                switch
                    .tab_index(0)
                    .cursor_pointer()
                    .focus(move |style| style.border_color(ring))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| handler(!on, window, cx))
            })
            .child(
                h_flex()
                    .w(px(28.))
                    .h(px(16.))
                    .px(px(2.))
                    .rounded_full()
                    .bg(track)
                    .when(on, Styled::justify_end)
                    .when(interactive, |track| {
                        track.group_hover(GROUP, move |style| style.bg(track_hover))
                    })
                    .child(div().size(px(12.)).rounded_full().bg(thumb)),
            )
    }
}
