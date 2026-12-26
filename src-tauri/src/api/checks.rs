//! Проверка обновлений: автоматическая (старт, раз в 6 часов, после удачного задания) и ручная.

use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::status::quiet;
use super::{EngineStatus, Service};
use crate::engine::{self, InstallFuture, ToolInstaller};
use crate::proc;
use crate::supply::managed::{ComponentPhase, SyncEvent, SyncOptions, SyncReport, SyncResult, ToolName};
use crate::supply::net::UpdateFailure;
use crate::supply::ytdlp::{Channel, Outcome, UpdatePhase};

/// Как часто проверять обновления, пока приложение открыто (кроме проверки при старте и
/// починки по факту отказа).
const PERIODIC_CHECK: Duration = Duration::from_secs(6 * 3600);

/// Как часто сверяться с настенными часами: таймер tokio идёт по Instant, а он на macOS —
/// CLOCK_UPTIME_RAW, сон машины не считается.
const PERIODIC_TICK: Duration = Duration::from_secs(10 * 60);

/// Пора ли проверять: по настенным часам прошло PERIODIC_CHECK. Часы перевели
/// назад — тоже пора: иначе следующая проверка ждала бы на столько же дольше.
fn periodic_due(last: SystemTime, now: SystemTime) -> bool {
    now.duration_since(last).map(|d| d >= PERIODIC_CHECK).unwrap_or(true)
}

/// Кто начал проверку обновлений. Автоматическая — при старте, раз в 6 часов и после
/// удачного задания (retry_offline); ручная — щелчок по строке движка, «Проверить
/// обновления» в настройках, установка компонента для задания, depctl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Auto,
    Manual,
}

impl Service {
    /// Проверка при старте; окно не ждёт её — статус уходит событиями.
    pub async fn startup(self: &Arc<Self>) -> EngineStatus {
        proc::blocking(|| {
            engine::sweep_stale_jobs(&self.dirs.cache);
            self.potoken().clean();
        });
        self.warm_up();
        self.check_all(Check::Auto).await
    }

    /// Умеет ли машина HEVC (две пробы по ≈0.13 с) — заранее и фоном: иначе это платит первая проба
    /// ссылки, вместе с первым запуском нового ffmpeg в macOS.
    fn warm_up(&self) {
        if let Some(ffmpeg) = self.tools().ffmpeg {
            std::thread::spawn(move || crate::convert::support(&ffmpeg));
        }
    }

    /// Обновления yt-dlp и компонентов — вместе, каждое под своим замком.
    pub(super) async fn check_all(self: &Arc<Self>, check: Check) -> EngineStatus {
        // Отдельной задачей: синхронная часть установки yt-dlp (sha256, распаковка,
        // пробы — секунды) иначе стопорила бы загрузку ffmpeg в той же задаче.
        let me = self.clone();
        let tools = tokio::spawn(async move { me.sync_tools(None, check, &|_| {}).await });
        self.run_update(self.status().channel, check).await;
        if let Err(e) = tools.await {
            // Паника: без отказа «Настройка» ждала бы вечно
            for name in ToolName::ALL {
                let message = format!("the tool check crashed: {e}");
                self.set_phase(name, ComponentPhase::Failed { reason: UpdateFailure::Other, message });
            }
        }
        self.status()
    }

