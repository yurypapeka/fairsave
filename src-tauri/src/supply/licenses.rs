//! Лист «О программе и лицензии»: тексты того, что стоит на диске.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::managed::ToolName;
use super::store::{Store, YTDLP};

/// Строка листа «О программе и лицензии».
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LicenseInfo {
    pub name: String,
    pub version: Option<String>,
    pub license: String,
    pub text: String,
    pub source_url: Option<String>,
}

/// ffmpeg и deno — только управляемые, системный не наш.
pub fn licenses(store: &Store) -> Vec<LicenseInfo> {
    let mut out = Vec::new();
    let slot = store.slot(ToolName::Ffmpeg.as_str());
    if let Some(v) = store.installed(ToolName::Ffmpeg.as_str()) {
        let meta = slot.meta.get(&v).cloned().unwrap_or_default();
        let dir = store.version_dir(ToolName::Ffmpeg.as_str(), &v);
        let texts = license_files(&dir);
        let license = meta.license.clone().unwrap_or_else(|| "LGPL-2.1-or-later".into());
        // Текст — той LGPL, что названа в записи: у BtbN (Windows) это LGPL-3.0, а текст лежит
        // в <корень>/LICENSE.txt, не в LICENSES/.
        let lgpl = if license.starts_with("LGPL-3.0") {
            archive_license(&dir).filter(|t| is_lgpl3(t)).unwrap_or_else(|| FFMPEG_LGPL3.to_owned())
        } else {
            texts
                .iter()
                .find(|(n, _)| n.starts_with("COPYING.LGPL"))
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| FFMPEG_LGPL.to_owned())
        };
        out.push(LicenseInfo {
            name: "FFmpeg".into(),
            version: Some(meta.reports.clone().unwrap_or_else(|| v.clone())),
            license,
            text: lgpl,
            source_url: meta.source.clone(),
        });
        for (file, text) in texts.into_iter().filter(|(n, _)| !n.starts_with("COPYING.LGPL")) {
            let (name, license) = third_party(&file);
            out.push(LicenseInfo { name, version: None, license: license.into(), text, source_url: None });
        }
    }
    if let Some(v) = store.installed(ToolName::Deno.as_str()) {
        let meta = store.slot(ToolName::Deno.as_str()).meta.get(&v).cloned().unwrap_or_default();
        out.push(LicenseInfo {
            name: "Deno".into(),
            version: Some(v),
            license: meta.license.unwrap_or_else(|| "MIT".into()),
            text: DENO_LICENSE.into(),
            source_url: Some("https://github.com/denoland/deno".into()),
        });
    }
    // yt-dlp — onedir PyInstaller: совокупность под GPLv3+ (код самого yt-dlp — Unlicense);
    // THIRD_PARTY_LICENSES.txt лежит рядом с бинарником.
    out.push(LicenseInfo {
        name: "yt-dlp".into(),
        version: store.installed(YTDLP),
        license: YTDLP_BUNDLE_LICENSE.into(),
        text: format!("{YTDLP_BUNDLE_NOTE}\n\n{YTDLP_LICENSE}"),
        source_url: Some("https://github.com/yt-dlp/yt-dlp".into()),
    });
    if let Some(text) = ytdlp_third_party(store) {
        out.push(LicenseInfo {
            name: "yt-dlp (bundled components)".into(),
            version: None,
            license: "see text".into(),
            text,
            source_url: None,
        });
    }
    out
}

/// Тексты лицензий компонентов, вшитых в активную сборку yt-dlp (_internal рядом с exe).
fn ytdlp_third_party(store: &Store) -> Option<String> {
    let v = store.installed(YTDLP)?;
    fs::read_to_string(store.version_dir(YTDLP, &v).join("_internal").join("THIRD_PARTY_LICENSES.txt")).ok()
}

/// Тексты для листа «О программе», даже если в архиве их нет.
const FFMPEG_LGPL: &str = include_str!("../../licenses/FFmpeg-COPYING.LGPLv2.1");
const FFMPEG_LGPL3: &str = include_str!("../../licenses/FFmpeg-COPYING.LGPLv3");

/// Текст LGPL версии 3 (заголовок лицензии, не упоминание в чужом тексте).
fn is_lgpl3(text: &str) -> bool {
    text.contains("GNU LESSER GENERAL PUBLIC LICENSE") && text.contains("Version 3, 29 June 2007")
}

