// Триммер: дорожка с «часто пересматривают» и главами, два таймкода, один ползунок.
// Heatmap рисуется прямо в дорожке; под триммером оговорок нет, вставки вырезаются только из целого видео.
import { ActionIcon, RangeSlider, Tooltip } from "@mantine/core";
import { IconRotate } from "@tabler/icons-react";
import { type KeyboardEvent, type PointerEvent, useEffect, useMemo, useRef, useState } from "react";
import type { Chapter, HeatPoint, Span, SponsorSegment } from "../lib/contract";
import { formatTimecode, parseTimecode, trimDecimals } from "../lib/format";
import { useI18n } from "../i18n";
import { MIN_TRIM, fromSlider, snapToChapters } from "../state/trim";
import classes from "./Trimmer.module.css";

interface TrimmerProps {
  duration: number;
  trim: Span | null;
  heatmap: HeatPoint[];
  chapters: Chapter[];
  sponsors: SponsorSegment[];
  onChange: (range: Span | null) => void;
}

/** Глава с известным концом */
interface ChapterSpan {
  title: string | null;
  start: number;
  end: number;
}

const VIEW_W = 1000;
const VIEW_H = 28;
/** Ручка прилипает к границе главы ближе этого (px дорожки); Alt/Option — без прилипания */
const SNAP_PX = 7;

function heatPath(points: HeatPoint[], duration: number): string {
  if (!points.length || duration <= 0) return "";
  const x = (t: number) => (Math.min(duration, Math.max(0, t)) / duration) * VIEW_W;
  // Верхние 4 px оставляем воздуху: пик не упирается в рамку
  const y = (v: number) => VIEW_H - Math.max(0, Math.min(1, v)) * (VIEW_H - 4);
  const pts = points.map((p) => [x((p.start + p.end) / 2), y(p.value)] as const);
  let d = `M0,${VIEW_H} L0,${y(points[0].value)}`;
  for (const [px, py] of pts) d += ` L${px.toFixed(1)},${py.toFixed(2)}`;
  d += ` L${VIEW_W},${y(points[points.length - 1].value)} L${VIEW_W},${VIEW_H} Z`;
  return d;
}

