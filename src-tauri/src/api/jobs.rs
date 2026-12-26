//! Проба и скачивание для окна: реестр заданий, отмена, выход, что можно открыть.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Check, DownloadResponse, ProbeResponse, Problem, Service};
use crate::download::{Cancel, Finish};
use crate::engine::{self, DownloadRequest, EngineEvent};
use crate::extract::{Failed, Failure};
use crate::proc::lock;

impl Service {
    /// Задание в реестре: отмена — по id; `hold` — держать каталоги версий, с которыми оно
    /// стартовало. Запись снимает охранник — и при панике в движке: иначе `periodic()` ждал
    /// бы конца скачиваний вечно.
    pub(super) fn register(&self, id: &str, hold: bool) -> (Cancel, Registered<'_>) {
        let c = Cancel::new();
        lock(&self.jobs).insert(id.to_owned(), c.clone());
        if hold {
            self.hold(id);
        }
        (c, Registered { svc: self, id: id.to_owned(), held: hold })
    }

    pub(super) fn unregister(&self, id: &str) {
        lock(&self.jobs).remove(id);
    }

    /// Задание держит каталоги версий, с которыми стартовало: обновление посреди него их не уберёт.
    pub(super) fn hold(&self, id: &str) {
        let mut dirs = self.tools().dirs;
        dirs.extend(self.updater().current_dir());
        lock(&self.in_use).insert(id.to_owned(), dirs);
    }

    pub(super) fn release(&self, id: &str) {
        lock(&self.in_use).remove(id);
    }

    pub fn downloads_running(&self) -> usize {
        lock(&self.in_use).len()
    }

    /// Отменить задание или пробу. Убивает дерево процессов сразу.
    pub fn cancel(&self, id: &str) {
        if let Some(c) = lock(&self.jobs).get(id) {
            c.cancel();
        }
    }

