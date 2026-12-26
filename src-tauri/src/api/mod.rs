//! Слой между окном и движком — без Tauri.
//!
//! Здесь всё, что окно видит: EngineStatus, ответы проб и скачиваний в форме contract.ts,
//! реестр заданий для отмены, проверка при старте. Команды Tauri в lib.rs — тонкие обёртки,
//! depctl зовёт то же самое: его вывод — те же байты, что получает окно.
//!
//! Статус уходит и событием `engine://status` на каждую смену, и командой `engine_status`:
//! событие до `listen()` в окне теряется, поэтому окно сначала подписывается, потом спрашивает.

mod checks;
mod jobs;
mod status;

pub use checks::Check;
pub use status::{AppUpdate, EngineStatus};

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use crate::download::{Cancel, Note};
use crate::engine::{Engine, NotPossibleReason, Repair};
use crate::extract::{scrub, Failure, MediaInfo, Recovery};
use crate::formats::{Ladder, Presets};
use crate::proc::{lock, Background};
use crate::supply::config::{self, Active};
use crate::supply::licenses::{licenses, LicenseInfo};
use crate::supply::managed::Managed;
use crate::supply::net::GITHUB;
use crate::supply::potoken::PoToken;
use crate::supply::ytdlp::Updater;
use crate::supply::Supply;
use crate::tools::Tools;
use status::StatusSink;

/// Идентификатор приложения — имя каталогов данных и кэша.
pub const IDENTIFIER: &str = "app.fairsave.desktop";

/// Имя события, которым бэкенд сообщает о каждой смене EngineStatus.
pub const ENGINE_STATUS_EVENT: &str = "engine://status";

/// Где лежат данные. В приложении — `app_local_data_dir` и `app_cache_dir` Tauri;
/// в depctl — те же пути, посчитанные вручную ([`Dirs::standard`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    /// yt-dlp, ffmpeg, deno (tools/), провайдер токенов. На Windows — Local, а не
    /// Roaming: 124 + 124 + 154 МБ не должны ездить по сети вместе с профилем.
    pub root: PathBuf,
    /// Пробы (JSON для --load-info-json) и временные папки заданий.
    pub cache: PathBuf,
}

impl Dirs {
    /// Те же каталоги, что дают `app_local_data_dir` и `app_cache_dir` Tauri 2
    /// (crate `dirs`: data_local_dir / cache_dir + идентификатор).
    pub fn standard() -> Option<Self> {
        #[cfg(debug_assertions)]
        if let Some(d) = Self::debug_override() {
            return Some(d);
        }
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        #[cfg(target_os = "macos")]
        {
            let home = env("HOME")?;
            Some(Self {
                root: home.join("Library/Application Support").join(IDENTIFIER),
                cache: home.join("Library/Caches").join(IDENTIFIER),
            })
        }
        #[cfg(windows)]
        {
            let local = env("LOCALAPPDATA")?.join(IDENTIFIER);
            Some(Self { root: local.clone(), cache: local })
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let home = env("HOME")?;
            Some(Self {
                root: env("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")).join(IDENTIFIER),
                cache: env("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache")).join(IDENTIFIER),
            })
        }
    }

    /// Только отладка: FAIRSAVE_DATA_DIR=<каталог> — данные в <каталог>/data, кэш в
    /// <каталог>/cache. В релиз не попадает ни ветка, ни имя.
    #[cfg(debug_assertions)]
    pub fn debug_override() -> Option<Self> {
        // Абсолютный: yt-dlp работает в папке задания
        let d = std::path::absolute(std::env::var_os("FAIRSAVE_DATA_DIR").filter(|v| !v.is_empty())?).ok()?;
        Some(Self { root: d.join("data"), cache: d.join("cache") })
    }
}

/// Отказ для окна (Problem в contract.ts): класс, одно действие (считается здесь — единственный
/// источник правды), сырой текст для «Подробностей» и что движок уже пробовал.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    pub failure: Failure,
    pub recovery: Recovery,
    pub detail: String,
    pub repairs: Vec<Repair>,
}

