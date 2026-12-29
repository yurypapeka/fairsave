//! Класс отказа по выводу yt-dlp — по его настоящим строкам.

use super::detail::{first_error_line, map_urls};
use super::failure::{Failure, ToolKind};

impl Failure {
    /// Опознать причину по выводу yt-dlp.
    ///
    /// Порядок проверок важен: более специфичные признаки идут раньше общих,
    /// иначе «sign in» перехватит и бот-проверку, и возрастной гейт, а
    /// «does not exist» из предупреждения про ffmpeg — отсутствие видео.
    pub fn classify(output: &str) -> Self {
        let said = without_links(output);
        // YouTube пишет «Sign in to confirm you’re not a bot» с типографским
        // апострофом U+2019 (19 из 21 строк в задачах yt-dlp) — приводим к ASCII,
        // иначе бот-проверка уходила во «вход в аккаунт».
        let low = said.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");

        let has = |needle: &str| low.contains(needle);
        let net = is_network(&low);

        // --- сначала то, что нельзя перепутать ---
        if has("drm") && (has("protected") || has("encrypted")) {
            return Failure::Drm;
        }
        if has("no space left") || has("not enough space") || has("errno 28") {
            return Failure::NoDiskSpace { in_output: false };
        }
        // До NotFound: «ffmpeg-location … does not exist!» содержит «does not exist».
        // «m3u8 download detected but ffmpeg could not be found» — HLS и трансляции.
        if has("ffmpeg is not installed")
            || has("ffmpeg not found")
            || has("ffmpeg could not be found")
            || (has("ffmpeg-location") && has("does not exist"))
        {
            return Failure::MissingTool { tool: ToolKind::Ffmpeg };
        }
        if has("ffprobe not found") {
            return Failure::MissingTool { tool: ToolKind::Ffprobe };
        }
        if has("no supported javascript runtime could be found") || has("deno executable not found") {
            return Failure::MissingTool { tool: ToolKind::JsRuntime };
        }
        // До UnsupportedSite и InvalidUrl: «Did you forget to quote the URL?» в окне —
        // обрывок ссылки без `v=`.
        if has("incomplete youtube id") || has("looks truncated") || has("did you forget to quote the url") {
            return Failure::TruncatedUrl;
        }
        if has("unsupported url") || has("no suitable extractor") {
            return Failure::UnsupportedSite;
        }
        if has("is not a valid url") || has("invalid url") || has("file:// urls are disabled") {
            return Failure::InvalidUrl;
        }
        // yt-dlp пишет только в наш кэш, папка сохранения ни при чём. EPERM отдаёт и сетевой фильтр
        // macOS на connect(): «Failed to establish a new connection: [Errno 1] Operation not
        // permitted» — внутри обёртки соединения это сеть.
        if (has("permission denied") || has("operation not permitted") || has("read-only file system")) && !net {
            return Failure::LocalError { detail: first_error_line(output) };
        }
        // Субтитры: yt-dlp по умолчанию бросает из-за них ВСЁ видео (YoutubeDL._write_subtitles);
        // лечится повтором без них, если дело не в сети целиком.
        if has("unable to download video subtitles") {
            return if net { Failure::Network } else { Failure::SubtitlesFailed };
        }
        // Битые субтитры: до загрузки ffmpeg только переводит их в WebVTT
        if has("error: preprocessing: ") && !has("sponsorblock") {
            return Failure::SubtitlesFailed;
        }
        if has("requested format is not available") || has("requested format not available") {
            return Failure::FormatUnavailable;
        }
        // 403 на САМИХ ДАННЫХ — ссылки на поток протухли, лечится только обновлением
        // извлекателя (PO-токен не помогает). Различать по контексту:
        //   «unable to download video data: HTTP Error 403» — протух извлекатель
        //   «Unable to download webpage: HTTP Error 403»     — реальный отказ
        // При обрезке качает ffmpeg: «HTTP error 403 Forbidden», «Server returned 403 Forbidden».
        if has("download video data")
            || has("fragment")
            || has("giving up after")
            || has("server returned 403 forbidden")
            || has("http error 403 forbidden")
            // Итог ffmpeg при обрезке: код 8 у ЛЮБОЙ HTTP-ошибки; настоящий код — в строке
            // «HTTP error 503 …» (parse_http_status), нет строки — считаем 403.
            || has("ffmpeg exited with code 8")
        {
            // Те же слова печатает обрыв сети («Giving up after 10 retries»); 429 и 5xx —
            // тоже не извлекатель.
            if net {
                return Failure::Network;
            }
            match parse_http_status(&said) {
                Some(429) => return Failure::RateLimited,
                Some(status) if status >= 500 => return Failure::HttpError { status },
                _ => return Failure::ExtractorOutdated,
            }
        }

        // HTTP-ошибка самой страницы.
        if let Some(status) = parse_http_status(&said) {
            return match status {
                404 | 410 => Failure::NotFound,
                // 429 — «слишком много запросов» по определению: ждать, а не сдаваться.
                429 => Failure::RateLimited,
                _ => Failure::HttpError { status },
            };
        }

        // --- сетевые проблемы: до всего остального, иначе примем их за отказ сайта ---
        if net {
            return Failure::Network;
        }

        // --- бот-проверка: частный случай «sign in», должен идти раньше него ---
        if has("confirm you're not a bot") || has("confirm you are not a bot") {
            return Failure::BotCheck;
        }
        // yt-dlp формулирует так: «...has been rate-limited by YouTube...»
        if has("rate-limited") || has("this content isn't available, try again later") {
            return Failure::RateLimited;
        }
        if has("captcha") {
            return Failure::Captcha;
        }

        // --- доступ к конкретному видео ---
        if has("private video") || has("this video is private") {
            return Failure::Private;
        }
        if has("members-only") || has("join this channel") {
            return Failure::MembersOnly;
        }
        // Формулировки возрастного гейта — из AGE_GATE_REASONS в исходниках
        if has("confirm your age")
            || has("age-restricted")
            || has("inappropriate")
            || has("age_verification_required")
            || has("age_check_required")
        {
            return Failure::AgeRestricted;
        }
        // У других сайтов GeoRestrictedError — «…due to geo restriction»: «restricted» в нём нет.
        if has("not made this video available in your country")
            || has("geo") && (has("restricted") || has("restriction"))
        {
            return Failure::GeoBlocked { countries: parse_countries(&said) };
        }
        // Причина самого YouTube (playabilityStatus.reason) у кончившегося эфира без записи
        if has("live stream recording is not available") {
            return Failure::LiveNoRecording;
        }
        if has("video unavailable") || has("video is unavailable") || has("does not exist") || has("has been removed") {
            return Failure::NotFound;
        }
        if has("live event will begin") || has("premieres in") || has("live_stream_offline") {
            return Failure::LiveNotStarted;
        }

        // --- механика извлечения: то, что чинится обновлением или токеном ---
        if has("po token") || has("po_token") {
            return Failure::PoTokenRequired;
        }
        if has("forcing sabr streaming") || has("sabr-only") || has("only images are available") || has("missing a url")
        {
            return Failure::SabrOnly;
        }
        // Vimeo: «only works when logged-in». Прочие сайты — raise_login_required() и
        // подсказка _login_hint (--cookies); бот-проверка, возраст, приватность и гео с той же
        // подсказкой опознаны выше.
        if has("sign in")
            || has("only works when logged-in")
            || has("only available for registered users")
            || has("to provide account credentials")
            || has("--cookies")
        {
            return Failure::LoginRequired;
        }
        if has("failed to extract any player response")
            || has("unable to extract")
            || has("cannot identify player")
            || has("unable to find video id")
        {
            return Failure::ExtractorOutdated;
        }

        Failure::Unrecognized { detail: first_error_line(output) }
    }
}

