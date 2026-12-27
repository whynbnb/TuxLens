//! Desktop application discovery and per-application process grouping.
//!
//! We parse `.desktop` files ourselves (no GIO / GTK dependency) and match
//! running processes by Flatpak ID, systemd application scope, executable
//! name and process name. The result is a lightweight AppGroup list used by
//! the "Apps" view; unknown desktop-kind processes fall back to their own
//! executable so nothing disappears.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use crate::i18n;
use crate::model::{ProcessInfo, ProcessKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopApp {
    pub id: String,
    pub name: String,
    pub name_zh: String,
    pub comment: String,
    pub comment_zh: String,
    pub exec: String,
    pub icon: String,
    pub wm_class: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AppIndex {
    apps: HashMap<String, DesktopApp>,
    by_exec: HashMap<String, String>,
    by_wm_class: HashMap<String, String>,
}

impl AppIndex {
    pub fn load() -> Self {
        let mut index = Self::default();
        let mut dirs = Vec::new();
        if let Ok(data_dirs) = std::env::var("XDG_DATA_DIRS") {
            for dir in data_dirs.split(':').filter(|d| !d.is_empty()) {
                dirs.push(PathBuf::from(dir).join("applications"));
            }
        } else {
            dirs.push(PathBuf::from("/usr/local/share/applications"));
            dirs.push(PathBuf::from("/usr/share/applications"));
        }
        if let Ok(data_home) = std::env::var("XDG_DATA_HOME") {
            if !data_home.is_empty() {
                dirs.push(PathBuf::from(&data_home).join("applications"));
                dirs.push(PathBuf::from(&data_home).join("flatpak/exports/share/applications"));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".local/share/applications"));
            dirs.push(PathBuf::from(&home).join(".local/share/flatpak/exports/share/applications"));
        }
        dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
        dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));

        let mut seen = std::collections::HashSet::new();
        for dir in dirs {
            if !seen.insert(dir.clone()) || !dir.is_dir() {
                continue;
            }
            collect_desktop_files(&dir, 0, &mut |path| {
                let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
                    return;
                };
                let Ok(content) = fs::read_to_string(&path) else {
                    return;
                };
                if let Some(app) = parse_desktop_file(&content, id) {
                    index.insert(app);
                }
            });
        }
        index
    }

    #[cfg(test)]
    pub fn from_desktop_files(files: &[(&str, &str)]) -> Self {
        let mut index = Self::default();
        for (id, content) in files {
            if let Some(app) = parse_desktop_file(content, id) {
                index.insert(app);
            }
        }
        index
    }

    fn insert(&mut self, app: DesktopApp) {
        let key = app.id.to_ascii_lowercase();
        if let Some(binary) = exec_binary(&app.exec) {
            let base = binary
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !base.is_empty() {
                self.by_exec.insert(base.clone(), key.clone());
                if let Some(stem) = base.strip_suffix("-bin") {
                    self.by_exec.entry(stem.to_string()).or_insert(key.clone());
                }
            }
        }
        if let Some(wm) = &app.wm_class {
            self.by_wm_class
                .insert(wm.to_ascii_lowercase(), key.clone());
        }
        self.apps.insert(key, app);
    }

    fn app_by_id(&self, id: &str) -> Option<&DesktopApp> {
        let lower = id.to_ascii_lowercase();
        if let Some(app) = self.apps.get(&lower) {
            return Some(app);
        }
        for prefix in ["gnome-", "kde-", "app-", "snap."] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                if let Some(app) = self.apps.get(rest) {
                    return Some(app);
                }
            }
        }
        if lower.contains('.') {
            if let Some((_, rest)) = lower.rsplit_once('/') {
                if let Some(app) = self.apps.get(rest) {
                    return Some(app);
                }
            }
        }
        None
    }

    fn app_by_exec(&self, name: &str) -> Option<&DesktopApp> {
        let lower = name.to_ascii_lowercase();
        if let Some(key) = self
            .by_exec
            .get(&lower)
            .or_else(|| self.by_wm_class.get(&lower))
        {
            return self.apps.get(key);
        }
        let alias = match lower.as_str() {
            "firefox-bin" => "firefox",
            "soffice.bin" | "oosplash" => "libreoffice",
            "chrome" => "google-chrome-stable",
            _ => return None,
        };
        self.by_exec.get(alias).and_then(|key| self.apps.get(key))
    }

    fn identify(&self, process: &ProcessInfo) -> Option<ResolvedApp> {
        let flatpak = flatpak_app_id(&process.cgroup, &process.cmdline);
        let scope = cgroup_app_base(&process.cgroup);

        let mut matched = flatpak
            .as_deref()
            .and_then(|id| self.app_by_id(id))
            .or_else(|| {
                scope
                    .as_deref()
                    .and_then(|base| self.app_by_id(base).or_else(|| self.app_by_exec(base)))
            });

        if matched.is_none() {
            let mut candidates = Vec::new();
            if let Some(exe) = Path::new(&process.exe).file_name() {
                candidates.push(exe.to_string_lossy().into_owned());
            }
            candidates.push(process.name.clone());
            for candidate in &candidates {
                if let Some(app) = self.app_by_exec(candidate) {
                    matched = Some(app);
                    break;
                }
            }
        }

        if let Some(app) = matched {
            return Some(ResolvedApp {
                key: format!("desktop:{}", app.id.to_ascii_lowercase()),
                desktop_id: Some(app.id.clone()),
                identifier: app.id.clone(),
                name_zh: app.name_zh.clone(),
                name_en: app.name.clone(),
                comment_zh: app.comment_zh.clone(),
                comment_en: app.comment.clone(),
                icon: app.icon.clone(),
                exe: if process.exe.is_empty() {
                    process.name.clone()
                } else {
                    process.exe.clone()
                },
            });
        }

        if let Some(id) = flatpak {
            let pretty = pretty_app_name(&id);
            return Some(ResolvedApp {
                key: format!("flatpak:{}", id.to_ascii_lowercase()),
                desktop_id: None,
                identifier: id.clone(),
                name_zh: pretty.clone(),
                name_en: pretty,
                comment_zh: "Flatpak 应用".into(),
                comment_en: "Flatpak application".into(),
                icon: "cube".into(),
                exe: if process.exe.is_empty() {
                    process.name.clone()
                } else {
                    process.exe.clone()
                },
            });
        }

        // A process classified as a desktop app but without a desktop entry
        // (custom launcher, script, wine app, ...) still gets its own row.
        if process.kind == ProcessKind::Desktop
            || (scope.is_some()
                && process.kind != ProcessKind::Kernel
                && process.kind != ProcessKind::System)
        {
            let key_name = Path::new(&process.exe)
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| process.name.to_ascii_lowercase());
            let name = if process.name.is_empty() {
                key_name.clone()
            } else {
                process.name.clone()
            };
            return Some(ResolvedApp {
                key: format!("proc:{}", key_name),
                desktop_id: None,
                identifier: if process.exe.is_empty() {
                    process.name.clone()
                } else {
                    process.exe.clone()
                },
                name_zh: name.clone(),
                name_en: name,
                comment_zh: String::new(),
                comment_en: String::new(),
                icon: "monitor".into(),
                exe: if process.exe.is_empty() {
                    process.name.clone()
                } else {
                    process.exe.clone()
                },
            });
        }

        None
    }
}

