pub mod api;
pub mod awake;
pub mod convert;
pub mod disk;
pub mod download;
#[cfg(debug_assertions)]
mod e2e;
pub mod engine;
pub mod extract;
pub mod files;
pub mod formats;
pub mod manifest;
pub mod menu;
pub mod proc;
pub mod quit;
pub mod section;
pub mod selfupdate;
pub mod settings;
pub mod siteicon;
pub mod supply;
pub mod system;
#[cfg(test)]
pub(crate) mod testutil;
pub mod tools;
pub mod winsize;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::ipc::Channel as IpcChannel;
use tauri::plugin::TauriPlugin;
use tauri::{App, AppHandle, Emitter, Manager, RunEvent, State, Url, WindowEvent, Wry};
use tauri_plugin_opener::OpenerExt;

use api::{Check, Dirs, DownloadResponse, EngineStatus, ProbeResponse, Service, ENGINE_STATUS_EVENT};
use engine::{DownloadRequest, EngineEvent};
use selfupdate::SelfUpdate;
use settings::Settings;
use supply::{licenses::LicenseInfo, ytdlp::Channel};

// Команды — тонкие обёртки над api::Service (contract.ts, блок «Команды»). Синхронная выполняется в главном потоке,
// поэтому всё, что читает папки, — асинхронно и в spawn_blocking: под запросом доступа TCC (и на сетевой папке)
// open() ждёт, и окно замирало бы. Асинхронные команды с State обязаны возвращать Result.

type Svc<'a> = State<'a, Arc<Service>>;
type AppUpd<'a> = State<'a, Arc<SelfUpdate>>;

async fn off_main<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn engine_status(svc: Svc<'_>) -> EngineStatus {
    svc.status()
}

#[tauri::command]
async fn engine_update(svc: Svc<'_>, channel: Option<Channel>) -> Result<EngineStatus, String> {
    Ok(svc.inner().update(channel).await)
}

/// Проверить манифест сейчас и поставить или обновить нужное (ffmpeg, deno).
#[tauri::command]
async fn tools_sync(svc: Svc<'_>) -> Result<EngineStatus, String> {
    Ok(svc.inner().tools_sync().await)
}

/// Есть ли новая версия приложения; скачивание, если оно началось, ответа не держит.
#[tauri::command]
async fn app_update_check(svc: Svc<'_>, upd: AppUpd<'_>) -> Result<EngineStatus, String> {
    upd.inner().check(Check::Manual).await;
    Ok(svc.status())
}

#[tauri::command]
fn app_update_install(upd: AppUpd<'_>) {
    upd.inner().accept();
}

#[tauri::command]
fn app_update_restart(upd: AppUpd<'_>) {
    upd.inner().restart();
}

#[tauri::command]
fn settings_load(settings: State<'_, Settings>) -> settings::Values {
    settings.all()
}

/// Язык и автообновление действуют сразу: меню и обновление читают их не из окна.
#[tauri::command]
async fn settings_save(app: AppHandle, upd: AppUpd<'_>, values: settings::Values) -> Result<(), String> {
    let settings = app.state::<Settings>();
    let before = settings.language();
    let saved = settings.save(values);
    let now = settings.language();
    if now != before {
        menu::set_language(&app, now).map_err(|e| e.to_string())?;
    }
    upd.inner().set_auto(settings.auto_update());
    saved.map_err(|e| e.to_string())
}

/// Значок сайта ролика в нужном разрешении (siteicon.rs); None — у сайта его нет.
#[tauri::command]
async fn site_icon(svc: Svc<'_>, domain: String) -> Result<Option<String>, String> {
    Ok(svc.inner().site_icon(&domain).await)
}

/// Лист «О программе и лицензии».
#[tauri::command]
async fn licenses(svc: Svc<'_>) -> Result<Vec<LicenseInfo>, String> {
    let svc = svc.inner().clone();
    off_main(move || svc.licenses()).await
}

