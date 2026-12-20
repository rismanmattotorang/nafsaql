//! `nafs-aql-desktop`: the Nafs-Aql desktop app.

use gpui::{App, Menu, MenuItem, QuitMode};
use nafs_desktop::{app, init, open_main_window, prefs::Prefs, ui::Assets};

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
            cx.on_app_quit(|_| async { nafs_desktop::local::stop_all() })
                .detach();
            cx.set_menus([
                Menu::new("Nafs-Aql").items([
                    MenuItem::action("Settings…", app::OpenSettings),
                    MenuItem::separator(),
                    MenuItem::action("Quit Nafs-Aql", app::Quit),
                ]),
                Menu::new("File").items([
                    MenuItem::action("New Chat", app::NewChat),
                    MenuItem::action("Find Chats", app::FindChats),
                ]),
                Menu::new("View").items([
                    MenuItem::action("Command Palette", app::CommandPalette),
                    MenuItem::action("Zoom In", app::ZoomIn),
                    MenuItem::action("Zoom Out", app::ZoomOut),
                    MenuItem::action("Actual Size", app::ZoomReset),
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
            ]);
            open_main_window(cx, prefs.clone());
            cx.activate(true);
        });
}
