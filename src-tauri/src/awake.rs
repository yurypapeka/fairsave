//! Компьютер не засыпает, пока идёт задание: сон оборвал бы скачивание. Экран гаснет как обычно, а закрытая крышка
//! усыпляет всё равно.

use std::sync::mpsc;

/// Просьба не засыпать: действует, пока жива.
pub struct Awake {
    _alive: mpsc::Sender<()>,
}

/// Просьбу держит отдельный поток: на Windows она привязана к потоку, а задание кочует между потоками tokio.
pub fn keep_awake() -> Awake {
    let (alive, dropped) = mpsc::channel::<()>();
    let hold = move || {
        platform::hold(|| {
            let _ = dropped.recv();
        })
    };
    let _ = std::thread::Builder::new().name("awake".into()).spawn(hold);
    Awake { _alive: alive }
}

#[cfg(target_os = "macos")]
mod platform {
    use objc2_foundation::{ns_string, NSActivityOptions, NSProcessInfo};

    pub fn hold(until: impl FnOnce()) {
        let info = NSProcessInfo::processInfo();
        // UserInitiated выключает и App Nap
        let activity =
            info.beginActivityWithOptions_reason(NSActivityOptions::UserInitiated, ns_string!("Downloading"));
        until();
        // SAFETY: activity выдал этот же NSProcessInfo
        unsafe { info.endActivity(&activity) };
    }
}

#[cfg(windows)]
mod platform {
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_CONTINUOUS: u32 = 0x8000_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    pub fn hold(until: impl FnOnce()) {
        // SAFETY: аргумент — только флаги
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        until();
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    pub fn hold(until: impl FnOnce()) {
        until();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn система_видит_просьбу_пока_она_жива() {
        let listed = || {
            let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
            let me = format!("pid {}(", std::process::id());
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|l| l.contains(&me) && l.contains("PreventUserIdleSystemSleep"))
        };
        let until = |want: bool| {
            (0..40).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                listed() == want
            })
        };
        let awake = keep_awake();
        assert!(until(true), "просьбы нет в pmset -g assertions");
        drop(awake);
        assert!(until(false), "просьба пережила задание");
    }
}
