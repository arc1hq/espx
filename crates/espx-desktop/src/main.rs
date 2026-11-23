#![cfg_attr(windows, windows_subsystem = "windows")]

mod connections;
mod console;
mod creation;
mod history;
mod live;
mod monitor;
mod replay;
mod session;
mod settings_ui;
mod state;
mod store;
mod stream;
mod updater;
mod views;
mod watcher;
mod wording;

use espx_core::exec;
use espx_desktop::{primary, settings, theme, ui};
use gpui::{
    point, px, size, App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions,
    WindowBounds, WindowOptions,
};
use std::io::Write;
use updater::{Trigger, Updater};
use views::{
    BuildProject, CheckForUpdates, CheckToolchain, CleanProject, Dismiss, FlashProject, GoBack,
    GoForward, InstallCommandLineTool, InstallToolchain, Navigate, NewProject, OpenFolder,
    OpenRecording, OpenSettings, Page, Quit, RestartToUpdate, RunAndRecord, RunProject,
    SelectTheme, ShowKeyBindings, ShowRecordingSettings, StopProject, ToggleCommandPalette,
    ToggleRecord, ToggleSidebar, ToggleTheme, Workspace,
};

const BACK: &str = if cfg!(target_os = "macos") {
    "cmd-left"
} else {
    "alt-left"
};

const FORWARD: &str = if cfg!(target_os = "macos") {
    "cmd-right"
} else {
    "alt-right"
};

fn open(cx: &mut App) -> gpui::Result<()> {
    let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("espx".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(14.))),
        }),
        window_min_size: Some(size(px(720.), px(480.))),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| Workspace::new(window, cx))
    })?;
    Ok(())
}

fn app_menu() -> Menu {
    let mut items = vec![MenuItem::action("Check for Updates…", CheckForUpdates)];
    if !cfg!(windows) {
        items.push(MenuItem::action(
            "Install Command Line Tool",
            InstallCommandLineTool,
        ));
    }
    items.extend([
        MenuItem::separator(),
        MenuItem::action("Settings…", OpenSettings),
        MenuItem::action("Key Bindings", ShowKeyBindings),
        MenuItem::separator(),
        MenuItem::action("Quit espx", Quit),
    ]);
    Menu {
        name: "espx".into(),
        disabled: false,
        items,
    }
}

fn view_menu() -> Menu {
    let items = vec![
        MenuItem::action("Command Palette", ToggleCommandPalette),
        MenuItem::separator(),
        MenuItem::action("Toggle Sidebar", ToggleSidebar),
        MenuItem::action("Toggle Dark Mode", ToggleTheme),
        MenuItem::action("Select Theme…", SelectTheme),
        MenuItem::separator(),
        MenuItem::action("Check Toolchain Again", CheckToolchain),
        MenuItem::action("Install Toolchain", InstallToolchain),
    ];
    Menu {
        name: "View".into(),
        disabled: false,
        items,
    }
}

fn report(opened: gpui::Result<()>) {
    if let Err(error) = opened {
        writeln!(
            std::io::stderr(),
            "error: could not open the settings window: {error}"
        )
        .ok();
    }
}

fn project_menu() -> Menu {
    let items = vec![
        MenuItem::action("Run", RunProject),
        MenuItem::action("Stop", StopProject),
        MenuItem::separator(),
        MenuItem::action("Run and Record", RunAndRecord),
        MenuItem::action("Record or Stop Recording", ToggleRecord),
        MenuItem::separator(),
        MenuItem::action("Build", BuildProject),
        MenuItem::action("Flash", FlashProject),
        MenuItem::action("Clean", CleanProject),
    ];
    Menu {
        name: "Project".into(),
        disabled: false,
        items,
    }
}

