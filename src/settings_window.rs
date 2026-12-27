//! Standalone settings dialog: appearance (system / dark / light), UI
//! language (system / 简体中文 / English) and custom rules. It shares
//! `SettingsController` with the main window so preferences apply and persist
//! immediately, and observes the shared `RulesController` so custom rules stay
//! in sync with the rest of the app.

use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla, IntoElement,
    ParentElement, Render, ScrollHandle, SharedString, Stateful, Styled, Subscription, Window,
    WindowHandle, div, prelude::*, px,
};
use uuid::Uuid;

use crate::about::{self, AboutWindow, VERSION};
use crate::i18n::{self, Language};
use crate::model::{
    GroupRule, ProcessInfo, RuleKind, SavedRule, SavedRuleContent, ValueMode, builtin_rules,
    count_rule_matches, describe_rule, rule_matches,
};
use crate::rules::{RulesController, validate_rule};
use crate::settings::{LanguagePreference, SettingsController, ThemePreference, settings_path};
use crate::text_input::{TextCallback, TextInput};
use crate::tf;
use crate::theme::{self, Appearance};
use crate::widgets::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    Language,
    Rules,
}

impl SettingsTab {
    const ALL: [SettingsTab; 3] = [
        SettingsTab::Appearance,
        SettingsTab::Language,
        SettingsTab::Rules,
    ];

    fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => i18n::tr("外观", "Appearance"),
            SettingsTab::Language => i18n::tr("语言", "Language"),
            SettingsTab::Rules => i18n::tr("自定义规则", "Custom Rules"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "palette",
            SettingsTab::Language => "globe",
            SettingsTab::Rules => "book",
        }
    }

    fn tint(self) -> Hsla {
        match self {
            SettingsTab::Appearance => theme::violet(),
            SettingsTab::Language => theme::blue(),
            SettingsTab::Rules => theme::accent(),
        }
    }
}

#[derive(Clone, Copy)]
enum RuleInputField {
    Name,
    Value,
}

struct RuleEditorState {
    editing_id: Option<Uuid>,
    name: String,
    rule: GroupRule,
    name_input: Entity<TextInput>,
    value_input: Option<Entity<TextInput>>,
    scroll: ScrollHandle,
    notice: Option<String>,
}

pub struct SettingsWindow {
    controller: Entity<SettingsController>,
    rules: Entity<RulesController>,
    preview: Arc<Mutex<Vec<ProcessInfo>>>,
    active_tab: SettingsTab,
    rule_editor: Option<RuleEditorState>,
    rule_kind_picker_open: bool,
    rule_notice: Option<(String, Hsla)>,
    focus_handle: FocusHandle,
    about_window: Option<WindowHandle<AboutWindow>>,
    _subscription: Subscription,
    _rules_subscription: Subscription,
}

impl SettingsWindow {
    pub fn new(
        controller: Entity<SettingsController>,
        rules: Entity<RulesController>,
        preview: Arc<Mutex<Vec<ProcessInfo>>>,
        initial_tab: SettingsTab,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscription = cx.observe(&controller, |this, _, cx| {
            this.refresh_rule_placeholders(cx);
            cx.notify();
        });
        let rules_subscription = cx.observe(&rules, |_, _, cx| cx.notify());
        Self {
            controller,
            rules,
            preview,
            active_tab: initial_tab,
            rule_editor: None,
            rule_kind_picker_open: false,
            rule_notice: None,
            focus_handle: cx.focus_handle(),
            about_window: None,
            _subscription: subscription,
            _rules_subscription: rules_subscription,
        }
    }

    /// Open a rule editor right after the window is constructed (debug hooks).
    pub fn open_initial_rule_editor(&mut self, editing: Option<Uuid>, cx: &mut Context<Self>) {
        self.active_tab = SettingsTab::Rules;
        self.open_rule_editor_inner(editing, cx);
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
        if event.keystroke.key != "escape" {
            return;
        }
        if self.rule_kind_picker_open {
            self.rule_kind_picker_open = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
            cx.stop_propagation();
        } else if self.rule_editor.is_some() {
            self.rule_editor = None;
            self.rule_kind_picker_open = false;
            window.focus(&self.focus_handle, cx);
            cx.notify();
            cx.stop_propagation();
        } else {
            window.remove_window();
            cx.stop_propagation();
        }
    }

    fn select_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        self.rule_editor = None;
        self.rule_kind_picker_open = false;
        self.rule_notice = None;
        window.focus(&self.focus_handle, cx);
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
                                "外观、语言、页面显示与自定义规则 · 更改会立即生效并自动保存",
                                "Appearance, language, page visibility & custom rules · changes apply and save instantly",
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

