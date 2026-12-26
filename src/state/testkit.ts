// Общее для тестов состояния: события поверх настоящих свёрток живых проб (lib/fixtures).
import type { DownloadRequest, DownloadResponse, Problem, ProbeResponse, Progress } from "../lib/contract";
import { FIXTURES, URLS, engineReady } from "../lib/mock";
import type { DefaultChoice, LastChoice } from "../lib/settings";
import { type Form, type FormEdit, applyFormEdit } from "./form";
import { type State, type StateEvent, initialState, reduce } from "./machine";
import { buildRequest } from "./request";

export const T0 = 1_790_700_000_000;
export const ENGINE = engineReady("mac");
const engine: StateEvent = { type: "engine", status: ENGINE };

export const run = (events: StateEvent[], start: State = initialState): State => events.reduce(reduce, start);

export const submit = (text: string, probeId = "p1", now = T0): StateEvent => ({ type: "submit", text, probeId, now });

/** Ответ пробы p1 */
export const probed = (response: ProbeResponse, now = T0 + 1400): StateEvent => ({
  type: "probe_done",
  probeId: "p1",
  response,
  preset: "max_quality",
  now,
});

export const idle = () => run([engine]);
export const probing = (url = URLS.bbb) => run([engine, submit(url)]);

/** Форма после чтения ссылки */
export const ready = (response: ProbeResponse = FIXTURES.bbb) => run([engine, submit(URLS.bbb), probed(response)]);

/** Отказ чтения в момент T0 */
export const probeFailed = (problem: Problem) =>
  run([engine, submit(URLS.bbb, "p1", T0 - 1000), probed({ status: "failed", problem }, T0)]);

export function formOf({ screen }: State): Form {
  if (!("form" in screen)) throw new Error(`нет формы в ${screen.name}`);
  return screen.form;
}

/** Форма ролика с выбором по умолчанию */
export function formFrom(response: ProbeResponse, preset: DefaultChoice = "max_quality", last?: LastChoice): Form {
  const done = { ...probed(response), preset, last } as StateEvent;
  return formOf(run([engine, submit(URLS.bbb), done]));
}

/** Форма после правок человека; правка, которую форма не принимает, ничего не меняет */
export const edited = (form: Form, ...edits: FormEdit[]) => edits.reduce((f, e) => applyFormEdit(f, e) ?? f, form);

const OPTIONS = { jobId: "j1", outDir: "/OUT", editorReady: true, sponsorMode: "mark" as const };

export const requestFor = (form: Form, options: Partial<Parameters<typeof buildRequest>[1]> = {}): DownloadRequest =>
  buildRequest(form, { ...OPTIONS, ...options });

export const download = (s: State, jobId = "j1", now = T0 + 5000): StateEvent => ({
  type: "download",
  request: requestFor(formOf(s), { jobId }),
  now,
});

/** Идёт задание j1 */
export const downloading = (from: State = ready()) => reduce(from, download(from));

/** Задание экрана загрузки */
export function jobOf({ screen }: State) {
  if (screen.name !== "downloading") throw new Error(`нет задания в ${screen.name}`);
  return screen.job;
}

export const finished = (response: DownloadResponse, now = T0 + 7000): StateEvent => ({
  type: "download_done",
  jobId: "j1",
  response,
  now,
});

/** Скачивание j1 упало в момент T0 + 7000 */
export const downloadFailed = (problem: Problem, from: State = ready()) =>
  reduce(downloading(from), finished({ status: "failed", problem }));

/** Сообщение yt-dlp о загрузке */
export const loading = (
  track: "video" | "audio" | "single",
  done: number,
  total: number | null,
  patch: Partial<Extract<Progress, { phase: "downloading" }>> = {},
): Progress => ({ phase: "downloading", track, done, total, speed: null, eta: null, fraction: null, ...patch });
