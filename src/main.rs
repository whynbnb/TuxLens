//! TuxLens — Linux-only resource viewer with composable custom groups.
//! Built with Rust + GPUI.

#[cfg(not(target_os = "linux"))]
compile_error!(
    "TuxLens 仅支持 Linux：它直接读取 /proc、cgroup 与 Linux 桌面会话信息，不提供 macOS / Windows 版本。"
);

mod app;
mod assets;
mod model;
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

const WINDOW_TITLE: &str = "TuxLens — Linux 资源洞察";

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

        let icon = image::load_from_memory(include_bytes!("../assets/tuxlens.png"))
            .ok()
            .map(|image| Arc::new(image.to_rgba8()));

        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    ..Default::default()
                }),
                app_id: Some("tuxlens".into()),
                focus: true,
                icon,
                window_min_size: Some(size(px(1340.), px(720.))),
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title(WINDOW_TITLE);
                let view = cx.new(|cx| app::TuxLensApp::new(cx));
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
