// «О программе и лицензии»: фраза FFmpeg про LGPL, группы лицензий, разметка их текстов;
// чистые функции.
import type { BundledLicenses } from "../../scripts/licenses.mjs";
import type { ComponentStatus, LicenseInfo } from "./contract";
import { isInstalled } from "./engine";
import type { MessageKey } from "../i18n";

/**
 * «LGPLv2.1» для фразы FFmpeg (ffmpeg.org/legal.html): своя сборка для macOS —
 * LGPL 2.1+, сборка BtbN для Windows — LGPL 3+ (--enable-version3). Иное — null:
 * фразу не пишем, лицензию не выдумываем.
 */
export function lgplShort(license: string | null): string | null {
  if (!license) return null;
  if (/LGPL-?2\.1/i.test(license)) return "LGPLv2.1";
  if (/LGPL-?3/i.test(license)) return "LGPLv3";
  return null;
}

/**
 * Имя строки лицензии из бэкенда (supply/licenses.rs) → библиотека и вид документа:
 * «FFmpeg (license notes)» → «FFmpeg» и «Примечания к лицензии». Неизвестное имя — как есть.
 */
const LICENSE_NOTES: ReadonlyArray<[RegExp, MessageKey]> = [
  [/^(.+) build notice \(source offer\)$/, "about.note.buildNotice"],
  [/^(.+) \(license notes\)$/, "about.note.licenseNotes"],
  [/^(.+) \(patent grant\)$/, "about.note.patentGrant"],
  // THIRD_PARTY_LICENSES.txt сборки yt-dlp (PyInstaller): её совокупность — GPLv3+
  [/^(.+) \(bundled components\)$/, "about.note.bundled"],
];

export function licenseLabel(name: string): { name: string; note: MessageKey | null } {
  for (const [re, note] of LICENSE_NOTES) {
    const m = name.match(re);
    if (m) return { name: m[1], note };
  }
  return { name, note: null };
}

interface LicenseDoc {
  /** Имя строки от бэкенда — ключ раскрытия («FFmpeg build notice (source offer)») */
  key: string;
  /** Вид документа подзаголовком: null — сама лицензия */
  note: MessageKey | null;
  text: string;
}

export interface LicenseGroup {
  /** Библиотека: «FFmpeg», «SVT-AV1», «Deno» */
  name: string;
  /** Версия, лицензия и исходники — у главного документа (сама лицензия) */
  version: string | null;
  license: string;
  source_url: string | null;
  docs: LicenseDoc[];
}

/**
 * Одна строка на библиотеку, её документы — подзаголовками: «Лицензия · Примечания к
 * лицензии · Сведения о сборке и исходниках» у FFmpeg. Порядок — как прислал бэкенд.
 */
export function groupLicenses(list: LicenseInfo[]): LicenseGroup[] {
  const out: LicenseGroup[] = [];
  for (const info of list) {
    const { name, note } = licenseLabel(info.name);
    const doc: LicenseDoc = { key: info.name, note, text: info.text };
    const group = out.find((g) => g.name === name);
    if (!group) {
      out.push({ name, version: info.version, license: info.license, source_url: info.source_url, docs: [doc] });
      continue;
    }
    // Главный документ (без вида) несёт версию и ссылку и идёт первым
    if (note === null) {
      group.docs.unshift(doc);
      group.version = info.version ?? group.version;
      group.license = info.license;
      group.source_url = info.source_url ?? group.source_url;
    } else {
      group.docs.push(doc);
      group.version ??= info.version;
      group.source_url ??= info.source_url;
    }
  }
  return out;
}

/** Лицензии самого приложения и библиотек внутри него: им хватает текста и ссылки. */
export function bundledGroups({ app, libraries, texts }: BundledLicenses, version: string | null) {
  const group = (name: string, version: string | null, license: string, url: string, docs: string[]): LicenseGroup => ({
    name,
    version,
    license,
    source_url: url,
    docs: docs.map((text, i) => ({ key: `${name} ${i}`, note: null, text })),
  });
  return {
    app: group("FairSave", version, app.license, app.url, [app.text]),
    libraries: libraries.map((l) =>
      group(
        l.name,
        l.version,
        l.license,
        l.url,
        l.texts.map((i) => texts[i]),
      ),
    ),
  };
}

/**
 * Где сборка BtbN перечисляет свои библиотеки (README FFmpeg-Builds: «For a list of included
 * dependencies check the scripts.d directory»); страница выпуска их не перечисляет.
 */
export const BTBN_LIBRARIES_URL = "https://github.com/FFmpeg-Builds/FFmpeg-Builds/tree/master/scripts.d";

/**
 * «Другие библиотеки этой сборки» — пока издатель не кладёт THIRD_PARTY_NOTICES в компонент
 * Windows: в LICENSE.txt сборки BtbN только LGPLv3, а её DLL несут dav1d, Opus, SVT-AV1,
 * rav1e, OpenH264, на x64 — libvpx и aom, и лицензию каждой должно быть можно прочитать.
 * Только у сборки LGPLv3 (BtbN): у своей сборки для macOS библиотеки перечислены поштучно.
 */
