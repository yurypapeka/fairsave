//! Готовый файл — в папку сохранения под свободным именем. В ней только этот модуль и создаёт
//! файлы: сначала `.<id>.fairsave-part`, потом — переименование в настоящее имя.

use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use super::{Finish, Job};
use crate::extract::Failure;
use crate::files::rename;
use crate::proc::Cancel;

/// Свободное имя в папке: `<stem>`, иначе `<stem> (2)`, `(3)`… Занято, если есть любой `<stem>.*`.
pub fn unique_stem(dir: &Path, stem: &str) -> String {
    Taken::read(dir).free(stem)
}

/// Имена в папке — как их сравнивают сами диски: без регистра и в NFC (ExFAT и HFS+ отдают «й» и
/// «ё» разложенными).
struct Taken(Vec<String>);

impl Taken {
    fn read(dir: &Path) -> Self {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        Self(entries.map(|e| folded(&e.file_name().to_string_lossy())).collect())
    }

    fn has(&self, stem: &str) -> bool {
        let prefix = format!("{}.", folded(stem));
        self.0.iter().any(|name| name.starts_with(&prefix))
    }

    fn free(&self, stem: &str) -> String {
        let numbered = (2u32..).map(|n| format!("{stem} ({n})"));
        std::iter::once(stem.to_owned()).chain(numbered).find(|s| !self.has(s)).unwrap_or_else(|| stem.to_owned())
    }
}

/// По буквам, а не `str::to_lowercase`: та пишет Σ на конце слова иначе, и «Σ» не совпала бы с «Σ.mp4».
fn folded(name: &str) -> String {
    let lower: String = name.chars().flat_map(char::to_lowercase).collect();
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(&lower).into_owned()
}

/// Имя недописанного файла задания в папке сохранения.
fn part_name(id: &str) -> String {
    format!(".{id}.fairsave-part")
}

/// Метка в папке задания: где лежит недописанный файл.
const MOVING: &str = "moving";

/// Перенести готовый файл в папку сохранения. На другой диск — копированием, его можно отменить.
pub(super) fn place(job: &Job, file: &Path, cancel: &Cancel) -> Result<PathBuf, Finish> {
    let part = job.out_dir.join(part_name(&job.id));
    let placed = bring(job, file, &part, cancel).and_then(|()| {
        let ext = file.extension().unwrap_or_default().to_string_lossy();
        rename_to_free(&part, &job.out_dir, &job.stem, &ext)
    });
    placed.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        if cancel.is_cancelled() {
            return Finish::Cancelled;
        }
        let failure = match e.kind() {
            // FileTooLarge — предел FAT32 в 4 ГБ: помогает тоже только другой диск
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => {
                Failure::NoDiskSpace { in_output: true }
            }
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Failure::FolderNotWritable,
            ErrorKind::NotFound | ErrorKind::NotADirectory if !job.out_dir.is_dir() => Failure::FolderMissing,
            _ => Failure::LocalError { detail: format!("can't move the file to the folder: {e}") },
        };
        Finish::failed(failure, format!("can't save to {}: {e}", job.out_dir.display()))
    })
}

/// Файл — в папку сохранения под временным именем. Метка — до первого байта: при выходе посреди
/// копирования по ней убирают недописанное ([`remove_job`]).
fn bring(job: &Job, file: &Path, part: &Path, cancel: &Cancel) -> io::Result<()> {
    std::fs::write(job.dir().join(MOVING), part.to_string_lossy().as_bytes())?;
    match rename(file, part) {
        Err(e) if e.kind() == ErrorKind::CrossesDevices => copy_cancellable(file, part, cancel),
        other => other,
    }
}

/// Дать файлу первое свободное имя. Имя занимает пустышка (create_new), rename ложится поверх неё:
/// чужой файл, появившийся в последний миг, не затирается.
fn rename_to_free(part: &Path, dir: &Path, stem: &str, ext: &str) -> io::Result<PathBuf> {
    let mut taken = Taken::read(dir);
    loop {
        let name = format!("{}.{ext}", taken.free(stem));
        let target = dir.join(&name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(placeholder) => drop(placeholder),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                taken.0.push(folded(&name));
                continue;
            }
            Err(e) => return Err(e),
        }
        return match rename(part, &target) {
            Ok(()) => Ok(target),
            Err(e) => {
                let _ = std::fs::remove_file(&target);
                Err(e)
            }
        };
    }
}

