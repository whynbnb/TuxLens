# TuxLens

**TuxLens** 是一个用 **Rust + GPUI** 编写的 **Linux 专属资源查看器**。它借鉴了 SwiftInsight 的核心思路 —— 把进程按你自己的方式归类 —— 但所有数据采集、分类逻辑和规则类型都重新为 Linux（`/proc`、cgroup、systemd、Flatpak、容器）设计，不包含任何 macOS / Windows 代码。

> 一句话重点：**自定义分组引擎**。你可以用可嵌套的 `AND / OR / NOT` 条件树、规则库引用、分组引用、静态成员和“包含子进程”来创建任意分类，实时查看命中数量，并随时点开查看内容。

![TuxLens 主界面](docs/main.png)

## 功能

- **系统总览**：CPU（总体 + 每核活跃条）、内存（已用 / 缓存 / 趋势）、网络吞吐、负载、磁盘 I/O，全部来自 `/proc`，无外部命令。
- **进程列表**：CPU%、RSS 内存、线程、PID、用户、类型；点击表头排序；实时搜索与条件查询；每秒自动刷新，可暂停 / 立即刷新。
- **进程详情**：命令行、可执行路径、cgroup、父进程、启动时间、Nice、状态、终端、文件描述符数量、RSS / PSS / 私有 / 共享 / 虚拟 / Swap 内存拆分、进程 CPU 与内存趋势。
- **自定义分组**（核心）：
  - 动态条件树：`满足任一 (OR)` / `满足全部 (AND)` / `非 (NOT)`，条件组可嵌套组合（编辑器支持最多 4 层嵌套，JSON 结构本身不限制深度）；
  - 19 种 Linux 原生规则：名称、命令行、路径、用户 / UID、进程类型、状态、cgroup、终端、Flatpak、容器、systemd、CPU / 内存 / 线程阈值等；
  - **规则库**：把常用条件保存为命名规则，在任意分组中通过“引用规则”复用，修改一次全部同步；内置规则只读；
  - **引用分组**：在条件树里直接引用另一个分组，成员变化实时同步；循环引用会被安全截断；
  - **静态分组**：按可执行路径固定成员（不要求进程正在运行才能保留）；
  - **包含子进程**：匹配到的进程自动带上所有后代；条件树中的显式“非”条件可硬排除，优先级高于子进程展开；
  - 编辑器内**实时预览**命中数量和示例进程。
- **分组总览**：内置分类与自定义分组的进程数、CPU、内存汇总、条件摘要、Top 进程，一键进入列表。
- **内置分类**：系统核心 / 桌面应用 / 用户服务 / 其他进程。侧栏分类、总览卡片和自定义分组引用使用**同一套规则引擎**。
- **从进程建组**：在详情面板把进程加入已有分组（动态组自动追加一条 `名称包含` 条件；当根节点是 `AND` 或被取反时，自动包一层 `OR` 保证新进程一定命中），或“新建并加入”。
- **持久化**：分组、规则库保存到 `~/.config/tuxlens/groups.json`；首次启动会载入 4 个可直接编辑 / 删除的示例分组，首次保存后写入该文件。
- **Linux 专属**：只支持 Wayland / X11 下的 Linux 桌面；原生窗口图标、`.desktop` 文件与安装脚本见下文。

| 分组总览 | 分组编辑器 | 规则库 |
| --- | --- | --- |
| ![分组总览](docs/overview.png) | ![分组编辑器](docs/editor.png) | ![规则库](docs/rules.png) |

> 以上截图由 debug 构建的演示数据生成（`TUXLENS_DEMO=...`，见“开发与截图”），发布构建不包含这些入口，也不会写入演示数据。

## 快速开始

环境要求：Linux（Wayland 或 X11）、Rust（支持 edition 2024，建议 1.85+；本项目在 1.103 nightly 上开发）、`clang` / `cmake` / `pkg-config`，以及 GPUI 在 Linux 上需要的图形与字体库（`libxkbcommon`、`wayland`、`fontconfig`、`freetype2`、Vulkan 或 EGL 驱动等）。

```bash
# 开发运行
cargo run

# 运行测试（规则引擎、求值、搜索、/proc 解析、持久化）
cargo test

# 发布构建
cargo build --release
./target/release/tuxlens
```

安装到当前用户（二进制 + 图标 + 桌面菜单项）：

```bash
./packaging/install.sh
# 之后可在应用菜单搜索 “TuxLens”，或直接运行 tuxlens
```

