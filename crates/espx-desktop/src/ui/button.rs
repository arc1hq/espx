use super::{
    prelude::*, rems_from_px, ClickHandler, Icon, IconName, IconSize, KeyHint, Label, LabelSize,
};
use gpui::{Action, ClipboardItem, FocusHandle, MouseButton, Pixels, Rems};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
    Filled,
    #[default]
    Outlined,
    Subtle,
    Destructive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Large,
    #[default]
    Default,
    Compact,
}

impl ButtonSize {
    pub fn height(self) -> Pixels {
        px(match self {
            ButtonSize::Large => 28.,
            ButtonSize::Default => 26.,
            ButtonSize::Compact => 22.,
        })
    }

    fn padding(self) -> Pixels {
        px(match self {
            ButtonSize::Large | ButtonSize::Default => 8.,
            ButtonSize::Compact => 6.,
        })
    }

    fn radius(self) -> Pixels {
        px(match self {
            ButtonSize::Large | ButtonSize::Default => 6.,
            ButtonSize::Compact => 4.,
        })
    }

    fn text(self) -> Rems {
        rems_from_px(match self {
            ButtonSize::Large => 13.,
            ButtonSize::Default => 12.5,
            ButtonSize::Compact => 12.,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ButtonWidth {
    #[default]
    Auto,
    Full,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Corners {
    #[default]
    All,
    Left,
    Right,
}

#[derive(IntoElement)]
pub struct ButtonLike {
    id: ElementId,
    style: ButtonStyle,
    size: ButtonSize,
    disabled: bool,
    busy: bool,
    selected: bool,
    width: ButtonWidth,
    corners: Corners,
    focus: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

impl ButtonLike {
    pub fn new(id: impl Into<ElementId>) -> ButtonLike {
        ButtonLike {
            id: id.into(),
            style: ButtonStyle::default(),
            size: ButtonSize::default(),
            disabled: false,
            busy: false,
            selected: false,
            width: ButtonWidth::Auto,
            corners: Corners::All,
            focus: None,
            on_click: None,
            children: Vec::new(),
        }
    }

    #[must_use]
    pub fn track_focus(mut self, focus: &FocusHandle) -> ButtonLike {
        self.focus = Some(focus.clone());
        self
    }

    #[must_use]
    pub fn style(mut self, style: ButtonStyle) -> ButtonLike {
        self.style = style;
        self
    }

    #[must_use]
    pub fn size(mut self, size: ButtonSize) -> ButtonLike {
        self.size = size;
        self
    }

    #[must_use]
    pub fn busy(mut self, busy: bool) -> ButtonLike {
        self.busy = busy;
        self
    }

    #[must_use]
    pub fn full_width(mut self) -> ButtonLike {
        self.width = ButtonWidth::Full;
        self
    }

    #[must_use]
    pub(super) fn square(mut self) -> ButtonLike {
        self.width = ButtonWidth::Square;
        self
    }

    #[must_use]
    pub(super) fn dimmed(&self) -> bool {
        self.disabled && !self.busy
    }

    pub(super) fn corners(mut self, corners: Corners) -> ButtonLike {
        self.corners = corners;
        self
    }
}

pub(super) fn foreground(style: ButtonStyle) -> Color {
    match style {
        ButtonStyle::Filled => Color::Inverse,
        ButtonStyle::Destructive => Color::Custom(gpui::white()),
        ButtonStyle::Outlined => Color::Default,
        ButtonStyle::Subtle => Color::Muted,
    }
}

impl Clickable for ButtonLike {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Disableable for ButtonLike {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Toggleable for ButtonLike {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl ParentElement for ButtonLike {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ButtonLike {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let (background, border, hover_background, hover_border) = match self.style {
            ButtonStyle::Filled => (
                colors.text,
                colors.text,
                colors.text_muted,
                colors.text_muted,
            ),
            ButtonStyle::Destructive => {
                let error = cx.theme().status().error;
                let hover = error.opacity(0.85);
                (error, error, hover, hover)
            }
            ButtonStyle::Outlined => (
                colors.surface,
                colors.border,
                colors.element_background,
                colors.border_strong,
            ),
            ButtonStyle::Subtle => {
                let resting = if self.selected {
                    colors.ghost_element_selected
                } else {
                    gpui::transparent_black()
                };
                (
                    resting,
                    resting,
                    colors.ghost_element_hover,
                    colors.ghost_element_hover,
                )
            }
        };
        let (background, border) = if self.dimmed() {
            match self.style {
                ButtonStyle::Subtle => (background, border),
                ButtonStyle::Filled | ButtonStyle::Destructive | ButtonStyle::Outlined => {
                    (colors.element_background, colors.border)
                }
            }
        } else {
            (background, border)
        };
        let inert = self.disabled || self.busy;
        let interactive = !inert && self.on_click.is_some();
        let ring = colors.border_focused;
        h_flex()
            .id(self.id)
            .flex_none()
            .h(self.size.height())
            .map(|button| match self.width {
                ButtonWidth::Auto => button.px(self.size.padding()),
                ButtonWidth::Full => button.px(self.size.padding()).w_full(),
                ButtonWidth::Square => button.w(self.size.height()).justify_center(),
            })
            .gap(px(6.))
            .map(|button| match self.corners {
                Corners::All => button.rounded(self.size.radius()),
                Corners::Left => button.rounded_l(self.size.radius()),
                Corners::Right => button.rounded_r(self.size.radius()),
            })
            .border_1()
            .border_color(border)
            .bg(background)
            .text_size(self.size.text())
            .whitespace_nowrap()
            .when(interactive, |button| {
                button
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_background).border_color(hover_border))
            })
            .when_some(self.focus.filter(|_| interactive), |button, focus| {
                button
                    .track_focus(&focus)
                    .focus(move |style| style.border_color(ring))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            })
            .when_some(self.on_click.filter(|_| !inert), |button, handler| {
                button.on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    handler(event, window, cx);
                })
            })
            .children(self.children)
    }
}

#[derive(IntoElement)]
pub struct Button {
    base: ButtonLike,
    label: SharedString,
    icon: Option<IconName>,
    color: Option<Color>,
    key_hint: Option<KeyHint>,
    key_binding: Option<Box<dyn Action>>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
        Button {
            base: ButtonLike::new(id),
            label: label.into(),
            icon: None,
            color: None,
            key_hint: None,
            key_binding: None,
        }
    }

    #[must_use]
    pub fn key_hint(mut self, hint: KeyHint) -> Button {
        self.key_hint = Some(hint);
        self
    }

    #[must_use]
    pub fn key_binding(mut self, action: impl Action) -> Button {
        self.key_binding = Some(Box::new(action));
        self
    }

    #[must_use]
    pub fn style(mut self, style: ButtonStyle) -> Button {
        self.base = self.base.style(style);
        self
    }

    #[must_use]
    pub fn size(mut self, size: ButtonSize) -> Button {
        self.base = self.base.size(size);
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: IconName) -> Button {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn busy(mut self, busy: bool) -> Button {
        self.base = self.base.busy(busy);
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> Button {
        self.color = Some(color);
        self
    }

    #[must_use]
    pub fn track_focus(mut self, focus: &FocusHandle) -> Button {
        self.base = self.base.track_focus(focus);
        self
    }

    #[must_use]
    pub(super) fn corners(mut self, corners: Corners) -> Button {
        self.base = self.base.corners(corners);
        self
    }
}

impl Clickable for Button {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.base = self.base.on_click(handler);
        self
    }
}

impl Disableable for Button {
    fn disabled(mut self, disabled: bool) -> Self {
        self.base = self.base.disabled(disabled);
        self
    }
}

impl Toggleable for Button {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.base = self.base.toggle_state(selected);
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let dimmed = self.base.dimmed();
        let color = if dimmed {
            Color::Disabled
        } else {
            self.color.unwrap_or(foreground(self.base.style))
        };
        let hint = if dimmed
            || matches!(
                self.base.style,
                ButtonStyle::Filled | ButtonStyle::Destructive
            ) {
            Color::Disabled
        } else {
            Color::Placeholder
        };
        let size = match self.base.size {
            ButtonSize::Large => LabelSize::Default,
            ButtonSize::Default => LabelSize::Small,
            ButtonSize::Compact => LabelSize::XSmall,
        };
        let key_hint = self.key_hint.or_else(|| {
            let action = self.key_binding.as_ref()?;
            let binding = window.highest_precedence_binding_for_action(action.as_ref())?;
            Some(KeyHint::for_binding(&binding))
        });
        let icon = if self.base.busy {
            Some(busy_icon(color))
        } else {
            self.icon
                .map(|icon| Icon::new(icon).size(IconSize::Small).color(color))
        };
        self.base
            .children(icon)
            .child(
                Label::new(self.label)
                    .size(size)
                    .color(color)
                    .weight(FontWeight::MEDIUM),
            )
            .when_some(key_hint, |button, keys| {
                button.child(keys.size(size).color(hint))
            })
    }
}

#[derive(IntoElement)]
pub struct IconButton {
    base: ButtonLike,
    icon: IconName,
    color: Color,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: IconName) -> IconButton {
        IconButton {
            base: ButtonLike::new(id)
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .square(),
            icon,
            color: Color::Muted,
        }
    }

    #[must_use]
    pub fn busy(mut self, busy: bool) -> IconButton {
        self.base = self.base.busy(busy);
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> IconButton {
        self.color = color;
        self
    }

    #[must_use]
    pub fn track_focus(mut self, focus: &FocusHandle) -> IconButton {
        self.base = self.base.track_focus(focus);
        self
    }
}

impl Clickable for IconButton {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.base = self.base.on_click(handler);
        self
    }
}

impl Disableable for IconButton {
    fn disabled(mut self, disabled: bool) -> Self {
        self.base = self.base.disabled(disabled);
        self
    }
}

impl Toggleable for IconButton {
    fn toggle_state(mut self, selected: bool) -> Self {
        self.base = self.base.toggle_state(selected);
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let color = if self.base.dimmed() {
            Color::Disabled
        } else {
            self.color
        };
        let icon = if self.base.busy {
            busy_icon(color)
        } else {
            Icon::new(self.icon).size(IconSize::Small).color(color)
        };
        self.base.child(icon)
    }
}

fn busy_icon(color: Color) -> Icon {
    Icon::new(IconName::Loader)
        .size(IconSize::Small)
        .color(color)
        .spinning()
}

#[derive(IntoElement)]
pub struct CopyField {
    id: ElementId,
    text: SharedString,
}

impl CopyField {
    pub fn new(id: impl Into<ElementId>, text: impl Into<SharedString>) -> CopyField {
        CopyField {
            id: id.into(),
            text: text.into(),
        }
    }
}

impl RenderOnce for CopyField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let hover = colors.border_strong;
        let text = self.text.clone();
        h_flex()
            .id(self.id)
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .gap(px(8.))
            .px(Spacing::Medium.px())
            .py(Spacing::XSmall.px())
            .rounded(px(5.))
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface_subtle)
            .cursor_pointer()
            .hover(move |style| style.border_color(hover))
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            })
            .child(
                Label::new(self.text)
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Muted)
                    .grow()
                    .truncate(),
            )
            .child(
                Label::new("Copy")
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
    }
}

