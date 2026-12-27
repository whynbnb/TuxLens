//! Linux system + process collector.  Everything here reads plain `/proc` and
//! `/sys` style interfaces; there are no external commands and no root helper.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::devices::DeviceSampler;
use crate::model::{ProcessInfo, ProcessKind, SystemSnapshot, ThreadInfo};

#[derive(Clone, Debug, Default)]
struct CpuTimes {
    total: u64,
    idle: u64,
    user: u64,
    system: u64,
}

#[derive(Clone, Debug)]
struct ProcPrev {
    ticks: u64,
    starttime: u64,
    read_bytes: Option<u64>,
    write_bytes: Option<u64>,
}

struct StaticInfo {
    hostname: String,
    distro: String,
    kernel: String,
    cpu_model: String,
    hz: f64,
    page_size: u64,
    users: HashMap<u32, String>,
    boot_epoch_secs: f64,
}

/// Stateful sampler: keeps previous counters so it can compute rates.
pub struct Collector {
    info: StaticInfo,
    prev_time: Option<Instant>,
    prev_cpu: Option<CpuTimes>,
    prev_cores: Vec<CpuTimes>,
    prev_procs: HashMap<u32, ProcPrev>,
    prev_threads: HashMap<u32, (u64, u64)>,
    prev_detail_pid: Option<u32>,
    prev_net: Option<(u64, u64)>,
    prev_disk: Option<(u64, u64)>,
    devices: DeviceSampler,
}

impl Collector {
    pub fn new() -> Self {
        let info = StaticInfo {
            hostname: hostname(),
            distro: read_distro(),
            kernel: read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default(),
            cpu_model: read_cpu_model(),
            hz: unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as f64,
            page_size: unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64,
            users: read_users(),
            boot_epoch_secs: boot_epoch_secs(),
        };
        Self {
            info,
            prev_time: None,
            prev_cpu: None,
            prev_cores: Vec::new(),
            prev_procs: HashMap::new(),
            prev_threads: HashMap::new(),
            prev_detail_pid: None,
            prev_net: None,
            prev_disk: None,
            devices: DeviceSampler::new(),
        }
    }

