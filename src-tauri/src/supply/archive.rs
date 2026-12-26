//! Распаковка внутри процесса. Никогда не /usr/bin/tar: он вешает com.apple.quarantine на каждый файл, и
//! Gatekeeper отверг бы ad-hoc-подписанный ffmpeg. Пути наружу и ссылки — отказ, размер — не больше заявленного
//! (бомба обрывается на ходу).

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("zip: {0}")]
    Zip(zip::result::ZipError),
    #[error("unsafe path in archive: {0:?}")]
    UnsafePath(String),
    #[error("not a plain file in archive: {0}")]
    Link(String),
    #[error("unpacked size exceeds {0} bytes")]
    TooBig(u64),
}

impl From<zip::result::ZipError> for UnpackError {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => Self::Io(e),
            e => Self::Zip(e),
        }
    }
}

/// Каталог распаковки: только новые файлы внутри него и общий потолок.
struct Sink<'a> {
    into: &'a Path,
    max: u64,
    left: u64,
    files: Vec<String>,
}

impl<'a> Sink<'a> {
    fn new(into: &'a Path, max: u64) -> io::Result<Self> {
        fs::create_dir_all(into)?;
        Ok(Self { into, max, left: max, files: Vec::new() })
    }

    /// `rel` — только обычные части пути: проверил тот, кто читает архив.
    fn write(&mut self, rel: &Path, mode: Option<u32>, r: &mut impl Read) -> Result<(), UnpackError> {
        let out = self.into.join(rel);
        if let Some(p) = out.parent() {
            fs::create_dir_all(p)?;
        }
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&out)?;
        let n = io::copy(&mut r.take(self.left + 1), &mut file)?;
        self.left = self.left.checked_sub(n).ok_or(UnpackError::TooBig(self.max))?;
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            // Только rwx владельца и r-x остальных: setuid и запись группе не нужны никому.
            file.set_permissions(fs::Permissions::from_mode(mode & 0o755))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        to_disk(&file)?;
        let parts: Option<Vec<&str>> = rel.iter().map(|p| p.to_str()).collect();
        let parts = parts.ok_or_else(|| UnpackError::UnsafePath(rel.display().to_string()))?;
        self.files.push(parts.join("/"));
        Ok(())
    }
}

/// Данные — на диск до записи state.json: иначе после пропажи питания активная версия оказалась бы из нулей.
/// На macOS — простой fsync: `sync_all` (F_FULLFSYNC) сбрасывал бы кэш диска на каждом из 134 файлов yt-dlp, а его
/// сбросит один раз запись state.json.
fn to_disk(file: &fs::File) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        // SAFETY: дескриптор открыт и принадлежит `file`
        if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    file.sync_all()
}

/// Распаковать zip; ответ — пути файлов внутри `into`, через «/».
pub fn unzip(r: impl Read + io::Seek, into: &Path, max: u64) -> Result<Vec<String>, UnpackError> {
    let mut zip = zip::ZipArchive::new(r)?;
    let mut sink = Sink::new(into, max)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let raw = || String::from_utf8_lossy(entry.name_raw()).into_owned();
        let Some(rel) = entry.enclosed_name().filter(|p| is_plain(p)) else {
            return Err(UnpackError::UnsafePath(raw()));
        };
        if entry.is_symlink() {
            return Err(UnpackError::Link(raw()));
        }
        if !entry.is_dir() {
            let mode = entry.unix_mode();
            sink.write(&rel, mode, &mut entry)?;
        }
    }
    Ok(sink.files)
}

pub fn gunzip(gz: &[u8], max: u64) -> Result<Vec<u8>, UnpackError> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(gz).take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(UnpackError::TooBig(max));
    }
    Ok(out)
}

/// Распаковать tar; `place` говорит, куда положить запись, `None` — пропустить.
pub fn untar(
    tar: &[u8],
    into: &Path,
    max: u64,
    place: impl Fn(&Path) -> Option<PathBuf>,
) -> Result<Vec<String>, UnpackError> {
    let mut archive = tar::Archive::new(tar);
    let mut sink = Sink::new(into, max)?;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let kind = entry.header().entry_type();
        // Архивы GitHub начинаются с pax_global_header (номер коммита)
        if kind.is_pax_global_extensions() || kind.is_dir() {
            continue;
        }
        let path = entry.path()?.into_owned();
        let Some(rel) = place(&path) else { continue };
        if !is_plain(&rel) {
            return Err(UnpackError::UnsafePath(path.display().to_string()));
        }
        if !kind.is_file() {
            return Err(UnpackError::Link(path.display().to_string()));
        }
        let mode = entry.header().mode().ok();
        sink.write(&rel, mode, &mut entry)?;
    }
    Ok(sink.files)
}

