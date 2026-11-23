use super::{prelude::*, rems_from_px};
use gpui::{percentage, svg, Animation, AnimationExt, AssetSource, Rems, Result, Transformation};
use std::borrow::Cow;
use std::time::Duration;

const CHIP: &str = r#"<rect x="4" y="4" width="8" height="8" rx="1.5"/><path d="M6 1.5V4M10 1.5V4M6 12v2.5M10 12v2.5M1.5 6H4M1.5 10H4M12 6h2.5M12 10h2.5"/>"#;
const WRENCH: &str = r#"<path d="M10.2 2.1a3.25 3.25 0 0 0-3.9 4.3L2.4 10.3a1.2 1.2 0 0 0 0 1.7l1.6 1.6a1.2 1.2 0 0 0 1.7 0l3.9-3.9a3.25 3.25 0 0 0 4.3-3.9l-2 2-1.9-.4-.4-1.9z"/>"#;
const COMMAND: &str = r#"<path d="M5.75 5.75h4.5v4.5h-4.5z"/><path d="M5.75 5.75V4A1.75 1.75 0 1 0 4 5.75h1.75M10.25 5.75V4A1.75 1.75 0 1 1 12 5.75h-1.75M5.75 10.25V12A1.75 1.75 0 1 1 4 10.25h1.75M10.25 10.25V12A1.75 1.75 0 1 0 12 10.25h-1.75"/>"#;
const WINDOW_RESTORE: &str =
    r#"<rect x="3" y="5.5" width="7.5" height="7.5"/><path d="M5.5 5.5V3H13v7.5h-2.5"/>"#;
const ESCAPE: &str = r#"<path d="M8.75 3.4a4.9 4.9 0 1 1-5.35 5.35"/><path d="M7.5 7.5 2.75 2.75M2.75 6.25v-3.5h3.5"/>"#;
const MEMORY: &str = r#"<rect x="1.5" y="4" width="13" height="6.5" rx="1"/><path d="M4.5 6.5v1.5M7 6.5v1.5M9.5 6.5v1.5M12 6.5v1.5M3 10.5V13M5.5 10.5V12M8 10.5V13M10.5 10.5V12M13 10.5V13"/>"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconName {
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowUpRight,
    Backspace,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Chip,
    CircleCheck,
    CircleX,
    Close,
    Command,
    Control,
    Delete,
    Ellipsis,
    Escape,
    Folder,
    FolderOpen,
    Home,
    Keyboard,
    LightBulb,
    Loader,
    Memory,
    Moon,
    Option,
    Pause,
    Pencil,
    Play,
    Plus,
    Record,
    Refresh,
    Return,
    Search,
    Settings,
    Shift,
    Sidebar,
    Space,
    Sparkle,
    Stop,
    Sun,
    Tab,
    Terminal,
    Trash,
    Usb,
    Warning,
    WindowMaximize,
    WindowMinimize,
    WindowRestore,
    Wrench,
}

impl IconName {
    pub const ALL: [IconName; 52] = [
        IconName::ArrowDown,
        IconName::ArrowLeft,
        IconName::ArrowRight,
        IconName::ArrowUp,
        IconName::ArrowUpRight,
        IconName::Backspace,
        IconName::Check,
        IconName::ChevronDown,
        IconName::ChevronLeft,
        IconName::ChevronRight,
        IconName::Chip,
        IconName::CircleCheck,
        IconName::CircleX,
        IconName::Close,
        IconName::Command,
        IconName::Control,
        IconName::Delete,
        IconName::Ellipsis,
        IconName::Escape,
        IconName::Folder,
        IconName::FolderOpen,
        IconName::Home,
        IconName::Keyboard,
        IconName::LightBulb,
        IconName::Loader,
        IconName::Memory,
        IconName::Moon,
        IconName::Option,
        IconName::Pause,
        IconName::Pencil,
        IconName::Play,
        IconName::Plus,
        IconName::Record,
        IconName::Refresh,
        IconName::Return,
        IconName::Search,
        IconName::Settings,
        IconName::Shift,
        IconName::Sidebar,
        IconName::Space,
        IconName::Sparkle,
        IconName::Stop,
        IconName::Sun,
        IconName::Tab,
        IconName::Terminal,
        IconName::Trash,
        IconName::Usb,
        IconName::Warning,
        IconName::WindowMaximize,
        IconName::WindowMinimize,
        IconName::WindowRestore,
        IconName::Wrench,
    ];

