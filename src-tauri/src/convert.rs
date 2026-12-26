//! Конвертация в HEVC для качеств без H.264 (1440p, 4K, HDR): VP9 и AV1 Final Cut не открывает.
//!
//! Кодирует сама macOS — hevc_videotoolbox из нашей LGPL-сборки (x265 — GPL, его в ней нет).
//! Windows не поддерживается: строки конвертации окно там не получает.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::proc::{self, lock, Cancel, Chunk, Tail};
use crate::tools::MEDIA_FORMATS;

/// Что умеет кодировщик HEVC этой машины. Узнаётся только запуском: на Intel-раннере CI
/// VideoToolbox отказывал с -22, а у старых Intel-Mac аппаратного HEVC нет вовсе.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HevcSupport {
    /// 8 бит (Main) — SDR.
    pub main: bool,
    /// 10 бит (Main 10) — HDR.
    pub main10: bool,
}

impl HevcSupport {
    pub fn covers(self, ten_bit: bool) -> bool {
        if ten_bit {
            self.main10
        } else {
            self.main
        }
    }
}

/// Умеет ли эта машина HEVC: три кадра в никуда, 8 и 10 бит. Ответ — на процесс и путь ffmpeg.
/// Программный кодировщик (allow_sw) не берём: на M3 он идёт 0.035× реального времени.
pub fn support(ffmpeg: &Path) -> HevcSupport {
    if !cfg!(target_os = "macos") {
        return HevcSupport::default();
    }
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, HevcSupport>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(s) = lock(cache).get(ffmpeg) {
        return *s;
    }
    let (main, main10) = (encodes(ffmpeg, false), encodes(ffmpeg, true));
    let s = HevcSupport { main: main == Some(true), main10: main10 == Some(true) };
    if main.is_some() && main10.is_some() {
        lock(cache).insert(ffmpeg.to_owned(), s);
    }
    s
}

/// None — не запустился или не ответил за 20 с: это не «не умеет», спросим ещё раз.
fn encodes(ffmpeg: &Path, ten_bit: bool) -> Option<bool> {
    let source = if ten_bit { "color=c=gray:s=1920x1080:r=30,format=p010le" } else { "color=c=gray:s=1920x1080:r=30" };
    let mut cmd = proc::command(ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", source]);
    cmd.args(["-frames:v", "3", "-c:v", "hevc_videotoolbox", "-b:v", "2M"]);
    if ten_bit {
        cmd.args(["-profile:v", "main10"]);
    }
    cmd.args(["-f", "null", "-"]);
    let exit = proc::run_streaming(cmd, &Cancel::new(), Some(Duration::from_secs(20)), |_| {}).ok()?;
    (!exit.timed_out).then(|| exit.success())
}

/// Битрейт HEVC для кадра и частоты, кбит/с. Опора — 4K60: 40 Мбит/с (VMAF 98.7–99.2). Меньший
/// кадр и меньшая частота берут меньше, но не пропорционально: при равной плотности бит на
/// пиксель 4K30 давал 95.3 против 98.8 у 4K60.
pub fn target_kbps(width: u32, height: u32, fps: Option<f64>) -> u32 {
    const ANCHOR_KBPS: f64 = 40_000.0;
    const ANCHOR_PIXELS: f64 = 3840.0 * 2160.0;
    const ANCHOR_FPS: f64 = 60.0;
    let pixels = (width.max(1) as f64) * (height.max(1) as f64);
    // Частота неизвестна — считаем как 30: кадров меньше, чем у опоры, но не вдвое меньше бит
    let fps = fps.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(30.0).min(120.0);
    let kbps = ANCHOR_KBPS * (pixels / ANCHOR_PIXELS).powf(PIXEL_EXPONENT) * (fps / ANCHOR_FPS).powf(FPS_EXPONENT);
    (kbps / 100.0).round() as u32 * 100
}

const PIXEL_EXPONENT: f64 = 0.75;
const FPS_EXPONENT: f64 = 0.5;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Input {
    pub duration: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    /// 10 бит и больше (HDR у YouTube — VP9.2 и AV1 10 бит): кодировать Main 10.
    pub ten_bit: bool,
    /// Звуковые дорожки по порядку: номер потока, AAC ли он, каналов.
    pub audio: Vec<AudioStream>,
    /// Номера потоков текстовых субтитров: их mp4 держит как mov_text, картинки — нет.
    pub text_subs: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioStream {
    pub index: usize,
    pub aac: bool,
    pub channels: u32,
}

const TEXT_SUBTITLES: &[&str] = &["webvtt", "subrip", "srt", "ass", "ssa", "mov_text", "text"];

/// ffprobe файла. None — не прочитался или в нём нет картинки.
pub fn inspect(ffprobe: &Path, file: &Path) -> Option<Input> {
    let json = ffprobe_json(
        ffprobe,
        file,
        "format=duration:stream=index,codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,pix_fmt,channels",
        Duration::from_secs(30),
    )?;
    parse_input(&json)
}

/// JSON ffprobe (`-show_entries entries`) — текстом; ffprobe не ответил или отказал — None.
pub fn ffprobe_json(ffprobe: &Path, file: &Path, entries: &str, limit: Duration) -> Option<String> {
    let mut cmd = proc::command(ffprobe);
    cmd.args(["-v", "error", "-format_whitelist", MEDIA_FORMATS]);
    cmd.args(["-print_format", "json", "-show_entries", entries]).arg(file);
    let c = proc::capture(cmd, &Cancel::new(), Some(limit)).ok()?;
    c.exit.success().then_some(c.out)
}

fn rate(s: Option<&str>) -> Option<f64> {
    let (n, d) = s?.split_once('/')?;
    let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
    (n > 0.0 && d > 0.0).then_some(n / d)
}

fn parse_input(json: &str) -> Option<Input> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let streams = v["streams"].as_array()?;
    let video = streams.iter().find(|s| s["codec_type"] == "video" && s["width"].as_u64().is_some())?;
    let pix_fmt = video["pix_fmt"].as_str().unwrap_or("");
    let ten_bit = ["10", "12", "16"].iter().any(|b| pix_fmt.contains(b));
    let duration = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| *d > 0.0);
    let index = |s: &serde_json::Value| s["index"].as_u64().map(|i| i as usize);
    Some(Input {
        duration,
        width: video["width"].as_u64().unwrap_or(0) as u32,
        height: video["height"].as_u64().unwrap_or(0) as u32,
        fps: rate(video["avg_frame_rate"].as_str()).or_else(|| rate(video["r_frame_rate"].as_str())),
        ten_bit,
        audio: streams
            .iter()
            .filter(|s| s["codec_type"] == "audio")
            .filter_map(|s| {
                Some(AudioStream {
                    index: index(s)?,
                    aac: s["codec_name"] == "aac",
                    channels: s["channels"].as_u64().unwrap_or(2).max(1) as u32,
                })
            })
            .collect(),
        text_subs: streams
            .iter()
            .filter(|s| {
                s["codec_type"] == "subtitle" && TEXT_SUBTITLES.contains(&s["codec_name"].as_str().unwrap_or(""))
            })
            .filter_map(index)
            .collect(),
    })
}

