//! Runtime UI language selection.
//!
//! The UI is rendered once per frame from scratch, so switching the global
//! language and notifying all windows is enough to retranslate every label.
//! `tr(zh, en)` is used for static labels; `tf!` handles formatted strings.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Language {
    Zh,
    En,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn language() -> Language {
    if LANGUAGE.load(Ordering::Relaxed) == 1 {
        Language::En
    } else {
        Language::Zh
    }
}

pub fn set_language(language: Language) {
    LANGUAGE.store(
        match language {
            Language::Zh => 0,
            Language::En => 1,
        },
        Ordering::Relaxed,
    );
}

pub fn is_zh() -> bool {
    language() == Language::Zh
}

/// Pick the Simplified Chinese or English text for the current UI language.
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if is_zh() { zh } else { en }
}

pub fn language_name(language: Language) -> &'static str {
    match language {
        Language::Zh => "简体中文",
        Language::En => "English",
    }
}

/// English plural helper; Chinese does not inflect.
pub fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
    if count == 1 { one } else { many }
}

/// Format a localized string. The two branches must use the same arguments.
///
/// ```ignore
/// let text = tf!("已保存「{name}」", "Saved “{name}”");
/// let text = tf!("{} 个进程", "{} processes", count);
/// ```
#[macro_export]
macro_rules! tf {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_zh() {
            format!($zh $(, $arg)*)
        } else {
            format!($en $(, $arg)*)
        }
    };
}
