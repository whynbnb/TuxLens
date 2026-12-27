# TuxLens Internals & Extending Guide

**English** · [简体中文](internals.zh-CN.md) · [Features & Usage](features.md) · [README](../README.md)

This document describes how TuxLens is put together: the data flow from `/proc` to the UI, the grouping data model and JSON schema, evaluation semantics, how to add new rule kinds or built-in rules, and how to run the debug screenshot hooks.

## Design principles

1. **Linux only, no shelling out for metrics.** Every metric and process attribute comes from `/proc`, `/sys`, `/etc/os-release` or libc calls. There is no `ps`, `top`, `lsof` or helper daemon. The only external commands are the distribution's `systemctl`, `rc-status`, `rc-service` and `rc-update`, used exclusively by the opt-in Services page in background workers when it is opened, refreshed or performs a confirmed action.
2. **Grouping logic is UI-independent.** Rules, condition trees, references and evaluation live in `src/model.rs` with no GPUI types, so they can be unit tested and extended in isolation.
3. **One evaluation engine for everything.** Built-in categories, custom dynamic groups, static groups, group references and rule references all resolve through `GroupEvaluator`.
4. **Live by construction.** Member counts, rule previews and editor draft previews are recomputed from the latest snapshot, not stored counters.
5. **Read-only sampling, explicit control.** Metrics collection never modifies the system. Signals, niceness and CPU affinity are only sent after an explicit, confirmed user action, directly through libc, and only for processes owned by the same user; service start / stop / restart / enable / disable is likewise only sent after confirmation, through the system's service manager. There is no bundled helper daemon or privilege escalation.
6. **Runtime theming and localization.** Colors resolve through semantic `theme::*()` tokens backed by a dark/light palette, and UI text goes through `i18n::tr(zh, en)` / `tf!`. Switching either global and notifying windows retranslates and recolors the next frame without restarting.

## Project layout

```text
src/
  main.rs              Window bootstrap, asset source, icon, key bindings, initial focus
  model.rs             Domain types, rules, condition tree, built-in rules, evaluator, search, localized summaries, tests
  system.rs            Linux collector: /proc parsers, classification, rate deltas, tests
  devices.rs           sysfs/proc hardware sampler: CPU topology/frequency|base|cache, fans/temps, process/thread/handle counters, memory extras, GPU, NPU, disks (incl. I/O utilization), network (incl. wireless signal), batteries, tests
  apps.rs              .desktop scanner + Flatpak/systemd app detection + per-app grouping, tests
  process_ctl.rs       libc signals, niceness, CPU affinity, tests
  store.rs             XDG config path, groups/rules load/save, sanitization, starter groups, tests
  settings.rs          Theme/language preferences, settings.json persistence, KDE/GTK/GNOME + locale detection, SettingsController, tests
  rules.rs             Shared RulesController for custom rules (persistence, reference counts, validation), tests
  services.rs          systemd / OpenRC service listing, command execution, confirmed action helpers and parser tests
  settings_window.rs   Standalone tabbed settings dialog (Appearance / Language / Custom Rules, rule editor + kind picker overlays, status, Done button, version chip opening About)
  about.rs             Standalone About window, version/author/license constants, upstream URL opener, tests
  i18n.rs              Runtime Language (Zh/En), tr(zh, en), tf! format macro and plural helper
  text_input.rs        Single-line text input entity (trimmed from GPUI's input example), theme-aware colors and placeholder updates
  theme.rs             Dark/light palettes, Appearance global, semantic color tokens, previews, fonts
  widgets.rs           Icons, icon tiles, meters, line charts, dual-line chart, core bars
  app.rs               Application state, sampler/poller, services worker poller, header, metrics, compact view, list, overview, detail panel (incl. threads), settings window handle, shortcuts
  app/modals.rs        Group editor (condition tree + static member picker), delete confirm, signal confirm, service action confirm, process options, option picker, live language refresh
  app/monitor.rs       Apps view and app detail panel, hardware pages (CPU/memory/GPU/NPU/storage/network/battery/cooling), services page, process/app/service action buttons
assets/icons/*.svg     Embedded icons, tinted through currentColor
assets/tuxlens*.svg/png App icon (assets/tuxlens.png is the embedded/packaged icon)
packaging/             me.whynbnb.tuxlens.desktop, AppStream metainfo, install.sh, release/package builders, arch/PKGBUILD
.github/workflows/     Tag-triggered release workflow (AppImage, .deb, pacman)
docs/                  Bilingual manual (this file + features) and screenshots
```

## Data flow

```text
/proc ──► Collector::sample(detail_pid) ──► SystemSnapshot ──► mpsc channel ──► UI poller (every 160 ms)
             ▲                                  │                                  │
             │ wake channel                     │ latest snapshot only             ▼
        UI refresh / select ────────────────────┘                     rebuild_view(): memberships,
                                                                      category counts, search, sorting
                                                                      history, editor previews
```