export function Trimmer({ duration, trim, heatmap, chapters, sponsors, onChange }: TrimmerProps) {
  const { t } = useI18n();
  const hours = duration >= 3600;
  const value: Span = trim ?? [0, duration];
  const wrapRef = useRef<HTMLDivElement>(null);
  const path = useMemo(() => heatPath(heatmap, duration), [heatmap, duration]);
  // Доля времени → координата внутри значений (дорожка без половинок ручек по краям)
  const at = (s: number) =>
    `calc(var(--fs-handle-w) / 2 + (100% - var(--fs-handle-w)) * ${Math.min(duration, Math.max(0, s)) / duration})`;
  const span = (a: number, b: number) =>
    `calc((100% - var(--fs-handle-w)) * ${(Math.min(duration, b) - Math.max(0, a)) / duration})`;
  const clipId = useMemo(() => `heat-${Math.random().toString(36).slice(2)}`, []);
  // Кольцо фокуса на ручке — только с клавиатуры: WKWebView считает фокус после перетаскивания мышью «видимым»
  const [keyboard, setKeyboard] = useState(false);
  // Глава под курсором — её название подсказкой, сама она чуть подсвечена
  const [hover, setHover] = useState<ChapterSpan | null>(null);
  // Alt/Option во время перетаскивания — без прилипания (тонкая подгонка у границы)
  const alt = useRef(false);
  useEffect(() => {
    const track = (e: { altKey: boolean }) => {
      alt.current = e.altKey;
    };
    window.addEventListener("pointermove", track);
    window.addEventListener("keydown", track);
    window.addEventListener("keyup", track);
    return () => {
      window.removeEventListener("pointermove", track);
      window.removeEventListener("keydown", track);
      window.removeEventListener("keyup", track);
    };
  }, []);
  // Конец главы у сайта бывает не указан — это начало следующей или конец ролика
  const spans = useMemo<ChapterSpan[]>(
    () =>
      chapters.map((c, i) => ({
        title: c.title,
        start: c.start,
        end: c.end ?? chapters[i + 1]?.start ?? duration,
      })),
    [chapters, duration],
  );
  const bounds = useMemo(() => {
    const all = new Set<number>([0, duration]);
    for (const c of spans) {
      if (c.start > 0 && c.start < duration) all.add(c.start);
      if (c.end > 0 && c.end < duration) all.add(c.end);
    }
    return [...all];
  }, [spans, duration]);
  /** Секунды на пиксель значений дорожки (без половинок ручек по краям) */
  const secondsPerPx = () => {
    const el = wrapRef.current;
    const handle = el ? parseFloat(getComputedStyle(el).getPropertyValue("--fs-handle-w")) || 10 : 10;
    const w = (el?.clientWidth ?? 0) - handle;
    return w > 0 ? duration / w : 0;
  };
  const timeAt = (e: PointerEvent<HTMLDivElement>) => {
    const el = wrapRef.current;
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const handle = parseFloat(getComputedStyle(el).getPropertyValue("--fs-handle-w")) || 10;
    const x = (e.clientX - r.left - handle / 2) / (r.width - handle);
    return Math.min(1, Math.max(0, x)) * duration;
  };
  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    if (!spans.length) return;
    const t = timeAt(e);
    const c = t === null ? null : (spans.find((ch) => t >= ch.start && t < ch.end) ?? null);
    setHover((prev) => (prev === c ? prev : c));
  };

  // Стрелки: ±1 с, с Shift — ±10 с (у Mantine шаг клавиатуры = step = 0.1 с — слишком мелко)
  const onKeyDownCapture = (e: KeyboardEvent<HTMLDivElement>) => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)) return;
    const thumbs = wrapRef.current?.querySelectorAll('[role="slider"]');
    if (!thumbs) return;
    const index = Array.from(thumbs).indexOf(document.activeElement as Element);
    if (index < 0) return;
    setKeyboard(true);
    e.preventDefault();
    e.stopPropagation();
    const delta = (e.key === "ArrowLeft" || e.key === "ArrowDown" ? -1 : 1) * (e.shiftKey ? 10 : 1);
    const [a, b] = value;
    if (index === 0) onChange([Math.max(0, Math.min(a + delta, b - MIN_TRIM)), b]);
    else onChange([a, Math.min(duration, Math.max(b + delta, a + MIN_TRIM))]);
  };

  const trimmed = trim !== null;
  const length = value[1] - value[0];
  // Оба конца и длина — одной точности: десятые, только если их набрали в поле
  const decimals = trimDecimals(trim, duration);

  return (
    // Весь ролик — нейтральная дорожка; рамка и ручки акцентные, только когда отрезок выбран
    <div className={classes.root} data-trimmed={trimmed || undefined} data-keyboard={keyboard || undefined}>
      <Tooltip.Floating label={hover?.title ?? ""} disabled={!hover?.title} position="top" offset={18}>
        <div
          className={classes.trackWrap}
          ref={wrapRef}
          onKeyDownCapture={onKeyDownCapture}
          onPointerDownCapture={() => setKeyboard(false)}
          onPointerMove={onPointerMove}
          onPointerLeave={() => setHover(null)}
        >
          <div className={classes.track} aria-hidden>
            <svg className={classes.heat} viewBox={`0 0 ${VIEW_W} ${VIEW_H}`} preserveAspectRatio="none">
              <defs>
                <clipPath id={clipId}>
                  <rect
                    x={(value[0] / duration) * VIEW_W}
                    y={0}
                    width={((value[1] - value[0]) / duration) * VIEW_W}
                    height={VIEW_H}
                  />
                </clipPath>
              </defs>
              <rect
                className={classes.selectedBg}
                x={(value[0] / duration) * VIEW_W}
                y={0}
                width={((value[1] - value[0]) / duration) * VIEW_W}
                height={VIEW_H}
              />
              {path && <path className={classes.heatOut} d={path} />}
              {path && <path className={classes.heatIn} d={path} clipPath={`url(#${clipId})`} />}
            </svg>
            {hover && (
              <span
                className={classes.chapterHover}
                style={{ left: at(hover.start), width: span(hover.start, hover.end) }}
              />
            )}
            {chapters
              .filter((c) => c.start > 0.5 && c.start < duration - 0.5)
              .map((c) => (
                <span key={`${c.start}`} className={classes.chapter} style={{ left: at(c.start) }} />
              ))}
            {sponsors.map((s) => (
              <span
                key={`${s.start}-${s.category}`}
                className={classes.sponsor}
                style={{ left: at(s.start), width: span(s.start, s.end) }}
              />
            ))}
          </div>
          <RangeSlider
            className={classes.slider}
            classNames={{
              trackContainer: classes.trackContainer,
              track: classes.sliderTrack,
              bar: classes.bar,
              thumb: classes.thumb,
            }}
            min={0}
            max={duration}
            // Тянем целыми секундами (стрелки — ±1 с и ±10 с): с шагом 0.1 значения шли вразнобой («8:32.5 … 9:31»)
            step={1}
            // Точность — десятые: при шаге 1 Mantine округлял до целых ОБЕ ручки, и набранное в
            // поле начало «0:03.7» становилось 4, стоило тронуть конец
            precision={1}
            minRange={Math.min(MIN_TRIM, duration)}
            value={value}
            onChange={(r) => {
              const next = fromSlider(r, duration);
              onChange(alt.current ? next : snapToChapters(next, value, bounds, SNAP_PX * secondsPerPx()));
            }}
            label={null}
            thumbFromLabel={t("trim.start")}
            thumbToLabel={t("trim.end")}
            thumbValueText={(v) => formatTimecode(v, hours, decimals)}
            aria-label={t("trim.whole")}
          />
        </div>
      </Tooltip.Floating>

      <div className={classes.fields}>
        <TimeField
          value={value[0]}
          hours={hours}
          decimals={decimals}
          label={t("trim.start")}
          align="start"
          onCommit={(v) => (v < value[1] - MIN_TRIM + 1e-9 ? (onChange([Math.max(0, v), value[1]]), true) : false)}
        />
        <div className={classes.length}>
          {trimmed && (
            <>
              <span>{t("trim.selected", { length: formatTimecode(length, false, decimals) })}</span>
              <Tooltip label={t("trim.reset")}>
                <ActionIcon
                  size={20}
                  radius="xl"
                  className={classes.reset}
                  aria-label={t("trim.reset")}
                  onClick={() => onChange(null)}
                >
                  <IconRotate size={13} stroke={2} />
                </ActionIcon>
              </Tooltip>
            </>
          )}
        </div>
        <TimeField
          value={value[1]}
          hours={hours}
          decimals={decimals}
          label={t("trim.end")}
          align="end"
          onCommit={(v) =>
            v > value[0] + MIN_TRIM - 1e-9 ? (onChange([value[0], Math.min(duration, v)]), true) : false
          }
        />
      </div>
    </div>
  );
}

