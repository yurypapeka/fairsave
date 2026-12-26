//! Значок сайта для шапки ролика — тот, что сайт сам объявляет на главной
//! (`<link rel="icon" sizes="32x32" …>`), а не `/favicon.ico`: у YouTube он один, 16×16,
//! и на Retina мылится.
//!
//! Ходим только на сам сайт ролика: сторонние сервисы значков (Google, DuckDuckGo)
//! узнавали бы, что человек скачивает. Ответ — data: URL; кэш — `<cache>/site-icons`.

use base64::Engine as _;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::files::now_secs;

/// 16 pt на экране Retina.
const WANT: u32 = 32;
/// Значки объявлены в начале <head>: у YouTube — на 6 КБ, а сам <head> — 860 КБ.
const PAGE_LIMIT: usize = 256 * 1024;
const ICON_LIMIT: usize = 300 * 1024;
/// Сколько адресов пробовать: их список пишет сайт.
const MAX_ICONS: usize = 6;
/// На всё вместе: значок — украшение.
const TOTAL_TIMEOUT: Duration = Duration::from_secs(15);
const HIT_TTL: Duration = Duration::from_secs(14 * 24 * 3600);
const MISS_TTL: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, PartialEq, Eq)]
struct IconLink {
    href: Url,
    /// Наибольшая сторона из `sizes`; None — не указана
    size: Option<u32>,
    svg: bool,
    /// apple-touch-icon: квадрат 180 px с фоном — годится, если ничего лучше нет
    touch: bool,
}

/// Главная сайта, у которого можно спрашивать значок: имя с точкой, не IP (и не «0x7f.1», который
/// разбор адресов читает как 127.0.0.1). Домен приходит из окна — проверяем, а не верим.
fn home_page(domain: &str) -> Option<Url> {
    let url = Url::parse(&format!("https://{domain}/")).ok()?;
    let host = url.domain()?;
    (host == domain.to_ascii_lowercase() && host.trim_end_matches('.').contains('.')).then_some(url)
}

/// `<link rel="icon" …>` и apple-touch-icon из начала страницы. Разбор нарочно простой:
/// атрибуты в кавычках и без, регистр не важен; mask-icon (одноцветный для Safari) — мимо.
fn parse_icon_links(html: &str, base: &Url) -> Vec<IconLink> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find("<link") {
        let start = at + i;
        let Some(len) = lower[start..].find('>') else { break };
        let tag = &html[start..start + len];
        at = start + len;
        let attrs = attributes(tag);
        let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        let rel = get("rel").unwrap_or("").to_ascii_lowercase();
        let rels: Vec<&str> = rel.split_whitespace().collect();
        let touch = rels.iter().any(|r| r.starts_with("apple-touch-icon"));
        if !(rels.contains(&"icon") || touch) {
            continue;
        }
        let Some(href) = get("href").map(|h| h.replace("&amp;", "&")) else { continue };
        let Ok(href) = base.join(href.trim()) else { continue };
        if href.scheme() != "https" {
            continue;
        }
        let size = get("sizes").and_then(|s| {
            s.split_whitespace()
                .filter_map(|wh| {
                    let (w, h) = wh.to_ascii_lowercase().split_once('x').map(|(a, b)| (a.to_owned(), b.to_owned()))?;
                    Some(w.parse::<u32>().ok()?.max(h.parse::<u32>().ok()?))
                })
                .max()
        });
        let svg = get("type").is_some_and(|t| t.eq_ignore_ascii_case("image/svg+xml"))
            || href.path().to_ascii_lowercase().ends_with(".svg");
        out.push(IconLink { href, size, svg, touch });
    }
    out
}

fn attributes(tag: &str) -> Vec<(String, String)> {
    let b = tag.as_bytes();
    let mut i = tag.find(char::is_whitespace).unwrap_or(tag.len());
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
            i += 1;
        }
        let ns = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
            i += 1;
        }
        let name = tag[ns..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                let vs = i + 1;
                i = vs;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                value = tag[vs..i.min(b.len())].to_owned();
                i += 1;
            } else {
                let vs = i;
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = tag[vs..i].to_owned();
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
    out
}

