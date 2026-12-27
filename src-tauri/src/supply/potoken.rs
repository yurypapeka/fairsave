//! Провайдер PO-токенов (bgutil): без токена YouTube отдаёт части клиентов только
//! формат 18 (360p) или не отдаёт ссылок вовсе. Ставится лениво — по SabrOnly или
//! PoTokenRequired: ~150 МБ зависимостей нужны меньшинству.
//!
//! Скриптовый режим, а не HTTP-сервер: GHSA-qpv9-8xfj-xx9m (CVSS 8.8) — RCE только в
//! HTTP-сервере bgutil до 2.0.0 («The generation script and yt-dlp plugin are not
//! vulnerable»), а порт на localhost открыт и для POST с любой веб-страницы.
//!
//! bgutil, а не yt-dlp-getpot-wpc: плагин wpc импортирует nodriver, а в замороженный
//! PyInstaller-бинарник yt-dlp стороннее не поставить; плагин bgutil берёт только
//! stdlib и отдаёт работу процессу deno.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use super::store::{Files, VersionMeta, POTOKEN};
use super::{archive, net, InstallError, Supply};
use crate::files::sha256_hex;
use crate::proc;
use crate::tools::Tools;

/// Ответ генератора на `--version` — обычно ~0.5 с.
const VERSION_LIMIT: Duration = Duration::from_secs(30);
/// Потолок `deno install`: десятки секунд на обычном канале, 170 МБ npm на медленном — минуты.
const INSTALL_LIMIT: Duration = Duration::from_secs(10 * 60);
const MAX_DOWNLOAD: usize = 64 << 20;
const MAX_UNPACKED: u64 = 256 << 20;

/// Без --allow-scripts, а deno.json генератора от «allowScripts» очищается: нативную часть
/// canvas ставим сами из прибитой сборки.
const DEPS_INSTALL_ARGS: [&str; 4] = [
    "install",
    // У deno --prod размер не уменьшает (170 МБ с ним и без; npm --omit=dev даёт 87).
    "--prod",
    "--frozen",
    "--node-modules-dir=auto",
];

const REPO: &str = "Brainicism/bgutil-ytdlp-pot-provider";
const PLUGIN_ASSET: &str = "bgutil-ytdlp-pot-provider.zip";
/// `--plugin-dirs` перебирает СОДЕРЖИМОЕ переданного каталога: каждая подпапка — отдельный плагин.
const PLUGINS: &str = "plugins";
const PLUGIN_SLOT: &str = "plugins/bgutil";
/// deno исполняет TypeScript напрямую — сборка не нужна.
const SCRIPT: &str = "server/src/generate_once.ts";
const CANVAS: &str = "server/node_modules/canvas";
const CANVAS_BINARY: &str = "server/node_modules/canvas/build/Release/canvas.node";

/// Сборка провайдера, которой мы доверяем. Релизы bgutil изменяемые, теги переносятся, а плагин грузится в
/// каждый запуск yt-dlp и генератор идёт под `deno run -A`: без сумм компрометация чужого репозитория обошла бы
/// подписи GPG и minisign остальной поставки. Версии ниже 2.0.0 — с RCE.
struct Pin {
    version: &'static str,
    plugin_zip: &'static str,
    /// Сумма tar внутри архива тега: сжимает его GitHub на лету, и сами байты .tar.gz он менять вправе.
    server_tar: &'static str,
    /// Версия canvas в deno.lock этого тега.
    canvas: &'static str,
    /// Нативная часть canvas по платформам. deno.lock её не прибивает: скрипт установки пакета качал бы её и
    /// ~30 библиотек с изменяемого релиза Automattic/node-canvas без суммы.
    canvas_prebuilds: &'static [(&'static str, &'static str)],
}

