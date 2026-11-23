mod memory;

use espx_core::chips::{Chip, CHIPS};
use espx_desktop::fuzzy;
use espx_desktop::settings::{SettingsStore, ThemeMode};
use espx_desktop::theme::UI_FONT;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonLike, ButtonSize, ButtonStyle, Card, CopyField, Details, Disclosure,
    EmptyState, Headline, HeadlineSize, HighlightedLabel, Icon, IconButton, IconName, IconSize,
    Indicator, KeyHint, Label, LabelSize, List, ListItem, Mark, Page, Picker, PickerDelegate,
    Popover, ProgressBar, RecordingBadge, Section, SegmentedControl, Select, SettingGroup,
    SettingRow, StatusStrip, Switch, Tab, TabBar, Tag, Timeline, TitleBar, Toast, ToastAction,
    ToastManager, TOAST_WIDTH,
};
use espx_desktop::ui::{
    Callout, Checklist, ChecklistItem, ContextMenu, DropdownMenu, Expiry, FocusToasts, FormField,
    InputEvent, InputField, MenuEntry, Modal, ModalSize, SplitButton, StepState, SwitchField,
    TextInput,
};
use espx_desktop::{settings, theme, ui};
use gpui::{
    actions, point, size, Bounds, Entity, FocusHandle, Hsla, KeyBinding, Menu, MenuItem,
    Subscription, TitlebarOptions, WindowBounds, WindowControlArea, WindowOptions,
};
use std::io::Write;
use std::time::Duration;

pub struct ChipPickerDelegate {
    matches: Vec<fuzzy::Match>,
    selected: usize,
    picked: Option<&'static Chip>,
}

impl ChipPickerDelegate {
    fn new() -> ChipPickerDelegate {
        ChipPickerDelegate {
            matches: Vec::new(),
            selected: 0,
            picked: None,
        }
    }

    fn chip(&self, index: usize) -> Option<(&'static Chip, &fuzzy::Match)> {
        let found = self.matches.get(index)?;
        Some((CHIPS.get(found.candidate)?, found))
    }
}

impl PickerDelegate for ChipPickerDelegate {
    type ListItem = Div;

    fn placeholder(&self) -> SharedString {
        "Search chips".into()
    }

    fn no_matches(&self) -> SharedString {
        "No chip matches".into()
    }

    fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn selected_index(&self) -> usize {
        self.selected
    }

    fn set_selected_index(&mut self, index: usize) {
        self.selected = index;
    }

    fn update_matches(&mut self, query: &str) {
        self.matches = fuzzy::rank(query, CHIPS.iter().map(|chip| chip.name));
        self.selected = 0;
    }

    fn confirm(&mut self, _window: &mut Window, cx: &mut Context<Picker<Self>>) {
        self.picked = self.chip(self.selected).map(|(chip, _)| chip);
        cx.notify();
    }

    fn render_match(
        &self,
        index: usize,
        _selected: bool,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Option<Div> {
        let (chip, found) = self.chip(index)?;
        Some(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(Spacing::Large.px())
                .child(
                    HighlightedLabel::new(chip.name, found.positions.clone())
                        .grow()
                        .truncate(),
                )
                .child(Tag::neutral(chip.arch.label())),
        )
    }
}
const FLAVORS: [&str; 3] = ["Espresso", "Flat white", "Cortado"];

pub struct GalleryView {
    input: Entity<TextInput>,
    submitted: Option<SharedString>,
    picker: Entity<Picker<ChipPickerDelegate>>,
    switched: bool,
    flavor: usize,
    form_name: Entity<TextInput>,
    form_switched: bool,
    focus: FocusHandle,
    toasts: Entity<ToastManager>,
    acted: Option<SharedString>,
    memory: memory::MemorySample,
    _subscriptions: Vec<Subscription>,
}

impl GalleryView {
    pub fn new(window: &mut Window, cx: &mut Context<GalleryView>) -> GalleryView {
        let input = cx.new(|cx| TextInput::new("Type, then press Enter", cx));
        let events = cx.subscribe(&input, |gallery, input, event: &InputEvent, cx| {
            if let InputEvent::Submitted(text) = event {
                gallery.submitted = Some(text.clone());
                input.update(cx, TextInput::clear);
            }
            cx.notify();
        });
        let picker =
            cx.new(|cx| Picker::new(ChipPickerDelegate::new(), window, cx).max_height(px(184.)));
        let form_name = cx.new(|cx| {
            let mut input = TextInput::new("blinky", cx);
            input.set_text("1blinky", cx);
            input
        });
        let form_events = cx.subscribe(&form_name, |_, _, _: &InputEvent, cx| cx.notify());
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let toasts = cx.new(|cx| ToastManager::new(window, cx));
        GalleryView {
            input,
            submitted: None,
            picker,
            switched: true,
            flavor: 0,
            form_name,
            form_switched: true,
            focus,
            toasts,
            acted: None,
            memory: memory::MemorySample::load(),
            _subscriptions: vec![
                events,
                form_events,
                cx.observe_global::<SettingsStore>(|_, cx| cx.notify()),
                cx.observe_window_appearance(window, |_, window, cx| {
                    theme::system_changed(window.appearance(), cx);
                }),
            ],
        }
    }