#[derive(Clone, Debug)]
struct ResolvedApp {
    key: String,
    desktop_id: Option<String>,
    identifier: String,
    name_zh: String,
    name_en: String,
    comment_zh: String,
    comment_en: String,
    icon: String,
    exe: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppGroup {
    pub key: String,
    pub desktop_id: Option<String>,
    pub identifier: String,
    pub name_zh: String,
    pub name_en: String,
    pub comment_zh: String,
    pub comment_en: String,
    pub icon: String,
    pub exe: String,
    pub pids: Vec<u32>,
    pub process_names: Vec<String>,
    pub cpu: f32,
    pub memory: u64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
}

impl AppGroup {
    pub fn name(&self) -> &str {
        if i18n::is_zh() {
            &self.name_zh
        } else {
            &self.name_en
        }
    }

    pub fn comment(&self) -> &str {
        if i18n::is_zh() {
            &self.comment_zh
        } else {
            &self.comment_en
        }
    }

    fn matches_query(&self, needle: &str) -> bool {
        self.name_zh.to_ascii_lowercase().contains(needle)
            || self.name_en.to_ascii_lowercase().contains(needle)
            || self.identifier.to_ascii_lowercase().contains(needle)
            || self.exe.to_ascii_lowercase().contains(needle)
            || self
                .process_names
                .iter()
                .any(|name| name.to_ascii_lowercase().contains(needle))
    }
}

pub fn build_app_groups(processes: &[ProcessInfo], index: &AppIndex, query: &str) -> Vec<AppGroup> {
    let needle = query.trim().to_ascii_lowercase();
    let mut groups: BTreeMap<String, AppGroup> = BTreeMap::new();
    for process in processes {
        let Some(identity) = index.identify(process) else {
            continue;
        };
        let group = groups
            .entry(identity.key.clone())
            .or_insert_with(|| AppGroup {
                key: identity.key,
                desktop_id: identity.desktop_id,
                identifier: identity.identifier,
                name_zh: identity.name_zh,
                name_en: identity.name_en,
                comment_zh: identity.comment_zh,
                comment_en: identity.comment_en,
                icon: identity.icon,
                exe: identity.exe,
                pids: Vec::new(),
                process_names: Vec::new(),
                cpu: 0.0,
                memory: 0,
                disk_read_bps: 0.0,
                disk_write_bps: 0.0,
            });
        if !group.pids.contains(&process.pid) {
            group.pids.push(process.pid);
            group.process_names.push(process.name.clone());
        }
        group.cpu += process.cpu_percent;
        group.memory = group.memory.saturating_add(process.rss_bytes);
        group.disk_read_bps += process.disk_read_bps;
        group.disk_write_bps += process.disk_write_bps;
    }
    let mut groups: Vec<AppGroup> = groups
        .into_values()
        .filter(|group| needle.is_empty() || group.matches_query(&needle))
        .collect();
    groups.sort_by(|a, b| {
        b.cpu
            .total_cmp(&a.cpu)
            .then_with(|| b.memory.cmp(&a.memory))
            .then_with(|| {
                a.name_en
                    .to_ascii_lowercase()
                    .cmp(&b.name_en.to_ascii_lowercase())
            })
    });
    groups
}

fn collect_desktop_files(dir: &Path, depth: usize, visit: &mut impl FnMut(PathBuf)) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_desktop_files(&path, depth + 1, visit);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("desktop") {
            visit(path);
        }
    }
}

