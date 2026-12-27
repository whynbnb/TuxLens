//! System service discovery and control.
//!
//! TuxLens reads service state through the standard `systemctl` (system and
//! user scopes) and `rc-status` commands, and only runs these commands when the
//! Services view is opened or explicitly refreshed. Starting, stopping,
//! restarting, enabling or disabling a service always happens after an
//! explicit confirmation in the UI; system-scope actions may ask for
//! authentication through the desktop's polkit agent.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::i18n;
use crate::tf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceManager {
    Systemd,
    OpenRc,
}

impl ServiceManager {
    pub fn label(self) -> &'static str {
        match self {
            ServiceManager::Systemd => "systemd",
            ServiceManager::OpenRc => "OpenRC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceScope {
    System,
    User,
}

impl ServiceScope {
    pub fn label(self) -> &'static str {
        match self {
            ServiceScope::System => i18n::tr("系统", "System"),
            ServiceScope::User => i18n::tr("用户", "User"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServiceInfo {
    /// Unit name for systemd (`foo.service`) or init script name for OpenRC.
    pub name: String,
    pub description: String,
    pub scope: ServiceScope,
    pub manager: ServiceManager,
    /// systemd load state (`loaded`, `masked`, ...); empty for OpenRC.
    pub load: String,
    /// `active`, `inactive`, `failed`, `activating`, ...
    pub active: String,
    /// `running`, `exited`, `dead`, `started`, `stopped`, ...
    pub sub: String,
    /// `enabled`, `disabled`, `static`, `masked`, `—`, `enabled`/`disabled` (OpenRC).
    pub enabled: String,
}

impl ServiceInfo {
    pub fn is_active(&self) -> bool {
        self.active == "active"
    }

    pub fn is_running(&self) -> bool {
        self.active == "active"
            && (self.sub.is_empty()
                || matches!(
                    self.sub.as_str(),
                    "running" | "exited" | "started" | "listening"
                ))
    }

    pub fn is_failed(&self) -> bool {
        self.active == "failed" || self.sub == "crashed"
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.starts_with("enabled") || self.enabled == "yes"
    }

    pub fn can_enable(&self) -> bool {
        self.enabled.starts_with("disabled") || self.enabled == "no"
    }

    pub fn can_disable(&self) -> bool {
        self.is_enabled()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
}

impl ServiceAction {
    pub fn label(self) -> &'static str {
        match self {
            ServiceAction::Start => i18n::tr("启动", "Start"),
            ServiceAction::Stop => i18n::tr("停止", "Stop"),
            ServiceAction::Restart => i18n::tr("重启", "Restart"),
            ServiceAction::Enable => i18n::tr("启用", "Enable"),
            ServiceAction::Disable => i18n::tr("禁用", "Disable"),
        }
    }

    pub fn past_verb(self) -> &'static str {
        match self {
            ServiceAction::Start => i18n::tr("已启动", "Started"),
            ServiceAction::Stop => i18n::tr("已停止", "Stopped"),
            ServiceAction::Restart => i18n::tr("已重启", "Restarted"),
            ServiceAction::Enable => i18n::tr("已启用", "Enabled"),
            ServiceAction::Disable => i18n::tr("已禁用", "Disabled"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ServiceAction::Start => "play",
            ServiceAction::Stop => "pause",
            ServiceAction::Restart => "refresh",
            ServiceAction::Enable => "check",
            ServiceAction::Disable => "x",
        }
    }

    pub fn confirm_title(self, name: &str) -> String {
        match self {
            ServiceAction::Start => tf!("启动服务“{name}”？", "Start service “{name}”?"),
            ServiceAction::Stop => tf!("停止服务“{name}”？", "Stop service “{name}”?"),
            ServiceAction::Restart => tf!("重启服务“{name}”？", "Restart service “{name}”?"),
            ServiceAction::Enable => tf!("启用服务“{name}”？", "Enable service “{name}”?"),
            ServiceAction::Disable => tf!("禁用服务“{name}”？", "Disable service “{name}”?"),
        }
    }
}

/// Messages sent from background service worker threads back to the UI.
pub enum ServiceMessage {
    List(Result<Vec<ServiceInfo>, String>),
    Action {
        name: String,
        action: ServiceAction,
        result: Result<String, String>,
    },
}

pub fn detect_manager() -> Option<ServiceManager> {
    if Path::new("/run/systemd/system").is_dir() {
        Some(ServiceManager::Systemd)
    } else if Path::new("/run/openrc").is_dir() || Path::new("/etc/init.d").is_dir() {
        Some(ServiceManager::OpenRc)
    } else {
        None
    }
}

pub fn load_services() -> Result<Vec<ServiceInfo>, String> {
    match detect_manager() {
        Some(ServiceManager::Systemd) => load_systemd(),
        Some(ServiceManager::OpenRc) => load_openrc(),
        None => Err(i18n::tr(
            "未检测到 systemd 或 OpenRC",
            "Neither systemd nor OpenRC was detected",
        )
        .to_string()),
    }
}

fn load_systemd() -> Result<Vec<ServiceInfo>, String> {
    let mut services = Vec::new();
    let mut system_error = None;
    for (scope, user) in [(ServiceScope::System, false), (ServiceScope::User, true)] {
        let enabled = run_systemctl(
            user,
            &[
                "list-unit-files",
                "--type=service",
                "--no-legend",
                "--no-pager",
                "--plain",
            ],
        )
        .map(|output| parse_unit_files(&output))
        .unwrap_or_default();
        match run_systemctl(
            user,
            &[
                "list-units",
                "--type=service",
                "--all",
                "--no-legend",
                "--no-pager",
                "--plain",
            ],
        ) {
            Ok(output) => {
                for mut service in parse_systemd_units(&output, scope) {
                    service.enabled = enabled
                        .get(&service.name)
                        .cloned()
                        .unwrap_or_else(|| "—".into());
                    services.push(service);
                }
            }
            Err(err) => {
                if scope == ServiceScope::System {
                    system_error = Some(err);
                }
            }
        }
    }
    if services.is_empty() {
        if let Some(err) = system_error {
            return Err(err);
        }
    }
    sort_services(&mut services);
    Ok(services)
}

fn load_openrc() -> Result<Vec<ServiceInfo>, String> {
    let output = run_command("rc-status", &["--all", "--no-color"])?;
    let mut services = Vec::new();
    for (name, status) in parse_rc_status(&output) {
        let (active, sub) = match status.as_str() {
            "started" => ("active", "started"),
            "crashed" => ("failed", "crashed"),
            "starting" | "stopping" => ("activating", status.as_str()),
            _ => ("inactive", "stopped"),
        };
        let enabled = if openrc_enabled(&name) {
            "enabled"
        } else {
            "disabled"
        };
        services.push(ServiceInfo {
            description: String::new(),
            name,
            scope: ServiceScope::System,
            manager: ServiceManager::OpenRc,
            load: String::new(),
            active: active.to_string(),
            sub: sub.to_string(),
            enabled: enabled.to_string(),
        });
    }
    sort_services(&mut services);
    Ok(services)
}

fn sort_services(services: &mut [ServiceInfo]) {
    let active_rank = |service: &ServiceInfo| -> u8 {
        if service.is_running() {
            0
        } else if service.is_failed() {
            1
        } else if service.is_active() {
            2
        } else {
            3
        }
    };
    services.sort_by(|a, b| {
        let scope_rank = |scope: ServiceScope| match scope {
            ServiceScope::System => 0u8,
            ServiceScope::User => 1u8,
        };
        scope_rank(a.scope)
            .cmp(&scope_rank(b.scope))
            .then_with(|| active_rank(a).cmp(&active_rank(b)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

fn openrc_enabled(name: &str) -> bool {
    let Ok(entries) = fs::read_dir("/etc/runlevels") else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| entry.path().join(name).exists())
}

pub fn perform_action(service: &ServiceInfo, action: ServiceAction) -> Result<String, String> {
    match service.manager {
        ServiceManager::Systemd => {
            let user = service.scope == ServiceScope::User;
            let verb = match action {
                ServiceAction::Start => "start",
                ServiceAction::Stop => "stop",
                ServiceAction::Restart => "restart",
                ServiceAction::Enable => "enable",
                ServiceAction::Disable => "disable",
            };
            run_systemctl(user, &[verb, &service.name])
        }
        ServiceManager::OpenRc => match action {
            ServiceAction::Start => run_command("rc-service", &[&service.name, "start"]),
            ServiceAction::Stop => run_command("rc-service", &[&service.name, "stop"]),
            ServiceAction::Restart => run_command("rc-service", &[&service.name, "restart"]),
            ServiceAction::Enable => run_command("rc-update", &["add", &service.name, "default"]),
            ServiceAction::Disable => run_command("rc-update", &["del", &service.name, "default"]),
        },
    }
}

fn run_systemctl(user: bool, args: &[&str]) -> Result<String, String> {
    let mut full: Vec<&str> = Vec::with_capacity(args.len() + 1);
    if user {
        full.push("--user");
    }
    full.extend_from_slice(args);
    run_command("systemctl", &full)
}

fn run_command(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|err| format!("{program}: {err}"))?;
    if output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok(if stdout.is_empty() {
            "ok".into()
        } else {
            stdout
        })
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let message = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("{program} exited with {}", output.status)
        };
        Err(message)
    }
}

pub fn parse_systemd_units(content: &str, scope: ServiceScope) -> Vec<ServiceInfo> {
    let mut services = Vec::new();
    for raw in content.lines() {
        let line = raw.trim().trim_start_matches(['●', '*', ' ']).trim();
        if line.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        let name = tokens[0];
        if !name.ends_with(".service") {
            continue;
        }
        let load = tokens[1];
        if load == "not-found" {
            continue;
        }
        let description = if tokens.len() > 4 {
            tokens[4..].join(" ")
        } else {
            String::new()
        };
        services.push(ServiceInfo {
            name: name.to_string(),
            description,
            scope,
            manager: ServiceManager::Systemd,
            load: load.to_string(),
            active: tokens[2].to_string(),
            sub: tokens[3].to_string(),
            enabled: "—".into(),
        });
    }
    services
}

pub fn parse_unit_files(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in content.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        let name = tokens[0];
        if !name.ends_with(".service") {
            continue;
        }
        map.insert(name.to_string(), tokens[1].to_string());
    }
    map
}

pub fn parse_rc_status(content: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in content.lines() {
        let Some(open) = line.find('[') else {
            continue;
        };
        let Some(close) = line[open..].find(']') else {
            continue;
        };
        let name = line[..open].trim();
        if name.is_empty() || name.starts_with("Runlevel") {
            continue;
        }
        let status = line[open + 1..open + close].trim();
        if status.is_empty() {
            continue;
        }
        rows.push((name.to_string(), status.to_string()));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_units_parsing() {
        let sample = "\
accounts-daemon.service                               loaded    active   running Accounts Service
alsa-state.service                                    loaded    inactive dead    Manage Sound Card State
broken.service                                        not-found inactive dead    broken.service
● failed-job.service                                   loaded    failed   failed  A failed job
app-firefox@123.service                               loaded    active   running Firefox - Web browser
";
        let rows = parse_systemd_units(sample, ServiceScope::System);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, "accounts-daemon.service");
        assert_eq!(rows[0].description, "Accounts Service");
        assert_eq!(rows[0].active, "active");
        assert_eq!(rows[0].sub, "running");
        assert!(rows[0].is_running());
        assert_eq!(rows[1].name, "alsa-state.service");
        assert_eq!(rows[1].description, "Manage Sound Card State");
        assert!(rows[1].is_active() == false);
        // Failed rows may carry a leading marker that must be stripped.
        assert_eq!(rows[2].name, "failed-job.service");
        assert_eq!(rows[2].active, "failed");
        assert!(rows[2].is_failed());
        assert_eq!(rows[3].name, "app-firefox@123.service");
    }

    #[test]
    fn unit_files_parsing() {
        let sample = "\
accounts-daemon.service                      enabled         enabled
alsa-restore.service                         static          -
foo.service                                  disabled        enabled
not-a-service.timer                          enabled         enabled
bar.service                                  masked          enabled
";
        let map = parse_unit_files(sample);
        assert_eq!(map.len(), 4);
        assert_eq!(
            map.get("accounts-daemon.service").map(String::as_str),
            Some("enabled")
        );
        assert_eq!(
            map.get("alsa-restore.service").map(String::as_str),
            Some("static")
        );
        assert_eq!(map.get("foo.service").map(String::as_str), Some("disabled"));
        assert_eq!(map.get("bar.service").map(String::as_str), Some("masked"));
        assert!(!map.contains_key("not-a-service.timer"));
    }

    #[test]
    fn rc_status_parsing() {
        let sample = "\
Runlevel: boot
 acpid                                                        [  started  ]
Runlevel: default
 NetworkManager                                               [  started  ]
 crond                                                        [  stopped  ]
 local                                                        [  crashed  ]
";
        let rows = parse_rc_status(sample);
        assert_eq!(
            rows,
            vec![
                ("acpid".to_string(), "started".to_string()),
                ("NetworkManager".to_string(), "started".to_string()),
                ("crond".to_string(), "stopped".to_string()),
                ("local".to_string(), "crashed".to_string()),
            ]
        );
    }

    #[test]
    fn service_state_helpers() {
        let make = |active: &str, sub: &str, enabled: &str| ServiceInfo {
            name: "demo.service".into(),
            description: String::new(),
            scope: ServiceScope::System,
            manager: ServiceManager::Systemd,
            load: "loaded".into(),
            active: active.into(),
            sub: sub.into(),
            enabled: enabled.into(),
        };
        let running = make("active", "running", "enabled");
        assert!(running.is_running());
        assert!(running.is_enabled());
        assert!(running.can_disable());
        assert!(!running.can_enable());
        let disabled = make("inactive", "dead", "disabled");
        assert!(!disabled.is_running());
        assert!(disabled.can_enable());
        assert!(!disabled.can_disable());
        let failed = make("failed", "failed", "static");
        assert!(failed.is_failed());
        assert!(!failed.can_enable());
        assert!(!failed.can_disable());
    }
}
