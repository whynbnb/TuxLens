//! Linux /sys and /proc collectors for hardware pages: CPU topology,
//! frequencies and sensors, memory breakdown, GPUs, NPUs, block devices,
//! network interfaces and batteries.
//!
//! Everything here is read-only and uses plain files; missing files simply
//! produce empty values so the UI can show a helpful empty state.

use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

use crate::model::{
    BatteryInfo, CacheInfo, CpuDetails, DeviceSnapshot, DiskInfo, FanReading, GpuInfo,
    MemoryDetails, NetInterfaceInfo, NetKind, NpuInfo, SensorReading,
};

#[derive(Clone, Debug, Default)]
struct CpuStatic {
    physical_cores: usize,
    sockets: usize,
    architecture: String,
    virtualization: Option<String>,
    max_freq_mhz: Option<u64>,
    base_freq_mhz: Option<u64>,
}

pub struct DeviceSampler {
    cpu_static: CpuStatic,
    prev_net: HashMap<String, (u64, u64)>,
    prev_disk: HashMap<String, (u64, u64, u64)>,
    has_prev: bool,
}

impl DeviceSampler {
    pub fn new() -> Self {
        Self {
            cpu_static: read_cpu_static(),
            prev_net: HashMap::new(),
            prev_disk: HashMap::new(),
            has_prev: false,
        }
    }

    pub fn sample(&mut self, dt: f64) -> DeviceSnapshot {
        let cpu_count = fs::read_to_string("/proc/stat")
            .map(|content| {
                content
                    .lines()
                    .filter(|line| line.starts_with("cpu") && !line.starts_with("cpu "))
                    .count()
            })
            .unwrap_or(0);
        let cpu = CpuDetails {
            physical_cores: self.cpu_static.physical_cores,
            sockets: self.cpu_static.sockets,
            architecture: self.cpu_static.architecture.clone(),
            virtualization: self.cpu_static.virtualization.clone(),
            max_freq_mhz: self.cpu_static.max_freq_mhz,
            base_freq_mhz: self.cpu_static.base_freq_mhz,
            core_freqs_mhz: read_core_freqs(cpu_count.max(1)),
            temperatures: read_temperatures(),
            fans: read_fans(),
            caches: read_caches(),
            total_processes: count_processes(),
            total_threads: read_total_threads(),
            open_handles: read_open_handles(),
        };

        let memory = read_memory_details();
        let gpus = read_gpus();
        let npus = read_npus();
        let disks = self.sample_disks(dt);
        let networks = self.sample_networks(dt);
        let batteries = read_batteries();

        DeviceSnapshot {
            cpu,
            memory,
            gpus,
            npus,
            disks,
            networks,
            batteries,
        }
    }

