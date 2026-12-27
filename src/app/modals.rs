//! Modal overlays: group editor (condition tree + static picker), rule library,
//! rule editor, delete confirmation and the generic option picker sheet.

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, Context, FontWeight, Hsla, IntoElement, ScrollHandle, Stateful, Window, div,
    prelude::*, px, rgba,
};
use uuid::Uuid;

use super::*;

impl TuxLensApp {
    // =======================================================================
    // Opening / closing
    // =======================================================================

    pub(super) fn open_group_editor(
        &mut self,
        editing: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (group, is_new) = match editing.and_then(|id| self.groups.iter().find(|g| g.id == id)) {
            Some(existing) => {
                let mut group = existing.clone();
                if !group.condition.is_group() {
                    let old = std::mem::replace(&mut group.condition, ConditionNode::root());
                    group.condition = ConditionNode::group(Combinator::Any, vec![old]);
                }
                (group, false)
            }
            None => (ProcessGroup::new_dynamic(""), true),
        };
        self.open_group_editor_with(group, is_new, window, cx);
    }

    pub(super) fn open_group_editor_for_process(
        &mut self,
        pid: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(process) = self.find_process(pid).cloned() else {
            return;
        };
        let mut group =
            ProcessGroup::new_dynamic(format!("{} 分组", truncate_chars(process.name.trim(), 14)));
        group.icon = "star".into();
        group.condition = ConditionNode::group(
            Combinator::Any,
            vec![ConditionNode::rule(rule_for_process(&process))],
        );
        group.include_children = true;
        self.open_group_editor_with(group, true, window, cx);
    }