/// Порядок попыток для 16 pt на Retina: векторный; наименьший не меньше 32 px; наибольший из меньших;
/// без размера (favicon.ico бывает и 16+32+48, и одним 16×16, как у YouTube); apple-touch-icon.
fn candidates(links: &[IconLink]) -> Vec<&IconLink> {
    let mut out: Vec<&IconLink> = links.iter().collect();
    out.sort_by_key(|l| match l.size {
        _ if l.touch => (4, 0),
        _ if l.svg => (0, 0),
        Some(px) if px >= WANT => (1, px),
        Some(px) => (2, WANT - px),
        None => (3, 0),
    });
    let mut seen = std::collections::HashSet::new();
    out.retain(|l| seen.insert(&l.href));
    out.truncate(MAX_ICONS);
    out
}

/// Наибольшая сторона картинки в пикселях — для PNG и ICO (каталог: 0 — это 256).
fn pixel_size(bytes: &[u8]) -> Option<u32> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some(w.max(h));
    }
    if bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() >= 6 {
        let n = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        return (0..n)
            .filter_map(|i| {
                let e = 6 + i * 16;
                let (w, h) = (*bytes.get(e)?, *bytes.get(e + 1)?);
                let side = |v: u8| if v == 0 { 256 } else { v as u32 };
                Some(side(w).max(side(h)))
            })
            .max();
    }
    None
}

/// Тип картинки по первым байтам; не картинка — None (страница ошибки, HTML вместо PNG).
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        Some("image/x-icon")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        let t = head.trim_start_matches('\u{feff}').trim_start();
        (t.starts_with("<svg") || (t.starts_with("<?xml") && head.contains("<svg"))).then_some("image/svg+xml")
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    fetched: u64,
    data: Option<String>,
}

fn cache_file(cache: &Path, domain: &str) -> PathBuf {
    cache.join("site-icons").join(format!("{}.json", domain.to_ascii_lowercase()))
}

fn read_cache(path: &Path) -> Option<Option<String>> {
    let c: Cached = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let ttl = if c.data.is_some() { HIT_TTL } else { MISS_TTL };
    (now_secs().saturating_sub(c.fetched) < ttl.as_secs()).then_some(c.data)
}

/// Значок сайта data: URL'ом; None — нет сети или у сайта ничего годного. Ошибки не выходят наружу:
/// это украшение.
pub async fn site_icon(cache: &Path, domain: &str) -> Option<String> {
    let page = home_page(domain)?;
    let file = cache_file(cache, domain);
    if let Some(hit) = read_cache(&file) {
        return hit;
    }
    // Сайт не ответил — это не «значка нет»: спросим в следующий раз
    let data = tokio::time::timeout(TOTAL_TIMEOUT, fetch(page)).await.ok()??;
    if let Some(dir) = file.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ =
        fs::write(&file, serde_json::to_vec(&Cached { fetched: now_secs(), data: data.clone() }).unwrap_or_default());
    data
}

/// None — сайт не ответил; `Some(None)` — годного значка у него нет.
async fn fetch(page: Url) -> Option<Option<String>> {
    let client = reqwest::Client::builder()
        // Обычный браузерный заголовок: с «FairSave/…» часть сайтов отдаёт заглушку
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15")
        .timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() >= 5 || a.url().scheme() != "https" {
                a.stop()
            } else {
                a.follow()
            }
        }))
        .build()
        .ok()?;
    let mut resp = client.get(page).send().await.ok()?;
    let base = resp.url().clone();
    let mut page = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        page.extend_from_slice(&chunk);
        if page.len() >= PAGE_LIMIT || contains_ignore_case(&page, b"</head>") {
            break;
        }
    }
    let html = String::from_utf8_lossy(&page[..page.len().min(PAGE_LIMIT)]);
    let links = parse_icon_links(&html, &base);
    // Последним — тот же /favicon.ico, что взял бы браузер
    let default = base.join("/favicon.ico").ok()?;
    let mut hrefs: Vec<&Url> = candidates(&links).into_iter().map(|l| &l.href).collect();
    if !hrefs.contains(&&default) {
        hrefs.push(&default);
    }
    // Мелкий — на случай, если крупнее не найдётся
    let mut small: Option<Icon> = None;
    for href in hrefs {
        let Some(icon) = fetch_icon(&client, href).await else { continue };
        if pixel_size(&icon.0).is_none_or(|px| px >= WANT) {
            return Some(Some(data_url(&icon)));
        }
        small.get_or_insert(icon);
    }
    Some(small.as_ref().map(data_url))
}

