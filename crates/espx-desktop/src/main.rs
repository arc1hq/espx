mod connections;
mod console;
mod creation;
mod fuzzy;
mod live;
mod monitor;
mod session;
mod settings;
mod settings_ui;
mod state;
mod store;
mod stream;
mod theme;
mod ui;
mod views;

use gpui::{
    point, px, size, App, AppContext, Application, Bounds, KeyBinding, Menu, MenuItem,
    TitlebarOptions, WindowBounds, WindowOptions,
};
use std::io::Write;
use views::{
    CheckToolchain, Dismiss, InstallToolchain, NewProject, OpenFolder, OpenSettings, Quit,
    RunProject, ShowGallery, StopProject, ToggleCommandPalette, ToggleSidebar, ToggleTheme,
    Workspace,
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
        window_min_size: Some(size(px(640.), px(420.))),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        cx.new(|cx| Workspace::new(window, cx))
    })?;
    Ok(())
}

fn main() {
    Application::new()
        .with_assets(ui::Assets)
        .run(|cx: &mut App| {
            settings::init(cx);
            theme::init(cx.window_appearance(), cx);
            ui::bind_input_keys(cx);
            ui::bind_picker_keys(cx);
            ui::bind_menu_keys(cx);
            settings_ui::bind_keys(cx);
            views::bind_board_keys(cx);
            views::bind_new_project_keys(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(|_: &ToggleTheme, cx| theme::toggle(cx));
            cx.on_action(|_: &OpenSettings, cx| {
                if let Err(error) = settings_ui::open(cx) {
                    writeln!(
                        std::io::stderr(),
                        "error: could not open the settings window: {error}"
                    )
                    .ok();
                }
            });
            cx.bind_keys([
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("cmd-b", ToggleSidebar, None),
                KeyBinding::new("cmd-shift-d", ToggleTheme, None),
                KeyBinding::new("cmd-n", NewProject, None),
                KeyBinding::new("cmd-o", OpenFolder, None),
                KeyBinding::new("cmd-r", RunProject, None),
                KeyBinding::new("cmd-.", StopProject, None),
                KeyBinding::new("cmd-k", ToggleCommandPalette, None),
                KeyBinding::new("cmd-shift-p", ToggleCommandPalette, None),
                KeyBinding::new("escape", Dismiss, Some("Workspace")),
            ]);
            cx.set_menus(vec![
                Menu {
                    name: "espx".into(),
                    items: vec![
                        MenuItem::action("Settings…", OpenSettings),
                        MenuItem::separator(),
                        MenuItem::action("Quit espx", Quit),
                    ],
                },
                Menu {
                    name: "File".into(),
                    items: vec![
                        MenuItem::action("New Project…", NewProject),
                        MenuItem::action("Open Folder…", OpenFolder),
                    ],
                },
                Menu {
                    name: "View".into(),
                    items: vec![
                        MenuItem::action("Command Palette", ToggleCommandPalette),
                        MenuItem::separator(),
                        MenuItem::action("Toggle Sidebar", ToggleSidebar),
                        MenuItem::action("Toggle Dark Mode", ToggleTheme),
                        MenuItem::separator(),
                        MenuItem::action("Check Toolchain Again", CheckToolchain),
                        MenuItem::action("Install Toolchain", InstallToolchain),
                        MenuItem::action("Component Gallery", ShowGallery),
                    ],
                },
            ]);
            cx.on_window_closed(|cx| {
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
