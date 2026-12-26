//! Проверка готового файла: MPEG-TS под видом .mp4, длина отрезка.

use std::path::Path;
use std::time::Duration;

/// MPEG-TS под расширением контейнера MP4: пакеты по 188 байт, каждый с 0x47.
/// У настоящего MP4 на этом месте размер первого бокса и «ftyp».
pub(super) fn is_mpegts_in_mp4(path: &Path) -> bool {
    use std::io::Read;
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "mp4" | "m4a" | "m4v" | "mov") {
        return false;
    }
    let mut head = [0u8; 189];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head[0] == 0x47 && head[188] == 0x47
}

/// Длительности готовой обрезки: контейнера и каждой дорожки картинки и звука.
///
/// Контейнер берёт самую длинную дорожку, и оборванное видео рядом с целым звуком его не меняет
/// (так качаются оба входа YouTube), поэтому нужна каждая дорожка: у mp4 — duration, у mkv и
/// webm — тег DURATION («00:00:17.000000000»).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct ClipLength {
    pub(super) format: Option<f64>,
    /// По одной на дорожку картинки или звука; None — длительность неизвестна.
    pub(super) streams: Vec<Option<f64>>,
}

/// Длительности файла по ffprobe. Для проверки, что обрезка не пустая и не оборвана.
pub(super) fn clip_length(ffprobe: &Path, file: &Path) -> Option<ClipLength> {
    let json = crate::convert::ffprobe_json(
        ffprobe,
        file,
        "format=duration:stream=codec_type,duration:stream_tags=DURATION",
        Duration::from_secs(15),
    )?;
    parse_clip_length(&json)
}

fn parse_clip_length(json: &str) -> Option<ClipLength> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let number = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse::<f64>().ok());
    let streams = v["streams"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter(|s| matches!(s["codec_type"].as_str(), Some("video" | "audio")))
                .map(|s| number(&s["duration"]).or_else(|| s["tags"]["DURATION"].as_str().and_then(parse_clock)))
                .collect()
        })
        .unwrap_or_default();
    Some(ClipLength { format: number(&v["format"]["duration"]), streams })
}