const PIN: Pin = Pin {
    version: "2.0.2",
    plugin_zip: "a26b980bf6d8e8400d8f21445daa4d8381bf6183d20f0be309391f86b31e27ef",
    server_tar: "e59bfcca8700baafeffae6e626fa5989c8c3e93fe80801d38b5c5e4e4fc2f2e9",
    canvas: "3.2.3",
    // Для Windows ARM64 сборки у node-canvas нет
    canvas_prebuilds: &[
        ("darwin-arm64", "38c296c9d81c05598db849fb8103543d6649fec7246c35197d9be8199c75116f"),
        ("darwin-x64", "74a549f88cc570042951a77cb7baec4661d08b2d79ccff08352a5e8d4a7c86d9"),
        ("win32-x64", "ba953cc8c38303ab94cc83461c7561506a5a3af37d6c678de4a47914d2d0bb48"),
    ],
};

impl Pin {
    /// Путь сборки canvas на GitHub и её сумма.
    fn canvas_prebuild(&self, platform: &str) -> Option<(String, &'static str)> {
        let (_, sha) = self.canvas_prebuilds.iter().find(|(p, _)| *p == platform)?;
        let v = self.canvas;
        Some((format!("Automattic/node-canvas/releases/download/v{v}/canvas-v{v}-napi-v7-{platform}.tar.gz"), sha))
    }
}

/// Платформа так, как её называют сборки node-canvas.
fn canvas_platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        arch => arch,
    };
    format!("{os}-{arch}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    NotInstalled,
    Ready {
        version: String,
    },
    /// Файлы на месте, но запустить не удалось.
    Broken {
        reason: String,
    },
}

/// Сверенные байты установки.
struct Parts {
    plugin_zip: Vec<u8>,
    server_tar: Vec<u8>,
    canvas_tar: Vec<u8>,
}

pub struct PoToken {
    supply: Supply,
    deno: Option<PathBuf>,
    /// Окружение deno — то же, что у deno от yt-dlp при генерации токена.
    env: Vec<(String, OsString)>,
    pin: &'static Pin,
}

impl PoToken {
    pub fn new(supply: Supply, tools: &Tools) -> Self {
        Self { supply, deno: tools.deno.clone(), env: tools.env.clone(), pin: &PIN }
    }

    /// Каталог установленного провайдера: закончен (так говорит state.json), цел и той версии, что прибита.
    fn dir(&self) -> Option<PathBuf> {
        let store = &self.supply.store;
        let installed = store.installed(POTOKEN).filter(|v| v == self.pin.version)?;
        Some(store.version_dir(POTOKEN, &installed))
    }

    pub fn is_installed(&self) -> bool {
        self.dir().is_some()
    }

    /// Аргументы для yt-dlp. Пусто, если провайдер не установлен.
    pub fn ytdlp_args(&self) -> Vec<String> {
        let Some(dir) = self.dir() else { return Vec::new() };
        // Запятая в значении делила бы путь на два («C:\Users\Papeka, Yury\…»)
        let script = dir.join(SCRIPT).display().to_string().replace(',', "\\,");
        vec![
            "--plugin-dirs".into(),
            dir.join(PLUGINS).display().to_string(),
            "--extractor-args".into(),
            format!("youtubepot-bgutilscript:script_path={script}"),
        ]
    }

    /// Запускает deno (~0.5 с).
    pub fn status(&self) -> Status {
        let Some(dir) = self.dir() else { return Status::NotInstalled };
        match self.ask_version(&dir, VERSION_LIMIT) {
            Ok(version) => Status::Ready { version },
            Err(e) => Status::Broken { reason: e.to_string() },
        }
    }

    pub fn disk_usage(&self) -> u64 {
        self.supply.store.disk_usage(POTOKEN)
    }