/// Путь остаётся внутри каталога: ни «..», ни корня, ни диска Windows.
fn is_plain(p: &Path) -> bool {
    !p.as_os_str().is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{scratch, zip_of};

    #[test]
    fn zip_без_обхода_ссылок_и_бомб() {
        let root = scratch("archive-zip");
        let open = |bytes: Vec<u8>| io::Cursor::new(bytes);
        let out = root.join("ok");
        let ok = zip_of(&[("bin/ffmpeg", b"#!/bin/sh\n"), ("LICENSES/COPYING.LGPLv2.1", b"GNU LESSER")]);
        assert_eq!(unzip(open(ok), &out, 20).unwrap(), ["bin/ffmpeg", "LICENSES/COPYING.LGPLv2.1"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(out.join("bin/ffmpeg")).unwrap().permissions().mode() & 0o777, 0o755);
        }

        let slip = zip_of(&[("../../evil", b"x")]);
        assert!(matches!(unzip(open(slip), &root.join("slip/a"), 1000), Err(UnpackError::UnsafePath(_))));
        assert!(!root.join("evil").exists());

        let bomb = zip_of(&[("big", &[0u8; 100_000])]);
        assert!(matches!(unzip(open(bomb), &root.join("bomb"), 50_000), Err(UnpackError::TooBig(50_000))));

        let mut link = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        link.add_symlink("bin/ffmpeg", "/bin/sh", zip::write::SimpleFileOptions::default()).unwrap();
        let link = link.finish().unwrap().into_inner();
        assert!(matches!(unzip(open(link), &root.join("link"), 1000), Err(UnpackError::Link(_))));

        assert!(matches!(unzip(open(b"<html>".to_vec()), &root.join("html"), 1000), Err(UnpackError::Zip(_))));
    }

    /// Запись tar: вид, путь, содержимое. Путь пишется в заголовок как есть: `Builder` отверг бы «..» сам.
    fn tar_of(entries: &[(tar::EntryType, &str, &[u8])]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for (kind, path, data) in entries {
            let mut h = tar::Header::new_ustar();
            h.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            h.set_entry_type(*kind);
            h.set_size(data.len() as u64);
            h.set_mode(0o4777);
            h.set_cksum();
            b.append(&h, *data).unwrap();
        }
        b.into_inner().unwrap()
    }

    #[test]
    fn tar_из_выпуска_github() {
        use tar::EntryType as T;
        let root = scratch("archive-tar");
        let server = |p: &Path| {
            let inner: PathBuf = p.components().skip(1).collect();
            inner.starts_with("server").then_some(inner)
        };
        let archive = tar_of(&[
            (T::XGlobalHeader, "pax_global_header", b"52 comment=0123456789abcdef0123456789abcdef01234567\n"),
            (T::Directory, "pot-2.0.2/", b""),
            (T::Regular, "pot-2.0.2/README.md", b"readme"),
            (T::Regular, "pot-2.0.2/server/src/generate_once.ts", b"code"),
        ]);
        let out = root.join("ok");
        assert_eq!(untar(&archive, &out, 100, server).unwrap(), ["server/src/generate_once.ts"]);
        assert_eq!(fs::read(out.join("server/src/generate_once.ts")).unwrap(), b"code");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(out.join("server/src/generate_once.ts")).unwrap().permissions().mode();
            assert_eq!(mode & 0o7777, 0o755, "без setuid и записи всем");
        }

        let any = |p: &Path| Some(p.to_path_buf());
        let slip = tar_of(&[(T::Regular, "../evil", b"x")]);
        assert!(matches!(untar(&slip, &root.join("slip"), 100, any), Err(UnpackError::UnsafePath(_))));
        assert!(!root.join("evil").exists());
        let link = tar_of(&[(T::Symlink, "server/x", b"")]);
        assert!(matches!(untar(&link, &root.join("link"), 100, any), Err(UnpackError::Link(_))));
        let bomb = tar_of(&[(T::Regular, "big", &[0u8; 5000])]);
        assert!(matches!(untar(&bomb, &root.join("bomb"), 1000, any), Err(UnpackError::TooBig(1000))));
    }

    #[test]
    fn gzip_с_потолком() {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&[7u8; 10_000]).unwrap();
        let gz = e.finish().unwrap();
        assert_eq!(gunzip(&gz, 10_000).unwrap(), [7u8; 10_000]);
        assert!(matches!(gunzip(&gz, 9_999), Err(UnpackError::TooBig(9_999))));
    }
}