- A background thread named `tuxlens-sampler` owns the stateful `Collector`.
- Each sample reads system counters, computes deltas against the previous sample, calls `DeviceSampler::sample(dt)` for the hardware snapshot (CPU extras including fans / caches / process / thread / handle counters, GPUs, NPUs, disks, interfaces, batteries) and sends a complete `SystemSnapshot` through an `mpsc` channel.
- The first sample is sent immediately without rate deltas; a second sample follows after about 280 ms so CPU percentages are populated almost instantly. Later samples run once per second.
- The UI poller is a GPUI task that wakes every 160 ms, drains the channel and keeps only the newest snapshot. It updates history charts (CPU, memory, load, network, disk, first-GPU utilization), recomputes all group and category memberships, rebuilds the filtered/sorted row list and the per-app rows (`apps::build_app_groups`), and refreshes live previews if a group or rule editor is open.
- `AppIndex::load()` scans `.desktop` files once at startup (XDG data directories, Flatpak exports, Snap desktop directory). The app rows are rebuilt from the latest snapshot and the current search text; app names, comments and identifiers are stored per language so they follow UI language switches without rescanning.
- If the UI is paused, incoming snapshots are discarded. The sampler keeps running so its delta counters stay valid; resuming does not produce a spike.
- Selecting a process stores its PID in a shared `Arc<Mutex<Option<u32>>>` read by the sampler and sends a wake signal. The next sample also reads `smaps_rollup`, counts `/proc/PID/fd` and reads `/proc/PID/task/*/stat` for per-thread CPU breakdown for that process only, avoiding the cost on every process every second. Thread tick snapshots are cleared when the selected PID changes.
- System services are fetched on demand: `refresh_services()` spawns a `tuxlens-services` thread that runs `services::load_services()` and sends a `ServiceMessage` through an `mpsc` channel; `spawn_services_poller` polls that channel every 120 ms and updates the cached service list, error and loading state. Confirmed actions spawn a `tuxlens-service-action` thread which sends a `ServiceMessage::Action` result; the toast reports it and the list refreshes. Nothing is polled while the Services page is closed.
- Compact view is a UI-only state on the main window: polling, history and services keep running, while the render tree swaps the sidebar / workspace for a minimal header and 2×2 grid of the existing metric cards. Entering compact requests a 780 × 450 window size and leaving restores the saved size; on Wayland the compositor may keep the current size and the dashboard stays centered.
- Clicking refresh sends a wake signal; the sampler drains pending wake-ups and samples immediately.
- `SettingsController` is a shared GPUI `Entity` created before the main window. It loads `settings.json`, detects the system appearance/locale, applies the `theme` and `i18n` globals, and runs a foreground polling task (every 1.8 s) so `System` preferences follow desktop changes. The main window, the settings dialog and the About dialog observe it. On a language change the main window marks `language_dirty`; its next render updates input placeholders and rebuilds an open picker in place via `modals::refresh_language`, preserving its search text. The About dialog exposes the two-component UI version (`about::VERSION`), opens the upstream URL through `xdg-open` with a `gio open` fallback and copies it via the GPUI clipboard.
- `RulesController` is a shared GPUI `Entity` created inside `TuxLensApp::new` from the loaded state. It owns the persisted user rules plus a mirror of the main window's groups (kept in sync after group saves, deletes and process additions) so the settings **Custom Rules** tab can compute reference counts and persist `groups.json` independently. Rule changes notify the controller; the main window observes it, replaces `saved_rules`, rebuilds memberships and repaints. The latest process list is mirrored into `Arc<Mutex<Vec<ProcessInfo>>>` on each rebuild so the settings rule editor can show a live snapshot preview without sharing the sampler thread.

## Linux data sources

