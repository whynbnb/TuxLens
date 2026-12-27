# TuxLens 内部原理与扩展指南

[English](internals.md) · **简体中文** · [功能与使用](features.zh-CN.md) · [返回 README](../README.zh-CN.md)

本文说明 TuxLens 的内部结构：数据如何从 `/proc` 流到界面、分组的数据模型与 JSON 结构、求值语义、如何新增规则类型或内置规则，以及如何使用 debug 截图钩子。

## 设计原则

1. **仅 Linux，指标采集不调用外部命令。** 所有指标和进程属性来自 `/proc`、`/sys`、`/etc/os-release` 或 libc；不调用 `ps`、`top`、`lsof`，也没有特权 Helper 守护进程。唯一的外部命令是发行版自带的 `systemctl`、`rc-status`、`rc-service` 与 `rc-update`，且只由按需打开的系统服务页在页面打开、刷新或执行已确认操作时于后台线程调用。
2. **分组逻辑与 UI 解耦。** 规则、条件树、引用和求值都位于 `src/model.rs`，不依赖 GPUI 类型，可以独立单元测试和扩展。
3. **所有分类共用一套求值引擎。** 内置分类、自定义动态分组、静态分组、分组引用和规则引用全部通过 `GroupEvaluator` 解析。
4. **默认实时。** 成员计数、规则预览和编辑器草稿预览每次都从最新快照重新计算，不保存陈旧计数器。
5. **只读采样，显式控制。** 指标采集从不修改系统。信号、Nice 与 CPU 亲和性只在用户显式点击并确认后，通过 libc 直接发送，且仅作用于同一用户的进程；服务的启动 / 停止 / 重启 / 启用 / 禁用同样只在确认后通过系统服务管理器执行。没有捆绑助手守护进程，也没有提权逻辑。
6. **运行期主题与本地化。** 颜色全部通过语义化的 `theme::*()` 令牌解析，由深色 / 浅色两套调色板驱动；界面文字统一走 `i18n::tr(zh, en)` / `tf!`。切换全局状态并通知窗口后，下一帧即可换色、换语言，无需重启。

## 项目结构

```text
src/
  main.rs              窗口入口、资源加载、图标、键位绑定、初始焦点
  model.rs             领域类型、规则、条件树、内置规则、求值器、搜索、本地化摘要与测试
  system.rs            Linux 采集器：/proc 解析、进程分类、速率差分与测试
  devices.rs           sysfs / proc 硬件采样：CPU 拓扑 / 频率 / 基础频率 / 缓存、风扇 / 温度、进程 / 线程 / 句柄计数、内存扩展字段、GPU、NPU、磁盘（含 I/O 利用率）、网络（含无线信号）、电池与测试
  apps.rs              .desktop 解析、Flatpak / systemd 应用识别与按应用分组、测试
  process_ctl.rs       libc 信号、Nice 值与 CPU 亲和性、测试
  store.rs             XDG 配置路径、分组 / 规则加载保存、加载清洗、示例分组与测试
  settings.rs          主题 / 语言偏好、settings.json 持久化、KDE/GTK/GNOME 与区域设置检测、SettingsController 与测试
  rules.rs             共享 RulesController（自定义规则持久化、引用计数、校验）与测试
  services.rs          systemd / OpenRC 服务列表、命令执行、确认操作辅助与解析测试
  settings_window.rs   独立分标签设置窗口（外观 / 语言 / 自定义规则、规则编辑器与类型选择叠加层、状态、错误提示、完成按钮与打开关于的版本信息）
  about.rs             独立关于窗口、版本 / 作者 / 许可常量、上游地址打开与复制、测试
  i18n.rs              运行期 Language（Zh/En）、tr(zh, en)、tf! 格式化宏与复数辅助
  text_input.rs        单行文本输入实体（基于 GPUI 官方 input 示例精简），随主题着色并支持更新占位文本
  theme.rs             深色 / 浅色调色板、Appearance 全局、语义化颜色令牌、预览、字体
  widgets.rs           图标、图标块、进度条、折线图、双线网络图、核心活跃条
  app.rs               应用状态、采样 / 轮询、服务轮询、顶栏、指标、精简视图、列表、总览、详情面板（含线程）、设置窗口句柄、快捷键
  app/modals.rs        分组编辑器（条件树 + 静态成员）、删除确认、信号确认、服务操作确认、进程选项、选项选择器、语言实时刷新
  app/monitor.rs       应用页与应用详情面板、硬件页面（处理器 / 内存 / 显卡 / NPU / 存储 / 网络 / 电池 / 散热）、系统服务页、进程 / 应用 / 服务操作按钮
assets/icons/*.svg     内嵌图标，通过 currentColor 着色
assets/tuxlens*.svg/png 应用图标（assets/tuxlens.png 为内嵌与打包使用的图标）
packaging/             me.whynbnb.tuxlens.desktop、AppStream 元数据、install.sh、发布 / 打包脚本与 arch/PKGBUILD
.github/workflows/     标签触发的发布流程（AppImage、.deb、pacman）
docs/                  双语手册（本文件 + features）与截图
```

## 数据流

```text
/proc ──► Collector::sample(detail_pid) ──► SystemSnapshot ──► mpsc channel ──► UI 轮询（每 160 ms）
             ▲                                  │                                  │
             │ 唤醒信号                         │ 只保留最新快照                    ▼
        刷新 / 选中进程 ───────────────────────┘                     rebuild_view()：成员关系、
                                                                      分类计数、搜索、排序、历史、
                                                                      编辑器预览
```

