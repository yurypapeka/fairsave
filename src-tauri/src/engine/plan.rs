//! План задания до запуска yt-dlp: инструменты, длина имени, запись в папку, место на диске.

use std::path::Path;

use super::probes::{safe_id, ProbeMeta, PROBE_FRESH};
use super::{DownloadRequest, Engine};
use crate::download::{Convert, Job, SponsorMode};
use crate::extract::{self, Failed, Failure, SponsorSegment, ToolKind};
use crate::files::now_secs;
use crate::formats::{self, Ladder};
use crate::tools::Tools;
use crate::{disk, proc};

impl Engine {
    /// Превратить запрос окна в задание: проверить папку, диапазон, инструменты и место, решить
    /// про JSON пробы и `-copypriorss`.
    pub(super) fn plan(&self, req: &DownloadRequest) -> Result<Job, Failed> {
        let out_dir = req.out_dir.clone();
        check_writable(&out_dir)?;

        let probe = req.probe_id.as_deref().and_then(safe_id).and_then(|id| self.load_probe(&id));
        let duration = probe.as_ref().and_then(|(_, m)| m.duration);
        let section = match req.section {
            Some(s) => validate_section(s, duration)?,
            None => None,
        };

        // «Лучшее доступное» (ничего не выбрано) — это видео: селектор «bv*+ba/b» берёт
        // картинку, если она есть.
        let has_video = req.video.is_some() || req.audio.is_none();
        // Субтитры отрезку режем сами (section.rs): yt-dlp положил бы в отрывок все реплики ролика.
        let subtitles = req.subtitles.clone().filter(|_| has_video);
        let stored = probe.as_ref().map(|(_, m)| m.segments.clone()).unwrap_or_default();
        let sponsorblock = sponsor_mode(req.sponsorblock, section, probe.as_ref().map(|(_, m)| m), &stored);
        // Конвертировать есть что, только когда есть картинка
        let convert = req.convert.filter(|_| has_video);

        // JSON пробы — только когда он нужен, и один раз: файл бывает почти в мегабайт (TED).
        let probe_cell = std::cell::OnceCell::new();
        let probe_json = || {
            probe_cell
                .get_or_init(|| {
                    probe
                        .as_ref()
                        .and_then(|(p, _)| std::fs::read(p).ok())
                        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                })
                .as_ref()
        };

        // Инструменты — до запуска: без ffmpeg склейка даёт немое видео с кодом 0, HLS одним
        // форматом — MPEG-TS под .mp4 (formats::single_hls). Главы SponsorBlock и субтитры — тоже ffmpeg.
        let merging = req.video.is_some() && req.audio.is_some();
        let tools = self.tools();
        let hls = tools.ffmpeg.is_none()
            && probe_json().is_some_and(|j| formats::single_hls(j, req.video.as_deref(), req.audio.as_deref()));
        let needs_ffmpeg =
            merging || section.is_some() || subtitles.is_some() || sponsorblock.is_some() || hls || convert.is_some();
        check_tools(&tools, needs_ffmpeg, convert)?;
        // Место — до скачивания. Размер — тот же, что на «Скачать»; неизвестен — не проверяем
        let sizes = probe_json().and_then(|j| {
            selected_sizes(j, duration, req.video.as_deref(), req.audio.as_deref(), convert.is_some(), section)
        });
        if let Some(sizes) = sizes {
            check_space(&self.jobs_dir(), &out_dir, &sizes)?;
        }

        let id = safe_id(&req.job_id).unwrap_or_else(|| format!("job-{}-{}", std::process::id(), now_secs()));
        let mut stem = extract::sanitize_stem(&req.file_stem);
        let suffix = section.map(|(a, b)| format!(" ({}-{})", clock(a), clock(b)));
        if let Some(sfx) = &suffix {
            stem = stem.strip_suffix(sfx.as_str()).unwrap_or(&stem).to_owned();
        }
        // Windows без LongPathsEnabled не открывает пути длиннее 259 знаков. На Windows не проверено.
        if cfg!(windows) {
            let folder = utf16_len(&out_dir.to_string_lossy());
            let budget = windows_stem_budget(folder, suffix.as_deref().map_or(0, utf16_len));
            stem = extract::fit_stem(&stem, budget);
        }
        if let Some(sfx) = &suffix {
            stem.push_str(sfx);
        }

        let fresh = probe
            .as_ref()
            .filter(|(_, m)| now_secs().saturating_sub(m.created) < PROBE_FRESH.as_secs())
            .map(|(p, _)| p.clone());

        // Контейнер обрезки: -copypriorss:a 0 проверен только на webm/mkv.
        let copypriorss = section.is_some()
            && probe_json()
                .and_then(|j| formats::predicted_ext(&j["formats"], req.video.as_deref(), req.audio.as_deref()))
                .map(|ext| ext == "webm" || ext == "mkv")
                .unwrap_or(false);

        let mut job = Job::new(id, req.url.clone(), out_dir, stem, self.jobs_dir());
        job.info_json = fresh;
        job.video = req.video.clone();
        job.audio = req.audio.clone();
        job.editor_ready = req.editor_ready;
        job.convert = convert;
        job.section = section;
        job.copypriorss = copypriorss;
        job.subtitles = subtitles;
        job.sponsorblock = sponsorblock;
        if section.is_some() && sponsorblock.is_some() {
            job.sponsor_segments = stored;
        }
        Ok(job)
    }
}