/// Для «Сообщить о проблеме».
#[tauri::command]
fn system_version() -> String {
    system::version()
}

#[tauri::command]
async fn probe(
    svc: Svc<'_>,
    url: String,
    probe_id: Option<String>,
    sponsorblock: bool,
    on_event: IpcChannel<EngineEvent>,
) -> Result<ProbeResponse, String> {
    let send = move |e: EngineEvent| {
        let _ = on_event.send(e);
    };
    Ok(svc.inner().probe(&url, probe_id.as_deref(), sponsorblock, &send).await)
}

/// Итог — только возвращаемым значением: сообщение канала может прийти позже
/// ответа команды, и последний «progress» не должен затереть «готово».
#[tauri::command]
async fn download(
    window: tauri::Window,
    svc: Svc<'_>,
    upd: AppUpd<'_>,
    req: DownloadRequest,
    on_event: IpcChannel<EngineEvent>,
) -> Result<DownloadResponse, String> {
    let send = move |e: EngineEvent| {
        let _ = on_event.send(e);
    };
    let r = svc.inner().download(&req, &send).await;
    if matches!(r, DownloadResponse::Finished { .. }) {
        // Окно не впереди — значок в Dock подпрыгнет один раз, на Windows мигнёт кнопка в панели задач
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
        let upd = upd.inner().clone();
        tauri::async_runtime::spawn(async move { upd.retry_missed().await });
    }
    Ok(r)
}

/// Тоже не в главном потоке: на Windows отмена ждёт процесс taskkill
/// (proc::kill_tree), и окно на это время замирало бы. На Windows не проверено.
#[tauri::command]
async fn cancel(svc: Svc<'_>, id: String) -> Result<(), String> {
    let svc = svc.inner().clone();
    off_main(move || svc.cancel(&id)).await
}

/// Окну доступно только то, что скачал сам бэкенд: иначе скрипт в окне открыл бы любой файл.
async fn own_file(svc: Svc<'_>, path: &Path) -> Result<(), String> {
    let (svc, checked) = (svc.inner().clone(), path.to_path_buf());
    match off_main(move || svc.may_open(&checked)).await? {
        true => Ok(()),
        false => Err("this file was not downloaded by FairSave".into()),
    }
}

#[tauri::command]
async fn open_file(app: AppHandle, svc: Svc<'_>, path: PathBuf) -> Result<(), String> {
    own_file(svc, &path).await?;
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
async fn reveal_file(app: AppHandle, svc: Svc<'_>, path: PathBuf) -> Result<(), String> {
    own_file(svc, &path).await?;
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

/// Каталоги приложения по Tauri: данные — app_local_data_dir (на Windows Local, а не
/// Roaming), кэш — app_cache_dir; depctl считает те же пути сам (Dirs::standard).
fn app_dirs(app: &App) -> tauri::Result<Dirs> {
    #[cfg(debug_assertions)]
    if let Some(d) = Dirs::debug_override() {
        return Ok(d);
    }
    Ok(Dirs { root: app.path().app_local_data_dir()?, cache: app.path().app_cache_dir()? })
}

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Своя ли это страница: бандл или dev-сервер.
fn own_page(url: &Url) -> bool {
    let bundle = if cfg!(windows) { ("http", "tauri.localhost") } else { ("tauri", "localhost") };
    let page = (url.scheme(), url.host_str().unwrap_or_default());
    page == bundle || cfg!(debug_assertions) && page == ("http", "localhost")
}

/// Окно не уходит со своей страницы: CSP запрещает чужому скрипту запросы, но не переход, а в адресе перехода
/// унести данные так же легко.
fn stay_home() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("stay-home").on_navigation(|_, url| own_page(url)).build()
}

fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let dirs = app_dirs(app)?;
    #[cfg(debug_assertions)]
    e2e::log(&format!("dirs root={} pid={}", dirs.root.display(), std::process::id()));
    let settings = Settings::open(&dirs.root);
    let auto_update = settings.auto_update();
    menu::set_language(app.handle(), settings.language())?;
    app.manage(settings);
    #[cfg(target_os = "macos")]
    quit::install(app.handle());
    if let Some(window) = app.get_webview_window("main") {
        winsize::restore(&window, &dirs.root);
        #[cfg(windows)]
        menu::trim_text_menu(&window)?;
    }

    let handle = app.handle().clone();
    let svc = Service::new(dirs, move |st| {
        let _ = handle.emit(ENGINE_STATUS_EVENT, st);
    });
    app.manage(svc.clone());
    let upd = SelfUpdate::new(app.handle(), svc.clone(), auto_update);
    app.manage(upd.clone());
    // Проверка при старте — в фоне, окно не ждёт сети; потом — раз в 6 часов, пока окно открыто.
    tauri::async_runtime::spawn(async move {
        tokio::join!(svc.startup(), upd.check(Check::Auto));
        svc.periodic(|| upd.check(Check::Auto)).await;
    });
    Ok(())
}

