import { describe, expect, it } from "vitest";
import { displayUrl, faviconHost, normalizeUrl } from "./url";

describe("значок сайта: хост", () => {
  it("хост сайта без «www.», а не два последних ярлыка", () => {
    expect(faviconHost("youtube.com")).toBe("youtube.com");
    expect(faviconHost("www.ted.com")).toBe("ted.com");
    // «co.uk» и «net.au» — это регистратура, а не сайт
    expect(faviconHost("bbc.co.uk")).toBe("bbc.co.uk");
    expect(faviconHost("abc.net.au")).toBe("abc.net.au");
    expect(faviconHost("player.vimeo.com")).toBe("player.vimeo.com");
  });

  it("адрес-литерал и порт — без запроса: «1.20:8096» WebKit читает как 1.0.0.20", () => {
    // Настоящий webpage_url_domain прямой ссылки (tests/fixtures/probe-direct-link.json)
    expect(faviconHost("127.0.0.1:8776")).toBeNull();
    expect(faviconHost("192.168.1.20:8096")).toBeNull();
    expect(faviconHost("10.0.5.7")).toBeNull();
    expect(faviconHost("[2001:db8::1]")).toBeNull();
    expect(faviconHost("0x7f.1")).toBeNull();
    expect(faviconHost("media.local:8096")).toBeNull();
    expect(faviconHost(null)).toBeNull();
    // Двухярлычное «сокращение» хоста давало чужой публичный адрес
    expect(new URL("https://1.20:8096/favicon.ico").hostname).toBe("1.0.0.20");
  });
});

describe("ссылка в поле вне фокуса", () => {
  it("без схемы и «www.», как адресная строка Safari; путь и запрос — как есть", () => {
    expect(displayUrl("https://www.youtube.com/watch?v=aqz-KE-bpKQ")).toBe("youtube.com/watch?v=aqz-KE-bpKQ");
    expect(displayUrl("https://player.vimeo.com/video/76979871")).toBe("player.vimeo.com/video/76979871");
    expect(displayUrl("https://www.w3schools.com/html/mov_bbb.mp4")).toBe("w3schools.com/html/mov_bbb.mp4");
    expect(displayUrl("http://example.com/")).toBe("example.com");
    expect(displayUrl("https://www.youtube.com/watch?v=")).toBe("youtube.com/watch?v=");
  });
});

describe("ссылка из вставленного текста", () => {
  it.each([
    ["(см. https://youtu.be/aqz-KE-bpKQ).", "https://youtu.be/aqz-KE-bpKQ"],
    ["«https://vimeo.com/76979871», второе", "https://vimeo.com/76979871"],
    ["youtube.com/watch?v=aqz-KE-bpKQ", "https://youtube.com/watch?v=aqz-KE-bpKQ"],
    // Ссылка сама по себе: скобка на конце — её часть
    ["https://en.wikipedia.org/wiki/Reel_(film)", "https://en.wikipedia.org/wiki/Reel_(film)"],
    ["helloworld1", null],
    ["file:///etc/passwd", null],
    ["http://localhost:3000/", null],
  ])("%s → %s", (text, url) => {
    expect(normalizeUrl(text)).toBe(url);
  });

  it("длинный хвост из знаков препинания окно не вешает", () => {
    const started = performance.now();
    normalizeUrl(`см. https://e.com/${")".repeat(200_000)}x`);
    expect(performance.now() - started).toBeLessThan(500);
  });
});
