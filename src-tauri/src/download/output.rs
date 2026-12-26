//! Разбор вывода yt-dlp по ходу задания: фазы и прогресс. Решений о файлах по нему не принимаем —
//! строки может подделать заголовок или имя с сайта.

use super::{Job, Progress, SponsorMode, Track};
use crate::convert::FfmpegClock;

/// `format_id` в строке `DL:` о субтитрах: формата у них нет.
const NO_FORMAT: &str = "NA";

pub(super) struct State {
    video: Option<String>,
    audio: Option<String>,
    section_len: Option<f64>,
    removing: bool,
    /// Самая поздняя фаза, отданная наружу.
    rank: u8,
    track: Option<Track>,
    pending: Option<Progress>,
    last: Option<Progress>,
    /// Субтитры записаны: `--sub-langs` с отсутствующим языком молча ничего не пишет.
    pub(super) subtitles_written: bool,
    /// Ход ffmpeg при обрезке.
    ffmpeg: FfmpegClock,
}

impl State {
    pub(super) fn new(job: &Job) -> Self {
        Self {
            video: job.video.clone(),
            audio: job.audio.clone(),
            section_len: job.section.map(|(a, b)| b - a),
            removing: job.sponsorblock == Some(SponsorMode::Remove),
            rank: 0,
            track: None,
            pending: None,
            last: None,
            subtitles_written: false,
            ffmpeg: FfmpegClock::new(0.0),
        }
    }

    fn track_of(&self, format_id: &str) -> Track {
        if self.video.as_deref() == Some(format_id) {
            Track::Video
        } else if self.audio.as_deref() == Some(format_id) {
            Track::Audio
        } else {
            Track::Single
        }
    }

    pub(super) fn consume(&mut self, line: &str) {
        if let Some(rest) = line.strip_prefix("DL:") {
            self.consume_progress(rest);
        } else if let Some(json) = line.strip_prefix("PP:") {
            self.consume_postprocess(json);
        } else if line.starts_with("[info] Writing video subtitles to: ") {
            self.subtitles_written = true;
        } else if let Some(rest) = line.strip_prefix("[VideoRemuxer] Remuxing video from ") {
            // «Remuxing video from webm to mkv; Destination: <путь>»
            let formats = rest.split("; Destination: ").next().unwrap_or(rest);
            let (from, to) = formats.split_once(" to ").unwrap_or((formats, ""));
            self.phase(Progress::Remuxing { from: from.trim().to_owned(), to: to.trim().to_owned() });
        } else if let Some((key, value)) = line.split_once('=') {
            self.consume_ffmpeg(key.trim(), value.trim());
        }
    }

    /// `DL:<format_id>|<json>`.
    fn consume_progress(&mut self, rest: &str) {
        // В id формата тоже бывает «|»
        let Some(at) = rest.find("|{") else {
            return;
        };
        let (format_id, json) = (&rest[..at], &rest[at + 1..]);
        if format_id == NO_FORMAT {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        let status = v.get("status").and_then(|s| s.as_str()).unwrap_or("");
        let num = |k: &str| v.get(k).and_then(|x| x.as_f64());
        // Пропущенный файл («already downloaded») тоже шлёт DL со status finished, но без
        // downloaded_bytes.
        let Some(done) = num("downloaded_bytes").map(|x| x as u64) else {
            return;
        };
        let finished = status == "finished";
        let (total, fraction) = if let Some(t) = num("total_bytes").filter(|t| *t > 0.0) {
            (Some(t as u64), Some(done as f64 / t))
        } else if let (Some(i), Some(n)) = (num("fragment_index"), num("fragment_count").filter(|n| *n > 0.0)) {
            // HLS: total_bytes не бывает, total_bytes_estimate плавает от 1024 до 15 МБ — первое
            // событие выглядело бы как «100 %». Фрагменты честнее.
            (None, Some(i / n))
        } else if let Some(e) = num("total_bytes_estimate").filter(|e| *e > 0.0) {
            (None, Some((done as f64 / e).min(0.99)))
        } else {
            (None, None)
        };
        let (total, fraction) =
            if finished { (total.or(Some(done)), Some(1.0)) } else { (total, fraction.map(|f| f.clamp(0.0, 1.0))) };
        let p = Progress::Downloading {
            track: self.track_of(format_id),
            done,
            total,
            speed: num("speed"),
            eta: num("eta").map(|x| x as u64),
            fraction,
        };
        self.downloading(p);
    }

    /// Ключи `-progress` ffmpeg при обрезке. out_time_us отрицателен на предкрутке.
    fn consume_ffmpeg(&mut self, key: &str, value: &str) {
        let Some(len) = self.section_len.filter(|l| *l > 0.0) else {
            return;
        };
        let Some(t) = self.ffmpeg.feed(key, value, Some(len)) else {
            return;
        };
        let done = t.bytes.unwrap_or(0);
        let speed = (t.elapsed > 0.5 && done > 0).then(|| done as f64 / t.elapsed);
        let track = match (self.video.is_some(), self.audio.is_some()) {
            (true, false) => Track::Video,
            (false, true) => Track::Audio,
            _ => Track::Single,
        };
        self.downloading(Progress::Downloading { track, done, total: None, speed, eta: t.eta, fraction: t.fraction });
    }

    fn consume_postprocess(&mut self, json: &str) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        if v.get("status").and_then(|x| x.as_str()) != Some("started") {
            return;
        }
        // MoveFiles и Metadata не показываем: внутренняя кухня.
        // SponsorBlock (запрос сегментов) идёт ДО загрузки — это часть «читаю ссылку».
        // VideoRemuxer — по строке «Remuxing video from…»: при mp4 он ничего не делает.
        match v.get("postprocessor").and_then(|x| x.as_str()).unwrap_or("") {
            "Merger" => self.phase(Progress::Merging),
            "EmbedSubtitle" => self.phase(Progress::EmbeddingSubtitles),
            "ModifyChapters" => self.phase(Progress::SponsorSegments { removing: self.removing }),
            _ => {}
        }
    }