    fn open_group_editor_with(
        &mut self,
        group: ProcessGroup,
        is_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial_name = if is_new {
            if group.name.trim().is_empty() {
                String::new()
            } else {
                group.name.clone()
            }
        } else {
            group.name.clone()
        };
        let name_input = build_text_input(
            cx,
            "给分组起个名字，例如：我的开发工具",
            initial_name.clone(),
            InputBinding::EditorName,
            InputSubmit::SaveGroup,
        );
        let mut editor = GroupEditorState {
            draft_id: group.id,
            is_new,
            name: initial_name,
            icon: if group.icon.is_empty() {
                "layers".into()
            } else {
                group.icon.clone()
            },
            is_dynamic: group.is_dynamic,
            condition: if group.condition.is_group() {
                group.condition
            } else {
                ConditionNode::root()
            },
            members: group.members,
            include_children: group.include_children,
            preview_count: 0,
            preview_names: Vec::new(),
            candidate_search: String::new(),
            candidates: build_candidates(&self.snapshot.processes),
            name_input,
            candidate_input: None,
            value_inputs: HashMap::new(),
            scroll: ScrollHandle::new(),
            notice: None,
        };
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        self.picker = None;
        self.ensure_editor_inputs(cx);
        if let Modal::GroupEditor(editor) = &self.modal {
            let handle = editor.name_input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    pub(super) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        self.picker = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn save_group_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Modal::GroupEditor(editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        let mut group = editor.to_group();
        group.normalize();

        let saved_name = group.name.clone();
        let id = group.id;
        if let Some(existing) = self.groups.iter_mut().find(|g| g.id == id) {
            *existing = group;
        } else {
            self.groups.push(group);
        }
        self.picker = None;
        match store::save_state(&self.groups, &self.saved_rules) {
            Ok(()) => {
                self.selection = Selection::Group(id);
                self.view = MainView::List;
                self.show_toast(format!("已保存分组「{saved_name}」"), theme::accent());
            }
            Err(err) => {
                log::error!("保存分组失败：{err:#}");
                self.show_toast(format!("保存失败：{err:#}"), theme::danger());
            }
        }
        self.rebuild_view();
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn open_confirm_delete_group(
        &mut self,
        id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.groups.iter().find(|g| g.id == id) else {
            return;
        };
        self.modal = Modal::ConfirmDeleteGroup {
            group_id: id,
            name: group.name.clone(),
        };
        self.picker = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Modal::ConfirmDeleteGroup { group_id, name } =
            std::mem::replace(&mut self.modal, Modal::None)
        else {
            return;
        };
        self.groups.retain(|g| g.id != group_id);
        if self.selection == Selection::Group(group_id) {
            self.selection = Selection::All;
        }
        match store::save_state(&self.groups, &self.saved_rules) {
            Ok(()) => self.show_toast(format!("已删除分组「{name}」"), theme::text_dim()),
            Err(err) => self.show_toast(format!("保存失败：{err:#}"), theme::danger()),
        }
        self.rebuild_view();
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn add_process_to_group(
        &mut self,
        group_id: Uuid,
        pid: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(process) = self.find_process(pid).cloned() else {
            return;
        };
        let Some(group) = self.groups.iter_mut().find(|g| g.id == group_id) else {
            return;
        };
        let name = group.name.clone();
        let added = group.add_process(&process);
        if added {
            let _ = store::save_state(&self.groups, &self.saved_rules);
            self.show_toast(
                format!(
                    "已将 {} 加入「{}」",
                    truncate_chars(&process.name, 18),
                    name
                ),
                theme::accent(),
            );
        } else {
            self.show_toast(
                format!("{} 已在「{}」中", truncate_chars(&process.name, 18), name),
                theme::text_dim(),
            );
        }
        self.rebuild_view();
        cx.notify();
    }

    // =======================================================================
    // Group editor: previews and mutations
    // =======================================================================

    pub(super) fn refresh_group_preview(&self, editor: &mut GroupEditorState) {
        let draft = editor.to_group();
        let mut context_groups = self.groups.clone();
        if let Some(existing) = context_groups.iter_mut().find(|g| g.id == draft.id) {
            *existing = draft.clone();
        } else {
            context_groups.push(draft.clone());
        }
        let members = GroupEvaluator::new(
            &context_groups,
            &self.snapshot.processes,
            rules_map(&self.saved_rules),
        )
        .membership_for(draft.id);

        editor.preview_count = members.len();
        let mut hits: Vec<&ProcessInfo> = members
            .iter()
            .filter_map(|pid| self.find_process(*pid))
            .collect();
        hits.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then_with(|| b.rss_bytes.cmp(&a.rss_bytes))
        });
        editor.preview_names = hits.into_iter().take(4).map(|p| p.name.clone()).collect();
    }

    fn mutate_editor(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut GroupEditorState)) {
        let Modal::GroupEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        f(&mut editor);
        editor.notice = None;
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        self.ensure_editor_inputs(cx);
        cx.notify();
    }

    fn set_editor_combinator(
        &mut self,
        group_id: Uuid,
        combinator: Combinator,
        cx: &mut Context<Self>,
    ) {
        self.mutate_editor(cx, |editor| {
            if let Some(node) = editor.condition.find_mut(group_id) {
                if let NodeKind::Group { combinator: c, .. } = &mut node.kind {
                    *c = combinator;
                }
            }
        });
    }

    fn toggle_editor_negation(&mut self, node_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(node) = editor.condition.find_mut(node_id) {
                node.negated = !node.negated;
            }
        });
    }

    fn add_editor_condition(&mut self, parent_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(parent) = editor.condition.find_mut(parent_id) {
                if let NodeKind::Group { children, .. } = &mut parent.kind {
                    children.push(ConditionNode::simple_rule(RuleKind::NameContains, ""));
                }
            }
        });
    }

    fn add_editor_group(&mut self, parent_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(parent) = editor.condition.find_mut(parent_id) {
                if let NodeKind::Group { children, .. } = &mut parent.kind {
                    children.push(ConditionNode::group(
                        Combinator::Any,
                        vec![ConditionNode::simple_rule(RuleKind::NameContains, "")],
                    ));
                }
            }
        });
    }

    fn remove_editor_node(&mut self, node_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            editor.condition.remove(node_id);
        });
    }

    fn set_editor_node_kind(&mut self, node_id: Uuid, kind: RuleKind, cx: &mut Context<Self>) {
        let Modal::GroupEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        if let Some(node) = editor.condition.find_mut(node_id) {
            if let NodeKind::Rule { rule } = &mut node.kind {
                rule.kind = kind;
                rule.value = kind.default_value();
                editor.value_inputs.remove(&node_id);
            }
        }
        editor.notice = None;
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        self.ensure_editor_inputs(cx);
        cx.notify();
    }

    fn set_editor_choice(&mut self, node_id: Uuid, value: String, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(node) = editor.condition.find_mut(node_id) {
                if let NodeKind::Rule { rule } = &mut node.kind {
                    rule.value = value;
                }
            }
        });
    }

    fn set_editor_rule_ref(&mut self, node_id: Uuid, rule_id: Uuid, cx: &mut Context<Self>) {
        let Modal::GroupEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        if let Some(node) = editor.condition.find_mut(node_id) {
            node.kind = NodeKind::RuleRef { rule_id };
        }
        editor.value_inputs.remove(&node_id);
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        cx.notify();
    }

    fn append_editor_rule_ref(&mut self, parent_id: Uuid, rule_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(parent) = editor.condition.find_mut(parent_id) {
                if let NodeKind::Group { children, .. } = &mut parent.kind {
                    children.push(ConditionNode::rule_ref(rule_id));
                }
            }
        });
    }

    fn set_editor_group_ref(&mut self, node_id: Uuid, group_id: Uuid, cx: &mut Context<Self>) {
        let Modal::GroupEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        if let Some(node) = editor.condition.find_mut(node_id) {
            node.kind = NodeKind::GroupRef { group_id };
        }
        editor.value_inputs.remove(&node_id);
        self.refresh_group_preview(&mut editor);
        self.modal = Modal::GroupEditor(editor);
        cx.notify();
    }

    fn append_editor_group_ref(&mut self, parent_id: Uuid, group_id: Uuid, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(parent) = editor.condition.find_mut(parent_id) {
                if let NodeKind::Group { children, .. } = &mut parent.kind {
                    children.push(ConditionNode::group_ref(group_id));
                }
            }
        });
    }

    fn toggle_editor_member(&mut self, candidate_id: String, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            if let Some(pos) = editor.members.iter().position(|m| m.id == candidate_id) {
                editor.members.remove(pos);
                return;
            }
            if let Some(candidate) = editor.candidates.iter().find(|c| c.id == candidate_id) {
                editor.members.push(GroupMember {
                    id: candidate.id.clone(),
                    name: candidate.name.clone(),
                    path: candidate.path.clone(),
                });
            }
        });
    }

    pub(super) fn set_editor_dynamic(&mut self, dynamic: bool, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            editor.is_dynamic = dynamic;
        });
    }

    fn toggle_editor_include_children(&mut self, cx: &mut Context<Self>) {
        self.mutate_editor(cx, |editor| {
            editor.include_children = !editor.include_children;
        });
    }

    // =======================================================================
    // Rule library / rule editor
    // =======================================================================

    pub(super) fn open_rule_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Modal::RuleLibrary(RuleLibraryState {
            builtin_scroll: ScrollHandle::new(),
            user_scroll: ScrollHandle::new(),
        });
        self.picker = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub(super) fn open_rule_editor(
        &mut self,
        editing: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = editing.and_then(|id| self.saved_rules.iter().find(|r| r.id == id).cloned());
        let (editing_id, name, rule) = match existing {
            Some(saved) => {
                let inner = saved
                    .rule()
                    .cloned()
                    .unwrap_or_else(|| GroupRule::new(RuleKind::NameContains, ""));
                (Some(saved.id), saved.name, inner)
            }
            None => (
                None,
                String::new(),
                GroupRule::new(RuleKind::NameContains, ""),
            ),
        };
        let name_input = build_text_input(
            cx,
            "规则名称，例如：我的浏览器",
            name.clone(),
            InputBinding::RuleEditorName,
            InputSubmit::SaveRuleEditor,
        );
        let mut editor = RuleEditorState {
            editing_id,
            name,
            rule,
            preview_count: 0,
            preview_names: Vec::new(),
            name_input,
            value_input: None,
            scroll: ScrollHandle::new(),
            notice: None,
        };
        self.refresh_rule_preview(&mut editor);
        self.modal = Modal::RuleEditor(editor);
        self.picker = None;
        self.ensure_editor_inputs(cx);
        if let Modal::RuleEditor(editor) = &self.modal {
            let handle = editor.name_input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    pub(super) fn cancel_rule_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_rule_library(window, cx);
    }

    pub(super) fn refresh_rule_preview(&self, editor: &mut RuleEditorState) {
        let count = count_rule_matches(&self.snapshot.processes, &editor.rule);
        editor.preview_count = count;
        let mut hits: Vec<&ProcessInfo> = self
            .snapshot
            .processes
            .iter()
            .filter(|p| rule_matches(p, &editor.rule))
            .collect();
        hits.sort_by(|a, b| {
            b.cpu_percent
                .total_cmp(&a.cpu_percent)
                .then_with(|| b.rss_bytes.cmp(&a.rss_bytes))
        });
        editor.preview_names = hits.into_iter().take(4).map(|p| p.name.clone()).collect();
    }

    fn validate_rule_editor(editor: &RuleEditorState) -> Result<(), String> {
        let rule = &editor.rule;
        if rule.is_vacuous() {
            return Err("请填写规则的匹配值".into());
        }
        let value = rule.value.trim();
        match rule.kind {
            RuleKind::Uid | RuleKind::ThreadsAtLeast => {
                value
                    .parse::<u32>()
                    .map_err(|_| "请输入有效的非负整数".to_string())?;
            }
            RuleKind::CpuAtLeast | RuleKind::MemAtLeastMb => {
                let parsed: f64 = value
                    .parse()
                    .map_err(|_| "请输入有效的数字，例如 5 或 512".to_string())?;
                if parsed < 0.0 || !parsed.is_finite() {
                    return Err("数值必须大于等于 0".into());
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn save_rule_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Modal::RuleEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        if let Err(message) = Self::validate_rule_editor(&editor) {
            editor.notice = Some(message);
            self.modal = Modal::RuleEditor(editor);
            cx.notify();
            return;
        }
        let mut rule = editor.rule.clone();
        rule.value = rule.value.trim().to_string();
        let name = if editor.name.trim().is_empty() {
            truncate_chars(&describe_rule(&rule), 24)
        } else {
            editor.name.trim().to_string()
        };
        let is_new = editor.editing_id.is_none();
        if let Some(id) = editor.editing_id {
            if let Some(existing) = self.saved_rules.iter_mut().find(|r| r.id == id) {
                existing.name = name.clone();
                existing.content = SavedRuleContent::Rule { rule };
                existing.is_builtin = false;
            }
        } else {
            let mut saved = SavedRule::user_rule(name.clone(), rule);
            saved.is_builtin = false;
            self.saved_rules.push(saved);
        }
        match store::save_state(&self.groups, &self.saved_rules) {
            Ok(()) => self.show_toast(
                if is_new {
                    format!("已保存规则「{name}」")
                } else {
                    format!("已更新规则「{name}」，所有引用已同步")
                },
                theme::accent(),
            ),
            Err(err) => self.show_toast(format!("保存失败：{err:#}"), theme::danger()),
        }
        self.rebuild_view();
        self.modal = Modal::RuleLibrary(RuleLibraryState {
            builtin_scroll: ScrollHandle::new(),
            user_scroll: ScrollHandle::new(),
        });
        self.picker = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    fn set_rule_editor_kind(&mut self, kind: RuleKind, cx: &mut Context<Self>) {
        let Modal::RuleEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        editor.rule.kind = kind;
        editor.rule.value = kind.default_value();
        editor.value_input = None;
        editor.notice = None;
        self.refresh_rule_preview(&mut editor);
        self.modal = Modal::RuleEditor(editor);
        self.ensure_editor_inputs(cx);
        cx.notify();
    }

    fn set_rule_editor_choice(&mut self, value: String, cx: &mut Context<Self>) {
        let Modal::RuleEditor(mut editor) = std::mem::replace(&mut self.modal, Modal::None) else {
            return;
        };
        editor.rule.value = value;
        editor.notice = None;
        self.refresh_rule_preview(&mut editor);
        self.modal = Modal::RuleEditor(editor);
        cx.notify();
    }

    fn rule_reference_count(&self, rule_id: Uuid) -> usize {
        self.groups
            .iter()
            .filter(|group| {
                if !group.is_dynamic {
                    return false;
                }
                let mut ids = HashSet::new();
                group.condition.referenced_rule_ids(&mut ids);
                ids.contains(&rule_id)
            })
            .count()
    }

    fn delete_user_rule(&mut self, rule_id: Uuid, cx: &mut Context<Self>) {
        let references = self.rule_reference_count(rule_id);
        if references > 0 {
            self.show_toast(
                format!("该规则正被 {references} 个分组引用，请先移除引用再删除"),
                theme::warning(),
            );
            cx.notify();
            return;
        }
        let name = self
            .saved_rules
            .iter()
            .find(|r| r.id == rule_id)
            .map(|r| r.name.clone())
            .unwrap_or_default();
        self.saved_rules.retain(|r| r.id != rule_id);
        if let Err(err) = store::save_state(&self.groups, &self.saved_rules) {
            self.show_toast(format!("保存失败：{err:#}"), theme::danger());
        } else {
            self.show_toast(format!("已删除规则「{name}」"), theme::text_dim());
        }
        self.rebuild_view();
        cx.notify();
    }

    // =======================================================================
    // Picker
    // =======================================================================

    fn open_picker(
        &mut self,
        title: impl Into<String>,
        action: PickerAction,
        options: Vec<PickerOption>,
        selected: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let search_input = build_text_input(
            cx,
            "筛选选项…",
            "",
            InputBinding::PickerSearch,
            InputSubmit::None,
        );
        let handle = search_input.read(cx).focus_handle(cx);
        self.picker = Some(PickerState {
            title: title.into(),
            action,
            options,
            selected,
            search: String::new(),
            search_input,
            scroll: ScrollHandle::new(),
        });
        window.focus(&handle, cx);
        cx.notify();
    }

    pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picker = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    fn kind_options() -> Vec<PickerOption> {
        RuleKind::ALL
            .iter()
            .map(|kind| PickerOption {
                id: kind.id().to_string(),
                title: kind.title().to_string(),
                subtitle: format!("{} · {}", kind.group(), kind.description()),
                icon: rule_kind_icon(*kind).to_string(),
                color: rule_kind_color(*kind),
                badge: None,
            })
            .collect()
    }

    pub(super) fn open_editor_kind_picker(
        &mut self,
        node_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = match &self.modal {
            Modal::GroupEditor(editor) => {
                editor
                    .condition
                    .find(node_id)
                    .and_then(|node| match &node.kind {
                        NodeKind::Rule { rule } => Some(rule.kind.id().to_string()),
                        _ => None,
                    })
            }
            _ => None,
        };
        self.open_picker(
            "选择条件类型",
            PickerAction::NodeRuleKind(node_id),
            Self::kind_options(),
            selected,
            window,
            cx,
        );
    }

    fn rule_ref_options(&self) -> Vec<PickerOption> {
        all_rules(&self.saved_rules)
            .into_iter()
            .map(|rule| {
                let subtitle = match &rule.content {
                    SavedRuleContent::Rule { rule } => describe_rule(rule),
                    SavedRuleContent::Condition { .. } => {
                        if rule.detail.is_empty() {
                            "组合条件（只读）".into()
                        } else {
                            rule.detail.clone()
                        }
                    }
                };
                let is_builtin = rule.is_builtin;
                PickerOption {
                    id: rule.id.to_string(),
                    title: rule.name,
                    subtitle,
                    icon: if is_builtin { "lock" } else { "book" }.into(),
                    color: if is_builtin {
                        theme::blue()
                    } else {
                        theme::accent()
                    },
                    badge: Some(if is_builtin { "内置" } else { "自定义" }.into()),
                }
            })
            .collect()
    }

    fn open_rule_ref_picker(&mut self, node_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let selected = match &self.modal {
            Modal::GroupEditor(editor) => {
                editor
                    .condition
                    .find(node_id)
                    .and_then(|node| match &node.kind {
                        NodeKind::RuleRef { rule_id } => Some(rule_id.to_string()),
                        _ => None,
                    })
            }
            _ => None,
        };
        self.open_picker(
            "引用规则库",
            PickerAction::NodeRuleRef(node_id),
            self.rule_ref_options(),
            selected,
            window,
            cx,
        );
    }

    fn open_new_rule_ref_picker(
        &mut self,
        parent_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_picker(
            "添加规则库引用",
            PickerAction::NodeNewRuleRef(parent_id),
            self.rule_ref_options(),
            None,
            window,
            cx,
        );
    }

    fn group_ref_options(&self) -> Vec<PickerOption> {
        let editing_id = match &self.modal {
            Modal::GroupEditor(editor) => Some(editor.draft_id),
            _ => None,
        };
        self.groups
            .iter()
            .filter(|group| Some(group.id) != editing_id)
            .map(|group| {
                let count = self
                    .memberships
                    .get(&group.id)
                    .map(|s| s.len())
                    .unwrap_or(0);
                PickerOption {
                    id: group.id.to_string(),
                    title: group.name.clone(),
                    subtitle: format!(
                        "{} · 当前 {} 个进程",
                        truncate_chars(&describe_group(group, &self.saved_rules, &self.groups), 48),
                        count
                    ),
                    icon: group.icon.clone(),
                    color: theme::group_icon_color(&group.icon),
                    badge: Some(if group.is_dynamic { "动态" } else { "静态" }.into()),
                }
            })
            .collect()
    }

    fn open_group_ref_picker(
        &mut self,
        node_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = match &self.modal {
            Modal::GroupEditor(editor) => {
                editor
                    .condition
                    .find(node_id)
                    .and_then(|node| match &node.kind {
                        NodeKind::GroupRef { group_id } => Some(group_id.to_string()),
                        _ => None,
                    })
            }
            _ => None,
        };
        let options = self.group_ref_options();
        if options.is_empty() {
            self.show_toast(
                "还没有其它分组可供引用，请先创建另一个分组",
                theme::warning(),
            );
            cx.notify();
            return;
        }
        self.open_picker(
            "引用另一个分组",
            PickerAction::NodeGroupRef(node_id),
            options,
            selected,
            window,
            cx,
        );
    }

    fn open_new_group_ref_picker(
        &mut self,
        parent_id: Uuid,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self.group_ref_options();
        if options.is_empty() {
            self.show_toast(
                "还没有其它分组可供引用，请先创建另一个分组",
                theme::warning(),
            );
            cx.notify();
            return;
        }
        self.open_picker(
            "添加分组引用",
            PickerAction::NodeNewGroupRef(parent_id),
            options,
            None,
            window,
            cx,
        );
    }

    fn open_choice_picker(&mut self, node_id: Uuid, window: &mut Window, cx: &mut Context<Self>) {
        let (kind, selected) = match &self.modal {
            Modal::GroupEditor(editor) => match editor.condition.find(node_id) {
                Some(node) => match &node.kind {
                    NodeKind::Rule { rule } => (Some(rule.kind), Some(rule.value.clone())),
                    _ => (None, None),
                },
                None => (None, None),
            },
            _ => (None, None),
        };
        let Some(kind) = kind else { return };
        let ValueMode::Choice(choices) = kind.value_mode() else {
            return;
        };
        let options = choices
            .iter()
            .map(|choice| PickerOption {
                id: choice.value.to_string(),
                title: choice.label.to_string(),
                subtitle: format!("{} = {}", kind.title(), choice.value),
                icon: "check".into(),
                color: theme::accent(),
                badge: None,
            })
            .collect();
        self.open_picker(
            format!("选择{}", kind.title()),
            PickerAction::NodeChoice(node_id),
            options,
            selected,
            window,
            cx,
        );
    }

    fn open_rule_editor_kind_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = match &self.modal {
            Modal::RuleEditor(editor) => Some(editor.rule.kind.id().to_string()),
            _ => None,
        };
        self.open_picker(
            "选择条件类型",
            PickerAction::RuleEditorKind,
            Self::kind_options(),
            selected,
            window,
            cx,
        );
    }

    fn open_icon_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = match &self.modal {
            Modal::GroupEditor(editor) => Some(editor.icon.clone()),
            _ => None,
        };
        let options = GROUP_ICONS
            .iter()
            .map(|icon| PickerOption {
                id: icon.to_string(),
                title: group_icon_label(icon).to_string(),
                subtitle: format!("分组图标 · {icon}"),
                icon: icon.to_string(),
                color: theme::group_icon_color(icon),
                badge: None,
            })
            .collect();
        self.open_picker(
            "选择分组图标",
            PickerAction::GroupIcon,
            options,
            selected,
            window,
            cx,
        );
    }

    pub(super) fn handle_picker_choice(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        match picker.action {
            PickerAction::NodeRuleKind(node_id) => {
                if let Some(kind) = RuleKind::from_id(&id) {
                    self.set_editor_node_kind(node_id, kind, cx);
                }
            }
            PickerAction::NodeRuleRef(node_id) => {
                if let Ok(rule_id) = Uuid::parse_str(&id) {
                    self.set_editor_rule_ref(node_id, rule_id, cx);
                }
            }
            PickerAction::NodeNewRuleRef(parent_id) => {
                if let Ok(rule_id) = Uuid::parse_str(&id) {
                    self.append_editor_rule_ref(parent_id, rule_id, cx);
                }
            }
            PickerAction::NodeGroupRef(node_id) => {
                if let Ok(group_id) = Uuid::parse_str(&id) {
                    self.set_editor_group_ref(node_id, group_id, cx);
                }
            }
            PickerAction::NodeNewGroupRef(parent_id) => {
                if let Ok(group_id) = Uuid::parse_str(&id) {
                    self.append_editor_group_ref(parent_id, group_id, cx);
                }
            }
            PickerAction::NodeChoice(node_id) => {
                self.set_editor_choice(node_id, id, cx);
            }
            PickerAction::RuleEditorKind => {
                if let Some(kind) = RuleKind::from_id(&id) {
                    self.set_rule_editor_kind(kind, cx);
                }
            }
            PickerAction::GroupIcon => {
                self.mutate_editor(cx, |editor| {
                    editor.icon = id;
                });
            }
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    // =======================================================================
    // Render: modal dispatch
    // =======================================================================

    pub(super) fn render_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let viewport = window.viewport_size();
        let vw = viewport.width.as_f32();
        let vh = viewport.height.as_f32();
        match &self.modal {
            Modal::None => None,
            Modal::GroupEditor(editor) => Some(self.render_group_editor(editor, vw, vh, cx)),
            Modal::RuleLibrary(library) => Some(self.render_rule_library(library, vw, vh, cx)),
            Modal::RuleEditor(editor) => Some(self.render_rule_editor(editor, vw, vh, cx)),
            Modal::ConfirmDeleteGroup { group_id, name } => {
                Some(self.render_confirm_delete(*group_id, name, cx))
            }
        }
    }

    fn overlay_shell(id: &'static str, card: gpui::Div, width: f32, vw: f32) -> AnyElement {
        div()
            .id(id)
            .occlude()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x03070bd9))
            .child(
                card.w(px(width.min(vw - 32.0)))
                    .flex()
                    .flex_col()
                    .rounded(px(18.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_strong())
                    .shadow_2xl()
                    .overflow_hidden(),
            )
            .into_any_element()
    }

    // =======================================================================
    // Render: group editor
    // =======================================================================

    fn render_group_editor(
        &self,
        editor: &GroupEditorState,
        vw: f32,
        vh: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card_height = (vh - 48.0).clamp(540.0, 792.0);
        let icon_color = theme::group_icon_color(&editor.icon);
        let is_new = editor.is_new;

        // Header.
        let header = div()
            .flex()
            .items_center()
            .gap(px(11.))
            .px(px(22.))
            .py(px(15.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(icon_tile(&editor.icon, icon_color, 34., 17.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child(if is_new {
                                "新建分组"
                            } else {
                                "编辑分组"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child("组合条件、嵌套条件组、规则库引用与分组引用都会实时求值"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(27.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(theme::accent().opacity(0.1))
                    .border_1()
                    .border_color(theme::accent().opacity(0.22))
                    .child(dot(theme::accent(), 6.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_family(theme::FONT_MONO)
                            .text_color(theme::accent_hi())
                            .child(format!("命中 {} 个进程", editor.preview_count)),
                    ),
            )
            .child(
                div()
                    .id("close-group-editor")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close_modal(window, cx)))
                    .child(icon("x", 15., theme::text_muted())),
            );

        // Row: icon + name + type switch.
        let name_box = div()
            .flex()
            .items_center()
            .flex_1()
            .min_w(px(0.))
            .h(px(42.))
            .px(px(12.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .text_size(px(14.))
            .line_height(px(20.))
            .text_color(theme::text())
            .child(editor.name_input.clone());

        let type_tab = |dynamic: bool,
                        label: &'static str,
                        ic: &'static str|
         -> Stateful<gpui::Div> {
            let active = editor.is_dynamic == dynamic;
            div()
                .id(("group-type-tab", if dynamic { 0usize } else { 1usize }))
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(30.))
                .px(px(12.))
                .rounded(px(8.))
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
                .on_click(cx.listener(move |this, _, _, cx| this.set_editor_dynamic(dynamic, cx)))
                .child(icon(
                    ic,
                    13.,
                    if active {
                        theme::accent_hi()
                    } else {
                        theme::text_muted()
                    },
                ))
                .child(label)
        };
        let type_switch = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(10.))
            .bg(theme::surface())
            .border_1()
            .border_color(theme::border())
            .child(type_tab(true, "动态规则", "sparkles"))
            .child(type_tab(false, "静态成员", "cube"));

        let top_row = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("pick-group-icon")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .h(px(42.))
                    .px(px(8.))
                    .rounded(px(11.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|style| style.border_color(icon_color.opacity(0.6)))
                    .on_click(cx.listener(|this, _, window, cx| this.open_icon_picker(window, cx)))
                    .child(icon_tile(&editor.icon, icon_color, 30., 16.))
                    .child(icon("chevron-down", 12., theme::text_muted())),
            )
            .child(name_box)
            .child(type_switch);

        // Body content.
        let mut body = div()
            .id("group-editor-scroll")
            .flex()
            .flex_col()
            .gap(px(14.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&editor.scroll)
            .px(px(22.))
            .py(px(16.))
            .child(top_row);

        if editor.is_dynamic {
            let tree = self.render_editor_node(&editor.condition, editor, 0, cx);
            body = body.child(tree);
        } else {
            body = body.child(self.render_static_member_picker(editor, cx));
        }

        // Include children + preview.
        let include_on = editor.include_children;
        let preview_color = if editor.preview_count > 0 {
            theme::accent()
        } else {
            theme::warning()
        };
        let preview_names = if editor.preview_names.is_empty() {
            if editor.is_dynamic {
                "当前条件不会匹配任何进程。添加条件、填写匹配值，或改为更宽松的组合方式。"
                    .to_string()
            } else {
                "尚未选择任何成员。在上方列表中勾选进程，成员会按可执行路径固定下来。".to_string()
            }
        } else {
            format!("例如：{}", editor.preview_names.join("、"))
        };
        let summary_row = div()
            .flex()
            .items_center()
            .gap(px(9.))
            .p(px(11.))
            .rounded(px(11.))
            .bg(theme::surface().opacity(0.55))
            .border_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .id("toggle-include-children")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_editor_include_children(cx)))
                    .child(checkbox(include_on, theme::accent()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text())
                            .child("包含子进程"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(theme::text_muted())
                    .child("匹配到的进程，其所有后代（子进程、孙进程…）也计入本组；显式“非”条件可硬排除。"),
            );

        let preview_box = div()
            .flex()
            .flex_col()
            .gap(px(5.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(preview_color.opacity(0.06))
            .border_1()
            .border_color(preview_color.opacity(0.22))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(icon("sparkles", 14., preview_color))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text())
                            .child("实时预览"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_family(theme::FONT_MONO)
                            .text_color(preview_color)
                            .child(format!("命中 {} 个进程", editor.preview_count)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(if editor.is_dynamic {
                                "条件或进程变化时自动重算"
                            } else {
                                "按成员的可执行路径匹配"
                            }),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(theme::text_dim())
                    .child(preview_names),
            );
        body = body.child(summary_row).child(preview_box);

        // Footer.
        let footer_left = if let Some(notice) = &editor.notice {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon("alert", 13., theme::warning()))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::warning())
                        .child(notice.clone()),
                )
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon("info", 13., theme::text_muted()))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::text_muted())
                        .child(if editor.is_dynamic {
                            "动态分组 · 条件树支持任意嵌套与取反"
                        } else {
                            "静态分组 · 成员按可执行路径固定"
                        }),
                )
        };
        let footer =
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(22.))
                .py(px(13.))
                .flex_shrink_0()
                .border_t_1()
                .border_color(theme::border_soft())
                .bg(theme::panel())
                .child(footer_left)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("group-editor-cancel")
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(34.))
                                .px(px(16.))
                                .rounded(px(9.))
                                .bg(theme::surface())
                                .border_1()
                                .border_color(theme::border())
                                .cursor_pointer()
                                .text_size(px(12.5))
                                .text_color(theme::text_dim())
                                .hover(|style| style.bg(theme::surface_hi()))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                                )
                                .child("取消"),
                        )
                        .child(
                            div()
                                .id("group-editor-save")
                                .flex()
                                .items_center()
                                .justify_center()
                                .gap(px(6.))
                                .h(px(34.))
                                .px(px(18.))
                                .rounded(px(9.))
                                .bg(theme::accent())
                                .cursor_pointer()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::bg())
                                .hover(|style| style.bg(theme::accent_hi()))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_group_editor(window, cx)
                                }))
                                .child(icon("check", 14., theme::bg()))
                                .child(if is_new {
                                    "创建分组"
                                } else {
                                    "保存修改"
                                }),
                        ),
                );

        let card = div()
            .flex()
            .flex_col()
            .h(px(card_height))
            .child(header)
            .child(body)
            .child(footer);
        Self::overlay_shell("group-editor-overlay", card, 900.0, vw)
    }

    fn render_editor_node(
        &self,
        node: &ConditionNode,
        editor: &GroupEditorState,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &node.kind {
            NodeKind::Group {
                combinator,
                children,
            } => {
                let is_root = depth == 0;
                let negated = node.negated;
                let node_id = node.id;

                let tab = |value: Combinator,
                           label: &'static str,
                           short: &'static str|
                 -> Stateful<gpui::Div> {
                    let active = *combinator == value;
                    let tab_id = eid(
                        if value == Combinator::Any {
                            "combinator-any"
                        } else {
                            "combinator-all"
                        },
                        node_id,
                    );
                    div()
                        .id(tab_id)
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .h(px(26.))
                        .px(px(9.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(if active {
                            theme::accent().opacity(0.17)
                        } else {
                            rgba(0x00000000).into()
                        })
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme::accent_hi()
                        } else {
                            theme::text_muted()
                        })
                        .hover(|style| style.text_color(theme::text()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_editor_combinator(node_id, value, cx)
                        }))
                        .child(label)
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_size(px(9.5))
                                .text_color(if active {
                                    theme::accent()
                                } else {
                                    theme::text_faint()
                                })
                                .child(short),
                        )
                };

                let mut header = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .p(px(2.))
                            .rounded(px(9.))
                            .bg(theme::input())
                            .border_1()
                            .border_color(theme::border_soft())
                            .child(tab(Combinator::Any, "满足任一", "OR"))
                            .child(tab(Combinator::All, "满足全部", "AND")),
                    )
                    .child(
                        div()
                            .id(eid("toggle-neg", node_id))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .h(px(27.))
                            .px(px(9.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(if negated {
                                theme::warning().opacity(0.15)
                            } else {
                                rgba(0x00000000).into()
                            })
                            .border_1()
                            .border_color(if negated {
                                theme::warning().opacity(0.4)
                            } else {
                                rgba(0x00000000).into()
                            })
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if negated {
                                theme::warning()
                            } else {
                                theme::text_muted()
                            })
                            .hover(|style| style.bg(theme::surface_hi()).text_color(theme::text()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_editor_negation(node_id, cx)
                            }))
                            .child("非")
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(if negated {
                                        theme::warning().opacity(0.8)
                                    } else {
                                        theme::text_faint()
                                    })
                                    .child("取反"),
                            ),
                    )
                    .child(div().flex_1());

                let text_button = |id: gpui::SharedString,
                                   icon_name: &'static str,
                                   label: &'static str,
                                   color: Hsla|
                 -> Stateful<gpui::Div> {
                    div()
                        .id(id)
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(27.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(color)
                        .hover(|style| style.bg(theme::surface_hi()).text_color(theme::text()))
                        .child(icon(icon_name, 12., color))
                        .child(label)
                };

                header = header
                    .child(
                        text_button(eid("add-rule", node_id), "plus", "条件", theme::text_dim())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.add_editor_condition(node_id, cx)
                            })),
                    )
                    .when(depth < 4, |el| {
                        el.child(
                            text_button(
                                eid("add-group", node_id),
                                "layers",
                                "条件组",
                                theme::text_dim(),
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.add_editor_group(node_id, cx)
                                }),
                            ),
                        )
                    })
                    .when(!is_root, |el| {
                        el.child(
                            text_button(
                                eid("group-ref", node_id),
                                "book",
                                "引用分组",
                                theme::text_dim(),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.open_new_group_ref_picker(node_id, window, cx)
                                },
                            )),
                        )
                    })
                    .when(!is_root, |el| {
                        el.child(
                            div()
                                .id(eid("remove-node", node_id))
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(27.))
                                .h(px(27.))
                                .rounded(px(7.))
                                .cursor_pointer()
                                .hover(|style| style.bg(theme::danger().opacity(0.14)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_editor_node(node_id, cx)
                                }))
                                .child(icon("trash", 13., theme::text_muted())),
                        )
                    });

                if is_root {
                    header = header.child(
                        text_button(
                            eid("add-rule-ref", node_id),
                            "book",
                            "引用规则",
                            theme::text_dim(),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_new_rule_ref_picker(node_id, window, cx)
                            },
                        )),
                    );
                }

                let mut children_col = div().flex().flex_col().gap(px(8.)).w_full();
                if children.is_empty() {
                    children_col = children_col.child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap(px(8.))
                            .py(px(22.))
                            .w_full()
                            .rounded(px(11.))
                            .border_1()
                            .border_dashed()
                            .border_color(theme::border_strong())
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme::text_muted())
                                    .child("这个条件组还是空的"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(primary_small_button(
                                        "add-empty-rule",
                                        "plus",
                                        "添加条件",
                                        cx.listener(move |this, _, _, cx| {
                                            this.add_editor_condition(node_id, cx)
                                        }),
                                    ))
                                    .child(ghost_small_button(
                                        "add-empty-ref",
                                        "book",
                                        "引用规则库",
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_new_rule_ref_picker(node_id, window, cx)
                                        }),
                                    )),
                            ),
                    );
                } else {
                    for child in children {
                        children_col = children_col.child(self.render_editor_node(
                            child,
                            editor,
                            depth + 1,
                            cx,
                        ));
                    }
                }

                let mut container = div()
                    .id(eid("cond-group", node_id))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .w_full()
                    .child(header);
                if negated {
                    container = container.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .text_size(px(10.5))
                            .text_color(theme::warning().opacity(0.9))
                            .child(icon("alert", 12., theme::warning()))
                            .child(if *combinator == Combinator::All {
                                "取反的“满足全部”组：不满足内部条件的进程会被硬排除，优先于包含子进程。"
                            } else {
                                "取反组：不满足内部条件的进程才会计入；作为“全部”的子条件时会硬排除。"
                            }),
                    );
                }
                container = container.child(children_col);
                if is_root {
                    container.into_any_element()
                } else {
                    container
                        .p(px(11.))
                        .rounded(px(12.))
                        .bg(theme::surface().opacity(0.55))
                        .border_1()
                        .border_color(if negated {
                            theme::warning().opacity(0.4)
                        } else {
                            theme::border()
                        })
                        .into_any_element()
                }
            }
            NodeKind::Rule { rule } => {
                let node_id = node.id;
                let negated = node.negated;
                let row = self.render_rule_leaf(node_id, negated, rule, editor, cx);
                row.into_any_element()
            }
            NodeKind::RuleRef { rule_id } => {
                let node_id = node.id;
                let negated = node.negated;
                let rule_id = *rule_id;
                let rules = rules_map(&self.saved_rules);
                let saved = rules.get(&rule_id);
                let color = if saved.map(|r| r.is_builtin).unwrap_or(false) {
                    theme::blue()
                } else {
                    theme::accent()
                };
                let subtitle = match saved {
                    None => "已失效的规则引用（不参与匹配）".to_string(),
                    Some(rule) => match &rule.content {
                        SavedRuleContent::Rule { rule } => describe_rule(rule),
                        SavedRuleContent::Condition { .. } => {
                            if rule.detail.is_empty() {
                                "组合条件".into()
                            } else {
                                truncate_chars(&rule.detail, 44)
                            }
                        }
                    },
                };
                let row = div()
                    .id(eid("rule-ref", node_id))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(46.))
                    .pl(px(8.))
                    .pr(px(6.))
                    .py(px(5.))
                    .rounded(px(10.))
                    .bg(theme::surface().opacity(0.75))
                    .border_1()
                    .border_color(if negated {
                        theme::warning().opacity(0.4)
                    } else {
                        theme::border_soft()
                    })
                    .child(neg_button(node_id, negated, cx))
                    .child(icon_tile("book", color, 28., 14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(9.5))
                                    .text_color(theme::text_muted())
                                    .child("引用规则库")
                                    .when(saved.map(|r| r.is_builtin).unwrap_or(false), |el| {
                                        el.child(icon("lock", 9., theme::text_faint()))
                                    })
                                    .when(saved.is_none(), |el| {
                                        el.child(div().text_color(theme::danger()).child("失效"))
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if saved.is_some() {
                                        theme::text()
                                    } else {
                                        theme::danger()
                                    })
                                    .child(
                                        saved
                                            .map(|r| r.name.clone())
                                            .unwrap_or_else(|| "未知规则".into()),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(theme::text_muted())
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id(eid("change-rule-ref", node_id))
                            .h(px(27.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .hover(|style| style.bg(theme::surface_hi()).text_color(theme::text()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_rule_ref_picker(node_id, window, cx)
                            }))
                            .child("更换"),
                    )
                    .child(delete_node_button(node_id, cx));
                row.into_any_element()
            }
            NodeKind::GroupRef { group_id } => {
                let node_id = node.id;
                let negated = node.negated;
                let group_id = *group_id;
                let group = self.groups.iter().find(|g| g.id == group_id);
                let color = group
                    .map(|g| theme::group_icon_color(&g.icon))
                    .unwrap_or_else(theme::violet);
                let row = div()
                    .id(eid("group-ref", node_id))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(46.))
                    .pl(px(8.))
                    .pr(px(6.))
                    .py(px(5.))
                    .rounded(px(10.))
                    .bg(theme::surface().opacity(0.75))
                    .border_1()
                    .border_color(if negated {
                        theme::warning().opacity(0.4)
                    } else {
                        theme::border_soft()
                    })
                    .child(neg_button(node_id, negated, cx))
                    .child(icon_tile(
                        group.map(|g| g.icon.as_str()).unwrap_or("layers"),
                        color,
                        28.,
                        14.,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .text_color(theme::text_muted())
                                    .child("引用分组 · 成员实时同步"),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if group.is_some() {
                                        theme::text()
                                    } else {
                                        theme::danger()
                                    })
                                    .child(
                                        group
                                            .map(|g| g.name.clone())
                                            .unwrap_or_else(|| "已删除的分组".into()),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(theme::text_muted())
                                    .child(match group {
                                        Some(g) => truncate_chars(
                                            &describe_group(g, &self.saved_rules, &self.groups),
                                            46,
                                        ),
                                        None => "引用失效，不参与匹配".into(),
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id(eid("change-group-ref", node_id))
                            .h(px(27.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .hover(|style| style.bg(theme::surface_hi()).text_color(theme::text()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_group_ref_picker(node_id, window, cx)
                            }))
                            .child("更换"),
                    )
                    .child(delete_node_button(node_id, cx));
                row.into_any_element()
            }
        }
    }

    fn render_rule_leaf(
        &self,
        node_id: Uuid,
        negated: bool,
        rule: &GroupRule,
        editor: &GroupEditorState,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let kind = rule.kind;
        let value_mode = kind.value_mode();

        let value_widget: AnyElement = match value_mode {
            ValueMode::Text | ValueMode::Number => {
                let input = editor.value_inputs.get(&node_id).cloned();
                let inner = div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme::text());
                let inner = if let Some(input) = input {
                    inner.child(input)
                } else {
                    inner.child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_faint())
                            .child("填写匹配值…"),
                    )
                };
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(32.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .child(inner)
                    .into_any_element()
            }
            ValueMode::Choice(choices) => {
                let label = choice_label(choices, &rule.value);
                div()
                    .id(eid("choice-value", node_id))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .flex_1()
                    .min_w(px(0.))
                    .h(px(32.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .hover(|style| style.border_color(theme::accent().opacity(0.5)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_choice_picker(node_id, window, cx)
                    }))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(if rule.value.trim().is_empty() {
                                theme::text_faint()
                            } else {
                                theme::text()
                            })
                            .child(label),
                    )
                    .child(icon("chevron-down", 12., theme::text_muted()))
                    .into_any_element()
            }
            ValueMode::None => div()
                .flex()
                .items_center()
                .flex_1()
                .min_w(px(0.))
                .h(px(32.))
                .px(px(4.))
                .text_size(px(10.5))
                .text_color(theme::text_faint())
                .child("这个条件无需填写匹配值")
                .into_any_element(),
        };

        div()
            .id(eid("rule-leaf", node_id))
            .flex()
            .items_center()
            .gap(px(7.))
            .min_h(px(46.))
            .pl(px(8.))
            .pr(px(6.))
            .py(px(5.))
            .rounded(px(10.))
            .bg(theme::surface().opacity(0.75))
            .border_1()
            .border_color(if negated {
                theme::warning().opacity(0.4)
            } else {
                theme::border_soft()
            })
            .child(neg_button(node_id, negated, cx))
            .child(
                div()
                    .id(eid("kind-button", node_id))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .w(px(174.))
                    .h(px(32.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .flex_shrink_0()
                    .hover(|style| style.border_color(theme::accent().opacity(0.5)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_editor_kind_picker(node_id, window, cx)
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w(px(0.))
                            .child(icon(rule_kind_icon(kind), 13., rule_kind_color(kind)))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.8))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme::text())
                                    .child(kind.title()),
                            ),
                    )
                    .child(icon("chevron-down", 12., theme::text_muted())),
            )
            .child(value_widget)
            .child(delete_node_button(node_id, cx))
    }

    fn render_static_member_picker(
        &self,
        editor: &GroupEditorState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = editor.candidate_search.trim().to_lowercase();
        let member_ids: HashSet<&str> = editor.members.iter().map(|m| m.id.as_str()).collect();
        let filtered: Vec<&AppCandidate> = editor
            .candidates
            .iter()
            .filter(|candidate| {
                filter.is_empty()
                    || candidate.name.to_lowercase().contains(&filter)
                    || candidate.path.to_lowercase().contains(&filter)
            })
            .collect();

        // Members whose executable is not running right now are kept in the
        // group; list them too, otherwise they could never be removed.
        let current_ids: HashSet<&str> = editor.candidates.iter().map(|c| c.id.as_str()).collect();
        let stale_members: Vec<&GroupMember> = editor
            .members
            .iter()
            .filter(|member| !current_ids.contains(member.id.as_str()))
            .filter(|member| {
                filter.is_empty()
                    || member.name.to_lowercase().contains(&filter)
                    || member.path.to_lowercase().contains(&filter)
            })
            .collect();

        let search_wrapper = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(36.))
            .px(px(11.))
            .rounded(px(9.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .child(icon("search", 14., theme::text_muted()))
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
                    .when_some(editor.candidate_input.clone(), |el, input| el.child(input)),
            );

        let mut list = div()
            .id("candidate-list")
            .flex()
            .flex_col()
            .h(px(250.))
            .overflow_y_scroll()
            .rounded(px(11.))
            .bg(theme::input().opacity(0.75))
            .border_1()
            .border_color(theme::border_soft());

        if filtered.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("没有匹配的进程，试试其它关键词。"),
            );
        } else {
            for member in &stale_members {
                let id = member.id.clone();
                let row =
                    div()
                        .id(eid("candidate-stale", &member.id))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .min_h(px(44.))
                        .px(px(10.))
                        .py(px(5.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .bg(theme::warning().opacity(0.04))
                        .border_b_1()
                        .border_color(theme::border_soft().opacity(0.6))
                        .hover(|style| style.bg(theme::surface().opacity(0.7)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_editor_member(id.clone(), cx)
                        }))
                        .child(checkbox(true, theme::accent()))
                        .child(icon_tile("clock", theme::warning(), 27., 14.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::text())
                                        .child(member.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.))
                                        .text_color(theme::text_muted())
                                        .child(if member.path.is_empty() {
                                            "（无路径）".to_string()
                                        } else {
                                            member.path.clone()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme::warning())
                                .child("当前未运行"),
                        );
                list = list.child(row);
            }
            for candidate in filtered.iter().take(160) {
                let checked = member_ids.contains(candidate.id.as_str());
                let color = theme::kind_color(candidate.kind);
                let id = candidate.id.clone();
                let row =
                    div()
                        .id(eid("candidate", &candidate.id))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .min_h(px(44.))
                        .px(px(10.))
                        .py(px(5.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .border_b_1()
                        .border_color(theme::border_soft().opacity(0.6))
                        .hover(|style| style.bg(theme::surface().opacity(0.7)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_editor_member(id.clone(), cx)
                        }))
                        .child(checkbox(checked, theme::accent()))
                        .child(icon_tile(theme::kind_icon(candidate.kind), color, 27., 14.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme::text())
                                        .child(candidate.name.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.))
                                        .text_color(theme::text_muted())
                                        .child(if candidate.path.is_empty() {
                                            "（无路径）".to_string()
                                        } else {
                                            candidate.path.clone()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .items_end()
                                .gap(px(2.))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(color)
                                        .child(candidate.kind.short_label()),
                                )
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(10.))
                                        .text_color(theme::text_muted())
                                        .child(format!("{} 个进程", candidate.count)),
                                ),
                        );
                list = list.child(row);
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_caption("选择固定的进程成员"))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(format!(
                                "已选 {} 项 · 按可执行路径固定",
                                editor.members.len()
                            )),
                    ),
            )
            .child(search_wrapper)
            .child(list)
            .into_any_element()
    }

    // =======================================================================
    // Render: rule library
    // =======================================================================

    fn render_rule_library(
        &self,
        library: &RuleLibraryState,
        vw: f32,
        vh: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = (vh - 60.0).clamp(520.0, 690.0);

        let header = div()
            .flex()
            .items_center()
            .gap(px(11.))
            .px(px(22.))
            .py(px(15.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(icon_tile("book", theme::blue(), 34., 17.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child("规则库"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child("把常用条件保存为命名规则；分组通过引用共享，修改一次，所有引用处同步生效。"),
                    ),
            )
            .child(
                div()
                    .id("close-rule-library")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close_modal(window, cx)))
                    .child(icon("x", 15., theme::text_muted())),
            );

        // --- Built-in column ----------------------------------------------
        let mut builtin_list = div()
            .id("builtin-rules-scroll")
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&library.builtin_scroll)
            .pr(px(4.));
        for rule in builtin_rules() {
            let refs = self.rule_reference_count(rule.id);
            let condition_line = match &rule.content {
                SavedRuleContent::Rule { rule } => Some(describe_rule(rule)),
                SavedRuleContent::Condition { .. } => None,
            };
            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .p(px(11.))
                .rounded(px(10.))
                .bg(theme::surface().opacity(0.55))
                .border_1()
                .border_color(theme::border_soft())
                .flex_shrink_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(icon("lock", 12., theme::blue()))
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme::text())
                                .child(rule.name.clone()),
                        )
                        .when(refs > 0, |el| {
                            el.child(
                                div()
                                    .h(px(20.))
                                    .px(px(7.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(6.))
                                    .bg(theme::accent().opacity(0.1))
                                    .text_size(px(9.5))
                                    .text_color(theme::accent_hi())
                                    .child(format!("被 {refs} 个分组引用")),
                            )
                        }),
                )
                .child(
                    div()
                        .text_size(px(10.5))
                        .line_height(px(16.))
                        .text_color(theme::text_muted())
                        .child(rule.detail.clone()),
                );
            if let Some(line) = condition_line {
                card = card.child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.))
                        .text_color(theme::blue().opacity(0.9))
                        .child(format!("规则：{line}")),
                );
            } else {
                card = card.child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::blue().opacity(0.85))
                        .child(format!(
                            "组合条件：{} 个条件节点",
                            rule_condition_leaf_count(rule)
                        )),
                );
            }
            builtin_list = builtin_list.child(card);
        }
        let builtin_column = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .min_h(px(0.))
            .flex_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(section_caption("内置规则"))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(format!("{} 条 · 只读", builtin_rules().len())),
                    ),
            )
            .child(builtin_list);

        // --- User rules column --------------------------------------------
        let mut user_list = div()
            .id("user-rules-scroll")
            .flex()
            .flex_col()
            .gap(px(7.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&library.user_scroll)
            .pr(px(4.));
        if self.saved_rules.is_empty() {
            user_list = user_list.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .py(px(46.))
                    .px(px(24.))
                    .rounded(px(12.))
                    .border_1()
                    .border_dashed()
                    .border_color(theme::border_strong())
                    .child(icon_tile("book", theme::accent(), 38., 19.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_dim())
                            .child("还没有自定义规则"),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(18.))
                            .text_center()
                            .text_color(theme::text_muted())
                            .child("把常用的判断条件保存下来，例如“名称包含 chrome”；之后可在任意分组的条件树里引用它。"),
                    ),
            );
        }
        for rule in &self.saved_rules {
            let refs = self.rule_reference_count(rule.id);
            let subtitle = match &rule.content {
                SavedRuleContent::Rule { rule } => describe_rule(rule),
                SavedRuleContent::Condition { .. } => "组合条件".into(),
            };
            let rid = rule.id;
            let card =
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(11.))
                    .rounded(px(10.))
                    .bg(theme::surface().opacity(0.75))
                    .border_1()
                    .border_color(theme::border_soft())
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon_tile("book", theme::accent(), 26., 13.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child(rule.name.clone()),
                            )
                            .child(
                                div()
                                    .id(eid("edit-rule", rid))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(theme::raised()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_rule_editor(Some(rid), window, cx)
                                    }))
                                    .child(icon("edit", 13., theme::text_muted())),
                            )
                            .child(
                                div()
                                    .id(eid("delete-rule", rid))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(26.))
                                    .h(px(26.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(theme::danger().opacity(0.14)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_user_rule(rid, cx)
                                    }))
                                    .child(icon("trash", 13., theme::text_muted())),
                            ),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(theme::accent_hi())
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(if refs > 0 {
                                format!("被 {refs} 个分组引用 · 修改后立即同步")
                            } else {
                                "尚未被引用 · 可在分组条件树中选择“引用规则”".to_string()
                            }),
                    );
            user_list = user_list.child(card);
        }
        let new_rule_button = div()
            .id("new-rule")
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(theme::accent())
            .cursor_pointer()
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::bg())
            .hover(|style| style.bg(theme::accent_hi()))
            .on_click(cx.listener(|this, _, window, cx| this.open_rule_editor(None, window, cx)))
            .child(icon("plus", 12., theme::bg()))
            .child("新建规则");
        let user_column = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .min_h(px(0.))
            .flex_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(section_caption("我的规则"))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(format!("{} 条", self.saved_rules.len())),
                    )
                    .child(new_rule_button),
            )
            .child(user_list);

        let body = div()
            .flex()
            .gap(px(18.))
            .flex_1()
            .min_h(px(0.))
            .px(px(22.))
            .py(px(16.))
            .child(builtin_column)
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(theme::border_soft())
                    .flex_shrink_0(),
            )
            .child(user_column);

        let card = div()
            .flex()
            .flex_col()
            .h(px(height))
            .child(header)
            .child(body);
        Self::overlay_shell("rule-library-overlay", card, 920.0, vw)
    }

    // =======================================================================
    // Render: rule editor
    // =======================================================================

    fn render_rule_editor(
        &self,
        editor: &RuleEditorState,
        vw: f32,
        vh: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = editor.rule.kind;
        let mode = kind.value_mode();
        let editing = editor.editing_id.is_some();
        let max_height = (vh - 56.0).max(380.0);

        let header = div()
            .flex()
            .items_center()
            .gap(px(11.))
            .px(px(22.))
            .py(px(15.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(icon_tile(
                rule_kind_icon(kind),
                rule_kind_color(kind),
                34.,
                17.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme::text())
                            .child(if editing {
                                "编辑规则"
                            } else {
                                "新建规则"
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child("保存后可在任意分组的条件树里引用；修改会同步到所有引用处。"),
                    ),
            )
            .child(
                div()
                    .id("close-rule-editor")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel_rule_editor(window, cx)),
                    )
                    .child(icon("x", 15., theme::text_muted())),
            );

        let name_input = div()
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(theme::text())
            .child(editor.name_input.clone());

        let kind_button = div()
            .id("rule-editor-kind")
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(40.))
            .px(px(11.))
            .rounded(px(10.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .cursor_pointer()
            .hover(|style| style.border_color(theme::accent().opacity(0.5)))
            .on_click(
                cx.listener(|this, _, window, cx| this.open_rule_editor_kind_picker(window, cx)),
            )
            .child(icon_tile(
                rule_kind_icon(kind),
                rule_kind_color(kind),
                26.,
                14.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::text())
                            .child(kind.title()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(10.))
                            .text_color(theme::text_muted())
                            .child(format!("{} · {}", kind.group(), kind.description())),
                    ),
            )
            .child(icon("chevron-down", 13., theme::text_muted()));

        // Value editor.
        let value_section: AnyElement = match mode {
            ValueMode::None => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(40.))
                .px(px(11.))
                .rounded(px(10.))
                .bg(theme::surface().opacity(0.6))
                .border_1()
                .border_color(theme::border_soft())
                .child(icon("info", 14., theme::text_muted()))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(theme::text_muted())
                        .child("这个条件类型无需填写匹配值，直接根据 Linux 进程信息判断。"),
                )
                .into_any_element(),
            ValueMode::Text | ValueMode::Number => {
                let input = div()
                    .flex()
                    .items_center()
                    .h(px(40.))
                    .px(px(11.))
                    .rounded(px(10.))
                    .bg(theme::input())
                    .border_1()
                    .border_color(theme::border())
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(theme::text());
                let input = if let Some(value_input) = &editor.value_input {
                    input.child(value_input.clone())
                } else {
                    input.child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme::text_faint())
                            .child(kind.placeholder()),
                    )
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(input)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(format!(
                                "示例：{} · {}",
                                kind.placeholder(),
                                kind.description()
                            )),
                    )
                    .into_any_element()
            }
            ValueMode::Choice(choices) => {
                let mut wrap = div().flex().flex_wrap().gap(px(7.));
                for choice in choices {
                    let active = editor.rule.value.eq_ignore_ascii_case(choice.value);
                    let value = choice.value.to_string();
                    wrap = wrap.child(
                        div()
                            .id(eid("rule-choice", choice.value))
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .h(px(32.))
                            .px(px(11.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(if active {
                                theme::accent().opacity(0.16)
                            } else {
                                theme::input()
                            })
                            .border_1()
                            .border_color(if active {
                                theme::accent().opacity(0.5)
                            } else {
                                theme::border()
                            })
                            .text_size(px(12.))
                            .text_color(if active {
                                theme::accent_hi()
                            } else {
                                theme::text_dim()
                            })
                            .hover(|style| style.border_color(theme::accent().opacity(0.45)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_rule_editor_choice(value.clone(), cx)
                            }))
                            .when(active, |el| {
                                el.child(icon("check", 12., theme::accent_hi()))
                            })
                            .child(choice.label),
                    );
                }
                wrap.into_any_element()
            }
        };

        let preview_names = if editor.preview_names.is_empty() {
            "当前没有进程命中这条规则。".to_string()
        } else {
            format!("例如：{}", editor.preview_names.join("、"))
        };
        let preview_color = if editor.preview_count > 0 {
            theme::accent()
        } else {
            theme::warning()
        };

        let mut body = div()
            .id("rule-editor-scroll")
            .flex()
            .flex_col()
            .gap(px(13.))
            .px(px(22.))
            .py(px(17.))
            .overflow_y_scroll()
            .track_scroll(&editor.scroll)
            .child(field_label("规则名称"))
            .child(name_input)
            .child(field_label("条件类型"))
            .child(kind_button)
            .child(field_label(if kind.requires_value() {
                "匹配值"
            } else {
                "匹配值（无需填写）"
            }))
            .child(value_section)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .p(px(11.))
                    .rounded(px(11.))
                    .bg(preview_color.opacity(0.06))
                    .border_1()
                    .border_color(preview_color.opacity(0.22))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon("sparkles", 14., preview_color))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text())
                                    .child("当前快照预览"),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(12.))
                                    .text_color(preview_color)
                                    .child(format!("命中 {} 个进程", editor.preview_count)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::text_dim())
                            .child(preview_names),
                    ),
            );
        if let Some(notice) = &editor.notice {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon("alert", 13., theme::danger()))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(theme::danger())
                            .child(notice.clone()),
                    ),
            );
        }

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .px(px(22.))
            .py(px(13.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .id("rule-editor-cancel")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(34.))
                    .px(px(16.))
                    .rounded(px(9.))
                    .bg(theme::surface())
                    .border_1()
                    .border_color(theme::border())
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(theme::text_dim())
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.cancel_rule_editor(window, cx)),
                    )
                    .child("取消"),
            )
            .child(
                div()
                    .id("rule-editor-save")
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .h(px(34.))
                    .px(px(18.))
                    .rounded(px(9.))
                    .bg(theme::accent())
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::bg())
                    .hover(|style| style.bg(theme::accent_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.save_rule_editor(window, cx)))
                    .child(icon("check", 14., theme::bg()))
                    .child(if editing {
                        "保存规则"
                    } else {
                        "创建规则"
                    }),
            );

        let card = div()
            .flex()
            .flex_col()
            .max_h(px(max_height))
            .child(header)
            .child(body)
            .child(footer);
        Self::overlay_shell("rule-editor-overlay", card, 560.0, vw)
    }

    // =======================================================================
    // Render: delete confirmation
    // =======================================================================

    fn render_confirm_delete(
        &self,
        _group_id: Uuid,
        name: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(13.))
                    .px(px(22.))
                    .pt(px(22.))
                    .pb(px(12.))
                    .child(icon_tile("trash", theme::danger(), 40., 19.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child("删除这个分组？"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(19.))
                                    .text_color(theme::text_dim())
                                    .child(format!(
                                        "分组「{name}」的条件树或成员列表将被移除。不会结束任何进程，但此操作无法撤销。"
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(22.))
                    .py(px(15.))
                    .child(
                        div()
                            .id("confirm-delete-cancel")
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(34.))
                            .px(px(16.))
                            .rounded(px(9.))
                            .bg(theme::surface())
                            .border_1()
                            .border_color(theme::border())
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .text_color(theme::text_dim())
                            .hover(|style| style.bg(theme::surface_hi()))
                            .on_click(cx.listener(|this, _, window, cx| this.close_modal(window, cx)))
                            .child("取消"),
                    )
                    .child(
                        div()
                            .id("confirm-delete-ok")
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.))
                            .h(px(34.))
                            .px(px(16.))
                            .rounded(px(9.))
                            .bg(theme::danger())
                            .cursor_pointer()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::bg())
                            .hover(|style| style.bg(theme::rose()))
                            .on_click(cx.listener(|this, _, window, cx| this.confirm_delete_group(window, cx)))
                            .child(icon("trash", 13., theme::bg()))
                            .child("删除分组"),
                    ),
            );
        Self::overlay_shell("confirm-delete-overlay", card, 460.0, 1000.0)
    }

    // =======================================================================
    // Render: picker overlay
    // =======================================================================

    pub(super) fn render_picker(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let viewport = window.viewport_size();
        let vw = viewport.width.as_f32();
        let vh = viewport.height.as_f32();
        let height = (vh - 110.0).clamp(340.0, 590.0);
        let filter = picker.search.trim().to_lowercase();
        let filtered: Vec<&PickerOption> = picker
            .options
            .iter()
            .filter(|option| {
                filter.is_empty()
                    || option.title.to_lowercase().contains(&filter)
                    || option.subtitle.to_lowercase().contains(&filter)
                    || option.id.to_lowercase().contains(&filter)
            })
            .collect();

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(18.))
            .py(px(14.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(theme::border_soft())
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text())
                    .child(picker.title.clone()),
            )
            .child(
                div()
                    .id("close-picker")
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(28.))
                    .h(px(28.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.close_picker(window, cx)))
                    .child(icon("x", 14., theme::text_muted())),
            );

        let search = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mx(px(14.))
            .mt(px(12.))
            .mb(px(6.))
            .h(px(36.))
            .px(px(11.))
            .rounded(px(9.))
            .bg(theme::input())
            .border_1()
            .border_color(theme::border())
            .flex_shrink_0()
            .child(icon("search", 14., theme::text_muted()))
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
                    .child(picker.search_input.clone()),
            );

        let mut list = div()
            .id("picker-scroll")
            .flex()
            .flex_col()
            .gap(px(2.))
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .px(px(8.))
            .pb(px(10.))
            .pt(px(4.));
        if filtered.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .py(px(40.))
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child("没有匹配的选项"),
            );
        }
        for option in filtered {
            let selected = picker.selected.as_deref() == Some(option.id.as_str());
            let id = option.id.clone();
            let row = div()
                .id(eid("picker-opt", &option.id))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(8.))
                .min_h(px(46.))
                .rounded(px(9.))
                .cursor_pointer()
                .bg(if selected {
                    theme::accent().opacity(0.13)
                } else {
                    rgba(0x00000000).into()
                })
                .border_1()
                .border_color(if selected {
                    theme::accent().opacity(0.3)
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|style| style.bg(theme::surface().opacity(0.85)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.handle_picker_choice(id.clone(), window, cx)
                }))
                .child(icon_tile(&option.icon, option.color, 28., 14.))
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
                                .text_size(px(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme::text())
                                .child(option.title.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(10.5))
                                .text_color(theme::text_muted())
                                .child(option.subtitle.clone()),
                        ),
                )
                .when_some(option.badge.clone(), |el, badge| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .h(px(20.))
                            .px(px(7.))
                            .flex()
                            .items_center()
                            .rounded(px(6.))
                            .bg(option.color.opacity(0.12))
                            .text_size(px(9.5))
                            .text_color(option.color)
                            .child(badge),
                    )
                })
                .when(selected, |el| {
                    el.child(icon("check", 14., theme::accent_hi()))
                });
            list = list.child(row);
        }

        let card = div()
            .flex()
            .flex_col()
            .h(px(height))
            .child(header)
            .child(search)
            .child(list);
        let overlay = div()
            .id("picker-overlay")
            .occlude()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x03070be0))
            .child(
                card.w(px(560.0f32.min(vw - 32.0)))
                    .rounded(px(16.))
                    .bg(theme::panel())
                    .border_1()
                    .border_color(theme::border_strong())
                    .shadow_2xl()
                    .overflow_hidden(),
            )
            .into_any_element();
        Some(overlay)
    }
}

