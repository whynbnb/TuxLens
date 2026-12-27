//! TuxLens main application: state, actions and the primary window views.

mod modals;
mod monitor;

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, ParentElement, Render, ScrollHandle,
    SharedString, Stateful, Styled, Subscription, Task, TitlebarOptions, UniformListScrollHandle,
    Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px,
    rgba, size, uniform_list,
};
use uuid::Uuid;

use crate::apps::{self, AppGroup, AppIndex};
use crate::i18n::{self, Language};
use crate::model::*;
use crate::process_ctl::SignalAction;
use crate::rules::RulesController;
use crate::services::{ServiceAction, ServiceInfo, ServiceManager, ServiceMessage, ServiceScope};
use crate::settings::SettingsController;
use crate::settings_window::SettingsWindow;
use crate::store;
use crate::system::{self, Collector};
use crate::text_input::*;
use crate::tf;
use crate::theme;
use crate::widgets::*;

use crate::text_input::{
    Backspace, Copy as CopyAction, Cut, Delete, End, Home, Left, Paste, Right, SelectAll,
    SelectLeft, SelectRight, ShowCharacterPalette,
};

const HISTORY_LEN: usize = 48;
const SIDEBAR_WIDTH: f32 = 236.0;
const DETAIL_WIDTH: f32 = 328.0;

// Table column widths (shared by header and rows).
const COL_KIND: f32 = 76.0;
const COL_CPU: f32 = 84.0;
const COL_MEM: f32 = 92.0;
const COL_THREADS: f32 = 54.0;
const COL_PID: f32 = 64.0;
const COL_USER: f32 = 82.0;

