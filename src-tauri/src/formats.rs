//! Свёртка форматов yt-dlp в строки VIDEO и AUDIO без вранья о качестве.
//!
//! HLS сообщает пиковую полосу, DASH — среднюю (до 2.35× на той же картинке): где есть точный
//! размер, битрейт считаем из него; размер HLS — только оценка и с точными не сравнивается.
//!
//! Идентификаторы форматов — строки с суффиксами: «-drc» (сжатие динамики), «-sr»
//! (AI-апскейл), «-0…-9» (язык дорожки). Числами их не разбирать.

use serde::Serialize;

/// Насколько мы уверены в размере файла.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Size {
    /// yt-dlp сообщил точный размер.
    Exact { bytes: u64 },
    /// Посчитано из битрейта и длительности. Для HLS это верхняя граница.
    Estimated { bytes: u64 },
    /// Неизвестен (нет ни размера, ни битрейта, ни длительности).
    Unknown,
}

impl Size {
    pub fn bytes(&self) -> Option<u64> {
        match self {
            Size::Exact { bytes } | Size::Estimated { bytes } => Some(*bytes),
            Size::Unknown => None,
        }
    }
    pub fn is_exact(&self) -> bool {
        matches!(self, Size::Exact { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    Av1,
    Vp9,
    H264,
    /// HEVC: свой у сайта (hvc1, hev1, bytevc1) или наша конвертация (VideoVariant::source).
    Hevc,
    Other,
}

impl VideoCodec {
    fn parse(vcodec: &str) -> Self {
        let v = vcodec.to_ascii_lowercase();
        if v.starts_with("av01") {
            VideoCodec::Av1
        } else if v.starts_with("vp9") || v.starts_with("vp09") {
            VideoCodec::Vp9
        } else if v.starts_with("avc1") || v.starts_with("h264") {
            VideoCodec::H264
        } else if ["hvc1", "hev1", "hevc", "h265", "bytevc1"].iter().any(|p| v.starts_with(p)) {
            VideoCodec::Hevc
        } else {
            VideoCodec::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::Av1 => "AV1",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC",
            VideoCodec::Other => "другой",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    Opus,
    Aac,
    Other,
}

impl AudioCodec {
    fn parse(acodec: &str) -> Self {
        let a = acodec.to_ascii_lowercase();
        if a.starts_with("opus") {
            AudioCodec::Opus
        } else if a.starts_with("mp4a") || a.starts_with("aac") {
            AudioCodec::Aac
        } else {
            AudioCodec::Other
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            AudioCodec::Opus => "Opus",
            AudioCodec::Aac => "AAC",
            AudioCodec::Other => "другой",
        }
    }
}

/// Один вариант кодека внутри строки разрешения.
#[derive(Debug, Clone, Serialize)]
pub struct VideoVariant {
    pub format_id: String,
    pub codec: VideoCodec,
    /// vcodec как его дал yt-dlp («avc1.64002a»); null — у сайта нет. Окну для
    /// get_compatible_ext: перечисление `codec` теряет нужное ему (VP8 и E-AC-3 — «other»).
    pub codec_id: Option<String>,
    /// Средний битрейт в кбит/с. Посчитан из точного размера, если он есть.
    pub bitrate: Option<f64>,
    /// Верен ли битрейт или это пиковое значение из HLS-манифеста.
    pub bitrate_is_average: bool,
    pub size: Size,
    pub ext: String,
    /// Видео и звук в одном формате: звуковая дорожка не нужна.
    pub combined: bool,
    /// «AI-upscaled» у YouTube: детали дорисованы, а не взяты из исходника.
    pub upscaled: bool,
    /// Конвертация (convert.rs): format_id исходного формата, который скачивается и
    /// перекодируется в HEVC. У своих форматов сайта — null.
    pub source: Option<String>,
}

/// Строка списка VIDEO: одно разрешение, внутри — выбор кодека.
#[derive(Debug, Clone, Serialize)]
pub struct VideoRow {
    pub height: u32,
    /// Подпись строки — размер кадра (label); короткая сторона — для «Небольшого файла».
    pub width: Option<u32>,
    pub fps: Option<u32>,
    pub hdr: bool,
    /// Все варианты строки — AI-апскейл. Пресеты такую строку не выбирают.
    pub upscaled: bool,
    /// Варианты, отсортированные по убыванию реального качества.
    pub variants: Vec<VideoVariant>,
}

impl VideoRow {
    /// Короткая сторона кадра — то, что люди называют «1080p».
    fn short_side(&self) -> u32 {
        self.width.map(|w| w.min(self.height)).unwrap_or(self.height)
    }

    /// Подпись для depctl — как resolutionLabel в labels.ts: «3840×2160 60p», без ширины —
    /// «720p60»; частота — только выше 30, HDR — словом.
    pub fn label(&self) -> String {
        let fps = self.fps.filter(|&f| f > 30);
        let res = match (self.width, fps) {
            (Some(w), Some(f)) => format!("{w}×{} {f}p", self.height),
            (Some(w), None) => format!("{w}×{}", self.height),
            (None, Some(f)) => format!("{}p{f}", self.height),
            (None, None) => format!("{}p", self.height),
        };
        let hdr = if self.hdr { " HDR" } else { "" };
        format!("{res}{hdr}")
    }

    /// Лучший вариант по политике. AI-апскейл — только если другого нет.
    pub fn pick(&self, policy: Policy) -> Option<&VideoVariant> {
        // Конвертацию пресеты не берут: её выбирает человек
        let native: Vec<&VideoVariant> = self.variants.iter().filter(|v| v.source.is_none()).collect();
        let real: Vec<&VideoVariant> = native.iter().copied().filter(|v| !v.upscaled).collect();
        let pool: Vec<&VideoVariant> = if real.is_empty() { native } else { real };
        match policy {
            // Максимум данных: точные размеры вперёд, среди них — больший битрейт.
            Policy::MaxQuality => pool.first().copied(),
            Policy::Compact => pool
                .iter()
                .filter(|v| v.size.bytes().is_some())
                .min_by_key(|v| v.size.bytes().unwrap_or(u64::MAX))
                .or_else(|| pool.first())
                .copied(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Максимум данных: самое высокое разрешение, внутри — честно лучший битрейт.
    MaxQuality,
    /// Посмотреть офлайн: разумное разрешение и небольшой файл.
    /// Это НЕ «самый маленький файл» — иначе получим 144p.
    Compact,
}

/// Строка списка AUDIO.
#[derive(Debug, Clone, Serialize)]
pub struct AudioRow {
    pub format_id: String,
    pub codec: AudioCodec,
    /// acodec как его дал yt-dlp («mp4a.40.2», «ec-3»); null — у сайта нет (Vimeo).
    pub codec_id: Option<String>,
    pub bitrate: Option<f64>,
    pub channels: Option<u8>,
    pub language: Option<String>,
    pub size: Size,
    /// Метка качества от самого YouTube: low / medium / high.
    pub tier: Option<String>,
    /// Нужно, чтобы предсказать контейнер склейки (webm+m4a → mkv).
    pub ext: String,
    /// Оригинальная дорожка, а не автодубляж.
    pub original: bool,
}

impl AudioRow {
    pub fn label(&self) -> String {
        let br = self.bitrate.map(|b| format!("{} кбит/с", b.round() as i64)).unwrap_or_else(|| "?".into());
        // Как в окне (audio.channels*): 6 каналов — 5.1, 8 — 7.1
        let ch = match self.channels {
            Some(6) => " 5.1".to_owned(),
            Some(8) => " 7.1".to_owned(),
            Some(c) if c > 2 => format!(" {c} кан."),
            _ => String::new(),
        };
        let lang = match (&self.language, self.original) {
            (Some(l), false) => format!(" [{l}]"),
            _ => String::new(),
        };
        format!("{} {br}{ch}{lang}", self.codec.label())
    }
}

/// Свёрнутый список — то, что уходит в интерфейс.
#[derive(Debug, Clone, Serialize)]
pub struct Ladder {
    pub video: Vec<VideoRow>,
    pub audio: Vec<AudioRow>,
    /// Сколько форматов было на входе (окно: «Сайт отдаёт N файлов»).
    pub source_count: usize,
}

/// Выбор пресета: идентификаторы форматов. `None/None` — «лучшее доступное».
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub video: Option<String>,
    pub audio: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Presets {
    pub max_quality: Choice,
    pub compact: Choice,
}

/// Потолок для «посмотреть офлайн». Выше этого файл уже неудобно возить.
const COMPACT_MAX_HEIGHT: u32 = 1080;

pub(crate) fn str_of<'a>(f: &'a serde_json::Value, k: &str) -> Option<&'a str> {
    f.get(k).and_then(|v| v.as_str())
}

/// Формат можно скачать. Раскадровки (`sb*`) — не форматы для скачивания, они для триммера;
/// без ссылки формат бесполезен — так выглядит SABR-блокировка.
pub(crate) fn downloadable(f: &serde_json::Value) -> bool {
    str_of(f, "url").is_some() && !str_of(f, "format_id").unwrap_or("").starts_with("sb")
}

/// Размер, названный сайтом: точный или приблизительный.
fn exact_size(f: &serde_json::Value) -> Option<u64> {
    f.get("filesize").and_then(|v| v.as_u64()).or_else(|| f.get("filesize_approx").and_then(|v| v.as_u64()))
}

/// Байты потока в `kbps` кбит/с за `seconds`.
fn kbps_bytes(kbps: f64, seconds: f64) -> u64 {
    (kbps * 1000.0 / 8.0 * seconds) as u64
}

/// У ролика с дубляжом на десятки языков форматов сотни; страница может назвать и миллион.
const MAX_FORMATS: usize = 5000;

/// Свернуть сырой список форматов yt-dlp.
pub fn collapse(formats: &serde_json::Value, duration: Option<f64>) -> Ladder {
    let empty = Vec::new();
    let all = formats.as_array().unwrap_or(&empty);
    // yt-dlp ставит лучшие в конец
    let items = &all[all.len().saturating_sub(MAX_FORMATS)..];

    let mut video_rows: Vec<VideoRow> = Vec::new();
    let mut combined_rows: Vec<VideoRow> = Vec::new();
    let mut audio: Vec<(AudioRow, Marks)> = Vec::new();

    for f in items {
        let id = str_of(f, "format_id").unwrap_or("");
        if id.is_empty() || !downloadable(f) {
            continue;
        }

        // null — «неизвестно», а не «нет», как и у yt-dlp: у звука HLS YouTube (233/234) и
        // Vimeo acodec равен null при vcodec "none".
        match (str_of(f, "vcodec"), str_of(f, "acodec")) {
            (Some("none"), Some("none")) => {}
            (Some("none"), _) => audio.push(make_audio(f, duration, id)),
            (_, Some("none")) => push_video(&mut video_rows, f, duration, false),
            _ => push_video(&mut combined_rows, f, duration, true),
        }
    }

    // Совмещённые форматы (18 у YouTube — 360p-заглушка) рядом с 4K вводят в заблуждение;
    // но если на сайте только они, они и есть видео.
    if video_rows.is_empty() {
        video_rows = combined_rows;
    }

    video_rows.sort_by(|a, b| {
        b.height.cmp(&a.height).then(b.fps.unwrap_or(0).cmp(&a.fps.unwrap_or(0))).then(b.hdr.cmp(&a.hdr))
    });
    for row in &mut video_rows {
        sort_variants(&mut row.variants);
        row.upscaled = !row.variants.is_empty() && row.variants.iter().all(|v| v.upscaled);
    }
    drop_dominated_rows(&mut video_rows);

    let mut audio = assign_originals(audio);
    dedupe_audio(&mut audio);

    Ladder { video: video_rows, audio, source_count: all.len() }
}

fn push_video(rows: &mut Vec<VideoRow>, f: &serde_json::Value, duration: Option<f64>, combined: bool) {
    let Some(height) = f.get("height").and_then(|v| v.as_u64()).map(|h| h as u32) else {
        return;
    };
    let width = f.get("width").and_then(|v| v.as_u64()).map(|w| w as u32);
    // fps через f64 и до целого: HLS сообщает 60.0, DASH — 60, иначе две строки
    let fps = f.get("fps").and_then(|v| v.as_f64()).map(|x| x.round() as u32);
    let hdr = f.get("dynamic_range").and_then(|v| v.as_str()).map(|s| s != "SDR").unwrap_or(false);

    let variant = make_variant(f, duration, combined);

    if let Some(row) = rows.iter_mut().find(|r| r.height == height && r.fps == fps && r.hdr == hdr) {
        if row.width.is_none() {
            row.width = width;
        }
        row.variants.push(variant);
    } else {
        rows.push(VideoRow { height, width, fps, hdr, upscaled: false, variants: vec![variant] });
    }
}

fn make_variant(f: &serde_json::Value, duration: Option<f64>, combined: bool) -> VideoVariant {
    let id = str_of(f, "format_id").unwrap_or("").to_owned();
    let tbr = f.get("tbr").and_then(|v| v.as_f64());
    let exact = exact_size(f);

    // Есть точный размер — средний битрейт считаем из него; нет — tbr, а у HLS это пик.
    let (bitrate, bitrate_is_average, size) = match (exact, duration) {
        (Some(bytes), Some(d)) if d > 0.0 => (Some(bytes as f64 * 8.0 / d / 1000.0), true, Size::Exact { bytes }),
        (Some(bytes), _) => (tbr, false, Size::Exact { bytes }),
        (None, Some(d)) if d > 0.0 => match tbr {
            Some(t) => (Some(t), false, Size::Estimated { bytes: kbps_bytes(t, d) }),
            None => (None, false, Size::Unknown),
        },
        _ => (tbr, false, Size::Unknown),
    };

    // «-sr» — суффикс AI-апскейла у YouTube; format_note его дублирует словами.
    let upscaled = id.ends_with("-sr")
        || str_of(f, "format_note").map(|n| n.to_ascii_lowercase().contains("ai-upscaled")).unwrap_or(false);

    VideoVariant {
        codec: VideoCodec::parse(str_of(f, "vcodec").unwrap_or("")),
        codec_id: str_of(f, "vcodec").map(str::to_owned),
        bitrate,
        bitrate_is_average,
        size,
        ext: str_of(f, "ext").unwrap_or("").to_owned(),
        combined,
        upscaled,
        format_id: id,
        source: None,
    }
}

/// Порядок вариантов внутри строки: сначала с точным битрейтом (измеренное с пиковым не
/// сравнивается), затем по битрейту; один вариант на кодек — так схлопываются HLS-дубли,
/// CDN-дубли Vimeo (`hls-akfire_…-2644` и `hls-fastly_…-2644`) и пары вроде 133/134 у TED.
fn sort_variants(variants: &mut Vec<VideoVariant>) {
    variants.sort_by(|a, b| {
        a.upscaled
            .cmp(&b.upscaled)
            .then(b.bitrate_is_average.cmp(&a.bitrate_is_average))
            .then(b.size.is_exact().cmp(&a.size.is_exact()))
            .then(b.bitrate.unwrap_or(0.0).partial_cmp(&a.bitrate.unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut seen: Vec<(VideoCodec, bool)> = Vec::new();
    variants.retain(|v| {
        let key = (v.codec, v.upscaled);
        if seen.contains(&key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
}

/// Убрать строку, которую доминирует соседняя: то же разрешение и HDR, выше частота, обе
/// ниже 50 (144p у BBB: DASH 30 fps и HLS 602 на 15 fps).
fn drop_dominated_rows(rows: &mut Vec<VideoRow>) {
    let snapshot: Vec<(u32, bool, u32)> = rows.iter().map(|r| (r.height, r.hdr, r.fps.unwrap_or(0))).collect();
    rows.retain(|r| {
        let fps = r.fps.unwrap_or(0);
        !snapshot.iter().any(|&(h, hdr, f)| h == r.height && hdr == r.hdr && f > fps && f < 50 && fps < 50)
    });
}

/// Уровень качества дорожки. YouTube выдаёт три ступени; всё, что между —
/// вариации одного и того же, и показывать их по отдельности незачем.
fn tier_of(bitrate: Option<f64>) -> u8 {
    match bitrate.unwrap_or(0.0) {
        b if b >= 200.0 => 3, // многоканальное / высокий битрейт
        b if b >= 96.0 => 2,  // medium — то, что слушают
        b if b > 0.0 => 1,    // low
        _ => 0,
    }
}

/// Ступень из подписи сайта, когда битрейта нет (Vimeo: «English, high»).
fn note_rank(tier: Option<&str>) -> u8 {
    match tier {
        Some("high") => 3,
        Some("medium") => 2,
        Some("low") | Some("ultralow") => 1,
        _ => 0,
    }
}

/// Пометки из сырых данных, по которым решается «оригинал или дубляж».
struct Marks {
    /// language_preference ≥ 10 или «original» в подписи.
    original: bool,
    /// «dubbed» в подписи («Indonesia - dubbed-auto» у HLS).
    dubbed: bool,
}

fn make_audio(f: &serde_json::Value, duration: Option<f64>, id: &str) -> (AudioRow, Marks) {
    let abr = f
        .get("abr")
        .and_then(|v| v.as_f64())
        .filter(|b| *b > 0.0)
        .or_else(|| f.get("tbr").and_then(|v| v.as_f64()).filter(|b| *b > 0.0));
    let exact = exact_size(f);
    let size = match (exact, duration, abr) {
        (Some(bytes), _, _) => Size::Exact { bytes },
        (None, Some(d), Some(a)) if d > 0.0 => Size::Estimated { bytes: kbps_bytes(a, d) },
        _ => Size::Unknown,
    };
    let note = str_of(f, "format_note").unwrap_or("");
    let low_note = note.to_ascii_lowercase();
    // Ступень — часть подписи «low/medium/high», где бы она ни стояла:
    // «medium, DRC», «German (DE), low», «English (US) original (default), medium».
    let tier = note
        .split(',')
        .filter_map(|part| part.split_whitespace().next())
        .map(str::to_ascii_lowercase)
        .find(|w| matches!(w.as_str(), "ultralow" | "low" | "medium" | "high"));
    let marks = Marks {
        original: f.get("language_preference").and_then(|v| v.as_i64()).map(|p| p >= 10).unwrap_or(false)
            || low_note.contains("original"),
        dubbed: low_note.contains("dubbed"),
    };
    (
        AudioRow {
            format_id: id.to_owned(),
            codec: AudioCodec::parse(str_of(f, "acodec").unwrap_or("")),
            codec_id: str_of(f, "acodec").map(str::to_owned),
            bitrate: abr,
            channels: f.get("audio_channels").and_then(|v| v.as_u64()).map(|c| c as u8),
            language: str_of(f, "language").map(str::to_owned),
            size,
            tier,
            ext: str_of(f, "ext").unwrap_or("").to_owned(),
            original: false,
        },
        marks,
    )
}

/// Какие дорожки оригинальные: пометил сайт хоть одну — верим пометкам (у YouTube с
/// автодубляжем preference 10 только у оригинала); ни одной — все, кроме названных дубляжом.
fn assign_originals(rows: Vec<(AudioRow, Marks)>) -> Vec<AudioRow> {
    let any_marked = rows.iter().any(|(_, m)| m.original);
    rows.into_iter()
        .map(|(mut r, m)| {
            r.original = if any_marked { m.original } else { !m.dubbed };
            r
        })
        .collect()
}

/// Убрать из аудио то, что показывать незачем: DRC-дубли (`251` и `251-drc`), дорожки без
/// битрейта и размера (HLS 233/234) при DASH того же языка, повторы по (оригинал, язык,
/// ступень, каналы). Оригинал — первым: пресеты берут первую строку.
fn dedupe_audio(rows: &mut Vec<AudioRow>) {
    // DRC убираем, только если есть не-DRC близнец: у ролика с дубляжом это `251-9`, а не `251`
    let drc = |r: &AudioRow| r.format_id.ends_with("-drc");
    let twin = |r: &AudioRow| (r.format_id.split('-').next().map(str::to_owned), r.original, r.language.clone());
    let plain: Vec<_> = rows.iter().filter(|r| !drc(r)).map(twin).collect();
    rows.retain(|r| !drc(r) || !plain.contains(&twin(r)));

    let known: Vec<(bool, Option<String>)> =
        rows.iter().filter(|r| r.bitrate.is_some()).map(|r| (r.original, r.language.clone())).collect();
    rows.retain(|r| {
        r.bitrate.is_some() || r.size.bytes().is_some() || !known.contains(&(r.original, r.language.clone()))
    });

    rows.sort_by(|a, b| {
        b.original
            .cmp(&a.original)
            .then_with(
                || {
                    if a.original && b.original {
                        std::cmp::Ordering::Equal
                    } else {
                        a.language.cmp(&b.language)
                    }
                },
            )
            .then(b.channels.unwrap_or(2).cmp(&a.channels.unwrap_or(2)))
            .then(b.bitrate.unwrap_or(0.0).partial_cmp(&a.bitrate.unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal))
            .then(note_rank(b.tier.as_deref()).cmp(&note_rank(a.tier.as_deref())))
    });

    // Схлопываем по ступени качества, а не по каждому отличию; внутри ступени — первый по
    // сортировке. Без битрейта ступень — из подписи сайта (у Vimeo «low» и «high»).
    // Исключение — лучшая AAC-дорожка каждого языка: H.264 склеивается в .mp4 только с ней,
    // а Opus той же ступени бывает чуть «толще» (137 против 129 кбит/с).
    type Key = (bool, Option<String>, u8, Option<u8>);
    let mut kept: Vec<Key> = Vec::new();
    let mut aac_kept: Vec<(bool, Option<String>, Option<u8>)> = Vec::new();
    rows.retain(|r| {
        let tier = match r.bitrate {
            Some(_) => tier_of(r.bitrate),
            None => note_rank(r.tier.as_deref()),
        };
        let key = (r.original, r.language.clone(), tier, r.channels);
        let group = (r.original, r.language.clone(), r.channels);
        let first_aac = r.codec == AudioCodec::Aac && !aac_kept.contains(&group);
        if first_aac {
            aac_kept.push(group);
        }
        if kept.contains(&key) {
            first_aac
        } else {
            kept.push(key);
            true
        }
    });
}

impl Ladder {
    /// Выбор по умолчанию для политики: вариант видео и дорожка аудио.
    fn default_choice(&self, policy: Policy) -> (Option<&VideoVariant>, Option<&AudioRow>) {
        // AI-апскейл пресеты не выбирают, разве что кроме него ничего нет
        let real: Vec<&VideoRow> = self.video.iter().filter(|r| !r.upscaled).collect();
        let rows: Vec<&VideoRow> = if real.is_empty() { self.video.iter().collect() } else { real };
        let v = match policy {
            // Самое высокое разрешение не выше 1080p по короткой стороне (1080×1920 — это
            // 1080p): верхняя строка у 8K-видео весила бы 2149 МБ.
            Policy::Compact => rows
                .iter()
                .filter(|r| r.short_side() <= COMPACT_MAX_HEIGHT)
                .max_by_key(|r| (r.short_side(), r.fps.unwrap_or(0)))
                .or_else(|| rows.last())
                .and_then(|r| r.pick(policy)),
            Policy::MaxQuality => rows.first().and_then(|r| r.pick(policy)),
        };
        // Звук внутри совмещённого формата — отдельная дорожка не нужна.
        let a = match v {
            Some(x) if x.combined => None,
            _ => self.audio.iter().find(|a| a.original).or_else(|| self.audio.first()),
        };
        (v, a)
    }

    /// Пресеты для окна.
    pub fn presets(&self) -> Presets {
        let choice = |p: Policy| {
            let (v, a) = self.default_choice(p);
            Choice { video: v.map(|x| x.format_id.clone()), audio: a.map(|x| x.format_id.clone()) }
        };
        Presets { max_quality: choice(Policy::MaxQuality), compact: choice(Policy::Compact) }
    }

    /// Строка «HEVC» в качествах без своего H.264 и HEVC (convert.rs): перекодируется честно
    /// лучший свой вариант; строка последняя, чтобы выбором по умолчанию оставалось своё.
    /// Только где кодировщик машины тянет нужную глубину (HDR — Main 10).
    pub fn add_conversions(&mut self, duration: Option<f64>, support: crate::convert::HevcSupport) {
        for row in &mut self.video {
            // Кодек не назван — может оказаться и H.264
            let native_editor = row
                .variants
                .iter()
                .any(|v| v.codec_id.is_none() || matches!(v.codec, VideoCodec::H264 | VideoCodec::Hevc));
            if native_editor || !support.covers(row.hdr) {
                continue;
            }
            let Some(src) = row.pick(Policy::MaxQuality).cloned() else { continue };
            let kbps = hevc_kbps(row);
            let size = match duration {
                Some(d) if d > 0.0 => Size::Estimated { bytes: hevc_bytes(row, d) },
                _ => Size::Unknown,
            };
            row.variants.push(VideoVariant {
                format_id: format!("hevc:{}", src.format_id),
                codec: VideoCodec::Hevc,
                codec_id: Some("hvc1".into()),
                bitrate: Some(kbps as f64),
                bitrate_is_average: true,
                size,
                ext: "mp4".into(),
                combined: src.combined,
                upscaled: src.upscaled,
                source: Some(src.format_id),
            });
        }
    }

    /// Вариант видео по id и его строка (качество): у конвертации битрейт — от кадра строки.
    pub fn video_variant(&self, id: &str) -> Option<(&VideoRow, &VideoVariant)> {
        self.video.iter().find_map(|row| row.variants.iter().find(|v| v.format_id == id).map(|v| (row, v)))
    }

    /// Строка для `-f` yt-dlp по выбранным идентификаторам. Не голый id: их придумывает сайт, а в
    /// языке выбора у «best», «all» и «m4a» свой смысл, «/», «+» и «[» — операторы.
    pub fn selector(video: Option<&str>, audio: Option<&str>) -> String {
        let one = |id: &str| format!(r#"b*[format_id="{}"]"#, id.replace('\\', r"\\").replace('"', r#"\""#));
        match (video, audio) {
            (Some(v), Some(a)) => format!("{}+{}", one(v), one(a)),
            (Some(id), None) | (None, Some(id)) => one(id),
            (None, None) => "bv*+ba/b".to_owned(),
        }
    }

    /// Суммарный размер выбранного. None — если хоть одна часть неизвестна или не выбрано ничего.
    pub fn combined_size(v: Option<&VideoVariant>, a: Option<&AudioRow>) -> Option<(u64, bool)> {
        if v.is_none() && a.is_none() {
            return None;
        }
        let vb = v.map(|x| x.size.bytes()).unwrap_or(Some(0))?;
        let ab = a.map(|x| x.size.bytes()).unwrap_or(Some(0))?;
        let exact = v.map(|x| x.size.is_exact()).unwrap_or(true) && a.map(|x| x.size.is_exact()).unwrap_or(true);
        Some((vb + ab, exact))
    }
}

/// Битрейт HEVC-конвертации строки по правилу convert.rs. Без ширины — кадр 16:9 (у
/// YouTube она есть всегда).
fn hevc_kbps(row: &VideoRow) -> u32 {
    let width = row.width.unwrap_or(row.height * 16 / 9);
    crate::convert::target_kbps(width, row.height, row.fps.map(f64::from))
}

/// Сколько займёт HEVC-конвертация строки за `seconds` — оценка строки «HEVC» в окне и
/// проверки места перед скачиванием (engine::plan).
pub fn hevc_bytes(row: &VideoRow, seconds: f64) -> u64 {
    kbps_bytes(hevc_kbps(row) as f64, seconds)
}

/// Порт `get_compatible_ext` yt-dlp (`yt_dlp/utils/_utils.py`) без `preferences`: контейнер
/// склейки нужен заранее — `-copypriorss:a 0` при обрезке только для webm/mkv (на mp4 он
/// может выбросить priming-пакет AAC). `None` — null из JSON (acodec Vimeo), как `try_get`.
pub fn compatible_ext(vcodecs: &[Option<&str>], acodecs: &[Option<&str>], vexts: &[&str], aexts: &[&str]) -> String {
    if vcodecs.len().max(acodecs.len()) > 1 {
        return "mkv".into();
    }
    const MP4: &[&str] = &["av1", "hevc", "avc1", "mp4a", "ac-4", "h264", "aacl", "ec-3"];
    const WEBM: &[&str] = &["av1", "vp9", "vp8", "opus", "vrbs", "vp9x", "vp8x"];
    let sanitize = |list: &[Option<&str>]| -> Option<String> {
        let first = (*list.first()?)?;
        Some(first.split('.').next().unwrap_or("").replace('0', "").to_lowercase())
    };
    let (v, a) = (sanitize(vcodecs), sanitize(acodecs));
    for (ext, set) in [("mp4", MP4), ("webm", WEBM)] {
        let has = |c: &Option<String>| c.as_deref().map(|c| set.contains(&c)).unwrap_or(false);
        if has(&v) && has(&a) {
            return ext.into();
        }
    }
    const MP4_FAMILY: &[&str] = &["mp3", "mp4", "m4a", "m4p", "m4b", "m4r", "m4v", "ismv", "isma", "mov"];
    const WEBM_FAMILY: &[&str] = &["webm", "weba"];
    for ext in vexts {
        let mut current: Vec<&str> = vec![ext];
        current.extend(vexts.iter().copied());
        current.extend(aexts.iter().copied());
        let all_same = current.iter().all(|e| e == ext);
        let in_family = [MP4_FAMILY, WEBM_FAMILY].iter().any(|fam| current.iter().all(|e| fam.contains(e)));
        if all_same || in_family {
            return (*ext).to_owned();
        }
    }
    "mkv".into()
}

/// Контейнер, который получится у выбранных форматов (до --remux-video).
/// Логика — как в `YoutubeDL._merge`: видео — всё, где vcodec не "none",
/// звук — всё, где acodec не "none" (null считается «не none», как в Python).
pub fn predicted_ext(formats: &serde_json::Value, video: Option<&str>, audio: Option<&str>) -> Option<String> {
    let list = formats.as_array()?;
    let find = |id: &str| list.iter().find(|f| str_of(f, "format_id") == Some(id));
    let picked: Vec<&serde_json::Value> = [video, audio].into_iter().flatten().map(find).collect::<Option<Vec<_>>>()?;
    match picked.as_slice() {
        [] => None,
        [one] => str_of(one, "ext").map(str::to_owned),
        many => {
            let vids: Vec<&&serde_json::Value> = many.iter().filter(|f| str_of(f, "vcodec") != Some("none")).collect();
            let auds: Vec<&&serde_json::Value> = many.iter().filter(|f| str_of(f, "acodec") != Some("none")).collect();
            Some(compatible_ext(
                &vids.iter().map(|f| str_of(f, "vcodec")).collect::<Vec<_>>(),
                &auds.iter().map(|f| str_of(f, "acodec")).collect::<Vec<_>>(),
                &vids.iter().map(|f| str_of(f, "ext").unwrap_or("")).collect::<Vec<_>>(),
                &auds.iter().map(|f| str_of(f, "ext").unwrap_or("")).collect::<Vec<_>>(),
            ))
        }
    }
}

/// Пойдёт ли выбранное одним форматом через HLS (m3u8 / m3u8_native). Без ffmpeg yt-dlp
/// сохраняет такой поток как MPEG-TS под именем .mp4 с кодом 0 (FixupM3u8 запустить нечем,
/// предупреждение гасит --no-warnings). Ничего не выбрано — смотрим формат, выбранный
/// пробой: `-J` кладёт его поля на верхний уровень.
pub fn single_hls(json: &serde_json::Value, video: Option<&str>, audio: Option<&str>) -> bool {
    let is_hls = |f: &serde_json::Value| str_of(f, "protocol").is_some_and(|p| p.starts_with("m3u8"));
    match (video, audio) {
        (Some(_), Some(_)) => false,
        (Some(id), None) | (None, Some(id)) => json["formats"]
            .as_array()
            .and_then(|list| list.iter().find(|f| str_of(f, "format_id") == Some(id)))
            .is_some_and(is_hls),
        (None, None) => json.get("requested_formats").is_none() && is_hls(json),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compatible_ext_совпадает_с_yt_dlp_на_всех_парах() {
        // Те же 270 настоящих пар, что проверяет container.test.ts: [vcodec, acodec, vext, aext, ответ yt-dlp].
        type Pair = (Option<String>, Option<String>, String, String, String);
        let pairs: Vec<Pair> =
            serde_json::from_str(include_str!("../../src/lib/fixtures/compatible-ext.json")).unwrap();
        assert_eq!(pairs.len(), 270);
        for (vc, ac, ve, ae, expected) in &pairs {
            let got = compatible_ext(&[vc.as_deref()], &[ac.as_deref()], &[ve.as_str()], &[ae.as_str()]);
            assert_eq!(&got, expected, "{vc:?}/{ve} + {ac:?}/{ae}");
        }
    }

    #[test]
    fn hls_одним_форматом_узнаётся_по_json_пробы() {
        // Настоящий `yt-dlp -J` с флагами пробы на VOD HLS: generic, один формат «0»,
        // m3u8_native, ext mp4.
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/probe-generic-hls.json")).unwrap();
        assert_eq!(j["formats"][0]["protocol"], "m3u8_native");
        assert!(single_hls(&j, Some("0"), None), "выбран сам формат");
        assert!(single_hls(&j, None, None), "«лучшее доступное»: формат, выбранный пробой");
        assert!(!single_hls(&j, Some("0"), Some("0")), "склейке ffmpeg нужен и так");
        assert!(!single_hls(&j, Some("нет-такого"), None));
        // Прямая ссылка на файл (настоящий -J, generic, direct) — не HLS
        let direct: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/probe-direct-link.json")).unwrap();
        assert!(!single_hls(&direct, None, None));
    }

    /// Данные ровно те, что пришли с YouTube на настоящем 4K60-видео.
    fn real_4k60() -> (serde_json::Value, f64) {
        (
            json!([
                {"format_id":"sb0","url":"http://x","vcodec":"none","acodec":"none"},
                // 2160p60 VP9 в двух протоколах — та самая ловушка
                {"format_id":"315","url":"http://x","vcodec":"vp9","acodec":"none","height":2160,
                 "fps":60,"tbr":17174.188,"filesize":1362000000i64,"ext":"webm","dynamic_range":"SDR"},
                {"format_id":"628","url":"http://x","vcodec":"vp09.00.51.08","acodec":"none","height":2160,
                 "fps":60.0,"tbr":27987.0,"ext":"mp4","dynamic_range":"SDR"},
                {"format_id":"401","url":"http://x","vcodec":"av01.0.13M.08","acodec":"none","height":2160,
                 "fps":60,"tbr":8981.8,"filesize":712000000i64,"ext":"mp4","dynamic_range":"SDR"},
                {"format_id":"299","url":"http://x","vcodec":"avc1.64002a","acodec":"none","height":1080,
                 "fps":60,"tbr":3247.8,"filesize":258000000i64,"ext":"mp4","dynamic_range":"SDR"},
                // аудио: DRC-дубли
                {"format_id":"251","url":"http://x","vcodec":"none","acodec":"opus","abr":128.6,
                 "audio_channels":2,"filesize":10200000,"format_note":"medium"},
                {"format_id":"251-drc","url":"http://x","vcodec":"none","acodec":"opus","abr":129.3,
                 "audio_channels":2,"filesize":10300000,"format_note":"medium, DRC"},
                {"format_id":"140","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":129.4,
                 "audio_channels":2,"filesize":10300000,"format_note":"medium"},
                {"format_id":"140-drc","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":129.4,
                 "audio_channels":2,"filesize":10300000,"format_note":"medium, DRC"},
                {"format_id":"249","url":"http://x","vcodec":"none","acodec":"opus","abr":49.5,
                 "audio_channels":2,"filesize":3900000,"format_note":"low"}
            ]),
            635.0,
        )
    }

    #[test]
    fn hls_дубль_не_обманывает_с_качеством() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        let top = &l.video[0];
        assert_eq!(top.height, 2160);

        // 628 (HLS, tbr 27987) и 315 (DASH, tbr 17174) — одна кодировка; побеждает 315:
        // у него точный размер, значит, настоящий битрейт.
        let vp9: Vec<&VideoVariant> = top.variants.iter().filter(|v| v.codec == VideoCodec::Vp9).collect();
        assert_eq!(vp9.len(), 1, "дубль одного кодека должен схлопнуться");
        assert_eq!(vp9[0].format_id, "315", "оставить надо тот, где размер точен");
        assert!(vp9[0].bitrate_is_average);
    }

    #[test]
    fn настоящий_битрейт_считается_из_размера_а_не_из_tbr() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        let vp9 = l.video[0].variants.iter().find(|v| v.codec == VideoCodec::Vp9).unwrap();
        // 1 362 000 000 байт * 8 / 635 с / 1000 = 17161 кбит/с
        let expected = 1_362_000_000f64 * 8.0 / 635.0 / 1000.0;
        assert!((vp9.bitrate.unwrap() - expected).abs() < 1.0);
    }

    #[test]
    fn максимальное_качество_это_vp9_а_не_дефолт_ytdlp() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        let (v, _) = l.default_choice(Policy::MaxQuality);
        // yt-dlp по умолчанию выбрал бы 401 (AV1, 8982 кбит/с).
        // Настоящий максимум — 315 (VP9, 17161 кбит/с), на 91% плотнее.
        assert_eq!(v.unwrap().format_id, "315");
        assert_eq!(v.unwrap().codec, VideoCodec::Vp9);
    }

    #[test]
    fn оригинальный_aac_остаётся_в_списке_звука() {
        // H.264, выбранный щелчком, берёт AAC (form.ts): с Opus вышел бы .mkv, который
        // Final Cut не откроет. Значит, AAC обязан быть в списке
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        let a = l.audio.iter().find(|a| a.codec == AudioCodec::Aac && a.original).expect("AAC в списке");
        assert_eq!(a.format_id, "140");
        assert_eq!(a.codec_id.as_deref(), Some("mp4a.40.2"), "сырой кодек уходит окну для get_compatible_ext");
        // Дублированное видео: оригинальный AAC, а не только индонезийский AAC и Opus
        let (fmts, dur) = real_dubbed();
        let l = collapse(&fmts, Some(dur));
        assert!(l.audio.iter().any(|a| a.original && a.codec == AudioCodec::Aac), "{:?}", l.audio);
    }

    #[test]
    fn drc_дубли_исчезают() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        assert!(
            !l.audio.iter().any(|a| a.format_id.contains("-drc")),
            "DRC-дубли не должны попадать в список: {:?}",
            l.audio.iter().map(|a| &a.format_id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn у_ролика_с_дубляжом_оригинал_не_drc() {
        // eDzmoroQosA: оригинал — 251-9 и 140-9, а их DRC-двойники чуть «толще» и побеждали в своей ступени
        let fmts = json!([
            {"format_id": "250-drc", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 70.714, "abr": 70.714, "audio_channels": 2, "filesize": 3788358, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), low, DRC", "url": "http://x"},
            {"format_id": "140-drc", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 129.485, "abr": 129.485, "audio_channels": 2, "filesize": 6937453, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), medium, DRC", "url": "http://x"},
            {"format_id": "251-drc", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 137.827, "abr": 137.827, "audio_channels": 2, "filesize": 7383807, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), medium, DRC", "url": "http://x"},
            {"format_id": "140-0", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 129.486, "abr": 129.486, "audio_channels": 2, "filesize": 6938636, "language": "de-DE", "language_preference": -1, "format_note": "German (DE), medium", "url": "http://x"},
            {"format_id": "140-9", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "tbr": 129.485, "abr": 129.485, "audio_channels": 2, "filesize": 6937453, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), medium", "url": "http://x"},
            {"format_id": "250-9", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 70.579, "abr": 70.579, "audio_channels": 2, "filesize": 3781110, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), low", "url": "http://x"},
            {"format_id": "251-3", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 151.14, "abr": 151.14, "audio_channels": 2, "filesize": 8098526, "language": "de-DE", "language_preference": -1, "format_note": "German (DE), medium", "url": "http://x"},
            {"format_id": "251-9", "ext": "webm", "vcodec": "none", "acodec": "opus", "tbr": 137.654, "abr": 137.654, "audio_channels": 2, "filesize": 7374493, "language": "en-US", "language_preference": 10, "format_note": "English (US) original (default), medium", "url": "http://x"},
            {"format_id": "299", "ext": "mp4", "vcodec": "avc1.64002A", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "tbr": 1804.589, "abr": 0, "filesize": 96673236, "format_note": "1080p60", "url": "http://x"},
            {"format_id": "303", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "tbr": 1438.727, "abr": 0, "filesize": 77073717, "format_note": "1080p60", "url": "http://x"}
        ]);
        let l = collapse(&fmts, Some(428.0));
        let original: Vec<&str> = l.audio.iter().filter(|a| a.original).map(|a| a.format_id.as_str()).collect();
        assert_eq!(original, ["251-9", "140-9", "250-9"]);
        assert_eq!(l.presets().max_quality.audio.as_deref(), Some("251-9"));
    }

    #[test]
    fn десять_аудио_сворачиваются_в_единицы() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        // На входе 5 аудио-форматов (из них 2 DRC-дубля и 2 одинаковых по сути)
        assert!(
            l.audio.len() <= 3,
            "осталось {}: {:?}",
            l.audio.len(),
            l.audio.iter().map(|a| a.label()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn раскадровки_и_форматы_без_ссылок_отброшены() {
        let fmts = json!([
            {"format_id":"sb0","url":"http://x","vcodec":"none","acodec":"none"},
            {"format_id":"137","vcodec":"avc1","acodec":"none","height":1080},  // нет url
            {"format_id":"299","url":"http://x","vcodec":"avc1","acodec":"none","height":1080,"tbr":3000.0}
        ]);
        let l = collapse(&fmts, Some(100.0));
        assert_eq!(l.video.len(), 1);
        assert_eq!(l.video[0].variants[0].format_id, "299");
    }

    #[test]
    fn hls_размер_помечен_как_оценка() {
        let fmts = json!([
            {"format_id":"628","url":"http://x","vcodec":"vp09","acodec":"none","height":2160,
             "fps":60.0,"tbr":27987.0,"ext":"mp4"}
        ]);
        let l = collapse(&fmts, Some(635.0));
        let v = &l.video[0].variants[0];
        assert!(matches!(v.size, Size::Estimated { .. }), "у HLS размера нет, только оценка");
        assert!(!v.bitrate_is_average, "tbr у HLS — пик, а не среднее");
    }

    #[test]
    fn fps_округляется_чтобы_не_плодить_строки() {
        // 628 (fps 60.0) и 315 (fps 60) — одна строка 2160p
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        let rows_2160 = l.video.iter().filter(|r| r.height == 2160).count();
        assert_eq!(rows_2160, 1, "2160p должен быть одной строкой");
    }

    fn row(height: u32, width: Option<u32>, fps: Option<u32>, hdr: bool) -> VideoRow {
        VideoRow { height, width, fps, hdr, upscaled: false, variants: vec![] }
    }

    #[test]
    fn подписи_строк_человеческие() {
        let (fmts, dur) = real_4k60();
        let l = collapse(&fmts, Some(dur));
        // В этой выдаче ширины нет — подпись по высоте
        assert_eq!(l.video[0].label(), "2160p60");
        assert_eq!(row(2160, Some(3840), Some(60), false).label(), "3840×2160 60p");
        assert_eq!(row(4320, Some(7680), Some(60), true).label(), "7680×4320 60p HDR");
        assert_eq!(row(720, Some(1280), Some(30), false).label(), "1280×720");
        // Ширину сайт не назвал — высота
        assert_eq!(row(720, None, Some(30), false).label(), "720p");
        assert_eq!(row(720, None, Some(60), false).label(), "720p60");
    }

    #[test]
    fn подпись_строки_размер_кадра_а_не_класс() {
        // Shorts K2xfwaOzMuY: 1080×1920 — видно, что кадр вертикальный
        assert_eq!(row(1920, Some(1080), Some(30), false).label(), "1080×1920");
        assert_eq!(row(1280, Some(720), Some(60), false).label(), "720×1280 60p");
        // Кадр 2:1: не «1920p» по короткой стороне — YouTube зовёт его 2160p
        assert_eq!(row(1920, Some(3840), Some(24), false).label(), "3840×1920");
        // Sprite Fright: не «858p» — YouTube зовёт его 1440p
        assert_eq!(row(858, Some(2048), Some(24), false).label(), "2048×858");
    }

    /// Настоящая выдача 8K HDR-видео: и SDR, и HDR в одних разрешениях.
    fn real_8k_hdr() -> (serde_json::Value, f64) {
        (
            json!([
                {"format_id":"702","url":"http://x","vcodec":"av01.0.17M.10","acodec":"none","height":4320,
                 "fps":60,"tbr":50901.0,"filesize":2149000000i64,"ext":"mp4","dynamic_range":"HDR10"},
                {"format_id":"337","url":"http://x","vcodec":"vp09.02.51.10","acodec":"none","height":2160,
                 "fps":60,"tbr":28847.0,"filesize":1219000000i64,"ext":"webm","dynamic_range":"HDR10"},
                {"format_id":"315","url":"http://x","vcodec":"vp9","acodec":"none","height":2160,
                 "fps":60,"tbr":24203.0,"filesize":1023000000i64,"ext":"webm","dynamic_range":"SDR"},
                {"format_id":"299","url":"http://x","vcodec":"avc1.64002a","acodec":"none","height":1080,
                 "fps":60,"tbr":5000.0,"filesize":211000000i64,"ext":"mp4","dynamic_range":"SDR"},
                {"format_id":"136","url":"http://x","vcodec":"avc1.4d401f","acodec":"none","height":720,
                 "fps":30,"tbr":1500.0,"filesize":63000000,"ext":"mp4","dynamic_range":"SDR"},
                {"format_id":"251","url":"http://x","vcodec":"none","acodec":"opus","abr":131.0,
                 "audio_channels":2,"filesize":5500000,"format_note":"medium"}
            ]),
            338.0,
        )
    }

    #[test]
    fn конвертация_в_hevc_только_где_нет_h264_и_только_по_выбору() {
        use crate::convert::HevcSupport;
        let all = HevcSupport { main: true, main10: true };
        let (fmts, dur) = real_8k_hdr();
        let mut l = collapse(&fmts, Some(dur));
        let presets = l.presets();
        l.add_conversions(Some(dur), all);
        let hevc = |r: &VideoRow| r.variants.iter().find(|v| v.source.is_some()).cloned();
        // 8K HDR, 4K HDR и 4K SDR — без H.264: строка HEVC последней, из честно лучшего своего
        for (row, src) in [(&l.video[0], "702"), (&l.video[1], "337"), (&l.video[2], "315")] {
            let h = hevc(row).unwrap_or_else(|| panic!("нет HEVC в {}", row.label()));
            assert_eq!(h.source.as_deref(), Some(src));
            assert_eq!(h.format_id, format!("hevc:{src}"));
            assert_eq!((h.codec, h.ext.as_str(), h.codec_id.as_deref()), (VideoCodec::Hevc, "mp4", Some("hvc1")));
            assert_eq!(row.variants.last().unwrap().format_id, h.format_id, "своё — первым, конвертация — последней");
        }
        // 4K60 — опора правила: 40 Мбит/с; размер — оценка по нему и длительности
        let h4k = hevc(&l.video[2]).unwrap();
        assert_eq!(h4k.bitrate, Some(40_000.0));
        assert_eq!(h4k.size, Size::Estimated { bytes: (40_000.0 * 1000.0 / 8.0 * dur) as u64 });
        for r in &l.video[3..] {
            assert!(hevc(r).is_none(), "{} с H.264 не конвертируется", r.label());
        }
        // Пресеты конвертацию не берут — ни посчитанные до неё, ни после
        assert_eq!(l.presets(), presets);
        assert!(l.video.iter().all(|r| r.pick(Policy::MaxQuality).is_none_or(|v| v.source.is_none())));

        // Кодировщик только 8-битный (без Main 10): HDR-строки без HEVC
        let mut l = collapse(&fmts, Some(dur));
        l.add_conversions(Some(dur), HevcSupport { main: true, main10: false });
        assert!(hevc(&l.video[0]).is_none() && hevc(&l.video[1]).is_none());
        assert!(hevc(&l.video[2]).is_some());
        // Нет кодировщика — нет и строк; нет длительности — размер неизвестен
        let mut l = collapse(&fmts, Some(dur));
        l.add_conversions(Some(dur), HevcSupport::default());
        assert!(l.video.iter().all(|r| hevc(r).is_none()));
        let mut l = collapse(&fmts, None);
        l.add_conversions(None, all);
        assert_eq!(hevc(&l.video[2]).unwrap().size, Size::Unknown);
    }

    #[test]
    fn свой_hevc_сайта_это_hevc_а_не_другой() {
        assert_eq!(VideoCodec::parse("hvc1.2.4.L153.90"), VideoCodec::Hevc);
        assert_eq!(VideoCodec::parse("hev1.1.6.L120.90"), VideoCodec::Hevc);
        // TikTok называет HEVC своим именем
        assert_eq!(VideoCodec::parse("bytevc1"), VideoCodec::Hevc);
        assert_eq!(VideoCodec::parse("vp8"), VideoCodec::Other);
        // Свой HEVC у качества — конвертация не нужна
        let mut l = collapse(
            &json!([{"format_id":"hls-2160","url":"http://x","vcodec":"hvc1.2.4.L153.90","acodec":"none",
                     "height":2160,"width":3840,"fps":30,"tbr":20000.0,"ext":"mp4","dynamic_range":"HDR10"}]),
            Some(60.0),
        );
        l.add_conversions(Some(60.0), crate::convert::HevcSupport { main: true, main10: true });
        assert_eq!(l.video[0].variants.len(), 1);
    }

    #[test]
    fn экономный_пресет_не_подсовывает_8k() {
        // «Посмотреть офлайн» предлагал 702+251 (8K HDR, 2154 МБ): лёгкий вариант верхней строки
        let (fmts, dur) = real_8k_hdr();
        let l = collapse(&fmts, Some(dur));
        let (v, _) = l.default_choice(Policy::Compact);
        let v = v.expect("что-то выбрать обязан");
        assert_ne!(v.format_id, "702", "8K это не «посмотреть офлайн»");
        let row = l.video.iter().find(|r| r.variants.iter().any(|x| x.format_id == v.format_id)).unwrap();
        assert!(row.height <= COMPACT_MAX_HEIGHT, "выбрано {}p, а потолок {}p", row.height, COMPACT_MAX_HEIGHT);
        let (total, _) = Ladder::combined_size(Some(v), l.audio.first()).unwrap();
        assert!(total < 400_000_000, "офлайн-вариант не должен весить {} МБ", total / 1_000_000);
    }

    #[test]
    fn hdr_и_sdr_одного_разрешения_это_разные_строки() {
        let (fmts, dur) = real_8k_hdr();
        let l = collapse(&fmts, Some(dur));
        let r2160: Vec<&VideoRow> = l.video.iter().filter(|r| r.height == 2160).collect();
        assert_eq!(r2160.len(), 2, "HDR и SDR нельзя смешивать в одну строку");
        assert!(r2160.iter().any(|r| r.hdr) && r2160.iter().any(|r| !r.hdr));
        let idx_hdr = l.video.iter().position(|r| r.height == 2160 && r.hdr).unwrap();
        let idx_sdr = l.video.iter().position(|r| r.height == 2160 && !r.hdr).unwrap();
        assert!(idx_hdr < idx_sdr);
    }

    #[test]
    fn аудио_сворачивается_по_уровням_а_не_по_отличиям() {
        // Живое видео: пять строк «AAC 129 / Opus 129 / Opus 65 / Opus 50 / AAC 49» вместо двух
        let fmts = json!([
            {"format_id":"140","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":129.4,"audio_channels":2,"filesize":10300000,"format_note":"medium"},
            {"format_id":"251","url":"http://x","vcodec":"none","acodec":"opus","abr":128.6,"audio_channels":2,"filesize":10200000,"format_note":"medium"},
            {"format_id":"250","url":"http://x","vcodec":"none","acodec":"opus","abr":65.4,"audio_channels":2,"filesize":5200000,"format_note":"low"},
            {"format_id":"249","url":"http://x","vcodec":"none","acodec":"opus","abr":49.5,"audio_channels":2,"filesize":3900000,"format_note":"low"},
            {"format_id":"139","url":"http://x","vcodec":"none","acodec":"mp4a.40.5","abr":48.8,"audio_channels":2,"filesize":3900000,"format_note":"low"}
        ]);
        let l = collapse(&fmts, Some(635.0));
        assert!(
            l.audio.len() <= 2,
            "осталось {}: {:?}",
            l.audio.len(),
            l.audio.iter().map(|a| a.label()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn aac_не_теряется_когда_opus_того_же_уровня_толще() {
        // bafq4XB168M: Opus 137 кбит/с толще AAC 129, и схлопывание по ступени теряло AAC
        let fmts = json!([
            {"format_id":"249-drc","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":53.0,"audio_channels":2,"filesize":8640000,"language":"ru","language_preference":10,"format_note":"Russian original (default), low, DRC"},
            {"format_id":"250-drc","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":71.0,"audio_channels":2,"filesize":11555000,"language":"ru","language_preference":10,"format_note":"Russian original (default), low, DRC"},
            {"format_id":"139","url":"http://x","ext":"m4a","vcodec":"none","acodec":"mp4a.40.5","abr":49.0,"audio_channels":2,"filesize":7980000,"language":"ru","language_preference":10,"format_note":"Russian original (default), low"},
            {"format_id":"249","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":53.0,"audio_channels":2,"filesize":8587000,"language":"ru","language_preference":10,"format_note":"Russian original (default), low"},
            {"format_id":"250","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":70.58,"audio_channels":2,"filesize":11544000,"language":"ru","language_preference":10,"format_note":"Russian original (default), low"},
            {"format_id":"140-drc","url":"http://x","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":129.0,"audio_channels":2,"filesize":21190000,"language":"ru","language_preference":10,"format_note":"Russian original (default), medium, DRC"},
            {"format_id":"251-drc","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":137.0,"audio_channels":2,"filesize":22376000,"language":"ru","language_preference":10,"format_note":"Russian original (default), medium, DRC"},
            {"format_id":"140","url":"http://x","ext":"m4a","vcodec":"none","acodec":"mp4a.40.2","abr":129.0,"audio_channels":2,"filesize":21190000,"language":"ru","language_preference":10,"format_note":"Russian original (default), medium"},
            {"format_id":"251","url":"http://x","ext":"webm","vcodec":"none","acodec":"opus","abr":136.713,"audio_channels":2,"filesize":22366000,"language":"ru","language_preference":10,"format_note":"Russian original (default), medium"},
            {"format_id":"137","url":"http://x","ext":"mp4","vcodec":"avc1.640028","acodec":"none","height":1080,"width":1920,"fps":25,"tbr":1046.0,"filesize":171210000,"format_note":"1080p"},
            {"format_id":"248","url":"http://x","ext":"webm","vcodec":"vp9","acodec":"none","height":1080,"width":1920,"fps":25,"tbr":628.0,"filesize":102730000,"format_note":"1080p"}
        ]);
        let l = collapse(&fmts, Some(1309.0));
        let ids: Vec<&str> = l.audio.iter().map(|a| a.format_id.as_str()).collect();
        assert_eq!(ids, ["251", "140", "250"], "лучший Opus, лучший AAC, низкий уровень одной строкой");
        let p = l.presets();
        assert_eq!(p.max_quality.audio.as_deref(), Some("251"));
    }

    #[test]
    fn многоканальное_аудио_не_теряется() {
        // 5.1 — отдельный уровень, схлопывать его со стерео нельзя
        let fmts = json!([
            {"format_id":"258","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":387.9,"audio_channels":6,"filesize":30800000,"format_note":"high"},
            {"format_id":"251","url":"http://x","vcodec":"none","acodec":"opus","abr":128.6,"audio_channels":2,"filesize":10200000,"format_note":"medium"}
        ]);
        let l = collapse(&fmts, Some(635.0));
        assert_eq!(l.audio.len(), 2);
        assert_eq!(l.audio[0].format_id, "258", "многоканальное должно быть сверху");
        assert_eq!(l.audio[0].label(), "AAC 388 кбит/с 5.1");
    }

    #[test]
    fn суммарный_размер_теряет_точность_если_часть_оценочная() {
        let exact = VideoVariant {
            format_id: "1".into(),
            codec: VideoCodec::Vp9,
            codec_id: Some("vp9".into()),
            bitrate: Some(100.0),
            bitrate_is_average: true,
            size: Size::Exact { bytes: 1000 },
            ext: "webm".into(),
            combined: false,
            upscaled: false,
            source: None,
        };
        let est = AudioRow {
            format_id: "2".into(),
            codec: AudioCodec::Opus,
            codec_id: Some("opus".into()),
            bitrate: Some(128.0),
            channels: Some(2),
            language: None,
            size: Size::Estimated { bytes: 500 },
            tier: None,
            ext: "webm".into(),
            original: true,
        };
        let (total, is_exact) = Ladder::combined_size(Some(&exact), Some(&est)).unwrap();
        assert_eq!(total, 1500);
        assert!(!is_exact, "смесь точного и оценочного — это оценка");
    }

    #[test]
    fn ничего_не_выбрано_значит_размер_неизвестен() {
        // Прямая ссылка («bv*+ba/b»): не «0 байт, точно»
        assert_eq!(Ladder::combined_size(None, None), None);
    }

    /// Настоящие форматы eDzmoroQosA (429 с): 10 языков на каждый itag, оригинал
    /// помечен только language_preference 10. Ссылки заменены на http://x —
    /// в настоящих есть IP пользователя.
    fn real_dubbed() -> (serde_json::Value, f64) {
        (
            json!([
                {"format_id": "233-4", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "id", "format_note": "Indonesia - dubbed-auto", "url": "http://x"},
                {"format_id": "233-9", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en-US", "language_preference": 10, "format_note": "American English - original, low (original)", "url": "http://x"},
                {"format_id": "234-9", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en-US", "language_preference": 10, "format_note": "American English - original, high (original)", "url": "http://x"},
                {"format_id": "139-9", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.5", "height": null, "width": null, "fps": null, "tbr": 48.796, "abr": 48.796, "filesize": 2614796, "filesize_approx": 2614770, "protocol": "https", "language": "en-US", "language_preference": 10, "dynamic_range": null, "format_note": "English (US) original (default), low", "audio_channels": 2, "url": "http://x"},
                {"format_id": "249-9", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 50.725, "abr": 50.725, "filesize": 2717488, "filesize_approx": 2717471, "protocol": "https", "language": "en-US", "language_preference": 10, "dynamic_range": null, "format_note": "English (US) original (default), low", "audio_channels": 2, "url": "http://x"},
                {"format_id": "250-9", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 70.579, "abr": 70.579, "filesize": 3781110, "filesize_approx": 3781102, "protocol": "https", "language": "en-US", "language_preference": 10, "dynamic_range": null, "format_note": "English (US) original (default), low", "audio_channels": 2, "url": "http://x"},
                {"format_id": "140-4", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "height": null, "width": null, "fps": null, "tbr": 129.486, "abr": 129.486, "filesize": 6938636, "filesize_approx": 6938604, "protocol": "https", "language": "id", "language_preference": -1, "dynamic_range": null, "format_note": "Indonesian, medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "140-9", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "height": null, "width": null, "fps": null, "tbr": 129.485, "abr": 129.485, "filesize": 6937453, "filesize_approx": 6937434, "protocol": "https", "language": "en-US", "language_preference": 10, "dynamic_range": null, "format_note": "English (US) original (default), medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "251-8", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 159.207, "abr": 159.207, "filesize": 8530739, "filesize_approx": 8530728, "protocol": "https", "language": "id", "language_preference": -1, "dynamic_range": null, "format_note": "Indonesian, medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "251-9", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 137.654, "abr": 137.654, "filesize": 7374493, "filesize_approx": 7374486, "protocol": "https", "language": "en-US", "language_preference": 10, "dynamic_range": null, "format_note": "English (US) original (default), medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "299", "ext": "mp4", "vcodec": "avc1.64002a", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "tbr": 1804.589, "abr": 0, "filesize": 96673236, "filesize_approx": 96673186, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "1080p60", "audio_channels": null, "url": "http://x"},
                {"format_id": "303", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "tbr": 1438.727, "abr": 0, "filesize": 77073717, "filesize_approx": 77073684, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "1080p60", "audio_channels": null, "url": "http://x"},
                {"format_id": "399", "ext": "mp4", "vcodec": "av01.0.09M.08", "acodec": "none", "height": 1080, "width": 1920, "fps": 60, "tbr": 725.007, "abr": 0, "filesize": 38839190, "filesize_approx": 38839168, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "1080p60", "audio_channels": null, "url": "http://x"},
                {"format_id": "308", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1440, "width": 2560, "fps": 60, "tbr": 4286.816, "abr": 0, "filesize": 229647997, "filesize_approx": 229647948, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "1440p60", "audio_channels": null, "url": "http://x"},
                {"format_id": "400", "ext": "mp4", "vcodec": "av01.0.12M.08", "acodec": "none", "height": 1440, "width": 2560, "fps": 60, "tbr": 1917.433, "abr": 0, "filesize": 102718325, "filesize_approx": 102718323, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "1440p60", "audio_channels": null, "url": "http://x"}
            ]),
            429.0,
        )
    }

    #[test]
    fn пресеты_берут_оригинал_а_не_индонезийский_дубляж() {
        // Пресеты выбирали 251-8 — индонезийский дубляж: битрейт выше, чем у оригинала 251-9.
        let (fmts, dur) = real_dubbed();
        let l = collapse(&fmts, Some(dur));
        let p = l.presets();
        for c in [&p.max_quality, &p.compact] {
            assert_eq!(c.audio.as_deref(), Some("251-9"), "{p:?}");
        }
        // Оригинальный AAC 140-9 — в списке, хотя Opus 251-9 толще на 8 кбит/с
        assert!(l.audio.iter().any(|a| a.format_id == "140-9" && a.original), "{:?}", l.audio);
        assert!(l.audio[0].original, "оригинал первым в списке");
        let a = l.audio.iter().find(|a| a.format_id == "251-8").expect("дубляж остаётся в списке");
        assert!(!a.original);
        assert_eq!(a.language.as_deref(), Some("id"));
    }

    #[test]
    fn оригинал_схлопнут_по_ступеням_а_hls_без_чисел_уходит() {
        let (fmts, dur) = real_dubbed();
        let l = collapse(&fmts, Some(dur));
        // Оригинал схлопнут по ступеням: medium (251-9) и low (250-9), плюс лучший AAC (140-9)
        let orig: Vec<&str> = l.audio.iter().filter(|a| a.original).map(|a| a.format_id.as_str()).collect();
        assert_eq!(orig, vec!["251-9", "140-9", "250-9"]);
        // Дорожки HLS без чисел исчезли — у тех же языков есть DASH с точным размером
        assert!(!l.audio.iter().any(|a| a.format_id.starts_with("233") || a.format_id.starts_with("234")));
        assert_eq!(l.audio.iter().find(|a| a.format_id == "251-9").unwrap().tier.as_deref(), Some("medium"));
    }

    /// Настоящие форматы TED iG9CE55wbtY (1203 с): исходник 240p, выше — только
    /// AI-апскейл YouTube (суффикс -sr, «720p, AI-upscaled»).
    fn real_ted() -> (serde_json::Value, f64) {
        (
            json!([
                {"format_id": "233", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en", "format_note": "Default, low", "url": "http://x"},
                {"format_id": "139-drc", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.5", "height": null, "width": null, "fps": null, "tbr": 48.788, "abr": 48.788, "filesize": 7339831, "filesize_approx": 7339764, "protocol": "https", "language": "en", "language_preference": -1, "dynamic_range": null, "format_note": "low, DRC", "audio_channels": 2, "url": "http://x"},
                {"format_id": "250", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 57.357, "abr": 57.357, "filesize": 8628105, "filesize_approx": 8628077, "protocol": "https", "language": "en", "language_preference": -1, "dynamic_range": null, "format_note": "low", "audio_channels": 2, "url": "http://x"},
                {"format_id": "140-drc", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "height": null, "width": null, "fps": null, "tbr": 129.476, "abr": 129.476, "filesize": 19477579, "filesize_approx": 19477495, "protocol": "https", "language": "en", "language_preference": -1, "dynamic_range": null, "format_note": "medium, DRC", "audio_channels": 2, "url": "http://x"},
                {"format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "height": null, "width": null, "fps": null, "tbr": 129.476, "abr": 129.476, "filesize": 19477579, "filesize_approx": 19477495, "protocol": "https", "language": "en", "language_preference": -1, "dynamic_range": null, "format_note": "medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "251", "ext": "webm", "vcodec": "none", "acodec": "opus", "height": null, "width": null, "fps": null, "tbr": 105.518, "abr": 105.518, "filesize": 15872842, "filesize_approx": 15872822, "protocol": "https", "language": "en", "language_preference": -1, "dynamic_range": null, "format_note": "medium", "audio_channels": 2, "url": "http://x"},
                {"format_id": "602", "ext": "mp4", "vcodec": "vp09.00.10.08", "acodec": "none", "height": 144, "width": 192, "fps": 15.0, "tbr": 77.072, "abr": 0, "protocol": "m3u8_native", "dynamic_range": "SDR", "url": "http://x"},
                {"format_id": "160", "ext": "mp4", "vcodec": "avc1.4d400c", "acodec": "none", "height": 144, "width": 192, "fps": 30, "tbr": 29.413, "abr": 0, "filesize": 4424543, "filesize_approx": 4424446, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "144p", "audio_channels": null, "url": "http://x"},
                {"format_id": "278", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 144, "width": 192, "fps": 30, "tbr": 65.594, "abr": 0, "filesize": 9867024, "filesize_approx": 9866977, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "144p", "audio_channels": null, "url": "http://x"},
                {"format_id": "394", "ext": "mp4", "vcodec": "av01.0.00M.08.0.110.06.01.06.0", "acodec": "none", "height": 144, "width": 192, "fps": 30, "tbr": 53.719, "abr": 0, "filesize": 8080810, "filesize_approx": 8080673, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "144p", "audio_channels": null, "url": "http://x"},
                {"format_id": "133", "ext": "mp4", "vcodec": "avc1.4d400d", "acodec": "none", "height": 240, "width": 320, "fps": 30, "tbr": 62.124, "abr": 0, "filesize": 9345066, "filesize_approx": 9344994, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "240p", "audio_channels": null, "url": "http://x"},
                {"format_id": "134", "ext": "mp4", "vcodec": "avc1.4d400d", "acodec": "none", "height": 240, "width": 320, "fps": 30, "tbr": 62.226, "abr": 0, "filesize": 9360444, "filesize_approx": 9360338, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "240p", "audio_channels": null, "url": "http://x"},
                {"format_id": "242", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 240, "width": 320, "fps": 30, "tbr": 70.244, "abr": 0, "filesize": 10566528, "filesize_approx": 10566453, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "240p", "audio_channels": null, "url": "http://x"},
                {"format_id": "395", "ext": "mp4", "vcodec": "av01.0.00M.08.0.110.06.01.06.0", "acodec": "none", "height": 240, "width": 320, "fps": 30, "tbr": 63.118, "abr": 0, "filesize": 9494651, "filesize_approx": 9494517, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "240p", "audio_channels": null, "url": "http://x"},
                {"format_id": "243-sr", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 360, "width": 480, "fps": 30, "tbr": 183.685, "abr": 0, "filesize": 27630846, "filesize_approx": 27630816, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "360p, AI-upscaled", "audio_channels": null, "url": "http://x"},
                {"format_id": "396-sr", "ext": "mp4", "vcodec": "av01.0.01M.08.0.110.06.01.06.0", "acodec": "none", "height": 360, "width": 480, "fps": 30, "tbr": 121.057, "abr": 0, "filesize": 18210013, "filesize_approx": 18209984, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "360p, AI-upscaled", "audio_channels": null, "url": "http://x"},
                {"format_id": "244-sr", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 480, "width": 640, "fps": 30, "tbr": 330.411, "abr": 0, "filesize": 49702075, "filesize_approx": 49702074, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "480p, AI-upscaled", "audio_channels": null, "url": "http://x"},
                {"format_id": "397-sr", "ext": "mp4", "vcodec": "av01.0.04M.08.0.110.06.01.06.0", "acodec": "none", "height": 480, "width": 640, "fps": 30, "tbr": 241.105, "abr": 0, "filesize": 36268200, "filesize_approx": 36268189, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "480p, AI-upscaled", "audio_channels": null, "url": "http://x"},
                {"format_id": "247-sr", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 720, "width": 960, "fps": 30, "tbr": 684.242, "abr": 0, "filesize": 102927185, "filesize_approx": 102927102, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "720p, AI-upscaled", "audio_channels": null, "url": "http://x"},
                {"format_id": "398-sr", "ext": "mp4", "vcodec": "av01.0.05M.08.0.110.06.01.06.0", "acodec": "none", "height": 720, "width": 960, "fps": 30, "tbr": 497.105, "abr": 0, "filesize": 74777004, "filesize_approx": 74776957, "protocol": "https", "language": null, "language_preference": -1, "dynamic_range": "SDR", "format_note": "720p, AI-upscaled", "audio_channels": null, "url": "http://x"}
            ]),
            1203.0,
        )
    }

    #[test]
    fn максимум_это_исходник_а_не_ai_апскейл() {
        // Настоящий баг: MaxQuality выбирал 247-sr, Compact — 398-sr
        let (fmts, dur) = real_ted();
        let l = collapse(&fmts, Some(dur));
        let p = l.presets();
        assert_eq!(p.max_quality.video.as_deref(), Some("242"), "лучший НАСТОЯЩИЙ — VP9 240p");
        assert!(!p.compact.video.as_deref().unwrap().ends_with("-sr"), "{p:?}");
        let upscaled: Vec<u32> = l.video.iter().filter(|r| r.upscaled).map(|r| r.height).collect();
        assert_eq!(upscaled, vec![720, 480, 360], "строки из одного апскейла помечены");
        assert!(l.video.iter().find(|r| r.height == 720).unwrap().variants.iter().all(|v| v.upscaled));
    }

    #[test]
    fn один_вариант_на_кодек_и_без_доминируемых_строк() {
        let (fmts, dur) = real_ted();
        let l = collapse(&fmts, Some(dur));
        let r240 = l.video.iter().find(|r| r.height == 240).unwrap();
        let h264: Vec<&str> =
            r240.variants.iter().filter(|v| v.codec == VideoCodec::H264).map(|v| v.format_id.as_str()).collect();
        assert_eq!(h264, vec!["134"], "пара 133/134 — один выбор H.264, а не два");
        // 144p30 (DASH) и 144p15 (HLS 602) — вторая строка доминируется первой
        let rows144: Vec<Option<u32>> = l.video.iter().filter(|r| r.height == 144).map(|r| r.fps).collect();
        assert_eq!(rows144, vec![Some(30)]);
        assert_eq!(r240.width, Some(320));
        // Звук TED: язык один, пометок нет — всё оригинал
        assert!(l.audio.iter().all(|a| a.original));
        assert_eq!(l.presets().max_quality.audio.as_deref(), Some("140"));
    }

    #[test]
    fn vimeo_звук_с_null_кодеком_и_cdn_дубли() {
        // Настоящие форматы player.vimeo.com/video/76979871: у звука acodec null, у каждого
        // потока два CDN.
        let fmts = json!([
            {"format_id": "hls-akfire_interconnect_quic-audio-low-English", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en", "format_note": "English, low", "url": "http://x"},
            {"format_id": "hls-fastly_skyfire-audio-low-English", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en", "format_note": "English, low", "url": "http://x"},
            {"format_id": "hls-akfire_interconnect_quic-audio-high-English", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en", "format_note": "English, high", "url": "http://x"},
            {"format_id": "hls-fastly_skyfire-audio-high-English", "ext": "mp4", "vcodec": "none", "tbr": null, "abr": null, "protocol": "m3u8_native", "language": "en", "format_note": "English, high", "url": "http://x"},
            {"format_id": "hls-akfire_interconnect_quic-2644", "ext": "mp4", "vcodec": "avc1.64001F", "acodec": "none", "height": 720, "width": 1280, "fps": 23.976, "tbr": 2644.0, "abr": 0, "protocol": "m3u8_native", "dynamic_range": "SDR", "url": "http://x"},
            {"format_id": "hls-fastly_skyfire-2644", "ext": "mp4", "vcodec": "avc1.64001F", "acodec": "none", "height": 720, "width": 1280, "fps": 23.976, "tbr": 2644.0, "abr": 0, "protocol": "m3u8_native", "dynamic_range": "SDR", "url": "http://x"}
        ]);
        let l = collapse(&fmts, Some(62.0));
        assert_eq!(l.video.len(), 1);
        assert_eq!(l.video[0].variants.len(), 1, "CDN-дубль схлопнут");
        let audio: Vec<&str> = l.audio.iter().map(|a| a.tier.as_deref().unwrap_or("")).collect();
        assert_eq!(audio, vec!["high", "low"], "ступени из подписи, без битрейта");
        let p = l.presets();
        assert!(p.max_quality.audio.as_deref().unwrap().contains("audio-high"), "пресет больше не немой: {p:?}");
    }

    #[test]
    fn только_совмещённые_форматы_становятся_видео() {
        let fmts = json!([
            {"format_id": "http-720p", "url": "http://x", "vcodec": "avc1.64001F", "acodec": "mp4a.40.2", "height": 720, "width": 1280, "fps": 30, "tbr": 3000.0, "ext": "mp4"}
        ]);
        let l = collapse(&fmts, Some(60.0));
        assert_eq!(l.video.len(), 1);
        assert!(l.video[0].variants[0].combined);
        let p = l.presets();
        assert_eq!(p.max_quality, Choice { video: Some("http-720p".into()), audio: None }, "звук уже внутри");
    }

    #[test]
    fn прямая_ссылка_без_кодеков_даёт_лучшее_доступное() {
        // Настоящий формат https://www.w3schools.com/html/mov_bbb.mp4: оба кодека null
        let fmts = json!([{"format_id": "mp4", "url": "http://x", "vcodec": null, "acodec": null, "ext": "mp4"}]);
        let l = collapse(&fmts, None);
        assert!(l.video.is_empty() && l.audio.is_empty());
        assert_eq!(l.presets().max_quality, Choice { video: None, audio: None });
    }

    #[test]
    fn неназванный_кодек_не_прячет_видео() {
        // Как у archive.org (кадр и размер есть, кодеков нет) и у HLS без CODECS (звук отдельно)
        let file = |id: &str, w: u32, h: u32| json!({"format_id": id, "url": "http://x", "ext": "mp4", "width": w, "height": h, "filesize": 1000 * h});
        let hevc = crate::convert::HevcSupport { main: true, main10: true };
        let mut files = collapse(&json!([file("0", 640, 480), file("1", 320, 240)]), Some(60.0));
        files.add_conversions(Some(60.0), hevc);
        let rows: Vec<_> = files.video.iter().map(|r| (r.height, r.variants.len(), r.variants[0].combined)).collect();
        assert_eq!(rows, [(480, 1, true), (240, 1, true)], "конвертации нет: внутри может быть H.264");

        let hls = json!([
            {"format_id": "v", "url": "http://x", "ext": "mp4", "vcodec": null, "acodec": "none", "height": 720, "width": 1280},
            {"format_id": "a", "url": "http://x", "ext": "mp4", "vcodec": "none", "acodec": null}
        ]);
        let l = collapse(&hls, Some(60.0));
        assert_eq!((l.video.len(), l.audio.len()), (1, 1));
        assert!(!l.video[0].variants[0].combined, "звук к нему — отдельной дорожкой");
    }

    #[test]
    fn контейнер_склейки_как_у_ytdlp() {
        // Живые наблюдения: 244+249 → webm, 244+140 → mkv, 298+140 → mp4
        assert_eq!(compatible_ext(&[Some("vp9")], &[Some("opus")], &["webm"], &["webm"]), "webm");
        assert_eq!(compatible_ext(&[Some("vp9")], &[Some("mp4a.40.2")], &["webm"], &["m4a"]), "mkv");
        assert_eq!(compatible_ext(&[Some("avc1.4d4020")], &[Some("mp4a.40.2")], &["mp4"], &["m4a"]), "mp4");
        // AV1+Opus уходит в webm, хотя у 401 ext — mp4 (так в исходнике)
        assert_eq!(compatible_ext(&[Some("av01.0.13M.08")], &[Some("opus")], &["mp4"], &["webm"]), "webm");
        // Vimeo: acodec null — решает сравнение расширений
        assert_eq!(compatible_ext(&[Some("avc1.64001F")], &[None], &["mp4"], &["mp4"]), "mp4");
        assert_eq!(compatible_ext(&[Some("vp9"), Some("av01")], &[Some("opus")], &["webm", "mp4"], &["webm"]), "mkv");
    }

    #[test]
    fn предсказанный_контейнер_по_идентификаторам() {
        let (fmts, _) = real_ted();
        assert_eq!(predicted_ext(&fmts, Some("278"), Some("250")).as_deref(), Some("webm"));
        assert_eq!(predicted_ext(&fmts, Some("278"), Some("140")).as_deref(), Some("mkv"));
        assert_eq!(predicted_ext(&fmts, Some("160"), Some("140")).as_deref(), Some("mp4"));
        assert_eq!(predicted_ext(&fmts, None, Some("140")).as_deref(), Some("m4a"));
        assert_eq!(predicted_ext(&fmts, Some("нет-такого"), None), None);
    }

    #[test]
    fn сериализация_совпадает_с_контрактом() {
        let (fmts, dur) = real_ted();
        let l = collapse(&fmts, Some(dur));
        let v = serde_json::to_value(&l).unwrap();
        let row = &v["video"][0];
        for k in ["height", "width", "fps", "hdr", "upscaled", "variants"] {
            assert!(row.get(k).is_some(), "в VideoRow нет {k}");
        }
        for k in ["format_id", "codec", "bitrate", "bitrate_is_average", "size", "ext", "combined", "upscaled"] {
            assert!(row["variants"][0].get(k).is_some(), "в VideoVariant нет {k}");
        }
        for k in ["format_id", "codec", "bitrate", "channels", "language", "size", "tier", "ext", "original"] {
            assert!(v["audio"][0].get(k).is_some(), "в AudioRow нет {k}");
        }
        assert_eq!(row["variants"][0]["size"]["kind"], "exact");
    }
}
