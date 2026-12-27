//! Standalone settings dialog: appearance (system / dark / light) and UI
//! language (system / 简体中文 / English). It shares `SettingsController` with
//! the main window, so every choice applies and persists immediately.

use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, IntoElement, ParentElement,
    Render, Stateful, Styled, Subscription, Window, WindowHandle, div, prelude::*, px,
};

use std::path::Path;

use crate::about::{self, AboutWindow, VERSION};
use crate::i18n::{self, Language};
use crate::settings::{LanguagePreference, SettingsController, ThemePreference, settings_path};
use crate::tf;
use crate::theme::{self, Appearance};
use crate::widgets::*;

pub struct SettingsWindow {
    controller: Entity<SettingsController>,
    focus_handle: FocusHandle,
    about_window: Option<WindowHandle<AboutWindow>>,
    _subscription: Subscription,
}

impl SettingsWindow {
    pub fn new(controller: Entity<SettingsController>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&controller, |_, _, cx| cx.notify());
        Self {
            controller,
            focus_handle: cx.focus_handle(),
            about_window: None,
            _subscription: subscription,
        }
    }

    fn close(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn open_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.about_window {
            if handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return;
            }
            self.about_window = None;
        }

        let controller = self.controller.clone();
        let opening = about::open_about_window(controller, window.bounds(), cx);
        let this = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            if let Ok(handle) = opening.await {
                let _ = this.update(cx, |this, _| {
                    this.about_window = Some(handle);
                });
            }
        })
        .detach();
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
            .child(icon_tile("sliders", theme::accent(), 40., 20.))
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
                            .child(i18n::tr("设置", "Settings")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "外观与语言 · 更改会立即生效并自动保存",
                                "Appearance & language · changes apply and save instantly",
                            )),
                    ),
            )
            .child(
                div()
                    .id("settings-close-x")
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

    fn section_heading(
        &self,
        icon_name: &'static str,
        title: &'static str,
        description: &'static str,
        badge: String,
        tint: gpui::Hsla,
    ) -> AnyElement {
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_1()
                    .min_w(px(0.))
                    .child(icon_tile(icon_name, tint, 30., 15.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(16.))
                                    .text_color(theme::text_muted())
                                    .child(description),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(24.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .bg(tint.opacity(0.10))
                    .border_1()
                    .border_color(tint.opacity(0.22))
                    .text_size(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tint)
                    .child(badge),
            )
            .into_any_element()
    }

    fn theme_preview(appearance: Appearance) -> AnyElement {
        let p = theme::preview_palette(appearance);
        div()
            .w_full()
            .h(px(72.))
            .rounded(px(9.))
            .bg(p.bg)
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .flex()
            .child(
                div()
                    .w(px(32.))
                    .h_full()
                    .flex_shrink_0()
                    .bg(p.sidebar)
                    .border_r_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(6.))
                    .child(div().w(px(18.)).h(px(5.)).rounded(px(2.)).bg(p.accent))
                    .child(
                        div()
                            .w(px(15.))
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(p.muted)
                            .opacity(0.65),
                    )
                    .child(
                        div()
                            .w(px(17.))
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(p.muted)
                            .opacity(0.45),
                    )
                    .child(
                        div()
                            .w(px(13.))
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(p.muted)
                            .opacity(0.35),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .flex_1()
                    .min_w(px(0.))
                    .p(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .w(px(44.))
                                    .h(px(6.))
                                    .rounded_full()
                                    .bg(p.text)
                                    .opacity(0.85),
                            )
                            .child(div().w(px(22.)).h(px(9.)).rounded(px(3.)).bg(p.accent)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(20.))
                                    .rounded(px(4.))
                                    .bg(p.panel)
                                    .border_1()
                                    .border_color(p.border),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(20.))
                                    .rounded(px(4.))
                                    .bg(p.panel)
                                    .border_1()
                                    .border_color(p.border),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(3.))
                            .h(px(9.))
                            .child(div().w(px(4.)).h(px(4.)).rounded(px(1.)).bg(p.ok))
                            .child(
                                div()
                                    .w(px(4.))
                                    .h(px(7.))
                                    .rounded(px(1.))
                                    .bg(p.ok)
                                    .opacity(0.85),
                            )
                            .child(
                                div()
                                    .w(px(4.))
                                    .h(px(5.))
                                    .rounded(px(1.))
                                    .bg(p.accent)
                                    .opacity(0.8),
                            )
                            .child(div().w(px(4.)).h(px(9.)).rounded(px(1.)).bg(p.accent))
                            .child(
                                div()
                                    .w(px(4.))
                                    .h(px(6.))
                                    .rounded(px(1.))
                                    .bg(p.ok)
                                    .opacity(0.7),
                            )
                            .child(
                                div()
                                    .w(px(4.))
                                    .h(px(3.))
                                    .rounded(px(1.))
                                    .bg(p.muted)
                                    .opacity(0.5),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn selection_mark(&self, active: bool) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .w(px(20.))
            .h(px(20.))
            .rounded_full()
            .bg(if active {
                theme::accent()
            } else {
                theme::surface_hi()
            })
            .border_1()
            .border_color(if active {
                theme::accent()
            } else {
                theme::border_strong()
            })
            .when(active, |el| {
                el.child(icon("check", 11., theme::on_accent()))
            })
    }

    fn theme_card(&self, pref: ThemePreference, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let active = self.controller.read(cx).theme_preference() == pref;
        let system_dark = self.controller.read(cx).system_is_dark();
        let preview_appearance = pref.resolve(system_dark);
        let resolved_label = match preview_appearance {
            Appearance::Dark => i18n::tr("深色", "Dark"),
            Appearance::Light => i18n::tr("浅色", "Light"),
        };
        let description = if pref == ThemePreference::System {
            tf!(
                "系统当前为{}，切换外观时自动跟随",
                "System is currently {}; follows live",
                resolved_label
            )
        } else {
            pref.description().to_string()
        };
        let icon_color = match pref {
            ThemePreference::System => theme::blue(),
            ThemePreference::Dark => theme::violet(),
            ThemePreference::Light => theme::warning(),
        };
        let controller = self.controller.clone();

        let card = div()
            .id(("settings-theme", pref as usize))
            .flex()
            .flex_col()
            .gap(px(9.))
            .flex_1()
            .min_w(px(0.))
            .h(px(174.))
            .p(px(11.))
            .rounded(px(14.))
            .bg(if active {
                theme::accent().opacity(0.07)
            } else {
                theme::panel()
            })
            .border_1()
            .border_color(if active {
                theme::accent().opacity(0.72)
            } else {
                theme::border_soft()
            })
            .cursor_pointer()
            .when(!active, |el| {
                el.hover(|style| {
                    style
                        .border_color(theme::border_strong())
                        .bg(theme::surface().opacity(0.85))
                })
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                controller.update(cx, |controller, cx| controller.set_theme(pref, cx));
                cx.notify();
            }))
            .child(Self::theme_preview(preview_appearance))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(pref.icon(), 16., icon_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(pref.label()),
                    )
                    .child(self.selection_mark(active)),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(theme::text_muted())
                    .child(description),
            );
        card
    }

    fn language_card(
        &self,
        pref: LanguagePreference,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let controller_state = self.controller.read(cx);
        let active = controller_state.language_preference() == pref;
        let effective = pref.resolve(controller_state.system_language());
        let description = if pref == LanguagePreference::System {
            tf!(
                "系统当前为{}，自动选择界面语言",
                "System language is {}; selected automatically",
                i18n::language_name(controller_state.system_language())
            )
        } else {
            pref.description().to_string()
        };
        let icon_color = match pref {
            LanguagePreference::System => theme::blue(),
            LanguagePreference::Chinese => theme::accent(),
            LanguagePreference::English => theme::amber(),
        };
        let controller = self.controller.clone();

        let card = div()
            .id(("settings-language", pref as usize))
            .flex()
            .flex_col()
            .gap(px(9.))
            .flex_1()
            .min_w(px(0.))
            .p(px(12.))
            .rounded(px(14.))
            .bg(if active {
                theme::accent().opacity(0.07)
            } else {
                theme::panel()
            })
            .border_1()
            .border_color(if active {
                theme::accent().opacity(0.72)
            } else {
                theme::border_soft()
            })
            .cursor_pointer()
            .when(!active, |el| {
                el.hover(|style| {
                    style
                        .border_color(theme::border_strong())
                        .bg(theme::surface().opacity(0.85))
                })
            })
            .on_click(cx.listener(move |_, _, _, cx| {
                controller.update(cx, |controller, cx| controller.set_language(pref, cx));
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon_tile(pref.icon(), icon_color, 30., 15.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(pref.label()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme::text_muted())
                                    .child(i18n::language_name(effective)),
                            ),
                    )
                    .child(self.selection_mark(active)),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(theme::text_muted())
                    .child(description),
            );
        card
    }

    fn render_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let controller = self.controller.read(cx);
        let resolved_theme = controller.resolved_theme();
        let resolved_theme_label = match resolved_theme {
            Appearance::Dark => i18n::tr("深色", "Dark"),
            Appearance::Light => i18n::tr("浅色", "Light"),
        };
        let theme_badge = tf!("当前生效：{}", "Active: {}", resolved_theme_label);
        let language_badge = tf!(
            "当前生效：{}",
            "Active: {}",
            i18n::language_name(controller.resolved_language())
        );
        let config_path = settings_path();
        let config_label = display_settings_path(&config_path);
        let save_error = controller.save_error().map(str::to_string);

        let appearance_section = div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .w_full()
            .child(self.section_heading(
                "palette",
                i18n::tr("外观主题", "Appearance"),
                i18n::tr(
                    "选择界面配色，或让 TuxLens 跟随桌面外观",
                    "Pick a palette, or let TuxLens follow your desktop",
                ),
                theme_badge,
                theme::violet(),
            ))
            .child(
                div().flex().items_stretch().gap(px(10.)).w_full().children(
                    ThemePreference::ALL
                        .into_iter()
                        .map(|pref| self.theme_card(pref, cx)),
                ),
            );

        let language_section = div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .w_full()
            .child(self.section_heading(
                "globe",
                i18n::tr("界面语言", "Language"),
                i18n::tr(
                    "切换后所有窗口、内置规则与分类立即改用所选语言",
                    "All windows, built-in rules and categories switch instantly",
                ),
                language_badge,
                theme::blue(),
            ))
            .child(
                div().flex().items_stretch().gap(px(10.)).w_full().children(
                    LanguagePreference::ALL
                        .into_iter()
                        .map(|pref| self.language_card(pref, cx)),
                ),
            );

        let mut content = div()
            .id("settings-scroll")
            .flex()
            .flex_col()
            .gap(px(20.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(24.))
            .py(px(20.))
            .child(appearance_section)
            .child(div().w_full().h(px(1.)).bg(theme::border_soft()))
            .child(language_section);

        if let Some(error) = save_error {
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(11.))
                    .rounded(px(10.))
                    .bg(theme::danger().opacity(0.08))
                    .border_1()
                    .border_color(theme::danger().opacity(0.3))
                    .child(icon("alert", 14., theme::danger()))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.5))
                            .text_color(theme::danger())
                            .child(tf!(
                                "无法保存设置：{error}",
                                "Could not save settings: {error}"
                            )),
                    ),
            );
        }

        content
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .p(px(13.))
                    .rounded(px(12.))
                    .bg(theme::surface().opacity(0.75))
                    .border_1()
                    .border_color(theme::border_soft())
                    .child(icon("info", 14., theme::text_muted()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .line_height(px(17.))
                                    .text_color(theme::text_dim())
                                    .child(tf!(
                                        "设置自动保存在 {}，下次启动时继续生效。",
                                        "Settings are saved automatically to {} and restored on the next launch.",
                                        config_label
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .line_height(px(16.))
                                    .text_color(theme::text_muted())
                                    .child(i18n::tr(
                                        "自定义分组、规则名称与成员属于你的数据，不会随界面语言切换而改写。",
                                        "Names of custom groups, rules and static members are your data and are not rewritten when the UI language changes.",
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let effective_language = match self.controller.read(cx).resolved_language() {
            Language::Zh => "简体中文",
            Language::En => "English",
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
            .child(
                div()
                    .id("settings-about")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(9.))
                    .py(px(5.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(theme::border_soft())
                    .bg(theme::surface().opacity(0.55))
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .bg(theme::surface_hi())
                            .border_color(theme::accent().opacity(0.45))
                    })
                    .on_click(cx.listener(|this, _, window, cx| this.open_about(window, cx)))
                    .child(dot(theme::accent(), 6.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme::text_dim())
                                            .child(tf!("TuxLens {}", "TuxLens {}", VERSION)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .h(px(16.))
                                            .px(px(5.))
                                            .rounded(px(4.))
                                            .bg(theme::accent().opacity(0.12))
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme::accent_hi())
                                            .child(i18n::tr("关于", "About")),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(theme::text_muted())
                                    .child(tf!(
                                        "当前界面：{}",
                                        "Interface: {}",
                                        effective_language
                                    )),
                            ),
                    )
                    .child(icon("info", 13., theme::text_muted())),
            )
            .child(
                div()
                    .id("settings-done")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h(px(34.))
                    .px(px(18.))
                    .rounded(px(9.))
                    .bg(theme::accent())
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::on_accent())
                    .hover(|style| style.bg(theme::accent_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child(icon("check", 14., theme::on_accent()))
                    .child(i18n::tr("完成", "Done")),
            )
            .into_any_element()
    }

    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(i18n::tr("设置 — TuxLens", "Settings — TuxLens"));
        div()
            .id("settings-root")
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

/// Abbreviate the home directory so the note reads `~/.config/tuxlens/settings.json`
/// instead of a long absolute path.
fn display_settings_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        if let Ok(relative) = path.strip_prefix(Path::new(&home)) {
            return format!("~/{}", relative.display());
        }
    }
    path.display().to_string()
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        SettingsWindow::render(self, window, cx)
    }
}
