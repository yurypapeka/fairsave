//! Управляемые компоненты: ffmpeg (+ ffprobe) и deno — по подписанному манифесту.
//!
//! Манифест (manifest.rs) -> запись по платформе, версии приложения и ОС -> общая установка
//! ([`Supply::install`]) с пробой и лицензионным шлюзом (smoke.rs).

use std::process::Stdio;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::config::Active;
use super::net::{self, UpdateFailure};
use super::store::VersionMeta;
use super::{all_failed, smoke, InstallError, Package, Step, Supply};
use crate::files::now_secs;
use crate::manifest::{self, Entry, Freshness, Manifest, ManifestError};
use crate::proc;

/// Компонент, которым управляет манифест. ffprobe едет внутри ffmpeg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolName {
    Ffmpeg,
    Deno,
}

impl ToolName {
    /// Порядок окна: ffmpeg, затем deno.
    pub const ALL: [ToolName; 2] = [ToolName::Ffmpeg, ToolName::Deno];

    pub fn as_str(self) -> &'static str {
        match self {
            ToolName::Ffmpeg => "ffmpeg",
            ToolName::Deno => "deno",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "ffmpeg" => Some(ToolName::Ffmpeg),
            "deno" => Some(ToolName::Deno),
            _ => None,
        }
    }
}

/// Фаза компонента для окна (ComponentPhase в contract.ts).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum ComponentPhase {
    Idle,
    Checking,
    Downloading { done: u64, total: Option<u64> },
    Verifying,
    Failed { reason: UpdateFailure, message: String },
}

/// Состояние компонента для окна (ComponentStatus в contract.ts).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComponentStatus {
    pub name: ToolName,
    /// `None` — не стоит.
    pub version: Option<String>,
    pub phase: ComponentPhase,
    /// "LGPL-2.1-or-later" | "MIT"
    pub license: Option<String>,
    /// Где исходники (LGPL) — для «О программе».
    pub source_url: Option<String>,
}

/// Что вышло у компонента. Событие для depctl --events и итог для окна.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum SyncResult {
    UpToDate { version: String },
    Installed { version: String, from: Option<String> },
    Skipped { why: String },
    Failed { reason: UpdateFailure, message: String },
}

impl SyncResult {
    fn failed(e: &InstallError) -> Self {
        SyncResult::Failed { reason: e.reason(), message: e.to_string() }
    }

