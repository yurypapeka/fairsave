//! Хранилище версий внешних программ: yt-dlp, ffmpeg (+ ffprobe), deno, провайдер PO-токенов.
//!
//! Раскладка `<app_local_data_dir>/tools/`:
//!   state.json                 какая версия активна, предыдущая, отвергнутые здесь
//!   .lock                      межпроцессный замок записи state.json (коротко)
//!   .lock-<имя>                замок установки компонента (на всю загрузку)
//!   .downloads/<имя>-<sha>.part  докачиваемые загрузки (HTTP Range)
//!   <имя>/<версия>/…           неизменяемые каталоги версий
//!   <имя>/.staging-*           распаковка и проба — рядом с целью, та же ФС
//!   deno-cache/                DENO_DIR: всё, что пишет deno, — здесь, а не в ~/Library/Caches
//!
//! Активация — одна атомарная запись state.json, а не переименование живого каталога:
//! запущенный процесс дорабатывает со старыми файлами, а каталог запущенного
//! yt-dlp.exe Windows не переименует (ERROR_SHARING_VIOLATION).
//!
//! Замки — `std::fs::File::lock` (flock на unix, LockFileEx на Windows): работают и
//! между процессами (depctl против окна, два окна), и между потоками одного процесса —
//! каждый замок открывает файл заново. Порядок: замок компонента, потом замок state —
//! никогда наоборот.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::files::{dir_size, now_secs, rename, write_atomic};
use crate::manifest::{safe_relative, safe_version};

pub const YTDLP: &str = "ytdlp";
pub const POTOKEN: &str = "potoken";

/// Отвергнутых версий храним не больше стольких: список не должен расти вечно.
const MAX_FAILED: usize = 16;

/// Файлы версии: логическое имя → путь внутри её каталога, через «/».
pub type Files = BTreeMap<String, String>;

/// Что известно о версии, кроме файлов: для «О программе» и окна.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Где исходники (LGPL) — из подписанного манифеста.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Что печатает бинарник («9.0.2»), если отличается от имени версии.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports: Option<String>,
}

/// Состояние одного компонента.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub current: Option<String>,
    pub previous: Option<String>,
    /// Не прошли проверку здесь или с них откатились: сами больше не ставятся.
    #[serde(default)]
    pub failed: Vec<String>,
    /// Файлы каждой хранимой версии: по логическим именам — для поиска инструментов без манифеста, и каждый
    /// распакованный под своим путём: версия без любого из них неполная.
    #[serde(default)]
    pub files: BTreeMap<String, Files>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, VersionMeta>,
    /// Только yt-dlp: выбранный канал.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
}

impl Slot {
    /// Версии, которые state.json держит: их каталоги не удаляются никогда.
    fn referenced(&self) -> Vec<String> {
        [&self.current, &self.previous].into_iter().flatten().cloned().collect()
    }

    pub fn rejected(&self, version: &str) -> bool {
        self.failed.iter().any(|v| v == version)
    }

    /// Карта файлов и метаданные — только для хранимых версий.
    fn prune(&mut self) {
        let keep = self.referenced();
        self.files.retain(|v, _| keep.contains(v));
        self.meta.retain(|v, _| keep.contains(v));
        if self.failed.len() > MAX_FAILED {
            let cut = self.failed.len() - MAX_FAILED;
            self.failed.drain(..cut);
        }
    }

