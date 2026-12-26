//! Поставка внешних программ: yt-dlp, ffmpeg с ffprobe, deno и провайдер PO-токенов.
//!
//! Чему верить, решает сам компонент (подпись GPG, манифест minisign, пины), дальше путь один: загрузка с
//! докачкой → сумма → распаковка рядом с целью → проверка запуском → неизменяемый каталог версии → одна
//! атомарная запись state.json.

pub mod archive;
pub mod config;
pub mod licenses;
pub mod managed;
pub mod net;
pub mod potoken;
pub mod smoke;
pub mod store;
pub mod ytdlp;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use crate::files::sha256_file;
use crate::proc::{self, Background};
use archive::UnpackError;
use net::{io_reason, FetchError, UpdateFailure};
use store::{Files, Store, VersionMeta};

/// Больше любого нашего архива (самый большой — ffmpeg под Windows, 83 МБ): дальше — уже заполнение диска.
const MAX_ARCHIVE: u64 = 200 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("archive: {0}")]
    Unpack(#[from] UnpackError),
    #[error("sha256 mismatch: expected {expected}, got {got}")]
    Sum { expected: String, got: String },
    /// Причина — первая несетевая: если хоть один адрес ответил не тем, это не «нет связи».
    #[error("all sources failed: {detail}")]
    AllSources { reason: UpdateFailure, detail: String },
    /// Не верим источнику: подпись, манифест, версия ниже допустимой. В другой раз он может ответить иначе.
    #[error("{0}")]
    Untrusted(String),
    /// Приговор самой сборке: лицензия, подпись кода, не та версия, нет файла. Другой она не станет.
    #[error("{0}")]
    Refused(String),
    /// Не запустилось здесь и сейчас: антивирус держит файл, нет ответа вовремя, выход из приложения.
    #[error("smoke test failed: {0}")]
    Smoke(String),
    /// Нечего ставить или откатывать.
    #[error("{0}")]
    Unavailable(String),
}

impl InstallError {
    pub fn reason(&self) -> UpdateFailure {
        match self {
            Self::Fetch(e) => e.reason(),
            Self::Io(e) | Self::Unpack(UnpackError::Io(e)) => io_reason(e),
            Self::AllSources { reason, .. } => *reason,
            Self::Unpack(_) | Self::Sum { .. } | Self::Untrusted(_) | Self::Refused(_) => UpdateFailure::Verification,
            Self::Smoke(_) => UpdateFailure::Blocked,
            Self::Unavailable(_) => UpdateFailure::Other,
        }
    }

    /// Дело в самой сборке: сама она больше не ставится, пока не выйдет другая.
    fn is_verdict(&self) -> bool {
        match self {
            Self::Refused(_) => true,
            Self::Unpack(e) => !matches!(e, UnpackError::Io(_)),
            _ => false,
        }
    }
}

/// Что ставим: адреса и сумма — из подписанного источника.
pub struct Package<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub urls: &'a [String],
    pub sha256: &'a str,
    /// Точный размер архива, если он подписан.
    pub size: Option<u64>,
    pub max_unpacked: u64,
    pub meta: VersionMeta,
}

/// Проверенная распаковка: что переименовать в каталог версии и где в нём программы.
pub struct Payload {
    pub dir: PathBuf,
    pub files: Files,
}

pub enum Step {
    Downloading {
        done: u64,
        total: Option<u64>,
    },
    /// Сумма, распаковка и проверка запуском.
    Verifying,
}

type OnStep<'a> = &'a (dyn Fn(Step) + Send + Sync);

/// Вывод программы на проверке.
struct Ran {
    ok: bool,
    out: String,
    err: String,
}

/// Общее у компонентов: хранилище, каталоги идущих заданий и процессы, которые обрывает выход.
#[derive(Clone)]
pub struct Supply {
    pub store: Store,
    /// Откуда yt-dlp и провайдер токенов: `https://github.com`, в тестах — локальный сервер.
    github: String,
    /// Каталоги версий у идущих заданий. Спрашивается в момент уборки: между началом установки и уборкой
    /// проходят минуты, и задание могло начаться за это время.
    in_use: Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>,
    background: Background,
}

impl Supply {
    /// `root` — каталог данных приложения.
    pub fn new(root: &Path) -> Self {
        Self {
            store: Store::new(root),
            github: net::GITHUB.into(),
            in_use: Arc::new(Vec::new),
            background: Background::default(),
        }
    }

    pub fn with_github(mut self, base: &str) -> Self {
        self.github = base.into();
        self
    }

