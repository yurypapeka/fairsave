// Выбор дорожек на настоящих свёртках живых проб.
import { describe, expect, it } from "vitest";
import type { ProbeResponse } from "../lib/contract";
import probeHls4k from "../lib/fixtures/probe-hls-h264-4k.json";
import { FIXTURES } from "../lib/mock";
import type { LastChoice } from "../lib/settings";
import { type Form, type FormEdit, applyFormEdit, lastChoiceOf, makeForm } from "./form";
import {
  type Selection,
  UNDETERMINED,
  audioFor,
  audioLanguages,
  findVariant,
  isBestAvailable,
  selectionFromLast,
  selectionFromPreset,
  visibleAudio,
  withLanguage,
  withQuality,
} from "./selection";
import { edited, formFrom } from "./testkit";

type Ok = Extract<ProbeResponse, { status: "ok" }>;

const last = (patch: Partial<LastChoice> = {}): LastChoice => ({
  videoOn: true,
  audioOn: true,
  side: 720,
  codec: "h264",
  audioCodec: "aac",
  audioBitrate: 129,
  ...patch,
});

describe("пресеты", () => {
  it.each<[string, Ok, "max_quality" | "compact", Partial<Selection>]>([
    // Среднее 8982 против 17162 кбит/с: AV1 401 вдвое беднее
    ["лучшее на BBB — VP9 4K 315 + AAC 140", FIXTURES.bbb, "max_quality", { video: "315", audio: "140" }],
    ["небольшой файл — AV1 1080p 399", FIXTURES.bbb, "compact", { video: "399", codecPref: "av1" }],
    ["автодубляж: оригинал 251-9, а не «толстый» индонезийский", FIXTURES.sb, "max_quality", { audio: "251-9" }],
    ["AI-апскейл не берётся: потолок TED — 240p", FIXTURES.ted, "max_quality", { video: "242" }],
  ])("%s", (_name, fx, preset, expected) => {
    expect(selectionFromPreset(fx.ladder, fx.presets, preset)).toMatchObject(expected);
  });

  it("HLS-мастер с H.264 до 2160p (так Vimeo отдаёт 4K) — 2160p H.264", () => {
    const { ladder, presets } = probeHls4k as unknown as Ok;
    const { video } = selectionFromPreset(ladder, presets, "max_quality");
    expect(findVariant(ladder, video)).toMatchObject({ row: { height: 2160 }, variant: { codec: "h264" } });
  });

  it("чего у ролика нет, то выключено; прямая ссылка — ни одной дорожки", () => {
    const { ladder, presets } = FIXTURES.bbb;
    expect(selectionFromPreset({ ...ladder, video: [] }, presets, "max_quality")).toMatchObject({
      videoOn: false,
      audioOn: true,
      audio: "140",
    });
    const direct = FIXTURES.direct;
    expect(isBestAvailable(direct.ladder)).toBe(true);
    expect(selectionFromPreset(direct.ladder, direct.presets, "max_quality")).toEqual({
      videoOn: false,
      audioOn: false,
      video: null,
      audio: null,
      codecPref: null,
    });
  });
});