/// «00:00:17.000000000» → 17.0
fn parse_clock(s: &str) -> Option<f64> {
    let mut total = 0.0;
    for part in s.trim().split(':') {
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

/// Обрезка оборвалась, хотя ffmpeg вышел с кодом 0: что сказать в «Подробностях».
///
/// При обрезке качает ffmpeg (FFmpegFD), и обрыв соединения он считает концом входа: «Error
/// during demuxing: Input/output error», файл дописан, код 0, yt-dlp переносит его в папку.
/// Решает эта строка; длительности только оправдывают её: каждая дорожка целая — ошибка пришла
/// после нужного куска. Короткая дорожка без строки — не повод: у иных видео звук и правда
/// кончается раньше картинки.
pub(super) fn cut_short(requested: f64, length: Option<&ClipLength>, stderr: &str) -> Option<String> {
    let broke = stderr.lines().map(str::trim).find(|l| l.to_lowercase().contains("error during demuxing"))?;
    // Обрезка без перекодирования идёт по ключевым кадрам: ±1–2 с — норма
    let tolerance = (requested * 0.05).max(2.0);
    let complete = length.is_some_and(|l| {
        !l.streams.is_empty() && l.streams.iter().all(|d| d.is_some_and(|d| d >= requested - tolerance))
    });
    if complete {
        return None;
    }
    let shortest = length.and_then(|l| l.streams.iter().flatten().copied().reduce(f64::min).or(l.format));
    Some(match shortest {
        Some(got) => format!("{broke} (the clip came out {got:.2} s of {requested:.2} s)"),
        None => format!("{broke} (the clip may be incomplete)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Обрезка *10-40 против сервера, который рвёт передачу на середине (RST или FIN): ffmpeg
    /// считает ошибку чтения концом входа, выходит с кодом 0, yt-dlp печатает after_move.
    const DEMUX_RST_MP4: &str =
        "[in#0/mov,mp4,m4a,3gp,3g2,mj2 @ 0x7a9b020000] Error during demuxing: Input/output error";
    const DEMUX_FIN_WEBM: &str = "[in#0/matroska,webm @ 0x7b6f028000] Error during demuxing: Input/output error";
    /// ffprobe -print_format json тех же файлов (format=duration:stream=codec_type,duration:stream_tags=DURATION)
    const PROBE_RST_MP4: &str = r#"{ "programs": [ ], "stream_groups": [ ], "streams": [ { "codec_type": "video", "duration": "12.880000", "tags": { } }, { "codec_type": "audio", "duration": "12.778776", "tags": { } } ], "format": { "duration": "12.880000" }}"#;
    const PROBE_CLEAN_MP4: &str = r#"{ "programs": [ ], "stream_groups": [ ], "streams": [ { "codec_type": "video", "duration": "30.080000", "tags": { } }, { "codec_type": "audio", "duration": "30.007982", "tags": { } } ], "format": { "duration": "30.080000" }}"#;
    const PROBE_TWO_INPUTS_MP4: &str = r#"{ "programs": [ ], "stream_groups": [ ], "streams": [ { "codec_type": "video", "duration": "16.040000", "tags": { } }, { "codec_type": "audio", "duration": "30.007982", "tags": { } } ], "format": { "duration": "30.007982" }}"#;
    const PROBE_TWO_INPUTS_WEBM: &str = r#"{ "programs": [ ], "stream_groups": [ ], "streams": [ { "codec_type": "video", "tags": { "DURATION": "00:00:17.000000000" } }, { "codec_type": "audio", "tags": { "DURATION": "00:00:30.021000000" } } ], "format": { "duration": "30.021000" }}"#;
    const PROBE_CLEAN_WEBM: &str = r#"{ "programs": [ ], "stream_groups": [ ], "streams": [ { "codec_type": "video", "tags": { "DURATION": "00:00:30.000000000" } }, { "codec_type": "audio", "tags": { "DURATION": "00:00:30.021000000" } } ], "format": { "duration": "30.021000" }}"#;

    #[test]
    fn длительности_обрезки_по_каждой_дорожке() {
        // Контейнер берёт самую длинную дорожку: оборванное видео рядом с целым звуком
        // его не меняет (два входа, как у YouTube) — нужна каждая дорожка. У mp4 она в
        // duration, у mkv и webm — в теге DURATION.
        let mp4 = parse_clip_length(PROBE_TWO_INPUTS_MP4).unwrap();
        assert_eq!(mp4.format, Some(30.007982));
        assert_eq!(mp4.streams, [Some(16.04), Some(30.007982)]);
        let webm = parse_clip_length(PROBE_TWO_INPUTS_WEBM).unwrap();
        assert_eq!(webm.format, Some(30.021));
        assert_eq!(webm.streams, [Some(17.0), Some(30.021)]);
        assert_eq!(parse_clock("00:00:17.000000000"), Some(17.0));
        assert_eq!(parse_clock("01:02:03.5"), Some(3723.5));
        assert!(parse_clip_length("not json").is_none());
    }

    /// (случай, ответ ffprobe, stderr ffmpeg, оборвано). Пустая строка ffmpeg — ошибки чтения нет.
    #[test]
    fn обрыв_сети_при_обрезке_не_готово() {
        let cases: &[(&str, Option<&str>, &str, bool)] = &[
            ("одиночный вход, RST: 12.88 с из 30", Some(PROBE_RST_MP4), DEMUX_RST_MP4, true),
            (
                "два входа, mp4: видео оборвалось на 16.04 с, звук и контейнер целые",
                Some(PROBE_TWO_INPUTS_MP4),
                DEMUX_RST_MP4,
                true,
            ),
            ("два входа, webm: видео 17.0 с", Some(PROBE_TWO_INPUTS_WEBM), DEMUX_FIN_WEBM, true),
            ("ffprobe нет — решает строка ffmpeg", None, DEMUX_FIN_WEBM, true),
            ("чистый mp4: 30.08 с при 30", Some(PROBE_CLEAN_MP4), "", false),
            ("чистый webm: 30.02 с при 30", Some(PROBE_CLEAN_WEBM), "", false),
            (
                "строка есть, но каждая дорожка целая (ошибка после нужного куска)",
                Some(PROBE_CLEAN_WEBM),
                DEMUX_FIN_WEBM,
                false,
            ),
            // у иных видео звук кончается раньше картинки
            ("короткая дорожка без строки ffmpeg — не повод", Some(PROBE_TWO_INPUTS_MP4), "", false),
        ];
        for (label, probe, stderr, cut) in cases {
            let len = probe.map(|p| parse_clip_length(p).unwrap());
            let got = cut_short(30.0, len.as_ref(), stderr);
            assert_eq!(got.is_some(), *cut, "{label}: {got:?}");
        }
        let detail = cut_short(30.0, Some(&parse_clip_length(PROBE_RST_MP4).unwrap()), DEMUX_RST_MP4).unwrap();
        assert!(detail.contains("Error during demuxing") && detail.contains("12.78"), "{detail}");
    }

    #[test]
    fn mpeg_ts_под_mp4_узнаётся_по_байтам() {
        // Первые 376 байт настоящих файлов yt-dlp с локального HLS: без ffmpeg — «clip [x].mp4»,
        // который ffprobe читает как mpegts; с ffmpeg — настоящий MP4 («ftyp»).
        let ts = include_bytes!("../../tests/fixtures/hls-native-no-ffmpeg-head.bin");
        let mp4 = include_bytes!("../../tests/fixtures/hls-native-fixup-m3u8-head.bin");
        let dir = crate::testutil::scratch("ts");
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let cases: &[(&str, &[u8], bool)] = &[
            ("TS под .mp4", ts, true),
            ("настоящий MP4", mp4, false),
            ("поток TS под своим расширением — не подмена контейнера", ts, false),
            ("обрубок короче двух пакетов — не судим", &ts[..100], false),
        ];
        let names = ["clip [x].mp4", "fixed [x].mp4", "clip [x].ts", "short [x].mp4"];
        for ((label, bytes, want), name) in cases.iter().zip(names) {
            assert_eq!(is_mpegts_in_mp4(&write(name, bytes)), *want, "{label}");
        }
    }
}