fn go_menu() -> Menu {
    let items = vec![
        MenuItem::action("Back", GoBack),
        MenuItem::action("Forward", GoForward),
        MenuItem::separator(),
        MenuItem::action("Home", Navigate { page: Page::Home }),
        MenuItem::action(
            "Toolchain",
            Navigate {
                page: Page::Toolchain,
            },
        ),
        MenuItem::action("AI Agents", Navigate { page: Page::Agents }),
        MenuItem::action(
            "Recordings",
            Navigate {
                page: Page::Recordings,
            },
        ),
        MenuItem::action("Memory", Navigate { page: Page::Memory }),
    ];
    Menu {
        name: "Go".into(),
        disabled: false,
        items,
    }
}

fn on_updater(cx: &mut App, change: impl FnOnce(&mut Updater, &mut gpui::Context<Updater>)) {
    if let Some(updater) = Updater::global(cx) {
        updater.update(cx, change);
    }
}

fn main() {
    exec::hide_console_windows();
    gpui_platform::application()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            settings::init(cx);
            theme::init(cx.window_appearance(), cx);
            updater::init(cx);
            ui::bind_input_keys(cx);
            ui::bind_picker_keys(cx);
            ui::bind_menu_keys(cx);
            ui::bind_menu_bar_keys(cx);
            ui::bind_toast_keys(cx);
            settings_ui::bind_keys(cx);
            views::bind_board_keys(cx);
            views::bind_recording_keys(cx);
            views::bind_new_project_keys(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(|_: &ToggleTheme, cx| theme::toggle(cx));
            cx.on_action(|_: &OpenSettings, cx| {
                cx.defer(|cx| report(settings_ui::open(cx)));
            });
            cx.on_action(|_: &ShowRecordingSettings, cx| {
                cx.defer(|cx| report(settings_ui::open_recordings(cx)));
            });
            cx.on_action(|_: &ShowKeyBindings, cx| {
                cx.defer(|cx| report(settings_ui::open_key_bindings(cx)));
            });
            cx.on_action(|_: &CheckForUpdates, cx| {
                on_updater(cx, |updater, cx| updater.check(Trigger::Manual, cx));
            });
            cx.on_action(|_: &RestartToUpdate, cx| on_updater(cx, Updater::restart));
            cx.on_action(|_: &InstallCommandLineTool, cx| on_updater(cx, Updater::link_cli));
            cx.bind_keys([
                KeyBinding::new(primary!("q"), Quit, None),
                KeyBinding::new(primary!("b"), ToggleSidebar, None),
                KeyBinding::new(primary!("shift-d"), ToggleTheme, None),
                KeyBinding::new(primary!("shift-t"), SelectTheme, None),
                KeyBinding::new(primary!("n"), NewProject, None),
                KeyBinding::new(primary!("o"), OpenFolder, None),
                KeyBinding::new(primary!("r"), RunProject, None),
                KeyBinding::new(primary!("."), StopProject, None),
                KeyBinding::new(primary!("shift-b"), BuildProject, None),
                KeyBinding::new(primary!("u"), FlashProject, None),
                KeyBinding::new(primary!("shift-k"), CleanProject, None),
                KeyBinding::new(primary!("shift-r"), ToggleRecord, None),
                KeyBinding::new(primary!("shift-p"), ToggleCommandPalette, None),
                KeyBinding::new(primary!("k"), ToggleCommandPalette, None),
                KeyBinding::new(BACK, GoBack, Some("Workspace")),
                KeyBinding::new(primary!("["), GoBack, Some("Workspace")),
                KeyBinding::new(FORWARD, GoForward, Some("Workspace")),
                KeyBinding::new(primary!("]"), GoForward, Some("Workspace")),
                KeyBinding::new("escape", Dismiss, Some("Workspace")),
            ]);
            cx.set_menus(vec![
                app_menu(),
                Menu {
                    name: "File".into(),
                    disabled: false,
                    items: vec![
                        MenuItem::action("New Project…", NewProject),
                        MenuItem::action("Open Folder…", OpenFolder),
                        MenuItem::action("Open Recording…", OpenRecording),
                    ],
                },
                view_menu(),
                project_menu(),
                go_menu(),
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
                    "error: could not open the espx window: {error}"
                )
                .ok();
                cx.quit();
            }
            cx.activate(true);
        });
}
