//! Проверка скачанных ffmpeg и deno: суммы файлов, подпись кода, лицензия, настоящая работа. Заодно она
//! оплачивает первый запуск нового файла на macOS (106–690 мс).
//!
//! Приговор ([`InstallError::Refused`]) — только о самой сборке; не запустилось или упало здесь и сейчас —
//! [`InstallError::Smoke`]: антивирус отпустит файл, и та же версия встанет.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::managed::ToolName;
use super::{InstallError, Payload, Ran, Supply};
use crate::files::sha256_file;
use crate::manifest::Entry;
use crate::proc;

/// Команда разработчика deno (Developer ID, macOS). Вкомпилирована, а не из манифеста:
/// скомпрометированный релиз не пройдёт её даже с верной суммой.
#[cfg(target_os = "macos")]
const DENO_TEAM_ID: &str = "2H4KBF436B";

/// Флаги, которыми yt-dlp запускает deno для задач n/sig (jsc/_builtin/deno.py). Канарейка —
/// ровно они: deno, выкинувший любой из них, сломал бы каждую задачу.
const YTDLP_DENO_FLAGS: [&str; 10] = [
    "run",
    "--ext=js",
    "--no-code-cache",
    "--no-prompt",
    "--no-remote",
    "--no-lock",
    "--node-modules-dir=none",
    "--no-config",
    "--no-npm",
    "--cached-only",
];

const LIMIT: Duration = Duration::from_secs(30);

/// Распакованный архив записи: годится — вот его программы.
pub(super) fn check(supply: &Supply, entry: &Entry, dir: &Path) -> Result<Payload, InstallError> {
    for (rel, want) in &entry.file_sha256 {
        let got = sha256_file(&dir.join(rel)).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => missing(rel),
            _ => e.into(),
        })?;
        if &got != want {
            return Err(InstallError::Refused(format!("{rel}: sha256 is {got}, the manifest says {want}")));
        }
    }
    if let Some(rel) = entry.files.values().find(|rel| !dir.join(rel).is_file()) {
        return Err(missing(rel));
    }
    let file = |name: &str| -> Result<PathBuf, InstallError> {
        let rel = entry.files.get(name).ok_or_else(|| refused(format!("the manifest maps no file {name:?}")))?;
        Ok(dir.join(rel))
    };
    match ToolName::parse(&entry.name) {
        Some(ToolName::Ffmpeg) => ffmpeg(supply, &file("ffmpeg")?, &file("ffprobe")?, &entry.reports, dir)?,
        Some(ToolName::Deno) => deno(supply, &file("deno")?, entry)?,
        None => return Err(refused(format!("unknown component {:?}", entry.name))),
    }
    Ok(Payload { dir: dir.to_path_buf(), files: entry.files.clone() })
}

/// Отвечает ли стоящая версия: файлы на месте и у испорченной (антивирус подменил, питание пропало).
pub(super) fn answers(supply: &Supply, name: ToolName) -> bool {
    let (files, flag): (&[&str], _) = match name {
        ToolName::Ffmpeg => (&["ffmpeg", "ffprobe"], "-version"),
        ToolName::Deno => (&["deno"], "--version"),
    };
    files.iter().all(|file| {
        let exe = supply.store.resolve(name.as_str(), file);
        exe.is_some_and(|exe| run(supply, &exe, &[flag], None).is_ok_and(|ran| ran.ok))
    })
}

fn refused(why: impl Into<String>) -> InstallError {
    InstallError::Refused(why.into())
}

fn missing(rel: &str) -> InstallError {
    refused(format!("{rel} is missing in the archive"))
}

fn run(supply: &Supply, exe: &Path, args: &[&str], input: Option<&[u8]>) -> Result<Ran, InstallError> {
    let mut cmd = proc::command(exe);
    cmd.args(args).envs(supply.store.deno_env());
    supply.run(cmd, input, LIMIT)
}

