import { IconCircleCheckFilled, IconInfoCircle } from "@tabler/icons-react";
import { api } from "../lib/api";
import type { DownloadNote, SponsorMode } from "../lib/contract";
import { assertNever } from "../lib/exhaustive";
import { displayPath, formatBytes } from "../lib/format";
import { usePlatform } from "../lib/platform";
import { repairText } from "../lib/repairs";
import { type I18n, useI18n } from "../i18n";
import type { DoneResult } from "../state/machine";
import { LinkButton } from "./LinkButton";
import classes from "./Views.module.css";

function noteText(n: DownloadNote, t: I18n["t"], path: string, sponsor: SponsorMode | null): string {
  switch (n) {
    case "subtitles_missing":
      return t("note.subsMissing");
    case "subtitles_unsupported":
      return t("note.subsUnsupported", { ext: path.slice(path.lastIndexOf(".") + 1) });
    case "sponsorblock_unavailable":
      // Просили вырезать — «не отмечены» было бы не про то
      return t(sponsor === "remove" ? "note.sponsorUnavailableCut" : "note.sponsorUnavailable");
    default:
      return assertNever(n);
  }
}

/** Карточка «Готово»: галочка, «Сохранено», путь целиком (переносится), размер и действия строкой. */
export function DoneView({ result, home }: { result: DoneResult; home: string | null }) {
  const { t, lang } = useI18n();
  const { os, unitBase, tildeHome } = usePlatform();
  const repairs = result.repairs.map((r) => repairText(r, t)).filter((x): x is string => !!x);
  return (
    <div className={classes.stack}>
      <div className={classes.done}>
        <IconCircleCheckFilled size={56} className={classes.doneIcon} />
        <div className={classes.doneTitle}>{t("done.saved")}</div>
        <div className={classes.donePath} data-selectable>
          {displayPath(result.path, home, tildeHome)}
        </div>
        <div className={classes.doneMeta}>
          <span>{formatBytes(result.bytes, lang, unitBase)}</span>
          <span className={classes.sep}>·</span>
          <LinkButton onClick={() => api().revealFile(result.path)}>
            {t(os === "windows" ? "done.reveal.win" : "done.reveal.mac")}
          </LinkButton>
          <span className={classes.sep}>·</span>
          <LinkButton onClick={() => api().openFile(result.path)}>{t("done.open")}</LinkButton>
        </div>
      </div>
      {result.notes.map((n) => (
        <p key={n} className={classes.note}>
          <IconInfoCircle size={13} stroke={2} />
          <span>{noteText(n, t, result.path, result.request.sponsorblock)}</span>
        </p>
      ))}
      {repairs.map((r, i) => (
        <p key={i} className={classes.note}>
          <IconCircleCheckFilled size={13} className={classes.noteOk} />
          <span>{r}</span>
        </p>
      ))}
    </div>
  );
}
