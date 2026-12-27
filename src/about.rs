//! Standalone About window: version, project information, feature summary and
//! the upstream repository link. Opened from the version chip in the bottom
//! left of the settings window.

use std::path::Path;
use std::process::{Command, Stdio};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, IntoElement, ParentElement, Pixels, Render, Styled, Subscription, Task, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px,
    size,
};

use crate::i18n;
use crate::settings::SettingsController;
use crate::tf;
use crate::theme;
use crate::widgets::*;

/// User-facing two-component version, kept in sync with `Cargo.toml`.
pub const VERSION: &str = "0.1";
pub const UPSTREAM_URL: &str = "https://github.com/whynbnb/TuxLens";
pub const AUTHOR: &str = "0x574859";
pub const LICENSE: &str = "MIT";

struct Notice {
    text: String,
    color: Hsla,
}

pub struct AboutWindow {
    focus_handle: FocusHandle,
    notice: Option<Notice>,
    _subscription: Subscription,
}

/// Open the standalone About dialog centered over `parent`. Shared by the
/// settings window and the debug screenshot hook.
pub fn open_about_window(
    controller: Entity<SettingsController>,
    parent: Bounds<Pixels>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<AboutWindow>>> {
    let dialog_width = 640.0f32;
    let dialog_height = 770.0f32;
    let left = parent.origin.x + px(((parent.size.width.as_f32() - dialog_width) / 2.0).max(24.0));
    let top = parent.origin.y + px(((parent.size.height.as_f32() - dialog_height) / 2.0).max(24.0));
    let bounds = Bounds::new(point(left, top), size(px(dialog_width), px(dialog_height)));

    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(i18n::tr("关于 TuxLens", "About TuxLens").into()),
                ..Default::default()
            }),
            kind: WindowKind::Dialog,
            is_resizable: false,
            is_minimizable: false,
            app_id: Some(crate::APP_ID.into()),
            focus: true,
            icon: crate::window_icon(),
            window_min_size: Some(size(px(600.), px(660.))),
            ..Default::default()
        },
        move |window, cx| {
            window.set_window_title(i18n::tr("关于 TuxLens", "About TuxLens"));
            let view = cx.new(|cx| AboutWindow::new(controller.clone(), cx));
            window.focus(&view.read(cx).focus_handle(cx), cx);
            view
        },
    )
}

