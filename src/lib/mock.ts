// Браузерный мок бэкенда: тот же интерфейс Backend, движимый настоящими данными — свёртками
// живых проб (fixtures/*.json) и таймингами живых прогонов. Нужен для работы над окном без
// Tauri и для скриншотов: ?state=<экран>&scheme=light|dark&lang=en|ru&os=mac|windows.
import type {
  AppUpdate,
  ComponentPhase,
  ComponentStatus,
  DownloadEvent,
  DownloadRequest,
  DownloadResponse,
  EngineStatus,
  LicenseInfo,
  Problem,
  ProbeEvent,
  ProbeResponse,
  Progress,
  Repair,
  ToolName,
  UpdatePhase,
} from "./contract";
import type { Backend } from "./api";
import type { Os } from "./platform";
import { DEFAULT_SETTINGS, type Settings, type SettingsStorage } from "./settings";
import { PROBLEMS, PROBLEM_VARIANTS, REPAIR_UPDATED, siteNotFoundLine, toolInstallFailed } from "./fixtures/problems";
import bbbJson from "./fixtures/probe-bbb.json";
import bbbHevcJson from "./fixtures/probe-bbb-hevc.json";
import tedJson from "./fixtures/probe-ted.json";
import sbJson from "./fixtures/probe-sb.json";
import vimeoJson from "./fixtures/probe-vimeo.json";
import directJson from "./fixtures/probe-direct.json";
import shortsJson from "./fixtures/probe-shorts.json";
import licensesJson from "./fixtures/licenses.json";
import siteIconsJson from "./fixtures/site-icons.json";
import offlineFirstRunJson from "./fixtures/engine-offline-first-run.json";
import pkg from "../../package.json";
import { type State, type StateEvent, initialState, reduce } from "../state/machine";
import { buildRequest } from "../state/request";
import { convertSecondsOf } from "../state/job";
import { trimSuffix } from "./format";
import { predictExt } from "./container";
import { TOOL_NAMES, component, isInstalled } from "./engine";
import { assertNever } from "./exhaustive";

type ProbeOk = Extract<ProbeResponse, { status: "ok" }>;

export const FIXTURES = {
  bbb: bbbJson as unknown as ProbeOk,
  /**
   * Тот же BBB, живая проба с нашим ffmpeg 9.1 на Apple M3: YouTube перекодировал ролик
   * (AAC 5.1, другие битрейты), 4K и 1440p несут строку «HEVC» (formats.rs add_conversions).
   * Старая фикстура — как на Windows и без кодировщика, на ней держатся тесты выбора.
   */
  bbbHevc: bbbHevcJson as unknown as ProbeOk,
  ted: tedJson as unknown as ProbeOk,
  sb: sbJson as unknown as ProbeOk,
  vimeo: vimeoJson as unknown as ProbeOk,
  direct: directJson as unknown as ProbeOk,
  shorts: shortsJson as unknown as ProbeOk,
};

export const URLS = {
  bbb: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
  ted: "https://www.youtube.com/watch?v=iG9CE55wbtY",
  sb: "https://www.youtube.com/watch?v=eDzmoroQosA",
  vimeo: "https://player.vimeo.com/video/76979871",
  direct: "https://www.w3schools.com/html/mov_bbb.mp4",
  shorts: "https://www.youtube.com/shorts/K2xfwaOzMuY",
  privateVideo: "https://www.youtube.com/watch?v=yZIXLfi8CZQ",
  playlist: "https://www.youtube.com/playlist?list=PLwclSMR0kf70IL1wXYjBl2LVjmTaYq6CV",
};

// 2026.07.04 не качала ничего (403), 2026.08.19 работала — CLAUDE.md §5
const V_OLD = "2026.07.04";
const V_NEW = "2026.08.19";

function mockPaths(os: Os) {
  return os === "windows"
    ? { home: "C:\\Users\\yury", downloads: "C:\\Users\\yury\\Downloads", other: "D:\\Footage", sep: "\\" }
    : { home: "/Users/yury", downloads: "/Users/yury/Downloads", other: "/Volumes/SSD/Footage", sep: "/" };
}

/** Настоящие версии и размеры архивов: ffmpeg macOS — своя сборка, Windows — BtbN 2026-09-30. */
export const TOOLS = {
  mac: {
    ytdlpZip: 53_923_637,
    ffmpeg: {
      /** Что ставит первая установка */
      fresh: "9.0.2-fs1",
      /** Обновление: с какой версии на какую */
      previous: "9.0.2-fs1",
      version: "9.0.2-fs2",
      archive: 27_229_784,
      license: "LGPL-2.1-or-later",
      // Исходник, из которого собрана сборка: GPG FCF986EA…, sha256 8c385028… (BUILDINFO fs1)
      sourceUrl: "https://ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz",
    },
    deno: { version: "2.9.7", archive: 38_469_316 },
  },
  windows: {
    ytdlpZip: 18_087_041,
    ffmpeg: {
      fresh: "n9.0.2-17-g2a571b6068",
      previous: "n9.0.1-11-ge47273f4d9",
      version: "n9.0.2-17-g2a571b6068",
      archive: 76_972_461,
      license: "LGPL-3.0-or-later",
      // Как пишет издатель (ci/btbn.py source_for): исходники LGPL — коммит FFmpeg сборки
      sourceUrl: "https://github.com/FFmpeg/FFmpeg/commit/2a571b6068",
    },
    deno: { version: "2.9.7", archive: 42_630_221 },
  },
} as const;

const toolsOf = (os: Os) => (os === "windows" ? TOOLS.windows : TOOLS.mac);

const IDLE: ComponentPhase = { phase: "idle" };

function archiveSize(os: Os, name: ToolName): number {
  const T = toolsOf(os);
  return name === "ffmpeg" ? T.ffmpeg.archive : T.deno.archive;
}

/** Компонент стоит — как после первой установки. */
export function installedComponent(os: Os, name: ToolName, patch: Partial<ComponentStatus> = {}): ComponentStatus {
  const T = toolsOf(os);
  const [version, license, source_url] =
    name === "ffmpeg" ? [T.ffmpeg.fresh, T.ffmpeg.license, T.ffmpeg.sourceUrl] : [T.deno.version, "MIT", null];
  return { name, version, phase: IDLE, license, source_url, ...patch };
}

/** Компонента нет (первый запуск или нет связи); фаза — что с ним сейчас. */
export function absentComponent(name: ToolName, phase: ComponentPhase = IDLE): ComponentStatus {
  return { name, version: null, phase, license: null, source_url: null };
}

/** Фаза скачивания с долей от настоящего размера архива. */
export function downloadingPhase(os: Os, name: ToolName, fraction: number): ComponentPhase {
  const total = archiveSize(os, name);
  return { phase: "downloading", done: Math.round(total * fraction), total };
}

/** Нет сети до хостинга манифеста — настоящая строка живого прогона: текст фазы и why починки один. */
const OFFLINE_MESSAGE =
  "all sources failed: http://127.0.0.1:8775/tools-manifest.json: network: error sending request for url (http://127.0.0.1:8775/tools-manifest.json)";
export const OFFLINE: ComponentPhase = { phase: "failed", reason: "network", message: OFFLINE_MESSAGE };

/** Архив на хостинге подменён, подпись манифеста цела. */
export const SHA_MISMATCH: ComponentPhase = {
  phase: "failed",
  reason: "verification",
  message:
    "all sources failed: http://127.0.0.1:8765/ffmpeg-9.0.2-fs0-static-macos-aarch64.zip: sha256 mismatch: expected 964698abb125f9b913e0148a4995a86d00b00df940ecab0b18f9b03e88d394f7, got b0da60f877a4e68f774c5199344a8039e028c7bae7b1e8baef9f0958d332838a",
};

