import { describe, expect, it } from "vitest";
import { detectOs, platformFor } from "./platform";
import { typeScaleCss } from "../theme";

describe("Windows: подписи клавиш и кегли Fluent", () => {
  it("вставка — «Ctrl+V», как пишет сама Windows; на Mac — «⌘V»", () => {
    expect(platformFor("windows").pasteKey).toBe("Ctrl+V");
    expect(platformFor("mac").pasteKey).toBe("⌘V");
  });

  it("система — по строке агента до первого кадра: WKWebView без Safari, WebView2", () => {
    expect(detectOs("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)")).toBe(
      "mac",
    );
    expect(
      detectOs(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0",
      ),
    ).toBe("windows");
    expect(detectOs("Mozilla/5.0 (X11; Linux x86_64)")).toBe("linux");
  });

  it("набор Windows: текст 14, подписи 12, значки 11 — и размеры Mantine тоже", () => {
    const css = typeScaleCss();
    expect(css.startsWith('html[data-os="windows"]{')).toBe(true);
    expect(css).toContain("--fs-fz-body:14px;");
    expect(css).toContain("--fs-fz-caption:12px;");
    expect(css).toContain("--fs-fz-badge:11px;");
    expect(css).toContain("--mantine-font-size-xs:12px;");
    expect(css).toContain("--mantine-font-size-md:14px;");
  });
});
