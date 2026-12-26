//! HTTP поставки: клиент, GET с потолком, докачка в файл, тег из редиректа GitHub и причина отказа для окна.
//! Доверие у каждого компонента своё (GPG yt-dlp, minisign манифеста, пины провайдера) — здесь только транспорт.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::{header, Client, Response, StatusCode};
use serde::Serialize;

use crate::manifest::safe_version;

pub const GITHUB: &str = "https://github.com";

const READ_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });

/// Меньше [`WINDOW_MIN`] за [`WINDOW`] — сервер не отдаёт, а держит: таймаут чтения обнуляет каждый байт, и
/// капающий сервер занимал бы замок компонента часами. Общего предела времени нет: 54 МБ на медленном канале
/// законно качаются минутами.
const WINDOW: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });
const WINDOW_MIN: u64 = 30 * 1024;

/// Почему не удалось обновиться — для окна (UpdateFailure в contract.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateFailure {
    /// Не дошли до сервера: нет сети, DNS, обрыв.
    Network,
    /// Не хватило места на диске.
    Disk,
    /// Архив, сумма или подпись не сошлись — ставить такое нельзя.
    Verification,
    /// Скачанное не запускается на этой машине.
    Blocked,
    /// Остальное: ответ без файла, ошибка файловой системы, нечего откатывать.
    Other,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("network: {0}")]
    Http(#[from] reqwest::Error),
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("size mismatch: expected {expected}, got {got}")]
    Size { expected: u64, got: u64 },
    #[error("download is larger than {0} bytes")]
    TooBig(u64),
    #[error("network: the server sends almost nothing")]
    Stalled,
}

impl FetchError {
    pub fn reason(&self) -> UpdateFailure {
        match self {
            Self::Http(e) => http_reason(e),
            Self::Io(e) => io_reason(e),
            Self::Stalled => UpdateFailure::Network,
            // Байты не те, что обещаны: это не связь, а подмена или битый сервер.
            Self::Size { .. } | Self::TooBig(_) => UpdateFailure::Verification,
        }
    }
}

/// Ответил сервер (403 лимита, 404) — связь есть.
pub fn http_reason(e: &reqwest::Error) -> UpdateFailure {
    if e.status().is_some() {
        UpdateFailure::Other
    } else {
        UpdateFailure::Network
    }
}

pub fn io_reason(e: &io::Error) -> UpdateFailure {
    // ENOSPC и ERROR_DISK_FULL / ERROR_HANDLE_DISK_FULL std сам сводит к StorageFull
    if e.kind() == io::ErrorKind::StorageFull {
        UpdateFailure::Disk
    } else {
        UpdateFailure::Other
    }
}

/// Свой User-Agent: без него GitHub отвечает 403. Таймауты — на соединение и паузу между кусками.
pub fn configure(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    b.user_agent(concat!("FairSave/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(READ_TIMEOUT)
}

/// Один на процесс: соединения переиспользуются. Собирается при первом запросе.
pub fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| configure(Client::builder()).build().expect("не удалось создать http-клиент"))
}

/// Тег последнего выпуска: Location первого 302 у `releases/latest/download/<файл>`. Следовать редиректам
/// нельзя — конечный адрес (blob CDN) тега не содержит. Лимит API (60 запросов в час на IP) не тратится.
pub async fn latest_tag(github: &str, repo: &str, asset: &str) -> Result<Option<String>, FetchError> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    let client = CLIENT.get_or_init(|| {
        let b = configure(Client::builder()).redirect(reqwest::redirect::Policy::none());
        b.build().expect("не удалось создать http-клиент")
    });
    let resp = client.get(format!("{github}/{repo}/releases/latest/download/{asset}")).send().await?;
    let resp = resp.error_for_status()?;
    let location = resp.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).unwrap_or_default();
    Ok(release_tag(location.strip_prefix(github).unwrap_or(location), repo, asset))
}

/// Тег станет именем каталога, поэтому проверяется как версия.
fn release_tag(path: &str, repo: &str, asset: &str) -> Option<String> {
    let rest = path.trim().strip_prefix(&format!("/{repo}/releases/download/"))?;
    let (tag, file) = rest.split_once('/')?;
    (file == asset && safe_version(tag)).then(|| tag.to_owned())
}

/// GET целиком в память, не больше `max` байт.
pub async fn get_capped(url: &str, max: usize) -> Result<Vec<u8>, FetchError> {
    let resp = client().get(url).send().await?.error_for_status()?;
    let too_big = || FetchError::TooBig(max as u64);
    if resp.content_length().is_some_and(|l| l > max as u64) {
        return Err(too_big());
    }
    let mut out = Vec::new();
    read_body(resp, |chunk| {
        if out.len() + chunk.len() > max {
            return Err(too_big());
        }
        out.extend_from_slice(chunk);
        Ok(())
    })
    .await?;
    Ok(out)
}

