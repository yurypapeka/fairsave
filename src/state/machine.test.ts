// Переходы машины: устаревшие ответы, отказы и ожидание, отмена, починка. Данные — свёртки живых
// проб (lib/fixtures) и строки yt-dlp.
import { describe, expect, it } from "vitest";
import type { EngineStatus, Problem } from "../lib/contract";
import { PROBLEMS, REPAIR_UPDATED } from "../lib/fixtures/problems";
import * as MOCK from "../lib/mock";
import { FIXTURES, URLS } from "../lib/mock";
import { type State, type StateEvent, initialState, reduce } from "./machine";
import {
  ENGINE,
  T0,
  download,
  downloadFailed,
  downloading,
  finished,
  formOf,
  idle,
  jobOf,
  probeFailed,
  probed,
  probing,
  ready,
  run,
  submit,
} from "./testkit";

/** Имя файла готовой загрузки — типичный буфер монтажёра */
const FILE_NAME = "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film [aqz-KE-bpKQ] (1m00s-1m15s).webm";
const reprobe = (now: number): StateEvent => ({ type: "reprobe", probeId: "p2", now });
const quality = (index: number): StateEvent => ({ type: "select_quality", index });
const pending = (on: boolean): StateEvent => ({ type: "pending", on });

describe("ссылка", () => {
  it.each([
    ["ссылка", URLS.bbb, URLS.bbb],
    ["адрес без схемы получает https://", "youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com/watch?v=aqz-KE-bpKQ"],
  ])("%s уводит в чтение", (_name, text, url) => {
    expect(reduce(idle(), submit(text)).screen).toMatchObject({ name: "probing", url, probeId: "p1" });
  });

  // 11 букв yt-dlp принял бы за id, «ytsearch:» — за поиск
  it.each(["helloworld1", "ytsearch:big buck bunny", "file:///etc/hosts", "aqz-KE-bpKQ", FILE_NAME])(
    "не ссылка — отказ без вызова бэкенда: %s",
    (text) => {
      expect(reduce(idle(), submit(text)).screen).toMatchObject({
        name: "probe_failed",
        url: text,
        problem: { failure: { kind: "invalid_url" }, recovery: { action: "impossible" } },
      });
    },
  );

  it("та же ссылка ещё раз (случайный ⌘V) форму не сбрасывает, другая — читается", () => {
    const form = run(
      [
        { type: "set_trim", range: [512, 571] },
        { type: "toggle_audio", on: false },
      ],
      ready(),
    );
    const failed = downloadFailed(PROBLEMS.network);
    for (const s of [form, failed, probing()]) expect(reduce(s, submit(URLS.bbb, "p2", T0 + 9000))).toBe(s);
    expect(reduce(form, submit(URLS.ted, "p2")).screen).toMatchObject({ name: "probing", probeId: "p2" });
  });

  it("во время загрузки ссылка не принимается и поле не очищается", () => {
    const s = downloading();
    for (const event of [submit(URLS.ted, "p9"), { type: "clear" } as const]) expect(reduce(s, event)).toBe(s);
  });

  it("первый запуск: пока не встали все три инструмента, ссылка не принимается", () => {
    for (const status of [
      MOCK.engineMissing("mac", { ffmpeg: MOCK.downloadingPhase("mac", "ffmpeg", 0.39) }),
      MOCK.engineFirstRun({ phase: "checking" }, { phase: "idle" }, { phase: "idle" }),
    ]) {
      expect(run([{ type: "engine", status }, submit(URLS.bbb)]).screen.name).toBe("idle");
    }
  });
});