- 后台线程 `tuxlens-sampler` 持有带状态的 `Collector`。
- 每次采样读取系统计数器，与上一次采样做差分，调用 `DeviceSampler::sample(dt)` 获取硬件快照（CPU 扩展含风扇 / 缓存 / 进程 / 线程 / 句柄计数、GPU、NPU、磁盘、网络接口、电池），再通过 `mpsc` channel 把完整的 `SystemSnapshot` 发给 UI。
- 第一次采样立即发送（没有速率差值）；约 280 ms 后进行第二次采样，让 CPU 百分比尽快有值；之后每秒采样一次。
- UI 轮询是 GPUI 异步任务，每 160 ms 唤醒一次，清空 channel 并只保留最新快照。随后更新历史曲线（CPU、内存、负载、网络、磁盘、第一块 GPU 使用率）、重算所有分组与分类成员、重建筛选 / 排序后的行列表与按应用汇总行（`apps::build_app_groups`），并在分组或规则编辑器打开时刷新实时预览。
- `AppIndex::load()` 在启动时扫描一次 `.desktop` 文件（XDG 数据目录、Flatpak 导出、Snap 桌面目录）。应用行根据最新快照与当前搜索文本重建；名称、说明与标识符按语言分别保存，因此切换界面语言时无需重新扫描。
- 暂停时 UI 丢弃到达的快照，但采样线程继续运行，因此差分计数器保持有效，恢复后不会出现尖峰。
- 选中进程时会把 PID 写入共享的 `Arc<Mutex<Option<u32>>>` 并发送唤醒信号；下一次采样只针对该进程额外读取 `smaps_rollup`、统计 `/proc/PID/fd`，并读取 `/proc/PID/task/*/stat` 生成每线程 CPU 明细，避免每秒对所有进程做昂贵读取。切换选中 PID 时会清空线程 tick 缓存。
- 系统服务按需读取：`refresh_services()` 启动 `tuxlens-services` 线程执行 `services::load_services()`，并通过 `mpsc` channel 发送 `ServiceMessage`；`spawn_services_poller` 每 120 ms 轮询该 channel，更新缓存的服务列表、错误与加载状态。确认后的操作会启动 `tuxlens-service-action` 线程并发送 `ServiceMessage::Action` 结果，界面用 Toast 报告并自动刷新列表。服务页关闭时不会轮询任何内容。
- 精简视图只是主窗口的界面状态：采样、历史与服务保持运行，渲染树把侧栏 / 工作区替换为最小顶栏与 2×2 网格的现有指标卡。进入精简视图会请求 780 × 450 的窗口尺寸，退出时恢复保存的尺寸；Wayland 下合成器可能保持当前尺寸，此时精简面板居中显示。
- 点击刷新会发送唤醒信号；采样线程排空多余的唤醒信号后立即采样。
- `SettingsController` 是在主窗口之前创建的共享 GPUI `Entity`。它加载 `settings.json`、检测系统外观 / 区域设置、应用 `theme` 与 `i18n` 全局状态，并运行一个前台轮询任务（每 1.8 秒），让“跟随系统”持续响应桌面变化。主窗口、设置窗口与关于窗口都观察它。语言变化时主窗口标记 `language_dirty`，下一次渲染会更新输入框占位文本，并通过 `modals::refresh_language` 就地重建打开的选项选择器，同时保留其搜索内容。关于窗口显示两位界面版本（`about::VERSION`），通过 `xdg-open` 打开上游地址（失败时回退 `gio open`），并支持用 GPUI 剪贴板复制链接。
- `RulesController` 是在 `TuxLensApp::new` 中根据已加载状态创建的共享 GPUI `Entity`。它拥有持久化的用户规则以及主窗口分组的一份镜像（在分组保存、删除、加入进程后同步），让设置窗口的**自定义规则**标签页可以独立计算引用次数并写入 `groups.json`。规则变化会通知控制器；主窗口观察它、替换 `saved_rules`、重算成员关系并重绘。每次重建视图还会把最新进程列表镜像到 `Arc<Mutex<Vec<ProcessInfo>>>`，供设置窗口的规则编辑器显示当前快照预览，而无需共享采样线程。

## Linux 数据来源

