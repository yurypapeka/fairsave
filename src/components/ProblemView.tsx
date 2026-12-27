// Отказ: фраза цвета отказа слева, «Журнал ошибок» справа, под ними — действие ссылкой и
// раскрытый журнал. Отказ чтения стоит под полем (App.tsx), отказ скачивания — карточкой над формой.
import { Collapse, CopyButton, Loader, RingProgress, Tooltip, UnstyledButton } from "@mantine/core";
import { IconCheck, IconChevronRight, IconCopy } from "@tabler/icons-react";
import type { ReactNode } from "react";
import { useCountdown } from "../lib/clock";
import type { EngineStatus } from "../lib/contract";
import { assertNever } from "../lib/exhaustive";
import { formatTimecode } from "../lib/format";
import { audioLabel, resolutionLabel } from "../lib/labels";
import { usePlatform } from "../lib/platform";
import { type ProblemAction, type ProblemTone, describeProblem, logOf } from "../lib/problem";
import { reportProblem } from "../lib/report";
import { type MessageKey, useI18n } from "../i18n";
import { selectedLabel } from "../state/form";
import type { ProblemState } from "../state/machine";
import type { FailedScreen } from "../state/selectors";
import type { Actions } from "../state/store";
import { metrics, typeScale } from "../theme";
import { LinkButton } from "./LinkButton";
import classes from "./ProblemView.module.css";

/**
 * Разметка отказа: фраза цвета отказа, справа в её строке — right («Журнал ошибок»), под ней —
 * hint (строка настройки) и остальное. compact — карточка над формой; setup — под полосой
 * настройки, вровень с её подписью.
 */
export function FailureLayout({
  tone,
  headline,
  compact = false,
  setup = false,
  right,
  hint,
  children,
}: {
  tone: ProblemTone;
  headline: ReactNode;
  compact?: boolean;
  setup?: boolean;
  right?: ReactNode;
  hint?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div
      className={classes.failure}
      data-compact={compact || undefined}
      data-tone={tone}
      data-setup={setup || undefined}
      role="alert"
    >
      <div className={classes.row}>
        <p className={classes.message}>{headline}</p>
        {right}
      </div>
      {hint && <p className={classes.hint}>{hint}</p>}
      {children}
    </div>
  );
}

export function ProblemView({
  screen,
  engine,
  actions,
}: {
  screen: FailedScreen;
  engine: EngineStatus | null;
  actions: Actions;
}) {
  const { t, lang } = useI18n();
  const { os } = usePlatform();
  const form = screen.name === "download_failed" ? screen.form : null;
  const { tone, headline, action } = describeProblem(screen.problem, {
    stage: form ? "download" : "probe",
    engine,
    os,
    lang,
    url: screen.url,
    partialDrm: form?.media.has_drm ?? false,
    drmNext: form && selectedLabel(form, { video: resolutionLabel, audio: audioLabel }),
    noNewer: screen.noNewer,
  });
  const log = logOf(screen.problem);
  return (
    <FailureLayout
      tone={tone}
      headline={headline}
      compact={form !== null}
      right={
        log && (
          <button
            type="button"
            className={classes.detailsToggle}
            data-open={screen.detailsOpen || undefined}
            aria-expanded={screen.detailsOpen}
            onClick={() => actions.dispatch({ type: "toggle_details" })}
          >
            <IconChevronRight size={13} stroke={2} className={classes.chevron} />
            {t("details.show")}
          </button>
        )
      }
    >
      {action && <ActionLine action={action} screen={screen} actions={actions} />}
      {log && (
        <Collapse expanded={screen.detailsOpen} transitionDuration={150}>
          <div className={classes.detailBox}>
            <pre data-selectable>{log}</pre>
            <div className={classes.detailActions}>
              <LinkButton onClick={() => void reportProblem(engine, screen)}>{t("report.problem")}</LinkButton>
              <CopyButton value={log} timeout={1500}>
                {({ copied, copy }) => (
                  <Tooltip label={copied ? t("details.copied") : t("details.copy")}>
                    <UnstyledButton className={classes.detailCopy} onClick={copy} aria-label={t("details.copy")}>
                      {copied ? <IconCheck size={14} /> : <IconCopy size={14} />}
                    </UnstyledButton>
                  </Tooltip>
                )}
              </CopyButton>
            </div>
          </div>
        </Collapse>
      )}
    </FailureLayout>
  );
}

