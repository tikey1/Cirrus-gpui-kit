//! Cookie jar — the Rust equivalent of the `CookieCollection` juggling in
//! `Cirrus.Network/Primitives/MusicApi.cs`, plus persistence so the user stays
//! logged in across restarts (Cirrus keeps cookies through the .NET client).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Anonymous `MUSIC_A` token. Requests without it are rejected by the API with
/// a `code` that says "login required" even for public endpoints.
pub const ANONYMOUS_TOKEN: &str = "bf8bfeabb1aa84f9c8c3906c04a04fb864322804c83f5d607e91a04eae463c9436bd1a17ec353cf780b396507a3f7464e8a60f4bbc019437993166e004087dd32d1490298caf655c2353e58daa0bc13cc7d5c198250968580b12c1b8817e3f5c807e650dd04abd3fb8130b7ae43fcc5b";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Session {
    cookies: BTreeMap<String, String>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.cookies.get(name).map(String::as_str)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        if value.is_empty() {
            self.cookies.remove(name);
        } else {
            self.cookies.insert(name.to_string(), value.to_string());
        }
    }

    pub fn remove(&mut self, name: &str) {
        self.cookies.remove(name);
    }

    pub fn clear(&mut self) {
        self.cookies.clear();
    }

    pub fn csrf(&self) -> String {
        self.cookies.get("__csrf").cloned().unwrap_or_default()
    }

    /// `true` once a real user token is present (`MUSIC_U` = phone/QR login).
    pub fn is_logged_in(&self) -> bool {
        self.cookies
            .get("MUSIC_U")
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    pub fn music_u(&self) -> Option<&str> {
        self.cookies.get("MUSIC_U").map(String::as_str)
    }

    /// Renders the `Cookie` request header. Anonymous sessions get `MUSIC_A`.
    pub fn header(&self, extra: &[(&str, &str)]) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(self.cookies.len() + extra.len() + 2);
        for (k, v) in extra {
            parts.push(format!("{k}={v}"));
        }
        for (k, v) in &self.cookies {
            parts.push(format!("{k}={v}"));
        }
        if !self.is_logged_in() {
            parts.push(format!("MUSIC_A={ANONYMOUS_TOKEN}"));
        }
        parts.push("__remember_me=true".into());
        parts.join("; ")
    }

    /// Parses one `Set-Cookie` header value. `Max-Age=0` / deleted cookies are
    /// removed, everything else is upserted.
    pub fn apply_set_cookie(&mut self, raw: &str) {
        let mut segments = raw.split(';');
        let Some(pair) = segments.next() else { return };
        let Some((name, value)) = pair.split_once('=') else {
            return;
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            return;
        }

        let mut expired = value.is_empty();
        for attr in segments {
            let attr = attr.trim();
            if let Some((key, val)) = attr.split_once('=') {
                if key.trim().eq_ignore_ascii_case("max-age") {
                    if val.trim().parse::<i64>().map(|n| n <= 0).unwrap_or(false) {
                        expired = true;
                    }
                }
            }
        }

        if expired {
            self.cookies.remove(name);
        } else {
            self.cookies.insert(name.to_string(), value.to_string());
        }
    }

    /// Applies every `Set-Cookie` header of a response.
    pub fn apply_set_cookies<I, S>(&mut self, headers: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        for header in headers {
            self.apply_set_cookie(header.as_ref());
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self).unwrap_or_default();
        std::fs::write(path, json)
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anonymous_header_contains_music_a() {
        let s = Session::new();
        let h = s.header(&[]);
        assert!(h.contains("MUSIC_A="));
        assert!(h.contains("__remember_me=true"));
    }

    #[test]
    fn set_cookie_upserts_and_expires() {
        let mut s = Session::new();
        s.apply_set_cookie("MUSIC_U=abc123; Path=/; HttpOnly");
        assert!(s.is_logged_in());
        assert_eq!(s.music_u(), Some("abc123"));

        s.apply_set_cookie("MUSIC_U=; Max-Age=0; Path=/");
        assert!(!s.is_logged_in());
    }

    #[test]
    fn csrf_is_read_from_cookie() {
        let mut s = Session::new();
        s.apply_set_cookie("__csrf=tok; Path=/");
        assert_eq!(s.csrf(), "tok");
    }
}