    pub fn sample(&mut self, detail_pid: Option<u32>) -> SystemSnapshot {
        let now = Instant::now();
        let dt = self
            .prev_time
            .map(|t| now.duration_since(t).as_secs_f64())
            .unwrap_or(1.0)
            .clamp(0.05, 30.0);

        // ---- CPU ----------------------------------------------------------
        let (cpu_total, cores) = read_cpu_times();
        let (cpu_usage, cpu_user, cpu_system) = match &self.prev_cpu {
            Some(prev) => cpu_deltas(prev, &cpu_total),
            None => (0.0, 0.0, 0.0),
        };
        let core_usages: Vec<f32> = cores
            .iter()
            .enumerate()
            .map(|(i, core)| match self.prev_cores.get(i) {
                Some(prev) => cpu_deltas(prev, core).0,
                None => 0.0,
            })
            .collect();
        let ncpu = cores.len().max(1);
        let cpu_total_delta = self
            .prev_cpu
            .as_ref()
            .map(|p| cpu_total.total.saturating_sub(p.total))
            .unwrap_or(0);
        let cpu_total_for_procs = cpu_total.clone();
        self.prev_cpu = Some(cpu_total);
        self.prev_cores = cores;

        // ---- Memory / load / uptime --------------------------------------
        let (mem_total, mem_available, mem_free, cached, swap_total, swap_free) = read_meminfo();
        let mem_used = mem_total.saturating_sub(mem_available);
        let swap_used = swap_total.saturating_sub(swap_free);
        let (load1, load5, load15) = read_loadavg();
        let uptime_secs = read_uptime();

        // ---- Network / disk ----------------------------------------------
        let net_now = read_net_bytes();
        let (net_rx_bps, net_tx_bps) = match (self.prev_net, net_now) {
            (Some((prx, ptx)), Some((rx, tx))) => (
                rx.saturating_sub(prx) as f64 / dt,
                tx.saturating_sub(ptx) as f64 / dt,
            ),
            _ => (0.0, 0.0),
        };
        self.prev_net = net_now;

        let disk_now = read_disk_sectors();
        let (disk_read_bps, disk_write_bps) = match (self.prev_disk, disk_now) {
            (Some((pr, pw)), Some((r, w))) => (
                r.saturating_sub(pr) as f64 * 512.0 / dt,
                w.saturating_sub(pw) as f64 * 512.0 / dt,
            ),
            _ => (0.0, 0.0),
        };
        self.prev_disk = disk_now;

        // ---- Processes ----------------------------------------------------
        let mut processes = Vec::new();
        let mut next_prev: HashMap<u32, ProcPrev> = HashMap::new();
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.parse::<u32>().ok())
                else {
                    continue;
                };
                if let Some((process, prev)) = self.read_process(
                    pid,
                    &cpu_total_for_procs,
                    cpu_total_delta,
                    ncpu,
                    dt,
                    uptime_secs,
                    detail_pid == Some(pid),
                ) {
                    next_prev.insert(pid, prev);
                    processes.push(process);
                }
            }
        }
        processes.sort_by_key(|p| p.pid);
        self.prev_procs = next_prev;

        // Per-thread breakdown for the selected process only.  Switching the
        // selection clears the cached thread ticks so a recycled TID never
        // inherits an unrelated CPU delta.
        if self.prev_detail_pid != detail_pid {
            self.prev_threads.clear();
            self.prev_detail_pid = detail_pid;
        }
        if let Some(detail_pid) = detail_pid {
            if let Some(pos) = processes.iter().position(|p| p.pid == detail_pid) {
                let (threads, next_threads) =
                    collect_threads(detail_pid, cpu_total_delta, ncpu, &self.prev_threads);
                processes[pos].thread_list = threads;
                self.prev_threads = next_threads;
            } else {
                self.prev_threads.clear();
            }
        } else {
            self.prev_threads.clear();
        }
        self.prev_time = Some(now);
        let devices = self.devices.sample(dt);

        SystemSnapshot {
            hostname: self.info.hostname.clone(),
            distro: self.info.distro.clone(),
            kernel: self.info.kernel.clone(),
            cpu_model: self.info.cpu_model.clone(),
            cpu_usage,
            cpu_user,
            cpu_system,
            core_usages,
            cpu_count: ncpu,
            mem_total,
            mem_available,
            mem_used,
            mem_cached: cached,
            mem_free,
            swap_total,
            swap_used,
            load1,
            load5,
            load15,
            uptime_secs,
            net_rx_bps,
            net_tx_bps,
            disk_read_bps,
            disk_write_bps,
            devices,
            processes,
            sampled_at: now,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn read_process(
        &self,
        pid: u32,
        cpu_total: &CpuTimes,
        cpu_total_delta: u64,
        ncpu: usize,
        dt: f64,
        uptime_secs: u64,
        detail: bool,
    ) -> Option<(ProcessInfo, ProcPrev)> {
        let base = format!("/proc/{pid}");
        let stat = fs::read_to_string(format!("{base}/stat")).ok()?;
        let parsed = parse_stat(&stat)?;

        let uid = fs::metadata(&base).map(|m| m.uid()).unwrap_or(0);
        let user = self
            .info
            .users
            .get(&uid)
            .cloned()
            .unwrap_or_else(|| uid.to_string());

        let cmdline = read_cmdline(&format!("{base}/cmdline"));
        let exe = fs::read_link(format!("{base}/exe"))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let cgroup = read_cgroup(&format!("{base}/cgroup"));
        let io = read_io(&format!("{base}/io"));
        let (rss_bytes, shared_bytes, virtual_bytes) =
            read_memory(&base, &parsed, self.info.page_size);

        let kind = classify_process(
            pid,
            parsed.ppid,
            &exe,
            &cmdline,
            &cgroup,
            parsed.tty_nr,
            uid,
        );

        // CPU % relative to total CPU time delta.  100% == one full core.
        let prev = self.prev_procs.get(&pid);
        let ticks = parsed.utime.saturating_add(parsed.stime);
        let cpu_percent = match prev {
            Some(prev) if prev.starttime == parsed.starttime && cpu_total_delta > 0 => {
                let delta = ticks.saturating_sub(prev.ticks);
                (delta as f64 / cpu_total_delta as f64 * ncpu as f64 * 100.0) as f32
            }
            _ => 0.0,
        };
        let _ = cpu_total;

        let (read_bytes, write_bytes) = io.map(|(r, w)| (Some(r), Some(w))).unwrap_or((None, None));
        let disk_read_bps = match (prev, read_bytes) {
            (Some(prev), Some(now)) if prev.starttime == parsed.starttime => prev
                .read_bytes
                .map(|before| now.saturating_sub(before) as f64 / dt)
                .unwrap_or(0.0),
            _ => 0.0,
        };
        let disk_write_bps = match (prev, write_bytes) {
            (Some(prev), Some(now)) if prev.starttime == parsed.starttime => prev
                .write_bytes
                .map(|before| now.saturating_sub(before) as f64 / dt)
                .unwrap_or(0.0),
            _ => 0.0,
        };

        let start_secs_after_boot = parsed.starttime as f64 / self.info.hz;
        let start_time = (self.info.boot_epoch_secs + start_secs_after_boot).max(0.0) as u64;

        let (pss_bytes, swap_bytes, open_fds) = if detail {
            let (pss, swap) = read_smaps_rollup(&format!("{base}/smaps_rollup"));
            let fds = fs::read_dir(format!("{base}/fd"))
                .ok()
                .map(|dir| dir.count() as u32);
            (pss, swap, fds)
        } else {
            (None, None, None)
        };
        let _ = uptime_secs;

        let process = ProcessInfo {
            pid,
            ppid: parsed.ppid,
            name: parsed.comm,
            exe,
            cmdline,
            user,
            uid,
            kind,
            state: parsed.state,
            threads: parsed.threads,
            nice: parsed.nice,
            has_tty: parsed.tty_nr != 0,
            cgroup,
            start_time,
            cpu_percent,
            rss_bytes,
            virtual_bytes,
            shared_bytes,
            private_bytes: rss_bytes.saturating_sub(shared_bytes),
            disk_read_bps,
            disk_write_bps,
            priority: parsed.priority,
            cpu_user_secs: parsed.utime as f64 / self.info.hz,
            cpu_system_secs: parsed.stime as f64 / self.info.hz,
            pss_bytes,
            swap_bytes,
            open_fds,
            thread_list: Vec::new(),
        };
        let prev = ProcPrev {
            ticks,
            starttime: parsed.starttime,
            read_bytes,
            write_bytes,
        };
        Some((process, prev))
    }
}

