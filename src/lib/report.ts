// «Сообщить о проблеме»: форма на GitHub, в которую версии и журнал уже вписаны. Отправляет её сам человек —
// и до отправки видит, что в ней.
import { api } from "./api";
import type { EngineStatus, Problem } from "./contract";
import { component, toolLabel } from "./engine";
import { logOf } from "./problem";
import { siteName } from "./url";

const NEW_ISSUE = "https://github.com/yurypapeka/fairsave/issues/new";

/** Длиннее 2081 знака адрес не откроет Windows (INTERNET_MAX_URL_LENGTH) */
const MAX_URL = 2000;

interface Versions {
  app: string | null;
  system: string;
  engine: EngineStatus | null;
}

/** Поля — по id формы .github/ISSUE_TEMPLATE/problem.yml. Не влезает журнал — обрезается его конец. */
export function reportUrl({ app, system, engine }: Versions, failed?: { problem: Problem; url: string }): string {
  const tools = [
    ["yt-dlp", engine?.ytdlp_version],
    [toolLabel("ffmpeg"), component(engine, "ffmpeg")?.version],
    [toolLabel("deno"), component(engine, "deno")?.version],
  ];
  const query = new URLSearchParams({
    template: "problem.yml",
    versions: [["FairSave", app], [system], ...tools].map((v) => v.filter(Boolean).join(" ")).join(", "),
  });
  if (failed) {
    const site = siteName(failed.url);
    query.set("title", site ? `${failed.problem.failure.kind}: ${site}` : failed.problem.failure.kind);
    let log = logOf(failed.problem);
    query.set("log", log);
    while (log && `${NEW_ISSUE}?${query}`.length > MAX_URL) {
      log = log.slice(0, -10);
      query.set("log", `${log}…`);
    }
  }
  return `${NEW_ISSUE}?${query}`;
}

export async function reportProblem(engine: EngineStatus | null, failed?: { problem: Problem; url: string }) {
  const [app, system] = await Promise.all([api().appVersion(), api().systemVersion()]);
  api().openUrl(reportUrl({ app, system, engine }, failed));
}
