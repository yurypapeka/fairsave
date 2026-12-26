//! Аргументы yt-dlp для задания. Рабочая папка процесса — папка задания, поэтому пути относительные:
//! о папке сохранения yt-dlp не знает, а его expandvars(expanduser(…)) нечего подставлять.

use super::{Downloader, Job, SponsorMode, FETCHED, INFO, PARTS, SECTION};
use crate::extract::SUBTITLE_FORMATS;

/// Откуда yt-dlp берёт видео.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// [`INFO`] в папке задания: JSON пробы или отрезка.
    Info,
    /// Пробы нет или она протухла: ссылка извлекается заново.
    Url,
}

/// Чем ffmpeg открывает вход. Без списка плейлист HLS с чужого сервера мог бы отдать `file://` и
/// `concat:` — и файл с диска оказался бы в скачанном. `-rw_timeout` (мкс, как socket_timeout
/// yt-dlp) — от тишины без RST и FIN (смена Wi-Fi, VPN, сон): своего тайм-аута у ffmpeg нет.
/// yt-dlp ставит это перед каждым `-i`; второй `--downloader-args` с тем же ключом затёр бы первый.
const FFMPEG_INPUT: &str = "ffmpeg_i:-rw_timeout 20000000 \
    -protocol_whitelist http,https,httpproxy,tls,tcp,crypto,data,rtmp,rtmps,rtmpt,rtmpts,ffrtmphttp,ftp";

impl Downloader {
    pub(super) fn args(job: &Job, source: Source) -> Vec<String> {
        let mut a = Args::new(job);
        a.flag("--newline");
        // Без этого флага склейка без ffmpeg — код 0, пустой stderr и немое видео; с ним — явная
        // ошибка «ffmpeg is not installed. Aborting».
        a.flag("--abort-on-error");
        // По умолчанию yt-dlp пропускает фрагмент, не скачавшийся за 10 попыток, и выходит с кодом
        // 0: обрыв сети посреди HLS даёт «готово» с обрезанным файлом (--abort-on-error тут не
        // помогает). С флагом — код 1 и «Giving up after 10 retries» в stderr.
        a.flag("--abort-on-unavailable-fragments");
        a.pair("--progress-template", "DL:%(info.format_id)s|%(progress)j");
        a.pair("--progress-template", "postprocess:PP:%(progress)j");
        // `temp:` yt-dlp считает от `home:`
        a.pair("-P", format!("home:{FETCHED}"));
        a.pair("-P", format!("temp:../{PARTS}"));
        a.pair("-o", "media.%(ext)s");
        a.pair("--downloader-args", FFMPEG_INPUT);

        let mut remux = Vec::new();
        // При конвертации перепаковывать незачем: файл всё равно перекодируется в .mp4
        if job.editor_ready && job.video.is_some() && job.convert.is_none() {
            remux.push("webm>mkv");
        }
        // Тот же контейнер, но в файл с таким именем yt-dlp субтитров не встраивает
        if job.subtitles.is_some() {
            remux.push("m4v>mp4");
        }
        if !remux.is_empty() {
            a.pair("--remux-video", remux.join("/"));
        }

        if let Some((from, to)) = job.section {
            a.pair("--download-sections", format!("*{}-{}", fmt_secs(from), fmt_secs(to)));
            // -progress pipe:1: ffmpeg пишет out_time_us каждые 0.5 с в stdout — это и прогресс
            // обрезки; -nostats убирает ≈228 Б/с статистики из stderr.
            // -copypriorss:a 0 — только webm/mkv: без него в отрезок попадает ≈9 с звука без
            // картинки (реплики Opus каждые 10 с).
            let copypriorss = if job.copypriorss { "-copypriorss:a 0 " } else { "" };
            a.pair("--downloader-args", format!("ffmpeg_o:{copypriorss}-progress pipe:1 -nostats"));
        }

        if let Some(subs) = &job.subtitles {
            // Только встроенные: --embed-subs сам пишет и потом удаляет файл.
            a.flag("--embed-subs");
            if subs.auto {
                a.flag("--write-auto-subs");
            }
            a.subtitle_format(&subs.lang);
        }

        // Отрезку метки ставим сами — главами в его JSON (section.rs)
        match job.sponsorblock.filter(|_| job.section.is_none()) {
            Some(SponsorMode::Mark) => a.pair("--sponsorblock-mark", "sponsor"),
            Some(SponsorMode::Remove) => a.pair("--sponsorblock-remove", "sponsor"),
            None => {}
        }

        // Главы ролика (и метки SponsorBlock) пишет шаг Metadata. FFmpeg 9 берёт шкалу времени
        // фильма как НОК шкал потоков (h264 12 800 + aac 44 100 = 11 289 600 тиков в секунду), и
        // глава длиннее INT_MAX / 11 289 600 ≈ 190 с не помещается («Application provided
        // duration … is invalid»). Шкала 1000, как у FFmpeg 8, это лечит; mkv/webm опцию молча
        // пропускают; без глав шаг Metadata пропускается сам.
        a.flag("--embed-chapters");
        a.pair("--postprocessor-args", "Metadata+ffmpeg_o:-movie_timescale 1000");

        a.source(job, source);
        a.0
    }