#[derive(IntoElement)]
pub struct SegmentedControl {
    id: ElementId,
    size: ButtonSize,
    options: Vec<(SharedString, bool, ClickHandler)>,
}

impl SegmentedControl {
    pub fn new(id: impl Into<ElementId>) -> SegmentedControl {
        SegmentedControl {
            id: id.into(),
            size: ButtonSize::Default,
            options: Vec::new(),
        }
    }

    #[must_use]
    pub fn size(mut self, size: ButtonSize) -> SegmentedControl {
        self.size = size;
        self
    }

    #[must_use]
    pub fn option(
        mut self,
        label: impl Into<SharedString>,
        selected: bool,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> SegmentedControl {
        self.options
            .push((label.into(), selected, Box::new(handler)));
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let label_size = match self.size {
            ButtonSize::Large => LabelSize::Default,
            ButtonSize::Default => LabelSize::Small,
            ButtonSize::Compact => LabelSize::XSmall,
        };
        let colors = cx.theme().colors();
        let selected_background = colors.surface;
        let hover = colors.ghost_element_hover;
        h_flex()
            .id(self.id)
            .flex_none()
            .h(self.size.height())
            .p(px(2.))
            .gap(px(2.))
            .rounded(self.size.radius())
            .bg(colors.element_background)
            .children(self.options.into_iter().enumerate().map(
                |(index, (label, selected, handler))| {
                    h_flex()
                        .id(index)
                        .h_full()
                        .px(px(10.))
                        .rounded(self.size.radius() - px(2.))
                        .cursor_pointer()
                        .when(selected, |option| option.bg(selected_background))
                        .when(!selected, |option| {
                            option.hover(move |style| style.bg(hover))
                        })
                        .on_click(move |event, window, cx| handler(event, window, cx))
                        .child(
                            Label::new(label)
                                .size(label_size)
                                .weight(FontWeight::MEDIUM)
                                .color(if selected {
                                    Color::Default
                                } else {
                                    Color::Muted
                                }),
                        )
                },
            ))
    }
}
