use crate::views::{
    BuildProject, CheckToolchain, CleanProject, Dismiss, FlashProject, GoBack, GoForward, Navigate,
    NewProject, OpenFolder, OpenSettings, Page, Quit, RunProject, SelectTheme, StopProject,
    ToggleCommandPalette, ToggleRecord, ToggleSidebar, ToggleTheme,
};
use espx_core::paths;
use espx_core::update;
use espx_desktop::settings::{
    self, KeepRecordings, OutputClock, ProjectsView, RecordingSpace, Settings, SettingsStore,
    SidebarPosition, ThemeMode, ToastDuration, UiFontSize, DEFAULT_SIDEBAR_WIDTH,
};
use espx_desktop::theme::{self, Appearance};
use espx_desktop::ui::FocusToasts;
use gpui::{Action, App, SharedString, Window};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Appearance,
    Layout,
    Output,
    Notifications,
    Toolchain,
    Boards,
    Recordings,
    Agents,
    KeyBindings,
    About,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Category::Appearance,
        Category::Layout,
        Category::Output,
        Category::Notifications,
        Category::Toolchain,
        Category::Boards,
        Category::Recordings,
        Category::Agents,
        Category::KeyBindings,
        Category::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Category::Appearance => "Appearance",
            Category::Layout => "Layout",
            Category::Output => "Output",
            Category::Notifications => "Notifications",
            Category::Toolchain => "Toolchain",
            Category::Boards => "Boards",
            Category::Recordings => "Recordings",
            Category::Agents => "AI agents",
            Category::KeyBindings => "Key bindings",
            Category::About => "About",
        }
    }
}

pub struct Field<T> {
    pub get: fn(&Settings) -> T,
    pub set: fn(&mut Settings, T),
}

impl<T> Clone for Field<T> {
    fn clone(&self) -> Field<T> {
        *self
    }
}

impl<T> Copy for Field<T> {}

pub trait SelectField {
    fn current(&self, settings: &Settings) -> SharedString;
    fn options(&self, settings: &Settings) -> Vec<(SharedString, bool)>;
    fn choose(&self, index: usize, settings: &mut Settings);
}

struct Presets<T: 'static> {
    field: Field<T>,
    values: &'static [T],
    label: fn(T) -> String,
}

impl<T: Copy + PartialEq> SelectField for Presets<T> {
    fn current(&self, settings: &Settings) -> SharedString {
        (self.label)((self.field.get)(settings)).into()
    }

    fn options(&self, settings: &Settings) -> Vec<(SharedString, bool)> {
        let current = (self.field.get)(settings);
        self.values
            .iter()
            .map(|value| ((self.label)(*value).into(), *value == current))
            .collect()
    }

    fn choose(&self, index: usize, settings: &mut Settings) {
        if let Some(value) = self.values.get(index) {
            (self.field.set)(settings, *value);
        }
    }
}

pub enum Control {
    Switch(Field<bool>),
    Select(Rc<dyn SelectField>),
    Theme(Appearance),
    Button {
        label: &'static str,
        run: fn(&mut Window, &mut App),
    },
    Value(fn() -> String),
    Path(fn(&App) -> PathBuf),
    Link(&'static str),
    Keys(fn() -> Box<dyn Action>),
    Updates,
    CommandLineTool,
}

pub struct SettingItem {
    pub category: Category,
    pub title: &'static str,
    pub description: &'static str,
    pub control: Control,
}

impl SettingItem {
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.title.to_lowercase().contains(query)
            || self.description.to_lowercase().contains(query)
    }
}

fn item(
    category: Category,
    title: &'static str,
    description: &'static str,
    control: Control,
) -> SettingItem {
    SettingItem {
        category,
        title,
        description,
        control,
    }
}

fn presets<T: Copy + PartialEq + 'static>(
    get: fn(&Settings) -> T,
    set: fn(&mut Settings, T),
    values: &'static [T],
    label: fn(T) -> String,
) -> Control {
    Control::Select(Rc::new(Presets {
        field: Field { get, set },
        values,
        label,
    }))
}

fn switch(get: fn(&Settings) -> bool, set: fn(&mut Settings, bool)) -> Control {
    Control::Switch(Field { get, set })
}

fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn theme_label(mode: ThemeMode) -> String {
    match mode {
        ThemeMode::System => "Follow system",
        ThemeMode::Light => "Light",
        ThemeMode::Dark => "Dark",
    }
    .to_string()
}

fn font_size_label(size: UiFontSize) -> String {
    let name = match size {
        UiFontSize::Small => "Small",
        UiFontSize::Default => "Default",
        UiFontSize::Large => "Large",
        UiFontSize::ExtraLarge => "Extra large",
    };
    format!("{name} · {} px", size.text_size())
}

