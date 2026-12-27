# TuxLens

[English](README.md) · **简体中文**

**TuxLens** 是一个用 **Rust + GPUI** 编写的 **Linux 专属资源查看器**。它借鉴了 SwiftInsight 的核心思路 —— 把进程按你自己的方式归类 —— 但所有数据采集、分类逻辑和规则类型都重新为 Linux（`/proc`、cgroup、systemd、Flatpak、容器）设计，不包含任何 macOS / Windows 代码。

> 核心是**自定义分组引擎**：可嵌套的 `AND / OR / NOT` 条件树、规则库引用、分组引用、静态成员和“包含子进程”可以组合成任意分类，实时预览命中数量，并随时点开查看内容。

![TuxLens 主界面](docs/main.png)

> **内置独立设置界面**：点击顶栏的滑杆图标或按 `Ctrl+,` 打开设置窗口，可切换**主题**（跟随系统 / 深色 / 浅色）与**界面语言**（跟随系统 / 简体中文 / English）。更改会对所有已打开窗口立即生效，并保存到 `~/.config/tuxlens/settings.json`。完整手册见[文档](#文档)一节。

## 功能亮点

- **系统指标条** — CPU（总体、用户/系统、每核活跃条、趋势）、内存（已用 / 缓存）、网络吞吐（接收/发送）、负载均值与磁盘 I/O，全部直接读取 `/proc`。
- **进程列表** — CPU%、RSS、线程、PID、用户、类型；表头排序；实时搜索与条件查询；暂停与立即刷新。
- **进程详情** — 命令行、cgroup、启动时间、Nice / 状态、控制终端、FD 数量、RSS / PSS / 私有 / 共享 / 虚拟 / Swap 拆分，以及进程 CPU / 内存趋势。
- **自定义分组** — 动态 `AND / OR / NOT` 条件树（编辑器支持最多 4 层嵌套）、19 种 Linux 原生规则、只读内置规则 + 可复用自定义规则、带循环保护的分组引用、按可执行文件标识的静态成员、包含子进程与硬排除、实时预览。
- **规则库** — 17 条内置规则与自定义命名规则；修改一次规则，所有引用它的分组立即同步。
- **内置分类** — 系统核心、桌面应用、用户服务、其他进程，与自定义分组共用同一套求值引擎。
- **设置与本地化** — 独立设置窗口提供**跟随系统 / 深色 / 浅色**主题（含完整浅色调色板）与**跟随系统 / 简体中文 / English** 界面语言；切换实时生效，支持 KDE / GTK / GNOME 外观与系统区域设置检测，偏好自动持久化。
- **分组总览** — 展示每个分类和自定义分组的进程数、CPU / 内存合计、条件摘要与 Top 进程。
- **从详情建组** — 把选中进程加入已有分组，或直接新建一个预填规则的分组。
- **持久化** — 分组与规则库原子写入 `~/.config/tuxlens/groups.json`，外观与语言偏好写入 `~/.config/tuxlens/settings.json`；首次启动按当前界面语言载入四个可编辑的示例分组。
- **Linux 桌面集成** — Wayland / X11 窗口、应用图标、`.desktop` 菜单项以及当前用户安装脚本。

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

```bash
# 开发运行
cargo run

# 运行测试（分组引擎、求值器、搜索、/proc 解析、设置检测、持久化）
cargo test

# 发布构建
cargo build --release
./target/release/tuxlens

# 安装到当前用户（二进制 + 图标 + 桌面菜单项）
./packaging/install.sh
```

`install.sh` 会安装到 `~/.local/bin/tuxlens`、`~/.local/share/applications/tuxlens.desktop` 与 hicolor 图标目录；请确保 `~/.local/bin` 在 `PATH` 中。

## 文档

README 只提供概览；完整手册维护在 `docs/` 中，提供英文与中文两个版本：

| 文档 | English | 简体中文 | 内容 |
| --- | --- | --- | --- |
| **功能与使用** | [docs/features.md](docs/features.md) | [docs/features.zh-CN.md](docs/features.zh-CN.md) | 每个界面的用途、动态 / 静态分组创建、规则库、搜索语法、内置规则与规则类型参考、快捷键、持久化、已知边界 |
| **内部原理与扩展** | [docs/internals.md](docs/internals.md) | [docs/internals.zh-CN.md](docs/internals.zh-CN.md) | 架构与数据流、`/proc` 数据来源、JSON 结构、求值语义、新增规则类型与内置规则、debug 截图钩子 |

更多截图：[设置界面](docs/settings.png) · [英文浅色主题](docs/main-en-light.png) · [分组总览](docs/overview.png) · [分组编辑器](docs/editor.png) · [规则库](docs/rules.png)。截图由 debug 构建配合演示数据生成，详见 [Internals § 开发与截图](docs/internals.zh-CN.md#开发与截图)。

## 说明

- 软件界面支持**简体中文与英文**，可在设置中选择跟随系统区域设置。自定义分组、规则与静态成员的名称属于用户数据，不会随界面语言切换而改写。文档同时维护英中两个版本。
- TuxLens 是只读查看器，不会结束进程、发送信号或修改 Nice 值。
- 进程分类是 cgroup / 终端启发式，不是安全边界；需要精确定义时请用自定义规则覆盖。
- 权限与统计口径说明见 [功能文档 § 已知边界](docs/features.zh-CN.md#11-已知边界)。

## 许可

[MIT](LICENSE)