/// Скачать в `part`, продолжая с того места, где оборвалось (HTTP Range). Докачка начинается с исходного URL:
/// ссылка CDN GitHub, куда ведёт 302, живёт 300 с. `size` — подписанный точный размер: ответ другой длины не
/// пишется вовсе; без него потолок — `cap`. Обрыв оставляет `part`: следующий вызов докачает.
pub async fn download(
    url: &str,
    part: &Path,
    size: Option<u64>,
    cap: u64,
    on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), FetchError> {
    if let Some(p) = part.parent() {
        fs::create_dir_all(p)?;
    }
    let mut have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if size.is_some_and(|size| have > size) {
        fs::remove_file(part)?;
        have = 0;
    }
    if have > 0 && size == Some(have) {
        on_progress(have, size);
        return Ok(());
    }
    let mut req = client().get(url);
    if have > 0 {
        req = req.header(header::RANGE, format!("bytes={have}-"));
    }
    let resp = req.send().await?;
    if have > 0 && resp.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        // Хвоста нет: файл уже целиком у нас (или сервер сменил файл). Решит сумма.
        on_progress(have, size.or(Some(have)));
        return Ok(());
    }
    let resp = resp.error_for_status()?;
    let resumed = have > 0 && resp.status() == StatusCode::PARTIAL_CONTENT && content_range_start(&resp) == Some(have);
    if !resumed {
        have = 0; // сервер не понял Range: заново
    }
    let announced = resp.content_length().map(|l| l + have);
    if let (Some(expected), Some(got)) = (size, announced) {
        if expected != got {
            return Err(FetchError::Size { expected, got });
        }
    }
    let total = size.or(announced);
    let limit = size.unwrap_or(cap);
    if total.is_some_and(|t| t > cap) {
        return Err(FetchError::TooBig(cap));
    }
    let mut file = fs::OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(part)?;
    let mut done = have;
    on_progress(done, total);
    let mut last = Instant::now();
    read_body(resp, |chunk| {
        done += chunk.len() as u64;
        if done > limit {
            let _ = fs::remove_file(part);
            return Err(match size {
                Some(expected) => FetchError::Size { expected, got: done },
                None => FetchError::TooBig(cap),
            });
        }
        file.write_all(chunk)?;
        if last.elapsed() >= Duration::from_millis(100) {
            on_progress(done, total);
            last = Instant::now();
        }
        Ok(())
    })
    .await?;
    if let Some(expected) = total.filter(|t| *t != done) {
        return Err(FetchError::Size { expected, got: done });
    }
    on_progress(done, total);
    Ok(())
}

/// «bytes 1000-1099/53923637» → 1000.
fn content_range_start(resp: &Response) -> Option<u64> {
    let v = resp.headers().get(header::CONTENT_RANGE)?.to_str().ok()?;
    v.strip_prefix("bytes ")?.split('-').next()?.trim().parse().ok()
}

