//! EngineStatus — состояние движка, как его видит окно.

use serde::Serialize;

use super::{Check, Service};
use crate::proc::lock;
use crate::supply::managed::{ComponentPhase, ComponentStatus, SyncEvent, SyncResult, ToolName};
use crate::supply::net::UpdateFailure;
use crate::supply::store::Store;
use crate::supply::ytdlp::{Channel, UpdatePhase, Updater};
use crate::supply::Supply;

/// Обновление самого приложения (selfupdate.rs).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum AppUpdate {
    /// Сборка себя не обновляет: нет адреса выпусков или это не установленное приложение.
    Off,
    /// Новее нет, или ещё не проверяли.
    Idle,
    /// Есть новее, автообновление выключено.
    Available {
        version: String,
    },
    Downloading {
        version: String,
        percent: Option<u8>,
    },
    /// Скачано и проверено: установится при выходе.
    Ready {
        version: String,
    },
    /// Отсюда не установить (образ диска, папка без права записи, уже не встала); page — страница выпуска.
    Manual {
        version: String,
        page: Option<String>,
    },
    CheckFailed,
    DownloadFailed {
        version: String,
    },
}

/// Всё, что окно знает о движке.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineStatus {
    /// Номер снимка: ответ команды и события идут в окно разными путями, и более старый мог бы
    /// прийти последним.
    pub rev: u64,
    pub ytdlp_version: Option<String>,
    pub channel: Channel,
    pub update: UpdatePhase,
    /// ffmpeg и deno — всегда оба, в этом порядке.
    pub components: Vec<ComponentStatus>,
    pub app_update: AppUpdate,
}

pub(super) type StatusSink = Box<dyn Fn(&EngineStatus) + Send + Sync>;

impl EngineStatus {
    pub(super) fn read(supply: &Supply) -> Self {
        let component = |name| ComponentStatus {
            name,
            version: None,
            phase: ComponentPhase::Idle,
            license: None,
            source_url: None,
        };
        let mut st = Self {
            rev: 0,
            ytdlp_version: None,
            channel: Channel::Stable,
            update: UpdatePhase::Idle,
            components: ToolName::ALL.map(component).into(),
            app_update: AppUpdate::Off,
        };
        st.reread(supply);
        st
    }

    /// Что стоит на диске. Фаз не трогает: их ведут события установки.
    fn reread(&mut self, supply: &Supply) {
        let updater = Updater::new(supply.clone());
        self.ytdlp_version = updater.installed_version();
        self.channel = updater.channel();
        for c in &mut self.components {
            c.reread(&supply.store);
        }
    }

    pub(super) fn component(&mut self, name: ToolName) -> &mut ComponentStatus {
        self.components.iter_mut().find(|c| c.name == name).expect("в статусе всегда оба компонента")
    }
}

impl ComponentStatus {
    fn reread(&mut self, store: &Store) {
        self.version = store.installed(self.name.as_str());
        let mut slot = store.slot(self.name.as_str());
        let meta = self.version.as_ref().and_then(|v| slot.meta.remove(v)).unwrap_or_default();
        (self.license, self.source_url) = (meta.license, meta.source);
    }
}

/// Промолчать ли об отказе: автоматическая проверка, не дошедшая до сети, молчит — её срок
/// может прийтись на «тёмное» пробуждение спящего Mac (Power Nap). Только когда рабочая
/// копия есть (`present`): без неё отказ нужен экрану настройки.
pub(super) fn quiet(check: Check, present: bool, reason: UpdateFailure) -> bool {
    check == Check::Auto && present && reason == UpdateFailure::Network
}

fn is_running(phase: &UpdatePhase) -> bool {
    matches!(phase, UpdatePhase::Checking | UpdatePhase::Downloading { .. } | UpdatePhase::Verifying)
}

impl Service {
    pub fn status(&self) -> EngineStatus {
        lock(&self.status).clone()
    }

    /// Изменить статус и сообщить окну — только если что-то поменялось. Окну сообщаем под тем же
    /// замком: иначе два потока могли бы отдать свои снимки в обратном порядке.
    pub(super) fn update_status(&self, change: impl FnOnce(&mut EngineStatus)) -> EngineStatus {
        let mut st = lock(&self.status);
        let before = st.clone();
        change(&mut st);
        if *st != before {
            st.rev += 1;
            (self.sink)(&st);
        }
        st.clone()
    }