/// Звук, который придётся перекодировать (Opus в Final Cut не открывается): 128 кбит/с на
/// канал — стерео 256, как у Apple для AAC.
const AAC_KBPS_PER_CHANNEL: u32 = 128;

pub fn args(input: &Input, src: &Path, dst: &Path, kbps: u32) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(OsString::from));
    push(&["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-format_whitelist", MEDIA_FORMATS, "-i"]);
    a.push(src.as_os_str().to_owned());
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(OsString::from));
    push(&["-map", "0:v:0"]);
    for s in &input.audio {
        push(&["-map", &format!("0:{}", s.index)]);
    }
    for i in &input.text_subs {
        push(&["-map", &format!("0:{i}")]);
    }
    // hvc1, а не hev1: с hev1 QuickTime и Final Cut файл не открывают
    push(&["-c:v", "hevc_videotoolbox", "-b:v", &format!("{kbps}k"), "-tag:v", "hvc1"]);
    if input.ten_bit {
        // Main 10: h264_videotoolbox из 10-битного кадра молча пишет 8 бит. VideoToolbox берёт
        // 10 бит только как p010le
        push(&["-profile:v", "main10", "-pix_fmt", "p010le"]);
    }
    for (k, s) in input.audio.iter().enumerate() {
        if s.aac {
            push(&[&format!("-c:a:{k}"), "copy"]);
        } else {
            let kbps = AAC_KBPS_PER_CHANNEL * s.channels;
            push(&[&format!("-c:a:{k}"), "aac", &format!("-b:a:{k}"), &format!("{kbps}k")]);
        }
    }
    if !input.text_subs.is_empty() {
        push(&["-c:s", "mov_text"]);
    }
    // Главы и теги — из исходника. Шкала фильма 1000: иначе FFmpeg 9 ломает главы длиннее
    // ≈190 с (download/args.rs). Метки времени — как есть: webm в миллисекундах
    push(&["-map_metadata", "0", "-map_chapters", "0", "-fps_mode", "passthrough", "-movie_timescale", "1000"]);
    // Ход — в stdout каждые 0.5 с (out_time_us, speed)
    push(&["-progress", "pipe:1", "-nostats"]);
    a.push(dst.as_os_str().to_owned());
    a
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stopped {
    Cancelled,
    /// Место на диске кончилось — временная папка задания на системном диске.
    NoSpace(String),
    /// Кодировщик или ffmpeg отказал: хвост stderr.
    Failed(String),
}

