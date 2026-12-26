//! Скачивание с потоковым прогрессом.
//!
//! Прогресс — из `--progress-template "DL:%(info.format_id)s|%(progress)j"`: по одному JSON на
//! строку вместе с id формата. Строк десятки в секунду, наружу отдаём не чаще EMIT_INTERVAL:
//! система событий Tauri не рассчитана на высокую пропускную способность.
//!
//! Всё делается в папке задания `<кэш>/jobs/<id>` — она же рабочая папка yt-dlp, и других путей он не
//! получает. Поэтому ни отмена, ни отказ, ни подделанная строка вывода папку сохранения не трогают:
//! готовый файл кладёт туда [`place`].
//! * [`PARTS`] — дорожки и `.part`; переживают тихие повторы, докачка идёт с них;
//! * [`FETCHED`] — итог yt-dlp: единственный файл;
//! * [`SECTION`] — подготовка отрезка;
//! * [`INFO`] — JSON для `--load-info-json`.
//!
//! Контейнер: видео и звук WebM склеиваются в `.webm`, а DaVinci Resolve его не открывает (хотя VP9
//! и AV1 декодирует). Лечит `--remux-video "webm>mkv"` (`-c copy`, 0.18 с).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::convert::{self, Stopped};
use crate::extract::{technical_detail, Failed, Failure, SponsorSegment, ToolKind};
use crate::proc::{self, Chunk, Tail};
use crate::tools::YtDlp;

pub use crate::proc::Cancel;

mod args;
mod output;
mod place;
mod verify;

use args::Source;
use output::State;
use place::{file_size, place};
use verify::{clip_length, cut_short, is_mpegts_in_mp4};

pub use place::{remove_job, unique_stem};

const PARTS: &str = "parts";
const FETCHED: &str = "fetched";
const SECTION: &str = "section";
const INFO: &str = "info.json";

/// Какую дорожку сейчас качаем — по id формата из шаблона прогресса, а не по порядку строк
/// Destination (с субтитрами первой идёт `.vtt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    Video,
    Audio,
    /// Совмещённый формат или обрезка: один процесс ffmpeg пишет всё сразу.
    Single,
}

/// Фаза работы — ровно то, что уходит в окно событием `progress`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Progress {
    /// Читаем ссылку, тянем метаданные.
    Resolving,
    Downloading {
        track: Track,
        done: u64,
        /// None у HLS и при обрезке: общий размер заранее неизвестен.
        total: Option<u64>,
        /// байт/с
        speed: Option<f64>,
        /// секунды
        eta: Option<u64>,
        /// 0..1: из байтов, из фрагментов HLS или из времени ffmpeg при обрезке.
        fraction: Option<f64>,
    },
    /// Склейка видео и аудио: доли секунды, показывается только как пройденный шаг.
    Merging,
    /// Встраивание субтитров (постпроцессор EmbedSubtitle).
    EmbeddingSubtitles,
    /// Главы или вырезание по SponsorBlock (ModifyChapters).
    SponsorSegments { removing: bool },
    /// Смена контейнера без перекодирования.
    Remuxing { from: String, to: String },
    /// Конвертация в HEVC (convert.rs) — после всего, что делает yt-dlp: идёт дольше
    /// скачивания (4K60 на M3 — 0.86× реального времени), поэтому с долей и остатком.
    Converting {
        /// 0..1 по out_time ffmpeg; None — длительность файла неизвестна.
        fraction: Option<f64>,
        /// секунды
        eta: Option<u64>,
        /// Во сколько раз быстрее реального времени.
        speed: Option<f64>,
    },
}

