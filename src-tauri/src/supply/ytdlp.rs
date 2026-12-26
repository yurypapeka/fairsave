//! yt-dlp: обновление с upstream по подписи, версии — в хранилище (`tools/ytdlp/<тег>/`).
//!
//! Качаем при запуске, а не кладём в бандл: подписанный бандл мутировать нельзя;
//! официальные сборки содержат GPL-код (mutagen), и мы их не распространяем; yt-dlp
//! ломается вслед за YouTube чаще, чем выходят релизы приложения.
//!
//! Цепочка доверия (своя у yt-dlp, манифест FairSave её не заменяет):
//!   встроенный публичный ключ (пин по отпечатку)
//!     -> подпись SHA2-256SUMS.sig
//!       -> манифест SHA2-256SUMS
//!         -> sha256 самого архива
//!
//! Тег в неё не входит: он из редиректа, а в SHA2-256SUMS версии нет. Поэтому бинарник обязан назвать ровно
//! его, а сам тег — быть не ниже [`MIN_YTDLP`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::net::{self, UpdateFailure};
use super::store::{Slot, VersionMeta, YTDLP};
use super::{InstallError, Package, Payload, Step, Supply};
use crate::extract::{scrub, usable_format_count, Failure};
use crate::proc;
use crate::tools::Tools;

/// Отпечаток ключа подписи yt-dlp. Пин обязателен: ключ, скачанный рядом с подписью,
/// замыкает цепочку доверия саму на себя.
pub const SIGNING_FINGERPRINT: &str = "AC0CBBE6848D6A873464AF4E57CF65933B5A7581";

const SIGNING_KEY: &str = include_str!("../../keys/yt-dlp-signing.asc");

/// Старше не ставим: старый выпуск подписан так же честно, и тот, кто отвечает вместо GitHub, мог бы выдать
/// его за последний — с известными уязвимостями и без наших флагов. Поднимать с каждым выпуском приложения
/// (как `min_serial` в config.rs): предпоследняя версия на тот день.
const MIN_YTDLP: &str = "2026.12.06";

/// Первый запуск свежего onedir под нагрузкой — до 2.7 с.
const START_LIMIT: Duration = Duration::from_secs(30);
const MAX_SUMS: usize = 256 * 1024;
/// Распакованный onedir — 124 МБ.
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Стабильные релизы. Могут отставать от фиксов на недели.
    Stable,
    /// Ночные сборки. В поломки YouTube фикс живёт здесь днями до попадания в stable.
    Nightly,
}

impl Channel {
    pub fn repo(self) -> &'static str {
        match self {
            Channel::Stable => "yt-dlp/yt-dlp",
            Channel::Nightly => "yt-dlp/yt-dlp-nightly-builds",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
        }
    }

    /// Канал, в котором вышла версия: у ночной четвёртая часть — время сборки (`2026.08.19.232045`), у
    /// стабильной её нет или это номер исправления (`2021.02.04.1`).
    fn of(version: &str) -> Self {
        match version.split('.').nth(3) {
            Some(time) if time.len() > 2 => Channel::Nightly,
            _ => Channel::Stable,
        }
    }
}

/// Архив и исполняемый файл для этой платформы. onedir, а не onefile: onefile
/// распаковывает себя в temp при каждом запуске (6.4 с против 0.18 с). У Windows ARM есть и своя
/// сборка (yt-dlp_win_arm64.zip) — там пока x64 под эмуляцией.
#[cfg(target_os = "macos")]
pub const ASSET: (&str, &str) = ("yt-dlp_macos.zip", "yt-dlp_macos");
#[cfg(target_os = "windows")]
pub const ASSET: (&str, &str) = ("yt-dlp_win.zip", "yt-dlp.exe");
#[cfg(all(unix, not(target_os = "macos")))]
pub const ASSET: (&str, &str) = ("yt-dlp_linux.zip", "yt-dlp_linux");