| 数据 | 来源 |
| --- | --- |
| CPU 总计与每核时间 | `/proc/stat`（`cpu` 与 `cpuN` 行：user/nice/system/idle/iowait/irq/softirq/steal） |
| 系统进程 / 线程 / 句柄计数 | `/proc` 中的数字目录、`/proc/loadavg`（`/` 后的调度实体总数）、`/proc/sys/fs/file-nr`（已分配文件句柄） |
| 内存、缓存、Swap | `/proc/meminfo`（`MemTotal`、`MemAvailable`、`MemFree`、`Buffers`、`Cached`、`SReclaimable`、`Shmem`、`SwapTotal`、`SwapFree`） |
| 负载均值 | `/proc/loadavg` |
| 运行时间 / 启动时刻 | `/proc/uptime` |
| 网络吞吐 | `/proc/net/dev`（除 `lo` 外的全部网卡） |
| 磁盘吞吐 | `/proc/diskstats`（只统计物理整盘：`sdX`、`vdX`、`hdX`、`xvdX`、`nvmeXnY`、`mmcblkX`；排除分区、loop、dm、zram） |
| 进程 stat | `/proc/PID/stat`（comm、state、ppid、tty_nr、utime、stime、nice、threads、starttime、vsize、rss） |
| 进程内存 | `/proc/PID/statm`（virtual、resident、shared；private = resident − shared） |
| 可执行路径 | `/proc/PID/exe` 符号链接（不可读时为空） |
| 命令行 | `/proc/PID/cmdline`（NUL 分隔，用空格连接） |
| 运行用户 | `/proc/PID` 目录属主 UID；用户名从 `/etc/passwd` 解析 |
| Cgroup | `/proc/PID/cgroup`（cgroup v2 取 `0::/path`，否则回退到第一条层级路径） |
| 进程磁盘 I/O | `/proc/PID/io`（`read_bytes`、`write_bytes`，可选） |
| 选中进程详情 | `/proc/PID/smaps_rollup`（`Pss`、`SwapPss`）与 `/proc/PID/fd` 条目数 |
| 主机信息 | `gethostname` / `/etc/hostname`、`/etc/os-release`、`/proc/sys/kernel/osrelease`、`/proc/cpuinfo` |
| 时钟滴答 / 页大小 | `sysconf(_SC_CLK_TCK)`、`sysconf(_SC_PAGESIZE)` |
| CPU 拓扑、频率、温度、风扇、缓存 | `/proc/cpuinfo`（`physical id`、`core id`、flags）、`/sys/devices/system/cpu/cpu*/cpufreq/{scaling_cur_freq,cpuinfo_max_freq,base_frequency}`、`/sys/devices/system/cpu/cpu0/cache/index*/{level,type,size}`、`/sys/class/hwmon/hwmon*/{name,temp*_input,temp*_label,fan*_input,fan*_label}` |
| 内存扩展字段 | `/proc/meminfo`（`Buffers`、`Shmem`、`Slab`、`SReclaimable`、`SwapCached`、`Dirty`、`Writeback`、`AnonPages`） |
| 显卡 | `/sys/class/drm/card*/device/{uevent,gpu_busy_percent,mem_info_vram_*,mem_info_gtt_*,pp_dpm_mclk}` 与驱动符号链接、`device/hwmon/*/{temp1_input,power1_average,power1_input,power1_cap,freq1_input}`，可选 `/proc/driver/nvidia/gpus/*/information` 读取 NVIDIA 型号 |
| NPU | `/sys/class/accel/accel*/device/{uevent,power/runtime_status,power/runtime_suspended_time}` |
| 每设备磁盘详情 | `/sys/block/*/{size,removable,ro,queue/rotational,stat,device/model,device/device/current_link_speed}`、`/proc/mounts`；`stat` 第 10 个字段（`io_ticks`）用于计算采样周期的 I/O 利用率 |
| 每接口网络详情 | `/sys/class/net/*/{operstate,speed,address,mtu,type,wireless,bridge,device}`、`/proc/net/dev`、`/proc/net/wireless`（Wi-Fi 链路质量 / 信号 / 噪声）、`getifaddrs`（IPv4/IPv6） |
| 电池 | `/sys/class/power_supply/*` 中 `type=Battery`（`capacity`、`status`、`power_now` 或 `current_now × voltage_now`、`energy_*` / `charge_* × voltage_now`、`temp`、`cycle_count`、`technology`、制造商 / 型号） |
| 应用 | `$XDG_DATA_HOME/applications`、`$XDG_DATA_DIRS/*/applications`、Flatpak 导出目录与 `/var/lib/snapd/desktop/applications` 下的 `.desktop`；systemd cgroup / `flatpak run` 中的 Flatpak ID；systemd `app-*.scope` cgroup |
| 每线程详情（选中进程） | `/proc/PID/task/*/stat`（comm、state、utime、stime、nice、priority、starttime） |
| 进程控制 | 通过 libc 调用 `kill(2)`、`setpriority(PRIO_PROCESS)`、`sched_getaffinity` / `sched_setaffinity` |
| 系统服务 | `systemctl [--user] list-units\|list-unit-files\|start\|stop\|restart\|enable\|disable`、`rc-status --all`、`rc-service`、`rc-update`（在后台线程执行），通过 `/etc/runlevels` 判断 OpenRC 启用状态 |

进程 CPU 百分比公式为 `进程 tick 差值 / 全部 CPU tick 差值 × 逻辑核数 × 100`，因此 100% 表示一个逻辑核满载。每线程百分比在选中进程时按同一公式作用于 `/proc/PID/task/TID/stat`。通过比较 `starttime` 识别 PID 复用；启动时间不一致时重置差值。进程磁盘速率 = 字节差值 / 两次采样的实际时间间隔；设备 I/O 利用率 = `io_ticks` 差值 / 采样间隔毫秒数。

## 数据模型与 JSON 结构

