//! Замыкание таксономии отказов на действия — самовосстановление.
//!
//! Обновление yt-dlp — единственное, что спасает от поломок YouTube: устаревший извлекатель
//! получает 403, и провайдер PO-токенов не помогает.
//!
//! Правило одного повтора: лечим и пробуем ещё раз ровно один раз. Повтор без обновления —
//! промах кэша: JSON пробы (`--load-info-json`) мог протухнуть, поэтому 403 или «формат не
//! отдаётся» сначала повторяются с обычным извлечением, без обновления yt-dlp.

mod heal;
mod plan;
mod probes;

use heal::{repair_action, site_missing, REFERENCE_HOST};
pub use heal::{NotPossibleReason, Repair, RepairAction};
pub(crate) use probes::{jobs_dir_in, safe_id, sweep_stale_jobs};

use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::download::{
    unique_stem, Cancel, Convert, Downloader, Finish, Job, Note, Progress, SponsorMode, SubtitleChoice,
};
use crate::extract::{self, Failed, Failure, MediaInfo, Probed};
use crate::formats::{self, Ladder, Presets};
use crate::proc;
use crate::supply::managed::ToolName;
use crate::supply::potoken::PoToken;
use crate::supply::ytdlp::{UpdatePhase, Updater};
use crate::supply::Supply;
use crate::tools::{Tools, YtDlp};

/// Поставить ffmpeg или deno; ответ — версия или почему не встал.
pub type InstallFuture = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;
pub type ToolInstaller = Arc<dyn Fn(ToolName) -> InstallFuture + Send + Sync>;

/// Событие для канала окна: `{event: "progress", progress}` у скачивания и
/// `{event: "repairing" | "repaired", …}` у обоих.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum EngineEvent {
    /// Выбрано свободное имя (`<stem> (2)`, если `<stem>.*` уже есть) — окно показывает его.
    Planned {
        file_stem: String,
    },
    Progress {
        progress: Progress,
    },
    Repairing {
        action: RepairAction,
        /// Какой компонент ставим — только у install_tool («Устанавливаю ffmpeg…»).
        #[serde(skip_serializing_if = "Option::is_none")]
        tool: Option<ToolName>,
    },
    Repaired {
        repair: Repair,
    },
}

/// Результат операции вместе с историей починок.
#[derive(Debug, Clone)]
pub struct Attempt<T> {
    pub result: Result<T, Failed>,
    /// Пусто, если всё получилось с первого раза.
    pub repairs: Vec<Repair>,
}

/// Успешная проба: то, что окно показывает сразу после вставки ссылки.
#[derive(Debug, Clone)]
pub struct ProbeOk {
    pub media: MediaInfo,
    pub ladder: Ladder,
    pub presets: Presets,
}

/// Итог скачивания вместе с починками.
#[derive(Debug, Clone)]
pub struct Downloaded {
    pub finish: Finish,
    pub repairs: Vec<Repair>,
}

/// Запрос окна (DownloadRequest в contract.ts).
#[derive(Debug, Clone, Deserialize)]
pub struct DownloadRequest {
    pub job_id: String,
    #[serde(default)]
    pub probe_id: Option<String>,
    pub url: String,
    #[serde(default)]
    pub video: Option<String>,
    #[serde(default)]
    pub audio: Option<String>,
    pub out_dir: PathBuf,
    pub file_stem: String,
    #[serde(default)]
    pub editor_ready: bool,
    #[serde(default)]
    pub section: Option<(f64, f64)>,
    #[serde(default)]
    pub subtitles: Option<SubtitleChoice>,
    #[serde(default)]
    pub sponsorblock: Option<SponsorMode>,
    /// Перекодировать скачанное (строка «HEVC» в качестве без H.264); `video` — исходный
    /// формат, который скачивается и перекодируется.
    #[serde(default)]
    pub convert: Option<Convert>,
}

#[derive(Clone)]
pub struct Engine {
    supply: Supply,
    /// Пробы и временные папки заданий.
    cache: PathBuf,
    installer: ToolInstaller,
    /// Куда сообщать фазы обновления, начатого починкой.
    on_update: Arc<dyn Fn(UpdatePhase) + Send + Sync>,
}

