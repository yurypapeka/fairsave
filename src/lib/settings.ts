// Настройки: одно маленькое хранилище на всё окно. В приложении — settings.json рядом с данными
// (settings.rs), в моке — localStorage.
import { useSyncExternalStore } from "react";
import type { AudioCodec, Presets, SponsorMode, VideoCodec } from "./contract";
import { type Lang, systemLang } from "../i18n";

export type PresetKey = keyof Presets;
/** Что выбирать при открытии ссылки: пресет или «как в прошлый раз» */
export type DefaultChoice = PresetKey | "last";

/**
 * Кодек, выбранный человеком щелчком по строке (или пресетом «Небольшой файл»); null — у
 * каждого качества его честно лучший. hevc — свой HEVC сайта или конвертация в него.
 */
export type CodecChoice = Exclude<VideoCodec, "other">;

export function isCodecChoice(c: unknown): c is CodecChoice {
  return c === "h264" || c === "vp9" || c === "av1" || c === "hevc";
}

/**
 * Выбор последнего скачивания — для «Как в прошлый раз». Не format_id (у следующего
 * ролика они другие), а то, что из них переносится: высота, кодек, звук.
 */
export interface LastChoice {
  videoOn: boolean;
  audioOn: boolean;
  /** Меньшая сторона выбранной строки видео (1080 у Shorts 1080×1920); null — видео не было */
  side: number | null;
  /** Кодек, выбранный человеком; null — не выбирал */
  codec: CodecChoice | null;
  audioCodec: AudioCodec | null;
  /** кбит/с выбранной дорожки */
  audioBitrate: number | null;
}

export interface Settings {
  /** Что выбирать при открытии ссылки */
  preset: DefaultChoice;
  /** Выбор последнего скачивания: его берёт preset «last» */
  lastChoice: LastChoice | null;
  /** webm → mkv без потерь: Resolve не открывает .webm (CLAUDE.md §1) */
  editorReady: boolean;
  /** Режим SponsorBlock, когда вставки включены для видео; по умолчанию «главами» */
  sponsorMode: SponsorMode;
  /**
   * Спрашивать ли SponsorBlock о вставках при чтении ссылки YouTube. Запрос k-анонимный (4 символа
   * sha256 от id), но сервер видит адрес человека, имя FairSave и время каждой пробы.
   * Выключено — вставок нет и переключателя в форме тоже.
   */
  sponsorLookup: boolean;
  /**
   * Язык окна. Первый запуск (или старое «auto») — язык системы, если это русский, иначе
   * английский; выбор сразу записывается.
   */
  language: Lang;
  /** null — папка загрузок системы */
  outDir: string | null;
  /** Новая версия приложения скачивается сама и ставится при выходе (selfupdate.rs) */
  autoUpdate: boolean;
}

export const DEFAULT_SETTINGS: Settings = {
  preset: "max_quality",
  lastChoice: null,
  editorReady: true,
  sponsorMode: "mark",
  sponsorLookup: true,
  language: "en",
  outDir: null,
  autoUpdate: true,
};

export interface SettingsStorage {
  load(): Promise<Partial<Settings>>;
  save(settings: Settings): Promise<void>;
}

const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : null);

export function sanitizeLastChoice(raw: unknown): LastChoice | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  if (typeof r.videoOn !== "boolean" || typeof r.audioOn !== "boolean") return null;
  if (!r.videoOn && !r.audioOn) return null;
  return {
    videoOn: r.videoOn,
    audioOn: r.audioOn,
    side: num(r.side),
    codec: isCodecChoice(r.codec) ? r.codec : null,
    audioCodec: r.audioCodec === "aac" || r.audioCodec === "opus" || r.audioCodec === "other" ? r.audioCodec : null,
    audioBitrate: num(r.audioBitrate),
  };
}

/** Всё, что пришло с диска, проверяем: руками поправленный файл не должен ронять окно. */
export function sanitizeSettings(raw: Partial<Record<keyof Settings, unknown>>): Settings {
  const s = { ...DEFAULT_SETTINGS };
  // Сохранённый «Для монтажа» (editor_friendly) — как неизвестный: по умолчанию
  if (raw.preset === "max_quality" || raw.preset === "compact" || raw.preset === "last") {
    s.preset = raw.preset;
  }
  s.lastChoice = sanitizeLastChoice(raw.lastChoice);
  if (typeof raw.editorReady === "boolean") s.editorReady = raw.editorReady;
  if (raw.sponsorMode === "mark" || raw.sponsorMode === "remove") s.sponsorMode = raw.sponsorMode;
  if (typeof raw.sponsorLookup === "boolean") s.sponsorLookup = raw.sponsorLookup;
  if (isLang(raw.language)) s.language = raw.language;
  if (typeof raw.outDir === "string" && raw.outDir.length > 0) s.outDir = raw.outDir;
  if (typeof raw.autoUpdate === "boolean") s.autoUpdate = raw.autoUpdate;
  return s;
}

let current: Settings = DEFAULT_SETTINGS;
let storage: SettingsStorage | null = null;
let saving: Promise<void> = Promise.resolve();
const listeners = new Set<() => void>();

/** Записи — по очереди: команды бэкенда идут параллельно, и старая могла бы лечь поверх новой. */
function persist() {
  saving = saving
    .then(() => storage?.save(current))
    .catch(() => {
      // Не сохранилось — окно работает дальше с тем, что в памяти
    });
}

function emit() {
  for (const l of listeners) l();
}

function isLang(v: unknown): v is Lang {
  return v === "en" || v === "ru";
}

export async function initSettings(store: SettingsStorage, overrides?: Partial<Settings>, system: Lang = systemLang()) {
  storage = store;
  let loaded: Partial<Record<keyof Settings, unknown>> | null = null;
  try {
    loaded = await store.load();
  } catch {
    // Не прочитались — работаем с умолчаниями, а файл не трогаем
  }
  const raw = { ...loaded, ...overrides };
  current = sanitizeSettings(raw);
  if (!isLang(raw.language)) {
    // Первый запуск (или старое «Как в системе»): язык системы — и сразу на диск
    current = { ...current, language: system };
    if (loaded) persist();
  }
  emit();
}

export function getSettings(): Settings {
  return current;
}

export function updateSettings(patch: Partial<Settings>) {
  current = { ...current, ...patch };
  emit();
  persist();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useSettings(): Settings {
  return useSyncExternalStore(subscribe, getSettings, getSettings);
}
