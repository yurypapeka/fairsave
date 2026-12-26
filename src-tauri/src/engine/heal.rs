//! Лечение по таксономии: какое действие на какой отказ, сама починка, опечатка в домене.

use std::time::Duration;

use serde::Serialize;

use super::{Engine, EngineEvent};
use crate::extract::{Failure, Recovery, ToolKind};
use crate::proc::{self, Cancel};
use crate::supply::managed::ToolName;
use crate::supply::potoken::Status;
use crate::supply::ytdlp::{Outcome, UpdatePhase};
use crate::supply::InstallError;

/// Какую починку начали — окно говорит об этом, пока она идёт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepairAction {
    UpdateExtractor,
    InstallPoToken,
    InstallTool,
}

/// Почему починка не состоялась; `why` рядом — для журнала.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotPossibleReason {
    AlreadyLatest,
    UpdateFailed,
    PoTokenAlreadyInstalled,
    PoTokenFailed,
    ToolInstallFailed,
}

/// Что движок предпринял, чтобы починиться.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Repair {
    /// Обновили извлекатель и повторили.
    UpdatedExtractor { from: Option<String>, to: String },
    /// Поставили провайдер токенов и повторили.
    InstalledPoToken { version: String },
    /// Поставили ffmpeg или deno и продолжили.
    InstalledTool { tool: ToolName, version: String },
    /// Починка не помогла или не применима.
    NotPossible {
        reason: NotPossibleReason,
        /// Установленная версия — для already_latest.
        version: Option<String>,
        why: String,
    },
}

impl Repair {
    fn not_possible(reason: NotPossibleReason, why: impl Into<String>) -> Self {
        Repair::NotPossible { reason, version: None, why: why.into() }
    }

    fn helped(&self) -> bool {
        !matches!(self, Repair::NotPossible { .. })
    }
}

impl Engine {
    /// Починка с событиями для окна; сделанное — в `repairs`. None — отменили во время
    /// починки или лечения нет; Some(true) — помогла, отмены не было: можно повторять.
    pub(super) async fn heal(
        &self,
        failure: &Failure,
        action: RepairAction,
        cancel: &Cancel,
        on_event: &(dyn Fn(EngineEvent) + Send + Sync),
        repairs: &mut Vec<Repair>,
    ) -> Option<bool> {
        on_event(EngineEvent::Repairing { action, tool: tool_for(failure) });
        let repair = self.repair_cancellable(failure, cancel).await?;
        on_event(EngineEvent::Repaired { repair: repair.clone() });
        let helped = repair.helped();
        repairs.push(repair);
        Some(helped && !cancel.is_cancelled())
    }

    /// Починка в отдельной задаче: отмена возвращает управление сразу, а начатое
    /// обновление спокойно доделывается в фоне (оно общее, а не задания).
    /// None — отменили раньше, чем починка закончилась.
    pub(super) async fn repair_cancellable(&self, failure: &Failure, cancel: &Cancel) -> Option<Repair> {
        let engine = self.clone();
        let failure = failure.clone();
        let mut task = tokio::spawn(async move { engine.repair(&failure).await });
        loop {
            tokio::select! {
                r = &mut task => return r.ok().flatten(),
                _ = tokio::time::sleep(Duration::from_millis(100)) => {
                    if cancel.is_cancelled() {
                        return None;
                    }
                }
            }
        }
    }

    /// Применить лечение, которое назначила таксономия.
    /// Возвращает None, если лечения для этого класса не предусмотрено.
    pub(super) async fn repair(&self, failure: &Failure) -> Option<Repair> {
        match failure.recovery() {
            Recovery::UpdateExtractor => {
                let updater = self.updater();
                let before = updater.installed_version();
                let report = |phase| (self.on_update)(phase);
                let outcome = updater.ensure_current(updater.channel(), true, &report).await;
                let (repair, phase) = update_repair(before, outcome);
                report(phase);
                Some(repair)
            }
            Recovery::EnablePoToken => {
                let failed = |why: String| Repair::not_possible(NotPossibleReason::PoTokenFailed, why);
                let pot = self.potoken();
                if let Status::Ready { version } = proc::blocking(|| pot.status()) {
                    let why = format!("the token provider {version} is already installed");
                    return Some(Repair::not_possible(NotPossibleReason::PoTokenAlreadyInstalled, why));
                }
                // Провайдер работает на deno: нет его — сначала deno
                if self.tools().deno.is_none() {
                    if let Err(why) = (self.installer)(ToolName::Deno).await {
                        return Some(failed(format!("the token provider needs deno: {why}")));
                    }
                }
                Some(match self.potoken().install().await {
                    Ok(version) => Repair::InstalledPoToken { version },
                    Err(e) => failed(e.to_string()),
                })
            }
            // Тот, что уже ставится в фоне, ждём под его замком, а не качаем второй раз.
            Recovery::InstallTool => {
                let tool = tool_for(failure)?;
                Some(match (self.installer)(tool).await {
                    Ok(version) => Repair::InstalledTool { tool, version },
                    Err(why) => Repair::not_possible(NotPossibleReason::ToolInstallFailed, why),
                })
            }
            // Остальное лечится не нами: ждать, дать cookies, освободить диск
            // или смириться. Автоматический повтор тут только навредит.
            _ => None,
        }
    }
}

