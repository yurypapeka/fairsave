//! Отрезок (`--download-sections`): yt-dlp режет только картинку и звук, а главы, метки
//! SponsorBlock и субтитры кладёт со временем целого ролика (yt-dlp#4192).
//!
//! Поэтому отрезку собираем свой JSON для `--load-info-json` ([`section_info`]): главы с
//! метками вставок ([`mark_sponsors`]), обрезанные и сдвинутые ([`clip_chapters`]), и
//! вырезанные субтитры ([`cut_vtt`]) текстом в `data` вместо `url`. Встраивает их yt-dlp.
//!
//! Не `EmbedSubtitle+ffmpeg_i2:-ss … -t …`: реплика, начатая до отрезка, сдвигает остальные
//! на 0.4 с позже картинки, а `-t` у mov_text не срабатывает.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use serde_json::{json, Value};

use crate::extract::SponsorSegment;

/// Кусок главы короче этого после обрезки — не глава: в плеере это пустая строка в списке.
const MIN_CLIP_CHAPTER: f64 = 0.5;
/// `_TINY_CHAPTER_DURATION` из modify_chapters.py yt-dlp.
const TINY_CHAPTER: f64 = 1.0;

/// Конец главы `i`: `end_time`, нет — начало следующей.
fn chapter_end(chapters: &[Value], i: usize) -> Option<f64> {
    let start = |c: &Value| c.get("start_time").and_then(Value::as_f64);
    chapters[i].get("end_time").and_then(Value::as_f64).or_else(|| chapters.get(i + 1).and_then(start))
}

/// Главы, обрезанные отрезком [from, to] и сдвинутые к его началу: главы 0–79 и 79–248 у
/// отрезка 60–130 — 0–19 и 19–70. Нет конца — до начала следующей.
pub fn clip_chapters(chapters: &[Value], from: f64, to: f64) -> Vec<Value> {
    let start = |c: &Value| c.get("start_time").and_then(Value::as_f64);
    let mut out = Vec::new();
    for (i, c) in chapters.iter().enumerate() {
        let Some(s) = start(c) else { continue };
        let e = chapter_end(chapters, i).unwrap_or(to);
        let (a, b) = (s.max(from), e.min(to));
        if b - a < MIN_CLIP_CHAPTER {
            continue;
        }
        let mut clipped = c.clone();
        if let Some(obj) = clipped.as_object_mut() {
            obj.insert("start_time".into(), json!(((a - from) * 1000.0).round() / 1000.0));
            obj.insert("end_time".into(), json!(((b - from) * 1000.0).round() / 1000.0));
        }
        out.push(clipped);
    }
    // Выброшенный кусок в начале отдаём следующей главе: если первая глава начинается не с
    // нуля, yt-dlp вставляет перед ней «<Untitled Chapter 1>».
    if let Some(first) = out.first_mut() {
        if first["start_time"].as_f64().is_some_and(|s| s < MIN_CLIP_CHAPTER) {
            first["start_time"] = json!(0.0);
        }
    }
    out
}

/// Выбранные субтитры отрезка: язык и вид — как в запросе, текст — уже вырезанный.
pub struct SectionSubs<'a> {
    pub lang: &'a str,
    pub auto: bool,
    pub vtt: String,
}

/// JSON отрезка [from, to] для `--load-info-json`: копия пробы с главами отрезка (и метками
/// вставок) и вырезанными субтитрами. Язык кладём туда, где его возьмёт yt-dlp: с
/// `--write-auto-subs` — в `automatic_captions`, без него — в `subtitles`.
///
/// Без `webpage_url`: не скачав по JSON, yt-dlp молча извлекает ссылку заново и кладёт
/// главы и субтитры целого ролика; без адреса это отказ, и движок повторяет через
/// подготовку. Кроме этого `webpage_url` нужен только `--write-link` и `--embed-metadata`.
pub fn section_info(
    info: &Value,
    from: f64,
    to: f64,
    sponsors: &[SponsorSegment],
    subtitles: Option<SectionSubs>,
) -> Value {
    let mut out = info.clone();
    let chapters = info.get("chapters").and_then(Value::as_array).cloned().unwrap_or_default();
    let chapters = if sponsors.is_empty() {
        chapters
    } else {
        let title = info.get("title").and_then(Value::as_str).unwrap_or_default();
        mark_sponsors(&chapters, sponsors, info.get("duration").and_then(Value::as_f64), title)
    };
    let Some(obj) = out.as_object_mut() else { return out };
    obj.remove("webpage_url");
    obj.insert("chapters".into(), Value::Array(clip_chapters(&chapters, from, to)));
    if let Some(subs) = subtitles {
        let kind = if subs.auto { "automatic_captions" } else { "subtitles" };
        let name = info
            .get(kind)
            .and_then(|k| k.get(subs.lang))
            .and_then(Value::as_array)
            .and_then(|l| l.iter().find_map(|f| f.get("name").and_then(Value::as_str)))
            .map(str::to_owned);
        let mut entry = json!({"ext": "vtt", "data": subs.vtt});
        if let Some(name) = name {
            entry["name"] = json!(name);
        }
        let map = obj.entry(kind).or_insert_with(|| json!({}));
        if !map.is_object() {
            *map = json!({});
        }
        map[subs.lang] = json!([entry]);
    }
    out
}

