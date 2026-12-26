// Задание: этапы и полоса прогресса по настоящим сообщениям yt-dlp и ffmpeg.
import { describe, expect, it } from "vitest";
import type { Progress } from "../lib/contract";
import { REPAIR_UPDATED } from "../lib/fixtures/problems";
import { FIXTURES } from "../lib/mock";
import type { FormEdit } from "./form";
import {
  type Job,
  applyProgress,
  applyRepaired,
  applyRepairing,
  bytesProgress,
  etaSeconds,
  stageStatus,
  startJob,
} from "./job";
import { edited, formFrom, loading, requestFor } from "./testkit";

function start(fx: Parameters<typeof formFrom>[0] = FIXTURES.bbb, ...edits: FormEdit[]): Job {
  const form = edited(formFrom(fx), ...edits);
  return startJob(requestFor(form), form, 0);
}
/** Сообщения [что, мс от начала] по порядку */
const after = (job: Job, ...list: [Progress, number][]) => list.reduce((j, [p, at]) => applyProgress(j, p, at), job);

describe("этапы", () => {
  it.each<[string, Job, string[]]>([
    // 315 (VP9 webm) + 140 (AAC m4a) → mkv сам по себе, перепаковки нет
    ["склейка", start(), ["resolving", "video", "audio", "merging"]],
    [
      "отрезок — один процесс ffmpeg",
      start(FIXTURES.bbb, { type: "set_trim", range: [60, 75] }),
      ["resolving", "single"],
    ],
    ["только звук", start(FIXTURES.bbb, { type: "toggle_video", on: false }), ["resolving", "single"]],
    [
      "webm → mkv, субтитры, вставки",
      start(
        FIXTURES.sb,
        { type: "select_audio", formatId: "251-9" },
        { type: "toggle_subs", on: true },
        { type: "toggle_sponsor", on: true },
      ),
      ["resolving", "video", "audio", "merging", "remux", "subtitles", "sponsor"],
    ],
    [
      "конвертация — последней",
      start(FIXTURES.bbbHevc, { type: "select_variant", formatId: "hevc:315" }),
      ["resolving", "video", "audio", "merging", "convert"],
    ],
  ])("%s", (_name, job, plan) => {
    expect(job.plan).toEqual(plan);
  });
});

describe("полоса", () => {
  it("прогресс дорожки двигает общую долю; байты — по обеим дорожкам", () => {
    const job = after(start(), [
      loading("video", 476_794_318, 1_362_269_481, { speed: 28_408_804, eta: 31, fraction: 0.35 }),
      17_000,
    ]);
    expect(job.overall).toBeGreaterThan(0.3);
    expect([stageStatus(job, "resolving"), stageStatus(job, "video")]).toEqual(["done", "active"]);
    expect(bytesProgress(job)).toMatchObject({ done: 476_794_318, total: 1_372_540_977 });
  });

  it("запоздалый «downloading 100 %» после склейки не откатывает этап назад", () => {
    // Живое задание: video → audio → merging → (протухший audio 100 %)
    const job = after(
      start(),
      [loading("video", 4_193_280, 5_289_812), 530],
      [loading("audio", 2_096_128, 3_931_453), 639],
      [{ phase: "merging" }, 709],
      [loading("audio", 3_931_453, 3_931_453), 871],
    );
    expect(job.current).toBe("merging");
  });

  it("отрезок: доля — из времени ffmpeg, общий размер неизвестен", () => {
    const job = after(start(FIXTURES.bbb, { type: "set_trim", range: [60, 75] }), [
      loading("single", 1_093_220, null, { fraction: 0.5 }),
      4000,
    ]);
    expect(bytesProgress(job).total).toBeNull();
    expect(job.overall).toBeGreaterThan(0.45);
  });

  it("SponsorBlock до загрузки — ещё чтение ссылки, после склейки — свой этап", () => {
    const asked = after(start(FIXTURES.sb, { type: "toggle_sponsor", on: true }), [
      { phase: "sponsor_segments", removing: false },
      100,
    ]);
    expect(asked.current).toBe("resolving");
    const marked = after(
      asked,
      [loading("video", 1024, 229_647_997), 300],
      [{ phase: "merging" }, 4000],
      [{ phase: "sponsor_segments", removing: false }, 4500],
    );
    expect(marked.current).toBe("sponsor");
  });

  it("конвертация занимает полосу по времени, а не по байтам, и «осталось» её включает", () => {
    const job = start(FIXTURES.bbbHevc, { type: "select_variant", formatId: "hevc:315" });
    // 4K60, 635 с: ≈752 с кодирования на M3 против ≈60 с загрузки 1.5 ГБ
    expect(job.convertSeconds).toBeCloseTo(752.6, 0);
    expect(job.convertShare).toBeGreaterThan(0.9);
    expect(job.expected.video).toBe(1_468_852_876);
    const half = after(job, [
      loading("video", 734_426_438, 1_468_852_876, { speed: 28_408_804, eta: 26, fraction: 0.5 }),
      30_000,
    ]);
    expect(half.overall).toBeLessThan(0.1);
    expect(etaSeconds(half, 30_000)!).toBeGreaterThan(752);
    const converting = after(half, [{ phase: "converting", fraction: 0.5, eta: 376, speed: 0.86 }, 400_000]);
    expect(converting.current).toBe("convert");
    expect(converting.overall).toBeGreaterThan(0.5);
    expect(etaSeconds(converting, 400_000)).toBe(376);
  });
});

describe("починка посреди задания", () => {
  const TOOL = { action: "installed_tool", tool: "ffmpeg", version: "9.0.2-fs2" } as const;

  it("до первого байта — задание идёт дальше тем же этапом", () => {
    const repairing = applyRepairing(start(), { action: "install_tool", tool: "ffmpeg" });
    expect(repairing.repairing).toEqual({ action: "install_tool", tool: "ffmpeg" });
    const job = applyRepaired(repairing, TOOL, 4000);
    expect(job).toMatchObject({ repairing: null, current: "resolving", downloadStarted: false });
    expect(after(job, [loading("video", 1024, 1_362_269_481), 4300]).current).toBe("video");
  });

  it("после начала загрузки — повтор: этапы и полоса с начала", () => {
    const begun = after(start(), [loading("video", 5_000_000, 1_362_269_481, { fraction: 0.004 }), 500]);
    expect(begun.downloadStarted).toBe(true);
    const job = applyRepaired(applyRepairing(begun, { action: "update_extractor" }), REPAIR_UPDATED, 9000);
    expect(job).toMatchObject({ repairing: null, current: "resolving", downloadStarted: false, overall: 0 });
  });
});
