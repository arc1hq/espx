use super::{prelude::*, Headline, HeadlineSize, Label, LabelSize};
use crate::theme::UI_FONT;
use gpui::{AnyView, MouseButton};

type DismissHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModalSize {
    #[default]
    Default,
    Large,
}

impl ModalSize {
    fn width(self) -> gpui::Pixels {
        px(match self {
            ModalSize::Default => 380.,
            ModalSize::Large => 480.,
        })
    }
}

const MODAL_MARGIN: f32 = 24.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ModalPlacement {
    #[default]
    Layer,
    InPlace,
}

#[derive(IntoElement)]
pub struct Modal {
    title: SharedString,
    description: Option<SharedString>,
    size: ModalSize,
    placement: ModalPlacement,
    body: Vec<AnyElement>,
    footer: Vec<AnyElement>,
    footer_start: Option<AnyElement>,
    on_dismiss: Option<DismissHandler>,
}

impl Modal {
    pub fn new(title: impl Into<SharedString>) -> Modal {
        Modal {
            title: title.into(),
            description: None,
            size: ModalSize::Default,
            placement: ModalPlacement::Layer,
            body: Vec::new(),
            footer: Vec::new(),
            footer_start: None,
            on_dismiss: None,
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Modal {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn size(mut self, size: ModalSize) -> Modal {
        self.size = size;
        self
    }

    #[must_use]
    pub fn in_place(mut self) -> Modal {
        self.placement = ModalPlacement::InPlace;
        self
    }

    #[must_use]
    pub fn action(mut self, action: impl IntoElement) -> Modal {
        self.footer.push(action.into_any_element());
        self
    }

    #[must_use]
    pub fn footer_start(mut self, element: impl IntoElement) -> Modal {
        self.footer_start = Some(element.into_any_element());
        self
    }

    #[must_use]
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Modal {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl ParentElement for Modal {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Modal {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        let layered = self.placement == ModalPlacement::Layer;
        let tallest = window.viewport_size().height - px(MODAL_MARGIN * 2.);
        let dialog = v_flex()
            .w(self.size.width())
            .max_w_full()
            .when(layered, |dialog| dialog.max_h(tallest))
            .p(Spacing::XLarge.px())
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .rounded(px(10.))
            .shadow(theme.elevated_shadow())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .child(Headline::new(self.title).size(HeadlineSize::Medium)),
            )
            .when_some(self.description, |dialog, description| {
                dialog.child(
                    div()
                        .flex_none()
                        .mt(px(4.))
                        .child(Label::new(description).color(Color::Muted)),
                )
            })
            .when(!self.body.is_empty(), |dialog| {
                dialog.child(
                    v_flex()
                        .id("modal-body")
                        .flex_shrink(1.)
                        .min_h_0()
                        .overflow_y_scroll()
                        .mt(Spacing::XLarge.px())
                        .gap(Spacing::Large.px())
                        .children(self.body),
                )
            })
            .child(
                h_flex()
                    .flex_none()
                    .mt(Spacing::XLarge.px())
                    .gap(px(8.))
                    .child(h_flex().w_full().min_w_0().children(self.footer_start))
                    .children(self.footer),
            );
        match self.placement {
            ModalPlacement::InPlace => dialog.into_any_element(),
            ModalPlacement::Layer => div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .p(px(MODAL_MARGIN))
                .bg(colors.scrim)
                .occlude()
                .when_some(self.on_dismiss, |scrim, dismiss| {
                    scrim.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        dismiss(window, cx);
                    })
                })
                .child(dialog)
                .into_any_element(),
        }
    }
}

#[derive(IntoElement)]
pub struct Popover {
    title: SharedString,
    description: Option<SharedString>,
    leading: Option<AnyElement>,
    children: Vec<AnyElement>,
    footer: Vec<AnyElement>,
}

impl Popover {
    pub fn new(title: impl Into<SharedString>) -> Popover {
        Popover {
            title: title.into(),
            description: None,
            leading: None,
            children: Vec::new(),
            footer: Vec::new(),
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Popover {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn leading(mut self, leading: impl IntoElement) -> Popover {
        self.leading = Some(leading.into_any_element());
        self
    }

    #[must_use]
    pub fn footer(mut self, item: impl IntoElement) -> Popover {
        self.footer.push(item.into_any_element());
        self
    }

    #[must_use]
    pub fn row(self, key: impl Into<SharedString>, value: impl IntoElement) -> Popover {
        self.child(
            h_flex()
                .gap(px(10.))
                .child(
                    Label::new(key)
                        .size(LabelSize::Small)
                        .color(Color::Placeholder)
                        .grow(),
                )
                .child(value),
        )
    }
}

impl ParentElement for Popover {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Popover {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        let border = colors.border;
        v_flex()
            .w(px(280.))
            .bg(colors.surface)
            .border_1()
            .border_color(border)
            .rounded(px(8.))
            .shadow(theme.elevated_shadow())
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                v_flex()
                    .px(Spacing::Large.px())
                    .pt(Spacing::Medium.px())
                    .pb(Spacing::Medium.px())
                    .child(
                        h_flex()
                            .gap(px(8.))
                            .children(self.leading)
                            .child(Headline::new(self.title).size(HeadlineSize::Small)),
                    )
                    .when_some(self.description, |header, description| {
                        header.child(
                            div().mt(px(2.)).child(
                                Label::new(description)
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            ),
                        )
                    }),
            )
            .children(self.children.into_iter().map(|child| {
                div()
                    .px(Spacing::Large.px())
                    .py(Spacing::Small.px())
                    .border_t_1()
                    .border_color(border)
                    .child(child)
            }))
            .when(!self.footer.is_empty(), |popover| {
                popover.child(
                    h_flex()
                        .gap(px(6.))
                        .px(Spacing::Large.px())
                        .py(Spacing::Medium.px())
                        .border_t_1()
                        .border_color(border)
                        .bg(colors.surface_subtle)
                        .children(self.footer),
                )
            })
    }
}

pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    pub fn text(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
        let text = text.into();
        move |_, cx| {
            let text = text.clone();
            cx.new(|_| Tooltip { text }).into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Tooltip>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        div()
            .max_w(px(320.))
            .px(Spacing::Medium.px())
            .py(Spacing::XSmall.px())
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .rounded(px(6.))
            .shadow(theme.elevated_shadow())
            .font_family(UI_FONT)
            .text_color(colors.text)
            .child(Label::new(self.text.clone()).size(LabelSize::Small))
    }
}
