//! Обновление самого приложения — tauri-plugin-updater. Новая версия скачивается в фоне и ставится при выходе;
//! автообновление выключено — окно показывает «Доступна версия …», и качает её человек.
//!
//! Подпись minisign плагин проверяет после загрузки и ещё раз перед установкой, вместе с номером версии внутри
//! подписи (`requireSignedVersion`): иначе подменённый latest.json выдал бы старую сборку за новую, а на Windows — и
//! с именем установщика ([`signed_for`]). Адрес и ключ — plugins.updater в tauri.conf.json; пока их нет, приложение
//! себя не обновляет.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Error, Update, Updater, UpdaterExt};

use crate::api::{AppUpdate, Check, Service};
use crate::files::write_atomic;
use crate::proc::lock;
use crate::supply::net::{self, UpdateFailure};

/// Столько раз ставим одну версию: приложение после этого всё ещё старое — пусть скачает человек.
const MAX_TRIES: u32 = 2;

const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// Плагин копит загрузку в памяти, а подпись сверяет в конце. Сам архив — десятки мегабайт.
const MAX_ARCHIVE: u64 = 200 * 1024 * 1024;

/// Архив найденной версии.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Archive {
    #[default]
    None,
    /// Проценты — если сервер назвал размер.
    Loading(Option<u8>),
    Failed,
    Ready,
}

/// Что показать окну и пора ли качать: решения без сети и диска.
#[derive(Debug, Default)]
struct Plan {
    /// Есть адрес выпусков, и это установленное приложение.
    enabled: bool,
    writable: bool,
    /// Страница выпуска для человека.
    page: Option<String>,
    /// Версия, которая уже не встала [`MAX_TRIES`] раз.
    gave_up: Option<String>,
    auto: bool,
    /// Человек нажал «Установить».
    accepted: bool,
    check_failed: bool,
    found: Option<String>,
    archive: Archive,
}

impl Plan {
    fn installable(&self) -> bool {
        self.writable && self.found.is_some() && self.found != self.gave_up
    }

    fn wanted(&self) -> bool {
        self.installable() && (self.auto || self.accepted)
    }

    fn should_load(&self) -> bool {
        self.wanted() && self.archive == Archive::None
    }

    fn loading(&self) -> bool {
        matches!(self.archive, Archive::Loading(_))
    }

    /// Неудачу забыть: можно пробовать снова.
    fn forgive(&mut self) {
        self.check_failed = false;
        if self.archive == Archive::Failed {
            self.archive = Archive::None;
        }
    }

    /// Итог проверки. true — версия другая, скачанное больше не нужно.
    fn checked(&mut self, version: Option<&str>) -> bool {
        self.forgive();
        let changed = self.found.as_deref() != version;
        if changed {
            self.found = version.map(str::to_owned);
            self.accepted = false;
            self.archive = Archive::None;
        }
        changed
    }

    fn accept(&mut self) {
        self.forgive();
        self.accepted = true;
    }

    /// true — идущую загрузку пора оборвать.
    fn set_auto(&mut self, on: bool) -> bool {
        self.forgive();
        self.auto = on;
        let stop = !on && self.loading();
        if !on {
            self.accepted = false;
        }
        if stop {
            self.archive = Archive::None;
        }
        stop
    }

    fn phase(&self) -> AppUpdate {
        if !self.enabled {
            return AppUpdate::Off;
        }
        let Some(version) = self.found.clone() else {
            return if self.check_failed { AppUpdate::CheckFailed } else { AppUpdate::Idle };
        };
        if !self.installable() {
            return AppUpdate::Manual { version, page: self.page.clone() };
        }
        if !self.wanted() {
            return AppUpdate::Available { version };
        }
        match self.archive {
            Archive::None => AppUpdate::Available { version },
            Archive::Loading(percent) => AppUpdate::Downloading { version, percent },
            Archive::Failed => AppUpdate::DownloadFailed { version },
            Archive::Ready => AppUpdate::Ready { version },
        }
    }
}

#[derive(Default)]
struct State {
    plan: Plan,
    update: Option<Update>,
    bytes: Vec<u8>,
    task: Option<JoinHandle<()>>,
}

