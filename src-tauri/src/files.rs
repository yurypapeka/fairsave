//! Файлы: атомарная запись, переименование с оглядкой на антивирус Windows, суммы.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Переименовать файл или каталог. На Windows антивирус открывает свежие файлы без FILE_SHARE_DELETE, и
/// MoveFileEx отвечает «отказано в доступе» или ERROR_SHARING_VIOLATION (32), пока идёт проверка (rustup
/// повторяет rename по той же причине): повторяем до 10 с и только эти отказы.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::time::{Duration, Instant};
        let busy = |e: &io::Error| e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match fs::rename(from, to) {
                Err(e) if busy(&e) && Instant::now() < deadline => std::thread::sleep(Duration::from_millis(250)),
                other => return other,
            }
        }
    }
    #[cfg(not(windows))]
    fs::rename(from, to)
}

/// Временный файл рядом + fsync + rename: читатель никогда не видит половину.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static N: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let written = fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    if let Err(e) = written.and_then(|()| rename(&tmp, path)) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // Каталог тоже: иначе после пропажи питания rename мог не дойти до диска.
    #[cfg(unix)]
    if let Some(d) = path.parent().and_then(|dir| fs::File::open(dir).ok()) {
        let _ = d.sync_all();
    }
    Ok(())
}

pub fn dir_size(p: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn sha256_file(p: &Path) -> io::Result<String> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex::encode(h.finalize()));
        }
        h.update(&buf[..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    #[test]
    fn атомарная_запись_не_оставляет_временных() {
        let dir = scratch("write-atomic");
        let path = dir.join("state.json");
        write_atomic(&path, b"1").unwrap();
        write_atomic(&path, b"2").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"2");
        // Переименовать не вышло (на месте цели — каталог): прежнее цело, временного нет
        let taken = dir.join("dir");
        fs::create_dir_all(taken.join("x")).unwrap();
        assert!(write_atomic(&taken, b"3").is_err());
        let left: Vec<_> = fs::read_dir(&*dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 2, "{left:?}");
    }

    #[test]
    fn суммы_файла_и_байтов_совпадают() {
        let dir = scratch("sha256");
        let p = dir.join("x");
        fs::write(&p, b"abc").unwrap();
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!((sha256_hex(b"abc").as_str(), sha256_file(&p).unwrap().as_str()), (want, want));
    }
}