describe("сначала качество, потом кодек", () => {
  const q = (index: number): FormEdit => ({ type: "select_quality", index });
  const v = (formatId: string): FormEdit => ({ type: "select_variant", formatId });
  // Кодек, выбранный щелчком, держит другое качество, где он есть; где нет — лучший, и выбор не теряется.
  // BBB: 0 — 2160p, 1 — 1440p, 2 — 1080p60, 3 — 720p, 4 — 480p, 7 — 144p
  it.each<[string, Ok, "max_quality" | "compact", FormEdit[], Partial<Selection>]>([
    [
      "1080p60 после 4K — лучший кодек качества",
      FIXTURES.bbb,
      "max_quality",
      [q(2)],
      { video: "299", codecPref: null },
    ],
    [
      "H.264 держится на 480p: 135, а не VP9 244",
      FIXTURES.bbb,
      "max_quality",
      [q(2), v("299"), q(4)],
      { video: "135" },
    ],
    [
      "в 1440p H.264 нет — лучший, выбор остаётся",
      FIXTURES.bbb,
      "max_quality",
      [q(2), v("299"), q(1)],
      { video: "308", codecPref: "h264" },
    ],
    ["и возвращается на 720p", FIXTURES.bbb, "max_quality", [q(2), v("299"), q(1), q(3)], { video: "298" }],
    ["VP9 держится на 720p", FIXTURES.bbb, "max_quality", [q(2), v("303"), q(3)], { video: "302", codecPref: "vp9" }],
    [
      "последний выбор важнее прежнего",
      FIXTURES.bbb,
      "max_quality",
      [q(2), v("303"), q(3), v("298"), q(2)],
      { video: "299" },
    ],
    ["AV1 на 144p — 394, а не VP9 278", FIXTURES.bbb, "max_quality", [v("401"), q(7)], { video: "394" }],
    ["«Небольшой файл» держит AV1: 720p — 398, а не H.264 298", FIXTURES.bbb, "compact", [q(3)], { video: "398" }],
    ["TED: H.264 держится на 144p", FIXTURES.ted, "max_quality", [v("134"), q(4)], { video: "160" }],
    [
      "TED: на 720p (AI-апскейл) H.264 нет — лучший",
      FIXTURES.ted,
      "max_quality",
      [v("134"), q(0)],
      { video: "247-sr", codecPref: "h264" },
    ],
  ])("%s", (_name, fx, preset, edits, expected) => {
    expect(edited(formFrom(fx, preset), ...edits).sel).toMatchObject(expected);
  });

  it("то же качество и тот же кодек ещё раз, неизвестный формат — ничего не меняется", () => {
    const form = edited(formFrom(FIXTURES.bbb), q(2), v("299"));
    for (const edit of [q(2), v("299"), v("nope"), q(99)]) expect(applyFormEdit(form, edit)).toBeNull();
  });

  it("H.264 берёт AAC: с Opus вышел бы .mkv, который Final Cut не откроет; у дубляжа — на том же языке", () => {
    const opus = edited(formFrom(FIXTURES.bbb), { type: "select_audio", formatId: "250" }, q(2));
    expect(opus.sel.audio).toBe("250");
    expect(edited(opus, v("299")).sel.audio).toBe("140");
    expect(edited(formFrom(FIXTURES.sb), q(1), v("299")).sel.audio).toBe("140-9");
  });

  it("качество включает выключенную группу видео; упавший с DRM кодек — только если других нет", () => {
    const { ladder, sel } = edited(formFrom(FIXTURES.bbb), { type: "toggle_video", on: false });
    expect(sel.videoOn).toBe(false);
    expect(withQuality(ladder, sel, 3)).toMatchObject({ videoOn: true, video: "298" });
    expect(withQuality(ladder, sel, 2, new Set(["299"]))?.video).toBe("303");
    expect(withQuality(ladder, sel, 2, new Set(["299", "303", "399"]))?.video).toBe("299");
  });

  it("конвертация в HEVC держится, где она есть; есть свой H.264 — честно лучший вариант", () => {
    const { ladder } = FIXTURES.bbbHevc;
    const form = edited(formFrom(FIXTURES.bbbHevc), v("hevc:315"));
    expect(form.sel.codecPref).toBe("hevc");
    expect(edited(form, q(1)).sel.video).toBe("hevc:308");
    expect(edited(form, q(1), q(2)).sel.video).toBe(ladder.video[2].variants[0].format_id);
  });

  it("с конвертацией — только AAC, каким бы путём её ни выбрали", () => {
    const fx = FIXTURES.bbbHevc;
    const opus = edited(formFrom(fx), { type: "select_audio", formatId: "250" });
    const codecs = (f: Form) => new Set(audioFor(f.ladder, f.sel).map((a) => a.codec));
    expect(codecs(opus)).toEqual(new Set(["aac", "opus"]));

    const hevc = edited(opus, v("hevc:315"));
    expect([codecs(hevc), hevc.sel.audio]).toEqual([new Set(["aac"]), "258"]);
    expect(applyFormEdit(hevc, { type: "select_audio", formatId: "250" })).toBeNull();

    // Без видео Opus возможен; видео вернулось — снова AAC
    const alone = edited(hevc, { type: "toggle_video", on: false }, { type: "select_audio", formatId: "250" });
    expect(alone.sel.audio).toBe("250");
    expect(edited(alone, { type: "toggle_video", on: true }).sel.audio).toBe("258");

    // 1080p со своим кодеком и Opus → качество, где держится выбранный HEVC
    const back = edited(hevc, q(2), { type: "select_audio", formatId: "250" }, q(1));
    expect(back.sel).toMatchObject({ video: "hevc:308", audio: "258" });

    const remembered = last({ side: 2160, codec: "hevc", audioCodec: "opus", audioBitrate: 70 });
    const { ladder, media, presets } = fx;
    const form = makeForm({ probeId: "p", media, ladder, presets, preset: "last", last: remembered });
    expect(form.sel).toMatchObject({ video: "hevc:315", audio: "258" });
  });

  it("у языка нет AAC — его дорожки остаются", () => {
    const { ladder, sel } = edited(formFrom(FIXTURES.bbbHevc), v("hevc:315"));
    const audio = [
      ...ladder.audio,
      { ...ladder.audio.find((a) => a.codec === "opus")!, format_id: "de", language: "de" },
    ];
    const ids = audioFor({ ...ladder, audio }, sel).map((a) => a.format_id);
    expect(ids).toEqual(["258", "256", "140", "de"]);
  });
});