    /// Аргументы подготовки отрезка: yt-dlp без скачивания видео — только субтитры (их качает
    /// лишь он: подписи, заголовки, PO-токены) и, без свежего JSON пробы, сам JSON.
    pub(super) fn section_args(job: &Job, source: Source) -> Vec<String> {
        let mut a = Args::new(job);
        a.flag("--newline");
        a.flag("--skip-download");
        a.pair("-P", format!("home:{SECTION}"));
        a.pair("-o", "section.%(ext)s");
        if source == Source::Url {
            a.flag("--write-info-json");
        }
        if let Some(subs) = &job.subtitles {
            // Те же дорожки, что взял бы основной запуск с --embed-subs: без автосубтитров
            // он смотрит только обычные, с ними — только автоматические (yt-dlp __init__).
            a.flag(if subs.auto { "--write-auto-subs" } else { "--write-subs" });
            a.subtitle_format(&subs.lang);
        }
        a.source(job, source);
        a.0
    }
}

struct Args(Vec<String>);

impl Args {
    /// Формат — и у подготовки отрезка: устаревший JSON падает уже там.
    fn new(job: &Job) -> Self {
        Self(vec!["-f".into(), crate::formats::Ladder::selector(job.video.as_deref(), job.audio.as_deref())])
    }

    fn flag(&mut self, flag: &str) {
        self.0.push(flag.into());
    }

    fn pair(&mut self, flag: &str, value: impl Into<String>) {
        self.0.extend([flag.into(), value.into()]);
    }

    /// Любые субтитры — в WebVTT: его держат все контейнеры (webm — только его), и отрезку режем его же.
    fn subtitle_format(&mut self, lang: &str) {
        self.pair("--sub-langs", regex_escape(lang));
        self.pair("--sub-format", SUBTITLE_FORMATS.join("/"));
        self.pair("--convert-subs", "vtt");
    }

    fn source(&mut self, job: &Job, source: Source) {
        match source {
            Source::Info => self.pair("--load-info-json", INFO),
            Source::Url => {
                // `watch?v=…&list=…` — это видео, а не плейлист: проба так же.
                self.flag("--no-playlist");
                self.pair("--", job.url.clone());
            }
        }
    }
}

