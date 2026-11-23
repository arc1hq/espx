mod page_data;

use crate::live::Now;
use crate::updater::{CliLink, Status, Trigger, Updater};
use crate::views::{InstallCommandLineTool, OpenSettings, Workspace};
use espx_desktop::primary;
use espx_desktop::settings::{self, Settings, SettingsStore};
use espx_desktop::theme::{self, UI_FONT};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    drag_area, Banner, Button, ButtonLike, ButtonSize, ButtonStyle, EmptyState, Headline, IconName,
    InputEvent, InputField, KeyHint, Label, LabelSize, Select, SettingGroup, SettingRow, Switch,
    TextInput, TitleBar, Tooltip, DRAWN_TITLE_BAR,
};
use gpui::{
    actions, point, size, Action, Bounds, Entity, FocusHandle, Focusable, KeyBinding, MouseButton,
    Pixels, ScrollHandle, Subscription, TitlebarOptions, WindowBounds, WindowOptions,
};
use page_data::{Category, Control, SettingItem};
use std::path::Path;
use std::rc::Rc;

actions!(
    settings_ui,
    [
        FocusSearch,
        ClearSearch,
        NextCategory,
        PreviousCategory,
        FocusNext,
        FocusPrevious,
        CloseWindow
    ]
);

const CONTEXT: &str = "SettingsWindow";
const NAVIGATION: &str = "SettingsNavigation";
const NAV_WIDTH: Pixels = px(208.);
const NAV_TOP: Pixels = if DRAWN_TITLE_BAR { px(12.) } else { px(40.) };

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(primary!(","), OpenSettings, None),
        KeyBinding::new(primary!("f"), FocusSearch, Some(CONTEXT)),
        KeyBinding::new("escape", ClearSearch, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(CONTEXT)),
        KeyBinding::new(primary!("w"), CloseWindow, Some(CONTEXT)),
        KeyBinding::new("down", NextCategory, Some(NAVIGATION)),
        KeyBinding::new("up", PreviousCategory, Some(NAVIGATION)),
    ]);
}

pub fn open(cx: &mut App) -> gpui::Result<()> {
    open_at(None, cx)
}

pub fn open_key_bindings(cx: &mut App) -> gpui::Result<()> {
    open_at(Some(Category::KeyBindings), cx)
}

pub fn open_recordings(cx: &mut App) -> gpui::Result<()> {
    open_at(Some(Category::Recordings), cx)
}

fn open_at(category: Option<Category>, cx: &mut App) -> gpui::Result<()> {
    theme::reload(cx);
    let existing = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<SettingsWindow>());
    if let Some(existing) = existing {
        return existing.update(cx, |view, window, cx| {
            window.activate_window();
            view.focus_search(window, cx);
            if let Some(category) = category {
                view.show(category, cx);
            }
        });
    }
    let bounds = Bounds::centered(None, size(px(760.), px(560.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("espx settings".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(14.))),
        }),
        window_min_size: Some(size(px(620.), px(400.))),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| {
            let mut view = SettingsWindow::new(window, cx);
            if let Some(category) = category {
                view.category = category;
            }
            view
        })
    })?;
    Ok(())
}

fn dispatch_to_workspace(action: Box<dyn Action>, activate: bool, cx: &mut App) {
    let workspace = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<Workspace>());
    if let Some(workspace) = workspace {
        workspace
            .update(cx, |_, window, cx| {
                if activate {
                    window.activate_window();
                }
                window.dispatch_action(action, cx);
            })
            .ok();
    }
}

