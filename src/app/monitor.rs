//! Apps view, hardware pages (processor, memory, GPU, NPU, storage, network,
//! battery) and the per-app detail panel, styled to match TuxLens.

use crate::devices;
use crate::process_ctl::{self, SignalAction};

use super::*;

const APP_COL_PROC: f32 = 86.0;
const APP_COL_CPU: f32 = 92.0;
const APP_COL_MEM: f32 = 108.0;
const APP_COL_DISK: f32 = 176.0;

pub(super) fn device_color(page: DevicePage) -> Hsla {
    match page {
        DevicePage::Cpu => theme::cpu(),
        DevicePage::Memory => theme::mem(),
        DevicePage::Gpu => theme::rose(),
        DevicePage::Npu => theme::violet(),
        DevicePage::Storage => theme::sky(),
        DevicePage::Network => theme::net_rx(),
        DevicePage::Battery => theme::lime(),
        DevicePage::Cooling => theme::amber(),
    }
}

pub(super) fn format_cpu_time(secs: f64) -> String {
    let total = secs.max(0.0);
    let hours = (total / 3600.0).floor() as u64;
    let minutes = ((total % 3600.0) / 60.0).floor() as u64;
    let seconds = (total % 60.0).floor() as u64;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else if minutes > 0 {
        format!("{minutes}m {seconds:02}s")
    } else {
        format!("{seconds}s")
    }
}

fn app_color(key: &str) -> Hsla {
    let mut hash = 0u32;
    for byte in key.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
    }
    let palette = [
        theme::accent(),
        theme::blue(),
        theme::violet(),
        theme::amber(),
        theme::lime(),
        theme::rose(),
        theme::sky(),
    ];
    palette[hash as usize % palette.len()]
}

fn ratio_bar(ratio: f32, color: Hsla, height: f32) -> gpui::Div {
    let ratio = ratio.clamp(0.0, 1.0);
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(theme::surface_hi())
        .overflow_hidden()
        .flex()
        .child(div().h_full().w(gpui::relative(ratio)).bg(color))
}

fn panel_card() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(16.))
        .rounded(px(14.))
        .bg(theme::panel())
        .border_1()
        .border_color(theme::border_soft())
}

fn compact_card() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(px(12.))
        .bg(theme::panel())
        .border_1()
        .border_color(theme::border_soft())
}

fn card_heading(
    icon_name: &str,
    color: Hsla,
    title: String,
    subtitle: Option<String>,
) -> gpui::Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(icon_tile(icon_name, color, 28., 15.))
        .child(
            div().flex().flex_col().min_w(px(0.)).child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(title),
            ),
        );
    if let Some(subtitle) = subtitle.filter(|s| !s.is_empty()) {
        row = row.child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(10.5))
                .text_color(theme::text_muted())
                .child(subtitle),
        );
    }
    row
}

fn stat_tile(label: String, value: String, sub: String, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .flex_1()
        .min_w(px(0.))
        .p(px(11.))
        .rounded(px(10.))
        .bg(theme::surface().opacity(0.68))
        .border_1()
        .border_color(theme::border_soft())
        .child(
            div()
                .text_size(px(10.))
                .text_color(theme::text_muted())
                .truncate()
                .child(label),
        )
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .truncate()
                .child(value),
        )
        .when(!sub.is_empty(), |el| {
            el.child(
                div()
                    .text_size(px(9.5))
                    .text_color(theme::text_faint())
                    .truncate()
                    .child(sub),
            )
        })
}

fn kv_row(label: &str, value: String, mono: bool) -> gpui::Div {
    let mut value_div = div()
        .flex_1()
        .min_w(px(0.))
        .text_size(px(11.5))
        .text_color(theme::text_dim())
        .child(value);
    if mono {
        value_div = value_div.font_family(theme::FONT_MONO).text_size(px(11.));
    }
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .py(px(2.))
        .child(
            div()
                .w(px(136.))
                .flex_shrink_0()
                .text_size(px(11.))
                .text_color(theme::text_muted())
                .child(label.to_string()),
        )
        .child(value_div)
}

fn empty_state(icon_name: &str, color: Hsla, title: &str, desc: &str) -> gpui::Div {
    panel_card()
        .items_center()
        .gap(px(10.))
        .py(px(44.))
        .child(icon_tile(icon_name, color, 52., 24.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_dim())
                .child(title.to_string()),
        )
        .child(
            div()
                .max_w(px(460.))
                .text_center()
                .text_size(px(11.5))
                .line_height(px(18.))
                .text_color(theme::text_muted())
                .child(desc.to_string()),
        )
}

fn battery_status_label(status: &str) -> String {
    match status.to_ascii_lowercase().as_str() {
        "charging" => i18n::tr("充电中", "Charging").into(),
        "discharging" => i18n::tr("放电中", "Discharging").into(),
        "full" => i18n::tr("已充满", "Full").into(),
        "not charging" => i18n::tr("未充电", "Not charging").into(),
        "empty" => i18n::tr("电量耗尽", "Empty").into(),
        "unknown" => i18n::tr("未知", "Unknown").into(),
        _ => status.to_string(),
    }
}

fn battery_tech_label(tech: &str) -> String {
    if !i18n::is_zh() {
        return tech.to_string();
    }
    match tech.to_ascii_lowercase().as_str() {
        "lithium-ion" | "li-ion" => "锂离子".into(),
        "lithium-polymer" | "li-poly" => "锂聚合物".into(),
        "lithium iron phosphate" => "磷酸铁锂".into(),
        "nickel-metal hydride" | "nimh" => "镍氢".into(),
        "nickel-cadmium" | "nicd" => "镍镉".into(),
        "lead-acid" => "铅酸".into(),
        "nickel-zinc" => "镍锌".into(),
        other => other.to_string(),
    }
}

fn format_opt_f32(value: Option<f32>, suffix: &str) -> String {
    value
        .map(|v| format!("{v:.1}{suffix}"))
        .unwrap_or_else(|| "—".into())
}

fn format_opt_watts(value: Option<f32>) -> String {
    value
        .map(|v| {
            if v >= 10.0 {
                format!("{v:.1} W")
            } else {
                format!("{v:.2} W")
            }
        })
        .unwrap_or_else(|| "—".into())
}

fn format_cache_kb(kb: u64) -> String {
    if kb >= 1024 * 1024 {
        format!("{:.1} GB", kb as f64 / 1_048_576.0)
    } else if kb >= 1024 {
        let mb = kb as f64 / 1024.0;
        if (mb - mb.round()).abs() < 0.05 {
            format!("{:.0} MB", mb)
        } else {
            format!("{:.1} MB", mb)
        }
    } else {
        format!("{kb} KB")
    }
}

fn cache_label(cache: &CacheInfo) -> String {
    let suffix = match cache.kind.as_str() {
        "Data" => "d",
        "Instruction" => "i",
        _ => "",
    };
    format!("L{}{}", cache.level, suffix)
}

fn service_enabled_label(state: &str) -> String {
    match state {
        "enabled" => i18n::tr("已启用", "Enabled").into(),
        "disabled" => i18n::tr("已禁用", "Disabled").into(),
        "static" => i18n::tr("静态", "Static").into(),
        "masked" => i18n::tr("已屏蔽", "Masked").into(),
        "indirect" => i18n::tr("间接", "Indirect").into(),
        "generated" => i18n::tr("自动生成", "Generated").into(),
        "transient" => i18n::tr("临时", "Transient").into(),
        "bad" => i18n::tr("损坏", "Bad").into(),
        "enabled-runtime" => i18n::tr("运行时启用", "Enabled (runtime)").into(),
        "disabled-runtime" => i18n::tr("运行时禁用", "Disabled (runtime)").into(),
        "-" | "—" | "" => "—".into(),
        other => other.to_string(),
    }
}

fn format_opt_mhz(value: Option<u64>) -> String {
    value
        .map(|v| {
            if v >= 1000 {
                format!("{:.2} GHz", v as f32 / 1000.0)
            } else {
                format!("{v} MHz")
            }
        })
        .unwrap_or_else(|| "—".into())
}

impl TuxLensApp {
    // -----------------------------------------------------------------------
    // Sidebar / header metadata
    // -----------------------------------------------------------------------

    pub(super) fn device_sidebar_meta(&self, page: DevicePage) -> Option<String> {
        let snap = &self.snapshot;
        match page {
            DevicePage::Cpu => Some(format!("{:.0}%", snap.cpu_usage)),
            DevicePage::Memory => Some(format!("{:.0}%", snap.mem_used_percent())),
            DevicePage::Gpu => snap
                .devices
                .gpus
                .first()
                .and_then(|gpu| gpu.busy_percent.map(|v| format!("{v:.0}%"))),
            DevicePage::Npu => None,
            DevicePage::Storage => Some(format_rate_compact(
                snap.disk_read_bps + snap.disk_write_bps,
            )),
            DevicePage::Network => Some(format_rate_compact(snap.net_rx_bps + snap.net_tx_bps)),
            DevicePage::Battery => snap
                .devices
                .batteries
                .first()
                .and_then(|battery| battery.capacity.map(|c| format!("{c:.0}%"))),
            DevicePage::Cooling => snap
                .devices
                .cpu
                .fans
                .iter()
                .map(|fan| fan.rpm)
                .max()
                .map(|rpm| format!("{rpm} RPM"))
                .or_else(|| {
                    snap.devices
                        .cpu
                        .temperatures
                        .iter()
                        .map(|sensor| sensor.celsius)
                        .fold(None::<f32>, |acc, value| {
                            Some(acc.map_or(value, |cur| cur.max(value)))
                        })
                        .map(|temp| format!("{temp:.0}°C"))
                }),
        }
    }

