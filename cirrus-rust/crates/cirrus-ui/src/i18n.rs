//! Compile-time embedded language packs and lookup table.

use std::collections::HashMap;
use std::sync::OnceLock;

const ZH_CN: &str = include_str!("../lang/zh-CN.lang");
const EN_US: &str = include_str!("../lang/en-US.lang");

/// Static key -> text tables for the two supported locales.
pub struct I18n {
    zh_cn: HashMap<String, String>,
    en_us: HashMap<String, String>,
}

impl I18n {
    pub fn new() -> Self {
        Self {
            zh_cn: parse(ZH_CN),
            en_us: parse(EN_US),
        }
    }

    /// Returns the localized text for `key`, or `key` itself when missing so
    /// untranslated keys are obvious during review.
    pub fn get<'a>(&'a self, locale: &str, key: &'a str) -> &'a str {
        let table = if locale == "en-US" {
            &self.en_us
        } else {
            &self.zh_cn
        };
        table.get(key).map(String::as_str).unwrap_or(key)
    }

    #[allow(dead_code)]
    pub fn zh_keys(&self) -> Vec<&str> {
        self.zh_cn.keys().map(String::as_str).collect()
    }

    #[allow(dead_code)]
    pub fn en_keys(&self) -> Vec<&str> {
        self.en_us.keys().map(String::as_str).collect()
    }
}

impl Default for I18n {
    fn default() -> Self {
        Self::new()
    }
}

/// Process-wide lookup table shared by all views.
pub fn global() -> &'static I18n {
    static TABLE: OnceLock<I18n> = OnceLock::new();
    TABLE.get_or_init(I18n::new)
}

/// Formats a localized string for `locale` and `key`.
pub fn tr(locale: &str, key: &'static str) -> &'static str {
    global().get(locale, key)
}

fn parse(raw: &str) -> HashMap<String, String> {
    let mut table = HashMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = trimmed.split_once('=') {
            table.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_key_sets_match() {
        let i18n = I18n::new();
        let mut zh = i18n.zh_keys();
        let mut en = i18n.en_keys();
        zh.sort();
        en.sort();
        assert_eq!(zh, en);
        assert!(zh.len() >= 76);
    }

    #[test]
    fn falls_back_to_key() {
        let i18n = I18n::new();
        assert_eq!(i18n.get("zh-CN", "nav.foryou"), "为你推荐");
        assert_eq!(i18n.get("en-US", "nav.foryou"), "For You");
        assert_eq!(i18n.get("en-US", "missing.key"), "missing.key");
    }
}