/// Reads `/proc/PID/task/*/stat` for the selected process and computes each
/// thread's CPU share.  Returns the sorted thread list and the tick snapshot
/// to compare against on the next sample.
fn collect_threads(
    pid: u32,
    cpu_total_delta: u64,
    ncpu: usize,
    prev: &HashMap<u32, (u64, u64)>,
) -> (Vec<ThreadInfo>, HashMap<u32, (u64, u64)>) {
    let mut threads = Vec::new();
    let mut next = HashMap::new();
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) {
        for entry in entries.flatten() {
            let Some(tid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/task/{tid}/stat")) else {
                continue;
            };
            let Some(parsed) = parse_stat(&stat) else {
                continue;
            };
            let ticks = parsed.utime.saturating_add(parsed.stime);
            let cpu_percent = match prev.get(&tid) {
                Some(&(prev_ticks, prev_start))
                    if prev_start == parsed.starttime && cpu_total_delta > 0 =>
                {
                    (ticks.saturating_sub(prev_ticks) as f64 / cpu_total_delta as f64
                        * ncpu as f64
                        * 100.0) as f32
                }
                _ => 0.0,
            };
            next.insert(tid, (ticks, parsed.starttime));
            threads.push(ThreadInfo {
                tid,
                name: parsed.comm,
                state: parsed.state,
                cpu_percent,
                nice: parsed.nice,
                priority: parsed.priority,
            });
        }
    }
    threads.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then_with(|| a.tid.cmp(&b.tid))
    });
    (threads, next)
}