// ---------------------------------------------------------------------------
// Modal-local visual helpers
// ---------------------------------------------------------------------------

fn rule_kind_icon(kind: RuleKind) -> &'static str {
    match kind {
        RuleKind::NameContains => "search",
        RuleKind::NameExact => "tag",
        RuleKind::NamePattern => "sparkles",
        RuleKind::CmdlineContains => "terminal",
        RuleKind::PathContains | RuleKind::PathPrefix => "folder",
        RuleKind::User | RuleKind::Uid => "info",
        RuleKind::ProcessKind => "layers",
        RuleKind::State => "activity",
        RuleKind::CgroupContains => "cube",
        RuleKind::PathEmpty => "filter",
        RuleKind::HasTty => "terminal",
        RuleKind::Flatpak => "box",
        RuleKind::Container => "box",
        RuleKind::SystemdService => "server",
        RuleKind::CpuAtLeast => "cpu",
        RuleKind::MemAtLeastMb => "memory",
        RuleKind::ThreadsAtLeast => "activity",
    }
}

fn rule_kind_color(kind: RuleKind) -> Hsla {
    match kind {
        RuleKind::NameContains | RuleKind::NameExact | RuleKind::NamePattern => theme::sky(),
        RuleKind::CmdlineContains | RuleKind::HasTty => theme::lime(),
        RuleKind::PathContains | RuleKind::PathPrefix | RuleKind::PathEmpty => theme::amber(),
        RuleKind::User | RuleKind::Uid => theme::text_dim(),
        RuleKind::ProcessKind => theme::accent(),
        RuleKind::State => theme::violet(),
        RuleKind::CgroupContains | RuleKind::Flatpak | RuleKind::Container => theme::violet(),
        RuleKind::SystemdService => theme::blue(),
        RuleKind::CpuAtLeast => theme::cpu(),
        RuleKind::MemAtLeastMb => theme::mem(),
        RuleKind::ThreadsAtLeast => theme::rose(),
    }
}