/// Конец блока `-progress`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tick {
    pub fraction: Option<f64>,
    pub eta: Option<u64>,
    /// С первого блока, с.
    pub elapsed: f64,
    /// Записано байт (`total_size`).
    pub bytes: Option<u64>,
    /// Во сколько раз быстрее реального времени (`speed=1.84x`).
    pub speed: Option<f64>,
}

/// Ход ffmpeg из `-progress pipe:1`: пары `ключ=значение`, блок кончается `progress=…`.
/// Общий у обрезки (её качает ffmpeg) и конвертации.
#[derive(Debug)]
pub(crate) struct FfmpegClock {
    /// Сколько секунд часы идут, прежде чем назвать остаток.
    warmup: f64,
    out_time_us: Option<i64>,
    total_size: Option<u64>,
    speed: Option<f64>,
    started: Option<Instant>,
}

impl FfmpegClock {
    pub(crate) fn new(warmup: f64) -> Self {
        Self { warmup, out_time_us: None, total_size: None, speed: None, started: None }
    }

    /// Пара из блока; на `progress=…` — ход, доля — от `len` секунд.
    pub(crate) fn feed(&mut self, key: &str, value: &str, len: Option<f64>) -> Option<Tick> {
        match key {
            "out_time_us" => {
                if let Ok(us) = value.parse::<i64>() {
                    self.out_time_us = Some(us);
                }
            }
            "total_size" => {
                if let Ok(b) = value.parse::<u64>() {
                    self.total_size = Some(b);
                }
            }
            // «speed=1.84x», в начале — «speed=N/A»
            "speed" => self.speed = value.trim_end_matches('x').trim().parse().ok().filter(|s: &f64| *s > 0.0),
            "progress" => {
                let started = *self.started.get_or_insert_with(Instant::now);
                let fraction = match (self.out_time_us, len) {
                    (Some(us), Some(d)) if d > 0.0 => Some((us as f64 / (d * 1e6)).clamp(0.0, 1.0)),
                    _ => None,
                };
                let elapsed = started.elapsed().as_secs_f64();
                // Остаток — по прошедшему времени и доле, а не по speed: та скачет в начале
                let eta = match fraction {
                    Some(f) if f > 0.02 && f < 1.0 && elapsed > self.warmup => {
                        Some((elapsed * (1.0 - f) / f).round() as u64)
                    }
                    _ => None,
                };
                return Some(Tick { fraction, eta, elapsed, bytes: self.total_size, speed: self.speed });
            }
            _ => {}
        }
        None
    }
}