function TimeField({
  value,
  hours,
  decimals,
  label,
  align,
  onCommit,
}: {
  value: number;
  hours: boolean;
  decimals: 0 | 1;
  label: string;
  align: "start" | "end";
  /** true — принято; false — вернуть прежнее значение */
  onCommit: (v: number) => boolean;
}) {
  const formatted = formatTimecode(value, hours, decimals);
  const [text, setText] = useState(formatted);
  const [editing, setEditing] = useState(false);
  const skipCommit = useRef(false);
  useEffect(() => {
    if (!editing) setText(formatted);
  }, [formatted, editing]);

  const commit = () => {
    setEditing(false);
    if (skipCommit.current) {
      skipCommit.current = false;
      setText(formatted);
      return;
    }
    const v = parseTimecode(text);
    // Мусор или отрезок короче секунды — поле возвращает прежнее значение
    if (v === null || !onCommit(v)) setText(formatted);
  };

  // Поле по ширине своего текста: невидимая копия текста в ::after задаёт ширину сетки
  return (
    <span className={classes.fieldBox} data-align={align} data-value={text}>
      <input
        className={classes.field}
        data-align={align}
        aria-label={label}
        value={text}
        inputMode="decimal"
        spellCheck={false}
        onFocus={(e) => {
          setEditing(true);
          e.currentTarget.select();
        }}
        onChange={(e) => setText(e.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") {
            skipCommit.current = true;
            e.currentTarget.blur();
          }
        }}
      />
    </span>
  );
}