/// Итог обновления → починка и фаза для строки движка.
///
/// `before` — версия, на которой случился отказ, снятая до замка обновлений: пока ждали
/// замок, свежую могла поставить другая проверка — тогда «уже свежая» значит «обновлено»,
/// и повтор обязателен.
fn update_repair(before: Option<String>, outcome: Result<Outcome, InstallError>) -> (Repair, UpdatePhase) {
    match outcome {
        Ok(Outcome::Updated { to }) => (
            Repair::UpdatedExtractor { from: before.clone(), to: to.clone() },
            UpdatePhase::Updated { from: before, to },
        ),
        Ok(Outcome::UpToDate { version }) => {
            let phase = UpdatePhase::UpToDate { version: version.clone() };
            if before.as_ref() != Some(&version) {
                return (Repair::UpdatedExtractor { from: before, to: version }, phase);
            }
            // Уже свежайшее — обновление не поможет, и врать об этом нельзя.
            let why = format!("yt-dlp {version} is already the latest");
            (Repair::NotPossible { reason: NotPossibleReason::AlreadyLatest, version: Some(version), why }, phase)
        }
        Err(e) => (Repair::not_possible(NotPossibleReason::UpdateFailed, e.to_string()), UpdatePhase::failed(&e)),
    }
}

/// По этому имени проверяем, есть ли связь вообще: туда ходит проверка обновлений yt-dlp.
pub(super) const REFERENCE_HOST: &str = "github.com";

/// Сколько ждать ответа DNS на каждое из двух имён (спрашиваем одновременно).
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(3);

/// Проба не дошла до сайта по сети — правда ли нет связи. Имя сайта не находится, а
/// `reference` находится — связь есть, такого сайта нет (опечатка в домене); иначе — сеть.
pub(super) async fn site_missing(url: &str, reference: &str) -> bool {
    let Some(host) = reqwest::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned)) else {
        return false;
    };
    let (site, reachable) = tokio::join!(resolves(&host), resolves(reference));
    !site && reachable
}

async fn resolves(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match tokio::time::timeout(LOOKUP_TIMEOUT, tokio::net::lookup_host((host, 443))).await {
        Ok(Ok(mut addrs)) => addrs.next().is_some(),
        _ => false,
    }
}

/// Какая починка назначена.
pub(super) fn repair_action(failure: &Failure) -> Option<RepairAction> {
    match failure.recovery() {
        Recovery::UpdateExtractor => Some(RepairAction::UpdateExtractor),
        Recovery::EnablePoToken => Some(RepairAction::InstallPoToken),
        Recovery::InstallTool => Some(RepairAction::InstallTool),
        _ => None,
    }
}

