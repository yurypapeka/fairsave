// Форма готового к скачиванию ролика: выбор дорожек, отрезок, опции — и её правки. Чистые функции
// над данными пробы — общие правила машины состояний и окна.
import type {
  AudioRow,
  DownloadRequest,
  Ladder,
  MediaInfo,
  Presets,
  Span,
  SponsorMode,
  SponsorSegment,
  SubtitleLang,
  VideoRow,
  VideoVariant,
} from "../lib/contract";
import { assertNever } from "../lib/exhaustive";
import { type DefaultChoice, type LastChoice, isCodecChoice } from "../lib/settings";
import {
  type Selection,
  audioFor,
  downloadId,
  findAudio,
  findVariant,
  groupsOn,
  hasAudio,
  hasVideo,
  isBestAvailable,
  pastDrm,
  selectionFromLast,
  selectionFromPreset,
  sideOf,
  withLanguage,
  withPossibleAudio,
  withQuality,
  withVariant,
} from "./selection";
import { normalizeTrim } from "./trim";

export interface Form {
  probeId: string;
  media: MediaInfo;
  ladder: Ladder;
  sel: Selection;
  /** null — всё видео, без --download-sections */
  trim: Span | null;
  subsOn: boolean;
  subsKey: string | null;
  sponsorOn: boolean;
  moreAudio: boolean;
  /**
   * Форматы, упавшие с DRM, когда DRM только у части форматов (MediaInfo.has_drm, Vimeo):
   * строки со значком замка, выбор после отказа и пресеты их обходят.
   */
  drmFailed: string[];
}

/** Что из формы переживает «Прочитать ссылку заново»: это та же ссылка. */
export type FormRestore = Pick<Form, "sel" | "trim" | "subsOn" | "subsKey" | "sponsorOn" | "drmFailed">;

export function formRestore({ sel, trim, subsOn, subsKey, sponsorOn, drmFailed }: Form): FormRestore {
  return { sel, trim, subsOn, subsKey, sponsorOn, drmFailed };
}

export function makeForm(args: {
  probeId: string;
  media: MediaInfo;
  ladder: Ladder;
  presets: Presets;
  preset: DefaultChoice;
  /** Выбор прошлого скачивания — для preset «last»; нет — как «Лучшее качество» */
  last?: LastChoice | null;
  uiLang?: string;
  restore?: FormRestore | null;
}): Form {
  const { probeId, media, ladder, presets, last, restore } = args;
  const drmFailed = restore?.drmFailed ?? [];
  const avoid = new Set(drmFailed);
  const preset = args.preset === "last" ? "max_quality" : args.preset;
  const form: Form = {
    probeId,
    media,
    ladder,
    sel:
      args.preset === "last" && last
        ? selectionFromLast(ladder, last, avoid)
        : selectionFromPreset(ladder, presets, preset, avoid),
    trim: null,
    subsOn: false,
    subsKey: defaultSubtitleKey(media.subtitles, args.uiLang),
    sponsorOn: false,
    moreAudio: false,
    drmFailed,
  };
  return possible(restore ? restored(form, restore) : form);
}

/** Каким бы путём ни сменился выбор, звук — из возможных с этим видео. */
function possible(form: Form): Form {
  return { ...form, sel: withPossibleAudio(form.ladder, form.sel, new Set(form.drmFailed)) };
}

/** Прежний выбор — то, что у ролика ещё есть. */
function restored(form: Form, r: FormRestore): Form {
  const { ladder, media, sel } = form;
  const hasSubs = media.subtitles.some((s) => subtitleKey(s) === r.subsKey);
  return {
    ...form,
    sel: {
      ...groupsOn(ladder, r.sel.videoOn, r.sel.audioOn),
      video: findVariant(ladder, r.sel.video) ? r.sel.video : sel.video,
      audio: findAudio(ladder, r.sel.audio) ? r.sel.audio : sel.audio,
      codecPref: r.sel.codecPref,
    },
    trim: r.trim && media.duration ? (normalizeTrim(r.trim, media.duration) ?? null) : null,
    subsKey: hasSubs ? r.subsKey : form.subsKey,
    subsOn: hasSubs && r.subsOn,
    sponsorOn: r.sponsorOn && media.sponsor_segments.length > 0,
  };
}

