//! yt-dlp и свои инструменты (ffmpeg, ffprobe, deno), с которыми он запускается.
//!
//! Пути передаются КАЖДОМУ запуску явно: сам yt-dlp искал бы в PATH, а у приложения из Finder там только
//! системные каталоги, и склейка без ffmpeg завершается кодом 0 с пустым stderr — немое видео под видом успеха.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::supply::store::Store;
use crate::{files, proc};

/// Чем ffmpeg и ffprobe вправе счесть скачанное: контейнеры и субтитры, но не манифесты (dash, hls, imf,
/// sdp) — те открывают адреса, названные внутри. Имена — из `ffmpeg -demuxers`.
pub const MEDIA_FORMATS: &str = "mov,matroska,mpegts,mpeg,mpegvideo,m4v,h264,hevc,av1,obu,ivf,flv,live_flv,kux,\
    avi,asf,ogg,mp3,aac,loas,ac3,eac3,dts,truehd,mlp,flac,wav,w64,aiff,caf,au,amr,ape,tta,wv,mxf,nut,rm,dv,gif,\
    webvtt,srt,ass,lrc,scc,ffmetadata,concat";

const GUARD: &str = include_str!("ytdlp_guard.py");
/// `--plugin-dirs` перебирает СОДЕРЖИМОЕ каталога: `<каталог>/<плагин>/yt_dlp_plugins/…`.
const GUARD_FILE: &str = "fairsave/yt_dlp_plugins/postprocessor/fairsave_guard.py";

/// Плагин-сторож — в каталог `dir`. Не записался — yt-dlp без каталога плагинов откажет, а не пойдёт без
/// сторожа.
fn write_guard(dir: &Path) {
    let (file, text) = (dir.join(GUARD_FILE), GUARD.replace("@MEDIA_FORMATS@", MEDIA_FORMATS));
    if std::fs::read(&file).is_ok_and(|now| now == text.as_bytes()) {
        return;
    }
    let folder = file.parent().unwrap_or(dir);
    if let Err(e) = std::fs::create_dir_all(folder).and_then(|()| files::write_atomic(&file, text.as_bytes())) {
        eprintln!("[fairsave] can't write {}: {e}", file.display());
    }
}

/// yt-dlp и то, с чем он запускается: пути инструментов, провайдер токенов, кэш.
#[derive(Debug, Clone, Default)]
pub struct YtDlp {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, OsString)>,
}

impl YtDlp {
    /// Запуск: без чужих настроек и плагинов (`~/.config/yt-dlp`) — конфиг поменял бы формат вывода,
    /// плагин исполнился бы в каждом запуске; наши сторож и провайдер токенов идут дальше своими
    /// `--plugin-dirs`. В UTF-8 — иначе на Windows вывод в канал идёт в cp1252 с 'ignore', и имена с
    /// кириллицей теряют буквы (исходник write_string).
    pub fn command(&self) -> Command {
        let mut cmd = proc::command(&self.exe);
        cmd.args(["--ignore-config", "--no-plugin-dirs", "--no-warnings", "--encoding", "utf-8"])
            .args(&self.args)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            // Отключила бы и сторожа
            .env_remove("YTDLP_NO_PLUGINS");
        cmd
    }

    /// Передан ли JS-рантайм ([`Tools::ytdlp_args`]).
    pub fn has_js(&self) -> bool {
        self.args.iter().any(|a| a == "--js-runtimes")
    }
}

/// Свои инструменты. `None` — не стоит, и тогда флаг yt-dlp не передаём вовсе: на несуществующий путь он
/// только предупреждает.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub ffmpeg: Option<PathBuf>,
    /// Из той же сборки, что ffmpeg.
    pub ffprobe: Option<PathBuf>,
    pub deno: Option<PathBuf>,
    /// Окружение каждого запуска yt-dlp и deno: yt-dlp передаёт deno всё своё, и кэш deno иначе лёг бы в
    /// ~/Library/Caches/deno.
    pub env: Vec<(String, OsString)>,
    /// Каталоги их версий: идущее задание держит их, и сборщик хранилища их не трогает.
    pub dirs: Vec<PathBuf>,
    /// Каталог плагина-сторожа (ytdlp_guard.py).
    pub guard: Option<PathBuf>,
}

impl Tools {
    pub fn installed(store: &Store) -> Self {
        let dir = |name| store.installed(name).map(|v| store.version_dir(name, &v));
        Self {
            ffmpeg: store.resolve("ffmpeg", "ffmpeg"),
            ffprobe: store.resolve("ffmpeg", "ffprobe"),
            deno: store.resolve("deno", "deno"),
            env: store.deno_env(),
            dirs: ["ffmpeg", "deno"].into_iter().filter_map(dir).collect(),
            guard: Some(store.dir().join("guard")),
        }
    }

    /// yt-dlp `exe` с этими инструментами.
    pub fn ytdlp(&self, exe: PathBuf) -> YtDlp {
        let mut args = self.ytdlp_args();
        if let Some(guard) = &self.guard {
            write_guard(guard);
            args.extend(["--plugin-dirs".into(), guard.to_string_lossy().into_owned()]);
        }
        YtDlp { exe, args, env: self.env.clone() }
    }