    fn sample_disks(&mut self, dt: f64) -> Vec<DiskInfo> {
        let mounts = read_mounts();
        let mut disks = Vec::new();
        let mut next_prev: HashMap<String, (u64, u64, u64)> = HashMap::new();
        let Ok(entries) = fs::read_dir("/sys/block") else {
            return disks;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("loop") || name.starts_with("ram") || name.starts_with("fd") {
                continue;
            }
            let dir = entry.path();
            let is_virtual = name.starts_with("dm-")
                || name.starts_with("md")
                || name.starts_with("zram")
                || name.starts_with("nbd");
            let size_sectors = read_u64(dir.join("size")).unwrap_or(0);
            let model = read_trimmed(dir.join("device/model"))
                .or_else(|| read_trimmed(dir.join("device/name")))
                .or_else(|| read_trimmed(dir.join("dm/name")))
                .unwrap_or_default();
            let removable = read_u64(dir.join("removable")).unwrap_or(0) == 1;
            let read_only = read_u64(dir.join("ro")).unwrap_or(0) == 1;
            let rotational = read_u64(dir.join("queue/rotational")).map(|v| v == 1);
            let link_speed = read_trimmed(dir.join("device/device/current_link_speed"))
                .or_else(|| read_trimmed(dir.join("device/current_link_speed")));

            let stat = read_trimmed(dir.join("stat")).unwrap_or_default();
            let fields: Vec<u64> = stat
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            let read_sectors = fields.get(2).copied().unwrap_or(0);
            let write_sectors = fields.get(6).copied().unwrap_or(0);
            let io_ticks = fields.get(9).copied().unwrap_or(0);
            let (read_bps, write_bps, busy_percent) = match self.prev_disk.get(&name) {
                Some(&(pr, pw, pticks)) if self.has_prev && dt > 0.0 => (
                    read_sectors.saturating_sub(pr) as f64 * 512.0 / dt,
                    write_sectors.saturating_sub(pw) as f64 * 512.0 / dt,
                    Some(
                        ((io_ticks.saturating_sub(pticks) as f64 / (dt * 1000.0) * 100.0)
                            .clamp(0.0, 100.0)) as f32,
                    ),
                ),
                _ => (0.0, 0.0, None),
            };
            next_prev.insert(name.clone(), (read_sectors, write_sectors, io_ticks));

            let mount_points = mounts
                .iter()
                .filter(|(source, _, _)| {
                    let base = source.rsplit('/').next().unwrap_or(source);
                    let Some(suffix) = base.strip_prefix(&name) else {
                        return false;
                    };
                    if suffix.is_empty() {
                        return true;
                    }
                    let digits = if name.starts_with("nvme") || name.starts_with("mmcblk") {
                        suffix.strip_prefix('p').unwrap_or("")
                    } else {
                        suffix
                    };
                    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())
                })
                .map(|(_, mount, fs)| format!("{mount} ({fs})"))
                .collect();

            disks.push(DiskInfo {
                name,
                model,
                size_bytes: size_sectors.saturating_mul(512),
                removable,
                read_only,
                rotational,
                read_bps,
                write_bps,
                read_total_bytes: read_sectors.saturating_mul(512),
                write_total_bytes: write_sectors.saturating_mul(512),
                link_speed,
                mount_points,
                is_virtual,
                busy_percent,
            });
        }
        self.prev_disk = next_prev;
        disks.sort_by(|a, b| {
            a.is_virtual
                .cmp(&b.is_virtual)
                .then_with(|| a.name.cmp(&b.name))
        });
        disks
    }

    fn sample_networks(&mut self, dt: f64) -> Vec<NetInterfaceInfo> {
        let counters = read_net_dev();
        let addresses = read_net_addresses();
        let wireless = read_wireless();
        let mut networks = Vec::new();
        let mut next_prev = HashMap::new();
        let Ok(entries) = fs::read_dir("/sys/class/net") else {
            return networks;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "lo" {
                continue;
            }
            let dir = entry.path();
            let type_num = read_u64(dir.join("type")).unwrap_or(0);
            let kind = classify_net(&dir, &name, type_num);
            let operstate = read_trimmed(dir.join("operstate")).unwrap_or_default();
            let speed_mbps = read_i64(dir.join("speed"))
                .filter(|v| *v > 0)
                .map(|v| v as u64);
            let mac = read_trimmed(dir.join("address")).unwrap_or_default();
            let mtu = read_u64(dir.join("mtu")).unwrap_or(0);
            let (rx_bytes, tx_bytes) = counters.get(&name).copied().unwrap_or((0, 0));
            let (rx_bps, tx_bps) = match self.prev_net.get(&name) {
                Some(&(prx, ptx)) if self.has_prev && dt > 0.0 => (
                    rx_bytes.saturating_sub(prx) as f64 / dt,
                    tx_bytes.saturating_sub(ptx) as f64 / dt,
                ),
                _ => (0.0, 0.0),
            };
            next_prev.insert(name.clone(), (rx_bytes, tx_bytes));
            let iface_addresses = addresses.get(&name).cloned().unwrap_or_default();
            let (wifi_link_quality, wifi_signal_dbm, wifi_noise_dbm) = wireless
                .get(&name)
                .copied()
                .map(|(q, l, n)| (Some(q), Some(l), n))
                .unwrap_or((None, None, None));
            networks.push(NetInterfaceInfo {
                name,
                kind,
                operstate,
                speed_mbps,
                mac,
                mtu,
                rx_bytes,
                tx_bytes,
                rx_bps,
                tx_bps,
                addresses: iface_addresses,
                wifi_signal_dbm,
                wifi_link_quality,
                wifi_noise_dbm,
            });
        }
        self.prev_net = next_prev;
        self.has_prev = true;
        networks.sort_by(|a, b| {
            let rank = |k: NetKind| match k {
                NetKind::Ethernet => 0,
                NetKind::Wifi => 1,
                NetKind::Vpn => 2,
                NetKind::Bridge => 3,
                NetKind::Virtual => 4,
                NetKind::Other => 5,
                NetKind::Loopback => 6,
            };
            rank(a.kind)
                .cmp(&rank(b.kind))
                .then_with(|| a.name.cmp(&b.name))
        });
        networks
    }
}

// ---------------------------------------------------------------------------
// CPU
// ---------------------------------------------------------------------------