// ---------------------------------------------------------------------------
// Parsers
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct StatFields {
    comm: String,
    state: char,
    ppid: u32,
    tty_nr: i64,
    utime: u64,
    stime: u64,
    priority: i32,
    nice: i32,
    threads: u32,
    starttime: u64,
    vsize: u64,
    rss_pages: u64,
}

fn parse_stat(stat: &str) -> Option<StatFields> {
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = stat[open + 1..close].to_string();
    let rest: Vec<&str> = stat[close + 1..].split_whitespace().collect();
    // rest[0] is field 3 (state), rest[1] is field 4 (ppid), ...
    if rest.len() < 22 {
        return None;
    }
    let field = |index_from_state: usize| -> Option<&str> { rest.get(index_from_state).copied() };
    Some(StatFields {
        comm,
        state: field(0)?.chars().next()?,
        ppid: field(1)?.parse().ok()?,
        tty_nr: field(4)?.parse().ok()?,
        utime: field(11)?.parse().ok()?,
        stime: field(12)?.parse().ok()?,
        priority: field(15)?.parse().ok()?,
        nice: field(16)?.parse().ok()?,
        threads: field(17)?.parse().ok()?,
        starttime: field(19)?.parse().ok()?,
        vsize: field(20)?.parse().ok()?,
        rss_pages: field(21)?.parse().ok()?,
    })
}

fn read_cpu_times() -> (CpuTimes, Vec<CpuTimes>) {
    let mut total = CpuTimes::default();
    let mut cores = Vec::new();
    if let Ok(content) = fs::read_to_string("/proc/stat") {
        for line in content.lines() {
            if !line.starts_with("cpu") {
                continue;
            }
            let mut parts = line.split_whitespace();
            let label = parts.next().unwrap_or("");
            let values: Vec<u64> = parts.filter_map(|v| v.parse::<u64>().ok()).collect();
            if values.len() < 4 {
                continue;
            }
            let user = values[0];
            let nice = values[1];
            let system = values[2];
            let idle = values[3];
            let iowait = values.get(4).copied().unwrap_or(0);
            let irq = values.get(5).copied().unwrap_or(0);
            let softirq = values.get(6).copied().unwrap_or(0);
            let steal = values.get(7).copied().unwrap_or(0);
            let active_total: u64 = values.iter().take(8).sum();
            let cpu = CpuTimes {
                total: active_total,
                idle: idle + iowait,
                user: user + nice,
                system: system + irq + softirq + steal,
            };
            if label == "cpu" {
                total = cpu;
            } else {
                cores.push(cpu);
            }
        }
    }
    (total, cores)
}

fn cpu_deltas(prev: &CpuTimes, now: &CpuTimes) -> (f32, f32, f32) {
    let total = now.total.saturating_sub(prev.total);
    if total == 0 {
        return (0.0, 0.0, 0.0);
    }
    let idle = now.idle.saturating_sub(prev.idle);
    let user = now.user.saturating_sub(prev.user);
    let system = now.system.saturating_sub(prev.system);
    let usage = (total.saturating_sub(idle)) as f64 / total as f64 * 100.0;
    let user_pct = user as f64 / total as f64 * 100.0;
    let sys_pct = system as f64 / total as f64 * 100.0;
    (
        usage.clamp(0.0, 100.0) as f32,
        user_pct.clamp(0.0, 100.0) as f32,
        sys_pct.clamp(0.0, 100.0) as f32,
    )
}

