//! Свободное место на диске папки — для проверки перед скачиванием (engine::plan).
//!
//! На macOS — «доступно для важного» (volumeAvailableCapacityForImportantUsage): оно включает
//! место, которое система освобождает сама (кэши, снимки Time Machine); statfs его не видит.

use std::path::Path;

/// Сколько байт можно записать на диск, где лежит `path` (или ближайшая существующая
/// папка над ним: папки задания ещё нет). None — узнать не удалось, тогда не проверяем.
pub fn available(path: &Path) -> Option<u64> {
    platform::available(existing(path)?)
}

/// На одном ли диске две папки. Перенос внутри диска — переименование, места не требует.
pub fn same_volume(a: &Path, b: &Path) -> Option<bool> {
    platform::same_volume(existing(a)?, existing(b)?)
}

fn existing(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.exists())
}

#[cfg(unix)]
mod unix {
    use std::path::Path;

    pub fn same_volume(a: &Path, b: &Path) -> Option<bool> {
        use std::os::unix::fs::MetadataExt;
        Some(std::fs::metadata(a).ok()?.dev() == std::fs::metadata(b).ok()?.dev())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::path::Path;

    pub use super::unix::same_volume;

    pub fn available(dir: &Path) -> Option<u64> {
        let st = statfs(dir)?;
        // У служебных томов «для важного» бывает 0 (Recovery) — не строже statfs
        measured(st.f_blocks, st.f_bavail, st.f_bsize).map(|free| free.max(important_available(dir).unwrap_or(0)))
    }

    /// Том без размера (WebDAV) места не считает: ноль у него — «неизвестно», а не «полон».
    pub(super) fn measured(blocks: u64, free: u64, block: u32) -> Option<u64> {
        (blocks > 0).then(|| free.saturating_mul(u64::from(block)))
    }

    fn statfs(dir: &Path) -> Option<libc::statfs> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: path — строка с нулём на конце; st — память под ответ, нули для неё допустимы
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        (unsafe { libc::statfs(path.as_ptr(), &mut st) } == 0).then_some(st)
    }

    pub(super) fn important_available(dir: &Path) -> Option<u64> {
        use objc2::rc::{autoreleasepool, Retained};
        use objc2::runtime::AnyObject;
        use objc2_foundation::{NSNumber, NSString, NSURLVolumeAvailableCapacityForImportantUsageKey, NSURL};
        let path = dir.to_str()?;
        // Вызывается из потока движка, а не главного: свой пул, чтобы ничего не копилось
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            let mut value: Option<Retained<AnyObject>> = None;
            // SAFETY: ключ — константа Foundation; по этому ключу NSURL отдаёт NSNumber,
            // и тип проверяет downcast ниже
            unsafe { url.getResourceValue_forKey_error(&mut value, NSURLVolumeAvailableCapacityForImportantUsageKey) }
                .ok()?;
            let number = value?.downcast::<NSNumber>().ok()?;
            u64::try_from(number.longLongValue()).ok()
        })
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use std::path::Path;

    pub use super::unix::same_volume;

    pub fn available(dir: &Path) -> Option<u64> {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: как у statfs выше
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
            return None;
        }
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, caller: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn GetVolumePathNameW(path: *const u16, volume: *mut u16, len: u32) -> i32;
    }

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// Свободное для этого пользователя (с учётом квот), а не всего на диске.
    pub fn available(dir: &Path) -> Option<u64> {
        let dir = wide(dir);
        let mut caller = 0u64;
        // SAFETY: dir — строка с нулём на конце; необязательные ответы — null
        let ok = unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut caller, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(caller)
    }

    /// Точка монтирования тома («C:\», «D:\», «\\server\share\»).
    fn volume(p: &Path) -> Option<String> {
        let p = wide(p);
        let mut buf = vec![0u16; 1024];
        // SAFETY: p — строка с нулём на конце; buf — 1024 знака, длина передана
        let ok = unsafe { GetVolumePathNameW(p.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]).to_lowercase())
    }

    pub fn same_volume(a: &Path, b: &Path) -> Option<bool> {
        Some(volume(a)? == volume(b)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn место_есть_и_папки_задания_ещё_нет() {
        let dir = std::env::temp_dir();
        let free = available(&dir).expect("свободное место временной папки");
        assert!(free > 0);
        // Папки задания до запуска нет — считаем по ближайшей существующей над ней
        let missing = dir.join("fairsave-no-such-dir").join("jobs");
        assert_eq!(same_volume(&dir, &missing), Some(true));
        assert!(available(&missing).is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn на_macos_есть_значение_для_важного() {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap();
        assert!(platform::important_available(&home).is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn том_без_размера_не_полон() {
        assert_eq!(platform::measured(0, 0, 512), None);
        assert_eq!(platform::measured(1000, 0, 4096), Some(0));
        assert_eq!(platform::measured(1000, 10, 4096), Some(40_960));
    }
}
