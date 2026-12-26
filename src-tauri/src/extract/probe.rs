//! Проба ссылки: `yt-dlp -J`, обрыв круга переадресаций, разбор ответа.

use std::time::Duration;

use super::detail::first_error_line;
use super::failure::{Failed, Failure};
use super::media::{parse_media, MediaInfo};
use crate::proc::{self, Cancel, Chunk};
use crate::tools::YtDlp;

/// Что вернула проба: метаданные для окна, сырые форматы для свёртки
/// и весь JSON — его сохраняем для `--load-info-json`.
pub struct Probed {
    pub media: MediaInfo,
    pub formats: serde_json::Value,
    pub json: String,
}

/// Шаблон имени пробы. Тот же, что у скачивания: тогда `requested_downloads[0].filename`
/// — это имя, очищенное самим yt-dlp. `.200B` режет по границе UTF-8 (проверено:
/// кириллический заголовок сохраняет ~107 символов, имя 219 байт).
const NAME_TEMPLATE: &str = "%(title).200B [%(id)s].%(ext)s";

/// Жёсткий потолок пробы. Без него зависший сайт держал окно в «читаю ссылку» вечно.
const PROBE_TIMEOUT: Duration = Duration::from_secs(90);

/// Достать метаданные одним вызовом, без перебора клиентов.
///
/// `--flat-playlist`: плейлист из 4 видео без него — 13.79 с и 2.9 МБ, с ним — 0.75 с
/// и 7.9 КБ. `--no-playlist` оставляем: `watch?v=…&list=…` — это видео.
/// `--playlist-items 1`: окну нужно одно слово, а не список; без флага канал листался
/// целиком (15–20 с). Число видео даёт `playlist_count`.
pub fn probe(ytdlp: &YtDlp, url: &str, cancel: &Cancel) -> Result<Probed, Failed> {
    let mut cmd = ytdlp.command();
    // --no-quiet после -J: строки хода («[generic] Extracting URL: …») идут в stdout
    // перед строкой JSON — по ним проба видит круг переадресаций (RedirectLoop)
    cmd.args(["-J", "--no-quiet", "--flat-playlist", "--no-playlist", "--playlist-items", "1"])
        .args(["-o", NAME_TEMPLATE])
        // «--»: вставленный текст, начинающийся с «-», не станет флагом.
        .args(["--", url]);

    let mut out = ProbeOutput::default();
    let exit = proc::run_streaming_until(cmd, cancel, Some(PROBE_TIMEOUT), |c| out.take(c)).map_err(|e| {
        let d = format!("can't start yt-dlp: {e}");
        Failed::new(Failure::LocalError { detail: d.clone() }, d)
    })?;

    if exit.cancelled {
        return Err(Failed::new(Failure::Unrecognized { detail: "cancelled".into() }, ""));
    }
    if let Some(url) = out.looped.take() {
        return Err(redirect_loop(&out.progress, &url));
    }
    if exit.timed_out {
        return Err(Failed::new(Failure::Timeout, "no answer in 90 s"));
    }
    let stderr = &out.stderr;
    if !exit.success() {
        let mut f = Failed::from_output(stderr);
        f.failure = f.failure.with_js_context(stderr, ytdlp.has_js()).at_probe(stderr).with_url_context(url);
        return Err(f);
    }
    probed_from_json(&out.json, stderr)
}

/// Вывод пробы: строки хода (`--no-quiet`) и одна строка JSON — в stdout, ошибки — в stderr.
#[derive(Default)]
struct ProbeOutput {
    json: String,
    /// Строки хода — только для подробностей круга переадресаций
    progress: String,
    stderr: String,
    redirects: RedirectLoop,
    /// Адрес, на котором замкнулся круг: пробу оборвали
    looped: Option<String>,
}

impl ProbeOutput {
    /// Кусок вывода → `false`, если пробу пора оборвать (круг переадресаций).
    fn take(&mut self, c: Chunk) -> bool {
        match c {
            // JSON — одна строка, последняя. Перед ней ход: «[извлекатель] …», а у заголовка с
            // переводом строки — и строки без «[»
            Chunk::Out(l) if l.starts_with('{') => self.json = l,
            Chunk::Out(l) => {
                if self.progress.len() < 16 * 1024 {
                    self.progress.push_str(&l);
                    self.progress.push('\n');
                }
                if let Some(url) = self.redirects.see(&l) {
                    self.looped = Some(url);
                    return false;
                }
            }
            Chunk::Err(l) => {
                if self.stderr.len() < 256 * 1024 {
                    self.stderr.push_str(&l);
                    self.stderr.push('\n');
                }
            }
        }
        true
    }
}