    fn mark_failed(&mut self, v: &str) {
        if !self.rejected(v) {
            self.failed.push(v.to_owned());
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Serial последнего принятого манифеста: ниже — повтор, не принимается.
    #[serde(default)]
    pub last_serial: u64,
    #[serde(default)]
    pub components: BTreeMap<String, Slot>,
}

/// Удерживаемый межпроцессный замок; отпускается при drop.
#[derive(Debug)]
pub struct FileLock(fs::File);

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_file(path: &Path) -> io::Result<FileLock> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let f = fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(path)?;
    f.lock()?;
    Ok(FileLock(f))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// `root` — каталог данных приложения; хранилище — `root/tools`.
    pub fn new(root: &Path) -> Self {
        Self { dir: root.join("tools") }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
    fn state_path(&self) -> PathBuf {
        self.dir.join("state.json")
    }
    pub fn component_dir(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    pub fn version_dir(&self, name: &str, version: &str) -> PathBuf {
        self.dir.join(name).join(version)
    }

    /// Окружение управляемого deno: кэш в нашем каталоге, без проверки обновлений и вопросов.
    pub fn deno_env(&self) -> Vec<(String, OsString)> {
        vec![
            ("DENO_DIR".into(), self.dir.join("deno-cache").into_os_string()),
            ("DENO_NO_UPDATE_CHECK".into(), "1".into()),
            ("DENO_NO_PROMPT".into(), "1".into()),
        ]
    }

    /// Прочитать состояние. Без замка: запись атомарна (rename), читатель видит либо старый, либо новый файл
    /// целиком. Не прочиталось — пустое: только для показа и поиска инструментов («ничего не стоит» лучше
    /// отказа). Решения — ставить, удалять, активировать — принимаются по [`Store::try_state`].
    pub fn state(&self) -> State {
        self.try_state().unwrap_or_else(|e| {
            eprintln!("[fairsave] tools/state.json can't be read: {e}");
            State::default()
        })
    }

    /// Состояние для решений: «нет файла» и битый JSON — пустое состояние (битый сохраняется для разбора),
    /// любая другая ошибка чтения (EACCES после sudo, EIO, файл занят антивирусом) — ошибка: иначе первая
    /// запись затёрла бы настоящее, а сборщик снёс бы стоящие версии.
    pub fn try_state(&self) -> io::Result<State> {
        let raw = match fs::read(self.state_path()) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(State::default()),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice(&raw) {
            Ok(s) => Ok(s),
            Err(e) => {
                // Битый state.json (запись атомарна, так что это чужие руки или
                // диск): начинаем с чистого, а битый сохраняем для разбора.
                eprintln!("[fairsave] tools/state.json unreadable: {e}");
                let _ = fs::write(self.dir.join("state.json.corrupt"), &raw);
                Ok(State::default())
            }
        }
    }

    pub fn slot(&self, name: &str) -> Slot {
        self.state().components.remove(name).unwrap_or_default()
    }

    pub fn try_slot(&self, name: &str) -> io::Result<Slot> {
        Ok(self.try_state()?.components.remove(name).unwrap_or_default())
    }

    /// Межпроцессный замок записи state.json. Держать коротко.
    fn lock_state(&self) -> io::Result<FileLock> {
        lock_file(&self.dir.join(".lock"))
    }

    /// Замок установки компонента: держится на всю загрузку и проверку, чтобы два
    /// процесса не качали в один `.part` и не удаляли каталоги друг у друга. Разные
    /// компоненты ставятся параллельно.
    pub fn lock_component(&self, name: &str) -> io::Result<FileLock> {
        lock_file(&self.dir.join(format!(".lock-{name}")))
    }

    /// Тот же замок без ожидания: `None` — его держит установка (здесь или в другом
    /// процессе). Конец задания не должен стоять за чужой загрузкой.
    pub fn try_lock_component(&self, name: &str) -> io::Result<Option<FileLock>> {
        let path = self.dir.join(format!(".lock-{name}"));
        fs::create_dir_all(&self.dir)?;
        let f = fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(&path)?;
        match f.try_lock() {
            Ok(()) => Ok(Some(FileLock(f))),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e),
        }
    }

    /// Тот же замок из асинхронного кода: ожидание (другой процесс качает
    /// 54 МБ) не должно занимать поток рантайма.
    pub async fn lock_component_async(&self, name: &str) -> io::Result<FileLock> {
        let me = self.clone();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || me.lock_component(&name))
            .await
            .map_err(|e| io::Error::other(e.to_string()))?
    }

    /// Изменить состояние под замком; записать, только если что-то поменялось.
    pub fn update<R>(&self, f: impl FnOnce(&mut State) -> R) -> io::Result<R> {
        fs::create_dir_all(&self.dir)?;
        let _g = self.lock_state()?;
        // Не прочитали — не пишем: иначе пустое состояние затрёт настоящее.
        let mut st = self.try_state()?;
        let before = st.clone();
        let r = f(&mut st);
        if st != before {
            write_atomic(&self.state_path(), &serde_json::to_vec_pretty(&st).map_err(io::Error::other)?)?;
        }
        Ok(r)
    }

    /// Путь к файлу активной версии: `resolve("ffmpeg", "ffprobe")`.
    pub fn resolve(&self, name: &str, file: &str) -> Option<PathBuf> {
        let slot = self.slot(name);
        let v = self.current_of(name, &slot)?;
        Some(self.version_dir(name, &v).join(slot.files.get(&v)?.get(file)?))
    }

    /// Активная версия, если её каталог на месте вместе со всеми файлами.
    pub fn installed(&self, name: &str) -> Option<String> {
        self.current_of(name, &self.slot(name))
    }

    /// То же по уже прочитанному состоянию.
    pub fn current_of(&self, name: &str, slot: &Slot) -> Option<String> {
        slot.current.clone().filter(|v| self.complete(slot, name, v))
    }

    /// Версия в слоте отката, если её каталог со всеми файлами на месте.
    pub fn previous_of(&self, name: &str, slot: &Slot) -> Option<String> {
        slot.previous.clone().filter(|v| self.complete(slot, name, v))
    }

    /// Каталог версии на месте, и в нём все файлы её карты. Каталог без файла (Защитник
    /// Windows унёс ffmpeg.exe в карантин, файл удалили руками) — не установленная версия.
    fn complete(&self, slot: &Slot, name: &str, version: &str) -> bool {
        let dir = self.version_dir(name, version);
        let whole = |files: &Files| files.values().all(|rel| safe_relative(rel) && dir.join(rel).is_file());
        safe_version(version) && dir.is_dir() && slot.files.get(version).is_none_or(whole)
    }

    /// Активировать версию: одна атомарная запись state.json.
    pub fn activate(&self, name: &str, version: &str, files: Files, meta: VersionMeta) -> io::Result<()> {
        self.update(|st| {
            let slot = st.components.entry(name.to_owned()).or_default();
            if slot.current.as_deref() != Some(version) {
                slot.previous = slot.current.take();
            }
            slot.current = Some(version.to_owned());
            slot.files.insert(version.to_owned(), files);
            slot.meta.insert(version.to_owned(), meta);
            slot.failed.retain(|v| v != version);
            slot.prune();
        })
    }

    /// Компонент снят: state о нём забывает, каталоги уберёт сборщик.
    pub fn forget(&self, name: &str) -> io::Result<()> {
        self.update(|st| {
            st.components.remove(name);
        })
    }

    pub fn mark_failed(&self, name: &str, version: &str) -> io::Result<()> {
        self.update(|st| {
            let slot = st.components.entry(name.to_owned()).or_default();
            slot.mark_failed(version);
            slot.prune();
        })
    }

    /// Поменять местами активную и предыдущую. Версия, с которой ушли, помечается отвергнутой:
    /// автообновление не вернёт её, пока не выйдет другая. `Ok(None)` — откатывать не на что. Вызывать под
    /// замком компонента.
    pub fn rollback(&self, name: &str) -> io::Result<Option<(Option<String>, String)>> {
        self.update(|st| {
            let slot = st.components.get_mut(name)?;
            let prev = slot.previous.clone()?;
            if !self.complete(slot, name, &prev) {
                return None;
            }
            let from = slot.current.replace(prev.clone());
            if let Some(f) = &from {
                slot.mark_failed(f);
            }
            slot.failed.retain(|v| v != &prev);
            slot.previous.clone_from(&from);
            slot.prune();
            Some((from, prev))
        })
    }

    /// Имя скрытого каталога рядом с версиями: та же ФС, поэтому переименование атомарно.
    fn hidden_dir(&self, name: &str, kind: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        self.component_dir(name).join(format!(".{kind}-{}-{}-{n}", std::process::id(), now_secs()))
    }

    /// Новый каталог распаковки.
    pub fn staging_dir(&self, name: &str) -> PathBuf {
        self.hidden_dir(name, "staging")
    }

    /// Отставить каталог версии, если он есть: процесс, который ещё держит его файлы, дорабатывает с ними, а
    /// `.orphan-*` уберёт сборщик.
    pub fn set_aside(&self, name: &str, version: &str) -> io::Result<()> {
        let dir = self.version_dir(name, version);
        if dir.exists() {
            rename(&dir, &self.hidden_dir(name, "orphan"))?;
        }
        Ok(())
    }

    /// Поставить проверенный каталог на место версии. Вызывать под замком компонента.
    pub fn install_dir(&self, name: &str, version: &str, payload: &Path) -> io::Result<PathBuf> {
        if !safe_version(version) {
            return Err(io::Error::other(format!("unsafe version {version:?}")));
        }
        self.set_aside(name, version)?;
        let target = self.version_dir(name, version);
        rename(payload, &target)?;
        Ok(target)
    }

    /// Убрать версии, которых не держит ни state.json, ни идущее задание, и всё брошенное (`sweep_stale`).
    /// Вызывать под замком компонента: тогда ни чужая установка, ни активация здесь не идут. Состояние не
    /// прочиталось — не убирать ничего. На Windows каталог с запущенным exe не удалится — в следующий раз.
    pub fn gc(&self, name: &str, in_use: &[PathBuf]) -> Vec<PathBuf> {
        let Ok(slot) = self.try_slot(name) else { return Vec::new() };
        let keep = slot.referenced();
        self.remove_dirs(name, |n, path| {
            is_leftover(n) || (!n.starts_with('.') && !keep.iter().any(|v| v == n) && !in_use.iter().any(|u| u == path))
        })
    }

    /// Убрать только брошенное оборванной установкой: `.staging-*` и `.orphan-*`; версии
    /// не трогает. Вызывать под замком компонента: эти каталоги создаются только под ним,
    /// значит всё найденное — от процесса, который уже умер.
    pub fn sweep_stale(&self, name: &str) -> Vec<PathBuf> {
        self.remove_dirs(name, |n, _| is_leftover(n))
    }

    fn remove_dirs(&self, name: &str, unwanted: impl Fn(&str, &Path) -> bool) -> Vec<PathBuf> {
        let Ok(rd) = fs::read_dir(self.component_dir(name)) else { return Vec::new() };
        rd.flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| unwanted(&e.file_name().to_string_lossy(), &e.path()))
            .map(|e| e.path())
            .filter(|p| fs::remove_dir_all(p).is_ok())
            .collect()
    }