fn read_cpu_static() -> CpuStatic {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let (physical_cores, sockets) = parse_cpu_topology(&cpuinfo);
    let virtualization = read_trimmed("/sys/hypervisor/type").or_else(|| {
        let flags = cpuinfo
            .lines()
            .find(|line| line.starts_with("flags"))
            .unwrap_or("");
        if flags.split_whitespace().any(|flag| flag == "hypervisor") {
            Some("guest".into())
        } else {
            None
        }
    });
    let max_freq_mhz = read_max_cpu_freq();
    let base_freq_mhz = read_base_cpu_freq();
    CpuStatic {
        physical_cores,
        sockets,
        architecture: std::env::consts::ARCH.to_string(),
        virtualization,
        max_freq_mhz,
        base_freq_mhz,
    }
}

fn parse_cpu_topology(cpuinfo: &str) -> (usize, usize) {
    let mut sockets = HashSet::new();
    let mut cores = HashSet::new();
    let mut logical = 0usize;
    let mut cur_phys: Option<u32> = None;
    let mut cur_core: Option<u32> = None;
    let flush = |phys: &mut Option<u32>,
                 core: &mut Option<u32>,
                 sockets: &mut HashSet<u32>,
                 cores: &mut HashSet<(u32, u32)>| {
        if let (Some(p), Some(c)) = (*phys, *core) {
            sockets.insert(p);
            cores.insert((p, c));
        }
        *phys = None;
        *core = None;
    };
    for line in cpuinfo.lines() {
        if line.trim().is_empty() {
            flush(&mut cur_phys, &mut cur_core, &mut sockets, &mut cores);
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "processor" => logical += 1,
            "physical id" => cur_phys = value.trim().parse().ok(),
            "core id" => cur_core = value.trim().parse().ok(),
            _ => {}
        }
    }
    flush(&mut cur_phys, &mut cur_core, &mut sockets, &mut cores);
    let physical = if cores.is_empty() {
        logical.max(1)
    } else {
        cores.len()
    };
    let socket_count = if sockets.is_empty() { 1 } else { sockets.len() };
    (physical, socket_count)
}

fn read_max_cpu_freq() -> Option<u64> {
    let mut best: Option<u64> = None;
    let entries = fs::read_dir("/sys/devices/system/cpu").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let base = entry.path().join("cpufreq");
        let khz = read_u64(base.join("cpuinfo_max_freq"))
            .or_else(|| read_u64(base.join("scaling_max_freq")));
        if let Some(khz) = khz {
            let mhz = (khz + 500) / 1000;
            best = Some(best.map_or(mhz, |current| current.max(mhz)));
        }
    }
    best
}

fn read_base_cpu_freq() -> Option<u64> {
    let mut best: Option<u64> = None;
    let entries = fs::read_dir("/sys/devices/system/cpu").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let base = entry.path().join("cpufreq");
        let khz = read_u64(base.join("base_frequency"));
        if let Some(khz) = khz {
            let mhz = (khz + 500) / 1000;
            best = Some(best.map_or(mhz, |current| current.max(mhz)));
        }
    }
    best
}

fn read_core_freqs(cpu_count: usize) -> Vec<Option<u64>> {
    let mut freqs = Vec::with_capacity(cpu_count);
    for index in 0..cpu_count {
        let base = format!("/sys/devices/system/cpu/cpu{index}/cpufreq");
        let khz = read_u64(format!("{base}/scaling_cur_freq"))
            .or_else(|| read_u64(format!("{base}/cpuinfo_cur_freq")));
        freqs.push(khz.map(|v| (v + 500) / 1000));
    }
    freqs
}

fn read_fans() -> Vec<FanReading> {
    let mut readings = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return readings;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let chip = read_trimmed(dir.join("name")).unwrap_or_else(|| "hwmon".into());
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let fname = file.file_name().to_string_lossy().into_owned();
            if !fname.starts_with("fan") || !fname.ends_with("_input") {
                continue;
            }
            let Some(raw) = read_u64(file.path()) else {
                continue;
            };
            if raw > 100_000 {
                continue;
            }
            let stem = fname.trim_end_matches("_input");
            let label =
                read_trimmed(dir.join(format!("{stem}_label"))).unwrap_or_else(|| stem.to_string());
            readings.push(FanReading {
                chip: chip.clone(),
                label,
                rpm: raw as u32,
            });
        }
    }
    readings.sort_by(|a, b| {
        a.chip
            .to_lowercase()
            .cmp(&b.chip.to_lowercase())
            .then_with(|| a.label.cmp(&b.label))
    });
    readings
}

