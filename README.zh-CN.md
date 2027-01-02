<p align="center">
  <img src="assets/tuxlens.png" alt="TuxLens icon" width="128" height="128">
</p>

# TuxLens

> Vibe Coding而成（DeepSeek V4.1 Flash 1214 / OpenCode / HITL）

[English](README.md) · **简体中文**

**TuxLens** 是一个用 **Rust + GPUI** 编写的 **Linux 专属资源查看器**。它借鉴了 SwiftInsight 的核心思路 —— 把进程按你自己的方式归类 —— 但所有数据采集、分类逻辑和规则类型都重新为 Linux（`/proc`、cgroup、systemd、Flatpak、容器）设计，不包含任何 macOS / Windows 代码。

> 核心是**自定义分组引擎**：可嵌套的 `AND / OR / NOT` 条件树、规则库引用、分组引用、静态成员和“包含子进程”可以组合成任意分类，实时预览命中数量，并随时点开查看内容。

![TuxLens 主界面](docs/main.png)

> **内置独立设置界面**：点击顶栏的滑杆图标或按 `Ctrl+,` 打开设置窗口，可切换**主题**（跟随系统 / 深色 / 浅色）、**界面语言**（跟随系统 / 简体中文 / English）、控制是否自动隐藏不可用页面（默认开启）并管理**自定义规则**。设置分为**外观、语言、自定义规则**三个标签页（关于不在标签页内，而是点击左下角版本信息打开的独立窗口）。更改会对所有已打开窗口立即生效；偏好保存到 `~/.config/tuxlens/settings.json`，规则保存到 `~/.config/tuxlens/groups.json`。完整手册见[文档](#文档)一节。

## 功能亮点

- **系统指标条** — CPU（总体、用户/系统、每核活跃条、趋势）、内存（已用 / 缓存）、网络吞吐（接收/发送）、负载均值与磁盘 I/O，全部直接读取 `/proc`。
- **进程列表** — CPU%、RSS、线程、PID、用户、类型；表头排序；实时搜索与条件查询；暂停与立即刷新。
- **进程详情** — 命令行、cgroup、启动时间、优先级 / Nice、累计 CPU 时间、控制终端、FD 数量、RSS / PSS / 私有 / 共享 / 虚拟 / Swap 拆分、每线程 CPU 明细，以及进程 CPU / 内存趋势。
- **应用与硬件页面** — 根据 `.desktop` 条目、Flatpak ID 与 systemd 应用作用域按应用汇总 CPU、内存与磁盘 I/O，提供应用详情与应用级进程控制；另有处理器（基础 / 最高 / 当前频率、缓存层级、系统进程 / 线程 / 句柄计数）、内存、显卡、NPU、存储设备（含每设备 I/O 利用率）、网络（含 Wi-Fi 信号）与电池页面，展示实时曲线、温度、频率、功耗与硬件详情，并提供独立的**散热与风扇**页面（hwmon 风扇转速与温度）。
- **系统服务** — 列出 systemd 系统 / 用户服务或 OpenRC 服务，显示状态、启用状态与作用域并支持文本筛选；启动、停止、重启、启用、禁用都会先要求显式确认，异步执行后刷新列表。
- **精简视图** — 点击顶栏方框按钮（或按 `Esc`）可把整个工作区替换为最小顶栏和 2×2 网格的四张实时指标卡，方便快速查看。
- **进程控制** — 需显式确认：结束、暂停、继续或强制终止单个进程或应用的全部进程，并可为当前用户的进程调整 Nice 预设与每核心 CPU 亲和性。
- **自定义分组** — 动态 `AND / OR / NOT` 条件树（编辑器支持最多 4 层嵌套）、19 种 Linux 原生规则、只读内置规则 + 可复用自定义规则、带循环保护的分组引用、按可执行文件标识的静态成员、包含子进程与硬排除、实时预览。
- **规则库** — 17 条内置规则与自定义命名规则，统一在 **设置 → 自定义规则** 标签页中管理；修改一次规则，所有引用它的分组立即同步。
- **内置分类** — 系统核心、桌面应用、用户服务、其他进程，与自定义分组共用同一套求值引擎。
- **设置与本地化** — 独立的分标签设置窗口（**外观**、**语言**、**自定义规则**）提供**跟随系统 / 深色 / 浅色**主题（含完整浅色调色板）、**跟随系统 / 简体中文 / English** 界面语言与**自动隐藏不可用硬件 / 服务页面**（默认开启，可在 外观 → 页面显示 关闭）；切换实时生效，支持 KDE / GTK / GNOME 外观与系统区域设置检测，偏好自动持久化。
- **关于窗口** — 点击设置窗口左下角的版本信息打开独立关于窗口，展示应用图标、版本、功能摘要、作者、MIT 许可、技术栈、配置目录与上游仓库地址（[github.com/whynbnb/TuxLens](https://github.com/whynbnb/TuxLens)），并支持在浏览器中打开或复制链接。
- **分组总览** — 展示每个分类和自定义分组的进程数、CPU / 内存合计、条件摘要与 Top 进程。
- **从详情建组** — 把选中进程加入已有分组，或直接新建一个预填规则的分组。
- **持久化** — 分组与规则库原子写入 `~/.config/tuxlens/groups.json`，外观与语言偏好写入 `~/.config/tuxlens/settings.json`；首次启动按当前界面语言载入四个可编辑的示例分组。
- **Linux 桌面集成与打包** — 反向域名应用 ID `me.whynbnb.tuxlens` 统一用于 Wayland / X11 窗口、`.desktop` 菜单项、图标与 AppStream 元数据；提供当前用户安装脚本以及 AppImage、`.deb`、pacman 发布构建。

## 30 秒了解自定义分组

打开 **新建分组**，填写名称并搭建条件树：

```text
满足全部 (AND)
├── 进程类型 = 桌面应用
├── 非：名称包含 "kwin"          ← 硬排除，优先于“包含子进程”
└── 满足任一 (OR)
    ├── 内存占用 ≥ 200 MB
    └── CPU 占用 ≥ 2.5%
```

每个节点都可以是**直接规则**、**规则库引用**或**分组引用**；条件组可以嵌套和取反。编辑器会实时显示命中数量与示例进程。完整步骤见 [功能与使用指南](docs/features.zh-CN.md#4-自定义分组)。

## 快速开始

环境要求：Linux（Wayland 或 X11）、支持 edition 2024 的 Rust（建议 1.85+；本项目在 1.103 nightly 上开发）、`clang`、`cmake`、`pkg-config`，以及 GPUI 在 Linux 上常用的图形与字体库（`libxkbcommon`、`wayland`、`fontconfig`、`freetype2`、Vulkan 或 EGL 驱动等）。

> 如果在没有硬件 Vulkan 的 X11 环境（如部分虚拟机或软件渲染环境）中窗口空白/透明，见 [故障排查：X11 + 软件渲染下窗口空白/透明](docs/troubleshooting.zh-CN.md)。

```bash
# 开发运行
cargo run

# 运行测试（分组引擎、求值器、搜索、/proc 解析、设置检测、持久化）
cargo test

# 发布构建
cargo build --release
./target/release/tuxlens

# 安装到当前用户（二进制 + 图标 + 桌面菜单项 + AppStream 元数据，无需 root）
./packaging/install.sh

# 在 dist/ 中构建发布包（AppImage、.deb、pacman 包与 SHA256SUMS）
./packaging/build-release.sh
```

`install.sh` 会安装到 `~/.local/bin/tuxlens`，并以应用 ID `me.whynbnb.tuxlens` 注册到 `~/.local/share`（`applications/me.whynbnb.tuxlens.desktop`、`icons/hicolor/256x256/apps/me.whynbnb.tuxlens.png`、`metainfo/me.whynbnb.tuxlens.metainfo.xml`）；请确保 `~/.local/bin` 在 `PATH` 中。

### 打包与发布

- **应用 ID：** `me.whynbnb.tuxlens` 同时用于 Wayland `app_id`、X11 `WM_CLASS`、桌面文件名、`StartupWMClass`、图标名与 AppStream ID，使 KDE、GNOME 等桌面能把主窗口与设置窗口正确归到同一个应用下。
- **一次构建全部格式：** `./packaging/build-release.sh` 会在 `dist/` 生成 `me.whynbnb.tuxlens-<版本>-x86_64.AppImage`、`me.whynbnb.tuxlens_<版本>-1_amd64.deb`、`me.whynbnb.tuxlens-<版本>-1-x86_64.pkg.tar.zst` 与 `SHA256SUMS`。可用 `--formats appimage,deb` 选择格式，或 `--skip-build` 复用 `target/release/tuxlens`。
- **单独构建：** `packaging/build-appimage.sh`（缺少 `appimagetool` 时自动下载到 `target/tools/`）、`packaging/build-deb.sh`（有 `dpkg-deb` 时优先使用，否则回退到 `ar` + `tar`）、`packaging/build-pacman.sh`（通过 `makepkg` 与 `packaging/arch/PKGBUILD` 打包，不能以 root 运行）。
- **CI 发布：** 推送 `v*` 标签会触发 `.github/workflows/release.yml`：在 Ubuntu 上构建 AppImage 与 `.deb`，在 Arch 容器中构建 pacman 包，并把全部产物与校验和发布到 GitHub Release。对外分发 `.deb` / AppImage 时建议使用 CI 产物：在当前 Arch 主机上本地构建的二进制依赖该主机较新的 glibc。

## 文档

README 只提供概览；完整手册维护在 `docs/` 中，提供英文与中文两个版本：

| 文档 | English | 简体中文 | 内容 |
| --- | --- | --- | --- |
| **功能与使用** | [docs/features.md](docs/features.md) | [docs/features.zh-CN.md](docs/features.zh-CN.md) | 每个界面的用途、动态 / 静态分组创建、规则库、系统服务、精简视图、搜索语法、内置规则与规则类型参考、快捷键、持久化、已知边界 |
| **内部原理与扩展** | [docs/internals.md](docs/internals.md) | [docs/internals.zh-CN.md](docs/internals.zh-CN.md) | 架构与数据流、`/proc` 数据来源、JSON 结构、求值语义、新增规则类型与内置规则、debug 截图钩子 |

更多截图：[设置界面](docs/settings.png) · [自定义规则标签页](docs/rules.png) · [规则编辑器](docs/rule-editor.png) · [关于窗口](docs/about.png) · [系统服务](docs/services.png) · [散热与风扇](docs/cooling.png) · [精简视图](docs/compact.png) · [英文浅色主题](docs/main-en-light.png) · [应用页](docs/apps.png) · [处理器页](docs/cpu.png) · [显卡页](docs/gpu.png) · [网络页](docs/network.png) · [存储设备页](docs/storage.png) · [分组总览](docs/overview.png) · [分组编辑器](docs/editor.png)。截图由 debug 构建配合演示数据生成，详见 [Internals § 开发与截图](docs/internals.zh-CN.md#开发与截图)。

## 说明

- 软件界面支持**简体中文与英文**，可在设置中选择跟随系统区域设置。自定义分组、规则与静态成员的名称属于用户数据，不会随界面语言切换而改写。文档同时维护英中两个版本。
- 采样过程只读；进程信号、Nice 值与 CPU 亲和性只会在你显式确认后修改，并且仅限同一用户的进程（没有 root 助手或提权逻辑）。系统服务同样只在显式确认后通过发行版自带的 `systemctl` / OpenRC 命令控制；系统作用域操作可能触发 polkit 授权，TuxLens 不自带特权助手。
- 进程分类是 cgroup / 终端启发式，不是安全边界；需要精确定义时请用自定义规则覆盖。
- 权限与统计口径说明见 [功能文档 § 已知边界](docs/features.zh-CN.md#16-已知边界)。

## 许可

[MIT](LICENSE)
