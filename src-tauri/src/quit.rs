//! Вопрос перед выходом, пока идёт скачивание. Закрытие окна — тоже выход: окно одно.
//!
//! На macOS ⌘Q, «Завершить» в Dock и выход из системы спрашивают делегат через applicationShouldTerminate:. tao на
//! него не отвечает, и Tauri узнаёт о таком выходе, когда его уже не остановить, поэтому метод добавляем сами.

use std::sync::Arc;

use tauri::{AppHandle, CloseRequestApi, Manager};

use crate::api::Service;
use crate::settings::{Lang, Settings};

struct Words {
    title: &'static str,
    text: &'static str,
    quit: &'static str,
    stay: &'static str,
}

const EN: Words = Words {
    title: "The download isn't finished",
    text: "If you quit now, you'll have to start over.",
    quit: "Quit",
    stay: "Keep Downloading",
};

const RU: Words = Words {
    title: "Скачивание ещё не закончено",
    text: "Если выйти сейчас, придётся начинать заново.",
    quit: "Выйти",
    stay: "Продолжить скачивание",
};

fn words(app: &AppHandle) -> &'static Words {
    match app.state::<Settings>().language() {
        Lang::En => &EN,
        Lang::Ru => &RU,
    }
}

fn downloading(app: &AppHandle) -> bool {
    app.try_state::<Arc<Service>>().is_some_and(|svc| svc.downloads_running() > 0)
}

pub fn on_close(app: &AppHandle, api: &CloseRequestApi) {
    if downloading(app) {
        api.prevent_close();
        platform::ask_then_quit(app);
    }
}

#[cfg(target_os = "macos")]
pub use platform::install;

#[cfg(target_os = "macos")]
mod platform {
    use std::sync::OnceLock;

    use objc2::ffi::class_addMethod;
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{msg_send, sel, MainThreadMarker};
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationTerminateReply};
    use objc2_foundation::{ns_string, NSString};
    use tauri::AppHandle;

    static APP: OnceLock<AppHandle> = OnceLock::new();

    type ShouldTerminate = extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply;

    pub fn install(app: &AppHandle) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else { return };
        let _ = APP.set(app.clone());
        let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
        // SAFETY: типы метода — как в NSApplicationDelegate: NSUInteger (id, SEL, NSApplication *)
        let added = unsafe {
            class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
                c"Q@:@".as_ptr(),
            )
        };
        debug_assert!(added.as_bool(), "tao сам отвечает на applicationShouldTerminate:");
    }

    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, ns: &NSApplication) -> NSApplicationTerminateReply {
        match APP.get() {
            Some(app) if super::downloading(app) && !confirmed(app, ns) => NSApplicationTerminateReply::TerminateCancel,
            _ => NSApplicationTerminateReply::TerminateNow,
        }
    }

    fn confirmed(app: &AppHandle, ns: &NSApplication) -> bool {
        let words = super::words(app);
        // «Завершить» в Dock, когда впереди другое приложение: вопрос не должен остаться за его окнами
        #[allow(deprecated)] // замена, activate(), есть только с macOS 14
        ns.activateIgnoringOtherApps(true);
        let alert = NSAlert::new(MainThreadMarker::from(ns));
        alert.setMessageText(&NSString::from_str(words.title));
        alert.setInformativeText(&NSString::from_str(words.text));
        alert.addButtonWithTitle(&NSString::from_str(words.quit));
        alert.addButtonWithTitle(&NSString::from_str(words.stay)).setKeyEquivalent(ns_string!("\u{1b}"));
        alert.runModal() == NSAlertFirstButtonReturn
    }

    /// Не сразу, а следующим событием: закрытие приходит изнутри обработчика tao, и вопрос прямо в нём остановил бы
    /// ход скачивания в окне.
    pub fn ask_then_quit(_: &AppHandle) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let ns = NSApplication::sharedApplication(mtm);
        // SAFETY: terminate: принимает один объект, nil допустим
        unsafe {
            let _: () =
                msg_send![&ns, performSelector: sel!(terminate:), withObject: None::<&AnyObject>, afterDelay: 0.0f64];
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::{AppHandle, Manager};
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    /// Alt+F4 доходит до окна и под вопросом.
    static ASKING: AtomicBool = AtomicBool::new(false);

    pub fn ask_then_quit(app: &AppHandle) {
        if ASKING.swap(true, Ordering::SeqCst) {
            return;
        }
        let words = super::words(app);
        let mut dialog = app
            .dialog()
            .message(words.text)
            .title(words.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(words.quit.into(), words.stay.into()));
        if let Some(window) = app.get_webview_window("main") {
            dialog = dialog.parent(&window);
        }
        let app = app.clone();
        dialog.show(move |quit| {
            ASKING.store(false, Ordering::SeqCst);
            if quit {
                app.exit(0);
            }
        });
    }
}