fn read_caches() -> Vec<CacheInfo> {
    let base = Path::new("/sys/devices/system/cpu/cpu0/cache");
    let Ok(entries) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut merged: Vec<CacheInfo> = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("index") {
            continue;
        }
        let Some(level) = read_u64(dir.join("level")).map(|v| v as u32) else {
            continue;
        };
        let Some(size_kb) = read_trimmed(dir.join("size")).and_then(|s| parse_cache_size_kb(&s))
        else {
            continue;
        };
        let kind = read_trimmed(dir.join("type")).unwrap_or_else(|| "Unified".into());
        if let Some(existing) = merged
            .iter_mut()
            .find(|cache| cache.level == level && cache.kind == kind)
        {
            existing.size_kb = existing.size_kb.max(size_kb);
        } else {
            merged.push(CacheInfo {
                level,
                kind,
                size_kb,
            });
        }
    }
    merged.sort_by(|a, b| a.level.cmp(&b.level).then_with(|| a.kind.cmp(&b.kind)));
    merged
}

fn parse_cache_size_kb(text: &str) -> Option<u64> {
    let text = text.trim();
    let (digits, multiplier) = match text.chars().last()? {
        'K' | 'k' => (&text[..text.len() - 1], 1u64),
        'M' | 'm' => (&text[..text.len() - 1], 1024u64),
        'G' | 'g' => (&text[..text.len() - 1], 1024u64 * 1024),
        _ => (text, 1u64),
    };
    digits
        .trim()
        .parse::<u64>()
        .ok()
        .map(|value| value.saturating_mul(multiplier))
}

fn count_processes() -> usize {
    fs::read_dir("/proc")
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry.file_name().to_str().is_some_and(|name| {
                        !name.is_empty() && name.chars().all(|c| c.is_ascii_digit())
                    })
                })
                .count()
        })
        .unwrap_or(0)
}

fn read_total_threads() -> usize {
    fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|content| parse_loadavg_threads(&content))
        .unwrap_or(0)
}

fn parse_loadavg_threads(content: &str) -> Option<usize> {
    let token = content.split_whitespace().nth(3)?;
    token.split_once('/')?.1.parse().ok()
}

fn read_open_handles() -> Option<u64> {
    let content = fs::read_to_string("/proc/sys/fs/file-nr").ok()?;
    content.split_whitespace().next()?.parse().ok()
}

fn read_temperatures() -> Vec<SensorReading> {
    let mut readings = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/hwmon") else {
        return readings;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        let chip = read_trimmed(dir.join("name")).unwrap_or_else(|| "hwmon".into());
        let Ok(files) = fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let fname = file.file_name().to_string_lossy().into_owned();
            if !fname.starts_with("temp") || !fname.ends_with("_input") {
                continue;
            }
            let Some(raw) = read_i64(file.path()) else {
                continue;
            };
            if raw <= 0 || raw > 200_000 {
                continue;
            }
            let stem = fname.trim_end_matches("_input");
            let label =
                read_trimmed(dir.join(format!("{stem}_label"))).unwrap_or_else(|| stem.to_string());
            readings.push(SensorReading {
                chip: chip.clone(),
                label,
                celsius: raw as f32 / 1000.0,
            });
        }
    }
    readings.sort_by(|a, b| {
        a.chip
            .to_lowercase()
            .cmp(&b.chip.to_lowercase())
            .then_with(|| a.label.cmp(&b.label))
    });
    readings
}

// ---------------------------------------------------------------------------
// Memory details
// ---------------------------------------------------------------------------

fn read_memory_details() -> MemoryDetails {
    match fs::read_to_string("/proc/meminfo") {
        Ok(content) => parse_memory_details(&content),
        Err(_) => MemoryDetails::default(),
    }
}

fn parse_memory_details(content: &str) -> MemoryDetails {
    let mut details = MemoryDetails::default();
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("");
        let kb: u64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let bytes = kb.saturating_mul(1024);
        match key {
            "Buffers:" => details.buffers = bytes,
            "Shmem:" => details.shared = bytes,
            "Slab:" => details.slab = bytes,
            "SReclaimable:" => details.sreclaimable = bytes,
            "SwapCached:" => details.swap_cached = bytes,
            "Dirty:" => details.dirty = bytes,
            "Writeback:" => details.writeback = bytes,
            "AnonPages:" => details.anon_pages = bytes,
            _ => {}
        }
    }
    details
}

// ---------------------------------------------------------------------------
// GPUs / NPUs
// ---------------------------------------------------------------------------