    /// Выход из приложения: ни один ffmpeg и ни один `deno install` не переживает окно, а за своими
    /// заданиями убираем сразу — будущее команды при выходе бросается, и уборка `Engine::download` не
    /// доходит. Уборка при старте берёт только старше 6 ч (вдруг второй экземпляр), а эти id — точно свои.
    pub fn shutdown(&self) {
        for c in lock(&self.jobs).values() {
            c.cancel();
        }
        self.background.stop();
        let ids: Vec<String> = lock(&self.jobs).keys().filter_map(|id| engine::safe_id(id)).collect();
        if ids.is_empty() {
            return;
        }
        let dir = engine::jobs_dir_in(&self.dirs.cache);
        // Убитый процесс уходит не мгновенно, а на Windows открытый файл не удалить:
        // несколько проходов, не дольше секунды.
        let deadline = Instant::now() + Duration::from_secs(1);
        for pass in 0.. {
            let mut left = false;
            for id in &ids {
                left |= crate::download::remove_job(&dir, id);
            }
            // Второй проход — всегда: поток задания мог успеть создать файл заново.
            if (pass >= 1 && !left) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// yt-dlp пропал при открытом окне (антивирус, снесли каталог данных): окно возвращается к «Настройке», он
    /// ставится заново, и проба или задание идёт дальше.
    async fn ready(self: &Arc<Self>) -> Result<(), Problem> {
        if self.updater().is_installed() {
            return Ok(());
        }
        self.refresh();
        self.check_all(Check::Auto).await;
        if self.updater().is_installed() {
            return Ok(());
        }
        let detail = "yt-dlp is not installed".to_owned();
        Err(Problem::new(Failure::LocalError { detail: detail.clone() }, detail, Vec::new()))
    }

    pub async fn probe(
        self: &Arc<Self>,
        url: &str,
        probe_id: Option<&str>,
        sponsorblock: bool,
        on_event: &(dyn Fn(EngineEvent) + Send + Sync),
    ) -> ProbeResponse {
        if let Err(problem) = self.ready().await {
            return ProbeResponse::Failed { problem };
        }
        let key = probe_id.map(str::to_owned).unwrap_or_else(|| format!("probe-{}", unique_suffix()));
        let (cancel, entry) = self.register(&key, false);
        let attempt = self.engine().probe(url, probe_id, sponsorblock, &cancel, on_event).await;
        drop(entry);
        match attempt.result {
            Ok(ok) => {
                ProbeResponse::Ok { media: ok.media, ladder: ok.ladder, presets: ok.presets, repairs: attempt.repairs }
            }
            Err(Failed { failure, detail }) => {
                ProbeResponse::Failed { problem: Problem::new(failure, detail, attempt.repairs) }
            }
        }
    }

    pub async fn download(
        self: &Arc<Self>,
        req: &DownloadRequest,
        on_event: &(dyn Fn(EngineEvent) + Send + Sync),
    ) -> DownloadResponse {
        if let Err(problem) = self.ready().await {
            return DownloadResponse::Failed { problem };
        }
        let awake = crate::awake::keep_awake();
        let (cancel, entry) = self.register(&req.job_id, true);
        let done = self.engine().download(req, &cancel, on_event).await;
        drop((entry, awake));
        let repairs = done.repairs;
        match done.finish {
            Finish::Finished { path, bytes, notes } => {
                self.remember(&path);
                let _ = self.retry_offline();
                DownloadResponse::Finished { path, bytes, repairs, notes }
            }
            Finish::Cancelled => DownloadResponse::Cancelled { repairs },
            Finish::Failed { failure, detail, .. } => {
                DownloadResponse::Failed { problem: Problem::new(failure, detail, repairs) }
            }
        }
    }

    pub(super) fn remember(&self, path: &Path) {
        let p = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        lock(&self.produced).insert(p);
    }

    /// Можно ли открыть этот путь: только то, что скачал сам бэкенд в этом запуске.
    /// Произвольный путь из окна — это запуск чего угодно, а не «открыть видео».
    pub fn may_open(&self, path: &Path) -> bool {
        let p = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        p.is_file() && lock(&self.produced).contains(&p)
    }
}

fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
}

/// Запись задания в реестре (см. [`Service::register`]).
pub(super) struct Registered<'a> {
    svc: &'a Service,
    id: String,
    held: bool,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        self.svc.unregister(&self.id);
        if self.held {
            self.svc.release(&self.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::service;
    use crate::supply::net::UpdateFailure;
    use crate::supply::store::YTDLP;
    use crate::supply::ytdlp::UpdatePhase;
    use crate::testutil::{scratch, stored};

    #[test]
    fn выход_убирает_временные_папки_своих_заданий() {
        let dir = scratch("api-exit");
        let s = service(&dir, |_| {});
        let jobs = engine::jobs_dir_in(&dir.join("cache"));
        let mine = jobs.join("7f0c3a52-6c8e-4b0e-9a51-1d2f0e4b9c11");
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::write(mine.join("media.f315.webm.part"), b"x").unwrap();
        // Чужое (второй экземпляр) не трогаем
        let other = jobs.join("другой");
        std::fs::create_dir_all(&other).unwrap();
        // Копирование на другой диск шло в момент выхода: в папке — недописанный файл
        let out = dir.join("Footage");
        std::fs::create_dir_all(&out).unwrap();
        let partial = out.join(".7f0c3a52-6c8e-4b0e-9a51-1d2f0e4b9c11.fairsave-part");
        std::fs::write(&partial, b"181 of 472 MB").unwrap();
        std::fs::write(mine.join("moving"), partial.to_string_lossy().as_bytes()).unwrap();
        let (cancel, _entry) = s.register("7f0c3a52-6c8e-4b0e-9a51-1d2f0e4b9c11", false);
        s.shutdown();
        assert!(cancel.is_cancelled());
        assert!(!mine.exists());
        assert!(!partial.exists(), "недописанный файл не переживает выход");
        assert!(other.exists());
    }

    #[test]
    fn открыть_можно_только_скачанное_бэкендом() {
        let dir = scratch("api-open");
        let file = dir.join("x.mp4");
        std::fs::write(&file, b"x").unwrap();
        let s = service(&dir, |_| {});
        assert!(!s.may_open(&file));
        s.remember(&file);
        assert!(s.may_open(&file));
        assert!(!s.may_open(&dir.join("other.app")));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn пропавший_yt_dlp_возвращает_окно_к_настройке() {
        let dir = scratch("api-vanished");
        let store = crate::supply::store::Store::new(&dir.join("data"));
        let exe = stored(&store, YTDLP, "2026.12.12").join(crate::supply::ytdlp::ASSET.1);
        let s = service(&dir, |_| {});
        assert!(s.status().ytdlp_version.is_some() && s.ready().await.is_ok());
        std::fs::remove_file(exe).unwrap();
        let problem = s.ready().await.unwrap_err();
        assert!(matches!(problem.failure, Failure::LocalError { .. }));
        let st = s.status();
        assert!(st.ytdlp_version.is_none());
        assert!(matches!(st.update, UpdatePhase::Failed { reason: UpdateFailure::Network, .. }), "{:?}", st.update);
    }

    #[test]
    fn починка_одного_задания_щадит_yt_dlp_другого() {
        let dir = scratch("api-repair-gc");
        let s = service(&dir, |_| {});
        let store = &s.supply.store;
        // Задание j1 стартует на 2026.07.04 и держит её каталог
        let held = stored(store, YTDLP, "2026.07.04");
        s.hold("j1");
        // За время его работы — два обновления: 2026.07.04 уже не текущая и не предыдущая
        stored(store, YTDLP, "2026.08.19");
        stored(store, YTDLP, "2026.09.01");
        s.supply.gc(YTDLP);
        assert!(held.join(crate::supply::ytdlp::ASSET.1).is_file(), "каталог идущего задания удалён");
        s.release("j1");
        s.supply.gc(YTDLP);
        assert!(!held.exists());
    }
}
