//! Настоящий адрес клиента не должен попасть в git: YouTube кладёт его в ссылки googlevideo
//! (`ip=<адрес>` в query и `/ip/<адрес>/` в пути манифеста), и живые захваты для тестов несут
//! адрес машины, на которой их сняли. Репозиторий публичный.
//!
//! Разрешены только петля и документационные диапазоны: 127.0.0.0/8, RFC 5737
//! (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24) и RFC 3849 (2001:db8::/32), ::1.

use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

const SKIP_DIRS: [&str; 5] = ["node_modules", "target", "dist", ".git", "gen"];
const MARKERS: [&str; 4] = ["ip=", "/ip/", "ip%3D", "ip%3d"];

fn text_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            if !SKIP_DIRS.contains(&name.as_str()) {
                text_files(&path, out);
            }
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

fn allowed_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 127 || (a, b, c) == (192, 0, 2) || (a, b, c) == (198, 51, 100) || (a, b, c) == (203, 0, 113)
}

fn allowed_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    ip == Ipv6Addr::LOCALHOST || (s[0], s[1]) == (0x2001, 0x0db8)
}

/// Адреса клиента в позиции `ip=`/`/ip/`, которые не документационные.
fn leaks(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for marker in MARKERS {
        for (pos, _) in text.match_indices(marker) {
            let tail = &text[pos + marker.len()..];
            // IPv6 в пути манифеста YouTube кодирует: «2001%3A19f0%3A…»
            let end =
                tail.find(|c: char| !(c.is_ascii_hexdigit() || c == '.' || c == ':' || c == '%')).unwrap_or(tail.len());
            let token = tail[..end].replace("%3A", ":").replace("%3a", ":");
            let token = token.trim_end_matches(['.', ':', '%']);
            let leak = match (token.parse::<Ipv4Addr>(), token.parse::<Ipv6Addr>()) {
                (Ok(v4), _) => !allowed_v4(v4),
                (_, Ok(v6)) => !allowed_v6(v6),
                _ => false,
            };
            if leak {
                found.push(format!("{marker}{token}"));
            }
        }
    }
    found
}

#[test]
fn в_репозитории_нет_настоящих_адресов_клиента() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    text_files(root, &mut files);
    assert!(files.len() > 50, "обход репозитория не нашёл файлов: {}", files.len());
    let mut bad = Vec::new();
    for f in files {
        let Ok(text) = fs::read_to_string(&f) else { continue }; // двоичные файлы
        for leak in leaks(&text) {
            bad.push(format!("{}: {leak}", f.strip_prefix(root).unwrap_or(&f).display()));
        }
    }
    assert!(bad.is_empty(), "настоящие адреса клиента в репозитории:\n{}", bad.join("\n"));
}

#[test]
fn сторож_ловит_все_формы_адреса() {
    // Формы из настоящих ссылок googlevideo: query, путь манифеста, путь с IPv6 в кодировке
    // YouTube. Адреса — не чьи-то: 198.18.0.0/15 (RFC 2544) и fd00::/8 (ULA); склеены, чтобы
    // сторож не ловил сам себя через исходник теста
    let v4 = ["ip=", "198.18.7.9"].concat();
    let path_v4 = ["/ip/", "198.18.7.9", "/id/6aacfe284f9ba4a4"].concat();
    let path_v6 = ["/ip/", "fd12%3A3456%3A789a%3A1%3A2%3A3%3A4%3A5", "/id/57f877678d0002dc"].concat();
    assert_eq!(leaks(&v4).len(), 1, "{v4}");
    assert_eq!(leaks(&path_v4).len(), 1, "{path_v4}");
    assert_eq!(leaks(&path_v6).len(), 1, "{path_v6}");
    // Документационные и петля — можно
    assert!(leaks("ip=203.0.113.7&id=o-AJ").is_empty());
    assert!(leaks("/ip/2001%3Adb8%3A%3A1/id/").is_empty());
    assert!(leaks("/ip/2001:db8:a13c:6880::1/id/").is_empty());
    assert!(leaks("host ip=127.0.0.1:9").is_empty());
    // Не адрес — не тревога
    assert!(leaks("zip=1.2 /ip/x.x.x.x/ ip=•.•.•.•").is_empty());
}