fn ffmpeg(supply: &Supply, ffmpeg: &Path, ffprobe: &Path, reports: &str, dir: &Path) -> Result<(), InstallError> {
    // ffprobe мог быть собран иначе, чем ffmpeg (перепакованный архив): шлюз смотрит на оба.
    for (exe, prog) in [(ffmpeg, "ffmpeg"), (ffprobe, "ffprobe")] {
        let ran = run(supply, exe, &["-hide_banner", "-version"], None)?;
        named(&ran, prog, "version ", reports)?;
        license_configuration(prog, &ran.out)?;
        license_text(prog, &run(supply, exe, &["-hide_banner", "-L"], None)?.out)?;
    }
    // Работает по-настоящему: 1 с звука lavfi -> matroska -> ffprobe читает длину.
    let clip = dir.join(".smoke.mkv");
    let path = clip.to_string_lossy();
    let sine = "sine=frequency=440:duration=1";
    let encode = ["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", sine, "-c:a", "pcm_s16le"];
    let args: Vec<&str> = encode.into_iter().chain(["-f", "matroska", &path]).collect();
    let encoded = run(supply, ffmpeg, &args, None);
    let probed =
        run(supply, ffprobe, &["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", &path], None);
    let _ = std::fs::remove_file(&clip);
    let (encoded, probed) = (encoded?, probed?);
    if encoded.err.contains("No space left on device") {
        return Err(io::Error::from(io::ErrorKind::StorageFull).into());
    }
    if !encoded.ok || !probed.ok {
        return Err(InstallError::Smoke(format!("test encode: {} {}", encoded.err.trim(), probed.err.trim())));
    }
    let seconds: f64 = probed.out.trim().parse().unwrap_or(-1.0);
    if (seconds - 1.0).abs() > 0.05 {
        return Err(refused(format!("ffprobe says {:?} about one second of sound", probed.out.trim())));
    }
    Ok(())
}

fn deno(supply: &Supply, deno: &Path, entry: &Entry) -> Result<(), InstallError> {
    // Подпись разработчика — ДО первого запуска: бинарник из подменённого релиза с верными
    // подписью манифеста и суммой иначе успел бы выполниться. Распаковка идёт без
    // карантина — Gatekeeper файл не смотрит.
    #[cfg(target_os = "macos")]
    deno_signature(supply, deno, entry)?;
    named(&run(supply, deno, &["--version"], None)?, "deno", "", &entry.reports)?;
    // Канарейка с флагами yt-dlp: этот deno решит задачи так, как его зовёт yt-dlp.
    let args: Vec<&str> = YTDLP_DENO_FLAGS.into_iter().chain(["-"]).collect();
    let ran = run(supply, deno, &args, Some(b"console.log(JSON.stringify({ok: 1+1}))\n"))?;
    if !ran.ok || ran.out.trim() != r#"{"ok":2}"# {
        let why = format!("deno with yt-dlp's flags: {:?} {}", ran.out.trim(), ran.err.trim());
        return Err(if ran.ok { refused(why) } else { InstallError::Smoke(why) });
    }
    Ok(())
}

/// Команда из манифеста обязана совпасть с прибитой, а codesign — подтвердить подпись этой командой.
/// codesign не запустился — тоже отказ: без проверки запускать нельзя.
#[cfg(target_os = "macos")]
fn deno_signature(supply: &Supply, deno: &Path, entry: &Entry) -> Result<(), InstallError> {
    if let Some(team) = entry.macos_team_id.as_deref().filter(|t| *t != DENO_TEAM_ID) {
        return Err(refused(format!("code signature: the manifest names team {team}, the app pins {DENO_TEAM_ID}")));
    }
    let req = format!("=anchor apple generic and certificate leaf[subject.OU] = \"{DENO_TEAM_ID}\"");
    let args = ["--verify", "--strict", "-R", &req, &deno.to_string_lossy()];
    let ran = run(supply, Path::new("/usr/bin/codesign"), &args, None)?;
    if !ran.ok {
        return Err(refused(format!("code signature: deno is not signed by {DENO_TEAM_ID}: {}", ran.err.trim())));
    }
    Ok(())
}