/// Названия категорий — `SponsorBlockPP.CATEGORIES` yt-dlp: из них заголовок главы вставки.
fn category_name(category: &str) -> &str {
    match category {
        "sponsor" => "Sponsor",
        "intro" => "Intermission/Intro Animation",
        "outro" => "Endcards/Credits",
        "selfpromo" => "Unpaid/Self Promotion",
        "preview" => "Preview/Recap",
        "filler" => "Filler Tangent",
        "interaction" => "Interaction Reminder",
        "music_offtopic" => "Non-Music Section",
        "hook" => "Hook/Greetings",
        "poi_highlight" => "Highlight",
        "chapter" => "Chapter",
        other => other,
    }
}

/// Метки SponsorBlock главами, как у yt-dlp `--sponsorblock-mark`: порт
/// `_remove_marked_arrange_sponsors` и `_remove_tiny_rename_sponsors` (ModifyChaptersPP) без
/// ветвей вырезания. Глав нет — одна на всё видео с его названием, как у yt-dlp.
pub fn mark_sponsors(
    chapters: &[Value],
    segments: &[SponsorSegment],
    duration: Option<f64>,
    title: &str,
) -> Vec<Value> {
    if segments.is_empty() {
        return chapters.to_vec();
    }
    let start = |c: &Value| c.get("start_time").and_then(Value::as_f64);
    let mut items = Vec::new();
    for (i, c) in chapters.iter().enumerate() {
        let Some(s) = start(c) else { continue };
        let e = chapter_end(chapters, i).or(duration).unwrap_or(s);
        items.push(Ch::normal(s, e, c.clone()));
    }
    if items.is_empty() {
        let end = duration.unwrap_or_else(|| segments.iter().map(|s| s.end).fold(0.0, f64::max));
        items.push(Ch::normal(0.0, end, json!({"title": title})));
    }
    for s in segments {
        items.push(Ch::sponsor(s.start, s.end, &s.category));
    }
    tiny_rename(arrange(items))
}

/// Глава по ходу расстановки: обычная (`cats` — None) или вставка со своими категориями
/// (`_categories` yt-dlp: категория, начало, конец, название).
#[derive(Debug, Clone)]
struct Ch {
    start: f64,
    end: f64,
    /// JSON обычной главы — её заголовок и прочие поля остаются при ней.
    json: Value,
    cats: Option<Vec<(String, f64, f64, String)>>,
    /// `_was_cut`: кусок, оставшийся от деления, — короткий сливается с соседом.
    was_cut: bool,
}

impl Ch {
    fn normal(start: f64, end: f64, json: Value) -> Self {
        Self { start, end, json, cats: None, was_cut: false }
    }

    fn sponsor(start: f64, end: f64, category: &str) -> Self {
        let name = category_name(category).to_owned();
        Self {
            start,
            end,
            json: Value::Null,
            cats: Some(vec![(category.to_owned(), start, end, name)]),
            was_cut: false,
        }
    }
}

/// Элемент очереди: по началу, затем по номеру — как кортеж `(start_time, i, c)` в heapq
/// yt-dlp; затем по порядку постановки, чтобы равные не сравнивались дальше.
struct Queued {
    start: f64,
    index: usize,
    seq: usize,
    ch: Ch,
}

