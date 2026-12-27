// Лист «О программе и лицензии»: фразы, разбор текстов лицензий, строки по библиотекам.
import { describe, expect, it } from "vitest";
import { cargoTargets, collect } from "../../scripts/licenses.mjs";
import type { LicenseInfo } from "./contract";
import {
  BTBN_LIBRARIES_URL,
  bundledGroups,
  groupLicenses,
  isWebUrl,
  lgplShort,
  licenseLabel,
  licenseSpans,
  otherLibrariesUrl,
  reflowLicense,
  shortUrl,
} from "./licenses";
import { makeI18n } from "../i18n";
import { TOOLS, engineReady, mockLicenses } from "./mock";
import licenses from "./fixtures/licenses.json";

describe("тексты и фразы лицензий", () => {
  it("фраза FFmpeg: LGPLv2.1 у своей сборки для macOS, LGPLv3 у BtbN; иное — без фразы", () => {
    expect(lgplShort(TOOLS.mac.ffmpeg.license)).toBe("LGPLv2.1");
    expect(lgplShort(TOOLS.windows.ffmpeg.license)).toBe("LGPLv3");
    expect(lgplShort("MIT")).toBeNull();
    expect(lgplShort(null)).toBeNull();
  });

  it("в браузер — только http(s): адрес приходит из манифеста", () => {
    expect(isWebUrl(TOOLS.mac.ffmpeg.sourceUrl)).toBe(true);
    expect(isWebUrl("http://127.0.0.1:8765/ffmpeg-9.0.2.tar.xz")).toBe(true);
    expect(isWebUrl("file:///etc/passwd")).toBe(false);
    expect(isWebUrl("javascript:alert(1)")).toBe(false);
    expect(isWebUrl(null)).toBe(false);
    expect(shortUrl(TOOLS.mac.ffmpeg.sourceUrl)).toBe("ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz");
  });

  const words = (s: string) => s.split(/\s+/).filter(Boolean);
  const flat = (blocks: ReturnType<typeof reflowLicense>) =>
    blocks.flatMap((b) => b.lines.map((l) => l.text)).join(" ");
  const byFile = (file: string) => licenses.mac.find((l) => l.file === file)!.text;

  it("LGPL 2.1: переносы склеены, слова и их порядок — те же; заголовок остаётся строками", () => {
    const text = licenses.mac.find((l) => l.name === "FFmpeg")!.text;
    const blocks = reflowLicense(text);
    expect(blocks[0]).toEqual({
      kind: "title",
      lines: [
        { text: "GNU LESSER GENERAL PUBLIC LICENSE", depth: 0 },
        { text: "Version 2.1, February 1999", depth: 0 },
      ],
    });
    // Абзацы прозы — одной строкой: 80-знаковые переносы файла в узком окне не ломают текст
    const prose = blocks.find((b) => b.lines[0].text.startsWith("This license, the Lesser General Public License"))!;
    expect(prose.lines).toHaveLength(1);
    expect(words(flat(blocks))).toEqual(words(text));
  });

  it("markdown (LICENSE.md FFmpeg): заголовки без решёток, пункты списков — своими строками с вложенностью", () => {
    const text = byFile("FFmpeg-LICENSE.md");
    const blocks = reflowLicense(text);
    expect(blocks[0]).toEqual({ kind: "heading", lines: [{ text: "License", depth: 0 }] });
    const gpl = blocks.find((b) => b.lines[0].text.startsWith("- optional x86 optimization"))!;
    expect(gpl.lines.slice(0, 3)).toEqual([
      { text: "- optional x86 optimization in the files", depth: 0 },
      { text: "- `libavcodec/x86/flac_dsp_gpl.asm`", depth: 1 },
      { text: "- `libavcodec/x86/idct_mmx.c`", depth: 1 },
    ]);
    // Пункт на две строки склеивается, следующий пункт — снова своей строкой
    const other = blocks.find((b) => b.lines[0].text.startsWith("* The files"))!;
    expect(other.lines).toHaveLength(2);
    expect(other.lines[1].text).toBe("* `tests/reference.pnm` is under the expat license.");
    expect(words(flat(blocks))).toEqual(words(text).filter((w) => !/^#+$/.test(w)));
  });

  it("NOTICE.txt сборки свёрстан руками: строки списка исходников и configure остаются строками", () => {
    const text = byFile("NOTICE.txt");
    const blocks = reflowLicense(text);
    const sources = blocks.find((b) => b.lines[0].text.startsWith("Corresponding source"))!;
    expect(sources.lines.map((l) => l.depth)).toEqual([0, 1, 1, 1, 1, 1, 1, 0]);
    expect(sources.lines[1].text).toMatch(/^ffmpeg-9\.0\.2\.tar\.xz \(\+ ffmpeg-9\.0\.2\.tar\.xz\.asc/);
    expect(blocks[blocks.length - 1].lines[0].text).toMatch(
      /^configure: --prefix=\/opt\/fairsave-ffmpeg --extra-version=fs1/,
    );
    expect(words(flat(blocks))).toEqual(words(text));
  });

  it("абзац из коротких строк — не перенос по ширине: «BSD 3-Clause Clear License» и «The Clear BSD License» раздельно", () => {
    const blocks = reflowLicense(byFile("SVT-AV1-LICENSE.md"));
    expect(blocks[0].lines.map((l) => l.text)).toEqual(["BSD 3-Clause Clear License", "The Clear BSD License"]);
    // Нумерованные пункты BSD — по пункту на строку, продолжения склеены
    const items = blocks.filter((b) => /^\d\. /.test(b.lines[0].text));
    expect(items.map((b) => b.lines.length)).toEqual([1, 1, 1]);
  });

  it("разметка внутри строки: **жирный**, *курсив*, `код`; маркер списка и одиночная кавычка — текст", () => {
    expect(licenseSpans("**Patent License.** Subject to the terms")).toEqual([
      { kind: "strong", text: "Patent License." },
      { kind: "text", text: " Subject to the terms" },
    ]);
    expect(licenseSpans("*Availability.* As a condition")).toEqual([
      { kind: "em", text: "Availability." },
      { kind: "text", text: " As a condition" },
    ]);
    expect(licenseSpans("- `tests/checkasm/*`")).toEqual([
      { kind: "text", text: "- " },
      { kind: "code", text: "tests/checkasm/*" },
    ]);
    // LGPL 2.1: «library `Frob' (a library…» — старые кавычки, не код
    expect(licenseSpans("library `Frob' (a library for tweaking knobs)")).toEqual([
      { kind: "text", text: "library `Frob' (a library for tweaking knobs)" },
    ]);
    expect(licenseSpans("* Redistributions of source code")).toEqual([
      { kind: "text", text: "* Redistributions of source code" },
    ]);
  });

  it("каждая лицензия из фикстуры разбирается в блоки", () => {
    for (const os of ["mac", "windows"] as const) {
      for (const l of licenses[os]) {
        expect(l.text.length, l.name).toBeGreaterThan(500);
        expect(reflowLicense(l.text).length, l.name).toBeGreaterThan(1);
      }
    }
    expect(licenses.deno.length).toBeGreaterThan(500);
    expect(licenses.ytdlp).toContain("This is free and unencumbered software released into the public domain.");
  });
});

describe("строки лицензий", () => {
  it("строки лицензий: библиотека и вид документа второй строкой (имена — как у supply/licenses.rs)", () => {
    expect(licenses.mac.map((l) => licenseLabel(l.name))).toEqual([
      { name: "FFmpeg", note: null },
      { name: "FFmpeg", note: "about.note.licenseNotes" },
      { name: "FFmpeg", note: "about.note.buildNotice" },
      { name: "SVT-AV1", note: null },
      { name: "SVT-AV1", note: "about.note.patentGrant" },
      { name: "dav1d", note: null },
      { name: "libvpx", note: null },
      { name: "libvpx", note: "about.note.patentGrant" },
      { name: "Opus", note: null },
    ]);
    expect(makeI18n("ru").t("about.note.buildNotice")).toBe("Сведения о сборке и исходниках");
  });
});

describe("группы лицензий по библиотекам", () => {
  it("лицензии macOS — одна строка на библиотеку: 7 строк вместо 11, документы — подзаголовками", () => {
    const groups = groupLicenses(mockLicenses("mac", engineReady("mac")));
    expect(groups.map((g) => g.name)).toEqual(["FFmpeg", "SVT-AV1", "dav1d", "libvpx", "Opus", "Deno", "yt-dlp"]);
    const ff = groups[0];
    expect(ff).toMatchObject({
      version: "9.0.2-fs1",
      license: "LGPL-2.1-or-later",
      source_url: TOOLS.mac.ffmpeg.sourceUrl,
    });
    expect(ff.docs.map((d) => d.note)).toEqual([null, "about.note.licenseNotes", "about.note.buildNotice"]);
    expect(ff.docs[2].key).toBe("FFmpeg build notice (source offer)");
    expect(groups[1].docs.map((d) => d.note)).toEqual([null, "about.note.patentGrant"]);
    expect(groups[3].docs.map((d) => d.note)).toEqual([null, "about.note.patentGrant"]);
    // Главный документ первым, даже если бэкенд пришлёт его после примечаний
    const swapped: LicenseInfo[] = [
      { name: "SVT-AV1 (patent grant)", version: null, license: "BSD-3-Clause-Clear", text: "p", source_url: null },
      { name: "SVT-AV1", version: "4.2.0", license: "BSD-3-Clause-Clear", text: "l", source_url: null },
    ];
    expect(groupLicenses(swapped)[0].docs.map((d) => d.text)).toEqual(["l", "p"]);
    expect(groupLicenses(swapped)[0].version).toBe("4.2.0");
  });

  it("Windows: библиотеки сборки BtbN без текстов — честная строка на страницу выпуска, пока их нет", () => {
    const eng = engineReady("windows");
    const ff = eng.components[0];
    const win = groupLicenses(mockLicenses("windows", eng));
    expect(win.map((g) => g.name)).toEqual(["FFmpeg", "Deno", "yt-dlp"]);
    // Туда, где сборка BtbN перечисляет библиотеки, — не на source_url компонента:
    // у настоящей записи издателя это коммит FFmpeg (ci/btbn.py), о библиотеках там ни слова
    expect(otherLibrariesUrl(win, ff)).toBe(BTBN_LIBRARIES_URL);
    expect(ff.source_url).toBe(TOOLS.windows.ffmpeg.sourceUrl);
    expect(otherLibrariesUrl(win, { ...ff, source_url: "https://github.com/FFmpeg/FFmpeg/commit/669f5ab083" })).toBe(
      BTBN_LIBRARIES_URL,
    );
    // macOS: библиотеки перечислены поштучно — строки нет
    const mac = engineReady("mac");
    expect(otherLibrariesUrl(groupLicenses(mockLicenses("mac", mac)), mac.components[0])).toBeNull();
    // Издатель начал класть тексты библиотек — строка уходит сама
    const withLib = [...win, { name: "dav1d", version: null, license: "BSD-2-Clause", source_url: null, docs: [] }];
    expect(otherLibrariesUrl(withLib, ff)).toBeNull();
    // Системный ffmpeg — не наш: ни фразы, ни строки
    expect(otherLibrariesUrl(win, null)).toBeNull();
  });
  it("документ компонентов сборки — внутри строки yt-dlp", () => {
    // Ответ бэкенда: совокупность сборки PyInstaller — GPLv3+ (README yt-dlp), тексты
    // компонентов — из _internal/THIRD_PARTY_LICENSES.txt рядом с бинарником
    const groups = groupLicenses([
      {
        name: "yt-dlp",
        version: "2026.10.26",
        license: "GPL-3.0-or-later",
        text: "While yt-dlp is licensed under the Unlicense…",
        source_url: "https://github.com/yt-dlp/yt-dlp",
      },
      {
        name: "yt-dlp (bundled components)",
        version: null,
        license: "see text",
        text: "THIRD-PARTY LICENSES",
        source_url: null,
      },
    ]);
    expect(groups).toHaveLength(1);
    expect(groups[0]).toMatchObject({ name: "yt-dlp", license: "GPL-3.0-or-later", version: "2026.10.26" });
    expect(groups[0].docs.map((d) => d.note)).toEqual([null, "about.note.bundled"]);
    expect(makeI18n("en").t("about.note.bundled")).toBe("Licenses of the bundled components");
    expect(makeI18n("ru").t("about.note.bundled")).toBe("Лицензии компонентов сборки");
  });
});

describe("лицензии внутри приложения", () => {
  const all = collect([
    ...cargoTargets("universal-apple-darwin"),
    ...cargoTargets("x86_64-pc-windows-msvc"),
    ...cargoTargets("aarch64-pc-windows-msvc"),
  ]);
  const { app, libraries } = bundledGroups(all, "0.1.0");

  it("само приложение — GPLv3 со ссылкой на исходники", () => {
    expect(app).toMatchObject({
      name: "FairSave",
      version: "0.1.0",
      license: "GPL-3.0-or-later",
      source_url: "https://github.com/yurypapeka/fairsave",
    });
    expect(reflowLicense(app.docs[0].text)[0].lines[0].text).toBe("GNU GENERAL PUBLIC LICENSE");
  });

  it("у каждой библиотеки — текст лицензии и ссылка", () => {
    const names = libraries.map((l) => l.name);
    // Rust под macOS и под Windows, npm и то, чего нет ни в одном списке зависимостей
    for (const name of ["tauri", "objc2", "webview2-com-sys", "@mantine/core", "react", "Rust standard library"]) {
      expect(names).toContain(name);
    }
    for (const l of libraries) {
      expect(l.docs.length, l.name).toBeGreaterThan(0);
      for (const d of l.docs) expect(d.text.length, l.name).toBeGreaterThan(400);
      expect(isWebUrl(l.source_url), l.name).toBe(true);
    }
    // WebView2Loader от Microsoft лежит внутри пакета с лицензией MIT
    const loader = libraries.find((l) => l.name === "webview2-com-sys")!;
    expect(loader.docs.some((d) => d.text.includes("Microsoft Corporation"))).toBe(true);
  });

  it("лицензия каждой библиотеки совместима с GPLv3", () => {
    const compatible = new Set(
      "MIT Apache-2.0 BSD-2-Clause BSD-3-Clause ISC Zlib MPL-2.0 Unicode-3.0 0BSD CC0-1.0 MIT-0 Unlicense BSL-1.0 bzip2-1.0.6".split(
        " ",
      ),
    );
    const allowed = (license: string) =>
      license.split(" AND ").every((part) =>
        part
          .replace(/[()]/g, "")
          .split(" OR ")
          .some((id) => compatible.has(id.trim())),
      );
    expect(allowed("GPL-2.0-only AND MIT")).toBe(false);
    expect(libraries.filter((l) => !allowed(l.license)).map((l) => `${l.name}: ${l.license}`)).toEqual([]);
  });
});