impl Engine {
    pub fn new(supply: Supply, cache: impl Into<PathBuf>, installer: ToolInstaller) -> Self {
        Self { supply, cache: cache.into(), installer, on_update: Arc::new(|_| {}) }
    }

    pub fn on_update(mut self, f: impl Fn(UpdatePhase) + Send + Sync + 'static) -> Self {
        self.on_update = Arc::new(f);
        self
    }

    /// То, что стоит сейчас: починка могла поставить инструмент посреди задания.
    fn tools(&self) -> Tools {
        Tools::installed(&self.supply.store)
    }

    fn updater(&self) -> Updater {
        Updater::new(self.supply.clone())
    }

    fn potoken(&self) -> PoToken {
        PoToken::new(self.supply.clone(), &self.tools())
    }

    /// yt-dlp со всем, что получает каждый его запуск: пути инструментов, провайдер токенов и свой
    /// кэш — `~/.cache/yt-dlp` у него общий с yt-dlp из терминала.
    fn ytdlp(&self) -> YtDlp {
        let mut y = self.tools().ytdlp(self.updater().exe());
        y.args.extend(self.potoken().ytdlp_args());
        y.args.extend(["--cache-dir".into(), self.cache.join("yt-dlp").to_string_lossy().into_owned()]);
        y
    }

    fn jobs_dir(&self) -> PathBuf {
        jobs_dir_in(&self.cache)
    }

    /// Достать метаданные, починившись при необходимости.
    pub async fn probe(
        &self,
        url: &str,
        probe_id: Option<&str>,
        sponsorblock: bool,
        cancel: &Cancel,
        on_event: &(dyn Fn(EngineEvent) + Send + Sync),
    ) -> Attempt<ProbeOk> {
        let mut repairs = Vec::new();
        let mut result = self.probe_once(url, cancel);
        if let Err(failed) = &result {
            if let Some(action) = repair_action(&failed.failure).filter(|_| !cancel.is_cancelled()) {
                if self.heal(&failed.failure, action, cancel, on_event, &mut repairs).await == Some(true) {
                    // Ровно один повтор.
                    result = self.probe_once(url, cancel);
                }
            }
        }
        let probed = match result {
            Ok(p) => p,
            Err(mut f) => {
                if f.failure == Failure::Network && !cancel.is_cancelled() && site_missing(url, REFERENCE_HOST).await {
                    f.failure = Failure::SiteNotFound;
                }
                return Attempt { result: Err(f), repairs };
            }
        };
        let Probed { mut media, formats, json } = probed;
        let mut asked_segments = None;
        if sponsorblock && media.extractor == "Youtube" && !media.is_live {
            media.sponsor_segments = extract::fetch_sponsor_segments(&media.id, media.duration).await;
            asked_segments = Some(media.sponsor_segments.len());
        }
        if let Some(id) = probe_id.and_then(safe_id) {
            self.save_probe(&id, &json, &media, asked_segments);
        }
        let mut ladder = formats::collapse(&formats, media.duration);
        let presets = ladder.presets();
        // Строки «HEVC» — только где этот Mac умеет кодировать (проверка запуском, на процесс
        // одна). Эфир не конвертируем: он пишется, пока идёт, и длительности у него нет
        if !media.is_live {
            if let Some(ffmpeg) = self.tools().ffmpeg {
                let support = proc::blocking(|| crate::convert::support(&ffmpeg));
                ladder.add_conversions(media.duration, support);
            }
        }
        Attempt { result: Ok(ProbeOk { media, ladder, presets }), repairs }
    }

    fn probe_once(&self, url: &str, cancel: &Cancel) -> Result<Probed, Failed> {
        proc::blocking(|| extract::probe(&self.ytdlp(), url, cancel))
    }

