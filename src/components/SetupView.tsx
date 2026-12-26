// Настройка: одна полоса на yt-dlp, ffmpeg и Deno — на месте поля ссылки; экран встаёт всякий
// раз, когда своей копии какого-то из трёх нет (setupVisible). Отказ — под полосой той же
// разметкой, что отказ чтения под полем (ProblemView), со ссылкой «повторите попытку» в строке.
import { Progress } from "@mantine/core";
import type { ReactNode } from "react";
import type { EngineStatus } from "../lib/contract";
import { SETUP_LINE, type SetupTotals, setupFailure, setupProgress } from "../lib/engine";
import { formatBytesPair } from "../lib/format";
import { usePlatform } from "../lib/platform";
import { useI18n } from "../i18n";
import { LinkButton } from "./LinkButton";
import { FailureLayout } from "./ProblemView";
import classes from "./Views.module.css";

/** «Настройка · 44,4 / 119,6 МБ» над полосой — на месте поля ссылки. */
export function SetupBar({ engine, totals }: { engine: EngineStatus; totals: SetupTotals }) {
  const { t, lang } = useI18n();
  const { unitBase } = usePlatform();
  const progress = setupProgress(engine, totals);
  // Пока не назван размер каждой недостающей загрузки — полоса пустая и без числа:
  // иначе она сдавала бы назад, когда приходит следующий размер
  const size = progress ? formatBytesPair(progress.done, progress.total, lang, unitBase) : null;
  const value = progress ? Math.max(2, (progress.done / progress.total) * 100) : 0;
  return (
    <div className={classes.overall}>
      <div className={classes.stats}>
        <span>{t("setup.title")}</span>
        {size && <span className={classes.percent}>{size}</span>}
      </div>
      <Progress
        value={value}
        size={6}
        radius="xl"
        transitionDuration={250}
        classNames={{ root: classes.progressRoot }}
        aria-label={size ? `${t("setup.title")} · ${size}` : t("setup.title")}
      />
    </div>
  );
}

/** Текст с действием-ссылкой на месте {retry}: «Проверьте подключение к интернету и повторите попытку». */
function withLink(text: string, link: ReactNode): ReactNode {
  const MARK = "\u0000";
  const at = text.indexOf(MARK);
  if (at < 0) return text;
  return (
    <>
      {text.slice(0, at)}
      {link}
      {text.slice(at + MARK.length)}
    </>
  );
}

/** Почему настройка стоит — под полосой, со ссылкой «повторите попытку»; null — идёт своим ходом. */
export function SetupProblem({
  engine,
  retrying,
  onRetry,
}: {
  engine: EngineStatus;
  retrying: boolean;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  const failure = setupFailure(engine);
  if (!failure) return null;
  // Недостижимо всё — «Нет связи» один раз, как у отказа чтения ссылки
  const headline = failure.kind === "offline" ? t("p.network.h") : t("setup.failed", { tool: failure.tool });
  const key = failure.kind === "offline" ? "setup.line.offline" : SETUP_LINE[failure.reason];
  const alone = key === null;
  const link = (
    <LinkButton onClick={onRetry} disabled={retrying}>
      {t(alone ? "setup.retry" : "setup.retryInline")}
    </LinkButton>
  );
  return (
    <FailureLayout
      tone="warning"
      headline={headline}
      setup
      hint={key === null ? link : withLink(t(key, { retry: "\u0000" }), link)}
    />
  );
}