/// Returns (MemTotal, MemAvailable, MemFree, cached, SwapTotal, SwapFree) in bytes.
fn read_meminfo() -> (u64, u64, u64, u64, u64, u64) {
    match fs::read_to_string("/proc/meminfo") {
        Ok(content) => parse_meminfo(&content),
        Err(_) => (0, 0, 0, 0, 0, 0),
    }
}

fn parse_meminfo(content: &str) -> (u64, u64, u64, u64, u64, u64) {
    let mut total = 0u64;
    let mut available = 0u64;
    let mut free = 0u64;
    let mut buffers = 0u64;
    let mut cached_raw = 0u64;
    let mut sreclaimable = 0u64;
    let mut shmem = 0u64;
    let mut swap_total = 0u64;
    let mut swap_free = 0u64;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next().unwrap_or("");
        let kb: u64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let bytes = kb * 1024;
        match key {
            "MemTotal:" => total = bytes,
            "MemAvailable:" => available = bytes,
            "MemFree:" => free = bytes,
            "Buffers:" => buffers = bytes,
            "Cached:" => cached_raw = bytes,
            "SReclaimable:" => sreclaimable = bytes,
            "Shmem:" => shmem = bytes,
            "SwapTotal:" => swap_total = bytes,
            "SwapFree:" => swap_free = bytes,
            _ => {}
        }
    }
    if available == 0 {
        available = free.saturating_add(buffers).saturating_add(cached_raw);
    }
    let cached = buffers
        .saturating_add(cached_raw)
        .saturating_add(sreclaimable)
        .saturating_sub(shmem)
        .min(total);
    (
        total,
        available.min(total),
        free,
        cached,
        swap_total,
        swap_free,
    )
}

fn read_loadavg() -> (f32, f32, f32) {
    read_trimmed("/proc/loadavg")
        .map(|s| {
            let v: Vec<f32> = s
                .split_whitespace()
                .take(3)
                .filter_map(|x| x.parse().ok())
                .collect();
            (
                v.first().copied().unwrap_or(0.0),
                v.get(1).copied().unwrap_or(0.0),
                v.get(2).copied().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0))
}

fn read_uptime() -> u64 {
    read_trimmed("/proc/uptime")
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .map(|v| v as u64)
        .unwrap_or(0)
}

fn boot_epoch_secs() -> f64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    let up = read_trimmed("/proc/uptime")
        .and_then(|s| {
            s.split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    (now - up).max(0.0)
}

fn read_net_bytes() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/net/dev").ok()?;
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    for line in content.lines().skip(2) {
        let Some((iface, data)) = line.split_once(':') else {
            continue;
        };
        if iface.trim() == "lo" {
            continue;
        }
        let fields: Vec<&str> = data.split_whitespace().collect();
        if fields.len() >= 9 {
            rx_total += fields[0].parse::<u64>().unwrap_or(0);
            tx_total += fields[8].parse::<u64>().unwrap_or(0);
        }
    }
    Some((rx_total, tx_total))
}

/// Sum sectors read/written across physical whole disks (no partitions, no
/// device-mapper / loop devices, so I/O is not double counted).
fn read_disk_sectors() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/diskstats").ok()?;
    let mut read_total = 0u64;
    let mut write_total = 0u64;
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 14 {
            continue;
        }
        let name = fields[2];
        if !is_physical_disk(name) {
            continue;
        }
        let sectors_read: u64 = fields[5].parse().unwrap_or(0);
        let sectors_written: u64 = fields[9].parse().unwrap_or(0);
        read_total += sectors_read;
        write_total += sectors_written;
    }
    Some((read_total, write_total))
}