| Data | Source |
| --- | --- |
| CPU totals and per-core times | `/proc/stat` (`cpu` and `cpuN` lines, user/nice/system/idle/iowait/irq/softirq/steal) |
| System process / thread / handle counters | numeric entries in `/proc`, `/proc/loadavg` (total scheduling entities after `/`), `/proc/sys/fs/file-nr` (allocated file handles) |
| Memory, cache, swap | `/proc/meminfo` (`MemTotal`, `MemAvailable`, `MemFree`, `Buffers`, `Cached`, `SReclaimable`, `Shmem`, `SwapTotal`, `SwapFree`) |
| Load average | `/proc/loadavg` |
| Uptime / boot time | `/proc/uptime` |
| Network throughput | `/proc/net/dev` (all interfaces except `lo`) |
| Disk throughput | `/proc/diskstats` (physical whole disks only: `sdX`, `vdX`, `hdX`, `xvdX`, `nvmeXnY`, `mmcblkX`; partitions, loop, dm, zram are excluded) |
| Process stat | `/proc/PID/stat` (comm, state, ppid, tty_nr, utime, stime, nice, threads, starttime, vsize, rss) |
| Process memory | `/proc/PID/statm` (virtual, resident, shared; private = resident − shared) |
| Process executable | `/proc/PID/exe` symlink (empty when unreadable) |
| Command line | `/proc/PID/cmdline` (NUL-separated, joined with spaces) |
| Owner | owner UID of `/proc/PID`; names resolved from `/etc/passwd` |
| Cgroup | `/proc/PID/cgroup` (`0::/path` on cgroup v2, first hierarchy path as fallback) |
| Disk I/O per process | `/proc/PID/io` (`read_bytes`, `write_bytes`; optional) |
| Selected-process details | `/proc/PID/smaps_rollup` (`Pss`, `SwapPss`) and entry count of `/proc/PID/fd` |
| Host info | `gethostname` / `/etc/hostname`, `/etc/os-release`, `/proc/sys/kernel/osrelease`, `/proc/cpuinfo` |
| Clock tick / page size | `sysconf(_SC_CLK_TCK)`, `sysconf(_SC_PAGESIZE)` |
| CPU topology, frequency, temperatures, fans, caches | `/proc/cpuinfo` (`physical id`, `core id`, flags), `/sys/devices/system/cpu/cpu*/cpufreq/{scaling_cur_freq,cpuinfo_max_freq,base_frequency}`, `/sys/devices/system/cpu/cpu0/cache/index*/{level,type,size}`, `/sys/class/hwmon/hwmon*/{name,temp*_input,temp*_label,fan*_input,fan*_label}` |
| Memory extras | `/proc/meminfo` (`Buffers`, `Shmem`, `Slab`, `SReclaimable`, `SwapCached`, `Dirty`, `Writeback`, `AnonPages`) |
| GPU | `/sys/class/drm/card*/device/{uevent,gpu_busy_percent,mem_info_vram_*,mem_info_gtt_*,pp_dpm_mclk}` + driver symlink, `device/hwmon/*/{temp1_input,power1_average,power1_input,power1_cap,freq1_input}`, optional `/proc/driver/nvidia/gpus/*/information` for NVIDIA model names |
| NPU | `/sys/class/accel/accel*/device/{uevent,power/runtime_status,power/runtime_suspended_time}` |
| Per-disk details | `/sys/block/*/{size,removable,ro,queue/rotational,stat,device/model,device/device/current_link_speed}`, `/proc/mounts`; `stat` field 10 (`io_ticks`) gives I/O utilization per sample window |
| Per-interface details | `/sys/class/net/*/{operstate,speed,address,mtu,type,wireless,bridge,device}`, `/proc/net/dev`, `/proc/net/wireless` (Wi-Fi link quality / signal / noise), `getifaddrs` for IPv4/IPv6 |
| Battery | `/sys/class/power_supply/*` with `type=Battery` (`capacity`, `status`, `power_now` or `current_now × voltage_now`, `energy_*` / `charge_* × voltage_now`, `temp`, `cycle_count`, `technology`, manufacturer / model) |
| Applications | `.desktop` entries under `$XDG_DATA_HOME/applications`, `$XDG_DATA_DIRS/*/applications`, Flatpak export directories and `/var/lib/snapd/desktop/applications`; Flatpak IDs from systemd cgroups / `flatpak run`; systemd `app-*.scope` cgroups |
| Per-thread details (selected process) | `/proc/PID/task/*/stat` (comm, state, utime, stime, nice, priority, starttime) |
| Process control | `kill(2)`, `setpriority(PRIO_PROCESS)`, `sched_getaffinity` / `sched_setaffinity` via libc |
| System services | `systemctl [--user] list-units\|list-unit-files\|start\|stop\|restart\|enable\|disable`, `rc-status --all`, `rc-service`, `rc-update` (executed in background workers), `/etc/runlevels` enablement check |

Process CPU percent is computed as `delta_process_ticks / delta_total_cpu_ticks × ncpu × 100`, so 100% equals one fully occupied logical core. Per-thread percentages use the same formula over `/proc/PID/task/TID/stat` while the process is selected. PID reuse is detected by comparing `starttime`; a mismatched start time resets deltas. Per-process disk rates divide the byte delta by wall-clock elapsed time between samples; per-device I/O utilization is the `io_ticks` delta divided by the sample interval in milliseconds.

## Data model & JSON schema