export function subtitleKey(s: SubtitleLang): string {
  return (s.auto ? "auto:" : "") + s.lang;
}

/**
 * Язык субтитров по умолчанию, когда человек включает переключатель: ручная
 * дорожка на языке окна, если есть, иначе первая (бэкенд ставит язык видео первым).
 */
function defaultSubtitleKey(list: SubtitleLang[], uiLang?: string): string | null {
  const mine = list.find((s) => !s.auto && s.lang.toLowerCase().split("-")[0] === uiLang) ?? list[0];
  return mine ? subtitleKey(mine) : null;
}

/** Правки формы: события машины, которые меняют только форму. */
export type FormEdit =
  /** Качество — список в заголовке VIDEO; index — строка ladder.video */
  | { type: "select_quality"; index: number }
  /** Кодек выбранного качества — строки под заголовком VIDEO */
  | { type: "select_variant"; formatId: string }
  | { type: "select_audio"; formatId: string }
  /** Язык звука — список в заголовке AUDIO */
  | { type: "select_language"; code: string }
  | { type: "toggle_video"; on: boolean }
  | { type: "toggle_audio"; on: boolean }
  | { type: "set_trim"; range: Span | null }
  | { type: "toggle_subs"; on: boolean }
  | { type: "set_subs"; key: string }
  | { type: "toggle_sponsor"; on: boolean }
  /** «Показать ещё» у звука */
  | { type: "toggle_more_audio" };

/** Форма после правки; null — правка ничего не меняет. */
export function applyFormEdit(form: Form, edit: FormEdit): Form | null {
  const { sel, ladder, media } = form;
  const avoid = new Set(form.drmFailed);
  const select = (next: Selection | null) => next && possible({ ...form, sel: next });
  switch (edit.type) {
    case "select_quality":
      return select(withQuality(ladder, sel, edit.index, avoid));
    case "select_variant":
      return select(withVariant(ladder, sel, edit.formatId, avoid));
    case "select_audio":
      return select(
        audioFor(ladder, sel).some((a) => a.format_id === edit.formatId)
          ? { ...sel, audio: edit.formatId, audioOn: true }
          : null,
      );
    case "select_language":
      return select(withLanguage(ladder, sel, edit.code));
    case "toggle_video": {
      if (edit.on) return select(hasVideo(ladder) ? { ...sel, videoOn: true } : null);
      // Инвариант videoOn || audioOn: выключить видео можно, только если есть звук.
      // Совмещённый формат прячет группу звука: без видео она появляется включённой.
      const combined = findVariant(ladder, sel.video)?.variant.combined ?? false;
      return select(hasAudio(ladder) && (sel.audioOn || combined) ? { ...sel, videoOn: false, audioOn: true } : null);
    }
    case "toggle_audio":
      if (edit.on) return select(hasAudio(ladder) ? { ...sel, audioOn: true } : null);
      return select(hasVideo(ladder) && sel.videoOn ? { ...sel, audioOn: false } : null);
    case "set_trim": {
      if (!media.duration || media.is_live) return null;
      const trim = edit.range && normalizeTrim(edit.range, media.duration);
      const was = form.trim;
      const same = trim && was ? trim[0] === was[0] && trim[1] === was[1] : trim === was;
      return trim === undefined || same ? null : { ...form, trim };
    }
    case "toggle_subs":
      return form.subsKey ? { ...form, subsOn: edit.on } : null;
    case "set_subs":
      if (!media.subtitles.some((x) => subtitleKey(x) === edit.key)) return null;
      return { ...form, subsKey: edit.key, subsOn: true };
    case "toggle_sponsor":
      // При отрезке и «Вырезать» переключатель выключен (sponsorWholeOnly), а выбор помнится
      return media.sponsor_segments.length ? { ...form, sponsorOn: edit.on } : null;
    case "toggle_more_audio":
      return { ...form, moreAudio: !form.moreAudio };
    default:
      return assertNever(edit);
  }
}