fn read_gpus() -> Vec<GpuInfo> {
    let mut gpus = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return gpus;
    };
    let mut cards: Vec<(u32, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let index = name.strip_prefix("card")?.parse::<u32>().ok()?;
            Some((index, entry.path()))
        })
        .collect();
    cards.sort_by_key(|(index, _)| *index);
    let nvidia_info = read_nvidia_gpu_info();

    for (_, dir) in cards {
        let card = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let device = dir.join("device");
        let uevent = read_key_values(device.join("uevent"));
        let vendor_id = uevent
            .get("PCI_ID")
            .and_then(|id| id.split(':').next())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let device_id = uevent
            .get("PCI_ID")
            .and_then(|id| id.split(':').nth(1))
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let pci_slot = uevent.get("PCI_SLOT_NAME").cloned().unwrap_or_default();
        let driver = fs::read_link(device.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .or_else(|| uevent.get("DRIVER").cloned())
            .unwrap_or_default();
        let vendor = vendor_name(&vendor_id);
        let name = nvidia_info
            .get(&pci_slot.to_lowercase())
            .cloned()
            .unwrap_or_else(|| format!("{vendor} GPU"));

        let hwmon = first_hwmon_dir(&device);
        let temperature_c = hwmon.as_ref().and_then(|dir| first_temp_celsius(dir));
        let power_w = hwmon.as_ref().and_then(|dir| {
            read_hwmon_power_w(&dir.join("power1_average"))
                .or_else(|| read_hwmon_power_w(&dir.join("power1_input")))
        });
        let max_power_w = hwmon
            .as_ref()
            .and_then(|dir| read_hwmon_power_w(&dir.join("power1_cap")));
        let freq_mhz = hwmon
            .as_ref()
            .and_then(|dir| read_u64(dir.join("freq1_input")))
            .map(|hz| hz / 1_000_000);
        let max_freq_mhz = hwmon
            .as_ref()
            .and_then(|dir| read_u64(dir.join("freq1_max")))
            .map(|hz| hz / 1_000_000);

        let busy_percent = read_trimmed(device.join("gpu_busy_percent"))
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| v.clamp(0.0, 100.0));
        let memory_total = read_u64(device.join("mem_info_vram_total"));
        let memory_used = read_u64(device.join("mem_info_vram_used"));
        let gtt_total = read_u64(device.join("mem_info_gtt_total"));
        let gtt_used = read_u64(device.join("mem_info_gtt_used"));
        let mem_freq_mhz = read_dpm_freq_mhz(device.join("pp_dpm_mclk"));

        gpus.push(GpuInfo {
            card,
            name,
            vendor,
            vendor_id,
            device_id,
            driver,
            pci_slot,
            busy_percent,
            memory_used,
            memory_total,
            gtt_used,
            gtt_total,
            temperature_c,
            power_w,
            max_power_w,
            freq_mhz,
            max_freq_mhz,
            mem_freq_mhz,
            video_encoder: None,
            video_decoder: None,
        });
    }
    gpus
}

fn vendor_name(id: &str) -> String {
    match id {
        "1002" | "1022" => "AMD".into(),
        "10de" => "NVIDIA".into(),
        "8086" => "Intel".into(),
        "14e4" => "Broadcom".into(),
        "13b5" => "ARM".into(),
        _ => "GPU".into(),
    }
}

fn read_nvidia_gpu_info() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir("/proc/driver/nvidia/gpus") else {
        return map;
    };
    for entry in entries.flatten() {
        let slot = entry.file_name().to_string_lossy().to_lowercase();
        if let Ok(content) = fs::read_to_string(entry.path().join("information")) {
            if let Some(model) = content.lines().find_map(|line| {
                line.strip_prefix("Model:")
                    .map(|value| value.trim().to_string())
            }) {
                map.insert(slot, model);
            }
        }
    }
    map
}

fn read_npus() -> Vec<NpuInfo> {
    let mut npus = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/accel") else {
        return npus;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("accel") {
            continue;
        }
        let dir = entry.path();
        let device = dir.join("device");
        let uevent = read_key_values(device.join("uevent"));
        let driver = fs::read_link(device.join("driver"))
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .or_else(|| uevent.get("DRIVER").cloned())
            .unwrap_or_default();
        let pci_slot = uevent.get("PCI_SLOT_NAME").cloned().unwrap_or_default();
        let pci_id = uevent.get("PCI_ID").cloned().unwrap_or_default();
        let vendor = pci_id
            .split(':')
            .next()
            .map(|id| vendor_name(&id.to_ascii_lowercase()))
            .unwrap_or_else(|| "NPU".into());
        let power_status =
            read_trimmed(dir.join("device/power/runtime_status")).unwrap_or_default();
        let runtime_suspended_ms = read_u64(dir.join("device/power/runtime_suspended_time"));
        npus.push(NpuInfo {
            name: format!("{vendor} NPU"),
            driver,
            pci_slot,
            pci_id,
            power_status,
            runtime_suspended_ms,
        });
    }
    npus
}

fn first_hwmon_dir(device: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(device.join("hwmon")).ok()?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
}