/// Вывод без ссылок и id видео: их слова решали бы за yt-dlp (`…/how-to-play-drm-protected-video` —
/// «Защищено DRM»). Строка — «ERROR: [извлекатель] id: …»; у generic id — хвост ссылки, в нём
/// бывают пробелы, у прочих фраза с пробелом — уже само сообщение.
fn without_links(output: &str) -> String {
    let clean = |line: &str| -> String {
        let line = map_urls(line, |url| url.split_inclusive("://").next().unwrap_or("").to_owned());
        let Some((head, rest)) = line.split_once("] ").filter(|(head, _)| head.contains('[')) else {
            return line;
        };
        match rest.split_once(": ") {
            Some((id, message)) if head.ends_with("[generic") || !id.contains(' ') => format!("{head}] {message}"),
            _ => line,
        }
    };
    output.lines().map(clean).collect::<Vec<_>>().join("\n")
}

fn is_network(low: &str) -> bool {
    let has = |n: &str| low.contains(n);
    has("unable to resolve host")
        || has("failed to resolve")                      // Python/macOS
        || has("nodename nor servname provided")         // getaddrinfo на macOS
        || has("name or service not known")              // glibc
        || has("temporary failure in name resolution")   // glibc, временный сбой
        || has("connection refused")
        || has("network is unreachable")
        || has("connection timed out")
        // urllib3: «Connection to 192.0.2.1 timed out. (connect timeout=20.0)» — «connection timed out» не совпадает.
        || has("connect timeout=")
        || has("read timed out")
        || has("transporterror")
        // Обёртка urllib3 NewConnectionError одна на все системы, текст внутри системный:
        // «[Errno 61] Connection refused» (macOS), «[WinError 10061] …» (Windows).
        || has("failed to establish a new connection")
        // Обрыв ПОСРЕДИ передачи (Wi-Fi, VPN, сон, RST от CDN): urllib3 «Connection aborted.»,
        // «Connection broken: …»; http.client «65536 bytes read, 337920 more expected».
        // Иначе «giving up after» уходит в ExtractorOutdated. Имя класса — для Windows (WinError 10054).
        || has("connection reset")
        || has("connectionreseterror")
        || has("connection aborted")
        || has("connection broken")
        || (has(" bytes read, ") && has(" more expected"))
        // ffmpeg (обрезка): «Connection to tcp://host:443 failed: <системный текст>», у BtbN
        // для Windows — «Error number -107 occurred». Печатается, только когда не ответил
        // ни один адрес, — с 403 не смешается.
        || low.lines().any(|l| l.contains("connection to tcp://") && l.contains(" failed"))
}

/// Разрешённые страны из гео-блока: yt-dlp печатает их полными именами («This video is
/// available in United States, Canada.»). Имена с запятой внутри («Korea, Republic of»)
/// склеиваются обратно; список длиннее 20 бесполезен — тогда он пуст.
fn parse_countries(output: &str) -> Vec<String> {
    const MARK: &str = "This video is available in ";
    // Вторые половины имён с запятой из таблицы ISO3166Utils yt-dlp
    const TAILS: &[&str] = &[
        "Plurinational State of",
        "Sint Eustatius and Saba",
        "the Democratic Republic of the",
        "Islamic Republic of",
        "Republic of",
        "the Former Yugoslav Republic of",
        "Federated States of",
        "State of",
        "Ascension and Tristan da Cunha",
        "Province of China",
        "United Republic of",
        "Bolivarian Republic of",
        "British",
        "U.S.",
    ];
    let Some(line) = output.lines().find_map(|l| l.split_once(MARK).map(|(_, rest)| rest.trim())) else {
        return Vec::new();
    };
    // Точку в конце ставит yt-dlp; у «Virgin Islands, U.S.» их две.
    let line = line.strip_suffix('.').unwrap_or(line);
    let mut out: Vec<String> = Vec::new();
    for part in line.split(", ").map(str::trim).filter(|p| !p.is_empty()) {
        match out.last_mut() {
            Some(prev) if TAILS.contains(&part) => {
                prev.push_str(", ");
                prev.push_str(part);
            }
            _ => out.push(part.to_owned()),
        }
    }
    if out.len() > 20 {
        return Vec::new();
    }
    out
}

