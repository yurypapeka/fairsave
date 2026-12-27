// Адрес формы «Сообщить о проблеме»: что в ней уже вписано и влезает ли это в адрес.
import { describe, expect, it } from "vitest";
import form from "../../.github/ISSUE_TEMPLATE/problem.yml?raw";
import type { Problem } from "./contract";
import { engineReady } from "./mock";
import { reportUrl } from "./report";

const versions = { app: "0.1.0", system: "macOS 27.2.0 aarch64", engine: engineReady("mac") };
const problem = (detail: string): Problem => ({
  failure: { kind: "extractor_outdated" },
  recovery: { action: "impossible" },
  detail,
  repairs: [],
});
const fields = (url: string) => Object.fromEntries(new URL(url).searchParams);

describe("«Сообщить о проблеме»", () => {
  it("из настроек — только версии", () => {
    const url = reportUrl(versions);
    expect(url.startsWith("https://github.com/yurypapeka/fairsave/issues/new?template=problem.yml&")).toBe(true);
    expect(fields(url)).toEqual({
      template: "problem.yml",
      versions: "FairSave 0.1.0, macOS 27.2.0 aarch64, yt-dlp 2026.08.19, ffmpeg 9.0.2-fs1, Deno 2.9.7",
    });
  });

  it("из отказа — ещё класс, сайт и журнал; самой ссылки нет", () => {
    const url = reportUrl(versions, { problem: problem("ERROR: x & y"), url: "https://www.vimeo.com/76979871?h=1" });
    expect(fields(url)).toMatchObject({ title: "extractor_outdated: vimeo.com", log: "ERROR: x & y" });
    expect(url).not.toContain("76979871");
  });

  it("длинный журнал обрезан: Windows не открывает адрес длиннее 2081 знака", () => {
    const url = reportUrl(versions, { problem: problem("ошибка ".repeat(100)), url: "https://vimeo.com/1" });
    expect(url.length).toBeLessThanOrEqual(2000);
    expect(url.length).toBeGreaterThan(1900);
    expect(fields(url).log).toMatch(/^ошибка ошибка .*…$/);
  });

  it("поля названы так же, как в форме", () => {
    const names = Object.keys(fields(reportUrl(versions, { problem: problem("x"), url: "https://vimeo.com/1" })));
    const ids = [...form.matchAll(/^ {4}id: (\w+)$/gm)].map((m) => m[1]);
    expect(ids).toEqual(["what", "versions", "log"]);
    expect(names.filter((n) => n !== "template" && n !== "title").every((n) => ids.includes(n))).toBe(true);
  });
});