/// Копия кусками по 8 МиБ с проверкой отмены: 3 ГБ на NAS — минуты.
fn copy_cancellable(from: &Path, to: &Path, cancel: &Cancel) -> io::Result<()> {
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut buf = vec![0u8; 8 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        match src.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => dst.write_all(&buf[..n])?,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    flush(&dst)
}

/// «Сохранено» значит «на диске»: внешний диск после него отключают. Отказ — только если записать не
/// удалось: сбрасывать кэш умеет не каждый том.
fn flush(file: &std::fs::File) -> io::Result<()> {
    let flushed = file.sync_all();
    // Сетевые тома не знают F_FULLFSYNC (WebDAV — ENOTTY, SMB — ENOTSUP), а WebDAV и отдаёт файл
    // серверу только по fsync
    #[cfg(target_os = "macos")]
    let flushed = flushed.or_else(|_| {
        use std::os::fd::AsRawFd;
        // SAFETY: дескриптор открыт, пока жив file
        match unsafe { libc::fsync(file.as_raw_fd()) } {
            0 => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    });
    flushed.or_else(|e| if write_failed(&e) { Err(e) } else { Ok(()) })
}

fn write_failed(e: &io::Error) -> bool {
    #[cfg(unix)]
    if e.raw_os_error() == Some(libc::EIO) {
        return true;
    }
    matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge)
}

/// Убрать всё задание `id`: папку в кэше и недописанный файл в папке сохранения.
/// true — папка не удалилась (Windows: убитый процесс ещё держит файл открытым).
pub fn remove_job(jobs: &Path, id: &str) -> bool {
    let dir = jobs.join(id);
    if let Ok(part) = std::fs::read_to_string(dir.join(MOVING)) {
        let part = PathBuf::from(part);
        if part.file_name().is_some_and(|n| n == part_name(id).as_str()) {
            let _ = std::fs::remove_file(part);
        }
    }
    dir.exists() && std::fs::remove_dir_all(&dir).is_err()
}

pub(super) fn file_size(p: &Path) -> u64 {
    std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{scratch, TempDir};

    /// Задание `j1` с готовым файлом `media.mp4` в папке задания.
    fn finished(root: &TempDir, stem: &str) -> (Job, PathBuf) {
        let job = Job::new("j1", "https://example.com/v", root.join("out"), stem, root.join("jobs"));
        std::fs::create_dir_all(&job.out_dir).unwrap();
        std::fs::create_dir_all(job.dir()).unwrap();
        let file = job.dir().join("media.mp4");
        std::fs::write(&file, b"whole").unwrap();
        (job, file)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<_> =
            std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn имя_занято_если_есть_любой_файл_с_этим_началом() {
        let root = scratch("unique");
        let dir = &root;
        let stem = "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ]";
        assert_eq!(unique_stem(dir, stem), stem);
        std::fs::write(dir.join(format!("{stem}.webm")), b"x").unwrap();
        assert_eq!(unique_stem(dir, stem), format!("{stem} (2)"));
        std::fs::write(dir.join(format!("{stem} (2).mkv")), b"x").unwrap();
        assert_eq!(unique_stem(dir, stem), format!("{stem} (3)"));
        // Регистр не различается, как в APFS: заняты и «.webm», и « (2).mkv»
        assert_eq!(unique_stem(dir, &stem.to_uppercase()), format!("{} (3)", stem.to_uppercase()));
    }

    /// ExFAT и HFS+ отдают имена разложенными: «й» — это «и» и U+0306.
    #[test]
    fn занятое_имя_узнаётся_в_любой_нормальной_форме() {
        let nfd = Taken(vec![folded("Чужои\u{306} ё\u{301}.mp4")]);
        assert_eq!(nfd.free("Чужой ё\u{301}"), "Чужой ё\u{301} (2)");
        assert_eq!(nfd.free("Чужой е"), "Чужой е");
        // Σ на конце слова в нижнем регистре — «ς», а перед расширением — «σ»
        let sigma = Taken(vec![folded("ΟΔΟΣ.mp4")]);
        assert_eq!(sigma.free("ΟΔΟΣ"), "ΟΔΟΣ (2)");
        assert_eq!(sigma.free("οδοσ"), "οδοσ (2)");
    }

    #[test]
    fn готовый_файл_ложится_под_свободным_именем() {
        let root = scratch("place");
        let (job, file) = finished(&root, "clip");
        std::fs::write(job.out_dir.join("clip.mp4"), "чужой".as_bytes()).unwrap();
        std::fs::write(job.out_dir.join("clip (2).txt"), "чужой".as_bytes()).unwrap();
        let target = place(&job, &file, &Cancel::new()).unwrap();
        assert_eq!(target, job.out_dir.join("clip (3).mp4"));
        assert_eq!(std::fs::read(&target).unwrap(), b"whole");
        assert_eq!(std::fs::read(job.out_dir.join("clip.mp4")).unwrap(), "чужой".as_bytes());
        assert_eq!(names(&job.out_dir), ["clip (2).txt", "clip (3).mp4", "clip.mp4"]);
        assert!(!file.exists());
    }

    /// Имя заняли между чтением папки и переносом: список имён о нём не знает, create_new — знает.
    #[test]
    fn имя_занятое_в_последний_миг_не_затирается() {
        let root = scratch("place-race");
        let (job, file) = finished(&root, "clip");
        let dir = &job.out_dir;
        // Имя, которое Taken не считает занятым, но на диске оно есть: сломанная ссылка
        #[cfg(unix)]
        std::os::unix::fs::symlink("/nonexistent", dir.join("clip.mp4")).unwrap();
        let mut taken = Taken::read(dir);
        taken.0.clear();
        assert_eq!(taken.free("clip"), "clip");
        let target = rename_to_free(&file, dir, "clip", "mp4").unwrap();
        #[cfg(unix)]
        {
            assert_eq!(target, dir.join("clip (2).mp4"));
            assert!(dir.join("clip.mp4").is_symlink(), "ссылка осталась ссылкой, а не нашим файлом");
        }
        assert_eq!(std::fs::read(target).unwrap(), b"whole");
    }

    #[test]
    fn копия_на_другой_диск_отменяется_и_не_трогает_чужое() {
        let root = scratch("copy");
        let (job, file) = finished(&root, "clip");
        let part = job.out_dir.join("part");
        copy_cancellable(&file, &part, &Cancel::new()).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), b"whole");
        assert_eq!(
            copy_cancellable(&file, &part, &Cancel::new()).unwrap_err().kind(),
            ErrorKind::AlreadyExists,
            "существующий файл не перезаписывается"
        );
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(place(&job, &file, &cancel).is_ok(), "переименование — мгновенно, отменять нечего");
        assert!(copy_cancellable(&part, &job.out_dir.join("other"), &cancel).is_err());
    }

    /// На сетевом диске sync_all отказывает всегда, и готовый файл удалялся. `/dev/null` — так же.
    #[cfg(target_os = "macos")]
    #[test]
    fn том_без_сброса_кэша_не_отказ() {
        let null = std::fs::File::create("/dev/null").unwrap();
        assert!(null.sync_all().is_err());
        assert!(flush(&null).is_ok());
        for (errno, fatal) in [
            (libc::EIO, true),
            (libc::ENOSPC, true),
            (libc::EDQUOT, true),
            (libc::ENOTTY, false),
            (libc::ENOTSUP, false),
            (libc::EINVAL, false),
        ] {
            assert_eq!(write_failed(&io::Error::from_raw_os_error(errno)), fatal, "errno {errno}");
        }
    }

    #[test]
    fn папка_пропала_или_закрыта_для_записи() {
        let root = scratch("place-fail");
        let (mut job, file) = finished(&root, "clip");
        let failure = |job: &Job| match place(job, &file, &Cancel::new()) {
            Err(Finish::Failed { failure, .. }) => failure,
            other => panic!("{other:?}"),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&job.out_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            assert_eq!(failure(&job), Failure::FolderNotWritable);
            std::fs::set_permissions(&job.out_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        job.out_dir = root.join("unplugged");
        assert_eq!(failure(&job), Failure::FolderMissing);
        assert!(file.exists(), "готовый файл ещё в папке задания");
    }

    /// Выход посреди копирования на внешний диск: поток задания уборку не успевает.
    #[test]
    fn уборка_задания_забирает_и_недописанный_файл() {
        let root = scratch("remove-job");
        let (job, _) = finished(&root, "clip");
        let part = job.out_dir.join(part_name("j1"));
        std::fs::write(&part, b"181 of 472 MB").unwrap();
        std::fs::write(job.dir().join(MOVING), part.to_string_lossy().as_bytes()).unwrap();
        assert!(!remove_job(&job.jobs_dir, "j1"));
        assert!(!part.exists() && !job.dir().exists());

        // Метка с чужим именем (битый кэш) ничего вне папки задания не удаляет
        let victim = job.out_dir.join("Отпуск.mp4");
        std::fs::write(&victim, b"x").unwrap();
        std::fs::create_dir_all(job.dir()).unwrap();
        std::fs::write(job.dir().join(MOVING), victim.to_string_lossy().as_bytes()).unwrap();
        assert!(!remove_job(&job.jobs_dir, "j1"));
        assert!(victim.exists() && !job.dir().exists());
        assert!(!remove_job(&job.jobs_dir, "нет такого"));
    }
}