/// Вытащить код HTTP из сообщения: «HTTP Error 404: Not Found» (urllib) или,
/// если такой нет, «HTTP error 503 Service Unavailable» (ffmpeg при обрезке, http.c).
/// Строка urllib — первой: при обрезке она означает, что и сама страница ответила
/// ошибкой при повторном извлечении, а это важнее отказа ссылки на поток.
fn parse_http_status(output: &str) -> Option<u16> {
    let status_after = |mark: &str| -> Option<u16> {
        let idx = output.find(mark)?;
        output[idx + mark.len()..].split(|c: char| !c.is_ascii_digit()).find(|s| !s.is_empty())?.parse().ok()
    };
    status_after("HTTP Error ").or_else(|| status_after("HTTP error "))
}

impl Failure {
    /// Уточнить класс тем, чего в выводе нет: был ли у yt-dlp JS-рантайм.
    ///
    /// Без рантайма клиенты, которым нужен JS (web_embedded и tv_downgraded: детский контент,
    /// возрастной гейт), не решают задачу n, и yt-dlp пишет только «ERROR: [youtube] <id>:
    /// The page needs to be reloaded.» — «n challenge solving failed» гасит --no-warnings.
    /// Сама строка о рантайме молчит, решает контекст: deno не передавали — «нет Deno»,
    /// и движок ставит его как починку.
    ///
    /// Возрастной гейт YouTube без рантайма — тоже «нет Deno»: строка («Sign in to confirm
    /// your age») с Deno и без него одна, а исход разный; Deno ставится, и после одного
    /// повтора честный отказ остаётся честным.
    pub fn with_js_context(self, output: &str, js_runtime_passed: bool) -> Self {
        let low = output.to_lowercase();
        let challenge = low.contains("the page needs to be reloaded") || low.contains("n challenge solving failed");
        let youtube = || output.lines().any(|l| error_extractor(l) == Some("youtube"));
        match self {
            Failure::Unrecognized { .. } if challenge && !js_runtime_passed => {
                Failure::MissingTool { tool: ToolKind::JsRuntime }
            }
            Failure::AgeRestricted if !js_runtime_passed && youtube() => {
                Failure::MissingTool { tool: ToolKind::JsRuntime }
            }
            other => other,
        }
    }

    /// Уточнить класс самой ссылкой: yt-dlp узнаёт обрезанный id только в `watch?v=<id>`
    /// без хвоста; youtu.be, `&t=`, m.youtube.com дают «Unsupported URL», shorts — 404.
    pub fn with_url_context(self, url: &str) -> Self {
        match self {
            Failure::UnsupportedSite | Failure::NotFound if youtube_short_id(url).is_some() => Failure::TruncatedUrl,
            other => other,
        }
    }

    /// Уточнить класс тем, что это проба, а не скачивание.
    ///
    /// Проба не передаёт `-f`, поэтому «Requested format is not available» значит «нет ни
    /// одного формата с картинкой или звуком» (одни раскадровки), а не «формат пропал». У YouTube
    /// это SABR без PO-токена; предупреждение «Only images are available» гасит --no-warnings,
    /// остаётся тег извлекателя в ERROR. `--ignore-no-formats-error` не выход: он прячет в
    /// предупреждения и бот-проверку, и возрастной гейт.
    /// Ограничение: видео целиком под DRM даёт ту же строку — провайдер поставится и не поможет.
    pub fn at_probe(self, output: &str) -> Self {
        match self {
            Failure::FormatUnavailable => {
                let youtube = output
                    .lines()
                    .filter(|l| l.to_lowercase().contains("requested format is not available"))
                    .any(|l| error_extractor(l) == Some("youtube"));
                if youtube {
                    Failure::SabrOnly
                } else {
                    Failure::Unrecognized { detail: "no downloadable formats".into() }
                }
            }
            other => other,
        }
    }
}

/// Id видео YouTube из ссылки, если он короче 11 знаков, — ссылка обрезана. У YouTube
/// id всегда 11 знаков из [0-9A-Za-z_-]: длиннее yt-dlp обрезает сам (`?v=aqz-KE-bpKQ1` —
/// то же видео), пустой `watch?v=` — лента «recommended» (Playlist с нулём видео).
fn youtube_short_id(url: &str) -> Option<String> {
    let u = reqwest::Url::parse(url).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let mut path = u.path_segments()?;
    let id = match host {
        "youtu.be" => path.next()?.to_owned(),
        "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtube-nocookie.com" => match path.next()? {
            "watch" => u.query_pairs().find(|(k, _)| k == "v")?.1.into_owned(),
            "shorts" | "live" | "embed" | "v" | "e" => path.next()?.to_owned(),
            _ => return None,
        },
        _ => return None,
    };
    let short = (1..11).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    short.then_some(id)
}