impl Progress {
    /// Имя фазы — то же, что поле `phase` у окна (журнал e2e, depctl --cancel-on).
    pub fn phase_name(&self) -> &'static str {
        match self {
            Progress::Resolving => "resolving",
            Progress::Downloading { .. } => "downloading",
            Progress::Merging => "merging",
            Progress::EmbeddingSubtitles => "embedding_subtitles",
            Progress::SponsorSegments { .. } => "sponsor_segments",
            Progress::Remuxing { .. } => "remuxing",
            Progress::Converting { .. } => "converting",
        }
    }

    /// Порядок фаз — порядок постпроцессоров yt-dlp (`get_postprocessors`): склейка,
    /// VideoRemuxer, EmbedSubtitle, ModifyChapters; конвертация — наша, после них. Фаза не
    /// откатывается назад.
    pub(crate) fn rank(&self) -> u8 {
        match self {
            Progress::Resolving => 0,
            Progress::Downloading { .. } => 1,
            Progress::Merging => 2,
            Progress::Remuxing { .. } => 3,
            Progress::EmbeddingSubtitles => 4,
            Progress::SponsorSegments { .. } => 5,
            Progress::Converting { .. } => 6,
        }
    }
}

/// Замечание к успешному скачиванию: машинный ключ, текст — в окне.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Note {
    /// Субтитров на этом языке не оказалось: yt-dlp молча ничего не пишет.
    SubtitlesMissing,
    /// Контейнер субтитров не держит (flv, ogv, avi): yt-dlp молча оставляет их рядом.
    SubtitlesUnsupported,
    /// API SponsorBlock не ответил — вставки не отмечены.
    SponsorblockUnavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Finish {
    Finished {
        path: PathBuf,
        bytes: u64,
        notes: Vec<Note>,
    },
    /// Не получилось. Причина уже классифицирована, detail — для журнала.
    Failed {
        failure: Failure,
        detail: String,
        /// Упал только API SponsorBlock — повтор без него даст файл.
        sponsorblock_down: bool,
    },
    Cancelled,
}

impl Finish {
    pub fn from_failed(f: Failed, sponsorblock_down: bool) -> Self {
        Finish::Failed { failure: f.failure, detail: f.detail, sponsorblock_down }
    }

    fn failed(failure: Failure, detail: impl Into<String>) -> Self {
        Self::from_failed(Failed::new(failure, detail), false)
    }