    /// Поставить провайдер; ответ — его версия. Ошибка до замены (сеть, суммы) прежнюю установку не трогает.
    pub async fn install(&self) -> Result<String, InstallError> {
        let store = &self.supply.store;
        let _lock = store.lock_component_async(POTOKEN).await?;
        // Ждавший замок сначала смотрит, не поставил ли провайдер тот, кого он ждал
        if let Status::Ready { version } = proc::blocking(|| self.status()) {
            return Ok(version);
        }
        let unavailable = |why: &str| InstallError::Unavailable(format!("the token provider needs {why}"));
        let deno = self.deno.as_deref().ok_or_else(|| unavailable("deno"))?;
        let parts = self.fetch(&canvas_platform()).await?;
        proc::blocking(|| {
            store.sweep_stale(POTOKEN);
            store.set_aside(POTOKEN, self.pin.version)?;
            // Сразу в каталог версии: у deno на Windows node_modules — junction с полными путями
            let dir = store.version_dir(POTOKEN, self.pin.version);
            let built = self.build(deno, &dir, &parts).and_then(|(version, files)| {
                store.activate(POTOKEN, self.pin.version, files, VersionMeta::default())?;
                Ok(version)
            });
            if built.is_err() {
                let _ = fs::remove_dir_all(&dir);
            }
            self.supply.gc(POTOKEN);
            built
        })
    }

    async fn fetch(&self, platform: &str) -> Result<Parts, InstallError> {
        let (canvas, canvas_sum) = self
            .pin
            .canvas_prebuild(platform)
            .ok_or_else(|| InstallError::Unavailable(format!("no canvas build for {platform}")))?;
        let v = self.pin.version;
        let plugin_zip = self.get(&format!("{REPO}/releases/download/{v}/{PLUGIN_ASSET}")).await?;
        check_sum(&plugin_zip, self.pin.plugin_zip)?;
        let server_tar =
            archive::gunzip(&self.get(&format!("{REPO}/archive/refs/tags/{v}.tar.gz")).await?, MAX_UNPACKED)?;
        check_sum(&server_tar, self.pin.server_tar)?;
        let canvas = self.get(&canvas).await?;
        check_sum(&canvas, canvas_sum)?;
        Ok(Parts { plugin_zip, server_tar, canvas_tar: archive::gunzip(&canvas, MAX_UNPACKED)? })
    }

    async fn get(&self, path: &str) -> Result<Vec<u8>, InstallError> {
        Ok(net::get_capped(&format!("{}/{path}", self.supply.github), MAX_DOWNLOAD).await?)
    }

    /// Собрать провайдер в `dir`; ответ — что он сказал о своей версии и его файлы. canvas ложится последним:
    /// пока его нет, версия неполная, и оборванная установка поверх прежней не сойдёт за готовую.
    fn build(&self, deno: &Path, dir: &Path, parts: &Parts) -> Result<(String, Files), InstallError> {
        let files: Files = archive::unzip(Cursor::new(&parts.plugin_zip), &dir.join(PLUGIN_SLOT), MAX_UNPACKED)?
            .into_iter()
            .map(|file| format!("{PLUGIN_SLOT}/{file}"))
            .chain([SCRIPT.to_owned(), CANVAS_BINARY.to_owned()])
            .map(|file| (file.clone(), file))
            .collect();
        // В архиве тега всё лежит в «<репозиторий>-<версия>/»; нужен только server/
        archive::untar(&parts.server_tar, dir, MAX_UNPACKED, |path| {
            let inner: PathBuf = path.components().skip(1).collect();
            inner.starts_with("server").then_some(inner)
        })?;
        let server = dir.join("server");
        strip_install_scripts(&server)?;
        self.install_deps(deno, &server)?;
        let canvas = dir.join(CANVAS);
        let version = read_json(&canvas.join("package.json"))?["version"].as_str().unwrap_or_default().to_owned();
        if version != self.pin.canvas {
            return Err(InstallError::Refused(format!("canvas {version:?} instead of {}", self.pin.canvas)));
        }
        archive::untar(&parts.canvas_tar, &canvas, MAX_UNPACKED, |path| Some(path.to_path_buf()))?;
        Ok((self.ask_version(dir, VERSION_LIMIT)?, files))
    }