fn parse_desktop_file(content: &str, id: &str) -> Option<DesktopApp> {
    let mut in_main = false;
    let mut seen_main = false;
    let mut fields: HashMap<String, String> = HashMap::new();
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]" && !seen_main;
            if in_main {
                seen_main = true;
            }
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        fields
            .entry(key.trim().to_string())
            .or_insert_with(|| value.trim().to_string());
    }
    if let Some(kind) = fields.get("Type") {
        if kind != "Application" {
            return None;
        }
    }
    for hidden in ["Hidden", "NoDisplay"] {
        if fields
            .get(hidden)
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
        {
            return None;
        }
    }
    let name = fields
        .get("Name")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.to_string());
    let name_zh = localized_field(&fields, "Name", "zh_CN")
        .or_else(|| localized_field(&fields, "Name", "zh"))
        .unwrap_or_else(|| name.clone());
    let comment = fields.get("Comment").cloned().unwrap_or_default();
    let comment_zh = localized_field(&fields, "Comment", "zh_CN")
        .or_else(|| localized_field(&fields, "Comment", "zh"))
        .unwrap_or_else(|| comment.clone());
    let wm_class = fields
        .get("StartupWMClass")
        .cloned()
        .filter(|s| !s.is_empty());
    Some(DesktopApp {
        id: id.to_string(),
        name,
        name_zh,
        comment,
        comment_zh,
        exec: fields.get("Exec").cloned().unwrap_or_default(),
        icon: fields.get("Icon").cloned().unwrap_or_default(),
        wm_class,
    })
}