fn checkbox(checked: bool, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(18.))
        .h(px(18.))
        .rounded(px(6.))
        .bg(if checked {
            color
        } else {
            rgba(0x00000000).into()
        })
        .border_1()
        .border_color(if checked {
            color
        } else {
            theme::border_strong()
        })
        .when(checked, |el| el.child(icon("check", 12., theme::bg())))
}

fn neg_button(node_id: Uuid, negated: bool, cx: &mut Context<TuxLensApp>) -> Stateful<gpui::Div> {
    div()
        .id(eid("neg-leaf", node_id))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(27.))
        .h(px(32.))
        .rounded(px(8.))
        .cursor_pointer()
        .bg(if negated {
            theme::warning().opacity(0.16)
        } else {
            theme::input()
        })
        .border_1()
        .border_color(if negated {
            theme::warning().opacity(0.45)
        } else {
            theme::border()
        })
        .text_size(px(11.5))
        .font_weight(FontWeight::BOLD)
        .text_color(if negated {
            theme::warning()
        } else {
            theme::text_muted()
        })
        .hover(|style| style.text_color(theme::text()))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_editor_negation(node_id, cx)))
        .child("非")
}

fn delete_node_button(node_id: Uuid, cx: &mut Context<TuxLensApp>) -> Stateful<gpui::Div> {
    div()
        .id(eid("delete-leaf", node_id))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(27.))
        .h(px(27.))
        .rounded(px(7.))
        .cursor_pointer()
        .hover(|style| style.bg(theme::danger().opacity(0.14)))
        .on_click(cx.listener(move |this, _, _, cx| this.remove_editor_node(node_id, cx)))
        .child(icon("trash", 13., theme::text_muted()))
}

fn primary_small_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(30.))
        .px(px(11.))
        .rounded(px(8.))
        .bg(theme::accent())
        .cursor_pointer()
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::bg())
        .hover(|style| style.bg(theme::accent_hi()))
        .on_click(listener)
        .child(icon(icon_name, 12., theme::bg()))
        .child(label)
}

fn ghost_small_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    listener: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(5.))
        .h(px(30.))
        .px(px(11.))
        .rounded(px(8.))
        .bg(theme::surface())
        .border_1()
        .border_color(theme::border())
        .cursor_pointer()
        .text_size(px(11.5))
        .text_color(theme::text_dim())
        .hover(|style| style.bg(theme::surface_hi()).text_color(theme::text()))
        .on_click(listener)
        .child(icon(icon_name, 12., theme::text_muted()))
        .child(label)
}

fn field_label(label: &str) -> AnyElement {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_muted())
        .child(label.to_string())
        .into_any_element()
}

fn rule_condition_leaf_count(rule: &SavedRule) -> usize {
    match &rule.content {
        SavedRuleContent::Rule { .. } => 1,
        SavedRuleContent::Condition { condition } => condition.leaf_count(),
    }
}