    fn render_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(24.))
            .py(px(10.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .bg(theme::panel().opacity(0.55))
            .children(SettingsTab::ALL.into_iter().map(|tab| {
                let active = self.active_tab == tab;
                let tint = tab.tint();
                div()
                    .id(("settings-tab", tab as usize))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .h(px(34.))
                    .px(px(13.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(if active {
                        tint.opacity(0.55)
                    } else {
                        theme::border_soft().opacity(0.0)
                    })
                    .bg(if active {
                        tint.opacity(0.12)
                    } else {
                        theme::bg().opacity(0.0)
                    })
                    .cursor_pointer()
                    .text_size(px(12.))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if active { tint } else { theme::text_muted() })
                    .hover(|style| {
                        style
                            .bg(theme::surface().opacity(0.85))
                            .text_color(theme::text())
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_tab(tab, window, cx)),
                    )
                    .child(icon(
                        tab.icon(),
                        14.,
                        if active { tint } else { theme::text_muted() },
                    ))
                    .child(tab.label())
            }))
            .into_any_element()
    }

    fn section_heading(
        &self,
        icon_name: &'static str,
        title: &'static str,
        description: &'static str,
        badge: String,
        tint: Hsla,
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

        div()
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
            )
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

        div()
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
            )
    }

    fn render_save_error(&self, error: Option<String>) -> Option<AnyElement> {
        let error = error?;
        Some(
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
                )
                .into_any_element(),
        )
    }

    fn render_appearance_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let controller = self.controller.read(cx);
        let resolved_theme = controller.resolved_theme();
        let resolved_theme_label = match resolved_theme {
            Appearance::Dark => i18n::tr("深色", "Dark"),
            Appearance::Light => i18n::tr("浅色", "Light"),
        };
        let theme_badge = tf!("当前生效：{}", "Active: {}", resolved_theme_label);
        let save_error = controller.save_error().map(str::to_string);
        let auto_hide = controller.auto_hide_unavailable();
        let config_label = display_settings_path(&settings_path());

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

        let auto_hide_badge = if auto_hide {
            tf!("自动隐藏：开启", "Auto-hide: on")
        } else {
            tf!("自动隐藏：关闭", "Auto-hide: off")
        };
        let auto_hide_section = div()
            .flex()
            .flex_col()
            .gap(px(11.))
            .w_full()
            .child(self.section_heading(
                "box",
                i18n::tr("页面显示", "Page visibility"),
                i18n::tr(
                    "没有对应硬件或能力时，自动隐藏侧栏中的相关页面",
                    "Hide sidebar pages when the matching hardware or capability is absent",
                ),
                auto_hide_badge,
                theme::blue(),
            ))
            .child(
                div()
                    .id("settings-auto-hide-pages")
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .w_full()
                    .p(px(14.))
                    .rounded(px(12.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_soft())
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .border_color(theme::blue().opacity(0.45))
                            .bg(theme::surface().opacity(0.65))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        let current = this.controller.read(cx).auto_hide_unavailable();
                        this.controller.update(cx, |controller, cx| {
                            controller.set_auto_hide_unavailable(!current, cx);
                        });
                    }))
                    .child(icon_tile("box", theme::blue(), 32., 16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(i18n::tr(
                                        "自动隐藏不可用的页面",
                                        "Hide unavailable pages automatically",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .line_height(px(17.))
                                    .text_color(theme::text_muted())
                                    .child(i18n::tr(
                                        "没有电池、GPU、NPU、风扇传感器、存储设备、网络接口或服务管理器时，隐藏侧栏中的对应页面；关闭后始终显示全部页面。",
                                        "Hide sidebar pages when the matching battery, GPU, NPU, fan sensor, storage device, network interface or service manager is absent. Turn off to always show every page.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if auto_hide {
                                        theme::blue()
                                    } else {
                                        theme::text_muted()
                                    })
                                    .child(if auto_hide {
                                        i18n::tr("已开启", "On")
                                    } else {
                                        i18n::tr("已关闭", "Off")
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .w(px(38.))
                                    .h(px(22.))
                                    .p(px(2.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if auto_hide {
                                        theme::blue()
                                    } else {
                                        theme::border_strong()
                                    })
                                    .bg(if auto_hide {
                                        theme::blue().opacity(0.85)
                                    } else {
                                        theme::surface_hi()
                                    })
                                    .when(auto_hide, |el| el.justify_end())
                                    .child(
                                        div()
                                            .w(px(16.))
                                            .h(px(16.))
                                            .rounded_full()
                                            .bg(if auto_hide {
                                                theme::on_accent()
                                            } else {
                                                theme::text_muted()
                                            }),
                                    ),
                            ),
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
            .child(auto_hide_section);
        if let Some(error) = self.render_save_error(save_error) {
            content = content.child(error);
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
                                        "外观主题、界面语言与页面显示设置会立即应用并保存到所有已打开窗口。",
                                        "Appearance, language and page visibility apply and save immediately across every open window.",
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_language_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let controller = self.controller.read(cx);
        let language_badge = tf!(
            "当前生效：{}",
            "Active: {}",
            i18n::language_name(controller.resolved_language())
        );
        let save_error = controller.save_error().map(str::to_string);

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
            .child(language_section);
        if let Some(error) = self.render_save_error(save_error) {
            content = content.child(error);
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
                                    .child(i18n::tr(
                                        "内置规则、分类与所有窗口会立即改用所选语言。",
                                        "Built-in rules, categories and every open window switch to the selected language immediately.",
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

    fn render_rules_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let (saved_rules, ref_counts) = {
            let controller = self.rules.read(cx);
            let saved = controller.saved_rules().to_vec();
            let mut refs = std::collections::HashMap::new();
            for rule in builtin_rules() {
                refs.insert(rule.id, controller.reference_count(rule.id));
            }
            for rule in &saved {
                refs.insert(rule.id, controller.reference_count(rule.id));
            }
            (saved, refs)
        };

        let builtin = builtin_rules();
        let badge = tf!("{} 条自定义", "{} custom", saved_rules.len());
        let header = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(24.))
            .pt(px(18.))
            .pb(px(12.))
            .flex_shrink_0()
            .child(self.section_heading(
                "book",
                i18n::tr("自定义规则", "Custom Rules"),
                i18n::tr(
                    "把常用条件保存为命名规则；分组通过引用共享，修改一次，所有引用处同步生效。",
                    "Save frequently used conditions as named rules; groups share them by reference, so a single edit updates every reference.",
                ),
                badge,
                theme::blue(),
            ));

        let notice = self.rule_notice.as_ref().map(|(text, color)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(9.))
                .rounded(px(10.))
                .bg(color.opacity(0.08))
                .border_1()
                .border_color(color.opacity(0.28))
                .child(dot(*color, 6.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(11.5))
                        .text_color(*color)
                        .child(text.clone()),
                )
                .into_any_element()
        });

        // --- Built-in rules column ---------------------------------------
        let mut builtin_list = div()
            .id("settings-builtin-rules")
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .pr(px(4.));
        for rule in &builtin {
            let refs = ref_counts.get(&rule.id).copied().unwrap_or(0);
            let condition_line = match &rule.content {
                SavedRuleContent::Rule { rule } => Some(describe_rule(rule)),
                SavedRuleContent::Condition { .. } => None,
            };
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .p(px(11.))
                .rounded(px(10.))
                .bg(theme::panel().opacity(0.85))
                .border_1()
                .border_color(theme::border_soft())
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon("lock", 12., theme::blue()))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text())
                                .child(rule.name.clone()),
                        )
                        .when(refs > 0, |el| {
                            el.child(
                                div()
                                    .h(px(20.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .flex_shrink_0()
                                    .rounded(px(6.))
                                    .bg(theme::accent().opacity(0.1))
                                    .text_size(px(9.5))
                                    .text_color(theme::accent_hi())
                                    .child(group_ref_badge(refs)),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(16.))
                        .text_color(theme::text_muted())
                        .child(rule.detail.clone()),
                );
            if let Some(line) = condition_line {
                card = card.child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.))
                        .text_color(theme::blue().opacity(0.9))
                        .child(tf!("规则：{line}", "Rule: {line}")),
                );
            } else {
                card = card.child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::blue().opacity(0.85))
                        .child(node_count_label(rule_condition_leaf_count(rule))),
                );
            }
            builtin_list = builtin_list.child(card);
        }

        let builtin_column = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .min_h(px(0.))
            .flex_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .flex_shrink_0()
                    .child(section_caption(i18n::tr("内置规则", "Built-in Rules")))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(tf!("{} 条 · 只读", "{} · read-only", builtin.len())),
                    ),
            )
            .child(builtin_list);

        // --- Custom rules column -----------------------------------------
        let mut user_list = div()
            .id("settings-user-rules")
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .pr(px(4.));
        if saved_rules.is_empty() {
            user_list = user_list.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .py(px(46.))
                    .px(px(24.))
                    .rounded(px(12.))
                    .border_1()
                    .border_dashed()
                    .border_color(theme::border_strong())
                    .child(icon_tile("book", theme::accent(), 38., 19.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_dim())
                            .child(i18n::tr("还没有自定义规则", "No custom rules yet")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(18.))
                            .text_center()
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "把常用的判断条件保存下来，例如“名称包含 chrome”；之后可在任意分组的条件树里引用它。",
                                "Save a condition you use often, such as “Name contains chrome”, then reference it from any group's condition tree.",
                            )),
                    ),
            );
        }
        for rule in &saved_rules {
            let refs = ref_counts.get(&rule.id).copied().unwrap_or(0);
            let subtitle = match &rule.content {
                SavedRuleContent::Rule { rule } => describe_rule(rule),
                SavedRuleContent::Condition { .. } => {
                    i18n::tr("组合条件", "Composite condition").into()
                }
            };
            let rid = rule.id;
            let card =
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(11.))
                    .rounded(px(10.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_soft())
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon_tile("book", theme::accent(), 26., 13.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(rule.name.clone()),
                            )
                            .child(
                                div()
                                    .id(eid("settings-edit-rule", rid))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(theme::raised()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_rule_editor(Some(rid), window, cx)
                                    }))
                                    .child(icon("edit", 13., theme::text_muted())),
                            )
                            .child(
                                div()
                                    .id(eid("settings-delete-rule", rid))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(theme::danger().opacity(0.14)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_user_rule(rid, cx)
                                    }))
                                    .child(icon("trash", 13., theme::text_muted())),
                            ),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(theme::accent_hi())
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(if refs > 0 {
                                tf!(
                                    "{} · 修改后立即同步",
                                    "{} · edits sync instantly",
                                    group_ref_badge(refs)
                                )
                            } else {
                                i18n::tr(
                                "尚未被引用 · 可在分组条件树中选择“引用规则”",
                                "Not referenced yet · pick “Rule ref” in a group condition tree",
                            )
                            .to_string()
                            }),
                    );
            user_list = user_list.child(card);
        }

        let new_rule_button = div()
            .id("settings-new-rule")
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(theme::accent())
            .cursor_pointer()
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::on_accent())
            .hover(|style| style.bg(theme::accent_hi()))
            .on_click(cx.listener(|this, _, window, cx| this.open_rule_editor(None, window, cx)))
            .child(icon("plus", 12., theme::on_accent()))
            .child(i18n::tr("新建规则", "New Rule"));

        let user_column = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .min_h(px(0.))
            .flex_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .flex_shrink_0()
                    .child(section_caption(i18n::tr("我的规则", "My Rules")))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(rule_count_label(saved_rules.len())),
                    )
                    .child(new_rule_button),
            )
            .child(user_list);

        let body = div()
            .flex()
            .gap(px(18.))
            .flex_1()
            .min_h(px(0.))
            .px(px(24.))
            .pb(px(18.))
            .child(builtin_column)
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(theme::border_soft())
                    .flex_shrink_0(),
            )
            .child(user_column);

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .child(header.when_some(notice, |el, notice| {
                el.child(div().px(px(24.)).pb(px(10.)).child(notice))
            }))
            .child(body)
            .into_any_element()
    }

    fn render_rule_editor_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = &self.rule_editor else {
            return div().into_any_element();
        };
        let kind = editor.rule.kind;
        let mode = kind.value_mode();
        let editing = editor.editing_id.is_some();
        let (preview_count, preview_names) = self.rule_preview(&editor.rule);
        let preview_text = if preview_names.is_empty() {
            i18n::tr(
                "当前没有进程命中这条规则。",
                "No processes match this rule right now.",
            )
            .to_string()
        } else {
            tf!(
                "例如：{}",
                "e.g. {}",
                preview_names.join(i18n::tr("、", ", "))
            )
        };
        let preview_color = if preview_count > 0 {
            theme::accent()
        } else {
            theme::warning()
        };

        let header = div()
            .flex()
            .items_center()
            .gap(px(11.))
            .px(px(22.))
            .py(px(15.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(icon_tile(
                rule_kind_icon(kind),
                rule_kind_color(kind),
                34.,
                17.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child(if editing {
                                i18n::tr("编辑规则", "Edit Rule")
                            } else {
                                i18n::tr("新建规则", "New Rule")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "保存后可在任意分组的条件树里引用；修改会同步到所有引用处。",
                                "Once saved, reference it in any group's condition tree; edits sync to every reference.",
                            )),
                    ),
            )
            .child(
                div()
                    .id("settings-close-rule-editor")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel_rule_editor(window, cx)),
                    )
                    .child(icon("x", 15., theme::text_muted())),
            );

        let name_input = div()
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(theme::text())
            .child(editor.name_input.clone());

        let kind_button = div()
            .id("settings-rule-editor-kind")
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(40.))
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .cursor_pointer()
            .hover(|style| style.border_color(theme::accent().opacity(0.5)))
            .on_click(cx.listener(|this, _, _, cx| this.open_rule_kind_picker(cx)))
            .child(icon_tile(
                rule_kind_icon(kind),
                rule_kind_color(kind),
                26.,
                14.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text())
                            .child(kind.title()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(format!("{} · {}", kind.group(), kind.description())),
                    ),
            )
            .child(icon("chevron-down", 13., theme::text_muted()));

        let value_section: AnyElement = match mode {
            ValueMode::None => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(40.))
                .px(px(11.))
                .rounded(px(10.))
                .bg(theme::surface().opacity(0.6))
                .border_1()
                .border_color(theme::border_soft())
                .child(icon("info", 14., theme::text_muted()))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::text_muted())
                        .child(i18n::tr(
                            "这个条件类型无需填写匹配值，直接根据 Linux 进程信息判断。",
                            "This condition type needs no value; it is evaluated directly from Linux process data.",
                        )),
                )
                .into_any_element(),
            ValueMode::Text | ValueMode::Number => {
                let input = div()
                    .flex()
                    .items_center()
                    .h(px(40.))
                    .px(px(11.))
                    .rounded(px(10.))
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(theme::text());
                let input = if let Some(value_input) = &editor.value_input {
                    input.child(value_input.clone())
                } else {
                    input.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_faint())
                            .child(kind.placeholder()),
                    )
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(input)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(tf!(
                                "示例：{} · {}",
                                "e.g. {} · {}",
                                kind.placeholder(),
                                kind.description()
                            )),
                    )
                    .into_any_element()
            }
            ValueMode::Choice(choices) => {
                let mut wrap = div().flex().flex_wrap().gap(px(7.));
                for choice in choices {
                    let active = editor.rule.value.eq_ignore_ascii_case(choice.value);
                    let value = choice.value.to_string();
                    wrap = wrap.child(
                        div()
                            .id(eid("settings-rule-choice", choice.value))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .h(px(32.))
                            .px(px(11.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(if active {
                                theme::accent().opacity(0.16)
                            } else {
                                theme::input()
                            })
                            .border_1()
                            .border_color(if active {
                                theme::accent().opacity(0.5)
                            } else {
                                theme::border()
                            })
                            .text_size(px(12.))
                            .text_color(if active {
                                theme::accent_hi()
                            } else {
                                theme::text_dim()
                            })
                            .hover(|style| style.border_color(theme::accent().opacity(0.45)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_rule_editor_choice(value.clone(), cx)
                            }))
                            .when(active, |el| {
                                el.child(icon("check", 12., theme::accent_hi()))
                            })
                            .child(choice.label()),
                    );
                }
                wrap.into_any_element()
            }
        };

        let mut body = div()
            .id("settings-rule-editor-scroll")
            .flex()
            .flex_col()
            .gap(px(13.))
            .px(px(22.))
            .py(px(17.))
            .overflow_y_scroll()
            .track_scroll(&editor.scroll)
            .child(field_label(i18n::tr("规则名称", "Rule Name")))
            .child(name_input)
            .child(field_label(i18n::tr("条件类型", "Condition Type")))
            .child(kind_button)
            .child(field_label(if kind.requires_value() {
                i18n::tr("匹配值", "Match Value")
            } else {
                i18n::tr("匹配值（无需填写）", "Match Value (not needed)")
            }))
            .child(value_section)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(11.))
                    .rounded(px(11.))
                    .bg(preview_color.opacity(0.06))
                    .border_1()
                    .border_color(preview_color.opacity(0.22))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon("sparkles", 14., preview_color))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(i18n::tr("当前快照预览", "Current Snapshot Preview")),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(12.))
                                    .text_color(preview_color)
                                    .child(hit_count(preview_count)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(preview_text),
                    ),
            );
        if let Some(notice) = &editor.notice {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("alert", 13., theme::danger()))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::danger())
                            .child(notice.clone()),
                    ),
            );
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(22.))
            .py(px(13.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .id("settings-rule-editor-cancel")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(34.))
                    .px(px(16.))
                    .rounded(px(9.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(theme::text_dim())
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel_rule_editor(window, cx)),
                    )
                    .child(i18n::tr("取消", "Cancel")),
            )
            .child(
                div()
                    .id("settings-rule-editor-save")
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
                    .on_click(cx.listener(|this, _, window, cx| this.save_rule_editor(window, cx)))
                    .child(icon("check", 14., theme::on_accent()))
                    .child(if editing {
                        i18n::tr("保存规则", "Save Rule")
                    } else {
                        i18n::tr("创建规则", "Create Rule")
                    }),
            );

        let card = div()
            .flex()
            .flex_col()
            .w(px(580.))
            .max_h(px(650.))
            .child(header)
            .child(body)
            .child(footer);

        div()
            .id("settings-rule-editor-overlay")
            .occlude()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::overlay())
            .child(
                card.rounded(px(18.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_strong())
                    .shadow_2xl()
                    .overflow_hidden(),
            )
            .into_any_element()
    }

    fn render_rule_kind_picker_overlay(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = &self.rule_editor else {
            return div().into_any_element();
        };
        let selected = editor.rule.kind;

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(18.))
            .py(px(14.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(i18n::tr("选择条件类型", "Choose condition type")),
            )
            .child(
                div()
                    .id("settings-close-rule-kind-picker")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, _, cx| this.close_rule_kind_picker(cx)))
                    .child(icon("x", 14., theme::text_muted())),
            );

        let mut list = div()
            .id("settings-rule-kind-list")
            .flex()
            .flex_col()
            .gap(px(2.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(8.))
            .py(px(8.));
        for kind in RuleKind::ALL {
            let active = kind == selected;
            list = list.child(
                div()
                    .id(eid("settings-rule-kind", kind.id()))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .min_h(px(46.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .bg(if active {
                        theme::accent().opacity(0.13)
                    } else {
                        theme::panel().opacity(0.0)
                    })
                    .border_1()
                    .border_color(if active {
                        theme::accent().opacity(0.3)
                    } else {
                        theme::border_soft().opacity(0.0)
                    })
                    .hover(|style| style.bg(theme::surface().opacity(0.85)))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_rule_editor_kind(kind, cx)),
                    )
                    .child(icon_tile(
                        rule_kind_icon(kind),
                        rule_kind_color(kind),
                        28.,
                        14.,
                    ))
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
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text())
                                    .child(kind.title()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(format!("{} · {}", kind.group(), kind.description())),
                            ),
                    )
                    .when(active, |el| {
                        el.child(icon("check", 14., theme::accent_hi()))
                    }),
            );
        }

        let card = div()
            .flex()
            .flex_col()
            .w(px(560.))
            .h(px(560.))
            .child(header)
            .child(list);

        div()
            .id("settings-rule-kind-overlay")
            .occlude()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme::overlay_strong())
            .child(
                card.rounded(px(16.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_strong())
                    .shadow_2xl()
                    .overflow_hidden(),
            )
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Rule editing actions
    // -----------------------------------------------------------------------

    fn build_rule_input(
        cx: &mut Context<Self>,
        placeholder: impl Into<SharedString>,
        initial: impl Into<SharedString>,
        field: RuleInputField,
    ) -> Entity<TextInput> {
        let placeholder: SharedString = placeholder.into();
        let initial: SharedString = initial.into();
        let change_view = cx.entity();
        let submit_view = cx.entity();
        let on_change: TextCallback = Rc::new(move |text: &str, _window, cx| {
            let text = text.to_string();
            change_view.update(cx, |this, cx| this.on_rule_input_change(field, &text, cx));
        });
        let on_submit: Option<TextCallback> = Some(Rc::new(move |_text: &str, window, cx| {
            submit_view.update(cx, |this, cx| this.save_rule_editor(window, cx));
        }));
        cx.new(|cx| TextInput::new(cx, placeholder, initial, Some(on_change), on_submit))
    }

    fn ensure_rule_value_input(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.rule_editor else {
            return;
        };
        let needs_input = matches!(
            editor.rule.kind.value_mode(),
            ValueMode::Text | ValueMode::Number
        );
        if !needs_input || editor.value_input.is_some() {
            return;
        }
        let placeholder = editor.rule.kind.placeholder();
        let initial = editor.rule.value.clone();
        let input = Self::build_rule_input(cx, placeholder, initial, RuleInputField::Value);
        if let Some(editor) = &mut self.rule_editor {
            editor.value_input = Some(input);
        }
    }

    fn open_rule_editor_inner(&mut self, editing: Option<Uuid>, cx: &mut Context<Self>) {
        let existing = editing.and_then(|id| {
            self.rules
                .read(cx)
                .saved_rules()
                .iter()
                .find(|r| r.id == id)
                .cloned()
        });
        let (editing_id, name, rule) = match existing {
            Some(saved) => {
                let inner = saved
                    .rule()
                    .cloned()
                    .unwrap_or_else(|| GroupRule::new(RuleKind::NameContains, ""));
                (Some(saved.id), saved.name, inner)
            }
            None => (
                None,
                String::new(),
                GroupRule::new(RuleKind::NameContains, ""),
            ),
        };
        let name_input = Self::build_rule_input(
            cx,
            i18n::tr("规则名称，例如：我的浏览器", "Rule name, e.g. My Browsers"),
            name.clone(),
            RuleInputField::Name,
        );
        self.rule_editor = Some(RuleEditorState {
            editing_id,
            name,
            rule,
            name_input,
            value_input: None,
            scroll: ScrollHandle::new(),
            notice: None,
        });
        self.ensure_rule_value_input(cx);
        self.rule_kind_picker_open = false;
        self.rule_notice = None;
    }

    fn open_rule_editor(
        &mut self,
        editing: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_rule_editor_inner(editing, cx);
        if let Some(editor) = &self.rule_editor {
            let handle = editor.name_input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn cancel_rule_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rule_editor = None;
        self.rule_kind_picker_open = false;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn on_rule_input_change(&mut self, field: RuleInputField, text: &str, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.rule_editor {
            match field {
                RuleInputField::Name => editor.name = text.to_string(),
                RuleInputField::Value => editor.rule.value = text.to_string(),
            }
            editor.notice = None;
        }
        cx.notify();
    }

    fn refresh_rule_placeholders(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.rule_editor else {
            return;
        };
        editor.name_input.update(cx, |input, cx| {
            input.set_placeholder(
                i18n::tr("规则名称，例如：我的浏览器", "Rule name, e.g. My Browsers"),
                cx,
            )
        });
        if let Some(input) = &editor.value_input {
            let placeholder = editor.rule.kind.placeholder();
            let placeholder = if placeholder.is_empty() {
                i18n::tr("填写匹配值…", "Enter a match value…")
            } else {
                placeholder
            };
            input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        }
    }

    fn open_rule_kind_picker(&mut self, cx: &mut Context<Self>) {
        if self.rule_editor.is_some() {
            self.rule_kind_picker_open = true;
            cx.notify();
        }
    }

    fn close_rule_kind_picker(&mut self, cx: &mut Context<Self>) {
        self.rule_kind_picker_open = false;
        cx.notify();
    }

    fn set_rule_editor_kind(&mut self, kind: RuleKind, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.rule_editor {
            editor.rule.kind = kind;
            editor.rule.value = kind.default_value();
            editor.value_input = None;
            editor.notice = None;
        }
        self.rule_kind_picker_open = false;
        self.ensure_rule_value_input(cx);
        cx.notify();
    }

    fn set_rule_editor_choice(&mut self, value: String, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.rule_editor {
            editor.rule.value = value;
            editor.notice = None;
        }
        cx.notify();
    }

    fn save_rule_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.rule_editor else {
            return;
        };
        let editing_id = editor.editing_id;
        let name = editor.name.clone();
        let rule = editor.rule.clone();
        if let Err(message) = validate_rule(&rule) {
            if let Some(editor) = &mut self.rule_editor {
                editor.notice = Some(message);
            }
            cx.notify();
            return;
        }
        let result = self
            .rules
            .update(cx, |rules, cx| rules.save_rule(editing_id, name, rule, cx));
        match result {
            Ok((name, is_new)) => {
                self.rule_editor = None;
                self.rule_kind_picker_open = false;
                self.rule_notice = Some((
                    if is_new {
                        tf!("已保存规则「{name}」", "Saved rule “{name}”")
                    } else {
                        tf!(
                            "已更新规则「{name}」，所有引用已同步",
                            "Updated rule “{name}”; all references synced"
                        )
                    },
                    theme::accent(),
                ));
                window.focus(&self.focus_handle, cx);
                cx.notify();
            }
            Err(message) => {
                if let Some(editor) = &mut self.rule_editor {
                    editor.notice = Some(tf!("保存失败：{message}", "Save failed: {message}"));
                }
                cx.notify();
            }
        }
    }

    fn delete_user_rule(&mut self, rule_id: Uuid, cx: &mut Context<Self>) {
        let result = self
            .rules
            .update(cx, |rules, cx| rules.delete_rule(rule_id, cx));
        self.rule_notice = Some(match result {
            Ok(name) => (
                tf!("已删除规则「{name}」", "Deleted rule “{name}”"),
                theme::text_dim(),
            ),
            Err(message) => (message, theme::warning()),
        });
        cx.notify();
    }

    fn rule_preview(&self, rule: &GroupRule) -> (usize, Vec<String>) {
        let processes = self.preview.lock().unwrap();
        let count = count_rule_matches(&processes, rule);
        let mut hits: Vec<&ProcessInfo> = processes
            .iter()
            .filter(|process| rule_matches(process, rule))
            .collect();
        hits.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then_with(|| b.rss_bytes.cmp(&a.rss_bytes))
        });
        let names = hits.into_iter().take(4).map(|p| p.name.clone()).collect();
        (count, names)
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
        let content = match self.active_tab {
            SettingsTab::Appearance => self.render_appearance_tab(cx),
            SettingsTab::Language => self.render_language_tab(cx),
            SettingsTab::Rules => self.render_rules_tab(cx),
        };
        let overlay = if self.rule_kind_picker_open {
            Some(self.render_rule_kind_picker_overlay(cx))
        } else if self.rule_editor.is_some() {
            Some(self.render_rule_editor_overlay(cx))
        } else {
            None
        };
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
            .child(self.render_tabs(cx))
            .child(content)
            .child(self.render_footer(cx))
            .when_some(overlay, |el, overlay| el.child(overlay))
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

fn eid(prefix: &str, key: impl std::fmt::Display) -> SharedString {
    format!("{prefix}-{key}").into()
}

fn section_caption(label: &str) -> AnyElement {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_muted())
        .child(label.to_string())
        .into_any_element()
}