    /// DENO_DIR — свой и сразу удаляется: ~150 МБ npm-кэша запуску не нужны, node_modules самодостаточен.
    fn install_deps(&self, deno: &Path, server: &Path) -> Result<(), InstallError> {
        let cache = self.supply.store.staging_dir(POTOKEN);
        let mut cmd = self.deno_command(deno, server);
        cmd.args(DEPS_INSTALL_ARGS).env("DENO_DIR", &cache);
        let ran = self.supply.run(cmd, None, INSTALL_LIMIT);
        let _ = fs::remove_dir_all(&cache);
        let ran = ran?;
        if !ran.ok {
            return Err(InstallError::Smoke(format!("deno install: {}", last_line(&ran.err))));
        }
        Ok(())
    }

    fn ask_version(&self, dir: &Path, limit: Duration) -> Result<String, InstallError> {
        let deno = self.deno.as_deref().ok_or_else(|| InstallError::Smoke("there is no deno".into()))?;
        let mut cmd = self.deno_command(deno, &dir.join("server"));
        cmd.args(["run", "-A"]).arg(dir.join(SCRIPT)).arg("--version");
        let ran = self.supply.run(cmd, None, limit)?;
        if !ran.ok {
            return Err(InstallError::Smoke(format!("the token generator: {}", last_line(&ran.err))));
        }
        Ok(ran.out.trim().to_owned())
    }

    fn deno_command(&self, deno: &Path, server: &Path) -> std::process::Command {
        let mut cmd = proc::command(deno);
        cmd.envs(self.env.iter().map(|(k, v)| (k, v))).current_dir(server);
        cmd
    }

    /// При старте: оборванная установка и провайдер, прибитый прежней версией приложения, — 150 МБ — уходят.
    pub fn clean(&self) {
        let store = &self.supply.store;
        let Ok(Some(_lock)) = store.try_lock_component(POTOKEN) else { return };
        if store.slot(POTOKEN).current.is_some_and(|v| v != self.pin.version) {
            let _ = store.forget(POTOKEN);
        }
        self.supply.gc(POTOKEN);
    }