/** Готовый движок: yt-dlp, ffmpeg и Deno стоят. */
export function engineReady(os: Os, patch: Partial<EngineStatus> = {}): EngineStatus {
  return {
    rev: 0,
    ytdlp_version: V_NEW,
    channel: "stable",
    update: { phase: "up_to_date", version: V_NEW },
    components: [installedComponent(os, "ffmpeg"), installedComponent(os, "deno")],
    app_update: { phase: "idle" },
    ...patch,
  };
}

/** Нет ffmpeg или Deno: у недостающего — фаза (что с ним сейчас), остальное стоит. */
export function engineMissing(
  os: Os,
  missing: Partial<Record<ToolName, ComponentPhase>>,
  patch: Partial<EngineStatus> = {},
): EngineStatus {
  const comp = (n: ToolName) => {
    const phase = missing[n];
    return phase ? absentComponent(n, phase) : installedComponent(os, n);
  };
  return engineReady(os, { components: TOOL_NAMES.map(comp), ...patch });
}

/** Первый запуск: yt-dlp ещё нет, ffmpeg и Deno — в своих фазах. */
export function engineFirstRun(
  update: UpdatePhase,
  ffmpeg: ComponentPhase,
  deno: ComponentPhase,
  patch: Partial<EngineStatus> = {},
): EngineStatus {
  return {
    rev: 0,
    ytdlp_version: null,
    channel: "stable",
    update,
    components: [absentComponent("ffmpeg", ffmpeg), absentComponent("deno", deno)],
    app_update: { phase: "idle" },
    ...patch,
  };
}

/** Тексты лицензий — настоящие файлы (frontend/make_licenses_fixture.py): LICENSES/ из zip fs1, LICENSE.txt BtbN. */
interface LicenseFile {
  name: string;
  license: string;
  text: string;
  file: string;
}
const LICENSES = licensesJson as unknown as { mac: LicenseFile[]; windows: LicenseFile[]; deno: string; ytdlp: string };

/**
 * Строки листа «О программе» — как их составляет бэкенд (supply/licenses.rs): у главной строки
 * ffmpeg — установленная версия и ссылка на исходники из манифеста, у его библиотек их нет.
 */
export function mockLicenses(os: Os, engine: EngineStatus): LicenseInfo[] {
  const out: LicenseInfo[] = [];
  const ff = component(engine, "ffmpeg");
  if (isInstalled(ff)) {
    const [main, ...rest] = LICENSES[os === "windows" ? "windows" : "mac"];
    out.push({
      name: main.name,
      version: ff.version,
      license: ff.license ?? main.license,
      text: main.text,
      source_url: ff.source_url,
    });
    for (const r of rest) out.push({ name: r.name, version: null, license: r.license, text: r.text, source_url: null });
  }
  const deno = component(engine, "deno");
  if (isInstalled(deno)) {
    out.push({
      name: "Deno",
      version: deno.version,
      license: deno.license ?? "MIT",
      text: LICENSES.deno,
      source_url: "https://github.com/denoland/deno",
    });
  }
  // Совокупность сборки PyInstaller — GPLv3+
  out.push({
    name: "yt-dlp",
    version: engine.ytdlp_version,
    license: "GPL-3.0-or-later",
    text: LICENSES.ytdlp,
    source_url: "https://github.com/yt-dlp/yt-dlp",
  });
  return out;
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const clone = <T>(x: T): T => JSON.parse(JSON.stringify(x)) as T;
const failed = (problem: Problem): ProbeResponse => ({ status: "failed", problem: clone(problem) });

/** Страница Jira без входа: круг переадресаций `${r}` ↔ `$%7Br%7D`, проба обрывает его сама (вывод живого прогона depctl). */
const JIRA_LOOP_DETAIL =
  "[generic] Extracting URL: https://hello.atlassian.net/browse/ABC-1\n[generic] ABC-1: Downloading webpage\n[generic] ABC-1: Extracting information\n[redirect] Following redirect to https://hello.atlassian.net/browse/${r}\n[generic] Extracting URL: https://hello.atlassian.net/browse/${r}\n[generic] ${r}: Downloading webpage\n[redirect] Following redirect to https://hello.atlassian.net/browse/$%7Br%7D\n[generic] Extracting URL: https://hello.atlassian.net/browse/$%7Br%7D\n[generic] ${r}: Downloading webpage\n[generic] ${r}: Extracting information\n[redirect] Following redirect to https://hello.atlassian.net/browse/${r}\n[generic] Extracting URL: https://hello.atlassian.net/browse/${r}\nERROR: FairSave stopped yt-dlp: the page keeps redirecting to https://hello.atlassian.net/browse/${r}";

/** Id видео YouTube в ссылке короче 11 знаков — как youtube_short_id (extract/classify.rs). */
function youtubeShortId(url: string): boolean {
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return false;
  }
  const host = u.hostname.toLowerCase().replace(/^www\./, "");
  const seg = u.pathname.split("/").filter(Boolean);
  let id: string | null = null;
  if (host === "youtu.be") id = seg[0] ?? null;
  else if (["youtube.com", "m.youtube.com", "music.youtube.com", "youtube-nocookie.com"].includes(host)) {
    if (seg[0] === "watch") id = u.searchParams.get("v");
    else if (["shorts", "live", "embed", "v", "e"].includes(seg[0] ?? "")) id = seg[1] ?? null;
  }
  return !!id && id.length < 11 && /^[\w-]+$/.test(id);
}

