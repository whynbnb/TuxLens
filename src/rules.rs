//! Shared custom-rule store: the settings window edits user rules here and
//! the main window observes the entity so references, memberships and previews
//! update live. Built-in rules stay compiled into `model.rs`.

use std::collections::HashSet;

use gpui::Context;
use uuid::Uuid;

use crate::i18n;
use crate::model::{GroupRule, ProcessGroup, RuleKind, SavedRule, SavedRuleContent, describe_rule};
use crate::store;
use crate::tf;

pub struct RulesController {
    /// Mirror of the main window's groups, used for persistence and reference
    /// counts when the settings window edits rules independently.
    groups: Vec<ProcessGroup>,
    saved_rules: Vec<SavedRule>,
}

impl RulesController {
    pub fn new(groups: Vec<ProcessGroup>, saved_rules: Vec<SavedRule>) -> Self {
        Self {
            groups,
            saved_rules,
        }
    }

    pub fn saved_rules(&self) -> &[SavedRule] {
        &self.saved_rules
    }

    pub fn set_groups(&mut self, groups: Vec<ProcessGroup>, cx: &mut Context<Self>) {
        if self.groups.len() == groups.len()
            && self
                .groups
                .iter()
                .zip(groups.iter())
                .all(|(a, b)| a.id == b.id && a.condition == b.condition && a.members == b.members)
        {
            return;
        }
        self.groups = groups;
        cx.notify();
    }

    pub fn reference_count(&self, rule_id: Uuid) -> usize {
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

    /// Insert an in-memory rule without saving. Used by the debug screenshot
    /// hooks so representative user rules can be shown without touching disk.
    pub fn add_transient_rule(&mut self, rule: SavedRule, cx: &mut Context<Self>) {
        self.saved_rules.push(rule);
        cx.notify();
    }

    pub fn save_rule(
        &mut self,
        editing_id: Option<Uuid>,
        name: String,
        rule: GroupRule,
        cx: &mut Context<Self>,
    ) -> Result<(String, bool), String> {
        validate_rule(&rule)?;
        let mut rule = rule;
        rule.value = rule.value.trim().to_string();
        let name = if name.trim().is_empty() {
            truncate_chars(&describe_rule(&rule), 24)
        } else {
            name.trim().to_string()
        };
        let is_new = editing_id.is_none();
        let previous = self.saved_rules.clone();
        if let Some(id) = editing_id {
            if let Some(existing) = self.saved_rules.iter_mut().find(|r| r.id == id) {
                existing.name = name.clone();
                existing.content = SavedRuleContent::Rule { rule };
                existing.is_builtin = false;
            } else {
                return Err(i18n::tr("这条规则已不存在", "This rule no longer exists").to_string());
            }
        } else {
            let mut saved = SavedRule::user_rule(name.clone(), rule);
            saved.is_builtin = false;
            self.saved_rules.push(saved);
        }
        if let Err(err) = store::save_state(&self.groups, &self.saved_rules) {
            self.saved_rules = previous;
            return Err(format!("{err:#}"));
        }
        cx.notify();
        Ok((name, is_new))
    }

    pub fn delete_rule(&mut self, rule_id: Uuid, cx: &mut Context<Self>) -> Result<String, String> {
        let references = self.reference_count(rule_id);
        if references > 0 {
            return Err(tf!(
                "该规则正被 {references} 个分组引用，请先移除引用再删除",
                "This rule is still used by {references} group(s); remove those references first"
            ));
        }
        let name = self
            .saved_rules
            .iter()
            .find(|r| r.id == rule_id)
            .map(|r| r.name.clone())
            .unwrap_or_default();
        let previous = self.saved_rules.clone();
        self.saved_rules.retain(|r| r.id != rule_id);
        if let Err(err) = store::save_state(&self.groups, &self.saved_rules) {
            self.saved_rules = previous;
            return Err(format!("{err:#}"));
        }
        cx.notify();
        Ok(name)
    }
}

pub fn validate_rule(rule: &GroupRule) -> Result<(), String> {
    if rule.is_vacuous() {
        return Err(i18n::tr("请填写规则的匹配值", "Enter a match value for this rule").into());
    }
    let value = rule.value.trim();
    match rule.kind {
        RuleKind::Uid | RuleKind::ThreadsAtLeast => {
            value.parse::<u32>().map_err(|_| {
                i18n::tr("请输入有效的非负整数", "Enter a valid non-negative integer").to_string()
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

fn truncate_chars(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_rule_values() {
        assert!(validate_rule(&GroupRule::new(RuleKind::NameContains, "chrome")).is_ok());
        assert!(validate_rule(&GroupRule::new(RuleKind::NameContains, "  ")).is_err());
        assert!(validate_rule(&GroupRule::new(RuleKind::Uid, "1000")).is_ok());
        assert!(validate_rule(&GroupRule::new(RuleKind::Uid, "-1")).is_err());
        assert!(validate_rule(&GroupRule::new(RuleKind::CpuAtLeast, "2.5")).is_ok());
        assert!(validate_rule(&GroupRule::new(RuleKind::CpuAtLeast, "NaN")).is_err());
        assert!(validate_rule(&GroupRule::new(RuleKind::HasTty, "")).is_ok());
    }
}