/// Логическое имя файла yt-dlp в карте файлов хранилища.
pub const FILE: &str = "yt-dlp";

const SUMS: &str = "SHA2-256SUMS";
const SUMS_SIG: &str = "SHA2-256SUMS.sig";

#[derive(Debug, Clone)]
pub enum Outcome {
    UpToDate { version: String },
    Updated { to: String },
}

/// Фаза обновления для окна (UpdatePhase в contract.ts).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum UpdatePhase {
    Idle,
    Checking,
    Downloading {
        done: u64,
        total: Option<u64>,
    },
    /// Подпись, сумма, распаковка и канарейка.
    Verifying,
    Updated {
        from: Option<String>,
        to: String,
    },
    UpToDate {
        version: String,
    },
    Failed {
        reason: UpdateFailure,
        message: String,
    },
}

impl UpdatePhase {
    pub fn failed(e: &InstallError) -> Self {
        UpdatePhase::Failed { reason: e.reason(), message: e.to_string() }
    }
}

pub struct Updater {
    supply: Supply,
}

impl Updater {
    pub fn new(supply: Supply) -> Self {
        Self { supply }
    }

    /// Путь к исполняемому файлу активной версии. Не установлен — путь, которого
    /// нет (вызывающие проверяют `is_installed`, а запуск отказывает честно).
    pub fn exe(&self) -> PathBuf {
        let store = &self.supply.store;
        store.resolve(YTDLP, FILE).unwrap_or_else(|| store.component_dir(YTDLP).join(ASSET.1))
    }

    /// Каталог активной версии — его держат идущие задания.
    pub fn current_dir(&self) -> Option<PathBuf> {
        self.supply.store.resolve(YTDLP, FILE)?.parent().map(Path::to_path_buf)
    }

    pub fn is_installed(&self) -> bool {
        self.installed_version().is_some()
    }

    pub fn installed_version(&self) -> Option<String> {
        self.supply.store.installed(YTDLP)
    }

    /// Версия в слоте отката, если её каталог цел.
    pub fn rollback_version(&self) -> Option<String> {
        self.supply.store.previous_of(YTDLP, &self.supply.store.slot(YTDLP))
    }

    /// Сохранённый канал. По умолчанию — stable.
    pub fn channel(&self) -> Channel {
        match self.supply.store.slot(YTDLP).channel.as_deref() {
            Some("nightly") => Channel::Nightly,
            _ => Channel::Stable,
        }
    }

    pub fn set_channel(&self, channel: Channel) -> Result<(), InstallError> {
        Ok(self.supply.store.set_channel(YTDLP, Some(channel.as_str()))?)
    }

    /// Вернуть предыдущую версию: yt-dlp регрессирует и от собственных фиксов. Тег, с
    /// которого откатились, автообновление пропускает, пока не выйдет другой.
    pub async fn rollback(&self) -> Result<(), InstallError> {
        let _lock = self.supply.store.lock_component_async(YTDLP).await?;
        match self.supply.store.rollback(YTDLP)? {
            Some(_) => Ok(()),
            None => Err(InstallError::Unavailable("there is no previous version of yt-dlp".into())),
        }
    }

