//! Вставки SponsorBlock — k-анонимным запросом при пробе.

use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SponsorSegment {
    pub start: f64,
    pub end: f64,
    pub category: String,
}

/// Сегменты SponsorBlock — сами, а не через yt-dlp: при отказе API он завершается с кодом 1
/// при скачанном файле, а заблокированный адрес API — 80 с тишины. Запрос k-анонимный, как
/// у yt-dlp (4 символа sha256 от id), 3 с на всё, ошибок наружу нет. Категория одна —
/// «sponsor» (`--sponsorblock-mark sponsor`).
pub async fn fetch_sponsor_segments(video_id: &str, duration: Option<f64>) -> Vec<SponsorSegment> {
    let Some(url) = sponsor_url(video_id) else {
        return Vec::new();
    };
    let Ok(client) = reqwest::Client::builder()
        .user_agent(concat!("FairSave/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return Vec::new();
    };
    let body: serde_json::Value = match client.get(&url).send().await {
        // 404 — нормальный ответ API «сегментов нет».
        Ok(r) if r.status().is_success() => match r.json().await {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    parse_sponsor_segments(&body, video_id, duration)
}

fn sponsor_url(video_id: &str) -> Option<String> {
    if video_id.is_empty() || !video_id.is_ascii() {
        return None;
    }
    let hash = crate::files::sha256_hex(video_id.as_bytes());
    // Кодирование как у urllib.parse.urlencode + json.dumps в sponsorblock.py.
    Some(format!(
        "https://sponsor.ajay.app/api/skipSegments/{}?service=YouTube&categories={}&actionTypes={}",
        &hash[..4],
        url_encode(r#"["sponsor"]"#),
        url_encode(r#"["skip", "poi", "chapter"]"#)
    ))
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Разбор ответа API с теми же поправками, что делает yt-dlp (`duration_filter`):
/// начало ≤ 1 с → 0, конец в пределах секунды от длины → длина, сегменты
/// от видео другой длины отбрасываются. Иначе окно показало бы вставки,
/// которые yt-dlp потом молча проигнорирует.
fn parse_sponsor_segments(body: &serde_json::Value, video_id: &str, duration: Option<f64>) -> Vec<SponsorSegment> {
    let Some(items) = body.as_array() else {
        return Vec::new();
    };
    let Some(segments) = items
        .iter()
        .find(|d| d.get("videoID").and_then(|v| v.as_str()) == Some(video_id))
        .and_then(|d| d.get("segments"))
        .and_then(|s| s.as_array())
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for s in segments {
        let Some(pair) = s.get("segment").and_then(|v| v.as_array()) else {
            continue;
        };
        let (Some(mut start), Some(mut end)) =
            (pair.first().and_then(|v| v.as_f64()), pair.get(1).and_then(|v| v.as_f64()))
        else {
            continue;
        };
        let category = s.get("category").and_then(|c| c.as_str()).unwrap_or("").to_owned();
        if start <= 1.0 {
            start = 0.0;
        }
        if let Some(d) = duration {
            if d - end <= 1.0 {
                end = d;
            }
            let video_duration = s.get("videoDuration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let diff = if video_duration > 0.0 { (d - video_duration).abs() } else { 0.0 };
            let len = end - start;
            if !(diff < 1.0 || (diff < 5.0 && len > 0.0 && diff / len < 0.05)) {
                continue;
            }
        }
        if end > start {
            out.push(SponsorSegment { start, end, category });
        }
    }
    out.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn адрес_sponsorblock_k_анонимный() {
        let url = sponsor_url("eDzmoroQosA").unwrap();
        let hash = crate::files::sha256_hex(b"eDzmoroQosA");
        assert!(url.starts_with(&format!("https://sponsor.ajay.app/api/skipSegments/{}?", &hash[..4])));
        assert!(!url.contains("eDzmoroQosA"), "сам id не должен уходить на сервер");
        assert!(url.ends_with("actionTypes=%5B%22skip%22%2C+%22poi%22%2C+%22chapter%22%5D"), "{url}");
    }

    #[test]
    fn сегменты_sponsorblock_правятся_как_у_ytdlp() {
        // Сегменты eDzmoroQosA (428.581 с) — те, что yt-dlp записал в sponsorblock_chapters
        let body = json!([
            {"videoID": "другое", "segments": [{"segment": [1.0, 2.0], "category": "sponsor", "videoDuration": 10.0}]},
            {"videoID": "eDzmoroQosA", "segments": [
                {"segment": [316.80133, 393.49994], "category": "sponsor", "actionType": "skip", "videoDuration": 428.581},
                {"segment": [410.2399, 428.581], "category": "sponsor", "actionType": "skip", "videoDuration": 428.581},
                {"segment": [5.0, 10.0], "category": "sponsor", "actionType": "skip", "videoDuration": 300.0}
            ]}
        ]);
        let segs = parse_sponsor_segments(&body, "eDzmoroQosA", Some(429.0));
        assert_eq!(segs.len(), 2, "сегмент от видео другой длины отброшен: {segs:?}");
        assert_eq!(segs[0], SponsorSegment { start: 316.80133, end: 393.49994, category: "sponsor".into() });
        assert_eq!(segs[1].end, 429.0, "конец в пределах секунды от длины прижат к длине, как у yt-dlp");
        assert!(parse_sponsor_segments(&json!([]), "eDzmoroQosA", Some(429.0)).is_empty());
    }
}