impl PartialEq for Queued {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Queued {}

impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Queued {
    /// BinaryHeap отдаёт наибольший, heapq — наименьший: порядок перевёрнут.
    fn cmp(&self, other: &Self) -> Ordering {
        other.start.total_cmp(&self.start).then(other.index.cmp(&self.index)).then(other.seq.cmp(&self.seq))
    }
}

/// `_remove_marked_arrange_sponsors` без вырезания: главы и вставки по очереди начал;
/// перекрытие делит главу, хвост уходит обратно в очередь.
fn arrange(items: Vec<Ch>) -> Vec<Ch> {
    let mut heap = BinaryHeap::new();
    let mut seq = 0usize;
    let mut push = |heap: &mut BinaryHeap<Queued>, index: usize, ch: Ch| {
        heap.push(Queued { start: ch.start, index, seq, ch });
        seq += 1;
    };
    for (i, ch) in items.into_iter().enumerate() {
        push(&mut heap, i, ch);
    }
    // append_chapter: длина сохраняется, начало — конец предыдущей
    let append = |out: &mut Vec<Ch>, mut c: Ch| {
        let length = c.end - c.start;
        if length <= 0.0 {
            return;
        }
        let start = out.last().map_or(0.0, |p| p.end);
        c.start = start;
        c.end = start + length;
        out.push(c);
    };

    let mut out = Vec::new();
    let Some(first) = heap.pop() else { return out };
    let (mut cur_i, mut cur) = (first.index, first.ch);
    while let Some(next) = heap.pop() {
        let (i, mut c) = (next.index, next.ch);
        if cur.end <= c.start {
            append(&mut out, cur);
            cur_i = i;
            cur = c;
            continue;
        }
        if c.cats.is_none() {
            // (вставка, обычная): хвост главы из-под вставки — обратно в очередь, целиком под
            // ней — пропадает. (Обычная, обычная) у yt-dlp — assert; здесь так же, хвостом.
            if cur.end < c.end {
                c.start = cur.end;
                c.was_cut = true;
                push(&mut heap, i, c);
            }
            continue;
        }
        // (обычная, вставка) и (вставка, вставка)
        cur.was_cut = true;
        c.was_cut = true;
        if cur.end > c.end {
            let mut after = cur.clone();
            after.start = c.end;
            push(&mut heap, cur_i, after);
        } else if c.end > cur.end {
            let mut after = c.clone();
            after.start = cur.end;
            push(&mut heap, cur_i, after);
            c.end = cur.end;
        }
        // (вставка, вставка): в перекрытии — категории обеих
        if let Some(prev) = &cur.cats {
            let mut cats = prev.clone();
            cats.extend(c.cats.take().unwrap_or_default());
            c.cats = Some(cats);
        }
        cur.end = c.start;
        append(&mut out, cur);
        cur_i = i;
        cur = c;
    }
    append(&mut out, cur);
    out
}

/// `_remove_tiny_rename_sponsors`: кусок короче секунды от деления (или вставка) сливается с
/// соседом своего рода; вставки получают заголовок, соседние одноимённые сливаются.
/// Короткие главы самого ролика не трогаются.
fn tiny_rename(mut chapters: Vec<Ch>) -> Vec<Value> {
    // (глава, это уже названная вставка — 'categories' in old_c у yt-dlp)
    let mut out: Vec<(Ch, bool)> = Vec::new();
    let n = chapters.len();
    for i in 0..n {
        let mut c = chapters[i].clone();
        let is_sponsor = c.cats.is_some();
        if (c.was_cut || is_sponsor) && c.end - c.start < TINY_CHAPTER {
            if out.is_empty() {
                if i + 1 < n {
                    chapters[i + 1].start = c.start;
                    continue;
                }
            } else {
                if i + 1 < n {
                    let prev_is_sponsor = out.last().is_some_and(|(_, s)| *s);
                    let next_is_sponsor = chapters[i + 1].cats.is_some();
                    if (!is_sponsor && prev_is_sponsor && !next_is_sponsor)
                        || (is_sponsor && !prev_is_sponsor && next_is_sponsor)
                    {
                        chapters[i + 1].start = c.start;
                        continue;
                    }
                }
                if let Some((prev, _)) = out.last_mut() {
                    prev.end = c.end;
                }
                continue;
            }
        }
        let named = match c.cats.take() {
            Some(cats) => {
                // Название — у самой короткой вставки в перекрытии (первой из равных, как min)
                let mut best = &cats[0];
                for x in &cats[1..] {
                    if x.2 - x.1 < best.2 - best.1 {
                        best = x;
                    }
                }
                let categories = ordered(cats.iter().map(|x| x.0.as_str()));
                let names = ordered(cats.iter().map(|x| x.3.as_str()));
                let title = format!("[SponsorBlock]: {}", names.join(", "));
                if let Some((prev, true)) = out.last_mut() {
                    if prev.json.get("title").and_then(Value::as_str) == Some(title.as_str()) {
                        prev.end = c.end;
                        continue;
                    }
                }
                c.json = json!({
                    "category": best.0,
                    "categories": categories,
                    "name": best.3,
                    "category_names": names,
                    "title": title,
                });
                true
            }
            None => false,
        };
        out.push((c, named));
    }
    out.into_iter()
        .map(|(c, _)| {
            let mut v = if c.json.is_object() { c.json } else { json!({}) };
            v["start_time"] = json!(c.start);
            v["end_time"] = json!(c.end);
            v
        })
        .collect()
}

/// `orderedSet`: без повторов, в порядке первого появления.
fn ordered<'a>(items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for x in items {
        if !out.iter().any(|y| y == x) {
            out.push(x.to_owned());
        }
    }
    out
}

/// Время WebVTT в миллисекундах: «hh:mm:ss.ttt» или «mm:ss.ttt» (часов бывает и больше
/// двух знаков).
fn vtt_ms(s: &str) -> Option<i64> {
    let (hms, frac) = s.split_once('.')?;
    if frac.len() != 3 || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let num = |p: &str| -> Option<i64> {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [m, s] => (0, num(m)?, num(s)?),
        [h, m, s] => (num(h)?, num(m)?, num(s)?),
        _ => return None,
    };
    if m > 59 || sec > 59 {
        return None;
    }
    Some(((h * 60 + m) * 60 + sec) * 1000 + frac.parse::<i64>().ok()?)
}