/// Секунды для --download-sections: не больше трёх знаков, без хвостовых нулей
/// (`*0.30000000000000004-1` не годится).
fn fmt_secs(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// `--sub-langs` — регулярное выражение (re.match(lang + '$')): «zh-Hans» и подобные экранируем, как
/// `re.escape` в Python.
fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for c in s.chars() {
        if c.is_ascii() && !c.is_ascii_alphanumeric() && c != '_' {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{job, Convert, SubtitleChoice};

    /// Флаги yt-dlp для заданий разного вида: (случай, настройка задания, пары «флаг → значение»,
    /// флаги, которые должны быть, флаги, которых быть не должно).
    #[test]
    fn флаги_ytdlp() {
        type Case = (
            &'static str,
            fn(&mut Job),
            &'static [(&'static str, &'static str)],
            &'static [&'static str],
            &'static [&'static str],
        );
        let cases: &[Case] = &[
            (
                "любое задание: свои папки, главы, без чужих протоколов",
                |_| {},
                &[
                    ("-f", r#"b*[format_id="244"]+b*[format_id="249"]"#),
                    ("-P", "home:fetched"),
                    ("-P", "temp:../parts"),
                    ("-o", "media.%(ext)s"),
                    ("--downloader-args", FFMPEG_INPUT),
                    // FFmpeg 9.0.2 без шкалы: «Application provided duration: 2956272077 … is invalid»
                    ("--postprocessor-args", "Metadata+ffmpeg_o:-movie_timescale 1000"),
                ],
                // без --abort-on-unavailable-fragments пропавшие фрагменты HLS дают обрезанный файл с кодом 0
                &["--abort-on-error", "--abort-on-unavailable-fragments", "--embed-chapters"],
                &["--remux-video", "--download-sections", "--embed-subs", "--sponsorblock-mark"],
            ),
            (
                "отрезок с перепаковкой",
                |j| {
                    j.section = Some((60.0, 75.0));
                    j.copypriorss = true;
                    j.editor_ready = true;
                },
                &[
                    ("--download-sections", "*60-75"),
                    ("--downloader-args", FFMPEG_INPUT),
                    ("--downloader-args", "ffmpeg_o:-copypriorss:a 0 -progress pipe:1 -nostats"),
                    ("--remux-video", "webm>mkv"),
                ],
                &["--embed-chapters"],
                &[],
            ),
            (
                // Без видео перепаковки нет: иначе webm-звук (251) стал бы mkv
                "только звук: без перепаковки",
                |j| {
                    j.video = None;
                    j.editor_ready = true;
                },
                &[("-f", r#"b*[format_id="249"]"#)],
                &[],
                &["--remux-video"],
            ),
            (
                "конвертация: без перепаковки",
                |j| {
                    j.editor_ready = true;
                    j.convert = Some(Convert::Hevc);
                },
                &[],
                &[],
                &["--remux-video"],
            ),
            (
                "субтитры и метки вставок целому ролику",
                |j| {
                    j.subtitles = Some(SubtitleChoice { lang: "zh-Hans".into(), auto: false });
                    j.sponsorblock = Some(SponsorMode::Mark);
                },
                &[
                    ("--sub-langs", r"zh\-Hans"),
                    ("--sub-format", "vtt/srt/ass/ssa/ttml/dfxp/tt/lrc/scc"),
                    ("--convert-subs", "vtt"),
                    ("--remux-video", "m4v>mp4"),
                    ("--sponsorblock-mark", "sponsor"),
                ],
                &["--embed-subs"],
                // только встроенные, без отдельного файла
                &["--write-auto-subs", "--write-subs", "--sponsorblock-remove"],
            ),
            (
                "вырезание вставок",
                |j| j.sponsorblock = Some(SponsorMode::Remove),
                &[("--sponsorblock-remove", "sponsor")],
                &["--embed-chapters"],
                &["--sponsorblock-mark"],
            ),
            (
                // Флаги SponsorBlock yt-dlp положили бы метку со временем целого ролика; субтитры встраивает
                // он же из `data` в JSON (section.rs)
                "отрезок: метки и субтитры из JSON, не флагами",
                |j| {
                    j.section = Some((300.0, 330.0));
                    j.editor_ready = true;
                    j.sponsorblock = Some(SponsorMode::Mark);
                    j.subtitles = Some(SubtitleChoice { lang: "en".into(), auto: true });
                },
                &[("--remux-video", "webm>mkv/m4v>mp4")],
                &["--embed-subs", "--write-auto-subs"],
                &["--sponsorblock-mark", "--sponsorblock-remove"],
            ),
        ];
        for (label, setup, pairs, has, absent) in cases {
            let mut j = job(Some("244"), Some("249"));
            setup(&mut j);
            let a = Downloader::args(&j, Source::Info);
            for (flag, value) in *pairs {
                let ok = a.windows(2).any(|w| w[0] == *flag && w[1] == *value);
                assert!(ok, "{label}: нет «{flag} {value}» в {a:?}");
            }
            for t in *has {
                assert!(a.iter().any(|x| x == t), "{label}: нет {t} в {a:?}");
            }
            for t in *absent {
                assert!(!a.iter().any(|x| x == t), "{label}: лишний {t} в {a:?}");
            }
            assert!(!a.iter().any(|x| x.contains("/OUT") || x.contains("/CACHE")), "{label}: чужой путь в {a:?}");
            // Повтор ключа затирает прежнее значение
            let count = |key: &str| a.iter().filter(|x| x.starts_with(key)).count();
            assert_eq!((count("ffmpeg_i:"), count("ffmpeg_o:") <= 1), (1, true), "{label}: {a:?}");
        }
    }

    #[test]
    fn источник_json_или_ссылка() {
        let j = job(Some("244"), Some("249"));
        for args in [Downloader::args, Downloader::section_args] {
            let a = args(&j, Source::Info);
            assert_eq!(a[a.len() - 2..], ["--load-info-json", "info.json"]);
            let a = args(&j, Source::Url);
            assert_eq!(a[a.len() - 3..], ["--no-playlist", "--", &j.url]);
        }
    }

    #[test]
    fn подготовка_отрезка_качает_только_субтитры_и_json() {
        let mut j = job(Some("160"), Some("140"));
        j.section = Some((300.0, 330.0));
        j.subtitles = Some(SubtitleChoice { lang: "zh-Hans".into(), auto: false });
        let has = |a: &[String], f: &str| a.iter().any(|x| x == f);
        let after = |a: &[String], f: &str| a[a.iter().position(|x| x == f).unwrap() + 1].clone();

        let a = Downloader::section_args(&j, Source::Url);
        assert!(has(&a, "--skip-download") && has(&a, "--write-info-json"));
        assert_eq!(after(&a, "-f"), r#"b*[format_id="160"]+b*[format_id="140"]"#);
        assert_eq!(after(&a, "-P"), "home:section");
        assert_eq!(after(&a, "-o"), "section.%(ext)s");
        // Как взял бы --embed-subs: только обычные
        assert!(has(&a, "--write-subs") && !has(&a, "--write-auto-subs"));
        assert_eq!(after(&a, "--sub-langs"), r"zh\-Hans");
        assert_eq!(after(&a, "--sub-format"), "vtt/srt/ass/ssa/ttml/dfxp/tt/lrc/scc");
        assert_eq!(after(&a, "--convert-subs"), "vtt");

        j.subtitles = Some(SubtitleChoice { lang: "en".into(), auto: true });
        let a = Downloader::section_args(&j, Source::Info);
        assert!(!has(&a, "--write-info-json"));
        assert!(has(&a, "--write-auto-subs") && !has(&a, "--write-subs"));
    }

    #[test]
    fn секунды_для_диапазона_и_экранирование_языка() {
        // `*0.30000000000000004-1` не должно получаться
        for (v, want) in [(60.0, "60"), (59.5, "59.5"), (75.25, "75.25"), (0.1 + 0.2, "0.3"), (0.0, "0")] {
            assert_eq!(fmt_secs(v), want, "секунды {v}");
        }
        for (v, want) in [("en", "en"), ("en-orig", r"en\-orig"), ("a.b", r"a\.b"), ("русский", "русский")]
        {
            assert_eq!(regex_escape(v), want, "язык {v}");
        }
    }
}
