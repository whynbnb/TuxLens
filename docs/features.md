# TuxLens Features & Usage Guide

**English** · [简体中文](features.zh-CN.md) · [README](../README.md)

This is the complete user guide for TuxLens: what every screen does, how to build custom groups, how the rule library works, and how to query processes.

> **Languages and themes:** the application UI is available in **Simplified Chinese and English**, and in **System / Dark / Light** appearance. Pick either option — or follow the desktop — in the standalone [Settings dialog](#91-settings-dialog). This guide uses English labels for the English UI with Chinese originals where helpful, e.g. **自定义分组 (Custom Groups)**.

## Screenshots

| Settings dialog | English · light theme | Group overview |
| --- | --- | --- |
| ![Settings dialog](settings.png) | ![English light theme](main-en-light.png) | ![Group overview](overview.png) |

| Group editor | Custom rules tab | Rule editor |
| --- | --- | --- |
| ![Group editor](editor.png) | ![Custom rules tab](rules.png) | ![Rule editor](rule-editor.png) |

| Apps view | Processor page | GPU page |
| --- | --- | --- |
| ![Apps view](apps.png) | ![Processor page](cpu.png) | ![GPU page](gpu.png) |

| Storage page | Network page | About dialog |
| --- | --- | --- |
| ![Storage page](storage.png) | ![Network page](network.png) | ![About dialog](about.png) |

| Services page | Cooling & fans | Compact view |
| --- | --- | --- |
| ![Services page](services.png) | ![Cooling & fans](cooling.png) | ![Compact view](compact.png) |

> Screenshots are captured from debug builds with demo data (`TUXLENS_DEMO=...`, see [Internals § Development & screenshots](internals.md#development--screenshots)). Release builds do not contain these hooks and never write demo data automatically.

## At a glance

| Area | What you get |
| --- | --- |
| **System strip** | CPU (total, user/system split, per-core activity bars, trend), memory (used / cached / progress + trend-free legend), network throughput (RX/TX trend), load average and disk I/O |
| **Process list** | Live rows sorted by CPU, memory, name, kind, threads, PID or user; CPU%, RSS, thread count, PID, user and kind badge; filter/search; pause and refresh |
| **Process details** | Identity, cgroup, command line, executable, parent PID, start time, priority / nice, accumulated CPU time, controlling terminal, open FD count, RSS / PSS / private / shared / virtual / swap breakdown, per-thread CPU breakdown, CPU and memory trend |
| **Process control** | End (SIGTERM), halt (SIGSTOP), continue (SIGCONT) and kill (SIGKILL) with confirmation; nice presets and per-CPU affinity editing for the current user's processes |
| **Apps view** | Running desktop apps aggregated from `.desktop` entries, Flatpak IDs and systemd app scopes, with per-app CPU, memory, disk I/O, detail panel and app-wide process control |
| **Hardware pages** | Processor (cores, base / max / current frequency, cache levels, system process / thread / handle counters, temperature, per-core grid), memory (breakdown, swap), GPU (utilization, VRAM, temperature, power, frequency), NPU, storage (read / write rates and I/O utilization), network (throughput, link speed, addresses and Wi-Fi signal), battery health and a dedicated **散热与风扇 (Cooling & Fans)** page for hwmon fans and temperatures |
| **Services** | systemd (system and user scopes) or OpenRC service list with description, scope, state and enablement; start / stop / restart / enable / disable only after explicit confirmation, with background refresh and scope / text filters |
| **Compact view** | Header box button (or `Esc` while compact) hides the sidebar, process list, details and page views, leaving a minimal top bar and the four metric cards in a 2×2 grid for at-a-glance monitoring |
| **Custom groups** | Nested `AND / OR / NOT` condition tree, 19 Linux-native rule kinds, rule-library references, group references, static members, include-descendants, live preview |
| **Rule library** | 17 read-only built-in rules plus user-defined named rules, managed in **Settings → Custom Rules**; referenced rules update every group at once |
| **Built-in categories** | System Core, Desktop Apps, User Services, Other Processes — evaluated by the same group engine |
| **Group overview** | Per-category and per-group process counts, CPU / memory totals, condition summary, top processes, one-click jump into the filtered list |
| **Settings** | Standalone tabbed dialog (**Appearance**, **Language**, **Custom Rules**) for **System / Dark / Light** theme, **System / 简体中文 / English** language, automatic hiding of unavailable pages (on by default) and custom rules; applies live to every open window |
| **About** | Standalone dialog opened from the version chip in the settings footer: app icon, version, feature summary, author, MIT license, tech stack, config directory and upstream repository link with open / copy actions |
| **Persistence** | Groups and the rule library live in `~/.config/tuxlens/groups.json`; appearance and language live in `~/.config/tuxlens/settings.json` |

## 1. System overview strip

Four metric cards sit under the window header and refresh every second:

- **CPU** — total utilization, logical core count, user/system split, a 48-sample trend line, and one tiny vertical bar per logical core (bars turn amber above 55% and rose above 85%). `100%` means one logical core is saturated; multi-threaded processes can exceed 100%.
- **Memory** — used percentage, `used / total`, a segmented bar (used, cache, remaining), and a legend for used and cached memory. Used memory is `MemTotal - MemAvailable`; cached memory is `buffers + cached + sreclaimable - shmem`.
- **Network throughput** — receive / transmit rates summed over all non-loopback interfaces, plus a two-line history chart.
- **Load & disk** — 1-minute load average with 5/15-minute values, a load trend line, and aggregated disk read/write rates across physical whole disks.

All data is read directly from `/proc` (`/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/net/dev`, `/proc/diskstats`). No external commands are executed.

## 2. Process list

- Rows are sorted by CPU descending by default. Click a column header to sort; click again to reverse. The active column shows an arrow.
- Columns: **进程名称 / 可执行路径 (Process name / executable path)**, **类型 (Kind)**, **CPU**, **内存 (Memory / RSS)**, **线程 (Threads)**, **PID**, **用户 (User)**.
- Each row shows a category-tinted icon tile, the process name, the executable path (or command line / `[kernel]`), a short kind badge, a CPU bar, memory, threads, PID and user.
- Click a row to select it. The right-hand detail panel opens automatically if it was closed.
- The toolbar above the table shows:
  - the number of visible processes and total process count;
  - an active filter chip for the current category or custom group (with edit and clear buttons for groups);
  - search syntax errors in red;
  - live refresh state (`实时 · N 秒前更新`, or `已暂停` when paused);
  - a **详情 (Details)** toggle for the right-hand panel.
- Use the **列表 / 分组 / 应用 / 系统 (List / Groups / Apps / System)** switch in the header to move between the process table, group overview, apps view and hardware pages.
- The pause button in the header freezes UI updates without stopping background sampling; the refresh button requests an immediate sample.

### Search syntax

The search field accepts plain text (matched against name, executable path, command line, user and PID) and space-separated AND conditions:

| Syntax | Meaning |
| --- | --- |
| `firefox` | Plain text contains `firefox` (case-insensitive) |
| `cpu>5`, `cpu>=10`, `cpu!=0` | CPU percent (100% = one core saturated) |
| `mem>500MB`, `mem>=1GB`, `mem>800` | RSS memory; a bare number means MB |
| `threads>20`, `pid<1000`, `pid=4973`, `nice<0` | Threads / PID / nice value |
| `user=root`, `user:why` | Exact user name |
| `name:chrome`, `path:/opt/`, `cmd:--type=` | Substring match on name / executable path / command line |
| `kind:desktop` | Process kind: `kernel`, `system`, `desktop`, `service`, `other` |
| `state:R` | Single-letter state from `/proc/PID/stat` |
| `pid:1234` | Exact PID |
| `re:web co`, `/^kworker/` | Case-insensitive regular expression over name, executable, command line, user and PID |

Invalid queries (bad number, bad size, bad regex) show an inline error in the toolbar and do not blank the list. `Esc` clears the search field when no overlay is open.

## 3. Process detail panel

The detail panel sits on the right and can be closed with its **×** button or the toolbar's **详情 (Details)** toggle. Clicking any process reopens it.

When no process is selected, it shows a short hint and a tip about group references. With a selection it shows:

- **Identity** — tinted icon, name, kind badge, PID, executable path.
- **Process control** — buttons for End (SIGTERM), Halt (SIGSTOP), Continue (SIGCONT) and Kill (SIGKILL), each opening a confirmation dialog, plus an **Options** button for niceness and CPU affinity (see [§ 14](#14-process-control--options)).
- **Quick stats** — CPU%, RSS with virtual memory, nice and state, disk read+write rate.
- **Recent trend** — CPU% and memory (MB) history collected while the process stays selected (up to 40 samples).
- **Identity & ownership** — parent PID, user and UID, state, start time, priority / nice, accumulated user / system CPU time, controlling terminal, open file descriptor count.
- **Threads** — per-thread detail for the selected process only: name, TID, state letter and CPU share, sorted by CPU with the first 24 shown and a hidden-count note. Sampled from `/proc/PID/task/*/stat` while the process is selected.
- **Memory breakdown** — segmented private/shared bar plus RSS, PSS, private, shared, virtual and swap figures. PSS, swap and FD count are sampled for the selected process via `smaps_rollup` and `/proc/PID/fd`; they may be unavailable for processes owned by other users.
- **Command line & cgroup** — full command line and cgroup path in monospace blocks.
- **Add to custom group** — every custom group with one of:
  - **已匹配 (Matched)** — the process is already a member (directly, via descendants, or via a group reference);
  - **加入 (Add)** — adds the process to that group;
  - **新建并加入 (New group & add)** — opens the group editor prefilled with a rule that matches this process.

### What “Add” does

- **Dynamic group:** appends a `名称包含` (name contains) rule for the process name. If the root is `满足全部 (AND)` or is negated, the editor wraps the old tree and the new leaf in a non-negated `满足任一 (OR)` group so the process is guaranteed to match. If the process's name is empty, `可执行路径包含` is used instead.
- **Static group:** adds the process's executable identity (`exe:<path>`, or `name:<lowercase name>` when the path is unavailable). Adding the same identity twice is a no-op.

## 4. Custom groups

Custom groups are the centrepiece of TuxLens.

### 4.1 Creating a dynamic group

1. Click **＋** beside **自定义分组 (Custom Groups)** in the sidebar, or **新建分组 (New Group)** on the group overview page.
2. Enter a name, optionally pick an icon (bolt, code, globe, cube, terminal, leaf, star, layers), and keep **动态规则 (Dynamic rules)** selected.
3. Build the condition tree:
   - **＋ 条件 (Condition)** adds a rule leaf at the current group level. Its type defaults to `名称包含`; click the type button to choose another kind.
   - **＋ 条件组 (Condition Group)** adds a nested group. Each group toggles between **满足任一 OR** and **满足全部 AND**.
   - **非 / 取反 (NOT / Negate)** negates a single leaf or an entire group.
   - **引用规则 (Reference Rule)** (available at the root and in empty groups) inserts a rule-library reference; arbitrary nodes can also be switched to a rule reference with **更换 (Change)**.
   - **引用分组 (Reference Group)** adds a reference to another custom group. The referenced group's members update live. The group being edited is excluded from the picker to prevent trivial self-reference; indirect cycles are still handled safely by the evaluator.
   - The trash icon removes a leaf or nested group.
4. Toggle **包含子进程 (Include descendants)** if needed (on by default).
5. Watch the **实时预览 (Live preview)** strip: it shows the hit count and up to four example process names for the current draft, and updates as you edit and as new snapshots arrive.
6. Click **创建分组 / 保存修改 (Create / Save)**. The editor closes, the new/updated group is selected, and the list is filtered to it.

The editor supports up to four nested group levels. The JSON format itself has no depth limit. Saving a group with no valid conditions is allowed; it simply matches zero processes until you add conditions.

#### Example

```text
满足全部 (AND)
├── 进程类型 = 桌面应用          (Process kind = Desktop app)
├── 非：名称包含 "kwin"          (NOT name contains "kwin" — hard exclusion)
└── 满足任一 (OR)
    ├── 内存占用 ≥ 200 MB        (Memory ≥ 200 MB)
    └── CPU 占用 ≥ 2.5%          (CPU ≥ 2.5%)
```

Explicit `NOT` nodes at the root, or under an `AND` group, form a **hard exclusion** set that wins over “include descendants”. A `NOT` under an `OR` group is ordinary positive inclusion (`A OR NOT B`) and does not hard-exclude.

### 4.2 Rule library

Custom rules now live in **Settings → 自定义规则 (Custom Rules)** (open Settings with `Ctrl+,` or the header sliders button). The tab has two columns:

- **内置规则 (Built-in rules, 17, read-only):** shared with the built-in categories. They can be referenced from any condition tree, but cannot be edited or deleted.
- **我的规则 (My rules):** named rules you create, edit or delete.
  - **新建规则 (New Rule):** enter a name, choose a condition type, fill in the value (or pick a choice chip), and check the live **当前快照预览 (current snapshot preview)** showing how many processes match right now.
  - **Edit** updates the rule; every group that references it is recomputed immediately (the main window observes the shared rule store and refreshes live).
  - **Delete** is refused while any custom group references the rule.
  - A blank name falls back to a short description of the rule.
  - Values are validated: UID and thread thresholds must be non-negative integers; CPU and memory thresholds must be non-negative numbers; non-value rules need no value.
  - Rules are saved immediately to `~/.config/tuxlens/groups.json` together with groups; the rule editor closes with **Cancel**, the **×** button or `Esc`.

### 4.3 Referencing rules and groups

Inside the editor, any leaf can become one of:

- a **direct rule** (`name contains`, `memory ≥`, ...);
- a **rule reference** (`引用规则库`): the leaf shows the rule name and its summary; built-in references carry a lock icon; **更换 (Change)** opens the rule picker;
- a **group reference** (`引用分组`): the leaf shows the referenced group's icon, name and summary; members are resolved live.

References are resolved on every evaluation, so there is no copy to keep in sync. A reference to a deleted rule or group becomes an invalid (vacuous) condition: it is ignored in an `OR` group, makes an `AND` group unsatisfiable, and **never** matches everything even when negated.

### 4.4 Static groups

Switch the editor's type toggle to **静态成员 (Static members)**:

- Search the current snapshot by process name or path and tick processes. Members are stored by executable identity, not by PID, so they remain valid across restarts.
- Members whose executable is not running right now stay at the top of the list with a **当前未运行 (Not running)** badge so they can be unticked and removed.
- **包含子进程 (Include descendants)** applies to static groups as well.
- Adding a process from the detail panel appends it to the static member list.

### 4.5 Editing and deleting groups

- Hover a group row in the sidebar to reveal **edit** and **delete** icons.
- On the **分组 (Groups)** overview page, each card has the same edit/delete buttons, plus **查看 N 个进程 (View N processes)**.
- Deleting a group asks for confirmation and never touches system processes. If the deleted group was selected, the list switches back to all processes. Groups that referenced it keep an invalid reference until you edit them.

## 5. Group overview

The **分组 (Groups)** tab in the header opens an analytical page with:

- **Built-in category tiles** — process count, CPU% sum, memory sum and a share bar for each of the four categories; click a tile to jump to that filtered list.
- **Custom group cards** — icon, name, type/descendant/leaf count/reference count, a readable condition summary, process/CPU/memory totals, up to three top processes by CPU and memory, and **查看 N 个进程** to jump to the list.
- A **新建分组 (New Group)** tile at the end of the grid.

The header title changes to **分组总览 (Group Overview)** while this page is shown.

## 6. Built-in categories and process kinds

Sidebar categories, overview tiles and custom groups share the same evaluator. The four built-in category rules (all read-only) are:

| Category (sidebar label) | Built from |
| --- | --- |
| **系统核心 (System Core)** | `内核线程` OR `系统服务` |
| **桌面应用 (Desktop Apps)** | `桌面应用进程` |
| **用户服务 (User Services)** | `用户后台服务` |
| **其他进程 (Other Processes)** | `终端与其他进程` |

Process kinds are derived heuristically from `/proc` and cgroup information:

| Kind | Heuristic |
| --- | --- |
| `kernel` (内核线程) | PID 2 / descendants of kthreadd with no command line and no executable path |
| `system` (系统服务) | cgroup in `init.scope` / `system.slice` outside `user.slice` |
| `desktop` (桌面应用) | cgroup in `app.slice`, `session.slice`, `app-*.scope`, Flatpak or Snap scopes, with no controlling terminal; no-terminal processes under `/app`, `/opt`, `/snap` as fallback |
| `service` (用户服务) | remaining daemons in `user.slice` / `user@UID.service` |
| `other` (其他进程) | processes with a controlling terminal (shells, terminal editors, CLI tools) and other fallbacks |

These heuristics depend on how a desktop environment launches processes. Use rules such as `Cgroup 包含`, `拥有控制终端`, `可执行路径前缀` or `运行用户` to refine classification in your own groups. The fast search filter `kind:...` always agrees with this table.

## 7. Built-in rule reference (17)

The rule library is compiled into the binary. IDs are stable and may be referenced from hand-edited JSON.

| Rule | ID | Type | Meaning |
| --- | --- | --- | --- |
| 系统核心 (System Core) | `7475786c-0000-4000-8000-000000000001` | composite | Any of `内核线程`, `系统服务` |
| 桌面应用 (Desktop Apps) | `7475786c-0000-4000-8000-000000000002` | composite | Refers to `桌面应用进程` |
| 用户服务 (User Services) | `7475786c-0000-4000-8000-000000000003` | composite | Refers to `用户后台服务` |
| 其他进程 (Other Processes) | `7475786c-0000-4000-8000-000000000004` | composite | Refers to `终端与其他进程` |
| 内核线程 (Kernel Threads) | `7475786c-0000-4000-8000-000000000101` | rule | `ProcessKind = kernel` |
| 系统服务 (System Services) | `7475786c-0000-4000-8000-000000000102` | rule | `ProcessKind = system` |
| 桌面应用进程 (Desktop App Processes) | `7475786c-0000-4000-8000-000000000103` | rule | `ProcessKind = desktop` |
| 用户后台服务 (User Background Services) | `7475786c-0000-4000-8000-000000000104` | rule | `ProcessKind = service` |
| 终端与其他进程 (Terminal & Other) | `7475786c-0000-4000-8000-000000000105` | rule | `ProcessKind = other` |
| Flatpak 应用 (Flatpak Apps) | `7475786c-0000-4000-8000-000000000106` | rule | Flatpak sandbox detection |
| 容器内进程 (Container Processes) | `7475786c-0000-4000-8000-000000000107` | rule | Docker / Podman / Kubernetes / LXC / containerd cgroups |
| systemd 服务 (systemd Units) | `7475786c-0000-4000-8000-000000000108` | rule | cgroup contains `.service` |
| 终端会话 (Terminal Sessions) | `7475786c-0000-4000-8000-000000000109` | rule | Process has a controlling terminal |
| 无可执行路径 (No Executable Path) | `7475786c-0000-4000-8000-00000000010a` | rule | `/proc/PID/exe` is unreadable/empty |
| 高 CPU 占用 (High CPU) | `7475786c-0000-4000-8000-00000000010b` | rule | `CPU ≥ 10%` |
| 大内存占用 (High Memory) | `7475786c-0000-4000-8000-00000000010c` | rule | `RSS ≥ 1024 MB` |
| 多线程进程 (Multi-threaded) | `7475786c-0000-4000-8000-00000000010d` | rule | `Threads ≥ 16` |

## 8. Rule kinds (19)

All direct rules, user rules and built-in leaves use one of these kinds. JSON identifiers are shown in parentheses.

| Rule kind (JSON `kind`) | Value | Matches when |
| --- | --- | --- |
| 名称包含 `nameContains` | Text | Process name contains the text (case-insensitive) |
| 名称精确匹配 `nameExact` | Text | Process name equals the text (case-insensitive) |
| 名称通配符 `namePattern` | Text | Wildcard match; `*` = any run, `?` = one character (case-insensitive) |
| 命令行包含 `cmdlineContains` | Text | Full command line contains the text |
| 进程类型 `processKind` | Choice: `kernel`, `system`, `desktop`, `service`, `other` | Process kind equals the choice |
| 进程状态 `state` | Choice: `R`, `S`, `D`, `T`, `Z`, `I` | `/proc/PID/stat` state equals the letter |
| 可执行路径包含 `pathContains` | Text | Executable path contains the text |
| 可执行路径前缀 `pathPrefix` | Text | Executable path starts with the text |
| 无可执行路径 `pathEmpty` | none | Executable path is empty (often kernel threads or permission denied) |
| 运行用户 `user` | Text | User name equals the text (case-insensitive) |
| UID `uid` | Integer | Real UID equals the value |
| Cgroup 包含 `cgroupContains` | Text | cgroup path contains the text (case-insensitive) |
| 拥有控制终端 `hasTty` | none | Process has a controlling terminal (`tty_nr != 0`) |
| Flatpak 应用 `flatpak` | none | Executable under `/app/`, or cgroup/command line mentions Flatpak |
| 容器内进程 `container` | none | cgroup contains docker, libpod, kubepods, containerd, lxc, podman or machine.slice |
| systemd 服务单元 `systemdService` | none | cgroup contains `.service` |
| CPU 占用 ≥ (%) `cpuAtLeast` | Number | Current CPU% ≥ value |
| 内存占用 ≥ (MB) `memAtLeastMb` | Number | Current RSS (MB) ≥ value |
| 线程数 ≥ `threadsAtLeast` | Number | Thread count ≥ value |

Empty values on value-requiring rules are treated as vacuous and ignored inside condition groups.

## 9. Sidebar, header, settings and keyboard shortcuts

| Location | Action |
| --- | --- |
| Sidebar **全部进程 (All Processes)** | Show all processes |
| Sidebar built-in categories | Filter to that built-in category |
| Sidebar custom group row | Select the group and filter the list; hover for edit/delete |
| Sidebar **＋ 新建分组 (New Group)** | Open the group editor for a new dynamic group |
| Sidebar **系统服务 (Services)** | Open the systemd / OpenRC service page (badge = running services, or `—` before the first load) |
| Settings → **自定义规则 (Custom Rules)** tab | View built-in rules and create, edit or delete custom rules |
| Header search box | Type plain text or query conditions; **×** clears it |
| Header **列表 / 分组 (List / Groups)** | Switch between the process table and the group overview |
| Header pause button | Freeze / resume live UI updates |
| Header refresh button | Request an immediate sample |
| Header box button | Toggle **精简视图 (compact view)**; `Esc` also leaves compact view |
| Header settings button (sliders) | Open the standalone settings dialog, or bring it to the front if already open |
| Settings footer version chip | Open the standalone About dialog, or bring it to the front if already open |
| Table header | Click to sort, click again to reverse |
| Process row | Select and show details |
| Detail panel **×** / toolbar **详情 (Details)** | Close or reopen the detail panel |
| Group editor | **取消 / 创建分组 / 保存修改**; click the icon button to pick an icon; top-right type switch toggles dynamic/static |
| Settings → Custom Rules tab | **＋ 新建规则**; pencil/trash on user rules; the rule editor supports `Enter` to save and `Esc` to cancel |
| Option picker | Click an option, type in the filter box, or press `Esc` / the **×** button |
| Keyboard | `Ctrl+F` focus search; `Ctrl+N` new group; `Ctrl+,` open settings; `Esc` close picker / modal, exit compact view, or clear search; `Enter` saves from group name and rule editor inputs; inputs support standard `Ctrl+A/C/V/X`, arrow keys, Home/End and Backspace/Delete |

When an option picker is open, the editor behind it is kept in memory but temporarily hidden; choosing an option or closing the picker returns to the editor with the previous state intact.

### 9.1 Settings dialog

Open **Settings** from the sliders button at the right end of the header or with `Ctrl+,`. It is a separate, non-resizable dialog window that remembers its handle: clicking the header button again brings the existing dialog to the front instead of opening a second copy. Close it with **Done**, the top-right **×**, the window close button or `Esc`.

The window is divided into three tabs under the header — **外观 (Appearance)**, **语言 (Language)** and **自定义规则 (Custom Rules)**. **About** is intentionally not a tab: it opens as its own dialog from the version chip in the footer (see [§ 9.2](#92-about-dialog)).

| Tab | Choices | Behavior |
| --- | --- | --- |
| **Appearance** | **System**, **Dark**, **Light**; **页面显示 (Page visibility)** | Applies immediately to every open window, including the settings dialog itself and the main window behind it. Each card previews the actual palette. **System** shows the currently detected desktop appearance in its description. The same tab holds **自动隐藏不可用的页面 (Hide unavailable pages automatically)**, on by default, which hides sidebar pages whose hardware or service manager is absent (battery, GPU, NPU, storage, network, cooling, services). |
| **Language** | **System**, **简体中文**, **English** | Applies immediately to every window, including window titles, built-in rule names and descriptions, built-in categories, condition summaries, validation errors, toasts and placeholders. The System card shows the currently resolved system language. |
| **Custom Rules** | Built-in rules (read-only) and **My Rules** | Create, edit and delete custom rules in place; the editor is an overlay inside the settings window with rule-name, condition-type picker, value/choice input and current-snapshot preview. The main window updates memberships immediately. |

Details:

- **Following the system.** With **System** selected, TuxLens re-checks the desktop every ~1.8 seconds:
  - KDE/Plasma reads `$XDG_CONFIG_HOME/kdeglobals` (falling back to `~/.config/kdeglobals`), using the luminance of `[Colors:Window] BackgroundNormal` (or the `[General] ColorScheme` name).
  - Other desktops check `GTK_THEME`, GTK 3/4 `settings.ini` (`gtk-application-prefer-dark-theme`, `gtk-theme-name`), GNOME `GSettings` (`color-scheme`, then `gtk-theme`), KDE config as fallback, and `COLORFGBG`. If nothing can be detected, the original dark look is used.
  - The system language comes from `LC_ALL`, `LC_MESSAGES`, `LANG` and the `LANGUAGE` priority list; unsupported locales fall back to English. If no locale variables are present, `plasma-localerc`, `/etc/locale.conf` and `/etc/default/locale` are consulted.
- **Live language switching.** Static labels, formatted messages, summaries and built-in rules are re-evaluated on the next frame. If an editor, rule editor (in Settings or the main window) or option picker is open, its text and placeholders switch too; an open picker is rebuilt in place and keeps its filter text. Text typed into fields is never translated.
- **Your data is not translated.** Names of custom groups, user rules and static members stay exactly as entered. Starter groups are created in the UI language active when the groups file is first created.
- **Version & About.** The bottom-left footer shows the two-component version (`TuxLens 0.1`) and the active interface language. Clicking this chip opens the standalone **About** dialog (or brings its existing window to the front).
- **Saving.** Appearance, language and page-visibility changes are written immediately to `$XDG_CONFIG_HOME/tuxlens/settings.json` (atomic temp-file + rename). A failed save is shown inline in the settings dialog while the in-memory change still applies. A corrupt settings file is ignored with a log message and defaults are used. Custom rules are saved immediately to `groups.json` alongside groups; save failures keep the rule editor open with an error. See [Internals § Settings](internals.md#settings-file) for the JSON schema.

### 9.2 About dialog

The **About** window is a separate, non-resizable dialog opened from the version chip in the footer of the settings window. It follows the active theme and UI language live, and closes with **Close**, the top-right **×**, the window close button or `Esc`.

It shows:

- the TuxLens artwork, name, `Linux 资源洞察 / Linux Resource Insight` tagline, version (`0.1`) and a short description;
- a four-card feature summary (custom groups & rule library, apps & hardware monitoring, explicit process control, bilingual themes);
- project facts: version, author (`0x574859`), license (`MIT`), built with `Rust · GPUI`, platform (`Linux only`) and the config directory (`~/.config/tuxlens`);
- the upstream repository address **https://github.com/whynbnb/TuxLens** with **Open upstream repository** (opens the default browser via `xdg-open`, falling back to `gio open`) and **Copy link** actions; feedback or errors are shown in the footer notice.

## 10. Applications view

The **应用 (Apps)** tab in the header (or **应用 / Apps** in the sidebar) aggregates running desktop applications into one row per application:

- Applications are identified from `.desktop` entries under `$XDG_DATA_HOME/applications`, `$XDG_DATA_DIRS/*/applications`, Flatpak export directories and the Snap desktop directory. Executable names, process names and `StartupWMClass` are matched; `NoDisplay=true` / `Hidden=true` entries are skipped.
- Flatpak application IDs are extracted from systemd cgroups (`app-flatpak-<id>-<pid>.scope`) or `flatpak run <id>` command lines. systemd application scopes (`app-<name>-<pid>.scope`) are also resolved through desktop IDs and executable names.
- A desktop-kind process without a matching desktop entry still gets a synthetic row based on its executable, so custom launchers and scripts do not disappear.
- Columns: **应用 (Application)** with identifier, **进程 (Processes)**, **CPU** (sum of member processes, 100% = one core), **内存 (Memory)** (sum of RSS) and **磁盘 I/O** (read / write rates). The search box filters apps by localized name, identifier, executable and member process names.
- Selecting an app opens the right-hand **应用详情 (App Details)** panel: name, comment, identifier, executable, aggregate CPU / memory / disk tiles, **End / Halt / Continue / Kill** actions that target every process of the app, and the list of member processes. Clicking a process switches to its process detail panel.
- Apps are sorted by CPU usage, then memory, then name. The sidebar badge shows the number of currently listed apps.

## 11. Hardware pages

The sidebar **硬件 (Hardware)** section and the **系统 (System)** header tab open dedicated pages. The four global metric cards stay visible above every page; page contents scroll independently.

By default, pages for hardware that is not present are hidden automatically: **Battery** without a battery, **GPU** / **NPU** without that device, **Storage** with no block devices, **Network** with no non-loopback interface, **Cooling & Fans** when neither fan nor temperature sensors are exposed, and **Services** when no systemd / OpenRC manager is detected. The **自动隐藏不可用的页面 (Hide unavailable pages automatically)** toggle lives in **Settings → Appearance → 页面显示 (Page visibility)** and is on by default; turn it off to always show every page (empty pages then explain what is missing).

| Page | What it shows |
| --- | --- |
| **处理器 (Processor)** | Usage percentage, user / system split and history graph; model, logical / physical cores and sockets, architecture, virtualization (hypervisor flag / `/sys/hypervisor/type`), base frequency, max and current average frequency, cache levels (L1d / L1i / L2 / L3), system process / thread counters, allocated open file handles, hottest hwmon sensor, uptime and load; a per-core grid with usage bars and current frequency; all hwmon temperature sensors with warning colors |
| **内存 (Memory)** | Usage percentage, trend, segmented used / cache / free bar, legend; tiles for total, used, available, free, cached, buffers, shared (`Shmem`), kernel slab / reclaimable, swap total / used, anonymous pages and dirty / writeback; swap meter; detailed breakdown rows |
| **显卡 (GPU)** | One card per DRM card under `/sys/class/drm/cardN`: vendor / PCI IDs, driver, PCI slot; utilization and history graph (first GPU), VRAM used / total and percentage, GTT memory, temperature, power and cap, core and memory frequency, encoder / decoder fields when exposed, per-GPU details |
| **NPU** | One card per `/sys/class/accel/accelN`: name, driver, PCI slot and device ID, runtime power state and cumulative suspended time. When the driver does not expose utilization / memory / temperature through sysfs, the page says so instead of inventing values |
| **存储设备 (Storage)** | Aggregate read / write rates with a two-line history graph; one card per block device (`/sys/block`, loop / ram excluded) with model, `/dev` name, capacity, NVMe SSD / SSD / HDD / virtual badge, removable / read-only badges, current read / write rates, per-device I/O utilization (`io_ticks` share of the sample interval), cumulative read / written bytes, PCIe link speed when readable and mount points from `/proc/mounts` |
| **网络 (Network)** | Aggregate receive / transmit rates and history graph; one card per non-loopback interface with kind (Ethernet, Wi-Fi, bridge, VPN, virtual), up / down state, current and total RX / TX, link speed, MTU, MAC address and IPv4 / IPv6 addresses (from `getifaddrs`); Wi-Fi cards also show signal strength (dBm), link quality and noise when `/proc/net/wireless` exposes them |
| **电池 (Battery)** | Empty state on desktops; on laptops: status (charging / discharging / full / not charging), capacity and meter, power draw, estimated remaining time, health vs design capacity, charge cycles, technology, temperature, energy now / full / design, voltage, current, manufacturer and model |
| **散热与风扇 (Cooling & Fans)** | Fan speed sensors from `/sys/class/hwmon/hwmon*/fan*_input` with chip / channel labels, RPM values and relative bars, plus every hwmon temperature sensor with warning colors; an explanatory empty state appears when no fan sensor is exposed |

All hardware pages read plain `/sys` and `/proc` files; no commands such as `nvidia-smi`, `lspci` or `upower` are executed. Values that a driver does not expose are shown as `—` or with an explanatory empty state.

## 12. System services (systemd / OpenRC)

The sidebar **系统服务 (Services)** entry opens a service manager page. It detects systemd via `/run/systemd/system` (falling back to OpenRC when `/run/openrc` or `/etc/init.d` is present).

- **Listing.** On systemd the page reads system-scope and user-scope services (`systemctl list-units --type=service --all` and `systemctl list-unit-files --type=service`, plus `--user` variants). `not-found` dependency placeholders are hidden. On OpenRC it parses `rc-status --all` and derives enablement from `/etc/runlevels`. Commands run in a background worker only when the page is first opened, when **刷新 (Refresh)** is clicked, or after a control action; the result is cached in memory between refreshes.
- **Rows.** Each service shows its unit / script name, description (when available), scope badge (System / User), running state (Running, Active, Failed, Changing, Inactive), enablement state (Enabled, Disabled, Static, Masked, …) and only the actions that apply: **启动 (Start)** when inactive, **停止 (Stop)** / **重启 (Restart)** when active, **启用 (Enable)** when disabled, **禁用 (Disable)** when enabled. Masked units offer no actions.
- **Filtering.** Scope chips **全部 / 系统 / 用户 (All / System / User)** filter the list (User is disabled on OpenRC); the header search box filters by service name and description. The sidebar badge shows the number of running services.
- **Explicit confirmation.** Every action opens a confirmation dialog first. For a system service the dialog warns that administrator authorization may be requested through polkit; for a user service it notes that only the current session is affected. After confirmation the action runs asynchronously, its success or failure is reported as a toast, and the list is refreshed. TuxLens does not ship a privileged helper; systemd / polkit handle authentication when an agent is available.
- **OpenRC.** Start / stop / restart run `rc-service`, and enable / disable update the `default` runlevel through `rc-update`. OpenRC services have no description column from `rc-status`, and only the system scope is listed.

## 13. Compact summary view

The box button in the header toggles **精简视图 (compact view)**. The compact window hides the sidebar, search box, view tabs, process list, detail panel and page content, leaving:

- a minimal top bar with the host name, process count, CPU percentage, used memory and buttons for refresh, settings and leaving compact view;
- the four metric cards (CPU, memory, network throughput, load & disk) arranged in a 2×2 grid.

Sampling continues while compact; **Settings** opens its normal standalone dialog and theme / language changes apply live. TuxLens requests a smaller window (780 × 450) when entering compact view and restores the previous size when leaving it; on Wayland the compositor may keep the current window size, in which case the compact dashboard stays centered. Press `Esc` (when no modal or picker is open) or the expand button to leave.

## 14. Process control & options

> Process actions only run after an explicit click and confirmation. Sampling itself stays read-only. TuxLens sends signals directly through libc and does not escalate privileges, so actions work for processes owned by the same user; root-owned processes show a permission-denied toast or inline error.

- **End (SIGTERM)**, **Halt (SIGSTOP)**, **Continue (SIGCONT)** and **Kill (SIGKILL)** are available in the process detail panel and for whole apps in the app detail panel. Each action opens a confirmation dialog describing the effect (for End / Kill: unsaved work might be lost; for Halt: the process stays suspended until Continue). After confirming, the result is reported as a toast: success count, or the first error (permission denied / process already exited).
- **进程选项 (Process Options)** opens from the process detail panel:
  - **Niceness**: quick presets Very high (-10), High (-5), Normal (0), Low (5), Very low (10) plus − / + step buttons within `-20..19`; applied with `setpriority(PRIO_PROCESS, ...)`.
  - **CPU affinity**: one toggle chip per logical CPU plus **全部 (Toggle all)**; the current mask is read with `sched_getaffinity` and applied with `sched_setaffinity`. At least one CPU must remain selected; unreadable affinity shows an explanation instead of toggles.
  - Applying sends only changed fields. Errors (for example lowering niceness without privileges) stay visible inside the dialog, while successfully applied fields are kept.

## 15. Persistence

- State file: `$XDG_CONFIG_HOME/tuxlens/groups.json`, falling back to `~/.config/tuxlens/groups.json`.
- Preferences file: `$XDG_CONFIG_HOME/tuxlens/settings.json` (theme and language preferences, separate from user groups/rules). Missing fields default to `system`.
- First launch (no file) loads four editable starter groups: **资源大户 (Resource Hogs)** — CPU ≥ 5% OR memory ≥ 512 MB; **终端与命令行 (Terminals & CLI)** — has a TTY OR kind = other; **浏览器 (Browsers)** — name contains firefox / chrome / chromium / brave / vivaldi / opera / zen; **容器与虚拟化 (Containers & Virtualization)** — container process OR cgroup contains libvirt OR name contains qemu. They are written to disk on the first save.
- Saves are atomic (write temp file, then rename).
- Built-in rules are compiled in and never stored. On load, duplicate group/rule IDs and user rules that try to shadow built-in IDs are discarded. Built-in rule names, descriptions and category labels are generated in the active UI language.
- A corrupt `groups.json` is left untouched and reported in the log; TuxLens starts with empty groups and rules in memory. A corrupt `settings.json` falls back to default preferences (System theme, System language).
- The JSON schema, evaluation semantics and manual-editing examples are in [Internals](internals.md#data-model--json-schema).

## 16. Known limitations

- Process control is explicit and same-user only: ending, killing, halting, continuing, changing niceness or CPU affinity of another user's process fails with a permission message. There is no polkit / root helper; use the privileged steps separate from TuxLens if needed.
- Processes owned by other users may not expose `exe`, `io`, `smaps_rollup` or `fd`; the UI shows an empty path, “正在采样…” for PSS or “无权限读取” for FDs. CPU and RSS remain available.
- CPU percentages use one core = 100% (unlike default `top`, which normalizes across all cores); memory uses RSS in the list and adds PSS in the detail panel.
- Network and disk rates are deltas between samples: the first sample is zero, then updates once per second.
- Classification is a cgroup/terminal heuristic, not a security boundary. Use custom rules when you need exact definitions.
- Hardware coverage follows what Linux exposes in `/sys` and `/proc`: GPU / NPU utilization, VRAM and sensors depend on the driver; NVIDIA model names come from `/proc/driver/nvidia/gpus`; NPU pages may show only device and power state; base CPU frequency and cache sizes appear only when cpufreq / sysfs provide them; fan readings require hwmon fan inputs; Wi-Fi frequency / bitrate are not read (signal, link quality and noise come from `/proc/net/wireless`); memory hardware details that require root (such as SMBIOS slots) are not read.
- System service control relies on the `systemctl`, `rc-service` and `rc-update` commands that ship with the distribution. System-scope changes usually require polkit authorization; without a running authentication agent, the command's error is shown in a toast. OpenRC support lists system services only (`rc-status`) and uses the `default` runlevel for enable / disable; user-scope services are systemd-only.
- Compact view requests a 780 × 450 window, but on Wayland the compositor decides the final window size; the compact dashboard still renders correctly when the window stays larger. On X11 the window size change is applied directly.
- App detection is heuristic: Flatpak, systemd app scopes and `.desktop` entries cover common desktop applications; unusual launchers may appear as a synthetic executable row or under another app.
- The UI supports Simplified Chinese and English only; other system locales fall back to English. Built-in content is translated, but user-entered names (groups, rules, members) are shown as typed.
- Desktop theme/locale detection is heuristic; explicit Dark/Light or 简体中文/English choices always take precedence over System detection.

---

Continue with [Internals & Extending TuxLens](internals.md) for the data model, JSON schema, evaluation rules, architecture and how to add new rule kinds.