/// Какой компонент закрывает недостающий инструмент: ffprobe едет с ffmpeg.
fn tool_for(failure: &Failure) -> Option<ToolName> {
    match failure {
        Failure::MissingTool { tool: ToolKind::Ffmpeg | ToolKind::Ffprobe } => Some(ToolName::Ffmpeg),
        Failure::MissingTool { tool: ToolKind::JsRuntime } => Some(ToolName::Deno),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;
    use crate::testutil::scratch;

    #[tokio::test]
    async fn опечатка_в_домене_не_выдаётся_за_нет_связи() {
        // Опечатка в домене — не «Нет связи». Без сети: .invalid не существует (RFC 6761),
        // localhost есть всегда.
        assert!(site_missing("https://www.nonexistent-fairsave-check.invalid/watch?v=5LmDMv-HR18", "localhost").await);
        // Имя сайта находится — сайт лежит или не отвечает: это по-прежнему сеть
        assert!(!site_missing("https://localhost/watch?v=x", "localhost").await);
        // Не находится ничего — нет связи
        assert!(
            !site_missing("https://a.nonexistent-fairsave-check.invalid/", "b.nonexistent-fairsave-check.invalid")
                .await
        );
        // Адрес — IP, DNS ни при чём
        assert!(!site_missing("http://192.0.2.1/video", "localhost").await);
        assert!(!site_missing("http://[::1]:8080/video", "localhost").await);
        assert!(!site_missing("not a url", "localhost").await);
    }

    /// Где автоматическая починка бессмысленна — ни обновления, ни провайдера, ни установки.
    #[test]
    fn лечение_по_отказу() {
        let cases = [
            ("DRM", Failure::Drm, None),
            ("приватное", Failure::Private, None),
            ("не найдено", Failure::NotFound, None),
            ("геоблок", Failure::GeoBlocked { countries: vec![] }, None),
            ("капча", Failure::BotCheck, None),
            ("ограничение частоты", Failure::RateLimited, None),
            ("нет места", Failure::NoDiskSpace { in_output: false }, None),
            ("канал", Failure::Channel, None),
            ("обрезанная ссылка", Failure::TruncatedUrl, None),
            ("эфир без записи", Failure::LiveNoRecording, None),
            ("формат недоступен", Failure::FormatUnavailable, None),
            ("субтитры не скачались", Failure::SubtitlesFailed, None),
            ("таймаут", Failure::Timeout, None),
            // Нет форматов → SabrOnly → провайдер на 154 МБ впустую
            ("плейлист", Failure::Playlist { count: Some(4) }, None),
            ("нет ffmpeg", Failure::MissingTool { tool: ToolKind::Ffmpeg }, Some(RepairAction::InstallTool)),
            // Главный сценарий продукта: сервис закрылся, извлекатель отстал
            ("протухший извлекатель", Failure::ExtractorOutdated, Some(RepairAction::UpdateExtractor)),
            ("SABR", Failure::SabrOnly, Some(RepairAction::InstallPoToken)),
            ("нужен PO-токен", Failure::PoTokenRequired, Some(RepairAction::InstallPoToken)),
        ];
        for (label, f, want) in cases {
            assert_eq!(repair_action(&f), want, "{label}");
        }
    }

    #[test]
    fn какой_инструмент_ставит_лечение() {
        let cases = [
            ("ffmpeg", ToolKind::Ffmpeg, ToolName::Ffmpeg),
            ("ffprobe едет с ffmpeg", ToolKind::Ffprobe, ToolName::Ffmpeg),
            ("JS-рантайм — deno", ToolKind::JsRuntime, ToolName::Deno),
        ];
        for (label, tool, want) in cases {
            assert_eq!(tool_for(&Failure::MissingTool { tool }), Some(want), "{label}");
        }
        assert_eq!(tool_for(&Failure::Drm), None);
    }

    #[test]
    fn починка_после_чужого_обновления_это_обновление_и_повтор() {
        // Отказ на 2026.07.04; пока починка ждала замок, проверка при старте поставила
        // 2026.08.19 — новый бинарник ещё не пробовали: это обновление, а не «уже последняя».
        let latest = || Ok(Outcome::UpToDate { version: "2026.08.19".into() });
        let phase = UpdatePhase::UpToDate { version: "2026.08.19".into() };
        let updated = Repair::UpdatedExtractor { from: Some("2026.07.04".into()), to: "2026.08.19".into() };
        assert!(updated.helped(), "повтор обязателен");
        assert_eq!(update_repair(Some("2026.07.04".into()), latest()), (updated, phase.clone()));
        // Та же версия — правда «уже последняя», повтор бесполезен
        let (r, got) = update_repair(Some("2026.08.19".into()), latest());
        assert!(matches!(r, Repair::NotPossible { reason: NotPossibleReason::AlreadyLatest, .. }));
        assert!(!r.helped());
        assert_eq!(got, phase);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn провайдер_без_deno_сначала_ставит_deno() {
        let dir = scratch("pot-deno");
        let e = engine(&dir, &[]);
        let r = e.repair(&Failure::SabrOnly).await.unwrap();
        let why = "the token provider needs deno: offline";
        assert_eq!(r, Repair::not_possible(NotPossibleReason::PoTokenFailed, why));
        assert!(!e.potoken().is_installed());
    }
}