    /// Сбой на этой машине: «что не вышло: ошибка» — во фразу, ошибка — в подробности.
    fn local(what: &str, e: impl std::fmt::Display) -> Self {
        Self::failed(Failure::LocalError { detail: format!("{what}: {e}") }, e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SponsorMode {
    /// Главы: без потерь, ≈0.3 с. Режим по умолчанию.
    Mark,
    /// Вырезать: stream copy по ключевым кадрам — для просмотра, не для монтажа.
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleChoice {
    pub lang: String,
    pub auto: bool,
}

/// Во что перекодировать скачанное (convert.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Convert {
    /// HEVC в .mp4 (VideoToolbox) — для качеств без H.264: откроется в Final Cut.
    Hevc,
}

/// Задание на скачивание.
#[derive(Debug, Clone)]
pub struct Job {
    /// Идентификатор задания: имя его папки.
    pub id: String,
    pub url: String,
    /// JSON пробы: страница не извлекается повторно (загрузка начинается через 0.31 с вместо 1.2–9 с).
    pub info_json: Option<PathBuf>,
    pub video: Option<String>,
    pub audio: Option<String>,
    pub out_dir: PathBuf,
    /// Имя без расширения; номер « (2)», если оно занято, даёт перенос в папку.
    pub stem: String,
    /// `<кэш>/jobs`.
    pub jobs_dir: PathBuf,
    /// webm → mkv для монтажа (только когда есть видео).
    pub editor_ready: bool,
    /// Диапазон обрезки в секундах, уже проверенный.
    pub section: Option<(f64, f64)>,
    /// Выход — webm/mkv: тогда `-copypriorss:a 0` (см. `args`).
    pub copypriorss: bool,
    pub subtitles: Option<SubtitleChoice>,
    /// Целому ролику — флаги SponsorBlock yt-dlp. Отрезку — только `Mark`, и метки ставим
    /// сами по [`Job::sponsor_segments`] (section.rs): yt-dlp положил бы их со временем
    /// целого ролика.
    pub sponsorblock: Option<SponsorMode>,
    /// Вставки из пробы — для меток в главах отрезка.
    pub sponsor_segments: Vec<SponsorSegment>,
    /// Перекодировать скачанное (convert.rs).
    pub convert: Option<Convert>,
}

impl Job {
    pub fn new(
        id: impl Into<String>,
        url: impl Into<String>,
        out_dir: impl Into<PathBuf>,
        stem: impl Into<String>,
        jobs_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            id: id.into(),
            url: url.into(),
            info_json: None,
            video: None,
            audio: None,
            out_dir: out_dir.into(),
            stem: stem.into(),
            jobs_dir: jobs_dir.into(),
            editor_ready: false,
            section: None,
            copypriorss: false,
            subtitles: None,
            sponsorblock: None,
            sponsor_segments: Vec::new(),
            convert: None,
        }
    }

    /// Папка задания.
    pub fn dir(&self) -> PathBuf {
        self.jobs_dir.join(&self.id)
    }

    /// Пока жив — задание идёт; уходит при любом исходе и убирает всё временное задания.
    pub fn cleanup_guard(&self) -> JobCleanup {
        JobCleanup { jobs: self.jobs_dir.clone(), id: self.id.clone() }
    }
}

/// См. [`Job::cleanup_guard`].
pub struct JobCleanup {
    jobs: PathBuf,
    id: String,
}

impl Drop for JobCleanup {
    fn drop(&mut self) {
        remove_job(&self.jobs, &self.id);
    }
}

/// Как часто отдавать прогресс наружу.
/// yt-dlp присылает десятки строк в секунду; глазу хватает десяти.
const EMIT_INTERVAL: Duration = Duration::from_millis(100);

/// Меньше этого у обрезки — не файл, а мусор: `*700-710` на видео в 634 с
/// дал 1021 байт и «успех» (код 0), `*20-10` — 438 байт.
const MIN_CLIP_BYTES: u64 = 16 * 1024;

pub struct Downloader {
    ytdlp: YtDlp,
    /// Для проверки длительности обрезанного файла. Нет — проверяем только размер.
    ffprobe: Option<PathBuf>,
    /// ffmpeg, который видит yt-dlp: им же идёт конвертация (convert.rs). Нет — итог HLS
    /// проверяется на MPEG-TS под .mp4.
    ffmpeg: Option<PathBuf>,
}

impl Downloader {
    pub fn new(ytdlp: YtDlp, ffmpeg: Option<PathBuf>, ffprobe: Option<PathBuf>) -> Self {
        Self { ytdlp, ffprobe, ffmpeg }
    }

    /// Выполнить задание: скачать, перекодировать, положить в папку сохранения. `on_progress` зовётся
    /// из этого же потока. Папка задания остаётся: повтор того же задания продолжает в ней.
    pub fn run(&self, job: &Job, cancel: &Cancel, mut on_progress: impl FnMut(Progress)) -> Finish {
        self.deliver(job, cancel, &mut on_progress).unwrap_or_else(|stopped| stopped)
    }

    fn deliver(&self, job: &Job, cancel: &Cancel, on_progress: &mut dyn FnMut(Progress)) -> Result<Finish, Finish> {
        on_progress(Progress::Resolving);
        let (mut file, notes) = self.fetch(job, cancel, on_progress)?;
        if let Some(Convert::Hevc) = job.convert {
            file = self.convert(job, &file, cancel, on_progress)?;
        }
        if cancel.is_cancelled() {
            return Err(Finish::Cancelled);
        }
        let path = place(job, &file, cancel)?;
        Ok(Finish::Finished { bytes: file_size(&path), path, notes })
    }

    /// Скачать в папку задания и проверить: единственный файл в [`FETCHED`].
    fn fetch(
        &self,
        job: &Job,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<(PathBuf, Vec<Note>), Finish> {
        let fetched = job.dir().join(FETCHED);
        // Итог прошлой попытки — не итог этой; дорожки в PARTS остаются
        let _ = std::fs::remove_dir_all(&fetched);
        for dir in [&fetched, &job.dir().join(PARTS)] {
            std::fs::create_dir_all(dir).map_err(|e| Finish::local("can't create the job folder", e))?;
        }
        let (job, source, mut notes) = self.prepare(job, cancel)?;
        let job = &job;

        let mut state = State::new(job);
        let mut last_emit = Instant::now() - EMIT_INTERVAL;
        let ran = self.ytdlp_in(&job.dir(), Self::args(job, source), cancel, |line| {
            state.consume(line);
            // Троттлинг: наружу не чаще EMIT_INTERVAL, но смену фазы
            // пропускаем всегда — иначе «склеиваю» мелькнёт и потеряется.
            if let Some(p) = state.take_phase_change() {
                on_progress(p);
                last_emit = Instant::now();
            } else if last_emit.elapsed() >= EMIT_INTERVAL {
                if let Some(p) = state.take_progress() {
                    on_progress(p);
                    last_emit = Instant::now();
                }
            }
        })?;
        let (file, others) = fetched_files(&fetched);

        let sponsorblock_down = ran.stderr.to_lowercase().contains(SPONSORBLOCK_DOWN);
        // Упал только API SponsorBlock, а файл готов: yt-dlp выходит с 1 в самом конце. Это успех с
        // замечанием — тем же путём, что любой успех.
        let sponsorblock_only = sponsorblock_down && file.is_some();
        if !ran.success && !sponsorblock_only {
            let text = if sponsorblock_down { without_sponsorblock_errors(&ran.stderr) } else { ran.stderr };
            return Err(Finish::from_failed(self.classify(&text), sponsorblock_down));
        }
        let Some(file) = file else {
            return Err(Finish::failed(
                Failure::LocalError { detail: "the download finished but the file is missing".into() },
                technical_detail(&ran.stderr),
            ));
        };
        self.check(job, &file, &ran.stderr)?;

        if job.subtitles.is_some() {
            if !state.subtitles_written {
                notes.push(Note::SubtitlesMissing);
            } else if others {
                notes.push(Note::SubtitlesUnsupported);
            }
        }
        if sponsorblock_only {
            notes.push(Note::SponsorblockUnavailable);
        }
        Ok((file, notes))
    }

    /// Файл — то, что просили: yt-dlp и ffmpeg выходят с кодом 0 и на испорченном.
    fn check(&self, job: &Job, file: &Path, stderr: &str) -> Result<(), Finish> {
        // HLS без ffmpeg: родной загрузчик yt-dlp пишет MPEG-TS, FixupM3u8 запустить нечем,
        // предупреждение гасит --no-warnings — и «готово» на .mp4, который QuickTime и Final Cut не
        // откроют. План ловит это заранее по JSON пробы (formats::single_hls); здесь — страховка,
        // когда пробы уже нет.
        if self.ffmpeg.is_none() && is_mpegts_in_mp4(file) {
            return Err(Finish::failed(
                Failure::MissingTool { tool: ToolKind::Ffmpeg },
                "the HLS stream came out as MPEG-TS inside .mp4: ffmpeg is needed to fix the container",
            ));
        }
        let Some((from, to)) = job.section else {
            return Ok(());
        };
        let bytes = file_size(file);
        let length = self.ffprobe.as_deref().and_then(|p| clip_length(p, file));
        let too_short = length.as_ref().and_then(|l| l.format).is_some_and(|d| d < 0.5);
        if bytes < MIN_CLIP_BYTES || too_short {
            return Err(Finish::failed(
                Failure::ClipEmpty,
                format!("the clip came out empty ({bytes} bytes): the range may be outside the video"),
            ));
        }
        // Обрыв соединения посреди обрезки: ffmpeg считает ошибку чтения концом входа и
        // выходит с кодом 0.
        match cut_short(to - from, length.as_ref(), stderr) {
            Some(detail) => Err(Finish::failed(Failure::Network, detail)),
            None => Ok(()),
        }
    }

    /// Откуда yt-dlp возьмёт видео — [`INFO`] в папке задания, если JSON пробы ещё читается. Отрезку —
    /// всегда: главы с метками вставок и субтитры в нём уже вырезаны (section.rs). Замечание —
    /// субтитров на этом языке не оказалось: отрезок без них.
    fn prepare(&self, job: &Job, cancel: &Cancel) -> Result<(Job, Source, Vec<Note>), Finish> {
        let mut job = job.clone();
        let mut notes = Vec::new();
        let mut info = job.info_json.as_deref().and_then(read_json);
        let mut source = Source::Url;
        if let Some(info) = &mut info {
            // Не скачав по JSON, yt-dlp молча извлёк бы `webpage_url` заново (и всё сначала); без
            // адреса это отказ, и повтор — за движком. Адрес нужен только --write-link и --embed-metadata.
            if let Some(o) = info.as_object_mut() {
                o.remove("webpage_url");
            }
            write_info(&job, info)?;
            source = Source::Info;
        }
        let Some((from, to)) = job.section else {
            return Ok((job, source, notes));
        };

        let dir = job.dir().join(SECTION);
        let mut vtt = None;
        if job.subtitles.is_some() || info.is_none() {
            std::fs::create_dir_all(&dir).map_err(|e| Finish::local("can't create the job folder", e))?;
            let ran = self.ytdlp_in(&job.dir(), Self::section_args(&job, source), cancel, |_| {})?;
            if !ran.success {
                return Err(Finish::from_failed(self.classify(&ran.stderr), false));
            }
            info = info.or_else(|| read_json(&dir.join("section.info.json")));
            vtt = job
                .subtitles
                .as_ref()
                .and_then(|s| std::fs::read_to_string(dir.join(format!("section.{}.vtt", s.lang))).ok());
        }
        let Some(info) = info else {
            return Err(Finish::failed(
                Failure::LocalError { detail: "the video info for the clip is missing".into() },
                "yt-dlp wrote no readable info JSON for the clip",
            ));
        };
        // --sub-langs с отсутствующим языком молча ничего не пишет
        if job.subtitles.is_some() && vtt.is_none() {
            job.subtitles = None;
            notes.push(Note::SubtitlesMissing);
        }
        let sponsors: &[SponsorSegment] = match job.sponsorblock {
            Some(SponsorMode::Mark) => &job.sponsor_segments,
            _ => &[],
        };
        let subs = job.subtitles.as_ref().zip(vtt).map(|(s, text)| crate::section::SectionSubs {
            lang: &s.lang,
            auto: s.auto,
            vtt: crate::section::cut_vtt(&text, from, to),
        });
        write_info(&job, &crate::section::section_info(&info, from, to, sponsors, subs))?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok((job, Source::Info, notes))
    }

    /// Запустить yt-dlp в папке задания; строки stdout — в `on_line`.
    fn ytdlp_in(
        &self,
        dir: &Path,
        args: Vec<String>,
        cancel: &Cancel,
        mut on_line: impl FnMut(&str),
    ) -> Result<Ran, Finish> {
        let mut cmd = self.ytdlp.command();
        cmd.args(args).current_dir(dir);
        let mut stderr = Tail::new(512);
        let exit = proc::run_streaming(cmd, cancel, None, |chunk| match chunk {
            Chunk::Out(line) => on_line(&line),
            Chunk::Err(line) => stderr.push(line),
        })
        .map_err(|e| Finish::local("can't start yt-dlp", e))?;
        if exit.cancelled {
            return Err(Finish::Cancelled);
        }
        Ok(Ran { success: exit.success(), stderr: stderr.text() })
    }

    /// Отказ yt-dlp. Ссылка извлекается и при скачивании: без deno оно упирается в ту же нерешённую
    /// задачу n, что и проба.
    fn classify(&self, stderr: &str) -> Failed {
        let failure = Failure::classify(stderr).with_js_context(stderr, self.ytdlp.has_js());
        Failed { failure, detail: technical_detail(stderr) }
    }

    /// Перекодировать скачанное в HEVC — в папке задания.
    fn convert(
        &self,
        job: &Job,
        fetched: &Path,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf, Finish> {
        let (Some(ffmpeg), Some(ffprobe)) = (self.ffmpeg.as_deref(), self.ffprobe.as_deref()) else {
            return Err(Finish::failed(
                Failure::MissingTool { tool: ToolKind::Ffmpeg },
                "converting needs ffmpeg and ffprobe",
            ));
        };
        on_progress(Progress::Converting { fraction: Some(0.0), eta: None, speed: None });
        let failed =
            |detail: &str, log: String| Finish::failed(Failure::ConversionFailed { detail: detail.to_owned() }, log);
        let Some(input) = convert::inspect(ffprobe, fetched) else {
            return Err(failed("ffprobe can't read the downloaded file", "ffprobe: no video stream".into()));
        };
        // Проверка была при пробе (строки HEVC без кодировщика окно не получает) — здесь
        // страховка: задание пришло из depctl или кодировщик пропал с тех пор
        if !convert::support(ffmpeg).covers(input.ten_bit) {
            let bits = if input.ten_bit { "10-bit" } else { "8-bit" };
            return Err(failed(
                "no hardware HEVC encoder",
                format!("hevc_videotoolbox can't encode {bits} video on this Mac"),
            ));
        }
        let kbps = convert::target_kbps(input.width, input.height, input.fps);
        let converted = job.dir().join("converted.mp4");
        let args = convert::args(&input, fetched, &converted, kbps);
        let tick =
            |t: convert::Tick| on_progress(Progress::Converting { fraction: t.fraction, eta: t.eta, speed: t.speed });
        convert::run(ffmpeg, args, input.duration, cancel, tick).map_err(|stopped| match stopped {
            Stopped::Cancelled => Finish::Cancelled,
            Stopped::NoSpace(log) => Finish::failed(Failure::NoDiskSpace { in_output: false }, log),
            Stopped::Failed(log) => {
                let first = log.lines().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg failed").trim().to_owned();
                failed(&first, log)
            }
        })?;
        if file_size(&converted) == 0 {
            return Err(failed("ffmpeg wrote no file", format!("{} is missing or empty", converted.display())));
        }
        // Промежуточный файл больше не нужен: место на системном диске — до копирования
        let _ = std::fs::remove_file(fetched);
        Ok(converted)
    }
}

/// Законченный запуск yt-dlp.
struct Ran {
    success: bool,
    /// Последние строки: причина отказа — в конце.
    stderr: String,
}

/// Скачанное — `media.<ext>` — и есть ли рядом что-то ещё: невстроенные субтитры — `media.<язык>.vtt`.
fn fetched_files(dir: &Path) -> (Option<PathBuf>, bool) {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let (media, others): (Vec<_>, Vec<_>) = files.partition(|p| p.file_stem().is_some_and(|s| s == "media"));
    (media.into_iter().find(|p| p.is_file()), !others.is_empty())
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write_info(job: &Job, info: &serde_json::Value) -> Result<(), Finish> {
    let bytes = serde_json::to_vec(info).map_err(std::io::Error::other);
    bytes
        .and_then(|b| std::fs::write(job.dir().join(INFO), b))
        .map_err(|e| Finish::local("can't write the video info", e))
}

const SPONSORBLOCK_DOWN: &str = "unable to communicate with sponsorblock api";

/// Убрать строки отказа SponsorBlock: если упало что-то ещё, классифицировать надо его.
fn without_sponsorblock_errors(stderr: &str) -> String {
    let rest: Vec<&str> = stderr.lines().filter(|l| !l.to_lowercase().contains(SPONSORBLOCK_DOWN)).collect();
    if rest.iter().all(|l| l.trim().is_empty()) {
        return stderr.to_owned();
    }
    rest.join("\n")
}

#[cfg(test)]
fn job(video: Option<&str>, audio: Option<&str>) -> Job {
    let mut j = Job::new("t1", "https://www.youtube.com/watch?v=aqz-KE-bpKQ", "/OUT", "Big Buck Bunny", "/CACHE/jobs");
    j.video = video.map(str::to_owned);
    j.audio = audio.map(str::to_owned);
    j
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::testutil::{scratch, script, TempDir};

    #[test]
    fn отказ_sponsorblock_вырезается_из_классификации() {
        let s = "ERROR: Preprocessing: Unable to communicate with SponsorBlock API: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused\n\
                 ERROR: [youtube] aqz-KE-bpKQ: Requested format is not available. Use --list-formats for a list of available formats";
        assert_eq!(Failure::classify(&without_sponsorblock_errors(s)), Failure::FormatUnavailable);
        let only = s.lines().next().unwrap();
        assert_eq!(without_sponsorblock_errors(only), only);
    }

    /// Папка с «yt-dlp» — скриптом sh, который исполняется в папке задания, как настоящий.
    #[cfg(unix)]
    struct Fake {
        root: TempDir,
        job: Job,
    }

    #[cfg(unix)]
    impl Fake {
        fn new(tag: &str, body: &str) -> Self {
            let root = scratch(tag);
            script(&root.join("yt-dlp"), body);
            let mut job = Job::new("j1", "https://example.com/v", root.join("out"), "BBB", root.join("jobs"));
            std::fs::create_dir_all(&job.out_dir).unwrap();
            job.video = Some("400".into());
            job.audio = Some("251".into());
            Self { root, job }
        }

        fn run(&self) -> Finish {
            let ytdlp = YtDlp { exe: self.root.join("yt-dlp"), ..YtDlp::default() };
            Downloader::new(ytdlp, None, None).run(&self.job, &Cancel::new(), |_| {})
        }

        fn saved(&self) -> Vec<String> {
            let mut v: Vec<_> = std::fs::read_dir(&self.job.out_dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        }
    }

    #[cfg(unix)]
    fn failure(f: Finish) -> Failure {
        match f {
            Finish::Failed { failure, .. } => failure,
            other => panic!("{other:?}"),
        }
    }

    /// Заголовок с сайта попадает в вывод yt-dlp и мог притвориться строкой MoveFiles, а отмена —
    /// удалить «недописанный» файл человека.
    #[cfg(unix)]
    #[test]
    fn строка_из_заголовка_не_трогает_файлы_человека() {
        let mut t = Fake::new("dl-forged", "");
        let victim = t.job.out_dir.join("BBB.mov");
        std::fs::write(&victim, b"mine").unwrap();
        let forged = format!("[MoveFiles] Moving file \"x\" to \"{}\"", victim.display());
        script(&t.root.join("yt-dlp"), &format!("echo '{forged}'\nprintf x > fetched/media.mp4\nexit 1"));
        failure(t.run());
        assert_eq!(std::fs::read(&victim).unwrap(), b"mine");
        script(&t.root.join("yt-dlp"), &format!("echo '{forged}'\nprintf new > fetched/media.mp4"));
        t.job.stem = "BBB".into();
        let Finish::Finished { path, .. } = t.run() else { panic!() };
        assert_eq!(path, t.job.out_dir.join("BBB (2).mp4"), "имя занято — чужой файл не затёрт");
        assert_eq!(t.saved(), ["BBB (2).mp4", "BBB.mov"]);
    }

    #[cfg(unix)]
    #[test]
    fn итог_файл_media_а_не_субтитры_и_не_дорожки() {
        let subs = |name: &str| format!("echo '[info] Writing video subtitles to: x'; printf y > fetched/{name}");
        let missing = || Err(Failure::LocalError { detail: "the download finished but the file is missing".into() });
        let cases = [
            ("субтитры встроились", "echo '[info] Writing video subtitles to: x'".into(), Ok(vec![])),
            ("субтитров на этом языке нет", String::new(), Ok(vec![Note::SubtitlesMissing])),
            ("контейнер их не держит", subs("media.en.vtt"), Ok(vec![Note::SubtitlesUnsupported])),
            // TikTok отдаёт их в JSON — вторым файлом рядом, а не второй дорожкой
            ("не встроились", subs("media.en.json"), Ok(vec![Note::SubtitlesUnsupported])),
            ("дорожки порознь", "mv fetched/media.webm fetched/media.f400.webm".into(), missing()),
            ("файла нет, а код 0", "rm fetched/media.webm".into(), missing()),
        ];
        for (i, (label, body, want)) in cases.into_iter().enumerate() {
            let mut t = Fake::new(&format!("dl-result-{i}"), &format!("printf x > fetched/media.webm\n{body}"));
            t.job.subtitles = Some(SubtitleChoice { lang: "en".into(), auto: false });
            match (t.run(), want) {
                (Finish::Finished { path, notes, .. }, Ok(want)) => {
                    assert_eq!((path, notes), (t.job.out_dir.join("BBB.webm"), want), "{label}");
                }
                (got, Err(want)) => {
                    assert_eq!(failure(got), want, "{label}");
                    assert!(t.saved().is_empty(), "{label}");
                }
                (got, _) => panic!("{label}: {got:?}"),
            }
        }
    }

    /// Итог прошлой попытки не выдаётся за итог этой, а дорожки остаются: повтор докачивает.
    #[cfg(unix)]
    #[test]
    fn повтор_начинает_с_дорожек_но_без_старого_итога() {
        let t = Fake::new("dl-retry", "printf old > fetched/media.mp4; printf part > parts/media.f400.mp4; exit 1");
        failure(t.run());
        script(&t.root.join("yt-dlp"), "ls fetched | grep . && exit 1; cat parts/media.f400.mp4 > fetched/media.mp4");
        let Finish::Finished { path, bytes, .. } = t.run() else { panic!() };
        assert_eq!((std::fs::read(path).unwrap().as_slice(), bytes), (&b"part"[..], 4));
    }

    /// API SponsorBlock не ответил, yt-dlp всё скачал и вышел с 1: файл готов, но конвертацию это не
    /// отменяет — «Сохранено» было бы неправдой.
    #[cfg(unix)]
    #[test]
    fn отказ_api_sponsorblock_при_готовом_файле() {
        let body = "printf x > fetched/media.mkv; echo \"ERROR: Preprocessing: Unable to communicate with SponsorBlock API: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused\" >&2; exit 1";
        let mut t = Fake::new("dl-sbdown", body);
        t.job.sponsorblock = Some(SponsorMode::Mark);
        let Finish::Finished { notes, .. } = t.run() else { panic!() };
        assert_eq!(notes, [Note::SponsorblockUnavailable]);
        t.job.convert = Some(Convert::Hevc);
        assert_eq!(failure(t.run()), Failure::MissingTool { tool: ToolKind::Ffmpeg });
    }

    /// yt-dlp получает JSON без `webpage_url`: иначе, не скачав по нему, он молча извлёк бы ссылку заново.
    #[cfg(unix)]
    #[test]
    fn json_пробы_идёт_без_адреса_страницы() {
        let mut t = Fake::new("dl-info", "cp info.json fetched/media.mp4");
        let probe = t.root.join("p1.json");
        std::fs::write(&probe, r#"{"id": "x", "webpage_url": "https://example.com/v", "title": "Ё"}"#).unwrap();
        t.job.info_json = Some(probe.clone());
        let Finish::Finished { path, .. } = t.run() else { panic!() };
        assert_eq!(read_json(&path).unwrap(), serde_json::json!({"id": "x", "title": "Ё"}));
        // Пробу убрали из кэша — задание идёт по ссылке
        std::fs::remove_file(&probe).unwrap();
        script(&t.root.join("yt-dlp"), "printf '%s' \"$*\" > fetched/media.mp4");
        let Finish::Finished { path, .. } = t.run() else { panic!() };
        assert!(std::fs::read_to_string(path).unwrap().ends_with("--no-playlist -- https://example.com/v"));
    }

    #[test]
    fn имя_фазы_как_в_окне() {
        let all = [
            Progress::Resolving,
            Progress::Downloading { track: Track::Video, done: 0, total: None, speed: None, eta: None, fraction: None },
            Progress::Merging,
            Progress::EmbeddingSubtitles,
            Progress::SponsorSegments { removing: false },
            Progress::Remuxing { from: "webm".into(), to: "mkv".into() },
            Progress::Converting { fraction: None, eta: None, speed: None },
        ];
        for p in all {
            assert_eq!(serde_json::to_value(&p).unwrap()["phase"], p.phase_name(), "{p:?}");
        }
    }
}
