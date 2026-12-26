// Низ окна: главная кнопка экрана. «Скачать» и папка — одна кнопка-тандем: слева «Скачать» с размером и имя файла
// второй строкой, справа за чертой — папка (полный путь — в её подсказке).
import { Button, Tooltip, UnstyledButton } from "@mantine/core";
import { IconFolder } from "@tabler/icons-react";
import { displayPath, formatSize } from "../lib/format";
import { usePlatform } from "../lib/platform";
import { useI18n } from "../i18n";
import { FileName } from "./FileName";
import classes from "./BottomBar.module.css";

/** Куда сохранить — имя файла для второй строки «Скачать», путь для подсказки папки */
interface SaveTarget {
  outDir: string | null;
  home: string | null;
  fileName: string | null;
  /** Папку не сменить (идёт повтор после отказа) */
  locked?: boolean;
  onPick: () => void;
}

/** Полный путь — для подсказки папки и aria-label: «~/Downloads/Название [id].mp4». */
function useFullPath(target: SaveTarget): string {
  const { tildeHome, os } = usePlatform();
  if (!target.outDir) return "";
  const sep = os === "windows" ? "\\" : "/";
  const shown = displayPath(target.outDir, target.home, tildeHome);
  return `${shown.replace(/[\\/]+$/, "")}${sep}${target.fileName ?? ""}`;
}

export function DownloadBar({
  size,
  target,
  waiting = false,
  cancelledNote = false,
  onDownload,
}: {
  size: string | null;
  target: SaveTarget;
  /** Отсчёт или действие отказа скачивания: что идёт — в карточке отказа */
  waiting?: boolean;
  /** «Загрузка отменена» над кнопкой */
  cancelledNote?: boolean;
  onDownload: () => void;
}) {
  const { t } = useI18n();
  const full = useFullPath(target);
  return (
    <div className={classes.stack}>
      {cancelledNote && (
        <div className={classes.cancelled} role="status">
          <span>{t("progress.cancelled")}</span>
        </div>
      )}
      <div className={classes.split} data-disabled={waiting || undefined}>
        <Button
          className={`${classes.primary} ${classes.download}`}
          classNames={{ label: classes.downloadLabel }}
          disabled={waiting}
          onClick={onDownload}
          aria-label={`${t("dl.button")}${size ? `, ${size}` : ""}${full ? ` — ${full}` : ""}`}
        >
          <span className={classes.downloadTop}>
            <span>{t("dl.button")}</span>
            {size && <span className={classes.size}>{size}</span>}
          </span>
          {target.fileName && (
            <span className={classes.downloadName}>
              <FileName name={target.fileName} className={classes.file} withTitle={false} />
            </span>
          )}
        </Button>
        <Tooltip
          label={
            <span className={classes.tip}>
              <span>{t("save.change")}</span>
              {full && <span className={classes.tipPath}>{full}</span>}
            </span>
          }
          position="top-end"
          openDelay={400}
        >
          <UnstyledButton
            className={classes.pick}
            onClick={target.onPick}
            disabled={target.locked}
            aria-label={`${t("save.change")}: ${full}`}
          >
            <IconFolder size={18} stroke={1.8} />
          </UnstyledButton>
        </Tooltip>
      </div>
    </div>
  );
}

export function CancelBar({ cancelling, onCancel }: { cancelling: boolean; onCancel: () => void }) {
  const { t } = useI18n();
  return (
    <Button fullWidth variant="default" className={classes.secondary} onClick={onCancel} loading={cancelling}>
      {t("progress.cancel")}
    </Button>
  );
}

/** Низ «Готово»: очищает поле ссылки, как крестик в нём. */
export function DoneBar({ onNew }: { onNew: () => void }) {
  const { t } = useI18n();
  return (
    <Button fullWidth className={classes.primary} onClick={onNew}>
      {t("done.new")}
    </Button>
  );
}

export function useSizeLabel() {
  const { lang } = useI18n();
  const { unitBase } = usePlatform();
  return (bytes: number, approx: boolean) => formatSize(bytes, approx, lang, unitBase);
}
