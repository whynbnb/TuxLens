//! TuxLens — Linux-only resource viewer with composable custom groups.
//! Built with Rust + GPUI.

#[cfg(not(target_os = "linux"))]
compile_error!(
    "TuxLens 仅支持 Linux：它直接读取 /proc、cgroup 与 Linux 桌面会话信息，不提供 macOS / Windows 版本。"
);

mod about;
mod app;
mod apps;
mod assets;
mod devices;
mod i18n;
mod model;
mod process_ctl;
mod rules;
mod services;
mod settings;
mod settings_window;
mod store;
mod system;
mod text_input;
mod theme;
mod widgets;

use std::sync::Arc;

use gpui::{
    App, AppContext, Bounds, Focusable as _, TaskExt as _, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use gpui_platform::application;

use crate::assets::Assets;

/// Reverse-DNS application ID shared by Wayland `app_id`, X11 `WM_CLASS`,
/// the desktop entry and icon names so desktop environments group windows,
/// launchers and notifications under the same application.
pub(crate) const APP_ID: &str = "me.whynbnb.tuxlens";

/// Window icon shared by the main window and the settings dialog. X11 uses it
/// directly; Wayland desktops pick up the installed `.desktop` icon.
pub(crate) fn window_icon() -> Option<Arc<image::RgbaImage>> {
    image::load_from_memory(include_bytes!("../assets/tuxlens.png"))
        .ok()
        .map(|image| Arc::new(image.to_rgba8()))
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    application().with_assets(Assets).run(|cx: &mut App| {
        app::bind_text_input_keys(cx);

        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        // Load persisted appearance/language preferences and apply them
        // before the first window is created.
        let settings = cx.new(|cx| settings::SettingsController::new(cx));

        let icon = window_icon();
        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(
                        i18n::tr(
                            "TuxLens — Linux 资源洞察",
                            "TuxLens — Linux Resource Insight",
                        )
                        .into(),
                    ),
                    ..Default::default()
                }),
                app_id: Some(APP_ID.into()),
                focus: true,
                icon,
                window_min_size: Some(size(px(640.), px(400.))),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(i18n::tr(
                    "TuxLens — Linux 资源洞察",
                    "TuxLens — Linux Resource Insight",
                ));
                let view = cx.new(|cx| app::TuxLensApp::new(settings, cx));
                // Give keyboard events (Esc to close overlays, Ctrl+C/V in
                // inputs, ...) a deterministic initial focus target.
                window.focus(&view.read(cx).focus_handle(cx), cx);
                view
            },
        )
        .detach_and_log_err(cx);

        cx.activate(true);
    });
}
