//! Nafs-Aql Desktop: a native client for the local Semantic Duo, drawn with GPUI.
//! See `docs/spec/desktop_gpui_spec.md`.

pub mod app;
pub mod chat;
pub mod icons;
pub mod input;
pub mod learn;
pub mod local;
pub mod markdown;
pub mod net;
pub mod pages;
pub mod prefs;
pub mod theme;
#[cfg(feature = "tour")]
pub mod tour;
pub mod ui;

use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};

/// Set up globals and key bindings (shared by the app and the screenshot tool).
pub fn init(cx: &mut App, prefs: &prefs::Prefs) {
    cx.set_global(net::Net::new(prefs.conn.clone()));
    let mut t = theme::Theme::for_pref(prefs.theme, None);
    t.zoom = prefs.zoom;
    cx.set_global(t);
    cx.bind_keys(input::bindings());
    cx.bind_keys(app::bindings());
}

pub fn window_options(cx: &App) -> WindowOptions {
    window_options_at(cx, None)
}

/// The window's options; `saved` is where it was last time (x, y, width, height), used when that place is still
/// on a screen.
pub fn window_options_at(cx: &App, saved: Option<[f32; 4]>) -> WindowOptions {
    let screens: Vec<[f32; 4]> = cx
        .displays()
        .iter()
        .map(|d| {
            let b = d.bounds();
            [
                f32::from(b.origin.x),
                f32::from(b.origin.y),
                f32::from(b.size.width),
                f32::from(b.size.height),
            ]
        })
        .collect();
    let bounds = saved
        .and_then(|s| prefs::restore_bounds(s, &screens))
        .map(|[x, y, w, h]| Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
        .unwrap_or_else(|| Bounds::centered(None, size(px(1280.), px(820.)), cx));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("Nafs-Aql".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(14.))),
        }),
        window_min_size: Some(size(px(prefs::MIN_WINDOW.0), px(prefs::MIN_WINDOW.1))),
        app_id: Some("id.dirac.nafs-aql".into()),
        ..Default::default()
    }
}

pub fn open_main_window(cx: &mut App, prefs: prefs::Prefs) {
    // The tour always gets the same window, so its pictures compare from run to run.
    let saved = prefs
        .window
        .filter(|_| std::env::var_os("NAFS_DESKTOP_TOUR").is_none());
    let opts = window_options_at(cx, saved);
    let opened = cx.open_window(opts, move |window, cx| {
        let ws = cx.new(|cx| app::Workspace::new(window, cx, prefs));
        ws.update(cx, |w, cx| w.refresh_theme(window, cx));
        ws
    });
    #[cfg(feature = "tour")]
    if let Ok(dir) = std::env::var("NAFS_DESKTOP_TOUR") {
        cx.spawn(async move |cx| {
            if let Ok(h) = opened.await {
                cx.update(|cx| tour::start(h, dir.into(), cx));
            }
        })
        .detach();
        return;
    }
    opened.detach();
}

/// Shows the Nafs-Aql icon in the Dock. A bundled app has it from AppIcon.icns; a bare binary (`cargo run`, the tour)
/// would otherwise show the generic "exec" tile. Call on the main thread once the app runs.
pub fn dock_icon() {
    #[cfg(target_os = "macos")]
    {
        use objc2::{AllocAnyThread, MainThreadMarker};
        use objc2_app_kit::{NSApplication, NSImage};
        use objc2_foundation::NSData;
        use std::sync::atomic::Ordering;
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let data = NSData::with_bytes(include_bytes!("../assets/app-icon.png"));
        if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
            // SAFETY: on the main thread (checked above), with a valid image.
            let app = NSApplication::sharedApplication(mtm);
            unsafe { app.setApplicationIconImage(Some(&img)) };
            // Read it back: the tour reports whether the Dock has the icon.
            let set = app
                .applicationIconImage()
                .is_some_and(|i| i.size().width >= 256.0);
            DOCK_ICON.store(set, Ordering::Relaxed);
        }
    }
}

/// Whether `dock_icon` gave the app its icon (read by the desktop tour).
pub static DOCK_ICON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