// ---------------------------------------------------------------------------
// UI state types
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainView {
    List,
    Overview,
    Apps,
    Device(DevicePage),
    Services,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevicePage {
    Cpu,
    Memory,
    Gpu,
    Npu,
    Storage,
    Network,
    Battery,
    Cooling,
}

impl DevicePage {
    pub const ALL: [DevicePage; 8] = [
        DevicePage::Cpu,
        DevicePage::Memory,
        DevicePage::Gpu,
        DevicePage::Npu,
        DevicePage::Storage,
        DevicePage::Network,
        DevicePage::Battery,
        DevicePage::Cooling,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DevicePage::Cpu => i18n::tr("处理器", "Processor"),
            DevicePage::Memory => i18n::tr("内存", "Memory"),
            DevicePage::Gpu => i18n::tr("显卡", "GPU"),
            DevicePage::Npu => "NPU",
            DevicePage::Storage => i18n::tr("存储设备", "Storage"),
            DevicePage::Network => i18n::tr("网络", "Network"),
            DevicePage::Battery => i18n::tr("电池", "Battery"),
            DevicePage::Cooling => i18n::tr("散热与风扇", "Cooling & Fans"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            DevicePage::Cpu => "cpu",
            DevicePage::Memory => "memory",
            DevicePage::Gpu => "monitor",
            DevicePage::Npu => "sparkles",
            DevicePage::Storage => "disk",
            DevicePage::Network => "network",
            DevicePage::Battery => "bolt",
            DevicePage::Cooling => "fan",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Selection {
    All,
    Category(ProcessCategory),
    Group(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Cpu,
    Memory,
    Name,
    Kind,
    Threads,
    Pid,
    User,
}

#[derive(Clone, Copy, Debug)]
pub struct SortState {
    pub key: SortKey,
    pub desc: bool,
}

impl Default for SortState {
    fn default() -> Self {
        Self {
            key: SortKey::Cpu,
            desc: true,
        }
    }
}

#[derive(Clone, Debug)]
pub enum InputBinding {
    Search,
    EditorName,
    EditorCandidateSearch,
    EditorRuleValue(Uuid),
    PickerSearch,
}

#[derive(Clone, Copy, Debug)]
pub enum InputSubmit {
    None,
    SaveGroup,
    Search,
}

#[derive(Clone)]
pub struct AppCandidate {
    pub id: String,
    pub name: String,
    pub path: String,
    pub count: usize,
    pub kind: ProcessKind,
}

pub struct GroupEditorState {
    pub draft_id: Uuid,
    pub is_new: bool,
    pub name: String,
    pub icon: String,
    pub is_dynamic: bool,
    pub condition: ConditionNode,
    pub members: Vec<GroupMember>,
    pub include_children: bool,
    pub preview_count: usize,
    pub preview_names: Vec<String>,
    pub candidate_search: String,
    pub candidates: Vec<AppCandidate>,
    pub name_input: Entity<TextInput>,
    pub candidate_input: Option<Entity<TextInput>>,
    pub value_inputs: HashMap<Uuid, Entity<TextInput>>,
    pub scroll: ScrollHandle,
    pub notice: Option<String>,
}

impl GroupEditorState {
    pub fn to_group(&self) -> ProcessGroup {
        let name = self.name.trim();
        ProcessGroup {
            id: self.draft_id,
            name: if name.is_empty() {
                i18n::tr("未命名分组", "Untitled Group").into()
            } else {
                name.to_string()
            },
            icon: if self.icon.is_empty() {
                "layers".into()
            } else {
                self.icon.clone()
            },
            is_dynamic: self.is_dynamic,
            condition: self.condition.clone(),
            members: self.members.clone(),
            include_children: self.include_children,
        }
    }
}

pub struct ProcessOptionsState {
    pub pid: u32,
    pub name: String,
    pub orig_nice: i32,
    pub orig_affinity: Vec<bool>,
    pub nice: i32,
    pub affinity: Vec<bool>,
    pub affinity_supported: bool,
    pub notice: Option<String>,
}

pub enum Modal {
    None,
    GroupEditor(GroupEditorState),
    ConfirmDeleteGroup {
        group_id: Uuid,
        name: String,
    },
    ConfirmSignal {
        pids: Vec<u32>,
        target: String,
        is_app: bool,
        action: SignalAction,
    },
    ProcessOptions(ProcessOptionsState),
    ConfirmService {
        service: ServiceInfo,
        action: ServiceAction,
    },
}

#[derive(Clone, Debug)]
pub enum PickerAction {
    NodeRuleKind(Uuid),
    NodeRuleRef(Uuid),
    NodeNewRuleRef(Uuid),
    NodeGroupRef(Uuid),
    NodeNewGroupRef(Uuid),
    NodeChoice(Uuid),
    GroupIcon,
}

#[derive(Clone)]
pub struct PickerOption {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub color: Hsla,
    pub badge: Option<String>,
}

pub struct PickerState {
    pub title: String,
    pub action: PickerAction,
    pub options: Vec<PickerOption>,
    pub selected: Option<String>,
    pub search: String,
    pub search_input: Entity<TextInput>,
    pub scroll: ScrollHandle,
}

pub struct Toast {
    pub message: String,
    pub at: Instant,
    pub color: Hsla,
}

pub struct History {
    pub cpu: VecDeque<f32>,
    pub mem: VecDeque<f32>,
    pub load: VecDeque<f32>,
    pub rx: VecDeque<f32>,
    pub tx: VecDeque<f32>,
    pub disk_read: VecDeque<f32>,
    pub disk_write: VecDeque<f32>,
    pub gpu: VecDeque<f32>,
}

impl History {
    fn new() -> Self {
        Self {
            cpu: VecDeque::from([0.0]),
            mem: VecDeque::from([0.0]),
            load: VecDeque::from([0.0]),
            rx: VecDeque::from([0.0]),
            tx: VecDeque::from([0.0]),
            disk_read: VecDeque::from([0.0]),
            disk_write: VecDeque::from([0.0]),
            gpu: VecDeque::from([0.0]),
        }
    }

    fn push(&mut self, snapshot: &SystemSnapshot) {
        fn push_cap<T>(queue: &mut VecDeque<T>, value: T) {
            queue.push_back(value);
            while queue.len() > HISTORY_LEN {
                queue.pop_front();
            }
        }
        push_cap(&mut self.cpu, snapshot.cpu_usage.clamp(0.0, 100.0));
        push_cap(&mut self.mem, snapshot.mem_used_percent().clamp(0.0, 100.0));
        push_cap(&mut self.load, snapshot.load1);
        push_cap(&mut self.rx, snapshot.net_rx_bps as f32);
        push_cap(&mut self.tx, snapshot.net_tx_bps as f32);
        push_cap(&mut self.disk_read, snapshot.disk_read_bps as f32);
        push_cap(&mut self.disk_write, snapshot.disk_write_bps as f32);
        push_cap(&mut self.gpu, snapshot.devices.primary_gpu_busy());
    }
}

#[derive(Clone)]
struct RowView {
    pid: u32,
    name: String,
    path: String,
    kind: ProcessKind,
    cpu: f32,
    mem: u64,
    threads: u32,
    user: String,
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

pub struct TuxLensApp {
    snapshot: SystemSnapshot,
    pid_index: HashMap<u32, usize>,
    groups: Vec<ProcessGroup>,
    saved_rules: Vec<SavedRule>,
    memberships: HashMap<Uuid, HashSet<u32>>,
    category_memberships: HashMap<ProcessCategory, HashSet<u32>>,
    rows: Vec<u32>,
    selection: Selection,
    view: MainView,
    last_device: DevicePage,
    app_index: AppIndex,
    app_rows: Vec<AppGroup>,
    detail_app: Option<String>,
    search: String,
    search_error: Option<String>,
    sort: SortState,
    selected_pid: Option<u32>,
    detail_open: bool,
    history: History,
    detail_cpu_hist: VecDeque<f32>,
    detail_mem_hist: VecDeque<u32>,
    paused: bool,
    last_updated: Option<Instant>,
    modal: Modal,
    picker: Option<PickerState>,
    toast: Option<Toast>,
    settings: Entity<SettingsController>,
    settings_window: Option<WindowHandle<SettingsWindow>>,
    rules: Entity<RulesController>,
    rule_preview: Arc<Mutex<Vec<ProcessInfo>>>,
    services: Vec<ServiceInfo>,
    services_loading: bool,
    services_loaded: bool,
    services_error: Option<String>,
    services_scope_filter: u8,
    services_tx: Sender<ServiceMessage>,
    services_scroll: ScrollHandle,
    compact: bool,
    normal_window_size: Option<gpui::Size<gpui::Pixels>>,
    ui_language: Language,
    auto_hide_pages: bool,
    language_dirty: bool,
    detail_pid: Arc<Mutex<Option<u32>>>,
    wake_tx: Sender<()>,
    root_focus: FocusHandle,
    search_input: Entity<TextInput>,
    list_scroll: UniformListScrollHandle,
    overview_scroll: ScrollHandle,
    apps_scroll: ScrollHandle,
    device_scroll: ScrollHandle,
    detail_scroll: ScrollHandle,
    #[cfg(debug_assertions)]
    demo_select_name: Option<String>,
    #[cfg(debug_assertions)]
    demo_app_detail: bool,
    #[cfg(debug_assertions)]
    demo_process_action: Option<&'static str>,
    #[cfg(debug_assertions)]
    debug_env_applied: bool,
    _task: Task<()>,
    _services_task: Task<()>,
    _settings_sub: Subscription,
    _rules_sub: Subscription,
}

impl TuxLensApp {
    pub fn new(settings: Entity<SettingsController>, cx: &mut Context<Self>) -> Self {
        let (groups, saved_rules) = store::load_state();
        let detail_pid = Arc::new(Mutex::new(None));
        let (snap_tx, snap_rx) = mpsc::channel::<SystemSnapshot>();
        let (wake_tx, wake_rx) = mpsc::channel::<()>();
        let detail_for_thread = detail_pid.clone();
        thread::Builder::new()
            .name("tuxlens-sampler".into())
            .spawn(move || sampler_loop(detail_for_thread, snap_tx, wake_rx))
            .expect("spawn sampler thread");

        let search_input = build_text_input(
            cx,
            i18n::tr(
                "搜索进程或应用，或 cpu>5 mem>500MB",
                "Search processes or apps, or cpu>5 mem>500MB",
            ),
            "",
            InputBinding::Search,
            InputSubmit::Search,
        );

        let task = spawn_snapshot_poller(cx, snap_rx);
        let (services_tx, services_rx) = mpsc::channel::<ServiceMessage>();
        let services_task = spawn_services_poller(cx, services_rx);
        let root_focus = cx.focus_handle();
        let settings_sub = cx.observe(&settings, |this, _, cx| {
            // The controller has already updated the runtime language/theme
            // globals. If the language changed, defer text-field placeholder
            // and picker updates to the next render, where a Window is
            // available. A theme-only change just repaints.
            this.auto_hide_pages = this.settings.read(cx).auto_hide_unavailable();
            if i18n::language() != this.ui_language {
                this.language_dirty = true;
                this.search_error = None;
            }
            this.rebuild_view();
            cx.notify();
        });

        let settings_autohide = settings.read(cx).auto_hide_unavailable();
        let rules = cx.new(|_| RulesController::new(groups.clone(), saved_rules.clone()));
        let rules_sub = cx.observe(&rules, |this, rules, cx| {
            let latest = rules.read(cx).saved_rules().to_vec();
            if latest != this.saved_rules {
                this.saved_rules = latest;
                this.rebuild_view();
                cx.notify();
            }
        });
        let rule_preview = Arc::new(Mutex::new(Vec::new()));

        let mut app = Self {
            snapshot: SystemSnapshot::empty(),
            pid_index: HashMap::new(),
            groups,
            saved_rules,
            memberships: HashMap::new(),
            category_memberships: HashMap::new(),
            rows: Vec::new(),
            selection: Selection::All,
            view: MainView::List,
            last_device: DevicePage::Cpu,
            app_index: apps::AppIndex::load(),
            app_rows: Vec::new(),
            detail_app: None,
            search: String::new(),
            search_error: None,
            sort: SortState::default(),
            selected_pid: None,
            detail_open: true,
            history: History::new(),
            detail_cpu_hist: VecDeque::new(),
            detail_mem_hist: VecDeque::new(),
            paused: false,
            last_updated: None,
            modal: Modal::None,
            picker: None,
            toast: None,
            settings,
            settings_window: None,
            rules,
            rule_preview,
            services: Vec::new(),
            services_loading: false,
            services_loaded: false,
            services_error: None,
            services_scope_filter: 0,
            services_tx,
            services_scroll: ScrollHandle::new(),
            compact: false,
            normal_window_size: None,
            ui_language: i18n::language(),
            auto_hide_pages: settings_autohide,
            language_dirty: false,
            detail_pid,
            wake_tx,
            root_focus,
            search_input,
            list_scroll: UniformListScrollHandle::new(),
            overview_scroll: ScrollHandle::new(),
            apps_scroll: ScrollHandle::new(),
            device_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            #[cfg(debug_assertions)]
            demo_select_name: None,
            #[cfg(debug_assertions)]
            demo_app_detail: false,
            #[cfg(debug_assertions)]
            demo_process_action: None,
            #[cfg(debug_assertions)]
            debug_env_applied: false,
            _task: task,
            _services_task: services_task,
            _settings_sub: settings_sub,
            _rules_sub: rules_sub,
        };
        app.rebuild_view();
        app
    }

    /// Debug-build-only hooks used to capture documentation screenshots:
    /// `TUXLENS_DEMO=overview|edit-group|picker|new-group|new-static|delete|rule-library|edit-rule|new-rule|settings|about|select`.
    /// `TUXLENS_DEMO_SWITCH=en-light|en-dark|zh-light|zh-dark` simulates a
    /// settings change while a demo state is open. Release builds compile this out.
    #[cfg(debug_assertions)]
    fn apply_debug_env(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(demo) = std::env::var("TUXLENS_DEMO") else {
            return;
        };

        // Add a few in-memory demo rules so the rule library / picker previews
        // look representative. They are only persisted if the user saves.
        let rule_id = if matches!(
            demo.as_str(),
            "edit-group" | "rule-library" | "edit-rule" | "new-rule" | "picker"
        ) {
            let firefox = SavedRule::user_rule(
                i18n::tr("Firefox 家族", "Firefox Family"),
                GroupRule::new(RuleKind::NamePattern, "*firefox*"),
            );
            let heavy = SavedRule::user_rule(
                i18n::tr("大内存进程", "Large Memory Apps"),
                GroupRule::new(RuleKind::MemAtLeastMb, "500"),
            );
            let id = firefox.id;
            let heavy_id = heavy.id;
            self.saved_rules.push(firefox);
            self.saved_rules.push(heavy);
            let demo_rules = self.saved_rules.clone();
            self.rules.update(cx, |rules, cx| {
                // Mirror the demo rules without persistence via transient insert.
                for rule in demo_rules
                    .into_iter()
                    .filter(|r| r.id == id || r.id == heavy_id)
                {
                    rules.add_transient_rule(rule, cx);
                }
            });
            Some(id)
        } else {
            None
        };

        let demo_group_id = if matches!(demo.as_str(), "edit-group" | "picker") {
            let mut group = ProcessGroup::new_dynamic(i18n::tr("桌面重负载", "Heavy Desktop"));
            group.icon = "code".into();
            let mut not_kwin = ConditionNode::simple_rule(RuleKind::NameContains, "kwin");
            not_kwin.negated = true;
            group.condition = ConditionNode::group(
                Combinator::Any,
                vec![
                    ConditionNode::group(
                        Combinator::All,
                        vec![
                            ConditionNode::simple_rule(RuleKind::ProcessKind, "desktop"),
                            ConditionNode::simple_rule(RuleKind::MemAtLeastMb, "200"),
                        ],
                    ),
                    ConditionNode::group(
                        Combinator::All,
                        vec![
                            not_kwin,
                            ConditionNode::simple_rule(RuleKind::CpuAtLeast, "1.5"),
                        ],
                    ),
                    rule_id
                        .map(ConditionNode::rule_ref)
                        .unwrap_or_else(|| ConditionNode::rule_ref(RULE_CONTAINER)),
                ],
            );
            let id = group.id;
            self.groups.insert(0, group);
            Some(id)
        } else {
            None
        };

        self.rebuild_view();
        match demo.as_str() {
            "overview" => {
                self.view = MainView::Overview;
                self.detail_open = false;
            }
            "apps" => {
                self.view = MainView::Apps;
                self.detail_open = false;
            }
            "cpu" | "memory" | "gpu" | "npu" | "storage" | "network" | "battery" | "cooling"
            | "fans" => {
                let page = match demo.as_str() {
                    "cpu" => DevicePage::Cpu,
                    "memory" => DevicePage::Memory,
                    "gpu" => DevicePage::Gpu,
                    "npu" => DevicePage::Npu,
                    "storage" => DevicePage::Storage,
                    "network" => DevicePage::Network,
                    "battery" => DevicePage::Battery,
                    _ => DevicePage::Cooling,
                };
                self.last_device = page;
                self.view = MainView::Device(page);
                self.detail_open = false;
            }
            "services" => {
                self.view = MainView::Services;
                self.detail_open = false;
                self.refresh_services(cx);
            }
            "compact" => {
                self.compact = true;
                self.normal_window_size = Some(window.bounds().size);
                let compact_size = size(px(780.), px(450.));
                window.defer(cx, move |window, _cx| window.resize(compact_size));
            }
            "edit-group" => {
                if let Some(id) = demo_group_id {
                    self.open_group_editor(Some(id), window, cx);
                }
            }
            "picker" => {
                if let Some(id) = demo_group_id {
                    self.open_group_editor(Some(id), window, cx);
                    if let Modal::GroupEditor(editor) = &self.modal {
                        if let Some(first_child) = editor.condition.children().first() {
                            let node_id = first_child.id;
                            self.open_editor_kind_picker(node_id, window, cx);
                        }
                    }
                }
            }
            "new-group" => self.open_group_editor(None, window, cx),
            "new-static" => {
                self.open_group_editor(None, window, cx);
                self.set_editor_dynamic(false, cx);
            }
            "delete" => {
                if let Some(id) = self.groups.first().map(|g| g.id) {
                    self.open_confirm_delete_group(id, window, cx);
                }
            }
            "settings" => self.open_settings_window(window, cx),
            "about" => {
                let controller = self.settings.clone();
                let opening = crate::about::open_about_window(controller, window.bounds(), cx);
                cx.spawn(async move |_this, _cx| {
                    let _ = opening.await;
                })
                .detach();
            }
            "rule-library" => {
                self.open_settings_window_rules(window, None, cx);
            }
            "edit-rule" => {
                self.open_settings_window_rules(window, rule_id.map(Some), cx);
            }
            "new-rule" => self.open_settings_window_rules(window, Some(None), cx),
            "select" => {
                self.demo_select_name =
                    Some(std::env::var("TUXLENS_SELECT").unwrap_or_else(|_| "firefox".into()));
            }
            "app-detail" => {
                self.view = MainView::Apps;
                self.detail_open = false;
                self.demo_app_detail = true;
            }
            "process-options" | "signal" => {
                self.demo_select_name =
                    Some(std::env::var("TUXLENS_SELECT").unwrap_or_else(|_| "firefox".into()));
                self.demo_process_action = Some(if demo == "process-options" {
                    "options"
                } else {
                    "signal"
                });
            }
            _ => {}
        }

        // Debug-only: simulate changing preferences from the settings dialog
        // while another UI state is open, to validate live theme/language
        // switching and picker rebuilding in screenshots.
        // `TUXLENS_DEMO_SWITCH=en-light|en-dark|zh-light|zh-dark`.
        if let Ok(target) = std::env::var("TUXLENS_DEMO_SWITCH") {
            let settings = self.settings.clone();
            cx.spawn(async move |_this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let _ = settings.update(cx, |controller, cx| {
                    let (language, theme) = match target.as_str() {
                        "en-dark" => (
                            crate::settings::LanguagePreference::English,
                            crate::settings::ThemePreference::Dark,
                        ),
                        "zh-light" => (
                            crate::settings::LanguagePreference::Chinese,
                            crate::settings::ThemePreference::Light,
                        ),
                        "zh-dark" => (
                            crate::settings::LanguagePreference::Chinese,
                            crate::settings::ThemePreference::Dark,
                        ),
                        _ => (
                            crate::settings::LanguagePreference::English,
                            crate::settings::ThemePreference::Light,
                        ),
                    };
                    controller.set_language(language, cx);
                    controller.set_theme(theme, cx);
                });
            })
            .detach();
        }
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Data pipeline
    // -----------------------------------------------------------------------

    fn rebuild_index(&mut self) {
        self.pid_index.clear();
        for (index, process) in self.snapshot.processes.iter().enumerate() {
            self.pid_index.insert(process.pid, index);
        }
    }

    pub(super) fn sync_rule_groups(&mut self, cx: &mut Context<Self>) {
        let groups = self.groups.clone();
        self.rules
            .update(cx, |rules, cx| rules.set_groups(groups, cx));
    }

    fn rebuild_view(&mut self) {
        *self.rule_preview.lock().unwrap() = self.snapshot.processes.clone();
        self.memberships =
            compute_group_memberships(&self.groups, &self.snapshot.processes, &self.saved_rules);
        self.category_memberships =
            compute_category_memberships(&self.snapshot.processes, &self.saved_rules);

        // Keep selection valid after deletions.
        if let Selection::Group(id) = self.selection {
            if !self.groups.iter().any(|g| g.id == id) {
                self.selection = Selection::All;
            }
        }

        let query = match SearchQuery::parse(&self.search) {
            Ok(query) => {
                self.search_error = None;
                Some(query)
            }
            Err(err) => {
                self.search_error = Some(err);
                None
            }
        };

        let member_filter: Option<&HashSet<u32>> = match &self.selection {
            Selection::All => None,
            Selection::Category(category) => self.category_memberships.get(category),
            Selection::Group(id) => self.memberships.get(id),
        };

        let mut rows: Vec<&ProcessInfo> = self
            .snapshot
            .processes
            .iter()
            .filter(|process| member_filter.map_or(true, |set| set.contains(&process.pid)))
            .filter(|process| query.as_ref().map_or(true, |q| q.matches(process)))
            .collect();

        let key = self.sort.key;
        let desc = self.sort.desc;
        rows.sort_by(|a, b| {
            let ordering = match key {
                SortKey::Cpu => a.cpu_percent.total_cmp(&b.cpu_percent),
                SortKey::Memory => a.rss_bytes.cmp(&b.rss_bytes),
                SortKey::Name => a
                    .name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.pid.cmp(&b.pid)),
                SortKey::Kind => kind_rank(a.kind)
                    .cmp(&kind_rank(b.kind))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                SortKey::Threads => a.threads.cmp(&b.threads),
                SortKey::Pid => a.pid.cmp(&b.pid),
                SortKey::User => a
                    .user
                    .to_lowercase()
                    .cmp(&b.user.to_lowercase())
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            };
            let ordering = if desc { ordering.reverse() } else { ordering };
            ordering.then_with(|| a.pid.cmp(&b.pid))
        });
        self.rows = rows.into_iter().map(|p| p.pid).collect();
        self.app_rows =
            apps::build_app_groups(&self.snapshot.processes, &self.app_index, &self.search);
        self.ensure_available_view();
    }

    /// Whether a hardware page should be offered in the sidebar right now.
    /// With automatic hiding enabled (the default), pages whose hardware is
    /// absent are omitted; disabling the preference shows every page.
    fn device_page_available(&self, page: DevicePage) -> bool {
        if !self.auto_hide_pages {
            return true;
        }
        let devices = &self.snapshot.devices;
        match page {
            DevicePage::Cpu | DevicePage::Memory => true,
            DevicePage::Gpu => !devices.gpus.is_empty(),
            DevicePage::Npu => !devices.npus.is_empty(),
            DevicePage::Storage => !devices.disks.is_empty(),
            DevicePage::Network => !devices.networks.is_empty(),
            DevicePage::Battery => !devices.batteries.is_empty(),
            DevicePage::Cooling => {
                !devices.cpu.fans.is_empty() || !devices.cpu.temperatures.is_empty()
            }
        }
    }

    fn services_page_available(&self) -> bool {
        !self.auto_hide_pages || crate::services::detect_manager().is_some()
    }

    /// If automatic hiding is on and the current page just became unavailable
    /// (hardware disappeared, or the preference was switched on), fall back to
    /// the Processor page or the process list.
    fn ensure_available_view(&mut self) {
        if !self.auto_hide_pages {
            return;
        }
        if let MainView::Device(page) = self.view {
            if !self.device_page_available(page) {
                self.last_device = DevicePage::Cpu;
                self.view = MainView::Device(DevicePage::Cpu);
            }
        }
        if self.view == MainView::Services && !self.services_page_available() {
            self.view = MainView::List;
        }
        if !self.device_page_available(self.last_device) {
            self.last_device = DevicePage::Cpu;
        }
    }

    fn on_snapshot(&mut self, snapshot: SystemSnapshot, cx: &mut Context<Self>) {
        if snapshot.processes.is_empty() && self.snapshot.processes.is_empty() {
            // Still apply metrics (very early in boot / restricted /proc).
        }
        self.snapshot = snapshot;
        self.rebuild_index();
        self.last_updated = Some(Instant::now());
        self.history.push(&self.snapshot);

        if let Some(pid) = self.selected_pid {
            let sample = self.find_process(pid).map(|process| {
                (
                    process.cpu_percent,
                    (process.rss_bytes / (1024 * 1024)).min(u32::MAX as u64) as u32,
                )
            });
            if let Some((cpu, mem_mb)) = sample {
                self.detail_cpu_hist.push_back(cpu);
                while self.detail_cpu_hist.len() > 40 {
                    self.detail_cpu_hist.pop_front();
                }
                self.detail_mem_hist.push_back(mem_mb);
                while self.detail_mem_hist.len() > 40 {
                    self.detail_mem_hist.pop_front();
                }
            } else {
                self.selected_pid = None;
                *self.detail_pid.lock().unwrap() = None;
                self.detail_cpu_hist.clear();
                self.detail_mem_hist.clear();
            }
        }
        self.rebuild_view();

        // If the editor is open, keep previews / candidates fresh with live data.
        self.refresh_open_editor_after_snapshot(cx);
        #[cfg(debug_assertions)]
        {
            if let Some(wanted) = self.demo_select_name.clone() {
                let needle = wanted.to_lowercase();
                let pid = self
                    .snapshot
                    .processes
                    .iter()
                    .filter(|p| {
                        p.kind != ProcessKind::Kernel && p.name.to_lowercase().contains(&needle)
                    })
                    .max_by_key(|p| p.rss_bytes)
                    .map(|p| p.pid);
                if let Some(pid) = pid {
                    self.demo_select_name = None;
                    self.select_process(pid, cx);
                    if let Some(action) = self.demo_process_action.take() {
                        if let Some((name, _)) = self
                            .find_process(pid)
                            .map(|process| (process.name.clone(), process.pid))
                        {
                            if action == "options" {
                                self.open_process_options(pid, name, cx);
                            } else {
                                self.open_confirm_signal(
                                    vec![pid],
                                    name,
                                    false,
                                    SignalAction::Term,
                                    cx,
                                );
                            }
                        }
                    }
                    if let Ok(offset) = std::env::var("TUXLENS_DEMO_SCROLL") {
                        if let Ok(offset) = offset.parse::<f32>() {
                            self.detail_scroll
                                .set_offset(gpui::point(px(0.), px(-offset)));
                        }
                    }
                }
            }
            if self.demo_app_detail {
                if let Some(key) = self.app_rows.first().map(|app| app.key.clone()) {
                    self.demo_app_detail = false;
                    self.select_app(key, cx);
                }
            }
        }
        cx.notify();
    }

    fn refresh_open_editor_after_snapshot(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.modal, Modal::GroupEditor(_)) {
            return;
        }
        let Modal::GroupEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        editor.candidates = build_candidates(&self.snapshot.processes);
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        self.ensure_editor_inputs(cx);
    }

    pub fn find_process(&self, pid: u32) -> Option<&ProcessInfo> {
        self.pid_index
            .get(&pid)
            .and_then(|index| self.snapshot.processes.get(*index))
            .filter(|p| p.pid == pid)
    }

    // -----------------------------------------------------------------------
    // Toasts & background
    // -----------------------------------------------------------------------

    pub fn show_toast(&mut self, message: impl Into<String>, color: Hsla) {
        self.toast = Some(Toast {
            message: message.into(),
            at: Instant::now(),
            color,
        });
    }

    fn clear_expired_toast(&mut self) -> bool {
        if let Some(toast) = &self.toast {
            if toast.at.elapsed() > Duration::from_millis(2800) {
                self.toast = None;
                return true;
            }
        }
        false
    }

    // -----------------------------------------------------------------------
    // Inputs
    // -----------------------------------------------------------------------

    fn handle_input_change(&mut self, binding: InputBinding, text: &str, cx: &mut Context<Self>) {
        match binding {
            InputBinding::Search => {
                self.search = text.to_string();
                self.rebuild_view();
            }
            InputBinding::EditorName => {
                if let Modal::GroupEditor(editor) = &mut self.modal {
                    editor.name = text.to_string();
                    editor.notice = None;
                }
            }
            InputBinding::EditorCandidateSearch => {
                if let Modal::GroupEditor(editor) = &mut self.modal {
                    editor.candidate_search = text.to_string();
                }
            }
            InputBinding::EditorRuleValue(node_id) => {
                if let Modal::GroupEditor(mut editor) =
                    std::mem::replace(&mut self.modal, Modal::None)
                {
                    if let Some(node) = editor.condition.find_mut(node_id) {
                        if let NodeKind::Rule { rule } = &mut node.kind {
                            rule.value = text.to_string();
                        }
                    }
                    editor.notice = None;
                    self.refresh_group_preview(&mut editor);
                    self.modal = Modal::GroupEditor(editor);
                }
            }
            InputBinding::PickerSearch => {
                if let Some(picker) = &mut self.picker {
                    picker.search = text.to_string();
                }
            }
        }
        cx.notify();
    }

    fn handle_input_submit(
        &mut self,
        submit: InputSubmit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match submit {
            InputSubmit::SaveGroup => self.save_group_editor(window, cx),
            InputSubmit::None | InputSubmit::Search => {}
        }
    }

    fn ensure_editor_inputs(&mut self, cx: &mut Context<Self>) {
        let Modal::GroupEditor(editor) = &self.modal else {
            return;
        };
        // Candidate search input exists only while the static member picker is shown.
        let need_candidate_input = !editor.is_dynamic && editor.candidate_input.is_none();
        let mut needed_values: Vec<(Uuid, String)> = Vec::new();
        collect_text_value_nodes(&editor.condition, &mut needed_values);
        let needed_values: Vec<(Uuid, String)> = needed_values
            .into_iter()
            .filter(|(id, _)| !editor.value_inputs.contains_key(id))
            .collect();

        if !need_candidate_input && needed_values.is_empty() {
            return;
        }
        if need_candidate_input {
            let input = build_text_input(
                cx,
                i18n::tr("搜索进程名称或路径…", "Search process name or path…"),
                "",
                InputBinding::EditorCandidateSearch,
                InputSubmit::None,
            );
            if let Modal::GroupEditor(editor) = &mut self.modal {
                editor.candidate_input = Some(input);
            }
        }
        for (node_id, initial) in needed_values {
            let input = build_text_input(
                cx,
                i18n::tr("填写匹配值…", "Enter a match value…"),
                initial,
                InputBinding::EditorRuleValue(node_id),
                InputSubmit::None,
            );
            if let Modal::GroupEditor(editor) = &mut self.modal {
                editor.value_inputs.insert(node_id, input);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Navigation / filters / sorting
    // -----------------------------------------------------------------------

    fn select_all(&mut self, cx: &mut Context<Self>) {
        self.leave_app_detail();
        self.selection = Selection::All;
        self.view = MainView::List;
        self.rebuild_view();
        cx.notify();
    }

    fn select_category(&mut self, category: ProcessCategory, cx: &mut Context<Self>) {
        self.leave_app_detail();
        self.selection = Selection::Category(category);
        self.view = MainView::List;
        self.rebuild_view();
        cx.notify();
    }

    fn select_group(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.leave_app_detail();
        self.selection = Selection::Group(id);
        self.view = MainView::List;
        self.rebuild_view();
        cx.notify();
    }

    fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.selection = Selection::All;
        self.rebuild_view();
        cx.notify();
    }

    fn leave_app_detail(&mut self) {
        if self.detail_app.take().is_some() {
            self.detail_open = false;
        }
    }

    fn set_view(&mut self, view: MainView, cx: &mut Context<Self>) {
        let view = match view {
            MainView::Device(page) if !self.device_page_available(page) => {
                MainView::Device(DevicePage::Cpu)
            }
            MainView::Services if !self.services_page_available() => MainView::List,
            other => other,
        };
        if !matches!(view, MainView::Apps) {
            self.leave_app_detail();
        }
        if let MainView::Device(page) = view {
            self.last_device = page;
        }
        let entering_services = view == MainView::Services && self.view != MainView::Services;
        self.view = view;
        if entering_services && !self.services_loading {
            self.refresh_services(cx);
        }
        cx.notify();
    }

    fn select_device(&mut self, page: DevicePage, cx: &mut Context<Self>) {
        if !self.device_page_available(page) {
            return;
        }
        self.leave_app_detail();
        self.last_device = page;
        self.view = MainView::Device(page);
        cx.notify();
    }

    fn set_sort(&mut self, key: SortKey, cx: &mut Context<Self>) {
        if self.sort.key == key {
            self.sort.desc = !self.sort.desc;
        } else {
            self.sort.key = key;
            self.sort.desc = !matches!(key, SortKey::Name | SortKey::User | SortKey::Pid);
        }
        self.rebuild_view();
        cx.notify();
    }

    fn select_process(&mut self, pid: u32, cx: &mut Context<Self>) {
        if self.selected_pid != Some(pid) {
            self.detail_cpu_hist.clear();
            self.detail_mem_hist.clear();
            let sample = self.find_process(pid).map(|process| {
                (
                    process.cpu_percent,
                    (process.rss_bytes / (1024 * 1024)) as u32,
                )
            });
            if let Some((cpu, mem_mb)) = sample {
                self.detail_cpu_hist.push_back(cpu);
                self.detail_mem_hist.push_back(mem_mb);
            }
        }
        self.selected_pid = Some(pid);
        self.detail_app = None;
        self.detail_open = true;
        *self.detail_pid.lock().unwrap() = Some(pid);
        // Nudge the sampler so PSS / FD count for the newly selected process
        // shows up as soon as possible.
        let _ = self.wake_tx.send(());
        cx.notify();
    }

    fn close_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_open = false;
        self.detail_app = None;
        cx.notify();
    }

    fn toggle_pause(&mut self, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        if self.paused {
            self.show_toast(
                i18n::tr(
                    "已暂停刷新，当前数据已冻结",
                    "Refresh paused — the current data is frozen",
                ),
                theme::warning(),
            );
        } else {
            let _ = self.wake_tx.send(());
            self.show_toast(
                i18n::tr("已恢复实时刷新", "Live refresh resumed"),
                theme::accent(),
            );
        }
        cx.notify();
    }

    fn manual_refresh(&mut self, cx: &mut Context<Self>) {
        let _ = self.wake_tx.send(());
        if self.paused {
            self.show_toast(
                i18n::tr(
                    "当前已暂停，点击继续后再刷新",
                    "Currently paused — resume before refreshing",
                ),
                theme::warning(),
            );
        }
        cx.notify();
    }

    pub(super) fn refresh_services(&mut self, cx: &mut Context<Self>) {
        if self.services_loading {
            return;
        }
        self.services_loading = true;
        self.services_error = None;
        let tx = self.services_tx.clone();
        let _ = thread::Builder::new()
            .name("tuxlens-services".into())
            .spawn(move || {
                let result = crate::services::load_services();
                let _ = tx.send(ServiceMessage::List(result));
            });
        cx.notify();
    }

    pub(super) fn on_service_message(&mut self, message: ServiceMessage, cx: &mut Context<Self>) {
        match message {
            ServiceMessage::List(result) => {
                self.services_loading = false;
                self.services_loaded = true;
                match result {
                    Ok(list) => {
                        self.services = list;
                        self.services_error = None;
                    }
                    Err(err) => {
                        self.services_error = Some(err);
                    }
                }
            }
            ServiceMessage::Action {
                name,
                action,
                result,
            } => {
                match result {
                    Ok(_) => {
                        let message = if i18n::is_zh() {
                            format!("服务“{name}”{}", action.past_verb())
                        } else {
                            format!("{} service “{name}”", action.past_verb())
                        };
                        self.show_toast(message, theme::accent());
                    }
                    Err(err) => {
                        self.show_toast(
                            tf!(
                                "服务“{name}”操作失败：{err}",
                                "Action failed for service “{name}”: {err}"
                            ),
                            theme::danger(),
                        );
                    }
                }
                self.services_loading = false;
                self.refresh_services(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn open_confirm_service(
        &mut self,
        service: ServiceInfo,
        action: ServiceAction,
        cx: &mut Context<Self>,
    ) {
        self.modal = Modal::ConfirmService { service, action };
        self.picker = None;
        cx.notify();
    }

    pub(super) fn execute_service_action(&mut self, cx: &mut Context<Self>) {
        let Modal::ConfirmService { service, action } =
            std::mem::replace(&mut self.modal, Modal::None)
        else {
            return;
        };
        let tx = self.services_tx.clone();
        let _ = thread::Builder::new()
            .name("tuxlens-service-action".into())
            .spawn(move || {
                let result = crate::services::perform_action(&service, action);
                let _ = tx.send(ServiceMessage::Action {
                    name: service.name.clone(),
                    action,
                    result,
                });
            });
        cx.notify();
    }

    fn modal_is_none(&self) -> bool {
        matches!(self.modal, Modal::None)
    }

    /// Open the standalone settings dialog, or bring the existing one to the
    /// front if it is still open.
    pub(super) fn open_settings_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_window_at(
            crate::settings_window::SettingsTab::Appearance,
            None,
            window,
            cx,
        );
    }

    #[cfg(debug_assertions)]
    fn open_settings_window_rules(
        &mut self,
        window: &mut Window,
        editor: Option<Option<Uuid>>,
        cx: &mut Context<Self>,
    ) {
        self.open_settings_window_at(
            crate::settings_window::SettingsTab::Rules,
            editor,
            window,
            cx,
        );
    }

    fn open_settings_window_at(
        &mut self,
        tab: crate::settings_window::SettingsTab,
        editor: Option<Option<Uuid>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.settings_window {
            if handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                return;
            }
            self.settings_window = None;
        }

        let controller = self.settings.clone();
        let rules = self.rules.clone();
        let preview = self.rule_preview.clone();
        let parent = window.bounds();
        let dialog_width = 860.0f32;
        let dialog_height = 760.0f32;
        let left =
            parent.origin.x + px(((parent.size.width.as_f32() - dialog_width) / 2.0).max(24.0));
        let top =
            parent.origin.y + px(((parent.size.height.as_f32() - dialog_height) / 2.0).max(24.0));
        let bounds = Bounds::new(point(left, top), size(px(dialog_width), px(dialog_height)));

        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(i18n::tr("设置 — TuxLens", "Settings — TuxLens").into()),
                    ..Default::default()
                }),
                kind: WindowKind::Dialog,
                is_resizable: false,
                is_minimizable: false,
                app_id: Some(crate::APP_ID.into()),
                focus: true,
                icon: crate::window_icon(),
                window_min_size: Some(size(px(820.), px(700.))),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title(i18n::tr("设置 — TuxLens", "Settings — TuxLens"));
                let view = cx.new(|cx| {
                    SettingsWindow::new(controller.clone(), rules.clone(), preview.clone(), tab, cx)
                });
                if let Some(editor_request) = editor {
                    view.update(cx, |view, cx| {
                        view.open_initial_rule_editor(editor_request, cx)
                    });
                }
                window.focus(&view.read(cx).focus_handle(cx), cx);
                view
            },
        );

        let this = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            if let Ok(handle) = opening.await {
                let _ = this.update(cx, |this, _| {
                    this.settings_window = Some(handle);
                });
            }
        })
        .detach();
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.clear();
        self.search_error = None;
        self.search_input
            .update(cx, |input, cx| input.set_content("", window, cx));
        self.rebuild_view();
        cx.notify();
    }

    fn handle_root_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let control = event.keystroke.modifiers.control;

        // Global shortcuts (only when no overlay is capturing input).
        if control && self.modal_is_none() && self.picker.is_none() && key == "f" {
            let handle = self.search_input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            cx.stop_propagation();
            return;
        }
        if control && self.modal_is_none() && self.picker.is_none() && key == "n" {
            self.open_group_editor(None, window, cx);
            cx.stop_propagation();
            return;
        }
        if control
            && self.modal_is_none()
            && self.picker.is_none()
            && (key == "," || key == "comma")
        {
            self.open_settings_window(window, cx);
            cx.stop_propagation();
            return;
        }

        if key != "escape" {
            return;
        }
        if self.compact && self.picker.is_none() && matches!(self.modal, Modal::None) {
            self.toggle_compact_mode(window, cx);
            cx.stop_propagation();
            return;
        }
        if self.picker.is_some() {
            self.close_picker(window, cx);
            cx.stop_propagation();
        } else if !matches!(self.modal, Modal::None) {
            self.modal = Modal::None;
            window.focus(&self.root_focus, cx);
            cx.notify();
            cx.stop_propagation();
        } else if !self.search.is_empty() {
            self.clear_search(window, cx);
            cx.stop_propagation();
        }
    }

    // -----------------------------------------------------------------------
    // Header texts
    // -----------------------------------------------------------------------

    fn header_title(&self) -> String {
        match &self.selection {
            Selection::All => i18n::tr("全部进程", "All Processes").into(),
            Selection::Category(category) => category.label().into(),
            Selection::Group(id) => self
                .groups
                .iter()
                .find(|g| g.id == *id)
                .map(|g| g.name.clone())
                .unwrap_or_else(|| i18n::tr("自定义分组", "Custom Group").into()),
        }
    }

    fn header_subtitle(&self) -> String {
        match &self.selection {
            Selection::All => {
                let host = if self.snapshot.hostname.is_empty() {
                    "Linux"
                } else {
                    &self.snapshot.hostname
                };
                if i18n::is_zh() {
                    format!(
                        "{host} · {} · 采样自 /proc",
                        process_count(self.snapshot.processes.len())
                    )
                } else {
                    format!(
                        "{host} · {} · /proc",
                        process_count(self.snapshot.processes.len())
                    )
                }
            }
            Selection::Category(category) => tf!(
                "内置分类 · {} · 与规则库共用同一套判定逻辑",
                "Built-in category · {} · uses the same evaluator as the rule library",
                category.label()
            ),
            Selection::Group(id) => {
                if let Some(group) = self.groups.iter().find(|g| g.id == *id) {
                    let kind = if group.is_dynamic {
                        i18n::tr("动态规则", "Dynamic rules")
                    } else {
                        i18n::tr("静态成员", "Static members")
                    };
                    let summary =
                        truncate_chars(&describe_group(group, &self.saved_rules, &self.groups), 46);
                    tf!(
                        "自定义分组 · {kind} · {summary}",
                        "Custom group · {kind} · {summary}"
                    )
                } else {
                    String::new()
                }
            }
        }
    }

    fn current_group(&self) -> Option<&ProcessGroup> {
        match &self.selection {
            Selection::Group(id) => self.groups.iter().find(|g| g.id == *id),
            _ => None,
        }
    }

    // -----------------------------------------------------------------------
    // Render: root
    // -----------------------------------------------------------------------

    fn render_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let total = self.snapshot.processes.len();

        let mut body = div()
            .id("sidebar-scroll")
            .flex()
            .flex_col()
            .gap(px(22.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .px(px(12.))
            .py(px(14.));

        // --- Overview -----------------------------------------------------
        let all_active = self.view == MainView::List && self.selection == Selection::All;
        let all_row = div()
            .id("nav-all")
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(9.))
            .cursor_pointer()
            .bg(if all_active {
                theme::accent().opacity(0.13)
            } else {
                rgba(0x00000000).into()
            })
            .hover(|style| style.bg(theme::surface().opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.select_all(cx)))
            .child(icon(
                "list",
                16.,
                if all_active {
                    theme::accent_hi()
                } else {
                    theme::text_dim()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if all_active {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(i18n::tr("全部进程", "All Processes")),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(if all_active {
                        theme::accent_hi()
                    } else {
                        theme::text_muted()
                    })
                    .child(total.to_string()),
            );
        let apps_active = self.view == MainView::Apps;
        let apps_color = theme::blue();
        let apps_row = div()
            .id("nav-apps")
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(9.))
            .cursor_pointer()
            .bg(if apps_active {
                apps_color.opacity(0.13)
            } else {
                rgba(0x00000000).into()
            })
            .hover(|style| style.bg(theme::surface().opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.set_view(MainView::Apps, cx)))
            .child(icon(
                "cube",
                16.,
                if apps_active {
                    apps_color
                } else {
                    theme::text_dim()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if apps_active {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(i18n::tr("应用", "Apps")),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(if apps_active {
                        apps_color
                    } else {
                        theme::text_muted()
                    })
                    .child(self.app_rows.len().to_string()),
            );

        let services_active = self.view == MainView::Services;
        let services_color = theme::violet();
        let services_meta = if self.services_loading && !self.services_loaded {
            "…".to_string()
        } else if self.services_error.is_some() {
            "!".to_string()
        } else if !self.services_loaded {
            "—".to_string()
        } else {
            self.services
                .iter()
                .filter(|service| service.is_running())
                .count()
                .to_string()
        };
        let services_row = div()
            .id("nav-services")
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(9.))
            .cursor_pointer()
            .bg(if services_active {
                services_color.opacity(0.13)
            } else {
                rgba(0x00000000).into()
            })
            .hover(|style| style.bg(theme::surface().opacity(0.8)))
            .on_click(cx.listener(|this, _, _, cx| this.set_view(MainView::Services, cx)))
            .child(icon(
                "server",
                16.,
                if services_active {
                    services_color
                } else {
                    theme::text_dim()
                },
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if services_active {
                        theme::text()
                    } else {
                        theme::text_dim()
                    })
                    .child(i18n::tr("系统服务", "Services")),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(if services_active {
                        services_color
                    } else {
                        theme::text_muted()
                    })
                    .child(services_meta),
            );

        let show_services = self.services_page_available();
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(section_caption(i18n::tr("总览", "Overview")))
                .child(all_row)
                .child(apps_row)
                .when(show_services, |el| el.child(services_row)),
        );

        // --- Hardware pages -----------------------------------------------
        let mut device_rows = div().flex().flex_col().gap(px(3.));
        let visible_pages: Vec<DevicePage> = DevicePage::ALL
            .into_iter()
            .filter(|page| self.device_page_available(*page))
            .collect();
        for page in visible_pages {
            let active = self.view == MainView::Device(page);
            let color = monitor::device_color(page);
            let meta = self.device_sidebar_meta(page);
            let mut row = div()
                .id(("nav-device", page as usize))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(34.))
                .px(px(10.))
                .rounded(px(9.))
                .cursor_pointer()
                .bg(if active {
                    color.opacity(0.13)
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|style| style.bg(theme::surface().opacity(0.8)))
                .on_click(cx.listener(move |this, _, _, cx| this.select_device(page, cx)))
                .child(icon(
                    page.icon(),
                    15.,
                    if active { color } else { theme::text_dim() },
                ))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(if active {
                            theme::text()
                        } else {
                            theme::text_dim()
                        })
                        .child(page.label()),
                );
            if let Some(meta) = meta {
                row = row.child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.5))
                        .text_color(if active { color } else { theme::text_muted() })
                        .child(meta),
                );
            }
            device_rows = device_rows.child(row);
        }
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(section_caption(i18n::tr("硬件", "Hardware")))
                .child(device_rows),
        );

        // --- Built-in categories ------------------------------------------
        let mut category_rows = div().flex().flex_col().gap(px(3.));
        for category in ProcessCategory::ALL {
            let active =
                self.view == MainView::List && self.selection == Selection::Category(category);
            let count = self
                .category_memberships
                .get(&category)
                .map(|set| set.len())
                .unwrap_or(0);
            let color = theme::category_color(category);
            let row = div()
                .id(("nav-cat", category as usize))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(35.))
                .px(px(10.))
                .rounded(px(9.))
                .cursor_pointer()
                .bg(if active {
                    color.opacity(0.13)
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|style| style.bg(theme::surface().opacity(0.8)))
                .on_click(cx.listener(move |this, _, _, cx| this.select_category(category, cx)))
                .child(icon(theme::category_icon(category), 15., color))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(if active {
                            theme::text()
                        } else {
                            theme::text_dim()
                        })
                        .child(category.label()),
                )
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(if active { color } else { theme::text_muted() })
                        .child(count.to_string()),
                );
            category_rows = category_rows.child(row);
        }
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(section_caption(i18n::tr("内置分类", "Built-in Categories")))
                .child(category_rows),
        );

        // --- Custom groups ------------------------------------------------
        let mut group_rows = div().flex().flex_col().gap(px(3.));
        if self.groups.is_empty() {
            group_rows = group_rows.child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "还没有分组。点击下方按钮，用条件树或静态成员创建一个分类。",
                        "No groups yet. Use the button below to build one from a condition tree or static members.",
                    )),
            );
        }
        for group in &self.groups {
            let active =
                self.view == MainView::List && self.selection == Selection::Group(group.id);
            let count = self
                .memberships
                .get(&group.id)
                .map(|set| set.len())
                .unwrap_or(0);
            let color = theme::group_icon_color(&group.icon);
            let group_name: SharedString = format!("side-group-{}", group.id).into();
            let gid = group.id;
            let row = div()
                .id(eid("nav-group", group.id))
                .group(group_name.clone())
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(35.))
                .pl(px(10.))
                .pr(px(6.))
                .rounded(px(9.))
                .cursor_pointer()
                .bg(if active {
                    color.opacity(0.13)
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|style| style.bg(theme::surface().opacity(0.8)))
                .on_click(cx.listener(move |this, _, _, cx| this.select_group(gid, cx)))
                .child(icon(&group.icon, 15., color))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(13.))
                        .text_color(if active {
                            theme::text()
                        } else {
                            theme::text_dim()
                        })
                        .child(group.name.clone()),
                )
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.5))
                        .text_color(if active { color } else { theme::text_muted() })
                        .group_hover(group_name.clone(), |style| style.opacity(0.0))
                        .child(count.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .opacity(0.0)
                        .group_hover(group_name.clone(), |style| style.opacity(1.0))
                        .child(
                            div()
                                .id(eid("edit-group", group.id))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(22.))
                                .h(px(22.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::raised()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_group_editor(Some(gid), window, cx);
                                }))
                                .child(icon("edit", 12.5, theme::text_dim())),
                        )
                        .child(
                            div()
                                .id(eid("delete-group", group.id))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(22.))
                                .h(px(22.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::danger().opacity(0.15)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_confirm_delete_group(gid, window, cx);
                                }))
                                .child(icon("trash", 12.5, theme::text_dim())),
                        ),
                );
            group_rows = group_rows.child(row);
        }
        let new_group_button = div()
            .id("sidebar-new-group")
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(34.))
            .mt(px(4.))
            .rounded(px(9.))
            .border_1()
            .border_dashed()
            .border_color(theme::border_strong())
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(theme::text_dim())
            .hover(|style| {
                style
                    .bg(theme::accent().opacity(0.08))
                    .border_color(theme::accent().opacity(0.55))
                    .text_color(theme::accent_hi())
            })
            .on_click(cx.listener(|this, _, window, cx| this.open_group_editor(None, window, cx)))
            .child(icon("plus", 14., theme::accent()))
            .child(i18n::tr("新建分组", "New Group"));

        let groups_header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(section_caption(i18n::tr("自定义分组", "Custom Groups")))
            .child(
                div()
                    .id("sidebar-add-group-icon")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_group_editor(None, window, cx)),
                    )
                    .child(icon("plus", 14., theme::text_dim())),
            );
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(groups_header)
                .child(group_rows)
                .child(new_group_button),
        );

        // --- Footer --------------------------------------------------------
        let live_color = if self.paused {
            theme::warning()
        } else {
            theme::accent()
        };
        let footer = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .px(px(16.))
            .py(px(12.))
            .border_t_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(dot(live_color, 6.))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(if self.paused {
                                i18n::tr("已暂停 · 数据已冻结", "Paused · frozen")
                            } else {
                                i18n::tr("实时采样 · 每秒刷新", "Live · 1s refresh")
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(theme::text_faint())
                            .child(tf!(
                                "已运行 {}",
                                "Up {}",
                                format_duration(self.snapshot.uptime_secs)
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(theme::text_muted())
                    .truncate()
                    .child(system::host_summary(&self.snapshot)),
            );

        div()
            .flex()
            .flex_col()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(theme::sidebar())
            .border_r_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .h(px(70.))
                    .px(px(18.))
                    .child(
                        gpui::img("tuxlens.png")
                            .size(px(38.))
                            .rounded(px(11.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child("TuxLens"),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(i18n::tr("Linux 资源洞察", "Linux Resource Insight")),
                            ),
                    ),
            )
            .child(body)
            .child(footer)
            .into_any_element()
    }

    fn render_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, subtitle) = match self.view {
            MainView::Overview => (
                i18n::tr("分组总览", "Group Overview").to_string(),
                tf!(
                    "内置分类与自定义分组的实时汇总 · {} 个内置分类 · {} 个自定义分组 · {} 个进程",
                    "Live summary of built-in categories and custom groups · {} built-in · {} custom · {}",
                    ProcessCategory::ALL.len(),
                    self.groups.len(),
                    process_count(self.snapshot.processes.len())
                ),
            ),
            MainView::Apps => (
                i18n::tr("应用", "Apps").to_string(),
                tf!(
                    "正在运行的桌面应用 {} 个 · CPU、内存与磁盘 I/O 按应用汇总",
                    "{} running desktop apps · CPU, memory and disk I/O aggregated per app",
                    self.app_rows.len()
                ),
            ),
            MainView::Device(page) => (page.label().to_string(), self.device_subtitle(page)),
            MainView::Services => (
                i18n::tr("系统服务", "Services").to_string(),
                tf!(
                    "{} 个服务 · {} · 控制操作需显式确认",
                    "{} services · {} · control actions require explicit confirmation",
                    self.services.len(),
                    crate::services::detect_manager()
                        .map(|manager| manager.label())
                        .unwrap_or("systemd / OpenRC")
                ),
            ),
            MainView::List => (self.header_title(), self.header_subtitle()),
        };
        let current_group = if self.view == MainView::List {
            self.current_group().cloned()
        } else {
            None
        };

        let mut title_block = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_w(px(0.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_muted())
                            .truncate()
                            .child(subtitle),
                    ),
            );
        if let Some(group) = &current_group {
            let gid = group.id;
            title_block = title_block.child(
                div()
                    .id("header-edit-group")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(8.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|style| style.border_color(theme::accent().opacity(0.6)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_group_editor(Some(gid), window, cx)
                    }))
                    .child(icon("edit", 13., theme::text_dim())),
            );
        }

        // Search box.
        let search_border = if self.search_error.is_some() {
            theme::danger().opacity(0.7)
        } else {
            theme::border()
        };
        let mut search_box = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .w(px(232.))
            .h(px(36.))
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(search_border)
            .child(icon("search", 15., theme::text_muted()))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(theme::text())
                    .child(self.search_input.clone()),
            );
        if !self.search.is_empty() {
            search_box = search_box.child(
                div()
                    .id("clear-search")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx)))
                    .child(icon("x", 12., theme::text_muted())),
            );
        }

        // View switch.
        let view_button =
            |view: MainView, label: &'static str, icon_name: &'static str| -> Stateful<gpui::Div> {
                let active = self.view == view;
                let view_id = match view {
                    MainView::List => 0usize,
                    MainView::Overview => 1,
                    MainView::Apps => 2,
                    MainView::Device(_) => 3,
                    MainView::Services => 4,
                };
                div()
                    .id(("view-tab", view_id))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .bg(if active {
                        theme::accent().opacity(0.16)
                    } else {
                        rgba(0x00000000).into()
                    })
                    .text_size(px(12.))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active {
                        theme::accent_hi()
                    } else {
                        theme::text_dim()
                    })
                    .hover(|style| style.text_color(theme::text()))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
                    .child(icon(
                        icon_name,
                        13.,
                        if active {
                            theme::accent_hi()
                        } else {
                            theme::text_muted()
                        },
                    ))
                    .child(label)
            };
        let view_switch = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(10.))
            .bg(theme::surface())
            .border_1()
            .border_color(theme::border())
            .child(view_button(
                MainView::List,
                i18n::tr("列表", "List"),
                "list",
            ))
            .child(view_button(
                MainView::Overview,
                i18n::tr("分组", "Groups"),
                "layers",
            ))
            .child(view_button(
                MainView::Apps,
                i18n::tr("应用", "Apps"),
                "cube",
            ))
            .child(view_button(
                MainView::Device(self.last_device),
                i18n::tr("系统", "System"),
                "activity",
            ));

        // Action buttons.
        let icon_action =
            |id: &'static str, name: &'static str, color: Hsla| -> Stateful<gpui::Div> {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(36.))
                    .h(px(36.))
                    .rounded(px(10.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .bg(theme::surface_hi())
                            .border_color(theme::border_strong())
                    })
                    .child(icon(name, 15., color))
            };
        let compact_button = icon_action("toggle-compact", "box", theme::text_dim())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_compact_mode(window, cx)));
        let pause_button = icon_action(
            "toggle-pause",
            if self.paused { "play" } else { "pause" },
            if self.paused {
                theme::warning()
            } else {
                theme::text_dim()
            },
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_pause(cx)));
        let refresh_button = icon_action("manual-refresh", "refresh", theme::text_dim())
            .on_click(cx.listener(|this, _, _, cx| this.manual_refresh(cx)));
        let settings_button = icon_action("open-settings", "sliders", theme::text_dim())
            .on_click(cx.listener(|this, _, window, cx| this.open_settings_window(window, cx)));

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .h(px(70.))
            .px(px(22.))
            .flex_shrink_0()
            .bg(theme::bg())
            .border_b_1()
            .border_color(theme::border_soft())
            .child(title_block)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(search_box)
                    .child(view_switch)
                    .child(compact_button)
                    .child(pause_button)
                    .child(refresh_button)
                    .child(settings_button),
            )
            .into_any_element()
    }

    fn metric_cards(
        &self,
    ) -> (
        Stateful<gpui::Div>,
        Stateful<gpui::Div>,
        Stateful<gpui::Div>,
        Stateful<gpui::Div>,
    ) {
        let snap = &self.snapshot;

        // --- CPU card ------------------------------------------------------
        let cpu_value = format!("{:.1}%", snap.cpu_usage);
        let cpu_chip_color = if snap.cpu_usage >= 85.0 {
            theme::rose()
        } else if snap.cpu_usage >= 60.0 {
            theme::amber()
        } else {
            theme::cpu()
        };
        let cpu_card = metric_card(
            "cpu",
            "CPU",
            theme::cpu(),
            &cpu_value,
            &tf!(
                "{} 线程 · 用户 {:.0}% · 系统 {:.0}%",
                "{} threads · user {:.0}% · sys {:.0}%",
                snap.cpu_count,
                snap.cpu_user,
                snap.cpu_system
            ),
            cpu_chip_color,
            div()
                .flex()
                .items_end()
                .gap(px(10.))
                .h(px(34.))
                .w_full()
                .child(div().flex_1().min_w(px(0.)).h_full().child(line_chart(
                    self.history.cpu.iter().copied().collect(),
                    Some(100.0),
                    theme::cpu(),
                    true,
                    true,
                )))
                .child(core_bars(&snap.core_usages, 74., 30., theme::cpu())),
        );

        // --- Memory card ---------------------------------------------------
        let mem_pct = snap.mem_used_percent();
        let mem_color = if mem_pct >= 88.0 {
            theme::rose()
        } else if mem_pct >= 72.0 {
            theme::amber()
        } else {
            theme::mem()
        };
        let used_ratio = if snap.mem_total > 0 {
            snap.mem_used as f32 / snap.mem_total as f32
        } else {
            0.0
        };
        let cache_ratio = if snap.mem_total > 0 {
            snap.mem_cached as f32 / snap.mem_total as f32
        } else {
            0.0
        };
        let remaining = (1.0 - used_ratio - cache_ratio).max(0.0);
        let mem_card = metric_card(
            "memory",
            i18n::tr("内存", "Memory"),
            theme::mem(),
            &format!("{:.1}%", mem_pct),
            &format!(
                "{} / {}",
                format_bytes(snap.mem_used),
                format_bytes(snap.mem_total)
            ),
            theme::mem(),
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .w_full()
                .child(
                    div()
                        .flex()
                        .w_full()
                        .h(px(7.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(theme::surface_hi())
                        .child(div().h_full().w(px(220.0 * used_ratio)).bg(mem_color))
                        .child(
                            div()
                                .h_full()
                                .w(px(220.0 * cache_ratio))
                                .bg(theme::blue().opacity(0.55)),
                        )
                        .child(div().h_full().w(px(220.0 * remaining))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(10.))
                        .text_color(theme::text_muted())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(dot(mem_color, 5.))
                                .child(tf!("已用 {}", "Used {}", format_bytes(snap.mem_used))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(dot(theme::blue().opacity(0.65), 5.))
                                .child(tf!("缓存 {}", "Cached {}", format_bytes(snap.mem_cached))),
                        ),
                ),
        );

        // --- Network card --------------------------------------------------
        let net_card = metric_card(
            "network",
            i18n::tr("网络吞吐", "Network"),
            theme::net_rx(),
            &format!("↓ {}", format_rate_compact(snap.net_rx_bps)),
            &tf!(
                "↑ {} · 不含回环",
                "↑ {} · no loopback",
                format_rate(snap.net_tx_bps)
            ),
            theme::net_rx(),
            div().w_full().h(px(34.)).child(dual_line_chart(
                self.history.rx.iter().copied().collect(),
                self.history.tx.iter().copied().collect(),
                theme::net_rx(),
                theme::net_tx(),
            )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(10.))
                .text_color(theme::text_muted())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(dot(theme::net_rx(), 5.))
                        .child(i18n::tr("接收", "Receive")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(dot(theme::net_tx(), 5.))
                        .child(i18n::tr("发送", "Send")),
                ),
        );

        // --- Load + disk card ----------------------------------------------
        let load_card = metric_card(
            "load",
            i18n::tr("负载与磁盘", "Load & Disk"),
            theme::amber(),
            &format!("{:.2}", snap.load1),
            &tf!(
                "5 分钟 {:.2} · 15 分钟 {:.2}",
                "5 min {:.2} · 15 min {:.2}",
                snap.load5,
                snap.load15
            ),
            theme::amber(),
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .w_full()
                .child(div().flex_1().min_w(px(0.)).h(px(34.)).child(line_chart(
                    self.history.load.iter().copied().collect(),
                    None,
                    theme::amber(),
                    true,
                    true,
                )))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .flex_shrink_0()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.))
                        .text_color(theme::text_muted())
                        .child(tf!("读 {}", "Read {}", format_rate(snap.disk_read_bps)))
                        .child(tf!("写 {}", "Write {}", format_rate(snap.disk_write_bps))),
                ),
        );

        (cpu_card, mem_card, net_card, load_card)
    }

    fn render_metrics(&self) -> AnyElement {
        let (cpu_card, mem_card, net_card, load_card) = self.metric_cards();
        div()
            .flex()
            .items_stretch()
            .gap(px(12.))
            .px(px(22.))
            .pt(px(14.))
            .pb(px(10.))
            .flex_shrink_0()
            .child(div().flex_1().min_w(px(0.)).child(cpu_card))
            .child(div().flex_1().min_w(px(0.)).child(mem_card))
            .child(div().flex_1().min_w(px(0.)).child(net_card))
            .child(div().flex_1().min_w(px(0.)).child(load_card))
            .into_any_element()
    }

    fn toggle_compact_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.compact = !self.compact;
        self.modal = Modal::None;
        self.picker = None;
        if self.compact {
            self.normal_window_size = Some(window.bounds().size);
            window.resize(size(px(780.), px(450.)));
        } else if let Some(previous) = self.normal_window_size.take() {
            window.resize(previous);
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    fn render_compact(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let snap = &self.snapshot;
        let host = if snap.hostname.is_empty() {
            "Linux"
        } else {
            snap.hostname.as_str()
        };
        let header_button =
            |id: &'static str, name: &'static str, color: Hsla| -> Stateful<gpui::Div> {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(9.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|style| {
                        style
                            .bg(theme::surface_hi())
                            .border_color(theme::border_strong())
                    })
                    .child(icon(name, 14., color))
            };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .h(px(52.))
            .px(px(14.))
            .flex_shrink_0()
            .bg(theme::bg())
            .border_b_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .min_w(px(0.))
                    .child(icon_tile("box", theme::accent(), 28., 15.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(i18n::tr(
                                        "TuxLens · 精简视图",
                                        "TuxLens · Compact View",
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .truncate()
                                    .child(format!(
                                        "{host} · {} · {:.1}% CPU · {}",
                                        process_count(snap.processes.len()),
                                        snap.cpu_usage,
                                        format_bytes(snap.mem_used)
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        header_button("compact-refresh", "refresh", theme::text_dim())
                            .on_click(cx.listener(|this, _, _, cx| this.manual_refresh(cx))),
                    )
                    .child(
                        header_button("compact-settings", "sliders", theme::text_dim()).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.open_settings_window(window, cx)
                            }),
                        ),
                    )
                    .child(
                        header_button("compact-expand", "layers", theme::accent_hi()).on_click(
                            cx.listener(|this, _, window, cx| this.toggle_compact_mode(window, cx)),
                        ),
                    ),
            );

        let (cpu_card, mem_card, net_card, load_card) = self.metric_cards();
        let metrics = div()
            .grid()
            .grid_cols(2)
            .gap(px(10.))
            .w_full()
            .p(px(14.))
            .child(cpu_card)
            .child(mem_card)
            .child(net_card)
            .child(load_card);

        div()
            .id("tuxlens-compact-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.root_focus)
            .bg(theme::bg())
            .text_color(theme::text())
            .font_family(theme::FONT_SANS)
            .text_size(px(13.))
            .line_height(px(20.))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::handle_root_key_down))
            .child(header)
            .child(
                div()
                    .id("compact-metrics-scroll")
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .justify_center()
                    .overflow_y_scroll()
                    .child(div().w_full().max_w(px(920.)).child(metrics)),
            )
    }
    // -----------------------------------------------------------------------
    // Render: process list
    // -----------------------------------------------------------------------

    fn render_table_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let group = self.current_group();
        let selected_count = self.rows.len();
        let total = self.snapshot.processes.len();

        let mut left = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_w(px(0.))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(process_count(selected_count)),
            );
        if selected_count != total {
            left = left.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme::text_muted())
                    .child(tf!("共 {total} 个", "of {total}")),
            );
        }

        if let Some(group) = group {
            let gid = group.id;
            let color = theme::group_icon_color(&group.icon);
            left = left.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(25.))
                    .pl(px(8.))
                    .pr(px(4.))
                    .rounded_full()
                    .bg(color.opacity(0.12))
                    .border_1()
                    .border_color(color.opacity(0.25))
                    .child(icon(&group.icon, 12., color))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(color)
                            .child(truncate_chars(&group.name, 20)),
                    )
                    .child(
                        div()
                            .id("toolbar-edit-group")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(20.))
                            .h(px(20.))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|style| style.bg(color.opacity(0.2)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_group_editor(Some(gid), window, cx);
                            }))
                            .child(icon("edit", 11., color)),
                    )
                    .child(
                        div()
                            .id("toolbar-clear-filter")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(20.))
                            .h(px(20.))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|style| style.bg(color.opacity(0.2)))
                            .on_click(cx.listener(|this, _, _, cx| this.clear_filter(cx)))
                            .child(icon("x", 11., color)),
                    ),
            );
        } else if let Selection::Category(category) = &self.selection {
            let category = *category;
            let color = theme::category_color(category);
            left = left.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(25.))
                    .px(px(8.))
                    .rounded_full()
                    .bg(color.opacity(0.12))
                    .border_1()
                    .border_color(color.opacity(0.25))
                    .child(icon(theme::category_icon(category), 12., color))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(color)
                            .child(category.label()),
                    )
                    .child(
                        div()
                            .id("toolbar-clear-category")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(20.))
                            .h(px(20.))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|style| style.bg(color.opacity(0.2)))
                            .on_click(cx.listener(|this, _, _, cx| this.clear_filter(cx)))
                            .child(icon("x", 11., color)),
                    ),
            );
        }

        if let Some(error) = &self.search_error {
            left = left.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(icon("alert", 13., theme::danger()))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::danger())
                            .truncate()
                            .child(tf!("查询语法有误：{error}", "Query syntax error: {error}")),
                    ),
            );
        }

        let live_color = if self.paused {
            theme::warning()
        } else {
            theme::accent()
        };
        let detail_color = if self.detail_open {
            theme::accent_hi()
        } else {
            theme::text_dim()
        };
        let right = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .flex_shrink_0()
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
                            .child(if self.paused {
                                i18n::tr("已暂停", "Paused").to_string()
                            } else if let Some(updated) = self.last_updated {
                                tf!(
                                    "实时 · {:.0} 秒前更新",
                                    "Live · updated {:.0}s ago",
                                    updated.elapsed().as_secs_f32()
                                )
                            } else {
                                i18n::tr("正在采样…", "Sampling…").to_string()
                            }),
                    ),
            )
            .child(
                div()
                    .id("toggle-detail")
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .h(px(27.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(if self.detail_open {
                        theme::accent().opacity(0.1)
                    } else {
                        theme::surface().opacity(0.6)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.detail_open = !this.detail_open;
                        cx.notify();
                    }))
                    .child(icon("info", 13., detail_color))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(detail_color)
                            .child(i18n::tr("详情", "Details")),
                    ),
            );

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .h(px(42.))
            .px(px(22.))
            .flex_shrink_0()
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn sort_header_cell(
        &self,
        key: SortKey,
        label: &'static str,
        width: Option<f32>,
        align_right: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let active = self.sort.key == key;
        let color = if active {
            theme::accent_hi()
        } else {
            theme::text_muted()
        };
        let mut cell = div()
            .id(("sort", key as usize))
            .flex()
            .items_center()
            .gap(px(4.))
            .h_full()
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(color)
            .hover(|style| style.text_color(theme::text()))
            .on_click(cx.listener(move |this, _, _, cx| this.set_sort(key, cx)));
        if let Some(width) = width {
            cell = cell.w(px(width)).flex_shrink_0().pl(px(10.));
            if align_right {
                cell = cell.justify_end();
            }
        } else {
            cell = cell.flex_1().min_w(px(0.));
        }
        cell = cell.child(label);
        if active {
            cell = cell.child(icon(
                if self.sort.desc {
                    "arrow-down"
                } else {
                    "arrow-up"
                },
                11.,
                theme::accent_hi(),
            ));
        }
        cell
    }

    fn render_table_header(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_center()
            .h(px(36.))
            .px(px(22.))
            .flex_shrink_0()
            .bg(theme::panel())
            .border_t_1()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(self.sort_header_cell(
                SortKey::Name,
                i18n::tr("进程名称 / 可执行路径", "Process / Executable path"),
                None,
                false,
                cx,
            ))
            .child(self.sort_header_cell(
                SortKey::Kind,
                i18n::tr("类型", "Kind"),
                Some(COL_KIND),
                false,
                cx,
            ))
            .child(self.sort_header_cell(SortKey::Cpu, "CPU", Some(COL_CPU), false, cx))
            .child(self.sort_header_cell(
                SortKey::Memory,
                i18n::tr("内存", "Memory"),
                Some(COL_MEM),
                false,
                cx,
            ))
            .child(self.sort_header_cell(
                SortKey::Threads,
                i18n::tr("线程", "Threads"),
                Some(COL_THREADS),
                false,
                cx,
            ))
            .child(self.sort_header_cell(SortKey::Pid, "PID", Some(COL_PID), false, cx))
            .child(self.sort_header_cell(
                SortKey::User,
                i18n::tr("用户", "User"),
                Some(COL_USER),
                false,
                cx,
            ))
            .into_any_element()
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows: Rc<Vec<RowView>> = Rc::new(
            self.rows
                .iter()
                .filter_map(|pid| self.find_process(*pid))
                .map(|process| RowView {
                    pid: process.pid,
                    name: process.name.clone(),
                    path: if process.exe.is_empty() {
                        if process.cmdline.is_empty() {
                            "[kernel]".into()
                        } else {
                            process.cmdline.clone()
                        }
                    } else {
                        process.exe.clone()
                    },
                    kind: process.kind,
                    cpu: process.cpu_percent,
                    mem: process.rss_bytes,
                    threads: process.threads,
                    user: process.user.clone(),
                })
                .collect(),
        );

        if rows.is_empty() {
            let message = if self.search_error.is_some() {
                i18n::tr(
                    "查询条件有误，请修改搜索框中的表达式",
                    "Invalid query — edit the expression in the search box",
                )
            } else if self.selected_pid.is_some()
                || !self.search.is_empty()
                || self.selection != Selection::All
            {
                i18n::tr("没有符合条件的进程", "No matching processes")
            } else {
                i18n::tr("正在读取 /proc…", "Reading /proc…")
            };
            let hint = if self.selection != Selection::All {
                i18n::tr(
                    "可以调整搜索条件，或在分组编辑器中放宽规则。",
                    "Adjust the search or relax the rules in the group editor.",
                )
            } else {
                i18n::tr(
                    "试试搜索 cpu>5、mem>500MB，或从左侧选择一个分组。",
                    "Try cpu>5 or mem>500MB, or pick a group on the left.",
                )
            };
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.))
                .child(self.render_table_header(cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .child(icon_tile("search", theme::text_muted(), 46., 22.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_dim())
                                .child(message),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(hint),
                        ),
                )
                .into_any_element();
        }

        let entity = cx.entity();
        let selected_pid = self.selected_pid;
        let list = uniform_list("process-rows", rows.len(), move |range, _window, _cx| {
            range
                .map(|index| {
                    let row = rows[index].clone();
                    let selected = selected_pid == Some(row.pid);
                    let entity = entity.clone();
                    let pid = row.pid;
                    let color = theme::kind_color(row.kind);
                    let row_bg = if selected {
                        theme::accent().opacity(0.10)
                    } else if index % 2 == 0 {
                        rgba(0x00000000).into()
                    } else {
                        theme::row_alt()
                    };

                    let row_el = div()
                        .id(("process-row", row.pid))
                        .flex()
                        .items_center()
                        .w_full()
                        .h(px(52.))
                        .px(px(22.))
                        .bg(row_bg)
                        .border_b_1()
                        .border_color(theme::border_soft().opacity(0.65))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::surface().opacity(0.72)))
                        .on_click(move |_, _window, cx| {
                            entity.update(cx, |this, cx| this.select_process(pid, cx));
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .flex_1()
                                .min_w(px(0.))
                                .pr(px(8.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .flex_shrink_0()
                                        .w(px(30.))
                                        .h(px(30.))
                                        .rounded(px(9.))
                                        .bg(color.opacity(if selected { 0.22 } else { 0.12 }))
                                        .border_1()
                                        .border_color(color.opacity(0.25))
                                        .child(icon(theme::kind_icon(row.kind), 15., color)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.))
                                        .flex_1()
                                        .min_w(px(0.))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if selected {
                                                    theme::text()
                                                } else {
                                                    theme::text().opacity(0.94)
                                                })
                                                .child(row.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .font_family(theme::FONT_MONO)
                                                .text_size(px(10.))
                                                .text_color(theme::text_muted())
                                                .child(row.path.clone()),
                                        ),
                                ),
                        )
                        .child(
                            div().w(px(COL_KIND)).flex_shrink_0().pl(px(10.)).child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(44.))
                                    .h(px(21.))
                                    .rounded(px(6.))
                                    .bg(color.opacity(0.11))
                                    .text_size(px(10.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(color)
                                    .child(row.kind.short_label()),
                            ),
                        )
                        .child(
                            div()
                                .w(px(COL_CPU))
                                .flex_shrink_0()
                                .pl(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if row.cpu >= 50.0 {
                                            theme::rose()
                                        } else if row.cpu >= 10.0 {
                                            theme::amber()
                                        } else if row.cpu > 0.05 {
                                            theme::cpu()
                                        } else {
                                            theme::text_muted()
                                        })
                                        .child(if row.cpu >= 0.05 {
                                            format!("{:.1}%", row.cpu)
                                        } else {
                                            "0.0%".into()
                                        }),
                                )
                                .child(meter(
                                    (row.cpu / 100.0).clamp(0.0, 1.0),
                                    if row.cpu >= 50.0 {
                                        theme::rose()
                                    } else {
                                        theme::cpu()
                                    },
                                    48.,
                                    3.,
                                )),
                        )
                        .child(
                            div()
                                .w(px(COL_MEM))
                                .flex_shrink_0()
                                .pl(px(10.))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(12.))
                                .text_color(if row.mem >= 1024 * 1024 * 1024 {
                                    theme::mem()
                                } else {
                                    theme::text_dim()
                                })
                                .child(format_bytes_short(row.mem)),
                        )
                        .child(
                            div()
                                .w(px(COL_THREADS))
                                .flex_shrink_0()
                                .pl(px(10.))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.5))
                                .text_color(theme::text_dim())
                                .child(row.threads.to_string()),
                        )
                        .child(
                            div()
                                .w(px(COL_PID))
                                .flex_shrink_0()
                                .pl(px(10.))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(11.5))
                                .text_color(theme::text_muted())
                                .child(row.pid.to_string()),
                        )
                        .child(
                            div()
                                .w(px(COL_USER))
                                .flex_shrink_0()
                                .pl(px(10.))
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(theme::text_dim())
                                .child(row.user.clone()),
                        );
                    row_el.into_any_element()
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.list_scroll)
        .flex_1()
        .min_h(px(0.));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .flex_shrink_0()
            .child(self.render_table_header(cx))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(list),
            )
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Render: group overview
    // -----------------------------------------------------------------------

    fn summarize_members(&self, members: &HashSet<u32>) -> (f32, u64, Vec<&ProcessInfo>) {
        let mut cpu = 0.0f32;
        let mut mem = 0u64;
        let mut procs: Vec<&ProcessInfo> = Vec::new();
        for pid in members {
            if let Some(process) = self.find_process(*pid) {
                cpu += process.cpu_percent;
                mem += process.rss_bytes;
                procs.push(process);
            }
        }
        procs.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then_with(|| b.rss_bytes.cmp(&a.rss_bytes))
        });
        (cpu, mem, procs)
    }

    fn render_overview(&self, cx: &mut Context<Self>) -> AnyElement {
        let snap = &self.snapshot;
        let total_procs = snap.processes.len().max(1) as f32;

        let mut content = div().flex().flex_col().gap(px(18.));

        // Page heading.
        content = content.child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap(px(16.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme::text())
                                .child(i18n::tr("分组总览", "Group Overview")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme::text_muted())
                                .child(i18n::tr(
                                "把进程按你的方式归类：内置分类、动态条件树、静态成员与规则库引用，都会在这里实时汇总。",
                                "Classify processes your way: built-in categories, dynamic condition trees, static members and rule references are all summarized live.",
                            )),
                        ),
                )
                .child(
                    div()
                        .id("overview-new-group")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(34.))
                        .px(px(14.))
                        .rounded(px(9.))
                        .bg(theme::accent())
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::on_accent())
                        .hover(|style| style.bg(theme::accent_hi()))
                        .on_click(cx.listener(|this, _, window, cx| this.open_group_editor(None, window, cx)))
                        .child(icon("plus", 14., theme::on_accent()))
                        .child(i18n::tr("新建分组", "New Group")),
                ),
        );

        // Built-in category tiles.
        let mut category_tiles = div().flex().items_stretch().gap(px(12.)).w_full();
        for category in ProcessCategory::ALL {
            let members = self.category_memberships.get(&category);
            let (count, cpu, mem) = match members {
                Some(set) => {
                    let (cpu, mem, procs) = self.summarize_members(set);
                    (procs.len(), cpu, mem)
                }
                None => (0, 0.0, 0),
            };
            let color = theme::category_color(category);
            let share = count as f32 / total_procs;
            let tile = div()
                .id(("overview-cat", category as usize))
                .flex()
                .flex_col()
                .gap(px(10.))
                .flex_1()
                .min_w(px(0.))
                .p(px(14.))
                .rounded(px(13.))
                .bg(theme::panel())
                .border_1()
                .border_color(theme::border_soft())
                .cursor_pointer()
                .hover(|style| {
                    style
                        .border_color(color.opacity(0.5))
                        .bg(theme::surface().opacity(0.65))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.select_category(category, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(icon_tile(theme::category_icon(category), color, 30., 15.))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::text_dim())
                                .child(category.label()),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text())
                                .child(count.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(theme::surface_hi())
                        .overflow_hidden()
                        .child(div().h_full().w(px(190. * share)).bg(color.opacity(0.9))),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.5))
                        .text_color(theme::text_muted())
                        .child(format!("CPU {:.1}%", cpu))
                        .child(tf!("内存 {}", "Mem {}", format_bytes_short(mem))),
                );
            category_tiles = category_tiles.child(tile);
        }
        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(section_caption(i18n::tr(
                    "内置分类 · 与规则库共用判定逻辑",
                    "Built-in categories · same evaluator as the rule library",
                )))
                .child(category_tiles),
        );

        // Custom groups grid.
        let mut grid = div().grid().grid_cols(2).gap(px(14.)).w_full();

        for group in &self.groups {
            let members = self.memberships.get(&group.id);
            let (count, cpu, mem, procs) = match members {
                Some(set) => {
                    let (cpu, mem, procs) = self.summarize_members(set);
                    (set.len(), cpu, mem, procs)
                }
                None => (0, 0.0, 0, Vec::new()),
            };
            let color = theme::group_icon_color(&group.icon);
            let summary =
                truncate_chars(&describe_group(group, &self.saved_rules, &self.groups), 64);
            let gid = group.id;
            let mut referenced = HashSet::new();
            if group.is_dynamic {
                group.condition.referenced_rule_ids(&mut referenced);
            }

            let mut top = div().flex().flex_col().gap(px(5.));
            if procs.is_empty() {
                top = top.child(
                    div()
                        .h(px(68.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(theme::input().opacity(0.6))
                        .text_size(px(11.5))
                        .text_color(theme::text_muted())
                        .child(if group.is_dynamic {
                            i18n::tr(
                                "当前没有匹配的进程，编辑条件或等待新进程出现",
                                "No matching processes yet — edit the conditions or wait for new processes",
                            )
                        } else {
                            i18n::tr(
                                "还没有成员，编辑分组并勾选要固定的进程",
                                "No members yet — edit the group and pick processes to pin",
                            )
                        }),
                );
            } else {
                for process in procs.iter().take(3) {
                    let pcolor = theme::kind_color(process.kind);
                    top = top.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .h(px(21.))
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
                                    .text_size(px(10.5))
                                    .text_color(if process.cpu_percent >= 1.0 {
                                        theme::cpu()
                                    } else {
                                        theme::text_muted()
                                    })
                                    .child(format!("{:.1}%", process.cpu_percent)),
                            )
                            .child(
                                div()
                                    .w(px(58.))
                                    .text_right()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(10.5))
                                    .text_color(theme::text_muted())
                                    .child(format_bytes_short(process.rss_bytes)),
                            ),
                    );
                }
            }

            let card = div()
                .id(eid("group-card", group.id))
                .flex()
                .flex_col()
                .gap(px(11.))
                .p(px(15.))
                .rounded(px(14.))
                .bg(theme::panel())
                .border_1()
                .border_color(theme::border_soft())
                .hover(|style| style.border_color(color.opacity(0.45)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon_tile(&group.icon, color, 34., 17.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::text())
                                        .child(group.name.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .text_size(px(10.5))
                                        .text_color(theme::text_muted())
                                        .child(if group.is_dynamic {
                                            i18n::tr("动态条件树", "Dynamic tree")
                                        } else {
                                            i18n::tr("静态成员", "Static members")
                                        })
                                        .child(dot(theme::text_faint(), 3.))
                                        .child(if group.include_children {
                                            i18n::tr("包含子进程", "Includes children")
                                        } else {
                                            i18n::tr("不含子进程", "No children")
                                        })
                                        .child(dot(theme::text_faint(), 3.))
                                        .child(tf!(
                                            "{} 个条件/成员",
                                            "{} rules/members",
                                            if group.is_dynamic {
                                                group.condition.leaf_count()
                                            } else {
                                                group.members.len()
                                            }
                                        ))
                                        .when(!referenced.is_empty(), |el| {
                                            el.child(dot(theme::text_faint(), 3.)).child(tf!(
                                                "引用 {} 条规则",
                                                "{} rule refs",
                                                referenced.len()
                                            ))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(eid("card-edit", group.id))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(28.))
                                .h(px(28.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::surface_hi()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_group_editor(Some(gid), window, cx);
                                }))
                                .child(icon("edit", 13.5, theme::text_muted())),
                        )
                        .child(
                            div()
                                .id(eid("card-delete", group.id))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(28.))
                                .h(px(28.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::danger().opacity(0.14)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_confirm_delete_group(gid, window, cx);
                                }))
                                .child(icon("trash", 13.5, theme::text_muted())),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(theme::input())
                        .border_1()
                        .border_color(theme::border_soft())
                        .child(icon("filter", 12., color.opacity(0.9)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(11.))
                                .line_height(px(17.))
                                .text_color(theme::text_dim())
                                .child(summary),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(18.))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(15.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme::text())
                                        .child(count.to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme::text_muted())
                                        .child(i18n::tr("进程", "Processes")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(12.5))
                                        .text_color(theme::cpu())
                                        .child(format!("{cpu:.1}%")),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme::text_muted())
                                        .child("CPU"),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(12.5))
                                        .text_color(theme::mem())
                                        .child(format_bytes_short(mem)),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(theme::text_muted())
                                        .child(i18n::tr("内存", "Memory")),
                                ),
                        ),
                )
                .child(top)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt(px(2.))
                        .child(
                            div()
                                .id(eid("card-open", group.id))
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .h(px(28.))
                                .px(px(9.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(color)
                                .hover(|style| style.bg(color.opacity(0.12)))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.select_group(gid, cx)),
                                )
                                .child(if i18n::is_zh() {
                                    format!("查看 {count} 个进程")
                                } else {
                                    format!(
                                        "View {count} {}",
                                        i18n::plural(count, "process", "processes")
                                    )
                                })
                                .child(icon("chevron-right", 12., color)),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme::text_faint())
                                .child(if group.is_dynamic {
                                    if group.condition.negated {
                                        i18n::tr(
                                            "布尔条件树 · 根取反",
                                            "Boolean tree · negated root",
                                        )
                                        .to_string()
                                    } else {
                                        i18n::tr("布尔条件树 · 实时求值", "Boolean tree · live")
                                            .to_string()
                                    }
                                } else {
                                    i18n::tr("按可执行路径固定", "Pinned by executable path").into()
                                }),
                        ),
                );
            grid = grid.child(card);
        }

        // "New group" tile.
        let add_tile = div()
            .id("overview-add-tile")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .min_h(px(206.))
            .p(px(18.))
            .rounded(px(14.))
            .border_1()
            .border_dashed()
            .border_color(theme::border_strong())
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(theme::accent().opacity(0.05))
                    .border_color(theme::accent().opacity(0.55))
            })
            .on_click(cx.listener(|this, _, window, cx| this.open_group_editor(None, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(40.))
                    .h(px(40.))
                    .rounded(px(12.))
                    .bg(theme::accent().opacity(0.12))
                    .border_1()
                    .border_color(theme::accent().opacity(0.25))
                    .child(icon("plus", 19., theme::accent_hi())),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(i18n::tr("新建分组", "New Group")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(17.))
                    .text_color(theme::text_muted())
                    .text_center()
                    .child(i18n::tr(
                        "用 AND / OR / NOT 条件树、静态成员、规则库引用与分组嵌套，创建任意分类。",
                        "Build any category with AND / OR / NOT trees, static members, rule library references and nested groups.",
                    )),
            );
        grid = grid.child(add_tile);

        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap(px(9.))
                .child(section_caption(&tf!(
                    "我的分组 · {}",
                    "My Groups · {}",
                    self.groups.len()
                )))
                .child(grid),
        );

        div()
            .id("overview-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&self.overview_scroll)
            .px(px(22.))
            .py(px(16.))
            .child(content)
            .into_any_element()
    }

    // -----------------------------------------------------------------------
    // Render: detail panel
    // -----------------------------------------------------------------------

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(key) = self.detail_app.clone() {
            return self.render_app_detail(key, cx);
        }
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

        // Panel header.
        let header = div()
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
                    .child(icon("info", 14., theme::accent()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_dim())
                            .child(i18n::tr("进程详情", "Process Details")),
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
            );
        panel = panel.child(header);

        let Some(selected_pid) = self.selected_pid else {
            return panel
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(12.))
                        .px(px(28.))
                        .pt(px(70.))
                        .text_center()
                        .child(icon_tile("search", theme::text_muted(), 54., 25.))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text_dim())
                                .child(i18n::tr("选择一个进程", "Select a process")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(19.))
                                .text_color(theme::text_muted())
                                .child(i18n::tr(
                                    "点击任意进程，查看命令行、内存拆分与 cgroup，或将它快速加入自定义分组。",
                                    "Click any process to inspect its command line, memory breakdown and cgroup, or add it to a custom group.",
                                )),
                        )
                        .child(
                            div()
                                .mt(px(10.))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .w_full()
                                .p(px(12.))
                                .rounded(px(11.))
                                .bg(theme::surface().opacity(0.65))
                                .border_1()
                                .border_color(theme::border_soft())
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(icon("sparkles", 14., theme::accent()))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme::text_dim())
                                                .child(i18n::tr("分组提示", "Grouping tip")),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .line_height(px(17.))
                                        .text_color(theme::text_muted())
                                        .child(i18n::tr(
                                            "在分组编辑器中，可以把“引用分组”放进条件树，成员变化会实时同步。",
                                            "In the group editor you can place a “Group reference” inside a condition tree; membership stays in sync live.",
                                        )),
                                ),
                        ),
                )
                .into_any_element();
        };

        let Some(process) = self.find_process(selected_pid) else {
            return panel
                .child(
                    div()
                        .p(px(20.))
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child(i18n::tr("进程已退出", "Process exited")),
                )
                .into_any_element();
        };
        let color = theme::kind_color(process.kind);

        // Identity block.
        let identity = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .pb(px(14.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(11.))
                    .child(icon_tile(theme::kind_icon(process.kind), color, 42., 20.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .truncate()
                                    .child(process.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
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
                                            .child(process.kind.label()),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::FONT_MONO)
                                            .text_size(px(10.5))
                                            .text_color(theme::text_muted())
                                            .child(format!("PID {}", process.pid)),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .font_family(theme::FONT_MONO)
                    .text_color(theme::text_muted())
                    .child(if process.exe.is_empty() {
                        i18n::tr("（无可执行路径）", "(no executable path)").into()
                    } else {
                        process.exe.clone()
                    }),
            );
        let pid = process.pid;
        let target = process.name.clone();
        let process_actions = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .pb(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_caption(i18n::tr("进程控制", "Process Control")))
                    .child(self.process_options_button(cx, pid, target.clone())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(7.))
                    .child(self.signal_action_button(
                        cx,
                        vec![pid],
                        target.clone(),
                        false,
                        SignalAction::Term,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        vec![pid],
                        target.clone(),
                        false,
                        SignalAction::Stop,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        vec![pid],
                        target.clone(),
                        false,
                        SignalAction::Cont,
                    ))
                    .child(self.signal_action_button(
                        cx,
                        vec![pid],
                        target,
                        false,
                        SignalAction::Kill,
                    )),
            );
        panel = panel.child(identity).child(process_actions);

        // Quick stats 2x2.
        let stat = |label: &'static str, value: String, sub: String, tint: Hsla| -> gpui::Div {
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .flex_1()
                .min_w(px(0.))
                .p(px(10.))
                .rounded(px(10.))
                .bg(theme::surface().opacity(0.7))
                .border_1()
                .border_color(theme::border_soft())
                .child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::text_muted())
                        .child(label),
                )
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tint)
                        .child(value),
                )
                .child(
                    div()
                        .text_size(px(9.5))
                        .text_color(theme::text_faint())
                        .truncate()
                        .child(sub),
                )
        };
        let state_label = state_text(process.state);
        let stats = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(stat(
                        i18n::tr("CPU 占用", "CPU usage"),
                        format!("{:.1}%", process.cpu_percent),
                        tf!(
                            "{} 线程 · 单核为 100%",
                            "{} threads · 100%/core",
                            process.threads
                        ),
                        if process.cpu_percent >= 50.0 {
                            theme::rose()
                        } else {
                            theme::cpu()
                        },
                    ))
                    .child(stat(
                        i18n::tr("常驻内存 RSS", "Resident memory (RSS)"),
                        format_bytes_short(process.rss_bytes),
                        tf!(
                            "虚拟 {}",
                            "Virtual {}",
                            format_bytes_short(process.virtual_bytes)
                        ),
                        theme::mem(),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(stat(
                        i18n::tr("Nice / 状态", "Nice / state"),
                        format!("{} · {}", process.nice, process.state),
                        state_label.to_string(),
                        theme::text(),
                    ))
                    .child(stat(
                        i18n::tr("磁盘 I/O", "Disk I/O"),
                        format_rate(process.disk_read_bps + process.disk_write_bps),
                        if i18n::is_zh() {
                            format!(
                                "读 {} · 写 {}",
                                format_rate(process.disk_read_bps),
                                format_rate(process.disk_write_bps)
                            )
                        } else {
                            format!(
                                "R {} · W {}",
                                format_rate_compact(process.disk_read_bps),
                                format_rate_compact(process.disk_write_bps)
                            )
                        },
                        theme::violet(),
                    )),
            );

        // Selected process trend.
        let trend = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(14.))
            .child(section_caption(i18n::tr("最近趋势", "Recent Trend")))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(theme::text_muted())
                                            .child("CPU %"),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::FONT_MONO)
                                            .text_size(px(10.))
                                            .text_color(theme::cpu())
                                            .child(format!("{:.1}", process.cpu_percent)),
                                    ),
                            )
                            .child(div().h(px(32.)).w_full().child(line_chart(
                                self.detail_cpu_hist.iter().copied().collect(),
                                None,
                                theme::cpu(),
                                true,
                                true,
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(theme::text_muted())
                                            .child(i18n::tr("内存 MB", "Memory MB")),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme::FONT_MONO)
                                            .text_size(px(10.))
                                            .text_color(theme::mem())
                                            .child(format!(
                                                "{:.0}",
                                                process.rss_bytes as f64 / 1048576.0
                                            )),
                                    ),
                            )
                            .child(div().h(px(32.)).w_full().child(line_chart(
                                self.detail_mem_hist.iter().map(|v| *v as f32).collect(),
                                None,
                                theme::mem(),
                                true,
                                true,
                            ))),
                    ),
            );
        panel = panel.child(stats).child(trend);

        // Identity rows.
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .px(px(16.))
                .pt(px(16.))
                .child(section_caption(i18n::tr(
                    "身份与归属",
                    "Identity & Ownership",
                )))
                .child(detail_row(
                    i18n::tr("父进程 PID", "Parent PID"),
                    &process.ppid.to_string(),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("运行用户", "User"),
                    &format!("{} ({})", process.user, process.uid),
                    false,
                ))
                .child(detail_row(
                    i18n::tr("进程状态", "State"),
                    &format!("{} · {}", state_label, process.state),
                    false,
                ))
                .child(detail_row(
                    i18n::tr("启动时间", "Started"),
                    &format_start_time(process.start_time),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("优先级 / Nice", "Priority / Nice"),
                    &format!("{} / {}", process.priority, process.nice),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("累计 CPU 时间", "CPU time"),
                    &format!(
                        "{} / {}",
                        monitor::format_cpu_time(process.cpu_user_secs),
                        monitor::format_cpu_time(process.cpu_system_secs)
                    ),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("控制终端", "Controlling terminal"),
                    if process.has_tty {
                        i18n::tr("有（终端进程）", "Yes (terminal process)")
                    } else {
                        i18n::tr("无", "No")
                    },
                    false,
                ))
                .child(detail_row(
                    i18n::tr("打开的文件描述符", "Open file descriptors"),
                    &process
                        .open_fds
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| i18n::tr("无权限读取", "No permission").into()),
                    true,
                )),
        );

        // Per-thread breakdown (sampled only for the selected process).
        let mut thread_section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(16.))
            .pt(px(16.))
            .child(section_caption(&tf!(
                "线程 · {} 个",
                "Threads · {}",
                process.threads
            )));
        if process.thread_list.is_empty() {
            thread_section = thread_section.child(
                div()
                    .text_size(px(11.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr("正在读取线程明细…", "Reading thread details…")),
            );
        } else {
            let shown = 24usize;
            for thread in process.thread_list.iter().take(shown) {
                let cpu_color = if thread.cpu_percent >= 50.0 {
                    theme::rose()
                } else {
                    theme::cpu()
                };
                thread_section = thread_section.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .h(px(26.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(theme::surface().opacity(0.55))
                        .border_1()
                        .border_color(theme::border_soft())
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(theme::text_dim())
                                .child(thread.name.clone()),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(9.5))
                                .text_color(theme::text_faint())
                                .child(format!("TID {}", thread.tid)),
                        )
                        .child(
                            div()
                                .w(px(14.))
                                .text_center()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.))
                                .text_color(theme::text_muted())
                                .child(thread.state.to_string()),
                        )
                        .child(
                            div()
                                .w(px(46.))
                                .text_right()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.5))
                                .text_color(cpu_color)
                                .child(format!("{:.1}%", thread.cpu_percent)),
                        ),
                );
            }
            if process.thread_list.len() > shown {
                thread_section = thread_section.child(
                    div()
                        .text_size(px(10.5))
                        .text_color(theme::text_muted())
                        .child(tf!(
                            "另有 {} 个线程未显示（按 CPU 排序）",
                            "{} more threads hidden (sorted by CPU)",
                            process.thread_list.len() - shown
                        )),
                );
            }
        }
        panel = panel.child(thread_section);

        // Memory breakdown.
        let pss = process.pss_bytes;
        let mem_total_for_bar = (process.rss_bytes.max(1)) as f32;
        let private_ratio = (process.private_bytes as f32 / mem_total_for_bar).clamp(0.0, 1.0);
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .px(px(16.))
                .pt(px(16.))
                .child(section_caption(i18n::tr("内存拆分", "Memory Breakdown")))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .h(px(7.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(theme::surface_hi())
                        .child(div().h_full().w(px(200. * private_ratio)).bg(theme::mem()))
                        .child(
                            div()
                                .h_full()
                                .w(px(200. * (1.0 - private_ratio)))
                                .bg(theme::blue().opacity(0.7)),
                        ),
                )
                .child(detail_row(
                    i18n::tr("常驻内存 RSS", "Resident memory (RSS)"),
                    &format_bytes(process.rss_bytes),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("比例内存 PSS", "Proportional memory (PSS)"),
                    &pss.map(format_bytes)
                        .unwrap_or_else(|| i18n::tr("正在采样…", "Sampling…").into()),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("私有内存", "Private memory"),
                    &format_bytes(process.private_bytes),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("共享内存", "Shared memory"),
                    &format_bytes(process.shared_bytes),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("虚拟内存", "Virtual memory"),
                    &format_bytes(process.virtual_bytes),
                    true,
                ))
                .child(detail_row(
                    i18n::tr("交换占用", "Swap"),
                    &process
                        .swap_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".into()),
                    true,
                )),
        );

        // Command line & cgroup.
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(7.))
                .px(px(16.))
                .pt(px(16.))
                .child(section_caption(i18n::tr(
                    "命令行与 cgroup",
                    "Command Line & cgroup",
                )))
                .child(code_block(if process.cmdline.is_empty() {
                    i18n::tr(
                        "（内核线程或无法读取命令行）",
                        "(kernel thread or command line unavailable)",
                    )
                    .into()
                } else {
                    process.cmdline.clone()
                }))
                .child(code_block(if process.cgroup.is_empty() {
                    i18n::tr("（无 cgroup 信息）", "(no cgroup information)").into()
                } else {
                    process.cgroup.clone()
                })),
        );

        // Add-to-group list.
        let mut group_actions = div().flex().flex_col().gap(px(6.));
        if self.groups.is_empty() {
            group_actions = group_actions.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "还没有自定义分组。新建一个，把这个进程直接加入。",
                        "No custom groups yet. Create one and add this process directly.",
                    )),
            );
        }
        for group in &self.groups {
            let gid = group.id;
            let pid = process.pid;
            let is_member = self
                .memberships
                .get(&gid)
                .map(|set| set.contains(&pid))
                .unwrap_or(false);
            let gcolor = theme::group_icon_color(&group.icon);
            let action = if is_member {
                div()
                    .id(eid("member-check", group.id))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(25.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .bg(gcolor.opacity(0.10))
                    .text_size(px(10.5))
                    .text_color(gcolor)
                    .child(icon("check", 11., gcolor))
                    .child(i18n::tr("已匹配", "Matched"))
            } else {
                div()
                    .id(eid("add-to-group", group.id))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(25.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .bg(theme::surface_hi())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .text_color(theme::text_dim())
                    .hover(|style| {
                        style
                            .bg(gcolor.opacity(0.16))
                            .border_color(gcolor.opacity(0.4))
                            .text_color(gcolor)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_process_to_group(gid, pid, cx);
                    }))
                    .child(icon("plus", 11., theme::text_muted()))
                    .child(i18n::tr("加入", "Add"))
            };
            group_actions = group_actions.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .pl(px(6.))
                    .child(icon(&group.icon, 13., gcolor))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(group.name.clone()),
                    )
                    .child(action),
            );
        }
        let pid = process.pid;
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(16.))
                .py(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_caption(i18n::tr("加入自定义分组", "Add to Custom Group")))
                        .child(
                            div()
                                .id("detail-new-group")
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .h(px(25.))
                                .px(px(8.))
                                .rounded(px(7.))
                                .cursor_pointer()
                                .text_size(px(10.5))
                                .text_color(theme::accent_hi())
                                .hover(|style| style.bg(theme::accent().opacity(0.12)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_group_editor_for_process(pid, window, cx)
                                }))
                                .child(icon("plus", 11., theme::accent_hi()))
                                .child(i18n::tr("新建并加入", "New & Add")),
                        ),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(16.))
                        .text_color(theme::text_muted())
                        .child(i18n::tr(
                        "动态分组会追加一条“名称包含”条件；静态分组会固定此可执行文件。",
                        "A dynamic group gets a new “Name contains” condition; a static group pins this executable.",
                    )),
                )
                .child(group_actions),
        );

        // Bottom padding.
        panel.child(div().h(px(16.))).into_any_element()
    }

    // -----------------------------------------------------------------------
    // Render: overlays (modals / picker / toast)
    // -----------------------------------------------------------------------

    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(i18n::tr(
            "TuxLens — Linux 资源洞察",
            "TuxLens — Linux Resource Insight",
        ));
        #[cfg(debug_assertions)]
        if !self.debug_env_applied {
            self.debug_env_applied = true;
            self.apply_debug_env(window, cx);
        }
        if self.language_dirty {
            self.language_dirty = false;
            self.refresh_language(window, cx);
        }
        self.ensure_editor_inputs(cx);

        let mut root = if self.compact {
            self.render_compact(cx)
        } else {
            let main_area = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .child(self.render_header(cx))
                .child(self.render_metrics())
                .when(self.view == MainView::List, |el| {
                    el.child(self.render_table_toolbar(cx))
                        .child(self.render_list(cx))
                })
                .when(self.view == MainView::Overview, |el| {
                    el.child(self.render_overview(cx))
                })
                .when(self.view == MainView::Apps, |el| {
                    el.child(self.render_apps(cx))
                })
                .when(matches!(self.view, MainView::Device(_)), |el| {
                    el.child(self.render_device_view(cx))
                })
                .when(self.view == MainView::Services, |el| {
                    el.child(self.render_services(cx))
                });

            let workspace = div()
                .flex()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .h_full()
                .overflow_hidden()
                .child(main_area)
                .when(self.detail_open, |el| el.child(self.render_detail(cx)));

            div()
                .id("tuxlens-root")
                .relative()
                .flex()
                .size_full()
                .track_focus(&self.root_focus)
                .bg(theme::bg())
                .text_color(theme::text())
                .font_family(theme::FONT_SANS)
                .text_size(px(13.))
                .line_height(px(20.))
                .overflow_hidden()
                .on_key_down(cx.listener(Self::handle_root_key_down))
                .child(self.render_sidebar(cx))
                .child(workspace)
        };

        // Only one full-window overlay is attached at a time.  When an option
        // picker is open it replaces the editor overlay visually; the editor
        // state stays alive underneath and returns as soon as a choice is made
        // (or the picker is dismissed).
        if self.picker.is_some() {
            if let Some(picker) = self.render_picker(window, cx) {
                root = root.child(picker);
            }
        } else if let Some(modal) = self.render_modal(window, cx) {
            root = root.child(modal);
        }
        if let Some(toast) = &self.toast {
            let toast_color = toast.color;
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(22.))
                    .left(px(0.))
                    .right(px(0.))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .px(px(14.))
                            .py(px(9.))
                            .rounded_full()
                            .bg(theme::surface_hi())
                            .border_1()
                            .border_color(theme::border_strong())
                            .shadow_lg()
                            .child(dot(toast_color, 7.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text())
                                    .child(toast.message.clone()),
                            ),
                    ),
            );
        }
        root
    }
}