    /// Убедиться, что установлена свежая версия; итоговую фазу выставляет вызывающий —
    /// у него есть Outcome. Под межпроцессным замком компонента: ждавший видит то, что
    /// поставил тот, кого он ждал, и не качает второй раз.
    pub async fn ensure_current(
        &self,
        channel: Channel,
        manual: bool,
        on_phase: &(dyn Fn(UpdatePhase) + Send + Sync),
    ) -> Result<Outcome, InstallError> {
        let store = &self.supply.store;
        let _lock = store.lock_component_async(YTDLP).await?;
        // Под замком любой `.staging-*` — брошенная распаковка упавшего процесса.
        proc::blocking(|| store.sweep_stale(YTDLP));
        on_phase(UpdatePhase::Checking);
        let latest = net::latest_tag(&self.supply.github, channel.repo(), SUMS).await?;
        let latest = latest.ok_or_else(|| InstallError::Unavailable("the latest yt-dlp release has no tag".into()))?;
        let slot = store.try_slot(YTDLP)?;
        let installed = store.current_of(YTDLP, &slot);
        let (tag, channel) = match decide(installed.as_deref(), &latest, &slot, manual) {
            Plan::Install => (latest, channel),
            Plan::Refuse => {
                return Err(InstallError::Untrusted(format!(
                    "the latest yt-dlp is said to be {latest}, older than {MIN_YTDLP}"
                )))
            }
            // Файлы на месте, но программа не отвечает (антивирус подменил библиотеку, питание пропало посреди
            // записи) — та же версия заново
            Plan::Keep(v) if proc::blocking(|| self.version_of(&self.exe())).is_ok_and(|got| got == v) => {
                store.clear_parts(YTDLP, None);
                return Ok(Outcome::UpToDate { version: v });
            }
            Plan::Keep(v) => {
                let channel = Channel::of(&v);
                (v, channel)
            }
        };
        // Человек и починка отказа берут последнюю, какая она ни есть
        let working = installed.filter(|v| !manual && *v != tag);
        self.install(channel.repo(), &tag, working, on_phase).await
    }

    /// `working` — стоящая версия, с которой на сломанную не уходим.
    async fn install(
        &self,
        repo: &str,
        tag: &str,
        working: Option<String>,
        on_phase: &(dyn Fn(UpdatePhase) + Send + Sync),
    ) -> Result<Outcome, InstallError> {
        let url = |file: &str| format!("{}/{repo}/releases/download/{tag}/{file}", self.supply.github);
        let sums = net::get_capped(&url(SUMS), MAX_SUMS).await?;
        let sig = net::get_capped(&url(SUMS_SIG), MAX_SUMS).await?;
        verify_sums(&sums, &sig)?;
        let sha256 = checksum_for(&String::from_utf8_lossy(&sums), ASSET.0)
            .ok_or_else(|| InstallError::Untrusted(format!("no sha256 for {} in {SUMS} of {tag}", ASSET.0)))?;
        let pkg = Package {
            name: YTDLP,
            version: tag,
            urls: &[url(ASSET.0)],
            sha256: &sha256,
            size: None,
            max_unpacked: MAX_UNPACKED,
            meta: VersionMeta {
                license: Some(super::licenses::YTDLP_BUNDLE_LICENSE.into()),
                source: Some(format!("https://github.com/{}", Channel::Stable.repo())),
                reports: None,
            },
        };
        let on_step = |step| {
            on_phase(match step {
                Step::Downloading { done, total } => UpdatePhase::Downloading { done, total },
                Step::Verifying => UpdatePhase::Verifying,
            })
        };
        let mut regressed = false;
        let check = |dir: &Path| {
            // Исполняемый файл сейчас в корне архива рядом с _internal, но на это не опираемся — ищем.
            let exe = find_executable(dir, ASSET.1, 3)
                .ok_or_else(|| InstallError::Refused(format!("no {} in the archive", ASSET.1)))?;
            self.check(&exe, tag)?;
            if let Some(why) = working.as_ref().and_then(|_| self.regression(&exe)) {
                eprintln!("[fairsave] yt-dlp {tag} is not taken: {why}");
                regressed = true;
                return Err(InstallError::Smoke(why));
            }
            let files = [(FILE.to_owned(), ASSET.1.to_owned())].into();
            Ok(Payload { dir: exe.parent().unwrap_or(dir).to_path_buf(), files })
        };
        match self.supply.install(&pkg, &on_step, check).await {
            Err(_) if regressed => Ok(Outcome::UpToDate { version: working.unwrap_or_default() }),
            done => done.map(|()| Outcome::Updated { to: tag.to_owned() }),
        }
    }