`install.sh` 会安装到 `~/.local/bin/tuxlens`、`~/.local/share/applications/tuxlens.desktop` 与 hicolor 图标目录；请确保 `~/.local/bin` 在 `PATH` 中。

## 使用说明

### 1. 创建自己的分类

1. 点击左侧“自定义分组”的 **＋**（或“分组”总览页的“新建分组”）。
2. 填写名称、选择图标，保持“动态规则”。
3. 在条件树里：
   - 用 **＋ 条件** 添加一条规则；
   - 用 **＋ 条件组** 添加嵌套条件组，在组内切换 `满足任一 OR` / `满足全部 AND`；
   - 用 **非 / 取反** 对单个规则或整个条件组取反；
   - 用 **引用规则** 引用规则库里的命名规则或内置规则（例如“容器内进程”“高 CPU 占用”）；
   - 用 **引用分组** 把另一个自定义分组当作条件。
4. 观察底部 **实时预览** 的命中数量，保存后列表会自动筛选到该分组。

右侧详情面板底部会把当前进程与所有自定义分组对比：已匹配的显示“已匹配”，否则可以点“加入”，或者“新建并加入”直接为该进程建组。

**示例**：新建“我的高负载桌面应用”，设为 `满足全部 AND`：

```text
满足全部 (AND)
├── 进程类型 = 桌面应用
├── 非：名称包含 "kwin"          ← 显式排除，且优先于“包含子进程”
└── 满足任一 (OR)
    ├── 内存占用 ≥ 200 MB
    └── CPU 占用 ≥ 2.5%
```

### 2. 规则库

左侧“规则库”中：

- **内置规则**（17 条）只读，被内置分类和自定义分组共享，可被“引用规则”选用；
- **我的规则** 可以新建、编辑、删除。新建时选择条件类型、填写匹配值，编辑器会显示当前快照的命中预览；
- 被分组引用的规则不能直接删除（先移除引用）；**修改规则会立即同步到所有引用它的分组**，无需逐一编辑。

### 3. 静态分组

在分组编辑器右上角切换到“静态成员”：

- 搜索并勾选当前进程，按**可执行路径**固定成员（没有路径的按名称）；
- 当前未运行的成员会以“当前未运行”置顶保留，可随时取消勾选移除；
- “包含子进程”同样适用于静态分组。

### 4. 搜索语法

搜索框支持普通文本（匹配名称、路径、命令行、用户、PID），也支持用空格组合的 AND 条件：

| 写法 | 含义 |
| --- | --- |
| `firefox` | 文本包含 `firefox` |
| `cpu>5`、`cpu>=10`、`cpu!=0` | CPU%（100% = 单核满载，多线程可超过 100%） |
| `mem>500MB`、`mem>=1GB`、`mem>800` | RSS 内存（省略单位时为 MB） |
| `threads>20`、`pid<1000`、`pid=4973`、`nice<0` | 线程 / PID / Nice |
| `user=root`、`user:why` | 运行用户 |
| `name:chrome`、`path:/opt/`、`cmd:--type=` | 名称 / 路径 / 命令行包含 |
| `kind:desktop` | 类型：`kernel` `system` `desktop` `service` `other` |
| `state:R` | `/proc/PID/stat` 状态字母 |
| `re:web co`、`/^kworker/` | 正则匹配（匹配名称 / 路径 / 命令行 / 用户 / PID） |

非法表达式会在工具栏给出提示，不会让列表变空。按 `Esc` 清空搜索（有弹窗时则关闭当前弹窗 / 选择器）。

### 5. 关键操作速查

| 位置 | 操作 |
| --- | --- |
| 列表表头 | 点击排序；再次点击切换升降序 |
| 进程行 | 点击选中并在右侧显示详情 |
| 详情面板右上角 × / 工具栏“详情” | 关闭 / 重新打开详情面板（关闭后列表获得更多横向空间） |
| 顶栏列表 / 分组 | 切换进程列表与分组总览 |
| 顶栏暂停 / 刷新 | 冻结当前数据 / 立即重新采样 |
| 侧栏分组行悬停 | 编辑 / 删除图标 |
| 总览分组卡片 | “查看 N 个进程”进入列表；铅笔 / 垃圾桶编辑 / 删除 |
| 快捷键 | `Ctrl+F` 聚焦搜索框；`Ctrl+N` 新建分组；`Esc` 关闭弹窗 / 选择器 / 清空搜索 |
| 弹窗 | 输入框中 `Enter` 保存（规则编辑器 / 分组名称） |

## 自定义分组的数据模型与求值