async fn read_body(
    mut resp: Response,
    mut each: impl FnMut(&[u8]) -> Result<(), FetchError>,
) -> Result<(), FetchError> {
    let (mut since, mut got) = (Instant::now(), 0u64);
    loop {
        if since.elapsed() >= WINDOW {
            if got < WINDOW_MIN {
                return Err(FetchError::Stalled);
            }
            (since, got) = (Instant::now(), 0);
        }
        // chunk() можно бросить на полпути: недочитанное останется в соединении
        match tokio::time::timeout(WINDOW.saturating_sub(since.elapsed()), resp.chunk()).await {
            Err(_) => {}
            Ok(chunk) => match chunk? {
                Some(chunk) => {
                    got += chunk.len() as u64;
                    each(&chunk)?;
                }
                None => return Ok(()),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::sha256_hex;
    use crate::testutil::{scratch, Send, Server};

    const QUIET: &(dyn Fn(u64, Option<u64>) + std::marker::Send + Sync) = &|_, _| {};

    #[test]
    fn тег_из_первого_редиректа() {
        let (repo, asset) = ("yt-dlp/yt-dlp", "SHA2-256SUMS");
        let tag = |path: &str| release_tag(path, repo, asset);
        // Настоящие Location цепочки releases/latest/download/SHA2-256SUMS: первый 302 несёт тег, второй — blob
        // CDN без тега
        let raw = include_str!("../../tests/fixtures/yt-dlp-latest-redirect-locations.txt");
        let hops: Vec<&str> = raw.lines().map(|l| l.trim_start_matches("location:").trim()).collect();
        assert_eq!(hops.len(), 2);
        assert_eq!(tag(hops[0].strip_prefix(GITHUB).unwrap()).as_deref(), Some("2026.08.19"));
        for path in [
            hops[1],
            "/yt-dlp/yt-dlp/releases/tag/2026.12.12",
            "/evil/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS",
            "/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe",
            "/yt-dlp/yt-dlp/releases/download/../SHA2-256SUMS",
            "",
        ] {
            assert_eq!(tag(path), None, "{path}");
        }
    }

    #[tokio::test]
    async fn последний_тег_без_перехода_по_редиректу() {
        let server = Server::start();
        let (latest, tagged) = ("/a/b/releases/latest/download/x", "/a/b/releases/download/1.2.3/x");
        server.put_as(latest, server.url(tagged), Send::Redirect);
        assert_eq!(latest_tag(&server.base, "a/b", "x").await.unwrap().as_deref(), Some("1.2.3"));
        assert_eq!(server.requests(), [latest]);
        // Страница входа Wi-Fi отвечает 200
        server.put(latest, b"<html>".to_vec());
        assert_eq!(latest_tag(&server.base, "a/b", "x").await.unwrap(), None);
    }

    #[tokio::test]
    async fn оборванная_загрузка_докачивается_с_того_же_места() {
        let root = scratch("net-resume");
        let body: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let size = Some(body.len() as u64);
        let server = Server::start();
        server.put_as("/x.zip", body.clone(), Send::Cut(120_000));
        let (url, part) = (server.url("/x.zip"), root.join("x.part"));
        assert!(download(&url, &part, size, 1 << 30, QUIET).await.is_err(), "обрыв должен быть ошибкой");
        let have = fs::metadata(&part).unwrap().len();
        assert!(have > 0 && have <= 120_000, ".part сохранён: {have}");
        download(&url, &part, size, 1 << 30, QUIET).await.unwrap();
        assert_eq!(sha256_hex(&fs::read(&part).unwrap()), sha256_hex(&body));
        assert_eq!(server.requests(), ["/x.zip".to_owned(), format!("/x.zip {have}-")]);
        // Целый файл заново не запрашивается
        download(&url, &part, size, 1 << 30, QUIET).await.unwrap();
        assert_eq!(server.requests().len(), 2);
    }

    #[tokio::test]
    async fn ответ_другой_длины_не_пишется() {
        // Страница входа Wi-Fi с кодом 200 вместо архива: недокачанное остаётся целым
        let root = scratch("net-size");
        let server = Server::start();
        server.put("/x.zip", vec![7u8; 50_000]);
        let part = root.join("x.part");
        let err = download(&server.url("/x.zip"), &part, Some(10_000), 1 << 30, QUIET).await.unwrap_err();
        assert!(matches!(err, FetchError::Size { expected: 10_000, got: 50_000 }), "{err}");
        assert_eq!(err.reason(), UpdateFailure::Verification);
        assert!(!part.exists());
    }

    #[tokio::test]
    async fn бесконечный_ответ_обрывается_на_потолке() {
        let root = scratch("net-endless");
        let server = Server::start();
        server.put_as("/x", "", Send::Endless);
        let part = root.join("x.part");
        for size in [None, Some(1_000_000)] {
            let err = download(&server.url("/x"), &part, size, 1 << 20, QUIET).await.unwrap_err();
            assert_eq!(err.reason(), UpdateFailure::Verification, "{size:?}: {err}");
            assert!(!part.exists(), "{size:?}: недоверенные байты не остаются");
        }
        let err = get_capped(&server.url("/x"), 100_000).await.unwrap_err();
        assert!(matches!(err, FetchError::TooBig(100_000)), "{err}");
        server.put("/big", vec![0u8; 100_001]);
        let err = get_capped(&server.url("/big"), 100_000).await.unwrap_err();
        assert!(matches!(err, FetchError::TooBig(100_000)), "{err}");
    }

    #[tokio::test]
    async fn капающий_сервер_не_держит_загрузку() {
        // Каждый байт обнуляет таймаут чтения
        let root = scratch("net-drip");
        let server = Server::start();
        server.put_as("/x", "", Send::Drip);
        let t = Instant::now();
        let err = download(&server.url("/x"), &root.join("x.part"), None, 1 << 20, QUIET).await.unwrap_err();
        assert!(matches!(err, FetchError::Stalled), "{err}");
        assert_eq!(err.reason(), UpdateFailure::Network);
        assert!(t.elapsed() < WINDOW + Duration::from_secs(2), "{:?}", t.elapsed());
    }

    #[tokio::test]
    async fn ответ_сервера_с_ошибкой_не_считается_обрывом_связи() {
        let server = Server::start();
        let err = get_capped(&server.url("/нет"), 1000).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Other, "404: {err}");
        let err = get_capped("http://127.0.0.1:1/x", 1000).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Network, "{err}");
        assert_eq!(io_reason(&io::Error::from(io::ErrorKind::StorageFull)), UpdateFailure::Disk);
    }
}