/// Сколько раз один адрес может извлекаться, пока это не круг: дважды бывает честно
/// (страница обновляет сама себя ради куки), трижды — нет.
const LOOP_REPEATS: u32 = 3;
/// Цепочка длиннее — тоже круг, только шире: настоящая переадресация — шаг-два.
const MAX_EXTRACTIONS: u32 = 20;

/// Круг переадресаций: страница Jira без входа шлёт на `…/browse/${r}`, тот — на
/// `…/browse/$%7Br%7D` и обратно. Виден по строкам «Extracting URL»; проба обрывает его
/// на третьем заходе на один адрес (иначе 122 с до RecursionError).
#[derive(Default)]
struct RedirectLoop {
    seen: std::collections::HashMap<String, u32>,
    extractions: u32,
}

impl RedirectLoop {
    /// Строка хода yt-dlp → адрес, на котором круг замкнулся.
    fn see(&mut self, line: &str) -> Option<String> {
        let (_, url) = line.strip_prefix('[')?.split_once("] Extracting URL: ")?;
        let url = url.trim();
        self.extractions += 1;
        let n = self.seen.entry(percent_decoded(url)).or_default();
        *n += 1;
        (*n >= LOOP_REPEATS || self.extractions > MAX_EXTRACTIONS).then(|| url.to_owned())
    }
}