    pub(super) fn device_subtitle(&self, page: DevicePage) -> String {
        let snap = &self.snapshot;
        match page {
            DevicePage::Cpu => {
                let model = if snap.cpu_model.is_empty() {
                    "CPU"
                } else {
                    &snap.cpu_model
                };
                tf!(
                    "{} · {} 逻辑核心 / {} 物理核心",
                    "{} · {} logical / {} physical cores",
                    model,
                    snap.cpu_count,
                    snap.devices.cpu.physical_cores
                )
            }
            DevicePage::Memory => tf!(
                "{} / {} 已用 · 缓存 {} · Swap {}",
                "{} / {} used · {} cached · swap {}",
                format_bytes(snap.mem_used),
                format_bytes(snap.mem_total),
                format_bytes(snap.mem_cached),
                format_bytes(snap.swap_used)
            ),
            DevicePage::Gpu => match snap.devices.gpus.first() {
                Some(gpu) if snap.devices.gpus.len() == 1 => gpu.name.clone(),
                Some(gpu) => tf!(
                    "{} 等 {} 块 GPU",
                    "{} and {} GPU(s)",
                    gpu.name,
                    snap.devices.gpus.len()
                ),
                None => i18n::tr("未检测到 GPU", "No GPU detected").into(),
            },
            DevicePage::Npu => match snap.devices.npus.first() {
                Some(npu) if snap.devices.npus.len() == 1 => npu.name.clone(),
                Some(npu) => tf!(
                    "{} 等 {} 个 NPU",
                    "{} and {} NPU(s)",
                    npu.name,
                    snap.devices.npus.len()
                ),
                None => i18n::tr("未检测到 NPU", "No NPU detected").into(),
            },
            DevicePage::Storage => tf!(
                "{} 个块设备 · 读 {} · 写 {}",
                "{} block devices · read {} · write {}",
                snap.devices.disks.len(),
                format_rate(snap.disk_read_bps),
                format_rate(snap.disk_write_bps)
            ),
            DevicePage::Network => tf!(
                "{} 个网络接口 · ↓ {} · ↑ {}",
                "{} interfaces · ↓ {} · ↑ {}",
                snap.devices.networks.len(),
                format_rate(snap.net_rx_bps),
                format_rate(snap.net_tx_bps)
            ),
            DevicePage::Battery => match snap.devices.batteries.first() {
                Some(battery) => battery.name.clone(),
                None => i18n::tr("未检测到电池", "No battery detected").into(),
            },
            DevicePage::Cooling => tf!(
                "{} 个风扇 · {} 个温度传感器",
                "{} fans · {} temperature sensors",
                snap.devices.cpu.fans.len(),
                snap.devices.cpu.temperatures.len()
            ),
        }
    }

    // -----------------------------------------------------------------------
    // Process / app actions (buttons)
    // -----------------------------------------------------------------------