    /// Скачать, починившись при необходимости.
    pub async fn download(
        &self,
        req: &DownloadRequest,
        cancel: &Cancel,
        on_event: &(dyn Fn(EngineEvent) + Send + Sync),
    ) -> Downloaded {
        let mut repairs = Vec::new();
        let fail = |f: Failed, repairs: Vec<Repair>| Downloaded { finish: Finish::from_failed(f, false), repairs };
        // Нужного инструмента нет, но его можно поставить — ставим как починку и продолжаем.
        let mut installed_tool = false;
        let mut job = match self.plan(req) {
            Ok(j) => j,
            Err(f) => {
                let action = repair_action(&f.failure).filter(|a| *a == RepairAction::InstallTool);
                let Some(action) = action.filter(|_| !cancel.is_cancelled()) else {
                    return fail(f, repairs);
                };
                let Some(helped) = self.heal(&f.failure, action, cancel, on_event, &mut repairs).await else {
                    return Downloaded { finish: Finish::Cancelled, repairs };
                };
                installed_tool = true;
                if !helped {
                    return fail(f, repairs);
                }
                match self.plan(req) {
                    Ok(j) => j,
                    Err(f) => return fail(f, repairs),
                }
            }
        };

        // Временная папка задания убирается при ЛЮБОМ исходе — и при панике тоже.
        let _cleanup = job.cleanup_guard();
        on_event(EngineEvent::Planned { file_stem: unique_stem(&job.out_dir, &job.stem) });

        // Тихие повторы (SponsorBlock, протухший JSON) не должны откатывать фазы
        // в окне: после «склеиваю» снова «читаю ссылку» выглядело бы как сбой.
        let gate = PhaseGate::default();
        let emit = |p: Progress| {
            if gate.allow(&p) {
                on_event(EngineEvent::Progress { progress: p });
            }
        };
        let mut notes: Vec<Note> = Vec::new();
        let mut finish = self.run_job(&job, cancel, &emit);

        // 1. API SponsorBlock не ответил: дорожки уже в папке задания, повтор без
        //    SponsorBlock склеит их за доли секунды.
        if let Finish::Failed { sponsorblock_down: true, .. } = &finish {
            if job.sponsorblock.is_some() && !cancel.is_cancelled() {
                job.sponsorblock = None;
                notes.push(Note::SponsorblockUnavailable);
                finish = self.run_job(&job, cancel, &emit);
            }
        }

        // 2. JSON пробы протух или форматы поменялись — один повтор с извлечением.
        if let Finish::Failed { failure, .. } = &finish {
            let stale =
                matches!(failure, Failure::ExtractorOutdated | Failure::FormatUnavailable | Failure::SubtitlesFailed);
            if stale && job.info_json.is_some() && !cancel.is_cancelled() {
                job.info_json = None;
                finish = self.run_job(&job, cancel, &emit);
            }
        }

        // 3. Лечение по таксономии — и ровно один повтор. Компонент, уже
        // поставленный на шаге плана, второй раз не ставится.
        if let Finish::Failed { failure, .. } = &finish {
            let action = repair_action(failure).filter(|a| !(installed_tool && *a == RepairAction::InstallTool));
            if let Some(action) = action.filter(|_| !cancel.is_cancelled()) {
                let failure = failure.clone();
                if self.heal(&failure, action, cancel, on_event, &mut repairs).await == Some(true) {
                    gate.reset();
                    job.info_json = None;
                    finish = self.run_job(&job, cancel, &emit);
                }
            }
        }

        // Отмена побеждает отказ и починку, но не готовый файл: он уже в папке, и «отменено» было бы
        // неправдой.
        let finish = match finish {
            Finish::Finished { path, bytes, notes: mut n } => {
                n.extend(notes.into_iter().filter(|x| !n.contains(x)).collect::<Vec<_>>());
                Finish::Finished { path, bytes, notes: n }
            }
            _ if cancel.is_cancelled() => Finish::Cancelled,
            other => other,
        };
        Downloaded { finish, repairs }
    }

    fn run_job(&self, job: &Job, cancel: &Cancel, emit: &(dyn Fn(Progress) + Sync)) -> Finish {
        let tools = self.tools();
        let d = Downloader::new(self.ytdlp(), tools.ffmpeg, tools.ffprobe);
        proc::blocking(|| d.run(job, cancel, emit))
    }
}

/// Не даёт фазам откатываться между тихими повторами одного задания.
#[derive(Default)]
struct PhaseGate(AtomicU8);