    pub fn path(self) -> &'static str {
        match self {
            IconName::ArrowDown => "icons/arrow_down.svg",
            IconName::ArrowUpRight => "icons/arrow_up_right.svg",
            IconName::Check => "icons/check.svg",
            IconName::ChevronDown => "icons/chevron_down.svg",
            IconName::ChevronLeft => "icons/chevron_left.svg",
            IconName::ChevronRight => "icons/chevron_right.svg",
            IconName::Chip => "icons/chip.svg",
            IconName::CircleCheck => "icons/circle_check.svg",
            IconName::CircleX => "icons/circle_x.svg",
            IconName::Close => "icons/close.svg",
            IconName::Ellipsis => "icons/ellipsis.svg",
            IconName::Folder => "icons/folder.svg",
            IconName::FolderOpen => "icons/folder_open.svg",
            IconName::Home => "icons/home.svg",
            IconName::Keyboard => "icons/keyboard.svg",
            IconName::LightBulb => "icons/light_bulb.svg",
            IconName::Loader => "icons/loader.svg",
            IconName::Memory => "icons/memory.svg",
            IconName::Moon => "icons/moon.svg",
            IconName::Pause => "icons/pause.svg",
            IconName::Pencil => "icons/pencil.svg",
            IconName::Play => "icons/play.svg",
            IconName::Plus => "icons/plus.svg",
            IconName::Record => "icons/record.svg",
            IconName::Refresh => "icons/refresh.svg",
            IconName::Search => "icons/search.svg",
            IconName::Settings => "icons/settings.svg",
            IconName::Sidebar => "icons/sidebar.svg",
            IconName::Sparkle => "icons/sparkle.svg",
            IconName::Stop => "icons/stop.svg",
            IconName::Sun => "icons/sun.svg",
            IconName::Terminal => "icons/terminal.svg",
            IconName::Trash => "icons/trash.svg",
            IconName::Usb => "icons/usb.svg",
            IconName::Warning => "icons/warning.svg",
            IconName::WindowMaximize => "icons/window_maximize.svg",
            IconName::WindowMinimize => "icons/window_minimize.svg",
            IconName::WindowRestore => "icons/window_restore.svg",
            IconName::Wrench => "icons/wrench.svg",
            IconName::ArrowLeft => "icons/arrow_left.svg",
            IconName::ArrowRight => "icons/arrow_right.svg",
            IconName::ArrowUp => "icons/arrow_up.svg",
            IconName::Backspace => "icons/backspace.svg",
            IconName::Command => "icons/command.svg",
            IconName::Control => "icons/control.svg",
            IconName::Delete => "icons/delete.svg",
            IconName::Escape => "icons/escape.svg",
            IconName::Option => "icons/option.svg",
            IconName::Return => "icons/return.svg",
            IconName::Shift => "icons/shift.svg",
            IconName::Space => "icons/space.svg",
            IconName::Tab => "icons/tab.svg",
        }
    }

    fn shape(self) -> &'static str {
        match self {
            IconName::ArrowDown => r#"<path d="M8 2.75v10.5M3.75 9 8 13.25 12.25 9"/>"#,
            IconName::ArrowUpRight => r#"<path d="M5 11 11 5M6 5h5v5"/>"#,
            IconName::Check => r#"<path d="M3.5 8.5 6.6 11.4 12.5 5.2"/>"#,
            IconName::ChevronDown => r#"<path d="M4.5 6.25 8 9.75l3.5-3.5"/>"#,
            IconName::ChevronLeft => r#"<path d="M9.75 4.5 6.25 8l3.5 3.5"/>"#,
            IconName::ChevronRight => r#"<path d="M6.25 4.5 9.75 8l-3.5 3.5"/>"#,
            IconName::Chip => CHIP,
            IconName::CircleCheck => {
                r#"<circle cx="8" cy="8" r="5.75"/><path d="M5.6 8.2 7.2 9.8 10.4 6.4"/>"#
            }
            IconName::CircleX => {
                r#"<circle cx="8" cy="8" r="5.75"/><path d="M6 6l4 4M10 6l-4 4"/>"#
            }
            IconName::Close => r#"<path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/>"#,
            IconName::Ellipsis => {
                r#"<path d="M3.75 8h.01M8 8h.01M12.25 8h.01" stroke-width="2.2"/>"#
            }
            IconName::FolderOpen => {
                r#"<path d="M1.75 12.25V4.25a1 1 0 0 1 1-1h3.5l1.5 1.5h4.5a1 1 0 0 1 1 1v1.5"/><path d="M1.75 12.25 3.6 7.6a1 1 0 0 1 .93-.6h9.22a.5.5 0 0 1 .47.68l-1.6 4.1a.75.75 0 0 1-.7.47z"/>"#
            }
            IconName::Folder => {
                r#"<path d="M1.75 4.25a1 1 0 0 1 1-1h3.5l1.5 1.5h5.5a1 1 0 0 1 1 1v6.5a1 1 0 0 1-1 1h-10.5a1 1 0 0 1-1-1z"/>"#
            }
            IconName::Home => {
                r#"<path d="M2.5 7 8 2.5 13.5 7v6a.5.5 0 0 1-.5.5H9.5v-4h-3v4H3a.5.5 0 0 1-.5-.5z"/>"#
            }
            IconName::LightBulb => {
                r#"<path d="M6 12.5h4M6.5 14.5h3M5 9.5a4 4 0 1 1 6 0c-.6.6-1 1.2-1 2H6c0-.8-.4-1.4-1-2z"/>"#
            }
            IconName::Moon => {
                r#"<path d="M13.2 9.6A5.5 5.5 0 0 1 6.4 2.8a5.5 5.5 0 1 0 6.8 6.8z"/>"#
            }
            IconName::Pause => r#"<path d="M5.75 3.75v8.5M10.25 3.75v8.5" stroke-width="2"/>"#,
            IconName::Pencil => {
                r#"<path d="M10.75 2.75 13.25 5.25 5.5 13H3v-2.5z"/><path d="M9.25 4.25l2.5 2.5"/>"#
            }
            IconName::Plus => r#"<path d="M8 3v10M3 8h10"/>"#,
            IconName::Sidebar => {
                r#"<rect x="2" y="2.5" width="12" height="11" rx="1.5"/><path d="M6 2.5v11"/>"#
            }
            IconName::Sparkle => {
                r#"<path d="M8 1.75 9.4 6.6 14.25 8 9.4 9.4 8 14.25 6.6 9.4 1.75 8 6.6 6.6z"/>"#
            }
            IconName::Sun => {
                r#"<circle cx="8" cy="8" r="2.75"/><path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.06 1.06M11.54 11.54l1.06 1.06M3.4 12.6l1.06-1.06M11.54 4.46l1.06-1.06"/>"#
            }
            IconName::Usb => {
                r#"<path d="M8 1.5v10M8 1.5 6.5 3.5M8 1.5l1.5 2M4.5 6v2L8 10M11.5 5.5v2L8 9.5"/><circle cx="8" cy="13" r="1.5"/>"#
            }
            IconName::Keyboard => {
                r#"<rect x="1.75" y="4" width="12.5" height="8" rx="1.5"/><path d="M4.5 6.75h.01M7 6.75h.01M9.5 6.75h.01M12 6.75h.01M5 9.5h6"/>"#
            }
            IconName::Loader => r#"<path d="M8 2.25a5.75 5.75 0 1 1-5.75 5.75"/>"#,
            IconName::Memory => MEMORY,
            IconName::Play => {
                r#"<path d="M5 3.2v9.6a.6.6 0 0 0 .9.5l7.6-4.8a.6.6 0 0 0 0-1L5.9 2.7a.6.6 0 0 0-.9.5z"/>"#
            }
            IconName::Record => r#"<circle cx="8" cy="8" r="4.5"/>"#,
            IconName::Refresh => {
                r#"<path d="M13.25 8a5.25 5.25 0 1 1-1.54-3.71"/><path d="M13.25 2.75v3h-3"/>"#
            }
            IconName::Search => {
                r#"<circle cx="7" cy="7" r="4.25"/><path d="m10.25 10.25 3.25 3.25"/>"#
            }
            IconName::Settings => {
                r#"<path d="M2.5 4.75h7M12.5 4.75h1M2.5 11.25h1M6.5 11.25h7"/><circle cx="11" cy="4.75" r="1.5"/><circle cx="5" cy="11.25" r="1.5"/>"#
            }
            IconName::Stop => r#"<rect x="3.5" y="3.5" width="9" height="9" rx="1.5"/>"#,
            IconName::Terminal => r#"<path d="M3 5l3 3-3 3M8 11h5"/>"#,
            IconName::Trash => {
                r#"<path d="M2.75 4.25h10.5M6.25 4.25V2.75h3.5v1.5M4.25 4.25l.6 9h6.3l.6-9"/>"#
            }
            IconName::Warning => r#"<path d="M8 2.5 14 13H2z"/><path d="M8 7v2.5M8 11.2v.1"/>"#,
            IconName::WindowMaximize => r#"<rect x="3.5" y="3.5" width="9" height="9"/>"#,
            IconName::WindowMinimize => r#"<path d="M3.5 8h9"/>"#,
            IconName::WindowRestore => WINDOW_RESTORE,
            IconName::ArrowLeft => r#"<path d="M13.25 8H2.75M7 3.75 2.75 8 7 12.25"/>"#,
            IconName::ArrowRight => r#"<path d="M2.75 8h10.5M9 3.75 13.25 8 9 12.25"/>"#,
            IconName::ArrowUp => r#"<path d="M8 13.25V2.75M3.75 7 8 2.75 12.25 7"/>"#,
            IconName::Backspace => {
                r#"<path d="M5.5 3.5H13a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H5.5L1.75 8z"/><path d="M7.75 6.25l3.5 3.5M11.25 6.25l-3.5 3.5"/>"#
            }
            IconName::Command => COMMAND,
            IconName::Control => r#"<path d="M4 9.25 8 5.25l4 4"/>"#,
            IconName::Delete => {
                r#"<path d="M10.5 3.5H3a1 1 0 0 0-1 1v7a1 1 0 0 0 1 1h7.5L14.25 8z"/><path d="M4.75 6.25l3.5 3.5M8.25 6.25l-3.5 3.5"/>"#
            }
            IconName::Escape => ESCAPE,
            IconName::Option => r#"<path d="M2 4h3.5l5 8H14M10 4h4"/>"#,
            IconName::Return => r#"<path d="M13 3.5V8a1.5 1.5 0 0 1-1.5 1.5H3M6 6.5 3 9.5l3 3"/>"#,
            IconName::Shift => r#"<path d="M8 2.5l5.5 5.75h-3v5.25h-5V8.25h-3z"/>"#,
            IconName::Space => r#"<path d="M2.5 7.5v3h11v-3"/>"#,
            IconName::Tab => r#"<path d="M2 8h10M8.5 4.5 12 8l-3.5 3.5M14 4v8"/>"#,
            IconName::Wrench => WRENCH,
        }
    }

    fn svg(self) -> Vec<u8> {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
            self.shape()
        )
        .into_bytes()
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(IconName::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Owned(icon.svg())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(IconName::ALL
            .iter()
            .map(|icon| icon.path())
            .filter(|known| known.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconSize {
    XSmall,
    Small,
    #[default]
    Medium,
    Large,
}

impl IconSize {
    pub fn rems(self) -> Rems {
        rems_from_px(match self {
            IconSize::XSmall => 10.,
            IconSize::Small => 13.,
            IconSize::Medium => 15.,
            IconSize::Large => 18.,
        })
    }
}

#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size: IconSize,
    color: Color,
    spinning: bool,
}

impl Icon {
    pub fn new(name: IconName) -> Icon {
        Icon {
            name,
            size: IconSize::Medium,
            color: Color::Default,
            spinning: false,
        }
    }

    #[must_use]
    pub fn spinning(mut self) -> Icon {
        self.spinning = true;
        self
    }

    #[must_use]
    pub fn size(mut self, size: IconSize) -> Icon {
        self.size = size;
        self
    }

    #[must_use]
    pub fn color(mut self, color: Color) -> Icon {
        self.color = color;
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let icon = svg()
            .path(self.name.path())
            .size(self.size.rems())
            .flex_none()
            .text_color(self.color.color(cx));
        if self.spinning && !cx.settings().appearance.reduce_motion {
            icon.with_animation(
                "spin",
                Animation::new(Duration::from_millis(900)).repeat(),
                |icon, delta| icon.with_transformation(Transformation::rotate(percentage(delta))),
            )
            .into_any_element()
        } else {
            icon.into_any_element()
        }
    }
}

#[derive(IntoElement)]
pub struct Indicator {
    color: Option<Color>,
    pulsing: bool,
}

impl Indicator {
    pub fn dot(color: Color) -> Indicator {
        Indicator {
            color: Some(color),
            pulsing: false,
        }
    }

    pub fn idle() -> Indicator {
        Indicator {
            color: None,
            pulsing: false,
        }
    }

    #[must_use]
    pub fn pulsing(mut self) -> Indicator {
        self.pulsing = true;
        self
    }
}

const PULSE: Duration = Duration::from_millis(1600);

fn pulse(delta: f32) -> f32 {
    let wave = 0.5 + 0.5 * (delta * std::f32::consts::TAU).cos();
    0.3 + 0.7 * wave
}

impl RenderOnce for Indicator {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill = self
            .color
            .map_or(cx.theme().colors().border_chrome, |color| color.color(cx));
        let dot = div().size(px(7.)).flex_none().rounded_full().bg(fill);
        if self.pulsing && !cx.settings().appearance.reduce_motion {
            dot.with_animation("pulse", Animation::new(PULSE).repeat(), |dot, delta| {
                dot.opacity(pulse(delta))
            })
            .into_any_element()
        } else {
            dot.into_any_element()
        }
    }
}