/** Выключатель группы заперт: она включена, а без неё не остались бы ни видео, ни звук. */
export function groupLocked(form: Form, group: "video" | "audio"): boolean {
  const on = group === "video" ? form.sel.videoOn : form.sel.audioOn;
  return on && applyFormEdit(form, { type: `toggle_${group}`, on: false }) === null;
}

/**
 * Скачивание упало с DRM у части форматов: запоминаем формат (видео, без видео — звук),
 * выбор уходит с него. Годных нет — остаётся, значок на строке появляется.
 */
export function withDrmFailure(form: Form, request: Pick<DownloadRequest, "video" | "audio">): Form {
  const id = request.video ?? request.audio;
  if (!id) return form;
  const failed = new Set([...form.drmFailed, id]);
  return possible({ ...form, drmFailed: [...failed], sel: pastDrm(form.ladder, form.sel, request, failed) });
}

export interface Tracks {
  video: VideoVariant | null;
  videoRow: VideoRow | null;
  audio: AudioRow | null;
}

/** Что скачается: включённые группы и выбранные в них дорожки. */
export function tracksOf(form: Form): Tracks {
  const { ladder, sel } = form;
  const found = sel.videoOn ? findVariant(ladder, sel.video) : null;
  // Совмещённый формат уже несёт звук: отдельная дорожка не нужна
  const audio = sel.audioOn && !found?.variant.combined ? findAudio(ladder, sel.audio) : null;
  return { video: found?.variant ?? null, videoRow: found?.row ?? null, audio };
}

/** Строка, на которую выбор ушёл после отказа DRM, — для фразы карточки («выбран 540p»). */
export function selectedLabel(
  form: Form,
  labels: { video: (row: VideoRow) => string; audio: (row: AudioRow) => string },
): string | null {
  const { video, videoRow, audio } = tracksOf(form);
  if (video && videoRow) return form.drmFailed.includes(downloadId(video)) ? null : labels.video(videoRow);
  return audio && !form.drmFailed.includes(audio.format_id) ? labels.audio(audio) : null;
}

/** Что из выбора перенести на следующий ролик («Как в прошлый раз»). */
export function lastChoiceOf(form: Form): LastChoice {
  const { video, videoRow, audio } = tracksOf(form);
  const pref = form.sel.codecPref;
  return {
    videoOn: !!video,
    audioOn: !!audio || !!video?.combined,
    side: videoRow ? sideOf(videoRow) : null,
    codec: isCodecChoice(pref) ? pref : null,
    audioCodec: audio?.codec ?? null,
    audioBitrate: audio?.bitrate ?? null,
  };
}

/**
 * Только звук: субтитры встраиваются в видео, без видеодорожки бэкенд их отбрасывает
 * (engine/plan.rs). «Лучшее доступное» — видео: селектор «bv*+ba/b» берёт картинку.
 */
export function subtitlesNeedVideo(form: Form): boolean {
  return !tracksOf(form).video && !isBestAvailable(form.ladder);
}

/** Субтитры, которые попадут в файл: без видео не шлём, а выбор помним. */
export function effectiveSubtitles(form: Form): SubtitleLang | null {
  if (!form.subsOn || subtitlesNeedVideo(form)) return null;
  return form.media.subtitles.find((s) => subtitleKey(s) === form.subsKey) ?? null;
}

/** Вставки, которые попадут в файл: у отрезка — задевающие его, как отбирает бэкенд. */
export function sponsorsInRange(form: Form): SponsorSegment[] {
  const segments = form.media.sponsor_segments;
  if (!form.trim) return segments;
  const [a, b] = form.trim;
  return segments.filter((s) => s.end > a && s.start < b);
}

/**
 * Вырезать вставки из отрезка нельзя: yt-dlp режет по абсолютным временам целого ролика, а
 * своё вырезание — со smart-cut. Метки отрезку ставит бэкенд (section.rs).
 */
export function sponsorWholeOnly(form: Form, mode: SponsorMode): boolean {
  return !!form.trim && mode === "remove";
}

export function effectiveSponsor(form: Form, mode: SponsorMode): boolean {
  return form.sponsorOn && !sponsorWholeOnly(form, mode) && sponsorsInRange(form).length > 0;
}