fn localized_field(fields: &HashMap<String, String>, key: &str, locale: &str) -> Option<String> {
    fields
        .get(&format!("{key}[{locale}]"))
        .cloned()
        .filter(|s| !s.is_empty())
}

fn exec_tokens(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = exec.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    current.push(ch);
                }
            }
            None => {
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                } else if ch.is_whitespace() {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                } else {
                    current.push(ch);
                }
            }
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn exec_binary(exec: &str) -> Option<PathBuf> {
    let tokens = exec_tokens(exec);
    let mut index = 0usize;
    while index < tokens.len() {
        let token = &tokens[index];
        if token == "env" {
            index += 1;
            continue;
        }
        if is_env_assignment(token) {
            index += 1;
            continue;
        }
        break;
    }
    let token = tokens.get(index)?;
    if token.starts_with('%') {
        return None;
    }
    let base = Path::new(token).file_name()?.to_string_lossy();
    if matches!(base.as_ref(), "flatpak" | "snap" | "sh" | "bash" | "env") {
        return None;
    }
    Some(PathBuf::from(token))
}

fn is_env_assignment(token: &str) -> bool {
    let Some((key, _)) = token.split_once('=') else {
        return false;
    };
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && key
            .chars()
            .next()
            .map(|c| c.is_ascii_uppercase() || c == '_')
            .unwrap_or(false)
}

/// Extract a Flatpak application ID from a systemd cgroup or `flatpak run`
/// command line.
pub fn flatpak_app_id(cgroup: &str, cmdline: &str) -> Option<String> {
    let lower = cgroup.to_ascii_lowercase();
    let marker = "app-flatpak-";
    if let Some(pos) = lower.find(marker) {
        let rest = &cgroup[pos + marker.len()..];
        let rest = rest.split('/').next().unwrap_or(rest);
        let rest = rest.strip_suffix(".scope").unwrap_or(rest);
        let base = strip_trailing_pid(rest);
        if !base.is_empty() {
            return Some(base.to_string());
        }
    }
    let tokens: Vec<&str> = cmdline.split_whitespace().collect();
    let run_pos = tokens.iter().position(|tok| *tok == "run")?;
    let flatpak_pos = tokens[..run_pos]
        .iter()
        .rposition(|tok| tok.ends_with("flatpak"))?;
    if flatpak_pos >= run_pos {
        return None;
    }
    for token in tokens.iter().skip(run_pos + 1) {
        if token.starts_with('-') {
            continue;
        }
        if token.contains('.') && !token.contains('/') {
            return Some((*token).to_string());
        }
        // Options with arguments appear before the app id; stop if we hit a
        // path or something that clearly isn't an app ID.
        if token.starts_with('/') {
            break;
        }
    }
    None
}

/// Extract the application name from a systemd `app-*.scope` cgroup segment.
pub fn cgroup_app_base(cgroup: &str) -> Option<String> {
    for segment in cgroup.split('/') {
        if let Some(rest) = segment.strip_prefix("app-") {
            let rest = rest.strip_suffix(".scope").unwrap_or(rest);
            let base = strip_trailing_pid(rest);
            if !base.is_empty() {
                return Some(base.to_string());
            }
        }
    }
    None
}

fn strip_trailing_pid(value: &str) -> &str {
    value
        .rsplit_once('-')
        .filter(|(_, tail)| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()))
        .map(|(head, _)| head)
        .unwrap_or(value)
}