/// LICENSE.txt в корне архива или в его единственной верхней папке (раскладка BtbN).
fn archive_license(dir: &Path) -> Option<String> {
    let read = |p: PathBuf| -> Option<String> {
        let mut t = String::new();
        fs::File::open(p).ok()?.take(512 * 1024).read_to_string(&mut t).ok()?;
        Some(t)
    };
    if let Some(t) = read(dir.join("LICENSE.txt")) {
        return Some(t);
    }
    let subdirs: Vec<PathBuf> = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    match subdirs.as_slice() {
        [top] => read(top.join("LICENSE.txt")),
        _ => None,
    }
}
const DENO_LICENSE: &str = include_str!("../../licenses/deno-LICENSE.md");
const YTDLP_LICENSE: &str = include_str!("../../licenses/yt-dlp-LICENSE");

/// Лицензия совокупности: сборки yt-dlp для macOS и Windows — PyInstaller (ytdlp.rs, ASSET).
pub const YTDLP_BUNDLE_LICENSE: &str = "GPL-3.0-or-later";

/// Первые два абзаца — «Licensing» README yt-dlp дословно; последний — откуда сборка.
const YTDLP_BUNDLE_NOTE: &str = "While yt-dlp is licensed under the Unlicense, many of the release files contain code from other projects with different licenses.\n\nMost notably, the PyInstaller-bundled executables include GPLv3+ licensed code, and as such the combined work is licensed under GPLv3+ (https://www.gnu.org/licenses/gpl-3.0.html).\n\nFairSave downloads this build from github.com/yt-dlp/yt-dlp at first run and does not distribute it. yt-dlp's own license follows; the licenses of the bundled components are a separate document.";

/// LICENSES/ (архив издателя) или licenses/ (сборка research): имя файла -> текст.
fn license_files(dir: &Path) -> Vec<(String, String)> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let Some(lic) = rd
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("licenses")))
    else {
        return Vec::new();
    };
    let mut files: Vec<(String, String)> = fs::read_dir(lic)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let mut t = String::new();
            fs::File::open(e.path()).ok()?.take(512 * 1024).read_to_string(&mut t).ok()?;
            Some((n, t))
        })
        .collect();
    files.sort();
    files
}