    fn ytdlp_args(&self) -> Vec<String> {
        // --no-js-runtimes сначала: иначе к нашему deno добавится тот, что в PATH
        let mut args = vec!["--no-js-runtimes".to_owned()];
        if let Some(deno) = &self.deno {
            // yt-dlp делит по первому двоеточию: путь Windows с «C:» не ломается
            args.extend(["--js-runtimes".into(), format!("deno:{}", deno.to_string_lossy())]);
        }
        if let Some(ffmpeg) = &self.ffmpeg {
            // Файл, а не каталог: yt-dlp берёт ровно этот ffmpeg, а ffprobe — из его каталога
            args.extend(["--ffmpeg-location".into(), ffmpeg.to_string_lossy().into_owned()]);
        }
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{scratch, stored};

    #[test]
    fn флаги_только_для_того_что_стоит() {
        let root = scratch("tools-flags");
        let store = Store::new(&root);
        assert_eq!(Tools::installed(&store).ytdlp_args(), ["--no-js-runtimes"], "и чужой deno из PATH не берётся");
        let (ffmpeg, deno) = (stored(&store, "ffmpeg", "9.1-fs1"), stored(&store, "deno", "2.9.8"));
        let tools = Tools::installed(&store);
        let js = format!("deno:{}", deno.join("deno").display());
        let location = ffmpeg.join("ffmpeg").display().to_string();
        assert_eq!(tools.ytdlp_args(), ["--no-js-runtimes", "--js-runtimes", &js, "--ffmpeg-location", &location]);
        assert_eq!(tools.ffprobe, Some(ffmpeg.join("ffprobe")));
        assert_eq!(tools.dirs, [ffmpeg.clone(), deno]);
        // Без ffprobe сборка неполная: и ffmpeg из неё не берётся
        std::fs::remove_file(ffmpeg.join("ffprobe")).unwrap();
        assert_eq!(Tools::installed(&store).ffmpeg, None);
    }

    /// Плагин — в каждом запуске и такой, какой в приложении: старый или испорченный переписывается.
    #[test]
    fn сторож_пишется_перед_запуском() {
        let root = scratch("tools-guard");
        let tools = Tools::installed(&Store::new(&root));
        let guard = tools.guard.clone().unwrap();
        for _ in 0..2 {
            let args = tools.ytdlp("yt-dlp".into()).args;
            assert_eq!(args[args.len() - 2..], ["--plugin-dirs".to_owned(), guard.display().to_string()]);
            let text = std::fs::read_to_string(guard.join(GUARD_FILE)).unwrap();
            assert!(text.contains(MEDIA_FORMATS) && !text.contains("@MEDIA_FORMATS@"));
            std::fs::write(guard.join(GUARD_FILE), "").unwrap();
        }
    }

    #[test]
    fn манифестов_среди_форматов_нет() {
        let formats: Vec<_> = MEDIA_FORMATS.split(',').collect();
        assert!(formats.iter().all(|f| !f.is_empty() && f.trim() == *f), "{formats:?}");
        for manifest in ["dash", "hls", "applehttp", "imf", "sdp", "rtsp", "webm_dash_manifest", "avisynth"] {
            assert!(!formats.contains(&manifest), "{manifest}");
        }
    }

    /// Сам плагин — в Python: что получат ffmpeg и ffprobe вместо того, с чем их зовёт yt-dlp.
    #[cfg(unix)]
    #[test]
    fn сторож_ограничивает_ffmpeg_и_ffprobe() {
        let root = scratch("tools-guard-run");
        write_guard(&root);
        for name in ["ffmpeg", "ffprobe", "deno"] {
            crate::testutil::script(&root.join(name), "printf '%s ' \"$@\"");
        }
        let run = |args: &str| {
            const LOAD: &str =
                "import runpy, subprocess, sys; runpy.run_path(sys.argv[1]); subprocess.run(sys.argv[2:])";
            let mut args = args.split(' ');
            let program = root.join(args.next().unwrap());
            let out =
                Command::new("python3").args(["-c", LOAD]).arg(root.join(GUARD_FILE)).arg(program).args(args).output();
            let out = out.expect("python3");
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim_end().replace(MEDIA_FORMATS, "MEDIA")
        };
        let cases = [
            // Склейка, главы: у каждого входа свой список
            (
                "ffmpeg -y -i file:a.f1.mp4 -i file:b.meta -c copy file:out.mp4",
                "-y -format_whitelist MEDIA -i file:a.f1.mp4 -format_whitelist MEDIA -i file:b.meta -c copy file:out.mp4",
            ),
            ("ffmpeg -f concat -safe 0 -i list", "-f concat -safe 0 -format_whitelist MEDIA -i list"),
            // Отрезок: ffmpeg качает сам, и вход HLS — манифест
            ("ffmpeg -ss 5 -i https://x/a.m3u8 file:out.mp4", "-ss 5 -i https://x/a.m3u8 file:out.mp4"),
            (
                "ffmpeg -i data:application/x-mpegurl;base64,AA file:out.mp4",
                "-i data:application/x-mpegurl;base64,AA file:out.mp4",
            ),
            ("ffmpeg -bsfs", "-bsfs"),
            ("ffprobe -show_streams file:a.mp4", "-format_whitelist MEDIA -show_streams file:a.mp4"),
            ("deno run -i file:a.js", "run -i file:a.js"),
        ];
        for (given, want) in cases {
            assert_eq!(run(given), want, "{given}");
        }
    }
}