一个分组（`ProcessGroup`）要么是动态条件树，要么是静态成员列表，两者都有 `includeChildren`（默认 `true`）。

条件节点（`ConditionNode`）有四种：

| 节点 | 含义 |
| --- | --- |
| `group` | 条件组：`combinator: "any" \| "all"` + 子节点列表，可带 `negated` |
| `rule` | 直接规则：`{ kind, value }` |
| `ruleRef` | 引用规则库中的某条规则（内置或自定义） |
| `groupRef` | 引用另一个分组，成员实时同步 |

```jsonc
// ~/.config/tuxlens/groups.json（节选，完整示例建议先在界面里创建再查看）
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
        "id": "a3c1a1f0-2222-4222-8222-222222222222",
        "negated": false, "node": "group", "combinator": "any",
        "children": [
          { "id": "c0000001-3333-4333-8333-333333333333", "negated": false,
            "node": "ruleRef",
            "ruleId": "7475786c-0000-4000-8000-000000000107" },
          { "id": "c0000002-4444-4444-8444-444444444444", "negated": false,
            "node": "group", "combinator": "all",
            "children": [
              { "id": "c0000003-5555-4555-8555-555555555555", "negated": false,
                "node": "rule",
                "rule": { "kind": "processKind", "value": "desktop" } },
              { "id": "c0000004-6666-4666-8666-666666666666", "negated": true,
                "node": "rule",
                "rule": { "kind": "nameContains", "value": "kwin" } }
            ]
          }
        ]
      }
    }
  ],
  "savedRules": [
    { "id": "d0000001-7777-4777-8777-777777777777", "name": "Firefox 家族",
      "isBuiltin": false, "detail": "",
      "content": { "type": "rule",
        "rule": { "kind": "namePattern", "value": "*firefox*" } } }
  ]
}
```

求值语义（实现见 `src/model.rs::GroupEvaluator`）：

1. **叶子规则**按 `ProcessInfo` 字段匹配；需要值但值为空的规则视为“真空条件”（vacuous），会从条件组中忽略。
2. **条件组**：过滤掉真空子节点后，`any` 任一为真、`all` 全部为真；空条件组为假。
3. **取反**：节点自身结果取反。
4. **规则引用 / 分组引用**实时求值；`visiting` 集合阻断规则之间、分组之间的循环引用（循环分支视为不匹配）。引用已删除的规则或分组视为失效条件（vacuous），即使被取反也不会意外匹配全部进程。
5. **包含子进程**：根据当前快照的 PPID 关系，把直接命中集合 BFS 展开到所有后代。
6. **显式排除**：位于根部的取反节点，以及 `all` 组下的取反子节点（递归），构成排除集合；最终结果 = `展开后的命中集合 - 排除集合`。`any` 组下的取反是正向包含（`A OR NOT B`），不会全局硬排除。
7. 内置四个分类（系统核心 / 桌面应用 / 用户服务 / 其他进程）由内置规则引用组合而成，与自定义分组走同一个 `GroupEvaluator`。
8. 新增进程到动态分组时：追加一条“名称包含进程名”的规则；若根节点是 `all` 或被取反，则把旧条件树与新规则包进一个非取反的 `any` 组，保证新进程一定命中。

### 进程类型判定（`src/system.rs::classify_process`）

| 类型 | 判定（简化） |
| --- | --- |
| 内核线程 `kernel` | PID 2 或 kthreadd 的后代，无命令行、无可执行路径 |
| 系统服务 `system` | cgroup 位于 `init.scope` / `system.slice`（不在 `user.slice` 内） |
| 桌面应用 `desktop` | cgroup 位于 `app.slice` / `session.slice` / `app-*.scope` / Flatpak / Snap，且没有控制终端；`/app`、`/opt`、`/snap` 下的无终端进程作为兜底 |
| 用户服务 `service` | 其余位于 `user.slice` / `user@UID.service` 下的后台守护进程 |
| 其他进程 `other` | 拥有控制终端的命令行进程（例如终端里的 shell / 编辑器 / 服务）以及其他兜底 |

分类是启发式的：不同桌面环境 / 启动方式的 cgroup 结构可能不同。你可以在自定义分组里直接使用 `Cgroup 包含`、`拥有控制终端`、`可执行路径前缀` 等规则覆盖或补充；`kind:desktop` 这类查询和“进程类型”规则始终与这张表一致。

## 扩展：添加一个新的规则类型

分组逻辑与 UI 解耦，新增规则只需要改 `src/model.rs` 并补测试：