fn field_label(label: &str) -> AnyElement {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_muted())
        .child(label.to_string())
        .into_any_element()
}

fn rule_kind_icon(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::NameContains => "search",
        RuleKind::NameExact => "tag",
        RuleKind::NamePattern => "sparkles",
        RuleKind::CmdlineContains => "terminal",
        RuleKind::PathContains | RuleKind::PathPrefix => "folder",
        RuleKind::User | RuleKind::Uid => "info",
        RuleKind::ProcessKind => "layers",
        RuleKind::State => "activity",
        RuleKind::CgroupContains => "cube",
        RuleKind::PathEmpty => "filter",
        RuleKind::HasTty => "terminal",
        RuleKind::Flatpak => "box",
        RuleKind::Container => "box",
        RuleKind::SystemdService => "server",
        RuleKind::CpuAtLeast => "cpu",
        RuleKind::MemAtLeastMb => "memory",
        RuleKind::ThreadsAtLeast => "activity",
    }
}

fn rule_kind_color(kind: RuleKind) -> Hsla {
    match kind {
        RuleKind::NameContains | RuleKind::NameExact | RuleKind::NamePattern => theme::sky(),
        RuleKind::CmdlineContains | RuleKind::HasTty => theme::lime(),
        RuleKind::PathContains | RuleKind::PathPrefix | RuleKind::PathEmpty => theme::amber(),
        RuleKind::User | RuleKind::Uid => theme::text_dim(),
        RuleKind::ProcessKind => theme::accent(),
        RuleKind::State => theme::violet(),
        RuleKind::CgroupContains | RuleKind::Flatpak | RuleKind::Container => theme::violet(),
        RuleKind::SystemdService => theme::blue(),
        RuleKind::CpuAtLeast => theme::cpu(),
        RuleKind::MemAtLeastMb => theme::mem(),
        RuleKind::ThreadsAtLeast => theme::rose(),
    }
}

fn hit_count(count: usize) -> String {
    if i18n::is_zh() {
        format!("命中 {count} 个进程")
    } else {
        format!(
            "{count} {} matched",
            i18n::plural(count, "process", "processes")
        )
    }
}

fn group_ref_badge(count: usize) -> String {
    if i18n::is_zh() {
        format!("被 {count} 个分组引用")
    } else {
        format!("Used by {count} {}", i18n::plural(count, "group", "groups"))
    }
}

fn node_count_label(count: usize) -> String {
    if i18n::is_zh() {
        format!("组合条件：{count} 个条件节点")
    } else {
        format!(
            "Composite condition · {count} {}",
            i18n::plural(count, "node", "nodes")
        )
    }
}

fn rule_count_label(count: usize) -> String {
    if i18n::is_zh() {
        format!("{count} 条")
    } else {
        format!("{count} {}", i18n::plural(count, "rule", "rules"))
    }
}

fn rule_condition_leaf_count(rule: &SavedRule) -> usize {
    match &rule.content {
        SavedRuleContent::Rule { .. } => 1,
        SavedRuleContent::Condition { condition } => condition.leaf_count(),
    }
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