    /// Пока приложение открыто — раз в 6 часов по часам, но не во время скачивания: 54 МБ не
    /// отнимают канал у видео. Без сети — молча ([`quiet`]); вернувшуюся сеть видно по
    /// удачному заданию (retry_offline). `also` — что проверять заодно: обновление приложения.
    pub async fn periodic<F: Future<Output = ()>>(self: &Arc<Self>, also: impl Fn() -> F) {
        // Проверка при старте только что прошла (periodic начинается после startup).
        let mut last = SystemTime::now();
        loop {
            tokio::time::sleep(PERIODIC_TICK).await;
            if !periodic_due(last, SystemTime::now()) {
                continue;
            }
            while self.downloads_running() > 0 {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            tokio::join!(self.check_all(Check::Auto), also());
            last = SystemTime::now();
        }
    }

    /// Проверить и при необходимости обновить yt-dlp в этом канале.
    pub(super) async fn run_update(self: &Arc<Self>, channel: Channel, check: Check) -> EngineStatus {
        let updater = self.updater();
        let from = updater.installed_version();
        let report = |phase| drop(self.set_update(phase));
        let phase = match updater.ensure_current(channel, check == Check::Manual, &report).await {
            Ok(Outcome::Updated { to }) => UpdatePhase::Updated { from, to },
            Ok(Outcome::UpToDate { version }) => UpdatePhase::UpToDate { version },
            Err(e) if quiet(check, updater.is_installed(), e.reason()) => {
                self.missed.store(true, Ordering::SeqCst);
                return self.settle_update();
            }
            Err(e) => UpdatePhase::failed(&e),
        };
        self.set_update(phase)
    }

    /// Поставить и обновить ffmpeg и deno по манифесту; `extra` — события наружу (depctl --events).
    pub async fn sync_tools(
        self: &Arc<Self>,
        only: Option<ToolName>,
        check: Check,
        extra: &(dyn Fn(&SyncEvent) + Send + Sync),
    ) -> SyncReport {
        let on = |e: SyncEvent| {
            extra(&e);
            if !self.hush(check, &e) {
                self.on_sync_event(&e);
            }
        };
        let report = self.managed.sync(SyncOptions { only, manual: check == Check::Manual }, &on).await;
        if report.changed() {
            self.warm_up();
        }
        report
    }

    /// Отказ сети, о котором проверка молчит ([`quiet`]). true — событие проглочено.
    fn hush(&self, check: Check, e: &SyncEvent) -> bool {
        let SyncEvent::Done { name, outcome: SyncResult::Failed { reason, .. } } = e else {
            return false;
        };
        if !quiet(check, self.supply.store.installed(name.as_str()).is_some(), *reason) {
            return false;
        }
        self.missed.store(true, Ordering::SeqCst);
        self.settle_component(*name);
        true
    }

    /// Проверка без связи промолчала или отказала «нет сети», а задание только что скачалось —
    /// сеть вернулась: проверить сейчас, а не через 6 часов. Только когда скачиваний больше
    /// нет: yt-dlp и deno не отнимают канал у видео. `None` — проверять нечего или некогда.
    pub(super) fn retry_offline(self: &Arc<Self>) -> Option<tokio::task::JoinHandle<()>> {
        if self.downloads_running() > 0 {
            return None;
        }
        let st = self.status();
        let missed = self.missed.load(Ordering::SeqCst);
        let ytdlp = missed || matches!(st.update, UpdatePhase::Failed { reason: UpdateFailure::Network, .. });
        let offline = |p: &ComponentPhase| matches!(p, ComponentPhase::Failed { reason: UpdateFailure::Network, .. });
        let components = missed || st.components.iter().any(|c| offline(&c.phase));
        if !ytdlp && !components {
            return None;
        }
        self.missed.store(false, Ordering::SeqCst);
        let me = self.clone();
        Some(tokio::spawn(async move {
            if ytdlp {
                me.run_update(me.status().channel, Check::Auto).await;
            }
            if components {
                me.sync_tools(None, Check::Auto, &|_| {}).await;
            }
        }))
    }

    /// `tools_sync()`: «Проверить обновления» и «повторите попытку».
    pub async fn tools_sync(self: &Arc<Self>) -> EngineStatus {
        self.sync_tools(None, Check::Manual, &|_| {}).await;
        self.status()
    }

    pub async fn tools_rollback(self: &Arc<Self>, name: ToolName) -> EngineStatus {
        self.set_phase(
            name,
            match self.managed.rollback(name).await {
                Ok(_) => ComponentPhase::Idle,
                Err(e) => ComponentPhase::Failed { reason: e.reason(), message: e.to_string() },
            },
        )
    }

    /// Чем движок ставит недостающий компонент. Если его уже ставит проверка при старте, ждём её
    /// под замком компонента — второй загрузки нет.
    pub(super) fn installer(self: &Arc<Self>) -> ToolInstaller {
        let me = Arc::downgrade(self);
        Arc::new(move |name| -> InstallFuture {
            let me = me.clone();
            Box::pin(async move {
                let svc = me.upgrade().ok_or("the app is shutting down")?;
                match svc.sync_tools(Some(name), Check::Manual, &|_| {}).await.results.pop() {
                    Some((_, SyncResult::Installed { version, .. } | SyncResult::UpToDate { version })) => Ok(version),
                    Some((_, SyncResult::Failed { message: why, .. } | SyncResult::Skipped { why })) => Err(why),
                    None => Err(format!("{} was not checked", name.as_str())),
                }
            })
        })
    }

    /// `engine_update({channel?})`: разовое, канал не запоминается. «Попробовать ночную сборку» —
    /// именно оно: запрет понижения не даст ближайшей проверке stable откатить её.
    pub async fn update(self: &Arc<Self>, channel: Option<Channel>) -> EngineStatus {
        self.run_update(channel.unwrap_or(self.status().channel), Check::Manual).await
    }

    /// Запомнить канал и обновиться.
    pub async fn set_channel(self: &Arc<Self>, channel: Channel) -> EngineStatus {
        if let Err(e) = self.updater().set_channel(channel) {
            return self.set_update(UpdatePhase::failed(&e));
        }
        self.run_update(channel, Check::Manual).await
    }

    pub async fn rollback(self: &Arc<Self>) -> EngineStatus {
        let done = self.updater().rollback().await;
        self.set_update(done.map_or_else(|e| UpdatePhase::failed(&e), |()| UpdatePhase::Idle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::service;
    use crate::testutil::{scratch, stored};

    #[test]
    fn периодическая_проверка_по_настенным_часам() {
        // Не tokio::time::sleep(6 ч): на macOS это 6 ч бодрствования, сон не считается.
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_793_000_000);
        assert!(!periodic_due(t0, t0 + Duration::from_secs(5 * 3600)));
        // Ноутбук проспал ночь: по часам прошло 7 ч — пора, хотя бодрствовал он минуты
        assert!(periodic_due(t0, t0 + Duration::from_secs(7 * 3600)));
        assert!(periodic_due(t0, t0 + PERIODIC_CHECK));
        // Часы перевели назад — не ждать лишние сутки
        assert!(periodic_due(t0, t0 - Duration::from_secs(24 * 3600)));
        assert!(PERIODIC_TICK < PERIODIC_CHECK / 12, "опрос часов — чаще, чем сама проверка");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn без_связи_компоненты_молчат_если_стоят_и_перепроверяются_после_задания() {
        let dir = scratch("api-offline");
        let s = service(&dir, |_| {});
        stored(&s.supply.store, "ffmpeg", "9.0.2-fs1");
        let phase = |name| s.status().component(name).phase.clone();
        let offline = |name| matches!(phase(name), ComponentPhase::Failed { reason: UpdateFailure::Network, .. });
        assert!(s.retry_offline().is_none(), "ничего не отказало — перепроверять нечего");

        // Обновление ffmpeg не дошло до сети — строка молчит; Deno ещё нет — это несостоявшаяся установка
        s.sync_tools(None, Check::Auto, &|_| {}).await;
        assert_eq!(phase(ToolName::Ffmpeg), ComponentPhase::Idle);
        assert!(offline(ToolName::Deno));

        // Во время скачивания не перепроверяем: канал отдан видео
        s.hold("j1");
        assert!(s.retry_offline().is_none());
        s.release("j1");
        s.retry_offline().expect("задание скачалось — сеть есть").await.unwrap();
        assert_eq!(phase(ToolName::Ffmpeg), ComponentPhase::Idle);

        // Щелчок по строке движка — ручная проверка: об отказе сказать, и следующая
        // автоматическая его не стирает
        s.sync_tools(None, Check::Manual, &|_| {}).await;
        assert!(offline(ToolName::Ffmpeg));
        s.sync_tools(None, Check::Auto, &|_| {}).await;
        assert!(offline(ToolName::Ffmpeg));
        let why = (s.installer())(ToolName::Deno).await.unwrap_err();
        assert!(why.starts_with("all sources failed: "), "{why}");
    }

    #[tokio::test]
    async fn без_связи_при_старте_yt_dlp_перепроверяется_после_задания() {
        let dir = scratch("api-ytdlp-offline");
        let s = service(&dir, |_| {});
        let failed = |reason| UpdatePhase::Failed { reason, message: "x".into() };
        s.set_update(failed(UpdateFailure::Network));
        // Задание скачалось — сеть есть: проверка сейчас (в тесте не запускаем)
        s.retry_offline().expect("перепроверка yt-dlp после удачного задания").abort();
        // Другой отказ (подпись, диск) — не «сеть вернулась»
        s.set_update(failed(UpdateFailure::Verification));
        assert!(s.retry_offline().is_none());
    }
}