    fn downloading(&mut self, p: Progress) {
        if self.rank > 1 {
            // Уже склеиваем — «скачиваю 100 %» не показываем.
            return;
        }
        let Progress::Downloading { track, .. } = &p else {
            return;
        };
        if self.rank < 1 || self.track != Some(*track) {
            self.rank = 1;
            self.track = Some(*track);
            self.pending = Some(p);
            self.last = None;
        } else {
            self.last = Some(p);
        }
    }

    fn phase(&mut self, p: Progress) {
        let r = p.rank();
        if r > self.rank {
            self.rank = r;
            self.pending = Some(p);
            // Иначе троттлинг выпустил бы старое «скачиваю» после новой фазы.
            self.last = None;
        }
    }

    /// Смена фазы отдаётся наружу всегда, минуя троттлинг.
    pub(super) fn take_phase_change(&mut self) -> Option<Progress> {
        self.pending.take()
    }

    pub(super) fn take_progress(&mut self) -> Option<Progress> {
        self.last.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{job, SubtitleChoice};

    fn feed(s: &mut State, log: &str) -> Vec<Progress> {
        let mut out = Vec::new();
        for l in log.lines() {
            s.consume(l);
            if let Some(p) = s.take_phase_change() {
                out.push(p);
            } else if let Some(p) = s.take_progress() {
                out.push(p);
            }
        }
        out
    }

    /// Настоящий лог скачивания `-f 278+249` с `--progress-template "DL:%(info.format_id)s|…"`;
    /// `<OUT>` — абсолютная папка -P.
    const MERGE_LOG: &str = r#"[info] aqz-KE-bpKQ: Downloading 1 format(s): 278+249
[download] Destination: /TMP/Big Buck Bunny [aqz-KE-bpKQ].f278.webm
DL:278|{"status": "downloading", "downloaded_bytes": 1024, "total_bytes": 5289812, "eta": 40, "speed": 817155.1}
DL:278|{"status": "downloading", "downloaded_bytes": 5289812, "total_bytes": 5289812, "eta": 0, "speed": 35091850.7}
DL:278|{"status": "finished", "downloaded_bytes": 5289812, "total_bytes": 5289812, "elapsed": 0.2}
[download] Destination: /TMP/Big Buck Bunny [aqz-KE-bpKQ].f249.webm
DL:249|{"status": "downloading", "downloaded_bytes": 3900000, "total_bytes": 3931453, "eta": 0, "speed": 20031875.6}
PP:{"status": "started", "postprocessor": "Merger", "_default_template": "Merger started"}
[Merger] Merging formats into "/TMP/Big Buck Bunny [aqz-KE-bpKQ].webm"
PP:{"status": "finished", "postprocessor": "Merger", "_default_template": "Merger finished"}
Deleting original file /TMP/Big Buck Bunny [aqz-KE-bpKQ].f249.webm (pass -k to keep)
PP:{"status": "started", "postprocessor": "MoveFiles", "_default_template": "MoveFiles started"}
[MoveFiles] Moving file "/TMP/Big Buck Bunny [aqz-KE-bpKQ].webm" to "/OUT/Big Buck Bunny [aqz-KE-bpKQ].webm"
PP:{"status": "finished", "postprocessor": "MoveFiles", "_default_template": "MoveFiles finished"}"#;

    fn tracks(ps: &[Progress]) -> Vec<Track> {
        ps.iter()
            .filter_map(|p| match p {
                Progress::Downloading { track, .. } => Some(*track),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn лог_склейки_даёт_дорожки_и_не_откатывает_фазу() {
        let j = job(Some("278"), Some("249"));
        let mut s = State::new(&j);
        let ps = feed(&mut s, MERGE_LOG);
        let t = tracks(&ps);
        assert_eq!(t.first(), Some(&Track::Video));
        assert_eq!(t.last(), Some(&Track::Audio));
        // После merging не возвращается «downloading audio 3931453/3931453»
        let merge = ps.iter().position(|p| *p == Progress::Merging).expect("склейка замечена");
        assert!(ps[merge..].iter().all(|p| !matches!(p, Progress::Downloading { .. })), "{ps:?}");
        assert!(!ps.iter().any(|p| format!("{p:?}").contains("MoveFiles")), "внутренняя кухня наружу не идёт");
    }

    /// Строка `DL:` → (событие смены фазы, событие хода). Строки настоящие, `<OUT>` — папка вывода.
    #[test]
    fn строка_dl_даёт_событие() {
        let fraction = 1024.0 / 33138062.0;
        type Case = (&'static str, (&'static str, &'static str), &'static str, Option<Progress>);
        let cases: &[Case] = &[
            (
                "доля из байтов",
                ("278", "249"),
                r#"DL:278|{"status": "downloading", "downloaded_bytes": 1024, "total_bytes": 33138062, "eta": 40, "speed": 817155.1}"#,
                Some(Progress::Downloading {
                    done: 1024,
                    total: Some(33138062),
                    speed: Some(817155.1),
                    eta: Some(40),
                    fraction: Some(fraction),
                    track: Track::Video,
                }),
            ),
            (
                // У HLS total_bytes нет никогда; первое событие не должно быть «1024 из 1024 = 100 %»
                "HLS: доля из фрагментов, а не из плавающей оценки",
                ("229", "233"),
                r#"DL:229|{"status": "downloading", "downloaded_bytes": 1024, "total_bytes_estimate": 1024, "fragment_index": 0, "fragment_count": 123, "eta": null, "speed": null}"#,
                Some(Progress::Downloading {
                    done: 1024,
                    total: None,
                    speed: None,
                    eta: None,
                    fraction: Some(0.0),
                    track: Track::Video,
                }),
            ),
            (
                // DL для «already downloaded»: status finished без downloaded_bytes
                "пропущенный файл не даёт ноль байт",
                ("278", "249"),
                r#"DL:278|{"filename": "<OUT>/Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ].webm", "status": "finished", "total_bytes": 5289812, "speed": null, "_speed_str": "Unknown B/s", "_total_bytes_str": "   5.04MiB", "_elapsed_str": " Unknown", "_percent": 100.0, "_percent_str": "100.0%", "_default_template": "100% of    5.04MiB"}"#,
                None,
            ),
            (
                "«|» в id формата",
                ("a|b", "249"),
                r#"DL:a|b|{"status": "downloading", "downloaded_bytes": 1, "total_bytes": 2}"#,
                Some(Progress::Downloading {
                    done: 1,
                    total: Some(2),
                    speed: None,
                    eta: None,
                    fraction: Some(0.5),
                    track: Track::Video,
                }),
            ),
            ("битый json", ("278", "249"), "DL:278|{это не json", None),
            ("нет разделителя", ("278", "249"), "DL:без-разделителя", None),
            ("постпроцессор с битым json", ("278", "249"), "PP:}{", None),
        ];
        for (label, (v, a), line, want) in cases {
            let j = job(Some(v), Some(a));
            let mut s = State::new(&j);
            s.consume(line);
            let got = s.take_phase_change().or_else(|| s.take_progress());
            assert_eq!(&got, want, "{label}");
        }
    }

    /// Настоящий порядок строк обрезки с субтитрами (160+140, *30-45): первый Destination — `.vtt`,
    /// второй — единственный медиафайл, Merger нет.
    const TRIM_SUBS_LOG: &str = r#"[info] iG9CE55wbtY: Downloading subtitles: en
[info] iG9CE55wbtY: Downloading 1 format(s): 160+140
[info] iG9CE55wbtY: Downloading 1 time ranges: 30.0-45.0
[info] Writing video subtitles to: /OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].en.vtt
[download] Destination: /OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].en.vtt
DL:NA|{"status": "downloading", "downloaded_bytes": 1024, "total_bytes": null, "tmpfilename": "/OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].en.vtt.part", "filename": "/OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].en.vtt", "eta": null, "speed": null, "elapsed": 0.08142733573913574, "ctx_id": null, "_eta_str": "Unknown", "_speed_str": " Unknown B/s", "_percent": false, "_percent_str": "  0.0%", "_total_bytes_str": "       N/A", "_total_bytes_estimate_str": "       N/A", "_downloaded_bytes_str": "   1.00KiB", "_elapsed_str": "00:00:00", "_default_template": "   1.00KiB at  Unknown B/s (00:00:00)"}
[download] Destination: /OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].mp4
PP:{"status": "started", "postprocessor": "EmbedSubtitle", "_default_template": "EmbedSubtitle started"}
[EmbedSubtitle] Embedding subtitles in "/OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].mp4"
Deleting original file /OUT/Do schools kill creativity？ ｜ Sir Ken Robinson ｜ TED [iG9CE55wbtY].en.vtt (pass -k to keep)"#;

    #[test]
    fn субтитры_не_становятся_видео() {
        let mut j = job(Some("160"), Some("140"));
        j.section = Some((30.0, 45.0));
        j.subtitles = Some(SubtitleChoice { lang: "en".into(), auto: true });
        let mut s = State::new(&j);
        let ps = feed(&mut s, TRIM_SUBS_LOG);
        assert!(
            !ps.iter().any(|p| matches!(p, Progress::Downloading { .. })),
            "DL субтитров — не прогресс видео: {ps:?}"
        );
        assert!(ps.contains(&Progress::EmbeddingSubtitles));
        assert!(s.subtitles_written);
    }

    #[test]
    fn нет_строки_о_записи_субтитров_значит_их_не_было() {
        let mut j = job(Some("278"), Some("249"));
        j.subtitles = Some(SubtitleChoice { lang: "xx".into(), auto: false });
        let mut s = State::new(&j);
        feed(&mut s, MERGE_LOG);
        assert!(!s.subtitles_written);
    }

    #[test]
    fn прогресс_обрезки_из_времени_ffmpeg() {
        // Настоящие ключи -progress pipe:1: out_time_us отрицателен на предкрутке
        let mut j = job(Some("244"), Some("249"));
        j.section = Some((60.0, 75.0));
        let mut s = State::new(&j);
        let ps = feed(
            &mut s,
            "[download] Destination: /TMP/Big Buck Bunny [aqz-KE-bpKQ].webm\n\
             total_size=0\nout_time_us=-9359000\nprogress=continue\n\
             total_size=524288\nout_time_us=7500000\nprogress=continue\n\
             total_size=1068000\nout_time_us=15000000\nprogress=end",
        );
        let fr: Vec<f64> = ps
            .iter()
            .filter_map(|p| match p {
                Progress::Downloading { fraction, track, .. } => {
                    assert_eq!(*track, Track::Single, "видео и звук в одном процессе ffmpeg");
                    *fraction
                }
                _ => None,
            })
            .collect();
        assert_eq!(fr, vec![0.0, 0.5, 1.0]);
    }

    #[test]
    fn постпроцессоры_дают_свои_фазы() {
        let mut j = job(Some("160"), Some("139-9"));
        j.sponsorblock = Some(SponsorMode::Remove);
        let mut s = State::new(&j);
        // SponsorBlock до загрузки — это «читаю ссылку», не фаза
        let ps = feed(
            &mut s,
            "PP:{\"status\": \"started\", \"postprocessor\": \"SponsorBlock\", \"_default_template\": \"SponsorBlock started\"}\n\
             [SponsorBlock] Found 1 segments in the SponsorBlock database\n\
             PP:{\"status\": \"started\", \"postprocessor\": \"ModifyChapters\"}\n\
             [ModifyChapters] Removing chapters from /OUT/Managing Expectations In Learning and Projects [eDzmoroQosA].mp4",
        );
        assert_eq!(ps, vec![Progress::SponsorSegments { removing: true }]);
    }

    #[test]
    fn перепаковка_по_строке_videoremuxer() {
        let mut j = job(Some("278"), Some("249"));
        j.editor_ready = true;
        let mut s = State::new(&j);
        let ps = feed(
            &mut s,
            "[VideoRemuxer] Remuxing video from webm to mkv; Destination: /TMP/Big Buck Bunny [aqz-KE-bpKQ].mkv",
        );
        assert_eq!(ps, vec![Progress::Remuxing { from: "webm".into(), to: "mkv".into() }]);
    }
}