    pub fn with_in_use(mut self, dirs: impl Fn() -> Vec<PathBuf> + Send + Sync + 'static) -> Self {
        self.in_use = Arc::new(dirs);
        self
    }

    pub fn with_background(mut self, background: Background) -> Self {
        self.background = background;
        self
    }

    /// Убрать версии, которые никому не нужны. Вызывать под замком компонента.
    pub(crate) fn gc(&self, name: &str) {
        self.store.gc(name, &(self.in_use)());
    }

    /// Запустить программу и дождаться её; не запустилась или не ответила — [`InstallError::Smoke`].
    fn run(&self, cmd: Command, input: Option<&[u8]>, limit: Duration) -> Result<Ran, InstallError> {
        let name = Path::new(cmd.get_program()).file_name().unwrap_or_default().to_string_lossy().into_owned();
        let done = proc::capture_with_input(cmd, input, &self.background.cancel(), Some(limit), usize::MAX)
            .map_err(|e| InstallError::Smoke(format!("can't start {name}: {e}")))?;
        if done.exit.cancelled {
            return Err(InstallError::Smoke(format!("{name}: cancelled")));
        }
        if done.exit.timed_out {
            return Err(InstallError::Smoke(format!("{name} gave no answer in {} s", limit.as_secs())));
        }
        Ok(Ran { ok: done.exit.success(), out: done.out, err: done.err })
    }

    /// Скачать, проверить и сделать активной. `check` получает распакованный архив, сумма которого сошлась.
    /// Вызывать под замком компонента.
    async fn install(
        &self,
        pkg: &Package<'_>,
        on: OnStep<'_>,
        check: impl FnOnce(&Path) -> Result<Payload, InstallError>,
    ) -> Result<(), InstallError> {
        let part = self.store.part_path(pkg.name, pkg.sha256);
        self.store.clear_parts(pkg.name, Some(&part));
        fetch(pkg, &part, on).await?;
        proc::blocking(|| {
            let done = self.unpack_and_activate(pkg, &part, check);
            let verdict = done.as_ref().is_err_and(InstallError::is_verdict);
            if verdict {
                self.store.mark_failed(pkg.name, pkg.version)?;
            }
            // Не запустилось сейчас — архив остаётся: повтор не качает его заново
            if done.is_ok() || verdict {
                let _ = fs::remove_file(&part);
            }
            if done.is_ok() {
                self.gc(pkg.name);
            }
            done
        })
    }

    fn unpack_and_activate(
        &self,
        pkg: &Package<'_>,
        part: &Path,
        check: impl FnOnce(&Path) -> Result<Payload, InstallError>,
    ) -> Result<(), InstallError> {
        let staging = self.store.staging_dir(pkg.name);
        let done = (|| {
            let unpacked = archive::unzip(fs::File::open(part)?, &staging, pkg.max_unpacked)?;
            let Payload { dir, mut files } = check(&staging)?;
            let inside = dir.strip_prefix(&staging).unwrap_or(Path::new("")).to_path_buf();
            for path in unpacked {
                if let Some(rel) = Path::new(&path).strip_prefix(&inside).ok().and_then(Path::to_str) {
                    files.entry(rel.to_owned()).or_insert_with(|| rel.to_owned());
                }
            }
            self.store.install_dir(pkg.name, pkg.version, &dir)?;
            self.store.activate(pkg.name, pkg.version, files, pkg.meta.clone())?;
            Ok(())
        })();
        let _ = fs::remove_dir_all(&staging);
        done
    }
}

/// Архив с первого адреса, отдавшего верные байты.
async fn fetch(pkg: &Package<'_>, part: &Path, on: OnStep<'_>) -> Result<(), InstallError> {
    let mut errors = Vec::new();
    for url in pkg.urls {
        let resumed = fs::metadata(part).is_ok_and(|m| m.len() > 0);
        let mut got = fetch_from(url, pkg, part, on).await;
        if resumed && matches!(got, Err(InstallError::Sum { .. })) {
            // Начало было чужим (страница входа Wi-Fi с кодом 200) — этот же адрес с нуля
            got = fetch_from(url, pkg, part, on).await;
        }
        match got {
            Ok(()) => return Ok(()),
            // Диск полон или каталог не пишется: другой адрес не поможет
            Err(e @ (InstallError::Io(_) | InstallError::Fetch(FetchError::Io(_)))) => return Err(e),
            Err(e) => errors.push((url, e)),
        }
    }
    Err(all_failed(&errors))
}