fn sidebar_label(position: SidebarPosition) -> String {
    match position {
        SidebarPosition::Left => "Left",
        SidebarPosition::Right => "Right",
    }
    .to_string()
}

fn projects_view_label(view: ProjectsView) -> String {
    match view {
        ProjectsView::List => "List",
        ProjectsView::Grid => "Grid",
    }
    .to_string()
}

fn reset_sidebar_width(_: &mut Window, cx: &mut App) {
    settings::update(cx, |settings| {
        settings.layout.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
    });
}

fn clock_label(clock: OutputClock) -> String {
    match clock {
        OutputClock::Elapsed => "Since start · 00:12.3",
        OutputClock::Local => "Time of day · 14:03:27.4",
    }
    .to_string()
}

fn duration_label(duration: ToastDuration) -> String {
    let name = match duration {
        ToastDuration::Short => "Short",
        ToastDuration::Default => "Default",
        ToastDuration::Long => "Long",
    };
    format!("{name} · {:.1} s", duration.lifetime().as_secs_f32())
}

fn lines_label(lines: usize) -> String {
    format!("{} lines", grouped(lines))
}

fn baud_label(baud: u32) -> String {
    format!("{} baud", grouped(baud as usize))
}

fn check_toolchain(_: &mut Window, cx: &mut App) {
    super::dispatch_to_workspace(Box::new(CheckToolchain), false, cx);
}

fn show_toolchain(_: &mut Window, cx: &mut App) {
    super::dispatch_to_workspace(
        Box::new(Navigate {
            page: Page::Toolchain,
        }),
        true,
        cx,
    );
}

fn show_themes(_: &mut Window, cx: &mut App) {
    let folder = theme::folder();
    if fs::create_dir_all(&folder).is_ok() {
        cx.reveal_path(&folder);
    }
}

fn show_agents(_: &mut Window, cx: &mut App) {
    super::dispatch_to_workspace(Box::new(Navigate { page: Page::Agents }), true, cx);
}

fn appearance() -> Vec<SettingItem> {
    vec![
        item(
            Category::Appearance,
            "Mode",
            "Light, dark, or follow the system.",
            presets(
                |settings| settings.appearance.theme,
                |settings, theme| settings.appearance.theme = theme,
                &[ThemeMode::System, ThemeMode::Light, ThemeMode::Dark],
                theme_label,
            ),
        ),
        item(
            Category::Appearance,
            "Light theme",
            "The theme in light mode.",
            Control::Theme(Appearance::Light),
        ),
        item(
            Category::Appearance,
            "Dark theme",
            "The theme in dark mode.",
            Control::Theme(Appearance::Dark),
        ),
        item(
            Category::Appearance,
            "Your own themes",
            "Each TOML file in this folder adds a theme to the lists.",
            Control::Button {
                label: "Show folder",
                run: show_themes,
            },
        ),
        item(
            Category::Appearance,
            "UI font size",
            "Text size in every espx window.",
            presets(
                |settings| settings.appearance.ui_font_size,
                |settings, size| settings.appearance.ui_font_size = size,
                &[
                    UiFontSize::Small,
                    UiFontSize::Default,
                    UiFontSize::Large,
                    UiFontSize::ExtraLarge,
                ],
                font_size_label,
            ),
        ),
        item(
            Category::Appearance,
            "Reduce motion",
            "Stop spinners and other animation.",
            switch(
                |settings| settings.appearance.reduce_motion,
                |settings, on| settings.appearance.reduce_motion = on,
            ),
        ),
    ]
}

fn layout() -> Vec<SettingItem> {
    vec![
        item(
            Category::Layout,
            "Sidebar position",
            "Which side the sidebar sits on.",
            presets(
                |settings| settings.layout.sidebar,
                |settings, position| settings.layout.sidebar = position,
                &[SidebarPosition::Left, SidebarPosition::Right],
                sidebar_label,
            ),
        ),
        item(
            Category::Layout,
            "Sidebar width",
            "Drag its edge to resize, double-click to reset.",
            Control::Button {
                label: "Reset",
                run: reset_sidebar_width,
            },
        ),
        item(
            Category::Layout,
            "Status bar",
            "Toolchain, problems, board and agent at the bottom.",
            switch(
                |settings| settings.layout.status_bar,
                |settings, on| settings.layout.status_bar = on,
            ),
        ),
        item(
            Category::Layout,
            "Get started guide",
            "The setup checklist on Home.",
            switch(
                |settings| settings.layout.get_started,
                |settings, on| settings.layout.get_started = on,
            ),
        ),
        item(
            Category::Layout,
            "Projects on Home",
            "Show open projects as a list or as cards.",
            presets(
                |settings| settings.layout.projects_view,
                |settings, view| settings.layout.projects_view = view,
                &[ProjectsView::List, ProjectsView::Grid],
                projects_view_label,
            ),
        ),
        item(
            Category::Layout,
            "Reopen projects at launch",
            "Open the projects that were open when espx quit.",
            switch(
                |settings| settings.layout.reopen_projects,
                |settings, on| settings.layout.reopen_projects = on,
            ),
        ),
    ]
}