impl Focusable for TuxLensApp {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.root_focus.clone()
    }
}

impl Render for TuxLensApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        TuxLensApp::render(self, window, cx)
    }
}

// ---------------------------------------------------------------------------
// Free helpers
// ---------------------------------------------------------------------------

pub fn bind_text_input_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, None),
        KeyBinding::new("delete", Delete, None),
        KeyBinding::new("left", Left, None),
        KeyBinding::new("right", Right, None),
        KeyBinding::new("shift-left", SelectLeft, None),
        KeyBinding::new("shift-right", SelectRight, None),
        KeyBinding::new("ctrl-a", SelectAll, None),
        KeyBinding::new("ctrl-v", Paste, None),
        KeyBinding::new("ctrl-c", CopyAction, None),
        KeyBinding::new("ctrl-x", Cut, None),
        KeyBinding::new("home", Home, None),
        KeyBinding::new("end", End, None),
        KeyBinding::new("ctrl-shift-u", ShowCharacterPalette, None),
    ]);
}

pub fn build_text_input(
    cx: &mut Context<TuxLensApp>,
    placeholder: impl Into<SharedString>,
    initial: impl Into<SharedString>,
    binding: InputBinding,
    submit: InputSubmit,
) -> Entity<TextInput> {
    let app = cx.entity();
    let placeholder: SharedString = placeholder.into();
    let initial: SharedString = initial.into();
    cx.new(|cx| {
        let app_change = app.clone();
        let binding_for_change = binding.clone();
        let on_change: TextCallback = Rc::new(move |text: &str, _window, cx| {
            let text = text.to_string();
            let binding = binding_for_change.clone();
            app_change.update(cx, |this, cx| this.handle_input_change(binding, &text, cx));
        });
        let on_submit: Option<TextCallback> = if matches!(submit, InputSubmit::None) {
            None
        } else {
            let app_submit = app.clone();
            Some(Rc::new(move |_text: &str, window, cx| {
                app_submit.update(cx, |this, cx| this.handle_input_submit(submit, window, cx));
            }))
        };
        TextInput::new(cx, placeholder, initial, Some(on_change), on_submit)
    })
}