fn vtt_time(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Субтитры WebVTT отрезка [from, to]: реплики, задевающие отрезок, со временем от его
/// начала, обрезанные его границами. Шапка, стили и заметки — как были; время внутри
/// реплики (караоке YouTube «<00:05:00.320>») сдвигается так же.
///
/// Реплики разделяет только пустая строка: строка из пробела — текст (у автосубтитров
/// YouTube — в каждой второй реплике), и разбор по `trim()` рвёт реплику пополам.
pub fn cut_vtt(text: &str, from: f64, to: f64) -> String {
    let (from, to) = ((from * 1000.0).round() as i64, (to * 1000.0).round() as i64);
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        if line.is_empty() {
            if !block.is_empty() {
                blocks.push(std::mem::take(&mut block));
            }
        } else {
            block.push(line);
        }
    }
    if !block.is_empty() {
        blocks.push(block);
    }

    let mut out: Vec<String> = Vec::new();
    if !blocks.first().is_some_and(|b| b[0].starts_with("WEBVTT")) {
        out.push("WEBVTT".into());
    }
    for lines in &blocks {
        // Шапка, NOTE, STYLE, REGION — без «-->»: как были
        let Some(t) = lines.iter().position(|l| l.contains("-->")) else {
            out.push(lines.join("\n"));
            continue;
        };
        let Some((left, right)) = lines[t].split_once("-->") else { continue };
        let right = right.trim_start();
        let end_token = right.split_whitespace().next().unwrap_or_default();
        let settings = &right[end_token.len()..];
        let (Some(start), Some(end)) = (vtt_ms(left.trim()), vtt_ms(end_token)) else {
            continue;
        };
        if end <= from || start >= to {
            continue;
        }
        let (s, e) = (start.max(from) - from, end.min(to) - from);
        if e <= s {
            continue;
        }
        let mut cue: Vec<String> = lines[..t].iter().map(|l| (*l).to_owned()).collect();
        cue.push(format!("{} --> {}{}", vtt_time(s), vtt_time(e), settings));
        cue.extend(lines[t + 1..].iter().map(|l| shift_inline(l, from, s, e)));
        out.push(cue.join("\n"));
    }
    let mut result = out.join("\n\n");
    result.push('\n');
    result
}

