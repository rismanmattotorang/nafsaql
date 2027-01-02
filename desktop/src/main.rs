//! `nafs-aql-desktop`: the Nafs-Aql desktop app.
// A release build on Windows is a window program: without this a console window opens beside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::{App, Menu, MenuItem, OsAction, QuitMode, SystemMenuType};
use nafs_desktop::{app, init, input, open_main_window, prefs::Prefs, ui::Assets};

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("nafs-aql-desktop {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let prefs = Prefs::load();
    // An installed app starts its own gateway (and the models it finds) when none is running.
    let started =
        nafs_desktop::local::start_if_needed(&prefs.conn.base, &nafs_desktop::prefs::dir());
    if !started.is_empty() {
        eprintln!("nafs-aql-desktop: started {}", started.join(", "));
    }
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            nafs_desktop::dock_icon();
            init(cx, &prefs);
            cx.on_action(|_: &app::Quit, cx| cx.quit());
            cx.on_action(|_: &app::Hide, cx| cx.hide());
            cx.on_action(|_: &app::HideOthers, cx| cx.hide_other_apps());
            cx.on_action(|_: &app::ShowAll, cx| cx.unhide_other_apps());
            cx.on_app_quit(|_| async { nafs_desktop::local::stop_all() })
                .detach();
            cx.set_menus([
                // The menus a Mac app is expected to have, each item with the key it answers to.
                Menu::new("Nafs-Aql").items([
                    MenuItem::action("About Nafs-Aql", app::About),
                    MenuItem::separator(),
                    MenuItem::action("Settings…", app::OpenSettings),
                    MenuItem::separator(),
                    MenuItem::os_submenu("Services", SystemMenuType::Services),
                    MenuItem::separator(),
                    MenuItem::action("Hide Nafs-Aql", app::Hide),
                    MenuItem::action("Hide Others", app::HideOthers),
                    MenuItem::action("Show All", app::ShowAll),
                    MenuItem::separator(),
                    MenuItem::action("Quit Nafs-Aql", app::Quit),
                ]),
                Menu::new("File").items([
                    MenuItem::action("New Chat", app::NewChat),
                    MenuItem::action("Find Chats", app::FindChats),
                    MenuItem::separator(),
                    MenuItem::action("Stop the Answer", app::StopAnswer),
                    MenuItem::action("Check the Connection", app::Reconnect),
                    MenuItem::separator(),
                    MenuItem::action("Close Window", app::CloseWindow),
                ]),
                Menu::new("Edit").items([
                    MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
                    MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
                    MenuItem::separator(),
                    MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
                    MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
                    MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
                    MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
                ]),
                Menu::new("View").items([
                    MenuItem::action("Command Palette", app::CommandPalette),
                    MenuItem::action("Go to the Message Box", app::FocusComposer),
                    MenuItem::separator(),
                    MenuItem::action("Zoom In", app::ZoomIn),
                    MenuItem::action("Zoom Out", app::ZoomOut),
                    MenuItem::action("Actual Size", app::ZoomReset),
                    MenuItem::separator(),
                    MenuItem::action("Light / Dark", app::ToggleTheme),
                ]),
                Menu::new("Go").items([
                    MenuItem::action("Chat", app::GoChat),
                    MenuItem::action("Rooms", app::GoRooms),
                    MenuItem::action("Knowledge", app::GoKnowledge),
                    MenuItem::action("Code", app::GoCode),
                    MenuItem::action("Files", app::GoFiles),
                    MenuItem::action("Learn", app::GoLearn),
                ]),
                Menu::new("Window").items([
                    MenuItem::action("Minimize", app::Minimize),
                    MenuItem::action("Zoom", app::ZoomWindow),
                ]),
                Menu::new("Help").items([
                    MenuItem::action("Keyboard Shortcuts", app::Shortcuts),
                    MenuItem::action("Learn How Nafs-Aql Works", app::GoLearn),
                ]),
            ]);
            open_main_window(cx, prefs.clone());
            cx.activate(true);
        });
}
