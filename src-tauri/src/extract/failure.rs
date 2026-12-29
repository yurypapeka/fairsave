//! Классы отказа (Failure) и что окну с каждым делать (Recovery).

use serde::Serialize;

use super::detail::{scrub, technical_detail};

/// Что предложить человеку: одно действие на состояние.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Recovery {
    /// Сделать ничего нельзя. Честно сказать и не изображать надежду.
    Impossible,
    /// Обновить извлекатель: YouTube поменял что-то, upstream уже мог починить.
    UpdateExtractor,
    /// Нужен провайдер PO-токенов, иначе потолок — 360p.
    EnablePoToken,
    /// Нужны cookies залогиненного браузера.
    ProvideCookies,
    /// Подождать и повторить: лимит запросов или временный сбой.
    RetryAfter { seconds: u64 },
    /// Простой повтор имеет смысл прямо сейчас.
    RetryNow,
    /// Проблема на стороне пользователя, не у нас.
    FixLocally,
    /// Поставить недостающий инструмент и проверить ещё раз.
    InstallTool,
}

/// Какого инструмента не хватило.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Склейка, обрезка, встраивание субтитров, смена контейнера.
    Ffmpeg,
    /// Длительность для SponsorBlock. Идёт в комплекте с ffmpeg.
    Ffprobe,
    /// Без JS-рантайма YouTube отдаёт не все форматы.
    JsRuntime,
}

/// Классы отказа. Конечный список — в этом весь смысл: у каждого одна фраза (её знает окно) и одно действие.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Failure {
    /// Видео не существует или удалено.
    NotFound,
    /// Строка вообще не похожа на ссылку.
    InvalidUrl,
    /// Страница ответила HTTP-ошибкой — это не про извлекатель, а про адрес.
    HttpError { status: u16 },
    /// Приватное видео.
    Private,
    /// Только для участников канала.
    MembersOnly,
    /// Возрастное ограничение.
    AgeRestricted,
    /// Недоступно в стране. Список разрешённых, если YouTube его сообщил.
    GeoBlocked { countries: Vec<String> },
    /// Требуется вход в аккаунт.
    LoginRequired,
    /// YouTube требует пройти капчу.
    Captcha,
    /// Сессия или IP ограничены по частоте запросов.
    RateLimited,
    /// YouTube подозревает автоматизацию.
    BotCheck,
    /// Клиенту отдают только SABR — прямых ссылок нет.
    SabrOnly,
    /// Без токена происхождения форматы не выдаются.
    PoTokenRequired,
    /// Контент под DRM. Не решается ничем.
    Drm,
    /// Трансляция ещё не началась.
    LiveNotStarted,
    /// Эфир кончился, а записи нет: «This live stream recording is not available.»
    LiveNoRecording,
    /// Ссылка обрезана: id короче 11 знаков или остался один `watch?feature=…`. yt-dlp узнаёт
    /// обрезанный id только в `watch?v=<id>` без хвоста, остальные формы ловит with_url_context.
    TruncatedUrl,
    /// Сеть недоступна.
    Network,
    /// Такого сайта нет: имя из ссылки не находится, а связь есть (engine::site_missing).
    SiteNotFound,
    /// Сайт не поддерживается.
    UnsupportedSite,
    /// Экстрактор отстал от сайта — типичный повод обновиться.
    ExtractorOutdated,
    /// Не хватает места на диске. `in_output` — место кончилось при переносе
    /// готового файла в папку сохранения (MoveFiles), а не во временной папке
    /// задания на системном диске: только тогда помогает другой диск («Выбрать другой диск»).
    NoDiskSpace { in_output: bool },
    /// Не опознали. Показываем как есть, но не притворяемся, что поняли.
    Unrecognized { detail: String },
    /// Отрезок вышел пустым или вне видео. yt-dlp тут не ошибался (код 0) —
    /// это мы проверили файл. Повтор дал бы тот же пустой файл.
    ClipEmpty,
    /// Сбой на этом компьютере, а не у yt-dlp и не у сайта: yt-dlp не запустился,
    /// не создалась временная папка, файла нет после успешного выхода.
    LocalError { detail: String },
    /// Ссылка на плейлист или канал. Не путать с «нет форматов»: это SabrOnly и установка
    /// провайдера токенов впустую.
    Playlist { count: Option<u64> },
    /// Канал или его вкладка: id плейлиста — сам канал (is_channel). Без обрезки пробы
    /// yt-dlp листает все вкладки (40 страниц, 15–20 с).
    Channel,
    /// Нет ffmpeg, ffprobe или JS-рантайма.
    MissingTool { tool: ToolKind },
    /// Выбранного формата больше нет: сайт поменял список со времени пробы.
    FormatUnavailable,
    /// В папку нельзя писать (права, TCC на macOS, только для чтения).
    FolderNotWritable,
    /// Сайт не ответил за 90 с.
    Timeout,
    /// Не скачались субтитры — и из-за них yt-dlp бросил всё видео.
    SubtitlesFailed,
    /// yt-dlp прочитал ссылку (код 0), но скачивать нечего: ни одного формата, а прямая
    /// ссылка — не медиа (octet-stream, ext unknown_video). Повтор даёт то же. У YouTube
    /// ноль форматов — SABR, не это.
    NoFormats,
    /// Папки сохранения больше нет: диск отключён, папку перенесли или переименовали.
    FolderMissing,
    /// Конвертация в HEVC (convert.rs) не удалась: кодировщик отказал или нет аппаратного.
    /// Скачанное цело, но перекодировать его нечем — повтор дал бы то же; форма под
    /// карточкой, и другой кодек того же качества можно выбрать сразу.
    ConversionFailed { detail: String },
}

