<p align="center">
  <img src="assets/tuxlens.png" alt="TuxLens icon" width="128" height="128">
</p>

# TuxLens

> Vibe-coded (DeepSeek V4.1 Flash 1214 / OpenCode / HITL)

**English** · [简体中文](README.zh-CN.md)

**TuxLens** is a **Linux-only resource viewer** built with **Rust and GPUI**. It follows the spirit of SwiftInsight — organize processes the way *you* think about them — but every data source, classification rule and grouping primitive is designed from scratch for Linux (`/proc`, cgroups, systemd, Flatpak, containers). There is no macOS or Windows code.

> The centrepiece is a **custom grouping engine**: combine nested `AND / OR / NOT` conditions, rule-library references, group references, static members and descendant expansion into any category you want, preview the hit count live, then click through to inspect the processes.

![TuxLens main window](docs/main.png)

> **Settings are built in.** Open the standalone settings dialog from the header (sliders icon) or with `Ctrl+,` to switch the **theme** (System / Dark / Light), the **UI language** (System / 简体中文 / English), control whether unavailable pages are hidden automatically (on by default) and manage **custom rules**. Settings is organised into three tabs — Appearance, Language and Custom Rules (About is a separate dialog opened from the version chip in the footer). Changes apply live to every open window; preferences persist in `~/.config/tuxlens/settings.json` and rules in `~/.config/tuxlens/groups.json`. See [Documentation](#documentation) for the full manual.

## Highlights

- **System strip** — CPU (total, user/system, per-core bars, trend), memory (used / cached), network throughput (RX/TX), load average and disk I/O, all read directly from `/proc`.
- **Process list** — CPU%, RSS, threads, PID, user and kind; sortable columns; live search and query conditions; pause and immediate refresh.
- **Process details** — command line, cgroup, start time, priority / nice, accumulated CPU time, controlling terminal, open FDs, RSS / PSS / private / shared / virtual / swap breakdown, per-thread CPU breakdown, and per-process CPU / memory trends.
- **Apps & hardware pages** — per-app aggregation (CPU, memory, disk I/O, app detail and app-wide process control) from `.desktop` entries, Flatpak IDs and systemd app scopes; Processor (base / max / current frequency, cache levels, system process / thread / handle counters), Memory, GPU, NPU, Storage (including per-device I/O utilization), Network (including Wi-Fi signal) and Battery pages with live graphs, temperatures, frequencies, power and hardware details, plus **Cooling & Fans** for hwmon fan speeds and temperatures.
- **System services** — lists systemd system and user services or OpenRC services with state, enablement, scope and text filters; start, stop, restart, enable and disable each ask for explicit confirmation first, run asynchronously and refresh the list.
- **Compact view** — the header box button (or `Esc`) swaps the whole workspace for a minimal top bar and a 2×2 grid of the four live metric cards for at-a-glance monitoring.
- **Process control** — after explicit confirmation: end, halt, continue or kill a process or every process of an app, plus niceness presets and per-CPU affinity editing for the current user's processes.
- **Custom groups** — dynamic `AND / OR / NOT` condition trees (up to 4 nested levels in the editor), 19 Linux-native rule kinds, read-only built-in rules plus reusable custom rules, group references with cycle protection, static members by executable identity, include-descendants with hard exclusions, and live previews.
- **Rule library** — 17 built-in rules and user-defined named rules, managed in **Settings → Custom Rules**; edit a rule once and every group that references it updates immediately.
- **Built-in categories** — System Core, Desktop Apps, User Services, Other Processes, evaluated by the same group engine used for custom groups.
- **Settings & localization** — a standalone tabbed settings dialog (**Appearance**, **Language**, **Custom Rules**) with **System / Dark / Light** appearance (including a complete light palette), **System / 简体中文 / English** UI language, automatic hiding of unavailable hardware / service pages (on by default, toggleable in Appearance → Page visibility), live switching across every open window, KDE / GTK / GNOME theme and locale detection, and persisted preferences.
- **About dialog** — the version chip in the settings footer opens a standalone About window with the app icon, version, feature summary, author, MIT license, tech stack, config directory and the upstream repository link ([github.com/whynbnb/TuxLens](https://github.com/whynbnb/TuxLens)), with open-in-browser and copy-link actions.
- **Group overview** — counts, CPU / memory totals, condition summaries and top processes for every category and custom group.
- **Add from details** — add a selected process to an existing group or create a new group prefilled for it.
- **Persistence** — groups and rules are stored atomically in `~/.config/tuxlens/groups.json`, preferences in `~/.config/tuxlens/settings.json`; four editable starter groups are loaded on first launch in the active UI language.
- **Linux desktop integration** — Wayland / X11 window, app icon, `.desktop` entry and a per-user install script.

## Custom grouping in 30 seconds

Open **新建分组 (New Group)**, pick a name and build a tree:

```text
满足全部 (AND)                    Satisfy all (AND)
├── 进程类型 = 桌面应用            Process kind = Desktop app
├── 非：名称包含 "kwin"            NOT name contains "kwin"   ← hard exclusion
└── 满足任一 (OR)                  Satisfy any (OR)
    ├── 内存占用 ≥ 200 MB          Memory ≥ 200 MB
    └── CPU 占用 ≥ 2.5%            CPU ≥ 2.5%
```

Every node can be a **direct rule**, a **rule-library reference**, or a **group reference**; groups can be nested and negated. The editor shows a live hit count and example processes while you build. See the [Features & Usage Guide](docs/features.md#4-custom-groups) for the complete walkthrough.

## Quick start

Requirements: Linux (Wayland or X11), Rust with edition 2024 support (1.85+; developed on 1.103 nightly), `clang`, `cmake`, `pkg-config`, and the usual GPUI Linux libraries (`libxkbcommon`, `wayland`, `fontconfig`, `freetype2`, a Vulkan or EGL driver).

> If the window is blank or transparent on X11 without hardware Vulkan (for example in some VMs or software-rendered sessions), see [Troubleshooting: blank/transparent window on X11 with software rendering](docs/troubleshooting.zh-CN.md).

```bash
# Run from source
cargo run

# Unit tests (grouping engine, evaluator, search, /proc parsers, settings detection, persistence)
cargo test

# Optimized build
cargo build --release
./target/release/tuxlens

# Install for the current user (binary + icon + desktop entry)
./packaging/install.sh
```

`install.sh` installs to `~/.local/bin/tuxlens`, `~/.local/share/applications/tuxlens.desktop` and the hicolor icon directory. Make sure `~/.local/bin` is on your `PATH`.

## Documentation

The README gives the overview; the complete manual lives in `docs/` in both English and Chinese:

| Document | English | 简体中文 | What it covers |
| --- | --- | --- | --- |
| **Features & Usage** | [docs/features.md](docs/features.md) | [docs/features.zh-CN.md](docs/features.zh-CN.md) | Every screen, building dynamic / static groups, rule library, services, compact view, search syntax, built-in rule & rule-kind reference, shortcuts, persistence, limitations |
| **Internals & Extending** | [docs/internals.md](docs/internals.md) | [docs/internals.zh-CN.md](docs/internals.zh-CN.md) | Architecture and data flow, `/proc` data sources, JSON schema, evaluation semantics, extending rule kinds and built-in rules, debug screenshot hooks |

More screenshots: [settings dialog](docs/settings.png) · [custom rules tab](docs/rules.png) · [rule editor](docs/rule-editor.png) · [about dialog](docs/about.png) · [services](docs/services.png) · [cooling & fans](docs/cooling.png) · [compact view](docs/compact.png) · [English light theme](docs/main-en-light.png) · [apps view](docs/apps.png) · [processor](docs/cpu.png) · [GPU](docs/gpu.png) · [network](docs/network.png) · [storage](docs/storage.png) · [group overview](docs/overview.png) · [group editor](docs/editor.png). They are captured from debug builds with demo data; see [Internals § Development & screenshots](docs/internals.md#development--screenshots).

## Notes

- The application UI ships in **Simplified Chinese and English**; pick either one or follow the system locale in Settings. Custom group, rule and static-member names are user data and are never rewritten by a language switch. Documentation is maintained in both languages.
- Sampling is read-only; process signals, niceness and CPU affinity are changed only when you explicitly confirm an action, and only for processes owned by the same user (no root helper / privilege escalation). System services are controlled only after explicit confirmation through the distribution's `systemctl` / OpenRC commands; system-scope changes may prompt for polkit authorization, and TuxLens bundles no privileged helper.
- Process classification is a cgroup/terminal heuristic, not a security boundary. Refine it with custom rules where needed.
- See [Features § Known limitations](docs/features.md#16-known-limitations) for permission and measurement caveats.

## License

[MIT](LICENSE)