分组 / 规则状态文件：`$XDG_CONFIG_HOME/tuxlens/groups.json`，未设置时为 `~/.config/tuxlens/groups.json`。保存采用原子写入：先写 `.tmp` 文件再重命名。外观与语言偏好独立保存在 `settings.json`（见 [设置文件](#设置文件)）。

顶层文档（`PersistedState`）：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `version` | 数字 | 当前为 `1` |
| `groups` | `ProcessGroup` 数组 | 按侧栏顺序保存的自定义分组 |
| `savedRules` | `SavedRule` 数组 | 仅自定义规则；内置规则编译在程序内 |

`ProcessGroup`：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `id` | UUID 字符串 | 唯一；手动编辑产生重复时加载清洗会去重 |
| `name` | 字符串 | 空名称规范化为 `未命名分组` |
| `icon` | 字符串 | `bolt`、`code`、`globe`、`cube`、`terminal`、`leaf`、`star`、`layers` 之一 |
| `isDynamic` | 布尔 | `true` 为条件树，`false` 为静态成员 |
| `includeChildren` | 布尔 | 默认 `true`，把直接命中的进程及其所有后代计入 |
| `members` | `{ id, name, path }` 数组 | 静态分组成员。`id` 为 `exe:<绝对路径>` 或 `name:<小写名称>` |
| `condition` | `ConditionNode` | 条件树根节点；动态分组会规范化为 `group` 节点 |

`ConditionNode` 是扁平对象：包含 `id`、可选的 `negated`（默认 `false`）以及带标签的 `node` 字段：

| `node` | 额外字段 | 含义 |
| --- | --- | --- |
| `"group"` | `combinator`: `"any"` \| `"all"`，`children`: `ConditionNode[]` | 条件组 |
| `"rule"` | `rule`: `{ kind, value }` | 直接规则叶子 |
| `"ruleRef"` | `ruleId`: UUID 字符串 | 引用内置或自定义规则 |
| `"groupRef"` | `groupId`: UUID 字符串 | 引用另一个自定义分组 |

`SavedRule`：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `id` | UUID 字符串 | 自定义规则不得复用内置 ID（加载时丢弃） |
| `name` | 字符串 | 显示名称 |
| `isBuiltin` | 布尔 | 落盘的自定义规则恒为 `false` |
| `detail` | 字符串 | 内置规则说明；自定义规则为空 |
| `content` | `{ "type": "rule", "rule": { kind, value } }` | 界面创建自定义规则时唯一使用的形式 |
| `content`（内置） | `{ "type": "condition", "condition": ConditionNode }` | 内置分类等组合条件定义 |

### 完整示例

```jsonc
// ~/.config/tuxlens/groups.json —— 节选；建议先在界面里创建分组，再查看实际文件作为完整参考。
{
  "version": 1,
  "groups": [
    {
      "id": "b1e6a1f0-1111-4111-8111-111111111111",
      "name": "容器与高负载应用",
      "icon": "cube",
      "isDynamic": true,
      "includeChildren": true,
      "members": [],
      "condition": {
        "id": "a3c1f1f0-2222-4222-8222-222222222222",
        "negated": false,
        "node": "group",
        "combinator": "any",
        "children": [
          {
            "id": "c0000001-3333-4333-8333-333333333333",
            "negated": false,
            "node": "ruleRef",
            "ruleId": "7475786c-0000-4000-8000-000000000107"
          },
          {
            "id": "c0000002-4444-4444-8444-444444444444",
            "negated": false,
            "node": "group",
            "combinator": "all",
            "children": [
              {
                "id": "c0000003-5555-4555-8555-555555555555",
                "negated": false,
                "node": "rule",
                "rule": { "kind": "processKind", "value": "desktop" }
              },
              {
                "id": "c0000004-6666-4666-8666-666666666666",
                "negated": true,
                "node": "rule",
                "rule": { "kind": "nameContains", "value": "kwin" }
              }
            ]
          }
        ]
      }
    }
  ],
  "savedRules": [
    {
      "id": "d0000001-7777-4777-8777-777777777777",
      "name": "Firefox 家族",
      "isBuiltin": false,
      "detail": "",
      "content": {
        "type": "rule",
        "rule": { "kind": "namePattern", "value": "*firefox*" }
      }
    }
  ]
}
```

上面的分组含义是：*容器内进程，或者名称不包含 `kwin` 的桌面应用*。规则 ID `7475786c-0000-4000-8000-000000000107` 对应内置的 **容器内进程** 规则。手动修改文件后重启 TuxLens，界面会在下次启动时加载。

### 加载清洗与初始数据

- 若 `groups.json` 不存在，会在内存中构造四个示例分组（见 [功能文档 § 持久化](features.zh-CN.md#15-持久化)），首次保存后才写入文件。
- 加载时会规范化分组：根条件不是 `group` 就包一层；空名称、空图标补默认值；丢弃重复的分组 ID 与规则 ID。
- 任何与内置 ID 冲突的自定义规则都会被丢弃，内置规则始终优先。
- JSON 损坏时记录日志并保留原文件，本次运行以空分组与空规则启动。

### 设置文件

偏好文件：`$XDG_CONFIG_HOME/tuxlens/settings.json`（未设置时为 `~/.config/tuxlens/settings.json`），通过 `settings.json.tmp` 原子写入后重命名。

| 字段 | 类型 | 取值 | 默认值 |
| --- | --- | --- | --- |
| `version` | 数字 | 当前为 `1` | `1` |
| `theme` | 字符串 | `"system"`、`"dark"`、`"light"` | `"system"` |
| `language` | 字符串 | `"system"`、`"zh-CN"`、`"en"`（同时接受 `zh`/`chinese`、`en-US`/`english` 别名） | `"system"` |
| `autoHideUnavailable` | 布尔 | 隐藏没有对应硬件 / 服务管理器的侧栏页面（电池、GPU、NPU、存储设备、网络、散热、系统服务） | `true` |

```json
{
  "version": 1,
  "theme": "system",
  "language": "system",
  "autoHideUnavailable": true
}
```

- 缺失字段由 `Settings::default()` 补齐，未知字段忽略。JSON 损坏时记录日志并改用默认值，在下一次修改偏好前不改动原文件。
- `SettingsController::set_theme` / `set_language` / `set_auto_hide_unavailable` 会更新内存中的偏好，原子落盘，记录保存错误供设置窗口显示，然后通知观察者。主题与语言 setter 还会调用 `theme::set_appearance` / `i18n::set_language`。仅主题变化时只是重绘；语言变化时还会在主窗口标记 `language_dirty`，下一次渲染重建占位文本与选择器。主窗口把 `auto_hide_unavailable` 镜像到 `TuxLensApp::auto_hide_pages`；`device_page_available()` 过滤侧栏硬件列表（电池 / GPU / NPU 在设备列表为空时隐藏，存储 / 网络无设备时隐藏，散热既无风扇也无温度传感器时隐藏），`services_page_available()` 在未检测到 systemd / OpenRC 时隐藏系统服务。`rebuild_view()` 会调用 `ensure_available_view()`，当前页面刚被隐藏时回退到处理器页或进程列表；关闭该偏好后所有页面立即恢复显示。
- 系统检测（`settings.rs`）：KDE / Plasma 使用 `kdeglobals` 中 `[Colors:Window] BackgroundNormal` 的感知亮度（没有时看 `ColorScheme` 名称）；其他桌面依次探测 `GTK_THEME`、GTK 3/4 `settings.ini`、GNOME `GSettings`（先 `color-scheme` 再 `gtk-theme`）、KDE 配置和 `COLORFGBG`。区域设置遵循 GNU gettext 优先级（`LC_ALL`、`LC_MESSAGES`、`LANG`、`LANGUAGE`）；没有任何区域变量时读取 `plasma-localerc`、`/etc/locale.conf`、`/etc/default/locale`。`zh*` 解析为中文，`en*`/`C`/`POSIX` 解析为英文，不支持的语言回退英文。完全没有主题线索时沿用最初的深色调色板。
- 选择 **跟随系统** 时，轮询任务调用 `refresh_system`；检测到的主题或语言变化后更新缓存的系统值、重新应用运行期全局状态并通知观察者。显式选择深色 / 浅色 / 中文 / 英文时不会跟随系统变化，但仍会刷新“跟随系统”卡片的当前值说明。
- 内置内容不持久化具体语言：`builtin_rules()` 每次调用都重新构造 `Vec<SavedRule>`，因此内置规则名称、说明和条件摘要跟随当前语言。`Choice` 标签同时保存中英文，`RuleKind` / `ProcessKind` / `ProcessCategory` 的标签通过 `tr` 解析。用户创建的分组、规则与成员名称属于数据，不做改写。示例分组按“不存在分组文件”时的当前语言生成。

新增界面文案时：静态文本用 `i18n::tr("中文", "English")`，带格式文本用 `tf!("中文 {value}", "English {value}")`（中英文分支必须使用相同参数），英文复数用 `i18n::plural(n, "process", "processes")`。测试默认语言是中文，请保持中文分支在前。

## 求值语义

实现位于 `src/model.rs::GroupEvaluator`。

1. **直接规则叶子**：由 `rule_matches(&ProcessInfo, &GroupRule)` 求值。需要值但值为空的规则是**真空条件**（vacuous）。
2. **真空条件**：条件组组合前会过滤掉真空子节点。规则需要值且去除空白后为空即真空；`ruleRef` 在规则不存在、规则本身真空或组合条件真空时真空（带已访问规则保护）；`groupRef` 在目标分组不存在时真空（即使被取反）；`group` 的所有子节点都真空时真空。因此缺失或真空的规则 / 分组引用**不会**让取反节点变成“匹配全部”。
3. **条件组**：过滤真空子节点后，`any` 至少一个有效子节点为真即为真，`all` 所有有效子节点为真才为真。若没有有效子节点，条件组为假，**并且忽略它自身的取反**——取反的空条件组仍然什么都不匹配。
4. **取反**：非空节点对组合结果取反；叶子取反与条件组取反共用 `negated` 标记。
5. **规则引用**：从 `builtin_rules() + 自定义规则` 实时解析。已访问规则集合用于阻断组合规则之间的循环引用（循环分支为假）。
6. **分组引用**：`membership(groupId)` 递归解析，并用已访问分组集合阻断直接或间接循环（再次进入正在计算的分组返回空集合）。同一次求值内复用已缓存的成员集合。
7. **直接成员**：动态分组命中所有直接求值为真的进程；静态分组在进程的任一标识键（`exe:<路径>` 和/或 `name:<小写名称>`）等于某个成员 ID 时命中。
8. **后代展开**：若 `includeChildren` 为真，直接命中的 PID 集合会沿当前快照的 PPID→子进程映射做 BFS 展开；动态分组和静态分组都适用。
9. **显式排除**：只有真正表示“排除”的取反节点才进入硬排除集合：
   - 根节点自身被取反时（按去掉取反后的正向形式求值）；
   - `all` 组下的取反子节点（递归）。
   `any` 组下的取反子节点属于正向包含（`A OR NOT B`），不会硬排除。最终成员 = `展开后的直接命中 − 排除集合`，因此被排除的进程即使作为后代被展开拉入，也会被移除。
10. **内置分类**：每个内置分类构造一个以分类内置规则 ID 为键、使用该规则条件的合成分组，由同一个 `GroupEvaluator` 计算成员，且不做后代展开。
11. **向动态分组添加进程**（`ProcessGroup::add_process`）：
    - 新叶子为 `名称包含 <进程名>`（进程名为空时改用 `可执行路径包含 <exe>`）；
    - 根节点非取反且为 `any` 时：若根的直接子节点中已有相同的非取反规则，则返回 `false`，否则追加；
    - 根节点为 `all` 或被取反时：无论旧树内是否已有相同文本的规则，都把旧条件树和新叶子包进一个新的非取反 `any` 组，保证添加后该进程一定命中；
    - 静态分组在标识不存在时追加该进程的可执行文件标识。

### 复杂度

每个快照中每个分组的成员集合只计算一次并缓存。每次规则树遍历对每个进程是节点数的线性复杂度，后代展开对进程数线性。几十个分组、数百个进程的规模下，重算远小于帧预算，并且成员计算从不在绘制阶段进行。

## 内置规则目录与 ID

ID 由 `Uuid::from_u128(0x7475786c_0000_4000_8000_000000000000 + index)` 生成；一旦发布就不能更改，因为已保存的分组会引用它们。

| Index | 十六进制后缀 | 常量 | 规则 |
| --- | --- | --- | --- |
| 1 | `…0001` | `RULE_CAT_SYSTEM` | 系统核心（组合条件） |
| 2 | `…0002` | `RULE_CAT_DESKTOP` | 桌面应用（组合条件） |
| 3 | `…0003` | `RULE_CAT_SERVICE` | 用户服务（组合条件） |
| 4 | `…0004` | `RULE_CAT_OTHER` | 其他进程（组合条件） |
| 0x101 | `…0101` | `RULE_KERNEL` | 内核线程 |
| 0x102 | `…0102` | `RULE_SYSTEM` | 系统服务 |
| 0x103 | `…0103` | `RULE_DESKTOP` | 桌面应用进程 |
| 0x104 | `…0104` | `RULE_SERVICE` | 用户后台服务 |
| 0x105 | `…0105` | `RULE_OTHER` | 终端与其他进程 |
| 0x106 | `…0106` | `RULE_FLATPAK` | Flatpak 应用 |
| 0x107 | `…0107` | `RULE_CONTAINER` | 容器内进程 |
| 0x108 | `…0108` | `RULE_SYSTEMD` | systemd 服务 |
| 0x109 | `…0109` | `RULE_TTY` | 终端会话 |
| 0x10a | `…010a` | `RULE_PATH_EMPTY` | 无可执行路径 |
| 0x10b | `…010b` | `RULE_HIGH_CPU` | 高 CPU 占用（≥ 10%） |
| 0x10c | `…010c` | `RULE_HIGH_MEM` | 大内存占用（≥ 1024 MB） |
| 0x10d | `…010d` | `RULE_MANY_THREADS` | 多线程进程（≥ 16） |

所有 ID 共享前缀 `7475786c-0000-4000-8000-000000000` 加表中的四位后缀（例如 `7475786c-0000-4000-8000-000000000107`）。完整名称与说明见 [功能文档 § 内置规则一览](features.zh-CN.md#7-内置规则一览17-条)。

## 扩展 TuxLens

### 新增规则类型

假设要添加一条“监听 TCP 端口”规则（`Listening`）：

1. **模型枚举与注册表** — 在 `src/model.rs` 中：
   - 在 `RuleKind` 与 `RuleKind::ALL` 中加入 `Listening`（决定选择器顺序）；
   - 在 `RuleKind::id`（`"listening"`）、`group`（“Linux 特性”）、`title`、`description`、`value_mode`（`ValueMode::Number`）、`placeholder`、`default_value` 中补分支；
   - 如通用数字描述不够清晰，在 `describe_rule` 中补专门描述。
2. **匹配逻辑** — 在 `rule_matches(process, rule)` 中加入分支。
3. **界面装饰** — 在 `src/app/modals.rs` 的 `rule_kind_icon` / `rule_kind_color` 中补图标与颜色（只影响编辑器与选择器）。
4. **如需新数据** — 在 `src/model.rs` 的 `ProcessInfo` 中加入字段，在 `src/system.rs::Collector::read_process` 中读取并填入（例如结合 `/proc/net/tcp*` 与 `/proc/PID/fd`），更新 `model::tests::proc` 等测试夹具与 `system::tests`，并在新的匹配分支中读取该字段。
5. **测试** — 在 `every_rule_kind_matches_expected_process_fields` 中补充正反断言；如有新数据源，再补解析测试。运行 `cargo test` 与 `cargo check`（项目保持零 warning）。

条件树、求值器、JSON 结构、分组编辑器和选择器都是对 `RuleKind` 泛化的，无需修改。

### 添加内置规则

在 `src/model.rs::builtin_rules()` 中：

- 单条件规则添加一条 `leaf_builtin(id, name, detail, kind, value)`；
- 组合规则添加一条 `builtin_rule(id, name, detail, SavedRuleContent::Condition { condition })`；
- 使用下一个未占用的 index（例如 `0x10e`）定义新的稳定常量，并更新上面的表格；
- 如果要作为新的内置分类，还需要修改 `ProcessCategory` / `ProcessCategory::ALL`、`category_rule_id`、`category_condition`、内置分类定义、侧栏与分组总览。

### 为最终用户添加分类

不需要写代码：在界面里新建分组、组合条件并保存即可。手动编辑 JSON 时，可按上面的示例复制分组结构后重启 TuxLens；分组 ID 只需是唯一合法 UUID，节点 ID 只需在所属树内唯一。

### 示例分组

`src/model.rs::starter_groups()` 构造“状态文件不存在”时载入内存的示例。修改它即可改变新用户首次启动看到的内容；已有用户不受影响，因为他们的状态文件已存在。

## 开发与截图

```bash
cargo run                     # debug 构建
cargo test                    # 52 个单元测试
cargo check                   # 无 warning
cargo build --release         # 优化构建：target/release/tuxlens
./packaging/install.sh        # 构建并安装到当前用户
./packaging/build-release.sh  # 在 dist/ 生成 AppImage + .deb + pacman 包
```

### 打包与桌面集成

- **应用 ID。** `APP_ID = "me.whynbnb.tuxlens"`（`src/main.rs`）会作为 `app_id` 传给所有 GPUI 窗口（主窗口、设置、关于）。GPUI 将其映射为 Wayland `xdg_toplevel.set_app_id` 与 X11 `WM_CLASS`（instance 与 class）。同一个字符串还用于桌面文件名（`packaging/me.whynbnb.tuxlens.desktop`）、其 `StartupWMClass` / `Icon`、hicolor 图标（`me.whynbnb.tuxlens.png`）与 AppStream 组件（`packaging/me.whynbnb.tuxlens.metainfo.xml`）。因此 KDE / GNOME 能把主窗口与设置窗口归到同一应用，并正确解析启动器图标。可执行文件仍名为 `tuxlens`（`Exec=tuxlens`），配置目录仍为 `~/.config/tuxlens`。
- **统一安装内容。** 各格式都会安装同一棵目录树：`/usr/bin/tuxlens`、`/usr/share/applications/me.whynbnb.tuxlens.desktop`、`/usr/share/icons/hicolor/256x256/apps/me.whynbnb.tuxlens.png`、`/usr/share/metainfo/me.whynbnb.tuxlens.metainfo.xml` 与 `/usr/share/licenses/me.whynbnb.tuxlens/LICENSE`（见 `packaging/common.sh` 中的 `stage_common_tree`）。面向当前用户的 `install.sh` 会把对应文件安装到 `~/.local`，并清理旧版本遗留的 `tuxlens.desktop` / `tuxlens.png`。
- **构建格式。** `packaging/build-release.sh [--formats appimage,deb,pacman] [--skip-build]` 先执行一次 `cargo build --release --locked`，再调用：
  - `build-appimage.sh` — 组装 `TuxLens.AppDir`（根目录桌面文件、图标、`.DirIcon`、`AppRun -> usr/bin/tuxlens`），并调用 `appimagetool`（不存在时自动下载到 `target/tools/appimagetool-<arch>.AppImage`，使用 `--appimage-extract-and-run` 运行，因此不需要 FUSE）生成 `dist/me.whynbnb.tuxlens-<版本>-<架构>.AppImage`。
  - `build-deb.sh` — 准备安装内容、`DEBIAN/control`、`md5sums`、`postinst` / `postrm`（刷新桌面、图标与 AppStream 缓存）以及 `/usr/share/doc/me.whynbnb.tuxlens/copyright`；优先用 `dpkg-deb --root-owner-group` 打包，否则用 `ar` 生成包含 `debian-binary`、`control.tar.xz` 与 `data.tar.xz` 的归档。输出：`dist/me.whynbnb.tuxlens_<版本>-<rel>_<架构>.deb`。
  - `build-pacman.sh` — 把安装内容放到 `packaging/arch/PKGBUILD` 旁，替换 `pkgver` / `pkgrel` / `arch`，以普通用户身份运行 `makepkg --force --noconfirm --cleanbuild` 并设置 `PKGDEST=dist`。输出：`dist/me.whynbnb.tuxlens-<版本>-<rel>-<架构>.pkg.tar.zst`。运行时依赖为 `glibc`、`gcc-libs`、`libxcb`、`libxkbcommon`、`libxkbcommon-x11`、`libglvnd`、`vulkan-icd-loader` 与 `wayland`；该包 `provides` / `conflicts` `tuxlens`。
  - 脚本最后写入 `dist/SHA256SUMS`。可用环境变量 `VERSION`、`PKGREL` 覆盖 `Cargo.toml` 中的版本与打包修订号（默认 `1`）。升级版本时请同步 `Cargo.toml` 版本、`packaging/me.whynbnb.tuxlens.metainfo.xml` 的 `<release>` 条目以及 `packaging/arch/PKGBUILD` 的默认值。
- **CI 流程。** `.github/workflows/release.yml` 由 `v*` 标签触发：Ubuntu 24.04 任务校验桌面文件与 AppStream 元数据后构建 AppImage 和 `.deb`；`archlinux:base-devel` 容器任务以非 root 用户构建 pacman 包；最终任务合并两组产物、重新生成 `SHA256SUMS` 并上传到 GitHub Release。在 Ubuntu 而不是 Arch 上构建 `.deb` / AppImage，可使它们的 glibc 需求保持在 runner 的基线版本。
测试覆盖：通配符匹配、后代展开、硬排除、`OR` 下取反的正向包含、分组引用与循环、规则库引用与实时同步、内置分类、静态分组、加入进程语义（包括取反根下重复叶子）、空条件组 / 取反空组、失效引用、搜索语法与大小解析、JSON 往返（包括节点引用字段的 camelCase）、持久化清洗、设置序列化与偏好解析、KDE/GTK 主题检测与区域语言回退、`/proc` stat 解析（含优先级）、CPU 差分、磁盘过滤、分类示例、meminfo 解析与内存扩展字段、CPU 拓扑解析、缓存大小 / loadavg / 无线信号解析、GPU DPM 频率解析、网络类型分类、`.desktop` 解析、Flatpak / cgroup ID 提取、应用分组与过滤、自身 CPU 亲和性读取、对子进程真实发送 SIGSTOP / SIGCONT / SIGTERM，关于版本 / 上游地址与 `Cargo.toml` 的一致性，规则值校验，以及 systemd unit / unit-file / OpenRC `rc-status` 解析与服务状态辅助函数。

### Debug 演示钩子

Debug 构建（`debug_assertions`）支持环境变量 `TUXLENS_DEMO`，在启动时打开指定界面状态并添加内存中的演示规则 / 分组，用于截图。发布构建会把这些代码全部裁掉（`strings target/release/tuxlens | grep TUXLENS_DEMO` 为空）。

| 取值 | 效果 |
| --- | --- |
| `overview` | 打开分组总览页并关闭详情面板 |
| `edit-group` | 添加内存中的嵌套分组“桌面重负载”（桌面应用或非 kwin 高 CPU 或 Firefox 规则引用）并打开编辑器 |
| `picker` | 打开上述编辑器并打开条件类型选择器 |
| `new-group` | 打开空的新建动态分组编辑器 |
| `new-static` | 打开并切换到静态成员模式的分组编辑器 |
| `delete` | 打开第一个分组的删除确认框 |
| `rule-library` | 添加两条内存示例规则并打开设置的**自定义规则**标签页 |
| `edit-rule` | 添加示例规则并打开设置内“Firefox 家族”的规则编辑器 |
| `new-rule` | 添加示例规则并打开设置内的空白规则编辑器 |
| `settings` | 打开独立设置窗口 |
| `about` | 打开独立关于窗口 |
| `apps` | 打开应用页 |
| `app-detail` | 打开应用页并在首次快照后选中第一个列出的应用 |
| `cpu`、`memory`、`gpu`、`npu`、`storage`、`network`、`battery`、`cooling`（或 `fans`） | 打开对应硬件页面 |
| `services` | 打开系统服务页并开始加载真实的 systemd / OpenRC 服务列表 |
| `compact` | 进入精简视图（用于在源码构建中截取精简面板） |
| `select` | 首次快照后自动选中名称匹配的运行中进程（见下文） |
| `process-options` | 选中进程（通过 `TUXLENS_SELECT`）并打开进程选项对话框 |
| `signal` | 选中进程（通过 `TUXLENS_SELECT`）并打开“结束进程”确认框（不会确认执行） |

`select` 配合 `TUXLENS_SELECT=<子串>`（默认 `firefox`）选择名称包含该子串、RSS 最大的非内核进程；配合 `TUXLENS_DEMO_SCROLL=<像素>` 可滚动详情面板用于截图。与 `TUXLENS_DEMO=...` 配合使用时，Debug 构建还支持 `TUXLENS_DEMO_SWITCH=en-light|en-dark|zh-light|zh-dark`：启动 1.5 秒后通过设置控制器切换语言与主题，同时保留当前演示界面状态（例如打开的选择器或设置窗口），用于验证实时换肤 / 换语言与选择器重建。演示数据不会自动落盘；如果从演示编辑器保存则会写入，建议实验时使用临时的 `XDG_CONFIG_HOME`。（`TUXLENS_DEMO_SWITCH` 会把模拟偏好写入 `settings.json`。）

`docs/` 中的截图由上述钩子在 KDE Wayland 下生成。`main.png`、`overview.png`、`editor.png`、`rules.png`、`rule-editor.png`、`apps.png`、`cpu.png`、`gpu.png`、`storage.png`、`network.png`、`services.png`、`cooling.png`、`compact.png`、`about.png` 为中文深色主题；`settings.png` 与 `main-en-light.png` 为英文浅色主题，并以活动窗口方式截取。中英文档共用同一组截图。

## 设计取舍与边界

- **为什么暂停时仍继续采样？** 暂停只冻结视图。采样线程继续读取 `/proc`，使上一次 tick / 字节计数器接近当前时刻；否则长时间暂停后恢复时，CPU 与 I/O 差值会按整个暂停区间平均。
- **为什么 PSS / FD 只针对选中进程？** `smaps_rollup` 与 `/proc/PID/fd` 相对昂贵且常受限，每秒对数百个进程执行既浪费又会制造噪声。详情面板在选中进程后的下一次唤醒时采样对应 PID。
- **为什么用 `read_bytes` / `write_bytes`？** 它们反映真实存储 I/O，而不是页缓存读取，更符合用户对进程“磁盘 I/O”的预期；读取其它用户的进程时可能不可用。
- **为什么进程类型用启发式？** Linux 没有统一的“GUI 应用”标志，systemd cgroup 作用域和控制终端提供了跨桌面的可用信号。类型只是规则的一个取值，用户可以随时用直接规则覆盖。
- **为什么失效引用视为真空？** 若把缺失的分组引用当成明确条件，删除分组后 `NOT (已删除分组)` 会匹配所有进程。让缺失引用真空化可以让删除行为更可预测，并在条件摘要中显示“已失效的分组引用”。
- **为什么界面不创建组合型自定义规则？** 数据模型支持 `SavedRuleContent::Condition`（内置分类正在使用），而“引用分组”已经提供了可复用的布尔条件树，无需第二套嵌套机制。未来若增加界面入口，不需要修改数据结构。
- **为什么主题和语言用全局状态？** 所有视图本来就每一帧从 `theme::*()` 和 `i18n::tr` 重新构建元素树。一对进程级原子变量（当前调色板 + 当前语言）避免了把上下文对象穿透到数百个现有辅助函数与闭包中；切换主题或语言只需替换原子值并通知窗口。设置窗口通过 `theme::preview_palette` 预览两套调色板，而不改变当前生效主题。
- **为什么自己解析 `.desktop`？** TuxLens 不依赖 GTK / GIO，因此应用页使用一个小型 `.desktop` 解析器，并在启动时缓存一次 XDG 目录扫描结果。匹配同时使用 Flatpak ID、systemd 应用作用域、可执行文件名与进程名；匹配不到桌面条目时按可执行文件生成合成行，保证自建启动器不会消失。
- **没有守护进程的进程控制。** 信号、Nice 与亲和性直接通过 libc（`kill`、`setpriority`、`sched_getaffinity` / `sched_setaffinity`）调用。界面只在确认对话框之后执行，权限错误会以行内提示或 Toast 报告；刻意不引入 polkit 或 setuid 助手。因此操作只覆盖当前用户的进程，root 进程需要在 TuxLens 之外提权处理。
- **为什么硬件页面采用尽力而为的数据采集？** Linux 的 GPU、NPU、电池、风扇与传感器通过各不相同的 sysfs 布局暴露。每个采集器都做防御式读取：文件缺失返回 `None`，页面显示空状态或 `—`，NPU 驱动与散热页面在驱动没有暴露使用率 / 风扇接口时会明确说明。硬件页面不执行任何外部探测命令。
- **为什么系统服务使用命令？** Linux 服务管理器的权威状态通过 D-Bus / 控制工具暴露，而不是可直接读取的文件，TuxLens 不引入额外的 D-Bus / polkit 客户端栈。因此服务页只在打开、刷新或确认操作后于后台线程调用 `systemctl` / `rc-status`，解析稳定的 `--no-legend --plain` 输出，并把授权交给桌面常规的 polkit 代理。TuxLens 不自带特权助手。
- **为什么精简视图放在同一个窗口内？** 保留单个窗口与应用状态意味着采样、历史、服务与偏好订阅无需额外的窗口生命周期即可继续工作。Wayland 下最终窗口尺寸由合成器控制，因此精简模式着重于把工作区替换为汇总面板，只把较小尺寸作为请求提出。
- **为什么用独立窗口而不是再加一层弹窗？** 主窗口已经有弹窗、选择器与 Toast 叠加层；真正的 GPUI 对话框窗口（`WindowKind::Dialog`，与主窗口使用相同的 `app_id = me.whynbnb.tuxlens`）让设置与关于保持独立，用户可以实时看到背后主窗口换色、换语言，并由窗口句柄（`TuxLensApp::settings_window`、`SettingsWindow::about_window`）避免重复打开；再次点击按钮只会把已有窗口带到前台。设置窗口本身分为外观 / 语言 / 自定义规则三个标签页；关于仍是页脚打开的独立窗口而不是标签页。
- **为什么用共享的 RulesController？** 自定义规则在设置窗口中编辑，却由主窗口求值（分组、分类成员、规则选择器）。一个小型 GPUI 实体为两个窗口提供唯一数据源与实时通知，而不必耦合两个窗口结构；设置窗口只额外保留一份进程列表快照用于编辑器预览。
- **界面语言** — 简体中文与英文是一等界面语言；不支持的系统区域设置回退英文。内置内容实时切换，用户输入的名称保持原文。新增语言需要扩展 `i18n::Language`，并在 `tr`/`tf!` 中提供对应分支；当前的双语辅助形式让调用点保持简洁。

## 许可

MIT