fn data_url((bytes, mime): &Icon) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Байты картинки и её MIME по сигнатуре.
type Icon = (Vec<u8>, &'static str);

/// Не картинка — None.
async fn fetch_icon(client: &reqwest::Client, url: &Url) -> Option<Icon> {
    let mut resp = client.get(url.clone()).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > ICON_LIMIT {
            return None;
        }
    }
    let mime = sniff(&bytes)?;
    Some((bytes, mime))
}

fn contains_ignore_case(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    fn base(u: &str) -> Url {
        Url::parse(u).unwrap()
    }

    #[test]
    fn youtube_объявляет_32_48_96_144_и_берётся_32() {
        // Строки с главной youtube.com; favicon.ico там 16×16
        let html = r#"<link rel="shortcut icon" href="https://www.youtube.com/s/desktop/b8c5c80a/img/favicon.ico" type="image/x-icon">
<link rel="icon" href="https://www.youtube.com/s/desktop/b8c5c80a/img/favicon_32x32.png" sizes="32x32">
<link rel="icon" href="https://www.youtube.com/s/desktop/b8c5c80a/img/favicon_48x48.png" sizes="48x48">
<link rel="icon" href="https://www.youtube.com/s/desktop/b8c5c80a/img/favicon_96x96.png" sizes="96x96">
<link rel="icon" href="https://www.youtube.com/s/desktop/b8c5c80a/img/favicon_144x144.png" sizes="144x144">
<link rel="manifest" href="/manifest.webmanifest" crossorigin="use-credentials">"#;
        let links = parse_icon_links(html, &base("https://www.youtube.com/"));
        assert_eq!(links.len(), 5, "{links:?}");
        let order = candidates(&links);
        assert!(order[0].href.as_str().ends_with("favicon_32x32.png"), "{order:?}");
        assert!(order[4].href.as_str().ends_with("favicon.ico"), "{order:?}");
    }

    #[test]
    fn vimeo_только_apple_touch_и_ico_без_размера() {
        let html = r##"<link rel="apple-touch-icon-precomposed" href="https://f.vimeocdn.com/cms/images/apple-icon.png"/>
<link rel="mask-icon" href="https://f.vimeocdn.com/svg/iris_icon_v_64.svg" color="#17272e"/>
<link rel="shortcut icon" href="https://f.vimeocdn.com/cms/images/favicon.ico"/>"##;
        let links = parse_icon_links(html, &base("https://vimeo.com/"));
        assert_eq!(links.len(), 2, "mask-icon — одноцветный, мимо: {links:?}");
        let order = candidates(&links);
        // Сначала ico — если в нём есть 32 px; иначе 180-пиксельный apple-touch-icon
        assert!(!order[0].touch && order[1].touch, "{order:?}");
    }

    #[test]
    fn svg_и_относительные_адреса_и_разметка_без_кавычек() {
        let html = "<LINK REL=icon HREF=/i.svg type=image/svg+xml><link rel='icon' href='//cdn.x.com/a.png?v=1&amp;b=2' sizes='16x16 64x64'>";
        let links = parse_icon_links(html, &base("https://x.com/watch"));
        assert_eq!(links[0].href.as_str(), "https://x.com/i.svg");
        assert!(links[0].svg);
        assert_eq!(links[1].href.as_str(), "https://cdn.x.com/a.png?v=1&b=2");
        assert_eq!(links[1].size, Some(64));
        assert!(candidates(&links)[0].svg);
    }

    #[test]
    fn нет_размера_не_меньше_32_берётся_наибольший_http_мимо() {
        let html = r#"<link rel="icon" href="/16.png" sizes="16x16"><link rel="icon" href="/24.png" sizes="24x24"><link rel="icon" href="http://x.com/big.png" sizes="512x512">"#;
        let links = parse_icon_links(html, &base("https://x.com/"));
        assert_eq!(links.len(), 2, "http — мимо: {links:?}");
        assert!(candidates(&links)[0].href.as_str().ends_with("/24.png"));
    }

    #[test]
    fn сайт_не_заставит_обойти_тысячи_адресов() {
        let html: String = (0..1000).map(|n| format!("<link rel=icon sizes=1x1 href=//h.x/{}>", n / 2)).collect();
        let links = parse_icon_links(&html, &base("https://x.com/"));
        let order = candidates(&links);
        assert_eq!(order.len(), MAX_ICONS);
        assert_eq!(order[1].href.as_str(), "https://h.x/1", "один адрес — один запрос");
    }

    #[test]
    fn домен_из_окна_проверяется() {
        for ok in ["youtube.com", "www.youtube.com", "m.vk.com", "xn--80ak6aa92e.com"] {
            assert!(home_page(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "localhost",
            "localhost.",
            "127.0.0.1",
            "0x7f.1",
            "2130706433",
            "a b.com",
            "a.com/x",
            "a.com:8443",
            "user@a.com",
            "[::1]",
            "../x.com",
        ] {
            assert!(home_page(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn размер_из_самого_файла() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&32u32.to_be_bytes());
        assert_eq!(pixel_size(&png), Some(32));
        // ICO: два образа, 16 и 0 (= 256)
        let mut ico = vec![0, 0, 1, 0, 2, 0];
        ico.extend([16, 16].iter().chain([0u8; 14].iter()));
        ico.extend([0, 0].iter().chain([0u8; 14].iter()));
        assert_eq!(pixel_size(&ico), Some(256));
        // У YouTube favicon.ico — один образ 16×16
        let mut yt = vec![0, 0, 1, 0, 1, 0, 16, 16];
        yt.extend([0u8; 14]);
        assert_eq!(pixel_size(&yt), Some(16));
    }

    #[test]
    fn картинка_по_байтам_а_не_по_заголовку() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff(&[0, 0, 1, 0, 1, 0]), Some("image/x-icon"));
        assert_eq!(sniff(b"<?xml version=\"1.0\"?><svg xmlns=\"\"/>"), Some("image/svg+xml"));
        assert_eq!(sniff(b"<!doctype html><html>404</html>"), None);
    }

    #[test]
    fn кэш_помнит_и_удачу_и_неудачу() {
        let dir = scratch("icons");
        let f = cache_file(&dir, "Example.com");
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, serde_json::to_vec(&Cached { fetched: now_secs(), data: Some("data:x".into()) }).unwrap())
            .unwrap();
        assert_eq!(read_cache(&f), Some(Some("data:x".into())));
        fs::write(
            &f,
            serde_json::to_vec(&Cached { fetched: now_secs() - MISS_TTL.as_secs() - 1, data: None }).unwrap(),
        )
        .unwrap();
        assert_eq!(read_cache(&f), None, "неудача устарела за сутки — спросим снова");
    }

    /// Живой сайт: `cargo test -- --ignored site_icon_живой_youtube`
    #[tokio::test]
    #[ignore]
    async fn site_icon_живой_youtube() {
        let dir = scratch("icons-live");
        let data = site_icon(&dir, "www.youtube.com").await.expect("значок YouTube");
        assert!(data.starts_with("data:image/png;base64,"), "{}", &data[..40]);
    }
}