const ACTION_LABEL: Record<ProblemAction, MessageKey> = {
  retry: "action.retry",
  nightly: "action.nightly",
  check_update: "action.checkAgain",
  choose_folder: "action.chooseFolder",
  choose_disk: "action.chooseDisk",
  reload: "action.reload",
  no_subs: "action.noSubs",
};

function run(action: ProblemAction, actions: Actions) {
  switch (action) {
    case "retry":
      return actions.retry();
    case "nightly":
    case "check_update":
      return void actions.tryNightly();
    case "choose_folder":
    case "choose_disk":
      return void actions.chooseFolderAndRetry();
    case "reload":
      return actions.reload();
    case "no_subs":
      return actions.downloadWithoutSubs();
    default:
      return assertNever(action);
  }
}

/**
 * Единственное действие отказа — ссылкой под фразой (Anchor Mantine кнопкой). Ожидание
 * (retry_after): справа кольцо, которое опустевает, пока идёт отсчёт, ссылка выключена до
 * конца. Пока действие идёт (папка, ночная сборка), ссылка выключена, справа крутилка.
 */
function ActionLine({ action, screen, actions }: { action: ProblemAction; screen: ProblemState; actions: Actions }) {
  const { t } = useI18n();
  const { os } = usePlatform();
  const left = useCountdown(screen.retryAt);
  const counting = action === "retry" && left > 0;
  const total = screen.retryAt === null ? 0 : (screen.retryAt - screen.since) / 1000;
  const remaining = total > 0 ? Math.min(1, left / total) : 0;
  const time = t("action.retryIn", { time: formatTimecode(left, false, 0) });
  const busy = screen.pending;
  // Кольцо и крутилка — с кегль строки, центром на середине заглавной буквы. Mantine рисует
  // круг диаметром 0.9 · size − thickness (get-curve-props.ts), коробка больше круга;
  // vertical-align ставит её середину на середину заглавной
  const body = (os === "windows" ? typeScale.windows : typeScale.mac).body;
  const cap = body * metrics.capHeight;
  const indicator = body * metrics.linkIndicator;
  const ringBox = (indicator + metrics.countdownStroke) / 0.9;
  // Справа от ссылки — кольцо или крутилка через пробел шрифта строки, неразрывный:
  // обычный пробел между элементами flex не рисуется
  return (
    <div className={classes.actionLine}>
      <Tooltip label={time} disabled={!counting}>
        <span className={classes.actionTarget}>
          <LinkButton
            disabled={counting || busy}
            onClick={() => run(action, actions)}
            aria-label={counting ? `${t(ACTION_LABEL[action])} · ${time}` : undefined}
          >
            {t(ACTION_LABEL[action])}
          </LinkButton>
          {(counting || busy) && "\u00a0"}
          {counting && (
            <RingProgress
              size={ringBox}
              thickness={metrics.countdownStroke}
              roundCaps
              rootColor="var(--fs-border)"
              transitionDuration={1000}
              sections={[{ value: remaining * 100, color: "var(--fs-accent)" }]}
              classNames={{ root: classes.ring, svg: classes.ringSvg }}
              style={{ verticalAlign: -(ringBox - cap) / 2 }}
              aria-hidden
            />
          )}
          {busy && (
            <Loader
              size={indicator}
              color="var(--fs-dim)"
              style={{ verticalAlign: -(indicator - cap) / 2 }}
              aria-hidden
            />
          )}
        </span>
      </Tooltip>
    </div>
  );
}