describe("чтение", () => {
  it("ответ на прежнюю ссылку не ложится на новую", () => {
    const second = reduce(probing(), submit(URLS.ted, "p2", T0 + 300));
    for (const late of [
      probed(FIXTURES.bbb),
      { type: "probe_error", probeId: "p1", message: "x", now: T0 } as const,
      {
        type: "probe_event",
        probeId: "p1",
        event: { event: "repairing", action: "update_extractor" },
        now: T0,
      } as const,
    ]) {
      expect(reduce(second, late)).toBe(second);
    }
    expect(reduce(run([{ type: "clear" }], probing()), probed(FIXTURES.bbb)).screen.name).toBe("idle");
    const done = reduce(second, { ...probed(FIXTURES.ted), probeId: "p2" } as StateEvent);
    expect(formOf(done).media.id).toBe("iG9CE55wbtY");
  });

  it("починка: что чинится, чем кончилось и когда", () => {
    const repairing = reduce(probing(), {
      type: "probe_event",
      probeId: "p1",
      event: { event: "repairing", action: "install_tool", tool: "deno" },
      now: T0 + 300,
    });
    expect(repairing.screen).toMatchObject({ repairing: { action: "install_tool", tool: "deno" }, repairs: [] });
    const repaired = reduce(repairing, {
      type: "probe_event",
      probeId: "p1",
      event: { event: "repaired", repair: REPAIR_UPDATED },
      now: T0 + 6000,
    });
    expect(repaired.screen).toMatchObject({ repairing: null, repairs: [REPAIR_UPDATED], repairedAt: T0 + 6000 });
  });

  it("упал сам вызов команды — сбой на этом компьютере, а не «yt-dlp остановился»", () => {
    const s = reduce(probing(), { type: "probe_error", probeId: "p1", message: "no such command", now: T0 + 5 });
    expect(s.screen).toMatchObject({
      name: "probe_failed",
      problem: {
        failure: { kind: "local_error", detail: "no such command" },
        detail: "no such command",
        recovery: { action: "retry_now" },
      },
    });
  });
});

describe("отказ и «Повторить»", () => {
  // [отказ, через сколько после него «Повторить», экран]
  it.each<[string, Problem, number, string]>([
    ["ожидание: раньше срока не принимается", PROBLEMS.rate_limited, 599_000, "probe_failed"],
    ["ожидание: в срок — читается снова", PROBLEMS.rate_limited, 600_000, "probing"],
    // Бэкенд даёт 300 с, но когда эфир начнётся, не знает никто
    ["эфир не начался — сразу", PROBLEMS.live_not_started, 1, "probing"],
    ["нет связи — сразу", PROBLEMS.network, 1, "probing"],
  ])("%s", (_name, problem, dt, screen) => {
    expect(reduce(probeFailed(problem), reprobe(T0 + dt)).screen).toMatchObject({ name: screen, url: URLS.bbb });
  });

  it("ожидание не обойти вставкой той же ссылки; другую — можно", () => {
    const s = probeFailed(PROBLEMS.rate_limited);
    expect(s.screen).toMatchObject({ retryAt: T0 + 600_000 });
    expect(reduce(s, submit(URLS.bbb, "p2", T0 + 1000))).toBe(s);
    expect(reduce(s, submit(URLS.bbb, "p2", T0 + 600_000)).screen.name).toBe("probing");
    expect(reduce(s, submit(URLS.ted, "p2", T0 + 1000)).screen.name).toBe("probing");
  });

  it("не ссылку повторять нечего", () => {
    const s = reduce(idle(), submit("helloworld1"));
    expect(reduce(s, reprobe(T0 + 1))).toBe(s);
  });

  it("ожидание не обойти правкой формы: правка сохраняется, «Скачать» — в срок", () => {
    const failed = downloadFailed(PROBLEMS.rate_limited);
    const retryAt = T0 + 7000 + 600_000;
    const edited = reduce(failed, quality(2));
    expect(edited.screen).toMatchObject({ name: "download_failed", retryAt });
    expect(formOf(edited).sel.video).toBe("299");
    expect(reduce(edited, download(edited, "j2", T0 + 8000)).screen.name).toBe("download_failed");
    const later = reduce(edited, download(edited, "j2", retryAt));
    expect(jobOf(later).request).toMatchObject({ job_id: "j2", video: "299" });
  });

  it("«Прочитать ссылку заново» из отказа скачивания возвращает выбор", () => {
    const form = run(
      [
        { type: "select_variant", formatId: "401" },
        { type: "set_trim", range: [60, 75] },
      ],
      ready(),
    );
    const again = reduce(downloadFailed(PROBLEMS.format_unavailable, form), reprobe(T0 + 8000));
    const back = reduce(again, { ...probed(FIXTURES.bbb), probeId: "p2" } as StateEvent);
    expect(formOf(back)).toMatchObject({ probeId: "p2", sel: { video: "401" }, trim: [60, 75] });
    // Прочитать снова не вышло — выбор помнит и следующий повтор
    const failed = reduce(again, {
      ...probed({ status: "failed", problem: PROBLEMS.network }),
      probeId: "p2",
    } as StateEvent);
    expect(reduce(failed, reprobe(T0 + 9000)).screen).toMatchObject({ restore: { sel: { video: "401" } } });
  });
});

