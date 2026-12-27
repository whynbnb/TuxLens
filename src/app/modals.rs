//! Modal overlays: group editor (condition tree + static picker), rule library,
//! rule editor, delete confirmation and the generic option picker sheet.

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, Context, FontWeight, Hsla, IntoElement, ScrollHandle, Stateful, Window, div,
    prelude::*, px, rgba,
};
use uuid::Uuid;

use crate::tf;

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
        let trimmed_name = truncate_chars(process.name.trim(), 14);
        let group_name = if i18n::is_zh() {
            format!("{trimmed_name} 分组")
        } else {
            format!("{trimmed_name} group")
        };
        let mut group = ProcessGroup::new_dynamic(group_name);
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
            i18n::tr(
                "给分组起个名字，例如：我的开发工具",
                "Name this group, e.g. My Dev Tools",
            ),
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
                self.show_toast(
                    tf!("已保存分组「{saved_name}」", "Saved group “{saved_name}”"),
                    theme::accent(),
                );
            }
            Err(err) => {
                log::error!("Failed to save groups: {err:#}");
                self.show_toast(
                    tf!("保存失败：{err:#}", "Save failed: {err:#}"),
                    theme::danger(),
                );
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
            Ok(()) => self.show_toast(
                tf!("已删除分组「{name}」", "Deleted group “{name}”"),
                theme::text_dim(),
            ),
            Err(err) => self.show_toast(
                tf!("保存失败：{err:#}", "Save failed: {err:#}"),
                theme::danger(),
            ),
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
            let short_name = truncate_chars(&process.name, 18);
            self.show_toast(
                tf!("已将 {} 加入「{}」", "Added {} to “{}”", short_name, name),
                theme::accent(),
            );
        } else {
            let short_name = truncate_chars(&process.name, 18);
            self.show_toast(
                tf!("{} 已在「{}」中", "{} is already in “{}”", short_name, name),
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
            i18n::tr("规则名称，例如：我的浏览器", "Rule name, e.g. My Browsers"),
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
            return Err(i18n::tr("请填写规则的匹配值", "Enter a match value for this rule").into());
        }
        let value = rule.value.trim();
        match rule.kind {
            RuleKind::Uid | RuleKind::ThreadsAtLeast => {
                value.parse::<u32>().map_err(|_| {
                    i18n::tr("请输入有效的非负整数", "Enter a valid non-negative integer")
                        .to_string()
                })?;
            }
            RuleKind::CpuAtLeast | RuleKind::MemAtLeastMb => {
                let parsed: f64 = value.parse().map_err(|_| {
                    i18n::tr(
                        "请输入有效的数字，例如 5 或 512",
                        "Enter a valid number, e.g. 5 or 512",
                    )
                    .to_string()
                })?;
                if parsed < 0.0 || !parsed.is_finite() {
                    return Err(
                        i18n::tr("数值必须大于等于 0", "The value must be 0 or greater").into(),
                    );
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
                    tf!("已保存规则「{name}」", "Saved rule “{name}”")
                } else {
                    tf!(
                        "已更新规则「{name}」，所有引用已同步",
                        "Updated rule “{name}”; all references synced"
                    )
                },
                theme::accent(),
            ),
            Err(err) => self.show_toast(
                tf!("保存失败：{err:#}", "Save failed: {err:#}"),
                theme::danger(),
            ),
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
                tf!(
                    "该规则正被 {references} 个分组引用，请先移除引用再删除",
                    "This rule is still used by {references} group(s); remove those references first"
                ),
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
            self.show_toast(
                tf!("保存失败：{err:#}", "Save failed: {err:#}"),
                theme::danger(),
            );
        } else {
            self.show_toast(
                tf!("已删除规则「{name}」", "Deleted rule “{name}”"),
                theme::text_dim(),
            );
        }
        self.rebuild_view();
        cx.notify();
    }

    // =======================================================================
    // Language switch
    // =======================================================================

    /// Called from `TuxLensApp::render` after the settings controller changed
    /// the global UI language. Inputs keep their content but get translated
    /// placeholders; an open picker is rebuilt in place so its title, options
    /// and badges switch language without discarding the editor underneath.
    pub(super) fn refresh_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui_language = i18n::language();
        self.toast = None;
        let search_placeholder = i18n::tr(
            "搜索进程或应用，或 cpu>5 mem>500MB",
            "Search processes or apps, or cpu>5 mem>500MB",
        );
        self.search_input.update(cx, |input, cx| {
            input.set_placeholder(search_placeholder, cx)
        });

        match &mut self.modal {
            Modal::GroupEditor(editor) => {
                editor.notice = None;
                editor.name_input.update(cx, |input, cx| {
                    input.set_placeholder(
                        i18n::tr(
                            "给分组起个名字，例如：我的开发工具",
                            "Name this group, e.g. My Dev Tools",
                        ),
                        cx,
                    )
                });
                if let Some(input) = &editor.candidate_input {
                    input.update(cx, |input, cx| {
                        input.set_placeholder(
                            i18n::tr("搜索进程名称或路径…", "Search process name or path…"),
                            cx,
                        )
                    });
                }
                for (node_id, input) in &editor.value_inputs {
                    let placeholder = editor
                        .condition
                        .find(*node_id)
                        .and_then(|node| match &node.kind {
                            NodeKind::Rule { rule } => Some(rule.kind.placeholder()),
                            _ => None,
                        })
                        .filter(|placeholder| !placeholder.is_empty())
                        .unwrap_or(i18n::tr("填写匹配值…", "Enter a match value…"));
                    input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
                }
            }
            Modal::RuleEditor(editor) => {
                editor.notice = None;
                editor.name_input.update(cx, |input, cx| {
                    input.set_placeholder(
                        i18n::tr("规则名称，例如：我的浏览器", "Rule name, e.g. My Browsers"),
                        cx,
                    )
                });
                if let Some(input) = &editor.value_input {
                    let placeholder = editor.rule.kind.placeholder();
                    let placeholder = if placeholder.is_empty() {
                        i18n::tr("填写匹配值…", "Enter a match value…")
                    } else {
                        placeholder
                    };
                    input.update(cx, |input, cx| input.set_placeholder(placeholder, cx));
                }
            }
            Modal::RuleLibrary(_)
            | Modal::ConfirmDeleteGroup { .. }
            | Modal::ConfirmSignal { .. }
            | Modal::ProcessOptions(_)
            | Modal::None => {}
        }

        let Some(action) = self.picker.as_ref().map(|picker| picker.action.clone()) else {
            return;
        };
        let old_search = self
            .picker
            .as_ref()
            .map(|picker| picker.search.clone())
            .unwrap_or_default();
        self.picker = None;
        match action {
            PickerAction::NodeRuleKind(node_id) => {
                self.open_editor_kind_picker(node_id, window, cx)
            }
            PickerAction::NodeRuleRef(node_id) => self.open_rule_ref_picker(node_id, window, cx),
            PickerAction::NodeNewRuleRef(parent_id) => {
                self.open_new_rule_ref_picker(parent_id, window, cx)
            }
            PickerAction::NodeGroupRef(node_id) => self.open_group_ref_picker(node_id, window, cx),
            PickerAction::NodeNewGroupRef(parent_id) => {
                self.open_new_group_ref_picker(parent_id, window, cx)
            }
            PickerAction::NodeChoice(node_id) => self.open_choice_picker(node_id, window, cx),
            PickerAction::RuleEditorKind => self.open_rule_editor_kind_picker(window, cx),
            PickerAction::GroupIcon => self.open_icon_picker(window, cx),
        }
        if let Some(picker) = &mut self.picker {
            if !old_search.is_empty() {
                picker.search = old_search.clone();
                picker.search_input.update(cx, |input, cx| {
                    input.set_content(old_search, window, cx);
                });
            }
        }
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
            i18n::tr("筛选选项…", "Filter options…"),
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
            i18n::tr("选择条件类型", "Choose condition type"),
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
                            i18n::tr("组合条件（只读）", "Composite condition (read-only)").into()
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
                    badge: Some(
                        if is_builtin {
                            i18n::tr("内置", "Built-in")
                        } else {
                            i18n::tr("自定义", "Custom")
                        }
                        .into(),
                    ),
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
            i18n::tr("引用规则库", "Reference a library rule"),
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
            i18n::tr("添加规则库引用", "Add library rule reference"),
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
                let summary =
                    truncate_chars(&describe_group(group, &self.saved_rules, &self.groups), 48);
                let subtitle = if i18n::is_zh() {
                    format!("{summary} · 当前 {count} 个进程")
                } else {
                    format!(
                        "{summary} · currently {count} {}",
                        i18n::plural(count, "process", "processes")
                    )
                };
                PickerOption {
                    id: group.id.to_string(),
                    title: group.name.clone(),
                    subtitle,
                    icon: group.icon.clone(),
                    color: theme::group_icon_color(&group.icon),
                    badge: Some(
                        if group.is_dynamic {
                            i18n::tr("动态", "Dynamic")
                        } else {
                            i18n::tr("静态", "Static")
                        }
                        .into(),
                    ),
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
                i18n::tr(
                    "还没有其它分组可供引用，请先创建另一个分组",
                    "No other groups to reference yet — create another group first",
                ),
                theme::warning(),
            );
            cx.notify();
            return;
        }
        self.open_picker(
            i18n::tr("引用另一个分组", "Reference another group"),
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
                i18n::tr(
                    "还没有其它分组可供引用，请先创建另一个分组",
                    "No other groups to reference yet — create another group first",
                ),
                theme::warning(),
            );
            cx.notify();
            return;
        }
        self.open_picker(
            i18n::tr("添加分组引用", "Add group reference"),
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
                title: choice.label().to_string(),
                subtitle: format!("{} = {}", kind.title(), choice.value),
                icon: "check".into(),
                color: theme::accent(),
                badge: None,
            })
            .collect();
        let title = kind.title();
        self.open_picker(
            tf!("选择{title}", "Choose {title}"),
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
            i18n::tr("选择条件类型", "Choose condition type"),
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
                subtitle: tf!("分组图标 · {icon}", "Group icon · {icon}"),
                icon: icon.to_string(),
                color: theme::group_icon_color(icon),
                badge: None,
            })
            .collect();
        self.open_picker(
            i18n::tr("选择分组图标", "Choose group icon"),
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
            Modal::ConfirmSignal {
                pids,
                target,
                is_app,
                action,
            } => Some(self.render_confirm_signal(pids, target, *is_app, *action, vw, cx)),
            Modal::ProcessOptions(state) => Some(self.render_process_options(state, vw, vh, cx)),
        }
    }

    fn render_confirm_signal(
        &self,
        pids: &[u32],
        target: &str,
        is_app: bool,
        action: SignalAction,
        vw: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = match action {
            SignalAction::Term => theme::warning(),
            SignalAction::Kill => theme::danger(),
            SignalAction::Stop => theme::amber(),
            SignalAction::Cont => theme::accent(),
        };
        let title = action.confirm_title(target, is_app);
        let detail = if pids.len() > 1 {
            tf!(
                "将同时作用于该应用的 {} 个进程",
                "Applies to all {} processes of this app",
                pids.len()
            )
        } else {
            format!("PID {}", pids.first().copied().unwrap_or(0))
        };
        let warning = match action {
            SignalAction::Term | SignalAction::Kill => {
                i18n::tr("未保存的工作可能丢失。", "Unsaved work might be lost.")
            }
            SignalAction::Stop => i18n::tr(
                "进程会暂停运行，直到选择“继续”。",
                "The process will be suspended until you choose Continue.",
            ),
            SignalAction::Cont => i18n::tr("进程将恢复运行。", "The process will resume running."),
        };
        let mut pid_preview = String::new();
        if pids.len() > 1 {
            let shown: Vec<String> = pids.iter().take(10).map(|pid| pid.to_string()).collect();
            pid_preview = if pids.len() > 10 {
                format!("{} …", shown.join(", "))
            } else {
                shown.join(", ")
            };
        }
        let card = div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(22.))
                    .py(px(16.))
                    .border_b_1()
                    .border_color(theme::border_soft())
                    .child(icon_tile(action.icon(), color, 34., 17.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::text_muted())
                                    .child(detail),
                            ),
                    )
                    .child(
                        div()
                            .id("close-confirm-signal")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(30.))
                            .h(px(30.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme::surface_hi()))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                            )
                            .child(icon("x", 15., theme::text_muted())),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(22.))
                    .py(px(16.))
                    .child(
                        div()
                            .p(px(12.))
                            .rounded(px(10.))
                            .bg(color.opacity(0.08))
                            .border_1()
                            .border_color(color.opacity(0.22))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(theme::text_dim())
                            .child(warning),
                    )
                    .when(!pid_preview.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(px(10.5))
                                .font_family(theme::FONT_MONO)
                                .text_color(theme::text_muted())
                                .child(format!("PID: {pid_preview}")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(22.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme::border_soft())
                    .child(ghost_small_button(
                        "cancel-confirm-signal",
                        "x",
                        i18n::tr("取消", "Cancel"),
                        cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                    ))
                    .child(
                        div()
                            .id("apply-confirm-signal")
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .h(px(30.))
                            .px(px(12.))
                            .rounded(px(8.))
                            .bg(color)
                            .cursor_pointer()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::on_accent())
                            .hover(|style| style.opacity(0.88))
                            .on_click(cx.listener(|this, _, _, cx| this.execute_signal(cx)))
                            .child(icon(action.icon(), 12., theme::on_accent()))
                            .child(action.label()),
                    ),
            );
        Self::overlay_shell("confirm-signal", card, 440., vw)
    }

    fn render_process_options(
        &self,
        state: &ProcessOptionsState,
        vw: f32,
        vh: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = vh;
        let accent = theme::accent();
        let current_nice = state.nice;
        let presets = [
            (-10, i18n::tr("极高", "Very high")),
            (-5, i18n::tr("高", "High")),
            (0, i18n::tr("正常", "Normal")),
            (5, i18n::tr("低", "Low")),
            (10, i18n::tr("极低", "Very low")),
        ];
        let mut nice_row = div().flex().items_center().gap(px(6.)).flex_wrap();
        nice_row = nice_row.child(
            div()
                .id("opt-nice-dec")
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
                .hover(|style| style.bg(theme::surface_hi()))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set_options_nice(current_nice - 1, cx)),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .text_color(theme::text_dim())
                        .child("−"),
                ),
        );
        for (value, label) in presets {
            let active = state.nice == value;
            nice_row = nice_row.child(
                div()
                    .id(("opt-nice-preset", (value + 20) as usize))
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .bg(if active {
                        accent.opacity(0.16)
                    } else {
                        theme::surface()
                    })
                    .border_1()
                    .border_color(if active {
                        accent.opacity(0.45)
                    } else {
                        theme::border()
                    })
                    .text_size(px(11.))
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
                    .hover(|style| style.bg(theme::surface_hi()))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_options_nice(value, cx)))
                    .child(label),
            );
        }
        nice_row = nice_row.child(
            div()
                .id("opt-nice-inc")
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
                .hover(|style| style.bg(theme::surface_hi()))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set_options_nice(current_nice + 1, cx)),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .text_color(theme::text_dim())
                        .child("+"),
                ),
        );

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .px(px(22.))
            .py(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text_muted())
                                    .child(i18n::tr("Nice 值（优先级）", "Niceness")),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(12.))
                                    .text_color(theme::accent_hi())
                                    .child(format!("nice {}", state.nice)),
                            ),
                    )
                    .child(nice_row)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(16.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "数值越低优先级越高（-20 最高，19 最低）。降低 Nice 值通常需要更高权限。",
                                "Lower values mean higher priority (-20 highest, 19 lowest). Lowering niceness usually requires elevated privileges.",
                            )),
                    ),
            );

        if state.affinity_supported {
            let selected_count = state.affinity.iter().filter(|v| **v).count();
            let mut core_grid = div().flex().flex_wrap().gap(px(6.));
            for (index, enabled) in state.affinity.iter().enumerate() {
                let enabled = *enabled;
                core_grid = core_grid.child(
                    div()
                        .id(("opt-core", index))
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(34.))
                        .h(px(28.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .bg(if enabled {
                            accent.opacity(0.16)
                        } else {
                            theme::surface()
                        })
                        .border_1()
                        .border_color(if enabled {
                            accent.opacity(0.42)
                        } else {
                            theme::border()
                        })
                        .font_family(theme::FONT_MONO)
                        .text_size(px(11.))
                        .text_color(if enabled {
                            theme::accent_hi()
                        } else {
                            theme::text_muted()
                        })
                        .hover(|style| style.bg(theme::surface_hi()))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.toggle_options_core(index, cx)),
                        )
                        .child(index.to_string()),
                );
            }
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::text_muted())
                                    .child(tf!(
                                        "CPU 亲和性 · 已选 {} / {}",
                                        "CPU affinity · {} of {} selected",
                                        selected_count,
                                        state.affinity.len()
                                    )),
                            )
                            .child(
                                div()
                                    .id("opt-affinity-all")
                                    .flex()
                                    .items_center()
                                    .h(px(25.))
                                    .px(px(8.))
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .text_size(px(10.5))
                                    .text_color(theme::accent_hi())
                                    .hover(|style| style.bg(accent.opacity(0.12)))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.options_affinity_all(cx)),
                                    )
                                    .child(i18n::tr("全部", "Toggle all")),
                            ),
                    )
                    .child(core_grid)
                    .child(
                        div()
                            .text_size(px(10.5))
                            .line_height(px(16.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "选择该进程允许运行的逻辑 CPU 核心。",
                                "Choose which logical CPUs this process is allowed to run on.",
                            )),
                    ),
            );
        } else {
            body = body.child(
                div()
                    .text_size(px(11.5))
                    .line_height(px(18.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "无法读取该进程的 CPU 亲和性，因此无法修改核心绑定。",
                        "The CPU affinity of this process could not be read, so core binding cannot be changed.",
                    )),
            );
        }

        if let Some(notice) = &state.notice {
            body = body.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(7.))
                    .p(px(10.))
                    .rounded(px(9.))
                    .bg(theme::danger().opacity(0.1))
                    .border_1()
                    .border_color(theme::danger().opacity(0.3))
                    .child(icon("alert", 14., theme::danger()))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.5))
                            .line_height(px(17.))
                            .text_color(theme::danger())
                            .child(notice.clone()),
                    ),
            );
        }

        let card = div()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(22.))
                    .py(px(16.))
                    .border_b_1()
                    .border_color(theme::border_soft())
                    .child(icon_tile("sliders", accent, 34., 17.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(i18n::tr("进程选项", "Process Options")),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::text_muted())
                                    .child(format!("{} · PID {}", state.name, state.pid)),
                            ),
                    )
                    .child(
                        div()
                            .id("close-process-options")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(30.))
                            .h(px(30.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme::surface_hi()))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                            )
                            .child(icon("x", 15., theme::text_muted())),
                    ),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .px(px(22.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(theme::border_soft())
                    .child(ghost_small_button(
                        "cancel-process-options",
                        "x",
                        i18n::tr("取消", "Cancel"),
                        cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                    ))
                    .child(primary_small_button(
                        "apply-process-options",
                        "check",
                        i18n::tr("应用", "Apply"),
                        cx.listener(|this, _, _, cx| this.apply_process_options(cx)),
                    )),
            );
        Self::overlay_shell("process-options", card, 620., vw)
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
            .bg(theme::overlay())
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
                                i18n::tr("新建分组", "New Group")
                            } else {
                                i18n::tr("编辑分组", "Edit Group")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "组合条件、嵌套条件组、规则库引用与分组引用都会实时求值",
                                "Combined rules, nested groups, rule references and group references evaluate live",
                            )),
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
                            .child(hit_count(editor.preview_count)),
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
            .child(type_tab(
                true,
                i18n::tr("动态规则", "Dynamic rules"),
                "sparkles",
            ))
            .child(type_tab(
                false,
                i18n::tr("静态成员", "Static members"),
                "cube",
            ));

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
                i18n::tr(
                    "当前条件不会匹配任何进程。添加条件、填写匹配值，或改为更宽松的组合方式。",
                    "The current conditions match no processes. Add a rule, fill in a value, or combine them more loosely.",
                )
                .to_string()
            } else {
                i18n::tr(
                    "尚未选择任何成员。在上方列表中勾选进程，成员会按可执行路径固定下来。",
                    "No members selected yet. Tick processes in the list above; members are pinned by executable path.",
                )
                .to_string()
            }
        } else {
            tf!(
                "例如：{}",
                "e.g. {}",
                editor.preview_names.join(i18n::tr("、", ", "))
            )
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
                            .child(i18n::tr("包含子进程", "Include child processes")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(10.5))
                    .line_height(px(16.))
                    .text_color(theme::text_muted())
                    .child(i18n::tr(
                        "匹配到的进程，其所有后代（子进程、孙进程…）也计入本组；显式“非”条件可硬排除。",
                        "Every descendant of a matched process (children, grandchildren…) is included; explicit “NOT” conditions can still exclude processes.",
                    )),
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
                            .child(i18n::tr("实时预览", "Live Preview")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_family(theme::FONT_MONO)
                            .text_color(preview_color)
                            .child(hit_count(editor.preview_count)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(if editor.is_dynamic {
                                i18n::tr(
                                    "条件或进程变化时自动重算",
                                    "Recalculated as conditions or processes change",
                                )
                            } else {
                                i18n::tr(
                                    "按成员的可执行路径匹配",
                                    "Matched by each member's executable path",
                                )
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
                            i18n::tr(
                                "动态分组 · 条件树支持任意嵌套与取反",
                                "Dynamic group · arbitrarily nested and negated condition tree",
                            )
                        } else {
                            i18n::tr(
                                "静态分组 · 成员按可执行路径固定",
                                "Static group · members pinned by executable path",
                            )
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
                                .child(i18n::tr("取消", "Cancel")),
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
                                .text_color(theme::on_accent())
                                .hover(|style| style.bg(theme::accent_hi()))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_group_editor(window, cx)
                                }))
                                .child(icon("check", 14., theme::on_accent()))
                                .child(if is_new {
                                    i18n::tr("创建分组", "Create Group")
                                } else {
                                    i18n::tr("保存修改", "Save Changes")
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
                            .child(tab(
                                Combinator::Any,
                                i18n::tr("满足任一", "Match any"),
                                "OR",
                            ))
                            .child(tab(
                                Combinator::All,
                                i18n::tr("满足全部", "Match all"),
                                "AND",
                            )),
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
                            .child(i18n::tr("非", "NOT"))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(if negated {
                                        theme::warning().opacity(0.8)
                                    } else {
                                        theme::text_faint()
                                    })
                                    .child(i18n::tr("取反", "negate")),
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

                header =
                    header
                        .child(
                            text_button(
                                eid("add-rule", node_id),
                                "plus",
                                i18n::tr("条件", "Rule"),
                                theme::text_dim(),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| this.add_editor_condition(node_id, cx),
                            )),
                        )
                        .when(depth < 4, |el| {
                            el.child(
                                text_button(
                                    eid("add-group", node_id),
                                    "layers",
                                    i18n::tr("条件组", "Group"),
                                    theme::text_dim(),
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| this.add_editor_group(node_id, cx),
                                )),
                            )
                        })
                        .when(!is_root, |el| {
                            el.child(
                                text_button(
                                    eid("group-ref", node_id),
                                    "book",
                                    i18n::tr("引用分组", "Group ref"),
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
                            i18n::tr("引用规则", "Rule ref"),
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
                                    .child(i18n::tr(
                                        "这个条件组还是空的",
                                        "This condition group is empty",
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(primary_small_button(
                                        "add-empty-rule",
                                        "plus",
                                        i18n::tr("添加条件", "Add Rule"),
                                        cx.listener(move |this, _, _, cx| {
                                            this.add_editor_condition(node_id, cx)
                                        }),
                                    ))
                                    .child(ghost_small_button(
                                        "add-empty-ref",
                                        "book",
                                        i18n::tr("引用规则库", "Reference Rule"),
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
                                i18n::tr(
                                    "取反的“满足全部”组：不满足内部条件的进程会被硬排除，优先于包含子进程。",
                                    "Negated “Match all” group: processes failing its conditions are hard-excluded, taking precedence over include-children.",
                                )
                            } else {
                                i18n::tr(
                                    "取反组：不满足内部条件的进程才会计入；作为“全部”的子条件时会硬排除。",
                                    "Negated group: only processes failing its conditions are included; as a child of “Match all” they become hard exclusions.",
                                )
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
                    None => i18n::tr(
                        "已失效的规则引用（不参与匹配）",
                        "Dangling rule reference (ignored)",
                    )
                    .to_string(),
                    Some(rule) => match &rule.content {
                        SavedRuleContent::Rule { rule } => describe_rule(rule),
                        SavedRuleContent::Condition { .. } => {
                            if rule.detail.is_empty() {
                                i18n::tr("组合条件", "Composite condition").into()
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
                                    .child(i18n::tr("引用规则库", "Library rule"))
                                    .when(saved.map(|r| r.is_builtin).unwrap_or(false), |el| {
                                        el.child(icon("lock", 9., theme::text_faint()))
                                    })
                                    .when(saved.is_none(), |el| {
                                        el.child(
                                            div()
                                                .text_color(theme::danger())
                                                .child(i18n::tr("失效", "Dangling")),
                                        )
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
                                    .child(saved.map(|r| r.name.clone()).unwrap_or_else(|| {
                                        i18n::tr("未知规则", "Unknown rule").into()
                                    })),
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
                            .child(i18n::tr("更换", "Change")),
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
                                    .child(i18n::tr(
                                        "引用分组 · 成员实时同步",
                                        "Group reference · members stay in sync",
                                    )),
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
                                    .child(group.map(|g| g.name.clone()).unwrap_or_else(|| {
                                        i18n::tr("已删除的分组", "Deleted group").into()
                                    })),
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
                                        None => i18n::tr(
                                            "引用失效，不参与匹配",
                                            "Dangling reference; ignored",
                                        )
                                        .into(),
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
                            .child(i18n::tr("更换", "Change")),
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
                            .child(i18n::tr("填写匹配值…", "Enter a match value…")),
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
                .child(i18n::tr(
                    "这个条件无需填写匹配值",
                    "No value needed for this condition",
                ))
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
                    .w(px(kind_button_width()))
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
                    .child(i18n::tr(
                        "没有匹配的进程，试试其它关键词。",
                        "No matching processes — try another keyword.",
                    )),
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
                                            i18n::tr("（无路径）", "(no path)").to_string()
                                        } else {
                                            member.path.clone()
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme::warning())
                                .child(i18n::tr("当前未运行", "Not running")),
                        );
                list = list.child(row);
            }
            for candidate in filtered.iter().take(160) {
                let checked = member_ids.contains(candidate.id.as_str());
                let color = theme::kind_color(candidate.kind);
                let id = candidate.id.clone();
                let row = div()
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
                    .on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_editor_member(id.clone(), cx)
                        }),
                    )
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
                                        i18n::tr("（无路径）", "(no path)").to_string()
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
                                    .child(if i18n::is_zh() {
                                        format!("{} 个进程", candidate.count)
                                    } else {
                                        format!(
                                            "{} {}",
                                            candidate.count,
                                            i18n::plural(candidate.count, "process", "processes")
                                        )
                                    }),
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
                    .child(section_caption(i18n::tr(
                        "选择固定的进程成员",
                        "Choose processes to pin",
                    )))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_muted())
                            .child(tf!(
                                "已选 {} 项 · 按可执行路径固定",
                                "{} selected · pinned by executable path",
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
                            .child(i18n::tr("规则库", "Rule Library")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "把常用条件保存为命名规则；分组通过引用共享，修改一次，所有引用处同步生效。",
                                "Save frequently used conditions as named rules; groups share them by reference, so a single edit updates every reference.",
                            )),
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
        let builtin_rules = builtin_rules();
        for rule in &builtin_rules {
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
                                    .child(group_ref_badge(refs)),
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
                        .child(tf!("规则：{line}", "Rule: {line}")),
                );
            } else {
                card = card.child(
                    div()
                        .text_size(px(10.))
                        .text_color(theme::blue().opacity(0.85))
                        .child(node_count_label(rule_condition_leaf_count(rule))),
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
                    .child(section_caption(i18n::tr("内置规则", "Built-in Rules")))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(tf!("{} 条 · 只读", "{} · read-only", builtin_rules.len())),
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
                            .child(i18n::tr("还没有自定义规则", "No custom rules yet")),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(px(18.))
                            .text_center()
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "把常用的判断条件保存下来，例如“名称包含 chrome”；之后可在任意分组的条件树里引用它。",
                                "Save a condition you use often, such as “Name contains chrome”, then reference it from any group's condition tree.",
                            )),
                    ),
            );
        }
        for rule in &self.saved_rules {
            let refs = self.rule_reference_count(rule.id);
            let subtitle = match &rule.content {
                SavedRuleContent::Rule { rule } => describe_rule(rule),
                SavedRuleContent::Condition { .. } => {
                    i18n::tr("组合条件", "Composite condition").into()
                }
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
                                tf!(
                                    "{} · 修改后立即同步",
                                    "{} · edits sync instantly",
                                    group_ref_badge(refs)
                                )
                            } else {
                                i18n::tr(
                                "尚未被引用 · 可在分组条件树中选择“引用规则”",
                                "Not referenced yet · pick “Rule ref” in a group condition tree",
                            )
                            .to_string()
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
            .text_color(theme::on_accent())
            .hover(|style| style.bg(theme::accent_hi()))
            .on_click(cx.listener(|this, _, window, cx| this.open_rule_editor(None, window, cx)))
            .child(icon("plus", 12., theme::on_accent()))
            .child(i18n::tr("新建规则", "New Rule"));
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
                    .child(section_caption(i18n::tr("我的规则", "My Rules")))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .text_color(theme::text_faint())
                            .child(rule_count_label(self.saved_rules.len())),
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
                                i18n::tr("编辑规则", "Edit Rule")
                            } else {
                                i18n::tr("新建规则", "New Rule")
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme::text_muted())
                            .child(i18n::tr(
                                "保存后可在任意分组的条件树里引用；修改会同步到所有引用处。",
                                "Once saved, reference it in any group's condition tree; edits sync to every reference.",
                            )),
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
                        .child(i18n::tr(
                            "这个条件类型无需填写匹配值，直接根据 Linux 进程信息判断。",
                            "This condition type needs no value; it is evaluated directly from Linux process data.",
                        )),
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
                            .child(tf!(
                                "示例：{} · {}",
                                "e.g. {} · {}",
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
                            .child(choice.label()),
                    );
                }
                wrap.into_any_element()
            }
        };

        let preview_names = if editor.preview_names.is_empty() {
            i18n::tr(
                "当前没有进程命中这条规则。",
                "No processes match this rule right now.",
            )
            .to_string()
        } else {
            tf!(
                "例如：{}",
                "e.g. {}",
                editor.preview_names.join(i18n::tr("、", ", "))
            )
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
            .child(field_label(i18n::tr("规则名称", "Rule Name")))
            .child(name_input)
            .child(field_label(i18n::tr("条件类型", "Condition Type")))
            .child(kind_button)
            .child(field_label(if kind.requires_value() {
                i18n::tr("匹配值", "Match Value")
            } else {
                i18n::tr("匹配值（无需填写）", "Match Value (not needed)")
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
                                    .child(i18n::tr("当前快照预览", "Current Snapshot Preview")),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_size(px(12.))
                                    .text_color(preview_color)
                                    .child(hit_count(editor.preview_count)),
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
                    .child(i18n::tr("取消", "Cancel")),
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
                    .text_color(theme::on_accent())
                    .hover(|style| style.bg(theme::accent_hi()))
                    .on_click(cx.listener(|this, _, window, cx| this.save_rule_editor(window, cx)))
                    .child(icon("check", 14., theme::on_accent()))
                    .child(if editing {
                        i18n::tr("保存规则", "Save Rule")
                    } else {
                        i18n::tr("创建规则", "Create Rule")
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
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme::text())
                                    .child(i18n::tr("删除这个分组？", "Delete this group?")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w(px(0.))
                                    .text_size(px(12.))
                                    .line_height(px(19.))
                                    .text_color(theme::text_dim())
                                    .child(tf!(
                                        "分组「{name}」的条件树或成员列表将被移除。不会结束任何进程，但此操作无法撤销。",
                                        "The condition tree or member list of “{name}” will be removed. No processes are touched, but this cannot be undone."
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
                            .child(i18n::tr("取消", "Cancel")),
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
                            .text_color(theme::on_accent())
                            .hover(|style| style.bg(theme::rose()))
                            .on_click(cx.listener(|this, _, window, cx| this.confirm_delete_group(window, cx)))
                            .child(icon("trash", 13., theme::on_accent()))
                            .child(i18n::tr("删除分组", "Delete Group")),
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
                    .child(i18n::tr("没有匹配的选项", "No matching options")),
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
            .bg(theme::overlay_strong())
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
        .when(checked, |el| {
            el.child(icon("check", 12., theme::on_accent()))
        })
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
        .child(i18n::tr("非", "NOT"))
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
        .text_color(theme::on_accent())
        .hover(|style| style.bg(theme::accent_hi()))
        .on_click(listener)
        .child(icon(icon_name, 12., theme::on_accent()))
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

fn hit_count(count: usize) -> String {
    if i18n::is_zh() {
        format!("命中 {count} 个进程")
    } else {
        format!(
            "{count} {} matched",
            i18n::plural(count, "process", "processes")
        )
    }
}

fn group_ref_badge(count: usize) -> String {
    if i18n::is_zh() {
        format!("被 {count} 个分组引用")
    } else {
        format!("Used by {count} {}", i18n::plural(count, "group", "groups"))
    }
}

fn node_count_label(count: usize) -> String {
    if i18n::is_zh() {
        format!("组合条件：{count} 个条件节点")
    } else {
        format!(
            "Composite condition · {count} {}",
            i18n::plural(count, "node", "nodes")
        )
    }
}

fn kind_button_width() -> f32 {
    if i18n::is_zh() { 174. } else { 220. }
}

fn rule_count_label(count: usize) -> String {
    if i18n::is_zh() {
        format!("{count} 条")
    } else {
        format!("{count} {}", i18n::plural(count, "rule", "rules"))
    }
}

fn rule_condition_leaf_count(rule: &SavedRule) -> usize {
    match &rule.content {
        SavedRuleContent::Rule { .. } => 1,
        SavedRuleContent::Condition { condition } => condition.leaf_count(),
    }
}