    /// Место всех хранимых версий компонента.
    pub fn disk_usage(&self, name: &str) -> u64 {
        let versions = self.slot(name).referenced();
        versions.iter().filter(|v| safe_version(v)).map(|v| dir_size(&self.version_dir(name, v))).sum()
    }

    fn downloads_dir(&self) -> PathBuf {
        self.dir.join(".downloads")
    }

    /// Докачиваемая загрузка по сумме архива: известна до загрузки, и докачка не продолжит
    /// чужие байты.
    pub fn part_path(&self, name: &str, sha256: &str) -> PathBuf {
        self.downloads_dir().join(format!("{name}-{sha256}.part"))
    }

    /// Убрать недокачанное компонента, кроме `keep`: версию успели сменить, и старый архив уже никто не докачает.
    pub fn clear_parts(&self, name: &str, keep: Option<&Path>) {
        let Ok(rd) = fs::read_dir(self.downloads_dir()) else { return };
        let mine = |e: &fs::DirEntry| e.file_name().to_string_lossy().starts_with(&format!("{name}-"));
        for e in rd.flatten().filter(mine).filter(|e| Some(e.path().as_path()) != keep) {
            let _ = fs::remove_file(e.path());
        }
    }

    /// Канал обновлений компонента (у yt-dlp — stable или nightly).
    pub fn set_channel(&self, name: &str, channel: Option<&str>) -> io::Result<()> {
        self.update(|st| st.components.entry(name.to_owned()).or_default().channel = channel.map(str::to_owned))
    }
}