function probeFor(url: string, os: Os): { response: ProbeResponse; ms: number } {
  // Время — живые замеры: 1.4 с на видео, 0.75 с на плоский плейлист, ~0.7 с на отказ.
  // Конвертация в HEVC — только на Mac (convert.rs support): там BBB со строками «HEVC»
  if (url.includes("aqz-KE-bpKQ")) return { response: clone(os === "mac" ? FIXTURES.bbbHevc : FIXTURES.bbb), ms: 1400 };
  if (url.includes("iG9CE55wbtY")) return { response: clone(FIXTURES.ted), ms: 1410 };
  if (url.includes("eDzmoroQosA")) return { response: clone(FIXTURES.sb), ms: 1690 };
  if (url.includes("player.vimeo.com")) return { response: clone(FIXTURES.vimeo), ms: 1610 };
  if (url.includes("vimeo.com")) return { response: failed(PROBLEMS.login_required), ms: 2590 };
  if (url.includes("K2xfwaOzMuY")) return { response: clone(FIXTURES.shorts), ms: 1400 };
  if (url.includes("mov_bbb.mp4")) return { response: clone(FIXTURES.direct), ms: 600 };
  if (url.includes("yZIXLfi8CZQ")) return { response: failed(PROBLEMS.private), ms: 740 };
  if (url.includes("6SJNVb0GnPI")) return { response: failed(PROBLEMS.not_found), ms: 730 };
  if (/[?&]list=/.test(url) && url.includes("/playlist")) return { response: failed(PROBLEMS.playlist), ms: 750 };
  if (url.endsWith("watch?v=")) return { response: failed(PROBLEM_VARIANTS.playlistEmpty), ms: 1160 };
  // Живые замеры 07.12: эфир без записи 1.72 с; обрезанный id — 0.91 с (watch?v=), 1.9 с
  // (youtu.be, через generic); канал — 1.27 с с --playlist-items 1 (без него было 15–20 с)
  if (url.includes("jfKfPfyJRdk")) return { response: failed(PROBLEMS.live_no_recording), ms: 1720 };
  if (youtubeShortId(url)) return { response: failed(PROBLEMS.truncated_url), ms: 910 };
  if (/youtube\.com\/(?:@[^/?#]+|channel\/|c\/|user\/)/.test(url))
    return { response: failed(PROBLEMS.channel), ms: 1270 };
  if (/youtube\.com|youtu\.be/.test(url)) return { response: clone(FIXTURES.bbb), ms: 1400 };
  // Опечатка в домене: в моке «не находится» только .invalid (RFC 6761), DNS ему не нужен
  const host = (() => {
    try {
      return new URL(url).hostname;
    } catch {
      return "";
    }
  })();
  if (host.endsWith(".invalid")) {
    const id = url.split("/").pop() || host;
    return { response: failed({ ...PROBLEMS.site_not_found, detail: siteNotFoundLine(host, id) }), ms: 470 };
  }
  if (url.includes("atlassian.net")) {
    return { response: failed({ ...PROBLEMS.unsupported_site, detail: JIRA_LOOP_DETAIL }), ms: 2160 };
  }
  return {
    response: failed({
      ...PROBLEMS.unsupported_site,
      detail: `ERROR: Unsupported URL: ${url}`,
    }),
    ms: 710,
  };
}

function sizeBytes(s: { kind: string; bytes?: number } | undefined): number {
  return s && s.kind !== "unknown" ? (s.bytes ?? 0) : 0;
}

interface MockJob {
  cancelled: boolean;
}

interface MockOptions {
  os: Os;
  /** «setup» — прогнать первый запуск (yt-dlp, ffmpeg, Deno) в интерактивном режиме */
  firstRun?: boolean;
  /** Что лежит в буфере обмена (`?clip=`, пустое — буфер пуст); без него — ссылка на BBB */
  clipboard?: string | null;
  /** Начальное состояние движка (тесты живого мока) */
  initial?: EngineStatus;
}

export function createMockBackend(opts: MockOptions): Backend {
  const paths = mockPaths(opts.os);
  const T = toolsOf(opts.os);
  let engine: EngineStatus =
    opts.initial ?? (opts.firstRun ? engineFirstRun({ phase: "idle" }, IDLE, IDLE) : engineReady(opts.os));
  const listeners = new Set<(s: EngineStatus) => void>();
  const setEngine = (next: EngineStatus) => {
    engine = { ...next, rev: engine.rev + 1 };
    for (const l of listeners) l(engine);
  };
  const setComponent = (name: ToolName, patch: Partial<ComponentStatus>) =>
    setEngine({ ...engine, components: engine.components.map((c) => (c.name === name ? { ...c, ...patch } : c)) });
  const probes = new Map<string, ProbeOk>();
  const jobs = new Map<string, MockJob>();

  /** Загрузка и сверка архива (sha256, распаковка, пробный запуск); speed — байт/с. */
  async function fetchComponent(name: ToolName, speed: number) {
    const total = archiveSize(opts.os, name);
    for (let done = 0; done < total; done += speed / 4) {
      setComponent(name, { phase: { phase: "downloading", done: Math.round(done), total } });
      await sleep(250);
    }
    setComponent(name, { phase: { phase: "verifying" } });
    // Пробный запуск свежего файла на macOS — 0.3–0.9 с (первый exec, result-delivery)
    await sleep(700);
  }

  /** Установка одного компонента: checking → downloading → verifying → стоит. */
  async function installComponent(name: ToolName, speed: number) {
    setComponent(name, { phase: { phase: "checking" } });
    await sleep(300);
    await fetchComponent(name, speed);
    setComponent(name, installedComponent(opts.os, name));
  }

  /** Первый запуск — в порядке живого прогона: всё сразу; окно открывается, когда встали все три. */
  async function firstRun() {
    await sleep(600);
    const tools = Promise.all([installComponent("ffmpeg", 2_000_000), installComponent("deno", 2_400_000)]);
    setEngine({ ...engine, update: { phase: "checking" } });
    await sleep(400);
    // Живой темп скачивания архива с GitHub: ~6 МБ/с на домашнем канале
    for (let done = 0; done < T.ytdlpZip; done += 1_500_000) {
      setEngine({ ...engine, update: { phase: "downloading", done, total: T.ytdlpZip } });
      await sleep(250);
    }
    setEngine({ ...engine, update: { phase: "verifying" } });
    await sleep(900);
    setEngine({ ...engine, ytdlp_version: V_NEW, update: { phase: "updated", from: null, to: V_NEW } });
    await tools;
  }
  if (opts.firstRun) void firstRun();

  /** Заданию нужен ffmpeg, а его нет — движок ставит его починкой и идёт дальше. */
  async function repairTool(needsFfmpeg: boolean, onEvent: (e: DownloadEvent) => void): Promise<Repair | null> {
    if (!needsFfmpeg || isInstalled(component(engine, "ffmpeg"))) return null;
    onEvent({ event: "repairing", action: "install_tool", tool: "ffmpeg" });
    await installComponent("ffmpeg", 4_000_000);
    const repair: Repair = { action: "installed_tool", tool: "ffmpeg", version: T.ffmpeg.fresh };
    onEvent({ event: "repaired", repair });
    return repair;
  }

  const settingsStorage: SettingsStorage = {
    async load() {
      try {
        const raw = localStorage.getItem("fairsave.settings");
        return raw ? (JSON.parse(raw) as Partial<Settings>) : {};
      } catch {
        return {};
      }
    },
    async save(s) {
      try {
        localStorage.setItem("fairsave.settings", JSON.stringify(s));
      } catch {
        // приватный режим браузера — живём без сохранения
      }
    },
  };

  async function download(req: DownloadRequest, onEvent: (e: DownloadEvent) => void): Promise<DownloadResponse> {
    const job: MockJob = { cancelled: false };
    jobs.set(req.job_id, job);
    const probe = (req.probe_id && probes.get(req.probe_id)) || FIXTURES.bbb;
    const variant = probe.ladder.video.flatMap((r) => r.variants).find((v) => v.format_id === req.video);
    const audio = probe.ladder.audio.find((a) => a.format_id === req.audio);
    const emit = (progress: Progress) => onEvent({ event: "progress", progress });
    const cancelled = (): DownloadResponse => ({ status: "cancelled", repairs: [] });
    // Отмена срабатывает сразу: проверяем флаг каждые ≤50 мс
    const wait = async (ms: number) => {
      for (let t = 0; t < ms; t += 50) {
        if (job.cancelled) return false;
        await sleep(Math.min(50, ms - t));
      }
      return !job.cancelled;
    };

    // Порядок — как у бэкенда (backend/e2e/logs/e2e4-d10-online.out): предполётная
    // проверка plan() ставит недостающий ffmpeg (repairing → repaired), затем planned
    // со свободным именем, и только потом yt-dlp читает ссылку (resolving)
    const merged0 = predictExt(variant ?? null, audio ?? null, false);
    const needsFfmpeg =
      !!(req.video && req.audio) ||
      !!req.section ||
      !!req.subtitles ||
      !!req.sponsorblock ||
      !!req.convert ||
      (req.editor_ready && !!req.video && merged0 === "webm");
    const repaired = await repairTool(needsFfmpeg, onEvent);
    onEvent({ event: "planned", file_stem: req.file_stem + (req.section ? trimSuffix(req.section) : "") });
    emit({ phase: "resolving" });
    // --load-info-json: Destination через 0.31 с вместо 1.2–9 с повторного извлечения
    if (!(await wait(310))) return cancelled();

    const vBytes = sizeBytes(variant?.size);
    const aBytes = sizeBytes(audio?.size);
    const duration = probe.media.duration ?? 1;
    if (req.section) {
      // Отрезок: одна ffmpeg, ~2.7× реального времени, прогресс по out_time_us
      const len = req.section[1] - req.section[0];
      const wall = (len / 2.7) * 1000;
      const total = ((vBytes + aBytes) * len) / duration;
      for (let t = 0; t <= wall; t += 500) {
        const fraction = Math.min(1, t / wall);
        emit({
          phase: "downloading",
          track: "single",
          done: Math.round(total * fraction),
          total: null,
          speed: total / (wall / 1000),
          eta: Math.round((wall - t) / 1000),
          fraction,
        });
        if (!(await wait(500))) return cancelled();
      }
    } else {
      // Скорость — как в живых событиях Downloader: 21–41 МБ/с, первый кусок медленный
      const tracks: Array<{ track: "video" | "audio" | "single"; bytes: number }> =
        req.video && req.audio
          ? [
              { track: "video", bytes: vBytes },
              { track: "audio", bytes: aBytes },
            ]
          : [{ track: "single", bytes: vBytes || aBytes || 5_289_812 }];
      for (const { track, bytes } of tracks) {
        let done = 1024;
        emit({ phase: "downloading", track, done, total: bytes, speed: 684_456, eta: null, fraction: done / bytes });
        const speed = track === "audio" ? 31_138_039 : 28_408_804;
        while (done < bytes) {
          if (!(await wait(250))) return cancelled();
          done = Math.min(bytes, done + speed / 4);
          emit({
            phase: "downloading",
            track,
            done: Math.round(done),
            total: bytes,
            speed,
            eta: Math.round((bytes - done) / speed),
            fraction: done / bytes,
          });
        }
      }
      if (req.video && req.audio) {
        emit({ phase: "merging" });
        if (!(await wait(200 + ((vBytes + aBytes) / 800e6) * 1000))) return cancelled();
      }
    }
    // Контейнер — тем же портом get_compatible_ext, что и предсказание в окне
    const merged = predictExt(variant ?? null, audio ?? null, false) ?? "mp4";
    let ext = merged;
    if (req.editor_ready && req.video && merged === "webm") {
      emit({ phase: "remuxing", from: "webm", to: "mkv" });
      // Перепаковка webm→mkv: 0.18 с, потоки бит-в-бит (CLAUDE.md §5)
      if (!(await wait(180))) return cancelled();
      ext = "mkv";
    }
    if (req.subtitles) {
      emit({ phase: "embedding_subtitles" });
      if (!(await wait(200))) return cancelled();
    }
    if (req.sponsorblock) {
      emit({ phase: "sponsor_segments", removing: req.sponsorblock === "remove" });
      if (!(await wait(req.sponsorblock === "remove" ? 260 : 100))) return cancelled();
    }
    const clip = req.section ? req.section[1] - req.section[0] : duration;
    let outVideo = vBytes;
    if (req.convert) {
      // Конвертация — по времени ffmpeg, скорость кодировщика M3 (convert.rs): 4K60 — 0.86×
      const row = probe.ladder.video.find((r) => r.variants.some((v) => v.format_id === req.video));
      const conv = row?.variants.find((v) => v.source === req.video);
      const wall = (row ? (convertSecondsOf(row, clip) ?? clip) : clip) * 1000;
      const speed = clip / (wall / 1000);
      for (let t = 0; t <= wall; t += 500) {
        const fraction = Math.min(1, t / wall);
        emit({
          phase: "converting",
          fraction,
          eta: t > 0 ? Math.round((wall - t) / 1000) : null,
          speed: t > 0 ? speed : null,
        });
        if (!(await wait(Math.min(500, wall - t) || 1))) return cancelled();
      }
      outVideo = sizeBytes(conv?.size) || vBytes;
      ext = "mp4";
    }
    const stem = req.file_stem + (req.section ? trimSuffix(req.section) : "");
    // У конвертации видео — её итог (размер строки «HEVC»), у отрезка — его доля
    const bytes = Math.round(((outVideo + aBytes) * clip) / duration);
    return {
      status: "finished",
      path: `${req.out_dir}${paths.sep}${stem}.${ext}`,
      bytes,
      repairs: repaired ? [repaired] : [],
      notes: [],
    };
  }

  return {
    engineStatus: async () => engine,
    async onEngineStatus(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    async engineUpdate() {
      // Новее 2026.08.19 в фикстурах нет — проверка честно отвечает «актуальная»
      setEngine({ ...engine, update: { phase: "checking" } });
      await sleep(900);
      setEngine({ ...engine, update: { phase: "up_to_date", version: engine.ytdlp_version ?? V_NEW } });
      return engine;
    },
    async toolsSync() {
      const missing = TOOL_NAMES.filter((n) => !isInstalled(component(engine, n)));
      if (!missing.length) {
        // Всё стоит: проверка манифеста — редирект latest/download (0.3 с, result-delivery)
        for (const n of TOOL_NAMES) setComponent(n, { phase: { phase: "checking" } });
        await sleep(400);
        for (const n of TOOL_NAMES) setComponent(n, { phase: { phase: "idle" } });
        return engine;
      }
      await Promise.all(missing.map((n) => installComponent(n, n === "ffmpeg" ? 4_000_000 : 8_000_000)));
      return engine;
    },
    async appUpdateCheck() {
      await sleep(500);
      return engine;
    },
    appUpdateInstall() {},
    appUpdateRestart() {},
    async licenses() {
      await sleep(120);
      return mockLicenses(opts.os, engine);
    },
    async siteIcon(domain) {
      // Живые ответы siteicon.rs; остальные сайты — без значка
      await sleep(80);
      const icons: Record<string, string> = siteIconsJson.icons;
      return icons[domain.replace(/^www\./, "")] ?? null;
    },
    openUrl(url) {
      window.open(url, "_blank", "noopener");
    },
    appVersion: async () => pkg.version,
    systemVersion: async () => (opts.os === "windows" ? "Windows 10.0.26100 x86_64" : "macOS 27.2.0 aarch64"),
    async probe(url, probeId, sponsorblock, onEvent: (e: ProbeEvent) => void) {
      const { response, ms } = probeFor(url, opts.os);
      // Как бэкенд: SponsorBlock не спрашивали — вставок нет (contract: MediaInfo.sponsor_segments)
      if (!sponsorblock && response.status === "ok") response.media.sponsor_segments = [];
      if (url.includes("#repair")) {
        // Живой случай: 2026.07.04 → 403 → автообновление → 2026.08.19 → успех, 23 с.
        // Ход обновления — фазами engine://status, как у бэкенда
        await sleep(900);
        onEvent({ event: "repairing", action: "update_extractor" });
        setEngine({ ...engine, update: { phase: "checking" } });
        await sleep(400);
        for (let done = 0; done < T.ytdlpZip; done += 1_500_000) {
          setEngine({ ...engine, update: { phase: "downloading", done, total: T.ytdlpZip } });
          await sleep(250);
        }
        setEngine({ ...engine, update: { phase: "verifying" } });
        await sleep(600);
        setEngine({ ...engine, update: { phase: "updated", from: V_OLD, to: V_NEW } });
        onEvent({ event: "repaired", repair: REPAIR_UPDATED });
      }
      await sleep(ms);
      if (response.status === "ok") {
        if (url.includes("#repair")) response.repairs = [REPAIR_UPDATED];
        probes.set(probeId, response);
      }
      return response;
    },
    download,
    cancel(id) {
      const job = jobs.get(id);
      if (job) job.cancelled = true;
    },
    openFile() {},
    revealFile() {},
    async pickFolder() {
      await sleep(200);
      return paths.other;
    },
    async readClipboard() {
      if (opts.clipboard === undefined || opts.clipboard === null) return URLS.bbb;
      return opts.clipboard || null;
    },
    downloadDir: async () => paths.downloads,
    homeDir: async () => paths.home,
    setDockProgress() {},
    onMenu: async () => () => {},
    settings: settingsStorage,
  };
}

// ---------------------------------------------------------------------------
// Статичные состояния для скриншотов. Строятся прогоном НАСТОЯЩЕГО редьюсера по
// событиям — сид не может разойтись с машиной состояний.

interface Seed {
  state: State;
  settings: Partial<Settings>;
  /** Открытый лист настроек (InitialSheet в App.tsx): у «Проверить обновления» или на «О программе» */
  sheet?: { section: "updates" | "about" | null; license: string | null };
}

interface Runner {
  s: State;
  go: (e: StateEvent) => void;
}

function runner(): Runner {
  const r: Runner = {
    s: initialState,
    go: (e) => {
      r.s = reduce(r.s, e);
    },
  };
  return r;
}

function progressEvents(r: Runner, jobId: string, list: Array<[number, Progress]>) {
  for (const [at, progress] of list)
    r.go({ type: "download_event", jobId, event: { event: "progress", progress }, now: at });
}

export function seedState(name: string, os: Os, now = Date.now()): Seed | null {
  const paths = mockPaths(os);
  const r = runner();
  const settings: Settings = { ...DEFAULT_SETTINGS, outDir: paths.downloads };
  const engine = engineReady(os);
  const T = toolsOf(os);
  r.go({ type: "engine", status: engine });

  const open = (fx: ProbeOk, url: string, at = now - 20_000, repairs: Repair[] = []) => {
    r.go({ type: "submit", text: url, probeId: "probe-1", now: at - 1400 });
    const response = clone(fx);
    response.repairs = repairs;
    r.go({ type: "probe_done", probeId: "probe-1", response, preset: settings.preset, now: at, uiLang: "en" });
  };
  const startDownload = (at: number, jobId = "job-1") => {
    const s = r.s.screen;
    if (s.name !== "ready") throw new Error(`seed: ${s.name}`);
    const request = buildRequest(s.form, {
      jobId,
      outDir: settings.outDir ?? paths.downloads,
      editorReady: settings.editorReady,
      sponsorMode: settings.sponsorMode,
    });
    r.go({ type: "download", request, now: at });
    return request;
  };
  // Ссылка в поле — та, на которой этот отказ и был пойман вживую
  const urlFor = (problem: Problem): string => {
    switch (problem.failure.kind) {
      case "private":
        return URLS.privateVideo;
      case "not_found":
        return "https://www.youtube.com/watch?v=6SJNVb0GnPI";
      case "playlist":
        return problem.failure.count === 0 ? "https://www.youtube.com/watch?v=" : URLS.playlist;
      case "channel":
        return "https://www.youtube.com/@BlenderOfficial";
      case "live_no_recording":
        return "https://www.youtube.com/watch?v=jfKfPfyJRdk";
      case "truncated_url":
        return "https://www.youtube.com/watch?v=aqz-KE-bpK";
      case "login_required":
        return "https://vimeo.com/76979871";
      case "unsupported_site":
        return "https://example.com/";
      case "invalid_url":
        return "helloworld1";
      default:
        return URLS.bbb;
    }
  };
  const fail = (problem: Problem, at = now - 2000) => {
    r.go({ type: "submit", text: urlFor(problem), probeId: "probe-x", now: at - 800 });
    r.go({ type: "probe_done", probeId: "probe-x", response: failed(problem), preset: "max_quality", now: at });
  };
  const failDownload = (problem: Problem, prepare?: () => void) => {
    open(FIXTURES.bbb, URLS.bbb);
    prepare?.();
    const req = startDownload(now - 9000);
    progressEvents(r, req.job_id, [
      [
        now - 8690,
        {
          phase: "downloading",
          track: "video",
          done: 1024,
          total: 1_362_269_481,
          speed: 684_456,
          eta: null,
          fraction: 0,
        },
      ],
    ]);
    r.go({
      type: "download_done",
      jobId: req.job_id,
      response: { status: "failed", problem: clone(problem) },
      now: now - 1500,
    });
  };

  // BBB 4K60: 315 (VP9, 1 362 269 481 Б) + 140 (AAC, 10 271 496 Б), скорость — живая (28.4 МБ/с)
  const V = 1_362_269_481;
  const A = 10_271_496;

  const kind = name.startsWith("problem-") ? name.slice("problem-".length) : null;
  if (kind && kind in PROBLEMS) {
    fail(PROBLEMS[kind as keyof typeof PROBLEMS]);
    return { state: r.s, settings };
  }

  if (!isNamedSeed(name)) return null;
  switch (name) {
    case "idle":
      return { state: r.s, settings };
    // ---------- первый запуск: одна полоса на три инструмента ----------
    // Порядок живого прогона: yt-dlp и манифест проверяются вместе, ffmpeg и Deno качаются параллельно
    case "setup-checking":
      r.go({
        type: "engine",
        status: engineFirstRun({ phase: "checking" }, { phase: "checking" }, { phase: "checking" }),
      });
      return { state: r.s, settings };
    case "setup-downloading": {
      // yt-dlp — 43 % от 53,9 МБ, ffmpeg и Deno — рядом, каждый со своей долей: полоса — сумма
      const total = T.ytdlpZip;
      r.go({
        type: "engine",
        status: engineFirstRun(
          { phase: "downloading", done: Math.round(total * 0.434), total },
          downloadingPhase(os, "ffmpeg", 0.39),
          downloadingPhase(os, "deno", 0.27),
        ),
      });
      return { state: r.s, settings };
    }
    case "setup-verifying": {
      // Скачано всё: ffmpeg уже встал, Deno и yt-dlp сверяются. Размеры окно запомнило,
      // пока шли загрузки, — полоса полная, а не пустая
      const total = T.ytdlpZip;
      r.go({
        type: "engine",
        status: engineFirstRun(
          { phase: "downloading", done: total - 1, total },
          downloadingPhase(os, "ffmpeg", 0.99),
          downloadingPhase(os, "deno", 0.99),
        ),
      });
      r.go({
        type: "engine",
        status: engineFirstRun(
          { phase: "verifying" },
          IDLE,
          { phase: "verifying" },
          {
            components: [installedComponent(os, "ffmpeg"), absentComponent("deno", { phase: "verifying" })],
          },
        ),
      });
      return { state: r.s, settings };
    }
    case "setup-failed":
      // Первый запуск без связи: yt-dlp и манифест компонентов
      r.go({
        type: "engine",
        status: engineFirstRun(
          {
            phase: "failed",
            reason: "network",
            message: "error sending request for url (https://github.com/yt-dlp/yt-dlp/releases/latest)",
          },
          OFFLINE,
          OFFLINE,
        ),
      });
      return { state: r.s, settings };
    case "setup-tools-offline":
      // Первый запуск, хостинг компонентов недоступен: yt-dlp встал с GitHub, ffmpeg и
      // Deno — нет. EngineStatus — как его отдал бэкенд в живом прогоне (e2e4-offline.json).
      // Окно не открывается: «Не удалось установить ffmpeg · Сервер загрузки не отвечает»
      r.go({ type: "engine", status: clone(offlineFirstRunJson) as unknown as EngineStatus });
      return { state: r.s, settings };
    case "setup-tool-failed":
      // Подпись манифеста верна, а архив на хостинге подменён: sha256 не сошёлся
      r.go({ type: "engine", status: engineMissing(os, { ffmpeg: SHA_MISMATCH }) });
      return { state: r.s, settings };
    case "setup-tool-skipped": {
      // Проверка манифеста кончилась ничем, а своей копии нет: эта версия уже не встала
      // здесь раньше или сборки под систему нет. Бэкенд называет это отказом
      // (failed other) — «Не удалось установить ffmpeg» и «Повторить»
      const at = (phase: ComponentPhase) => engineMissing(os, { ffmpeg: phase });
      r.go({ type: "engine", status: at({ phase: "checking" }) });
      r.go({
        type: "engine",
        status: at({ phase: "failed", reason: "other", message: "9.0.2-fs1 failed here before" }),
      });
      return { state: r.s, settings };
    }
    case "probing":
      r.go({ type: "submit", text: URLS.bbb, probeId: "probe-1", now: now - 600 });
      return { state: r.s, settings };
    case "probing-slow":
      r.go({ type: "submit", text: URLS.bbb, probeId: "probe-1", now: now - 9000 });
      return { state: r.s, settings };
    case "probing-repair":
      r.go({ type: "submit", text: URLS.bbb, probeId: "probe-1", now: now - 4000 });
      r.go({
        type: "probe_event",
        probeId: "probe-1",
        event: { event: "repairing", action: "update_extractor" },
        now: now - 3100,
      });
      // Пока движок чинится, бэкенд шлёт фазу обновления в engine://status
      r.go({
        type: "engine",
        status: engineReady(os, {
          update: { phase: "downloading", done: Math.round(T.ytdlpZip * 0.42), total: T.ytdlpZip },
        }),
      });
      return { state: r.s, settings };
    case "probing-repaired":
      // Живой случай CLAUDE.md: 2026.07.04 → 403 → автообновление → 2026.08.19, всё за
      // 23 с. Ссылку вставили 21 с назад, обновление кончилось только что — повтор
      // читает ссылку заново («Пробую ещё раз», а не «всё ещё читаю»)
      r.go({ type: "submit", text: URLS.bbb, probeId: "probe-1", now: now - 21_000 });
      r.go({
        type: "probe_event",
        probeId: "probe-1",
        event: { event: "repairing", action: "update_extractor" },
        now: now - 19_600,
      });
      r.go({
        type: "probe_event",
        probeId: "probe-1",
        event: { event: "repaired", repair: REPAIR_UPDATED },
        now: now - 900,
      });
      return { state: r.s, settings };
    case "probing-potoken":
      r.go({ type: "submit", text: URLS.bbb, probeId: "probe-1", now: now - 4000 });
      r.go({
        type: "probe_event",
        probeId: "probe-1",
        event: { event: "repairing", action: "install_po_token" },
        now: now - 3100,
      });
      return { state: r.s, settings };

    case "ready":
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings };
    case "ready-1080p":
      // Качество с тремя кодеками: H.264, VP9, AV1
      open(FIXTURES.bbb, URLS.bbb);
      r.go({ type: "select_quality", index: 2 });
      return { state: r.s, settings };
    case "ready-hevc":
      // 4K на Mac: VP9, AV1 и конвертация в HEVC — выбрана она (живая проба 09.12)
      open(FIXTURES.bbbHevc, URLS.bbb);
      r.go({ type: "select_variant", formatId: "hevc:315" });
      return { state: r.s, settings };
    case "ready-trimmed":
      open(FIXTURES.bbb, URLS.bbb);
      // «Часто пересматривают» у BBB — горб в конце: берём его
      r.go({ type: "set_trim", range: [512.5, 571] });
      return { state: r.s, settings };
    case "ready-trimmed-long":
      open(FIXTURES.bbb, URLS.bbb);
      r.go({ type: "set_trim", range: [120, 420] });
      return { state: r.s, settings };
    case "ready-audio-only":
      open(FIXTURES.bbb, URLS.bbb);
      r.go({ type: "toggle_audio", on: true });
      r.go({ type: "toggle_video", on: false });
      return { state: r.s, settings };
    case "ready-subs-sponsor":
      open(FIXTURES.sb, URLS.sb);
      r.go({ type: "toggle_subs", on: true });
      r.go({ type: "toggle_sponsor", on: true });
      return { state: r.s, settings };
    case "ready-subs-trimmed":
      open(FIXTURES.sb, URLS.sb);
      r.go({ type: "toggle_subs", on: true });
      r.go({ type: "toggle_sponsor", on: true });
      r.go({ type: "set_trim", range: [300, 400] });
      return { state: r.s, settings };
    case "ready-ted":
      open(FIXTURES.ted, URLS.ted);
      r.go({ type: "toggle_subs", on: true });
      return { state: r.s, settings };
    case "ready-ted-upscaled":
      open(FIXTURES.ted, URLS.ted);
      r.go({ type: "select_quality", index: 0 });
      return { state: r.s, settings };
    case "ready-dubbed":
      open(FIXTURES.sb, URLS.sb);
      r.go({ type: "toggle_more_audio" });
      return { state: r.s, settings };
    case "ready-vimeo":
      open(FIXTURES.vimeo, URLS.vimeo);
      return { state: r.s, settings };
    case "ready-shorts":
      open(FIXTURES.shorts, URLS.shorts);
      return { state: r.s, settings };
    case "ready-direct":
      open(FIXTURES.direct, URLS.direct);
      return { state: r.s, settings };
    case "ready-repaired":
      open(FIXTURES.bbb, URLS.bbb, now - 2000, [REPAIR_UPDATED]);
      return { state: r.s, settings };
    case "ready-updating":
      r.go({
        type: "engine",
        status: engineReady(os, {
          update: { phase: "downloading", done: Math.round(T.ytdlpZip * 0.339), total: T.ytdlpZip },
        }),
      });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings };
    case "ready-update-offline":
      // Проверка обновлений при старте не дошла до GitHub —
      // самая длинная строка движка: «yt-dlp 2026.08.19 · Не удалось проверить обновления»
      r.go({
        type: "engine",
        status: engineReady(os, {
          update: {
            phase: "failed",
            reason: "network",
            message: "error sending request for url (https://github.com/yt-dlp/yt-dlp/releases/latest)",
          },
        }),
      });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings };
    case "cancelled": {
      open(FIXTURES.bbb, URLS.bbb);
      const req = startDownload(now - 6000);
      r.go({ type: "cancel" });
      r.go({
        type: "download_done",
        jobId: req.job_id,
        response: { status: "cancelled", repairs: [] },
        now: now - 500,
      });
      return { state: r.s, settings };
    }
    case "settings":
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings, sheet: { section: null, license: null } };

    case "downloading":
    case "downloading-cancelling": {
      open(FIXTURES.bbb, URLS.bbb);
      const req = startDownload(now - 17_600);
      progressEvents(r, req.job_id, [
        [
          now - 17_290,
          { phase: "downloading", track: "video", done: 1024, total: V, speed: 684_456, eta: null, fraction: 0 },
        ],
        [
          now - 400,
          {
            phase: "downloading",
            track: "video",
            done: Math.round(V * 0.35),
            total: V,
            speed: 28_408_804,
            eta: 31,
            fraction: 0.35,
          },
        ],
      ]);
      if (name === "downloading-cancelling") r.go({ type: "cancel" });
      return { state: r.s, settings };
    }
    case "downloading-audio": {
      open(FIXTURES.bbb, URLS.bbb);
      const req = startDownload(now - 49_000);
      progressEvents(r, req.job_id, [
        [
          now - 48_690,
          { phase: "downloading", track: "video", done: 1024, total: V, speed: 684_456, eta: null, fraction: 0 },
        ],
        [
          now - 700,
          {
            phase: "downloading",
            track: "audio",
            done: 2_096_128,
            total: A,
            speed: 40_769_585,
            eta: 0,
            fraction: 2_096_128 / A,
          },
        ],
      ]);
      return { state: r.s, settings };
    }
    case "downloading-merging": {
      open(FIXTURES.bbb, URLS.bbb);
      const req = startDownload(now - 50_600);
      progressEvents(r, req.job_id, [
        [
          now - 50_290,
          { phase: "downloading", track: "video", done: 1024, total: V, speed: 684_456, eta: null, fraction: 0 },
        ],
        [
          now - 2_300,
          { phase: "downloading", track: "audio", done: 1024, total: A, speed: 684_456, eta: null, fraction: 0 },
        ],
        [now - 1_900, { phase: "merging" }],
      ]);
      return { state: r.s, settings };
    }
    case "downloading-remux": {
      open(FIXTURES.sb, URLS.sb);
      r.go({ type: "select_audio", formatId: "251-9" });
      const req = startDownload(now - 12_000);
      progressEvents(r, req.job_id, [
        [
          now - 11_690,
          {
            phase: "downloading",
            track: "video",
            done: 1024,
            total: 229_647_997,
            speed: 684_456,
            eta: null,
            fraction: 0,
          },
        ],
        [
          now - 3_600,
          {
            phase: "downloading",
            track: "audio",
            done: 1024,
            total: 7_374_493,
            speed: 684_456,
            eta: null,
            fraction: 0,
          },
        ],
        [now - 3_300, { phase: "merging" }],
        [now - 100, { phase: "remuxing", from: "webm", to: "mkv" }],
      ]);
      return { state: r.s, settings };
    }
    case "downloading-subs": {
      open(FIXTURES.sb, URLS.sb);
      r.go({ type: "toggle_subs", on: true });
      r.go({ type: "toggle_sponsor", on: true });
      const req = startDownload(now - 12_500);
      progressEvents(r, req.job_id, [
        // PP SponsorBlock запрашивает вставки до скачивания (0.11 с)
        [now - 12_400, { phase: "sponsor_segments", removing: false }],
        [
          now - 12_190,
          {
            phase: "downloading",
            track: "video",
            done: 1024,
            total: 229_647_997,
            speed: 684_456,
            eta: null,
            fraction: 0,
          },
        ],
        [
          now - 3_900,
          {
            phase: "downloading",
            track: "audio",
            done: 1024,
            total: 7_374_493,
            speed: 684_456,
            eta: null,
            fraction: 0,
          },
        ],
        [now - 3_600, { phase: "merging" }],
        [now - 400, { phase: "remuxing", from: "webm", to: "mkv" }],
        [now - 220, { phase: "embedding_subtitles" }],
      ]);
      return { state: r.s, settings };
    }
    case "downloading-convert": {
      // 4K60 VP9 → HEVC: загрузка ≈52 с на 28.4 МБ/с, конвертация 635 с ролика — ≈752 с на M3
      // (0.86× реального времени); сейчас перекодировано 40 %
      open(FIXTURES.bbbHevc, URLS.bbb);
      r.go({ type: "select_variant", formatId: "hevc:315" });
      const V2 = 1_468_852_876;
      const A2 = 30_767_611;
      const req = startDownload(now - 360_000);
      progressEvents(r, req.job_id, [
        [
          now - 359_690,
          { phase: "downloading", track: "video", done: 1024, total: V2, speed: 684_456, eta: null, fraction: 0 },
        ],
        [
          now - 307_900,
          { phase: "downloading", track: "audio", done: 1024, total: A2, speed: 684_456, eta: null, fraction: 0 },
        ],
        [now - 306_800, { phase: "merging" }],
        [now - 304_900, { phase: "converting", fraction: 0, eta: null, speed: null }],
        [now - 400, { phase: "converting", fraction: 0.405, eta: 447, speed: 0.86 }],
      ]);
      return { state: r.s, settings };
    }
    case "downloading-repair":
    case "downloading-repaired": {
      open(FIXTURES.bbb, URLS.bbb);
      const req = startDownload(now - 14_000);
      progressEvents(r, req.job_id, [
        [
          now - 13_690,
          { phase: "downloading", track: "video", done: 1024, total: V, speed: 684_456, eta: null, fraction: 0 },
        ],
      ]);
      r.go({
        type: "download_event",
        jobId: req.job_id,
        event: { event: "repairing", action: "update_extractor" },
        now: now - 9_000,
      });
      // Пока движок чинится, бэкенд шлёт фазу обновления в engine://status
      if (name === "downloading-repair") {
        r.go({
          type: "engine",
          status: engineReady(os, {
            update: { phase: "downloading", done: Math.round(T.ytdlpZip * 0.42), total: T.ytdlpZip },
          }),
        });
      }
      if (name === "downloading-repaired") {
        r.go({
          type: "download_event",
          jobId: req.job_id,
          event: { event: "repaired", repair: REPAIR_UPDATED },
          now: now - 600,
        });
      }
      return { state: r.s, settings };
    }
    case "downloading-trim": {
      open(FIXTURES.bbb, URLS.bbb);
      r.go({ type: "set_trim", range: [60, 75] });
      const req = startDownload(now - 3_100);
      const clip = Math.round(((V + A) * 15) / 635);
      progressEvents(r, req.job_id, [
        [
          now - 2_790,
          { phase: "downloading", track: "single", done: 0, total: null, speed: null, eta: null, fraction: 0 },
        ],
        // 4K-отрезок: 3.6 МиБ/с, 2.7× реального времени (живой прогон 315+251 *60-70)
        [
          now - 300,
          {
            phase: "downloading",
            track: "single",
            done: Math.round(clip * 0.45),
            total: null,
            speed: 3_774_873,
            eta: 3,
            fraction: 0.45,
          },
        ],
      ]);
      return { state: r.s, settings };
    }

    case "done":
    case "done-notes": {
      open(FIXTURES.bbb, URLS.bbb, now - 70_000);
      const req = startDownload(now - 60_000);
      const response: DownloadResponse = {
        status: "finished",
        path: `${req.out_dir}${paths.sep}${req.file_stem}.mkv`,
        bytes: V + A,
        repairs: name === "done" ? [] : [REPAIR_UPDATED],
        notes: name === "done-notes" ? ["subtitles_missing", "sponsorblock_unavailable"] : [],
      };
      r.go({ type: "download_done", jobId: req.job_id, response, now: now - 1000 });
      return { state: r.s, settings };
    }

    case "problem-retry-after":
      fail(PROBLEMS.rate_limited);
      return { state: r.s, settings };
    case "problem-countdown-over":
      fail(PROBLEMS.rate_limited, now - 601_000);
      return { state: r.s, settings };
    case "problem-http401":
      fail(PROBLEM_VARIANTS.http401);
      return { state: r.s, settings };
    case "problem-playlist-empty":
      fail(PROBLEM_VARIANTS.playlistEmpty);
      return { state: r.s, settings };
    case "problem-outdated-latest":
      fail(PROBLEM_VARIANTS.outdatedLatest);
      return { state: r.s, settings };
    case "problem-outdated-nightly":
      r.go({ type: "engine", status: engineReady(os, { channel: "nightly" }) });
      fail(PROBLEM_VARIANTS.outdatedLatest);
      return { state: r.s, settings };
    case "problem-missing-deno":
      // Свой Deno пропал посреди работы, сервер загрузки не ответил — пока его нет, окно
      // показывает настройку; встал по «Повторите попытку» — под ней снова отказ чтения:
      // «Deno уже установлен» и «Повторить»
      fail(toolInstallFailed("js_runtime", OFFLINE_MESSAGE));
      return { state: r.s, settings };
    case "problem-unrecognized-details":
      fail(PROBLEMS.unrecognized);
      r.go({ type: "toggle_details" });
      return { state: r.s, settings };
    case "problem-network-details":
      fail(PROBLEMS.network);
      r.go({ type: "toggle_details" });
      return { state: r.s, settings };

    case "download-failed":
      failDownload(PROBLEM_VARIANTS.outdatedTrim, () => r.go({ type: "set_trim", range: [60, 75] }));
      return { state: r.s, settings };
    case "download-failed-disk":
      failDownload(PROBLEMS.no_disk_space);
      return { state: r.s, settings };
    case "download-failed-wait":
      // Ожидание посреди скачивания: кольцо и «Повторить» в карточке, «Скачать» выключена
      failDownload(PROBLEMS.rate_limited);
      return { state: r.s, settings };
    case "download-failed-folder":
      failDownload(PROBLEMS.folder_not_writable);
      return { state: r.s, settings };
    case "download-failed-format":
      failDownload(PROBLEMS.format_unavailable);
      return { state: r.s, settings };
    case "download-failed-tool":
      // Свой ffmpeg пропал посреди работы (снесли каталог данных), сервер загрузки не ответил —
      // пока его нет, окно показывает настройку; встал — снова форма с отказом: «ffmpeg уже
      // установлен» и «Повторить»
      failDownload(toolInstallFailed("ffmpeg", OFFLINE_MESSAGE));
      return { state: r.s, settings };
    case "download-failed-subs": {
      open(FIXTURES.ted, URLS.ted);
      r.go({ type: "toggle_subs", on: true });
      const req = startDownload(now - 3000);
      r.go({
        type: "download_done",
        jobId: req.job_id,
        response: { status: "failed", problem: clone(PROBLEMS.subtitles_failed) },
        now: now - 1500,
      });
      return { state: r.s, settings };
    }
    case "download-failed-drm": {
      open(FIXTURES.vimeo, URLS.vimeo);
      const req = startDownload(now - 3000);
      r.go({
        type: "download_done",
        jobId: req.job_id,
        response: { status: "failed", problem: clone(PROBLEMS.drm) },
        now: now - 1500,
      });
      return { state: r.s, settings };
    }
    case "download-failed-convert": {
      open(FIXTURES.bbbHevc, URLS.bbb);
      r.go({ type: "select_variant", formatId: "hevc:308" });
      const req = startDownload(now - 30_000);
      progressEvents(r, req.job_id, [[now - 2_000, { phase: "converting", fraction: 0, eta: null, speed: null }]]);
      r.go({
        type: "download_done",
        jobId: req.job_id,
        response: { status: "failed", problem: clone(PROBLEMS.conversion_failed) },
        now: now - 1500,
      });
      return { state: r.s, settings };
    }
    // ---------- обновление инструментов под формой ----------
    case "ready-updating-ffmpeg":
      // Фоновое обновление ffmpeg — в подвале «Обновляю · 34%»
      r.go({
        type: "engine",
        status: engineReady(os, { components: [updatingFfmpeg(os, 0.34), installedComponent(os, "deno")] }),
      });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings };

    // ---------- настройки: «Проверить обновления» и «О программе» ----------
    case "settings-updates":
      // Лист открыт строкой движка — у «Проверить обновления»
      r.go({
        type: "engine",
        status: engineReady(os, {
          components: [installedComponent(os, "ffmpeg", { version: T.ffmpeg.version }), installedComponent(os, "deno")],
        }),
      });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings, sheet: { section: "updates", license: null } };
    case "settings-updates-busy":
      // ffmpeg обновляется фоном (34 %): строка крутится и не нажимается
      r.go({
        type: "engine",
        status: engineReady(os, {
          components: [updatingFfmpeg(os, 0.34), installedComponent(os, "deno", { phase: OFFLINE })],
        }),
      });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings, sheet: { section: "updates", license: null } };
    case "settings-app-available":
    case "settings-app-downloading":
    case "settings-app-ready":
    case "settings-app-manual":
    case "settings-app-failed": {
      const auto = name !== "settings-app-available";
      r.go({ type: "engine", status: engineReady(os, { app_update: APP_UPDATES[name] }) });
      open(FIXTURES.bbb, URLS.bbb);
      return {
        state: r.s,
        settings: { ...settings, autoUpdate: auto },
        sheet: { section: "updates", license: null },
      };
    }
    case "about":
    case "about-license":
    case "about-notice":
      // Своя копия после первой установки: строки листа — LICENSES/ её zip (NOTICE.txt — про fs1)
      r.go({ type: "engine", status: engineReady(os) });
      open(FIXTURES.bbb, URLS.bbb);
      return { state: r.s, settings, sheet: { section: "about", license: ABOUT_LICENSE[name] } };
    default:
      return assertNever(name);
  }
}

