//! User preferences: appearance (system / dark / light), UI language
//! (system / 简体中文 / English) and automatic hiding of unavailable pages.
//!
//! Preferences live in `$XDG_CONFIG_HOME/tuxlens/settings.json`, separate from
//! `groups.json`. `SettingsController` is a shared GPUI entity observed by the
//! main window and the settings dialog: changing a preference applies the
//! runtime theme/language globals, persists the file and notifies observers so
//! every open window repaints immediately.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use gpui::{Context, Task};
use serde::{Deserialize, Serialize};

use crate::i18n::{self, Language};
use crate::store;
use crate::tf;
use crate::theme::{self, Appearance};

const SETTINGS_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Preferences
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    System,
    Dark,
    Light,
}

impl Default for ThemePreference {
    fn default() -> Self {
        Self::System
    }
}

impl ThemePreference {
    pub const ALL: [ThemePreference; 3] = [
        ThemePreference::System,
        ThemePreference::Dark,
        ThemePreference::Light,
    ];

    pub fn resolve(self, system_dark: bool) -> Appearance {
        match self {
            ThemePreference::System => {
                if system_dark {
                    Appearance::Dark
                } else {
                    Appearance::Light
                }
            }
            ThemePreference::Dark => Appearance::Dark,
            ThemePreference::Light => Appearance::Light,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ThemePreference::System => "monitor",
            ThemePreference::Dark => "moon",
            ThemePreference::Light => "sun",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemePreference::System => i18n::tr("跟随系统", "System"),
            ThemePreference::Dark => i18n::tr("深色", "Dark"),
            ThemePreference::Light => i18n::tr("浅色", "Light"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ThemePreference::System => i18n::tr(
                "自动匹配桌面外观，系统切换时同步更新",
                "Match the desktop appearance and update live",
            ),
            ThemePreference::Dark => i18n::tr(
                "深墨色界面，突出图表与高亮",
                "Deep ink surfaces with vivid accents",
            ),
            ThemePreference::Light => i18n::tr(
                "明亮清爽的界面，适合白天使用",
                "Bright, crisp surfaces for daytime use",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguagePreference {
    #[serde(rename = "system")]
    System,
    #[serde(rename = "zh-CN", alias = "zh", alias = "chinese")]
    Chinese,
    #[serde(rename = "en", alias = "en-US", alias = "english")]
    English,
}

impl Default for LanguagePreference {
    fn default() -> Self {
        Self::System
    }
}

impl LanguagePreference {
    pub const ALL: [LanguagePreference; 3] = [
        LanguagePreference::System,
        LanguagePreference::Chinese,
        LanguagePreference::English,
    ];

    pub fn resolve(self, system_language: Language) -> Language {
        match self {
            LanguagePreference::System => system_language,
            LanguagePreference::Chinese => Language::Zh,
            LanguagePreference::English => Language::En,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            LanguagePreference::System => "globe",
            LanguagePreference::Chinese => "language",
            LanguagePreference::English => "language",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LanguagePreference::System => i18n::tr("跟随系统", "System"),
            LanguagePreference::Chinese => "简体中文",
            LanguagePreference::English => "English",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LanguagePreference::System => i18n::tr(
                "根据系统区域设置自动选择",
                "Pick automatically from the system locale",
            ),
            LanguagePreference::Chinese => {
                i18n::tr("使用简体中文界面", "Use the Simplified Chinese interface")
            }
            LanguagePreference::English => i18n::tr("使用英文界面", "Use the English interface"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    pub theme: ThemePreference,
    pub language: LanguagePreference,
    /// Hide sidebar pages (battery, GPU, NPU, cooling, storage, network,
    /// services) when the corresponding hardware / feature is unavailable.
    pub auto_hide_unavailable: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemePreference::System,
            language: LanguagePreference::System,
            auto_hide_unavailable: true,
        }
    }
}

pub fn settings_path() -> PathBuf {
    store::config_dir().join("settings.json")
}

pub fn load_settings() -> Settings {
    let path = settings_path();
    if !path.exists() {
        return Settings::default();
    }
    match fs::read_to_string(&path)
        .with_context(|| tf!("读取设置 {}", "Reading settings {}", path.display()))
        .and_then(|text| {
            serde_json::from_str::<Settings>(&text)
                .with_context(|| tf!("解析设置 {}", "Parsing settings {}", path.display()))
        }) {
        Ok(mut settings) => {
            settings.version = SETTINGS_VERSION;
            settings
        }
        Err(err) => {
            log::error!("Failed to load settings, using defaults: {err:#}");
            Settings::default()
        }
    }
}

pub fn save_settings(settings: &Settings) -> Result<()> {
    let dir = store::config_dir();
    fs::create_dir_all(&dir).with_context(|| {
        tf!(
            "创建配置目录 {}",
            "Creating config directory {}",
            dir.display()
        )
    })?;
    let mut settings = settings.clone();
    settings.version = SETTINGS_VERSION;
    let json = serde_json::to_string_pretty(&settings)
        .context(i18n::tr("序列化应用设置", "Serializing settings"))?;
    let path = settings_path();
    let tmp = dir.join("settings.json.tmp");
    fs::write(&tmp, json).with_context(|| tf!("写入 {}", "Writing {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| tf!("替换 {}", "Replacing {}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// System theme & locale detection
// ---------------------------------------------------------------------------

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn xdg_config_home() -> PathBuf {
    env_nonempty("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env_nonempty("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

/// Perceived brightness threshold for KDE window background colors.
fn rgb_is_dark(red: u8, green: u8, blue: u8) -> bool {
    let luminance = 0.2126 * red as f32 + 0.7152 * green as f32 + 0.0722 * blue as f32;
    luminance < 128.0
}

fn parse_csv_color(value: &str) -> Option<(u8, u8, u8)> {
    let mut parts = value.split(',').map(|part| part.trim().parse::<u8>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Detect dark/light from a KDE `kdeglobals` file. Uses `[Colors:Window]
/// BackgroundNormal` luminance, falling back to `[General] ColorScheme`.
pub fn kde_dark_from_text(text: &str) -> Option<bool> {
    let mut section = "";
    let mut background: Option<(u8, u8, u8)> = None;
    let mut scheme: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if section == "[Colors:Window]" && key == "BackgroundNormal" {
            background = parse_csv_color(value);
        } else if section == "[General]" && key == "ColorScheme" {
            scheme = Some(value.to_ascii_lowercase());
        } else if section == "[General]" && key == "ColorSchemeHash" {
            // Hash alone says nothing about dark/light.
        }
    }
    if let Some((red, green, blue)) = background {
        return Some(rgb_is_dark(red, green, blue));
    }
    scheme.map(|name| name.contains("dark"))
}

/// Detect dark/light from a GTK `settings.ini`.
pub fn gtk_ini_dark_from_text(text: &str) -> Option<bool> {
    let mut prefer_dark: Option<bool> = None;
    let mut theme_dark: Option<bool> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim().trim_matches('"').to_ascii_lowercase();
        match key {
            "gtk-application-prefer-dark-theme" => {
                prefer_dark = Some(matches!(value.as_str(), "1" | "true" | "yes"));
            }
            "gtk-theme-name" => {
                theme_dark = Some(value.contains("dark"));
            }
            _ => {}
        }
    }
    // An explicit theme name is the strongest signal; otherwise use prefer-dark.
    match (prefer_dark, theme_dark) {
        (Some(prefer), Some(theme)) => Some(theme || prefer),
        (Some(prefer), None) => Some(prefer),
        (None, Some(theme)) => Some(theme),
        (None, None) => None,
    }
}

fn kde_dark_from_file() -> Option<bool> {
    let path = xdg_config_home().join("kdeglobals");
    let text = fs::read_to_string(path).ok()?;
    kde_dark_from_text(&text)
}

fn gtk_ini_dark_from_file() -> Option<bool> {
    let config = xdg_config_home();
    for relative in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
        if let Ok(text) = fs::read_to_string(config.join(relative)) {
            if let Some(dark) = gtk_ini_dark_from_text(&text) {
                return Some(dark);
            }
        }
    }
    None
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    // `gsettings` talks to dconf / the settings portal; cap the wait so a
    // broken session bus can never stall the UI thread during polling.
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_millis(350);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut stdout = String::new();
    child.stdout.take()?.read_to_string(&mut stdout).ok()?;
    Some(stdout)
}

/// Ask GNOME's GSettings for the color scheme (and theme name as a fallback).
fn gsettings_dark() -> Option<bool> {
    if let Some(scheme) = command_output(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "color-scheme"],
    ) {
        let value = scheme.to_ascii_lowercase();
        if value.contains("prefer-dark") {
            return Some(true);
        }
        if value.contains("default") || value.contains("prefer-light") {
            return Some(false);
        }
    }
    let theme = command_output(
        "gsettings",
        &["get", "org.gnome.desktop.interface", "gtk-theme"],
    )?;
    let theme = theme.to_ascii_lowercase();
    if theme.trim().is_empty() {
        None
    } else {
        Some(theme.contains("dark"))
    }
}

fn colorfgbg_dark() -> Option<bool> {
    let value = env_nonempty("COLORFGBG")?;
    let last = value.rsplit(';').next()?.trim().parse::<u8>().ok()?;
    Some(last < 7)
}

/// Detect whether the desktop currently prefers a dark appearance.
///
/// Priority follows the active desktop: KDE reads `kdeglobals`, other desktops
/// prefer `GTK_THEME`, GTK `settings.ini` and GSettings. When nothing can be
/// detected the original dark TuxLens look is used.
pub fn detect_system_dark() -> bool {
    let desktop = env_nonempty("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kde_desktop = desktop.contains("kde") || desktop.contains("plasma");

    if kde_desktop {
        if let Some(dark) = kde_dark_from_file() {
            return dark;
        }
    }
    if let Some(theme) = env_nonempty("GTK_THEME") {
        return theme.to_ascii_lowercase().contains("dark");
    }
    if let Some(dark) = gtk_ini_dark_from_file() {
        return dark;
    }
    if !kde_desktop {
        if let Some(dark) = gsettings_dark() {
            return dark;
        }
    }
    if let Some(dark) = kde_dark_from_file() {
        return dark;
    }
    if let Some(dark) = colorfgbg_dark() {
        return dark;
    }
    true
}

fn locale_token_language(token: &str) -> Option<Language> {
    let normalized = token.trim().to_ascii_lowercase().replace('-', "_");
    if normalized.is_empty() {
        return None;
    }
    if normalized == "zh" || normalized.starts_with("zh_") || normalized.starts_with("zh.") {
        return Some(Language::Zh);
    }
    if normalized.starts_with("en")
        || normalized == "c"
        || normalized == "posix"
        || normalized.starts_with("c.")
    {
        return Some(Language::En);
    }
    None
}

/// Resolve a `LANGUAGE=zh_CN:en_US` style priority list.
pub fn language_from_priority_list(value: &str) -> Option<Language> {
    value.split(':').filter_map(locale_token_language).next()
}

fn is_c_locale(token: &str) -> bool {
    let normalized = token.trim().to_ascii_lowercase();
    normalized == "c" || normalized == "posix" || normalized.starts_with("c.")
}

/// Resolve the effective system language from the standard locale variables.
/// Unsupported locales fall back to English.
pub fn system_language_from_values(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
    language: Option<&str>,
) -> Language {
    fn nonempty(value: Option<&str>) -> Option<&str> {
        value.map(str::trim).filter(|v| !v.is_empty())
    }

    if let Some(value) = nonempty(lc_all).or_else(|| nonempty(lc_messages)) {
        if is_c_locale(value) {
            return language_from_priority_list(language.unwrap_or("")).unwrap_or(Language::En);
        }
        if let Some(language) = locale_token_language(value) {
            return language;
        }
        return language_from_priority_list(language.unwrap_or("")).unwrap_or(Language::En);
    }
    if let Some(value) = nonempty(lang) {
        if !is_c_locale(value) {
            if let Some(language) = locale_token_language(value) {
                return language;
            }
        }
        // LANG is unset/C/unsupported: LANGUAGE takes over in GNU gettext.
        if let Some(language) = language_from_priority_list(language.unwrap_or("")) {
            return language;
        }
        return Language::En;
    }
    if let Some(language) = language_from_priority_list(language.unwrap_or("")) {
        return language;
    }
    Language::En
}

fn parse_ini_value(text: &str, wanted_section: &str, wanted_key: &str) -> Option<String> {
    let mut section = "";
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = line;
            continue;
        }
        if section != wanted_section {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == wanted_key {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

fn locale_from_config_files() -> Option<String> {
    // KDE Plasma stores the user's language priority here.
    if let Ok(text) = fs::read_to_string(xdg_config_home().join("plasma-localerc")) {
        if let Some(value) = parse_ini_value(&text, "[Translations]", "LANGUAGE") {
            return Some(value);
        }
    }
    for path in ["/etc/locale.conf", "/etc/default/locale"] {
        if let Ok(text) = fs::read_to_string(Path::new(path)) {
            for key in ["LANG", "LC_ALL", "LC_MESSAGES"] {
                if let Some(value) = parse_ini_value(&text, "", key) {
                    return Some(value);
                }
            }
        }
    }
    None
}

/// Detect the system UI language from locale environment variables, then
/// desktop configuration files. Anything unsupported falls back to English.
pub fn detect_system_language() -> Language {
    let lc_all = env_nonempty("LC_ALL");
    let lc_messages = env_nonempty("LC_MESSAGES");
    let lang = env_nonempty("LANG");
    let language = env_nonempty("LANGUAGE");

    let from_env = system_language_from_values(
        lc_all.as_deref(),
        lc_messages.as_deref(),
        lang.as_deref(),
        language.as_deref(),
    );

    // If there is any locale variable at all, trust the standard resolution.
    if lc_all.is_some() || lc_messages.is_some() || lang.is_some() || language.is_some() {
        return from_env;
    }

    if let Some(value) = locale_from_config_files() {
        if let Some(language) =
            locale_token_language(&value).or_else(|| language_from_priority_list(&value))
        {
            return language;
        }
    }
    Language::En
}

// ---------------------------------------------------------------------------
// Shared controller
// ---------------------------------------------------------------------------

pub struct SettingsController {
    prefs: Settings,
    system_dark: bool,
    system_language: Language,
    save_error: Option<String>,
    _task: Option<Task<()>>,
}

impl SettingsController {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let prefs = load_settings();
        let system_dark = detect_system_dark();
        let system_language = detect_system_language();
        let mut controller = Self {
            prefs,
            system_dark,
            system_language,
            save_error: None,
            _task: None,
        };
        controller.apply_runtime();

        // Watch the desktop while the app is running so "System" choices keep
        // following KDE/GTK theme and locale changes without a restart.
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1800))
                    .await;
                if this.update(cx, |this, cx| this.refresh_system(cx)).is_err() {
                    break;
                }
            }
        });
        controller._task = Some(task);
        controller
    }

    fn apply_runtime(&self) {
        theme::set_appearance(self.prefs.theme.resolve(self.system_dark));
        i18n::set_language(self.prefs.language.resolve(self.system_language));
    }

    pub fn theme_preference(&self) -> ThemePreference {
        self.prefs.theme
    }

    pub fn language_preference(&self) -> LanguagePreference {
        self.prefs.language
    }

    pub fn auto_hide_unavailable(&self) -> bool {
        self.prefs.auto_hide_unavailable
    }

    pub fn system_is_dark(&self) -> bool {
        self.system_dark
    }

    pub fn system_language(&self) -> Language {
        self.system_language
    }

    pub fn resolved_theme(&self) -> Appearance {
        self.prefs.theme.resolve(self.system_dark)
    }

    pub fn resolved_language(&self) -> Language {
        self.prefs.language.resolve(self.system_language)
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    pub fn set_theme(&mut self, theme: ThemePreference, cx: &mut Context<Self>) {
        if self.prefs.theme == theme {
            return;
        }
        self.prefs.theme = theme;
        self.apply_runtime();
        self.persist();
        cx.notify();
    }

    pub fn set_language(&mut self, language: LanguagePreference, cx: &mut Context<Self>) {
        if self.prefs.language == language {
            return;
        }
        self.prefs.language = language;
        self.apply_runtime();
        self.persist();
        cx.notify();
    }

    pub fn set_auto_hide_unavailable(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.prefs.auto_hide_unavailable == enabled {
            return;
        }
        self.prefs.auto_hide_unavailable = enabled;
        self.persist();
        cx.notify();
    }

    fn persist(&mut self) {
        self.save_error = match save_settings(&self.prefs) {
            Ok(()) => None,
            Err(err) => {
                log::error!("Failed to save settings: {err:#}");
                Some(format!("{err:#}"))
            }
        };
    }

    pub fn refresh_system(&mut self, cx: &mut Context<Self>) {
        let dark = detect_system_dark();
        let language = detect_system_language();
        if dark == self.system_dark && language == self.system_language {
            return;
        }
        self.system_dark = dark;
        self.system_language = language;
        self.apply_runtime();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_serialized_names() {
        let settings = Settings {
            version: 1,
            theme: ThemePreference::Light,
            language: LanguagePreference::English,
            auto_hide_unavailable: false,
        };
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains("\"theme\":\"light\""));
        assert!(json.contains("\"language\":\"en\""));
        assert!(json.contains("\"autoHideUnavailable\":false"));
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back, settings);

        let zh: Settings =
            serde_json::from_str(r#"{"version":1,"theme":"dark","language":"zh-CN"}"#).unwrap();
        assert_eq!(zh.theme, ThemePreference::Dark);
        assert_eq!(zh.language, LanguagePreference::Chinese);
        // Old settings files without the field default to hiding unavailable pages.
        assert!(zh.auto_hide_unavailable);

        let defaults: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.theme, ThemePreference::System);
        assert_eq!(defaults.language, LanguagePreference::System);
        assert!(defaults.auto_hide_unavailable);
    }

    #[test]
    fn preference_resolution() {
        assert_eq!(ThemePreference::System.resolve(true), Appearance::Dark);
        assert_eq!(ThemePreference::System.resolve(false), Appearance::Light);
        assert_eq!(ThemePreference::Dark.resolve(false), Appearance::Dark);
        assert_eq!(ThemePreference::Light.resolve(true), Appearance::Light);

        assert_eq!(
            LanguagePreference::System.resolve(Language::Zh),
            Language::Zh
        );
        assert_eq!(
            LanguagePreference::Chinese.resolve(Language::En),
            Language::Zh
        );
        assert_eq!(
            LanguagePreference::English.resolve(Language::Zh),
            Language::En
        );
    }

    #[test]
    fn kde_background_luminance() {
        let light = "[Colors:Window]\nBackgroundNormal=239,240,241\n";
        let dark = "[Colors:Window]\nBackgroundNormal=42,46,50\n";
        assert_eq!(kde_dark_from_text(light), Some(false));
        assert_eq!(kde_dark_from_text(dark), Some(true));
        let scheme = "[General]\nColorScheme=BreezeDark\n";
        assert_eq!(kde_dark_from_text(scheme), Some(true));
        assert_eq!(
            kde_dark_from_text("[General]\nColorScheme=BreezeLight\n"),
            Some(false)
        );
        assert_eq!(kde_dark_from_text(""), None);
    }

    #[test]
    fn gtk_settings_ini() {
        assert_eq!(
            gtk_ini_dark_from_text("[Settings]\ngtk-application-prefer-dark-theme=true\n"),
            Some(true)
        );
        assert_eq!(
            gtk_ini_dark_from_text("[Settings]\ngtk-application-prefer-dark-theme=false\n"),
            Some(false)
        );
        assert_eq!(
            gtk_ini_dark_from_text("[Settings]\ngtk-theme-name=Adwaita-dark\n"),
            Some(true)
        );
        assert_eq!(gtk_ini_dark_from_text("[Settings]\n"), None);
    }

    #[test]
    fn locale_resolution_prefers_zh_and_falls_back_to_english() {
        assert_eq!(
            system_language_from_values(None, None, Some("zh_CN.UTF-8"), None),
            Language::Zh
        );
        assert_eq!(
            system_language_from_values(None, None, Some("en_US.UTF-8"), None),
            Language::En
        );
        assert_eq!(
            system_language_from_values(None, None, Some("fr_FR.UTF-8"), Some("zh_CN:en")),
            Language::Zh
        );
        assert_eq!(
            system_language_from_values(None, None, Some("fr_FR.UTF-8"), None),
            Language::En
        );
        assert_eq!(
            system_language_from_values(Some("C"), None, Some("zh_CN.UTF-8"), Some("en_US")),
            Language::En
        );
        assert_eq!(
            system_language_from_values(None, Some("zh_TW.UTF-8"), Some("en_US"), None),
            Language::Zh
        );
        assert_eq!(
            language_from_priority_list("fr_FR:zh_CN:en_US"),
            Some(Language::Zh)
        );
    }
}