Groups/rules state file: `$XDG_CONFIG_HOME/tuxlens/groups.json` (fallback `~/.config/tuxlens/groups.json`), written atomically via a `.tmp` file and rename. Appearance and language preferences live separately in `settings.json` (see [Settings file](#settings-file)).

Top-level document (`PersistedState`):

| Field | Type | Notes |
| --- | --- | --- |
| `version` | number | Currently `1` |
| `groups` | array of `ProcessGroup` | Custom groups in sidebar order |
| `savedRules` | array of `SavedRule` | User-defined rules only; built-ins are compiled in |

`ProcessGroup`:

| Field | Type | Notes |
| --- | --- | --- |
| `id` | UUID string | Unique; first duplicate wins if duplicated in a hand-edited file (load sanitization removes duplicates) |
| `name` | string | Blank names normalize to `未命名分组` |
| `icon` | string | One of `bolt`, `code`, `globe`, `cube`, `terminal`, `leaf`, `star`, `layers` |
| `isDynamic` | bool | `true` = condition tree, `false` = static members |
| `includeChildren` | bool | Default `true`; includes all descendants of direct matches |
| `members` | array of `{ id, name, path }` | Used by static groups. `id` is `exe:<absolute path>` or `name:<lowercase name>` |
| `condition` | `ConditionNode` | Root condition tree; always normalized to a `group` node for dynamic groups |

`ConditionNode` is a flattened object with an `id`, optional `negated` (default `false`), and a tagged `node`:

| `node` | Extra fields | Meaning |
| --- | --- | --- |
| `"group"` | `combinator`: `"any"` \| `"all"`, `children`: `ConditionNode[]` | Boolean group |
| `"rule"` | `rule`: `{ kind, value }` | Direct rule leaf |
| `"ruleRef"` | `ruleId`: UUID string | Reference to a built-in or user rule |
| `"groupRef"` | `groupId`: UUID string | Reference to another custom group |

`SavedRule`:

| Field | Type | Notes |
| --- | --- | --- |
| `id` | UUID string | User rules must not reuse a built-in ID (discarded on load) |
| `name` | string | Display name |
| `isBuiltin` | bool | Always `false` for persisted rules |
| `detail` | string | Built-in description; empty for user rules |
| `content` | `{ "type": "rule", "rule": { kind, value } }` | The only content type the UI creates for user rules |
| `content` (built-in) | `{ "type": "condition", "condition": ConditionNode }` | Composite built-in definitions such as built-in categories |

### Full example

```jsonc
// ~/.config/tuxlens/groups.json — excerpt; create groups in the UI first and inspect the file for a complete reference.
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

In this example, the group means: *container processes OR desktop processes whose name does not contain `kwin`*. The rule ID `7475786c-0000-4000-8000-000000000107` is the built-in **容器内进程 (Container Processes)** rule. After manual edits, restart TuxLens; the UI picks up the file on the next launch.

### Load sanitization and starter data

- If `groups.json` does not exist, four starter groups are built in memory (see [Features § Persistence](features.md#15-persistence)). They are not written until the first save.
- On load, groups are normalized (root condition wrapped in a `group` node if needed, blank name filled, blank icon defaulted). Duplicate group IDs and duplicate rule IDs are dropped.
- Any user rule whose ID collides with a built-in ID is dropped; built-ins always win.
- Corrupt JSON is logged and left untouched; TuxLens continues with empty in-memory groups and rules.

### Settings file

Preferences file: `$XDG_CONFIG_HOME/tuxlens/settings.json` (fallback `~/.config/tuxlens/settings.json`), written atomically through `settings.json.tmp` and rename.

| Field | Type | Values | Default |
| --- | --- | --- | --- |
| `version` | number | Currently `1` | `1` |
| `theme` | string | `"system"`, `"dark"`, `"light"` | `"system"` |
| `language` | string | `"system"`, `"zh-CN"`, `"en"` (`zh`/`chinese` and `en-US`/`english` are accepted aliases) | `"system"` |
| `autoHideUnavailable` | bool | Hide sidebar pages whose hardware / service manager is absent (battery, GPU, NPU, storage, network, cooling, services) | `true` |

```json
{
  "version": 1,
  "theme": "system",
  "language": "system",
  "autoHideUnavailable": true
}
```

- Missing fields are filled from `Settings::default()`; unknown fields are ignored. Corrupt JSON is logged and defaults are used, leaving the file untouched until the user next changes a preference.
- `SettingsController::set_theme` / `set_language` / `set_auto_hide_unavailable` update the in-memory preference, persist atomically, record any save error for the settings dialog, and notify observers. Theme and language setters also call `theme::set_appearance` / `i18n::set_language`. A theme-only change repaints; a language change additionally sets `language_dirty` in the main window so placeholders and pickers are rebuilt on the next render. The main window mirrors `auto_hide_unavailable` into `TuxLensApp::auto_hide_pages`; `device_page_available()` filters the sidebar hardware list (battery / GPU / NPU when the device list is empty, storage / network when no devices exist, cooling when neither fans nor temperature sensors are exposed) and `services_page_available()` hides Services when no systemd / OpenRC manager is detected. `rebuild_view()` calls `ensure_available_view()`, which falls back to the Processor page or the process list if the current page was just hidden; turning the preference off restores every page immediately.
- System detection (`settings.rs`): KDE/Plasma uses the perceived luminance of `[Colors:Window] BackgroundNormal` in `kdeglobals` (or the `ColorScheme` name); other desktops probe `GTK_THEME`, GTK 3/4 `settings.ini`, GNOME `GSettings` (`color-scheme`, then `gtk-theme`), KDE config and `COLORFGBG`, in that order. Locale resolution follows GNU gettext precedence (`LC_ALL`, `LC_MESSAGES`, `LANG`, `LANGUAGE`), falls back to `plasma-localerc`, `/etc/locale.conf` and `/etc/default/locale` when no variables exist, supports `zh*` → Chinese and `en*`/`C`/`POSIX` → English, and sends unsupported locales to English. When nothing theme-related is detectable the original dark palette is used.
- With **System** selected the polling task calls `refresh_system`; if the detected theme or locale changed, it updates the cached system values, re-applies runtime globals and notifies observers. Explicit Dark/Light/Chinese/English preferences ignore system changes but still update the System card descriptions.
- Locale strings are never persisted for built-in content: `builtin_rules()` now builds a fresh `Vec<SavedRule>` on every call so built-in names, details and condition summaries follow the active language. `Choice` labels also store both languages, and `RuleKind`/`ProcessKind`/`ProcessCategory` labels resolve through `tr`. User-authored group, rule and member names are data and are left untouched. Starter groups are generated in whichever language is active when no groups file exists.

Adding a new UI string: wrap static text in `i18n::tr("中文", "English")`, formatted text in `tf!("中文 {value}", "English {value}")` (both branches must use the same arguments), and plural-aware English in `i18n::plural(n, "process", "processes")`. Chinese is the default test language; keep the Chinese branch first.

## Evaluation semantics

The reference implementation is `GroupEvaluator` in `src/model.rs`.

1. **Direct rule leaf** — evaluated by `rule_matches(&ProcessInfo, &GroupRule)`. A rule that requires a value but has a blank value is *vacuous*.
2. **Vacuous conditions** — inside a condition group, vacuous children are filtered out before combining. A rule is vacuous when it requires a value and its trimmed value is empty. A `ruleRef` is vacuous if the rule is missing, its rule is vacuous, or its condition is vacuous (with a visited-rule guard). A `groupRef` is vacuous if the referenced group does not exist (even if negated). A `group` is vacuous if all its children are vacuous. A missing or vacuous rule/group reference can therefore never turn a negated node into “match everything”.
3. **Condition group** — after filtering vacuous children, `any` is true if at least one valid child is true, `all` is true if every valid child is true. If no valid children remain, the group is false **and its own negation is ignored** (negating an empty group still matches nothing).
4. **Negation** — a non-empty node negates its combined result. Leaf negation and group negation use the same `negated` flag.
5. **Rule references** — resolved live from `builtin_rules() + user rules`. A visited-rule set breaks cycles between referenced composite rules (a cycle evaluates to false).
6. **Group references** — `membership(groupId)` is resolved recursively with a visited-group set. Re-entering a group that is currently being computed returns the empty set, which breaks direct and indirect cycles. Cached memberships are reused within one evaluation pass.
7. **Direct membership** – dynamic groups match every process whose direct evaluation is true. Static groups match a process when any of its identity keys (`exe:<path>` and/or `name:<lowercase>`) equals a member ID.
8. **Descendant expansion** — if `includeChildren` is true, the direct PID set is expanded breadth-first through the snapshot's PPID→children map for both dynamic and static groups.
9. **Explicit exclusion** — only negative conditions that mean “not this” at the top level count as hard exclusions:
   - the root node itself, if negated (using the positive form of the root);
   - negated children of an `all` group, recursively.
   A negated child of an `any` group is normal positive inclusion (`A OR NOT B`) and is not a hard exclusion. The final membership is `expanded_direct_matches − excluded`, so an excluded process is removed even if it would have been pulled in as a descendant.
10. **Built-in categories** — one synthetic group is created per built-in category, keyed by the category's built-in rule ID and using that rule's condition. The same `GroupEvaluator` computes their memberships; they never expand descendants.
11. **Adding a process to a dynamic group** (`ProcessGroup::add_process`):
    - the new leaf is `名称包含 <process name>` (or `可执行路径包含 <exe>` if the name is blank);
    - if the root is non-negated and uses `any`, a duplicate non-negated direct leaf returns `false`; otherwise the leaf is appended;
    - if the root is `all` or is negated, the old tree and the new leaf are wrapped in a new non-negated `any` group, regardless of duplicate text inside the old tree, guaranteeing the process matches afterwards;
    - for static groups, the process's executable identity is appended if not already present.

### Complexity

For each snapshot, every group's membership is evaluated once and cached. Each rule tree traversal is linear in the number of nodes per process, and descendant expansion is linear in processes. With a few dozen groups and a few hundred processes this is comfortably under a millisecond-scale recomputation budget alongside the once-per-second `/proc` scan; the UI never computes memberships during painting.

## Built-in rule catalog and IDs

IDs are generated from `Uuid::from_u128(0x7475786c_0000_4000_8000_000000000000 + index)` and must never change once published, because saved groups reference them.

| Index | Hex suffix | Constant | Rule |
| --- | --- | --- | --- |
| 1 | `…0001` | `RULE_CAT_SYSTEM` | 系统核心 (composite) |
| 2 | `…0002` | `RULE_CAT_DESKTOP` | 桌面应用 (composite) |
| 3 | `…0003` | `RULE_CAT_SERVICE` | 用户服务 (composite) |
| 4 | `…0004` | `RULE_CAT_OTHER` | 其他进程 (composite) |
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
| 0x10b | `…010b` | `RULE_HIGH_CPU` | 高 CPU 占用 (≥ 10%) |
| 0x10c | `…010c` | `RULE_HIGH_MEM` | 大内存占用 (≥ 1024 MB) |
| 0x10d | `…010d` | `RULE_MANY_THREADS` | 多线程进程 (≥ 16) |

All IDs share the prefix `7475786c-0000-4000-8000-000000000` followed by the four-digit suffix in the table (for example `7475786c-0000-4000-8000-000000000107`). The full names and meanings are listed in [Features § Built-in rule reference](features.md#7-built-in-rule-reference-17).

## Extending TuxLens

### Adding a new rule kind

Suppose you want to add a rule like “listening on TCP port” (`Listening`).

1. **Model enum and registry** — in `src/model.rs`:
   - add `Listening` to `RuleKind` and `RuleKind::ALL` (this drives picker order);
   - add arms in `RuleKind::id` (`"listening"`), `group` (“Linux 特性”), `title`, `description`, `value_mode` (`ValueMode::Number`), `placeholder` and `default_value`;
   - add a description arm in `describe_rule` if the generic numeric description is not clear enough.
2. **Matcher** — add a branch in `rule_matches(process, rule)`.
3. **UI decoration** — in `src/app/modals.rs`, add arms to `rule_kind_icon` and `rule_kind_color`. This only affects the editor and pickers.
4. **Data, if needed** — if the rule needs a new process attribute, add the field to `ProcessInfo` in `src/model.rs`, fill it in `Collector::read_process` in `src/system.rs` (for example from `/proc/net/tcp*` + `/proc/PID/fd`), update test fixtures in `model::tests::proc` and `system::tests`, and read it in the new matcher branch.
5. **Tests** — extend `every_rule_kind_matches_expected_process_fields` with positive and negative assertions, plus any parser tests for new data sources. Run `cargo test` and `cargo check` (the project keeps both warning-free).

No changes are needed in the condition tree, evaluator, JSON schema, group editor, or picker: those are generic over `RuleKind`. You can confirm this by checking that `RuleKind` is only exhaustively matched in `rule_kind_icon`, `rule_kind_color`, and the model methods listed above.

### Adding a built-in rule

In `src/model.rs::builtin_rules()`:

- add a `leaf_builtin(id, name, detail, kind, value)` for a single-condition rule, or a `builtin_rule(id, name, detail, SavedRuleContent::Condition { condition })` for a composite rule;
- add a new stable constant using the next unused index (for example `0x10e`) and update the table above;
- if it should be selectable as a built-in category, also add the category to `ProcessCategory` / `ProcessCategory::ALL`, `category_rule_id`, `category_condition`, the built-in categories, the sidebar, and the group overview.

### Adding a new category for end users

No code is required: create a group in the UI, combine conditions, save. For manual JSON editing, copy the group structure from the example above and restart TuxLens. A group ID only needs to be a valid unique UUID; node IDs only need to be unique within their tree.

### Starter groups

`starter_groups()` in `src/model.rs` builds the in-memory examples used when no state file exists. Edit it to change what new users see. Existing users are unaffected because their file already exists.

## Development & screenshots

```bash
cargo run                     # debug build
cargo test                    # 52 unit tests
cargo check                   # warning-free
cargo build --release         # optimized binary at target/release/tuxlens
./packaging/install.sh        # build + install for the current user
./packaging/build-release.sh  # AppImage + .deb + pacman package into dist/
```

### Packaging & desktop integration

- **Application ID.** `APP_ID = "me.whynbnb.tuxlens"` (`src/main.rs`) is passed as `app_id` to every GPUI window (main, settings, About). GPUI maps it to the Wayland `xdg_toplevel.set_app_id` and to X11 `WM_CLASS` (instance and class). The same string names the desktop entry (`packaging/me.whynbnb.tuxlens.desktop`), its `StartupWMClass` / `Icon`, the hicolor icon (`me.whynbnb.tuxlens.png`) and the AppStream component (`packaging/me.whynbnb.tuxlens.metainfo.xml`). KDE / GNOME therefore group the main and settings windows and resolve the correct launcher icon. The executable stays `tuxlens` (`Exec=tuxlens`) and config files remain under `~/.config/tuxlens`.
- **Shared payload.** Every package installs the same tree: `/usr/bin/tuxlens`, `/usr/share/applications/me.whynbnb.tuxlens.desktop`, `/usr/share/icons/hicolor/256x256/apps/me.whynbnb.tuxlens.png`, `/usr/share/metainfo/me.whynbnb.tuxlens.metainfo.xml` and `/usr/share/licenses/me.whynbnb.tuxlens/LICENSE` (`stage_common_tree` in `packaging/common.sh`). The per-user `install.sh` installs the equivalent files under `~/.local` and removes stale `tuxlens.desktop` / `tuxlens.png` files from older installs.
- **Formats.** `packaging/build-release.sh [--formats appimage,deb,pacman] [--skip-build]` runs `cargo build --release --locked` once, then delegates to:
  - `build-appimage.sh` — creates `TuxLens.AppDir` (root desktop file, icon, `.DirIcon`, `AppRun -> usr/bin/tuxlens`) and runs `appimagetool` (auto-downloaded to `target/tools/` as `appimagetool-<arch>.AppImage` if absent, run with `--appimage-extract-and-run` so FUSE is not required) to produce `dist/me.whynbnb.tuxlens-<version>-<arch>.AppImage`.
  - `build-deb.sh` — stages the payload plus `DEBIAN/control`, `md5sums`, `postinst`/`postrm` (refresh desktop, icon and AppStream caches) and `/usr/share/doc/me.whynbnb.tuxlens/copyright`; builds with `dpkg-deb --root-owner-group` when present and otherwise writes an `ar` archive containing `debian-binary`, `control.tar.xz` and `data.tar.xz`. Output: `dist/me.whynbnb.tuxlens_<version>-<rel>_<arch>.deb`.
  - `build-pacman.sh` — stages the payload next to `packaging/arch/PKGBUILD`, substitutes `pkgver` / `pkgrel` / `arch`, and runs `makepkg --force --noconfirm --cleanbuild` as a normal user with `PKGDEST=dist`. Output: `dist/me.whynbnb.tuxlens-<version>-<rel>-<arch>.pkg.tar.zst`. Runtime dependencies are `glibc`, `gcc-libs`, `libxcb`, `libxkbcommon`, `libxkbcommon-x11`, `libglvnd`, `vulkan-icd-loader` and `wayland`; the package provides/conflicts `tuxlens`.
  - The script finishes by writing `dist/SHA256SUMS`. `VERSION` and `PKGREL` environment variables can override the version read from `Cargo.toml` and the packaging release (`1`). When bumping a release, keep the `Cargo.toml` version, `packaging/me.whynbnb.tuxlens.metainfo.xml` `<release>` entry and `packaging/arch/PKGBUILD` default in sync.
- **CI.** `.github/workflows/release.yml` triggers on `v*` tags. The Ubuntu 24.04 job validates the desktop file and AppStream metadata, then builds the AppImage and `.deb`; the `archlinux:base-devel` container job builds the pacman package as a non-root user; the final job merges both artifact sets, regenerates `SHA256SUMS` and attaches everything to the GitHub Release. Building the `.deb` / AppImage on Ubuntu rather than Arch keeps their glibc requirement at the runner's baseline.

Test suites cover wildcard matching, descendant expansion, hard exclusions, `any`-negation inclusion, group references and cycles, rule-library references and live updates, built-in categories, static groups, process-adding semantics (including duplicate leaves under negated roots), empty/negated groups, dangling references, search syntax and size parsing, JSON round-trips including camelCase node reference fields, persistence sanitization, settings serialization and preference resolution, KDE/GTK theme detection and locale fallback, `/proc` stat parsing (including priority), CPU delta math, disk filtering, classification examples, meminfo parsing and extra memory fields, CPU topology parsing, cache size / loadavg / wireless parsing, GPU DPM frequency parsing, network kind classification, `.desktop` parsing, Flatpak / cgroup ID extraction, app grouping and filtering, self CPU-affinity reading, real SIGSTOP / SIGCONT / SIGTERM delivery to a child process, About version/upstream metadata consistency with `Cargo.toml`, rule-value validation, and systemd unit / unit-file / OpenRC `rc-status` parsing plus service state helpers.

### Debug demo hooks

Debug builds (`debug_assertions`) support `TUXLENS_DEMO` to open a specific UI state at startup and to add in-memory demo rules/groups for screenshots. Release builds compile this code out (`strings target/release/tuxlens | grep TUXLENS_DEMO` is empty).

| Value | Effect |
| --- | --- |
| `overview` | Open the group overview page with the detail panel closed |
| `edit-group` | Add an in-memory nested group “桌面重负载” (desktop-only or high-CPU-not-kwin or Firefox rule reference) and open its editor |
| `picker` | Open that editor and its condition-kind picker |
| `new-group` | Open an empty new dynamic group editor |
| `new-static` | Open the group editor switched to static members |
| `delete` | Open the delete confirmation for the first group |
| `rule-library` | Add two in-memory sample rules and open Settings on the **Custom Rules** tab |
| `edit-rule` | Add the sample rules and open the rule editor for “Firefox 家族” inside Settings |
| `new-rule` | Add the sample rules and open a blank rule editor inside Settings |
| `settings` | Open the standalone settings dialog |
| `about` | Open the standalone About dialog |
| `apps` | Open the Apps view |
| `app-detail` | Open the Apps view and select the first listed app after the first snapshot |
| `cpu`, `memory`, `gpu`, `npu`, `storage`, `network`, `battery`, `cooling` (or `fans`) | Open the corresponding hardware page |
| `services` | Open the Services page and start loading the real systemd / OpenRC service list |
| `compact` | Enter Compact view (used with a source build to capture the compact dashboard) |
| `select` | Select the best-matching running process after the first snapshot (see below) |
| `process-options` | Select the process (via `TUXLENS_SELECT`) and open its Process Options dialog |
| `signal` | Select the process (via `TUXLENS_SELECT`) and open the End Process confirmation dialog without confirming |

`select` pairs with `TUXLENS_SELECT=<substring>` (default `firefox`) to choose the non-kernel process with the largest RSS whose name contains the substring, and with `TUXLENS_DEMO_SCROLL=<pixels>` to scroll the detail panel for screenshots. Combined with `TUXLENS_DEMO=...`, debug builds also accept `TUXLENS_DEMO_SWITCH=en-light|en-dark|zh-light|zh-dark`, which calls the settings controller after 1.5 s while the selected demo state (for example an open picker or the settings dialog) stays on screen, validating live theme/language switching and the picker rebuild. Demo data is never saved automatically; saving from a demo editor would persist it, so use a temporary `XDG_CONFIG_HOME` when experimenting. (`TUXLENS_DEMO_SWITCH` does persist the simulated preferences to `settings.json`.)

The screenshots in `docs/` were produced with these hooks on KDE Wayland. `main.png`, `overview.png`, `editor.png`, `rules.png`, `rule-editor.png`, `apps.png`, `cpu.png`, `gpu.png`, `storage.png`, `network.png`, `services.png`, `cooling.png`, `compact.png` and `about.png` show the dark theme in Chinese; `settings.png` and `main-en-light.png` show the English UI with the light theme and were captured as active windows. Both language versions of the manual share the same screenshots.

## Design decisions and limitations

- **Why keep sampling while paused?** Pausing only freezes the view. The sampler keeps reading `/proc` so its previous tick/byte counters stay close to the current time; otherwise CPU and I/O deltas after a long pause would be averaged over the entire paused interval.
- **Why PSS/FD only for the selected process?** `smaps_rollup` and `/proc/PID/fd` are relatively expensive and often restricted; doing them for hundreds of processes every second is wasteful and noisy. The detail panel samples the selected PID on the next wake-up.
- **Why `read_bytes` / `write_bytes`?** They reflect actual storage I/O rather than page-cache reads, matching what a user expects from “disk I/O” for a process. They may be unavailable for processes owned by other users.
- **Why heuristic process kinds?** Linux has no universal “GUI app” flag. systemd cgroup scopes and controlling terminals provide a useful cross-desktop signal. The kind is deliberately just a rule value, so users can override it with direct rules.
- **Why are dangling references vacuous?** Treating a missing group reference as an explicit condition would let `NOT (deleted group)` match every process after a deletion. Making missing references vacuous keeps deletions predictable and surfaces invalid nodes in summaries as “已失效的分组引用”.
- **Why no composite user rules in the UI?** The data model supports `SavedRuleContent::Condition` (used by built-in categories), and group references already provide reusable boolean trees without a second nesting mechanism. A future UI could expose composite user rules without changing the schema.
- **Why globals for theme and language?** Every view already rebuilds its element tree per frame from `theme::*()` getters and `i18n::tr` calls. A pair of process-wide atomics (active palette + active language) avoids threading a context object through hundreds of existing helpers and closures; a theme or language change simply swaps the atomics and notifies windows. The settings dialog previews both palettes through `theme::preview_palette` without changing the active one.
- **Why parse `.desktop` files ourselves?** TuxLens avoids a GTK / GIO dependency, so the Apps view uses a small `.desktop` parser and XDG directory scan cached once at startup. Matching combines Flatpak IDs, systemd app scopes, executable names and process names, with a synthetic executable row as fallback so custom launchers never vanish.
- **Process control without a daemon.** Signals, niceness and affinity go straight through libc (`kill`, `setpriority`, `sched_getaffinity` / `sched_setaffinity`). The UI only calls them after a confirmation dialog, reports permission errors inline / as toasts, and deliberately does not include a polkit or setuid helper. Actions therefore cover the current user's processes; root-owned processes require doing the privileged step outside TuxLens.
- **Why best-effort hardware pages?** Linux exposes GPUs, NPUs, batteries, fans and sensors through heterogeneous sysfs layouts. Each collector is defensive: missing files become `None`, pages show empty states or `—`, and NPU and Cooling pages explicitly state when the driver exposes no fan / utilization interface. Hardware pages execute no external probing commands.
- **Why commands for services?** Linux service managers expose authoritative state through D-Bus / control tools rather than readable files, and TuxLens avoids adding a D-Bus / polkit client stack. The Services page therefore invokes `systemctl` / `rc-status` in background threads only when opened, refreshed or acting after confirmation, parses the stable `--no-legend --plain` output, and delegates authorization to the desktop's normal polkit agent. No privileged helper ships with TuxLens.
- **Why a compact view inside the same window?** Keeping one window and one app state means sampling, history, services and preference subscriptions keep working with no extra window lifecycle. On Wayland the compositor controls the final window size, so compact mode focuses on replacing the workspace with the summary dashboard and requests a smaller size only as a hint.
- **Why a separate window instead of another modal?** The main window already layers modals, pickers and toasts; real GPUI dialog windows (`WindowKind::Dialog`, same `app_id = me.whynbnb.tuxlens` as the main window) keep settings and About independent, let the user see the main window recolor and retranslate live behind them, and are tracked by window handles (`TuxLensApp::settings_window`, `SettingsWindow::about_window`) so buttons refocus an existing dialog instead of opening duplicates. Settings itself is split into Appearance / Language / Custom Rules tabs; About stays a separate dialog from the footer instead of a tab.
- **Why a shared RulesController?** Custom rules are edited in the settings window but evaluated in the main window (groups, category membership, rule pickers). A small GPUI entity gives both windows one source of truth and live notifications without coupling the two window structs; the settings window only keeps a process-list snapshot for editor previews.
- **UI language** — Simplified Chinese and English are first-class UI languages; unsupported system locales fall back to English. Built-in content switches live, while user-entered names stay as typed. Adding a language means extending `i18n::Language` and supplying a branch in `tr`/`tf!`; the current two-language helper keeps call sites compact.

## License

MIT