fn first_temp_celsius(hwmon: &Path) -> Option<f32> {
    let entries = fs::read_dir(hwmon).ok()?;
    let mut best: Option<f32> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("temp") || !name.ends_with("_input") {
            continue;
        }
        if let Some(raw) = read_i64(entry.path()) {
            if raw > 0 && raw <= 200_000 {
                let value = raw as f32 / 1000.0;
                best = Some(best.map_or(value, |current| current.max(value)));
            }
        }
    }
    best
}

fn read_hwmon_power_w(path: &Path) -> Option<f32> {
    read_u64(path).map(|microwatts| microwatts as f32 / 1_000_000.0)
}

fn read_dpm_freq_mhz(path: impl AsRef<Path>) -> Option<u64> {
    let content = fs::read_to_string(path).ok()?;
    let mut active: Option<u64> = None;
    let mut last: Option<u64> = None;
    for line in content.lines() {
        // Lines look like `1: 2800Mhz *`.
        let rest = line.split_once(':').map(|(_, rest)| rest).unwrap_or(line);
        let Some(token) = rest.split_whitespace().next() else {
            continue;
        };
        let digits: String = token.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(freq) = digits.parse::<u64>() else {
            continue;
        };
        last = Some(freq);
        if line.contains('*') {
            active = Some(freq);
        }
    }
    active.or(last)
}

// ---------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------

fn read_net_dev() -> HashMap<String, (u64, u64)> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string("/proc/net/dev") else {
        return map;
    };
    for line in content.lines().skip(2) {
        let Some((iface, data)) = line.split_once(':') else {
            continue;
        };
        let fields: Vec<&str> = data.split_whitespace().collect();
        if fields.len() >= 9 {
            let rx = fields[0].parse::<u64>().unwrap_or(0);
            let tx = fields[8].parse::<u64>().unwrap_or(0);
            map.insert(iface.trim().to_string(), (rx, tx));
        }
    }
    map
}

fn classify_net(dir: &Path, name: &str, type_num: u64) -> NetKind {
    if name == "lo" || type_num == 772 {
        return NetKind::Loopback;
    }
    if name.starts_with("tun")
        || name.starts_with("tap")
        || name.starts_with("wg")
        || name.starts_with("tailscale")
        || name.starts_with("zt")
        || dir.join("tun_flags").exists()
    {
        return NetKind::Vpn;
    }
    if dir.join("wireless").exists() || dir.join("phy80211").exists() {
        return NetKind::Wifi;
    }
    if dir.join("bridge").exists()
        || name.starts_with("br-")
        || name.starts_with("virbr")
        || name.starts_with("docker")
    {
        return NetKind::Bridge;
    }
    if dir.join("device").exists() && type_num == 1 {
        return NetKind::Ethernet;
    }
    if name.starts_with("veth")
        || name.starts_with("docker")
        || name.starts_with("virbr")
        || name.starts_with("dummy")
    {
        return NetKind::Virtual;
    }
    if dir.join("device").exists() {
        return match type_num {
            1 => NetKind::Ethernet,
            _ => NetKind::Other,
        };
    }
    NetKind::Virtual
}

/// Parses `/proc/net/wireless` into `(link_quality, signal_dbm, noise_dbm)`.
fn parse_wireless(content: &str) -> HashMap<String, (f32, f32, Option<f32>)> {
    let mut map = HashMap::new();
    for line in content.lines() {
        if line.contains('|') || line.trim().is_empty() {
            continue;
        }
        let Some((iface, data)) = line.split_once(':') else {
            continue;
        };
        let name = iface.trim();
        if name.is_empty() {
            continue;
        }
        let fields: Vec<&str> = data.split_whitespace().collect();
        if fields.len() < 4 {
            continue;
        }
        let parse = |value: &str| value.trim_end_matches('.').parse::<f32>().ok();
        let (Some(link), Some(level)) = (parse(fields[1]), parse(fields[2])) else {
            continue;
        };
        let noise = parse(fields[3]).filter(|value| *value > -200.0);
        map.insert(name.to_string(), (link, level, noise));
    }
    map
}

fn read_wireless() -> HashMap<String, (f32, f32, Option<f32>)> {
    fs::read_to_string("/proc/net/wireless")
        .map(|content| parse_wireless(&content))
        .unwrap_or_default()
}

fn read_net_addresses() -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    unsafe {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return map;
        }
        let mut current = head;
        while !current.is_null() {
            let ifa = &*current;
            if !ifa.ifa_name.is_null() && !ifa.ifa_addr.is_null() {
                let family = (*ifa.ifa_addr).sa_family as i32;
                let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                if family == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                    map.entry(name).or_default().push(ip.to_string());
                } else if family == libc::AF_INET6 {
                    let sin6 = &*(ifa.ifa_addr as *const libc::sockaddr_in6);
                    let ip = Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                    let text = ip.to_string();
                    if !text.starts_with("fe80:") {
                        map.entry(name).or_default().push(text);
                    }
                }
            }
            current = ifa.ifa_next;
        }
        libc::freeifaddrs(head);
    }
    for addresses in map.values_mut() {
        addresses.sort();
        addresses.dedup();
    }
    map
}

