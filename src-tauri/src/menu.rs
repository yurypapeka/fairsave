//! Меню macOS на языке окна; названия — как у самой macOS (MainMenu.loctable из SwiftUI). Пункты, которые macOS
//! добавляет сама, идут на языке системы, если он есть в CFBundleLocalizations (Info.plist).

use tauri::{menu::MenuEvent, AppHandle, Emitter, Runtime};

use crate::settings::Lang;

/// Окну: открыть лист настроек — "settings", "about" или "check" (и сразу проверить обновления)
pub const MENU_EVENT: &str = "menu://open";

pub fn set_language<R: Runtime>(app: &AppHandle<R>, lang: Lang) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    app.set_menu(mac::build(app, lang)?)?;
    #[cfg(not(target_os = "macos"))]
    let _ = (app, lang);
    Ok(())
}

pub fn on_event(app: &AppHandle, event: &MenuEvent) {
    let target = match event.id().as_ref() {
        "about" => "about",
        "settings" => "settings",
        "check" => "check",
        _ => return,
    };
    // Окно в Dock: лист открылся бы невидимым
    crate::show_window(app);
    let _ = app.emit(MENU_EVENT, target);
}

/// Меню поля и выделенного текста на Windows — от Edge, с «Import passwords» и «More tools»: оставить в нём только правку.
#[cfg(windows)]
pub fn trim_text_menu(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    // Не вышло (старый WebView2) — меню остаётся как есть
    window.with_webview(|webview| {
        let _ = edge::keep_editing(&webview.controller());
    })
}

#[cfg(windows)]
mod edge {
    use webview2_com::{
        take_pwstr, ContextMenuRequestedEventHandler,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2ContextMenuItemCollection, ICoreWebView2Controller, ICoreWebView2_11,
        },
    };
    use windows_core::{Interface, Result, PWSTR};

    /// Имена пунктов у WebView2 — английские при любом языке системы
    const EDITING: [&str; 6] = ["undo", "redo", "cut", "copy", "paste", "selectAll"];

    pub fn keep_editing(controller: &ICoreWebView2Controller) -> Result<()> {
        let on_menu = ContextMenuRequestedEventHandler::create(Box::new(|_, args| match args {
            // SAFETY: args живёт до конца обработчика
            Some(args) => remove_the_rest(&unsafe { args.MenuItems()? }),
            None => Ok(()),
        }));
        // SAFETY: controller отдал Tauri, вызов — на его потоке (with_webview)
        unsafe {
            let page: ICoreWebView2_11 = controller.CoreWebView2()?.cast()?;
            page.add_ContextMenuRequested(&on_menu, &mut 0)
        }
    }

    fn remove_the_rest(items: &ICoreWebView2ContextMenuItemCollection) -> Result<()> {
        let mut count = 0;
        // SAFETY: индексы — в пределах Count, строку имени освобождает take_pwstr
        unsafe {
            items.Count(&mut count)?;
            for i in (0..count).rev() {
                let mut name = PWSTR::null();
                items.GetValueAtIndex(i)?.Name(&mut name)?;
                let name = take_pwstr(name);
                eprintln!("[tmp-menu] {name}");
                if !EDITING.contains(&name.as_str()) {
                    items.RemoveValueAtIndex(i)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use tauri::{
        menu::{Menu, MenuItem, PredefinedMenuItem as P, Submenu, WINDOW_SUBMENU_ID},
        AppHandle, Runtime,
    };

    use crate::settings::Lang;

    /// {} — имя приложения
    struct Titles {
        about: &'static str,
        check: &'static str,
        settings: &'static str,
        services: &'static str,
        hide: &'static str,
        hide_others: &'static str,
        show_all: &'static str,
        quit: &'static str,
        edit: &'static str,
        undo: &'static str,
        redo: &'static str,
        cut: &'static str,
        copy: &'static str,
        paste: &'static str,
        select_all: &'static str,
        window: &'static str,
        minimize: &'static str,
        zoom: &'static str,
        close: &'static str,
    }

    const EN: Titles = Titles {
        about: "About {}",
        check: "Check for Updates…",
        settings: "Settings…",
        services: "Services",
        hide: "Hide {}",
        hide_others: "Hide Others",
        show_all: "Show All",
        quit: "Quit {}",
        edit: "Edit",
        undo: "Undo",
        redo: "Redo",
        cut: "Cut",
        copy: "Copy",
        paste: "Paste",
        select_all: "Select All",
        window: "Window",
        minimize: "Minimize",
        zoom: "Zoom",
        close: "Close Window",
    };

    const RU: Titles = Titles {
        about: "О\u{a0}приложении «{}»",
        check: "Проверить обновления…",
        settings: "Настройки…",
        services: "Службы",
        hide: "Скрыть {}",
        hide_others: "Скрыть остальные",
        show_all: "Показать все",
        quit: "Завершить {}",
        edit: "Правка",
        undo: "Отменить",
        redo: "Повторить",
        cut: "Вырезать",
        copy: "Скопировать",
        paste: "Вставить",
        select_all: "Выбрать все",
        window: "Окно",
        minimize: "Убрать в\u{a0}Dock",
        zoom: "Изменить масштаб",
        close: "Закрыть окно",
    };

    pub fn build<R: Runtime>(app: &AppHandle<R>, lang: Lang) -> tauri::Result<Menu<R>> {
        let t = match lang {
            Lang::En => &EN,
            Lang::Ru => &RU,
        };
        let name = app.package_info().name.clone();
        let named = |s: &str| s.replace("{}", &name);
        let app_menu = Submenu::with_items(
            app,
            &name,
            true,
            &[
                &MenuItem::with_id(app, "about", named(t.about), true, None::<&str>)?,
                &MenuItem::with_id(app, "check", t.check, true, None::<&str>)?,
                &P::separator(app)?,
                &MenuItem::with_id(app, "settings", t.settings, true, Some("CmdOrCtrl+,"))?,
                &P::separator(app)?,
                &P::services(app, Some(t.services))?,
                &P::separator(app)?,
                &P::hide(app, Some(named(t.hide).as_str()))?,
                &P::hide_others(app, Some(t.hide_others))?,
                &P::show_all(app, Some(t.show_all))?,
                &P::separator(app)?,
                &P::quit(app, Some(named(t.quit).as_str()))?,
            ],
        )?;
        // Без «Правки» WKWebView не знает ⌘C, ⌘V, ⌘X, ⌘A и ⌘Z
        let edit = Submenu::with_items(
            app,
            t.edit,
            true,
            &[
                &P::undo(app, Some(t.undo))?,
                &P::redo(app, Some(t.redo))?,
                &P::separator(app)?,
                &P::cut(app, Some(t.cut))?,
                &P::copy(app, Some(t.copy))?,
                &P::paste(app, Some(t.paste))?,
                &P::select_all(app, Some(t.select_all))?,
            ],
        )?;
        // WINDOW_SUBMENU_ID: macOS дополнит это меню списком окон и раскладкой
        let window = Submenu::with_id_and_items(
            app,
            WINDOW_SUBMENU_ID,
            t.window,
            true,
            &[
                &P::minimize(app, Some(t.minimize))?,
                &P::maximize(app, Some(t.zoom))?,
                &P::separator(app)?,
                &P::close_window(app, Some(t.close))?,
            ],
        )?;
        Menu::with_items(app, &[&app_menu, &edit, &window])
    }
}