/// Окно по tauri.conf.json, а до macOS 26 — со «светофорами» на 4 px выше: кнопки там 12 px, а не 14, и при том же
/// trafficLightPosition встают ниже наших.
fn context() -> tauri::Context {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(target_os = "macos")]
    if !objc2::available!(macos = 26.0) {
        for lights in context.config_mut().app.windows.iter_mut().filter_map(|w| w.traffic_light_position.as_mut()) {
            lights.y -= 4.0;
        }
    }
    context
}

pub fn run() {
    let builder = tauri::Builder::default();
    // Первым из плагинов, как требует его документация
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| show_window(app)));
    // Не отнимать фокус у другого приложения: из Dock и Finder вперёд выводит сама macOS
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    let app = builder
        .plugin(stay_home())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .enable_macos_default_menu(false)
        .on_menu_event(|app, event| menu::on_event(app, &event))
        .on_window_event(|window, event| match event {
            WindowEvent::Resized(_) => {
                if let Some(svc) = window.app_handle().try_state::<Arc<Service>>() {
                    winsize::remember(window, svc.dirs().root.clone());
                }
            }
            WindowEvent::CloseRequested { api, .. } => quit::on_close(window.app_handle(), api),
            _ => {}
        })
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            engine_status,
            engine_update,
            tools_sync,
            app_update_check,
            app_update_install,
            app_update_restart,
            settings_load,
            settings_save,
            licenses,
            system_version,
            site_icon,
            probe,
            download,
            cancel,
            open_file,
            reveal_file,
            #[cfg(debug_assertions)]
            e2e::e2e_script,
            #[cfg(debug_assertions)]
            e2e::e2e_log
        ])
        .build(context())
        .expect("ошибка при запуске приложения");

    // О завершении сеанса Windows Tauri говорит сразу Exit, без ExitRequested: запущенный тогда установщик система
    // убила бы на полпути
    let mut asked = cfg!(target_os = "macos");
    app.run(move |app, event| match event {
        RunEvent::ExitRequested { .. } => asked = true,
        RunEvent::Exit => {
            app.state::<Arc<Service>>().shutdown();
            if asked {
                app.state::<Arc<SelfUpdate>>().on_exit();
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn окно_не_уходит_со_своей_страницы() {
        let own = if cfg!(windows) { "http://tauri.localhost/" } else { "tauri://localhost/index.html" };
        for (url, ok) in [
            (own, true),
            ("http://localhost:1420/", true), // dev-сервер, только отладка
            ("https://evil.example/?data=1", false),
            ("https://localhost.evil.example/", false),
            ("file:///etc/passwd", false),
            ("data:text/html,x", false),
            ("about:blank", false),
        ] {
            assert_eq!(own_page(&Url::parse(url).unwrap()), ok, "{url}");
        }
    }
}
