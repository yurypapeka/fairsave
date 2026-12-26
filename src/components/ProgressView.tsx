// Прогресс: что качается и куда, одна полоса на всё задание и строка под ней — байты,
// скорость, остаток; у починки — её ход.
import { Progress } from "@mantine/core";
import { type Form, tracksOf } from "../state/form";
import { type Job, type StageKey, bytesProgress, etaSeconds } from "../state/job";
import { sizeOf } from "../state/request";
import type { EngineStatus } from "../lib/contract";
import { formatBytes, formatPercent, formatSize, formatTimecode, formatTrimRange, useFmt } from "../lib/format";
import { audioCodecLabel, resolutionLabel, videoCodecLabel } from "../lib/labels";
import { repairProgress } from "../lib/repairs";
import { siteName } from "../lib/url";
import { FileName } from "./FileName";
import classes from "./Views.module.css";

const DOWNLOAD_STAGES: StageKey[] = ["video", "audio", "single"];
/** Этапы с долей: загрузки и конвертация (её ход — время ffmpeg) */
const MEASURED_STAGES: StageKey[] = [...DOWNLOAD_STAGES, "convert"];

/**
 * Первая строка хода yt-dlp — первый килобайт с заниженной «скоростью» (684 КБ/с, через 0.15 с
 * уже 28 МБ/с): скорость и остаток показываем с первого мегабайта.
 */
const TRUSTED_BYTES = 1_000_000;

export function ProgressView({
  form,
  job,
  fileName,
  engine,
}: {
  form: Form;
  job: Job;
  fileName: string | null;
  /** Фаза обновления yt-dlp — для строки под полосой во время починки */
  engine: EngineStatus | null;
}) {
  const fmt = useFmt();
  const { t, lang, unitBase } = fmt;
  const bytes = (n: number) => formatBytes(n, lang, unitBase);
  const now = Date.now();

  const tracks = tracksOf(form);
  const parts: string[] = [];
  if (job.request.video && tracks.videoRow && tracks.video) {
    parts.push(
      `${resolutionLabel(tracks.videoRow)} ${videoCodecLabel(tracks.video.codec, tracks.video.ext, tracks.video.codec_id)}`,
    );
  }
  if (job.request.audio && tracks.audio) {
    // Конвертация перекодирует не AAC в AAC (convert.rs): в файле будет AAC
    parts.push(job.request.convert ? "AAC" : (audioCodecLabel(tracks.audio.codec) ?? tracks.audio.ext.toUpperCase()));
  }
  if (!parts.length) parts.push(t("best.available"));
  const bp = bytesProgress(job);
  const range = job.request.section ? formatTrimRange(job.request.section, form.media.duration).join("–") : null;
  // Размер файла: у конвертации — её итог, как на «Скачать» (байты загрузки — ниже, у полосы)
  const outSize = job.request.convert ? sizeOf(form) : null;
  const expected = outSize
    ? outSize.bytes
    : job.expected.video !== null || job.expected.audio !== null
      ? (job.expected.video ?? 0) + (job.expected.audio ?? 0)
      : null;
  const approx = outSize ? outSize.approx : job.expected.approx;
  const summary = [parts.join(" + "), range, expected ? formatSize(expected, approx, lang, unitBase) : null]
    .filter(Boolean)
    .join(" · ");

  // Пока движок чинит себя, байты прошлой попытки уже ничего не значат
  const downloadingNow = job.last.phase === "downloading" && !job.repairing;
  const eta = etaSeconds(job, now);
  const stats: string[] = [];
  if (downloadingNow) {
    stats.push(
      bp.total !== null
        ? t("progress.of", { done: bytes(bp.done), total: formatSize(bp.total, bp.approx, lang, unitBase) })
        : bytes(bp.done),
    );
    const trusted = bp.done >= TRUSTED_BYTES;
    if (job.speed && trusted) stats.push(t("progress.speed", { speed: bytes(job.speed) }));
    if (eta !== null && eta >= 1 && trusted) stats.push(t("progress.left", { time: formatTimecode(eta, false, 0) }));
  }
  // Конвертация: только остаток — байты уже скачаны
  if (job.last.phase === "converting" && !job.repairing && eta !== null && eta >= 1) {
    stats.push(t("progress.left", { time: formatTimecode(eta, false, 0) }));
  }
  // Починка — её ход той же строкой, что при чтении ссылки: «Ставлю ffmpeg · 4,10 / 10,5 МБ»
  const repair = job.repairing ? repairProgress(job.repairing, fmt, siteName(job.request.url), engine) : null;
  if (repair) stats.push(repair.text);
  const repairing = repair !== null;
  // Полоса со шкалой — всегда, когда доля известна, и у починки
  const repairShare = repair?.fraction ?? null;
  const determinate = repairing
    ? repairShare !== null
    : MEASURED_STAGES.includes(job.current) && job.stageFraction !== null;
  const value = repairing
    ? repairShare !== null
      ? Math.max(2, repairShare * 100)
      : 100
    : Math.max(2, job.overall * 100);

  return (
    <div className={classes.stack}>
      <div className={classes.summary}>
        <span className={classes.summaryHead}>{summary}</span>
        {fileName && (
          <span className={classes.summaryFile}>
            <FileName name={fileName} />
          </span>
        )}
      </div>

      <div className={classes.overall}>
        <Progress
          value={value}
          size={6}
          radius="xl"
          striped={!determinate && !job.cancelling}
          animated={!determinate && !job.cancelling}
          transitionDuration={250}
          classNames={{ root: classes.progressRoot }}
          aria-label={formatPercent(repairing ? (repairShare ?? 0) : job.overall)}
        />
        <div className={classes.stats}>
          <span>{stats.join(" · ")}</span>
          {/* Процент — только у полосы со шкалой: у «полосок» он ничего не значит */}
          {!repairing && determinate && <span className={classes.percent}>{formatPercent(job.overall)}</span>}
        </div>
      </div>
    </div>
  );
}