fn all_failed(errors: &[(&String, InstallError)]) -> InstallError {
    let reason = errors.iter().map(|(_, e)| e.reason()).find(|r| *r != UpdateFailure::Network);
    let lines: Vec<String> = errors.iter().map(|(url, e)| format!("{url}: {e}")).collect();
    InstallError::AllSources { reason: reason.unwrap_or(UpdateFailure::Network), detail: lines.join("; ") }
}

async fn fetch_from(url: &str, pkg: &Package<'_>, part: &Path, on: OnStep<'_>) -> Result<(), InstallError> {
    let progress = |done, total| on(Step::Downloading { done, total });
    net::download(url, part, pkg.size, MAX_ARCHIVE, &progress).await?;
    on(Step::Verifying);
    let got = proc::blocking(|| sha256_file(part))?;
    if got != pkg.sha256 {
        fs::remove_file(part)?;
        return Err(InstallError::Sum { expected: pkg.sha256.to_owned(), got });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::sha256_hex;
    use crate::testutil::{scratch, zip_of, Send, Server};

    const URL: &str = "/tool.zip";

    /// Поставить «tool» 1.0 с этого сервера; `check` решает судьбу распакованного.
    async fn install(
        supply: &Supply,
        server: &Server,
        zip: &[u8],
        check: impl FnOnce(&Path) -> Result<Payload, InstallError>,
    ) -> Result<(), InstallError> {
        let urls = [server.url(URL)];
        let pkg = Package {
            name: "tool",
            version: "1.0",
            urls: &urls,
            sha256: &sha256_hex(zip),
            size: None,
            max_unpacked: 1 << 20,
            meta: VersionMeta::default(),
        };
        supply.install(&pkg, &|_| {}, check).await
    }

    fn payload(dir: &Path) -> Payload {
        Payload { dir: dir.join("inner"), files: [("tool".to_owned(), "tool.exe".to_owned())].into() }
    }

    fn tool_zip() -> Vec<u8> {
        zip_of(&[("inner/tool.exe", b"exe"), ("inner/lib/a.dll", b"dll"), ("README", b"readme")])
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn версия_без_любого_файла_архива_неполная() {
        let root = scratch("supply-files");
        let (supply, server) = (Supply::new(&root), Server::start());
        server.put(URL, tool_zip());
        install(&supply, &server, &tool_zip(), |dir| Ok(payload(dir))).await.unwrap();
        let store = &supply.store;
        let dir = store.version_dir("tool", "1.0");
        assert_eq!(store.resolve("tool", "tool"), Some(dir.join("tool.exe")));
        assert_eq!(store.installed("tool").as_deref(), Some("1.0"));
        assert!(!dir.join("README").exists(), "в каталог версии идёт только проверенная часть");
        assert!(!store.part_path("tool", &sha256_hex(&tool_zip())).exists());
        fs::remove_file(dir.join("lib/a.dll")).unwrap();
        assert_eq!(store.installed("tool"), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn чужое_начало_файла_качается_заново() {
        let root = scratch("supply-resume-bad");
        let (supply, server) = (Supply::new(&root), Server::start());
        server.put(URL, tool_zip());
        let part = supply.store.part_path("tool", &sha256_hex(&tool_zip()));
        fs::create_dir_all(part.parent().unwrap()).unwrap();
        fs::write(&part, b"<html>").unwrap();
        install(&supply, &server, &tool_zip(), |dir| Ok(payload(dir))).await.unwrap();
        assert_eq!(server.requests(), ["/tool.zip 6-", "/tool.zip"]);
        // А если сумма не сошлась и с нуля — отказ, и чужого не остаётся
        server.put(URL, b"not the archive".to_vec());
        let other = zip_of(&[("inner/tool.exe", b"other")]);
        let err = install(&supply, &server, &other, |dir| Ok(payload(dir))).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Verification, "{err}");
        assert!(!supply.store.part_path("tool", &sha256_hex(&other)).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn не_запустилось_сейчас_не_приговор() {
        let root = scratch("supply-smoke");
        let (supply, server) = (Supply::new(&root), Server::start());
        server.put(URL, tool_zip());
        let part = supply.store.part_path("tool", &sha256_hex(&tool_zip()));
        let blocked = |_: &Path| Err(InstallError::Smoke("the antivirus holds the file".into()));
        let err = install(&supply, &server, &tool_zip(), blocked).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Blocked);
        assert_eq!(fs::read(&part).unwrap(), tool_zip());
        assert!(!supply.store.slot("tool").rejected("1.0"));
        install(&supply, &server, &tool_zip(), |dir| Ok(payload(dir))).await.unwrap();
        assert_eq!(server.requests(), ["/tool.zip".to_owned(), format!("/tool.zip {}-", tool_zip().len())]);
        assert_eq!(supply.store.installed("tool").as_deref(), Some("1.0"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn приговор_сборке_запоминается() {
        let root = scratch("supply-verdict");
        let (supply, server) = (Supply::new(&root), Server::start());
        server.put(URL, tool_zip());
        let refused = |_: &Path| Err(InstallError::Refused("license gate: GPL".into()));
        let err = install(&supply, &server, &tool_zip(), refused).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Verification);
        assert!(supply.store.slot("tool").rejected("1.0"));
        assert!(!supply.store.part_path("tool", &sha256_hex(&tool_zip())).exists(), "архив больше не нужен");
        assert_eq!(fs::read_dir(supply.store.component_dir("tool")).unwrap().count(), 0, "распаковка убрана");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn второй_адрес_вместо_упавшего() {
        let root = scratch("supply-sources");
        let (supply, server) = (Supply::new(&root), Server::start());
        server.put(URL, tool_zip());
        server.put_as("/cut", tool_zip(), Send::Cut(10));
        let zip = tool_zip();
        let sha256 = sha256_hex(&zip);
        let mut pkg = Package {
            name: "tool",
            version: "1.0",
            urls: &[server.url("/нет"), server.url("/cut"), server.url(URL)],
            sha256: &sha256,
            size: Some(zip.len() as u64),
            max_unpacked: 1 << 20,
            meta: VersionMeta::default(),
        };
        supply.install(&pkg, &|_| {}, |dir| Ok(payload(dir))).await.unwrap();
        // Докачано с третьего адреса то, что оборвалось на втором
        assert_eq!(
            server.requests(),
            ["/нет", "/cut", "/tool.zip 10-"].map(|p| p.replace("нет", "%D0%BD%D0%B5%D1%82"))
        );
        // Никто не ответил — сеть; ответил не тем хоть один — проверка
        let none = ["http://127.0.0.1:1/x".to_owned()];
        pkg.urls = &none;
        let err = supply.install(&pkg, &|_| {}, |dir| Ok(payload(dir))).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Network, "{err}");
    }

    /// Каталоги идущих заданий спрашиваются в момент уборки, а не до загрузки.
    #[tokio::test(flavor = "multi_thread")]
    async fn задание_начатое_во_время_загрузки_держит_свою_версию() {
        let root = scratch("supply-in-use");
        let jobs: Arc<std::sync::Mutex<Vec<PathBuf>>> = Arc::default();
        let seen = jobs.clone();
        let supply = Supply::new(&root).with_in_use(move || seen.lock().unwrap().clone());
        let server = Server::start();
        server.put(URL, tool_zip());
        let old = supply.store.version_dir("tool", "0.8");
        fs::create_dir_all(&old).unwrap();
        install(&supply, &server, &tool_zip(), |dir| {
            jobs.lock().unwrap().push(old.clone());
            Ok(payload(dir))
        })
        .await
        .unwrap();
        assert!(old.is_dir(), "каталог идущего задания снесён");
    }

    #[test]
    fn причина_отказа_для_окна() {
        let full = || io::Error::from_raw_os_error(if cfg!(windows) { 112 } else { 28 });
        let cases = [
            (InstallError::Io(full()), UpdateFailure::Disk, false),
            (InstallError::Unpack(UnpackError::Io(full())), UpdateFailure::Disk, false),
            (InstallError::Fetch(FetchError::Io(full())), UpdateFailure::Disk, false),
            (InstallError::Fetch(FetchError::Size { expected: 1, got: 2 }), UpdateFailure::Verification, false),
            (InstallError::Unpack(UnpackError::UnsafePath("../x".into())), UpdateFailure::Verification, true),
            (InstallError::Sum { expected: "a".into(), got: "b".into() }, UpdateFailure::Verification, false),
            (InstallError::Untrusted("x".into()), UpdateFailure::Verification, false),
            (InstallError::Refused("x".into()), UpdateFailure::Verification, true),
            (InstallError::Smoke("x".into()), UpdateFailure::Blocked, false),
            (InstallError::Unavailable("x".into()), UpdateFailure::Other, false),
        ];
        for (e, reason, verdict) in cases {
            assert_eq!((e.reason(), e.is_verdict()), (reason, verdict), "{e}");
        }
    }
}
