//! LRC parsing — replaces the lyric parsing that lives behind
//! `Cirrus.Models/Serialization` + `Business/Lyrics` in the .NET code base.

use std::collections::HashMap;

use serde_json::Value;

use crate::model::{LyricLine, TrackLyrics};

/// Parses a `[mm:ss.xx]` timestamp tag. Returns milliseconds.
fn parse_timestamp(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.split_once(':')?;
    let minutes: u64 = minutes.trim().parse().ok()?;
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, Some(f)),
        None => (rest, None),
    };
    let seconds: u64 = seconds.trim().parse().ok()?;
    let millis = match fraction {
        Some(f) => {
            let digits: String = f.chars().filter(|c| c.is_ascii_digit()).collect();
            match digits.len() {
                0 => 0,
                1 => digits.parse::<u64>().ok()? * 100,
                2 => digits.parse::<u64>().ok()? * 10,
                _ => digits[..3].parse::<u64>().ok()?,
            }
        }
        None => 0,
    };
    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

/// Parses an LRC document into timestamp-sorted lines. Lines without a
/// timestamp (title/artist metadata) are dropped, which is what Cirrus does
/// when it builds its `TrackLyrics` model.
pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut out: Vec<LyricLine> = Vec::new();

    for raw in text.lines() {
        let mut rest = raw.trim_start();
        let mut stamps: Vec<u64> = Vec::new();
        let mut metadata_only = false;

        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            match parse_timestamp(tag) {
                Some(ms) => stamps.push(ms),
                None => {
                    // `[ar:...]`, `[ti:...]`, `[offset:...]` — a leading
                    // non-time tag means the whole line is metadata.
                    metadata_only = true;
                    break;
                }
            }
            rest = &stripped[end + 1..];
        }

        if metadata_only || stamps.is_empty() {
            continue;
        }

        let content = rest.trim_end().to_string();
        if content.is_empty() {
            continue;
        }
        for ms in stamps {
            out.push(LyricLine {
                time_ms: ms,
                text: content.clone(),
                translation: String::new(),
            });
        }
    }

    out.sort_by_key(|l| l.time_ms);
    out
}

/// Builds [`TrackLyrics`] from a `song/lyric/v1` payload, merging `tlyric`
/// (translation) by timestamp.
pub fn from_response(v: &Value) -> TrackLyrics {
    let get = |key: &str| -> String {
        v.get(key)
            .and_then(|x| x.get("lyric"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };

    let mut lines = parse_lrc(&get("lrc"));
    let translated = parse_lrc(&get("tlyric"));

    if translated.is_empty() {
        return TrackLyrics {
            lines,
            has_translation: false,
        };
    }

    let by_time: HashMap<u64, String> = translated
        .into_iter()
        .map(|l| (l.time_ms, l.text))
        .collect();
    for line in &mut lines {
        if let Some(tr) = by_time.get(&line.time_ms) {
            line.translation = tr.clone();
        }
    }

    TrackLyrics {
        lines,
        has_translation: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamps() {
        assert_eq!(parse_timestamp("00:01.50"), Some(1500));
        // mm:ss:ff variant, ff = hundredths of a second ("05" -> 50 ms).
        assert_eq!(parse_timestamp("01:02:05"), Some(62_050));
        assert_eq!(parse_timestamp("ar:Jay"), None);
    }

    #[test]
    fn parses_document_and_sorts() {
        let lrc = "[ti:晴天]\n[00:02.00]第二句\n[00:01.00]第一句\n[00:01.00]第一句\n";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "第一句");
        assert_eq!(lines[2].text, "第二句");
    }

    #[test]
    fn merges_translation() {
        let payload = serde_json::json!({
            "lrc": {"lyric": "[00:01.00]hello\n[00:03.00]world\n"},
            "tlyric": {"lyric": "[00:01.00]你好\n[00:03.00]世界\n"}
        });
        let lyrics = from_response(&payload);
        assert!(lyrics.has_translation);
        assert_eq!(lyrics.lines[0].translation, "你好");
        assert_eq!(lyrics.lines[1].translation, "世界");
        assert_eq!(lyrics.active_index(1500), 0);
    }

    #[test]
    fn instrumental_lyrics_are_empty() {
        let payload = serde_json::json!({"nolyric": true});
        let lyrics = from_response(&payload);
        assert!(lyrics.lines.is_empty());
        assert_eq!(lyrics.active_index(1000), -1);
    }
}