/// Остаток оборванной установки или отставленный каталог версии.
fn is_leftover(name: &str) -> bool {
    name.starts_with(".staging-") || name.starts_with(".orphan-")
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::testutil::scratch;

    fn files(exe: &str) -> Files {
        [("ffmpeg".to_owned(), format!("bin/{exe}"))].into_iter().collect()
    }

    fn fake_version(store: &Store, name: &str, v: &str) {
        let d = store.version_dir(name, v).join("bin");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("ffmpeg"), v).unwrap();
    }

    #[test]
    fn активация_одной_записью_и_откат() {
        let root = scratch("store-activate");
        let s = Store::new(&root);
        fake_version(&s, "ffmpeg", "9.0.2-fs1");
        s.activate("ffmpeg", "9.0.2-fs1", files("ffmpeg"), VersionMeta::default()).unwrap();
        assert_eq!(s.resolve("ffmpeg", "ffmpeg").unwrap(), s.version_dir("ffmpeg", "9.0.2-fs1").join("bin/ffmpeg"));
        fake_version(&s, "ffmpeg", "9.0.2-fs2");
        s.activate("ffmpeg", "9.0.2-fs2", files("ffmpeg"), VersionMeta::default()).unwrap();
        let slot = s.slot("ffmpeg");
        assert_eq!(slot.current.as_deref(), Some("9.0.2-fs2"));
        assert_eq!(slot.previous.as_deref(), Some("9.0.2-fs1"));
        let leftovers: Vec<_> = fs::read_dir(s.dir())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("tmp-"))
            .collect();
        assert!(leftovers.is_empty());
        // Откат: версия, с которой ушли, — в отвергнутых
        let (from, to) = s.rollback("ffmpeg").unwrap().unwrap();
        assert_eq!((from.as_deref(), to.as_str()), (Some("9.0.2-fs2"), "9.0.2-fs1"));
        let slot = s.slot("ffmpeg");
        assert_eq!(slot.current.as_deref(), Some("9.0.2-fs1"));
        assert_eq!(slot.previous.as_deref(), Some("9.0.2-fs2"));
        assert_eq!(slot.failed, vec!["9.0.2-fs2".to_owned()]);
        // Откат обратно снимает отметку с той, на которую вернулись
        s.rollback("ffmpeg").unwrap().unwrap();
        assert_eq!(s.slot("ffmpeg").failed, vec!["9.0.2-fs1".to_owned()]);
        assert!(s.rollback("deno").unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn нечитаемый_state_не_затирается_пустым() {
        // EACCES (state.json после sudo); на Windows — занятый антивирусом файл, EIO.
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("store-state-eacces");
        let s = Store::new(&root);
        fake_version(&s, "ffmpeg", "9.0.2-fs1");
        s.activate("ffmpeg", "9.0.2-fs1", files("ffmpeg"), VersionMeta::default()).unwrap();
        s.update(|st| {
            st.last_serial = 40;
            st.components.entry(YTDLP.into()).or_default().channel = Some("nightly".into());
        })
        .unwrap();
        let before = fs::read(s.state_path()).unwrap();
        fs::set_permissions(s.state_path(), fs::Permissions::from_mode(0o000)).unwrap();
        let err = s.mark_failed("deno", "2.9.7").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied, "{err}");
        fs::set_permissions(s.state_path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(fs::read(s.state_path()).unwrap(), before, "state.json не тронут");
        let st = s.state();
        assert_eq!(st.last_serial, 40);
        assert_eq!(st.components[YTDLP].channel.as_deref(), Some("nightly"));
        assert_eq!(s.installed("ffmpeg").as_deref(), Some("9.0.2-fs1"));
        // Файла нет вовсе — это не ошибка, а пустое состояние
        fs::remove_file(s.state_path()).unwrap();
        s.mark_failed("deno", "2.9.7").unwrap();
        assert_eq!(s.slot("deno").failed, vec!["2.9.7".to_owned()]);
    }

    #[test]
    fn версия_без_файла_не_установлена_и_переставляется() {
        // Защитник Windows унёс ffmpeg.exe в карантин, человек удалил файл руками.
        let root = scratch("store-broken-active");
        let s = Store::new(&root);
        fake_version(&s, "ffmpeg", "9.0.2-fs1");
        s.activate("ffmpeg", "9.0.2-fs1", files("ffmpeg"), VersionMeta::default()).unwrap();
        assert_eq!(s.installed("ffmpeg").as_deref(), Some("9.0.2-fs1"));
        fs::remove_file(s.version_dir("ffmpeg", "9.0.2-fs1").join("bin/ffmpeg")).unwrap();
        assert_eq!(s.installed("ffmpeg"), None);
        // Та же версия ставится поверх, прежний каталог отложен в сторону, сборщик его уберёт
        let payload = s.staging_dir("ffmpeg");
        fs::create_dir_all(payload.join("bin")).unwrap();
        fs::write(payload.join("bin/ffmpeg"), "fresh").unwrap();
        let target = s.install_dir("ffmpeg", "9.0.2-fs1", &payload).unwrap();
        assert_eq!(fs::read_to_string(target.join("bin/ffmpeg")).unwrap(), "fresh");
        assert_eq!(s.installed("ffmpeg").as_deref(), Some("9.0.2-fs1"));
        let removed = s.gc("ffmpeg", &[]);
        assert_eq!(removed.len(), 1, "{removed:?}");
        assert!(removed[0].file_name().unwrap().to_string_lossy().starts_with(".orphan-"));
    }

    #[test]
    fn сборщик_не_трогает_то_что_держит_state_и_задания() {
        let root = scratch("store-gc");
        let s = Store::new(&root);
        for v in ["1", "2", "3", "4"] {
            fake_version(&s, "ffmpeg", v);
        }
        s.activate("ffmpeg", "3", files("ffmpeg"), VersionMeta::default()).unwrap();
        s.activate("ffmpeg", "4", files("ffmpeg"), VersionMeta::default()).unwrap();
        let staging = s.staging_dir("ffmpeg");
        fs::create_dir_all(&staging).unwrap();
        // Версия 1 — у идущего задания: её не трогаем, хотя state её забыл
        let busy = s.version_dir("ffmpeg", "1");
        let removed = s.gc("ffmpeg", std::slice::from_ref(&busy));
        assert!(removed.contains(&s.version_dir("ffmpeg", "2")));
        assert!(removed.contains(&staging));
        for v in ["1", "3", "4"] {
            assert!(s.version_dir("ffmpeg", v).is_dir(), "{v} удалён");
        }
        // Задание кончилось — версия 1 уходит
        s.gc("ffmpeg", &[]);
        assert!(!busy.exists());
    }

    #[cfg(unix)]
    #[test]
    fn сборщик_без_state_не_удаляет_ничего() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("store-gc-eacces");
        let s = Store::new(&root);
        fake_version(&s, "ffmpeg", "1");
        s.activate("ffmpeg", "1", files("ffmpeg"), VersionMeta::default()).unwrap();
        fs::set_permissions(s.state_path(), fs::Permissions::from_mode(0o000)).unwrap();
        assert!(s.gc("ffmpeg", &[]).is_empty());
        assert!(s.version_dir("ffmpeg", "1").is_dir(), "стоящая версия снесена");
        fs::set_permissions(s.state_path(), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(s.installed("ffmpeg").as_deref(), Some("1"));
    }

    #[test]
    fn недокачанное_чужого_архива_убирается() {
        let root = scratch("store-parts");
        let s = Store::new(&root);
        let parts = [s.part_path("ffmpeg", "aa"), s.part_path("ffmpeg", "bb"), s.part_path("deno", "aa")];
        fs::create_dir_all(s.downloads_dir()).unwrap();
        parts.iter().for_each(|p| fs::write(p, b"x").unwrap());
        s.clear_parts("ffmpeg", Some(&parts[1]));
        assert_eq!(parts.each_ref().map(|p| p.exists()), [false, true, true]);
        s.clear_parts("ffmpeg", None);
        assert!(!parts[1].exists() && parts[2].exists());
    }

    #[test]
    fn брошенная_распаковка_убирается_без_новой_установки() {
        // Процесс упал посреди распаковки: .staging-<pid>-<время>-<n> с половиной
        // ffmpeg и сирота переезда. Версии (даже ничейные) — не её дело: это сборщик.
        let root = scratch("store-sweep");
        let s = Store::new(&root);
        fake_version(&s, "ffmpeg", "9.0.2-fs1");
        let staging = s.component_dir("ffmpeg").join(".staging-48213-1792600000-0");
        fs::create_dir_all(staging.join("bin")).unwrap();
        fs::write(staging.join("bin/ffmpeg"), b"half").unwrap();
        let orphan = s.component_dir("ffmpeg").join(".orphan-48213-1792600000");
        fs::create_dir_all(&orphan).unwrap();
        let removed = s.sweep_stale("ffmpeg");
        assert_eq!(removed.len(), 2, "{removed:?}");
        assert!(!staging.exists() && !orphan.exists());
        assert!(s.version_dir("ffmpeg", "9.0.2-fs1").is_dir(), "версию не трогает");
        assert!(s.sweep_stale("deno").is_empty(), "нет каталога — пусто, не ошибка");
    }

    #[test]
    fn отвергнутые_версии_не_копятся_вечно() {
        let root = scratch("store-failed");
        let s = Store::new(&root);
        for i in 0..40 {
            s.mark_failed("ffmpeg", &format!("9.0.{i}")).unwrap();
        }
        let f = s.slot("ffmpeg").failed;
        assert_eq!(f.len(), MAX_FAILED);
        assert_eq!(f.last().map(String::as_str), Some("9.0.39"), "свежие остаются");
    }

    #[test]
    fn битый_state_не_роняет_и_сохраняется_для_разбора() {
        let root = scratch("store-corrupt");
        let s = Store::new(&root);
        fs::create_dir_all(s.dir()).unwrap();
        fs::write(s.state_path(), b"{\"last_serial\": 6").unwrap();
        assert_eq!(s.state(), State::default());
        assert!(s.dir().join("state.json.corrupt").is_file());
    }

    #[test]
    fn замок_компонента_ждёт_держателя_в_том_же_процессе() {
        let root = scratch("store-lock-thread");
        let s = Store::new(&root);
        let held = s.lock_component("ffmpeg").unwrap();
        let s2 = s.clone();
        let t = Instant::now();
        let h = std::thread::spawn(move || {
            let _g = s2.lock_component("ffmpeg").unwrap();
            Instant::now()
        });
        std::thread::sleep(Duration::from_millis(300));
        drop(held);
        let got = h.join().unwrap();
        assert!(got.duration_since(t) >= Duration::from_millis(250), "второй взял замок, не дождавшись");
        // Другой компонент не ждёт: ffmpeg и deno ставятся параллельно
        let _a = s.lock_component("ffmpeg").unwrap();
        let _b = s.lock_component("deno").unwrap();
    }

    /// Держатель замка для `межпроцессный_замок`: запускается как отдельный процесс
    /// (тот же тестовый бинарник). Без переменной окружения ничего не делает.
    #[test]
    fn держатель_замка_в_другом_процессе() {
        let Some(dir) = std::env::var_os("FAIRSAVE_TEST_LOCK_ROOT") else { return };
        let s = Store::new(Path::new(&dir));
        let _g = s.lock_component("ytdlp").unwrap();
        fs::write(Path::new(&dir).join("held"), b"1").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
    }

    #[test]
    fn межпроцессный_замок() {
        let root = scratch("store-lock-proc");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "supply::store::tests::держатель_замка_в_другом_процессе", "--test-threads=1"])
            .env("FAIRSAVE_TEST_LOCK_ROOT", &*root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !root.join("held").exists() {
            assert!(Instant::now() < deadline, "держатель не взял замок");
            std::thread::sleep(Duration::from_millis(20));
        }
        let t = Instant::now();
        let s = Store::new(&root);
        let _g = s.lock_component("ytdlp").unwrap();
        let waited = t.elapsed();
        child.wait().unwrap();
        // Держатель спит 1.5 с с замком: мы обязаны были ждать почти всё это время
        assert!(waited >= Duration::from_millis(700), "замок не межпроцессный: ждали {waited:?}");
    }
}
