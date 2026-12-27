// Временный: живая проверка на Windows. В main не попадёт.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, createReadStream, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

const live = resolve("live");
const shots = resolve("shots");
const base = "D:\\t";
const root = existsSync("D:\\") ? base : "C:\\t";
mkdirSync(shots, { recursive: true });
mkdirSync(root, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const t0 = Date.now();
const log = (...a) => console.log(`[${((Date.now() - t0) / 1000).toFixed(1)}]`, ...a);
const ps = (script) => spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).stdout?.trim();
const shot = (name) =>
  ps(`Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $i.Save('${join(shots, `${name}.png`)}')`);
const procs = () =>
  ps(`Get-Process | Where-Object { $_.Name -match '^(yt-dlp|ffmpeg|ffprobe|deno|fairsave|depctl)' } | ForEach-Object { "$($_.Name)#$($_.Id)" }`)
    ?.split(/\r?\n/).filter(Boolean) ?? [];
const files = (dir) => {
  const out = [];
  const walk = (d) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else out.push(`${p.slice(dir.length + 1)} (${statSync(p).size})`);
    }
  };
  if (existsSync(dir)) walk(dir);
  return out;
};

const env = { ...process.env, FAIRSAVE_DATA_DIR: join(root, "fs"), RUST_BACKTRACE: "1" };
const depctl = (args, limit = 240_000) => {
  const t = Date.now();
  const r = spawnSync(join(live, "depctl.exe"), args, { env, encoding: "utf8", timeout: limit, maxBuffer: 1 << 28 });
  return { code: r.status, ms: Date.now() - t, out: r.stdout ?? "", err: r.stderr ?? "", signal: r.signal };
};
const tail = (s, n = 6) => s.trim().split(/\r?\n/).slice(-n).map((l) => `      ${l.slice(0, 260)}`).join("\n");
const ffprobe = () => {
  const dir = join(root, "fs", "data", "tools", "ffmpeg");
  const v = readdirSync(dir)[0];
  const walk = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(d, e.name)) : [join(d, e.name)]));
  return walk(join(dir, v)).find((p) => p.endsWith("ffprobe.exe"));
};
const streams = (file) =>
  spawnSync(ffprobe(), ["-v", "error", "-show_entries", "stream=codec_name,codec_type,width,height,duration", "-show_entries", "format=duration", "-of", "compact=nk=1:p=0", file], { encoding: "utf8" })
    .stdout.trim().replace(/\r?\n/g, " | ");

// --- 1. инструменты
if (!process.argv.includes("--window")) {
  for (const args of [["tools", "sync"], ["update"], ["status"]]) {
    const r = depctl(args);
    log(`depctl ${args.join(" ")}: код ${r.code}, ${r.ms} мс\n${tail(r.out + r.err, 10)}`);
  }

  const get = (name, url, args, dir = join(root, "out", name)) => {
    const r = depctl(["get", url, "--out", dir, ...args]);
    const list = files(dir);
    log(`${r.code === 0 ? "ok " : "BAD"} ${name}: код ${r.code}, ${r.ms} мс → ${list.join("; ") || "пусто"}`);
    if (r.code !== 0) console.log(tail(r.out + "\n" + r.err, 14));
    for (const f of list.slice(0, 2)) console.log(`      ${streams(join(dir, f.replace(/ \(\d+\)$/, "")))}`);
    return r;
  };
  const YT = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
  const TED = "https://www.ted.com/talks/sir_ken_robinson_do_schools_kill_creativity";
  const DASH = "https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd";
  const FILE = "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/360/Big_Buck_Bunny_360_10s_1MB.mp4";
  for (const [name, url] of [["youtube", YT], ["ted", TED], ["dash", DASH], ["archive", "https://archive.org/details/BigBuckBunny_124"], ["file", FILE], ["soundcloud", "https://soundcloud.com/forss/flickermood"]]) {
    const r = depctl(["probe", url]);
    log(`probe ${name}: код ${r.code}, ${r.ms} мс\n${tail(r.out + r.err, 14)}`);
  }
  get("file", FILE, []);
  get("file", FILE, []); // второй раз — « (2)»
  get("compact-ted", TED, ["--preset", "compact"]);
  get("ted-section-subs", TED, ["--preset", "compact", "--section", "60-75", "--subs", "en"]);
  get("dash-section", DASH, ["--preset", "compact", "--section", "30-40"]);
  get("youtube", YT, ["--preset", "compact", "--section", "60-70"]);
  get("reserved", FILE, ["--stem", "CON"]);
  get("odd-name", FILE, ["--stem", 'a:b?c*d"e<f>|. '], join(root, "out", "100% %PATH% $HOME ~ Загрузки й ё"));
  const deep = join(root, "out", ...Array.from({ length: 6 }, (_, i) => `${i}`.repeat(40)));
  get("long-path", FILE, ["--stem", "д".repeat(120)], deep);
  for (const [name, args] of [["cancel-loading", ["--cancel-after", "6000"]], ["cancel-merging", ["--cancel-on", "merging"]]]) {
    const dir = join(root, "out", name);
    const r = depctl(["get", DASH, "--out", dir, "--preset", "compact", ...args]);
    log(`${name}: код ${r.code}, ${r.ms} мс → ${files(dir).join("; ") || "пусто"}; процессы: ${procs().join(" ") || "нет"}; папки заданий: ${existsSync(join(root, "fs/cache/jobs")) ? readdirSync(join(root, "fs/cache/jobs")).join(" ") : "-"}\n${tail(r.out + r.err, 4)}`);
  }
}

