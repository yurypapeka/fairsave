//! Шапка ролика из JSON yt-dlp: название, главы, субтитры, «часто пересматривают».

use serde::Serialize;

use super::sponsorblock::SponsorSegment;
use super::stem::file_stem_of;

/// Нормализованные метаданные — ровно то, что уходит в окно (MediaInfo в contract.ts).
#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    pub id: String,
    pub title: String,
    pub duration: Option<f64>,
    pub extractor: String,
    pub webpage_url: String,
    pub domain: Option<String>,
    /// Кривая «часто пересматривают»: приходит бесплатно вместе с метаданными.
    pub heatmap: Vec<HeatPoint>,
    pub chapters: Vec<Chapter>,
    pub subtitles: Vec<SubtitleLang>,
    pub is_live: bool,
    /// `_has_drm`: у части форматов DRM (Vimeo). Проба проходит, а скачивание
    /// падает с «This format is DRM protected» — лучше сказать заранее.
    pub has_drm: bool,
    /// Имя файла без каталога и расширения — уже очищенное самим yt-dlp
    /// под наш шаблон: `/ : * ? " < > | \` становятся полноширинными даже на macOS.
    pub file_stem: String,
    pub language: Option<String>,
    pub sponsor_segments: Vec<SponsorSegment>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeatPoint {
    pub start: f64,
    pub end: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Chapter {
    pub start: f64,
    pub end: Option<f64>,
    pub title: String,
}

/// Язык субтитров, который можно предложить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SubtitleLang {
    /// Ключ yt-dlp: его и передаём в `--sub-langs` (экранированным).
    pub lang: String,
    pub name: Option<String>,
    /// Распознанные YouTube, а не загруженные автором.
    pub auto: bool,
}

/// Больше глав, точек или языков окно не показывает: у настоящих роликов их сотни, а страница может
/// назвать и миллион.
const MAX_ITEMS: usize = 1000;

fn items<T>(json: &serde_json::Value, key: &str, parse: impl Fn(&serde_json::Value) -> Option<T>) -> Vec<T> {
    json.get(key).and_then(|v| v.as_array()).into_iter().flatten().filter_map(parse).take(MAX_ITEMS).collect()
}

pub fn parse_media(json: &serde_json::Value) -> MediaInfo {
    let s = |k: &str| crate::formats::str_of(json, k).map(str::to_owned);

    let id = s("id").unwrap_or_default();
    let title = s("title").filter(|t| !t.trim().is_empty()).unwrap_or_else(|| id.clone());
    let webpage_url = s("webpage_url").unwrap_or_default();
    let language = s("language");
    let live_status = s("live_status");
    let is_live = match live_status.as_deref() {
        Some(st) => st == "is_live",
        None => json.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false),
    };

    MediaInfo {
        duration: json.get("duration").and_then(|v| v.as_f64()),
        extractor: s("extractor_key").unwrap_or_default(),
        domain: s("webpage_url_domain").or_else(|| domain_of(&webpage_url)),
        heatmap: items(json, "heatmap", |p| {
            Some(HeatPoint {
                start: p.get("start_time")?.as_f64()?,
                end: p.get("end_time")?.as_f64()?,
                value: p.get("value")?.as_f64()?,
            })
        }),
        chapters: items(json, "chapters", |c| {
            Some(Chapter {
                start: c.get("start_time")?.as_f64()?,
                end: c.get("end_time").and_then(|v| v.as_f64()),
                title: c.get("title")?.as_str()?.to_owned(),
            })
        }),
        subtitles: subtitle_langs(json, language.as_deref()),
        is_live,
        has_drm: json.get("_has_drm").and_then(|v| v.as_bool()).unwrap_or(false),
        file_stem: file_stem_of(json, &title, &id),
        language,
        sponsor_segments: Vec::new(),
        id,
        title,
        webpage_url,
    }
}

fn domain_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.split('@').next_back()?;
    let host = host.split(':').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Субтитры, которые yt-dlp с ffmpeg переводят в WebVTT, — в порядке предпочтения. JSON и XML
/// (комментарии Bilibili) в файл не встроить.
pub const SUBTITLE_FORMATS: [&str; 9] = ["vtt", "srt", "ass", "ssa", "ttml", "dfxp", "tt", "lrc", "scc"];

