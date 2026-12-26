// Задание скачивания: этапы, байты, общая доля. Чистые функции — их кормит
// машина состояний событиями Progress из канала.
import type { DownloadRequest, Progress, Repair, Repairing, Track, VideoRow } from "../lib/contract";
import { assertNever } from "../lib/exhaustive";
import { type Form, tracksOf } from "./form";
import { sizeBytes, willRemux } from "./request";
import { trimShare } from "./trim";

export type StageKey =
  "resolving" | "video" | "audio" | "single" | "merging" | "remux" | "subtitles" | "sponsor" | "convert";

/**
 * Порядок как у yt-dlp (__init__.py get_postprocessors): перепаковка идёт ДО встраивания
 * субтитров. Конвертация в HEVC — наша, после всего, что сделал yt-dlp (engine/mod.rs).
 */
const STAGE_ORDER: readonly StageKey[] = [
  "resolving",
  "video",
  "audio",
  "single",
  "merging",
  "remux",
  "subtitles",
  "sponsor",
  "convert",
];

/**
 * Вес шага в общей полосе; загрузки делят остаток пропорционально байтам, а с
 * конвертацией — делят его с ней по ожидаемому времени (convertShare).
 */
const STEP_WEIGHT: Partial<Record<StageKey, number>> = {
  resolving: 0.03,
  merging: 0.04,
  remux: 0.02,
  subtitles: 0.01,
  sponsor: 0.02,
};

export interface Job {
  id: string;
  request: DownloadRequest;
  plan: StageKey[];
  current: StageKey;
  /** Когда начался текущий этап — остаток по доле и прошедшему времени */
  stageStartedAt: number;
  last: Progress;
  done: Record<Track, number>;
  total: Record<Track, number | null>;
  /** Ожидаемые байты по лестнице — для весов и «312 MB из 1.37 GB» */
  expected: { video: number | null; audio: number | null; approx: boolean };
  /** Доля внутри текущего этапа загрузки; null — неизвестна */
  stageFraction: number | null;
  speed: number | null;
  eta: number | null;
  /** 0..1, не убывает (кроме повтора после починки) */
  overall: number;
  repairing: Repairing | null;
  cancelling: boolean;
  downloadStarted: boolean;
  /** Имя без расширения, выбранное бэкендом («<stem> (2)», если имя занято); null — ещё не пришло */
  fileStem: string | null;
  /** Ожидаемое время конвертации, с; null — задание без неё или длительность неизвестна */
  convertSeconds: number | null;
  /** Доля конвертации в остатке полосы после шагов (по времени); 0 — задание без неё */
  convertShare: number;
}

/** hevc_videotoolbox на M3: ≈420 млн точек/с, 4K60 — 0.86× реального времени */
const ENCODER_PIXELS_PER_SEC = 420e6;
/** Скорость загрузки для доли конвертации в полосе: полное 4K BBB, 1.47 ГБ за ≈60 с (CLAUDE.md §5) */
const ASSUMED_BYTES_PER_SEC = 25e6;
/** Отрезок качается 1.7–3× быстрее реального времени (CLAUDE.md §5) */
const SECTION_SPEED = 2;

/** Сколько секунд займёт конвертация: длительность × точки кадра × частота / скорость кодировщика. */
export function convertSecondsOf(
  row: Pick<VideoRow, "width" | "height" | "fps">,
  duration: number | null,
): number | null {
  if (!duration || !(duration > 0) || !row.width || !row.height) return null;
  return (duration * row.width * row.height * (row.fps ?? 30)) / ENCODER_PIXELS_PER_SEC;
}

function planStages(request: DownloadRequest, remux: boolean): StageKey[] {
  const plan: StageKey[] = ["resolving"];
  // Обрезка — один процесс ffmpeg: он сам склеивает, пока режет (Merger нет)
  if (request.video && request.audio && !request.section) plan.push("video", "audio", "merging");
  else plan.push("single");
  if (remux) plan.push("remux");
  if (request.subtitles) plan.push("subtitles");
  if (request.sponsorblock) plan.push("sponsor");
  if (request.convert) plan.push("convert");
  return plan;
}

/** Начало попытки: первой и повтора после починки. */
function freshAttempt(now: number) {
  return {
    current: "resolving",
    stageStartedAt: now,
    last: { phase: "resolving" },
    done: { video: 0, audio: 0, single: 0 },
    total: { video: null, audio: null, single: null },
    stageFraction: null,
    speed: null,
    eta: null,
    overall: 0,
    downloadStarted: false,
  } satisfies Partial<Job>;
}

