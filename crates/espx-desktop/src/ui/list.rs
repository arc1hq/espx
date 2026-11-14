use super::{prelude::*, ClickHandler, Icon, IconName, IconSize, Label, LabelSize};
use gpui::Pixels;

#[derive(IntoElement, Default)]
pub struct List {
    children: Vec<AnyElement>,
}

impl List {
    pub fn new() -> List {
        List::default()
    }
}

impl ParentElement for List {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for List {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let border = cx.theme().colors().border;
        v_flex()
            .border_1()
            .border_color(border)
            .rounded(px(8.))
            .overflow_hidden()
            .children(self.children.into_iter().enumerate().map(|(index, child)| {
                v_flex()
                    .when(index > 0, |row| row.border_t_1().border_color(border))
                    .child(child)
            }))
    }
}

#[derive(IntoElement)]
pub struct ListItem {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    description_color: Color,
    single_line: bool,
    title_suffix: Option<AnyElement>,
    start_slot: Option<AnyElement>,
    end_slot: Option<AnyElement>,
    end_width: Option<Pixels>,
    below: Option<AnyElement>,
    on_click: Option<ClickHandler>,
}

impl ListItem {
    pub const ACTION_COLUMN: f32 = 184.;

    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> ListItem {
        ListItem {
            id: id.into(),
            title: title.into(),
            description: None,
            description_color: Color::Placeholder,
            single_line: false,
            title_suffix: None,
            start_slot: None,
            end_slot: None,
            end_width: None,
            below: None,
            on_click: None,
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> ListItem {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn description_color(mut self, color: Color) -> ListItem {
        self.description_color = color;
        self
    }

    #[must_use]
    pub fn single_line(mut self) -> ListItem {
        self.single_line = true;
        self
    }

    #[must_use]
    pub fn title_suffix(mut self, suffix: impl IntoElement) -> ListItem {
        self.title_suffix = Some(suffix.into_any_element());
        self
    }

    #[must_use]
    pub fn start_slot(mut self, start: impl IntoElement) -> ListItem {
        self.start_slot = Some(start.into_any_element());
        self
    }

    #[must_use]
    pub fn end_slot(mut self, end: impl IntoElement) -> ListItem {
        self.end_slot = Some(end.into_any_element());
        self
    }

    #[must_use]
    pub fn end_width(mut self, width: Pixels) -> ListItem {
        self.end_width = Some(width);
        self
    }

    #[must_use]
    pub fn below(mut self, below: impl IntoElement) -> ListItem {
        self.below = Some(below.into_any_element());
        self
    }
}

impl Clickable for ListItem {
    fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ListItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let hover = cx.theme().colors().surface_subtle;
        h_flex()
            .id(self.id)
            .min_h(px(42.))
            .px(Spacing::Large.px())
            .py(if self.single_line {
                Spacing::Small.px()
            } else {
                Spacing::Medium.px()
            })
            .gap(if self.single_line {
                Spacing::Medium.px()
            } else {
                Spacing::Large.px()
            })
            .when_some(self.on_click, |item, handler| {
                item.cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .children(self.start_slot.map(|start| div().flex_none().child(start)))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(
                        h_flex()
                            .when(self.single_line, |row| row.w_full().min_w_0())
                            .gap(px(8.))
                            .child(
                                Label::new(self.title)
                                    .weight(FontWeight::MEDIUM)
                                    .when(self.single_line, Label::truncate),
                            )
                            .children(
                                self.title_suffix
                                    .map(|suffix| div().flex_none().child(suffix)),
                            ),
                    )
                    .when_some(self.description, |column, description| {
                        column.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(self.description_color)
                                .when(self.single_line, Label::truncate),
                        )
                    })
                    .children(
                        self.below
                            .map(|below| div().mt(Spacing::Small.px()).child(below)),
                    ),
            )
            .children(self.end_slot.map(|end| {
                h_flex()
                    .flex_none()
                    .justify_end()
                    .when_some(self.end_width, Styled::w)
                    .child(end)
            }))
    }
}

#[derive(IntoElement)]
pub struct Disclosure {
    id: ElementId,
    label: SharedString,
    children: Vec<AnyElement>,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Disclosure {
        Disclosure {
            id: id.into(),
            label: label.into(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for Disclosure {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Disclosure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let open = *state.read(cx);
        v_flex()
            .gap(Spacing::XSmall.px())
            .child(
                h_flex()
                    .id(self.id)
                    .gap(Spacing::XSmall.px())
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        state.update(cx, |open, cx| {
                            *open = !*open;
                            cx.notify();
                        });
                    })
                    .child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(IconSize::XSmall)
                        .color(Color::Placeholder),
                    )
                    .child(
                        Label::new(self.label)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    ),
            )
            .when(open, |disclosure| {
                disclosure.child(
                    v_flex()
                        .gap(Spacing::XSmall.px())
                        .pl(Spacing::XLarge.px())
                        .children(self.children),
                )
            })
    }
}

#[derive(IntoElement, Default)]
pub struct Details {
    rows: Vec<(SharedString, SharedString, bool)>,
}

impl Details {
    pub fn new() -> Details {
        Details::default()
    }

    #[must_use]
    pub fn row(mut self, key: impl Into<SharedString>, value: impl Into<SharedString>) -> Details {
        self.rows.push((key.into(), value.into(), true));
        self
    }

    #[must_use]
    pub fn text(mut self, key: impl Into<SharedString>, value: impl Into<SharedString>) -> Details {
        self.rows.push((key.into(), value.into(), false));
        self
    }
}

impl RenderOnce for Details {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        v_flex()
            .gap(Spacing::Small.px())
            .children(self.rows.into_iter().map(|(key, value, mono)| {
                h_flex()
                    .items_start()
                    .child(
                        div()
                            .w(px(112.))
                            .flex_none()
                            .child(Label::new(key).color(Color::Placeholder)),
                    )
                    .child(div().w_full().min_w_0().child(if mono {
                        Label::new(value).mono().size(LabelSize::Small)
                    } else {
                        Label::new(value)
                    }))
            }))
    }
}

#[derive(IntoElement, Default)]
pub struct SettingGroup {
    children: Vec<AnyElement>,
}

impl SettingGroup {
    pub fn new() -> SettingGroup {
        SettingGroup::default()
    }
}

impl ParentElement for SettingGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let border = cx.theme().colors().border;
        v_flex().children(self.children.into_iter().enumerate().map(|(index, child)| {
            v_flex()
                .when(index > 0, |row| row.border_t_1().border_color(border))
                .child(child)
        }))
    }
}

#[derive(IntoElement)]
pub struct SettingRow {
    title: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> SettingRow {
        SettingRow {
            title: title.into(),
            description: None,
            control: None,
        }
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> SettingRow {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn control(mut self, control: impl IntoElement) -> SettingRow {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex()
            .min_h(px(56.))
            .py(Spacing::Large.px())
            .gap(Spacing::XXLarge.px())
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .child(Label::new(self.title))
                    .when_some(self.description, |column, description| {
                        column.child(
                            Label::new(description)
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    }),
            )
            .children(self.control.map(|control| div().flex_none().child(control)))
    }
}