/// «$%7Br%7D» и «${r}» — один адрес: круг Jira идёт через сырую и закодированную запись.
fn percent_decoded(s: &str) -> String {
    let b = s.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Круг переадресаций — «сайт не поддерживается»: видео за ним нет, а войти приложение
/// не умеет. В подробностях — строки хода yt-dlp и итог.
fn redirect_loop(progress: &str, url: &str) -> Failed {
    Failed::new(
        Failure::UnsupportedSite,
        format!("{progress}ERROR: FairSave stopped yt-dlp: the page keeps redirecting to {url}"),
    )
}

/// Успешный выход пробы → метаданные или отказ: плейлист, ноль форматов.
fn probed_from_json(stdout: &str, stderr: &str) -> Result<Probed, Failed> {
    // Вместо словаря — `null`: на странице нет ни видео, ни звука (пост Telegram с одним текстом)
    if stdout.is_empty() {
        return Err(Failed::new(Failure::NoFormats, "yt-dlp found no media at this link"));
    }
    let json: serde_json::Value = serde_json::from_str(stdout).map_err(|e| {
        let d = format!("yt-dlp returned unreadable JSON: {e}");
        Failed::new(Failure::Unrecognized { detail: d.clone() }, d)
    })?;

    // Плейлист и канал — до проверки форматов: у них форматов нет по определению.
    if json.get("_type").and_then(|v| v.as_str()) == Some("playlist") {
        let failure =
            if is_channel(&json) { Failure::Channel } else { Failure::Playlist { count: playlist_count(&json) } };
        return Err(Failed::new(failure, ""));
    }

    let formats = json.get("formats").cloned().unwrap_or(serde_json::Value::Null);
    // Форматы без ссылок — тихая деградация (так выглядит SABR-блокировка). Прямая ссылка
    // на медиафайл — не она: выбирать не из чего, «лучшее доступное».
    if usable_format_count(&formats) == 0 && !direct_media(&json) {
        // Код 0: строки ошибки нет — в подробностях причина, а не запасная фраза
        let detail = if stderr.lines().any(|l| l.trim_start().starts_with("ERROR:")) {
            first_error_line(stderr)
        } else {
            no_formats_detail(&json)
        };
        return Err(Failed::new(no_formats_failure(&json), detail));
    }

    Ok(Probed { media: parse_media(&json), formats, json: stdout.to_owned() })
}

/// Расширения медиафайлов прямой ссылки — те же, что у окна (DIRECT_MEDIA_EXTS в
/// src/lib/container.ts): окно по ним же показывает имя файла с расширением.
const DIRECT_MEDIA_EXTS: &[&str] = &[
    "mp4", "m4v", "mov", "webm", "mkv", "avi", "flv", "3gp", "ts", "wmv", "mpg", "mpeg", "ogv", "mp3", "m4a", "aac",
    "opus", "ogg", "oga", "flac", "wav", "wma",
];

/// Прямая ссылка на медиафайл, который сервер отдал не как медиа (octet-stream): generic
/// пишет «URL could be a direct video link» и отдаёт `"direct": true` с url и ext на верхнем
/// уровне, без `formats`. yt-dlp качает её сам: формат — весь словарь, `-f "bv*+ba/b"` его
/// выбирает. Без медиа-расширения («unknown_video») — не берём.
///
/// То же — словарь одним форматом без «direct» (generic из og:video, twitter:player:stream,
/// JSON-LD contentUrl).
fn direct_media(json: &serde_json::Value) -> bool {
    let single_file = json.get("direct").and_then(|v| v.as_bool()) == Some(true) || json.get("formats").is_none();
    single_file
        && json.get("url").and_then(|v| v.as_str()).is_some()
        && json
            .get("ext")
            .and_then(|v| v.as_str())
            .is_some_and(|e| DIRECT_MEDIA_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Ни одного формата со ссылкой. У YouTube это SABR, лечится провайдером токенов; SABR и
/// PO-токен есть только у него. Прямая ссылка без медиа-расширения (direct_media её не берёт)
/// — NoFormats: причина в подробностях, без починки.
fn no_formats_failure(json: &serde_json::Value) -> Failure {
    if json.get("extractor_key").and_then(|v| v.as_str()) == Some("Youtube") {
        return Failure::SabrOnly;
    }
    Failure::NoFormats
}

/// Почему форматов нет — для журнала: прямая ссылка не на медиа или страница без них.
fn no_formats_detail(json: &serde_json::Value) -> String {
    let extractor = json.get("extractor").and_then(|v| v.as_str()).unwrap_or("?");
    if json.get("direct").and_then(|v| v.as_bool()) == Some(true) {
        let ext = json.get("ext").and_then(|v| v.as_str()).unwrap_or("?");
        format!(
            "[{extractor}] direct file link that is not a known media type (ext {ext}): yt-dlp gives no format list"
        )
    } else {
        format!("[{extractor}] yt-dlp exited 0 with no downloadable formats")
    }
}

/// Плейлист — сам канал: его id — id канала или автора (главная: `@Handle` = uploader_id,
/// вкладка /videos: `UC…` = channel_id); у плейлиста (PL…) и uploads (UU…) id свой. Признак
/// — в данных yt-dlp, а не в адресе.
fn is_channel(json: &serde_json::Value) -> bool {
    let s = |k: &str| crate::formats::str_of(json, k).filter(|v| !v.is_empty());
    let Some(id) = s("id") else {
        return false;
    };
    s("channel_id") == Some(id) || s("uploader_id") == Some(id)
}

/// Сколько видео в плейлисте. Записей у пробы не больше одной (`--playlist-items 1`),
/// поэтому число — то, что знает извлекатель (`playlist_count`: у YouTube — со страницы
/// плейлиста, «4 videos»). Ни одной записи — плейлист пуст: `watch?v=` с пустым id отдаёт
/// ленту «recommended» без записей → 0. Вложенные плейлисты (вкладки) — число не про видео.
fn playlist_count(json: &serde_json::Value) -> Option<u64> {
    let entries = json.get("entries").and_then(|e| e.as_array());
    let nested =
        entries.is_some_and(|es| es.iter().any(|e| e.get("_type").and_then(|t| t.as_str()) == Some("playlist")));
    if nested {
        return None;
    }
    if let Some(n) = json.get("playlist_count").and_then(|v| v.as_u64()) {
        return Some(n);
    }
    entries.filter(|es| es.is_empty()).map(|_| 0)
}

/// Сколько форматов реально можно скачать: с ссылкой и не раскадровка.
pub fn usable_format_count(formats: &serde_json::Value) -> usize {
    formats.as_array().map(|fs| fs.iter().filter(|f| crate::formats::downloadable(f)).count()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::*;
    use serde_json::json;

    /// Живой вывод `-J --no-quiet` на странице Jira без входа: круг `${r}` ↔ `$%7Br%7D`
    /// замыкается на четвёртом извлечении.
    const JIRA_LOOP: &[&str] = &[
        "[generic] Extracting URL: https://hello.atlassian.net/browse/ABC-1",
        "[generic] ABC-1: Downloading webpage",
        "[generic] ABC-1: Extracting information",
        "[redirect] Following redirect to https://hello.atlassian.net/browse/${r}",
        "[generic] Extracting URL: https://hello.atlassian.net/browse/${r}",
        "[generic] ${r}: Downloading webpage",
        "[redirect] Following redirect to https://hello.atlassian.net/browse/$%7Br%7D",
        "[generic] Extracting URL: https://hello.atlassian.net/browse/$%7Br%7D",
        "[generic] ${r}: Downloading webpage",
        "[generic] ${r}: Extracting information",
        "[redirect] Following redirect to https://hello.atlassian.net/browse/${r}",
        "[generic] Extracting URL: https://hello.atlassian.net/browse/${r}",
        "[generic] ${r}: Downloading webpage",
    ];

    #[test]
    fn круг_переадресаций_обрывается_на_третьем_заходе() {
        let mut out = ProbeOutput::default();
        let mut taken = 0;
        for l in JIRA_LOOP {
            taken += 1;
            if !out.take(Chunk::Out((*l).into())) {
                break;
            }
        }
        assert_eq!(taken, 12, "оборвать на четвёртом «Extracting URL»");
        assert_eq!(out.looped.as_deref(), Some("https://hello.atlassian.net/browse/${r}"));
        assert!(out.json.is_empty());
        let f = redirect_loop(&out.progress, out.looped.as_deref().unwrap());
        assert_eq!(f.failure, Failure::UnsupportedSite);
        assert!(f.detail.starts_with("[generic] Extracting URL: https://hello.atlassian.net/browse/ABC-1\n"));
        assert!(f.detail.ends_with(
            "ERROR: FairSave stopped yt-dlp: the page keeps redirecting to https://hello.atlassian.net/browse/${r}"
        ));
    }

    #[test]
    fn обычная_цепочка_и_одно_самообновление_не_круг() {
        let mut out = ProbeOutput::default();
        for l in [
            "[youtube:tab] Extracting URL: https://www.youtube.com/watch?v=aqz-KE-bpKQ&list=PL1",
            "[youtube:tab] Downloading just the video aqz-KE-bpKQ because of --no-playlist",
            "[youtube] Extracting URL: https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "[youtube] aqz-KE-bpKQ: Downloading webpage",
            // Страница один раз обновила сама себя — ещё не круг
            "[generic] Extracting URL: https://example.com/v",
            "[generic] Extracting URL: https://example.com/v",
        ] {
            assert!(out.take(Chunk::Out(l.into())), "{l}");
        }
        assert!(out.take(Chunk::Out(r#"{"id": "aqz-KE-bpKQ", "formats": []}"#.into())));
        assert!(out.take(Chunk::Err("ERROR: something".into())));
        assert_eq!(out.json.trim(), r#"{"id": "aqz-KE-bpKQ", "formats": []}"#, "строки хода в JSON не попадают");
        assert_eq!(out.stderr, "ERROR: something\n");
        assert!(out.looped.is_none());
    }

    #[test]
    fn слишком_длинная_цепочка_тоже_круг() {
        let mut guard = RedirectLoop::default();
        let hit = (0..=MAX_EXTRACTIONS)
            .find_map(|i| guard.see(&format!("[generic] Extracting URL: https://example.com/{i}")));
        assert_eq!(hit.as_deref(), Some(format!("https://example.com/{MAX_EXTRACTIONS}").as_str()));
    }

    #[test]
    fn адрес_раскодируется_только_по_честным_парам() {
        assert_eq!(percent_decoded("$%7Br%7D"), "${r}");
        assert_eq!(percent_decoded("a%2"), "a%2");
        assert_eq!(percent_decoded("100%zz"), "100%zz");
        assert_eq!(percent_decoded("%D0%BF"), "п");
    }

    #[test]
    fn прямая_ссылка_на_файл_не_ставит_провайдер_токенов() {
        // Настоящий `yt-dlp -J` 2026.08.19 на прямую ссылку на .webm (generic, «direct»: true,
        // ключа formats нет)
        let raw = include_str!("../../tests/fixtures/probe-direct-link.json");
        let json: serde_json::Value = serde_json::from_str(raw).unwrap();
        assert_eq!(json["extractor_key"], "Generic");
        assert_eq!(usable_format_count(json.get("formats").unwrap_or(&serde_json::Value::Null)), 0);
        // Медиафайл — «Лучшее доступное», а не отказ: yt-dlp качает его сам
        assert!(direct_media(&json));
        let p = probed_from_json(raw, "").expect("прямая ссылка на медиафайл — не отказ");
        let ladder = crate::formats::collapse(&p.formats, p.media.duration);
        assert!(ladder.video.is_empty() && ladder.audio.is_empty(), "выбирать не из чего: «Лучшее доступное»");
        assert_eq!(p.media.file_stem, "clip [clip]");
        // Без медиа-расширения (unknown_video) — не видео: «нечего скачать», без починки и повтора
        let mut odd = json.clone();
        odd["ext"] = "unknown_video".into();
        assert!(!direct_media(&odd));
        let f = no_formats_failure(&odd);
        assert_eq!(f, Failure::NoFormats);
        assert!(no_formats_detail(&odd).contains("direct file link"), "{}", no_formats_detail(&odd));
        assert_ne!(f.recovery(), Recovery::EnablePoToken);
        // У YouTube то же «ни одной ссылки» — SABR и провайдер токенов (extractor_key — «Youtube»)
        let yt = serde_json::json!({"extractor_key": "Youtube", "formats": []});
        assert_eq!(no_formats_failure(&yt), Failure::SabrOnly);
        assert_eq!(no_formats_failure(&yt).recovery(), Recovery::EnablePoToken);
        let err = probed_from_json(&yt.to_string(), "").err().expect("ноль форматов у YouTube — отказ");
        assert_eq!(err.failure, Failure::SabrOnly);
    }

    #[test]
    fn ссылка_на_файл_это_не_ссылка() {
        let out = "ERROR: file:// URLs are disabled by default in yt-dlp for security reasons. Use --enable-file-urls to enable at your own risk.";
        assert_eq!(Failure::classify(out), Failure::InvalidUrl);
    }

    #[test]
    fn страница_с_og_video_одним_файлом_это_лучшее_доступное() {
        // Настоящий -J yt-dlp 2026.10.26: страница с og:video на .webm, generic отдаёт словарь
        // одним форматом (url, ext, protocol) без formats и «direct». yt-dlp такой файл скачивает.
        let raw = include_str!("../../tests/fixtures/probe-og-video-url-only.json");
        let json: serde_json::Value = serde_json::from_str(raw).unwrap();
        assert!(json.get("formats").is_none() && json.get("direct").is_none());
        let p = probed_from_json(raw.trim(), "").expect("файл страницы — «Лучшее доступное», а не отказ");
        let ladder = crate::formats::collapse(&p.formats, p.media.duration);
        assert!(ladder.video.is_empty() && ladder.audio.is_empty(), "выбирать не из чего: «Лучшее доступное»");
        assert_eq!(p.media.file_stem, "Og video clip [clip]");
        assert!(!crate::formats::single_hls(&json, None, None), "http, не HLS: ffmpeg не нужен");
        // Тот же словарь без медиа-расширения — по-прежнему «нечего скачать»
        let mut odd = json.clone();
        odd["ext"] = "unknown_video".into();
        let err = probed_from_json(&odd.to_string(), "").map(|_| ()).unwrap_err();
        assert_eq!(err.failure, Failure::NoFormats);
    }

    #[test]
    fn страница_без_медиа_это_нечего_скачать_а_не_неизвестная_ошибка() {
        // Настоящий вывод yt-dlp 2026.12.12 на t.me/durov/1: код 0, stderr пуст
        let mut out = ProbeOutput::default();
        for l in [
            "[telegram:embed] Extracting URL: https://t.me/durov/1",
            "[telegram:embed] 1: Downloading embed frame",
            "null",
        ] {
            assert!(out.take(Chunk::Out(l.into())));
        }
        let err = probed_from_json(&out.json, &out.stderr).map(|_| ()).unwrap_err();
        assert_eq!(err.failure, Failure::NoFormats);
    }

    #[test]
    fn прямая_ссылка_без_медиа_это_нечего_скачать_а_не_ошибка_yt_dlp() {
        // Настоящий -J yt-dlp 2026.08.19: ссылка «download», octet-stream, код 0, stderr пуст,
        // direct: true, ext unknown_video, форматов нет.
        let raw = include_str!("../../tests/fixtures/probe-direct-octet-noext.json");
        let err = probed_from_json(raw.trim(), "").map(|_| ()).unwrap_err();
        assert_eq!(err.failure, Failure::NoFormats);
        assert_eq!(err.failure.recovery(), Recovery::Impossible, "повтор даст тот же ответ");
        assert!(err.detail.contains("unknown_video"), "{}", err.detail);
        assert!(
            !err.detail.chars().any(|c| ('а'..='я').contains(&c.to_ascii_lowercase())),
            "подробности — по-английски: {}",
            err.detail
        );
        assert_eq!(serde_json::to_value(&err.failure).unwrap(), json!({"kind": "no_formats"}));
        // И никаких русских строк из запасного «первой строки ошибки»
        assert!(!first_error_line("").chars().any(|c| ('а'..='я').contains(&c)), "{}", first_error_line(""));
    }

    #[test]
    fn плейлист_и_канал_это_не_sabr() {
        // Живые ответы пробы (--flat-playlist --playlist-items 1, 2026.11.23), лишние поля убраны.
        // Плейлист и канал — до проверки форматов, а не «ноль форматов» → SABR
        let channel = json!({"_type": "playlist", "id": "@BlenderOfficial", "title": "Blender",
            "channel_id": "UCSMOQeBJ2RAnuFungnQOxLg", "uploader_id": "@BlenderOfficial", "playlist_count": 3,
            "entries": [{"_type": "playlist", "id": "UCSMOQeBJ2RAnuFungnQOxLg", "title": "Blender - Videos"}]});
        let tab = json!({"_type": "playlist", "id": "UCSMOQeBJ2RAnuFungnQOxLg", "title": "Blender - Videos",
            "channel_id": "UCSMOQeBJ2RAnuFungnQOxLg", "uploader_id": "@BlenderOfficial",
            "entries": [{"_type": "url", "ie_key": "Youtube", "id": "pvUy69I_Xuk"}]});
        let playlist = json!({"_type": "playlist", "id": "PLwclSMR0kf70IL1wXYjBl2LVjmTaYq6CV", "title": "Art",
            "channel_id": "UCLvosihu-bZYaSkQ8zxcaeA", "uploader_id": "@blender", "playlist_count": 4,
            "entries": [{"_type": "url", "ie_key": "Youtube", "id": "y1VAxJf6VXw"}]});
        let uploads = json!({"_type": "playlist", "id": "UUSMOQeBJ2RAnuFungnQOxLg", "title": "Uploads from Blender",
            "channel_id": "UCSMOQeBJ2RAnuFungnQOxLg", "uploader_id": "@BlenderOfficial", "playlist_count": 1597,
            "entries": [{"_type": "url", "ie_key": "Youtube", "id": "x-IFZHHKrW8"}]});
        // Пустой watch?v= — лента recommended без записей
        let empty = json!({"_type": "playlist", "id": "recommended", "title": "recommended", "playlist_count": 0, "entries": []});
        let failure = |j: &serde_json::Value| match probed_from_json(&j.to_string(), "") {
            Err(f) => f.failure,
            Ok(_) => panic!("плейлист прочитан как видео: {j}"),
        };
        assert_eq!(failure(&channel), Failure::Channel);
        assert_eq!(failure(&tab), Failure::Channel);
        assert_eq!(failure(&playlist), Failure::Playlist { count: Some(4) });
        assert_eq!(failure(&uploads), Failure::Playlist { count: Some(1597) }, "плейлист всех загрузок — плейлист");
        assert_eq!(failure(&empty), Failure::Playlist { count: Some(0) });
        // Число — от извлекателя. Не знает: записей нет — пусто, запись есть — не называем
        assert_eq!(playlist_count(&json!({"_type": "playlist", "id": "x", "entries": []})), Some(0));
        assert_eq!(
            playlist_count(&json!({"_type": "playlist", "id": "x", "entries": [{"_type": "url", "id": "a"}]})),
            None
        );
        // Вложенные вкладки: их число — не число видео
        assert_eq!(playlist_count(&channel), None);
    }

    #[test]
    fn ненастоящие_ссылки() {
        assert_eq!(Failure::classify("ERROR: [generic] 'hello' is not a valid URL"), Failure::InvalidUrl);
        assert_eq!(Failure::classify("ERROR: [generic] '' is not a valid URL"), Failure::InvalidUrl);
        assert_eq!(Failure::classify("ERROR: Unsupported URL: https://example.com/"), Failure::UnsupportedSite);
    }
}