/// Какие вставки SponsorBlock отдать заданию. Целому ролику — флаги yt-dlp, и только если
/// вставки есть (иначе лишний запрос к API). Отрезку — только метки по вставкам пробы,
/// задевающим его: yt-dlp дал бы отрывку абсолютные времена. Вырезать в отрезке — после smart-cut.
fn sponsor_mode(
    asked: Option<SponsorMode>,
    section: Option<(f64, f64)>,
    probe: Option<&ProbeMeta>,
    stored: &[SponsorSegment],
) -> Option<SponsorMode> {
    match section {
        None => asked.filter(|_| !matches!(probe.map(|m| m.sponsor_segments), Some(Some(0)))),
        Some((from, to)) => {
            asked.filter(|m| *m == SponsorMode::Mark).filter(|_| stored.iter().any(|s| s.end > from && s.start < to))
        }
    }
}

/// Нужные заданию инструменты — до запуска, а не после скачивания.
fn check_tools(tools: &Tools, needs_ffmpeg: bool, convert: Option<Convert>) -> Result<(), Failed> {
    if needs_ffmpeg && tools.ffmpeg.is_none() {
        return Err(Failed::new(Failure::MissingTool { tool: ToolKind::Ffmpeg }, "ffmpeg was not found"));
    }
    // Кодировщика нет вовсе — сразу, а не после скачивания (глубину проверит сам шаг)
    if let (Some(Convert::Hevc), Some(ffmpeg)) = (convert, tools.ffmpeg.as_deref()) {
        let support = proc::blocking(|| crate::convert::support(ffmpeg));
        if !support.main && !support.main10 {
            return Err(Failed::new(
                Failure::ConversionFailed { detail: "no hardware HEVC encoder".into() },
                "hevc_videotoolbox can't encode on this computer",
            ));
        }
    }
    Ok(())
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// Сколько знаков (UTF-16) остаётся имени до суффикса обрезки на Windows: MAX_PATH — 259
/// без NUL; хвост — «\\» после папки, « (99)» и «.webm». Меньше 24 не ужимаем: такое имя уже ничего
/// не говорит.
fn windows_stem_budget(folder: usize, suffix: usize) -> usize {
    259usize.saturating_sub(folder + 1 + suffix + " (99).webm".len()).max(24)
}

/// Папка существует и в неё можно писать. Пробная запись ловит TCC на macOS
/// («Operation not permitted») до того, как yt-dlp скачает гигабайт впустую.
fn check_writable(dir: &Path) -> Result<(), Failed> {
    let missing = || Err(Failed::new(Failure::FolderMissing, format!("the folder doesn't exist: {}", dir.display())));
    match std::fs::metadata(dir) {
        Ok(m) if m.is_dir() => {}
        // Папки нет вовсе (диск отключён, папку перенесли) — это не запрет записи
        Ok(_) => return missing(),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
            return missing()
        }
        // Заглянуть не дают — это запрет, а не «папки нет»: TCC отвечает EPERM уже на stat
        // подпапки «Рабочего стола», права родителя — EACCES (is_dir() глотает любую ошибку).
        Err(e) => return Err(Failed::new(Failure::FolderNotWritable, format!("can't open {}: {e}", dir.display()))),
    }
    let probe = dir.join(format!(".fairsave-write-test-{}", std::process::id()));
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            // Открытый файл WebDAV не удаляет
            drop(file);
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(Failed::new(Failure::FolderNotWritable, format!("can't write to {}: {e}", dir.display()))),
    }
}