describe("звук: языки и строки", () => {
  const { ladder } = FIXTURES.sb;
  const { sel } = formFrom(FIXTURES.sb);

  it("другой язык — та же ступень битрейта; ступеней меньше — последняя; такого языка нет — ничего", () => {
    expect(withLanguage(ladder, sel, "de-DE")?.audio).toBe("251-3");
    // Третья ступень английского (250-9), у немецкого их две
    expect(withLanguage(ladder, { ...sel, audio: "250-9" }, "de-DE")).toMatchObject({ audio: "250-2", audioOn: true });
    expect(withLanguage(ladder, sel, "xx")).toBeNull();
  });

  it("список языков — оригинал первым; назван один язык — списка нет", () => {
    const languages = audioLanguages(ladder.audio);
    expect(languages[0]).toEqual({ code: "en-US", original: true });
    expect(languages.length).toBeGreaterThan(5);
    expect(languages.filter((l) => l.original)).toHaveLength(1);
    expect(audioLanguages(FIXTURES.bbb.ladder.audio)).toEqual([]);
  });

  it("дорожки без языка рядом с названными — своей группой, а не пропадают", () => {
    const rows = ladder.audio.map((r) => (r.format_id === "251-3" ? { ...r, language: null } : r));
    expect(audioLanguages(rows).map((l) => l.code)).toContain(UNDETERMINED);
    expect(withLanguage({ ...ladder, audio: rows }, sel, UNDETERMINED)?.audio).toBe("251-3");
    expect(visibleAudio(rows, "251-3", false)).toMatchObject({ language: UNDETERMINED, hidden: 0 });
    expect(visibleAudio(rows, "251-3", false).rows.map((r) => r.format_id)).toEqual(["251-3"]);
  });

  it("на экране — дорожки выбранного языка, первые четыре и выбранная", () => {
    expect(visibleAudio(ladder.audio, "251-9", false).rows.every((r) => r.language === "en-US")).toBe(true);
    const [aac, opus] = FIXTURES.bbb.ladder.audio;
    const many = [1, 2, 3].flatMap((n) => [aac, opus].map((r) => ({ ...r, format_id: `${r.format_id}-${n}` })));
    const ids = (selected: string, all: boolean) => visibleAudio(many, selected, all).rows.map((r) => r.format_id);
    expect(ids("140-1", false)).toEqual(["140-1", "250-1", "140-2", "250-2"]);
    expect(ids("250-3", false)).toEqual(["140-1", "250-1", "140-2", "250-2", "250-3"]);
    // «Показать ещё»: спрятанных столько же, пока их не раскрыли и после, — ссылка становится «Свернуть»
    expect(visibleAudio(many, "250-3", true)).toMatchObject({ language: null, rows: many, hidden: 2 });
    expect(visibleAudio([], null, false)).toEqual({ language: null, rows: [], hidden: 0 });
  });
});

describe("«Как в прошлый раз»", () => {
  it.each<[string, Ok, LastChoice, Partial<Selection>]>([
    [
      "та же высота и кодек, звук того же кодека: 720p H.264 + AAC",
      FIXTURES.bbb,
      last(),
      { video: "298", audio: "140", codecPref: "h264", videoOn: true, audioOn: true },
    ],
    [
      "высоты нет — лучшая ниже, AI-апскейл не берётся: 1080p на TED — 240p",
      FIXTURES.ted,
      last({ side: 1080, codec: null }),
      { video: "242" },
    ],
    [
      "только звук остаётся только звуком; Opus ближайшего битрейта",
      FIXTURES.bbb,
      last({ videoOn: false, side: null, codec: null, audioCodec: "opus", audioBitrate: 70 }),
      { videoOn: false, audioOn: true, audio: "250" },
    ],
    [
      "качество первым: 1440p H.264 — 1440p VP9, а не 1080p H.264",
      FIXTURES.bbb,
      last({ side: 1440 }),
      { video: "308", codecPref: "h264" },
    ],
    ["кодека у ролика нет вовсе — не держим", FIXTURES.vimeo, last({ codec: "av1" }), { codecPref: null }],
    [
      "HEVC — конвертацией, где она есть",
      FIXTURES.bbbHevc,
      last({ side: 2160, codec: "hevc" }),
      { video: "hevc:315", codecPref: "hevc" },
    ],
    // Старая проба — как на Windows, без кодировщика: строк «HEVC» нет
    [
      "а где её нет — честно лучший",
      FIXTURES.bbb,
      last({ side: 2160, codec: "hevc" }),
      { video: "315", codecPref: null },
    ],
  ])("%s", (_name, fx, choice, expected) => {
    expect(selectionFromLast(fx.ladder, choice)).toMatchObject(expected);
  });

  it("прошлого выбора нет — как «Лучшее качество»", () => {
    expect(formFrom(FIXTURES.bbb, "last").sel).toEqual(formFrom(FIXTURES.bbb).sel);
  });

  it("выбор переносится на тот же ролик без изменений", () => {
    const form = edited(
      formFrom(FIXTURES.bbb),
      { type: "select_variant", formatId: "401" },
      { type: "select_quality", index: 3 },
    );
    const choice = lastChoiceOf(form);
    expect(choice).toEqual({
      videoOn: true,
      audioOn: true,
      side: 720,
      codec: "av1",
      audioCodec: "aac",
      audioBitrate: 129.481,
    });
    expect(selectionFromLast(FIXTURES.bbb.ladder, choice)).toEqual(form.sel);
  });
});
