use espx_core::monitor::DEFAULT_BAUD;
use espx_core::paths;
use gpui::{px, App, BorrowAppContext, Global, Pixels};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use toml::{Table, Value};

pub const FILE: &str = "desktop.toml";
pub const OUTPUT_LINES: std::ops::RangeInclusive<usize> = 100..=20_000;
pub const SIDEBAR_WIDTHS: std::ops::RangeInclusive<u16> = 160..=400;
pub const DEFAULT_SIDEBAR_WIDTH: u16 = 208;
pub const DEFAULT_THEME: &str = "Stone";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: AppearanceSettings,
    pub layout: LayoutSettings,
    pub output: OutputSettings,
    pub notifications: NotificationSettings,
    pub toolchain: ToolchainSettings,
    pub boards: BoardSettings,
    pub recordings: RecordingSettings,
    pub agents: AgentSettings,
    pub updates: UpdateSettings,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: ThemeMode,
    pub light_theme: String,
    pub dark_theme: String,
    pub ui_font_size: UiFontSize,
    pub reduce_motion: bool,
}

impl Default for AppearanceSettings {
    fn default() -> AppearanceSettings {
        AppearanceSettings {
            theme: ThemeMode::System,
            light_theme: DEFAULT_THEME.to_string(),
            dark_theme: DEFAULT_THEME.to_string(),
            ui_font_size: UiFontSize::Default,
            reduce_motion: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutSettings {
    pub sidebar: SidebarPosition,
    pub sidebar_width: u16,
    pub status_bar: bool,
    pub get_started: bool,
    pub reopen_projects: bool,
    pub projects_view: ProjectsView,
}

impl Default for LayoutSettings {
    fn default() -> LayoutSettings {
        LayoutSettings {
            sidebar: SidebarPosition::Left,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            status_bar: true,
            get_started: true,
            reopen_projects: true,
            projects_view: ProjectsView::List,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    pub follow: bool,
    pub clear_on_run: bool,
    pub timestamps: bool,
    pub clock: OutputClock,
    pub max_lines: usize,
}

impl Default for OutputSettings {
    fn default() -> OutputSettings {
        OutputSettings {
            follow: true,
            clear_on_run: true,
            timestamps: true,
            clock: OutputClock::Elapsed,
            max_lines: 4000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    pub board_connections: bool,
    pub board_actions: bool,
    pub duration: ToastDuration,
}

impl Default for NotificationSettings {
    fn default() -> NotificationSettings {
        NotificationSettings {
            board_connections: true,
            board_actions: true,
            duration: ToastDuration::Default,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolchainSettings {
    pub check_at_launch: bool,
}

impl Default for ToolchainSettings {
    fn default() -> ToolchainSettings {
        ToolchainSettings {
            check_at_launch: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardSettings {
    pub monitor_baud: u32,
    pub all_ports: bool,
    pub confirm_erase: bool,
}

impl Default for BoardSettings {
    fn default() -> BoardSettings {
        BoardSettings {
            monitor_baud: DEFAULT_BAUD,
            all_ports: false,
            confirm_erase: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingSettings {
    pub record_runs: bool,
    pub keep: KeepRecordings,
    pub space: RecordingSpace,
}

impl RecordingSettings {
    pub fn keep(&self) -> espx_core::recording::Keep {
        espx_core::recording::Keep {
            age: self.keep.age(),
            bytes: self.space.bytes(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepRecordings {
    #[default]
    Forever,
    ThreeMonths,
    Month,
    Week,
}

impl KeepRecordings {
    pub fn age(self) -> Option<Duration> {
        let days = match self {
            KeepRecordings::Forever => return None,
            KeepRecordings::ThreeMonths => 90,
            KeepRecordings::Month => 30,
            KeepRecordings::Week => 7,
        };
        Some(Duration::from_secs(days * 86_400))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingSpace {
    #[serde(rename = "unlimited")]
    Unlimited,
    #[serde(rename = "250mb")]
    Mb250,
    #[default]
    #[serde(rename = "1gb")]
    Gb1,
    #[serde(rename = "5gb")]
    Gb5,
}

impl RecordingSpace {
    pub fn bytes(self) -> Option<u64> {
        let megabytes = match self {
            RecordingSpace::Unlimited => return None,
            RecordingSpace::Mb250 => 250,
            RecordingSpace::Gb1 => 1024,
            RecordingSpace::Gb5 => 5 * 1024,
        };
        Some(megabytes << 20)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    pub status_bar: bool,
}

impl Default for AgentSettings {
    fn default() -> AgentSettings {
        AgentSettings { status_bar: true }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    pub check_automatically: bool,
}

impl Default for UpdateSettings {
    fn default() -> UpdateSettings {
        UpdateSettings {
            check_automatically: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFontSize {
    Small,
    #[default]
    Default,
    Large,
    ExtraLarge,
}

impl UiFontSize {
    pub fn text_size(self) -> f32 {
        match self {
            UiFontSize::Small => 12.,
            UiFontSize::Default => 13.,
            UiFontSize::Large => 14.,
            UiFontSize::ExtraLarge => 15.,
        }
    }

    pub fn rem_size(self) -> Pixels {
        px(self.text_size() * 16. / UiFontSize::Default.text_size())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectsView {
    #[default]
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarPosition {
    #[default]
    Left,
    Right,
}

pub fn sidebar_pixels(width: u16) -> Pixels {
    px(f32::from(width))
}

pub fn sidebar_width_for(pointer: Pixels, room: Pixels) -> u16 {
    let mut chosen = *SIDEBAR_WIDTHS.start();
    for width in SIDEBAR_WIDTHS {
        let size = sidebar_pixels(width);
        if size > room {
            break;
        }
        chosen = width;
        if size >= pointer {
            break;
        }
    }
    chosen
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputClock {
    #[default]
    Elapsed,
    Local,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastDuration {
    Short,
    #[default]
    Default,
    Long,
}

impl ToastDuration {
    pub fn lifetime(self) -> Duration {
        Duration::from_millis(match self {
            ToastDuration::Short => 2000,
            ToastDuration::Default => 3200,
            ToastDuration::Long => 6000,
        })
    }
}

impl Settings {
    fn violation(&self) -> Option<String> {
        if !OUTPUT_LINES.contains(&self.output.max_lines) {
            return Some(format!(
                "must be between {} and {}",
                OUTPUT_LINES.start(),
                OUTPUT_LINES.end()
            ));
        }
        if !SIDEBAR_WIDTHS.contains(&self.layout.sidebar_width) {
            return Some(format!(
                "must be between {} and {} pixels",
                SIDEBAR_WIDTHS.start(),
                SIDEBAR_WIDTHS.end()
            ));
        }
        if self.boards.monitor_baud == 0 {
            return Some("must be a serial speed above 0".to_string());
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable(String),
    Syntax(String),
    UnknownKey(String),
    InvalidValue { key: String, message: String },
    Unsaved(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreadable(error) => {
                write!(f, "Could not read {FILE}: {error}. Using the defaults.")
            }
            Problem::Syntax(error) => write!(
                f,
                "{FILE} is not valid TOML, so the defaults are in use and changes are not saved until it is fixed: {error}"
            ),
            Problem::UnknownKey(key) => {
                write!(f, "{FILE} has an unknown key, {key}. It is ignored.")
            }
            Problem::InvalidValue { key, message } => write!(
                f,
                "{key} in {FILE} is not valid ({message}). The default is in use."
            ),
            Problem::Unsaved(error) => write!(f, "Could not save {FILE}: {error}"),
        }
    }
}

#[derive(Debug, Default)]
pub struct Loaded {
    pub settings: Settings,
    pub problems: Vec<Problem>,
    raw: Table,
    writable: bool,
}

pub fn parse(text: &str) -> Loaded {
    let file = match text.parse::<Table>() {
        Ok(file) => file,
        Err(error) => {
            return Loaded {
                problems: vec![Problem::Syntax(first_line(&error.to_string()))],
                ..Loaded::default()
            }
        }
    };
    let mut merged = Table::try_from(Settings::default()).unwrap_or_default();
    let mut problems = Vec::new();
    for (section, value) in &file {
        let Some(Value::Table(known)) = merged.get(section) else {
            problems.push(Problem::UnknownKey(section.clone()));
            continue;
        };
        let Value::Table(entries) = value else {
            problems.push(Problem::InvalidValue {
                key: section.clone(),
                message: "expected a table".to_string(),
            });
            continue;
        };
        let known: Vec<String> = known.keys().cloned().collect();
        for (key, value) in entries {
            let path = format!("{section}.{key}");
            if !known.contains(key) {
                problems.push(Problem::UnknownKey(path));
                continue;
            }
            let mut trial = merged.clone();
            if let Some(Value::Table(target)) = trial.get_mut(section) {
                target.insert(key.clone(), value.clone());
            }
            match trial.clone().try_into::<Settings>() {
                Ok(settings) => match settings.violation() {
                    Some(message) => problems.push(Problem::InvalidValue { key: path, message }),
                    None => merged = trial,
                },
                Err(error) => problems.push(Problem::InvalidValue {
                    key: path,
                    message: first_line(error.message()),
                }),
            }
        }
    }
    Loaded {
        settings: merged.try_into().unwrap_or_default(),
        problems,
        raw: file,
        writable: true,
    }
}

pub fn text(settings: &Settings, raw: &Table) -> String {
    let mut table = raw.clone();
    if let Ok(known) = Table::try_from(settings) {
        overlay(&mut table, known);
    }
    table.to_string()
}

fn overlay(target: &mut Table, source: Table) {
    for (key, value) in source {
        match (target.get_mut(&key), value) {
            (Some(Value::Table(existing)), Value::Table(section)) => overlay(existing, section),
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(text)
        .to_string()
}

pub fn load(path: &Path) -> Loaded {
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Loaded {
            writable: true,
            ..Loaded::default()
        },
        Err(error) => Loaded {
            problems: vec![Problem::Unreadable(error.to_string())],
            ..Loaded::default()
        },
    }
}

pub fn save(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = path.with_extension("toml.new");
    fs::write(&staged, text)?;
    fs::rename(&staged, path)
}

pub struct SettingsStore {
    settings: Settings,
    problems: Vec<Problem>,
    raw: Table,
    writable: bool,
    path: PathBuf,
}

impl Global for SettingsStore {}

impl SettingsStore {
    pub fn open(path: PathBuf) -> SettingsStore {
        let loaded = load(&path);
        SettingsStore {
            settings: loaded.settings,
            problems: loaded.problems,
            raw: loaded.raw,
            writable: loaded.writable,
            path,
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn set(&mut self, settings: Settings) {
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        if !self.writable {
            return;
        }
        let text = text(&self.settings, &self.raw);
        self.problems
            .retain(|problem| !matches!(problem, Problem::Unsaved(_)));
        match save(&self.path, &text) {
            Ok(()) => {
                self.raw = text.parse().unwrap_or_default();
                self.problems
                    .retain(|problem| !matches!(problem, Problem::InvalidValue { .. }));
            }
            Err(error) => self.problems.push(Problem::Unsaved(error.to_string())),
        }
    }
}

pub trait ActiveSettings {
    fn settings(&self) -> &Settings;
}

impl ActiveSettings for App {
    fn settings(&self) -> &Settings {
        self.global::<SettingsStore>().settings()
    }
}

pub fn file() -> PathBuf {
    paths::home().join(FILE)
}

pub fn init(cx: &mut App) {
    cx.set_global(SettingsStore::open(file()));
}

pub fn update(cx: &mut App, change: impl FnOnce(&mut Settings)) {
    let mut settings = cx.settings().clone();
    change(&mut settings);
    if settings != *cx.settings() {
        cx.update_global::<SettingsStore, _>(|store, _| store.set(settings));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "espx-desktop-settings-{name}-{}",
            std::process::id()
        ));
        fs::remove_dir_all(&dir).ok();
        dir.join(FILE)
    }

    fn unknown(problems: &[Problem]) -> Vec<&str> {
        let mut keys: Vec<&str> = problems
            .iter()
            .filter_map(|problem| {
                if let Problem::UnknownKey(key) = problem {
                    Some(key.as_str())
                } else {
                    None
                }
            })
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn an_empty_file_is_the_defaults() {
        let loaded = parse("");
        assert_eq!(loaded.settings, Settings::default());
        assert!(loaded.problems.is_empty());
        assert!(loaded.writable);
    }

    #[test]
    fn defaults_are_what_the_app_ships_with() {
        let settings = Settings::default();
        assert_eq!(settings.appearance.theme, ThemeMode::System);
        assert_eq!(settings.appearance.light_theme, "Stone");
        assert_eq!(settings.appearance.dark_theme, "Stone");
        assert_eq!(settings.appearance.ui_font_size.rem_size(), px(16.));
        assert!(!settings.appearance.reduce_motion);
        assert_eq!(settings.layout.sidebar, SidebarPosition::Left);
        assert_eq!(sidebar_pixels(settings.layout.sidebar_width), px(208.));
        assert!(settings.layout.status_bar && settings.layout.get_started);
        assert!(settings.layout.reopen_projects);
        assert_eq!(settings.output.max_lines, 4000);
        assert_eq!(settings.output.clock, OutputClock::Elapsed);
        assert_eq!(
            settings.notifications.duration.lifetime(),
            Duration::from_millis(3200)
        );
        assert_eq!(settings.boards.monitor_baud, DEFAULT_BAUD);
        assert!(!settings.boards.all_ports && settings.boards.confirm_erase);
        assert!(settings.toolchain.check_at_launch && settings.agents.status_bar);
        assert!(settings.updates.check_automatically);
        assert!(!settings.recordings.record_runs);
        assert_eq!(settings.recordings.keep().age, None);
        assert_eq!(settings.recordings.keep().bytes, Some(1 << 30));
        assert_eq!(settings.violation(), None);
    }

    #[test]
    fn a_full_file_sets_every_section() {
        let loaded = parse(
            r#"
[appearance]
theme = "dark"
light_theme = "Fern"
dark_theme = "Tide"
ui_font_size = "extra_large"
reduce_motion = true

[layout]
sidebar = "right"
sidebar_width = 260
status_bar = false
get_started = false
reopen_projects = false

[output]
follow = false
clear_on_run = false
timestamps = false
clock = "local"
max_lines = 1000

[notifications]
board_connections = false
board_actions = false
duration = "long"

[toolchain]
check_at_launch = false

[boards]
monitor_baud = 921600
all_ports = true
confirm_erase = false

[recordings]
record_runs = true
keep = "month"
space = "250mb"

[agents]
status_bar = false

[updates]
check_automatically = false
"#,
        );
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let settings = loaded.settings;
        assert_eq!(settings.appearance.theme, ThemeMode::Dark);
        assert_eq!(settings.appearance.light_theme, "Fern");
        assert_eq!(settings.appearance.dark_theme, "Tide");
        assert_eq!(settings.appearance.ui_font_size, UiFontSize::ExtraLarge);
        assert!(settings.appearance.reduce_motion);
        assert_eq!(settings.layout.sidebar, SidebarPosition::Right);
        assert_eq!(settings.layout.sidebar_width, 260);
        assert!(!settings.layout.status_bar && !settings.layout.get_started);
        assert!(!settings.layout.reopen_projects);
        assert!(!settings.output.follow && !settings.output.clear_on_run);
        assert!(!settings.output.timestamps);
        assert_eq!(settings.output.clock, OutputClock::Local);
        assert_eq!(settings.output.max_lines, 1000);
        assert!(!settings.notifications.board_connections);
        assert!(!settings.notifications.board_actions);
        assert_eq!(settings.notifications.duration, ToastDuration::Long);
        assert!(!settings.toolchain.check_at_launch);
        assert_eq!(settings.boards.monitor_baud, 921_600);
        assert!(settings.boards.all_ports && !settings.boards.confirm_erase);
        assert!(!settings.agents.status_bar);
        assert!(!settings.updates.check_automatically);
        assert!(settings.recordings.record_runs);
        assert_eq!(settings.recordings.keep, KeepRecordings::Month);
        assert_eq!(settings.recordings.space, RecordingSpace::Mb250);
        assert_eq!(
            settings.recordings.keep().age,
            Some(Duration::from_hours(30 * 24))
        );
    }

    #[test]
    fn a_sidebar_width_outside_the_range_keeps_the_default() {
        let loaded = parse("[layout]\nsidebar_width = 40\n");
        assert_eq!(loaded.settings.layout.sidebar_width, DEFAULT_SIDEBAR_WIDTH);
        assert!(matches!(
            loaded.problems.as_slice(),
            [Problem::InvalidValue { key, .. }] if key == "layout.sidebar_width"
        ));
    }

    #[test]
    fn the_sidebar_follows_the_pointer_within_its_limits() {
        assert_eq!(sidebar_width_for(px(251.5), px(600.)), 252);
        assert_eq!(
            sidebar_width_for(px(20.), px(600.)),
            *SIDEBAR_WIDTHS.start()
        );
        assert_eq!(
            sidebar_width_for(px(900.), px(2000.)),
            *SIDEBAR_WIDTHS.end()
        );
        assert_eq!(sidebar_width_for(px(900.), px(300.)), 300);
        assert_eq!(
            sidebar_width_for(px(250.), px(100.)),
            *SIDEBAR_WIDTHS.start()
        );
    }

    #[test]
    fn unknown_keys_are_reported_and_the_rest_still_applies() {
        let loaded = parse(
            "[layout]\nsidebar = \"right\"\nsidbar_width = \"wide\"\n\n[editor]\ntab_size = 4\n",
        );
        assert_eq!(loaded.settings.layout.sidebar, SidebarPosition::Right);
        assert_eq!(loaded.settings.layout.sidebar_width, DEFAULT_SIDEBAR_WIDTH);
        assert_eq!(
            loaded.problems,
            vec![
                Problem::UnknownKey("editor".to_string()),
                Problem::UnknownKey("layout.sidbar_width".to_string()),
            ]
        );
        assert!(loaded.problems[1]
            .to_string()
            .contains("key, layout.sidbar_width."));
    }

    #[test]
    fn an_invalid_value_keeps_the_default_for_that_key_only() {
        let loaded = parse(
            "layout = 3\n\n[appearance]\ntheme = \"blue\"\nreduce_motion = true\n\n[output]\nmax_lines = 5\n\n[boards]\nmonitor_baud = \"fast\"\n\n[agents]\nstatus_bar = 1\n",
        );
        let settings = &loaded.settings;
        assert_eq!(settings.appearance.theme, ThemeMode::System);
        assert!(settings.appearance.reduce_motion);
        assert_eq!(settings.output.max_lines, 4000);
        assert_eq!(settings.boards.monitor_baud, DEFAULT_BAUD);
        assert!(settings.agents.status_bar);
        let mut keys: Vec<&str> = loaded
            .problems
            .iter()
            .map(|problem| match problem {
                Problem::InvalidValue { key, .. } => key.as_str(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "agents.status_bar",
                "appearance.theme",
                "boards.monitor_baud",
                "layout",
                "output.max_lines"
            ]
        );
        assert!(loaded.problems.iter().any(|problem| problem
            .to_string()
            .contains("must be between 100 and 20000")));
    }

    #[test]
    fn automatic_update_checks_take_only_a_boolean() {
        let loaded = parse("[updates]\ncheck_automatically = \"daily\"\nchannel = \"beta\"\n");
        assert!(loaded.settings.updates.check_automatically);
        assert_eq!(unknown(&loaded.problems), ["updates.channel"]);
        assert!(loaded.problems.iter().any(|problem| matches!(
            problem,
            Problem::InvalidValue { key, .. } if key == "updates.check_automatically"
        )));
        let off = parse("[updates]\ncheck_automatically = false\n");
        assert!(off.problems.is_empty(), "{:?}", off.problems);
        assert!(!off.settings.updates.check_automatically);
    }

    #[test]
    fn a_syntax_error_is_the_defaults_and_is_never_overwritten() {
        let loaded = parse("[layout\nsidebar = \"right\"");
        assert_eq!(loaded.settings, Settings::default());
        assert!(matches!(loaded.problems.as_slice(), [Problem::Syntax(_)]));
        assert!(!loaded.writable);
    }

    #[test]
    fn settings_round_trip_through_their_text() {
        let mut settings = Settings::default();
        settings.appearance.theme = ThemeMode::Light;
        settings.appearance.ui_font_size = UiFontSize::Small;
        settings.layout.sidebar = SidebarPosition::Right;
        settings.output.max_lines = 10_000;
        settings.notifications.duration = ToastDuration::Short;
        settings.boards.monitor_baud = 460_800;
        let loaded = parse(&text(&settings, &Table::new()));
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.settings, settings);
    }

    #[test]
    fn saving_keeps_keys_this_version_does_not_know() {
        let loaded = parse("[layout]\nsidebar = \"right\"\nfuture = true\n\n[later]\nkey = 1\n");
        let mut settings = loaded.settings.clone();
        settings.layout.status_bar = false;
        let saved = parse(&text(&settings, &loaded.raw));
        assert_eq!(saved.settings, settings);
        assert_eq!(unknown(&saved.problems), ["later", "layout.future"]);
    }

    #[test]
    fn the_store_writes_changes_and_reads_them_back() {
        let path = scratch("store");
        let mut store = SettingsStore::open(path.clone());
        assert_eq!(*store.settings(), Settings::default());
        assert!(!path.exists());
        let mut settings = store.settings().clone();
        settings.layout.sidebar_width = 180;
        settings.boards.all_ports = true;
        store.set(settings.clone());
        assert!(store.problems().is_empty(), "{:?}", store.problems());
        let reopened = SettingsStore::open(path.clone());
        assert_eq!(*reopened.settings(), settings);
        assert!(!path.with_extension("toml.new").exists());
        if let Some(dir) = path.parent() {
            fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn the_store_leaves_a_broken_file_alone() {
        let path = scratch("broken");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(&path, "[layout\n").unwrap();
        let mut store = SettingsStore::open(path.clone());
        let mut settings = store.settings().clone();
        settings.output.follow = false;
        store.set(settings);
        assert!(!store.settings().output.follow);
        assert_eq!(fs::read_to_string(&path).unwrap(), "[layout\n");
        if let Some(dir) = path.parent() {
            fs::remove_dir_all(dir).ok();
        }
    }
}