/// Список субтитров для окна: сырые карты — 88 % JSON пробы (886 КБ у TED), поэтому уходят
/// ручные дорожки (язык видео первым) и ОДНА автоматическая — на языке оригинала. Машинные
/// переводы (`tlang=`) и HLS-дорожки (m3u8_native) не предлагаем.
fn subtitle_langs(json: &serde_json::Value, language: Option<&str>) -> Vec<SubtitleLang> {
    let usable = |entries: &serde_json::Value| -> Option<Option<String>> {
        let text = |e: &serde_json::Value, key: &str| e.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        let mut fitting = entries.as_array()?.iter().filter(|e| {
            // Готовый текст сайт отдаёт в `data`, без адреса
            (text(e, "url").is_some() || text(e, "data").is_some())
                && text(e, "ext").is_some_and(|ext| SUBTITLE_FORMATS.contains(&ext.as_str()))
                && text(e, "protocol").as_deref() != Some("m3u8_native")
        });
        let first = text(fitting.next()?, "name");
        Some(first.or_else(|| fitting.find_map(|e| text(e, "name"))))
    };

    let primary = |code: &str| code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase();
    let lang_primary = language.map(primary);

    let mut manual: Vec<SubtitleLang> = Vec::new();
    if let Some(map) = json.get("subtitles").and_then(|v| v.as_object()) {
        for (key, entries) in map {
            // live_chat — это чат трансляции в виде «субтитров», а не текст видео.
            if key == "live_chat" {
                continue;
            }
            if let Some(name) = usable(entries) {
                manual.push(SubtitleLang { lang: key.clone(), name, auto: false });
            }
        }
    }
    // Язык видео первым: точное совпадение, затем по основному подтегу («en-US» → «en»).
    manual.sort_by_key(|s| {
        if Some(s.lang.as_str()) == language {
            0
        } else if lang_primary.as_deref() == Some(primary(&s.lang).as_str()) {
            1
        } else {
            2
        }
    });

    manual.truncate(MAX_ITEMS);

    let mut auto: Option<SubtitleLang> = None;
    if let Some(map) = json.get("automatic_captions").and_then(|v| v.as_object()) {
        // «<язык>-orig» yt-dlp добавляет только для исходного языка распознавания.
        // Предпочитаем его: для ключа, который есть и среди ручных («en»),
        // yt-dlp при --embed-subs отдаёт ручную дорожку, а не распознанную.
        for (key, entries) in map {
            if key.ends_with("-orig") {
                if let Some(name) = usable(entries) {
                    auto = Some(SubtitleLang { lang: key.clone(), name, auto: true });
                    break;
                }
            }
        }
        if auto.is_none() {
            if let Some(lang) = language {
                if let Some(entries) = map.get(lang) {
                    let untranslated = entries
                        .as_array()
                        .map(|l| {
                            l.iter().any(|e| {
                                e.get("url").and_then(|u| u.as_str()).map(|u| !u.contains("tlang=")).unwrap_or(false)
                            })
                        })
                        .unwrap_or(false);
                    let clashes = manual.iter().any(|m| m.lang == lang);
                    if untranslated && !clashes {
                        if let Some(name) = usable(entries) {
                            auto = Some(SubtitleLang { lang: lang.to_owned(), name, auto: true });
                        }
                    }
                }
            }
        }
    }
    manual.extend(auto);
    manual
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn домен_и_трансляция() {
        let m = parse_media(
            &json!({"id": "x", "webpage_url": "https://www.youtube.com/watch?v=x", "live_status": "is_live"}),
        );
        assert_eq!(m.domain.as_deref(), Some("youtube.com"));
        assert!(m.is_live);
        let m = parse_media(
            &json!({"id": "x", "webpage_url_domain": "vimeo.com", "live_status": "was_live", "_has_drm": true}),
        );
        assert_eq!(m.domain.as_deref(), Some("vimeo.com"));
        assert!(!m.is_live);
        assert!(m.has_drm, "_has_drm с верхнего уровня JSON Vimeo");
    }

    #[test]
    fn списки_со_страницы_ограничены() {
        let chapter = json!({"start_time": 0, "end_time": 1, "title": "x"});
        let subs: serde_json::Map<_, _> =
            (0..5000).map(|i| (format!("l{i}"), json!([{"ext": "vtt", "url": "http://x"}]))).collect();
        let m = parse_media(&json!({"id": "x", "chapters": vec![chapter; 5000], "subtitles": subs}));
        assert_eq!((m.chapters.len(), m.subtitles.len()), (MAX_ITEMS, MAX_ITEMS));
    }

    /// Сокращённые карты субтитров настоящей пробы TED iG9CE55wbtY: поля записей
    /// те же, ссылки урезаны до значимых параметров (kind, lang, tlang).
    fn ted_subs() -> serde_json::Value {
        let tt = |q: &str| format!("https://www.youtube.com/api/timedtext?v=iG9CE55wbtY&{q}");
        json!({
            "language": "en",
            "subtitles": {
                "af": [{"ext": "vtt", "url": tt("lang=af&fmt=vtt"), "name": "Afrikaans"}],
                "en": [{"ext": "json3", "url": tt("lang=en&fmt=json3"), "name": "English"},
                       {"ext": "vtt", "url": tt("lang=en&fmt=vtt"), "name": "English"}],
                "zh-CN": [{"ext": "vtt", "url": tt("lang=zh-CN&fmt=vtt"), "name": "Chinese (China)"}]
            },
            "automatic_captions": {
                "en": [{"ext": "vtt", "url": tt("kind=asr&lang=en&fmt=vtt"), "name": "English"}],
                "en-orig": [{"ext": "vtt", "url": tt("kind=asr&lang=en&fmt=vtt"), "name": "English (Original)"}],
                "fr": [{"ext": "vtt", "url": tt("kind=asr&lang=en&tlang=fr&fmt=vtt"), "name": "French"}],
                "zh-CN": [{"url": "https://manifest.googlevideo.com/api/manifest/hls_timedtext_playlist/x", "ext": "vtt", "protocol": "m3u8_native"}]
            }
        })
    }

    #[test]
    fn субтитры_ручные_язык_видео_первым_и_одна_автоматическая() {
        let j = ted_subs();
        let s = subtitle_langs(&j, Some("en"));
        let langs: Vec<(&str, bool)> = s.iter().map(|x| (x.lang.as_str(), x.auto)).collect();
        assert_eq!(langs, vec![("en", false), ("af", false), ("zh-CN", false), ("en-orig", true)]);
        assert_eq!(s.last().unwrap().name.as_deref(), Some("English (Original)"));
        // Машинные переводы (tlang=) и HLS-дорожки не предлагаются
        assert!(!s.iter().any(|x| x.lang == "fr"));
    }

    #[test]
    fn автоматические_без_orig_берутся_по_языку_видео() {
        let j = json!({"automatic_captions": {
            "de": [{"ext": "vtt", "url": "https://www.youtube.com/api/timedtext?kind=asr&lang=de&fmt=vtt", "name": "German"}],
            "fr": [{"ext": "vtt", "url": "https://www.youtube.com/api/timedtext?kind=asr&lang=de&tlang=fr&fmt=vtt", "name": "French"}]
        }});
        let s = subtitle_langs(&j, Some("de"));
        assert_eq!(s, vec![SubtitleLang { lang: "de".into(), name: Some("German".into()), auto: true }]);
        // Чат трансляции — не субтитры
        let j =
            json!({"subtitles": {"live_chat": [{"ext": "json", "url": "https://www.youtube.com/live_chat_replay"}]}});
        assert!(subtitle_langs(&j, None).is_empty());
    }

    #[test]
    fn предлагаются_только_субтитры_которые_встроятся() {
        let j = json!({"subtitles": {
            // Bilibili: комментарии — XML по адресу, субтитры — текстом
            "danmaku": [{"ext": "xml", "url": "https://comment.bilibili.com/1.xml"}],
            "zh-Hans": [{"ext": "srt", "data": "1\n00:00:00,000 --> 00:00:01,000\n你好\n"}],
            // BBC
            "en": [{"ext": "ttml", "url": "https://vod.bbc.co.uk/en.xml"}],
            // TikTok: рядом с JSON бывает и WebVTT
            "eng-US": [{"ext": "json", "url": "https://x/1"}, {"ext": "vtt", "url": "https://x/2", "name": "English"}],
            "fr": [{"ext": "json", "url": "https://x/3"}],
        }});
        let mut langs: Vec<_> = subtitle_langs(&j, None).into_iter().map(|s| (s.lang, s.name)).collect();
        langs.sort();
        let named = |lang: &str, name: Option<&str>| (lang.to_owned(), name.map(str::to_owned));
        assert_eq!(langs, [named("en", None), named("eng-US", Some("English")), named("zh-Hans", None)]);
    }
}