impl State {
    fn stop_loading(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

pub struct SelfUpdate {
    app: AppHandle,
    svc: Arc<Service>,
    /// .app или папка установки.
    target: Option<PathBuf>,
    state: Mutex<State>,
    /// Проверка за раз одна: при старте и по кнопке могут совпасть.
    checking: tokio::sync::Mutex<()>,
    /// Не дошли до сети и промолчали: проверить снова после удачного задания.
    missed: AtomicBool,
    restart: AtomicBool,
}

impl SelfUpdate {
    pub fn new(app: &AppHandle, svc: Arc<Service>, auto: bool) -> Arc<Self> {
        let endpoint = endpoint(app);
        let target = tauri::process::current_binary(&app.env()).ok().and_then(|exe| install_target(&exe));
        let plan = Plan {
            enabled: endpoint.is_some() && target.is_some(),
            writable: target.as_deref().is_some_and(writable),
            page: endpoint.as_deref().and_then(release_page),
            gave_up: Tries::read(&svc.dirs().root).gave_up(),
            auto,
            ..Plan::default()
        };
        let me = Arc::new(Self {
            app: app.clone(),
            svc,
            target,
            state: Mutex::new(State { plan, ..State::default() }),
            checking: tokio::sync::Mutex::new(()),
            missed: AtomicBool::new(false),
            restart: AtomicBool::new(false),
        });
        me.change(|_| {});
        me
    }

    fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut st = lock(&self.state);
        let out = f(&mut st);
        self.svc.set_app_update(st.plan.phase());
        out
    }

    /// Предел времени — только у проверки: загрузку на медленном канале он обрывал бы.
    fn updater(&self) -> Result<Updater, Error> {
        self.app.updater_builder().configure_client(net::configure).timeout(CHECK_TIMEOUT).build()
    }

    /// Автоматическая проверка об отказе сети молчит, ручная — говорит: как у yt-dlp и ffmpeg.
    pub async fn check(self: &Arc<Self>, check: Check) {
        if !lock(&self.state).plan.enabled {
            return;
        }
        let _one = self.checking.lock().await;
        self.missed.store(false, Ordering::SeqCst);
        let found = match self.updater() {
            Ok(u) => u.check().await,
            Err(e) => Err(e),
        };
        match found {
            Ok(update) => self.change(|st| {
                if st.plan.checked(update.as_ref().map(|u| u.version.as_str())) {
                    st.bytes = Vec::new();
                    st.stop_loading();
                }
                // Скачанное и то, что качается, сверяется со своей подписью
                if st.plan.archive == Archive::None {
                    st.update = update;
                }
                self.load(st);
            }),
            Err(e) => {
                eprintln!("[fairsave] app update check: {e}");
                let silent = check == Check::Auto && offline(&e);
                self.missed.store(silent, Ordering::SeqCst);
                self.change(|st| st.plan.check_failed = !silent);
            }
        }
    }

    /// Проверка промолчала без сети, а задание только что скачалось.
    pub async fn retry_missed(self: &Arc<Self>) {
        if self.missed.load(Ordering::SeqCst) {
            self.check(Check::Auto).await;
        }
    }

    pub fn set_auto(self: &Arc<Self>, on: bool) {
        self.change(|st| {
            // Окно присылает настройки все сразу: обычно меняется другая
            if st.plan.auto == on {
                return;
            }
            if st.plan.set_auto(on) {
                st.stop_loading();
            }
            self.load(st);
        });
    }

    /// «Установить»: скачать; встанет при выходе, как и при автообновлении.
    pub fn accept(self: &Arc<Self>) {
        self.change(|st| {
            st.plan.accept();
            self.load(st);
        });
    }

    fn load(self: &Arc<Self>, st: &mut State) {
        let Some(update) = st.update.clone().filter(|_| st.plan.should_load()) else { return };
        st.plan.archive = Archive::Loading(None);
        let me = self.clone();
        st.task = Some(tauri::async_runtime::spawn(async move {
            let got = me.fetch(&update).await;
            me.loaded(&update.version, got);
        }));
    }

    async fn fetch(&self, update: &Update) -> Result<Vec<u8>, Error> {
        let too_big = tokio::sync::Notify::new();
        let mut done = 0u64;
        let progress = |chunk: usize, total: Option<u64>| {
            done += chunk as u64;
            if done > MAX_ARCHIVE {
                too_big.notify_one();
            }
            let percent = total.filter(|t| *t > 0).map(|t| (done * 100 / t).min(100) as u8);
            self.change(|st| {
                if st.plan.loading() {
                    st.plan.archive = Archive::Loading(percent);
                }
            });
        };
        let bytes = tokio::select! {
            got = update.download(progress, || {}) => got?,
            () = too_big.notified() => return Err(Error::Network(format!("the archive is larger than {MAX_ARCHIVE} bytes"))),
        };
        #[cfg(windows)]
        if !signed_for(&update.signature, INSTALLER) {
            return Err(Error::Network(format!("the signed installer is not {INSTALLER}")));
        }
        Ok(bytes)
    }

    fn loaded(&self, version: &str, got: Result<Vec<u8>, Error>) {
        self.change(|st| {
            // Пока качали, проверка нашла другую версию или автообновление выключили
            if st.plan.found.as_deref() != Some(version) || !st.plan.loading() {
                return;
            }
            st.plan.archive = match got {
                Ok(bytes) => {
                    st.bytes = bytes;
                    Archive::Ready
                }
                Err(e) => {
                    eprintln!("[fairsave] app update {version}: {e}");
                    let offline = offline(&e);
                    self.missed.store(offline, Ordering::SeqCst);
                    if offline && !st.plan.accepted {
                        Archive::None
                    } else {
                        Archive::Failed
                    }
                }
            };
        });
    }

    /// «Перезапустить» — только под скачанной версией: `exit` не спрашивает об идущем скачивании.
    pub fn restart(&self) {
        let ready = matches!(lock(&self.state).plan.phase(), AppUpdate::Ready { .. });
        if ready && self.svc.downloads_running() == 0 {
            self.restart.store(true, Ordering::SeqCst);
            self.app.exit(0);
        }
    }

    /// Последнее при выходе. На Windows установщик сам завершает этот процесс и, если просили, запускает новый.
    pub fn on_exit(&self) {
        let restart = self.restart.load(Ordering::SeqCst);
        let ready = {
            let mut st = lock(&self.state);
            match st.plan.phase() {
                AppUpdate::Ready { .. } => st.update.take().map(|u| (u, std::mem::take(&mut st.bytes))),
                _ => None,
            }
        };
        if let Some((update, bytes)) = ready {
            Tries::note(&self.svc.dirs().root, &update.version);
            if let Err(e) = update.restart_after_install(restart).install(bytes) {
                eprintln!("[fairsave] app update install: {e}");
            }
        }
        if let Some(target) = self.target.as_deref().filter(|_| restart) {
            // Иначе новый экземпляр нашёл бы этот, показал его окно и вышел
            #[cfg(windows)]
            tauri_plugin_single_instance::destroy(&self.app);
            relaunch(target);
        }
    }
}

#[cfg(windows)]
const INSTALLER: &str = if cfg!(target_arch = "aarch64") { "_arm64-setup.exe" } else { "_x64-setup.exe" };

/// Подпись плагин уже проверил, но она одинаково верна и у сборки под чужой процессор, а какую скачать, говорит
/// неподписанный latest.json. Имя файла — внутри подписи. На macOS архив один на оба процессора.
#[cfg(any(windows, test))]
fn signed_for(signature: &str, installer: &str) -> bool {
    use base64::Engine as _;
    let text = base64::engine::general_purpose::STANDARD.decode(signature).ok();
    let text = text.and_then(|t| String::from_utf8(t).ok());
    let signature = text.and_then(|t| minisign_verify::Signature::decode(&t).ok());
    let ours = |field: &str| field.strip_prefix("file:").is_some_and(|name| name.ends_with(installer));
    signature.is_some_and(|s| s.trusted_comment().split('\t').any(ours))
}

/// Не дошли до сервера — в отличие от ответа с ошибкой, чужой подписи или битого файла.
fn offline(e: &Error) -> bool {
    matches!(e, Error::Reqwest(e) if net::http_reason(e) == UpdateFailure::Network)
}

fn endpoint(app: &AppHandle) -> Option<String> {
    let conf = app.config().plugins.0.get("updater")?;
    let conf: tauri_plugin_updater::Config = serde_json::from_value(conf.clone()).ok()?;
    conf.endpoints.first().filter(|_| !conf.pubkey.is_empty()).map(|u| u.to_string())
}

/// `…/releases/latest/download/latest.json` → `…/releases/latest`.
fn release_page(endpoint: &str) -> Option<String> {
    endpoint.strip_suffix("/download/latest.json").map(str::to_owned)
}

/// Куда ставить. None — запущено не установленное приложение: плагин подменил бы целиком каталог бинарника
/// (`target/debug` в `tauri dev`).
#[cfg(target_os = "macos")]
fn install_target(exe: &Path) -> Option<PathBuf> {
    let app = exe.parent()?.parent()?.parent()?;
    let inside = exe.parent()?.strip_prefix(app).ok()? == Path::new("Contents/MacOS");
    (inside && app.extension().is_some_and(|x| x == "app")).then(|| app.to_owned())
}

#[cfg(windows)]
fn install_target(exe: &Path) -> Option<PathBuf> {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    (bundle_type() == Some(BundleType::Nsis)).then(|| exe.to_owned())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn install_target(_exe: &Path) -> Option<PathBuf> {
    None
}

/// Можно ли подменить .app. Нельзя — плагин попросил бы пароль администратора, а с образа диска и из карантина
/// (App Translocation) не поставить никак.
#[cfg(unix)]
fn writable(app: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    [Some(app), app.parent()].into_iter().all(|p| {
        p.and_then(|p| std::ffi::CString::new(p.as_os_str().as_bytes()).ok())
            // SAFETY: строка с нулём на конце жива до конца вызова
            .is_some_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0)
    })
}

/// Установщик NSIS ставит в профиль пользователя.
#[cfg(not(unix))]
fn writable(_target: &Path) -> bool {
    true
}

/// `open`, а не `AppHandle::restart`: тот открывает новый экземпляр позади чужих окон (`open -g`).
#[cfg(target_os = "macos")]
fn relaunch(app: &Path) {
    let _ = std::process::Command::new("/usr/bin/open").arg("-n").arg(app).status();
}

#[cfg(not(target_os = "macos"))]
fn relaunch(exe: &Path) {
    let _ = std::process::Command::new(exe).spawn();
}

/// Сколько раз ставили версию. Остаётся на диске: удалась ли установка, видно только по следующему запуску.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Tries {
    version: String,
    tries: u32,
}

