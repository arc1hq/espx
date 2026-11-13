use crate::settings::{self, ActiveSettings, SettingsStore, ThemeMode};
use gpui::{point, px, rgba, App, BoxShadow, Global, Hsla, WindowAppearance};
use std::sync::Arc;

pub const UI_FONT: &str = ".SystemUIFont";
pub const MONO_FONT: &str = "Menlo";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl Appearance {
    pub fn of(window: WindowAppearance) -> Appearance {
        match window {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        }
    }

    #[must_use]
    pub fn opposite(self) -> Appearance {
        match self {
            Appearance::Light => Appearance::Dark,
            Appearance::Dark => Appearance::Light,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThemeColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub surface_subtle: Hsla,
    pub element_background: Hsla,
    pub ghost_element_hover: Hsla,
    pub ghost_element_selected: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub border_chrome: Hsla,
    pub border_focused: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    pub text_placeholder: Hsla,
    pub text_disabled: Hsla,
    pub text_accent: Hsla,
    pub text_inverse: Hsla,
    pub chrome_text: Hsla,
    pub chrome_text_muted: Hsla,
    pub chrome_text_placeholder: Hsla,
    pub accent_background: Hsla,
    pub scrim: Hsla,
    pub status_bar_background: Hsla,
}

#[derive(Clone, Debug)]
pub struct StatusColors {
    pub success: Hsla,
    pub success_background: Hsla,
    pub warning: Hsla,
    pub warning_background: Hsla,
    pub error: Hsla,
    pub error_background: Hsla,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub appearance: Appearance,
    pub colors: ThemeColors,
    pub status: StatusColors,
}

fn color(hex: u32) -> Hsla {
    rgba(hex).into()
}

impl Theme {
    pub fn of(appearance: Appearance) -> Theme {
        match appearance {
            Appearance::Light => Theme::stone_light(),
            Appearance::Dark => Theme::stone_dark(),
        }
    }

    pub fn stone_light() -> Theme {
        Theme {
            appearance: Appearance::Light,
            colors: ThemeColors {
                background: color(0xf1f0_edff),
                surface: color(0xffff_ffff),
                surface_subtle: color(0xf8f7_f5ff),
                element_background: color(0xf3f2_efff),
                ghost_element_hover: color(0x1f1e_1b0d),
                ghost_element_selected: color(0x1f1e_1b16),
                border: color(0xebe9_e5ff),
                border_strong: color(0xdad7_d1ff),
                border_chrome: color(0x1f1e_1b21),
                border_focused: color(0x4f5b_d599),
                text: color(0x1f1e_1bff),
                text_muted: color(0x5f5d_57ff),
                text_placeholder: color(0x9a97_8fff),
                text_disabled: color(0xc8c5_beff),
                text_accent: color(0x4f5b_d5ff),
                text_inverse: color(0xffff_ffff),
                chrome_text: color(0x1f1e_1bff),
                chrome_text_muted: color(0x5f5d_57ff),
                chrome_text_placeholder: color(0x9a97_8fff),
                accent_background: color(0x4f5b_d514),
                scrim: color(0xfafa_fba6),
                status_bar_background: color(0xf8f7_f5ff),
            },
            status: StatusColors {
                success: color(0x1a9e_62ff),
                success_background: color(0x1a9e_6214),
                warning: color(0xb26b_00ff),
                warning_background: color(0xd68c_141a),
                error: color(0xdc3d_43ff),
                error_background: color(0xdc3d_430f),
            },
        }
    }

    pub fn stone_dark() -> Theme {
        Theme {
            appearance: Appearance::Dark,
            colors: ThemeColors {
                background: color(0x1b1b_1eff),
                surface: color(0x2323_26ff),
                surface_subtle: color(0x2828_2cff),
                element_background: color(0x2e2e_33ff),
                ghost_element_hover: color(0xffff_ff0d),
                ghost_element_selected: color(0xffff_ff1a),
                border: color(0x3333_38ff),
                border_strong: color(0x4545_4cff),
                border_chrome: color(0xffff_ff1f),
                border_focused: color(0x8b93_ff99),
                text: color(0xeded_f0ff),
                text_muted: color(0xa3a3_adff),
                text_placeholder: color(0x7575_7fff),
                text_disabled: color(0x4f4f_57ff),
                text_accent: color(0x8b93_ffff),
                text_inverse: color(0x1b1b_1eff),
                chrome_text: color(0xeded_f0ff),
                chrome_text_muted: color(0xa3a3_adff),
                chrome_text_placeholder: color(0x6f6f_79ff),
                accent_background: color(0x8b93_ff1f),
                scrim: color(0x0000_0073),
                status_bar_background: color(0x1f1f_22ff),
            },
            status: StatusColors {
                success: color(0x3ec4_86ff),
                success_background: color(0x3ec4_861f),
                warning: color(0xe0a0_30ff),
                warning_background: color(0xe0a0_301f),
                error: color(0xf068_6dff),
                error_background: color(0xf068_6d1a),
            },
        }
    }

    pub fn colors(&self) -> &ThemeColors {
        &self.colors
    }

    pub fn status(&self) -> &StatusColors {
        &self.status
    }

    pub fn elevated_shadow(&self) -> Vec<BoxShadow> {
        let strength = match self.appearance {
            Appearance::Light => 0.14,
            Appearance::Dark => 0.45,
        };
        vec![
            BoxShadow {
                color: gpui::hsla(0., 0., 0., strength),
                offset: point(px(0.), px(12.)),
                blur_radius: px(32.),
                spread_radius: px(-12.),
                inset: false,
            },
            BoxShadow {
                color: gpui::hsla(0., 0., 0., strength / 3.),
                offset: point(px(0.), px(2.)),
                blur_radius: px(6.),
                spread_radius: px(0.),
                inset: false,
            },
        ]
    }
}

struct GlobalTheme {
    theme: Arc<Theme>,
    mode: ThemeMode,
    system: Appearance,
}

impl Global for GlobalTheme {}

pub trait ActiveTheme {
    fn theme(&self) -> &Arc<Theme>;
}

impl ActiveTheme for App {
    fn theme(&self) -> &Arc<Theme> {
        &self.global::<GlobalTheme>().theme
    }
}

impl ThemeMode {
    fn resolve(self, system: Appearance) -> Appearance {
        match self {
            ThemeMode::System => system,
            ThemeMode::Light => Appearance::Light,
            ThemeMode::Dark => Appearance::Dark,
        }
    }
}

pub fn init(system: WindowAppearance, cx: &mut App) {
    let system = Appearance::of(system);
    let mode = cx.settings().appearance.theme;
    cx.set_global(GlobalTheme {
        theme: Arc::new(Theme::of(mode.resolve(system))),
        mode,
        system,
    });
    cx.observe_global::<SettingsStore>(|cx| {
        let mode = cx.settings().appearance.theme;
        let global = cx.global::<GlobalTheme>();
        if global.mode != mode {
            apply(mode, global.system, cx);
        }
    })
    .detach();
}

pub fn system_changed(window: WindowAppearance, cx: &mut App) {
    let system = Appearance::of(window);
    let global = cx.global::<GlobalTheme>();
    let mode = global.mode;
    if global.system == system {
        return;
    }
    apply(mode, system, cx);
}

pub fn toggle(cx: &mut App) {
    let global = cx.global::<GlobalTheme>();
    let next = global.theme.appearance.opposite();
    let mode = if next == global.system {
        ThemeMode::System
    } else {
        match next {
            Appearance::Light => ThemeMode::Light,
            Appearance::Dark => ThemeMode::Dark,
        }
    };
    settings::update(cx, |settings| settings.appearance.theme = mode);
}

fn apply(mode: ThemeMode, system: Appearance, cx: &mut App) {
    let appearance = mode.resolve(system);
    let changed = cx.global::<GlobalTheme>().theme.appearance != appearance;
    cx.set_global(GlobalTheme {
        theme: if changed {
            Arc::new(Theme::of(appearance))
        } else {
            cx.global::<GlobalTheme>().theme.clone()
        },
        mode,
        system,
    });
    if changed {
        cx.refresh_windows();
    }
}
