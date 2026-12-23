//! Fluent 2 theme registration and application via gpui-kit 1.1 `Theme::update`.
//!
//! All hex colors live exclusively in `themes/fluent-*.json`. This module
//! parses them into `Rc<ThemeConfig>` (the exact parameter type of
//! `Theme::apply_config`) and updates colors, tokens and the Base projection
//! in step. Views only read semantic roles from `cx.theme()`.

use std::rc::Rc;

use gpui_kit::component::{ActiveTheme, Theme, ThemeConfig};
use gpui_kit::App;

const FLUENT_LIGHT: &str = include_str!("../themes/fluent-light.json");
const FLUENT_DARK: &str = include_str!("../themes/fluent-dark.json");

/// Applies the Fluent-Light or Fluent-Dark theme config to the global theme.
pub fn apply(cx: &mut App, mode: &str) {
    let raw = if mode == "light" {
        FLUENT_LIGHT
    } else {
        FLUENT_DARK
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return;
    };
    let Ok(config) = serde_json::from_value::<ThemeConfig>(value) else {
        return;
    };
    let config = Rc::new(config);
    Theme::update(cx, |theme| theme.apply_config(&config));
}

/// Returns the currently active mode name.
#[allow(dead_code)]
pub fn mode(cx: &App) -> &'static str {
    if cx.theme().is_dark() {
        "dark"
    } else {
        "light"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_theme_files_parse() {
        for raw in [FLUENT_LIGHT, FLUENT_DARK] {
            let value: serde_json::Value = serde_json::from_str(raw).unwrap();
            let config: ThemeConfig = serde_json::from_value(value).unwrap();
            assert!(config.colors.primary.is_some());
        }
    }
}