describe("форма после отказа скачивания", () => {
  it("правка выбора возвращает «Скачать», «Показать ещё» — нет", () => {
    const failed = downloadFailed(PROBLEMS.no_disk_space);
    expect(formOf(failed).sel.video).toBe("315");
    const more = reduce(failed, { type: "toggle_more_audio" });
    expect(more.screen).toMatchObject({ name: "download_failed", form: { moreAudio: true } });
    expect(reduce(failed, quality(2)).screen).toMatchObject({ name: "ready", form: { sel: { video: "299" } } });
  });

  it("пока идёт действие по отказу, форма заперта; кончилось ничем — снова правится", () => {
    const picking = reduce(downloadFailed(PROBLEMS.folder_not_writable), pending(true));
    expect(reduce(picking, quality(2))).toBe(picking);
    expect(reduce(reduce(picking, pending(false)), quality(2)).screen.name).toBe("ready");
  });

  it("повтор раньше срока снимает «идёт действие»: ссылка не крутится вечно", () => {
    const picking = reduce(downloadFailed(PROBLEMS.rate_limited), pending(true));
    expect(reduce(picking, download(picking, "j2", T0 + 8000)).screen).toMatchObject({ pending: false });
  });

  it("новее ночной нет — действие кончилось, отказ это помнит", () => {
    const s = run([pending(true), { type: "no_newer" }], probeFailed(PROBLEMS.extractor_outdated));
    expect(s.screen).toMatchObject({ pending: false, noNewer: true });
  });

  it("DRM у части форматов уводит выбор с упавшего, у всего ролика — нет", () => {
    const partial = formOf(downloadFailed(PROBLEMS.drm, ready(FIXTURES.vimeo)));
    expect([partial.drmFailed, partial.sel.video]).toEqual([
      ["hls-akfire_interconnect_quic-2644"],
      "hls-akfire_interconnect_quic-1526",
    ]);
    const whole = formOf(downloadFailed(PROBLEMS.drm));
    expect([whole.drmFailed, whole.sel.video]).toEqual([[], "315"]);
  });
});