    fn picker_sample(&self, cx: &App) -> Div {
        let border = cx.theme().colors().border;
        let picked = self.picker.read(cx).delegate.picked;
        v_flex()
            .gap(Spacing::Small.px())
            .child(
                div()
                    .w(px(360.))
                    .border_1()
                    .border_color(border)
                    .rounded(px(8.))
                    .overflow_hidden()
                    .child(self.picker.clone()),
            )
            .child(
                Label::new(match picked {
                    Some(chip) => format!("Picked {} ({})", chip.name, chip.rust_target),
                    None => "Arrows or hover to select, Enter or click to pick".to_string(),
                })
                .size(LabelSize::Small)
                .color(Color::Muted),
            )
    }

    fn controls(&self, cx: &Context<GalleryView>) -> Div {
        let view = cx.entity().downgrade();
        let switch = {
            let view = view.clone();
            Switch::new("gallery-switch", self.switched).on_toggle(move |on, _, cx| {
                view.update(cx, |gallery, cx| {
                    gallery.switched = on;
                    cx.notify();
                })
                .ok();
            })
        };
        let select = FLAVORS.into_iter().enumerate().fold(
            Select::new("gallery-select", FLAVORS[self.flavor]),
            |select, (index, flavor)| {
                let view = view.clone();
                select.option(flavor, index == self.flavor, move |_, cx| {
                    view.update(cx, |gallery, cx| {
                        gallery.flavor = index;
                        cx.notify();
                    })
                    .ok();
                })
            },
        );
        v_flex()
            .gap(px(10.))
            .child(
                row()
                    .child(switch)
                    .child(Switch::new("gallery-switch-off", false).on_toggle(|_, _, _| {}))
                    .child(Switch::new("gallery-switch-disabled", true).disabled(true))
                    .child(
                        Select::new("gallery-select-disabled", "Disabled")
                            .option("Disabled", true, |_, _| {})
                            .disabled(true),
                    ),
            )
            .child(
                SettingGroup::new()
                    .child(
                        SettingRow::new("Switch in a row")
                            .description(if self.switched {
                                "On. Tab focuses the switch, Space or Enter flips it."
                            } else {
                                "Off. Tab focuses the switch, Space or Enter flips it."
                            })
                            .control(Label::new(if self.switched { "on" } else { "off" }).mono()),
                    )
                    .child(
                        SettingRow::new("Select in a row")
                            .description(
                                "Click, or focus it and press Space, then use the arrow keys.",
                            )
                            .control(select),
                    ),
            )
    }