// --- 2. окно, второй запуск, обновление
if (!process.argv.includes("--tools")) {
  const www = join(root, "www");
  const setups = readdirSync(live).filter((n) => n.endsWith("-setup.exe"));
  const [one, two] = ["0.1.0", "0.2.0"].map((v) => setups.find((n) => n.includes(v)));
  mkdirSync(www, { recursive: true });
  // Пробелов в адресе нет, а имя внутри подписи — как у файла: только хвост сверяет само приложение
  copyFileSync(join(live, two), join(www, "setup.exe"));
  const sig = readFileSync(join(live, `${two}.sig`), "utf8").trim();
  const arch = process.arch === "arm64" ? "windows-aarch64" : "windows-x86_64";
  writeFileSync(join(www, "latest.json"), JSON.stringify({ version: "0.2.0", platforms: { [arch]: { url: "http://127.0.0.1:8123/setup.exe", signature: sig } } }));
  createServer((req, res) => {
    log(`HTTP ${req.method} ${req.url} ${req.headers["user-agent"]}`);
    const f = join(www, req.url.endsWith("latest.json") ? "latest.json" : "setup.exe");
    res.setHeader("content-length", statSync(f).size);
    createReadStream(f).pipe(res);
  }).listen(8123, "127.0.0.1");

  const exe = join(process.env.LOCALAPPDATA, "FairSave QA", "fairsave.exe");
  const install = () => {
    execFileSync(join(live, one), ["/S"]);
    log(`поставлена ${version()}`);
  };
  const version = () => ps(`(Get-Item '${exe}').VersionInfo.ProductVersion`);
  const start = (script, data) => {
    const child = spawn(exe, [], { env: { ...env, FAIRSAVE_DATA_DIR: join(root, data), FAIRSAVE_E2E: JSON.stringify(script) }, stdio: ["ignore", "pipe", "pipe"] });
    const app = { child, text: "", exited: false };
    for (const s of [child.stdout, child.stderr]) s.on("data", (d) => (app.text += d));
    child.on("exit", (code) => ((app.exited = true), log(`процесс ${child.pid} вышел, код ${code}`)));
    app.until = async (what, ms) => {
      const end = Date.now() + ms;
      while (Date.now() < end && !(typeof what === "string" ? app.text.includes(what) : what(app))) await sleep(200);
      return typeof what === "string" ? app.text.includes(what) : what(app);
    };
    app.show = (n = 8) => console.log(tail(app.text, n));
    return app;
  };
  const close = () => ps(`(Get-Process fairsave | Where-Object { $_.MainWindowHandle -ne 0 }).CloseMainWindow()`);
  const keys = (k) => ps(`Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('${k}')`);
  const DASH = "https://dash.akamaized.net/akamai/bbb_30fps/bbb_30fps.mpd";

  install();
  const outDir = join(root, "win-out");
  mkdirSync(outDir, { recursive: true });
  // Данные общие с depctl: инструменты уже стоят
  const app = start({ url: DASH, download: true, outDir }, "fs");
  log(`форма: ${await app.until('"to":"ready"', 90_000)}`);
  shot("form");
  log(`пошло: ${await app.until('"to":"downloading"', 30_000)}`);
  await sleep(3000);
  shot("downloading");
  log(`процессы: ${procs().join(" ")}`);
  log("второй запуск");
  spawnSync(exe, [], { env: { ...env, FAIRSAVE_DATA_DIR: join(root, "fs") }, timeout: 15_000 });
  await sleep(1000);
  log(`процессы после второго запуска: ${procs().join(" ")}`);
  log(`закрываю окно посреди скачивания: ${close()}`);
  await sleep(1500);
  shot("quit-question");
  keys("{ESC}");
  await sleep(1500);
  shot("quit-esc");
  log(`живо после Esc: ${!app.exited}`);
  close();
  await sleep(1500);
  keys("{ENTER}");
  log(`вышло после Enter: ${await app.until((a) => a.exited, 10_000)}`);
  await sleep(1000);
  log(`процессы: ${procs().join(" ") || "нет"}; папка: ${files(outDir).join("; ") || "пуста"}; задания: ${readdirSync(join(root, "fs/cache/jobs")).join(" ") || "нет"}`);
  app.show(4);
  log(`версия после выхода: ${version()}`);

  install();
  const upd = start({ then: ["app_check"] }, "fs");
  log(`обновление скачано: ${await upd.until('"phase":"ready"', 60_000)}`);
  upd.show(5);
  close();
  log(`вышло: ${await upd.until((a) => a.exited, 15_000)}`);
  for (let i = 0; i < 40 && version() !== "0.2.0"; i++) await sleep(500);
  log(`версия после выхода: ${version()}; процессы: ${procs().join(" ") || "нет"}`);
  shot("after-update");

  install();
  const again = start({ then: ["app_check", "app_restart"] }, "fs");
  log(`перезапуск: ${await again.until((a) => a.exited, 60_000)}`);
  again.show(5);
  for (let i = 0; i < 40 && version() !== "0.2.0"; i++) await sleep(500);
  await sleep(5000);
  log(`версия: ${version()}; процессы: ${procs().join(" ") || "нет"}`);
  shot("after-restart");
  ps("Get-Process fairsave | Stop-Process -Force");
  for (const f of files(join(root, "fs/data")).filter((x) => !x.startsWith("tools"))) console.log(`      data/${f}`);
  rmSync(www, { recursive: true });
}
process.exit(0);
