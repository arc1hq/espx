mod button;
mod chart;
mod checklist;
mod form;
mod hex;
mod icon;
mod input;
mod label;
mod layout;
mod list;
mod menu;
mod overlay;
mod picker;
mod pins;
mod select;
mod titlebar;
mod toast;
mod toggle;
mod usage;
mod watch;

pub use button::{
    Button, ButtonLike, ButtonSize, ButtonStyle, CopyField, IconButton, SegmentedControl,
};
pub use chart::{decimate, extent, ticks, value_text, AxisLabel, Chart, ChartLine};
pub use checklist::{Checklist, ChecklistItem, StepState};
pub use form::FormField;
pub use hex::{ascii, decode, HexMark, HexView};
pub use icon::{Assets, Icon, IconName, IconSize, Indicator};
pub use input::{bind_keys as bind_input_keys, InputEvent, InputField, TextInput};
pub use label::{
    Headline, HeadlineSize, HighlightedLabel, KeyHint, Label, LabelSize, RecordingBadge, Tag,
};
pub use layout::{
    clock_of, part_of, Banner, Callout, Card, EmptyState, Mark, Page, ProgressBar, Section,
    StatusStrip, Tab, TabBar, Timeline,
};
pub use list::{Details, Disclosure, List, ListItem, SettingGroup, SettingRow};
pub use menu::{bind_keys as bind_menu_keys, ContextMenu, DropdownMenu, MenuEntry, SplitButton};
pub use overlay::{Modal, ModalSize, Popover, Tooltip};
pub use picker::{bind_keys as bind_picker_keys, Picker, PickerDelegate};
pub use pins::{Direction, PinGrid, PinHeader, PinKind, PinView};
pub use select::Select;
pub use titlebar::{
    bind_keys as bind_menu_bar_keys, drag_area, MenuBar, OpenMenu, TitleBar, WindowControls,
    DRAWN as DRAWN_TITLE_BAR,
};
pub use toast::{
    bind_keys as bind_toast_keys, CloseToast, Expiry, FocusToasts, Toast, ToastAction, ToastId,
    ToastManager, TOAST_WIDTH,
};
pub use toggle::{Switch, SwitchField};
pub use usage::{
    bytes_text, percent_text, squarify, SizeRow, Tone, Treemap, TreemapItem, UsageBar, UsageSegment,
};
pub use watch::WatchRow;

#[macro_export]
macro_rules! primary {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}

pub const REVEAL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in Explorer"
} else {
    "Show in file manager"
};

use crate::theme::ActiveTheme;
use gpui::{div, px, rems, App, ClickEvent, Div, Hsla, Pixels, Rems, Styled, Window};

pub mod prelude {
    pub use super::{
        h_flex, v_flex, Clickable, Color, Disableable, Severity, Spacing, StyledExt, Toggleable,
    };
    pub use crate::settings::ActiveSettings;
    pub use crate::theme::ActiveTheme;
    pub use gpui::prelude::*;
    pub use gpui::{
        div, px, AnyElement, App, ClickEvent, Context, Div, ElementId, FontWeight, IntoElement,
        ParentElement, RenderOnce, SharedString, Styled, Window,
    };
}

pub type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub fn rems_from_px(pixels: f32) -> Rems {
    rems(pixels / 16.)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spacing {
    XXSmall,
    XSmall,
    Small,
    Medium,
    Large,
    XLarge,
    XXLarge,
    Huge,
}

impl Spacing {
    pub fn px(self) -> Pixels {
        px(match self {
            Spacing::XXSmall => 2.,
            Spacing::XSmall => 4.,
            Spacing::Small => 6.,
            Spacing::Medium => 8.,
            Spacing::Large => 12.,
            Spacing::XLarge => 16.,
            Spacing::XXLarge => 24.,
            Spacing::Huge => 32.,
        })
    }
}

pub trait Clickable {
    #[must_use]
    fn on_click(self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self;
}

pub trait Disableable {
    #[must_use]
    fn disabled(self, disabled: bool) -> Self;
}

pub trait Toggleable {
    #[must_use]
    fn toggle_state(self, selected: bool) -> Self;
}

pub trait StyledExt: Styled + Sized {
    #[must_use]
    fn h_flex(self) -> Self {
        self.flex().flex_row().items_center()
    }

    #[must_use]
    fn v_flex(self) -> Self {
        self.flex().flex_col()
    }
}

impl<E: Styled> StyledExt for E {}

pub fn h_flex() -> Div {
    div().h_flex()
}

pub fn v_flex() -> Div {
    div().v_flex()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Color {
    #[default]
    Default,
    Muted,
    Placeholder,
    Disabled,
    Accent,
    Inverse,
    Success,
    Warning,
    Error,
    Chrome,
    ChromeMuted,
    ChromePlaceholder,
    Custom(Hsla),
}

impl Color {
    pub fn color(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        let colors = theme.colors();
        let status = theme.status();
        match self {
            Color::Default => colors.text,
            Color::Muted => colors.text_muted,
            Color::Placeholder => colors.text_placeholder,
            Color::Disabled => colors.text_disabled,
            Color::Accent => colors.text_accent,
            Color::Inverse => colors.text_inverse,
            Color::Success => status.success,
            Color::Warning => status.warning,
            Color::Error => status.error,
            Color::Chrome => colors.chrome_text,
            Color::ChromeMuted => colors.chrome_text_muted,
            Color::ChromePlaceholder => colors.chrome_text_placeholder,
            Color::Custom(color) => color,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Success,
    Warning,
    Error,
}

impl Severity {
    pub fn color(self) -> Color {
        match self {
            Severity::Info => Color::Accent,
            Severity::Success => Color::Success,
            Severity::Warning => Color::Warning,
            Severity::Error => Color::Error,
        }
    }

    pub fn background(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            Severity::Info => theme.colors().accent_background,
            Severity::Success => theme.status().success_background,
            Severity::Warning => theme.status().warning_background,
            Severity::Error => theme.status().error_background,
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Severity::Info => IconName::LightBulb,
            Severity::Success => IconName::CircleCheck,
            Severity::Warning => IconName::Warning,
            Severity::Error => IconName::CircleX,
        }
    }
}