fn is_physical_disk(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() >= 3
        && (name.starts_with("sd") || name.starts_with("vd") || name.starts_with("hd"))
        && bytes[2..].iter().all(|b| b.is_ascii_lowercase())
    {
        return true;
    }
    if name.starts_with("xvd") && bytes[3..].iter().all(|b| b.is_ascii_lowercase()) {
        return true;
    }
    if let Some(rest) = name.strip_prefix("nvme") {
        // nvme0n1 (not nvme0n1p1)
        return rest
            .split_once('n')
            .map(|(ctrl, ns)| {
                ctrl.chars().all(|c| c.is_ascii_digit())
                    && !ns.is_empty()
                    && ns.chars().all(|c| c.is_ascii_digit())
            })
            .unwrap_or(false);
    }
    if let Some(rest) = name.strip_prefix("mmcblk") {
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn read_cmdline(path: &str) -> String {
    match fs::read(path) {
        Ok(bytes) => {
            let trimmed: &[u8] = if bytes.last() == Some(&0) {
                &bytes[..bytes.len() - 1]
            } else {
                &bytes
            };
            trimmed
                .split(|b| *b == 0)
                .map(|part| String::from_utf8_lossy(part))
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string()
        }
        Err(_) => String::new(),
    }
}

fn read_cgroup(path: &str) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return String::new();
    };
    let mut fallback = String::new();
    for line in content.lines() {
        let mut parts = line.splitn(3, ':');
        let _hierarchy = parts.next();
        let controllers = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");
        if controllers.is_empty() {
            return path.trim().to_string();
        }
        if fallback.is_empty() {
            fallback = path.trim().to_string();
        }
    }
    fallback
}

fn read_io(path: &str) -> Option<(u64, u64)> {
    let content = fs::read_to_string(path).ok()?;
    let mut read_bytes = None;
    let mut write_bytes = None;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next()?;
        let value: u64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match key {
            "read_bytes:" => read_bytes = Some(value),
            "write_bytes:" => write_bytes = Some(value),
            _ => {}
        }
    }
    Some((read_bytes?, write_bytes?))
}

fn read_memory(base: &str, parsed: &StatFields, page_size: u64) -> (u64, u64, u64) {
    let mut virtual_bytes = parsed.vsize;
    let mut rss_bytes = parsed.rss_pages.saturating_mul(page_size);
    let mut shared_bytes = 0u64;
    if let Ok(statm) = fs::read_to_string(format!("{base}/statm")) {
        let values: Vec<u64> = statm
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if values.len() >= 3 {
            virtual_bytes = values[0].saturating_mul(page_size);
            rss_bytes = values[1].saturating_mul(page_size);
            shared_bytes = values[2].saturating_mul(page_size).min(rss_bytes);
        }
    }
    (rss_bytes, shared_bytes, virtual_bytes)
}

fn read_smaps_rollup(path: &str) -> (Option<u64>, Option<u64>) {
    let Ok(content) = fs::read_to_string(path) else {
        return (None, None);
    };
    let mut pss = None;
    let mut swap = None;
    for line in content.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let kb: u64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        match key {
            "Pss:" => pss = Some(kb * 1024),
            "SwapPss:" => swap = Some(kb * 1024),
            _ => {}
        }
    }
    (pss, swap)
}