    /// Скачанное запускается, называет ровно тот тег, под которым его ставим, и понимает наши флаги (на
    /// незнакомый yt-dlp отвечает ошибкой разбора, без отладочного заголовка). Без сверки тег «2099.01.01» со
    /// старым подписанным бинарником держал бы запрет понижения вечно. У yt-dlp тег и `__version__` — одна
    /// строка (setup_variables.py).
    fn check(&self, exe: &Path, tag: &str) -> Result<(), InstallError> {
        let version = self.version_of(exe)?;
        if version != tag {
            return Err(InstallError::Refused(format!("the release {tag} contains yt-dlp {version:?}")));
        }
        let mut cmd = self.tools().ytdlp(exe.to_path_buf()).command();
        cmd.arg("-v");
        let ran = self.supply.run(cmd, None, START_LIMIT)?;
        if !ran.err.contains("[debug] exe versions: ") {
            return Err(InstallError::Refused(format!("yt-dlp {tag} rejects our flags: {}", scrub(ran.err.trim()))));
        }
        Ok(())
    }

    fn version_of(&self, exe: &Path) -> Result<String, InstallError> {
        let mut cmd = proc::command(exe);
        cmd.arg("--version");
        let ran = self.supply.run(cmd, None, START_LIMIT)?;
        if !ran.ok {
            return Err(InstallError::Smoke(format!("yt-dlp --version failed: {}", ran.err.trim())));
        }
        Ok(ran.out.trim().to_owned())
    }

    /// Почему новая версия хуже стоящей: YouTube она не читает, а стоящая читает. yt-dlp ломается и от
    /// собственных фиксов, а исправление выходит через день-два: до него работает прежняя.
    fn regression(&self, new: &Path) -> Option<String> {
        let why = self.canary(new).err()?;
        self.canary(&self.exe()).is_ok().then_some(why)
    }

    /// Настоящее извлечение: ловит то, что --version пропускает (сломанный экстрактор, несовпадение yt-dlp-ejs).
    /// Отвалившаяся сеть — не отказ: бинарник ни при чём.
    fn canary(&self, exe: &Path) -> Result<(), String> {
        // Big Buck Bunny (Blender Foundation, CC-BY): живёт с 2014 года.
        const PROBE: &str = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
        let mut cmd = self.tools().ytdlp(exe.to_path_buf()).command();
        cmd.args(["--no-cache-dir", "-J", "--no-playlist", "--", PROBE]);
        let ran = self.supply.run(cmd, None, Duration::from_secs(90)).map_err(|e| e.to_string())?;
        if !ran.ok {
            return match Failure::classify(&ran.err) {
                Failure::Network => Ok(()),
                failure => Err(format!("{failure:?} ({})", scrub(ran.err.trim()))),
            };
        }
        let meta: serde_json::Value = serde_json::from_str(ran.out.trim()).map_err(|e| format!("no JSON: {e}"))?;
        // Форматы без URL бесполезны — именно так выглядит SABR-блокировка.
        if usable_format_count(&meta["formats"]) == 0 {
            return Err("no format has a URL".into());
        }
        Ok(())
    }