    fn input_sample(&self, cx: &App) -> Div {
        let typed = self.input.read(cx).text().clone();
        v_flex()
            .gap(Spacing::Small.px())
            .child(
                InputField::new(&self.input)
                    .icon(IconName::Search)
                    .end_slot(KeyHint::new("enter")),
            )
            .child(
                Label::new(match &self.submitted {
                    Some(text) => format!("Submitted: {text}"),
                    None if typed.is_empty() => "Nothing typed yet".to_string(),
                    None => format!("{} characters", typed.chars().count()),
                })
                .size(LabelSize::Small)
                .color(Color::Muted),
            )
    }
}

impl GalleryView {
    fn form_sample(&self, cx: &Context<GalleryView>) -> Modal {
        let view = cx.entity().downgrade();
        let name = self.form_name.read(cx).text().to_string();
        let error = espx_core::scaffold::check_name(&name)
            .err()
            .map(|error| error.to_string());
        Modal::new("Modal in place")
            .description("Modal with a body: FormField, InputField, SwitchField and a Callout.")
            .size(ModalSize::Large)
            .in_place()
            .child(
                FormField::new("Name")
                    .description("Validated as you type.")
                    .error(error.clone())
                    .child(InputField::new(&self.form_name).invalid(error.is_some())),
            )
            .child(
                FormField::new("Flavor").optional().child(
                    Select::new("gallery-form-select", "Espresso")
                        .full_width()
                        .option("Espresso", true, |_, _| {}),
                ),
            )
            .child(
                SwitchField::new("gallery-switch-field", "Switch field", self.form_switched)
                    .description("The label toggles it too.")
                    .on_toggle(move |on, _, cx| {
                        view.update(cx, |gallery, cx| {
                            gallery.form_switched = on;
                            cx.notify();
                        })
                        .ok();
                    }),
            )
            .child(
                SwitchField::new(
                    "gallery-switch-field-disabled",
                    "Disabled switch field",
                    false,
                )
                .description("Neither the switch nor the label reacts.")
                .disabled(true),
            )
            .child(
                Callout::new(Severity::Info, "Creating blinky with esp-generate")
                    .leading(
                        Icon::new(IconName::Loader)
                            .spinning()
                            .size(IconSize::Small)
                            .color(Color::Accent),
                    )
                    .detail("Checking installed versions"),
            )
            .footer_start(
                Label::new("~/code/blinky")
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
            .action(Button::new("gallery-modal-cancel", "Cancel").on_click(|_, _, _| {}))
            .action(
                Button::new("gallery-modal-confirm", "Create")
                    .style(ButtonStyle::Filled)
                    .on_click(|_, _, _| {}),
            )
    }
}

fn menu_samples() -> Div {
    row()
        .child(
            DropdownMenu::new("gallery-menu", IconName::Ellipsis)
                .entry(MenuEntry::new("Reveal in Finder", |_, _| {}).icon(IconName::FolderOpen))
                .entry(MenuEntry::new("Close project", |_, _| {}).icon(IconName::Close))
                .entry(
                    MenuEntry::new("Erase flash…", |_, _| {})
                        .icon(IconName::Trash)
                        .color(Color::Error),
                ),
        )
        .child(
            SplitButton::new(
                "gallery-split",
                Button::new("gallery-split-run", "Run")
                    .icon(IconName::Play)
                    .key_hint(KeyHint::new("cmd-r"))
                    .on_click(|_, _, _| {}),
            )
            .style(ButtonStyle::Filled)
            .entry(MenuEntry::new("Build", |_, _| {}).icon(IconName::Wrench))
            .entry(MenuEntry::new("Flash", |_, _| {}).icon(IconName::Chip))
            .entry(
                MenuEntry::new("Clean", |_, _| {})
                    .icon(IconName::Trash)
                    .disabled(true),
            ),
        )
        .child(
            ContextMenu::new(
                "gallery-context-menu",
                ButtonLike::new("gallery-context-trigger")
                    .style(ButtonStyle::Outlined)
                    .size(ButtonSize::Compact)
                    .child(Label::new("Right-click me").size(LabelSize::Small)),
            )
            .entry(MenuEntry::new("Check again", |_, _| {}).icon(IconName::Refresh))
            .entry(MenuEntry::new("Light", |_, _| {}).checked(true))
            .entry(MenuEntry::new("Dark", |_, _| {}).checked(false)),
        )
        .child(
            Label::new(
                "Click, or Tab to it and press Space; arrows, Enter and Escape in the menu.",
            )
            .size(LabelSize::Small)
            .color(Color::Muted),
        )
}

fn callouts() -> Div {
    v_flex()
        .gap(px(8.))
        .child(Callout::new(
            Severity::Info,
            "The ESP32-S3 is an Xtensa chip. It builds with Espressif's Rust fork.",
        ))
        .child(
            Callout::new(
                Severity::Warning,
                "The ESP32-S3 needs the `esp` toolchain. Install it with `espx setup --chip esp32s3`.",
            )
            .end_slot(
                Button::new("callout-action", "Install")
                    .size(ButtonSize::Compact)
                    .on_click(|_, _, _| {}),
            ),
        )
        .child(Callout::new(
            Severity::Error,
            "~/code/blinky already exists. Pick another name or location.",
        ))
}

fn swatch(name: &'static str, fill: Hsla, edge: Hsla) -> Div {
    v_flex()
        .w(px(160.))
        .gap(px(4.))
        .child(
            div()
                .h(px(36.))
                .rounded(px(7.))
                .border_1()
                .border_color(edge)
                .bg(fill),
        )
        .child(
            Label::new(name)
                .mono()
                .size(LabelSize::XSmall)
                .color(Color::Muted),
        )
}

fn row() -> Div {
    h_flex().w_full().flex_wrap().gap(px(10.))
}

fn buttons() -> Div {
    let styles = [
        ("filled", ButtonStyle::Filled),
        ("outlined", ButtonStyle::Outlined),
        ("subtle", ButtonStyle::Subtle),
        ("destructive", ButtonStyle::Destructive),
    ];
    let sizes = [
        ("large", ButtonSize::Large),
        ("default", ButtonSize::Default),
        ("compact", ButtonSize::Compact),
    ];
    v_flex()
        .gap(px(10.))
        .children(styles.map(|(style_name, style)| {
            row()
                .children(sizes.map(|(size_name, size)| {
                    Button::new(
                        SharedString::from(format!("button-{style_name}-{size_name}")),
                        format!("{style_name} {size_name}"),
                    )
                    .style(style)
                    .size(size)
                    .on_click(|_, _, _| {})
                }))
                .child(
                    Button::new(
                        SharedString::from(format!("button-{style_name}-icon")),
                        "With icon",
                    )
                    .style(style)
                    .icon(IconName::Folder)
                    .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new(
                        SharedString::from(format!("button-{style_name}-busy")),
                        "Busy",
                    )
                    .style(style)
                    .icon(IconName::Folder)
                    .busy(true)
                    .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new(
                        SharedString::from(format!("button-{style_name}-disabled")),
                        "Disabled",
                    )
                    .style(style)
                    .disabled(true)
                    .on_click(|_, _, _| {}),
                )
        }))
        .child(
            row()
                .child(IconButton::new("icon-button", IconName::Sidebar).on_click(|_, _, _| {}))
                .child(
                    IconButton::new("icon-button-selected", IconName::Sparkle)
                        .toggle_state(true)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    IconButton::new("icon-button-busy", IconName::Refresh)
                        .busy(true)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new("button-danger", "Erase flash…")
                        .color(Color::Error)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new("button-danger-busy", "Erasing…")
                        .icon(IconName::Trash)
                        .color(Color::Error)
                        .busy(true)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    ButtonLike::new("button-like")
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .child(Indicator::dot(Color::Success))
                        .child(Label::new("ButtonLike with children").size(LabelSize::XSmall))
                        .on_click(|_, _, _| {}),
                ),
        )
}

fn key_hints() -> Div {
    let keys = [
        "cmd-k",
        "cmd-shift-p",
        "cmd-o",
        "cmd-0",
        "cmd-.",
        "cmd-[",
        "ctrl-alt-delete",
        "alt-backspace",
        "shift-tab",
        "enter",
        "escape",
        "space",
        "cmd-up",
        "cmd-down",
        "cmd-left",
        "cmd-right",
        "f5",
        "cmd-k cmd-s",
    ];
    let sizes = [
        LabelSize::Large,
        LabelSize::Default,
        LabelSize::Small,
        LabelSize::XSmall,
    ];
    v_flex()
        .gap(px(10.))
        .child(row().gap(px(16.)).children(keys.map(|source| {
            h_flex()
                .gap(px(6.))
                .child(
                    Label::new(source)
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                )
                .child(KeyHint::new(source).color(Color::Default))
        })))
        .child(row().gap(px(16.)).children(sizes.map(|size| {
            h_flex()
                .gap(px(6.))
                .child(Label::new("Open folder").size(size))
                .child(KeyHint::new("cmd-shift-o").size(size))
        })))
        .child(
            row()
                .child(
                    Button::new("gallery-hint-filled", "Run")
                        .style(ButtonStyle::Filled)
                        .icon(IconName::Play)
                        .key_hint(KeyHint::new("cmd-r"))
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new("gallery-hint-outlined", "Create project")
                        .key_hint(KeyHint::new("enter"))
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Button::new("gallery-hint-compact", "Stop")
                        .size(ButtonSize::Compact)
                        .style(ButtonStyle::Subtle)
                        .key_hint(KeyHint::new("cmd-."))
                        .on_click(|_, _, _| {}),
                ),
        )
}

fn colors_section(cx: &App) -> Div {
    let theme = cx.theme();
    let edge = theme.colors().border;
    row().children(
        theme
            .tokens()
            .into_iter()
            .map(|(name, fill)| swatch(name, fill, edge)),
    )
}

fn status_samples() -> Div {
    v_flex()
        .gap(px(10.))
        .child(
            StatusStrip::new("Ready. Run builds blinky and flashes it.").leading(Indicator::idle()),
        )
        .child(
            StatusStrip::new("Building")
                .leading(
                    Icon::new(IconName::Loader)
                        .spinning()
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .detail("compiling esp-hal · 41 crates")
                .progress(Some(0.6)),
        )
        .child(
            StatusStrip::new("Running on c6-devkit")
                .tone(Some(Severity::Success))
                .leading(Indicator::dot(Color::Success))
                .detail("up 02:14"),
        )
        .child(
            StatusStrip::new("Board not attached")
                .tone(Some(Severity::Error))
                .leading(
                    Icon::new(IconName::CircleX)
                        .size(IconSize::Small)
                        .color(Color::Error),
                )
                .detail("Plug the board back in")
                .end_slot(
                    Button::new("strip-retry", "Try again")
                        .size(ButtonSize::Compact)
                        .on_click(|_, _, _| {}),
                ),
        )
        .child(
            div().w(px(420.)).child(
                StatusStrip::new("Watching c6-devkit")
                    .tone(Some(Severity::Success))
                    .leading(Indicator::dot(Color::Success))
                    .detail("sharing the port with a project run · up 01:33, the detail truncates first"),
            ),
        )
        .child(ProgressBar::new(0.35))
}

fn navigation_samples() -> Div {
    v_flex()
        .gap(px(12.))
        .child(
            TabBar::new()
                .child(
                    Tab::new("gallery-tab-output", "Output")
                        .toggle_state(true)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Tab::new("gallery-tab-problems", "Problems")
                        .count(3, true)
                        .on_click(|_, _, _| {}),
                )
                .child(
                    Tab::new("gallery-tab-details", "Details")
                        .count(2, false)
                        .on_click(|_, _, _| {}),
                ),
        )
        .child(
            row()
                .child(
                    SegmentedControl::new("gallery-segments")
                        .option("All", true, |_, _, _| {})
                        .option("Warnings", false, |_, _, _| {})
                        .option("Errors", false, |_, _, _| {}),
                )
                .child(Tag::neutral("build"))
                .child(Tag::new("boot", Severity::Success))
                .child(Tag::new("warning", Severity::Warning))
                .child(Tag::new("panic", Severity::Error).strong())
                .child(KeyHint::new("cmd-r")),
        )
}

fn overlay_samples() -> Div {
    row().items_start().child(
        Popover::new("c6-devkit")
            .leading(Indicator::dot(Color::Success))
            .description("ESP32-C6-DevKitC-1 · connected")
            .row(
                "Port",
                Label::new("/dev/cu.usbmodem101")
                    .mono()
                    .size(LabelSize::XSmall),
            )
            .footer(
                Button::new("gallery-popover-reset", "Reset")
                    .size(ButtonSize::Compact)
                    .on_click(|_, _, _| {}),
            ),
    )
}

fn toast_samples() -> Div {
    let close = |_: &mut Window, _: &mut App| {};
    v_flex()
        .w(TOAST_WIDTH)
        .gap(Spacing::Large.px())
        .child(
            Toast::new("c6-devkit plugged in")
                .id("toast-info")
                .icon(IconName::Usb)
                .action(ToastAction::new("Open board", OpenBoard))
                .action(ToastAction::new("Open monitor", OpenMonitor))
                .on_close(close),
        )
        .child(
            Toast::new("Flash erased on c6-devkit")
                .id("toast-success")
                .severity(Severity::Success)
                .on_close(close),
        )
        .child(
            Toast::new("Running blinky needs you: put c6-devkit in download mode")
                .id("toast-warning")
                .severity(Severity::Warning)
                .description("Hold BOOT, tap RESET, then let go of BOOT.")
                .action(ToastAction::new("Show board", OpenBoard))
                .action(ToastAction::new("Run again", Retry))
                .on_close(close),
        )
        .child(
            Toast::new("Could not reset c6-devkit")
                .id("toast-error")
                .severity(Severity::Error)
                .description("The board is not on the USB bus. Plug it in, then try again.")
                .action(ToastAction::new("Retry", Retry))
                .on_close(close),
        )
        .child(
            Toast::new("Erasing c6-devkit…")
                .id("toast-loading")
                .loading()
                .on_close(close),
        )
        .child(Toast::new("Title only, without a close button").id("toast-bare"))
}

fn list_sample() -> List {
    List::new()
        .child(ListItem::new("item-plain", "Plain item"))
        .child(
            ListItem::new("item-described", "With description")
                .description("A muted second line.")
                .end_slot(
                    Icon::new(IconName::CircleCheck)
                        .size(IconSize::Small)
                        .color(Color::Success),
                ),
        )
        .child(
            ListItem::new("item-error", "Error description")
                .description("Run `espx setup`.")
                .description_color(Color::Error)
                .title_suffix(
                    Label::new("connected")
                        .size(LabelSize::Small)
                        .color(Color::Success),
                ),
        )
        .child(
            ListItem::new("item-action", "Fixed action column")
                .description("end_width keeps every row's action in one column.")
                .below(
                    Disclosure::new("gallery-disclosure", "Disclosure, click to open")
                        .child(Label::new("claude mcp add -s user espx -- espx mcp").mono()),
                )
                .end_slot(Button::new("item-action-button", "Connect"))
                .end_width(px(ListItem::ACTION_COLUMN)),
        )
        .child(
            ListItem::new("item-below", "Clickable, with content below")
                .below(CopyField::new(
                    "gallery-copy",
                    "espx mcp install --client claude-code",
                ))
                .on_click(|_, _, _| {}),
        )
}

fn checklist_sample() -> Checklist {
    Checklist::new("Get started")
        .description("Done steps collapse; the first unfinished one is current.")
        .end_slot(
            Button::new("checklist-hide", "Hide")
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(|_, _, _| {}),
        )
        .item(ChecklistItem::new("Done", StepState::Done).description("A muted, truncated line."))
        .item(
            ChecklistItem::new("Current", StepState::Todo)
                .description("Highlighted, with an accent marker and its actions below.")
                .action(
                    Button::new("checklist-primary", "Primary")
                        .style(ButtonStyle::Filled)
                        .on_click(|_, _, _| {}),
                )
                .action(Button::new("checklist-secondary", "Secondary").on_click(|_, _, _| {})),
        )
        .item(ChecklistItem::new("Busy", StepState::Busy).description("Running in the background."))
        .item(
            ChecklistItem::new("Waiting", StepState::Waiting)
                .description("Waits on something outside the app, such as a board."),
        )
        .item(ChecklistItem::new("Todo", StepState::Todo).description("Not started."))
}

fn banners() -> Div {
    v_flex()
        .child(Banner::new(
            Severity::Info,
            "Info: a hint about the bar at the bottom.",
        ))
        .child(Banner::new(
            Severity::Success,
            "Success: the toolchain is ready.",
        ))
        .child(Banner::new(
            Severity::Warning,
            "Warning: boards.toml has an unknown key.",
        ))
        .child(
            Banner::new(
                Severity::Error,
                "Error: could not open /tmp: not a project.",
            )
            .end_slot(
                Button::new("banner-action", "Dismiss")
                    .style(ButtonStyle::Subtle)
                    .size(ButtonSize::Compact)
                    .on_click(|_, _, _| {}),
            ),
        )
}

fn typography() -> Div {
    v_flex()
        .gap(px(8.))
        .child(Headline::new("Headline large"))
        .child(Headline::new("Headline medium").size(HeadlineSize::Medium))
        .child(
            Headline::new("Headline small, accent")
                .size(HeadlineSize::Small)
                .color(Color::Accent),
        )
        .child(Label::new("Label large").size(LabelSize::Large))
        .child(Label::new("Label default"))
        .child(
            Label::new("Label small, muted")
                .size(LabelSize::Small)
                .color(Color::Muted),
        )
        .child(
            Label::new("Label extra small, placeholder")
                .size(LabelSize::XSmall)
                .color(Color::Placeholder),
        )
        .child(Label::new("Label disabled").color(Color::Disabled))
        .child(HighlightedLabel::new(
            "HighlightedLabel: Toggle dark mode",
            vec![18, 19, 20, 25, 30],
        ))
        .child(
            HighlightedLabel::new("/dev/cu.usbmodem101 · mono, muted", vec![8, 9, 10, 11])
                .mono()
                .size(LabelSize::Small)
                .color(Color::Muted),
        )
        .child(
            Label::new("/dev/cu.usbmodem101 · mono")
                .mono()
                .size(LabelSize::Small),
        )
        .child(
            Label::new("Label greedy: wraps each line as late as it can, so a long description can end with one word left alone.")
                .size(LabelSize::Small)
                .color(Color::Muted)
                .measure(Label::MEASURE),
        )
        .child(
            Label::new("Label description: balanced lines of at most Label::MEASURE characters, like CSS text-wrap balance.")
                .size(LabelSize::Small)
                .color(Color::Muted)
                .description(),
        )
        .child(
            Section::new("Section")
                .first()
                .description("A heading and its balanced description on the left, the action in its own column on the right, so the text wraps before it reaches the button.")
                .end_slot(
                    Button::new("section-action", "Install")
                        .size(ButtonSize::Compact)
                        .on_click(|_, _, _| {}),
                ),
        )
        .child(
            row()
                .child(Label::new("success").color(Color::Success))
                .child(Label::new("warning").color(Color::Warning))
                .child(Label::new("error").color(Color::Error))
                .child(Label::new("accent").color(Color::Accent)),
        )
}

actions!(gallery, [Quit, ToggleTheme, OpenBoard, OpenMonitor, Retry]);

impl GalleryView {
    fn add_toast(&self, id: &'static str, label: &'static str, toast: fn() -> Toast) -> Button {
        let toasts = self.toasts.clone();
        Button::new(id, label).on_click(move |_, _, cx| {
            toasts.update(cx, |toasts, cx| toasts.add(toast(), cx));
        })
    }

    fn promise_toast(&self, id: &'static str, label: &'static str, fails: bool) -> Button {
        let toasts = self.toasts.clone();
        Button::new(id, label).on_click(move |_, _, cx| {
            let timer = cx.background_executor().timer(Duration::from_secs(2));
            toasts.update(cx, |toasts, cx| {
                toasts.promise(
                    Toast::new("Erasing c6-devkit…"),
                    timer,
                    move |()| {
                        if fails {
                            Toast::new("Could not erase c6-devkit")
                                .severity(Severity::Error)
                                .description("espflash lost the board halfway through.")
                                .action(ToastAction::new("Retry", Retry))
                        } else {
                            Toast::new("Flash erased on c6-devkit").severity(Severity::Success)
                        }
                    },
                    cx,
                );
            });
        })
    }

    fn toast_demo(&self) -> Div {
        v_flex()
            .gap(Spacing::Small.px())
            .child(
                row()
                    .child(self.add_toast("demo-info", "Info", || {
                        Toast::new("c6-devkit unplugged").icon(IconName::Usb)
                    }))
                    .child(self.add_toast("demo-success", "Success", || {
                        Toast::new("c6-devkit was reset")
                            .severity(Severity::Success)
                            .description("It boots the firmware it already had.")
                    }))
                    .child(self.add_toast("demo-actions", "Timed, with actions", || {
                        Toast::new("c6-devkit plugged in")
                            .icon(IconName::Usb)
                            .action(ToastAction::new("Open board", OpenBoard))
                            .action(ToastAction::new("Open monitor", OpenMonitor))
                            .expiry(Expiry::Timed)
                    }))
                    .child(self.add_toast("demo-error", "Error", || {
                        Toast::new("Could not reset c6-devkit")
                            .severity(Severity::Error)
                            .description("The board is not on the USB bus.")
                            .action(ToastAction::new("Retry", Retry))
                    }))
                    .child(self.promise_toast("demo-promise", "Loading, then done", false))
                    .child(self.promise_toast("demo-promise-fail", "Loading, then failed", true)),
            )
            .child(
                Label::new(match &self.acted {
                    Some(acted) => format!("Last toast action: {acted}"),
                    None => "No toast action run yet".to_string(),
                })
                .size(LabelSize::Small)
                .color(Color::Muted),
            )
    }

    fn acted(&mut self, action: &'static str, cx: &mut Context<GalleryView>) {
        self.acted = Some(action.into());
        cx.notify();
    }
}

fn theme_bar(cx: &App) -> Div {
    let shown = cx.theme().clone();
    let colors = shown.colors();
    let mode = cx.settings().appearance.theme;
    let themes = theme::themes(shown.appearance, cx).into_iter().fold(
        SegmentedControl::new("gallery-themes").size(ButtonSize::Compact),
        |control, choice| {
            let selected = choice.name == shown.name;
            control.option(choice.name.clone(), selected, move |_, _, cx| {
                theme::choose(&choice, cx);
            })
        },
    );
    let modes = [
        ("Light", ThemeMode::Light),
        ("Dark", ThemeMode::Dark),
        ("Follow system", ThemeMode::System),
    ]
    .into_iter()
    .fold(
        SegmentedControl::new("gallery-mode").size(ButtonSize::Compact),
        |control, (label, choice)| {
            control.option(label, choice == mode, move |_, _, cx| {
                settings::update(cx, |settings| settings.appearance.theme = choice);
            })
        },
    );
    h_flex()
        .h(px(40.))
        .flex_none()
        .pl(px(80.))
        .pr(Spacing::Large.px())
        .gap(Spacing::Large.px())
        .border_b_1()
        .border_color(colors.border)
        .window_control_area(WindowControlArea::Drag)
        .child(div().flex_1())
        .child(themes)
        .child(modes)
}

fn open(cx: &mut App) -> gpui::Result<()> {
    let bounds = Bounds::centered(None, size(px(860.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("espx component gallery".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(14.))),
        }),
        window_min_size: Some(size(px(480.), px(400.))),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| GalleryView::new(window, cx))
    })?;
    Ok(())
}