fn classify_process(
    pid: u32,
    ppid: u32,
    exe: &str,
    cmdline: &str,
    cgroup: &str,
    tty_nr: i64,
    uid: u32,
) -> ProcessKind {
    let cg = cgroup.to_ascii_lowercase();
    let in_user_slice = cg.contains("user.slice") || cg.contains("user@");
    let no_cmdline = cmdline.is_empty();

    // Kernel threads are created by kthreadd (PID 2) and have no user-space
    // executable.  A few early boot tasks have ppid 0.
    if pid == 2
        || (no_cmdline
            && exe.is_empty()
            && (ppid == 2 || (cg == "/" || cg.is_empty()) || (ppid == 0 && pid != 1)))
    {
        return ProcessKind::Kernel;
    }

    // System services run in system.slice / init.scope, outside user slices.
    if !in_user_slice
        && (cg.starts_with("/init.scope")
            || cg.contains("/system.slice")
            || cg == "init.scope"
            || cg.contains("system.slice"))
    {
        return ProcessKind::System;
    }

    // Desktop session / application scopes.  Terminal-attached processes that
    // merely inherit an app scope (kitty-123.scope) are command line tools.
    let desktop_scope = cg.contains("/app.slice")
        || cg.contains("/session.slice")
        || cg.contains("app-flatpak")
        || cg.contains("flatpak")
        || cg.contains("snap.")
        || cg.contains("app-");
    if desktop_scope {
        if tty_nr != 0 {
            return ProcessKind::Other;
        }
        return ProcessKind::Desktop;
    }

    // Background daemons in the user's systemd instance.
    if in_user_slice {
        return ProcessKind::Service;
    }

    // Fallbacks when cgroup information is missing (containers, old systems).
    if exe.starts_with("/app/") || exe.starts_with("/opt/") || exe.starts_with("/snap/") {
        return if tty_nr != 0 {
            ProcessKind::Other
        } else {
            ProcessKind::Desktop
        };
    }
    if uid == 0
        || exe.starts_with("/usr/lib/systemd/")
        || exe.starts_with("/usr/libexec/")
        || exe.starts_with("/usr/sbin/")
        || exe.starts_with("/sbin/")
    {
        return ProcessKind::System;
    }
    ProcessKind::Other
}

// ---------------------------------------------------------------------------
// Static host info
// ---------------------------------------------------------------------------

fn read_trimmed(path: &str) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn hostname() -> String {
    let mut buf = [0u8; 256];
    let ok = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } == 0;
    if ok {
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        let name = String::from_utf8_lossy(&buf[..end]).trim().to_string();
        if !name.is_empty() {
            return name;
        }
    }
    read_trimmed("/etc/hostname").unwrap_or_else(|| "linux".into())
}

fn read_distro() -> String {
    let Ok(content) = fs::read_to_string("/etc/os-release") else {
        return "Linux".into();
    };
    for line in content.lines() {
        if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            return value.trim_matches('"').to_string();
        }
    }
    for line in content.lines() {
        if let Some(value) = line.strip_prefix("NAME=") {
            return value.trim_matches('"').to_string();
        }
    }
    "Linux".into()
}

fn read_cpu_model() -> String {
    if let Ok(content) = fs::read_to_string("/proc/cpuinfo") {
        for line in content.lines() {
            if let Some((key, value)) = line.split_once(':') {
                if key.trim() == "model name" || key.trim() == "Model" || key.trim() == "Hardware" {
                    let value = value.trim();
                    if !value.is_empty() {
                        return value.to_string();
                    }
                }
            }
        }
    }
    "Unknown CPU".into()
}

fn read_users() -> HashMap<u32, String> {
    let mut users = HashMap::new();
    if let Ok(content) = fs::read_to_string("/etc/passwd") {
        for line in content.lines() {
            let fields: Vec<&str> = line.split(':').collect();
            if fields.len() >= 3 {
                if let Ok(uid) = fields[2].parse::<u32>() {
                    users.entry(uid).or_insert_with(|| fields[0].to_string());
                }
            }
        }
    }
    users
}