fn pretty_app_name(id: &str) -> String {
    let tail = id.rsplit('.').next().unwrap_or(id);
    tail.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_parsing() {
        let content = "[Desktop Entry]\nType=Application\nName=Files\nName[zh_CN]=文件\n\
Comment=Browse files\nComment[zh_CN]=浏览文件\nExec=env GTK_THEME=Adwaita /usr/bin/nautilus --new-window %U\n\
Icon=org.gnome.Nautilus\nStartupWMClass=org.gnome.Nautilus\n\n[Desktop Action New]\nName=New Window\n";
        let app = parse_desktop_file(content, "org.gnome.Nautilus").unwrap();
        assert_eq!(app.name, "Files");
        assert_eq!(app.name_zh, "文件");
        assert_eq!(app.comment_zh, "浏览文件");
        assert_eq!(app.wm_class.as_deref(), Some("org.gnome.Nautilus"));
        let path = exec_binary(&app.exec).unwrap();
        assert_eq!(path.file_name().unwrap(), "nautilus");

        let hidden = "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\n";
        assert!(parse_desktop_file(hidden, "hidden").is_none());
        let link = "[Desktop Entry]\nType=Link\nName=Link\n";
        assert!(parse_desktop_file(link, "link").is_none());
    }

    #[test]
    fn flatpak_and_cgroup_ids() {
        assert_eq!(
            flatpak_app_id(
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-org.mozilla.firefox-1234.scope",
                "firefox"
            )
            .as_deref(),
            Some("org.mozilla.firefox")
        );
        assert_eq!(
            flatpak_app_id(
                "",
                "/usr/bin/flatpak run --branch=stable org.gnome.Calculator"
            )
            .as_deref(),
            Some("org.gnome.Calculator")
        );
        assert_eq!(
            cgroup_app_base(
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox-200.scope"
            )
            .as_deref(),
            Some("firefox")
        );
        assert_eq!(
            cgroup_app_base(
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-gnome-org.gnome.Nautilus-42.scope"
            )
            .as_deref(),
            Some("gnome-org.gnome.Nautilus")
        );
        assert_eq!(cgroup_app_base("/init.scope"), None);
    }

    #[test]
    fn app_grouping_uses_desktop_entries_and_fallback() {
        let index = AppIndex::from_desktop_files(&[(
            "firefox",
            "[Desktop Entry]\nType=Application\nName=Firefox\nName[zh_CN]=火狐\nExec=firefox %u\n",
        )]);
        let proc = |pid: u32, name: &str, exe: &str, cgroup: &str| ProcessInfo {
            pid,
            ppid: 1,
            name: name.into(),
            exe: exe.into(),
            cmdline: exe.into(),
            user: "alice".into(),
            uid: 1000,
            kind: ProcessKind::Desktop,
            state: 'S',
            threads: 1,
            nice: 0,
            has_tty: false,
            cgroup: cgroup.into(),
            start_time: 0,
            cpu_percent: 2.0,
            rss_bytes: 100 * 1024 * 1024,
            virtual_bytes: 0,
            shared_bytes: 0,
            private_bytes: 0,
            disk_read_bps: 1.0,
            disk_write_bps: 2.0,
            priority: 20,
            cpu_user_secs: 0.0,
            cpu_system_secs: 0.0,
            pss_bytes: None,
            swap_bytes: None,
            open_fds: None,
            thread_list: Vec::new(),
        };
        let processes = vec![
            proc(
                10,
                "firefox-bin",
                "/usr/lib/firefox/firefox",
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox-10.scope",
            ),
            proc(
                11,
                "Isolated Web Co",
                "/usr/lib/firefox/firefox",
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox-10.scope",
            ),
            proc(20, "mystery-app", "/opt/mystery/mystery-app", "/"),
        ];
        let groups = build_app_groups(&processes, &index, "");
        assert_eq!(groups.len(), 2);
        let firefox = groups.iter().find(|g| g.key == "desktop:firefox").unwrap();
        assert_eq!(firefox.pids, vec![10, 11]);
        assert!((firefox.cpu - 4.0).abs() < 0.01);
        assert_eq!(firefox.memory, 200 * 1024 * 1024);
        let fallback = groups.iter().find(|g| g.key == "proc:mystery-app").unwrap();
        assert_eq!(fallback.pids, vec![20]);

        let filtered = build_app_groups(&processes, &index, "火狐");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].key, "desktop:firefox");
    }
}