impl Problem {
    pub fn new(failure: Failure, mut detail: String, repairs: Vec<Repair>) -> Self {
        for repair in &repairs {
            // Почему не встал свой инструмент: задание этого не знает, а в журнале это и есть причина
            if let Repair::NotPossible { reason: NotPossibleReason::ToolInstallFailed, why, .. } = repair {
                if !detail.is_empty() {
                    detail.push('\n');
                }
                detail.push_str(&scrub(why));
            }
        }
        Self { recovery: failure.recovery(), failure, detail, repairs }
    }
}

// Ответ живёт ровно до сериализации — упаковывать Ok в Box ради размера незачем.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ProbeResponse {
    Ok { media: MediaInfo, ladder: Ladder, presets: Presets, repairs: Vec<Repair> },
    Failed { problem: Problem },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DownloadResponse {
    Finished { path: PathBuf, bytes: u64, repairs: Vec<Repair>, notes: Vec<Note> },
    Cancelled { repairs: Vec<Repair> },
    Failed { problem: Problem },
}

/// Один на процесс. Живёт в состоянии Tauri (или в depctl) за `Arc`.
pub struct Service {
    dirs: Dirs,
    supply: Supply,
    managed: Managed,
    status: Mutex<EngineStatus>,
    /// Статус без хода проверок, чем кончилась каждая: к этому возвращает строку та, что промолчала.
    settled: Mutex<EngineStatus>,
    sink: StatusSink,
    /// Отмена по id: задания и пробы.
    jobs: Mutex<HashMap<String, Cancel>>,
    /// Идущие скачивания → каталоги версий, которые они держат: уборка хранилища их не трогает.
    in_use: Arc<Mutex<HashMap<String, Vec<PathBuf>>>>,
    /// Что скачал сам бэкенд: `open_file` открывает только это.
    produced: Mutex<HashSet<PathBuf>>,
    /// Процессы без задания (пробы новых версий, установка провайдера токенов): выход из
    /// приложения убивает и их.
    background: Background,
    /// Автоматическая проверка не дошла до сети и промолчала: после удачного задания (сеть
    /// вернулась) проверить ещё раз.
    missed: AtomicBool,
}

impl Service {
    /// Начальный статус — только с диска, без сети: окно получает его мгновенно,
    /// а настоящая проверка идёт в [`Service::startup`].
    pub fn new(dirs: Dirs, sink: impl Fn(&EngineStatus) + Send + Sync + 'static) -> Arc<Self> {
        Self::with_config(dirs, config::active(), GITHUB, sink)
    }

    fn with_config(
        dirs: Dirs,
        config: Active,
        github: &str,
        sink: impl Fn(&EngineStatus) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let (background, in_use) = (Background::default(), Arc::<Mutex<HashMap<String, Vec<PathBuf>>>>::default());
        let held = in_use.clone();
        let supply = Supply::new(&dirs.root)
            .with_github(github)
            .with_background(background.clone())
            .with_in_use(move || lock(&held).values().flatten().cloned().collect());
        let status = EngineStatus::read(&supply);
        Arc::new(Self {
            dirs,
            settled: Mutex::new(status.clone()),
            status: Mutex::new(status),
            managed: Managed::new(supply.clone(), config),
            supply,
            sink: Box::new(sink),
            jobs: Mutex::default(),
            in_use,
            produced: Mutex::default(),
            background,
            missed: AtomicBool::new(false),
        })
    }

    pub fn dirs(&self) -> &Dirs {
        &self.dirs
    }

    pub fn supply(&self) -> &Supply {
        &self.supply
    }

    pub fn tools(&self) -> Tools {
        Tools::installed(&self.supply.store)
    }

    pub fn updater(&self) -> Updater {
        Updater::new(self.supply.clone())
    }

    pub fn potoken(&self) -> PoToken {
        PoToken::new(self.supply.clone(), &self.tools())
    }