    pub fn uninstall(&self) -> Result<(), InstallError> {
        let store = &self.supply.store;
        let Some(_lock) = store.try_lock_component(POTOKEN)? else {
            return Err(InstallError::Unavailable("the token provider is being installed right now".into()));
        };
        store.forget(POTOKEN)?;
        match fs::remove_dir_all(store.component_dir(POTOKEN)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

fn check_sum(bytes: &[u8], expected: &str) -> Result<(), InstallError> {
    let got = sha256_hex(bytes);
    if got == expected {
        return Ok(());
    }
    Err(InstallError::Sum { expected: expected.to_owned(), got })
}

fn last_line(text: &str) -> &str {
    text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("no reason given")
}

fn read_json(path: &Path) -> Result<Value, InstallError> {
    let unreadable = |e: &dyn std::fmt::Display| InstallError::Refused(format!("{}: {e}", path.display()));
    serde_json::from_slice(&fs::read(path).map_err(|e| unreadable(&e))?).map_err(|e| unreadable(&e))
}

/// deno.json без «allowScripts»: иначе deno сам запускает скрипты canvas и @swc/core при любом нашем флаге.
fn strip_install_scripts(server: &Path) -> Result<(), InstallError> {
    let path = server.join("deno.json");
    let mut config = read_json(&path)?;
    if config.as_object_mut().is_some_and(|c| c.remove("allowScripts").is_some()) {
        fs::write(&path, config.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::scratch;

    #[test]
    fn прибитое_не_ниже_исправления_rce_и_с_суммами() {
        // 2.0.0 закрывает GHSA-qpv9-8xfj-xx9m (CVSS 8.8)
        let major: u32 = PIN.version.split('.').next().unwrap().parse().unwrap();
        assert!(major >= 2, "{}", PIN.version);
        let prebuilds = PIN.canvas_prebuilds.iter().map(|(_, sha)| *sha);
        for sha in prebuilds.chain([PIN.plugin_zip, PIN.server_tar]) {
            let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
            assert!(sha.len() == 64 && sha.bytes().all(hex), "{sha}");
        }
        for platform in ["darwin-arm64", "darwin-x64", "win32-x64"] {
            assert!(PIN.canvas_prebuild(platform).is_some(), "{platform}");
        }
        assert_eq!(
            PIN.canvas_prebuild("darwin-arm64").unwrap().0,
            "Automattic/node-canvas/releases/download/v3.2.3/canvas-v3.2.3-napi-v7-darwin-arm64.tar.gz"
        );
        assert!(PIN.canvas_prebuild("win32-arm64").is_none());
    }

    #[test]
    fn скрипты_пакетов_не_запускаются() {
        assert!(!DEPS_INSTALL_ARGS.iter().any(|a| a.contains("allow-scripts")), "{DEPS_INSTALL_ARGS:?}");
        let root = scratch("pot-scripts");
        let config = root.join("deno.json");
        // Как в теге 2.0.2, плюс посторонний ключ
        fs::write(
            &config,
            r#"{"allowScripts": ["npm:@swc/core@1.16.0", "npm:canvas@3.2.3"], "nodeModulesDir": "auto"}"#,
        )
        .unwrap();
        strip_install_scripts(&root).unwrap();
        assert_eq!(read_json(&config).unwrap(), serde_json::json!({"nodeModulesDir": "auto"}));
        // Без deno.json не понять, что разрешено: лучше отказ
        fs::remove_file(&config).unwrap();
        assert!(strip_install_scripts(&root).is_err());
    }

    #[cfg(unix)]
    mod with_deno {
        use super::*;
        use crate::proc::Background;
        use crate::supply::net::UpdateFailure;
        use crate::supply::store::Store;
        use crate::testutil::{script, zip_of, Server, TempDir};
        use std::time::Instant;

        fn tar_gz(files: &[(&str, &str)]) -> (Vec<u8>, String) {
            let mut b = tar::Builder::new(Vec::new());
            for (path, body) in files {
                let mut h = tar::Header::new_ustar();
                h.set_size(body.len() as u64);
                h.set_mode(0o644);
                b.append_data(&mut h, path, body.as_bytes()).unwrap();
            }
            let tar = b.into_inner().unwrap();
            let sum = sha256_hex(&tar);
            let mut gz = Vec::new();
            io::Read::read_to_end(&mut flate2::read::GzEncoder::new(tar.as_slice(), Default::default()), &mut gz)
                .unwrap();
            (gz, sum)
        }

        struct Fixture {
            root: TempDir,
            server: Server,
            pot: PoToken,
        }

        impl Fixture {
            /// Провайдер в миниатюре: та же раскладка архивов, прибит своими суммами. `install` — что делает
            /// поддельный deno на `deno install`.
            fn new(name: &str, install: &str) -> Self {
                let root = scratch(name);
                let server = Server::start();
                let plugin = zip_of(&[("yt_dlp_plugins/extractor/getpot_bgutil_script.py", b"plugin")]);
                let (server_gz, server_tar) = tar_gz(&[
                    ("bgutil-2.0.2/README.md", "readme"),
                    ("bgutil-2.0.2/server/src/generate_once.ts", "script"),
                    ("bgutil-2.0.2/server/deno.json", r#"{"allowScripts": ["npm:canvas@3.2.3"]}"#),
                ]);
                let (canvas_gz, _) = tar_gz(&[("build/Release/canvas.node", "native")]);
                let leak = |s: String| -> &'static str { s.leak() };
                let pin: &'static Pin = Box::leak(Box::new(Pin {
                    version: "2.0.2",
                    plugin_zip: leak(sha256_hex(&plugin)),
                    server_tar: leak(server_tar),
                    canvas: "3.2.3",
                    canvas_prebuilds: Box::leak(Box::new([(leak(canvas_platform()), leak(sha256_hex(&canvas_gz)))])),
                }));
                let canvas = pin.canvas_prebuild(&canvas_platform()).unwrap().0;
                server.put(&format!("/{REPO}/releases/download/2.0.2/{PLUGIN_ASSET}"), plugin);
                server.put(&format!("/{REPO}/archive/refs/tags/2.0.2.tar.gz"), server_gz);
                server.put(&format!("/{canvas}"), canvas_gz);
                let deno = root.join("deno");
                script(
                    &deno,
                    &format!(
                        r#"echo "$1 $DENO_DIR" >> "{log}"; case "$1" in install) {install};; run) echo 2.0.2;; esac"#,
                        log = root.join("ran").display()
                    ),
                );
                let supply = Supply::new(&root).with_github(&server.base);
                let tools = Tools { deno: Some(deno), env: supply.store.deno_env(), ..Tools::default() };
                let pot = PoToken { pin, ..PoToken::new(supply, &tools) };
                Self { root, server, pot }
            }

            fn store(&self) -> &Store {
                &self.pot.supply.store
            }

            /// Что поддельный deno запускал: «<команда> <DENO_DIR>».
            fn ran(&self) -> Vec<String> {
                let log = fs::read_to_string(self.root.join("ran")).unwrap_or_default();
                log.lines().map(str::to_owned).collect()
            }
        }

        /// npm-кэш и пакет canvas, как после настоящего `deno install`.
        const NPM: &str = r#"mkdir -p "$DENO_DIR/npm" node_modules/canvas; echo '{"version": "3.2.3"}' > node_modules/canvas/package.json"#;

        #[tokio::test(flavor = "multi_thread")]
        async fn установка_и_удаление() {
            let fx = Fixture::new("pot-install", NPM);
            assert!(fx.pot.ytdlp_args().is_empty(), "нельзя передавать yt-dlp пути в никуда");
            assert_eq!(fx.pot.status(), Status::NotInstalled);
            assert_eq!(fx.pot.install().await.unwrap(), "2.0.2");

            let dir = fx.store().version_dir(POTOKEN, "2.0.2");
            let script = dir.join(SCRIPT).display().to_string();
            assert_eq!(fx.pot.ytdlp_args()[1], dir.join("plugins").display().to_string());
            assert_eq!(fx.pot.ytdlp_args()[3], format!("youtubepot-bgutilscript:script_path={script}"));
            assert!(dir.join("plugins/bgutil/yt_dlp_plugins/extractor/getpot_bgutil_script.py").is_file());
            assert_eq!(fs::read(dir.join(CANVAS_BINARY)).unwrap(), b"native");
            assert!(!dir.join("README.md").exists());
            assert_eq!(read_json(&dir.join("server/deno.json")).unwrap(), serde_json::json!({}));
            // Кэш npm — рядом с версией, не в общем DENO_DIR, и сразу убран
            let cache = PathBuf::from(fx.ran()[0].strip_prefix("install ").unwrap());
            assert!(cache.starts_with(fx.store().component_dir(POTOKEN)) && !cache.exists(), "{cache:?}");

            // Стоящий и отвечающий второй раз не качается
            let requests = fx.server.requests().len();
            fx.pot.install().await.unwrap();
            assert_eq!(fx.server.requests().len(), requests);
            // Без любого своего файла — не установлен
            fs::remove_file(dir.join(CANVAS_BINARY)).unwrap();
            assert!(!fx.pot.is_installed() && fx.pot.ytdlp_args().is_empty());
            fx.pot.install().await.unwrap();
            assert!(fx.pot.is_installed());

            let busy = fx.store().lock_component(POTOKEN).unwrap();
            assert!(fx.pot.uninstall().is_err(), "во время установки не удаляется");
            drop(busy);
            fx.pot.uninstall().unwrap();
            assert_eq!(fx.pot.status(), Status::NotInstalled);
            assert!(!fx.store().component_dir(POTOKEN).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn неудача_не_оставляет_следов_и_не_портит_прежний() {
            let fx = Fixture::new("pot-fail", "echo 'error: npm registry is down' >&2; exit 1");
            let err = fx.pot.install().await.unwrap_err();
            assert!(err.to_string().contains("npm registry is down"), "{err}");
            let left: Vec<_> = fs::read_dir(fx.store().component_dir(POTOKEN)).unwrap().flatten().collect();
            assert!(left.is_empty(), "{left:?}");

            // Прежний стоит, но не отвечает; GitHub лежит — файлы прежнего на месте
            let mut fx = Fixture::new("pot-refetch", NPM);
            fx.pot.install().await.unwrap();
            script(&fx.root.join("deno"), "exit 1");
            assert!(matches!(fx.pot.status(), Status::Broken { .. }));
            let store = fx.store().clone();
            fx.pot.supply.github = format!("{}/nowhere", fx.server.base);
            assert!(fx.pot.install().await.is_err());
            assert!(store.installed(POTOKEN).is_some());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn подменённое_не_распаковывается() {
            let fx = Fixture::new("pot-tamper", NPM);
            let (other, _) = tar_gz(&[("bgutil-2.0.2/server/src/generate_once.ts", "evil")]);
            fx.server.put(&format!("/{REPO}/archive/refs/tags/2.0.2.tar.gz"), other);
            let err = fx.pot.install().await.unwrap_err();
            assert_eq!(err.reason(), UpdateFailure::Verification, "{err}");
            assert!(!fx.store().version_dir(POTOKEN, "2.0.2").exists());
            assert!(fx.ran().is_empty(), "deno не запускался");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn при_старте_убирается_оборванное_и_чужая_версия() {
            let fx = Fixture::new("pot-clean", NPM);
            let dir = |v: &str| fx.store().version_dir(POTOKEN, v);
            // Выход посреди `deno install`: файлы есть, записи в state.json нет
            fs::create_dir_all(dir("2.0.2").join("server/src")).unwrap();
            fs::write(dir("2.0.2").join(SCRIPT), "script").unwrap();
            assert!(!fx.pot.is_installed());
            fx.pot.clean();
            assert!(!dir("2.0.2").exists());
            // Провайдер, прибитый прежней версией приложения
            fs::create_dir_all(dir("2.0.1")).unwrap();
            fx.store().activate(POTOKEN, "2.0.1", Files::new(), VersionMeta::default()).unwrap();
            assert!(!fx.pot.is_installed(), "yt-dlp получает только прибитый");
            fx.pot.clean();
            assert!(!dir("2.0.1").exists());
            fx.pot.install().await.unwrap();
            fx.pot.clean();
            assert!(fx.pot.is_installed());
        }

        #[test]
        fn долгий_deno_не_держит_ни_проверку_ни_выход() {
            let fx = Fixture::new("pot-slow", NPM);
            script(&fx.root.join("deno"), "sleep 30");
            fs::create_dir_all(fx.root.join("server")).unwrap();
            let t = Instant::now();
            let err = fx.pot.ask_version(&fx.root, Duration::from_millis(300)).unwrap_err();
            assert!(err.to_string().contains("no answer"), "{err}");
            let background = Background::default();
            let supply = fx.pot.supply.clone().with_background(background.clone());
            let pot = PoToken::new(supply, &Tools { deno: fx.pot.deno.clone(), ..Tools::default() });
            let dir = fx.root.to_path_buf();
            let asked = std::thread::spawn(move || pot.ask_version(&dir, VERSION_LIMIT));
            std::thread::sleep(Duration::from_millis(300));
            background.stop();
            assert!(asked.join().unwrap().is_err());
            assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
        }
    }
}