fn output() -> Vec<SettingItem> {
    vec![
        item(
            Category::Output,
            "Follow output",
            "Keep the newest line in view while the board prints.",
            switch(
                |settings| settings.output.follow,
                |settings, on| settings.output.follow = on,
            ),
        ),
        item(
            Category::Output,
            "Clear output on each run",
            "Start every run with empty output.",
            switch(
                |settings| settings.output.clear_on_run,
                |settings, on| settings.output.clear_on_run = on,
            ),
        ),
        item(
            Category::Output,
            "Timestamps",
            "A time on every line.",
            switch(
                |settings| settings.output.timestamps,
                |settings, on| settings.output.timestamps = on,
            ),
        ),
        item(
            Category::Output,
            "Timestamp clock",
            "Time since the output started, or the time of day on this Mac.",
            presets(
                |settings| settings.output.clock,
                |settings, clock| settings.output.clock = clock,
                &[OutputClock::Elapsed, OutputClock::Local],
                clock_label,
            ),
        ),
        item(
            Category::Output,
            "Lines kept",
            "Older lines are dropped past this many.",
            presets(
                |settings| settings.output.max_lines,
                |settings, lines| settings.output.max_lines = lines,
                &[1000, 2000, 4000, 10_000, 20_000],
                lines_label,
            ),
        ),
    ]
}

fn notifications() -> Vec<SettingItem> {
    vec![
        item(
            Category::Notifications,
            "Board plugged in or unplugged",
            "A toast when a board appears or goes away.",
            switch(
                |settings| settings.notifications.board_connections,
                |settings, on| settings.notifications.board_connections = on,
            ),
        ),
        item(
            Category::Notifications,
            "Reset and erase results",
            "A toast when a reset or erase finishes.",
            switch(
                |settings| settings.notifications.board_actions,
                |settings, on| settings.notifications.board_actions = on,
            ),
        ),
        item(
            Category::Notifications,
            "Toast duration",
            "How long a toast stays on screen.",
            presets(
                |settings| settings.notifications.duration,
                |settings, duration| settings.notifications.duration = duration,
                &[
                    ToastDuration::Short,
                    ToastDuration::Default,
                    ToastDuration::Long,
                ],
                duration_label,
            ),
        ),
    ]
}

fn toolchain() -> Vec<SettingItem> {
    vec![
        item(
            Category::Toolchain,
            "Check at launch",
            "Check the installed tools when espx starts.",
            switch(
                |settings| settings.toolchain.check_at_launch,
                |settings, on| settings.toolchain.check_at_launch = on,
            ),
        ),
        item(
            Category::Toolchain,
            "Check the toolchain",
            "Check again now, for example after installing Rust.",
            Control::Button {
                label: "Check now",
                run: check_toolchain,
            },
        ),
        item(
            Category::Toolchain,
            "Installed tools",
            "Every tool espx found, and what is missing.",
            Control::Button {
                label: "Show",
                run: show_toolchain,
            },
        ),
    ]
}

fn boards() -> Vec<SettingItem> {
    vec![
        item(
            Category::Boards,
            "Monitor speed",
            "Match the firmware's UART. Native USB ignores it.",
            presets(
                |settings| settings.boards.monitor_baud,
                |settings, baud| settings.boards.monitor_baud = baud,
                &[9600, 57_600, 115_200, 230_400, 460_800, 921_600],
                baud_label,
            ),
        ),
        item(
            Category::Boards,
            "Show every serial port",
            "Also list Bluetooth and other non-ESP32 ports.",
            switch(
                |settings| settings.boards.all_ports,
                |settings, on| settings.boards.all_ports = on,
            ),
        ),
        item(
            Category::Boards,
            "Confirm before erasing",
            "Ask before erasing a board's flash.",
            switch(
                |settings| settings.boards.confirm_erase,
                |settings, on| settings.boards.confirm_erase = on,
            ),
        ),
    ]
}