    pub(super) fn signal_action_button(
        &self,
        cx: &mut Context<Self>,
        pids: Vec<u32>,
        target: String,
        is_app: bool,
        action: SignalAction,
    ) -> Stateful<gpui::Div> {
        let color = match action {
            SignalAction::Term => theme::warning(),
            SignalAction::Kill => theme::danger(),
            SignalAction::Stop => theme::amber(),
            SignalAction::Cont => theme::accent(),
        };
        let pids_click = pids.clone();
        let target_click = target.clone();
        div()
            .id(eid(
                "signal",
                format!("{action:?}-{is_app}-{}", pids.first().copied().unwrap_or(0)),
            ))
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(29.))
            .px(px(9.))
            .rounded(px(8.))
            .bg(color.opacity(0.11))
            .border_1()
            .border_color(color.opacity(0.28))
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .hover(|style| {
                style
                    .bg(color.opacity(0.2))
                    .border_color(color.opacity(0.5))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_confirm_signal(
                    pids_click.clone(),
                    target_click.clone(),
                    is_app,
                    action,
                    cx,
                )
            }))
            .child(icon(action.icon(), 12., color))
            .child(action.label())
    }

    pub(super) fn process_options_button(
        &self,
        cx: &mut Context<Self>,
        pid: u32,
        name: String,
    ) -> Stateful<gpui::Div> {
        div()
            .id(eid("process-options-btn", pid))
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(25.))
            .px(px(8.))
            .rounded(px(7.))
            .bg(theme::surface_hi())
            .border_1()
            .border_color(theme::border())
            .cursor_pointer()
            .text_size(px(10.5))
            .text_color(theme::text_dim())
            .hover(|style| style.bg(theme::raised()).text_color(theme::text()))
            .on_click(
                cx.listener(move |this, _, _, cx| this.open_process_options(pid, name.clone(), cx)),
            )
            .child(icon("sliders", 12., theme::text_muted()))
            .child(i18n::tr("选项", "Options"))
    }

    pub(super) fn open_confirm_signal(
        &mut self,
        pids: Vec<u32>,
        target: String,
        is_app: bool,
        action: SignalAction,
        cx: &mut Context<Self>,
    ) {
        if pids.is_empty() {
            return;
        }
        self.modal = Modal::ConfirmSignal {
            pids,
            target,
            is_app,
            action,
        };
        cx.notify();
    }

    pub(super) fn execute_signal(&mut self, cx: &mut Context<Self>) {
        let Modal::ConfirmSignal { pids, action, .. } =
            std::mem::replace(&mut self.modal, Modal::None)
        else {
            return;
        };
        let (ok, failures) = process_ctl::send_signal_many(&pids, action);
        let _ = self.wake_tx.send(());
        if failures.is_empty() {
            let message = if i18n::is_zh() {
                format!("已{} {ok} 个进程", action.past_verb())
            } else {
                format!(
                    "{} {ok} {}",
                    action.past_verb(),
                    i18n::plural(ok, "process", "processes")
                )
            };
            self.show_toast(message, theme::accent());
        } else if ok == 0 {
            let (pid, err) = &failures[0];
            self.show_toast(
                tf!(
                    "操作失败（PID {}）：{err}",
                    "Action failed for PID {}: {err}",
                    pid
                ),
                theme::danger(),
            );
        } else {
            let (_, err) = &failures[0];
            self.show_toast(
                tf!(
                    "已处理 {ok} 个进程，{} 个失败：{err}",
                    "Handled {ok}, {} failed: {err}",
                    failures.len()
                ),
                theme::warning(),
            );
        }
        cx.notify();
    }

    pub(super) fn open_process_options(&mut self, pid: u32, name: String, cx: &mut Context<Self>) {
        let Some(process) = self.find_process(pid) else {
            return;
        };
        let core_count = self.snapshot.cpu_count.max(1);
        let affinity = process_ctl::read_affinity(pid, core_count);
        let affinity_supported = affinity.is_some();
        let affinity = affinity.unwrap_or_else(|| vec![true; core_count]);
        self.modal = Modal::ProcessOptions(ProcessOptionsState {
            pid,
            name,
            orig_nice: process.nice,
            orig_affinity: affinity.clone(),
            nice: process.nice,
            affinity,
            affinity_supported,
            notice: None,
        });
        cx.notify();
    }

    pub(super) fn apply_process_options(&mut self, cx: &mut Context<Self>) {
        let Modal::ProcessOptions(mut state) = std::mem::replace(&mut self.modal, Modal::None)
        else {
            return;
        };
        let mut errors = Vec::new();
        if state.nice != state.orig_nice {
            match process_ctl::set_nice(state.pid, state.nice) {
                Ok(()) => state.orig_nice = state.nice,
                Err(err) => errors.push(err),
            }
        }
        if state.affinity_supported && state.affinity != state.orig_affinity {
            match process_ctl::set_affinity(state.pid, &state.affinity) {
                Ok(()) => state.orig_affinity = state.affinity.clone(),
                Err(err) => errors.push(err),
            }
        }
        if errors.is_empty() {
            let _ = self.wake_tx.send(());
            self.show_toast(
                i18n::tr("已应用进程选项", "Process options applied"),
                theme::accent(),
            );
        } else {
            state.notice = Some(errors.join(" · "));
            self.modal = Modal::ProcessOptions(state);
        }
        cx.notify();
    }

    pub(super) fn set_options_nice(&mut self, nice: i32, cx: &mut Context<Self>) {
        if let Modal::ProcessOptions(state) = &mut self.modal {
            state.nice = nice.clamp(-20, 19);
            state.notice = None;
            cx.notify();
        }
    }

    pub(super) fn toggle_options_core(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Modal::ProcessOptions(state) = &mut self.modal {
            if let Some(core) = state.affinity.get_mut(index) {
                *core = !*core;
                state.notice = None;
                cx.notify();
            }
        }
    }

    pub(super) fn options_affinity_all(&mut self, cx: &mut Context<Self>) {
        if let Modal::ProcessOptions(state) = &mut self.modal {
            for core in &mut state.affinity {
                *core = true;
            }
            state.notice = None;
            cx.notify();
        }
    }

    // -----------------------------------------------------------------------
    // Apps view
    // -----------------------------------------------------------------------

    pub(super) fn select_app(&mut self, key: String, cx: &mut Context<Self>) {
        self.detail_app = Some(key);
        self.selected_pid = None;
        *self.detail_pid.lock().unwrap() = None;
        self.detail_open = true;
        cx.notify();
    }

    pub(super) fn render_apps(&self, cx: &mut Context<Self>) -> AnyElement {
        let groups = &self.app_rows;
        let process_total: usize = groups.iter().map(|app| app.pids.len()).sum();
        let live_color = if self.paused {
            theme::warning()
        } else {
            theme::accent()
        };

        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(px(42.))
            .px(px(22.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child(tf!("运行中的应用 {} 个", "{} running apps", groups.len())),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_muted())
                            .child(tf!("共 {} 个进程", "{} processes total", process_total)),
                    )
                    .when(!self.search.trim().is_empty(), |el| {
                        el.child(
                            div()
                                .h(px(22.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded_full()
                                .bg(theme::accent().opacity(0.12))
                                .text_size(px(10.5))
                                .text_color(theme::accent_hi())
                                .child(tf!("搜索：{}", "Search: {}", self.search.trim())),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(dot(live_color, 6.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "点击应用查看详情与进程控制",
                                "Select an app for details and process control",
                            )),
                    ),
            );

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(34.))
            .px(px(22.))
            .flex_shrink_0()
            .border_t_1()
            .border_b_1()
            .border_color(theme::border_soft())
            .text_size(px(10.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::text_muted())
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(i18n::tr("应用", "Application")),
            )
            .child(
                div()
                    .w(px(APP_COL_PROC))
                    .text_right()
                    .child(i18n::tr("进程", "Processes")),
            )
            .child(div().w(px(APP_COL_CPU)).text_right().child("CPU"))
            .child(
                div()
                    .w(px(APP_COL_MEM))
                    .text_right()
                    .child(i18n::tr("内存", "Memory")),
            )
            .child(
                div()
                    .w(px(APP_COL_DISK))
                    .text_right()
                    .child(i18n::tr("磁盘 I/O", "Disk I/O")),
            );

        let mut rows = div().flex().flex_col();
        if groups.is_empty() {
            rows = rows.px(px(22.)).pt(px(18.)).child(empty_state(
                "cube",
                theme::blue(),
                i18n::tr("没有找到运行中的应用", "No running apps found"),
                i18n::tr(
                    "应用页从 .desktop 文件、Flatpak 与 systemd 应用作用域识别桌面应用。搜索条件可能过滤掉了全部结果。",
                    "The Apps view identifies desktop applications from .desktop files, Flatpak and systemd application scopes. Your search may have filtered everything out.",
                ),
            ));
        } else {
            for (index, app) in groups.iter().enumerate() {
                let color = app_color(&app.key);
                let icon_name = if app.key.starts_with("flatpak:") || app.icon == "cube" {
                    "cube"
                } else {
                    "monitor"
                };
                let selected = self.detail_app.as_deref() == Some(app.key.as_str());
                let key = app.key.clone();
                let disk_text = tf!(
                    "读 {} · 写 {}",
                    "R {} · W {}",
                    format_rate_compact(app.disk_read_bps),
                    format_rate_compact(app.disk_write_bps)
                );
                let row = div()
                    .id(eid("app-row", &app.key))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(58.))
                    .px(px(22.))
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(theme::border_soft().opacity(0.55))
                    .bg(if selected {
                        theme::accent().opacity(0.10)
                    } else if index % 2 == 1 {
                        theme::row_alt()
                    } else {
                        rgba(0x00000000).into()
                    })
                    .hover(|style| style.bg(theme::surface().opacity(0.85)))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_app(key.clone(), cx)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(11.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(icon_tile(icon_name, color, 34., 17.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .min_w(px(0.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme::text())
                                            .truncate()
                                            .child(app.name().to_string()),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::FONT_MONO)
                                            .text_size(px(10.))
                                            .text_color(theme::text_muted())
                                            .truncate()
                                            .child(app.identifier.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w(px(APP_COL_PROC))
                            .flex()
                            .justify_end()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(app.pids.len().to_string()),
                    )
                    .child(
                        div()
                            .w(px(APP_COL_CPU))
                            .text_right()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if app.cpu >= 50.0 {
                                theme::rose()
                            } else {
                                theme::cpu()
                            })
                            .child(format!("{:.1}%", app.cpu)),
                    )
                    .child(
                        div()
                            .w(px(APP_COL_MEM))
                            .text_right()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(12.))
                            .text_color(theme::mem())
                            .child(format_bytes_short(app.memory)),
                    )
                    .child(
                        div()
                            .w(px(APP_COL_DISK))
                            .text_right()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(disk_text),
                    );
                rows = rows.child(row);
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .child(toolbar)
            .child(header)
            .child(
                div()
                    .id("apps-scroll")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&self.apps_scroll)
                    .child(rows)
                    .child(div().h(px(16.))),
            )
            .into_any_element()
    }

    pub(super) fn render_app_detail(&self, key: String, cx: &mut Context<Self>) -> AnyElement {
        let mut panel = div()
            .id("detail-scroll")
            .flex()
            .flex_col()
            .w(px(DETAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(theme::panel())
            .border_l_1()
            .border_color(theme::border_soft())
            .overflow_y_scroll()
            .track_scroll(&self.detail_scroll);

        panel = panel.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.))
                .pt(px(14.))
                .pb(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon("cube", 14., theme::blue()))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_dim())
                                .child(i18n::tr("应用详情", "App Details")),
                        ),
                )
                .child(
                    div()
                        .id("close-detail")
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(26.))
                        .h(px(26.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::surface_hi()))
                        .on_click(cx.listener(|this, _, _, cx| this.close_detail(cx)))
                        .child(icon("x", 13., theme::text_muted())),
                ),
        );

        let Some(app) = self.app_rows.iter().find(|app| app.key == key) else {
            return panel
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.))
                        .px(px(26.))
                        .pt(px(60.))
                        .text_center()
                        .child(icon_tile("cube", theme::text_muted(), 52., 24.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_dim())
                                .child(i18n::tr("应用已退出", "App exited")),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(px(18.))
                                .text_color(theme::text_muted())
                                .child(i18n::tr(
                                    "该应用当前没有运行中的进程。",
                                    "This app has no running processes right now.",
                                )),
                        ),
                )
                .into_any_element();
        };

        let color = app_color(&app.key);
        let icon_name = if app.key.starts_with("flatpak:") || app.icon == "cube" {
            "cube"
        } else {
            "monitor"
        };
        let app_name = app.name().to_string();
        let comment = app.comment().to_string();
        let pids = app.pids.clone();

        let identity = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .px(px(16.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(11.))
                    .child(icon_tile(icon_name, color, 42., 20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .truncate()
                                    .child(app_name.clone()),
                            )
                            .when(!comment.is_empty(), |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(16.))
                                        .text_color(theme::text_muted())
                                        .child(comment.clone()),
                                )
                            })
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .truncate()
                                    .child(app.identifier.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .flex_wrap()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .h(px(21.))
                            .px(px(7.))
                            .rounded(px(6.))
                            .bg(color.opacity(0.12))
                            .text_size(px(10.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color)
                            .child(dot(color, 5.))
                            .child(tf!("{} 个进程", "{} processes", app.pids.len())),
                    )
                    .when(!app.exe.is_empty(), |el| {
                        el.child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(app.exe.clone()),
                        )
                    }),
            );
        panel = panel.child(identity);

        let actions = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .pb(px(8.))
            .child(section_caption(i18n::tr("应用控制", "App Control")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(7.))
                    .child(self.signal_action_button(
                        cx,
                        pids.clone(),
                        app_name.clone(),
                        true,
                        SignalAction::Term,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        pids.clone(),
                        app_name.clone(),
                        true,
                        SignalAction::Stop,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        pids.clone(),
                        app_name.clone(),
                        true,
                        SignalAction::Cont,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        pids.clone(),
                        app_name.clone(),
                        true,
                        SignalAction::Kill,
                    )),
            );
        panel = panel.child(actions);

        let stats = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(stat_tile(
                        i18n::tr("CPU 占用", "CPU usage").into(),
                        format!("{:.1}%", app.cpu),
                        tf!("{} 个进程", "{} processes", app.pids.len()),
                        if app.cpu >= 50.0 {
                            theme::rose()
                        } else {
                            theme::cpu()
                        },
                    ))
                    .child(stat_tile(
                        i18n::tr("内存合计", "Total memory").into(),
                        format_bytes_short(app.memory),
                        i18n::tr("各进程 RSS 之和", "Sum of process RSS").into(),
                        theme::mem(),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(stat_tile(
                        i18n::tr("磁盘读取", "Disk read").into(),
                        format_rate(app.disk_read_bps),
                        i18n::tr("按应用汇总", "Aggregated per app").into(),
                        theme::violet(),
                    ))
                    .child(stat_tile(
                        i18n::tr("磁盘写入", "Disk write").into(),
                        format_rate(app.disk_write_bps),
                        i18n::tr("按应用汇总", "Aggregated per app").into(),
                        theme::amber(),
                    )),
            );
        panel = panel.child(stats);

        let mut process_list = div().flex().flex_col().gap(px(4.));
        let mut rows: Vec<&ProcessInfo> = pids
            .iter()
            .filter_map(|pid| self.find_process(*pid))
            .collect();
        rows.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent));
        if rows.is_empty() {
            process_list = process_list.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::text_muted())
                    .child(i18n::tr("没有可显示的进程", "No processes to show")),
            );
        }
        for process in rows {
            let pid = process.pid;
            let pcolor = theme::kind_color(process.kind);
            process_list = process_list.child(
                div()
                    .id(eid("app-proc", pid))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .px(px(7.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(move |this, _, _, cx| this.select_process(pid, cx)))
                    .child(dot(pcolor, 6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(process.name.clone()),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(format!("{:.1}%", process.cpu_percent)),
                    )
                    .child(
                        div()
                            .w(px(58.))
                            .text_right()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(format_bytes_short(process.rss_bytes)),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(theme::text_faint())
                            .child(format!("{pid}")),
                    ),
            );
        }
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(16.))
                .pt(px(14.))
                .child(section_caption(i18n::tr(
                    "组成进程",
                    "Processes in this App",
                )))
                .child(process_list),
        );

        panel.child(div().h(px(16.))).into_any_element()
    }

    // -----------------------------------------------------------------------
    // Hardware page dispatch
    // -----------------------------------------------------------------------

    pub(super) fn render_device_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let page = match self.view {
            MainView::Device(page) => page,
            _ => self.last_device,
        };
        let content = match page {
            DevicePage::Cpu => self.render_device_cpu(),
            DevicePage::Memory => self.render_device_memory(),
            DevicePage::Gpu => self.render_device_gpu(),
            DevicePage::Npu => self.render_device_npu(),
            DevicePage::Storage => self.render_device_storage(),
            DevicePage::Network => self.render_device_network(),
            DevicePage::Battery => self.render_device_battery(cx),
            DevicePage::Cooling => self.render_device_cooling(),
        };
        div()
            .id("device-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.device_scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .px(px(22.))
                    .pt(px(4.))
                    .pb(px(24.))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_device_cpu(&self) -> gpui::Div {
        let snap = &self.snapshot;
        let details = &snap.devices.cpu;
        let color = theme::cpu();
        let max_temp = details
            .temperatures
            .iter()
            .map(|sensor| sensor.celsius)
            .fold(None::<f32>, |acc, value| {
                Some(acc.map_or(value, |cur| cur.max(value)))
            });
        let avg_freq = {
            let values: Vec<u64> = details
                .core_freqs_mhz
                .iter()
                .filter_map(|freq| *freq)
                .collect();
            if values.is_empty() {
                None
            } else {
                Some(values.iter().sum::<u64>() / values.len() as u64)
            }
        };
        let cache_summary = details
            .caches
            .iter()
            .map(|cache| format!("{} {}", cache_label(cache), format_cache_kb(cache.size_kb)))
            .collect::<Vec<_>>()
            .join(" · ");
        let largest_cache = details
            .caches
            .iter()
            .max_by_key(|cache| cache.size_kb)
            .map(|cache| format!("{} {}", cache_label(cache), format_cache_kb(cache.size_kb)))
            .unwrap_or_else(|| "—".into());
        let virtualization = match details.virtualization.as_deref() {
            Some("guest") => {
                i18n::tr("虚拟机（Hypervisor）", "Virtual machine (hypervisor)").to_string()
            }
            Some(other) => other.to_string(),
            None => i18n::tr("物理机", "Bare metal").to_string(),
        };

        let hero = panel_card()
            .child(card_heading(
                "cpu",
                color,
                i18n::tr("处理器使用率", "Processor Usage").into(),
                Some(tf!(
                    "最近 {} 秒趋势",
                    "Last {} samples",
                    self.history.cpu.len()
                )),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(32.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(color)
                                    .child(format!("{:.1}%", snap.cpu_usage)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::text_muted())
                                    .child(tf!(
                                        "用户 {:.0}% · 系统 {:.0}%",
                                        "user {:.0}% · sys {:.0}%",
                                        snap.cpu_user,
                                        snap.cpu_system
                                    )),
                            ),
                    )
                    .child(div().flex_1().min_w(px(0.)).h(px(118.)).child(line_chart(
                        self.history.cpu.iter().copied().collect(),
                        Some(100.),
                        color,
                        true,
                        true,
                    ))),
            );

        let stats = div()
            .grid()
            .grid_cols(4)
            .gap(px(10.))
            .w_full()
            .child(stat_tile(
                i18n::tr("型号", "Model").into(),
                if snap.cpu_model.is_empty() {
                    "CPU".into()
                } else {
                    snap.cpu_model.clone()
                },
                String::new(),
                color,
            ))
            .child(stat_tile(
                i18n::tr("逻辑核心", "Logical cores").into(),
                snap.cpu_count.to_string(),
                tf!("物理核心 {}", "physical {}", details.physical_cores),
                color,
            ))
            .child(stat_tile(
                i18n::tr("物理核心", "Physical cores").into(),
                details.physical_cores.to_string(),
                tf!("插槽 {}", "sockets {}", details.sockets),
                theme::blue(),
            ))
            .child(stat_tile(
                i18n::tr("架构", "Architecture").into(),
                details.architecture.clone(),
                virtualization,
                theme::violet(),
            ))
            .child(stat_tile(
                i18n::tr("最高频率", "Max frequency").into(),
                format_opt_mhz(details.max_freq_mhz),
                i18n::tr("来自 cpufreq", "from cpufreq").into(),
                theme::amber(),
            ))
            .child(stat_tile(
                i18n::tr("当前平均频率", "Average frequency").into(),
                format_opt_mhz(avg_freq),
                tf!(
                    "{} 个核心有读数",
                    "{} cores reporting",
                    details
                        .core_freqs_mhz
                        .iter()
                        .filter(|f| f.is_some())
                        .count()
                ),
                theme::amber(),
            ))
            .child(stat_tile(
                i18n::tr("最高温度", "Hottest sensor").into(),
                max_temp
                    .map(|v| format!("{v:.1} °C"))
                    .unwrap_or_else(|| "—".into()),
                tf!(
                    "负载 {:.2} / {:.2} / {:.2}",
                    "load {:.2} / {:.2} / {:.2}",
                    snap.load1,
                    snap.load5,
                    snap.load15
                ),
                if max_temp.unwrap_or(0.0) >= 85.0 {
                    theme::rose()
                } else {
                    theme::amber()
                },
            ))
            .child(stat_tile(
                i18n::tr("运行时间", "Uptime").into(),
                format_duration(snap.uptime_secs),
                i18n::tr("自系统启动", "since boot").into(),
                theme::lime(),
            ))
            .child(stat_tile(
                i18n::tr("基础频率", "Base frequency").into(),
                format_opt_mhz(details.base_freq_mhz),
                i18n::tr("来自 cpufreq base_frequency", "from cpufreq base_frequency").into(),
                theme::amber(),
            ))
            .child(stat_tile(
                i18n::tr("进程 / 线程", "Processes / threads").into(),
                format!("{} / {}", details.total_processes, details.total_threads),
                i18n::tr("可见进程 / 调度线程", "visible processes / threads").into(),
                theme::blue(),
            ))
            .child(stat_tile(
                i18n::tr("文件句柄", "Open file handles").into(),
                details
                    .open_handles
                    .map(|handles| handles.to_string())
                    .unwrap_or_else(|| "—".into()),
                "/proc/sys/fs/file-nr".into(),
                theme::violet(),
            ))
            .child(stat_tile(
                i18n::tr("缓存", "Cache").into(),
                largest_cache,
                if cache_summary.is_empty() {
                    i18n::tr(
                        "未从 sysfs 读取到缓存信息",
                        "No cache information from sysfs",
                    )
                    .into()
                } else {
                    cache_summary.clone()
                },
                theme::violet(),
            ));

        let mut core_grid = div().grid().grid_cols(4).gap(px(8.)).w_full();
        if snap.core_usages.is_empty() {
            core_grid = core_grid.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "没有可用的每核心统计",
                        "No per-core statistics available",
                    )),
            );
        } else {
            for (index, usage) in snap.core_usages.iter().enumerate() {
                let usage = usage.clamp(0.0, 100.0);
                let bar_color = if usage >= 85.0 {
                    theme::rose()
                } else if usage >= 55.0 {
                    theme::amber()
                } else {
                    color
                };
                let freq = details
                    .core_freqs_mhz
                    .get(index)
                    .and_then(|freq| *freq)
                    .map(|mhz| format!("{:.2} GHz", mhz as f32 / 1000.0))
                    .unwrap_or_else(|| "—".into());
                core_grid = core_grid.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(theme::surface().opacity(0.68))
                        .border_1()
                        .border_color(theme::border_soft())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.5))
                                        .text_color(theme::text_dim())
                                        .child(format!("CPU {index}")),
                                )
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(11.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(bar_color)
                                        .child(format!("{usage:.0}%")),
                                ),
                        )
                        .child(ratio_bar(usage / 100.0, bar_color, 4.))
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(9.5))
                                .text_color(theme::text_muted())
                                .child(freq),
                        ),
                );
            }
        }
        let cores_card = panel_card()
            .child(card_heading(
                "activity",
                color,
                i18n::tr("每核心使用率与频率", "Per-Core Usage & Frequency").into(),
                None,
            ))
            .child(core_grid);

        let mut temp_card = panel_card().child(card_heading(
            "activity",
            theme::amber(),
            i18n::tr("温度传感器", "Temperature Sensors").into(),
            None,
        ));
        if details.temperatures.is_empty() {
            temp_card = temp_card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "未在 /sys/class/hwmon 找到温度传感器",
                        "No temperature sensors found under /sys/class/hwmon",
                    )),
            );
        } else {
            let mut wrap = div().flex().flex_wrap().gap(px(8.));
            for sensor in &details.temperatures {
                let tint = if sensor.celsius >= 85.0 {
                    theme::rose()
                } else if sensor.celsius >= 70.0 {
                    theme::amber()
                } else {
                    theme::accent()
                };
                let label = if sensor.label.is_empty() {
                    sensor.chip.clone()
                } else {
                    format!("{} · {}", sensor.chip, sensor.label)
                };
                wrap = wrap.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(9.))
                        .bg(tint.opacity(0.08))
                        .border_1()
                        .border_color(tint.opacity(0.2))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::text_dim())
                                .child(label),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tint)
                                .child(format!("{:.1} °C", sensor.celsius)),
                        ),
                );
            }
            temp_card = temp_card.child(wrap);
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(hero)
            .child(stats)
            .child(cores_card)
            .child(temp_card)
    }

    fn render_device_cooling(&self) -> gpui::Div {
        let details = &self.snapshot.devices.cpu;
        let color = theme::amber();
        let max_rpm = details.fans.iter().map(|fan| fan.rpm).max();
        let max_temp = details
            .temperatures
            .iter()
            .map(|sensor| sensor.celsius)
            .fold(None::<f32>, |acc, value| {
                Some(acc.map_or(value, |cur| cur.max(value)))
            });
        let stats = div()
            .grid()
            .grid_cols(4)
            .gap(px(10.))
            .w_full()
            .child(stat_tile(
                i18n::tr("风扇", "Fans").into(),
                details.fans.len().to_string(),
                i18n::tr("来自 /sys/class/hwmon", "from /sys/class/hwmon").into(),
                color,
            ))
            .child(stat_tile(
                i18n::tr("最高转速", "Fastest fan").into(),
                max_rpm
                    .map(|rpm| format!("{rpm} RPM"))
                    .unwrap_or_else(|| "—".into()),
                i18n::tr("当前读数", "current reading").into(),
                theme::accent(),
            ))
            .child(stat_tile(
                i18n::tr("最高温度", "Hottest sensor").into(),
                max_temp
                    .map(|temp| format!("{temp:.1} °C"))
                    .unwrap_or_else(|| "—".into()),
                i18n::tr("所有 hwmon 传感器", "all hwmon sensors").into(),
                if max_temp.unwrap_or(0.0) >= 85.0 {
                    theme::rose()
                } else {
                    color
                },
            ))
            .child(stat_tile(
                i18n::tr("温度传感器", "Temperature sensors").into(),
                details.temperatures.len().to_string(),
                i18n::tr(
                    "温度与风扇独立读取",
                    "temperatures and fans read separately",
                )
                .into(),
                theme::sky(),
            ));

        let mut fans_card = panel_card().child(card_heading(
            "fan",
            color,
            i18n::tr("风扇转速", "Fan Speed").into(),
            Some(tf!("{} 个风扇", "{} fans", details.fans.len())),
        ));
        if details.fans.is_empty() {
            fans_card = fans_card.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(17.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "未在 /sys/class/hwmon 找到风扇转速传感器。许多台式机主板需要在 BIOS 或对应驱动中启用风扇监控后才会暴露读数。",
                        "No fan speed sensors were found under /sys/class/hwmon. Many desktop boards only expose fan readings after fan monitoring is enabled in the firmware or driver.",
                    )),
            );
        } else {
            let mut grid = div().grid().grid_cols(2).gap(px(8.)).w_full();
            for fan in &details.fans {
                let ratio = match max_rpm {
                    Some(max) if max > 0 => fan.rpm as f32 / max as f32,
                    _ => 0.0,
                };
                let label = if fan.label.is_empty() {
                    fan.chip.clone()
                } else {
                    format!("{} · {}", fan.chip, fan.label)
                };
                grid = grid.child(
                    compact_card()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(theme::text_dim())
                                        .truncate()
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color)
                                        .child(format!("{} RPM", fan.rpm)),
                                ),
                        )
                        .child(ratio_bar(ratio, color, 5.)),
                );
            }
            fans_card = fans_card.child(grid);
        }

        let mut temp_card = panel_card().child(card_heading(
            "fan",
            theme::rose(),
            i18n::tr("温度传感器", "Temperature Sensors").into(),
            None,
        ));
        if details.temperatures.is_empty() {
            temp_card = temp_card.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "未在 /sys/class/hwmon 找到温度传感器",
                        "No temperature sensors found under /sys/class/hwmon",
                    )),
            );
        } else {
            let mut wrap = div().flex().flex_wrap().gap(px(8.));
            for sensor in &details.temperatures {
                let tint = if sensor.celsius >= 85.0 {
                    theme::rose()
                } else if sensor.celsius >= 70.0 {
                    theme::amber()
                } else {
                    theme::accent()
                };
                let label = if sensor.label.is_empty() {
                    sensor.chip.clone()
                } else {
                    format!("{} · {}", sensor.chip, sensor.label)
                };
                wrap = wrap.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .h(px(32.))
                        .px(px(10.))
                        .rounded(px(9.))
                        .bg(tint.opacity(0.08))
                        .border_1()
                        .border_color(tint.opacity(0.2))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::text_dim())
                                .child(label),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tint)
                                .child(format!("{:.1} °C", sensor.celsius)),
                        ),
                );
            }
            temp_card = temp_card.child(wrap);
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(stats)
            .child(fans_card)
            .child(temp_card)
    }

    fn render_device_memory(&self) -> gpui::Div {
        let snap = &self.snapshot;
        let extra = &snap.devices.memory;
        let color = theme::mem();
        let mem_pct = snap.mem_used_percent();
        let total = snap.mem_total.max(1) as f32;
        let used_ratio = (snap.mem_used as f32 / total).clamp(0.0, 1.0);
        let cache_ratio = (snap.mem_cached as f32 / total)
            .clamp(0.0, 1.0)
            .min(1.0 - used_ratio);
        let free_ratio = (1.0 - used_ratio - cache_ratio).max(0.0);
        let mem_color = if mem_pct >= 88.0 {
            theme::rose()
        } else if mem_pct >= 72.0 {
            theme::amber()
        } else {
            color
        };
        let swap_pct = if snap.swap_total > 0 {
            snap.swap_used as f32 / snap.swap_total as f32 * 100.0
        } else {
            0.0
        };

        let hero = panel_card()
            .child(card_heading(
                "memory",
                color,
                i18n::tr("内存使用率", "Memory Usage").into(),
                Some(tf!(
                    "最近 {} 秒趋势",
                    "Last {} samples",
                    self.history.mem.len()
                )),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(32.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(mem_color)
                                    .child(format!("{mem_pct:.1}%")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::text_muted())
                                    .child(format!(
                                        "{} / {}",
                                        format_bytes(snap.mem_used),
                                        format_bytes(snap.mem_total)
                                    )),
                            ),
                    )
                    .child(div().flex_1().min_w(px(0.)).h(px(118.)).child(line_chart(
                        self.history.mem.iter().copied().collect(),
                        Some(100.),
                        color,
                        true,
                        true,
                    ))),
            )
            .child(
                div()
                    .flex()
                    .w_full()
                    .h(px(10.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(theme::surface_hi())
                    .child(div().h_full().w(gpui::relative(used_ratio)).bg(mem_color))
                    .child(
                        div()
                            .h_full()
                            .w(gpui::relative(cache_ratio))
                            .bg(theme::blue().opacity(0.55)),
                    )
                    .child(div().h_full().w(gpui::relative(free_ratio))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .text_size(px(10.5))
                    .text_color(theme::text_muted())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(dot(mem_color, 5.))
                            .child(tf!("已用 {}", "Used {}", format_bytes(snap.mem_used))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(dot(theme::blue().opacity(0.65), 5.))
                            .child(tf!("缓存 {}", "Cached {}", format_bytes(snap.mem_cached))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(dot(theme::surface_hi(), 5.))
                            .child(tf!("空闲 {}", "Free {}", format_bytes(snap.mem_free))),
                    ),
            );

        let stats = div()
            .grid()
            .grid_cols(4)
            .gap(px(10.))
            .w_full()
            .child(stat_tile(
                i18n::tr("总内存", "Total").into(),
                format_bytes(snap.mem_total),
                String::new(),
                color,
            ))
            .child(stat_tile(
                i18n::tr("已用", "Used").into(),
                format_bytes(snap.mem_used),
                format!("{mem_pct:.1}%"),
                mem_color,
            ))
            .child(stat_tile(
                i18n::tr("可用", "Available").into(),
                format_bytes(snap.mem_available),
                tf!(
                    "{:.1}%",
                    "{:.1}%",
                    if snap.mem_total > 0 {
                        snap.mem_available as f32 / snap.mem_total as f32 * 100.0
                    } else {
                        0.0
                    }
                ),
                theme::accent(),
            ))
            .child(stat_tile(
                i18n::tr("空闲", "Free").into(),
                format_bytes(snap.mem_free),
                String::new(),
                theme::blue(),
            ))
            .child(stat_tile(
                i18n::tr("缓存", "Cached").into(),
                format_bytes(snap.mem_cached),
                i18n::tr("含可回收缓存", "including reclaimable").into(),
                theme::blue(),
            ))
            .child(stat_tile(
                i18n::tr("缓冲区", "Buffers").into(),
                format_bytes(extra.buffers),
                String::new(),
                theme::sky(),
            ))
            .child(stat_tile(
                i18n::tr("共享内存", "Shared").into(),
                format_bytes(extra.shared),
                i18n::tr("Shmem / tmpfs", "Shmem / tmpfs").into(),
                theme::violet(),
            ))
            .child(stat_tile(
                i18n::tr("内核 Slab", "Kernel slab").into(),
                format_bytes(extra.slab),
                tf!(
                    "可回收 {}",
                    "reclaimable {}",
                    format_bytes(extra.sreclaimable)
                ),
                theme::violet(),
            ))
            .child(stat_tile(
                i18n::tr("Swap 总量", "Swap total").into(),
                format_bytes(snap.swap_total),
                String::new(),
                theme::amber(),
            ))
            .child(stat_tile(
                i18n::tr("Swap 已用", "Swap used").into(),
                format_bytes(snap.swap_used),
                format!("{swap_pct:.1}%"),
                if swap_pct >= 80.0 {
                    theme::rose()
                } else {
                    theme::amber()
                },
            ))
            .child(stat_tile(
                i18n::tr("匿名页", "Anonymous pages").into(),
                format_bytes(extra.anon_pages),
                String::new(),
                theme::text_dim(),
            ))
            .child(stat_tile(
                i18n::tr("待写回", "Dirty / writeback").into(),
                format_bytes(extra.dirty + extra.writeback),
                tf!("脏页 {}", "dirty {}", format_bytes(extra.dirty)),
                theme::text_dim(),
            ));

        let swap_card = panel_card()
            .child(card_heading(
                "memory",
                theme::amber(),
                i18n::tr("交换空间", "Swap").into(),
                Some(format!(
                    "{} / {}",
                    format_bytes(snap.swap_used),
                    format_bytes(snap.swap_total)
                )),
            ))
            .child(ratio_bar(
                if snap.swap_total > 0 {
                    snap.swap_used as f32 / snap.swap_total as f32
                } else {
                    0.0
                },
                if swap_pct >= 80.0 {
                    theme::rose()
                } else {
                    theme::amber()
                },
                8.,
            ))
            .child(kv_row(
                i18n::tr("Swap 缓存", "Swap cached"),
                format_bytes(extra.swap_cached),
                true,
            ));

        let breakdown = panel_card()
            .child(card_heading(
                "memory",
                color,
                i18n::tr("内存构成", "Memory Breakdown").into(),
                None,
            ))
            .child(kv_row(
                i18n::tr("已用 / 总量", "Used / total"),
                format!(
                    "{} / {}",
                    format_bytes(snap.mem_used),
                    format_bytes(snap.mem_total)
                ),
                true,
            ))
            .child(kv_row(
                i18n::tr("可用", "Available"),
                format_bytes(snap.mem_available),
                true,
            ))
            .child(kv_row(
                i18n::tr("缓存 / 缓冲", "Cache / buffers"),
                format!(
                    "{} / {}",
                    format_bytes(snap.mem_cached),
                    format_bytes(extra.buffers)
                ),
                true,
            ))
            .child(kv_row(
                i18n::tr("Slab / 可回收", "Slab / reclaimable"),
                format!(
                    "{} / {}",
                    format_bytes(extra.slab),
                    format_bytes(extra.sreclaimable)
                ),
                true,
            ))
            .child(kv_row(
                i18n::tr("共享 / 匿名", "Shared / anonymous"),
                format!(
                    "{} / {}",
                    format_bytes(extra.shared),
                    format_bytes(extra.anon_pages)
                ),
                true,
            ))
            .child(kv_row(
                i18n::tr("脏页 / 写回", "Dirty / writeback"),
                format!(
                    "{} / {}",
                    format_bytes(extra.dirty),
                    format_bytes(extra.writeback)
                ),
                true,
            ));

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .child(hero)
            .child(stats)
            .child(swap_card)
            .child(breakdown)
    }

    fn render_device_gpu(&self) -> gpui::Div {
        let gpus = &self.snapshot.devices.gpus;
        let mut content = div().flex().flex_col().gap(px(14.)).w_full();
        if gpus.is_empty() {
            return content.child(empty_state(
                "monitor",
                theme::rose(),
                i18n::tr("未检测到 GPU", "No GPU detected"),
                i18n::tr(
                    "TuxLens 通过 /sys/class/drm 与 /sys/class/hwmon 读取显卡信息。虚拟机、无 DRM 驱动的设备或权限受限时可能看不到 GPU。",
                    "TuxLens reads GPU data from /sys/class/drm and /sys/class/hwmon. Virtual machines, devices without a DRM driver or restricted sysfs may not expose a GPU.",
                ),
            ));
        }
        for (index, gpu) in gpus.iter().enumerate() {
            let color = theme::rose();
            let mut card = panel_card().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_tile("monitor", color, 32., 16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(gpu.name.clone()),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(format!(
                                        "{} · {}:{} · {}",
                                        gpu.card,
                                        gpu.vendor_id,
                                        gpu.device_id,
                                        if gpu.driver.is_empty() {
                                            "—"
                                        } else {
                                            &gpu.driver
                                        }
                                    )),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .h(px(24.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .bg(color.opacity(0.12))
                            .text_size(px(10.5))
                            .text_color(color)
                            .child(tf!("GPU {}", "GPU {}", index + 1)),
                    ),
            );
            if index == 0 {
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(20.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(30.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(color)
                                        .child(format_opt_f32(gpu.busy_percent, "%")),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme::text_muted())
                                        .child(i18n::tr("GPU 使用率", "GPU utilization")),
                                ),
                        )
                        .child(div().flex_1().min_w(px(0.)).h(px(100.)).child(line_chart(
                            self.history.gpu.iter().copied().collect(),
                            Some(100.),
                            color,
                            true,
                            true,
                        ))),
                );
            }
            let mem_pct = gpu.memory_percent();
            let mem_sub = match (gpu.memory_used, gpu.memory_total, mem_pct) {
                (Some(used), Some(total), Some(pct)) => format!(
                    "{} / {} ({pct:.0}%)",
                    format_bytes_short(used),
                    format_bytes_short(total)
                ),
                _ => String::new(),
            };
            let stats = div()
                .grid()
                .grid_cols(4)
                .gap(px(10.))
                .w_full()
                .child(stat_tile(
                    i18n::tr("使用率", "Utilization").into(),
                    format_opt_f32(gpu.busy_percent, "%"),
                    String::new(),
                    color,
                ))
                .child(stat_tile(
                    i18n::tr("显存", "VRAM").into(),
                    gpu.memory_used
                        .map(format_bytes_short)
                        .unwrap_or_else(|| "—".into()),
                    if gpu.memory_total.is_some() {
                        mem_sub
                    } else {
                        String::new()
                    },
                    theme::violet(),
                ))
                .child(stat_tile(
                    i18n::tr("温度", "Temperature").into(),
                    gpu.temperature_c
                        .map(|v| format!("{v:.0} °C"))
                        .unwrap_or_else(|| "—".into()),
                    if gpu.temperature_c.unwrap_or(0.0) >= 85.0 {
                        i18n::tr("温度偏高", "Running hot").into()
                    } else {
                        String::new()
                    },
                    theme::amber(),
                ))
                .child(stat_tile(
                    i18n::tr("功耗", "Power").into(),
                    format_opt_watts(gpu.power_w),
                    gpu.max_power_w
                        .map(|max| tf!("上限 {max:.0} W", "limit {max:.0} W"))
                        .unwrap_or_default(),
                    theme::lime(),
                ))
                .child(stat_tile(
                    i18n::tr("核心频率", "Core frequency").into(),
                    format_opt_mhz(gpu.freq_mhz),
                    String::new(),
                    theme::sky(),
                ))
                .child(stat_tile(
                    i18n::tr("显存频率", "Memory frequency").into(),
                    format_opt_mhz(gpu.mem_freq_mhz),
                    String::new(),
                    theme::violet(),
                ))
                .child(stat_tile(
                    i18n::tr("GTT / 共享显存", "GTT memory").into(),
                    gpu.gtt_used
                        .map(format_bytes_short)
                        .unwrap_or_else(|| "—".into()),
                    gpu.gtt_total
                        .map(|total| format!("可用 {}", format_bytes_short(total)))
                        .unwrap_or_default(),
                    theme::text_dim(),
                ))
                .child(stat_tile(
                    i18n::tr("编码 / 解码", "Encoder / decoder").into(),
                    match (gpu.video_encoder, gpu.video_decoder) {
                        (None, None) => "—".into(),
                        _ => format!(
                            "{} / {}",
                            format_opt_f32(gpu.video_encoder, "%"),
                            format_opt_f32(gpu.video_decoder, "%")
                        ),
                    },
                    String::new(),
                    theme::text_dim(),
                ));
            card = card.child(stats).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(kv_row(
                        i18n::tr("PCI 插槽", "PCI slot"),
                        if gpu.pci_slot.is_empty() {
                            "—".into()
                        } else {
                            gpu.pci_slot.clone()
                        },
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("驱动", "Driver"),
                        if gpu.driver.is_empty() {
                            "—".into()
                        } else {
                            gpu.driver.clone()
                        },
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("PCI 厂商 / 设备", "PCI vendor / device"),
                        format!("{} / {}", gpu.vendor_id, gpu.device_id),
                        true,
                    )),
            );
            if let Some(pct) = mem_pct {
                card = card.child(ratio_bar(pct / 100.0, theme::violet(), 6.));
            }
            content = content.child(card);
        }
        content
    }

    fn render_device_npu(&self) -> gpui::Div {
        let npus = &self.snapshot.devices.npus;
        let mut content = div().flex().flex_col().gap(px(14.)).w_full();
        if npus.is_empty() {
            return content.child(empty_state(
                "sparkles",
                theme::violet(),
                i18n::tr("未检测到 NPU", "No NPU detected"),
                i18n::tr(
                    "TuxLens 通过 /sys/class/accel 读取加速器信息。此设备没有暴露 NPU，或驱动未加载。",
                    "TuxLens reads accelerators from /sys/class/accel. This device has no exposed NPU or its driver is not loaded.",
                ),
            ));
        }
        for npu in npus {
            let color = theme::violet();
            let status = match npu.power_status.as_str() {
                "active" => i18n::tr("活动", "Active"),
                "suspended" => i18n::tr("已挂起", "Suspended"),
                "suspending" => i18n::tr("正在挂起", "Suspending"),
                "resuming" => i18n::tr("正在恢复", "Resuming"),
                "" => "—",
                other => other,
            };
            let card = panel_card()
                .child(card_heading(
                    "sparkles",
                    color,
                    npu.name.clone(),
                    Some(format!("{} · {}", npu.driver, npu.pci_slot)),
                ))
                .child(
                    div()
                        .grid()
                        .grid_cols(4)
                        .gap(px(10.))
                        .w_full()
                        .child(stat_tile(
                            i18n::tr("驱动", "Driver").into(),
                            if npu.driver.is_empty() {
                                "—".into()
                            } else {
                                npu.driver.clone()
                            },
                            String::new(),
                            color,
                        ))
                        .child(stat_tile(
                            i18n::tr("PCI 插槽", "PCI slot").into(),
                            if npu.pci_slot.is_empty() {
                                "—".into()
                            } else {
                                npu.pci_slot.clone()
                            },
                            String::new(),
                            theme::blue(),
                        ))
                        .child(stat_tile(
                            i18n::tr("PCI 设备 ID", "PCI ID").into(),
                            if npu.pci_id.is_empty() {
                                "—".into()
                            } else {
                                npu.pci_id.clone()
                            },
                            String::new(),
                            theme::amber(),
                        ))
                        .child(stat_tile(
                            i18n::tr("电源状态", "Power state").into(),
                            status.to_string(),
                            npu.runtime_suspended_ms
                                .map(|ms| {
                                    tf!(
                                        "累计挂起 {}",
                                        "suspended {} total",
                                        format_duration(ms / 1000)
                                    )
                                })
                                .unwrap_or_default(),
                            theme::lime(),
                        )),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(px(17.))
                        .text_color(theme::text_muted())
                        .child(i18n::tr(
                            "当前 NPU 驱动没有通过 sysfs 暴露使用率、显存或温度读数；这里显示设备、驱动与电源管理状态。",
                            "This NPU driver does not expose utilization, memory or temperature through sysfs; device, driver and power-management information is shown here.",
                        )),
                );
            content = content.child(card);
        }
        content
    }

    fn render_device_storage(&self) -> gpui::Div {
        let snap = &self.snapshot;
        let disks = &snap.devices.disks;
        let color = theme::sky();
        let hero = panel_card()
            .child(card_heading(
                "disk",
                color,
                i18n::tr("存储吞吐", "Storage Throughput").into(),
                Some(tf!(
                    "最近 {} 秒趋势",
                    "Last {} samples",
                    self.history.disk_read.len()
                )),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::amber())
                                    .child(tf!(
                                        "读 {}",
                                        "Read {}",
                                        format_rate(snap.disk_read_bps)
                                    )),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::violet())
                                    .child(tf!(
                                        "写 {}",
                                        "Write {}",
                                        format_rate(snap.disk_write_bps)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(110.))
                            .child(dual_line_chart(
                                self.history.disk_read.iter().copied().collect(),
                                self.history.disk_write.iter().copied().collect(),
                                theme::amber(),
                                theme::violet(),
                            )),
                    ),
            );
        let content = div().flex().flex_col().gap(px(14.)).w_full().child(hero);
        if disks.is_empty() {
            return content.child(empty_state(
                "disk",
                color,
                i18n::tr("未检测到存储设备", "No storage devices detected"),
                i18n::tr(
                    "TuxLens 通过 /sys/block 与 /proc/diskstats 读取块设备信息。",
                    "TuxLens reads block devices from /sys/block and /proc/diskstats.",
                ),
            ));
        }
        let mut grid = div().grid().grid_cols(2).gap(px(12.)).w_full();
        for disk in disks {
            let rotational = match disk.rotational {
                Some(true) => i18n::tr("机械硬盘", "HDD"),
                Some(false) => {
                    if disk.name.starts_with("nvme") {
                        "NVMe SSD"
                    } else {
                        i18n::tr("固态硬盘", "SSD")
                    }
                }
                None => i18n::tr("未知类型", "Unknown type"),
            };
            let mut badges = div().flex().items_center().gap(px(5.)).flex_wrap();
            badges = badges.child(
                div()
                    .h(px(21.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .bg(color.opacity(0.12))
                    .text_size(px(10.))
                    .text_color(color)
                    .child(rotational.to_string()),
            );
            if disk.is_virtual {
                badges = badges.child(
                    div()
                        .h(px(21.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .bg(theme::violet().opacity(0.12))
                        .text_size(px(10.))
                        .text_color(theme::violet())
                        .child(i18n::tr("虚拟设备", "Virtual")),
                );
            }
            if disk.removable {
                badges = badges.child(
                    div()
                        .h(px(21.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .bg(theme::amber().opacity(0.12))
                        .text_size(px(10.))
                        .text_color(theme::amber())
                        .child(i18n::tr("可移除", "Removable")),
                );
            }
            if disk.read_only {
                badges = badges.child(
                    div()
                        .h(px(21.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .rounded(px(6.))
                        .bg(theme::rose().opacity(0.12))
                        .text_size(px(10.))
                        .text_color(theme::rose())
                        .child(i18n::tr("只读", "Read-only")),
                );
            }
            let mut card = compact_card()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(icon_tile("disk", color, 30., 15.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::text())
                                        .truncate()
                                        .child(if disk.model.is_empty() {
                                            disk.name.clone()
                                        } else {
                                            disk.model.clone()
                                        }),
                                )
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.))
                                        .text_color(theme::text_muted())
                                        .child(format!("/dev/{}", disk.name)),
                                ),
                        )
                        .child(div().flex_1())
                        .child(badges),
                )
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap(px(8.))
                        .w_full()
                        .child(stat_tile(
                            i18n::tr("容量", "Capacity").into(),
                            format_bytes(disk.size_bytes),
                            String::new(),
                            color,
                        ))
                        .child(stat_tile(
                            i18n::tr("当前读取", "Reading").into(),
                            format_rate(disk.read_bps),
                            String::new(),
                            theme::amber(),
                        ))
                        .child(stat_tile(
                            i18n::tr("当前写入", "Writing").into(),
                            format_rate(disk.write_bps),
                            String::new(),
                            theme::violet(),
                        ))
                        .child(stat_tile(
                            i18n::tr("I/O 利用率", "I/O utilization").into(),
                            disk.busy_percent
                                .map(|busy| format!("{busy:.1}%"))
                                .unwrap_or_else(|| "—".into()),
                            i18n::tr("当前采样周期", "current sample window").into(),
                            match disk.busy_percent.unwrap_or(0.0) {
                                value if value >= 80.0 => theme::rose(),
                                value if value >= 50.0 => theme::amber(),
                                _ => color,
                            },
                        )),
                )
                .child(kv_row(
                    i18n::tr("累计读 / 写", "Total R / W"),
                    format!(
                        "{} / {}",
                        format_bytes_short(disk.read_total_bytes),
                        format_bytes_short(disk.write_total_bytes)
                    ),
                    true,
                ));
            if let Some(link) = &disk.link_speed {
                card = card.child(kv_row(
                    i18n::tr("链路速率", "Link speed"),
                    link.clone(),
                    true,
                ));
            }
            if disk.mount_points.is_empty() {
                if disk.is_virtual {
                    card = card.child(kv_row(
                        i18n::tr("挂载点", "Mount points"),
                        i18n::tr("未挂载", "Not mounted").into(),
                        false,
                    ));
                }
            } else {
                card = card.child(kv_row(
                    i18n::tr("挂载点", "Mount points"),
                    disk.mount_points.join(" · "),
                    true,
                ));
            }
            grid = grid.child(card);
        }
        content.child(grid)
    }

    fn render_device_network(&self) -> gpui::Div {
        let snap = &self.snapshot;
        let ifaces = &snap.devices.networks;
        let color = theme::net_rx();
        let hero = panel_card()
            .child(card_heading(
                "network",
                color,
                i18n::tr("网络吞吐", "Network Throughput").into(),
                Some(tf!(
                    "最近 {} 秒趋势 · 不含回环",
                    "Last {} samples · excluding loopback",
                    self.history.rx.len()
                )),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::net_rx())
                                    .child(format!("↓ {}", format_rate(snap.net_rx_bps))),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::net_tx())
                                    .child(format!("↑ {}", format_rate(snap.net_tx_bps))),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .h(px(110.))
                            .child(dual_line_chart(
                                self.history.rx.iter().copied().collect(),
                                self.history.tx.iter().copied().collect(),
                                theme::net_rx(),
                                theme::net_tx(),
                            )),
                    ),
            );
        let content = div().flex().flex_col().gap(px(14.)).w_full().child(hero);
        if ifaces.is_empty() {
            return content.child(empty_state(
                "network",
                color,
                i18n::tr("未检测到网络接口", "No network interfaces detected"),
                i18n::tr(
                    "TuxLens 通过 /sys/class/net 与 /proc/net/dev 读取网络接口。",
                    "TuxLens reads network interfaces from /sys/class/net and /proc/net/dev.",
                ),
            ));
        }
        let mut grid = div().grid().grid_cols(2).gap(px(12.)).w_full();
        for iface in ifaces {
            let kind_color = match iface.kind {
                NetKind::Ethernet => theme::blue(),
                NetKind::Wifi => theme::sky(),
                NetKind::Vpn => theme::violet(),
                NetKind::Bridge => theme::amber(),
                _ => theme::text_muted(),
            };
            let up = iface.is_up();
            let status_color = if up {
                theme::lime()
            } else {
                theme::text_faint()
            };
            let status_label = if up {
                i18n::tr("已连接", "Up")
            } else if iface.operstate.eq_ignore_ascii_case("down") {
                i18n::tr("未连接", "Down")
            } else if iface.operstate.is_empty() {
                i18n::tr("状态未知", "Unknown")
            } else {
                i18n::tr("未就绪", "Not ready")
            };
            let mut card = compact_card()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(icon_tile("network", kind_color, 30., 15.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::text())
                                        .child(iface.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(kind_color)
                                        .child(iface.kind.label()),
                                ),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(dot(status_color, 6.))
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(status_color)
                                        .child(status_label),
                                ),
                        ),
                )
                .child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap(px(8.))
                        .w_full()
                        .child(stat_tile(
                            i18n::tr("接收", "Receiving").into(),
                            format_rate(iface.rx_bps),
                            tf!("累计 {}", "total {}", format_bytes(iface.rx_bytes)),
                            theme::net_rx(),
                        ))
                        .child(stat_tile(
                            i18n::tr("发送", "Sending").into(),
                            format_rate(iface.tx_bps),
                            tf!("累计 {}", "total {}", format_bytes(iface.tx_bytes)),
                            theme::net_tx(),
                        ))
                        .child(stat_tile(
                            i18n::tr("链路速率", "Link speed").into(),
                            devices::format_speed_mbps(iface.speed_mbps)
                                .unwrap_or_else(|| "—".into()),
                            String::new(),
                            theme::text_dim(),
                        ))
                        .child(stat_tile(
                            i18n::tr("MTU", "MTU").into(),
                            if iface.mtu > 0 {
                                iface.mtu.to_string()
                            } else {
                                "—".into()
                            },
                            String::new(),
                            theme::text_dim(),
                        )),
                );
            card = card.child(kv_row(
                i18n::tr("硬件地址", "Hardware address"),
                if iface.mac.is_empty() {
                    "—".into()
                } else {
                    iface.mac.clone()
                },
                true,
            ));
            card = card.child(kv_row(
                i18n::tr("IP 地址", "IP addresses"),
                if iface.addresses.is_empty() {
                    "—".into()
                } else {
                    iface.addresses.join(" · ")
                },
                true,
            ));
            if iface.kind == NetKind::Wifi
                && (iface.wifi_signal_dbm.is_some()
                    || iface.wifi_link_quality.is_some()
                    || iface.wifi_noise_dbm.is_some())
            {
                let mut parts = Vec::new();
                if let Some(signal) = iface.wifi_signal_dbm {
                    parts.push(if i18n::is_zh() {
                        format!("信号 {signal:.0} dBm")
                    } else {
                        format!("signal {signal:.0} dBm")
                    });
                }
                if let Some(quality) = iface.wifi_link_quality {
                    parts.push(if i18n::is_zh() {
                        format!("链路质量 {quality:.0}")
                    } else {
                        format!("quality {quality:.0}")
                    });
                }
                if let Some(noise) = iface.wifi_noise_dbm {
                    parts.push(if i18n::is_zh() {
                        format!("噪声 {noise:.0} dBm")
                    } else {
                        format!("noise {noise:.0} dBm")
                    });
                }
                card = card.child(kv_row(
                    i18n::tr("无线信号", "Wireless signal"),
                    parts.join(" · "),
                    true,
                ));
            }
            grid = grid.child(card);
        }
        content.child(grid)
    }

    fn render_device_battery(&self, cx: &mut Context<Self>) -> gpui::Div {
        let _ = cx;
        let batteries = &self.snapshot.devices.batteries;
        let color = theme::lime();
        let mut content = div().flex().flex_col().gap(px(14.)).w_full();
        if batteries.is_empty() {
            return content.child(empty_state(
                "bolt",
                color,
                i18n::tr("未检测到电池", "No battery detected"),
                i18n::tr(
                    "此设备可能是台式机，或电池信息没有暴露在 /sys/class/power_supply 中。",
                    "This device may be a desktop, or its battery information is not exposed under /sys/class/power_supply.",
                ),
            ));
        }
        for battery in batteries {
            let capacity = battery.capacity.unwrap_or(0.0).clamp(0.0, 100.0);
            let status = battery_status_label(&battery.status);
            let status_color = match battery.status.to_ascii_lowercase().as_str() {
                "charging" | "full" => theme::accent(),
                "discharging" => theme::amber(),
                _ => theme::text_muted(),
            };
            let mut card = panel_card().child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_tile("bolt", color, 32., 16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(battery.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(
                                        battery
                                            .manufacturer
                                            .clone()
                                            .or_else(|| battery.model_name.clone())
                                            .unwrap_or_default(),
                                    ),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .h(px(24.))
                            .px(px(9.))
                            .rounded(px(7.))
                            .bg(status_color.opacity(0.12))
                            .text_size(px(10.5))
                            .text_color(status_color)
                            .child(dot(status_color, 5.))
                            .child(status),
                    ),
            );
            card = card.child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(32.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if capacity <= 15.0 {
                                        theme::rose()
                                    } else {
                                        color
                                    })
                                    .child(format!("{capacity:.0}%")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::text_muted())
                                    .child(match battery.time_remaining_secs {
                                        Some(secs) => tf!(
                                            "预计剩余 {}",
                                            "{} remaining",
                                            format_duration(secs)
                                        ),
                                        None => String::new(),
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(3.))
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::amber())
                                    .child(format_opt_watts(battery.power_w)),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(i18n::tr("当前功耗", "Power draw")),
                            ),
                    ),
            );
            card = card.child(ratio_bar(
                capacity / 100.0,
                if capacity <= 15.0 {
                    theme::rose()
                } else {
                    color
                },
                10.,
            ));
            let stats = div()
                .grid()
                .grid_cols(4)
                .gap(px(10.))
                .w_full()
                .child(stat_tile(
                    i18n::tr("健康度", "Health").into(),
                    battery
                        .health_percent
                        .map(|v| format!("{v:.1}%"))
                        .unwrap_or_else(|| "—".into()),
                    battery
                        .energy_full_wh
                        .map(|wh| {
                            format!(
                                "{} / {}",
                                format_wh(Some(wh)),
                                format_wh(battery.energy_design_wh)
                            )
                        })
                        .unwrap_or_default(),
                    if battery.health_percent.unwrap_or(100.0) < 80.0 {
                        theme::amber()
                    } else {
                        theme::accent()
                    },
                ))
                .child(stat_tile(
                    i18n::tr("充电循环", "Charge cycles").into(),
                    battery
                        .cycle_count
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "—".into()),
                    String::new(),
                    theme::text_dim(),
                ))
                .child(stat_tile(
                    i18n::tr("电池技术", "Technology").into(),
                    battery
                        .technology
                        .as_deref()
                        .map(battery_tech_label)
                        .unwrap_or_else(|| "—".into()),
                    String::new(),
                    theme::violet(),
                ))
                .child(stat_tile(
                    i18n::tr("温度", "Temperature").into(),
                    battery
                        .temperature_c
                        .map(|v| format!("{v:.1} °C"))
                        .unwrap_or_else(|| "—".into()),
                    String::new(),
                    theme::amber(),
                ));
            card = card.child(stats).child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(kv_row(
                        i18n::tr("当前电量", "Energy now"),
                        format_wh(battery.energy_now_wh),
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("满电容量", "Full charge"),
                        format_wh(battery.energy_full_wh),
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("设计容量", "Design capacity"),
                        format_wh(battery.energy_design_wh),
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("电压", "Voltage"),
                        battery
                            .voltage_v
                            .map(|v| format!("{v:.2} V"))
                            .unwrap_or_else(|| "—".into()),
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("电流", "Current"),
                        battery
                            .current_a
                            .map(|v| format!("{v:.2} A"))
                            .unwrap_or_else(|| "—".into()),
                        true,
                    ))
                    .child(kv_row(
                        i18n::tr("制造商", "Manufacturer"),
                        battery.manufacturer.clone().unwrap_or_else(|| "—".into()),
                        false,
                    ))
                    .child(kv_row(
                        i18n::tr("型号", "Model"),
                        battery.model_name.clone().unwrap_or_else(|| "—".into()),
                        false,
                    )),
            );
            content = content.child(card);
        }
        content
    }

    // -----------------------------------------------------------------------
    // Services page
    // -----------------------------------------------------------------------

    fn service_action_button(
        &self,
        cx: &mut Context<Self>,
        service: &ServiceInfo,
        action: ServiceAction,
    ) -> Stateful<gpui::Div> {
        let color = match action {
            ServiceAction::Start => theme::lime(),
            ServiceAction::Stop => theme::warning(),
            ServiceAction::Restart => theme::accent(),
            ServiceAction::Enable => theme::accent(),
            ServiceAction::Disable => theme::text_dim(),
        };
        let service_click = service.clone();
        div()
            .id(eid(
                "service-action",
                format!("{:?}-{}-{:?}", service.scope, service.name, action),
            ))
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(25.))
            .px(px(8.))
            .rounded(px(7.))
            .bg(color.opacity(0.10))
            .border_1()
            .border_color(color.opacity(0.25))
            .cursor_pointer()
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .hover(|style| {
                style
                    .bg(color.opacity(0.18))
                    .border_color(color.opacity(0.45))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_confirm_service(service_click.clone(), action, cx);
            }))
            .child(icon(action.icon(), 11., color))
            .child(action.label())
    }

    fn render_service_row(&self, service: &ServiceInfo, cx: &mut Context<Self>) -> gpui::Div {
        let (state_color, state_label) = if service.is_failed() {
            (theme::rose(), i18n::tr("失败", "Failed"))
        } else if service.is_running() {
            (theme::lime(), i18n::tr("运行中", "Running"))
        } else if service.is_active() {
            (theme::accent(), i18n::tr("已激活", "Active"))
        } else if service.active == "activating" || service.sub == "starting" {
            (theme::amber(), i18n::tr("切换中", "Changing"))
        } else {
            (theme::text_faint(), i18n::tr("未运行", "Inactive"))
        };
        let badge = |text: String, tint: Hsla| -> gpui::Div {
            div()
                .h(px(21.))
                .px(px(7.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .bg(tint.opacity(0.12))
                .text_size(px(10.))
                .text_color(tint)
                .child(text)
        };
        let enabled_color = if service.is_enabled() {
            theme::accent()
        } else {
            theme::text_muted()
        };
        let mut buttons = div().flex().items_center().gap(px(5.)).flex_wrap();
        if !service.is_active() && service.load != "masked" {
            buttons = buttons.child(self.service_action_button(cx, service, ServiceAction::Start));
        }
        if service.is_active() {
            buttons = buttons.child(self.service_action_button(cx, service, ServiceAction::Stop));
            buttons =
                buttons.child(self.service_action_button(cx, service, ServiceAction::Restart));
        }
        if service.can_enable() {
            buttons = buttons.child(self.service_action_button(cx, service, ServiceAction::Enable));
        }
        if service.can_disable() {
            buttons =
                buttons.child(self.service_action_button(cx, service, ServiceAction::Disable));
        }

        compact_card().child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(icon_tile("server", state_color, 30., 15.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .flex_wrap()
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::text())
                                        .child(service.name.clone()),
                                )
                                .child(badge(
                                    service.scope.label().to_string(),
                                    theme::text_muted(),
                                ))
                                .child(badge(state_label.to_string(), state_color))
                                .child(badge(
                                    service_enabled_label(&service.enabled),
                                    enabled_color,
                                )),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme::text_muted())
                                .truncate()
                                .child(if service.description.is_empty() {
                                    "—".to_string()
                                } else {
                                    service.description.clone()
                                }),
                        ),
                )
                .child(buttons),
        )
    }

    pub(super) fn render_services(&self, cx: &mut Context<Self>) -> AnyElement {
        let color = theme::violet();
        let manager = crate::services::detect_manager();
        let user_scope_available = manager
            .map(|manager| manager == ServiceManager::Systemd)
            .unwrap_or(true);
        let term = self.search.trim().to_lowercase();
        let filtered: Vec<&ServiceInfo> = self
            .services
            .iter()
            .filter(|service| {
                let scope_ok = match self.services_scope_filter {
                    1 => service.scope == ServiceScope::System,
                    2 => service.scope == ServiceScope::User,
                    _ => true,
                };
                let text_ok = term.is_empty()
                    || service.name.to_lowercase().contains(&term)
                    || service.description.to_lowercase().contains(&term);
                scope_ok && text_ok
            })
            .collect();
        let running = self
            .services
            .iter()
            .filter(|service| service.is_running())
            .count();
        let failed = self
            .services
            .iter()
            .filter(|service| service.is_failed())
            .count();

        let chip = |id: &'static str,
                    value: u8,
                    label: &'static str,
                    active: bool,
                    enabled: bool,
                    cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(27.))
                .px(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(if active {
                    color.opacity(0.5)
                } else {
                    theme::border()
                })
                .bg(if active {
                    color.opacity(0.14)
                } else {
                    theme::surface()
                })
                .text_size(px(11.))
                .text_color(if active { color } else { theme::text_dim() })
                .when(!enabled, |el| el.opacity(0.4))
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(|style| style.border_color(color.opacity(0.5)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.services_scope_filter = value;
                            cx.notify();
                        }))
                })
                .child(label)
        };

        let toolbar =
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .h(px(22.))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .rounded(px(6.))
                                .bg(color.opacity(0.12))
                                .text_size(px(10.5))
                                .text_color(color)
                                .child(manager.map(|manager| manager.label()).unwrap_or(i18n::tr(
                                    "未检测到服务管理器",
                                    "No service manager",
                                ))),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(theme::text_muted())
                                .child(tf!(
                                    "运行中 {} · 失败 {} · 共 {} 个",
                                    "{} running · {} failed · {} total",
                                    running,
                                    failed,
                                    self.services.len()
                                )),
                        )
                        .when(self.services_loading, |el| {
                            el.child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::accent())
                                    .child(i18n::tr("正在刷新…", "Refreshing…")),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(chip(
                            "services-scope-all",
                            0,
                            i18n::tr("全部", "All"),
                            self.services_scope_filter == 0,
                            true,
                            cx,
                        ))
                        .child(chip(
                            "services-scope-system",
                            1,
                            i18n::tr("系统", "System"),
                            self.services_scope_filter == 1,
                            true,
                            cx,
                        ))
                        .child(chip(
                            "services-scope-user",
                            2,
                            i18n::tr("用户", "User"),
                            self.services_scope_filter == 2,
                            user_scope_available,
                            cx,
                        ))
                        .child(
                            div()
                                .id("services-refresh")
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .h(px(27.))
                                .px(px(9.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(theme::border())
                                .bg(theme::surface())
                                .cursor_pointer()
                                .text_size(px(11.))
                                .text_color(theme::text_dim())
                                .hover(|style| {
                                    style
                                        .border_color(theme::border_strong())
                                        .text_color(theme::text())
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.refresh_services(cx)))
                                .child(icon("refresh", 12., theme::text_muted()))
                                .child(i18n::tr("刷新", "Refresh")),
                        ),
                );

        let body: AnyElement = if let Some(err) = &self.services_error {
            empty_state(
                "alert",
                theme::danger(),
                i18n::tr("无法读取系统服务", "Unable to read system services"),
                err,
            )
            .into_any_element()
        } else if self.services.is_empty() && self.services_loading {
            empty_state(
                "server",
                color,
                i18n::tr("正在加载系统服务…", "Loading system services…"),
                i18n::tr(
                    "首次打开服务页时读取 systemd / OpenRC 服务列表。",
                    "The systemd / OpenRC service list is read when the Services page is first opened.",
                ),
            )
            .into_any_element()
        } else if self.services.is_empty() {
            empty_state(
                "server",
                color,
                i18n::tr("未发现系统服务", "No system services found"),
                i18n::tr(
                    "TuxLens 通过 systemctl（systemd）或 rc-status（OpenRC）读取服务列表。",
                    "TuxLens reads the service list through systemctl (systemd) or rc-status (OpenRC).",
                ),
            )
            .into_any_element()
        } else if filtered.is_empty() {
            empty_state(
                "search",
                theme::text_muted(),
                i18n::tr("没有匹配的服务", "No matching services"),
                i18n::tr(
                    "修改顶部搜索框或切换范围筛选。",
                    "Adjust the search box or change the scope filter.",
                ),
            )
            .into_any_element()
        } else {
            let mut list = div().flex().flex_col().gap(px(8.));
            for service in filtered {
                list = list.child(self.render_service_row(service, cx));
            }
            list.into_any_element()
        };

        div()
            .id("services-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.services_scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(22.))
                    .pt(px(4.))
                    .pb(px(24.))
                    .child(toolbar)
                    .child(body),
            )
            .into_any_element()
    }
}

fn format_wh(value: Option<f64>) -> String {
    value
        .map(|v| format!("{v:.1} Wh"))
        .unwrap_or_else(|| "—".into())
}