/// Сколько займёт задание — по тем же оценкам, что окно показывает на «Скачать».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sizes {
    /// Скачанное: дорожки или отрезок (размер варианта у формата, у HLS — по битрейту)
    source: u64,
    /// HEVC-конвертация — по правилу битрейта convert.rs, как у строки «HEVC»
    converted: Option<u64>,
}

impl Sizes {
    /// Пик папки задания: скачанное и ещё одна его копия — склейка, перепаковка, главы и
    /// субтитры пишут файл рядом со старым, конвертация — свой рядом с исходником.
    fn temp_peak(&self) -> u64 {
        self.source.saturating_add(self.source.max(self.converted.unwrap_or(0)))
    }

    /// Что ляжет в папку сохранения.
    fn file(&self) -> u64 {
        self.converted.unwrap_or(self.source)
    }
}

/// Размер выбранного по пробе. None — что-то неизвестно (ничего не выбрано — «лучшее
/// доступное», формата нет в свёртке, размера у формата нет, у отрезка нет длины ролика):
/// тогда место не проверяем.
fn selected_sizes(
    json: &serde_json::Value,
    duration: Option<f64>,
    video: Option<&str>,
    audio: Option<&str>,
    convert: bool,
    section: Option<(f64, f64)>,
) -> Option<Sizes> {
    let ladder = formats::collapse(&json["formats"], duration);
    let video = match video {
        Some(id) => Some(ladder.video_variant(id)?),
        None => None,
    };
    let audio = match audio {
        Some(id) => Some(ladder.audio.iter().find(|a| a.format_id == id)?),
        None => None,
    };
    let (bytes, _) = Ladder::combined_size(video.map(|(_, v)| v), audio)?;
    let d = duration.filter(|d| *d > 0.0);
    // Отрезок — его доля, как у окна (sizeOf в form.ts)
    let share = match section {
        Some((from, to)) => (to - from) / d?,
        None => 1.0,
    };
    let converted = match (convert, video) {
        (false, _) => None,
        (true, Some((row, _))) => Some(formats::hevc_bytes(row, d?)),
        (true, None) => return None,
    };
    let part = |b: u64| (b as f64 * share) as u64;
    Some(Sizes { source: part(bytes), converted: converted.map(part) })
}

/// Где не хватает места: `(in_output, нужно, свободно)`. Папке задания (кэш на системном
/// диске) нужен пик, папке сохранения на другом диске — только готовый файл; на том же
/// диске перенос — переименование. Свободное не узнать — не проверяем.
fn space_shortage(
    sizes: &Sizes,
    temp_free: Option<u64>,
    out_free: Option<u64>,
    same: bool,
) -> Option<(bool, u64, u64)> {
    if let Some(free) = temp_free.filter(|free| *free < sizes.temp_peak()) {
        return Some((false, sizes.temp_peak(), free));
    }
    if same {
        return None;
    }
    out_free.filter(|free| *free < sizes.file()).map(|free| (true, sizes.file(), free))
}