export function startJob(request: DownloadRequest, form: Form, now: number): Job {
  const { video, videoRow, audio } = tracksOf(form);
  const { section } = request;
  const share = trimShare(section, form.media.duration);
  // Байты — то, что качается: у конвертации это исходный формат (размер строки «HEVC» —
  // уже итог конвертации, его показывает сводка)
  const fetched = video?.source ? (videoRow?.variants.find((x) => x.format_id === video.source) ?? video) : video;
  const v = fetched && sizeBytes(fetched.size);
  const a = audio && sizeBytes(audio.size);
  const seconds = section ? section[1] - section[0] : form.media.duration;
  const convertSeconds = request.convert && videoRow ? convertSecondsOf(videoRow, seconds) : null;
  const bytes = ((v ?? 0) + (a ?? 0)) * share;
  const fetchSeconds = section ? seconds! / SECTION_SPEED : bytes > 0 ? bytes / ASSUMED_BYTES_PER_SEC : null;
  return {
    id: request.job_id,
    request,
    plan: planStages(request, willRemux(form, request.editor_ready)),
    ...freshAttempt(now),
    expected: {
      video: v === null ? null : v * share,
      audio: a === null ? null : a * share,
      approx: share < 1 || fetched?.size.kind === "estimated" || audio?.size.kind === "estimated",
    },
    repairing: null,
    fileStem: null,
    cancelling: false,
    convertSeconds,
    convertShare: !request.convert
      ? 0
      : convertSeconds !== null && fetchSeconds !== null
        ? convertSeconds / (convertSeconds + fetchSeconds)
        : 0.5,
  };
}

function trackStage(job: Job, track: Track): StageKey {
  switch (track) {
    case "video":
      return job.plan.includes("video") ? "video" : "single";
    case "audio":
      return job.plan.includes("audio") ? "audio" : "single";
    case "single":
      // Бэкенд назвал дорожку «single», а мы ждали две: считаем её видео
      return job.plan.includes("single") ? "single" : "video";
    default:
      return assertNever(track);
  }
}

/** Этап, к которому относится событие. Исчерпывающий switch: новая фаза — ошибка сборки. */
function stageOf(job: Job, p: Progress): StageKey {
  switch (p.phase) {
    case "resolving":
      return "resolving";
    case "downloading":
      return trackStage(job, p.track);
    case "merging":
      return "merging";
    case "embedding_subtitles":
      return "subtitles";
    case "sponsor_segments":
      // PP SponsorBlock запрашивает вставки ДО скачивания — это ещё чтение ссылки
      return job.downloadStarted ? "sponsor" : "resolving";
    case "remuxing":
      return "remux";
    case "converting":
      return "convert";
    default:
      return assertNever(p);
  }
}

const orderIndex = (s: StageKey) => STAGE_ORDER.indexOf(s);

function withStage(plan: StageKey[], stage: StageKey): StageKey[] {
  if (plan.includes(stage)) return plan;
  return [...plan, stage].sort((a, b) => orderIndex(a) - orderIndex(b));
}

function downloadWeights(job: Job, plan: StageKey[]): Partial<Record<StageKey, number>> {
  const steps = plan.reduce((sum, s) => sum + (STEP_WEIGHT[s] ?? 0), 0);
  let rest = Math.max(0, 1 - steps);
  const w: Partial<Record<StageKey, number>> = {};
  for (const s of plan) if (STEP_WEIGHT[s] !== undefined) w[s] = STEP_WEIGHT[s];
  if (plan.includes("convert")) {
    w.convert = rest * job.convertShare;
    rest -= w.convert;
  }
  if (plan.includes("single")) {
    w.single = rest;
  } else {
    // Размеры — только когда известны оба: против байтов одной дорожки другая весила бы ничего,
    // и полоса стояла бы всё её скачивание
    const v = job.expected.video ?? job.total.video;
    const a = job.expected.audio ?? job.total.audio;
    const share = v && a ? v / (v + a) : 0.9;
    w.video = rest * share;
    w.audio = rest * (1 - share);
  }
  return w;
}

function computeOverall(job: Job): number {
  const weights = downloadWeights(job, job.plan);
  const ci = job.plan.indexOf(job.current);
  let sum = 0;
  job.plan.forEach((s, i) => {
    if (i < ci) sum += weights[s] ?? 0;
  });
  sum += (weights[job.current] ?? 0) * (job.stageFraction ?? 0);
  return Math.min(1, Math.max(0, sum));
}