impl PhaseGate {
    fn allow(&self, p: &Progress) -> bool {
        // Ранг + 1: ноль значит «ещё ничего не показано».
        let rank = p.rank() + 1;
        let max = self.0.load(Ordering::SeqCst);
        // «Читаю ссылку» второй попытки — не новость для окна.
        if rank < max || (rank == 1 && max >= 1) {
            return false;
        }
        self.0.store(rank, Ordering::SeqCst);
        true
    }
    /// После починки окно показало «повторяю» — дальше всё с начала.
    fn reset(&self) {
        self.0.store(0, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::stored;
    use std::path::Path;

    /// Движок, у которого стоят инструменты `have`; недостающие ставить нечем.
    pub fn engine(dir: &Path, have: &[&str]) -> Engine {
        let supply = Supply::new(&dir.join("data"));
        for name in have {
            stored(&supply.store, name, "1.0");
        }
        Engine::new(supply, dir.join("cache"), Arc::new(|_| Box::pin(async { Err("offline".to_owned()) })))
    }

    #[test]
    fn события_сериализуются_по_контракту() {
        let e = EngineEvent::Repaired {
            repair: Repair::NotPossible {
                reason: NotPossibleReason::AlreadyLatest,
                version: Some("2026.08.19".into()),
                why: "x".into(),
            },
        };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"event": "repaired", "repair": {"action": "not_possible", "reason": "already_latest", "version": "2026.08.19", "why": "x"}})
        );
        let e = EngineEvent::Repairing { action: RepairAction::InstallPoToken, tool: None };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"event": "repairing", "action": "install_po_token"})
        );
        // contract.ts: RepairAction "install_tool", Repair "installed_tool"
        let e = EngineEvent::Repairing { action: RepairAction::InstallTool, tool: Some(ToolName::Ffmpeg) };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"event": "repairing", "action": "install_tool", "tool": "ffmpeg"})
        );
        let e = EngineEvent::Repaired {
            repair: Repair::InstalledTool { tool: ToolName::Ffmpeg, version: "9.0.2-fs11".into() },
        };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"event": "repaired", "repair": {"action": "installed_tool", "tool": "ffmpeg", "version": "9.0.2-fs11"}})
        );
        let r = Repair::NotPossible { reason: NotPossibleReason::ToolInstallFailed, version: None, why: "x".into() };
        assert_eq!(serde_json::to_value(&r).unwrap()["reason"], "tool_install_failed");
        let e = EngineEvent::Progress { progress: Progress::SponsorSegments { removing: false } };
        assert_eq!(
            serde_json::to_value(&e).unwrap(),
            serde_json::json!({"event": "progress", "progress": {"phase": "sponsor_segments", "removing": false}})
        );
    }

    #[test]
    fn запрос_окна_разбирается() {
        // Форма DownloadRequest из contract.ts
        let r: DownloadRequest = serde_json::from_value(serde_json::json!({
            "job_id": "j1", "probe_id": null, "url": "https://youtu.be/x", "video": "278", "audio": "249",
            "out_dir": "/tmp", "file_stem": "x [x]", "editor_ready": true, "section": [60, 75.5],
            "subtitles": {"lang": "en", "auto": false}, "sponsorblock": "mark"
        }))
        .unwrap();
        assert_eq!(r.section, Some((60.0, 75.5)));
        assert_eq!(r.sponsorblock, Some(SponsorMode::Mark));
        assert_eq!(r.subtitles, Some(SubtitleChoice { lang: "en".into(), auto: false }));
    }

    #[test]
    fn фазы_не_откатываются_между_тихими_повторами() {
        let g = PhaseGate::default();
        assert!(g.allow(&Progress::Resolving));
        assert!(!g.allow(&Progress::Resolving), "повтор до загрузки — тоже без второго «читаю ссылку»");
        assert!(g.allow(&Progress::Merging));
        assert!(!g.allow(&Progress::Resolving), "вторая попытка не показывает «читаю ссылку»");
        assert!(!g.allow(&Progress::Downloading {
            track: crate::download::Track::Audio,
            done: 1,
            total: None,
            speed: None,
            eta: None,
            fraction: None
        }));
        g.reset();
        assert!(g.allow(&Progress::Resolving), "после починки — с начала");
    }
}