// ---------------------------------------------------------------------------
// Batteries
// ---------------------------------------------------------------------------

fn read_batteries() -> Vec<BatteryInfo> {
    let mut batteries = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return batteries;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if read_trimmed(dir.join("type")).as_deref() != Some("Battery") {
            continue;
        }
        let name = read_trimmed(dir.join("model_name"))
            .filter(|s| !s.is_empty())
            .or_else(|| read_trimmed(dir.join("name")))
            .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
        let status = read_trimmed(dir.join("status")).unwrap_or_default();
        let voltage_v = read_u64(dir.join("voltage_now")).map(|v| v as f64 / 1_000_000.0);
        let current_a = read_i64(dir.join("current_now")).map(|v| v as f64 / 1_000_000.0);

        let energy_now_wh = read_u64(dir.join("energy_now"))
            .map(|v| v as f64 / 1_000_000.0)
            .or_else(|| {
                let charge = read_u64(dir.join("charge_now"))? as f64 / 1_000_000.0;
                let voltage = voltage_v?;
                Some(charge * voltage)
            });
        let energy_full_wh = read_u64(dir.join("energy_full"))
            .map(|v| v as f64 / 1_000_000.0)
            .or_else(|| {
                let charge = read_u64(dir.join("charge_full"))? as f64 / 1_000_000.0;
                let voltage = voltage_v?;
                Some(charge * voltage)
            });
        let energy_design_wh = read_u64(dir.join("energy_full_design"))
            .map(|v| v as f64 / 1_000_000.0)
            .or_else(|| {
                let charge = read_u64(dir.join("charge_full_design"))? as f64 / 1_000_000.0;
                let voltage = voltage_v?;
                Some(charge * voltage)
            });

        let power_w = read_u64(dir.join("power_now"))
            .map(|v| v as f64 / 1_000_000.0)
            .or_else(|| {
                let current = current_a?.abs();
                let voltage = voltage_v?;
                Some(current * voltage)
            });
        let capacity = read_u64(dir.join("capacity"))
            .map(|v| v as f32)
            .or_else(|| {
                let now = energy_now_wh?;
                let full = energy_full_wh?;
                if full > 0.0 {
                    Some((now / full * 100.0) as f32)
                } else {
                    None
                }
            })
            .map(|v| v.clamp(0.0, 100.0));
        let health_percent = match (energy_full_wh, energy_design_wh) {
            (Some(full), Some(design)) if design > 0.0 => Some((full / design * 100.0) as f32),
            _ => None,
        };
        let temperature_c = read_i64(dir.join("temp"))
            .filter(|v| *v > 0)
            .map(|v| v as f32 / 10.0);
        let cycle_count = read_u64(dir.join("cycle_count")).map(|v| v as u32);
        let technology = read_trimmed(dir.join("technology"));
        let manufacturer = read_trimmed(dir.join("manufacturer"));
        let model_name = read_trimmed(dir.join("model_name"));
        let time_remaining_secs = match (status.as_str(), energy_now_wh, energy_full_wh, power_w) {
            ("Discharging", Some(now), _, Some(power)) if power > 0.05 && now > 0.0 => {
                Some((now / power * 3600.0) as u64)
            }
            ("Charging", Some(now), Some(full), Some(power)) if power > 0.05 && full > now => {
                Some(((full - now) / power * 3600.0) as u64)
            }
            _ => None,
        };

        batteries.push(BatteryInfo {
            name,
            status,
            capacity,
            health_percent,
            power_w: power_w.map(|value| value as f32),
            energy_now_wh,
            energy_full_wh,
            energy_design_wh,
            voltage_v,
            current_a,
            temperature_c,
            cycle_count,
            technology,
            manufacturer,
            model_name,
            time_remaining_secs,
        });
    }
    batteries.sort_by(|a, b| a.name.cmp(&b.name));
    batteries
}

// ---------------------------------------------------------------------------
// Small filesystem helpers
// ---------------------------------------------------------------------------

fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn read_u64(path: impl AsRef<Path>) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

fn read_i64(path: impl AsRef<Path>) -> Option<i64> {
    read_trimmed(path)?.parse().ok()
}