/// Программа назвала себя и ровно ту версию, что в манифесте.
fn named(ran: &Ran, prog: &str, word: &str, reports: &str) -> Result<(), InstallError> {
    let first = ran.out.lines().next().unwrap_or("");
    if !ran.ok {
        return Err(InstallError::Smoke(format!("{prog} failed: {first:?} {}", ran.err.trim())));
    }
    if !reports_version(first, &format!("{prog} {word}"), reports) {
        return Err(refused(format!("{prog} says {first:?}, the manifest says {reports}")));
    }
    Ok(())
}

/// Первая строка «<prog> version <ver> …» говорит ровно о версии из манифеста:
/// «ffmpeg version 9.0.2-fairsave» подходит к reports «9.0.2», а «9.0.20» — нет.
fn reports_version(first_line: &str, prefix: &str, reports: &str) -> bool {
    let token = first_line.strip_prefix(prefix).and_then(|rest| rest.split_whitespace().next()).unwrap_or("");
    token.strip_prefix(reports).is_some_and(|tail| tail.is_empty() || tail.starts_with(['-', '+', '_']))
}

/// Лицензионный шлюз по выводу `-version`: GPL и nonfree не активируются никогда, даже подписанные.
fn license_configuration(prog: &str, version_output: &str) -> Result<(), InstallError> {
    let conf = version_output.lines().find(|l| l.starts_with("configuration:")).unwrap_or("");
    match conf.split_whitespace().find(|w| ["--enable-gpl", "--enable-nonfree"].contains(w)) {
        Some(bad) => Err(refused(format!("license gate: {prog} is built with {bad}"))),
        None => Ok(()),
    }
}