export function applyProgress(job: Job, p: Progress, now: number): Job {
  const stage = stageOf(job, p);
  // Протухшее событие (старый «downloading 100 %» после склейки) — назад не идём
  if (orderIndex(stage) < orderIndex(job.current)) return job;
  let next: Job = { ...job, last: p, plan: withStage(job.plan, stage) };
  if (stage !== job.current) {
    next = { ...next, current: stage, stageStartedAt: now, stageFraction: null, speed: null, eta: null };
  }
  if (p.phase === "converting") {
    // Скорость у конвертации — во сколько раз быстрее реального времени, не байты: в speed не кладём
    next = { ...next, stageFraction: p.fraction, eta: p.eta };
  }
  if (p.phase === "downloading") {
    const fraction = p.fraction ?? (p.total && p.total > 0 ? Math.min(1, p.done / p.total) : null);
    next = {
      ...next,
      downloadStarted: true,
      done: { ...next.done, [p.track]: p.done },
      total: { ...next.total, [p.track]: p.total },
      stageFraction: fraction,
      speed: p.speed,
      eta: p.eta,
    };
  }
  const overall = computeOverall(next);
  return { ...next, overall: Math.max(job.overall, overall) };
}

/** Починка из события repairing — без поля event. */
export function repairingOf(e: Repairing): Repairing {
  return e.action === "install_tool" ? { action: e.action, tool: e.tool } : { action: e.action };
}

export function applyRepairing(job: Job, e: Repairing): Job {
  return { ...job, repairing: repairingOf(e) };
}

/** Починили — бэкенд повторяет задание целиком; не помогло (not_possible) — не повторяет. */
export function applyRepaired(job: Job, repair: Repair, now: number): Job {
  const retried = repair.action !== "not_possible";
  return { ...job, repairing: null, ...(retried ? freshAttempt(now) : null) };
}

type StageStatus = "done" | "active" | "pending";

export function stageStatus(job: Job, stage: StageKey): StageStatus {
  const ci = job.plan.indexOf(job.current);
  const si = job.plan.indexOf(stage);
  if (si < ci) return "done";
  if (si === ci) return "active";
  return "pending";
}

/** Скачано / всего по всем дорожкам для строки «312 MB из 1.37 GB». */
export function bytesProgress(job: Job): { done: number; total: number | null; approx: boolean } {
  const { plan } = job;
  if (plan.includes("single")) {
    const expected = job.expected.video ?? job.expected.audio;
    // Отрезок: общий размер заранее неизвестен (total у ffmpeg нет) — только скачанное
    const total = job.request.section ? null : (job.total.single ?? expected);
    return { done: job.done.single, total, approx: job.expected.approx || job.total.single === null };
  }
  const videoDone = stageStatus(job, "video") === "done" ? (job.total.video ?? job.done.video) : job.done.video;
  const done = videoDone + job.done.audio;
  const v = job.total.video ?? job.expected.video;
  const a = job.total.audio ?? job.expected.audio;
  const total = v !== null && a !== null ? v + a : null;
  return { done, total, approx: job.expected.approx };
}

/**
 * Осталось секунд: по скорости и остатку байт, у отрезка — по доле и прошедшему времени.
 * Задание с конвертацией: при загрузке — ещё и вся ожидаемая конвертация (иначе «осталось
 * 0:30» перед двенадцатью минутами кодирования), при конвертации — её собственный остаток.
 */
export function etaSeconds(job: Job, now: number): number | null {
  if (job.last.phase === "converting") return byFraction(job, now);
  if (job.last.phase !== "downloading") return null;
  const { done, total } = bytesProgress(job);
  let left: number | null = null;
  if (job.speed && job.speed > 0 && total !== null && total > done) left = (total - done) / job.speed;
  else left = byFraction(job, now);
  if (left === null || !job.request.convert) return left;
  return job.convertSeconds === null ? null : left + job.convertSeconds;
}

function byFraction(job: Job, now: number): number | null {
  if (job.eta !== null) return job.eta;
  if (job.stageFraction && job.stageFraction > 0.02) {
    const elapsed = (now - job.stageStartedAt) / 1000;
    return (elapsed / job.stageFraction) * (1 - job.stageFraction);
  }
  return null;
}
