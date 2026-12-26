// Строка движка — что сейчас с yt-dlp и своими компонентами («ffmpeg 9.0.2 · Обновляю · 34%»;
// о ком — решает footerInfo); видна, только когда есть что сказать, и ничего не сдвигает:
// на macOS — в полосе заголовка, на Windows и Linux — внизу, в месте, которое держится всегда.
import { UnstyledButton } from "@mantine/core";
import { useEffect, useRef, useState } from "react";
import type { EngineStatus, ToolName } from "../lib/contract";
import { type FooterInfo, footerInfo, isNightly, ytdlpStatusText } from "../lib/engine";
import { useResizeObserver } from "../lib/resize";
import { useI18n } from "../i18n";
import classes from "./EngineLine.module.css";

/** Сколько висит «Обновлено» после обновления — потом строка уходит */
const UPDATED_SHOWN_MS = 10_000;

export function useEngineLine({
  engine,
  frozen,
  mute = null,
}: {
  engine: EngineStatus | null;
  frozen: boolean;
  /** Компонент, о котором уже говорит экран (две одинаковые строки подряд — шум) */
  mute?: ToolName | null;
}): FooterInfo | null {
  const { t } = useI18n();
  const update = engine?.update ?? null;
  const updatedTo = update?.phase === "updated" ? update.to : null;
  const [expired, setExpired] = useState<string | null>(null);
  useEffect(() => {
    if (!updatedTo || frozen) return;
    const id = setTimeout(() => setExpired(updatedTo), UPDATED_SHOWN_MS);
    return () => clearTimeout(id);
  }, [updatedTo, frozen]);

  if (!engine?.ytdlp_version || !update) return null;
  return footerInfo(
    engine,
    {
      nightly: isNightly(engine),
      updatedShown: !(update.phase === "updated" && expired === update.to),
      ytdlpStatus: ytdlpStatusText(update, t),
      mute,
    },
    t,
  );
}

/** Для чтеца экрана: что сказано и что сделает щелчок (отказ — проверить ещё раз, App.tsx). */
function useLabel(info: FooterInfo): string {
  const { t } = useI18n();
  const action = t(info.warning ? "settings.checkUpdates" : "settings.title");
  return `${info.subject}${info.status ? ` · ${info.status}` : ""} — ${action}`;
}

/** Windows и Linux: место внизу держится всегда — пустеет только текст. */
export function FooterSlot({ info, onClick }: { info: FooterInfo | null; onClick: () => void }) {
  return <div className={classes.slot}>{info && <FooterLine info={info} onClick={onClick} />}</div>;
}

function FooterLine({ info, onClick }: { info: FooterInfo; onClick: () => void }) {
  const label = useLabel(info);
  return (
    <UnstyledButton className={classes.footer} onClick={onClick} aria-label={label}>
      <span className={classes.subject}>{info.subject}</span>
      {info.status && (
        <span className={classes.status} data-warning={info.warning || undefined}>
          {info.status}
        </span>
      )}
    </UnstyledButton>
  );
}

/** Что показать в полосе заголовка: целиком, без версии или одно состояние. */
type Fit = "full" | "name" | "status";

/**
 * macOS: строка в полосе заголовка, прижата к кнопкам справа. Не влезает целиком — без номера
 * версии, не влезает и так — одно состояние целой фразой. Ширину меряют скрытые мерки тем же
 * шрифтом.
 */
export function TitleStatus({ info, onClick }: { info: FooterInfo; onClick: () => void }) {
  const label = useLabel(info);
  const boxRef = useRef<HTMLDivElement>(null);
  const fullRef = useRef<HTMLSpanElement>(null);
  const nameRef = useRef<HTMLSpanElement>(null);
  const [fit, setFit] = useState<Fit>("full");
  const join = (subject: string) => (info.status ? `${subject} · ${info.status}` : subject);
  const full = join(info.subject);
  const named = join(info.name);
  useResizeObserver(
    [boxRef],
    () => {
      const room = boxRef.current?.clientWidth ?? 0;
      const width = (el: HTMLElement | null) => el?.getBoundingClientRect().width ?? 0;
      setFit(
        width(fullRef.current) <= room ? "full" : width(nameRef.current) <= room || !info.status ? "name" : "status",
      );
    },
    [full, named, info.status],
  );
  return (
    <div className={classes.titleBox} ref={boxRef}>
      <UnstyledButton
        className={classes.title}
        onClick={onClick}
        aria-label={label}
        // Полоса тянет окно; сама строка — кнопка, её из перетаскивания исключаем явно
        data-tauri-drag-region="false"
      >
        {fit !== "status" && <span className={classes.subject}>{fit === "name" ? info.name : info.subject}</span>}
        {info.status && (
          <>
            {fit !== "status" && <span className={classes.sep}>{" · "}</span>}
            <span className={classes.status} data-warning={info.warning || undefined}>
              {info.status}
            </span>
          </>
        )}
      </UnstyledButton>
      <span ref={fullRef} className={`${classes.title} ${classes.measure}`} aria-hidden>
        {full}
      </span>
      <span ref={nameRef} className={`${classes.title} ${classes.measure}`} aria-hidden>
        {named}
      </span>
    </div>
  );
}
