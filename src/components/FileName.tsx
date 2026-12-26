import { useRef, useState } from "react";
import { fitTitle, splitFileName } from "../lib/format";
import { useResizeObserver } from "../lib/resize";
import classes from "./FileName.module.css";

/**
 * Имя файла в узкой строке: название без « [id]» и хвост — суффикс отрезка и расширение.
 * Многоточие одно, у названия; хвост не сжимается. Название подгоняется измерением (fitTitle),
 * а не CSS-обрезкой: та ставила «…» после пробела и оставляла дыру перед расширением.
 */
export function FileName({
  name,
  className,
  withTitle = true,
}: {
  name: string;
  className?: string;
  /** title с полным именем, когда название подогнано (у «Скачать» путь — в подсказке папки) */
  withTitle?: boolean;
}) {
  const { title, tail } = splitFileName(name);
  const rootRef = useRef<HTMLSpanElement>(null);
  const tailRef = useRef<HTMLSpanElement>(null);
  const measureRef = useRef<HTMLSpanElement>(null);
  const [shown, setShown] = useState(title);
  // Суффикс отрезка сам отделяет название — обрезаем с конца; одно расширение — посередине
  const mode = /^\s/.test(tail) ? "end" : "middle";

  // Мерка — только по строке: размер самой мерки меняется при каждом замере
  useResizeObserver(
    [rootRef],
    () => {
      const root = rootRef.current;
      const probe = measureRef.current;
      if (!root || !probe) return;
      const measure = (text: string) => {
        probe.textContent = text;
        return probe.getBoundingClientRect().width;
      };
      const room = root.getBoundingClientRect().width - (tailRef.current?.getBoundingClientRect().width ?? 0);
      // Пол-пикселя запаса: дробные ширины не должны дать обрезку CSS поверх нашей
      setShown(fitTitle(title, room - 0.5, measure, mode));
    },
    [title, tail, mode],
  );

  return (
    <span
      ref={rootRef}
      className={`${classes.fileRoot} ${className ?? ""}`}
      title={withTitle && shown !== title ? name : undefined}
    >
      <span className={classes.title}>{shown}</span>
      {tail && (
        <span ref={tailRef} className={classes.tail}>
          {tail}
        </span>
      )}
      <span ref={measureRef} className={classes.measure} aria-hidden />
    </span>
  );
}
