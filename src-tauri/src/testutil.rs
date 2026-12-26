//! Общие помощники тестов.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::supply::store::{Store, VersionMeta, YTDLP};
use crate::supply::ytdlp;

/// Временный каталог теста: уходит вместе с переменной.
pub struct TempDir(PathBuf);

impl Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<&TempDir> for PathBuf {
    fn from(d: &TempDir) -> PathBuf {
        d.0.clone()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Пустой каталог теста. Тесты идут параллельно в одном процессе: в метке — модуль и тест, в
/// имени — pid.
pub fn scratch(tag: &str) -> TempDir {
    let d = std::env::temp_dir().join(format!("fairsave-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

/// Исполняемый скрипт sh — вместо yt-dlp, ffmpeg или deno.
#[cfg(unix)]
pub fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Инструмент в хранилище: пустые файлы программ и запись в state.json. Ответ — каталог версии.
pub fn stored(store: &Store, name: &str, version: &str) -> PathBuf {
    let files: Vec<(&str, &str)> = match name {
        "ffmpeg" => vec![("ffmpeg", "ffmpeg"), ("ffprobe", "ffprobe")],
        YTDLP => vec![(ytdlp::FILE, ytdlp::ASSET.1)],
        _ => vec![(name, name)],
    };
    let dir = store.version_dir(name, version);
    std::fs::create_dir_all(&dir).unwrap();
    for (_, file) in &files {
        std::fs::write(dir.join(file), b"").unwrap();
    }
    let files = files.into_iter().map(|(name, file)| (name.to_owned(), file.to_owned())).collect();
    store.activate(name, version, files, VersionMeta::default()).unwrap();
    dir
}

/// Архив zip в памяти: (путь, содержимое), все файлы исполняемые.
pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        w.start_file(*name, zip::write::SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Сколько байт ответа отдать; дальше сервер закрывает соединение или капает.
#[derive(Clone, Copy)]
pub enum Send {
    Whole,
    /// Заявить полную длину, отдать столько и закрыть — упавшая сеть. Запрос с Range отвечается целиком.
    Cut(usize),
    /// Без длины, по байту раз в 200 мс.
    Drip,
    /// Без длины и без конца.
    Endless,
    /// 302 на адрес из тела.
    Redirect,
}

type Routes = HashMap<String, (Vec<u8>, Send)>;

/// HTTP на 127.0.0.1: путь → ответ, с Range и журналом запросов. Живёт до конца процесса.
#[derive(Clone)]
pub struct Server {
    pub base: String,
    routes: Arc<Mutex<Routes>>,
    log: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let me =
            Self { base: format!("http://{}", l.local_addr().unwrap()), routes: Arc::default(), log: Arc::default() };
        let server = me.clone();
        std::thread::spawn(move || {
            for stream in l.incoming().flatten() {
                let server = server.clone();
                std::thread::spawn(move || server.answer(stream));
            }
        });
        me
    }

    pub fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.put_as(path, body, Send::Whole);
    }

    pub fn put_as(&self, path: &str, body: impl Into<Vec<u8>>, send: Send) {
        self.routes.lock().unwrap().insert(path.to_owned(), (body.into(), send));
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Запросы по порядку: «/путь» или «/путь 1000-».
    pub fn requests(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn answer(&self, mut s: TcpStream) {
        let mut req = Vec::new();
        let mut buf = [0u8; 1024];
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => req.extend_from_slice(&buf[..n]),
                _ => return,
            }
        }
        let text = String::from_utf8_lossy(&req).into_owned();
        let path = text.split_whitespace().nth(1).unwrap_or_default().to_owned();
        let range = text.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_owned));
        self.log.lock().unwrap().push(range.as_ref().map_or(path.clone(), |r| format!("{path} {r}")));
        let Some((body, send)) = self.routes.lock().unwrap().get(&path).cloned() else {
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        };
        let from = range.and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
        let part = &body[from.unwrap_or(0).min(body.len())..];
        let _ = match (send, from) {
            (Send::Redirect, _) => {
                let to = String::from_utf8_lossy(&body);
                let head = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close");
                s.write_all(format!("{head}\r\n\r\n").as_bytes())
            }
            (Send::Drip | Send::Endless, _) => {
                s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").and_then(|()| loop {
                    match send {
                        Send::Drip => {
                            s.write_all(b"x")?;
                            std::thread::sleep(Duration::from_millis(200));
                        }
                        _ => s.write_all(&[b'x'; 64 * 1024])?,
                    }
                })
            }
            (_, Some(from)) if from >= body.len() => {
                s.write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            }
            (_, Some(from)) => {
                let range = format!("Content-Range: bytes {from}-{}/{}", body.len().max(1) - 1, body.len());
                let head = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n{range}", part.len());
                s.write_all(format!("{head}\r\nConnection: close\r\n\r\n").as_bytes()).and_then(|()| s.write_all(part))
            }
            (send, None) => {
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let cut = if let Send::Cut(n) = send { n } else { body.len() };
                s.write_all(head.as_bytes()).and_then(|()| s.write_all(&body[..cut]))
            }
        };
    }
}