fn spawn_snapshot_poller(cx: &mut Context<TuxLensApp>, rx: Receiver<SystemSnapshot>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            let mut latest: Option<SystemSnapshot> = None;
            while let Ok(snapshot) = rx.try_recv() {
                latest = Some(snapshot);
            }
            let result = this.update(cx, |this, cx| {
                let toast_changed = this.clear_expired_toast();
                if let Some(snapshot) = latest {
                    if !this.paused {
                        this.on_snapshot(snapshot, cx);
                    }
                } else if toast_changed {
                    cx.notify();
                }
            });
            if result.is_err() {
                break;
            }
        }
    })
}

fn spawn_services_poller(cx: &mut Context<TuxLensApp>, rx: Receiver<ServiceMessage>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            while let Ok(message) = rx.try_recv() {
                let result = this.update(cx, |this, cx| this.on_service_message(message, cx));
                if result.is_err() {
                    return;
                }
            }
        }
    })
}

fn sampler_loop(
    detail_pid: Arc<Mutex<Option<u32>>>,
    snap_tx: Sender<SystemSnapshot>,
    wake_rx: Receiver<()>,
) {
    let mut collector = Collector::new();
    let mut first = true;
    loop {
        let detail = *detail_pid.lock().unwrap();
        let snapshot = collector.sample(detail);
        if snap_tx.send(snapshot).is_err() {
            break;
        }
        let wait = if first {
            Duration::from_millis(280)
        } else {
            Duration::from_millis(1000)
        };
        first = false;
        match wake_rx.recv_timeout(wait) {
            Ok(()) => {
                // Drain extra wake-ups, then sample immediately.
                while wake_rx.try_recv().is_ok() {}
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn kind_rank(kind: ProcessKind) -> u8 {
    match kind {
        ProcessKind::Kernel => 0,
        ProcessKind::System => 1,
        ProcessKind::Desktop => 2,
        ProcessKind::Service => 3,
        ProcessKind::Other => 4,
    }
}

/// Build a stable GPUI element id from a prefix and any displayable key.
pub fn eid(prefix: &str, key: impl std::fmt::Display) -> SharedString {
    format!("{prefix}-{key}").into()
}

fn section_caption(label: &str) -> AnyElement {
    div()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_muted())
        .child(label.to_string())
        .into_any_element()
}

fn state_text(state: char) -> &'static str {
    match state {
        'R' => i18n::tr("运行中", "Running"),
        'S' => i18n::tr("可中断睡眠", "Interruptible sleep"),
        'D' => i18n::tr("不可中断睡眠", "Uninterruptible sleep"),
        'T' | 't' => i18n::tr("已停止", "Stopped"),
        'Z' => i18n::tr("僵尸", "Zombie"),
        'I' => i18n::tr("空闲", "Idle"),
        'X' | 'x' => i18n::tr("已退出", "Exited"),
        _ => i18n::tr("未知", "Unknown"),
    }
}

/// Localized process count used across headers, cards and empty states.
fn process_count(count: usize) -> String {
    if i18n::is_zh() {
        format!("{count} 个进程")
    } else {
        format!("{count} {}", i18n::plural(count, "process", "processes"))
    }
}

fn detail_row(label: &str, value: &str, mono: bool) -> AnyElement {
    let mut value_el = div()
        .text_size(px(11.5))
        .text_color(theme::text_dim())
        .text_right()
        .child(value.to_string());
    if mono {
        value_el = value_el.font_family(theme::FONT_MONO).text_size(px(10.8));
    }
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme::text_muted())
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .justify_end()
                .child(value_el),
        )
        .into_any_element()
}

