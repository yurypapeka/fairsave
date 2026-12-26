//! Подробность отказа для журнала: первая содержательная строка, без адресов и IP.

/// Первая содержательная строка ошибки. Не баннер «Usage:» и не «Traceback…» — вместо
/// него последняя строка исключения.
pub(super) fn first_error_line(output: &str) -> String {
    let line = output
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("ERROR:"))
        .map(|l| l.trim_start_matches("ERROR:").trim().to_owned())
        .filter(|l| !l.is_empty())
        .or_else(|| usage_error(output))
        .or_else(|| last_exception_line(output))
        .or_else(|| {
            output
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("Traceback (most recent call last)"))
                .map(str::to_owned)
        })
        // По-английски: строка уходит в журнал, который копируют
        .unwrap_or_else(|| "yt-dlp printed no error message".into());
    truncate_chars(&scrub(&line), 300)
}

/// «yt-dlp_macos: error: invalid --download-sections time range …» → текст после «error:».
fn usage_error(output: &str) -> Option<String> {
    output.lines().find_map(|l| {
        let (_, msg) = l.split_once(": error: ")?;
        let msg = msg.trim();
        (!msg.is_empty()).then(|| msg.to_owned())
    })
}

/// Последняя строка вида «TypeError: …» после питоновского traceback.
fn last_exception_line(output: &str) -> Option<String> {
    if !output.contains("Traceback (most recent call last)") {
        return None;
    }
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| {
            let name = l.split(':').next().unwrap_or("");
            !name.is_empty()
                && !name.contains(' ')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                && (name.ends_with("Error") || name.ends_with("Exception"))
        })
        .map(str::to_owned)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Подробности для журнала: только строки ERROR, без дублей.
pub fn technical_detail(output: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for l in output.lines().map(str::trim) {
        if l.starts_with("ERROR:") {
            let clean = scrub(l);
            if !lines.contains(&clean) {
                lines.push(clean);
            }
        }
    }
    if lines.is_empty() {
        if let Some(u) = usage_error(output).or_else(|| last_exception_line(output)) {
            lines.push(scrub(&u));
        }
    }
    truncate_chars(&lines.join("\n"), 600)
}

/// Журнал копируют и отправляют: без токенов и паролей в ссылках, без IP (в ссылках googlevideo есть
/// `ip=<адрес пользователя>`) и без имени учётной записи в путях.
pub fn scrub(s: &str) -> String {
    let links = map_urls(s, |url| {
        let url = url.split(['?', '#']).next().unwrap_or(url);
        let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
        // «user:pass@» — до первой косой черты
        let host = rest.split('/').next().unwrap_or(rest);
        let login = host.rfind('@').map_or(0, |at| at + 1);
        format!("{scheme}://{}", &rest[login..])
    });
    let home = std::env::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    mask_ipv6(&decode_colons(&mask_ipv4(&without_home(&links, &home))))
}

fn without_home(s: &str, home: &str) -> String {
    // «C:\\» — корень диска, а не папка учётной записи
    if home.len() <= 3 {
        return s.to_owned();
    }
    // Python печатает пути Windows и с удвоенной чертой
    s.replace(home, "~").replace(&home.replace('\\', r"\\"), "~")
}

/// «%3A» → «:» перед поиском IPv6: в пути манифеста адрес приходит как «ip/2001%3A19f0%3A…»
/// и иначе проходит немаскированным. Остальная кодировка не трогается.
fn decode_colons(s: &str) -> String {
    s.replace("%3A", ":").replace("%3a", ":")
}

/// Заменить каждый адрес «схема://…». Конец адреса — пробел, кавычка или угловая скобка: апостроф и
/// круглые скобки бывают в самом адресе; знаки после него остаются тексту.
pub(super) fn map_urls(s: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("://") {
        let scheme = |c: char| c.is_ascii_alphanumeric() || "+.-".contains(c);
        let start =
            rest[..at].rfind(|c| !scheme(c)).map_or(0, |i| i + rest[i..].chars().next().map_or(1, char::len_utf8));
        let end = rest[at..].find(|c: char| c.is_whitespace() || "\"<>".contains(c)).map_or(rest.len(), |i| at + i);
        let url = rest[start..end].trim_end_matches(['\'', ')', ']', ',', ';', '.']);
        // «file://» и «http://)» — схема без адреса
        let url = if url.len() < at + 3 - start { &rest[start..at + 3] } else { url };
        out.push_str(&rest[..start]);
        out.push_str(&f(url));
        rest = &rest[start + url.len()..];
    }
    out.push_str(rest);
    out
}

/// Свой компьютер (127.x) остаётся: он никого не выдаёт, а сбой локального прокси объясняет.
fn mask_ipv4(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        let boundary = i == 0 || !(b[i - 1].is_ascii_digit() || b[i - 1] == b'.');
        if b[i].is_ascii_digit() && boundary {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                j += 1;
            }
            let token = &s[i..j];
            let parts: Vec<&str> = token.split('.').collect();
            let is_ip = parts.len() == 4
                && parts[0] != "127"
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u16>().map(|n| n <= 255).unwrap_or(false));
            if is_ip {
                out.push_str(&s[last..i]);
                out.push_str("x.x.x.x");
                last = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out.push_str(&s[last..]);
    out
}