impl AboutWindow {
    pub fn new(controller: Entity<SettingsController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |_, _, cx| cx.notify());
        Self {
            focus_handle: cx.focus_handle(),
            notice: None,
            _subscription: subscription,
        }
    }

    fn close(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn handle_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            window.remove_window();
            cx.stop_propagation();
        }
    }

    fn open_upstream(&mut self, cx: &mut Context<Self>) {
        let notice = match open_external(UPSTREAM_URL) {
            Ok(()) => Notice {
                text: i18n::tr(
                    "已请求在浏览器中打开上游仓库",
                    "Requested the upstream repository in your browser",
                )
                .to_string(),
                color: theme::accent(),
            },
            Err(err) => Notice {
                text: tf!("无法打开浏览器：{err}", "Could not open a browser: {err}"),
                color: theme::danger(),
            },
        };
        self.notice = Some(notice);
        cx.notify();
    }

    fn copy_upstream(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(UPSTREAM_URL.to_string()));
        self.notice = Some(Notice {
            text: i18n::tr("已复制上游仓库地址", "Copied the upstream repository URL").to_string(),
            color: theme::blue(),
        });
        cx.notify();
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(24.))
            .pt(px(20.))
            .pb(px(16.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(
                gpui::img("tuxlens.png")
                    .size(px(42.))
                    .rounded(px(12.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child(i18n::tr("关于 TuxLens", "About TuxLens")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "版本、项目信息与上游仓库",
                                "Version, project information and upstream repository",
                            )),
                    ),
            )
            .child(
                div()
                    .id("about-close-x")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child(icon("x", 16., theme::text_muted())),
            )
            .into_any_element()
    }

    fn feature_tile(
        &self,
        icon_name: &'static str,
        tint: Hsla,
        title: &'static str,
        description: &'static str,
    ) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .flex_1()
            .min_w(px(0.))
            .p(px(9.))
            .rounded(px(12.))
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border_soft())
            .child(icon_tile(icon_name, tint, 26., 13.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .line_height(px(14.))
                            .text_color(theme::text_muted())
                            .child(description),
                    ),
            )
            .into_any_element()
    }

    fn info_row(
        &self,
        icon_name: &'static str,
        tint: Hsla,
        label: &'static str,
        value: String,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(9.))
            .px(px(14.))
            .py(px(6.))
            .border_b_1()
            .border_color(theme::border_soft())
            .child(icon_tile(icon_name, tint, 24., 12.))
            .child(
                div()
                    .w(px(112.))
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(theme::text_muted())
                    .child(label),
            )
            .child(
                div().flex_1().min_w(px(0.)).flex().justify_end().child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text())
                        .child(value),
                ),
            )
            .into_any_element()
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let config_dir = display_path(&crate::store::config_dir());

        let hero = div()
            .flex()
            .items_center()
            .gap(px(15.))
            .p(px(15.))
            .rounded(px(15.))
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border_soft())
            .child(
                gpui::img("tuxlens.png")
                    .size(px(74.))
                    .rounded(px(18.))
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child("TuxLens"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .h(px(21.))
                                    .px(px(8.))
                                    .rounded_full()
                                    .bg(theme::accent().opacity(0.13))
                                    .border_1()
                                    .border_color(theme::accent().opacity(0.28))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::accent_hi())
                                    .child(tf!("版本 {}", "Version {}", VERSION)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text_dim())
                            .child(i18n::tr("Linux 资源洞察", "Linux Resource Insight")),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "Linux 专属的实时资源查看器：可组合的自定义进程分组、规则库、应用页、硬件页面、系统服务与显式进程控制。",
                                "A Linux-only live resource viewer with composable custom process groups, a rule library, apps view, hardware pages, system services and explicit process control.",
                            )),
                    ),
            );

        let features = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.feature_tile(
                        "layers",
                        theme::violet(),
                        i18n::tr("自定义分组与规则库", "Custom groups & rule library"),
                        i18n::tr(
                            "AND / OR / NOT 条件树、19 种规则、分组引用与实时预览",
                            "AND / OR / NOT trees, 19 rule kinds, group references and live previews",
                        ),
                    ))
                    .child(self.feature_tile(
                        "activity",
                        theme::accent(),
                        i18n::tr("应用与硬件监控", "Apps & hardware monitoring"),
                        i18n::tr(
                            "按应用汇总资源；处理器、内存、显卡、NPU、存储、网络、电池、风扇与系统服务",
                            "Per-app totals plus processor, memory, GPU, NPU, storage, network, battery, fans and services",
                        ),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.feature_tile(
                        "sliders",
                        theme::amber(),
                        i18n::tr("显式进程控制", "Explicit process control"),
                        i18n::tr(
                            "确认后发送信号、调整 Nice 与每核心 CPU 亲和性",
                            "Confirmed signals plus niceness and per-CPU affinity",
                        ),
                    ))
                    .child(self.feature_tile(
                        "palette",
                        theme::blue(),
                        i18n::tr("双语与主题", "Bilingual & themes"),
                        i18n::tr(
                            "深色 / 浅色主题，简体中文 / English 实时切换",
                            "Dark / light themes and live Simplified Chinese / English switching",
                        ),
                    )),
            );

        let info_card = div()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(theme::panel())
            .border_1()
            .border_color(theme::border_soft())
            .overflow_hidden()
            .child(self.info_row(
                "tag",
                theme::violet(),
                i18n::tr("版本", "Version"),
                VERSION.to_string(),
            ))
            .child(self.info_row(
                "sparkles",
                theme::amber(),
                i18n::tr("作者", "Author"),
                AUTHOR.to_string(),
            ))
            .child(self.info_row(
                "lock",
                theme::lime(),
                i18n::tr("许可证", "License"),
                LICENSE.to_string(),
            ))
            .child(self.info_row(
                "cpu",
                theme::blue(),
                i18n::tr("技术栈", "Built with"),
                "Rust · GPUI".to_string(),
            ))
            .child(self.info_row(
                "monitor",
                theme::accent(),
                i18n::tr("平台", "Platform"),
                i18n::tr("Linux（仅支持 Linux）", "Linux (Linux only)").to_string(),
            ))
            .child(self.info_row(
                "folder",
                theme::warning(),
                i18n::tr("配置目录", "Config directory"),
                config_dir,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .px(px(14.))
                    .py(px(9.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.))
                            .child(icon_tile("globe", theme::blue(), 24., 12.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .flex_1()
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(theme::text_muted())
                                            .child(i18n::tr("上游仓库", "Upstream repository")),
                                    )
                                    .child(
                                        div()
                                            .id("about-upstream-link")
                                            .cursor_pointer()
                                            .text_size(px(11.5))
                                            .font_family(theme::FONT_MONO)
                                            .text_color(theme::accent_hi())
                                            .hover(|style| style.text_color(theme::accent()))
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.open_upstream(cx)
                                                }),
                                            )
                                            .child(UPSTREAM_URL),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("about-open-upstream")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.))
                                    .h(px(30.))
                                    .px(px(11.))
                                    .rounded(px(8.))
                                    .bg(theme::accent())
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::on_accent())
                                    .hover(|style| style.bg(theme::accent_hi()))
                                    .on_click(cx.listener(|this, _, _, cx| this.open_upstream(cx)))
                                    .child(icon("globe", 13., theme::on_accent()))
                                    .child(i18n::tr("打开上游仓库", "Open upstream repository")),
                            )
                            .child(
                                div()
                                    .id("about-copy-upstream")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.))
                                    .h(px(30.))
                                    .px(px(11.))
                                    .rounded(px(8.))
                                    .bg(theme::surface())
                                    .border_1()
                                    .border_color(theme::border_strong())
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text_dim())
                                    .hover(|style| {
                                        style
                                            .bg(theme::surface_hi())
                                            .border_color(theme::accent().opacity(0.55))
                                            .text_color(theme::text())
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.copy_upstream(cx)))
                                    .child(icon("book", 13., theme::text_dim()))
                                    .child(i18n::tr("复制链接", "Copy link")),
                            ),
                    ),
            );

        div()
            .id("about-scroll")
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(12.))
            .child(hero)
            .child(features)
            .child(info_card)
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let left = if let Some(notice) = &self.notice {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w(px(0.))
                .flex_1()
                .child(dot(notice.color, 6.))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(notice.color)
                        .truncate()
                        .child(notice.text.clone()),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .min_w(px(0.))
                .flex_1()
                .child(icon("info", 13., theme::text_muted()))
                .child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme::text_muted())
                        .child(tf!(
                            "TuxLens {} · MIT License · © 2026 {}",
                            "TuxLens {} · MIT License · © 2026 {}",
                            VERSION,
                            AUTHOR
                        )),
                )
                .into_any_element()
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(24.))
            .py(px(13.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme::border_soft())
            .bg(theme::panel())
            .child(left)
            .child(
                div()
                    .id("about-close")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h(px(34.))
                    .px(px(18.))
                    .flex_shrink_0()
                    .rounded(px(9.))
                    .bg(theme::accent())
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::on_accent())
                    .hover(|style| style.bg(theme::accent_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child(icon("check", 14., theme::on_accent()))
                    .child(i18n::tr("关闭", "Close")),
            )
            .into_any_element()
    }

    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(i18n::tr("关于 TuxLens", "About TuxLens"));
        div()
            .id("about-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus_handle)
            .bg(theme::bg())
            .text_color(theme::text())
            .font_family(theme::FONT_SANS)
            .text_size(px(13.))
            .line_height(px(20.))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.render_header(cx))
            .child(self.render_content(cx))
            .child(self.render_footer(cx))
    }
}

impl Focusable for AboutWindow {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for AboutWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        AboutWindow::render(self, window, cx)
    }
}

/// Open a URL with the desktop's default handler, falling back to `gio open`.
/// The child is reaped on a detached thread so xdg-open cannot linger as a
/// zombie.
fn open_external(url: &str) -> Result<(), String> {
    let mut last_err = String::new();
    for program in ["xdg-open", "gio"] {
        let mut command = Command::new(program);
        if program == "gio" {
            command.arg("open");
        }
        command
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(());
            }
            Err(err) => last_err = format!("{program}: {err}"),
        }
    }
    Err(last_err)
}

fn display_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        if let Ok(relative) = path.strip_prefix(Path::new(&home)) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_and_upstream_match_release_metadata() {
        assert_eq!(VERSION.split('.').count(), 2);
        let manifest = env!("CARGO_PKG_VERSION");
        assert!(
            manifest == VERSION || manifest == format!("{VERSION}.0"),
            "Cargo version {manifest} does not match UI version {VERSION}"
        );
        assert_eq!(UPSTREAM_URL, "https://github.com/whynbnb/TuxLens");
    }
}