export function otherLibrariesUrl(groups: LicenseGroup[], own: ComponentStatus | null): string | null {
  if (!isInstalled(own) || lgplShort(own.license) !== "LGPLv3") return null;
  const known = new Set(["FFmpeg", "Deno", "yt-dlp"]);
  return groups.every((g) => known.has(g.name)) ? BTBN_LIBRARIES_URL : null;
}

/** Открываем в браузере только http(s): адрес приходит из манифеста, а не от человека. */
export function isWebUrl(url: string | null | undefined): url is string {
  if (!url) return false;
  try {
    const u = new URL(url);
    return u.protocol === "https:" || u.protocol === "http:";
  } catch {
    return false;
  }
}

/** Адрес без схемы для показа: «ffmpeg.org/releases/ffmpeg-9.0.2.tar.xz». */
export function shortUrl(url: string): string {
  return url.replace(/^https?:\/\//, "").replace(/\/$/, "");
}

interface LicenseLine {
  text: string;
  /** Вложенность пункта списка (0 — верхний уровень или обычная строка) */
  depth: number;
}

export interface LicenseBlock {
  /**
   * title — заголовок файла по центру («GNU LESSER GENERAL PUBLIC LICENSE»);
   * heading — заголовок markdown («## External libraries»), решётки сняты;
   * text — абзац: склеенный из жёстких переносов или с настоящими строками
   */
  kind: "title" | "heading" | "text";
  lines: LicenseLine[];
}

/** Пункт списка: «- », «* », «1. », «a) » — после отступа и с пробелом за маркером. */
const LIST_ITEM = /^(\s*)(?:[-*+•]|\d{1,3}[.)]|[a-z][.)])\s+/;
const indentOf = (l: string) => l.length - l.trimStart().length;

/**
 * Текст лицензии для узкого окна. Файлы свёрстаны жёсткими переносами под 72–80 знаков,
 * а в 400 px влезает ~50 — строки абзаца склеиваем, слова не трогаем. Не склеиваем:
 * - все строки абзаца с отступом ≥ 8 — заголовок по центру, строки как есть;
 * - пункт списка («- », «1. ») начинает свою строку — в markdown-файлах (FFmpeg
 *   LICENSE.md, SVT-AV1) пункты идут без пустых строк;
 * - абзац со строкой длиннее 100 знаков (свёрстан руками: NOTICE.txt сборки, строка
 *   configure) или из одних коротких строк (< 50) — строки остаются строками.
 */
export function reflowLicense(text: string): LicenseBlock[] {
  return text
    .replace(/\r\n?/g, "\n")
    .split(/\n[ \t]*\n/)
    .map((block) => block.split("\n").filter((l) => l.trim() !== ""))
    .filter((lines) => lines.length > 0)
    .map((lines): LicenseBlock => {
      if (lines.every((l) => /^\s{8,}\S/.test(l))) {
        return { kind: "title", lines: lines.map((l) => ({ text: l.trim(), depth: 0 })) };
      }
      const heading = lines.length === 1 ? lines[0].match(/^\s*#{1,6}\s+(.*)$/) : null;
      if (heading) return { kind: "heading", lines: [{ text: heading[1].trim(), depth: 0 }] };
      const base = Math.min(...lines.map(indentOf));
      if (lines.some((l) => l.length > 100) || lines.every((l) => l.trim().length < 50)) {
        return { kind: "text", lines: lines.map((l) => ({ text: l.trim(), depth: indentOf(l) > base ? 1 : 0 })) };
      }
      // Уровни списка — по отступам маркеров этого абзаца: «- x» / «    - y» → 0 / 1
      const levels = [...new Set(lines.filter((l) => LIST_ITEM.test(l)).map(indentOf))].sort((a, b) => a - b);
      const out: LicenseLine[] = [];
      for (const l of lines) {
        if (out.length === 0 || LIST_ITEM.test(l)) {
          out.push({ text: l.trim(), depth: LIST_ITEM.test(l) ? Math.max(0, levels.indexOf(indentOf(l))) : 0 });
        } else {
          out[out.length - 1].text += ` ${l.trim()}`;
        }
      }
      return { kind: "text", lines: out };
    });
}

export type LicenseSpan = { kind: "text" | "strong" | "em" | "code"; text: string };

/**
 * Разметка markdown внутри строки: **жирный**, *курсив*, `код` — в файлах SVT-AV1
 * PATENTS.md (80 звёздочек) и LICENSE.md FFmpeg (116 обратных кавычек). Звёздочка с
 * пробелом за ней — маркер списка, одиночная кавычка (`Frob' в LGPL, ``AS IS'' у
 * Opus) пары не находит и остаётся текстом.
 */
export function licenseSpans(text: string): LicenseSpan[] {
  const out: LicenseSpan[] = [];
  const re = /\*\*([^*]+)\*\*|`([^`]+)`|\*([^*\s][^*]*?)\*/g;
  let last = 0;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (m.index > last) out.push({ kind: "text", text: text.slice(last, m.index) });
    if (m[1] !== undefined) out.push({ kind: "strong", text: m[1] });
    else if (m[2] !== undefined) out.push({ kind: "code", text: m[2] });
    else out.push({ kind: "em", text: m[3] });
    last = re.lastIndex;
  }
  if (last < text.length) out.push({ kind: "text", text: text.slice(last) });
  return out;
}