    pub fn refresh(&self) -> EngineStatus {
        self.update_status(|st| st.reread(&self.supply))
    }

    pub fn set_app_update(&self, app_update: AppUpdate) {
        self.update_status(|st| st.app_update = app_update);
    }

    /// Фаза обновления yt-dlp; вместе с концом — и версия, что теперь стоит.
    pub(super) fn set_update(&self, phase: UpdatePhase) -> EngineStatus {
        self.update_status(|st| {
            if !is_running(&phase) {
                st.reread(&self.supply);
                lock(&self.settled).update = phase.clone();
            }
            st.update = phase;
        })
    }

    pub(super) fn set_phase(&self, name: ToolName, phase: ComponentPhase) -> EngineStatus {
        self.update_status(|st| {
            let c = st.component(name);
            // Прогресс приходит до 10 раз в секунду: диск читаем, только когда всё кончилось
            if matches!(phase, ComponentPhase::Idle | ComponentPhase::Failed { .. }) {
                c.reread(&self.supply.store);
                lock(&self.settled).component(name).phase = phase.clone();
            }
            c.phase = phase;
        })
    }

    /// Проверка промолчала об отказе сети: в строке — итог прошлой.
    pub(super) fn settle_update(&self) -> EngineStatus {
        let before = lock(&self.settled).update.clone();
        self.set_update(before)
    }

    pub(super) fn settle_component(&self, name: ToolName) -> EngineStatus {
        let before = lock(&self.settled).component(name).phase.clone();
        self.set_phase(name, before)
    }