/// «На диске не хватает места» — до скачивания, по оценке размера.
fn check_space(jobs: &Path, out: &Path, sizes: &Sizes) -> Result<(), Failed> {
    let same = disk::same_volume(jobs, out).unwrap_or(false);
    let out_free = if same { None } else { disk::available(out) };
    let Some((in_output, need, free)) = space_shortage(sizes, disk::available(jobs), out_free, same) else {
        return Ok(());
    };
    let gb = |b: u64| {
        if b >= 1_000_000_000 {
            format!("{:.2} GB", b as f64 / 1e9)
        } else {
            format!("{:.0} MB", b as f64 / 1e6)
        }
    };
    let detail = if in_output {
        format!(
            "not enough space on the disk of {}: the file needs about {}, {} free",
            out.display(),
            gb(need),
            gb(free)
        )
    } else {
        format!(
            "not enough space on the system disk: the download needs about {} in {}, {} free",
            gb(need),
            jobs.display(),
            gb(free)
        )
    };
    Err(Failed::new(Failure::NoDiskSpace { in_output }, detail))
}

/// Проверить диапазон обрезки: yt-dlp принимает бессмыслицу (`*20-10`, начало за концом
/// видео) и рапортует успех с битым файлом. Весь диапазон — это не обрезка.
fn validate_section((from, to): (f64, f64), duration: Option<f64>) -> Result<Option<(f64, f64)>, Failed> {
    let bad = |why: &str| {
        let d = format!("invalid clip range {from}–{to}: {why}");
        Err(Failed::new(Failure::ClipEmpty, d))
    };
    if !from.is_finite() || !to.is_finite() {
        return bad("not a number");
    }
    let round = |x: f64| (x * 1000.0).round() / 1000.0;
    let (from, mut to) = (round(from), round(to));
    if from < 0.0 {
        return bad("starts before the video");
    }
    if let Some(d) = duration {
        if from >= d {
            return bad("starts after the end");
        }
        if to > d {
            to = round(d);
        }
    }
    if to - from < 1.0 {
        return bad("shorter than 1 s");
    }
    if let Some(d) = duration {
        if from <= 0.0005 && to >= d - 0.0005 {
            return Ok(None);
        }
    }
    Ok(Some((from, to)))
}