/// Имя и лицензия по имени файла из LICENSES/ сборки (libvpx-LICENSE, dav1d-COPYING…).
fn third_party(file: &str) -> (String, &'static str) {
    let low = file.to_ascii_lowercase();
    let known: [(&str, &str, &str); 4] = [
        ("libvpx", "libvpx", "BSD-3-Clause"),
        ("dav1d", "dav1d", "BSD-2-Clause"),
        ("svt-av1", "SVT-AV1", "BSD-3-Clause-Clear"),
        ("opus", "Opus", "BSD-3-Clause"),
    ];
    let patents = low.contains("patents");
    for (prefix, name, license) in known {
        if low.starts_with(prefix) {
            let n = if patents { format!("{name} (patent grant)") } else { name.to_owned() };
            return (n, license);
        }
    }
    if low.starts_with("license") || low.starts_with("ffmpeg") {
        return ("FFmpeg (license notes)".into(), "LGPL-2.1-or-later");
    }
    // NOTICE.txt: предложение исходников LGPL 2.1 §4 и строка configure (legal.html FFmpeg).
    if low.starts_with("notice") {
        return ("FFmpeg build notice (source offer)".into(), "LGPL-2.1-or-later");
    }
    (file.to_owned(), "see text")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supply::store::VersionMeta;
    use crate::testutil::scratch;

    #[test]
    fn лицензия_yt_dlp_это_лицензия_сборки_которую_мы_запускаем() {
        // Лист yt-dlp — лицензия запускаемой onedir-сборки (GPLv3+, README «Licensing»), с THIRD_PARTY_LICENSES.txt.
        let root = scratch("lic-ytdlp");
        let store = Store::new(&root);
        let dir = store.version_dir(YTDLP, "2026.10.26");
        fs::create_dir_all(dir.join("_internal")).unwrap();
        fs::write(dir.join("yt-dlp_macos"), b"").unwrap();
        // Первые строки настоящего _internal/THIRD_PARTY_LICENSES.txt сборки 2026.10.26
        let third = "THIRD-PARTY LICENSES\n\nThis file aggregates license texts of third-party components included with the yt-dlp PyInstaller-bundled executables.\nyt-dlp itself is licensed under the Unlicense (see LICENSE file).\n";
        fs::write(dir.join("_internal").join("THIRD_PARTY_LICENSES.txt"), third).unwrap();
        let files = [("yt-dlp".to_owned(), "yt-dlp_macos".to_owned())].into_iter().collect();
        store.activate(YTDLP, "2026.10.26", files, VersionMeta::default()).unwrap();
        let lic = licenses(&store);
        let main = lic.iter().find(|l| l.name == "yt-dlp").unwrap();
        assert_eq!(main.license, "GPL-3.0-or-later");
        assert!(main.text.contains("combined work is licensed under GPLv3+"), "{}", &main.text[..200]);
        assert!(
            main.text.contains("This is free and unencumbered software released into the public domain"),
            "код yt-dlp — Unlicense"
        );
        let bundled = lic.iter().find(|l| l.name == "yt-dlp (bundled components)").expect("тексты компонентов сборки");
        assert_eq!(bundled.text, third);
    }

    #[test]
    fn сторонние_лицензии_по_именам_файлов_сборки() {
        assert_eq!(third_party("libvpx-LICENSE"), ("libvpx".into(), "BSD-3-Clause"));
        assert_eq!(third_party("libvpx-PATENTS").0, "libvpx (patent grant)");
        assert_eq!(third_party("dav1d-COPYING"), ("dav1d".into(), "BSD-2-Clause"));
        assert_eq!(third_party("SVT-AV1-LICENSE.md"), ("SVT-AV1".into(), "BSD-3-Clause-Clear"));
        assert_eq!(third_party("opus-COPYING"), ("Opus".into(), "BSD-3-Clause"));
        assert_eq!(third_party("LICENSE.md").0, "FFmpeg (license notes)");
        assert_eq!(third_party("FFmpeg-LICENSE.md").0, "FFmpeg (license notes)");
        assert_eq!(third_party("NOTICE.txt"), ("FFmpeg build notice (source offer)".into(), "LGPL-2.1-or-later"));
        assert_eq!(third_party("SVT-AV1-PATENTS.md").0, "SVT-AV1 (patent grant)");
    }

    #[test]
    fn лицензия_lgpl3_сборки_btbn_показывается_текстом_v3() {
        // Раскладка BtbN win64 lgpl-shared: одна верхняя папка с LICENSE.txt (LGPLv3) и bin/, LICENSES/ нет.
        let root = scratch("lic3");
        let store = Store::new(&root);
        let v = "9.0.2-btbn20261019";
        let top = store.version_dir("ffmpeg", v).join("ffmpeg-n9.0.2-28-g669f5ab083-win64-lgpl-shared-9.0");
        fs::create_dir_all(top.join("bin")).unwrap();
        fs::write(top.join("bin/ffmpeg.exe"), "x").unwrap();
        fs::write(top.join("bin/ffprobe.exe"), "x").unwrap();
        fs::write(top.join("LICENSE.txt"), FFMPEG_LGPL3).unwrap();
        let files: std::collections::BTreeMap<String, String> = [
            ("ffmpeg".to_owned(), "ffmpeg-n9.0.2-28-g669f5ab083-win64-lgpl-shared-9.0/bin/ffmpeg.exe".to_owned()),
            ("ffprobe".to_owned(), "ffmpeg-n9.0.2-28-g669f5ab083-win64-lgpl-shared-9.0/bin/ffprobe.exe".to_owned()),
        ]
        .into_iter()
        .collect();
        let meta = VersionMeta {
            license: Some("LGPL-3.0-or-later".into()),
            source: Some("https://github.com/FFmpeg/FFmpeg/commit/669f5ab083".into()),
            reports: Some("n9.0.2-28-g669f5ab083-20261019".into()),
        };
        store.activate("ffmpeg", v, files, meta).unwrap();
        let lic = licenses(&store);
        assert_eq!(lic[0].name, "FFmpeg");
        assert_eq!(lic[0].license, "LGPL-3.0-or-later");
        assert!(lic[0].text.contains("Version 3, 29 June 2007"), "{}", &lic[0].text[..200]);
        assert!(!lic[0].text.contains("Version 2.1"));
        // LICENSE.txt не пережил распаковку — встроенный v3, а не v2.1
        fs::remove_file(top.join("LICENSE.txt")).unwrap();
        assert!(licenses(&store)[0].text.contains("Version 3, 29 June 2007"));
        // Своя сборка LGPL 2.1 — по-прежнему текст 2.1
        assert!(FFMPEG_LGPL.contains("Version 2.1, February 1999") && is_lgpl3(FFMPEG_LGPL3) && !is_lgpl3(FFMPEG_LGPL));
    }
}