1. 在 `RuleKind` 枚举和 `RuleKind::ALL` 中加入新变体（例如 `Listening` 监听端口）。
2. 更新 `RuleKind` 的 `id` / `title` / `description` / `value_mode`（文本、数字、单选或无值）/ `placeholder` / `group` / `default_value`。
3. 在 `rule_matches(process, rule)` 中加入匹配分支。
4. 在 `src/app/modals.rs` 的 `rule_kind_icon` / `rule_kind_color` 中给它选一个图标和颜色（仅影响 UI）。
5. 运行 `cargo test`，并在 `every_rule_kind_matches_expected_process_fields` 中补一条断言。

如果新规则依赖 `ProcessInfo` 里还没有的数据，在 `src/system.rs::Collector::read_process` 中从 `/proc` 读取并填入字段即可；规则求值器和编辑器不需要知道采集细节。要把它做成“内置分类可引用”的内置规则，在 `src/model.rs` 的 `builtin_rules()` 中追加一条 `leaf_builtin(...)` 或组合条件，并分配一个固定的内置 UUID。

给最终用户“添加一个分类”则不需要写代码：在界面里新建分组、组合条件、保存；或者按上面的 JSON 结构手动编辑 `~/.config/tuxlens/groups.json`（重启生效）。

## 项目结构

```text
src/
  main.rs              应用入口、GPUI 窗口、字体输入键位绑定、窗口图标
  model.rs             领域模型：进程信息、规则、条件树、分组、内置规则库、求值器、搜索、摘要（+ 单元测试）
  system.rs            Linux 采集器：/proc/stat、meminfo、loadavg、net/dev、diskstats、/proc/PID/*、smaps_rollup（+ 测试）
  store.rs             XDG 配置持久化、首次启动示例分组、加载清洗（+ 测试）
  text_input.rs        单行文本输入实体（基于 GPUI 官方 input 示例精简）
  theme.rs             配色、字体、分类 / 分组图标颜色
  widgets.rs           图标、卡片、进度条、折线图 Canvas、双线网络图、核心活跃条
  app.rs               应用状态、采样线程与轮询、顶栏 / 指标 / 列表 / 分组总览 / 详情面板、事件处理
  app/modals.rs        分组编辑器（条件树 + 静态成员）、规则库、规则编辑器、删除确认、通用选项选择器
assets/icons/*.svg     内嵌 SVG 图标（currentColor 着色）
assets/tuxlens*.svg/png 应用图标
packaging/             .desktop 文件与 install.sh
docs/                  README 截图
```

数据流：`tuxlens-sampler` 后台线程每秒（或收到刷新 / 选中事件时）调用 `Collector::sample(detail_pid)`，通过 channel 把 `SystemSnapshot` 发给 UI；UI 的异步轮询任务每 160ms 取最新快照，更新历史曲线、重算所有分组 / 分类成员、刷新当前列表与编辑器预览。暂停时 UI 丢弃快照，但采样线程继续维护差分计数器，恢复后不会出现异常尖峰。

## 开发与截图

```bash
cargo test                 # 28 个单元测试
cargo check                # 无 warning
TUXLENS_DEMO=edit-group cargo run    # debug 构建：直接打开带嵌套条件/规则引用的分组编辑器
```

`TUXLENS_DEMO` 仅在 `debug_assertions` 下编译（发布构建中不存在），可选值：`overview`、`edit-group`、`picker`、`new-group`、`new-static`、`delete`、`rule-library`、`edit-rule`、`new-rule`、`select`（配合 `TUXLENS_SELECT=firefox` 与 `TUXLENS_DEMO_SCROLL=560`）。这些入口只在内存里添加演示规则 / 分组，不会自动写盘；README 的截图正是这样生成的。

## 已知边界

- 只读查看器：不提供结束进程 / 改 nice 等写操作，避免误操作。
- 其他用户的进程可能读不到 `exe`、`io`、`smaps_rollup`、`fd`；此时路径为空、PSS 显示“正在采样…”或 FD 显示“无权限读取”，CPU / RSS 仍可正常读取。
- CPU% 口径为单核 100%（多线程进程可超过 100%），与 `top` 默认口径不同；内存默认使用 RSS，选中进程后额外显示 PSS。
- 网络 / 磁盘速率来自 `/proc/net/dev` 与 `/proc/diskstats` 的差分，首次采样为 0，之后每秒更新。
- 分类是 cgroup / 终端启发式，不是安全边界；需要精确归类时请用自定义规则覆盖。

## 许可

MIT