const APP_UPDATES = {
  "settings-app-available": { phase: "available", version: "0.2.0" },
  "settings-app-downloading": { phase: "downloading", version: "0.2.0", percent: 34 },
  "settings-app-ready": { phase: "ready", version: "0.2.0" },
  "settings-app-manual": { phase: "manual", version: "0.2.0", page: "https://example.com/releases/latest" },
  "settings-app-failed": { phase: "download_failed", version: "0.2.0" },
} as const satisfies Record<string, AppUpdate>;

/** Раскрытая лицензия на листе «О программе» */
const ABOUT_LICENSE = {
  about: null,
  "about-license": "FFmpeg",
  "about-notice": "FFmpeg build notice (source offer)",
} as const;

/** Прошлая сборка ffmpeg стоит, новая качается (фоновое обновление). */
function updatingFfmpeg(os: Os, fraction: number): ComponentStatus {
  return installedComponent(os, "ffmpeg", {
    version: toolsOf(os).ffmpeg.previous,
    phase: downloadingPhase(os, "ffmpeg", fraction),
  });
}

/** Сиды со своей веткой в seedState; список и ветки сверяет компилятор (assertNever там). */
const SEEDS_BEFORE = [
  "idle",
  "setup-checking",
  "setup-downloading",
  "setup-verifying",
  "setup-failed",
  "setup-tools-offline",
  "setup-tool-failed",
  "setup-tool-skipped",
  "probing",
  "probing-slow",
  "probing-repair",
  "probing-repaired",
  "probing-potoken",
  "ready",
  "ready-1080p",
  "ready-hevc",
  "ready-trimmed",
  "ready-trimmed-long",
  "ready-audio-only",
  "ready-subs-sponsor",
  "ready-subs-trimmed",
  "ready-ted",
  "ready-ted-upscaled",
  "ready-dubbed",
  "ready-vimeo",
  "ready-direct",
  "ready-shorts",
  "ready-repaired",
  "ready-updating",
  "ready-update-offline",
  "cancelled",
  "settings",
  "downloading",
  "downloading-audio",
  "downloading-merging",
  "downloading-remux",
  "downloading-subs",
  "downloading-convert",
  "downloading-repair",
  "downloading-repaired",
  "downloading-trim",
  "downloading-cancelling",
  "done",
  "done-notes",
] as const;
const SEEDS_AFTER = [
  "problem-retry-after",
  "problem-countdown-over",
  "problem-http401",
  "problem-playlist-empty",
  "problem-outdated-latest",
  "problem-outdated-nightly",
  "problem-missing-deno",
  "problem-unrecognized-details",
  "problem-network-details",
  "download-failed",
  "download-failed-disk",
  "download-failed-wait",
  "download-failed-folder",
  "download-failed-format",
  "download-failed-tool",
  "download-failed-subs",
  "download-failed-drm",
  "download-failed-convert",
  "ready-updating-ffmpeg",
  "settings-updates",
  "settings-updates-busy",
  "settings-app-available",
  "settings-app-downloading",
  "settings-app-ready",
  "settings-app-manual",
  "settings-app-failed",
  "about",
  "about-license",
  "about-notice",
] as const;
type NamedSeed = (typeof SEEDS_BEFORE)[number] | (typeof SEEDS_AFTER)[number];
const NAMED_SEEDS: ReadonlySet<string> = new Set<string>([...SEEDS_BEFORE, ...SEEDS_AFTER]);
const isNamedSeed = (name: string): name is NamedSeed => NAMED_SEEDS.has(name);

/** Все имена сидов — для перебора в скриншотах и в тесте «каждый сид строится». */
export const SEED_NAMES: readonly string[] = [
  ...SEEDS_BEFORE,
  ...Object.keys(PROBLEMS).map((k) => `problem-${k}`),
  ...SEEDS_AFTER,
];
