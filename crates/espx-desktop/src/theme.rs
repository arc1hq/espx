mod file;
mod palettes;

use crate::settings::{self, ActiveSettings, AppearanceSettings, SettingsStore, ThemeMode};
use espx_core::paths;
use gpui::{point, px, rgba, App, BoxShadow, Global, Hsla, SharedString, WindowAppearance};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const UI_FONT: &str = ".SystemUIFont";
pub const MONO_FONT: &str = if cfg!(windows) { "Consolas" } else { "Menlo" };
pub const FOLDER: &str = "themes";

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

    pub fn word(self) -> &'static str {
        match self {
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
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
    pub series: [Hsla; SERIES],
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatusColors {
    pub success: Hsla,
    pub success_background: Hsla,
    pub warning: Hsla,
    pub warning_background: Hsla,
    pub error: Hsla,
    pub error_background: Hsla,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: SharedString,
    pub appearance: Appearance,
    pub colors: ThemeColors,
    pub status: StatusColors,
}

fn color(hex: u32) -> Hsla {
    rgba(hex).into()
}

pub const SERIES: usize = 6;

const GOLDEN_HUE: f32 = 0.381_966;
const FIRST_HUE: f32 = 0.07;

pub const TOKENS: usize = 34;

impl Theme {
    pub fn stone(appearance: Appearance) -> Theme {
        palettes::stone(appearance)
    }

    pub fn built_in() -> Vec<Theme> {
        palettes::built_in()
    }

    pub fn colors(&self) -> &ThemeColors {
        &self.colors
    }

    pub fn series(&self, index: usize) -> Hsla {
        if let Some(color) = self.colors.series.get(index) {
            return *color;
        }
        let step = (index - SERIES) as f32;
        let hue = (FIRST_HUE + step * GOLDEN_HUE).fract();
        let lightness = match self.appearance {
            Appearance::Light => 0.36,
            Appearance::Dark => 0.64,
        };
        gpui::hsla(hue, 0.62, lightness, 1.)
    }

    pub fn status(&self) -> &StatusColors {
        &self.status
    }

    pub fn tokens(&self) -> [(&'static str, Hsla); TOKENS] {
        let mut copy = self.clone();
        copy.tokens_mut().map(|(name, value)| (name, *value))
    }

    fn token_mut(&mut self, name: &str) -> Option<&mut Hsla> {
        self.tokens_mut()
            .into_iter()
            .find(|(token, _)| *token == name)
            .map(|(_, value)| value)
    }

    fn tokens_mut(&mut self) -> [(&'static str, &mut Hsla); TOKENS] {
        let ThemeColors {
            background,
            surface,
            surface_subtle,
            element_background,
            ghost_element_hover,
            ghost_element_selected,
            border,
            border_strong,
            border_chrome,
            border_focused,
            text,
            text_muted,
            text_placeholder,
            text_disabled,
            text_accent,
            text_inverse,
            chrome_text,
            chrome_text_muted,
            chrome_text_placeholder,
            accent_background,
            scrim,
            status_bar_background,
            series: [series_1, series_2, series_3, series_4, series_5, series_6],
        } = &mut self.colors;
        let StatusColors {
            success,
            success_background,
            warning,
            warning_background,
            error,
            error_background,
        } = &mut self.status;
        [
            ("background", background),
            ("surface", surface),
            ("surface_subtle", surface_subtle),
            ("element_background", element_background),
            ("ghost_element_hover", ghost_element_hover),
            ("ghost_element_selected", ghost_element_selected),
            ("border", border),
            ("border_strong", border_strong),
            ("border_chrome", border_chrome),
            ("border_focused", border_focused),
            ("text", text),
            ("text_muted", text_muted),
            ("text_placeholder", text_placeholder),
            ("text_disabled", text_disabled),
            ("text_accent", text_accent),
            ("text_inverse", text_inverse),
            ("chrome_text", chrome_text),
            ("chrome_text_muted", chrome_text_muted),
            ("chrome_text_placeholder", chrome_text_placeholder),
            ("accent_background", accent_background),
            ("scrim", scrim),
            ("status_bar_background", status_bar_background),
            ("series_1", series_1),
            ("series_2", series_2),
            ("series_3", series_3),
            ("series_4", series_4),
            ("series_5", series_5),
            ("series_6", series_6),
            ("success", success),
            ("success_background", success_background),
            ("warning", warning),
            ("warning_background", warning_background),
            ("error", error),
            ("error_background", error_background),
        ]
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable {
        path: PathBuf,
        error: String,
    },
    Syntax {
        path: PathBuf,
        error: String,
    },
    UnknownKey {
        path: PathBuf,
        key: String,
    },
    InvalidValue {
        path: PathBuf,
        key: String,
        message: String,
    },
    Empty {
        path: PathBuf,
    },
    Taken {
        path: PathBuf,
        name: String,
        appearance: Appearance,
    },
    UnknownTheme {
        name: String,
        appearance: Appearance,
    },
}

impl Problem {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Problem::Unreadable { path, .. }
            | Problem::Syntax { path, .. }
            | Problem::UnknownKey { path, .. }
            | Problem::InvalidValue { path, .. }
            | Problem::Empty { path }
            | Problem::Taken { path, .. } => Some(path),
            Problem::UnknownTheme { .. } => None,
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreadable { path, error } => write!(
                f,
                "Could not read the theme file {}: {error}. Its themes are left out.",
                file_name(path)
            ),
            Problem::Syntax { path, error } => write!(
                f,
                "The theme file {} is not valid TOML, so its themes are left out: {error}",
                file_name(path)
            ),
            Problem::UnknownKey { path, key } => write!(
                f,
                "The theme file {} has an unknown key, {key}. It is ignored.",
                file_name(path)
            ),
            Problem::InvalidValue { path, key, message } => write!(
                f,
                "{key} in the theme file {} is not valid ({message}). Stone's colour is in use.",
                file_name(path)
            ),
            Problem::Empty { path } => write!(
                f,
                "The theme file {} has no light or dark table, so it adds no theme.",
                file_name(path)
            ),
            Problem::Taken {
                path,
                name,
                appearance,
            } => write!(
                f,
                "The theme file {} names its {} theme {name}, which another theme already uses. It is left out.",
                file_name(path),
                appearance.word()
            ),
            Problem::UnknownTheme { name, appearance } => write!(
                f,
                "There is no {} theme named “{name}”, so Stone is in use. Choose another under {} theme.",
                appearance.word(),
                match appearance {
                    Appearance::Light => "Light",
                    Appearance::Dark => "Dark",
                }
            ),
        }
    }
}

#[derive(Debug)]
pub struct Registry {
    themes: Vec<Arc<Theme>>,
    problems: Vec<Problem>,
}

impl Registry {
    pub fn load(folder: &Path) -> Registry {
        let (found, problems) = file::load(folder);
        Registry::with(found, problems)
    }

    fn with(found: Vec<(PathBuf, Theme)>, mut problems: Vec<Problem>) -> Registry {
        let mut themes: Vec<Arc<Theme>> = Theme::built_in().into_iter().map(Arc::new).collect();
        for (path, theme) in found {
            let taken = themes.iter().any(|known| {
                known.appearance == theme.appearance && known.name.eq_ignore_ascii_case(&theme.name)
            });
            if taken {
                problems.push(Problem::Taken {
                    path,
                    name: theme.name.to_string(),
                    appearance: theme.appearance,
                });
            } else {
                themes.push(Arc::new(theme));
            }
        }
        Registry { themes, problems }
    }

    pub fn themes(&self, appearance: Appearance) -> impl Iterator<Item = &Arc<Theme>> {
        self.themes
            .iter()
            .filter(move |theme| theme.appearance == appearance)
    }

    pub fn find(&self, name: &str, appearance: Appearance) -> Option<&Arc<Theme>> {
        self.themes(appearance)
            .find(|theme| theme.name.eq_ignore_ascii_case(name.trim()))
    }

    fn stone(&self, appearance: Appearance) -> Arc<Theme> {
        self.find(settings::DEFAULT_THEME, appearance)
            .cloned()
            .unwrap_or_else(|| Arc::new(Theme::stone(appearance)))
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }
}

fn chosen_name(settings: &AppearanceSettings, appearance: Appearance) -> &str {
    match appearance {
        Appearance::Light => &settings.light_theme,
        Appearance::Dark => &settings.dark_theme,
    }
}

struct Resolved {
    theme: Arc<Theme>,
    problems: Vec<Problem>,
}

fn resolve(
    settings: &AppearanceSettings,
    system: Appearance,
    registry: &Registry,
    preview: Option<&Arc<Theme>>,
) -> Resolved {
    let mut problems = registry.problems.clone();
    let mut chosen = |appearance: Appearance| {
        let name = chosen_name(settings, appearance);
        registry.find(name, appearance).cloned().unwrap_or_else(|| {
            problems.push(Problem::UnknownTheme {
                name: name.to_string(),
                appearance,
            });
            registry.stone(appearance)
        })
    };
    let light = chosen(Appearance::Light);
    let dark = chosen(Appearance::Dark);
    let appearance = settings.theme.resolve(system);
    let theme = match preview {
        Some(preview) if preview.appearance == appearance => Arc::clone(preview),
        Some(_) | None => match appearance {
            Appearance::Light => light,
            Appearance::Dark => dark,
        },
    };
    Resolved { theme, problems }
}

struct GlobalTheme {
    theme: Arc<Theme>,
    registry: Arc<Registry>,
    system: Appearance,
    preview: Option<Arc<Theme>>,
    problems: Vec<Problem>,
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
    pub fn resolve(self, system: Appearance) -> Appearance {
        match self {
            ThemeMode::System => system,
            ThemeMode::Light => Appearance::Light,
            ThemeMode::Dark => Appearance::Dark,
        }
    }
}

pub fn folder() -> PathBuf {
    paths::home().join(FOLDER)
}

pub fn init(system: WindowAppearance, cx: &mut App) {
    let system = Appearance::of(system);
    let registry = Arc::new(Registry::load(&folder()));
    let resolved = resolve(&cx.settings().appearance, system, &registry, None);
    cx.set_global(GlobalTheme {
        theme: resolved.theme,
        registry,
        system,
        preview: None,
        problems: resolved.problems,
    });
    cx.observe_global::<SettingsStore>(apply).detach();
}

pub fn reload(cx: &mut App) {
    let registry = Arc::new(Registry::load(&folder()));
    cx.global_mut::<GlobalTheme>().registry = registry;
    apply(cx);
}

pub fn system_changed(window: WindowAppearance, cx: &mut App) {
    let system = Appearance::of(window);
    if cx.global::<GlobalTheme>().system == system {
        return;
    }
    cx.global_mut::<GlobalTheme>().system = system;
    apply(cx);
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

pub fn themes(appearance: Appearance, cx: &App) -> Vec<Arc<Theme>> {
    cx.global::<GlobalTheme>()
        .registry
        .themes(appearance)
        .cloned()
        .collect()
}

pub fn chosen(appearance: Appearance, cx: &App) -> SharedString {
    let registry = &cx.global::<GlobalTheme>().registry;
    let name = chosen_name(&cx.settings().appearance, appearance);
    registry
        .find(name, appearance)
        .cloned()
        .unwrap_or_else(|| registry.stone(appearance))
        .name
        .clone()
}

pub fn choose(theme: &Theme, cx: &mut App) {
    let name = theme.name.to_string();
    let appearance = theme.appearance;
    settings::update(cx, move |settings| match appearance {
        Appearance::Light => settings.appearance.light_theme = name,
        Appearance::Dark => settings.appearance.dark_theme = name,
    });
}

pub fn preview(theme: Option<Arc<Theme>>, cx: &mut App) {
    cx.global_mut::<GlobalTheme>().preview = theme;
    apply(cx);
}

pub fn problems(cx: &App) -> &[Problem] {
    &cx.global::<GlobalTheme>().problems
}

fn apply(cx: &mut App) {
    let settings = cx.settings().appearance.clone();
    let global = cx.global::<GlobalTheme>();
    let resolved = resolve(
        &settings,
        global.system,
        &global.registry,
        global.preview.as_ref(),
    );
    if *resolved.theme == *global.theme && resolved.problems == global.problems {
        return;
    }
    let global = cx.global_mut::<GlobalTheme>();
    global.theme = resolved.theme;
    global.problems = resolved.problems;
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Rgba;

    fn over(top: Hsla, base: Rgba) -> Rgba {
        let top = Rgba::from(top);
        let mix = |front: f32, back: f32| front * top.a + back * (1. - top.a);
        Rgba {
            r: mix(top.r, base.r),
            g: mix(top.g, base.g),
            b: mix(top.b, base.b),
            a: 1.,
        }
    }

    fn luminance(color: Rgba) -> f32 {
        let linear = |channel: f32| {
            if channel <= 0.040_45 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(one: Rgba, other: Rgba) -> f32 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    fn solid(color: Hsla) -> Rgba {
        Rgba::from(color)
    }

    fn content(theme: &Theme) -> Vec<(&'static str, Rgba)> {
        let colors = &theme.colors;
        let surface = solid(colors.surface);
        let background = solid(colors.background);
        vec![
            ("background", background),
            ("surface", surface),
            ("surface_subtle", over(colors.surface_subtle, surface)),
            (
                "element_background",
                over(colors.element_background, surface),
            ),
            (
                "status_bar_background",
                over(colors.status_bar_background, background),
            ),
        ]
    }

    fn rows(theme: &Theme) -> Vec<(&'static str, Rgba)> {
        let colors = &theme.colors;
        let surface = solid(colors.surface);
        let mut backgrounds = content(theme);
        backgrounds.push(("hover", over(colors.ghost_element_hover, surface)));
        backgrounds.push(("selected", over(colors.ghost_element_selected, surface)));
        backgrounds
    }

    fn chrome(theme: &Theme, rows: bool) -> Vec<(&'static str, Rgba)> {
        let colors = &theme.colors;
        let background = solid(colors.background);
        let mut backgrounds = vec![
            ("background", background),
            (
                "status_bar_background",
                over(colors.status_bar_background, background),
            ),
        ];
        if rows {
            backgrounds.push(("hover", over(colors.ghost_element_hover, background)));
            backgrounds.push(("selected", over(colors.ghost_element_selected, background)));
        }
        backgrounds
    }

    fn check(
        failures: &mut Vec<String>,
        theme: &Theme,
        token: &str,
        color: Hsla,
        backgrounds: &[(&'static str, Rgba)],
        least: f32,
    ) {
        for (name, background) in backgrounds {
            let ratio = contrast(over(color, *background), *background);
            if ratio < least {
                failures.push(format!(
                    "{} {}: {token} on {name} is {ratio:.2}, below {least}",
                    theme.name,
                    theme.appearance.word()
                ));
            }
        }
    }

    fn series_failures(
        failures: &mut Vec<String>,
        theme: &Theme,
        content: &[(&'static str, Rgba)],
    ) {
        for (index, color) in theme.colors.series.iter().enumerate() {
            let token = format!("series_{}", index + 1);
            check(failures, theme, &token, *color, content, 2.5);
        }
        for index in SERIES..60 {
            let token = format!("generated series {}", index + 1);
            check(failures, theme, &token, theme.series(index), content, 2.5);
        }
    }

    fn failures(theme: &Theme) -> Vec<String> {
        let colors = &theme.colors;
        let status = &theme.status;
        let surface = solid(colors.surface);
        let high = theme.name == "Graphite";
        let (muted, placeholder) = if high { (7., 4.5) } else { (4.5, 3.) };
        let mut failures = Vec::new();
        let rows = rows(theme);
        check(&mut failures, theme, "text", colors.text, &rows, 7.);
        check(
            &mut failures,
            theme,
            "text_muted",
            colors.text_muted,
            &rows,
            muted,
        );
        let content = content(theme);
        check(
            &mut failures,
            theme,
            "text_placeholder",
            colors.text_placeholder,
            &content,
            placeholder,
        );
        let mut accent = rows.clone();
        accent.push(("accent_background", over(colors.accent_background, surface)));
        check(
            &mut failures,
            theme,
            "text_accent",
            colors.text_accent,
            &accent,
            4.5,
        );
        let chrome_rows = chrome(theme, true);
        check(
            &mut failures,
            theme,
            "chrome_text",
            colors.chrome_text,
            &chrome_rows,
            7.,
        );
        check(
            &mut failures,
            theme,
            "chrome_text_muted",
            colors.chrome_text_muted,
            &chrome_rows,
            muted,
        );
        check(
            &mut failures,
            theme,
            "chrome_text_placeholder",
            colors.chrome_text_placeholder,
            &chrome(theme, false),
            placeholder,
        );
        for (token, color, background) in [
            ("success", status.success, status.success_background),
            ("warning", status.warning, status.warning_background),
            ("error", status.error, status.error_background),
        ] {
            let mut backgrounds = content.clone();
            backgrounds.push(("hover", over(colors.ghost_element_hover, surface)));
            backgrounds.push(("its own background", over(background, surface)));
            check(&mut failures, theme, token, color, &backgrounds, 4.5);
            check(
                &mut failures,
                theme,
                "text_inverse",
                colors.text_inverse,
                &[(token, solid(color))],
                4.5,
            );
        }
        check(
            &mut failures,
            theme,
            "text_inverse",
            colors.text_inverse,
            &[("text", solid(colors.text))],
            7.,
        );
        series_failures(&mut failures, theme, &content);
        check(
            &mut failures,
            theme,
            "border_focused",
            colors.border_focused,
            &[
                ("surface", surface),
                ("background", solid(colors.background)),
            ],
            3.,
        );
        failures
    }

    #[test]
    fn every_built_in_theme_has_readable_text_on_every_background() {
        let failures: Vec<String> = Theme::built_in().iter().flat_map(failures).collect();
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn every_built_in_theme_has_a_light_and_a_dark_version() {
        let registry = Registry::with(Vec::new(), Vec::new());
        let names = |appearance| {
            registry
                .themes(appearance)
                .map(|theme| theme.name.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Appearance::Light), names(Appearance::Dark));
        assert_eq!(
            names(Appearance::Light),
            ["Stone", "Fern", "Graphite", "Heather", "Tide"]
        );
        for theme in Theme::built_in() {
            let tokens = theme.tokens();
            let mut names: Vec<&str> = tokens.iter().map(|(name, _)| *name).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), TOKENS);
        }
    }

    #[test]
    fn the_chosen_themes_follow_the_mode_and_unknown_names_keep_stone() {
        let registry = Registry::with(Vec::new(), Vec::new());
        let mut settings = AppearanceSettings {
            light_theme: "fern".to_string(),
            dark_theme: "Tide".to_string(),
            ..AppearanceSettings::default()
        };
        let light = resolve(&settings, Appearance::Light, &registry, None);
        assert_eq!(
            (light.theme.name.as_ref(), light.theme.appearance),
            ("Fern", Appearance::Light)
        );
        assert!(light.problems.is_empty());
        let dark = resolve(&settings, Appearance::Dark, &registry, None);
        assert_eq!(dark.theme.name.as_ref(), "Tide");
        settings.theme = ThemeMode::Light;
        let pinned = resolve(&settings, Appearance::Dark, &registry, None);
        assert_eq!(pinned.theme.name.as_ref(), "Fern");
        settings.dark_theme = "Nightfall".to_string();
        settings.theme = ThemeMode::Dark;
        let unknown = resolve(&settings, Appearance::Light, &registry, None);
        assert_eq!(unknown.theme.name.as_ref(), "Stone");
        assert_eq!(
            unknown.problems,
            [Problem::UnknownTheme {
                name: "Nightfall".to_string(),
                appearance: Appearance::Dark
            }]
        );
    }

    #[test]
    fn a_preview_shows_only_in_its_own_appearance() {
        let registry = Registry::with(Vec::new(), Vec::new());
        let settings = AppearanceSettings::default();
        let heather = registry.find("Heather", Appearance::Dark).cloned();
        let shown = resolve(&settings, Appearance::Dark, &registry, heather.as_ref());
        assert_eq!(shown.theme.name.as_ref(), "Heather");
        let other = resolve(&settings, Appearance::Light, &registry, heather.as_ref());
        assert_eq!(
            (other.theme.name.as_ref(), other.theme.appearance),
            ("Stone", Appearance::Light)
        );
    }

    #[test]
    fn a_user_theme_cannot_take_a_built_in_name() {
        let mut stone = Theme::stone(Appearance::Dark);
        stone.name = "stone".into();
        let mut harbour = Theme::stone(Appearance::Light);
        harbour.name = "Harbour".into();
        let registry = Registry::with(
            vec![
                (PathBuf::from("stone.toml"), stone),
                (PathBuf::from("harbour.toml"), harbour),
            ],
            Vec::new(),
        );
        assert!(registry.find("harbour", Appearance::Light).is_some());
        assert!(registry.find("Harbour", Appearance::Dark).is_none());
        assert_eq!(
            registry.problems(),
            [Problem::Taken {
                path: PathBuf::from("stone.toml"),
                name: "stone".to_string(),
                appearance: Appearance::Dark
            }]
        );
        assert!(registry.problems()[0].to_string().contains("stone.toml"));
    }
}
