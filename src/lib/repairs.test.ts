// Строки починок: что сделано и как идёт. Размеры и версии — настоящие (TOOLS в mock.ts).
import { describe, expect, it } from "vitest";
import type { Repair, Repairing } from "./contract";
import type { Fmt } from "./format";
import * as MOCK from "./mock";
import { engineMissing, engineReady } from "./mock";
import { repairProgress, repairText } from "./repairs";
import { makeI18n } from "../i18n";

const en: Fmt = { t: makeI18n("en").t, lang: "en", unitBase: 1000 };
const ru: Fmt = { t: makeI18n("ru").t, lang: "ru", unitBase: 1000 };
const win: Fmt = { ...en, unitBase: 1024 };

describe("что починили — одной фразой", () => {
  it.each<[string, Repair, Fmt, string | null]>([
    // Номер выпуска — без нашего «-fs1» и без сборочного хвоста BtbN
    ["своя сборка", { action: "installed_tool", tool: "ffmpeg", version: "9.0.2-fs1" }, en, "ffmpeg 9.0.2 installed"],
    [
      "сборка BtbN",
      { action: "installed_tool", tool: "ffmpeg", version: "n9.0.2-17-g2a571b6068" },
      en,
      "ffmpeg 9.0.2 installed",
    ],
    ["Deno", { action: "installed_tool", tool: "deno", version: "2.9.7" }, ru, "Deno 2.9.7 установлен"],
    [
      "yt-dlp",
      { action: "updated_extractor", from: "2026.07.04", to: "2026.08.19" },
      en,
      "Updated yt-dlp 2026.07.04\u00a0→\u00a02026.08.19",
    ],
    [
      "не вышло — не починка",
      { action: "not_possible", reason: "tool_install_failed", version: null, why: "x" },
      en,
      null,
    ],
  ])("%s", (_name, repair, fmt, text) => {
    expect(repairText(repair, fmt.t)).toBe(text);
  });
});

describe("ход починки: строка и доля полосы", () => {
  const YTDLP: Repairing = { action: "update_extractor" };
  const FFMPEG: Repairing = { action: "install_tool", tool: "ffmpeg" };
  const ZIP = MOCK.TOOLS.mac.ytdlpZip;
  const updating = engineReady("mac", { update: { phase: "downloading", done: Math.round(ZIP * 0.42), total: ZIP } });
  const checking = engineReady("mac", { update: { phase: "checking" } });
  const ffmpeg = (phase: Parameters<typeof MOCK.absentComponent>[1]) => engineMissing("mac", { ffmpeg: phase });
  const loading = ffmpeg(MOCK.downloadingPhase("mac", "ffmpeg", 0.39));
  // zip BtbN 76 972 461 Б — в единицах проводника
  const windows = engineMissing("windows", { ffmpeg: MOCK.downloadingPhase("windows", "ffmpeg", 0.39) });

  it.each<[string, Repairing, Fmt, typeof updating | null, string, number | null]>([
    ["yt-dlp качается", YTDLP, en, updating, "YouTube changed — updating yt-dlp · 42%", 0.42],
    ["по-русски", YTDLP, ru, updating, "YouTube изменился — обновляю yt-dlp · 42%", 0.42],
    ["yt-dlp проверяется — без числа", YTDLP, en, checking, "YouTube changed — updating yt-dlp…", null],
    ["ffmpeg качается", FFMPEG, en, loading, "Installing ffmpeg · 10.6 / 27.2 MB", 0.39],
    ["на Windows", FFMPEG, win, windows, "Installing ffmpeg · 28.6 / 73.4 MB", 0.39],
    ["ffmpeg сверяется", FFMPEG, en, ffmpeg({ phase: "verifying" }), "Verifying ffmpeg…", null],
    ["хода ещё нет", FFMPEG, ru, null, "Ставлю ffmpeg…", null],
    // Провайдер токенов хода не сообщает
    [
      "провайдер токенов",
      { action: "install_po_token" },
      en,
      updating,
      "Installing the token provider (≈150 MB, once)…",
      null,
    ],
  ])("%s", (_name, repairing, fmt, engine, text, fraction) => {
    const progress = repairProgress(repairing, fmt, "YouTube", engine);
    expect(progress.text).toBe(text);
    if (fraction === null) expect(progress.fraction).toBeNull();
    else expect(progress.fraction).toBeCloseTo(fraction, 2);
  });
});