/// Перекодировать. `on_tick` зовётся из этого же потока. Недописанный `dst` при отказе
/// и отмене остаётся в папке задания — её уберёт уборка задания (`Job::cleanup_guard`).
pub fn run(
    ffmpeg: &Path,
    args: Vec<OsString>,
    duration: Option<f64>,
    cancel: &Cancel,
    mut on_tick: impl FnMut(Tick),
) -> Result<(), Stopped> {
    let mut cmd = proc::command(ffmpeg);
    cmd.args(args);
    let mut clock = FfmpegClock::new(1.0);
    let mut stderr = Tail::new(200);
    let exit = proc::run_streaming(cmd, cancel, None, |chunk| match chunk {
        Chunk::Out(line) => {
            if let Some(t) = line.split_once('=').and_then(|(k, v)| clock.feed(k.trim(), v.trim(), duration)) {
                on_tick(t);
            }
        }
        Chunk::Err(line) => stderr.push(line),
    })
    .map_err(|e| Stopped::Failed(format!("can't start ffmpeg: {e}")))?;
    if exit.cancelled || cancel.is_cancelled() {
        return Err(Stopped::Cancelled);
    }
    if exit.success() {
        return Ok(());
    }
    let tail = stderr.text();
    if tail.to_ascii_lowercase().contains("no space left on device") {
        return Err(Stopped::NoSpace(tail));
    }
    let code = exit.status.and_then(|s| s.code()).map(|c| c.to_string()).unwrap_or_else(|| "signal".into());
    Err(Stopped::Failed(if tail.trim().is_empty() { format!("ffmpeg exited with {code}") } else { tail }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ffprobe настоящего файла: BBB 4K60 VP9 + Opus с субтитрами webvtt, склеенный yt-dlp в .mkv.
    const MKV: &str = r#"{"programs":[],"stream_groups":[],"streams":[
        {"index":0,"codec_name":"vp9","codec_type":"video","width":3840,"height":2160,"pix_fmt":"yuv420p","r_frame_rate":"60/1","avg_frame_rate":"60/1"},
        {"index":1,"codec_name":"opus","codec_type":"audio","channels":2,"r_frame_rate":"0/0","avg_frame_rate":"0/0"},
        {"index":2,"codec_name":"webvtt","codec_type":"subtitle","r_frame_rate":"0/0","avg_frame_rate":"0/0"}],
        "format":{"duration":"634.584000"}}"#;

    #[test]
    fn файл_читается_как_его_видит_ffprobe() {
        let i = parse_input(MKV).unwrap();
        assert_eq!((i.width, i.height, i.fps, i.ten_bit), (3840, 2160, Some(60.0), false));
        assert_eq!(i.duration, Some(634.584));
        assert_eq!(i.audio, vec![AudioStream { index: 1, aac: false, channels: 2 }]);
        assert_eq!(i.text_subs, vec![2]);
        // HDR у YouTube — 10 бит; частота 59.94 — дробью
        let hdr = MKV
            .replace("yuv420p", "yuv420p10le")
            .replace("\"60/1\",\"avg_frame_rate\":\"60/1\"", "\"60000/1001\",\"avg_frame_rate\":\"19001/317\"");
        let i = parse_input(&hdr).unwrap();
        assert!(i.ten_bit);
        assert!((i.fps.unwrap() - 59.94).abs() < 0.01);
        // Без картинки конвертировать нечего
        assert!(
            parse_input(r#"{"streams":[{"index":0,"codec_type":"audio","codec_name":"aac"}],"format":{}}"#).is_none()
        );
    }

    #[test]
    fn аргументы_дают_файл_для_final_cut() {
        let i = parse_input(MKV).unwrap();
        let a: Vec<String> = args(&i, Path::new("/j/in.mkv"), Path::new("/j/out.mp4"), 40_000)
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect();
        let s = a.join(" ");
        assert!(s.contains("-c:v hevc_videotoolbox -b:v 40000k -tag:v hvc1"), "{s}");
        assert!(!s.contains("main10"), "8 бит — Main: {s}");
        // Opus Final Cut не открывает — AAC 256 кбит/с на стерео
        assert!(s.contains("-c:a:0 aac -b:a:0 256k"), "{s}");
        assert!(s.contains("-map 0:1") && s.contains("-map 0:2 ") && s.contains("-c:s mov_text"), "{s}");
        assert!(s.contains("-movie_timescale 1000") && s.contains("-map_chapters 0"), "{s}");
        assert!(s.contains("-progress pipe:1 -nostats"), "{s}");
        assert_eq!(a.last().unwrap(), "/j/out.mp4");

        // HDR — Main 10 из p010le; AAC копируется как есть; картинок-субтитров нет — нет и -c:s
        let mut hdr = i.clone();
        hdr.ten_bit = true;
        hdr.audio[0].aac = true;
        hdr.text_subs.clear();
        let s = args(&hdr, Path::new("/j/in.mkv"), Path::new("/j/out.mp4"), 40_000)
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(s.contains("-profile:v main10 -pix_fmt p010le"), "{s}");
        assert!(s.contains("-c:a:0 copy") && !s.contains("-c:s"), "{s}");
    }

    #[test]
    fn ход_конвертации_из_строк_progress() {
        let feed = |c: &mut FfmpegClock, lines: &str, len: Option<f64>| {
            lines.lines().filter_map(|l| l.split_once('=').and_then(|(k, v)| c.feed(k, v, len))).last()
        };
        let mut c = FfmpegClock::new(1.0);
        let t = feed(&mut c, "frame=120\nout_time_us=2500000\nspeed=N/A\nprogress=continue", Some(10.0)).unwrap();
        assert_eq!((t.fraction, t.eta, t.speed), (Some(0.25), None, None));
        let t = feed(&mut c, "out_time_us=12000000\nspeed=1.84x\nprogress=end", Some(10.0)).unwrap();
        assert!(t.fraction == Some(1.0) && t.speed.is_some_and(|s| (s - 1.84).abs() < 1e-9), "{t:?}");
        // Длительность неизвестна — доли нет
        let mut c = FfmpegClock::new(1.0);
        assert!(matches!(feed(&mut c, "progress=continue", None), Some(Tick { fraction: None, .. })));
    }
}