impl Tries {
    fn file(root: &Path) -> PathBuf {
        root.join("app-update.json")
    }

    fn read(root: &Path) -> Self {
        std::fs::read(Self::file(root)).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default()
    }

    fn note(root: &Path, version: &str) {
        let before = Self::read(root);
        let tries = if before.version == version { before.tries + 1 } else { 1 };
        let now = Self { version: version.to_owned(), tries };
        let _ = write_atomic(&Self::file(root), &serde_json::to_vec(&now).unwrap_or_default());
    }

    fn gave_up(self) -> Option<String> {
        (self.tries >= MAX_TRIES).then_some(self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    const PAGE: &str = "https://x/releases/latest";

    /// Проверка нашла 0.2.0.
    fn plan(auto: bool) -> Plan {
        let mut p = Plan { enabled: true, writable: true, page: Some(PAGE.into()), auto, ..Plan::default() };
        assert_eq!(p.phase(), AppUpdate::Idle);
        assert!(p.checked(Some("0.2.0")));
        p
    }

    fn v(version: &str) -> String {
        version.to_owned()
    }

    #[test]
    fn автообновление_качает_само_и_ставит_при_выходе() {
        let mut p = plan(true);
        assert!(p.should_load());
        p.archive = Archive::Loading(Some(34));
        assert!(!p.should_load(), "загрузка одна");
        assert_eq!(p.phase(), AppUpdate::Downloading { version: v("0.2.0"), percent: Some(34) });
        p.archive = Archive::Ready;
        assert!(!p.checked(Some("0.2.0")), "та же версия — скачанное в силе");
        assert_eq!(p.phase(), AppUpdate::Ready { version: v("0.2.0") });
    }

    #[test]
    fn без_автообновления_качает_только_по_просьбе() {
        let mut p = plan(false);
        assert!(!p.should_load());
        assert_eq!(p.phase(), AppUpdate::Available { version: v("0.2.0") });
        p.accept();
        assert!(p.should_load());
        p.archive = Archive::Ready;
        assert_eq!(p.phase(), AppUpdate::Ready { version: v("0.2.0") });
    }

    #[test]
    fn выключили_автообновление_и_скачанное_само_не_встанет() {
        let mut p = plan(true);
        p.archive = Archive::Loading(None);
        assert!(p.set_auto(false), "загрузку оборвать");
        assert_eq!(p.archive, Archive::None);
        p.archive = Archive::Ready;
        assert!(!p.set_auto(false));
        assert_eq!(p.phase(), AppUpdate::Available { version: v("0.2.0") });
        p.accept();
        assert_eq!(p.phase(), AppUpdate::Ready { version: v("0.2.0") }, "байты уже здесь");
    }

    #[test]
    fn новая_версия_или_отозванный_выпуск_отменяют_скачанное() {
        for next in [Some("0.3.0"), None] {
            let mut p = plan(true);
            p.archive = Archive::Ready;
            assert!(p.checked(next));
            assert_eq!(p.archive, Archive::None);
        }
    }

    #[test]
    fn отказ_виден_до_следующей_попытки() {
        let mut p = plan(true);
        assert_eq!(p.phase(), AppUpdate::Available { version: v("0.2.0") }, "без сети — молча, качать можно руками");
        p.archive = Archive::Failed;
        assert!(!p.should_load());
        assert_eq!(p.phase(), AppUpdate::DownloadFailed { version: v("0.2.0") });
        let recheck = |p: &mut Plan| assert!(!p.checked(Some("0.2.0")));
        for again in [recheck, Plan::accept] {
            p.archive = Archive::Failed;
            again(&mut p);
            assert!(p.should_load());
        }
        p.checked(None);
        p.check_failed = true;
        assert_eq!(p.phase(), AppUpdate::CheckFailed);
        p.checked(None);
        assert_eq!(p.phase(), AppUpdate::Idle);
    }

    #[test]
    fn не_поставить_отсюда_скачает_человек() {
        let manual = AppUpdate::Manual { version: v("0.2.0"), page: Some(PAGE.into()) };
        let image = Plan { writable: false, ..plan(true) };
        assert!(!image.should_load());
        assert_eq!(image.phase(), manual);
        let mut stuck = Plan { gave_up: Some("0.2.0".into()), ..plan(true) };
        assert!(!stuck.should_load());
        assert_eq!(stuck.phase(), manual);
        stuck.checked(Some("0.3.0"));
        assert!(stuck.should_load(), "следующую версию пробуем");
    }

    #[test]
    fn без_адреса_выпусков_окно_молчит() {
        assert_eq!(Plan { enabled: false, ..plan(true) }.phase(), AppUpdate::Off);
    }

    #[test]
    fn чужой_процессор_виден_по_имени_внутри_подписи() {
        use base64::Engine as _;
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let signed = |comment: &str| {
            let sig = minisign::sign(None, &keys.sk, &b"archive"[..], Some(comment), None).unwrap();
            base64::engine::general_purpose::STANDARD.encode(sig.to_string())
        };
        // Так пишет Tauri CLI
        let x64 = signed("timestamp:1766700000\tfile:FairSave_0.2.0_x64-setup.exe\tversion:0.2.0");
        assert!(signed_for(&x64, "_x64-setup.exe"));
        assert!(!signed_for(&x64, "_arm64-setup.exe"));
        assert!(!signed_for(&signed("timestamp:1\tversion:_x64-setup.exe"), "_x64-setup.exe"));
        assert!(!signed_for("не base64", "_x64-setup.exe"));
    }

    #[test]
    fn две_неудачные_установки_и_хватит() {
        let dir = scratch("selfupdate-tries");
        assert_eq!(Tries::read(&dir).gave_up(), None);
        Tries::note(&dir, "0.2.0");
        assert_eq!(Tries::read(&dir).gave_up(), None);
        Tries::note(&dir, "0.2.0");
        assert_eq!(Tries::read(&dir).gave_up().as_deref(), Some("0.2.0"));
        Tries::note(&dir, "0.3.0");
        assert_eq!(Tries::read(&dir), Tries { version: "0.3.0".into(), tries: 1 });
    }

    #[test]
    fn страница_выпуска_из_адреса() {
        let page = release_page("https://github.com/o/r/releases/latest/download/latest.json");
        assert_eq!(page.as_deref(), Some("https://github.com/o/r/releases/latest"));
        assert_eq!(release_page("https://example.com/latest.json"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn обновляется_только_app_и_только_с_правом_записи() {
        let app = install_target(Path::new("/Applications/FairSave.app/Contents/MacOS/fairsave"));
        assert_eq!(app.as_deref(), Some(Path::new("/Applications/FairSave.app")));
        assert_eq!(install_target(Path::new("/x/src-tauri/target/debug/fairsave")), None, "tauri dev");
        assert_eq!(install_target(Path::new("/x/Tool/Contents/MacOS/fairsave")), None);
        // Системный том — только для чтения, как образ диска
        assert!(!writable(Path::new("/System/Applications/Calculator.app")));
        let dir = scratch("selfupdate-writable");
        std::fs::create_dir_all(dir.join("FairSave.app")).unwrap();
        assert!(writable(&dir.join("FairSave.app")));
    }
}