describe("скачивание", () => {
  it("имя, выбранное бэкендом («… (2)»), и ход — только своего задания", () => {
    const s = downloading();
    const planned = (jobId: string): StateEvent => ({
      type: "download_event",
      jobId,
      event: { event: "planned", file_stem: "Big Buck Bunny [aqz-KE-bpKQ] (2)" },
      now: T0 + 5100,
    });
    expect(reduce(s, planned("other"))).toBe(s);
    expect(jobOf(s).fileStem).toBeNull();
    expect(jobOf(reduce(s, planned("j1"))).fileStem).toBe("Big Buck Bunny [aqz-KE-bpKQ] (2)");
  });

  it("готово → форма той же пробы или пустое окно", () => {
    const result = { path: "/OUT/BBB.mkv", bytes: 1_372_540_977, repairs: [], notes: [] };
    const done = reduce(downloading(), finished({ status: "finished", ...result }));
    expect(done.screen).toMatchObject({ name: "done", result: { ...result, request: { video: "315" } } });
    expect(reduce(done, { type: "back_to_form" }).screen).toMatchObject({ name: "ready", form: formOf(ready()) });
    expect(reduce(done, { type: "clear" }).screen).toEqual({ name: "idle" });
    // Кнопки «Скачать» на этом экране нет
    expect(reduce(done, download(done, "j2"))).toBe(done);
  });

  it("отмена: второе нажатие ничего не меняет; заметку гасит любая правка или время", () => {
    const cancelling = reduce(downloading(), { type: "cancel" });
    expect(jobOf(cancelling).cancelling).toBe(true);
    expect(reduce(cancelling, { type: "cancel" })).toBe(cancelling);
    const back = reduce(cancelling, finished({ status: "cancelled", repairs: [] }));
    expect(back.screen).toMatchObject({ name: "ready", cancelled: true });
    for (const event of [quality(2), { type: "dismiss_cancelled" } as const]) {
      expect(reduce(back, event).screen).toMatchObject({ name: "ready", cancelled: false });
    }
  });

  it("упал сам вызов команды — отказ скачивания, форма на месте", () => {
    const s = reduce(downloading(), { type: "download_error", jobId: "j1", message: "boom", now: T0 + 6000 });
    expect(s.screen).toMatchObject({ name: "download_failed", problem: { failure: { kind: "local_error" } } });
    expect(formOf(s)).toEqual(formOf(ready()));
  });
});

describe("движок", () => {
  const status = (rev: number, patch: Partial<EngineStatus> = {}): StateEvent => ({
    type: "engine",
    status: { ...ENGINE, rev, ...patch },
  });

  it("живёт независимо от экрана; старый снимок не ложится поверх нового", () => {
    const from = downloading();
    const s = reduce(from, status(7, { update: { phase: "checking" } }));
    expect(s.screen).toBe(from.screen);
    // Ответ быстрой команды, снятый раньше события
    expect(reduce(s, status(6))).toBe(s);
    expect(reduce(s, status(8)).engine?.update.phase).toBe("up_to_date");
  });

  it("размеры загрузок первого запуска помнятся, пока он идёт", () => {
    const ffmpeg = (phase: Parameters<typeof MOCK.absentComponent>[1]): StateEvent => ({
      type: "engine",
      status: MOCK.engineMissing("mac", { ffmpeg: phase }),
    });
    const loading = reduce(initialState, ffmpeg(MOCK.downloadingPhase("mac", "ffmpeg", 0.2)));
    // Скачан и сверяется — статус размер уже не называет
    const verifying = reduce(loading, ffmpeg({ phase: "verifying" }));
    expect(verifying.setupTotals).toEqual({ ffmpeg: MOCK.TOOLS.mac.ffmpeg.archive });
    expect(reduce(verifying, { type: "engine", status: ENGINE }).setupTotals).toEqual({});
  });
});

describe("окно не нарисовало экран", () => {
  const crash: StateEvent = { type: "crashed", message: "Cannot read properties of null", now: T0 + 9000 };

  it.each<[string, () => State]>([
    ["форма", ready],
    ["загрузка", downloading],
    ["чтение", probing],
  ])("%s → «Сбой на этом компьютере» с той же ссылкой, «Повторить» читает её", (_name, screen) => {
    const s = reduce(screen(), crash);
    expect(s.screen).toMatchObject({
      name: "probe_failed",
      url: URLS.bbb,
      problem: { failure: { kind: "local_error" }, detail: "Cannot read properties of null" },
    });
    expect(reduce(s, reprobe(T0 + 9001)).screen).toMatchObject({ name: "probing", url: URLS.bbb });
  });

  it("ссылки не было — «Повторить» открывает пустое окно", () => {
    expect(reduce(reduce(idle(), crash), reprobe(T0 + 9001)).screen).toEqual({ name: "idle" });
  });
});