fn code_block(text: String) -> AnyElement {
    div()
        .w_full()
        .p(px(9.))
        .rounded(px(8.))
        .bg(theme::input())
        .border_1()
        .border_color(theme::border_soft())
        .font_family(theme::FONT_MONO)
        .text_size(px(10.2))
        .line_height(px(16.))
        .text_color(theme::text_dim())
        .child(text)
        .into_any_element()
}

/// Card shell for the four system metric cards.
fn metric_card(
    id: &'static str,
    label: &'static str,
    icon_color: Hsla,
    value: &str,
    detail: &str,
    value_color: Hsla,
    footer: gpui::Div,
) -> Stateful<gpui::Div> {
    let icon_name = match id {
        "cpu" => "cpu",
        "memory" => "memory",
        "network" => "network",
        _ => "activity",
    };
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(7.))
        .w_full()
        .h(px(124.))
        .p(px(13.))
        .rounded(px(14.))
        .bg(theme::panel())
        .border_1()
        .border_color(theme::border_soft())
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon_tile(icon_name, icon_color, 26., 14.))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text_dim())
                        .child(label),
                )
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(value_color)
                        .child(value.to_string()),
                ),
        )
        .child(
            div()
                .text_size(px(10.5))
                .text_color(theme::text_muted())
                .truncate()
                .child(detail.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .flex_col()
                .justify_end()
                .child(footer),
        )
}

fn collect_text_value_nodes(node: &ConditionNode, out: &mut Vec<(Uuid, String)>) {
    match &node.kind {
        NodeKind::Rule { rule } => {
            if matches!(rule.kind.value_mode(), ValueMode::Text | ValueMode::Number) {
                out.push((node.id, rule.value.clone()));
            }
        }
        NodeKind::Group { children, .. } => {
            for child in children {
                collect_text_value_nodes(child, out);
            }
        }
        _ => {}
    }
}

fn build_candidates(processes: &[ProcessInfo]) -> Vec<AppCandidate> {
    let mut map: HashMap<String, AppCandidate> = HashMap::new();
    for process in processes {
        if process.kind == ProcessKind::Kernel {
            continue;
        }
        if process.exe.is_empty() && process.name.is_empty() {
            continue;
        }
        let member = process.member();
        match map.get_mut(&member.id) {
            Some(existing) => existing.count += 1,
            None => {
                map.insert(
                    member.id.clone(),
                    AppCandidate {
                        id: member.id,
                        name: process.name.clone(),
                        path: process.exe.clone(),
                        count: 1,
                        kind: process.kind,
                    },
                );
            }
        }
    }
    let mut list: Vec<AppCandidate> = map.into_values().collect();
    list.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}