/// «1m05s», «1h02m03s» — суффикс имени обрезанного файла, ровно как `trimSuffix` в окне
/// (src/lib/format.ts). Доли секунды отбрасываются; совпавшие имена разведёт `unique_stem`.
fn clock(secs: f64) -> String {
    let s = secs.max(0.0).floor() as u64;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}h{m:02}m{sec:02}s")
    } else {
        format!("{m}m{sec:02}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::SubtitleChoice;
    use crate::engine::tests::engine;
    use crate::extract::Recovery;
    use crate::testutil::scratch;

    #[test]
    fn имя_на_windows_укладывается_в_max_path() {
        let folder = utf16_len(r"C:\Users\yury\Videos\Проекты\Клиент\2026\12\Исходники");
        let suffix = " (0m05s-1m05s)";
        let budget = windows_stem_budget(folder, utf16_len(suffix));
        assert_eq!(folder + 1 + budget + utf16_len(suffix) + " (99).webm".len(), 259);
        assert!(budget >= 180, "заголовок YouTube — до 100 знаков: {budget}");
        assert_eq!(windows_stem_budget(300, 0), 24);
    }

    /// (случай, диапазон, длина ролика, результат).
    #[test]
    fn диапазон_обрезки_проверяется() {
        let d = Some(634.566);
        type Case = (&'static str, (f64, f64), Option<f64>, Option<Option<(f64, f64)>>);
        let cases: &[Case] = &[
            ("обычный", (60.0, 75.0), d, Some(Some((60.0, 75.0)))),
            // *20-10, *700-710, NaN — всё это yt-dlp принимал и рапортовал успех
            ("конец раньше начала", (20.0, 10.0), d, None),
            ("за длиной", (700.0, 710.0), d, None),
            ("NaN", (f64::NAN, 5.0), d, None),
            ("короче секунды", (10.0, 10.5), d, None),
            ("конец за длиной прижимается", (630.0, 640.0), d, Some(Some((630.0, 634.566)))),
            ("весь диапазон — не обрезка", (0.0, 634.566), d, Some(None)),
            ("три знака после запятой", (0.1 + 0.2, 5.0), None, Some(Some((0.3, 5.0)))),
        ];
        for (label, range, len, want) in cases {
            assert_eq!(validate_section(*range, *len).ok(), *want, "{label}");
        }
    }

    #[test]
    fn суффикс_обрезки_читается() {
        for (secs, want) in [
            (65.0, "1m05s"),
            (150.0, "2m30s"),
            (3723.0, "1h02m03s"),
            (45.0, "0m45s"),
            (5.5, "0m05s"),
            (0.0, "0m00s"),
            (60.0, "1m00s"),
        ] {
            assert_eq!(clock(secs), want, "{secs} с");
        }
    }

    fn req(out: &Path, video: Option<&str>, audio: Option<&str>) -> DownloadRequest {
        serde_json::from_value(serde_json::json!({
            "job_id": "j1", "probe_id": null, "url": "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "video": video, "audio": audio, "out_dir": out, "file_stem": "Big Buck Bunny [aqz-KE-bpKQ]",
            "editor_ready": false, "section": null, "subtitles": null, "sponsorblock": null
        }))
        .unwrap()
    }

    /// (случай, видео, звук, вставки, конвертация, нужен ли ffmpeg). Без ffmpeg склейка прошла бы с кодом 0,
    /// пустым stderr и двумя отдельными файлами — немое видео под видом успеха.
    #[test]
    fn чему_нужен_ffmpeg() {
        let cases = [
            ("склейка", Some("278"), Some("250"), None, false, true),
            ("одна дорожка", Some("18"), None, None, false, false),
            ("вырезание вставок", Some("278"), None, Some(SponsorMode::Remove), false, true),
            // Одной дорожке ffmpeg не нужен, но перекодировать нечем — отказ сразу, а не после скачивания
            ("конвертация", Some("315"), None, None, true, true),
            // Картинки нет, конвертировать нечего: запрос идёт без неё
            ("только звук", None, Some("251"), None, true, false),
        ];
        let dir = scratch("plan-tools");
        let e = engine(&dir, &[]);
        for (label, video, audio, sponsorblock, convert, needed) in cases {
            let mut r = req(&dir, video, audio);
            (r.sponsorblock, r.editor_ready, r.convert) = (sponsorblock, convert, convert.then_some(Convert::Hevc));
            match e.plan(&r) {
                Ok(job) => assert!(!needed && job.convert.is_none(), "{label}"),
                Err(err) => {
                    assert_eq!(err.failure, Failure::MissingTool { tool: ToolKind::Ffmpeg }, "{label}");
                    assert!(needed, "{label}");
                }
            }
        }
    }

    #[test]
    fn пропавшая_папка_это_не_запрет_системы() {
        // Внешний SSD отключили: это не «macOS не разрешила запись» (FolderNotWritable)
        let dir = scratch("plan-gone");
        let e = engine(&dir, &[]);
        let err = e.plan(&req(&dir.join("Footage"), Some("18"), None)).unwrap_err();
        assert_eq!(err.failure, Failure::FolderMissing);
        assert_eq!(err.failure.recovery(), Recovery::FixLocally, "то же действие: выбрать другую папку");
        assert!(err.detail.contains("doesn't exist"), "{}", err.detail);
    }

    #[cfg(unix)]
    #[test]
    fn папка_за_запретом_не_пропавшая() {
        // Папка на месте, но stat отвечает EACCES (у родителя нет права поиска), как TCC — EPERM:
        // это запрет, а не «Этой папки больше нет».
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("plan-locked");
        let footage = dir.join("locked").join("Footage");
        std::fs::create_dir_all(&footage).unwrap();
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o000)).unwrap();
        let e = engine(&dir, &[]);
        let got = e.plan(&req(&footage, Some("18"), None)).map(|_| ()).unwrap_err();
        std::fs::set_permissions(dir.join("locked"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(got.failure, Failure::FolderNotWritable, "{}", got.detail);
        assert!(got.detail.contains("ermission denied"), "{}", got.detail);
    }

    #[test]
    fn лучшее_доступное_несёт_субтитры() {
        // Страница с <video> и <track kind=subtitles> (HTML5MediaEmbed): «лучшее доступное» —
        // видео (селектор «bv*+ba/b»), субтитры остаются; у звука их нет.
        let dir = scratch("plan-subs");
        let e = engine(&dir, &["ffmpeg"]);
        let mut r = req(&dir, None, None);
        r.subtitles = Some(crate::download::SubtitleChoice { lang: "en".into(), auto: false });
        assert_eq!(e.plan(&r).unwrap().subtitles.map(|s| s.lang).as_deref(), Some("en"));
        r.audio = Some("251".into());
        assert!(e.plan(&r).unwrap().subtitles.is_none(), "в звук субтитры не встраиваются");
    }

    #[test]
    fn hls_без_ffmpeg_требует_ffmpeg_до_запуска() {
        // Настоящий -J локального VOD HLS: без ffmpeg yt-dlp сохранил бы MPEG-TS под .mp4 с
        // кодом 0 — «готово» на файле, который не откроется.
        let dir = scratch("plan-hls");
        let raw = include_str!("../../tests/fixtures/probe-generic-hls.json");
        let json: serde_json::Value = serde_json::from_str(raw).unwrap();
        let bare = engine(&dir, &[]);
        bare.save_probe("p-hls", raw, &extract::parse_media(&json), None);
        let mut r = req(&dir, Some("0"), None);
        r.probe_id = Some("p-hls".into());
        let err = bare.plan(&r).unwrap_err();
        assert_eq!(err.failure, Failure::MissingTool { tool: ToolKind::Ffmpeg });
        // «Лучшее доступное» (ничего не выбрано) — то же: проба выбрала тот же HLS
        r.video = None;
        assert_eq!(bare.plan(&r).unwrap_err().failure, Failure::MissingTool { tool: ToolKind::Ffmpeg });
        // С ffmpeg FixupM3u8 перепакует — ничего не требуем
        let with = engine(&dir, &["ffmpeg"]);
        assert!(with.plan(&r).is_ok());
        // Без JSON пробы план не знает протокола — остаётся страховка Downloader
        r.probe_id = None;
        assert!(bare.plan(&r).is_ok());
    }

    #[test]
    fn обрезка_получает_суффикс() {
        let dir = scratch("plan2");
        let e = engine(&dir, &["ffmpeg"]);
        let mut r = req(&dir, Some("244"), Some("250"));
        r.section = Some((60.0, 75.0));
        // Субтитры отрезку режем сами (section.rs) — они остаются в задании
        r.subtitles = Some(SubtitleChoice { lang: "en".into(), auto: false });
        let job = e.plan(&r).unwrap();
        assert_eq!(job.stem, "Big Buck Bunny [aqz-KE-bpKQ] (1m00s-1m15s)");
        assert_eq!(job.subtitles, r.subtitles);
        std::fs::write(dir.join("Big Buck Bunny [aqz-KE-bpKQ] (1m00s-1m15s).webm"), b"x").unwrap();
        assert_eq!(e.plan(&r).unwrap().stem, job.stem, "номер занятому имени даёт перенос в папку");
    }

    #[test]
    fn место_по_размерам_кнопки_скачать() {
        let probe = serde_json::json!({"formats": [
            {"format_id":"315","url":"http://x","vcodec":"vp9","acodec":"none","width":3840,"height":2160,
             "fps":60,"tbr":17174.188,"filesize":1362000000i64,"ext":"webm","dynamic_range":"SDR"},
            {"format_id":"299","url":"http://x","vcodec":"avc1.64002a","acodec":"none","width":1920,"height":1080,
             "fps":60,"tbr":3247.8,"filesize":258000000i64,"ext":"mp4","dynamic_range":"SDR"},
            {"format_id":"140","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":129.4,
             "audio_channels":2,"filesize":10300000,"format_note":"medium","ext":"m4a"},
        ]});
        let d = Some(635.0);
        // Склейка — сумма дорожек, как на «Скачать»
        assert_eq!(
            selected_sizes(&probe, d, Some("299"), Some("140"), false, None),
            Some(Sizes { source: 268_300_000, converted: None })
        );
        // Отрезок — его доля
        assert_eq!(
            selected_sizes(&probe, d, Some("299"), Some("140"), false, Some((0.0, 317.5))).unwrap().source,
            134_150_000
        );
        // HEVC 4K60 — 40 Мбит/с за длительность, как у строки «HEVC»
        let hevc = selected_sizes(&probe, d, Some("315"), Some("140"), true, None).unwrap();
        assert_eq!(hevc.converted, Some((40_000.0 * 1000.0 / 8.0 * 635.0) as u64));
        // Неизвестное не проверяем
        assert_eq!(selected_sizes(&probe, d, None, None, false, None), None, "«лучшее доступное»");
        assert_eq!(selected_sizes(&probe, d, Some("999"), Some("140"), false, None), None, "формата нет в свёртке");
        assert_eq!(
            selected_sizes(&probe, None, Some("299"), Some("140"), false, Some((0.0, 10.0))),
            None,
            "отрезок без длины ролика"
        );
    }

    #[test]
    fn где_не_хватает_места() {
        let s = Sizes { source: 1_000, converted: None };
        // Хватает: на пике — дорожки и склеенная копия
        assert_eq!(space_shortage(&s, Some(2_000), Some(1_000), false), None);
        // Системный диск (папка задания) — пик; другая папка сохранения не поможет
        assert_eq!(space_shortage(&s, Some(1_999), Some(10_000), false), Some((false, 2_000, 1_999)));
        // Папка на другом диске — ей только готовый файл
        assert_eq!(space_shortage(&s, Some(2_000), Some(999), false), Some((true, 1_000, 999)));
        // Тот же диск: перенос — переименование, хватает пика
        assert_eq!(space_shortage(&s, Some(2_000), None, true), None);
        assert_eq!(space_shortage(&s, Some(1_500), None, true), Some((false, 2_000, 1_500)));
        // Конвертация: на пике исходник и HEVC рядом, в папку — HEVC
        let c = Sizes { source: 1_000, converted: Some(2_300) };
        assert_eq!(space_shortage(&c, Some(3_299), Some(10_000), false), Some((false, 3_300, 3_299)));
        assert_eq!(space_shortage(&c, Some(3_300), Some(2_299), false), Some((true, 2_300, 2_299)));
        // Свободное не узнать — не проверяем
        assert_eq!(space_shortage(&s, None, None, false), None);
    }

    #[test]
    fn нет_места_отказ_до_скачивания() {
        let dir = scratch("plan-space");
        let e = engine(&dir, &["ffmpeg"]);
        // Дорожка на 4 ЭБ: столько не бывает свободно ни на одном диске
        let raw = r#"{"id": "x", "title": "t", "duration": 600.0, "extractor": "youtube", "formats": [
            {"format_id":"137","url":"http://x","vcodec":"avc1.640028","acodec":"none","width":1920,"height":1080,
             "fps":30,"tbr":4000,"filesize":4000000000000000000,"ext":"mp4"},
            {"format_id":"140","url":"http://x","vcodec":"none","acodec":"mp4a.40.2","abr":129.4,
             "audio_channels":2,"filesize":10300000,"ext":"m4a"}]}"#;
        let media = extract::parse_media(&serde_json::from_str(raw).unwrap());
        e.save_probe("p-space", raw, &media, None);
        let mut r = req(&dir, Some("137"), Some("140"));
        r.probe_id = Some("p-space".into());
        // Папка задания и папка сохранения на одном диске — не хватает системного
        let err = e.plan(&r).unwrap_err();
        assert_eq!(err.failure, Failure::NoDiskSpace { in_output: false });
        assert!(err.detail.contains("not enough space on the system disk"), "{}", err.detail);
        // Звук на 10 МБ помещается — задание планируется
        let job = e.plan(&req_probe(&dir, None, Some("140"), "p-space")).unwrap();
        assert_eq!(job.audio.as_deref(), Some("140"));
    }

    fn req_probe(out: &Path, video: Option<&str>, audio: Option<&str>, probe: &str) -> DownloadRequest {
        let mut r = req(out, video, audio);
        r.probe_id = Some(probe.into());
        r
    }

    /// Отрезку — только метки и только по вставкам пробы, задевающим его (section.rs);
    /// вырезать в отрезке — после smart-cut.
    #[test]
    fn метки_вставок_отрезку_по_вставкам_пробы() {
        let dir = scratch("plan-sb");
        let e = engine(&dir, &["ffmpeg"]);
        let raw = r#"{"id": "eDzmoroQosA", "title": "t", "duration": 429.0, "extractor": "youtube", "formats": []}"#;
        let mut media = extract::parse_media(&serde_json::from_str(raw).unwrap());
        let seg = extract::SponsorSegment { start: 316.8, end: 393.5, category: "sponsor".into() };
        media.sponsor_segments = vec![seg.clone()];
        e.save_probe("p-sb", raw, &media, Some(1));
        let mut r = req(&dir, Some("244"), Some("250"));
        r.probe_id = Some("p-sb".into());
        r.sponsorblock = Some(SponsorMode::Mark);
        // Целому ролику — флагами yt-dlp, вставки ему не нужны
        let job = e.plan(&r).unwrap();
        assert_eq!(job.sponsorblock, Some(SponsorMode::Mark));
        assert!(job.sponsor_segments.is_empty());
        // Отрезок задевает вставку — метки по ней
        r.section = Some((300.0, 330.0));
        let job = e.plan(&r).unwrap();
        assert_eq!(job.sponsorblock, Some(SponsorMode::Mark));
        assert_eq!(job.sponsor_segments, vec![seg]);
        // Не задевает — меток нет
        r.section = Some((60.0, 90.0));
        let job = e.plan(&r).unwrap();
        assert_eq!(job.sponsorblock, None);
        assert!(job.sponsor_segments.is_empty());
        // Вырезать в отрезке — нет
        r.section = Some((300.0, 330.0));
        r.sponsorblock = Some(SponsorMode::Remove);
        assert_eq!(e.plan(&r).unwrap().sponsorblock, None);
        // Старая запись пробы — без вставок: метки отрезку не ставятся, проба читается
        let meta = dir.join("cache").join("probes").join("p-sb.meta.json");
        let mut old: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta).unwrap()).unwrap();
        old.as_object_mut().unwrap().remove("segments");
        std::fs::write(&meta, serde_json::to_vec(&old).unwrap()).unwrap();
        r.sponsorblock = Some(SponsorMode::Mark);
        assert_eq!(e.plan(&r).unwrap().sponsorblock, None);
    }
}