impl Failure {
    /// Ровно одно предлагаемое действие.
    pub fn recovery(&self) -> Recovery {
        match self {
            Failure::NotFound
            | Failure::InvalidUrl
            | Failure::Private
            | Failure::MembersOnly
            | Failure::Drm
            | Failure::SiteNotFound
            | Failure::UnsupportedSite
            | Failure::TruncatedUrl
            | Failure::LiveNoRecording => Recovery::Impossible,

            Failure::GeoBlocked { .. } => Recovery::Impossible,
            // Плейлист не ошибка, но и повтор ничего не даст: нужна ссылка на видео.
            Failure::Playlist { .. } | Failure::Channel => Recovery::Impossible,

            Failure::AgeRestricted | Failure::LoginRequired => Recovery::ProvideCookies,

            // yt-dlp относит капчу к неустранимым на стороне клиента: помогает другой адрес или пауза.
            Failure::Captcha => Recovery::RetryAfter { seconds: 1800 },
            // А «вы бот» бывает и разовым: та же ссылка читается через несколько секунд.
            Failure::BotCheck => Recovery::RetryNow,
            Failure::RateLimited => Recovery::RetryAfter { seconds: 600 },

            Failure::SabrOnly | Failure::PoTokenRequired => Recovery::EnablePoToken,
            Failure::ExtractorOutdated => Recovery::UpdateExtractor,

            Failure::LiveNotStarted => Recovery::RetryAfter { seconds: 300 },
            Failure::Network | Failure::Timeout => Recovery::RetryNow,
            // 5xx — на стороне сайта, подождать имеет смысл; 4xx — нет.
            Failure::HttpError { status } if *status >= 500 => Recovery::RetryAfter { seconds: 60 },
            Failure::HttpError { .. } => Recovery::Impossible,
            Failure::NoDiskSpace { .. } | Failure::FolderNotWritable | Failure::FolderMissing => Recovery::FixLocally,
            // Другой отрезок выбирают в форме — повтор того же бессмыслен.
            Failure::ClipEmpty => Recovery::Impossible,
            // Код 0 и ноль форматов — тот же ответ при любом повторе.
            Failure::NoFormats => Recovery::Impossible,
            Failure::ConversionFailed { .. } => Recovery::Impossible,
            Failure::LocalError { .. } => Recovery::RetryNow,
            Failure::MissingTool { .. } => Recovery::InstallTool,
            Failure::FormatUnavailable => Recovery::RetryNow,
            Failure::SubtitlesFailed => Recovery::RetryNow,
            // Честно: мы не знаем причину. Предлагаем повтор, а не выдуманное лечение.
            Failure::Unrecognized { .. } => Recovery::RetryNow,
        }
    }
}

/// Отказ вместе с очищенным техническим текстом.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub failure: Failure,
    pub detail: String,
}

impl Failed {
    pub fn new(failure: Failure, detail: impl Into<String>) -> Self {
        Self { failure, detail: scrub(&detail.into()) }
    }

    /// Классифицировать вывод yt-dlp и сохранить очищенные строки ERROR.
    pub fn from_output(output: &str) -> Self {
        Self { failure: Failure::classify(output), detail: technical_detail(output) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn сериализация_совпадает_с_контрактом() {
        // contract.ts: { kind: "missing_tool"; tool: "ffmpeg" | "ffprobe" | "js_runtime" } и т.д.
        let v = serde_json::to_value(Failure::MissingTool { tool: ToolKind::JsRuntime }).unwrap();
        assert_eq!(v, json!({"kind": "missing_tool", "tool": "js_runtime"}));
        let v = serde_json::to_value(Failure::Playlist { count: None }).unwrap();
        assert_eq!(v, json!({"kind": "playlist", "count": null}));
        let v = serde_json::to_value(Failure::Unrecognized { detail: "x".into() }).unwrap();
        assert_eq!(v, json!({"kind": "unrecognized", "detail": "x"}));
        let v = serde_json::to_value(Failure::NotFound).unwrap();
        assert_eq!(v, json!({"kind": "not_found"}));
        // contract.ts: { kind: "site_not_found" }
        let v = serde_json::to_value(Failure::SiteNotFound).unwrap();
        assert_eq!(v, json!({"kind": "site_not_found"}));
        // contract.ts: truncated_url, live_no_recording, channel
        assert_eq!(serde_json::to_value(Failure::TruncatedUrl).unwrap(), json!({"kind": "truncated_url"}));
        assert_eq!(serde_json::to_value(Failure::LiveNoRecording).unwrap(), json!({"kind": "live_no_recording"}));
        assert_eq!(serde_json::to_value(Failure::Channel).unwrap(), json!({"kind": "channel"}));
        // contract.ts: conversion_failed
        let v = serde_json::to_value(Failure::ConversionFailed { detail: "x".into() }).unwrap();
        assert_eq!(v, json!({"kind": "conversion_failed", "detail": "x"}));
        let v = serde_json::to_value(Recovery::InstallTool).unwrap();
        assert_eq!(v, json!({"action": "install_tool"}));
    }
}