/// Тег извлекателя строки ERROR: «ERROR: [youtube] id: …» → «youtube».
fn error_extractor(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("ERROR:")?.trim_start().strip_prefix('[')?;
    rest.split_once(']').map(|(tag, _)| tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::*;

    #[test]
    fn классификация_настоящих_строк_вывода() {
        let cases: Vec<(&str, &str, Failure)> = vec![
            // Реальная строка клиента web
            ("опознаёт только картинки", "WARNING: Only images are available for download. use --list-formats to see them", Failure::SabrOnly),
            // Настоящая строка из yt-dlp#12762: апостроф U+2019
            // Здесь есть и «sign in», и бот-проверка — должна победить вторая
            ("бот проверка не путается со входом #1", "ERROR: [youtube] 5oKpoqmUj64: Sign in to confirm you\u{2019}re not a bot. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies. Also see  https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies  for tips on effectively exporting YouTube cookies", Failure::BotCheck),
            // Две из 21 строки в задачах — с ASCII-апострофом; тоже бот-проверка
            ("бот проверка не путается со входом #2", "ERROR: [youtube] abc: Sign in to confirm you're not a bot", Failure::BotCheck),
            ("опознаёт ограничение частоты", "ERROR: [youtube] abc: This content isn't available, try again later. \
                   The current session has been rate-limited by YouTube.", Failure::RateLimited),
            ("опознаёт возрастной гейт #1", "ERROR: Sign in to confirm your age. This video may be inappropriate for some users.", Failure::AgeRestricted),
            ("опознаёт возрастной гейт #2", "ERROR: playabilityStatus: AGE_VERIFICATION_REQUIRED", Failure::AgeRestricted),
            ("drm признаётся безнадёжным", "ERROR: This video is DRM protected", Failure::Drm),
            // Настоящая строка: проба прошла, скачивание пресета упало
            ("drm vimeo при скачивании", "ERROR: This format is DRM protected; Try selecting another format with --format or add --check-formats to automatically fallback to the next best format", Failure::Drm),
            ("устаревший экстрактор ведёт к обновлению", "ERROR: [youtube] abc: Failed to extract any player response", Failure::ExtractorOutdated),
            // Настоящий вывод yt-dlp 2026.08.19, пойман на живом запросе
            ("реальная формулировка недоступного видео", "ERROR: [youtube] zzzzzzzzzzz: This video is unavailable", Failure::NotFound),
            // Обе строки — живые ответы на настоящие id
            ("удалённое и приватное видео #1", "ERROR: [youtube] 6SJNVb0GnPI: This video has been removed for violating YouTube's policy on hate speech. Learn more about combating hate speech in your country.", Failure::NotFound),
            ("удалённое и приватное видео #2", "ERROR: [youtube] yZIXLfi8CZQ: Private video", Failure::Private),
            ("http 404 не ведёт к совету обновиться", "ERROR: [generic] 123: Unable to download webpage: \
                   HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)", Failure::NotFound),
            // Реальный вывод yt-dlp 2026.07.04; PO-токен не помогает
            ("протухший извлекатель не выдаётся за отказ в доступе", "ERROR: unable to download video data: HTTP Error 403: Forbidden", Failure::ExtractorOutdated),
            // А вот это — настоящий отказ, обновление не поможет
            ("отказ в доступе к странице не путается с протухшим извлекателем", "ERROR: Unable to download webpage: HTTP Error 403: Forbidden", Failure::HttpError { status: 403 }),
            ("серверная ошибка отличается от клиентской #1", "ERROR: Unable to download: HTTP Error 503: Service Unavailable", Failure::HttpError { status: 503 }),
            ("серверная ошибка отличается от клиентской #2", "ERROR: Unable to download: HTTP Error 403: Forbidden", Failure::HttpError { status: 403 }),
            ("ответ 401 vimeo это отказ в доступе", "ERROR: [vimeo] 1084537: Unable to download webpage: HTTP Error 401: Unauthorized (caused by <HTTPError 401: Unauthorized>)", Failure::HttpError { status: 401 }),
            // Настоящая строка: вместо .srt сайт отдал не субтитры
            ("битые субтитры", "ERROR: Preprocessing: Error opening input files: Invalid data found when processing input", Failure::SubtitlesFailed),
            // Настоящая строка (API SponsorBlock)
            ("ответ 429 это ограничение частоты а не безнадёжность", "ERROR: Preprocessing: Unable to communicate with SponsorBlock API: HTTP Error 429: Too Many Requests", Failure::RateLimited),
            // Настоящий вывод, пойманный на macOS
            ("сбой dns опознаётся на обеих платформах #1", "ERROR: [generic] v: Unable to download webpage: HTTPSConnection(host='x.com', \
                   port=443): Failed to resolve 'x.com' ([Errno 8] nodename nor servname provided, \
                   or not known) (caused by TransportError(...))", Failure::Network),
            // Формулировка glibc — на Windows и Linux будет другая
            ("сбой dns опознаётся на обеих платформах #2", "ERROR: Unable to download webpage: <urlopen error [Errno -3] \
                     Temporary failure in name resolution>", Failure::Network),
            // Настоящая строка (заблокированный адрес, 80 с ожидания)
            ("таймаут соединения urllib3 это сеть", "ERROR: Preprocessing: Unable to communicate with SponsorBlock API: (<HTTPConnection(host='192.0.2.1', port=80) at 0x10dc8c770>, 'Connection to 192.0.2.1 timed out. (connect timeout=20.0)')", Failure::Network),
            // Настоящие строки: с --abort-on-error (печатается дважды) и при обрезке
            ("склейка без ffmpeg это недостающий инструмент #1", "ERROR: You have requested merging of multiple formats but ffmpeg is not installed. Aborting due to --abort-on-error", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            ("склейка без ffmpeg это недостающий инструмент #2", "ERROR: You have requested downloading the video partially, but ffmpeg is not installed. Aborting", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            ("склейка без ffmpeg это недостающий инструмент #3", "ERROR: Postprocessing: ffmpeg not found. Please install or provide the path using --ffmpeg-location", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            // «does not exist» — признак NotFound
            ("устаревший путь ffmpeg не выдаётся за удалённое видео #1", "WARNING: ffmpeg-location /Applications/FairSave.app/Contents/Resources/ffmpeg does not exist! Continuing without ffmpeg\n\
                   ERROR: You have requested downloading the video partially, but ffmpeg is not installed. Aborting", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            ("устаревший путь ffmpeg не выдаётся за удалённое видео #2", "WARNING: ffmpeg-location /nonexistent/ffmpeg does not exist! Continuing without ffmpeg", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            ("sponsorblock без ffprobe", "ERROR: Postprocessing: Unable to determine video duration: ffprobe not found. Please install or provide the path using --ffmpeg-location", Failure::MissingTool { tool: ToolKind::Ffprobe }),
            ("нет js рантайма #1", "WARNING: [youtube] No supported JavaScript runtime could be found. Only deno is enabled by default; to use another runtime add  --js-runtimes RUNTIME[:PATH]  to your command/config. YouTube extraction without a JS runtime has been deprecated, and some formats may be missing. See  https://github.com/yt-dlp/yt-dlp/wiki/EJS  for details on installing one", Failure::MissingTool { tool: ToolKind::JsRuntime }),
            ("нет js рантайма #2", "[debug] [youtube] [pot:bgutil:script-deno] Deno executable not found. Please ensure Deno is installed and available in PATH or passed to yt-dlp with --js-runtimes.", Failure::MissingTool { tool: ToolKind::JsRuntime }),
            // Живая строка: старый круглосуточный эфир Lofi Girl
            ("кончившийся эфир без записи", "ERROR: [youtube] jfKfPfyJRdk: This live stream recording is not available.", Failure::LiveNoRecording),
            // Настоящие строки stderr при обрезке: итог «ffmpeg exited with code 8»
            ("отказ 403 у ffmpeg при обрезке ведёт к обновлению #1", "[http @ 0x7956c4c000] HTTP error 403 Forbidden\n\
                   [in#0 @ 0x7956c44000] Error opening input: Server returned 403 Forbidden (access denied)\n\
                   Error opening input files: Server returned 403 Forbidden (access denied)\n\n\n\
                   ERROR: ffmpeg exited with code 8", Failure::ExtractorOutdated),
            // Одна последняя строка без контекста — тот же диагноз
            ("отказ 403 у ffmpeg при обрезке ведёт к обновлению #2", "ERROR: ffmpeg exited with code 8", Failure::ExtractorOutdated),
            // Настоящий stderr yt-dlp 2026.08.19: трансляция m3u8, ffmpeg не найден.
            ("hls без ffmpeg это недостающий ffmpeg", "ERROR: m3u8 download detected but ffmpeg could not be found. Please install", Failure::MissingTool { tool: ToolKind::Ffmpeg }),
            ("пропавший формат ведёт к новой пробе", "ERROR: [youtube] aqz-KE-bpKQ: Requested format is not available. Use --list-formats for a list of available formats", Failure::FormatUnavailable),
            ("vimeo требует входа", "ERROR: [vimeo] 76979871: The web client only works when logged-in. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (vimeo) to provide account credentials. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies", Failure::LoginRequired),
        ];
        for (label, out, want) in cases {
            assert_eq!(Failure::classify(out), want, "{label}");
        }
    }

    #[test]
    fn действие_по_классу() {
        let cases: Vec<(Failure, Recovery)> = vec![
            (Failure::Captcha, Recovery::RetryAfter { seconds: 1800 }),
            (Failure::BotCheck, Recovery::RetryNow),
            (Failure::RateLimited, Recovery::RetryAfter { seconds: 600 }),
            (Failure::Drm, Recovery::Impossible),
            (Failure::ExtractorOutdated, Recovery::UpdateExtractor),
            (Failure::HttpError { status: 403 }, Recovery::Impossible),
            (Failure::HttpError { status: 503 }, Recovery::RetryAfter { seconds: 60 }),
            (Failure::MissingTool { tool: ToolKind::Ffmpeg }, Recovery::InstallTool),
            (Failure::LiveNoRecording, Recovery::Impossible),
            (Failure::FormatUnavailable, Recovery::RetryNow),
            (Failure::LoginRequired, Recovery::ProvideCookies),
        ];
        for (failure, want) in cases {
            assert_eq!(failure.recovery(), want, "{failure:?}");
        }
    }

    /// Строки взяты из реального вывода yt-dlp и из его исходников.
    #[test]
    fn опознаёт_sabr() {
        let out = "WARNING: Some web_safari client https formats have been skipped as they are \
                   missing a URL. YouTube is forcing SABR streaming for this client.";
        assert_eq!(Failure::classify(out), Failure::SabrOnly);
        assert_eq!(Failure::classify(out).recovery(), Recovery::EnablePoToken);
    }

    #[test]
    fn опознаёт_гео_блок_со_странами() {
        // Формат YoutubeDL.py: полные имена через ISO3166Utils.short2full, своя строка
        let out = "ERROR: [youtube] aqz-KE-bpKQ: The uploader has not made this video available in your country\n\
                   This video is available in United States, Korea, Republic of, Virgin Islands, U.S..\n\
                   You might want to use a VPN or a proxy server (with --proxy) to workaround.";
        match Failure::classify(out) {
            Failure::GeoBlocked { countries } => {
                assert_eq!(countries, vec!["United States", "Korea, Republic of", "Virgin Islands, U.S."]);
            }
            other => panic!("ожидался гео-блок, получено {other:?}"),
        }
        // Без списка (YouTube его не сообщил) — пусто
        let bare = "ERROR: [youtube] x: The uploader has not made this video available in your country\n\
                    You might want to use a VPN or a proxy server (with --proxy) to workaround.";
        assert_eq!(Failure::classify(bare), Failure::GeoBlocked { countries: vec![] });
        // Общее сообщение GeoRestrictedError (extractor/common.py) у других сайтов
        let other_site =
            "ERROR: [bbc] p0abc123: This video is not available from your location due to geo restriction\n\
                          You might want to use a VPN or a proxy server (with --proxy) to workaround.";
        let f = Failure::classify(other_site);
        assert_eq!(f, Failure::GeoBlocked { countries: vec![] });
        assert_eq!(f.recovery(), Recovery::Impossible);
    }

    #[test]
    fn неопознанное_показывается_как_есть_без_выдумок() {
        let out = "ERROR: [youtube] abc: Совершенно новая ошибка, которой мы не знаем";
        match Failure::classify(out) {
            Failure::Unrecognized { detail } => {
                assert!(detail.contains("Совершенно новая"));
            }
            other => panic!("не должно было опознаться: {other:?}"),
        }
    }

    #[test]
    fn неопознанное_не_выдаёт_догадку_за_диагноз() {
        let f = Failure::classify("ERROR: нечто совершенно новое");
        assert_ne!(f.recovery(), Recovery::UpdateExtractor, "нельзя советовать обновление, не зная причины");
    }

    #[test]
    fn страница_просит_перезагрузки_без_deno_значит_нет_deno() {
        // Настоящий stderr yt-dlp 2026.08.19, клиенты web_embedded+tv_downgraded без рантайма;
        // с --no-warnings остаётся одна строка ERROR.
        let only_error = "ERROR: [youtube] aqz-KE-bpKQ: The page needs to be reloaded.";
        let with_warning = "WARNING: [youtube] aqz-KE-bpKQ: n challenge solving failed: Some formats may be missing. Ensure you have a supported JavaScript runtime and challenge solver script distribution installed. Review any warnings presented before this message. For more details, refer to  https://github.com/yt-dlp/yt-dlp/wiki/EJS\nERROR: [youtube] aqz-KE-bpKQ: The page needs to be reloaded.";
        for out in [only_error, with_warning] {
            // Сама строка о рантайме молчит: без контекста — честное «неопознанное»
            assert!(matches!(Failure::classify(out), Failure::Unrecognized { .. }), "{out}");
            // deno не передавали — это «нет Deno», и движок поставит его как починку
            let f = Failure::classify(out).with_js_context(out, false);
            assert_eq!(f, Failure::MissingTool { tool: ToolKind::JsRuntime });
            assert_eq!(f.recovery(), Recovery::InstallTool);
            // deno был — ставить нечего, класс не меняется
            assert!(matches!(Failure::classify(out).with_js_context(out, true), Failure::Unrecognized { .. }));
        }
        // Другие отказы контекст не трогает: приватное видео без deno — приватное
        let private = "ERROR: [youtube] yZIXLfi8CZQ: Private video";
        assert_eq!(Failure::classify(private).with_js_context(private, false), Failure::Private);
    }

    #[test]
    fn возрастной_гейт_youtube_без_deno_значит_нет_deno() {
        // Живая строка yt-dlp 2026.11.23: с Deno и без него одна, исход разный
        // (HtVdAasjOgU без Deno — она, с Deno читается)
        let out = "ERROR: [youtube] HtVdAasjOgU: Sign in to confirm your age. This video may be inappropriate for some users. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies. Also see  https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies  for tips on effectively exporting YouTube cookies";
        assert_eq!(Failure::classify(out), Failure::AgeRestricted);
        // Deno не передавали — движок поставит его и прочитает ещё раз
        let f = Failure::classify(out).with_js_context(out, false);
        assert_eq!(f, Failure::MissingTool { tool: ToolKind::JsRuntime });
        assert_eq!(f.recovery(), Recovery::InstallTool);
        // Deno был — гейт настоящий (6kLq3WMV1nU требует вход и с Deno): так и говорим
        assert_eq!(Failure::classify(out).with_js_context(out, true), Failure::AgeRestricted);
        // Без тега youtube Deno ни при чём: строка из исходников yt-dlp (опознаёт_возрастной_гейт)
        let bare = "ERROR: Sign in to confirm your age. This video may be inappropriate for some users.";
        assert_eq!(Failure::classify(bare).with_js_context(bare, false), Failure::AgeRestricted);
    }

    #[test]
    fn обрезанная_ссылка_youtube() {
        // Живые строки yt-dlp 2026.11.23: watch?v= с 10 знаками и ссылка без v=
        let id = "ERROR: [youtube:truncated_id] aqz-KE-bpK: Incomplete YouTube ID aqz-KE-bpK. URL https://www.youtube.com/watch?v=aqz-KE-bpK looks truncated.";
        let quote = "ERROR: [youtube:truncated_url] Did you forget to quote the URL? Remember that & is a meta character in most shells, so you want to put the URL in quotes, like  yt-dlp \"https://www.youtube.com/watch?feature=foo&v=YE7VzlLtp-4\"  or simply  yt-dlp YE7VzlLtp-4  .";
        assert_eq!(Failure::classify(id), Failure::TruncatedUrl);
        assert_eq!(Failure::classify(quote), Failure::TruncatedUrl);
        assert_eq!(Failure::TruncatedUrl.recovery(), Recovery::Impossible);
        // Другие формы ссылки с коротким id yt-dlp отдаёт generic: «Unsupported URL» и 404
        let unsupported = "ERROR: Unsupported URL: https://www.youtube.com/watch?v=aqz-KE-bpK&feature=youtu.be";
        assert_eq!(Failure::classify(unsupported), Failure::UnsupportedSite);
        assert_eq!(
            Failure::classify(unsupported).with_url_context("https://youtu.be/aqz-KE-bpK"),
            Failure::TruncatedUrl
        );
        let shorts = "ERROR: [generic] aqz-KE-bpK?cbrd=1: Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)";
        assert_eq!(Failure::classify(shorts), Failure::NotFound);
        assert_eq!(
            Failure::classify(shorts).with_url_context("https://www.youtube.com/shorts/aqz-KE-bpK"),
            Failure::TruncatedUrl
        );
        for url in [
            "https://www.youtube.com/watch?v=aqz-KE-bpK&t=10",
            "https://m.youtube.com/watch?v=aqz-KE-bpK",
            "https://www.youtube.com/watch?app=desktop&v=aqz-KE-bp",
        ] {
            assert_eq!(Failure::UnsupportedSite.with_url_context(url), Failure::TruncatedUrl, "{url}");
        }
        // Полный id не обрезан: несуществующее видео (живая строка) остаётся «не найдено»
        let gone = "ERROR: [youtube] xq9zR7nT0aB: This video is unavailable";
        assert_eq!(
            Failure::classify(gone).with_url_context("https://www.youtube.com/watch?v=xq9zR7nT0aB"),
            Failure::NotFound
        );
        // Чужой сайт — по-прежнему не поддерживается; сеть с обрезанной ссылкой — сеть
        assert_eq!(
            Failure::UnsupportedSite.with_url_context("https://example.com/watch?v=abc"),
            Failure::UnsupportedSite
        );
        assert_eq!(Failure::Network.with_url_context("https://youtu.be/aqz-KE-bpK"), Failure::Network);
    }

    #[test]
    fn короткий_id_youtube_по_форме_ссылки() {
        assert_eq!(youtube_short_id("https://youtu.be/aqz-KE-bpK").as_deref(), Some("aqz-KE-bpK"));
        assert_eq!(youtube_short_id("https://www.youtube.com/shorts/K2xfwaOzMu").as_deref(), Some("K2xfwaOzMu"));
        assert_eq!(youtube_short_id("https://www.youtube.com/live/jfKfPfyJR").as_deref(), Some("jfKfPfyJR"));
        assert_eq!(youtube_short_id("https://music.youtube.com/watch?v=abc").as_deref(), Some("abc"));
        // 11 знаков, длиннее (yt-dlp берёт первые 11), пусто, не видео, не YouTube — не обрезано
        for url in [
            "https://youtu.be/aqz-KE-bpKQ?si=abc",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ1",
            "https://www.youtube.com/watch?v=",
            "https://www.youtube.com/@BlenderOfficial",
            "https://www.youtube.com/playlist?list=PLwclSMR0kf70IL1wXYjBl2LVjmTaYq6CV",
            "https://vimeo.com/76979871",
            "not a url",
        ] {
            assert_eq!(youtube_short_id(url), None, "{url}");
        }
    }

    #[test]
    fn обрыв_сети_посреди_скачивания_это_сеть_а_не_протухший_извлекатель() {
        // Настоящие строки stderr yt-dlp 2026.08.19 (недоступный адрес): «giving up after» —
        // сеть, а не извлекатель.
        for s in [
            "ERROR: [download] Got error: HTTPConnection(host='nonexistent-host.invalid', port=80): Failed to resolve 'nonexistent-host.invalid' ([Errno 8] nodename nor servname provided, or not known). Giving up after 10 retries",
            "ERROR: [download] Got error: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused. Giving up after 10 retries",
        ] {
            let f = Failure::classify(s);
            assert_eq!(f, Failure::Network, "на строке: {s}");
            assert_eq!(f.recovery(), Recovery::RetryNow);
        }
        // 429 и 5xx на данных — ограничение и сбой сайта, не извлекатель
        assert_eq!(
            Failure::classify("ERROR: unable to download video data: HTTP Error 429: Too Many Requests"),
            Failure::RateLimited
        );
        assert_eq!(
            Failure::classify(
                "ERROR: [download] Got error: HTTP Error 503: Service Unavailable. Giving up after 10 retries"
            ),
            Failure::HttpError { status: 503 }
        );
        // А 403 на данных по-прежнему лечится обновлением
        assert_eq!(
            Failure::classify("ERROR: [download] Got error: HTTP Error 403: Forbidden. Giving up after 10 retries"),
            Failure::ExtractorOutdated
        );
        assert_eq!(Failure::classify("ERROR: fragment 1 not found, unable to continue"), Failure::ExtractorOutdated);
    }

    #[test]
    fn сброс_соединения_посреди_передачи_это_сеть() {
        // Настоящие строки yt-dlp 2026.08.19 против локального сервера, рвущего соединение
        // посреди передачи (HLS после 6-го сегмента; HTTP с RST и с обрывом тела).
        let aborted = "ERROR: [download] Got error: ('Connection aborted.', ConnectionResetError(54, 'Connection reset by peer')). Giving up after 10 retries";
        let broken = "ERROR: [download] Got error: (\"Connection broken: ConnectionResetError(54, 'Connection reset by peer')\", ConnectionResetError(54, 'Connection reset by peer')). Giving up after 10 retries";
        let incomplete =
            "ERROR: [download] Got error: 65536 bytes read, 337920 more expected. Giving up after 10 retries";
        for s in [aborted, broken, incomplete] {
            let f = Failure::classify(s);
            assert_eq!(f, Failure::Network, "на строке: {s}");
            assert_eq!(f.recovery(), Recovery::RetryNow);
        }
        // Первый же сегмент HLS не скачался: 17 таких строк и «файл пуст» (код 1)
        let empty = format!("{}\nERROR: The downloaded file is empty", [aborted; 17].join("\n"));
        assert_eq!(Failure::classify(&empty), Failure::Network);
        // «Connection aborted.» — текст urllib3, одинаковый на всех системах: его
        // достаточно и там, где у самого сброса другие слова (Windows, WinError 10054)
        assert_eq!(Failure::classify(aborted.split("ConnectionResetError").next().unwrap()), Failure::Network);
    }

    #[test]
    fn отказ_соединения_узнаётся_по_обёртке_urllib3_на_любой_системе() {
        // Настоящий вывод пробы через мёртвый прокси (macOS): системный текст
        // «[Errno 61] Connection refused» стоит внутри обёртки NewConnectionError.
        let proxy = "ERROR: [generic] video: Unable to download webpage: ('Unable to connect to proxy', NewConnectionError(\"HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused\")) (caused by ProxyError('(\\'Unable to connect to proxy\\', NewConnectionError(\"HTTPConnection(host=\\'127.0.0.1\\', port=9): Failed to establish a new connection: [Errno 61] Connection refused\"))')); please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U";
        assert_eq!(Failure::classify(proxy), Failure::Network);
        // На Windows вместо него «[WinError 10061] …»: обёртки достаточно — и в пробе,
        // и посреди скачивания («giving up after»).
        let wrapper = proxy.split("[Errno").next().unwrap();
        assert!(!wrapper.to_lowercase().contains("refused"));
        assert_eq!(Failure::classify(wrapper), Failure::Network);
        let mid = "ERROR: [download] Got error: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused. Giving up after 10 retries";
        assert_eq!(Failure::classify(mid.split("[Errno").next().unwrap()), Failure::Network);
    }

    #[test]
    fn соединение_заблокированное_фильтром_это_сеть_а_не_папка() {
        // Живые строки yt-dlp 2026.08.19 под sandbox-exec с deny network-outbound: connect()
        // отвечает EPERM, как сетевой фильтр macOS (Little Snitch, LuLu, VPN kill switch).
        // «Operation not permitted» внутри обёртки соединения — сеть, а не папка.
        let probe = r#"ERROR: [generic] video: Unable to download webpage: HTTPConnection(host='127.0.0.1', port=18933): Failed to establish a new connection: [Errno 1] Operation not permitted (caused by TransportError("HTTPConnection(host='127.0.0.1', port=18933): Failed to establish a new connection: [Errno 1] Operation not permitted"))"#;
        let download = r#"ERROR: 
[download] Got error: HTTPConnection(host='127.0.0.1', port=18931): Failed to establish a new connection: [Errno 1] Operation not permitted. Giving up after 10 retries

ERROR: [generic] clip: Unable to download webpage: HTTPConnection(host='127.0.0.1', port=18931): Failed to establish a new connection: [Errno 1] Operation not permitted (caused by TransportError("HTTPConnection(host='127.0.0.1', port=18931): Failed to establish a new connection: [Errno 1] Operation not permitted"))"#;
        assert_eq!(Failure::classify(probe).with_js_context(probe, true).at_probe(probe), Failure::Network);
        let f = Failure::classify(download).with_js_context(download, true);
        assert_eq!(f, Failure::Network);
        assert_eq!(f.recovery(), Recovery::RetryNow);
        // Настоящий отказ записи — в нашем кэше (путь заменён на «/w/»)
        let temp = r#"ERROR: unable to open for writing: [Errno 13] Permission denied: '/w/parts/media.webm.part'"#;
        assert!(matches!(Failure::classify(temp), Failure::LocalError { .. }));
    }

    /// Живые строки yt-dlp: слова — из самой ссылки, а не от сайта.
    #[test]
    fn слова_ссылки_класса_не_решают() {
        for (out, want) in [
            ("ERROR: Unsupported URL: https://example.com/how-to-play-drm-protected-video", Failure::UnsupportedSite),
            ("ERROR: [generic] fragments-of-time: Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)", Failure::NotFound),
            ("ERROR: [generic] my captcha private video: Unable to download webpage: HTTP Error 500: Internal Server Error", Failure::HttpError { status: 500 }),
            ("ERROR: [vimeo] 76979871: Private video", Failure::Private),
            ("ERROR: [youtube] The page has been removed: sorry", Failure::NotFound),
        ] {
            assert_eq!(Failure::classify(out), want, "{out}");
        }
    }

    #[test]
    fn отказ_соединения_у_ffmpeg_узнаётся_по_его_обёртке_на_любой_системе() {
        // Настоящий блок stderr обрезки: ffmpeg 9.0.2 через FFmpegFD, macOS.
        let mac = r#"[tcp @ 0x7990c50080] Connection to tcp://127.0.0.1:9 failed: Connection refused
[in#0 @ 0x7990c48140] Error opening input: Connection refused
Error opening input file http://127.0.0.1:9/video.mp4.
Error opening input files: Connection refused


ERROR: ffmpeg exited with code 195"#;
        assert_eq!(Failure::classify(mac), Failure::Network);
        // На Windows у BtbN после «failed:» стоит «Error number -107 occurred»: обёртки
        // «Connection to tcp://… failed» достаточно (печатается, только когда не ответил
        // ни один адрес).
        let wrapper = format!("{}failed:", mac.lines().next().unwrap().split("failed:").next().unwrap());
        assert!(!wrapper.to_lowercase().contains("refused"), "{wrapper}");
        assert_eq!(Failure::classify(&wrapper), Failure::Network);
    }

    #[test]
    fn вход_в_аккаунт_по_обёртке_yt_dlp_на_любом_сайте() {
        // Настоящая строка yt-dlp 2026.08.19 (facebook): raise_login_required() с подсказкой
        // _login_hint; ни «sign in», ни «only works when logged-in».
        let fb = r#"ERROR: [facebook] 1234567890123456: This video is only available for registered users. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies"#;
        let f = Failure::classify(fb).at_probe(fb);
        assert_eq!(f, Failure::LoginRequired);
        assert_eq!(f.recovery(), Recovery::ProvideCookies);
    }

    #[test]
    fn ошибки_http_у_ffmpeg_при_обрезке_читаются_по_коду() {
        // Настоящий stderr обрезки (ffmpeg 9.0.2 через FFmpegFD): страница отвечает 200, медиа-сервер
        // — 503 или 429. Код выхода 8 — у ЛЮБОЙ HTTP-ошибки ffmpeg, настоящий код — в «HTTP error N».
        let s503 = r#"[http @ 0x76d4c40000] HTTP error 503 Service Unavailable
[in#0 @ 0x76d4c18140] Error opening input: Server returned 5XX Server Error reply
Error opening input file http://127.0.0.1:18931/clip.mp4.
Error opening input files: Server returned 5XX Server Error reply


ERROR: ffmpeg exited with code 8

[http @ 0x7c4ec24000] HTTP error 503 Service Unavailable
[in#0 @ 0x7c4ec18000] Error opening input: Server returned 5XX Server Error reply
Error opening input file http://127.0.0.1:18931/clip.mp4.
Error opening input files: Server returned 5XX Server Error reply


ERROR: ffmpeg exited with code 8"#;
        let s429 = r#"[http @ 0x7cc7030000] HTTP error 429 Too Many Requests
[in#0 @ 0x7cc7028000] Error opening input: Server returned 429 Too Many Requests
Error opening input file http://127.0.0.1:18931/clip.mp4.
Error opening input files: Server returned 429 Too Many Requests


ERROR: ffmpeg exited with code 8

[http @ 0x7541030000] HTTP error 429 Too Many Requests
[in#0 @ 0x754101c000] Error opening input: Server returned 429 Too Many Requests
Error opening input file http://127.0.0.1:18931/clip.mp4.
Error opening input files: Server returned 429 Too Many Requests


ERROR: ffmpeg exited with code 8"#;
        assert_eq!(Failure::classify(s503), Failure::HttpError { status: 503 });
        assert_eq!(Failure::classify(s429), Failure::RateLimited);
        // 403 при обрезке — по-прежнему обновление (отказ_403_у_ffmpeg_при_обрезке…)
    }

    #[test]
    fn проба_из_одних_раскадровок_это_sabr_а_не_пропавший_формат() {
        // Настоящий stderr yt-dlp 2026.08.19 на пробе из одних раскадровок; «Only images are
        // available» гасит --no-warnings.
        let out = "ERROR: [youtube] aqz-KE-bpKQ: Requested format is not available. Use --list-formats for a list of available formats";
        let at_probe = Failure::classify(out).with_js_context(out, true).at_probe(out);
        assert_eq!(at_probe, Failure::SabrOnly, "провайдер токенов, а не «Прочитать ссылку заново» по кругу");
        assert_eq!(at_probe.recovery(), Recovery::EnablePoToken);
        // У скачивания та же строка — действительно пропавший формат: новая проба
        assert_eq!(Failure::classify(out), Failure::FormatUnavailable);
        // Другие отказы проба не трогает (живые ответы на настоящие id)
        let private = "ERROR: [youtube] yZIXLfi8CZQ: Private video";
        assert_eq!(Failure::classify(private).at_probe(private), Failure::Private);
        // Тег извлекателя — из строки ERROR, а не из текста вокруг (живые строки)
        assert_eq!(error_extractor(out), Some("youtube"));
        assert_eq!(
            error_extractor("ERROR: [vimeo] 76979871: The web client only works when logged-in."),
            Some("vimeo")
        );
        assert_eq!(error_extractor("ERROR: Unsupported URL: https://example.com/"), None);
    }
}