    /// Движок задания; фазы обновления, начатого починкой, идут прямо в статус.
    fn engine(self: &Arc<Self>) -> Engine {
        let me = Arc::downgrade(self);
        Engine::new(self.supply.clone(), &self.dirs.cache, self.installer()).on_update(move |phase| {
            if let Some(s) = me.upgrade() {
                s.set_update(phase);
            }
        })
    }

    /// Значок сайта ролика (siteicon.rs): объявленный сайтом, в кэше на 14 дней.
    pub async fn site_icon(&self, domain: &str) -> Option<String> {
        crate::siteicon::site_icon(&self.dirs.cache, domain).await
    }

    /// Тексты для листа «О программе и лицензии».
    pub fn licenses(&self) -> Vec<LicenseInfo> {
        licenses(&self.supply.store)
    }

    /// Сохранённая проба (depctl get --id): метаданные и пресеты — как их увидело окно.
    pub fn saved_probe(self: &Arc<Self>, id: &str) -> Option<(MediaInfo, Presets)> {
        self.engine().saved_probe(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::ToolKind;
    use serde_json::json;
    use std::path::Path;

    /// Сервис на своём каталоге; издатель инструментов недостижим.
    pub fn service(dir: &Path, sink: impl Fn(&EngineStatus) + Send + Sync + 'static) -> Arc<Service> {
        let config = Active {
            manifest_urls: vec!["http://127.0.0.1:9/tools-manifest.json".into()],
            trust: crate::manifest::testkit::Signer::new().trust(1, &["http://127.0.0.1:9/"]),
            dev: true,
        };
        Service::with_config(
            Dirs { root: dir.join("data"), cache: dir.join("cache") },
            config,
            "http://127.0.0.1:9",
            sink,
        )
    }

    #[test]
    fn ответы_по_контракту() {
        let p = Problem::new(Failure::MissingTool { tool: ToolKind::Ffmpeg }, "x".into(), vec![]);
        let v = serde_json::to_value(DownloadResponse::Failed { problem: p }).unwrap();
        assert_eq!(
            v,
            json!({"status": "failed", "problem": {"failure": {"kind": "missing_tool", "tool": "ffmpeg"},
                   "recovery": {"action": "install_tool"}, "detail": "x", "repairs": []}})
        );
        let v = serde_json::to_value(DownloadResponse::Finished {
            path: "/OUT/x.webm".into(),
            bytes: 5,
            repairs: vec![],
            notes: vec![Note::SubtitlesMissing],
        })
        .unwrap();
        assert_eq!(
            v,
            json!({"status": "finished", "path": "/OUT/x.webm", "bytes": 5, "repairs": [], "notes": ["subtitles_missing"]})
        );
        assert_eq!(
            serde_json::to_value(DownloadResponse::Cancelled { repairs: vec![] }).unwrap(),
            json!({"status": "cancelled", "repairs": []})
        );
    }

    #[test]
    fn причина_неудачной_установки_в_журнале() {
        let log = |detail: &str, reason| {
            let why = "all sources failed: https://user:key@host/x.zip?token=1".into();
            let repairs = vec![Repair::NotPossible { reason, version: None, why }];
            Problem::new(Failure::MissingTool { tool: ToolKind::Ffmpeg }, detail.into(), repairs).detail
        };
        let failed = NotPossibleReason::ToolInstallFailed;
        assert_eq!(log("no ffmpeg", failed), "no ffmpeg\nall sources failed: https://host/x.zip");
        assert_eq!(log("", failed), "all sources failed: https://host/x.zip");
        assert_eq!(log("no ffmpeg", NotPossibleReason::UpdateFailed), "no ffmpeg");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn каталоги_как_у_tauri_на_macos() {
        if std::env::var_os("FAIRSAVE_DATA_DIR").is_some() {
            return; // отладочная подмена каталогов — другой путь по определению
        }
        let d = Dirs::standard().unwrap();
        assert!(d.root.ends_with("Library/Application Support/app.fairsave.desktop"));
        assert!(d.cache.ends_with("Library/Caches/app.fairsave.desktop"));
    }
}