fn keep_label(keep: KeepRecordings) -> String {
    match keep {
        KeepRecordings::Forever => "Never",
        KeepRecordings::ThreeMonths => "After 3 months",
        KeepRecordings::Month => "After a month",
        KeepRecordings::Week => "After a week",
    }
    .to_string()
}

fn space_label(space: RecordingSpace) -> String {
    match space {
        RecordingSpace::Unlimited => "No limit",
        RecordingSpace::Mb250 => "250 MB",
        RecordingSpace::Gb1 => "1 GB",
        RecordingSpace::Gb5 => "5 GB",
    }
    .to_string()
}

fn show_recordings(_: &mut Window, cx: &mut App) {
    super::dispatch_to_workspace(
        Box::new(Navigate {
            page: Page::Recordings,
        }),
        true,
        cx,
    );
}

fn recordings() -> Vec<SettingItem> {
    vec![
        item(
            Category::Recordings,
            "Record every run",
            "Each run records from its first boot until you stop it.",
            switch(
                |settings| settings.recordings.record_runs,
                |settings, on| settings.recordings.record_runs = on,
            ),
        ),
        item(
            Category::Recordings,
            "Delete old recordings",
            "Recordings you have named are always kept.",
            presets(
                |settings| settings.recordings.keep,
                |settings, keep| settings.recordings.keep = keep,
                &[
                    KeepRecordings::Forever,
                    KeepRecordings::ThreeMonths,
                    KeepRecordings::Month,
                    KeepRecordings::Week,
                ],
                keep_label,
            ),
        ),
        item(
            Category::Recordings,
            "Space for recordings",
            "Past this, the oldest unnamed recordings are deleted.",
            presets(
                |settings| settings.recordings.space,
                |settings, space| settings.recordings.space = space,
                &[
                    RecordingSpace::Mb250,
                    RecordingSpace::Gb1,
                    RecordingSpace::Gb5,
                    RecordingSpace::Unlimited,
                ],
                space_label,
            ),
        ),
        item(
            Category::Recordings,
            "Recordings folder",
            "One folder per board, one file per recording.",
            Control::Path(|_| paths::sessions()),
        ),
        item(
            Category::Recordings,
            "All recordings",
            "Play, rename and delete them.",
            Control::Button {
                label: "Show",
                run: show_recordings,
            },
        ),
    ]
}

fn agents() -> Vec<SettingItem> {
    vec![
        item(
            Category::Agents,
            "Agent activity in the status bar",
            "Which agent called espx last, and when.",
            switch(
                |settings| settings.agents.status_bar,
                |settings, on| settings.agents.status_bar = on,
            ),
        ),
        item(
            Category::Agents,
            "Connect an agent",
            "Let Claude Code, Codex or Cursor use espx.",
            Control::Button {
                label: "Show",
                run: show_agents,
            },
        ),
    ]
}

fn keys(
    title: &'static str,
    description: &'static str,
    action: fn() -> Box<dyn Action>,
) -> SettingItem {
    item(
        Category::KeyBindings,
        title,
        description,
        Control::Keys(action),
    )
}

fn key_bindings() -> Vec<SettingItem> {
    vec![
        keys(
            "Command palette",
            "Search every command the app can run now.",
            || Box::new(ToggleCommandPalette),
        ),
        keys(
            "Run the project",
            "Build, flash and watch the project on its board.",
            || Box::new(RunProject),
        ),
        keys(
            "Build the project",
            "Compile it and show the problems and the image size, nothing else.",
            || Box::new(BuildProject),
        ),
        keys(
            "Flash the project",
            "Build it and write it to its board without watching the output.",
            || Box::new(FlashProject),
        ),
        keys(
            "Clean the project",
            "Remove its build artifacts with cargo clean.",
            || Box::new(CleanProject),
        ),
        keys(
            "Stop the project",
            "Stop the build or the monitor that is running.",
            || Box::new(StopProject),
        ),
        keys(
            "Record",
            "Start or stop recording the board on this page.",
            || Box::new(ToggleRecord),
        ),
        keys("New project", "Create a project with esp-generate.", || {
            Box::new(NewProject)
        }),
        keys(
            "Open folder",
            "Open a project folder that has a Cargo.toml.",
            || Box::new(OpenFolder),
        ),
        keys("Go back", "Return to the page you were on before.", || {
            Box::new(GoBack)
        }),
        keys("Go forward", "Go forward again after going back.", || {
            Box::new(GoForward)
        }),
        keys(
            "Show or hide the sidebar",
            "Make room for the page.",
            || Box::new(ToggleSidebar),
        ),
        keys(
            "Light or dark mode",
            "Switch to the other appearance.",
            || Box::new(ToggleTheme),
        ),
        keys(
            "Select a theme",
            "Preview each theme as you move through the list. Return keeps it, Escape goes back.",
            || Box::new(SelectTheme),
        ),
        keys("Settings", "Open this window.", || Box::new(OpenSettings)),
        keys(
            "Close",
            "Close a popover, a dialog or the command palette.",
            || Box::new(Dismiss),
        ),
        keys(
            "Notifications",
            "Move focus to the notifications and back. Escape closes the focused one, Tab reaches its buttons.",
            || Box::new(FocusToasts),
        ),
        keys("Quit espx", "Stop every run and close the app.", || {
            Box::new(Quit)
        }),
    ]
}