/// Short summary line used in the sidebar footer.
pub fn host_summary(snapshot: &SystemSnapshot) -> String {
    let distro = snapshot.distro.trim();
    if distro.is_empty() {
        format!("{} · Linux {}", snapshot.hostname, snapshot.kernel)
    } else {
        format!("{} · {}", snapshot.hostname, distro)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_with_spaces_and_parens() {
        let line = "1234 (Web Content (x)) S 1 1234 1234 0 -1 4194304 100 0 0 0 10 25 0 0 20 0 12 0 500 123456789 2048 18446744073709551615 0 0 0";
        let parsed = parse_stat(line).unwrap();
        assert_eq!(parsed.comm, "Web Content (x)");
        assert_eq!(parsed.state, 'S');
        assert_eq!(parsed.ppid, 1);
        assert_eq!(parsed.utime, 10);
        assert_eq!(parsed.stime, 25);
        assert_eq!(parsed.priority, 20);
        assert_eq!(parsed.nice, 0);
        assert_eq!(parsed.threads, 12);
        assert_eq!(parsed.starttime, 500);
        assert_eq!(parsed.vsize, 123456789);
        assert_eq!(parsed.rss_pages, 2048);
        assert_eq!(parsed.tty_nr, 0);
    }

    #[test]
    fn cpu_delta_math() {
        let prev = CpuTimes {
            total: 1000,
            idle: 800,
            user: 100,
            system: 100,
        };
        let now = CpuTimes {
            total: 1200,
            idle: 900,
            user: 150,
            system: 150,
        };
        let (usage, user, system) = cpu_deltas(&prev, &now);
        assert!((usage - 50.0).abs() < 0.01);
        assert!((user - 25.0).abs() < 0.01);
        assert!((system - 25.0).abs() < 0.01);
    }

    #[test]
    fn disk_filter() {
        assert!(is_physical_disk("sda"));
        assert!(is_physical_disk("nvme0n1"));
        assert!(is_physical_disk("vda"));
        assert!(is_physical_disk("mmcblk0"));
        assert!(!is_physical_disk("sda1"));
        assert!(!is_physical_disk("nvme0n1p1"));
        assert!(!is_physical_disk("loop0"));
        assert!(!is_physical_disk("dm-0"));
        assert!(!is_physical_disk("zram0"));
    }

    #[test]
    fn classification_examples() {
        assert_eq!(
            classify_process(2, 0, "", "", "/", 0, 0),
            ProcessKind::Kernel
        );
        assert_eq!(
            classify_process(50, 2, "", "", "/", 0, 0),
            ProcessKind::Kernel
        );
        assert_eq!(
            classify_process(
                1,
                0,
                "/usr/lib/systemd/systemd",
                "systemd",
                "/init.scope",
                0,
                0
            ),
            ProcessKind::System
        );
        assert_eq!(
            classify_process(
                300,
                1,
                "/usr/bin/dockerd",
                "dockerd",
                "/system.slice/docker.service",
                0,
                0
            ),
            ProcessKind::System
        );
        assert_eq!(
            classify_process(
                100,
                1,
                "/usr/lib/firefox/firefox",
                "firefox",
                "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox.scope",
                0,
                1000
            ),
            ProcessKind::Desktop
        );
        assert_eq!(
            classify_process(
                200,
                100,
                "/usr/bin/bash",
                "bash",
                "/user.slice/user-1000.slice/user@1000.service/app.slice/kitty-1.scope",
                34816,
                1000
            ),
            ProcessKind::Other
        );
        assert_eq!(
            classify_process(
                400,
                1,
                "/usr/bin/pipewire",
                "pipewire",
                "/user.slice/user-1000.slice/user@1000.service/init.scope",
                0,
                1000
            ),
            ProcessKind::Service
        );
    }

    #[test]
    fn meminfo_parse_and_cache_math() {
        let text = "MemTotal:       16384000 kB\nMemFree:         1000000 kB\nMemAvailable:    8000000 kB\nBuffers:          200000 kB\nCached:          4000000 kB\nSReclaimable:     300000 kB\nShmem:            100000 kB\nSwapTotal:       2000000 kB\nSwapFree:        1500000 kB\n";
        let (total, available, free, cached, swap_total, swap_free) = parse_meminfo(text);
        assert_eq!(total, 16_384_000 * 1024);
        assert_eq!(available, 8_000_000 * 1024);
        assert_eq!(free, 1_000_000 * 1024);
        // buffers + cached + sreclaimable - shmem
        assert_eq!(cached, (200_000 + 4_000_000 + 300_000 - 100_000) * 1024);
        assert_eq!(swap_total, 2_000_000 * 1024);
        assert_eq!(swap_free, 1_500_000 * 1024);

        // Missing MemAvailable falls back to MemFree + Buffers + Cached.
        let old_kernel = "MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 150 kB\n";
        let (_, available, _, _, _, _) = parse_meminfo(old_kernel);
        assert_eq!(available, 300 * 1024);
    }
}
