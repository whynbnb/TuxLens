//! JSON persistence for custom groups and user rules.
//!
//! Location: `$XDG_CONFIG_HOME/tuxlens/groups.json` (or
//! `~/.config/tuxlens/groups.json`).  Built-in rules are compiled into the
//! binary and never persisted, so they can be improved without migrations.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::i18n;
use crate::model::{ProcessGroup, SavedRule, starter_groups};
use crate::tf;

const STATE_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub groups: Vec<ProcessGroup>,
    #[serde(default)]
    pub saved_rules: Vec<SavedRule>,
}

fn default_version() -> u32 {
    STATE_VERSION
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: STATE_VERSION,
            groups: Vec::new(),
            saved_rules: Vec::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("tuxlens");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("tuxlens");
    }
    PathBuf::from(".tuxlens")
}

pub fn state_path() -> PathBuf {
    config_dir().join("groups.json")
}

/// Load state.  Returns `(groups, rules)` and seeds starter groups only when
/// the state file does not exist yet (first launch).  A corrupt file is left
/// untouched on disk and reported via the log instead of being overwritten.
pub fn load_state() -> (Vec<ProcessGroup>, Vec<SavedRule>) {
    let path = state_path();
    if !path.exists() {
        return (starter_groups(), Vec::new());
    }
    match fs::read_to_string(&path)
        .with_context(|| tf!("读取 {}", "Reading {}", path.display()))
        .and_then(|text| {
            serde_json::from_str::<PersistedState>(&text)
                .with_context(|| tf!("解析 {}", "Parsing {}", path.display()))
        }) {
        Ok(state) => {
            let state = sanitize_state(state);
            (state.groups, state.saved_rules)
        }
        Err(err) => {
            log::error!("Failed to load group configuration, starting empty: {err:#}");
            (Vec::new(), Vec::new())
        }
    }
}

/// Normalise loaded state: drop duplicate IDs and user rules that try to
/// shadow a built-in rule ID. Built-ins are compiled in and always win.
fn sanitize_state(mut state: PersistedState) -> PersistedState {
    let builtin_ids: std::collections::HashSet<uuid::Uuid> = crate::model::builtin_rules()
        .iter()
        .map(|rule| rule.id)
        .collect();
    let mut seen_rules = std::collections::HashSet::new();
    for rule in &mut state.saved_rules {
        rule.is_builtin = false;
    }
    state
        .saved_rules
        .retain(|rule| !builtin_ids.contains(&rule.id) && seen_rules.insert(rule.id));
    let mut seen_groups = std::collections::HashSet::new();
    state.groups.retain_mut(|group| {
        group.normalize();
        seen_groups.insert(group.id)
    });
    state
}

pub fn save_state(groups: &[ProcessGroup], saved_rules: &[SavedRule]) -> Result<()> {
    let dir = config_dir();
    fs::create_dir_all(&dir).with_context(|| {
        tf!(
            "创建配置目录 {}",
            "Creating config directory {}",
            dir.display()
        )
    })?;
    let state = PersistedState {
        version: STATE_VERSION,
        groups: groups.to_vec(),
        saved_rules: saved_rules
            .iter()
            .cloned()
            .map(|mut rule| {
                rule.is_builtin = false;
                rule
            })
            .collect(),
    };
    let json = serde_json::to_string_pretty(&state).context(i18n::tr(
        "序列化分组配置",
        "Serializing group configuration",
    ))?;
    let path = state_path();
    let tmp = dir.join("groups.json.tmp");
    fs::write(&tmp, json).with_context(|| tf!("写入 {}", "Writing {}", tmp.display()))?;
    fs::rename(&tmp, &path).with_context(|| tf!("替换 {}", "Replacing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_roundtrip() {
        let groups = starter_groups();
        let rules = vec![SavedRule::user_rule(
            "测试规则",
            crate::model::GroupRule::new(crate::model::RuleKind::NameContains, "foo"),
        )];
        let state = PersistedState {
            version: STATE_VERSION,
            groups: groups.clone(),
            saved_rules: rules.clone(),
        };
        let json = serde_json::to_string_pretty(&state).unwrap();
        let back: PersistedState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.groups, groups);
        assert_eq!(back.saved_rules, rules);
    }

    #[test]
    fn corrupt_state_is_rejected() {
        assert!(serde_json::from_str::<PersistedState>("{ not json").is_err());
    }

    #[test]
    fn sanitize_drops_shadowing_and_duplicate_rules() {
        use crate::model::{GroupRule, RuleKind};
        let mut groups = starter_groups();
        let mut duplicate = groups[0].clone();
        duplicate.name = "重复分组".into();
        groups.push(duplicate);

        let mut user = SavedRule::user_rule("ok", GroupRule::new(RuleKind::NameContains, "a"));
        let mut shadow =
            SavedRule::user_rule("shadow", GroupRule::new(RuleKind::NameContains, "b"));
        shadow.id = crate::model::RULE_DESKTOP;
        let dup_rule = user.clone();
        user.is_builtin = true;
        let state = sanitize_state(PersistedState {
            version: STATE_VERSION,
            groups,
            saved_rules: vec![user, dup_rule, shadow],
        });
        assert_eq!(state.groups.len(), 4);
        assert_eq!(state.saved_rules.len(), 1);
        assert!(!state.saved_rules[0].is_builtin);
    }
}