    /// На момент проверки, а не создания: yt-dlp ставится параллельно с ffmpeg и deno.
    fn tools(&self) -> Tools {
        Tools::installed(&self.supply.store)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Plan {
    Keep(String),
    Install,
    /// Подлинный, но слишком старый: повтор.
    Refuse,
}

/// Что делать с последним тегом канала. Понижения нет: ночная 2026.08.19.232045 новее стабильной 2026.08.19, и
/// проверка stable её не откатит; стабильная возьмёт своё, когда станет новее. Тег, который не прошёл проверку
/// здесь, повторяет только человек, а тот, с которого откатились, не ставится, пока не выйдет другой.
fn decide(installed: Option<&str>, latest: &str, slot: &Slot, manual: bool) -> Plan {
    if let Some(v) = installed {
        let left = slot.previous.as_deref() == Some(latest);
        if version_ge(v, latest) || (slot.rejected(latest) && (left || !manual)) {
            return Plan::Keep(v.to_owned());
        }
    }
    if version_ge(latest, MIN_YTDLP) {
        Plan::Install
    } else {
        Plan::Refuse
    }
}

/// Версии yt-dlp — числа через точку; у nightly есть четвёртое (время сборки).
/// Если хоть одна не разбирается — считаем «не новее», кроме точного совпадения.
fn version_ge(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> { v.trim().split('.').map(|p| p.parse().ok()).collect() };
    a == b || matches!((parse(a), parse(b)), (Some(a), Some(b)) if a >= b)
}

/// Проверить подпись сумм встроенным ключом.
fn verify_sums(sums: &[u8], signature: &[u8]) -> Result<(), InstallError> {
    use pgp::composed::{Deserializable, SignedPublicKey};
    use pgp::packet::{Packet, PacketParser};
    use pgp::types::KeyDetails;

    let bad = |why: String| InstallError::Untrusted(format!("bad signature of {SUMS}: {why}"));
    let (key, _) = SignedPublicKey::from_string(SIGNING_KEY).map_err(|e| bad(format!("built-in key: {e}")))?;
    // Пин: ключ в бинарнике должен быть именно тем, которого мы ждём.
    let fingerprint = hex::encode_upper(key.fingerprint().as_bytes());
    if fingerprint != SIGNING_FINGERPRINT {
        return Err(bad(format!("the built-in key is {fingerprint}, not {SIGNING_FINGERPRINT}")));
    }
    // Подпись бинарная (не armored) — разбираем пакеты напрямую.
    for packet in PacketParser::new(signature) {
        match packet.map_err(|e| bad(e.to_string()))? {
            Packet::Signature(sig) if sig.verify(&key.primary_key, sums).is_ok() => return Ok(()),
            _ => {}
        }
    }
    Err(bad("the key did not confirm it".into()))
}

/// Вытащить sha256 для конкретного файла из строк вида "<hash>  <name>"; sha256sum помечает бинарный режим
/// звёздочкой перед именем.
fn checksum_for(sums: &str, asset: &str) -> Option<String> {
    let hash = sums.lines().find_map(|line| {
        let (hash, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == asset).then_some(hash)
    })?;
    (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then(|| hash.to_ascii_lowercase())
}

fn find_executable(dir: &Path, name: &str, depth: u8) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let deeper = depth.checked_sub(1)?;
    let subdirs = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir());
    subdirs.into_iter().find_map(|d| find_executable(&d, name, deeper))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testutil::{scratch, stored, Send, Server};

    const SUMS_08_19: &[u8] = include_bytes!("../../tests/fixtures/yt-dlp-2026.08.19-SHA2-256SUMS");
    const SIG_08_19: &[u8] = include_bytes!("../../tests/fixtures/yt-dlp-2026.08.19-SHA2-256SUMS.sig");

    fn updater(root: &Path) -> Updater {
        Updater::new(Supply::new(root))
    }

    /// Настоящий заголовок `-v`: по нему проверка узнаёт, что yt-dlp понял наши флаги.
    #[cfg(unix)]
    fn fake_ytdlp(path: &Path, version: &str) {
        let body = format!(
            r#"case "$*" in --version) echo {version};; *-v) echo "[debug] exe versions: none" >&2; exit 2;; *) echo "{{}}";; esac"#
        );
        crate::testutil::script(path, &body);
    }

    #[cfg(unix)]
    #[test]
    fn тег_из_редиректа_сверяется_с_бинарником() {
        // Как настоящий 2026.07.04: `--version` печатает ровно тег.
        let dir = scratch("ytdlp-tag");
        let (u, exe) = (updater(&dir), dir.join(ASSET.1));
        fake_ytdlp(&exe, "2026.07.04");
        u.check(&exe, "2026.07.04").unwrap();
        let err = u.check(&exe, "2099.01.01").unwrap_err();
        assert_eq!(err.to_string(), r#"the release 2099.01.01 contains yt-dlp "2026.07.04""#);
        assert_eq!(err.reason(), UpdateFailure::Verification, "подмена, а не «не запускается»");
        // Выпуск, который не знает наших флагов, выходит с кодом 2 без заголовка
        crate::testutil::script(
            &exe,
            r#"[ "$1" = --version ] && echo 2026.07.04 || { echo "error: no such option" >&2; exit 2; }"#,
        );
        let err = u.check(&exe, "2026.07.04").unwrap_err();
        assert_eq!(err.to_string(), "yt-dlp 2026.07.04 rejects our flags: error: no such option");
    }

    #[cfg(unix)]
    #[test]
    fn на_сломанную_версию_с_рабочей_не_переходит() {
        const WORKS: &str = r#"echo '{"formats": [{"format_id": "299", "url": "https://x/"}]}'"#;
        const BROKEN: &str = "echo 'ERROR: [youtube] aqz-KE-bpKQ: Requested format is not available' >&2; exit 1";
        const OFFLINE: &str = "echo 'ERROR: [youtube] aqz-KE-bpKQ: Unable to download API page: \
            <urlopen error [Errno 8] nodename nor servname provided, or not known>' >&2; exit 1";
        const NO_URL: &str = r#"echo '{"formats": [{"format_id": "299"}]}'"#;
        let cases = [
            ("новая сломана, стоящая работает", BROKEN, WORKS, true),
            ("у новой форматы без ссылок", NO_URL, WORKS, true),
            ("не читают обе: дело не в версии", BROKEN, BROKEN, false),
            ("новая работает", WORKS, BROKEN, false),
            ("нет связи", OFFLINE, WORKS, false),
        ];
        let root = scratch("ytdlp-regression");
        let (u, new) = (updater(&root), root.join(ASSET.1));
        stored(&u.supply.store, YTDLP, "2026.12.06");
        for (label, new_body, old_body, regressed) in cases {
            crate::testutil::script(&new, new_body);
            crate::testutil::script(&u.exe(), old_body);
            assert_eq!(u.regression(&new).is_some(), regressed, "{label}: {:?}", u.regression(&new));
        }
    }

    #[test]
    fn пропавший_бинарник_не_установлен() {
        // Защитник Windows унёс yt-dlp.exe в карантин
        let root = scratch("ytdlp-broken");
        let u = updater(&root);
        stored(&u.supply.store, YTDLP, "2026.08.19");
        assert_eq!(u.installed_version().as_deref(), Some("2026.08.19"));
        fs::remove_file(u.exe()).unwrap();
        assert!(!u.is_installed());
    }

    #[test]
    fn настоящие_суммы_yt_dlp_проверяются_без_сети() {
        verify_sums(SUMS_08_19, SIG_08_19).expect("подлинная подпись");
        assert_eq!(
            checksum_for(&String::from_utf8_lossy(SUMS_08_19), "yt-dlp_macos.zip").as_deref(),
            Some("07e54b0865303c864006925913bce2604f8ee8cc6f18699bac9c309f9328a6d8")
        );
        let mut bad = SUMS_08_19.to_vec();
        let i = bad.iter().position(|&b| b == b'0').unwrap();
        bad[i] = b'1';
        let err = verify_sums(&bad, SIG_08_19).unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Verification, "подделанные суммы: {err}");
        let mut sig = SIG_08_19.to_vec();
        let last = sig.len() - 1;
        sig[last] ^= 0xff;
        assert!(verify_sums(SUMS_08_19, &sig).is_err(), "битая подпись");
        assert!(verify_sums(SUMS_08_19, b"").is_err(), "пустая подпись");
        let other = b"07e54b0865303c864006925913bce2604f8ee8cc6f18699bac9c309f9328a6d8  yt-dlp_macos.zip\n";
        assert!(verify_sums(other, SIG_08_19).is_err(), "подпись от другого документа");
    }

    /// Сервер вместо GitHub: последний выпуск канала — `tag`.
    fn github(tag: &str) -> Server {
        let server = Server::start();
        for repo in [Channel::Stable.repo(), Channel::Nightly.repo()] {
            let at = |t: &str, file: &str| format!("/{repo}/releases/{t}/{file}");
            server.put_as(
                &at("latest/download", SUMS),
                server.url(&at(&format!("download/{tag}"), SUMS)),
                Send::Redirect,
            );
            server.put(&at(&format!("download/{tag}"), SUMS), SUMS_08_19);
            server.put(&at(&format!("download/{tag}"), SUMS_SIG), SIG_08_19);
            server.put(&at(&format!("download/{tag}"), ASSET.0), b"not the signed archive".to_vec());
        }
        server
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn подменённый_архив_и_старый_выпуск_не_ставятся() {
        let root = scratch("ytdlp-github");
        let mut u = updater(&root);
        // Подлинные суммы и подпись, но архив — не тот
        let server = github("2099.01.01");
        u.supply.github.clone_from(&server.base);
        let err = u.ensure_current(Channel::Stable, true, &|_| {}).await.unwrap_err();
        assert!(matches!(err, InstallError::AllSources { reason: UpdateFailure::Verification, .. }), "{err}");
        assert!(!u.is_installed());
        // Настоящий старый выпуск со своей честной подписью: до загрузки дело не доходит
        let server = github("2024.04.09");
        u.supply.github.clone_from(&server.base);
        let err = u.ensure_current(Channel::Stable, false, &|_| {}).await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Verification, "{err}");
        assert_eq!(server.requests(), ["/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS"]);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn версия_которая_не_отвечает_ставится_заново() {
        // Файлы на месте, а программа падает: антивирус унёс библиотеку из _internal
        let root = scratch("ytdlp-damaged");
        let mut u = updater(&root);
        let server = github("2026.12.06");
        u.supply.github.clone_from(&server.base);
        stored(&u.supply.store, YTDLP, "2026.12.06.232045");
        fake_ytdlp(&u.exe(), "2026.12.06.232045");
        let up = u.ensure_current(Channel::Stable, false, &|_| {}).await.unwrap();
        assert!(matches!(up, Outcome::UpToDate { version } if version == "2026.12.06.232045"));
        assert_eq!(server.requests().len(), 1, "рабочая версия ничего не качает");
        crate::testutil::script(&u.exe(), "exit 255");
        assert!(u.ensure_current(Channel::Stable, false, &|_| {}).await.is_err());
        // Свой же тег и из своего репозитория: стоит ночная
        let asked = server.requests().last().cloned().unwrap();
        assert_eq!(asked, "/yt-dlp/yt-dlp-nightly-builds/releases/download/2026.12.06.232045/SHA2-256SUMS");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn версия_и_откат_из_хранилища() {
        let root = scratch("ytdlp-store");
        let u = updater(&root);
        assert!(!u.is_installed());
        stored(&u.supply.store, YTDLP, "2026.07.04");
        stored(&u.supply.store, YTDLP, "2026.08.19");
        assert_eq!(u.installed_version().as_deref(), Some("2026.08.19"));
        assert_eq!(u.rollback_version().as_deref(), Some("2026.07.04"));
        assert_eq!(u.exe(), u.supply.store.version_dir(YTDLP, "2026.08.19").join(ASSET.1));
        u.rollback().await.unwrap();
        assert_eq!(u.installed_version().as_deref(), Some("2026.07.04"));
        assert_eq!(u.rollback_version().as_deref(), Some("2026.08.19"));
        assert!(u.supply.store.slot(YTDLP).rejected("2026.08.19"));
        let err = updater(&scratch("ytdlp-no-previous")).rollback().await.unwrap_err();
        assert_eq!(err.reason(), UpdateFailure::Other);
    }

    #[test]
    fn сумма_файла_из_списка() {
        let hash = |c: char| c.to_string().repeat(64);
        let sums = format!("{}  yt-dlp_macos.zip\n{} *yt-dlp_win.zip\nabc123  short\n", hash('A'), hash('b'));
        let cases = [
            ("строчными", "yt-dlp_macos.zip", Some(hash('a'))),
            ("звёздочка перед именем", "yt-dlp_win.zip", Some(hash('b'))),
            ("не sha256", "short", None),
            ("нет такого файла", "нет-такого", None),
        ];
        for (label, name, want) in cases {
            assert_eq!(checksum_for(&sums, name), want, "{label}");
        }
    }

    #[test]
    fn сравнение_версий() {
        let cases = [
            ("ночная новее стабильной того дня", "2026.08.19.232045", "2026.08.19", true),
            ("та же версия", "2026.08.19", "2026.08.19", true),
            ("устаревшая версия обязана обновиться", "2026.07.04", "2026.08.19", false),
            ("ночная старее следующей стабильной", "2026.08.19.232045", "2026.09.01", false),
            ("непонятная версия", "непонятно", "2026.08.19", false),
        ];
        for (label, installed, latest, want) in cases {
            assert_eq!(version_ge(installed, latest), want, "{label}");
        }
        assert_eq!(Channel::of("2026.08.19.232045"), Channel::Nightly);
        assert_eq!(["2026.08.19", "2021.02.04.1"].map(Channel::of), [Channel::Stable; 2]);
    }

    /// (случай, стоит, последний тег, отвергнут, предыдущая, вручную, что делать)
    #[test]
    fn что_делать_с_последним_тегом() {
        let keep = |v: &str| Plan::Keep(v.into());
        let (old, new, next) = ("2026.12.12", "2027.01.10", "2027.02.01");
        let cases = [
            ("чистая машина", None, new, false, None, false, Plan::Install),
            ("чистой машине подсунули старый выпуск", None, "2024.04.09", false, None, true, Plan::Refuse),
            ("тег без версии", None, "nightly", false, None, true, Plan::Refuse),
            ("вышла новая", Some(old), new, false, None, false, Plan::Install),
            ("подсунули старый выпуск", Some(new), "2024.04.09", false, None, true, keep(new)),
            ("не прошла здесь: сама не ставится", Some(old), new, true, None, false, keep(old)),
            ("не прошла здесь: человек просит ещё раз", Some(old), new, true, None, true, Plan::Install),
            ("с неё откатились: и вручную нет", Some(old), new, true, Some(new), true, keep(old)),
            ("после отката вышла другая", Some(old), next, false, Some(new), false, Plan::Install),
        ];
        for (label, installed, latest, rejected, previous, manual, want) in cases {
            let slot = Slot {
                failed: if rejected { vec![latest.to_owned()] } else { Vec::new() },
                previous: previous.map(str::to_owned),
                ..Slot::default()
            };
            assert_eq!(decide(installed, latest, &slot, manual), want, "{label}");
        }
    }

    #[test]
    fn фазы_обновления_сериализуются_по_контракту() {
        let json = |p: UpdatePhase| serde_json::to_value(p).unwrap();
        assert_eq!(
            json(UpdatePhase::Downloading { done: 1, total: None }),
            serde_json::json!({"phase": "downloading", "done": 1, "total": null})
        );
        assert_eq!(
            json(UpdatePhase::UpToDate { version: "2026.08.19".into() }),
            serde_json::json!({"phase": "up_to_date", "version": "2026.08.19"})
        );
        assert_eq!(
            json(UpdatePhase::failed(&InstallError::Unavailable("nothing".into()))),
            serde_json::json!({"phase": "failed", "reason": "other", "message": "nothing"})
        );
    }

    #[test]
    fn канал_запоминается() {
        let root = scratch("ytdlp-channel");
        assert_eq!(updater(&root).channel(), Channel::Stable, "по умолчанию stable");
        updater(&root).set_channel(Channel::Nightly).unwrap();
        assert_eq!(updater(&root).channel(), Channel::Nightly);
    }
}