/// Шлюз по `-L`: обязано быть «Lesser»; `-L` переносит строки, сравниваем без них.
fn license_text(prog: &str, l_output: &str) -> Result<(), InstallError> {
    let flat = l_output.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.contains("nonfree") || flat.contains("not legally redistributable") {
        return Err(refused(format!("license gate: {prog} -L says nonfree")));
    }
    if !flat.contains("GNU Lesser General Public License") || flat.contains("GNU General Public License") {
        return Err(refused(format!("license gate: {prog} -L is not LGPL")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supply::net::UpdateFailure;

    /// Настоящие `-version` и `-L`: LGPL-сборка издателя и Homebrew 8.0.1 (GPL).
    const LGPL_VERSION: &str = include_str!("../../tests/fixtures/ffmpeg-9.0.2-smartcut-version.txt");
    const LGPL_L: &str = include_str!("../../tests/fixtures/ffmpeg-9.0.2-smartcut-L.txt");
    const GPL_VERSION: &str = include_str!("../../tests/fixtures/ffmpeg-8.0.1-homebrew-version.txt");
    const GPL_L: &str = include_str!("../../tests/fixtures/ffmpeg-8.0.1-homebrew-L.txt");
    const FFPROBE_VERSION: &str = include_str!("../../tests/fixtures/ffprobe-9.0.2-smartcut-version.txt");
    const FFPROBE_L: &str = include_str!("../../tests/fixtures/ffprobe-9.0.2-fs1-L.txt");
    const GPL_FFPROBE_L: &str = include_str!("../../tests/fixtures/ffprobe-8.0.1-homebrew-L.txt");
    const GPL_FFPROBE_VERSION: &str = include_str!("../../tests/fixtures/ffprobe-8.0.1-homebrew-version.txt");

    /// (случай, строки `-version` или `-L`, ожидание: `None` — пропущено, иначе текст отказа).
    /// Выводы настоящие: LGPL-сборка издателя, Homebrew 8.0.1 (GPL), BtbN win64 lgpl-shared с CRLF.
    #[test]
    fn лицензионный_шлюз() {
        let btbn_version = include_str!("../../tests/fixtures/ffmpeg-n9.0.2-btbn-win64-lgpl-shared-version.txt");
        let btbn_l = include_str!("../../tests/fixtures/ffmpeg-n9.0.2-btbn-win64-lgpl-shared-L.txt");
        // (случай, инструмент, вывод, это `-version`?, отказ)
        let cases: &[(&str, &str, &str, bool, Option<&str>)] = &[
            ("LGPL: configure", "ffmpeg", LGPL_VERSION, true, None),
            ("LGPL: перенос строки «Public\\nLicense» не мешает", "ffmpeg", LGPL_L, false, None),
            ("GPL: configure", "ffmpeg", GPL_VERSION, true, Some("license gate: ffmpeg is built with --enable-gpl")),
            ("GPL: -L", "ffmpeg", GPL_L, false, Some("")),
            // --enable-version3 без --enable-gpl и nonfree годится; LGPL v3 — «GNU Lesser General Public License»
            ("BtbN LGPLv3: configure", "ffmpeg", btbn_version, true, None),
            ("BtbN LGPLv3: -L", "ffmpeg", btbn_l, false, None),
            ("ffprobe LGPL: -L", "ffprobe", FFPROBE_L, false, None),
            ("ffprobe Homebrew: -L", "ffprobe", GPL_FFPROBE_L, false, Some("license gate: ffprobe -L is not LGPL")),
            ("ffprobe LGPL: configure", "ffprobe", FFPROBE_VERSION, true, None),
            ("ffprobe Homebrew: configure", "ffprobe", GPL_FFPROBE_VERSION, true, Some("")),
        ];
        for (label, tool, text, config, want) in cases {
            let got = if *config { license_configuration(tool, text) } else { license_text(tool, text) };
            match (got, want) {
                (Ok(()), None) => {}
                (Err(e), Some(msg)) => {
                    assert!(msg.is_empty() || e.to_string() == *msg, "{label}: {e}");
                    assert_eq!(e.reason(), UpdateFailure::Verification, "{label}");
                }
                (got, want) => panic!("{label}: {got:?}, ждали {want:?}"),
            }
        }
    }

    /// (случай, первая строка вывода, префикс, версия из манифеста, совпало). Первая строка — после
    /// `str::lines()`, который сам убирает `\r` у CRLF Windows.
    #[test]
    fn версия_бинарника_сверяется_с_манифестом() {
        let btbn_version = include_str!("../../tests/fixtures/ffmpeg-n9.0.2-btbn-win64-lgpl-shared-version.txt");
        let first = LGPL_VERSION.lines().next().unwrap();
        let btbn = btbn_version.lines().next().unwrap();
        assert!(btbn_version.contains("\r\n") && !btbn.ends_with('\r'));
        // Первая строка сборки издателя (--extra-version=fs1); reports — «9.0.2-fs1»
        let fs1 = "ffmpeg version 9.0.2-fs1 Copyright (c) 2000-2026 the FFmpeg developers";
        // Первая строка `deno --version` 2.9.7
        let deno = "deno 2.9.7 (stable, release, aarch64-apple-darwin)";
        let deno70 = "deno 2.9.70 (stable, release, aarch64-apple-darwin)";
        let cases: &[(&str, &str, &str, &str, bool)] = &[
            ("точная версия", first, "ffmpeg version ", "9.0.2", true),
            ("9.0 — не 9.0.2", first, "ffmpeg version ", "9.0", false),
            ("9.0.20 — не 9.0.2", first, "ffmpeg version ", "9.0.20", false),
            ("не тот инструмент", first, "ffprobe version ", "9.0.2", false),
            ("суффикс издателя целиком", fs1, "ffmpeg version ", "9.0.2-fs1", true),
            ("суффикс издателя опущен", fs1, "ffmpeg version ", "9.0.2", true),
            ("fs — не fs1", fs1, "ffmpeg version ", "9.0.2-fs", false),
            ("BtbN: целиком", btbn, "ffmpeg version ", "n9.0.2-28-g669f5ab083-20261019", true),
            ("BtbN: обрезанная дата", btbn, "ffmpeg version ", "n9.0.2-28-g669f5ab083-2026101", false),
            ("deno", deno, "deno ", "2.9.7", true),
            ("deno 2.9.70 — не 2.9.7", deno70, "deno ", "2.9.7", false),
        ];
        for (label, line, prefix, version, want) in cases {
            assert_eq!(reports_version(line, prefix, version), *want, "{label}: {line}");
        }
    }
}