fn read_key_values(path: impl AsRef<Path>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(content) = fs::read_to_string(path) {
        for line in content.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

fn read_mounts() -> Vec<(String, String, String)> {
    let mut mounts = Vec::new();
    if let Ok(content) = fs::read_to_string("/proc/mounts") {
        for line in content.lines() {
            let mut parts = line.split_whitespace();
            let source = parts.next().unwrap_or("");
            let mount = parts.next().unwrap_or("");
            let fs = parts.next().unwrap_or("");
            if source.starts_with("/dev/") {
                mounts.push((source.to_string(), unescape_mount(mount), fs.to_string()));
            }
        }
    }
    mounts
}

fn unescape_mount(value: &str) -> String {
    value
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

pub fn format_speed_mbps(speed: Option<u64>) -> Option<String> {
    let mbps = speed?;
    if mbps >= 1000 {
        Some(format!("{:.1} Gb/s", mbps as f64 / 1000.0))
    } else {
        Some(format!("{mbps} Mb/s"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_topology_parsing() {
        let sample = "processor\t: 0\nphysical id\t: 0\ncore id\t\t: 0\n\n\
processor\t: 1\nphysical id\t: 0\ncore id\t\t: 1\n\n\
processor\t: 2\nphysical id\t: 0\ncore id\t\t: 0\n\n\
processor\t: 3\nphysical id\t: 0\ncore id\t\t: 1\n\n";
        assert_eq!(parse_cpu_topology(sample), (2, 1));
        let no_ids = "processor\t: 0\nprocessor\t: 1\nprocessor\t: 2\n";
        assert_eq!(parse_cpu_topology(no_ids), (3, 1));
    }

    #[test]
    fn memory_details_parse_extra_keys() {
        let text = "MemTotal: 100 kB\nBuffers: 10 kB\nShmem: 20 kB\nSlab: 30 kB\n\
SReclaimable: 25 kB\nSwapCached: 5 kB\nDirty: 7 kB\nWriteback: 2 kB\nAnonPages: 40 kB\n";
        let details = parse_memory_details(text);
        assert_eq!(details.buffers, 10 * 1024);
        assert_eq!(details.shared, 20 * 1024);
        assert_eq!(details.slab, 30 * 1024);
        assert_eq!(details.sreclaimable, 25 * 1024);
        assert_eq!(details.swap_cached, 5 * 1024);
        assert_eq!(details.dirty, 7 * 1024);
        assert_eq!(details.writeback, 2 * 1024);
        assert_eq!(details.anon_pages, 40 * 1024);
    }

    #[test]
    fn dpm_freq_parsing() {
        let path = std::env::temp_dir().join(format!("tuxlens-dpm-{}.txt", std::process::id()));
        fs::write(&path, "0: 1000Mhz \n1: 2800Mhz *\n2: 2800Mhz *\n").unwrap();
        assert_eq!(read_dpm_freq_mhz(&path), Some(2800));
        fs::write(&path, "0: 500Mhz\n1: 600Mhz\n").unwrap();
        assert_eq!(read_dpm_freq_mhz(&path), Some(600));
        fs::remove_file(&path).ok();
    }

    #[test]
    fn cache_size_parsing() {
        assert_eq!(parse_cache_size_kb("32K"), Some(32));
        assert_eq!(parse_cache_size_kb("1M"), Some(1024));
        assert_eq!(parse_cache_size_kb("16M"), Some(16 * 1024));
        assert_eq!(parse_cache_size_kb("64"), Some(64));
        assert_eq!(parse_cache_size_kb("nope"), None);
    }

    #[test]
    fn loadavg_threads_parsing() {
        assert_eq!(
            parse_loadavg_threads("0.12 0.34 0.56 4/1234 9999\n"),
            Some(1234)
        );
        assert_eq!(parse_loadavg_threads("no numbers"), None);
    }

    #[test]
    fn wireless_table_parsing() {
        let sample = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n\
 face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n\
 wlan0: 0000   70.  -42.  -256        0      0      0      0      0        0\n\
  wlp2s0: 0000   55.  -60.  -95        0      0      0      0      0        0\n";
        let map = parse_wireless(sample);
        assert_eq!(map.get("wlan0"), Some(&(70.0, -42.0, None)));
        assert_eq!(map.get("wlp2s0"), Some(&(55.0, -60.0, Some(-95.0))));
    }

    #[test]
    fn net_kind_classification() {
        let tmp = std::env::temp_dir().join(format!("tuxlens-net-{}", std::process::id()));
        let dir = tmp.join("wlan0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("wireless"), "").unwrap();
        assert_eq!(classify_net(&dir, "wlan0", 1), NetKind::Wifi);
        assert_eq!(classify_net(&dir, "wg0", 65534), NetKind::Vpn);
        assert_eq!(classify_net(&dir, "lo", 772), NetKind::Loopback);
        fs::remove_dir_all(&tmp).ok();
    }
}