/// Время внутри реплики («<00:05:00.320>»): сдвинуть к началу отрезка и удержать в
/// пределах реплики [s, e]. Прочие теги (<c>, </c>, <v Имя>) — как были.
fn shift_inline(line: &str, from: i64, s: i64, e: i64) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let Some(close) = tail.find('>') else {
            out.push_str(tail);
            rest = "";
            break;
        };
        match vtt_ms(&tail[1..close]) {
            Some(t) => {
                out.push('<');
                out.push_str(&vtt_time((t - from).clamp(s, e)));
                out.push('>');
            }
            None => out.push_str(&tail[..=close]),
        }
        rest = &tail[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters(ends: &[f64], titles: &[&str]) -> Vec<(f64, f64, String)> {
        let mut start = 0.0;
        ends.iter()
            .zip(titles)
            .map(|(e, t)| {
                let c = (start, *e, (*t).to_owned());
                start = *e;
                c
            })
            .collect()
    }

    /// Как `_remove_marked_arrange_sponsors_test_impl` yt-dlp: главы и вставки — одним
    /// списком в том же порядке, сравниваются начало, конец и заголовок.
    fn arranged(items: Vec<Ch>) -> Vec<(f64, f64, String)> {
        tiny_rename(arrange(items))
            .into_iter()
            .map(|c| {
                (
                    c["start_time"].as_f64().unwrap(),
                    c["end_time"].as_f64().unwrap(),
                    c["title"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect()
    }

    fn normal(start: f64, end: f64, title: &str) -> Ch {
        Ch::normal(start, end, json!({"start_time": start, "end_time": end, "title": title}))
    }

    fn normals(ends: &[f64], titles: &[&str]) -> Vec<Ch> {
        chapters(ends, titles).into_iter().map(|(s, e, t)| normal(s, e, &t)).collect()
    }

    fn assert_same(actual: Vec<(f64, f64, String)>, expected: Vec<(f64, f64, String)>) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}\n!=\n{expected:?}");
        for (a, e) in actual.iter().zip(&expected) {
            assert!((a.0 - e.0).abs() < 1e-9 && (a.1 - e.1).abs() < 1e-9 && a.2 == e.2, "{actual:?}\n!=\n{expected:?}");
        }
    }

    const SP: &str = "[SponsorBlock]: Sponsor";
    const SELF: &str = "[SponsorBlock]: Unpaid/Self Promotion";

    /// Случаи test_postprocessors.py yt-dlp (TestModifyChaptersPP) без вырезания — порт
    /// обязан расставлять главы ровно как оригинал.
    #[test]
    fn вставки_ложатся_на_главы_как_у_ytdlp() {
        let sp = |s, e, c| Ch::sponsor(s, e, c);
        // CanGetThroughUnaltered
        assert_same(
            arranged(normals(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", "c3", "c4"])),
            chapters(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", "c3", "c4"]),
        );
        // ChapterWithSponsors
        let mut v = normals(&[70.0], &["c"]);
        v.extend([sp(10.0, 20.0, "sponsor"), sp(30.0, 40.0, "preview"), sp(50.0, 60.0, "filler")]);
        assert_same(
            arranged(v),
            chapters(
                &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0],
                &["c", SP, "c", "[SponsorBlock]: Preview/Recap", "c", "[SponsorBlock]: Filler Tangent", "c"],
            ),
        );
        // UniqueNamesForOverlappingSponsors
        let mut v = normals(&[120.0], &["c"]);
        v.extend([
            sp(10.0, 45.0, "sponsor"),
            sp(20.0, 40.0, "selfpromo"),
            sp(50.0, 70.0, "sponsor"),
            sp(60.0, 85.0, "selfpromo"),
            sp(90.0, 120.0, "selfpromo"),
            sp(100.0, 110.0, "sponsor"),
        ]);
        assert_same(
            arranged(v),
            chapters(
                &[10.0, 20.0, 40.0, 45.0, 50.0, 60.0, 70.0, 85.0, 90.0, 100.0, 110.0, 120.0],
                &[
                    "c",
                    SP,
                    "[SponsorBlock]: Sponsor, Unpaid/Self Promotion",
                    SP,
                    "c",
                    SP,
                    "[SponsorBlock]: Sponsor, Unpaid/Self Promotion",
                    SELF,
                    "c",
                    SELF,
                    "[SponsorBlock]: Unpaid/Self Promotion, Sponsor",
                    SELF,
                ],
            ),
        );
        // ChapterWithAdjacentSponsors
        let mut v = normals(&[70.0], &["c"]);
        v.extend([sp(10.0, 20.0, "sponsor"), sp(20.0, 30.0, "selfpromo"), sp(30.0, 40.0, "interaction")]);
        assert_same(
            arranged(v),
            chapters(&[10.0, 20.0, 30.0, 40.0, 70.0], &["c", SP, SELF, "[SponsorBlock]: Interaction Reminder", "c"]),
        );
        // ChapterWithOverlappingSponsors
        let mut v = normals(&[70.0], &["c"]);
        v.extend([sp(10.0, 30.0, "sponsor"), sp(20.0, 50.0, "selfpromo"), sp(40.0, 60.0, "interaction")]);
        assert_same(
            arranged(v),
            chapters(
                &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0],
                &[
                    "c",
                    SP,
                    "[SponsorBlock]: Sponsor, Unpaid/Self Promotion",
                    SELF,
                    "[SponsorBlock]: Unpaid/Self Promotion, Interaction Reminder",
                    "[SponsorBlock]: Interaction Reminder",
                    "c",
                ],
            ),
        );
        // ChapterWithRunsOfOverlappingSponsors
        let mut v = normals(&[170.0], &["c"]);
        v.extend([
            sp(0.0, 30.0, "intro"),
            sp(20.0, 50.0, "sponsor"),
            sp(40.0, 60.0, "selfpromo"),
            sp(70.0, 90.0, "sponsor"),
            sp(80.0, 100.0, "sponsor"),
            sp(90.0, 110.0, "sponsor"),
            sp(120.0, 140.0, "selfpromo"),
            sp(130.0, 160.0, "interaction"),
            sp(150.0, 170.0, "outro"),
        ]);
        assert_same(
            arranged(v),
            chapters(
                &[20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 110.0, 120.0, 130.0, 140.0, 150.0, 160.0, 170.0],
                &[
                    "[SponsorBlock]: Intermission/Intro Animation",
                    "[SponsorBlock]: Intermission/Intro Animation, Sponsor",
                    SP,
                    "[SponsorBlock]: Sponsor, Unpaid/Self Promotion",
                    SELF,
                    "c",
                    SP,
                    "c",
                    SELF,
                    "[SponsorBlock]: Unpaid/Self Promotion, Interaction Reminder",
                    "[SponsorBlock]: Interaction Reminder",
                    "[SponsorBlock]: Interaction Reminder, Endcards/Credits",
                    "[SponsorBlock]: Endcards/Credits",
                ],
            ),
        );
        // SponsorOverlapsMultipleChapters
        let mut v = normals(&[20.0, 40.0, 60.0, 80.0, 100.0], &["c1", "c2", "c3", "c4", "c5"]);
        v.push(sp(10.0, 90.0, "sponsor"));
        assert_same(arranged(v), chapters(&[10.0, 90.0, 100.0], &["c1", SP, "c5"]));
        // SponsorsWithinSomeChaptersAndOverlappingOthers
        let mut v = normals(&[10.0, 40.0, 60.0, 80.0], &["c1", "c2", "c3", "c4"]);
        v.extend([sp(20.0, 30.0, "sponsor"), sp(50.0, 70.0, "selfpromo")]);
        assert_same(
            arranged(v),
            chapters(&[10.0, 20.0, 30.0, 40.0, 50.0, 70.0, 80.0], &["c1", "c2", SP, "c2", "c3", SELF, "c4"]),
        );
        // ChaptersAfterLastSponsor
        let mut v = normals(&[20.0, 40.0, 50.0, 60.0], &["c1", "c2", "c3", "c4"]);
        v.push(sp(10.0, 30.0, "music_offtopic"));
        assert_same(
            arranged(v),
            chapters(&[10.0, 30.0, 40.0, 50.0, 60.0], &["c1", "[SponsorBlock]: Non-Music Section", "c2", "c3", "c4"]),
        );
        // SponsorStartsAtChapterStart, SponsorEndsAtChapterEnd
        let mut v = normals(&[10.0, 20.0, 40.0], &["c1", "c2", "c3"]);
        v.push(sp(20.0, 30.0, "sponsor"));
        assert_same(arranged(v), chapters(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", SP, "c3"]));
        let mut v = normals(&[10.0, 30.0, 40.0], &["c1", "c2", "c3"]);
        v.push(sp(20.0, 30.0, "sponsor"));
        assert_same(arranged(v), chapters(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", SP, "c3"]));
        // SponsorCoincidesWithChapters
        let mut v = normals(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", "c3", "c4"]);
        v.push(sp(10.0, 30.0, "sponsor"));
        assert_same(arranged(v), chapters(&[10.0, 30.0, 40.0], &["c1", SP, "c4"]));
        // SponsorsAtVideoBoundaries
        let mut v = normals(&[20.0, 40.0, 60.0], &["c1", "c2", "c3"]);
        v.extend([sp(0.0, 10.0, "intro"), sp(50.0, 60.0, "outro")]);
        assert_same(
            arranged(v),
            chapters(
                &[10.0, 20.0, 40.0, 50.0, 60.0],
                &["[SponsorBlock]: Intermission/Intro Animation", "c1", "c2", "c3", "[SponsorBlock]: Endcards/Credits"],
            ),
        );
        // SponsorsOverlapChaptersAtVideoBoundaries
        let mut v = normals(&[10.0, 40.0, 50.0], &["c1", "c2", "c3"]);
        v.extend([sp(0.0, 20.0, "intro"), sp(30.0, 50.0, "outro")]);
        assert_same(
            arranged(v),
            chapters(
                &[20.0, 30.0, 50.0],
                &["[SponsorBlock]: Intermission/Intro Animation", "c2", "[SponsorBlock]: Endcards/Credits"],
            ),
        );
        // EverythingSponsored
        let mut v = normals(&[10.0, 20.0, 30.0, 40.0], &["c1", "c2", "c3", "c4"]);
        v.extend([sp(0.0, 20.0, "intro"), sp(20.0, 40.0, "outro")]);
        assert_same(
            arranged(v),
            chapters(
                &[20.0, 40.0],
                &["[SponsorBlock]: Intermission/Intro Animation", "[SponsorBlock]: Endcards/Credits"],
            ),
        );
        // TinyChaptersInTheOriginalArePreserved
        assert_same(
            arranged(normals(&[0.1, 0.2, 0.3, 0.4], &["c1", "c2", "c3", "c4"])),
            chapters(&[0.1, 0.2, 0.3, 0.4], &["c1", "c2", "c3", "c4"]),
        );
        // TinySponsorsAreIgnored
        let v = vec![
            sp(0.0, 0.1, "intro"),
            normal(0.1, 0.2, "c1"),
            sp(0.2, 0.3, "sponsor"),
            normal(0.3, 0.4, "c2"),
            sp(0.4, 0.5, "outro"),
        ];
        assert_same(arranged(v), chapters(&[0.3, 0.5], &["c1", "c2"]));
        // TinyChaptersResultingFromSponsorOverlapAreIgnored
        let mut v = normals(&[1.0, 3.0, 4.0], &["c1", "c2", "c3"]);
        v.push(sp(1.5, 2.5, "sponsor"));
        assert_same(arranged(v), chapters(&[1.5, 2.5, 4.0], &["c1", SP, "c3"]));
        // TinySponsorsOverlapsAreIgnored
        let mut v = normals(&[2.0, 3.0, 5.0], &["c1", "c2", "c3"]);
        v.extend([sp(1.0, 3.0, "sponsor"), sp(2.5, 4.0, "selfpromo")]);
        assert_same(arranged(v), chapters(&[1.0, 3.0, 4.0, 5.0], &["c1", SP, SELF, "c3"]));
        // TinySponsorsPrependedToTheNextSponsor
        let mut v = normals(&[4.0], &["c"]);
        v.extend([sp(1.5, 2.0, "sponsor"), sp(2.0, 4.0, "selfpromo")]);
        assert_same(arranged(v), chapters(&[1.5, 4.0], &["c", SELF]));
    }

    /// Главы и вставка eDzmoroQosA: yt-dlp с `--sponsorblock-mark sponsor` пишет в целый
    /// ролик ровно эти главы.
    fn edzmoroqosa() -> (Value, Vec<SponsorSegment>) {
        let info = json!({
            "id": "eDzmoroQosA",
            "webpage_url": "https://www.youtube.com/watch?v=eDzmoroQosA",
            "title": "Managing Expectations In Learning and Projects",
            "duration": 429.0,
            "chapters": [
                {"start_time": 0.0, "end_time": 53.0, "title": "The intermediate plateau"},
                {"start_time": 53.0, "end_time": 104.0, "title": "Managing expectations"},
                {"start_time": 104.0, "end_time": 155.0, "title": "The final stretch"},
                {"start_time": 155.0, "end_time": 225.0, "title": "Hours versus time"},
                {"start_time": 225.0, "end_time": 314.0, "title": "Embracing setbacks"},
                {"start_time": 314.0, "end_time": 393.0, "title": "Skillshare sponsorship"},
                {"start_time": 393.0, "end_time": 429.0, "title": "Final thoughts"}
            ],
            "subtitles": {},
            "automatic_captions": {"en": [{"ext": "json3", "url": "https://example.invalid/a", "name": "English"}, {"ext": "vtt", "url": "https://example.invalid/b", "name": "English"}]}
        });
        let seg = vec![SponsorSegment { start: 316.80133, end: 393.49994, category: "sponsor".into() }];
        (info, seg)
    }

    #[test]
    fn метки_целого_ролика_как_у_ytdlp() {
        let (info, seg) = edzmoroqosa();
        let marked = mark_sponsors(info["chapters"].as_array().unwrap(), &seg, Some(429.0), "");
        let got: Vec<(f64, f64, String)> = marked
            .iter()
            .map(|c| {
                (
                    c["start_time"].as_f64().unwrap(),
                    c["end_time"].as_f64().unwrap(),
                    c["title"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_same(
            got,
            vec![
                (0.0, 53.0, "The intermediate plateau".into()),
                (53.0, 104.0, "Managing expectations".into()),
                (104.0, 155.0, "The final stretch".into()),
                (155.0, 225.0, "Hours versus time".into()),
                (225.0, 314.0, "Embracing setbacks".into()),
                (314.0, 316.80133, "Skillshare sponsorship".into()),
                (316.80133, 393.49994, SP.into()),
                (393.49994, 429.0, "Final thoughts".into()),
            ],
        );
        assert_eq!(
            mark_sponsors(info["chapters"].as_array().unwrap(), &[], Some(429.0), ""),
            info["chapters"].as_array().unwrap().clone()
        );
    }

    #[test]
    fn без_глав_одна_глава_с_названием_как_у_ytdlp() {
        let seg = vec![SponsorSegment { start: 10.0, end: 20.0, category: "sponsor".into() }];
        let marked = mark_sponsors(&[], &seg, Some(60.0), "Ролик");
        let titles: Vec<&str> = marked.iter().map(|c| c["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["Ролик", SP, "Ролик"]);
        assert_eq!(marked[2]["end_time"], json!(60.0));
    }

    #[test]
    fn главы_отрезка_обрезаны_и_сдвинуты() {
        let ch = json!([
            {"start_time": 0.0, "end_time": 79.0, "title": "Проблема регулярности"},
            {"start_time": 79.0, "end_time": 248.0, "title": "Лень"},
            {"start_time": 248.0, "end_time": 562.0, "title": "Прокрастинация"},
            {"start_time": 562.0, "title": "Сила воли без конца"}
        ]);
        let ch = ch.as_array().unwrap();
        let c = clip_chapters(ch, 60.0, 130.0);
        assert_eq!(
            c,
            json!([
                {"start_time": 0.0, "end_time": 19.0, "title": "Проблема регулярности"},
                {"start_time": 19.0, "end_time": 70.0, "title": "Лень"}
            ])
            .as_array()
            .unwrap()
            .clone()
        );
        // Без конца — до конца отрезка; кусочек короче полсекунды — не глава, его время
        // достаётся следующей: глава с 0.2 с — это «<Untitled Chapter 1>» от yt-dlp
        let c = clip_chapters(ch, 561.8, 600.0);
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!((&c[0]["start_time"], &c[0]["end_time"]), (&json!(0.0), &json!(38.2)));
    }

    #[test]
    fn json_отрезка_главы_с_меткой_и_вырезанные_субтитры() {
        let (info, seg) = edzmoroqosa();
        let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:01.510\nкусок\n".to_owned();
        let out =
            section_info(&info, 300.0, 330.0, &seg, Some(SectionSubs { lang: "en", auto: true, vtt: vtt.clone() }));
        assert_eq!(
            out["chapters"],
            json!([
                {"start_time": 0.0, "end_time": 14.0, "title": "Embracing setbacks"},
                {"start_time": 14.0, "end_time": 16.801, "title": "Skillshare sponsorship"},
                {"start_time": 16.801, "end_time": 30.0, "title": SP, "category": "sponsor", "categories": ["sponsor"],
                 "name": "Sponsor", "category_names": ["Sponsor"]}
            ])
        );
        // Автосубтитры — одной записью с текстом вместо адреса; название языка — прежнее
        assert_eq!(out["automatic_captions"]["en"], json!([{"ext": "vtt", "data": vtt, "name": "English"}]));
        assert_eq!(out["subtitles"], json!({}));
        // Без адреса страницы: иначе сбой скачивания yt-dlp молча чинил бы извлечением заново
        assert!(out.get("webpage_url").is_none());
        assert_eq!(out["duration"], 429.0);
        assert_eq!(out["id"], "eDzmoroQosA");
        // Без меток и субтитров — только главы отрезка
        let plain = section_info(&info, 60.0, 130.0, &[], None);
        assert_eq!(plain["chapters"].as_array().unwrap().len(), 2);
        assert_eq!(plain["automatic_captions"], info["automatic_captions"]);
        // Обычные субтитры — в subtitles, которых в пробе нет вовсе
        let mut bare = info.clone();
        bare.as_object_mut().unwrap().remove("subtitles");
        let out = section_info(
            &bare,
            300.0,
            330.0,
            &[],
            Some(SectionSubs { lang: "zh-Hans", auto: false, vtt: "WEBVTT\n".into() }),
        );
        assert_eq!(out["subtitles"]["zh-Hans"], json!([{"ext": "vtt", "data": "WEBVTT\n"}]));
    }

    #[test]
    fn субтитры_отрезка_сдвинуты_и_обрезаны() {
        // Настоящие автосубтитры eDzmoroQosA у 5:00 и 5:30: реплики по 10 мс со строкой из
        // пробела, караоке внутри
        let vtt = "WEBVTT\nKind: captions\nLanguage: en\n\n\
            00:04:59.590 --> 00:04:59.600 align:start position:0%\n\
            rational level it's always valuable to\n \n\n\
            00:04:59.600 --> 00:05:01.110 align:start position:0%\n\
            rational level it's always valuable to\n\
            expect<00:04:59.919><c> your</c><00:05:00.080><c> expectations</c><00:05:00.880><c> to</c><00:05:00.960><c> be</c>\n\n\
            00:05:01.110 --> 00:05:01.120 align:start position:0%\n\
            expect your expectations to be\n \n\n\
            00:05:29.120 --> 00:05:31.189 align:start position:0%\n\
            as yourself what can you do on\n\
            skillshare<00:05:29.680><c> you</c><00:05:29.840><c> may</c><00:05:30.080><c> ask</c><00:05:30.479><c> well</c>\n\n\
            00:05:31.189 --> 00:05:31.199 align:start position:0%\n\
            skillshare you may ask well you can\n \n";
        let out = cut_vtt(vtt, 300.0, 330.0);
        assert_eq!(
            out,
            "WEBVTT\nKind: captions\nLanguage: en\n\n\
             00:00:00.000 --> 00:00:01.110 align:start position:0%\n\
             rational level it's always valuable to\n\
             expect<00:00:00.000><c> your</c><00:00:00.080><c> expectations</c><00:00:00.880><c> to</c><00:00:00.960><c> be</c>\n\n\
             00:00:01.110 --> 00:00:01.120 align:start position:0%\n\
             expect your expectations to be\n \n\n\
             00:00:29.120 --> 00:00:30.000 align:start position:0%\n\
             as yourself what can you do on\n\
             skillshare<00:00:29.680><c> you</c><00:00:29.840><c> may</c><00:00:30.000><c> ask</c><00:00:30.000><c> well</c>\n"
        );
        // BOM, CRLF, номер реплики и NOTE — как были
        let crlf = "\u{feff}WEBVTT\r\n\r\nNOTE не реплика\r\n\r\nid-7\r\n05:01.110 --> 05:01.120\r\nexpect your\r\n";
        assert_eq!(
            cut_vtt(crlf, 300.0, 330.0),
            "WEBVTT\n\nNOTE не реплика\n\nid-7\n00:00:01.110 --> 00:00:01.120\nexpect your\n"
        );
        // Без шапки — допишем; часы больше двух знаков читаются
        assert_eq!(
            cut_vtt("100:00:00.000 --> 100:00:02.000\nx\n", 360_001.0, 360_010.0),
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nx\n"
        );
        // Время до начала реплики держится в её пределах
        assert_eq!(shift_inline("a<00:00:01.000>b<i>c</i>", 5000, 0, 3000), "a<00:00:00.000>b<i>c</i>");
        assert_eq!(vtt_ms("1:00.000"), Some(60_000));
        assert_eq!(vtt_ms("00:61.000"), None);
        assert_eq!(vtt_ms("00:01.5"), None);
    }
}
