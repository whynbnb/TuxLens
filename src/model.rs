//! Core domain model for TuxLens.
//!
//! Everything in this module is UI-independent and unit tested.  The important
//! piece is the composable group engine at the bottom: a group is either a
//! static member list or a boolean condition tree (AND / OR / NOT, nested
//! groups, rule-library references and group references), optionally expanded
//! to descendants.

use std::collections::{HashMap, HashSet, VecDeque};

use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::i18n::{self, tr};
use crate::tf;

// ---------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessKind {
    Kernel,
    System,
    Desktop,
    Service,
    Other,
}

impl ProcessKind {
    pub fn label(self) -> &'static str {
        match self {
            ProcessKind::Kernel => tr("内核线程", "Kernel thread"),
            ProcessKind::System => tr("系统服务", "System service"),
            ProcessKind::Desktop => tr("桌面应用", "Desktop app"),
            ProcessKind::Service => tr("用户服务", "User service"),
            ProcessKind::Other => tr("其他进程", "Other process"),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ProcessKind::Kernel => tr("内核", "Kernel"),
            ProcessKind::System => tr("系统", "System"),
            ProcessKind::Desktop => tr("桌面", "Desktop"),
            ProcessKind::Service => tr("服务", "Service"),
            ProcessKind::Other => tr("其他", "Other"),
        }
    }

    pub fn from_id(value: &str) -> Option<ProcessKind> {
        match value.trim().to_ascii_lowercase().as_str() {
            "kernel" => Some(ProcessKind::Kernel),
            "system" | "sys" => Some(ProcessKind::System),
            "desktop" | "app" => Some(ProcessKind::Desktop),
            "service" => Some(ProcessKind::Service),
            "other" => Some(ProcessKind::Other),
            _ => None,
        }
    }

    pub fn category(self) -> ProcessCategory {
        match self {
            ProcessKind::Kernel | ProcessKind::System => ProcessCategory::System,
            ProcessKind::Desktop => ProcessCategory::Desktop,
            ProcessKind::Service => ProcessCategory::Service,
            ProcessKind::Other => ProcessCategory::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessCategory {
    System,
    Desktop,
    Service,
    Other,
}

impl ProcessCategory {
    pub const ALL: [ProcessCategory; 4] = [
        ProcessCategory::System,
        ProcessCategory::Desktop,
        ProcessCategory::Service,
        ProcessCategory::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ProcessCategory::System => tr("系统核心", "System Core"),
            ProcessCategory::Desktop => tr("桌面应用", "Desktop Apps"),
            ProcessCategory::Service => tr("用户服务", "User Services"),
            ProcessCategory::Other => tr("其他进程", "Other Processes"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThreadInfo {
    pub tid: u32,
    pub name: String,
    pub state: char,
    /// 100% = one fully occupied logical core (can exceed 100%).
    pub cpu_percent: f32,
    pub nice: i32,
    pub priority: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub exe: String,
    pub cmdline: String,
    pub user: String,
    pub uid: u32,
    pub kind: ProcessKind,
    pub state: char,
    pub threads: u32,
    pub nice: i32,
    pub has_tty: bool,
    pub cgroup: String,
    /// Unix epoch seconds.
    pub start_time: u64,
    /// 100% = one fully occupied logical core (can exceed 100%).
    pub cpu_percent: f32,
    pub rss_bytes: u64,
    pub virtual_bytes: u64,
    pub shared_bytes: u64,
    pub private_bytes: u64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    /// Kernel priority value from `/proc/PID/stat` (field 18).
    pub priority: i32,
    /// Accumulated CPU time from `/proc/PID/stat`, in seconds.
    pub cpu_user_secs: f64,
    pub cpu_system_secs: f64,
    /// Populated for the selected process only (from `smaps_rollup`).
    pub pss_bytes: Option<u64>,
    pub swap_bytes: Option<u64>,
    pub open_fds: Option<u32>,
    /// Per-thread breakdown, populated for the selected process only.
    pub thread_list: Vec<ThreadInfo>,
}

impl ProcessInfo {
    /// Stable keys used by static group members.
    pub fn identity_keys(&self) -> Vec<String> {
        let mut keys = Vec::with_capacity(2);
        if !self.exe.is_empty() {
            keys.push(exe_key(&self.exe));
        }
        keys.push(name_key(&self.name));
        keys
    }

    pub fn member(&self) -> GroupMember {
        if !self.exe.is_empty() {
            GroupMember {
                id: exe_key(&self.exe),
                name: self.name.clone(),
                path: self.exe.clone(),
            }
        } else {
            GroupMember {
                id: name_key(&self.name),
                name: self.name.clone(),
                path: String::new(),
            }
        }
    }

    pub fn is_flatpak(&self) -> bool {
        self.exe.starts_with("/app/")
            || self.cmdline.to_ascii_lowercase().contains("flatpak")
            || self.cgroup.contains("flatpak")
            || self.cgroup.contains("app-flatpak")
    }

    pub fn is_container(&self) -> bool {
        let cg = self.cgroup.to_ascii_lowercase();
        [
            "docker",
            "libpod",
            "kubepods",
            "containerd",
            "lxc",
            "podman",
            "machine.slice",
        ]
        .iter()
        .any(|needle| cg.contains(needle))
    }
}

pub fn exe_key(exe: &str) -> String {
    format!("exe:{}", exe)
}

pub fn name_key(name: &str) -> String {
    format!("name:{}", name.to_lowercase())
}

// ---------------------------------------------------------------------------
// Device / hardware snapshot (CPU, memory, GPU, NPU, disks, network, battery)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct SensorReading {
    /// hwmon chip name, e.g. `k10temp` or `amdgpu`.
    pub chip: String,
    /// Optional channel label, e.g. `Tctl`, `edge`.
    pub label: String,
    pub celsius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CacheInfo {
    /// Cache level (1, 2, 3, ...).
    pub level: u32,
    /// `Data`, `Instruction` or `Unified`.
    pub kind: String,
    pub size_kb: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FanReading {
    /// hwmon chip name, e.g. `thinkpad` or `nct6775`.
    pub chip: String,
    /// Optional channel label, e.g. `fan1`.
    pub label: String,
    /// Fan speed in RPM.
    pub rpm: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CpuDetails {
    pub physical_cores: usize,
    pub sockets: usize,
    pub architecture: String,
    pub virtualization: Option<String>,
    pub max_freq_mhz: Option<u64>,
    /// Rated base frequency, in MHz (cpufreq `base_frequency`).
    pub base_freq_mhz: Option<u64>,
    /// Current frequency per logical CPU, in MHz. Empty when unavailable.
    pub core_freqs_mhz: Vec<Option<u64>>,
    pub temperatures: Vec<SensorReading>,
    pub fans: Vec<FanReading>,
    pub caches: Vec<CacheInfo>,
    /// Number of process directories currently visible in `/proc`.
    pub total_processes: usize,
    /// Total kernel scheduling entities (threads) from `/proc/loadavg`.
    pub total_threads: usize,
    /// Allocated file handles from `/proc/sys/fs/file-nr`.
    pub open_handles: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MemoryDetails {
    pub buffers: u64,
    pub shared: u64,
    pub slab: u64,
    pub swap_cached: u64,
    pub sreclaimable: u64,
    pub dirty: u64,
    pub writeback: u64,
    pub anon_pages: u64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GpuInfo {
    pub card: String,
    pub name: String,
    pub vendor: String,
    pub vendor_id: String,
    pub device_id: String,
    pub driver: String,
    pub pci_slot: String,
    pub busy_percent: Option<f32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub gtt_used: Option<u64>,
    pub gtt_total: Option<u64>,
    pub temperature_c: Option<f32>,
    pub power_w: Option<f32>,
    pub max_power_w: Option<f32>,
    pub freq_mhz: Option<u64>,
    pub max_freq_mhz: Option<u64>,
    pub mem_freq_mhz: Option<u64>,
    pub video_encoder: Option<f32>,
    pub video_decoder: Option<f32>,
}

impl GpuInfo {
    pub fn memory_percent(&self) -> Option<f32> {
        match (self.memory_used, self.memory_total) {
            (Some(used), Some(total)) if total > 0 => {
                Some((used as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NpuInfo {
    pub name: String,
    pub driver: String,
    pub pci_slot: String,
    pub pci_id: String,
    pub power_status: String,
    pub runtime_suspended_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DiskInfo {
    pub name: String,
    pub model: String,
    pub size_bytes: u64,
    pub removable: bool,
    pub read_only: bool,
    pub rotational: Option<bool>,
    pub read_bps: f64,
    pub write_bps: f64,
    pub read_total_bytes: u64,
    pub write_total_bytes: u64,
    pub link_speed: Option<String>,
    pub mount_points: Vec<String>,
    pub is_virtual: bool,
    /// Share of the last sample interval the device spent doing I/O.
    pub busy_percent: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NetKind {
    Ethernet,
    Wifi,
    Bridge,
    Vpn,
    Virtual,
    Loopback,
    #[default]
    Other,
}

impl NetKind {
    pub fn label(self) -> &'static str {
        match self {
            NetKind::Ethernet => tr("有线网络", "Ethernet"),
            NetKind::Wifi => tr("Wi-Fi", "Wi-Fi"),
            NetKind::Bridge => tr("网络桥接", "Network bridge"),
            NetKind::Vpn => tr("VPN 隧道", "VPN tunnel"),
            NetKind::Virtual => tr("虚拟接口", "Virtual interface"),
            NetKind::Loopback => tr("回环", "Loopback"),
            NetKind::Other => tr("其他接口", "Other interface"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct NetInterfaceInfo {
    pub name: String,
    pub kind: NetKind,
    pub operstate: String,
    pub speed_mbps: Option<u64>,
    pub mac: String,
    pub mtu: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub addresses: Vec<String>,
    /// Wi-Fi signal strength in dBm (from `/proc/net/wireless`).
    pub wifi_signal_dbm: Option<f32>,
    pub wifi_link_quality: Option<f32>,
    pub wifi_noise_dbm: Option<f32>,
}

impl NetInterfaceInfo {
    pub fn is_up(&self) -> bool {
        self.operstate.eq_ignore_ascii_case("up")
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BatteryInfo {
    pub name: String,
    pub status: String,
    pub capacity: Option<f32>,
    /// Battery-reported state of health in percent (full / design).
    pub health_percent: Option<f32>,
    pub power_w: Option<f32>,
    pub energy_now_wh: Option<f64>,
    pub energy_full_wh: Option<f64>,
    pub energy_design_wh: Option<f64>,
    pub voltage_v: Option<f64>,
    pub current_a: Option<f64>,
    pub temperature_c: Option<f32>,
    pub cycle_count: Option<u32>,
    pub technology: Option<String>,
    pub manufacturer: Option<String>,
    pub model_name: Option<String>,
    pub time_remaining_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct DeviceSnapshot {
    pub cpu: CpuDetails,
    pub memory: MemoryDetails,
    pub gpus: Vec<GpuInfo>,
    pub npus: Vec<NpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub networks: Vec<NetInterfaceInfo>,
    pub batteries: Vec<BatteryInfo>,
}

impl DeviceSnapshot {
    pub fn primary_gpu_busy(&self) -> f32 {
        self.gpus
            .iter()
            .find_map(|gpu| gpu.busy_percent)
            .unwrap_or(0.0)
    }
}

/// A lightweight, cloneable process snapshot row for the UI.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemSnapshot {
    pub hostname: String,
    pub distro: String,
    pub kernel: String,
    pub cpu_model: String,
    pub cpu_usage: f32,
    pub cpu_user: f32,
    pub cpu_system: f32,
    pub core_usages: Vec<f32>,
    pub cpu_count: usize,
    pub mem_total: u64,
    pub mem_available: u64,
    pub mem_used: u64,
    pub mem_cached: u64,
    pub mem_free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub load1: f32,
    pub load5: f32,
    pub load15: f32,
    pub uptime_secs: u64,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,
    pub devices: DeviceSnapshot,
    pub processes: Vec<ProcessInfo>,
    pub sampled_at: std::time::Instant,
}

impl SystemSnapshot {
    pub fn empty() -> Self {
        Self {
            hostname: "linux".into(),
            distro: String::new(),
            kernel: String::new(),
            cpu_model: String::new(),
            cpu_usage: 0.0,
            cpu_user: 0.0,
            cpu_system: 0.0,
            core_usages: Vec::new(),
            cpu_count: 0,
            mem_total: 0,
            mem_available: 0,
            mem_used: 0,
            mem_cached: 0,
            mem_free: 0,
            swap_total: 0,
            swap_used: 0,
            load1: 0.0,
            load5: 0.0,
            load15: 0.0,
            uptime_secs: 0,
            net_rx_bps: 0.0,
            net_tx_bps: 0.0,
            disk_read_bps: 0.0,
            disk_write_bps: 0.0,
            devices: DeviceSnapshot::default(),
            processes: Vec::new(),
            sampled_at: std::time::Instant::now(),
        }
    }

    pub fn mem_used_percent(&self) -> f32 {
        if self.mem_total == 0 {
            0.0
        } else {
            self.mem_used as f32 / self.mem_total as f32 * 100.0
        }
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers (shared by UI and rule summaries)
// ---------------------------------------------------------------------------

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

pub fn format_bytes_short(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn format_rate(bytes_per_sec: f64) -> String {
    if bytes_per_sec < 1024.0 {
        format!("{bytes_per_sec:.0} B/s")
    } else if bytes_per_sec < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bytes_per_sec / 1024.0)
    } else if bytes_per_sec < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_sec / 1024.0 / 1024.0)
    } else {
        format!("{:.2} GB/s", bytes_per_sec / 1024.0 / 1024.0 / 1024.0)
    }
}

/// Compact throughput for narrow metric cards, e.g. `83K/s`, `1.2M/s`.
pub fn format_rate_compact(bytes_per_sec: f64) -> String {
    if bytes_per_sec < 1024.0 {
        format!("{bytes_per_sec:.0} B/s")
    } else if bytes_per_sec < 1024.0 * 1024.0 {
        format!("{:.0}K/s", bytes_per_sec / 1024.0)
    } else if bytes_per_sec < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1}M/s", bytes_per_sec / 1024.0 / 1024.0)
    } else {
        format!("{:.1}G/s", bytes_per_sec / 1024.0 / 1024.0 / 1024.0)
    }
}

pub fn format_duration(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let minutes = (secs % 3600) / 60;
    if days > 0 {
        tf!("{days}天 {hours}小时", "{days}d {hours}h")
    } else if hours > 0 {
        tf!("{hours}小时 {minutes}分", "{hours}h {minutes}m")
    } else {
        tf!("{minutes}分钟", "{minutes}m")
    }
}

pub fn format_start_time(epoch_secs: u64) -> String {
    if epoch_secs == 0 {
        return "—".into();
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = epoch_secs as libc::time_t;
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}

// ---------------------------------------------------------------------------
// Rule primitives
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueMode {
    Text,
    Number,
    Choice(&'static [Choice]),
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Choice {
    pub value: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
}

impl Choice {
    pub fn label(&self) -> &'static str {
        tr(self.label_zh, self.label_en)
    }
}

pub const STATE_CHOICES: &[Choice] = &[
    Choice {
        value: "R",
        label_zh: "运行中 (R)",
        label_en: "Running (R)",
    },
    Choice {
        value: "S",
        label_zh: "可中断睡眠 (S)",
        label_en: "Interruptible sleep (S)",
    },
    Choice {
        value: "D",
        label_zh: "不可中断睡眠 (D)",
        label_en: "Uninterruptible sleep (D)",
    },
    Choice {
        value: "T",
        label_zh: "已停止 (T)",
        label_en: "Stopped (T)",
    },
    Choice {
        value: "Z",
        label_zh: "僵尸 (Z)",
        label_en: "Zombie (Z)",
    },
    Choice {
        value: "I",
        label_zh: "空闲 (I)",
        label_en: "Idle (I)",
    },
];

const PROCESS_KIND_CHOICES: &[Choice] = &[
    Choice {
        value: "kernel",
        label_zh: "内核线程",
        label_en: "Kernel thread",
    },
    Choice {
        value: "system",
        label_zh: "系统服务",
        label_en: "System service",
    },
    Choice {
        value: "desktop",
        label_zh: "桌面应用",
        label_en: "Desktop app",
    },
    Choice {
        value: "service",
        label_zh: "用户服务",
        label_en: "User service",
    },
    Choice {
        value: "other",
        label_zh: "其他进程",
        label_en: "Other process",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RuleKind {
    NameContains,
    NameExact,
    NamePattern,
    CmdlineContains,
    PathContains,
    PathPrefix,
    User,
    Uid,
    ProcessKind,
    State,
    CgroupContains,
    PathEmpty,
    HasTty,
    Flatpak,
    Container,
    SystemdService,
    CpuAtLeast,
    MemAtLeastMb,
    ThreadsAtLeast,
}

impl RuleKind {
    /// Display order in the rule-kind picker, grouped by category.
    pub const ALL: [RuleKind; 19] = [
        RuleKind::NameContains,
        RuleKind::NameExact,
        RuleKind::NamePattern,
        RuleKind::CmdlineContains,
        RuleKind::ProcessKind,
        RuleKind::State,
        RuleKind::PathContains,
        RuleKind::PathPrefix,
        RuleKind::PathEmpty,
        RuleKind::User,
        RuleKind::Uid,
        RuleKind::CgroupContains,
        RuleKind::HasTty,
        RuleKind::Flatpak,
        RuleKind::Container,
        RuleKind::SystemdService,
        RuleKind::CpuAtLeast,
        RuleKind::MemAtLeastMb,
        RuleKind::ThreadsAtLeast,
    ];

    pub fn id(self) -> &'static str {
        match self {
            RuleKind::NameContains => "nameContains",
            RuleKind::NameExact => "nameExact",
            RuleKind::NamePattern => "namePattern",
            RuleKind::CmdlineContains => "cmdlineContains",
            RuleKind::PathContains => "pathContains",
            RuleKind::PathPrefix => "pathPrefix",
            RuleKind::User => "user",
            RuleKind::Uid => "uid",
            RuleKind::ProcessKind => "processKind",
            RuleKind::State => "state",
            RuleKind::CgroupContains => "cgroupContains",
            RuleKind::PathEmpty => "pathEmpty",
            RuleKind::HasTty => "hasTty",
            RuleKind::Flatpak => "flatpak",
            RuleKind::Container => "container",
            RuleKind::SystemdService => "systemdService",
            RuleKind::CpuAtLeast => "cpuAtLeast",
            RuleKind::MemAtLeastMb => "memAtLeastMb",
            RuleKind::ThreadsAtLeast => "threadsAtLeast",
        }
    }

    pub fn from_id(id: &str) -> Option<RuleKind> {
        RuleKind::ALL.iter().copied().find(|kind| kind.id() == id)
    }

    pub fn group(self) -> &'static str {
        match self {
            RuleKind::NameContains
            | RuleKind::NameExact
            | RuleKind::NamePattern
            | RuleKind::CmdlineContains
            | RuleKind::ProcessKind
            | RuleKind::State => tr("进程标识", "Process Identity"),
            RuleKind::PathContains
            | RuleKind::PathPrefix
            | RuleKind::PathEmpty
            | RuleKind::User
            | RuleKind::Uid
            | RuleKind::CgroupContains => tr("路径与归属", "Paths & Ownership"),
            RuleKind::HasTty
            | RuleKind::Flatpak
            | RuleKind::Container
            | RuleKind::SystemdService => tr("Linux 特性", "Linux Features"),
            RuleKind::CpuAtLeast | RuleKind::MemAtLeastMb | RuleKind::ThreadsAtLeast => {
                tr("资源阈值", "Resource Thresholds")
            }
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            RuleKind::NameContains => tr("名称包含", "Name contains"),
            RuleKind::NameExact => tr("名称精确匹配", "Name equals"),
            RuleKind::NamePattern => tr("名称通配符", "Name wildcard"),
            RuleKind::CmdlineContains => tr("命令行包含", "Command line contains"),
            RuleKind::PathContains => tr("可执行路径包含", "Executable path contains"),
            RuleKind::PathPrefix => tr("可执行路径前缀", "Executable path starts with"),
            RuleKind::User => tr("运行用户", "Run-as user"),
            RuleKind::Uid => "UID",
            RuleKind::ProcessKind => tr("进程类型", "Process kind"),
            RuleKind::State => tr("进程状态", "Process state"),
            RuleKind::CgroupContains => tr("Cgroup 包含", "Cgroup contains"),
            RuleKind::PathEmpty => tr("无可执行路径", "No executable path"),
            RuleKind::HasTty => tr("拥有控制终端", "Has controlling terminal"),
            RuleKind::Flatpak => tr("Flatpak 应用", "Flatpak app"),
            RuleKind::Container => tr("容器内进程", "Container process"),
            RuleKind::SystemdService => tr("systemd 服务单元", "systemd service unit"),
            RuleKind::CpuAtLeast => tr("CPU 占用 ≥ (%)", "CPU usage ≥ (%)"),
            RuleKind::MemAtLeastMb => tr("内存占用 ≥ (MB)", "Memory usage ≥ (MB)"),
            RuleKind::ThreadsAtLeast => tr("线程数 ≥", "Threads ≥"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            RuleKind::NameContains => tr(
                "进程名包含指定文本（忽略大小写）",
                "Process name contains the text (case-insensitive)",
            ),
            RuleKind::NameExact => tr(
                "进程名与文本完全一致（忽略大小写）",
                "Process name equals the text exactly (case-insensitive)",
            ),
            RuleKind::NamePattern => tr(
                "支持 * 匹配任意字符、? 匹配单个字符",
                "* matches any characters, ? matches one character",
            ),
            RuleKind::CmdlineContains => tr(
                "完整命令行包含指定文本",
                "Full command line contains the text",
            ),
            RuleKind::PathContains => tr(
                "可执行文件路径包含指定文本",
                "Executable path contains the text",
            ),
            RuleKind::PathPrefix => tr(
                "可执行文件路径以指定前缀开头",
                "Executable path starts with the prefix",
            ),
            RuleKind::PathEmpty => tr(
                "无法读取可执行路径，通常是内核线程",
                "Executable path is unreadable, usually a kernel thread",
            ),
            RuleKind::User => tr(
                "以指定用户名运行的进程",
                "Processes running as the given user name",
            ),
            RuleKind::Uid => tr(
                "以指定数字 UID 运行的进程",
                "Processes running as the given numeric UID",
            ),
            RuleKind::ProcessKind => tr(
                "按 Linux 会话与 cgroup 归类",
                "Classified from Linux session and cgroup",
            ),
            RuleKind::State => tr(
                "按 /proc 中的单字母状态匹配",
                "Matches the single-letter state from /proc",
            ),
            RuleKind::CgroupContains => tr(
                "cgroup 路径包含指定文本，例如 app.slice",
                "cgroup path contains the text, e.g. app.slice",
            ),
            RuleKind::HasTty => tr(
                "进程拥有控制终端，通常是终端里的命令",
                "Process has a controlling terminal, usually a shell command",
            ),
            RuleKind::Flatpak => tr(
                "识别 Flatpak 沙箱中的应用进程",
                "Detects apps running inside a Flatpak sandbox",
            ),
            RuleKind::Container => tr(
                "识别 Docker / Podman / Kubernetes 等容器进程",
                "Detects Docker / Podman / Kubernetes and similar containers",
            ),
            RuleKind::SystemdService => tr(
                "cgroup 中包含 .service 单元",
                "cgroup contains a .service unit",
            ),
            RuleKind::CpuAtLeast => tr(
                "当前 CPU 占用不低于阈值（100% = 单核满载）",
                "Current CPU usage is at least the threshold (100% = one full core)",
            ),
            RuleKind::MemAtLeastMb => tr(
                "当前 RSS 不低于阈值，单位 MB",
                "Current RSS is at least the threshold, in MB",
            ),
            RuleKind::ThreadsAtLeast => tr(
                "线程数量不低于阈值",
                "Thread count is at least the threshold",
            ),
        }
    }

    pub fn value_mode(self) -> ValueMode {
        match self {
            RuleKind::PathEmpty
            | RuleKind::HasTty
            | RuleKind::Flatpak
            | RuleKind::Container
            | RuleKind::SystemdService => ValueMode::None,
            RuleKind::ProcessKind => ValueMode::Choice(PROCESS_KIND_CHOICES),
            RuleKind::State => ValueMode::Choice(STATE_CHOICES),
            RuleKind::Uid
            | RuleKind::CpuAtLeast
            | RuleKind::MemAtLeastMb
            | RuleKind::ThreadsAtLeast => ValueMode::Number,
            _ => ValueMode::Text,
        }
    }

    pub fn requires_value(self) -> bool {
        !matches!(self.value_mode(), ValueMode::None)
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            RuleKind::NameContains => tr("例如 firefox", "e.g. firefox"),
            RuleKind::NameExact => tr("例如 systemd", "e.g. systemd"),
            RuleKind::NamePattern => tr("例如 *chrome* 或 kworker*", "e.g. *chrome* or kworker*"),
            RuleKind::CmdlineContains => tr("例如 --type=renderer", "e.g. --type=renderer"),
            RuleKind::PathContains => tr("例如 /usr/lib/firefox", "e.g. /usr/lib/firefox"),
            RuleKind::PathPrefix => tr(
                "例如 /opt/ 或 /usr/lib/systemd/",
                "e.g. /opt/ or /usr/lib/systemd/",
            ),
            RuleKind::User => tr("例如 root", "e.g. root"),
            RuleKind::Uid => tr("例如 1000", "e.g. 1000"),
            RuleKind::CgroupContains => tr("例如 app.slice 或 docker", "e.g. app.slice or docker"),
            RuleKind::CpuAtLeast => tr("例如 5", "e.g. 5"),
            RuleKind::MemAtLeastMb => tr("例如 512", "e.g. 512"),
            RuleKind::ThreadsAtLeast => tr("例如 16", "e.g. 16"),
            _ => "",
        }
    }

    pub fn default_value(self) -> String {
        match self.value_mode() {
            ValueMode::Choice(choices) => choices
                .first()
                .map(|c| c.value.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRule {
    pub kind: RuleKind,
    #[serde(default)]
    pub value: String,
}

impl GroupRule {
    pub fn new(kind: RuleKind, value: impl Into<String>) -> Self {
        Self {
            kind,
            value: value.into(),
        }
    }

    pub fn is_vacuous(&self) -> bool {
        self.kind.requires_value() && self.value.trim().is_empty()
    }
}

pub fn choice_label(choices: &[Choice], value: &str) -> String {
    choices
        .iter()
        .find(|c| c.value.eq_ignore_ascii_case(value.trim()))
        .map(|c| c.label().to_string())
        .unwrap_or_else(|| {
            if value.trim().is_empty() {
                tr("未选择", "Not selected").into()
            } else {
                value.trim().to_string()
            }
        })
}

pub fn describe_rule(rule: &GroupRule) -> String {
    let value = rule.value.trim();
    let kind_title = rule.kind.title();
    match rule.kind.value_mode() {
        ValueMode::None => kind_title.to_string(),
        ValueMode::Choice(choices) => {
            if value.is_empty() {
                tf!("{kind_title} = 未选择", "{kind_title} = not selected")
            } else {
                let label = choice_label(choices, value);
                format!("{kind_title} = {label}")
            }
        }
        ValueMode::Number => {
            let name = match rule.kind {
                RuleKind::CpuAtLeast => tr("CPU 占用", "CPU usage"),
                RuleKind::MemAtLeastMb => tr("内存占用", "Memory usage"),
                RuleKind::ThreadsAtLeast => tr("线程数", "Threads"),
                _ => kind_title,
            };
            if value.is_empty() {
                format!("{name} ≥ ?")
            } else if i18n::is_zh() {
                let unit = match rule.kind {
                    RuleKind::CpuAtLeast => "%",
                    RuleKind::MemAtLeastMb => " MB",
                    _ => "",
                };
                format!("{name} ≥ {value}{unit}")
            } else {
                match rule.kind {
                    RuleKind::CpuAtLeast => format!("{name} ≥ {value}%"),
                    RuleKind::MemAtLeastMb => format!("{name} ≥ {value} MB"),
                    _ => format!("{name} ≥ {value}"),
                }
            }
        }
        ValueMode::Text => {
            if value.is_empty() {
                tf!("{kind_title} “…”（未填写）", "{kind_title} “…” (empty)")
            } else if i18n::is_zh() {
                format!("{kind_title}“{value}”")
            } else {
                format!("{kind_title} “{value}”")
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Condition tree
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Combinator {
    Any,
    All,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "node",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NodeKind {
    Group {
        combinator: Combinator,
        #[serde(default)]
        children: Vec<ConditionNode>,
    },
    Rule {
        rule: GroupRule,
    },
    RuleRef {
        rule_id: Uuid,
    },
    GroupRef {
        group_id: Uuid,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionNode {
    pub id: Uuid,
    #[serde(default)]
    pub negated: bool,
    #[serde(flatten)]
    pub kind: NodeKind,
}

impl ConditionNode {
    pub fn group(combinator: Combinator, children: Vec<ConditionNode>) -> Self {
        Self {
            id: Uuid::new_v4(),
            negated: false,
            kind: NodeKind::Group {
                combinator,
                children,
            },
        }
    }

    pub fn root() -> Self {
        Self::group(Combinator::Any, Vec::new())
    }

    pub fn rule(rule: GroupRule) -> Self {
        Self {
            id: Uuid::new_v4(),
            negated: false,
            kind: NodeKind::Rule { rule },
        }
    }

    pub fn simple_rule(kind: RuleKind, value: impl Into<String>) -> Self {
        Self::rule(GroupRule::new(kind, value))
    }

    pub fn rule_ref(rule_id: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            negated: false,
            kind: NodeKind::RuleRef { rule_id },
        }
    }

    pub fn group_ref(group_id: Uuid) -> Self {
        Self {
            id: Uuid::new_v4(),
            negated: false,
            kind: NodeKind::GroupRef { group_id },
        }
    }

    pub fn is_group(&self) -> bool {
        matches!(self.kind, NodeKind::Group { .. })
    }

    pub fn children(&self) -> &[ConditionNode] {
        match &self.kind {
            NodeKind::Group { children, .. } => children,
            _ => &[],
        }
    }

    pub fn find(&self, id: Uuid) -> Option<&ConditionNode> {
        if self.id == id {
            return Some(self);
        }
        for child in self.children() {
            if let Some(found) = child.find(id) {
                return Some(found);
            }
        }
        None
    }

    pub fn find_mut(&mut self, id: Uuid) -> Option<&mut ConditionNode> {
        if self.id == id {
            return Some(self);
        }
        if let NodeKind::Group { children, .. } = &mut self.kind {
            for child in children {
                if let Some(found) = child.find_mut(id) {
                    return Some(found);
                }
            }
        }
        None
    }

    pub fn remove(&mut self, id: Uuid) -> bool {
        if let NodeKind::Group { children, .. } = &mut self.kind {
            if let Some(pos) = children.iter().position(|c| c.id == id) {
                children.remove(pos);
                return true;
            }
            for child in children {
                if child.remove(id) {
                    return true;
                }
            }
        }
        false
    }

    pub fn referenced_rule_ids(&self, out: &mut HashSet<Uuid>) {
        match &self.kind {
            NodeKind::RuleRef { rule_id } => {
                out.insert(*rule_id);
            }
            NodeKind::Group { children, .. } => {
                for child in children {
                    child.referenced_rule_ids(out);
                }
            }
            _ => {}
        }
    }

    pub fn leaf_count(&self) -> usize {
        match &self.kind {
            NodeKind::Group { children, .. } => children.iter().map(|c| c.leaf_count()).sum(),
            _ => 1,
        }
    }
}

// ---------------------------------------------------------------------------
// Groups, saved rules and built-in rule library
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessGroup {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_icon")]
    pub icon: String,
    pub is_dynamic: bool,
    #[serde(default = "ConditionNode::root")]
    pub condition: ConditionNode,
    #[serde(default)]
    pub members: Vec<GroupMember>,
    #[serde(default = "default_true")]
    pub include_children: bool,
}

fn default_true() -> bool {
    true
}

fn default_icon() -> String {
    "layers".into()
}

impl ProcessGroup {
    pub fn new_dynamic(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            icon: "layers".into(),
            is_dynamic: true,
            condition: ConditionNode::root(),
            members: Vec::new(),
            include_children: true,
        }
    }

    #[cfg(test)]
    pub fn new_static(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            icon: "cube".into(),
            is_dynamic: false,
            condition: ConditionNode::root(),
            members: Vec::new(),
            include_children: true,
        }
    }

    /// Make sure the condition root is always a group node.
    pub fn normalize(&mut self) {
        if !self.condition.is_group() {
            let old = std::mem::replace(&mut self.condition, ConditionNode::root());
            self.condition = ConditionNode::group(Combinator::Any, vec![old]);
        }
        if self.icon.is_empty() {
            self.icon = default_icon();
        }
        if self.name.trim().is_empty() {
            self.name = tr("未命名分组", "Untitled Group").into();
        }
    }

    /// Add one process to this group (dynamic: append an OR-ed name rule,
    /// static: append a member). Guarantees the resulting group contains it.
    pub fn add_process(&mut self, process: &ProcessInfo) -> bool {
        self.normalize();
        if self.is_dynamic {
            let rule = rule_for_process(process);
            let combinator = match &self.condition.kind {
                NodeKind::Group { combinator, .. } => *combinator,
                _ => return false,
            };
            let exists = self
                .condition
                .children()
                .iter()
                .any(|child| match &child.kind {
                    NodeKind::Rule { rule: existing } => {
                        !child.negated
                            && existing.kind == rule.kind
                            && existing.value.eq_ignore_ascii_case(&rule.value)
                    }
                    _ => false,
                });
            let leaf = ConditionNode::rule(rule);
            if self.condition.negated || combinator == Combinator::All {
                // Appending under AND (or under a negated root) could make the
                // new process fall out of the group, so OR the whole old tree
                // with the new leaf.  Even if the same rule text already exists
                // somewhere inside, the old tree might currently reject this
                // process (e.g. root is NOT), so we must still add the OR branch.
                let old = self.condition.clone();
                self.condition = ConditionNode::group(Combinator::Any, vec![old, leaf]);
                return true;
            }
            // Plain OR root: a duplicate direct leaf already makes it match.
            if exists {
                return false;
            }
            if let NodeKind::Group { children, .. } = &mut self.condition.kind {
                children.push(leaf);
            }
            true
        } else {
            let member = process.member();
            if self.members.iter().any(|m| m.id == member.id) {
                false
            } else {
                self.members.push(member);
                true
            }
        }
    }
}

/// Minimal dynamic rule that guarantees a process matches after adding.
pub fn rule_for_process(process: &ProcessInfo) -> GroupRule {
    if process.name.trim().is_empty() && !process.exe.is_empty() {
        GroupRule::new(RuleKind::PathContains, process.exe.clone())
    } else {
        GroupRule::new(RuleKind::NameContains, process.name.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SavedRuleContent {
    Rule { rule: GroupRule },
    Condition { condition: ConditionNode },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRule {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub is_builtin: bool,
    #[serde(default)]
    pub detail: String,
    pub content: SavedRuleContent,
}

impl SavedRule {
    pub fn user_rule(name: impl Into<String>, rule: GroupRule) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            is_builtin: false,
            detail: String::new(),
            content: SavedRuleContent::Rule { rule },
        }
    }

    pub fn rule(&self) -> Option<&GroupRule> {
        match &self.content {
            SavedRuleContent::Rule { rule } => Some(rule),
            _ => None,
        }
    }
}

pub const GROUP_ICONS: [&str; 8] = [
    "bolt", "code", "globe", "cube", "terminal", "leaf", "star", "layers",
];

pub fn group_icon_label(icon: &str) -> &'static str {
    match icon {
        "bolt" => tr("闪电", "Bolt"),
        "code" => tr("代码", "Code"),
        "globe" => tr("地球", "Globe"),
        "cube" => tr("方块", "Cube"),
        "terminal" => tr("终端", "Terminal"),
        "leaf" => tr("叶子", "Leaf"),
        "star" => tr("星星", "Star"),
        "layers" => tr("图层", "Layers"),
        _ => tr("图层", "Layers"),
    }
}

const fn builtin_uuid(index: u128) -> Uuid {
    Uuid::from_u128(0x7475786c_0000_4000_8000_000000000000 + index)
}

// Stable built-in IDs (never change these: saved groups reference them).
pub const RULE_CAT_SYSTEM: Uuid = builtin_uuid(1);
pub const RULE_CAT_DESKTOP: Uuid = builtin_uuid(2);
pub const RULE_CAT_SERVICE: Uuid = builtin_uuid(3);
pub const RULE_CAT_OTHER: Uuid = builtin_uuid(4);
pub const RULE_KERNEL: Uuid = builtin_uuid(0x101);
pub const RULE_SYSTEM: Uuid = builtin_uuid(0x102);
pub const RULE_DESKTOP: Uuid = builtin_uuid(0x103);
pub const RULE_SERVICE: Uuid = builtin_uuid(0x104);
pub const RULE_OTHER: Uuid = builtin_uuid(0x105);
pub const RULE_FLATPAK: Uuid = builtin_uuid(0x106);
pub const RULE_CONTAINER: Uuid = builtin_uuid(0x107);
pub const RULE_SYSTEMD: Uuid = builtin_uuid(0x108);
pub const RULE_TTY: Uuid = builtin_uuid(0x109);
pub const RULE_PATH_EMPTY: Uuid = builtin_uuid(0x10a);
pub const RULE_HIGH_CPU: Uuid = builtin_uuid(0x10b);
pub const RULE_HIGH_MEM: Uuid = builtin_uuid(0x10c);
pub const RULE_MANY_THREADS: Uuid = builtin_uuid(0x10d);

pub fn category_rule_id(category: ProcessCategory) -> Uuid {
    match category {
        ProcessCategory::System => RULE_CAT_SYSTEM,
        ProcessCategory::Desktop => RULE_CAT_DESKTOP,
        ProcessCategory::Service => RULE_CAT_SERVICE,
        ProcessCategory::Other => RULE_CAT_OTHER,
    }
}

fn builtin_rule(id: Uuid, name: &str, detail: &str, content: SavedRuleContent) -> SavedRule {
    SavedRule {
        id,
        name: name.into(),
        is_builtin: true,
        detail: detail.into(),
        content,
    }
}

fn leaf_builtin(id: Uuid, name: &str, detail: &str, kind: RuleKind, value: &str) -> SavedRule {
    builtin_rule(
        id,
        name,
        detail,
        SavedRuleContent::Rule {
            rule: GroupRule::new(kind, value),
        },
    )
}

pub fn builtin_rules() -> Vec<SavedRule> {
    let any = |children: Vec<ConditionNode>| ConditionNode::group(Combinator::Any, children);
    vec![
        builtin_rule(
            RULE_CAT_SYSTEM,
            tr("系统核心", "System Core"),
            tr(
                "内核线程与 systemd 系统服务的并集，是「系统核心」分类使用的同一套规则。",
                "Union of kernel threads and systemd system services — the rule behind the System Core category.",
            ),
            SavedRuleContent::Condition {
                condition: any(vec![
                    ConditionNode::rule_ref(RULE_KERNEL),
                    ConditionNode::rule_ref(RULE_SYSTEM),
                ]),
            },
        ),
        builtin_rule(
            RULE_CAT_DESKTOP,
            tr("桌面应用", "Desktop Apps"),
            tr(
                "运行在桌面会话或应用作用域中的图形程序。",
                "Graphical programs running in the desktop session or app scopes.",
            ),
            SavedRuleContent::Condition {
                condition: any(vec![ConditionNode::rule_ref(RULE_DESKTOP)]),
            },
        ),
        builtin_rule(
            RULE_CAT_SERVICE,
            tr("用户服务", "User Services"),
            tr(
                "用户会话中的后台服务（例如音频、输入法、门户服务）。",
                "Background services in the user session (audio, input methods, portals).",
            ),
            SavedRuleContent::Condition {
                condition: any(vec![ConditionNode::rule_ref(RULE_SERVICE)]),
            },
        ),
        builtin_rule(
            RULE_CAT_OTHER,
            tr("其他进程", "Other Processes"),
            tr(
                "终端命令行等不属于以上分类的进程。",
                "Terminal commands and other processes outside the categories above.",
            ),
            SavedRuleContent::Condition {
                condition: any(vec![ConditionNode::rule_ref(RULE_OTHER)]),
            },
        ),
        leaf_builtin(
            RULE_KERNEL,
            tr("内核线程", "Kernel threads"),
            tr(
                "没有用户态命令行、由内核创建的任务。",
                "Kernel-created tasks without a userspace command line.",
            ),
            RuleKind::ProcessKind,
            "kernel",
        ),
        leaf_builtin(
            RULE_SYSTEM,
            tr("系统服务", "System services"),
            tr(
                "位于 system.slice、init.scope 等系统作用域的服务。",
                "Services in system scopes such as system.slice or init.scope.",
            ),
            RuleKind::ProcessKind,
            "system",
        ),
        leaf_builtin(
            RULE_DESKTOP,
            tr("桌面应用进程", "Desktop application processes"),
            tr(
                "位于 app.slice、session.slice、Flatpak/桌面作用域且不依附终端的进程。",
                "Processes in app.slice, session.slice or Flatpak/desktop scopes without a controlling terminal.",
            ),
            RuleKind::ProcessKind,
            "desktop",
        ),
        leaf_builtin(
            RULE_SERVICE,
            tr("用户后台服务", "User background services"),
            tr(
                "位于 user@UID.service 下的后台守护进程。",
                "Background daemons under user@UID.service.",
            ),
            RuleKind::ProcessKind,
            "service",
        ),
        leaf_builtin(
            RULE_OTHER,
            tr("终端与其他进程", "Terminal and other processes"),
            tr(
                "在终端中运行或无法归入其他类型的进程。",
                "Processes running in a terminal or not fitting the other kinds.",
            ),
            RuleKind::ProcessKind,
            "other",
        ),
        leaf_builtin(
            RULE_FLATPAK,
            tr("Flatpak 应用", "Flatpak apps"),
            tr(
                "路径位于 /app/ 或 cgroup / 命令行包含 flatpak。",
                "Path under /app/, or cgroup / command line mentions flatpak.",
            ),
            RuleKind::Flatpak,
            "",
        ),
        leaf_builtin(
            RULE_CONTAINER,
            tr("容器内进程", "Container processes"),
            tr(
                "cgroup 属于 Docker、Podman、Kubernetes、LXC 或 containerd。",
                "cgroup belongs to Docker, Podman, Kubernetes, LXC or containerd.",
            ),
            RuleKind::Container,
            "",
        ),
        leaf_builtin(
            RULE_SYSTEMD,
            tr("systemd 服务", "systemd services"),
            tr(
                "cgroup 中包含 .service 单元。",
                "cgroup contains a .service unit.",
            ),
            RuleKind::SystemdService,
            "",
        ),
        leaf_builtin(
            RULE_TTY,
            tr("终端会话", "Terminal sessions"),
            tr(
                "拥有控制终端（tty_nr 非 0）的进程。",
                "Processes with a controlling terminal (tty_nr is non-zero).",
            ),
            RuleKind::HasTty,
            "",
        ),
        leaf_builtin(
            RULE_PATH_EMPTY,
            tr("无可执行路径", "No executable path"),
            tr(
                "读不到 /proc/PID/exe 的进程，常见于内核线程。",
                "Processes whose /proc/PID/exe cannot be read, usually kernel threads.",
            ),
            RuleKind::PathEmpty,
            "",
        ),
        leaf_builtin(
            RULE_HIGH_CPU,
            tr("高 CPU 占用", "High CPU usage"),
            tr(
                "当前 CPU 占用 ≥ 10%（100% 表示一个核心满载）。",
                "Current CPU usage ≥ 10% (100% means one fully busy core).",
            ),
            RuleKind::CpuAtLeast,
            "10",
        ),
        leaf_builtin(
            RULE_HIGH_MEM,
            tr("大内存占用", "High memory usage"),
            tr("当前 RSS ≥ 1024 MB。", "Current RSS ≥ 1024 MB."),
            RuleKind::MemAtLeastMb,
            "1024",
        ),
        leaf_builtin(
            RULE_MANY_THREADS,
            tr("多线程进程", "Many-thread processes"),
            tr("线程数 ≥ 16。", "Thread count ≥ 16."),
            RuleKind::ThreadsAtLeast,
            "16",
        ),
    ]
}

/// Built-in rules + user rules, keyed by ID.
pub fn rules_map(user_rules: &[SavedRule]) -> HashMap<Uuid, SavedRule> {
    let mut map: HashMap<Uuid, SavedRule> =
        builtin_rules().into_iter().map(|r| (r.id, r)).collect();
    for rule in user_rules {
        map.insert(rule.id, rule.clone());
    }
    map
}

pub fn all_rules(user_rules: &[SavedRule]) -> Vec<SavedRule> {
    builtin_rules()
        .into_iter()
        .chain(user_rules.iter().cloned())
        .collect()
}

/// Starter groups written on first launch so the grouping engine is visible
/// immediately.  They are ordinary editable groups and can be deleted.
pub fn starter_groups() -> Vec<ProcessGroup> {
    let mut heavy = ProcessGroup::new_dynamic(tr("资源大户", "Resource Hogs"));
    heavy.icon = "bolt".into();
    heavy.condition = ConditionNode::group(
        Combinator::Any,
        vec![
            ConditionNode::simple_rule(RuleKind::CpuAtLeast, "5"),
            ConditionNode::simple_rule(RuleKind::MemAtLeastMb, "512"),
        ],
    );

    let mut terminal = ProcessGroup::new_dynamic(tr("终端与命令行", "Terminals"));
    terminal.icon = "terminal".into();
    terminal.condition = ConditionNode::group(
        Combinator::Any,
        vec![
            ConditionNode::simple_rule(RuleKind::HasTty, ""),
            ConditionNode::simple_rule(RuleKind::ProcessKind, "other"),
        ],
    );

    let mut browsers = ProcessGroup::new_dynamic(tr("浏览器", "Browsers"));
    browsers.icon = "globe".into();
    browsers.condition = ConditionNode::group(
        Combinator::Any,
        [
            "firefox", "chrome", "chromium", "brave", "vivaldi", "opera", "zen",
        ]
        .into_iter()
        .map(|name| ConditionNode::simple_rule(RuleKind::NameContains, name))
        .collect(),
    );

    let mut containers = ProcessGroup::new_dynamic(tr("容器与虚拟化", "Containers"));
    containers.icon = "cube".into();
    containers.condition = ConditionNode::group(
        Combinator::Any,
        vec![
            ConditionNode::simple_rule(RuleKind::Container, ""),
            ConditionNode::simple_rule(RuleKind::CgroupContains, "libvirt"),
            ConditionNode::simple_rule(RuleKind::NameContains, "qemu"),
        ],
    );

    vec![heavy, terminal, browsers, containers]
}

// ---------------------------------------------------------------------------
// Rule evaluation
// ---------------------------------------------------------------------------

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let s: Vec<char> = text.to_lowercase().chars().collect();
    if p.is_empty() {
        return s.is_empty();
    }
    let (mut pi, mut si) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut resume = 0usize;
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            resume = si;
            pi += 1;
        } else if let Some(star_idx) = star {
            pi = star_idx + 1;
            resume += 1;
            si = resume;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Evaluate a single rule leaf against one process.
pub fn rule_matches(process: &ProcessInfo, rule: &GroupRule) -> bool {
    let value = rule.value.trim();
    let lower = value.to_lowercase();
    match rule.kind {
        RuleKind::NameContains => !lower.is_empty() && process.name.to_lowercase().contains(&lower),
        RuleKind::NameExact => !lower.is_empty() && process.name.to_lowercase() == lower,
        RuleKind::NamePattern => !lower.is_empty() && wildcard_match(&lower, &process.name),
        RuleKind::CmdlineContains => {
            !lower.is_empty() && process.cmdline.to_lowercase().contains(&lower)
        }
        RuleKind::PathContains => !lower.is_empty() && process.exe.to_lowercase().contains(&lower),
        RuleKind::PathPrefix => !lower.is_empty() && process.exe.to_lowercase().starts_with(&lower),
        RuleKind::User => !lower.is_empty() && process.user.to_lowercase() == lower,
        RuleKind::Uid => value
            .parse::<u32>()
            .map(|uid| uid == process.uid)
            .unwrap_or(false),
        RuleKind::ProcessKind => ProcessKind::from_id(value)
            .map(|kind| kind == process.kind)
            .unwrap_or(false),
        RuleKind::State => {
            let mut chars = value.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => ch.eq_ignore_ascii_case(&process.state),
                _ => false,
            }
        }
        RuleKind::CgroupContains => {
            !lower.is_empty() && process.cgroup.to_lowercase().contains(&lower)
        }
        RuleKind::PathEmpty => process.exe.is_empty(),
        RuleKind::HasTty => process.has_tty,
        RuleKind::Flatpak => process.is_flatpak(),
        RuleKind::Container => process.is_container(),
        RuleKind::SystemdService => process.cgroup.contains(".service"),
        RuleKind::CpuAtLeast => value
            .parse::<f32>()
            .map(|threshold| process.cpu_percent >= threshold)
            .unwrap_or(false),
        RuleKind::MemAtLeastMb => value
            .parse::<f64>()
            .map(|threshold| process.rss_bytes as f64 >= threshold * 1024.0 * 1024.0)
            .unwrap_or(false),
        RuleKind::ThreadsAtLeast => value
            .parse::<u32>()
            .map(|threshold| process.threads >= threshold)
            .unwrap_or(false),
    }
}

/// Evaluates rule references, group references, negation and descendant
/// expansion.  This is the heart of TuxLens' "custom group" system.
pub struct GroupEvaluator<'a> {
    processes: &'a [ProcessInfo],
    groups_by_id: HashMap<Uuid, &'a ProcessGroup>,
    group_order: Vec<Uuid>,
    rules: HashMap<Uuid, SavedRule>,
    children_by_parent: HashMap<u32, Vec<u32>>,
    memberships: HashMap<Uuid, HashSet<u32>>,
    visiting_groups: HashSet<Uuid>,
}

impl<'a> GroupEvaluator<'a> {
    pub fn new(
        groups: &'a [ProcessGroup],
        processes: &'a [ProcessInfo],
        rules: HashMap<Uuid, SavedRule>,
    ) -> Self {
        let mut groups_by_id = HashMap::new();
        let mut group_order = Vec::new();
        for group in groups {
            // First definition wins, matching SwiftInsight's behaviour.
            if !groups_by_id.contains_key(&group.id) {
                groups_by_id.insert(group.id, group);
                group_order.push(group.id);
            }
        }
        let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
        for process in processes {
            if process.ppid > 0 {
                children_by_parent
                    .entry(process.ppid)
                    .or_default()
                    .push(process.pid);
            }
        }
        Self {
            processes,
            groups_by_id,
            group_order,
            rules,
            children_by_parent,
            memberships: HashMap::new(),
            visiting_groups: HashSet::new(),
        }
    }

    pub fn compute_memberships(mut self) -> HashMap<Uuid, HashSet<u32>> {
        for id in self.group_order.clone() {
            self.membership(id);
        }
        self.memberships
    }

    /// Memberships for a single group (used for live previews in the editor).
    pub fn membership_for(mut self, id: Uuid) -> HashSet<u32> {
        self.membership(id)
    }

    fn membership(&mut self, id: Uuid) -> HashSet<u32> {
        if let Some(cached) = self.memberships.get(&id) {
            return cached.clone();
        }
        if !self.visiting_groups.insert(id) {
            // Break cycles between group references.
            return HashSet::new();
        }
        let Some(group) = self.groups_by_id.get(&id).copied() else {
            self.visiting_groups.remove(&id);
            return HashSet::new();
        };
        let group = group.clone();

        let mut direct: HashSet<u32> = HashSet::new();
        if group.is_dynamic {
            let condition = group.condition.clone();
            for process in self.processes {
                let mut visiting_rules = HashSet::new();
                if self.eval_node(&condition, process, &mut visiting_rules) {
                    direct.insert(process.pid);
                }
            }
        } else {
            for process in self.processes {
                let keys = process.identity_keys();
                if group.members.iter().any(|member| keys.contains(&member.id)) {
                    direct.insert(process.pid);
                }
            }
        }

        // An outer NOT / AND-NOT is a hard exclusion: it wins over descendant
        // expansion, so "processes except X" never pulls X's children back in.
        let mut excluded: HashSet<u32> = HashSet::new();
        if group.is_dynamic {
            let condition = group.condition.clone();
            for process in self.processes {
                if self.is_explicitly_excluded(&condition, process) {
                    excluded.insert(process.pid);
                }
            }
        }

        let expanded = if group.include_children {
            self.expand_descendants(direct)
        } else {
            direct
        };
        let result: HashSet<u32> = expanded.difference(&excluded).copied().collect();

        self.memberships.insert(id, result.clone());
        self.visiting_groups.remove(&id);
        result
    }

    fn expand_descendants(&self, direct: HashSet<u32>) -> HashSet<u32> {
        let mut matched = direct.clone();
        let mut queue: VecDeque<u32> = direct.into_iter().collect();
        while let Some(pid) = queue.pop_front() {
            if let Some(children) = self.children_by_parent.get(&pid) {
                for &child in children {
                    if matched.insert(child) {
                        queue.push_back(child);
                    }
                }
            }
        }
        matched
    }

    fn eval_node(
        &mut self,
        node: &ConditionNode,
        process: &ProcessInfo,
        visiting_rules: &mut HashSet<Uuid>,
    ) -> bool {
        let raw = match &node.kind {
            NodeKind::Rule { rule } => rule_matches(process, rule),
            NodeKind::RuleRef { rule_id } => self.eval_rule_ref(*rule_id, process, visiting_rules),
            NodeKind::GroupRef { group_id } => {
                let group_id = *group_id;
                self.membership(group_id).contains(&process.pid)
            }
            NodeKind::Group {
                combinator,
                children,
            } => {
                let valid: Vec<&ConditionNode> = children
                    .iter()
                    .filter(|child| !self.is_vacuous(child, visiting_rules))
                    .collect();
                if valid.is_empty() {
                    // An empty / entirely vacuous group never matches.  Return
                    // early so negating the group cannot turn "nothing" into
                    // "everything".
                    return false;
                }
                match combinator {
                    Combinator::Any => valid.iter().any(|child| {
                        let child = (*child).clone();
                        self.eval_node(&child, process, visiting_rules)
                    }),
                    Combinator::All => valid.iter().all(|child| {
                        let child = (*child).clone();
                        self.eval_node(&child, process, visiting_rules)
                    }),
                }
            }
        };
        if node.negated { !raw } else { raw }
    }

    fn eval_rule_ref(
        &mut self,
        rule_id: Uuid,
        process: &ProcessInfo,
        visiting_rules: &mut HashSet<Uuid>,
    ) -> bool {
        if !visiting_rules.insert(rule_id) {
            return false;
        }
        let saved = self.rules.get(&rule_id).cloned();
        let matched = match saved {
            None => false,
            Some(saved) => match saved.content {
                SavedRuleContent::Rule { rule } => rule_matches(process, &rule),
                SavedRuleContent::Condition { condition } => {
                    self.eval_node(&condition, process, visiting_rules)
                }
            },
        };
        visiting_rules.remove(&rule_id);
        matched
    }

    fn is_explicitly_excluded(&mut self, node: &ConditionNode, process: &ProcessInfo) -> bool {
        if node.negated {
            let mut positive = node.clone();
            positive.negated = false;
            let mut visiting_rules = HashSet::new();
            return self.eval_node(&positive, process, &mut visiting_rules);
        }
        // Only negated children under AND act as exclusions.  A negated child
        // under OR is positive inclusion (A OR NOT B) and must not hard-exclude.
        if let NodeKind::Group {
            combinator: Combinator::All,
            children,
        } = &node.kind
        {
            let children = children.clone();
            for child in &children {
                if self.is_explicitly_excluded(child, process) {
                    return true;
                }
            }
        }
        false
    }

    fn is_vacuous(&self, node: &ConditionNode, visiting_rules: &HashSet<Uuid>) -> bool {
        match &node.kind {
            // A dangling group reference is treated like a missing rule:
            // vacuous, so it can never accidentally match (or, when negated,
            // match everything) after the referenced group gets deleted.
            NodeKind::GroupRef { group_id } => !self.groups_by_id.contains_key(group_id),
            NodeKind::RuleRef { rule_id } => {
                if visiting_rules.contains(rule_id) {
                    return true;
                }
                let Some(saved) = self.rules.get(rule_id) else {
                    return true;
                };
                match &saved.content {
                    SavedRuleContent::Rule { rule } => rule.is_vacuous(),
                    SavedRuleContent::Condition { condition } => {
                        let mut next = visiting_rules.clone();
                        next.insert(*rule_id);
                        self.is_vacuous(condition, &next)
                    }
                }
            }
            NodeKind::Rule { rule } => rule.is_vacuous(),
            NodeKind::Group { children, .. } => children
                .iter()
                .all(|child| self.is_vacuous(child, visiting_rules)),
        }
    }
}

/// Compute memberships of all groups (custom groups, with references resolved
/// live and cycles broken safely).
pub fn compute_group_memberships(
    groups: &[ProcessGroup],
    processes: &[ProcessInfo],
    user_rules: &[SavedRule],
) -> HashMap<Uuid, HashSet<u32>> {
    GroupEvaluator::new(groups, processes, rules_map(user_rules)).compute_memberships()
}

/// Compute the membership of every built-in category using the very same rule
/// definitions that custom groups can reference.
pub fn compute_category_memberships(
    processes: &[ProcessInfo],
    user_rules: &[SavedRule],
) -> HashMap<ProcessCategory, HashSet<u32>> {
    // One synthetic group per category, keyed by the category rule's own ID.
    // The built-in conditions are evaluated by the same engine as custom groups.
    let groups: Vec<ProcessGroup> = ProcessCategory::ALL
        .iter()
        .map(|category| ProcessGroup {
            id: category_rule_id(*category),
            name: category.label().into(),
            icon: String::new(),
            is_dynamic: true,
            condition: category_condition(*category),
            members: Vec::new(),
            include_children: false,
        })
        .collect();
    let evaluated =
        GroupEvaluator::new(&groups, processes, rules_map(user_rules)).compute_memberships();
    let mut out = HashMap::new();
    for category in ProcessCategory::ALL {
        out.insert(
            category,
            evaluated
                .get(&category_rule_id(category))
                .cloned()
                .unwrap_or_default(),
        );
    }
    out
}

/// The built-in category conditions.  Side bar categories, overview cards and
/// references to built-in rules all resolve through these.
pub fn category_condition(category: ProcessCategory) -> ConditionNode {
    match category {
        ProcessCategory::System => ConditionNode::group(
            Combinator::Any,
            vec![
                ConditionNode::rule_ref(RULE_KERNEL),
                ConditionNode::rule_ref(RULE_SYSTEM),
            ],
        ),
        ProcessCategory::Desktop => {
            ConditionNode::group(Combinator::Any, vec![ConditionNode::rule_ref(RULE_DESKTOP)])
        }
        ProcessCategory::Service => {
            ConditionNode::group(Combinator::Any, vec![ConditionNode::rule_ref(RULE_SERVICE)])
        }
        ProcessCategory::Other => {
            ConditionNode::group(Combinator::Any, vec![ConditionNode::rule_ref(RULE_OTHER)])
        }
    }
}

/// Direct matches of a single rule (no descendant expansion), for rule previews.
pub fn count_rule_matches(processes: &[ProcessInfo], rule: &GroupRule) -> usize {
    if rule.is_vacuous() {
        return 0;
    }
    processes.iter().filter(|p| rule_matches(p, rule)).count()
}

// ---------------------------------------------------------------------------
// Human readable conditions
// ---------------------------------------------------------------------------

pub fn describe_condition(
    node: &ConditionNode,
    rules: &HashMap<Uuid, SavedRule>,
    groups: &[ProcessGroup],
) -> String {
    let text = match &node.kind {
        NodeKind::Rule { rule } => describe_rule(rule),
        NodeKind::RuleRef { rule_id } => match rules.get(rule_id) {
            Some(saved) => tf!("规则「{}」", "rule “{}”", saved.name),
            None => tr("已失效的规则引用", "dangling rule reference").into(),
        },
        NodeKind::GroupRef { group_id } => match groups.iter().find(|g| g.id == *group_id) {
            Some(group) => tf!("分组「{}」", "group “{}”", group.name),
            None => tr("已失效的分组引用", "dangling group reference").into(),
        },
        NodeKind::Group {
            combinator,
            children,
        } => {
            let parts: Vec<String> = children
                .iter()
                .map(|child| describe_condition(child, rules, groups))
                .collect();
            if parts.is_empty() {
                tr("空条件", "empty condition").into()
            } else {
                let joiner = match combinator {
                    Combinator::Any => tr(" 或 ", " or "),
                    Combinator::All => tr(" 且 ", " and "),
                };
                format!("({})", parts.join(joiner))
            }
        }
    };
    if node.negated {
        tf!("非 {text}", "not {text}")
    } else {
        text
    }
}

pub fn describe_group(
    group: &ProcessGroup,
    user_rules: &[SavedRule],
    all_groups: &[ProcessGroup],
) -> String {
    if !group.is_dynamic {
        if group.members.is_empty() {
            return tr("静态分组 · 尚未添加成员", "Static group · no members yet").into();
        }
        let names: Vec<String> = group
            .members
            .iter()
            .take(4)
            .map(|m| m.name.clone())
            .collect();
        let separator = tr("、", ", ");
        let listed = names.join(separator);
        if group.members.len() > 4 {
            return tf!(
                "静态成员 · {listed} 等 {} 项",
                "Static members · {listed} and {} more",
                group.members.len()
            );
        }
        return tf!("静态成员 · {listed}", "Static members · {listed}");
    }
    let rules = rules_map(user_rules);
    let mut text = describe_condition(&group.condition, &rules, all_groups);
    if text.starts_with('(') && text.ends_with(')') {
        text = text[1..text.len() - 1].to_string();
    }
    text
}

pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// ---------------------------------------------------------------------------
// Search query language
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cmp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
}

impl Cmp {
    fn test_f64(self, value: f64, target: f64) -> bool {
        match self {
            Cmp::Gt => value > target,
            Cmp::Ge => value >= target,
            Cmp::Lt => value < target,
            Cmp::Le => value <= target,
            Cmp::Eq => (value - target).abs() < f64::EPSILON,
            Cmp::Ne => (value - target).abs() >= f64::EPSILON,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Term {
    Cpu(Cmp, f64),
    Mem(Cmp, u64),
    Threads(Cmp, u32),
    Pid(Cmp, u32),
    Nice(Cmp, i32),
    User(String),
    NameSub(String),
    PathSub(String),
    CmdSub(String),
    Kind(ProcessKind),
    State(char),
    Text(String),
}

#[derive(Clone, Debug)]
pub struct SearchQuery {
    regex: Option<regex::Regex>,
    terms: Vec<Term>,
    pub is_empty: bool,
}

impl SearchQuery {
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(Self {
                regex: None,
                terms: Vec::new(),
                is_empty: true,
            });
        }

        // Regex mode: `re:pattern` or `/pattern/`.
        let regex_pattern = if let Some(rest) = trimmed.strip_prefix("re:") {
            Some(rest)
        } else if trimmed.len() >= 2 && trimmed.starts_with('/') && trimmed.ends_with('/') {
            Some(&trimmed[1..trimmed.len() - 1])
        } else {
            None
        };
        if let Some(pattern) = regex_pattern {
            let regex = RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|err| tf!("正则表达式无效：{err}", "Invalid regular expression: {err}"))?;
            return Ok(Self {
                regex: Some(regex),
                terms: Vec::new(),
                is_empty: false,
            });
        }

        let mut terms = Vec::new();
        for token in trimmed.split_whitespace() {
            terms.push(parse_term(token)?);
        }
        Ok(Self {
            regex: None,
            terms,
            is_empty: false,
        })
    }

    pub fn matches(&self, process: &ProcessInfo) -> bool {
        if self.is_empty {
            return true;
        }
        if let Some(regex) = &self.regex {
            let haystack = format!(
                "{} {} {} {} {}",
                process.name, process.exe, process.cmdline, process.user, process.pid
            );
            return regex.is_match(&haystack);
        }
        self.terms.iter().all(|term| term_matches(term, process))
    }
}

fn split_cmp<'a>(token: &'a str, key: &str) -> Option<(Cmp, &'a str)> {
    let rest = token.strip_prefix(key)?;
    for (op, cmp) in [
        (">=", Cmp::Ge),
        ("<=", Cmp::Le),
        ("!=", Cmp::Ne),
        ("=", Cmp::Eq),
        (">", Cmp::Gt),
        ("<", Cmp::Lt),
    ] {
        if let Some(value) = rest.strip_prefix(op) {
            return Some((cmp, value));
        }
    }
    None
}

fn parse_term(token: &str) -> Result<Term, String> {
    let lower = token.to_lowercase();

    if let Some((cmp, raw)) = split_cmp(&lower, "cpu") {
        let value: f64 = raw.trim_end_matches('%').parse().map_err(|_| {
            tf!(
                "无法解析 CPU 阈值：{token}",
                "Invalid CPU threshold: {token}"
            )
        })?;
        return Ok(Term::Cpu(cmp, value));
    }
    if let Some((cmp, raw)) = split_cmp(&lower, "mem") {
        let bytes = parse_size(raw)
            .ok_or_else(|| tf!("无法解析内存大小：{token}", "Invalid memory size: {token}"))?;
        return Ok(Term::Mem(cmp, bytes));
    }
    if let Some((cmp, raw)) = split_cmp(&lower, "threads") {
        let value: u32 = raw
            .parse()
            .map_err(|_| tf!("无法解析线程数：{token}", "Invalid thread count: {token}"))?;
        return Ok(Term::Threads(cmp, value));
    }
    if let Some((cmp, raw)) = split_cmp(&lower, "pid") {
        let value: u32 = raw
            .parse()
            .map_err(|_| tf!("无法解析 PID：{token}", "Invalid PID: {token}"))?;
        return Ok(Term::Pid(cmp, value));
    }
    if let Some((cmp, raw)) = split_cmp(&lower, "nice") {
        let value: i32 = raw
            .parse()
            .map_err(|_| tf!("无法解析 nice 值：{token}", "Invalid nice value: {token}"))?;
        return Ok(Term::Nice(cmp, value));
    }
    if let Some(raw) = lower
        .strip_prefix("user=")
        .or_else(|| lower.strip_prefix("user:"))
    {
        return Ok(Term::User(raw.to_string()));
    }
    if let Some(raw) = lower.strip_prefix("name:") {
        return Ok(Term::NameSub(raw.to_string()));
    }
    if let Some(raw) = lower.strip_prefix("path:") {
        return Ok(Term::PathSub(raw.to_string()));
    }
    if let Some(raw) = lower.strip_prefix("cmd:") {
        return Ok(Term::CmdSub(raw.to_string()));
    }
    if let Some(raw) = lower.strip_prefix("kind:") {
        let kind = ProcessKind::from_id(raw)
            .ok_or_else(|| tf!("未知进程类型：{raw}", "Unknown process kind: {raw}"))?;
        return Ok(Term::Kind(kind));
    }
    if let Some(raw) = lower.strip_prefix("state:") {
        let ch = raw
            .chars()
            .next()
            .ok_or_else(|| tr("缺少进程状态", "Missing process state").to_string())?;
        return Ok(Term::State(ch.to_ascii_uppercase()));
    }
    if let Some(raw) = lower.strip_prefix("pid:") {
        let value: u32 = raw
            .parse()
            .map_err(|_| tf!("无法解析 PID：{token}", "Invalid PID: {token}"))?;
        return Ok(Term::Pid(Cmp::Eq, value));
    }
    Ok(Term::Text(lower))
}

fn parse_size(raw: &str) -> Option<u64> {
    let split = raw
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(raw.len());
    let (number, unit) = raw.split_at(split);
    let number: f64 = number.parse().ok()?;
    if number < 0.0 || !number.is_finite() {
        return None;
    }
    let multiplier: f64 = match unit.trim() {
        "" | "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * multiplier) as u64)
}

fn term_matches(term: &Term, process: &ProcessInfo) -> bool {
    match term {
        Term::Cpu(cmp, value) => cmp.test_f64(process.cpu_percent as f64, *value),
        Term::Mem(cmp, value) => cmp.test_f64(process.rss_bytes as f64, *value as f64),
        Term::Threads(cmp, value) => cmp.test_f64(process.threads as f64, *value as f64),
        Term::Pid(cmp, value) => cmp.test_f64(process.pid as f64, *value as f64),
        Term::Nice(cmp, value) => cmp.test_f64(process.nice as f64, *value as f64),
        Term::User(value) => process.user.to_lowercase() == *value,
        Term::NameSub(value) => process.name.to_lowercase().contains(value),
        Term::PathSub(value) => process.exe.to_lowercase().contains(value),
        Term::CmdSub(value) => process.cmdline.to_lowercase().contains(value),
        Term::Kind(kind) => process.kind == *kind,
        Term::State(state) => process.state.eq_ignore_ascii_case(state),
        Term::Text(value) => {
            process.name.to_lowercase().contains(value)
                || process.exe.to_lowercase().contains(value)
                || process.cmdline.to_lowercase().contains(value)
                || process.user.to_lowercase().contains(value)
                || process.pid.to_string().contains(value)
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(pid: u32, ppid: u32, name: &str, exe: &str) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            name: name.into(),
            exe: exe.into(),
            cmdline: format!("{exe} --flag"),
            user: "alice".into(),
            uid: 1000,
            kind: ProcessKind::Desktop,
            state: 'S',
            threads: 4,
            nice: 0,
            has_tty: false,
            cgroup: "/user.slice/user-1000.slice/user@1000.service/app.slice/app-test.scope".into(),
            start_time: 0,
            cpu_percent: 1.0,
            rss_bytes: 100 * 1024 * 1024,
            virtual_bytes: 1024 * 1024 * 1024,
            shared_bytes: 10 * 1024 * 1024,
            private_bytes: 90 * 1024 * 1024,
            disk_read_bps: 0.0,
            disk_write_bps: 0.0,
            priority: 20,
            cpu_user_secs: 0.0,
            cpu_system_secs: 0.0,
            pss_bytes: None,
            swap_bytes: None,
            open_fds: None,
            thread_list: Vec::new(),
        }
    }

    fn sample_processes() -> Vec<ProcessInfo> {
        let mut firefox = proc(100, 1, "firefox", "/usr/lib/firefox/firefox");
        firefox.kind = ProcessKind::Desktop;
        firefox.cpu_percent = 12.0;
        firefox.rss_bytes = 900 * 1024 * 1024;
        let mut content = proc(101, 100, "Isolated Web Co", "/usr/lib/firefox/firefox");
        content.kind = ProcessKind::Desktop;
        let mut helper = proc(102, 101, "socket-help", "/usr/lib/firefox/firefox");
        helper.kind = ProcessKind::Desktop;
        let mut bash = proc(200, 1, "bash", "/usr/bin/bash");
        bash.kind = ProcessKind::Other;
        bash.has_tty = true;
        let mut systemd = proc(1, 0, "systemd", "/usr/lib/systemd/systemd");
        systemd.kind = ProcessKind::System;
        systemd.cgroup = "/init.scope".into();
        let mut kworker = proc(50, 2, "kworker/0:1", "");
        kworker.kind = ProcessKind::Kernel;
        kworker.exe = String::new();
        kworker.cgroup = "0::/".into();
        let mut docker = proc(300, 1, "dockerd", "/usr/bin/dockerd");
        docker.kind = ProcessKind::System;
        docker.cgroup = "/system.slice/docker.service".into();
        vec![firefox, content, helper, bash, systemd, kworker, docker]
    }

    #[test]
    fn wildcard_basics() {
        assert!(wildcard_match("*fire*", "Firefox"));
        assert!(wildcard_match("kworker*", "kworker/0:1"));
        assert!(wildcard_match("?ash", "bash"));
        assert!(!wildcard_match("bash", "bashrc"));
        assert!(wildcard_match("*a*b*c*", "xxAyyBzzC"));
    }

    #[test]
    fn starter_browser_group_includes_descendants() {
        let procs = sample_processes();
        let groups = starter_groups();
        let memberships = compute_group_memberships(&groups, &procs, &[]);
        let browsers = &groups[2];
        assert!(memberships[&browsers.id].contains(&100));
        assert!(memberships[&browsers.id].contains(&101));
        assert!(memberships[&browsers.id].contains(&102));
        assert!(!memberships[&browsers.id].contains(&200));
    }

    #[test]
    fn negation_under_and_excludes_descendants() {
        let procs = sample_processes();
        let mut group = ProcessGroup::new_dynamic("Firefox but not helper");
        group.condition = ConditionNode::group(
            Combinator::All,
            vec![
                ConditionNode::simple_rule(RuleKind::NameContains, "firefox"),
                {
                    let mut n = ConditionNode::simple_rule(RuleKind::NameExact, "firefox");
                    n.negated = true;
                    n
                },
            ],
        );
        // Only "firefox" matches the positive part (its name is contained), then
        // it is excluded by nameExact; descendants are not matched by positive.
        let members = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(members[&group.id].is_empty());

        // Match the main firefox, exclude socket-help by AND-NOT: socket-help is
        // removed even though descendant expansion from firefox would have
        // included it.  (Its own children would still be pulled in by expansion.)
        let mut group = ProcessGroup::new_dynamic("no grandchild");
        group.condition = ConditionNode::group(
            Combinator::All,
            vec![
                ConditionNode::simple_rule(RuleKind::NamePattern, "firefox"),
                {
                    let mut n = ConditionNode::simple_rule(RuleKind::NamePattern, "socket-*");
                    n.negated = true;
                    n
                },
            ],
        );
        let members = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(members[&group.id].contains(&100));
        assert!(members[&group.id].contains(&101));
        assert!(!members[&group.id].contains(&102));
    }

    #[test]
    fn negated_empty_group_matches_nothing() {
        let procs = sample_processes();
        let mut group = ProcessGroup::new_dynamic("negated empty");
        group.condition.negated = true;
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(m[&group.id].is_empty());

        let mut group = ProcessGroup::new_dynamic("negated blank leaves");
        group.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::simple_rule(RuleKind::NameContains, "  ")],
        );
        group.condition.negated = true;
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(m[&group.id].is_empty());
    }

    #[test]
    fn negation_under_any_does_not_hard_exclude() {
        let procs = sample_processes();
        let mut group = ProcessGroup::new_dynamic("desktop or not system");
        group.include_children = true;
        group.condition = ConditionNode::group(
            Combinator::Any,
            vec![
                ConditionNode::simple_rule(RuleKind::NameExact, "firefox"),
                {
                    let mut n = ConditionNode::simple_rule(RuleKind::NameExact, "systemd");
                    n.negated = true;
                    n
                },
            ],
        );
        let members = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        // Everything except systemd matches (NOT is a positive combinator here).
        assert!(!members[&group.id].contains(&1));
        assert!(members[&group.id].contains(&200));
    }

    #[test]
    fn group_reference_resolves_and_cycles_are_safe() {
        let procs = sample_processes();
        let mut a = ProcessGroup::new_dynamic("A");
        a.include_children = false;
        a.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::simple_rule(RuleKind::ProcessKind, "system")],
        );
        let mut b = ProcessGroup::new_dynamic("B");
        b.include_children = false;
        b.condition = ConditionNode::group(Combinator::All, vec![ConditionNode::group_ref(a.id)]);
        let mut c = ProcessGroup::new_dynamic("cycle A");
        let mut d = ProcessGroup::new_dynamic("cycle B");
        c.condition = ConditionNode::group(Combinator::Any, vec![ConditionNode::group_ref(d.id)]);
        d.condition = ConditionNode::group(Combinator::Any, vec![ConditionNode::group_ref(c.id)]);
        let members = compute_group_memberships(&[a.clone(), b.clone(), c, d], &procs, &[]);
        assert!(members[&b.id].contains(&1));
        assert!(members[&b.id].contains(&300));
        assert!(!members[&b.id].contains(&100));
    }

    #[test]
    fn dangling_group_reference_is_vacuous_even_when_negated() {
        let procs = sample_processes();
        let missing = Uuid::new_v4();
        let mut negated_only = ProcessGroup::new_dynamic("not missing");
        negated_only.condition = ConditionNode::group(
            Combinator::All,
            vec![{
                let mut node = ConditionNode::group_ref(missing);
                node.negated = true;
                node
            }],
        );
        let mut mixed = ProcessGroup::new_dynamic("not missing or firefox");
        mixed.condition = ConditionNode::group(
            Combinator::Any,
            vec![
                {
                    let mut node = ConditionNode::group_ref(missing);
                    node.negated = true;
                    node
                },
                ConditionNode::simple_rule(RuleKind::NameExact, "firefox"),
            ],
        );
        let m = compute_group_memberships(&[negated_only.clone(), mixed.clone()], &procs, &[]);
        assert!(m[&negated_only.id].is_empty());
        assert!(m[&mixed.id].contains(&100));
        assert!(!m[&mixed.id].contains(&200));
    }

    #[test]
    fn rule_library_reference_updates_live() {
        let procs = sample_processes();
        let mut saved = SavedRule::user_rule("big", GroupRule::new(RuleKind::MemAtLeastMb, "800"));
        let mut group = ProcessGroup::new_dynamic("Big things");
        group.include_children = false;
        group.condition =
            ConditionNode::group(Combinator::All, vec![ConditionNode::rule_ref(saved.id)]);
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[saved.clone()]);
        assert!(m[&group.id].contains(&100));
        assert!(!m[&group.id].contains(&101));

        saved.content = SavedRuleContent::Rule {
            rule: GroupRule::new(RuleKind::MemAtLeastMb, "1000"),
        };
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[saved]);
        assert!(m[&group.id].is_empty());
    }

    #[test]
    fn saved_condition_and_vacuous_rules() {
        let procs = sample_processes();
        let mut saved = SavedRule::user_rule("blank", GroupRule::new(RuleKind::NameContains, "  "));
        let mut group = ProcessGroup::new_dynamic("Any with blank");
        group.condition = ConditionNode::group(
            Combinator::Any,
            vec![
                ConditionNode::rule_ref(saved.id),
                ConditionNode::simple_rule(RuleKind::NameExact, "firefox"),
            ],
        );
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[saved.clone()]);
        assert!(m[&group.id].contains(&100));
        // Blank rule alone matches nothing.
        let mut only_blank = ProcessGroup::new_dynamic("Only blank");
        only_blank.condition =
            ConditionNode::group(Combinator::Any, vec![ConditionNode::rule_ref(saved.id)]);
        saved.content = SavedRuleContent::Condition {
            condition: ConditionNode::group(
                Combinator::Any,
                vec![ConditionNode::simple_rule(RuleKind::NameExact, "bash")],
            ),
        };
        let m = compute_group_memberships(&[group, only_blank.clone()], &procs, &[saved]);
        assert!(m[&only_blank.id].contains(&200));
    }

    #[test]
    fn static_group_and_add_process() {
        let procs = sample_processes();
        let mut group = ProcessGroup::new_static("My apps");
        assert!(group.add_process(&procs[0]));
        assert!(!group.add_process(&procs[0]));
        assert!(group.add_process(&procs[3]));
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(m[&group.id].contains(&100));
        assert!(m[&group.id].contains(&101)); // include_children
        assert!(m[&group.id].contains(&200));
    }

    #[test]
    fn add_process_to_all_or_negated_group_guarantees_membership() {
        let procs = sample_processes();
        let mut group = ProcessGroup::new_dynamic("All group");
        group.condition = ConditionNode::group(
            Combinator::All,
            vec![ConditionNode::simple_rule(RuleKind::ProcessKind, "system")],
        );
        assert!(group.add_process(&procs[0]));
        let m = compute_group_memberships(std::slice::from_ref(&group), &procs, &[]);
        assert!(m[&group.id].contains(&100));

        let mut negated = ProcessGroup::new_dynamic("Negated root");
        negated.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::simple_rule(RuleKind::ProcessKind, "system")],
        );
        negated.condition.negated = true;
        assert!(negated.add_process(&procs[4]));
        let m = compute_group_memberships(std::slice::from_ref(&negated), &procs, &[]);
        assert!(m[&negated.id].contains(&1));

        // Even when the exact same leaf already exists inside a negated root,
        // adding the process must still guarantee it becomes a member.
        let mut negated_same_leaf = ProcessGroup::new_dynamic("Not firefox");
        negated_same_leaf.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::simple_rule(
                RuleKind::NameContains,
                "firefox",
            )],
        );
        negated_same_leaf.condition.negated = true;
        assert!(
            !compute_group_memberships(std::slice::from_ref(&negated_same_leaf), &procs, &[])
                [&negated_same_leaf.id]
                .contains(&100)
        );
        assert!(negated_same_leaf.add_process(&procs[0]));
        let m = compute_group_memberships(std::slice::from_ref(&negated_same_leaf), &procs, &[]);
        assert!(m[&negated_same_leaf.id].contains(&100));
    }

    #[test]
    fn categories_match_builtin_rules() {
        let procs = sample_processes();
        let cats = compute_category_memberships(&procs, &[]);
        assert!(cats[&ProcessCategory::System].contains(&1));
        assert!(cats[&ProcessCategory::System].contains(&50));
        assert!(cats[&ProcessCategory::System].contains(&300));
        assert!(cats[&ProcessCategory::Desktop].contains(&100));
        assert!(cats[&ProcessCategory::Other].contains(&200));
        assert!(!cats[&ProcessCategory::Other].contains(&100));
    }

    #[test]
    fn search_conditions() {
        let procs = sample_processes();
        let q = SearchQuery::parse("cpu>10 mem>500MB").unwrap();
        let hits: Vec<u32> = procs
            .iter()
            .filter(|p| q.matches(p))
            .map(|p| p.pid)
            .collect();
        assert_eq!(hits, vec![100]);
        let q = SearchQuery::parse("kind:system user=alice").unwrap();
        let hits: Vec<u32> = procs
            .iter()
            .filter(|p| q.matches(p))
            .map(|p| p.pid)
            .collect();
        assert_eq!(hits, vec![1, 300]);
        let q = SearchQuery::parse("re:web co").unwrap();
        let hits: Vec<u32> = procs
            .iter()
            .filter(|p| q.matches(p))
            .map(|p| p.pid)
            .collect();
        assert_eq!(hits, vec![101]);
        assert!(SearchQuery::parse("/[/").is_err());
        assert!(SearchQuery::parse("cpu>abc").is_err());
        let q = SearchQuery::parse("firefox").unwrap();
        assert!(q.matches(&procs[0]));
        assert!(!q.matches(&procs[3]));
    }

    #[test]
    fn size_parser() {
        assert_eq!(parse_size("500"), Some(500 * 1024 * 1024));
        assert_eq!(parse_size("1gb"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_size("1.5g"), Some(1536 * 1024 * 1024));
        assert_eq!(parse_size("128kb"), Some(128 * 1024));
        assert_eq!(parse_size("abc"), None);
    }

    #[test]
    fn process_add_rule_matches_name() {
        let procs = sample_processes();
        let rule = rule_for_process(&procs[0]);
        assert!(rule_matches(&procs[0], &rule));
        assert!(rule_matches(&procs[5], &rule_for_process(&procs[5])));
    }

    #[test]
    fn serde_roundtrip() {
        let groups = starter_groups();
        let json = serde_json::to_string(&groups).unwrap();
        assert!(json.contains("\"isDynamic\":true"));
        assert!(json.contains("\"includeChildren\":true"));
        let back: Vec<ProcessGroup> = serde_json::from_str(&json).unwrap();
        assert_eq!(groups, back);

        // Node references use camelCase field names in JSON.
        let mut referencing = ProcessGroup::new_dynamic("refs");
        referencing.condition = ConditionNode::group(
            Combinator::Any,
            vec![
                ConditionNode::rule_ref(RULE_CONTAINER),
                ConditionNode::group_ref(groups[0].id),
            ],
        );
        let json = serde_json::to_string(&referencing).unwrap();
        assert!(json.contains("\"ruleId\""));
        assert!(json.contains("\"groupId\""));
        let back: ProcessGroup = serde_json::from_str(&json).unwrap();
        assert_eq!(referencing, back);
        let saved = SavedRule::user_rule("test", GroupRule::new(RuleKind::NameContains, "x"));
        let json = serde_json::to_string(&saved).unwrap();
        let back: SavedRule = serde_json::from_str(&json).unwrap();
        assert_eq!(saved, back);
    }

    #[test]
    fn every_rule_kind_matches_expected_process_fields() {
        let procs = sample_processes();
        let firefox = &procs[0];
        let bash = &procs[3];
        let kworker = &procs[5];
        let docker = &procs[6];

        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::NameContains, "FIRE")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::NameExact, "firefox")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::NamePattern, "fire*")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::CmdlineContains, "--FLAG")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::PathContains, "/firefox/")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::PathPrefix, "/usr/lib/")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::User, "bob")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::User, "alice")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::Uid, "1000")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::ProcessKind, "desktop")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::ProcessKind, "nonsense")
        ));
        assert!(rule_matches(firefox, &GroupRule::new(RuleKind::State, "s")));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::CgroupContains, "app.slice")
        ));
        assert!(rule_matches(
            kworker,
            &GroupRule::new(RuleKind::PathEmpty, "")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::PathEmpty, "")
        ));
        assert!(rule_matches(bash, &GroupRule::new(RuleKind::HasTty, "")));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::HasTty, "")
        ));
        assert!(rule_matches(
            docker,
            &GroupRule::new(RuleKind::SystemdService, "")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::CpuAtLeast, "10")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::CpuAtLeast, "20")
        ));
        assert!(rule_matches(
            firefox,
            &GroupRule::new(RuleKind::MemAtLeastMb, "800")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::MemAtLeastMb, "1000")
        ));
        assert!(rule_matches(
            bash,
            &GroupRule::new(RuleKind::ThreadsAtLeast, "4")
        ));
        assert!(!rule_matches(
            bash,
            &GroupRule::new(RuleKind::ThreadsAtLeast, "5")
        ));

        let mut flatpak = proc(400, 1, "app", "/app/org.example.App/bin/app");
        flatpak.cgroup = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-flatpak-org.example.App-1.scope".into();
        assert!(flatpak.is_flatpak());
        assert!(rule_matches(
            &flatpak,
            &GroupRule::new(RuleKind::Flatpak, "")
        ));

        let mut container = proc(401, 1, "nginx", "/usr/sbin/nginx");
        container.cgroup = "/system.slice/docker-abcdef.scope".into();
        assert!(container.is_container());
        assert!(rule_matches(
            &container,
            &GroupRule::new(RuleKind::Container, "")
        ));
        assert!(rule_matches(
            &docker,
            &GroupRule::new(RuleKind::CgroupContains, "docker")
        ));

        // Missing values never match.
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::NameContains, "  ")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::Uid, "abc")
        ));
        assert!(!rule_matches(
            firefox,
            &GroupRule::new(RuleKind::CpuAtLeast, "abc")
        ));
    }

    #[test]
    fn condition_tree_edit_helpers() {
        let mut root = ConditionNode::group(
            Combinator::Any,
            vec![
                ConditionNode::simple_rule(RuleKind::NameContains, "a"),
                ConditionNode::group(
                    Combinator::All,
                    vec![ConditionNode::rule_ref(RULE_CONTAINER)],
                ),
            ],
        );
        let nested_id = root.children()[1].id;
        let rule_id = root.children()[0].id;
        assert_eq!(root.leaf_count(), 2);

        if let Some(node) = root.find_mut(rule_id) {
            node.negated = true;
        }
        assert!(root.find(rule_id).unwrap().negated);

        let mut refs = HashSet::new();
        root.referenced_rule_ids(&mut refs);
        assert!(refs.contains(&RULE_CONTAINER));
        assert_eq!(refs.len(), 1);

        assert!(root.remove(nested_id));
        assert!(root.find(nested_id).is_none());
        assert!(!root.remove(nested_id));
        assert_eq!(root.leaf_count(), 1);
    }

    #[test]
    fn group_reference_expands_children_of_referenced_members() {
        let procs = sample_processes();
        // "Firefox launcher" matches only the main firefox, then expands to all
        // descendants (content + socket helper).
        let mut base = ProcessGroup::new_dynamic("Firefox tree");
        base.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::simple_rule(RuleKind::NameExact, "firefox")],
        );
        let mut wrapper = ProcessGroup::new_dynamic("Wrapper");
        wrapper.include_children = false;
        wrapper.condition =
            ConditionNode::group(Combinator::Any, vec![ConditionNode::group_ref(base.id)]);
        let m = compute_group_memberships(&[base, wrapper.clone()], &procs, &[]);
        assert!(m[&wrapper.id].contains(&100));
        assert!(m[&wrapper.id].contains(&101));
        assert!(m[&wrapper.id].contains(&102));
        assert!(!m[&wrapper.id].contains(&200));
    }

    #[test]
    fn summary_is_readable() {
        let groups = starter_groups();
        let text = describe_group(&groups[0], &[], &groups);
        assert!(text.contains("CPU"));
        assert!(text.contains("512"));
        assert!(text.contains("或"));
    }
}
