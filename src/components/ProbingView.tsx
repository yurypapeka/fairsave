// Чтение ссылки: индикатор — в самом поле; строка под полем — только когда есть что сказать:
// чтение затянулось, идёт починка (с числом и тонкой полосой), повтор после неё.
import { Progress } from "@mantine/core";
import { IconCheck } from "@tabler/icons-react";
import { useNow } from "../lib/clock";
import type { EngineStatus } from "../lib/contract";
import type { Screen } from "../state/machine";
import { probingStatus } from "../state/selectors";
import { assertNever } from "../lib/exhaustive";
import { useFmt } from "../lib/format";
import { repairProgress, repairText } from "../lib/repairs";
import { siteName } from "../lib/url";
import classes from "./Views.module.css";

export function ProbingView({
  screen,
  engine,
}: {
  screen: Extract<Screen, { name: "probing" }>;
  /** Статус движка — для хода починки */
  engine: EngineStatus | null;
}) {
  const fmt = useFmt();
  const { t } = fmt;
  const now = useNow();
  // Что сказать — решает машина (probingStatus): «всё ещё читаю» — от начала текущей попытки
  const phase = probingStatus(screen, now);
  // Ход починки — из engine://status, как у полосы загрузки: «· 42%», «· 12,0 / 38,5 МБ»
  const repair = screen.repairing ? repairProgress(screen.repairing, fmt, siteName(screen.url), engine) : null;
  const fraction = repair?.fraction ?? null;
  let status: string;
  switch (phase) {
    case "repairing":
      status = repair?.text ?? "";
      break;
    case "slow":
      status = t("probe.slow");
      break;
    case "retrying":
      status = t("repair.retrying");
      break;
    case "reading":
      // Просто читаем — индикатор в поле уже говорит это
      status = "";
      break;
    default:
      status = assertNever(phase);
  }

  return (
    <div className={classes.probing} aria-busy>
      {screen.repairs.map((r, i) => {
        const text = repairText(r, t);
        return text ? (
          <p key={i} className={classes.statusLine}>
            <IconCheck size={13} stroke={2} className={classes.noteOk} />
            <span>{text}</span>
          </p>
        ) : null;
      })}
      {status && (
        <p className={classes.statusLine} role="status">
          <span>{status}</span>
        </p>
      )}
      {fraction !== null && (
        <Progress
          value={Math.max(2, fraction * 100)}
          size={2}
          radius="xl"
          transitionDuration={250}
          aria-label={status}
          classNames={{ root: classes.repairTrack }}
        />
      )}
    </div>
  );
}