    pub(super) fn on_sync_event(&self, e: &SyncEvent) {
        match e {
            SyncEvent::Checking { names } => {
                for n in names {
                    self.set_phase(*n, ComponentPhase::Checking);
                }
            }
            SyncEvent::Downloading { name, done, total } => {
                self.set_phase(*name, ComponentPhase::Downloading { done: *done, total: *total });
            }
            SyncEvent::Verifying { name } => {
                self.set_phase(*name, ComponentPhase::Verifying);
            }
            SyncEvent::Done { name, outcome } => {
                let phase = match outcome {
                    SyncResult::Failed { reason, message } => {
                        ComponentPhase::Failed { reason: *reason, message: message.clone() }
                    }
                    // Пропуск без своей копии (сборки под эту систему нет) — отказ установки: первый
                    // запуск ждёт все три инструмента и без отказа ждал бы вечно.
                    SyncResult::Skipped { why } if self.supply.store.installed(name.as_str()).is_none() => {
                        ComponentPhase::Failed { reason: UpdateFailure::Other, message: why.clone() }
                    }
                    _ => ComponentPhase::Idle,
                };
                self.set_phase(*name, phase);
            }
            SyncEvent::Manifest { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::tests::service;
    use crate::testutil::{scratch, stored};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn статус_по_контракту() {
        let dir = scratch("api-contract");
        let supply = Supply::new(&dir);
        stored(&supply.store, "ytdlp", "2026.08.19");
        let v = serde_json::to_value(EngineStatus::read(&supply)).unwrap();
        let none = |name: &str| json!({"name": name, "version": null, "phase": {"phase": "idle"}, "license": null, "source_url": null});
        assert_eq!(
            v,
            json!({"rev": 0, "ytdlp_version": "2026.08.19", "channel": "stable",
                "update": {"phase": "idle"}, "components": [none("ffmpeg"), none("deno")],
                "app_update": {"phase": "off"}})
        );
        let manual = AppUpdate::Manual { version: "0.2.0".into(), page: None };
        assert_eq!(serde_json::to_value(manual).unwrap(), json!({"phase": "manual", "version": "0.2.0", "page": null}));
    }

    #[test]
    fn окно_узнаёт_о_каждом_изменении_один_раз_и_по_порядку() {
        let dir = scratch("api-sink");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let s = service(&dir, move |st| sink.lock().unwrap().push(st.rev));
        std::thread::scope(|scope| {
            for t in 0..8 {
                let s = &s;
                scope.spawn(move || {
                    for done in 0..50 {
                        s.set_phase(ToolName::Deno, ComponentPhase::Downloading { done: t * 100 + done, total: None });
                    }
                });
            }
        });
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen, (1..=seen.len() as u64).collect::<Vec<_>>());
        assert_eq!(s.status().rev, seen.len() as u64);
        let rev = s.refresh().rev;
        assert_eq!(s.refresh().rev, rev, "ничего не поменялось");
    }

    #[test]
    fn фазы_установки_доходят_до_статуса() {
        let dir = scratch("api-phases");
        let s = service(&dir, |_| {});
        let phase = |name| s.status().component(name).phase.clone();
        let done = |name, outcome| s.on_sync_event(&SyncEvent::Done { name, outcome });
        s.on_sync_event(&SyncEvent::Checking { names: ToolName::ALL.into() });
        s.on_sync_event(&SyncEvent::Downloading { name: ToolName::Ffmpeg, done: 4_100_000, total: Some(10_516_628) });
        assert_eq!(phase(ToolName::Ffmpeg), ComponentPhase::Downloading { done: 4_100_000, total: Some(10_516_628) });
        assert_eq!(phase(ToolName::Deno), ComponentPhase::Checking);
        s.refresh();
        assert!(matches!(phase(ToolName::Ffmpeg), ComponentPhase::Downloading { .. }), "диск фаз не трогает");

        // Встал — версия приходит вместе с концом установки, а не после него
        stored(&s.supply.store, "ffmpeg", "9.1-fs1");
        done(ToolName::Ffmpeg, SyncResult::Installed { version: "9.1-fs1".into(), from: None });
        let mut st = s.status();
        let ffmpeg = st.component(ToolName::Ffmpeg);
        assert_eq!((ffmpeg.version.as_deref(), &ffmpeg.phase), (Some("9.1-fs1"), &ComponentPhase::Idle));

        // Пропуск без своей копии — отказ: первый запуск иначе ждал бы вечно; со своей — ничего не случилось
        let skipped = || SyncResult::Skipped { why: "2.9.7 failed here before".into() };
        done(ToolName::Deno, skipped());
        let failed =
            ComponentPhase::Failed { reason: UpdateFailure::Other, message: "2.9.7 failed here before".into() };
        assert_eq!(phase(ToolName::Deno), failed);
        stored(&s.supply.store, "deno", "2.9.6");
        done(ToolName::Deno, skipped());
        assert_eq!(phase(ToolName::Deno), ComponentPhase::Idle);
    }

    #[test]
    fn автоматическая_проверка_об_отказе_сети_молчит() {
        // «Не удалось проверить обновления» висело всё утро: срок проверки пришёлся на «тёмное»
        // пробуждение спящего Mac.
        assert!(quiet(Check::Auto, true, UpdateFailure::Network));
        assert!(!quiet(Check::Manual, true, UpdateFailure::Network), "щелчок по строке движка — сказать");
        assert!(!quiet(Check::Auto, false, UpdateFailure::Network), "без рабочей копии — «Нет связи» в «Настройке»");
        for reason in [UpdateFailure::Disk, UpdateFailure::Verification, UpdateFailure::Blocked, UpdateFailure::Other] {
            assert!(!quiet(Check::Auto, true, reason), "{reason:?} — не сеть, об этом говорим");
        }
    }

    #[test]
    fn молчание_оставляет_итог_прошлой_проверки() {
        let dir = scratch("api-settled");
        let s = service(&dir, |_| {});
        let running =
            [UpdatePhase::Checking, UpdatePhase::Downloading { done: 1, total: None }, UpdatePhase::Verifying];
        let failed = |message: &str| UpdatePhase::Failed { reason: UpdateFailure::Network, message: message.into() };
        for settled in [UpdatePhase::Idle, UpdatePhase::UpToDate { version: "2026.11.23".into() }, failed("ручная")]
        {
            s.set_update(settled.clone());
            for phase in running.clone() {
                s.set_update(phase);
                assert_eq!(s.settle_update().update, settled);
            }
        }

        // Ручная проверка отказала, пока шла автоматическая: той её отказ не стереть
        let deno = |mut st: EngineStatus| st.component(ToolName::Deno).phase.clone();
        let failed = ComponentPhase::Failed { reason: UpdateFailure::Network, message: "ручная".into() };
        s.set_phase(ToolName::Deno, ComponentPhase::Checking);
        assert_eq!(deno(s.settle_component(ToolName::Deno)), ComponentPhase::Idle);
        s.set_phase(ToolName::Deno, ComponentPhase::Checking);
        s.set_phase(ToolName::Deno, failed.clone());
        s.set_phase(ToolName::Deno, ComponentPhase::Checking);
        assert_eq!(deno(s.settle_component(ToolName::Deno)), failed);
    }
}