impl Render for GalleryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<GalleryView>) -> impl IntoElement {
        window.set_rem_size(cx.settings().appearance.ui_font_size.rem_size());
        let colors = cx.theme().colors();
        v_flex()
            .track_focus(&self.focus)
            .on_action(cx.listener(|gallery, _: &FocusToasts, window, cx| {
                gallery
                    .toasts
                    .update(cx, |toasts, cx| toasts.toggle_focus(window, cx));
            }))
            .on_action(cx.listener(|gallery, _: &OpenBoard, _, cx| gallery.acted("Open board", cx)))
            .on_action(cx.listener(|gallery, _: &OpenMonitor, _, cx| {
                gallery.acted("Open monitor", cx);
            }))
            .on_action(cx.listener(|gallery, _: &Retry, _, cx| gallery.acted("Retry", cx)))
            .relative()
            .size_full()
            .bg(colors.surface)
            .font_family(UI_FONT)
            .text_color(colors.text)
            .child(theme_bar(cx))
            .child(
                div()
                    .id("gallery")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.content(cx)),
            )
            .child(
                div()
                    .absolute()
                    .right(Spacing::Large.px())
                    .bottom(Spacing::Large.px())
                    .child(self.toasts.clone()),
            )
    }
}

impl GalleryView {
    fn content(&self, cx: &Context<GalleryView>) -> Page {
        Page::new()
            .child(Headline::new("Component gallery"))
            .child(div().mt(px(4.)).child(
                Label::new("Every design-system component in the theme chosen above. Cmd-Shift-D switches between its light and dark versions.")
                    .color(Color::Muted),
            ))
            .child(Section::new("Title bar").description("TitleBar and WindowControls, for windows whose title bar the app draws (Windows)."))
            .child(TitleBar::new().title("espx"))
            .child(Section::new("Colors"))
            .child(colors_section(cx))
            .child(Section::new("Text input").description("TextInput inside an InputField: IME, selection, word movement, clipboard."))
            .child(self.input_sample(cx))
            .child(Section::new("Picker").description("Picker with a PickerDelegate: fuzzy matches, highlighted labels, arrows, Enter, hover and click."))
            .child(self.picker_sample(cx))
            .child(Section::new("Controls").description("Switch, Select and SettingRow inside a SettingGroup, as the settings window uses them."))
            .child(self.controls(cx))
            .child(Section::new("Typography"))
            .child(typography())
            .child(Section::new("Buttons").description("Styles, sizes, an icon, busy (a spinner in place of the icon, not clickable) and disabled."))
            .child(buttons())
            .child(Section::new("Key hints").description("KeyHint: modifiers and special keys as icons, other keys in the UI font, read from a keystroke or the keymap."))
            .child(key_hints())
            .child(Section::new("Icons"))
            .child(row().gap(px(16.)).children(IconName::ALL.map(|name| {
                h_flex()
                    .gap(px(6.))
                    .child(Icon::new(name).size(IconSize::Large))
                    .child(Icon::new(name).size(IconSize::Medium).color(Color::Muted))
                    .child(Icon::new(name).size(IconSize::Small).color(Color::Accent))
                    .child(Icon::new(name).size(IconSize::XSmall).color(Color::Placeholder))
            })))
            .children(indicator_samples())
            .children(chart_sample(cx))
            .children(memory::section(&self.memory, &cx.entity()))
            .child(Section::new("Checklist").description("Checklist and ChecklistItem: numbered steps with a progress bar."))
            .child(checklist_sample())
            .child(Section::new("Banners"))
            .child(banners())
            .child(Section::new("Callouts").description("Callout: a bordered note without outer margins, for dialogs and panels."))
            .child(callouts())
            .child(Section::new("Forms and dialogs").description("Modal in place with a body of form fields; in the app it sits on a scrim."))
            .child(self.form_sample(cx))
            .child(Section::new("Menus").description("DropdownMenu: an IconButton that opens a menu of entries. ContextMenu: any element whose entries open at the pointer on a right click. SplitButton: a primary button with a chevron that opens the other actions; an entry can be disabled."))
            .child(menu_samples())
            .child(Section::new("List").description("List, ListItem, slots, descriptions, a fixed action column and a Disclosure."))
            .child(list_sample())
            .child(Section::new("Details"))
            .child(
                Details::new()
                    .row("Chip", "esp32c6")
                    .row("Port", "/dev/cu.usbmodem101")
                    .row("Board id", "40:4C:CA:5F:A2:10")
                    .text("Held by", "nobody, the board is free"),
            )
            .child(Section::new("Cards"))
            .child(
                row()
                    .child(
                        div().w(px(196.)).child(
                            Card::new("card")
                                .on_click(|_, _, _| {})
                                .child(Label::new("blinky").weight(FontWeight::MEDIUM))
                                .child(Label::new("~/code/blinky").mono().size(LabelSize::XSmall).color(Color::Placeholder)),
                        ),
                    )
                    .child(
                        div().w(px(196.)).child(
                            Card::new("card-dashed")
                                .dashed()
                                .on_click(|_, _, _| {})
                                .child(Icon::new(IconName::Plus).color(Color::Placeholder))
                                .child(Label::new("Dashed card").color(Color::Placeholder)),
                        ),
                    ),
            )
            .child(Section::new("Status and progress"))
            .child(status_samples())
            .child(Section::new("Navigation"))
            .child(navigation_samples())
            .child(Section::new("Overlays").description("Popover, shown in place."))
            .child(overlay_samples())
            .child(Section::new("Toasts").description("Toast: a title, an optional description, actions that dispatch an Action, and a close button; info, success, warning, error and loading. Shown in place here."))
            .child(toast_samples())
            .child(Section::new("Toast stack").description("ToastManager: add, update and promise. The stack in the corner pauses while the pointer is over it or a toast has focus, piles up past three and expands on hover. F6 moves focus into it, Escape closes the focused toast, Tab reaches its buttons."))
            .child(self.toast_demo())
            .child(Section::new("Empty state"))
            .child(EmptyState::new(
                IconName::Usb,
                "No board plugged in",
                "Connect an ESP32 dev board with a USB cable.",
            ))
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            settings::init(cx);
            theme::init(cx.window_appearance(), cx);
            ui::bind_input_keys(cx);
            ui::bind_picker_keys(cx);
            ui::bind_menu_keys(cx);
            ui::bind_toast_keys(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(|_: &ToggleTheme, cx| theme::toggle(cx));
            cx.bind_keys([
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("cmd-shift-d", ToggleTheme, None),
            ]);
            cx.set_menus(vec![
                Menu {
                    name: "espx gallery".into(),
                    disabled: false,
                    items: vec![MenuItem::action("Quit", Quit)],
                },
                Menu {
                    name: "View".into(),
                    disabled: false,
                    items: vec![MenuItem::action("Toggle Dark Mode", ToggleTheme)],
                },
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            if let Err(error) = open(cx) {
                writeln!(
                    std::io::stderr(),
                    "error: could not open the gallery window: {error}"
                )
                .ok();
                cx.quit();
            }
            cx.activate(true);
        });
}

fn chart_sample(cx: &App) -> Vec<AnyElement> {
    let series = cx.theme().colors().series;
    let wave = |phase: f64, scale: f64| {
        (0..240)
            .map(|step| {
                let x = f64::from(step) / 8.;
                (x, scale * ((x + phase) * 0.6).sin())
            })
            .collect::<Vec<_>>()
    };
    let lines = series.iter().enumerate().map(|(index, color)| {
        let offset = f64::from(u32::try_from(index).unwrap_or(0));
        ui::ChartLine {
            name: format!("series_{}", index + 1).into(),
            color: *color,
            points: wave(offset * 1.3, 1. + offset * 0.4),
        }
    });
    vec![
        Section::new("Chart")
            .description("Chart: lines over time with round ticks, marks for boots, and a readout of every line under the pointer. The six series colours are theme tokens.")
            .into_any_element(),
        div()
            .h(px(220.))
            .child(
                ui::Chart::new("chart-sample", 0., 30.)
                    .lines(lines)
                    .marks([12.5]),
            )
            .into_any_element(),
    ]
}

fn indicator_samples() -> Vec<AnyElement> {
    vec![
        Section::new("Indicators")
            .description("Indicator: a status dot; pulsing for something still going on, such as a recording.")
            .into_any_element(),
        row()
            .child(Indicator::dot(Color::Success))
            .child(Indicator::dot(Color::Warning))
            .child(Indicator::dot(Color::Error))
            .child(Indicator::idle())
            .child(Indicator::dot(Color::Error).pulsing())
            .into_any_element(),
        Section::new("Recording badge")
            .description("RecordingBadge: what is being recorded, with its time and size, and a stop button that can be busy.")
            .into_any_element(),
        Section::new("Timeline")
            .description("Timeline: a scrubber. Click or drag the track to seek (the time under the pointer shows while hovering), the handle is the position, and the marks have tooltips and clicks.")
            .into_any_element(),
        Timeline::new("timeline-sample")
            .marks([
                Mark::new(0., "00:00 · Boot, reset over USB"),
                Mark::new(0.32, "00:41 · Panic: index out of bounds").tone(Some(Severity::Error)),
                Mark::new(0.34, "00:43 · Boot, reset after a panic").tone(Some(Severity::Warning)),
                Mark::new(0.8, "01:47 · Unplugged"),
            ])
            .playhead(Some(0.55))
            .duration(134_000)
            .on_mark(|_, _, _| {})
            .on_seek(|_, _, _| {})
            .into_any_element(),
        row()
            .child(RecordingBadge::new("badge-plain", "REC 00:12"))
            .child(
                RecordingBadge::new("badge-stop", "REC 03:41")
                    .detail("48 KB")
                    .on_stop(|_, _, _| {}),
            )
            .child(
                RecordingBadge::new("badge-stopping", "REC 12:05")
                    .detail("1.2 MB")
                    .stopping(true)
                    .on_stop(|_, _, _| {}),
            )
            .into_any_element(),
    ]
}