/// IPv6 в ссылках googlevideo («…/ip/2001:db8::1/id/…»). Кандидат — цепочка hex-цифр и «:»
/// с двумя двоеточиями и больше; маскируется, только если это Ipv6Addr, — тайм-коды
/// «00:01:05» и MAC-адреса не трогаются.
fn mask_ipv6(s: &str) -> String {
    let is_part = |c: char| c.is_ascii_hexdigit() || c == ':';
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find(is_part) {
        let (before, tail) = rest.split_at(start);
        out.push_str(before);
        let end = tail.find(|c: char| !is_part(c)).unwrap_or(tail.len());
        let token = &tail[..end];
        // Двоеточие-разделитель текста («ip:2001:db8::1», «…::1:») — не часть адреса;
        // «::» на краю — часть.
        let lead = usize::from(token.starts_with(':') && !token.starts_with("::"));
        let trail = usize::from(token.len() > lead && token.ends_with(':') && !token.ends_with("::"));
        let core = &token[lead..token.len() - trail];
        // Цепочка, приклеенная к слову, — хвост слова, а не адрес
        let glued =
            lead == 0 && before.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_');
        let is_ip = !glued
            && core.matches(':').count() >= 2
            && core.chars().any(|c| c.is_ascii_hexdigit())
            && core.parse::<std::net::Ipv6Addr>().is_ok();
        if is_ip {
            out.push_str(&token[..lead]);
            out.push_str("x:x:x:x");
            out.push_str(&token[token.len() - trail..]);
        } else {
            out.push_str(token);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::*;

    #[test]
    fn журнал_без_токенов_паролей_и_имени_пользователя() {
        for (raw, clean) in [
            (
                "[generic] x: https://e.com/page_(draft)?token=S1 failed",
                "[generic] x: https://e.com/page_(draft) failed",
            ),
            ("'https://e.com/page/it's?token=S2', next", "'https://e.com/page/it's', next"),
            ("url http://bob:hunter2@e.com/a@b: 404", "url http://e.com/a@b: 404"),
            ("https://e.com/page#access_token=S3&state=1", "https://e.com/page"),
            ("rtmp://live.e.com/app?key=S4 x", "rtmp://live.e.com/app x"),
            ("<https://e.com/a?b=c>, \"https://e.com/d?e\")", "<https://e.com/a>, \"https://e.com/d\")"),
            ("(see https://e.com/faq).", "(see https://e.com/faq)."),
            ("file:// URLs are disabled", "file:// URLs are disabled"),
            ("ёhttps://e.com/?q", "ёhttps://e.com/"),
        ] {
            assert_eq!(scrub(raw), clean);
        }
        assert_eq!(without_home("open '/Users/bob/Library/x'", "/Users/bob"), "open '~/Library/x'");
        assert_eq!(without_home(r"open 'C:\\Users\\bob\\x' C:\Users\bob\y", r"C:\Users\bob"), r"open '~\\x' ~\y");
        assert_eq!(without_home("a/b/c", "/"), "a/b/c");
    }

    #[test]
    fn подробности_без_ipv6() {
        // Настоящая ссылка манифеста субтитров с документационным IPv6 (2001:db8::/32) —
        // полным и сжатым.
        for ip in ["2001:db8:a13c:6880:d1e7:a9e5:8a0c:b4e6", "2001:db8:a13c:6880::1", "2001:db8::8a2e:370:7334"] {
            let hls = format!("https://manifest.googlevideo.com/api/manifest/hls_timedtext_playlist/expire/1790743726/ip/{ip}/id/886f42139e706ed6");
            let clean = scrub(&hls);
            assert_eq!(clean, "https://manifest.googlevideo.com/api/manifest/hls_timedtext_playlist/expire/1790743726/ip/x:x:x:x/id/886f42139e706ed6");
            assert_eq!(
                Failed::new(Failure::Network, hls.clone()).detail,
                clean,
                "подробности отказа идут через ту же очистку"
            );
        }
        // В скобках, с портом и после «ip:» — тоже адрес
        assert_eq!(scrub("http://[2001:db8::1]:8080/x"), "http://[x:x:x:x]:8080/x");
        assert_eq!(scrub("client ip:2001:db8::1, retry"), "client ip:x:x:x:x, retry");
        // Тайм-коды, версии, MAC и хвосты слов — не адреса
        assert_eq!(
            scrub("ffmpeg 8.0.1 time=-00:01:05.43 2026.08.19.232045"),
            "ffmpeg 8.0.1 time=-00:01:05.43 2026.08.19.232045"
        );
        assert_eq!(scrub("ERROR: [youtube] x: a1:b2:c3:d4:e5:f6"), "ERROR: [youtube] x: a1:b2:c3:d4:e5:f6");
        assert_eq!(scrub("prefix::1"), "prefix::1");
    }

    #[test]
    fn подробности_без_ipv6_в_кодировке_пути_youtube() {
        // Настоящий verbose-лог (yt-dlp/issues/502): адрес приходит как «ip/2001%3A19f0%3A…»;
        // заменён документационным 2001:db8::/32 в той же кодировке.
        for enc in ["%3A", "%3a"] {
            let ip = ["2001", "db8", "7001", "13a1", "5400", "3ff", "fe11", "205f"].join(enc);
            let url = format!("https://manifest.googlevideo.com/api/manifest/dash/expire/1626251414/ei/NkzuYLz-Ap-0s8IPlf2YyAo/ip/{ip}/id/57f877678d0002dc/source/youtube/");
            let clean = "https://manifest.googlevideo.com/api/manifest/dash/expire/1626251414/ei/NkzuYLz-Ap-0s8IPlf2YyAo/ip/x:x:x:x/id/57f877678d0002dc/source/youtube/";
            assert_eq!(scrub(&url), clean);
            assert_eq!(technical_detail(&format!("ERROR: [youtube] x: {url}")), format!("ERROR: [youtube] x: {clean}"));
        }
        // Сжатая форма — тоже
        assert_eq!(scrub("/ip/2001%3Adb8%3A%3A1/id/"), "/ip/x:x:x:x/id/");
        // Остальная кодировка пути не трогается
        assert_eq!(scrub("/xpc/EgVo2aDSNQ%3D%3D/mh/"), "/xpc/EgVo2aDSNQ%3D%3D/mh/");
    }

    #[test]
    fn ошибка_использования_показывает_строку_error_а_не_баннер() {
        // Настоящий вывод при коде 2
        let out = "Usage: yt-dlp_macos [OPTIONS] URL [URL...]\n\n\
                   yt-dlp_macos: error: invalid --download-sections time range \"*NaN-5\". Must be of the form \"*start-end\"";
        match Failure::classify(out) {
            Failure::Unrecognized { detail } => {
                assert!(detail.starts_with("invalid --download-sections"), "{detail}");
            }
            other => panic!("{other:?}"),
        }
        assert!(technical_detail(out).starts_with("invalid --download-sections"));
    }

    #[test]
    fn traceback_показывается_последней_строкой_исключения() {
        // Настоящий stderr падения yt-dlp 2026.08.19 (--remove-chapters '*10-20' + SponsorBlock)
        let out = "Traceback (most recent call last):\n\
                   \x20 File \"__main__.py\", line 17, in <module>\n\
                   \x20 File \"yt_dlp/__init__.py\", line 1080, in main\n\
                   \x20 File \"yt_dlp/postprocessor/modify_chapters.py\", line 20, in __init__\n\
                   TypeError: cannot use 'list' as a set element (unhashable type: 'list')\n\
                   [PYI-98466:ERROR] Failed to execute script '__main__' due to unhandled exception!";
        match Failure::classify(out) {
            Failure::Unrecognized { detail } => {
                assert_eq!(detail, "TypeError: cannot use 'list' as a set element (unhashable type: 'list')");
            }
            other => panic!("{other:?}"),
        }
        assert!(!technical_detail(out).contains("Traceback"));
    }

    #[test]
    fn подробности_без_ip_и_без_query() {
        // Настоящая строка ffmpeg из stderr обрезки; IP пользователя в ней заменён
        // документационным 203.0.113.7, чтобы настоящий адрес не попал в git
        let line = "Input #0, matroska,webm, from 'https://rr1---sn-u2oxu-f5fey.googlevideo.com/videoplayback?expire=1790710117&ei=Bb27av-8FK-u1PIPwairsQk&ip=203.0.113.7&id=o-AJlLLiTCFu3uGeNduQvfUZCYROZ5tU5czq6EhSVRlWQh&itag=278&source=youtube'";
        let clean = scrub(line);
        assert_eq!(clean, "Input #0, matroska,webm, from 'https://rr1---sn-u2oxu-f5fey.googlevideo.com/videoplayback'");
        // IP в пути (так выглядят ссылки манифестов субтитров) тоже маскируется
        let hls = "https://manifest.googlevideo.com/api/manifest/hls_timedtext_playlist/expire/1790743726/ip/203.0.113.7/id/886f42139e706ed6";
        assert!(!scrub(hls).contains("203.0.113.7"));
        // Версии и тайм-коды — не IP
        assert_eq!(
            scrub("ffmpeg 8.0.1 time=-00:01:05.43 2026.08.19.232045"),
            "ffmpeg 8.0.1 time=-00:01:05.43 2026.08.19.232045"
        );
        let sb = "ERROR: Preprocessing: Unable to communicate with SponsorBlock API: HTTPConnection(host='127.0.0.1', port=9): Failed to establish a new connection: [Errno 61] Connection refused";
        let d = technical_detail(&format!("{sb}\n{sb}"));
        assert!(d.contains("host='127.0.0.1'"), "{d}");
        assert_eq!(d.lines().count(), 1, "строка, напечатанная дважды, показывается один раз");
    }
}