pub struct SettingsWindow {
    focus: FocusHandle,
    navigation: FocusHandle,
    search: Entity<TextInput>,
    category: Category,
    items: Vec<SettingItem>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<SettingsWindow>) -> SettingsWindow {
        let search = cx.new(|cx| TextInput::new("Search settings", cx));
        let mut subscriptions = vec![
            cx.subscribe(&search, |view, _, event: &InputEvent, cx| match event {
                InputEvent::Changed(_) => view.query_changed(cx),
                InputEvent::Submitted(_) => {}
            }),
            cx.observe_global::<SettingsStore>(|_, cx| cx.notify()),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::system_changed(window.appearance(), cx);
            }),
        ];
        if let Some(updater) = Updater::global(cx) {
            subscriptions.push(cx.observe(&updater, |_, _, cx| cx.notify()));
        }
        search.read(cx).focus_handle(cx).focus(window, cx);
        SettingsWindow {
            focus: cx.focus_handle(),
            navigation: cx.focus_handle().tab_stop(true),
            search,
            category: Category::Appearance,
            items: page_data::items(),
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn query(&self, cx: &App) -> String {
        self.search.read(cx).text().trim().to_lowercase()
    }

    fn visible(&self, query: &str) -> Vec<(Category, usize)> {
        Category::ALL
            .into_iter()
            .filter_map(|category| {
                let count = self
                    .items
                    .iter()
                    .filter(|item| item.category == category && item.matches(query))
                    .count();
                (count > 0).then_some((category, count))
            })
            .collect()
    }

    fn query_changed(&mut self, cx: &mut Context<SettingsWindow>) {
        let visible = self.visible(&self.query(cx));
        if !visible
            .iter()
            .any(|(category, _)| *category == self.category)
        {
            if let Some((first, _)) = visible.first() {
                self.category = *first;
            }
        }
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn select(&mut self, category: Category, cx: &mut Context<SettingsWindow>) {
        self.category = category;
        let query = self.query(cx);
        if query.is_empty() {
            self.scroll.set_offset(point(px(0.), px(0.)));
        } else if let Some(group) = self
            .visible(&query)
            .iter()
            .position(|(visible, _)| *visible == category)
        {
            self.scroll.scroll_to_item(group);
        }
        cx.notify();
    }

    fn show(&mut self, category: Category, cx: &mut Context<SettingsWindow>) {
        self.search.update(cx, |search, cx| search.set_text("", cx));
        self.select(category, cx);
    }

    fn step(&mut self, forward: bool, cx: &mut Context<SettingsWindow>) {
        let visible = self.visible(&self.query(cx));
        let Some(current) = visible
            .iter()
            .position(|(category, _)| *category == self.category)
        else {
            return;
        };
        let next = if forward {
            (current + 1).min(visible.len() - 1)
        } else {
            current.saturating_sub(1)
        };
        if let Some((category, _)) = visible.get(next) {
            self.select(*category, cx);
        }
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<SettingsWindow>) {
        self.search.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn next_category(&mut self, _: &NextCategory, _: &mut Window, cx: &mut Context<Self>) {
        self.step(true, cx);
    }

    fn previous_category(&mut self, _: &PreviousCategory, _: &mut Window, cx: &mut Context<Self>) {
        self.step(false, cx);
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
    }

    fn clear_search(&mut self, _: &ClearSearch, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).text().is_empty() {
            cx.propagate();
            return;
        }
        self.search.update(cx, TextInput::clear);
        self.focus_search(window, cx);
    }

    fn navigation(&self, query: &str, cx: &Context<SettingsWindow>) -> impl IntoElement {
        let visible = self.visible(query);
        let searching = !query.is_empty();
        let view = cx.entity().downgrade();
        let ring = cx.theme().colors().border_focused;
        v_flex()
            .id("settings-navigation")
            .key_context(NAVIGATION)
            .track_focus(&self.navigation)
            .flex_1()
            .min_h_0()
            .gap(px(1.))
            .mt(Spacing::Medium.px())
            .p(px(1.))
            .rounded(px(7.))
            .border_1()
            .border_color(gpui::transparent_black())
            .focus(move |style| style.border_color(ring))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(visible.is_empty(), |list| {
                list.child(
                    div()
                        .px(Spacing::Medium.px())
                        .py(Spacing::XSmall.px())
                        .child(
                            Label::new("No matches")
                                .size(LabelSize::Small)
                                .color(Color::ChromePlaceholder),
                        ),
                )
            })
            .children(visible.into_iter().map(|(category, count)| {
                let view = view.clone();
                let selected = category == self.category;
                ButtonLike::new(category.title())
                    .style(ButtonStyle::Subtle)
                    .size(ButtonSize::Large)
                    .full_width()
                    .toggle_state(selected)
                    .child(
                        Label::new(category.title())
                            .color(Color::Chrome)
                            .when(selected, |label| label.weight(FontWeight::MEDIUM))
                            .grow()
                            .truncate(),
                    )
                    .when(searching, |entry| {
                        entry.child(
                            Label::new(count.to_string())
                                .size(LabelSize::XSmall)
                                .color(Color::ChromePlaceholder),
                        )
                    })
                    .on_click(move |_, _, cx| {
                        view.update(cx, |view, cx| view.select(category, cx)).ok();
                    })
            }))
    }

    fn sidebar(&self, query: &str, cx: &Context<SettingsWindow>) -> impl IntoElement {
        let colors = cx.theme().colors();
        v_flex()
            .w(NAV_WIDTH)
            .flex_none()
            .h_full()
            .px(Spacing::Medium.px())
            .pb(Spacing::Medium.px())
            .bg(colors.background)
            .border_r_1()
            .border_color(colors.border_chrome)
            .child(drag_area(div()).h(NAV_TOP).flex_none())
            .child(
                div()
                    .key_context(NAVIGATION)
                    .child(InputField::new(&self.search).icon(IconName::Search)),
            )
            .child(self.navigation(query, cx))
    }

    fn header(&self, query: &str, matches: usize) -> impl IntoElement {
        let (title, detail) = if query.is_empty() {
            (SharedString::from(self.category.title()), None)
        } else {
            (
                SharedString::from("Search results"),
                Some(match matches {
                    1 => format!("1 setting matches “{query}”"),
                    count => format!("{count} settings match “{query}”"),
                }),
            )
        };
        drag_area(h_flex())
            .h(px(56.))
            .flex_none()
            .px(Spacing::XXLarge.px())
            .gap(Spacing::Medium.px())
            .items_end()
            .pb(Spacing::Small.px())
            .child(Headline::new(title))
            .when_some(detail, |header, detail| {
                header.child(
                    div().pb(px(2.)).child(
                        Label::new(detail)
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
                )
            })
    }

    fn problems(cx: &App) -> Vec<AnyElement> {
        let store = cx.global::<SettingsStore>();
        let path = store.path().to_path_buf();
        let settings = store
            .problems()
            .iter()
            .map(|problem| (problem.to_string(), path.clone()));
        let themes = theme::problems(cx).iter().map(|problem| {
            let file = problem
                .path()
                .map_or_else(|| path.clone(), Path::to_path_buf);
            (problem.to_string(), file)
        });
        settings
            .chain(themes)
            .enumerate()
            .map(|(index, (message, path))| {
                Banner::new(Severity::Warning, message)
                    .end_slot(
                        Button::new(("reveal-settings", index), "Show file")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn row(index: usize, item: &SettingItem, settings: &Settings, cx: &App) -> SettingRow {
        SettingRow::new(item.title)
            .description(item.description)
            .control(control(("setting", index), &item.control, settings, cx))
    }

    fn page(&self, query: &str, settings: &Settings, cx: &App) -> Vec<AnyElement> {
        let rows = |category: Category| {
            self.items
                .iter()
                .enumerate()
                .filter(move |(_, item)| item.category == category && item.matches(query))
                .map(|(index, item)| SettingsWindow::row(index, item, settings, cx))
                .collect::<Vec<_>>()
        };
        if query.is_empty() {
            return vec![SettingGroup::new()
                .children(rows(self.category))
                .into_any_element()];
        }
        self.visible(query)
            .into_iter()
            .map(|(category, _)| {
                v_flex()
                    .pb(Spacing::XLarge.px())
                    .child(
                        div().pt(Spacing::Large.px()).child(
                            Label::new(category.title())
                                .size(LabelSize::Small)
                                .weight(FontWeight::MEDIUM)
                                .color(Color::Placeholder),
                        ),
                    )
                    .child(SettingGroup::new().children(rows(category)))
                    .into_any_element()
            })
            .collect()
    }
}

fn control(
    id: impl Into<ElementId>,
    control: &Control,
    settings: &Settings,
    cx: &App,
) -> AnyElement {
    let id = id.into();
    match control {
        Control::Switch(field) => {
            let field = *field;
            Switch::new(id, (field.get)(settings))
                .on_toggle(move |on, _, cx| {
                    settings::update(cx, |settings| (field.set)(settings, on));
                })
                .into_any_element()
        }
        Control::Select(field) => field
            .options(settings)
            .into_iter()
            .enumerate()
            .fold(
                Select::new(id, field.current(settings)),
                |select, (index, (label, selected))| {
                    let field = Rc::clone(field);
                    select.option(label, selected, move |_, cx| {
                        settings::update(cx, |settings| field.choose(index, settings));
                    })
                },
            )
            .into_any_element(),
        Control::Theme(appearance) => {
            let appearance = *appearance;
            let current = theme::chosen(appearance, cx);
            theme::themes(appearance, cx)
                .into_iter()
                .fold(Select::new(id, current.clone()), |select, choice| {
                    let selected = choice.name == current;
                    select.option(choice.name.clone(), selected, move |_, cx| {
                        theme::choose(&choice, cx);
                    })
                })
                .into_any_element()
        }
        Control::Button { label, run } => {
            let run = *run;
            Button::new(id, *label)
                .on_click(move |_, window, cx| run(window, cx))
                .into_any_element()
        }
        Control::Value(read) => Label::new(read())
            .mono()
            .size(LabelSize::Small)
            .color(Color::Muted)
            .into_any_element(),
        Control::Path(read) => {
            let path = read(cx);
            h_flex()
                .gap(Spacing::Medium.px())
                .child(
                    div().max_w(px(240.)).child(
                        Label::new(path.display().to_string())
                            .mono()
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                            .truncate(),
                    ),
                )
                .child(Button::new(id, "Reveal").on_click(move |_, _, cx| cx.reveal_path(&path)))
                .into_any_element()
        }
        Control::Link(url) => {
            let url = *url;
            Button::new(id, "Open")
                .icon(IconName::ArrowUpRight)
                .on_click(move |_, _, cx| cx.open_url(url))
                .into_any_element()
        }
        Control::Updates => updates(&id, cx),
        Control::CommandLineTool => command_line_tool(&id, cx),
        Control::Keys(action) => h_flex()
            .gap(Spacing::Large.px())
            .children(
                KeyHint::for_action(action().as_ref(), cx)
                    .into_iter()
                    .map(|hint| hint.color(Color::Default)),
            )
            .into_any_element(),
    }
}

fn note(text: impl Into<SharedString>, color: Color) -> Label {
    Label::new(text)
        .size(LabelSize::Small)
        .color(color)
        .truncate()
}

fn updates(id: &ElementId, cx: &App) -> AnyElement {
    let Some(updater) = Updater::global(cx) else {
        return note("Not available", Color::Muted).into_any_element();
    };
    let state = updater.read(cx);
    let summary = state.status.summary(state.checked, &Now::system());
    let failure = match &state.status {
        Status::Failed(message) => Some(message.clone()),
        Status::NotBundled
        | Status::Idle
        | Status::Checking
        | Status::Downloading { .. }
        | Status::Installing { .. }
        | Status::Ready { .. }
        | Status::UpToDate => None,
    };
    let color = if failure.is_some() {
        Color::Error
    } else {
        Color::Muted
    };
    let button = match &state.status {
        Status::NotBundled => None,
        Status::Ready { .. } => {
            let updater = updater.clone();
            Some(
                Button::new(id.clone(), "Restart to update")
                    .style(ButtonStyle::Filled)
                    .on_click(move |_, _, cx| updater.update(cx, Updater::restart)),
            )
        }
        status => {
            let updater = updater.clone();
            Some(
                Button::new(id.clone(), "Check now")
                    .busy(status.busy())
                    .on_click(move |_, _, cx| {
                        updater.update(cx, |updater, cx| updater.check(Trigger::Manual, cx));
                    }),
            )
        }
    };
    h_flex()
        .gap(Spacing::Medium.px())
        .child(
            div()
                .id("update-status")
                .max_w(px(240.))
                .min_w_0()
                .child(note(summary, color))
                .when_some(failure, |status, failure| {
                    status.tooltip(Tooltip::text(failure))
                }),
        )
        .children(button)
        .into_any_element()
}

fn command_line_tool(id: &ElementId, cx: &App) -> AnyElement {
    let cli = Updater::global(cx).map_or(CliLink::Unavailable, |updater| updater.read(cx).cli);
    let install = |label: &'static str| {
        Button::new(id.clone(), label)
            .busy(cli == CliLink::Linking)
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(InstallCommandLineTool), cx);
            })
            .into_any_element()
    };
    match cli {
        CliLink::Unavailable => {
            note("Comes with the installed app", Color::Muted).into_any_element()
        }
        CliLink::Linked => note("Installed", Color::Muted).into_any_element(),
        CliLink::Missing | CliLink::Linking => install("Install"),
        CliLink::Other => h_flex()
            .gap(Spacing::Medium.px())
            .child(note("Another espx is there", Color::Muted))
            .child(install("Replace"))
            .into_any_element(),
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.settings().clone();
        window.set_rem_size(settings.appearance.ui_font_size.rem_size());
        let colors = cx.theme().colors().clone();
        let query = self.query(cx);
        let matches = self
            .items
            .iter()
            .filter(|item| item.matches(&query))
            .count();
        let body: Vec<AnyElement> = if matches == 0 {
            vec![EmptyState::new(
                IconName::Search,
                "No settings found",
                format!("Nothing matches “{query}”. Try another word."),
            )
            .into_any_element()]
        } else {
            self.page(&query, &settings, cx)
        };
        h_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(SettingsWindow::next_category))
            .on_action(cx.listener(SettingsWindow::previous_category))
            .on_action(cx.listener(SettingsWindow::on_focus_search))
            .on_action(cx.listener(SettingsWindow::clear_search))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .size_full()
            .items_stretch()
            .flex_col()
            .bg(colors.surface)
            .font_family(UI_FONT)
            .text_color(colors.text)
            .when(DRAWN_TITLE_BAR, |root| {
                root.child(TitleBar::new().title("espx settings"))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.sidebar(&query, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.header(&query, matches))
                            .child(
                                v_flex()
                                    .flex_none()
                                    .px(Spacing::XXLarge.px())
                                    .children(SettingsWindow::problems(cx)),
                            )
                            .child(
                                div()
                                    .id("settings-page")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .px(Spacing::XXLarge.px())
                                    .pt(Spacing::Small.px())
                                    .pb(Spacing::Huge.px())
                                    .children(body),
                            ),
                    ),
            )
    }
}
