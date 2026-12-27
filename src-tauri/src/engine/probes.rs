//! Сохранённые пробы и папки заданий в кэше: свежесть и уборка.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::Engine;
use crate::extract::{self, MediaInfo};
use crate::files::now_secs;
use crate::formats::{self, Presets};

/// Проба свежее этого — её JSON годится для `--load-info-json`: ссылки YouTube живут 21600 с
/// от пробы; полчаса — с запасом (привязка PO-токена к IP не проверялась).
pub(super) const PROBE_FRESH: Duration = Duration::from_secs(30 * 60);
/// Пробы и папки заданий старше — удаляем: ссылки внутри всё равно мертвы.
const KEEP: Duration = Duration::from_secs(6 * 3600);
/// И не больше стольких проб на диске (у TED одна проба — 886 КБ).
const PROBE_MAX_FILES: usize = 20;

/// Запись о пробе рядом с её JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ProbeMeta {
    pub(super) created: u64,
    pub(super) duration: Option<f64>,
    /// None — SponsorBlock не запрашивали; Some(0) — запрашивали, вставок нет.
    pub(super) sponsor_segments: Option<usize>,
    /// Вставки — по ним метки в главах отрезка (section.rs); в старых записях их нет.
    #[serde(default)]
    pub(super) segments: Vec<extract::SponsorSegment>,
}

impl Engine {
    pub(super) fn probes_dir(&self) -> PathBuf {
        self.cache.join("probes")
    }

    pub(super) fn save_probe(&self, id: &str, json: &str, media: &MediaInfo, segments: Option<usize>) {
        let dir = self.probes_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        prune_probes(&dir);
        let meta = ProbeMeta {
            created: now_secs(),
            duration: media.duration,
            sponsor_segments: segments,
            segments: media.sponsor_segments.clone(),
        };
        let _ = std::fs::write(dir.join(format!("{id}.json")), json);
        if let Ok(m) = serde_json::to_vec(&meta) {
            let _ = std::fs::write(dir.join(format!("{id}.meta.json")), m);
        }
    }

    pub(super) fn load_probe(&self, id: &str) -> Option<(PathBuf, ProbeMeta)> {
        let dir = self.probes_dir();
        let json = dir.join(format!("{id}.json"));
        let meta: ProbeMeta = serde_json::from_slice(&std::fs::read(dir.join(format!("{id}.meta.json"))).ok()?).ok()?;
        json.is_file().then_some((json, meta))
    }

    /// Сохранённая проба: метаданные и пресеты — как их увидело окно.
    pub fn saved_probe(&self, id: &str) -> Option<(MediaInfo, Presets)> {
        let (json, _) = self.load_probe(&safe_id(id)?)?;
        let j: serde_json::Value = serde_json::from_slice(&std::fs::read(json).ok()?).ok()?;
        let media = extract::parse_media(&j);
        let presets = formats::collapse(&j["formats"], media.duration).presets();
        Some((media, presets))
    }
}

/// Удалить папки заданий, оставшиеся от прошлого запуска (падение, ⌘Q посреди скачивания), и их
/// недописанные файлы в папках сохранения. Только старше 6 ч — вдруг запущен второй экземпляр.
pub(crate) fn sweep_stale_jobs(cache: &Path) {
    let jobs = jobs_dir_in(cache);
    for e in std::fs::read_dir(&jobs).into_iter().flatten().flatten() {
        if !e.metadata().and_then(|m| m.modified()).is_ok_and(is_old) {
            continue;
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            crate::download::remove_job(&jobs, &e.file_name().to_string_lossy());
        } else {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn is_old(t: SystemTime) -> bool {
    t.elapsed().is_ok_and(|age| age > KEEP)
}

/// Где папки заданий: `<cache>/jobs/<id>`.
pub(crate) fn jobs_dir_in(cache: &Path) -> PathBuf {
    cache.join("jobs")
}

/// Идентификатор задания или пробы — имя файла в кэше, поэтому только безопасные символы.
pub(crate) fn safe_id(id: &str) -> Option<String> {
    let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| id.to_owned())
}

fn prune_probes(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime)> =
        rd.flatten().filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?))).collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    for (i, (p, t)) in files.iter().enumerate() {
        // По два файла на пробу: JSON и запись о нём.
        if is_old(*t) || i >= PROBE_MAX_FILES * 2 {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn небезопасный_идентификатор_не_становится_путём() {
        assert_eq!(safe_id("7f3c-11aa_b"), Some("7f3c-11aa_b".into()));
        assert_eq!(safe_id("../../etc"), None);
        assert_eq!(safe_id(""), None);
    }

    #[test]
    fn старые_папки_заданий_уходят_с_недописанными_файлами() {
        let cache = crate::testutil::scratch("sweep");
        let jobs = jobs_dir_in(&cache);
        let out = cache.join("Footage");
        std::fs::create_dir_all(&out).unwrap();
        let old = SystemTime::now() - KEEP - Duration::from_secs(60);
        for id in ["old", "fresh"] {
            let part = out.join(format!(".{id}.fairsave-part"));
            std::fs::write(&part, b"181 of 472 MB").unwrap();
            std::fs::create_dir_all(jobs.join(id)).unwrap();
            std::fs::write(jobs.join(id).join("moving"), part.to_string_lossy().as_bytes()).unwrap();
        }
        std::fs::write(jobs.join("t1.path"), b"").unwrap();
        for name in ["old", "t1.path"] {
            let mut open = std::fs::File::options();
            // FILE_FLAG_BACKUP_SEMANTICS: без него Windows папку не откроет, а без записи — не сменит время
            #[cfg(windows)]
            std::os::windows::fs::OpenOptionsExt::custom_flags(open.write(true), 0x0200_0000);
            open.read(true).open(jobs.join(name)).unwrap().set_modified(old).unwrap();
        }
        sweep_stale_jobs(&cache);
        assert!(!jobs.join("old").exists() && !jobs.join("t1.path").exists());
        assert!(!out.join(".old.fairsave-part").exists());
        assert!(jobs.join("fresh").exists() && out.join(".fresh.fairsave-part").exists(), "второй экземпляр");
    }
}