fn about() -> Vec<SettingItem> {
    vec![
        item(
            Category::About,
            "Version",
            "The espx core this app runs on.",
            Control::Value(|| update::current_version().to_string()),
        ),
        item(
            Category::About,
            "Updates",
            "New releases are downloaded and installed in the background. A restart finishes the update.",
            Control::Updates,
        ),
        item(
            Category::About,
            "Check for updates automatically",
            "Once a day, while espx is open.",
            switch(
                |settings| settings.updates.check_automatically,
                |settings, on| settings.updates.check_automatically = on,
            ),
        ),
        item(
            Category::About,
            "Command line tool",
            "Puts the espx inside this app in ~/.espx/bin for terminals and agents. It updates with the app.",
            Control::CommandLineTool,
        ),
        item(
            Category::About,
            "Settings file",
            "Where these settings are saved.",
            Control::Path(|cx| cx.global::<SettingsStore>().path().to_path_buf()),
        ),
        item(
            Category::About,
            "espx home",
            "Tools, board names and sessions. ESPX_HOME moves it.",
            Control::Path(|_| paths::home()),
        ),
        item(
            Category::About,
            "Agent log",
            "Every call an agent made, one JSON line each.",
            Control::Path(|_| paths::agent_log()),
        ),
        item(
            Category::About,
            "Source code",
            "github.com/arc1hq/espx",
            Control::Link("https://github.com/arc1hq/espx"),
        ),
        item(
            Category::About,
            "esp-hal documentation",
            "The API reference for esp-hal.",
            Control::Link("https://docs.rs/esp-hal"),
        ),
        item(
            Category::About,
            "The Rust on ESP Book",
            "Espressif's guide to bare-metal Rust on ESP32.",
            Control::Link("https://docs.espressif.com/projects/rust/book/"),
        ),
    ]
}

pub fn items() -> Vec<SettingItem> {
    [
        appearance(),
        layout(),
        output(),
        notifications(),
        toolchain(),
        boards(),
        recordings(),
        agents(),
        key_bindings(),
        about(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_settings_and_titles_are_unique() {
        let items = items();
        for category in Category::ALL {
            assert!(
                items.iter().any(|item| item.category == category),
                "{} is empty",
                category.title()
            );
        }
        let mut titles: Vec<&str> = items.iter().map(|item| item.title).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), items.len());
    }

    #[test]
    fn search_matches_title_and_description_case_insensitively() {
        let items = items();
        let found = |query: &str| -> Vec<&str> {
            items
                .iter()
                .filter(|item| item.matches(query))
                .map(|item| item.title)
                .collect()
        };
        assert_eq!(found("reduce"), ["Reduce motion"]);
        assert_eq!(found("bluetooth"), ["Show every serial port"]);
        assert_eq!(
            found(""),
            items.iter().map(|item| item.title).collect::<Vec<_>>()
        );
        assert!(found("no such setting").is_empty());
    }

    #[test]
    fn presets_read_and_write_their_field() {
        let field = Presets {
            field: Field {
                get: |settings: &Settings| settings.output.max_lines,
                set: |settings: &mut Settings, lines| settings.output.max_lines = lines,
            },
            values: &[1000, 4000],
            label: lines_label,
        };
        let mut settings = Settings::default();
        assert_eq!(field.current(&settings), "4,000 lines");
        assert_eq!(
            field.options(&settings),
            [
                (SharedString::from("1,000 lines"), false),
                (SharedString::from("4,000 lines"), true)
            ]
        );
        field.choose(0, &mut settings);
        assert_eq!(settings.output.max_lines, 1000);
        field.choose(9, &mut settings);
        assert_eq!(settings.output.max_lines, 1000);
    }

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(9600), "9,600");
        assert_eq!(grouped(921_600), "921,600");
        assert_eq!(grouped(100), "100");
        assert_eq!(grouped(20_000), "20,000");
    }
}
