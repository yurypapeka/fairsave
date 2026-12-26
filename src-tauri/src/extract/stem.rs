//! Имя файла «Название [id]»: как его строит yt-dlp, обрезка по байтам.

use std::path::Path;

/// Имя, которое yt-dlp сам построил под наш шаблон. Запасной вариант —
/// та же замена запрещённых символов, что делает yt-dlp (полноширинные аналоги).
pub(super) fn file_stem_of(json: &serde_json::Value, title: &str, id: &str) -> String {
    let from_ytdlp = json
        .get("requested_downloads")
        .and_then(|r| r.get(0))
        .and_then(|r| r.get("filename").or_else(|| r.get("_filename")))
        .and_then(|f| f.as_str())
        .and_then(|f| Path::new(f).file_stem().map(|s| s.to_string_lossy().into_owned()))
        .filter(|s| !s.trim().is_empty())
        // Та же очистка, что в плане (engine): имя в окне и на диске совпадает
        .map(|s| sanitize_stem(&s));
    from_ytdlp.unwrap_or_else(|| {
        // Как `%(title).200B [%(id)s]`: режется заголовок, а не id.
        let title = cut_bytes(&sanitize_stem(title), 200);
        sanitize_stem(&format!("{title} [{id}]"))
    })
}

/// Обрезать по границе символа, не длиннее `max` байт.
fn cut_bytes(s: &str, max: usize) -> String {
    let mut cut = s.len().min(max);
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s[..cut].trim_end().to_owned()
}

/// Потолок имени без расширения: до 200 байт заголовка плюс « [id]» (14 байт у YouTube);
/// остаток до 255 байт APFS/NTFS — суффикс обрезки (до 22 байт), « (2)» и расширение.
const STEM_MAX_BYTES: usize = 220;

/// Ужать имя до `max` единиц UTF-16 (так меряет длину пути Windows), сохранив
/// « [id]» в конце — по нему имя узнаётся и не путается с другими.
pub fn fit_stem(stem: &str, max: usize) -> String {
    let units = |s: &str| s.chars().map(char::len_utf16).sum::<usize>();
    if units(stem) <= max {
        return stem.to_owned();
    }
    let tail = stem
        .rfind(" [")
        .filter(|_| stem.ends_with(']'))
        .map(|i| &stem[i..])
        .filter(|t| units(t) < max / 2)
        .unwrap_or("");
    let head = &stem[..stem.len() - tail.len()];
    let room = max - units(tail);
    let mut out = String::new();
    let mut used = 0;
    for c in head.chars() {
        used += c.len_utf16();
        if used > room {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end();
    format!("{out}{tail}")
}

/// Сделать из строки безопасное имя файла тем же способом, что yt-dlp.
pub fn sanitize_stem(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| match c {
            '/' => '⧸',
            '\\' => '⧹',
            ':' => '：',
            '*' => '＊',
            '?' => '？',
            '"' => '＂',
            '<' => '＜',
            '>' => '＞',
            '|' => '｜',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    // Windows отбрасывает конечные точки и пробелы, а имя «.» или «..» — не имя.
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    let out = cut_bytes(out.trim_start_matches('.').trim(), STEM_MAX_BYTES);
    if out.is_empty() {
        "video".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::*;
    use serde_json::json;

    #[test]
    fn имя_файла_берётся_у_самого_ytdlp() {
        // requested_downloads[0].filename из настоящей пробы TED с нашим шаблоном
        let j = json!({"id": "iG9CE55wbtY", "title": "Do schools kill creativity? | Sir Ken Robinson | TED",
                       "requested_downloads": [{"filename": "Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].webm"}]});
        let m = parse_media(&j);
        assert_eq!(m.file_stem, "Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY]");
        // Без requested_downloads — та же замена символов своими силами
        let j = json!({"id": "iG9CE55wbtY", "title": "Do schools kill creativity? | Sir Ken Robinson | TED"});
        assert_eq!(parse_media(&j).file_stem, "Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY]");
    }

    #[test]
    fn очистка_имени_не_пропускает_пути() {
        assert_eq!(sanitize_stem("../../etc/passwd"), "⧸..⧸etc⧸passwd");
        assert_eq!(sanitize_stem("..."), "video");
        assert!(sanitize_stem(&"я".repeat(300)).len() <= STEM_MAX_BYTES);
    }

    #[test]
    fn ужатое_под_путь_windows_имя_сохраняет_id() {
        let stem = format!("{} [1084537]", "Long Vimeo title ".repeat(8).trim_end());
        let short = fit_stem(&stem, 80);
        assert!(short.encode_utf16().count() <= 80, "{short}");
        assert!(short.ends_with(" [1084537]"));
        assert_eq!(fit_stem("Короткое [aqz-KE-bpKQ]", 80), "Короткое [aqz-KE-bpKQ]");
    }

    #[test]
    fn длинный_заголовок_не_теряет_id() {
        // Кириллический заголовок: yt-dlp режет .200B только заголовок — имя 219 байт с « [id]»
        // на конце
        let long = "я".repeat(150);
        let stem = format!("{} [aqz-KE-bpKQ]", cut_bytes(&long, 200));
        assert_eq!(sanitize_stem(&stem), stem, "имя yt-dlp проходит очистку без изменений");
        let m = parse_media(&json!({"id": "aqz-KE-bpKQ", "title": long}));
        assert!(m.file_stem.ends_with(" [aqz-KE-bpKQ]"), "{}", m.file_stem);
    }
}