    fn skipped(why: impl Into<String>) -> Self {
        SyncResult::Skipped { why: why.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SyncEvent {
    Checking { names: Vec<ToolName> },
    Manifest { serial: u64, fresh: Freshness },
    Downloading { name: ToolName, done: u64, total: Option<u64> },
    Verifying { name: ToolName },
    Done { name: ToolName, outcome: SyncResult },
}

type OnEvent<'a> = &'a (dyn Fn(SyncEvent) + Send + Sync);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SyncReport {
    pub serial: Option<u64>,
    pub results: Vec<(ToolName, SyncResult)>,
}

impl SyncReport {
    /// Поменялось ли что-то, что видят задания (пути инструментов).
    pub fn changed(&self) -> bool {
        self.results.iter().any(|(_, r)| matches!(r, SyncResult::Installed { .. }))
    }

    pub fn result(&self, name: ToolName) -> Option<&SyncResult> {
        self.results.iter().find(|(n, _)| *n == name).map(|(_, r)| r)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SyncOptions {
    /// Только этот компонент (починка задания) или все.
    pub only: Option<ToolName>,
    /// Просит человек («Проверить обновления», «повторите попытку») или починка задания: версию, отвергнутую
    /// здесь раньше, пробуем ещё раз, а о просроченном манифесте говорим вслух.
    pub manual: bool,
}

pub struct Managed {
    supply: Supply,
    config: Active,
    platform: String,
    app_version: String,
    os_version: String,
}

impl Managed {
    pub fn new(supply: Supply, config: Active) -> Self {
        Self {
            supply,
            config,
            platform: manifest::current_platform(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            os_version: os_version(),
        }
    }

    pub async fn sync(&self, opts: SyncOptions, on: OnEvent<'_>) -> SyncReport {
        let names: Vec<ToolName> = ToolName::ALL.into_iter().filter(|n| opts.only.is_none_or(|o| o == *n)).collect();
        on(SyncEvent::Checking { names: names.clone() });
        let (m, fresh) = match self.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                let results: Vec<_> = names.into_iter().map(|name| (name, SyncResult::failed(&e))).collect();
                for (name, outcome) in results.clone() {
                    on(SyncEvent::Done { name, outcome });
                }
                return SyncReport { serial: None, results };
            }
        };
        on(SyncEvent::Manifest { serial: m.serial, fresh });
        let one = |name: ToolName| {
            let (m, wanted) = (&m, names.contains(&name));
            async move {
                if !wanted {
                    return None;
                }
                let done = self.sync_one(name, m, fresh, opts.manual, on).await;
                let outcome = done.unwrap_or_else(|e| SyncResult::failed(&e));
                on(SyncEvent::Done { name, outcome: outcome.clone() });
                Some((name, outcome))
            }
        };
        // Параллельно: у каждого свой замок и своя загрузка.
        let (a, b) = tokio::join!(one(ToolName::Ffmpeg), one(ToolName::Deno));
        SyncReport { serial: Some(m.serial), results: [a, b].into_iter().flatten().collect() }
    }

    /// Манифест и .minisig — два запроса: новый выпуск между ними ломает подпись, поэтому
    /// такой отказ повторяем один раз, прежде чем звать его подменой.
    async fn accept(&self) -> Result<(Manifest, Freshness), InstallError> {
        let store = &self.supply.store;
        let mut again = true;
        loop {
            let (bytes, sig) = fetch_manifest(&self.config.manifest_urls).await?;
            match manifest::accept(&bytes, &sig, &self.config.trust, store.try_state()?.last_serial, now_secs()) {
                Ok((m, fresh)) => {
                    store.update(|st| st.last_serial = st.last_serial.max(m.serial))?;
                    return Ok((m, fresh));
                }
                Err(ManifestError::BadSignature(_) | ManifestError::SerialMismatch { .. }) if again => again = false,
                Err(e) => return Err(InstallError::Untrusted(format!("manifest: {e}"))),
            }
        }
    }

    async fn sync_one(
        &self,
        name: ToolName,
        m: &Manifest,
        fresh: Freshness,
        manual: bool,
        on: OnEvent<'_>,
    ) -> Result<SyncResult, InstallError> {
        let (store, id) = (&self.supply.store, name.as_str());
        let skip = |why: String| Ok(SyncResult::skipped(why));
        let (platform, app, os) = (&self.platform, &self.app_version, &self.os_version);
        let Some(entry) = manifest::select(m, id, platform, app, os) else {
            return skip(format!("no entry for {platform} / app {app} / os {os}"));
        };
        manifest::check_entry(entry, &self.config.trust)
            .map_err(|e| InstallError::Untrusted(format!("refused manifest entry: {e}")))?;
        let v = entry.version.as_str();

        // Замок компонента: второй процесс ждёт и видит уже поставленное, а не качает в тот же .part.
        let _lock = store.lock_component_async(id).await?;
        // Под замком любой `.staging-*` — от процесса, упавшего посреди установки.
        proc::blocking(|| store.sweep_stale(id));
        let mut state = store.try_state()?;
        if m.serial < state.last_serial {
            return skip(format!("a newer manifest than {} was accepted meanwhile", m.serial));
        }
        let slot = state.components.remove(id).unwrap_or_default();
        let installed = store.current_of(id, &slot);
        if fresh == Freshness::Stale && installed.is_some() {
            // Просроченным стоящее не меняем: так выглядел бы повтор старого манифеста
            if manual {
                return Err(InstallError::Untrusted("the manifest has expired".into()));
            }
            return skip("the manifest has expired: keeping the installed version".into());
        }
        if installed.as_deref() == Some(v) && proc::blocking(|| smoke::answers(&self.supply, name)) {
            store.clear_parts(id, None);
            return Ok(SyncResult::UpToDate { version: v.to_owned() });
        }
        if let Some(cur) = installed.as_deref().filter(|cur| *cur != v) {
            // Не прошедшее здесь проверку человек может попробовать ещё раз, а то, с чего откатились, — нет
            let left = slot.previous.as_deref() == Some(v);
            if slot.rejected(v) && (left || !manual) {
                return skip(format!("{v} failed here before"));
            }
            // yt-dlp зашивает флаги deno: мажорная версия может выкинуть любой.
            if name == ToolName::Deno && major(cur) != major(v) {
                return skip(format!("deno {cur} -> {v} is a major version change: needs an app update"));
            }
        }
        let meta = VersionMeta {
            license: entry.license.clone(),
            source: entry.source.clone(),
            reports: (entry.reports != entry.version).then(|| entry.reports.clone()),
        };
        if store.previous_of(id, &slot).as_deref() == Some(v) {
            // Издатель вернул всех на предыдущую версию, её каталог цел: ни качать, ни проверять.
            store.activate(id, v, slot.files.get(v).cloned().unwrap_or_default(), meta)?;
        } else {
            self.install(name, entry, meta, on).await?;
        }
        Ok(SyncResult::Installed { version: v.to_owned(), from: installed })
    }

    async fn install(
        &self,
        name: ToolName,
        entry: &Entry,
        meta: VersionMeta,
        on: OnEvent<'_>,
    ) -> Result<(), InstallError> {
        let pkg = Package {
            name: name.as_str(),
            version: &entry.version,
            urls: &entry.archive.urls,
            sha256: &entry.archive.sha256,
            size: Some(entry.archive.size),
            // 10 % сверху подписанного размера: бомба обрывается рано, честный архив проходит
            max_unpacked: entry.unpacked_size + entry.unpacked_size / 10 + 4096,
            meta,
        };
        let on_step = |step| {
            on(match step {
                Step::Downloading { done, total } => SyncEvent::Downloading { name, done, total },
                Step::Verifying => SyncEvent::Verifying { name },
            })
        };
        self.supply.install(&pkg, &on_step, |dir| smoke::check(&self.supply, entry, dir)).await
    }

    /// Откат на предыдущую версию; та, с которой ушли, больше сама не ставится.
    pub async fn rollback(&self, name: ToolName) -> Result<(Option<String>, String), InstallError> {
        let store = &self.supply.store;
        let _lock = store.lock_component_async(name.as_str()).await?;
        let nothing = || InstallError::Unavailable(format!("there is no previous version of {}", name.as_str()));
        store.rollback(name.as_str())?.ok_or_else(nothing)
    }
}

async fn fetch_manifest(urls: &[String]) -> Result<(Vec<u8>, String), InstallError> {
    let mut errors = Vec::new();
    for url in urls {
        let pair = async {
            let bytes = net::get_capped(url, manifest::MAX_MANIFEST).await?;
            let sig = net::get_capped(&format!("{url}.minisig"), manifest::MAX_MANIFEST).await?;
            Ok::<_, InstallError>((bytes, String::from_utf8_lossy(&sig).into_owned()))
        };
        match pair.await {
            Ok(pair) => return Ok(pair),
            Err(e) => errors.push((url, e)),
        }
    }
    Err(all_failed(&errors))
}

/// Первая числовая часть версии: «2.9.7» -> 2.
fn major(v: &str) -> Option<u64> {
    v.split(['.', '-', '+']).next()?.trim_start_matches('v').parse().ok()
}

/// Версия ОС для min_os. «0» — не узнали: записи с min_os пропускаются.
pub fn os_version() -> String {
    static V: OnceLock<String> = OnceLock::new();
    V.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            if let Ok(o) = proc::command("/usr/bin/sw_vers").arg("-productVersion").stdin(Stdio::null()).output() {
                let v = String::from_utf8_lossy(&o.stdout).trim().to_owned();
                if !v.is_empty() {
                    return v;
                }
            }
        }
        #[cfg(windows)]
        {
            // «Microsoft Windows [Version 10.0.26100.4652]» → «10.0.26100».
            if let Ok(o) = proc::command("cmd").args(["/c", "ver"]).stdin(Stdio::null()).output() {
                if let Some(v) = parse_windows_ver(&String::from_utf8_lossy(&o.stdout)) {
                    return v;
                }
            }
        }
        "0".into()
    })
    .clone()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_windows_ver(s: &str) -> Option<String> {
    // Слово перед номером — на языке системы
    let version = s.split_once('[')?.1.split_once(']')?.0.split_whitespace().last()?;
    let parts: Vec<&str> = version.split('.').take(3).collect();
    (parts.len() == 3 && parts.iter().all(|p| p.parse::<u64>().is_ok())).then(|| parts.join("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn разбор_версий_deno_и_windows() {
        assert_eq!((major("2.9.7"), major("v3.0.0")), (Some(2), Some(3)));
        let cases = [
            ("английская", "\r\nMicrosoft Windows [Version 10.0.26100.4652]\r\n", Some("10.0.26100")),
            ("русская", "Microsoft Windows [Версия 10.0.26100.4652]", Some("10.0.26100")),
            ("немецкая", "Microsoft Windows [Version 10.0.19045.5011]", Some("10.0.19045")),
            // В кодировке консоли (cp866), прочитанной как UTF-8, слово — мусор, номер цел
            ("не та кодировка", "Microsoft Windows [\u{fffd}\u{fffd}\u{fffd} 10.0.26100.1]", Some("10.0.26100")),
            ("не версия", "garbage", None),
        ];
        for (label, ver, want) in cases {
            assert_eq!(parse_windows_ver(ver).as_deref(), want, "{label}");
        }
    }

    #[test]
    fn фазы_и_статус_по_контракту() {
        use serde_json::to_value;
        assert_eq!(
            to_value(ComponentPhase::Downloading { done: 4_100_000, total: Some(10_516_628) }).unwrap(),
            serde_json::json!({"phase": "downloading", "done": 4_100_000, "total": 10_516_628})
        );
        assert_eq!(
            to_value(ComponentPhase::Failed { reason: UpdateFailure::Network, message: "x".into() }).unwrap(),
            serde_json::json!({"phase": "failed", "reason": "network", "message": "x"})
        );
        let status = ComponentStatus {
            name: ToolName::Ffmpeg,
            version: Some("9.1-fs1".into()),
            phase: ComponentPhase::Idle,
            license: Some("LGPL-2.1-or-later".into()),
            source_url: None,
        };
        assert_eq!(
            to_value(status).unwrap(),
            serde_json::json!({"name": "ffmpeg", "version": "9.1-fs1", "phase": {"phase": "idle"},
                "license": "LGPL-2.1-or-later", "source_url": null})
        );
    }

    /// Поддельный ffmpeg печатает настоящий вывод сборки и делает файл пробы.
    #[cfg(unix)]
    mod with_ffmpeg {
        use super::*;
        use crate::files::sha256_hex;
        use crate::manifest::testkit::{self, Signer};
        use crate::supply::store::Store;
        use crate::testutil::{scratch, zip_of, Server, TempDir};
        use std::path::PathBuf;
        use std::sync::Mutex;

        const LGPL_VERSION: &str = include_str!("../../tests/fixtures/ffmpeg-9.0.2-smartcut-version.txt");
        const LGPL_L: &str = include_str!("../../tests/fixtures/ffmpeg-9.0.2-smartcut-L.txt");
        const GPL_VERSION: &str = include_str!("../../tests/fixtures/ffmpeg-8.0.1-homebrew-version.txt");
        const GPL_L: &str = include_str!("../../tests/fixtures/ffmpeg-8.0.1-homebrew-L.txt");
        const FFPROBE_VERSION: &str = include_str!("../../tests/fixtures/ffprobe-9.0.2-smartcut-version.txt");
        const FFPROBE_L: &str = include_str!("../../tests/fixtures/ffprobe-9.0.2-fs1-L.txt");
        const GPL_FFPROBE_L: &str = include_str!("../../tests/fixtures/ffprobe-8.0.1-homebrew-L.txt");

        /// `extra` — команды перед ответом: чем эта сборка плоха.
        fn program(version: &str, license: &str, extra: &str) -> Vec<u8> {
            format!(
                "#!/bin/sh\n{extra}\ncase \"$*\" in\n*-version*) cat <<'EOF'\n{}\nEOF\n;;\n*-L*) cat <<'EOF'\n{}\nEOF\n;;\n\
                 *lavfi*) for a in \"$@\"; do last=\"$a\"; done; : > \"$last\";;\n*duration*) echo 1.000000;;\nesac\n",
                version.trim_end(),
                license.trim_end()
            )
            .into_bytes()
        }

        fn ffmpeg_zip(ffmpeg: &[u8], ffprobe: &[u8]) -> Vec<u8> {
            zip_of(&[("bin/ffmpeg", ffmpeg), ("bin/ffprobe", ffprobe), ("bin/avformat-63.dll", b"MZ")])
        }

        fn lgpl_zip() -> Vec<u8> {
            ffmpeg_zip(&program(LGPL_VERSION, LGPL_L, ""), &program(FFPROBE_VERSION, FFPROBE_L, ""))
        }

        fn ffmpeg(version: &str) -> Entry {
            testkit::entry("ffmpeg", version, "x")
        }

        struct Publisher {
            root: TempDir,
            server: Server,
            signer: Signer,
            managed: Managed,
        }

        impl Publisher {
            fn new(name: &str) -> Self {
                let (root, server, signer) = (scratch(name), Server::start(), Signer::new());
                let config = Active {
                    manifest_urls: vec![server.url("/tools-manifest.json")],
                    trust: signer.trust(1, &[&server.url("/")]),
                    dev: true,
                };
                let managed = Managed::new(Supply::new(&root), config);
                Self { root, server, signer, managed }
            }

            fn store(&self) -> &Store {
                &self.managed.supply.store
            }

            /// Выложить манифест с одной записью и её архив; `spoil` портит уже готовый манифест.
            fn publish(&self, serial: u64, mut e: Entry, zip: Vec<u8>, spoil: impl FnOnce(&mut Manifest)) {
                let path = format!("/{}-{}.zip", e.name, e.version);
                e.archive.urls = vec![self.server.url(&path)];
                e.archive.size = zip.len() as u64;
                e.archive.sha256 = sha256_hex(&zip);
                e.unpacked_size = 1 << 20;
                e.platform = manifest::current_platform();
                e.min_os = None;
                self.server.put(&path, zip);
                let mut m = testkit::manifest(serial, vec![e]);
                spoil(&mut m);
                self.put_manifest(&m);
            }

            fn put_manifest(&self, m: &Manifest) {
                let (bytes, sig) = testkit::signed(&self.signer, m);
                self.server.put("/tools-manifest.json", bytes);
                self.server.put("/tools-manifest.json.minisig", sig.into_bytes());
            }

            async fn sync(&self, name: ToolName, manual: bool) -> SyncResult {
                let opts = SyncOptions { only: Some(name), manual };
                self.managed.sync(opts, &|_| {}).await.results.remove(0).1
            }

            async fn auto(&self) -> SyncResult {
                self.sync(ToolName::Ffmpeg, false).await
            }

            async fn manual(&self) -> SyncResult {
                self.sync(ToolName::Ffmpeg, true).await
            }

            fn bin(&self, version: &str, file: &str) -> PathBuf {
                self.store().version_dir("ffmpeg", version).join("bin").join(file)
            }
        }

        fn installed(version: &str, from: Option<&str>) -> SyncResult {
            SyncResult::Installed { version: version.into(), from: from.map(str::to_owned) }
        }

        fn up_to_date(version: &str) -> SyncResult {
            SyncResult::UpToDate { version: version.into() }
        }

        #[track_caller]
        fn refused(got: &SyncResult, why: &str) {
            let SyncResult::Failed { reason, message } = got else {
                panic!("{got:?}, ждали отказ «{why}»")
            };
            assert!(message.contains(why), "{message}, ждали «{why}»");
            assert_eq!(*reason, UpdateFailure::Verification, "{message}");
        }

        #[track_caller]
        fn skipped(got: &SyncResult, why: &str) {
            assert!(matches!(got, SyncResult::Skipped { why: w } if w.contains(why)), "{got:?}, ждали «{why}»");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ставит_lgpl_и_отвергает_подписанный_gpl() {
            let p = Publisher::new("managed-gpl");
            p.publish(10, ffmpeg("9.0.2-fs1"), lgpl_zip(), |_| {});
            let events = Mutex::new(Vec::new());
            let on = |e: SyncEvent| events.lock().unwrap().push(e);
            let report = p.managed.sync(SyncOptions { only: Some(ToolName::Ffmpeg), manual: false }, &on).await;
            assert!(report.changed());
            assert_eq!(report.result(ToolName::Ffmpeg), Some(&installed("9.0.2-fs1", None)));
            assert!(events.lock().unwrap().contains(&SyncEvent::Verifying { name: ToolName::Ffmpeg }));
            assert_eq!(p.store().resolve("ffmpeg", "ffprobe"), Some(p.bin("9.0.2-fs1", "ffprobe")));
            assert_eq!(p.auto().await, up_to_date("9.0.2-fs1"));

            // Честно подписанная GPL-сборка: шлюз отвергает, прежняя остаётся
            let mut gpl = ffmpeg("9.0.2-fs2");
            gpl.reports = "8.0.1".into();
            let zip = ffmpeg_zip(&program(GPL_VERSION, GPL_L, ""), &program(FFPROBE_VERSION, FFPROBE_L, ""));
            p.publish(11, gpl, zip, |_| {});
            refused(&p.auto().await, "license gate: ffmpeg is built with --enable-gpl");
            assert_eq!(p.store().installed("ffmpeg").as_deref(), Some("9.0.2-fs1"));
            assert!(!p.store().version_dir("ffmpeg", "9.0.2-fs2").exists());
            // Сама больше не качается, по просьбе человека — ещё раз
            skipped(&p.auto().await, "failed here before");
            refused(&p.manual().await, "license gate");

            // ffmpeg — LGPL, а ffprobe рядом собран иначе
            let zip = ffmpeg_zip(&program(LGPL_VERSION, LGPL_L, ""), &program(FFPROBE_VERSION, GPL_FFPROBE_L, ""));
            p.publish(12, ffmpeg("9.0.2-fs3"), zip, |_| {});
            refused(&p.auto().await, "license gate: ffprobe -L is not LGPL");
        }

        /// (случай, serial, порча манифеста, что в отказе)
        #[tokio::test(flavor = "multi_thread")]
        async fn подмена_не_доходит_до_активации() {
            type Spoil = fn(&mut Manifest);
            let cases: [(&str, u64, Spoil, &str); 6] = [
                ("сумма архива", 20, |m| m.components[0].archive.sha256 = "b".repeat(64), "sha256 mismatch"),
                ("размер архива", 21, |m| m.components[0].archive.size = 1000, "size"),
                (
                    "адрес вне белого списка",
                    22,
                    |m| m.components[0].archive.urls = vec!["https://evil.example.com/ffmpeg.zip".into()],
                    "allow-list",
                ),
                (
                    "путь наружу",
                    23,
                    |m| drop(m.components[0].files.insert("ffmpeg".into(), "../../../bin/sh".into())),
                    "escapes",
                ),
                (
                    "сумма файла внутри",
                    24,
                    |m| drop(m.components[0].file_sha256.insert("bin/ffprobe".into(), "c".repeat(64))),
                    "bin/ffprobe: sha256 is",
                ),
                ("повтор старого манифеста", 5, |_| {}, "serial 5 < 24"),
            ];
            let p = Publisher::new("managed-tamper");
            for (label, serial, spoil, why) in cases {
                p.publish(serial, ffmpeg("9.0.2-fs1"), lgpl_zip(), spoil);
                let got = p.manual().await;
                refused(&got, why);
                assert!(p.store().installed("ffmpeg").is_none(), "{label}");
            }
            // Подпись от другого манифеста — и после повтора
            let signed = testkit::signed(&p.signer, &testkit::manifest(90, vec![]));
            p.server.put("/tools-manifest.json.minisig", signed.1.into_bytes());
            let before = p.server.requests().len();
            refused(&p.manual().await, "manifest: ");
            assert_eq!(p.server.requests().len() - before, 4, "манифест и подпись — дважды: мог выйти новый выпуск");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn просроченный_манифест_сеет_первую_установку_но_не_меняет_стоящее() {
            let p = Publisher::new("managed-expiry");
            let stale = |m: &mut Manifest| (m.issued, m.expires) = (1, 2);
            p.publish(30, ffmpeg("9.0.2-fs1"), lgpl_zip(), stale);
            assert_eq!(p.auto().await, installed("9.0.2-fs1", None));
            p.publish(31, ffmpeg("9.0.2-fs2"), lgpl_zip(), stale);
            skipped(&p.auto().await, "expired");
            refused(&p.manual().await, "the manifest has expired");
            assert_eq!(p.store().installed("ffmpeg").as_deref(), Some("9.0.2-fs1"));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn обновление_во_время_задания_не_трогает_его_файлы() {
            let mut p = Publisher::new("managed-job");
            let held = p.store().version_dir("ffmpeg", "9.0.2-fs1");
            let in_use = std::sync::Arc::new(Mutex::new(vec![held.clone()]));
            let dirs = in_use.clone();
            p.managed.supply = p.managed.supply.clone().with_in_use(move || dirs.lock().unwrap().clone());
            for (serial, version) in [(40, "9.0.2-fs1"), (41, "9.0.2-fs2"), (42, "9.0.2-fs3")] {
                p.publish(serial, ffmpeg(version), lgpl_zip(), |_| {});
                assert!(matches!(p.auto().await, SyncResult::Installed { .. }));
            }
            assert!(held.join("bin/ffmpeg").is_file(), "ни текущая, ни предыдущая, но её держит задание");
            in_use.lock().unwrap().clear();
            p.publish(43, ffmpeg("9.0.2-fs4"), lgpl_zip(), |_| {});
            p.auto().await;
            assert!(!held.exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn откат_здесь_и_откат_издателя() {
            let p = Publisher::new("managed-rollback");
            for (serial, version) in [(50, "9.0.2-fs1"), (51, "9.0.2-fs2")] {
                p.publish(serial, ffmpeg(version), lgpl_zip(), |_| {});
                p.auto().await;
            }
            // Издатель вернул всех на fs1: каталог цел — ни загрузки, ни проверки
            let archives = |p: &Publisher| p.server.requests().iter().filter(|r| r.contains(".zip")).count();
            let before = archives(&p);
            p.publish(52, ffmpeg("9.0.2-fs1"), lgpl_zip(), |_| {});
            assert_eq!(p.auto().await, installed("9.0.2-fs1", Some("9.0.2-fs2")));
            assert_eq!(archives(&p), before);
            // Откат человеком: версия, с которой ушли, не возвращается и по «Проверить обновления»
            assert_eq!(
                p.managed.rollback(ToolName::Ffmpeg).await.unwrap(),
                (Some("9.0.2-fs1".into()), "9.0.2-fs2".into())
            );
            skipped(&p.manual().await, "failed here before");
            assert_eq!(p.store().installed("ffmpeg").as_deref(), Some("9.0.2-fs2"));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn повреждённая_версия_ставится_заново() {
            let p = Publisher::new("managed-damaged");
            p.publish(60, ffmpeg("9.0.2-fs1"), lgpl_zip(), |_| {});
            p.auto().await;
            // Защитник унёс DLL: exe на месте, но без неё не запустится
            for lost in ["ffprobe", "avformat-63.dll"] {
                std::fs::remove_file(p.bin("9.0.2-fs1", lost)).unwrap();
                assert_eq!(p.store().installed("ffmpeg"), None, "{lost}");
                assert_eq!(p.auto().await, installed("9.0.2-fs1", None), "{lost}");
                assert!(p.bin("9.0.2-fs1", lost).is_file());
            }
            // Файлы на месте, а программа не отвечает
            crate::testutil::script(&p.bin("9.0.2-fs1", "ffmpeg"), "exit 255");
            assert_eq!(p.auto().await, installed("9.0.2-fs1", Some("9.0.2-fs1")));
            assert_eq!(p.auto().await, up_to_date("9.0.2-fs1"));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn не_запустилось_сейчас_встанет_в_другой_раз() {
            let p = Publisher::new("managed-blocked");
            // Антивирус держит файл: первый запуск падает
            let mark = p.root.join("first-run");
            let once = format!("[ -e '{0}' ] || {{ : > '{0}'; exit 126; }}", mark.display());
            let zip = ffmpeg_zip(&program(LGPL_VERSION, LGPL_L, &once), &program(FFPROBE_VERSION, FFPROBE_L, ""));
            p.publish(70, ffmpeg("9.0.2-fs1"), zip, |_| {});
            let got = p.auto().await;
            assert!(matches!(got, SyncResult::Failed { reason: UpdateFailure::Blocked, .. }), "{got:?}");
            assert_eq!(p.auto().await, installed("9.0.2-fs1", None));
            assert_eq!(p.server.requests().iter().filter(|r| r.contains(".zip")).count(), 1, "архив уже был");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn мажорная_версия_deno_ждёт_обновления_приложения() {
            let p = Publisher::new("managed-deno-major");
            let dir = p.store().version_dir("deno", "2.9.8");
            std::fs::create_dir_all(&dir).unwrap();
            p.store().activate("deno", "2.9.8", Default::default(), VersionMeta::default()).unwrap();
            p.publish(80, testkit::entry("deno", "3.0.0", "x"), zip_of(&[("deno", b"x")]), |_| {});
            skipped(&p.sync(ToolName::Deno, true).await, "major version");
        }

        #[cfg(target_os = "macos")]
        #[tokio::test(flavor = "multi_thread")]
        async fn deno_без_подписи_команды_не_запускается_ни_разу() {
            // Подпись манифеста и сумма верны, а deno в архиве чужой: codesign отвергает его ДО первого запуска.
            let p = Publisher::new("managed-deno-unsigned");
            let marker = p.root.join("EXECUTED");
            let body = format!("#!/bin/sh\necho \"$*\" >> '{}'\necho 'deno 2.9.7 (stable)'\n", marker.display());
            p.publish(61, testkit::entry("deno", "2.9.7", "x"), zip_of(&[("deno", body.as_bytes())]), |_| {});
            refused(&p.sync(ToolName::Deno, false).await, "code signature");
            assert!(!marker.exists(), "{:?}", std::fs::read_to_string(&marker));
            assert!(p.store().installed("deno").is_none());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn без_сети_честный_отказ_обоим() {
            let p = Publisher::new("managed-offline");
            let mut config = p.managed.config.clone();
            config.manifest_urls = vec!["http://127.0.0.1:9/tools-manifest.json".into()];
            let managed = Managed::new(Supply::new(&p.root), config);
            let report = managed.sync(SyncOptions::default(), &|_| {}).await;
            assert_eq!(report.results.len(), 2, "ffmpeg и deno — оба");
            for (_, got) in report.results {
                assert!(matches!(got, SyncResult::Failed { reason: UpdateFailure::Network, .. }), "{got:?}");
            }
        }
    }
}
